//! Pure-Rust Linux backend:
//! - `/dev/uinput` virtual keyboard + mouse via raw Linux ioctls (zero C libraries)
//! - `/dev/input/event*` global hotkey & recorder listener via `poll(2)` (ignores our own device)
//! - Niri `$NIRI_SOCKET` focused-window observer (for Window Focus Guard)
//! - `$XDG_RUNTIME_DIR/golem.sock` Unix domain socket IPC for `golem toggle/start/stop/list/quit`

use std::ffi::OsString;
use std::fs::{self, File, OpenOptions};
use std::io::{self, BufRead, BufReader, Read, Write};
use std::os::fd::{AsFd, AsRawFd, OwnedFd};
use std::os::unix::fs::OpenOptionsExt;
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::Duration;

use golem_core::InputCode;
use rustix::event::{PollFd, PollFlags, poll};
use rustix::fs::{OFlags, inotify};
use rustix::io::Errno;

use crate::backend::{BackendDiagnostics, FocusObserver, GlobalInputEvent, InputInjector};

const VIRTUAL_DEVICE_NAME: &str = "Golem Macro Virtual Input";

// Linux input event types & codes (`linux/input-event-codes.h`).
const EV_SYN: u16 = 0x00;
const EV_KEY: u16 = 0x01;
const EV_REL: u16 = 0x02;
const SYN_REPORT: u16 = 0x00;
const REL_X: u16 = 0x00;
const REL_Y: u16 = 0x01;
const REL_WHEEL: u16 = 0x08;

// Linux `uinput.h` ioctl request codes (x86_64 / generic asm-generic).
const UI_DEV_CREATE: u32 = 0x5501;
const UI_DEV_DESTROY: u32 = 0x5502;
const UI_SET_EVBIT: u32 = 0x4004_5564;
const UI_SET_KEYBIT: u32 = 0x4004_5565;
const UI_SET_RELBIT: u32 = 0x4004_5566;
// _IOW('U', 3, struct uinput_setup) where sizeof(uinput_setup) == 92 (0x5c)
const UI_DEV_SETUP: u32 = 0x405c_5503;

const BUS_VIRTUAL: u16 = 0x06;
const UINPUT_MAX_NAME_SIZE: usize = 80;

#[repr(C)]
struct InputId {
    bustype: u16,
    vendor: u16,
    product: u16,
    version: u16,
}

#[repr(C)]
struct UinputSetup {
    id: InputId,
    name: [u8; UINPUT_MAX_NAME_SIZE],
    ff_effects_max: u32,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct InputEvent {
    tv_sec: i64,
    tv_usec: i64,
    type_: u16,
    code: u16,
    value: i32,
}

unsafe extern "C" {
    fn ioctl(fd: i32, request: usize, ...) -> i32;
}

fn raw_ioctl_int(fd: i32, req: u32, val: i32) -> io::Result<()> {
    // SAFETY: `fd` is an open `/dev/uinput` descriptor and `req` is a standard Linux
    // `UI_SET_*BIT` integer ioctl taking one `int` argument.
    let rc = unsafe { ioctl(fd, req as usize, val) };
    if rc < 0 {
        Err(io::Error::last_os_error())
    } else {
        Ok(())
    }
}

fn raw_ioctl_none(fd: i32, req: u32) -> io::Result<()> {
    // SAFETY: `fd` is an open `/dev/uinput` descriptor and `req` is `UI_DEV_CREATE` or
    // `UI_DEV_DESTROY` which take no arguments.
    let rc = unsafe { ioctl(fd, req as usize) };
    if rc < 0 {
        Err(io::Error::last_os_error())
    } else {
        Ok(())
    }
}

fn raw_ioctl_setup(fd: i32, setup: &UinputSetup) -> io::Result<()> {
    // SAFETY: `fd` is an open `/dev/uinput` descriptor and `setup` is a properly aligned
    // `#[repr(C)]` `struct uinput_setup` matching Linux ABI (`92` bytes).
    let rc = unsafe { ioctl(fd, UI_DEV_SETUP as usize, setup as *const UinputSetup) };
    if rc < 0 {
        Err(io::Error::last_os_error())
    } else {
        Ok(())
    }
}

pub struct UinputInjector {
    file: Mutex<File>,
    hotkeys_ready: Arc<AtomicBool>,
}

impl UinputInjector {
    pub fn open(hotkeys_ready: Arc<AtomicBool>) -> io::Result<Self> {
        let file = OpenOptions::new().write(true).open("/dev/uinput")?;
        let fd = file.as_raw_fd();

        raw_ioctl_int(fd, UI_SET_EVBIT, i32::from(EV_KEY))?;
        raw_ioctl_int(fd, UI_SET_EVBIT, i32::from(EV_REL))?;
        raw_ioctl_int(fd, UI_SET_EVBIT, i32::from(EV_SYN))?;

        for &code in InputCode::ALL {
            raw_ioctl_int(fd, UI_SET_KEYBIT, i32::from(code.to_evdev()))?;
        }
        raw_ioctl_int(fd, UI_SET_RELBIT, i32::from(REL_X))?;
        raw_ioctl_int(fd, UI_SET_RELBIT, i32::from(REL_Y))?;
        raw_ioctl_int(fd, UI_SET_RELBIT, i32::from(REL_WHEEL))?;

        let mut name = [0u8; UINPUT_MAX_NAME_SIZE];
        let bytes = VIRTUAL_DEVICE_NAME.as_bytes();
        let n = bytes.len().min(UINPUT_MAX_NAME_SIZE - 1);
        name[..n].copy_from_slice(&bytes[..n]);

        let setup = UinputSetup {
            id: InputId {
                bustype: BUS_VIRTUAL,
                vendor: 0x474F,
                product: 0x4C4D,
                version: 1,
            },
            name,
            ff_effects_max: 0,
        };
        raw_ioctl_setup(fd, &setup)?;
        raw_ioctl_none(fd, UI_DEV_CREATE)?;

        Ok(Self {
            file: Mutex::new(file),
            hotkeys_ready,
        })
    }

    fn write_events(&self, events: &[InputEvent]) -> io::Result<()> {
        let mut guard = self
            .file
            .lock()
            .map_err(|_| io::Error::other("uinput lock poisoned"))?;
        // SAFETY: `InputEvent` is `#[repr(C)]` plain old data with no padding holes
        // (8 + 8 + 2 + 2 + 4 = 24 bytes on 64-bit Linux).
        let bytes = unsafe {
            std::slice::from_raw_parts(events.as_ptr().cast::<u8>(), std::mem::size_of_val(events))
        };
        guard.write_all(bytes)
    }

    fn emit_pair(&self, type_: u16, code: u16, value: i32) -> io::Result<()> {
        let ev = [
            InputEvent {
                tv_sec: 0,
                tv_usec: 0,
                type_,
                code,
                value,
            },
            InputEvent {
                tv_sec: 0,
                tv_usec: 0,
                type_: EV_SYN,
                code: SYN_REPORT,
                value: 0,
            },
        ];
        self.write_events(&ev)
    }
}

impl Drop for UinputInjector {
    fn drop(&mut self) {
        if let Ok(file) = self.file.lock() {
            let _ = raw_ioctl_none(file.as_raw_fd(), UI_DEV_DESTROY);
        }
    }
}

impl InputInjector for UinputInjector {
    fn emit_down(&self, code: InputCode) -> io::Result<()> {
        self.emit_pair(EV_KEY, code.to_evdev(), 1)
    }

    fn emit_up(&self, code: InputCode) -> io::Result<()> {
        self.emit_pair(EV_KEY, code.to_evdev(), 0)
    }

    fn emit_move_rel(&self, dx: i32, dy: i32) -> io::Result<()> {
        let mut batch = Vec::with_capacity(3);
        if dx != 0 {
            batch.push(InputEvent {
                tv_sec: 0,
                tv_usec: 0,
                type_: EV_REL,
                code: REL_X,
                value: dx,
            });
        }
        if dy != 0 {
            batch.push(InputEvent {
                tv_sec: 0,
                tv_usec: 0,
                type_: EV_REL,
                code: REL_Y,
                value: dy,
            });
        }
        if batch.is_empty() {
            return Ok(());
        }
        batch.push(InputEvent {
            tv_sec: 0,
            tv_usec: 0,
            type_: EV_SYN,
            code: SYN_REPORT,
            value: 0,
        });
        self.write_events(&batch)
    }

    fn emit_scroll(&self, delta: i32) -> io::Result<()> {
        self.emit_pair(EV_REL, REL_WHEEL, delta)
    }

    fn diagnostics(&self) -> BackendDiagnostics {
        let hk = self.hotkeys_ready.load(Ordering::Relaxed);
        BackendDiagnostics {
            injector_name: "Linux /dev/uinput".into(),
            injector_ready: true,
            hotkey_listener_ready: hk,
            hint: if hk {
                None
            } else {
                Some("Global hotkeys use Niri IPC binds (add user to `input` group for direct hotkeys).".into())
            },
        }
    }
}

struct EvdevDevice {
    node: OsString,
    file: File,
    pressed: Vec<InputCode>,
}

impl EvdevDevice {
    /// Reads pending events. Returns `false` once the device is gone.
    fn drain(&mut self, on_event: &dyn Fn(GlobalInputEvent)) -> bool {
        const STEP: usize = std::mem::size_of::<InputEvent>();
        let mut buf = [0u8; STEP * 16];
        let n = match self.file.read(&mut buf) {
            Ok(0) => return false,
            Ok(n) => n,
            Err(err) => {
                return matches!(
                    err.kind(),
                    io::ErrorKind::Interrupted | io::ErrorKind::WouldBlock
                );
            }
        };
        for chunk in buf[..n].as_chunks::<STEP>().0 {
            // SAFETY: `chunk` is exactly `size_of::<InputEvent>()` bytes of plain old data, and
            // `read_unaligned` handles arbitrary byte alignment.
            let ev = unsafe { std::ptr::read_unaligned(chunk.as_ptr().cast::<InputEvent>()) };
            // value: 1 = press, 0 = release, 2 = kernel auto-repeat (ignored)
            if ev.type_ == EV_KEY
                && (ev.value == 0 || ev.value == 1)
                && let Some(code) = InputCode::from_evdev(ev.code)
            {
                let pressed = ev.value == 1;
                self.pressed.retain(|c| *c != code);
                if pressed {
                    self.pressed.push(code);
                }
                on_event(GlobalInputEvent { code, pressed });
            }
        }
        true
    }

    /// The kernel drops pending releases when a device disappears, so report them here.
    fn release_pressed(self, on_event: &dyn Fn(GlobalInputEvent)) {
        for code in self.pressed {
            on_event(GlobalInputEvent {
                code,
                pressed: false,
            });
        }
    }
}

/// Opens every readable input device that is not in `devices` yet.
fn open_new_devices(devices: &mut Vec<EvdevDevice>) {
    let Ok(entries) = fs::read_dir("/dev/input") else {
        return;
    };
    for entry in entries.flatten() {
        let node = entry.file_name();
        let Some(name) = node.to_str().filter(|n| n.starts_with("event")) else {
            continue;
        };
        if devices.iter().any(|d| d.node == node) {
            continue;
        }
        // Skip our own virtual device, or injected macros would trigger themselves.
        match fs::read_to_string(format!("/sys/class/input/{name}/device/name")) {
            Ok(dev_name) if dev_name.trim() != VIRTUAL_DEVICE_NAME => {}
            _ => continue,
        }
        if let Ok(file) = OpenOptions::new()
            .read(true)
            .custom_flags(OFlags::NONBLOCK.bits() as i32)
            .open(entry.path())
        {
            devices.push(EvdevDevice {
                node,
                file,
                pressed: Vec::new(),
            });
        }
    }
}

/// Watches `/dev/input` for new device nodes and for udev granting access to them.
fn watch_input_dir() -> Option<OwnedFd> {
    let fd = inotify::init(inotify::CreateFlags::NONBLOCK | inotify::CreateFlags::CLOEXEC).ok()?;
    inotify::add_watch(
        &fd,
        "/dev/input",
        inotify::WatchFlags::CREATE | inotify::WatchFlags::ATTRIB,
    )
    .ok()?;
    Some(fd)
}

/// Pure-Rust `/dev/input/event*` listener for global hotkeys & Hold triggers on Wayland/Niri.
/// Follows devices as they are plugged in and removed.
pub struct EvdevListenerHandle {
    stop: Arc<AtomicBool>,
    wake_tx: OwnedFd,
    thread: Option<JoinHandle<()>>,
}

impl EvdevListenerHandle {
    pub fn start(
        hotkeys_ready: Arc<AtomicBool>,
        on_event: Arc<dyn Fn(GlobalInputEvent) + Send + Sync>,
    ) -> Option<Self> {
        let watch = watch_input_dir();
        let mut devices = Vec::new();
        open_new_devices(&mut devices);
        if devices.is_empty() {
            return None;
        }

        let (wake_rx, wake_tx) = rustix::pipe::pipe().ok()?;
        hotkeys_ready.store(true, Ordering::Relaxed);
        let stop = Arc::new(AtomicBool::new(false));
        let stop_bg = Arc::clone(&stop);

        let thread = thread::Builder::new()
            .name("golem-evdev".into())
            .spawn(move || {
                while !stop_bg.load(Ordering::Relaxed) {
                    let mut pfds = Vec::with_capacity(devices.len() + 2);
                    pfds.push(PollFd::new(&wake_rx, PollFlags::IN));
                    for d in &devices {
                        pfds.push(PollFd::new(&d.file, PollFlags::IN));
                    }
                    if let Some(fd) = &watch {
                        pfds.push(PollFd::new(fd, PollFlags::IN));
                    }
                    match poll(&mut pfds, None) {
                        Ok(_) => {}
                        Err(Errno::INTR) => continue,
                        Err(_) => break,
                    }
                    if stop_bg.load(Ordering::Relaxed) || !pfds[0].revents().is_empty() {
                        break;
                    }
                    let revents: Vec<PollFlags> =
                        pfds[1..].iter().map(|pfd| pfd.revents()).collect();
                    drop(pfds);

                    let mut rescan = false;
                    if let Some(fd) = &watch
                        && !revents[devices.len()].is_empty()
                    {
                        let mut skip = [0u8; 4096];
                        while matches!(rustix::io::read(fd, &mut skip), Ok(n) if n > 0) {}
                        rescan = true;
                    }
                    for idx in (0..devices.len()).rev() {
                        let flags = revents[idx];
                        if flags.is_empty() {
                            continue;
                        }
                        let gone = flags
                            .intersects(PollFlags::HUP | PollFlags::ERR | PollFlags::NVAL)
                            || !devices[idx].drain(on_event.as_ref());
                        if gone {
                            devices.swap_remove(idx).release_pressed(on_event.as_ref());
                            rescan = true;
                        }
                    }
                    if rescan {
                        open_new_devices(&mut devices);
                    }
                }
            })
            .ok()?;

        Some(Self {
            stop,
            wake_tx,
            thread: Some(thread),
        })
    }
}

impl Drop for EvdevListenerHandle {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        let _ = rustix::io::write(self.wake_tx.as_fd(), &[1u8]);
        if let Some(h) = self.thread.take() {
            let _ = h.join();
        }
    }
}

/// Pure-Rust Niri IPC focus observer (`$NIRI_SOCKET`).
pub struct NiriFocusObserver {
    socket_path: Option<PathBuf>,
}

impl NiriFocusObserver {
    pub fn from_env() -> Self {
        Self {
            socket_path: std::env::var_os("NIRI_SOCKET").map(PathBuf::from),
        }
    }
}

impl FocusObserver for NiriFocusObserver {
    fn is_available(&self) -> bool {
        self.socket_path.is_some()
    }

    fn focused_window(&self) -> Option<String> {
        let path = self.socket_path.as_ref()?;
        let mut stream = UnixStream::connect(path).ok()?;
        let _ = stream.set_read_timeout(Some(Duration::from_millis(40)));
        let _ = stream.set_write_timeout(Some(Duration::from_millis(40)));
        stream.write_all(b"\"FocusedWindow\"\n").ok()?;
        let mut line = String::new();
        BufReader::new(stream).read_line(&mut line).ok()?;

        // Extract `"title":"..."` and `"app_id":"..."` cleanly without pulling serde.
        let title = extract_json_string(&line, "title").unwrap_or_default();
        let app_id = extract_json_string(&line, "app_id").unwrap_or_default();
        if title.is_empty() && app_id.is_empty() {
            None
        } else if title.is_empty() {
            Some(app_id)
        } else if app_id.is_empty() {
            Some(title)
        } else {
            Some(format!("{title} ({app_id})"))
        }
    }
}

fn extract_json_string(json: &str, field: &str) -> Option<String> {
    let needle = format!("\"{field}\":");
    let idx = json.find(&needle)?;
    let rest = json[idx + needle.len()..].trim_start();
    let rest = rest.strip_prefix('"')?;
    let mut out = String::new();
    let mut chars = rest.chars();
    while let Some(ch) = chars.next() {
        if ch == '\\' {
            if let Some(esc) = chars.next() {
                out.push(esc);
            }
        } else if ch == '"' {
            return Some(out);
        } else {
            out.push(ch);
        }
    }
    None
}

/// Unix socket path for CLI-to-running-app IPC (`$XDG_RUNTIME_DIR/golem.sock`).
pub fn ipc_socket_path() -> PathBuf {
    if let Some(dir) = std::env::var_os("XDG_RUNTIME_DIR")
        && !dir.is_empty()
    {
        return PathBuf::from(dir).join("golem.sock");
    }
    PathBuf::from("/tmp/golem.sock")
}

/// Sends a single-line CLI command (`toggle <name>`, `start <name>`, `stop`, `list`, `quit`)
/// to a running Golem instance.
pub fn send_ipc_command(cmd: &str) -> io::Result<String> {
    let mut stream = UnixStream::connect(ipc_socket_path())?;
    let _ = stream.set_read_timeout(Some(Duration::from_millis(500)));
    stream.write_all(cmd.as_bytes())?;
    stream.write_all(b"\n")?;
    let _ = stream.shutdown(std::net::Shutdown::Write);
    let mut resp = String::new();
    stream.read_to_string(&mut resp)?;
    Ok(resp)
}

/// Whether another Golem Macro window already answers on the IPC socket.
pub fn instance_running() -> bool {
    UnixStream::connect(ipc_socket_path()).is_ok()
}

pub struct IpcServerHandle {
    stop: Arc<AtomicBool>,
    path: PathBuf,
    thread: Option<JoinHandle<()>>,
}

impl IpcServerHandle {
    pub fn start(handler: Arc<dyn Fn(&str) -> String + Send + Sync>) -> Option<Self> {
        let path = ipc_socket_path();
        if instance_running() {
            return None;
        }
        let _ = fs::remove_file(&path);
        let listener = UnixListener::bind(&path).ok()?;
        let _ = listener.set_nonblocking(true);
        let stop = Arc::new(AtomicBool::new(false));
        let stop_bg = Arc::clone(&stop);
        let path_bg = path.clone();

        let thread = thread::Builder::new()
            .name("golem-ipc".into())
            .spawn(move || {
                while !stop_bg.load(Ordering::Relaxed) {
                    let mut pfd = [PollFd::new(&listener, PollFlags::IN)];
                    let _ = poll(
                        &mut pfd,
                        Some(&rustix::event::Timespec {
                            tv_sec: 0,
                            tv_nsec: 200_000_000,
                        }),
                    );
                    if stop_bg.load(Ordering::Relaxed) {
                        break;
                    }
                    if let Ok((mut stream, _)) = listener.accept() {
                        let _ = stream.set_read_timeout(Some(Duration::from_millis(200)));
                        let mut line = String::new();
                        if BufReader::new(&stream).read_line(&mut line).is_ok() {
                            let reply = handler(line.trim());
                            let _ = stream.write_all(reply.as_bytes());
                            let _ = stream.write_all(b"\n");
                        }
                    }
                }
                let _ = fs::remove_file(&path_bg);
            })
            .ok()?;

        Some(Self {
            stop,
            path,
            thread: Some(thread),
        })
    }
}

impl Drop for IpcServerHandle {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(h) = self.thread.take() {
            let _ = h.join();
        }
        let _ = fs::remove_file(&self.path);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn extracts_niri_json_fields() {
        let sample = r#"{"Ok":{"FocusedWindow":{"id":42,"title":"Minecraft* 1.21.4","app_id":"Minecraft* 1.21.4"}}}"#;
        assert_eq!(
            extract_json_string(sample, "title").as_deref(),
            Some("Minecraft* 1.21.4")
        );
        assert_eq!(
            extract_json_string(sample, "app_id").as_deref(),
            Some("Minecraft* 1.21.4")
        );
    }

    #[test]
    fn unplugged_device_is_dropped_and_releases_its_keys() {
        let (rx, tx) = rustix::pipe::pipe().expect("pipe");
        let mut device = EvdevDevice {
            node: "event0".into(),
            file: File::from(rx),
            pressed: Vec::new(),
        };
        let mut bytes = vec![0u8; 16];
        bytes.extend_from_slice(&EV_KEY.to_ne_bytes());
        bytes.extend_from_slice(&InputCode::W.to_evdev().to_ne_bytes());
        bytes.extend_from_slice(&1i32.to_ne_bytes());
        rustix::io::write(&tx, &bytes).expect("write event");

        let seen = Mutex::new(Vec::new());
        let on_event = |ev: GlobalInputEvent| seen.lock().unwrap().push((ev.code, ev.pressed));
        assert!(device.drain(&on_event));
        drop(tx);
        assert!(!device.drain(&on_event));
        device.release_pressed(&on_event);
        assert_eq!(
            *seen.lock().unwrap(),
            vec![(InputCode::W, true), (InputCode::W, false)]
        );
    }
}

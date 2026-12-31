//! Pure-Rust Windows 10/11 backend (`windows` crate):
//! - `SendInput` with hardware scan codes (`MAPVK_VK_TO_VSC` + `KEYEVENTF_SCANCODE`)
//! - `WH_KEYBOARD_LL` + `WH_MOUSE_LL` global hotkey/hold listener filtering our own `dwExtraInfo`
//! - `GetForegroundWindow` + `GetWindowTextW` active-window focus observer
//! - Dynamic `timeBeginPeriod(1)` / `timeEndPeriod(1)` active-only precision timer

use std::io;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex, OnceLock, mpsc};
use std::thread::{self, JoinHandle};

use golem_core::InputCode;
use windows::Win32::Foundation::{LPARAM, LRESULT, WPARAM};
use windows::Win32::Media::{timeBeginPeriod, timeEndPeriod};
use windows::Win32::System::Threading::GetCurrentThreadId;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    INPUT, INPUT_0, INPUT_KEYBOARD, INPUT_MOUSE, KEYBDINPUT, KEYEVENTF_EXTENDEDKEY,
    KEYEVENTF_KEYUP, KEYEVENTF_SCANCODE, MAPVK_VK_TO_VSC, MOUSEEVENTF_LEFTDOWN, MOUSEEVENTF_LEFTUP,
    MOUSEEVENTF_MIDDLEDOWN, MOUSEEVENTF_MIDDLEUP, MOUSEEVENTF_MOVE, MOUSEEVENTF_RIGHTDOWN,
    MOUSEEVENTF_RIGHTUP, MOUSEEVENTF_WHEEL, MOUSEEVENTF_XDOWN, MOUSEEVENTF_XUP, MOUSEINPUT,
    MapVirtualKeyW, SendInput, VIRTUAL_KEY,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CallNextHookEx, DispatchMessageW, GetForegroundWindow, GetMessageW, GetWindowTextW, HHOOK,
    KBDLLHOOKSTRUCT, MSG, MSLLHOOKSTRUCT, PostThreadMessageW, SetWindowsHookExW, TranslateMessage,
    UnhookWindowsHookEx, WH_KEYBOARD_LL, WH_MOUSE_LL, WM_KEYDOWN, WM_KEYUP, WM_LBUTTONDOWN,
    WM_LBUTTONUP, WM_MBUTTONDOWN, WM_MBUTTONUP, WM_QUIT, WM_RBUTTONDOWN, WM_RBUTTONUP,
    WM_SYSKEYDOWN, WM_SYSKEYUP, WM_XBUTTONDOWN, WM_XBUTTONUP,
};

use crate::backend::{BackendDiagnostics, FocusObserver, GlobalInputEvent, InputInjector};

/// Magic `dwExtraInfo` tag stamped onto every event synthesized by Golem Macro so our low-level
/// hook thread ignores our own synthetic clicks/keys and never triggers itself.
const GOLEM_EXTRA_INFO: usize = 0x474F_4C4D;

/// Keys that share a scan code with the numpad and need `KEYEVENTF_EXTENDEDKEY`.
const fn is_extended_key(code: InputCode) -> bool {
    matches!(
        code,
        InputCode::Up | InputCode::Down | InputCode::Left | InputCode::Right
    )
}

#[derive(Default)]
pub struct WinSendInputInjector;

impl WinSendInputInjector {
    pub const fn new() -> Self {
        Self
    }

    fn send_one(input: INPUT) -> io::Result<()> {
        // SAFETY: `input` is a valid `INPUT` struct and `size_of::<INPUT>()` matches the Win32 ABI.
        let sent = unsafe { SendInput(&[input], std::mem::size_of::<INPUT>() as i32) };
        if sent == 1 {
            Ok(())
        } else {
            Err(io::Error::last_os_error())
        }
    }

    fn mouse_event(
        flags: windows::Win32::UI::Input::KeyboardAndMouse::MOUSE_EVENT_FLAGS,
        mouse_data: u32,
        dx: i32,
        dy: i32,
    ) -> io::Result<()> {
        let input = INPUT {
            r#type: INPUT_MOUSE,
            Anonymous: INPUT_0 {
                mi: MOUSEINPUT {
                    dx,
                    dy,
                    mouseData: mouse_data,
                    dwFlags: flags,
                    time: 0,
                    dwExtraInfo: GOLEM_EXTRA_INFO,
                },
            },
        };
        Self::send_one(input)
    }

    fn key_event(code: InputCode, down: bool) -> io::Result<()> {
        let vk = code.to_win_vk();
        // SAFETY: `MapVirtualKeyW` is a pure read-only keyboard layout lookup.
        let scan = unsafe { MapVirtualKeyW(u32::from(vk), MAPVK_VK_TO_VSC) } as u16;
        let mut flags = KEYEVENTF_SCANCODE;
        if is_extended_key(code) {
            flags |= KEYEVENTF_EXTENDEDKEY;
        }
        if !down {
            flags |= KEYEVENTF_KEYUP;
        }
        let input = INPUT {
            r#type: INPUT_KEYBOARD,
            Anonymous: INPUT_0 {
                ki: KEYBDINPUT {
                    wVk: if scan == 0 {
                        VIRTUAL_KEY(vk)
                    } else {
                        VIRTUAL_KEY(0)
                    },
                    wScan: scan,
                    dwFlags: if scan == 0 {
                        if down {
                            windows::Win32::UI::Input::KeyboardAndMouse::KEYBD_EVENT_FLAGS(0)
                        } else {
                            KEYEVENTF_KEYUP
                        }
                    } else {
                        flags
                    },
                    time: 0,
                    dwExtraInfo: GOLEM_EXTRA_INFO,
                },
            },
        };
        Self::send_one(input)
    }
}

impl InputInjector for WinSendInputInjector {
    fn emit_down(&self, code: InputCode) -> io::Result<()> {
        match code {
            InputCode::Lmb => Self::mouse_event(MOUSEEVENTF_LEFTDOWN, 0, 0, 0),
            InputCode::Rmb => Self::mouse_event(MOUSEEVENTF_RIGHTDOWN, 0, 0, 0),
            InputCode::Mmb => Self::mouse_event(MOUSEEVENTF_MIDDLEDOWN, 0, 0, 0),
            InputCode::Mouse4 => Self::mouse_event(MOUSEEVENTF_XDOWN, 1, 0, 0),
            InputCode::Mouse5 => Self::mouse_event(MOUSEEVENTF_XDOWN, 2, 0, 0),
            _ => Self::key_event(code, true),
        }
    }

    fn emit_up(&self, code: InputCode) -> io::Result<()> {
        match code {
            InputCode::Lmb => Self::mouse_event(MOUSEEVENTF_LEFTUP, 0, 0, 0),
            InputCode::Rmb => Self::mouse_event(MOUSEEVENTF_RIGHTUP, 0, 0, 0),
            InputCode::Mmb => Self::mouse_event(MOUSEEVENTF_MIDDLEUP, 0, 0, 0),
            InputCode::Mouse4 => Self::mouse_event(MOUSEEVENTF_XUP, 1, 0, 0),
            InputCode::Mouse5 => Self::mouse_event(MOUSEEVENTF_XUP, 2, 0, 0),
            _ => Self::key_event(code, false),
        }
    }

    fn emit_move_rel(&self, dx: i32, dy: i32) -> io::Result<()> {
        Self::mouse_event(MOUSEEVENTF_MOVE, 0, dx, dy)
    }

    fn emit_scroll(&self, delta: i32) -> io::Result<()> {
        Self::mouse_event(MOUSEEVENTF_WHEEL, (delta * 120) as u32, 0, 0)
    }

    fn diagnostics(&self) -> BackendDiagnostics {
        BackendDiagnostics {
            injector_name: "Win32 SendInput (ScanCode)".into(),
            injector_ready: true,
            hotkey_listener_ready: true,
            hint: None,
        }
    }
}

pub struct WinFocusObserver;

impl FocusObserver for WinFocusObserver {
    fn focused_window(&self) -> Option<String> {
        // SAFETY: `GetForegroundWindow` and `GetWindowTextW` are standard Win32 queries
        // writing into a bounded stack buffer.
        unsafe {
            let hwnd = GetForegroundWindow();
            if hwnd.is_invalid() {
                return None;
            }
            let mut buf = [0u16; 256];
            let len = GetWindowTextW(hwnd, &mut buf);
            if len <= 0 {
                return None;
            }
            Some(String::from_utf16_lossy(&buf[..len as usize]))
        }
    }
}

/// Active-only 1 ms multimedia timer period guard (restored immediately when idle).
pub struct WinTimerBoost;

impl WinTimerBoost {
    pub fn acquire() -> Self {
        // SAFETY: Paired with `timeEndPeriod(1)` in `Drop`.
        unsafe {
            let _ = timeBeginPeriod(1);
        }
        Self
    }
}

impl Drop for WinTimerBoost {
    fn drop(&mut self) {
        // SAFETY: Matches `timeBeginPeriod(1)` called in `acquire`.
        unsafe {
            let _ = timeEndPeriod(1);
        }
    }
}

/// The hook procedures only queue events here. Blocking inside a low-level hook stalls all input,
/// including our own `SendInput` calls.
static HOOK_EVENTS: OnceLock<Mutex<Option<mpsc::Sender<GlobalInputEvent>>>> = OnceLock::new();

fn dispatch_hook(ev: GlobalInputEvent) {
    if let Some(lock) = HOOK_EVENTS.get()
        && let Ok(guard) = lock.lock()
        && let Some(tx) = guard.as_ref()
    {
        let _ = tx.send(ev);
    }
}

unsafe extern "system" fn kb_hook_proc(code: i32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    if code >= 0 {
        // SAFETY: For `code >= 0`, `lparam` points to a valid `KBDLLHOOKSTRUCT`.
        let info = unsafe { &*(lparam.0 as *const KBDLLHOOKSTRUCT) };
        if info.dwExtraInfo != GOLEM_EXTRA_INFO {
            let msg = wparam.0 as u32;
            let pressed = match msg {
                WM_KEYDOWN | WM_SYSKEYDOWN => Some(true),
                WM_KEYUP | WM_SYSKEYUP => Some(false),
                _ => None,
            };
            if let Some(pressed) = pressed
                && let Some(key) = InputCode::from_win_vk(info.vkCode as u16)
            {
                dispatch_hook(GlobalInputEvent { code: key, pressed });
            }
        }
    }
    // SAFETY: Forwarding to next hook per Win32 low-level hook contract.
    unsafe { CallNextHookEx(Some(HHOOK::default()), code, wparam, lparam) }
}

unsafe extern "system" fn mouse_hook_proc(code: i32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    if code >= 0 {
        // SAFETY: For `code >= 0`, `lparam` points to a valid `MSLLHOOKSTRUCT`.
        let info = unsafe { &*(lparam.0 as *const MSLLHOOKSTRUCT) };
        if info.dwExtraInfo != GOLEM_EXTRA_INFO {
            let msg = wparam.0 as u32;
            let xbutton = ((info.mouseData >> 16) & 0xFFFF) as u16;
            let ev = match msg {
                WM_LBUTTONDOWN => Some((InputCode::Lmb, true)),
                WM_LBUTTONUP => Some((InputCode::Lmb, false)),
                WM_RBUTTONDOWN => Some((InputCode::Rmb, true)),
                WM_RBUTTONUP => Some((InputCode::Rmb, false)),
                WM_MBUTTONDOWN => Some((InputCode::Mmb, true)),
                WM_MBUTTONUP => Some((InputCode::Mmb, false)),
                WM_XBUTTONDOWN => Some((
                    if xbutton == 2 {
                        InputCode::Mouse5
                    } else {
                        InputCode::Mouse4
                    },
                    true,
                )),
                WM_XBUTTONUP => Some((
                    if xbutton == 2 {
                        InputCode::Mouse5
                    } else {
                        InputCode::Mouse4
                    },
                    false,
                )),
                _ => None,
            };
            if let Some((btn, pressed)) = ev {
                dispatch_hook(GlobalInputEvent { code: btn, pressed });
            }
        }
    }
    // SAFETY: Forwarding to next hook per Win32 low-level hook contract.
    unsafe { CallNextHookEx(Some(HHOOK::default()), code, wparam, lparam) }
}

pub struct WinHookHandle {
    thread_id: Arc<AtomicU32>,
    thread: Option<JoinHandle<()>>,
    dispatcher: Option<JoinHandle<()>>,
}

impl WinHookHandle {
    pub fn start(on_event: Arc<dyn Fn(GlobalInputEvent) + Send + Sync>) -> Option<Self> {
        let (tx, rx) = mpsc::channel();
        let dispatcher = thread::Builder::new()
            .name("golem-hotkeys".into())
            .spawn(move || rx.into_iter().for_each(|ev| on_event(ev)))
            .ok()?;
        let slot = HOOK_EVENTS.get_or_init(|| Mutex::new(None));
        if let Ok(mut g) = slot.lock() {
            *g = Some(tx);
        }
        let thread_id = Arc::new(AtomicU32::new(0));
        let tid_bg = Arc::clone(&thread_id);
        let thread = thread::Builder::new()
            .name("golem-win-hooks".into())
            .spawn(move || {
                // SAFETY: Standard Win32 hook registration & message loop on a dedicated thread.
                unsafe {
                    tid_bg.store(GetCurrentThreadId(), Ordering::Release);
                    let kb = SetWindowsHookExW(WH_KEYBOARD_LL, Some(kb_hook_proc), None, 0).ok();
                    let ms = SetWindowsHookExW(WH_MOUSE_LL, Some(mouse_hook_proc), None, 0).ok();
                    let mut msg = MSG::default();
                    while GetMessageW(&mut msg, None, 0, 0).as_bool() {
                        let _ = TranslateMessage(&msg);
                        DispatchMessageW(&msg);
                    }
                    if let Some(h) = kb {
                        let _ = UnhookWindowsHookEx(h);
                    }
                    if let Some(h) = ms {
                        let _ = UnhookWindowsHookEx(h);
                    }
                }
            })
            .ok()?;

        Some(Self {
            thread_id,
            thread: Some(thread),
            dispatcher: Some(dispatcher),
        })
    }
}

impl Drop for WinHookHandle {
    fn drop(&mut self) {
        let tid = self.thread_id.load(Ordering::Acquire);
        if tid != 0 {
            // SAFETY: Posting `WM_QUIT` terminates our dedicated hook thread's `GetMessageW` loop.
            unsafe {
                let _ = PostThreadMessageW(tid, WM_QUIT, WPARAM(0), LPARAM(0));
            }
        }
        if let Some(h) = self.thread.take() {
            let _ = h.join();
        }
        if let Some(slot) = HOOK_EVENTS.get()
            && let Ok(mut g) = slot.lock()
        {
            *g = None;
        }
        if let Some(h) = self.dispatcher.take() {
            let _ = h.join();
        }
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use windows::Win32::UI::Input::KeyboardAndMouse::{
        GetAsyncKeyState, GetKeyState, KEYBD_EVENT_FLAGS, VK_NUMLOCK, VK_NUMPAD8, VK_UP,
    };

    use super::*;

    fn raw_key(vk: VIRTUAL_KEY, flags: KEYBD_EVENT_FLAGS) {
        WinSendInputInjector::send_one(INPUT {
            r#type: INPUT_KEYBOARD,
            Anonymous: INPUT_0 {
                ki: KEYBDINPUT {
                    wVk: vk,
                    dwFlags: flags,
                    ..Default::default()
                },
            },
        })
        .expect("SendInput");
        thread::sleep(Duration::from_millis(50));
    }

    fn is_down(vk: VIRTUAL_KEY) -> bool {
        // SAFETY: Read-only key state query.
        unsafe { GetAsyncKeyState(i32::from(vk.0)) < 0 }
    }

    #[test]
    #[ignore = "presses real keys, run in CI"]
    fn arrow_keys_are_not_sent_as_numpad_keys() {
        // SAFETY: Read-only key state query.
        let num_lock_on = unsafe { GetKeyState(i32::from(VK_NUMLOCK.0)) & 1 != 0 };
        if !num_lock_on {
            raw_key(VK_NUMLOCK, KEYBD_EVENT_FLAGS(0));
            raw_key(VK_NUMLOCK, KEYEVENTF_KEYUP);
        }
        let injector = WinSendInputInjector::new();
        injector.emit_down(InputCode::Up).expect("down");
        thread::sleep(Duration::from_millis(50));
        let (up, numpad) = (is_down(VK_UP), is_down(VK_NUMPAD8));
        injector.emit_up(InputCode::Up).expect("up");
        assert!(up && !numpad, "VK_UP {up}, VK_NUMPAD8 {numpad}");
    }

    #[test]
    #[ignore = "presses real keys, run in CI"]
    fn hooks_report_real_keys_and_skip_our_own() {
        let (tx, rx) = mpsc::channel();
        let hooks = WinHookHandle::start(Arc::new(move |ev| {
            let _ = tx.send((ev.code, ev.pressed));
        }))
        .expect("hooks");
        thread::sleep(Duration::from_millis(200));
        let injector = WinSendInputInjector::new();
        injector.emit_down(InputCode::F9).expect("down");
        injector.emit_up(InputCode::F9).expect("up");
        let f8 = VIRTUAL_KEY(InputCode::F8.to_win_vk());
        raw_key(f8, KEYBD_EVENT_FLAGS(0));
        raw_key(f8, KEYEVENTF_KEYUP);
        drop(hooks);
        assert_eq!(
            rx.iter().collect::<Vec<_>>(),
            vec![(InputCode::F8, true), (InputCode::F8, false)]
        );
    }
}

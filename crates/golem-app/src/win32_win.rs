//! Pure-Rust native Windows 10/11 window host (`windows` crate):
//! - Per-Monitor DPI v2 aware
//! - Native DWM dark/light title bar (`DWMWA_USE_IMMERSIVE_DARK_MODE`, caption/border/text colors)
//! - Live `WM_SETTINGCHANGE` (`ImmersiveColorSet`) theme sync
//! - Software `tiny-skia` blit via `SetDIBitsToDevice`

use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::Ordering;

use golem_core::storage::{default_config_path, load_or_default, save_config};
use golem_core::{InputCode, Palette, ThemeMode};
use golem_engine::PlatformSession;
use golem_ui::{DEFAULT_HEIGHT, DEFAULT_WIDTH, Fonts, UiState, render_ui};
use tiny_skia::Pixmap;
use windows::Win32::Foundation::{
    CloseHandle, ERROR_ALREADY_EXISTS, GetLastError, HWND, LPARAM, LRESULT, RECT, WAIT_OBJECT_0,
    WPARAM,
};
use windows::Win32::Graphics::Dwm::{
    DWMWA_BORDER_COLOR, DWMWA_CAPTION_COLOR, DWMWA_TEXT_COLOR, DWMWA_USE_IMMERSIVE_DARK_MODE,
    DwmSetWindowAttribute,
};
use windows::Win32::Graphics::Gdi::{
    BI_RGB, BITMAPINFO, BITMAPINFOHEADER, BeginPaint, DIB_RGB_COLORS, EndPaint, InvalidateRect,
    PAINTSTRUCT, SetDIBitsToDevice,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Threading::{
    CreateMutexW, OpenProcess, PROCESS_SYNCHRONIZE, WaitForSingleObject,
};
use windows::Win32::UI::HiDpi::GetDpiForWindow;
use windows::Win32::UI::WindowsAndMessaging::{
    CREATESTRUCTW, CW_USEDEFAULT, CreateWindowExW, DefWindowProcW, DispatchMessageW, FindWindowW,
    GWLP_USERDATA, GetClientRect, GetMessageW, GetWindowLongPtrW, GetWindowThreadProcessId,
    IDC_ARROW, LoadCursorW, LoadIconW, MSG, PostMessageW, PostQuitMessage, RegisterClassW,
    SW_RESTORE, SW_SHOW, SetForegroundWindow, SetWindowLongPtrW, ShowWindow, TranslateMessage,
    WINDOW_EX_STYLE, WM_APP, WM_CLOSE, WM_DESTROY, WM_DPICHANGED, WM_ERASEBKGND, WM_KEYDOWN,
    WM_LBUTTONDOWN, WM_MBUTTONDOWN, WM_MOUSEMOVE, WM_NCCREATE, WM_PAINT, WM_RBUTTONDOWN,
    WM_SETTINGCHANGE, WM_SIZE, WM_XBUTTONDOWN, WNDCLASSW, WS_OVERLAPPEDWINDOW,
};
use windows::core::{PCWSTR, w};

use crate::theme_os::detect_system_theme;

const WM_GOLEM_WAKE: u32 = WM_APP + 1;
const WINDOW_CLASS: PCWSTR = w!("GolemMacroWindow");
const QUIT_TIMEOUT_MS: u32 = 5000;

/// Returns `false` and focuses the existing window if Golem Macro is already open.
fn claim_single_instance() -> bool {
    // SAFETY: Plain Win32 calls with static strings. The mutex handle is kept open on purpose, so
    // Windows releases it when the process exits.
    unsafe {
        let mutex = CreateMutexW(None, false, w!("Local\\GolemMacroSingleInstance"));
        if mutex.is_err() || GetLastError() != ERROR_ALREADY_EXISTS {
            return true;
        }
        if let Ok(hwnd) = FindWindowW(WINDOW_CLASS, None) {
            let _ = ShowWindow(hwnd, SW_RESTORE);
            let _ = SetForegroundWindow(hwnd);
        }
        false
    }
}

/// Closes the running instance and waits for its process to exit.
pub fn quit_running_instance() -> Result<(), String> {
    // SAFETY: Plain Win32 calls with static strings and live locals. The process handle is opened
    // before the close request and closed exactly once.
    unsafe {
        let hwnd = FindWindowW(WINDOW_CLASS, None)
            .map_err(|_| "could not reach running instance (not running)".to_string())?;
        let mut pid = 0;
        GetWindowThreadProcessId(hwnd, Some(&mut pid));
        let process = OpenProcess(PROCESS_SYNCHRONIZE, false, pid)
            .map_err(|err| format!("could not open the running instance ({err})"))?;
        let posted = PostMessageW(Some(hwnd), WM_CLOSE, WPARAM(0), LPARAM(0));
        let exited =
            posted.is_ok() && WaitForSingleObject(process, QUIT_TIMEOUT_MS) == WAIT_OBJECT_0;
        let _ = CloseHandle(process);
        posted.map_err(|err| format!("could not ask the running instance to quit ({err})"))?;
        if exited {
            Ok(())
        } else {
            Err("the running instance did not quit in time".into())
        }
    }
}

struct WinAppState {
    hwnd: HWND,
    fonts: Fonts,
    ui: UiState,
    session: PlatformSession,
    config_path: Option<PathBuf>,
    pixmap: Option<Pixmap>,
    bgra: Vec<u8>,
    dpi: u32,
}

impl WinAppState {
    fn scale(&self) -> f32 {
        (self.dpi as f32 / 96.0).max(1.0)
    }

    fn save_if_dirty(&mut self) {
        if self.ui.config_dirty {
            if let Some(ref path) = self.config_path {
                let _ = save_config(path, &self.ui.config);
            }
            self.ui.config_dirty = false;
        }
    }

    fn apply_dwm_theme(&self) {
        let dark: i32 = i32::from(self.ui.theme == ThemeMode::Dark);
        let pal = Palette::for_mode(self.ui.theme);
        let caption = pal.panel.to_colorref();
        let border = pal.line.to_colorref();
        let text = pal.text.to_colorref();
        // SAFETY: Valid `HWND` and properly sized DWM attributes for Windows 10/11.
        unsafe {
            let _ = DwmSetWindowAttribute(
                self.hwnd,
                DWMWA_USE_IMMERSIVE_DARK_MODE,
                (&dark as *const i32).cast(),
                std::mem::size_of::<i32>() as u32,
            );
            let _ = DwmSetWindowAttribute(
                self.hwnd,
                DWMWA_CAPTION_COLOR,
                (&caption as *const u32).cast(),
                std::mem::size_of::<u32>() as u32,
            );
            let _ = DwmSetWindowAttribute(
                self.hwnd,
                DWMWA_BORDER_COLOR,
                (&border as *const u32).cast(),
                std::mem::size_of::<u32>() as u32,
            );
            let _ = DwmSetWindowAttribute(
                self.hwnd,
                DWMWA_TEXT_COLOR,
                (&text as *const u32).cast(),
                std::mem::size_of::<u32>() as u32,
            );
        }
    }

    fn request_paint(&self) {
        // SAFETY: `self.hwnd` is a valid live window handle.
        unsafe {
            let _ = InvalidateRect(Some(self.hwnd), None, false);
        }
    }

    fn paint(&mut self) {
        let mut rect = RECT::default();
        // SAFETY: `GetClientRect` fills `rect` for our valid `HWND`.
        unsafe {
            let _ = GetClientRect(self.hwnd, &mut rect);
        }
        let pw = (rect.right - rect.left).max(1) as u32;
        let ph = (rect.bottom - rect.top).max(1) as u32;

        if self
            .pixmap
            .as_ref()
            .is_none_or(|p| p.width() != pw || p.height() != ph)
        {
            self.pixmap = Pixmap::new(pw, ph);
        }
        let scale = self.scale();
        let Some(ref mut pixmap) = self.pixmap else {
            return;
        };

        let runtime = self.session.engine.runtime_snapshot();
        render_ui(pixmap, &self.fonts, scale, &mut self.ui, &runtime);

        let src = pixmap.data();
        self.bgra.resize(src.len(), 0);
        for (s, d) in src
            .as_chunks::<4>()
            .0
            .iter()
            .zip(self.bgra.as_chunks_mut::<4>().0)
        {
            d[0] = s[2];
            d[1] = s[1];
            d[2] = s[0];
            d[3] = s[3];
        }

        let bmi = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: pw as i32,
                biHeight: -(ph as i32), // top-down DIB
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB.0,
                ..Default::default()
            },
            ..Default::default()
        };

        let mut ps = PAINTSTRUCT::default();
        // SAFETY: Standard Win32 `BeginPaint` / `SetDIBitsToDevice` / `EndPaint` pair.
        unsafe {
            let hdc = BeginPaint(self.hwnd, &mut ps);
            if !hdc.is_invalid() {
                SetDIBitsToDevice(
                    hdc,
                    0,
                    0,
                    pw,
                    ph,
                    0,
                    0,
                    0,
                    ph,
                    self.bgra.as_ptr().cast(),
                    &bmi,
                    DIB_RGB_COLORS,
                );
            }
            let _ = EndPaint(self.hwnd, &ps);
        }
    }
}

pub fn run(theme: ThemeMode) -> Result<(), String> {
    if !claim_single_instance() {
        return Ok(());
    }

    let config_path = default_config_path();
    let config = config_path
        .as_deref()
        .map_or_else(golem_core::AppConfig::starter, load_or_default);

    // SAFETY: Standard Win32 class registration, window creation, and message loop.
    unsafe {
        let hinstance = GetModuleHandleW(None).map_err(|e| format!("GetModuleHandleW: {e}"))?;
        let wc = WNDCLASSW {
            lpfnWndProc: Some(wnd_proc),
            hInstance: hinstance.into(),
            hCursor: LoadCursorW(None, IDC_ARROW).unwrap_or_default(),
            hIcon: LoadIconW(
                Some(hinstance.into()),
                PCWSTR(std::ptr::without_provenance::<u16>(1)),
            )
            .unwrap_or_default(),
            lpszClassName: WINDOW_CLASS,
            ..Default::default()
        };
        RegisterClassW(&wc);

        let hwnd_slot = Arc::new(std::sync::atomic::AtomicIsize::new(0));
        let hwnd_wake = Arc::clone(&hwnd_slot);
        let wake_fn: Arc<dyn Fn() + Send + Sync> = Arc::new(move || {
            let raw = hwnd_wake.load(Ordering::Acquire);
            if raw != 0 {
                let _ = PostMessageW(
                    Some(HWND(raw as *mut _)),
                    WM_GOLEM_WAKE,
                    WPARAM(0),
                    LPARAM(0),
                );
            }
        });

        let session = PlatformSession::start(config.clone(), Some(wake_fn));
        let mut state = Box::new(WinAppState {
            hwnd: HWND::default(),
            fonts: Fonts::load(),
            ui: UiState::new(config, theme),
            session,
            config_path,
            pixmap: None,
            bgra: Vec::new(),
            dpi: 96,
        });

        let state_ptr = (&mut *state) as *mut WinAppState;
        let hwnd = CreateWindowExW(
            WINDOW_EX_STYLE(0),
            WINDOW_CLASS,
            w!("Golem Macro"),
            WS_OVERLAPPEDWINDOW,
            CW_USEDEFAULT,
            CW_USEDEFAULT,
            DEFAULT_WIDTH as i32,
            DEFAULT_HEIGHT as i32,
            None,
            None,
            Some(hinstance.into()),
            Some(state_ptr.cast()),
        )
        .map_err(|e| format!("CreateWindowExW: {e}"))?;

        state.hwnd = hwnd;
        let dpi = GetDpiForWindow(hwnd);
        if dpi >= 96 {
            state.dpi = dpi;
        }
        hwnd_slot.store(hwnd.0 as isize, Ordering::Release);
        state.apply_dwm_theme();

        let _ = ShowWindow(hwnd, SW_SHOW);

        let mut msg = MSG::default();
        while GetMessageW(&mut msg, None, 0, 0).as_bool() {
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }

        state.save_if_dirty();
        state.session.engine.panic_stop();
    }
    Ok(())
}

unsafe extern "system" fn wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    if msg == WM_NCCREATE {
        // SAFETY: `lparam` points to `CREATESTRUCTW` during `WM_NCCREATE`.
        let cs = unsafe { &*(lparam.0 as *const CREATESTRUCTW) };
        unsafe {
            SetWindowLongPtrW(hwnd, GWLP_USERDATA, cs.lpCreateParams as isize);
        }
        return unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) };
    }

    // SAFETY: Pointer stored in `GWLP_USERDATA` remains valid for the entire message loop in `run`.
    let ptr = unsafe { GetWindowLongPtrW(hwnd, GWLP_USERDATA) } as *mut WinAppState;
    if ptr.is_null() {
        return unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) };
    }
    let state = unsafe { &mut *ptr };

    match msg {
        WM_ERASEBKGND => LRESULT(1),
        WM_PAINT => {
            state.paint();
            LRESULT(0)
        }
        WM_SIZE => {
            state.request_paint();
            LRESULT(0)
        }
        WM_DPICHANGED => {
            state.dpi = (wparam.0 & 0xFFFF) as u32;
            state.request_paint();
            LRESULT(0)
        }
        WM_SETTINGCHANGE => {
            state.ui.theme = detect_system_theme();
            state.apply_dwm_theme();
            state.request_paint();
            LRESULT(0)
        }
        WM_GOLEM_WAKE => {
            if state.ui.poll_capture(&state.session.engine) {
                state.save_if_dirty();
            }
            if state.session.engine.quit_flag().load(Ordering::Acquire) {
                unsafe { PostQuitMessage(0) };
            } else {
                state.request_paint();
            }
            LRESULT(0)
        }
        WM_MOUSEMOVE => {
            let x = (lparam.0 as i16) as f32 / state.scale();
            let y = ((lparam.0 >> 16) as i16) as f32 / state.scale();
            if state.ui.handle_pointer_move(x, y) {
                state.request_paint();
            }
            LRESULT(0)
        }
        WM_LBUTTONDOWN | WM_RBUTTONDOWN | WM_MBUTTONDOWN | WM_XBUTTONDOWN => {
            let x = (lparam.0 as i16) as f32 / state.scale();
            let y = ((lparam.0 >> 16) as i16) as f32 / state.scale();
            let btn = match msg {
                WM_LBUTTONDOWN => InputCode::Lmb,
                WM_RBUTTONDOWN => InputCode::Rmb,
                WM_MBUTTONDOWN => InputCode::Mmb,
                _ => {
                    if ((wparam.0 >> 16) & 0xFFFF) == 2 {
                        InputCode::Mouse5
                    } else {
                        InputCode::Mouse4
                    }
                }
            };
            if state
                .ui
                .handle_pointer_click(x, y, btn, &state.session.engine)
            {
                state.save_if_dirty();
                state.apply_dwm_theme();
                state.request_paint();
            }
            LRESULT(0)
        }
        WM_KEYDOWN => {
            let is_repeat = lparam.0 & (1 << 30) != 0;
            if let Some(code) = InputCode::from_win_vk(wparam.0 as u16)
                && (!is_repeat || matches!(code, InputCode::Up | InputCode::Down))
            {
                if code == InputCode::Escape
                    && !state.ui.show_shortcuts
                    && state.ui.capture.is_none()
                {
                    unsafe { PostQuitMessage(0) };
                    return LRESULT(0);
                }
                if state.ui.handle_window_key(code, &state.session.engine) {
                    state.save_if_dirty();
                    state.request_paint();
                }
            }
            LRESULT(0)
        }
        WM_CLOSE => {
            state.save_if_dirty();
            state.session.engine.panic_stop();
            unsafe { PostQuitMessage(0) };
            LRESULT(0)
        }
        WM_DESTROY => {
            unsafe { PostQuitMessage(0) };
            LRESULT(0)
        }
        _ => unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) },
    }
}

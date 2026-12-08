//! `golem-engine`: pure-Rust macro scheduler, OS input injectors, global hotkey listeners,
//! window focus observer, and CLI IPC.

pub mod backend;
#[cfg(target_os = "linux")]
pub mod linux;
pub mod runtime;
#[cfg(target_os = "windows")]
pub mod windows_os;

use std::sync::Arc;
#[cfg(target_os = "linux")]
use std::sync::atomic::AtomicBool;

use golem_core::AppConfig;

pub use backend::{
    BackendDiagnostics, DryRunInjector, FocusObserver, GlobalInputEvent, InputInjector,
    MockInjector, NullFocusObserver, RecordedOp,
};
pub use runtime::{ActiveMacroSnapshot, MacroEngine, RuntimeSnapshot};

/// Keeps OS listener & IPC background threads alive for the lifetime of the GUI session.
pub struct PlatformSession {
    pub engine: Arc<MacroEngine>,
    #[cfg(target_os = "linux")]
    _evdev: Option<linux::EvdevListenerHandle>,
    #[cfg(target_os = "linux")]
    _ipc: Option<linux::IpcServerHandle>,
    #[cfg(target_os = "windows")]
    _hooks: Option<windows_os::WinHookHandle>,
}

impl PlatformSession {
    pub fn start(config: AppConfig, wake_ui: Option<Arc<dyn Fn() + Send + Sync>>) -> Self {
        #[cfg(target_os = "linux")]
        {
            let hotkeys_ready = Arc::new(AtomicBool::new(false));
            let injector: Arc<dyn InputInjector> = match linux::UinputInjector::open(Arc::clone(
                &hotkeys_ready,
            )) {
                Ok(u) => Arc::new(u),
                Err(err) => Arc::new(DryRunInjector::new(format!(
                    "/dev/uinput unavailable ({err}) — run ./packaging/linux/install.sh --uinput or test in Test Pad"
                ))),
            };
            let focus: Arc<dyn FocusObserver> = Arc::new(linux::NiriFocusObserver::from_env());
            let engine = Arc::new(MacroEngine::new(config, injector, focus, wake_ui));

            let eng_ev = Arc::clone(&engine);
            let evdev = linux::EvdevListenerHandle::start(
                hotkeys_ready,
                Arc::new(move |ev| eng_ev.handle_global_input(ev)),
            );

            let eng_ipc = Arc::clone(&engine);
            let ipc =
                linux::IpcServerHandle::start(Arc::new(move |cmd| eng_ipc.handle_ipc_command(cmd)));

            Self {
                engine,
                _evdev: evdev,
                _ipc: ipc,
            }
        }

        #[cfg(target_os = "windows")]
        {
            let injector: Arc<dyn InputInjector> =
                Arc::new(windows_os::WinSendInputInjector::new());
            let focus: Arc<dyn FocusObserver> = Arc::new(windows_os::WinFocusObserver);
            let engine = Arc::new(MacroEngine::new(config, injector, focus, wake_ui));

            let eng_hk = Arc::clone(&engine);
            let hooks = windows_os::WinHookHandle::start(Arc::new(move |ev| {
                eng_hk.handle_global_input(ev)
            }));

            Self {
                engine,
                _hooks: hooks,
            }
        }

        #[cfg(not(any(target_os = "linux", target_os = "windows")))]
        {
            let injector: Arc<dyn InputInjector> = Arc::new(DryRunInjector::new("Unsupported OS"));
            let focus: Arc<dyn FocusObserver> = Arc::new(NullFocusObserver);
            let engine = Arc::new(MacroEngine::new(config, injector, focus, wake_ui));
            Self { engine }
        }
    }
}

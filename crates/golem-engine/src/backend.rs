//! Platform-agnostic traits for input injection, active-window observation, and global triggers.

use std::sync::Mutex;

use golem_core::InputCode;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct GlobalInputEvent {
    pub code: InputCode,
    pub pressed: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BackendDiagnostics {
    pub injector_name: String,
    pub injector_ready: bool,
    pub hotkey_listener_ready: bool,
    pub hint: Option<String>,
}

pub trait InputInjector: Send + Sync {
    fn emit_down(&self, code: InputCode) -> std::io::Result<()>;
    fn emit_up(&self, code: InputCode) -> std::io::Result<()>;
    fn emit_move_rel(&self, dx: i32, dy: i32) -> std::io::Result<()>;
    fn emit_scroll(&self, delta: i32) -> std::io::Result<()>;
    fn diagnostics(&self) -> BackendDiagnostics;
}

pub trait FocusObserver: Send + Sync {
    /// Returns a string describing the currently focused window (e.g., `"Minecraft* 1.21"`),
    /// or `None` if unavailable.
    fn focused_window(&self) -> Option<String>;

    /// Whether this desktop can report the focused window at all.
    fn is_available(&self) -> bool {
        true
    }
}

/// Fallback injector used when OS virtual-input permissions aren't configured yet.
/// Lets the UI and built-in Test Pad work without crashing.
pub struct DryRunInjector {
    reason: String,
}

impl DryRunInjector {
    pub fn new(reason: impl Into<String>) -> Self {
        Self {
            reason: reason.into(),
        }
    }
}

impl InputInjector for DryRunInjector {
    fn emit_down(&self, _code: InputCode) -> std::io::Result<()> {
        Ok(())
    }

    fn emit_up(&self, _code: InputCode) -> std::io::Result<()> {
        Ok(())
    }

    fn emit_move_rel(&self, _dx: i32, _dy: i32) -> std::io::Result<()> {
        Ok(())
    }

    fn emit_scroll(&self, _delta: i32) -> std::io::Result<()> {
        Ok(())
    }

    fn diagnostics(&self) -> BackendDiagnostics {
        BackendDiagnostics {
            injector_name: "Dry-Run (no OS permission)".into(),
            injector_ready: false,
            hotkey_listener_ready: false,
            hint: Some(self.reason.clone()),
        }
    }
}

pub struct NullFocusObserver;

impl FocusObserver for NullFocusObserver {
    fn focused_window(&self) -> Option<String> {
        None
    }

    fn is_available(&self) -> bool {
        false
    }
}

/// Recording mock injector for deterministic unit & integration tests.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RecordedOp {
    Down(InputCode),
    Up(InputCode),
    MoveRel(i32, i32),
    Scroll(i32),
}

#[derive(Default)]
pub struct MockInjector {
    pub ops: Mutex<Vec<RecordedOp>>,
}

impl MockInjector {
    pub fn snapshot(&self) -> Vec<RecordedOp> {
        self.ops
            .lock()
            .map(|g| g.clone())
            .unwrap_or_else(|e| e.into_inner().clone())
    }
}

impl InputInjector for MockInjector {
    fn emit_down(&self, code: InputCode) -> std::io::Result<()> {
        if let Ok(mut g) = self.ops.lock() {
            g.push(RecordedOp::Down(code));
        }
        Ok(())
    }

    fn emit_up(&self, code: InputCode) -> std::io::Result<()> {
        if let Ok(mut g) = self.ops.lock() {
            g.push(RecordedOp::Up(code));
        }
        Ok(())
    }

    fn emit_move_rel(&self, dx: i32, dy: i32) -> std::io::Result<()> {
        if let Ok(mut g) = self.ops.lock() {
            g.push(RecordedOp::MoveRel(dx, dy));
        }
        Ok(())
    }

    fn emit_scroll(&self, delta: i32) -> std::io::Result<()> {
        if let Ok(mut g) = self.ops.lock() {
            g.push(RecordedOp::Scroll(delta));
        }
        Ok(())
    }

    fn diagnostics(&self) -> BackendDiagnostics {
        BackendDiagnostics {
            injector_name: "Mock".into(),
            injector_ready: true,
            hotkey_listener_ready: true,
            hint: None,
        }
    }
}

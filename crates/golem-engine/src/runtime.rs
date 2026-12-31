//! High-precision macro execution runtime, live sequence recorder, focus guard,
//! and guaranteed held-key release on stop or drop.

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use golem_core::model::matches_window_filter;
use golem_core::{
    AppConfig, ExecOp, HeldInputLedger, InputCode, JitterRng, MacroDef, Step, TriggerMode,
    compile_cycle, cycle_limit,
};

use crate::backend::{BackendDiagnostics, FocusObserver, GlobalInputEvent, InputInjector};

/// Longest gap between two presses of a held key that still counts as OS auto-repeat.
const KEY_REPEAT_GAP: Duration = Duration::from_millis(1200);

#[derive(Debug, Clone)]
pub struct ActiveMacroSnapshot {
    pub macro_id: String,
    pub macro_name: String,
    pub hits: u64,
    pub paused_by_focus: bool,
    pub elapsed_secs: u64,
}

#[derive(Debug, Clone)]
pub struct RuntimeSnapshot {
    pub active: Vec<ActiveMacroSnapshot>,
    pub recording: bool,
    pub recorded_step_count: usize,
    pub last_focused_window: Option<String>,
    /// `false` when the desktop can't report the focused window, so window filters are ignored.
    pub focus_guard_available: bool,
    pub diagnostics: BackendDiagnostics,
}

struct RunningTask {
    macro_id: String,
    macro_name: String,
    window_filter: String,
    ops: Vec<ExecOp>,
    op_idx: usize,
    cycles_done: u32,
    cycle_limit: Option<u32>,
    is_hold_archetype: bool,
    next_due: Instant,
    started_at: Instant,
    hits: u64,
    paused_by_focus: bool,
    held: Vec<InputCode>,
    rng: JitterRng,
}

struct RecordingState {
    active: bool,
    last_event_at: Option<Instant>,
    steps: Vec<Step>,
}

struct EngineInner {
    config: AppConfig,
    tasks: HashMap<String, RunningTask>,
    ledger: HeldInputLedger,
    recorder: RecordingState,
    capture_target: Option<Arc<Mutex<Option<InputCode>>>>,
    last_focused_window: Option<String>,
    pressed_keys: Vec<(InputCode, Instant)>,
    shutdown: bool,
    wake_ui: Option<Arc<dyn Fn() + Send + Sync>>,
}

pub struct MacroEngine {
    inner: Arc<Mutex<EngineInner>>,
    cv: Arc<Condvar>,
    injector: Arc<dyn InputInjector>,
    emit_gate: Arc<Mutex<()>>,
    focus_guard_available: bool,
    worker: Option<JoinHandle<()>>,
    quit_requested: Arc<AtomicBool>,
}

impl EngineInner {
    /// Tracks physical key state and returns `true` when `ev` is an OS auto-repeat of a held key.
    fn note_key_state(&mut self, ev: GlobalInputEvent, now: Instant) -> bool {
        let idx = self.pressed_keys.iter().position(|(c, _)| *c == ev.code);
        match (idx, ev.pressed) {
            (Some(i), true) => {
                let last = std::mem::replace(&mut self.pressed_keys[i].1, now);
                now.saturating_duration_since(last) < KEY_REPEAT_GAP
            }
            (Some(i), false) => {
                self.pressed_keys.swap_remove(i);
                false
            }
            (None, true) => {
                self.pressed_keys.push((ev.code, now));
                false
            }
            (None, false) => false,
        }
    }
}

/// Emits `ops` in the order the ledger recorded them. The gate is taken before the engine lock is
/// released, so a release from Panic Stop can never overtake an earlier press.
fn emit_ordered(
    guard: MutexGuard<'_, EngineInner>,
    gate: &Mutex<()>,
    injector: &dyn InputInjector,
    ops: impl IntoIterator<Item = ExecOp>,
) {
    let _gate = gate.lock().unwrap_or_else(|e| e.into_inner());
    drop(guard);
    for op in ops {
        let _ = match op {
            ExecOp::Down(code) => injector.emit_down(code),
            ExecOp::Up(code) => injector.emit_up(code),
            ExecOp::MoveRel { dx, dy } => injector.emit_move_rel(dx, dy),
            ExecOp::Scroll { delta } => injector.emit_scroll(delta),
            ExecOp::Wait { .. } | ExecOp::CountHit => Ok(()),
        };
    }
}

impl MacroEngine {
    pub fn new(
        config: AppConfig,
        injector: Arc<dyn InputInjector>,
        focus: Arc<dyn FocusObserver>,
        wake_ui: Option<Arc<dyn Fn() + Send + Sync>>,
    ) -> Self {
        let inner = Arc::new(Mutex::new(EngineInner {
            config,
            tasks: HashMap::new(),
            ledger: HeldInputLedger::new(),
            recorder: RecordingState {
                active: false,
                last_event_at: None,
                steps: Vec::new(),
            },
            capture_target: None,
            last_focused_window: None,
            pressed_keys: Vec::new(),
            shutdown: false,
            wake_ui,
        }));
        let cv = Arc::new(Condvar::new());
        let inner_bg = Arc::clone(&inner);
        let cv_bg = Arc::clone(&cv);
        let inj_bg = Arc::clone(&injector);
        let emit_gate = Arc::new(Mutex::new(()));
        let gate_bg = Arc::clone(&emit_gate);
        let focus_guard_available = focus.is_available();

        let worker = thread::Builder::new()
            .name("golem-scheduler".into())
            .spawn(move || scheduler_loop(inner_bg, cv_bg, inj_bg, gate_bg, focus))
            .ok();

        Self {
            inner,
            cv,
            injector,
            emit_gate,
            focus_guard_available,
            worker,
            quit_requested: Arc::new(AtomicBool::new(false)),
        }
    }

    pub fn quit_flag(&self) -> Arc<AtomicBool> {
        Arc::clone(&self.quit_requested)
    }

    pub fn set_config(&self, config: AppConfig) {
        if let Ok(mut g) = self.inner.lock() {
            g.config = config;
        }
        self.cv.notify_all();
    }

    pub fn config_snapshot(&self) -> AppConfig {
        self.inner
            .lock()
            .map(|g| g.config.clone())
            .unwrap_or_else(|e| e.into_inner().config.clone())
    }

    pub fn runtime_snapshot(&self) -> RuntimeSnapshot {
        let diag = self.injector.diagnostics();
        let Ok(g) = self.inner.lock() else {
            return RuntimeSnapshot {
                active: Vec::new(),
                recording: false,
                recorded_step_count: 0,
                last_focused_window: None,
                focus_guard_available: self.focus_guard_available,
                diagnostics: diag,
            };
        };
        let now = Instant::now();
        let mut active: Vec<ActiveMacroSnapshot> = g
            .tasks
            .values()
            .map(|t| ActiveMacroSnapshot {
                macro_id: t.macro_id.clone(),
                macro_name: t.macro_name.clone(),
                hits: t.hits,
                paused_by_focus: t.paused_by_focus,
                elapsed_secs: now.saturating_duration_since(t.started_at).as_secs(),
            })
            .collect();
        active.sort_by(|a, b| a.macro_name.cmp(&b.macro_name));
        RuntimeSnapshot {
            active,
            recording: g.recorder.active,
            recorded_step_count: g.recorder.steps.len(),
            last_focused_window: g.last_focused_window.clone(),
            focus_guard_available: self.focus_guard_available,
            diagnostics: diag,
        }
    }

    pub fn is_running(&self, macro_id: &str) -> bool {
        self.inner
            .lock()
            .map(|g| g.tasks.contains_key(macro_id))
            .unwrap_or(false)
    }

    pub fn start_macro(&self, macro_def: &MacroDef, window_filter: &str) {
        let now = Instant::now();
        let ops = compile_cycle(&macro_def.kind);
        let limit = cycle_limit(&macro_def.kind);
        let is_hold = matches!(macro_def.kind, golem_core::MacroKind::ToggleHold { .. });
        let seed = now.elapsed().as_nanos() as u64 ^ (macro_def.id.len() as u64).wrapping_mul(31);
        let task = RunningTask {
            macro_id: macro_def.id.clone(),
            macro_name: macro_def.name.clone(),
            window_filter: window_filter.to_string(),
            ops,
            op_idx: 0,
            cycles_done: 0,
            cycle_limit: limit,
            is_hold_archetype: is_hold,
            next_due: now,
            started_at: now,
            hits: 0,
            paused_by_focus: false,
            held: Vec::new(),
            rng: JitterRng::new(seed),
        };
        let wake = {
            let Ok(mut g) = self.inner.lock() else {
                return;
            };
            g.tasks.insert(macro_def.id.clone(), task);
            g.wake_ui.clone()
        };
        self.cv.notify_all();
        if let Some(w) = wake {
            w();
        }
    }

    pub fn stop_macro(&self, macro_id: &str) {
        let Ok(mut g) = self.inner.lock() else {
            return;
        };
        let mut released = Vec::new();
        if let Some(task) = g.tasks.remove(macro_id) {
            for code in task.held {
                let still_held = g.tasks.values().any(|t| t.held.contains(&code));
                if !still_held && g.ledger.mark_up(code) {
                    released.push(code);
                }
            }
            if g.tasks.is_empty() {
                released.extend(g.ledger.release_all());
            }
        }
        let wake = g.wake_ui.clone();
        self.release(g, released);
        self.cv.notify_all();
        if let Some(w) = wake {
            w();
        }
    }

    fn release(&self, guard: MutexGuard<'_, EngineInner>, codes: Vec<InputCode>) {
        emit_ordered(
            guard,
            &self.emit_gate,
            self.injector.as_ref(),
            codes.into_iter().map(ExecOp::Up),
        );
    }

    pub fn toggle_macro(&self, macro_def: &MacroDef, window_filter: &str) -> bool {
        if self.is_running(&macro_def.id) {
            self.stop_macro(&macro_def.id);
            false
        } else {
            self.start_macro(macro_def, window_filter);
            true
        }
    }

    /// Universal Panic Stop: halts all macros, stops recording, and releases every held key/button.
    pub fn panic_stop(&self) {
        let mut g = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        g.tasks.clear();
        g.recorder.active = false;
        let released = g.ledger.release_all();
        let wake = g.wake_ui.clone();
        self.release(g, released);
        self.cv.notify_all();
        if let Some(w) = wake {
            w();
        }
    }

    /// Handles a global input event (from Win32 LL hooks or Linux `/dev/input/event*`).
    pub fn handle_global_input(&self, ev: GlobalInputEvent) {
        let is_repeat = {
            let Ok(mut g) = self.inner.lock() else {
                return;
            };
            g.note_key_state(ev, Instant::now())
        };

        // 1. Check one-shot key capture for UI hotkey/input binding.
        if ev.pressed && !is_repeat {
            let captured = {
                let Ok(mut g) = self.inner.lock() else {
                    return;
                };
                if let Some(slot) = g.capture_target.take() {
                    if let Ok(mut s) = slot.lock() {
                        *s = Some(ev.code);
                    }
                    g.wake_ui.clone()
                } else {
                    None
                }
            };
            if let Some(w) = captured {
                w();
                return;
            }
        }

        // 2. Check Panic Stop key (always wins, even while recording).
        let (panic_key, recording) = {
            let Ok(g) = self.inner.lock() else {
                return;
            };
            (g.config.panic_key, g.recorder.active)
        };
        if ev.pressed && ev.code == panic_key {
            self.panic_stop();
            return;
        }
        if is_repeat {
            return;
        }

        // 3. Live Sequence Recorder mode.
        if recording {
            let wake = {
                let Ok(mut g) = self.inner.lock() else {
                    return;
                };
                if g.recorder.active {
                    let now = Instant::now();
                    if let Some(prev) = g.recorder.last_event_at {
                        let gap_ms = now.saturating_duration_since(prev).as_millis() as u32;
                        if gap_ms >= 15 {
                            g.recorder.steps.push(Step::Wait {
                                ms: gap_ms.min(60_000),
                                jitter_ms: 0,
                            });
                        }
                    }
                    g.recorder.last_event_at = Some(now);
                    g.recorder.steps.push(if ev.pressed {
                        Step::Down(ev.code)
                    } else {
                        Step::Up(ev.code)
                    });
                    g.wake_ui.clone()
                } else {
                    None
                }
            };
            if let Some(w) = wake {
                w();
            }
            return;
        }

        // 4. Match against enabled macros in the active profile.
        let matched: Vec<(MacroDef, String)> = {
            let Ok(g) = self.inner.lock() else {
                return;
            };
            let Some(profile) = g.config.current_profile() else {
                return;
            };
            profile
                .macros
                .iter()
                .filter(|m| m.enabled && m.trigger == Some(ev.code))
                .map(|m| (m.clone(), profile.window_filter.clone()))
                .collect()
        };

        for (m, filter) in matched {
            match m.trigger_mode {
                TriggerMode::Toggle => {
                    if ev.pressed {
                        self.toggle_macro(&m, &filter);
                    }
                }
                TriggerMode::Hold => {
                    if ev.pressed {
                        if !self.is_running(&m.id) {
                            self.start_macro(&m, &filter);
                        }
                    } else {
                        self.stop_macro(&m.id);
                    }
                }
                TriggerMode::Once => {
                    if ev.pressed {
                        self.start_macro(&m, &filter);
                    }
                }
            }
        }
    }

    /// Starts capturing the next global key/mouse press into a shared slot (for UI hotkey picker).
    pub fn arm_capture(&self) -> Arc<Mutex<Option<InputCode>>> {
        let slot = Arc::new(Mutex::new(None));
        if let Ok(mut g) = self.inner.lock() {
            g.capture_target = Some(Arc::clone(&slot));
        }
        slot
    }

    pub fn start_recording(&self) {
        self.panic_stop();
        let wake = {
            let Ok(mut g) = self.inner.lock() else {
                return;
            };
            g.recorder.active = true;
            g.recorder.last_event_at = None;
            g.recorder.steps.clear();
            g.wake_ui.clone()
        };
        if let Some(w) = wake {
            w();
        }
    }

    /// Stops recording and collapses clean `Down(k) -> Wait(d) -> Up(k)` triples into `Tap`.
    pub fn stop_recording(&self) -> Vec<Step> {
        let (raw, wake) = {
            let Ok(mut g) = self.inner.lock() else {
                return Vec::new();
            };
            g.recorder.active = false;
            g.recorder.last_event_at = None;
            (std::mem::take(&mut g.recorder.steps), g.wake_ui.clone())
        };
        if let Some(w) = wake {
            w();
        }
        compact_recorded_steps(&raw)
    }

    /// Processes a single-line IPC / CLI command (`toggle <name>`, `start <name>`, `stop`, `list`, `quit`).
    pub fn handle_ipc_command(&self, cmd: &str) -> String {
        let trimmed = cmd.trim();
        let (verb, arg) = trimmed
            .split_once(char::is_whitespace)
            .map_or((trimmed, ""), |(v, a)| (v, a.trim()));

        match verb.to_ascii_lowercase().as_str() {
            "stop" | "panic" => {
                if arg.is_empty() {
                    self.panic_stop();
                    "ok: stopped all macros".into()
                } else {
                    let cfg = self.config_snapshot();
                    if let Some((pi, mi)) = cfg.find_macro(arg) {
                        let id = &cfg.profiles[pi].macros[mi].id;
                        self.stop_macro(id);
                        format!("ok: stopped {}", cfg.profiles[pi].macros[mi].name)
                    } else {
                        format!("err: macro not found: {arg}")
                    }
                }
            }
            "toggle" => {
                let cfg = self.config_snapshot();
                if let Some((pi, mi)) = cfg.find_macro(arg) {
                    let p = &cfg.profiles[pi];
                    let m = &p.macros[mi];
                    let started = self.toggle_macro(m, &p.window_filter);
                    if started {
                        format!("ok: started {}", m.name)
                    } else {
                        format!("ok: stopped {}", m.name)
                    }
                } else {
                    format!("err: macro not found: {arg}")
                }
            }
            "start" => {
                let cfg = self.config_snapshot();
                if let Some((pi, mi)) = cfg.find_macro(arg) {
                    let p = &cfg.profiles[pi];
                    let m = &p.macros[mi];
                    self.start_macro(m, &p.window_filter);
                    format!("ok: started {}", m.name)
                } else {
                    format!("err: macro not found: {arg}")
                }
            }
            "list" => {
                let cfg = self.config_snapshot();
                let mut lines = Vec::new();
                for p in &cfg.profiles {
                    for m in &p.macros {
                        let state = if self.is_running(&m.id) {
                            "RUNNING"
                        } else {
                            "idle"
                        };
                        lines.push(format!(
                            "{}/{} [{}] ({}) — {}",
                            p.name,
                            m.id,
                            state,
                            m.trigger_label(),
                            m.kind.summary()
                        ));
                    }
                }
                lines.join("\n")
            }
            "quit" => {
                self.panic_stop();
                self.quit_requested.store(true, Ordering::Release);
                if let Ok(g) = self.inner.lock()
                    && let Some(w) = g.wake_ui.as_ref()
                {
                    w();
                }
                "ok: quitting".into()
            }
            _ => format!("err: unknown command: {trimmed}"),
        }
    }
}

impl Drop for MacroEngine {
    fn drop(&mut self) {
        self.panic_stop();
        if let Ok(mut g) = self.inner.lock() {
            g.shutdown = true;
        }
        self.cv.notify_all();
        if let Some(h) = self.worker.take() {
            let _ = h.join();
        }
    }
}

/// Compacts raw recorded `Down(k) -> Wait(d) -> Up(k)` sequences into clean `Tap { input, hold_ms }`.
pub fn compact_recorded_steps(raw: &[Step]) -> Vec<Step> {
    let mut out = Vec::with_capacity(raw.len());
    let mut i = 0;
    while i < raw.len() {
        if i + 2 < raw.len()
            && let (Step::Down(a), Step::Wait { ms, .. }, Step::Up(b)) =
                (&raw[i], &raw[i + 1], &raw[i + 2])
            && a == b
        {
            out.push(Step::Tap {
                input: *a,
                hold_ms: (*ms).max(15),
            });
            i += 3;
            continue;
        }
        if i + 1 < raw.len()
            && let (Step::Down(a), Step::Up(b)) = (&raw[i], &raw[i + 1])
            && a == b
        {
            out.push(Step::Tap {
                input: *a,
                hold_ms: 25,
            });
            i += 2;
            continue;
        }
        out.push(raw[i].clone());
        i += 1;
    }
    out
}

fn scheduler_loop(
    inner: Arc<Mutex<EngineInner>>,
    cv: Arc<Condvar>,
    injector: Arc<dyn InputInjector>,
    emit_gate: Arc<Mutex<()>>,
    focus: Arc<dyn FocusObserver>,
) {
    let focus_available = focus.is_available();
    let mut last_focus_poll = Instant::now() - Duration::from_secs(10);
    let mut cached_focus: Option<String> = None;

    loop {
        let mut guard = match inner.lock() {
            Ok(g) => g,
            Err(e) => e.into_inner(),
        };

        // Park completely (0.0% CPU) while no macros are running.
        while !guard.shutdown && guard.tasks.is_empty() {
            guard = match cv.wait(guard) {
                Ok(g) => g,
                Err(e) => e.into_inner(),
            };
        }
        if guard.shutdown {
            let released = guard.ledger.release_all();
            emit_ordered(
                guard,
                &emit_gate,
                injector.as_ref(),
                released.into_iter().map(ExecOp::Up),
            );
            return;
        }

        // Boost OS timer resolution on Windows ONLY while tasks are active.
        #[cfg(target_os = "windows")]
        let _boost = crate::windows_os::WinTimerBoost::acquire();

        let needs_focus_check = focus_available
            && guard
                .tasks
                .values()
                .any(|t| !t.window_filter.trim().is_empty());
        let now = Instant::now();
        if needs_focus_check
            && now.saturating_duration_since(last_focus_poll) >= Duration::from_millis(200)
        {
            drop(guard);
            let focused = focus.focused_window();
            last_focus_poll = Instant::now();
            guard = match inner.lock() {
                Ok(g) => g,
                Err(e) => e.into_inner(),
            };
            cached_focus = focused.clone();
            guard.last_focused_window = focused;
        }

        let now = Instant::now();
        let mut emit_queue: Vec<ExecOp> = Vec::new();
        let mut finished_ids: Vec<String> = Vec::new();
        let mut earliest_due: Option<Instant> = None;
        let mut ui_dirty = false;

        let inner_ref = &mut *guard;
        let task_ids: Vec<String> = inner_ref.tasks.keys().cloned().collect();
        for id in task_ids {
            let Some(task) = inner_ref.tasks.get_mut(&id) else {
                continue;
            };
            let focused_ok = !focus_available
                || matches_window_filter(&task.window_filter, cached_focus.as_deref());
            if !focused_ok {
                if !task.paused_by_focus {
                    task.paused_by_focus = true;
                    ui_dirty = true;
                    // Safety: release any held inputs while paused by focus guard.
                    task.held.clear();
                    for code in inner_ref.ledger.release_all() {
                        emit_queue.push(ExecOp::Up(code));
                    }
                }
                let wake_at = now + Duration::from_millis(200);
                earliest_due = Some(earliest_due.map_or(wake_at, |e| e.min(wake_at)));
                continue;
            } else if task.paused_by_focus {
                task.paused_by_focus = false;
                task.next_due = now;
                if task.is_hold_archetype {
                    // Re-press held input cleanly when focus returns.
                    task.op_idx = 0;
                    task.cycles_done = 0;
                }
                ui_dirty = true;
            }

            // Hold archetype stays parked once Down is emitted.
            if task.is_hold_archetype && task.cycles_done >= 1 {
                let wake_at = now + Duration::from_millis(250);
                earliest_due = Some(earliest_due.map_or(wake_at, |e| e.min(wake_at)));
                continue;
            }

            // Advance due operations without blocking the lock.
            while now >= task.next_due {
                if task.op_idx >= task.ops.len() {
                    task.cycles_done = task.cycles_done.saturating_add(1);
                    if let Some(lim) = task.cycle_limit
                        && task.cycles_done >= lim
                    {
                        if !task.is_hold_archetype {
                            finished_ids.push(id.clone());
                        }
                        break;
                    }
                    task.op_idx = 0;
                    if task.ops.is_empty() {
                        finished_ids.push(id.clone());
                        break;
                    }
                }

                let op = task.ops[task.op_idx];
                task.op_idx += 1;

                match op {
                    ExecOp::Down(code) => {
                        if !task.held.contains(&code) {
                            task.held.push(code);
                        }
                        if inner_ref.ledger.mark_down(code) {
                            emit_queue.push(ExecOp::Down(code));
                        }
                    }
                    ExecOp::Up(code) => {
                        task.held.retain(|c| *c != code);
                        if inner_ref.ledger.mark_up(code) {
                            emit_queue.push(ExecOp::Up(code));
                        }
                    }
                    ExecOp::MoveRel { dx, dy } => {
                        emit_queue.push(ExecOp::MoveRel { dx, dy });
                    }
                    ExecOp::Scroll { delta } => {
                        emit_queue.push(ExecOp::Scroll { delta });
                    }
                    ExecOp::CountHit => {
                        task.hits = task.hits.saturating_add(1);
                        ui_dirty = true;
                    }
                    ExecOp::Wait { ms, jitter_ms } => {
                        let actual_ms = task.rng.apply_jitter(ms, jitter_ms);
                        task.next_due =
                            Instant::now() + Duration::from_millis(u64::from(actual_ms));
                        break;
                    }
                }
            }

            if !finished_ids.contains(&id) {
                earliest_due = Some(earliest_due.map_or(task.next_due, |e| e.min(task.next_due)));
            }
        }

        for id in finished_ids {
            guard.tasks.remove(&id);
            ui_dirty = true;
        }
        if guard.tasks.is_empty() {
            for code in guard.ledger.release_all() {
                emit_queue.push(ExecOp::Up(code));
            }
        }

        let wake_ui = if ui_dirty {
            guard.wake_ui.clone()
        } else {
            None
        };

        emit_ordered(guard, &emit_gate, injector.as_ref(), emit_queue);

        if let Some(w) = wake_ui {
            w();
        }

        // Sleep until the next deadline (or wake instantly on stop/toggle).
        if let Some(due) = earliest_due {
            let now2 = Instant::now();
            if due > now2 {
                let wait_dur = due
                    .saturating_duration_since(now2)
                    .min(Duration::from_millis(200));
                let guard2 = match inner.lock() {
                    Ok(g) => g,
                    Err(e) => e.into_inner(),
                };
                if !guard2.shutdown && !guard2.tasks.is_empty() {
                    let _ = cv.wait_timeout(guard2, wait_dur);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::backend::{MockInjector, NullFocusObserver, RecordedOp};
    use golem_core::{MacroKind, TriggerMode};

    #[test]
    fn panic_stop_releases_held_inputs_for_toggle_hold() {
        let mock = Arc::new(MockInjector::default());
        let engine = MacroEngine::new(
            AppConfig::starter(),
            mock.clone(),
            Arc::new(NullFocusObserver),
            None,
        );
        let hold_macro = MacroDef {
            id: "hold-w".into(),
            name: "Auto-Run".into(),
            enabled: true,
            trigger: Some(InputCode::F8),
            trigger_mode: TriggerMode::Toggle,
            kind: MacroKind::ToggleHold {
                input: InputCode::W,
            },
        };
        engine.start_macro(&hold_macro, "");
        thread::sleep(Duration::from_millis(40));
        engine.panic_stop();

        let ops = mock.snapshot();
        assert!(ops.contains(&RecordedOp::Down(InputCode::W)));
        assert_eq!(ops.last(), Some(&RecordedOp::Up(InputCode::W)));
    }

    #[test]
    fn finite_repeat_macro_completes_exact_count() {
        let mock = Arc::new(MockInjector::default());
        let engine = MacroEngine::new(
            AppConfig::starter(),
            mock.clone(),
            Arc::new(NullFocusObserver),
            None,
        );
        let clicker = MacroDef {
            id: "burst".into(),
            name: "Burst".into(),
            enabled: true,
            trigger: None,
            trigger_mode: TriggerMode::Once,
            kind: MacroKind::Repeat {
                input: InputCode::Lmb,
                interval_ms: 20,
                hold_ms: 5,
                jitter_ms: 0,
                repeat_count: 3,
            },
        };
        engine.start_macro(&clicker, "");
        thread::sleep(Duration::from_millis(160));
        assert!(!engine.is_running("burst"));
        let ops = mock.snapshot();
        let downs = ops
            .iter()
            .filter(|o| **o == RecordedOp::Down(InputCode::Lmb))
            .count();
        let ups = ops
            .iter()
            .filter(|o| **o == RecordedOp::Up(InputCode::Lmb))
            .count();
        assert_eq!(downs, 3);
        assert_eq!(ups, 3);
    }

    #[test]
    fn compacts_recorded_down_wait_up_into_tap() {
        let raw = vec![
            Step::Down(InputCode::Digit2),
            Step::Wait {
                ms: 42,
                jitter_ms: 0,
            },
            Step::Up(InputCode::Digit2),
            Step::Wait {
                ms: 100,
                jitter_ms: 0,
            },
        ];
        let compacted = compact_recorded_steps(&raw);
        assert_eq!(
            compacted,
            vec![
                Step::Tap {
                    input: InputCode::Digit2,
                    hold_ms: 42
                },
                Step::Wait {
                    ms: 100,
                    jitter_ms: 0
                }
            ]
        );
    }

    #[test]
    fn stopping_hold_sequence_releases_lmb_even_while_another_macro_runs() {
        let mock = Arc::new(MockInjector::default());
        let engine = MacroEngine::new(
            AppConfig::starter(),
            mock.clone(),
            Arc::new(NullFocusObserver),
            None,
        );
        let hold_w = MacroDef {
            id: "hold-w".into(),
            name: "Auto-Run".into(),
            enabled: true,
            trigger: None,
            trigger_mode: TriggerMode::Toggle,
            kind: MacroKind::ToggleHold {
                input: InputCode::W,
            },
        };
        let hold_lmb_loop = MacroDef {
            id: "hold-lmb-loop".into(),
            name: "Hold LMB 1s / Wait 1s".into(),
            enabled: true,
            trigger: None,
            trigger_mode: TriggerMode::Toggle,
            kind: MacroKind::Sequence {
                steps: vec![
                    Step::Tap {
                        input: InputCode::Lmb,
                        hold_ms: 1000,
                    },
                    Step::Wait {
                        ms: 1000,
                        jitter_ms: 0,
                    },
                ],
                repeat_count: 0,
            },
        };

        engine.start_macro(&hold_w, "");
        engine.start_macro(&hold_lmb_loop, "");
        thread::sleep(Duration::from_millis(40));

        // Stop only the LMB sequence mid-hold while Auto-Run (W) stays active.
        engine.stop_macro("hold-lmb-loop");
        assert!(engine.is_running("hold-w"));

        let ops = mock.snapshot();
        assert!(ops.contains(&RecordedOp::Down(InputCode::Lmb)));
        assert!(ops.contains(&RecordedOp::Up(InputCode::Lmb)));
        assert!(!ops.contains(&RecordedOp::Up(InputCode::W)));

        engine.panic_stop();
    }

    fn hold_w() -> MacroDef {
        MacroDef {
            id: "hold-w".into(),
            name: "Auto-Run".into(),
            enabled: true,
            trigger: Some(InputCode::F6),
            trigger_mode: TriggerMode::Toggle,
            kind: MacroKind::ToggleHold {
                input: InputCode::W,
            },
        }
    }

    fn config_with(m: MacroDef) -> AppConfig {
        let mut cfg = AppConfig::starter();
        cfg.active_profile = 0;
        cfg.profiles[0].window_filter.clear();
        cfg.profiles[0].macros = vec![m];
        cfg
    }

    /// Injector that is slow to press a key, so a release has time to overtake it.
    #[derive(Default)]
    struct SlowPressInjector {
        pressing: AtomicBool,
        log: MockInjector,
    }

    impl InputInjector for SlowPressInjector {
        fn emit_down(&self, code: InputCode) -> std::io::Result<()> {
            self.pressing.store(true, Ordering::Release);
            thread::sleep(Duration::from_millis(60));
            self.log.emit_down(code)
        }
        fn emit_up(&self, code: InputCode) -> std::io::Result<()> {
            self.log.emit_up(code)
        }
        fn emit_move_rel(&self, dx: i32, dy: i32) -> std::io::Result<()> {
            self.log.emit_move_rel(dx, dy)
        }
        fn emit_scroll(&self, delta: i32) -> std::io::Result<()> {
            self.log.emit_scroll(delta)
        }
        fn diagnostics(&self) -> BackendDiagnostics {
            self.log.diagnostics()
        }
    }

    #[test]
    fn stopping_during_a_press_still_releases_the_key_last() {
        for panic in [true, false] {
            let slow = Arc::new(SlowPressInjector::default());
            let m = hold_w();
            let engine = MacroEngine::new(
                config_with(m.clone()),
                slow.clone(),
                Arc::new(NullFocusObserver),
                None,
            );
            engine.start_macro(&m, "");
            while !slow.pressing.load(Ordering::Acquire) {
                thread::yield_now();
            }
            if panic {
                engine.panic_stop();
            } else {
                engine.stop_macro(&m.id);
            }
            thread::sleep(Duration::from_millis(100));
            assert_eq!(
                slow.log.snapshot(),
                vec![RecordedOp::Down(InputCode::W), RecordedOp::Up(InputCode::W)]
            );
        }
    }

    #[test]
    fn held_hotkey_auto_repeat_toggles_only_once() {
        let engine = MacroEngine::new(
            config_with(hold_w()),
            Arc::new(MockInjector::default()),
            Arc::new(NullFocusObserver),
            None,
        );
        let key = |pressed| {
            engine.handle_global_input(GlobalInputEvent {
                code: InputCode::F6,
                pressed,
            });
        };
        for _ in 0..6 {
            key(true);
            assert!(engine.is_running("hold-w"));
        }
        key(false);
        key(true);
        assert!(!engine.is_running("hold-w"));
    }

    #[test]
    fn recording_ignores_auto_repeat() {
        let engine = MacroEngine::new(
            config_with(hold_w()),
            Arc::new(MockInjector::default()),
            Arc::new(NullFocusObserver),
            None,
        );
        engine.start_recording();
        for pressed in [true, true, true, false] {
            engine.handle_global_input(GlobalInputEvent {
                code: InputCode::E,
                pressed,
            });
        }
        assert_eq!(
            engine.stop_recording(),
            vec![Step::Tap {
                input: InputCode::E,
                hold_ms: 25
            }]
        );
    }

    struct FixedFocus(Option<&'static str>);

    impl FocusObserver for FixedFocus {
        fn focused_window(&self) -> Option<String> {
            self.0.map(Into::into)
        }
    }

    #[test]
    fn window_filter_only_applies_when_focus_is_known() {
        let cases: [(Arc<dyn FocusObserver>, bool); 4] = [
            (Arc::new(NullFocusObserver), true),
            (Arc::new(FixedFocus(Some("Minecraft 1.21"))), true),
            (Arc::new(FixedFocus(Some("Firefox"))), false),
            (Arc::new(FixedFocus(None)), false),
        ];
        for (focus, should_run) in cases {
            let mock = Arc::new(MockInjector::default());
            let m = hold_w();
            let engine = MacroEngine::new(config_with(m.clone()), mock.clone(), focus, None);
            engine.start_macro(&m, "Minecraft");
            thread::sleep(Duration::from_millis(60));
            assert_eq!(!mock.snapshot().is_empty(), should_run);
        }
    }
}

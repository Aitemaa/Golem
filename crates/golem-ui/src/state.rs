//! UI state, interactive hit targets, live Test Pad cadence meter, and mutation dispatch.

use std::sync::{Arc, Mutex};
use std::time::Instant;

use golem_core::storage::slugify;
use golem_core::{
    AppConfig, InputCode, MacroDef, MacroKind, Profile, Step, ThemeMode, TriggerMode,
};
use golem_engine::MacroEngine;

use crate::canvas::Rect;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CaptureKind {
    TriggerKey,
    ActionInput,
    PanicKey,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum HitId {
    SelectProfile(usize),
    AddProfile,
    ToggleFocusGuard,
    PanicStop,
    AddMacro,
    ToggleShortcuts,
    ToggleTheme,
    SelectMacro(usize),
    RunStopMacro(usize),
    SetArchetype(u8), // 0 = Repeat, 1 = Hold, 2 = Sequence
    CaptureTrigger,
    SetTriggerMode(TriggerMode),
    CaptureActionInput,
    QuickInput(InputCode),
    IntervalDelta(i32),
    IntervalPreset(u32),
    JitterPreset(u32),
    RecordToggle,
    AddSeqTap,
    AddSeqWait,
    RemoveSeqStep(usize),
    DeleteSelectedMacro,
    TestPad,
    TestPadReset,
    CloseModal,
}

#[derive(Debug, Clone)]
pub struct HitRegion {
    pub rect: Rect,
    pub id: HitId,
}

#[derive(Debug, Default)]
pub struct TestPadState {
    pub hits: u64,
    pub last_label: String,
    pub last_interval_ms: Option<u32>,
    last_at: Option<Instant>,
}

impl TestPadState {
    pub fn record(&mut self, label: &str) {
        let now = Instant::now();
        if let Some(prev) = self.last_at {
            let dt = now.saturating_duration_since(prev).as_millis() as u32;
            self.last_interval_ms = Some(dt);
        }
        self.last_at = Some(now);
        self.hits = self.hits.saturating_add(1);
        self.last_label = label.to_string();
    }

    pub fn reset(&mut self) {
        self.hits = 0;
        self.last_label.clear();
        self.last_interval_ms = None;
        self.last_at = None;
    }
}

pub struct UiState {
    pub config: AppConfig,
    pub theme: ThemeMode,
    pub selected_macro: usize,
    pub hovered: Option<HitId>,
    pub show_shortcuts: bool,
    pub capture: Option<(CaptureKind, Arc<Mutex<Option<InputCode>>>)>,
    pub test_pad: TestPadState,
    pub hits: Vec<HitRegion>,
    pub config_dirty: bool,
    pub status_toast: Option<String>,
}

impl UiState {
    pub fn new(config: AppConfig, theme: ThemeMode) -> Self {
        Self {
            config,
            theme,
            selected_macro: 0,
            hovered: None,
            show_shortcuts: false,
            capture: None,
            test_pad: TestPadState::default(),
            hits: Vec::new(),
            config_dirty: false,
            status_toast: None,
        }
    }

    pub fn selected_macro_ref(&self) -> Option<&MacroDef> {
        self.config
            .current_profile()
            .and_then(|p| p.macros.get(self.selected_macro))
    }

    pub fn selected_macro_mut(&mut self) -> Option<&mut MacroDef> {
        let idx = self.selected_macro;
        self.config
            .current_profile_mut()
            .and_then(|p| p.macros.get_mut(idx))
    }

    pub fn clamp_selection(&mut self) {
        let len = self.config.current_profile().map_or(0, |p| p.macros.len());
        if len == 0 {
            self.selected_macro = 0;
        } else if self.selected_macro >= len {
            self.selected_macro = len - 1;
        }
    }

    /// Polls any pending global key-capture slot and applies the captured input.
    pub fn poll_capture(&mut self, engine: &MacroEngine) -> bool {
        let Some((kind, ref slot)) = self.capture else {
            return false;
        };
        let captured = slot.lock().ok().and_then(|mut g| g.take());
        let Some(code) = captured else {
            return false;
        };
        self.apply_captured_input(kind, code, engine);
        self.capture = None;
        true
    }

    pub fn handle_window_key(&mut self, code: InputCode, engine: &MacroEngine) -> bool {
        // If capturing a key/mouse binding inside the UI window, consume it directly.
        if let Some((kind, _)) = self.capture.take() {
            if code != InputCode::Escape {
                self.apply_captured_input(kind, code, engine);
            }
            return true;
        }

        if code == self.config.panic_key {
            engine.panic_stop();
            self.status_toast = Some("Panic Stop — all macros halted & keys released".into());
            return true;
        }

        if self.show_shortcuts {
            if code == InputCode::Escape {
                self.show_shortcuts = false;
                return true;
            }
            return false;
        }

        match code {
            InputCode::Slash => {
                self.show_shortcuts = true;
                true
            }
            InputCode::Space => {
                if let Some((m, filter)) = self.selected_macro_with_filter() {
                    engine.toggle_macro(&m, &filter);
                    return true;
                }
                false
            }
            InputCode::Up => {
                if self.selected_macro > 0 {
                    self.selected_macro -= 1;
                    return true;
                }
                false
            }
            InputCode::Down => {
                let len = self.config.current_profile().map_or(0, |p| p.macros.len());
                if self.selected_macro + 1 < len {
                    self.selected_macro += 1;
                    return true;
                }
                false
            }
            _ => {
                // Feed keys into Test Pad so users can test keyboard macros live in-window.
                self.test_pad.record(code.label());
                true
            }
        }
    }

    pub fn handle_pointer_move(&mut self, x: f32, y: f32) -> bool {
        let found = self
            .hits
            .iter()
            .rev()
            .find(|h| h.rect.contains(x, y))
            .map(|h| h.id.clone());
        if found != self.hovered {
            self.hovered = found;
            true
        } else {
            false
        }
    }

    pub fn handle_pointer_click(
        &mut self,
        x: f32,
        y: f32,
        button: InputCode,
        engine: &MacroEngine,
    ) -> bool {
        // If waiting to capture a mouse/key input, clicking anywhere captures that button!
        if let Some((kind, _)) = self.capture.take() {
            self.apply_captured_input(kind, button, engine);
            return true;
        }

        let target = self
            .hits
            .iter()
            .rev()
            .find(|h| h.rect.contains(x, y))
            .map(|h| h.id.clone());

        // Non-LMB clicks inside the Test Pad still record into Test Pad.
        if button != InputCode::Lmb {
            if target == Some(HitId::TestPad) {
                self.test_pad.record(button.label());
                return true;
            }
            return false;
        }

        let Some(hit) = target else {
            return false;
        };

        self.dispatch_hit(hit, engine);
        true
    }

    fn apply_captured_input(&mut self, kind: CaptureKind, code: InputCode, engine: &MacroEngine) {
        match kind {
            CaptureKind::TriggerKey => {
                if let Some(m) = self.selected_macro_mut() {
                    m.trigger = Some(code);
                    self.config_dirty = true;
                }
            }
            CaptureKind::ActionInput => {
                if let Some(m) = self.selected_macro_mut() {
                    match &mut m.kind {
                        MacroKind::Repeat { input, .. } | MacroKind::ToggleHold { input } => {
                            *input = code;
                        }
                        MacroKind::Sequence { steps, .. } => {
                            steps.push(Step::Tap {
                                input: code,
                                hold_ms: 25,
                            });
                        }
                    }
                    self.config_dirty = true;
                }
            }
            CaptureKind::PanicKey => {
                self.config.panic_key = code;
                self.config_dirty = true;
            }
        }
        engine.set_config(self.config.clone());
    }

    fn selected_macro_with_filter(&self) -> Option<(MacroDef, String)> {
        let p = self.config.current_profile()?;
        let m = p.macros.get(self.selected_macro)?;
        Some((m.clone(), p.window_filter.clone()))
    }

    fn dispatch_hit(&mut self, hit: HitId, engine: &MacroEngine) {
        match hit {
            HitId::CloseModal => {
                self.show_shortcuts = false;
            }
            HitId::ToggleShortcuts => {
                self.show_shortcuts = !self.show_shortcuts;
            }
            HitId::ToggleTheme => {
                self.theme = match self.theme {
                    ThemeMode::Dark => ThemeMode::Light,
                    ThemeMode::Light => ThemeMode::Dark,
                };
            }
            HitId::SelectProfile(idx) => {
                if idx < self.config.profiles.len() {
                    self.config.active_profile = idx;
                    self.selected_macro = 0;
                    self.config_dirty = true;
                    engine.set_config(self.config.clone());
                }
            }
            HitId::AddProfile => {
                let n = self.config.profiles.len() + 1;
                let name = format!("Game Profile {n}");
                self.config.profiles.push(Profile {
                    id: slugify(&name),
                    name,
                    window_filter: String::new(),
                    macros: vec![MacroDef {
                        id: format!("clicker-{n}"),
                        name: "Auto Clicker".into(),
                        enabled: true,
                        trigger: Some(InputCode::F6),
                        trigger_mode: TriggerMode::Toggle,
                        kind: MacroKind::Repeat {
                            input: InputCode::Lmb,
                            interval_ms: 500,
                            hold_ms: 25,
                            jitter_ms: 0,
                            repeat_count: 0,
                        },
                    }],
                });
                self.config.active_profile = self.config.profiles.len() - 1;
                self.selected_macro = 0;
                self.config_dirty = true;
                engine.set_config(self.config.clone());
            }
            HitId::ToggleFocusGuard => {
                if let Some(p) = self.config.current_profile_mut() {
                    if p.window_filter.is_empty() {
                        p.window_filter = if p.name.eq_ignore_ascii_case("General") {
                            "Minecraft".into()
                        } else {
                            p.name.clone()
                        };
                    } else {
                        p.window_filter.clear();
                    }
                    self.config_dirty = true;
                    engine.set_config(self.config.clone());
                }
            }
            HitId::PanicStop => {
                engine.panic_stop();
                self.status_toast = Some("Panic Stop — all macros halted".into());
            }
            HitId::AddMacro => {
                if let Some(p) = self.config.current_profile_mut() {
                    let n = p.macros.len() + 1;
                    let name = format!("Macro {n}");
                    p.macros.push(MacroDef {
                        id: format!("{}-{}", p.id, slugify(&name)),
                        name,
                        enabled: true,
                        trigger: Some(InputCode::F6),
                        trigger_mode: TriggerMode::Toggle,
                        kind: MacroKind::Repeat {
                            input: InputCode::Lmb,
                            interval_ms: 625,
                            hold_ms: 25,
                            jitter_ms: 0,
                            repeat_count: 0,
                        },
                    });
                    self.selected_macro = p.macros.len() - 1;
                    self.config_dirty = true;
                    engine.set_config(self.config.clone());
                }
            }
            HitId::SelectMacro(idx) => {
                self.selected_macro = idx;
                self.clamp_selection();
            }
            HitId::RunStopMacro(idx) => {
                if let Some(p) = self.config.current_profile()
                    && let Some(m) = p.macros.get(idx)
                {
                    engine.toggle_macro(m, &p.window_filter);
                }
            }
            HitId::SetArchetype(arch) => {
                if let Some(m) = self.selected_macro_mut() {
                    let cur_input = match &m.kind {
                        MacroKind::Repeat { input, .. } | MacroKind::ToggleHold { input } => *input,
                        MacroKind::Sequence { .. } => InputCode::Lmb,
                    };
                    m.kind = match arch {
                        0 => MacroKind::Repeat {
                            input: cur_input,
                            interval_ms: 625,
                            hold_ms: 25,
                            jitter_ms: 0,
                            repeat_count: 0,
                        },
                        1 => MacroKind::ToggleHold { input: cur_input },
                        _ => MacroKind::Sequence {
                            steps: vec![
                                Step::Tap {
                                    input: cur_input,
                                    hold_ms: 25,
                                },
                                Step::Wait {
                                    ms: 250,
                                    jitter_ms: 0,
                                },
                            ],
                            repeat_count: 1,
                        },
                    };
                    self.config_dirty = true;
                    engine.set_config(self.config.clone());
                }
            }
            HitId::CaptureTrigger => {
                let slot = engine.arm_capture();
                self.capture = Some((CaptureKind::TriggerKey, slot));
            }
            HitId::SetTriggerMode(mode) => {
                if let Some(m) = self.selected_macro_mut() {
                    m.trigger_mode = mode;
                    self.config_dirty = true;
                    engine.set_config(self.config.clone());
                }
            }
            HitId::CaptureActionInput => {
                let slot = engine.arm_capture();
                self.capture = Some((CaptureKind::ActionInput, slot));
            }
            HitId::QuickInput(code) => {
                if let Some(m) = self.selected_macro_mut() {
                    match &mut m.kind {
                        MacroKind::Repeat { input, .. } | MacroKind::ToggleHold { input } => {
                            *input = code;
                        }
                        MacroKind::Sequence { steps, .. } => {
                            steps.push(Step::Tap {
                                input: code,
                                hold_ms: 25,
                            });
                        }
                    }
                    self.config_dirty = true;
                    engine.set_config(self.config.clone());
                }
            }
            HitId::IntervalDelta(delta) => {
                if let Some(m) = self.selected_macro_mut()
                    && let MacroKind::Repeat { interval_ms, .. } = &mut m.kind
                {
                    let next = (i64::from(*interval_ms) + i64::from(delta)).clamp(15, 600_000);
                    *interval_ms = next as u32;
                    self.config_dirty = true;
                    engine.set_config(self.config.clone());
                }
            }
            HitId::IntervalPreset(ms) => {
                if let Some(m) = self.selected_macro_mut()
                    && let MacroKind::Repeat { interval_ms, .. } = &mut m.kind
                {
                    *interval_ms = ms;
                    self.config_dirty = true;
                    engine.set_config(self.config.clone());
                }
            }
            HitId::JitterPreset(j) => {
                if let Some(m) = self.selected_macro_mut()
                    && let MacroKind::Repeat { jitter_ms, .. } = &mut m.kind
                {
                    *jitter_ms = j;
                    self.config_dirty = true;
                    engine.set_config(self.config.clone());
                }
            }
            HitId::RecordToggle => {
                let snap = engine.runtime_snapshot();
                if snap.recording {
                    let recorded = engine.stop_recording();
                    if !recorded.is_empty()
                        && let Some(m) = self.selected_macro_mut()
                    {
                        m.kind = MacroKind::Sequence {
                            steps: recorded,
                            repeat_count: 1,
                        };
                        self.config_dirty = true;
                        engine.set_config(self.config.clone());
                    }
                } else {
                    engine.start_recording();
                }
            }
            HitId::AddSeqTap => {
                if let Some(m) = self.selected_macro_mut()
                    && let MacroKind::Sequence { steps, .. } = &mut m.kind
                {
                    steps.push(Step::Tap {
                        input: InputCode::Lmb,
                        hold_ms: 25,
                    });
                    self.config_dirty = true;
                    engine.set_config(self.config.clone());
                }
            }
            HitId::AddSeqWait => {
                if let Some(m) = self.selected_macro_mut()
                    && let MacroKind::Sequence { steps, .. } = &mut m.kind
                {
                    steps.push(Step::Wait {
                        ms: 250,
                        jitter_ms: 0,
                    });
                    self.config_dirty = true;
                    engine.set_config(self.config.clone());
                }
            }
            HitId::RemoveSeqStep(idx) => {
                if let Some(m) = self.selected_macro_mut()
                    && let MacroKind::Sequence { steps, .. } = &mut m.kind
                    && idx < steps.len()
                {
                    steps.remove(idx);
                    self.config_dirty = true;
                    engine.set_config(self.config.clone());
                }
            }
            HitId::DeleteSelectedMacro => {
                let idx = self.selected_macro;
                if let Some(p) = self.config.current_profile_mut()
                    && idx < p.macros.len()
                {
                    let removed_id = p.macros.remove(idx).id;
                    engine.stop_macro(&removed_id);
                    self.clamp_selection();
                    self.config_dirty = true;
                    engine.set_config(self.config.clone());
                }
            }
            HitId::TestPad => {
                self.test_pad.record("LMB");
            }
            HitId::TestPadReset => {
                self.test_pad.reset();
            }
        }
    }
}

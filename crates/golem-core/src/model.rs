//! Domain model for profiles, macros, steps, triggers, and built-in starter templates.

use crate::input::InputCode;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TriggerMode {
    /// Press hotkey once to start, press again to stop.
    Toggle,
    /// Runs only while trigger key/button is held down.
    Hold,
    /// Executes once (or N times if repeat_count > 0) per press.
    Once,
}

impl TriggerMode {
    pub const fn label(self) -> &'static str {
        match self {
            Self::Toggle => "Toggle",
            Self::Hold => "Hold",
            Self::Once => "Once",
        }
    }

    pub const fn config_key(self) -> &'static str {
        match self {
            Self::Toggle => "toggle",
            Self::Hold => "hold",
            Self::Once => "once",
        }
    }

    pub fn parse(s: &str) -> Option<Self> {
        match s.trim().to_ascii_lowercase().as_str() {
            "toggle" => Some(Self::Toggle),
            "hold" => Some(Self::Hold),
            "once" => Some(Self::Once),
            _ => None,
        }
    }

    pub const fn next(self) -> Self {
        match self {
            Self::Toggle => Self::Hold,
            Self::Hold => Self::Once,
            Self::Once => Self::Toggle,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Step {
    Tap {
        input: InputCode,
        hold_ms: u32,
    },
    Down(InputCode),
    Up(InputCode),
    Wait {
        ms: u32,
        jitter_ms: u32,
    },
    MoveRel {
        dx: i32,
        dy: i32,
    },
    Scroll {
        /// Positive = scroll up, negative = scroll down.
        delta: i32,
    },
}

impl Step {
    pub fn summary(&self) -> String {
        match *self {
            Self::Tap { input, hold_ms } => {
                if hold_ms <= 30 {
                    format!("Tap {}", input.label())
                } else {
                    format!("Hold {} ({})", input.label(), format_duration_ms(hold_ms))
                }
            }
            Self::Down(input) => format!("Press {}", input.label()),
            Self::Up(input) => format!("Release {}", input.label()),
            Self::Wait { ms, jitter_ms } => {
                if jitter_ms > 0 {
                    format!("Wait {} ± {} ms", format_duration_ms(ms), jitter_ms)
                } else {
                    format!("Wait {}", format_duration_ms(ms))
                }
            }
            Self::MoveRel { dx, dy } => format!("Move ({dx:+}, {dy:+})"),
            Self::Scroll { delta } => {
                if delta >= 0 {
                    format!("Scroll Up ({delta})")
                } else {
                    format!("Scroll Down ({})", -delta)
                }
            }
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MacroKind {
    /// Emit one input repeatedly every `interval_ms` (optionally ± `jitter_ms`).
    Repeat {
        input: InputCode,
        interval_ms: u32,
        hold_ms: u32,
        jitter_ms: u32,
        /// `0` means loop indefinitely until stopped.
        repeat_count: u32,
    },
    /// Hold a single key or mouse button down continuously while active.
    ToggleHold { input: InputCode },
    /// Ordered multi-step macro (recorded or hand-built).
    Sequence {
        steps: Vec<Step>,
        /// `0` means loop indefinitely while active; `1` = run once, `N` = run N times.
        repeat_count: u32,
    },
}

impl MacroKind {
    pub const fn archetype_name(&self) -> &'static str {
        match self {
            Self::Repeat { .. } => "Repeat",
            Self::ToggleHold { .. } => "Hold",
            Self::Sequence { .. } => "Sequence",
        }
    }

    pub fn summary(&self) -> String {
        match self {
            Self::Repeat {
                input,
                interval_ms,
                hold_ms,
                jitter_ms,
                ..
            } => {
                if *hold_ms > 50 {
                    let hold = (*hold_ms).clamp(5, (*interval_ms).saturating_sub(1).max(5));
                    let rest = interval_ms.saturating_sub(hold).max(1);
                    if *jitter_ms > 0 {
                        format!(
                            "{} · hold {} · wait {} (±{} ms)",
                            input.label(),
                            format_duration_ms(hold),
                            format_duration_ms(rest),
                            jitter_ms
                        )
                    } else {
                        format!(
                            "{} · hold {} · wait {}",
                            input.label(),
                            format_duration_ms(hold),
                            format_duration_ms(rest)
                        )
                    }
                } else if *jitter_ms > 0 {
                    format!(
                        "{} · every {} (±{} ms)",
                        input.label(),
                        format_duration_ms(*interval_ms),
                        jitter_ms
                    )
                } else {
                    format!(
                        "{} · every {}",
                        input.label(),
                        format_duration_ms(*interval_ms)
                    )
                }
            }
            Self::ToggleHold { input } => format!("Hold {} until stopped", input.label()),
            Self::Sequence {
                steps,
                repeat_count,
            } => {
                let loop_str = match *repeat_count {
                    0 => "loop".to_string(),
                    1 => "once".to_string(),
                    n => format!("{n}×"),
                };
                format!("{} steps · {loop_str}", steps.len())
            }
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MacroDef {
    pub id: String,
    pub name: String,
    pub enabled: bool,
    pub trigger: Option<InputCode>,
    pub trigger_mode: TriggerMode,
    pub kind: MacroKind,
}

impl MacroDef {
    pub fn trigger_label(&self) -> &'static str {
        self.trigger.map_or("Unbound", InputCode::label)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Profile {
    pub id: String,
    pub name: String,
    /// Optional case-insensitive substring matched against active window title or app_id.
    /// Empty means active in any window.
    pub window_filter: String,
    pub macros: Vec<MacroDef>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AppConfig {
    pub panic_key: InputCode,
    pub active_profile: usize,
    pub profiles: Vec<Profile>,
}

impl Default for AppConfig {
    fn default() -> Self {
        Self::starter()
    }
}

impl AppConfig {
    /// Clean, immediately usable starter configuration featuring Minecraft & general presets.
    pub fn starter() -> Self {
        Self {
            panic_key: InputCode::F12,
            active_profile: 0,
            profiles: vec![
                Profile {
                    id: "minecraft".into(),
                    name: "Minecraft".into(),
                    window_filter: "Minecraft".into(),
                    macros: vec![
                        template_minecraft_xp_farm(),
                        template_afk_hold_mine(),
                        template_auto_run(),
                        template_eat_and_resume(),
                    ],
                },
                Profile {
                    id: "general".into(),
                    name: "General".into(),
                    window_filter: String::new(),
                    macros: vec![template_rapid_click(), template_afk_anti_idle()],
                },
            ],
        }
    }

    pub fn current_profile(&self) -> Option<&Profile> {
        self.profiles.get(self.active_profile)
    }

    pub fn current_profile_mut(&mut self) -> Option<&mut Profile> {
        self.profiles.get_mut(self.active_profile)
    }

    /// Finds a macro by id or case-insensitive name across active profile first, then all profiles.
    pub fn find_macro(&self, query: &str) -> Option<(usize, usize)> {
        let q = query.trim().to_ascii_lowercase();
        if let Some(p) = self.profiles.get(self.active_profile)
            && let Some(mi) = p
                .macros
                .iter()
                .position(|m| m.id.to_ascii_lowercase() == q || m.name.to_ascii_lowercase() == q)
        {
            return Some((self.active_profile, mi));
        }
        for (pi, p) in self.profiles.iter().enumerate() {
            if let Some(mi) = p
                .macros
                .iter()
                .position(|m| m.id.to_ascii_lowercase() == q || m.name.to_ascii_lowercase() == q)
            {
                return Some((pi, mi));
            }
        }
        None
    }
}

/// Starter template: Minecraft Java sword-sweep attack cooldown (625 ms).
pub fn template_minecraft_xp_farm() -> MacroDef {
    MacroDef {
        id: "mc-xp-farm".into(),
        name: "XP Farm Clicker".into(),
        enabled: true,
        trigger: Some(InputCode::F6),
        trigger_mode: TriggerMode::Toggle,
        kind: MacroKind::Repeat {
            input: InputCode::Lmb,
            interval_ms: 625,
            hold_ms: 25,
            jitter_ms: 25,
            repeat_count: 0,
        },
    }
}

pub fn template_afk_hold_mine() -> MacroDef {
    MacroDef {
        id: "afk-mine".into(),
        name: "AFK Hold-Mine".into(),
        enabled: true,
        trigger: Some(InputCode::F7),
        trigger_mode: TriggerMode::Toggle,
        kind: MacroKind::ToggleHold {
            input: InputCode::Lmb,
        },
    }
}

pub fn template_auto_run() -> MacroDef {
    MacroDef {
        id: "auto-run".into(),
        name: "Auto-Run (Hold W)".into(),
        enabled: true,
        trigger: Some(InputCode::F8),
        trigger_mode: TriggerMode::Toggle,
        kind: MacroKind::ToggleHold {
            input: InputCode::W,
        },
    }
}

pub fn template_eat_and_resume() -> MacroDef {
    MacroDef {
        id: "eat-resume".into(),
        name: "Hotbar Eat Cycle".into(),
        enabled: true,
        trigger: Some(InputCode::F9),
        trigger_mode: TriggerMode::Once,
        kind: MacroKind::Sequence {
            steps: vec![
                Step::Tap {
                    input: InputCode::Digit2,
                    hold_ms: 30,
                },
                Step::Wait {
                    ms: 80,
                    jitter_ms: 0,
                },
                Step::Tap {
                    input: InputCode::Rmb,
                    hold_ms: 1750,
                },
                Step::Wait {
                    ms: 80,
                    jitter_ms: 0,
                },
                Step::Tap {
                    input: InputCode::Digit1,
                    hold_ms: 30,
                },
            ],
            repeat_count: 1,
        },
    }
}

pub fn template_rapid_click() -> MacroDef {
    MacroDef {
        id: "rapid-click".into(),
        name: "Rapid Click (Hold)".into(),
        enabled: true,
        trigger: Some(InputCode::Mouse4),
        trigger_mode: TriggerMode::Hold,
        kind: MacroKind::Repeat {
            input: InputCode::Lmb,
            interval_ms: 50,
            hold_ms: 15,
            jitter_ms: 0,
            repeat_count: 0,
        },
    }
}

pub fn template_afk_anti_idle() -> MacroDef {
    MacroDef {
        id: "anti-idle".into(),
        name: "Gentle Jump Pulse".into(),
        enabled: true,
        trigger: Some(InputCode::F10),
        trigger_mode: TriggerMode::Toggle,
        kind: MacroKind::Repeat {
            input: InputCode::Space,
            interval_ms: 15_000,
            hold_ms: 40,
            jitter_ms: 500,
            repeat_count: 0,
        },
    }
}

pub fn format_duration_ms(ms: u32) -> String {
    if ms >= 1000 && ms.is_multiple_of(1000) {
        format!("{} s", ms / 1000)
    } else if ms >= 1000 && ms.is_multiple_of(100) {
        format!("{:.1} s", f64::from(ms) / 1000.0)
    } else {
        format!("{ms} ms")
    }
}

/// Checks whether an active window title / app_id satisfies an optional substring filter.
pub fn matches_window_filter(filter: &str, active_window: Option<&str>) -> bool {
    let trimmed = filter.trim();
    if trimmed.is_empty() {
        return true;
    }
    let Some(title) = active_window else {
        return false;
    };
    title
        .to_ascii_lowercase()
        .contains(&trimmed.to_ascii_lowercase())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn format_duration_switches_cleanly_between_ms_and_s() {
        assert_eq!(format_duration_ms(625), "625 ms");
        assert_eq!(format_duration_ms(1000), "1 s");
        assert_eq!(format_duration_ms(1500), "1.5 s");
        assert_eq!(format_duration_ms(15_000), "15 s");
    }

    #[test]
    fn window_filter_is_case_insensitive_and_empty_matches_all() {
        assert!(matches_window_filter("", None));
        assert!(matches_window_filter(
            "minecraft",
            Some("Minecraft* 1.21.4 - Singleplayer")
        ));
        assert!(!matches_window_filter("minecraft", Some("Firefox")));
        assert!(!matches_window_filter("minecraft", None));
    }

    #[test]
    fn starter_config_contains_minecraft_xp_farm() {
        let cfg = AppConfig::starter();
        assert_eq!(cfg.panic_key, InputCode::F12);
        let (pi, mi) = cfg.find_macro("XP Farm Clicker").expect("starter macro");
        assert_eq!(cfg.profiles[pi].name, "Minecraft");
        let m = &cfg.profiles[pi].macros[mi];
        assert_eq!(m.trigger, Some(InputCode::F6));
        assert!(matches!(
            m.kind,
            MacroKind::Repeat {
                input: InputCode::Lmb,
                interval_ms: 625,
                ..
            }
        ));
    }

    #[test]
    fn step_and_repeat_summaries_format_hold_durations_cleanly() {
        assert_eq!(
            Step::Tap {
                input: InputCode::Lmb,
                hold_ms: 25
            }
            .summary(),
            "Tap LMB"
        );
        assert_eq!(
            Step::Tap {
                input: InputCode::Lmb,
                hold_ms: 1000
            }
            .summary(),
            "Hold LMB (1 s)"
        );
        let held_repeat = MacroKind::Repeat {
            input: InputCode::Lmb,
            interval_ms: 2000,
            hold_ms: 1000,
            jitter_ms: 0,
            repeat_count: 0,
        };
        assert_eq!(held_repeat.summary(), "LMB · hold 1 s · wait 1 s");
    }
}

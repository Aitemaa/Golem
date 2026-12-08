//! Zero-dependency human-readable TOML-subset config persistence (`profiles.toml`)
//! and standard OS config directory resolution.

use std::fs;
use std::path::{Path, PathBuf};

use crate::input::InputCode;
use crate::model::{AppConfig, MacroDef, MacroKind, Profile, Step, TriggerMode};

/// Resolves the canonical per-user config file path:
/// - Windows: `%APPDATA%\golem\profiles.toml`
/// - Linux: `$XDG_CONFIG_HOME/golem/profiles.toml` (fallback `~/.config/golem/profiles.toml`)
pub fn default_config_path() -> Option<PathBuf> {
    #[cfg(windows)]
    {
        std::env::var_os("APPDATA")
            .map(|dir| PathBuf::from(dir).join("golem").join("profiles.toml"))
    }
    #[cfg(not(windows))]
    {
        if let Some(xdg) = std::env::var_os("XDG_CONFIG_HOME")
            && !xdg.is_empty()
        {
            return Some(PathBuf::from(xdg).join("golem").join("profiles.toml"));
        }
        std::env::var_os("HOME").map(|home| {
            PathBuf::from(home)
                .join(".config")
                .join("golem")
                .join("profiles.toml")
        })
    }
}

pub fn load_or_default(path: &Path) -> AppConfig {
    match fs::read_to_string(path) {
        Ok(content) => parse_config(&content).unwrap_or_else(AppConfig::starter),
        Err(_) => AppConfig::starter(),
    }
}

pub fn save_config(path: &Path, cfg: &AppConfig) -> std::io::Result<()> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    let tmp = path.with_extension("toml.tmp");
    fs::write(&tmp, serialize_config(cfg))?;
    fs::rename(tmp, path)?;
    Ok(())
}

pub fn serialize_config(cfg: &AppConfig) -> String {
    let mut out = String::from("# Golem Macro configuration (human-editable)\n");
    out.push_str(&format!("panic_key = \"{}\"\n", cfg.panic_key.config_key()));
    out.push_str(&format!("active_profile = {}\n", cfg.active_profile));

    for profile in &cfg.profiles {
        out.push_str("\n[[profile]]\n");
        out.push_str(&format!("id = \"{}\"\n", escape_str(&profile.id)));
        out.push_str(&format!("name = \"{}\"\n", escape_str(&profile.name)));
        out.push_str(&format!(
            "window_filter = \"{}\"\n",
            escape_str(&profile.window_filter)
        ));

        for m in &profile.macros {
            out.push_str("\n[[macro]]\n");
            out.push_str(&format!("id = \"{}\"\n", escape_str(&m.id)));
            out.push_str(&format!("name = \"{}\"\n", escape_str(&m.name)));
            out.push_str(&format!("enabled = {}\n", m.enabled));
            if let Some(t) = m.trigger {
                out.push_str(&format!("trigger = \"{}\"\n", t.config_key()));
            }
            out.push_str(&format!(
                "trigger_mode = \"{}\"\n",
                m.trigger_mode.config_key()
            ));

            match &m.kind {
                MacroKind::Repeat {
                    input,
                    interval_ms,
                    hold_ms,
                    jitter_ms,
                    repeat_count,
                } => {
                    out.push_str("kind = \"repeat\"\n");
                    out.push_str(&format!("input = \"{}\"\n", input.config_key()));
                    out.push_str(&format!("interval_ms = {interval_ms}\n"));
                    out.push_str(&format!("hold_ms = {hold_ms}\n"));
                    out.push_str(&format!("jitter_ms = {jitter_ms}\n"));
                    out.push_str(&format!("repeat_count = {repeat_count}\n"));
                }
                MacroKind::ToggleHold { input } => {
                    out.push_str("kind = \"hold\"\n");
                    out.push_str(&format!("input = \"{}\"\n", input.config_key()));
                }
                MacroKind::Sequence {
                    steps,
                    repeat_count,
                } => {
                    out.push_str("kind = \"sequence\"\n");
                    out.push_str(&format!("repeat_count = {repeat_count}\n"));
                    for step in steps {
                        out.push_str(&format!("step = \"{}\"\n", encode_step(step)));
                    }
                }
            }
        }
    }

    out
}

pub fn parse_config(src: &str) -> Option<AppConfig> {
    #[derive(Clone, Copy, PartialEq, Eq)]
    enum Section {
        Root,
        Profile,
        Macro,
    }

    let mut panic_key = InputCode::F12;
    let mut active_profile = 0usize;
    let mut profiles: Vec<Profile> = Vec::new();
    let mut section = Section::Root;

    // Pending macro fields
    struct PendingMacro {
        id: String,
        name: String,
        enabled: bool,
        trigger: Option<InputCode>,
        trigger_mode: TriggerMode,
        kind: String,
        input: InputCode,
        interval_ms: u32,
        hold_ms: u32,
        jitter_ms: u32,
        repeat_count: u32,
        steps: Vec<Step>,
    }

    impl PendingMacro {
        fn new() -> Self {
            Self {
                id: String::new(),
                name: "Untitled Macro".into(),
                enabled: true,
                trigger: None,
                trigger_mode: TriggerMode::Toggle,
                kind: "repeat".into(),
                input: InputCode::Lmb,
                interval_ms: 500,
                hold_ms: 25,
                jitter_ms: 0,
                repeat_count: 0,
                steps: Vec::new(),
            }
        }

        fn finish(self) -> MacroDef {
            let kind = match self.kind.as_str() {
                "hold" => MacroKind::ToggleHold { input: self.input },
                "sequence" => MacroKind::Sequence {
                    steps: self.steps,
                    repeat_count: self.repeat_count,
                },
                _ => MacroKind::Repeat {
                    input: self.input,
                    interval_ms: self.interval_ms.max(10),
                    hold_ms: self.hold_ms.max(5),
                    jitter_ms: self.jitter_ms,
                    repeat_count: self.repeat_count,
                },
            };
            let id = if self.id.is_empty() {
                slugify(&self.name)
            } else {
                self.id
            };
            MacroDef {
                id,
                name: self.name,
                enabled: self.enabled,
                trigger: self.trigger,
                trigger_mode: self.trigger_mode,
                kind,
            }
        }
    }

    let mut current_macro: Option<PendingMacro> = None;

    let flush_macro = |profiles: &mut Vec<Profile>, current_macro: &mut Option<PendingMacro>| {
        if let Some(pm) = current_macro.take()
            && let Some(p) = profiles.last_mut()
        {
            p.macros.push(pm.finish());
        }
    };

    for raw_line in src.lines() {
        let line = raw_line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        if line == "[[profile]]" {
            flush_macro(&mut profiles, &mut current_macro);
            profiles.push(Profile {
                id: format!("profile-{}", profiles.len() + 1),
                name: format!("Profile {}", profiles.len() + 1),
                window_filter: String::new(),
                macros: Vec::new(),
            });
            section = Section::Profile;
            continue;
        }
        if line == "[[macro]]" {
            flush_macro(&mut profiles, &mut current_macro);
            if profiles.is_empty() {
                profiles.push(Profile {
                    id: "general".into(),
                    name: "General".into(),
                    window_filter: String::new(),
                    macros: Vec::new(),
                });
            }
            current_macro = Some(PendingMacro::new());
            section = Section::Macro;
            continue;
        }

        let Some((k, v)) = line.split_once('=') else {
            continue;
        };
        let key = k.trim();
        let val = v.trim();

        match section {
            Section::Root => match key {
                "panic_key" => {
                    if let Some(code) = unquote(val).and_then(|s| InputCode::parse(&s)) {
                        panic_key = code;
                    }
                }
                "active_profile" => {
                    if let Ok(idx) = val.parse::<usize>() {
                        active_profile = idx;
                    }
                }
                _ => {}
            },
            Section::Profile => {
                if let Some(p) = profiles.last_mut() {
                    match key {
                        "id" => {
                            if let Some(s) = unquote(val) {
                                p.id = s;
                            }
                        }
                        "name" => {
                            if let Some(s) = unquote(val) {
                                p.name = s;
                            }
                        }
                        "window_filter" => {
                            if let Some(s) = unquote(val) {
                                p.window_filter = s;
                            }
                        }
                        _ => {}
                    }
                }
            }
            Section::Macro => {
                if let Some(pm) = current_macro.as_mut() {
                    match key {
                        "id" => {
                            if let Some(s) = unquote(val) {
                                pm.id = s;
                            }
                        }
                        "name" => {
                            if let Some(s) = unquote(val) {
                                pm.name = s;
                            }
                        }
                        "enabled" => {
                            pm.enabled = val == "true";
                        }
                        "trigger" => {
                            pm.trigger = unquote(val).and_then(|s| InputCode::parse(&s));
                        }
                        "trigger_mode" => {
                            if let Some(m) = unquote(val).and_then(|s| TriggerMode::parse(&s)) {
                                pm.trigger_mode = m;
                            }
                        }
                        "kind" => {
                            if let Some(s) = unquote(val) {
                                pm.kind = s;
                            }
                        }
                        "input" => {
                            if let Some(c) = unquote(val).and_then(|s| InputCode::parse(&s)) {
                                pm.input = c;
                            }
                        }
                        "interval_ms" => {
                            if let Ok(n) = val.parse::<u32>() {
                                pm.interval_ms = n;
                            }
                        }
                        "hold_ms" => {
                            if let Ok(n) = val.parse::<u32>() {
                                pm.hold_ms = n;
                            }
                        }
                        "jitter_ms" => {
                            if let Ok(n) = val.parse::<u32>() {
                                pm.jitter_ms = n;
                            }
                        }
                        "repeat_count" => {
                            if let Ok(n) = val.parse::<u32>() {
                                pm.repeat_count = n;
                            }
                        }
                        "step" => {
                            if let Some(step) = unquote(val).and_then(|s| decode_step(&s)) {
                                pm.steps.push(step);
                            }
                        }
                        _ => {}
                    }
                }
            }
        }
    }

    flush_macro(&mut profiles, &mut current_macro);
    if profiles.is_empty() {
        return None;
    }
    if active_profile >= profiles.len() {
        active_profile = 0;
    }
    Some(AppConfig {
        panic_key,
        active_profile,
        profiles,
    })
}

fn encode_step(step: &Step) -> String {
    match *step {
        Step::Tap { input, hold_ms } => format!("tap:{}:{hold_ms}", input.config_key()),
        Step::Down(input) => format!("down:{}", input.config_key()),
        Step::Up(input) => format!("up:{}", input.config_key()),
        Step::Wait { ms, jitter_ms } => format!("wait:{ms}:{jitter_ms}"),
        Step::MoveRel { dx, dy } => format!("move:{dx}:{dy}"),
        Step::Scroll { delta } => format!("scroll:{delta}"),
    }
}

fn decode_step(s: &str) -> Option<Step> {
    let mut parts = s.split(':');
    let op = parts.next()?;
    match op {
        "tap" => {
            let input = InputCode::parse(parts.next()?)?;
            let hold_ms = parts.next().and_then(|v| v.parse().ok()).unwrap_or(25);
            Some(Step::Tap { input, hold_ms })
        }
        "down" => Some(Step::Down(InputCode::parse(parts.next()?)?)),
        "up" => Some(Step::Up(InputCode::parse(parts.next()?)?)),
        "wait" => {
            let ms = parts.next()?.parse().ok()?;
            let jitter_ms = parts.next().and_then(|v| v.parse().ok()).unwrap_or(0);
            Some(Step::Wait { ms, jitter_ms })
        }
        "move" => {
            let dx = parts.next()?.parse().ok()?;
            let dy = parts.next()?.parse().ok()?;
            Some(Step::MoveRel { dx, dy })
        }
        "scroll" => {
            let delta = parts.next()?.parse().ok()?;
            Some(Step::Scroll { delta })
        }
        _ => None,
    }
}

fn escape_str(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for ch in s.chars() {
        match ch {
            '\\' => out.push_str("\\\\"),
            '"' => out.push_str("\\\""),
            '\n' => out.push_str("\\n"),
            '\r' => {}
            _ => out.push(ch),
        }
    }
    out
}

fn unquote(val: &str) -> Option<String> {
    let s = val.strip_prefix('"')?.strip_suffix('"')?;
    let mut out = String::with_capacity(s.len());
    let mut chars = s.chars();
    while let Some(ch) = chars.next() {
        if ch == '\\' {
            match chars.next() {
                Some('"') => out.push('"'),
                Some('\\') => out.push('\\'),
                Some('n') => out.push('\n'),
                Some(other) => out.push(other),
                None => break,
            }
        } else {
            out.push(ch);
        }
    }
    Some(out)
}

pub fn slugify(name: &str) -> String {
    let mut out = String::new();
    let mut prev_dash = false;
    for ch in name.chars() {
        if ch.is_ascii_alphanumeric() {
            out.push(ch.to_ascii_lowercase());
            prev_dash = false;
        } else if !prev_dash && !out.is_empty() {
            out.push('-');
            prev_dash = true;
        }
    }
    if out.ends_with('-') {
        out.pop();
    }
    if out.is_empty() { "macro".into() } else { out }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn starter_config_round_trips_identically() {
        let orig = AppConfig::starter();
        let text = serialize_config(&orig);
        let parsed = parse_config(&text).expect("valid serialized config");
        assert_eq!(orig, parsed);
    }
}

//! Full K·A·R·E·L·I suite layout, rendering, and deterministic offscreen PNG export.

use std::fs::File;
use std::io::BufWriter;
use std::path::Path;

use golem_core::model::format_duration_ms;
use golem_core::theme::{RADIUS_FIELD, RADIUS_PAD, RADIUS_PANEL, RADIUS_SEGMENT};
use golem_core::{InputCode, MacroKind, Palette, Step, TriggerMode};
use golem_engine::RuntimeSnapshot;
use tiny_skia::Pixmap;

use crate::canvas::{Canvas, Fonts, Rect, Weight};
use crate::state::{CaptureKind, HitId, HitRegion, UiState};

pub const DEFAULT_WIDTH: u32 = 960;
pub const DEFAULT_HEIGHT: u32 = 620;

/// Renders the entire Golem Macro UI into `pixmap` and populates `ui.hits` for interaction.
pub fn render_ui(
    pixmap: &mut Pixmap,
    fonts: &Fonts,
    scale: f32,
    ui: &mut UiState,
    runtime: &RuntimeSnapshot,
) {
    let w = pixmap.width() as f32 / scale;
    let h = pixmap.height() as f32 / scale;
    let pal = Palette::for_mode(ui.theme);

    ui.hits.clear();
    let mut c = Canvas::new(pixmap, fonts, scale);
    c.clear(pal.bg);

    let rail_w = 208.0f32.min(w * 0.24);
    let insp_w = 312.0f32.min(w * 0.36);
    let main_x = rail_w;
    let main_w = (w - rail_w - insp_w).max(240.0);
    let insp_x = main_x + main_w;

    // 1. Left Profile Rail
    draw_rail(&mut c, Rect::new(0.0, 0.0, rail_w, h), pal, ui, runtime);

    // 2. Center Macro Workspace
    draw_main_pane(&mut c, Rect::new(main_x, 0.0, main_w, h), pal, ui, runtime);

    // 3. Right Quick Editor / Inspector
    draw_inspector(&mut c, Rect::new(insp_x, 0.0, insp_w, h), pal, ui, runtime);

    // Vertical 1 px hairlines separating the three panes
    c.draw_line(rail_w, 0.0, rail_w, h, 1.0, pal.line);
    c.draw_line(insp_x, 0.0, insp_x, h, 1.0, pal.line);

    // 4. Optional Shortcuts Modal Overlay
    if ui.show_shortcuts {
        draw_shortcuts_modal(&mut c, w, h, pal, ui);
    }
}

fn draw_rail(
    c: &mut Canvas<'_>,
    area: Rect,
    pal: Palette,
    ui: &mut UiState,
    runtime: &RuntimeSnapshot,
) {
    c.fill_rect(area, pal.panel);

    // Brand lockup at top
    c.draw_brand_mark(area.x + 16.0, 16.0, 34.0, pal.red);
    c.draw_text(
        "Golem",
        area.x + 60.0,
        17.0,
        15.5,
        Weight::SemiBold,
        pal.text,
    );
    c.draw_text(
        "MACRO",
        area.x + 60.0,
        34.0,
        10.0,
        Weight::Medium,
        pal.muted,
    );

    c.draw_line(
        area.x + 14.0,
        64.0,
        area.right() - 14.0,
        64.0,
        1.0,
        pal.line,
    );

    // Profiles header
    c.draw_text(
        "PROFILES",
        area.x + 16.0,
        78.0,
        10.5,
        Weight::SemiBold,
        pal.faint,
    );

    let mut y = 100.0;
    for (idx, profile) in ui.config.profiles.iter().enumerate() {
        let row = Rect::new(area.x + 10.0, y, area.w - 20.0, 38.0);
        let active = idx == ui.config.active_profile;
        let hovered = ui.hovered == Some(HitId::SelectProfile(idx));
        if active {
            c.fill_rounded_rect(row, RADIUS_FIELD, pal.surface);
            c.stroke_rounded_rect(row, RADIUS_FIELD, 1.0, pal.line_strong);
        } else if hovered {
            c.fill_rounded_rect(row, RADIUS_FIELD, pal.surface.with_alpha(150));
        }

        // Running dot if any macro in this profile is active
        let any_running = profile
            .macros
            .iter()
            .any(|m| runtime.active.iter().any(|a| a.macro_id == m.id));
        if any_running {
            c.fill_circle(row.x + 13.0, row.y + row.h * 0.5, 4.0, pal.red);
        } else {
            c.fill_circle(
                row.x + 13.0,
                row.y + row.h * 0.5,
                3.0,
                if active { pal.text } else { pal.faint },
            );
        }

        c.draw_text_clipped(
            &profile.name,
            row.x + 26.0,
            row.y + 11.0,
            row.w - 60.0,
            13.5,
            if active {
                Weight::SemiBold
            } else {
                Weight::Medium
            },
            if active { pal.text } else { pal.muted },
        );

        let cnt = format!("{}", profile.macros.len());
        let pill = Rect::new(row.right() - 28.0, row.y + 9.0, 20.0, 20.0);
        c.fill_rounded_rect(pill, 6.0, if active { pal.surface_2 } else { pal.surface });
        c.draw_text_centered(&cnt, pill, 11.0, Weight::Medium, pal.muted);

        ui.hits.push(HitRegion {
            rect: row,
            id: HitId::SelectProfile(idx),
        });
        y += 44.0;
    }

    // "+ New Profile" ghost button
    let add_btn = Rect::new(area.x + 10.0, y + 4.0, area.w - 20.0, 32.0);
    let add_hov = ui.hovered == Some(HitId::AddProfile);
    if add_hov {
        c.fill_rounded_rect(add_btn, RADIUS_FIELD, pal.surface);
    }
    c.stroke_rounded_rect(add_btn, RADIUS_FIELD, 1.0, pal.line);
    c.draw_plus_icon(
        add_btn.x + 18.0,
        add_btn.y + add_btn.h * 0.5,
        4.5,
        pal.muted,
    );
    c.draw_text(
        "New Profile",
        add_btn.x + 30.0,
        add_btn.y + 9.0,
        12.5,
        Weight::Medium,
        pal.muted,
    );
    ui.hits.push(HitRegion {
        rect: add_btn,
        id: HitId::AddProfile,
    });

    // Bottom section: Focus Guard card + Panic Stop button
    let panic_rect = Rect::new(area.x + 12.0, area.bottom() - 56.0, area.w - 24.0, 42.0);
    let focus_rect = Rect::new(area.x + 12.0, panic_rect.y - 78.0, area.w - 24.0, 66.0);

    // Focus Guard card
    let filter_text = ui
        .config
        .current_profile()
        .map(|p| p.window_filter.as_str())
        .unwrap_or("");
    let guard_on = !filter_text.is_empty();
    let guard_works = runtime.focus_guard_available;
    let fg_hov = ui.hovered == Some(HitId::ToggleFocusGuard);
    c.fill_rounded_rect(
        focus_rect,
        RADIUS_FIELD,
        if fg_hov { pal.surface_2 } else { pal.surface },
    );
    c.stroke_rounded_rect(focus_rect, RADIUS_FIELD, 1.0, pal.line);
    c.draw_text(
        "FOCUS GUARD",
        focus_rect.x + 12.0,
        focus_rect.y + 10.0,
        10.0,
        Weight::SemiBold,
        pal.faint,
    );
    c.draw_text_clipped(
        if guard_on { filter_text } else { "Any window" },
        focus_rect.x + 12.0,
        focus_rect.y + 26.0,
        focus_rect.w - 24.0,
        13.0,
        Weight::SemiBold,
        if guard_on { pal.text } else { pal.muted },
    );
    c.draw_text(
        match (guard_on, guard_works) {
            (true, true) => "Pauses on Alt-Tab · Click to toggle",
            (true, false) => "Not supported here · Runs anywhere",
            (false, _) => "Active everywhere · Click to scope",
        },
        focus_rect.x + 12.0,
        focus_rect.y + 44.0,
        10.0,
        Weight::Regular,
        pal.muted,
    );
    ui.hits.push(HitRegion {
        rect: focus_rect,
        id: HitId::ToggleFocusGuard,
    });

    // Panic Stop button (restrained neutral with red icon; full red on hover)
    let any_active = !runtime.active.is_empty() || runtime.recording;
    let panic_hov = ui.hovered == Some(HitId::PanicStop);
    let panic_bg = if panic_hov {
        pal.red
    } else if any_active {
        pal.surface_2
    } else {
        pal.surface
    };
    let panic_fg = if panic_hov {
        golem_core::Rgba::rgb(0xFF, 0xFF, 0xFF)
    } else {
        pal.text
    };
    let stop_icon_fg = if panic_hov {
        golem_core::Rgba::rgb(0xFF, 0xFF, 0xFF)
    } else if any_active {
        pal.red
    } else {
        pal.muted
    };
    c.fill_rounded_rect(panic_rect, RADIUS_FIELD, panic_bg);
    if !panic_hov {
        c.stroke_rounded_rect(
            panic_rect,
            RADIUS_FIELD,
            1.0,
            if any_active {
                pal.line_strong
            } else {
                pal.line
            },
        );
    }
    c.draw_stop_icon(
        panic_rect.x + 19.0,
        panic_rect.y + panic_rect.h * 0.5,
        5.0,
        stop_icon_fg,
    );
    c.draw_text(
        "Panic Stop",
        panic_rect.x + 33.0,
        panic_rect.y + 13.5,
        13.0,
        Weight::SemiBold,
        panic_fg,
    );
    let keycap = Rect::new(panic_rect.right() - 44.0, panic_rect.y + 9.0, 34.0, 24.0);
    c.fill_rounded_rect(
        keycap,
        6.0,
        if panic_hov {
            golem_core::Rgba::new(0, 0, 0, 64)
        } else {
            pal.panel
        },
    );
    c.draw_text_centered(
        ui.config.panic_key.label(),
        keycap,
        11.0,
        Weight::SemiBold,
        panic_fg,
    );
    ui.hits.push(HitRegion {
        rect: panic_rect,
        id: HitId::PanicStop,
    });
}

fn draw_main_pane(
    c: &mut Canvas<'_>,
    area: Rect,
    pal: Palette,
    ui: &mut UiState,
    runtime: &RuntimeSnapshot,
) {
    let pad = 20.0;
    let inner_x = area.x + pad;
    let inner_w = area.w - pad * 2.0;

    // Header
    let profile_name = ui
        .config
        .current_profile()
        .map_or("Macros", |p| p.name.as_str());
    c.draw_text(
        profile_name,
        inner_x,
        18.0,
        20.0,
        Weight::SemiBold,
        pal.text,
    );

    // Header right actions: "+ New Macro", theme toggle, "?" shortcuts
    let help_btn = Rect::new(area.right() - pad - 32.0, 16.0, 32.0, 32.0);
    draw_small_btn(
        c,
        help_btn,
        "?",
        ui.hovered == Some(HitId::ToggleShortcuts),
        pal,
    );
    ui.hits.push(HitRegion {
        rect: help_btn,
        id: HitId::ToggleShortcuts,
    });

    let theme_btn = Rect::new(help_btn.x - 40.0, 16.0, 32.0, 32.0);
    let theme_lbl = match ui.theme {
        golem_core::ThemeMode::Dark => "L",
        golem_core::ThemeMode::Light => "D",
    };
    draw_small_btn(
        c,
        theme_btn,
        theme_lbl,
        ui.hovered == Some(HitId::ToggleTheme),
        pal,
    );
    ui.hits.push(HitRegion {
        rect: theme_btn,
        id: HitId::ToggleTheme,
    });

    let new_btn = Rect::new(theme_btn.x - 116.0, 16.0, 108.0, 32.0);
    let new_hov = ui.hovered == Some(HitId::AddMacro);
    c.fill_rounded_rect(
        new_btn,
        RADIUS_FIELD,
        if new_hov { pal.text } else { pal.lit },
    );
    c.draw_text_centered("+ New Macro", new_btn, 12.5, Weight::SemiBold, pal.on_lit);
    ui.hits.push(HitRegion {
        rect: new_btn,
        id: HitId::AddMacro,
    });

    let mut y = 64.0;

    // Live Running Status Pill OR Diagnostics Banner
    if let Some(first) = runtime.active.first() {
        let banner = Rect::new(inner_x, y, inner_w, 38.0);
        c.fill_rounded_rect(banner, RADIUS_SEGMENT, pal.panel);
        c.stroke_rounded_rect(banner, RADIUS_SEGMENT, 1.0, pal.line_strong);
        c.fill_circle(banner.x + 16.0, banner.y + banner.h * 0.5, 4.5, pal.red);
        let state_txt = if first.paused_by_focus {
            format!(
                "PAUSED (Focus Guard) · {} · {} hits",
                first.macro_name, first.hits
            )
        } else {
            format!(
                "RUNNING · {} · {} hits · {}s",
                first.macro_name, first.hits, first.elapsed_secs
            )
        };
        c.draw_text_clipped(
            &state_txt,
            banner.x + 30.0,
            banner.y + 11.5,
            banner.w - 110.0,
            12.5,
            Weight::SemiBold,
            pal.text,
        );
        let stop_pill = Rect::new(banner.right() - 74.0, banner.y + 7.0, 64.0, 24.0);
        c.fill_rounded_rect(stop_pill, 8.0, pal.surface);
        c.stroke_rounded_rect(stop_pill, 8.0, 1.0, pal.line_strong);
        c.draw_text_centered("Stop", stop_pill, 11.5, Weight::SemiBold, pal.red_text);
        ui.hits.push(HitRegion {
            rect: stop_pill,
            id: HitId::PanicStop,
        });
        y += 48.0;
    } else if runtime.recording {
        let banner = Rect::new(inner_x, y, inner_w, 38.0);
        c.fill_rounded_rect(banner, RADIUS_SEGMENT, pal.panel);
        c.stroke_rounded_rect(banner, RADIUS_SEGMENT, 1.0, pal.red);
        c.fill_circle(banner.x + 16.0, banner.y + banner.h * 0.5, 4.5, pal.red);
        let txt = format!(
            "RECORDING · {} events · Don't type passwords · F12 stops",
            runtime.recorded_step_count
        );
        c.draw_text_clipped(
            &txt,
            banner.x + 30.0,
            banner.y + 11.5,
            banner.w - 44.0,
            12.5,
            Weight::SemiBold,
            pal.text,
        );
        y += 48.0;
    } else if let Some(hint) = runtime.diagnostics.hint.as_deref() {
        let banner = Rect::new(inner_x, y, inner_w, 34.0);
        c.fill_rounded_rect(banner, RADIUS_FIELD, pal.panel);
        c.stroke_rounded_rect(banner, RADIUS_FIELD, 1.0, pal.line);
        c.fill_circle(banner.x + 14.0, banner.y + banner.h * 0.5, 3.5, pal.amber);
        c.draw_text_clipped(
            hint,
            banner.x + 26.0,
            banner.y + 10.5,
            banner.w - 36.0,
            11.5,
            Weight::Regular,
            pal.muted,
        );
        y += 44.0;
    }

    // Reserve space at bottom for the Interactive Test Pad
    let pad_h = 84.0;
    let test_rect = Rect::new(inner_x, area.bottom() - pad_h - 16.0, inner_w, pad_h);
    let list_bottom = test_rect.y - 14.0;

    // Macro Cards
    if let Some(profile) = ui.config.current_profile() {
        for (idx, m) in profile.macros.iter().enumerate() {
            let card_h = 72.0;
            if y + card_h > list_bottom {
                break;
            }
            let card = Rect::new(inner_x, y, inner_w, card_h);
            let selected = idx == ui.selected_macro;
            let running = runtime.active.iter().find(|a| a.macro_id == m.id);
            let hovered = ui.hovered == Some(HitId::SelectMacro(idx));

            c.fill_rounded_rect(
                card,
                RADIUS_PAD,
                if selected {
                    pal.panel
                } else if hovered {
                    pal.panel.with_alpha(220)
                } else {
                    pal.panel
                },
            );
            c.stroke_rounded_rect(
                card,
                RADIUS_PAD,
                if selected || running.is_some() {
                    1.4
                } else {
                    1.0
                },
                if selected || running.is_some() {
                    pal.line_strong
                } else {
                    pal.line
                },
            );

            // Play / Stop circular button
            let play_btn = Rect::new(card.x + 14.0, card.y + 18.0, 36.0, 36.0);
            let play_hov = ui.hovered == Some(HitId::RunStopMacro(idx));
            let play_bg = if running.is_some() {
                pal.red
            } else if play_hov {
                pal.lit
            } else {
                pal.surface
            };
            let play_fg = if running.is_some() {
                golem_core::Rgba::rgb(0xFF, 0xFF, 0xFF)
            } else if play_hov {
                pal.on_lit
            } else {
                pal.text
            };
            c.fill_rounded_rect(play_btn, 18.0, play_bg);
            if running.is_some() {
                c.draw_stop_icon(play_btn.x + 18.0, play_btn.y + 18.0, 5.5, play_fg);
            } else {
                c.draw_play_icon(play_btn.x + 18.5, play_btn.y + 18.0, 8.5, play_fg);
            }

            // Card Title + Summary
            let tx = play_btn.right() + 14.0;
            let text_max_w = (card.w - 156.0).max(80.0);
            c.draw_text_clipped(
                &m.name,
                tx,
                card.y + 15.0,
                text_max_w,
                14.5,
                Weight::SemiBold,
                pal.text,
            );

            let sub = if let Some(active) = running {
                format!("{} · {} hits", m.kind.summary(), active.hits)
            } else {
                m.kind.summary()
            };
            c.draw_text_clipped(
                &sub,
                tx,
                card.y + 37.0,
                text_max_w,
                12.0,
                Weight::Regular,
                pal.muted,
            );

            // Right side: Trigger mode tag + Hotkey keycap
            let key_lbl = m.trigger_label();
            let kw = (c.fonts.measure(key_lbl, 11.5, Weight::SemiBold) + 18.0).max(40.0);
            let key_rect = Rect::new(card.right() - kw - 14.0, card.y + 14.0, kw, 24.0);
            c.fill_rounded_rect(key_rect, 7.0, pal.surface);
            c.stroke_rounded_rect(key_rect, 7.0, 1.0, pal.line_strong);
            c.draw_text_centered(key_lbl, key_rect, 11.5, Weight::SemiBold, pal.text);

            let mode_lbl = format!("{} · {}", m.kind.archetype_name(), m.trigger_mode.label());
            let mw = c.fonts.measure(&mode_lbl, 10.5, Weight::Medium);
            c.draw_text(
                &mode_lbl,
                card.right() - mw - 14.0,
                card.y + 44.0,
                10.5,
                Weight::Medium,
                if running.is_some() {
                    pal.red_text
                } else {
                    pal.faint
                },
            );

            ui.hits.push(HitRegion {
                rect: card,
                id: HitId::SelectMacro(idx),
            });
            ui.hits.push(HitRegion {
                rect: play_btn,
                id: HitId::RunStopMacro(idx),
            });

            y += card_h + 10.0;
        }
    }

    // Interactive Test Pad
    let tp_hov = ui.hovered == Some(HitId::TestPad);
    c.fill_rounded_rect(
        test_rect,
        RADIUS_PAD,
        if tp_hov { pal.surface } else { pal.panel },
    );
    c.stroke_rounded_rect(
        test_rect,
        RADIUS_PAD,
        1.0,
        if tp_hov { pal.line_strong } else { pal.line },
    );
    c.draw_text(
        "LIVE TEST PAD",
        test_rect.x + 14.0,
        test_rect.y + 12.0,
        10.0,
        Weight::SemiBold,
        pal.faint,
    );
    let tp_main = if ui.test_pad.hits == 0 {
        "Click or press keys here to verify cadence".into()
    } else if let Some(ms) = ui.test_pad.last_interval_ms {
        let rate = if ms > 0 { 1000.0 / f64::from(ms) } else { 0.0 };
        format!(
            "{} hits · last: {} · interval: {} ms ({:.2}/s)",
            ui.test_pad.hits, ui.test_pad.last_label, ms, rate
        )
    } else {
        format!(
            "{} hit · last: {}",
            ui.test_pad.hits, ui.test_pad.last_label
        )
    };
    c.draw_text_clipped(
        &tp_main,
        test_rect.x + 14.0,
        test_rect.y + 32.0,
        test_rect.w - 92.0,
        13.0,
        Weight::Medium,
        pal.text,
    );
    c.draw_text(
        &format!(
            "Backend: {} · Global hotkeys: {}",
            runtime.diagnostics.injector_name,
            if runtime.diagnostics.hotkey_listener_ready {
                "Direct"
            } else {
                "IPC / Niri binds"
            }
        ),
        test_rect.x + 14.0,
        test_rect.y + 56.0,
        11.0,
        Weight::Regular,
        pal.muted,
    );

    let reset_btn = Rect::new(test_rect.right() - 68.0, test_rect.y + 12.0, 56.0, 24.0);
    draw_small_btn(
        c,
        reset_btn,
        "Reset",
        ui.hovered == Some(HitId::TestPadReset),
        pal,
    );

    ui.hits.push(HitRegion {
        rect: test_rect,
        id: HitId::TestPad,
    });
    ui.hits.push(HitRegion {
        rect: reset_btn,
        id: HitId::TestPadReset,
    });
}

fn draw_inspector(
    c: &mut Canvas<'_>,
    area: Rect,
    pal: Palette,
    ui: &mut UiState,
    runtime: &RuntimeSnapshot,
) {
    c.fill_rect(area, pal.panel);
    let pad = 18.0;
    let x = area.x + pad;
    let w = area.w - pad * 2.0;

    let Some(m) = ui.selected_macro_ref().cloned() else {
        c.draw_text(
            "No macro selected",
            x,
            28.0,
            14.0,
            Weight::Medium,
            pal.muted,
        );
        return;
    };

    c.draw_text("QUICK EDITOR", x, 18.0, 10.0, Weight::SemiBold, pal.faint);
    c.draw_text_clipped(&m.name, x, 34.0, w, 17.0, Weight::SemiBold, pal.text);

    // 1. Archetype segmented control: Repeat | Hold | Sequence
    let seg_y = 66.0;
    let seg_rect = Rect::new(x, seg_y, w, 34.0);
    c.fill_rounded_rect(seg_rect, RADIUS_FIELD, pal.surface);
    c.stroke_rounded_rect(seg_rect, RADIUS_FIELD, 1.0, pal.line);

    let active_arch = match m.kind {
        MacroKind::Repeat { .. } => 0u8,
        MacroKind::ToggleHold { .. } => 1u8,
        MacroKind::Sequence { .. } => 2u8,
    };
    let labels = ["Repeat", "Hold", "Sequence"];
    let sw = (w - 6.0) / 3.0;
    for (i, label) in labels.iter().enumerate() {
        let r = Rect::new(x + 3.0 + sw * i as f32, seg_y + 3.0, sw, 28.0);
        let is_cur = active_arch == i as u8;
        if is_cur {
            c.fill_rounded_rect(r, 7.0, pal.lit);
        }
        c.draw_text_centered(
            label,
            r,
            12.0,
            Weight::SemiBold,
            if is_cur { pal.on_lit } else { pal.muted },
        );
        ui.hits.push(HitRegion {
            rect: r,
            id: HitId::SetArchetype(i as u8),
        });
    }

    // 2. Trigger Key + Mode
    let mut y = 118.0;
    c.draw_text("TRIGGER HOTKEY", x, y, 10.0, Weight::SemiBold, pal.faint);
    y += 18.0;

    let trig_btn = Rect::new(x, y, w, 36.0);
    let capturing_trig = matches!(ui.capture, Some((CaptureKind::TriggerKey, _)));
    c.fill_rounded_rect(
        trig_btn,
        RADIUS_FIELD,
        if capturing_trig {
            pal.surface_2
        } else {
            pal.surface
        },
    );
    c.stroke_rounded_rect(
        trig_btn,
        RADIUS_FIELD,
        if capturing_trig { 1.5 } else { 1.0 },
        if capturing_trig {
            pal.red
        } else {
            pal.line_strong
        },
    );
    c.draw_text(
        if capturing_trig {
            "Press any key or mouse button..."
        } else {
            m.trigger_label()
        },
        trig_btn.x + 12.0,
        trig_btn.y + 10.5,
        13.0,
        Weight::SemiBold,
        if capturing_trig {
            pal.red_text
        } else {
            pal.text
        },
    );
    if !capturing_trig {
        c.draw_text(
            "Click to rebind",
            trig_btn.right() - 88.0,
            trig_btn.y + 11.5,
            11.0,
            Weight::Regular,
            pal.muted,
        );
    }
    ui.hits.push(HitRegion {
        rect: trig_btn,
        id: HitId::CaptureTrigger,
    });

    y += 44.0;
    // Trigger Mode pills: Toggle | Hold | Once
    let modes = [TriggerMode::Toggle, TriggerMode::Hold, TriggerMode::Once];
    let mw = (w - 12.0) / 3.0;
    for (i, mode) in modes.iter().enumerate() {
        let r = Rect::new(x + (mw + 6.0) * i as f32, y, mw, 28.0);
        let sel = m.trigger_mode == *mode;
        c.fill_rounded_rect(r, 8.0, if sel { pal.surface_2 } else { pal.surface });
        c.stroke_rounded_rect(r, 8.0, 1.0, if sel { pal.line_strong } else { pal.line });
        c.draw_text_centered(
            mode.label(),
            r,
            11.5,
            if sel {
                Weight::SemiBold
            } else {
                Weight::Medium
            },
            if sel { pal.text } else { pal.muted },
        );
        ui.hits.push(HitRegion {
            rect: r,
            id: HitId::SetTriggerMode(*mode),
        });
    }

    y += 44.0;
    c.draw_line(x, y, x + w, y, 1.0, pal.line);
    y += 16.0;

    // 3. Archetype-specific easy controls
    match &m.kind {
        MacroKind::Repeat {
            input,
            interval_ms,
            hold_ms,
            jitter_ms,
            ..
        } => {
            c.draw_text("ACTION INPUT", x, y, 10.0, Weight::SemiBold, pal.faint);
            y += 15.0;

            let inp_btn = Rect::new(x, y, w, 32.0);
            let cap_inp = matches!(ui.capture, Some((CaptureKind::ActionInput, _)));
            c.fill_rounded_rect(inp_btn, RADIUS_FIELD, pal.surface);
            c.stroke_rounded_rect(
                inp_btn,
                RADIUS_FIELD,
                if cap_inp { 1.5 } else { 1.0 },
                if cap_inp { pal.red } else { pal.line_strong },
            );
            c.draw_text(
                if cap_inp {
                    "Press input to emit..."
                } else {
                    input.label()
                },
                inp_btn.x + 12.0,
                inp_btn.y + 8.5,
                13.0,
                Weight::SemiBold,
                if cap_inp { pal.red_text } else { pal.text },
            );
            if !cap_inp {
                c.draw_text(
                    "Capture",
                    inp_btn.right() - 56.0,
                    inp_btn.y + 9.5,
                    11.0,
                    Weight::Regular,
                    pal.muted,
                );
            }
            ui.hits.push(HitRegion {
                rect: inp_btn,
                id: HitId::CaptureActionInput,
            });

            y += 37.0;
            // Quick input chips
            let quick_inputs = [
                InputCode::Lmb,
                InputCode::Rmb,
                InputCode::Space,
                InputCode::E,
            ];
            let cw = (w - 18.0) / 4.0;
            for (i, code) in quick_inputs.iter().enumerate() {
                let r = Rect::new(x + (cw + 6.0) * i as f32, y, cw, 24.0);
                let sel = *input == *code;
                c.fill_rounded_rect(r, 7.0, if sel { pal.lit } else { pal.surface });
                c.draw_text_centered(
                    code.label(),
                    r,
                    11.0,
                    Weight::SemiBold,
                    if sel { pal.on_lit } else { pal.muted },
                );
                ui.hits.push(HitRegion {
                    rect: r,
                    id: HitId::QuickInput(*code),
                });
            }

            y += 34.0;
            c.draw_text("INTERVAL (CYCLE)", x, y, 10.0, Weight::SemiBold, pal.faint);
            if *hold_ms > 50 {
                let rest = interval_ms.saturating_sub(*hold_ms).max(1);
                let wait_lbl = format!("WAIT {}", format_duration_ms(rest));
                let lw = c.fonts.measure(&wait_lbl, 10.0, Weight::Medium);
                c.draw_text(&wait_lbl, x + w - lw, y, 10.0, Weight::Medium, pal.muted);
            }
            y += 15.0;

            // Stepper row: [-25]  [  625 ms  ]  [+25]
            let minus_r = Rect::new(x, y, 48.0, 30.0);
            let plus_r = Rect::new(x + w - 48.0, y, 48.0, 30.0);
            let val_r = Rect::new(minus_r.right() + 8.0, y, w - 112.0, 30.0);
            draw_small_btn(
                c,
                minus_r,
                "-25",
                ui.hovered == Some(HitId::IntervalDelta(-25)),
                pal,
            );
            draw_small_btn(
                c,
                plus_r,
                "+25",
                ui.hovered == Some(HitId::IntervalDelta(25)),
                pal,
            );
            c.fill_rounded_rect(val_r, RADIUS_FIELD, pal.bg);
            c.stroke_rounded_rect(val_r, RADIUS_FIELD, 1.0, pal.line_strong);
            c.draw_text_centered(
                &format_duration_ms(*interval_ms),
                val_r,
                13.5,
                Weight::SemiBold,
                pal.text,
            );

            ui.hits.push(HitRegion {
                rect: minus_r,
                id: HitId::IntervalDelta(-25),
            });
            ui.hits.push(HitRegion {
                rect: plus_r,
                id: HitId::IntervalDelta(25),
            });

            y += 35.0;
            // Preset cadence chips (including 625 ms Minecraft sword sweep & 2 s hold-wait cycle)
            let presets = [
                (50u32, "50ms"),
                (625, "625ms"),
                (1000, "1s"),
                (2000, "2s"),
                (5000, "5s"),
            ];
            let pw = (w - 24.0) / 5.0;
            for (i, (ms, lbl)) in presets.iter().enumerate() {
                let r = Rect::new(x + (pw + 6.0) * i as f32, y, pw, 24.0);
                let sel = *interval_ms == *ms;
                c.fill_rounded_rect(r, 7.0, if sel { pal.lit } else { pal.surface });
                c.draw_text_centered(
                    lbl,
                    r,
                    10.5,
                    Weight::SemiBold,
                    if sel { pal.on_lit } else { pal.muted },
                );
                ui.hits.push(HitRegion {
                    rect: r,
                    id: HitId::IntervalPreset(*ms),
                });
            }

            y += 34.0;
            c.draw_text("HOLD DURATION", x, y, 10.0, Weight::SemiBold, pal.faint);
            y += 15.0;

            let h_minus = Rect::new(x, y, 48.0, 30.0);
            let h_plus = Rect::new(x + w - 48.0, y, 48.0, 30.0);
            let h_val = Rect::new(h_minus.right() + 8.0, y, w - 112.0, 30.0);
            draw_small_btn(
                c,
                h_minus,
                "-100",
                ui.hovered == Some(HitId::HoldDelta(-100)),
                pal,
            );
            draw_small_btn(
                c,
                h_plus,
                "+100",
                ui.hovered == Some(HitId::HoldDelta(100)),
                pal,
            );
            c.fill_rounded_rect(h_val, RADIUS_FIELD, pal.bg);
            c.stroke_rounded_rect(h_val, RADIUS_FIELD, 1.0, pal.line_strong);
            c.draw_text_centered(
                &format_duration_ms(*hold_ms),
                h_val,
                13.5,
                Weight::SemiBold,
                pal.text,
            );
            ui.hits.push(HitRegion {
                rect: h_minus,
                id: HitId::HoldDelta(-100),
            });
            ui.hits.push(HitRegion {
                rect: h_plus,
                id: HitId::HoldDelta(100),
            });

            y += 35.0;
            let hold_presets = [
                (25u32, "Tap"),
                (250, "250ms"),
                (500, "500ms"),
                (1000, "1s"),
                (2000, "2s"),
            ];
            for (i, (ms, lbl)) in hold_presets.iter().enumerate() {
                let r = Rect::new(x + (pw + 6.0) * i as f32, y, pw, 24.0);
                let sel = *hold_ms == *ms;
                c.fill_rounded_rect(r, 7.0, if sel { pal.lit } else { pal.surface });
                c.draw_text_centered(
                    lbl,
                    r,
                    10.5,
                    Weight::SemiBold,
                    if sel { pal.on_lit } else { pal.muted },
                );
                ui.hits.push(HitRegion {
                    rect: r,
                    id: HitId::HoldPreset(*ms),
                });
            }

            y += 34.0;
            c.draw_text("HUMANIZE JITTER", x, y, 10.0, Weight::SemiBold, pal.faint);
            y += 15.0;
            let jitters = [(0u32, "Exact"), (15, "±15ms"), (25, "±25ms"), (50, "±50ms")];
            let jw = (w - 18.0) / 4.0;
            for (i, (j, lbl)) in jitters.iter().enumerate() {
                let r = Rect::new(x + (jw + 6.0) * i as f32, y, jw, 24.0);
                let sel = *jitter_ms == *j;
                c.fill_rounded_rect(r, 7.0, if sel { pal.surface_2 } else { pal.surface });
                c.stroke_rounded_rect(r, 7.0, 1.0, if sel { pal.line_strong } else { pal.line });
                c.draw_text_centered(
                    lbl,
                    r,
                    10.5,
                    if sel {
                        Weight::SemiBold
                    } else {
                        Weight::Medium
                    },
                    if sel { pal.text } else { pal.muted },
                );
                ui.hits.push(HitRegion {
                    rect: r,
                    id: HitId::JitterPreset(*j),
                });
            }
        }
        MacroKind::ToggleHold { input } => {
            c.draw_text(
                "INPUT TO HOLD DOWN",
                x,
                y,
                10.0,
                Weight::SemiBold,
                pal.faint,
            );
            y += 18.0;
            let inp_btn = Rect::new(x, y, w, 36.0);
            let cap_inp = matches!(ui.capture, Some((CaptureKind::ActionInput, _)));
            c.fill_rounded_rect(inp_btn, RADIUS_FIELD, pal.surface);
            c.stroke_rounded_rect(
                inp_btn,
                RADIUS_FIELD,
                if cap_inp { 1.5 } else { 1.0 },
                if cap_inp { pal.red } else { pal.line_strong },
            );
            c.draw_text(
                if cap_inp {
                    "Press key or mouse button..."
                } else {
                    input.label()
                },
                inp_btn.x + 12.0,
                inp_btn.y + 10.5,
                13.0,
                Weight::SemiBold,
                if cap_inp { pal.red_text } else { pal.text },
            );
            ui.hits.push(HitRegion {
                rect: inp_btn,
                id: HitId::CaptureActionInput,
            });

            y += 44.0;
            let quick = [
                InputCode::Lmb,
                InputCode::Rmb,
                InputCode::W,
                InputCode::LeftShift,
            ];
            let cw = (w - 18.0) / 4.0;
            for (i, code) in quick.iter().enumerate() {
                let r = Rect::new(x + (cw + 6.0) * i as f32, y, cw, 26.0);
                let sel = *input == *code;
                c.fill_rounded_rect(r, 7.0, if sel { pal.lit } else { pal.surface });
                c.draw_text_centered(
                    code.label(),
                    r,
                    11.0,
                    Weight::SemiBold,
                    if sel { pal.on_lit } else { pal.muted },
                );
                ui.hits.push(HitRegion {
                    rect: r,
                    id: HitId::QuickInput(*code),
                });
            }

            y += 44.0;
            let tip = Rect::new(x, y, w, 68.0);
            c.fill_rounded_rect(tip, RADIUS_FIELD, pal.bg);
            c.stroke_rounded_rect(tip, RADIUS_FIELD, 1.0, pal.line);
            c.draw_text(
                "Safe Sticky Hold",
                tip.x + 12.0,
                tip.y + 12.0,
                12.0,
                Weight::SemiBold,
                pal.text,
            );
            c.draw_text(
                "Holds this input until toggled off, Alt-Tab",
                tip.x + 12.0,
                tip.y + 30.0,
                11.0,
                Weight::Regular,
                pal.muted,
            );
            c.draw_text(
                "Focus Guard pauses it, or Panic Stop (F12).",
                tip.x + 12.0,
                tip.y + 45.0,
                11.0,
                Weight::Regular,
                pal.muted,
            );
        }
        MacroKind::Sequence {
            steps,
            repeat_count,
        } => {
            c.draw_text(
                "SEQUENCE STEPS",
                x,
                y + 3.0,
                10.0,
                Weight::SemiBold,
                pal.faint,
            );

            // Inline Once | Loop segmented toggle
            let loop_box = Rect::new(x + w - 98.0, y - 3.0, 98.0, 22.0);
            c.fill_rounded_rect(loop_box, 7.0, pal.surface);
            c.stroke_rounded_rect(loop_box, 7.0, 1.0, pal.line);
            let is_loop = *repeat_count == 0;
            let once_r = Rect::new(loop_box.x + 2.0, loop_box.y + 2.0, 46.0, 18.0);
            let loop_r = Rect::new(once_r.right() + 2.0, loop_box.y + 2.0, 46.0, 18.0);
            if !is_loop {
                c.fill_rounded_rect(once_r, 5.0, pal.lit);
            } else {
                c.fill_rounded_rect(loop_r, 5.0, pal.lit);
            }
            c.draw_text_centered(
                "Once",
                once_r,
                10.5,
                Weight::SemiBold,
                if !is_loop { pal.on_lit } else { pal.muted },
            );
            c.draw_text_centered(
                "Loop",
                loop_r,
                10.5,
                Weight::SemiBold,
                if is_loop { pal.on_lit } else { pal.muted },
            );
            ui.hits.push(HitRegion {
                rect: once_r,
                id: HitId::SetSeqRepeat(1),
            });
            ui.hits.push(HitRegion {
                rect: loop_r,
                id: HitId::SetSeqRepeat(0),
            });

            y += 24.0;
            let rec_btn = Rect::new(x, y, w, 32.0);
            c.fill_rounded_rect(
                rec_btn,
                RADIUS_FIELD,
                if runtime.recording {
                    pal.red
                } else {
                    pal.surface
                },
            );
            c.stroke_rounded_rect(
                rec_btn,
                RADIUS_FIELD,
                1.0,
                if runtime.recording {
                    pal.red
                } else {
                    pal.line_strong
                },
            );
            c.fill_circle(
                rec_btn.x + 18.0,
                rec_btn.y + rec_btn.h * 0.5,
                4.5,
                if runtime.recording {
                    golem_core::Rgba::rgb(0xFF, 0xFF, 0xFF)
                } else {
                    pal.red
                },
            );
            c.draw_text(
                if runtime.recording {
                    "Stop Recording"
                } else {
                    "Record Live Sequence"
                },
                rec_btn.x + 30.0,
                rec_btn.y + 9.0,
                12.5,
                Weight::SemiBold,
                if runtime.recording {
                    golem_core::Rgba::rgb(0xFF, 0xFF, 0xFF)
                } else {
                    pal.text
                },
            );
            ui.hits.push(HitRegion {
                rect: rec_btn,
                id: HitId::RecordToggle,
            });

            y += 38.0;
            let bw = (w - 12.0) / 3.0;
            let add_tap = Rect::new(x, y, bw, 26.0);
            let add_hold = Rect::new(add_tap.right() + 6.0, y, bw, 26.0);
            let add_wait = Rect::new(add_hold.right() + 6.0, y, bw, 26.0);
            draw_small_btn(
                c,
                add_tap,
                "+ Tap LMB",
                ui.hovered == Some(HitId::AddSeqTap),
                pal,
            );
            draw_small_btn(
                c,
                add_hold,
                "+ Hold LMB",
                ui.hovered == Some(HitId::AddSeqHold),
                pal,
            );
            draw_small_btn(
                c,
                add_wait,
                "+ Wait 1s",
                ui.hovered == Some(HitId::AddSeqWait),
                pal,
            );
            ui.hits.push(HitRegion {
                rect: add_tap,
                id: HitId::AddSeqTap,
            });
            ui.hits.push(HitRegion {
                rect: add_hold,
                id: HitId::AddSeqHold,
            });
            ui.hits.push(HitRegion {
                rect: add_wait,
                id: HitId::AddSeqWait,
            });

            y += 34.0;
            let max_y = area.bottom() - 68.0;
            let mut shown = 0usize;
            for (i, step) in steps.iter().enumerate() {
                if y + 28.0 > max_y {
                    break;
                }
                shown += 1;
                let row = Rect::new(x, y, w, 26.0);
                let capturing_step =
                    matches!(ui.capture, Some((CaptureKind::SeqStepInput(ci), _)) if ci == i);
                let has_duration = matches!(step, Step::Tap { .. } | Step::Wait { .. });
                let has_input = matches!(step, Step::Tap { .. } | Step::Down(_) | Step::Up(_));

                c.fill_rounded_rect(row, 7.0, pal.bg);
                c.stroke_rounded_rect(
                    row,
                    7.0,
                    if capturing_step { 1.4 } else { 1.0 },
                    if capturing_step { pal.red } else { pal.line },
                );

                let right_controls_w = if has_duration { 76.0 } else { 28.0 };
                let label_w = (row.w - right_controls_w - 10.0).max(60.0);
                let label = if capturing_step {
                    format!("{}. Press key or button...", i + 1)
                } else {
                    format!("{}. {}", i + 1, step.summary())
                };
                c.draw_text_clipped(
                    &label,
                    row.x + 8.0,
                    row.y + 6.5,
                    label_w,
                    11.5,
                    Weight::Medium,
                    if capturing_step {
                        pal.red_text
                    } else {
                        pal.text
                    },
                );

                if has_input {
                    ui.hits.push(HitRegion {
                        rect: Rect::new(row.x, row.y, row.w - right_controls_w, row.h),
                        id: HitId::CaptureSeqStepInput(i),
                    });
                }

                if has_duration {
                    let minus = Rect::new(row.right() - 72.0, row.y + 3.0, 20.0, 20.0);
                    let plus = Rect::new(row.right() - 48.0, row.y + 3.0, 20.0, 20.0);
                    let m_hov = ui.hovered == Some(HitId::SeqStepDurationDelta(i, -250));
                    let p_hov = ui.hovered == Some(HitId::SeqStepDurationDelta(i, 250));
                    c.fill_rounded_rect(
                        minus,
                        5.0,
                        if m_hov { pal.surface_2 } else { pal.surface },
                    );
                    c.fill_rounded_rect(plus, 5.0, if p_hov { pal.surface_2 } else { pal.surface });
                    c.draw_text_centered("−", minus, 12.0, Weight::SemiBold, pal.text);
                    c.draw_text_centered("+", plus, 12.0, Weight::SemiBold, pal.text);
                    ui.hits.push(HitRegion {
                        rect: minus,
                        id: HitId::SeqStepDurationDelta(i, -250),
                    });
                    ui.hits.push(HitRegion {
                        rect: plus,
                        id: HitId::SeqStepDurationDelta(i, 250),
                    });
                }

                let del = Rect::new(row.right() - 24.0, row.y + 3.0, 20.0, 20.0);
                let d_hov = ui.hovered == Some(HitId::RemoveSeqStep(i));
                c.draw_text_centered(
                    "×",
                    del,
                    13.0,
                    Weight::SemiBold,
                    if d_hov { pal.red_text } else { pal.muted },
                );
                ui.hits.push(HitRegion {
                    rect: del,
                    id: HitId::RemoveSeqStep(i),
                });
                y += 30.0;
            }
            if steps.len() > shown && y + 14.0 <= area.bottom() - 56.0 {
                c.draw_text(
                    &format!("+ {} more steps", steps.len() - shown),
                    x + 6.0,
                    y,
                    10.5,
                    Weight::Regular,
                    pal.muted,
                );
            }
        }
    }

    // Bottom footer: Primary Run/Stop button + Delete
    let footer_y = area.bottom() - 54.0;
    let running = runtime.active.iter().any(|a| a.macro_id == m.id);
    let run_btn = Rect::new(x, footer_y, w - 76.0, 38.0);
    let del_btn = Rect::new(run_btn.right() + 8.0, footer_y, 68.0, 38.0);

    c.fill_rounded_rect(
        run_btn,
        RADIUS_FIELD,
        if running { pal.surface_2 } else { pal.lit },
    );
    if running {
        c.stroke_rounded_rect(run_btn, RADIUS_FIELD, 1.0, pal.line_strong);
    }
    c.draw_text_centered(
        if running { "Stop Macro" } else { "Start Macro" },
        run_btn,
        13.0,
        Weight::SemiBold,
        if running { pal.red_text } else { pal.on_lit },
    );
    ui.hits.push(HitRegion {
        rect: run_btn,
        id: HitId::RunStopMacro(ui.selected_macro),
    });

    let del_hov = ui.hovered == Some(HitId::DeleteSelectedMacro);
    c.fill_rounded_rect(
        del_btn,
        RADIUS_FIELD,
        if del_hov { pal.red } else { pal.surface },
    );
    c.stroke_rounded_rect(
        del_btn,
        RADIUS_FIELD,
        1.0,
        if del_hov { pal.red } else { pal.line },
    );
    c.draw_text_centered(
        "Delete",
        del_btn,
        12.0,
        Weight::Medium,
        if del_hov {
            golem_core::Rgba::rgb(0xFF, 0xFF, 0xFF)
        } else {
            pal.muted
        },
    );
    ui.hits.push(HitRegion {
        rect: del_btn,
        id: HitId::DeleteSelectedMacro,
    });
}

fn draw_small_btn(c: &mut Canvas<'_>, r: Rect, label: &str, hovered: bool, pal: Palette) {
    c.fill_rounded_rect(r, 8.0, if hovered { pal.surface_2 } else { pal.surface });
    c.stroke_rounded_rect(
        r,
        8.0,
        1.0,
        if hovered { pal.line_strong } else { pal.line },
    );
    c.draw_text_centered(label, r, 11.5, Weight::SemiBold, pal.text);
}

fn draw_shortcuts_modal(c: &mut Canvas<'_>, w: f32, h: f32, pal: Palette, ui: &mut UiState) {
    c.fill_rect(Rect::new(0.0, 0.0, w, h), pal.scrim);
    ui.hits.push(HitRegion {
        rect: Rect::new(0.0, 0.0, w, h),
        id: HitId::CloseModal,
    });

    let mw = 480.0f32.min(w - 40.0);
    let mh = 350.0f32.min(h - 40.0);
    let modal = Rect::new((w - mw) * 0.5, (h - mh) * 0.5, mw, mh);

    c.draw_soft_shadow(modal, RADIUS_PANEL, pal.shadow);
    c.fill_rounded_rect(modal, RADIUS_PANEL, pal.panel);
    c.stroke_rounded_rect(modal, RADIUS_PANEL, 1.0, pal.line_strong);

    // Signature K·A·R·E·L·I red left heading accent bar
    c.fill_rounded_rect(
        Rect::new(modal.x + 22.0, modal.y + 22.0, 4.0, 22.0),
        2.0,
        pal.red,
    );
    c.draw_text(
        "Shortcuts & CLI Control",
        modal.x + 36.0,
        modal.y + 23.0,
        16.5,
        Weight::SemiBold,
        pal.text,
    );

    let close_btn = Rect::new(modal.right() - 44.0, modal.y + 18.0, 28.0, 28.0);
    draw_small_btn(c, close_btn, "×", false, pal);
    ui.hits.push(HitRegion {
        rect: close_btn,
        id: HitId::CloseModal,
    });

    let rows = [
        ("F6 – F10", "Trigger bound macros (Toggle / Hold / Once)"),
        ("F12", "Universal Panic Stop — halts all & releases keys"),
        ("Space", "Start / stop selected macro"),
        ("Up / Down", "Navigate macro list"),
        ("?", "Toggle this shortcuts overlay"),
        ("Esc", "Close overlay or cancel capture"),
    ];

    let mut y = modal.y + 68.0;
    for (k, desc) in rows {
        let cap = Rect::new(modal.x + 24.0, y, 86.0, 24.0);
        c.fill_rounded_rect(cap, 6.0, pal.surface);
        c.stroke_rounded_rect(cap, 6.0, 1.0, pal.line_strong);
        c.draw_text_centered(k, cap, 11.0, Weight::SemiBold, pal.text);
        c.draw_text(
            desc,
            cap.right() + 14.0,
            y + 5.0,
            12.5,
            Weight::Regular,
            pal.muted,
        );
        y += 34.0;
    }

    let cli_box = Rect::new(modal.x + 24.0, modal.bottom() - 62.0, modal.w - 48.0, 42.0);
    c.fill_rounded_rect(cli_box, RADIUS_FIELD, pal.bg);
    c.stroke_rounded_rect(cli_box, RADIUS_FIELD, 1.0, pal.line);
    c.draw_text(
        "Niri / CLI IPC:  golem toggle mc-xp-farm  ·  golem stop",
        cli_box.x + 12.0,
        cli_box.y + 14.0,
        11.5,
        Weight::Medium,
        pal.text,
    );
}

/// Deterministic offscreen PNG renderer (`golem --screenshot`).
pub fn render_to_png(
    out_path: &Path,
    width: u32,
    height: u32,
    scale: f32,
    ui: &mut UiState,
    runtime: &RuntimeSnapshot,
) -> Result<(), String> {
    let px_w = ((width as f32) * scale).round() as u32;
    let px_h = ((height as f32) * scale).round() as u32;
    let mut pixmap = Pixmap::new(px_w, px_h).ok_or_else(|| "invalid pixmap size".to_string())?;
    let fonts = Fonts::load();
    render_ui(&mut pixmap, &fonts, scale, ui, runtime);

    // Un-premultiply RGBA for standard PNG output.
    let mut rgba = pixmap.data().to_vec();
    for px in rgba.as_chunks_mut::<4>().0 {
        let a = px[3];
        if a > 0 && a < 255 {
            let af = f32::from(a) / 255.0;
            px[0] = (f32::from(px[0]) / af).round().min(255.0) as u8;
            px[1] = (f32::from(px[1]) / af).round().min(255.0) as u8;
            px[2] = (f32::from(px[2]) / af).round().min(255.0) as u8;
        }
    }

    if let Some(parent) = out_path.parent()
        && !parent.as_os_str().is_empty()
    {
        std::fs::create_dir_all(parent).map_err(|e| format!("create dir failed: {e}"))?;
    }
    let file = File::create(out_path).map_err(|e| format!("create png failed: {e}"))?;
    let w = BufWriter::new(file);
    let mut encoder = png::Encoder::new(w, px_w, px_h);
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_depth(png::BitDepth::Eight);
    let mut writer = encoder
        .write_header()
        .map_err(|e| format!("png header failed: {e}"))?;
    writer
        .write_image_data(&rgba)
        .map_err(|e| format!("png write failed: {e}"))?;
    Ok(())
}

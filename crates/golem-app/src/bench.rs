//! Deterministic startup + first-frame + private RAM benchmark (`golem --bench-startup`).

use std::time::Instant;

use golem_core::{AppConfig, ThemeMode};
use golem_engine::{BackendDiagnostics, RuntimeSnapshot};
use golem_ui::{DEFAULT_HEIGHT, DEFAULT_WIDTH, Fonts, UiState, render_ui};
use tiny_skia::Pixmap;

pub fn run_bench_startup() {
    let t0 = Instant::now();
    let cfg = AppConfig::starter();
    let fonts = Fonts::load();
    let t_fonts = t0.elapsed();

    let mut ui = UiState::new(cfg, ThemeMode::Dark);
    let runtime = RuntimeSnapshot {
        active: Vec::new(),
        recording: false,
        recorded_step_count: 0,
        last_focused_window: None,
        focus_guard_available: true,
        diagnostics: BackendDiagnostics {
            injector_name: "Bench".into(),
            injector_ready: true,
            hotkey_listener_ready: true,
            hint: None,
        },
    };

    let mut pixmap = Pixmap::new(DEFAULT_WIDTH, DEFAULT_HEIGHT).expect("bench pixmap");
    render_ui(&mut pixmap, &fonts, 1.0, &mut ui, &runtime);
    let t_first_frame = t0.elapsed();

    let rss_kb = current_rss_kb().unwrap_or(0);
    println!(
        "{{\"fonts_ms\":{:.2},\"first_frame_ms\":{:.2},\"rss_kb\":{},\"rss_mb\":{:.2}}}",
        t_fonts.as_secs_f64() * 1000.0,
        t_first_frame.as_secs_f64() * 1000.0,
        rss_kb,
        rss_kb as f64 / 1024.0
    );
}

#[cfg(target_os = "linux")]
fn current_rss_kb() -> Option<u64> {
    let status = std::fs::read_to_string("/proc/self/status").ok()?;
    for line in status.lines() {
        if let Some(rest) = line.strip_prefix("VmRSS:") {
            return rest.split_whitespace().next()?.parse().ok();
        }
    }
    None
}

#[cfg(target_os = "windows")]
fn current_rss_kb() -> Option<u64> {
    use windows::Win32::System::ProcessStatus::{GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS};
    use windows::Win32::System::Threading::GetCurrentProcess;

    let mut pmc = PROCESS_MEMORY_COUNTERS::default();
    // SAFETY: `GetProcessMemoryInfo` writes into `pmc` sized to `size_of::<PROCESS_MEMORY_COUNTERS>()`.
    let ok = unsafe {
        GetProcessMemoryInfo(
            GetCurrentProcess(),
            &mut pmc,
            std::mem::size_of::<PROCESS_MEMORY_COUNTERS>() as u32,
        )
    };
    if ok.is_ok() {
        Some((pmc.WorkingSetSize / 1024) as u64)
    } else {
        None
    }
}

#[cfg(not(any(target_os = "linux", target_os = "windows")))]
fn current_rss_kb() -> Option<u64> {
    None
}

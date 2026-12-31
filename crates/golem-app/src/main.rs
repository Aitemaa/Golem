#![cfg_attr(windows, windows_subsystem = "windows")]

mod bench;
#[cfg(target_os = "linux")]
mod linux_shm;
#[cfg(target_os = "linux")]
mod linux_win;
mod theme_os;
#[cfg(target_os = "windows")]
mod win32_win;

use std::path::PathBuf;
use std::process::ExitCode;

use golem_core::{AppConfig, ThemeMode};
use golem_engine::{ActiveMacroSnapshot, BackendDiagnostics, RuntimeSnapshot};
use golem_ui::{DEFAULT_HEIGHT, DEFAULT_WIDTH, UiState, render_to_png};

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if let Some(first) = args.first().map(String::as_str) {
        match first {
            "--version" | "-V" => {
                println!("golem {} (Golem Macro)", env!("CARGO_PKG_VERSION"));
                return ExitCode::SUCCESS;
            }
            "--help" | "-h" => {
                print_help();
                return ExitCode::SUCCESS;
            }
            "--bench-startup" => {
                bench::run_bench_startup();
                return ExitCode::SUCCESS;
            }
            "--screenshot" => {
                return handle_screenshot(&args[1..]);
            }
            "toggle" | "start" | "stop" | "panic" | "list" | "quit" => {
                return handle_ipc_cli(&args);
            }
            _ => {
                eprintln!("golem: unknown argument `{first}` (try `golem --help`)");
                return ExitCode::FAILURE;
            }
        }
    }

    let theme = theme_os::detect_system_theme();

    #[cfg(target_os = "linux")]
    let res = linux_win::run(theme);
    #[cfg(target_os = "windows")]
    let res = win32_win::run(theme);
    #[cfg(not(any(target_os = "linux", target_os = "windows")))]
    let res: Result<(), String> = Err("unsupported platform".into());

    match res {
        Ok(()) => ExitCode::SUCCESS,
        Err(err) => {
            eprintln!("golem: {err}");
            ExitCode::FAILURE
        }
    }
}

fn handle_screenshot(args: &[String]) -> ExitCode {
    let mut out_path: Option<PathBuf> = None;
    let mut theme = ThemeMode::Dark;
    let mut view = "main";
    let mut scale = 2.0f32;

    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--light" => theme = ThemeMode::Light,
            "--dark" => theme = ThemeMode::Dark,
            "--view" => {
                if let Some(v) = args.get(i + 1) {
                    view = v.as_str();
                    i += 1;
                }
            }
            "--scale" => {
                if let Some(v) = args.get(i + 1)
                    && let Ok(parsed) = v.parse::<f32>()
                {
                    scale = parsed.clamp(1.0, 3.0);
                    i += 1;
                }
            }
            other if !other.starts_with('-') => {
                out_path = Some(PathBuf::from(other));
            }
            _ => {}
        }
        i += 1;
    }

    let Some(path) = out_path else {
        eprintln!(
            "Usage: golem --screenshot <out.png> [--light|--dark] [--view main|running|shortcuts|sequence]"
        );
        return ExitCode::FAILURE;
    };

    let cfg = AppConfig::starter();
    let mut ui = UiState::new(cfg, theme);
    let mut active = Vec::new();

    match view {
        "running" | "main" => {
            ui.selected_macro = 0; // XP Farm Clicker (LMB every 625 ms)
            ui.test_pad.hits = 412;
            ui.test_pad.last_label = "LMB".into();
            ui.test_pad.last_interval_ms = Some(625);
            active.push(ActiveMacroSnapshot {
                macro_id: "mc-xp-farm".into(),
                macro_name: "XP Farm Clicker".into(),
                hits: 412,
                paused_by_focus: false,
                elapsed_secs: 257,
            });
        }
        "sequence" => {
            ui.selected_macro = 3; // Hotbar Eat Cycle sequence
        }
        "shortcuts" => {
            ui.selected_macro = 0;
            ui.show_shortcuts = true;
        }
        _ => {}
    }

    let runtime = RuntimeSnapshot {
        active,
        recording: false,
        recorded_step_count: 0,
        last_focused_window: Some("Minecraft* 1.21.4".into()),
        focus_guard_available: true,
        diagnostics: BackendDiagnostics {
            injector_name: "Linux /dev/uinput".into(),
            injector_ready: true,
            hotkey_listener_ready: true,
            hint: None,
        },
    };

    match render_to_png(
        &path,
        DEFAULT_WIDTH,
        DEFAULT_HEIGHT,
        scale,
        &mut ui,
        &runtime,
    ) {
        Ok(()) => {
            println!("rendered {}", path.display());
            ExitCode::SUCCESS
        }
        Err(err) => {
            eprintln!("golem --screenshot failed: {err}");
            ExitCode::FAILURE
        }
    }
}

fn handle_ipc_cli(args: &[String]) -> ExitCode {
    #[cfg(target_os = "linux")]
    {
        let cmd = args.join(" ");
        match golem_engine::linux::send_ipc_command(&cmd) {
            Ok(resp) => {
                let t = resp.trim();
                if !t.is_empty() {
                    println!("{t}");
                }
                if t.starts_with("err:") {
                    ExitCode::FAILURE
                } else {
                    ExitCode::SUCCESS
                }
            }
            Err(err) => {
                eprintln!("golem: could not reach running instance ({err})");
                ExitCode::FAILURE
            }
        }
    }
    #[cfg(not(target_os = "linux"))]
    {
        #[cfg(target_os = "windows")]
        if args.first().is_some_and(|cmd| cmd == "quit") {
            return match win32_win::quit_running_instance() {
                Ok(()) => ExitCode::SUCCESS,
                Err(err) => {
                    eprintln!("golem: {err}");
                    ExitCode::FAILURE
                }
            };
        }
        let _ = args;
        eprintln!(
            "golem: only `golem quit` works on Windows; the other commands need Linux (use global hotkeys on Windows)"
        );
        ExitCode::FAILURE
    }
}

fn print_help() {
    println!(
        "Golem Macro {} — Instant native keyboard & mouse macro runner\n\
         \n\
         USAGE:\n\
         \tgolem                                         Launch GUI\n\
         \tgolem toggle <id-or-name>                     Toggle macro in running instance (Linux IPC)\n\
         \tgolem start <id-or-name>                      Start macro in running instance\n\
         \tgolem stop [id-or-name]                       Stop one macro or Panic Stop all\n\
         \tgolem list                                    List profiles & macros\n\
         \tgolem quit                                    Stop all macros & quit running instance\n\
         \tgolem --bench-startup                         Measure startup & RSS (JSON)\n\
         \tgolem --screenshot <out.png> [--light] [--view main|sequence|shortcuts]\n\
         \tgolem --version                               Print version",
        env!("CARGO_PKG_VERSION")
    );
}

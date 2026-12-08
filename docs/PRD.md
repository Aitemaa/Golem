# Golem Macro: Product Requirements Document

| | |
|---|---|
| **Product** | Golem Macro (`golem`), instant native keyboard & mouse macro runner |
| **Family** | **K · A · R · E · L · I** suite: **K**lio Pad (notes), **A**rgus Snap (screenshot & OCR), **R**hea Reel (replay & clip recorder), **E**nki Darkroom (photo editor), **L**yra Audio (soundboard & voice), **I**ris Loupe (image viewer), **G**olem Macro (keyboard & mouse macros) |
| **Owner** | Ignatius Karel |
| **Status** | Draft v0.1 |
| **Date** | 2026-12-08 |
| **Language** | 100% Rust |

---

## 1. Summary

**Golem Macro** (`golem`) is an instant native keyboard and mouse macro runner for **Windows 10/11** and **Linux (Wayland / Niri)** written in 100% pure Rust. It replaces bloated peripheral vendor suites (Logitech G HUB, Razer Synapse, Corsair iCUE), unintuitive scripting tools (AutoHotkey for simple tasks), and sketchy single-purpose Windows autoclickers with one lightweight, zero-bloat binary that makes everyday game and desktop automation effortless.

Named after the **Golem** (mythological animated automaton built to faithfully repeat tireless work on command), paired with *Macro* — the **G** in the **K · A · R · E · L · I** pure-Rust desktop suite by Ignatius Karel.

## 2. Problem & Competitive Baseline

Gamers and power users routinely need simple, reliable input automation — such as clicking every 625 ms for a Minecraft sword-sweep XP farm, holding `W` to auto-run across an open world, holding `LMB` for AFK mining, or running a short multi-key crafting sequence — without fighting a scripting language or installing 500 MB of vendor bloatware:

- **Logitech G HUB / Razer Synapse / Corsair iCUE** *(community estimates)*: 300–800 MB disk footprint, 250–500 MB RAM, 2–6 s startup, mandatory background services, vendor hardware lock-in, and cloud accounts.
- **AutoHotkey v2**: fast and powerful, but Windows-only and requires writing scripts even for a basic timed clicker.
- **OP Auto Clicker / TinyTask**: Windows-only, dated UI, no profiles, no focus guard, no sequences or Linux Wayland support.

> Competitive numbers above are community-reported estimates. Local Golem Macro measurements on Windows CI (`windows-latest`) and live **CachyOS + Niri** are recorded in M0/M4 and published in `README.md`.

## 3. Goals and Non-Goals

### Goals
1. **3-second UX for common macros:** Zero scripting required. Three intuitive archetypes (**Repeat**, **Toggle-Hold**, **Sequence**) plus built-in starter templates (including *Minecraft XP Farm — LMB every 625 ms*) and an interactive **Test Pad**.
2. **General for any game or desktop task:** Supports any keyboard key, mouse button (`LMB`, `RMB`, `MMB`, `Mouse4`, `Mouse5`), relative mouse moves, scroll wheel, fixed or humanized (`± ms`) intervals, and multi-step recorded or hand-edited sequences.
3. **Safety first:** Universal **Panic Stop** hotkey (`F12`, configurable) that halts all macros and guarantees release of every virtually held key/button, plus opt-in **Window Focus Guard** so macros automatically pause when alt-tabbing out of a game.
4. **Native Windows + Linux Wayland/Niri parity:** Pure-Rust Win32 (`SendInput` + `WH_KEYBOARD_LL`/`WH_MOUSE_LL`) on Windows; pure-Rust `wayrs-client` + `/dev/uinput` + `/dev/input/event*` + Niri IPC (`$NIRI_SOCKET`) + Unix socket CLI IPC on Linux.
5. **Tiny footprint & zero residue:** Single portable binary, 0% idle CPU, zero lingering background processes after close, no telemetry, no accounts.

### Non-Goals (v1)
- No cloud sync, accounts, telemetry, or online macro store.
- No pixel/OCR screen reading, game memory reading, or anti-cheat bypasses (intended for single-player, PvE, accessibility, and desktop productivity).
- No embedded scripting engine (Lua/Python) in v1 — profiles are stored as clean, human-readable TOML files.

## 4. Performance & Footprint Budgets

| Metric | Vendor suites (est.) | Target (bare-metal) | CI Hard Cap |
| :--- | :--- | :--- | :--- |
| **Release binary** | 300–800 MB | ≤ 2.5 MiB | ≤ 6.0 MiB |
| **Private RAM (typical workload)** | 250–500 MB | ≤ 12 MB | — |
| **Cold start → first usable frame** | 2,000–6,000 ms | ≤ 40 ms | — |
| **UI interaction latency** | 30–100 ms | ≤ 16 ms (1 frame) | — |
| **Macro cadence accuracy (jitter = 0)** | ±5–15 ms | ≤ ±1.5 ms p99 | — |
| **Idle CPU / after close** | 1–3% / background daemons | 0.0% / 0 processes | 0% |

## 5. Functional Requirements

### Core Workflows (v0.1 MVP)
- **Macro Archetypes:**
  - `Repeat`: emits a key or mouse click every `interval_ms` (selectable in `ms` or `s`, quick presets `50ms`, `100ms`, `625ms`, `1s`, `5s`), optional `hold_ms`, optional `jitter_ms`, and optional finite `repeat_count`.
  - `ToggleHold`: holds a key or mouse button down until toggled off or Panic Stop is triggered.
  - `Sequence`: ordered list of steps (`KeyTap`, `KeyDown`, `KeyUp`, `MouseClick`, `MouseDown`, `MouseUp`, `MouseMove`, `Scroll`, `Wait`), editable inline or captured via live **Record** mode, repeatable once / N times / infinitely.
- **Trigger Modes:** `Toggle`, `Hold`, `Once` — bound to any keyboard key or mouse button.
- **Profiles & Templates:** Multiple named profiles (`Global`, `Minecraft`, custom) with optional **Window Focus Guard** substring match (`window_filter`, e.g., `Minecraft`). One-click starter templates gallery.
- **Safety Ledger:** Engine tracks every currently pressed virtual key/button and guarantees symmetric release on stop, pause, focus loss, Panic Stop, or process exit.
- **Built-in Test Pad:** Interactive area inside the window that counts incoming clicks/keys and displays live cadence (`ms` / `hits/s`) so users can verify macros before switching to their game.

### Keyboard Shortcuts & CLI / IPC
- `Ctrl+N`: New macro (defaults to Repeat)
- `Space` / Click Play: Start/stop selected macro (in-app)
- `F6`..`F11`: User-assignable macro hotkeys (default *Minecraft XP Farm* on `F6`)
- `F12`: Universal **Panic Stop** (stops all macros & releases all held keys)
- `?`: Keyboard shortcuts overlay
- `Esc` / `Ctrl+W`: Close overlays or quit window
- CLI:
  - `golem` — launch GUI (starts IPC listener on Linux/Windows)
  - `golem toggle <name>` / `golem start <name>` / `golem stop [name]` / `golem list` — control running instance over IPC (ideal for Niri keybinds)
  - `golem --version` — print version
  - `golem --bench-startup` — print JSON startup + memory timings
  - `golem --screenshot <out.png> [--light] [--view main|editor|shortcuts]` — deterministic offscreen PNG render

### Deferred to v0.2+
- System tray minimize-to-tray mode & minimal always-on-top HUD pill.
- Profile import/export archive bundles and per-step random mouse micro-drift.

## 6. Architecture (100% Pure Rust)

- **Toolchain:** Rust Edition `2024`, `rust-version = "1.88"`, `resolver = "3"`.
- **Workspace layout:**
  - `crates/golem-core` — **zero external dependencies**. Profiles, macros, steps, canonical `InputCode` key/mouse tables, deterministic schedule planner & held-input safety ledger, human-readable config parser/serializer, starter templates, `Palette::DARK` / `Palette::LIGHT` tokens.
  - `crates/golem-engine` — pure-Rust runtime scheduler, deterministic xorshift64 jitter, OS input/hotkey/focus backends (`windows` crate on Windows; `rustix` `/dev/uinput`, `/dev/input/event*`, `$NIRI_SOCKET`, and `$XDG_RUNTIME_DIR/golem.sock` on Linux).
  - `crates/golem-ui` — pure-Rust `tiny-skia` + `ab_glyph` (embedded Archivo) canvas UI renderer & interaction hit-tester shared by Win32, Wayland, and `--screenshot`.
  - `crates/golem-app` — thin binary entrypoint, CLI parser, native Win32 and `wayrs-client` Wayland window hosts.
- **Pure-Rust dependency policy:** Strictly forbids `cc`, `cmake`, `pkg-config`, `wayland-sys`, `webview2`, `wry`, `tauri`, `winit`, and `wgpu` (enforced in CI).

## 7. Design & UX Specification

- Uses K·A·R·E·L·I suite `Palette::DARK` / `Palette::LIGHT` tokens verbatim (`#141414` bg / `#1B1B1B` panel / `#222222` surface / `#2B2B2B` line / `#F2F1EE` text / `#E8262D` brand red in dark; `#EFEEE9` bg / `#F8F7F4` panel / `#E4E3DE` surface / `#191919` text / `#E8262D` brand red in light).
- Follows OS theme automatically (Windows `AppsUseLightTheme` + `WM_SETTINGCHANGE`; Linux `GOLEM_THEME` → GTK `settings.ini` → `GTK_THEME` → dark default).
- Embedded Latin-subset **Archivo** UI typography (`assets/fonts/Archivo-*.ttf`, SIL OFL 1.1) + Lucide-style 24-grid stroked icons.
- Brand assets: `assets/icon.svg` (1024×1024 `#222222` tile, `#4A4A4A` keycap frame motif, geometric split white `G`, `#E8262D` play/trigger chevron), `assets/icon.ico`, `assets/banner.svg` (`1280×320` two-tier `GOLEM` / `MACRO` lockup).

## 8. Packaging, Installers & Distribution

- **Windows:** Inno Setup 6 per-user installer (`golem-<ver>-windows-x64-setup.exe`, no UAC prompt, installs to `%LOCALAPPDATA%\Programs\Golem Macro`), portable `.exe`, `.zip`, `SHA256SUMS-windows.txt`.
- **Linux (CachyOS / Arch / Niri):** `packaging/linux/install.sh`, `packaging/linux/golem.desktop`, `packaging/linux/99-golem-uinput.rules`, `packaging/niri/golem.kdl`, `packaging/arch/PKGBUILD`.
- **Storage paths:** `%APPDATA%\golem\profiles.toml` on Windows; `$XDG_CONFIG_HOME/golem/profiles.toml` (fallback `~/.config/golem/profiles.toml`) on Linux.

## 9. Phased Milestones & Verification Plan

- **M0:** Repo scaffold, `docs/PRD.md`, brand assets (`icon.svg`, `icon.ico`, `banner.svg`), CI with pure-Rust + `ldd` + size gates.
- **M1:** `golem-core` domain model, held-input safety ledger, scheduler, config codec, starter templates, unit tests.
- **M2:** `golem-engine` Windows (`SendInput` + LL hooks + foreground window) and Linux (`/dev/uinput` + `/dev/input/event*` + Niri IPC + Unix control socket).
- **M3:** `golem-ui` + `golem-app` native Win32 & Wayland windows, Quick Editor, Live Recorder, Test Pad, `--screenshot`, `--bench-startup`.
- **M4:** Rendered screenshots, live benchmarks, `README.md`, Windows/Linux installers & `release.yml`, full CI green + local fast-forward.

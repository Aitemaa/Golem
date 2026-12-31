<p align="center">
  <img src="assets/banner.svg" alt="Golem Macro: Instant native keyboard & mouse macro runner" width="100%">
</p>

<p align="center">
  <img src="https://img.shields.io/badge/platform-Windows%2010%2F11%20%7C%20Linux%20Wayland-262626?style=flat-square&labelColor=0a0a0a" alt="Platform: Windows 10/11 | Linux Wayland">
  <img src="https://img.shields.io/badge/built%20with-Rust%20%C2%B7%20Win32%20%C2%B7%20Wayland-262626?style=flat-square&labelColor=0a0a0a" alt="Built with Rust · Win32 · Wayland">
  <img src="https://img.shields.io/badge/status-v0.3.1-e8262d?style=flat-square&labelColor=0a0a0a" alt="Status: v0.3.1">
  <img src="https://img.shields.io/badge/size-1.3%20MiB%20Win%20%C2%B7%201.2%20MiB%20Linux-262626?style=flat-square&labelColor=0a0a0a" alt="Binary size">
  <a href="LICENSE"><img src="https://img.shields.io/badge/license-MIT-262626?style=flat-square&labelColor=0a0a0a" alt="License: MIT"></a>
</p>

<p align="center">
  <a href="#screenshots">Screenshots</a> ·
  <a href="#footprint">Footprint</a> ·
  <a href="#shortcuts">Shortcuts</a> ·
  <a href="#cli">CLI</a> ·
  <a href="#installing--building">Installing &amp; Building</a> ·
  <a href="docs/PRD.md">PRD</a> ·
  <a href="#license">License</a>
</p>

---

**Golem Macro** (`golem`) is an instant native keyboard & mouse macro runner for **Windows 10/11** and **Linux (Wayland)** — 100% pure Rust, one portable binary, zero bloat.

Named after the **Golem** (the tireless clay automaton animated to repeat work without fatigue) — the **G** in the **K · A · R · E · L · I** pure-Rust desktop suite by Ignatius Karel alongside [Klio Pad](https://github.com/Aitemaa/Klio) (`klio`, notepad), [Argus Snap](https://github.com/Aitemaa/Argus) (`argus`, screenshot &amp; OCR), [Rhea Reel](https://github.com/Aitemaa/Rhea) (`rhea`, replay &amp; clip recorder), [Enki Darkroom](https://github.com/Aitemaa/Enki) (`enki`, non-destructive photo editor), [Lyra Audio](https://github.com/Aitemaa/Lyra) (`lyra`, soundboard &amp; voice changer), and [Iris Loupe](https://github.com/Aitemaa/Iris) (`iris`, image viewer): sharing the same warm neutral tokens, hairline chrome, and single `#E8262D` accent, with light/dark following your OS theme.

- **3-second setup for games & desktop:** ships with starter profiles (`Minecraft`, `Universal`) including `XP Farm Clicker` (`LMB` every `625 ms` ± `25 ms` on `F6` Toggle), plus three clean archetypes (**Repeat**, **Hold**, **Sequence**), a live **Record** capture mode, per-profile **Window Focus Guard**, universal **Panic Stop** (`F12`), and a built-in **Live Test Pad**.
- **Native Windows stack:** pure-Rust Win32 `SendInput` (hardware scancodes), `WH_KEYBOARD_LL` / `WH_MOUSE_LL` global hotkeys, `GetForegroundWindow` focus guard, dynamic `timeBeginPeriod(1)` only while active, and `DwmSetWindowAttribute` dark/light titlebar.
- **Native Linux Wayland stack (tested on CachyOS + Niri):** pure-Rust `wayrs-client` over `$WAYLAND_DISPLAY`, `xdg-decoration` server-side mode (`prefer-no-csd`), fractional scaling, `poll(2)` 0% idle loop, virtual kernel injection via `/dev/uinput`, Niri `$NIRI_SOCKET` focus guard, and `$XDG_RUNTIME_DIR/golem.sock` CLI IPC with zero GUI shared library dependencies.
- **Single portable binary:** no Electron, no WebView2, no .NET, zero background processes after close, no telemetry.

Full requirements: [docs/PRD.md](docs/PRD.md).

## Screenshots

<p align="center">
  <img src="docs/screenshots/main-dark.png" alt="Golem Macro main window in dark mode with XP Farm Clicker active, Quick Editor, and Live Test Pad" width="100%">
</p>

<p align="center">
  <img src="docs/screenshots/shortcuts-light.png" alt="Golem Macro in light mode with the Shortcuts and CLI Control overlay open" width="100%">
</p>

<sub>Rendered offscreen by Golem Macro's own renderer (<code>golem --screenshot docs/screenshots/main-dark.png --view main</code> and <code>golem --screenshot docs/screenshots/shortcuts-light.png --light --view shortcuts</code>).</sub>

## Footprint

Measured on GitHub Actions (`windows-latest`) and live on **CachyOS + Niri** (`WAYLAND_DISPLAY=wayland-1`):

| Metric | Peripheral suite (est.) | **Golem Macro Win** | **Golem Macro Linux (Niri)** | PRD target |
| :--- | :--- | :--- | :--- | :--- |
| **Release binary** | 300–600 MB install | **1.29 MiB** | **1.21 MiB** | ≤ 2.5 MiB |
| **Private RAM** | 180–350 MB | **8.82 MB** | **5.93 MB** | ≤ 12 MB |
| **Cold start → ready** | 1,500–4,000 ms | **5.5 ms** | **8.6 ms** | ≤ 40 ms |
| **Idle CPU / after close** | 1–3% / background daemons | **0% / 0 processes** | **0% / 0 processes** | 0% / 0 |

## Privacy

- Golem watches keyboard and mouse input for your hotkeys while it is open. It has no network code and keeps nothing except your macros.
- **Record** saves every key you press as plain text in `profiles.toml`. Don't type passwords while recording.

## Shortcuts

| Key | Action |
| :--- | :--- |
| `F6` – `F10` | Trigger bound macros (`Toggle` / `Hold` / `Once`) |
| `F12` | Universal **Panic Stop** — halts all macros & releases every held key/button |
| `Space` | Start / stop selected macro |
| `Up` / `Down` | Navigate macro list |
| `?` | Keyboard shortcuts & CLI overlay |
| `Esc` | Close overlay or cancel key capture |

## CLI

```bash
golem                                          # launch GUI
golem --version                                # print version
golem --bench-startup                          # JSON startup + RSS timings
golem --screenshot out.png [--light] [--view main|sequence|shortcuts]

# Linux IPC (control a running Golem Macro window from Niri binds or scripts):
golem toggle mc-xp-farm                        # toggle macro by id or name
golem start mc-xp-farm                         # start macro
golem stop [id-or-name]                        # stop one macro, or Panic Stop all
golem list                                     # list profiles & macros
golem quit                                     # release all keys & exit (also works on Windows)
```

On Linux, override auto-detected GTK theme with `GOLEM_THEME=dark` or `GOLEM_THEME=light`.

## Installing & Building

Requires Rust 1.88+ (edition 2024).

### Windows

Download `golem-0.3.1-windows-x64-setup.exe` from Releases (per-user install into `%LOCALAPPDATA%\Programs\Golem Macro` with no admin prompt, Start menu entry, clean uninstaller that preserves `%APPDATA%\golem`), or grab the standalone portable `golem.exe`.

To build from source:

```powershell
cargo build --release -p golem-app   # → target\release\golem.exe
cargo test --workspace
```

### Linux (Wayland / CachyOS + Niri)

Download `golem-0.3.1-linux-x64.tar.gz` from Releases (needs glibc 2.36 or newer, such as Debian 12 or Ubuntu 24.04), unpack it, and run:

```bash
./packaging/linux/install.sh            # ~/.local/bin/golem, menu entry, icon
./packaging/linux/install.sh --uinput   # once, so Golem can send keys and read hotkeys
```

> **Before using `--uinput`:** it adds you to the `input` group. Every app you run, not only Golem, can then read all keyboard and mouse input, including passwords. To undo it, run `sudo gpasswd -d $USER input` and `sudo rm /etc/udev/rules.d/99-golem-uinput.rules`, then log out.

The Window Focus Guard needs Niri. On other desktops, macros run no matter which window is focused, and the Focus Guard card says so.

To build from source:

```bash
cargo build --release -p golem-app   # → target/release/golem
cargo test --workspace

# Install ~/.local/bin/golem, desktop entry, and icon:
./packaging/linux/install.sh

# Optional one-time /dev/uinput udev rule + input group for direct key/mouse injection:
./packaging/linux/install.sh --uinput
```

Or build an Arch / CachyOS package via `cd packaging/arch && makepkg -si`.

Optional Niri snippet (see [`packaging/niri/golem.kdl`](packaging/niri/golem.kdl)):

```kdl
window-rule {
    match app-id=r#"^golem$"#
    open-floating true
    default-column-width { fixed 960; }
    default-window-height { fixed 620; }
}

// Optional compositor-native binds (zero evdev permissions needed):
// binds {
//     F6  { spawn "golem" "toggle" "mc-xp-farm"; }
//     F7  { spawn "golem" "toggle" "afk-mine"; }
//     F8  { spawn "golem" "toggle" "auto-run"; }
//     F12 { spawn "golem" "stop"; }
// }
```

## License

MIT — Ignatius Karel. See [LICENSE](LICENSE).
The bundled **Archivo** UI typeface is licensed under the [SIL Open Font License 1.1](assets/fonts/OFL.txt).
For all bundled software, see [THIRD-PARTY-LICENSES.txt](THIRD-PARTY-LICENSES.txt). After changing dependencies, run `packaging/licenses/generate.sh` (needs [cargo-about](https://github.com/EmbarkStudios/cargo-about)).

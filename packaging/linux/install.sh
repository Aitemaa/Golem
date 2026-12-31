#!/usr/bin/env bash
set -euo pipefail

ROOT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"
BIN_SRC="$ROOT_DIR/target/release/golem"
if [ -x "$ROOT_DIR/golem" ]; then
    BIN_SRC="$ROOT_DIR/golem"
fi
BIN_DIR="${XDG_BIN_HOME:-$HOME/.local/bin}"
DATA_DIR="${XDG_DATA_HOME:-$HOME/.local/share}"
APP_DIR="$DATA_DIR/applications"
ICON_DIR="$DATA_DIR/icons/hicolor/scalable/apps"

REBUILD=0
SETUP_UINPUT=0
for arg in "$@"; do
    case "$arg" in
        --rebuild) REBUILD=1 ;;
        --uinput)  SETUP_UINPUT=1 ;;
        -h|--help)
            echo "Usage: $0 [--rebuild] [--uinput]"
            echo "  --rebuild  Force cargo build --release before installing"
            echo "  --uinput   Install /etc/udev/rules.d/99-golem-uinput.rules and add \$USER to input group (uses sudo)"
            exit 0
            ;;
    esac
done

if [ ! -x "$BIN_SRC" ] || [ "$REBUILD" -eq 1 ]; then
    echo "Building golem (release)..."
    cargo build --release -p golem-app --manifest-path "$ROOT_DIR/Cargo.toml"
fi

mkdir -p "$BIN_DIR" "$APP_DIR" "$ICON_DIR"
install -Dm755 "$BIN_SRC" "$BIN_DIR/golem"
install -Dm644 "$ROOT_DIR/packaging/linux/golem.desktop" "$APP_DIR/golem.desktop"
install -Dm644 "$ROOT_DIR/assets/icon.svg" "$ICON_DIR/golem.svg"

command -v update-desktop-database >/dev/null 2>&1 && update-desktop-database "$APP_DIR" >/dev/null 2>&1 || true
command -v gtk-update-icon-cache >/dev/null 2>&1 && gtk-update-icon-cache -f -t "$DATA_DIR/icons/hicolor" >/dev/null 2>&1 || true

echo "Installed $BIN_DIR/golem, $APP_DIR/golem.desktop, $ICON_DIR/golem.svg"

if [ "$SETUP_UINPUT" -eq 1 ]; then
    echo "Configuring /dev/uinput udev rule and input group..."
    echo "Note: members of the input group, and every app they run, can read all keyboard input."
    sudo install -Dm644 "$ROOT_DIR/packaging/linux/99-golem-uinput.rules" /etc/udev/rules.d/99-golem-uinput.rules
    sudo usermod -aG input "$USER"
    sudo udevadm control --reload-rules
    sudo udevadm trigger /dev/uinput || true
    echo "Done. Log out and back in once for the new \`input\` group membership to take effect."
else
    if [ ! -w /dev/uinput ]; then
        echo ""
        echo "Tip: /dev/uinput is not currently writable by $USER."
        echo "Run \`$0 --uinput\` once so Golem Macro can inject key/mouse macros in Wayland & XWayland games."
    fi
fi

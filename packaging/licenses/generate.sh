#!/usr/bin/env bash
# Writes THIRD-PARTY-LICENSES.txt with cargo-about. "--check" only compares it with the committed file.
set -euo pipefail

cd "$(dirname "${BASH_SOURCE[0]}")/../.."
target="THIRD-PARTY-LICENSES.txt"
raw="$(mktemp)"
out="$(mktemp)"
trap 'rm -f "$raw" "$out"' EXIT

cargo about generate --locked --fail -m crates/golem-app/Cargo.toml \
    -c packaging/licenses/about.toml -o "$raw" packaging/licenses/about.hbs
sed 's/[[:space:]]*$//' "$raw" > "$out"

if grep -nE '<(year|owner|copyright holders)>' "$out"; then
    echo "error: a license has no copyright holder. Add its crate to packaging/licenses/about.toml." >&2
    exit 1
fi

if [ "${1:-}" = "--check" ]; then
    if ! diff -u "$target" "$out"; then
        echo "error: $target is out of date. Run packaging/licenses/generate.sh." >&2
        exit 1
    fi
    echo "$target is up to date."
else
    cat "$out" > "$target"
    echo "Wrote $target."
fi

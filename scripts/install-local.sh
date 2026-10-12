#!/bin/sh
# Install canvas into ~/.local/bin (or $CANVAS_INSTALL_ROOT/bin).
set -eu
r=$(CDPATH= cd -- "$(dirname -- "$0")/.." && pwd);d=${CANVAS_INSTALL_ROOT:-$HOME/.local}
cargo install --path "$r" --locked --force --root "$d"
echo "installed: $d/bin/canvas"
case ":$PATH:" in *":$d/bin:"*);;*)echo "add to PATH: export PATH=\"$d/bin:\$PATH\"";;esac

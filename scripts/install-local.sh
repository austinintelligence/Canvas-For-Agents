#!/bin/sh
# Install the canvas command into ~/.local/bin (or $CANVAS_INSTALL_ROOT/bin).
# No signing and no OS keychain: credentials live in an owner-only file, so nothing prompts.
set -eu

root=$(CDPATH= cd -- "$(dirname -- "$0")/.." && pwd)
install_root=${CANVAS_INSTALL_ROOT:-$HOME/.local}

cargo install --path "$root" --locked --force --root "$install_root"

bin="$install_root/bin/canvas"
echo "installed: $bin"
case ":$PATH:" in
  *":$install_root/bin:"*) ;;
  *) echo "note: add $install_root/bin to PATH, for example in ~/.profile:  export PATH=\"$install_root/bin:\$PATH\"" ;;
esac

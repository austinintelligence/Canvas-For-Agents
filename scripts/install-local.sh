#!/bin/sh
# Install the canvas command with a stable code signature.
#
# macOS Keychain ties its "Always Allow" approval to the signing identity of the app that asked for the
# token. An ad-hoc signature changes with every build, so each rebuild asks for the keychain again.
# Signing with a real Apple Development or Developer ID identity keeps that approval across rebuilds.
#
#   CANVAS_SIGN_IDENTITY="Apple Development: Your Name (TEAMID)" scripts/install-local.sh
#
# Without CANVAS_SIGN_IDENTITY the binary is signed ad hoc, and macOS will ask again after each install.
set -eu

root=$(CDPATH= cd -- "$(dirname -- "$0")/.." && pwd)
install_root=${CANVAS_INSTALL_ROOT:-$HOME/.local}
identity=${CANVAS_SIGN_IDENTITY:-}
identifier=com.canvas-for-agents.canvas
bin="$install_root/bin/canvas"

cargo install --path "$root" --locked --force --root "$install_root"

if [ -n "$identity" ]; then
  codesign --force --sign "$identity" --identifier "$identifier" "$bin"
else
  echo "warning: CANVAS_SIGN_IDENTITY is not set; signing ad hoc, so keychain access will be asked again after each install" >&2
  codesign --force --sign - --identifier "$identifier" "$bin"
fi

codesign --verify --strict "$bin"
codesign -dv "$bin" 2>&1 | grep -E '^(Identifier|Authority|TeamIdentifier)='
echo "installed: $bin"

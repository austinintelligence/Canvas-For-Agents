#!/bin/sh
set -eu

root=$(CDPATH= cd -- "$(dirname -- "$0")/.." && pwd)
cd "$root"
version=$(sed -n 's/^version = "\([^"]*\)"/\1/p' Cargo.toml | head -n 1)
[ -n "$version" ] || {
  echo "Could not read package version." >&2
  exit 1
}

mkdir -p dist
archive="dist/canvas-for-agents-$version-plugin.zip"
checksum="$archive.sha256"
credential_archive="dist/canvas-for-agents-$version-credential-setup.zip"
credential_checksum="$credential_archive.sha256"
rm -f "$archive" "$checksum" "$credential_archive" "$credential_checksum"

stage=$(mktemp -d "${TMPDIR:-/tmp}/canvas-plugin.XXXXXX")
credential_stage=$(mktemp -d "${TMPDIR:-/tmp}/canvas-credentials.XXXXXX")
trap 'rm -rf "$stage" "$credential_stage"' EXIT HUP INT TERM
for item in \
  .claude-plugin .codex-plugin .env.example .gitignore .mcp.json .vercelignore \
  AGENTS.md ARCHITECTURE.md BENCHMARKS.md CLAUDE.md Cargo.lock Cargo.toml DECISIONS.md INSTALL.md LICENSE README.md \
  RESEARCH.md SECURE-CREDENTIALS.md SPEC.md api assets rustfmt.toml scripts skills src vercel.json
do
  cp -R "$item" "$stage/"
done
(
  cd "$stage"
  find . -type f ! -name '.DS_Store' ! -name '._*' ! -name '*.log' ! -name '*.zip' \
    \( ! -name '.env*' -o -name '.env.example' \) -print \
    | sed 's#^\./##' | LC_ALL=C sort | zip -X -q "$root/$archive" -@
)

cp .env.example SECURE-CREDENTIALS.md INSTALL.md "$credential_stage/"
(
  cd "$credential_stage"
  zip -X -q "$root/$credential_archive" .env.example INSTALL.md SECURE-CREDENTIALS.md
)

entries=$(zipinfo -1 "$archive")
for required in \
  .claude-plugin/plugin.json .claude-plugin/marketplace.json .codex-plugin/plugin.json .mcp.json Cargo.toml Cargo.lock LICENSE rustfmt.toml \
  INSTALL.md SECURE-CREDENTIALS.md skills/school/SKILL.md skills/canvas-setup/SKILL.md \
  assets/canvas-logo.svg src/lib.rs
do
  printf '%s\n' "$entries" | grep -Fx "$required" >/dev/null || {
    echo "Package is missing $required." >&2
    exit 1
  }
done
if printf '%s\n' "$entries" | grep -Ev '^\.env\.example$' | grep -E '(^|/)(dist|target|\.git|\.vercel|__MACOSX)(/|$)|(^|/)\.DS_Store$|(^|/)\._|\.zip$|(^|/)\.env($|\.)' >/dev/null; then
  echo "Package contains generated, secret, or operating-system debris." >&2
  exit 1
fi

credential_entries=$(zipinfo -1 "$credential_archive")
for required in .env.example INSTALL.md SECURE-CREDENTIALS.md; do
  printf '%s\n' "$credential_entries" | grep -Fx "$required" >/dev/null || {
    echo "Credential setup bundle is missing $required." >&2
    exit 1
  }
done
if printf '%s\n' "$credential_entries" | grep -Ev '^(\.env\.example|INSTALL\.md|SECURE-CREDENTIALS\.md)$' | grep . >/dev/null; then
  echo "Credential setup bundle contains an unexpected file." >&2
  exit 1
fi
if unzip -p "$credential_archive" .env.example | grep -Eq '(^|=)(sk-|p_|[A-Za-z0-9]{32,})([^A-Za-z0-9]|$)'; then
  echo "Credential setup bundle contains a non-placeholder credential." >&2
  exit 1
fi

smoke=$(mktemp -d "${TMPDIR:-/tmp}/canvas-package.XXXXXX")
trap 'rm -rf "$stage" "$credential_stage" "$smoke"' EXIT HUP INT TERM
unzip -q "$archive" -d "$smoke"
(
  cd "$smoke"
  for manifest in .claude-plugin/plugin.json .claude-plugin/marketplace.json .codex-plugin/plugin.json .mcp.json; do
    python3 -m json.tool "$manifest" >/dev/null
  done
  cargo check --locked --all-targets --all-features
  cargo test --locked --quiet
  cargo run --locked --quiet -- maintain --root .
)

shasum -a 256 "$archive" > "$checksum"
shasum -a 256 "$credential_archive" > "$credential_checksum"
echo "$archive"
echo "$checksum"
echo "$credential_archive"
echo "$credential_checksum"

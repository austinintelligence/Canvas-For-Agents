#!/bin/sh
set -eu

root=$(CDPATH= cd -- "$(dirname -- "$0")/.." && pwd)
cd "$root"

vc() {
  npx --yes vercel@59.7.0 "$@"
}

command -v node >/dev/null 2>&1 || {
  echo "Node.js is required to run Vercel's deployment client." >&2
  exit 1
}
command -v openssl >/dev/null 2>&1 || {
  echo "OpenSSL is required to generate the credential-encryption key." >&2
  exit 1
}

echo "Canvas for Agents: private Vercel setup"
echo "Vercel will open its secure login if this computer is not signed in."
vc whoami >/dev/null 2>&1 || vc login

if [ ! -d .vercel ]; then
  vc link
fi

project_name=$(node -e '
  const fs = require("fs");
  const path = ".vercel/project.json";
  const project = JSON.parse(fs.readFileSync(path, "utf8"));
  if (!project.projectName) process.exit(1);
  process.stdout.write(project.projectName);
') || {
  echo "Could not read the linked Vercel project name." >&2
  exit 1
}
# Override with PUBLIC_BASE_URL when the project is served from a custom domain.
public_base_url=${PUBLIC_BASE_URL:-"https://${project_name}.vercel.app"}
public_base_url=${public_base_url%/}
case "$public_base_url" in
  https://*) ;;
  *) echo "PUBLIC_BASE_URL must begin with https://" >&2; exit 1 ;;
esac

# CANVAS_DEFAULT_BASE_URL only pre-fills the Connect page; set it (or leave it empty) to skip the prompt.
if [ "${CANVAS_DEFAULT_BASE_URL+set}" = set ]; then
  canvas_base_url=$CANVAS_DEFAULT_BASE_URL
elif [ -t 0 ]; then
  printf "Default Canvas address shown during Connect (optional): "
  IFS= read -r canvas_base_url
else
  canvas_base_url=
fi
case "$canvas_base_url" in
  ""|https://*) ;;
  *) echo "Canvas address must be blank or begin with https://" >&2; exit 1 ;;
esac

has_encryption_key() {
  vc env ls "$1" --no-color 2>/dev/null | grep -Eq '(^|[[:space:]])CREDENTIAL_ENCRYPTION_KEY([[:space:]]|$)'
}

production_has_key=false
preview_has_key=false
has_encryption_key production && production_has_key=true
has_encryption_key preview && preview_has_key=true

if [ "$production_has_key" = false ] && [ "$preview_has_key" = false ]; then
  encryption_key=$(openssl rand -hex 32)
  printf "%s" "$encryption_key" | vc env add CREDENTIAL_ENCRYPTION_KEY production --sensitive
  printf "%s" "$encryption_key" | vc env add CREDENTIAL_ENCRYPTION_KEY preview --sensitive
  unset encryption_key
else
  if [ "$production_has_key" = false ]; then
    encryption_key=$(openssl rand -hex 32)
    printf "%s" "$encryption_key" | vc env add CREDENTIAL_ENCRYPTION_KEY production --sensitive
    unset encryption_key
  fi
  if [ "$preview_has_key" = false ]; then
    encryption_key=$(openssl rand -hex 32)
    printf "%s" "$encryption_key" | vc env add CREDENTIAL_ENCRYPTION_KEY preview --sensitive
    unset encryption_key
  fi
fi
[ -z "$canvas_base_url" ] || {
  printf "%s" "$canvas_base_url" | vc env add CANVAS_DEFAULT_BASE_URL production --force
  printf "%s" "$canvas_base_url" | vc env add CANVAS_DEFAULT_BASE_URL preview --force
}
printf "%s" "$public_base_url" | vc env add PUBLIC_BASE_URL production --force
printf "%s" "$public_base_url" | vc env add PUBLIC_BASE_URL preview --force

if ! vc env ls production --no-color 2>/dev/null | grep -Eq 'KV_REST_API_URL|UPSTASH_REDIS_REST_URL'; then
  echo "Provisioning encrypted credential and approval storage. Choose Upstash Redis's free plan if prompted."
  vc integration add upstash \
    --name "${UPSTASH_INTEGRATION_NAME:-canvas-for-agents-state}" \
    --environment production \
    --no-env-pull
fi

deployment_output=$(vc deploy --prod --yes --no-color)
deployment_url=$(printf "%s\n" "$deployment_output" \
  | sed -nE 's/.*(https:\/\/[A-Za-z0-9.-]+).*/\1/p' \
  | tail -n 1)
case "$deployment_url" in
  https://*) ;;
  *) echo "Vercel deployed, but its production URL could not be read." >&2; exit 1 ;;
esac
server_url="${public_base_url}/mcp"

# Verify the public URL clients will use; immutable deployment URLs are often behind Vercel Deployment Protection.
"$root/scripts/check-hosted.sh" "$public_base_url"

echo
echo "Deployment verified: $deployment_url"
echo "MCP server URL: $server_url"
echo "Add it as a custom MCP connector with OAuth in your client (for example Claude, ChatGPT, Cursor, or VS Code)."
echo "Each student enters their own Canvas URL and token on the Connect page, never in chat."

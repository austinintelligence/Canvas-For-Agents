#!/bin/sh
# Smoke-test a hosted deployment's OAuth discovery and MCP authentication challenge.
set -eu

[ "$#" -eq 1 ] || {
  echo "usage: scripts/check-hosted.sh https://your-deployment.example" >&2
  exit 2
}

base_url=${1%/}
metadata=$(curl --fail --silent --show-error \
  "$base_url/.well-known/oauth-protected-resource")
case "$metadata" in
  *'"authorization_servers"'*'"canvas"'*) ;;
  *) echo "OAuth protected-resource metadata is missing." >&2; exit 1 ;;
esac
case "$metadata" in
  *"\"resource\":\"$base_url"*) ;;
  *) echo "Protected-resource metadata does not name $base_url; check PUBLIC_BASE_URL." >&2; exit 1 ;;
esac

authorization=$(curl --fail --silent --show-error \
  "$base_url/.well-known/oauth-authorization-server")
case "$authorization" in
  *'"authorization_response_iss_parameter_supported":true'*'"S256"'*) ;;
  *) echo "OAuth authorization metadata is missing issuer identification or PKCE." >&2; exit 1 ;;
esac
case "$authorization" in
  *'"registration_endpoint"'*) ;;
  *) echo "OAuth authorization metadata does not advertise dynamic client registration." >&2; exit 1 ;;
esac

# An unauthenticated JSON-RPC POST must be challenged so clients start OAuth discovery.
headers=$(mktemp)
trap 'rm -f "$headers"' EXIT HUP INT TERM
status=$(curl --silent --show-error --output /dev/null --dump-header "$headers" --write-out '%{http_code}' \
  -X POST -H 'Content-Type: application/json' -H 'Accept: application/json, text/event-stream' \
  --data '{"jsonrpc":"2.0","id":1,"method":"tools/list"}' \
  "$base_url/mcp")
[ "$status" = 401 ] || {
  echo "Unauthenticated MCP returned HTTP $status instead of 401." >&2
  exit 1
}
grep -qi '^www-authenticate:.*resource_metadata' "$headers" || {
  echo "The 401 response is missing a WWW-Authenticate resource_metadata challenge." >&2
  exit 1
}
echo "Hosted OAuth discovery and MCP authentication challenge passed."

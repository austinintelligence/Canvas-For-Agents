#!/bin/sh
set -eu

[ "$#" -eq 1 ] || {
  echo "usage: scripts/check-hosted.sh https://deployment.vercel.app" >&2
  exit 2
}

base_url=${1%/}
metadata=$(curl --fail --silent --show-error \
  "$base_url/.well-known/oauth-protected-resource")
case "$metadata" in
  *'"authorization_servers"'*'"canvas"'*) ;;
  *) echo "OAuth protected-resource metadata is missing." >&2; exit 1 ;;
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

status=$(curl --silent --show-error --output /dev/null --write-out '%{http_code}' \
  "$base_url/mcp")
[ "$status" = 401 ] || {
  echo "Unauthenticated MCP returned HTTP $status instead of 401." >&2
  exit 1
}
echo "Hosted OAuth discovery and MCP authentication challenge passed."

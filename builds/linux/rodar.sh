#!/usr/bin/env bash
set -euo pipefail

DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
BIN="$DIR/flame-connect"
chmod +x "$BIN"

if [[ "${EUID:-$(id -u)}" -eq 0 ]]; then
  exec "$BIN" "$@"
fi

if command -v getcap >/dev/null 2>&1 && getcap "$BIN" 2>/dev/null | grep -q 'cap_net_admin'; then
  exec "$BIN" "$@"
fi

echo "==> Flame Connect precisa de permissão para criar a rede virtual (flame0)."
exec sudo -E "$BIN" "$@"

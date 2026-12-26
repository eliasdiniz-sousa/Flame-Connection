#!/usr/bin/env bash
set -euo pipefail

DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
TARGET_DIR="${HOME}/.local/bin"
TARGET_BIN="${TARGET_DIR}/flame-connect"

mkdir -p "$TARGET_DIR"
install -Dm755 "$DIR/flame-connect" "$TARGET_BIN"
echo "==> Flame Connect instalado em: $TARGET_BIN"

if command -v setcap >/dev/null 2>&1; then
  echo "==> Aplicando permissão cap_net_admin para rodar sem sudo (pode pedir sua senha)..."
  sudo setcap cap_net_admin+eip "$TARGET_BIN"
fi

if command -v systemctl >/dev/null 2>&1 && systemctl is-active --quiet ufw; then
  if ! grep -q "flame0" /etc/ufw/user.rules 2>/dev/null; then
    echo "==> Firewall UFW ativo detectado. Liberando a interface virtual flame0..."
    sudo ufw allow in on flame0 || true
  fi
fi

echo ""
echo "Pronto! Agora basta executar:"
echo "  flame-connect"

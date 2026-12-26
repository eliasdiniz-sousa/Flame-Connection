#!/usr/bin/env bash
set -euo pipefail

ROOT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"
cd "$ROOT_DIR"

if ! command -v x86_64-w64-mingw32-gcc >/dev/null 2>&1; then
  echo "Erro: compilador cruzado Windows não encontrado (x86_64-w64-mingw32-gcc)."
  echo "No Arch Linux/Omarchy, instale com:"
  echo "  sudo pacman -S mingw-w64-gcc"
  exit 1
fi

if ! rustup target list --installed | grep -q '^x86_64-pc-windows-gnu$'; then
  echo "==> Adicionando target Rust x86_64-pc-windows-gnu..."
  rustup target add x86_64-pc-windows-gnu
fi

echo "==> Compilando flame-connect.exe (release)..."
cargo build --release --target x86_64-pc-windows-gnu

OUT_DIR="$ROOT_DIR/builds/windows/flame-connect-windows-x64"
mkdir -p "$OUT_DIR"
cp "$ROOT_DIR/target/x86_64-pc-windows-gnu/release/flame-connect.exe" "$OUT_DIR/flame-connect.exe"
cp "$ROOT_DIR/builds/windows/start-flame-connect.bat" "$OUT_DIR/start-flame-connect.bat"
cp "$ROOT_DIR/builds/windows/LEIA-ME.txt" "$OUT_DIR/LEIA-ME.txt"

if [ ! -f "$OUT_DIR/wintun.dll" ]; then
  echo "==> Baixando wintun.dll oficial (v0.14.1)..."
  TMP_ZIP="$(mktemp --suffix=.zip)"
  TMP_DIR="$(mktemp -d)"
  curl -fsSL "https://www.wintun.net/builds/wintun-0.14.1.zip" -o "$TMP_ZIP"
  unzip -q "$TMP_ZIP" -d "$TMP_DIR"
  cp "$TMP_DIR/wintun/bin/amd64/wintun.dll" "$OUT_DIR/wintun.dll"
  rm -rf "$TMP_ZIP" "$TMP_DIR"
fi

echo "==> Empacotando builds/windows/flame-connect-windows-x64.zip..."
(cd "$ROOT_DIR/builds/windows" && zip -qr flame-connect-windows-x64.zip flame-connect-windows-x64)
echo "Pronto! Envie para seu amigo no Windows: $ROOT_DIR/builds/windows/flame-connect-windows-x64.zip"

#!/usr/bin/env bash
# Installs Zalolite for the current user (no sudo), so the in-app updater can replace the binary.
set -euo pipefail

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
BIN_DIR="$HOME/.local/bin"
APP_DIR="$HOME/.local/share/applications"
ICON_DIR="$HOME/.local/share/icons/hicolor/256x256/apps"

if [ "$(id -u)" -eq 0 ]; then
    echo "Đừng chạy bằng sudo: Zalolite cài cho tài khoản của bạn để tự cập nhật được." >&2
    exit 1
fi

missing=""
for lib in libasound.so.2 libopus.so.0; do
    ldconfig -p 2>/dev/null | grep -q "$lib" || missing="$missing $lib"
done
if [ -n "$missing" ]; then
    echo "Thiếu thư viện:$missing"
    echo "Cài bằng lệnh: sudo apt install libasound2t64 libopus0   (Ubuntu 22.04: libasound2 libopus0)"
fi

mkdir -p "$BIN_DIR" "$APP_DIR" "$ICON_DIR"
install -m 755 "$SCRIPT_DIR/zalolite" "$BIN_DIR/zalolite"
install -m 644 "$SCRIPT_DIR/zalolite.png" "$ICON_DIR/zalolite.png"
sed "s|@BIN@|$BIN_DIR/zalolite|g" "$SCRIPT_DIR/zalolite.desktop" > "$APP_DIR/zalolite.desktop"
chmod 644 "$APP_DIR/zalolite.desktop"

command -v update-desktop-database >/dev/null 2>&1 && update-desktop-database "$APP_DIR" >/dev/null 2>&1 || true
command -v gtk-update-icon-cache >/dev/null 2>&1 && gtk-update-icon-cache -q "$HOME/.local/share/icons/hicolor" >/dev/null 2>&1 || true

echo "Đã cài Zalolite vào $BIN_DIR/zalolite"
echo "Mở từ menu ứng dụng (mục Internet) hoặc chạy lệnh: zalolite"

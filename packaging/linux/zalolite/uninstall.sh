#!/usr/bin/env bash
# Removes the program only; chats and login stay in ~/.local/share and ~/.config.
set -euo pipefail
rm -f "$HOME/.local/bin/zalolite" \
      "$HOME/.local/share/applications/zalolite.desktop" \
      "$HOME/.local/share/icons/hicolor/256x256/apps/zalolite.png"
echo "Đã gỡ Zalolite (dữ liệu chat vẫn được giữ lại)."

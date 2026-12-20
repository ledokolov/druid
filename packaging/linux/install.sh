#!/bin/sh
# Ставит Druid для текущего пользователя (без sudo): ~/.local/bin, меню приложений, значок.
# Удалить: ./install.sh --uninstall
set -eu
HERE="$(cd "$(dirname "$0")" && pwd)"
BIN="$HOME/.local/bin"
APPS="${XDG_DATA_HOME:-$HOME/.local/share}/applications"
ICONS="${XDG_DATA_HOME:-$HOME/.local/share}/icons/hicolor/512x512/apps"

if [ "${1:-}" = "--uninstall" ]; then
  rm -f "$BIN/druid" "$BIN/druid-xray" "$APPS/druid.desktop" "$ICONS/druid.png"
  echo "Druid удалён. Ваши данные остались в ~/.local/share/Druid."
  exit 0
fi

mkdir -p "$BIN" "$APPS" "$ICONS"
install -m 755 "$HERE/druid" "$BIN/druid"
install -m 755 "$HERE/druid-xray" "$BIN/druid-xray"
install -m 644 "$HERE/druid.png" "$ICONS/druid.png"
sed "s|^Exec=druid|Exec=$BIN/druid|" "$HERE/druid.desktop" > "$APPS/druid.desktop"
command -v update-desktop-database >/dev/null && update-desktop-database "$APPS" 2>/dev/null || true
echo "Готово: Druid в меню приложений. Запуск из терминала: $BIN/druid"
case ":$PATH:" in *":$BIN:"*) ;; *) echo "Совет: добавьте $BIN в PATH." ;; esac

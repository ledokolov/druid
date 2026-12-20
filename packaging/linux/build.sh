#!/bin/bash
# Собирает Druid для Linux в dist/:
#   Druid-<версия>-linux-x86_64.tar.gz — архив с install.sh (ставится без sudo, обновляется сам)
#   druid_<версия>_amd64.deb            — пакет для Debian и Ubuntu
# Нужны: libwebkit2gtk-4.1-dev libgtk-3-dev (см. README).
set -euo pipefail

ROOT="$(cd "$(dirname "$0")/../.." && pwd)"
HERE="$ROOT/packaging/linux"
DIST="$ROOT/dist"
cd "$ROOT"

VERSION="$(sed -n 's/^version *= *"\(.*\)"/\1/p' Cargo.toml | head -1)"
ARCH="$(uname -m)"
DEB_ARCH="$(dpkg --print-architecture 2>/dev/null || echo amd64)"
cargo build --release
mkdir -p "$DIST"
WORK="$(mktemp -d)"
trap 'rm -rf "$WORK"' EXIT

# Ядро Xray (для VLESS, VMess, Trojan, Shadowsocks) — официальная сборка, сверенная по SHA-256.
python3 "$ROOT/packaging/xray/fetch.py" "linux-$ARCH" "$WORK/xray"

# Архив
NAME="Druid-$VERSION-linux-$ARCH"
mkdir "$WORK/$NAME"
cp target/release/druid "$HERE/druid.desktop" "$HERE/install.sh" "$WORK/$NAME/"
cp "$ROOT/packaging/icons/druid.png" "$WORK/$NAME/"
cp "$WORK/xray/xray" "$WORK/$NAME/druid-xray"
cp "$WORK/xray/xray-LICENSE" "$WORK/$NAME/"
tar -C "$WORK" -czf "$DIST/$NAME.tar.gz" "$NAME"
echo "Готово: $DIST/$NAME.tar.gz"

# .deb
if command -v dpkg-deb >/dev/null; then
  PKG="$WORK/deb"
  install -Dm755 target/release/druid "$PKG/usr/bin/druid"
  install -Dm755 "$WORK/xray/xray" "$PKG/usr/bin/druid-xray"
  install -Dm644 "$WORK/xray/xray-LICENSE" "$PKG/usr/share/doc/druid-browser/xray-LICENSE"
  install -Dm644 "$HERE/druid.desktop" "$PKG/usr/share/applications/druid.desktop"
  install -Dm644 "$ROOT/packaging/icons/druid.png" "$PKG/usr/share/icons/hicolor/512x512/apps/druid.png"
  mkdir -p "$PKG/DEBIAN"
  SIZE="$(du -sk "$PKG/usr" | cut -f1)"
  cat > "$PKG/DEBIAN/control" <<CONTROL
Package: druid-browser
Version: $VERSION
Section: web
Priority: optional
Architecture: $DEB_ARCH
Installed-Size: $SIZE
Depends: libwebkit2gtk-4.1-0, libgtk-3-0
Provides: www-browser
Maintainer: Druid <druid@users.noreply.github.com>
Description: Druid — лёгкий браузер на Rust
 Вкладки засыпают и не тратят память, ИИ-панель, темы, плитки,
 встроенный VPN и плагины. Движок страниц — системный WebKitGTK.
CONTROL
  dpkg-deb --root-owner-group --build "$PKG" "$DIST/druid_${VERSION}_${DEB_ARCH}.deb" >/dev/null
  echo "Готово: $DIST/druid_${VERSION}_${DEB_ARCH}.deb"
fi

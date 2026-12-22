#!/bin/bash
# Собирает Druid.app и Druid-<версия>-macos-<arch>.dmg в папке dist/.
#   packaging/macos/build.sh             — для этого Mac
#   packaging/macos/build.sh --universal — для Intel и Apple Silicon сразу
#   packaging/macos/build.sh --no-dmg    — только .app
set -euo pipefail

ROOT="$(cd "$(dirname "$0")/../.." && pwd)"
HERE="$ROOT/packaging/macos"
DIST="$ROOT/dist"
export PATH="$HOME/.cargo/bin:$PATH"

UNIVERSAL=0
DMG=1
for arg in "$@"; do
  case "$arg" in
    --universal) UNIVERSAL=1 ;;
    --no-dmg) DMG=0 ;;
    *) echo "Неизвестный параметр: $arg" >&2; exit 2 ;;
  esac
done

VERSION="$(sed -n 's/^version *= *"\(.*\)"/\1/p' "$ROOT/Cargo.toml" | head -1)"
cd "$ROOT"

if [ "$UNIVERSAL" = 1 ]; then
  rustup target add aarch64-apple-darwin x86_64-apple-darwin >/dev/null
  cargo build --release --target aarch64-apple-darwin
  cargo build --release --target x86_64-apple-darwin
  BIN="$(mktemp -d)/druid"
  lipo -create -output "$BIN" target/aarch64-apple-darwin/release/druid target/x86_64-apple-darwin/release/druid
  ARCH=universal
else
  cargo build --release
  BIN="target/release/druid"
  ARCH="$(uname -m | sed 's/x86_64/intel/;s/arm64/arm64/')"
fi

# Ядро Xray (для VLESS, VMess, Trojan, Shadowsocks) — официальная сборка, сверенная по SHA-256.
XRAY="$(mktemp -d)"
if [ "$UNIVERSAL" = 1 ]; then
  python3 "$ROOT/packaging/xray/fetch.py" macos-arm64 "$XRAY/arm64"
  python3 "$ROOT/packaging/xray/fetch.py" macos-x86_64 "$XRAY/x86_64"
  lipo -create -output "$XRAY/xray" "$XRAY/arm64/xray" "$XRAY/x86_64/xray"
  cp "$XRAY/arm64/xray-LICENSE" "$XRAY/xray-LICENSE"
else
  python3 "$ROOT/packaging/xray/fetch.py" "macos-$(uname -m | sed 's/aarch64/arm64/')" "$XRAY"
fi

APP="$DIST/Druid.app"
rm -rf "$APP"
mkdir -p "$APP/Contents/MacOS" "$APP/Contents/Resources"
cp "$BIN" "$APP/Contents/MacOS/Druid"
cp "$XRAY/xray" "$APP/Contents/MacOS/xray"
cp "$XRAY/xray-LICENSE" "$APP/Contents/Resources/xray-LICENSE"
rm -rf "$XRAY"
sed "s/@VERSION@/$VERSION/g" "$HERE/Info.plist" > "$APP/Contents/Info.plist"
printf 'APPL????' > "$APP/Contents/PkgInfo"

# Значок: рисуем 1024×1024 и собираем .icns со всеми размерами.
WORK="$(mktemp -d)"
trap 'rm -rf "$WORK"' EXIT
swift "$HERE/icon.swift" "$WORK/icon.png"
ICONSET="$WORK/Druid.iconset"
mkdir "$ICONSET"
for s in 16 32 128 256 512; do
  sips -z $s $s "$WORK/icon.png" --out "$ICONSET/icon_${s}x${s}.png" >/dev/null
  sips -z $((s * 2)) $((s * 2)) "$WORK/icon.png" --out "$ICONSET/icon_${s}x${s}@2x.png" >/dev/null
done
iconutil -c icns "$ICONSET" -o "$APP/Contents/Resources/Druid.icns"

# Подпись без сертификата разработчика (ad-hoc): нужна, чтобы приложение запускалось на Apple Silicon.
codesign --force --deep --sign - "$APP"
codesign --verify --strict "$APP"
echo "Готово: $APP"
# Сам исполняемый файл (уже подписан) — для встроенного обновления.
cp "$APP/Contents/MacOS/Druid" "$DIST/druid-macos-$ARCH"

if [ "$DMG" = 1 ]; then
  DMG_PATH="$DIST/Druid-$VERSION-macos-$ARCH.dmg"
  STAGE="$WORK/dmg"
  mkdir "$STAGE"
  cp -R "$APP" "$STAGE/"
  ln -s /Applications "$STAGE/Applications"
  rm -f "$DMG_PATH"
  # Размер временного диска задаём сами: hdiutil порой занижает его, и ядро Xray не помещается.
  # На готовый .dmg запас не влияет — он сжимается.
  SIZE_MB=$(( $(du -sm "$STAGE" | cut -f1) + 60 ))
  hdiutil create -volname "Druid $VERSION" -srcfolder "$STAGE" -size "${SIZE_MB}m" -fs HFS+ -ov -format UDZO "$DMG_PATH"
  # Приложение внутри образа должно остаться подписанным.
  mkdir "$WORK/check"
  hdiutil attach -quiet -nobrowse -readonly -mountpoint "$WORK/check" "$DMG_PATH"
  CHECK=0
  codesign --verify --strict --deep "$WORK/check/Druid.app" || CHECK=1
  hdiutil detach -quiet "$WORK/check" || hdiutil detach -quiet -force "$WORK/check"
  [ "$CHECK" = 0 ] || { echo "В образе повреждена подпись Druid.app" >&2; exit 1; }
  echo "Готово: $DMG_PATH"
fi

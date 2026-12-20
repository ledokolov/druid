#!/usr/bin/env python3
"""Скачивает ядро Xray-core закреплённой версии, проверяет SHA-256 и кладёт рядом с Druid.

    python3 packaging/xray/fetch.py <платформа> <папка>

Платформы: macos-arm64, macos-x86_64, windows-x86_64, linux-x86_64.
В папке появятся xray (xray.exe на Windows) и xray-LICENSE.

Xray-core — открытый проект (https://github.com/XTLS/Xray-core, лицензия MPL-2.0).
Druid запускает его без изменений: через него работают серверы VLESS, VMess, Trojan
и Shadowsocks (см. src/xray.rs). Чтобы обновить ядро, поменяйте VERSION и хеши ниже:
их публикует сам Xray в файлах *.zip.dgst рядом с архивами.
"""

import hashlib
import io
import os
import pathlib
import stat
import sys
import urllib.request
import zipfile

VERSION = "v26.11.9"
ASSETS = {
    "macos-arm64": ("Xray-macos-arm64-v8a.zip", "233f0c66681cd0726f81a6b2b6ed6a5710869e312047b522e46ed53035bebd26"),
    "macos-x86_64": ("Xray-macos-64.zip", "488963e676e06f5e48547f9dd38116aaca8de4234959b4272ae8f284e658dfd0"),
    "windows-x86_64": ("Xray-windows-64.zip", "1262522266337b824f07beb8e1375786b437683b3890105469088f8e17e0a69d"),
    "linux-x86_64": ("Xray-linux-64.zip", "b651f7e1d9966ee2c1b1ee1bf8b52c72771824d3065dce96bbc8bcc19ed95f82"),
}


def main() -> None:
    if len(sys.argv) != 3 or sys.argv[1] not in ASSETS:
        sys.exit(f"использование: fetch.py <{'|'.join(ASSETS)}> <папка>")
    platform, out = sys.argv[1], pathlib.Path(sys.argv[2])
    name, expected = ASSETS[platform]
    url = f"https://github.com/XTLS/Xray-core/releases/download/{VERSION}/{name}"
    print(f"Xray {VERSION}: {url}")
    with urllib.request.urlopen(url, timeout=120) as response:
        data = response.read()
    digest = hashlib.sha256(data).hexdigest()
    if digest != expected:
        sys.exit(f"контрольная сумма {name} не совпала: {digest}")

    binary = "xray.exe" if platform.startswith("windows") else "xray"
    out.mkdir(parents=True, exist_ok=True)
    with zipfile.ZipFile(io.BytesIO(data)) as archive:
        (out / binary).write_bytes(archive.read(binary))
        (out / "xray-LICENSE").write_bytes(archive.read("LICENSE"))
    mode = os.stat(out / binary).st_mode
    os.chmod(out / binary, mode | stat.S_IXUSR | stat.S_IXGRP | stat.S_IXOTH)
    print(f"Готово: {out / binary}")


if __name__ == "__main__":
    main()

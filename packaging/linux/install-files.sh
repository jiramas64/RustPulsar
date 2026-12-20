#!/bin/sh
# ビルド済みのファイルを配布用の配置で並べる。deb、AppImage、Arch で共用する。
# 使い方: install-files.sh <並べる先> [udev ルールの置き場所]
set -eu
dest=$1
rules=${2:-/usr/lib/udev/rules.d}
root=$(cd "$(dirname "$0")/../.." && pwd)

install -Dm755 -t "$dest/usr/bin" \
    "$root/target/release/rpulsar" "$root/target/release/rpulsar-gui"
install -Dm644 -t "$dest/usr/share/applications" "$root/packaging/linux/rustpulsar.desktop"
install -Dm644 -t "$dest/usr/share/icons/hicolor/256x256/apps" "$root/assets/rustpulsar.png"
install -Dm644 -t "$dest$rules" "$root/packaging/linux/70-rustpulsar.rules"
install -Dm644 -t "$dest/usr/share/doc/rustpulsar" \
    "$root/README.md" "$root/CHANGELOG.md" "$root/LICENSE" "$root/THIRD-PARTY-LICENSES.txt"

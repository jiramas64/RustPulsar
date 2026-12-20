#!/bin/sh
# dist/ に AppImage を作る。先に cargo build --release --locked を済ませておく。
# 必要なもの: curl、file、fonts-noto-cjk、libxkbcommon-x11-0
set -eu
cd "$(dirname "$0")/../.."
version=$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -n 1)
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
app="$work/AppDir"

sh packaging/linux/install-files.sh "$app"
install -m755 packaging/linux/AppRun "$app/AppRun"
cp packaging/linux/rustpulsar.desktop assets/rustpulsar.png "$app/"
ln -s rustpulsar.png "$app/.DirIcon"

# 入っていない環境があるライブラリ。OpenGL や libudev は機器側と合わせる必要があるので含めない
libs=/usr/lib/x86_64-linux-gnu
mkdir -p "$app/usr/lib"
for lib in libxkbcommon.so.0 libxkbcommon-x11.so.0 libxcb-xkb.so.1; do
    cp -L "$libs/$lib" "$app/usr/lib/$lib"
done
for package in libxkbcommon0 libxkbcommon-x11-0 libxcb-xkb1 fonts-noto-cjk; do
    install -Dm644 "/usr/share/doc/$package/copyright" "$app/usr/share/doc/$package/copyright"
done
# 日本語フォントが無い環境でも文字化けしないようにする
install -Dm644 -t "$app/usr/share/fonts" /usr/share/fonts/opentype/noto/NotoSansCJK-Regular.ttc

tool="$work/appimagetool"
curl -fsSL --retry 3 -o "$tool" \
    https://github.com/AppImage/appimagetool/releases/download/1.9.1/appimagetool-x86_64.AppImage
echo "ed4ce84f0d9caff66f50bcca6ff6f35aae54ce8135408b3fa33abfc3cb384eb0  $tool" | sha256sum -c -
chmod +x "$tool"
mkdir -p dist
# FUSE の無い環境でも動くよう、展開して実行する
ARCH=x86_64 APPIMAGE_EXTRACT_AND_RUN=1 "$tool" --no-appstream \
    "$app" "dist/RustPulsar-$version-x86_64.AppImage"

#!/bin/sh
# dist/ に .deb を作る。先に cargo build --release --locked を済ませておく。
set -eu
cd "$(dirname "$0")/../.."
version=$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -n 1)
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
stage="$work/stage"

# /usr に統合されていない環境でも読まれるよう、Debian の慣例の場所に置く
sh packaging/linux/install-files.sh "$stage" /lib/udev/rules.d
chmod 755 "$stage"
mv "$stage/usr/share/doc/rustpulsar/LICENSE" "$stage/usr/share/doc/rustpulsar/copyright"

# リンクしているライブラリの依存は調べて決める。dlopen で読むものは分からないので足す
mkdir "$work/debian"
printf 'Source: rustpulsar\n\nPackage: rustpulsar\nArchitecture: amd64\n' >"$work/debian/control"
linked=$(cd "$work" && dpkg-shlibdeps -O stage/usr/bin/rpulsar stage/usr/bin/rpulsar-gui |
    sed -n 's/^shlibs:Depends=//p')
loaded="libgl1, libegl1, libxkbcommon0, libxkbcommon-x11-0, libx11-6, libx11-xcb1, libxcursor1, libxi6, libwayland-client0, libwayland-cursor0, libwayland-egl1"

mkdir "$stage/DEBIAN"
cat >"$stage/DEBIAN/control" <<CONTROL
Package: rustpulsar
Version: $version
Architecture: amd64
Maintainer: jiramas64 <jiramas64@users.noreply.github.com>
Section: utils
Priority: optional
Homepage: https://github.com/jiramas64/RustPulsar
Installed-Size: $(du -sk "$stage/usr" | cut -f1)
Depends: $linked, $loaded
Recommends: fonts-noto-cjk
Description: Configuration tool for gaming mice and magnetic switch keyboards
 Changes DPI, polling rate, buttons and other settings of Pulsar mice and some
 Logitech mice, and rapid trigger settings of magnetic switch keyboards,
 without a web browser. The user interface is in Japanese.
CONTROL
cat >"$stage/DEBIAN/postinst" <<'POSTINST'
#!/bin/sh
set -e
# 接続済みの機器にも権限を付ける。コンテナなど udev の無い環境では何もしない
if [ "$1" = configure ] && [ -d /run/udev ]; then
    udevadm control --reload || true
    udevadm trigger --subsystem-match=hidraw || true
fi
POSTINST
chmod 755 "$stage/DEBIAN/postinst"

mkdir -p dist
dpkg-deb --root-owner-group --build "$stage" "dist/rustpulsar_${version}_amd64.deb"

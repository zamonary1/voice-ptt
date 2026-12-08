#!/bin/sh
set -eu

ROOT="$(cd "$(dirname "$0")/.." && pwd)"
cd "$ROOT"

VERSION="$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -n1)"
if [ -z "$VERSION" ]; then
    echo "не удалось определить версию из Cargo.toml" >&2
    exit 1
fi

ARCH="$(uname -m)"
case "$ARCH" in
    x86_64) DEB_ARCH=amd64 ;;
    aarch64) DEB_ARCH=arm64 ;;
    *) DEB_ARCH="$ARCH" ;;
esac

DIST="$ROOT/dist"
NAME="voice-ptt-$VERSION-$ARCH"
BIN="${VOICE_PTT_BIN:-$ROOT/target/release/voice-ptt}"
STAGE="$DIST/voice-ptt-$VERSION"

echo "==> сборка"
cargo build --release

echo "==> staging"
rm -rf "$STAGE" "$DIST/deb" "$DIST/rpmbuild"
rm -f "$DIST"/voice-ptt-"$VERSION"-*.rpm "$DIST"/voice-ptt_"$VERSION"_*.deb "$DIST"/voice-ptt-"$VERSION"-*.pkg.tar.*
mkdir -p "$STAGE/share/voice-ptt" "$STAGE/share/applications" "$STAGE/packaging"
if [ ! -f "$BIN" ]; then
    echo "нет бинарника: $BIN" >&2
    exit 1
fi
install -m755 "$BIN" "$STAGE/voice-ptt"
install -m644 assets/gigaam_v4_conv.onnx "$STAGE/share/voice-ptt/gigaam_v4_conv.onnx"
install -m644 packaging/voice-ptt.desktop "$STAGE/share/applications/voice-ptt.desktop"
install -m755 install.sh "$STAGE/install.sh"
install -m644 README.md LICENSE "$STAGE/"
install -m644 packaging/70-voice-ptt.rules packaging/voice-ptt.service "$STAGE/packaging/"

echo "==> tar.gz / tar.xz"
tar --owner=0 --group=0 -C "$DIST" -czf "$DIST/$NAME.tar.gz" "voice-ptt-$VERSION"
tar --owner=0 --group=0 -C "$DIST" -cJf "$DIST/$NAME.tar.xz" "voice-ptt-$VERSION"

echo "==> deb"
DEBROOT="$DIST/deb"
mkdir -p "$DEBROOT/DEBIAN" \
    "$DEBROOT/usr/bin" \
    "$DEBROOT/usr/share/voice-ptt" \
    "$DEBROOT/usr/share/applications" \
    "$DEBROOT/usr/lib/systemd/user" \
    "$DEBROOT/etc/udev/rules.d" \
    "$DEBROOT/usr/share/doc/voice-ptt"
sed -e "s/@VERSION@/$VERSION/g" -e "s/@ARCH@/$DEB_ARCH/g" packaging/deb/control.in > "$DEBROOT/DEBIAN/control"
install -m755 packaging/deb/postinst "$DEBROOT/DEBIAN/postinst"
install -m755 "$STAGE/voice-ptt" "$DEBROOT/usr/bin/voice-ptt"
install -m644 "$STAGE/share/voice-ptt/gigaam_v4_conv.onnx" "$DEBROOT/usr/share/voice-ptt/gigaam_v4_conv.onnx"
install -m644 "$STAGE/share/applications/voice-ptt.desktop" "$DEBROOT/usr/share/applications/voice-ptt.desktop"
install -m644 packaging/voice-ptt.service "$DEBROOT/usr/lib/systemd/user/voice-ptt.service"
install -m644 packaging/70-voice-ptt.rules "$DEBROOT/etc/udev/rules.d/70-voice-ptt.rules"
install -m644 README.md LICENSE "$DEBROOT/usr/share/doc/voice-ptt/"

DEBTMP="$DIST/deb-build"
rm -rf "$DEBTMP"
mkdir -p "$DEBTMP"
echo "2.0" > "$DEBTMP/debian-binary"
tar --owner=0 --group=0 --numeric-owner -czf "$DEBTMP/control.tar.gz" -C "$DEBROOT/DEBIAN" .
tar --owner=0 --group=0 --numeric-owner -cJf "$DEBTMP/data.tar.xz" -C "$DEBROOT" --exclude=./DEBIAN .
(
    cd "$DEBTMP"
    ar rcs "$DIST/voice-ptt_${VERSION}_${DEB_ARCH}.deb" debian-binary control.tar.gz data.tar.xz
)
rm -rf "$DEBTMP" "$DEBROOT"

echo "==> rpm"
if command -v rpmbuild >/dev/null 2>&1; then
    TOP="$DIST/rpmbuild"
    mkdir -p "$TOP/BUILD" "$TOP/RPMS" "$TOP/SOURCES" "$TOP/SPECS" "$TOP/SRPMS" "$TOP/tmp"
    cp "$DIST/$NAME.tar.gz" "$TOP/SOURCES/"
    sed -e "s/@VERSION@/$VERSION/g" -e "s/@ARCH@/$ARCH/g" \
        packaging/rpm/voice-ptt.spec.in > "$TOP/SPECS/voice-ptt.spec"
    rpmbuild -bb \
        --define "_topdir $TOP" \
        --define "_tmppath $TOP/tmp" \
        --define "_rpmformat 4" \
        "$TOP/SPECS/voice-ptt.spec"
    find "$TOP/RPMS" -name '*.rpm' -exec cp {} "$DIST/" \;
else
    echo "rpmbuild не найден — .rpm пропущен" >&2
fi

echo "==> arch"
if command -v makepkg >/dev/null 2>&1; then
    "$ROOT/scripts/package-arch.sh"
else
    echo "makepkg не найден — .pkg.tar.xz пропущен" >&2
fi

echo
echo "==> checksums"
(
    cd "$DIST"
    find . -maxdepth 1 -type f \( -name '*.tar.gz' -o -name '*.tar.xz' -o -name '*.deb' -o -name '*.rpm' -o -name '*.pkg.tar.*' \) \
        -printf '%f\n' | sort | xargs sha256sum > SHA256SUMS
)

echo "готово:"
find "$DIST" -maxdepth 1 -type f \( -name '*.tar.gz' -o -name '*.tar.xz' -o -name '*.deb' -o -name '*.rpm' -o -name '*.pkg.tar.*' \) -exec ls -lh {} +

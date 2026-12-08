#!/bin/sh
set -eu

ROOT="$(cd "$(dirname "$0")/.." && pwd)"
cd "$ROOT"

VERSION="$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -n1)"
ARCH="$(uname -m)"
TARBALL="$ROOT/dist/voice-ptt-$VERSION-$ARCH.tar.gz"

if [ ! -f "$TARBALL" ]; then
    echo "нет $TARBALL — сначала запусти ./scripts/package.sh" >&2
    exit 1
fi

if ! command -v makepkg >/dev/null 2>&1; then
    echo "makepkg не найден — это скрипт для Arch Linux" >&2
    exit 1
fi

SHA256="$(sha256sum "$TARBALL" | cut -d' ' -f1)"
WORK="$ROOT/dist/arch"
rm -rf "$WORK"
mkdir -p "$WORK"
cp "$TARBALL" "$WORK/"
cp packaging/arch/voice-ptt.install "$WORK/"
sed -e "s/@VERSION@/$VERSION/g" \
    -e "s/@ARCH@/$ARCH/g" \
    -e "s/@SHA256@/$SHA256/g" \
    packaging/arch/PKGBUILD.in > "$WORK/PKGBUILD"

(
    cd "$WORK"
    PKGDEST="$ROOT/dist" SRCDEST="$WORK" makepkg -f --noconfirm --nodeps
)

echo
ls -lh "$ROOT/dist"/*.pkg.tar.*

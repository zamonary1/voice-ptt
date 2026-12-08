#!/bin/sh
set -eu

ROOT="$(cd "$(dirname "$0")/.." && pwd)"
cd "$ROOT"

if ! command -v cargo-zigbuild >/dev/null 2>&1; then
    echo "нужен cargo-zigbuild: cargo install cargo-zigbuild" >&2
    exit 1
fi
if ! command -v zig >/dev/null 2>&1; then
    echo "нужен zig в PATH" >&2
    exit 1
fi

LIBSTDCXX="$(cc -print-file-name=libstdc++.so.6)"
LIBGCC="$(cc -print-file-name=libgcc_s.so.1)"
export RUSTFLAGS="${RUSTFLAGS:-} -C link-arg=$LIBSTDCXX -C link-arg=$LIBGCC"

cargo zigbuild --release --target x86_64-unknown-linux-gnu.2.39
printf '\nпортативный бинарник: %s\n' \
    "$ROOT/target/x86_64-unknown-linux-gnu/release/voice-ptt"

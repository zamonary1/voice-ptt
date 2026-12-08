#!/bin/sh
set -eu

ROOT="$(cd "$(dirname "$0")/.." && pwd)"
cd "$ROOT"

cargo build --release "$@"
printf '\nбинарник: %s\n' "$ROOT/target/release/voice-ptt"

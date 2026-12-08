#!/bin/sh
set -eu

ROOT="$(cd "$(dirname "$0")" && pwd)"

if [ "${PREFIX:-}" = "" ]; then
    if [ "$(id -u)" -eq 0 ]; then
        PREFIX=/usr/local
    else
        PREFIX="$HOME/.local"
    fi
fi

BIN="$ROOT/target/release/voice-ptt"
[ -f "$BIN" ] || BIN="$ROOT/voice-ptt"
if [ ! -f "$BIN" ]; then
    echo "нет бинарника: сначала собери проект (cargo build --release)" >&2
    exit 1
fi

ASSET="$ROOT/assets/gigaam_v4_conv.onnx"
[ -f "$ASSET" ] || ASSET="$ROOT/share/voice-ptt/gigaam_v4_conv.onnx"
if [ ! -f "$ASSET" ]; then
    echo "нет ассета gigaam_v4_conv.onnx" >&2
    exit 1
fi

install -Dm755 "$BIN" "$PREFIX/bin/voice-ptt"
install -Dm644 "$ASSET" "$PREFIX/share/voice-ptt/gigaam_v4_conv.onnx"

DESKTOP="$ROOT/packaging/voice-ptt.desktop"
[ -f "$DESKTOP" ] || DESKTOP="$ROOT/share/applications/voice-ptt.desktop"
if [ -f "$DESKTOP" ]; then
    install -Dm644 "$DESKTOP" "$PREFIX/share/applications/voice-ptt.desktop"
fi

if [ -f "$ROOT/README.md" ]; then
    install -Dm644 "$ROOT/README.md" "$PREFIX/share/doc/voice-ptt/README.md"
fi
if [ -f "$ROOT/LICENSE" ]; then
    install -Dm644 "$ROOT/LICENSE" "$PREFIX/share/doc/voice-ptt/LICENSE"
fi

echo "voice-ptt установлен в $PREFIX"

RULE="$ROOT/packaging/70-voice-ptt.rules"
if [ -f "$RULE" ]; then
    if [ "$(id -u)" -eq 0 ]; then
        install -m644 "$RULE" /etc/udev/rules.d/70-voice-ptt.rules
        udevadm control --reload
        udevadm trigger --subsystem-match=input
        echo "udev-правило установлено"
    else
        echo "осталось выдать доступ к устройствам ввода:"
        echo "  sudo install -m644 $RULE /etc/udev/rules.d/"
        echo "  sudo udevadm control --reload && sudo udevadm trigger --subsystem-match=input"
    fi
fi

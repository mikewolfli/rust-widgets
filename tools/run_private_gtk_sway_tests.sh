#!/usr/bin/env bash
# SPDX-FileCopyrightText: Copyright (c) 2026 Mike Li/Mikewolfli/Wei Li(mikewolfli@163.com)
# SPDX-License-Identifier: MIT

# Run one command with a private headless compositor and non-activating D-Bus.
# RW_SWAY_ROOT names the extracted package's root (containing usr/bin/sway).
set -euo pipefail
ulimit -c 0

if [ "$#" -eq 0 ]; then
    echo "usage: RW_SWAY_ROOT=... bash $0 COMMAND [ARGS...]" >&2
    exit 2
fi

ROOT=$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")/.." && pwd)
SWAY="${RW_SWAY_ROOT:?set RW_SWAY_ROOT to the extracted Sway package root}/usr/bin/sway"
export RW_SWAYMSG="$RW_SWAY_ROOT/usr/bin/swaymsg"
export RW_WTYPE="${RW_WTYPE:-$RW_SWAY_ROOT/usr/bin/wtype}"
for executable in "$SWAY" "$RW_SWAYMSG" "$RW_WTYPE"; do
    if [ ! -x "$executable" ]; then
        echo "not executable: $executable" >&2
        exit 2
    fi
done

RUN="$ROOT/src/platform/linux/.g$$"
mkdir -m 700 -- "$RUN"
bus_pid= sway_pid= keyboard_pid= fcitx_pid=
cleanup() {
    local pid
    for pid in "$fcitx_pid" "$keyboard_pid" "$sway_pid" "$bus_pid"; do
        if [ -n "$pid" ]; then
            kill "$pid" 2>/dev/null || true
            wait "$pid" 2>/dev/null || true
        fi
    done
    rm -rf -- "$RUN"
}
trap cleanup EXIT
trap 'exit 130' INT
trap 'exit 143' TERM

export RUSTUP_HOME="${RUSTUP_HOME:-$HOME/.rustup}"
export CARGO_HOME="${CARGO_HOME:-$HOME/.cargo}"
export XDG_RUNTIME_DIR="$RUN" XDG_CONFIG_HOME="$RUN/config" XDG_DATA_HOME="$RUN/data"
export XDG_CACHE_HOME="$RUN/cache" HOME="$RUN/home"
mkdir -m 700 -- "$XDG_CONFIG_HOME" "$XDG_DATA_HOME" "$XDG_CACHE_HOME" "$HOME"
export XDG_CURRENT_DESKTOP=sway WLR_BACKENDS=headless WLR_RENDERER=pixman
export WLR_LIBINPUT_NO_DEVICES=1 GDK_BACKEND=wayland GTK_IM_MODULE=gtk-im-context-simple
export NO_AT_BRIDGE=1
unset DISPLAY WAYLAND_SOCKET WAYLAND_DISPLAY SWAYSOCK DBUS_STARTER_ADDRESS DBUS_STARTER_BUS_TYPE
export DBUS_SESSION_BUS_ADDRESS="unix:path=$RUN/bus"
dbus-daemon --nofork --config-file="$ROOT/tests/fixtures/private-dbus.conf" \
    --address="$DBUS_SESSION_BUS_ADDRESS" >"$RUN/dbus.log" 2>&1 &
bus_pid=$!
for unused in $(seq 1 100); do
    if [ -S "$RUN/bus" ]; then break; fi
    if ! kill -0 "$bus_pid" 2>/dev/null; then cat "$RUN/dbus.log"; exit 1; fi
    sleep .05
done
if [ ! -S "$RUN/bus" ]; then cat "$RUN/dbus.log"; exit 1; fi

printf '%s\n' 'xwayland disable' 'output HEADLESS-1 resolution 1024x768' \
    'seat seat0 fallback true' 'default_border none' >"$RUN/sway.conf"
"$SWAY" --unsupported-gpu -c "$RUN/sway.conf" >"$RUN/sway.log" 2>&1 &
sway_pid=$!
for unused in $(seq 1 100); do
    socket=$(find "$RUN" -maxdepth 1 -type s -name 'wayland-*' -printf '%f\n' | head -1)
    ipc=$(find "$RUN" -maxdepth 1 -type s -name 'sway-ipc*.sock' -print -quit)
    if [ -n "$socket" ] && [ -n "$ipc" ]; then break; fi
    if ! kill -0 "$sway_pid" 2>/dev/null; then cat "$RUN/sway.log"; exit 1; fi
    sleep .05
done
export WAYLAND_DISPLAY="${socket:?Sway did not create its Wayland socket}"
export SWAYSOCK="${ipc:?Sway did not create its IPC socket}"

if [ "${RW_TEST_FCITX5:-0}" = 1 ]; then
    export GTK_IM_MODULE=fcitx
    mkdir -p -- "$XDG_CONFIG_HOME/fcitx5"
    printf '%s\n' '[Groups/0]' 'Name=Default' 'Default Layout=us' 'DefaultIM=pinyin' \
        '[Groups/0/Items/0]' 'Name=keyboard-us' '[Groups/0/Items/1]' 'Name=pinyin' \
        '[GroupOrder]' '0=Default' >"$XDG_CONFIG_HOME/fcitx5/profile"
    fcitx5 -D >"$RUN/fcitx.log" 2>&1 &
    fcitx_pid=$!
    fcitx_ready=0
    for unused in $(seq 1 100); do
        if fcitx5-remote --check >/dev/null 2>&1; then
            fcitx_ready=1
            break
        fi
        if ! kill -0 "$fcitx_pid" 2>/dev/null; then cat "$RUN/fcitx.log"; exit 1; fi
        sleep .05
    done
    if [ "$fcitx_ready" -ne 1 ]; then cat "$RUN/fcitx.log"; exit 1; fi
fi

if [ "${RW_TEST_KEYBOARD:-0}" = 1 ]; then
    "$RW_WTYPE" -s 60000000 >"$RUN/keyboard.log" 2>&1 &
    keyboard_pid=$!
    keyboard_ready=0
    for unused in $(seq 1 100); do
        if "$RW_SWAYMSG" -t get_inputs | grep -q wlr_virtual_keyboard_v1; then
            keyboard_ready=1
            break
        fi
        if ! kill -0 "$keyboard_pid" 2>/dev/null; then cat "$RUN/keyboard.log"; exit 1; fi
        sleep .05
    done
    if [ "$keyboard_ready" -ne 1 ]; then cat "$RUN/keyboard.log"; exit 1; fi
fi

"$RW_SWAYMSG" -t get_seats
cd -- "$ROOT"
set +e
"$@"
result=$?
set -e
"$RW_SWAYMSG" -t get_inputs || true
if [ "$result" -ne 0 ]; then
    cat "$RUN/sway.log" "$RUN/dbus.log"
    if [ -n "$fcitx_pid" ]; then cat "$RUN/fcitx.log"; fi
fi
exit "$result"

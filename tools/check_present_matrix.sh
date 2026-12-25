#!/usr/bin/env bash
# SPDX-FileCopyrightText: Copyright (c) 2026 Mike Li/Mikewolfli/Wei Li(mikewolfli@163.com)
# SPDX-License-Identifier: MIT
#
# ============================================================================
# check_present_matrix.sh — which platforms can actually present, and which cannot
# ============================================================================
# The gate behind BLUE29 §7.5. It probes each platform *before* attempting anything and prints one
# verdict per platform:
#
#   RUN                     a presentation probe actually ran on this host
#   NOT-RUN                 a target is available but no probe is wired for it
#   SKIP(host-limited)      the platform is not runnable here; the reason names what is missing
#   FAIL                    the probe ran and an invariant did not hold
#
# Naming the reason is the point (principle #103): "Android: no adb device" is a fact a reader can
# act on, while a timeout after 15 minutes is indistinguishable from a broken library.
#
# # What runs today, on this host
#
#   macOS      RUN   — a real AppKit window; `tools/run_present_macos.sh` does the work
#   Android    probe `adb devices` for availability only; presentation is not run
#   OpenHarmony probe `hdc list targets` for availability only; presentation is not run
#   Windows    SKIP(host-limited) — cross-compiled only; no Windows/Wine GPU surface here
#   Linux/wasm/iOS  SKIP(host-limited) — named exclusions in the plan (§7.3)
#
# Exit status: 0 when at least one presentation probe passed and none failed;
# 1 on a failure, 2 when no implemented probe can run here, 124 on timeout.
#
# ============================================================================

set -euo pipefail

# rw-gate-budget: 2400

ROOT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$ROOT_DIR"

# shellcheck source=tools/lib_timeout.sh
. "$ROOT_DIR/tools/lib_timeout.sh"
. "$ROOT_DIR/tools/lib_adb.sh"
. "$ROOT_DIR/tools/lib_hdc.sh"

BUDGET="${RW_GATE_TIMEOUT:-2400}"
FAILURES=0
TIMED_OUT=0
PASSED=0

report() { printf '  %-30s %s\n' "$1" "$2"; }

echo "--- [1/4] macOS (real window) ---"
if [[ "$(uname -s)" == "Darwin" ]]; then
    set +e
    rw_run_bounded "$BUDGET" bash tools/run_present_macos.sh
    STATUS=$?
    set -e
    case "$STATUS" in
        0) PASSED=$((PASSED + 1)); report "macOS" "RUN  PASS" ;;
        2) report "macOS" "SKIP(host-limited) no presentable window on this session" ;;
        124) TIMED_OUT=$((TIMED_OUT + 1)); report "macOS" "TIMEOUT (result unknown)" ;;
        *)
            report "macOS" "RUN  FAIL (exit $STATUS)"
            FAILURES=$((FAILURES + 1))
            ;;
    esac
else
    report "macOS" "SKIP(host-limited) this host is $(uname -s)"
fi

echo "--- [2/4] Android (arm64 emulator) ---"
ADB="${ANDROID_SDK_ROOT:-$HOME/Android/Sdk}/platform-tools/adb"
if [[ ! -x "$ADB" && -z "${ANDROID_SDK_ROOT:-}" && -x "$HOME/Library/Android/sdk/platform-tools/adb" ]]; then
    ADB="$HOME/Library/Android/sdk/platform-tools/adb"
fi
if [[ -x "$ADB" ]]; then
    if ADB_OUTPUT="$(rw_run_bounded 60 "$ADB" devices)"; then
        :
    else
        STATUS=$?
        if [[ "$STATUS" -eq 124 ]]; then
            echo "TIMEOUT: adb device query exceeded 60s" >&2
            if [[ "$FAILURES" -gt 0 ]]; then
                exit 1
            fi
            exit 124
        fi
        echo "FAIL: adb device query exited $STATUS" >&2
        exit 1
    fi
    if DEVICE_LIST="$(printf '%s\n' "$ADB_OUTPUT" | rw_parse_adb_devices)"; then
        :
    else
        echo "FAIL: unrecognized adb devices output" >&2
        exit 1
    fi
    DEVICES="$(printf '%s\n' "$DEVICE_LIST" | awk 'NF {count++} END {print count+0}')"
    if [[ "$DEVICES" -gt 0 ]]; then
        report "Android" "NOT-RUN (available device(s): $DEVICES; no presentation probe wired)"
    else
        report "Android" "SKIP(host-limited) adb is installed but no device/emulator is attached"
    fi
else
    report "Android" "SKIP(host-limited) adb not found at $ADB"
fi

echo "--- [3/4] OpenHarmony (XComponent) ---"
HDC="$HOME/Library/OpenHarmony/Sdk/18/toolchains/hdc"
if [[ ! -x "$HDC" ]] && command -v hdc >/dev/null 2>&1; then
    HDC="$(command -v hdc)"
fi
if [[ -x "$HDC" ]]; then
    if HDC_OUTPUT="$(rw_run_bounded 60 "$HDC" list targets)"; then
        :
    else
        STATUS=$?
        if [[ "$STATUS" -eq 124 ]]; then
            echo "TIMEOUT: hdc target query exceeded 60s" >&2
            if [[ "$FAILURES" -gt 0 ]]; then
                exit 1
            fi
            exit 124
        fi
        echo "FAIL: hdc target query exited $STATUS" >&2
        exit 1
    fi
    if HDC_TARGETS="$(printf '%s\n' "$HDC_OUTPUT" | rw_parse_hdc_targets)"; then
        :
    else
        echo "FAIL: unrecognized hdc target output" >&2
        exit 1
    fi
    TARGETS="$(printf '%s\n' "$HDC_TARGETS" | awk 'NF {count++} END {print count+0}')"
    if [[ "${TARGETS:-0}" -gt 0 ]]; then
        report "OpenHarmony" "NOT-RUN (available target(s): $TARGETS; no presentation probe wired)"
    else
        report "OpenHarmony" "SKIP(host-limited) hdc reports no target"
    fi
else
    report "OpenHarmony" "SKIP(host-limited) hdc not found at $HDC"
fi

echo "--- [4/4] Windows and the named exclusions ---"
report "Windows" "SKIP(host-limited) cross-compiled only; no Windows/Wine GPU surface on this host"
report "Linux/Wayland" "SKIP(host-limited) named exclusion (plan §7.3): needs rwh + surface wiring"
report "wasm / iOS" "SKIP(host-limited) named exclusions (plan §7.3)"

echo
if [[ "$FAILURES" -gt 0 ]]; then
    echo "check_present_matrix: FAIL ($FAILURES platform(s))"
    exit 1
fi
if [[ "$TIMED_OUT" -gt 0 ]]; then
    echo "check_present_matrix: TIMEOUT (result unknown)" >&2
    exit 124
fi
if [[ "$PASSED" -eq 0 ]]; then
    echo "unsupported host: no implemented presentation probe ran on this host" >&2
    echo "  run on macOS with a presentable AppKit session: bash tools/check_present_matrix.sh" >&2
    exit 2
fi
echo "partial-skip: other platform presentation probes did not run"
echo "check_present_matrix: PASS for the executed presentation probe(s)"

#!/usr/bin/env bash
# SPDX-FileCopyrightText: Copyright (c) 2026 Mike Li/Mikewolfli/Wei Li(mikewolfli@163.com)
# SPDX-License-Identifier: MIT
#
# ============================================================================
# run_present_macos.sh — the real-window presentation probe (BLUE29 §7 / B29.13)
# ============================================================================
# Runs `examples/present_smoke` on **both** macOS canvas backends. The probe presents a known
# frame into a real AppKit window, reads the presented pixels back and asserts byte equality, then
# exercises the damaged-band path, a resize, 300 steady frames, the per-window capability question,
# and — through `WindowHandle::set_frame_presentation` — whether the canvas itself consumes the
# intent.
#
# The probe's own exit codes are the verdict:
#   0 = every invariant held                     -> PASS
#   1 = an invariant did not hold                -> FAIL
#   3 = this host/window cannot present          -> SKIP(host-limited)
#
# The canvas half is reported separately by the probe: a backend whose canvas does not consume the
# intent yet prints `SKIP(wiring)` and still exits 0 when the presenter half passed. That is the
# distinction the plan asks for — a missing wiring is a named absence, not a failure of the target.
#
# # Why this is a script and not a unit test
#
# The window is AppKit's, and `cargo test` runs tests on worker threads while AppKit is
# main-thread-only. The probe therefore runs as a binary with a real run loop and drives the same
# public API a host would.
#
# # Bounds
#
# Every cargo invocation goes through `rw_run_bounded` (principle #58) and the budget is declared
# for the runner (principle #104). No second, looser `timeout` is wrapped around them.
#
# Exit status: 0 when at least one backend passes and none fail, 1 on a
# failure, 2 when neither backend can run, 124 on a timeout.
# ============================================================================

set -euo pipefail

# rw-gate-budget: 2400

ROOT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$ROOT_DIR"

# shellcheck source=tools/lib_timeout.sh
. "$ROOT_DIR/tools/lib_timeout.sh"
. "$ROOT_DIR/tools/lib_cargo_cache.sh"

if [[ "$(uname -s)" != "Darwin" ]]; then
    echo "run_present_macos: unsupported host '$(uname -s)' (a real AppKit session is required)" >&2
    exit 2
fi

BUDGET="${RW_GATE_TIMEOUT:-2400}"
FEATURES="desktop,gpu,raw-window-handle"
FEATURES_OBJC2="desktop,macos,gpu,raw-window-handle"
FAILURES=0
TIMED_OUT=0
PASSED=0
SKIPPED=0

# A display that is asleep makes the window server report every window as occluded, and no frame
# can be acquired. Waking it is a *host* action, not a library one: `caffeinate -u` asserts user
# activity for a bounded window. The window is 180 s because the probe deliberately idles for 60 s
# and a display that sleeps during that wait makes the *next* acquire legitimately `occluded`. Best effort — when it is unavailable, or the window stays
# occluded, the probe reports `SKIP(host-limited)` with that exact reason instead of a failure.
WAKE_PID=""

# Starts `caffeinate` in the background for the duration of the probe. The earlier version ran
# `caffeinate -u -t 180` **in the foreground**, which blocked for the full 180 seconds on every
# backend (360 s per gate) before the probe even started — the probe itself is what needs the
# display awake, so the keeper runs alongside it and is stopped right after.
wake_display() {
    if command -v caffeinate >/dev/null 2>&1; then
        caffeinate -u -t 180 >/dev/null 2>&1 &
        WAKE_PID=$!
    fi
}

stop_wake() {
    if [[ -n "${WAKE_PID:-}" ]]; then
        kill "$WAKE_PID" 2>/dev/null || true
        wait "$WAKE_PID" 2>/dev/null || true
        WAKE_PID=""
    fi
}

run_probe() {
    local label="$1"
    local features="$2"
    local status
    local probe_log
    echo "--- $label"
    wake_display
    probe_log="$(mktemp)"
    set +e
    rw_run_bounded "$BUDGET" cargo run -q --no-default-features --features "$features" \
        --example present_smoke 2>&1 | tee "$probe_log"
    status=$?
    set -e
    stop_wake
    case "$status" in
        0)
            if grep -Fxq 'present_smoke: PASS' "$probe_log" &&
               ! grep -Fq 'present_smoke: FAIL' "$probe_log"; then
                PASSED=$((PASSED + 1))
                echo "    $label: PASS"
            else
                FAILURES=$((FAILURES + 1))
                echo "    $label: FAIL (probe result missing PASS or contains FAIL)" >&2
            fi
            if grep -Eq 'SKIP\((wiring|host-limited)\)' "$probe_log"; then
                echo "partial-skip: $label reported skipped presentation checks"
            fi
            ;;
        3) SKIPPED=$((SKIPPED + 1)); echo "    $label: SKIP(host-limited)" ;;
        124) TIMED_OUT=$((TIMED_OUT + 1)); echo "    $label: TIMEOUT (result unknown)" >&2 ;;
        *)
            echo "    $label: FAIL (exit $status)" >&2
            FAILURES=$((FAILURES + 1))
            ;;
    esac
    rm -f "$probe_log"
}

echo "[1/3] building the presentation probe (cocoa canvas)"
rw_cargo_cached "$BUDGET" build -q --no-default-features --features "$FEATURES" \
    --example present_smoke

echo "[2/3] cocoa canvas: presenter + pixel equality + wired intent"
run_probe "cocoa" "$FEATURES"

echo "[3/3] objc2 canvas: presenter + pixel equality (wiring reported by the probe)"
rw_cargo_cached "$BUDGET" build -q --no-default-features --features "$FEATURES_OBJC2" \
    --example present_smoke
run_probe "objc2" "$FEATURES_OBJC2"

if [[ "$FAILURES" -ne 0 ]]; then
    echo "run_present_macos: FAIL" >&2
    exit 1
fi
if [[ "$TIMED_OUT" -ne 0 ]]; then
    echo "run_present_macos: TIMEOUT (result unknown)" >&2
    exit 124
fi
if [[ "$PASSED" -eq 0 ]]; then
    echo "unsupported host: neither macOS backend could present in this session" >&2
    exit 2
fi
if [[ "$SKIPPED" -ne 0 ]]; then
    echo "partial-skip: $SKIPPED macOS backend(s) could not present"
fi
echo "run_present_macos: PASS ($PASSED backend(s) presented)"
exit 0

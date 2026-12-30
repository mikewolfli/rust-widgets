#!/usr/bin/env bash
# SPDX-FileCopyrightText: Copyright (c) 2026 Mike Li/Mikewolfli/Wei Li(mikewolfli@163.com)
# SPDX-License-Identifier: MIT
#
# ============================================================================
# check_macos_canvas_lifecycle.sh — PF-X03 / PF-X06 evidence on a real AppKit canvas
# ============================================================================
# The rules this guards:
#
#   * PF-X03 — mounting a surface and unmounting it must leave **nothing** behind: the backend
#     stops answering for the id (a second unmount is refused), and the next mount of the same id
#     still works. That per-id record was the half of the defect that leaked one bookkeeping entry
#     per mount, forever.
#   * PF-X06 — a same-size repaint must reuse the cached `CGBitmapContext`, a size change must
#     rebuild it, and the blit must premultiply translucent pixels while copying opaque rows
#     verbatim.
#   * Mounted Cocoa and objc2 canvases expose the expected accessibility role and label, and
#     unregister their native handle when the surface is detached.
#   * Programmatically injected window triggers retain FIFO order and are purged on destruction.
#   * A programmatic AppKit content-size change reaches the control backend's resize queue.
#   * Cross-thread host-window resize routing reaches the owning control queue and is purged on destroy.
#
# # Why this is a gate and not a unit test
#
# The lifecycle half needs a real AppKit window, and `cargo test` runs its tests on worker threads
# while AppKit is main-thread-only. The cache half *is* a unit test (no window needed); both are
# driven from here so one command answers "is the macOS canvas still correct".
#
# # Why resident memory is not asserted
#
# Measured on macOS 15 with this crate's bookkeeping entirely disabled (no association, no redraw
# note, no platform state, no handle table): a bare `alloc`/`addSubview:`/`removeFromSuperview`/
# `release` cycle over the same window still grows peak RSS by ~4 KB per cycle. So an RSS
# assertion would fail a *correct* build (principle #103's "a host limitation must be reported,
# not turned into a false verdict"). The probe prints the number as `note …`; the gate asserts the
# object-level invariants instead.
#
# # Host gating
#
# macOS only. Off it this exits 2 with `unsupported host (…)`, so a Linux CI run cannot look like
# Apple coverage.
#
# Exit 0 = every invariant held. Exit 1 = a finding. Exit 2 = unsupported host.
# ============================================================================

set -euo pipefail

ROOT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$ROOT_DIR"

# shellcheck source=tools/lib_timeout.sh
. "$ROOT_DIR/tools/lib_timeout.sh"
. "$ROOT_DIR/tools/lib_test_probe.sh"

if [[ "$(uname -s)" != "Darwin" ]]; then
    echo "check_macos_canvas_lifecycle: unsupported host '$(uname -s)' (a real AppKit session is required)" >&2
    exit 2
fi

# Five bounded cargo invocations: a lib-test build plus four example builds+runs. 900 s is the
# floor the runner uses; a cold tree is still well inside it.
BUDGET="${RW_GATE_TIMEOUT:-900}"

echo "[1/5] bitmap-context reuse, resize rebuild and blit arithmetic (no window needed)"
rw_run_test_probe_regex "$BUDGET" 'test result: ok[.] [1-9][0-9]* passed; 0 failed; 0 ignored' \
    "${CARGO:-cargo}" test -q --lib --features macos -- canvas_bitmap_cache_tests

echo "[2/5] cocoa-legacy surface lifecycle (2000 distinct + 200 reused ids)"
rw_run_test_probe_regex "$BUDGET" $'^macos_canvas_lifecycle_probe: backend=cocoa$\n^macos_canvas_lifecycle_probe: PASS cycles=2000 reuse_cycles=200$' \
    "${CARGO:-cargo}" run -q --no-default-features --features desktop \
    --example macos_canvas_lifecycle_probe

echo "[3/5] objc2 surface lifecycle (2000 distinct + 200 reused ids)"
rw_run_test_probe_regex "$BUDGET" $'^macos_canvas_lifecycle_probe: backend=macos-objc2-preview$\n^macos_canvas_lifecycle_probe: PASS cycles=2000 reuse_cycles=200$' \
    "${CARGO:-cargo}" run -q --no-default-features --features desktop,macos \
    --example macos_canvas_lifecycle_probe

echo "[4/5] cocoa-legacy mounted canvas accessibility"
RW_GUI_PROBE_OK=1 rw_run_test_probe_regex "$BUDGET" '^macos_accessibility_probe: PASS backend=cocoa$' \
    "${CARGO:-cargo}" run -q --no-default-features --features desktop,raw-window-handle \
    --example macos_accessibility_probe

echo "[5/5] objc2 mounted canvas accessibility"
RW_GUI_PROBE_OK=1 rw_run_test_probe_regex "$BUDGET" '^macos_accessibility_probe: PASS backend=macos-objc2-preview$' \
    "${CARGO:-cargo}" run -q --no-default-features --features desktop,macos,raw-window-handle \
    --example macos_accessibility_probe

echo "check_macos_canvas_lifecycle: OK"

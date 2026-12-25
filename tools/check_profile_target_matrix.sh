#!/usr/bin/env bash
# SPDX-FileCopyrightText: Copyright (c) 2026 Mike Li/Mikewolfli/Wei Li(mikewolfli@163.com)
# SPDX-License-Identifier: MIT
#
# check_profile_target_matrix.sh — BLUE28 B28.37.
#
# `default = ["desktop"]` means `cargo check --features embedded` mixes two mutually exclusive
# profiles and reports a configuration no host can run (principle #48). This gate always passes
# `--no-default-features`, and it records each cell's expectation instead of treating an
# intentionally unsupported combination as a failure.
#
# Usage:
#   bash tools/check_profile_target_matrix.sh              # host profiles + every installed cross cell
#   bash tools/check_profile_target_matrix.sh --host-only  # host profiles only (fast, no cross coverage)
#
# # Why cross cells run by default
#
# They used to require `--cross`, and `run_all_gates.sh` invokes this gate bare. That made the
# whole cross half dead in every run: the PL2-01 Wayland focus wiring (`window_id_for_surface`)
# shipped with `use wayland_client::Proxy` missing, and neither the suite nor any host-profile
# check could see it — the code is `cfg(all(feature = "wayland-native", unix_desktop))`, so it is
# compiled out on macOS. The first run of this gate's linux cell after the default changed caught
# it. A cell whose target is not installed still SKIPs, so the default costs nothing on a host
# that cannot cross-compile; `--host-only` exists for a genuinely time-boxed run.
#
# rw-gate-budget: 2400

set -u
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
. "$ROOT/tools/lib_timeout.sh"
. "$ROOT/tools/lib_cargo_cache.sh"
cd "$ROOT" || exit 1

if HOST_INFO="$(rw_run_bounded 120 rustc -vV)"; then
    HOST_TARGET="$(printf '%s\n' "$HOST_INFO" | sed -n 's/^host: //p')"
    if [ -z "$HOST_TARGET" ]; then
        echo "FAIL: rustc did not report a host target" >&2
        exit 1
    fi
else
    status=$?
    if [ "$status" -eq 124 ]; then
        echo "TIMEOUT querying rustc after 120s; result unknown" >&2
        exit 124
    fi
    echo "FAIL: cannot query rustc host target" >&2
    exit 1
fi
if INSTALLED="$(rw_run_bounded 120 rustup target list --installed)"; then
    :
else
    status=$?
    if [ "$status" -eq 124 ]; then
        echo "TIMEOUT querying installed Rust targets after 120s; result unknown" >&2
        exit 124
    fi
    echo "FAIL: cannot query installed Rust targets" >&2
    exit 1
fi
PROFILES=(desktop tablet mobile mini embedded)
FAIL=0
RUN=0
SKIP=0

# Whether rustup has rust-std for `$1`.
#
# Probe once for the matrix, then test the captured output without a SIGPIPE-prone pipeline.
target_installed() {
    grep -Fxq "$1" <<< "$INSTALLED"
}

run_cell() {
    local label="$1" target="$2" features="$3" expectation="$4"
    if ! target_installed "$target"; then
        echo "SKIP(host-limited) $label: target $target is not installed; run rustup target add $target"
        SKIP=$((SKIP + 1))
        return
    fi
    RUN=$((RUN + 1))
    echo "RUN  $label ($expectation)"
    if rw_cargo_cached 900 check --target "$target" --no-default-features --features "$features"; then
        if [ "$target" = "$HOST_TARGET" ]; then
            echo "PASS $label (host check)"
        else
            echo "PASS(cross) $label"
        fi
    else
        status=$?
        if [ "$status" -eq 124 ]; then
            echo "TIMEOUT $label after 900s; result unknown"
            exit 124
        fi
        echo "FAIL $label (exit $status)"
        FAIL=$((FAIL + 1))
    fi
}

for profile in "${PROFILES[@]}"; do
    run_cell "$profile@$HOST_TARGET" "$HOST_TARGET" "$profile" "compiles"
done

# B32-S3-10 / F-08: the registry-less unstripped class — `widgets_unstripped` with no device
# profile (`full_widgets` off), so `WidgetKind` is complete, the capability registry is absent
# and `canonical_name_for_kind` is the only name source. No cell above covers it: every host
# profile sets a device profile, and the cross cells that name a backend also name `mobile`.
# It drifted exactly because nothing looked at it — `color_history` called a `full_widgets`-only
# helper, so the whole class stopped compiling, and the name table's wildcard arm left two
# hundred shipped kinds unnameable (and therefore unthemed). `android` alone is that class.
run_cell "registryless@$HOST_TARGET" "$HOST_TARGET" "android" "compiles the registry-less unstripped profile"

if [ "${1:-}" != "--host-only" ]; then
    # Representative cross cells. Each one is a target the plan names; a missing target is a
    # host limitation, reported as SKIP rather than a failure (principle #103).
    run_cell "desktop@windows" "x86_64-pc-windows-msvc" "windows,controls-custom,controls-native" "compiles (no audio C dep)"
    # Upstream feedback `feedback-20261029.md` §2: the sized profiles use the **core** prelude, which
    # has no `ToOwned`; a `&'static str` that leaned on std's prelude compiled everywhere except a
    # Windows target, because no gate exercised `embedded` on Windows. Both sized profiles are cells
    # here so the class, not the one line, is covered.
    run_cell "embedded@windows" "x86_64-pc-windows-msvc" "embedded" "compiles the sized profile on Windows (core prelude)"
    run_cell "mini@windows" "x86_64-pc-windows-msvc" "mini" "compiles the smallest profile on Windows (core prelude)"
    # Upstream feedback `feedback-20261103.md` RW-101: `WM_ACTIVATE` lives in the
    # `widgets_unstripped` half of the Windows backend, and neither cell above compiles that half —
    # the stripped profiles do not, and the `desktop@windows` cell's feature list names no device
    # profile. A `u16`/`u32` mismatch in `(wparam & 0xFFFF) as u32 != WA_INACTIVE` therefore
    # survived every Windows cell here. `tablet` is a non-stripped profile that adds nothing a
    # cross-target check cannot compile, so it is the smallest net for the unstripped branches.
    # (This comment used to say the full `desktop` profile needs `minimp3-sys`, whose headers only
    # `cargo xwin` supplies. It does not: `cargo tree --no-default-features --features desktop -e
    # normal` contains no `minimp3` — `audio` is the only feature that enables `minimp3_fixed`.)
    run_cell "tablet@windows" "x86_64-pc-windows-msvc" "tablet" "compiles the unstripped widget tree on Windows"
    run_cell "desktop@linux-gnu" "x86_64-unknown-linux-gnu" "wayland-native" "compiles the Wayland path"
    run_cell "ios@ios" "aarch64-apple-ios" "ios-uikit-ffi,mobile,controls-custom,controls-native,serde,serde_json" "compiles the UIKit path"
    run_cell "android@android" "x86_64-linux-android" "android-jni,jni,mobile,controls-custom,controls-native,serde,serde_json" "compiles the JNI path"
    run_cell "harmony-preview@android" "x86_64-linux-android" "android,harmony" "compiles the Android backend with Harmony preview enabled"
    run_cell "harmony@ohos" "aarch64-unknown-linux-ohos" "harmony" "type-checks the OhOS path (no link)"
    run_cell "wasm@wasm" "wasm32-unknown-unknown" "wasm" "compiles the browser path"
    run_cell "harmony-preview@wasm" "wasm32-unknown-unknown" "wasm,harmony" "compiles the Harmony preview on wasm32"
fi

echo "matrix: ran $RUN cell(s), skipped $SKIP"
if [ "$RUN" -eq 0 ]; then
    # W8-17: a matrix where no cell could run is a host limitation, not a pass.
    echo "unsupported host (no matrix cell could run on this host)"
    exit 2
fi
if [ "$SKIP" -gt 0 ]; then
    echo "partial-skip: $SKIP cell(s) (missing cross targets; see the SKIP rows above)"
fi
if [ "$FAIL" -ne 0 ]; then
    echo "RESULT: FAIL ($FAIL cell(s))"
    exit 1
fi
echo "RESULT: PASS"

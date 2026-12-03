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

HOST_TARGET="$(rw_run_bounded 120 rustc -vV | sed -n 's/^host: //p')"
PROFILES=(desktop tablet mobile mini embedded)
FAIL=0
RUN=0
SKIP=0

# Whether rustup has rust-std for `$1`.
#
# Bounded (a cold rustup directory can block) and read-then-test: under `pipefail`,
# `rustup … | grep -q` reports "not installed" for a target that IS installed when
# `grep`'s early exit kills `rustup` with SIGPIPE — which would turn a covered cell into
# a silent SKIP, the one outcome a matrix gate must never fake.
target_installed() {
    local installed
    installed="$(rw_run_bounded 120 rustup target list --installed 2>/dev/null || true)"
    printf '%s\n' "$installed" | grep -qx "$1"
}

run_cell() {
    local label="$1" target="$2" features="$3" expectation="$4"
    if ! target_installed "$target"; then
        echo "SKIP $label: target $target is not installed"
        SKIP=$((SKIP + 1))
        return
    fi
    RUN=$((RUN + 1))
    echo "RUN  $label ($expectation)"
    if rw_cargo_cached 900 check --target "$target" --no-default-features --features "$features"; then
        echo "PASS $label"
    else
        echo "FAIL $label (exit $?)"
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
    run_cell "harmony@ohos" "aarch64-unknown-linux-ohos" "harmony" "compiles the OhOS path (link-level)"
    run_cell "wasm@wasm" "wasm32-unknown-unknown" "wasm" "compiles the browser path"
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

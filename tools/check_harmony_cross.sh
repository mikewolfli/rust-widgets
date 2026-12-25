#!/usr/bin/env bash
# SPDX-FileCopyrightText: Copyright (c) 2026 Mike Li/Mikewolfli/Wei Li(mikewolfli@163.com)
# SPDX-License-Identifier: MIT
#
# HarmonyOS (OpenHarmony) cross-target gate.
#
# Verifies two things that are easy to get wrong and impossible to notice on a
# host build:
#   1. how the OpenHarmony targets identify themselves, and that the backend
#      selection follows it;
#   2. that they actually **link**, using the toolchain's own sysroot.
#
# On identification: `rustc --target <t> --print cfg` reports `target_os="linux"`
# and `target_env="ohos"` for **every** `*-unknown-linux-ohos` target. A backend
# selected with `cfg(target_os = "ohos")` therefore never matches. The historical
# spelling did exactly that and made the target fail with `cannot find value
# 'create_native_platform' in this scope` — not merely mis-selected, it did not
# build at all.
#
# On linking: `cargo check` does not link, and a plain `cargo build` with only
# `CARGO_TARGET_*_LINKER` set compiles C dependencies against the *host* headers.
# The SDK's sysroot must be supplied as explicit `--target`/`--sysroot` flags
# plus `-D__MUSL__`; `cargo ohos` computes exactly that set, which is why this
# gate drives it instead of hand-rolling the environment.
#
# Requires: the OpenHarmony SDK and `cargo-ohos`.
# Set OHOS_SDK_NATIVE to the SDK's `native` directory (that is the variable
# `cargo-ohos` itself reads). When the prerequisites are absent this gate reports
# HOST-GATED (exit 2) rather than passing vacuously: a green result must mean the
# checks really ran.
#
# Target coverage (all four triples rustc knows for OpenHarmony):
#   aarch64 / armv7 / x86_64  — built AND linked, artifacts arch-verified
#   loongarch64               — Tier 3 (no prebuilt rust-std) and the SDK ships
#                               no libc for it, so it cannot build; asserted.

set -euo pipefail

ROOT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$ROOT_DIR"

. "$ROOT_DIR/tools/lib_timeout.sh"
. "$ROOT_DIR/tools/lib_cargo_cache.sh"

# Cross-target work is the slowest thing here: three triples, each checked under
# several feature sets and then *built and linked* against the SDK sysroot. A
# wedged `cargo ohos` (a stuck NDK linker is the realistic case) would otherwise
# block the gate indefinitely with no output after its banner.
OHOS_CHECK_TIMEOUT=1800
OHOS_BUILD_TIMEOUT=2400

# Budget for the *probes* below (rustup / rustc / `cargo ohos --version`). They are
# seconds-scale when the toolchain is present, but each one can block: `rustup` on a cold
# toolchain directory, `rustc --print cfg` on a broken target spec, `cargo ohos` on the
# plugin's own discovery. Unbounded, one of those would take the gate with it and report
# nothing (principle #58).
HOST_PROBE_TIMEOUT=120

PRIMARY="aarch64-unknown-linux-ohos"
LINKABLE=(armv7-unknown-linux-ohos x86_64-unknown-linux-ohos)
BUILD_STD_ONLY="loongarch64-unknown-linux-ohos"
ALL_TARGETS=("$PRIMARY" "${LINKABLE[@]}" "$BUILD_STD_ONLY")

# `cargo ohos` reads OHOS_SDK_NATIVE; accept the older OHOS_SDK spelling too by
# deriving it, so an existing environment keeps working.
#
# Exported, not merely assigned. `cargo ohos` is a *child process*, so a shell-local
# variable is invisible to it: with only `OHOS_SDK` set, this script's own preflight
# check passed (it reads the variable in-process) and then step [2] failed with
# "Could not find the OpenHarmony native SDK" — the gate reporting an SDK problem that
# was really a missing `export` in the gate itself.
if [[ -z "${OHOS_SDK_NATIVE:-}" && -n "${OHOS_SDK:-}" && -d "${OHOS_SDK}/native" ]]; then
    OHOS_SDK_NATIVE="${OHOS_SDK}/native"
fi

# # Why `HOS_SDK_HOME` and the DevEco path are also accepted
#
# DevEco Studio exports `HOS_SDK_HOME` pointing at the SDK **root**, not
# `OHOS_SDK`/`OHOS_SDK_NATIVE` — so on a machine with a complete, working
# OpenHarmony toolchain this gate reported "OHOS_SDK_NATIVE is unset" and exited 2.
# That reads as "no SDK" when the SDK is present and the cross target links, which
# is the misreport the `export` fix above already had to correct once for a
# different variable name. The SDK root may also hold several API levels
# (`Sdk/18`, `Sdk/20`, …), so the newest one containing a `native/llvm` is chosen
# rather than assuming a single version.
#
# Only consulted when `OHOS_SDK_NATIVE` is genuinely unset, so an explicit setting
# always wins.
if [[ -z "${OHOS_SDK_NATIVE:-}" ]]; then
    for root in "${HOS_SDK_HOME:-}" "$HOME/Library/OpenHarmony/Sdk" \
                "$HOME/OpenHarmony/Sdk" /opt/OpenHarmony/Sdk \
                "${USERPROFILE:-}/AppData/Local/Huawei/Sdk" \
                "${USERPROFILE:-}/AppData/Local/OpenHarmony/Sdk" \
                /c/Tools/Huawei/SDK /c/Tools/OpenHarmony/Sdk; do
        [[ -n "$root" && -d "$root" ]] || continue
        # A root that *is* the native dir, or the newest API level inside it.
        if [[ -d "$root/native/llvm" ]]; then
            OHOS_SDK_NATIVE="$root/native"
            break
        fi
        candidate="$(find "$root" -maxdepth 2 -type d -name native 2>/dev/null | sort -V | tail -1)"
        if [[ -n "$candidate" && -d "$candidate/llvm" ]]; then
            OHOS_SDK_NATIVE="$candidate"
            break
        fi
    done
fi
export OHOS_SDK_NATIVE

if INSTALLED="$(rw_run_bounded "$HOST_PROBE_TIMEOUT" rustup target list --installed)"; then
    :
else
    status=$?
    if [[ "$status" -eq 124 ]]; then
        echo "TIMEOUT querying installed Rust targets after ${HOST_PROBE_TIMEOUT}s; result unknown" >&2
        exit 124
    fi
    echo "FAIL: cannot query installed Rust targets" >&2
    exit 1
fi

rustup_target_installed() {
    grep -Fxq "$1" <<< "$INSTALLED"
}

if ! rustup_target_installed "$PRIMARY"; then
    echo "unsupported host (rust target ${PRIMARY} is not installed)"
    echo "  install with: rustup target add ${PRIMARY}"
    exit 2
fi

if ! command -v cargo-ohos >/dev/null 2>&1; then
    echo "unsupported host (cargo-ohos is not installed)"
    echo "  install with: cargo install cargo-ohos"
    exit 2
fi

if rw_run_bounded "$HOST_PROBE_TIMEOUT" "$RW_CACHE_CARGO" ohos --version; then
    :
else
    status=$?
    if [[ "$status" -eq 124 ]]; then
        echo "TIMEOUT: cargo-ohos version probe exceeded ${HOST_PROBE_TIMEOUT}s" >&2
        exit 124
    fi
    echo "FAIL: cargo-ohos version probe exited $status" >&2
    exit 1
fi

if [[ -z "${OHOS_SDK_NATIVE:-}" || ! -d "${OHOS_SDK_NATIVE}/llvm/bin" ]]; then
    echo "unsupported host (OHOS_SDK_NATIVE is unset or does not point at an OpenHarmony SDK)"
    echo "  expected the SDK's 'native' directory, containing llvm/bin"
    echo "  (got '${OHOS_SDK_NATIVE:-<unset>}')"
    exit 2
fi

fail=0
note() { printf '  %s\n' "$*"; }

# ---------------------------------------------------------------------------
# [1] The premise this whole gate rests on.
# ---------------------------------------------------------------------------
echo "[1/6] target-identification premise (all OpenHarmony triples)"
for triple in "${ALL_TARGETS[@]}"; do
    if cfg_out="$(rw_run_bounded "$HOST_PROBE_TIMEOUT" rustc --target "$triple" --print cfg)"; then
        :
    else
        status=$?
        if [[ "$status" -eq 124 ]]; then
            echo "TIMEOUT: rustc target probe for $triple exceeded ${HOST_PROBE_TIMEOUT}s" >&2
            exit 124
        fi
        echo "FAIL: rustc cannot describe $triple (exit $status)" >&2
        exit 1
    fi
    if ! grep -qx 'target_env="ohos"' <<< "$cfg_out"; then
        echo "  FAIL $triple: target_env is not \"ohos\""; fail=1
    elif ! grep -qx 'target_os="linux"' <<< "$cfg_out"; then
        echo "  FAIL $triple: target_os is not \"linux\""; fail=1
    else
        note "$triple: target_env=ohos, target_os=linux  ✓"
    fi
    # `cfg(target_os = "harmony")` is the spelling this gate exists to prevent; it
    # never matches, so a `[target.'cfg(target_os="harmony")']` section in the
    # manifest would be dead weight.
    if echo "$cfg_out" | grep -qx 'target_os="harmony"'; then
        echo "  FAIL $triple: target_os is suddenly 'harmony' — the manifest note is stale"
        fail=1
    fi
done
[[ $fail -eq 0 ]] || { echo "premise check failed"; exit 1; }

# ---------------------------------------------------------------------------
# [2]-[4] The targets rustup ships std for: build, and then LINK.
# ---------------------------------------------------------------------------
for triple in "$PRIMARY" "${LINKABLE[@]}"; do
    if ! rustup_target_installed "$triple"; then
        echo "partial-skip: ${triple}: rust-std not installed (rustup target add ${triple})"
        continue
    fi
    short="${triple%%-*}"

    # The backend is chosen from the target alone — no `harmony` feature. This is
    # what a real HarmonyOS application links against, so it is the case that must
    # work. A `target_os = "ohos"` spelling fails here with E0425/E0428.
    echo "[2/6] ${triple}: backend auto-selected from the target (no 'harmony' feature)"
    rw_cargo_cached "$OHOS_CHECK_TIMEOUT" ohos check -t "$short" --no-default-features \
        --features "desktop,touch,i18n,serde,serde_json"

    echo "[3/6] ${triple}: full feature contact surface"
    rw_cargo_cached "$OHOS_CHECK_TIMEOUT" ohos check -t "$short" --no-default-features --all-targets \
        --features "desktop,harmony,touch,i18n,serde,serde_json,advanced-widgets,controls-custom,controls-native"

    echo "[4/6] ${triple}: stripped profile"
    rw_cargo_cached "$OHOS_CHECK_TIMEOUT" ohos check -t "$short" --no-default-features --features embedded

    # `mini` is `#![no_std]` + `alloc_frugal`, which removes the `std` prelude. Two
    # backends were missing a `use crate::compat::String` and only failed here: the
    # Harmony backend (3 x E0425) and the wasm backend under `mini,wasm`. Neither was
    # covered by this script, which stopped at `embedded`.
    echo "[4a/6] ${triple}: alloc-frugal profile (no_std prelude)"
    rw_cargo_cached "$OHOS_CHECK_TIMEOUT" ohos check -t "$short" --no-default-features --features mini
    rw_cargo_cached "$OHOS_CHECK_TIMEOUT" ohos check -t "$short" --no-default-features --all-targets --features mini

    # `check` never links, so on its own it cannot catch a missing sysroot: the C
    # dependencies in the graph (minimp3-sys, ...) only fail at link/build time.
    # This step produces a real shared object and verifies its machine type, so a
    # silently wrong toolchain cannot pass.
    echo "[4b/6] ${triple}: build + verify the linked artifact is the right machine"
    rw_run_bounded "$OHOS_BUILD_TIMEOUT" "$RW_CACHE_CARGO" ohos build -t "$short" --no-default-features \
        --features "desktop,touch,i18n,serde,serde_json"

    # The ArkUI XComponent bridge: the only configuration that actually links
    # `libace_ndk.z`, so it is the only one where a wrong library name, a missing
    # arch search path, or a symbol that does not exist on this SDK level shows up.
    #
    # It was not covered before, and that mattered: the bridge is *off by default*,
    # so every other step here compiled a build in which `src/platform/harmony/
    # xcomponent.rs` was not even part of the crate. A change that broke the bridge
    # — a renamed SDK function, a `-L` path the SDK no longer has — would have been
    # green everywhere in CI and failed only on a developer's device build.
    #
    # `touch` is included because the bridge's touch arm is `cfg(feature = "touch")`
    # and is otherwise compiled out.
    #
    # A device profile (`desktop`) is required as well, and this is the subtle part:
    # `src/lib.rs` gates the whole `bindings` module on `any(desktop, jni, mobile-api)`,
    # and `rw_harmony_bind_xcomponent` — the entry point the ArkTS side calls — lives
    # there. Without a profile that opens that gate the bridge still compiles but has no
    # exported entry point, so the artifact links no `libace_ndk.z` at all. That is a
    # real, checkable difference and exactly what the assertions below look for.
    echo "[4c/6] ${triple}: ArkUI XComponent bridge (links libace_ndk.z)"
    rw_run_bounded "$OHOS_BUILD_TIMEOUT" "$RW_CACHE_CARGO" ohos build -t "$short" --no-default-features \
        --features "harmony,xcomponent,desktop,desktop-runtime,touch,serde,serde_json"

    # The bridge really did link the SDK: `libace_ndk.z.so` must be a NEEDED entry,
    # and the `OH_NativeXComponent_*` calls must be *undefined-but-resolvable* here
    # (they resolve from the device library at run time). A build that quietly
    # dropped the bridge would have neither, and a wrong library name fails earlier
    # with `unable to find library`.
    xso="target/${triple}/debug/librust_widgets.so"
    if [[ -f "$xso" ]]; then
        # `grep -c` rather than `grep -q`: it reads all of `readelf`'s output, so a short
        # read cannot make `readelf` die of SIGPIPE under `pipefail` and turn a linked
        # library into a reported miss.
        if dynamic="$(rw_run_bounded "$HOST_PROBE_TIMEOUT" "${OHOS_SDK_NATIVE}/llvm/bin/llvm-readelf" -d "$xso")" &&
           symbols="$(rw_run_bounded "$HOST_PROBE_TIMEOUT" "${OHOS_SDK_NATIVE}/llvm/bin/llvm-readelf" -sW "$xso")"; then
            :
        else
            status=$?
            if [[ "$status" -eq 124 ]]; then
                echo "TIMEOUT: inspecting ${xso} after ${HOST_PROBE_TIMEOUT}s" >&2
                exit 124
            fi
            echo "  FAIL ${triple}: cannot inspect bridge artifact (exit $status)" >&2
            exit 1
        fi
        linked="$(grep -c 'libace_ndk\.z\.so' <<< "$dynamic" || true)"
        if [[ "${linked:-0}" -gt 0 ]]; then
            xrefs=$(grep -c 'OH_NativeXComponent_\|OH_ArkUI_' <<< "$symbols" || true)
            # The C entry point must be *exported* and not merely linked: it is what the
            # ArkTS side calls, and it is compiled out when no device profile opens the
            # `bindings` gate (`src/lib.rs`). Checking only for the library reference
            # would miss that, because a build without the entry point links no SDK at
            # all — but a future edit could keep the link and drop the export.
            xexport=$(grep -c 'GLOBAL.*rw_harmony_bind_xcomponent' <<< "$symbols" || true)
            if [[ "$xrefs" -eq 0 ]]; then
                echo "  FAIL ${triple}: libace_ndk.z.so is linked but no OH_NativeXComponent_*/ \
OH_ArkUI_* symbol references are present — the bridge was compiled out"
                fail=1
            elif [[ "$xexport" -eq 0 ]]; then
                echo "  FAIL ${triple}: the bridge links the SDK but does not export \
'rw_harmony_bind_xcomponent', so the ArkTS side has no entry point to call it through"
                fail=1
            else
                note "${triple}: xcomponent linked; libace_ndk.z.so NEEDED, ${xrefs} SDK symbols \
bound, rw_harmony_bind_xcomponent exported"
            fi
        else
            echo "  FAIL ${triple}: the xcomponent build did not link libace_ndk.z.so"
            fail=1
        fi
    fi

    so="target/${triple}/debug/librust_widgets.so"
    if [[ ! -f "$so" ]]; then
        echo "  FAIL ${triple}: no shared object at ${so}"
        fail=1
        continue
    fi
    case "$triple" in
        aarch64-*) want="AArch64" ;;
        armv7-*)   want="ARM"     ;;
        x86_64-*)  want="X86-64"  ;;
        *)         want=""        ;;
    esac
    if header="$(rw_run_bounded "$HOST_PROBE_TIMEOUT" "${OHOS_SDK_NATIVE}/llvm/bin/llvm-readelf" -h "$so")"; then
        :
    else
        status=$?
        if [[ "$status" -eq 124 ]]; then
            echo "TIMEOUT: inspecting ${so} after ${HOST_PROBE_TIMEOUT}s" >&2
            exit 124
        fi
        echo "  FAIL ${triple}: cannot inspect artifact header (exit $status)" >&2
        exit 1
    fi
    machine="$(awk -F: '/Machine/ {print $2}' <<< "$header" | xargs)"
    if [[ "$machine" != *"$want"* ]]; then
        echo "  FAIL ${triple}: artifact machine is '${machine}', expected '${want}'"
        fail=1
    else
        note "$(basename "$so"): Machine=${machine}, $(du -h "$so" | cut -f1)  ✓"
    fi
done

# ---------------------------------------------------------------------------
# [5] Lint. Several lints only fire on the OpenHarmony std, so this is not
#     redundant with the host clippy run.
# ---------------------------------------------------------------------------
echo "[5/6] clippy on ${PRIMARY} (deny warnings)"
rw_cargo_cached "$OHOS_CHECK_TIMEOUT" ohos clippy -t aarch64 --no-default-features \
    --features "desktop,harmony" --all-targets -- -D warnings

# ---------------------------------------------------------------------------
# [6] loongarch64: Tier 3, so assert the *specific* expected outcome.
#
#     rustup ships no std for it (Tier 3 — "official builds are not available"),
#     and the SDK sysroot ships no loongarch64 libc: its C headers are incomplete
#     (`bits/alltypes.h` missing), so even a dependency's C compilation stops
#     before Rust is reached. `cargo-ohos` documents the same limitation
#     independently ("`loongarch64` is not supported in the latest SDK (CMake)").
#
#     The gate pins this rather than pretending either way, and flips its
#     expectation if the SDK ever ships the libc.
# ---------------------------------------------------------------------------
echo "[6/6] ${BUILD_STD_ONLY}: Tier 3 target (no prebuilt std, SDK libc incomplete)"
LOONG_LIB_DIR="${OHOS_SDK_NATIVE}/sysroot/usr/lib/loongarch64-linux-ohos"
if [[ ! -d "$LOONG_LIB_DIR" ]]; then
    echo "partial-skip: SDK has no ${LOONG_LIB_DIR} — cannot compile C, let alone link"
    note "rustc knows the triple — Tier 3, so no prebuilt std ✓"
    if rustup_target_installed "$BUILD_STD_ONLY"; then
        echo "  FAIL: rust-std is now installed for ${BUILD_STD_ONLY} — strengthen step [2] to cover it"
        fail=1
    else
        note "rustup has no std for it (Tier 3: 'official builds are not available') ✓"
    fi
else
    if toolchains="$(rw_run_bounded "$HOST_PROBE_TIMEOUT" rustup toolchain list)"; then
        :
    else
        status=$?
        if [[ "$status" -eq 124 ]]; then
            echo "TIMEOUT: querying Rust toolchains after ${HOST_PROBE_TIMEOUT}s" >&2
            exit 124
        fi
        echo "FAIL: cannot query Rust toolchains (exit $status)" >&2
        exit 1
    fi
    if ! grep -q '^nightly' <<< "$toolchains"; then
        echo "partial-skip: nightly toolchain unavailable — needs -Zbuild-std"
    else
        if components="$(rw_run_bounded "$HOST_PROBE_TIMEOUT" rustup component list --installed --toolchain nightly)"; then
            :
        else
            status=$?
            if [[ "$status" -eq 124 ]]; then
                echo "TIMEOUT: querying nightly Rust components after ${HOST_PROBE_TIMEOUT}s" >&2
                exit 124
            fi
            echo "FAIL: cannot query nightly Rust components (exit $status)" >&2
            exit 1
        fi
        if ! grep -q '^rust-src' <<< "$components"; then
            echo "partial-skip: nightly rust-src unavailable (rustup component add rust-src --toolchain nightly)"
        else
            note "SDK now ships a loongarch64 lib dir — full build expected"
            RUSTC_BOOTSTRAP=1 rw_cargo_cached "$OHOS_BUILD_TIMEOUT" +nightly check --target "$BUILD_STD_ONLY" \
                --no-default-features --features "desktop" -Zbuild-std=std,panic_abort
        fi
    fi
fi

[[ $fail -eq 0 ]] || { echo "HarmonyOS cross-target checks FAILED"; exit 1; }
echo "HarmonyOS cross-target checks passed for the executed cells."

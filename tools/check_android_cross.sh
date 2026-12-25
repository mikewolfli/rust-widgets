#!/usr/bin/env bash
# Every Android ABI the build script ships must compile (BLUE19 T-11).
#
# # Why this gate exists — and what it found on its first run
#
# `tools/build_android_testapp.sh` builds the APK for `aarch64-linux-android` only, and no gate
# compiled the Android target at all. The result was a real defect that had been sitting in the tree:
#
#   src/platform/android_jni.rs: `android_log_write(prio, tag: *const i8, text: *const i8)`
#
# `CString::as_ptr()` yields `*const c_char`, and the **sign of `c_char` is target-dependent** —
# `i8` on x86_64, `u8` on aarch64. So this compiled if anyone ever checked `x86_64-linux-android`
# and failed on the ABI the APK actually ships:
#
#   error[E0308]: mismatched types
#   expected `*const i8`, found `*const u8`
#
# A host-only `cargo check` cannot see this: the `android-jni` feature set is what pulls the module
# in, and the sign difference only appears on the 64-bit ARM target. That is the same class as the
# `mini`×backend matrix `check_profiles.sh` step [9b] was added for — a code path no job compiled.
#
# # What it asserts
#
# The Android feature set `build_android_testapp.sh` uses, compiled **for each of the four ABIs the
# NDK supports**. All four, not just the shipped one: a target-specific break in `c_char`, `size_of`
# or a pointer width shows up on the ABIs that are *not* the primary one, and checking only arm64
# would have left the `i8`/`u8` split undiscovered on the other three.
#
# # Host requirement
#
# The targets come from `rustup target add`, so a missing one is reported rather than silently
# skipped — a check that quietly does nothing is worse than no check.
#
# Usage: tools/check_android_cross.sh
set -euo pipefail

ROOT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$ROOT_DIR"

. "$ROOT_DIR/tools/lib_timeout.sh"
. "$ROOT_DIR/tools/lib_cargo_cache.sh"

# One `cargo check` per ABI. Bounded per rule #58.
GATE_TIMEOUT="${GATE_TIMEOUT:-900}"

TARGETS=(
  aarch64-linux-android
  armv7-linux-androideabi
  i686-linux-android
  x86_64-linux-android
)

# The feature set `tools/build_android_testapp.sh` passes. It includes the `mobile` **device
# profile**, which is what turns on `full_widgets` in `build.rs` and therefore the constructor
# registry the `create_*` path needs.
#
# # Why this was `mobile-api`, and what that cost
#
# `mobile-api` is an empty marker (`mobile-api = []`) and satisfies neither half of build.rs's
# `full_widgets = <device profile> && !<stripped>` rule. Built that way, this gate passed on a
# configuration where `mount_widget_of_kind` takes its `#[cfg(not(full_widgets))]` arm and returns
# `0` for every kind — so every `create_*` on Android created nothing, and the gate compiled the
# behaviour away instead of testing it. Four ABIs × a full widget layer that cannot construct a
# control, all green.
#
# `ANDROID_JAR_LEVEL`-style profile note kept: the set has a device profile (`mobile`) and is not
# stripped, so `crate::theme` and `crate::json` are now compiled in alongside `src/bindings/`.
FEATURES="android-jni jni mobile controls-custom controls-native serde serde_json"

# `ANDROID_HOME` is exported when the SDK is in a standard location, because `cargo check` for an
# Android target resolves the NDK's linker search path from it. The check does not link, but a host
# that has the SDK should not have to set the variable by hand just to run this gate.
#
# Both conventional locations are probed: macOS puts the SDK under `Library/Android/sdk`, while
# Linux uses `Android/Sdk`. Checking only the Linux path left a macOS host with a perfectly good
# SDK reporting "no SDK" — the directory was there, the gate looked in the wrong place.
if [[ -z "${ANDROID_HOME:-}" ]]; then
  for candidate in "$HOME/Library/Android/sdk" "$HOME/Android/Sdk" \
                   "$HOME/AppData/Local/Android/Sdk" \
                   /c/Tools/Android/SDK /c/Android/Sdk; do
    if [[ -d "$candidate" ]]; then
      export ANDROID_HOME="$candidate"
      break
    fi
  done
fi

if INSTALLED="$(rw_run_bounded 120 rustup target list --installed)"; then
  :
else
  status=$?
  if [[ "$status" -eq 124 ]]; then
    echo "TIMEOUT querying installed Rust targets after 120s; result unknown" >&2
    exit 124
  fi
  echo "FAIL: cannot query installed Rust targets" >&2
  exit 1
fi

echo "=== Android ABIs: ${#TARGETS[@]} target(s) ==="
MISSING=()
RUN=0
for target in "${TARGETS[@]}"; do
  if ! grep -Fxq "$target" <<< "$INSTALLED"; then
    echo "SKIP(host-limited) $target: target not installed"
    MISSING+=("$target")
    continue
  fi
  echo "RUN $target"
  if rw_cargo_cached "$GATE_TIMEOUT" check \
      --target "$target" --no-default-features --features "$FEATURES"; then
    :
  else
    status=$?
    if [[ "$status" -eq 124 ]]; then
      echo "TIMEOUT $target after ${GATE_TIMEOUT}s; result unknown" >&2
      exit 124
    fi
    echo "" >&2
    echo "FAIL: \`$target\` does not compile with the APK's feature set." >&2
    echo "      A target-specific break (a \`c_char\` sign, a pointer width, an alignment) shows up" >&2
    echo "      here and nowhere else: the host build has a different answer for all three." >&2
    exit 1
  fi
  RUN=$((RUN + 1))
  echo "PASS(cross) $target"
done

if [[ "${#MISSING[@]}" -gt 0 ]]; then
  echo "Install missing targets with: rustup target add ${MISSING[*]}"
  if [[ "$RUN" -eq 0 ]]; then
    echo "unsupported host: no Android target is installed"
    exit 2
  fi
  echo "partial-skip: ${#MISSING[@]} Android target(s)"
fi
echo ""
echo "android cross-target checks passed for $RUN target(s)."

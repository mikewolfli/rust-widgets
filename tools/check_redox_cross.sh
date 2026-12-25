#!/usr/bin/env bash
# SPDX-FileCopyrightText: Copyright (c) 2026 Mike Li/Mikewolfli/Wei Li(mikewolfli@163.com)
# SPDX-License-Identifier: MIT
#
# Redox OS (Orbital) cross-target check.
#
# # Why this gate is different from the other cross gates
#
# Windows, macOS, iOS, Android, HarmonyOS and wasm all have prebuilt `std` from rustup, so their
# gates are ordinary `cargo check --target <triple>` runs. Redox targets are **Tier 3**: rustc knows
# the triple, but rustup ships no `std`, so the only way to type-check the backend is to build the
# standard library from source (`-Z build-std=std,panic_abort`) on nightly.
#
# # The feature set is part of the judgement
#
# The backend itself only needs `desktop-runtime` + `controls-custom`, so that is what the gate
# checks: it answers "does the Orbital backend type-check for this target", not "does every
# capability in the desktop profile". The reduced set also keeps the build to crates this Tier 3
# cross-compile can compile at all.
#
# This paragraph used to say the full `desktop` profile pulls `minimp3_fixed -> slice-ring-buffer`,
# whose SysV IPC constants Redox's libc does not define. That is no longer true of the graph:
# `audio` is the only feature that enables `minimp3_fixed`, and `cargo tree --no-default-features
# --features desktop -e normal` contains no `minimp3` on any target. A full-`desktop` Redox cell has
# not been measured, so this gate does not claim one would pass — it checks the surface the backend
# actually uses and says which set it checked.
#
# # Host limitation is a SKIP, not a timeout
#
# No nightly, no `rust-src`, or no `build-std` support means the gate cannot answer the question at
# all. It prints `unsupported host (...)` and exits 2 so the runner records `SKIP(host-limited)`
# (principle #103). Only a failure of the crate under test exits 1.
#
# rw-gate-budget: 2400

set -u

ROOT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$ROOT_DIR" || exit 1

# shellcheck source=tools/lib_timeout.sh
. "$ROOT_DIR/tools/lib_timeout.sh"
. "$ROOT_DIR/tools/lib_cargo_cache.sh"

TARGETS=(x86_64-unknown-redox aarch64-unknown-redox)
PROFILE_FEATURES="desktop-runtime,controls-custom"
BUDGET=2400
PROBE_BUDGET=120

if ! command -v rustup >/dev/null 2>&1; then
  echo "unsupported host (rustup is not installed; a Redox target has no prebuilt std)"
  exit 2
fi

if toolchains="$(rw_run_bounded "$PROBE_BUDGET" rustup toolchain list)"; then
  :
else
  status=$?
  if [ "$status" -eq 124 ]; then
    echo "TIMEOUT: querying Rust toolchains after ${PROBE_BUDGET}s" >&2
    exit 124
  fi
  echo "FAIL: cannot query Rust toolchains (exit $status)" >&2
  exit 1
fi
if ! grep -q '^nightly' <<< "$toolchains"; then
  echo "unsupported host (no nightly toolchain; -Z build-std is required for a Tier 3 Redox target)"
  echo "  install with: rustup toolchain install nightly"
  exit 2
fi

if components="$(rw_run_bounded "$PROBE_BUDGET" rustup component list --toolchain nightly --installed)"; then
  :
else
  status=$?
  if [ "$status" -eq 124 ]; then
    echo "TIMEOUT: querying nightly Rust components after ${PROBE_BUDGET}s" >&2
    exit 124
  fi
  echo "FAIL: cannot query nightly Rust components (exit $status)" >&2
  exit 1
fi
if ! grep -q '^rust-src' <<< "$components"; then
  echo "unsupported host (nightly has no rust-src; build-std needs the standard-library sources)"
  echo "  install with: rustup component add rust-src --toolchain nightly"
  exit 2
fi

echo "=== Redox/Orbital targets: ${#TARGETS[@]} triple(s), -Z build-std, features: $PROFILE_FEATURES ==="

failures=0
for target in "${TARGETS[@]}"; do
  echo "--- $target"
  if rw_cargo_cached "$BUDGET" +nightly check \
    --target "$target" \
    -Z build-std=std,panic_abort \
    --no-default-features \
    --features "$PROFILE_FEATURES" \
    --lib; then
    :
  else
    status=$?
    if [ "$status" -eq 124 ]; then
      echo "   TIMEOUT after ${BUDGET}s: the check did not finish; this is not a pass and not a code failure"
      echo "   (re-run with a larger budget before drawing a conclusion — principle #104)"
      exit 124
    fi
    failures=$((failures + 1))
  fi
done

if [ "$failures" -ne 0 ]; then
  echo
  echo "redox cross-target checks failed: $failures target(s)"
  exit 1
fi

echo
echo "  note: type-checking is the most this host can do. Running the backend needs a Redox"
echo "        installation with an Orbital session; the protocol calls are compiled but not executed."
echo
echo "redox cross-target checks passed."

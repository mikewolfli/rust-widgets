#!/usr/bin/env bash
# SPDX-FileCopyrightText: Copyright (c) 2026 Mike Li/Mikewolfli/Wei Li(mikewolfli@163.com)
# SPDX-License-Identifier: MIT
#
# Profile features are mutually exclusive. Exercise every pair and the default-feature
# footgun so invalid combinations fail with the build script's actionable diagnostic.
#
# Usage: bash tools/check_profile_compatibility.sh
# rw-gate-budget: 300

set -euo pipefail

ROOT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$ROOT_DIR"
. "$ROOT_DIR/tools/lib_timeout.sh"

expect_profile_rejected() {
    local label="$1"
    shift
    local output status=0

    if output="$(rw_run_bounded 120 cargo check --offline --locked "$@" 2>&1)"; then
        echo "FAIL: unsupported profile combination was accepted: $label" >&2
        exit 1
    else
        status=$?
    fi

    if [ "$status" -eq 124 ]; then
        echo "FAIL: profile compatibility check timed out: $label" >&2
        exit 1
    fi
    if ! grep -Fq "device profile features are mutually exclusive" <<< "$output"; then
        echo "FAIL: $label failed without the profile compatibility diagnostic (exit $status)" >&2
        printf '%s\n' "$output" | tail -n 30 >&2
        exit 1
    fi
    echo "PASS: $label rejected with an actionable profile diagnostic"
}

profiles=(desktop tablet mobile embedded mini)
for ((left = 0; left < ${#profiles[@]}; left++)); do
    for ((right = left + 1; right < ${#profiles[@]}; right++)); do
        pair="${profiles[left]},${profiles[right]}"
        expect_profile_rejected "$pair" --no-default-features --features "$pair"
    done
done

expect_profile_rejected "default desktop + embedded" --features embedded
echo "check_profile_compatibility: all 11 invalid profile combinations rejected"

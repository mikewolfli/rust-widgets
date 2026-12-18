#!/usr/bin/env bash
# SPDX-FileCopyrightText: Copyright (c) 2026 Mike Li/Mikewolfli/Wei Li(mikewolfli@163.com)
# SPDX-License-Identifier: MIT
#
# ============================================================================
# check_cli_create_output_compiles.sh — B32-S4-04
# ============================================================================
# `rwui create` writes a runnable project per profile. `cli_create_test.rs` proves the file set
# and the manifest text; this gate proves the thing the plan's acceptance names: the artifact
# **compiles** for all five profiles, against the real feature set the manifest declares.
#
# The test is `#[ignore]`d so the normal suite stays fast; this is where it runs. A cold run
# compiles the library once per profile (five feature sets) into `target/rwui-create-compile`,
# which the next run reuses.
#
# Reverse injection: renaming a control in the generated `app.rs` (or dropping the `String::from`
# a stripped profile needs) must fail this gate with the compiler's message for that profile.
#
# Usage: bash tools/check_cli_create_output_compiles.sh
# Exit 0 = all five generated projects compile.
# Exit 1 = a profile's artifact failed to compile.
# ============================================================================

set -euo pipefail

ROOT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$ROOT_DIR/crates/rust-widgets-cli"
. "$ROOT_DIR/tools/lib_timeout.sh"
. "$ROOT_DIR/tools/lib_cargo_cache.sh"

# 2400s: five real `cargo check` runs, each compiling the library for one profile on a cold
# target directory. The bound is the same shape `check_profile_target_matrix.sh` gives its cells.
rw_cargo_cached 2400 test --test cli_create_compiles_test -- --ignored --nocapture

echo "✅ every rwui create profile compiles (desktop/tablet/mobile/embedded/mini)"

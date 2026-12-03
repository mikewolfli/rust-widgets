#!/usr/bin/env bash
# SPDX-FileCopyrightText: Copyright (c) 2026 Mike Li/Mikewolfli/Wei Li(mikewolfli@163.com)
# SPDX-License-Identifier: MIT
#
# ============================================================================
# check_profile_behaviour_matrix.sh — B32-S3-10 / F-08
# ============================================================================
# Every `WidgetKind` exists in a different set of profile classes, and the
# registry-less class (`widgets_unstripped && !full_widgets`, e.g. `--features
# android` without a device profile) has no capability table to name a kind from.
# Its only name source is `canonical_name_for_kind`, which used to end in
# `_ => ""`: two hundred shipped kinds were unnameable there, so the theme layer
# skipped them, and nothing could see it because that profile did not compile.
#
# This gate re-derives, from the enum + the capability rows + the alias table, the
# name every variant must resolve to in that profile, and compares it with the table
# in the source. It also regenerates and compares
# `docs/plans/profile_behaviour_matrix.md`, the per-control register the plan asks
# for, and closes the designer-category vocabulary.
#
# Reverse injection: deleting one arm from `canonical_name_for_kind` must fail with
# that variant named; editing one name must fail with both spellings named.
#
# Usage: bash tools/check_profile_behaviour_matrix.sh
# Exit 0 = table, names, vocabulary and document agree with the source.
# Exit 1 = a finding (each disagreeing row is named).
# ============================================================================

set -euo pipefail

ROOT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$ROOT_DIR"
. "$ROOT_DIR/tools/lib_python.sh"

"$PYTHON" tools/check_profile_behaviour_matrix.py

echo "✅ profile behaviour matrix matches src/widget/kind.rs and src/widget/capability.rs"

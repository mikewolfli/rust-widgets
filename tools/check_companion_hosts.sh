#!/usr/bin/env bash
# SPDX-FileCopyrightText: Copyright (c) 2026 Mike Li/Mikewolfli/Wei Li(mikewolfli@163.com)
# SPDX-License-Identifier: MIT
#
# ============================================================================
# check_companion_hosts.sh — companion_hosts w attach 先例对拍门禁 (BLUE34 W25-60 / S4-01)
# ============================================================================
# `designer_manifest::companion_hosts` is the designer's pairing source; the
# `pub fn attach_*` methods are the runtime wiring. This gate parses both and
# fails when a real attach pair is absent from the table, or when the table names
# a control/host the registry does not export.
#
# Usage: tools/check_companion_hosts.sh
# Exit 0 = every attach pairing is declared and every declared name exists.
# ============================================================================

set -euo pipefail

ROOT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$ROOT_DIR"
. "$ROOT_DIR/tools/lib_python.sh"

"$PYTHON" tools/check_companion_hosts.py
"$PYTHON" tools/check_companion_hosts.py --inject >/dev/null
echo "✅ check_companion_hosts: companion_hosts agrees with attach_* wiring"

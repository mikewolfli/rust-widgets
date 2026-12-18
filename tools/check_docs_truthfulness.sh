#!/usr/bin/env bash
# SPDX-FileCopyrightText: Copyright (c) 2026 Mike Li/Mikewolfli/Wei Li(mikewolfli@163.com)
# SPDX-License-Identifier: MIT
#
# ============================================================================
# check_docs_truthfulness.sh — BLUE34 B34-S8-02
# ============================================================================
# Cross-checks README / blue31 / FUTURE / control.md / widget_classification /
# codemap / WIDGET_GALLERY counts and status statements against the tree.
#
# Usage: tools/check_docs_truthfulness.sh
# ============================================================================

set -euo pipefail

ROOT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$ROOT_DIR"
. "$ROOT_DIR/tools/lib_python.sh"

"$PYTHON" tools/check_docs_truthfulness.py
echo "check_docs_truthfulness: OK"

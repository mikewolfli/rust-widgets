#!/usr/bin/env bash
# SPDX-FileCopyrightText: Copyright (c) 2026 Mike Li/Mikewolfli/Wei Li(mikewolfli@163.com)
# SPDX-License-Identifier: MIT
#
# ============================================================================
# check_public_api_mechanism_words.sh — principle #52 (name intent, not mechanism)
# ============================================================================
# A public name is the contract. `set_native` tells a caller how the library
# produced the effect; the intent is "the host bridged it". This gate scans the
# public-API *shapes* in `src/` (declarations, not prose) for the mechanism words
# `native` and `engine`, and requires every hit to be either renamed or listed
# with a reason in `tools/mechanism_words_allowlist.txt`.
#
# The scanner, the shape list and the allowlist format are documented in
# `tools/check_public_api_mechanism_words.py`. The word set is deliberately small:
# a gate that flags the honest uses of "native" in the platform layer would be
# ignored, so the allowlist names those uses and only a *new* leak turns it red.
#
# Usage: tools/check_public_api_mechanism_words.sh
# Exit 0 = every finding is allowlisted and every entry is still needed.
# Exit 1 = an unallowlisted finding, a stale entry, or a malformed allowlist.
# ============================================================================

set -uo pipefail

ROOT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$ROOT_DIR" || exit 1
. "$ROOT_DIR/tools/lib_python.sh"

report="$("$PYTHON" tools/check_public_api_mechanism_words.py 2>&1)"
status=$?
printf '%s\n' "$report"

# The scanner prints one machine-readable line; read the counts from it so the
# shell summary and the Python verdict cannot disagree.
summary="$(printf '%s\n' "$report" | grep '^SUMMARY ' | tail -n 1)"

field() {
    printf '%s\n' "$summary" | sed -n "s/.* $1=\([0-9][0-9]*\).*/\1/p"
}

scanned="$(field scanned)"
findings="$(field findings)"
allowlisted="$(field allowlisted)"
unallowlisted="$(field unallowlisted)"
: "${scanned:=?}"
: "${findings:=?}"
: "${allowlisted:=?}"
: "${unallowlisted:=?}"

if [ "$status" -eq 0 ]; then
    printf '✅ check_public_api_mechanism_words: %s public shape(s) scanned, %s finding(s), %s allowlisted, %s unallowlisted\n' \
        "$scanned" "$findings" "$allowlisted" "$unallowlisted"
    exit 0
fi

printf '❌ check_public_api_mechanism_words: %s public shape(s) scanned, %s finding(s), %s allowlisted, %s unallowlisted\n' \
    "$scanned" "$findings" "$allowlisted" "$unallowlisted"
printf '   Every finding must be renamed to state the intent or listed with a reason in\n'
printf '   tools/mechanism_words_allowlist.txt (principle #52).\n'
exit 1

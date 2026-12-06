#!/usr/bin/env bash
# SPDX-FileCopyrightText: Copyright (c) 2026 Mike Li/Mikewolfli/Wei Li(mikewolfli@163.com)
# SPDX-License-Identifier: MIT
#
# ============================================================================
# check_error_messages_ratchet.sh — B32-S8-04
# ============================================================================
# The rule this guards:
#
#   **The set of unactionable error messages may not grow.**
#
# `tools/check_error_messages.py` applies principle #4's two-part rule — name the
# input, state the expected form — to every message that leaves the crate, and
# reports the ones that satisfy only one half or neither. That file stays a report
# on purpose: a terse message can still be correct, and 271 human judgements
# cannot be made by a scanner. B32-S8-04 therefore freezes the current set in
# `tools/error_messages_baseline.json` and ratchets it:
#
#   * a (file, normalised message) key absent from the baseline -> FAIL (new debt)
#   * a key whose occurrence count grew                       -> FAIL (more debt)
#   * the same keys with the same counts                      -> PASS
#   * fewer keys or lower counts                              -> PASS, and the
#     reduction is reported so it can be recorded deliberately with `--update`
#
# # Why the fingerprint is (file, text) and not (file, line)
#
# Any insertion above a message shifts every later line, so a line-anchored
# baseline would go stale on unrelated edits; the message text is what the rule
# judges. Whitespace runs collapse to a single space, so re-wrapping a literal
# (rustfmt, a shorter line) is not a new finding either. Both halves live in
# `normalise()` / `findings_payload()` in `tools/check_error_messages.py`.
#
# # What this does NOT prove
#
# It does not prove the 271 recorded messages are wrong. It proves only that the
# tree has not added a new one and has not duplicated an existing one, which is
# the part that can be checked mechanically while the human cleanup proceeds.
#
# Usage:
#   tools/check_error_messages_ratchet.sh            # verify (the gate)
#   tools/check_error_messages_ratchet.sh --update   # record the current findings
#
# Exit 0 = no key grew (equal or fewer findings than the baseline).
# Exit 1 = a new key appeared, or an existing key's count grew.
# ============================================================================

set -euo pipefail

ROOT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$ROOT_DIR"
. "$ROOT_DIR/tools/lib_python.sh"

BASELINE="tools/error_messages_baseline.json"

if [ "${1:-}" = "--update" ]; then
    "$PYTHON" tools/check_error_messages.py --baseline-out "$BASELINE"
    echo "check_error_messages_ratchet: baseline recorded"
    exit 0
fi

CURRENT="$(mktemp)"
trap 'rm -f "$CURRENT"' EXIT
"$PYTHON" tools/check_error_messages.py --json > "$CURRENT"

"$PYTHON" - "$BASELINE" "$CURRENT" <<'PY'
import json
import sys


def load(path: str) -> dict:
    with open(path, encoding="utf-8") as handle:
        return json.load(handle)


def index(document: dict) -> dict[tuple[str, str], int]:
    """(file, normalised message) -> occurrence count."""
    return {(f["file"], f["message"]): f["count"] for f in document["findings"]}


baseline_path, current_path = sys.argv[1], sys.argv[2]
try:
    baseline = load(baseline_path)
except (OSError, ValueError) as error:
    print(f"FAIL cannot read the baseline {baseline_path}: {error}")
    print("     record it deliberately with: tools/check_error_messages_ratchet.sh --update")
    raise SystemExit(1)

current = load(current_path)
before = index(baseline)
after = index(current)

current_total = sum(after.values())
baseline_total = sum(before.values())
new = sorted(key for key in after if key not in before)
grown = sorted(
    (key, before[key], after[key]) for key in after if key in before and after[key] > before[key]
)
resolved = sorted(key for key in before if key not in after)
shrunk = sorted(
    (key, before[key], after[key]) for key in after if key in before and after[key] < before[key]
)

print(
    f"error messages: current={current_total} baseline={baseline_total} "
    f"(keys current={len(after)} baseline={len(before)})"
)
for path, message in new:
    print(f"  NEW  {path}: {message[:120]}")
for (path, message), was, now in grown:
    print(f"  GREW {path}: {was} -> {now}: {message[:120]}")
if resolved or shrunk:
    print(
        f"  resolved since baseline: {len(resolved)} key(s) removed, "
        f"{len(shrunk)} count(s) reduced"
    )
    print("  record the improvement with: tools/check_error_messages_ratchet.sh --update")

if new or grown:
    print(
        f"FAIL the unactionable-message set grew: {len(new)} new key(s), "
        f"{len(grown)} grown count(s)"
    )
    raise SystemExit(1)

print("✅ no new unactionable error message(s); the ratchet holds (it may only shrink)")
PY

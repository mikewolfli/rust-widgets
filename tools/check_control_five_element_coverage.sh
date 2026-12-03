#!/usr/bin/env bash
# Every control must have tests for at least three of the five behaviour elements
# (BLUE32 §5 S2-01): properties, events, boundaries, disabled, theme.
#
# The check is `tools/check_control_five_element_coverage.py`; see its docstring for the
# element definitions, the anchored markers, the non-vacuity checks and the reverse
# injection that proves the gate can fail.
#
# Usage: tools/check_control_five_element_coverage.sh
set -euo pipefail

ROOT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$ROOT_DIR"

. "$ROOT_DIR/tools/lib_python.sh"

OUTPUT=""
if ! OUTPUT="$(rw_run_bounded 600 "$PYTHON" tools/check_control_five_element_coverage.py)"; then
    printf '%s\n' "$OUTPUT"
    echo "FAIL: a control has fewer than 3 of the 5 behaviour elements"
    exit 1
fi

# The result contract: a passing run reports its count table and the closing line.
if ! printf '%s\n' "$OUTPUT" | grep -q 'five-element coverage'; then
    printf '%s\n' "$OUTPUT"
    echo "FAIL: the validator exited 0 without its count table"
    exit 1
fi
if ! printf '%s\n' "$OUTPUT" | grep -q '5 behaviour elements'; then
    printf '%s\n' "$OUTPUT"
    echo "FAIL: the validator exited 0 without its closing verdict"
    exit 1
fi

printf '%s\n' "$OUTPUT"
echo "control five-element coverage checks passed."

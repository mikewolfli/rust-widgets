#!/usr/bin/env bash

rw_run_test_probe_mode() {
  local match_mode="$1"
  local budget="$2"
  local markers="$3"
  shift 3
  local output status marker
  output="$(mktemp)"
  status=0
  rw_run_bounded "$budget" "$@" >"$output" 2>&1 || status=$?
  cat "$output"
  if [[ "$status" -eq 0 ]]; then
    while IFS= read -r marker; do
      if ! grep "$match_mode" -q -- "$marker" "$output"; then
        echo "FAIL: test output did not contain required marker: $marker" >&2
        status=1
      fi
    done <<< "$markers"
  fi
  rm -f "$output"
  return "$status"
}

rw_run_test_probe() {
  rw_run_test_probe_mode -F "$@"
}

rw_run_test_probe_regex() {
  rw_run_test_probe_mode -E "$@"
}

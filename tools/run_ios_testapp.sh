#!/usr/bin/env bash
# ============================================================================
# run_ios_testapp.sh — install + run the iOS Simulator probe, assert PASS
# ============================================================================
# Apple analogue of `tools/run_android_testapp.sh`. Boots an iOS Simulator,
# installs the bundle produced by `tools/build_ios_testapp.sh`, launches it, and
# asserts the probe reported `RESULT: PASS`.
#
# The probe writes its per-check lines and final result to the app's Documents directory
# (`ios_probe_result.txt`); the runner copies that file out of the simulator's
# data container so the evidence is inspectable after the run.
#
# Environment overrides:
#   IOS_SIM_DEVICE  simulator device name (default: first available iPhone)
#   IOS_SIM_RUNTIME simulator runtime id (default: newest iOS runtime)
#   IOS_SIMCTL_TIMEOUT  per-simctl command timeout in seconds (default: 120)
#   SKIP_BUILD      set to 1 to reuse an existing app bundle
# ============================================================================

set -euo pipefail

ROOT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$ROOT_DIR"
. "$ROOT_DIR/tools/lib_timeout.sh"

if [[ "$(uname -s)" != "Darwin" ]]; then
  echo "unsupported host: run_ios_testapp.sh requires macOS (found $(uname -s))" >&2
  echo "  run on a Mac with Xcode and an iOS Simulator" >&2
  exit 2
fi
if ! command -v xcrun >/dev/null 2>&1; then
  echo "unsupported host: xcrun is not available" >&2
  echo "  install Xcode and select it with xcode-select" >&2
  exit 2
fi

IOS_SIMCTL_TIMEOUT="${IOS_SIMCTL_TIMEOUT:-120}"
IOS_SIM_ARCH="${IOS_SIM_ARCH:-$(uname -m)}"
APP_BUNDLE="$ROOT_DIR/target/ios-testapp-$IOS_SIM_ARCH/rwiosprobe.app"
BUNDLE_ID="com.rustwidgets.iosprobe"

simctl() {
  local status=0
  rw_run_bounded "$IOS_SIMCTL_TIMEOUT" xcrun simctl "$@" || status=$?
  if [[ "$status" -eq 124 ]]; then
    echo "TIMEOUT: simctl $* exceeded ${IOS_SIMCTL_TIMEOUT}s; result unknown" >&2
  fi
  return "$status"
}

# Pick a device within the selected runtime.
if RUNTIMES="$(simctl list runtimes)"; then
  :
else
  status=$?
  if [[ "$status" -ne 124 ]]; then
    echo "FAIL: cannot list iOS Simulator runtimes (exit $status)" >&2
  fi
  exit "$status"
fi
RUNTIME="${IOS_SIM_RUNTIME:-}"
if [[ -z "$RUNTIME" ]]; then
  RUNTIME="$(printf '%s\n' "$RUNTIMES" | awk '
    /^iOS/ && $NF ~ /^com[.]apple[.]CoreSimulator[.]SimRuntime[.]iOS-/ {
      version = $NF
      sub(/^com[.]apple[.]CoreSimulator[.]SimRuntime[.]iOS-/, "", version)
      count = split(version, parts, "-")
      newer = !runtime
      for (i = 1; runtime && i <= count + best_count; i++) {
        if ((parts[i] + 0) > (best[i] + 0)) { newer = 1; break }
        if ((parts[i] + 0) < (best[i] + 0)) { newer = 0; break }
      }
      if (newer) {
        runtime = $NF
        best_count = count
        for (i in best) delete best[i]
        for (i = 1; i <= count; i++) best[i] = parts[i]
      }
      for (i in parts) delete parts[i]
    }
    END {print runtime}
  ')"
fi
RUNTIME_NAME="$(printf '%s\n' "$RUNTIMES" | awk -v id="$RUNTIME" '
  /^iOS/ && $NF == id {
    pos = index($0, " (")
    if (pos > 0) print substr($0, 1, pos - 1)
  }')"
if [[ -z "$RUNTIME" || -z "$RUNTIME_NAME" ]]; then
  echo "unsupported host: requested iOS Simulator runtime is not available: ${RUNTIME:-<none>}" >&2
  echo "  install an iOS Simulator runtime in Xcode or set IOS_SIM_RUNTIME to an available runtime id" >&2
  exit 2
fi
if DEVICES="$(simctl list devices available)"; then
  :
else
  status=$?
  if [[ "$status" -ne 124 ]]; then
    echo "FAIL: cannot list iOS Simulator devices (exit $status)" >&2
  fi
  exit "$status"
fi
DEVICES="$(printf '%s\n' "$DEVICES" | awk -v header="-- $RUNTIME_NAME --" '
  /^-- .* --$/ {active = ($0 == header); next}
  active {print}
')"
DEVICE_NAME="${IOS_SIM_DEVICE:-}"
if [[ -z "$DEVICE_NAME" ]]; then
  # Take the first available iPhone line of the form:
  #   iPhone 17 Pro (UDID) (Shutdown)
  DEVICE_NAME="$(printf '%s\n' "$DEVICES" \
    | sed -nE 's/^[[:space:]]*(iPhone[^(]*) \([0-9A-F-]+\).*/\1/p' \
    | sed -E 's/[[:space:]]+$//' | sed -n '1p')"
fi

if [[ -z "$DEVICE_NAME" ]]; then
  echo "unsupported host: no available iPhone simulator found" >&2
  echo "  create an iPhone simulator in Xcode or set IOS_SIM_DEVICE" >&2
  exit 2
fi

echo "runtime=$RUNTIME device='$DEVICE_NAME'"

# Resolve the UDID for the chosen device name (exact match on the parentheses).
UDID="$(printf '%s\n' "$DEVICES" \
  | awk -v name="$DEVICE_NAME (" '{sub(/^[[:space:]]*/, "")} !found && index($0, name) == 1 {print; found=1}' \
  | sed -E 's/.*\(([0-9A-F-]+)\).*/\1/')"
if [[ -z "$UDID" || ${#UDID} -lt 8 ]]; then
  echo "error: could not resolve a simulator UDID for '$DEVICE_NAME'" >&2
  exit 1
fi

if [[ "${SKIP_BUILD:-0}" != "1" ]]; then
  bash "$ROOT_DIR/tools/build_ios_testapp.sh"
fi

if [[ ! -d "$APP_BUNDLE" ]]; then
  echo "error: app bundle not found at $APP_BUNDLE" >&2
  echo "       run: bash tools/build_ios_testapp.sh" >&2
  exit 1
fi

echo "[1/4] Booting simulator $DEVICE_NAME ($UDID)"
# `bootstatus -b` both boots and waits; it is a no-op wait when already booted.
if simctl bootstatus "$UDID" -b; then
  :
else
  status=$?
  if [[ "$status" -eq 124 ]]; then
    exit 124
  fi
  if simctl boot "$UDID"; then
    :
  else
    status=$?
    if [[ "$status" -eq 124 ]]; then
      exit 124
    fi
    echo "note: simulator boot returned $status; checking boot status" >&2
  fi
  if simctl bootstatus "$UDID" -b; then
    :
  else
    status=$?
    if [[ "$status" -ne 124 ]]; then
      echo "FAIL: simulator did not boot (exit $status)" >&2
    fi
    exit "$status"
  fi
fi

echo "[2/4] Installing app bundle"
if simctl uninstall "$UDID" "$BUNDLE_ID"; then
  :
else
  status=$?
  if [[ "$status" -eq 124 ]]; then
    exit 124
  fi
  echo "note: simulator uninstall returned $status; existing probe results will be cleared" >&2
fi
if simctl install "$UDID" "$APP_BUNDLE"; then
  :
else
  status=$?
  if [[ "$status" -ne 124 ]]; then
    echo "FAIL: simulator app install failed (exit $status)" >&2
  fi
  exit "$status"
fi

if CONTAINER="$(simctl get_app_container "$UDID" "$BUNDLE_ID" data)"; then
  :
else
  status=$?
  if [[ "$status" -ne 124 ]]; then
    echo "FAIL: cannot obtain simulator app container (exit $status)" >&2
  fi
  exit "$status"
fi
if [[ "$CONTAINER" != /* || "$CONTAINER" == "/" || ! -d "$CONTAINER" ]]; then
  echo "FAIL: simulator returned an invalid app data container: $CONTAINER" >&2
  exit 1
fi
RESULT_FILE="$ROOT_DIR/target/ios-testapp-$IOS_SIM_ARCH/ios_probe_result.txt"
rm -f "$RESULT_FILE" "$CONTAINER/Documents/ios_probe_result.txt"

echo "[3/4] Launching probe"
LOG_FILE="$ROOT_DIR/target/ios-testapp-$IOS_SIM_ARCH/launch.log"
# Use a plain launch (not --console-pty): the probe is a UIApplication that stays
# alive, so attaching to its console would block forever. Its evidence is read
# back from the data container below.
if simctl launch "$UDID" "$BUNDLE_ID" 2>&1 | tee "$LOG_FILE"; then
  :
else
  status=$?
  if [[ "$status" -ne 124 ]]; then
    echo "FAIL: simulator probe launch failed (exit $status); see $LOG_FILE" >&2
  fi
  exit "$status"
fi

# Give UIKit a moment to run the app delegate, then poll for the result file
# (written by the probe at the end of `didFinishLaunchingWithOptions`).
for _ in $(seq 1 30); do
  if [[ -f "$CONTAINER/Documents/ios_probe_result.txt" ]]; then
    cp "$CONTAINER/Documents/ios_probe_result.txt" "$RESULT_FILE"
    break
  fi
  sleep 1
done

echo "[4/4] Extracting result file"
if [[ -f "$RESULT_FILE" ]]; then
  echo "--- probe checks ---"
  cat "$RESULT_FILE"
  echo ""
else
  echo "warning: probe result file not found after 30s" >&2
fi

if [[ -f "$RESULT_FILE" ]] && grep -Fxq "RESULT: PASS" "$RESULT_FILE" \
  && grep -q '^\[PASS\] quit_is_clean:' "$RESULT_FILE" \
  && ! grep -q "FAIL" "$RESULT_FILE"; then
  echo "RESULT: PASS"
  exit 0
fi

echo "RESULT: FAIL — see $LOG_FILE"
exit 1

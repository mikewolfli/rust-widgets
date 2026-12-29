#!/usr/bin/env bash
# Runs same-app UIKit clipboard checks on a newly created iOS simulator.
# IOS_SIM_RUNTIME and IOS_SIM_DEVICE_TYPE may select an installed runtime and device type.
# IOS_CLIPBOARD_PROFILE selects mobile (default) or mini.
set -euo pipefail

ROOT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
PROBE_DIR="$ROOT_DIR/tests/ios_clipboard_probe"
if [[ "$(uname -s)" != Darwin ]]; then
  echo "error: the iOS clipboard probe requires macOS and Xcode" >&2
  exit 2
fi

case "$(uname -m)" in
  arm64) ARCH=arm64; TARGET=aarch64-apple-ios-sim ;;
  x86_64) ARCH=x86_64; TARGET=x86_64-apple-ios ;;
  *) echo "error: unsupported simulator architecture: $(uname -m)" >&2; exit 2 ;;
esac
PROFILE="${IOS_CLIPBOARD_PROFILE:-mobile}"
case "$PROFILE" in
  mobile) EXPECTED=32767 ;;
  mini) EXPECTED=16383 ;;
  *) echo "error: IOS_CLIPBOARD_PROFILE must be mobile or mini" >&2; exit 2 ;;
esac

simctl() {
  python3 -c '
import subprocess, sys
try:
    completed = subprocess.run(["xcrun", "simctl", *sys.argv[1:]], timeout=120)
except subprocess.TimeoutExpired:
    print("error: simctl timed out", file=sys.stderr)
    sys.exit(124)
sys.exit(completed.returncode)
' "$@"
}

RUNTIME="${IOS_SIM_RUNTIME:-}"
if [[ -z "$RUNTIME" ]]; then
  RUNTIME="$(simctl list runtimes --json | python3 -c '
import json, sys
items = [r for r in json.load(sys.stdin)["runtimes"]
         if r.get("isAvailable") and r["identifier"].startswith("com.apple.CoreSimulator.SimRuntime.iOS-")]
items.sort(key=lambda r: tuple(int(x) for x in r["version"].split(".")))
if items:
    print(items[-1]["identifier"])
')"
fi
DEVICE_TYPE="${IOS_SIM_DEVICE_TYPE:-}"
if [[ -z "$DEVICE_TYPE" ]]; then
  DEVICE_TYPE="$(simctl list devicetypes --json | python3 -c '
import json, sys
items = [d for d in json.load(sys.stdin)["devicetypes"] if d["name"].startswith("iPhone")]
if items:
    print(items[0]["identifier"])
')"
fi
if [[ -z "$RUNTIME" || -z "$DEVICE_TYPE" ]]; then
  echo "error: no iOS simulator runtime or iPhone device type is available" >&2
  exit 2
fi

WORK_DIR="$(mktemp -d "${TMPDIR:-/tmp}/rw-ios-clipboard.XXXXXX")"
APP="$WORK_DIR/clipboardprobe.app"
UDID=""
cleanup() {
  local status=$?
  trap - EXIT
  if [[ -n "$UDID" ]]; then
    simctl shutdown "$UDID" || { echo "error: simulator shutdown failed: $UDID" >&2; status=1; }
    simctl delete "$UDID" || { echo "error: simulator deletion failed: $UDID" >&2; status=1; }
  fi
  rm -f "$APP/clipboardprobe" "$APP/Info.plist" "$APP/_CodeSignature/CodeResources"
  if [[ -d "$APP/_CodeSignature" ]]; then
    rmdir "$APP/_CodeSignature" || status=1
  fi
  if [[ -d "$APP" ]]; then
    rmdir "$APP" || status=1
  fi
  rmdir "$WORK_DIR" || status=1
  exit "$status"
}
trap cleanup EXIT

CARGO_TARGET_DIR="$ROOT_DIR/target" cargo build --manifest-path "$PROBE_DIR/Cargo.toml" \
  --target "$TARGET" --no-default-features --features "$PROFILE"
SDK_PATH="$(xcrun --sdk iphonesimulator --show-sdk-path)"
mkdir "$APP"
cp "$PROBE_DIR/Info.plist" "$APP/Info.plist"
xcrun --sdk iphonesimulator clang -arch "$ARCH" -isysroot "$SDK_PATH" \
  -mios-simulator-version-min=15.0 -fobjc-arc \
  "$PROBE_DIR/main.m" "$ROOT_DIR/target/$TARGET/debug/libios_clipboard_probe.a" \
  -framework UIKit -framework Foundation -framework CoreGraphics -framework Security \
  -framework CoreVideo -framework CoreMedia -framework Metal -framework QuartzCore \
  -framework CoreText -framework ImageIO -framework AudioToolbox -framework AVFoundation \
  -framework Accelerate -framework CoreFoundation -lc++ -lz -lbz2 -liconv -lresolv \
  -o "$APP/clipboardprobe"
codesign --force --sign - "$APP"

UDID="$(simctl create rw-ios-clipboard-probe "$DEVICE_TYPE" "$RUNTIME")"
simctl boot "$UDID"
simctl bootstatus "$UDID" -b
simctl install "$UDID" "$APP"
simctl launch "$UDID" org.rustwidgets.clipboardprobe
CONTAINER="$(simctl get_app_container "$UDID" org.rustwidgets.clipboardprobe data)"
RESULT="$CONTAINER/Documents/result.txt"
for ((i = 0; i < 60; i++)); do
  [[ -f "$RESULT" ]] && break
  sleep 1
done
if [[ ! -f "$RESULT" ]]; then
  echo "error: the clipboard probe did not produce a result within 60 seconds" >&2
  exit 1
fi
cat "$RESULT"
RESULT_LINE="$(cat "$RESULT")"
if [[ ! "$RESULT_LINE" =~ ^RESULT:\ ([0-9]+)$ ]]; then
  echo "error: malformed clipboard probe result" >&2
  exit 1
fi
MASK="${BASH_REMATCH[1]}"
CHECKS=(
  backend html-write html-bytes plain-fallback structured-html formats capability
  reject-rtf reject-image custom-bytes structured-custom unicode empty-text empty-custom
)
if [[ "$PROFILE" == mobile ]]; then
  CHECKS+=(reject-files)
fi
if (( MASK != EXPECTED )); then
  for ((i = 0; i < ${#CHECKS[@]}; i++)); do
    if (( (MASK & (1 << i)) == 0 )); then
      echo "FAIL: ${CHECKS[$i]}" >&2
    fi
  done
  echo "error: clipboard result mask was $MASK, expected $EXPECTED" >&2
  exit 1
fi
echo "PASS: ${#CHECKS[@]} same-app iOS clipboard checks ($PROFILE)"

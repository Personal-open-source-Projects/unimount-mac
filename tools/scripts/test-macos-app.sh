#!/usr/bin/env bash
# Unit + end-to-end checks for the macOS app (no Xcode required).
set -euo pipefail
ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"
cd "$ROOT"

OUT="$(mktemp -d)"
trap 'rm -rf "$OUT"' EXIT

echo "==> Unit tests"
clang -fobjc-arc -mmacosx-version-min=12.0 -Wall -Wextra -Werror \
  -I apps/macos/UniMountApp/Sources -framework Foundation -framework DiskArbitration \
  apps/macos/UniMountApp/Sources/UMVolume.m \
  apps/macos/UniMountApp/Sources/UMBackendLocator.m \
  apps/macos/UniMountApp/Tests/UMTests.m -o "$OUT/UMTests"
"$OUT/UMTests"

echo "==> End-to-end: detect, mount read/write, unmount, mount read-only"
IMAGE="$OUT/e2e.dmg"
hdiutil create -quiet -size 64m -fs MS-DOS -volname UNIMOUNTE2E "$IMAGE" >/dev/null
ATTACH_OUTPUT="$(hdiutil attach -nomount "$IMAGE")"
DEVICE="$(printf '%s\n' "$ATTACH_OUTPUT" | awk '/^\/dev\/disk/ {print $1; exit}')"
if [ -z "$DEVICE" ]; then
  echo "could not attach test image" >&2
  exit 1
fi
BSDNODE="$(basename "$DEVICE")s1"
cleanup() { hdiutil detach "$DEVICE" -force >/dev/null 2>&1 || true; }
trap 'cleanup; rm -rf "$OUT"' EXIT
echo "attached $DEVICE ($BSDNODE)"

echo "==> Build app for detection test"
clang -fobjc-arc -arch "$(uname -m)" -mmacosx-version-min=12.0 \
  -I apps/macos/UniMountApp/Sources -framework Cocoa -framework DiskArbitration \
  apps/macos/UniMountApp/Sources/*.m -o "$OUT/UniMount"

LIST="$("$OUT/UniMount" --list)"
printf '%s\n' "$LIST" | grep -q '"name" : "UNIMOUNTE2E"' || {
  echo "e2e failed: test volume not detected" >&2
  echo "$LIST" >&2
  exit 1
}

"$OUT/UniMount" --mount "$BSDNODE" >/dev/null
sleep 2
"$OUT/UniMount" --list | grep -q '"mounted" : true' || { echo "e2e failed: volume was not mounted read/write" >&2; "$OUT/UniMount" --list >&2; exit 1; }
"$OUT/UniMount" --list | grep -q '"readOnly" : false' || { echo "e2e failed: volume was not read/write" >&2; "$OUT/UniMount" --list >&2; exit 1; }

"$OUT/UniMount" --unmount "$BSDNODE" >/dev/null
sleep 2
"$OUT/UniMount" --list | grep -q '"mounted" : false' || { echo "e2e failed: volume still mounted after unmount" >&2; exit 1; }

"$OUT/UniMount" --mount "$BSDNODE" --read-only >/dev/null
sleep 2
"$OUT/UniMount" --list | grep -q '"mounted" : true' || { echo "e2e failed: volume was not mounted read-only" >&2; "$OUT/UniMount" --list >&2; exit 1; }
"$OUT/UniMount" --list | grep -q '"readOnly" : true' || { echo "e2e failed: volume was not read-only" >&2; "$OUT/UniMount" --list >&2; exit 1; }

"$OUT/UniMount" --unmount "$BSDNODE" >/dev/null
sleep 2
"$OUT/UniMount" --list | grep -q '"mounted" : false' || { echo "e2e failed: volume still mounted after final unmount" >&2; exit 1; }

echo "ok end-to-end"
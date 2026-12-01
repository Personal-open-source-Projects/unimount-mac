#!/usr/bin/env bash
# Builds the UniMount app bundle and DMG for one or both architectures.
# Usage: tools/scripts/build-macos-app.sh [arm64|x86_64|universal]
# Requires only the Xcode Command Line Tools (no Xcode, no Swift toolchain).
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"
cd "$ROOT"

# dist/ is scratch output, not an install location: keep builds out of the Spotlight index.
mkdir -p dist
touch dist/.metadata_never_index

ARCH="${1:-universal}"
case "$ARCH" in
  arm64|x86_64|universal) ;;
  *) echo "usage: $0 [arm64|x86_64|universal]" >&2; exit 2 ;;
esac

VERSION="0.3.0"
APP="dist/UniMount.app"
DMG="dist/UniMount-${VERSION}-${ARCH}.dmg"
SOURCES=(apps/macos/UniMountApp/Sources/*.m)

case "$ARCH" in
  arm64)    ARCH_FLAGS=(-arch arm64);    RUST_TARGETS=(aarch64-apple-darwin) ;;
  x86_64)   ARCH_FLAGS=(-arch x86_64);   RUST_TARGETS=(x86_64-apple-darwin) ;;
  universal) ARCH_FLAGS=(-arch arm64 -arch x86_64); RUST_TARGETS=(aarch64-apple-darwin x86_64-apple-darwin) ;;
esac

echo "==> Compiling app ($ARCH)"
rm -rf "$APP" dist/dmg-staging "$DMG"
mkdir -p "$APP/Contents/MacOS" "$APP/Contents/Resources"
clang -fobjc-arc "${ARCH_FLAGS[@]}" -mmacosx-version-min=12.0 -Wall -Wextra -Werror \
  -I apps/macos/UniMountApp/Sources \
  -framework Cocoa -framework DiskArbitration \
  "${SOURCES[@]}" -o "$APP/Contents/MacOS/UniMount"
cp packaging/macos/Info.plist "$APP/Contents/Info.plist"

echo "==> Embedding Rust backend"
SLICES=()
for target in "${RUST_TARGETS[@]}"; do
  if ! rustup target list --installed | grep -qx "$target"; then
    echo "    skipping $target: rustup target not installed" >&2
    continue
  fi
  cargo build --release -q -p unimount-cli --target "$target"
  SLICES+=("target/$target/release/unimount")
done
if [ ${#SLICES[@]} -eq 0 ]; then
  echo "    no backend slice available; the app will run without it" >&2
else
  lipo -create "${SLICES[@]}" -output "$APP/Contents/Resources/unimount"
  chmod 0755 "$APP/Contents/Resources/unimount"
fi

echo "==> Signing (ad-hoc)"
codesign --force --sign - --timestamp=none "$APP/Contents/Resources/unimount" 2>/dev/null || true
codesign --force --deep --sign - --timestamp=none "$APP"

echo "==> Verifying bundle"
"$APP/Contents/MacOS/UniMount" --list >/dev/null
codesign --verify --deep --strict "$APP"

echo "==> Creating DMG"
mkdir -p dist/dmg-staging
cp -R "$APP" dist/dmg-staging/
ln -sfn /Applications dist/dmg-staging/Applications
hdiutil create -quiet -volname "UniMount $VERSION" -srcfolder dist/dmg-staging \
  -fs HFS+ -format UDZO -ov "$DMG"
rm -rf dist/dmg-staging

echo "Built $APP"
echo "Built $DMG"

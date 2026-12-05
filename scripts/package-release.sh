#!/usr/bin/env bash
set -euo pipefail

ROOT_DIR="$(cd "$(dirname "$0")/.." && pwd)"
CARGO_VERSION="$(awk -F '"' '/^version[[:space:]]*=/{print $2; exit}' "$ROOT_DIR/core/Cargo.toml")"
VERSION="${1:-${CARGO_VERSION:-0.6.8}}"
ARCH="${2:-$(uname -m)}"
if [ "$ARCH" = "arm64" ]; then
  ARCH_LABEL="arm64"
else
  ARCH_LABEL="x86_64"
fi

"$ROOT_DIR/scripts/build-app.sh" "$VERSION" "$ARCH_LABEL"

DIST_DIR="$ROOT_DIR/dist"
APP_PATH="$DIST_DIR/LiteBox.app"

echo "==> Ad-hoc signing LiteBox.app..."
codesign --force --deep --sign - "$APP_PATH" 2>/dev/null || true

ZIP_NAME="LiteBox-v${VERSION}-macOS-${ARCH_LABEL}.zip"
DMG_NAME="LiteBox-v${VERSION}-macOS-${ARCH_LABEL}.dmg"

rm -f "$DIST_DIR/$ZIP_NAME" "$DIST_DIR/$DMG_NAME" "$DIST_DIR/SHA256SUMS.txt"

echo "==> Creating $ZIP_NAME..."
ditto -c -k --sequesterRsrc --keepParent "$APP_PATH" "$DIST_DIR/$ZIP_NAME"

echo "==> Creating $DMG_NAME..."
DMG_STAGE="$DIST_DIR/.dmg-stage"
rm -rf "$DMG_STAGE"
mkdir -p "$DMG_STAGE"
cp -R "$APP_PATH" "$DMG_STAGE/LiteBox.app"
ln -s /Applications "$DMG_STAGE/Applications"

hdiutil create \
  -volname "LiteBox ${VERSION}" \
  -srcfolder "$DMG_STAGE" \
  -ov \
  -format UDZO \
  "$DIST_DIR/$DMG_NAME" >/dev/null

rm -rf "$DMG_STAGE"

echo "==> Generating SHA256SUMS.txt..."
(cd "$DIST_DIR" && shasum -a 256 "$DMG_NAME" "$ZIP_NAME" > SHA256SUMS.txt)

echo "==> Release artifacts ready:"
ls -lh "$DIST_DIR/$DMG_NAME" "$DIST_DIR/$ZIP_NAME" "$DIST_DIR/SHA256SUMS.txt"
cat "$DIST_DIR/SHA256SUMS.txt"

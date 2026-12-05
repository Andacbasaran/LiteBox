#!/usr/bin/env bash
set -euo pipefail

ROOT_DIR="$(cd "$(dirname "$0")/.." && pwd)"
export PATH="$HOME/.cargo/bin:/opt/homebrew/bin:/usr/local/bin:$PATH"

# Derive version from argument or core/Cargo.toml so Info.plist never drifts
CARGO_VERSION="$(awk -F '"' '/^version[[:space:]]*=/{print $2; exit}' "$ROOT_DIR/core/Cargo.toml")"
APP_VERSION="${1:-${CARGO_VERSION:-0.6.8}}"
TARGET_ARCH="${2:-$(uname -m)}"
if [ "$TARGET_ARCH" = "arm64" ]; then
  RUST_TARGET="aarch64-apple-darwin"
else
  RUST_TARGET="x86_64-apple-darwin"
fi
BUILD_NUMBER="$(git -C "$ROOT_DIR" rev-list --count HEAD 2>/dev/null || echo 1)"

echo "==> Building LiteBox v${APP_VERSION} (build ${BUILD_NUMBER}, arch ${TARGET_ARCH})..."
echo "==> 1/3 Building Rust core (litebox) for ${RUST_TARGET}..."
(cd "$ROOT_DIR/core" && cargo build --release --target "$RUST_TARGET")

echo "==> 2/3 Building SwiftUI macOS app (LiteBoxApp) for ${TARGET_ARCH}..."
(cd "$ROOT_DIR/macos" && swift build -c release --arch "$TARGET_ARCH")

echo "==> 3/3 Packaging dist/LiteBox.app..."
APP_DIR="$ROOT_DIR/dist/LiteBox.app"
rm -rf "$APP_DIR"
mkdir -p "$APP_DIR/Contents/MacOS" "$APP_DIR/Contents/Resources"

SWIFT_BIN="$ROOT_DIR/macos/.build/${TARGET_ARCH}-apple-macosx/release/LiteBoxApp"
if [ ! -f "$SWIFT_BIN" ]; then
  SWIFT_BIN="$ROOT_DIR/macos/.build/release/LiteBoxApp"
fi
cp "$SWIFT_BIN" "$APP_DIR/Contents/MacOS/LiteBoxApp"
cp "$ROOT_DIR/core/target/${RUST_TARGET}/release/litebox" "$APP_DIR/Contents/Resources/litebox"
strip -x "$APP_DIR/Contents/MacOS/LiteBoxApp" || true
chmod +x "$APP_DIR/Contents/MacOS/LiteBoxApp" "$APP_DIR/Contents/Resources/litebox"

"$ROOT_DIR/scripts/make-icon.sh"
cp "$ROOT_DIR/macos/Resources/AppIcon.icns" "$APP_DIR/Contents/Resources/AppIcon.icns"

cat > "$APP_DIR/Contents/Info.plist" << EOF
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
    <key>CFBundleDevelopmentRegion</key>
    <string>en</string>
    <key>CFBundleLocalizations</key>
    <array>
        <string>en</string>
        <string>tr</string>
    </array>
    <key>CFBundleExecutable</key>
    <string>LiteBoxApp</string>
    <key>CFBundleIdentifier</key>
    <string>com.abasaran.litebox</string>
    <key>CFBundleInfoDictionaryVersion</key>
    <string>6.0</string>
    <key>CFBundleName</key>
    <string>LiteBox</string>
    <key>CFBundleDisplayName</key>
    <string>LiteBox</string>
    <key>CFBundlePackageType</key>
    <string>APPL</string>
    <key>CFBundleShortVersionString</key>
    <string>${APP_VERSION}</string>
    <key>CFBundleVersion</key>
    <string>${BUILD_NUMBER}</string>
    <key>CFBundleIconFile</key>
    <string>AppIcon</string>
    <key>LSApplicationCategoryType</key>
    <string>public.app-category.developer-tools</string>
    <key>NSHumanReadableCopyright</key>
    <string>© 2026 Andaç Başaran. MIT License.</string>
    <key>LSMinimumSystemVersion</key>
    <string>14.0</string>
    <key>NSHighResolutionCapable</key>
    <true/>
</dict>
</plist>
EOF

echo "==> Done! App bundle created at: $APP_DIR"
echo "    Launch with: open \"$APP_DIR\""

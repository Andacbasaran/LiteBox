#!/usr/bin/env bash
set -euo pipefail

ROOT_DIR="$(cd "$(dirname "$0")/.." && pwd)"
export PATH="$HOME/.cargo/bin:/opt/homebrew/bin:/usr/local/bin:$PATH"

echo "==> 1/3 Building Rust core (litebox)..."
(cd "$ROOT_DIR/core" && cargo build --release)

echo "==> 2/3 Building SwiftUI macOS app (LiteBoxApp)..."
(cd "$ROOT_DIR/macos" && swift build -c release)

echo "==> 3/3 Packaging dist/LiteBox.app..."
APP_DIR="$ROOT_DIR/dist/LiteBox.app"
rm -rf "$APP_DIR"
mkdir -p "$APP_DIR/Contents/MacOS" "$APP_DIR/Contents/Resources"

cp "$ROOT_DIR/macos/.build/release/LiteBoxApp" "$APP_DIR/Contents/MacOS/LiteBoxApp"
cp "$ROOT_DIR/core/target/release/litebox" "$APP_DIR/Contents/Resources/litebox"
strip -x "$APP_DIR/Contents/MacOS/LiteBoxApp" || true
chmod +x "$APP_DIR/Contents/MacOS/LiteBoxApp" "$APP_DIR/Contents/Resources/litebox"

"$ROOT_DIR/scripts/make-icon.sh"
cp "$ROOT_DIR/macos/Resources/AppIcon.icns" "$APP_DIR/Contents/Resources/AppIcon.icns"

cat > "$APP_DIR/Contents/Info.plist" << 'EOF'
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
    <key>CFBundleDevelopmentRegion</key>
    <string>tr</string>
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
    <string>0.6.7</string>
    <key>CFBundleVersion</key>
    <string>17</string>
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

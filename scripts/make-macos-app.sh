#!/bin/bash
# Builds dist/OpenDesk-<version>-macos-universal.zip from the two release binaries. Run on macOS after
# `cargo build --release -p opendesk --target aarch64-apple-darwin` and `--target x86_64-apple-darwin`.
set -euo pipefail

version=$(grep -m1 '^version' crates/app/Cargo.toml | cut -d'"' -f2)
app="dist/OpenDesk.app"
mkdir -p "$app/Contents/MacOS" "$app/Contents/Resources"

lipo -create \
  target/aarch64-apple-darwin/release/opendesk \
  target/x86_64-apple-darwin/release/opendesk \
  -output "$app/Contents/MacOS/opendesk"

iconset=$(mktemp -d)/OpenDesk.iconset
mkdir -p "$iconset"
for s in 16 32 64 128 256; do
  sips -z $s $s assets/icon-256.png --out "$iconset/icon_${s}x${s}.png" >/dev/null
done
cp "$iconset/icon_32x32.png" "$iconset/icon_16x16@2x.png"
cp "$iconset/icon_64x64.png" "$iconset/icon_32x32@2x.png"
cp "$iconset/icon_256x256.png" "$iconset/icon_128x128@2x.png"
iconutil -c icns "$iconset" -o "$app/Contents/Resources/OpenDesk.icns"

cat > "$app/Contents/Info.plist" <<PLIST
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>CFBundleName</key><string>OpenDesk</string>
  <key>CFBundleDisplayName</key><string>OpenDesk</string>
  <key>CFBundleIdentifier</key><string>dev.opendesk.app</string>
  <key>CFBundleExecutable</key><string>opendesk</string>
  <key>CFBundleIconFile</key><string>OpenDesk</string>
  <key>CFBundlePackageType</key><string>APPL</string>
  <key>CFBundleShortVersionString</key><string>${version}</string>
  <key>CFBundleVersion</key><string>${version}</string>
  <key>LSMinimumSystemVersion</key><string>11.0</string>
  <key>NSHighResolutionCapable</key><true/>
</dict>
</plist>
PLIST

cp LICENSE "$app/Contents/Resources/LICENSE"
cp THIRD-PARTY-NOTICES.md "$app/Contents/Resources/"
mkdir -p "$app/Contents/Resources/licenses"
cp assets/icons/LICENSE-APACHE-2.0.txt assets/fonts/OFL.txt "$app/Contents/Resources/licenses/"
ditto -c -k --keepParent "$app" "dist/OpenDesk-${version}-macos-universal.zip"
rm -rf "$app"

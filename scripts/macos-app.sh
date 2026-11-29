#!/bin/sh
# Wraps an example binary in a minimal .app bundle, so macOS gives its window an app identity
# (Dock name, accessibility, window capture by bundle id). Usage: scripts/macos-app.sh hello
set -eu
name="$1"
root="$(cd "$(dirname "$0")/.." && pwd)"
cargo build -p "$name"
app="$root/target/debug/topxui-$name.app"
mkdir -p "$app/Contents/MacOS"
rm -f "$app/Contents/MacOS/$name"
cp "$root/target/debug/$name" "$app/Contents/MacOS/$name"
cat > "$app/Contents/Info.plist" <<PLIST
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>CFBundleIdentifier</key><string>xyz.topxai.topxui.$name</string>
  <key>CFBundleName</key><string>topxui $name</string>
  <key>CFBundleExecutable</key><string>$name</string>
  <key>CFBundlePackageType</key><string>APPL</string>
  <key>NSHighResolutionCapable</key><true/>
</dict>
</plist>
PLIST
echo "$app"

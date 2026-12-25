#!/bin/sh
# SPDX-License-Identifier: AGPL-3.0-or-later
# Copyright (C) 2026 Chase Fiore
# Try only (branch try/desktop-mac): a bundle by hand around the real program, ad-hoc signed. Not
# Tauri's own bundler: the keys of Info.plist are the ones tauri.conf.json and apps/desktop/Info.plist give.
# Usage: make-app.sh PROGRAM ICNS VERSION OUTDIR
set -eu
bin=$1 icns=$2 version=$3 out=$4
app="$out/Anyway.app"
rm -rf "$app"
mkdir -p "$app/Contents/MacOS" "$app/Contents/Resources"
cp "$bin" "$app/Contents/MacOS/anyway-desktop"
cp "$icns" "$app/Contents/Resources/icon.icns"
cat >"$app/Contents/Info.plist" <<PLIST
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>CFBundleIdentifier</key><string>audio.anyway.desktop</string>
  <key>CFBundleName</key><string>Anyway</string>
  <key>CFBundleDisplayName</key><string>Anyway</string>
  <key>CFBundleExecutable</key><string>anyway-desktop</string>
  <key>CFBundleIconFile</key><string>icon</string>
  <key>CFBundlePackageType</key><string>APPL</string>
  <key>CFBundleShortVersionString</key><string>$version</string>
  <key>CFBundleVersion</key><string>$version</string>
  <key>LSMinimumSystemVersion</key><string>13.0</string>
  <key>NSHighResolutionCapable</key><true/>
  <key>NSLocalNetworkUsageDescription</key><string>Anyway finds and controls the audio engines on your network.</string>
  <key>NSBonjourServices</key><array><string>_oca._tcp</string><string>_ocaws._tcp</string><string>_http._tcp</string></array>
  <key>NSAppTransportSecurity</key><dict><key>NSAllowsLocalNetworking</key><true/><key>NSAllowsArbitraryLoadsInWebContent</key><true/></dict>
</dict>
</plist>
PLIST
plutil -lint "$app/Contents/Info.plist"
codesign --force --deep -s - "$app"
codesign -dv "$app" 2>&1 | head -5
echo "made $app"

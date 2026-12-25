#!/bin/sh
# SPDX-License-Identifier: AGPL-3.0-or-later
# Copyright (C) 2026 Chase Fiore

# Makes OUTDIR/Anyway.app, a stand-in for the Anyway app (apps/desktop, feat/desktop-app), so that
# the installer can be built and tried before it lands: a bundle with the app's identifier
# (audio.anyway.desktop) whose program, a shell script, says its version, or opens the engine's
# routing page in the browser. Not part of any release. The real app drops in: its Anyway.app is
# what packaging/macos/build-product.sh takes.
# Usage: sh packaging/macos/make-stub-app.sh VERSION OUTDIR
set -eu
version=$1 out=$2
app="$out/Anyway.app"
rm -rf "$app"
mkdir -p "$app/Contents/MacOS"
cat >"$app/Contents/Info.plist" <<PLIST
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>CFBundleIdentifier</key>
  <string>audio.anyway.desktop</string>
  <key>CFBundleName</key>
  <string>Anyway</string>
  <key>CFBundleExecutable</key>
  <string>anyway-desktop</string>
  <key>CFBundlePackageType</key>
  <string>APPL</string>
  <key>CFBundleShortVersionString</key>
  <string>$version</string>
  <key>CFBundleVersion</key>
  <string>$version</string>
</dict>
</plist>
PLIST
cat >"$app/Contents/MacOS/anyway-desktop" <<SH
#!/bin/sh
# A stand-in (packaging/macos/make-stub-app.sh).
[ "\${1:-}" = --version ] && { echo "anyway-desktop $version"; exit 0; }
exec /usr/bin/open http://127.0.0.1:8080/
SH
chmod 0755 "$app/Contents/MacOS/anyway-desktop"
echo "Made $app"

#!/bin/sh
# SPDX-License-Identifier: AGPL-3.0-or-later
# Copyright (C) 2026 Chase Fiore
#
# Shows that the debug-only launch argument -core-loopback-only (AnywayAudio/Core/LoopbackOnly.swift)
# is compiled out of a Release build: builds the app for the Simulator in Debug and in Release
# (arm64, as the core is built; no signing), and looks for the argument's text in every file of each app. Debug must hold it
# (so that the look is known to find it), Release must not. Exits 1 if either is wrong.
#
# check-release.sh --archive <path>.xcarchive looks in that archive's app instead, building
# nothing: run it on the archive to be uploaded, before the upload.
set -eu
cd "$(dirname "$0")/.."
word=core-loopback-only
if [ "${1:-}" = "--archive" ]; then
  [ -n "${2:-}" ] || { echo "check-release: --archive needs the .xcarchive's path" >&2; exit 2; }
  apps=$(find "$2/Products/Applications" -maxdepth 1 -name "*.app" 2>/dev/null || true)
  [ -n "$apps" ] || { echo "check-release: no app in $2/Products/Applications" >&2; exit 2; }
  # The folder, not the apps by name: an archive's path has spaces.
  if found=$(grep -rlaF "$word" "$2/Products/Applications"); then
    echo "check-release: the archive's app holds '$word' in:" >&2
    echo "$found" >&2
    exit 1
  fi
  echo "check-release: '$word' is not in the archive's app"
  exit 0
fi
./scripts/gen.sh
mkdir -p build
data=build/release-check
for config in Debug Release; do
  xcodebuild build -project AnywayAudio.xcodeproj -scheme AnywayAudio -configuration "$config" \
    -destination "generic/platform=iOS Simulator" -derivedDataPath "$data" ARCHS=arm64 CODE_SIGNING_ALLOWED=NO \
    > "build/check-release-$config.log" 2>&1 || { tail -20 "build/check-release-$config.log"; exit 1; }
done
debug="$data/Build/Products/Debug-iphonesimulator/AnywayAudio.app"
release="$data/Build/Products/Release-iphonesimulator/AnywayAudio.app"
if ! grep -rlaF "$word" "$debug" > /dev/null; then
  echo "check-release: the Debug app does not hold '$word': the look finds nothing" >&2
  exit 1
fi
if found=$(grep -rlaF "$word" "$release"); then
  echo "check-release: the Release app holds '$word' in:" >&2
  echo "$found" >&2
  exit 1
fi
echo "check-release: '$word' is in the Debug app and not in the Release app"

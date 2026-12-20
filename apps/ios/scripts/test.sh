#!/bin/sh
# SPDX-License-Identifier: AGPL-3.0-or-later
# Copyright (C) 2026 Chase Fiore
#
# Generates the Xcode project and runs the unit tests on the iPhone Simulator, by default
# one kept for this app only (create it once:
# xcrun simctl create "AnywayAudio Test" com.apple.CoreSimulator.SimDeviceType.iPhone-17 <iOS runtime>).
# Prints the test results and errors only (the whole log: build/test.log) and
# exits with xcodebuild's status.
set -eu
cd "$(dirname "$0")/.."
./scripts/gen.sh
mkdir -p build
status=0
xcodebuild test -project AnywayAudio.xcodeproj -scheme AnywayAudio \
  -destination "platform=iOS Simulator,name=${SIM:-AnywayAudio Test}" "$@" > build/test.log 2>&1 || status=$?
grep -E "^(✔|✘|\*\*)|: error:|failed" build/test.log || true
exit $status

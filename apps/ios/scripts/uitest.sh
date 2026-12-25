#!/bin/sh
# SPDX-License-Identifier: AGPL-3.0-or-later
# Copyright (C) 2026 Chase Fiore
#
# The UI tests (real touches through UIKit) and the assistive-path tests (VoiceOver-style
# activation from inside the app), scheme AnywayAudioUI, on the iPhone Simulator, headless:
# xcodebuild boots the Simulator with no window. Not part of scripts/test.sh: they take
# minutes and want a quiet Mac.
#   scripts/uitest.sh               build and run them
#   scripts/uitest.sh --build-only  build them only (build-for-testing)
# Extra arguments go to xcodebuild (-only-testing:AnywayAudioUITests/GridTouchUITests, say).
# Prints the results and errors only (the whole log: build/uitest.log); exits with
# xcodebuild's status.
set -eu
cd "$(dirname "$0")/.."
action=test
if [ "${1:-}" = "--build-only" ]; then
    action=build-for-testing
    shift
fi
./scripts/gen.sh
mkdir -p build
status=0
xcodebuild "$action" -project AnywayAudio.xcodeproj -scheme AnywayAudioUI \
  -destination "platform=iOS Simulator,name=${SIM:-AnywayAudio Test}" "$@" > build/uitest.log 2>&1 || status=$?
grep -E "^(✔|✘|\*\*)|Test Case .* (passed|failed)|: error:|failed" build/uitest.log || true
exit $status

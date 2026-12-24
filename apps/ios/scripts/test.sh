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
# The licence screen's notices are those of the app's core as it is built now.
python3 ../../scripts/third-party-notices.py --target aarch64-apple-ios --package anyway-route-mobile \
  -o build/ThirdPartyNotices.txt > /dev/null
if ! cmp -s build/ThirdPartyNotices.txt AnywayAudio/ThirdPartyNotices.txt; then
  echo "test: AnywayAudio/ThirdPartyNotices.txt is not current; write it again with" >&2
  echo "  python3 scripts/third-party-notices.py --target aarch64-apple-ios --package anyway-route-mobile -o apps/ios/AnywayAudio/ThirdPartyNotices.txt" >&2
  exit 1
fi
# The multicast entitlement is claimed only when MULTICAST_ENTITLEMENT is YES (Base.xcconfig):
# a build that claims it without Apple's grant fails to sign.
settings=$(xcodebuild -showBuildSettings -project AnywayAudio.xcodeproj -target AnywayAudio 2>/dev/null)
switch=$(echo "$settings" | sed -n 's/^ *MULTICAST_ENTITLEMENT = //p')
claimed=$(echo "$settings" | sed -n 's/^ *CODE_SIGN_ENTITLEMENTS = //p')
case "$switch:$claimed" in
  NO:) ;;
  YES:AnywayAudio/AnywayAudio.entitlements) ;;
  *) echo "test: MULTICAST_ENTITLEMENT is '$switch' but CODE_SIGN_ENTITLEMENTS is '$claimed'" >&2; exit 1 ;;
esac
status=0
xcodebuild test -project AnywayAudio.xcodeproj -scheme AnywayAudio \
  -destination "platform=iOS Simulator,name=${SIM:-AnywayAudio Test}" "$@" > build/test.log 2>&1 || status=$?
grep -E "^(✔|✘|\*\*)|: error:|failed" build/test.log || true
[ "$status" -eq 0 ] || exit $status
# The debug-only -core-loopback-only is not in a Release build.
./scripts/check-release.sh

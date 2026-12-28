#!/bin/sh
# SPDX-License-Identifier: AGPL-3.0-or-later
# Copyright (C) 2026 Chase Fiore
#
# Screenshots of the screens with the sample system (-fake-core), to compare by eye with the
# approved mockups (docs/design/mockups/png). Builds for the iPhone Simulator (SIM=<name> to
# pick one, by default test.sh's), writes build/shots/<mockup's name>.png and
# build/shots/compare.html. Leaves the Simulator booted, in light appearance, at the default
# (large) text size. The xcframework must be built (scripts/build-core.sh).
set -eu
cd "$(dirname "$0")/.."
sim=${SIM:-AnywayAudio Test}
app=audio.anyway.app
shots=build/shots

./scripts/gen.sh
mkdir -p "$shots"
if ! xcodebuild build -project AnywayAudio.xcodeproj -scheme AnywayAudio \
  -destination "platform=iOS Simulator,name=$sim" -derivedDataPath build/derived > build/shots.log 2>&1; then
  grep -E "error:|\*\*" build/shots.log || true
  exit 1
fi

xcrun simctl boot "$sim" 2>/dev/null || true
xcrun simctl bootstatus "$sim" -b > /dev/null
xcrun simctl ui "$sim" appearance light
xcrun simctl ui "$sim" content_size large
trap 'xcrun simctl ui "$sim" appearance light' EXIT
xcrun simctl install "$sim" build/derived/Build/Products/Debug-iphonesimulator/AnywayAudio.app
# The first launch after an install is slow to draw: one to warm up.
xcrun simctl launch "$sim" "$app" -fake-core YES > /dev/null
sleep 5

# shot <name> <launch arguments>: what is folded and focused is given (empty unless the
# arguments say otherwise), so that what was last saved on this Simulator does not show.
shot() {
  name=$1
  shift
  xcrun simctl launch --terminate-running-process "$sim" "$app" -fake-core YES \
    -anyway-route-focus '' "$@" > /dev/null
  sleep 2
  xcrun simctl io "$sim" screenshot "$shots/$name.png" 2> /dev/null
  echo "$shots/$name.png"
}

# The core orders the locations by name; the mockup's matrix has Stage first. The two before
# it are folded, so that the crossing held is on screen.
stage_up='("r:l:FOH Booth","r:l:House")'
open='()'
shot phone-matrix -anyway-route-folded "$stage_up" -open-lock locked -open-view matrix -open-callout vox-left
xcrun simctl ui "$sim" appearance dark
shot phone-matrix-dark -anyway-route-folded "$stage_up" -open-lock locked -open-view matrix -open-callout vox-left
xcrun simctl ui "$sim" appearance light
shot phone-trace -anyway-route-folded "$open" -open-lock locked -open-trace listen-left
shot phone-tree -anyway-route-folded "$open" -open-lock locked -open-view tree
shot phone-device -anyway-route-folded "$open" -open-device l -open-lock edit -open-typed Fo
shot phone-device-duplicate -anyway-route-folded "$open" -open-device l -open-lock edit -open-typed FohBooth -open-submit YES
# No mockup of these: a press on a device in the place of one that was used, and a device's page
# opened with Direct on (it says Edit). Turned, and on an iPad: AnywayAudioUITests/ShotsUITests.
shot asks -anyway-route-folded "$stage_up" -open-lock edit -open-view matrix -fake-other lobby -open-press vox-lobby
shot device-direct -anyway-route-folded "$open" -open-device l -open-lock direct
shot device-locked -anyway-route-folded "$open" -open-device l -open-lock locked
xcrun simctl terminate "$sim" "$app"

# Each mockup beside its shot, both 390 px wide; the box lays the shot over the mockup.
{
  cat <<'HTML'
<!doctype html>
<meta charset="utf-8">
<title>Anyway Audio screens against the mockups</title>
<style>
  body { font: 13px/1.4 system-ui, sans-serif; margin: 16px; background: #888; color: #000; }
  section { margin-bottom: 32px; }
  h2 { font-size: 15px; margin: 0 0 8px; }
  .pair { display: flex; gap: 16px; align-items: flex-start; margin-top: 8px; }
  figure { margin: 0; position: relative; width: 390px; }
  img { display: block; width: 390px; }
  .over { position: absolute; left: 0; top: 0; opacity: 0.5; display: none; }
  input:checked ~ .pair .over { display: block; }
  input:checked ~ .pair .shot { display: none; }
</style>
<p>Left: the mockup. Right: the app. The box lays the app over the mockup at 50 %.</p>
HTML
  for name in phone-matrix phone-matrix-dark phone-trace phone-tree phone-device phone-device-duplicate; do
    mockup=../../../../docs/design/mockups/png/$name.png
    cat <<HTML
<section>
<h2>$name</h2>
<input type="checkbox" id="$name"><label for="$name">Overlay</label>
<div class="pair">
<figure><img src="$mockup" alt="mockup"><img class="over" src="$name.png" alt=""></figure>
<figure class="shot"><img src="$name.png" alt="app"></figure>
</div>
</section>
HTML
  done
} > "$shots/compare.html"
echo "$PWD/$shots/compare.html"

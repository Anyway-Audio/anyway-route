#!/usr/bin/env bash
# SPDX-License-Identifier: AGPL-3.0-or-later
# Copyright (C) 2026 Chase Fiore

# The apps' one core (crates/anyway-route-app) stays what every app can build on, by its
# dependency tree as cargo resolves it, for each system the apps run on:
#   - it depends on no shell's toolkit: neither Tauri nor UniFFI, nor a window or web engine;
#   - without its feature `listen` (the desktop app) it has no audio engine and no sound output;
#   - the phone (anyway-route-mobile) never runs PTP: Route's engine is built into it without
#     the feature `ptp`, the only one that starts a PTP clock;
#   - the feature `sample` (made-up engines) is on in neither.
# Reads manifests and the lock file only; builds nothing.

set -euo pipefail
cd "$(git rev-parse --show-toplevel)"
bad=0

# The crates (with their features) that $1 is built with: the package and feature arguments
# follow.
tree() {
  local target=$1
  shift
  cargo tree --locked -q --target "$target" -e normal,build,features --prefix none "$@"
}

# Fails when a line of $1 begins with the pattern $2; $3 says what that means.
none() {
  local found
  if found=$(grep -E "^($2)" <<<"$1" | sort -u | head -3) && [ -n "$found" ]; then
    echo "check-app-core: $3:" >&2
    printf '  %s\n' "$found" >&2
    bad=1
  fi
}

# Fails when no line of $1 begins with $2: the check itself no longer looks at anything.
some() {
  if ! grep -qE "^($2)" <<<"$1"; then
    echo "check-app-core: $3" >&2
    bad=1
  fi
}

toolkits='(tauri|wry|tao|uniffi|webkit2gtk|webview2-com|gtk|gtk4|slint|egui|iced)([-_][a-z0-9_-]+)?( feature.*)?( v|$|")'
for target in x86_64-unknown-linux-gnu aarch64-apple-darwin x86_64-pc-windows-msvc aarch64-apple-ios; do
  desktop=$(tree "$target" -p anyway-route-app --features desktop)
  some "$desktop" 'anyway-route-core v' "$target: the desktop's tree does not name anyway-route-core"
  none "$desktop" "$toolkits" "$target: the core depends on a shell's toolkit"
  none "$desktop" 'anyway-route v|anyway-stream-audio |cpal |alsa |pipewire |coreaudio' \
    "$target: the desktop's core has an audio engine or a sound output"
  none "$desktop" 'anyway-route-app feature "(sample|listen)"' \
    "$target: made-up engines or listening are on for the desktop"
  listen=$(tree "$target" -p anyway-route-app --features listen)
  none "$listen" "$toolkits" "$target: the core with \`listen\` depends on a shell's toolkit"
done

for target in aarch64-apple-ios aarch64-apple-ios-sim; do
  phone=$(tree "$target" -p anyway-route-mobile)
  some "$phone" 'anyway-route v' "$target: the phone's tree does not name anyway-route"
  none "$phone" 'anyway-route feature "(ptp|default)"' "$target: the phone would run PTP"
  none "$phone" 'anyway-route-app feature "(sample|desktop)"' \
    "$target: the desktop's part, or made-up engines, are on for the phone"
done

if [ "$bad" = 1 ]; then
  exit 1
fi
echo "check-app-core: no toolkit in the apps' core, no audio engine in the desktop's, no PTP in the phone's"

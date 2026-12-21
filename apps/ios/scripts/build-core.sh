#!/bin/sh
# SPDX-License-Identifier: AGPL-3.0-or-later
# Copyright (C) 2026 Chase Fiore
#
# Builds the app's Rust core (anyway-route-mobile) for the iPhone and the iPhone Simulator, writes
# its Swift bindings into AnywayAudio/Core/Generated and makes
# AnywayAudio/Core/AnywayRouteMobile.xcframework. Both are build products, not tracked.
#
# CORE_CARGO_CONFIG, if set, is a file passed to cargo with --config (a local [patch] of
# Anyway Stream before it is released, say).
set -eu
cd "$(dirname "$0")/.."
ios="$(pwd)"
root="$(cd ../.. && pwd)"
targets="aarch64-apple-ios aarch64-apple-ios-sim"
installed="$(rustup target list --installed)"
for t in $targets; do
  echo "$installed" | grep -qx "$t" || { echo "build-core: Rust target $t is not installed (rustup target add $t)" >&2; exit 1; }
done
set --
[ -n "${CORE_CARGO_CONFIG:-}" ] && set -- --config "$CORE_CARGO_CONFIG"
cd "$root"
for t in $targets; do
  cargo build "$@" -p anyway-route-mobile --release --target "$t"
done
out="$ios/build/core"
rm -rf "$out"
mkdir -p "$out/headers"
cargo run "$@" -q -p anyway-route-mobile --features bindgen --bin uniffi-bindgen-swift -- \
  "target/aarch64-apple-ios-sim/release/libanyway_route_mobile.dylib" "$out" \
  --swift-sources --headers --modulemap \
  --module-name anyway_route_mobileFFI --modulemap-filename module.modulemap
mv "$out"/*.h "$out/module.modulemap" "$out/headers/"
gen="$ios/AnywayAudio/Core/Generated"
rm -rf "$gen"
mkdir -p "$gen"
mv "$out"/*.swift "$gen/"
xcf="$ios/AnywayAudio/Core/AnywayRouteMobile.xcframework"
rm -rf "$xcf"
xcodebuild -create-xcframework \
  -library "target/aarch64-apple-ios/release/libanyway_route_mobile.a" -headers "$out/headers" \
  -library "target/aarch64-apple-ios-sim/release/libanyway_route_mobile.a" -headers "$out/headers" \
  -output "$xcf" >/dev/null
echo "build-core: $xcf and $gen"

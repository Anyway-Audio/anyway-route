#!/usr/bin/env bash
# SPDX-License-Identifier: AGPL-3.0-or-later
# Copyright (C) 2026 Chase Fiore

# Fails if the Anyway Stream release that the macOS card driver is built from
# (packaging/macos/anyway-stream.pin) is not the one whose anyway-card-bridge
# Cargo.lock holds: the driver and the program share one shared-memory layout.
# Run by ci.yml, so that it is seen when Stream is moved, and by release.yml.
# (That the tag still names the pinned commit needs the network: release.yml.)

set -euo pipefail
cd "$(git rev-parse --show-toplevel)"
pin=packaging/macos/anyway-stream.pin
bridge=$(awk '/^name = "anyway-card-bridge"$/ { getline; gsub(/version = |"/, ""); print; exit }' Cargo.lock)
[ -n "$bridge" ] || { echo "::error::anyway-card-bridge is not in Cargo.lock"; exit 1; }
read -r tag commit rest < <(grep -v '^#' "$pin") || { echo "::error::$pin names no release"; exit 1; }
[[ $commit =~ ^[0-9a-f]{40}$ && -z $rest ]] || { echo "::error::$pin is not one line of a tag and a whole commit"; exit 1; }
[ "$tag" = "v$bridge" ] || { echo "::error::$pin names $tag, Cargo.lock's anyway-card-bridge is $bridge"; exit 1; }
echo "check-stream-pin: $tag"

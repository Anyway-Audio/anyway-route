#!/bin/sh
# SPDX-License-Identifier: AGPL-3.0-or-later
# Copyright (C) 2026 Chase Fiore
#
# Generates AnywayAudio.xcodeproj from project.yml (needs XcodeGen: brew install xcodegen).
set -eu
cd "$(dirname "$0")/.."
exec xcodegen generate --quiet

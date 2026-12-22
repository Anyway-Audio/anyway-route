#!/usr/bin/env bash
# SPDX-License-Identifier: AGPL-3.0-or-later
# Copyright (C) 2026 Chase Fiore
#
# Runs every fuzz target for SECONDS each (default 30), one after another, each on a scratch
# copy of its seeds (under $RUNNER_TEMP or $TMPDIR), so that the checked-in corpus stays the
# seeds. Stops at the first target that finds a crash; its input is left in fuzz/artifacts.
#
#   fuzz/run.sh [SECONDS]
#
# The toolchain is $NIGHTLY (default nightly-2026-12-16, as CI). Needs cargo-fuzz.
set -euo pipefail
cd "$(dirname "$0")"
seconds="${1:-30}"
nightly="${NIGHTLY:-nightly-2026-12-16}"
scratch="$(mktemp -d "${RUNNER_TEMP:-${TMPDIR:-/tmp}}/anyway-route-fuzz.XXXXXX")"
trap 'rm -rf -- "$scratch"' EXIT
for target in $(cargo "+$nightly" fuzz list); do
    if ! [ -d "corpus/$target" ]; then
        echo "error: the target $target has no seeds (fuzz/corpus/$target)" >&2
        exit 1
    fi
    mkdir -p "$scratch/$target"
    echo "== $target, $seconds s"
    cargo "+$nightly" fuzz run "$target" "$scratch/$target" "corpus/$target" -- -max_total_time="$seconds"
done

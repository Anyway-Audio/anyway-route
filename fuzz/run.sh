#!/usr/bin/env bash
# SPDX-License-Identifier: AGPL-3.0-or-later
# Copyright (C) 2026 Chase Fiore
#
# Runs every fuzz target for SECONDS each (default 30), one after another, each on a scratch
# copy of its seeds (under $RUNNER_TEMP or $TMPDIR), so that the checked-in corpus stays the
# seeds. Stops at the first target that finds a crash; its input is left in fuzz/artifacts.
#
#   fuzz/run.sh [SECONDS] [--quiet]
#
# --quiet, for CI, whose logs are public: of a crash only the target's name is shown. The
# fuzzer's output (which prints the input) is not, and the input's file is deleted. Run the same
# target on a machine of your own to find it again.
#
# The toolchain is $NIGHTLY (default nightly-2026-12-16, as CI). Needs cargo-fuzz.
set -euo pipefail
cd "$(dirname "$0")"
seconds="${1:-30}"
quiet="${2:-}"
case "$quiet" in "" | --quiet) ;; *) echo "error: $quiet: only --quiet is known" >&2; exit 2 ;; esac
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
    run=(cargo "+$nightly" fuzz run "$target" "$scratch/$target" "corpus/$target" -- -max_total_time="$seconds")
    if [ -z "$quiet" ]; then
        "${run[@]}"
    elif "${run[@]}" >"$scratch/log" 2>&1; then
        tail -n 1 "$scratch/log"
    else
        rm -rf -- "artifacts/$target"
        echo "::error::the fuzz target $target failed. Its input is not shown here: run fuzz/run.sh on a machine of your own"
        exit 1
    fi
done

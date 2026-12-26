#!/usr/bin/env bash
# SPDX-License-Identifier: AGPL-3.0-or-later
# Copyright (C) 2026 Chase Fiore
#
# A change the phone has given up is never made later by itself: over real TCP, with the way to
# the engine cut (netem) at another moment of the pick each run. And picks on a large engine 300 ms
# away, over real TCP, are made on one connection. Everything in a network
# namespace of its own: nothing of the machine's network is touched. Linux, with `tc` and the
# kernel module sch_netem. About 35 s a run.
#
#   scripts/test-late-change.sh [RUNS]     5 when not said
set -euo pipefail
cd "$(dirname "$0")/.."
export PATH="$PATH:/usr/sbin" RUNS="${1:-5}"
command -v tc >/dev/null || { echo "tc is needed (iproute-tc, iproute2)" >&2; exit 2; }
cargo test --locked -p anyway-route-app --features listen --test control --no-run
exec unshare -rn sh -c 'ip link set lo up
exec cargo test --locked --offline -p anyway-route-app --features listen --test control \
  over_real_tcp -- --ignored --nocapture --test-threads=1'

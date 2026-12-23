#!/bin/sh
# SPDX-License-Identifier: AGPL-3.0-or-later
# Copyright (C) 2026 Chase Fiore
#
# What the program takes with everything it holds at its limit, under both profiles, held to its
# budgets (tools/anyway-route-cli/tests/memory.rs), in a network namespace of its own: it floods
# the network it runs in with announcements. No root, nothing changed on this machine's network.
#
# Usage: scripts/test-memory.sh [small|ordinary]
#
# Linux only; needs unprivileged user namespaces, ip(8) and unshare(1). Built first, in release,
# unless ANYWAY_TEST_BIN names the test binary already built (beside its program).
set -eu
cd "$(dirname "$0")/.."
bin=${ANYWAY_TEST_BIN:-$(cargo test --release -p anyway-route-cli --test memory --no-run --message-format=json |
  sed -n 's|.*"executable":"\([^"]*/memory-[^"]*\)".*|\1|p' | tail -n 1)}
[ -x "$bin" ] || { echo "the test binary was not built" >&2; exit 1; }
if [ "$(id -u)" = 0 ]; then wrap="unshare -n"; else wrap="unshare -rn"; fi
[ $# = 0 ] || export ANYWAY_ROUTE_MEMORY_PROFILE="$1"
# The kernel's receive buffers are the network's, not the program's: as large as elsewhere.
ANYWAY_ROUTE_MEMORY=1 exec $wrap sh -euc '
  ip link set lo up
  ip link set lo multicast on
  ip route add 224.0.0.0/4 dev lo
  exec "$1" --ignored --nocapture --test-threads 1' sh "$bin"

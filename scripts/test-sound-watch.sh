#!/bin/sh
# SPDX-License-Identifier: AGPL-3.0-or-later
# Copyright (C) 2026 Chase Fiore
#
# The engine says when an audio thread stands still, while it does
# (tools/anyway-route-cli/tests/sound_watch.rs): in a network namespace of its own, one thread of
# a running engine is held for some seconds; a send whose thread is held goes on without it. No root. Linux only; needs ip(8) and unshare(1).
# Built first unless ANYWAY_TEST_BIN names the test binary already built.
set -eu
cd "$(dirname "$0")/.."
bin=${ANYWAY_TEST_BIN:-$(cargo test -p anyway-route-cli --test sound_watch --no-run --message-format=json |
  sed -n 's|.*"executable":"\([^"]*/sound_watch-[^"]*\)".*|\1|p' | tail -n 1)}
[ -x "$bin" ] || { echo "the test binary was not built" >&2; exit 1; }
if [ "$(id -u)" = 0 ]; then wrap="unshare -n"; else wrap="unshare -rn"; fi
exec $wrap sh -euc '
  ip link set lo up
  ip link set lo multicast on
  ip route add 224.0.0.0/4 dev lo
  exec "$1" --ignored --nocapture --test-threads=1 a_thread_held a_send_whose a_sound_that' sh "$bin"

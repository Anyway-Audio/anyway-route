#!/bin/sh
# SPDX-License-Identifier: AGPL-3.0-or-later
# Copyright (C) 2026 Chase Fiore
#
# An NMOS Receiver's two legs over two networks, in network namespaces of a user namespace (no
# root, nothing changed on this machine's own network): runs the ignored test
# a_receivers_two_legs_play_through_either_network_failing (crates/anyway-route/tests/
# nmos_connections.rs), which takes each network down in turn and looks at every millisecond of
# the audio captured.
#
#   r0 192.0.2.10/24 to s0 192.0.2.20/24, and r1 198.51.100.10/24 to s1 198.51.100.20/24:
#   r0 and r1 in this namespace (the engine), s0 and s1 in the peer's (the sender).
#
# Linux only; needs unprivileged user namespaces, ip(8), nsenter(1) and unshare(1). Built
# first, outside the namespaces, unless ANYWAY_TEST_BIN names the test binary already built.
set -eu
cd "$(dirname "$0")/.."
bin=${ANYWAY_TEST_BIN:-$(cargo test -p anyway-route --test nmos_connections --no-run --message-format=json |
  sed -n 's/.*"executable":"\([^"]*\)".*/\1/p' | tail -n 1)}
[ -x "$bin" ] || { echo "the test binary was not built" >&2; exit 1; }

if [ "$(id -u)" = 0 ]; then wrap="unshare -n"; else wrap="unshare -rn"; fi
exec $wrap sh -eu -c '
  bin=$1
  # The peer namespace: a process held in it, ended on the way out.
  unshare -n sleep 600 &
  peer=$!
  trap "kill $peer 2>/dev/null || true" EXIT
  tries=0
  while [ "$(readlink /proc/$peer/ns/net)" = "$(readlink /proc/$$/ns/net)" ]; do
    tries=$((tries + 1)); [ "$tries" -le 100 ] || { echo "no peer namespace" >&2; exit 1; }
    sleep 0.05
  done
  ip link set lo up
  nsenter -t "$peer" -n ip link set lo up
  for n in 0 1; do
    if [ $n = 0 ]; then net=192.0.2; else net=198.51.100; fi
    ip link add r$n type veth peer name s$n
    ip link set s$n netns "$peer"
    ip addr add $net.10/24 dev r$n; ip link set r$n up
    nsenter -t "$peer" -n sh -c "ip addr add $net.20/24 dev s$n; ip link set s$n up"
  done
  sleep 2
  ANYWAY_TEST_ONE=192.0.2.10 ANYWAY_TEST_TWO=198.51.100.10 \
  ANYWAY_TEST_PEER=192.0.2.20 ANYWAY_TEST_PEER_2=198.51.100.20 \
  ANYWAY_TEST_PEER_NETNS=/proc/$peer/ns/net \
    "$bin" --ignored --exact a_receivers_two_legs_play_through_either_network_failing --nocapture
' sh "$bin"

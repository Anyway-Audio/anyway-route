#!/bin/sh
# SPDX-License-Identifier: AGPL-3.0-or-later
# Copyright (C) 2026 Chase Fiore
#
# A computer with two interfaces on one network, and another engine on it, in network
# namespaces of a user namespace (no root, nothing changed on this machine's own network):
# runs the ignored test dnssd::tests::a_computer_with_two_interfaces_on_one_network_is_found_at_the_address_it_serves.
#
#   bridge br0: a0 192.0.2.10/24 (served) and b0 192.0.2.11/24 (the other interface), in this
#   namespace; c0 192.0.2.20/24 in the peer's namespace.
#
# Linux only; needs unprivileged user namespaces (or run it with sudo), ip(8) and unshare(1).
# Built first, outside the namespaces (CARGO_TARGET_DIR is followed), unless ANYWAY_TEST_BIN
# names the test binary already built (CI builds it, then runs this with sudo).
set -eu
cd "$(dirname "$0")/.."
test_name=dnssd::tests::a_computer_with_two_interfaces_on_one_network_is_found_at_the_address_it_serves
bin=${ANYWAY_TEST_BIN:-$(cargo test -p anyway-route-cli --bin anyway-route --no-run --message-format=json |
  sed -n 's/.*"executable":"\([^"]*\)".*/\1/p' | tail -n 1)}
[ -x "$bin" ] || { echo "the test binary was not built" >&2; exit 1; }

if [ "$(id -u)" = 0 ]; then wrap="unshare -n"; else wrap="unshare -rn"; fi
exec $wrap sh -eu -c '
  bin=$1; test_name=$2
  # The peer namespace: a process held in it, ended on the way out.
  unshare -n sleep 600 &
  peer=$!
  trap "kill $peer 2>/dev/null || true" EXIT
  # Until the child is in a namespace of its own.
  tries=0
  while [ "$(readlink /proc/$peer/ns/net)" = "$(readlink /proc/$$/ns/net)" ]; do
    tries=$((tries + 1)); [ "$tries" -le 100 ] || { echo "no peer namespace" >&2; exit 1; }
    sleep 0.05
  done
  ip link set lo up
  ip link add br0 type bridge
  ip link add a0 type veth peer name a1
  ip link add b0 type veth peer name b1
  ip link add c0 type veth peer name c1
  for l in a1 b1 c1; do ip link set "$l" master br0; ip link set "$l" up; done
  ip link set br0 up
  ip link set c0 netns "$peer"
  ip addr add 192.0.2.10/24 dev a0; ip link set a0 up
  ip addr add 192.0.2.11/24 dev b0; ip link set b0 up
  nsenter -t "$peer" -n sh -c "ip link set lo up; ip addr add 192.0.2.20/24 dev c0; ip link set c0 up"
  sleep 2
  ANYWAY_TEST_SERVED=192.0.2.10 ANYWAY_TEST_OTHER=192.0.2.11 ANYWAY_TEST_PEER=192.0.2.20 \
  ANYWAY_TEST_PEER_NETNS=/proc/$peer/ns/net \
    "$bin" --ignored --exact "$test_name" --nocapture
' sh "$bin" "$test_name"

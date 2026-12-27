#!/bin/sh
# SPDX-License-Identifier: AGPL-3.0-or-later
# Copyright (C) 2026 Chase Fiore

# A connection from another network, refused while the engine's output is stuck: the ignored test
# of tools/anyway-route-cli/tests/run_output.rs. In network namespaces of their own (Linux, no
# root needed): the engine at 192.0.2.10, the other computer at 198.51.100.5.
set -eu
cd "$(dirname "$0")/.."
bin=${ANYWAY_TEST_BIN:-$(cargo test -p anyway-route-cli --test run_output --no-run --message-format=json |
  sed -n 's/.*"executable":"\([^"]*run_output[^"]*\)".*/\1/p' | tail -n 1)}
# Root needs no user namespace, in which it could not read what others own.
if [ "$(id -u)" = 0 ]; then wrap="unshare -n"; else wrap="unshare -rn"; fi
exec $wrap sh -eu -c '
  unshare -n sleep 120 &
  afar=$!
  trap "kill $afar 2>/dev/null || true" EXIT
  while [ "$(readlink /proc/$afar/ns/net)" = "$(readlink /proc/$$/ns/net)" ]; do sleep 0.05; done
  ip link set lo up
  ip link add r0 type veth peer name s0
  ip link set s0 netns "$afar"
  ip addr add 192.0.2.10/24 dev r0; ip link set r0 up
  ip route add 198.51.100.0/24 dev r0
  nsenter -t "$afar" -n sh -c "ip addr add 198.51.100.5/24 dev s0; ip link set s0 up; ip route add 192.0.2.0/24 dev s0"
  ANYWAY_TEST_AFAR=$afar "$1" --ignored --exact a_connection_refused_neither_ends_control_nor_the_engine
' sh "$bin"

#!/bin/sh
# SPDX-License-Identifier: AGPL-3.0-or-later
# Copyright (C) 2026 Chase Fiore
#
# The program's memory stays in place when the kernel wants it back
# (tools/anyway-route-cli/tests/memory_lock.rs), in a control group and a network namespace of its
# own: it takes the engine's memory away and holds it short, and nothing else's.
#
# Usage: scripts/test-memory-lock.sh [slow]     slow: also the engine held short, for 40 s twice
#
# ANYWAY_ROUTE_WITHOUT_LOCK=1: also for a user who may not lock; shows what happens without it.
#
# Linux only; needs control groups v2 with memory, no limit for locked memory (as root, or
# `memlock unlimited` for this user), ip(8) and unshare(1). As an ordinary user it needs
# systemd's user services too. Ends with status 77 when the machine lacks one of these. Built
# first unless ANYWAY_TEST_BIN names the test binary already built (beside its program).
set -eu
self=$(cd "$(dirname "$0")" && pwd)/$(basename "$0")
if [ "${1:-}" != inside ]; then
  bin=${ANYWAY_TEST_BIN:-$(cd "$(dirname "$self")/.." && cargo test --release -p anyway-route-cli --test memory_lock --no-run --message-format=json |
    sed -n 's|.*"executable":"\([^"]*/memory_lock-[^"]*\)".*|\1|p' | tail -n 1)}
  [ -x "$bin" ] || { echo "the test binary was not built" >&2; exit 1; }
  if [ "$(id -u)" = 0 ]; then
    top=/sys/fs/cgroup
    grep -qw memory "$top/cgroup.subtree_control" 2>/dev/null ||
      { echo "no control groups v2 with memory here"; exit 77; }
    group=$top/anyway-route-test-$$
    mkdir "$group"
    trap 'rmdir "$group"' EXIT
    ANYWAY_ROUTE_CGROUP=$group "$self" inside "$bin" "${1:-}"
  else
    [ "$(ulimit -Hl)" = unlimited ] || [ -n "${ANYWAY_ROUTE_WITHOUT_LOCK:-}" ] ||
      { echo "this user may lock $(ulimit -Hl) KB only"; exit 77; }
    exec systemd-run --user --scope --quiet -p Delegate=yes "$self" inside "$bin" "${1:-}"
  fi
  exit
fi
bin=$2
if [ -z "${ANYWAY_ROUTE_CGROUP:-}" ]; then
  # In a scope of this user's own: this script goes into one part of it, the engine into another.
  here=/sys/fs/cgroup$(sed -n 's/^0:://p' /proc/self/cgroup)
  mkdir "$here/test" "$here/engine"
  echo $$ > "$here/test/cgroup.procs"
  echo +memory > "$here/cgroup.subtree_control" 2>/dev/null ||
    { echo "no control groups v2 with memory here"; exit 77; }
  ANYWAY_ROUTE_CGROUP=$here/engine
  export ANYWAY_ROUTE_CGROUP
fi
if [ "$3" = slow ]; then which=; else which=the_kernel_cannot_take_back_what_the_engine_uses; fi
if [ "$(id -u)" = 0 ]; then wrap="unshare -n"; else wrap="unshare -rn"; fi
$wrap sh -euc '
  ip link set lo up
  ip link set lo multicast on
  ip route add 224.0.0.0/4 dev lo
  exec "$1" --ignored --nocapture --test-threads 1 $2' sh "$bin" "$which"

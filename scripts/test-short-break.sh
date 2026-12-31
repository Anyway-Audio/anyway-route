#!/bin/sh
# SPDX-License-Identifier: AGPL-3.0-or-later
# Copyright (C) 2026 Chase Fiore
#
# Runs the ignored test a_stream_is_heard_again_at_once_after_a_break_of_any_length
# (crates/anyway-route/tests/nmos_connections.rs: how soon a stream is heard again
# after a cable was out for a moment, on a switch that forgets who wanted
# it) in network namespaces of the script's own:
#
#   the receiver, e0 192.0.2.10 -- cable [switch] up -- far, the sender 192.0.2.1
#
# The switch is a Linux bridge that filters multicast, drops a port's groups
# when its link goes, and asks nobody; who asks (every 125 s) is behind it.
# Documentation addresses (RFC 5737). Nothing reaches a real interface, and
# the namespaces go when the script ends. Linux only; no root.
#
#   scripts/test-short-break.sh                  a few breaks of each length
#   SHORT_BREAK_TIMES=50 scripts/test-short-break.sh
#   SHORT_BREAK_MS="5 999"                  only these lengths
#   SHORT_BREAK_FIRST=12                    only the first break after a start, of each length, as
#                                           nothing was known of the cable before: so many starts, 6 at once
#   SHORT_BREAK_WATCH="tcpdump -lni cable igmp"  run at the switch meanwhile
#   SHORT_BREAK_LISTENS=15                  the switch takes nothing for 2 x 15 s
#                                           after the link is up (spanning tree)
#   ANYWAY_TEST_BIN=PATH                     a test program built already
set -eu

if [ "${1:-}" = --inside ]; then
    binary=$2
    mount -t sysfs sysfs /sys
    peers=
    trap 'kill $peers 2>/dev/null || true' EXIT
    # A namespace of its own: its process is left in $peer.
    peer() {
        unshare -nm sh -c 'mount -t sysfs sysfs /sys; exec sleep 86400' &
        peer=$!
        peers="$peers $peer"
        tries=0
        until [ "$(readlink "/proc/$peer/ns/net")" != "$(readlink /proc/self/ns/net)" ]; do
            tries=$((tries + 1))
            [ "$tries" -lt 100 ] || {
                echo "test-short-break: no namespace" >&2
                exit 1
            }
            sleep 0.05
        done
    }
    peer
    switch=$peer
    peer
    sender=$peer
    in_switch() { nsenter -t "$switch" -n "$@"; }
    in_sender() { nsenter -t "$sender" -n "$@"; }
    ip link set lo up
    ip link add e0 type veth peer name cable netns "$switch"
    ip link add tmp0 netns "$switch" type veth peer name far netns "$sender"
    in_switch ip link set tmp0 name up0
    if [ "${SHORT_BREAK_LISTENS:-0}" = 0 ]; then
        tree="stp_state 0"
    else
        tree="stp_state 1 forward_delay $((SHORT_BREAK_LISTENS * 100)) hello_time 100 max_age $((SHORT_BREAK_LISTENS * 200 - 200))"
    fi
    # shellcheck disable=SC2086
    in_switch ip link add sw type bridge mcast_snooping 1 mcast_querier 0 mcast_query_interval 12500 $tree
    in_switch ip link set cable master sw
    in_switch ip link set up0 master sw
    in_switch bridge link set dev up0 mcast_router 2
    for l in lo cable up0 sw; do in_switch ip link set "$l" up; done
    # Who asks, every 125 s: a bridge on the sender's card.
    in_sender ip link add ask type bridge stp_state 0 mcast_snooping 1 mcast_querier 1 \
        mcast_query_interval 12500 mcast_query_use_ifaddr 1
    in_sender ip addr add 192.0.2.1/24 dev ask
    in_sender ip link set far master ask
    in_sender bridge link set dev far mcast_router 2
    ip addr add 192.0.2.10/24 dev e0
    ip link set e0 up
    # Asked first when the way there is open, or the switch passes on to all.
    sleep $((2 * ${SHORT_BREAK_LISTENS:-0} + 1))
    for l in lo far ask; do in_sender ip link set "$l" up; done
    # It filters only once its neighbours have had time to answer (10 s).
    sleep $((2 * ${SHORT_BREAK_LISTENS:-0} + 14))
    if [ -n "${SHORT_BREAK_WATCH:-}" ]; then
        # shellcheck disable=SC2086
        nsenter -t "$switch" -n $SHORT_BREAK_WATCH &
        peers="$peers $!"
    fi
    ANYWAY_TEST_ONE=192.0.2.10 ANYWAY_TEST_PEER=192.0.2.1 \
        ANYWAY_TEST_PEER_NETNS=/proc/$sender/ns/net ANYWAY_TEST_SWITCH_NETNS=/proc/$switch/ns/net \
        "$binary" --ignored --exact a_stream_is_heard_again_at_once_after_a_break_of_any_length --nocapture
    exit $?
fi

cd "$(dirname "$0")/.."
binary=${ANYWAY_TEST_BIN:-$(cargo test -p anyway-route --test nmos_connections --no-run --message-format=json |
    sed -n 's/.*"executable":"\([^"]*\)".*/\1/p' | tail -n 1)}
[ -x "$binary" ] || { echo "the test binary was not built" >&2; exit 1; }
if [ -n "${SHORT_BREAK_FIRST:-}" ]; then
    first=$SHORT_BREAK_FIRST
    export SHORT_BREAK_FIRST= SHORT_BREAK_TIMES=1 ANYWAY_TEST_BIN="$binary"
    bad=0
    while [ "$first" -gt 0 ]; do
        runs=
        for _ in 1 2 3 4 5 6; do
            [ "$first" -gt 0 ] || break
            first=$((first - 1))
            sh "$0" &
            runs="$runs $!"
        done
        for run in $runs; do wait "$run" || bad=1; done
    done
    exit $bad
fi
exec unshare -Urnm sh "$0" --inside "$binary"

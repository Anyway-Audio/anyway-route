#!/bin/sh
# SPDX-License-Identifier: AGPL-3.0-or-later
# Copyright (C) 2026 Chase Fiore

# The log on a small disk that fills up and is freed: a disk of 256 KB in memory, in a mount
# namespace of its own (Linux, no root needed).
set -eu
cd "$(dirname "$0")/.."
bin=$(cargo test -p anyway-route --lib --no-run --message-format=json 2>/dev/null |
    sed -n 's/.*"executable":"\([^"]*anyway_route-[^"]*\)".*/\1/p' | tail -n 1)
exec unshare -rm sh -c '
    d=$(mktemp -d)
    mount -t tmpfs -o size=256k none "$d"
    ANYWAY_SMALL_DISK="$d" "$1" --ignored --exact log::tests::a_full_disk_leaves_no_half_line_and_once_freed_the_log_goes_on' sh "$bin"

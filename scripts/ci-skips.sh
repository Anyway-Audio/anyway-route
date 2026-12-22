#!/usr/bin/env bash
# SPDX-License-Identifier: AGPL-3.0-or-later
# Copyright (C) 2026 Chase Fiore
#
# The tests CI leaves out by name, from .github/test-skips.txt (one list for macOS and
# Windows, each test with where and why).
#
#   scripts/ci-skips.sh skip PLATFORM MULTICAST   the `--skip NAME` arguments for cargo test
#                                                 on PLATFORM (macos, windows); MULTICAST is
#                                                 yes when the runner's loopback carries
#                                                 multicast, else no
#   scripts/ci-skips.sh check                     fails when a line does not read, has no
#                                                 reason, repeats a name, or names no test
#                                                 (a renamed test would run unnoticed, or
#                                                 its skip would go on skipping nothing)
set -euo pipefail
cd "$(dirname "$0")/.."
list=.github/test-skips.txt

# rows: prints "name<TAB>where<TAB>why" for every line that is not a comment.
rows() {
    grep -v -e '^#' -e '^[[:space:]]*$' "$list" |
        sed -e $'s/[[:space:]]*|[[:space:]]*/\t/g'
}

case "${1:-}" in
    skip)
        platform="${2:?platform}" multicast="${3:?yes or no}"
        case "$platform" in macos | windows) ;; *) echo "unknown platform: $platform" >&2; exit 2 ;; esac
        case "$multicast" in yes | no) ;; *) echo "multicast: yes or no" >&2; exit 2 ;; esac
        rows | while IFS=$'\t' read -r name where _; do
            for w in $where; do
                if [ "$w" = "$platform=always" ] ||
                    { [ "$w" = "$platform=no-multicast" ] && [ "$multicast" = no ]; }; then
                    printf -- '--skip %s ' "$name"
                fi
            done
        done
        echo
        ;;
    check)
        bad=0
        seen=" "
        while IFS=$'\t' read -r name where why; do
            if [ -z "$name" ] || [ -z "$where" ] || [ -z "$why" ]; then
                echo "does not read (name | where | why): $name" >&2
                bad=1
                continue
            fi
            case "$seen" in *" $name "*) echo "twice: $name" >&2; bad=1 ;; esac
            seen="$seen$name "
            for w in $where; do
                case "$w" in
                    macos=no-multicast | macos=always | windows=no-multicast | windows=always) ;;
                    *) echo "$name: not a place: $w" >&2; bad=1 ;;
                esac
            done
            # cargo test's --skip matches any test whose name contains the text: the name
            # must be a test's own, whole.
            if ! grep -rqs --include='*.rs' -e "fn $name()" crates tools; then
                echo "no test is named: $name" >&2
                bad=1
            fi
        done < <(rows)
        [ "$bad" = 0 ] || exit 1
        echo "ci-skips: $(rows | wc -l | tr -d ' ') tests listed, each a test's name, with a place and a reason"
        ;;
    *)
        echo "usage: scripts/ci-skips.sh skip PLATFORM yes|no | check" >&2
        exit 2
        ;;
esac

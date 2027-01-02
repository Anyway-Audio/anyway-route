#!/usr/bin/env bash
# SPDX-License-Identifier: AGPL-3.0-or-later
# Copyright (C) 2026 Chase Fiore
#
# The sentences people see, and their languages (words/README.md). After any change in words/:
#
#   scripts/words.sh            checks them, and writes what is made from them
#   scripts/words.sh --check    only checks (cargo test does the same)
# Both end with scripts/check-words.sh, which refuses the clock words of before in any file.
#   scripts/words.sh inline     the page's sentences that are in no language file yet
#   scripts/words.sh help       the rest: same, export, import
set -euo pipefail
cd "$(dirname "${BASH_SOURCE[0]}")/.."
cargo run -q --locked -p words -- "$@"
case "${1:-}" in
    export | inline | page | help) ;;
    --check) cargo test -q --locked -p anyway-route-core --lib words:: ;;
    *)
        ANYWAY_ROUTE_WRITE_MESSAGES=1 cargo test -q --locked -p anyway-route-core --lib words::
        echo "Then scripts/page.sh --embed: the page's record names every source of the core."
        ;;
esac
case "${1:-}" in
    export | inline | page | help) ;;
    *) scripts/check-words.sh ;;
esac

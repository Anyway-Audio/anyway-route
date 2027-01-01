#!/bin/sh
# SPDX-License-Identifier: AGPL-3.0-or-later
# Copyright (C) 2026 Chase Fiore
#
# Tests scripts/versions-json.sh. Needs jq.
set -eu
make="$(cd "$(dirname "$0")" && pwd)/versions-json.sh"
at=$(mktemp); trap 'rm -f "$at"' EXIT
is() { [ "$1" = "$2" ] || { echo "test-versions-json.sh: $1, not $2" >&2; exit 1; }; }
no() { if "$make" "$@" >/dev/null 2>&1; then echo "test-versions-json.sh: taken: $*" >&2; exit 1; fi; }

is "$("$make" 0.1.0-beta.10 | jq -c .)" '{"format":1,"route":"0.1.0-beta.10"}'
echo '{ "format": 1, "route": "0.1.0-beta.9", "stream": "0.1.0-beta.12", "phone": "1.0" }' >"$at"
is "$("$make" 0.1.0-beta.10 "$at" | jq -c .)" '{"format":1,"route":"0.1.0-beta.10","stream":"0.1.0-beta.12","phone":"1.0"}'
is "$("$make" 0.1.0 "$at" | jq -r .route)" 0.1.0
no 0.1.0-beta.8 "$at"
no 0.1.0-rc "$at"
no '1.0.0"'
no
echo '{ "format": 2 }' >"$at"; no 0.1.0 "$at"
echo '<html>' >"$at"; no 0.1.0 "$at"
echo "test-versions-json.sh: passed"

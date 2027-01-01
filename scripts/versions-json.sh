#!/bin/sh
# SPDX-License-Identifier: AGPL-3.0-or-later
# Copyright (C) 2026 Chase Fiore
#
# The site's versions.json, which one engine of a system asks for once a day (docs/service.md, "Is there
# a newer version?"), with Anyway Route at VERSION. Written to standard output: nothing is published, and
# the site is not asked.
#
#   versions-json.sh VERSION [CURRENT]
#
# CURRENT: the file as the site has it now: the other products' versions stay, and a route version newer
# than VERSION is refused. Needs jq.
# Exit codes: 0 written, 1 refused, 2 usage.
set -eu

[ $# -ge 1 ] && [ $# -le 2 ] || { echo "usage: versions-json.sh VERSION [CURRENT]" >&2; exit 2; }
fail() { echo "versions-json.sh: $*" >&2; exit 1; }
version=$1

echo "$version" | grep -Eqx '[0-9]+\.[0-9]+\.[0-9]+(-(alpha|beta|rc)\.[0-9]+)?' || fail "$version is no version of a release"
[ ${#version} -le 40 ] || fail "the version is too long"
if [ $# -eq 2 ]; then
  now=$(cat "$2")
else
  now='{"format":1}'
fi
# A version as numbers that sort: alpha, beta and rc come before the release itself.
out=$(printf %s "$now" | jq -e --arg v "$version" '
  def order: capture("^(?<a>[0-9]+)\\.(?<b>[0-9]+)\\.(?<c>[0-9]+)(-(?<k>alpha|beta|rc)\\.(?<n>[0-9]+))?$")
    | [(.a, .b, .c | tonumber), ({alpha: 0, beta: 1, rc: 2}[.k // ""] // 3), (.n // "0" | tonumber)];
  if .format != 1 then error("format 1 is expected")
  elif .route and (.route | order) > ($v | order) then error("it has a newer version: \(.route)")
  else {format, route: $v} + del(.format, .route) end') || fail "the current file is not as expected"
# An engine reads no more than 4 KB.
[ "$(printf '%s\n' "$out" | wc -c)" -le 4096 ] || fail "over 4 KB"
printf '%s\n' "$out"

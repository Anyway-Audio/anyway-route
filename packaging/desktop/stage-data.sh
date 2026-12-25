#!/bin/sh
# SPDX-License-Identifier: AGPL-3.0-or-later
# Copyright (C) 2026 Chase Fiore

# Puts the Anyway app's data files, the same for the .deb, the .rpm and the pacman package
# (what the system itself needs of an app: menu entry, icons, AppStream metadata), under
# DEST/usr/share, and renders the release into the metadata.
# Usage: sh packaging/desktop/stage-data.sh VERSION DEST [DATE]
#   VERSION: the release, as 0.1.0-beta.6 (AppStream writes a pre-release with a tilde).
#   DATE: YYYY-MM-DD of the release; by default SOURCE_DATE_EPOCH's day, else the commit's.
set -eu
version=$1 dest=$2
here=$(cd "$(dirname "$0")" && pwd)
id=audio.anyway.desktop
date=${3:-}
if [ -z "$date" ]; then
  epoch=${SOURCE_DATE_EPOCH:-$(git -C "$here" log -1 --format=%ct 2>/dev/null || true)}
  [ -n "$epoch" ] || { echo "stage-data.sh: no DATE, no SOURCE_DATE_EPOCH and no git history" >&2; exit 1; }
  date=$(date -u -d "@$epoch" +%Y-%m-%d 2>/dev/null || date -u -r "$epoch" +%Y-%m-%d)
fi
case "$date" in [0-9][0-9][0-9][0-9]-[0-9][0-9]-[0-9][0-9]) ;; *) echo "stage-data.sh: '$date' is not a date" >&2; exit 1 ;; esac
install -d "$dest/usr/share/applications" "$dest/usr/share/metainfo" "$dest/usr/share/icons/hicolor/scalable/apps"
install -m 0644 "$here/$id.desktop" "$dest/usr/share/applications/$id.desktop"
sed -e "s|@VERSION@|$(printf '%s' "$version" | tr - '~')|" -e "s|@DATE@|$date|" \
  "$here/$id.metainfo.xml" >"$dest/usr/share/metainfo/$id.metainfo.xml"
install -m 0644 "$here/icons/$id.svg" "$dest/usr/share/icons/hicolor/scalable/apps/$id.svg"
for s in 48 128 256; do
  install -d "$dest/usr/share/icons/hicolor/${s}x${s}/apps"
  install -m 0644 "$here/icons/$id-$s.png" "$dest/usr/share/icons/hicolor/${s}x${s}/apps/$id.png"
done

#!/bin/sh
# SPDX-License-Identifier: AGPL-3.0-or-later
# Copyright (C) 2026 Chase Fiore

# Removes what the Anyway Route .pkg installed: stops and removes the launchd
# agent of every user who has it, then the program, its files in
# /usr/local/share, the Anyway Card's driver (when it is the package's: Anyway Stream's
# card, audio.anyway.card; Core Audio is restarted), and the package's receipt. Each user's
# patch (the routing,
# in ~/Library/Application Support/Anyway Route) and output log are kept.
#   sudo sh /usr/local/share/anyway-route/uninstall.sh

set -u
label=audio.anyway.route
[ "$(id -u)" = 0 ] || { echo "run it with sudo: sudo sh $0" >&2; exit 1; }
for home in /Users/*; do
  plist="$home/Library/LaunchAgents/$label.plist"
  [ -f "$plist" ] || continue
  # Only an agent that runs this package's program; one from scripts/install.sh is its own.
  grep -q '<string>/usr/local/bin/anyway-route</string>' "$plist" || continue
  user=$(stat -f %Su "$home")
  uid=$(id -u "$user" 2>/dev/null) || continue
  launchctl bootout "gui/$uid/$label" >/dev/null 2>&1 || true
  # bootout returns before the job is gone: wait for it (the engine takes about 2 s to stop).
  i=0
  while launchctl print "gui/$uid/$label" >/dev/null 2>&1 && [ "$i" -lt 20 ]; do sleep 1; i=$((i + 1)); done
  rm -f "$plist"
  echo "removed the agent of $user"
done
driver=/Library/Audio/Plug-Ins/HAL/Anyway.driver
if [ -d "$driver" ] && [ "$(/usr/libexec/PlistBuddy -c 'Print :CFBundleIdentifier' "$driver/Contents/Info.plist" 2>/dev/null)" = audio.anyway.card ]; then
  rm -rf "$driver"
  echo "removed the Anyway Card ($driver)"
  # Core Audio restarted and checked (before the script is removed with the rest).
  restart=/usr/local/share/anyway-route/restart-core-audio.sh
  if [ -f "$restart" ]; then
    /bin/sh "$restart" gone || echo "Core Audio was not restarted: restart the Mac to finish the uninstall."
  else
    /bin/launchctl kickstart -k system/com.apple.audio.coreaudiod >/dev/null 2>&1 ||
      echo "Core Audio was not restarted: restart the Mac to finish the uninstall."
  fi
fi
rm -f /usr/local/bin/anyway-route
rm -rf /usr/local/share/anyway-route /usr/local/share/doc/anyway-route
pkgutil --forget audio.anyway.route.pkg >/dev/null 2>&1 || true
echo "Removed Anyway Route. Kept: each user's patch, in ~/Library/Application Support/Anyway Route."

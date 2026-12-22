#!/bin/sh
# SPDX-License-Identifier: AGPL-3.0-or-later
# Copyright (C) 2026 Chase Fiore

# Removes what the Anyway Route .pkg installed: stops and removes the launchd
# agent of every user who has it, then the program, its files in
# /usr/local/share, the Anyway Card's driver (when it is the package's: Anyway Stream's
# card, audio.anyway.card; Core Audio is restarted), and the package's receipt. Each user's
# patch (the routing,
# in ~/Library/Application Support/Anyway Route) and output log are kept.
#   sudo /bin/sh /usr/local/share/anyway-route/uninstall.sh

set -u
# sudo keeps the caller's PATH: only the system's own commands.
PATH=/usr/bin:/bin:/usr/sbin:/sbin
export PATH
label=audio.anyway.route
[ "$(/usr/bin/id -u)" = 0 ] || { echo "run it with sudo: sudo /bin/sh $0" >&2; exit 1; }
for home in /Users/*; do
  plist="$home/Library/LaunchAgents/$label.plist"
  [ -f "$plist" ] || continue
  # Only an agent that runs this package's program; one from scripts/install.sh is its own.
  /usr/bin/grep -q '<string>/usr/local/bin/anyway-route</string>' "$plist" || continue
  user=$(/usr/bin/stat -f %Su "$home")
  uid=$(/usr/bin/id -u "$user" 2>/dev/null) || continue
  /bin/launchctl bootout "gui/$uid/$label" >/dev/null 2>&1 || true
  # bootout returns before the job is gone: wait for it (the engine takes about 2 s to stop).
  i=0
  while /bin/launchctl print "gui/$uid/$label" >/dev/null 2>&1 && [ "$i" -lt 20 ]; do /bin/sleep 1; i=$((i + 1)); done
  /bin/rm -f "$plist"
  echo "removed the agent of $user"
done
driver=/Library/Audio/Plug-Ins/HAL/Anyway.driver
if [ -d "$driver" ] && [ "$(/usr/libexec/PlistBuddy -c 'Print :CFBundleIdentifier' "$driver/Contents/Info.plist" 2>/dev/null)" = audio.anyway.card ]; then
  /bin/rm -rf "$driver"
  echo "removed the Anyway Card ($driver)"
  # Core Audio restarted, and checked for about 10 s that no helper of the card is left;
  # else its old helpers and Core Audio are ended once with SIGKILL (as packaging/macos/
  # restart-core-audio.sh does after an install). Written out here, not run from a file under
  # /usr/local, which a user may be able to write.
  helper='^Core Audio Driver \(Anyway\.driver\)$'
  # Core Audio's own helpers (user _coreaudiod), never another user's process of that name.
  helpers() { /usr/bin/pgrep -U _coreaudiod -f "$helper" || true; }
  before=$(helpers)
  gone=no
  # The step that worked, for the line that says so.
  how=killall
  # Core Audio ended (SIGTERM; launchd starts it again at once): not launchctl kickstart -k,
  # which macOS refuses for coreaudiod with System Integrity Protection on (since 14.4).
  /usr/bin/killall coreaudiod 2>/dev/null || true
  for try in 1 2; do
    end=$(($(/bin/date +%s) + 10))
    while :; do
      if [ -z "$(helpers)" ]; then gone=yes; break; fi
      [ "$(/bin/date +%s)" -lt "$end" ] || break
      /bin/sleep 0.5
    done
    [ "$gone" = no ] && [ "$try" = 1 ] || break
    for p in $before; do
      case "$p" in "" | *[!0-9]*) continue ;; esac
      # Only a process that is still one of the helpers (a process ID can be reused).
      case " $(helpers | /usr/bin/tr '\n' ' ') " in
        *" $p "*) /bin/kill -9 "$p" 2>/dev/null || true ;;
      esac
    done
    /usr/bin/killall -9 coreaudiod 2>/dev/null || true
    how="killall -9"
  done
  if [ "$gone" = yes ]; then
    echo "Core Audio restarted ($how); the Anyway Card is no longer listed."
  else
    echo "Core Audio still runs the Anyway Card's driver: restart the Mac to finish the uninstall."
  fi
fi
/bin/rm -rf /Library/Audio/Plug-Ins/Anyway.driver.before-install
/bin/rm -f /usr/local/bin/anyway-route
/bin/rm -rf /usr/local/share/anyway-route /usr/local/share/doc/anyway-route
/usr/sbin/pkgutil --forget audio.anyway.route.pkg >/dev/null 2>&1 || true
echo "Removed Anyway Route. Kept: each user's patch, in ~/Library/Application Support/Anyway Route."
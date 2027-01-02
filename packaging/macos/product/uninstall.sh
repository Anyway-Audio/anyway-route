#!/bin/sh
# SPDX-License-Identifier: AGPL-3.0-or-later
# Copyright (C) 2026 Chase Fiore

# Removes what the Anyway installer put in place, all of it or the parts named, each on its own:
#   sudo sh /usr/local/share/anyway-route/uninstall.sh [app] [engine] [card]
#   app     /Applications/Anyway.app (the engine and its audio go on)
#   engine  stops and removes the launchd agent of every user who has it, then the program and
#           its files in /usr/local/share; the app and the card stay
#   card    the Anyway Card's driver (when it is the package's: audio.anyway.card), Core Audio
#           restarted; an engine that stays is changed over to the sound device
# With no part named, all three. Each user's patch (the routing, in ~/Library/Application
# Support/Anyway Route) and output log, and the app's settings, are kept.

set -u
# sudo keeps the caller's PATH: only the system's own commands.
PATH=/usr/bin:/bin:/usr/sbin:/sbin
export PATH
label=audio.anyway.route
[ "$(id -u)" = 0 ] || { echo "run it with sudo: sudo sh $0" >&2; exit 1; }
parts=${*:-app engine card}
for p in $parts; do
  case "$p" in app | engine | card) ;; *) echo "usage: sudo sh $0 [app] [engine] [card]" >&2; exit 1 ;; esac
done
has() { case " $parts " in *" $1 "*) return 0 ;; *) return 1 ;; esac; }

if has app; then
  app=/Applications/Anyway.app
  if [ -d "$app" ] && [ "$(/usr/libexec/PlistBuddy -c 'Print :CFBundleIdentifier' "$app/Contents/Info.plist" 2>/dev/null)" = audio.anyway.desktop ]; then
    rm -rf "$app"
    echo "removed $app"
  fi
  rm -rf /usr/local/share/doc/anyway
  pkgutil --forget audio.anyway.desktop.pkg >/dev/null 2>&1 || true
fi

if has card; then
  driver=/Library/Audio/Plug-Ins/HAL/Anyway.driver
  if [ -d "$driver" ] && [ "$(/usr/libexec/PlistBuddy -c 'Print :CFBundleIdentifier' "$driver/Contents/Info.plist" 2>/dev/null)" = audio.anyway.card ]; then
    rm -rf "$driver"
    /usr/bin/killall coreaudiod 2>/dev/null || echo "Core Audio was not restarted: the Anyway Card stays listed until: sudo killall coreaudiod"
    echo "removed the Anyway Card ($driver)"
    # An engine that stays was on the card: it goes back to the sound device.
    if ! has engine && [ -x /usr/local/share/anyway-route/start-agent.sh ]; then
      user=$(stat -f %Su /dev/console 2>/dev/null || true)
      case "$user" in "" | root | loginwindow | _mbsetupuser) ;; *)
        uid=$(id -u "$user") &&
          launchctl asuser "$uid" sudo -H -u "$user" /bin/sh /usr/local/share/anyway-route/start-agent.sh --if-changed ||
          echo "The agent of $user still names the card; run /usr/local/share/anyway-route/start-agent.sh as $user" ;;
      esac
    fi
  fi
  # A driver an install left aside when it stopped early.
  rm -rf /Library/Audio/Plug-Ins/Anyway.driver.before-install
  pkgutil --forget audio.anyway.card.pkg >/dev/null 2>&1 || true
fi

if has engine; then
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
  rm -f /usr/local/bin/anyway-route
  rm -rf /usr/local/share/anyway-route /usr/local/share/doc/anyway-route
  pkgutil --forget audio.anyway.route.pkg >/dev/null 2>&1 || true
fi
echo "Removed: $parts. Kept: each user's patch, in ~/Library/Application Support/Anyway Route."

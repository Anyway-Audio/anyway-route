#!/bin/sh
# SPDX-License-Identifier: AGPL-3.0-or-later
# Copyright (C) 2026 Chase Fiore

# Restarts Core Audio so that it loads the Anyway Card's driver as it is now in
# /Library/Audio/Plug-Ins/HAL, and checks that it did. Run as root by the package's
# postinstall (`loaded`: after the new driver is in place) and by uninstall.sh (`gone`: after
# the driver is removed); installed in /usr/local/share/anyway-route. docs/packaging/macos.md.
#
# A restart of Core Audio does not always restart the card's driver helper (the process
# "Core Audio Driver (Anyway.driver)"): when the old one survives, it keeps the old driver's
# code in memory. So the restart is checked, for at most about 10 s:
#   loaded  every helper that ran before the restart is gone, and the driver Core Audio runs
#           now is the one this package's program is built for (`anyway-route card-version`,
#           which reads the driver's version, pdVr);
#   gone    no helper of the card runs any more.
# When that fails, the old helpers are ended with SIGKILL and Core Audio once more (as Anyway
# Stream's macos-driver/docs/sound-card.md says to do by hand), and checked again. When it still
# fails, the install or uninstall goes on and a line asks for a restart of the Mac. Always exits
# 0 for those: the package's files are in place either way.

set -eu
want=${1:-}
case "$want" in
  loaded | gone) ;;
  *)
    echo "usage: $0 loaded|gone" >&2
    exit 2
    ;;
esac
coreaudiod=system/com.apple.audio.coreaudiod
program=/usr/local/bin/anyway-route
helper='^Core Audio Driver \(Anyway\.driver\)$'

# The card's driver helpers running now, one process ID a line.
helpers() {
  /usr/bin/pgrep -f "$helper" || true
}

# Whether process $1 is one of them.
running() {
  for p in $(helpers); do
    [ "$p" = "$1" ] && return 0
  done
  return 1
}

# Whether the restart did what is wanted; $1: the helpers from before it.
done_now() {
  for p in $1; do
    running "$p" && return 1
  done
  case "$want" in
    loaded) "$program" card-version >/dev/null 2>&1 ;;
    gone) [ -z "$(helpers)" ] ;;
  esac
}

# Up to about 10 s for it.
wait_done() {
  i=0
  while [ "$i" -lt 20 ]; do
    done_now "$1" && return 0
    /bin/sleep 0.5
    i=$((i + 1))
  done
  return 1
}

say_done() {
  case "$want" in
    loaded) echo "anyway-route: Core Audio restarted. $("$program" card-version 2>&1 || true)" ;;
    gone) echo "anyway-route: Core Audio restarted; the Anyway Card is no longer listed." ;;
  esac
}

say_restart() {
  case "$want" in
    loaded) echo "anyway-route: the Anyway Card's new driver is installed, but Core Audio still runs the old one: restart the Mac to finish the install." ;;
    gone) echo "anyway-route: the Anyway Card's driver is removed, but Core Audio still runs it: restart the Mac to finish the uninstall." ;;
  esac
}

before=$(helpers)
if ! /bin/launchctl kickstart -k "$coreaudiod" >/dev/null 2>&1; then
  say_restart
  exit 0
fi
if wait_done "$before"; then
  say_done
  exit 0
fi
# Once more, harder: the helpers from before that are still there, then Core Audio (launchd
# starts it again at once).
for p in $before; do
  case "$p" in
    "" | *[!0-9]*) continue ;;
  esac
  if running "$p"; then
    /bin/kill -9 "$p" 2>/dev/null || true
  fi
done
/usr/bin/killall -9 coreaudiod 2>/dev/null || true
if wait_done "$before"; then
  say_done
  exit 0
fi
say_restart
exit 0

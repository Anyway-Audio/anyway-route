#!/bin/sh
# SPDX-License-Identifier: AGPL-3.0-or-later
# Copyright (C) 2026 Chase Fiore

# Restarts Core Audio so that it loads the Anyway Card's driver as it is now in
# /Library/Audio/Plug-Ins/HAL, and checks that it did. Run as root by the package's
# postinstall (`loaded`: after the new driver is in place), from the package's own scripts;
# uninstall.sh does the same as `gone` itself. docs/packaging/macos.md.
#
# A restart of Core Audio does not always restart the card's driver helper (the process
# "Core Audio Driver (Anyway.driver)"): when the old one survives, it keeps the old driver's
# code in memory. So the restart is checked, for at most about 10 s:
#   loaded  every helper that ran before the restart is gone, and the driver Core Audio runs
#           now is the one this package's program is built for (`anyway-route card-version`,
#           which reads the driver's version, pdVr). That program is never run as root: as
#           the user at the screen (launchctl asuser, sudo -u), else as nobody (pdVr is not
#           gated), and only when it and its folder are root's and no one else can write
#           them; else only the helper's restart is checked, and that is said;
#   gone    no helper of the card runs any more.
# When that fails, the old helpers are ended with SIGKILL and Core Audio once more (as Anyway
# Stream's macos-driver/docs/sound-card.md says to do by hand), and checked again. When it still
# fails, the install or uninstall goes on and a line asks for a restart of the Mac. Always exits
# 0 for those: the package's files are in place either way.

set -eu
# sudo keeps the caller's PATH: only the system's own commands.
PATH=/usr/bin:/bin:/usr/sbin:/sbin
export PATH
want=${1:-}
case "$want" in
  loaded | gone) ;;
  *)
    echo "usage: $0 loaded|gone" >&2
    exit 2
    ;;
esac
program=/usr/local/bin/anyway-route
helper='^Core Audio Driver \(Anyway\.driver\)$'

# The card's driver helpers running now, one process ID a line: Core Audio's own (user
# _coreaudiod), never another user's process of the same name.
helpers() {
  /usr/bin/pgrep -U _coreaudiod -f "$helper" || true
}

# Whether process $1 is one of them.
running() {
  for p in $(helpers); do
    [ "$p" = "$1" ] && return 0
  done
  return 1
}

# Whether $1 is root's, neither its group nor others can write it, and it has no ACL. An ACL
# is told by the entry lines ls -lde prints after the first (" 0: ..."), not by the mode's
# last character, which is @ when the path also has an extended attribute.
roots() {
  acl=$(/bin/ls -lde "$1" 2>/dev/null) || return 1
  [ -n "$acl" ] || return 1
  [ "$(printf '%s\n' "$acl" | /usr/bin/wc -l)" -eq 1 ] || return 1
  if printf '%s\n' "$acl" | /usr/bin/grep -q -E ' [0-9]+: '; then return 1; fi
  set -- $(/usr/bin/stat -f '%u %Lp' "$1" 2>/dev/null || echo "x x")
  [ "$1" = 0 ] || return 1
  case "$2" in
    *[!0-7]* | "") return 1 ;;
  esac
  [ $((0$2 & 022)) -eq 0 ]
}

# Whether $1 and every folder above it, up to /, are root's alone.
roots_up() {
  p=$1
  while [ -n "$p" ]; do
    roots "$p" || return 1
    p=${p%/*}
  done
  roots /
}

# The program may be run (as someone other than root): it and every folder above it are
# root's alone.
if roots_up "$program"; then trusted=yes; else trusted=no; fi

# `anyway-route card-version`, as the user at the screen, else as nobody; never as root.
version() {
  console=$(/usr/bin/stat -f %u /dev/console 2>/dev/null || echo 0)
  case "$console" in
    "" | *[!0-9]* | 0) /usr/bin/sudo -u nobody "$program" card-version ;;
    *) /bin/launchctl asuser "$console" /usr/bin/sudo -H -u "#$console" "$program" card-version ;;
  esac
}

# Whether the restart did what is wanted; $1: the helpers from before it.
done_now() {
  for p in $1; do
    running "$p" && return 1
  done
  case "$want" in
    loaded)
      if [ "$trusted" = yes ]; then
        version >/dev/null 2>&1
      else
        [ -n "$(helpers)" ]
      fi
      ;;
    gone) [ -z "$(helpers)" ] ;;
  esac
}

# Up to 10 s for it (a deadline: each look can itself take up to 3 s).
wait_done() {
  end=$(($(/bin/date +%s) + 10))
  while :; do
    done_now "$1" && return 0
    [ "$(/bin/date +%s)" -lt "$end" ] || return 1
    /bin/sleep 0.5
  done
}

# $1: the step that worked, "killall" or "killall -9".
say_done() {
  case "$want" in
    loaded)
      if [ "$trusted" = yes ]; then
        echo "anyway-route: Core Audio restarted ($1). $(version 2>&1 || true)"
      else
        echo "anyway-route: Core Audio restarted ($1), and the card's driver with it; its version was not read ($program or its folder can be written by a user other than root, so it is not run here)."
      fi
      ;;
    gone) echo "anyway-route: Core Audio restarted ($1); the Anyway Card is no longer listed." ;;
  esac
}

# What was seen, for the restart request; $1: the helpers from before the restart.
seen() {
  for p in $1; do
    if running "$p"; then
      echo "Core Audio still runs the old one"
      return
    fi
  done
  if [ -z "$(helpers)" ]; then
    echo "Core Audio has not loaded the Anyway Card's driver"
  elif [ "$trusted" = yes ]; then
    echo "Core Audio runs a driver that is not the one this program is built for ($(version 2>&1 | /usr/bin/head -n 1 || true))"
  else
    echo "its version could not be checked"
  fi
}

say_restart() {
  case "$want" in
    loaded) echo "anyway-route: the Anyway Card's new driver is installed, but $(seen "$before"): restart the Mac to finish the install." ;;
    gone) echo "anyway-route: the Anyway Card's driver is removed, but Core Audio still runs it: restart the Mac to finish the uninstall." ;;
  esac
}

before=$(helpers)
# Core Audio ended (SIGTERM): launchd starts it again at once. Not launchctl kickstart -k,
# which macOS refuses for coreaudiod with System Integrity Protection on (since 14.4), even
# to root.
/usr/bin/killall coreaudiod 2>/dev/null || true
if wait_done "$before"; then
  say_done killall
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
  say_done "killall -9"
  exit 0
fi
say_restart
exit 0

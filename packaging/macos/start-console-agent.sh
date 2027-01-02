#!/bin/sh
# SPDX-License-Identifier: AGPL-3.0-or-later
# Copyright (C) 2026 Chase Fiore

# Starts the launchd agent of the user signed in at the screen: runs start-agent.sh, with the
# arguments given here, as that user. Only when it and every folder above it are root's alone.
# With nobody signed in it says so. Run as root by both installers' postinstalls, from the
# package's own scripts. Never fails an install. docs/packaging/macos.md.

set -u
# Only the system's own commands.
PATH=/usr/bin:/bin:/usr/sbin:/sbin
export PATH
share=/usr/local/share/anyway-route
user=$(/usr/bin/stat -f %Su /dev/console 2>/dev/null || true)
case "$user" in
  "" | root | loginwindow | _mbsetupuser)
    echo "anyway-route: nobody is signed in at the screen; run $share/start-agent.sh as the user who runs it"
    exit 0
    ;;
esac
uid=$(/usr/bin/id -u "$user") || exit 0
# Whether $1 and every folder above it are root's alone (no group or other write, no ACL):
# else another user could change what is run as $user here.
roots_up() {
  p=$1
  while :; do
    # An ACL is told by ls's entry lines (" 0: ..."), not by the mode's last character (@
    # when there is an extended attribute too). ls failing is a refusal.
    acl=$(/bin/ls -lde "${p:-/}" 2>/dev/null) || return 1
    [ -n "$acl" ] || return 1
    [ "$(printf '%s\n' "$acl" | /usr/bin/wc -l)" -eq 1 ] || return 1
    if printf '%s\n' "$acl" | /usr/bin/grep -q -E ' [0-9]+: '; then return 1; fi
    set -- $(/usr/bin/stat -f '%u %Lp' "${p:-/}" 2>/dev/null || echo "x x")
    [ "$1" = 0 ] || return 1
    case "$2" in *[!0-7]* | "") return 1 ;; esac
    [ $((0$2 & 022)) -eq 0 ] || return 1
    [ -n "$p" ] || return 0
    p=${p%/*}
  done
}
if ! roots_up "$share/start-agent.sh"; then
  echo "anyway-route: $share/start-agent.sh or a folder above it can be written by a user other than root, so it is not run; reinstall Anyway Route"
  exit 0
fi
# As that user, in that user's launchd domain.
/bin/launchctl asuser "$uid" /usr/bin/sudo -H -u "$user" /bin/sh "$share/start-agent.sh" "$@" ||
  echo "anyway-route: the agent was not started; run $share/start-agent.sh as $user"
exit 0

#!/bin/sh
# SPDX-License-Identifier: AGPL-3.0-or-later
# Copyright (C) 2026 Chase Fiore

# Puts Anyway Route's launchd agent in place for the user who runs this, and
# (re)starts it: ~/Library/LaunchAgents/audio.anyway.route.plist, running
# /usr/local/bin/anyway-route from login, output in
# ~/Library/Logs/anyway-route/output.log. Installed by the .pkg into
# /usr/local/share/anyway-route and run by its postinstall for the user at the
# screen; any other user of the Mac runs it once to have it too.

set -eu
label=audio.anyway.route
bin=/usr/local/bin/anyway-route
src=/usr/local/share/anyway-route/launchd/$label.plist
plist="$HOME/Library/LaunchAgents/$label.plist"
uid=$(id -u)

# scripts/install.sh's agent has the same label: this one replaces it (its program in
# ~/.local/bin stays, unused; remove it with install.sh --uninstall before, or rm after).
if [ -f "$plist" ] && ! grep -q "<string>$bin</string>" "$plist"; then
  echo "Replacing the Anyway Route agent of an earlier install (scripts/install.sh) with this one."
  echo "  Its program is left where it was; remove it by hand if it is not used."
fi
# Homebrew's service (brew services start anyway-route) has a label of its own, so this
# agent does not replace it: both would run, the second engine would stop at once (one
# engine to a patch file), and launchd would start it again every few seconds for good.
brew_label=homebrew.mxcl.anyway-route
if [ -f "$HOME/Library/LaunchAgents/$brew_label.plist" ] ||
  launchctl print "gui/$uid/$brew_label" >/dev/null 2>&1; then
  echo "Homebrew's Anyway Route service is also set to run for this user. Two engines cannot" >&2
  echo "  share one patch file: keep one. To keep this one: brew services stop anyway-route" >&2
  echo "  To keep Homebrew's: launchctl bootout gui/$uid/$label; rm \"$plist\"" >&2
fi
mkdir -p "$HOME/Library/LaunchAgents" "$HOME/Library/Logs/anyway-route"
home_escaped=$(printf '%s' "$HOME" | sed 's/[&|\\]/\\&/g')
sed -e "s|HOME_FOLDER|$home_escaped|g" -e "s|PROGRAM_PATH|$bin|g" "$src" >"$plist.new"
mv -f "$plist.new" "$plist"
launchctl bootout "gui/$uid/$label" >/dev/null 2>&1 || true
# bootout returns before the job is gone; bootstrap again until it takes.
i=0
until launchctl bootstrap "gui/$uid" "$plist" 2>/dev/null; do
  i=$((i + 1))
  if [ "$i" -ge 10 ]; then
    echo "launchd did not take the agent: launchctl bootstrap gui/$uid $plist" >&2
    exit 1
  fi
  sleep 1
done
echo "Started Anyway Route as a launchd agent of $(id -un). Its output, with the routing page's address:"
echo "  grep 'web:' ~/Library/Logs/anyway-route/output.log"

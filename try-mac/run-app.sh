#!/bin/bash
# SPDX-License-Identifier: AGPL-3.0-or-later
# Copyright (C) 2026 Chase Fiore
# Try only (branch try/desktop-mac): the real app in its bundle on the real engine, on loopback only,
# on a throwaway macOS runner with a desktop. Usage: run-app.sh ENGINE APP SHOTS
set -u
engine=$1 app=$2 shots=$3
mkdir -p "$shots"
state=$(mktemp -d)
elog=$state/engine.log
t() { echo "    \$ $*"; "$@" 2>&1 | sed 's/^/      /' | head -${LINES_MAX:-25}; true; }
shot() { screencapture -x "$shots/$1.png" && echo "picture $1.png ($(sips -g pixelWidth -g pixelHeight "$shots/$1.png" | tail -2 | awk '{print $2}' | paste -sd x -))" || echo "screencapture failed for $1"; }
engine_up() {
  "$engine" run --interface 127.0.0.1 --no-announce --discovery sap --card null --ptp never --state-dir "$state" >>"$elog" 2>&1 &
  epid=$!
  for i in $(seq 1 40); do lsof -nP -iTCP:65000 -sTCP:LISTEN >/dev/null 2>&1 && break; sleep 1; done
  echo "engine pid $epid: 65000 listening=$(lsof -nP -iTCP:65000 -sTCP:LISTEN >/dev/null 2>&1 && echo yes || echo no) 8080 listening=$(lsof -nP -iTCP:8080 -sTCP:LISTEN >/dev/null 2>&1 && echo yes || echo no)"
}
state_of_app() {
  echo "--- $1"
  pgrep -x anyway-desktop | sed 's/^/  app pid /'
  t lsappinfo info -only name -only bundleid -only visible "$(lsappinfo find bundleid=audio.anyway.desktop 2>/dev/null)"
  echo "  windows: $(osascript -e 'tell application "System Events" to tell process "anyway-desktop" to get name of every window' 2>&1 | head -2)"
}
echo "macOS $(sw_vers -productVersion) $(uname -m); display:"; system_profiler SPDisplaysDataType 2>/dev/null | grep -E "Resolution|Display Type" | head -3
echo "--- dark mode"
t osascript -e 'tell application "System Events" to tell appearance preferences to set dark mode to true'
defaults read -g AppleInterfaceStyle 2>&1 | sed 's/^/  style: /'
sleep 2; shot mac-0-desktop
echo "--- permission to script the desktop"
t osascript -e 'tell application "System Events" to get name of every process whose background only is false'

echo "=== engine up, app opened"
engine_up
head -8 "$elog" | sed 's/^/  engine: /'
t open -a "$app" --args --engine 127.0.0.1
sleep 20
state_of_app "engine up"
shot mac-1-engine-up

echo "=== menu bar icon (status items)"
t osascript -e 'tell application "System Events" to tell process "anyway-desktop" to get {name, description} of every menu bar item of menu bar 2'
t osascript -e 'tell application "System Events" to tell process "anyway-desktop" to click menu bar item 1 of menu bar 2'
sleep 2; shot mac-2-tray-menu
t osascript -e 'tell application "System Events" to tell process "anyway-desktop" to get name of every menu item of menu 1 of menu bar item 1 of menu bar 2'
t osascript -e 'tell application "System Events" to key code 53'
sleep 1

echo "=== engine stopped"
kill "$epid"; wait "$epid" 2>/dev/null
sleep 12; state_of_app "engine stopped, 12 s"; shot mac-3-engine-stopped-12s
sleep 30; state_of_app "engine stopped, 42 s"; shot mac-4-engine-stopped-42s
echo "=== engine back"
engine_up
sleep 20; state_of_app "engine back, 20 s"; shot mac-5-engine-back

echo "=== notifications, as far as the system shows them"
t log show --last 6m --info --style compact --predicate 'eventMessage CONTAINS[c] "audio.anyway.desktop" AND (process == "usernoted" OR process == "NotificationCenter" OR process == "UserNotificationCenter" OR subsystem CONTAINS "UserNotifications")'
t defaults read com.apple.ncprefs apps
LINES_MAX=60 t sh -c 'sqlite3 "$HOME/Library/Group Containers/group.com.apple.usernoted/db2/db" "select app_id, hex(substr(data,1,0)) from app" 2>&1 | head'
t sh -c 'ls -la "$HOME/Library/Group Containers/group.com.apple.usernoted/db2/" 2>&1'

echo "=== close the window, open it again as a click on the Dock icon does"
t osascript -e 'tell application "System Events" to tell process "anyway-desktop" to keystroke "w" using command down'
sleep 3; state_of_app "window closed"; shot mac-6-window-closed
t open -a "$app"
sleep 5; state_of_app "after open -a"; shot mac-7-reopened

echo "=== Quit from the tray menu"
t osascript -e 'tell application "System Events" to tell process "anyway-desktop" to click menu bar item 1 of menu bar 2'
sleep 1
t osascript -e 'tell application "System Events" to tell process "anyway-desktop" to click (first menu item of menu 1 of menu bar item 1 of menu bar 2 whose name starts with "Quit")'
sleep 4; state_of_app "after Quit"
if pgrep -x anyway-desktop >/dev/null; then
  echo "tray Quit did not end it; the menu's own: File, Quit"
  t osascript -e 'tell application "System Events" to tell process "anyway-desktop" to click (first menu item of menu 1 of menu bar item "File" of menu bar 1 whose name starts with "Quit")'
  sleep 4; state_of_app "after File, Quit"
fi
shot mac-8-after-quit
echo "engine still running after the app quit: $(kill -0 "$epid" 2>/dev/null && echo yes || echo no)"
kill "$epid" 2>/dev/null; pgrep -x anyway-desktop | xargs -I{} kill {} 2>/dev/null
tail -5 "$elog" | sed 's/^/  engine: /'
exit 0

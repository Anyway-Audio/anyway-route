#!/bin/bash
# SPDX-License-Identifier: AGPL-3.0-or-later
# Copyright (C) 2026 Chase Fiore
# Try only (branch try/desktop-mac): the unsigned product archive on a throwaway macOS runner:
# beta.6's package, then ours over it with chosen parts, then the app's removal. Not for a Mac in use.
# Usage: run-installer.sh BETA6.pkg OURS.pkg
set -u
b6=$1 ours=$2 built=${3:-}
fails=0
ok() { echo "  ok    $1"; }
bad() { echo "  FAIL  $1"; fails=$((fails+1)); }
check() { if eval "$1"; then ok "$2"; else bad "$2"; fi; }
routes="$HOME/Library/Application Support/Anyway Route"
engines() { pgrep -x anyway-route | paste -sd, -; }
up() { lsof -nP -iTCP:65000 -sTCP:LISTEN >/dev/null 2>&1; }
waitup() { for i in $(seq 1 40); do up && return 0; sleep 1; done; return 1; }
agent_count() { launchctl print "gui/$(id -u)" 2>/dev/null | grep -c -E "^\s+[0-9-]+\s+[0-9-]+\s+audio.anyway.route$|audio.anyway.route =>|\"audio.anyway.route\"" ; }
state() {
  echo "  --- $1"
  echo "  program sha256: $(shasum -a 256 /usr/local/bin/anyway-route 2>/dev/null | cut -c1-16) (built here: ${built:+$(shasum -a 256 "$built" | cut -c1-16)}; beta.6's: ${b6sha:-?})"
  echo "  engine pids: $(engines)  65000 listening: $(up && echo yes || echo no)  version: $(/usr/local/bin/anyway-route --version 2>&1 | head -1)"
  echo "  receipts: $(pkgutil --pkgs | grep -E 'audio.anyway' | paste -sd' ' -)"
  echo "  app: $( [ -d /Applications/Anyway.app ] && /usr/libexec/PlistBuddy -c 'Print :CFBundleShortVersionString' /Applications/Anyway.app/Contents/Info.plist || echo none)"
  echo "  agent files: $(ls "$HOME/Library/LaunchAgents" | grep -i anyway | paste -sd' ' -)"
  echo "  launchd entries named audio.anyway.route: $(launchctl list | grep -c 'audio.anyway.route$')"
  echo "  routes folder: $(ls "$routes" 2>/dev/null | paste -sd' ' -)"
}
dups() { for p in $(pkgutil --pkgs | grep audio.anyway); do pkgutil --files "$p" | sort; done | grep -v '/$' | uniq -d | head; }
choices() { # app engine -> xml file
  f=$(mktemp)
  cat >"$f" <<XML
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0"><array>
<dict><key>attributeSetting</key><integer>$1</integer><key>choiceAttribute</key><string>selected</string><key>choiceIdentifier</key><string>app</string></dict>
<dict><key>attributeSetting</key><integer>$2</integer><key>choiceAttribute</key><string>selected</string><key>choiceIdentifier</key><string>engine</string></dict>
</array></plist>
XML
  echo "$f"
}
inst() { echo "  \$ installer -pkg $(basename "$1") ${2:+(choices app=$3 engine=$4)}"; if [ -n "${2:-}" ]; then sudo installer -pkg "$1" -applyChoiceChangesXML "$2" -target / 2>&1 | sed 's/^/      /'; else sudo installer -pkg "$1" -target / 2>&1 | sed 's/^/      /'; fi; echo "  installer exit ${PIPESTATUS[0]}"; }

echo "macOS $(sw_vers -productVersion) $(uname -m); console user: $(stat -f %Su /dev/console)"
echo "== the network is closed to PTP and multicast first (pf), because the agent of the packages runs on every interface"
printf 'block out quick on ! lo0 proto udp to port { 319, 320 }\nblock out quick on ! lo0 to 224.0.0.0/4\n' | sudo pfctl -f - -e 2>&1 | sed 's/^/  /'
sudo pfctl -sr 2>&1 | sed 's/^/  rule: /'
state "before anything"
check '[ ! -e /usr/local/bin/anyway-route ] && [ ! -d /Applications/Anyway.app ]' "nothing of Anyway on the machine first"

echo "== beta.6's package"
pkgutil --check-signature "$b6" 2>&1 | head -4 | sed 's/^/  /'
inst "$b6"
waitup; state "beta.6 installed"
check 'up' "beta.6's engine answers on 65000"
check '[ $(engines | tr , " " | wc -w) -eq 1 ]' "one engine process"
mkdir -p "$routes"; echo "my route" >"$routes/test-route.txt"
sleep 3
before=$(cd "$routes" && ls | sort | paste -sd' ' -); echo "  routes before: $before"
pid6=$(engines); b6sha=$(shasum -a 256 /usr/local/bin/anyway-route | cut -c1-16)

echo "== ours over beta.6, engine only (the app not chosen)"
x=$(choices 0 1); sudo installer -pkg "$ours" -target / -showChoiceChangesXML 2>/dev/null | sed -n 1,25p | sed 's/^/  default choices: /' | head -30
inst "$ours" "$x" 0 1; waitup; state "engine-only update"
check '[ ! -d /Applications/Anyway.app ]' "the app was not brought in unasked"
check 'up' "the engine answers"
check '[ $(engines | tr , " " | wc -w) -eq 1 ]' "one engine process, not two"
check '[ -f "$routes/test-route.txt" ]' "routes kept"
echo "  engine pid before $pid6, after $(engines)"
check '[ -z "$(dups)" ]' "no file in two receipts"
check '[ "$(shasum -a 256 /usr/local/bin/anyway-route | cut -c1-16)" != "$b6sha" ]' "the program was replaced (not beta.6's)"

echo "== adding the app later (the engine is not chosen)"
pid_e=$(engines)
x=$(choices 1 0); inst "$ours" "$x" 1 0; state "app added"
check '[ -d /Applications/Anyway.app ]' "the app is there"
check '[ "$(engines)" = "$pid_e" ]' "the engine went on, the same process ($pid_e)"
check '[ "$(/usr/libexec/PlistBuddy -c "Print :CFBundleIdentifier" /Applications/Anyway.app/Contents/Info.plist)" = audio.anyway.desktop ]' "the app's identifier"
"/Applications/Anyway.app/Contents/MacOS/anyway-desktop" --version 2>&1 | head -1 | sed 's/^/  app: /'

echo "== ours again, every part (an update over itself)"
inst "$ours"; waitup; state "all parts over themselves"
check 'up' "the engine answers"
check '[ $(engines | tr , " " | wc -w) -eq 1 ]' "one engine process"
check '[ "$(launchctl list | grep -c "audio.anyway.route$")" = 1 ]' "one launchd entry"
check '[ -z "$(dups)" ]' "no file in two receipts"
check '[ -f "$routes/test-route.txt" ]' "routes kept"
echo "  /usr/local/bin: $(ls /usr/local/bin | grep -i anyway | paste -sd' ' -); /Applications: $(ls /Applications | grep -i anyway | paste -sd' ' -)"

echo "== uninstall the app only"
pid_e=$(engines)
sudo sh /usr/local/share/anyway-route/uninstall.sh app 2>&1 | sed 's/^/  /'
state "app removed"
check '[ ! -d /Applications/Anyway.app ]' "the app is gone"
check '[ "$(engines)" = "$pid_e" ] && up' "the engine goes on, the same process ($pid_e)"
check '[ -f "$routes/test-route.txt" ]' "routes kept"
check 'pkgutil --pkgs | grep -q audio.anyway.route.pkg' "the engine's receipt stays"
check '! pkgutil --pkgs | grep -q audio.anyway.desktop.pkg' "the app's receipt is gone"

echo "== uninstall the engine too"
sudo sh /usr/local/share/anyway-route/uninstall.sh engine 2>&1 | sed 's/^/  /'
sleep 3; state "engine removed"
check '[ -z "$(engines)" ] && ! up' "the engine stopped"
check '[ ! -e /usr/local/bin/anyway-route ]' "the program is gone"
check '[ -f "$routes/test-route.txt" ]' "routes still kept"
check '[ -z "$(ls "$HOME/Library/LaunchAgents" | grep -i anyway)" ]' "no agent file left"
echo "$fails check(s) failed"
exit 0

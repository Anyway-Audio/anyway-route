#!/bin/sh
# SPDX-License-Identifier: AGPL-3.0-or-later
# Copyright (C) 2026 Chase Fiore

# What can be checked of the macOS installer (build-product.sh, docs/packaging/macos.md) on a
# machine that is not a Mac: the parts the packages are made from (KIT mode: no pkgbuild), that no
# file is in two of them, the Distribution file, the scripts' syntax, and start-agent.sh's choices
# (plain or card template, nothing restarted for nothing) with launchctl and PlistBuddy replaced
# by stand-ins. NOT checked here: pkgbuild, productbuild, the installer itself, launchd, Core Audio.
# Usage: sh packaging/macos/test-product.sh
set -eu
here=$(cd "$(dirname "$0")" && pwd)
repo=$(cd "$here/../.." && pwd)
t=$(mktemp -d)
trap 'rm -rf "$t"' EXIT
fail() { echo "test-product.sh: $*" >&2; exit 1; }

# --- Stand-ins for what the release builds.
mkdir -p "$t/docs" "$t/driver/Contents/MacOS"
for f in LICENSE README.md CHANGELOG.md COMMERCIAL.md TRADEMARKS.md THIRD-PARTY-NOTICES.txt; do echo "$f" >"$t/docs/$f"; done
printf '#!/bin/sh\necho "anyway-route 0.1.0-test"\n' >"$t/anyway-route"
: >"$t/driver/Contents/MacOS/Anyway"
echo 'audio.anyway.card' >"$t/driver/Contents/Info.plist"
sh "$here/make-stub-app.sh" 0.1.0-test "$t" >/dev/null
[ "$("$t/Anyway.app/Contents/MacOS/anyway-desktop" --version)" = "anyway-desktop 0.1.0-test" ] || fail "the stub app"
xmllint --noout "$t/Anyway.app/Contents/Info.plist"

# --- The parts, with the card and without.
echo "app notices" >"$t/app-notices"; export APP_NOTICES="$t/app-notices"
KIT="$t/kit" DRIVER="$t/driver" sh "$here/build-product.sh" 0.1.0-test "$t/anyway-route" "$t/Anyway.app" "$t/docs" - >/dev/null
KIT="$t/kit-nocard" sh "$here/build-product.sh" 0.1.0-test "$t/anyway-route" "$t/Anyway.app" "$t/docs" - >/dev/null
for k in kit kit-nocard; do
  xmllint --noout "$t/$k/Distribution.xml" "$t/$k/app.plist"
  if grep -q '@[A-Z]*@' "$t/$k/Distribution.xml"; then fail "$k: a placeholder is left"; fi
done
xmllint --noout "$t/kit/card.plist"

# No file in two components: nothing is installed twice, and an update has one owner for each.
(cd "$t/kit" && for r in root-app root-engine root-card; do (cd "$r" && find . -type f -o -type l | sed "s|^\./|$r:|" | sed "s|^$r:|:|"); done | sort | uniq -d) >"$t/dups"
[ ! -s "$t/dups" ] || { cat "$t/dups"; fail "a file is in two components"; }
[ -f "$t/kit/root-card/Library/Audio/Plug-Ins/HAL/Anyway.driver/Contents/MacOS/Anyway" ] || fail "no driver in the card part"
[ ! -e "$t/kit/root-engine/Library" ] && [ ! -e "$t/kit/root-app/Library" ] || fail "a driver outside the card part"
[ -x "$t/kit/root-engine/usr/local/bin/anyway-route" ] || fail "no program in the engine part"
[ -x "$t/kit/root-app/Applications/Anyway.app/Contents/MacOS/anyway-desktop" ] || fail "no app in the app part"
[ ! -e "$t/kit-nocard/root-card" ] || fail "a card part without a driver"
for f in start-agent.sh uninstall.sh; do [ -x "$t/kit/root-engine/usr/local/share/anyway-route/$f" ] || fail "no $f"; done
# The engine never touches the card or the app, the card never the app: by what their scripts name.
if grep -l 'coreaudiod\|Anyway.driver' "$t/kit/scripts-engine/"* 2>/dev/null; then fail "an engine script touches Core Audio or the driver"; fi
if grep -l '/Applications\|Anyway.app' "$t/kit/scripts-engine/"* "$t/kit/scripts-card/"* 2>/dev/null; then fail "a script touches the app"; fi
[ ! -e "$t/kit/scripts-app" ] || fail "the app has scripts"
for s in "$t"/kit/scripts-*/* "$t/kit/root-engine/usr/local/share/anyway-route/"*.sh; do
  [ "${s##*/}" = with-driver ] && continue # a sign for the preinstall, not a script
  [ -x "$s" ] || fail "$s is not executable"
  sh -n "$s" || fail "$s: syntax"
done
# The card is put in as the single package puts it: its preinstall (the driver kept aside), its
# put-back and its checked restart of Core Audio are the same files, not copies that can drift.
c=$t/kit/scripts-card
cmp -s "$c/preinstall" "$here/scripts/preinstall" || fail "the card's preinstall is not the single package's"
[ -f "$c/with-driver" ] || fail "the card's preinstall is not told there is a driver"
for f in put-back-driver.sh restart-core-audio.sh start-console-agent.sh; do
  cmp -s "$c/$f" "$here/$f" || fail "no $f, or another one, in the card's scripts"
done
cmp -s "$t/kit/scripts-engine/start-console-agent.sh" "$here/start-console-agent.sh" || fail "no start-console-agent.sh in the engine's scripts"
for w in put-back-driver.sh 'restart-core-audio.sh" loaded' start-console-agent.sh; do
  grep -q -F "$w" "$c/postinstall" || fail "the card's postinstall does not run $w"
done
# The two templates: plain, and for the card.
l=$t/kit/root-engine/usr/local/share/anyway-route/launchd
grep -q -- '--card' "$l/audio.anyway.route.plist" && fail "the plain template names a card"
awk '/<string>run<\/string>/ { r = 1; next } r == 1 && /<string>--card<\/string>/ { r = 2; next } r == 2 && /<string>virtual<\/string>/ { ok = 1 } END { exit ok ? 0 : 1 }' \
  "$l/audio.anyway.route.card.plist" || fail "the card template does not run --card virtual"
# The Distribution file: three choices, each with its package, the card's follows the engine.
d=$t/kit/Distribution.xml
for c in app engine card; do grep -q "<choice id=\"$c\"" "$d" && grep -q "<line choice=\"$c\"/>" "$d" || fail "no choice $c"; done
for id in audio.anyway.desktop.pkg audio.anyway.route.pkg audio.anyway.card.pkg; do grep -q "<pkg-ref id=\"$id\" version=\"0.1.0-test\"" "$d" || fail "no pkg-ref $id"; done
[ "$(grep -c 'start_selected="true"' "$d")" = 3 ] || fail "not every choice is on by default"
grep -q 'choices.card.selected' "$d" || fail "the engine does not follow the card"
n=$t/kit-nocard/Distribution.xml
sed '/<!--/,/-->/d' "$n" >"$n.nc"
grep -q 'card' "$n.nc" && fail "the Distribution without a card still names it: $(grep -n card "$n.nc")"
grep -q '<choice id="engine"' "$n" || fail "no engine choice without a card"
echo "test-product.sh: the parts: three components, no file in two, Distribution sound, scripts parse"

# --- start-agent.sh with stand-ins (paths moved into $t).
mkdir -p "$t/bin" "$t/fs/usr/local/share/anyway-route/launchd" "$t/fs/Library/Audio/Plug-Ins/HAL" "$t/home"
cat >"$t/bin/PlistBuddy" <<'SH'
#!/bin/sh
# Print :CFBundleIdentifier "FILE" -> the first word of the file (the stand-in's plist)
for last; do :; done
head -n 1 "$last"
SH
cat >"$t/bin/launchctl" <<'SH'
#!/bin/sh
echo "launchctl $*" >>"$T/calls"
case "$1" in
  print) [ -e "$T/loaded" ] ;;
  bootout) rm -f "$T/loaded" ;;
  bootstrap) : >"$T/loaded" ;;
esac
SH
chmod +x "$t/bin/PlistBuddy" "$t/bin/launchctl"
sed -e "s|/usr/local/|$t/fs/usr/local/|g" -e "s|/Library/Audio|$t/fs/Library/Audio|g" -e "s|/usr/libexec/PlistBuddy|$t/bin/PlistBuddy|g" \
  "$here/start-agent.sh" >"$t/start-agent.sh"
run_agent() { : >"$t/calls"; env PATH="$t/bin:$PATH" T="$t" HOME="$t/home" sh "$t/start-agent.sh" "$@" 2>&1; }
plist=$t/home/Library/LaunchAgents/audio.anyway.route.plist
cp "$l/audio.anyway.route.plist" "$t/fs/usr/local/share/anyway-route/launchd/"
cp "$l/audio.anyway.route.card.plist" "$t/fs/usr/local/share/anyway-route/launchd/"
run_agent >/dev/null
grep -q -- '--card' "$plist" && fail "no card on the Mac, yet the agent names it"
grep -q bootstrap "$t/calls" || fail "the agent was not started"
# The card arrives; the agent is changed over, once; a second run changes nothing.
mkdir -p "$t/fs/Library/Audio/Plug-Ins/HAL/Anyway.driver/Contents"
echo audio.anyway.card >"$t/fs/Library/Audio/Plug-Ins/HAL/Anyway.driver/Contents/Info.plist"
run_agent --if-changed >/dev/null
grep -q -- '--card' "$plist" || fail "the card is there, the agent does not run on it"
grep -q bootout "$t/calls" || fail "the agent was not restarted for the card"
out=$(run_agent --if-changed)
grep -q 'bootout\|bootstrap' "$t/calls" && fail "an agent that is up to date was restarted: $(cat "$t/calls")"
case "$out" in *"up to date"*) ;; *) fail "not said: up to date ($out)" ;; esac
# Without --if-changed (the engine's own install) it is restarted, for the new program.
run_agent >/dev/null
grep -q bootout "$t/calls" || fail "the engine's install did not restart the agent"
# The engine of the single package before (no card template): the plain one it has is used.
rm -f "$t/fs/usr/local/share/anyway-route/launchd/audio.anyway.route.card.plist"
run_agent >/dev/null
grep -q -- '--card' "$plist" && fail "no card template, yet the agent names the card"
echo "test-product.sh: start-agent.sh: plain, card, nothing restarted for nothing, an old layout"
echo "test-product.sh: passed (NOT checked: pkgbuild, productbuild, the installer, launchd, Core Audio)"

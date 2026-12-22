#!/bin/sh
# SPDX-License-Identifier: AGPL-3.0-or-later
# Copyright (C) 2026 Chase Fiore

# Tests restart-core-audio.sh without touching the system: a copy of it whose commands
# (launchctl, pgrep, kill, killall, sleep, anyway-route) are stand-ins in a folder of the test's
# own, which play a Core Audio whose driver helper is restarted, survives, or survives until it
# is killed. Never run as root, and nothing outside that folder is written.
#   sh packaging/macos/test-restart-core-audio.sh

set -eu
[ "$(id -u)" != 0 ] || { echo "not as root: this test needs no privilege" >&2; exit 1; }
here=$(cd "$(dirname "$0")" && pwd)
base=$(mktemp -d)
trap 'rm -rf "$base"' EXIT
failures=0

# A world for one case: $1 the case's name. The stand-ins read and write files in $w/state:
#   helpers           the helper process IDs pgrep finds now
#   after-kickstart   what helpers becomes after a kickstart (absent: unchanged)
#   after-kill        what helpers becomes after kill -9 of a helper (absent: unchanged)
#   kickstart-fails   launchctl kickstart fails
#   loads             the driver Core Audio runs is this program's once the helpers are new
#   calls             every call, one a line
world() {
  w="$base/$1"
  mkdir -p "$w/bin" "$w/state"
  : >"$w/state/calls"
  cat >"$w/bin/launchctl" <<EOF
#!/bin/sh
echo "launchctl \$*" >>"$w/state/calls"
if [ "\$1" = asuser ]; then
  shift 2
  exec "\$@"
fi
[ ! -f "$w/state/kickstart-fails" ] || exit 1
[ ! -f "$w/state/after-kickstart" ] || cp "$w/state/after-kickstart" "$w/state/helpers"
EOF
  cat >"$w/bin/pgrep" <<EOF
#!/bin/sh
echo "pgrep \$*" >>"$w/state/calls"
[ -s "$w/state/helpers" ] || exit 1
cat "$w/state/helpers"
EOF
  cat >"$w/bin/kill" <<EOF
#!/bin/sh
echo "kill \$*" >>"$w/state/calls"
[ ! -f "$w/state/after-kill" ] || cp "$w/state/after-kill" "$w/state/helpers"
EOF
  cat >"$w/bin/killall" <<EOF
#!/bin/sh
echo "killall \$*" >>"$w/state/calls"
EOF
  cat >"$w/bin/sudo" <<EOF
#!/bin/sh
echo "sudo \$*" >>"$w/state/calls"
if [ "\$1" = -H ]; then
  echo "with home" >>"$w/state/calls"
  shift
fi
[ "\$1" = -u ] || exit 1
echo "as \$2" >>"$w/state/calls"
shift 2
exec "\$@"
EOF
  cat >"$w/bin/stat" <<EOF
#!/bin/sh
# stat -f FORMAT PATH: the console's owner, or a path's "owner mode".
for a; do f=\$a; done
case "\$f" in
  /dev/console) cat "$w/state/console" 2>/dev/null || echo 501 ;;
  *)
    if [ -f "$w/state/owner-mode" ]; then cat "$w/state/owner-mode"; exit 0; fi
    line=\$(grep "^\$f " "$w/state/owners" 2>/dev/null | head -n 1)
    if [ -n "\$line" ]; then echo "\${line#* }"; else echo "0 755"; fi
    ;;
esac
EOF
  cat >"$w/bin/ls" <<EOF
#!/bin/sh
# ls -lde PATH: as macOS prints it. A path in acl: a + after the mode and an entry line;
# in acl-xattr: an @ after the mode (an extended attribute too), then the entry line; in
# ls-fails: an error.
for a; do f=\$a; done
if grep -q -x -F "\$f" "$w/state/ls-fails" 2>/dev/null; then echo "ls: \$f: Permission denied" >&2; exit 1; fi
if grep -q -x -F "\$f" "$w/state/acl" 2>/dev/null; then
  echo "drwxr-xr-x+ 2 root wheel 64 Jan 1 00:00 \$f"
  echo " 0: group:everyone allow add_file,add_subdirectory"
elif grep -q -x -F "\$f" "$w/state/acl-xattr" 2>/dev/null; then
  echo "drwxr-xr-x@ 2 root wheel 64 Jan 1 00:00 \$f"
  echo " 0: group:everyone allow add_file,add_subdirectory"
else
  echo "drwxr-xr-x  2 root wheel 64 Jan 1 00:00 \$f"
fi
EOF
  # The real wc and grep, behind names of the test's own (the guard below wants every
  # absolute command stood in for).
  printf '#!/bin/sh\nexec /usr/bin/wc "$@"\n' >"$w/bin/wc"
  printf '#!/bin/sh\nexec /usr/bin/grep "$@"\n' >"$w/bin/grep"
  echo 0 >"$w/state/clock"
  cat >"$w/bin/date" <<EOF
#!/bin/sh
# date +%s: a clock that moves on 1 s at each look.
t=\$(cat "$w/state/clock")
echo \$((t + 1)) >"$w/state/clock"
echo "\$t"
EOF
  cat >"$w/bin/sleep" <<EOF
#!/bin/sh
EOF
  cat >"$w/bin/anyway-route" <<EOF
#!/bin/sh
echo "anyway-route \$*" >>"$w/state/calls"
if [ -f "$w/state/loads" ]; then
  echo "Anyway Card driver: 0.1.0 layout 3-3: the one this program is built for (layout 3)"
  exit 0
fi
echo "Anyway Card driver: 0.1.0 layout 2-2: not the one this program is built for (layout 3)"
exit 1
EOF
  chmod 0755 "$w/bin/"*
  # The script, its commands pointed at the stand-ins; every absolute command it runs must
  # be one of them, or the case stops before it runs.
  sed -e "s|/bin/launchctl|$w/bin/launchctl|g" -e "s|/usr/bin/pgrep|$w/bin/pgrep|g" \
    -e "s|/bin/kill |$w/bin/kill |g" -e "s|/usr/bin/killall|$w/bin/killall|g" \
    -e "s|/bin/sleep|$w/bin/sleep|g" -e "s|/usr/bin/sudo|$w/bin/sudo|g" -e "s|/usr/bin/stat|$w/bin/stat|g" -e "s|/bin/date|$w/bin/date|g" -e "s|/bin/ls|$w/bin/ls|g" -e "s|/usr/bin/wc|$w/bin/wc|g" -e "s|/usr/bin/grep|$w/bin/grep|g" -e "s|^program=/usr/local/bin/anyway-route$|program=$w/bin/anyway-route|" \
    "$here/restart-core-audio.sh" >"$w/script.sh"
  left=$(sed -e "s|$w/bin/||g" "$w/script.sh" | grep -n -E '(^|[^A-Za-z0-9_./-])/(usr/)?s?bin/' | grep -v -E '/bin/sh|^[0-9]+:#' || true)
  if [ -n "$left" ]; then
    echo "FAIL $1: commands not stood in for: $left"
    exit 1
  fi
}

run() {
  out=$(sh "$w/script.sh" "$1" 2>&1) && status=0 || status=$?
}

check() {
  # $1 case, $2 what, then the test
  name=$1 what=$2
  shift 2
  if "$@"; then
    echo "ok   $name: $what"
  else
    echo "FAIL $name: $what"
    echo "     output: $out"
    echo "     calls: $(tr '\n' ';' <"$w/state/calls")"
    failures=$((failures + 1))
  fi
}

has() { printf '%s\n' "$out" | grep -q -- "$1"; }
called() { grep -q -- "$1" "$w/state/calls"; }
not_called() { ! grep -q -- "$1" "$w/state/calls"; }
is() { [ "$1" = "$2" ]; }

# 1. An upgrade: the helper is started again with the new driver.
world restarted
echo 501 >"$w/state/helpers"
echo 777 >"$w/state/after-kickstart"
: >"$w/state/loads"
run loaded
check restarted "exits 0" is "$status" 0
check restarted "Core Audio restarted with kickstart -k" called "launchctl kickstart -k system/com.apple.audio.coreaudiod"
check restarted "the driver's version read" called "anyway-route card-version"
check restarted "says it is loaded" has "Core Audio restarted. Anyway Card driver: 0.1.0 layout 3-3"
check restarted "nothing killed" not_called "kill"

# 2. The old helper survives the restart, and goes with SIGKILL.
world survives
echo 501 >"$w/state/helpers"
: >"$w/state/after-kill"
: >"$w/state/loads"
run loaded
check survives "exits 0" is "$status" 0
check survives "the old helper killed once" is "$(grep -c '^kill -9 501$' "$w/state/calls")" 1
check survives "and Core Audio" called "killall -9 coreaudiod"
check survives "then loaded" has "Core Audio restarted."
check survives "no restart asked" is "$(printf '%s' "$out" | grep -c 'restart the Mac')" 0

# 3. Nothing helps: the install finishes and asks for a restart.
world stuck
echo 501 >"$w/state/helpers"
run loaded
check stuck "exits 0" is "$status" 0
check stuck "asks for a restart of the Mac" has "restart the Mac to finish the install"
check stuck "killed once only" is "$(grep -c '^kill -9' "$w/state/calls")" 1
check stuck "the version is not read while the old helper runs" is "$(grep -c '^anyway-route card-version' "$w/state/calls")" 0

# 4. A new helper, but a driver of another layout (the old one still on disk, say).
world other-layout
echo 501 >"$w/state/helpers"
echo 777 >"$w/state/after-kickstart"
run loaded
check other-layout "asks for a restart of the Mac" has "restart the Mac to finish the install"
looks=$(grep -c '^anyway-route card-version' "$w/state/calls")
check other-layout "bounded by a 10 s deadline a try, not by a count of looks" is "$([ "$looks" -ge 2 ] && [ "$looks" -le 22 ] && echo yes)" yes

# 5. A first install: no helper before.
world first
echo 777 >"$w/state/after-kickstart"
: >"$w/state/loads"
run loaded
check first "loaded" has "Core Audio restarted."
check first "nothing killed" not_called "kill"

# 6. Core Audio cannot be restarted.
world refused
: >"$w/state/kickstart-fails"
run loaded
check refused "exits 0" is "$status" 0
check refused "asks for a restart of the Mac" has "restart the Mac to finish the install"

# 7. An uninstall: the helper goes.
world gone
echo 501 >"$w/state/helpers"
: >"$w/state/after-kickstart"
run gone
check gone "says the card is no longer listed" has "no longer listed"
check gone "the version is not asked" not_called "anyway-route"

# 8. An uninstall whose helper survives everything.
world gone-stuck
echo 501 >"$w/state/helpers"
run gone
check gone-stuck "asks for a restart of the Mac" has "restart the Mac to finish the uninstall"

# 9. The version is read as the user at the screen, never as root.
world as-user
echo 501 >"$w/state/helpers"
echo 777 >"$w/state/after-kickstart"
: >"$w/state/loads"
run loaded
check as-user "read through launchctl asuser" called "launchctl asuser 501"
check as-user "as uid 501, not root" called "as #501"
check as-user "with that user's home" called "with home"
check as-user "only Core Audio's own helpers are looked for" called "pgrep -U _coreaudiod"
check as-user "loaded" has "Core Audio restarted."

# 10. Nobody at the screen: read as nobody.
world nobody
echo 0 >"$w/state/console"
echo 777 >"$w/state/after-kickstart"
: >"$w/state/loads"
run loaded
check nobody "as nobody" called "as nobody"
check nobody "never through asuser" not_called "launchctl asuser"
check nobody "loaded" has "Core Audio restarted."

# 11. The program or its folder writable by another user: never run; the helper's restart
#     alone is checked, and said so.
world unsafe
echo 501 >"$w/state/helpers"
echo 777 >"$w/state/after-kickstart"
: >"$w/state/loads"
echo "501 775" >"$w/state/owner-mode"
run loaded
check unsafe "the program is not run" not_called "anyway-route"
check unsafe "exits 0" is "$status" 0
check unsafe "says the version was not read" has "not read"
check unsafe "the new helper is enough" has "Core Audio restarted"

# 12. A folder above the program that another user can write: not run.
world ancestor
echo 777 >"$w/state/after-kickstart"
: >"$w/state/loads"
echo "$w 501 755" >"$w/state/owners"
run loaded
check ancestor "the program is not run" not_called "anyway-route"
check ancestor "says the version was not read" has "not read"

# 13. A folder above the program with an ACL: not run.
world acl
echo 777 >"$w/state/after-kickstart"
: >"$w/state/loads"
echo "$w/bin" >"$w/state/acl"
run loaded
check acl "the program is not run" not_called "anyway-route"

# 13b. An ACL on a folder that also has an extended attribute (ls shows @, not +): not run.
world acl-xattr
echo 777 >"$w/state/after-kickstart"
: >"$w/state/loads"
echo "$w/bin" >"$w/state/acl-xattr"
run loaded
check acl-xattr "the program is not run" not_called "anyway-route"

# 13c. A folder ls cannot read: not run.
world ls-fails
echo 777 >"$w/state/after-kickstart"
: >"$w/state/loads"
echo "$w/bin" >"$w/state/ls-fails"
run loaded
check ls-fails "the program is not run" not_called "anyway-route"

# 13d. postinstall's own check of start-agent.sh (its roots_up, run with the stand-ins).
for kind in plain acl acl-xattr ls-fails; do
  world "post-$kind"
  [ "$kind" = plain ] || echo "$w/bin" >"$w/state/$kind"
  sed -n '/^roots_up() {$/,/^}$/p' "$here/scripts/postinstall" |
    sed -e "s|/bin/ls|$w/bin/ls|g" -e "s|/usr/bin/stat|$w/bin/stat|g" >"$w/roots.sh"
  [ -s "$w/roots.sh" ] || { echo "FAIL post-$kind: no roots_up in postinstall"; failures=$((failures + 1)); continue; }
  got=$(sh -c '. "$1"; roots_up "$2" && echo trusted || echo refused' sh "$w/roots.sh" "$w/bin/start-agent.sh")
  if [ "$kind" = plain ]; then want=trusted; else want=refused; fi
  check "post-$kind" "postinstall: start-agent.sh $want" is "$got" "$want"
done

# 14. A word it does not know.
world usage
run sideways
check usage "refused with status 2" is "$status" 2

# 15. Every script run as root sets its own PATH (sudo keeps the caller's).
for f in "$here/restart-core-audio.sh" "$here/uninstall.sh" "$here/scripts/preinstall" "$here/scripts/postinstall"; do
  out=$(grep -c '^PATH=/usr/bin:/bin:/usr/sbin:/sbin$' "$f" || true)
  w="$base/usage"
  check path "$(basename "$f") sets PATH" is "$out" 1
done

if [ "$failures" -ne 0 ]; then
  echo "$failures failed"
  exit 1
fi
echo "all passed"

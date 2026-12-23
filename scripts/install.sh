#!/bin/sh
# SPDX-License-Identifier: AGPL-3.0-or-later
# Copyright (C) 2026 Chase Fiore

# Installs Anyway Route (the program `anyway-route`, which serves the routing
# page) from a GitHub release, on Linux (x86-64, arm64: a Raspberry Pi with
# the 64-bit Raspberry Pi OS among them; glibc 2.35 or later, or musl: Alpine
# gets the static `-musl` program) or macOS (Apple silicon), and starts it as
# a service that comes back after a restart (systemd; elsewhere it says how
# to start it).
#
# What it does, in order:
#   1. downloads the archive for this machine and the release's SHA256SUMS,
#      and checks the one against the other (nothing is installed if they
#      differ); then, where the GitHub CLI (`gh`) is installed and signed
#      in, checks the archive's build attestation: that Anyway Route's
#      release workflow built this very file, at this version's tag
#      (nothing is installed if it did not). See "What is checked", below;
#   2. installs `anyway-route` into PREFIX/bin (default ~/.local/bin), its
#      licence and notices into PREFIX/share/doc/anyway-route, and its
#      service files into PREFIX/share/anyway-route;
#   3. Linux only, with sudo (it says why first, and asks for your password
#      through sudo): gives the program the two rights it needs (setcap:
#      PTP's ports 319 and 320, real-time priority), and, where firewalld
#      runs (Fedora), opens the ports the engine uses;
#   4. Linux: chooses the engine's sound card and writes it to
#      ~/.config/anyway-route/service.env (see "The sound card", below);
#   5. starts it as a service of your own user: a systemd user service
#      (Linux, kept running after you log out), or a launchd agent (macOS,
#      started at login);
#   6. says where the routing page is.
#
# The sound card (Linux). Where PipeWire is this user's sound server (a
# Fedora, Ubuntu 22.10+, Debian 12 or Raspberry Pi OS desktop), the
# `-pipewire` archive is installed and the engine runs `--card virtual`:
# a sound card of its own among the system's outputs and inputs,
# "Anyway Route (<engine name>): to network" and "...: from network" (never
# the default by itself), its outputs also played to the speakers
# (`--no-speakers` in service.env: not). Where it is not (a server, Raspberry Pi OS
# Lite), the plain archive and `--card null` (no sound card; the engine
# still receives, sends and serves its page). `--card device` plays on the
# machine's own sound device instead, as before. The card is written to
# service.env once; an upgrade keeps it. An upgrade of an install that has
# no card written yet, on a PipeWire desktop, moves it to `--card virtual`
# (said, with the old service.env kept as service.env.bak); give
# `--card device` to keep the sound device. Everywhere else an upgrade
# changes no card. On musl (Alpine) the static program has no virtual card:
# `--card null` unless another is asked for. The patch file is never touched
# by this script.
#
# What is checked, and what is still trusted (docs/verifying-downloads.md).
# SHA256SUMS comes from the same release as the archive and is not signed:
# it shows the download is whole, not who made it. The attestation is the
# check of that: it is signed through Sigstore with the identity of the
# GitHub Actions run that built the file, and it is taken only for this
# repository, its workflow .github/workflows/release.yml, this version's
# tag, the commit that tag names (which must be on main) and a runner of
# GitHub's. A file put into a release by hand, or by anything but that
# workflow, has none and is refused. It does not show that the workflow or
# the source at that tag is what it should be: that rests on who may change
# main and make a v* tag (a setting of the repository: verifying-downloads.md).
# Still trusted: GitHub (its Actions runners and its account of which
# workflow ran), Sigstore, the people who can change this repository's main
# and tag it, this script itself (the one-liner takes it from
# the main branch), and `gh`. Without `gh`, or with it
# not signed in, the attestation is not checked and the script says so: then
# the release itself is trusted too. Releases up to 0.1.0-beta.3 were made
# before attestations and have none: their archives are installed only if
# they are the files that were in those releases on 2026-12-22, by their
# SHA-256, kept in this script.
#
# Usage: sh install.sh [options]
#   or:  curl -fsSL https://raw.githubusercontent.com/Anyway-Audio/anyway-route/main/scripts/install.sh | sh
#   --version V   the release to install, e.g. 0.1.0-alpha.1 (default: the
#                 newest release, pre-releases included, that has a build
#                 for this machine)
#   --prefix P    install into P/bin (default: $HOME/.local)
#   --no-service  install only; do not set up or start the service
#   --no-sudo     never run sudo: print the lines instead, for you to run
#   --card C      Linux: the engine's sound card, virtual, null or device
#                 (default: chosen as above), written to service.env
#   --require-attestation  install nothing unless the build attestation
#                 was checked (so: needs `gh`, signed in, and a release that
#                 has attestations)
#   --no-attestation  do not check the build attestation (SHA256SUMS only)
#   --uninstall   stop and remove the service and the program (the patch
#                 file, your routing, is kept)
#   --help        this text
# Environment: ANYWAY_ROUTE_VERSION, ANYWAY_ROUTE_PREFIX and
# ANYWAY_ROUTE_CARD are read as the three options; ANYWAY_ROUTE_RELEASES_URL replaces
# https://github.com/Anyway-Audio/anyway-route/releases/download (for a
# mirror or a test; the attestation is asked of GitHub all the same, by the
# file's SHA-256); ANYWAY_ROUTE_ATTESTATION is auto (the default: checked
# where `gh` can), require or off, as the two options.
#
# Needs: curl or wget, tar, and sha256sum or shasum. To check the build
# attestation: the GitHub CLI (`gh`, with `gh attestation verify`), signed in.

set -eu

repo="Anyway-Audio/anyway-route"
version="${ANYWAY_ROUTE_VERSION:-}"
prefix="${ANYWAY_ROUTE_PREFIX:-}"
releases="${ANYWAY_ROUTE_RELEASES_URL:-https://github.com/$repo/releases/download}"
api="https://api.github.com/repos/$repo/releases?per_page=30"
min_glibc="2.35"
# The `-pipewire` archive is built on Debian 12, and checked there to need no newer glibc
# than the plain one (see release.yml).
min_glibc_pipewire="2.35"
card="${ANYWAY_ROUTE_CARD:-}"
attestation="${ANYWAY_ROUTE_ATTESTATION:-auto}"
service=yes
use_sudo=yes
uninstall=no
label="audio.anyway.route"

say() { printf '%s\n' "$*"; }
die() { printf 'install.sh: %s\n' "$*" >&2; exit 1; }
usage() {
  cat <<'USAGE'
Installs Anyway Route (the `anyway-route` program and its routing page) on
Linux or macOS, and starts it as a service.

Usage: sh install.sh [options]
  --version V   the release to install (default: the newest)
  --prefix P    install into P/bin (default: $HOME/.local)
  --no-service  install only; do not set up or start the service
  --no-sudo     never run sudo: print the lines instead
  --card C      Linux: the sound card, virtual, null or device (default:
                virtual where PipeWire is the sound server, else null)
  --require-attestation  install nothing unless the download's build
                attestation was checked (needs the GitHub CLI, gh, signed in)
  --no-attestation  do not check it: the release's SHA256SUMS only
  --uninstall   stop and remove the service and the program (your patch
                file is kept)
  --help        this text

The download is checked against the release's SHA256SUMS (that it is whole)
and, where gh is installed and signed in, against its build attestation (that
Anyway Route's release workflow built it, at that version's tag). Without gh
the second check is not made, and the script says so.

Environment: ANYWAY_ROUTE_VERSION, ANYWAY_ROUTE_PREFIX, ANYWAY_ROUTE_CARD
(the three options), ANYWAY_ROUTE_ATTESTATION (auto, require or off),
ANYWAY_ROUTE_RELEASES_URL (a mirror of the releases' download folder).
USAGE
}

# A version is MAJOR.MINOR.PATCH, digits only, with an optional
# pre-release part after '-' (letters, digits, dots and hyphens, no empty
# part): 0.1.0, 0.1.0-alpha.1.
valid_version() {
  _v=$1
  _core=${_v%%-*}
  case "$_core" in
    *[!0-9.]*|.*|*.|*..*) return 1 ;;
    *.*.*.*) return 1 ;;
    *.*.*) ;;
    *) return 1 ;;
  esac
  if [ "$_core" != "$_v" ]; then
    _pre=${_v#*-}
    case "$_pre" in
      ""|*[!0-9A-Za-z.-]*|.*|*.|*..*) return 1 ;;
    esac
  fi
  return 0
}

# Single quotes around a value, for a line meant to be pasted into a shell.
shell_quote() { printf "'%s'" "$(printf '%s' "$1" | sed "s/'/'\\\\''/g")"; }

# Runs a command as root: directly when this is root, through sudo when
# allowed and there, else prints it for the user. Status 0 when it ran
# and succeeded.
as_root() {
  if [ "$(id -u)" = 0 ]; then
    "$@"
  elif [ "$use_sudo" = yes ] && command -v sudo >/dev/null 2>&1; then
    sudo "$@"
  else
    printf '  run: sudo'; for _a in "$@"; do printf ' %s' "$(shell_quote "$_a")"; done; printf '\n'
    return 1
  fi
}

# What a local name this machine answers to by multicast DNS, if any.
local_name() {
  if [ "$os" = Darwin ]; then
    _n=$(scutil --get LocalHostName 2>/dev/null || true)
  else
    _n=$(uname -n 2>/dev/null || true)
    _n=${_n%%.*}
  fi
  [ -n "$_n" ] && printf '%s.local' "$_n"
}

# The routing page's address as the running engine printed it ("web: http://A:8080/ (the
# routing page by address ..."), waited for up to 10 s.
page_url() {
  _i=0
  while [ "$_i" -lt 10 ]; do
    if [ "$os" = Darwin ]; then
      _l=$(tail -n +"$((${log_lines:-0} + 1))" "$HOME/Library/Logs/anyway-route/output.log" 2>/dev/null | grep 'routing page by address' | tail -n 1 || true)
    else
      _l=$(journalctl --user -u anyway-route.service --since "${log_since:-today}" -o cat 2>/dev/null | grep 'routing page by address' | tail -n 1 || true)
    fi
    _u=$(printf '%s\n' "$_l" | sed -n 's|.*web: \(http://[0-9.]*:[0-9]*/\).*|\1|p')
    if [ -n "$_u" ]; then printf '%s' "$_u"; return 0; fi
    sleep 1; _i=$((_i + 1))
  done
  # Not readable (a journal this user may not read): the address the default route leaves by,
  # which is the engine's unless a wired interface was chosen over it.
  if [ "$os" = Darwin ]; then
    _if=$(route -n get default 2>/dev/null | awk '/interface:/ { print $2 }')
    _a=$( [ -n "$_if" ] && ipconfig getifaddr "$_if" 2>/dev/null || true)
  else
    _a=$(ip -4 -o route get 192.0.2.1 2>/dev/null | sed -n 's/.* src \([0-9.]*\).*/\1/p')
  fi
  if [ -n "$_a" ]; then printf 'http://%s:8080/' "$_a"; return 0; fi
  return 1
}

# glibc's version as major and minor, compared: status 0 when $1 is $2 or later.
glibc_at_least() {
  _h_major=${1%%.*}; _h_rest=${1#*.}; _h_minor=${_h_rest%%.*}
  _w_major=${2%%.*}; _w_minor=${2#*.}
  [ "$_h_major" -gt "$_w_major" ] || { [ "$_h_major" -eq "$_w_major" ] && [ "$_h_minor" -ge "$_w_minor" ]; }
}

# Status 0 when the system's C library is musl (Alpine): its dynamic loader, or
# ldd saying so.
is_musl() {
  for _l in /lib/ld-musl-*.so.1; do
    [ -e "$_l" ] && return 0
  done
  ldd --version 2>&1 | grep -qi musl
}

# Status 0 when PipeWire is this user's sound server: its socket is there and
# PulseAudio's own server is not running (Ubuntu 22.04 runs PipeWire for screen
# sharing only, beside PulseAudio).
pipewire_runs() {
  _rt=${XDG_RUNTIME_DIR:-/run/user/$(id -u)}
  [ -S "$_rt/pipewire-0" ] || return 1
  if command -v pgrep >/dev/null 2>&1 && pgrep -u "$(id -u)" -x pulseaudio >/dev/null 2>&1; then
    return 1
  fi
  return 0
}

# Status 0 when this system has PipeWire's client library, which the
# `-pipewire` program is linked to, at 0.3.49 or later (as `pipewire --version`
# says it is linked with, where it says).
has_libpipewire() {
  _ldc=$(command -v ldconfig 2>/dev/null || echo /sbin/ldconfig)
  "$_ldc" -p 2>/dev/null | grep -q 'libpipewire-0\.3\.so\.0' || return 1
  _pv=$(pipewire --version 2>/dev/null | sed -n 's/.*[Ll]inked with libpipewire \([0-9][0-9.]*\).*/\1/p' | head -n 1)
  [ -n "$_pv" ] || return 0
  _p1=${_pv%%.*}; _pr=${_pv#*.}; _p2=${_pr%%.*}; _p3=${_pr#*.}; _p3=${_p3%%.*}
  case "$_p1$_p2$_p3" in *[!0-9]*|"") return 0 ;; esac
  [ "$_p1" -gt 0 ] || [ "$_p2" -gt 3 ] || { [ "$_p2" -eq 3 ] && [ "$_p3" -ge 49 ]; }
}

# The card service.env's ANYWAY_ROUTE_ARGS names (`--card X` or `--card=X`), if any.
env_card() {
  [ -f "$1" ] || return 0
  sed -n 's/^ANYWAY_ROUTE_ARGS=//p' "$1" | tail -n 1 | tr -d '"' | tr ' ' '\n' \
    | awk 'p { print; exit } /^--card=/ { sub(/^--card=/, ""); print; exit } $0 == "--card" { p = 1 }'
}

# Writes `--card $2` into service.env $1: any card it names is taken out of
# ANYWAY_ROUTE_ARGS and this one put at its end, every other option kept as
# it is (a value quoted whole stays quoted); with no ANYWAY_ROUTE_ARGS line,
# one is added. The old file is kept as service.env.bak.
write_env_card() {
  mkdir -p "$(dirname "$1")" || return 1
  if [ -f "$1" ]; then cp -p "$1" "$1.bak" || return 1; fi
  if [ -f "$1" ] && grep -q '^ANYWAY_ROUTE_ARGS=' "$1"; then
    awk -v c="$2" '
      /^ANYWAY_ROUTE_ARGS=/ {
        v = substr($0, 19); q = ""
        if (v ~ /^".*"$/) { q = "\""; v = substr(v, 2, length(v) - 2) }
        n = split(v, w, " "); out = ""; skip = 0
        for (i = 1; i <= n; i++) {
          if (skip) { skip = 0; continue }
          if (w[i] == "--card") { skip = 1; continue }
          if (w[i] ~ /^--card=/ || w[i] == "") continue
          out = out (out == "" ? "" : " ") w[i]
        }
        out = out (out == "" ? "" : " ") "--card " c
        print "ANYWAY_ROUTE_ARGS=" q out q
        next
      }
      { print }' "$1" >"$1.new" || return 1
  else
    { [ -f "$1" ] && cat "$1"; printf 'ANYWAY_ROUTE_ARGS=--card %s\n' "$2"; } >"$1.new" || return 1
  fi
  mv -f "$1.new" "$1"
}

# The archives of the releases made before attestations (up to 0.1.0-beta.3), by SHA-256, as
# they were in the releases on 2026-12-22 (GitHub's own record of each file's SHA-256, which
# was also each release's SHA256SUMS). The list is closed: nothing is ever added to it. A
# file of one of those versions is installed only when it is one of these, so that such a
# release cannot be changed afterwards, with its SHA256SUMS, and still install.
unattested_archives() {
  cat <<'PINS'
3ba942a2b6d0d8e4af252bb3f81a41d24436c469d642665d948073d7224a6193  anyway-route-0.1.0-alpha.2-aarch64-apple-darwin.tar.gz
3b1e515aa92d561b361821e94fb4ffdffe7d6f12c635381c5de7c0a91cb378c6  anyway-route-0.1.0-alpha.2-aarch64-unknown-linux-gnu.tar.gz
ee9b9496a0f5b756981f6efa96c7cf0fd92356565d99ef329cefa5cff79d8134  anyway-route-0.1.0-alpha.2-x86_64-unknown-linux-gnu.tar.gz
f1b8b7783e0ad0c69f0905fee05ca92191ae678a60831900570a61bf9144c31f  anyway-route-0.1.0-alpha.3-aarch64-apple-darwin.tar.gz
ae715dcfc2d430bd671b72aebcd822251ddcded8be41021532701d58efd39882  anyway-route-0.1.0-alpha.3-aarch64-unknown-linux-gnu-pipewire.tar.gz
5f615dbef46fc8fbbb59591ee1bf7870f47828f4e2e58d2cd78e541930c10f46  anyway-route-0.1.0-alpha.3-aarch64-unknown-linux-gnu.tar.gz
dc154d8abc195e5a9e0a7bd71fb463a436be61c5438d59d30dfe63cc640f41af  anyway-route-0.1.0-alpha.3-x86_64-unknown-linux-gnu-pipewire.tar.gz
6e808cf2e0a13aebf91e55ee8a5678f73b668f7de801ffde38fe49e476dcb7b3  anyway-route-0.1.0-alpha.3-x86_64-unknown-linux-gnu.tar.gz
dc04f4bd98fb33c28f4c7a4f5b94804e8ee991cd9eb0a9ebc4f1bafafda4fd01  anyway-route-0.1.0-alpha.4-aarch64-apple-darwin.tar.gz
71cd90ba7a0a807be56263b454e5d4b68c604bdb469cb38df6220308b05f86e3  anyway-route-0.1.0-alpha.4-aarch64-unknown-linux-gnu-pipewire.tar.gz
3d8366d252d50e069a8802021f233944a0cb3a3cc8148b0906ae8cad28307dec  anyway-route-0.1.0-alpha.4-aarch64-unknown-linux-gnu.tar.gz
2bfe2221596b6c703111911e1dba3b3ced1de5bbf8be39c9fd846cc3d620e722  anyway-route-0.1.0-alpha.4-aarch64-unknown-linux-musl.tar.gz
c5f52e02aa7d30c91c5c974919b67748ec3ca5f99d793e13db4d0c69937f837b  anyway-route-0.1.0-alpha.4-x86_64-unknown-linux-gnu-pipewire.tar.gz
a8a5f1c82aec4645ce9c99bc4f0c9376a1369105eae22b2508abaf39640f5c19  anyway-route-0.1.0-alpha.4-x86_64-unknown-linux-gnu.tar.gz
5f745ddf27d575fbbc3101fe8e85deca71566dd5c36623693a075733538430d4  anyway-route-0.1.0-alpha.4-x86_64-unknown-linux-musl.tar.gz
9e104821e195d7501b841102814caba5589a241846257d8647ab83998ce5b52f  anyway-route-0.1.0-alpha.5-aarch64-apple-darwin.tar.gz
d93cc91f9a100cc8df75787848e0e63b96019bc9821faa3671ed0646bc3c413e  anyway-route-0.1.0-alpha.5-aarch64-unknown-linux-gnu-pipewire.tar.gz
9ac45b0338f2042de3528da94ea46c29b538c4edbd626477497b0b27e59be043  anyway-route-0.1.0-alpha.5-aarch64-unknown-linux-gnu.tar.gz
7fd4a3069579adccb95c4b8f9d758a43dd241b3688815896effffe3a7ff0d7ab  anyway-route-0.1.0-alpha.5-aarch64-unknown-linux-musl.tar.gz
b01b6d54c0546209c8d8706ea3135efb273a32fb1ec1d2e5e5a8671a68fc3989  anyway-route-0.1.0-alpha.5-x86_64-unknown-linux-gnu-pipewire.tar.gz
0a5ede78acdd29fce523addfaa0efe9a4539061d88a84e2734989a9a843eb507  anyway-route-0.1.0-alpha.5-x86_64-unknown-linux-gnu.tar.gz
83937b4835f534142c85f8d23ddabf6efe53773d1c124ffcc622f2eb8f2ab5b7  anyway-route-0.1.0-alpha.5-x86_64-unknown-linux-musl.tar.gz
8415b97e88e342038421ddedbda8de5208b9d4265f31ac44e85eb2320eb4b98f  anyway-route-0.1.0-alpha.6-aarch64-apple-darwin.tar.gz
5ca9da377289650c8a92d9f3385a4a516bb2c47527b03bf3acfa261a48979c1d  anyway-route-0.1.0-alpha.6-aarch64-unknown-linux-gnu-pipewire.tar.gz
3b50d9fe4b7cb3778a1c748ac2f93db1e57420f7aa0984693f89dc136922cbb5  anyway-route-0.1.0-alpha.6-aarch64-unknown-linux-gnu.tar.gz
fe4fec2ffb56ced481417e75ddf5f9ea2b9526a2fe12dda83dc456a3938e7c8e  anyway-route-0.1.0-alpha.6-aarch64-unknown-linux-musl.tar.gz
74fb247967047c9134101ab52b05edabc006e2d7e6bacec9cdf0fc7b40d9a567  anyway-route-0.1.0-alpha.6-x86_64-unknown-linux-gnu-pipewire.tar.gz
7f960a40703adc121d94db22ec63f05775fc9d25fe9fd95656fd979c03ad9470  anyway-route-0.1.0-alpha.6-x86_64-unknown-linux-gnu.tar.gz
6616cf6c757d7fda46f69fb121414da7feefbb0bc64d3e02be9be64267aebb76  anyway-route-0.1.0-alpha.6-x86_64-unknown-linux-musl.tar.gz
7fb45fb4f35d0bf099ef69cf2c803b446c9df7c9b1a671781d069c3fe2c3a7c1  anyway-route-0.1.0-beta.1-aarch64-apple-darwin.tar.gz
02cfdac2bd13e9a0a309d1809e6697d4862b5410ad99ccbb44419c3a5eebe8ff  anyway-route-0.1.0-beta.1-aarch64-unknown-linux-gnu-pipewire.tar.gz
5c07dbe898d4f0d8285ff51439a39d2ee5d6078fbb3b3bd50af2fa47e506e948  anyway-route-0.1.0-beta.1-aarch64-unknown-linux-gnu.tar.gz
9c6885f667cc20e9e406475349fc77db903bd1ed7d227ccd958fa5f80ddd6857  anyway-route-0.1.0-beta.1-aarch64-unknown-linux-musl.tar.gz
505b2e9e7e4502ea3e58afbe4957e321901396638179cf01caf2e0f5ef4357a3  anyway-route-0.1.0-beta.1-x86_64-unknown-linux-gnu-pipewire.tar.gz
1daa73a80f22fc95e818bfe23f3acb9dd79e5e2793631b1d6ea1743759925d3b  anyway-route-0.1.0-beta.1-x86_64-unknown-linux-gnu.tar.gz
a997dd7dba06c8ebfe11e5717ce1887123323775ae461c904968f87d04e4ee17  anyway-route-0.1.0-beta.1-x86_64-unknown-linux-musl.tar.gz
d5cdcce85581f81b9abed47732d6828e81150d07178c309167b73c13ac599ca9  anyway-route-0.1.0-beta.2-aarch64-apple-darwin.tar.gz
3f6065461ae5a0f50a7b35e9866dd38bf075da02c6a3f61129cdc1e7478f8ec8  anyway-route-0.1.0-beta.2-aarch64-unknown-linux-gnu-pipewire.tar.gz
0411a36374be0b5d9a19bf44410a8e53123d9f21582b050f44188d33d1a38778  anyway-route-0.1.0-beta.2-aarch64-unknown-linux-gnu.tar.gz
8ba23af29202d15461a1ebacbb3e25f7589dd0f6dfc59884dd28d19f4b983c4a  anyway-route-0.1.0-beta.2-aarch64-unknown-linux-musl.tar.gz
1e9fde4e73ec0daab74f155efb2227a5bbc53dc81afdf0410a0b1d2fce824914  anyway-route-0.1.0-beta.2-x86_64-unknown-linux-gnu-pipewire.tar.gz
4518756a53ad1126537218cc812370c79bd8cc76bf8ba0df3d4ffac5c5812e48  anyway-route-0.1.0-beta.2-x86_64-unknown-linux-gnu.tar.gz
d111f88305e8356a87d3f3b3007ce129c0b005704c5254a561edf31594019d1d  anyway-route-0.1.0-beta.2-x86_64-unknown-linux-musl.tar.gz
a524f6934525be9f9e91fb79ba01dde4a364bf31d2b43a559e985fe6e0704cba  anyway-route-0.1.0-beta.3-aarch64-apple-darwin.tar.gz
da8b16c83db795ae57bbaf635ec1a93f3c36052ff97133b5e7c41f14a4768397  anyway-route-0.1.0-beta.3-aarch64-unknown-linux-gnu-pipewire.tar.gz
669cc9d0f8c06308a44afa0ac0e9acb19f08ea4dcb5905ffd040006aa3248963  anyway-route-0.1.0-beta.3-aarch64-unknown-linux-gnu.tar.gz
7f04678727f03b717447b01b3017cebd308712ab90857686bd1d395a536397be  anyway-route-0.1.0-beta.3-aarch64-unknown-linux-musl.tar.gz
247cf726741e4b4a64e99cf03d45bd641918464c09c68eda97cc131df16c7440  anyway-route-0.1.0-beta.3-x86_64-unknown-linux-gnu-pipewire.tar.gz
59efe38825e214751952836d9729dbd0a3cf41d433c9c3d2a78cc30a6fc2d404  anyway-route-0.1.0-beta.3-x86_64-unknown-linux-gnu.tar.gz
7e7353b15dfb8e4d7090e4fe421d802fa097f909327eb0c4b70078e402b19c4a  anyway-route-0.1.0-beta.3-x86_64-unknown-linux-musl.tar.gz
PINS
}

# The build attestation of a downloaded file (see "What is checked" at the
# top): that this repository's release workflow built it, from this version's
# tag, at the commit that tag names, which is on main, on a runner of
# GitHub's. `gh api` reads the tag and whether its commit is on main;
# `gh attestation verify` asks GitHub for the attestations of the file's
# SHA-256 and checks their Sigstore signatures. Ends the script, with nothing
# installed, when any of that does not hold; says so and goes on when the
# check cannot be made (no gh, or gh not signed in: its status 4), unless one
# was required. A release from before attestations has none: its file must be
# one of unattested_archives. $2 is the file's SHA-256. Uses $version, $tag,
# $repo and $attestation.
check_attestation() {
  _file=$1
  _sum=$2
  _name=${_file##*/}
  if [ "$attestation" = off ]; then
    say "  build attestation: not checked (turned off); SHA256SUMS alone vouches for this download."
    return 0
  fi
  case "$version" in
    0.1.0-alpha.*|0.1.0-beta.[1-3])
      unattested_archives | grep -q -x -F -- "$_sum  $_name" ||
        die "REFUSED: $version was released before attestations, and $_name is not the file that was in that release on 2026-12-22 (by its SHA-256, kept in this script). Nothing was installed. (--no-attestation installs on SHA256SUMS alone.)"
      if [ "$attestation" = require ]; then
        die "$_name has no build attestation: $version was released before attestations. Nothing was installed (--require-attestation)."
      fi
      say "  build attestation: none: $version was released before attestations."
      say "  It is the file that was in that release on 2026-12-22 (by its SHA-256, kept in this script); who built it is not shown."
      return 0 ;;
  esac
  _why=""
  if ! command -v gh >/dev/null 2>&1; then
    _why="the GitHub CLI (gh) is not installed"
  elif ! gh attestation verify --help 2>/dev/null | grep -q -- '--source-digest'; then
    _why="this gh is too old to check one (it has no 'gh attestation verify --source-digest')"
  else
    # The tag itself (refs/tags/TAG: a branch of that name is not asked about), and the
    # commit it names. A signed or annotated tag is an object of its own, which names it.
    _status=0
    _ref=$(gh api "repos/$repo/git/ref/tags/$tag" --jq '.object.type + " " + .object.sha' 2>&1) || _status=$?
    if [ "$_status" = 0 ] && [ "${_ref%% *}" = tag ]; then
      _ref=$(gh api "repos/$repo/git/tags/${_ref#* }" --jq '.object.type + " " + .object.sha' 2>&1) || _status=$?
    fi
    if [ "$_status" = 4 ]; then
      _why="gh is not signed in (gh auth login, then run this again)"
    else
      _refused="Nothing was installed. (If GitHub could not be reached, try again; --no-attestation installs on SHA256SUMS alone.)"
      _commit=${_ref#* }
      if [ "$_status" != 0 ] || [ "${_ref%% *}" != commit ] ||
         ! printf '%s\n' "$_commit" | grep -Eqx '[0-9a-f]{40}'; then
        printf '%s\n' "$_ref" | sed 's/^/  gh: /' >&2
        die "REFUSED: could not read $repo's tag $tag, which $_name should have been built from. $_refused"
      fi
      # base...head: "behind" or "identical" says main holds the commit; "ahead" or
      # "diverged", that the tag is of a commit that is not on main.
      _on=$(gh api "repos/$repo/compare/main...$_commit" --jq .status 2>&1) || {
        printf '%s\n' "$_on" | sed 's/^/  gh: /' >&2
        die "REFUSED: could not find whether $repo's tag $tag is on main. $_refused"
      }
      case "$_on" in
        identical|behind) ;;
        *) die "REFUSED: $repo's tag $tag ($_commit) is not on main ($_on): a release is built from main. Nothing was installed." ;;
      esac
      _out=$(gh attestation verify "$_file" --repo "$repo" \
        --signer-workflow "$repo/.github/workflows/release.yml" \
        --source-ref "refs/tags/$tag" --source-digest "$_commit" \
        --deny-self-hosted-runners 2>&1) || _status=$?
      case "$_status" in
        0)
          say "  build attestation ok: signed for a run of $repo's release workflow, on a runner of"
          say "  GitHub's, at the tag $tag (commit $_commit, which is on main)."
          say "  That is where this file was built, as GitHub and Sigstore say; it is not a check of the source."
          return 0 ;;
        4) _why="gh is not signed in (gh auth login, then run this again)" ;;
        *)
          printf '%s\n' "$_out" | sed 's/^/  gh: /' >&2
          die "REFUSED: $_name has no build attestation that passes: nothing shows that $repo's release workflow built it at $tag ($_commit). $_refused" ;;
      esac
    fi
  fi
  if [ "$attestation" = require ]; then
    die "the build attestation of $_name could not be checked: $_why. Nothing was installed (--require-attestation)."
  fi
  say "  build attestation: NOT checked: $_why."
  say "  The checksum shows the download is whole, not who built it: this release on GitHub is trusted as it is."
  return 0
}

linux_service_remove() {
  if command -v systemctl >/dev/null 2>&1 && systemctl --user show-environment >/dev/null 2>&1; then
    systemctl --user disable --now anyway-route.service >/dev/null 2>&1 || true
  fi
  rm -f "${XDG_CONFIG_HOME:-$HOME/.config}/systemd/user/anyway-route.service"
  if command -v systemctl >/dev/null 2>&1; then
    systemctl --user daemon-reload >/dev/null 2>&1 || true
  fi
}

mac_service_remove() {
  launchctl bootout "gui/$(id -u)/$label" >/dev/null 2>&1 || true
  rm -f "$HOME/Library/LaunchAgents/$label.plist"
}

# The whole script is this function, called on the last line, so that a
# download cut short (`curl ... | sh`) runs nothing.
main() {
while [ "$#" -gt 0 ]; do
  case "$1" in
    --version) [ "$#" -ge 2 ] || die "--version needs a value"; version="$2"; shift 2 ;;
    --version=*) version="${1#*=}"; shift ;;
    --prefix) [ "$#" -ge 2 ] || die "--prefix needs a value"; prefix="$2"; shift 2 ;;
    --prefix=*) prefix="${1#*=}"; shift ;;
    --no-service) service=no; shift ;;
    --no-sudo) use_sudo=no; shift ;;
    --card) [ "$#" -ge 2 ] || die "--card needs a value"; card="$2"; shift 2 ;;
    --require-attestation) attestation=require; shift ;;
    --no-attestation) attestation=off; shift ;;
    --card=*) card="${1#*=}"; shift ;;
    --uninstall) uninstall=yes; shift ;;
    -h|--help) usage; exit 0 ;;
    *) die "unknown option '$1' (try --help)" ;;
  esac
done

version="${version#v}"
case "$attestation" in
  auto|require|off) ;;
  *) die "ANYWAY_ROUTE_ATTESTATION is auto, require or off (got '$attestation')" ;;
esac
case "$card" in
  ""|virtual|null|device) ;;
  *) die "--card is virtual, null or device (got '$card')" ;;
esac
if [ -n "$version" ] && ! valid_version "$version"; then
  die "'$version' is not a version (want e.g. 0.1.0-alpha.1)"
fi

[ -n "${HOME:-}" ] || die "HOME is not set"
if [ -z "$prefix" ]; then
  prefix="$HOME/.local"
fi
case "$prefix" in
  /*) ;;
  *) prefix="$(pwd)/${prefix#./}" ;;
esac
bindir="$prefix/bin"
docdir="$prefix/share/doc/anyway-route"
sharedir="$prefix/share/anyway-route"
bin="$bindir/anyway-route"
# The service files hold the path as it is: systemd splits a unit's line at a space and reads
# '%' as its own; a plist is XML. Refused here rather than written wrong.
case "$bin$HOME" in
  *[[:space:]%\&\<\>\"\'\\]*)
    if [ "$service" = yes ] && [ "$uninstall" = no ]; then
      die "the install path ($bin) or your home folder has a space or one of % & < > \" ' \\ in it, which the service files cannot hold; give --prefix without them, or --no-service"
    fi
    ;;
esac

os=$(uname -s)

# --- Uninstall ----------------------------------------------------------------

if [ "$uninstall" = yes ]; then
  case "$os" in
    Linux) linux_service_remove ;;
    Darwin) mac_service_remove ;;
  esac
  rm -f "$bin"
  rm -rf "$docdir" "$sharedir"
  say "Removed Anyway Route: the service, $bin, $docdir and $sharedir."
  say "Kept: your patch file (the routing), in the folder the program named at its start"
  if [ "$os" = Darwin ]; then
    say "(~/Library/Application Support/Anyway Route), and its output in ~/Library/Logs/anyway-route."
  else
    say "(~/.config/anyway-route). The firewall rules and 'loginctl enable-linger', if they"
    say "were set, are left as they are."
  fi
  exit 0
fi

# --- What machine this is ---------------------------------------------------

arch=$(uname -m)
case "$os" in
  Linux)
    case "$arch" in
      x86_64|amd64) arch=x86_64 ;;
      aarch64|arm64) arch=aarch64 ;;
      *) die "no prebuilt program for Linux on '$arch' (x86_64 and aarch64 only). On a Raspberry Pi, install the 64-bit Raspberry Pi OS." ;;
    esac
    # A 64-bit kernel can run a 32-bit system (Raspberry Pi OS 32-bit does).
    if [ "$(getconf LONG_BIT 2>/dev/null || echo 64)" = 32 ]; then
      die "this is a 32-bit system; the prebuilt program is 64-bit only. On a Raspberry Pi, install the 64-bit Raspberry Pi OS."
    fi
    # The C library: glibc (the -gnu archives, glibc 2.35 or later), or musl (Alpine: the
    # static -musl archive, which needs no library at all and has no virtual card).
    glibc=$(getconf GNU_LIBC_VERSION 2>/dev/null || true)
    libc=gnu
    case "$glibc" in
      "glibc "*) glibc=${glibc#glibc } ;;
      *)
        if is_musl; then
          libc=musl
        else
          die "no GNU C library or musl found; the prebuilt program needs glibc $min_glibc or later, or musl"
        fi
        ;;
    esac
    if [ "$libc" = gnu ]; then
      g_major=${glibc%%.*}; g_rest=${glibc#*.}; g_minor=${g_rest%%.*}
      m_major=${min_glibc%%.*}; m_minor=${min_glibc#*.}
      case "$g_major$g_minor" in
        *[!0-9]*|"") die "could not read the glibc version ('$glibc')" ;;
      esac
      if [ "$g_major" -lt "$m_major" ] || { [ "$g_major" -eq "$m_major" ] && [ "$g_minor" -lt "$m_minor" ]; }; then
        die "glibc $glibc is older than $min_glibc, which the prebuilt program needs (Debian 12, Ubuntu 22.04, Raspberry Pi OS 12 or later)"
      fi
    fi
    target="$arch-unknown-linux-$libc"
    # The glibc program plays and records through ALSA's library, which desktops
    # and Raspberry Pi OS have and a minimal server or container may not. (The
    # musl program has it built in.)
    if [ "$libc" = gnu ] && { command -v ldconfig >/dev/null 2>&1 || [ -x /sbin/ldconfig ]; }; then
      ldc=$(command -v ldconfig 2>/dev/null || echo /sbin/ldconfig)
      if ! "$ldc" -p 2>/dev/null | grep -q 'libasound\.so\.2'; then
        die "the sound library (ALSA, libasound.so.2) is not installed. Install it first: Debian and Raspberry Pi OS: sudo apt install libasound2; Ubuntu 24.04 and later: sudo apt install libasound2t64; Fedora: sudo dnf install alsa-lib. Then run this again."
      fi
    fi
    # The sound card (see the top of this file). `card` is what to write to service.env
    # (empty: nothing written), `variant` the archive's suffix.
    env_file="$HOME/.config/anyway-route/service.env"
    patch_file="$HOME/.config/anyway-route/patch.toml"
    had_card=$(env_card "$env_file")
    upgrade=no
    { [ -f "$env_file" ] || [ -f "$patch_file" ]; } && upgrade=yes
    card_why=""
    card_moved=no
    card_auto=no
    if [ -n "$card" ]; then
      card_why="as asked (--card $card)"
    elif [ -n "$had_card" ]; then
      card=$had_card; card_why="kept from $env_file"
    elif pipewire_runs; then
      card=virtual; card_why="PipeWire is this user's sound server"; card_auto=yes
      [ "$upgrade" = yes ] && card_moved=yes
    elif [ "$upgrade" = no ]; then
      card=null; card_why="PipeWire is not this user's sound server (no sound card is used; --card device plays on this machine's own)"
    fi
    variant=""
    if [ "$card" = virtual ]; then
      if [ "$libc" = musl ]; then
        pw_missing="the static musl program has no virtual card (no PipeWire)"
      elif ! glibc_at_least "$glibc" "$min_glibc_pipewire"; then
        pw_missing="glibc $glibc is older than $min_glibc_pipewire, which the program with the virtual card needs"
      elif ! has_libpipewire; then
        pw_missing="PipeWire's library (libpipewire-0.3.so.0, 0.3.49 or later) is not installed"
      else
        pw_missing=""; variant="-pipewire"
      fi
      if [ -n "$pw_missing" ]; then
        if [ "$card_auto" = yes ]; then
          # Chosen here, not asked for: the card is left as it was.
          if [ "$upgrade" = yes ]; then card=""; card_moved=no; else card=null; fi
          card_why="$pw_missing"
        else
          say "Note: $pw_missing; the plain program is installed, and its --card virtual runs the null card (heard by nothing)."
        fi
      fi
    fi
    ;;
  Darwin)
    # Under Rosetta, uname says x86_64 on an Apple silicon Mac.
    if [ "$arch" = x86_64 ] && [ "$(sysctl -n sysctl.proc_translated 2>/dev/null || echo 0)" = 1 ]; then
      arch=arm64
    fi
    case "$arch" in
      arm64|aarch64) target="aarch64-apple-darwin" ;;
      *) die "no prebuilt program for Intel Macs yet (Apple silicon only)" ;;
    esac
    ;;
  *)
    die "no installer for '$os'. Windows: see https://github.com/$repo/blob/main/docs/getting-started/windows.md"
    ;;
esac

# --- Tools --------------------------------------------------------------------

if command -v curl >/dev/null 2>&1; then
  fetch() { curl --proto '=https,file' --proto-redir '=https' --fail --silent --show-error --location --retry 3 -o "$2" "$1"; }
  fetch_stdout() { curl --proto '=https' --proto-redir '=https' --fail --silent --show-error --location --retry 3 \
    -H 'Accept: application/vnd.github+json' "$1"; }
elif command -v wget >/dev/null 2>&1; then
  # wget cannot be told to refuse a redirect to http as curl is; every URL
  # given to it must be https (checked below), and --https-only is added
  # where this wget has it (GNU wget; not BusyBox's).
  if wget --help 2>&1 | grep -q -- '--https-only'; then wget_https="--https-only"; else wget_https=""; fi
  # shellcheck disable=SC2086
  fetch() { wget --quiet $wget_https -O "$2" "$1"; }
  # shellcheck disable=SC2086
  fetch_stdout() { wget --quiet $wget_https --header='Accept: application/vnd.github+json' -O - "$1"; }
  case "$releases" in
    https://*) ;;
    *) die "with wget, ANYWAY_ROUTE_RELEASES_URL must be an https:// URL (got '$releases'); file:// needs curl" ;;
  esac
else
  die "needs curl or wget"
fi
case "$releases" in
  https://*|file://*) ;;
  *) die "ANYWAY_ROUTE_RELEASES_URL must be an https:// or file:// URL (got '$releases')" ;;
esac

if command -v sha256sum >/dev/null 2>&1; then
  sha256() { sha256sum "$1" | cut -d' ' -f1; }
elif command -v shasum >/dev/null 2>&1; then
  sha256() { shasum -a 256 "$1" | cut -d' ' -f1; }
else
  die "needs sha256sum or shasum"
fi
command -v tar >/dev/null 2>&1 || die "needs tar"

# --- Which release --------------------------------------------------------

if [ -z "$version" ]; then
  # The newest release with a build for this target. GitHub's
  # releases/latest leaves out pre-releases, so the list is read instead
  # (newest first). Each download URL is
  # .../releases/download/v<version>/anyway-route-<version>-<target>.tar.gz.
  list=$(fetch_stdout "$api") || die "could not read the list of releases from $api"
  url=$(printf '%s\n' "$list" | tr ',' '\n' \
    | sed -n 's|.*"browser_download_url" *: *"\([^"]*/anyway-route-[^"/]*-'"$target"'\.tar\.gz\)".*|\1|p' \
    | head -n 1)
  [ -n "$url" ] || die "no release of Anyway Route has a build for $target yet"
  file=${url##*/}
  version=${file#anyway-route-}
  version=${version%-"$target".tar.gz}
  valid_version "$version" || die "the release list gave '$version', which is not a version"
fi

tag="v$version"
archive="anyway-route-$version-$target${variant:-}.tar.gz"
base="$releases/$tag"

# --- Download and check ------------------------------------------------------

tmp=$(mktemp -d 2>/dev/null || mktemp -d -t anyway-route-install) || die "could not make a temporary folder"
trap 'rm -rf "$tmp"' EXIT
trap 'exit 1' HUP INT TERM

say "Anyway Route $version for $target"
say "  from $base/"
fetch "$base/SHA256SUMS" "$tmp/SHA256SUMS" || die "could not download $base/SHA256SUMS (is $version a release with programs?)"
if [ -n "${variant:-}" ] && ! awk -v f="$archive" '$2 == f || $2 == "*" f { found = 1 } END { exit !found }' "$tmp/SHA256SUMS"; then
  # A release from before the -pipewire archives.
  say "  $version has no program with the virtual card ($archive); the plain one is installed."
  variant=""
  archive="anyway-route-$version-$target.tar.gz"
  if [ "$card_auto" = yes ]; then
    # Chosen here, not asked for: an upgrade's card is left as it was, a new install has none.
    if [ "$upgrade" = yes ]; then card=""; else card=null; fi
    card_moved=no
    card_why="$version has no program with the virtual card"
  fi
fi
fetch "$base/$archive" "$tmp/$archive" || die "could not download $base/$archive"

want=$(awk -v f="$archive" '$2 == f || $2 == "*" f { print $1; exit }' "$tmp/SHA256SUMS")
[ -n "$want" ] || die "SHA256SUMS has no line for $archive"
got=$(sha256 "$tmp/$archive")
if [ "$got" != "$want" ]; then
  die "checksum mismatch for $archive: got $got, SHA256SUMS says $want. Nothing was installed."
fi
say "  checksum ok: $got"
check_attestation "$tmp/$archive" "$got"
[ -n "${variant:-}" ] && say "  (the program with the virtual sound card, for PipeWire)"

(cd "$tmp" && tar -xzf "$archive") || die "could not unpack $archive"
src="$tmp/anyway-route-$version-$target${variant:-}"
[ -f "$src/anyway-route" ] || die "$archive does not hold ${src##*/}/anyway-route"

# --- Install -------------------------------------------------------------------

mkdir -p "$bindir" 2>/dev/null || die "could not create $bindir; give a --prefix you can write to"
[ -w "$bindir" ] || die "$bindir is not writable by $(id -un 2>/dev/null || echo you); give a --prefix you can write to"
# Copied beside the old one, then renamed over it: a running copy is not
# disturbed, and a failed copy leaves the old one in place.
new="$bindir/.anyway-route.new.$$"
cp "$src/anyway-route" "$new" || { rm -f "$new"; die "could not write into $bindir"; }
chmod 755 "$new" || { rm -f "$new"; die "could not make $new executable"; }
mv -f "$new" "$bin" || { rm -f "$new"; die "could not replace $bin"; }

if mkdir -p "$docdir" 2>/dev/null; then
  for f in LICENSE README.md CHANGELOG.md COMMERCIAL.md TRADEMARKS.md THIRD-PARTY-NOTICES.txt; do
    if [ -f "$src/$f" ]; then cp "$src/$f" "$docdir/$f" || true; fi
  done
fi
if [ -d "$src/dist" ]; then
  rm -rf "$sharedir"
  mkdir -p "$sharedir" && cp -R "$src/dist/." "$sharedir/" || true
fi

say "Installed $bin"
"$bin" --version 2>/dev/null || die "$bin --version did not run here"

# --- Linux: the two rights, and the firewall ---------------------------------

if [ "$os" = Linux ]; then
  say ""
  say "Anyway Route needs two rights that Linux keeps for the system: PTP's network"
  say "ports 319 and 320 (cap_net_bind_service), and real-time priority for its"
  say "audio threads (cap_sys_nice). setcap gives this one program those two and"
  say "nothing else; it never runs as root."
  setcap_ok=no
  # Not on a user's PATH on Debian: it is in /usr/sbin.
  setcap_cmd=$(command -v setcap 2>/dev/null || true)
  for c in /usr/sbin/setcap /sbin/setcap; do
    if [ -z "$setcap_cmd" ] && [ -x "$c" ]; then setcap_cmd=$c; fi
  done
  if [ -z "$setcap_cmd" ] && command -v apt-get >/dev/null 2>&1; then
    say "  setcap is not installed; installing it (the package libcap2-bin)."
    if as_root apt-get install -y -qq libcap2-bin; then
      for c in /usr/sbin/setcap /sbin/setcap; do
        if [ -z "$setcap_cmd" ] && [ -x "$c" ]; then setcap_cmd=$c; fi
      done
    fi
  fi
  if [ -n "$setcap_cmd" ]; then
    if as_root "$setcap_cmd" cap_net_bind_service,cap_sys_nice+ep "$bin"; then
      setcap_ok=yes
      say "  done."
    fi
  else
    say "  setcap is not installed (Debian and Raspberry Pi OS: the package libcap2-bin;"
    say "  Fedora: libcap; Alpine: libcap-utils). Install it, then run:"
    say "  sudo setcap cap_net_bind_service,cap_sys_nice+ep $(shell_quote "$bin")"
  fi
  [ "$setcap_ok" = yes ] || say "  (Without it the engine runs, but cannot follow or serve PTP time.)"

  if command -v firewall-cmd >/dev/null 2>&1 && firewall-cmd --state >/dev/null 2>&1; then
    say ""
    say "firewalld is running: opening the ports Anyway Route uses (PTP 319-320/udp,"
    say "audio 5004/udp, announcements 9875/udp, multicast DNS, IGMP, the routing page"
    say "8080/tcp, AES70 65000-65001/tcp), now and after a restart."
    # firewall-cmd takes one kind of --add-* option per call (--add-port with --add-protocol
    # or --add-service is refused: "argument --add-port: not allowed with argument
    # --add-protocol"), so each kind is a call of its own, now and with --permanent.
    fw_ok=yes
    fw_cmds=""
    if [ "$(id -u)" = 0 ] || { [ "$use_sudo" = yes ] && command -v sudo >/dev/null 2>&1; }; then
      fw_quiet=yes
    else
      fw_quiet=no
    fi
    for scope in "" "--permanent"; do
      for fw_args in \
        "--add-port=319-320/udp --add-port=5004/udp --add-port=9875/udp --add-port=8080/tcp --add-port=65000-65001/tcp" \
        "--add-service=mdns" \
        "--add-protocol=igmp"; do
        fw_cmds="$fw_cmds
  sudo firewall-cmd${scope:+ $scope} $fw_args"
        # Quiet only when it runs: its error (if any) is shown, never hidden.
        # shellcheck disable=SC2086
        if [ "$fw_quiet" = yes ]; then
          as_root firewall-cmd $scope $fw_args >/dev/null || fw_ok=no
        else
          as_root firewall-cmd $scope $fw_args || fw_ok=no
        fi
      done
    done
    if [ "$fw_ok" = yes ]; then
      say "  done."
    else
      say "  FAILED: firewalld was not fully opened (see the error above). Run these by hand:$fw_cmds"
    fi
  elif [ -r /etc/ufw/ufw.conf ] && grep -q '^ENABLED=yes' /etc/ufw/ufw.conf; then
    say ""
    say "ufw is active. Open the ports Anyway Route uses:"
    say "  sudo ufw allow 319:320/udp && sudo ufw allow 5004/udp && sudo ufw allow 9875/udp"
    say "  sudo ufw allow 5353/udp && sudo ufw allow 8080/tcp && sudo ufw allow 65000:65001/tcp"
    say "and let IGMP in (ports alone leave it dropped: a stream then stops about 70 s after it"
    say "is joined on a switch with IGMP snooping):"
    say "  sudo ufw allow in proto igmp from any to 224.0.0.0/4"
  fi
fi

# --- The service ---------------------------------------------------------------

# yes: started here; left: an engine ran already, and goes on.
started=no
card_waits=no
say_ready() {
  if [ "$card_waits" != yes ] && "$bin" status 2>/dev/null | grep -qF "Anyway Route $version runs"; then
    return 0
  fi
  say ""
  say "Anyway Route $version is ready. Nothing was stopped: the engine that runs goes on as it is."
  if [ "$card_waits" = yes ]; then say "  The sound card chosen above is taken up with it."; fi
  say "  To change over (its sound stops for a few seconds): $1"
}
if [ "$service" = yes ] && [ "$(id -u)" = 0 ]; then
  say ""
  say "Running as root: no service set up. Run this script as your own user to have one."
  service=no
fi
if [ "$service" = yes ] && [ "$os" = Linux ]; then
  say ""
  unit_src="$src/dist/systemd/user/anyway-route.service"
  unit_dir="${XDG_CONFIG_HOME:-$HOME/.config}/systemd/user"
  if ! command -v systemctl >/dev/null 2>&1 || ! systemctl --user show-environment >/dev/null 2>&1; then
    say "No systemd user session here (a container, or logged in with su?): no service set up."
    say "Start it by hand with: $(shell_quote "$bin")"
  elif [ ! -f "$unit_src" ]; then
    say "This release has no service file; start it by hand with: $(shell_quote "$bin")"
  else
    if [ -n "$card" ] && [ "$card" != "$had_card" ]; then
      write_env_card "$env_file" "$card" || die "could not write --card $card into $env_file"
      say "Sound card: --card $card ($card_why), written to $env_file."
      if [ "$card_moved" = yes ]; then
        say "  This upgrade moves the engine from this machine's sound device to its own virtual"
        say "  card, \"Anyway Route\", among the system's outputs and inputs; the patch is kept."
        say "  The old service.env is $env_file.bak. To keep the sound device:"
        say "    curl -fsSL https://raw.githubusercontent.com/$repo/main/scripts/install.sh | sh -s -- --card device"
      fi
    elif [ -n "$card" ]; then
      say "Sound card: --card $card ($card_why)."
    else
      say "Sound card: as before (no --card in $env_file: the sound device the patch names)."
      [ -n "${card_why:-}" ] && say "  Not moved to the virtual card: $card_why."
    fi
    # The PipeWire card's outputs also play to the speakers unless --no-speakers is given.
    if [ "${card:-$had_card}" = virtual ] && [ -n "${variant:-}" ]; then
      if grep '^ANYWAY_ROUTE_ARGS=' "$env_file" 2>/dev/null | grep -q -- '--no-speakers'; then
        say "  Its outputs are not played to your speakers (--no-speakers in $env_file)."
      else
        say "  Its outputs also play to your speakers (the default output). To turn that off, add"
        say "  --no-speakers to ANYWAY_ROUTE_ARGS in $env_file, then: systemctl --user restart anyway-route"
      fi
    fi
    mkdir -p "$unit_dir"
    # The unit names %h/.local/bin/anyway-route; put in the path installed.
    bin_escaped=$(printf '%s' "$bin" | sed 's/[&|\\]/\\&/g')
    sed "s|^ExecStart=%h/.local/bin/anyway-route |ExecStart=$bin_escaped |" "$unit_src" >"$unit_dir/anyway-route.service"
    systemctl --user daemon-reload
    systemctl --user enable anyway-route.service >/dev/null 2>&1 || die "could not enable the service (systemctl --user enable anyway-route)"
    # --no-block: the unit is Type=notify and says it is ready only once the engine runs on an
    # interface, which may wait (no network yet); this script does not wait with it.
    # The journal from here on only: an earlier run's address is not this one's.
    log_since=$(date '+%Y-%m-%d %H:%M:%S')
    # An engine that runs is left alone: it goes on with the program it has, and a person
    # changes it over when its sound may stop.
    case "$(systemctl --user is-active anyway-route.service 2>/dev/null || true)" in
      active | activating)
        if [ -n "$card" ] && [ "$card" != "$had_card" ]; then card_waits=yes; fi
        # Its page's address is in the journal from when it started.
        log_since="1 month ago"
        started=left ;;
    esac
  fi
  if [ "$started" = left ]; then
    change_over="systemctl --user restart anyway-route"
  elif [ -f "${unit_dir:-}/anyway-route.service" ] && [ -n "${log_since:-}" ]; then
    systemctl --user restart --no-block anyway-route.service || die "the service did not start: journalctl --user -u anyway-route"
    i=0
    state=$(systemctl --user is-active anyway-route.service 2>/dev/null || true)
    while [ "$state" != active ] && [ "$i" -lt 15 ]; do
      sleep 1; i=$((i + 1))
      state=$(systemctl --user is-active anyway-route.service 2>/dev/null || true)
    done
    started=yes
    if [ "$state" = active ]; then
      say "Started Anyway Route as a service of your user (systemd)."
    else
      said=$(systemctl --user show -p StatusText --value anyway-route.service 2>/dev/null || true)
      say "Anyway Route is set up as a service of your user (systemd), but is not running yet:"
      say "  ${said:-$state}"
      say "  It starts by itself once it can. What it says: journalctl --user -u anyway-route -e"
    fi
    # Kept running after logout and started at boot: lingering. Allowed for
    # yourself without sudo when logged in at the machine; over SSH it may
    # need it.
    if [ "$(loginctl show-user "$(id -un)" -p Linger --value 2>/dev/null || echo no)" != yes ]; then
      if loginctl enable-linger "$(id -un)" >/dev/null 2>&1 || as_root loginctl enable-linger "$(id -un)"; then
        say "  It starts at boot, before anyone logs in (loginctl enable-linger)."
      else
        say "  To have it start at boot before anyone logs in, run the line above."
      fi
    fi
  fi
fi
if [ "$service" = yes ] && [ "$os" = Darwin ]; then
  say ""
  plist_src="$src/dist/launchd/$label.plist"
  plist="$HOME/Library/LaunchAgents/$label.plist"
  if [ ! -f "$plist_src" ]; then
    say "This release has no launchd file; start it by hand with: $(shell_quote "$bin")"
  else
    mkdir -p "$HOME/Library/LaunchAgents" "$HOME/Library/Logs/anyway-route"
    home_escaped=$(printf '%s' "$HOME" | sed 's/[&|\\]/\\&/g')
    bin_escaped=$(printf '%s' "$bin" | sed 's/[&|\\]/\\&/g')
    sed -e "s|HOME_FOLDER|$home_escaped|g" -e "s|PROGRAM_PATH|$bin_escaped|g" "$plist_src" >"$plist.new"
    mv -f "$plist.new" "$plist"
    # An engine that runs is left alone, as on Linux. launchd reads the agent's file again only
    # when it is loaded anew.
    if launchctl print "gui/$(id -u)/$label" 2>/dev/null | grep -q 'state = running'; then
      started=left
    fi
  fi
  if [ "$started" = left ]; then
    change_over="launchctl bootout gui/$(id -u)/$label; sleep 3; launchctl bootstrap gui/$(id -u) $(shell_quote "$plist")"
  elif [ -f "$plist_src" ]; then
    launchctl bootout "gui/$(id -u)/$label" >/dev/null 2>&1 || true
    # The log is appended to: only the lines after these are this run's.
    log_lines=$(wc -l 2>/dev/null <"$HOME/Library/Logs/anyway-route/output.log" || echo 0)
    log_lines=$((log_lines + 0))
    # bootout returns before the job is gone; bootstrap again until it takes.
    i=0
    until launchctl bootstrap "gui/$(id -u)" "$plist" 2>/dev/null; do
      i=$((i + 1))
      [ "$i" -lt 10 ] || die "launchd did not take the service: launchctl bootstrap gui/$(id -u) $plist"
      sleep 1
    done
    started=yes
    say "Started Anyway Route as a launchd agent: it runs while you are logged in, and"
    say "starts at each login. Its output: ~/Library/Logs/anyway-route/output.log"
  fi
fi

# --- Where the page is -------------------------------------------------------

case ":${PATH:-}:" in
  *":$bindir:"*) ;;
  *)
    say ""
    say "$bindir is not on your PATH (only needed to type anyway-route yourself). Add it,"
    say "for example in ~/.profile (macOS: ~/.zprofile):"
    say "  export PATH=$(shell_quote "$bindir"):\"\$PATH\""
    ;;
esac

say ""
if [ "$started" != no ]; then
  name=$(local_name || true)
  url=$(page_url || true)
  say "The routing page, in a browser on a phone or computer on this network:"
  if [ -n "$url" ]; then
    say "  $url   (by address: always works)"
  else
    say "  (its address is not known yet; see the line below once it runs)"
  fi
  [ -n "$name" ] && say "  http://$name:8080/   (by name)"
  say "  http://anyway.local:8080/   (by name: whichever Anyway Route engine holds it)"
  say "A name does not open on some phones, on ChromeOS, or in Chrome with \"Use secure DNS\""
  say "on: use the address. Bookmark it; if the router gives this computer a new address,"
  say "find it again with the line below, or in the router's list of devices."
  if [ "$os" = Linux ]; then
    say "Its address and what it is doing: journalctl --user -u anyway-route -o cat | grep 'web:'"
  else
    say "Its address and what it is doing: grep 'web:' ~/Library/Logs/anyway-route/output.log"
  fi
else
  if [ "$os" = Linux ] && [ -n "${card:-}" ]; then
    say "Start it with: $(shell_quote "$bin") run --card $card   (it prints the routing page's address)"
  else
    say "Start it with: $(shell_quote "$bin")   (it prints the routing page's address)"
  fi
fi
say "Remove it with: curl -fsSL https://raw.githubusercontent.com/$repo/main/scripts/install.sh | sh -s -- --uninstall"
# Last, so that it is seen.
if [ "${started:-}" = left ]; then say_ready "$change_over"; fi
}

main "$@"

#!/bin/sh
# SPDX-License-Identifier: AGPL-3.0-or-later
# Copyright (C) 2026 Chase Fiore

# Tests scripts/install.sh's check of the build attestation (docs/verifying-downloads.md)
# with a stand-in `gh` first on PATH, which answers as told and writes down what it was asked:
# no network, no GitHub account, nothing built. Against a release folder made here (a stand-in
# program in each archive, with SHA256SUMS), installed into a temporary prefix with a
# temporary HOME, --no-sudo and --no-service: nothing of the machine's own is touched.
#
# Usage: sh scripts/test-install-attestation.sh
# Runs where install.sh does (Linux x86-64 or arm64 with the sound library, or macOS on Apple
# silicon). release.yml's job "install.sh on ..." runs it on each.

set -eu
here=$(cd "$(dirname "$0")" && pwd)
work=$(mktemp -d 2>/dev/null || mktemp -d -t install-attestation)
trap 'rm -rf "$work"' EXIT
fail() { echo "test-install-attestation: FAILED: $*" >&2; exit 1; }

# A release folder: every archive install.sh may pick, each with a stand-in program.
make_release() {
  _version=$1
  _dir="$work/releases/v$_version"
  mkdir -p "$_dir"
  for _t in x86_64-unknown-linux-gnu aarch64-unknown-linux-gnu x86_64-unknown-linux-gnu-pipewire \
            aarch64-unknown-linux-gnu-pipewire x86_64-unknown-linux-musl aarch64-unknown-linux-musl \
            aarch64-apple-darwin; do
    _name="anyway-route-$_version-$_t"
    mkdir -p "$work/pack/$_name"
    printf '#!/bin/sh\necho "anyway-route %s"\n' "$_version" >"$work/pack/$_name/anyway-route"
    chmod 755 "$work/pack/$_name/anyway-route"
    echo licence >"$work/pack/$_name/LICENSE"
    (cd "$work/pack" && tar -czf "$_dir/$_name.tar.gz" "$_name")
  done
  if command -v sha256sum >/dev/null 2>&1; then
    (cd "$_dir" && sha256sum anyway-route-* >SHA256SUMS)
  else
    (cd "$_dir" && shasum -a 256 anyway-route-* >SHA256SUMS)
  fi
}

# The stand-in gh: `gh attestation verify --help` names --source-ref unless GH_FAKE_OLD is
# set; a verify writes its arguments to $GH_FAKE_LOG and ends with status $GH_FAKE_STATUS.
mkdir -p "$work/bin" "$work/home"
cat >"$work/bin/gh" <<'GH'
#!/bin/sh
case " $* " in
  *" --help "*) [ -n "${GH_FAKE_OLD:-}" ] || echo "      --source-ref string"; exit 0 ;;
esac
printf '%s\n' "$@" >"$GH_FAKE_LOG"
[ "${GH_FAKE_STATUS:-0}" = 0 ] || echo "Error: stand-in gh, status $GH_FAKE_STATUS" >&2
exit "${GH_FAKE_STATUS:-0}"
GH
chmod 755 "$work/bin/gh"
log="$work/gh.log"

# run NAME VERSION [install.sh options]: installs into $work/prefix-NAME; its output is in
# $work/out-NAME and its status in $status.
run() {
  _n=$1 _v=$2
  shift 2
  rm -f "$log"
  status=0
  HOME="$work/home" PATH="$work/bin:$PATH" GH_FAKE_LOG="$log" \
    ANYWAY_ROUTE_RELEASES_URL="file://$work/releases" \
    sh "$here/install.sh" --version "$_v" --prefix "$work/prefix-$_n" --no-sudo --no-service "$@" \
    >"$work/out-$_n" 2>&1 || status=$?
}
installed() { [ -x "$work/prefix-$1/bin/anyway-route" ]; }
said() { grep -q -- "$2" "$work/out-$1" || { cat "$work/out-$1"; fail "$1: did not say '$2'"; }; }

make_release 9.9.9
make_release 0.1.0-beta.3

# 1. An attestation that passes: installed, and gh was asked for this repository, its release
#    workflow, this version's tag and GitHub's runners.
GH_FAKE_STATUS=0 run ok 9.9.9
[ "$status" = 0 ] || { cat "$work/out-ok"; fail "ok: install.sh failed"; }
installed ok || fail "ok: not installed"
said ok "build attestation ok"
for want in attestation verify --repo Anyway-Audio/anyway-route --signer-workflow \
            Anyway-Audio/anyway-route/.github/workflows/release.yml --source-ref refs/tags/v9.9.9 \
            --deny-self-hosted-runners; do
  grep -q -x -- "$want" "$log" || { cat "$log"; fail "ok: gh was not given '$want'"; }
done
grep -q -- 'anyway-route-9\.9\.9-.*\.tar\.gz$' "$log" || fail "ok: gh was not given the archive"

# 2. No attestation that passes: refused, nothing installed.
GH_FAKE_STATUS=1 run refused 9.9.9
[ "$status" != 0 ] || fail "refused: install.sh went on without an attestation"
installed refused && fail "refused: installed all the same"
said refused "REFUSED"
said refused "Nothing was installed"

# 3. gh not signed in (its status 4): said, and installed on the checksum; required: not.
GH_FAKE_STATUS=4 run signedout 9.9.9
[ "$status" = 0 ] || { cat "$work/out-signedout"; fail "signedout: install.sh failed"; }
installed signedout || fail "signedout: not installed"
said signedout "NOT checked: gh is not signed in"
GH_FAKE_STATUS=4 run signedout-required 9.9.9 --require-attestation
[ "$status" != 0 ] || fail "signedout-required: install.sh went on"
installed signedout-required && fail "signedout-required: installed all the same"
said signedout-required "could not be checked"

# 4. A gh too old to check: said, installed; required: not.
GH_FAKE_OLD=1 GH_FAKE_STATUS=1 run old 9.9.9
[ "$status" = 0 ] || { cat "$work/out-old"; fail "old: install.sh failed"; }
said old "NOT checked: this gh is too old"
[ ! -e "$log" ] || fail "old: gh was asked to verify"
GH_FAKE_OLD=1 ANYWAY_ROUTE_ATTESTATION=require run old-required 9.9.9
[ "$status" != 0 ] || fail "old-required: install.sh went on"
installed old-required && fail "old-required: installed all the same"

# 5. Turned off: gh is not asked, installed, and said.
GH_FAKE_STATUS=1 run off 9.9.9 --no-attestation
[ "$status" = 0 ] || { cat "$work/out-off"; fail "off: install.sh failed"; }
installed off || fail "off: not installed"
[ ! -e "$log" ] || fail "off: gh was asked"
said off "not checked (turned off)"

# 6. A release from before attestations: said, installed, gh not asked; required: refused.
GH_FAKE_STATUS=1 run before 0.1.0-beta.3
[ "$status" = 0 ] || { cat "$work/out-before"; fail "before: install.sh failed"; }
installed before || fail "before: not installed"
[ ! -e "$log" ] || fail "before: gh was asked"
said before "NOT checked: 0.1.0-beta.3 was released before attestations"
GH_FAKE_STATUS=0 run before-required 0.1.0-beta.3 --require-attestation
[ "$status" != 0 ] || fail "before-required: install.sh went on"
installed before-required && fail "before-required: installed all the same"

# 7. An unknown setting is refused before anything is downloaded.
ANYWAY_ROUTE_ATTESTATION=maybe run setting 9.9.9
[ "$status" != 0 ] || fail "setting: ANYWAY_ROUTE_ATTESTATION=maybe was taken"
said setting "auto, require or off"

echo "test-install-attestation: ok (7 cases)"

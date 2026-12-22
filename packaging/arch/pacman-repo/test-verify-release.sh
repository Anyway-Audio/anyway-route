#!/bin/sh
# SPDX-License-Identifier: AGPL-3.0-or-later
# Copyright (C) 2026 Chase Fiore

# Tests verify-release.sh with a stand-in `gh` first on PATH, which answers as told and
# writes down what it was asked: no network, no account. Usage: sh test-verify-release.sh

set -eu
here=$(cd "$(dirname "$0")" && pwd)
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
fail() { echo "test-verify-release: FAILED: $*" >&2; exit 1; }

# A copy of the script with a pin list of its own: one pinned file.
mkdir -p "$work/bin" "$work/repo" "$work/files"
cp "$here/verify-release.sh" "$work/repo/"
echo "a package released before attestations" >"$work/files/old.pkg.tar.zst"
echo "a package of a later release" >"$work/files/new.pkg.tar.zst"
printf '# a comment\n%s  old.pkg.tar.zst\n' "$(sha256sum "$work/files/old.pkg.tar.zst" | cut -d' ' -f1)" >"$work/repo/unattested.sha256"

sha=0123456789abcdef0123456789abcdef01234567
cat >"$work/bin/gh" <<'GH'
#!/bin/sh
echo "$*" >>"$GH_FAKE_LOG"
case "$1 $2" in
  "api repos/Anyway-Audio/anyway-route/git/ref/tags/"*) echo "$GH_FAKE_REF" ;;
  "api repos/Anyway-Audio/anyway-route/git/tags/"*) echo "commit $GH_FAKE_SHA" ;;
  "api repos/Anyway-Audio/anyway-route/compare/main..."*) echo "$GH_FAKE_COMPARE" ;;
  "attestation verify")
    [ "$GH_FAKE_STATUS" = 0 ] || echo "Error: stand-in gh: no attestations found" >&2
    exit "$GH_FAKE_STATUS" ;;
  *) echo "stand-in gh: unexpected: $*" >&2; exit 9 ;;
esac
GH
chmod 755 "$work/bin/gh"
log="$work/gh.log"

# run NAME STATUS COMPARE TAG FILE...: output in $work/out-NAME, status in $status.
run() {
  _n=$1 _s=$2 _c=$3
  shift 3
  rm -f "$log"
  status=0
  PATH="$work/bin:$PATH" GH_FAKE_LOG="$log" GH_FAKE_SHA="$sha" GH_FAKE_REF="${ref:-commit $sha}" GH_FAKE_STATUS="$_s" GH_FAKE_COMPARE="$_c" \
    GITHUB_ACTIONS="" sh "$work/repo/verify-release.sh" "$@" >"$work/out-$_n" 2>&1 || status=$?
}
said() { grep -q -- "$2" "$work/out-$1" || { cat "$work/out-$1"; fail "$1: did not say '$2'"; }; }

# 1. A pinned file passes, and gh is not asked.
run pinned 1 diverged v0.1.0-beta.3 "$work/files/old.pkg.tar.zst"
[ "$status" = 0 ] || { cat "$work/out-pinned"; fail "pinned: refused"; }
said pinned "ok, pinned"
[ ! -e "$log" ] || fail "pinned: gh was asked"

# 2. The same file with one byte more is no longer the pinned one: without an attestation, refused.
cp "$work/files/old.pkg.tar.zst" "$work/files/changed.pkg.tar.zst"
printf x >>"$work/files/changed.pkg.tar.zst"
run changed 1 behind v0.1.0-beta.3 "$work/files/changed.pkg.tar.zst"
[ "$status" = 1 ] || fail "changed: status $status, not 1"
said changed "REFUSED: changed.pkg.tar.zst"
said changed "nothing is signed or published"

# 3. An attested file passes, and gh was asked for the repository, the workflow, the tag, the
#    tag's commit and GitHub's runners.
run attested 0 behind v0.1.0-beta.4 "$work/files/new.pkg.tar.zst"
[ "$status" = 0 ] || { cat "$work/out-attested"; fail "attested: refused"; }
said attested "ok, attested"
grep -q -x -- "api repos/Anyway-Audio/anyway-route/git/ref/tags/v0.1.0-beta.4 --jq .object.type + \" \" + .object.sha" "$log" || { cat "$log"; fail "attested: the tag was not asked for"; }
if grep -q "/commits/" "$log"; then fail "attested: asked by a name that a branch could also have"; fi
grep -q -x -- "api repos/Anyway-Audio/anyway-route/compare/main...$sha --jq .status" "$log" || fail "attested: main was not compared"
grep -q -x -- "attestation verify $work/files/new.pkg.tar.zst --repo Anyway-Audio/anyway-route --signer-workflow Anyway-Audio/anyway-route/.github/workflows/release.yml --source-ref refs/tags/v0.1.0-beta.4 --source-digest $sha --deny-self-hosted-runners" "$log" ||
  { cat "$log"; fail "attested: gh attestation verify was not asked as it must be"; }

# 4. One file with no attestation among good ones: refused as a whole, each file said.
run mixed 1 identical v0.1.0-beta.4 "$work/files/old.pkg.tar.zst" "$work/files/new.pkg.tar.zst"
[ "$status" = 1 ] || fail "mixed: status $status, not 1"
said mixed "ok, pinned"
said mixed "REFUSED: new.pkg.tar.zst"

# 5. A tag whose commit is not on main: refused before any attestation is asked for.
for state in ahead diverged ""; do
  run offmain 0 "$state" v0.1.0-beta.4 "$work/files/new.pkg.tar.zst"
  [ "$status" = 1 ] || fail "offmain ($state): status $status, not 1"
  said offmain "REFUSED"
  if grep -q "^attestation verify" "$log"; then fail "offmain ($state): the attestation was asked for"; fi
done

# 6. Not a release tag, and not a plain file: refused.
for tag in main v1 "v0.1.0-beta.4 --repo x/y" v0.1.0-beta.4/../x ""; do
  run badtag 0 behind "$tag" "$work/files/new.pkg.tar.zst"
  [ "$status" = 1 ] || fail "badtag ('$tag'): status $status, not 1"
  said badtag "REFUSED"
  [ ! -e "$log" ] || fail "badtag ('$tag'): gh was asked"
done
ln -s "$work/files/old.pkg.tar.zst" "$work/files/link.pkg.tar.zst"
run link 0 behind v0.1.0-beta.3 "$work/files/link.pkg.tar.zst"
[ "$status" = 1 ] || fail "link: status $status, not 1"
said link "not a plain file"

# 7. A signed or annotated tag: its object is read for the commit. A tag that names no commit
#    is refused.
tagobj=fedcba9876543210fedcba9876543210fedcba98
ref="tag $tagobj" run annotated 0 behind v0.1.0-beta.4 "$work/files/new.pkg.tar.zst"
[ "$status" = 0 ] || { cat "$work/out-annotated"; fail "annotated: refused"; }
grep -q "^api repos/Anyway-Audio/anyway-route/git/tags/$tagobj " "$log" || fail "annotated: the tag object was not read"
grep -q -- "--source-digest $sha " "$log" || fail "annotated: the attestation was not asked for the commit"
ref="tree $sha" run notcommit 0 behind v0.1.0-beta.4 "$work/files/new.pkg.tar.zst"
[ "$status" = 1 ] || fail "notcommit: status $status, not 1"
said notcommit "names no commit"

echo "test-verify-release: ok (7 cases)"

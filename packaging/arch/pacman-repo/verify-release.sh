#!/bin/sh
# SPDX-License-Identifier: AGPL-3.0-or-later
# Copyright (C) 2026 Chase Fiore

# Says whether files taken from an Anyway Route release may be signed and published by this
# repository. A file passes in one of two ways, and is refused otherwise:
#
#   1. Its build attestation passes (GitHub artifact attestations, checked by
#      `gh attestation verify`): the file, by its SHA-256, was built by the workflow
#      .github/workflows/release.yml of Anyway-Audio/anyway-route, run for the tag TAG, at the
#      commit that tag names, on a runner of GitHub's; and that commit is on anyway-route's
#      main branch. A file put into a release by hand, by another workflow, from another
#      repository, from a tag off main, or changed after it was built, has no such attestation.
#   2. Its SHA-256 is in unattested.sha256, beside this script: the packages released before
#      Anyway Route made attestations (up to 0.1.0-beta.3), pinned as they were when this check
#      was added. Nothing is ever added to that list.
#
# What is still trusted: GitHub (its runners, and its account of which workflow ran, on which
# ref), Sigstore (the attestation's signature), `gh`, and whoever can change anyway-route's
# main branch or its release workflow there. The release's own SHA256SUMS is not trusted for
# this: whoever can change a release can change it too.
#
# Usage: sh verify-release.sh TAG FILE...
# TAG is the release's tag (v0.1.0, v0.1.0-beta.4). Needs gh (with GH_TOKEN, or signed in) and
# sha256sum. Ends with status 0 when every file passes; 1, saying REFUSED for each file that
# does not, otherwise.

set -eu
repo="Anyway-Audio/anyway-route"
workflow="$repo/.github/workflows/release.yml"
here=$(cd "$(dirname "$0")" && pwd)
pins="$here/unattested.sha256"

err() {
  if [ -n "${GITHUB_ACTIONS:-}" ]; then echo "::error::$*"; fi
  echo "verify-release: $*" >&2
}
[ "$#" -ge 2 ] || { echo "usage: sh verify-release.sh TAG FILE..." >&2; exit 2; }
tag=$1
shift
# The shapes release.yml allows a version, and no other character.
printf '%s\n' "$tag" | grep -Eqx 'v[0-9]+\.[0-9]+\.[0-9]+(-(alpha|beta|rc)\.[0-9]+)?' ||
  { err "REFUSED: '$tag' is not a release tag of Anyway Route"; exit 1; }
[ -f "$pins" ] || { err "REFUSED: $pins is missing"; exit 1; }

# The commit the tag names, which must be on main: asked once, and only when a file needs it.
commit=""
tag_commit() {
  # The tag itself, refs/tags/TAG and nothing else of that name (a branch called TAG is not
  # asked about). A signed or annotated tag is an object of its own, which names the commit.
  ref=$(gh api "repos/$repo/git/ref/tags/$tag" --jq '.object.type + " " + .object.sha') ||
    { err "REFUSED: could not read $repo's tag $tag"; exit 1; }
  if [ "${ref%% *}" = tag ]; then
    ref=$(gh api "repos/$repo/git/tags/${ref#* }" --jq '.object.type + " " + .object.sha') ||
      { err "REFUSED: could not read the tag object of $repo's tag $tag"; exit 1; }
  fi
  commit=${ref#* }
  { [ "${ref%% *}" = commit ] && printf '%s\n' "$commit" | grep -Eqx '[0-9a-f]{40}'; } ||
    { err "REFUSED: $repo's tag $tag names no commit ('$ref')"; exit 1; }
  # base...head: "behind" or "identical" when main holds the commit.
  on_main=$(gh api "repos/$repo/compare/main...$commit" --jq .status) ||
    { err "REFUSED: could not compare $tag ($commit) with $repo's main"; exit 1; }
  case "$on_main" in
    identical | behind) ;;
    *) err "REFUSED: $tag ($commit) is not on $repo's main branch (GitHub says '$on_main'): nothing from it is signed"; exit 1 ;;
  esac
}

refused=0
for f in "$@"; do
  name=${f##*/}
  if [ ! -f "$f" ] || [ -L "$f" ]; then
    err "REFUSED: $name is not a plain file"
    refused=1
    continue
  fi
  sum=$(sha256sum "$f" | cut -d' ' -f1)
  if grep -q "^$sum  " "$pins"; then
    echo "ok, pinned (released before attestations): $name $sum"
    continue
  fi
  [ -n "$commit" ] || tag_commit
  if out=$(gh attestation verify "$f" --repo "$repo" --signer-workflow "$workflow" \
    --source-ref "refs/tags/$tag" --source-digest "$commit" --deny-self-hosted-runners 2>&1); then
    echo "ok, attested ($workflow at $tag, $commit): $name $sum"
  else
    printf '%s\n' "$out" | sed 's/^/  gh: /' >&2
    err "REFUSED: $name ($sum) has no build attestation that passes: nothing shows that $workflow built it at $tag ($commit)"
    refused=1
  fi
done
if [ "$refused" != 0 ]; then
  err "$tag: nothing is signed or published"
  exit 1
fi

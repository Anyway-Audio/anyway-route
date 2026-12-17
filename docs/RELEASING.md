# Releasing

How an Anyway Route release is made and what is checked first. Anyway Route is in alpha
and has made no release yet: every crate here has `publish = false` and no
tag exists. This page is the policy that applies from the first one, in the
shape of Paradiso's `docs/RELEASING.md`.

## What a pull request must pass

`main` takes changes only by pull request, and force-push and deletion are
refused. Read from the repository's rulesets on 2026-12-17
(`env -u GH_TOKEN gh api repos/Anyway-Audio/anyway-route/rulesets`): the ruleset
requires these status checks, with no bypass actors and zero approving
reviews, so the pull request and its checks are the gate:

- "Linux", "macOS" and "Commits are signed off".

CI (`.github/workflows/ci.yml`) also runs "Privacy scan and licence
notices", "MSRV, Linux (1.88)" and "Dependency audit
(cargo-deny)". They are not in the ruleset's list until the owner adds
them; until then a release is made only from a `main` where they were
green. "MSRV, macOS (1.88)" (`.github/workflows/msrv-macos.yml`) runs on
pushes to `main` and nightly, not on pull requests: check it is green on
the release commit.

## Before a release

Run on the commit to be released:

    cargo fmt --all --check
    cargo clippy --workspace --all-targets -- -D warnings
    cargo test --workspace
    cargo doc --workspace --no-deps
    scripts/test-privacy-scan.sh
    scripts/privacy-scan.sh
    scripts/check-licence-notice.sh
    cargo deny --locked check

then the hardware checks the release note names, and say in the release
note which were not run. Move the CHANGELOG's "Unreleased" entries under
the new version.

## The privacy scan

`scripts/privacy-scan.sh` fails on private addresses (10/8, 172.16/12,
192.168/16, 100.64/10, 169.254/16, IPv6 unique-local and link-local), MAC
addresses and clock identities that are not synthetic, host names ending
`.local`, `.lan`, `.home` or `.internal`, home folders and mail addresses
in the tracked files (`scripts/privacy-scan.sh --help` has the rest).
Documentation addresses (192.0.2.0/24, 198.51.100.0/24, 203.0.113.0/24,
`2001:db8::/32`) and `example.com` are never findings: use them in tests
and text. An exception goes in `scripts/privacy-allowlist.txt` with a
count and a reason.

Real host names, network names and serial numbers cannot be told from
other words by a pattern. They belong in a private deny-list: a file of
one string per line, kept outside the repository and never committed,
named in `ANYWAY_ROUTE_PRIVACY_DENYLIST` (`CIELO_PRIVACY_DENYLIST` still works for one release) when the scan is run by hand before a
release. CI does not have it.

## Yanking

A published version is yanked only when it is harmful:

- it has a security fault;
- it corrupts audio or timing for others on the network;
- it does not build from crates.io.

Never for an API change, and never because a newer version exists: that is
fixed by a new version, and superseded pre-releases stay. A yank is
`cargo yank --version <version> <crate>` and is never followed by
deleting the tag. Each yank gets a line in [CHANGELOG.md](../CHANGELOG.md)
with the reason, and the fixed version is published.

## Tags

One annotated tag per release, on the commit released, pushed to the
remote: `v<version>`, e.g. `v0.1.0-beta.1`. A pushed tag never moves and
is never deleted; a mistake is fixed by a new version and a new tag. The
tag ruleset "release tags: no move, no deletion" is active for
`refs/tags/v*` and has no bypass actors.

## Not yet decided

- The order and names of publishing, if Anyway Route's crates are ever published
  (none is today).
- Semver checking: with no crate published there is no baseline; add
  `cargo-semver-checks` when the first one is.

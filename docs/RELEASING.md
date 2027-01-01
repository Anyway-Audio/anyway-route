# Releasing

How an Anyway Route release is made and what is checked first. Anyway Route is in beta
from `0.1.0-beta.1` (alpha before it).
`0.1.0-alpha.1` (2026-12-18) was published to crates.io only, with no programs;
`0.1.0-alpha.2` is the first release with programs (the GitHub release below) and is not
on crates.io, since `anyway-route-core` then took `anyway-control-nmos` from git.
`0.1.0-alpha.3` and later are on both, the crates published through `publish.yml` (see "Trusted
publishing" below). Three crates are
published, `anyway-route-core`, `anyway-route` and `anyway-route-cli`
(the program `anyway-route`); `face-on-loopback` (a bench tool), `lines-lab` (for the test of the Dante output blocks),
`words` (the sentences and their languages, `words/README.md`) and
`anyway-route-fuzz` keep `publish = false`. This page is the policy, in the shape of
Anyway Stream's `docs/RELEASING.md`.

## What a pull request must pass

`main` takes changes only by pull request, and force-push and deletion are
refused. Read from the repository's rulesets on 2026-12-17
(`env -u GH_TOKEN gh api repos/Anyway-Audio/anyway-route/rulesets`): the ruleset
requires these status checks, with no bypass actors and zero approving
reviews, so the pull request and its checks are the gate:

- "Linux", "macOS" and "Commits are signed off".

CI (`.github/workflows/ci.yml`) also runs "Privacy scan and licence
notices", "MSRV, Linux" and "Dependency audit
(cargo-deny)". They are not in the ruleset's list until the owner adds
them; until then a release is made only from a `main` where they were
green. "MSRV, macOS" (`.github/workflows/msrv-macos.yml`) runs on
pushes to `main` and nightly, not on pull requests: check it is green on
the release commit.

## Before a release

Run on the commit to be released:

    cargo fmt --all --check
    cargo clippy --workspace --all-targets -- -D warnings
    cargo test --workspace
    cargo doc --workspace --no-deps
    cargo rustdoc -p anyway-route-cli --bin anyway-route --target-dir target/doc-cli -- --document-private-items
    scripts/test-privacy-scan.sh
    scripts/privacy-scan.sh
    scripts/check-licence-notice.sh
    cargo deny --locked check

then the hardware checks the release note names, and say in the release
note which were not run. Move the CHANGELOG's "Unreleased" entries under
the new version.

**The unit files must suit the release before.** An update leaves the engine of the release
before running under the new unit files ([service.md](service.md), "An update stops nothing"), and
systemd applies some settings of a running service as soon as it reads them (`MemoryMax=`,
`WatchdogSec=`). So one release does not lower a limit, or ask for a sign of life, that the
engine of the release before cannot keep. The job "An update on ..." runs that release under them
(`packaging/linux/test-upgrade.sh`).

**The site's `versions.json`, last.** The engines ask `https://anyway.audio/versions.json` once a day, so it names a version only
when its packages can be had. The job "The site's versions.json" writes it as a file of the run and publishes nothing. By hand,
keeping the other products' versions: `scripts/versions-json.sh <version> <the site's file>`; the result goes into the site's
repository. It has to come without a redirect, with the answer's date (every web server sends it), under 4 KB.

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

A release version is `MAJOR.MINOR.PATCH`, or that with `-alpha.N`, `-beta.N` or `-rc.N`
(N at most 99, PATCH at most 64): the Windows installer's version is made from it
([packaging/windows.md](packaging/windows.md), "Version numbers"), and the release workflow
refuses any other shape before it builds.

One annotated tag per release, on the commit released, pushed to the
remote: `v<version>`, e.g. `v0.1.0-beta.4`. A pushed tag never moves and
is never deleted; a mistake is fixed by a new version and a new tag. The
tag ruleset "release tags: no move, no deletion" is active for
`refs/tags/v*` and has no bypass actors.

**Only the owner may create a `v*` tag: required.** A `v*` tag runs the release workflow as it
is in the tagged commit, and the environment `signing` lets any `v*` tag ask for the signing
keys. So who can push such a tag can, with one approval, get anything signed and released
under this repository's name; `gh attestation verify` by hand does not show that a tag is on
`main` ([verifying-downloads.md](verifying-downloads.md)). The ruleset "release tags: only the
owner creates" (target: tags `v*`; rule: restrict creations; bypass: the owner, as repository
admin) must be active before a release is tagged. Check:
`env -u GH_TOKEN gh api repos/Anyway-Audio/anyway-route/rulesets`.

## The crates of Anyway Base

`anyway-dns` and `anyway-stream-proto` come from Anyway Base
(https://github.com/Anyway-Audio/anyway-base), the repository of the crates
the Anyway products share. They are required by an ordinary requirement
(`"0.1.0-beta.4"`, `"0.1.0-beta.7"`: that version or any later 0.1), never
`=`, and a release of Anyway Base needs no release here: `Cargo.lock` takes
a newer one when `cargo update` or Dependabot moves it. The crates of
Anyway Stream and Anyway Control are still pinned with `=`, and move only
in a release's pin change. While a published `anyway-stream` or
`anyway-control-discovery` still pins an Anyway Base crate with `=` (up to
their 0.1.0-beta.7), `Cargo.lock` cannot hold a newer one than they name.

## First publish: 0.1.0-alpha.1 (done 2026-12-18)

Kept as the record of how it was made, and as the steps for the next publish (with its
version).

The three crates carry the workspace version; their path
dependencies on each other carry `version = "=<that version>"`. They depend
on `anyway-stream`, `anyway-stream-audio` and `anyway-stream-proto`
`=0.1.0-beta.5` and on `anyway-control-device`, `-face`, `-net`,
`-client`, `-discovery`, `-web` and `-nmos` `=0.1.0-beta.2`, all from crates.io:
no git dependency (cargo publish refuses one, and deny.toml allows no git source).

The owner publishes from their own machine with their own crates.io token
(never pasted into a log, a chat, an issue or a file: `cargo login`
prompts for it, or it is `CARGO_REGISTRY_TOKEN` in the owner's own shell).

1. Before anything: the `anyway-control-*` crates at `0.1.0-alpha.7` are on
   crates.io. The lock files in this branch were made with a local patch to
   `anyway-control-*` that was not committed, so `Cargo.lock` and
   `fuzz/Cargo.lock` still have the old `paradiso*` and `aes70-*` entries.
   The refresh is committed **on the release-prep branch**, after
   `anyway-control-*` is on crates.io and **before the pull request
   merges**, so that `main` never holds a lock that cannot resolve (CI
   builds `--locked`, and so does `publish.yml`). Refresh only what was
   renamed, not everything:
   `cargo update -p anyway-stream -p anyway-stream-audio -p anyway-stream-proto -p anyway-control-device -p anyway-control-net -p anyway-control-client`
   (or delete just the stale `paradiso*` and `aes70-*` entries and let
   cargo add the new ones), and the same for `fuzz/` with
   `--manifest-path fuzz/Cargo.toml`. Read the lock diff: only the renamed
   crates and what they bring may change, and no unrelated transitive crate
   (tokio, clap, libc and so on) may be bumped. Then
   `cargo metadata --locked --format-version 1 >/dev/null` and
   `cargo check --workspace --all-targets --locked` must pass.
2. A clean checkout of `main` at the merged release commit. Run the checks
   under "Before a release". `cargo package --list -p <crate>` for each
   crate shows `README.md` and `LICENSE`.
3. In dependency order, one at a time: `anyway-route-core`, `anyway-route`,
   `anyway-route-cli`. **Just before each publish, dry-run that crate**,
   and publish only if the dry run passes. The block skips a version that
   is already on crates.io (read with `curl` from the crates.io API: status
   200 for `/api/v1/crates/NAME/VERSION` means it exists), so after a
   failure the **same block is run again** and continues where it
   stopped. It stops at the first failure:

       (
         set -e
         v=0.1.0-alpha.1
         for c in anyway-route-core anyway-route anyway-route-cli; do
           if [ "$(curl -s -o /dev/null -w '%{http_code}' -A 'anyway-release-check' \
                   "https://crates.io/api/v1/crates/$c/$v")" = 200 ]; then
             echo "$c $v already published"; continue
           fi
           cargo publish --dry-run -p "$c"
           cargo publish -p "$c"
         done
       )

   Only the dry run of `anyway-route-core` can pass before anything is
   published: `anyway-route` needs `anyway-route-core` on the index, and
   `anyway-route-cli` needs both, so each dry run is in the loop, not
   all up front. If one fails to resolve a crate just published, wait and
   run the block again. The dry run of `anyway-route-core` that passed on
   the prepared branch was against a local copy of the `anyway-control-*`
   crates, so it is not a crates.io check: the first real dry run is the
   one in this block, after the lock refresh of step 1.
4. Make the signed tag on the commit published, and push it:
   `git tag -s v0.1.0-alpha.1 -m "Anyway Route 0.1.0-alpha.1"`, then
   `git push origin v0.1.0-alpha.1`. It matches the repository's tag
   ruleset "release tags: no move, no deletion", which covers
   `refs/tags/v*` and has rules `deletion`, `non_fast_forward` and `update`
   (read on 2026-12-17 with
   `env -u GH_TOKEN gh api repos/Anyway-Audio/anyway-route/rulesets`): it
   can be created once and never moved or deleted, so check the tag before
   pushing it.
5. Do not revoke the token before the trusted publishers below are set
   up and the first later publish has been made through the workflow.

## Programs (the GitHub release)

A release's prebuilt programs are made by `.github/workflows/release.yml`, on the
pushed tag `v<version>`, independently of crates.io (so a release can have programs
before or without the crates). It checks the tag against the workspace version,
builds `anyway-route` (`-p anyway-route-cli`, `--locked`) for
`x86_64-unknown-linux-gnu` and `aarch64-unknown-linux-gnu` (on Ubuntu 22.04, so glibc
2.35 or later: Debian 12, Raspberry Pi OS 64-bit, Ubuntu 22.04, current Fedora),
`aarch64-apple-darwin` and `x86_64-pc-windows-msvc` (the C runtime linked in), each on
a native runner; packs each with `LICENSE`, `README.md`, `CHANGELOG.md`,
`COMMERCIAL.md`, `TRADEMARKS.md`, `THIRD-PARTY-NOTICES.txt`
(`scripts/third-party-notices.py`) and `dist/` (the service files the install
scripts put in place); writes `SHA256SUMS`; runs `scripts/install.sh` against the
files on Linux x86-64 and arm64 and macOS, and `scripts/install.ps1` on Windows,
including the refusal of a changed archive; builds the Windows installer
(`anyway-route-<version>-x86_64-pc-windows-msvc.msi`, [packaging/windows.md](packaging/windows.md)),
installs and removes it on a Windows runner; builds the Debian packages
(`anyway-route-<version>-<linux target>.deb` and `anyway-route-desktop-<version>-<linux target>.deb`,
[packaging/apt.md](packaging/apt.md)) and installs them from a signed repository made in the
job, in Debian 12, Ubuntu 24.04 and Raspberry Pi OS containers; builds the static musl programs
(`anyway-route-<version>-<arch>-unknown-linux-musl.tar.gz`, [packaging/musl.md](packaging/musl.md))
in Alpine and runs them there; builds the RPM packages and their source packages
(`anyway-route-<version>-<linux target>.rpm`, `anyway-route-<version>.src.rpm`, and the same
for `anyway-route-desktop`, [packaging/rpm.md](packaging/rpm.md)) in AlmaLinux 9 and installs
and removes them in Fedora and AlmaLinux 9 containers; installs the desktop packages in Fedora,
Debian 12 and Ubuntu 24.04 containers for a user whose PipeWire runs and checks that the card
appears; builds the AUR package (`packaging/aur/`) from the run's archives in an
Arch Linux container; builds the pacman packages (`anyway-route-<pkgver>-1-<arch>.pkg.tar.zst`
and `anyway-route-desktop-...`, [packaging/pacman.md](packaging/pacman.md)) from the run's
archives and installs them from a signed pacman repository made in the job, in Arch Linux; builds the macOS package ([packaging/macos.md](packaging/macos.md)) and installs
and removes it on a macOS runner; then makes the build attestation of every release file and of
`SHA256SUMS` ([verifying-downloads.md](verifying-downloads.md)) and creates the tag's GitHub
release, a pre-release when the version has a pre-release part. A pull request that changes the
workflow, an install script, the notices script, `dist/` or `packaging/` runs the same dry run,
with no release; so does a run by hand (`workflow_dispatch`).

**The rehearsal says whether there would be a release.** The job "Would this be released" (`ready`)
asks, on a tag and in a run by hand on `main` alike, whether every job a release needs passed, and
fails when one did not or was skipped; the job that makes the release goes by its answer alone. So
before a tag: a run by hand on `main`, and that job green, with "would release: yes" in its log.
(The tag of 0.1.0-beta.4 had every job green and made no release: that condition had only ever been
asked on a tag.)

**A person approves each release.** The job "macOS signing and package" (`mac-sign`) runs under the
environment `signing` ([packaging/macos-signing.md](packaging/macos-signing.md)), which has a
required reviewer: after the tag is pushed the run waits there (GitHub sends a notice) until the
owner approves it in the run's page, *Review deployments*. Nothing is signed, attested or
released before that, since every later job needs that one. A run by hand on `main` waits the
same way; a pull request or a run by hand on another branch does not run that job (its
unsigned twin, `mac-unsigned`, packs the Mac files instead), signs nothing and does not wait.
The apt and pacman repositories each wait for an approval of their own before they sign the
release's packages: three approvals a release, each of which can be given from a phone
(github.com in the phone's browser).

**Attestations.** The `release` job attests the files it uploads, and nothing else can: a file
added to a release by hand has no attestation, so `scripts/install.sh` (with `gh`) and the apt
and pacman repositories refuse it. So never add or replace a release's file by hand; to fix a
release, make a new version. Creating the release by hand first, for the workflow to add its
files to, still works, as a draft or not, while the repository's *immutable releases* setting is
off; with it on (recommended: a published release's files and tag can then never be changed),
create it as a **draft** only, or let the workflow create it.

### Pinned build inputs

What a release is built with does not change unless a pull request changes it. The jobs that
only test (the containers the packages are installed in, the Mac of the install tests,
`MAC_TEST_RUNNER`) float on purpose: they should meet what users have.

| Input | Pinned how | Where | To move it |
|---|---|---|---|
| Rust toolchain | version | `RUST_TOOLCHAIN` in `release.yml` (all archives, `.deb`, MSI, the Mac program and driver, musl) | set the new version; the pull request's dry run builds everything with it |
| GitHub Actions | commit | each `uses:` | Dependabot, monthly |
| macOS runner | image version (`macos-26-intel` since 2026-12-23; `macos-26` before), one of GitHub's own | `MAC_BUILD_RUNNER` in `release.yml`, for `mac-driver` and the macOS build | name the new image in that one line |
| macOS runner that signs and packs | image version (`macos-26-intel`, or `macos-26` by hand), GitHub's own | `runs-on` of `mac-sign` and `mac-unsigned` in `release.yml`, and the input `mac_sign_runner` | the same labels in all three places |
| Linux runners | image version (`ubuntu-22.04`, for glibc 2.35) | `release.yml` | not moved without a decision on the oldest glibc |
| Build containers: `debian:12` (the `-pipewire` programs), `almalinux:9` (RPMs), `alpine:3.23` (musl), `archlinux` (pacman packages) | digest of the multi-architecture image (`@sha256:...`) | `release.yml` | `skopeo inspect --raw docker://docker.io/library/<image>:<tag> \| sha256sum`, in a pull request |
| nfpm, alsa-lib's source, rustup's installer | version and SHA-256 | `release.yml`, `packaging/musl/build-musl.sh` | new version and its published SHA-256 |
| Apple's Developer ID intermediate certificate | SHA-256 (its fingerprint, on apple.com/certificateauthority) | `release.yml`, `mac-package` | only when Apple issues a new one (this one ends 2031-09-17) |
| The Anyway Card driver | Anyway Stream's tag and commit; the built archive's SHA-256 is compared between the jobs | `packaging/macos/anyway-stream.pin` | with the bridge's version |
| Crates | `Cargo.lock` checksums, `--locked`, crates.io only | `Cargo.lock`, `deny.toml` | Dependabot, weekly |

The Mac files are for Apple silicon. If GitHub starts no Apple silicon Mac for this
repository (it did not on 2026-12-22 and 23: the jobs waited and were cancelled), write
`macos-26-intel` in `MAC_BUILD_RUNNER`. That one line is the switch, and each step asks the
machine what it is. An Intel Mac of GitHub's then builds the driver and the program across
(`--target aarch64-apple-darwin`); a release is still built and signed only on GitHub's own
machines. Signing and packing are on an Intel Mac already, whatever this line says
([packaging/macos-signing.md](packaging/macos-signing.md), "Which Mac signs"). An Intel Mac
cannot run what it built, so the program is then run, the package installed and the Anyway Card loaded into Core Audio on an Apple
silicon Mac that only tests (`MAC_TEST_RUNNER_FOR_INTEL_BUILD`; it reads no secret and
nothing it makes is released), by the jobs "install.sh on ...", "pkg on macOS" and "The
Anyway Card in Core Audio". A release waits for the first two. Tried on pull request 143:
the plug-in built on the Intel Mac has the same size, minimum macOS (11.0) and SDK as the
one built on Apple silicon, and differs in its install name (the build folder's path), its
UUID and some 3,000 bytes of code; Core Audio loaded it and the engine opened the card.

Not pinned: the packages `apt`, `dnf` and `pacman` install inside the build containers (signed
by their distributions, taken as of the day; the RPMs are built with AlmaLinux's own Rust, as
COPR builds them), the tools on GitHub's runner images, and WiX (by version from NuGet, with
no checksum of ours).

The user's guides ([getting-started](getting-started/README.md)) fetch the install
scripts from `main`
(`https://raw.githubusercontent.com/Anyway-Audio/anyway-route/main/scripts/install.sh`),
so the scripts must be on `main` before a release is announced.

After the release is out:

- **apt and pacman repositories:** within the hour Anyway-Audio/apt's and Anyway-Audio/pacman's
  workflows find the release's packages, check their attestations, and wait in their job
  `sign` for the owner's approval (the environment `signing` there): approve each
  ([packaging/apt.md](packaging/apt.md), [packaging/pacman.md](packaging/pacman.md)). A run
  that fails saying REFUSED means a package in a release is not what the release workflow
  built: do not approve anything; find out why.
- **AUR** (on hold while the AUR is down): `sh packaging/aur/bump.sh <version>` (it reads the release's `SHA256SUMS`), a pull
  request with the new `packaging/aur/PKGBUILD` and `.SRCINFO`, then the push to the AUR
  ([packaging/aur/PUBLISHING.md](../packaging/aur/PUBLISHING.md)), once the owner's AUR account
  exists.
- **COPR:** the tag's webhook builds it by itself once the owner has set COPR up
  ([packaging/rpm/COPR.md](../packaging/rpm/COPR.md)); check its builds are green.

- **macOS signing and notarization:** with the signing secrets in the environment `signing`
  ([packaging/macos-signing.md](packaging/macos-signing.md)), on a tag the
  workflow signs the Mac program (Developer ID, hardened runtime), builds the installer
  package, notarizes and staples it, and releases it (done for `0.1.0-alpha.4`,
  `0.1.0-alpha.5` and `0.1.0-alpha.6`); with any of them missing the signing job fails and nothing is released. (A fork with no
  Developer ID sets the repository variable `MACOS_UNSIGNED_RELEASE` to `true`: then the Mac
  program has only the linker's ad-hoc signature (installed by `install.sh` or Homebrew it
  runs; a copy downloaded with a browser is stopped by Gatekeeper) and no package is released.)

Not yet:
- **Windows** is labelled not supported in the release note and the guides.

## Trusted publishing

crates.io trusted publishing (GitHub OIDC) is per crate and cannot create
a crate: each of the three must exist first (the steps above). Then, for
each, in crates.io "Settings, Trusted Publishing, Add, GitHub":

- repository owner: `Anyway-Audio`
- repository name: `anyway-route`
- workflow filename: `publish.yml`
- environment: `release`

The environment `release` is made in the repository's settings, with
required reviewers and deployment branches limited to `main`: those rules
are what stop a branch from publishing.

`.github/workflows/publish.yml` is started by hand
(`workflow_dispatch`, on `main`) with `tag=v<version>` (the signed release
tag; both jobs check out that tag's code, not main's head, and refuse a tag
that is not annotated or not on main's history, or a version in the list that
differs from the tag's), a list `name@version`, in publish order, a
`dry_run` flag (default true) and the confirmation that the trusted
publishers are in place. Its `check` job needs no token. From the second
release on, publish through it. The owner added the three trusted publishers on
2026-12-20; `0.1.0-alpha.3` is the first release published through it.

## Not yet decided

- Semver checking: with no crate published there is no baseline; add
  `cargo-semver-checks` after the first publish.

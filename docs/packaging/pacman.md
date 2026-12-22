# pacman packages and the pacman repository (Arch Linux)

Arch Linux users install Anyway Route from Anyway Audio's own signed pacman repository,
`anyway`, with no AUR helper and no build: `sudo pacman -S anyway-route-desktop` gives the
engine, the Anyway Route sound card and the routing page, and starts it for the person who ran
it. The AUR package (`anyway-route-bin`, [packaging/aur/PUBLISHING.md](../../packaging/aur/PUBLISHING.md))
is kept for when the AUR is back; the two are one or the other (each conflicts with the other).

Why a repository of our own and not Flatpak (owner decision, 2026-12-21): one install must give
the engine, the virtual card and the page together, with the program's file capabilities
(PTP's ports, real-time priority) and a systemd user service from boot. A Flatpak runs in a
sandbox with no file capabilities and no systemd unit of its own.

## The packages

Two, one or the other, as the [Debian](apt.md) and [RPM](rpm.md) packages (each conflicts with
the other; pacman asks to remove the one installed):

| Package | For | The program | Depends |
|---|---|---|---|
| `anyway-route-desktop` | A desktop whose sound runs on PipeWire | The release's `-pipewire` program: the **Anyway Route sound card** (`--card virtual`) | `glibc gcc-libs alsa-lib libcap util-linux libpipewire` (the library, not the PipeWire daemon). Provides `anyway-route`. |
| `anyway-route` | A server, a machine with no PipeWire | The plain program: the sound device (`--card device`), or `--card null` | `glibc gcc-libs alsa-lib libcap util-linux` |

Both are made from one split PKGBUILD,
[`packaging/arch/PKGBUILD.in`](../../packaging/arch/PKGBUILD.in), by
[`build-pkgs.sh`](../../packaging/arch/build-pkgs.sh), from the release's own prebuilt archives
(`anyway-route-<version>-<arch>-unknown-linux-gnu.tar.gz` and its `-pipewire` twin), as the
`.deb` files are: nothing is compiled. x86_64 and aarch64 (makepkg's `CARCH`; the aarch64 ones
are packed on x86-64). pacman's version has no `-`: 0.1.0-beta.2 is `0.1.0beta.2`, which
`vercmp` puts before `0.1.0` and after `0.1.0beta.1`. Each release after this change has
`anyway-route-<pkgver>-1-<arch>.pkg.tar.zst` and `anyway-route-desktop-<pkgver>-1-<arch>.pkg.tar.zst`
(in `SHA256SUMS`, not signed: the repository signs them).

| What | Where |
|---|---|
| The program, with `cap_net_bind_service,cap_sys_nice=ep` | `/usr/bin/anyway-route` |
| The user service (the default) | `/usr/lib/systemd/user/anyway-route.service` |
| The system service (not enabled) | `/usr/lib/systemd/system/anyway-route.service` |
| The scripts' setup ([`packaging/linux/package-setup`](../../packaging/linux/package-setup)), the same as the `.deb`'s and `.rpm`'s, and the package's marker | `/usr/lib/anyway-route/package-setup`, `/usr/lib/anyway-route/package.<name>` |
| LICENSE, THIRD-PARTY-NOTICES.txt | `/usr/share/licenses/<name>/` |
| `README.Arch`, README, CHANGELOG, COMMERCIAL, TRADEMARKS | `/usr/share/doc/<name>/` |

The install script ([`package.install.in`](../../packaging/arch/package.install.in)) does what
the Debian postinst and prerm do:

1. `post_install`, `post_upgrade`: **setcap** `cap_net_bind_service,cap_sys_nice+ep` on the
   program (PTP's ports 319 and 320, real-time priority); pacman does not keep file
   capabilities from the package by itself.
2. `post_install`: `package-setup configure first`: for the person who ran `sudo pacman`
   (`SUDO_USER`), unless the system service is enabled: with `anyway-route-desktop`, the sound
   card written to their `~/.config/anyway-route/service.env` (`--card virtual` where PipeWire
   is their sound server, else `--card null`; a `--card` already there is kept), then
   lingering and the user service enabled and started. Run as root with no `sudo`, it enables
   nothing and prints the lines to run. A warning for an install of the install line still in
   a home folder. `post_upgrade`: the running services started again, nothing new enabled.
3. `pre_remove`: the user service of every user whose systemd manager runs, and the system
   service, stopped and disabled. In a swap pacman removes the old package first, so its
   services are stopped, and the new one's `post_install` enables and starts the installer's
   again.

This is more than Arch packages usually do (they enable no service); it is what the `.deb` and
`.rpm` do, so that one `pacman -S anyway-route-desktop` gives a running engine on the card.

## The repository

**Anyway-Audio/pacman** (to be made by the owner: below), served by GitHub Pages at
`https://anyway-audio.github.io/pacman/`, as the [apt repository](apt.md#the-apt-repository)
is from Anyway-Audio/apt:

    https://anyway-audio.github.io/pacman/
      anyway-pacman-key.asc          the public key
      index.html, packages.txt
      x86_64/  aarch64/
        anyway.db, anyway.db.tar.gz, anyway.files, anyway.files.tar.gz   (and a .sig of each)
        anyway-route-<pkgver>-1-<arch>.pkg.tar.zst, anyway-route-desktop-...  (and a .sig of each)

`anyway.db` and `anyway.files` are copies of the `.tar.gz`, not links (Pages serves no links).
Every package and every database is signed (a detached `.sig`); the entry tells pacman to
require both (`SigLevel = Required DatabaseRequired`). pacman holds one version of each
package, so the repository has the newest release's packages only (pre-releases included while
Anyway Route is in beta).

Its workflow ([`packaging/arch/pacman-repo/publish.yml`](../../packaging/arch/pacman-repo/publish.yml),
committed there as `.github/workflows/publish.yml`), every hour and on a push: in an Arch Linux
container, downloads the `.pkg.tar.zst` files of the newest release that has them, checks each
against that release's `SHA256SUMS`, makes the repository with
[`packaging/arch/make-repo.sh`](../../packaging/arch/make-repo.sh) (from anyway-route's `main`)
**unsigned**, then signs it in a separate step that runs only gpg, so no code from another
repository runs while the key is loaded; that step checks the secret's key is the committed
`anyway-pacman-key.asc` and copies that file, byte for byte, into the site. It deploys only
when the set of packages changed (or on a push or a run by hand). Until the secret and the
public key are there it stops with a notice and publishes nothing.

### The user's lines

The key's fingerprint: **not made yet** (the owner's step below). Then:

    curl -fsSL -o /tmp/anyway-pacman-key.asc https://anyway-audio.github.io/pacman/anyway-pacman-key.asc
    gpg --show-keys /tmp/anyway-pacman-key.asc     # the fingerprint must be the one above
    sudo pacman-key --add /tmp/anyway-pacman-key.asc
    sudo pacman-key --lsign-key <FINGERPRINT>
    printf '\n[anyway]\nSigLevel = Required DatabaseRequired\nServer = https://anyway-audio.github.io/pacman/$arch\n' | sudo tee -a /etc/pacman.conf
    sudo pacman -Syu anyway-route-desktop          # a desktop; a server: anyway-route

`pacman-key --lsign-key` makes pacman trust packages signed by that key, from any repository:
it is a key that signs only this repository, and its private half is only in the repository's
secret.

## The signing key (the owner, once)

A key of its own, not the apt one: the apt key's private half is only in the apt repository's
secret, which another repository cannot read, and a key per repository keeps a loss of one
from touching the other. OpenPGP, Ed25519, no passphrase (CI uses it unattended), **no expiry**
(users import it once into pacman's keyring; a renewed expiry would never reach them, and every
`pacman -Syu` would fail on the day it ran out). **Made by the owner on their own computer**, in
a temporary keyring that is deleted afterwards:

    export GNUPGHOME=$(mktemp -d)
    gpg --batch --passphrase '' --quick-generate-key \
      "Anyway Audio pacman repository" ed25519 sign never
    gpg --list-keys --with-colons | awk -F: '/^fpr/ { print $10; exit }'   # the fingerprint: note it
    # The private key, into the pacman repository's secret (never into a file in a repository):
    gpg --batch --armor --export-secret-keys | env -u GH_TOKEN gh secret set PACMAN_SIGNING_KEY -R Anyway-Audio/pacman
    # The public key, committed to the pacman repository:
    gpg --armor --export >anyway-pacman-key.asc
    # A revocation certificate, kept offline (a password manager), for if the key is lost:
    cp "$GNUPGHOME"/openpgp-revocs.d/*.rev ~/anyway-pacman-key-revocation.rev
    rm -rf "$GNUPGHOME"; unset GNUPGHOME

## Making the repository (the owner, once)

1. Create the **public** repository `Anyway-Audio/pacman` (empty, no README).
2. In it, from a checkout of anyway-route's `main` at `$route`:

       git clone https://github.com/Anyway-Audio/pacman ~/pacman && cd ~/pacman
       mkdir -p .github/workflows
       cp "$route"/packaging/arch/pacman-repo/publish.yml .github/workflows/publish.yml
       cp "$route"/packaging/arch/pacman-repo/index.html "$route"/packaging/arch/pacman-repo/README.md "$route"/LICENSE .

   (and, if wanted, Anyway-Audio/apt's `.github/dependabot.yml`, the same for both).
3. *Settings*, *Pages*, *Source*: **GitHub Actions**.
4. The key (above): the secret `PACMAN_SIGNING_KEY` set, `anyway-pacman-key.asc` in the
   repository's root.
5. `git add -A && git commit -s -m "The pacman repository" && git push`: the push runs the
   workflow, which publishes the newest release's packages (once a release has them: the
   first release after this change).
6. The fingerprint, in a pull request here: in this page ("The user's lines") and in
   [getting-started/arch.md](../getting-started/arch.md), where it now says "not made yet".

Nothing of this has been done by the project's agents: no repository, secret or key made.

## Each release

Nothing by hand: the release workflow builds the packages and adds them to the release; the
pacman repository's workflow takes them within the hour. A change of the packaging for the same
release (not a new version) needs `pkgrel` raised in `build-pkgs.sh` and the packages uploaded to
that release by hand; prefer the next release.

## Tested

- On every release run and each pull request that changes the packaging (release.yml, jobs
  "pacman packages" and "pacman on Arch Linux"): the four packages built from the run's
  archives in an Arch Linux container, namcap on the PKGBUILD and each package, each
  package's arch, its program's machine, its marker and libpipewire checked; then, in a clean
  Arch Linux container, a repository made by `make-repo.sh` and signed with a throwaway key, the
  key imported and locally signed as a user does, `[anyway]` with `SigLevel = Required
  DatabaseRequired`, `SUDO_USER=tester pacman -Syu anyway-route-desktop`: libpipewire and no
  PipeWire daemon, the capabilities (`getcap`), `anyway-route --version`, the units
  (`systemd-analyze verify`), `--card null` written for the user, the program run on loopback
  serving its page; swapped for `anyway-route` (the plain program, not linked to libpipewire)
  and back; removed, nothing left; a changed database refused, and a package whose signature is
  not its own refused ([`test-pacman.sh`](../../packaging/arch/test-pacman.sh)).
- Locally (Podman, `archlinux:latest`, 2026-12-21), the same, with the 0.1.0-beta.2 release's
  archives: passed.
- Not tested: aarch64 installed (Arch Linux has no arm64 image; the aarch64 packages are
  checked for their contents only); the user service enabled and started under a booted
  systemd on Arch (a rootless Podman container's D-Bus did not start; the same `package-setup`
  is tested so on Debian 12); the Pages repository itself (not made yet).

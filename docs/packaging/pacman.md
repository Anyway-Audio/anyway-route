# pacman packages and the pacman repository (Arch Linux)

Arch Linux users install Anyway Route from Anyway Audio's own signed pacman repository,
`anyway`, with no AUR helper and no build: `sudo pacman -S anyway-route-desktop` gives the
engine, the Anyway Route sound card and the routing page, and starts it for the person who ran
it. The AUR package (`anyway-route-bin`, [packaging/aur/PUBLISHING.md](../../packaging/aur/PUBLISHING.md))
is kept for when the AUR is back; the two are one or the other (each conflicts with the other).

Why not Flatpak: one install must give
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
   a home folder. `post_upgrade`: nothing is stopped or enabled; the line that changes a running engine over is printed.
3. `pre_remove`: the user service of every user whose systemd manager runs, and the system
   service, stopped and disabled.
4. A swap (`pacman -S` of the other package): pacman removes the old package before it
   installs the new one, so the old one's `pre_remove` cannot tell a swap from a removal (the
   `.deb` and `.rpm` see the other package's marker; pacman has not unpacked it yet). So
   `pre_remove` first records whether the system service and each running user's service were
   enabled and running (`package-setup remember`, in
   `/var/lib/anyway-route-package/swap-state`, a folder root's alone; not `/var/lib/anyway-route`,
   the system service's own state folder), and the new package's `post_install` restores exactly
   that (`package-setup restore`) in place of a first install's setup, then deletes it. A server
   whose system service runs keeps it running; another user's service, or a swap from a root
   shell, is not left off. The state is honoured only for two minutes after it was written (a
   swap's removal and install are seconds apart): after a plain `pacman -R` it stays, and the
   next install, later, deletes it and does a first install. A removal and a new install within
   those two minutes count as a swap.

This is more than Arch packages usually do (they enable no service); it is what the `.deb` and
`.rpm` do, so that one `pacman -S anyway-route-desktop` gives a running engine on the card.

## The repository

**Anyway-Audio/pacman** (made by the owner: below), served by GitHub Pages at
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
container, downloads the `.pkg.tar.zst` files of the newest release that has them, checks where
each came from (`verify-release.sh`: the file's [build attestation](../verifying-downloads.md)
must say that this repository's release workflow built it, for its release's tag, at that tag's
commit, on `main`; 0.1.0-beta.3's packages, released before attestations, are pinned by SHA-256
in `unattested.sha256`; anything else is refused, the run fails and the repository stays as it
was) in the job `build`, which never has the key, and hands only the packages on as an
artifact. The job `sign`, on a runner of its own, under the environment `signing` (where the key
is kept: with its required reviewer, a person approves each new set of packages), runs no code
from anyway-route (only gh, gpg, pacman's tools and the repository's own files), so a changed
`main` there cannot reach the key or the gpg it signs with: it checks the artifact holds only
packages (no links), checks every package's attestation again, makes the repository
**unsigned** with that repository's own copy of
[`packaging/arch/make-repo.sh`](../../packaging/arch/make-repo.sh) (when the script changes
here, copy it there), checks that the secret's
key is the committed `anyway-pacman-key.asc`, signs, and copies that file, byte for byte, into
the site; `deploy` publishes it. It deploys only
when the set of packages changed (or on a push or a run by hand). Until the secret and the
public key are there it stops with a notice and publishes nothing.

### The user's lines

The key's fingerprint: `0A39 5FE1 B1EB F736 9B29  B554 270D 388D F632 7D59` (Ed25519, sign only, no expiry, "Anyway Audio pacman
repository"; made by the owner on 2026-12-21). Then:

    key=$(mktemp)
    curl -fsSL -o "$key" https://anyway-audio.github.io/pacman/anyway-pacman-key.asc
    gpg --show-keys "$key"     # the fingerprint must be the one above
    sudo pacman-key --add "$key"
    sudo pacman-key --lsign-key 0A395FE1B1EBF7369B29B554270D388DF6327D59
    printf '\n[anyway]\nSigLevel = Required DatabaseRequired\nServer = https://anyway-audio.github.io/pacman/$arch\n' | sudo tee -a /etc/pacman.conf
    sudo pacman -Syu anyway-route-desktop          # a desktop; a server: anyway-route

`pacman-key --lsign-key` makes pacman trust packages signed with that key from **any**
repository, not only `[anyway]` (pacman has no per-repository keys): the key signs only this
repository, and its private half is only in the repository's secret.

## The signing key (the owner, once)

A key of its own, not the apt one: the apt key's private half is in the apt repository's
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

An offline copy of the private key exists, with the owner (stated 2026-12-22); nobody else
holds one. The secret is an **environment secret** of the environment `signing` in
Anyway-Audio/pacman, not a repository secret. Before the key is stored anywhere, check that
it is this one, with a line that prints only the fingerprint and imports nothing:

    gpg --show-keys --with-colons <the private key file> | awk -F: '/^fpr/ { print $10; exit }'   # 0A395FE1B1EBF7369B29B554270D388DF6327D59
    gh secret set PACMAN_SIGNING_KEY --env signing -R Anyway-Audio/pacman < <the private key file>

## Making the repository (the owner, once)

1. Create the **public** repository `Anyway-Audio/pacman` (empty, no README).
2. In it, from a checkout of anyway-route's `main` at `$route`:

       git clone https://github.com/Anyway-Audio/pacman ~/pacman && cd ~/pacman
       mkdir -p .github/workflows
       cp "$route"/packaging/arch/pacman-repo/publish.yml "$route"/packaging/arch/pacman-repo/test.yml .github/workflows/
       cp "$route"/packaging/arch/pacman-repo/index.html "$route"/packaging/arch/pacman-repo/README.md "$route"/LICENSE .
       cp "$route"/packaging/arch/pacman-repo/verify-release.sh "$route"/packaging/arch/pacman-repo/test-verify-release.sh \
          "$route"/packaging/arch/pacman-repo/unattested.sha256 "$route"/packaging/arch/make-repo.sh .

   (and, if wanted, Anyway-Audio/apt's `.github/dependabot.yml`, the same for both).
3. *Settings*, *Pages*, *Source*: **GitHub Actions**.
4. The key (above): the secret `PACMAN_SIGNING_KEY` set in the environment `signing`
   (*Settings*, *Environments*: deployment branches limited to `main`, a required reviewer;
   `gh secret set PACMAN_SIGNING_KEY --env signing -R Anyway-Audio/pacman`),
   `anyway-pacman-key.asc` in the repository's root.
5. `git add -A && git commit -s -m "The pacman repository" && git push`: the push runs the
   workflow, which publishes the newest release's packages (once a release has them: the
   first release after this change).
6. The fingerprint, in a pull request here: in this page ("The user's lines") and in
   [getting-started/arch.md](../getting-started/arch.md).

Done: steps 1, 3, 4 and 6 on 2026-12-21, and steps 2 and 5 with 0.1.0-beta.3 (2026-12-22),
since when the repository serves that release's packages for x86_64 and aarch64, each with a
signed database (`anyway.db` and `anyway.db.sig` read from the site on 2026-12-22).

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
  not its own refused; with a stub `systemctl` (the container has no systemd), a server's
  running system service swapped to `-desktop` through sudo stays enabled and running with no
  user service added, a user's running service swapped from a root shell stays so, a removal
  stops and disables them, and its state, once older than two minutes, is ignored and deleted
  by the next install, which is a first one ([`test-pacman.sh`](../../packaging/arch/test-pacman.sh)).
- Locally (Podman, `archlinux:latest`, 2026-12-21), the same, with the 0.1.0-beta.2 release's
  archives: passed.
- Not tested: aarch64 installed (Arch Linux has no arm64 image; the aarch64 packages are
  checked for their contents only); the user service enabled and started under a booted
  systemd on Arch (a rootless Podman container's D-Bus did not start; the same `package-setup`
  is tested so on Debian 12); an install from the Pages repository itself on an Arch Linux machine (its database and
  signature are served; the test above installs from a repository made the same way).

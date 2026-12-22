# Publishing anyway-route-bin on the AUR

**On hold (2026-12-21):** the AUR has been down, and Arch users are served by Anyway Audio's
own signed pacman repository instead ([docs/packaging/pacman.md](../../docs/packaging/pacman.md),
`packaging/arch/`). These files are kept, and still built and installed by the release
workflow's job "AUR on Arch Linux", for when the AUR is back: then the steps below publish it
beside the repository. `anyway-route-bin` and the repository's packages are one or the other
(it conflicts with `anyway-route`, which `anyway-route-desktop` provides).

The [AUR](https://aur.archlinux.org/) (Arch User Repository) holds build scripts that Arch
Linux users build and install with an AUR helper (`yay -S anyway-route-bin`) or by hand
(`git clone`, `makepkg -si`). `anyway-route-bin` repackages a release's prebuilt Linux
archives, x86_64 and aarch64: the `-pipewire` ones (the Anyway Route sound card; Arch has
libpipewire), checked against the release's `SHA256SUMS`. The files here:

- `PKGBUILD`, `.SRCINFO`: written by `bump.sh` for a release (never edited by hand).
- `anyway-route.install`: setcap at install and upgrade (PTP's ports 319 and 320,
  real-time priority), and the lines to start the user service. As Arch packages do, it
  enables no service itself.
- `bump.sh VERSION [SHA256SUMS] [BASE_URL]`: writes the two files for a release.
- `test-aur.sh`: what the release workflow's job "AUR on Arch Linux" runs on every release
  and on each pull request that changes the packaging: `.SRCINFO` against makepkg's own,
  makepkg, namcap, pacman -U, checks, pacman -R, in a clean Arch Linux container (x86_64).

The name `anyway-route-bin` was free on the AUR on 2026-12-19. Nothing has been pushed to the
AUR, and no account made, by the project's agents.

## 1. The account (the owner, once)

1. At <https://aur.archlinux.org/register>, an account with the Anyway Audio address
   (chase@anyway.audio), not a personal one. The username is shown as the package's
   maintainer.
2. A key for the AUR alone, on the owner's own computer:

       ssh-keygen -t ed25519 -f ~/.ssh/aur -C "anyway-route-bin AUR"

   and in `~/.ssh/config`:

       Host aur.archlinux.org
         IdentityFile ~/.ssh/aur
         User aur

3. In the AUR, *My Account*, paste `~/.ssh/aur.pub` into *SSH Public Key*, give the current
   password, *Update*.
4. Change the `# Maintainer:` line that `bump.sh` writes to the account's name and address,
   in `bump.sh` (a pull request here).

## 2. The first push

From v0.1.0-alpha.3 (the first release with the `-pipewire` archives; the PKGBUILD in this
folder is for 0.1.0-alpha.2, with the plain archives, until then):

    sh packaging/aur/bump.sh 0.1.0-alpha.3      # reads the release's SHA256SUMS
    git clone ssh://aur@aur.archlinux.org/anyway-route-bin.git ~/aur/anyway-route-bin
    cp packaging/aur/PKGBUILD packaging/aur/.SRCINFO packaging/aur/anyway-route.install ~/aur/anyway-route-bin/
    cd ~/aur/anyway-route-bin
    git add PKGBUILD .SRCINFO anyway-route.install
    git commit -m "anyway-route-bin 0.1.0alpha.3-1"
    git push origin master

The clone of a name nobody holds is empty (git warns); the first push makes the package, with
the account as its maintainer. The AUR takes the branch `master` only.

## 3. Each release

1. After the release is out (its `SHA256SUMS` is there): `sh packaging/aur/bump.sh <version>`
   in a checkout of `main`, and a pull request with the changed `PKGBUILD` and `.SRCINFO`; its
   job "AUR on Arch Linux" builds and installs it.
2. Once merged, copy the three files into the AUR clone, commit
   ("anyway-route-bin <pkgver>-1") and `git push origin master`.

A change of the PKGBUILD for the same release (not a new version) raises `pkgrel`: edit
`pkgrel=1` in `bump.sh`'s output by hand only then, in both files, and say why in the commit.

## Versions

pacman's version cannot hold `-`: 0.1.0-alpha.3 is `0.1.0alpha.3`, which `vercmp` puts before
`0.1.0` and after `0.1.0alpha.2`, so pre-releases upgrade in order up to the release;
0.1.0-beta.1 is `0.1.0beta.1`, after every alpha.

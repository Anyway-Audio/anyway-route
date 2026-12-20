# Debian packages and the apt repository

## The packages

Each release has `anyway-route-<version>-x86_64-unknown-linux-gnu.deb` (amd64) and
`anyway-route-<version>-aarch64-unknown-linux-gnu.deb` (arm64), built by the release workflow
with nfpm 2.49.2 from [`packaging/debian/`](../../packaging/debian), for Debian 12 and later,
Ubuntu 22.04 and later and Raspberry Pi OS 64-bit. The Debian version of 0.1.0-alpha.3 is
`0.1.0~alpha.3`, so that it sorts before 0.1.0. Depends: `libc6 (>= 2.35)`,
`libasound2 | libasound2t64`, `libcap2-bin`.

| What | Where |
|---|---|
| The program | `/usr/bin/anyway-route` |
| The user service (the default) | `/usr/lib/systemd/user/anyway-route.service` |
| The system service (not enabled) | `/usr/lib/systemd/system/anyway-route.service` |
| `README.Debian`, `copyright` (AGPL-3.0-or-later), the notices, README, CHANGELOG | `/usr/share/doc/anyway-route/` |

The postinst:

1. **setcap** `cap_net_bind_service,cap_sys_nice+ep` on `/usr/bin/anyway-route`, at each
   install and upgrade: PTP's ports 319 and 320, and real-time priority, as
   `scripts/install.sh` does.
2. For the person who ran `sudo apt install`: `loginctl enable-linger` and `systemctl --user
   enable` and (re)start of `anyway-route`, as `scripts/install.sh` does for its user. So
   `sudo apt install anyway-route` leaves the engine running, from boot, with the first-run
   defaults (the interface chosen by the program, the patch in `~/.config/anyway-route`, named
   after the computer). Run as root with no `sudo` (or unattended), it enables nothing and
   prints the two lines to run.
3. Prints where the page is, and, when ufw or firewalld is active, the ports to open. It does
   not change the firewall.

The prerm, on removal, stops and disables the user service of every user whose systemd
manager is running, and the system service. Each user's patch and lingering are kept.

### Why the user service, and not a system service as an `anyway` user

The user service plays through the user's own sound: PipeWire or PulseAudio on a desktop
(Ubuntu, Debian, Raspberry Pi OS with desktop), ALSA directly on Raspberry Pi OS Lite, where
the first user is in the `audio` group. A system service as a dedicated user reaches ALSA
only, so on any machine with a desktop sound server it would fight it for the device. The
system unit is in the package for a box with no sound server (`README.Debian` says how to
switch); it runs with DynamicUser in the `audio` group and its own capabilities, with the
patch in `/var/lib/anyway-route`. This is also how the bench Raspberry Pis run it (a user
service with lingering).

The cost: a user service cannot be given capabilities, hence setcap; and the kernel refuses
to start a program with `cap_sys_nice` in a container whose bounding set lacks it (Docker's
and Podman's default): `README.Debian` says to remove it there.

## The apt repository

[Anyway-Audio/apt](https://github.com/Anyway-Audio/apt), served by GitHub Pages at
`https://anyway-audio.github.io/apt/`: suite `stable`, component `main`, `amd64` and `arm64`,
signed (`InRelease` and `Release.gpg`). Its workflow, every hour, downloads the `.deb` files of
every release, checks each against its release's `SHA256SUMS`, remakes the repository with
[`packaging/debian/make-repo.sh`](../../packaging/debian/make-repo.sh), signs it, and deploys
it, when the set of packages changed. Nothing is kept in git but the workflow, the page and the
public key, so there is no history of binaries to grow, and the repository can be remade from
the releases at any time. Free, and with no account beyond GitHub's.

**It publishes nothing until the signing key exists** (below). A user adds it with:

    sudo install -d -m 0755 /etc/apt/keyrings
    curl -fsSL https://anyway-audio.github.io/apt/anyway-archive-keyring.gpg | sudo tee /etc/apt/keyrings/anyway-archive-keyring.gpg >/dev/null
    printf 'Types: deb\nURIs: https://anyway-audio.github.io/apt\nSuites: stable\nComponents: main\nSigned-By: /etc/apt/keyrings/anyway-archive-keyring.gpg\n' | sudo tee /etc/apt/sources.list.d/anyway.sources
    sudo apt update
    sudo apt install anyway-route

The key is trusted for this repository only (`Signed-By`), not for the system's own.

A name under anyway.audio (`apt.anyway.audio`) can be given to the Pages site later with a
CNAME in the domain's DNS and the repository's Pages setting. The github.io address keeps
working after that, so sources files already written do not break.

## The signing key (the owner, once)

An OpenPGP key that signs only this repository: Ed25519, no passphrase (it lives only in the
repository's encrypted secret, where CI must use it unattended), and an expiry, renewed before
it ends. **Made by the owner on their own computer**, not on a shared one, in a temporary
keyring that is deleted afterwards:

    export GNUPGHOME=$(mktemp -d)
    gpg --batch --passphrase '' --quick-generate-key \
      "Anyway Audio apt repository" ed25519 sign 5y
    gpg --list-keys --with-colons | awk -F: '/^fpr/ { print $10; exit }'   # the fingerprint: note it
    # The private key, into the apt repository's secret (never into a file in a repository):
    gpg --batch --armor --export-secret-keys | env -u GH_TOKEN gh secret set APT_SIGNING_KEY -R Anyway-Audio/apt
    # The public key, committed to the apt repository:
    gpg --armor --export >anyway-archive-keyring.asc
    # A revocation certificate, kept offline (a password manager), for if the key is lost:
    cp "$GNUPGHOME"/openpgp-revocs.d/*.rev ~/anyway-apt-key-revocation.rev
    rm -rf "$GNUPGHOME"; unset GNUPGHOME

Then: commit `anyway-archive-keyring.asc` to the root of Anyway-Audio/apt (the push runs the
workflow, which checks the secret's key is that one and publishes), and put the fingerprint in
this page and in `docs/getting-started/linux.md` and `raspberry-pi.md` so users can check it.
To renew before expiry: `gpg --quick-set-expire <fingerprint> 5y` on a keyring with the
private key (import the secret's copy), then update the secret and the `.asc`; apt users need
nothing new.

Not done by this project's agents: no private key of the repository has been made or kept
on any machine. The tests below made throwaway keys inside containers and CI jobs, deleted
with them.

## Tested

- In clean containers (Podman), the alpha.2 programs packaged with the scripts here, a
  repository made by `make-repo.sh` and signed with a throwaway key, added with `Signed-By`:
  `apt install anyway-route`, the program's version, the capabilities, the units, the
  documents, `apt remove`, and a changed `InRelease` refused, on **Debian 12**, **Debian
  13**, **Ubuntu 22.04** and **Ubuntu 24.04** (amd64; `libasound2t64` there).
- Under systemd (a Debian 12 container booted with systemd): `SUDO_USER=pi apt install`
  turned lingering on, enabled the user service and started it (it then ran, once the file
  capabilities were removed for the container, and printed its page's address); `apt remove`
  stopped and disabled it.
- On every release run and each pull request that changes the packaging (release.yml, job
  "apt on ..."): the same, in a Debian 12 container on x86-64, and on arm64 in Debian 12 with
  the Raspberry Pi OS archive added and upgraded to its packages.
- Not tested: a real Raspberry Pi (the bench Pis' engines are not touched), the Pages
  repository itself (no key yet), an upgrade from one release's package to the next.

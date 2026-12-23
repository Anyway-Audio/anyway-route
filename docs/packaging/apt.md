# Debian packages and the apt repository

## The packages

Two, one or the other (each `Conflicts:` with and `Replaces:` the other, so apt swaps them):

| Package | For | The program | Depends, beside `libc6 (>= 2.35)`, `libasound2 (>= 1.0.16) \| libasound2t64`, `libcap2-bin` |
|---|---|---|---|
| `anyway-route-desktop` | A desktop whose sound runs on PipeWire (Ubuntu 22.10 and later, Debian 12, Raspberry Pi OS with desktop) | The release's `-pipewire` program: the **Anyway Route sound card** (`--card virtual`, [virtual-card.md](../virtual-card.md)) | `libpipewire-0.3-0t64 (>= 0.3.49) \| libpipewire-0.3-0 (>= 0.3.49)`: the library, not the PipeWire daemon |
| `anyway-route` | Raspberry Pi OS Lite, a server, a machine with no PipeWire | The plain program: the sound device (`--card device`), or `--card null` | — |

Why two, and not one built with `pipewire` for all: the RPM's library package recommends the
PipeWire daemon (docs/packaging/rpm.md, "Why two"), and the two formats are kept the same.
On Debian the library alone would be small (`libpipewire-0.3-0` suggests `pipewire`, and
pulls 6 packages with `--no-install-recommends`, 16 with them, the D-Bus daemon among those).
`anyway-route-desktop` on a headless Debian 12 installs, brings no PipeWire daemon, writes
`--card null`, and runs (tested below).

Each release after 0.1.0-alpha.4 has `anyway-route-desktop-<version>-<target>.deb` and
`anyway-route-<version>-<target>.deb`, for `x86_64-unknown-linux-gnu` (amd64) and
`aarch64-unknown-linux-gnu` (arm64), built by the release workflow with nfpm 2.49.2 from
[`packaging/debian/`](../../packaging/debian) (`build-deb.sh ... anyway-route-desktop` for the
desktop one, from the `-pipewire` program built in Debian 12: glibc 2.35, libpipewire 0.3.49,
as the archive), for Debian 12 and later and Raspberry Pi OS 64-bit, and Ubuntu 22.04 and later
(`anyway-route`) or 22.10 and later (`anyway-route-desktop`: 22.04 has libpipewire 0.3.48).
The Debian version of 0.1.0-alpha.3 is `0.1.0~alpha.3`, so that it sorts before 0.1.0; that of
0.1.0-beta.1 is `0.1.0~beta.1`, after every alpha.

| What | Where |
|---|---|
| The program | `/usr/bin/anyway-route` |
| The user service (the default) | `/usr/lib/systemd/user/anyway-route.service` |
| The system service (not enabled) | `/usr/lib/systemd/system/anyway-route.service` |
| Against Ubuntu's needrestart starting the engine again after a library's update ([service.md](../service.md)) | `/etc/needrestart/conf.d/anyway-route.conf` |
| The scripts' setup ([`packaging/linux/package-setup`](../../packaging/linux/package-setup)), and the package's marker | `/usr/lib/anyway-route/package-setup`, `/usr/lib/anyway-route/package.<name>` |
| `README.Debian`, `copyright` (AGPL-3.0-or-later), the notices, README, CHANGELOG | `/usr/share/doc/<name>/` |

The postinst:

1. **setcap** `cap_net_bind_service,cap_sys_nice+ep` on `/usr/bin/anyway-route`, at each
   install and upgrade: PTP's ports 319 and 320, and real-time priority, as
   `scripts/install.sh` does.
2. The rest is `/usr/lib/anyway-route/package-setup`, the same as the RPMs'. On a first
   install, for the person who ran `sudo apt install` (unless the system service is
   enabled): with `anyway-route-desktop`, **the sound card** written to their
   `~/.config/anyway-route/service.env` as `scripts/install.sh` chooses it (a `--card` already
   there is kept; else `--card virtual` where PipeWire is their sound server, else
   `--card null`); then `loginctl enable-linger` and `systemctl --user enable` and start of
   `anyway-route`, as `scripts/install.sh` does for its user (through the user's systemd
   manager's own socket, so with no D-Bus session bus too). So
   `sudo apt install anyway-route-desktop` leaves the engine running on the card, from boot,
   with the first-run defaults (the interface chosen by the program, the patch in
   `~/.config/anyway-route`, named after the computer). Run as root with no `sudo` (or
   unattended), it enables and writes nothing and prints the lines to run. On an upgrade it
   enables nothing, writes no card and stops nothing: an engine that runs goes on, and the
   command that changes it over is printed for each ([service.md](../service.md), "An update
   stops nothing").
3. **A warning for an install of the install line** still in a home folder
   (`~/.local/bin/anyway-route`, or `~/.config/systemd/user/anyway-route.service`, which hides
   the package's unit): two engines would fight over the ports. It names the files and the
   line that removes them (`install.sh --uninstall`, keeping the patch), and leaves the
   installer's service off until they have.
4. Prints the card, where the page is, and, when ufw or firewalld is active, the ports to
   open. It does not change the firewall.

The prerm, on removal, stops and disables the user service of every user whose systemd
manager is running, and the system service. Each user's patch, `service.env` and lingering are
kept. In a swap apt removes the old package first (a plain `remove`), so its services are
stopped and disabled, and the new package's postinst enables and starts the installer's again;
another user enables theirs with `systemctl --user enable --now anyway-route`.

To move from the install line: `curl -fsSL https://raw.githubusercontent.com/Anyway-Audio/anyway-route/main/scripts/install.sh | sh -s -- --uninstall`
(the patch and `service.env` are kept), then add the repository (below) and
`sudo apt install anyway-route-desktop`.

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
signed (`InRelease` and `Release.gpg`). Every release goes in `stable`, pre-releases
included, while Anyway Route is in alpha and beta: there is no other suite. Their Debian
versions (`0.1.0~alpha.3`) sort before the release (`0.1.0`), so an upgrade goes the right
way. Its workflow, every hour, downloads the `.deb` files of
every release, checks where each came from (its `verify-release.sh`: the file's
[build attestation](../verifying-downloads.md) must say that this repository's release workflow
built it, for its release's tag, at that tag's commit, on `main`; the packages released before
attestations, up to 0.1.0-beta.3, are pinned there by SHA-256), and hands only the packages to a second job, which runs no code from here: it checks them
again, remakes the repository with that repository's own copy of
[`packaging/debian/make-repo.sh`](../../packaging/debian/make-repo.sh) (when the script changes
here, copy it there) and signs (under the environment `signing` there: a person approves each
new set of packages), and deploys it, when the set of packages changed. A file it cannot vouch for is refused: the run fails and
the repository stays as it was. Nothing is kept in git but the workflow, the page and the
public key, so there is no history of binaries to grow, and the repository can be remade from
the releases at any time. Free, and with no account beyond GitHub's.

The signing key's fingerprint: `E013 795F 7B52 6971 474A  F4A6 93A2 C6F3 F159 C694` (Ed25519, no expiry). A user adds the repository with:

    sudo install -d -m 0755 /etc/apt/keyrings
    curl -fsSL https://anyway-audio.github.io/apt/anyway-archive-keyring.gpg | sudo tee /etc/apt/keyrings/anyway-archive-keyring.gpg >/dev/null
    printf 'Types: deb\nURIs: https://anyway-audio.github.io/apt\nSuites: stable\nComponents: main\nSigned-By: /etc/apt/keyrings/anyway-archive-keyring.gpg\n' | sudo tee /etc/apt/sources.list.d/anyway.sources
    sudo apt update
    sudo apt install anyway-route-desktop     # a desktop with PipeWire; Pi OS Lite, a server: anyway-route

The key is trusted for this repository only (`Signed-By`), not for the system's own.

A name under anyway.audio (`apt.anyway.audio`) can be given to the Pages site later with a
CNAME in the domain's DNS and the repository's Pages setting. The github.io address keeps
working after that, so sources files already written do not break.

## The signing key (the owner, once)

An OpenPGP key that signs only this repository: Ed25519, no passphrase (CI must use it
unattended, from the encrypted secret), and **no expiry**: users
fetch the public key once into `/etc/apt/keyrings`, so a renewed expiry would never reach
them, and every `apt update` would fail on the day it ran out. If the key is ever lost or
exposed: revoke it (the revocation certificate), make a new one, and tell users to fetch the
new public key. **Made by the owner on their own computer**, not on a shared one, in a temporary
keyring that is deleted afterwards:

    export GNUPGHOME=$(mktemp -d)
    gpg --batch --passphrase '' --quick-generate-key \
      "Anyway Audio apt repository" ed25519 sign never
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
this page and in `docs/getting-started/linux.md` and `raspberry-pi.md` so users can check it
(done: the key above, made by the owner on 2026-12-20).
The workflow runs its own copy of `make-repo.sh` unsigned, in the job that signs, and signs the
`Release` in a separate step that runs only gpg: no code from another repository runs in that
job, and nothing it signs was made by another job.

Not done by this project's agents: no private key of the repository has been made or kept
on any machine. The tests below made throwaway keys inside containers and CI jobs, deleted
with them.

An offline copy of the private key exists, with the owner (stated 2026-12-22); nobody else
holds one. The secret is an **environment secret** of the environment `signing` in
Anyway-Audio/apt, not a repository secret. Before the key is stored anywhere, check that
it is this one, with a line that prints only the fingerprint and imports nothing:

    gpg --show-keys --with-colons <the private key file> | awk -F: '/^fpr/ { print $10; exit }'   # E013795F7B526971474AF4A693A2C6F3F159C694
    gh secret set APT_SIGNING_KEY --env signing -R Anyway-Audio/apt < <the private key file>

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
  "apt on ..."): the same, in Debian 12 and Ubuntu 24.04 containers on x86-64, and on arm64 in
  Debian 12 with the Raspberry Pi OS archive added and upgraded to its packages. Then
  `anyway-route-desktop` from the same repository with no PipeWire running (headless): no
  PipeWire daemon installed, the program linked to libpipewire, `--card null` written for
  `SUDO_USER`, the program run on loopback serving its page; each package replacing the other;
  removed ([`test-apt.sh`](../../packaging/debian/test-apt.sh)).
- `anyway-route-desktop` with a user's own PipeWire and WirePlumber running, in **Debian 12**
  and **Ubuntu 24.04** (release.yml, "The card on ...";
  [`packaging/linux/test-card.sh`](../../packaging/linux/test-card.sh)): a warning for an
  install.sh install left in their home, `--card virtual` written, the card's two nodes made in
  their PipeWire by the program run with it, a chosen `--card` kept. Locally with the
  0.1.0-alpha.3 programs packaged by this branch's scripts: these, and the headless test, on
  Debian 12 and Ubuntu 24.04 (amd64); under systemd (Debian 12 booted with systemd):
  `anyway-route` enabled for `SUDO_USER` with lingering, swapped to `anyway-route-desktop`
  (enabled again, `--card null` written), removed (disabled).
- Under systemd with no `dbus-user-session` (a Debian 12 container): the same first install;
  an upgrade to a later package with no `SUDO_USER` enabled nothing and started the running
  user service again; removal stopped and disabled it.
- Not tested: a real Raspberry Pi (the bench Pis' engines are not touched), the Pages
  repository itself (no key yet).

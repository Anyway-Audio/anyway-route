# The RPM packages (Fedora, RHEL 9, AlmaLinux 9, Rocky Linux 9)

## Two packages: which one

| Package | For | The program | Needs |
|---|---|---|---|
| `anyway-route-desktop` | A desktop or laptop whose sound runs on PipeWire (Fedora Workstation, and RHEL 9 with a desktop) | Built with the feature `pipewire`: the **Anyway Route sound card** (`--card virtual`, [virtual-card.md](../virtual-card.md)) | libpipewire 0.3.49 or later (`pipewire-libs`) |
| `anyway-route` | A server, a minimal system, a machine with no PipeWire | The plain program: no virtual sound card, the sound device (`--card device`) or `--card null` | No PipeWire library |

One or the other: both have `/usr/bin/anyway-route`, so each `Conflicts:` with the other, and
dnf swaps them (`sudo dnf swap anyway-route anyway-route-desktop`, or the other way round).
The services stay enabled across a swap from this release on (below).

**Why two, and not one package built with `pipewire`.** The `pipewire` program is linked to
`libpipewire-0.3.so.0`, so one package for all would need that library everywhere. The library
itself is small, but its package, `pipewire-libs`, **recommends the PipeWire daemon**
(`Recommends: pipewire`), and dnf installs weak dependencies by default. Measured in clean
containers (2026-12-20):

- AlmaLinux 9.9: `dnf install pipewire-libs` installs 31 packages, 55 MB, among them
  `pipewire` (the daemon), `wireplumber`, `pipewire-pulseaudio`, `rtkit` and `polkit`. With
  `--setopt=install_weak_deps=False`, 20 libraries and no daemon.
- Fedora 45: 87 MiB to download, with the daemon too.
- (Debian 12, for comparison: `libpipewire-0.3-0` only *suggests* `pipewire`, and pulls 16
  packages with recommends, the D-Bus daemon among them, 6 without.)

A server would then get a sound server it does not use, socket-activated in each user's
session, and with this package's lingering it would run there. So the plain package stays as
it was for servers, and a desktop installs `anyway-route-desktop`. The program built with
`pipewire` does run with no PipeWire daemon: `--card null` and `--card device` never connect
to PipeWire, and `--card virtual` with no daemon serves its page and tries the card again every
few seconds (checked in Debian 12 with only `libpipewire-0.3-0`).

## The files

Each release after 0.1.0-alpha.4 has, for `x86_64` and `aarch64`:

- `anyway-route-desktop-<version>-<target>.rpm` and `anyway-route-<version>-<target>.rpm`;
- the source packages `anyway-route-desktop-<version>.src.rpm` and `anyway-route-<version>.src.rpm`.

(0.1.0-alpha.4 has only `anyway-route`.) All are built by the release workflow (job
"RPM ...") from one spec, [`packaging/rpm/anyway-route.spec`](../../packaging/rpm/anyway-route.spec):
the source packages by [`make-srpm.sh`](../../packaging/rpm/make-srpm.sh) (`git archive` of
the tag, and the spec with the version written in; with `desktop`, also `--with desktop`, so
the package's name is `anyway-route-desktop` and the program is built with
`--features pipewire`), then `rpmbuild --rebuild` in AlmaLinux 9. EL9's glibc (2.34) is the
oldest of the systems, so each package installs on Fedora and on EL9 alike; the desktop one is
built against EL9's PipeWire headers (`pipewire-devel`) with libclang (`clang-devel`), both in
AppStream, and uses no PipeWire call newer than 0.3.49 (the `pipewire` crate's `v0_3_49`
feature, as the `-pipewire` archives). The RPM version of 0.1.0-alpha.3 is `0.1.0~alpha.3`,
which sorts before 0.1.0; that of 0.1.0-beta.1 is `0.1.0~beta.1`, after every alpha.

From the Fedora COPR, with upgrades by `dnf upgrade`:

    sudo dnf copr enable anyway-audio/anyway-route    # EL9 first: sudo dnf install 'dnf-command(copr)'
    sudo dnf install anyway-route-desktop             # a desktop; a server: anyway-route

Or a downloaded file: `sudo dnf install ./anyway-route-desktop-<version>-x86_64-unknown-linux-gnu.rpm`.

| What | Where |
|---|---|
| The program | `/usr/bin/anyway-route` |
| The user service (the default) | `/usr/lib/systemd/user/anyway-route.service` |
| The system service (not enabled) | `/usr/lib/systemd/system/anyway-route.service` |
| The scripts' setup ([`packaging/linux/package-setup`](../../packaging/linux/package-setup)), and the package's marker | `/usr/lib/anyway-route/package-setup`, `/usr/lib/anyway-route/package.<name>` |
| `README.Fedora`, README, CHANGELOG | `/usr/share/doc/<name>/` |
| LICENSE (AGPL-3.0-or-later), THIRD-PARTY-NOTICES.txt | `/usr/share/licenses/<name>/` |

Requires: glibc, alsa-lib (`libasound.so.2`), libgcc, and for the desktop one
`libpipewire-0.3.so.0` and `pipewire-libs >= 0.3.49`, as rpm finds them in the program.

## What installing does

The scriptlets run `/usr/lib/anyway-route/package-setup`, the same script as the Debian
packages' (docs/packaging/apt.md), whose reasons (a user service, and not a system one; the
capabilities) hold here too:

1. **File capabilities** `cap_net_bind_service,cap_sys_nice=ep` on the program, set by rpm
   itself (`%caps`), so no setcap is run and none is needed: PTP's ports 319 and 320, and
   real-time priority.
2. On a first install, for the person who ran `sudo dnf install` (unless the system service
   is enabled):
   - **`anyway-route-desktop` only, the sound card**, as `scripts/install.sh` chooses it: a
     `--card` already in their `~/.config/anyway-route/service.env` is kept (with every other
     option there); else `--card virtual` where PipeWire is their sound server (its socket in
     `/run/user/<uid>`, and no PulseAudio of theirs running), else `--card null`, written to
     `service.env` (as that user; the old file kept as `service.env.bak`). Speakers on by
     default (`--no-speakers` there turns them off), the card's names,
     `priority.session = -1` and its unity gain (`state.restore-props = false`, no WirePlumber
     rule shipped) are the program's, unchanged. An upgrade from 0.1.0-alpha.5 or older needs
     nothing done: a volume WirePlumber remembered for the card (40 % on one laptop) is no
     longer applied once the service has started again.
   - `loginctl enable-linger`, and `systemctl --user enable` and start of `anyway-route`.
   As root with no sudo (or unattended), it enables and writes nothing and prints the lines to
   run. On an upgrade it enables nothing, writes no card and stops nothing: an engine that runs
   goes on, and the command that changes it over is printed for each ([service.md](../service.md),
   "An update stops nothing").
3. **A warning for an install of the install line** still in a home folder (the installer's
   and every running user's): `~/.local/bin/anyway-route`, or
   `~/.config/systemd/user/anyway-route.service`, which hides the package's user unit (systemd
   reads `~/.config` first), so that there are not two engines on the computer. It names the
   files and the line that removes them (`install.sh --uninstall`, which keeps the patch); for
   the installer it then leaves the service off until they have.
4. Prints the card chosen, where the page is and, when firewalld (or ufw) runs, the
   `firewall-cmd` lines to open the ports. It does not change the firewall.

The setup runs in `%posttrans`, after the whole transaction: in a swap, dnf installs the new
package before it removes the old one, so the old one's `%preun` comes after the new one's
`%post`. The old one's `%preun` sees the new one's marker (`/usr/lib/anyway-route/package.<name>`)
and leaves the services as they are. (A package of 0.1.0-alpha.4 or before has no such check:
swapping from it stops and disables the user services, and the new package enables the
installer's again.)

On removal (not an upgrade, nor a swap), the user service of every user whose systemd manager
runs, and the system service, are stopped and disabled. Each user's patch, `service.env` and
lingering are kept.

Fedora's packaging guidelines leave the enabling of services to presets; these packages, which
are not in Fedora, do as the Debian packages and `install.sh` do, so that
`sudo dnf install anyway-route-desktop` leaves the engine running.

## From the install line to dnf

On a desktop where `scripts/install.sh` installed Anyway Route (in `~/.local/bin`), as that
user:

1. Remove the install line's install. Your patch and `~/.config/anyway-route/service.env`
   (with its `--card virtual`) are kept, and so are the firewall rules and lingering:

       curl -fsSL https://raw.githubusercontent.com/Anyway-Audio/anyway-route/main/scripts/install.sh | sh -s -- --uninstall

2. Install the package (it keeps the `--card` in `service.env`, and starts the service):

       sudo dnf copr enable anyway-audio/anyway-route
       sudo dnf install anyway-route-desktop

3. Check: one engine, the package's, on the card.

       command -v anyway-route                          # /usr/bin/anyway-route
       ls ~/.local/bin/anyway-route                     # No such file or directory
       systemctl --user status anyway-route             # active (running), /usr/lib/systemd/user/...
       grep ANYWAY_ROUTE_ARGS ~/.config/anyway-route/service.env    # --card virtual
       wpctl status | grep -i 'anyway route'            # the card's output and input

4. If you had set up `pw-loopback` by hand to hear the engine on the speakers, stop it (the
   engine does that itself now, "network to speakers"):

       pkill pw-loopback

   and remove whatever starts it at login.

If the install still finds the install line's files (step 1 skipped), it says so and leaves
the service off: do step 1, then `systemctl --user daemon-reload && systemctl --user enable --now anyway-route`.

## Tested

- In clean containers (Podman), both packages built in AlmaLinux 9 from this branch's source
  (x86_64, 2026-12-20; the version then in Cargo.toml, 0.1.0-alpha.3):
  [`packaging/rpm/test-rpm.sh`](../../packaging/rpm/test-rpm.sh) on **Fedora 45** and
  **AlmaLinux 9.9**: `dnf install` of `anyway-route`, the program's version, no libpipewire, the
  file capabilities (`getcap`), both units (`systemd-analyze verify`), `dnf remove` leaving
  nothing; then `anyway-route-desktop` with no PipeWire running: it requires
  `libpipewire-0.3.so.0` and not the daemon, its program is linked to libpipewire,
  `SUDO_USER=tester` gets `--card null` in a `service.env` of their own, and the program runs
  on loopback and serves its page; each package swapped for the other (the old one's removal
  sees the new one), and removed.
- [`packaging/linux/test-card.sh`](../../packaging/linux/test-card.sh) on **Fedora 45**: a
  user's own PipeWire 1.6 and WirePlumber 0.5 running (no D-Bus, no devices), with
  `~/.local/bin/anyway-route` and an install.sh user unit left in their home:
  `SUDO_USER=tester dnf install anyway-route-desktop` warns of both files and writes
  `--card virtual`; the program run as that user with those arguments makes the nodes
  `anyway_route.outputs` and `anyway_route.inputs` ("Anyway Route (...): from network" and
  "to network") in their PipeWire; a `--card device --no-speakers` already in `service.env` is
  kept by a later install.
- Under systemd (a Fedora 45 container booted with systemd): `SUDO_USER=tester dnf install` of
  `anyway-route` turned lingering on and enabled the user service; a swap to
  `anyway-route-desktop` left it enabled and wrote `--card null` (no PipeWire there); `dnf
  remove` disabled it.
- On every release run and each pull request that changes the packaging (release.yml, jobs
  "dnf on ..." and "The card on fedora:latest"): the same, in Fedora and AlmaLinux 9
  containers on x86-64 and arm64, the card test on x86-64.
- The COPR build of 0.1.0-alpha.4 (build 11565131, `anyway-route` only): Fedora 43, 44, 45 and
  ELN on x86_64 and aarch64, and EPEL 9 x86_64, succeeded; EPEL 9 aarch64 failed in COPR's own
  set-up (its bootstrap image could not be fetched; the spec never ran). In clean containers,
  `dnf copr enable anyway-audio/anyway-route` then `dnf install anyway-route` installed
  `0.1.0~alpha.4-1.fc45` on Fedora 45 and `0.1.0~alpha.4-1.el9` on AlmaLinux 9 (x86_64).
- The COPR builds of 0.1.0-alpha.5 (builds 11565176, `anyway-route`, and 11565177,
  `anyway-route-desktop`): Fedora 43, 44, 45 and ELN, and EPEL 9, on x86_64 and aarch64, all
  succeeded. In clean containers (x86_64), `dnf copr enable anyway-audio/anyway-route` then
  `dnf install` of each package installed `0.1.0~alpha.5-1.fc45` on Fedora 45 and
  `0.1.0~alpha.5-1.el9` on AlmaLinux 9, `anyway-route --version` said `0.1.0-alpha.5`, and
  installing the other package (`--allowerasing`) replaced it. The program carries file
  capabilities, so a rootless container runs it only with `--cap-add=SYS_NICE`. The tag
  `cla-v0.2` then rebuilt both packages, same N-V-R, from a later commit of legal files only
  (builds 11565199 and 11565200; Fedora chroots succeeded, EPEL 9 failed in COPR's set-up), so
  Fedora's chroots serve those builds, byte-identical to the tag's (no packaged file changed);
  the same tests against them passed (packaging/rpm/COPR.md, step 4).
- The COPR builds of 0.1.0-alpha.6 (builds 11567910, `anyway-route`, and 11567911,
  `anyway-route-desktop`), from the tag's webhook: Fedora 43, 44, 45 and ELN, and EPEL 9, on
  x86_64 and aarch64, all succeeded. In clean containers (x86_64), `dnf copr enable
  anyway-audio/anyway-route` then `dnf install anyway-route` installed `0.1.0~alpha.6-1.fc45`
  on Fedora 45 and `0.1.0~alpha.6-1.el9` on AlmaLinux 9; on AlmaLinux 9 `anyway-route
  --version` said `0.1.0-alpha.6`, and each package replaced the other (`--allowerasing`).
- Not tested: a real Fedora desktop (the owner's switch, above, is the first), an upgrade from
  one package to the next, SELinux enforcing on a host.

# The RPM package (Fedora, RHEL 9, AlmaLinux 9, Rocky Linux 9)

## The package

Each release after 0.1.0-alpha.3 has `anyway-route-<version>-x86_64-unknown-linux-gnu.rpm`
and `anyway-route-<version>-aarch64-unknown-linux-gnu.rpm`, and the source package
`anyway-route-<version>.src.rpm`, built by the release workflow (job "RPM ...") from
[`packaging/rpm/anyway-route.spec`](../../packaging/rpm/anyway-route.spec): the source package
by [`make-srpm.sh`](../../packaging/rpm/make-srpm.sh) (`git archive` of the tag, and the spec
with the version written in), then `rpmbuild --rebuild` in AlmaLinux 9. EL9's glibc (2.34) is
the oldest of the systems, so the one package installs on Fedora and on EL9 alike. The RPM
version of 0.1.0-alpha.3 is `0.1.0~alpha.3`, which sorts before 0.1.0.

    sudo dnf install ./anyway-route-<version>-x86_64-unknown-linux-gnu.rpm

Through the Fedora COPR, **after the owner's account step**
([packaging/rpm/COPR.md](../../packaging/rpm/COPR.md)), with upgrades by `dnf upgrade`:

    sudo dnf copr enable <copr-user>/anyway-route     # EL9 first: sudo dnf install 'dnf-command(copr)'
    sudo dnf install anyway-route

| What | Where |
|---|---|
| The plain program, and the one with the virtual card (feature `pipewire`) | `/usr/libexec/anyway-route/anyway-route`, `/usr/libexec/anyway-route/anyway-route-pipewire` |
| The program run, a link to one of the two | `/usr/bin/anyway-route` |
| The user service (the default) | `/usr/lib/systemd/user/anyway-route.service` |
| The system service (not enabled) | `/usr/lib/systemd/system/anyway-route.service` |
| `README.Fedora`, README, CHANGELOG | `/usr/share/doc/anyway-route/` |
| LICENSE (AGPL-3.0-or-later), THIRD-PARTY-NOTICES.txt | `/usr/share/licenses/anyway-route/` |

Requires: glibc, alsa-lib (`libasound.so.2`), libgcc, as rpm finds them in the programs; not
PipeWire.

**Plain and PipeWire.** As `scripts/install.sh` chooses between the plain archive and the
`-pipewire` one, the package has both programs, and `/usr/bin/anyway-route` links to the
PipeWire one where `libpipewire-0.3.so.0` is installed (every Fedora and RHEL desktop) and to
the plain one where it is not (a server, a minimal install, a container), which does not
need it. The link is made at install, and again when `pipewire-libs` is installed or removed
(triggers), so the program in use always starts. The package does not require PipeWire,
so a server gets no PipeWire for it.

The Debian package (docs/packaging/apt.md) has the plain program only, and its engine uses
the sound device by default (`--card device`); this package adds the virtual card on a
desktop, as `install.sh` does.

The scriptlets, as the Debian package's (docs/packaging/apt.md), whose reasons (a user
service, and not a system one; setcap) hold here too:

1. **File capabilities** `cap_net_bind_service,cap_sys_nice=ep` on both programs, set by rpm
   itself (`%caps`), so no setcap is run and none is needed: PTP's ports 319 and 320, and
   real-time priority.
2. On a first install, for the person who ran `sudo dnf install` (unless the system service
   is enabled): `loginctl enable-linger` and `systemctl --user enable` and start of
   `anyway-route`. Where the PipeWire program is linked, PipeWire is that user's sound
   server, and the user has no `~/.config/anyway-route/service.env` yet, it writes one with
   `ANYWAY_ROUTE_ARGS=--card virtual` (the Anyway Route sound card), as `install.sh` would.
   As root with no sudo (or unattended), it enables nothing and prints the two lines to run.
   On an upgrade it enables nothing, and starts again the system service and every running
   user service.
3. Prints where the page is and, when firewalld runs, the `firewall-cmd` line to open the
   ports. It does not change the firewall.

On removal (not an upgrade), the user service of every user whose systemd manager runs, and
the system service, are stopped and disabled. Each user's patch and lingering are kept.

Fedora's packaging guidelines leave the enabling of services to presets; this package, which
is not in Fedora, does as the Debian package and `install.sh` do, so that
`sudo dnf install anyway-route` leaves the engine running.

## Tested

- In clean containers (Podman), the package built in AlmaLinux 9 from 0.1.0-alpha.2's source
  (x86_64): `dnf install`, the program's version, the link to the plain program with no
  PipeWire library, the file capabilities of both programs (`getcap`), both units
  (`systemd-analyze verify`), the link moving to the PipeWire program when `pipewire-libs` is
  installed (which then runs, linked to libpipewire) and back when it is removed, and
  `dnf remove` leaving nothing, on **Fedora 45**, **AlmaLinux 9.9** and **Rocky Linux 9**
  ([`packaging/rpm/test-rpm.sh`](../../packaging/rpm/test-rpm.sh)).
- On every release run and each pull request that changes the packaging (release.yml, jobs
  "dnf on ..."): the same, in Fedora and AlmaLinux 9 containers, on x86-64 and arm64.
- Under systemd (a Fedora 45 container booted with systemd, the same package):
  `SUDO_USER=tester dnf install` turned lingering on, enabled the user service and started it
  (it then ran, once the file capabilities were removed for the container); `dnf remove`
  stopped and disabled it.
- Not tested: a real Fedora desktop (the `--card virtual` choice for a PipeWire user), an
  upgrade from one package to the next, SELinux enforcing on a host, the COPR builds (no
  project yet).

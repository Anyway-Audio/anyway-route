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

Through the Fedora COPR
([packaging/rpm/COPR.md](../../packaging/rpm/COPR.md)), with upgrades by `dnf upgrade`:

    sudo dnf copr enable anyway-audio/anyway-route     # EL9 first: sudo dnf install 'dnf-command(copr)'
    sudo dnf install anyway-route

| What | Where |
|---|---|
| The program | `/usr/bin/anyway-route` |
| The user service (the default) | `/usr/lib/systemd/user/anyway-route.service` |
| The system service (not enabled) | `/usr/lib/systemd/system/anyway-route.service` |
| `README.Fedora`, README, CHANGELOG | `/usr/share/doc/anyway-route/` |
| LICENSE (AGPL-3.0-or-later), THIRD-PARTY-NOTICES.txt | `/usr/share/licenses/anyway-route/` |

Requires: glibc, alsa-lib (`libasound.so.2`), libgcc, as rpm finds them in the program.

**No virtual sound card.** As the Debian package (docs/packaging/apt.md), the package holds
the plain program, built without the feature `pipewire`, so it needs no PipeWire library and
installs the same on a server, a minimal system and a desktop. Its engine plays through the
sound device by default (`--card device`: on a desktop, PipeWire's or PulseAudio's ALSA
device), or uses `--card null`. **On a desktop, the Anyway Route sound card comes only from
the install line** (`scripts/install.sh`, docs/getting-started/linux.md), which installs the
`-pipewire` program where PipeWire runs. Use one or the other, not both.

The scriptlets, as the Debian package's (docs/packaging/apt.md), whose reasons (a user
service, and not a system one; setcap) hold here too:

1. **File capabilities** `cap_net_bind_service,cap_sys_nice=ep` on the program, set by rpm
   itself (`%caps`), so no setcap is run and none is needed: PTP's ports 319 and 320, and
   real-time priority.
2. On a first install, for the person who ran `sudo dnf install` (unless the system service
   is enabled): `loginctl enable-linger` and `systemctl --user enable` and start of
   `anyway-route`. As root with no sudo (or unattended), it enables nothing and prints the
   two lines to run. On an upgrade it enables nothing, and starts again the system service
   and every running user service.
3. Prints where the page is and, when firewalld runs, the `firewall-cmd` line to open the
   ports. It does not change the firewall.

On removal (not an upgrade), the user service of every user whose systemd manager runs, and
the system service, are stopped and disabled. Each user's patch and lingering are kept.

Fedora's packaging guidelines leave the enabling of services to presets; this package, which
is not in Fedora, does as the Debian package and `install.sh` do, so that
`sudo dnf install anyway-route` leaves the engine running.

### Later: the virtual card in a package

Not built now. A desktop `.rpm` or `.deb` could carry the PipeWire program later in one of
two ways: a separate package `anyway-route-pipewire` (the same files, the program built with
`pipewire`, `Requires: libpipewire-0.3.so.0()(64bit)` or `Depends: libpipewire-0.3-0`,
conflicting with `anyway-route` and providing it), which a desktop user installs in its
place; or one package built with `pipewire` that depends on the library by its soname, so a
server gets the small library (not the PipeWire daemon) with it. Either needs the card
chosen for the user (`--card virtual` in `service.env`), as `install.sh` does.

## Tested

- In clean containers (Podman), the package built in AlmaLinux 9 from 0.1.0-alpha.3's source
  (x86_64): `dnf install`, the program's version, no libpipewire, the file capabilities
  (`getcap`), both units (`systemd-analyze verify`), and `dnf remove` leaving nothing, on **Fedora 45**, **AlmaLinux 9.9** and **Rocky Linux 9**
  ([`packaging/rpm/test-rpm.sh`](../../packaging/rpm/test-rpm.sh)).
- On every release run and each pull request that changes the packaging (release.yml, jobs
  "dnf on ..."): the same, in Fedora and AlmaLinux 9 containers, on x86-64 and arm64.
- Under systemd (a Fedora 45 container booted with systemd, the same package):
  `SUDO_USER=tester dnf install` turned lingering on, enabled the user service and started it
  (it then ran, once the file capabilities were removed for the container); `dnf remove`
  stopped and disabled it.
- The COPR build of 0.1.0-alpha.4 (build 11565131): Fedora 43, 44, 45 and ELN on x86_64 and
  aarch64, and EPEL 9 x86_64, succeeded; EPEL 9 aarch64 failed in COPR's own set-up (its
  bootstrap image could not be fetched; the spec never ran). In clean containers, `dnf copr
  enable anyway-audio/anyway-route` then `dnf install anyway-route` installed
  `0.1.0~alpha.4-1.fc45` on Fedora 45 and `0.1.0~alpha.4-1.el9` on AlmaLinux 9 (x86_64), and
  `anyway-route --version` said 0.1.0-alpha.4 once the file capabilities were removed for the
  container.
- Not tested: a real Fedora desktop, an upgrade from one package to the next, SELinux enforcing on a host.

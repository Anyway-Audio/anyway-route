# Running Anyway Route as a service

An engine on a box nobody logs in to has to come back by itself: after a crash, after a hang,
after a power cut, and when the network gives it another address. This document says what the
program does for that, and how to put it under each system's supervisor. The unit files are in
[`dist/`](../dist).

## What the program does

- **Waits for its network.** `--interface` takes an IPv4 address or an interface's name
  (`eth0`, `en0`, `Ethernet`, as the system lists it). At start the engine waits for the
  address to be there with no end, says once that it is waiting, looks at longer and longer
  intervals (250 ms doubling to 10 s), and starts the moment it is there. `--wait-interface
  SECONDS` bounds the wait: if the address never comes, the program ends with an error, for the
  supervisor to start it again. `--wait-interface 0` does not wait. A misspelled interface name therefore waits for ever (the status line says what for), where a bound would end the program. Loopback is not taken by
  name: give `127.0.0.1`.
- **Follows its address.** Given a name, the engine takes the interface's address and looks at
  it every 2 s. When the interface holds another address (a DHCP renewal to a new one, a
  link-local 169.254.0.0/16 fallback when no DHCP server answered, or a DHCP address after that
  fallback), and two looks running agree, the engine stops (its sends are withdrawn, as at
  Ctrl-C) and starts again on the new address, with the patch restored, in the same process. A
  routable address is preferred to a link-local one; the address in use is kept while it is
  held. An interface with no address (a cable pulled) is not a change: the engine waits for the
  address to come back, as it always has. Given an address, the engine never changes it.
- **Watches itself.** A watchdog thread looks once a second at the engine thread's heartbeat
  (a number the engine pass writes each round, about 20 a second, and one at each of its eleven
  parts; nothing is allocated and no lock is taken for them) and at the main loop's (the loop
  that also serves AES70 and the page).
  When either has not gone round for `--watchdog` seconds (30 by default; 0 for none), or the
  engine thread has ended, the program says why, on stderr and in the history when it can, and
  ends with **status 70**, so that the supervisor starts it again. For the engine's pass the line
  names the part of it the thread is in and for how long ("it is at: opening and closing sends,
  for 30 s"): put it in a bug report. The heartbeat is written when a pass is done, not when it
  begins: a pass that faults every time (and recovers) does not beat, and is ended too. Between two engines (an address changed) the time with none counts against
  the same limit, so a stop or a start that hangs is caught as well. Before the first engine (the
  program starting, or waiting for its address) nothing is judged: that wait has its own bound.
  With `--watchdog-sound SECONDS` (off by default; 5 at least) it ends the program also when the
  sound card's thread has stood still for that long while the engine's pass goes round. After 3
  such ends it goes on without, and alert 32 says so, also after a restart. Only 10 minutes in which
  the sound goes round forget them; time alone does not. The ends are counted in a file beside the
  log (`patch.watchdog-sound`); where that cannot be written (`--read-only` or
  `--pinned` with no `--log-dir`) the program is never ended for this, and the history says so. A
  sound device opened directly is not watched.
  With no supervisor (a program started by hand) a watchdog that trips just ends the program;
  give `--watchdog 0` there if that is not wanted.
  *Not verified:* on Windows, whether the clock the watchdog reads (`Instant`) goes on counting
  while the machine sleeps. If it does, the first look after waking finds the heartbeats old and
  ends the program; on Linux and macOS it does not count sleep.
- **Speaks systemd's notify protocol.** Under a unit of `Type=notify` the program sends
  `READY=1` once the engine runs, `STATUS=` lines (its version, then: waiting for an address, running on an
  address, starting again), `STOPPING=1`, and, with `WatchdogSec=`, `WATCHDOG=1` at half that
  period, only while the program is healthy by that same half period: an engine running with
  both heartbeats younger than it, or a gap between engines shorter than it. None is sent before
  the first engine, none while it is hung, and none once the watchdog thread itself has stopped,
  so systemd ends the program in each case: within one `WatchdogSec` of its being hung by half
  of it (with the unit's 60 s, hung at 30 s and ended by 90 s after its last heartbeat at the
  latest). `--watchdog 0` keeps the program from ending itself, not systemd's watchdog: the
  keep-alives follow the same rule. The protocol is one datagram to the Unix socket `$NOTIFY_SOCKET`
  names; the program writes it itself, with no library. Off systemd nothing is sent.
- **Recovers its patch file.** A damaged or missing `patch.toml` is read from
  `patch.toml.previous` (see [patch-file.md](patch-file.md)), said on stderr, in the history and
  as an alert on the page. One edited by hand with its checksum line left in is read as it is,
  with a warning.
- **Keeps its state where it is told.** `--state-dir DIR` holds the patch file, its previous
  copy and its lock, and the small files beside it (`device-id`, `dante.toml` with the Dante output blocks, `path-interfaces`, `labels.toml`,
  `speakers.toml`, `ptp-guards.toml`; [patch-file.md](patch-file.md), "Beside it"); `--log-dir DIR` the log
  (`patch.engine.log`).
  The lock is taken before anything there is read: a second copy started on the same folder
  stops at once ("another Anyway Route engine is already running on the patch file ..."),
  having read, probed and written nothing.
  `--read-only` and `--pinned` write nothing beside the patch file (see below).
- **Lets in the pages it is told of.** The hosts of the `--allow-page` origins are accepted on
  the device core's WebSocket listener (65001, `--ws-port`) on any port, beside the local
  network; on the page's listener (8080) each origin is accepted exactly as given. The origin
  of `--page-at <url>` (an engine whose routing page another machine serves; see
  [routing-page.md](routing-page.md)) is let in the same way, with no `--allow-page` for it.
  Both are for one run, so the service's command line names them.

## systemd, as a system service (Linux)

[`dist/systemd/anyway-route.service`](../dist/systemd/anyway-route.service):

```sh
sudo install -m 0755 anyway-route /usr/local/bin/anyway-route
sudo install -m 0644 dist/systemd/anyway-route.service /etc/systemd/system/
echo 'ANYWAY_ROUTE_ARGS=--interface eth0' | sudo tee /etc/default/anyway-route
sudo systemctl daemon-reload
sudo systemctl enable --now anyway-route
journalctl -u anyway-route -f
```

Put every other option for this machine in `ANYWAY_ROUTE_ARGS` (`--device`, `--name`,
`--metrics 9100`, ...). On a network that passes no PTP multicast, as behind a router, for example,
`ANYWAY_ROUTE_ARGS=--interface eth0 --ptp-unicast-leader 192.0.2.7` follows the clock at that address
([aes70.md](aes70.md), "PTP by address"). What the unit does, and why:

| Setting | Why |
|---|---|
| `Restart=always`, `RestartSec=1`, `StartLimitIntervalSec=0` | Started again a second after any end (a crash, status 70, no address), and never given up on; each start says why in the journal. |
| `Type=notify`, `WatchdogSec=60` | systemd knows when the engine runs, and ends it if its keep-alives stop. |
| `TimeoutStartSec=infinity` | The engine waits for its address with no end, and says `READY=1` only once it runs; a start timeout would end the wait. |
| `Wants=`/`After=network-online.target` | Starts after the network is configured, where the system says so; the engine waits for its address anyway. |
| `DynamicUser=yes`, `SupplementaryGroups=audio` | Its own user, which can open the sound devices (ALSA) and nothing of anyone else's. |
| `StateDirectory=anyway-route` | `/var/lib/anyway-route`, the `--state-dir`: the patch file and its copies. |
| `RuntimeDirectory=anyway-route`, `RuntimeDirectoryPreserve=restart`, `--log-dir /run/anyway-route` | The log in RAM, so the flash is not written for it (the journal has most of its lines, not all); kept across restarts (the watchdog's among them), gone at a reboot **and at `systemctl stop`: make a report (`anyway-route report`) before you stop the engine**; at most 8 MiB, or 2 with `--profile small`. How the last run ended (`patch.mark`) and what broke (`patch.crash`) are in `/var/lib/anyway-route` and stay. To keep it on disk, a drop-in can set `ExecStart=` again with `--log-dir /var/log/anyway-route`, and `LogsDirectory=anyway-route`. |
| `Environment="ANYWAY_ROUTE_ARGS=--interface eth0"` | A default for a machine with no `/etc/default/anyway-route`. Quoted whole: unquoted, systemd would end the value at the space and the program would be started with no interface. |
| `AmbientCapabilities=CAP_NET_BIND_SERVICE CAP_SYS_NICE`, `LimitRTPRIO=95` | PTP's ports 319 and 320, and real-time priority for the send and receive threads. This replaces `setcap` on the binary, which had to be done again after every build; a sender without real-time priority under load runs late. |
| `LimitMEMLOCK=infinity` | The engine locks the memory it uses, so that no audio thread waits for the disk when the machine runs short of memory. It takes no more memory for that. |
| `ProtectSystem=strict`, `ProtectHome=yes`, `PrivateTmp=yes`, `NoNewPrivileges=yes`, `ProtectKernelTunables=`, `ProtectKernelModules=`, `ProtectKernelLogs=`, `ProtectControlGroups=`, `RestrictNamespaces=`, `LockPersonality=`, `SystemCallArchitectures=native`, `RestrictAddressFamilies=...` | Nothing else on the machine is written or reachable. Not `RestrictRealtime=` (the engine uses real-time priority), and not `ProtectClock=` (it blocks `ntp_adjtime`, which the engine reads the clock's state with, and implies a `DeviceAllow=` that shuts out the sound devices). |
| `MemoryMax=256M` | A backstop: past it the engine is ended and started again. On a board with 256 MB or less a drop-in may lower it, not under `160M`, for a card with up to 64 outputs: 32 stereo streams received and 16 sent at once take about 107 MB. With more outputs received audio may take 128 MB, and the whole up to about 220 MB beside the kernel's part: leave it as it is. Dante output blocks take up to 48 MB more (by calculation: 16 lines of 8 channels from 32 sources), so with them do not go under `208M`, and with more than 64 outputs beside them set `320M`. Measured on a virtual machine, 32 streams received, 16 sent and 16 lines of 8 from 16 sources took 64 MB. For little memory there is `--profile small`; how low this may go with it has not been tried. Do not set `MemoryHigh=`: an engine that needs more than that is not ended but held up, and may stay silent for good. |

Hardware timestamping, when the engine comes to use it, will need `CAP_NET_ADMIN` as well. With
systemd 254 or later, `RestartSteps=` and `RestartMaxDelaySec=` (in the unit, commented) start a
fault that keeps coming back more slowly; older releases do not know them.

A system service plays through ALSA directly. On a desktop whose sound goes through PipeWire or
PulseAudio, use the user service below.

**An update stops nothing.** The packages and the install line put the new version in place and
leave a running engine alone, the system service's and every user's: it goes on with the program
it has. Each says which engine still runs the version before, and the command that changes it
over; its sound stops for a few seconds then, so a person chooses when:

```sh
anyway-route status                          # which version runs, and what to type
sudo systemctl restart anyway-route          # or: systemctl --user restart anyway-route
```

The engine says it too, within some 10 s of the update: in its history (the page's Events) and in
`systemctl status`, as "0.1.0-beta.5, running on 192.0.2.10; Anyway Route 0.1.0-beta.6 is ready,
taken up when this is started again". It looks at its program's file every 5 s and reads the
version out of a new one; it does not run it.

*What cannot be mixed, old with new:* the routing page and everything else the engine serves are
in the program itself, and the system keeps a running program's file though another has taken its
name. The engine opens nothing of its installation once it runs, and starts no program of its
package. The unit file is read again at an update, and used at the next start, with the new
program. (systemd applies a few of its settings at once, `MemoryMax=` and `WatchdogSec=` among
them, so a release changes those only in a way the version before can live with:
[RELEASING.md](RELEASING.md).) An engine that ends by itself in between, by its watchdog or a
crash, is started again as the new version. An engine that is not running is not started.

Two cases do stop it. Changing one package for the other (`anyway-route`,
`anyway-route-desktop`) starts the services again, as it is another program that was asked for.
And the installers for macOS (`.pkg`) and Windows (`.msi`) stop the engine: the Mac's sound card
and the program have to be of one release, and Windows does not replace a program that runs.

**The system's own updates.** On Ubuntu 24.04 and later, `needrestart` starts every service again
whose libraries were updated, without asking, also for the security updates that install
themselves each morning. The Debian and RPM packages have a file against that
(`/etc/needrestart/conf.d/anyway-route.conf`): the engine is named among the services to start
again, and goes on. It then uses the old library until it is started again. A user's own service
is left alone by needrestart itself. With an engine installed by hand as a system service, copy
the file: [`packaging/linux/needrestart.conf`](../packaging/linux/needrestart.conf).

## A headless box

A computer nobody logs in to: a Raspberry Pi, a small server. One command sets it up, on Linux with systemd, once the
package is installed ([getting-started/raspberry-pi.md](getting-started/raspberry-pi.md)):

```sh
sudo anyway-route headless                 # the setup; safe to run again
sudo anyway-route headless --card device   # with the computer's sound device; without --card: none (--card null)
sudo anyway-route headless --undo          # everything back as it was
```

It says each thing it did, and the page's address. What it does:

| | |
|---|---|
| Service | `anyway-route.service` of the system: it runs from the computer's start, with nobody logged in. A system service that runs already is not stopped: the line to type for the new options is printed. |
| Patch | If the engine ran as a person's own service until now, that one is stopped and switched off, and its routes, device ID and options are taken along: the other engines see the same one. Its sound stops for a few seconds. |
| Options | `/etc/default/anyway-route` gets `--card null`, unless a card was asked for; the other options stay. |
| Frozen computer | The hardware watchdog starts it again, where there is one (`/dev/watchdog`; each Raspberry Pi has one): `/etc/systemd/system.conf.d/50-anyway-route.conf`. |
| Journal | In memory only, at most 32 MB, so that an SD card is not worn: `/etc/systemd/journald.conf.d/50-anyway-route.conf`. It is empty after a restart; the engine's own history is not in it and stays. |
| Security updates | On, and never a restart by themselves, where `unattended-upgrades` is installed (Debian, Ubuntu): `/etc/apt/apt.conf.d/61anyway-route-headless`. The engine goes on through them ("The system's own updates", above). |
| Forwarding | Only looked at: a computer that forwards between its networks is said. |

**Undo** puts back each file as it was, and the service as it was: a person's own engine runs again, with the routes it had.
The box's own patch is kept in `/var/lib/anyway-route.headless/state`, and a file you edited since stands beside it. What was
there before is kept in `/var/lib/anyway-route-headless`; do not delete that while the box is set up.

**With no screen and no login at all:** [`packaging/linux/headless/user-data`](../packaging/linux/headless/user-data) is a
cloud-init file for Ubuntu Server 24.04 or later, on a Raspberry Pi or any computer. Write Ubuntu Server to the card, copy the
file over `user-data` on its small first partition (`system-boot`), and start the computer on a cable with internet. It adds our
package source, installs the package, runs the command, and names the box `anyway-` and the last four digits of its cable port's
MAC address: open `http://anyway-XXXX.local:8080/`. With no internet it tries again every 30 s until it has it. Nobody can log
in to such a box unless you put your SSH key in the file (the line is there). The file takes the place of the one Raspberry Pi
Imager writes, with the user and the Wi-Fi set there.

Tested in containers only (`packaging/linux/test-headless.sh`), not yet on a Raspberry Pi: in a container there is no
hardware watchdog.

## Is there a newer version?

**One computer of a system asks anyway.audio once a day. It sends nothing about you. Nothing is installed.** The site sees an
internet address and the time, as with any web page. The page then says "0.1.0-beta.6 is out. This system runs 0.1.0-beta.5.",
with **Show** for the order of updating and what to type on each computer ([routing-page.md](routing-page.md)).

- **Who asks:** one engine, the first by its device ID that can; the others take its answer from its announcement (DNS-SD), and
  ask themselves only where none came, ten minutes after each other. Engines that do not find each other (another network,
  `--no-announce`) ask each for itself. Never in the first ten minutes, and an engine at most once in 24 hours, with or
  without an answer, also when it is started again.
- **Off:** the page's Settings, "Look for new versions", for the whole system. `--no-version-check` keeps one computer from
  asking whatever the page says. A program you built yourself never asks, nor one run with the variable `CI` set.
- **How:** `curl` of the system, started as `curl --disable --silent --fail --include --proto =https --max-redirs 0 --max-time 5
  --max-filesize 4096 --noproxy '*' --user-agent anyway-route https://anyway.audio/versions.json`, without the engine's rights
  and with an empty environment. Without `curl` the computer cannot ask. Without internet: one try, and nothing is said.
- **Kept** in the file `versions` beside the patch file: the switch, the last answer, when it was asked. An engine with
  `--read-only` or `--pinned` does not write it, and so never asks; it hears the others.

## systemd, as a user service (Linux desktop)

[`dist/systemd/user/anyway-route.service`](../dist/systemd/user/anyway-route.service): the
same restart, notify and watchdog settings, running as the logged-in user with that user's
sound devices and the patch at the default place. With no options the program chooses its
interface itself (`--interface auto`; see [running.md](running.md)).

[`scripts/install.sh`](../scripts/install.sh) does all of this from a release, with the
`setcap` line below, the firewall where firewalld runs, and lingering
([getting-started](getting-started/linux.md)). It also writes the sound card to
`service.env`: `--card virtual` where PipeWire is the user's sound server (with the `-pipewire`
program), `--card null` where it is not, or the `--card` it is given; it puts `--card ...` at the
end of `ANYWAY_ROUTE_ARGS`, keeps every other option there, and keeps the file it changed as
`service.env.bak` ([virtual-card.md](virtual-card.md)). The computer's own sound
outputs are in the matrix beside the card; add `--no-speakers` to `ANYWAY_ROUTE_ARGS` to leave them
out. By hand:

```sh
install -m 0755 anyway-route ~/.local/bin/anyway-route
install -D -m 0644 dist/systemd/user/anyway-route.service ~/.config/systemd/user/anyway-route.service
mkdir -p ~/.config/anyway-route
echo 'ANYWAY_ROUTE_ARGS=--interface eth0' > ~/.config/anyway-route/service.env   # optional
systemctl --user daemon-reload
systemctl --user enable --now anyway-route
loginctl enable-linger "$USER"     # to start at boot, before anyone logs in
```

A user service cannot be given capabilities. Two things then need the system's help, once:

- **PTP's ports 319 and 320.** Either `sudo setcap cap_net_bind_service,cap_sys_nice+ep
  ~/.local/bin/anyway-route` after each install (the old way; the two rights then belong to the
  file, so every user of the machine who can run it gets them, and the kernel drops them when
  the file is rewritten: the system unit above, with `AmbientCapabilities`, is the tighter
  form), or let every user bind ports from
  319 up: `echo 'net.ipv4.ip_unprivileged_port_start=319' | sudo tee
  /etc/sysctl.d/50-anyway-route.conf && sudo sysctl --system`.
- **Real-time priority.** The unit's `LimitRTPRIO=95` is held to the hard limit the system
  gives the user: for example `@audio - rtprio 95` in `/etc/security/limits.d/audio.conf`, with
  the user in the `audio` group.
- **Locked memory.** On a machine short of memory the kernel takes back parts of a program that
  it can read again from the disk, and an audio thread then waits for the disk. The engine locks
  the memory it uses against that, but only where the user has no limit for it: most systems
  allow 8 MB, and the engine then says in its history, once at each start, that its memory is not locked, and
  goes on. To allow it, `@audio - memlock unlimited` in the same file. A number is not enough: the
  system counts what a program reserves, which is far more than it uses.

## Memory (Linux)

**What the lock keeps.** What the engine uses, no more, and the system cannot have it back while
the engine runs. With 32 stereo streams received and 16 sent at once that is about 90 MB (measured
on a Raspberry Pi 5), with 8 and 4 about 23 MB; streams of more channels take more. Can that
starve the rest of a small board? With no swap hardly more than before: the engine's data, by far
the most of it, could not be taken back anyway, and the lock adds the parts of the program and of
its libraries in use, about 10 MB. With swap the lock keeps all of it out of the swap. If a board
has too little memory for both, the system ends a program, often the one that uses the most:
receive fewer streams there.

**Raspberry Pi OS as it comes does not count the memory of a service**: `MemoryMax=` in the unit
then has no effect at all. To see it:

```sh
cat /sys/fs/cgroup/cgroup.controllers   # counted only if "memory" is among these
```

To turn it on, add `cgroup_enable=memory` to the end of the one line in
`/boot/firmware/cmdline.txt` (with a space before it, on the same line) and restart the computer.
It is off by the kernel command line the Pi's firmware starts with, and what stands in that file
comes later and wins ([the maintainers on it](https://github.com/raspberrypi/linux/issues/6980)).
The memory lock works without it.

## launchd (macOS)

[`dist/launchd/audio.anyway.route.plist`](../dist/launchd/audio.anyway.route.plist), as a
LaunchAgent: it runs as the logged-in user, with that user's sound devices, from login.

[`scripts/install.sh`](../scripts/install.sh) puts it in place and starts it
([getting-started](getting-started/macos.md)). By hand:

```sh
mkdir -p ~/Library/Logs/anyway-route
sed -e "s|HOME_FOLDER|$HOME|g" -e "s|PROGRAM_PATH|$HOME/.local/bin/anyway-route|g" \
  dist/launchd/audio.anyway.route.plist > ~/Library/LaunchAgents/audio.anyway.route.plist
launchctl bootstrap gui/$(id -u) ~/Library/LaunchAgents/audio.anyway.route.plist
launchctl print gui/$(id -u)/audio.anyway.route
```

**One service, not two.** The package's agent and `scripts/install.sh`'s share the label
`audio.anyway.route` and replace each other. Homebrew's service
(`brew services start anyway-route`) has its own label, `homebrew.mxcl.anyway-route`, and
nothing replaces it: with both set to run, the second engine stops at once (one engine to a
patch file) and launchd starts it again every 2 s. The engine says so in its start lines,
and `start-agent.sh` when it is run; keep one (`brew services stop anyway-route`, or
`launchctl bootout gui/$(id -u)/audio.anyway.route` and remove its file).

The program chooses its interface; to name one, add `--interface` and its name (`en0`) to
`ProgramArguments` after `run`. `KeepAlive` starts it again whenever it ends; `ThrottleInterval` 2 s between starts (launchd's
own default is 10 s). Its output goes to `~/Library/Logs/anyway-route/output.log` (launchd
needs the whole path, so the install writes the home folder in; a file in a folder of the
user's own, not in the shared `/tmp`). launchd does not rotate it, so the program prints only its start lines, alerts and faults into a file, and
from 4 MB on only the routing page's address and why it ends; the log, `patch.engine.log`, is beside the
patch file, as without launchd, in two files of 4 MiB at most. macOS lets any user bind ports under 1024, so PTP needs no
capability here.

**To start at boot, before a login** (a headless Mac), make it a LaunchDaemon: copy it to
`/Library/LaunchDaemons/` (owned by root, mode 0644), add a `UserName` key naming the user to
run as, add `--state-dir` and the folder to its `ProgramArguments` (a daemon has no home's
Application Support), and load it with `sudo launchctl bootstrap system
/Library/LaunchDaemons/audio.anyway.route.plist`. Whether every sound device is usable from a
daemon before a login depends on the device's driver (not verified). A daemon with this label
(`audio.anyway.route`) counts as the package's agent: on the Anyway Card (`--card virtual`, or a
patch on it) it binds no port and serves no page until its user is at the Mac's screen, and
waits with nothing to reach meanwhile (the card's memory goes only to the user at the screen).
For a headless Mac, give the daemon another label, or another card.

launchd has no notify protocol: the program's own watchdog (status 70) and `KeepAlive` do the
work.

## Windows (a later step)

The program cannot run as a Windows service yet: that needs a service entry point (the service
control manager's start, stop and status calls) in the binary, which is a later step.
[`scripts/install.ps1`](../scripts/install.ps1) registers a scheduled task of the user's own,
at logon, that runs the program from a hidden PowerShell loop which starts it again 2 s after
it ends (a crash, or status 70), and a firewall rule for the program on private networks (one
User Account Control prompt); see [getting-started/windows.md](getting-started/windows.md).
The MSI installer (from 0.1.0-alpha.3) registers the same kind of task for every user of the
machine, from `C:\Program Files\Anyway Route`, and the firewall rules; see
[packaging/windows.md](packaging/windows.md). Not run on a real network yet. A task at boot, before a logon, run by the system instead
(not tested):

```powershell
$a = New-ScheduledTaskAction -Execute 'C:\Program Files\Anyway Route\anyway-route.exe' -Argument 'run --interface Ethernet'
$t = New-ScheduledTaskTrigger -AtStartup
$s = New-ScheduledTaskSettingsSet -RestartCount 9999 -RestartInterval (New-TimeSpan -Minutes 1) -ExecutionTimeLimit 0
Register-ScheduledTask -TaskName 'Anyway Route' -Action $a -Trigger $t -Settings $s -User 'NT AUTHORITY\LOCAL SERVICE'
```

Task Scheduler waits at least a minute between restarts.

## Read-only and pinned

For a device whose storage should not, or cannot, be written:

- **`--read-only`**: nothing is written beside the patch file. Changes from controllers are
  made and used, but kept in memory only, and lost at a restart; the page shows an alert that
  says so ("changes are kept in memory only"). An engine started again on a new address keeps
  them, in the same process. No log is written unless `--log-dir` names a folder (an output that
  is a file then gets every event, up to 4 MB), and no
  lock file is made (one already there is used). For a rental or demo box, or a read-only root
  whose patch is set up for the day.
  *Why in memory, and not refused:* refusing every change is what `--pinned` is for; the useful
  thing a device that cannot write can still do is take the day's patch from a controller, as
  long as everyone is told it will not survive a restart. A read-only root used to give the
  worst of both: every change refused with "the patch could not be saved", and nothing said
  before a change was tried.
- **`--pinned`**: the patch file decides. Changes from controllers are refused (they answer
  Locked, and the page says "the engine's patch is pinned"), nothing is written beside the file,
  and what the engine learns as it runs (a stream's moved address, its identity) is kept in
  memory only. The page lists it among the alerts at level **info** ("pinned"), a choice made
  when the box was set up, not a fault: it does not make the engine unhealthy, and is not a
  warning. The file must be there (or its previous copy, which is then read): the program ends
  with an error otherwise. For an installer's box whose patch is part of
  its image.

Both are for this run only and never saved. Without either, a read-only filesystem still
refuses each change with the reason, as before.

## Small devices

What these features cost: the watchdog is one thread that wakes once a second and reads a few
numbers; the engine pass writes about a dozen numbers a round; following an address lists the
interfaces once every 2 s (one `getifaddrs`) on the main loop; the notify protocol is one datagram per
state and one every half `WatchdogSec`. A save writes the patch file (a few KB) once and syncs
it, gives the old file its second name (no bytes written), and syncs the folder: two syncs per
save, at a person's pace, and for values the engine learns, at most once a second per
subscription and only when they change. The saves are made under the core's lock (which the
engine pass and AES70 take too, not the audio threads); how long a sync takes on a given card is
not measured here, and is one reason the watchdog's limit is generous. No dependency was added
for any of it.

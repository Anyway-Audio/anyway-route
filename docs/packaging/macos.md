# The macOS package, Local Network privacy, and Homebrew

## The installer package (.pkg)

`anyway-route-<version>-aarch64-apple-darwin.pkg`, built by the release workflow from
[`packaging/macos/`](../../packaging/macos), is released only when it is signed with a
Developer ID Installer certificate, notarized and stapled: that needs the secrets in
[macos-signing.md](macos-signing.md). The repository has them: the package is released from
`0.1.0-alpha.4` on. The script and Homebrew (docs/getting-started/macos.md) work as well.

Why a package and not the bare program: a notarization ticket can be stapled to a package,
not to a bare executable, so a package opens from a browser download with no network check and
no warning; and it installs where any user's shell finds it.

It installs:

| What | Where |
|---|---|
| `anyway-route` (signed, hardened runtime, with the Info.plist below in it) | `/usr/local/bin` |
| The launchd agent's template (`dist/launchd/audio.anyway.route.plist`), `start-agent.sh`, `uninstall.sh` | `/usr/local/share/anyway-route` |
| `LICENSE`, `README.md`, `CHANGELOG.md`, `COMMERCIAL.md`, `TRADEMARKS.md`, `THIRD-PARTY-NOTICES.txt` | `/usr/local/share/doc/anyway-route` |
| The Anyway Card (`Anyway.driver`, Anyway Stream's Core Audio plug-in: the system's virtual sound card, [virtual-card.md](../virtual-card.md#macos-the-anyway-card)) | `/Library/Audio/Plug-Ins/HAL` |

**The Anyway Card.** The release workflow builds the driver from the Anyway Stream release whose
`anyway-card-bridge` the program is built on (Stream's `macos-driver/build.sh`), so the driver
and the program share one shared-memory layout. The commit is pinned in
`packaging/macos/anyway-stream.pin`; the job "Anyway Card driver" refuses to build unless its
tag is `v` and the bridge's version in `Cargo.lock` (`scripts/check-stream-pin.sh`, which every
CI run checks too), and the tag still names that commit. It
builds on a runner of its own, which reads no secret; the build job then signs the driver with
the Developer ID Application certificate. The package's preinstall
moves the driver in place (whatever build it was: one installed by hand with Stream's
`install.sh`, say) aside, to `/Library/Audio/Plug-Ins/Anyway.driver.before-install`
(outside `HAL`, so it is never loaded), and removes a legacy `Paradiso.driver`; its postinstall
drops that copy when the new driver is in place, and puts it back when it is not (an install
that went wrong). If the install stops before its postinstall runs, that copy stays aside and
the Mac has no Anyway Card, or a half-installed one in `HAL`; the simplest fix is to run the
package again. To put the old driver back by hand instead, remove whatever is in `HAL` first
(else `mv` puts the old driver inside the half-installed one, and Core Audio loads neither):
`sudo /bin/rm -rf /Library/Audio/Plug-Ins/HAL/Anyway.driver && sudo /bin/mv /Library/Audio/Plug-Ins/Anyway.driver.before-install /Library/Audio/Plug-Ins/HAL/Anyway.driver && sudo /usr/bin/killall coreaudiod`. It then restarts Core Audio (`killall coreaudiod`, which launchd starts again
at once; not `launchctl kickstart -k`, which macOS refuses for coreaudiod with System
Integrity Protection on, since 14.4; every program's sound stops for a moment) so that the new driver is loaded, and checks it was, for up to 10 s
(`restart-core-audio.sh`, run from the package's own scripts, never from `/usr/local`): the
driver helpers from before are gone, and `anyway-route card-version` says the driver Core
Audio runs is the one this program is built for. That program is never run as root: it runs as
the user at the screen (else as `nobody`), and only when it and every folder above it are root's,
no one else can write them, and none has an ACL; otherwise only the helper's restart is checked, and that is
said. When an old helper survives, it is ended with SIGKILL, and Core Audio too, once; when that
fails as well, the install finishes and asks for a restart of the Mac. These lines, and the
request to restart the Mac, go to the installer's log (`/var/log/install.log`, or Installer's
Window › Installer Log), not to its window: after an install, look there
(`grep anyway-route /var/log/install.log | tail`). `uninstall.sh` removes
the driver when its bundle id is `audio.anyway.card` and restarts Core Audio the same way
(written out in it, not run from a file), until no helper of the card is left. `sh packaging/macos/test-restart-core-audio.sh` tests
that script with stand-ins, touching nothing. That id is also the one of a driver installed by hand from Anyway Stream
(its `install.sh`): uninstalling Anyway Route removes that driver too, as installing it
replaced it. `build-pkg.sh` without `DRIVER` makes a package
that carries no driver and touches none.

The postinstall also starts again (`launchctl kickstart -k gui/<uid>/audio.anyway.route`) the
package agent of every other user who is logged in (a session of fast user switching), so that
it runs the new program now, without writing anything in that user's home; when macOS refuses
that, the installer log names the user's uid and says that their engine takes the new program
at their next login. Its postinstall sets up and starts the launchd agent for the user signed in at the screen,
the same agent `scripts/install.sh` makes (`~/Library/LaunchAgents/audio.anyway.route.plist`,
output in `~/Library/Logs/anyway-route/output.log`), but running `/usr/local/bin/anyway-route`.
It replaces an agent made by `scripts/install.sh` (same label; it says so); that program, in
`~/.local/bin`, is left where it was. Another user of the Mac runs `/usr/local/share/anyway-route/start-agent.sh` once.

**Several users.** The Anyway Card's memory goes only to the engine of the user at the Mac's
screen (from the card's layout 3), and so do the network ports: the package's agent (on the
Anyway Card, run by launchd as `audio.anyway.route` or with `--wait-for-ports`; so an agent an
older package wrote for another user, without the flag, behaves the same) binds nothing while another user is at the screen.
The package never writes in another user's home, so such an agent file stays as it was: the
installer log names that user's uid and says to run
`/usr/local/share/anyway-route/start-agent.sh` once, as that user, to bring it up to date. It
says once that another user (or, at the login window, nobody) is at the Mac's screen and waits, with no ports and no card, until
its user is back. An engine whose user leaves the screen for 2 s stops (its ports and the card
are let go, so the user at the screen gets both) and waits the same way; a quicker switch there
and back keeps it running. While it is starting or between the two, a refused card is asked for
again after 1 s, then after waits doubling to 30 s, and at once (the waits starting over) when
its user is back at the screen. An engine whose AES70 port (or a web or WebSocket port asked
for) is held by another program waits for it, looking again every 1 s to 30 s and at once when
its user comes back to the screen, rather than ending and being started again by launchd.
Remove it
all with `sudo /bin/sh /usr/local/share/anyway-route/uninstall.sh` (it also removes a driver left
aside by an install that stopped early, `/Library/Audio/Plug-Ins/Anyway.driver.before-install`;
to keep that driver instead, put it back first with the `mv` command above) (each user's patch, in
`~/Library/Application Support/Anyway Route`, is kept).

**The agent runs on the Anyway Card.** A package with the card (the released one) runs
`anyway-route run --card virtual`: `build-pkg.sh` adds `--card virtual` to the agent's template
when it is given `DRIVER`, and refuses to build if the template's arguments are not then
`run --card virtual`. It is the packaging's choice, as Linux's `service.env`; the engine's own
default, and `scripts/install.sh`'s agent, stay `device`. Programs on the Mac play to the
"Anyway Card" and the engine sends what they play; the Mac's microphone is not opened. With the
driver missing (removed by hand), the engine says so once ("no output device: the Anyway Card
is not installed on this Mac …") and keeps running, trying again at longer waits. The flag
is given at every start, so it is the card even if the routing page chose the sound device; to
run on the sound device, change `virtual` to `device` in
`~/Library/LaunchAgents/audio.anyway.route.plist`, then load it again:
`launchctl bootout gui/$(id -u)/audio.anyway.route` and
`launchctl bootstrap gui/$(id -u) ~/Library/LaunchAgents/audio.anyway.route.plist`. An install of the package (and
`start-agent.sh`) writes that file again from the template, so such a change is undone then.

A LaunchAgent, not a LaunchDaemon: the engine plays to the signed-in user's sound devices,
keeps that user's patch, and is what Local Network privacy (below) can be granted to by that
user. A daemon at boot is in docs/service.md, by hand.

Tried on every release run and on each pull request that changes the packaging or
`build.rs`, unsigned
there: `installer -pkg` on a macOS runner, the program's version and its embedded Info.plist,
the receipt, the agent, then `uninstall.sh` leaving nothing (release.yml, "pkg on
macOS", on an Apple silicon Mac). Signed and notarized on the release runs of `0.1.0-alpha.4`, `0.1.0-alpha.5` and `0.1.0-alpha.6`: the .pkg
was signed with the Developer ID Installer certificate, `notarytool` returned Accepted, the
ticket was stapled, and `spctl --assess --type install` gave "accepted" and
"source=Notarized Developer ID" (release.yml, "macOS notarization of the package"). Not
tried yet: a package opened by a person on a Mac.

## The installer with choices (product archive)

Not released yet: `packaging/macos/build-product.sh` builds it, release.yml's job `desktop-mac`
(a run by hand with `desktop_packages`, unsigned, never published) tries the build. Today's
single package above stays the release until the app is.

The card is put in as the single package puts it (above): the same preinstall keeps the driver in
place aside, and the same scripts put it back if the new one is not there and check that Core
Audio runs the new one. Both installers run `start-agent.sh` for the user at the screen only from
a path no other user can write. The single package alone starts again the agents of other
logged-in users, and its `uninstall.sh` alone checks that Core Audio let the removed driver go.

One file, `anyway-<version>-aarch64-apple-darwin.pkg`, made with `productbuild` from three
packages and a Distribution file (`packaging/macos/product/Distribution.in`). The first screen
installs everything; **Customize** shows three ticks, all on:

| Choice | Package (receipt) | Installs |
|---|---|---|
| Anyway (the app) | `audio.anyway.desktop.pkg` | `/Applications/Anyway.app` |
| Engine | `audio.anyway.route.pkg` | `/usr/local/bin/anyway-route`, the agent's templates, `start-agent.sh`, `uninstall.sh`, the documents; the postinstall starts the agent |
| Sound card | `audio.anyway.card.pkg` | `/Library/Audio/Plug-Ins/HAL/Anyway.driver`; the preinstall keeps the driver in place aside, the postinstall restarts Core Audio and checks it |

- **Each part on its own.** The app has no scripts. The engine's scripts never touch Core Audio
  or the app. The card's never touch the app; it only changes the engine's agent over to the
  card (`start-agent.sh --if-changed`: nothing is restarted when the agent already runs on it).
- **Card and engine stay tied.** They share one shared-memory layout and refuse each other
  when it differs, so the engine's choice stays on while the card's is, and the card is built
  from the same pinned Stream release as before (`anyway-stream.pin`).
- **The agent follows the card.** `start-agent.sh` writes the agent for `run --card virtual`
  when the Anyway Card is on the Mac, whichever package put it there, and for `run` otherwise
  (two templates, `audio.anyway.route.plist` and `.card.plist`). It works with the single
  package's layout too.
- **Updating from today's single package.** The engine keeps the identifier
  `audio.anyway.route.pkg`, so its receipt and files are replaced in place; the driver is
  replaced by the card's package; the app is new. Nothing is doubled: no file is in two of the
  parts (`test-product.sh` checks it), the app is never "relocated" to a copy found elsewhere
  (`BundleIsRelocatable` false), and the agent has one label. Routes and settings are not in
  any package (`~/Library/Application Support/Anyway Route`, the app's settings): untouched.
- **A running app** is closed first by the installer (`must-close`); the engine, a separate
  program, keeps playing, except that updating the engine itself restarts its agent, as today.
- **Removing.** `sudo sh /usr/local/share/anyway-route/uninstall.sh [app] [engine] [card]`,
  each part alone, or all with none named. The button in the app is the app's.
- **Signing.** Only the product archive is signed (`productbuild --sign "Developer ID
  Installer: ..."`, with a timestamp) and notarized; the program, the app and the driver are
  signed before, as now. No identity is used by these scripts: the release job's keys go where
  `build-product.sh`'s last lines are, in `KIT` mode (nothing built, the parts left for the job
  that holds the keys, which runs the `pkgbuild` and `productbuild` lines).

Checked on Linux only (`packaging/macos/test-product.sh`): the parts, that no file is in two,
the Distribution file's well-formedness and choices, the scripts' syntax, and `start-agent.sh`'s
decisions with stand-ins for `launchctl`. **UNVERIFIED on a Mac:** `pkgbuild` and `productbuild`
accept the hand-written component lists and the Distribution file; that Customize shows three
ticks, all on; that the engine's tick stays on while the card's is (`selected="my.choice.selected
|| choices.card.selected"`); that `must-close` asks to close the app; the order the parts install
in (the scripts do not depend on it); an update over the single package; removal by parts.

## Local Network privacy (macOS 15 and later)

The question from the review: is a program started by launchd, not in an app bundle, ever
granted Local Network access? From Apple's
[TN3179: Understanding local network privacy](https://developer.apple.com/documentation/technotes/tn3179-understanding-local-network-privacy),
"macOS considerations" (read 2026-12-19):

> macOS automatically allows local network access by:
> - Any daemon started by `launchd`
> - Any program running as root
> - Command-line tools run from Terminal or over SSH, including any child processes they spawn
>
> The exception for `launchd` daemons doesn't apply to `launchd` agents. If you're building a
> `launchd` agent, see the discussion below.

> If you're creating some other type of program, expect the system to block its local network
> operations until the user grants it the Local Network privilege.

> If you ship a `launchd` agent that's not installed using `SMAppService`, make macOS aware of
> the responsible code by setting the `AssociatedBundleIdentifiers` property in your `launchd`
> property list.

> Most standalone executables—that is, executables that aren't the main executable for a
> bundle—don't need the `NSLocalNetworkUsageDescription` property because they're either:
> Automatically allowed local network access, for example, daemons and command-line tools; Have
> an app that acts as their responsible code, for example, a helper tool.
>
> If you manage to create a standalone executable that does need the
> `NSLocalNetworkUsageDescription` property, add it to an `Info.plist` that's embedded in your
> executable.

> macOS fails to display the local network alert when a process with a very short lifespan
> performs a local network operation (FB16131937).

What follows for Anyway Route:

- Typed in Terminal (`anyway-route run`), it is allowed with no prompt: a command-line tool run
  from Terminal. `install.sh` does not count: it hands
  the program to launchd, which starts it as an agent.
- As the launchd agent (install.sh, the package, or `brew services`), it is **not** exempt: it
  is blocked until the user grants it Local Network. It has no app to be its responsible code,
  so it is the "standalone executable that does need" the property.
- So the program now carries an **Info.plist embedded in the executable** (the `__TEXT,
  __info_plist` section, written by `tools/anyway-route-cli/build.rs` on macOS only):
  `CFBundleIdentifier` `audio.anyway.route`, `CFBundleName` "Anyway Route", the version,
  `NSLocalNetworkUsageDescription` (the reason shown in the alert), and `NSBonjourServices`
  with the DNS-SD types the engine announces and browses (`_oca._tcp`, `_ocaws._tcp`,
  `_http._tcp`, `_netaudio-arc._udp`, `_netaudio-cmc._udp`, `_nmos-node._tcp`,
  `_nmos-register._tcp`). The release build checks it is there (`launchctl plist
  __TEXT,__info_plist`). A minimal `.app` wrapper is therefore not needed.
- `AssociatedBundleIdentifiers` (in the launchd property list) names an app to be an agent's
  responsible code. Anyway Route has no app: the executable, with its embedded Info.plist, is
  its own, so the property is not set.
- The program reads its input device for sends, so the embedded Info.plist also has
  `NSMicrophoneUsageDescription`, and the signed program the entitlement
  `com.apple.security.device.audio-input` (`packaging/macos/entitlements.plist`): under the
  hardened runtime, Core Audio input is refused without it.
- The engine runs for a long time and retries, so the short-lifespan bug above does not apply.
- With only the ad-hoc signature (a program built from source, or a release made without the
  signing secrets), macOS identifies the program by
  its code hash, which changes at each release: the alert may come again after each update.
  Signed with the Developer ID, it is identified by `audio.anyway.route` and the team, and the
  choice should be kept across updates (*not verified*: the owner's Mac test).
- Not verified on a Mac yet: that the alert appears for the agent, names "Anyway Route" with
  the reason, and that once allowed the engine sees the network. The owner's Mac test: install
  (any way), watch for the alert, allow it, and check the page lists the other engines.

## Homebrew

[Anyway-Audio/homebrew-tap](https://github.com/Anyway-Audio/homebrew-tap):

    brew install anyway-audio/tap/anyway-route
    brew services start anyway-route

A formula (not a cask) that installs the release's prebuilt program from the `.tar.gz` for
macOS on Apple silicon and Linux on x86-64 and arm64, with the SHA-256 of `SHA256SUMS`.
Homebrew downloads with curl, so the program is not quarantined, signed or not. `brew
services` runs it as Homebrew's own launchd agent (`homebrew.mxcl.anyway-route`; Local Network
as above) or systemd user unit; its output is in `$(brew --prefix)/var/log/anyway-route.log`.
Do not run both the Homebrew service and install.sh's or the package's agent: two engines on
one computer contend for the same ports.

The tap updates itself: its workflow `update.yml` looks every hour for a newer release with
the archives, writes the formula with `scripts/update-formula.sh`, installs it on Linux and
macOS runners, and commits it with the tap's own token (no secret in this repository).

Tested: in the `homebrew/brew` container (Linux x86-64): `brew style`, `brew audit --strict
--online`, `brew install`, `anyway-route --version`, `brew test`, `brew uninstall`; on push, the
tap's `test.yml` does the same on ubuntu-latest and macos-latest. Not tested: `brew services`
on a Mac (the owner's Mac test). There is no `--build-from-source`: the formula installs the
prebuilt program; building from source is `cargo install anyway-route-cli` once Anyway Route
is on crates.io again (docs/RELEASING.md). A cask for the package can follow once the package
is released.

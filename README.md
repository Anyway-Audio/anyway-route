# Anyway Route

An open way to patch audio between AES67 devices and have the patch stay put.

It is one of three open projects that fit together:

- [Anyway Stream](https://github.com/Anyway-Audio/anyway-stream): AES67, the audio.
- [Anyway Control](https://github.com/Anyway-Audio/anyway-control): AES70 (OCA), the control.
- **Anyway Route** (this one): patching, built on both.

AES67 says how audio is carried over a network. It does not say how a receiver is told what to listen to, or that it should remember. In practice that part comes from a closed product. Anyway Route is the open version of it:

- **An engine** that runs in every endpoint. It holds that endpoint's subscriptions, stores them, and gets each stream back by itself after a power cut, a pulled cable or a readdressed network, with no controller running. Following a stream to a replaced unit, by the sender's identity, is designed but not yet live: today the engine follows a stream by its name, and a replacement that announces the same name is taken.
- **A controller app** (working name Limoncielo) that shows the streams and devices on a network and edits subscriptions.
- **A written definition of the behaviour, with a conformance test,** so that hardware from anyone could implement it.

Control is [AES70](https://www.aes.org/standards/) throughout, using the standard's own stream-connection classes wherever they fit, so any AES70 controller can patch an Anyway Route engine.

## Status

**The engine runs; the controller app does not exist yet, but its first form, the routing page, does.** The program `anyway-route` receives AES67 streams and plays them on one sound device, sends streams from one sound input device, is patched over AES70, remembers the patch in a file and gets each stream back by itself after a restart. What works and what does not yet, in short:

- It runs on macOS and Linux. On Windows there is an installer, but the program has been run only in tests, never on a real audio network. Its core also builds for iOS (the iPhone app runs it) and Android (not run there).
- It sends from a sound device's input, or with `--card virtual` from what programs play to its virtual sound card (Linux through PipeWire; macOS the Anyway Card, [docs/virtual-card.md](docs/virtual-card.md)). Sending has been run between engines across a wired network; no hardware receiver has played an engine's send yet. A send is refused on Wi-Fi unless started with `--send-on-wifi`.
- A subscription can have a second path (SMPTE ST 2022-7); tested on loopback only.
- Its author has run it against one hardware sender on a small network, for an hour at the longest, not yet on a larger network or for long.
- Some AES70 details are Anyway Route's own choices and may change.

The full list, with the flags and the limits, is in [docs/status.md](docs/status.md).

**Trust: nothing on the network is checked.** There is no login, so anyone on the network can patch the engine over AES70, and announcements and audio are not checked either. Run it only on a network you trust (the full statement is in [docs/status.md](docs/status.md)). NMOS (`--nmos`, off by default) has no TLS and no authorization either, and its registration is not authenticated ([docs/nmos.md](docs/nmos.md)).

## Install and quick start

**To install it as a user**, follow the guide for your computer: [docs/getting-started](docs/getting-started/README.md) (Raspberry Pi, Linux, Mac; Windows not supported yet). In short, on Linux or a Mac:

```sh
curl -fsSL https://raw.githubusercontent.com/Anyway-Audio/anyway-route/main/scripts/install.sh | sh
```

downloads the prebuilt program from the newest release, checks it against the release's `SHA256SUMS` and, where the GitHub CLI (`gh`) is installed and signed in, checks its build attestation (that this repository's release workflow built it; without `gh` that check is not made, and the script says so: [what is checked and what is still trusted](docs/verifying-downloads.md)), installs it in `~/.local/bin`, starts it as a service of your user (systemd or launchd) and prints the routing page's address. On a Linux desktop whose sound runs on PipeWire it installs the program with the engine's own sound card, "Anyway Route", in the system's sound settings (`--card virtual`); on a machine without PipeWire (a server, Raspberry Pi OS Lite) the engine uses no sound card (`--card null`); `--card device` uses the sound device. See [docs/virtual-card.md](docs/virtual-card.md). Read the script first if you like: [scripts/install.sh](scripts/install.sh) (`--help`).

Packages instead, on Linux: an `.rpm` for Fedora and RHEL 9 (`dnf`), Anyway Audio's signed pacman repository for Arch ([docs/getting-started/arch.md](docs/getting-started/arch.md)), and a static musl program for Alpine and containers (which `install.sh` picks there): [docs/getting-started/linux.md](docs/getting-started/linux.md#other-ways-to-install-packages).

**To build it from source**: building needs Rust 1.95 or later, a C compiler and, on Linux, the ALSA development files (Fedora: `sudo dnf install gcc pkgconf-pkg-config alsa-lib-devel git`; Debian and Ubuntu: `libasound2-dev` in place of `alsa-lib-devel`, not tried). On macOS, Xcode's command line tools.

```sh
cargo build --release -p anyway-route-cli        # makes target/release/anyway-route
cargo build --release -p anyway-route-cli --features pipewire   # with the Linux sound card (needs PipeWire's and libclang's development files)

anyway-route devices                             # the output and input devices
anyway-route                                     # the same as `anyway-route run`
anyway-route run --interface <interface address or name>
```

With no `--interface` the program chooses one (a wired one first, then the one the default route leaves by; one with only a 169.254 address last) and says which. `anyway-route run` serves the routing page on port 8080 of the interface's address and prints its link at start; open it in a browser on the same network. The device core's AES70 WebSocket listener is on port 65001. Every flag, the patch file and patching from a terminal are in [docs/running.md](docs/running.md). Any AES70 controller can patch the engine.

## What it will and will not do

- It will route audio between endpoints that run the engine, and receive from any AES67 sender, Dante devices in AES67 mode included.
- It will not control Dante devices: pointing a Dante receiver at a stream still needs Dante Controller.
- It is not a replacement for an installed Dante system. It is a way to add open endpoints beside one.

## Documentation

- [docs/README.md](docs/README.md): the index.
- [docs/running.md](docs/running.md): the flags, the patch, `scripts/bench.py`.
- [docs/routing-page.md](docs/routing-page.md): the routing page, how it is built, opening it by name.
- [docs/service.md](docs/service.md): running it as a service.
- [docs/status.md](docs/status.md), [docs/help-wanted.md](docs/help-wanted.md), [docs/hardware-test-results.md](docs/hardware-test-results.md).
- [docs/aes70.md](docs/aes70.md) and [docs/patch-file.md](docs/patch-file.md): the AES70 face and the patch file.
- [docs/nmos.md](docs/nmos.md): the engine as an AMWA NMOS node (`--nmos`).
- [docs/design](docs/design): the designs the project is built from; [docs/engine-receive-open-items.md](docs/engine-receive-open-items.md) is what the first build decided and left open.
- The [wiki](https://github.com/Anyway-Audio/anyway-route/wiki): guides.
- [CHANGELOG.md](CHANGELOG.md): what changed, release by release.

Anyway Route is built on two libraries: [Anyway Stream](https://github.com/Anyway-Audio/anyway-stream) (AES67 in Rust: PTP, RTP, discovery, sound devices) and [Anyway Control](https://github.com/Anyway-Audio/anyway-control) (AES70 in Rust).

## Licence, security, contributing

Copyright (C) 2026 Chase Fiore. From its first release on (`0.1.0-alpha.1`) this project is licensed under the GNU Affero General Public License, version 3, or (at your option) any later version: AGPL-3.0-or-later ([LICENSE](LICENSE)). Its first release, 0.1.0-alpha.1, was already under it; its source before the change (up to commit `b3767e5`) stays under the Mozilla Public License 2.0. The full statement, including what the AGPL asks of you and the source offer, is in [docs/licence.md](docs/licence.md). Commercial licences: [COMMERCIAL.md](COMMERCIAL.md). The project's names: [TRADEMARKS.md](TRADEMARKS.md).

- Security: [SECURITY.md](SECURITY.md).
- Contributing: [CONTRIBUTING.md](CONTRIBUTING.md), under the [Contributor Licence Agreement](CLA.md) and the Developer Certificate of Origin.
- Sponsoring: the Sponsor button at the top of this page supports the maintainer (hardware to test against, a Windows driver certificate, development tools). Help wanted is in [docs/help-wanted.md](docs/help-wanted.md).

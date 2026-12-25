# Install on a Linux computer

For a desktop or laptop with Ubuntu 22.04 or later, Debian 12 or later, or a current Fedora, on a 64-bit Intel, AMD or ARM processor. Anyway Route runs as your user. On a desktop whose sound runs on PipeWire (Fedora, Ubuntu 22.10 and later, Debian 12) it adds a sound card of its own, **Anyway Route**, to your sound settings: programs play into it to send to the network, and record from it what the network sends this computer.

## You need

- The computer connected to your audio network **by an Ethernet cable**. (On Wi-Fi it can receive and serve the page, but it will not send.)
- `curl`, which most systems have. If not: `sudo apt install curl` (Ubuntu, Debian) or `sudo dnf install curl` (Fedora).

## 1. Install Anyway Route

Open a **Terminal**, copy this line into it and press Enter:

```
curl -fsSL https://raw.githubusercontent.com/Anyway-Audio/anyway-route/main/scripts/install.sh | sh
```

It downloads Anyway Route, checks it, installs it in your home folder and starts it. On the way it asks for **your password once** (through `sudo`) to:

- let Anyway Route use the network ports that keep audio in time (PTP), and give it priority for audio;
- on Fedora, open those ports in the firewall.

It says why before asking. Nothing else runs as administrator.

If it stops with *the sound library (ALSA) is not installed*, install the package it names and run the line again.

It also says which sound card the engine uses:

- `Sound card: --card virtual (PipeWire is this user's sound server)`: the Anyway Route sound card, described below.
- Ubuntu 22.04 gets no Anyway Route sound card, whatever its sound server: its PipeWire (0.3.48) is older than the card needs, and the package `anyway-route-desktop` cannot be installed there. Use `--card device`, or Ubuntu 22.10 or later.
- `Sound card: --card null (PipeWire is not this user's sound server ...)`: no sound card. The engine still receives, sends and serves the page, but nothing on this computer hears it. To use the computer's own sound device, run the install line again with `--card device` at its end, as shown below.

At the end it prints where the routing page is, for example:

```
The routing page, in a browser on a phone or computer on this network:
  http://192.0.2.10:8080/   (by address: always works)
  http://my-laptop.local:8080/   (by name)
  http://anyway.local:8080/   (by name: whichever Anyway Route engine holds it)
```

**Write down or bookmark the first address** (yours will have other numbers). The names are easier, but some phones, ChromeOS, Chrome with *Use secure DNS* turned on, and a browser installed as a Flatpak cannot open them; the address always works.

Anyway Route now starts by itself when the computer starts, even before you log in.

### Or with dnf or apt

Instead of the install line, a package that updates with the rest of the system. On a desktop, **`anyway-route-desktop` gives the same as the install line**: the Anyway Route sound card below, chosen for you where PipeWire runs, and Anyway Route started as your service from boot. (`sudo` asks for your password.) The `anyway-route-desktop` packages come with the releases after 0.1.0-alpha.4.

**Fedora** (and RHEL 9, AlmaLinux 9, Rocky Linux 9; on those, first `sudo dnf install 'dnf-command(copr)'`):

```
sudo dnf copr enable anyway-audio/anyway-route
sudo dnf install anyway-route-desktop
```

`dnf upgrade` brings each new version.

**Debian, Ubuntu, Raspberry Pi OS:**

```
sudo install -d -m 0755 /etc/apt/keyrings
curl -fsSL https://anyway-audio.github.io/apt/anyway-archive-keyring.gpg | sudo tee /etc/apt/keyrings/anyway-archive-keyring.gpg >/dev/null
printf 'Types: deb\nURIs: https://anyway-audio.github.io/apt\nSuites: stable\nComponents: main\nSigned-By: /etc/apt/keyrings/anyway-archive-keyring.gpg\n' | sudo tee /etc/apt/sources.list.d/anyway.sources
sudo apt update
sudo apt install anyway-route-desktop
```

To check the key first: `gpg --show-keys /etc/apt/keyrings/anyway-archive-keyring.gpg` shows the fingerprint `E013 795F 7B52 6971 474A  F4A6 93A2 C6F3 F159 C694` (`gpg` prints it without the spaces). Its routing page's address: `journalctl --user -u anyway-route -o cat | grep 'web:'` (if that shows nothing yet, wait a few seconds; or open `http://<this computer's name>.local:8080/`, which the install printed).

On a computer with no desktop (a server, Raspberry Pi OS Lite), install `anyway-route` instead of `anyway-route-desktop`: the same program without the sound card, which needs no PipeWire. Installing one replaces the other.

The package says which sound card it chose, as the install line does (`Sound card: --card virtual ...` or `--card null`); it keeps a `--card` you had already chosen.

Use one way, the install line or a package, not both. **Already installed with the install line?** Remove that first (your routing and your choice of card are kept), then install the package:

```
curl -fsSL https://raw.githubusercontent.com/Anyway-Audio/anyway-route/main/scripts/install.sh | sh -s -- --uninstall
```

If you forget, the package says so (`WARNING: ... still has Anyway Route installed by the install line`) and does not start until it is removed. More: [the RPM packages](../packaging/rpm.md#from-the-install-line-to-dnf), [the Debian packages](../packaging/apt.md).

## 2. Check it is running

Open the first address (the one with numbers) in your browser. You should see the routing page, with this computer's name on it.

If the page does not open, see [Troubleshooting](first-route.md#troubleshooting).

Next: [Your first route](first-route.md).

## Update or remove

- **Update:** run the install line of step 1 again (dnf: `sudo dnf upgrade`; apt: `sudo apt update && sudo apt upgrade`). It stops nothing: an engine that runs goes on, and the update says what to type to change over; its sound stops for a few seconds then. `anyway-route status` says it again.
- **See what it is doing:** `journalctl --user -u anyway-route -e`
- **Stop it / start it:** `systemctl --user stop anyway-route` / `systemctl --user start anyway-route`
- **Remove it (dnf, apt):** `sudo dnf remove anyway-route-desktop` or `sudo apt remove anyway-route-desktop` (or `anyway-route`, whichever you installed)
- **Remove it (install line):**

  ```
  curl -fsSL https://raw.githubusercontent.com/Anyway-Audio/anyway-route/main/scripts/install.sh | sh -s -- --uninstall
  ```

  Your routing is kept in `~/.config/anyway-route` in case you install it again.

## The Anyway Route sound card

In your sound settings (and in any program's list of devices) there is now an output and an input, named for which way the sound goes (here for an engine named "studio"):

- **The output, Anyway Route (studio): to network**: what a program plays to it goes into the engine's inputs, which its sends send to the network.
- **The input, Anyway Route (studio): from network**: a program recording from it gets what the engine plays, the streams routed to this computer.

Neither becomes your computer's default output or input by itself while there is another one: your speakers and microphone stay the defaults. Choose the card in the sound settings (or in a program) when you want it.

How many channels each has is set in the routing page, in this computer's device view. With no outputs, there is no input in the sound settings (and the other way round).

**You also hear it on your speakers.** What the engine plays is also played to your default output, as it was before the card: its first two outputs as left and right (a card with one output plays it to both). In the sound settings this is a playing stream, **Anyway Route (studio): network to speakers** at a volume of its own. **To hear it elsewhere, choose another default output there: it follows.** It cannot be moved by itself in the sound settings: PipeWire refuses that for this stream, as it must never play into the card. Programs recording the "from network" input get the same audio, unaffected. If you send the outputs elsewhere and do not want them on the speakers too (or you had set up `pw-loopback` for this before, which would now play them twice), add `--no-speakers` to the `ANYWAY_ROUTE_ARGS` line of `~/.config/anyway-route/service.env`, for example `ANYWAY_ROUTE_ARGS=--card virtual --no-speakers`, then restart the service (`systemctl --user restart anyway-route`). Do the same if you choose the "to network" output as your computer's default output: otherwise what the network sends you would be sent back to it.

**Use the sound device instead** (as before this version: the engine plays straight to your speakers and sends from your microphone input):

```
curl -fsSL https://raw.githubusercontent.com/Anyway-Audio/anyway-route/main/scripts/install.sh | sh -s -- --card device
```

`--card virtual` and `--card null` choose the others the same way. The choice is kept in `~/.config/anyway-route/service.env` (as `--card ...` in `ANYWAY_ROUTE_ARGS`) and in your patch; an update keeps it.

**What an update changes.** Updating an install made before the sound card (one whose `service.env` names no `--card`) on a PipeWire desktop moves the engine to the Anyway Route card once you change over to the new version: it says so, keeps the old `service.env` as `service.env.bak`, and keeps your patch (its routes and sends, and the names of its outputs and inputs: the card starts with as many as the sound device had, or two of each). To stay on the sound device, update with `--card device` at the end of the line as above. Without PipeWire an update changes no card. More: [the virtual card](../virtual-card.md).

## If you have more than one network

Anyway Route picks the network by itself: a wired one first. To choose, add the interface's name (as `ip -br addr` lists it) to the `ANYWAY_ROUTE_ARGS` line of `~/.config/anyway-route/service.env`, keeping what is there, then restart it. For example, a line that reads `ANYWAY_ROUTE_ARGS=--card virtual` becomes:

```
ANYWAY_ROUTE_ARGS=--card virtual --interface eth1
```

then `systemctl --user restart anyway-route`.

**Wired and Wi-Fi on the same network.** The engine uses one of them (the wired one, unless you choose) and is announced to the other engines on that one only, so they always reach it there. The log says so at start ("interface: ... on the same network as ..."). Your computer's own `.local` name is answered by the system on both, so a browser may get the address the engine does not serve: open the page by the address the log gives (`web: http://...:8080/`), or turn Wi-Fi off while wired.

## Other ways to install: packages

The install line above works on every Linux it supports. These install the same program
through the system's own package tool instead, in `/usr/bin`. Use one way, not two: remove an
install made by the line first (`... | sh -s -- --uninstall`, above; your routing is kept).

**Fedora, RHEL 9, AlmaLinux 9, Rocky Linux 9** (x86-64, arm64): from the COPR repository, [Or with dnf or apt](#or-with-dnf-or-apt) above, or a file downloaded from the
[newest release](https://github.com/Anyway-Audio/anyway-route/releases):

```
sudo dnf install ./anyway-route-desktop-<version>-x86_64-unknown-linux-gnu.rpm
```

(`aarch64` for arm64; `anyway-route-<version>-...` for a server, without the sound card.)
More: [the RPM packages](../packaging/rpm.md).

**Arch Linux** (x86-64, arm64): Anyway Audio's signed pacman repository,
`sudo pacman -Syu anyway-route-desktop` once it is added: [arch.md](arch.md) (open since
0.1.0-beta.3; how it is made: [packaging/pacman.md](../packaging/pacman.md)). The AUR package
`anyway-route-bin` is kept for when the AUR is back
([PUBLISHING.md](../../packaging/aur/PUBLISHING.md); not published).

**Alpine, containers, small boards** (x86-64, arm64): the static program
(`anyway-route-<version>-<arch>-unknown-linux-musl.tar.gz`), with no library to install and no
virtual sound card. The install line picks it on Alpine by itself:

```
apk add curl
curl -fsSL https://raw.githubusercontent.com/Anyway-Audio/anyway-route/main/scripts/install.sh | sh
```

Alpine has no systemd, so it is not started as a service: the line prints how to start it
(`anyway-route run --card null`). More: [the musl program](../packaging/musl.md).

**Debian, Ubuntu, Raspberry Pi OS:** the signed apt repository, [Or with dnf or apt](#or-with-dnf-or-apt)
above (more: [docs/packaging/apt.md](../packaging/apt.md)).

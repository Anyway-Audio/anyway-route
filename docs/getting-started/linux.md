# Install on a Linux computer

For a desktop or laptop with Ubuntu 22.04 or later, Debian 12 or later, or a current Fedora, on a 64-bit Intel, AMD or ARM processor. Anyway Route runs as your user. On a desktop whose sound runs on PipeWire (Fedora, Ubuntu 22.10 and later, Debian 12) it adds a sound card of its own, **Anyway Route**, to your sound settings: programs play into it to send to the network, and record from it what the network sends this computer.

## You need

- The computer connected to your audio network **by an Ethernet cable**. (On Wi-Fi it can receive and serve the page, but it will not send.)
- To hear the network on this computer's speakers, any program that can play an input to an output (see [The Anyway Route sound card](#the-anyway-route-sound-card)), or the sound device instead of the card.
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
- `Sound card: --card null (PipeWire is not this user's sound server ...)`: no sound card. The engine still receives, sends and serves the page, but nothing on this computer hears it. To use the computer's own sound device, run the install line again with `--card device` at its end, as shown below.

At the end it prints where the routing page is, for example:

```
The routing page, in a browser on a phone or computer on this network:
  http://192.0.2.10:8080/   (by address: always works)
  http://my-laptop.local:8080/   (by name)
  http://anyway.local:8080/   (by name: whichever Anyway Route engine holds it)
```

**Write down or bookmark the first address** (yours will have other numbers). The names are easier, but some phones, ChromeOS, and Chrome with *Use secure DNS* turned on cannot open them; the address always works.

Anyway Route now starts by itself when the computer starts, even before you log in.

### Or with apt

On Debian, Ubuntu or another apt system, instead of the install line (a package that updates with the system, and starts as your service from boot; `sudo` asks for your password). It uses the sound device, not the Anyway Route sound card below: for the card, use the install line.

```
sudo install -d -m 0755 /etc/apt/keyrings
curl -fsSL https://anyway-audio.github.io/apt/anyway-archive-keyring.gpg | sudo tee /etc/apt/keyrings/anyway-archive-keyring.gpg >/dev/null
printf 'Types: deb\nURIs: https://anyway-audio.github.io/apt\nSuites: stable\nComponents: main\nSigned-By: /etc/apt/keyrings/anyway-archive-keyring.gpg\n' | sudo tee /etc/apt/sources.list.d/anyway.sources
sudo apt update
sudo apt install anyway-route
```

To check the key first: `gpg --show-keys /etc/apt/keyrings/anyway-archive-keyring.gpg` shows the fingerprint `E013 795F 7B52 6971 474A  F4A6 93A2 C6F3 F159 C694`. Its routing page's address: `journalctl --user -u anyway-route -o cat | grep 'web:'`. Remove it with `sudo apt remove anyway-route`.

## 2. Check it is running

Open the first address (the one with numbers) in your browser. You should see the routing page, with this computer's name on it.

If the page does not open, see [Troubleshooting](first-route.md#troubleshooting).

Next: [Your first route](first-route.md).

## Update or remove

- **Update:** run the install line of step 1 again.
- **See what it is doing:** `journalctl --user -u anyway-route -e`
- **Stop it / start it:** `systemctl --user stop anyway-route` / `systemctl --user start anyway-route`
- **Remove it:**

  ```
  curl -fsSL https://raw.githubusercontent.com/Anyway-Audio/anyway-route/main/scripts/install.sh | sh -s -- --uninstall
  ```

  Your routing is kept in `~/.config/anyway-route` in case you install it again.

## The Anyway Route sound card

In your sound settings (and in any program's list of devices) there is now an output and an input named **Anyway Route (*engine name*)**:

- **The output**: what a program plays to it goes into the engine's inputs, which its sends send to the network.
- **The input**: a program recording from it gets what the engine plays, the streams routed to this computer.

How many channels each has is set in the routing page, in this computer's device view. With no outputs, there is no input in the sound settings (and the other way round). To listen to the network on your speakers, play the Anyway Route input to them, for example with `pw-loopback --capture-props='target.object=anyway_route.outputs'`, or route a program to them in a patchbay such as Helvum or qpwgraph.

**Use the sound device instead** (as before this version: the engine plays straight to your speakers and sends from your microphone input):

```
curl -fsSL https://raw.githubusercontent.com/Anyway-Audio/anyway-route/main/scripts/install.sh | sh -s -- --card device
```

`--card virtual` and `--card null` choose the others the same way. The choice is kept in `~/.config/anyway-route/service.env` (as `--card ...` in `ANYWAY_ROUTE_ARGS`) and in your patch; an update keeps it.

**What an update changes.** Updating an install made before the sound card (one whose `service.env` names no `--card`) on a PipeWire desktop moves the engine to the Anyway Route card: it says so, keeps the old `service.env` as `service.env.bak`, and keeps your patch (its routes and sends, and the names of its outputs and inputs: the card starts with as many as the sound device had, or two of each). To stay on the sound device, update with `--card device` at the end of the line as above. Without PipeWire an update changes no card. More: [the virtual card](../virtual-card.md).

## If you have more than one network

Anyway Route picks the network by itself: a wired one first. To choose, add the interface's name (as `ip -br addr` lists it) to the `ANYWAY_ROUTE_ARGS` line of `~/.config/anyway-route/service.env`, keeping what is there, then restart it. For example, a line that reads `ANYWAY_ROUTE_ARGS=--card virtual` becomes:

```
ANYWAY_ROUTE_ARGS=--card virtual --interface eth1
```

then `systemctl --user restart anyway-route`.

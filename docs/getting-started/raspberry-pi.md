# Install on a Raspberry Pi

For a Raspberry Pi 4 or 5. The Pi becomes a player you can route audio to, and it serves the routing page to your network.

## You need

- A Raspberry Pi 4 or 5, its power supply, and a microSD card (16 GB or more).
- An Ethernet cable from the Pi to your audio network's switch.
- A way to hear it, if it should play: a USB audio interface, or HDMI audio. (The Pi 5 has no headphone jack; the Pi 4's jack works but sounds poor.) A Pi that only routes and serves the page needs none.
- Another computer, to prepare the card with **Raspberry Pi Imager** (free, from raspberrypi.com/software).

## 1. Prepare the card

1. Open Raspberry Pi Imager.
2. **Device**: your Pi. **Operating system**: *Raspberry Pi OS (64-bit)*. It must be the 64-bit one. (*Raspberry Pi OS Lite (64-bit)* also works, if you will only use the Pi over the network.)
3. **Storage**: the microSD card.
4. When asked whether to apply custom settings, choose **Edit settings** and set:
   - a **hostname**, for example `studio-pi`. You will open the routing page by this name;
   - a **username and password** (remember them);
   - on the **Services** tab, **Enable SSH** with password authentication, if you want to set it up from another computer.
5. Write the card, put it in the Pi, plug in the Ethernet cable and the audio interface, then the power.

## 2. Open a terminal on the Pi

- With a screen and keyboard on the Pi: log in, then open **Terminal** from the menu.
- Or from another computer (Mac, Linux, or Windows' PowerShell), type, with your Pi's hostname (add `yourname@` before it if your username there differs):

  ```
  ssh studio-pi.local
  ```

  Answer `yes` the first time, then type your password.

## 3. Install Anyway Route

**With apt** (Raspberry Pi OS 64-bit, desktop or Lite): copy these lines into the terminal, one after another, and press Enter after each. `sudo` asks for your password.

```
sudo install -d -m 0755 /etc/apt/keyrings
curl -fsSL https://anyway-audio.github.io/apt/anyway-archive-keyring.gpg | sudo tee /etc/apt/keyrings/anyway-archive-keyring.gpg >/dev/null
printf 'Types: deb\nURIs: https://anyway-audio.github.io/apt\nSuites: stable\nComponents: main\nSigned-By: /etc/apt/keyrings/anyway-archive-keyring.gpg\n' | sudo tee /etc/apt/sources.list.d/anyway.sources
sudo apt update
sudo apt install anyway-route
```

To check the key first: `gpg --show-keys /etc/apt/keyrings/anyway-archive-keyring.gpg` shows the fingerprint `E013 795F 7B52 6971 474A  F4A6 93A2 C6F3 F159 C694` (`gpg` prints it without the spaces).

It installs Anyway Route as a package and starts it as your service, from boot. Updates come with `sudo apt update && sudo apt upgrade`. Its routing page's address: `journalctl --user -u anyway-route -o cat | grep 'web:'` (if that shows nothing yet, wait a few seconds; or open `http://<this computer's name>.local:8080/`, which the install printed). It uses the Pi's default sound device and does not add the Anyway Route sound card of the desktop Raspberry Pi OS; for that card, use the install line below instead. (`--card null`, which the install line sets on Lite, is one line in `~/.config/anyway-route/service.env`: `ANYWAY_ROUTE_ARGS=--card null`, then `systemctl --user restart anyway-route`.) Use one of the two, not both: to switch, first remove the one you have. Then go on at step 4.

**Or with the install line:** copy this line into the terminal and press Enter:

```
curl -fsSL https://raw.githubusercontent.com/Anyway-Audio/anyway-route/main/scripts/install.sh | sh
```

It downloads Anyway Route, checks it, installs it and starts it. On the way it asks for **your password once**: that is `sudo`, giving Anyway Route the right to use the network ports that keep audio in time (it says why before asking).

At the end it prints where the routing page is, for example:

```
The routing page, in a browser on a phone or computer on this network:
  http://192.0.2.10:8080/   (by address: always works)
  http://studio-pi.local:8080/   (by name)
  http://anyway.local:8080/   (by name: whichever Anyway Route engine holds it)
```

**Write down or bookmark the first address** (yours will have other numbers). The names are easier, but some phones, ChromeOS, and Chrome with *Use secure DNS* turned on cannot open them; the address always works.

Anyway Route now starts by itself whenever the Pi starts. You can close the terminal.

**Its sound card.** On *Raspberry Pi OS Lite* the installer sets the engine to `--card null`: no sound card, so the Pi receives, sends and serves the page and plays nothing (no messages about a missing sound device). To play on a USB interface or HDMI, run the install line again with `--card device` at its end, then the command it prints (`systemctl --user restart anyway-route`):

```
curl -fsSL https://raw.githubusercontent.com/Anyway-Audio/anyway-route/main/scripts/install.sh | sh -s -- --card device
```

On the desktop *Raspberry Pi OS*, whose sound runs on PipeWire, it gets the Anyway Route sound card, as on a Linux desktop ([Linux: the Anyway Route sound card](linux.md#the-anyway-route-sound-card)). An update of a Pi installed before the sound card changes no card when PipeWire is not running.

**A box nobody logs in to.** In a rack, say: with the apt package, `sudo anyway-route headless` makes it run from the Pi's start, starts a frozen Pi again, and spares the SD card; `--undo` takes it back. With Ubuntu Server a file on the card does all of it, the install too: [A headless box](../service.md#a-headless-box).

## 4. Check it is running

On a phone or computer on the same network, open the address it printed (`http://192.0.2.10:8080/` in the example), or `http://studio-pi.local:8080/` (your Pi's hostname). You should see the routing page, with your Pi's name on it.

If the page does not open, see [Troubleshooting](first-route.md#troubleshooting).

Next: [Your first route](first-route.md).

## Update or remove

- **Update:** apt: `sudo apt update && sudo apt upgrade`. Install line: run it again. It stops nothing: an engine that runs goes on, and the update says what to type to change over; its sound stops for a few seconds then. `anyway-route status` says it again.
- **See what it is doing:** `journalctl --user -u anyway-route -e`
- **Stop it / start it:** `systemctl --user stop anyway-route` / `systemctl --user start anyway-route`
- **Remove it (apt):** `sudo apt remove anyway-route`
- **Remove it (install line):**

  ```
  curl -fsSL https://raw.githubusercontent.com/Anyway-Audio/anyway-route/main/scripts/install.sh | sh -s -- --uninstall
  ```

  Your routing is kept in `~/.config/anyway-route` in case you install it again.

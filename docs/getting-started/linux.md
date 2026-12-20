# Install on a Linux computer

For a desktop or laptop with Ubuntu 22.04 or later, Debian 12 or later, or a current Fedora, on a 64-bit Intel, AMD or ARM processor. Anyway Route runs as your user and plays through your normal sound output.

## You need

- The computer connected to your audio network **by an Ethernet cable**. (On Wi-Fi it can receive and serve the page, but it will not send.)
- Speakers or headphones on the computer.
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

At the end it prints where the routing page is, for example:

```
The routing page, in a browser on a phone or computer on this network:
  http://192.0.2.10:8080/   (by address: always works)
  http://my-laptop.local:8080/   (by name)
  http://anyway.local:8080/   (by name: whichever Anyway Route engine holds it)
```

**Write down or bookmark the first address** (yours will have other numbers). The names are easier, but some phones, ChromeOS, and Chrome with *Use secure DNS* turned on cannot open them; the address always works.

Anyway Route now starts by itself when the computer starts, even before you log in.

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

## If you have more than one network

Anyway Route picks the network by itself: a wired one first. To choose, put the interface's name (as `ip -br addr` lists it) in a settings file, then restart it:

```
mkdir -p ~/.config/anyway-route
echo 'ANYWAY_ROUTE_ARGS=--interface eth1' > ~/.config/anyway-route/service.env
systemctl --user restart anyway-route
```

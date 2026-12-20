# Install on a Mac

For a Mac with Apple silicon (M1 or later). Anyway Route runs as your user while you are logged in, and plays through your Mac's sound output.

## You need

- The Mac connected to your audio network **by an Ethernet cable** (a USB or Thunderbolt Ethernet adapter is fine). On Wi-Fi it can receive and serve the page, but it will not send.
- Speakers or headphones on the Mac.

## 1. Install Anyway Route

**If you use [Homebrew](https://brew.sh)**, in Terminal:

```
brew install anyway-audio/tap/anyway-route
brew services start anyway-route
```

It starts now and at each login. Its routing page's address: `grep 'web:' "$(brew --prefix)/var/log/anyway-route.log"`. Then go on at step 2. (Use one way of installing, not both.)

**Otherwise**, open **Terminal** (in Applications, Utilities), copy this line into it and press Return:

```
curl -fsSL https://raw.githubusercontent.com/Anyway-Audio/anyway-route/main/scripts/install.sh | sh
```

It downloads Anyway Route, checks it, installs it in your home folder and starts it. It does not ask for your password.

At the end it prints where the routing page is, for example:

```
The routing page, in a browser on a phone or computer on this network:
  http://192.0.2.10:8080/   (by address: always works)
  http://My-Mac.local:8080/   (by name)
  http://anyway.local:8080/   (by name: whichever Anyway Route engine holds it)
```

**Write down or bookmark the first address** (yours will have other numbers). The names are easier, but some phones, ChromeOS, and Chrome with *Use secure DNS* turned on cannot open them; the address always works.

Anyway Route now starts by itself each time you log in.

## 2. Allow it on the network

macOS may ask once:

- **"anyway-route" would like to find and connect to devices on your local network**: click **Allow**.
- **Do you want the application "anyway-route" to accept incoming network connections?** (only if the macOS firewall is on): click **Allow**.

If you missed it: System Settings, **Privacy & Security**, **Local Network**, and turn on *anyway-route*.

## 3. Check it is running

Open the first address (the one with numbers) in Safari or any browser. You should see the routing page, with this Mac's name on it.

If the page does not open, see [Troubleshooting](first-route.md#troubleshooting).

Next: [Your first route](first-route.md).

## The Anyway Card: a sound card for any program

The installer package also installs the **Anyway Card**, a sound device every program on the Mac can play to and record from. Run the engine with `--card virtual` (or choose the virtual card on the routing page) and set the number of outputs and inputs there: what a program plays to "Anyway Card" can then be sent to the network, and what the engine receives can be recorded from it. Without it the Mac plays through its sound output and sends from its sound input, as above. More in [the virtual card](../virtual-card.md#macos-the-anyway-card).

## About the "not signed" warning

The program is not yet signed by Apple. Installed with the line above it runs without a warning. If you download it by hand from the releases page instead, macOS refuses to open it; the line above is the way to install it for now.

## Update or remove

- **Update:** run the install line of step 1 again (Homebrew: `brew upgrade anyway-route`, then `brew services restart anyway-route`).
- **See what it is doing:** `tail -n 40 ~/Library/Logs/anyway-route/output.log`
- **Restart it:** `launchctl kickstart -k gui/$(id -u)/audio.anyway.route`
- **Stop it until the next login:** `launchctl bootout gui/$(id -u)/audio.anyway.route`
- **Remove it:**

  ```
  curl -fsSL https://raw.githubusercontent.com/Anyway-Audio/anyway-route/main/scripts/install.sh | sh -s -- --uninstall
  ```

  Homebrew: `brew services stop anyway-route && brew uninstall anyway-route`.

  Your routing is kept in `~/Library/Application Support/Anyway Route` in case you install it again.

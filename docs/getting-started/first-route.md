# Your first route

You have Anyway Route running on at least one computer ([Getting started](README.md)). Now: open the routing page, see what is on the network, make a route and hear it.

## 1. Have something to listen to

Anyway Route plays **AES67** streams. Any of these will do:

- **A Dante device** (an AVIO adapter, a stage box, a console) with AES67 turned on. In **Dante Controller**:
  1. Open the device (double-click it), go to the **AES67 Config** tab, set **AES67 Mode** to **Enabled**, and reboot the device when asked.
  2. In the **Routing** view, choose **Device**, **Create Multicast Flow**, select the device, tick **AES67 Flow**, tick the channels to send, and click **Create**.

  The device now announces an AES67 stream on the network. Play something into it.

  The page has the same steps: click the device's name, under **Receive steps**. A step says "Done" once an Anyway Route computer has seen it: the device, its flow's announcement, its route playing. AES67 mode and the restart say "Not visible from here": no computer but Dante Controller can see them. On some devices the tab is called **RTP Config**.
- **Another computer running Anyway Route with `--card virtual`.** Each one sends what programs play to its virtual card (the card's inputs 1 and 2) as a stream named after the computer, once it is wired and has a clock. Without a virtual card nothing is sent until you make a send: a microphone is never sent unasked.
- **Any other AES67 device** that announces its streams (SAP).

## 2. Open the routing page

On any phone, tablet or computer on the same network, open the address your install printed, the one with numbers, for example:

```
http://192.0.2.10:8080/
```

`http://anyway.local:8080/` and the computer's name (`http://studio-pi.local:8080/`) also work in many browsers, but not all (see [Troubleshooting](#troubleshooting)). Any Anyway Route computer's page shows the whole network.

You should see a grid, the **Routing** matrix:

- along the top, under **Receive**, every **Anyway Route computer** by its name, with its outputs (its speakers or audio interface) as columns. A computer with no sound device, a Raspberry Pi with no audio interface say, has one column marked "—": it can be seen, but nothing can play on it;
- down the side, under **Send**, every device that sends: your Dante device's AES67 flow, listed under the device's name with one row per channel, and each Anyway Route computer with its own send (one that sends nothing says "no sends"; which inputs a send carries is picked in the computer's device view, opened by its name). A Dante device with no AES67 flow yet is not there: it is listed under the grid, under **Dante** (click its name for what to do in Dante Controller to hear it; **Add** is for sending sound to it).

Click any computer's name to open it: its sends, its clock, its health. A phone or a narrow window shows the same as lists: each computer's outputs, then everything that sends.

The streams can take up to a minute to appear: devices announce them every 30 seconds or so.

## 3. Make a route

Each row is a channel that is sent; each column is an output that can play it. Click the square where a channel of your Dante device's stream meets an output of the computer you want to hear it on. Do the same for the second channel and the second output, for stereo.

The square turns solid when the computer is playing it. A red square or outline means it is routed but not playing well; hold the pointer over it to see why.

On a phone, each computer's outputs are listed with a picker beside each: pick your Dante device's channel 1 for the first output and channel 2 for the second.

## 4. Hear it

Within a second or two you hear the stream on that computer's speakers or audio interface. That is the whole loop: a stream found, a route made, the audio playing.

Now try:

- **Restart** that computer. When it is back, it plays the same stream again by itself, with no page open.
- **Unplug** the sender's network cable for a few seconds and plug it back in. The route comes back by itself.
- **Click the square again** (on a phone, pick "—") to remove the route.

## Troubleshooting

**The page does not open.**

- **Use the address with numbers**, not a name. "This site can't be reached", `DNS_PROBE_FINISHED_NXDOMAIN` or "server not found" on `anyway.local` or a computer's `.local` name means this browser does not look up local names: ChromeOS, some Android phones, some Windows setups, Chrome or Edge with **Use secure DNS** turned on (Settings, Privacy and security, Security), and a browser installed as a Flatpak (Chrome from Fedora's Flatpak, say, whose sandbox does not reach the computer's multicast DNS) cannot. The address works everywhere.
- **Finding the address:** the install printed it. Later: on Linux and the Raspberry Pi, `journalctl --user -u anyway-route -o cat | grep 'web:'`; on a Mac, `grep 'web:' ~/Library/Logs/anyway-route/output.log`; or your router's list of connected devices (the computer's name, then its IP address), followed by `:8080`.
- The page is served only to your local network: a phone on mobile data, or on a guest Wi-Fi, cannot open it.
- Check that Anyway Route is running: Linux and Raspberry Pi `systemctl --user status anyway-route`; Mac `launchctl print gui/$(id -u)/audio.anyway.route | grep state`.
- Fedora: the install opens the firewall for you. With another firewall, open TCP 8080 and 65000-65001, and UDP 319-320, 5004, 5353 and 9875, and let IGMP in (with ufw: `sudo ufw allow in proto igmp from any to 224.0.0.0/4`).

**My Dante device's stream is not listed.**

- If the device is listed under **Dante**, below the grid, and not in it, Anyway Route sees it but it sends no AES67 stream yet: do step 1 for it.
- AES67 must be **enabled** on the device and the device rebooted, and an **AES67 multicast flow** created (step 1). An ordinary Dante flow is not AES67.
- The computer running Anyway Route must be on the same network (the same VLAN) as the device.

**It is routed but I hear nothing.**

- Check the computer's own volume and output. Anyway Route plays on the system's default output; choose another with `--device` (see below).
- The page shows why for a route that does not play: hold the pointer over the square, or open the alerts.
- On Linux and the Raspberry Pi, the install asks for your password to give Anyway Route the right to keep time (PTP). If you skipped it, run the install again.

**A stream plays for about 70 seconds, stops, and comes back half a minute later, over and over** (the log says "stopped receiving after 72 s ... 0 lost", then "missing for 30 s: joining again"). The network's switch stops sending the stream because this computer never answers its "who still wants this stream?" questions (IGMP): a firewall drops them. On Fedora and other firewalld systems, run `sudo firewall-cmd --add-protocol=igmp && sudo firewall-cmd --permanent --add-protocol=igmp` (the install does this, but a rule added only for the running firewall is gone after a restart). With ufw (Ubuntu, Debian), run `sudo ufw allow in proto igmp from any to 224.0.0.0/4`: opening the ports does not let IGMP in. With another firewall, let IGMP (IP protocol 2) in. The same cause hides streams announced after the engine started (a send added on another engine is not found until this one restarts). At start the log says what firewalld drops, with the lines to run (`firewall: ...`); with ufw it says whether IGMP is let in when it may read ufw's rules, and otherwise that it cannot tell; with bare nftables it looks only when run as root. PTP (319-320/udp) dropped too makes this computer lead the clock when it should follow another.

**It picked the wrong network, or the wrong sound output.** Give it options:

- Linux and Raspberry Pi: put them in `~/.config/anyway-route/service.env`, for example `ANYWAY_ROUTE_ARGS=--interface eth0 --device "USB Audio"`, then `systemctl --user restart anyway-route`.
- Mac: see [docs/service.md](../service.md), "launchd".
- `~/.local/bin/anyway-route devices` lists the sound outputs and inputs by name.

Still stuck? Open an issue at [github.com/Anyway-Audio/anyway-route/issues](https://github.com/Anyway-Audio/anyway-route/issues) with what you did and what the page and log say.

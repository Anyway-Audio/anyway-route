# The virtual sound card

With `anyway-route run --card virtual` the engine's outputs and inputs are a sound card of its
own, which every program on the machine sees: programs record what the engine plays from its
outputs, and play into its inputs what the engine sends. A person sets how many of each (0 to
64) in the device view of the routing page or over AES70 (AddPort, DeletePort); the patch keeps
them in its `[card]` table ([patch-file.md](patch-file.md)). `--card null` is the same card
heard by nothing, for a machine with no sound at all; `--card device` (the default) uses the
machine's sound device instead.

`scripts/install.sh` chooses the card on Linux: `--card virtual` where PipeWire is the user's
sound server, `--card null` where it is not. So do the packages `anyway-route-desktop` (.rpm and
.deb, the program built with `pipewire`) for the person who installs them with sudo, keeping a
`--card` already in `service.env`; the plain packages `anyway-route` write none (the sound
device). See [getting-started/linux.md](getting-started/linux.md),
[packaging/rpm.md](packaging/rpm.md) and [packaging/apt.md](packaging/apt.md).

## Linux: PipeWire

Built with the feature `pipewire` (the release's `-pipewire` archives). The card is two
PipeWire nodes, named in the sound settings for which way the sound goes (`node.description`,
and `node.nick` the same; here for an engine named "studio"):

| Node | PipeWire | In the sound settings | Channels |
|---|---|---|---|
| `anyway_route.outputs` | `Audio/Source` | an input, "Anyway Route (studio): from network": programs record what the engine plays | the card's outputs |
| `anyway_route.inputs` | `Audio/Sink` | an output, "Anyway Route (studio): to network": programs play to it, the engine sends it | the card's inputs |

- **Never the default by itself.** Both nodes have `priority.session` and `priority.driver`
  -2, below every ordinary device (ALSA's are in the thousands; a sink that sets none, such
  as an AirPlay or null sink, has 0 in WirePlumber 0.5 and -1 in WirePlumber 0.4).
  WirePlumber picks a default it was not told by that priority, and between equal ones takes
  the older node: at 0, a card made before such a sink was picked over it (and at -1, the
  card's priority until this release, so it was on WirePlumber 0.4). So the card is the default output or input only when a person
  chooses it (WirePlumber ranks a chosen node above every priority, and keeps choosing it
  while it is there), or when it is the only one there is. WirePlumber also remembers the
  outputs and inputs a person chose before, and when the chosen one is gone it goes back to
  the last of those that is there, whatever its priority: a card once chosen can come back
  that way, until another output is chosen in its place. (`node.dont-fallback` does not help
  here: WirePlumber reads it only when it links a stream.) Checked on a private PipeWire
  1.6.12 with WirePlumber 0.5.19 and on PipeWire 0.3.65 with WirePlumber 0.4.13 (Debian 12)
  by `scripts/test-pipewire-card.sh` (in CI, the "Linux (pipewire)" and "Linux (pipewire,
  Debian 12)" jobs): with an ordinary sink and source there, the card comes and the defaults stay;
  with the card there first, an ordinary sink and source come and become the defaults; the
  card chosen by hand becomes the default, and the ordinary ones chosen back do too.

- **Unity gain, both ways.** Both nodes are at 100 % (1.0, 0 dB) each time they are made, as
  a sound card's digital path is: what a program plays into "to network" is sent as it is,
  and "from network" records what came in as it came. They carry `state.restore-props =
  false`, the node property WirePlumber 0.5 reads (`node/state-stream.lua`) to neither give a
  node the volume it remembers for it or its default one, nor remember a new one; PipeWire's
  own volume for a new node is 1.0. Before this, WirePlumber gave the "to network" sink the
  volume it had remembered for it (keyed `Audio/Sink:media.name:anyway-route` in its
  `stream-properties` state): on one laptop 40 % (-23.88 dB), and a -20 dBFS tone was sent at
  -43.88 dBFS. A person may still turn either node down in the sound settings (or with
  `wpctl set-volume`); it stays there while the node is there, and is at 100 % again when the
  node is made again (the engine restarted, a count changed, PipeWire restarted). Setting the
  volume from the engine once the node is in the graph does not do instead: WirePlumber sets
  its remembered one after that. No WirePlumber rule is needed or shipped. WirePlumber 0.4
  (Debian 12) does not read that property (its `restore-stream.lua` compares it with Lua's
  `false`, and properties are strings): for it the nodes also say `device.routes = 1`, which
  its volume store passes over (it keeps only device nodes with no routes, whose volumes
  nothing else keeps); WirePlumber 0.5's store passes them over the same way, as
  `state.restore-props = false` already has it do, and PipeWire does not read it. Checked by
  `scripts/test-pipewire-card.sh` on PipeWire 1.6.12 with WirePlumber 0.5.19 and on PipeWire
  0.3.65 with WirePlumber 0.4.13, whose WirePlumber is made to remember 40 % for both nodes
  (in each version's own store): both are at 1.0; one
  turned to 0.5 stays at 0.5, and is at 1.0 when made again. (Checked are the nodes'
  `channelVolumes` and `softVolumes`, not a level on the wire.) The nodes also say
  `session.suspend-timeout-seconds = 0` (never suspended when idle: they always process, and
  WirePlumber 0.4.13 crashed suspending a node taken away within 5 s of going idle, seen in
  that test with a test sink).
- **Format.** 32-bit float at 48 kHz, asking for a cycle of 256 frames (asked, not forced).
  Two channels are front left and right, one is mono, more are AUX0, AUX1 and so on.
  PipeWire converts to and from the rate of the graph.
- **Clock.** Neither node drives the graph: they follow its driver (the machine's sound card,
  or PipeWire's own timer). The engine plays the network's streams into the outputs at their
  own times, as it does on a sound device, and stamps what programs play into the inputs with
  the time it arrived.
- **A direction with no channels has no node.** Changing a count takes that node away and
  makes it again with the new count; the programs using it are disconnected, and connect
  again as they do when a sound device is plugged in.
- **Not to the speakers by itself.** Until 0.1.0-beta.6 the card's first two outputs were also
  played to the default output. The machine's outputs are in the matrix now, beside the card
  ([The computer's sound outputs](#the-computers-sound-outputs)): what is routed to the card is for
  programs, what is routed to the Speakers is heard.
- **PipeWire stopping or restarting** is seen by the engine, which takes the card away and
  makes it again once PipeWire is back (it tries every few seconds; the history says so).
- **Needs** libpipewire 0.3.49 or later to run (every desktop that has PipeWire as its sound
  server does) and, to build, PipeWire's development files and libclang
  (Fedora: `pipewire-devel clang-devel`; Debian: `libpipewire-0.3-dev libclang-dev`):

  ```sh
  cargo build --release -p anyway-route-cli --features pipewire
  ```

  A build without the feature runs the null card for `--card virtual`, and says so.

The `-pipewire` archive is linked to `libpipewire-0.3.so.0` and does not start on a system
without it (Raspberry Pi OS Lite, a server). That is why it is a second archive and the plain
one stays as it was, and why the packages are two as well (`anyway-route-desktop` and
`anyway-route`: on Fedora and EL9 libpipewire's package would also bring the PipeWire daemon
to every server). With the library there and no PipeWire daemon running, the program runs:
`--card null` and `--card device` never connect to PipeWire, and `--card virtual` serves its
page and tries the card again every few seconds. It is built on Debian 12 (whose PipeWire headers are new enough; Ubuntu
22.04's are not) and checked to need no newer glibc than the plain one, 2.35.

**Not done yet.** The channels show no names (PipeWire names a stream's ports by their
positions). The graph runs at the pace of its driver, not of the network: the engine keeps
the streams to the network's clock against that pace as it does on a sound device, which has
been tried for minutes on a private PipeWire (a tone through a send and back, unchanged), not
for hours.

## macOS: the Anyway Card

On macOS `--card virtual` drives the **Anyway Card**, Anyway Stream's Core Audio HAL plug-in
(`Anyway.driver`, in `/Library/Audio/Plug-Ins/HAL/`), which every program on the Mac sees as
a sound device named "Anyway Card". There is one card, one implementation: the engine owns it
through Anyway Stream's card bridge (`anyway-card-bridge`, its `MacCard`), as `anyway card`
does, and so only one of the two can run it at a time.

- **What goes where.** The engine's outputs (what it receives, mixed) are written to the
  card's inputs: programs record them from "Anyway Card". What programs play to "Anyway Card"
  is the engine's inputs, which the sends take. 2 to 256 channels a side (the plug-in's
  limits): a side the patch gives fewer is sized 2, the rest silent.
- **Level.** Samples are 32-bit float end to end, unscaled: -20 dBFS played to the card is
  -20 dBFS on the send, and a stream received at -20 dBFS is recorded at -20 dBFS. They are
  kept within full scale (and a NaN made silence) on the way into the card.
- **Clock.** 48 kHz on the Mac's own clock: the engine steers nothing; the plug-in's clock
  (the layout's `CardClock`) runs at ratio 1, and the mixer and the sends convert between it
  and the streams' clocks, as they do for a sound device.
- **Timing.** A thread makes a pass every 2 ms; the outputs are written 10 ms past the card's
  input lead, the inputs read up to its output lag.
- **Installing.** The `.pkg` installs the driver (built from the Anyway Stream release whose
  card bridge the program is built on, so both share one shared-memory layout), removing a
  driver already there and a legacy `Paradiso.driver` first, and restarts Core Audio
  (`killall coreaudiod`), which interrupts every program's sound for a moment. Its
  `uninstall.sh` removes the driver too.
- **When it cannot be had.** A card not installed, taken by another program (an `anyway card`),
  or of another shared-memory layout (a driver built from another Stream release: the history
  says to reinstall the Anyway Route package) is said in the history, in those words, and
  tried again, as a missing sound device is. So is a resize the card refuses (asked again each
  second) and a card thread that stopped (the card is taken again at the next open).
- **Real time.** The pass thread takes no lock and allocates nothing; resizing the card and
  attaching it again after Core Audio restarts (tried every 100 ms) run on a second thread.

**Not done yet.** The device is named "Anyway Card", not after the engine; its channels show
no names.

## The computer's sound outputs

Beside its card the engine plays on the computer's own sound outputs: on Linux with PipeWire, on
macOS and on Windows. Each is a group of columns in the matrix, and a stream is routed to it as to
any other output. `--no-speakers` offers none of them, nor does the null card.

- **The Speakers** (outputs 257 and 258) are the output the computer uses. Somebody who picks
  another one in the system's sound settings moves them there, about a second later. **A device
  that is pulled out does not move them**, though the system then uses another: they are silent
  and red until it is back, or until a person presses "Use" with an output's name at the alert.
  While their device is away no change of the system's output ends that, as nobody can tell what
  brought it about, but for one: their sound card is there all the while, nothing was unplugged
  from it, and the system uses another output of that card (Linux: another profile, analog or HDMI,
  picked in the sound settings). They follow that. An output may stay listed as its plug is pulled
  out (HDMI): if PipeWire says that nothing is plugged in and the system turns to another, that
  counts as pulled out too. Where PipeWire doesn't know, the change is followed. *How a card tells of
  its plugs was read on one laptop and tried with made-up ones; pulling a cable out of a real
  computer was never tried.* After a start of the computer they are what it uses, once
  that has stood for a second. After a start of the engine alone they are what they were
  (`speakers.toml`, beside the patch file). Where the computer uses Route's own card, or none, they
  are silent, "no output chosen", until a person presses "Use" or chooses one in the system; but
  for the one they were before, if that is there.
- **Each other output** has its own columns by its system's name, with all its channels, from output
  513 on, 256 numbers each. It keeps its numbers for good: pulled out and back, renamed. At most 30
  are remembered, with 1,024 channels.
- **A spare.** The device is gone for 5 s or longer, and exactly one other has its name (another one
  of its make, or the same in another socket): that one plays in its place, "(spare)" stands after
  its name, and alert 38 says so. Not one that has columns of its own already, as two that were
  plugged in together do; nor any where two have the name. When the first one is back it has
  columns of its own and nothing moves; "Use the first one" at the alert routes everything there.
  Listed are those that are there or have something routed to them, and for a minute any that went.
- **Pulled out**, an output is silent and what is routed to it stays: nothing is played anywhere
  else. The stream is received on, so it sounds again as soon as the device is back. Alert 35 says
  which are away, 36 which could not be opened.
- **Back with fewer channels**: what is routed to the others is silent and red, and alert 35 says
  how many it has now.
- **Two devices with one ID** (cheap ones of one make) are shown as one, "(two with one ID)", in red,
  and can't be routed to: the system can't be told which is meant. With one of them pulled out the
  other works.
- **Open only while needed**: from the first route to 10 s after the last. At most 8 at once. Each is
  opened and closed on a thread of its own, so one that takes its time holds up no other.
- **In step?** Each output finds its own delay: two on one computer can be some milliseconds apart.
- **Never Route's own card**, nor on macOS an aggregate or multi-output device that has it inside.

**Linux.** The outputs are PipeWire's `Audio/Sink` nodes (`anyway_route.*` left out), known by their
`node.name`; their channels are read from `audio.channels` and `audio.position`, and one that says
neither is stereo. The engine makes one playback stream for each output it plays on:
`anyway_route.speakers` ("Anyway Route (studio): Speakers", stereo, its volume a person's) and
`anyway_route.out.2` and on (channel for channel, at unity gain each time it is made). Each names its
output in `target.object` and says `node.dont-fallback`, `node.dont-reconnect`, `node.dont-move`,
`node.linger` and `state.restore-target = false`, so that no session manager links it anywhere else.
Moved with `pw-metadata`, the move is taken back. Needs PipeWire 0.3.64 or later (the first with
`target.object`). `scripts/test-pipewire-card.sh` checks it on PipeWire 1.6.12 with WirePlumber
0.5.19 and on 0.3.65 with 0.4.13, on made-up devices: what is heard on each channel, every link made
(`pw-link -m`) while devices come, go, are chosen and streams are moved.

**macOS and Windows.** Through Anyway Stream's list of outputs, asked every 0.5 s (Windows: 2 s) on a
thread of its own. A device is opened by its ID, never as "the default", which both systems move by
themselves. **Compiled and checked there, not yet tried on a real Mac or Windows computer.**

## Windows

Only the seam: `system_card_openers` returns no card on Windows, and `--card virtual` runs
the null card there. A Windows card is a driver of its own, which this repository does not
hold.

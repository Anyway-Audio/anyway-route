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
  `state.restore-props = false` already has it do, and PipeWire does not read it. The speakers'
  capture side (below) carries `state.restore-props = false` too; it is a stream, which
  WirePlumber 0.4 gives its remembered volume all the same, so the engine watches that
  stream's volume and puts it back at 1.0 whenever it is not, on every version: a change a
  person makes to "Anyway Route (studio): network to speakers input" in the sound settings
  is undone at once (it is the card's own path to the speakers; how loud the speakers play
  is the playing side's volume, "network to speakers", which is a person's). Checked by
  `scripts/test-pipewire-card.sh` on PipeWire 1.6.12 with WirePlumber 0.5.19 and on PipeWire
  0.3.65 with WirePlumber 0.4.13, whose WirePlumber is made to remember 40 % for both nodes
  and the speakers' capture side (in each version's own store): all three are at 1.0; one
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
- **Also to the speakers.** By default the outputs are also played to a sound output of the
  machine, as the engine played on the sound device before the card: the engine loads
  PipeWire's loopback module (what `pw-loopback` loads) beside the outputs node, once that node
  is in the graph. Its capture side, `anyway_route.speakers.capture`, takes the card's first two
  outputs (its one, for a card of one) and only the card's node: it is never moved to another
  source, at first or when the node goes, so it cannot play a microphone. Its playing side,
  `anyway_route.speakers` ("Anyway Route (studio): network to speakers"), plays to:
  1. the default output, when it is not one of Route's own nodes (any node named
     `anyway_route.*`, such as the card's "to network" sink, `anyway_route.inputs`);
  2. else the output chosen before the card's sink was made the default (the latest default
     output that was not Route's own and is still there);
  3. else the real sink WirePlumber ranks highest (`priority.session`; the oldest of equals);
  4. else nowhere: with no sound output but the card's own, the stream is not made, and a
     line on standard error says so once.

  **It never plays to the card itself.** It used to follow the default output, so making the
  card's own "to network" sink the default output linked the outputs into the card's inputs:
  what the engine received was sent back to the network (a loop if a route brings it back),
  and nothing played on the speakers. The engine now watches PipeWire's registry and its
  `default` metadata from the outputs' thread, names the sink it picked in the stream's
  `target.object`, and loads the loopback again when the pick changes: the default output
  changes, or a sink comes or goes (a short gap in what the speakers play, only then).
  WirePlumber never links the stream anywhere else, not even for a moment: the stream says
  `node.dont-fallback` (WirePlumber 0.5 waits for its sink instead of falling back to the
  default output, which may be the card's sink; `node.linger` keeps it from destroying the
  stream meanwhile) and `node.dont-reconnect` (WirePlumber 0.4 has no `node.dont-fallback`,
  and linked the stream to the default output for under a millisecond once its sink went;
  with it WirePlumber destroys the stream instead, and the engine loads it again for its
  next pick). The playing side also says `state.restore-target = false` (WirePlumber does
  not give it a target it remembers). A line on standard error names each sink it plays to.
  **To hear it on another output, choose that one as the default output**: the stream follows.
  The sound settings cannot move this stream by itself: PipeWire's PulseAudio server refuses
  it for a stream that says `node.dont-reconnect` (tried with `pactl move-sink-input` on
  PipeWire 1.6.12; so in every release with this stream). For another output than the default,
  name it in PipeWire's own metadata: `pw-metadata <the stream's id> target.object <the
  output's node.name>`; the engine sees that and loads the stream again there, until
  that output goes or the default output changes. Moved into the card that way, the move is
  undone and the stream loaded afresh; and the stream says `node.dont-move`, as WirePlumber 0.5
  otherwise links a moved stream to the new output beside the old one and leaves that link when
  the move is undone. The card's other paths
  form no loop: neither of its nodes is linked by WirePlumber on its own (they are not
  connected with `AUTOCONNECT`), the capture side is held on the outputs, and nothing of the
  engine records the card's "to network" sink or its monitor.

  Its capture side is at unity gain as the card's nodes are
  (`state.restore-props = false`; on WirePlumber 0.4 put back by the engine); its playing side's volume is a person's, as any program's
  is: WirePlumber gives it its default for streams (100 % unless changed in its settings,
  `node.stream.default-playback-volume`) the first time and remembers what a person sets. The engine renders once and the loopback copies it, so the outputs
  are not played twice and programs recording them are not affected. It goes and comes with the
  outputs node (a count changed, PipeWire restarting), and is taken down first.
  `anyway-route run --no-speakers` (not saved: in `service.env` for the service) leaves it out;
  the start-up lines say which. Needs PipeWire 0.3.64 or later (the first with
  `target.object`); on an older one it is left out, and a line on standard error says so
  (as it does if the module cannot be loaded). The loopback is loaded in a PipeWire context
  of its own, with a connection of its own: in the engine's context it used the engine's
  connection and, when taken down, left two listeners on it in freed memory (PipeWire's
  module-loopback removes them only from a connection it made; read in its source, 0.3.65 to
  1.6), which the next error of that connection, or its closing, would have read. Checked on a private PipeWire 1.6 with
  WirePlumber 0.5: a tone played into the inputs, sent, received into the outputs, and
  recorded at the default sink at the same level (not doubled), left and right in place, for
  1, 2 and 4 outputs; with `--no-speakers` silence there; on stop no link to another source.
  And by `scripts/test-pipewire-card.sh` (PipeWire 1.6.12 with WirePlumber 0.5.19, and
  PipeWire 0.3.65 with WirePlumber 0.4.13; links read with `pw-link`, and watched with
  `pw-link -m` for links too brief to see): with the card's sink made the default output the
  stream stays on the sink before it; a new sink, and the one played to going, moves it to
  the new one; with no real sink it is not made; a move into the card is undone, one to
  another sink is followed, and a default output chosen after it wins; and at no moment does
  a link join two of the card's nodes but the outputs to the capture side. Without
  `node.dont-reconnect`, the watch sees WirePlumber 0.4 link the stream into the card's sink.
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
no names; the card's outputs are not also played to the speakers (Linux's `--no-speakers`
has no Mac counterpart yet).

## Windows

Only the seam: `system_card_openers` returns no card on Windows, and `--card virtual` runs
the null card there. A Windows card is a driver of its own, which this repository does not
hold.

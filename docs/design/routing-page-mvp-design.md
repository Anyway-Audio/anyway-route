# The routing page: a first controller for Anyway Route

Status: design, 2026-12-18. The first, smallest form of the controller app
(working name Limoncielo) named in this repository's README.

## Why

The owner wants to hear it work: music played by an app on one computer,
through that computer's Anyway sound card, coming out of the speakers of
any other computer on the network, and to choose which goes where from a
web page on a laptop or a phone. It is the first test of the three
projects together on real machines with real sound, and the first thing
anyone can use without a terminal.

Installed apps come later. This page is the first version of them, not a
throwaway.

## Goals

- Any computer running Anyway can be a source and a player: macOS, Linux,
  Windows, and the Raspberry Pis (Linux, ARM).
- A source is what apps play into that computer's Anyway sound card (the
  card's outputs, sent as an AES67 stream). An AES67 sender such as a Dante
  unit in AES67 mode is a source too.
- A player is an Anyway Route engine playing on that computer's speakers
  or headphones.
- One web page, opened from any engine's address in any current browser on
  a laptop or a phone, shows every source and every player on the network
  and lets the owner connect and disconnect them.
- Changes take effect at once and stay: the engine stores its patch, so a
  restart or a power cut brings the same routes back (already true of the
  engine).

## Non-goals (this version)

- Making a Dante device receive. Dante units do not speak AES70; their
  receive side stays with Dante's own controller.
- Starting or stopping a source from the page. A source is started on its
  own computer (approach 1 below); the page shows what is on the network.
- Single-channel patching, gain, mute, latency settings, more than stereo.
- Login or encryption. The engine's trust model stands: run it only on a
  network you trust (README, "Trust").
- Installed apps, app stores.

## Anti-goals (a failure even if it works)

- A route that shows as connected while nothing plays, with no sign of it.
  Every player always says which of these it is: playing, connected but no
  sound arriving (and why, from the engine's state), or silent.
- A page that only works on the machine that served it, or only in one
  browser.
- A computer's free-running clock winning the network over a better clock
  (a Dante grandmaster, a GPS-disciplined grandmaster).

## Clocks (decided with the owner)

Set up as the final product will be: one PTP domain for everything, and the
most accurate clock on the network is the grandmaster, chosen by PTP's own
best-master rule. On the bench that is domain 0, shared with the Dante
units (so a Dante unit's AES67 stream and the computers' cards are on one
clock with no special case).

- Every engine and every `anyway card` may serve, and each advertises its
  real clock quality (clockClass, clockAccuracy, offsetScaledLogVariance)
  with default priorities, so a better clock always wins and a
  free-running computer clock only leads when nothing better is there.
  Today the engine serves at priority1 and priority2 255, which yields to
  any clock however poor: that changes to default priorities with truthful
  quality.
- A GPS-disciplined grandmaster appliance, when present, wins by quality.
- Computers serve at priority1 250, so a Dante unit (249) and a
  disciplined grandmaster (128) lead them; among computers the stated
  quality decides, then the identity.
- Measured, not assumed (decided with the owner): a computer measures its
  own steadiness while it follows a better clock and announces it as
  offsetScaledLogVariance (IEEE 1588-2019 7.6.3); one that timestamps in
  hardware says so in its clockAccuracy. A clock that has never followed a
  better one announces "unknown", the only true value.
- The page shows each computer's clock: whether it leads or follows, the
  leader it follows, its measured offset and jitter, its steadiness, and
  hardware or software timestamping.
- Wi-Fi stays as ruled: a computer on Wi-Fi does not lead and sends
  packet-timed; wired computers use PTP with packet-timed fallback.

## Constraints

- Control is AES70, as everywhere in Anyway Route. The page is an AES70
  controller, built on `anyway-control-web` (the controller core in the
  browser, as WebAssembly) and talking to each engine over AES70 on a
  WebSocket (`anyway-control-net`, features `web` and `websocket`: one HTTP
  port serving the page's files and the WebSocket upgrade, to pages from
  the local network only).
- Whatever the page needs that the engine does not answer today is added
  to the engine's AES70 extension (docs/aes70.md) and marked Provisional
  there, as its other additions are.
- No new runtime dependency on a web framework or bundler; the existing
  demo page of `anyway-control-net` (virtual-amp) shows the pattern: plain
  HTML, CSS and one ES module beside the wasm.
- The page must work over plain HTTP on the local network (no TLS, so no
  secure-context-only browser features).

## Approaches

1. **Two programs per computer (chosen for this version).** On each
   computer, `anyway card` (Anyway Stream) sends what apps play into the
   card as a stream, and `anyway-route run` plays what the page connects to
   it. The page draws streams seen on the network as sources and engines as
   players; a wire is a subscription on the engine. Almost all of it exists
   today. Cost: two programs to start on each computer, and the page cannot
   start a source.
2. **One program per computer (chosen next, straight after).** The engine
   owns the sound card too: it sends the card's outputs and plays to the
   speakers, and the page can switch a computer's sending on and off. The
   cleanest result and where the apps will end up; it means moving the card
   hosting from Anyway Stream into the engine on three systems first.
3. **The card on both ends (dropped).** Received streams land on the card's
   inputs rather than the speakers: wrong for "hear it from the speakers".

The owner picked 1 now and 2 immediately after. Nothing built for 1 is
thrown away by 2: the page, the engine's web listener and the extension
methods stay; only the source side moves into the engine.

## The page (decided with the owner)

Layout "wires": sources in a column on the left, players in a column on the
right, a line from a source to each player it feeds. One source can feed
many players; a player plays one source.

```
  SOURCES                         PLAYERS
  [ Studio Mac  · card 1·2 ] ───→ [ Kitchen laptop · speakers   ● playing ]
                             └──→ [ Pi 1 · headphones           ● playing ]
  [ Desk PC     · card 1·2 ]      [ Desk PC · speakers          ○ silent  ]
  [ AVIO        · 1·2      ] ───→ [ Studio Mac · speakers  ! no sound: no PTP clock ]
```

Proposals the owner has seen and not changed (the builder keeps them unless
they break something):

- Connect by tapping a source and then a player; dragging also works where
  there is a mouse. Tapping a line asks before removing it.
- Sources and players are stereo pairs (channels 1 and 2).
- Each player shows its state in words and colour, and a level meter of
  what it is playing.
- The page is served by every engine; whichever engine's address is opened
  gives the whole network.

## What is built

1. **The engine serves the page and AES70 over WebSocket.** `anyway-route
   run` gains the web listener of `anyway-control-net` on its AES70 port's
   neighbour (or a `--web <port>` flag), serving the page's files.
2. **The engine announces itself** over DNS-SD with
   `anyway-control-discovery` (0.1.0-alpha.8), gate C-B-05, so engines find
   each other.
3. **The engine tells the page what is on the network** (extension
   additions, Provisional):
   - the streams it sees announced (name, origin, channels, format, the
     host that sends it), so the page can draw sources;
   - the other engines it has found by DNS-SD (name, AES70 WebSocket
     address), so a page opened from one engine can reach them all;
   - a player level (peak per channel over the last interval) for the
     meter.
4. **The page.** Built on `anyway-control-web`; one live mirror per engine;
   renders the wires view from the engines' states and the streams seen;
   connecting a source to a player sets that engine's subscription (the
   existing AddEndpoint / map / enable calls), replacing what it played.
5. **Sources on every system** (approach 1):
   - macOS: `anyway card` with the Anyway Card, already sending.
   - Linux: `anyway card` with the PipeWire card (`pipewire::PwCard`),
     never run on a bench: its first real run.
   - Windows: a Windows host for the new Windows card in
     `anyway-card-bridge` and `anyway card` on Windows. Does not exist yet:
     the largest single piece.
   - Pis: as Linux, on ARM. Raspberry Pi 5 has no headphone jack: its
     sound comes out over HDMI (the owner plugs in a screen with
     speakers). Music on a headless Pi as a source: any player app into the
     PipeWire card.
6. **Players on every system:** `anyway-route run` built and run on
   Windows and on the Pis for the first time (it runs on macOS and Linux).
7. **Clocks as the final design:** the serving priorities and truthful
   clock quality above, in the engine and in `anyway card`.
8. **A bench run with the owner:** music from an app on each computer, to
   every other computer's speakers in turn, on the bench network in domain
   0 with the Dante units present, noted in docs/hardware-test-results.md.

## Done when

The owner opens the page on a phone, connects music playing on one
computer to another computer's speakers and hears it, for every computer
as source and as player; disconnects it and hears it stop; restarts a
player's engine and hears the route come back by itself; and the page says
"no sound arriving" (with the engine's reason) whenever a connected route
is not playing.

## Calls made after the builder check (the owner can overturn)

- The engines' own input sends (a microphone or line input) appear on the
  page as sources too.
- The page is reached from the same subnet as the engines (the web
  listener's default "local subnets" filter); the bench and the owner's
  phone share one.
- The level meter needs an Anyway Stream addition (the player reports no
  level today): it comes in when that release is out; the page shows the
  engine's state words until then.

## Left to the builder

- The order of the pieces and how they are split into pull requests (the
  page and the engine's listener first is the obvious start: it can be
  tried against today's macOS and Linux engines while the Windows and Pi
  pieces are built).
- The exact AES70 shape of the extension additions, within docs/aes70.md's
  conventions.
- How the page lays out on narrow screens, colours, and wording, within
  the anti-goals above.
- How the page names a source and a player (computer name, card name,
  channels) from what the engines and announcements carry.

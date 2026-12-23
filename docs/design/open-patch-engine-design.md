# Anyway Route: open patch engine and controller, design

Written 2026-12-13 from conversations with the maintainer on 2026-12-12 and 13, and approved then.
It is the design the project is built from, kept as written; where the code has since gone
another way, the code and the other documents in `docs/` are right.
Name: Anyway Route (the maintainer, 2026-12-13; free on crates.io when checked, GitHub and trademarks unchecked).

## Intent and why

The maintainer, 2026-12-12: "I want to give people an open source tool to start moving toward pure
aes67 and away from audinate. No one likes using Dante but there is not good way to avoid it."

AES67 standardises how audio is carried and described. It does not say how a receiver is told
what to listen to, or that it must remember. Dante supplies that (subscriptions that live in
the device and survive anything) through a closed protocol and a free controller. Nothing open
gives the whole behaviour. This project supplies it: a subscription engine that runs in every
endpoint, a controller app that is the screen for it, and a written, testable definition of
the behaviour so that hardware from anyone could claim it.

The maintainer's picture of the product: "a subscription management engine like Dante Controller";
a local sound device is "an added bonus of the openness of AES67, allowing you to click in
the controller app and listen to a stream locally". Agreed reading: the engine is what gives
the controller something to route; the controller is what people see and download.

## Goals

- A person can see every stream and device on the network (Dante devices in AES67 mode
  included), and click to hear one on the machine the controller runs on.
- A person can patch between machines that run the engine, and the patch survives power loss,
  link loss, readdressing, a renamed device, and a failed unit replaced by a spare, with no
  controller running.
- Redundant streams (two network paths) are part of what a subscription is, from the start.
- Everything works on networks without multicast for discovery and control (the maintainer: "especially
  no multicast").
- Professional use: "things do break". Every failure has a named state, a defined sound, and a
  recovery that needs no person.
- The behaviour is written down and has a conformance test, so it can be built into hardware.
- Rust, platform-agnostic (macOS, Linux, Windows).

## Non-goals (now)

- Our own virtual sound card drivers. Agreed order: "1 then 2": first any sound device the
  machine already has (an interface, the built-in output, a free loopback device), own drivers
  later, system by system.
- Routing Dante devices. They appear as sources that can be heard and received from; pointing
  a Dante receiver at a stream still needs Dante Controller.
- NMOS IS-05 routing of other makers' devices (possible later; not designed here).
- Hardware, embedded targets, hardware timestamping.

## Anti-goals

- Reverse-engineered Dante control: legal risk, and it keeps people on Dante.
- A new wire protocol. Control is AES70; a new protocol would be one more island.
- Any claim that this replaces Dante in an installed venue. The pitch is: add open endpoints
  beside what you have.
- Running audio that depends on a controller, a server, discovery or DNS staying up.
- Silent failure, or silent change of what is patched.

## Approaches considered

1. Engine inside the Paradiso repository. Fastest start; but Paradiso stops being a pure AES67
   library and comes to depend on Primo Mobile, and the controller lives apart from its engine.
2. **A third project joining the two libraries (chosen by the maintainer, 2026-12-13).** A new
   repository holds the engine, the controller app and the specification. Paradiso stays the
   AES67 library, Primo Mobile the AES70 library. Costs a third repository and moving stream
   code out of Paradiso's command-line tool into its library first.
3. One app, no background engine. Simplest to install; the patch dies with the window, which
   breaks "the patch lives in the device". Dropped.

## What was decided, as decided

### Structure
- The engine is a library with two hosts: a background service for machines that are
  endpoints, and the controller app, which runs the same engine for click-to-listen.
- AES70 is the only way to control an engine, even on the same machine. (The designer's call, accepted
  with approach 2.)
- The stored patch is a readable text file, the same format the controller saves and loads.
  (The designer's call.)
- Resolution rules are pure logic tested by simulation with no network, as Paradiso's stream
  clock was. (The designer's call.)
- Primo Mobile's device crate is needed from crates.io; the maintainer will ask the Primo Mobile
  session to publish a new alpha. Until then, a git dependency.

### What a subscription is
A receiver stores, per subscription, in permanent storage:
- the stream's name (device name and stream name),
- the identity of the unit that last carried it,
- its last known description and address, per path,
- up to two paths (redundancy), each found and re-found separately,
- which of the receiver's channels it feeds.

### How it resolves (the maintainer: follow "both")

| Found on the network | Receiver does |
|---|---|
| Same name, same unit | Connects. |
| Same name, different unit (a spare), or one that cannot be told | Connects at once; flags "unit replaced" until a person accepts it. |
| Same unit, new name | Leaves it: silent, with an alert that names both (decided 2026-12-22: never a device that announces another name). |
| Another name at the stream's address, its own not announced | Silent, with the same alert. |
| Another sender at the stream's address, nothing announced | Not played for 35 s, with an alert: each session takes one sender's packets, by source address. |
| Two units claim the name | Stays with the unit it knew; flags the conflict. |
| Nothing | "Missing"; keeps looking for ever; tries the last address directly. |

A replacement whose format does not fit (channel count, sample rate, encoding) is reported as
"format mismatch" and not played.

### What is remembered about whose audio plays, on what it rests, and when it ends (2026-12-23)
Who is played is decided anew at every change by one table (`resolve/who.rs`), from what is
announced now and who is heard now. Everything else it uses is remembered, and each such fact has
an end. A new one comes with its line here.

| Fact | Rests on | Ends |
|---|---|---|
| This announcement replaced that one (one announcer: a newer session of a name, or a newer name at an address) | both, as they are announced now | drawn again from all that is announced at every announcement, withdrawal and time-out: nothing is kept |
| An announcement under another name is its own stream's too | both live at once, one origin and session, found two ways | with that announcement, or a new version of it that says something else |
| The unit known, in the patch, with `by` | never time: an announcement of its name (or the description's source filter) that gives the sending address, or a person who routed the stream while, or just before, that sender played; no other name at the address. It is known by its sending address wherever its stream moves | another name comes to the address; a person routes the entry; the entry is made for another stream |
| Who played last, in memory only | it played with its name announced there for 35 s, and no other name | as above; a restart. A new sender waits 35 s in its place, and a restart does not make it known |
| In dispute, in the patch: the entry fell silent because it could not be told who sends | the table's answer | it plays with no doubt: its announcement gives the sender, or the unit known before is back at the address it had, its session is announced there, and it has played for 35 s; a person routes it. Until then no sender is known, and a lone one waits, also after a restart, and has alert 24 while it plays |
| The announcements the sender may be of (origin and session) | each that gave its name to the address since it plays, where none gives the sender | a gap of 2 s; another sender; one gives the sender. A session joined anew does not end it |
| What plays is not cut for another name's announcement | it is the unit known, or its name was announced there for 35 s while it played | its first gap of 2 s; another sender; its announcement or device under another name |
| What plays is in doubt: alert 24 while it plays, where a unit is known, was in dispute, or another played before; with nothing known, until its name is announced there | no announcement gives the sender | one does; a person's word; it goes silent; it is left |
| Who has played, and since when (the 35 s) | its packets at one address | a gap of 2 s; another sender or address; a person routes the entry. Turning the entry off and on does not end it: announcements are heard meanwhile |
| A newcomer has been heard since | its packets, alone | 2 s without them; another beside or instead of it; it plays |
| A person's word (routed again) | the call | what played then stops playing, or, given in a silence, the first to play is taken by it; a later announcement at the address. It clears everything above, in the patch file too; it does not outweigh two names that are there now |
| The address a controller set stands | the call | its stream is announced there; another name has it; a person routes the entry; a restart |
| An entry goes by its SDP (`follow`) | how it was made | its name announced at that address, or by that session; the entry is made for another stream |

Nothing in doubt is written to the patch, and an engine started again is as silent as it was: it
knows less than before, never more.

The device that an announcement of the name gives comes first: while another plays under that
announcement, it is looked for once a second, and played as soon as it sends, also in the place of
one a person accepted. So a stranger that was first there never keeps the right one out.

Another device can still be heard in the name's place, because nothing on the network tells it
apart, when its own name is not announced; when its name is announced more than 35 s after it
began, and the announcement does not give the address it sends from; when it sends from the address
that a live announcement of the name gives; or when a device that is not announced by its own
address sends another of its streams there with no gap after the one that played.

### Redundancy
One subscription, up to two paths carrying identical packets (SMPTE ST 2022-7 style: the
receiver takes whichever copy of each packet arrives first). Losing one path is inaudible and
shows "one path down". Unverified: Dante devices are believed to send AES67 on the primary
network only, so a Dante source would have one path.

### Failure behaviour

| What breaks | Heard | State | Recovery |
|---|---|---|---|
| One of two paths | nothing | one path down | rejoins when it returns |
| The only path, or both | fade to silence, never noise | missing | keeps looking; fades in |
| Sender reboots | fade out, fade in | missing, then receiving | automatic |
| Network clock lost | keeps playing on its own clock | clock holdover | re-locks without a jump |
| A different clock takes over | short fade while re-locking | clock changed | automatic |
| Receiver loses power | | | patch restored from its own storage at start |
| Controller or DNS server gone | nothing | unchanged | running audio depends on neither |
| Spare with the wrong format | silence | format mismatch | waits for a person |
| Engine crashes | gap | | the system restarts it; patch restored |

Principles: running audio depends only on sender, receiver and the wire between them.
Nothing fails silently: every row leaves a line in the device's event history.

### Later, without changing what a subscription is
The whole patch as a file to save, compare and apply; a show lock (AES70 locks); authenticated
control; stable sender names and addresses across restarts (needed early in practice, listed
here because it is the sender's side); own sound card drivers.

## Constraints

- Paradiso today: send and receive live in the command-line tool (about 1,500 lines in
  main.rs plus audio.rs and card.rs); the library has the state machines (receiver, playout,
  clocks, discovery over SAP and DNS-SD/RTSP, stream clock). It cannot yet send or merge two
  paths. Receive can be timed by PTP or from the stream itself (Wi-Fi).
- Primo Mobile today: model, wire protocol and device side merged (main 89a6031, 505 tests,
  checked with AES70 Explorer); controller side (its plan 4) not started; no mDNS/DNS-SD
  announcement, UDP, WebSocket or TLS yet. Its generated model includes the media transport
  classes and types (OcaMediaStreamEndpoint, OcaMediaTransportSession and others); whether
  they carry this subscription as written is unread.
- the maintainer's standing rules: nothing pushed, published or merged without their say-so; public
  repositories carry no private network details; ask before every cargo publish.
- One heavy job at a time on the build machine.

## Order of work (each its own plan)

1. Paradiso: move send and receive from the command-line tool into the library, behaviour
   unchanged, so an engine can run them.
2. The engine: stored subscriptions, name-and-identity resolution, states and event history,
   AES70 control, one path. First usable result: a service on the Mac that keeps a
   subscription to a device's stream across restarts and replays it on a sound device.
3. Redundant paths: in Paradiso (send on two, merge two), then in the engine.
4. The controller app: needs Primo Mobile's controller side. GUI toolkit not decided
   (investigation recommended egui, Tauri 2 if phones matter); to be designed then.
5. The specification and conformance test, written alongside 2 and 3, published once they hold.

## Left to the builder

- Crate layout and names inside the new repository; file format of the stored patch (text,
  readable, versioned); where it is stored per system; how the service is installed per system.
- First step of piece 2: read AES70's connection-management part and Primo Mobile's generated
  media transport classes; use them as written where they carry a subscription, and add
  documented classes of our own in AES70's reserved space where they do not.
- What "identity of the unit" is on the wire (candidates: AES70 device serial/model, PTP clock
  identity, the stream description's origin line); it must survive readdressing and renaming.
- How names are looked up without multicast (DNS-SD over unicast DNS is what Paradiso has).
- Timings: how often to look for a missing stream, fade lengths (Paradiso fades 1 ms today).

## Calls made after the builder check (2026-12-13), for the maintainer to check

- **The engine sends as well as receives.** Piece 2 is split: 2a receive (first usable
  result above), 2b send (capture from a sound device, a stream whose name and address are
  the same after every restart, announced so it can be found again).
- **Before a controller exists,** a subscription is made by editing the patch file, and the
  AES70 face is exercised with AES70py and Primo Mobile's own tool as its controller side
  lands (another session has it in progress).
- **One machine, one engine.** The controller uses the machine's service when one is
  running and starts its own engine only when none is. Click-to-listen is a temporary
  subscription: not stored unless the person says keep.
- **What a unit is told by:** the device ID in its DNS-SD announcement (AES70 `aid=`, Dante's cmc
  `id=`), else its description's origin and session id. Not the PTP clock in the description: that
  names the grandmaster, which every unit shares. A box with neither ID that starts again with a
  new session id cannot be told, and is flagged.
- **Known unit gone and two new units claim its name:** silence and "conflict". Wrong audio
  in a show is worse than none.
- **Channels:** one engine drives one sound device in the first version. A receive channel
  takes one subscription; a second replaces it (as in Dante), never mixes. A stream at a
  sample rate other than the engine's is "format mismatch", not resampled.
- **Names on a network without multicast:** the first version reads DNS records that
  something else keeps (an administrator, or the network's DHCP server registering
  hostnames). Engines registering themselves by dynamic update is later. Until then,
  "survives readdressing with no person" holds there only if DNS is kept current.
- **Dependencies:** git dependencies on both libraries until new alphas are published.

## Audio without multicast (the maintainer, 2026-12-13: "every network engineer would love us if we could do this as an option")

Part of what a subscription is; built after the multicast path works. Between engines only.
- The subscription still lives only in the receiver. The receiver asks the sender, over
  AES70, to send it its own copy, and renews that request every few seconds (a lease). A
  sender stops a copy whose lease runs out, and remembers nothing across a restart.
- Either end restarting recovers by the receiver finding the sender and asking again.
- A receiver tries multicast first and asks for a copy if nothing arrives, or is told which
  to use. With redundancy, one copy per path.
- Each receiver costs the sender one more copy: for tens of receivers, not hundreds.
- Clock: without multicast there is no standard PTP, so such a receiver uses the stream's own
  clock (steady, not lined up with other devices) until Paradiso has unicast PTP, a later
  piece of its own.

## Settled since

- Paradiso's Wi-Fi receive is merged (main 13949fa); piece 1 starts from it.
- Primo Mobile: all three crates (model, ocp1, device) are needed; an alpha.2 is being
  published from its main by its own session.

- The project's name (and so the repository's).

## Carried to piece 2 from the review of piece 1 (2026-12-13)

Piece 1 is built on Paradiso branch sessions-in-library (b0bd00a, 5 commits on 13949fa, 171 tests):
`anyway_stream::receive_session::ReceiveSession`, `anyway_stream::send_session::SendSession`, crate `anyway-stream-audio`.
The engine's design must deal with what the reviewer found these types lack for a long-lived process:
- the receive thread treats every socket error as "try again": a lasting error spins it, and a dead thread is invisible (no is-running, no error channel);
- `lock().unwrap()` on the receiver's counters: one panic there poisons every later `stats()`;
- `Sent` cannot say a packet failed to leave; a socket whose address has gone fails for ever, silently;
- group membership and the choice of timing are fixed at start: no rejoin after an interface comes back, no move from stream-timed to PTP without a new session;
- `send_next` blocks: one thread per sender, each promoted to real time; every receive thread promotes itself;
- dropping a sender sleeps 40 ms (three withdrawals);
- the library's timing reasons carry the tool's words ("--stream-clock", "no PTP lock in 15 s");
- `SendSession::open` with an unlocked PTP service announces an all-zero grandmaster; `SendConfig.domain` can disagree with the service;
- two receive sessions on one PTP service is untested (read as correct);
- a ring reader left on a silent stream for about 24.8 hours replays stale audio when positions wrap (predates piece 1);
- Windows: sockets bind to any address, so two streams on one port would cross.

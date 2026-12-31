# NMOS

An engine started with `--nmos` is an AMWA NMOS node: it serves the IS-04 v1.3 Node API, the
IS-05 Connection API (v1.1 and v1.2), the IS-08 Channel Mapping API (v1.0) and the status of each
Receiver and Sender (IS-12, BCP-008), registers with an NMOS registry, and advertises itself
peer-to-peer while no registry is found. NMOS is **off unless `--nmos` is given**.

What is claimed, requirement by requirement, is in [conformance/nmos.md](conformance/nmos.md): our
own assessment, not a certificate. This page says what this version does and does not do, and the
rules it follows. The design is the coordination note "Anyway and NMOS: IS-04 and IS-05 design" (approved 2026-12-19).

## Running it

```
anyway-route run --interface en0 --nmos            # port 3212
anyway-route run --interface en0 --nmos 3300       # another port
```

| Flag | What it does |
|---|---|
| `--nmos [PORT]` | Serve the NMOS APIs on this port of the `--interface` address (3212 when no port is given). |
| `--nmos-registry IP:PORT` | Register with this registry, before any found by DNS-SD (priority 0). Repeatable. |
| `--nmos-allow PREFIX` | Let controllers and registries on this prefix (`a.b.c.d/len`) in, beyond loopback and the local subnets. Repeatable; each is said at start. |
| `--nmos-allow-origin ORIGIN` | Let the browser page of this origin use the APIs. `*` lets every page in: said at start, not for production. Repeatable. |
| `--nmos-dev` | Also use registries that announce a development priority (`pri` 100 and over). |
| `--no-announce` | No DNS-SD for NMOS either: only the registries given with `--nmos-registry` are used, and no peer-to-peer advertisement. |
| `--discovery sap` | The same for NMOS (nothing on multicast DNS at all). |

What NMOS does is said in the engine's history, each line starting `NMOS:`: the node's ID and
address, each registry found, skipped (and why), registered with, failed; the peer-to-peer
advertisement made and withdrawn.

## What is served

| Path | What |
|---|---|
| `/x-nmos/node/v1.3/` | The IS-04 v1.3 Node API: `self`, `devices`, `sources`, `flows`, `senders`, `receivers`, each by ID. `PUT /receivers/{id}/target` (deprecated) answers 501. |
| `/x-nmos/connection/v1.1/`, `/x-nmos/connection/v1.2/` | The IS-05 Connection API: each Sender and Receiver's `constraints`, `staged`, `active`, `transporttype`, a Sender's `transportfile`; `bulk`. Immediate and scheduled (relative, absolute) activations. See "Connection management" below. |
| `/x-nmos/channelmapping/v1.0/` | The IS-08 Channel Mapping API: `inputs`, `outputs`, `io`, `map/active`, `map/activations` (immediate, relative and absolute). See "Channel mapping" below. |
| `/x-nmos/ncp/v1.0` | The IS-12 control protocol (WebSocket): the status monitors. See "Status monitoring" below. |

Every path answers with or without a trailing slash. The answers are those of Anyway Control's
`anyway-control-nmos`, the NMOS model with no I/O.

## The resources

They are computed from the patch and the engine's states, every 250 ms and at each change; NMOS
keeps no copy of the patch of its own.

| IS-04 | Anyway Route |
|---|---|
| Node | The engine. Its ID is the device core's NMOS node ID of the engine's device ID (the `device-id` file beside the patch file): kept across restarts and upgrades. `href` and the API endpoint are the `--interface` address and the NMOS port. `clocks`: `clk0`, PTP while a grandmaster is known (its identity, locked, traceable when its clock class is 6), else internal; `clk1`, internal (the engine's own clock). `interfaces`: the `--interface` and the `--second-interface`, with their hardware addresses where the system shows them (Linux), else a stand-in, locally administered address made from the device ID (said at start). |
| Device | One, labelled with the engine's name. Its controls: IS-05, IS-08 (`urn:x-nmos:control:cm-ctrl/v1.0`) and IS-12 (`urn:x-nmos:control:ncp/v1.0`), and the AES70 endpoints (`urn:x-anyway:control:aes70-tcp`, and `urn:x-anyway:control:aes70-ws` while the device core's WebSocket listener runs). |
| Source, Flow, Sender | One each per send of L16 or L24 (a send of another encoding is left out). IDs from the send's uid: a rename or a format change keeps them. The Source's channels are named after the inputs they carry; its clock is `clk0`, or `clk1` with `--send-own-clock`. The Flow is raw audio, L24 or L16, at the send's rate. The Sender is `urn:x-nmos:transport:rtp.mcast`, bound to the first interface; `subscription.active` is the send's being enabled; `manifest_href` is its Connection API `transportfile`. |
| Receiver | One per output pair of the sound device ("Out 1-2", "Out 3-4", ...; an odd last output is a one-channel Receiver). It is whichever subscription holds the pair's first output, else the one holding its second (a mono subscription on an even output): `subscription.active` is that subscription's being enabled. Bound to each interface the engine has (a subscription may take a second path on the second interface). |

Tags: BCP-002-02 asset tags on the Node and the Device (manufacturer "Anyway Audio", product
"Anyway Route", instance ID the node ID, function "Audio endpoint"); BCP-002-01 group hints on
each send's Source, Flow and Sender (`<send name>:Audio`) and on each Receiver
(`Outputs:<label>`).

Versions: a resource keeps its `version` while it is unchanged, and takes the next TAI time
(strictly later than the one it had) when it changes; the changed resource is registered again.
A change made from the routing page or over AES70 shows within 250 ms.

## Status monitoring (IS-12, BCP-008-01 and BCP-008-02)

Each Receiver and each Sender has a monitor that any NMOS controller can read and subscribe to,
over a WebSocket at `ws://<address>:<port>/x-nmos/ncp/v1.0` (the Device lists it as
`urn:x-nmos:control:ncp/v1.0`). The statuses are read from the engine 4 times a second and at each
IS-05 activation. How they change with time (the reporting delay of 3 s, the counters, the messages)
is BCP-008's, in Anyway Control's `docs/design/nmos-is12.md`.

| Status | Healthy | Partially healthy | Unhealthy |
|---|---|---|---|
| Link | Every interface used is up: Linux says so, or packets come in on it | One of two is down; **or it cannot be told** (macOS and Windows, until packets come in) | Down, or its address has gone |
| Connection (Receiver) | Packets come, none lost or late in the last second, and the sound has not dropped out | One of the two paths brings nothing | No packets for half a second; packets lost or too late to play; not received at all, and why (another device is at its address, say) |
| Stream (Receiver) | It is a format the engine plays, and packets come | The playout jumps again and again; it plays from another device than the one it is known by; its sender does not send all the channels used here, and the others play; **or no packets, so it cannot be told** | A format the engine cannot play; its packets come, and nothing of them is played |
| Transmission (Sender) | Packets leave | | None leave, or the network refused some in the last second, and why |
| Essence (Sender) | The input gives audio | It gave too little in time; **or nothing is sent, so it cannot be told** | No input device, or too few inputs |
| Synchronisation | Locked to a PTP leader | The leader changed a moment ago; PTP is locked, but the stream is timed by its own packets; **or it cannot be told** | No lock, or it was lost |

- **What is not measured is never healthy.** NMOS has no value for "not known", so it reads
  partially healthy, with a message that starts "Not measured:". The one exception is
  BCP-008's own rule: for the reporting delay after it is turned on, the connection and the
  stream read healthy, whatever is known. Until a packet comes, the message beside it says
  "Just switched on: no packets yet".
- **A take is a new start, but not again and again.** After an activation the connection and the
  stream read healthy for the delay, then what is true, and the counters and messages are reset,
  as BCP-008 asks; also after one that changes nothing. While it is on, one that changes nothing
  of what is received or sent (groups, ports, sources, format), or that comes with no packet
  since the last new start, does so once in 30 s at most. Between, what is true stays shown and
  nothing is reset: a controller that repeats itself every few seconds would show a dead stream
  as healthy for good. Off for less than a second counts as on. Turned off for longer and on
  again, it is always a new start: it reads inactive, which everybody watching sees, then healthy
  for the delay. Each turn is a line in the history, with the address it came from.
- **What is old is not shown.** If the engine's passes stop for 2 s, or the count of a send that
  should be sending stands still for 2 s, or the node itself stops looking, every status it
  touches reads "Not measured". When the engine stops, the sessions are closed.
- **On macOS and Windows the link is not read yet.** A Receiver that packets come in on reads up. An
  idle one reads "Not measured", with its overall status still inactive. A Sender that is on reads
  partially healthy, link and overall, for as long as it is on, unless the engine is locked to a
  PTP leader (its packets show that the interface hears). An interface whose address has gone
  reads down everywhere.
- Synchronisation is **not used** for a stream whose SDP names no PTP clock, for a send on the
  engine's own clock, and while this engine is the PTP leader.
- **A sound card that stands still is seen after 2 s.** If packets keep coming and nothing of them
  is played for that long (5 s for a stream that has just begun), the stream reads unhealthy until
  it is played again; the connection stays healthy, since the packets come.
- **One held over the engine's limit reads inactive**, as IS-05 says of it (below): it is on in the
  patch and does not run.
- **Silence is not looked for**: a Sender with an input that is silent is healthy.
- Lost and late packets, and packets the network refused, are counted from the last activation or
  reset.
- A controller may change how a monitor reports (`statusReportingDelay`,
  `autoResetCountersAndMessages`, `ResetCountersAndMessages`), as it may make a connection: an
  NMOS peer has an operator's rights. The change holds until the engine stops, and the delay is at
  most 10 s. What a controller changes or resets is a line in the history, with its address and
  what the monitor said (one line of a sort for an address, the next after 10 s, 1 min, 10 min and
  then an hour; a reset never waits more than a minute). It may **not** set a user label (401):
  over AES70 that needs an administrator too.
  **Accepted for now**: the AMWA testing tool's suite IS-12-01 sets user labels, so against the
  engine it gives 26 Fail (98 Pass, 13 Could Not Test, 11 Test Disabled, 3 Not Applicable, of
  151; `nmos-testing` commit `017b7d8`, 2026-12-23). Two of the tests set a label; the other 24
  fail only after them, and by themselves none does (docs/hardware-test-results.md).
  The suites of the monitors themselves have
  no Fail (BCP-008-01-01: 98 Pass, 4 Manual; BCP-008-02-01: 94 Pass, 7 Manual).
- What waits for controllers that do not read is at most 4 MiB for one and 12 MiB for all: the one
  with the most is closed first. A session closed or refused is a line in the history. An answer
  holds 256 KiB; a command past it is told to be sent again in a message of its own.
- At most 16 sessions, 4 from one address (when all are taken, a new address gets the place of the
  oldest session of the address with the most). The last 2 are for this computer. So 14 addresses
  with one session each do keep every other address out. Sessions do not take the places of the
  other APIs' requests.

## Registration and discovery

- **Registries** are those given with `--nmos-registry` (tried first, before a found one of
  the same priority) and those found by multicast DNS (`_nmos-register._tcp`), on the engine's
  own multicast DNS responder (the one its AES70 announcements use: every IPv4 interface that
  can multicast), so one responder runs; on loopback, which that one leaves out, on one of
  NMOS's own on the `--interface` only. A registry is used if its TXT
  records offer v1.3 over HTTP with no authorization, with a priority below 100 (unless
  `--nmos-dev`); the others are said once and skipped. At most 16 found are held.
- **Unicast DNS-SD is not done yet**: `--dns-server` and `--dns-domain` are not used to find
  registries. Give a plant's registry with `--nmos-registry`.
- **Registration** follows IS-04 "Behaviour: Registration" (Anyway Control's
  `registration::Registrar`): the Node, then Devices, Sources, Flows, Senders, Receivers; a
  heartbeat every 5 s; failover to the next registry with a heartbeat first; a backoff of 1 s
  doubling to 64 s (with jitter) once every registry has failed, until one has taken everything.
  A registry that still holds the node at another API version (409) has it unregistered there
  first, at the version it names, and then registered again. Each call is given up after the
  heartbeat interval. On stop, the node unregisters, children first, within 2 s: once stopping,
  each call is given up after 0.4 s (a call in flight too), and what is not deleted in time the
  registry's garbage collection removes when the heartbeats stop.
- **Refused by the registry**: an entry it answers with a 4xx is not sent again until it changes.
  Controllers of that registry do not see it (or see it as it was before the change), so it is an
  alert on the page, under the network, while it lasts: "NMOS: the registry 192.0.2.5:8010 refuses
  2 of 9 entries: send Stage left, receiver Out 1-2 (400). Controllers there do not see them. The
  registry's own log says why." The history names each entry once in the same way. When the node or
  the device is refused, it says "refuses this engine", and nothing of what is below it.
  After a failover to a registry that still held the engine, the alert stays and says which one is
  in use now. A registry that forgets the engine at every heartbeat is said once, then counted in
  the history every 10 minutes.
- **Peer-to-peer**: while no registry holds the node, it advertises `_nmos-node._tcp` (on the
  same responder) with `api_proto`, `api_ver`, `api_auth` and the six `ver_` records; withdrawn
  once registered, and at stop.

## Connection management (IS-05)

An activation is one edit of the patch, all of it or none (saved, one line in the history as made
over NMOS by its peer); an activation that changes nothing saves nothing, and starts the stream again (below). A change made from the
page or over AES70 shows in `/active` within 250 ms; what a controller staged is left as it was.
Times are TAI read from the system clock.

**Receivers** (an output pair each):

- Activated with a **transport file** (an SDP, at most 4096 bytes): the subscription that holds
  only this pair is pointed at the SDP's stream, channel 1 to the pair's first output and 2 to
  its second (a one-channel stream: the first output only); if none holds only this pair, a new
  subscription is made, which takes the pair's outputs from any other.
- The first leg's `multicast_ip`, `destination_port` and `source_ip`, where they differ from the
  SDP, are written into it (its `c=`, `m=` port and `a=source-filter` lines only; an SDP of two
  streams is not rewritten).
- **The second leg** (with `--second-interface`) is the subscription's second path: the stream is
  received on both and played as one (SMPTE ST 2022-7). A transport file that sends one stream
  twice (`a=group:DUP`) turns it on; a controller can turn it on itself with `rtp_enabled` and
  `multicast_ip`. Turned on with nothing that says where it is, it is refused (400); so is the
  first leg turned off alone, which the engine does not do. An engine on one interface has one
  leg, and takes the first of such a file. The leg's address belongs to its stream: when a
  Receiver goes to another stream, by a file with one leg or by a `sender_id`, the second leg is
  that stream's own or off, never the one before's. A transport file is the whole description:
  with one that has no second stream, the second leg is where its parameters say, or refused.
  Measured (2026-12-22, a stream sent twice over
  two pairs of virtual interfaces): with either network down for 5 s nothing is lost or heard in
  the captured audio, while on one leg the same cut is silence. Turning the leg on or off or moving it joins
  the whole stream again: a short break, as below.
- **An address given stands.** The groups, ports and source filters a controller gives are what
  is joined, on both legs, also when the stream is announced (SAP, RAVENNA) at others, until the
  announcement says the same or the subscription is changed another way. The group and port
  decide that: once the stream is announced there, the Receiver follows its sender again, also
  when it moves. A source filter given stands by itself, until the same one is announced. This is not kept over a
  restart: the engine then follows the stream by its name again, as any subscription, and
  `/active` shows it. `/active` shows the addresses that are joined.
- **A source filter that changes in an announcement does not break a playing stream**, on any
  subscription: the filter joined is kept. Once the stream has been silent for 2 s it is joined
  with the filter announced, at most once in 2 s. With two legs, nothing is joined for a filter
  while one of them plays: a leg that is down is joined again when a sender that is announced for it
  is heard there with the same packets as the leg that plays, and `/active` then names that sender;
  a filter that a controller set stands. A filter a
  controller changes is joined at once.
- **What a lost leg can't tell.** On a leg that is down, of a stream routed without a filter, any sender
  with exactly the packets of the leg that plays is taken for its own, announced or not. That takes a
  relay, or a host that copies the stream.
- **A second leg is opened for its own stream only.** It is joined once its sender is heard and
  sends the first leg's packets (SMPTE ST 2022-7: the same RTP packets); until then it is closed
  and the first plays alone. `/active` shows the leg as on in both cases, since that is what was
  asked for; whether it plays is in the subscription's state (flag 256, second path down) and in
  the history ("path 2 down", "path 2 back").
- **What is played there.** With a transport file or a `sender_id`, the stream it names: when
  another name is announced at its address, the Receiver is silent and an alert says so. An
  address given alone is played whoever sends there, one sender until that one falls silent;
  which device it is cannot be checked. The patch file keeps which of the two it is, over
  restarts of the engine.
- A group the engine does not join (the control blocks 224.0.0.0/24 and 224.0.1.0/24, SAP's)
  or port 0, 319, 320 or 9875 is refused when staged (400).
- With no transport file, the subscription's own SDP is used. With no
  subscription and no transport file, a Receiver can be **parked** (the parameters are kept and
  shown, nothing is received). **Enabled** with transport parameters only (IS-05 lets a
  controller connect so), the engine looks for the stream's transport file, since only an SDP
  gives its format:
  1. With a `sender_id`, while the node is registered: the Sender is read from the registry's
     Query API (`/x-nmos/query/v1.3/senders/{id}`) and its `manifest_href` fetched. The Query
     API is looked for at each `_nmos-query._tcp` found by DNS-SD on the registry's host, then at
     the registry's own address (many registries serve every API on one port). Both requests
     together are given at most 2 s; the core's lock is not held meanwhile (the NMOS node's is,
     so other NMOS requests wait). The file is used only if its stream is at the
     `multicast_ip`, `destination_port` and `source_ip` given (those not null or `auto`): if it
     is elsewhere, the `sender_id` and the parameters disagree, and the file is not used for a
     stream at another address. A `destination_port` of 5004 with no `multicast_ip` and no
     `source_ip` is what a Receiver with nothing held shows (and so stages), so it is not
     taken as asked for: a controller that gives only a `sender_id` gets the Sender on its port.
     The `manifest_href` must be `http://` with an IP address (no name is looked up), nothing
     in it but a path, and not a loopback, link-local, multicast or unspecified address
     (loopback only when the registry is on loopback too).
  2. Else the stream discovery holds (SAP, RAVENNA: the first stream of each announcement) at
     the `multicast_ip` given, and at the `destination_port` and `source_ip` where given (a
     stream with no source filter is from its origin's address); the newest sighting is taken.
  3. If neither has one: **500**, "no transport file was given and none was found for
     `group:port`", with what each step found, and nothing changes. IS-05 gives 500 for a
     failure not caused by the request's schema or the constraints. No format is ever assumed
     (an assumed L24/48 kHz/2 channels would play noise from any other stream).

  The file found is used as a file given, the parameters given written into it as above; it is
  what `/active` shows. A Receiver already receiving, activated with a `sender_id` and no
  transport file staged (IS-05 keeps a staged file until it is set to null), asks the registry
  too, so it moves to that Sender's stream. The staged leg's addresses that are the held
  stream's (staging starts as a copy of `/active`) are not taken as asked for, so a `sender_id`
  alone is enough. If the registry has no file that fits, the subscription's own SDP is used,
  as before.
- `master_enable` false disables the subscription, keeping its map (a held SDP is not checked
  again: a Receiver can always be turned off); if it also feeds other outputs, this pair's
  outputs are taken from it instead. Parked with a transport file and nothing held, a disabled
  subscription with no outputs keeps the file for the next activation.
- **The same activation again** joins the stream again, a short break, said in the history: at
  most once in 30 s. **This departs from IS-05**, which says that an activation must be applied
  again each time, whether or not anything changed ("Re-Activating Senders & Receivers"). It is
  on purpose: each one breaks the stream (the figures are below), and a controller that repeats
  itself would keep it broken. While the stream plays, only the first of a run of repeats
  less than 30 s apart does it; while it does not play, one in 30 s at most, so that it has time
  to come up. Only a repeat of what is received or sent now is held back: set to A, B and A again
  at once, it ends at A, and a Receiver that followed its sender elsewhere goes back to the
  address given. One held back is answered 200 all the same (the parameters are the active ones),
  and the first of a run is said in the history. It is an activation all the same: IS-04's
  `version` rises and `activation_time` is its time, whether or not the stream was joined again.
  How long the break is, measured in 0.1.0-beta.8 between two engines on loopback, on the stream's own clock, ten
  times each: 180 to 190 ms of silence for a Receiver, 71 to 81 ms for a Sender.
  A Sender's is the same: its send is opened again on the same session and group. **The bound is
  for repeats only.** A request that changes something is always carried out, so a peer that may
  use the API and changes the port every second breaks the stream every second; it could as well
  turn it off.
- **One held over the engine's limit** (`--profile small` on a patch with more than it runs;
  [aes70.md](aes70.md), alert 30) is not active: `/active` says `master_enable` false, and IS-04
  `active` false, though the patch has it on. An activation that would have it run is answered
  423 with the limit, and changes nothing. A Sender's is the same. So is a channel map (IS-08) that
  would have more run, or take more memory for received audio than there is; in `/map/active` a
  stream held over the limit stays where the patch routes it, though it is silent, so that a map
  read and written back changes nothing.
- IS-04's `subscription.sender_id` is the `sender_id` IS-05 set, while it is active and nothing
  else has changed the subscription since.

**Senders** (a send each):

- `master_enable` enables and disables the send; `rtp_enabled` false is refused (the one leg is
  not turned off alone).
- `destination_ip` and `destination_port` send it to another multicast group and port: one a
  send can use (multicast, outside 224.0.0.0/24, 224.0.1.0/24 and SAP's groups; not port 0, 319,
  320, 9875) that no other send uses; others are refused at staging (400). Unicast is refused:
  the Sender is `rtp.mcast`.
  The Sender's `/constraints` list `destination_ip` as a multicast group (a `pattern`), so a
  controller sees the same rule before it patches.
- `source_port` is shown as the destination port and is **not** what the stream is sent from:
  the system picks that port, and the engine does not read it yet. A value given is ignored.
- The `transportfile` is the send's SDP while it is sending; 404 while it is not (disabled, no
  clock yet). An activation that reopens the send answers only once the send has opened again
  (at most 0.5 s), as IS-05 asks of an immediate activation, so the transport file read right
  after it is the new one; a scheduled activation waits the same way. IS-05 lets an
  unconfigured Sender answer 404 (and a disabled one, if it keeps a transport file only while
  transmitting), and IS-04 lets `manifest_href` answer 404 while the Sender is not active. Anyway Stream's
  description catalogue (`describe_server`, 0.1.0-beta.5) changes nothing here: it holds only
  what a send announces, from the moment it opens, so it has nothing to serve either until the
  send opens. A description made up before then would be wrong: its clock reference (the
  grandmaster's identity) and its media clock offset are only known once the send opens.

## Channel mapping (IS-08)

The patch, channel by channel, for a controller that routes single channels where IS-05 connects
a pair. It is the same patch: nothing is kept beside it.

| IS-08 | The engine |
|---|---|
| Output `out-1`, `out-3`, ... | A pair of the sound device's outputs, the one of a Receiver. Takes any stream's channels, or nothing. |
| Output `send-<uid>` | A send: each of its channels carries one of the sound device's inputs, never nothing. Its `sourceid` is the send's IS-04 Source. |
| Input `stream-<uuid>` | A stream the engine receives: one device's (the origin and the session number of its description, and its session name). Its `parent` is the first Receiver that plays it. Two devices that send one name are two Inputs, each named with its device: "Stage (Desk A)", or its address when the device is not found by DNS-SD. |
| Input `card` | The sound device's inputs. They go to sends only. |

- **An activation is one edit of the patch**, all of it or none: saved once, with a line in the
  history for the change and one for each output, as made over NMOS by its peer. What it asks for
  that is there already is left alone.
- **What it does not name stays as it is.** A click on the page turns a subscription on with all
  its routes; a map does not, since that would start outputs it does not name. A stream whose
  subscription is off gets a subscription of its own for the outputs named.
- **A bound for each address**, shared with IS-05: see "How many changes one address may make".
  A map over it is refused whole, and not joined with the next, since a controller would then be
  told that a map took effect when another took its place.
- On a pinned engine (`--pinned`) every change over NMOS is answered 423, over IS-05 too. That
  holds for a scheduled one, and for one that is only staged: the pin lasts as long as the engine
  runs, and nothing that waits outlives that.
- To play a stream, connect a Receiver to it over IS-05; its channels are then an Input, and any
  output can take any of them.
- A stream no output plays any more leaves the patch, as on the page. It stays listed as an Input,
  so that a controller can route it again: the last 32, until the engine stops.
- **After a restart** every stream that has a route, also one turned off, is the Input it was, with
  the same ID, so a map a controller saved still fits. An Input with no route left is forgotten:
  connect a Receiver to its stream over IS-05 and it is back, with the same ID. The ID is made from
  the engine's device ID and what makes the stream that device's. A stream whose new name a person
  took, or whose device has a new address, is another Input, and so is another device that takes its name
  over: a map saved before is then refused (400), and never plays another device. When only the
  session number is new (its device was started again, say), or a route made by name got its first
  description, the ID is new too and `/io` lists that one, but the old one still stands for the
  stream, until the engine stops.
- **Routing a stream again by a map counts as routing it again on the page.** A stream that is
  silent because its sender gave it another name (alert 23) plays again when a map takes it off its
  outputs and puts it back, if the sender's address and session are the ones it had. With another
  session or another sender it stays silent, so no other device is played.
- A subscription turned off plays nothing and is shown so.
- A scheduled activation locks its Outputs (423) until it is made or deleted; at most 64 wait. It
  is checked again when it is due: if it no longer fits (a stream gone, an output removed),
  nothing of it is made, and the history says so. Waiting activations are lost when the engine
  stops. The time is the system clock's, and the change is made at that time, not at that sample.
- The history says when a channel map is scheduled, for which outputs and when, when it is
  deleted, and when it is made or fails, with who scheduled it and when. Times in these lines are
  UTC; the page shows them as the reader's own. A scheduled map past the 5 a minute from one
  address has only its changes in the history, and a line if it fails. Scheduled changes over
  IS-05 have the same lines; those of one bulk request share theirs.
- A scheduled change is made whatever was changed on the page meanwhile. The history names what it
  wrote over: "output 3 (Out 3): ..., was ...", or "inputs 2, 1, was 1, 2" for a send whose inputs
  a channel map changed.
- A changed map, whoever changed it, gives the Device a new `version`, and the Source of each send
  whose inputs changed.

## How many changes one address may make

For IS-05 and IS-08 together, with N the engine's Senders and Receivers:

| | From one address |
|---|---|
| At once | 4 x N changes, at least 64: every Sender and Receiver connected and mapped, twice |
| After that | 20 a second |
| Within 10 minutes | 10 x N changes, at least 600; then it is held to 2 a second, until it made fewer than half of that in 10 minutes |

- **What counts**: each activation, immediate or scheduled (when it is asked for): one for a
  `PATCH` of `/staged`, one for each entry of a bulk request, one for a channel map, whatever it
  holds. Staging alone, cancelling and reading do not count.
- **One too many is answered 503** with `Retry-After` in seconds; the whole request, before
  anything is changed. A bulk request with more entries than fit at once is answered 400: waiting
  does not help, ask in parts.
- **64 addresses** have a bound of their own; while all of them go on, the others share one more
  of the same size. An address that has been quiet long enough gives its place to a new one.
- **In the history**: once a minute that an address is refused, once that it is held, and once
  that it is no more. Of the changes themselves 5 a minute from one address have their lines, and
  the rest are counted in one line.
- **Each change is one save.** A 200 says that the change is on the disk; one that cannot be saved
  is not made, and is answered 500. So changes do not share a save, and the bounds above are those
  of the saves too. The entries of a bulk request are saved one by one as well: were they saved
  together and that save failed, all of them would be heard already, and none could be answered
  truly.

## System parameters (IS-09)

At start the engine looks for a System API by multicast DNS (`_nmos-system._tcp`) and reads its
`global` resource once; if none answers it tries the next, then all again after 1 s, doubling to
64 s. Nothing proves who runs a System API found this way, so **nothing it says changes what a
person has set**:

| It says | The engine |
|---|---|
| `is04.heartbeat_interval` | uses it for its heartbeats to the registry, as given (1 to 1000 s). Above 60 s an alert says that a registry may drop the engine in between; once one has, the engine sends a heartbeat every 5 s again. No call to a registry is waited for longer than 5 s |
| `ptp.domain_number` | shows an alert when it is not the engine's (`--ptp-domain`), naming both, and stays where it is |
| another system `id` than last time (kept in `nmos-system` beside the patch file) | shows an alert that names the new and the old system, until the engine is started again; routes and sends stay as they are |
| `ptp.announce_receipt_timeout`, `syslog`, `syslogv2` | nothing |

With `--no-announce` or `--discovery sap` none is looked for.

## The listener's rules

- **Peers**: loopback and the local subnets (the rule of the AES70 and metrics listeners), and
  the prefixes given to `--nmos-allow`. Any other peer's connection is closed unanswered.
- **Host**: an IP literal, `localhost`, the computer's name, or one of the computer's own
  `.local` names; any other is 403 (against DNS rebinding). The own `.local` names are the
  system's name for the computer (`<name>.local`), the name the engine's own mDNS answers for
  it (`<name>-mdns` under `.local`), and either as a responder renames it after a name
  conflict (with `-2`, `-3` and so on after it). Another computer's `.local` name is refused: any host of the network
  can answer for a `.local` name of its choosing. A `.local` name is served only on a
  connection that came in on a network address, never on loopback, and the computer's name
  is asked of the system again at most every 5 s, so a name changed while the engine runs
  is followed. A request with no `Host`, or with two, is 400. The NMOS APIs' own check
  (anyway-control-nmos, against a page of another site changing the node) is given the same
  Host and the request's `Content-Type`: a `PATCH` of `/staged` or a bulk `POST` that is not
  `application/json` is 415.
- **Origin and CORS**: a request with no `Origin` (a controller that is not a browser) is
  answered. A request from a browser page is answered only if its origin is listed with
  `--nmos-allow-origin` (then with `Access-Control-Allow-Origin`); from any other page it is 403,
  whatever its method, so a page cannot change the engine with a request that needs no
  preflight. `Origin: null` is let in only by `*`.
- **Bounds**: one request per connection; its head at most 8 KiB and its body at most 192 KiB
  (413), both within 5 s; at most 8 connections at once, 4 from one address (past that, a 503
  if the socket takes it at once, and closed); the answer written within 5 s; no chunked bodies
  (411). A head with a bare CR or LF in a line, a header name that is not a token, or a
  `Content-Length` that is not digits is 400. Refused requests are counted.

## Not done (plainly)

- **Dante output blocks** are no NMOS Senders.
- **No TLS** (BCP-003-01) and **no authorization** (IS-10, BCP-003-02): anyone who can reach the
  port from an allowed network can read the node and patch the engine over IS-05, as with AES70
  today. Registries that ask for HTTPS or authorization are skipped.
- **Registration is not authenticated** either way: a host that announces `_nmos-register._tcp`
  with a better priority receives the node's registration. In a plant, give the registry with
  `--nmos-registry`; on a small network, nothing protects it. The same holds for the transport
  file a Receiver given only parameters takes from the registry: the engine fetches the
  `http://` URL the registry gives as the Sender's `manifest_href` (one GET, at most 64 KiB,
  within the 2 s; an IP address on the network, not this computer's loopback or link-local
  addresses, IPv4-mapped ones included), and a `_nmos-query._tcp` on the registry's host is believed. While it fetches,
  the NMOS node's lock is held, so other NMOS requests and the registration's next heartbeat
  wait up to 2 s (well inside the registry's 12 s expiry).
- Not yet: unicast DNS-SD, BCP-004-01 receiver capabilities; the
  routing page as an NMOS controller; the `sender_id` kept in
  the patch file (it is kept while the engine runs); a transport file for a send that is not
  sending.
- Times are the system clock on the PTP timescale (UTC and the leap seconds, 37 s today), not the
  engine's PTP time. The leap seconds come from the kernel or the system's list on Linux; on
  Windows, and mostly on macOS, they are built in.

## Tested

- Unit tests: every resource, every list and every registration body against the AMWA IS-04
  v1.3.3 JSON schemas, and every Connection API answer against the IS-05 v1.1.2 and v1.2.0
  schemas (`crates/anyway-route-core/tests/amwa-schemas`); activations of Receivers (SDP,
  parameters, parking, two legs, refusals) and Senders (enable, destination, refusals) applied
  to the patch as one edit; scheduled activations; a change from elsewhere shown in `/active`; versions; IDs across
  restarts and renames; the listener's rules; registration in order, heartbeats, a change
  registered alone, unregistration children first, a registry that does not answer; peer-to-peer
  advertisement and its withdrawal, and registries found, skipped and used, over multicast DNS on
  loopback.
- AMWA `nmos-testing` (commit `017b7d8`), run on one machine in a network namespace holding only
  loopback, so nothing reached any network; multicast DNS-SD on loopback; the engine headless
  with `--nmos-allow-origin '*'` (the tool sends `Origin: null` with every request and checks the
  CORS headers: with the default, listed-origins policy it refuses to start, as designed).
  Results are in [hardware-test-results.md](hardware-test-results.md).
- Against a real registry (2026-12-20): Sony's open-source `nmos-cpp` registry and two engines
  in one network namespace with no route out (loopback and one dummy interface), so nothing
  was announced on any network. Registration of every resource, heartbeats over 11 minutes,
  unregistration at stop, registering again after the registry restarted, the registry found
  by DNS-SD with no `--nmos-registry`, and an IS-05 connection between the two engines made
  from what the registry's Query API listed; `nmos-testing` again with a sending send. Results
  in [hardware-test-results.md](hardware-test-results.md).

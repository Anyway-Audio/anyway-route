# NMOS

An engine started with `--nmos` is an AMWA NMOS node: it serves the IS-04 v1.3 Node API, the
IS-05 Connection API (v1.1 and v1.2) and the status of each Receiver and Sender (IS-12,
BCP-008), registers with an NMOS registry, and advertises itself peer-to-peer while no registry
is found. NMOS is **off unless `--nmos` is given**.

What this version does and does not do, and the rules it follows. The design is the
coordination note "Anyway and NMOS: IS-04 and IS-05 design" (approved 2026-12-19).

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
| `/x-nmos/ncp/v1.0` | The IS-12 control protocol (WebSocket): the status monitors. See "Status monitoring" below. |

Every path answers with or without a trailing slash. The answers are those of Anyway Control's
`anyway-control-nmos`, the NMOS model with no I/O.

## The resources

They are computed from the patch and the engine's states, every 250 ms and at each change; NMOS
keeps no copy of the patch of its own.

| IS-04 | Anyway Route |
|---|---|
| Node | The engine. Its ID is the device core's NMOS node ID of the engine's device ID (the `device-id` file beside the patch file): kept across restarts and upgrades. `href` and the API endpoint are the `--interface` address and the NMOS port. `clocks`: `clk0`, PTP while a grandmaster is known (its identity, locked, traceable when its clock class is 6), else internal; `clk1`, internal (the engine's own clock). `interfaces`: the `--interface` and the `--second-interface`, with their hardware addresses where the system shows them (Linux), else a stand-in, locally administered address made from the device ID (said at start). |
| Device | One, labelled with the engine's name. Its controls: IS-05 and IS-12 (`urn:x-nmos:control:ncp/v1.0`), and the AES70 endpoints (`urn:x-anyway:control:aes70-tcp`, and `urn:x-anyway:control:aes70-ws` while the device core's WebSocket listener runs). |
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
| Connection (Receiver) | Packets come, none lost or late in the last second, and the sound has not dropped out | One of the two paths brings nothing | No packets for half a second; packets lost or too late to play; not received at all, and why |
| Stream (Receiver) | It plays as described | The playout jumps again and again; **or no packets, so it cannot be told** | A format the engine cannot play |
| Transmission (Sender) | Packets leave | | None leave, or the network refused some in the last second, and why |
| Essence (Sender) | The input gives audio | It gave too little in time; **or nothing is sent, so it cannot be told** | No input device, or too few inputs |
| Synchronisation | Locked to a PTP leader | The leader changed a moment ago; PTP is locked, but the stream is timed by its own packets; **or it cannot be told** | No lock, or it was lost |

- **What is not measured is never healthy.** NMOS has no value for "not known", so it reads
  partially healthy, with a message that starts "Not measured:". The one exception is
  BCP-008's own rule: for the reporting delay after it is turned on, the connection and the
  stream read healthy, whatever is known. Until a packet comes, the message beside it says
  "Just switched on: no packets yet".
- **A dead stream cannot be kept healthy by activating it again.** An activation that changes
  nothing of what is received (groups, ports, sources, format) gives no new delay and resets
  nothing; one that does gives a new delay
  only if a packet has come since the last. Turned off for a second or more and on again, it is a
  new start, as BCP-008 asks: it reads inactive, which everybody watching sees, then healthy for
  the delay. Each turn is a line in the history, with the address it came from.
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
  151; `nmos-testing` commit `017b7d8`, 2026-12-22), all from that one refusal: an engine changed
  to take labels, for one run, gave 118 Pass and 0 Fail. The suites of the monitors themselves have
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
  doubling to 64 s (with jitter) once every registry has failed. Each call is given up after the
  heartbeat interval. On stop, the node unregisters, children first, within 2 s: once stopping,
  each call is given up after 0.4 s (a call in flight too), and what is not deleted in time the
  registry's garbage collection removes when the heartbeats stop.
- **Peer-to-peer**: while no registry holds the node, it advertises `_nmos-node._tcp` (on the
  same responder) with `api_proto`, `api_ver`, `api_auth` and the six `ver_` records; withdrawn
  once registered, and at stop.

## Connection management (IS-05)

An activation is one edit of the patch, all of it or none (saved, one line in the history as made
over NMOS by its peer); an activation that changes nothing saves nothing. A change made from the
page or over AES70 shows in `/active` within 250 ms; what a controller staged is left as it was.
Times are TAI read from the system clock.

**Receivers** (an output pair each):

- Activated with a **transport file** (an SDP, at most 4096 bytes): the subscription that holds
  only this pair is pointed at the SDP's stream, channel 1 to the pair's first output and 2 to
  its second (a one-channel stream: the first output only); if none holds only this pair, a new
  subscription is made, which takes the pair's outputs from any other.
- The first leg's `multicast_ip`, `destination_port` and `source_ip`, where they differ from the
  SDP, are written into it (its `c=`, `m=` port and `a=source-filter` lines only; an SDP of two
  streams is not rewritten); the second leg (the `--second-interface`) is shown, not applied yet.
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

## The listener's rules

- **Peers**: loopback and the local subnets (the rule of the AES70 and metrics listeners), and
  the prefixes given to `--nmos-allow`. Any other peer's connection is closed unanswered.
- **Host**: an IP literal, `localhost`, a `.local` name or the computer's name; any other is 403
  (against DNS rebinding).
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
- Not yet: unicast DNS-SD, IS-09, BCP-004-01 receiver capabilities, IS-08; the
  routing page as an NMOS controller; a Receiver's second leg applied; the `sender_id` kept in
  the patch file (it is kept while the engine runs); a transport file for a send that is not
  sending.
- Times are the system clock on the PTP timescale (UTC + 37 s), not the engine's PTP time.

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

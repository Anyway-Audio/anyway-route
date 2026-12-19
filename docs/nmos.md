# NMOS

An engine started with `--nmos` is an AMWA NMOS node: it serves the IS-04 v1.3 Node API,
registers with an NMOS registry, and advertises itself peer-to-peer while no registry is
found. NMOS is **off unless `--nmos` is given**.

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

What NMOS does is said in the engine's history, each line starting `NMOS:`: the node's ID and
address, each registry found, skipped (and why), registered with, failed; the peer-to-peer
advertisement made and withdrawn.

## What is served

| Path | What |
|---|---|
| `/x-nmos/node/v1.3/` | The IS-04 v1.3 Node API: `self`, `devices`, `sources`, `flows`, `senders`, `receivers`, each by ID. `PUT /receivers/{id}/target` (deprecated) answers 501. |
| `/x-nmos/connection/` | Present, with no Sender or Receiver on it yet: IS-05 comes in the next change. |

Every path answers with or without a trailing slash. The answers are those of Anyway Control's
`anyway-control-nmos`, the NMOS model with no I/O.

## The resources

They are computed from the patch and the engine's states, every 250 ms and at each change; NMOS
keeps no copy of the patch of its own.

| IS-04 | Anyway Route |
|---|---|
| Node | The engine. Its ID is the device core's NMOS node ID of the engine's device ID (the `device-id` file beside the patch file): kept across restarts and upgrades. `href` and the API endpoint are the `--interface` address and the NMOS port. `clocks`: `clk0`, PTP while a grandmaster is known (its identity, locked, traceable when its clock class is 6), else internal; `clk1`, internal (the engine's own clock). `interfaces`: the `--interface` and the `--second-interface`, with their hardware addresses where the system shows them (Linux), else a stand-in, locally administered address made from the device ID (said at start). |
| Device | One, labelled with the engine's name. Its controls: the AES70 endpoints (`urn:x-anyway:control:aes70-tcp`, and `urn:x-anyway:control:aes70-ws` while the device core's WebSocket listener runs). |
| Source, Flow, Sender | One each per send of L16 or L24 (a send of another encoding is left out). IDs from the send's uid: a rename or a format change keeps them. The Source's channels are named after the inputs they carry; its clock is `clk0`, or `clk1` with `--send-own-clock`. The Flow is raw audio, L24 or L16, at the send's rate. The Sender is `urn:x-nmos:transport:rtp.mcast`, bound to the first interface; `subscription.active` is the send's being enabled; `manifest_href` is the device core's `GET /sdp/<endpoint>` while that listener runs. |
| Receiver | One per output pair of the sound device ("Out 1-2", "Out 3-4", ...; an odd last output is a one-channel Receiver). It is whichever subscription holds the pair's first output, else the one holding its second (a mono subscription on an even output): `subscription.active` is that subscription's being enabled. Bound to each interface the engine has (a subscription may take a second path on the second interface). |

Tags: BCP-002-02 asset tags on the Node and the Device (manufacturer "Anyway Audio", product
"Anyway Route", instance ID the node ID, function "Audio endpoint"); BCP-002-01 group hints on
each send's Source, Flow and Sender (`<send name>:Audio`) and on each Receiver
(`Outputs:<label>`).

Versions: a resource keeps its `version` while it is unchanged, and takes the next TAI time
(strictly later than the one it had) when it changes; the changed resource is registered again.
A change made from the routing page or over AES70 shows within 250 ms.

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
  port from an allowed network can read the node, and, once IS-05 is served, patch the engine, as
  with AES70 today. Registries that ask for HTTPS or authorization are skipped.
- **Registration is not authenticated** either way: a host that announces `_nmos-register._tcp`
  with a better priority receives the node's registration. In a plant, give the registry with
  `--nmos-registry`; on a small network, nothing protects it.
- Not yet: IS-05 (next change), unicast DNS-SD, IS-09, BCP-004-01 receiver capabilities, IS-08,
  BCP-008, IS-12; the routing page as an NMOS controller.
- Times are the system clock on the PTP timescale (UTC + 37 s), not the engine's PTP time.

## Tested

- Unit tests: every resource, every list and every registration body against the AMWA IS-04
  v1.3.3 JSON schemas (`crates/anyway-route-core/tests/amwa-schemas`); versions; IDs across
  restarts and renames; the listener's rules; registration in order, heartbeats, a change
  registered alone, unregistration children first, a registry that does not answer; peer-to-peer
  advertisement and its withdrawal, and registries found, skipped and used, over multicast DNS on
  loopback.
- AMWA `nmos-testing` (commit `017b7d8`), run on one machine in a network namespace holding only
  loopback, so nothing reached any network; multicast DNS-SD on loopback; the engine headless
  with `--nmos-allow-origin '*'` (the tool sends `Origin: null` with every request and checks the
  CORS headers: with the default, listed-origins policy it refuses to start, as designed).
  Results are in [hardware-test-results.md](hardware-test-results.md).

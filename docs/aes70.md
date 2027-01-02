# Anyway Route over AES70

Anyway Route is patched over AES70 (OCA): a controller connects to the engine, sees its outputs and
inputs, adds, changes and removes the streams it receives, and makes, changes and removes the
streams it sends. Every change is saved in the patch file
(see [patch-file.md](patch-file.md)) before the controller is answered, so the engine gets the
same patch back after a restart without being told again.

## Connecting

The engine serves OCP.1 over TCP, on port **65000** unless it is started with another
(`--port`), on the `--interface` address. Every AES70 object it serves is the device core's
face (anyway-control's `anyway-control-face`), whatever way a controller comes in by.

It also serves AES70 over WebSocket (OCP.1 in binary messages, subprotocol `AES70-OCP.1`), as
one more session of the same device, on two web listeners of that address
(anyway-control-net's, feature `web`):

- **The device core's listener**, on port **65001** unless `--ws-port <port>` gives another
  (anyway-control-net's `WebOptions::device_core`). It serves AES70 over WebSocket at `/` and,
  for each send, the description it announces at `GET /sdp/<endpoint>` (the send's endpoint ID;
  404 while the send is not open). This is the listener the engine announces as `_ocaws._tcp`,
  and the one a page or any other controller reaches the engine on. When port 65001 is taken
  (and `--ws-port` did not ask for it) the engine says so and goes on without it; a port asked
  for with `--ws-port` that is taken stops it, as the AES70 port does. `--no-web` does not
  turn it off.
- **The page's listener**, on port 8080 or the port `--web <port>` gives, unless the engine is
  started with `--no-web`: the routing page's files (the page built into the program, or with
  `--page <dir>` a folder's) and, at `/`, AES70 over WebSocket for the engine's own page. It
  is not announced as `_ocaws._tcp`. A page reaches the engine that served it at `ws://` +
  `location.host` + `/`, and every other device at the WebSocket URL GetDevicesFound gives
  (see "AnywayEngine"), which is that device's core listener. It is a **private** listener
  (anyway-control-net's `WebOptions::private`): the engine's own page's channel, not an AES70
  transport. AES70-3-2024 8.4.3.4.1 holds an AES70 WebSocket listener to port 80 or 49152 to
  65535 and has it advertised; a private listener is outside that rule, so it may keep port
  8080 and is never announced. Third-party controllers use the core listener (65001), which
  is in that range and announced, or OCP.1 over TCP (65000).

Who may connect:

- **Control is open to everyone on the network.** Any controller that reaches the engine
  under the rules below can read and change it: nobody is asked who they are, and the engine
  says so in its start line ("AES70: ... control is open to everyone on this network").
  Anyway Control 0.1.0-beta.8 has secure control (approved controllers only); the engine does
  not turn it on yet. Until it does, keep the engine on a network whose every host you would
  let route audio;
- peers on loopback and on the subnet of the `--interface` address only (anyway-control-net's
  `PeerFilter::LocalSubnets`), on all three ports;
- every request's `Host` must be a private, link-local or loopback address, a `.local` name or
  `localhost` (anyway-control-net's rule, against DNS rebinding), on both web listeners;
- **on the core listener**, the WebSocket is opened by a program (no `Origin`) or by a page of
  the local network: an `http://` origin whose host passes the Host rule above, on any port
  (anyway-control-net's stateless local-network Origin rule, `OriginPolicy::LocalNetwork`). It
  keeps no list: an `https` origin and `Origin: null` are refused, and so is a page whose host
  is not of the local network (a web site's), unless it is the host of an `--allow-page`
  origin or of the `--page-at` address (below), which this listener lets in too, on any port;
- **on the page's listener**, the WebSocket is opened only by pages on a list
  (anyway-control-net's `OriginPolicy::Listed`, on an `OriginList` of at most 256): the
  engine's own page (its origin is the request's `Host`), and the origins below. The list is
  built again, in one `set_lossy`, each time the devices found, the port the listener is bound
  to or the holding of `anyway.local` change: first this engine's own page by address and by
  the computer's `.local` name, on the port bound; `http://anyway.local:8080` while that name is
  held by this engine or by an engine found that announces itself its holder (below), and not
  otherwise; then for each device found, at each of its `_ocaws._tcp` ways,
  `http://<address>:<port>`, `http://<its SRV host>:<port>`, and
  `http://<computer>.local:<port>` when that host is anyway-dns's `<computer>-mdns.local`
  (the name the engine prints for its page; inferred, not announced). Since an engine now
  announces its core listener as `_ocaws._tcp`, these carry that listener's port (65001 by
  default), not the port of the device's page. Only an address or host
  that passes the Host rule above, loopback aside, is listed (private or link-local, a `.local`
  name): one off the local network, or loopback or `localhost` (the browser's own computer,
  which no announcer serves), is left out and said once in the history.
  A name that is not ASCII is left out and said (no IDNA conversion yet); so is an origin left
  out because the list is full. A device that goes
  is taken off the list: its page is refused from the next upgrade on (a session already open
  stays open until it ends). Each origin given to `--allow-page <origin>` (repeatable; a
  well-formed `http://host[:port]`, nothing else checked, since the operator chose it) is
  listed too, after this engine's own, and stays whatever DNS-SD finds. Each is said at
  start, in the history (`web: also letting in pages from <origin> (--allow-page)`), with a
  warning when its host is not of the local network by the Host rule above. The origin of
  `--page-at <url>` (the machine that serves this engine's routing page, when the engine
  serves none itself) is listed as one more `--allow-page` origin, said in the start line of
  the page (`page: served by another machine, at <url> (--page-at)`) with the same warning;
  the engine's own address is refused there. Any other page
  is refused (403). A program (no `Origin`) is let in, as over TCP;
- **how far that holds:** the core listener lets in any page of the local network, as the
  device core asks of every device: what it keeps out is a page from off the network (a web
  site's) opened in a browser on it. A router's or a printer's page on the local network is let
  in there. It does not keep out a host of the local network either, which can connect without
  a browser at all. DNS-SD is not authenticated: any host on the local network can announce
  itself as a device, and its address is then listed on the page's listener, and opened by the
  routing page. The same holds for `anyway.local` (below). With `--no-announce` (or `--discovery sap`) nothing is
  found and the engine does not stand, so the page shows only this engine and those named
  with `?engine=` in its address.

The engine announces itself by DNS-SD (multicast DNS), with anyway-control-discovery: OCP.1 over
TCP as `_oca._tcp` and the core listener as `_ocaws._tcp` (path `/`), under its device name,
followed when the name changes. Both carry two keys of Anyway Route's own ([service.md](service.md), "Is there a newer version?"):
`look=`, the switch "Look for new versions" as `1,3,1` (on; how often it was changed, the highest holds; this engine asks), and
`newest=`, the last answer as `0.1.0-beta.6,20820,<device ID>` (the version; the site's day since 1970-01-01; who asked).
And the device core's TXT keys (see the register):
`anyway=1`; `aid=`, the device ID (the `device-id` file); `caps=`, the capability bits
GetDeviceInfo gives; `st=`, the state bits GetDeviceInfo gives (bit 1, locked, while the
engine is pinned; bit 3, the store fell back, while the patch file was read from its previous
copy or could not be read); and `fw=`, the firmware version as `major.minor.build`: the
program's major and minor version and the build number, `ANYWAY_BUILD` when it was built. The
repository's CI and publish workflows set it to the workflow's run number
(`GITHUB_RUN_NUMBER`); a local build has none, and says 0. The full
version, pre-release included (`0.1.0-alpha.1`), is the device manager's version and
`anyway-route --version`. The keys are read every second and, when the state or capability bits
change, the records are updated in place (anyway-control-discovery's `set_anyway`: no goodbye,
at most ten updates a minute, the latest winning). Keys the announcer refuses (a `fw=` not
`major.minor.build`), or a record it could not write, raise alert 14 (keys not announced), which
stands until good keys go out. It also browses for the other AES70 devices on the
network (GetDevicesFound, below). `--no-announce` (or `--discovery sap`) turns both off.

### anyway.local

So that `http://anyway.local:8080/` always reaches some engine's page, one engine on the
network also answers to the name `anyway.local`. By this rule, which is **provisional**:

- An engine **stands** when it announces itself by DNS-SD and serves its page on port 8080 of
  one address (not `--interface 0.0.0.0`, not `--no-web`, not another `--web` port). It then
  announces an `_http._tcp` service under its DNS-SD instance name (the device name, clipped
  to 63 bytes as for `_oca._tcp`; the model's name when it is empty), port 8080, with the TXT
  keys `path=/` and `anyway-route=1`, and browses `_http._tcp` for the others. A name the
  responder refuses is said once in the history, and tried again every 60 s while the name
  is the same (even a name refused as bad: "already registered" may be an old registration
  of it not yet withdrawn). An engine that announces itself but serves its page otherwise does not stand; it only watches
  for a holder, for its list of the pages let in.
- The engine whose instance name is **lowest** (ASCII case aside) **claims** the name once it
  has been lowest, with the same candidates, for 3 s, and only while no engine announces that it
  holds it.
- The holder answers `anyway.local` with the address it serves on (an A record, from a
  multicast DNS responder of its own on that interface; IPv4 only, no AAAA, as anyway-dns
  0.1.0-beta.2), and announces, under that host name, the `_http._tcp` service "Anyway Route" on
  port 8080 with `path=/`, `anyway-route=holder` and `by=<its candidate name>`.
- The name is probed before it is answered, simultaneous probes are settled by the tiebreak,
  and it is announced (RFC 6762 §8). A probe that meets another holder's answer is a conflict
  (RFC 6762 §9): the engine gives the claim up, says so, and notes the holders announced then
  or in the 5 s before (one whose goodbye came just before the loss counts).
  It tries again (after the 3 s and its probes, as above) as soon as those holders have all
  gone (two halves of a network that each elected a holder and rejoined), or when a candidate
  it knew has gone, or else after 10 s (it may have heard no holder announced: every holder
  announces the same service, and in a rejoining network one may hide the other), then 20 s,
  40 s and so on up to 5 minutes while it keeps losing. Of two holders that come to hear each other, the one
  whose candidate name is higher gives the name up.
- A holder keeps the name while it stands, even when a lower engine comes. When it stops it
  says goodbye (RFC 6762 §10.1) for the name and its services; the next lowest claims 3 s later
  and after its probes. One that vanishes is found gone when its records expire (120 s).
- The history says `answers as anyway.local too: http://anyway.local:8080/ (...)` when the name
  is won, and when it is lost or given up.

Every Host check and origin rule above already takes `anyway.local:8080`: it is a `.local`
name. The page's own origin under that name is the same host as its WebSocket
(`ws://anyway.local:8080/`). Other devices, reached at their core listeners, let it in because
it is a page of the local network; on their page's listeners `http://anyway.local:8080` is
listed too while an engine holds the name (above).

**Who else can take the name.** Multicast DNS and DNS-SD are not authenticated, so any host on
the network can take or block `anyway.local`. A host that answers `anyway.local` itself (a
computer named `anyway`, say) defeats every engine's probe, so no engine claims the name, and
`http://anyway.local:8080/` reaches that host. A host that announces an `_http._tcp` service
with `anyway-route=holder` stops every engine from claiming; and with `by=` naming a candidate
found, engines also list `http://anyway.local:8080` as an engine's page on their page's
listeners. A page served there by that host may open every device's core listener in any case,
as any page of the local network may. This is the same trust as the rest of the list: a host
that announces itself as an engine is taken as one.

**There is no login.** Anyone who can reach that port on the network can see and change the
patch, as with Dante Controller. Keep the engine on a network you trust. Authenticated control
is planned for later. Announcements and audio are not checked either: anyone on the network can
announce a stream and send one (see the README).

## The objects

| Object | Role | Class | What it holds |
|---|---|---|---|
| 1 | DeviceManager | OcaDeviceManager | The engine's name (the patch's `name`), model "Anyway Route engine", manufacturer "Anyway Audio", version; the operational state (below) |
| 4 | SubscriptionManager | OcaSubscriptionManager | Subscriptions to change notifications |
| 100 | (empty) | OcaBlock | The objects below |
| 4096 | Streams | OcaMediaTransportApplication | The subscriptions, as input endpoints; the sends, as output endpoints; the outputs and inputs, as ports; a counter set per endpoint |
| 4097 | Anyway Device | AnywayDevice (class index 2, below) | The device's identity and limits, fine states of subscriptions and sends, device states, the re-pick of a send's address, the PTP clock, the history, the session's access |
| 4098 | Anyway Engine | AnywayEngine (class index 3, below) | What the engine sees on the network (streams seen, devices found), its page's address, alerts, health, the clock's history, the event log |
| 4099 | Control Network | OcaControlNetwork (class ID 1.4.1, deprecated in AES70-2-2024) | How the engine is controlled: the OCP.1 protocol, the DNS-SD name it is announced under, the control port and the interface it is on; read-only (below) |
| 4100 | Meters | OcaBlock | The live levels: OcaAudioLevelSensor objects, and the OcaNumericObserverList objects that tell them ([Levels](#levels)) |
| 4101 | Version Check | OcaBooleanActuator | The system's switch "Look for new versions"; on a pinned engine it goes back |
| 4102 | Newest Version | OcaStringSensor | What is known of a newer version, a line `key=value` each: `look` (`on`, `off`), `asks` (`yes`; why never: `set` by option, no `curl`, `build` of no release), `newest`, `day` (of that answer, since 1970-01-01), `by` (who asked), `update` (what to type on this computer) |
| 4103 | Dante Devices | OcaStringSensor | What the Dante devices found say of themselves in their DNS-SD records, word for word: a line for each kind, with its maker (`mf=`), model (`model=`), firmware version (`router_vers=`) and the addresses of its devices, as DevicesFound gives them; tabs between the four, spaces between the addresses. Empty where a device does not say; a device that says none of them is left out |
| 4104 | Networks Order | OcaStringActuator | What a person orders for joining two networks, as JSON; empty again once it was taken ([networks-file.md](networks-file.md)) |
| 4105 | Networks | OcaStringSensor | What is known of the two networks, as JSON, with the answer to the last order; empty until something was ordered or is joined |
| 64001 | Anyway Routes | AnywayRoutes (class index 7, below) | A channel map changed by what is to differ, several outputs at once, sets of routes, and the place of a computer |

The objects, roles and numbers are the device core's register: anyway-control's
`crates/anyway-control-face/NUMBERS.md`, with its constants in `src/numbers.rs` and
`numbers.json` generated from them. [aes70-numbers.md](aes70-numbers.md) says where the members
of Anyway Route's own class, AnywayRouteSubscriptions (role `Anyway Route`, object 4097), went:
that class is withdrawn. The object numbers of the last nine are those a new engine gives
them; a controller should find them by role in the root block (object 100).

**The control network (object 4099, role `Control Network`) says how the engine is controlled.**
It is the device core's OcaControlNetwork, there for AES70-1-2018 clause 7.3.1 (every device has
at least one) and the controllers and compliance tools of that edition; AES70-2-2024 deprecates
the class and its Annex B no longer asks for the object. It is read-only and raises nothing: a
change shows at the next read. The engine fills it with what it knows and nothing else:

- **GetControlProtocol** answers OCP.1 (1), the only protocol the engine speaks.
- **GetServiceID** answers the DNS-SD instance name the engine is announced under now, as bytes
  of UTF-8: the engine's name as the announcer cut and cleaned it, and the name a conflict
  renamed it to (`Studio (2)`) while that lasts. While the engine is not announced
  (`--no-announce`, `--discovery sap`, or before the announcement is live) it answers the
  instance name the engine's name would give.
- **GetSystemInterfaces** answers one interface: the one the engine's listeners are bound to
  (the engine serves one address). Its address and the OCP.1 TCP port as bound (65000 unless
  `--port` says otherwise), its prefix length, its index as the system numbers it, and the
  computer's host name. On Linux also its hardware address, whether its link carries, and its
  speed, read from `/sys/class/net`; on macOS and Windows these three are not read, and are
  sent as not known (an all-zero hardware address, speed 0) with the link shown up, since the
  interface holds the address served. The link type is wireless when Anyway Stream reads the
  interface as Wi-Fi, and wired Ethernet for every other, a kind not known included (loopback,
  a bridge, a tunnel): the descriptor has no "not known". The gateway, the DNS servers, the
  domain and how the address was assigned are not known to the engine and are sent empty. The
  interface is read when the listener is bound and every 10 s after; the list is empty only
  when no interface holds the address at that moment.
- SetLabel, SetServiceID, SetSystemInterfaces, GetState, GetErrorCode and Control answer
  **NotImplemented**. GetLabel answers the role.

The descriptor's bytes are the 2018 layout, as the device core writes them (its PROVISIONAL
list): not checked against another maker's controller.

**The device name is the patch's `name`, and SetDeviceName saves it.** A name set over AES70 is
written to the patch file before it is answered, with a line in the history; subscribed
controllers are told of the change. It is refused, and nothing changes, when it is empty or only
spaces or holds a control character (**ParameterError**), when it is longer than 255 bytes
(**ParameterOutOfRange**), when the engine is pinned (**Locked**), or when the patch file cannot
be written (**DeviceError**). The other
Sets on object 1 (user inventory code, message and the rest) answer **NotImplemented**.
A patch name longer than 255 bytes (one saved by a release that counted characters) reads cut,
at a character boundary, over AES70; the patch file keeps it whole. A send's name does not follow the
device name: renaming the engine leaves every send as it was.

**The engine's location is DeviceRole (3.6), the patch's `location`.** GetDeviceRole (3.7) answers
it, SetDeviceRole (3.8, Administer) sets it. It holds the location only, as levels split by "/"
(`FOH Booth / Rack B`), never the engine's name; the text is kept exactly as given. It is saved
before the answer is given, with a line in the history, and subscribed controllers are told
(PropertyChanged for 3.6). It is refused as the name is, and nothing changes: a control character
or only spaces (**ParameterError**), more than 255 bytes (**ParameterOutOfRange**), a pinned
engine (**Locked**), a patch file that cannot be written (**DeviceError**). Unlike the name,
empty is allowed and clears the location. The same location again changes, writes and says
nothing. The location is served again at the next start, before anyone sets it, and the start
writes nothing and says nothing of it. A patch with a location is patch file version 5
(patch-file.md). AES70-1-2024 8.2 (Table 3) gives the device manager the Device's role;
AES70-2-2024 B.3.2 does not list it among the methods a device must implement, so it is optional.

**The operational state (property 3.17, GetOperationalState) follows the device states** (see
"AnywayDevice"): with none, NormalOperation and no details; with any, Fault, its details
the device state codes as big-endian 16-bit numbers, in code order (needs a wired network and no
input device together: `00 01 00 02`). The first two exist only while a send is enabled. Three more are of the computer's place
(5 to 7, "AnywayRoutes"). It may be receiving normally all that time: Fault says
nothing about subscriptions. Subscribed controllers are told when it changes. A
controller that reads AnywayDevice reads the same states, with text, there.

## Streams: the standard class

A **subscription** (one stream the engine receives) is an **input endpoint**; a **send** (one
stream the engine sends, see "Sends", below) is an **output endpoint**. The sound device's
outputs are **output ports**, and the input device's inputs are **input ports**. The channel map of an endpoint says which stream channel goes to
which output: one stream channel may feed several outputs, and an output takes one channel. An
output belongs to one subscription at a time: mapping it in one takes it away from the one that
had it.

**Channel numbers and output numbers start at 1.**

| Method | What it does |
|---|---|
| GetPorts, GetPortName | One port per output: direction Output, index = the output's number, name = the output's name (1 and on: the engine's card; from 257 on, with gaps, the computer's other sound outputs, 256 numbers each: the Speakers first; one is listed while it is there or routed to, and a minute after); then one per input of the input device: direction Input, index = the input's number, name = the input's name. |
| SetPortName | Names an output or an input (its port ID: direction and number): Administer. Kept in the patch file (`outputs`, `inputs`), said in the history (`output 1 is now named "Speakers L" (was "Out 1"); saved`), and the object's Ports (property 3.1) raised. No such port: ParameterOutOfRange; an empty name, a control character or past 255 characters: ParameterError; the same name: nothing changes. Refused as locked when the patch is pinned. |
| AddPort | A virtual sound card's next output or input (`anyway-route run --card virtual` or `--card null`; the patch's `[card]`, see [patch-file.md](patch-file.md)): Administer. Its name (empty: the name the patch kept for that channel, else `Out n` or `In n`) and direction; answers its port ID, the number after the last. Kept in the patch file, said in the history (`output 3 added ("Out 3"); saved`), the object's Ports raised, and the card made again with the new count. A route kept on that channel plays again (`… is back`). Past 64 of a direction: BufferOverflow. On an engine on its sound device (capability bit 17 clear: the hardware's outputs and inputs are fixed): InvalidRequest. Refused as locked when the patch is pinned. |
| DeletePort | Takes away a virtual card's last output or input (its port ID): Administer. Only the last: another is InvalidRequest; 0 or past the last: ParameterOutOfRange. Its name stays in the patch file for when it comes back. A subscription's route on it is kept in the patch, missing (not played; said: `"Stage" channel 2 on output 3 is kept in the patch, missing`), and a send that takes it reads as taking an input the device does not have, until the channel is back. Its endpoints' channel maps still hold such a route; a new map given by SetEndpointChannelMap leaves it out (a port the device has not is ParameterOutOfRange) and the engine keeps it all the same. On hardware: InvalidRequest. |
| GetMaxEndpointCounts | 16 output endpoints (sends), 32 input endpoints (subscriptions), in the model's order: MaxOutputCount, then MaxInputCount. |
| GetMaxPortsPerChannel | 1. |
| GetMaxChannelsPerEndpoint | 64, what a subscription takes: one number for both directions. A send takes at most 8 channels; a ninth channel in a send's map is refused with ParameterOutOfRange. |
| GetEndpoints, GetEndpoint | One endpoint per stored path, then one per send (below). ID = the subscription's ID (or its second path's); external ID = the sender's identity as UTF-8 text, or empty; direction Input; user label; channel map (dynamic); adaptation data (below); redundant set ID; the stream mode holds the sample rate and channel count of the last known description, when there is one. Other fields are empty or zero. |
| AddEndpoint | Adds a subscription and answers it as stored, with its new ID; an endpoint with direction Output adds a send (below). The adaptation data must name a stream (else ParameterError); a description in it must carry at most 64 channels (else ParameterOutOfRange: such a stream is never received); every port in the map must exist and every channel be 1 to 64 (else ParameterOutOfRange); the text must fit the limits below. An initial status of NotReady stores it disabled; any other, enabled. A non-zero redundant set ID that a subscription with one path already has adds that subscription's second path instead. |
| DeleteEndpoint | Removes the subscription or the send, or, given a second path's ID, only that path. |
| ApplyEndpointCommand | ConnectAndStart, Connect, Start, SetReady: enable. StopAndDisconnect, Disconnect, Stop: disable (the subscription or send is kept). None: nothing. |
| SetEndpointUserLabel | Changes the label; a send's label is its name, so this renames it. |
| SetEndpointChannelMap | Replaces the map (a send's pick of inputs), with the same checks as AddEndpoint. A send's channel may be left out: it is sent as silence and the others keep their numbers (patch version 7); the last one left out makes the send shorter; not all of them. A change that another controller made since the map was read is undone by it: [AnywayRoutes](#anywayroutes-role-anyway-routes) changes entries alone. |
| SetEndpointAdaptationData | Points the subscription at another stream (first path's ID only), with the same 64-channel check on a description as AddEndpoint. An `identity:` line in it is ignored: the identity stored is the one the engine learns from the stream. The same name with no description keeps the description stored, and accepts the unit it plays now: flag 1 (unit replaced) and alert 24 go. On a send: ParameterError. On a send it is the send's address, `anyway-route-send 1` with its own `name:` and `group:` or `port:` or both, Operate: another name or a `session:` ParameterError; a group or port that no send may have, or one of this engine's sends or Dante lines, ParameterOutOfRange; a group another device announces, InvalidRequest. Its session stays; receivers lose it for a moment and follow it by name. |
| GetEndpointStatuses, GetEndpointStatus | The state (below). |
| GetEndpointCounterSets, GetEndpointCounterSet, GetEndpointCounter | Four counters per endpoint: 1 "Lost packets", 2 "Late packets", 3 "Gaps played", 4 "Resyncs". They are the current session's and feed's, and count from zero again when the engine joins the stream again. These counter sets are the only counts a controller reads over AES70: the engine's own counts across sessions (received, reordered, dropouts) go to the history and the metrics (below). A send's: 1 "Sent packets", 2 "Failed packets", 3 "Resyncs", 4 "Source gaps". |
| ResetEndpointCounterSet | Counts the endpoint's counters from zero again for every session (the engine is not restarted; the reset is not saved, and is kept by the face, not the engine). A send's counters start from zero at each open: a reopen after a reset drops the reset, and they read as counted. A counter falls only at a reset or a reopen. |
| GetLabel, SetLabel | The object's Label: its role, "Streams", until one is set. SetLabel (AES70-1-2024 8.3.2) is Administer; the label is kept in the labels file beside the patch file (below, "Labels"), said in the history (`the streams object's label is now "Stage"; saved`), and the object's Label (property 2.1) raised. A control character or past 255 characters: ParameterError (past the face's text limit, ParameterOutOfRange); the same label: nothing changes. Refused as locked when the patch is pinned. |
| GetOwner, GetPath | The root block (100); the path ["Streams"]. |
| GetAdaptationIdentifier | `Anyway1` (AES70-1-2024 7.1; the register's `adaptation`). |

Every other method answers NotImplemented. A controller that subscribes to the object's
PropertyChanged event is told when the ports (property 3.1), the endpoints (3.10) or their
statuses (3.11) change, whoever changed them.

A refused change leaves the patch as it was:

| Answer | Why |
|---|---|
| ParameterOutOfRange | No such endpoint, port or channel; an output named twice in one map; a send's map that does not carry channels 1 to n once each, carries more than 8, or names a port that is not an input; an output endpoint with a non-zero redundant set ID (a send has no second path); text past its limit; a description of more than 64 channels; a third endpoint in a redundant set. |
| ParameterError | The adaptation data does not name a stream; the external ID is not UTF-8 text; a name, label or identity holds a control character (a newline, a tab); a second path names another stream than its set's; a send with an empty label, or a label another send has; adaptation data set on a send. |
| BufferOverflow | Already 32 subscriptions, or already 16 sends. |
| DeviceError | The patch file could not be saved (a full disk, a folder removed). Nothing changed, and the audio carries on. |
| Locked | The engine is pinned (`anyway-route run --pinned`): its patch file decides, and every change is refused. |

### A second path

Two endpoints with the same non-zero redundant set ID are the two paths of one subscription: one
stream sent twice (SMPTE ST 2022-7), each path to its own address. The second endpoint must name
the same stream as the first (else ParameterError); its description is stored, and its own
channel map, label and initial status are ignored: the subscription's stand. A third endpoint in
a set whose two paths are taken is refused (ParameterOutOfRange). Nothing is stored when it is
refused.

The engine receives both paths and plays them as one stream (Anyway Stream's
`ReceiveSession::start_redundant`, receiver class A: the paths may differ in delay by up to
10 ms): whichever copy of a packet comes first is played, so one path failing is not heard and
loses nothing. The first path is the stream the subscription finds by name, as with one path.
The second is, when the announcement the first path follows describes the stream twice (one
description with `a=group:DUP`, as ST 2110-10 and RFC 7104 have it), that description's second
section: a sender that moves its second path, or redescribes both, is followed, and the second
path's description is stored once it brings the stream. Such an announcement overrides a second
path a controller stored: its section is joined, and once it brings the stream it replaces the
controller's description of the second path in the patch file. A new version of the announcement
that changes neither path's address, format, media clock offset nor source (a new grandmaster,
say) is taken without joining again. Otherwise it is the stored second
endpoint's address (group, port, source) with the rest (format, media clock offset, clock) taken
from the first path's description as it is now, so that a sender that restarts with a new
offset or payload type is joined on both again; a renamed stream keeps its second path. A
second path whose sender moves it to another group without announcing both sections is not
followed: it reads "path 2 down" until a controller changes it. Both come in on the engine's
interface, or the second on `--second-interface` when the engine was started with it.

The delay covers the slower path from the start, so losing either path, or having it back, is
not heard for paths up to 10 ms apart. Timed by PTP it is 20 ms on top of the sound card's (10 ms
more than on one path), and is not raised by late audio. On the stream's own clock (flag 16) it is
60 ms on top of the sound card's, the same as on one path. The routing page shows it with each
receive. Paths further apart are played together too, but a loss may then be heard; the engine
does not yet say so before it happens.

The second path is not played, and AnywayDevice's flag 32 ("second path not played") says so
with a history line giving the reason, when its stored description cannot be read, or when
Anyway Stream refuses the two as one stream (they differ in format, or share an address and
port, or an interface cannot be used: a second network whose interface has no address yet, say).
The session then runs on the first path alone, or on the second alone when the first's interface
cannot be used, and both are tried again after 5 s, then after twice the wait each time, at most
every 60 s; when both are taken the session on one is replaced by the session on both (a fade)
and the flag goes down ("second path played"). Adding, changing or removing a second path while
the subscription is joined joins it again (a fade).

While both are played, a path that has brought nothing for 1 s while the other brings the stream
is said to be down (history "path 1 down" or "path 2 down", with ": what it brings disagrees with
path N" when it brings packets the merge leaves out, another stream or copies whose bytes
differ; flag 128 or 256), and back as soon as it brings the stream again. When neither brings it
the subscription is missing, as with one path. Each path's endpoint reads as the subscription's
while that path brings the stream, and Ready while it is down and the subscription receives on
the other; the second path's endpoint reads NotReady while it is not played. The counters of
the subscription are those of the stream played: a packet one path lost and the other brought
is not lost.

### A departure: DisableNotifications is refused

OcaSubscriptionManager's DisableNotifications (object 4, method 3.3; AES70-2-2024 Annex A)
is answered **PermissionDenied (15)** to every session, a session from the machine itself
included, and changes nothing. The method turns the device's notifications off for every
controller at once, and until secure control gives sessions roles, every session of the
subnet is an administrator: one program on the network could make every routing page and
phone show old values as current, for as long as it stayed connected. ReEnableNotifications
(3.4) is answered OK as ever (notifications are always on), and the caller's session and
its subscriptions go on.

This is a declared departure: the method is not among those required of the subscription
manager (AES70-2-2024 B.3.3), and what B.3.0 prescribes for a method a device does not
have is NotImplemented (8). Anyway Control's device answers a refused command with
PermissionDenied or Locked only (0.1.0-beta.7); the answer changes to NotImplemented when
it offers that, and no departure is left. A controller that calls it carries on: both
answers are an ordinary status of a command's response (anyway-control's client returns it
as the call's error and keeps the session; a test of the engine holds that the session
goes on and that a change is still told). With AES70py it has not been run yet.

### Limits

A stream name, a label and an identity hold at most 255 bytes of UTF-8 (not 255 characters:
a character outside ASCII takes two to four) and no control characters;
a stored description holds at most 4096 bytes. Longer text is refused with ParameterOutOfRange,
text with a control character with ParameterError, and nothing is stored. With 32 subscriptions
of two paths each at these limits, GetEndpoints answers about 550 KB.

### The state

| What the engine sees | Endpoint state | Error code |
|---|---|---|
| Disabled | NotReady | 0 |
| No outputs in its map | NotReady | 0 |
| Looking for the stream (missing) | Ready | 0 |
| No sound device | Ready | 0 |
| Found, not playing yet | Connected | 0 |
| Playing | Running | 0 |
| Two sources on the network carry its name | ErrorHalt | 1 |
| A format the engine cannot play | ErrorHalt | 2 |
| On, and held: over the engine's limit | ErrorHalt | 6 |

A stream the receive library will not take because it is over one of its limits (a sample rate
above 384 kHz, or a receive buffer that would pass 64 MiB) is not a stream found: it is not
received, a subscription waiting for it stays "missing" (Ready, error code 0), and no count changes.
It is said in the history, once for the engine (endpoint 0) and once for each subscription of
that exact name (`not received: ` and the library's own account, which names the stream, its
port and the limit). A later description of the stream within the limits is found as any other.

### Sends

A send is an output endpoint, and the engine makes the rest of it: AddEndpoint with direction
Output adds one and answers it as stored, with its new ID (IDs are shared with subscriptions, and
never reused).

- **Its name is its user label.** The label given to AddEndpoint names it (empty: ParameterError;
  one another send has: ParameterError; the limits below), and SetEndpointUserLabel renames it;
  nothing else does.
- **Its map is its pick of inputs:** stream channel k carries the input port in the map's entry
  for channel k. The map must carry channels 1 to n, each once, n from 1 to 8, each to an input
  port (else ParameterOutOfRange); the entries may come in any order, and an input may be carried
  on more than one channel. SetEndpointChannelMap changes the pick, with the same checks.
- **Its address is the engine's.** The engine picks a group from 239.69.0.1 to 239.69.255.254
  that no send has and no stream it has seen announced uses, port 5004, once; it never changes by
  itself. When another origin announces a stream at that address the send stops and reads
  conflict; a person then gives it another with AnywayDevice's RepickSendGroup (below). The one
  exception is a send to a controller's own address (see "A send to a phone"). The
  external ID, the adaptation data (but for a unicast address in it) and the stream mode given to AddEndpoint are not used (nor is a
  subscription's stream mode: it comes from its description), and SetEndpointAdaptationData on a
  send is ParameterError. A non-zero redundant set ID is ParameterOutOfRange: a send has no second
  path.
- An initial status of NotReady stores it disabled; any other, enabled. ApplyEndpointCommand
  enables and disables it as it does a subscription.

As read, a send's endpoint has: ID; external ID = its uid (32 hexadecimal digits) as UTF-8 text;
direction Output; user label = its name; the channel map (dynamic) of input ports; stream mode
RTP, its encoding, rate and packet time as stored (L24, 48000, 0.001 s), and its channel count;
cast mode Multicast (Unicast for a send to a unicast address); adaptation data (below); redundant set ID 0. Other fields are empty or zero.

The state of a send:

| What the engine sees | Endpoint state | Error code |
|---|---|---|
| Disabled | NotReady | 0 |
| Opening, no packet out yet | Connected | 0 |
| Sending | Running | 0 |
| A stored format the engine cannot send | ErrorHalt | 3 |
| Another origin announces its address | ErrorHalt | 4 |
| Another origin announces a stream of its name, on a host asked for strict names (the sound card; never Anyway Route's engine) | ErrorHalt | 5 |
| On, and held: over the engine's limit | ErrorHalt | 6 |
| Anything else (no network, needs a wired network, no clock, no input device, an input picked beyond the device's, failed and retrying) | Ready | 0 |

AnywayDevice tells these apart (see "A send's state").

**What the engine does with a send.** An enabled send is opened at once at start (the engine does
not wait to hear the network first), with its stored session id, group and port, and announced
over SAP. Each channel carries the input its map names, in the map's order. It is timed by PTP
(domain 0, or the one the engine was started with, `--domain`) on a wired link; on Wi-Fi, or a link whose kind the system does not say, it is not sent
(needs a wired network) unless the engine was started to allow that, and then it is sent on the
engine's own clock and flagged high latency. A PTP lock lost for less than 3 s changes nothing (the
send goes on, on the last clock it had); an open asked for in that time (by a rename, a new
pick or a re-pick, say) is held back until the lock returns, since Paradiso refuses an open
without one, and is let go if the 3 s end first. Lost for longer, the send stops (no PTP clock)
and is withdrawn, and it is opened again when the lock returns. It is opened again by itself when a wired link
returns, when the input device comes back, and every 5 s while it has failed. A rename, a new
pick of inputs or a new clock opens it again on the same session and group, without withdrawing
it first; disabling it, deleting it, a new address and anything else that stops it withdraws its
announcement at once, and so does stopping the engine. After a restart it is the same session at
the same address to receivers (a new machine address makes it a new session to them, as SAP
knows a session by its origin; an engine that knows this one by its device ID follows it, see
"Whose audio is played"). Another origin's announcement is a clash
when any of its streams is at a send's group and port, not only its first.

**The PTP clock the sends are timed by.** In short: when sending on a wired link, Anyway Route
serves a PTP clock in the chosen domain that announces its true quality and leads only when no
better clock is heard, unless the engine's clock is pinned as primary or backup, which leads
ahead of every clock left automatic; `--no-serve` turns serving off. In full: while the engine
has an enabled send timed by PTP, or a pinned clock role, its clock of the send domain
(`--domain`, 0 by default) takes part in the best timeTransmitter clock algorithm in its clock role (the
patch's `clock_role`, set with SetClockSettings, below):

- **automatic** (the default): serves by its true quality (Anyway Stream's `serve_by_quality`:
  priority1 250, priority2 128, clockClass 248, accuracy and variance unknown until measured),
  so any clock at a lower priority1 leads (a Dante unit in AES67 mode at 249, a clock at the
  default 128 such as the Anyway grandmaster appliance), and among computers the quality, then
  the identity, decides; a clock of last resort (255) follows it;
- **pinned primary**: serves at priority1 1, so it leads whenever it runs, whatever its quality
  (IEEE 1588-2019 9.3.4 compares priority1 first);
- **pinned backup**: serves at priority1 2: it leads when the primary is gone, and yields to it
  when it returns.

Only on a link the system says is wired (never on Wi-Fi, nor on a link whose kind the system
does not say; there it only follows). A pinned engine runs its clock with no send enabled; an
automatic one serves nothing when it only receives (a stream it receives is timed by a clock
that follows only; a stream that names traceable time and no domain is timed in the engine's
domain). While it serves, each send it times is flagged 8 ("the engine serves as the PTP
leader"); when a better leader appears the clock follows it and the flag goes. **A clock that
cannot hear the network does not lead** (`crates/anyway-route/src/deaf.rs`): the best leader
choice is only as good as what comes in, and a machine whose firewall does not let UDP 319 and
320 in (Fedora's default zone, where the rules `scripts/install.sh` adds are missing) hears no
leader, serves, and becomes a second leader beside the network's grandmaster, which it never
hears and so never yields to. The engine starts its clock again to follow only, says why in a
history line, and its sends wait for a clock, when, after 5 s of serving, (a) on Linux, the
clock has received nothing at all on its ports, not even its own messages back (multicast
loopback is on, and a firewall that drops PTP drops that copy too: checked against firewalld),
or (b) a stream announced from another address names another grandmaster of its domain in its
`ts-refclk`, and the engine has never heard another clock's Announce, Sync, Follow_Up or
Delay_Resp, or last did more than 30 s before the stream began to name it. An announcement that
was there before, and only still stands, does not count: a leader that is cut off or stopped is
named in announcements for minutes, and another engine then takes the lead and keeps it.
A pinned clock is demoted by (a) only: (b)'s stream may be stale or from another network.
The sends timed by the old clock are told at once that there is no lock, so they close and it
stops serving; the joins of that domain are joined again on the new clock. It may lead again
(its clock is started again, to serve by its role) once it hears other clocks (three of their
messages, the last within 5 s), or, for (b), once no stream names another grandmaster; and an
automatic clock is tried again to serve now and then (30 s after it was kept, doubling to
5 min while it is kept again), since on a network with no other clock an opened firewall is
otherwise not seen. A restart to lead again waits the same time since the last restart.
Nothing serves
when the engine was started with `--no-serve` (every clock follows only, whatever the role;
sends wait for another clock), nor with `--send-own-clock`, which times the sends by the
engine's own clock and runs no PTP clock for them. A send enabled while a stream of the same
domain is received keeps the clock the receive started, which only follows, until no join of
that domain is held (the stream is left, or the engine restarts); disabling the last send stops
a clock started to serve once nothing else uses it (a pinned one runs on). **A pinned clock that
starts, or comes back, takes the lead only once it has locked** (the owner's ruling): it starts
automatic, follows the clock serving until it is locked to it (or serves, if it hears none), and
then takes its role, carrying the time it follows, so nothing on the network steps; a role that
lowers a clock (unpinned, or primary to backup) is taken at once. This uses Anyway Stream's
run-time priority1 (`PtpService::set_priority1`, Anyway-Audio/anyway-stream#110, in 0.1.0-beta.5),
so a role changed while the clock runs is taken while it runs; the clock is never restarted for
a role. Since that release every clock that may serve keeps one identity, made from the network
card's hardware address, across restarts (anyway-stream#111), so a pinned clock starting
automatic is still the same clock to other gear. A second program serving from the same card
on the same machine (`anyway card`, another engine) takes the next lasting identity (FF-FD in
place of FF-FE, in the order they start). Until the clock has taken its role, the clock's own
dataset (GetClock's own priority1) shows the value in force and the settings show the role kept. Serving has been tested
only against a simulated clock (the engine's tests), not on a network: opening the PTP ports
(319 and 320) needs the privilege to bind ports below 1024.

Two known limits. An input device that stops delivering audio without reporting a failure is
not seen as lost: the send goes on sending silence, shown as Sending, with its source gaps
rising (a gap is counted for each packet the capture had too little audio for). And a rename
made twice within one second can announce the second name with the same SDP version as the
first (Paradiso numbers a session's versions by the second), so a receiver may keep the first
name until the next change; that is Paradiso's to fix.

## Adaptation data

The formats below are the device core's (anyway-control-face's `adaptation` module): every
Anyway device reads and writes them alike. Text whose first line is not one of them is refused
(ParameterError) and never stored, and a controller does not rewrite adaptation data whose first
line it does not know.

The stream an endpoint receives is named in its adaptation data, as UTF-8 text:

- line 1: `anyway-route-stream 1`
- line 2: `name: ` and the stream's session name (the SDP `s=` line), matched exactly
- optionally: `identity: ` and the sender's identity
- optionally: a blank line, then the stream's SDP description, as it is

Lines end in LF (CRLF is accepted). Line 1 `cielo-stream 1`, the name this format had before
Anyway Route, is read as well; it is never written. For example:

```
anyway-route-stream 1
name: Example Stage
identity: example-unit-1

v=0
o=- 1 1 IN IP4 192.0.2.10
s=Example Stage
c=IN IP4 239.69.10.20/32
t=0 0
m=audio 5004 RTP/AVP 97
a=rtpmap:97 L24/48000/2
```

With the description the engine can start the stream at once, before it is announced on the
network; without it, the engine waits until it sees the stream announced. The engine updates the
description it keeps as it hears the stream.

A send's adaptation data says what it sends, and is only read:

- line 1: `anyway-route-send 1`
- `name: ` and its session name
- `identity: ` and its uid
- `group: ` and its address, `a.b.c.d:port`
- while it is open: a blank line, then the description it announces

A send's line 1 `cielo-send 1` (the old name) is read too, and never written.

```
anyway-route-send 1
name: Example Send
identity: 0123456789abcdef0123456789abcdef
group: 239.69.12.34:5004
```

Anyway Route's engine reads the adaptation data given with a new output endpoint in this format,
but takes only a unicast address from it (see "A send to a phone"): a group, port and session id
asked of a multicast send are its own to pick, as ever. A host that lets a controller name the
address (the sound card's service, see "Hosts of this face") reads it in the same format, each line after the name optional and given
once, in any order: `group: ` an IPv4 multicast address, or a unicast one, alone or as `a.b.c.d:port`; `port: ` a
UDP port (equal to the group's, if both give one); `session: ` an SDP session id, 1 to
4294967295; `identity: ` (not used); a blank line ends it, and what follows is not used. So what
GetEndpoint answers can be given back as it is. Numbers are plain decimal digits, with no sign
and no leading zero. The `name: ` line is not used: the label names the send (a host that did
use it would check it against its own limits). Text not in this form is ParameterError.
ParameterOutOfRange: an address that is neither multicast nor unicast (0.0.0.0/8, 240.0.0.0/4 with
255.255.255.255), or a group Paradiso 0.1.0-beta.2 will not send to or its card bridge keeps: the control blocks 224.0.0.0/24 and 224.0.1.0/24 (PTP's groups are
in the second), and SAP's 239.255.255.255 and 224.2.127.254; a port 0, 319 or 320 (PTP) or 9875
(SAP); session 0. Paradiso's checks are not public, so Anyway Route mirrors them. Nothing is stored
when it is refused.

### A send to a phone

A controller that cannot receive multicast (a phone on Wi-Fi, whose network does not pass
multicast to it or whose app may not join a group) asks the engine for an ordinary send to its
own unicast address. Nothing is relayed or re-forwarded: it is a send of the engine's inputs, as
any other, whose destination is the phone.

- **Asking.** AddEndpoint with direction Output, as for any send (the label names it, the map picks
  the inputs), and adaptation data `anyway-route-send 1`, `name: ` and `group: ` the controller's
  own IPv4 address with the UDP port it listens on (`group: 192.0.2.7:50004`; with no port, 5004).
  The endpoint answered has cast mode Unicast; its adaptation data carries the description once
  the send is open (GetEndpoint again, or the endpoint list raised): `c=IN IP4 192.0.2.7`, with
  no time to live, and the port on its `m=` line. The same text is at `GET /sdp/<endpoint>` on the
  device core's WebSocket listener.
- **Whose address.** A session names only its own peer address (IPv4, or IPv4-mapped IPv6),
  whatever its role; any other is PermissionDenied, as for a Lightweight notification's
  destination (no administrator names another host's: the engine is no reflector). A session
  with no peer address has none to name: PermissionDenied. A viewer may not add a send at all
  (AddEndpoint is Operate).
- **A keep-alive first.** The session must have set a keep-alive of at most 10 s (KeepAlive,
  1 to 10 s) before it asks, else ParameterError: without one, a phone gone from Wi-Fi would be
  sent to until its connection broke. It must keep one: a session that later turns its
  keep-alive off (an interval of 0) or sets one past 10 s loses the send within a second, said
  in the history (`... ended: the session from 192.0.2.7:50123 turned its keep-alive off,
  which a send to a phone needs`).
- **Its life is the session's.** The send is held while the session that asked for it is open,
  and ended within a second of it closing, or of the engine closing it after three keep-alive
  intervals of silence (so within about 31 s of a phone vanishing). Nothing is renewed. Removed with DeleteEndpoint, it ends at once. Its end is said in
  the history: `send "iPhone" to 192.0.2.7:50004 ended: the session from 192.0.2.7:50123 is no
  longer open`. It is kept in memory only: adding or ending it writes nothing (no save, no
  `patch.toml.previous` turned over), so it ends even when the patch file cannot be written. An
  engine that stops or restarts ends it too. One found in the patch file (written by hand, or by
  another program) is dropped as the engine opens, said in the history.
- **Wi-Fi and no PTP.** It is packet-timed, on the engine's own clock, wherever the engine is:
  it opens on Wi-Fi without `--send-on-wifi`, and with no PTP lock, flagged high latency and own
  clock. The phone is on Wi-Fi and packet-timed anyway. A multicast send keeps today's rules
  (wired and PTP, unless the start options allow Wi-Fi), and a phone's send alone on Wi-Fi does
  not make the engine say it needs a wired network.
- **Not announced.** It is not announced over SAP (Anyway Stream announces no unicast stream), nor
  listed the RAVENNA way, nor over NMOS: it is the phone's, which has its description over AES70.
- **Limits.** At most 4 at once (`MAX_UNICAST_SENDS`), within the 16 sends; past them
  BufferOverflow. Two sends to the same address and port are ParameterOutOfRange. RepickSendGroup
  on one is ParameterOutOfRange: it goes where its session asked, or ends. IS-05 does not see it:
  a PATCH naming it is answered as for an unknown Sender. An engine started `--pinned` answers
  Locked, as for any send (for now).
- **Nothing else is read.** Of a send's adaptation data the engine reads only a unicast address
  and its port. Text that asks for none (another format, or a multicast group, port or session
  id) is not read and not refused, as before: the engine picks a multicast send's address. Text
  that does ask for a unicast address is read as `anyway-route-send 1` and refused as it says
  (a bad port, or a line that is not the format's).

### Hosts of this face

The face (the transport object, AnywayDevice, AnywayEngine and the device name) is one set of
rules for every device that serves it: anyway-control's `anyway-control-face`, with its own
README, its list of provisional rules and its register (`NUMBERS.md`). Anyway Route's engine is
one host; the Paradiso sound card's service is to be another, and the device core's other
devices more. A host implements `anyway_control_face::Host` over its own settings (Anyway
Route's is `anyway_route_core::control::host`), and the rules a controller sees live in the
face, not in the host.

Every edit is one `Change`. The face checks its input, then that the session's role meets what
the change needs (`Change::need()`: Operate for the routing edits and RepickSendGroup,
Administer for a rename, a label, the clock settings and ResetEndpointCounterSet), then asks the
host's authorize hook; only then does the host apply it, and the engine saves it before it
answers. A counter reset is checked the same way but kept by the face. What a host may differ
in: whether it reads a send's address from the adaptation data (above), what its hook allows,
and which members it does (one it does not answers NotImplemented). Anyway Route's engine
gives every session full access (anyway-control-net's default: a local principal from
loopback, else an anonymous one) and its hook refuses nothing; its own refusals are its
patch's limits and Locked while pinned. The engine's face is built with the device core's
default options: the device manager, the subscription manager and the root block are not
lockable, so that no session can lock the whole device; the transport object, AnywayDevice and
AnywayEngine are. The sound card's name rule adds flag 16 and fine state 11 (error code 5) to a
send's states; Anyway Route's engine never sets them.

## AnywayDevice and AnywayEngine

What the standard class has no place for is in two classes of the device core (anyway-control's
`anyway-control-face`): **AnywayDevice** (class index 2, role `Anyway Device`), which every
Anyway device serves, and **AnywayEngine** (class index 3, role `Anyway Engine`), which only a
device with capability bit 4 serves, as Anyway Route's engine does. Both derive from OcaAgent
(they also answer GetLabel, their role until a label is set; SetLabel, as on the transport
object (Administer, kept in the labels file, below); GetOwner; GetPath). Their class IDs are
OcaAgent's, `1.2`, followed by the proprietary fields `65535`, the organisation ID in two fields
(`0.0` for `00 00 00`, the value AES70-1-2024 6.2.2.5.4 defines as undefined authority, until an
IEEE Company ID is registered), and the class index: AnywayDevice `1.2.65535.0.0.2`,
AnywayEngine `1.2.65535.0.0.3`. Anyway Route built with anyway-control 0.1.0-beta.2 or earlier
served the placeholder `FF FF FF` (`1.2.65535.255.65535.<index>`); a controller that finds the
objects by role, as the routing page does, is not affected. AnywayDevice is class version 3
(version 2 added GetInstance, 3 the checks and the report), AnywayEngine class version 7 (version 2 added AcknowledgeAlert,
ClearEvents and the metrics' address; version 3 added the PTP guards, methods 3.13 to 3.16;
version 4 added the groups of outputs, GetOutputGroups and MoveSpeakers, methods 3.17 and 3.18;
version 5 the Dante lines, methods 3.19 to 3.27, and GetAlertDetails, 3.40, which gives each
standing alert as numbered sentences with their details (`words/sent.txt` lists the numbers, which
never change; `words/en.json` has the English); version 6 the word that a line's receiver is set up, SetDanteSetUp,
3.28; version 7 the Dante output blocks, methods 3.29 to 3.38 and property 3.13, which replace
the lines' own members: this engine answers NotImplemented to GetDanteLines, AddDanteLine,
AcceptDanteReceiver, SetDanteDelay and SetDanteSetUp, and raises DanteBlocks in place of
DanteLines; an engine of an earlier version answers the later methods BadMethod), their members
at level 3. A method a class does not have answers BadMethod.

AnywayDevice's class version 4 gives the other texts by number: GetTextDetails (3.19) for a history
line, an event, a device state and the texts of the Dante output blocks, asked with the text as it
was read, and GetRefusal (3.20) for why this session's last command was refused. The numbers are in
`words/sent.txt`; a text without one answers no parts, and its English is shown.

Every number, role, wire layout and TXT key is in the device core's register,
anyway-control's `crates/anyway-control-face/NUMBERS.md` (constants in `src/numbers.rs`,
`numbers.json` generated from them); a new member takes its number there first.
[aes70-numbers.md](aes70-numbers.md) keeps the withdrawn rows of Anyway Route's own class,
AnywayRouteSubscriptions (class index 1, role `Anyway Route`), with where each member went.

Values are in OCP.1's encoding: big-endian integers, a string as a 16-bit length and its UTF-8
bytes (the length counts characters, not bytes), a boolean as one byte (0 or 1), a list as a
16-bit count and its items, a device ID as 16 bytes. Two types recur:

- **A time** (AnywayTime): an OcaTime (Negative: boolean; Seconds: u64; Nanoseconds: u32),
  then its Source (u8): 0 not set, 1 PTP-locked TAI, 2 the system clock. The engine's times
  are the system clock's, source 2: seconds since 1970, UTC. A time the engine does not know
  reads 0 with source 0.
- **A Source** (AnywaySource), who made a change: Kind (u8: 0 the device itself, 1 local,
  2 anonymous, 3 paired, 4 site member, 5 engine, 6 token, 255 other), Principal (string: the
  principal's ID, its first 8 bytes in 16 lower-case hex digits, or empty), Name (string), Via
  (u8, the way in: 0 none, 1 TCP, 2 WebSocket, 3 TLS, 4 WebSocket over TLS, 5 NMOS, 6 local,
  7 other) and Peer (string: the peer's address and port, or empty). On the engine, a change
  made over AES70 carries the session's: kind 1 (local) from loopback, else 2 (anonymous); via
  1 (TCP) or 2 (WebSocket); the peer. The engine's own doing is kind 0 with no name, and what the patch file held
  at start kind 0 named `patch-file`. When control is authenticated, the principal names who.

**Paged lists.** AnywayEngine's lists that can grow past 64 are read a page at a time:
`(start: u32, count: u16)` answers `(total: u32, generation: u32, items)`, at most 64 items a
page (a larger count is taken as 64), from the item numbered `start` (0 the first). The
generation rises whenever the list changes, and its property is raised with the new
generation only (a u32), not the list: a controller reads the pages again when it changes, and
keeps a list only when every page it read has the same generation.

### Labels

SetLabel on the transport object, AnywayDevice and AnywayEngine (AES70-1-2024 8.3.2) is kept in
`labels.toml`, a file beside the patch file (in `--state-dir`, as `device-id` is), so a label
survives a restart. It is not in the patch file: a label is a person's choice, and an older
Anyway Route that does not know a new patch field would drop it at its next save
([patch-file.md](patch-file.md), "Frozen"); a file of its own is left alone by an older Anyway
Route. The file holds one key per label set, `streams`, `device` and `engine`, each a string; a
key not set answers the role. It is written whole (a synced temporary file renamed over it).
With `--read-only` a label is kept in memory only; with `--pinned` SetLabel is refused as
locked. A patch file that cannot be read, and so is left alone with every patch change refused,
does not stop a label: the labels file is not the patch file, and writing it puts nothing in the
patch file at risk. A file that does not read (not TOML, an unknown key, a control character or more than
255 characters, larger than 16 KiB; a label of up to 255 characters saved by an earlier release
still reads) is said in the history at start, the labels start unset,
and the next label set replaces it.

### AnywayDevice (role `Anyway Device`)

| ID | Member | Carries |
|---|---|---|
| Method 3.1 | GetDeviceInfo() | The device info (below) |
| Method 3.2 | GetStates() | A list of states, one per subscription |
| Method 3.3 | GetSendStates() | A list of send states |
| Method 3.4 | GetDeviceStates() | A list of device states; empty when all is well |
| Method 3.5 | RepickSendGroup(endpoint: u32) | Gives the send a new group, picked as at creation (no send has it, no stream seen announced uses it; the port stays), saved before it answers; answers the new address, `a.b.c.d:port`. ParameterOutOfRange if the endpoint is not a send, DeviceError if the patch file cannot be written (nothing changes), Locked while pinned. The send states are raised in the call; the endpoints just after it is answered. |
| Method 3.6 | GetClock() | The engine's PTP clock in its domain (`--domain`) and its settings: one device clock (below) |
| Method 3.7 | SetClockSettings(domain: u8, priority1: u8, priority2: u8, neverLead: boolean) | Sets the engine's clock role by the priority1 it announces: 1 pinned primary, 2 pinned backup, 250 automatic (by quality); saved in the patch (`clock_role`), with a history line and an event (kind 7). The domain must be the engine's (`--domain`), priority2 128 and neverLead false; any other value is ParameterOutOfRange. A domain over 127 is ParameterOutOfRange (the face's check). Refused as locked when the patch is pinned; a pinned role is NotImplemented on an engine started with `--no-serve` or `--send-own-clock`, which serves no clock (its settings then say automatic, whatever the file keeps) |
| Method 3.8 | GetHistory(count: u16) or GetHistory(count: u16, before: u64) | A list of up to count history lines, newest first; with before, only lines whose sequence number is below it. At most 16 KiB of lines per answer, encoded (the newest that fit): to read further back, call again with before = the oldest sequence number answered. |
| Method 3.9 | GetMyAccess() | The session's access: Role (u8: 1 viewer, 2 operator, 3 admin), PrincipalKind (u8, as a Source's kind), PrincipalName (string), Locked (boolean, the device lock: always false on the engine) |
| Method 3.10 | GetLatencies() | A list of latencies (EndpointID u32, Kind u8: 1 a receiver's link offset, 2 a send's fixed input latency, Microseconds u32); the engine lists each subscription whose delay was chosen (kind 1), and kind 2 for each of its sends while its input is open. A send of a sound input holds its audio for that long, 25 ms, or 12 for a USB card opened directly on Linux, and stamps each packet as it is sent (since 0.1.0-beta.4), so its timestamps do not show it |
| Method 3.11 | SetLinkOffset(endpoint: u32, microseconds: u32) | ParameterOutOfRange for an endpoint that is not a subscription; 0 is automatic, 1,000 to 250,000 the delay from now on, else ParameterOutOfRange. Kept in the patch, over a restart. One delay for both paths. A change is heard from one block to the next, with no gap. Where the sound output or the way of the audio takes longer, it plays at the least they take, a history line says so, and `Delay` in the state is what it plays at |
| Method 3.12 | GetPowerLossRestore() | A list of phantom switches (ONo u32, Restore boolean); the engine has none |
| Method 3.13 | SetPowerLossRestore(ono: u32, restore: boolean) | ParameterOutOfRange for an object that is not a phantom switch: on the engine, every call |
| Method 3.14 | Restart() | On the engine NotImplemented: its service manager restarts it |
| Method 3.15 | FactoryReset(device ID: 16 bytes) | ParameterError unless the ID is the device's own; on the engine NotImplemented otherwise: its patch file is its own to reset |
| Method 3.16 | GetInstance() | Class version 2. Which running engine answers: 16 random bytes, drawn when the program starts and the same on every connection until it ends; never in a file or a log. One device ID and one instance at two addresses are one engine; one device ID and two instances at the same time are two, made from one image say; an instance that changed is a restart, or another engine. It is no authentication: whoever reads it can say it. An older engine has no such method and refuses it |
| Property 3.1 | DeviceInfo | Raised as PropertyChanged, with the GetDeviceInfo value, when the capability bits, the state bits or the limits change; never for the uptime or the time |
| Property 3.2 | States | Raised as PropertyChanged, with the GetStates list, when a state changes |
| Property 3.3 | SendStates | Raised as PropertyChanged, with the GetSendStates list, when a send's state, flags, name or address changes |
| Property 3.4 | DeviceStates | Raised as PropertyChanged, with the GetDeviceStates list, when it changes |
| Property 3.5 | Clock | Raised as PropertyChanged, with the GetClock value, when anything in it changes but the offset's and the jitter's values (they move with every measurement: a controller reads them when it wants them; a change in whether each is known is raised) |
| Property 3.6 | PowerLossRestore | Raised whole when it changes; never on the engine |
| Method 3.17 | GetChecks() | Class version 3. What the engine looked at of itself (below): one check of each kind |
| Method 3.18 | GetReport() | Operate. Class version 3. The engine's report (below). ProcessingFailed while it is being made: ask again |
| Property 3.7 | Instance | Never raised: it changes only as the engine starts |
| Property 3.8 | Checks | Raised whole, at most once a second, when a result or a text changes; never for an age |
| Event 3.1 | HistoryAdded | One history line, each time one is added |

A report (GetReport) is Format (u8, 1), Cut (boolean: older log entries were left out), Text (OcaLongBlob,
UTF-8) and Codes (a list of Code and Value, strings). The text is that of `anyway-route report`, with the state of the clock,
the routes, the Dante output blocks and the alerts from the running engine, and at most 256 KiB (64 KiB with `--profile small`): of
the log the newest entries. The first call has it made, on a thread of its own, and is refused with
ProcessingFailed, as is each call until it is there, mostly within a second; it is then given for 20 s, and a later call
has a new one made. Names, addresses and identities in the text are codes (`name-1`, `addr-3`, `id-2`), numbered anew in each
report, so two engines' codes do not agree by themselves. Codes gives the value of each code whose value AES70 shows anyway
(names, addresses, identities; at most 64 KiB), so that a controller can give a value one code in the reports of several engines, as the
page does. Persons, folders, sound cards and a computer's own name that is not the device's name have a code in the text and
none in Codes.

A check (GetChecks, and the Checks property) is Kind (u16), Result (u8), Endpoint (u32, always 0 here), Age
(u32, seconds since it was looked at), Text (string, English, with what to do) and Parts (empty here).
Result: 0 not checked, 1 good, 2 warning, 3 fault. Asking starts nothing and sends nothing: the engine
answers what it has seen anyway, and says "not checked" of the rest.

| Kind | Good | Warning or fault | Not checked | Old after |
|---|---|---|---|---|
| 256 multicast | PTP of another clock was received | | none came yet | 60 s |
| 257 IGMP querier | | | always: nothing looks for it | 300 s |
| 258 cable | | fault: no link; warning: Wi-Fi, or under 1 Gbit/s | always else: energy saving (EEE) is not read; outside Linux the speed is not either | 60 s |
| 259 PTP clock | leads, or is locked to the leader | fault: not locked; warning: free-running | no clock runs | 10 s |
| 260 sound | the sound card's thread goes round | fault: it stands still, or a route has no output device | nothing plays, or the card is opened directly (`--card device`) | 10 s |
| 261 patch file | saved since the start, or `--pinned` | fault: a save failed, or the file cannot be read; warning: `--read-only` | no save since the start | 1 h |
| 262 discovery | another device is found by DNS-SD | warning: this engine is not announced | none is found | 60 s |
| 263 message address | none is set | | one is set: nothing tries it yet | 24 h |

**For a controller:** a result above 3, one older than its kind allows, a kind that is missing, a list of 64
(it may be cut) and an engine without the member (BadMethod, NotImplemented) are all "not checked". The
engine's alerts are in GetAlerts, not here. The page's "Ready check" makes one answer of these and of what
every device says (`view::ready`): "Not ready" with a fault, "Ready, N things not checked" with anything nobody
looked at, and "Ready: N devices seen" only with neither. It compares the devices with the set last opened in
Sets; with none opened, that is a thing not checked.

The device info (GetDeviceInfo, and the DeviceInfo property):

| Field | Type | Meaning |
|---|---|---|
| Core version | u16 | The version of the device core: 1 |
| Device ID | 16 bytes | The device's ID (below) |
| Capabilities | u32 | The capability bits: on the engine 0 (sends), 1 (receives), 2 (follows streams by name), 4 (AnywayEngine) and 14 (hosted program), 3 (page host) while it serves the page, and 17 (settable ports: AddPort and DeletePort, at most 64 of each direction) while it runs a virtual sound card |
| State | u32 | The state bits (unclaimed, device lock and the rest): on the engine, bit 1 (locked) while it is pinned (`--pinned`: every change is refused, Locked), so GetMyAccess says locked too; bit 3 (the store fell back) while alert 7 or 8 stands (the patch file read from its previous copy, or not read); else 0 |
| Boot counter, Restart count | u32, u32 | 0 on the engine: not counted yet |
| Uptime | u64 | Seconds since the engine opened its patch |
| Time | time | Now, as the device knows it |
| Max senders, Max receivers | u16, u16 | 16 sends, 32 subscriptions |
| Max channels per send | u16 | 8 |
| History size | u16 | The lines the history keeps: 1000 |

**The device ID** is 16 random bytes, made once and kept in the file `device-id` beside the
patch file, as 32 lower-case hexadecimal digits and a newline; it is never in the patch file. At start the engine reads it; when there is none, or it
does not read, it makes a new one, writes it, and says so in its first lines (`device ID: ...
(made and kept in ...)`, or `(the one kept did not read; made and kept in ...)`). With
`--read-only` or `--pinned` nothing is written beside the patch file: a kept ID is read, and
when there is none a new one is made for that run only, and said. A send's uid and the device ID are unrelated.

A state (one entry of GetStates, and of the States property):

| Field | Type | Meaning |
|---|---|---|
| Endpoint ID | u32 | The subscription |
| Fine state | u8 | 0 disabled, 1 missing, 2 found, 3 receiving, 4 conflict, 5 format mismatch, 6 no output device, 7 no outputs, 8 held: it is on, and not played, since the engine's limit is reached: of how many it plays, or of the memory received audio takes (alert 30; the history says which) |
| Flags | u16 | 1 unit replaced (until a person accepts it: alert 24), 2 renamed (not set: a renamed unit is not followed), 4 clock holdover, 8 clock changed, 16 on the stream's own clock, 32 second path not played, 64 another source carries its name (the engine stays with the stream it receives), 128 first path down, 256 second path down, 512 resyncing: receiving, but the playout jumped 3 times or more in the last 10 s, held until none in the last 10 s (see "Resyncing", below), 1024 channels not sent: the stream does not have all the channels the map uses, and the others play (alert 34 names them) |
| Stream name | string | |
| Identity | string | Empty when not known |
| Last heard | u64 | When a packet last arrived, in milliseconds since 1970; 0 = never |
| Delay | f32 | The delay it plays at, in milliseconds; 0 = not known |

A send's state:

| Field | Type | Meaning |
|---|---|---|
| Endpoint ID | u32 | The send |
| Fine state | u8 | 0 disabled, 1 sending, 2 opening, 3 needs a wired network, 4 no network, 5 no PTP clock, 6 no input device, 7 an input picked is beyond the device's, 8 failed (retried every 5 s), 9 a format the engine cannot send, 10 conflict: another origin announces its address (re-pick it), 11 halted: another origin announces a stream of its name (the sound card with strict names; never Anyway Route's engine), 12 held: it is on, and not sent, since the engine's limit is reached (alert 30) |
| Flags | u16 | 1 high latency (sent on a network that is not wired, which the engine was started to allow), 2 on its own clock, 4 packets are failing to leave, 8 the engine serves as the PTP leader (no other is on the network), 16 another origin announces a stream of its name and the send goes on (the sound card; never Anyway Route's engine) |
| Stream name | string | |
| Uid | string | 32 hexadecimal digits |
| Destination | string | Its address, `a.b.c.d:port`; in conflict, the address another origin announces |
| Sent | u64 | Packets sent since it was last opened, as of the last report (raised with a change of state, not with each packet) |

A device state:

| Field | Type | Meaning |
|---|---|---|
| Code | u16 | 1 needs a wired network (a send is enabled, the network is not wired and the engine was not started to allow that), 2 no input device (a send is enabled and there is none); 3 and 4 are the device core's (a device's store fell back to its older copy, or to factory settings), which the engine does not set: its patch file's recovery is said by alerts 7 to 11; 5 looking for another computer with the place it is to take, 6 another computer answers as it, 7 its place is taken: it is silent (alert 53); 16 to 19 are kept for the sound card, and are defined when sending from it is added |
| Text | string | "needs a wired network", "no input device" |

A clock state (the first part of a device clock):

| Field | Type | Meaning |
|---|---|---|
| Domain | u8 | The PTP domain: the engine's (`--domain`, 0 by default) |
| Role | u8 | 0 no clock (no PTP clock runs in the domain: nothing the engine sends or receives is timed by PTP there), 1 leading (this engine is the grandmaster), 2 following (another clock leads), 3 alone (a clock runs but neither leads nor follows: no other clock heard yet, or held back from serving, on Wi-Fi say: free-running) |
| Locked | boolean | It has a time to give: following and locked to the leader, or leading |
| Known | u16 | Which of the fields below hold a value: 1 leader identity, 2 leader quality, 4 own identity, 8 own dataset, 16 offset, 32 jitter, 64 steadiness, 128 timestamping. A field whose bit is clear reads 0 or empty and means "unknown" |
| Leader identity | string | The leader's clock identity, eight bytes in hexadecimal joined by `-` (`00-1D-C1-FF-FE-12-34-56`): the grandmaster followed, or this engine's own while it leads |
| Leader priority1 | u8 | The leader's grandmasterPriority1, from its Announce |
| Leader class | u8 | Its clockClass |
| Leader accuracy | u8 | Its clockAccuracy |
| Leader variance | u16 | Its offsetScaledLogVariance |
| Own identity | string | This engine's clock identity, as the leader's |
| Own priority1 | u8 | This engine's announced dataset: priority1 |
| Own priority2 | u8 | priority2 |
| Own class | u8 | clockClass |
| Own accuracy | u8 | clockAccuracy |
| Own variance | u16 | offsetScaledLogVariance |
| Offset | i64 | This clock less the leader's, as measured now, in nanoseconds |
| Jitter | i64 | The scatter of the leader's Sync arrivals around the clock's fit (RMS), as measured now, in nanoseconds: timestamp noise, not the clock's error |
| Steadiness | u16 | The clock's own measured stability, as an offsetScaledLogVariance, once measured |
| Timestamping | u8 | 1 software (the operating system's or the program's time of arrival), 2 hardware (the network interface's) |

What is known today, from Anyway Stream 0.1.0-beta.3's `PtpService` (`status`, `kernel_timestamps`):
the role, locked, the leader's identity, the leader's quality while following (from its last
Announce), the own identity, the jitter while following and locked, and the timestamping
(always software: that `PtpService` stamps in software, in the kernel or after the program
wakes, and has no hardware timestamping). Unknown for now: the own dataset (it comes with
Anyway Stream's `PtpService::advertised`), the leader's quality while leading (it is the own
dataset), the offset (`PtpService` gives no offset to the leader) and the steadiness (Anyway
Stream does not measure it yet). With role 0 only the domain is known.

A device clock (GetClock, and the Clock property) is a clock state (above), then the
settings: Priority1 (u8), Priority2 (u8), NeverLead (boolean). On the engine they are the
priorities its own clock announces, 250 and 128 until it says them, and NeverLead false.

A history line (one entry of GetHistory, and the HistoryAdded event's data):

| Field | Type | Meaning |
|---|---|---|
| Sequence | u64 | Rises by one for each line |
| Time | time | When it was added |
| Endpoint ID | u32 | The subscription or send it is about; 0 = the engine |
| Line | string | What happened, for people |
| Source | Source | Who made it (above) |

The engine keeps the newest 1000 lines. A line repeated back to back for one subscription is kept
once.

### AnywayEngine (role `Anyway Engine`)

What a controller needs to draw the network as sources and players, from any one engine: the
streams announced (the sources), the other devices (the players, and where to reach them), and
the engine's own page; and the engine's health. All read-only, except AcknowledgeAlert and
ClearEvents (Operate), which change only what every controller shows, and the PTP guards'
SetTrustedLeaders and AcceptHeldStep (Administer), which change what the engine's clocks follow
(see "The PTP guards", below).

**An engine is a controller of the other engines of its chain.** Each engine that carries Dante
output blocks reads every other engine of its chain that it finds by DNS-SD (`_oca._tcp`) as a
controller does, over one TCP connection to each from its own interface: GetDantePresence once a
second; GetDanteDocument where the other holds another document (its Digest differs) that this one
has not joined yet; PutDanteDocument of its own where the other holds less (this one joined the
other's last, or the other holds none). Each call has 1 s; one that is not answered in time is
tried again with the next read. As two copies join alike whichever meets first, this ends with one
document on every engine and only the reads. A page is not needed for it: a change made on one
engine reaches the others by itself, and an engine that was off at a change gets it from any engine
that has it when it is back.

| ID | Member | Carries |
|---|---|---|
| Method 3.1 | GetStreamsSeen(start: u32, count: u16) | Paged: the streams seen, every stream the engine sees announced on the network, its own sends' included |
| Method 3.2 | GetDevicesFound(start: u32, count: u16) | Paged: the devices found, the other AES70 devices the engine finds by DNS-SD, and the Dante devices it finds by Dante's DNS-SD |
| Method 3.3 | GetWebURL() | The address of the engine's own page, `http://a.b.c.d:port/`; empty when it serves none |
| Method 3.4 | GetAlerts() | A list of alerts: those raised now, oldest first, at most 64 (see "Health and alerts", below) |
| Method 3.5 | GetHealth() | The health: the clock's, and one link health per subscription in the order of GetStates |
| Method 3.6 | GetClockHistory(count: u16) | A list of up to count clock points (at most 300), newest first: one a second, the last 300 |
| Method 3.7 | GetEvents(start: u32, count: u16) | Paged: the event log, newest first (start 0 is the newest; see "The event log", below) |
| Method 3.8 | AcknowledgeAlert(sequence: u64, text: string) | Operate. Acknowledges the alert standing with that number, as its text reads; another number or text is ParameterOutOfRange. The acknowledgement goes when the alert ends or its text changes |
| Method 3.9 | GetAcknowledgedAlerts() | A list of (Sequence: u64, Text: string), the alerts acknowledged that still stand, by number |
| Method 3.10 | ClearEvents() | Operate. The newest event becomes the cutoff (GetEventsCleared): a controller hides the events at or before it. The log itself is not touched: GetEvents still answers every event |
| Method 3.11 | GetEventsCleared() | The cutoff: (Sequence: u64, Time: AnywayTime), the newest event's when ClearEvents was last called; 0 and no time when never |
| Method 3.12 | GetMetricsURL() | The address of the engine's metrics, `http://a.b.c.d:port/metrics`, while it serves `--metrics` on a given address; empty otherwise (none, or on every address, `0.0.0.0`) |
| Method 3.13 | GetTrustedLeaders() | The trusted-leader list: (On: boolean, Leaders: list of string), each leader a clock identity as `00-1D-C1-FF-FE-12-34-56`. Off, with no list, by default |
| Method 3.14 | SetTrustedLeaders(On: boolean, Leaders: list of string) | Administer. Sets the list, or turns it off (see "The PTP guards") |
| Method 3.15 | GetHeldStep() | The step the step guard holds: (Held: boolean, By: i64, nanoseconds, new minus old); not held, and 0, when none is |
| Method 3.16 | AcceptHeldStep(By: i64) | Administer. Accepts the step held, as GetHeldStep reads it; another figure, or none held, is ParameterOutOfRange |
| Method 3.17 | GetOutputGroups() | Which sound device each output port is of: a list of (First: u16, Channels: u16, Kind: u8, Name: string, Now: string, State: u8, Next: string, NextID: string). Kind 0 is the engine's card (`App`, or `Card` for a sound device), 1 the Speakers, the output the computer uses (Now is the device that is), 2 another output of the computer. State: 0 ready, 1 open, 2 not here, 3 could not be opened. Next and NextID, for the Speakers: the output the computer uses now, or where that is none of these the one the system ranks highest, by its name and the engine's ID of it; empty when there is none. A device that has fewer outputs now than are listed is two groups, one after the other: those it has, and the rest in state 2, whose First is not 256 times a number and 1. The name of one that stands in for another of its name ends in " (spare)". The list is empty where the engine plays on its card alone |
| Method 3.18 | MoveSpeakers(ID: string) | Operate. The Speakers play from now on on the output Next names: for when the one they played on is gone, which moves them nowhere by itself. InvalidRequest unless they are silent (state 2 or 3), ParameterOutOfRange unless ID is NextID as it reads now |
| Method 3.19 | GetDanteLines(Start: u32, Count: u16) | Class version 5; replaced by GetDanteBlocks in class version 7, and NotImplemented here. The Dante lines of beta.8 and earlier were each for one Dante receiver; this engine reads them as blocks ([dante-lines-file.md](dante-lines-file.md)) |
| Method 3.20 | AddDanteLine(Receiver, Channels: u16) | Replaced by AddDanteBlock in class version 7: NotImplemented |
| Method 3.21 | RemoveDanteLine(UID) | Operate. The block (or line) of this UID goes, and its announcement is withdrawn. One made again has another address |
| Method 3.22 | SetDanteRoute(UID, Channel: u16, Source) | Operate. What a channel of a block carries: a stream by its name, origin and session ID, and the channel of it; all empty for silence. ParameterOutOfRange where no such stream is announced. **The source it has, given again, says that the device found for it now is the right one:** send it for a person's press alone, never to repeat a call |
| Method 3.23 | AcceptDanteReceiver(UID, Device ID) | Replaced in class version 7: a block has no receiver of its own (a person subscribes one to it in Dante Controller). NotImplemented |
| Method 3.24 | SetDanteDelay(ms: u16) | Replaced by SetDanteBlockDelay in class version 7: NotImplemented |
| Method 3.25 | SetDanteChain(Device IDs[, Ranks]) | Operate. The engine that sends the blocks: this engine, or one it finds, which makes this one stop; two, or an ID nobody here has, are ParameterOutOfRange. This engine is refused (InvalidRequest) while it hears another send them: tell that one first. The ranks of class version 7 are taken and, with one engine, change nothing |
| Method 3.26 | GetDanteDocument() | The blocks as this engine keeps them, for a copy |
| Method 3.27 | PutDanteDocument(Document) | Operate. A copy of the blocks from another engine of the chain or from a page, joined with this engine's as two copies that meet are ([dante-lines-file.md](dante-lines-file.md), "When two copies meet"): it answers whose holds now (1 the one given, 2 the one here, 3 one made of both). What it changes is said in the history, what it takes away is alert 46, what was changed apart alert 47. Refused as unreadable (ParameterError) where it is not a document of the blocks, InvalidRequest where it is another system's |
| Method 3.28 | SetDanteSetUp(UID, Set up: boolean) | Class version 6; replaced in class version 7: NotImplemented |
| Method 3.29 | GetDanteBlocks(Start: u32, Count: u16) | The Dante output blocks, in their order, top first, 8 a page at most: streams of a fixed address, session and size, each sent by one engine at a time, that a Dante receiver subscribes to once in Dante Controller as one device. The system's ID, the engines of the chain (each with its kind, rank, state, how many it sends now, and the most blocks and channels it can send: 16 and 128 for the ordinary profile, 4 and 32 for the small one), the seconds until one can be added, and each block with its number, name (its session's), address, a label for each channel, what each carries, its delay, its home, the engine heard sending it (this one, where it does; zeros otherwise), and their states and words. Flag 16 (`AWAY_FROM_HOME`): sent by an engine that is not its home. Which layout: the register. No state says that a Dante receiver plays: that is never known |
| Method 3.30 | AddDanteBlock(Name: string, Channels: u16, Home: Device ID) | Operate. A block of 1, 2, 4 or 8 channels (others are ParameterOutOfRange), named so, sent by Home: this engine (another is ParameterOutOfRange while one engine sends the blocks); answers its UID. It is silent until something is routed to it, and nobody's receiver is chosen. ProcessingFailed in the engine's first 35 s (other systems' blocks are looked for); InvalidRequest where a name like it (the same but for case and spaces) is another block's or is announced on the network (Dante Controller would list the two alike), or another engine sends blocks or announces one; BufferOverflow where Home sends as many blocks, or channels, as it can: the history says "16 of 16 Dante output blocks on Pi 2. Add a conductor, or put the block on another engine". The number, address, session and SSRC are made here and never change |
| Method 3.31 | RenameDanteBlock(UID, Name: string) | Operate. Its session's name from now on: what Dante Controller lists it by. A Dante receiver keeps its subscription across a rename (bench, 2026-12-29). Refused as AddDanteBlock refuses a name; a name of more than 63 bytes is ParameterError. Its address, session and SSRC stay; the send goes on, described anew as a new version of its session, with no gap |
| Method 3.32 | SetDanteLabel(UID, Channel: u16, Label: string) | Operate. A person's name for what a channel carries (from 1), in the block's description (`i=`); empty for none. ParameterError for a comma, a line break, or more than 40 bytes. As a rename, the send goes on, described anew, with no gap |
| Method 3.33 | SetDanteBlockDelay(UID, ms: u16) | Operate. The block's delay, 5 or 10 ms (else ParameterOutOfRange), from a source's timestamp to its receivers' output: that block alone is opened again on the same session, with a short gap; the others play on. The history says "<block>: delay to Dante 10 ms" |
| Method 3.34 | SetDanteBlockHome(UID, Home: Device ID) | Operate. The engine that sends the block while it is heard: one of the chain, with room for it (BufferOverflow otherwise); ParameterOutOfRange for one that is not in the chain |
| Method 3.35 | TakeOverDanteBlocks(Device ID) | Operate. That engine (this one, one of the chain that is heard, or one found here, which then comes last into the chain) is the home of every block it can carry from now on: those it has, then the others, top first, as long as it has room and their sources do not arrive too late there. The blocks are then rebalanced, all in one change of the document. ParameterOutOfRange or InvalidRequest, as method 3.25, for one that is not found or not heard; ProcessingFailed for one that could send nothing now (CannotSend in its presence) |
| Method 3.36 | GetDantePresence() | What another engine of the chain reads of this one, once a second: (DeviceID, Kind, Rank, MaxBlocks, MaxChannels, Sending: the blocks it sends, at most 16, Fits: a fit (0 not measured, 1 within 5 ms, 2 within 10 ms, 3 later) for each stream it receives for the blocks, at most 64, Digest of the document it holds, 0 for none, Changes: the changes counted in it, Rebalance, CannotSend: it has no PTP clock or no wired network, so a Rebalance or Take over now gives it no block). Each fit is 0 in this build. NotImplemented where the engine carries no blocks |
| Method 3.37 | SetDanteBlockOrder(UIDs, Take over: boolean) | Operate. The priority of the blocks, top first; those it does not name follow, by number. Nothing that plays moves for it. With Take over, a block that nobody sends for want of room, and that comes above one that is sent, takes over at once: the lowest that is sent makes room and goes silent, and no other block moves. Where it takes several to make room for it and its sources, those go silent; where none would, it is refused (BufferOverflow) and the order stays. ParameterOutOfRange for a UID given twice or unknown |
| Method 3.38 | RebalanceDanteBlocks() | Operate. Each block goes to its home where that is heard, the others where they fit best, top first. A block that moves is silent for about a second: the engine that sent it stops before the other starts, so that two never send it |
| Property 3.12 | DanteLines | Class version 5; replaced by DanteBlocks in class version 7, and never raised here |
| Property 3.13 | DanteBlocks | Raised as PropertyChanged with their new generation when anything in them changes, but for the seconds of the wait: read them again |
| Property 3.1 | StreamsSeen | Raised as PropertyChanged with the list's new generation when the streams seen or the sends change |
| Property 3.2 | DevicesFound | Raised as PropertyChanged with the list's new generation when the devices found change |
| Property 3.3 | WebURL | Read with GetWebURL. Read-only, and never raised: it is set each time the AES70 server starts, and stays the same while the server runs |
| Property 3.4 | Alerts | Raised as PropertyChanged, with the GetAlerts list, when an alert is raised or cleared |
| Property 3.5 | Health | Read with GetHealth. Read-only, and never raised: it moves every second |
| Property 3.6 | AcknowledgedAlerts | Raised as PropertyChanged, with the GetAcknowledgedAlerts list, when it changes |
| Property 3.7 | EventsCleared | Raised as PropertyChanged, with the cutoff, when ClearEvents moves it |
| Property 3.8 | MetricsURL | Read with GetMetricsURL. Read-only, and never raised: it is set when the metrics listener starts |
| Property 3.9 | TrustedLeaders | Raised as PropertyChanged, with the GetTrustedLeaders answer, when the list changes |
| Property 3.10 | HeldStep | Raised as PropertyChanged, with the GetHeldStep answer, when the step read as held changes |
| Property 3.11 | OutputGroups | Raised as PropertyChanged, with the GetOutputGroups list, when it changes |
| Event 3.1 | EventAdded | One event of the event log, each time one is added |

The generation of the events is the newest event's sequence number (as a u32); it has no
property: a controller is told of each event by EventAdded.

A stream seen (one entry of GetStreamsSeen):

| Field | Type | Meaning |
|---|---|---|
| Name | string | Its session name (the SDP `s=` line): what a subscription's adaptation data names (`name: `) to receive it |
| Origin | string | The address in its description's origin (the SDP `o=` line), `a.b.c.d` |
| Session ID | u64 | The session id in that origin |
| Host | string | The address the announcement was heard from, `a.b.c.d`: the host that announces it, normally the one that sends it. A SAP packet may name another origin than the address it came from (a gateway that speaks for a device, or somebody in its name): it is this address then, and where the origin announces the same stream itself only that is listed |
| Destination | string | Where its audio goes, `a.b.c.d:port` (a multicast group, or a unicast address) |
| Channels | u16 | Its channel count |
| Encoding | string | Its encoding as SDP names it: `L16`, `L24`, `L20`, `AM824` or `x.anyway-F32` |
| Sample rate | u32 | In hertz |
| Packet time | u32 | The audio in one packet, in microseconds (1000 for 1 ms) |
| Own | boolean | One of this engine's own sends: its session id is a send's, at that send's group and port (the rule by which a send tells its own announcement from another origin's, see "Sends") |

- Every stream of every announcement the engine holds is listed, over SAP or from a RAVENNA
  device (or from the DNS server it was started with), whether or not a subscription receives
  it, in the order of name, then host, then destination. One stream described twice in one
  announcement (its second path, `a=group:DUP`, SMPTE ST 2022-7) is listed once, by its first
  section. A stream over one of the receive library's limits is not listed (it is not a stream
  found, see "The state").
- A stream goes from the list when its announcement is withdrawn or times out, and a new
  version of the announcement replaces its streams.
- Every stream of the announcements held is listed: at most 1024 announcements are held (the
  send machine's bound). Discovery tells the engine of an announcement once, not at each
  repeat, so one heard past the bound is kept waiting (up to 1280 of them) and is listed when
  a held one goes, without being heard again; one waiting that is withdrawn or times out
  stops waiting. Past that, more refused are not kept and stay unlisted until they change or
  go. Alert 12 (streams seen full) stands while any waits, for the rest of the run once more
  were refused than are kept, and while the SAP directory drops sessions (below), saying how
  many are listed and how many wait.
- The SAP directory (anyway-stream's) holds at most 1024 sessions and drops a new one past it,
  counting each repeat of one it dropped again; it names none. Its drops are taken as
  outstanding while it holds 1024, or while it dropped one in the last 300 s (its own expiry:
  a session still announcing repeats within it and is dropped again, or, with room, held).
  Alert 12 stands while they are; it clears when the directory has room and has dropped
  nothing for 300 s.
- The list is the engine's view: an engine whose network carries no announcements to it (another
  subnet, a switch that drops multicast) lists nothing of them.

A device found (one entry of GetDevicesFound):

| Field | Type | Meaning |
|---|---|---|
| Name | string | Its DNS-SD instance name: its device name (a name taken already on the network gets a number, `Studio (2)`) |
| WebSocket URL | string | `ws://a.b.c.d:port/path`, from its `_ocaws._tcp` service (AES70 over WebSocket: on an Anyway Route engine its core listener, port 65001 by default, not its page's); empty when it offers none |
| Address | string | `a.b.c.d:port`, from its `_oca._tcp` service (OCP.1 over TCP); empty when it offers none. A Dante device's is its bare address, `a.b.c.d` |
| Device ID | 16 bytes | Its TXT `aid=`, from the first of its services that carries the device core's keys; all zero when none does. A Dante device's is its cmc `id=` (below) then 8 zero bytes |
| Capabilities | u32 | Its TXT `caps=`, likewise; 0 when none does. A Dante device's is bit 16 alone |

- Every AES70 device the engine finds by DNS-SD is listed, in the order of name,
  but the engine itself. A device that announces the device core's TXT keys says what it is
  by its capability bits (bit 4: it serves AnywayEngine); Anyway Route's engine announces them
  (see "Connecting"). A device that does not is listed with a device ID of zero and
  capabilities 0; a controller tells it by its objects (the role `Anyway Engine`) or by the
  device manager's model. A
  device found on more than one address is given by its first, as anyway-control-discovery
  orders them (`DeviceRecord::candidates`: link-local last, then the lowest address).
- **Dante devices** are listed too, each with capability bit 16 (the register's `DANTE_FOUND`,
  set by the engine and never announced in TXT), whether or not it sends an AES67 stream: every
  Dante device announces Dante's own services `_netaudio-arc._udp` and `_netaudio-cmc._udp` by
  multicast DNS, and the engine browses for both and resolves them, with its own multicast DNS.
  It sends nothing else to a Dante device, and nothing of Dante's own protocols (no ARC, no
  CMC). Such an entry is named by its instance name (the device's name in Dante Controller);
  its WebSocket URL is empty (it has no AES70); its Address is the address it is found at with
  no port (IPv4 before IPv6, a routable one before a link-local one, then the one sharing the
  most leading bits with the engine's `--interface` address, so that a device on two Dante
  networks is given at its address on the engine's, then the lowest; an IPv6 link-local
  address is never given); its
  Device ID is the 8 bytes of its cmc TXT `id=` (16 hex digits: the device's EUI-64, which
  its PTP clock takes as its identity; the two were not compared on the bench) then 8 zero
  bytes, all zero when it gives none. One found on two interfaces, or by both services, is
  one entry; two of one name with different `id=`s are two. A device announcing bit 16 in
  its own TXT does not keep it: the bit is the engine's. The TXT's `mf=`, `model=` and arc's `router_vers=` have no field: the object
  `Dante Devices` has them, and the engine says
  them in its history line when it finds the device (`found by DNS-SD: Dante device "Name"
  (Audinate DIOUSBC, version 4.0.2) at a.b.c.d`). A controller that does not know bit 16 sees a
  device with no way to open it, as the register's rule (unknown bits ignored) has it. The
  browse holds both services of 2048 such devices, and the AES70 one all four services of 1024
  devices (two of 2048), on one interface, so that neither runs out before the list does. A
  device that loses its power holds its place there for up to 75 minutes; the history says when
  those and the ones found may fill it. A service whose TXT is over 1300 bytes, or that has no
  address, is never listed, and nothing says so. A hostile host on the network can make the two
  browses hold about 51 MB between them; 1,000 real devices take about 7 MB. Dante devices count toward the 1024 listed and alert 13.
- A limit: the engine browses on every IPv4 multicast interface of its computer, not only the
  `--interface` one, so a device's address may be on another network of that computer (a
  second interface, a VPN) that the page's browser cannot reach.
- A device goes from the list when its last service is withdrawn or its records expire. The
  engine does not list itself, and lists nothing until its own announcement's name is known.
  When the browse ends (multicast DNS stopped), the list is emptied and a history line says
  why.
- At most 1024 are listed, the first in that order. The browse holds up to 2048 (counting the
  engine itself), so that while more than 1024 are found alert 13 (devices found full) stands
  and says how many were found ("at least" when the browse is full too) and how many are listed;
  it clears when all are listed again. GetDevicesFound's total is the number listed.
- The list is empty when the engine was started without DNS-SD (`--no-announce` or `--discovery sap`), or could not
  start multicast DNS (a start line says why).

The WebURL is `http://` and the address and port the page's listener is bound to, ending in
`/`: the `--interface` address and the `--web` port, or with `--web 0` the port the system
gave. The page's own WebSocket is the same address with `ws://`; other pages reach the engine
at its core listener (the WebSocket URL another engine's GetDevicesFound gives). It is empty, unknown, when the engine
was started with `--no-web` or its default port 8080 was taken, and when the listener is bound to every interface (`--interface
0.0.0.0`): no one address is known to reach it. It is set each time the AES70 server starts.
A server that stopped (its listener failed) is started again by the engine, and may then be
bound to another port (with `--web 0`); every session ended with the server that stopped, so
the WebURL is never raised: a controller reads it again when it connects again.

### AnywayRoutes (role `Anyway Routes`)

A class of the register (class index 7, class ID `1.2.65535.0.0.7`, class version 2, under
OcaAgent). Version 2 added Take (3.2), the sets (3.3 to 3.5) and the place of a computer (3.6 to 3.9).
AnywayEngine's GetClocksHeard answers NotImplemented in this version. Version 1 is a channel map changed by what is to be different. SetEndpointChannelMap gives a map
whole, so of two controllers that change one stream's outputs at the same instant, the later takes
the earlier one's change back, and both are told OK. That method stays as the standard has it. An
engine without this object has only that one.

| ID | Member | Carries |
|---|---|---|
| Method 3.1 | ChangeEndpointChannelMap(Endpoint: u32, Set, Clear) | Operate. Set and Clear are channel maps (OcaMultiMap of a stream channel, u16, and an OcaPortID), as SetEndpointChannelMap's |

- **The engine joins them to the map as it stands,** in one step that no other change comes
  between, and saves it before it answers. What the call does not name stays, whoever put it there.
- **Set:** each entry's output plays that channel from then on, whatever played there; of two
  calls for one output the later holds. On a send, each entry's channel takes that input.
- **Clear:** an entry goes only if it is there as given, channel and port; one that is not is no
  error. A subscription left with no entry is removed.
- **No such endpoint:** ParameterOutOfRange, but for a call with nothing in Set, which is OK: what
  it was to take away is gone. A controller that is refused so reads the endpoints and plans again.
- The other refusals are SetEndpointChannelMap's. The endpoints are raised as after any change.
- Nothing is numbered or compared, so a call holds after a restart of the engine too.

**The place of a computer.** A place is a device ID with a number that rises each time another computer
takes it. What it is for, and the steps of a person: [routing-page.md](routing-page.md), "Replace a computer".

| ID | Member | Carries |
|---|---|---|
| Method 3.6 | GetPlace() | This computer's place: (Format: u8 = 1, DeviceID: 16 bytes, Number: u64, Version: string, Patch: long blob, Labels: long blob), the two files as text. No password is in it. Engines read it of each other once a minute. ProcessingFailed on a silent engine |
| Method 3.7 | TakePlace(Place, Known: u64) | Administer. This computer takes that place; Known is the highest number the caller knows of it, and the new number is above it. OK says that the engine now looks, not that it is done: 5 s, for a device that answers with that ID and for packets to the old sends' addresses from an address of no engine known. Nobody there: it starts again inside its program, with the place's device ID, name, routes and sends, and every session ends. Somebody there: nothing changes, and device state 6 stands until the next such call or a restart. InvalidRequest where a route or more than one send is on this computer, or it may send Dante output blocks; BufferOverflow where the patch has more streams or sends than this engine takes; ParameterError for a patch that does not read, a newer version's included; Locked with `--pinned` and `--read-only`; ProcessingFailed while it looks already. An empty Patch with a new random ID, on a silent engine only, makes it a computer of its own |
| Method 3.8 | GetPlaceState() | (DeviceID, Number: u64, State: u8, Other: string). State: 1 plays, 2 looks, 3 silent. DeviceID is the place's: on a silent engine not the ID it answers with. Other: the address of the computer that has the place, where one is known |
| Method 3.9 | SetPlacePlays(Plays: boolean) | Administer. False: this engine ends what it plays and sends, and is silent from now on, over a restart too. True, on a silent one: it looks as for TakePlace, and plays if nobody has the place |

Both changes say in the history who asked. **A silent engine** has no stream, no send, no Dante output block and no PTP service,
answers with a device ID made for this run and the name "<name> (replaced)", and refuses every change but TakePlace and
SetPlacePlays. Its sets are not read (NotImplemented).

### Health and alerts

The engine keeps a short history, a point a second for the last 5 minutes (300 points), of its
PTP clock (role, lock, offset, path delay, jitter, the leader followed) and of each subscription
(lost, late and resyncs in that second, whether it was missing, and its tightest headroom). The
rings are allocated once per clock and per subscription; nothing is kept per packet, the counts
are the ones its sessions keep (the transport object's counter sets). From them it raises **alerts**, each with
hysteresis: raised only once its condition has held for the time given, cleared only once the
opposite has held for the time given, so a condition that comes and goes stays raised. By this
**provisional** rule (times as sampled, so up to a second longer):

| Kind | Level | Raised when | Cleared when |
|---|---|---|---|
| 1 clock unlocked | fail | a PTP clock runs (role 1, 2 or 3) and is not locked for 10 s | locked, or no clock running, for 10 s |
| 2 leader changed | warn | the leader followed changes from one known leader to another (the text says from and to) | no further change for 60 s |
| 3 silence | fail | an enabled subscription is missing (no packet for 2 s) for 5 s, but not while alert 23 says that its stream is sent from another address | receiving for 5 s; at once when it is disabled or removed |
| 4 sync lost | warn | flag 4 (clock holdover: the PTP lock it is timed by is gone) for 2 s | the flag down for 10 s |
| 5 resyncing | warn | flag 512 is set (see "Resyncing": that rule has its own hysteresis) | the flag is cleared |
| 6 margin low | warn | receiving, and the headroom under 1 ms in every second for 3 s | 2 ms or more in every second for 10 s; at once when it stops receiving |
| 7 patch recovered | warn | at start: the patch file was damaged or missing and its previous copy was read in its place (the text says why; see [patch-file.md](patch-file.md)) | not while the engine runs |
| 8 patch unreadable | fail | at start: neither the patch file nor its previous copy could be read, so the engine runs with an empty patch and refuses changes | not while the engine runs |
| 9 changes not kept | warn | at start, with `--read-only`: changes are kept in memory only, and lost at a restart | not while the engine runs |
| 10 pinned | info | at start, with `--pinned`: the patch file decides, and changes are refused (Locked) | not while the engine runs |
| 11 patch edited | warn | at start: the patch file reads whole but does not match its checksum line (edited by hand with the line left in, or damaged and still whole), and is read as it is | not while the engine runs |
| 12 streams seen full | warn | an announcement is heard while 1024 are held, and is not held (the text says how many are listed and how many wait); or the SAP directory is full, or dropped a session in the last 300 s | none waits (or, once more were refused than wait, not while the engine runs), and the SAP directory has room and has dropped nothing for 300 s |
| 13 devices found full | warn | more than 1024 devices are found by DNS-SD (the text says how many were found and that the first 1024 are listed) | 1024 or fewer are found |
| 14 keys not announced | warn | the announcer refuses the device core's TXT keys, or cannot write the record (the text says why) | good keys go out |
| 15 leader thrashing | fail | the leader followed changed 3 or more times in 10 min (SMPTE ER 1009 5.11; the text says how many and between which clocks) | no change for 10 min |
| 16 leader contested | fail | Anyway Stream says another host sends in the name of the leader followed (LeaderContested; ER 1009 5.4, 5.5; the text names its port identity). Said again while it stands (Stream says it each minute while it lasts), it is held again; the event log takes only the first. In `/metrics` the kind is `leader_contested`, and for one release `master_contested` too (**deprecated**) | 10 min after the newest |
| 17 leader stepped | warn | the time given stepped while the grandmaster stayed the same (not after a sleep, not on a handover; ER 1009 5.12, 5.13; the text says by how much). A further step while it stands is held in the same alert, whose text then says the largest step and its leader, how many and the last and its leader (so a large step and the small relock after it reads as the large one); each step is its own event, even one that reads the same as the one before | 10 min after the newest |
| 18 path delay jumped | warn | the path delay to the leader moved beyond the lock bound (ER 1009 5.12, 5.13; the text says from and to). A further change while it stands is held in the same alert, whose text then says the newest, how many and the lowest and highest delay moved to; it is logged as an event only when it moves to a delay more than 1 ms (Stream's lock bound, the smallest change it says) beyond every delay already logged, so a delay wandering on Wi-Fi does not fill the event log (Stream takes delays from -1 ms to 10 ms only, so at most about a dozen more lines while the alert stands) | 10 min after the newest |
| 19 clock role set from another host | warn | SetClockSettings changed the clock role from a session on another host (not loopback, not the local way in); the text names the session (name, principal, or `anonymous`) and its peer. ER 1009 5.14 over AES70: every session may set it until secure control (F4) | 1 h after the newest |
| 20 PTP excess traffic | warn | over a 10 s window, the Syncs from the port of the leader followed come at more than 1.5 times the rate its Syncs state (logMessageInterval), or a PTP management message was refused for its rate (ER 1009 5.4, 5.5, 5.8, 5.9; the text says the rates, or how many were refused). Only a stated interval of -7 (128 a second) to 4 (one each 16 s) is a rate: 127 says none is stated, and any other value is out of what any profile uses (perhaps forged) and is suspect: neither is judged. A change of the leader followed, or of the interval it states, starts the window again with no verdict on the one it cut | 60 s of windows within; at once when no clock runs |
| 21 step held | fail | with `--ptp-max-step` (off by default), the step guard of a clock holds a step of the leader's time beyond the limit while the grandmaster stayed the same: that clock keeps its old time (ER 1009 5.12, 5.13). One alert for each PTP domain whose clock holds one (the engine's, or one a stream or a send names); the text says by how much and the domain | the step is no longer held: accepted, gone back, or the guard let it go (a sleep); at once when no clock runs |
| 22 leader refused | warn | the trusted-leader list is on (off by default) and a clock of this engine heard Announces naming a grandmaster the list does not hold: it is not followed, and does not hold the engine's clock back from serving (ER 1009 5.2). One alert; its text names the grandmasters refused in the last minute (at most 8 a clock), and follows them | none was heard for a minute, the list now holds them, or the list is turned off |
| 23 address taken | fail | a subscription's stream is gone and another name is announced at its address: it is silent, not playing that device. Also while somebody sends to its address who is not told to be its own (below), with what a person can do. The text ends with "Route it again to play it" when pointing the subscription at its stream again plays it, and with "If it is the same device, take its new name to play it" when exactly one other name is announced at the first path's group and port, no other subscription plays that stream, it was not announced at another address before, and the device IDs do not say that it is another device: pointing the subscription at that name (SetEndpointAdaptationData, no description needed) keeps its outputs and plays it. The text names both: "Pulpit is gone; its address is now used by Dressing room". About the subscription; cleared when its own name is announced again, or the other goes. When its unit gave the address another name before (renamed, with no withdrawal heard) and it fell silent since, which name sends cannot be told: the text says so, and a person who points the subscription at its stream again plays it; else it waits until the old name times out, 300 s at most |
| 24 unit replaced | warn | a subscription plays another unit than the one it is known by, or one that cannot be told to be the same (flag 1 of its state), or one that nothing says is its own: that holds while it plays, after a restart too. The text names both, by device ID, address and session. Cleared when a person points the subscription at its stream again (below), or when the unit turns out to be the known one. Where a unit that a person accepted and the one announced both send, the text ends with "Also sending: " and the address of the one that does not play: a description sent from there changes over to it, as for alert 33 |
| 25 same device ID | warn | a device found by DNS-SD states this device's ID ("Another device has this device's ID: Laptop (2) at 192.0.2.7:65001"; at most 4 are named): two computers made from one disk image. A controller that goes by the ID may take one for the other. To give the copy its own, stop its engine, delete `device-id` beside its patch file, and with it `dante.toml` and `dante.toml.previous` where they are there (the ID is taken from them, and the Dante output blocks are the other computer's), and start it | none found does |
| 26 another NMOS system | warn | at start, the NMOS System API read (IS-09) is of another system than the last time: the engine may have been moved. The text names the new and the old one; nothing is changed for it | not while the engine runs; the new one is the known one at the next start |
| 27 the NMOS system's PTP domain | warn | at start, the NMOS System API read says another PTP domain than the engine's; the text names both, and the engine stays on its own | not while the engine runs |
| 28 slow NMOS heartbeat | warn | at start, the NMOS System API read asks for heartbeats more than 60 s apart: a registry may drop the engine in between (many do after 12 s), and controllers then do not see it. The text names the system and the interval | not while the engine runs |
| 29 address shared | warn | a subscription plays on from an address where another name is announced too. The text names both. Cleared when the other goes, or when the audio stops (then alert 23 says what holds). |
| 30 patch over profile | fail | Two cases, each named. **No room for their audio:** the received audio of all streams may take 8 MB with `--profile small`, 128 MB ordinarily, counted by the channels used here (0.5 MB for a stream and 0.25 MB for each such channel). A stream that finds no room is held and tried again by itself; the text says how much there is for all, and which streams take the most (at most three). An edit that would take more than there is beside the streams whose packets come, is refused as below; one that takes less never is. **What plays goes on:** a change of map that finds no room all the same is made in part: an output that keeps its channel plays on, what an output is no longer given stops at once, and what is added plays as far as there is room, in the order of the outputs; the rest waits; the text names it ("playing in part"), and the history says so again if it still waits after 30 s. This is so too when the sender moves or describes itself anew, and when the sound device goes away and comes back: the outputs that played and are still asked for the same channel come first. A stream that did not play before begins only with all its channels, so after a restart of the engine the whole stream waits: what played before is not kept in the patch. With all the memory taken, a change is made within what the stream has: an output that keeps its channel has no break; one given another channel stops without a fade and is silent for about 0.2 s. A stream with no packet for 5 s gives its memory to another that needs it, and is held if it finds none when it comes back. Where a patch asks for more than there is from the start (it was made on a larger engine), the first joined play, and after a restart others may. A stream of two paths that fell back to one plays on it alone while there is no memory for a second session beside it (flag 32, and in the history "one path only: no memory for the second"). **Too many:** the patch holds more streams or sends that are on than this engine runs (`--profile small`: 8 played, 4 sent), as when it was made on a larger one. The first in the patch's order run; the text names those that do not (at most 8 of each, then how many more) and says how many to switch off or remove. The patch and its file are not changed, and each one held back says so in its state (held, never disabled). Switching one on, or adding one, that would be held is refused (BufferOverflow), and the history says how many run, how many are on and how many to switch off first. One that is switched off gives its place to the next held one, and cannot come back until there is room. The ones that run are then the same after a restart; only where the patch file was changed while the engine was off (by hand, or by another engine) may others run: the first in its order | enough are switched off or removed, or the engine is started with `--profile ordinary` |
| 31 NMOS registry refuses | warn | the NMOS registry refused the engine, or some of its entries (a 4xx to a registration). The text names the registry, at most three entries, how many more, and the status; whether controllers there do not see them or see them as they were before; and that the registry's own log says why. It follows what is refused | the registry has taken them, or everything is sent afresh |
| 32 sound given up | fail | with `--watchdog-sound` (off by default): the engine was ended 3 times because its sound stood still, with no 10 good minutes since, and it did again. It goes on without being ended for that. The alert stands after a restart too | the sound card's thread has gone round for 10 minutes without standing still |
| 33 may be another | warn | a subscription plays from the address its device is known at, but as a new session (another session ID in the description), and DNS-SD finds the device's ID only at another address. Two things look so: another device took over the address and the name with no gap, or the device itself has two addresses and started again. Nothing is changed for it. The text ends with "Its device is found at" and the address. To change over to that one, set the subscription's adaptation data to the same name with its description as sent from there (origin and source filter, the same group and port); its name alone says that what plays is right | the device is found at the old address again, a person says which it is, or nothing plays |
| 34 channels not sent | warn | a subscription receives a stream that does not have all the channels its map uses (its sender has fewer now). The text names the numbers that are not there. The outputs on them are silent; the others play. A map goes by number: if another channel than the last was taken away, the others have moved up, and the text says to check what plays. Each change of the number of channels is a history line, also when none is missing | the stream has them all again, the map uses none of them, or nothing is received |
| 35 output away | fail | a stream that is on is routed to a sound output that is not here (pulled out). It is silent, and played nowhere else. The text names each such output. Also one that is back with fewer channels than something is routed to ("has only 2 outputs now"), and the Speakers where the computer uses none of its outputs ("no output chosen"), or, with something on App 1 or 2, has shown none since the update to 0.1.0-beta.7 ("no sound output here yet") | the output is back, or nothing is routed to it |
| 36 output failed | fail | a stream that is on is routed to a sound output that is here and could not be opened; it is tried again. The text says why | it is open, gone, or nothing is routed to it |
| 37 patch not saved | fail | the patch file could not be written, or what would be written could not be read again: the last good file stays, and the engine runs on with what it has. The text says why | a save works |
| 38 spare plays | info | a stream that is on is routed to a sound output that is gone, and plays on another device of its name instead. The text names it, and says when the first one is back: that has outputs of its own then, and nothing moves by itself | nothing is routed to the spare, or it is gone |
| 39 line address shared | fail | another device sends to the address of one of this engine's Dante output blocks. If it was there first (or is first heard within 3 s of the block's start), the block is not sent beside it, and starts by itself 5 s after that one has gone. If it came later, the block goes on, since its receiver would else play the other device alone; what the receiver plays of two is not known. The text names the address. That may be the computer that carried the blocks before, or one whose disk or folder is a copy of this one's: a block that this computer sends stays, whoever sends beside it; one that it finds sent when it starts, as after a power cut or a loss of the clock, waits until that one has stopped. Of two that did not hear each other when they started both send, and both say so | nobody else is heard there |
| 40 line receiver | warn | Withdrawn in class version 7, its number kept and never given again: a Dante output block has no receiver of its own, and nothing is said of one. (Beta.8 said here that another unit answered to the name of a Dante line's receiver) | — |
| 41 line silent | fail | a Dante output block, or a channel of one that has a source, has been silent for 7 s in sum, with no 5 s of sound between. The text says why, for each: the block is not sent (no clock, no wired network, its path does not open, nothing listens to who else sends there, too many blocks, its address is used here), or another computer carries the blocks and has not been heard: every computer that has the blocks listens for 0.1 s about every 5 s whether they are sent, and says so after three such looks, 10 to 15 s after the last packet (42 s after its own start, as the others may start later; where it cannot listen, by the announcements, which stand for up to 5 minutes after a power cut); or the source is missing, or cannot be told to be its own, or has no such channel; or it arrives and nothing of it goes out: its packets come too late for the delay (at 5 ms the text says to choose 10), are lost on their way, or its session gives none | 5 s of sound, or the channel has no source |
| 42 line other clock | fail | a Dante output block's source names another PTP leader or domain than this engine follows (the text gives both), or is not timed by PTP: it is silent, since a block sends each sample with its source's timestamp. A source that names an old leader after a change has 60 s to name the new one, and a device that lists its streams (RAVENNA) is asked again | the source is on the engine's clock |
| 43 line name taken | warn | another system on the network announces a Dante output block (told by its own description's words, `a=keywds`, not by its name) named like one of this system's, the same but for case and spaces, so that Dante Controller would list the two alike; or two blocks of this system are named alike, as they were renamed on two engines that were apart. Nothing is renamed: their addresses differ. The text gives the name and both addresses, so that the right one is chosen in Dante Controller, and one is renamed | the other one is not announced any more, or one is renamed or removed |
| 44 lines file | fail | what the blocks learned of their sources cannot be saved (a full disk), and is lost at a restart; or `dante.toml` was damaged and its previous copy is used, or both were and the blocks are lost, or it cannot be read, or it was written by a newer Anyway Route: then no block can be changed ([dante-lines-file.md](dante-lines-file.md)) | a person changes the blocks, or the file reads again |
| 45 line source | warn | a Dante output block may carry another device than the one chosen: another unit answers to the source's name, or another device is announced at its address, or may have it now (as alerts 24, 29 and 33 say it of a subscription) | a person says that it is the right one (its source given again, method 3.22; on the page "It is the right one") or routes another, or the right one is back |
| 46 lines taken away | fail | A document given by another engine of the chain (passed on by itself, method 3.27 or a pull) or by a page removed Dante output blocks. The text names them and who gave it, for each such document since a person last changed the lines here, and says how to have them back: stop the engine and copy `dante.toml.before`, the lines as they were before the first of them, over `dante.toml`. It stands after a restart too | a person changes the lines on this engine, or the lines are back |
| 47 line versions | warn | A Dante output block, who carries the blocks, or the order of blocks was changed on two engines that were apart, and their documents met when the network healed. The text gives the version that holds and the one that waits; the same version holds on every engine. Not where both chose the same. Also where a change made on this engine is lost, as the document that came is more than 256 changes ahead and no longer says whether it knew of it: the text gives both | a person routes the block, chooses the engine or the order, again |
| 48 line loses | fail | a channel of a Dante output block loses audio though it is sent: more than one frame in a hundred too late or lost in each of two spans of 10 s (too late: "choose 10 ms" only where the source's lateness, measured here as the most its newest frame lags behind the clock in a second, is covered by 10 ms, that is 8 ms; a later one is "too late for any delay", its sender or the network named); or its source's packets are longer than the delay leaves time for, which is said before any has come ("its packets are 4 ms long: choose 10 ms"); or more than one packet in a hundred leaves this computer more than 0.8 ms after it was due, in each of two such spans, which a Dante receiver with 2 ms does not play. (Not in this version:) Of two computers with one block, the one that stands by says so of the other: it sends a channel silent that this one has audio for, its packets do not all arrive (under 90 in 100), or come more than 2 ms late, or it was taken over from three times in ten minutes | three spans with nothing lost, or the other computer's packets are right again |
| 49 still heard | warn | a stream chosen for an output has not come for 2 s, and what the output played before is still heard there: it is not silenced for a stream that brings nothing. It is about the subscription chosen; the text names it, the outputs, and what is heard (with its address where both have one name). What is heard is let go of, and the output silent, once it has brought nothing for 2 s or another name is announced at its address, as nobody could tell then who is heard; and the output is silent where the stream chosen is there without the channel chosen (alert 34) | the stream has come, what was heard has stopped, or the output is to play nothing any more (which silences it at once), or something else is chosen, for which the 2 s begin anew |
| 50 another PTP program | warn | another PTP program (ptp4l, say) runs on this computer beside the engine's clock. They may not hear each other, so only one of them is to serve (`--no-serve`). Linux only | it has ended |
| 51 two of one name | warn | two devices announce one stream name, at one address or on the two paths. Raised by nothing yet, as 52 |
| 52 original back | warn | the device that another stands in for, by a person's word, is back; nothing changes over by itself |
| 53 place taken | fail | another computer has this one's place: this one is silent, sends nothing and plays nothing. The text has the other's address, or "it was seen at an earlier start" | a person has it play again or gives it a new identity (AnywayRoutes TakePlace, SetPlacePlays) |
| 54 join no cable | fail | two networks are joined by this engine's computer ([networks-file.md](networks-file.md)), and for 2 s there is no cable, or no port, in the other one. The text names the network, the port and its address | the cable is back, or the join is ended |
| 55 join other clock | fail | another clock leads in the joined network for 2 s, by its PTP identity in the text: nothing is brought over. Also a worse clock there that does not give way ("leads too"): what is brought over plays on | it leads no longer, or the join is ended |
| 56 join not followed | warn | the joined network does not get the time of home for 2 s, for another reason: a time jump that waits, a question that waits for a person, another PTP domain, another subnet at the port. The text says which. A clock lost at home is alert 1 | the time is given again, or the join is ended |

**Who announces it.** A SAP packet that comes from another address than the origin it names never
moves, silences or renames a stream that its own host announces, and a deletion sent by another host
ends nothing. Where only another host announces a stream (a gateway), a subscription goes by that: it
says so in the history (`NAME is announced by ADDRESS, for ORIGIN`), and follows only that host. What it
does not follow is said too (`: not followed`); the subscription set to the same name again while it is
silent follows it. A stream whose format or media clock offset was changed while the engine was off is
followed once its packets are seen not to fit the description kept. This stops mistakes, not a host that
forges the address it sends from. Three things a gateway's word alone does not do:

- A stream moved to another address while the engine was off is not followed there; the history says so.
- A route by the name that a gateway gives is silent while the device itself lists the same session under
  another name; that is said too.
- A new name that only a gateway gives a sender does not move a route to it.

**A description that does not fit.** Packets in another format than the description says, or with
timestamps that its media clock offset does not fit, are not played: after 0.5 s (2 s for the timestamps)
the fine state is 5, format mismatch, until the new description is there. A RAVENNA device is asked for it
again every 5 s; a SAP announcement comes by itself.

**Whose audio is played.** Each path of a subscription takes the packets of one sender, by source
address. Before a session starts the engine listens to the address for 0.1 s at a time, and what
is announced there decides:

| Announced at the address | Played |
|---|---|
| its name alone | a sender its announcement gives (origin, source filter, announcer), as soon as it sends, also while another plays; or the one known from before, or the only one that sends there. When its announcer gave the address another name too and that has not timed out, only one its announcement gives |
| another name alone | nobody (alert 23) |
| both | a sender that only its own announcement gives; else nobody (alert 23) |
| nothing | the one known from before; another only when nothing says where its unit is |

In the place of a sender known from before, one that no announcement gives is played only after
it has sent for 35 s, unless its name is announced anew meanwhile; alert 23 says who it is and
that it plays by itself then, and pointing the subscription at its stream again plays it at once.

**A device whose address changed** (a DHCP renewal). Its old announcement stands for up to 300 s,
and the source filter in it (Anyway engines give one) admits only the old address. It is followed
to the new one by itself, within seconds, when DNS-SD finds the device ID it is known by there, and
at the old address no more. Else nothing tells it from a device that only uses its name: it is
silent, alert 23 (not alert 3) says who sends and ends with "Route it again to play it", and
pointing the subscription at its stream again plays that sender. Nobody at an
address the device has left is played in its place, whatever name it announces, and alert 23 says it.
It has left it when DNS-SD finds it only elsewhere, and its stream has been announced or played from
there since, or DNS-SD finds another device at the old address. (Where DNS-SD has named both addresses
at the same time, the device has two, and an announcement from the other is no move.) DNS-SD alone is not enough: it may
name the second card of a device that never moved, and that one is never cut. So a device that takes
over the address, the name and the group with no gap, while the one that moved announces nothing (an
Anyway engine does not send beside another at its group), cannot be told from it and plays on.
If it comes as another session, alert 33 says so. Once the old announcement has
timed out, the table above and alert 24 hold.
When DNS-SD finds only another device at the address of the one the stream is known by, what that sends
is not played, and alert 23 says it. This holds over a restart of the engine. Where the other device
took the address while the engine was off, it is heard until DNS-SD has found it, and it alone, for 3 s.

After a start of the engine the stream stored has 2 s to be heard before another device's of the same name,
at another address, is followed. If that one plays (alert 24 says so) and the device stored sends
within 5 minutes of the start, for 2 s without a break, the subscription goes back to it; or press "Accept this unit" to keep the other.
Later, who plays plays on until a person points the subscription at the other.

**A unit that a person accepted** (they were asked by alert 23 or 24, and pointed the subscription at its
stream again) plays on when the one announced sends again, also after a gap and after a start of the
engine. While the accepted one is silent for 2 s the announced one plays, and plays on when it is back. In each
case alert 24 names both, and a person can change over, or say that what plays is right: then it is not
asked again about that one. The word ends when they change over to the announced one, when the
subscription is pointed at another stream, and when its stream moves to another address. An ordinary
routing is no such word: the announced one takes its place as before.
While it plays and nothing says that it is the stream's own, alert 24 says so. After a silence because it could
not be told who sends, no sender is known, also after a restart of the engine: a lone one waits
like a new one, until the unit known before has played for 35 s from the address it had. When two or more send and nothing tells which is right, none is played: the stream
needs an address of its own, or its description a source filter (`a=source-filter`).

Audio confirmed as its own, with no gap of 2 s since, plays on when another name comes to the
address (alert 29), unless that announcement gives its sender, or is the same device's under
another name. For that it is confirmed when its announcement gives the sender, when a person
routed the stream while it played, or once it has played for 35 s while its name was announced
there and no other was. Only the first two are kept in the patch file: after a restart of the
engine, a sender that has only played for long is a new one.

Two devices with one name: the one that plays goes on (flag 64). Give each its own name.

So a device whose announcement does not give the address it sends from is not known until a person
routes the stream once while it plays. Until then, after a silence because it could not be told
who sends, it waits 35 s, with alert 24 while it plays, also at each start of the engine. And when
nothing was known, alert 24 for another device in its place is not raised again after a restart of
the engine: there is nothing to compare it with.

A second path is taken only from a sender whose RTP packets are the first's. A subscription kept
as an address alone, or by an SDP that nothing has announced yet (`follow` in the
[patch file](patch-file.md)), plays whoever sends there. While it is silent and its name is
announced at another address, alert 23 says where; pointing it at its stream again takes it there.
A unicast stream on one path takes any sender; on two, only the one that brought it first (alert 23).

Kind 21 needs the operator: the held step is followed once it is accepted, with AnywayEngine's
AcceptHeldStep (see "The PTP guards", below). Starting the engine again follows it too (a
clock's first lock is never held). Leave `--ptp-max-step` off where no one is there to do
either.

### The PTP guards

Two guards against a wrong or rogue PTP leader (SMPTE ER 1009 5.2, 5.12), both **off by
default**: with neither, the best clock heard leads and every step of its time is followed, as
AES67 and the PTP profiles expect. Both are the engine's own: every clock it runs carries them
(the engine's domain's, and one a stream or a send names in another domain).

**The trusted-leader list** (GetTrustedLeaders, SetTrustedLeaders; property 3.9). On, the
engine's clocks follow only the grandmasters listed, by clock identity; the engine's own clock
always counts as listed, so an engine that may serve serves when no listed clock is heard, and
one that may not (`--no-serve`) runs unlocked. A list that is on and empty lets only the
engine's own clock lead.

- SetTrustedLeaders is **Administer**. A leader is eight hex bytes joined by `-`, in either
  case; it is kept in upper case, once (the first of each). Text that is not one, all ones or
  all zero, or a list given with On false, is **ParameterError**; more than 64 clocks is
  **ParameterOutOfRange**; a pinned engine answers **Locked**; a file that cannot be written,
  **DeviceError**. A refused edit changes nothing.
- The list is saved before the answer is given, in `ptp-guards.toml` beside the patch file (in
  memory only with `--read-only`), with a history line that names the clocks and who set it.
  It is read at the next start and in force before any clock starts. Off is a file with no
  `trusted_leaders` key (or no file). A file that is there and does not read leaves the list
  **on and empty**, and the history says why: a guard someone set is not dropped because its
  file was damaged. Set the list again, or remove the file and start the engine again.
  Under `--pinned` (the edit is refused) and `--read-only` (the list set is kept in memory
  only) the file is never written again, so there the list is closed at every start until
  the file is removed by hand. A file with a key this version does not know (written by a
  later one, then a downgrade) is no damage: the key is read past, said in the history, and
  the list is as the file gives it.
- A change reaches the running clocks at the engine's next pass (well within a second), without
  starting them again. A leader followed that is no longer listed is left at once, for the
  best listed clock already heard if there is one.
- While a clock hears a grandmaster the list refuses, alert 22 stands and names it.
- Changing the list can move the time every stream of this engine is timed by, as choosing
  another grandmaster does. Until secure control (F4) every session may administer.

**PTP by address** (off by default), for a network that passes no multicast, as behind a router.
`anyway-route run --ptp-unicast-leader <address>` (up to 8 times, for a choice of clocks) has the clock
of the engine's domain (`--domain`) ask the clocks at these addresses for their time (IEEE 1588-2019
16.1, 17.4), and follow the best. They must serve by address, and UDP 319 and 320 must be open both
ways. The engine then neither hears nor sends PTP multicast in that domain and serves nobody, whatever
its clock role. It needs the PTP ports to itself, so no other domain has a clock: a stream that names one is timed by its own packets. `--ptp-unicast-serve` is the other end: while
the engine's clock leads, machines on its own subnet that ask by address get its time (up to 64), and
those named with `--ptp-unicast-client <address>` (up to 32), beside its multicast; but by multicast alone where a clock of another domain runs already when it
starts, which the history says. IPv4 only. There is
no page for either: they are options of the program, for `ANYWAY_ROUTE_ARGS` where it runs as a service
([service.md](service.md)). Tried by Anyway Stream between two subnets against linuxptp on one computer,
not against a grandmaster of another make.

**The step guard** (`anyway-route run --ptp-max-step <ms>`; GetHeldStep, AcceptHeldStep;
property 3.10). On, a step of the followed grandmaster's time beyond the limit, while the
grandmaster stays the same, is **held**: the clock keeps the time it gave before, run on at the
leader's rate, and alert 21 stands. Whether the guard is on is the program's option, not set
over AES70.

- GetHeldStep answers one step: the engine's own domain's clock's when it holds one, else that
  of the lowest domain that does. The figure is how far the leader's time is from the time
  kept. It creeps while the step is held (the two rates differ), so the engine answers the
  figure it first read for as long as the clock's own stays within 1 ms of it; further off, it
  is read anew and HeldStep is raised.
- AcceptHeldStep(By) is **Administer** and takes only the figure GetHeldStep reads now. The
  engine gives the accept to the clock at its next pass; that clock then follows the leader's
  time, as a step, **which moves the time of everything timed by it**: every subscription and
  send of that domain resyncs. From the answer on, GetHeldStep reads that step as no longer
  held (the next domain's, if another holds one); alert 21 clears once the clock has taken
  it. An accept whose step is gone by then (the leader's time came back, the grandmaster
  changed) does nothing. It is said in the history with who accepted it.
- **A pinned engine answers Locked.** Until secure control (F4) every session of the subnet
  may administer, and a held step on an engine someone pinned is released only at the
  machine, by a restart, as before there was an accept. A read-only engine takes an accept:
  it is not a change of the patch.

Kinds 7 to 11 are about the engine (endpoint 0) and its patch file, and stand from the start
until the engine stops; a start that reads the file whole and as written has none of them but
the mode's own. Kind 14 is about the engine's DNS-SD announcement. Kinds 12, 13 and 25 are about
the engine's lists of the network: while one stands,
its text follows the count (GetAlerts reads it new, and the Alerts property is raised), without
a new alert. Level **info** (pinned) is a choice made when the engine was set up, not a fault:
it grades nothing and leaves the engine healthy. The routing page shows kinds 7 to 11 as about
the patch file, 12 to 14 as about the network, and level info as info; a controller that does
not know a kind shows its text.

The **headroom** is a second's tightest margin (between the newest frame received and the
furthest frame a block needed) plus the reach of the player's resampler: how much later the
packets could have come before silence was played. A second with no block played moves the
margin alert neither way. A second between 1 and 2 ms agrees with the margin alert as it stands,
so it stops a raise or a clear on its way: each needs its whole time held without a break.
Likewise for silence, a second neither missing nor receiving (found, or a state that plays
nothing) stops a raise or a clear on its way.

**Why these numbers** (provisional, like the rest):

- Clock unlocked, 10 s: a BMCA election, or the leader's restart, unlocks a follower for a
  few seconds as a matter of course; the alert means it did not settle.
- Leader changed, held 60 s: a change is worth seeing once; a further change within the minute
  holds the one alert again (its text says the newest change, and Alerts is raised) rather than
  raising another.
- Silence, 5 s on top of the 2 s that make a subscription missing: a sender that restarts, or a
  switch port that comes back, is missing for a few seconds; 7 s in all with no packet is a
  stream that went.
- Sync lost, 2 s up and 10 s down: holdover plays on, so it is a warning, quick to say and slow to
  take back, since a lock tends to come and go before it holds.
- Margin low, under 1 ms and back at 2 ms: 1 ms is one packet time at AES67's default, so under
  it one packet later is a gap; 2 ms, two packets, is a clear margin again, and the band between
  keeps a link that sits at the edge from raising and clearing by turns.

The summaries' windows ("the last minute", "the last 10 s") are measured on the engine's
monotonic clock, so a step of the wall clock does not stretch or shrink them; the times given
(Since, a clock point's Time) are wall-clock times.

**What it costs.** Each subscription keeps 300 points of 32 bytes (about 9.4 KiB); the clock keeps
300 points of 80 bytes (about 23.4 KiB) once; the event log at most 256 events of about 100 bytes
and their texts (tens of KiB at most). So the most a patch holds, 32 subscriptions, take about
0.3 MiB in all, and a device with 4 about 60 KiB. A point is taken once a second, at one step for each subscription;
the engine's other passes (20 a second) do not touch the history. These figures are worked out
from the layouts, not measured. A smaller ring for small devices is a later choice.

Each alert raised and cleared is said in the history (`alert: <text>`, `alert cleared: <text>`)
and in the event log, and raises the Alerts property. The transport's endpoint states and the
device manager's operational state do not change with them.

An alert (one entry of GetAlerts):

| Field | Type | Meaning |
|---|---|---|
| Sequence | u64 | Rises by one for each alert raised |
| Kind | u8 | As the table above |
| Level | u8 | 0 info, 1 warn, 2 fail |
| Endpoint ID | u32 | The subscription; 0 = the engine (the clock's alerts) |
| Since | time | When it was raised |
| Text | string | For people: `silence: no packets`, `the PTP leader changed: from ... to ...` |

The health (GetHealth):

| Field | Type | Meaning |
|---|---|---|
| Known | u16 | 1 path delay, 2 offset range, 4 jitter range; a field whose bit is clear reads 0 |
| Path delay | i64 | The mean path delay to the leader now, in nanoseconds (while following) |
| Offset min, max | i64, i64 | The offset's range over the last minute, in nanoseconds |
| Jitter min, max | i64, i64 | The jitter's range over the last minute, in nanoseconds |
| Leader changes | u64 | Since the engine started |
| Links | list | One link health per subscription, in the order of GetStates |

A link health:

| Field | Type | Meaning |
|---|---|---|
| Endpoint ID | u32 | The subscription |
| Grade | u8 | 0 off (disabled, or no point taken yet), 1 OK, 2 warn, 3 fail |
| Known | u16 | 1 headroom |
| Lost, Late, Resyncs | u64 ×3 | Over the last minute |
| Missing seconds | u64 | Seconds missing over the last minute |
| Headroom | f32 | The tightest over the last 10 s, in milliseconds |
| Missing total | u64 | Times it went missing since the engine started |

The **grade**: fail with an alert of level fail on it, or in a state that plays nothing (missing,
conflict, format mismatch, no output device, no outputs); warn with an alert of level warn, while
found but not yet receiving, or with any loss, late packet or resync in the last 10 s; OK
otherwise.

A clock point (one entry of GetClockHistory): Time (a time), Role (u8, as
the clock state's), Locked (boolean), Known (u16: 1 offset, 2 path delay, 4 jitter, 8 leader),
Offset, Path delay and Jitter (i64 each, nanoseconds), Leader (string, the identity as in the
clock state).

What Anyway Stream 0.1.0-beta.3 gives: the path delay and the jitter while following and
locked, the leader, the role and the lock; not the offset to the leader (see "A clock state"),
so the offset range stays unknown.

### The event log

Beside the history (lines for people), the engine keeps an **event log**: the newest 256 typed,
timestamped events, for a program to act on. Its kinds are numbered, and the numbering is
versioned: each event carries the version it is written in, 3 for now. A later version only adds
kinds, never renumbers or reuses one, so a controller that meets a kind it does not know shows
the text and goes on. Version 1:

| Kind | Endpoint | Made by | Text (for people) |
|---|---|---|---|
| 1 engine started | 0 | the engine | `engine started, version 0.1.0-alpha.1` |
| 2 engine stopping | 0 | the engine | `engine stopping` |
| 3 route changed | the subscription or send | who made it | `subscription "Desk": added`; also removed, source set, delay set, address set, channels mapped, enabled, disabled, renamed, second path added, second path removed, and `in the patch file` for each one read at start |
| 4 leader changed | 0 | the engine | `PTP leader changed from <identity> to <identity>` (`none` when none was known) |
| 5 alert raised | the alert's | the engine | `alert: <the alert's text>` |
| 6 alert cleared | the alert's | the engine | `alert cleared: <the alert's text>` |

Version 2 adds:

| Kind | Endpoint | Made by | Text (for people) |
|---|---|---|---|
| 7 clock role set | 0 | who made it | `clock role set to pinned primary (priority1 1), was automatic (by quality)` |

Version 3 adds what the engine's PTP clock (Anyway Stream) told of, each also an alert (16 to 18):

| Kind | Endpoint | Made by | Text (for people) |
|---|---|---|---|
| 8 leader contested | 0 | the engine | `PTP leader contested: another host sends as it: <clock identity>/<port>: ...` |
| 9 leader stepped | 0 | the engine | `PTP leader's time jumped: by 120.5 ms, same leader <identity>` |
| 10 path delay jumped | 0 | the engine | `PTP path delay jumped: 25 µs to 2025 µs, leader <identity>` |

Each event carries **who made it** as a structured Source (see "AnywayDevice and
AnywayEngine": kind, principal, name, via, peer), as each history line does. A change over
AES70 carries the session's (kind 1 local from loopback, else 2 anonymous; via 1 TCP or 2
WebSocket; the peer's address and port), the routing page's sessions among them; what the patch
file held at start is kind 0 named `patch-file`; the engine's own doing is kind 0 with no name.
No user identity is kept yet: no principal ID, no name for a session. When control is
authenticated, the principal names who.

An event (one entry of GetEvents, and the EventAdded event's data):

| Field | Type | Meaning |
|---|---|---|
| Sequence | u64 | Rises by one for each event |
| Time | time | When it happened |
| Version | u8 | The version of the kinds' numbering: 2 (kind 7 added) |
| Kind | u16 | As the table above |
| Endpoint ID | u32 | The subscription or send it is about; 0 = the engine |
| Source | Source | Who made it |
| Text | string | For people |

The log is in memory only, and starts afresh when the engine starts. At start each subscription and send the patch file holds is one event; a patch
holds at most 32 and 16, so the start stays in the log behind them. The metrics (below) do not carry it.

### Metrics

With `--metrics <port>` the engine serves Prometheus metrics at `/metrics`, on a port of its own. What it serves, its
rules and example alert rules are in [metrics.md](metrics.md).

### Levels

The block `Meters` holds, by role:

| Role | Class | What it tells |
|---|---|---|
| `Input Levels` | OcaNumericObserverList | The card's inputs, by input |
| `Output Levels` | OcaNumericObserverList | What the card's outputs play, by output |
| `Receive Levels` | OcaNumericObserverList | The received channel routed to each output, by output, before the card |
| `Send Levels` | OcaNumericObserverList | What each send's channels send: the sends in the order of GetEndpoints' output endpoints, each with its channels in order |
| `Input 1 Peak`, `Input 1 RMS`, `Send 2 Channel 1 Peak`, ... | OcaAudioLevelSensor | One value each: law Peak or law RMS, range -144 to 0 dBFS |

Each list's Observation (event 3.1) holds two values a channel, the peak and then the RMS of the
last 100 ms, in dBFS; GetObservedProperties names the sensor of each. The peak is of the samples
(not a true peak); the RMS is unweighted, a full-scale sine reading -3.01. An Observation comes ten
times a second for each list subscribed to, whatever the number of channels.

- **Not measured is NaN** in a list, and state Unknown on a sensor: an output nothing is routed to,
  a stream with no packets, a send that is off, the inputs while no send takes them. Silence is a
  reading: -144 in a list, and Underrange on a sensor. A peak that reached full scale is Overrange.
- **Only while somebody watches.** The engine measures while a session is subscribed to a list or
  a sensor, and for 5 s after one was read. The first read after a pause finds Unknown.
- **The order holds.** A list's channels are by position; when the sends change, the endpoints
  are raised before the first levels in the new order, and a period in between is told as not
  measured or left out.
- Nothing of the lists or the sensors can be set. A controller that subscribes to every sensor is
  told at most about 100 readings a second in all, each the highest peak since its last.

### Resyncing

A subscription can be receiving, every packet arriving, and still not play steadily: its playout
jumps its read position to where the stream says it should be (a **resync**, counted in
the endpoint's counter 4, "Resyncs", and in the metrics) when it finds itself far from it. One resync now and then is a clock step
or a restart. Many in a row are not: the sound device and the stream disagree on time by more
than the playout can steer (measured on ALSA's `null` device, which has no clock: hundreds a
second, the audio broken up throughout), and a controller must not show such a subscription as
playing cleanly. So, by this **provisional** rule:

- While a subscription is receiving, the flag **512 (resyncing)** is set when its playout
  jumped **3 times or more within the last 10 s**, with the line `resyncing: N resyncs in the
  last 10 s`. It is cleared only once **no** jump falls within the last 10 s, with the line
  `no longer resyncing: no resyncs in the last 10 s`, and when the subscription stops receiving
  (without a line: the new state says why). So a playout that jumps every few seconds (2 or 3
  to a window) is set once and stays set, rather than set and cleared by turns, and the clear
  comes 10 to 11 s after the last jump.
- The States property is raised when the flag is set or cleared, as for every flag, so a
  controller is told without reading the counts.
- Only AnywayDevice says it. The fine state stays receiving (3), and the transport's endpoint
  state stays Running (see "The state", above), so a controller that reads only the standard
  class sees no change.
- The engine reads the session's counts on every pass (about every 100 ms), so a jump is seen
  within about that. The window is kept from samples taken once a second, so in fact it is
  10 to 11 s, and the "10 s" of both lines means that: N can be up to a tenth more than the
  jumps of exactly the last 10 s.
- A session started anew while receiving (a new player, whose count starts again from 0) has
  its jumps counted from 0, on top of the old session's jumps, which stay in the window until
  they leave it: a set flag is not cleared by the new session alone. Jumps counted before the
  subscription receives are not counted.

### Dropouts in the history

A gap too short to make a stream `missing` (about 2 s without packets) can still be heard. The
engine writes such gaps to the history by this rule, which is **provisional** (it may change):

- While a subscription is receiving, any gap in which audio was not played for **20 ms or more**
  is a **dropout**: frames the player needed that had not arrived, or packets that never came
  (or came too late to be kept), which the player plays as faded silence. Shorter gaps, and
  losses the playout covered (a packet that came after a later one, but in time, even across
  two samples), are counted in the engine's loss counts (the final counts below, and the metrics) but are not
  dropouts and are not written.
  How "not played" is measured, and so the threshold in fact, is below.
- A dropout is written as **one line when it ends**, or when the subscription stops receiving
  first (when it goes `missing`, say), whichever comes first; it is not written again when the
  stream comes back. For example:

  ```
  dropout: 1.30 s without audio from 2026-12-13T14:47:00.000Z, 1300 packets lost
  dropout: 1.95 s without audio from 2026-12-13T14:47:00.000Z, until it stopped receiving
  dropout: 24 ms without audio from 2026-12-13T14:47:00.000Z
  dropout: 25 ms without audio from 2026-12-13T14:47:00.000Z, 25 too late to play
  dropout: 200 ms without audio from 2026-12-13T14:47:00.000Z, the sender restarted
  dropout: 100 ms without audio from 2026-12-13T14:47:00.000Z, the sender restarted (its packet numbers jumped)
  dropout: 100 ms without audio from 2026-12-13T14:47:00.000Z, 900 packets not received (the sender may have restarted)
  dropout: 1.30 s without audio from 2026-12-13T14:47:00.000Z, 1300 packets lost, and the playout resynced
  ```

  The time is when the silence began (UTC). A line with no loss count is silence with no
  packet lost or too late (packets that came after their audio was due but were kept). Packets
  lost "until it stopped receiving" are counted when the stream returns, in the counts but not
  in the line. When the packet counts cannot be trusted for a gap (below), the line says why
  instead of a loss count.
- **At most one dropout line per subscription every 10 s** (a gap ending 10 s or more after
  the last line is said). A dropout that ends sooner is counted (in the final counts and the metrics'
  `_dropouts_total` and `_dropout_seconds_total`) and
  folded into the next line said for the subscription, which then ends `; 9 more dropouts since
  the last such line, 270 ms without audio in all, the latest from <time>`; if that next line is
  the final counts, it ends `(the last 9, 270 ms, not said before, the latest from <time>)`.
- **Final counts**: when a subscription stops receiving (it goes missing, is disabled, loses
  its outputs, is removed), one line gives its counts since it began receiving, for example:

  ```
  stopped receiving after 2843 s: 2841902 packets received, 1284 lost, 0 late, 0 reordered, 0 resyncs; 1 dropout, 1.30 s without audio in all
  ```

  These too are at most one per subscription every 10 s, so a stream that comes and goes
  cannot turn the history over: the next one said ends `; 4 more times since the last such
  line`. A stop held back this way whose subscription has not received again since is said on
  its own once the 10 s are up, so its run's counts are not left to removal or the engine's
  stop. Removal is always said. A subscription removed while not receiving says its counts
  since the engine started (`removed: since the engine started, ...`), if it counted anything.
  When the engine stops, each subscription gets one line of its counts since the engine
  started: `the engine is stopping: since it started, ...` in the same form, ending `(it
  stopped receiving 4 more times, not said before)` if stops were left unsaid.

**How exactly it can tell, and the threshold in fact.** The engine samples each subscription's
session and player once a pass (about every 50 ms) on its own thread; nothing is added to the
audio thread. A gap is a run of samples that show silence; a sample in which the card played no
block says nothing and does not end one. From what Paradiso 0.1.0-beta.1 reports (its exact `ReceiveSession::counts` for packets, and the player's figures for silence), a gap's
length is the larger of two measures, and it is a dropout when that is at least 20 ms:

1. **Time played past the newest frame received**, for silence because packets had not come:
   the player's count of frames read before they arrived (`PlayerStats::underrun_frames`),
   counted only while its tightest margin (`PlayerStats::take_margin_ms`) is short by more than
   its resampler's reach (32 frames; short by less is the resampler reading ahead, not
   silence). That count runs high, by about the reach for every block (the reads overlap), so
   it is capped by the deepest the player played past the newest frame (its tightest margin
   less the reach) and by the time from the sample before the gap to the last that showed it.
   The margin is taken at the end of each block, so this measure can read **short by up to one
   device block** (at 512 frames, 10.7 ms; at 128, 2.7 ms), never long.
2. **The audio of the packets lost or too late to be kept**, for holes played as faded silence:
   their number times the audio in a packet, counted only if it fits what the gap could hold,
   the larger of two times. (a) **How long packets can have stopped**: when the count of
   packets received stopped rising for one sample or more and then rose again, the time from
   the sample before the last one by which packets had come to the one by which they came
   again. That is direct evidence of an outage, whatever the offset and whether or not the
   player has played past the newest frame yet. (b) Otherwise, for outages too short to stop a
   whole pass of packets: the time from the sample before the gap to the sample that ended it,
   plus the longest time between two of the gap's samples, plus, **if measure 1 saw at least
   20 ms of silence**, the link offset the player plays at (`PlayerStats::offset`). The offset
   is in it because the player plays the lost frames as silence an offset after they were due,
   after the packets that end the gap have come and shown no underrun, so the samples see such
   a gap close up to an offset early. It is left out when no silence was seen, so that packet
   numbers jumping forward with no gap in time are not taken for a loss. A loss that does not
   fit gives no length (below). When the stream comes back after packets stopped, the packets it lost are
   counted, so a gap that ends in lost packets that fit is measured by this exactly, at any
   block size and offset.

So the threshold is exactly 20 ms of audio for a gap that ends in lost or too-late packets. For
silence with no loss counted (a stream that stops, or packets kept after their audio had been
played), it is 20 ms measured at block ends, which reads **short by up to one device block,
never long**. Simulated (`dropouts/tests.rs`, a card model with passes of 20 and 50 ms,
jittered, never on a block):

- Lost packets, at 64-, 128- and 512-frame blocks and offsets of 2 and 10 ms: gaps of 14 and
  19 ms are never dropouts, and gaps of 20, 25 and 300 ms are each one line with the exact
  length and loss. A 1.3 s outage at 512-frame blocks, offsets of 10, 30, 70, 120 and 500 ms,
  reads `1.30 s ... 1300 packets lost` at each; with a resync as the packets come back, 1.3 s
  and 5 s outages at offsets of 10, 70 and 500 ms read in full, with the count, `..., and the
  playout resynced`.
- Outages of 30, 60, 200, 300, 450, 600 and 1300 ms at offsets of 10, 70 and 500 ms each read
  in full, length and count, and every outage from 20 to 50 ms does too (with passes of 20 and
  50 ms; those shorter than a pass are measured by (b)).
- Silence with no loss (packets kept but late by the silence plus the offset), at offsets of 2,
  10 and 70 ms (the same at each, and at either pass interval):

  | Silence played | 64 frames | 128 frames | 512 frames |
  |----------------|-----------|------------|------------|
  | 14 ms          | none      | none       | none       |
  | 19 ms          | none      | none       | none       |
  | 23 ms          | 23 ms     | 21 ms      | none       |
  | 26 ms          | 25 ms     | 24 ms      | 24 ms      |
  | 30 ms          | 29 ms     | 29 ms      | 24 ms      |
  | 300 ms         | 299 ms    | 299 ms     | 291 ms     |

  At 512 frames a silence goes unreported up to 24 ms, reads 24 ms from 25 to 34 ms and 35 ms
  from 35 ms (steps of one block, 10.7 ms). A stall of packets shorter than the link offset
  plays no silence and is not a dropout at all.

On loopback (`crates/anyway-route/tests/whole_engine.rs`, a real sender and engine, run on Linux in
CI): gaps of 10 ms, 25 ms, 1.3 s and 3 s made by losing that many 1 ms packets, and a sender
that stops for 1 s and restarts as a new session, each leave one line and none for 10 ms
(the whole line is checked; a measured length within a stated range):
`dropout: 25 ms ..., 25 packets lost`, `dropout: 1.30 s ..., 1300 packets lost`, for 3 s a line
ending `until it stopped receiving` (it went missing after about 2 s; the 3000 lost are counted
when it returns), and for the restart a line ending `, the sender restarted` with none lost (171 ms
said of a 200 ms stop in one run: with nothing lost the silence is measured, and reads short).

What is exact and what is left. The packet counts are exact: received, lost, late and
reordered are Paradiso's `ReceiveCounts`, so a dropout's "N packets lost" and the engine's own count of lost
packets (in the final counts and the metrics) are the packets that never came, not an estimate
(a test on loopback has a sender lose 300 known packets: the history line says `300 packets
lost` and the engine counts 300). A restart of the
sender (a new SSRC, a new sequence base, a timestamp jump) is not loss in these counts: Paradiso
tells it apart, and a gap in which it counted one says `, the sender restarted`. What is left:

- **The time without audio is measured, not reported.** Paradiso reports no silence played, so
  the 20 ms rule is measured from the player's figures and the loss, as above, with the limits
  below.
- **A forward jump of the packet numbers and timestamps alike** cannot be told from loss: a
  sender that skips audio, or one that restarts with the same stream identifier and numbers
  that run on as if the time had passed. Paradiso counts it lost, and the guard written for the
  older count stays for it (the wording of its lines is unchanged). A gap whose loss does not
  fit what it could hold (measure 2) takes its length from measure 1, or from the least time
  packets were seen to have stopped (from the last sample by which they had come to the last
  that saw none), whichever is longer, so it is a dropout only if one of those is 20 ms or
  more, and its line never states that loss: up to 1 s beyond what the gap could hold, the line
  says `N packets not received (the sender may have restarted)`; beyond that, `the sender
  restarted (its packet numbers jumped)`. Such a jump with no gap in time (packets continuous)
  shows neither, so it writes no line and counts no dropout: simulated with jumps of 300,
  1,000, 1,500 and 20,000 at offsets of 10 and 500 ms and passes of 20 and 50 ms. A jump after
  packets stopped for 600 ms says that outage, as a restart, at offsets of 10, 70 and 500 ms:
  558 to 589 ms (never longer than they stopped).
- **A small such jump reads as a dropout that did not happen.** A jump small enough to fit
  what the gap could hold is written, and counted, as a dropout. As measured
  with a general card model at 512-frame blocks, that is about 20 to 60 packets' worth at 20 ms
  passes and 20 to 120 at 50 ms passes when no packets were held back (for example `dropout:
  60 ms without audio from ..., 60 packets lost`), and up to the time packets were held back
  plus two passes when they were.
- **A resync** (the playout jumping its position to the stream's) during a gap changes
  nothing of the above; the line adds `, and the playout resynced`.
- **A pause with nothing lost reads short at a large offset.** A sender that pauses with its
  sequence numbers continuous (nothing lost), or whose numbers jump backward, leaves only
  measure 1, the silence played past the newest frame, and at a large link offset that is
  short by about the offset: 291 ms said of 800 ms heard at a 500 ms offset, in a general card
  model.
- **Partial loss reads as the audio missing, not the time it was broken.** Under random
  partial loss the length is the total audio missing, not the time during which the audio
  was broken: 50% loss for 2 s reads `dropout: 1.00 s without audio from ..., 1000 packets
  lost`.
- **Not lost.** A duplicate, and packets missed while the machine slept, while the interface
  was away, or while the stream had stopped for 5 s or more (Paradiso's `sender_away`), are not
  lost, so none of them is a dropout's "N packets lost". Reordered is Paradiso's
  `reordered` (a duplicate is not one).
- **A "late" packet** in Paradiso's counts is one too old to be kept at all. A packet that
  arrived after its audio had been played, but in time to be kept, is not counted as late: it
  shows only as silence played (measure 1).
- **When a gap began** is known to within a sample: from measure 1, the first sample showing it
  less the silence it showed; since the margin is taken at block ends, the start of a silence
  with no loss can be dated up to one device block early. A gap of loss alone is dated by the sample that first counted the
  loss; the loss was counted when the packet after it arrived, up to one sample (about 50 ms)
  before, and its silence was played about the delay the subscription plays at (34.5 ms wired,
  about 311 ms on Wi-Fi in the bench runs) after its packets were due: the time given can be off
  by about a sample plus that delay. Two gaps less than a sample apart are one.
- A gap across a restart of the session or the player (which fades) is not measured.

What Paradiso would need to report for the rule to be exact: per feed, the frames played as
silence for any reason (not arrived, lost, too late), counted once per frame played rather than
per frame read; per feed, the start and end (the play time) of each run of silence played, or a
small queue of them; per session, packets that arrived after the audio they carried had been
played; and those per-feed counts readable without taking a lock the receive thread takes for
every packet (the player's; the session's `counts` are already read without one).

**While it lasts.** When packets of a stream arrive and nothing of them is played for 2 s (5 s for
one that has just begun), a line says so at once, and another says when it ends. Each stream has
its own beginning and end: while nothing of it is played, it is in a line that has not ended. Those
that fall silent at once share the engine's line, which also says which are played again and which
are not. One that falls silent again within 10 s is said once more, and that ends once it has been
played for 10 s without a break. It goes by packets and blocks played, never by how loud they are,
and a subscription that is not receiving by its own state has none. After a map change the replaced
feed plays on until the new one sounds: that is played. From 0.5 s on it counts as a
dropout; one too short to be said while it lasts has a dropout line when it ends.

```
nothing of it is played, though its packets arrive
played again, after 3.30 s
nothing of 5 streams is played, though their packets arrive: Stage 1, Stage 2, Stage 3 and 2 more
3 of 5 streams are played again; 2 are not: Stage 4, Stage 5
the last 2 of 5 streams are played again, after 45.00 s: Stage 4, Stage 5
dropout: 1.30 s without audio from 2026-12-13T14:47:00.000Z, while its packets arrived
```

**A thread that stands still.** The engine's watchdog says so when the sound card's thread does for
2 s: "the sound card has stopped taking sound: nothing was played for 2 s (its thread stands
still)", and when that ends. It only says so, unless the engine was started with `--watchdog-sound`
([service.md](service.md)). A sound device opened directly (not a virtual card) is not seen this way.

A send that sends nothing for 1 s has failed, and is opened again 5 s later. If its thread does not
end within 0.5 s it is left behind, and the send goes on with a new one: "Stage 1: its thread did not
end within 500 ms and was left behind; the send can go on without it", and later "Stage 1: the thread
left behind has ended, after 4.4 s". The other sends and the received streams go on meanwhile. Of a
send switched off while its thread is held, the SAP announcement is withdrawn only once that thread
ends; until then receivers drop it by its age. Two are left behind at most: a third holds up the
engine until it ends, or until the watchdog ends the program.

## Provisional

These rules are Anyway Route's choices where neither the AES70 model, the AES70 library it is
built on, nor the device core's face settles them. They may change:

- the engine's numbers, roles, wire layouts and TXT keys are the device core's register (anyway-control-face's NUMBERS.md); AnywayRouteSubscriptions (class index 1, role "Anyway Route") is withdrawn and its numbers are never reused
- the engine's capability bits are 0 (sends), 1 (receives), 2 (follows streams by name), 4 (AnywayEngine) and 14 (hosted program), 3 (page host) while it serves the page, and 17 (settable ports) while it runs a virtual sound card
- the engine's device ID is 16 random bytes made once and kept in the file device-id beside the patch file, as 32 lower-case hex digits; a file that does not read is replaced by a new ID, which is said
- the engine's GetDeviceInfo and TXT st= say state bit 1 (locked) while it is pinned and bit 3 (the store fell back) while alert 7 or 8 stands, and no other, a boot counter and a restart count of 0 (not counted yet), and its limits: 16 sends, 32 subscriptions, 8 channels a send, a history of 1000 lines; GetMaxChannelsPerEndpoint says 64 channels a received stream
- the engine takes SetClockSettings only as a clock role (priority1 1 pinned primary, 2 pinned backup, 250 automatic, in its own domain, priority2 128, may lead; anything else is ParameterOutOfRange; a pinned role on an engine that serves no clock, started with --no-serve or --send-own-clock, is NotImplemented, and its GetClock settings then say automatic), and answers NotImplemented to SetLinkOffset, Restart and FactoryReset once the face's own checks pass (a domain over 127, a link offset on what is not a receiver, a wrong device ID are refused first, as the face refuses them), and ParameterOutOfRange to SetPowerLossRestore, having no phantom power to switch: its clock's domain is the program's option, it keeps no link offset, it has no phantom power, it is restarted by its service manager, and its patch file is its own to reset; GetLatencies answers the delay of each send's input, while one is open, and no receiver's
- GetClock's settings are the clock's domain, the priority1 of the role kept (1 pinned primary, 2 pinned backup, else 250; on an engine that serves no clock, 250), priority2 128 and never-lead false; the priorities the clock announces now are in its own dataset
- times are the system clock's (UTC, source 2), not TAI
- the engine's TXT fw= is major.minor.build: the program's major and minor version and ANYWAY_BUILD at build time (CI and publish set it to GITHUB_RUN_NUMBER), 0 without it (a local build); the full version is the device manager's
- a Dante device found by `_netaudio-arc._udp` or `_netaudio-cmc._udp` is a DevicesFound entry with capability bit 16 alone, no WebSocket URL, its bare address, and its cmc `id=` then 8 zero bytes as its Device ID
- the engine lists at most 1024 devices found (its browse holds 2048) and holds at most 1024 announcements of streams seen, with up to 1280 more waiting for room; past either, alert 13 (devices found full) or 12 (streams seen full) stands and says the count; alert 12 also stands while the SAP directory is full or dropped a session in the last 300 s
- the engine's MetricsURL is said only when `--metrics` listens on one address (its own interface's, or a given one), not on every address; acknowledged alerts and the events' cutoff are kept in memory, per run, as the alerts and the log are
- an edit refused because the engine is pinned (`anyway-route run --pinned`) answers Locked
- a send asked for over AES70 with a unicast address in its adaptation data is that session's: only the session's own peer address, whatever its role (else PermissionDenied, also from a session with no peer address), only from a session with a keep-alive of at most 10 s (else ParameterError); sent to that address and port (5004 when none is given), packet-timed on the engine's own clock, on Wi-Fi without --send-on-wifi and with no PTP lock; kept in memory only (never written to the patch file, nothing saved when it is added or ended, one found in the file dropped as the engine opens, said), not announced over SAP, listed the RAVENNA way or over NMOS (an IS-05 PATCH naming it is answered as for an unknown Sender), and ended, said in the history, within 1 s of no open session having its peer's address and port, or of that session's keep-alive being off or past 10 s; at most 4 at once (BufferOverflow past them), not two to one address and port, not re-picked (both ParameterOutOfRange); Locked on a pinned engine; other adaptation data is not read, as before (the engine picks a multicast send's address)
- an event's source (who made it) is the session's for a change over AES70, the engine itself (kind 0) for its own doing, and the engine itself named patch-file for what the patch file said at start
- the generation of the streams seen rises when the streams seen or the sends change; that of the devices found when the list changes; that of the events is the newest event's sequence number
- the controller port is 65000 by default, as Primo Mobile's virtual amp
- the device core's WebSocket listener is on port 65001 by default (anyway-control-net's WebOptions::device_core: the stateless local-network Origin rule, with the hosts of the --allow-page origins allowed too, GET /sdp/<endpoint>), announced as _ocaws._tcp; the page's listener on 8080 keeps its WebSocket for the engines' own pages, is private (anyway-control-net's WebOptions::private: not an AES70 transport, so outside AES70-3-2024 8.4.3.4.1's port range) and is not announced
- the Labels set over AES70 on the transport object, AnywayDevice and AnywayEngine are kept in the file labels.toml beside the patch file (keys streams, device, engine), not in the patch file; a file that does not read is said in the history and replaced at the next label set
- the trusted-leader list set over AES70 (AnywayEngine SetTrustedLeaders) is kept in the file ptp-guards.toml beside the patch file (key trusted_leaders; no key is off), is given to every clock the engine runs, and is refused Locked on a pinned engine; a file that does not read leaves the list on with no clock listed, which is said in the history (a key not known is read past and said, and is no such file); alert 22 (leader refused) stands while a clock hears a grandmaster the list refuses
- GetHeldStep answers one held step, the engine's own domain's first, else the lowest domain's, as the figure first read while the clock's own stays within 1 ms of it; AcceptHeldStep is given to that clock at the engine's next pass, reads as no longer held from its answer on, and is refused Locked by a pinned engine (until secure control, a held step on a pinned engine is released only by a restart at the machine); a read-only engine takes it
- the page's web listener lets in the pages of the engines found by DNS-SD and its own (anyway-control-net's OriginPolicy::Listed, an OriginList of at most 256, set again at each change of the devices found): each device's announced _ocaws._tcp way by address, by its SRV host and by the computer name read from anyway-dns's <computer>-mdns.local (since the device core, those ways are the devices' 65001 listeners, which serve no page: another engine's page reaches this engine at its own 65001 listener instead), and http://anyway.local:8080 while an engine (this one, or one found that announces itself its holder) holds that name; only hosts that pass the Host rule, not loopback nor localhost, are listed; names that are not ASCII are left out; each origin given to --allow-page is listed too

The face's own rules (the transport object, AnywayDevice and AnywayEngine, the adaptation data,
the times and sources, the counter sets, the class IDs and the organisation ID) are provisional
too, and listed in anyway-control's `crates/anyway-control-face/README.md` ("Provisional
rules", the crate's `PROVISIONAL`); every number, role, wire layout and TXT key is in its
register, `crates/anyway-control-face/NUMBERS.md`, provisional until 1.0. So are the rules this
document marks provisional where it states them: `anyway.local`, the alerts and their times,
the resyncing flag and the dropout rule.

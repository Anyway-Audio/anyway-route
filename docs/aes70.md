# Cielo over AES70

Cielo is patched over AES70 (OCA): a controller connects to the engine, sees its outputs and
inputs, adds, changes and removes the streams it receives, and makes, changes and removes the
streams it sends. Every change is saved in the patch file
(see [patch-file.md](patch-file.md)) before the controller is answered, so the engine gets the
same patch back after a restart without being told again.

## Connecting

The engine serves OCP.1 over TCP, on port **65000** unless it is started with another. It does
not announce itself on the network yet: give the controller the engine's address and port.

**There is no login.** Anyone who can reach that port on the network can see and change the
patch, as with Dante Controller. Keep the engine on a network you trust. Authenticated control
is planned for later. Announcements and audio are not checked either: anyone on the network can
announce a stream and send one (see the README).

## The objects

| Object | Role | Class | What it holds |
|---|---|---|---|
| 1 | DeviceManager | OcaDeviceManager | The engine's name (the patch's `name`), model "Cielo engine", manufacturer "Cielo", version; the operational state (below) |
| 4 | SubscriptionManager | OcaSubscriptionManager | Subscriptions to change notifications |
| 100 | Root | OcaBlock | The two objects below |
| 4096 | Streams | OcaMediaTransportApplication | The subscriptions, as input endpoints; the sends, as output endpoints; the outputs and inputs, as ports |
| 4097 | Cielo | CieloSubscriptions (an extension, below) | Fine states of subscriptions and sends, device states, the re-pick of a send's address, the event history |

The object numbers of the last two are those a new engine gives them; a controller should find
them by role in the root block.

**The device name is the patch's `name`, and SetDeviceName saves it.** A name set over AES70 is
written to the patch file before it is answered, with a line in the history; subscribed
controllers are told of the change. It is refused, and nothing changes, when it is empty or only
spaces or holds a control character (**ParameterError**), when it is longer than 255 bytes
(**ParameterOutOfRange**), or when the patch file cannot be written (**DeviceError**). The other
Sets on object 1 (role, user inventory code, message and the rest) answer **NotImplemented**.
A patch name longer than 255 bytes (255 characters outside ASCII can be) reads cut, at a
character boundary, over AES70; the patch file keeps it whole. A send's name does not follow the
device name: renaming the engine leaves every send as it was.

**The operational state (property 3.17, GetOperationalState) follows the device states** (see
"Cielo: the extension"): with none, NormalOperation and no details; with any, Fault, its details
the device state codes as big-endian 16-bit numbers, in code order (needs a wired network and no
input device together: `00 01 00 02`). A device state exists only while a send is enabled, so the
engine reads Fault exactly while some send is enabled and cannot be sent for a device-wide reason
(no wired network, no input device). It may be receiving normally all that time: Fault says
nothing about subscriptions. Subscribed controllers are told when it changes. A
controller that knows the extension reads the same states, with text, there.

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
| GetPorts, GetPortName | One port per output: direction Output, index = the output's number, name = the output's name; then one per input of the input device: direction Input, index = the input's number, name = the input's name. |
| GetMaxEndpointCounts | 16 output endpoints (sends), 32 input endpoints (subscriptions), in the model's order: MaxOutputCount, then MaxInputCount. |
| GetMaxPortsPerChannel | 1. |
| GetMaxChannelsPerEndpoint | 64, what a subscription takes: one number for both directions. A send takes at most 8 channels; a ninth channel in a send's map is refused with ParameterOutOfRange. |
| GetEndpoints, GetEndpoint | One endpoint per stored path, then one per send (below). ID = the subscription's ID (or its second path's); external ID = the sender's identity as UTF-8 text, or empty; direction Input; user label; channel map (dynamic); adaptation data (below); redundant set ID; the stream mode holds the sample rate and channel count of the last known description, when there is one. Other fields are empty or zero. |
| AddEndpoint | Adds a subscription and answers it as stored, with its new ID; an endpoint with direction Output adds a send (below). The adaptation data must name a stream (else ParameterError); a description in it must carry at most 64 channels (else ParameterOutOfRange: such a stream is never received); every port in the map must exist and every channel be 1 to 64 (else ParameterOutOfRange); the text must fit the limits below. An initial status of NotReady stores it disabled; any other, enabled. A non-zero redundant set ID that a subscription with one path already has adds that subscription's second path instead. |
| DeleteEndpoint | Removes the subscription or the send, or, given a second path's ID, only that path. |
| ApplyEndpointCommand | ConnectAndStart, Connect, Start, SetReady: enable. StopAndDisconnect, Disconnect, Stop: disable (the subscription or send is kept). None: nothing. |
| SetEndpointUserLabel | Changes the label; a send's label is its name, so this renames it. |
| SetEndpointChannelMap | Replaces the map (a send's pick of inputs), with the same checks as AddEndpoint. |
| SetEndpointAdaptationData | Points the subscription at another stream (first path's ID only), with the same 64-channel check on a description as AddEndpoint. An `identity:` line in it is ignored: the identity stored is the one the engine learns from the stream. The same name with no description keeps the description stored. On a send: ParameterError. |
| GetEndpointStatuses, GetEndpointStatus | The state (below). |
| GetEndpointCounterSets, GetEndpointCounterSet, GetEndpointCounter | Four counters per endpoint: 1 "Lost packets", 2 "Late packets", 3 "Gaps played", 4 "Resyncs"; a send's: 1 "Sent packets", 2 "Failed packets", 3 "Resyncs", 4 "Source gaps". |
| ResetEndpointCounterSet | Counts the endpoint's counters from zero again (the engine is not restarted; the reset is not saved). A send's counters start from zero at each open: a reopen after a reset drops the reset, and they read as counted. A counter falls only at a reset or a reopen. |
| GetLabel, GetOwner, GetPath | "Streams"; the root block (100); the path ["Streams"]. |

Every other method answers NotImplemented. A controller that subscribes to the object's
PropertyChanged event is told when the endpoints (property 3.10) or their statuses (3.11)
change, whoever changed them.

A refused change leaves the patch as it was:

| Answer | Why |
|---|---|
| ParameterOutOfRange | No such endpoint, port or channel; an output named twice in one map; a send's map that does not carry channels 1 to n once each, carries more than 8, or names a port that is not an input; an output endpoint with a non-zero redundant set ID (a send has no second path); text past its limit; a description of more than 64 channels; a third endpoint in a redundant set. |
| ParameterError | The adaptation data does not name a stream; the external ID is not UTF-8 text; a name, label or identity holds a control character (a newline, a tab); a second path names another stream than its set's; a send with an empty label, or a label another send has; adaptation data set on a send. |
| BufferOverflow | Already 32 subscriptions, or already 16 sends. |
| DeviceError | The patch file could not be saved (a full disk, a folder removed). Nothing changed, and the audio carries on. |

### A second path

Two endpoints with the same non-zero redundant set ID are the two paths of one subscription.
Both are stored, but the engine plays only the first for now: the second reads NotReady, and the
extension's flags say "second path not yet supported". The second endpoint must name the same
stream as the first (else ParameterError); its description is stored, and its own channel map,
label and initial status are ignored: the subscription's stand. A third endpoint in a set whose
two paths are taken is refused (ParameterOutOfRange). Nothing is stored when it is refused.

### Limits

A stream name, a label and an identity hold at most 255 characters and no control characters;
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
  conflict; a person then gives it another with the extension's RepickSendGroup (below). The
  external ID, the adaptation data and the stream mode given to AddEndpoint are not used (nor is a
  subscription's stream mode: it comes from its description), and SetEndpointAdaptationData on a
  send is ParameterError. A non-zero redundant set ID is ParameterOutOfRange: a send has no second
  path.
- An initial status of NotReady stores it disabled; any other, enabled. ApplyEndpointCommand
  enables and disables it as it does a subscription.

As read, a send's endpoint has: ID; external ID = its uid (32 hexadecimal digits) as UTF-8 text;
direction Output; user label = its name; the channel map (dynamic) of input ports; stream mode
RTP, its encoding, rate and packet time as stored (L24, 48000, 0.001 s), and its channel count;
cast mode Multicast; adaptation data (below); redundant set ID 0. Other fields are empty or zero.

The state of a send:

| What the engine sees | Endpoint state | Error code |
|---|---|---|
| Disabled | NotReady | 0 |
| Opening, no packet out yet | Connected | 0 |
| Sending | Running | 0 |
| A stored format the engine cannot send | ErrorHalt | 3 |
| Another origin announces its address | ErrorHalt | 4 |
| Anything else (no network, needs a wired network, no clock, no input device, an input picked beyond the device's, failed and retrying) | Ready | 0 |

The extension tells these apart (see "A send's state").

**What the engine does with a send.** An enabled send is opened at once at start (the engine does
not wait to hear the network first), with its stored session id, group and port, and announced
over SAP. Each channel carries the input its map names, in the map's order. It is timed by PTP
domain 0 on a wired link; on Wi-Fi, or a link whose kind the system does not say, it is not sent
(needs a wired network) unless the engine was started to allow that, and then it is sent on the
engine's own clock and flagged high latency. A PTP lock lost for less than 3 s changes nothing (the
send goes on, on the last clock it had); lost for longer, the send stops (no PTP clock) and is
withdrawn, and it is opened again when the lock returns. It is opened again by itself when a wired link
returns, when the input device comes back, and every 5 s while it has failed. A rename, a new
pick of inputs or a new clock opens it again on the same session and group, without withdrawing
it first; disabling it, deleting it, a new address and anything else that stops it withdraws its
announcement at once, and so does stopping the engine. After a restart it is the same session at
the same address to receivers (a new machine address makes it a new session to them, as SAP
knows a session by its origin). "Serving as the PTP master" (flag 8) is never set yet: the
engine follows a PTP master and does not serve as one. Another origin's announcement is a clash
when any of its streams is at a send's group and port, not only its first.

Two known limits. An input device that stops delivering audio without reporting a failure is
not seen as lost: the send goes on sending silence, shown as Sending, with its source gaps
rising (a gap is counted for each packet the capture had too little audio for). And a rename
made twice within one second can announce the second name with the same SDP version as the
first (Paradiso numbers a session's versions by the second), so a receiver may keep the first
name until the next change; that is Paradiso's to fix.

## Adaptation data

The stream an endpoint receives is named in its adaptation data, as UTF-8 text:

- line 1: `cielo-stream 1`
- line 2: `name: ` and the stream's session name (the SDP `s=` line), matched exactly
- optionally: `identity: ` and the sender's identity
- optionally: a blank line, then the stream's SDP description, as it is

Lines end in LF (CRLF is accepted). For example:

```
cielo-stream 1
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

- line 1: `cielo-send 1`
- `name: ` and its session name
- `identity: ` and its uid
- `group: ` and its address, `a.b.c.d:port`
- while it is open: a blank line, then the description it announces

```
cielo-send 1
name: Example Send
identity: 0123456789abcdef0123456789abcdef
group: 239.69.12.34:5004
```

## Cielo: the extension

What the standard class has no place for is in one extension class, **CieloSubscriptions**
(class version 2: version 1 had only the subscription members, whose IDs are unchanged), derived
from OcaAgent (it also answers GetLabel "Cielo", GetOwner and GetPath). Its class ID is
OcaAgent's, `1.2`, followed by the proprietary fields `65535`, the organisation ID in two
fields, and `1` (see "Provisional", below). Values are in OCP.1's encoding: big-endian
integers, a string as a 16-bit length and its UTF-8 bytes (the length counts characters, not
bytes), a list as a 16-bit count and its items. Its SetLabel answers NotImplemented: the label is
its role, "Cielo".

| ID | Member | Carries |
|---|---|---|
| Method 3.1 | GetStates() | A list of states |
| Method 3.2 | GetHistory(count: u16) or GetHistory(count: u16, before: u64) | A list of up to count history lines, newest first; with before, only lines whose sequence number is below it. At most 256 KiB of lines per answer (the newest that fit): to read further back, call again with before = the oldest sequence number answered. |
| Method 3.3 | GetSendStates() | A list of send states |
| Method 3.4 | GetDeviceStates() | A list of device states; empty when all is well |
| Method 3.5 | RepickSendGroup(endpoint: u32) | Gives the send a new group, picked as at creation (no send has it, no stream seen announced uses it; the port stays), saved before it answers; answers the new address, `a.b.c.d:port`. ParameterOutOfRange if the endpoint is not a send, DeviceError if the patch file cannot be written (nothing changes). The send states are raised in the call; the endpoints just after it is answered (an object raises only its own events, so the engine's announcer raises them, woken by the call). |
| Property 3.1 | States | Raised as PropertyChanged, with the GetStates list, when a state changes |
| Property 3.2 | SendStates | Raised as PropertyChanged, with the GetSendStates list, when a send's state, flags, name or address changes |
| Property 3.3 | DeviceStates | Raised as PropertyChanged, with the GetDeviceStates list, when it changes |
| Event 3.1 | HistoryAdded | One history line, each time one is added |

A state:

| Field | Type | Meaning |
|---|---|---|
| Endpoint ID | u32 | The subscription |
| Fine state | u8 | 0 disabled, 1 missing, 2 found, 3 receiving, 4 conflict, 5 format mismatch, 6 no output device, 7 no outputs |
| Flags | u16 | 1 unit replaced, 2 renamed, 4 clock holdover, 8 clock changed, 16 on the stream's own clock, 32 second path not yet supported, 64 another source carries its name (the engine stays with the stream it receives) |
| Stream name | string | |
| Identity | string | Empty when not known |
| Last heard | u64 | When a packet last arrived, in milliseconds since 1970; 0 = never |
| Delay | f32 | The delay it plays at, in milliseconds; 0 = not known |

A send's state:

| Field | Type | Meaning |
|---|---|---|
| Endpoint ID | u32 | The send |
| Fine state | u8 | 0 disabled, 1 sending, 2 opening, 3 needs a wired network, 4 no network, 5 no PTP clock, 6 no input device, 7 an input picked is beyond the device's, 8 failed (retried every 5 s), 9 a format the engine cannot send, 10 conflict: another origin announces its address (re-pick it) |
| Flags | u16 | 1 high latency (sent on a network that is not wired, which the engine was started to allow), 2 on its own clock, 4 packets are failing to leave, 8 the engine serves as the PTP master (no other is on the network) |
| Stream name | string | |
| Uid | string | 32 hexadecimal digits |
| Destination | string | Its address, `a.b.c.d:port`; in conflict, the address another origin announces |
| Sent | u64 | Packets sent since it was last opened, as of the last report (raised with a change of state, not with each packet) |

A device state:

| Field | Type | Meaning |
|---|---|---|
| Code | u16 | 1 needs a wired network (a send is enabled, the network is not wired and the engine was not started to allow that), 2 no input device (a send is enabled and there is none); 16 to 19 are kept for the sound card, and are defined when sending from it is added |
| Text | string | "needs a wired network", "no input device" |

A history line:

| Field | Type | Meaning |
|---|---|---|
| Sequence | u64 | Rises by one for each line |
| Time | u64 | Milliseconds since 1970 |
| Endpoint ID | u32 | The subscription it is about; 0 = the engine |
| Line | string | What happened, for people |

The engine keeps the newest 1000 lines. A line repeated back to back for one subscription is kept
once.

## Provisional

These rules are Cielo's choices where neither the AES70 model nor the library it is built on
settles them. They may change:

- the extension's class ID is OcaAgent's (1.2), then 65535, then the reserved byte 0 and the three organisation ID bytes packed into two 16-bit fields, then the class index 1: the layout follows the model's OcaClassAuthorityID (sentinel, reserved, organisation ID); the sentinel value and the packing are not confirmed against the text of the standard
- ORGANISATION_ID (FF FF FF) is a placeholder, not registered with the IEEE
- the extension's member IDs and wire layouts are Cielo's own, one rule per member below; members added keep the IDs of those before them
- the extension's method 3.1 GetStates and property 3.1 States
- the extension's method 3.2 GetHistory and event 3.1 HistoryAdded
- the extension's method 3.3 GetSendStates and property 3.2 SendStates (class version 2)
- the extension's method 3.4 GetDeviceStates and property 3.3 DeviceStates (class version 2)
- the extension's method 3.5 RepickSendGroup (class version 2)
- the extension's class version is 2 for the members marked so; version 1 had the others, whose IDs are unchanged
- the adaptation data formats "cielo-stream 1" and "cielo-send 1" are Cielo's own, not taken from AES70's AES67 adaptation
- a send's fine state numbers (SendFine's order, 0 disabled to 10 conflict) and flag bits (1 high latency, 2 own clock, 4 packets failing, 8 serving as the PTP master) are Cielo's own
- the device state codes (1 needs a wired network, 2 no input device; 16 to 19 kept for the card) and their texts are Cielo's own
- the device manager's operational state is NormalOperation with no details when there is no device state, else Fault with the codes as big-endian 16-bit numbers, in code order, as its details
- a send's re-pick is the extension's method RepickSendGroup (3.5), which gives it a group the engine picks, not one the controller names
- an output endpoint's map is read as the send's sources: stream channels 1 to n, each once, n at most 8, each port an input port; its external ID and adaptation data given to AddEndpoint are not used
- the transport object answers GetOwner and GetPath as aes70-device's agents do: the block holding it (the root block, 100), and a path from the root block's member down that leaves the root block out
- ErrorHalt's error codes are Cielo's own: 1 a name conflict, 2 a format the engine cannot play, 3 a send's format the engine cannot send, 4 a send's address another origin announces
- a send's endpoint status: disabled reads NotReady, opening Connected, sending Running, an unsendable format ErrorHalt 3, a conflict ErrorHalt 4, and every other state (no network, needs a wired network, no PTP clock, no input device, an input beyond the device's, failed) Ready
- GetMaxChannelsPerEndpoint answers one number for both directions, a subscription's 64; a send takes at most 8, and a ninth channel in a send's map is ParameterOutOfRange
- AddEndpoint does not use the stream mode it is given, in either direction: a subscription's comes from its description, a send's from its stored format
- a send has no second path: AddEndpoint of an output endpoint with a non-zero redundant set ID is ParameterOutOfRange
- a second path's endpoint reads NotReady: only the first path is run
- an endpoint's counter set ID is its endpoint ID as four big-endian bytes; its counters have IDs 1 to 4
- a reset's offset is dropped when the counters are of another open of the send (they start from zero at each), and for one counter when it reads below its offset: a counter falls only at a reset or a reopen
- ResetEndpointCounterSet resets the whole set and does not use its second input
- the controller port is 65000 by default, as Primo Mobile's virtual amp

Another branch adds method 3.6 GetCounters and property 3.4 Counters to the extension, under the
same class version 2; each is one more line in the list above.

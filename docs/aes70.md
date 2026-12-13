# Cielo over AES70

Cielo is patched over AES70 (OCA): a controller connects to the engine, sees its outputs, and
adds, changes and removes the streams it receives. Every change is saved in the patch file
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
| 1 | DeviceManager | OcaDeviceManager | The engine's name (the patch's `name`), model "Cielo engine", manufacturer "Cielo", version |
| 4 | SubscriptionManager | OcaSubscriptionManager | Subscriptions to change notifications |
| 100 | Root | OcaBlock | The two objects below |
| 4096 | Streams | OcaMediaTransportApplication | The subscriptions, as endpoints; the outputs, as ports |
| 4097 | Cielo | CieloSubscriptions (an extension, below) | Fine states and the event history |

The object numbers of the last two are those a new engine gives them; a controller should find
them by role in the root block.

**The device name cannot be set over AES70.** It is the patch's `name`, and the AES70 library
Cielo is built on lets its device manager change the name only in memory, answering OK while
nothing is saved; it has no way to send the change through the patch. So the engine holds the
device manager locked against writing from its own internal session (one of the 16 sessions the
server allows): SetDeviceName, and every other Set on object 1, answers **Locked**, every Get
answers as usual, and the lock state reads LockNoWrite. Change the name in the patch file, with
the engine stopped. The library holds at most 255 bytes of device name: a patch name longer than
that in bytes (255 characters outside ASCII can be) reads cut, at a character boundary, over
AES70; the patch file keeps it whole.

## Streams: the standard class

A **subscription** (one stream the engine receives) is an **input endpoint**. The sound device's
outputs are **output ports**. The channel map of an endpoint says which stream channel goes to
which output: one stream channel may feed several outputs, and an output takes one channel. An
output belongs to one subscription at a time: mapping it in one takes it away from the one that
had it.

**Channel numbers and output numbers start at 1.**

| Method | What it does |
|---|---|
| GetPorts, GetPortName | One port per output: direction Output, index = the output's number, name = the output's name. |
| GetMaxEndpointCounts | 32 inputs, 0 outputs. |
| GetMaxPortsPerChannel | 1. |
| GetMaxChannelsPerEndpoint | 64. |
| GetEndpoints, GetEndpoint | One endpoint per stored path. ID = the subscription's ID (or its second path's); external ID = the sender's identity as UTF-8 text, or empty; direction Input; user label; channel map (dynamic); adaptation data (below); redundant set ID; the stream mode holds the sample rate and channel count of the last known description, when there is one. Other fields are empty or zero. |
| AddEndpoint | Adds a subscription and answers it as stored, with its new ID. The direction must be Input (else ParameterOutOfRange); the adaptation data must name a stream (else ParameterError); a description in it must carry at most 64 channels (else ParameterOutOfRange: such a stream is never received); every port in the map must exist and every channel be 1 to 64 (else ParameterOutOfRange); the text must fit the limits below. An initial status of NotReady stores it disabled; any other, enabled. A non-zero redundant set ID that a subscription with one path already has adds that subscription's second path instead. |
| DeleteEndpoint | Removes the subscription, or, given a second path's ID, only that path. |
| ApplyEndpointCommand | ConnectAndStart, Connect, Start, SetReady: enable. StopAndDisconnect, Disconnect, Stop: disable (the subscription is kept). None: nothing. |
| SetEndpointUserLabel | Changes the label. |
| SetEndpointChannelMap | Replaces the map, with the same checks as AddEndpoint. |
| SetEndpointAdaptationData | Points the subscription at another stream (first path's ID only), with the same 64-channel check on a description as AddEndpoint. An `identity:` line in it is ignored: the identity stored is the one the engine learns from the stream. The same name with no description keeps the description stored. |
| GetEndpointStatuses, GetEndpointStatus | The state (below). |
| GetEndpointCounterSets, GetEndpointCounterSet, GetEndpointCounter | Four counters per endpoint: 1 "Lost packets", 2 "Late packets", 3 "Gaps played", 4 "Resyncs". |
| ResetEndpointCounterSet | Counts the endpoint's counters from zero again (the engine is not restarted; the reset is not saved). |
| GetLabel, GetOwner, GetPath | "Streams"; the root block (100); the path ["Streams"]. |

Every other method answers NotImplemented. A controller that subscribes to the object's
PropertyChanged event is told when the endpoints (property 3.10) or their statuses (3.11)
change, whoever changed them.

A refused change leaves the patch as it was:

| Answer | Why |
|---|---|
| ParameterOutOfRange | No such endpoint, port or channel; an output named twice in one map; an output endpoint; text past its limit; a description of more than 64 channels; a third endpoint in a redundant set. |
| ParameterError | The adaptation data does not name a stream; the external ID is not UTF-8 text; a name, label or identity holds a control character (a newline, a tab); a second path names another stream than its set's. |
| BufferOverflow | Already 32 subscriptions. |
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

## Cielo: the extension

What the standard class has no place for is in one extension class, **CieloSubscriptions**,
derived from OcaAgent (it also answers GetLabel "Cielo", GetOwner and GetPath). Its class ID is
OcaAgent's, `1.2`, followed by the proprietary fields `65535`, the organisation ID in two
fields, and `1` (see "Provisional", below). Values are in OCP.1's encoding: big-endian
integers, a string as a 16-bit length and its UTF-8 bytes (the length counts characters, not
bytes), a list as a 16-bit count and its items. Its SetLabel answers NotImplemented: the label is
its role, "Cielo".

| ID | Member | Carries |
|---|---|---|
| Method 3.1 | GetStates() | A list of states |
| Method 3.2 | GetHistory(count: u16) or GetHistory(count: u16, before: u64) | A list of up to count history lines, newest first; with before, only lines whose sequence number is below it. At most 256 KiB of lines per answer (the newest that fit): to read further back, call again with before = the oldest sequence number answered. |
| Property 3.1 | States | Raised as PropertyChanged, with the GetStates list, when a state changes |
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
- the extension's member IDs (methods 3.1 and 3.2, property 3.1, event 3.1) and its wire layouts are Cielo's own
- the device manager is held locked against writing (above) until the library lets a set device name be saved
- the adaptation data format "cielo-stream 1" is Cielo's own, not taken from AES70's AES67 adaptation
- the transport object answers GetOwner and GetPath as aes70-device's agents do: the block holding it (the root block, 100), and a path from the root block's member down that leaves the root block out
- ErrorHalt's error codes are Cielo's own: 1 a name conflict, 2 a format the engine cannot play
- a second path's endpoint reads NotReady: only the first path is run
- an endpoint's counter set ID is its endpoint ID as four big-endian bytes; its counters have IDs 1 to 4
- ResetEndpointCounterSet resets the whole set and does not use its second input
- the controller port is 65000 by default, as Primo Mobile's virtual amp

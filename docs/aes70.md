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
| 4097 | Cielo | CieloSubscriptions (an extension, below) | Fine states, receive counts and the event history |

The object numbers of the last two are those a new engine gives them; a controller should find
them by role in the root block.

**The device name is the patch's `name`, and SetDeviceName saves it.** A name set over AES70 is
written to the patch file before it is answered, with a line in the history; subscribed
controllers are told of the change. It is refused, and nothing changes, when it is empty or only
spaces or holds a control character (**ParameterError**), when it is longer than 255 bytes
(**ParameterOutOfRange**), or when the patch file cannot be written (**DeviceError**). The other
Sets on object 1 (role, user inventory code, message and the rest) answer **NotImplemented**.
A patch name longer than 255 bytes (255 characters outside ASCII can be) reads cut, at a
character boundary, over AES70; the patch file keeps it whole.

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
| GetEndpointCounterSets, GetEndpointCounterSet, GetEndpointCounter | Four counters per endpoint: 1 "Lost packets", 2 "Late packets", 3 "Gaps played", 4 "Resyncs". They are the current session's and feed's, and count from zero again when the engine joins the stream again; the extension's GetCounters (below) keeps counts across that. |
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
| Method 3.6 | GetCounters() | A list of receive counts, one per subscription, in the order of GetStates |
| Property 3.1 | States | Raised as PropertyChanged, with the GetStates list, when a state changes |
| Property 3.4 | Counters | Read with GetCounters. Read-only, and never raised as PropertyChanged: it changes with every packet, so a controller reads it when it wants it |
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

Receive counts (one entry of GetCounters):

| Field | Type | Meaning |
|---|---|---|
| Endpoint ID | u32 | The subscription |
| Receiving since | u64 | When it last began receiving, in milliseconds since 1970; 0 = never |
| Since receiving | counts | From when it last began receiving to now, or to when it stopped if it is not receiving now; all zero if it never has |
| Since start | counts | Since the engine started |

Counts are seven u64, in this order:

| Count | Meaning |
|---|---|
| Received | Packets taken from the stream |
| Lost | Packets that never arrived (by sequence number; one that turns up late is taken off) |
| Late | Packets that arrived too late to be kept |
| Reordered | Packets that arrived after a later one |
| Resyncs | Times the playout jumped its position to the stream's |
| Dropouts | Dropouts, as the rule below counts them |
| Dropout time | Their total length, in milliseconds |

The counts are the engine's own, kept in memory: they go on across the sessions and feeds the
engine starts for a subscription (a join again, a new map), they are not saved, and they start
from zero when the engine starts. A subscription removed is forgotten. When a subscription stops
receiving, and for each subscription when the engine stops, a history line gives its final counts
(see below). Neither ResetEndpointCounterSet nor anything else resets them.

A history line:

| Field | Type | Meaning |
|---|---|---|
| Sequence | u64 | Rises by one for each line |
| Time | u64 | Milliseconds since 1970 |
| Endpoint ID | u32 | The subscription it is about; 0 = the engine |
| Line | string | What happened, for people |

The engine keeps the newest 1000 lines. A line repeated back to back for one subscription is kept
once.

### Dropouts in the history

A gap too short to make a stream `missing` (about 2 s without packets) can still be heard. The
engine writes such gaps to the history by this rule, which is **provisional** (the project
manager's ruling of 2026-12-13; it may change):

- While a subscription is receiving, any gap in which audio was not played for **20 ms or more**
  is a **dropout**: frames the player needed that had not arrived, or packets that never came
  (or came too late to be kept), which the player plays as faded silence. Shorter gaps, and
  losses the playout covered (a packet that came after a later one, but in time, even across
  two samples), are counted in the loss counts above but are not dropouts and are not written.
  How "not played" is measured, and so the threshold in fact, is below.
- A dropout is written as **one line when it ends**, or when the subscription stops receiving
  first (when it goes `missing`, say), whichever comes first; it is not written again when the
  stream comes back. For example:

  ```
  dropout: 1.30 s without audio from 2026-12-13T14:47:00.000Z, 1300 packets lost
  dropout: 1.95 s without audio from 2026-12-13T14:47:00.000Z, until it stopped receiving
  dropout: 24 ms without audio from 2026-12-13T14:47:00.000Z
  dropout: 25 ms without audio from 2026-12-13T14:47:00.000Z, 25 too late to play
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
  the last line is said). A dropout that ends sooner is counted (Dropouts, Dropout time) and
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
block says nothing and does not end one. From what Paradiso 0.1.0-alpha.3 reports, a gap's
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

The other limits:

- **The packet counts can jump.** Paradiso counts lost packets as the difference of 16-bit
  sequence numbers, so a sender that restarts with a new sequence base reads as up to 32,767
  lost (in the counts as Paradiso gives them). A gap whose loss does not fit what it could
  hold (measure 2) takes its length from measure 1, or from the least time packets were seen
  to have stopped (from the last sample by which they had come to the last that saw none),
  whichever is longer, so it is a dropout only if one of those is 20 ms or more, and its line
  never states that loss: up to 1 s beyond what the gap could hold, the line says `N packets not received
  (the sender may have restarted)`; beyond that, `the sender restarted (its packet numbers
  jumped)`. A forward jump with no gap in time (packets continuous) shows neither, so it
  writes no line and counts no dropout: simulated with jumps of 300, 1,000, 1,500 and 20,000
  at offsets of 10 and 500 ms and passes of 20 and 50 ms. A jump after packets stopped for
  600 ms says that outage, as a restart, at offsets of 10, 70 and 500 ms: 558 to 589 ms
  (never longer than they stopped).
- **A small forward jump reads as a dropout that did not happen.** A forward jump with no gap
  in time that is small enough to fit what the gap could hold cannot be told from a loss: it
  is written, and counted, as a dropout. As the reviewer measured it with a general card model
  at 512-frame blocks, that is about 20 to 60 packets' worth at 20 ms passes and 20 to 120 at
  50 ms passes when no packets were held back (for example `dropout: 60 ms without audio from
  ..., 60 packets lost`), and up to the time packets were held back plus two passes when they
  were. It needs a sender that restarts with the same stream identifier and a new sequence
  base within that distance of its old one.
- **A resync** (the playout jumping its position to the stream's) during a gap changes
  nothing of the above; the line adds `, and the playout resynced`.
- **A pause with nothing lost reads short at a large offset.** A sender that pauses with its
  sequence numbers continuous (nothing lost), or whose numbers jump backward, leaves only
  measure 1, the silence played past the newest frame, and at a large link offset that is
  short by about the offset: 291 ms said of 800 ms heard at a 500 ms offset, in the reviewer's
  model.
- **Partial loss reads as the audio missing, not the time it was broken.** Under random
  partial loss the length is the total audio missing, not the time during which the audio
  was broken: 50% loss for 2 s reads `dropout: 1.00 s without audio from ..., 1000 packets
  lost`.
- **All of this is an estimate** from what the receive library (Paradiso 0.1.0-alpha.3)
  reports today, to be replaced when the library reports the silence it played exactly.
- **A duplicate packet cancels a lost one.** Paradiso counts a packet that comes again as
  reordered and takes one off lost, so duplicates can hide as many lost packets, and a dropout
  made of them.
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
played; a sequence discontinuity (a new base) told apart from loss, and a duplicate from a
reordered packet; and those per-feed counts readable without taking a lock the receive thread
takes for every packet (`ReceiveSession::stats` locks the receiver).

## Provisional

These rules are Cielo's choices where neither the AES70 model nor the library it is built on
settles them. They may change:

- the extension's class ID is OcaAgent's (1.2), then 65535, then the reserved byte 0 and the three organisation ID bytes packed into two 16-bit fields, then the class index 1: the layout follows the model's OcaClassAuthorityID (sentinel, reserved, organisation ID); the sentinel value and the packing are not confirmed against the text of the standard
- ORGANISATION_ID (FF FF FF) is a placeholder, not registered with the IEEE
- the extension's member IDs (methods 3.1, 3.2 and 3.6, properties 3.1 and 3.4, event 3.1) and its wire layouts are Cielo's own
- the receive counts read by GetCounters, and the rule for a dropout (audio not played for 20 ms or more while receiving, at most one history line every 10 s), are Cielo's own
- the adaptation data format "cielo-stream 1" is Cielo's own, not taken from AES70's AES67 adaptation
- the transport object answers GetOwner and GetPath as aes70-device's agents do: the block holding it (the root block, 100), and a path from the root block's member down that leaves the root block out
- ErrorHalt's error codes are Cielo's own: 1 a name conflict, 2 a format the engine cannot play
- a second path's endpoint reads NotReady: only the first path is run
- an endpoint's counter set ID is its endpoint ID as four big-endian bytes; its counters have IDs 1 to 4
- ResetEndpointCounterSet resets the whole set and does not use its second input
- the controller port is 65000 by default, as Primo Mobile's virtual amp

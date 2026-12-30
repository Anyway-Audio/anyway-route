# The file of the Dante lines

A **Dante line** is a stream that Anyway Route sends for one Dante receiver in AES67 mode. Its
address and its session never change, so a person subscribes the receiver to it once, in Dante
Controller; what its channels carry is chosen in Route. The lines are kept in `dante.toml`,
beside the [patch file](patch-file.md). There is none until the first line is made.

**Status.** The routing page and any AES70 controller make and change the lines ([aes70.md](aes70.md)). No
real Dante device has been tried with them yet. The format has a version number of its own; from
0.1.0-beta.8 on, a change that an older program could not read gets a new number.

**Version 2: Dante output blocks.** From the release after 0.1.0-beta.8 the file is version 2. A line
becomes a **block**: one stream with a fixed address, session and SSRC as before, now with a name, a
label per channel, a delay and a home engine of its own, and no receiver. The blocks have an order,
their priority. A version 1 file is read as blocks and written back as version 2, which beta.8 does
not read; it is kept first ([Back to beta.8](#back-to-beta8)). What is said below of lines holds for
blocks unless the section on version 2 says otherwise.

**One computer carries the lines.** What is said below of two computers with one line, and of copies that
meet, is built and tried in the lab, and out of reach in a release: no document is taken from another
computer, and a file that names two computers sends nothing and says so.

**Not to be edited by hand.** The file ends with a checksum line, as the patch file does. Unlike
there, a file that does not match it counts as damaged: one changed digit could be another
address or another channel.

## Version 2

```toml
version = 2
system = "9f3a5c0e7b2d4a6188c1d0e2f4a6b8c0"  # as in version 1 (below), and so are
own_id = "0123456789abcdef0123456789abcdef"  # last_number, gone, [chain] but for its delay_ms
last_number = 3

[chain]
rules = 1
by = "0123456789abcdef0123456789abcdef"

[[chain.computers]]
id = "0123456789abcdef0123456789abcdef"
name = "Rack PC"
kind = "conductor"                           # or "node", which is not written
rank = "primary"                             # or "secondary"; none is not written

[[chain.computers]]
id = "fedcba9876543210fedcba9876543210"
name = "Pi 2"
max_blocks = 4                               # its profile's; 0, not written: the ordinary 16
max_channels = 32                            # 0, not written: the ordinary 128

[chain.changes]
0123456789abcdef0123456789abcdef = 2

[chain.past]
mark = "2-11223344"
before = ["1-88776655"]

[order]                                      # the blocks' priority, a version as the chain is
blocks = ["c4ca4238a0b923820dcc509a6f75849b"]
rebalance = 1                                # how often Rebalance or Take over now was pressed
# scope = "c4ca4238a0b923820dcc509a6f75849b"   # the last was for this one block, dragged above one that plays
by = "0123456789abcdef0123456789abcdef"

[order.changes]
0123456789abcdef0123456789abcdef = 3

[order.past]
mark = "3-0badf00d"
before = ["2-12345678", "1-9abcdef0"]

[[line]]                                     # a block
uid = "c4ca4238a0b923820dcc509a6f75849b"
number = 3                                   # never shown; numbers stay as in version 1
session_id = 123456
origin = "192.0.2.10"
group = "239.69.12.7"
port = 5004
channels = 2                                 # a new block: 1, 2, 4 or 8; one read from version 1: 1 to 8
name = "Stage amps"                          # what Dante Controller lists: the session's name
labels = ["Amp L", ""]                       # one per channel; "" where there is none
delay_ms = 5                                 # 5 or 10, of this block
home = "0123456789abcdef0123456789abcdef"    # the engine that sends it where that is heard
by = "0123456789abcdef0123456789abcdef"

[line.changes]                               # [line.changes], [line.past] and [[line.route]] as
0123456789abcdef0123456789abcdef = 7         # in version 1; no [line.receiver]

[line.past]
mark = "7-00c0ffee"
before = ["6-01234567", "5-fedcba98"]
forgotten = 4

[[line.route]]
channel = 1
stream = "Stage box : 1"
from = 2
```

`kept_orders` holds orders set on another computer while the two were apart, as `kept_chains` does.

- **Names.** A block's name is 1 to 63 bytes of text. Two names that differ only in case, in spaces
  around them or in how many between their words are one name: Dante Controller lists transmitters by
  name, so a name like another block's, or like a stream's that is announced, is refused, naming the
  other. Renaming asks nothing: a Dante receiver kept its subscription when the session's name changed
  (MEASURED 2026-12-29).
- **Labels** are up to 40 bytes of text, without a comma, CR or LF (they are written in the
  description's `i=` line, as a Dante device writes its own).
- **Limits** are per home engine: 16 blocks and 128 channels, 4 and 32 with `--profile small`. A block
  takes one place whatever its size. One past either is refused before anything changes, the blocks
  first, then the channels: "16 of 16 Dante output blocks on Pi 2. Add a conductor, or put the block on
  another engine". A home that is not in the chain yet is put at its end with its name and limits.
- **The order.** `blocks` lists blocks top first. A block it does not name (a new one) comes after
  those it names, by number; a removed one is passed over. Setting it names each block once, and only
  blocks that are there. Two orders set apart are both kept; the one set on the computer that stands
  earlier in the chain holds, by the same rule as the chain's, so every engine ends with the same.
  Each rename, label, delay, home, order and Rebalance is one change; what an engine learns is none.
- `[chain] delay_ms` is version 1's: it is written only while it is 10, for what still sends by it, and
  goes away once each block's own is used.

### From version 1

Each line becomes one block, and keeps its `uid` (so its SSRC), number, session, origin, group, port,
channels, routes, counts and marks. It gets the name of its receiver (of two receivers of one name,
the second's has " 2" after it, the third's " 3", by number), empty labels, the chain's `delay_ms`, and
the chain's first computer as its home; the order is the lines by number. Its receiver is not kept. A
line of 3, 5, 6 or 7 channels stays so. Every engine that reads the same file makes the same blocks.

### Back to beta.8

0.1.0-beta.8 refuses a version 2 file as newer and sends nothing, so every receiver subscribed to its
lines goes silent. The first time Anyway Route loads a version 1 `dante.toml` (or recovers from a version
1 `dante.toml.previous`), it keeps that file byte for byte beside it as **`dante-v1.toml`**, before
anything is saved. Nothing writes it again; where it cannot be written, nothing is written at all and
no block can be changed. To go back:

1. Stop Anyway Route.
2. Put `dante-v1.toml` in the place of `dante.toml` (rename it), and delete `dante.toml.previous`.
3. Install and start 0.1.0-beta.8. Its lines have their old addresses, so the receivers play again.

What was changed since the upgrade (blocks, names, routes) is not in that file. Upgrading again reads it
as blocks once more; the `dante-v1.toml` that is there stays.

## One document for a system (version 1, as 0.1.0-beta.8 wrote it)

The file is the same on every computer of a system but for `own_id`. That is why a line is known by
its `uid`, never by its number, and a source by its stream's name, never by a subscription of one
computer's patch.

```toml
version = 1
last_number = 3                              # the highest a line has had
system = "9f3a5c0e7b2d4a6188c1d0e2f4a6b8c0"  # made at random with the first line
own_id = "0123456789abcdef0123456789abcdef"  # this computer's device ID; not passed on
gone = ["5d41402abc4b2a76b9719d911017c592"]  # lines removed

[chain]
rules = 1                                    # how packets are made (below)
delay_ms = 5                                 # source timestamp to the receiver's output: 5 or 10
by = "0123456789abcdef0123456789abcdef"      # the computer the last change was made on

[[chain.computers]]                          # who carries the lines, first to last
id = "0123456789abcdef0123456789abcdef"
name = "Studio A"

[chain.changes]                              # how many changes, by the computer they were made on
0123456789abcdef0123456789abcdef = 2

[chain.past]                                 # which version this is, and which it came from
mark = "2-11223344"
before = ["1-88776655"]

[[line]]
uid = "c4ca4238a0b923820dcc509a6f75849b"
number = 3                                   # "Anyway Out 3"
session_id = 123456
origin = "192.0.2.10"                        # the o= line's address
group = "239.69.12.7"
port = 5004
channels = 2                                 # 1 to 8
by = "0123456789abcdef0123456789abcdef"
set_up = true                                # a person said so; false: to be set up

[line.changes]
0123456789abcdef0123456789abcdef = 7

[line.past]
mark = "7-00c0ffee"                          # the changes that led to it, and a number made of it
before = ["6-01234567", "5-fedcba98"]        # newest first, 256 at most
forgotten = 4                                # the highest count no longer named

[line.receiver]
device = "001dc1fffe0000010000000000000000"  # Dante's 8 bytes, then 8 zero bytes
name = "Stage left amp"
model = "Example"
paired_unix_ms = 1766450000000

[[line.route]]
channel = 1                                  # of the line
stream = "Stage box : 1"                     # the source's name
from = 2                                     # its channel
unit = "device=...;by=announcement"          # the unit accepted for it (learned)
sdp = "..."                                  # its description as last known (learned)
```

`kept_chains` and `kept_lines` hold what was chosen on another computer while the two were apart
and does not hold (below), at most 16 versions of each.

**A removed line's number is not given again** (up to 3,190 lines): a Dante receiver may still ask for a
transmitter of that name. `last_number` keeps it, also when no line is left.

**What never changes.** A line's `number`, `session_id`, `origin`, `group`, `port` and `channels` are
what its receiver was subscribed to. No text brings others for a line that is there: another
computer's document that has them is refused, and a file that has them counts as damaged.

**`set_up`** is a person's word that the receiver is set up in Dante Controller, so that no browser asks for
it again, nor the page of another computer that gets the file. Nothing checks it. It is `false` for a line
just added, whatever is routed to it, and again when a person accepts another unit as its receiver: that one
has none of the settings. A line made before 0.1.0-beta.9 has no such word. It counts as set up while something
is routed to it, so nobody is asked for one in use, and the next route on it writes down which it was. An older program
passes over it: 0.1.0-beta.8 reads such a file, sends its lines, and leaves the word out when it writes the
file again. **Not reached from the page yet:** the page's "I have done this" is kept by the browser until
Anyway Control has the call that sets it (SetDanteSetUp).

**Rules 1.** L24 at 48 kHz, 48 frames a packet. A packet's sequence number is its first media
frame divided by 48, by the full count. The SSRC is the first four bytes of the line's `uid`, or 1
when they are zero. All the computers of a chain make the same packets, so an engine that does not
know the number keeps the file and sends no line.

**On the air.** The audio of a line's channel is its source's own, to the bit; its RTP timestamps are the
source's and `delay_ms` less 2 ms (what a Dante receiver adds by itself). A source that is not timed by
the PTP leader the engine follows is silence. A line stays announced
when the engine stops; its announcement is withdrawn when the line is removed.
`scripts/test-dante-lines.py` tries all this with real packets between network namespaces, and can run
one engine on a real network (`pi`).

**Two computers with one line** (in the lab alone, a build with the feature `two-computers`). One
sends, the other listens to it all the time and receives the sources too. Both make the same packets,
number for number, so a receiver that hears both plays the first of each number.

| What happens | Then | For how long |
|---|---|---|
| The one that sends falls silent | the other sends | 0.4 to 0.6 s of silence: 0.4 s and three windows of listening without it, and up to two passes of the engine |
| The one that sends has only silence, and the other has audio | the other sends too, the first gives way | 3 s, and 0.7 s as below |
| It lacks some channels only, or its packets come late or are lost | nothing changes; the other one raises alert 48 | |
| Both send (a network that was cut has joined), one lacks a channel that the other has | the one that lacks it gives way | 0.7 s at most: 0.2 s until a window has heard the other, 0.3 to 0.4 s of comparing, 0.1 s to stop |
| Both send and have the same audio | the one of the higher address gives way | 6 to 8 s |

While both send, what a receiver hears depends on what they have. The same audio by one clock: two equal
copies, and nothing is heard of it. One without the audio: **packets of silence and of sound by turns,
which is broken sound,** until that one has given way. The two halves of a network that was cut had two
PTP leaders: until the clocks agree again the two are not at the same place in the audio either. What a
Dante device makes of two packets of one number has not been tried.

If the two carry different sources, by two versions of this file, both are heard cut together until one
gives way, and by rule that may be the one with the newer version. So a second computer waits for a check
that both have the same version.

**With one computer,** as in every release, none of that holds: what another one sends is nobody's word, as
the SSRC is in every packet. A line that is sent stays, whoever sends beside it (alert 39). One that is
found sent when the engine starts waits until that has stopped. So after a power cut an old computer that
still has the lines, and is up first, sends them, with its old routes; so it does after a restart of the
other one, or a loss of its clock: a known limit. Switch it off, and the other one starts by itself. If the
two did not hear each other when they started, or the network was cut between them, both send until one is
switched off, and both say so (alert 39). Of two with a copied disk that start within 3 s of each other the
one of the lower address sends.

Where the page reaches two computers that have the lines, it offers one button, for the one that sends them
now: **Send from** it. The other is told to give them up, and the question names each line and route
that it has otherwise. One that stands by is never offered, as its copy may be an old one.

## Passed between engines

The engines of a chain pass the document to each other over AES70, with no page open
([aes70.md](aes70.md), "An engine is a controller of the other engines of its chain"). Each reads the
others' presence once a second, which carries a digest of the document each holds (the same on every
engine that holds the same, whatever each has learned of its sources for itself); pulls a document that
differs and joins it as two copies that meet are joined (below); and gives its own to one that holds
less. Each copy taken is said in the history ("a document from Pi 2: …"), what it takes away is alert 46
and what was changed on two engines apart alert 47. Another system's document is refused once and not
pulled again while that engine holds it. A document refused for a reason that passes (the engine is
pinned, it could not be saved, the file there is newer) is tried again 3.5 s later, then after twice as
long each time, at most 30 s; at once when the reason ends or the document here changes. An engine that
comes back opens nothing before it has read one other engine's document, or found none for 2.5 s.

A block that nobody changes, with a version kept beside it, is carried on by each change of the chain;
versions of it that say the same become one there, so changes made apart again and again never fill the
document.

Choosing another engine to carry the blocks (method 3.25) gives that engine the document the same way.

## A copy for another computer

The file is the way back to the same addresses when no engine of the chain is left that has the blocks:
a person copies it.

1. On the other computer Anyway Route has run once already, so that it has a `device-id` of its own.
   Without that file it takes the first computer's ID from the copy.
2. Stop Anyway Route there.
3. Copy `dante.toml` from beside the first computer's [patch file](patch-file.md) to beside the other
   one's. The first may run on: the file is always whole.
4. Start it again. It sends nothing: its page says who carries the lines.

Do it again after each change of the lines. **The copy sends what it has:** a line made since is not in it,
and a channel routed otherwise since goes back to its old source. The page lists what the copy has before
it sends it, and what it has read of the other computer if it was open when that one went.

When the first computer is gone, press **Send from this computer** under Dante on the page of the
one with the copy. It is refused while the lines are still heard, and for the first 35 s after a start.

**Without a copy** the lines are made anew. Another computer can add its first line once the old ones are not
announced any more, five minutes after the last word of the one that is gone. The new lines have new
addresses, and every receiver is subscribed again in Dante Controller.

## Reading and writing

- Written whole or not at all, with the file before it as `dante.toml.previous`.
- A file without a checksum line was cut short, and is damaged like one that does not match it.
- A damaged file is set aside (`dante.toml.damaged`) and the previous copy is used; with both damaged the
  lines are lost. Both are said (alert 44), the second at each start until there are lines again.
- When the file cannot be read (a disk error), nothing is written over it: the previous copy is sent
  from, no line can be changed, and the file is tried again every 30 s.
- Before another computer's document takes lines away, the file is kept as `dante.toml.before`. One that
  is there is not written over: it is from before the first document that took something. Once a person
  has changed the lines here it is `dante.toml.before.seen`, until the next.
- A `version` that is newer than the program is left alone: no line is sent, and none can be
  changed. A version 1 file is read as blocks; it is kept as `dante-v1.toml` first ([Back to
  beta.8](#back-to-beta8)).
- What the engine learns (`unit`, `sdp`, a receiver's new name) is saved at most once a second and is no
  change of a person's: it is not counted.

**The device ID.** The engine sends the lines only if its own ID is among `computers`. Its ID is in the
file `device-id`; when that is missing or damaged it is taken from `own_id`. When `device-id` reads and
`own_id` is another, the file came from another computer, and this one sends nothing until it is chosen: **Send from this computer** on the page, or
SetDanteChain with its ID. It is refused while another is heard sending them. To give a copied disk an ID of
its own, delete `device-id`, `dante.toml` and `dante.toml.previous`: while one of the last two is there, the
ID comes back from it.

## When two copies meet

A version of the chain, or of a line, is newer than another when it came from it: none of its counts is
lower, and the other's mark is in its `before` (or that one's count is not above `forgotten`: a change
made on a copy that is more than 256 changes behind can be lost, which is said, alert 47). The
counts alone would not tell a computer that was put back to an old copy, or whose disk was cloned,
and counted on from there: its changes would be lost without a word.
Lines made apart simply join. Where both sides changed one line, the version made on the
computer that stands earlier in the chain holds, and the other is kept beside it until somebody
changes that line (alert 47). Choosing another computer to carry the lines changes none of that:
the version that holds goes on holding (`confirmed` counts how often). A line removed anywhere stays
removed. Copies of two systems (`system`) never mix, but for a computer that has no line left.

A document given is refused as a whole, and nothing changes, when it would

- change what never changes (above);
- bring more lines, more different sources, or sources whose audio takes more memory, than this computer
  has room for, where it carries the lines alone (in a chain of several each engine holds the whole
  document, and sends what is placed on it within its own limits)
  before or after, or two lines at one address: nothing that is on the air is silenced by a document. So
  a computer may refuse the document that gives its lines to another; it then goes on sending, and the
  other stands by;
- have counts of changes far past those here (more than 1,048,576), changes from 256 computers or
  more, or rules that this version does not know;
- be longer than this computer can pass on (512 KiB, 128 KiB with `--profile small`), or have no
  line and be another system's.

What a document changes is written in the history, line by line, with who gave it; so is why one was
refused. Lines it takes away are an alert too (46).

## Two devices of one name

A source is known by its stream's name, and the lines carry one device of a name. One that is picked by its
description is known by that at once (`unit`), before it is heard, so that a namesake that plays in its
place is said (alert 45). The other one of the name is refused for a second channel while the first is
carried on another and there; when the first has gone, every channel that had it gets the one picked,
and each is a line of the history. A document names the unit but not the description: a computer that
gets the lines takes, of two that are announced, the one with that device ID, else with that session.

## Limits

16 lines (4 with `--profile small`) beside the patch's sends, and 32 sources (4) beside its
subscriptions: a line's sources are received for the lines alone, also where a subscription of the
patch is to the same stream. Their received audio has a share of the memory of its own, 64 MB (8 MB),
beside the patch's 128 MB (8 MB): 0.5 MB for a source and 0.25 MB for each channel of it that is used, at
48 kHz. A route past it is refused. A document may hold up to 256 lines on a computer that does not carry
them, or not alone. Of a file that has more than are sent, the first are, and the others are said (alert 41).
The last 1,024 lines removed are remembered; an old copy could bring back one removed before those.

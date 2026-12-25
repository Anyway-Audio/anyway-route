# The file of the Dante lines

A **Dante line** is a stream that Anyway Route sends for one Dante receiver in AES67 mode. Its
address and its session never change, so a person subscribes the receiver to it once, in Dante
Controller; what its channels carry is chosen in Route. The lines are kept in `dante.toml`,
beside the [patch file](patch-file.md). There is none until the first line is made.

**Status: provisional.** No released program writes this file yet. The format has a version number
of its own, and version 1 may still change until one does.

**Not to be edited by hand.** The file ends with a checksum line, as the patch file does. Unlike
there, a file that does not match it counts as damaged: one changed digit could be another
address or another channel.

## One document for a system

The file is the same on every computer of a system but for `own_id`. That is why a line is known by
its `uid`, never by its number, and a source by its stream's name, never by a subscription of one
computer's patch.

```toml
version = 1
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

[[line]]
uid = "c4ca4238a0b923820dcc509a6f75849b"
number = 3                                   # "Anyway Out 3"
session_id = 123456
origin = "192.0.2.10"                        # the o= line's address
group = "239.69.12.7"
port = 5004
channels = 2                                 # 1 to 8
by = "0123456789abcdef0123456789abcdef"

[line.changes]
0123456789abcdef0123456789abcdef = 7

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
and does not hold (below).

**Rules 1.** L24 at 48 kHz, 48 frames a packet. A packet's sequence number is its first media
frame divided by 48, by the full count. The SSRC is the first four bytes of the line's `uid`, or 1
when they are zero. All the computers of a chain make the same packets, so an engine that does not
know the number keeps the file and sends no line.

## Reading and writing

- Written whole or not at all, with the file before it as `dante.toml.previous`.
- A damaged file is set aside (`dante.toml.damaged`) and the previous copy is used; with both damaged the
  lines are lost, and that is said (alert 44).
- A `version` that is newer than the program is left alone: no line is sent, and none can be
  changed.
- What the engine learns (`unit`, `sdp`, a receiver's new name) is saved at most once a second and is no
  change of a person's: it is not counted.

**The device ID.** The engine sends the lines only if its own ID is among `computers`. Its ID is in the
file `device-id`; when that is missing or damaged it is taken from `own_id`. When `device-id` reads and
`own_id` is another, the file came from another computer, and this one sends nothing until it is chosen.

## When two copies meet

A copy of the chain, or of a line, is newer when none of its counts is lower and one is higher.
Lines made apart simply join. Where both sides changed one line, the version made on the
computer that stands earlier in the chain holds, and the other is kept beside it until somebody
changes that line. A line removed anywhere stays removed. Copies of two systems (`system`)
never mix.

## Limits

16 lines (4 with `--profile small`) beside the patch's sends, and 32 sources (4) that only lines use beside
its subscriptions. A document may hold more, up to 256, when two halves joined; the first 16 are
sent.

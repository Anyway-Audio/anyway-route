# Live levels and signal presence

What the engine measures, how a controller gets it, and what the page draws. The need is the
UX standard's (sections 8.2, 8.3 and 11): a level per channel, not drawn until an engine reports
one.

## What is measured

A sample peak and an RMS over 100 ms, both in dBFS (a full-scale sine is 0 peak, -3.01 RMS), at
four places:

| Group | Point | How it is read |
|---|---|---|
| Inputs | The card's captured audio, by input | The capture buffer's own lock-free reader, off the audio path |
| Sends | What each send puts in its packets, by channel (after the capture delay and any gap) | On the send's thread, after the packet is filled |
| Receives | The received channel routed to each output, before the card | The stream's ring by its lock-free reader, off the audio path |
| Outputs | What the card is given, after the mixer and the click guard | On the card's thread, after the block is rendered |

On an audio thread it is one relaxed load when nobody watches; when somebody does, one pass over
the block and two atomic operations a channel. It allocates nothing, takes no lock and makes no
system call (`crates/anyway-route/tests/levels_no_alloc.rs`).

A sample below -200 dBFS is taken as zero: its square would be a denormal number, which costs
several times an ordinary one. A channel with a sample that is not a finite number is not measured
for that period, neither silent nor a little lower; an infinite sample too, which is
no clip: what the level was is not known.

Outputs of a sound device opened directly wait for a release of Anyway Stream with
`Output::levels`: the same measuring (`anyway_stream::levels`), inside its callback. Then this
engine's own copy of it (`crates/anyway-route/src/levels.rs`, `Levels` and `Tap`) gives way to that
one, and `DeviceSink` hands it on.

Not measured, and said so: a channel whose sound is not running (no send takes the input device,
a send that is off, an output nothing is routed to, a stream with no packets), the null card's
inputs, and **the outputs of a sound device opened directly** (`--card` not given): Anyway
Stream's `Output` renders inside its own callback and has no place to measure from. The receive
level of the same output is measured there.

## States

| State | When | On the page |
|---|---|---|
| Not measured | No reading | A dotted line, and the words |
| Silent | Peak below -60 dBFS | An empty outline |
| Signal | Peak from -60 dBFS | A bar, by its length |
| Clip | A sample reached full scale, held 2 s | The bar full, with a mark at its end |

The rule is in the core (`anyway_route_core::levels`), for the page and the phone alike. The
states differ in shape, not only in colour.

## Over AES70

By the standard's classes, in anyway-control-face's `meters`: a block `Meters`, two
OcaAudioLevelSensor a channel (law Peak and law RMS), and an OcaNumericObserverList per group that
tells the whole group in one Observation every 100 ms (AES70-1-2024 8.6.4, 9.5). So a controller
that subscribes to the four lists gets 40 notifications a second for two channels or sixty-four.
A value not measured is NaN, and its sensor's state Unknown.

The engine measures only while a session is subscribed to one of these objects, or has read one
within 5 s, and every value is unknown (NaN) when that ends. While only lists are watched the
sensors are left alone. Sensors and lists are read-only and cannot be locked. A list is by position: the engine tells a changed list of endpoints before the first
levels in its order, and skips a period in which the two could differ.

### How the lists grow without breaking a released controller

A list is by position, so once released its layout is fixed. These rules hold from the first
release with levels; Anyway Control's `NUMBERS.md` has them for every device.

- **The four lists never change.** `Input Levels`, `Output Levels`, `Receive Levels` and `Send
  Levels` hold two values a channel, the peak and then the RMS, in dBFS, in the channel order
  above. No value is added between them or after them, and no meaning is changed.
- **Something new is a new list**, under a role of its own in the block `Meters`: a true peak or a
  loudness would be `Send Loudness`, say, with its own number of values a channel, observing
  sensors of its own (their law says which). A controller that does not know the role never
  subscribes to it, and is told nothing it cannot read. A new group of channels is likewise a new
  list.
- **More channels are only a longer list.** A controller takes a list whose length is not twice the
  channels it knows as not measured, and reads the endpoints and ports again; it never guesses.
  One Observation holds at most 65,535 values. A device that would pass that, or a size its
  controllers take, adds a second list (`Send Levels 2`) whose channels follow the first's.
- **The rate is read, not assumed**: GetPeriod gives it. A controller calls a level stale after ten
  periods or 1 s, whichever is longer. (The page uses 1 s while the period is 100 ms.)
- **A controller that would not rely on position need not**: GetObservedProperties names each
  value's sensor, and the sensor's role and law say what it is. It is raised when it changes.
- A list withdrawn is no longer there, and its role is never used for anything else.

## On the page

One fixed-size mark in each row's header: what that send channel sends. A column has none, since
what an output receives is the level of the send routed to it: a second mark would say the same
again. An update sets one attribute on a mark: no matrix is drawn again, and no row or column
moves. A page that hears no levels for 1 s shows "not measured".

A line under the matrix says what the marks mean ("Level sent"). An open trace says each step's
own level in words: the card's input, the send, the receive (what is **received** for the output,
before the card), and the card's output. The page subscribes to the send lists while it is seen,
and to the other three (receives, inputs, outputs) only while a trace is open.

A page follows the levels of at most 16 engines (`MAX_LEVEL_ENGINES`), the one that serves it
first, then in list order, and says so under the matrix ("Levels of 16 of 40 devices"). One engine
of 64 channels costs it about 10 ms a second (measured in Node); later it is to follow only what is
open and in view.

## In the apps

`anyway_route_app::levels`, for every app that draws a matrix of its own (the iPhone; the desktop
app shows the engine's page). Unlike the page it marks the columns too, by the **receive** lists: a
phone shows few rows at once, and the sender of what an output plays is often not among them.

- The shell says which rows and columns are on the screen (`show_levels`). Only the engines of
  those are subscribed to, and only to the list needed: rows need the sends' list, columns the
  receives'. With none on the screen, or the app in the background, no subscription is left.
- It is told at most ten times a second, and only of marks that look different; no screen is read
  anew for it. Stale after 1 s, a clip held for 2 s, as on the page.
- A list is by position, and the app reads a changed list of endpoints a moment after it is told of
  the change. So each reading is kept with the number of endpoint changes that came before it on the
  connection, and is used only when the endpoints the app has are of that very number. Without that a
  send was shown with the level of the one before it (`no_send_is_shown_with_the_level_of_another`).
- Levels do not count as a sign that an engine is answering.
- This phone's ears are read from the received streams' buffers beside the sound, only while an ear
  is on the screen: not measured while nothing plays.

**The cost** (`levels_cost`, an engine of 64 send channels and 64 outputs, 2026-12-28): each list is
one message of about 1,050 bytes ten times a second, one packet each. Both lists: 20 packets and 21 kB a
second. Ten such engines with all rows and columns on the screen: 200 packets and about 220 kB
(1.8 Mbit) a second to the phone, and at most as many acknowledgements back; half of it with rows
or columns alone; nothing when no matrix is shown.

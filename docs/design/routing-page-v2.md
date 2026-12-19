# The routing page, version 2: a mono crosspoint matrix, Swiss style

Written 2026-12-19 after the maintainer saw the first routing page live on a phone, served by
an engine on a Raspberry Pi. Decided without a meeting (the maintainer was away); the
maintainer judges the result from the draft pull request and its screenshots.

## What the maintainer asked

> "we will need to clean up the page, just too wordy and busy overall. Think Swiss design
> style. Also, I appreciate trying to connect stereo pairs automatically, but everything can be
> connected as mono like in qsys. Just give me all the I/o and I'll pick routing. Source should
> be Send, Player should be Receive. Phone optimization will be hard"

What the phone showed, top to bottom: a sentence banner ("Pi 2 route engine cannot play a
source now: it has fewer than two outputs"); one card per source with three lines of prose;
one card per player, each refusing stereo; an Alerts heading over "No alerts."; and one long
card per clock, about thirteen rows, most of them "unknown", one with a paragraph in italics.

## Decisions

1. **One crosspoint matrix, mono.** Every channel that can be sent is a row; every channel
   that can receive is a column; a cell is one click. No stereo pairs, no refusals: an engine
   with one output has one column.
2. **"Send" and "Receive"** replace "Source" and "Player" everywhere a person reads. Code and
   protocol keep their names (`subscription`, `send`, endpoints); renaming identifiers in the
   page module is done only where the old name described stereo behaviour that is gone.
3. **Values, not sentences.** A missing value is "—". Explanations move to the tooltip
   (`title`) of the cell, header or value they explain, or to a row that expands.
4. **Desktop first.** Below 700 px wide the matrix gives way to a list (one select per receive
   channel), which is usable and is not parity.
5. **No engine change was needed** (see "What the engine can do").

## The grid and type (Swiss)

- **One typeface:** the system's neo-grotesque (`"Helvetica Neue", Helvetica, Arial,
  system-ui, sans-serif`), tabular figures for every number.
- **Four sizes, two weights:** 11 px (labels, small caps by letter-spacing, upper case), 13 px
  (values, the matrix), 15 px (section titles), 24 px (the page's name). Regular 400 and bold
  700, nothing else.
- **An 8 px baseline unit.** Everything is placed on multiples of 8 px: section gaps 48, row
  height 24 in tables, cell 24 × 24 in the matrix, page margin 32 (16 on a phone).
- **Flush left, ragged right.** Section titles sit in a left column of 160 px on desktop; the
  content starts at the same x in every section, so the page reads as one column grid.
- **No chrome:** no cards, shadows, rounded corners or tinted panels. Structure comes from
  1 px hairlines (`currentColor` at low alpha) and from whitespace.
- **Colour is information only:** black on white (white on black in dark mode); one accent,
  red, means "needs attention" (no sound arriving, dropouts, a fail alert). A connected
  crosspoint that plays is a solid black square; one with a problem is red; one turned off is
  an outlined square; one the page cannot read is grey.

## The page, top to bottom

| Part | What it shows |
|---|---|
| Header | "Anyway Route" at 24 px; at the right, the link state in one word with a dot ("Live", "Connecting", "Lost", "Closed"), the served engine's name in the tooltip. |
| Status line | One line, empty unless the person did something: "Desk PC 1 → Studio Mac Speakers L", then "Done" or "Not done: <reason>". Replaces the banner. |
| Routing | The matrix (below). |
| Clocks | A table, one row per clock (below). |
| Alerts | With none, one quiet line: "Alerts —". With some, one row each: level, engine, about, text, since. |
| Events | Closed by default (`<details>`), "Events" with its count. |
| Footer | "Source (AGPL)". |

## The matrix

```
                       │ Studio Mac              │ Pi 2      │
                       │ Out         │ Send A    │ Out       │
                       │ L  R  3  4  │ 1  2  +   │ 1         │
───────────────────────┼─────────────┼───────────┼───────────┤
▾ Studio Mac           │             │           │           │
  ▾ Inputs             │             │           │           │
      In 1             │             │ ■  ·  ·   │           │
      In 2             │             │ ·  ■  ·   │           │
  ▾ Send A  2 ch       │             │           │           │
      1                │             │           │ ■         │
      2                │             │           │ ·         │
▾ 192.0.2.26           │             │           │           │
  ▸ AVIOUSBC-2210 : 2  │ (collapsed: ● where any is connected) │
```

- **Rows are Send** (what can be sent): each network stream's channels, grouped by the device
  that sends it (an engine by its name, any other device by its address), then by stream; and
  each engine's local inputs, under that engine as "Inputs". A stream a receive is connected
  to that no engine sees is listed under "Not seen".
- **Columns are Receive** (what can receive): each engine's local outputs, and each of its
  sends' channels (a send channel receives one local input), grouped by engine. A send has a
  "+" column while it has fewer than 8 channels: a click there adds a channel carrying that
  input.
- **Valid cells:** a stream channel × an engine output (a subscription); an engine's input ×
  one of its own sends' channels (the send's pick of inputs). Every other cell is blank: the
  engine cannot play an input straight to its own output, nor send a stream it receives.
- **One click toggles.** On an output column a cell turns the route on (taking the output from
  whatever had it: an output takes one channel) or off. On a send channel a click picks that
  input; the cell already picked does nothing (a send channel always carries one input).
- **Collapsible headers:** a device row, a stream row and a device column fold. A folded
  block shows one summary cell per crossing, a dot where any route inside it is on, not
  clickable.
- **State per cell:** the subscription's state (playing, dropouts, no sound arriving, turned
  off, unknown) as the cell's mark, its words and reason in the tooltip. A column whose
  engine is busy (a change on its way) or unreachable is dimmed; the error of its last change
  shows in the status line and the column header's tooltip.
- **Keyboard:** every live cell is a button in the Tab order with an `aria-label`
  ("Desk PC channel 1 to Studio Mac Speakers L, on, playing") and `aria-pressed`.

## Clocks

One row per clock, five columns, then an expand button:

| Clock | Role | State | Offset | Rank |
|---|---|---|---|---|
| Studio Mac | [Auto ▾] | Leader | — | 1/3 |
| Pi 2 | [Auto ▾] | Follower | +412 ns | 2/3 |
| 00-1D-C1-…  | — | — | — | 3/3 |

State is one word: Leader, Follower, Locking, Free-run, or "—". Rank is "n/total" within
the clock's domain. A warning (two pins of one role, a hand-set clock with a pin's
priority1) adds a red "!" after the state, its text in the tooltip and in the details. The
expanded row is the full list the page had before (clock, follows, offset, jitter,
steadiness, timestamping, role, rank, quality, path delay, jitter over the last minute,
leader changes, set by), each "unknown" shown as "—".

## The phone

Below 700 px the matrix is not drawn. In its place, for each receiving engine, a list of its
receive channels, each a label and a native `<select>` of what can feed it ("—" for nothing,
then each stream's channels grouped by stream; for a send channel, the engine's inputs). An
output and a send channel each take exactly one channel, so a select says everything the
column of the matrix says, and native selects are the best picker a phone has. Clocks show
name, role, state and rank; Offset goes into the expanded row. No parity beyond that.

## What the engine can do (checked 2026-12-19, page-engine at bb32dd9)

Everything the matrix needs, already:

- **A single channel to a single output.** A subscription's channel map is per output: the
  patch file (`[[subscription.map]]`, one `output` and `channel` each, frozen in version 2
  and 3) and AES70 (`SetEndpointChannelMap`, `AddEndpoint`; "one stream channel may feed
  several outputs, and an output takes one channel"; mapping an output takes it from the
  subscription that had it). The engine plays the map per output (`runner.rs`: `map:
  Vec<Option<u16>>`, output to stream channel, fitted to the device).
- **Any input to any send channel.** A send's map is its pick of inputs, channel k carrying
  any input port, an input on more than one channel, 1 to 8 channels (`[[send]] sources`,
  `SetEndpointChannelMap` on the send).
- **Anyway Stream's receive and send API** take the channel layout the engine gives them; the
  engine does the per-output selection after the receive. Nothing in beta.4 was missing.

So the patch file stays at version 3 and nothing is added to AES70. The page now uses the
maps as they are: one subscription per engine and stream, its map holding every output that
plays a channel of that stream.

**What a click does (the plans):**

- *Route on* (stream S channel c → output o): if the engine has a subscription to S, its map
  gets `c → o` (and it is turned on if it was off); otherwise one is added with that map
  alone. If another subscription held o, it loses o; if that leaves it no output, it is
  removed (it was made to play there, and now plays nothing).
- *Route off*: the entry is taken out of the map; a subscription left with no output is
  removed.
- *Pick an input* (input i → send channel k): the send's map gets `k → i`; k = n + 1 adds a
  channel.
- Subscriptions that play on no output and that the page did not empty itself (another
  controller's, made a moment ago) are left alone, as before, and offered for removal with a
  quiet line under the matrix.

**What is still missing (none of it blocks this page):**

- An input played straight to its own engine's output (local monitoring) and a received
  stream sent on again (re-transmit) are not engine features; their cells are blank.
- A send channel cannot be emptied: every channel carries an input. Taking a channel away
  from a send (its count down) is not on the page yet; the AES70 call exists
  (SetEndpointChannelMap with fewer channels), the open question is only what receivers of
  the later channels should do.
- A subscription finds its stream by name. Two streams of one name are still one choice to
  the engine; the page marks such rows with a "≡" and says it in the tooltip.

## Screenshots

Taken by `page/tests/e2e.mjs` (three engines on loopback, headless Chromium), after its
steps: [desktop](routing-page-v2-desktop.png), 1280 px wide; [phone](routing-page-v2-phone.png),
390 px wide. On loopback the engines have no PTP clock, so the clock rows read "—".

## Not changed

How the page reads the engines (Peer, Network, paging, keep-alives, the dropout rule, the
clock ranking, the alerts) is unchanged; only what it draws and what a click plans changed.
The page is still three files plus anyway-control-web's module, built into the program by
`scripts/page.sh --embed`.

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
  height 24 in tables, cell 24 × 24 in the matrix (every cell, in every column: a device's
  name over its columns stands on end, as the channels' do, and never widens them; past
  160 px it is cut short and said whole in its title), page margin 32 (16 on a phone).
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
  ▸ AVIOUSBC-1a2b3c : 2│ (collapsed: ● where any is connected) │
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

One row per clock, five columns (no expand button: the clock's name opens its view, with every detail):

| Clock | Role | State | Offset | Rank |
|---|---|---|---|---|
| Studio Mac | [Auto ▾] | Leader | — | 1/3 |
| Pi 2 | [Auto ▾] | Follower | +412 ns | 2/3 |
| 00-1D-C1-…  | — | — | — | 3/3 |

State is one word: Leader, Follower, Locking, Free-run, or "—". Rank is "n/total" within
the clock's domain. A warning (two pins of one role, a hand-set clock with a pin's
priority1) adds a red "!" after the state, its text in the tooltip and in the clock's view. That view
has the full list the page had before (clock, follows, offset, jitter, steadiness,
timestamping, role, rank, quality, path delay, jitter over the last minute, leader changes,
set by), each "unknown" shown as "—".

## The phone

Below 700 px the matrix is not drawn. In its place, for each receiving engine, a list of its
receive channels, each a label and a native `<select>` of what can feed it ("—" for nothing,
then each stream's channels grouped by stream; for a send channel, the engine's inputs). An
output and a send channel each take exactly one channel, so a select says everything the
column of the matrix says, and native selects are the best picker a phone has. Clocks show
name, role, state and rank; Offset is in the clock's view. No parity beyond that.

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

## A device opened (added 2026-12-19, after the maintainer saw v2 live)

> "Visually it looks great! I'd now want to be able to click into devices and edit them. Also
> need a clear on events and warnings"

**Where.** An engine's name in the matrix's column or row headers, or in Clocks, is a link
to `#device=engine:<its WebSocket URL>`; the page then shows that device in place of its
sections (the same grid, type and hairlines; nothing new), under a crumb "Routing / Name".
Back: the crumb, Escape, or the browser's Back. The chevron beside a header's name still
folds it. An address streams are announced from opens `#device=host:<address>`, and a clock
that is no engine's (Clocks) `#device=clock:<identity>`: both read-only.

**An engine, top to bottom:**

| Block | What it shows | What can be changed, and how |
|---|---|---|
| Device | Name; model, version, device ID, address (its AES70 WebSocket), page, uptime, state (Normal, or Fault and the device states' texts), access (Viewer, Operator, Admin), "Pinned" when it is | The name: the device manager's SetDeviceName (admin). Kept in the patch's `name`; every controller is told (the page subscribes to the device manager's PropertyChanged) |
| Sends | Name, channels, address, on, state | Name: SetEndpointUserLabel (admin; asks first: a send's name is its stream's name, by which subscriptions find it). Channels 1 to 8: SetEndpointChannelMap (asks first: the stream's format changes and its receivers join it again); fewer drop the last channels, each one more carries the input after the one before. Address: "New", AnywayDevice RepickSendGroup (asks first; the engine picks it). On: ApplyEndpointCommand Start/Stop (off asks first) |
| Receives | Each subscription: stream, label, outputs it plays on, delay, on, state | Label: SetEndpointUserLabel (admin). On: ApplyEndpointCommand (off asks first). Which stream and which outputs: the matrix |
| Inputs, Outputs | Number and name of each | Nothing (below) |
| Clock | Role, then the clock in full (Clocks' details), domain, priority2, never lead, the health, and the last five minutes summed up (seconds locked, path delay and jitter ranges) | Role: SetClockSettings (admin), as in Clocks |
| History | The newest 20 history lines, each about its send or subscription, and who made it | Nothing |

Every edit is said in the status line, "… · done" or "… · not done: <the engine's refusal in
words>", and the view is drawn again from what the engine then says. A field being typed in is
not redrawn under the person; Enter or leaving it applies, Escape puts back the engine's value.
The only questions are before what makes something go silent, even briefly: a send or
subscription off, a send renamed (its receivers find it by name), a new channel count, a new
address. Each control acts on the engine it was drawn for, whatever the address says when the
edit lands. A page address is a link only when it is `http:` or `https:`. Controls the session may not use are drawn disabled with the
reason in their tooltip and one line "Read only · <why>": not reachable, being read, pinned
(the device info's state bit 1), locked (GetMyAccess), viewer; an operator sees the name, the
labels and the clock role disabled ("needs admin"), as the face's `Change::need()` has them.

**Third-party devices** open read-only: the address, the name an engine found there by DNS-SD
(if any), and every stream announced from it (channels, format, destination, which engines see
it). Their clock cannot be tied to an address by what the engines say, so it reads "—"; a clock
that is no engine's opens from Clocks with its rank, quality, how to set it and which engines
follow it.

**What is read only for the view.** The clock's last points (AnywayEngine GetClockHistory) and
the device manager's operational state are read only while a view shows that engine, and the
uptime is read again every 2 s then (DeviceInfo is not raised for it). The history, the device
states and the access are read for every engine (the history again on each HistoryAdded).

### What the engine cannot change yet (left off the page)

| Wanted | Why not | What it would take |
|---|---|---|
| A send's address and port of one's choosing | AES70: the engine picks the group (RepickSendGroup) and keeps port 5004; it reads no address from AddEndpoint's adaptation data (`Host::takes_send_address` false) | The engine taking a send's address over AES70 as the sound card's host does. (IS-05 can already set it, over NMOS, not AES70) |
| A receive's latency or buffer | SetLinkOffset answers NotImplemented: the engine keeps no link offset; its delay is shown read-only | A link offset in the engine's player and the patch (a version 4 field: one a person chooses) |
| The PTP domain, priority2, never lead | SetClockSettings takes only the engine's `--domain`, priority2 128 and never lead false; the domain is a start option | Shown read-only |

**Closed since** (the face's additions are in anyway-control main, not yet released: Route pins
it by git rev until the next Control release):

- **Channel labels.** Inputs and Outputs are fields (Administer): the transport object's
  SetPortName, a new face `Change` (`SetPortName { port, name }`). The engine keeps the name in
  the patch's `inputs`/`outputs` (no patch version change), says it in the history (`output 1
  is now named "Speakers L" (was "Out 1"); saved`) and raises Ports, so every controller's
  matrix headers follow. An empty name, a control character or past 255 characters is refused.
- **A metrics link.** AnywayEngine's MetricsURL (property 3.8, GetMetricsURL 3.12), read-only:
  `http://a.b.c.d:port/metrics` while the engine serves `--metrics` on a given address, else
  empty. Device: Metrics links it.
- **A second path (ST 2022-7).** Receives has a "Path 2" column: the second path's address
  with Remove (DeleteEndpoint by the path's ID), or a field to give one (`a.b.c.d:port`; asked
  first, since the stream is joined again). The page adds it with AddEndpoint in the
  subscription's redundant set, its adaptation data the first path's description moved to the
  new address (the engine takes the format from the first path). A subscription the page
  makes now has a redundant set of its own; one in no set (made before, or by another
  controller) is made again in a new set (same stream, label, map, on or off), the path added,
  the old one removed. The receive's State says "path 1 down", "path 2 down" or "not played"
  from AnywayDevice's flags 128, 256 and 32.

### AES70 coverage (what the engine serves, where the page uses it)

| Member | Where on the page |
|---|---|
| Transport: GetPorts, GetEndpoints, GetEndpointStatuses (watched) | The matrix; Inputs, Outputs, Sends, Receives |
| AddEndpoint, DeleteEndpoint, SetEndpointChannelMap | The matrix (routes, a send's inputs); a send's channel count |
| ApplyEndpointCommand | Start: a route's subscription turned on (matrix); Start and Stop: a send's and a subscription's On |
| SetEndpointUserLabel | A send's name, a subscription's label |
| GetEndpointCounterSet | Dropouts (each crosspoint's state) |
| SetEndpointAdaptationData | Not used: a route makes or empties a subscription rather than re-pointing one |
| ResetEndpointCounterSet | Not shown: the page shows rises, not totals, so a reset would change nothing seen |
| Device manager: identity, SetDeviceName, DeviceName raised | Device: Name |
| GetOperationalState (and its PropertyChanged) | Device: State, with the device states |
| AnywayDevice GetDeviceInfo | Device: device ID, uptime, Pinned |
| GetStates, GetSendStates | Crosspoint states; Sends, Receives: State, Delay |
| GetDeviceStates | Device: State ("Fault: needs a wired network") |
| RepickSendGroup | Sends: Address, "New" |
| GetClock, SetClockSettings | Clocks; Clock (role; domain, priority2 and never lead shown, see above) |
| GetHistory, HistoryAdded | History |
| GetMyAccess | Device: Access; disabled controls |
| GetLatencies, SetLinkOffset, Get/SetPowerLossRestore, Restart, FactoryReset | Not shown: the engine holds none or answers NotImplemented. They are device classes' members (latencies, phantom power, a restart, a reset), for hardware that does them; the page can show them for such a device later |
| Transport: SetPortName, Ports raised | Inputs, Outputs (fields); the matrix's headers |
| AnywayEngine GetStreamsSeen, GetDevicesFound, GetWebURL, GetMetricsURL | Matrix rows; engines opened; Device: Page, Metrics; a third-party device's name |
| AcknowledgeAlert, GetAcknowledgedAlerts; ClearEvents, GetEventsCleared (class version 2) | Alerts: Clear; Events: Clear (below) |
| GetAlerts, GetHealth, GetEvents, EventAdded | Alerts; link grades in tooltips; Clock (health); Events |
| GetClockHistory | Clock: the last five minutes (while the view shows it) |

## Clear, for alerts and events

**Alerts.** One small "Clear" under the list (shown when something can be cleared):
acknowledges every alert standing, as its text reads then, and drops the ended ones. An
acknowledged alert never vanishes silently: it sits under a quiet "n acknowledged +" (a click
opens them, greyed). It comes back to the list when its text changes (its condition did: a
newer leader change, a new count) or when it is raised again (a new alert, a new number). An
alert that stops being raised while the page watches stays listed, greyed, with when it began
and ended, until Clear (at most 32 kept; what stands is not kept across a reload, so an alert
that ends while no page is open is not said to have ended then: the event log has it). An engine the page cannot read resolves none of its
alerts. An alert is known by the engine's device ID, its number and when it was raised, so a
second address of one engine agrees, and an engine that restarts and numbers alerts again does
not inherit an old acknowledgement.

**Events.** "Clear" (in the opened Events) sets a cutoff per engine at its newest event, its
number and time: an event at or before both is not shown. Newer events show as before; an
engine that restarts (numbers from 1 again, later times) shows its new ones; an event whose
time the engine does not know (0) is always shown. At most 64 engines' cutoffs are kept, the
newest. The engine's log
(the F35 event log) is not touched and every other controller sees all of it.

**Kept by the engine, so every browser agrees.** AnywayEngine class version 2 (numbered in
anyway-control's NUMBERS.md; additive, so a beta.1 controller reads the engine as before):

- AcknowledgeAlert(sequence u64, text string), Operate: acknowledges the alert standing with
  that number, as its text reads (another number or text: ParameterOutOfRange, and the page
  leaves that alert standing). GetAcknowledgedAlerts and the AcknowledgedAlerts property
  (3.6, raised) list them. An acknowledgement goes when its alert ends or its text changes,
  so a changed condition stands again.
- ClearEvents(), Operate: the newest event (its number and time) becomes the cutoff,
  GetEventsCleared and the EventsCleared property (3.7, raised). The log itself is kept whole:
  GetEvents still answers every event, and a controller hides those at or before the cutoff.

The face keeps both in memory (alerts and events are already per run); they never reach the
host. The page uses them when the engine has them, and falls back to the browser's
localStorage (`anyway-route-alerts`, `anyway-route-events-cleared`, by the engine's device ID)
for an engine that answers BadMethod (class version 1), as it does for every member. The
ended alerts the page lists greyed until Clear are this page's (the engine lists only what
stands).

## Screenshots

Taken by `page/tests/e2e.mjs` in its last step, the mockups' scene (three engines on loopback
named and placed as in [mockups/](mockups/), headless Chromium), now that the page draws the
approved screens of [ux-standard.md](ux-standard.md): the [desktop matrix](screens/desktop-matrix.png),
1280 px wide, Unlocked, with a trace; the [phone matrix](screens/phone-matrix.png), 390 px wide,
Locked, a long press on the red crosspoint; a device's page on the phone, the Location field
[suggesting](screens/phone-device.png) and [asking about a near duplicate](screens/phone-device-duplicate.png).
The run's `<SCREENSHOTS>/ux/compare.html` shows each of the twelve shots beside its mockup. On
loopback the engines run no PTP clock, so the clock words read "Idle" or "—".

## Not changed

How the page reads the engines (Peer, Network, paging, keep-alives, the dropout rule, the
clock ranking, the alerts) is unchanged; only what it draws and what a click plans changed.
The page is still three files plus anyway-control-web's module, built into the program by
`scripts/page.sh --embed`.

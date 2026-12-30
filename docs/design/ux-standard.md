# Anyway Route: the UX standard

Written 2026-12-21 with the maintainer. It sets out how Route works as a whole, on every screen:
the words, the views, the modes and the workflows. The web page and the iPhone app are reworked
to it now; an Android app and a desktop app follow it when they are built. It is not a visual
redesign: the look is the routing page's ([routing-page-v2.md](routing-page-v2.md)), kept as it
is. Every screen uses that language; a screen only shows more or less of it.

Marks used below: **(maintainer)** decided by the maintainer in the design conversation;
**(proposal)** a call made in writing this, for the maintainer to check.

## 1. Why

The maintainer's words:

> "The main functions are patching, checking patch, following signal flows, problem solving."

> "Where I often get lost is in the labeling of input and output (this is true with Dante too).
> When I'm in a device or trying to do a patch in a matrix grid, I get confused if an output is
> the final speaker, or a virtual card output to another device, and it gets conflated between
> send and receive. Initially this is what draws me to a cabling UX, but in a large system that
> becomes an unusable mess quickly."

> "The iPhone app today is functional but hard to use. The web page is still lacking, but
> usable. [...] the web UI is beautiful and that language is perfect."

The cause of the confusion: "input" and "output" are words about one box, while "send" and
"receive" are words about the network. A virtual card's output is the computer's output but
reaches software as an input, and its channels are sent on the network: one channel, three
names, depending on where one stands.

## 2. Goals, non-goals, anti-goals

**Goals**

1. One standard for every screen: the same words, views, modes and workflows on the web page,
   the iPhone app, and later Android and desktop. Bigger screens show more at once; they do not
   work differently.
2. The four jobs, each with a home: **patch** (the matrix, in Edit), **check the patch** (the
   matrix, locked), **follow a signal** (trace), **find a fault** (the signal tree).
3. A channel's name always says where its sound really goes or comes from, so a speaker and a
   virtual card are never confused.
4. Large systems stay usable: devices grouped by location, groups fold, views narrow to one
   device or one signal.
5. One base: every behaviour in this document lives once, in `anyway-route-core`; the page (by
   WASM) and the apps only draw what it gives them.

**Non-goals (now)**

- Building the Android or desktop app.
- A system-wide lock, users or permissions: a security system is planned later **(maintainer)**.
- A network topology tree (grandmaster, switches, devices): explored separately,
  BACKLOG F-2026-12-21-ntree **(maintainer)**.
- Any change to the visual language.

**Anti-goals (a failure even if it works)**

- A cabling view of the whole system: it becomes a mess in a large system **(maintainer)**.
- New marks, icons or colours to tell channel kinds apart: too cluttered for the Swiss
  system **(maintainer)**. Kinds are told apart by position, hairlines and labels.
- Logic written twice (JavaScript and Swift) for the same behaviour.
- Locations turning into a project of their own: no room objects, floor plans, per-channel
  locations or room permissions **(maintainer: "I cannot become too complicated")**.
- A phone layout that compromises the desktop: desktop first, as in v2.

## 3. Constraints

- The visual language of routing-page-v2.md: one typeface, four sizes, two weights, 8 px unit,
  hairlines, no chrome, red only for "needs attention", every state said in shape and in words.
- Routing is mono, any to any, as v2 decided. "Send" and "Receive" in everything a person
  reads.
- The one-base rule (`aes-coordination` notes/one-base-audit-2026-12-20.md): platform
  differences are options, not forks.
- The phone never runs PTP; listening on the phone is packet-timed.
- What the engines can do today (routing-page-v2.md, "What the engine can do"); anything more
  is listed in section 11 as a dependency, not assumed.

## 4. Approaches

| | Approach | Trade-off |
|---|---|---|
| A | A written standard only; the page and the app each build it | Quickest to write; trace, the tree, grouping and name matching written twice (JS and Swift) and drifting apart; breaks the one-base rule |
| **B** | **The standard plus a shared core: every behaviour in `anyway-route-core`, the page and the apps draw it** | More work first; the only one where one fix reaches every screen; continues TODO 11 (page.mjs onto the core by WASM) |
| C | Build it on the web page first, port later | Results soonest; the logic is written twice, which the maintainer asked to avoid |

**Chosen: B (maintainer).**

## 5. The words

| Word | Means | Where it is used |
|---|---|---|
| **Send** | A stream a device puts on the network, and its channels | The matrix's rows, the tree's roots, trace |
| **Receive** | A device's channel that plays a channel from the network | The matrix's columns, the tree's branches, trace |
| **Input**, **Output** | A device's own channels, seen from that box | Only inside a device's page **(maintainer)** |
| **Jack** | A physical channel: a sound device's port, an AVIO's connector, a speaker output | Group label in device pages, and in headers where there is another group beside it **(proposal)** |
| **App** | A virtual card channel: to or from software on that computer | Group label in headers and device pages **(proposal)** |
| **Listen** | The phone's own two ears (left, right) | The first two columns on the phone **(maintainer)** |
| **Location** | Where a physical device is: a path, `FOH Booth / Rack B` | Device page; grouping everywhere |

**Channel kind, by position (maintainer accepted the grouping; the group names are a
proposal).** Within each device's columns (and in its device page) physical channels come
first, then a hairline, then the virtual ones; the vertical header names each group in small
capitals, `JACK` and `APP`. No new marks, no colour. (Changed by the maintainer on 2026-12-27: over the
columns `APP` is `APPS`, and an ordinary output has no tag; Focus, below, is **Show**.)

```
            Stagebox A   Laptop
            JACK         JACK │ APP
            1 2 3 4      1 2  │ 1 2 3 4
Stagebox 1  ■ · · ·      · ·  │ · · ■ ·
```

A receive that ends in software says `APP`; one that ends at a speaker says `JACK`. A desktop's
virtual card that is also played to its speakers (the speakers passthrough, on by default on
Linux) stays `APP`, and its tooltip and trace say "also played to the speakers" **(proposal)**.

## 6. The model

```
System
└ Location (a path; levels by "/")          set on a physical device only
  └ Device                                   its name is the path's last level
    ├ Sends     → its channels               (each carries one input: Jack or App)
    └ Receives  → its channels               (each plays one send channel, to Jack or App)
```

- **Only a physical device has a location (maintainer).** One text field in its device page.
  Slashes make levels; depth is not limited (`FOH Booth / Rack B`). The field holds the
  location only; the device's name is not part of it and is added after it on screen
  (`FOH Booth / Rack B / Console`), so renaming a device never rewrites its location
  **(proposal)**.
- **A connection has no location of its own (maintainer).** It belongs to its two ends:
  "Stage → FOH Booth".
- **Entry (maintainer):** suggestions from the locations already in use, level by level, as the
  person types. **Near-duplicates (proposal):** before saving, the core compares the new path
  with every one in use, ignoring case, spaces and punctuation, level by level; `FohBooth`
  asks "Use FOH Booth?". The person may still keep theirs.
- **Kept on the device and read over AES70** so every screen and other AES70 software agree:
  the device manager's standard DeviceRole field **(maintainer)**; section 11. A
  device with no location is grouped under "No location", last.
- A device that is not an engine (a Dante unit, a third-party AES67 device) cannot be given a
  location by us; it is placed by its location if it reports one over AES70, else under
  "No location" **(proposal)**.

## 7. Modes: Locked, Edit, Direct

Every screen has a lock of its own **(maintainer: start with this; a system lock comes with the
security work)**. It is one button, top right of the header on every screen, by the link state, and
says its mode in a word, not by colour **(maintainer, 2026-12-23)**.

| | Locked: look | Edit: plan | Direct: switch |
|---|---|---|---|
| A crosspoint | opens its trace | is planned; Take carries all out at once and locks | connects or disconnects at once |
| A device's name | opens its page, read-only | opens its page, editable | the same as in Edit |
| A value (a count, a state, a clock) | opens what it comes from: its trace, the clock, the alert | the same | the same |
| Fields and pickers | shown, not editable | editable, at once; a send's input asks first, in place | editable, at once |

- **The button:** Locked, a press: Edit. Edit with nothing planned, a press: Locked. Take n, a press:
  carried out, Locked. Held for 0.6 s: Direct, but not while edits wait. Slid off, still down:
  nothing. Every action takes a press of its own: a key held down repeats none. Take is one steady block;
  Direct a thick frame with a gap, its middle on and off once a second (still with reduced motion).
- **Every screen opens Locked,** and Direct ends by itself, as does Edit with nothing planned: after
  5 minutes, and after a sleep. Nothing but its own press, or holding the button, begins Direct.
- **Marks:** a full square plays, a half square will come on, a cut square will go off, a red cross
  was changed since it was planned, or not taken.
- **The list says all that a take does,** also what nobody planned: "also starts: Out 2".
- An edit is dropped by pressing it again (its mark in the list: "Drop"), all by Cancel, only before
  the Take.
- After a press whose control goes (Cancel, Direct, the last edit dropped) the focus is on the lock;
  after Close it is back on List.
- In Locked mode every value can be followed to its context: this is where "click a link to get
  more real-time information" lives **(maintainer)**.
- Unlocking never changes anything by itself; questions before what goes silent stay as v2 has
  them.

## 8. The views

Five views. Every screen has all five; the size of the screen decides how many show at once.

### 8.1 Matrix: patch and check the patch

As v2, with these changes:

- Rows are sends' channels, grouped **Location → Device → Send**. Columns are receive channels,
  grouped **Location → Device → JACK │ APP**. On the phone the two Listen columns come first.
- Every group folds; a folded group shows one summary cell per crossing (a dot where any route
  inside is on; red where any is a problem **(proposal)**). Folds are kept per screen.
- **Focus (proposal):** picking a device narrows the matrix to its rows and columns and to the
  sends and receives it is connected to, one step away. This is the "from here" idea in matrix
  form; the full "from here" view is the tree with a device picked (8.2).
- Grid lines are drawn over every cell fill, grey blocks included: 1 px, black at 25 %, in dark
  mode white at 30 % (the owner's choice, 2026-12-22). Other hairlines keep the page's 12 % and
  16 %; the lines between groups are as they were.
- Locked: a cell opens its trace. Edit: a cell is planned. Direct: a cell toggles, as v2.
- Checking the patch is the matrix locked: every cell's state mark is live (playing, dropouts,
  no sound arriving, off, unknown), so a glance across it is the check.

### 8.2 Signal tree: find a fault

The view for problem solving **(maintainer: "a spanning tree with live feedback of signal would
be more useful" when fault finding; option A, roots are sends)**.

```
▾ Stage
  ▾ Stagebox A · send 1-8                         ok
    ├ FOH Booth / Console · receive 1-8           ok      0 lost  0 late  clock locked
    └ House / Amp rack · receive 1-2              ▯▯▯▯    no packets
```

- **Roots are sends** (grouped by location); **branches are the receives that take them**;
  **leaves are where each receive goes** (its JACK or APP channels by name).
- Live on each branch: the receive's state, packets lost and late in the last interval, and its
  engine's clock state. A level meter when the engines report one (section 11; until then the
  column is not drawn, not faked).
- The first bad step of a path is red; everything after it is said as "after a problem", not
  red again, so the eye goes to the cause **(proposal)**.
- **Problems first (proposal):** a toggle that shows only paths with a problem, problems at the
  top.
- **From here:** picking a device roots the tree at it: what feeds it above, what it feeds
  below, one step each way. This replaces a cabling view **(maintainer approved "from here"
  for large systems)**.

### 8.3 Trace: follow one signal

**(maintainer)** One path from where the sound starts to where it ends, with the health of each
step; a break shows in red.

```
JACK Stagebox A in 1 → Stagebox A send 1 → Console receive 3 → JACK Console out 3
       level —            sending ok           playing, 0 lost       —
```

- Opened from any crosspoint (locked), any channel name, any tree branch, any alert about a
  send or receive.
- From a send channel it follows downstream (it may fork: each receive is a line). From a
  receive it follows upstream to the send and the input it carries.
- The matrix highlights the same path (its row and columns) while a trace is open.
- On the phone it is a sheet over the matrix; on the desktop, a panel at the right that stays
  open while the person moves through the matrix **(proposal)**.

### 8.4 Device

As v2's device view, plus: **Location** (field with suggestions), and **Inputs** and **Outputs**
each split JACK │ APP. This is the only place the words input and output appear. Read-only
while Locked.

### 8.5 Alerts, events, clocks

As v2. In Locked mode an alert about a send or receive opens its trace; an alert about a clock
opens the clock.

### 8.6 Dante out: the output blocks

- **A block is a Receive device like any other in the matrix**, after all of them, in the order of
  priority. It is made there (the **+** after the last column) and routed there; no other view
  chooses sound for it.
- **The list under the matrix is for what the matrix cannot show:** the order of priority, who
  sends each block, and the engines that send. Drag, Alt with an arrow key and the ↑ ↓ buttons do
  the same; a phone has the buttons.
- **A question is asked only where a block goes silent for it**, names the blocks and says for how
  long. The button beside it says "Keep" for Remove, else "Cancel".
- **Nothing claims that a Dante device plays a block:** nobody tells the engine. Sent is grey.

## 9. The workflows

**Patch (Edit).** Matrix → fold to the locations in play → (optionally) focus a device →
press the crosspoints → Take. The status line says each edit and the outcome. New sends, channel
counts and which input a send carries: the device page.

**Check the patch (locked).** Matrix locked: read the marks. A red one: tap it, the trace opens.

**Follow a signal.** Tap a channel name or a crosspoint (locked): trace. From a tree branch:
trace. The path lights up in the matrix.

**Find a fault.** Tree, "problems only": the first red step is the cause. Tap it: trace, then
the device or the clock it points at.

**Set up a device.** Device page (in Edit): name, location (suggested), channel names, sends.

## 10. Each screen

| Screen | At once | Layout |
|---|---|---|
| Desktop page (≥ 1200 px) | Matrix + trace panel; tree and clocks below or by tab **(proposal: tabs Matrix · Tree · Clocks · Alerts, the trace panel shared)** | v2 grid, 160 px label column |
| Narrow page (700-1199 px) | One view at a time; trace as an overlay | Same grid |
| Phone page (< 700 px) and iPhone app | One view at a time: Matrix, Tree, Alerts; trace as a sheet; device pages pushed | See below |
| Android (later) | As the iPhone | — |
| Desktop app (later) | As the desktop page, more panels side by side (matrix, tree and trace together; several devices open) | — |

**The iPhone app (maintainer: the three tabs become one grid; the Listen ports are the first two
columns; mockups needed for approval).**

- Today: Devices, Streams, Listening tabs. Tomorrow: one screen, the matrix, with Listen L and
  R as its first two columns. Listening to a stream is patching it to Listen.
- **Listen L and R are two independent mono receives (maintainer).** Each may take any send
  channel, from different streams or devices; a channel patched only to L plays only in the
  left ear, and an empty column is silent. The phone's listen engine (anyway-route-mobile)
  then receives up to two streams at once and keeps them in step, packet-timed (it never runs
  PTP). Today's rule (one stream, one channel in both ears) is retired.
- **The Listen columns are the phone's own (maintainer accepted the proposal).** They appear
  only on that phone; no other screen sees or patches them, and the phone does not become a
  network device.
- Header: the link state, the lock, and a switch between Matrix and Tree **(proposal: two
  views, Alerts as a count in the header that opens a sheet)**.
- The grid: sticky row labels (location → device → send) at the left; the column headers go with
  the rows, and a short one of 48 px stays; pans both ways; cells 24 pt as on the page, 44 pt hit area by row/column
  **(proposal: a tap selects the nearest cell, and a long press shows the crossing's names
  before acting, since 24 pt is under Apple's 44 pt minimum)**.
- Opens Locked. Devices found, added by address or by code: from a menu in the header, not a tab.
- Listening stats (measured, as today) appear in Listen's trace.
- v2's phone list of pickers is retired once the phone matrix is approved **(proposal)**.

## 11. What the core does, and what it needs

**Moves into `anyway-route-core` (all of it shared; none in JS or Swift):**

- The grouped matrix: rows and columns in order (location → device → send / JACK │ APP),
  folds, summary cells, focus.
- Trace: from any channel, up and down, with each step's health.
- The signal tree: roots, branches, leaves, live health, "problems only", "from here".
- Location: parsing paths, the suggestions, near-duplicate matching, "No location".
- The lock: what a tap means in each mode (a plan, or a view to open).
- Listen as the phone's own two receives (the phone's columns are the core's, not the app's).

The page reaches these through the WASM build after TODO 11 (page.mjs onto the core); the app
through its existing bindings.

**Needs from the engines or Control (dependencies, not assumed):**

| Need | Today | What it takes |
|---|---|---|
| A device's location | No field served | The device manager's DeviceRole (AES70 standard; Get/Set exist in the client), served by Control's face, kept in the engine's patch, and a Control release **(maintainer, over an AnywayDevice property, which other software would not read)** |
| Two listen streams at once on the phone | One stream at a time (listen.rs) | anyway-route-mobile receives up to two streams and keeps them in step |
| Channel kind, JACK or APP | The engine says hardware or virtual for its card as a whole ("(hardware)") | Enough today (one card per engine); a per-channel kind later if an engine mixes both |
| Live level in the tree and trace | No meter ("Not yet: a level meter", routing-page.md) | A level per send and receive channel from the engine over AES70; until then the level is not drawn |
| Packets lost and late per receive | Dropout counts, read every 2 s | Enough |
| Clock state per engine | Served | Enough |

## 12. Later

- System lock (show lock), with the security system **(maintainer)**.
- Network topology tree, BACKLOG F-2026-12-21-ntree **(maintainer)**.
- Android and desktop apps, to this standard.

## 13. Left to the builder

- The core's API shape for the views (types, how changes are pushed to the page and the app).
- How the near-duplicate comparison normalises (the rule above is the intent).
- Folding and focus kept per screen: where (the browser's storage, the app's).
- Keyboard and screen-reader behaviour for the tree and trace, in the spirit of v2's matrix.
- The order of work across Route, Control and the iPhone app (a plan follows this document).

## 14. Before code: mockups

**Approved by the maintainer 2026-12-21** ([mockups/](mockups/), screenshots in mockups/png/). The proposals they show are settled as drawn: JACK │ APP, the phone header (Matrix · Tree, Alerts count, Devices), the long-press callout, Listen Left/Right first under "This phone", the trace panel and sheet, the tree drawn by indentation, the location suggestions and the near-duplicate question.


Mockups of the desktop page (matrix with trace, tree) and the iPhone (the grid with Listen
first, the tree, a trace sheet), locked and unlocked, go to the maintainer for approval before
any screen is built. They are static pages drawn with the real page.css, so what is approved
is what ships **(proposal)**. Work with no screen (the location field in Control, the core's
grouped matrix, trace and tree, TODO 11) may start once this document is approved, alongside
the mockups. The proposals marked in this document that the mockups show (the JACK │ APP
names, the phone header, the phone hit rule, retiring the phone picker list) are settled by
the mockup approval; until then the plan keeps them easy to change.

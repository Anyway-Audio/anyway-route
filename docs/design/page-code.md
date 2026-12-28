# The routing page's code: shapes and rules

What `page/page.mjs` would otherwise say in long comments. The page is built without its comments
(`tools/page-gzip`), and its size is bounded (`scripts/page.sh`, `page_mjs_gzip_max`). The page itself is described in
[routing-page.md](../routing-page.md).

## The file

`page/page.mjs` is one module. A crosspoint matrix, every channel on its own: rows are Send (each
stream's channels), columns are Receive (each engine's outputs). Three parts:

- pure functions, exported, with no DOM and no engine: reading the device core's answers (its
  AnywayDevice and AnywayEngine objects; the numbers are anyway-control-face's register, copied in
  page/numbers.json), the view built from what the devices say, and the calls a click makes.
  page/tests/view.test.mjs tests them under Node;
- `Peer` and `Network`: one anyway-control-web engine (a live mirror) per Anyway device, each over its
  own WebSocket; no DOM, so a script can drive them too;
- `start()`, the browser part: it draws and takes clicks, taps and keys. It runs only when there is a
  `document`.

`PAGE_ID` is the ID of the build the file is of: 16 hex digits that scripts/page.sh works out from the
page's sources and its module before the split, and writes there, in index.html
(`<meta name="anyway-page">`), in the names the module's first part exports to the second
(`__rest_<id>_…`), in the name the second imports them under (`first-<id>`) and at the end of the glue.
So the parts of two builds do not link, the page knows its glue and its module as its own before
either runs (`glueFault`, `pairFault`), and it compares itself, not what it was first told, with what
the engine serves (/version.json). Empty in the source, which node's tests load: nothing is checked
then.

## The view

`buildView` gives:

The view, from the peers (each a device as the page knows it: `{key, url, served,
reachable, identity, isAnyway, hasEngine, ports, endpoints, statuses, states, sendStates,
streamsSeen, clock, pending, error}`; `isAnyway`: it has AnywayDevice; `hasEngine`: it has
AnywayEngine too). Every channel is routed on its own (mono), as on a matrix mixer:

- `sends`: the rows, what can be sent, by device (`[{key, name, groups}]`): every engine, and
  every stream an engine sees announced or sends (a group of kind "stream"), under the engine
  that sends it or the address it comes from; a stream a receive is connected to that no engine sees is under "Not found" (`missing`). Each group's
  `channels` are its rows (`{key, n, label, row}`; `row` says what the row is to a plan).
- `receives`: the columns, what can receive, by engine (`[{key, name, blocks, ...}]`): its
  outputs (a block of kind "outputs"). A send's pick of its engine's inputs is no column:
  it is made in the device view, beside the inputs.
- `routes`: `Map(rowKey → Map(colKey → {kind, words, reason}))`, every route on: a
  subscription's map entries, of its state's kind (playing, dropouts, nosound, off,
  unknown).
- `clocks`: the core's Clocks tab (view::clocks): each engine's clock in one row (`summary`)
  and its rows of detail, then each clock an engine follows that is no engine's;
  `leadersNow`, the leaders "Trust leaders" trusts; `followedBy`, identity → who follows it;
- `alerts`: the core's (view::alerts), the leader alarms first, each with what it `opens`;
- `events` (those after `eventCutoffs`, see clearEvents), `others` (AES70 devices
  found that are not Anyway devices).

## A route on, a route off

`routePlan`:

The calls that turn one route on or off on an engine: stream `name`'s channel `channel`
played on output `output`. `{ops: [{method, args}]}` (empty when there is nothing to do) or
`{error}`.

On: the engine's subscription to that stream (the one that has the output already, else one
turned on, else any) gets the entry in its map, in place of whatever that output played in
it, and is turned on; with none, one is added with that entry alone. The subscription that
held the output before (another stream's) loses it, after, so the output is never silent
longer than the engine takes; left with no output, it is removed: the page emptied it. Off:
the entry is taken out; a subscription left with no output is removed.

A two-path subscription (ST 2022-7) is planned on its first path's ID, which is the
subscription's: the engine keeps one map for both paths (a second path's own map is ignored)
and DeleteEndpoint on that ID removes the subscription with both its paths (only a second
path's ID removes that path alone; patch.rs remove_path).

## What the device core answers

AnywayDevice's and AnywayEngine's answers and raised properties are bytes that anyway-control-web
does not know. The module reads them (`readAnswer`, tools/anyway-route-page/src/answers.rs) by each
member's layout and gives JSON; `decodeAnswer` parses it. A Rust test holds the layouts against
anyway-control-face's own descriptions, page/tests/answers.test.mjs the values against the page's
former readers. JSON has no NaN: it is written null, with a space before the text to say so.

## Functions

**`foundDevices`.** The devices found that are no engine the page has (`[{host, name}]`): each
engine's DevicesFound entry (DNS-SD's _ocaws._tcp) that is not a device the page has opened or is
opening, and each device opened that is not an Anyway device. An entry is an engine's when its
device ID is one, its URL is one's, or it is at an engine's address and the device IDs cannot tell
them apart (the entry has none, or an engine there has not been read yet: the served engine finds
itself at its core listener, another port than the page's). A device found as a Dante device
(capability bit 16) is `{host, name, dante: true, clock}`, `clock` its PTP clock's identity ("" when
unknown); it is listed whatever else is at its address.

**`linkDevices`.** What the link sign is asked about: every Anyway engine the page talks to
(`peers`, their snapshots), the one that served the page (`homeKey`) marked. A name is the matrix's
(`names`, by key), else the device's own, else its address: never a guess. `seen` (a Map the caller
keeps) holds what only the page knows: whether a device ever answered, since when it is asked
(`listened`, the page's running time: Attention), and since when (`now`, Unix ms) one that answered
no longer does. How long is too long is the core's to say (`waited_ms`: asked with no answer, or
live and not heard).

**`secondPathAdaptation`.** The adaptation data of a second path to `group:port` for stream `name`:
the first path's description (`first`, its adaptation data's bytes) with its addresses and its first
audio port moved there, else a short description (the engine takes the format from the first path;
docs/aes70.md: "the stored second endpoint's address ... with the rest ... taken from the first
path's description").

**`secondPathPlan`.** The calls that give subscription `id` a second path to `address`
(`a.b.c.d:port`): AddEndpoint in its redundant set. A subscription in no set (one made before the
page put each in its own, or by another controller) is made again in a new set (same stream, label,
map and on or off), the path added to it, and the old one removed: it joins again. `{ops, remake}`
or `{error}`.

**`Network.setClockRole`.** Sets engine `key`'s clock role ("auto", "primary" or "backup"). One
primary and one backup per domain: the engine asked is set first, then any other engine this page
sees holding that role in the same domain is set to automatic. Set in that order, a failure leaves
the old holder pinned (two pins, which the page warns of, never none). Each engine's kept role is
taken as set when its answer comes, before the clock is read again, so a second quick change plans
from it.

**`nearestCell`.** The crosspoint under a finger: the `button.x` of `table` whose centre is nearest
to the point (client coordinates), among the cell rows and columns the point falls between; `null`
outside the body of the grid (over the sticky headers, the row names, or past its edge, as drawn
after a scroll), and where no crosspoint is within a finger's 44 px. Geometry only: what the cell
means is the core's.

**`stillChecking`.** After a stop the page's own connections may have timed out, and it makes and
reads them again. Until each engine that was live before was heard after the wake (that its
connection still counts as live says nothing: it is left over from before), or a new attempt to
reach it has failed, what the page knows of its links is not judged: CHECKING_MS, at least and at
most.

**`gridMoved`.** The rows and columns of `after` that are not where `before` had them: moved, or
new. None when there was no `before` (the matrix first shown is where it is, and slid under
nothing). `by` (`{ dx, dy }`): how far the user scrolled in between; a row or column that is where
that scroll alone puts it (to a px, for the rounding) has not moved.

## The page's own time

The time the page itself was running and reading, by a beat every BEAT_MS. A page that was
stopped (its computer asleep, its tab frozen) or too busy to read its sockets did not listen in
that time, and must not take its own silence for a device's:
- a gap between two beats counts for BUSY_MS at most;
- one of more than STOPPED_MS is a stop, not a busy page (`wokeAt`): Network.checking then holds
  the sign while the page reads its links again;
- `listened`, the time silence is counted by, moves only once what waited to be read when the
  beat came has had its turn: each beat posts a message behind it (`post`), and the time is
  the beat's when that message comes.

## The press guard

**How long.** How long a control must have been where it is before a press on it acts, in ms. The page is
drawn anew when another controller, or an engine just read, adds or removes a send: rows and
columns then move under a pointer already aimed, and the press would make another route than
the one meant, with an ordinary "done". Nobody re-aims in less than a reaction time (some
200 to 300 ms to see a change, more to stop a press already under way), so a press that soon
after a move is not trusted; 800 ms because a wrong route in a live room costs far more than
a second press.

**Whose scroll.** Whether a scroll seen at a look is the user's own, and whether one taken for theirs before
is taken back. `was` is `{ viewAt, theirsAt }`: when the window's size last changed and
when a scroll was last taken for the user's. At this look, at `now`: `resized` (the size is
another than at the look before), `scrolled`, `input` (the user did something that scrolls
less than USER_SCROLL_MS ago, or holds a mouse button), `strict` (around a draw).

A scroll is the user's when it follows their input, and not when the window's size changed
with it: made full screen or tiled by a key, the browser scrolls by itself. The two may be
seen in either order and a look apart: a scroll within USER_SCROLL_MS after a change of
size is not theirs, and one taken for theirs within USER_SCROLL_MS before a change of size
is taken back (`takenBack`: everything has moved). Returns `{ users, takenBack, viewAt,
theirsAt }`, the last two for the next look.

**The one question.** The one question of the guard: did what is pressed stand at this place in the window for
the last PRESS_SETTLE_MS, apart from the user's own scrolling? The page looks where its
matrix's rows and columns and its other controls stand (client coordinates) every
PLACE_SAMPLE_MS, before and after each draw, at a scroll, a resize and at every press, and
keeps what was not where the look before had it, whatever moved it: a draw, a line that
grew, a font, the window, the browser's own scroll when the page got shorter. A move is
dated when it is seen, never earlier than it was.

**A scroll at a look.** Scrolled, and the user did something that scrolls a moment ago: theirs. Not when the
window's size changed with it (made full screen or tiled by a key, the browser then
scrolls by itself): that is no scroll of theirs, whatever key or wheel came before.
The two may be seen in either order and a look apart, so a scroll within USER_SCROLL_MS
after a change of size is not theirs either, and one taken for theirs within
USER_SCROLL_MS before it is taken back: everything has moved.

**When it looks.** The look every PLACE_SAMPLE_MS runs only while somebody is there: the page is visible
and a pointer is in the window or was used less than ATTENDED_MS ago. A page left open
looks only when something happens (a draw, a scroll, a resize). When a pointer comes
back the page looks at once, and so it does at every press: what moved with no event
while nobody was there is dated then, and holds back only a press on what moved.

**What is not measured.** Not measured at each draw: the matrix's own header controls (a fold, a channel's name, a
device's link), which are most of a large page's controls and only open something. A press
on one that slid under the pointer opens the wrong trace or fold, never changes a route.
The crosspoints have their own rule (cellUnsettled); every other control is measured.
The e2e lists what this leaves out and fails if any of it sends a change to an engine.

## The lock

What it does is the core's (`view::take`): the page draws it and tells it of presses.

- `drawLock` asks the core for the button's word, the line's words and the marks, after each draw
  and after each press, against the view last drawn. It draws no matrix.
- A press on the button is judged by the core by the word that stood there as it went down
  (`Take::press`), and at the time it was made (`madeAtTime`: how long ago, by the events' own clock, which may not be the page's): so a count that changed under the finger makes no take. The button is the one
  control the press guard leaves out.
- `pressLock` sends every engine its part at once (`Network.edit`, in the queue of each engine), from
  a plan made of what that engine, and those whose sends it is to play, say at that moment
  (`Take::plan`, `Take::devices`). An edit that is not as the list said it at the press is left out. The calls are those a
  single route is made with, which every engine has: an engine that refuses one after another was done has taken part of it,
  and the list says which outputs play what.
- Which stream a subscription plays is what the matrix draws (`Routing.matched`), not the description it
  was asked with: another of its name may have taken over (`view::take::Known`). A route names the
  stream by its description too when another has the name (`stream_of`).
- Before any plan is made the device is asked a question that changes nothing (`Network.heard`), and
  given up when nothing at all is heard of it for 1.5 s (on a slow way the answer waits behind
  others): with no answer nothing is sent, so nothing is carried out when a lost link is
  back. The plan is made after the answer, from all that was changed before it. A call that is given
  up ends the connection; that, or a connection that goes while the call is out, is unsure: what was on its way may still be carried out (a
  browser cannot take it back): that is said, and the device, read anew, says what is so.
- Until a device that was reconnected has said again who it is and its states (`Peer.unread`), its
  snapshot says `endpointsStale`: no plan is made from what the device before it said.
- `beat` tells the core the page's time and the wall's every second, and before any press is heard:
  one of the two goes on in a sleep.
- Held for 0.6 s: a timer that comes late waits 0.1 s more, for a release that a busy page has not
  heard yet; a release says by its own time whether it was a press or a hold.
- A key that repeats is stopped before anything hears it (Enter, Escape, and any key on a select
  that acts at once).
- The device's page is not drawn anew while one of its buttons is held: the click would be lost. A
  press lost all the same, anywhere the guard covers, is said ("The page moved as you pressed").
- The list open as the button goes down is seen (`opened`), so that a failed take's result does not
  stand before the next answers (one that came while edits wait is not: the next take says it
  again).
- Direct has a button of its own beside List: a button never changes what it does under a finger or
  the focus.
- The edits are kept in `sessionStorage`: they outlive a reload, not the tab.
- The list is drawn as a trace is (`listView`), in the panel or the sheet; its words are in the
  module's second part.
- The page's own scroll takes the grid's top under the phone's line, which stays: the short header
  then stands under the line (`placeStrip`).
- The phone's short header (`drawStrip`) is a line of its own over the table, as wide as the real
  columns: a table's header that sticks cannot change its height without moving the rows.

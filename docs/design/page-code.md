# The routing page's code: shapes and rules

What `page/page.mjs` would otherwise say in long comments: the page ships its source, and its size
is bounded (`scripts/page.sh`, `page_mjs_gzip_max`). The page itself is described in
[routing-page.md](../routing-page.md).

## The view

`buildView` gives:

The view, from the peers (each a device as the page knows it: `{key, url, served,
reachable, identity, isAnyway, hasEngine, ports, endpoints, statuses, states, sendStates,
streamsSeen, clock, pending, error}`; `isAnyway`: it has AnywayDevice; `hasEngine`: it has
AnywayEngine too). Every channel is routed on its own (mono), as on a matrix mixer:

- `sends`: the rows, what can be sent, by device (`[{key, name, groups}]`): every engine, and
  every stream an engine sees announced or sends (a group of kind "stream"), under the engine
  that sends it or the address it comes from; a stream a receive is connected to that no engine sees is under "Not seen" (`missing`). Each group's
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

<!-- Brief for Task 7 of 2026-12-21-ux-phone-listen.md, written by the Rust author from the generated bindings (2026-12-21). -->

# Task 7 brief (Mac session): the Swift side of phone Listen L and R

Repo: Anyway-Audio/anyway-route, branch `feat/ux-phone-listen` (draft PR "Phone Listen: two
independent mono ears"). Plan: `docs/design/plans/2026-12-21-ux-phone-listen.md`, Task 7 (in
the route-ux worktree; it is not committed on this branch). Spec: `docs/design/ux-standard.md`
section 10 (the Listen bullets) and 14 (no new screens before the mockups are approved).

Tasks 1-6 (Rust) are done on the branch. **The iOS build is broken on the branch until this
task lands**: the Swift still calls `listen(stream:channels:)`, `stats()` and the `listen*`
selection functions, which are gone.

Build the core first: `cd apps/ios && ./scripts/build-core.sh`. Tests: `./scripts/test.sh`,
and `cargo test -p anyway-route-mobile --test bindings` (it type-checks the generated Swift when
`swiftc` is on the path).

## 1. What the UniFFI surface is now (exact, from the generated `anyway_route_mobile.swift`)

Gone (the bindings test asserts their absence):

- `MobileCore.listen(stream: String, channels: [UInt16]) throws`
- `MobileCore.stats() -> ListenStats?`
- `struct ListenSelection`, `listenFirst(channel:)`, `listenAdd(selection:channel:)`,
  `listenRemoveSecond(selection:)`, `listenIsDualMono(selection:)`,
  `listenValid(selection:channelCount:)`

New on `MobileCore` (kept: `stop()`, `interrupt()`, `exportFiles()`, `setAudioActive(active:)`,
`streams()` and the rest):

```swift
func setListen(patch: ListenPatch) throws        // throws CoreError
func listenPatch() -> ListenPatch               // what plays now
func listenReport() -> ListenReport?            // nil when both ears are silent
func listenColumns() -> [ListenColumn]          // L then R
```

New free functions (the rules are the core's; Swift does not re-implement them):

```swift
public func listenSet(patch: ListenPatch, ear: Ear, source: ListenSource?) -> ListenPatch
public func listenToggle(patch: ListenPatch, ear: Ear, source: ListenSource) -> ListenPatch
```

New types (all `Equatable, Hashable`; fields `public var`):

```swift
public enum Ear { case left, right }
public struct ListenSource { var stream: String; var channel: UInt16 }   // stream = StreamRow.id
public struct ListenPatch { var left: ListenSource?; var right: ListenSource? }
public struct ListenColumn { var ear: Ear; var name: String /* "L" | "R" */; var current: FeedOption? }
public struct ListenEarReport { var ear: Ear; var source: ListenSource; var stats: ListenStats }
public struct ListenReport { var left: ListenEarReport?; var right: ListenEarReport?; var timing: ListenTiming }
public enum ListenTiming { case silent, oneEar, oneStream, sharedClock, byArrival(why: String) }
```

`ListenStats` is unchanged.

## 2. What the core does (so that the Swift matches it)

- `listenSet(patch, ear, source)`: that ear plays `source`; `nil` or channel 0 is silent; the
  other ear is kept. `listenToggle`: `source` on the ear, or silent if the ear already plays
  exactly that source.
- `setListen(patch)`:
  1. A source whose stream has no description: throws `.notFound`. A channel the stream does
     not have: throws `.refused("Listen L: no such channel: the stream has 2")` (or
     `Listen R: ...`). In both cases **nothing changes**; what played plays on.
  2. Streams no longer patched are ended (their send to the phone deleted).
  3. A stream still patched is re-mapped in place (no new ask, no gap in the other ear). A new
     stream is asked of its engine as a send to the phone, or heard by multicast.
  4. An ear whose receive fails to start is cleared; **the other ear plays on**; the first
     failure is thrown as `.refused("Listen R: <why>")`, or `"Listen L and R: <why>"` when one
     stream fed both ears. Any failure while starting is `.refused` (an unreachable engine reads
     `"Listen L: unreachable"`).
  - `interrupt()` cuts short a `setListen` under way (returns at once; the ear being started is
    refused with "...: the listening stopped"). `stop()` is `setListen(empty)` and also cuts
    short one under way first.
- `listenPatch()`: the patch last set, less any ear whose stream is no longer received.
- `listenReport()`: `nil` when both ears are silent. Each ear carries its source and the
  `ListenStats` of the receive that plays it; **when both ears play one stream, both carry the
  same stats** (one receive). `timing`:
  - `.oneStream`: one stream on both ears (the same samples, whatever the channels);
  - `.oneEar`: one ear patched;
  - `.sharedClock`: two streams aligned by RTP timestamp (both name one PTP media clock);
  - `.byArrival(why:)`, `why` exactly one of: `"the streams are not timed by one clock"`,
    `"<stream display name> stopped"` (the leader stream stopped; the other ear plays on),
    `"the phone cannot tell how the streams line up"`.
  - `.silent` only when nothing is patched (then `listenReport()` is nil anyway).
- At most two streams. The phone never runs PTP.
- The stats CSV has the same header; one line per receive per second (the `stream` column
  tells them apart).

## 3. Swift changes (plan Task 7; keep to these, no new screens)

Files: `AnywayAudio/Core/RouteCore.swift`, `Core/RustCore.swift`, `Core/FakeCore.swift`,
`Core/CoreRules.swift`, `Listen/ListenModel.swift`, `Listen/ListeningView.swift`,
`Listen/StreamsView.swift`. Delete `Listen/ListenSelection.swift` and
`AnywayAudioTests/ListenSelectionTests.swift`. Create `Listen/ListenPatch.swift` and
`AnywayAudioTests/ListenPatchTests.swift`. Update every `RouteCore` conformer in the tests
(`AudioSessionTests.swift`'s `RefusingCore` and any other), `ListenModelTests.swift`,
`FakeCoreTests.swift`, `RustCoreLoopbackTests.swift`.

- App types in `RouteCore.swift` (mapped field for field in `RustCore`):
  `enum Ear { case left, right }`,
  `struct ListenSource: Hashable, Sendable { let stream: String; let channel: UInt16 }`,
  `struct ListenPatch: Equatable, Sendable { var left, right: ListenSource? }`,
  `enum ListenTiming: Equatable, Sendable { case silent, oneEar, oneStream, sharedClock, byArrival(String) }`,
  `struct ListenEarReport { let ear: Ear; let source: ListenSource; let stats: ListenStats }`,
  `struct ListenReport { let left, right: ListenEarReport?; let timing: ListenTiming }`.
- The protocol replaces `listen(stream:channels:)` and `stats()` with
  `func setListen(_ patch: ListenPatch) throws(CoreError)`, `func listenPatch() -> ListenPatch`,
  `func listenReport() -> ListenReport?`. `interrupt()` stays (with its default no-op).
- `CoreRules`: drop the five `listen*` selection wrappers; add `listenSet` and `listenToggle`
  calling `AnywayRouteMobile.listenSet(patch:ear:source:)` / `listenToggle(patch:ear:source:)`.
  `ListenPatch.swift` holds only `mutating func set(_ ear: Ear, _ source: ListenSource?)` and
  `mutating func toggle(_ ear: Ear, _ source: ListenSource)`, through `CoreRules`.
- `ListenModel`: `Current` holds `patch: ListenPatch` and `starting`.
  - `listen(_ stream:, channel:)` (the Streams screen's tap) patches that channel to **both**
    L and R: an explicit both-ears patch.
  - `setRight(_ channel: UInt16?)` sets R to that channel of L's stream; `nil` means "same as
    left" (R = L's source).
  - `setEar(_ ear: Ear, _ source: ListenSource?)` for the matrix to come.
  - `report: ListenReport?` replaces `stats` (the 1 s ticker calls `listenReport()`).
  - The worker, `interrupt` and the audio-session handling stay as they are. One change the
    new error rule needs: when `setListen` throws but `core.listenPatch()` is not empty (the
    other ear plays on), keep the session and the ticker, show the problem, and set `current`
    to the patch the core kept; only when the kept patch is empty do what the failure path does
    now (`core.stop()`, deactivate, `setAudioActive(false)`). Setting an empty patch is the
    stop path.
- `FakeCore.setListen` records `"setListen L=<stream>:<ch>|— R=<stream>:<ch>|—"` (`—` literal
  for an empty ear). Its `listenReport` gives the existing made-up stats per ear, timing
  `.oneStream` when both ears name one stream, `.byArrival("the streams are not timed by one
  clock")` for two streams, `.oneEar` for one ear, `nil` when empty. Keep `holdListens` and
  `interrupt` as they are.
- `ListeningView`: the "Channels" line becomes "L: <stream> <ch> · R: <stream> <ch>", with
  "silent" for an empty ear. The Right picker keeps "same as left" and its per-channel entries
  (now `setRight`). The "Measured" section is shown once for `.oneStream`, and once per ear,
  headed "Listen L" and "Listen R", otherwise. Timing as one line: "in step by timestamp"
  (`.sharedClock`), "by arrival: <why>" (`.byArrival`), nothing for `.oneStream`/`.oneEar`.
- `StreamsView`: the speaker icon is lit when either ear plays that stream. "Listen to ch N"
  stays (it is the both-ears tap). No other layout changes.
- Words people read say "Listen L", "Listen R", "Send", "Receive"; never "input"/"output".

## 4. Tests to write first (Swift Testing, as the files are)

```swift
@Test func listenPatchesBothEars()       // replaces listenStartsDualMono:
    // model.listen(stream, channel: 1) -> core.calls.last == "setListen L=\(id):1 R=\(id):1"
@Test func rightMovesWithinTheStream()   // replaces addChannelGoesStereo:
    // setRight(2) -> "setListen L=\(id):1 R=\(id):2"; setRight(nil) -> R back to \(id):1
@Test func eachEarTakesItsOwnStream()
    // setEar(.left, A:1), setEar(.right, B:2) -> FakeCore.listenReport() left A, right B, timing byArrival
@Test func anEmptyEarIsSilent()
    // setEar(.right, nil) after both -> report.right == nil, timing oneEar
@Test func clearingBothEarsStops()
    // stopClears, via setListen(empty): session deactivated, audio [true, false]
// ListenPatchTests: set/toggle through CoreRules give what the core's tests give:
//   set(.left, A:3) leaves right nil; set(.left, A:0) is nil (channel 0 is no source);
//   toggle(.right, A:2) sets it, toggling again clears it.
```

And, if it is quick: `setListen` refusing one ear while the other plays keeps the model playing
(FakeCore can refuse a stream named for it).

`RustCoreLoopbackTests`: move its listen onto `setListen` (both ears to one channel) and its
stats onto `listenReport()?.left?.stats`.

## 5. Check by hand

Run the app with `-fake-core` in the Simulator: tap a stream, set Right to ch 2, and see
"L: Stage out 1 · R: Stage out 2" with one Measured section.

## 6. Commit

```bash
git add apps/ios/AnywayAudio/Core apps/ios/AnywayAudio/Listen apps/ios/AnywayAudioTests
git rm apps/ios/AnywayAudio/Listen/ListenSelection.swift apps/ios/AnywayAudioTests/ListenSelectionTests.swift
git commit -s -m "feat(ios): RouteCore speaks Listen L and R; the Listening screen shows both"
```

(Commit identity and trailers as the PM's rules say; push to the same branch, no force-push.)

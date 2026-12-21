# Phone Listen: two independent mono receives Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** The phone has two Listen receives of its own, L and R. Each is mono and may take any
send channel of any stream. The phone's listen engine receives up to two streams at once and
keeps them in step, packet-timed and with no PTP, and the core and the Swift API describe the
Listen columns as two patches.

**Architecture:** The model lives in anyway-route-core `view/listen.rs` as a `ListenPatch`. It
has one `Option<ListenSource>` per ear and replaces `ListenSelection`, whose rule ("one stream,
one channel in both ears") is retired. The listen engine in anyway-route-mobile keeps a single
Route engine and adds, edits and removes one subscription per distinct stream while it runs. A
stream patched to both ears is one subscription that maps to outputs 1 and 2. Two streams are
two subscriptions. Repatching one ear never restarts the other ear's subscription. The sink
seam (`Seam::add`) keeps the two feeds in step in two ways. Both feeds always share one
lateness counter, so their link offsets stay equal. When both streams name the same PTP media
clock, the second feed is also played by the first feed's packet-recovered clock, shifted by
the difference of the two `mediaclk` offsets, which aligns the streams by RTP timestamp.
Otherwise each feed is timed by its own arrivals. The keeper of sends to the phone tracks one
send per stream.

**Tech Stack:** Rust 1.95 (edition 2021, as the workspace has it). anyway-route,
anyway-route-core and anyway-route-mobile (this repo). anyway-stream and anyway-stream-audio
`=0.1.0-beta.7` (their `mixer.rs`, `lib.rs`, `stream_clock.rs`, `playout.rs`,
`receive_session.rs` and `clock.rs` are unchanged from beta.7 to paradiso `origin/main`
2a963fb3). UniFFI. Swift (apps/ios: RouteCore, RustCore, FakeCore, ListenModel).

**Spec:** `docs/design/ux-standard.md`, section 10 ("The iPhone app": the Listen bullets) and
section 11 (the bullet "Listen as the phone's own two receives" and the table row "Two listen
streams at once on the phone").

## How the two receives are kept in step (decided here)

What the code does today (beta.7, read from source; nothing in this section was measured on a
phone for two streams):

- Each feed in the mixer (`anyway_stream_audio::mixer`) is played independently. Every block
  it computes `target = media.position(clock.ptp_ns(play_local)) - link_offset.frames()`
  (mixer.rs 333-339). Two feeds therefore play the same instant only if they share a clock
  model, a media mapping and a link offset.
- A packet-timed receive's clock is a `StreamClock`. Its model maps local time to "the
  unwrapped RTP timestamp in nanoseconds, to be read with a MediaClock whose offset is zero"
  (stream_clock.rs 130-133). That model is the earliest arrival in each 1 s window
  (`WINDOW_NS`), so it sits one network delay behind the sender, "steady but unknown". Two
  streams timed this way are each played a fixed delay after their own earliest arrivals. The
  difference between the ears is then the difference of the two senders' send lag plus their
  network delays. Nothing on the phone can see that difference, and it has not been measured.
- Lateness: each receive writes its own `running_late`, which is the `StreamClock`'s lateness
  over the last 10 windows (receive_session.rs 2694-2699). The mixer raises a feed's told link
  offset from it (`cover_network`, mixer.rs 331-336). The phone starts at
  `START_ALLOWANCE_MS` = 250 ms. That figure is measured: 116 ms in all was too little on an
  iPhone, where Wi-Fi stalls of 123 to 233 ms were heard (listen.rs comment). On a stall,
  only the stalled stream's offset would rise, and the ears would then sit apart by the rise.
- A playout jumps when it is more than 2 ms from its target for 3 blocks, or more than 50 ms
  at once (`ResyncRule`, playout.rs 214-217). Below that it is steered, at 1000 ppm at most.

The decision:

1. **The same stream on both ears is one receive** (one subscription, `map` to outputs 1 and
   2). Both ears are the same samples. This covers today's stereo case.
2. **Two streams always share one lateness counter.** The seam gives both feeds one
   `Arc<AtomicU32>` and copies `max(own L, own R)` into it every 20 ms. Both told offsets
   therefore rise together, from 250 ms. The cost: a stall on one stream also makes the other
   ear jump once (`cover_network` restarts its playout). Keeping the ears in step was chosen
   over sparing that ear the gap.
3. **Alignment by RTP timestamp when both streams name one media clock.** The test is
   `shared_timeline(a, b)`: both `ref_clock`s are `RefClock::Ptp` with the same grandmaster
   and domain (or both `PtpTraceable`), both have the same `sample_rate`, both have
   `media_clock_offset: Some(_)`, and both feeds arrive with `media.offset == 0` (stream-timed,
   as the receiver gives them). If all of that holds, the second feed added (the follower) is
   played by a `FollowClock`, which is the first feed's (the leader's) model with `ptp_ref`
   shifted by `(off_follower - off_leader) mod 2^32` frames, in ns. Both streams' timestamps
   then come from one PTP time at their senders, so the same sender-side instant plays in both
   ears. The only skew left is each playout's steering error. Why this and not arrival: it is
   the only way the phone can know which samples belong together, and AES67 streams name their
   PTP clock and `mediaclk:direct` (AES67 clause 8, cited only). The claim that the ears land
   within 1 frame is pinned by a loopback test (Task 4), not assumed.
4. **Otherwise, by arrival.** Each feed keeps its own `StreamClock`. The report says "by
   arrival" and gives no skew figure, because the skew is not known. Task 4's loopback test
   prints the lag it measures in this case for the record and asserts no bound.
5. **One stream stops.** Its ear plays silence (the mixer fades its feed) and its stats say so.
   It stays patched and plays again when the stream returns. The other ear plays on. If the
   leader stops (its subscription is not `Fine::Receiving`, or its feed is removed), the
   follower switches to its own clock: one step, counted in its `resyncs`. The report then
   says "by arrival: <leader stream> stopped". After the leader has been `Receiving` for
   `REPAIR_AFTER` = 2 s again, the follower is re-paired, which is one more step. If an ear is
   unpatched, the other receive is alone and stays on its own clock.

## Global Constraints

- The phone never runs PTP. `ptp_never` (`PtpPolicy::Never`) stays the only policy the listen
  engine runs with, and no change opens UDP 319 or 320 (spec 3: "The phone never runs PTP;
  listening on the phone is packet-timed").
- The Listen columns are the phone's own. They are not served over AES70 (the listen engine
  has no control face, and none is added), and the phone does not become a network device
  (spec 10).
- Listen L is output 1 ("Left") and Listen R is output 2 ("Right") of the listen engine's
  `NewPatch`. An ear with no source is silent. A channel patched only to L plays only in the
  left output (spec 10).
- At most two receives: one per ear, or one shared by both.
- Today's rule is retired. `ListenSelection`, `listen_first`, `listen_add`,
  `listen_remove_second`, `listen_is_dual_mono`, `listen_valid`, `MobileCore::listen` and
  `MobileCore::stats` are removed, not kept beside the new API.
- `START_ALLOWANCE_MS` stays 250. `NOT_HEARD_AFTER` stays 4 s. The not-heard wording in
  `not_heard_word` stays as it is.
- `STATS_HEADER` (the CSV's columns, "in cielo's names") does not change. Each receive writes
  its own line once a second, and the `stream` column tells them apart.
- No new SwiftUI screen (spec 14: screens wait for mockup approval). The Streams and Listening
  screens must keep working. They may show L and R from the new model.
- Every new file has the two-line SPDX/copyright header that the others have.
- Words a person reads say "Listen L", "Listen R", "Send" and "Receive". The words "input"
  and "output" do not appear in reasons or labels.
- Generic example names only in tests (`Stage out`, `Booth mix`, `239.69.x.y`, `192.0.2.x`).
- CI gates: `cargo fmt --all --check`; `cargo clippy --workspace --all-targets -- -D warnings`;
  `cargo test -p anyway-route-core -p anyway-route-mobile`. Swift runs on the Mac:
  `apps/ios/scripts/test.sh` (on Linux, `cargo test -p anyway-route-mobile --test bindings`
  checks only the generated surface).
- Other agents work in this worktree. Stage only the files your task names, and never
  `git add -A`.

## Review Focus

1. Repatching one ear while the other plays (R moved to another stream): L's subscription is
   not touched. Its `resyncs` does not rise, `received` keeps climbing, and its level holds
   through the change (Task 3, `repatching_right_leaves_left_playing`).
2. One stream patched to both ears, then R moved to another channel of the same stream: it
   stays one receive (a `set_map`), and no second send to the phone is asked for (Task 3
   `one_stream_on_both_ears_is_one_receive`; Task 5 `moving_an_ear_within_a_stream_asks_nothing`).
3. The leader stream stops while the follower plays: the follower keeps playing, and the
   report says by arrival and why (Task 4, `the_leader_stopping_leaves_the_follower_playing`).
4. A Wi-Fi stall on one stream only: both ears' `delay_ms` rise together and end equal
   (Task 4, `a_stall_on_one_stream_raises_both_ears`).
5. A patch that cannot be played (a stream that is gone, a channel beyond the stream's count,
   or a stream that cannot start): it is refused with a reason that names the ear. A patch
   that fails validation changes nothing. An ear that fails to start is cleared, and the other
   ear stays as it was (Task 6, `a_bad_ear_is_refused_by_name_and_the_other_plays_on`).

---

### Task 1: The Listen patch in the core

**Files:**
- Modify: `crates/anyway-route-core/src/view/listen.rs` (replace the whole file)
- Modify: `crates/anyway-route-core/src/view.rs:34` (the re-export)
- Test: `crates/anyway-route-core/src/view/tests.rs` (replace
  `a_listen_selection_holds_one_or_two_distinct_channels_from_1`)

**Interfaces:**
- Produces, in `anyway_route_core::view` (re-exported as `view::{Ear, ListenSource, ListenPatch, ListenReceive, ListenColumn}`):

```rust
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Ear { Left, Right }
impl Ear { pub fn output(self) -> u16 /* Left 1, Right 2 */; pub fn name(self) -> &'static str /* "L", "R" */ }

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ListenSource { pub stream: String /* a StreamRow::id */, pub channel: u16 /* 1-based */ }

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ListenPatch { pub left: Option<ListenSource>, pub right: Option<ListenSource> }

/// One receive the patch needs: a distinct stream and the ears it feeds.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ListenReceive { pub stream: String, pub map: Vec<crate::patch::MapEntry> }

/// A Listen column as the matrix draws it.
#[derive(Clone, Debug, PartialEq)]
pub struct ListenColumn { pub ear: Ear, pub name: String /* "L" | "R" */, pub current: Option<super::FeedOption> }

impl ListenPatch {
    pub fn get(&self, ear: Ear) -> Option<&ListenSource>;
    pub fn set(&self, ear: Ear, source: Option<ListenSource>) -> ListenPatch;   // channel 0 -> None
    pub fn toggle(&self, ear: Ear, source: ListenSource) -> ListenPatch;        // same source again -> None
    pub fn is_empty(&self) -> bool;
    pub fn receives(&self) -> Vec<ListenReceive>;   // left's stream first; one per distinct stream
    pub fn check(&self, channels_of: impl Fn(&str) -> Option<u16>) -> Result<(), (Ear, String)>;
}
pub fn columns(patch: &ListenPatch, streams: &[super::StreamRow]) -> Vec<ListenColumn>;
```

- [ ] **Step 1: Write the failing tests** in `view/tests.rs`:

```rust
#[test]
fn each_ear_takes_its_own_source_and_an_empty_ear_is_silent() {
    let s = |stream: &str, channel| ListenSource { stream: stream.into(), channel };
    let p = ListenPatch::default().set(Ear::Left, Some(s("a", 3)));
    assert_eq!(p.right, None);
    assert_eq!(p.receives(), vec![ListenReceive { stream: "a".into(),
        map: vec![MapEntry { output: 1, channel: 3 }] }]);
    let p = p.set(Ear::Right, Some(s("b", 1)));
    assert_eq!(p.receives().iter().map(|r| r.stream.as_str()).collect::<Vec<_>>(), ["a", "b"]);
    assert_eq!(p.set(Ear::Left, Some(s("a", 0))).left, None, "channel 0 is no source");
    assert!(ListenPatch::default().receives().is_empty());
}

#[test]
fn one_stream_on_both_ears_is_one_receive() {
    let s = |channel| ListenSource { stream: "a".into(), channel };
    let p = ListenPatch { left: Some(s(1)), right: Some(s(2)) };
    assert_eq!(p.receives(), vec![ListenReceive { stream: "a".into(), map: vec![
        MapEntry { output: 1, channel: 1 }, MapEntry { output: 2, channel: 2 }] }]);
    let same = ListenPatch { left: Some(s(4)), right: Some(s(4)) };
    assert_eq!(same.receives()[0].map, vec![MapEntry { output: 1, channel: 4 }, MapEntry { output: 2, channel: 4 }]);
}

#[test]
fn a_tap_on_the_source_an_ear_has_unpatches_it() {
    let s = ListenSource { stream: "a".into(), channel: 2 };
    let p = ListenPatch::default().toggle(Ear::Right, s.clone());
    assert_eq!(p.right, Some(s.clone()));
    assert_eq!(p.toggle(Ear::Right, s).right, None);
}

#[test]
fn a_patch_is_checked_ear_by_ear() {
    let s = |stream: &str, channel| Some(ListenSource { stream: stream.into(), channel });
    let count = |id: &str| (id == "a").then_some(2);
    assert_eq!(ListenPatch { left: s("a", 2), right: None }.check(count), Ok(()));
    assert_eq!(ListenPatch { left: s("a", 1), right: s("a", 3) }.check(count),
        Err((Ear::Right, "no such channel: the stream has 2".into())));
    assert_eq!(ListenPatch { left: s("gone", 1), right: None }.check(count),
        Err((Ear::Left, "the stream is not on the network".into())));
}

#[test]
fn the_listen_columns_say_what_each_ear_plays() {
    // streams: one row "a" named "Stage out", 2 channels (use the file's existing row helper).
    let p = ListenPatch { left: Some(ListenSource { stream: "a".into(), channel: 2 }), right: None };
    let c = columns(&p, &rows);
    assert_eq!(c.iter().map(|c| c.name.as_str()).collect::<Vec<_>>(), ["L", "R"]);
    assert_eq!(c[0].current.as_ref().map(|o| o.label.as_str()), Some("Stage out 2"));
    assert_eq!(c[1].current, None);
}
```

- [ ] **Step 2: Run them to verify they fail**

Run: `cargo test -p anyway-route-core view::tests -- listen ear tap columns`
Expected: FAIL to compile (`ListenPatch`, `Ear` not found).

- [ ] **Step 3: Implement in `view/listen.rs`**, replacing `ListenSelection`. Update the module doc to state the two-receive rule in the spec's words. `columns` labels with
  `option_label` (view.rs 996). For a source whose stream is not in `streams`, the label uses
  `stream_name(key)` and falls back to the key itself. `check` reports the first bad ear,
  left first. Change `view.rs:34` to
  `pub use listen::{columns as listen_columns, Ear, ListenColumn, ListenPatch, ListenReceive, ListenSource};`.

- [ ] **Step 4: Run the tests to verify they pass**

Run: `cargo test -p anyway-route-core`
Expected: PASS. (anyway-route-mobile does not build yet. Task 6 moves it over. Do not run the
workspace tests in this task.)

- [ ] **Step 5: Commit**

```bash
git add crates/anyway-route-core/src/view/listen.rs crates/anyway-route-core/src/view.rs crates/anyway-route-core/src/view/tests.rs
git commit -m "feat(core): Listen L and R as two independent patches"
```

---

### Task 2: The listen engine holds one receive per stream

**Files:**
- Modify: `crates/anyway-route-mobile/src/listen.rs`
- Test: `crates/anyway-route-mobile/src/listen.rs` (`mod tests`)

**Interfaces:**
- Consumes: `ListenReceive`, `MapEntry` (Task 1).
- Produces, on `Listener` (it replaces `listen`, `stats` and `stream`; `stop`,
  `set_audio_active` and `export_files` stay):

```rust
pub const MAX_RECEIVES: usize = 2;
/// Adds the receive of `stream` (its key) from `info` playing `map`, or, when it is held,
/// changes its map (same `info`) or replaces it (a new `info`: a send to the phone asked again).
/// No other receive is touched. The engine starts with the first receive.
pub fn set(&self, stream: &str, info: &StreamInfo, map: Vec<MapEntry>) -> Result<(), CoreError>;
/// Removes that receive only; the engine stops with the last.
pub fn remove(&self, stream: &str);
pub fn streams(&self) -> Vec<String>;          // held, in the order added
pub fn map_of(&self, stream: &str) -> Option<Vec<MapEntry>>;
pub fn report(&self) -> Vec<(String, ListenStats)>;   // one per receive, in `streams()` order
pub fn set_sent(&self, stream: &str, sent: bool);
```

- Internals that later tasks rely on: `Running` (the engine, core, stop flag, writer) is held
  once. A `Receive { sub: u32, stream: String, info: StreamInfo, map, began, multicast, sent,
  longest }` is kept per stream. The subscription ids are 1 and 2, reused. Per-feed
  `PlayerStats` are kept in `Seam` by the ears a feed's `config.map` plays (`[Some, None]` is
  L, `[None, Some]` is R, both is both), and `Receive` looks its stats up by its map's ears.

- [ ] **Step 1: Write the failing unit tests**:

```rust
#[test]
fn a_feeds_ears_are_read_from_its_map() {
    assert_eq!(ears_of(&[Some(0), None]), vec![Ear::Left]);
    assert_eq!(ears_of(&[None, Some(1)]), vec![Ear::Right]);
    assert_eq!(ears_of(&[Some(0), Some(0)]), vec![Ear::Left, Ear::Right]);
}

#[test]
fn a_third_stream_is_refused() { /* Listener on a TestSink, three StreamInfo fixtures (no packets):
    set a, set b ok; set c == Err(CoreError::refused("the phone listens to two streams at most"));
    streams() == ["a", "b"] */ }

#[test]
fn removing_the_last_receive_stops_the_engine() { /* set a, remove a: streams() empty,
    report() empty, sink.feeds() == 0 */ }
```

- [ ] **Step 2: Run them to verify they fail**

Run: `cargo test -p anyway-route-mobile --lib listen::tests`
Expected: FAIL to compile (`ears_of`, `Listener::set` missing).

- [ ] **Step 3: Implement.** Do not stop and start the engine per change. Use
  `Core::add` / `Core::set_map` / `Core::replace_subscription` / `Core::remove` on the running
  core (core.rs 854, 885, 1222, 868), under the existing `turn` lock. The stats writer thread
  writes one `csv_line(unix_ms, &stream, &stats)` per receive. `export_files` does the same.
  `listen_map` is deleted, and the map comes from `ListenReceive`. Each receive keeps its own
  `began`, `multicast` and `sent` for `not_heard_word`.

- [ ] **Step 4: Run the tests to verify they pass**

Run: `cargo test -p anyway-route-mobile --lib listen::tests`
Expected: PASS. (`lib.rs` and `phone_send.rs` callers are moved in Tasks 5 and 6. Until then,
leave the old `Listener::listen(id, info, channels)` in place as a thin wrapper over `set`
(one receive; `[a]` maps to both ears, `[a, b]` to L and R) so the crate builds. Do not mark it
`#[deprecated]`, because clippy `-D warnings` would fail. Task 6 deletes it.)

- [ ] **Step 5: Commit**

```bash
git add crates/anyway-route-mobile/src/listen.rs
git commit -m "feat(mobile): the listen engine holds one receive per stream"
```

---

### Task 3: Two streams end to end on loopback

**Files:**
- Modify: `crates/anyway-route-mobile/tests/listen.rs`

**Interfaces:**
- Consumes: `Listener::{set, remove, report, map_of}` (Task 2).
- Produces, as test helpers in this file (Task 4 uses them): `Sender::start_with(interface,
  name, group, port, model: ClockModel, source: Box<dyn PacketSource + Send>) -> Sender`,
  `Sender::pause(&self, d: Duration)`, and `Card::levels() -> [f64; 2]` (as now).
  `Sender::start` becomes `start_with(..., ClockModel::fixed(local_now, tai_now), Tone)`.

- [ ] **Step 1: Write the failing tests**:

```rust
#[test]
fn a_channel_patched_only_to_left_plays_only_in_the_left_ear() {
    // one Sender (Tone at LEVEL_DB); listener.set(id, &stream, vec![MapEntry{output:1,channel:1}])
    // levels() after "playing": [0] within 1 dB of LEVEL_DB; [1] < -90.0 (silent)
}

#[test]
fn two_streams_play_one_in_each_ear() {
    // Sender A (Tone LEVEL_DB) and B (Tone LEVEL_DB - 10.0) on two groups;
    // set(A, [1->ch1]), set(B, [2->ch1]); levels ~[LEVEL_DB, LEVEL_DB-10] within 1 dB;
    // report().len() == 2, both states "playing"
}

#[test]
fn repatching_right_leaves_left_playing() {
    // A on L, B on R playing; note A's stats (resyncs r0, received n0);
    // remove(B); set(C, [2->ch1]) with a third sender C;
    // during and after: every 10 ms block's left peak within 1 dB of LEVEL_DB (no gap),
    // A's resyncs == r0, A's received > n0
}

#[test]
fn one_stream_on_both_ears_is_one_receive() {
    // set(A, [1->1, 2->2]): sink.feeds() == 1, report().len() == 1;
    // then set(A, [1->1, 2->1]) (R moved within A): still one feed, streams() == [A]
}

#[test]
fn an_empty_patch_is_silence_and_no_engine() {
    // set then remove: report() empty; no UDP port of the stream still held (Linux, udp_ports())
}
```

- [ ] **Step 2: Run them to verify they fail or pass for the right reason**

Run: `cargo test -p anyway-route-mobile --test listen`
Expected: the new tests compile against Task 2 and pass. Any failure is a Task 2 defect, and
it is fixed there. Existing tests are moved to `set` with the map their old `channels` meant
(`[1]` becomes `1->1, 2->1`, an explicit both-ears patch).

- [ ] **Step 3: Commit**

```bash
git add crates/anyway-route-mobile/tests/listen.rs
git commit -m "test(mobile): two listen receives on loopback"
```

---

### Task 4: Keeping the two receives in step

**Files:**
- Create: `crates/anyway-route-mobile/src/listen_timing.rs`
- Modify: `crates/anyway-route-mobile/src/listen.rs` (`Seam::add`, `Seam::remove`, the tick)
- Modify: `crates/anyway-route-mobile/src/lib.rs` (`pub mod listen_timing;`)
- Test: `crates/anyway-route-mobile/src/listen_timing.rs` (`mod tests`),
  `crates/anyway-route-mobile/tests/listen.rs`

**Interfaces:**
- Consumes: Seam's ears per feed (Task 2). Test helpers `Sender::start_with` and `pause`
  (Task 3).
- Produces:

```rust
pub const LATE_EVERY: Duration = Duration::from_millis(20);
pub const REPAIR_AFTER: Duration = Duration::from_secs(2);

/// The frames to add to the leader's timeline to read the follower's, when the two streams'
/// timestamps come from one media clock; None otherwise (see the plan's rule 3).
pub fn shared_timeline(leader: &StreamInfo, follower: &StreamInfo) -> Option<u32>;

/// A follower's clock: the leader's model shifted by `shift_frames` at `rate` while `paired`
/// is set and the leader gives a model; else its own. `stream_timed()` is always `Some(true)`.
pub struct FollowClock { /* leader, own: Arc<dyn ClockSource>, shift_frames: u32, rate: u32, paired: Arc<AtomicBool> */ }
impl FollowClock { pub fn new(leader: Arc<dyn ClockSource>, own: Arc<dyn ClockSource>, shift_frames: u32, rate: u32, paired: Arc<AtomicBool>) -> Self; }
impl ClockSource for FollowClock { /* clock, try_clock, stream_timed */ }

/// How the ears are timed now, for the report (exported over UniFFI in Task 6).
#[derive(Clone, Debug, PartialEq, Eq, uniffi::Enum)]
pub enum ListenTiming {
    Silent,            // no receive
    OneEar,            // one receive, one ear
    OneStream,         // one receive on both ears: the same samples
    SharedClock,       // two receives aligned by RTP timestamp
    ByArrival { why: String },  // two receives, each by its own packets
}
```

  `Listener::timing() -> ListenTiming` is added to `Listener`. The `why` texts are exact:
  `"the streams are not timed by one clock"`, `"<display name> stopped"` (the leader), and
  `"the phone cannot tell how the streams line up"` (the follower arrived with
  `media.offset != 0`).

- [ ] **Step 1: Write the failing unit tests** (`listen_timing.rs`):

```rust
#[test]
fn streams_of_one_ptp_clock_share_a_timeline() {
    // a, b: RefClock::Ptp{grandmaster: G, domain: 0}, 48000, media_clock_offset Some(100), Some(40)
    assert_eq!(shared_timeline(&a, &b), Some(40u32.wrapping_sub(100)));
    // other domain, other grandmaster, 44100 vs 48000, an offset None, RefClock::Local on either: None
    // both PtpTraceable with offsets: Some(..)
}

#[test]
fn a_follow_clock_reads_the_leader_shifted_and_its_own_when_unpaired() {
    // leader model fixed(local 0, ptp 1_000_000_000); own fixed(0, 5); shift 48 frames at 48 kHz
    // paired: clock().ptp_ref == 1_000_000_000 + 1_000_000 ; unpaired: own's model
    // stream_timed() == Some(true) both ways
}
```

- [ ] **Step 2: Write the failing loopback tests** (`tests/listen.rs`). Add a `Ramp` test source
  (`PacketSource`) whose sample at media frame `f` is `((f.rem_euclid(4800)) as f32 / 4800.0) - 0.5`
  on every channel, so that equal samples mean equal sender instants.

```rust
#[test]
fn streams_of_one_media_clock_play_in_step_by_timestamp() {
    // one ClockModel for both Senders, Ramp source; both descriptions given
    // ref_clock = RefClock::Ptp{G, 123} and their media_clock_offset (as the PTP test does);
    // A on L, B on R; after "playing" on both: lag(L, R) over the last 100 ms, searched in
    // -480..=480 frames by least sum |L[n] - R[n+k]|: |lag| <= 1 frame;
    // listener.timing() == ListenTiming::SharedClock
}

#[test]
fn streams_of_two_clocks_play_by_arrival_and_say_so() {
    // the same, ref_clock Local on both: timing() == ByArrival{why: "the streams are not timed by one clock"};
    // both ears play; eprintln!("by-arrival lag on loopback: {lag} frames") — recorded, not asserted
}

#[test]
fn a_stall_on_one_stream_raises_both_ears() {
    // A on L, B on R playing; B.pause(300 ms); after both "playing" again and 2 s more:
    // report delay_ms of A and B: both > 250.0 + 100.0, and |dA - dB| < 1.0
}

#[test]
fn the_leader_stopping_leaves_the_follower_playing() {
    // shared-clock setup; drop(A sender): R's level stays within 1 dB of its tone after the switch;
    // timing() == ByArrival{why: "<A display name> stopped"}; B's resyncs rose by at most 1;
    // A's report state is not "playing"; A stays in streams()
}
```

- [ ] **Step 3: Run them to verify they fail**

Run: `cargo test -p anyway-route-mobile listen_timing && cargo test -p anyway-route-mobile --test listen -- step stall leader arrival`
Expected: FAIL (module missing; `timing()` missing).

- [ ] **Step 4: Implement.**
  - `Seam` shares a `Pairing` (behind a `Mutex`) with `Listener`. It holds each live feed's ears,
    `StreamInfo`, own clock, own `running_late` and `PlayerStats`, the shared lateness
    `Arc<AtomicU32>`, the `paired` flag and the leader's id. `Listener::set` writes the
    `StreamInfo` for the ears before the core adds or edits the subscription. `Seam::add` reads
    it by the feed's ears.
  - In `Seam::add`, every feed's `config.running_late` is replaced by the shared counter, with
    the original kept in `Pairing`. If another feed is live and `shared_timeline(leader, this)`
    is `Some` and `config.media.offset == 0`, `config.clock` is replaced by a `FollowClock`.
  - A `mobile-pair` thread runs every `LATE_EVERY`. It stores `max` of the receives' own
    counters in the shared one, clears `paired` while the leader's subscription is not
    `Fine::Receiving` (or its feed is gone), and sets it again after `REPAIR_AFTER` of
    `Receiving`. It logs each change of timing to the history with `Core::say`.
  - `Seam::remove(leader)` clears `paired` for good, so the follower is now alone.
  - Do not touch `ptp_never`, and do not add a `PtpPolicy`.

- [ ] **Step 5: Run the tests to verify they pass**

Run: `cargo test -p anyway-route-mobile`
Expected: PASS, including `listening_to_a_stream_that_names_ptp_opens_no_ptp_socket` unchanged.
Write down the printed by-arrival lag in the task's report.

- [ ] **Step 6: Commit**

```bash
git add crates/anyway-route-mobile/src/listen_timing.rs crates/anyway-route-mobile/src/listen.rs crates/anyway-route-mobile/src/lib.rs crates/anyway-route-mobile/tests/listen.rs
git commit -m "feat(mobile): keep two listen receives in step (shared lateness; RTP alignment on one media clock)"
```

---

### Task 5: Sends to the phone, one per stream

**Files:**
- Modify: `crates/anyway-route-mobile/src/phone_send.rs`, `crates/anyway-route-mobile/src/lib.rs` (callers only)
- Test: `crates/anyway-route-mobile/src/phone_send.rs` (`mod tests`)

**Interfaces:**
- Consumes: `Listener::{set, remove, map_of, stop}` (Task 2).
- Produces, on `Keeper` (it replaces `restart`, `play` and the single `held`):

```rust
/// Ends stream `stream`'s send and keeping and removes its receive, in one turn; the
/// generation a new listen of it is of.
pub fn restart_stream(&self, stream: &str) -> u64;
pub fn ask(&self, engine: &str, stream: &str, inputs: &[u16]) -> Result<Option<Asked>, CoreError>; // as now, held per stream
pub fn play(&self, stream: String, info: &StreamInfo, map: Vec<MapEntry>,
            asked: Option<(String, Vec<u16>, &Asked)>, generation: u64) -> Result<(), CoreError>;
/// A held stream's ears changed: the listener's map only; nothing asked of an engine.
pub fn set_map(&self, stream: &str, map: Vec<MapEntry>) -> Result<(), CoreError>;
pub fn end_stream(&self, stream: &str);   // its send deleted, its receive removed
pub fn stop(&self);                        // every stream
pub fn cancel(&self);                      // every ask and keeping under way, at once
```

  The generations are one global counter (raised by `stop` and `cancel`) plus one counter per
  stream (raised by `restart_stream` and `end_stream`). An ask or a keeping is over once
  either counter has moved since it began. `held` becomes
  `Mutex<BTreeMap<String /*stream*/, (String /*engine*/, u32 /*endpoint*/)>>`. When `keeping`
  re-asks, it plays `listener.map_of(stream)`, and it returns if that is `None`.

- [ ] **Step 1: Write the failing tests** (the existing `Fake` gains a second stream, "Booth",
  whose sends are made as endpoint 8):

```rust
#[test]
fn two_streams_hold_two_sends_and_ending_one_keeps_the_other() {
    // listen "Stage" to L and "Booth" to R through the keeper; calls has "ask e" twice;
    // end_stream("Booth"): calls ends with "delete e 8"; no "delete e 7";
    // listener.streams() == ["Stage"]
}

#[test]
fn moving_an_ear_within_a_stream_asks_nothing() {
    // play "Stage" on [1->2]; set_map("Stage", [1->2, 2->1]): no new "ask e"; map_of == the new map
}

#[test]
fn a_cancel_cuts_short_every_ask_under_way() { /* as an_interrupt_between_the_ask_and_the_listen_lets_the_send_go, with two streams */ }
```

  Move the existing tests over to the new names, keeping what they assert (B-2026-12-21-d among
  them).

- [ ] **Step 2: Run them to verify they fail**

Run: `cargo test -p anyway-route-mobile --lib phone_send::tests`
Expected: FAIL to compile.

- [ ] **Step 3: Implement** per the Interfaces block. Keep `SEND_WAIT`, `LOOK_EVERY` and
  `ASK_AGAIN_*`, and keep the order "held before the wait looks at the generation". So that
  the crate still builds, move `MobileCore::listen`, `stop` and `interrupt` in `lib.rs` onto
  the new calls. `listen` becomes `stop()` followed by `restart_stream`, `ask` and `play` of
  one receive, with the old channels mapped as in Task 2's wrapper. Task 6 replaces it.

- [ ] **Step 4: Run the tests to verify they pass**

Run: `cargo test -p anyway-route-mobile --lib phone_send::tests`
Expected: PASS.

- [ ] **Step 5: Commit**

```bash
git add crates/anyway-route-mobile/src/phone_send.rs crates/anyway-route-mobile/src/lib.rs
git commit -m "feat(mobile): one send to the phone per listened stream"
```

---

### Task 6: MobileCore and the UniFFI surface

**Files:**
- Modify: `crates/anyway-route-mobile/src/api.rs`, `crates/anyway-route-mobile/src/lib.rs`,
  `crates/anyway-route-mobile/src/listen.rs` (delete the deprecated `listen`)
- Test: `crates/anyway-route-mobile/tests/bindings.rs`, `crates/anyway-route-mobile/tests/listen.rs`

**Interfaces:**
- Consumes: Tasks 1, 2, 4 and 5.
- Produces (UniFFI, in `api.rs`): `#[uniffi::remote(Enum)] Ear`, `#[uniffi::remote(Record)]`
  `ListenSource`, `ListenPatch`, `ListenColumn`. Free functions
  `listen_set(patch: ListenPatch, ear: Ear, source: Option<ListenSource>) -> ListenPatch` and
  `listen_toggle(patch: ListenPatch, ear: Ear, source: ListenSource) -> ListenPatch`. New
  records:

```rust
pub use crate::listen_timing::ListenTiming; // Task 4's, already uniffi::Enum
#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct ListenEarReport { pub ear: Ear, pub source: ListenSource, pub stats: ListenStats }
#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct ListenReport { pub left: Option<ListenEarReport>, pub right: Option<ListenEarReport>, pub timing: ListenTiming }
```

  On `MobileCore`:
  `set_listen(patch: ListenPatch) -> Result<(), CoreError>`, `listen_patch() -> ListenPatch` (what
  plays now), `listen_report() -> Option<ListenReport>` (None when the patch is empty),
  `listen_columns() -> Vec<ListenColumn>`. `stop()` (which is `set_listen(empty)`),
  `interrupt()` and `export_files()` stay. `listen(stream, channels)` and `stats()` are removed,
  and so are the five `listen_*` selection functions. When both ears share a receive, both
  ear reports carry that one receive's `ListenStats`.

  `set_listen` works in this order. (1) A source whose stream has no description returns
  `NotFound`. Then `patch.check(channels_of)` runs against the descriptions, and a failure
  returns `Refused { reason: "Listen L: <why>" }`. Either way nothing changes. (2) It calls `end_stream` for each held stream the patch
  no longer names. (3) For each `ListenReceive`, it calls `set_map` when the stream is held,
  and otherwise `restart_stream`, then `ask` and `play` as `listen` does now. (4) An ear whose
  receive failed is cleared from the patch it keeps. The first failure is returned as
  `Refused { reason: "Listen R: <why>" }`, and the other ear plays on. `listen_report` calls
  `set_sent` per stream, as `stats` does now.

- [ ] **Step 1: Write the failing tests.** In `bindings.rs`, replace the selection items with:

```rust
"func setListen(patch: ListenPatch) throws",
"func listenPatch() -> ListenPatch",
"func listenReport() -> ListenReport?",
"func listenColumns() -> [ListenColumn]",
"public struct ListenPatch", "public struct ListenSource", "public enum Ear",
"public struct ListenReport", "public struct ListenEarReport", "public enum ListenTiming",
"case byArrival(why: String)",
"func listenSet(patch: ListenPatch, ear: Ear, source: ListenSource?) -> ListenPatch",
"func listenToggle(patch: ListenPatch, ear: Ear, source: ListenSource) -> ListenPatch",
```

  Add a list of items that must be absent: `"func listen(stream:"`, `"func stats()"`,
  `"ListenSelection"`. In `tests/listen.rs`, move
  `a_stream_announced_is_listed_played_counted_exported_and_stopped` onto `set_listen` (patch
  L and R to channels 1 and 2 of one stream; then L only; then empty, giving `listen_report() == None`),
  and add:

```rust
#[test]
fn a_bad_ear_is_refused_by_name_and_the_other_plays_on() {
    // L = (A, 1) playing; set_listen(L=(A,1), R=(A,9)) == Err(Refused{"Listen R: no such channel: the stream has 2"});
    // listen_patch() still L=(A,1), R=None; A still playing
    // set_listen(L=(A,1), R=("239.69.252.99:5004|Nothing",1)) == Err(NotFound); patch unchanged
}
```

- [ ] **Step 2: Run them to verify they fail**

Run: `cargo test -p anyway-route-mobile --test bindings --test listen`
Expected: FAIL (the items are missing).

- [ ] **Step 3: Implement** per the Interfaces block. Update the crate doc in `lib.rs` line 10
  ("one stream") and the `listen.rs` module doc ("One stream at a time") to the two-receive
  rule.

- [ ] **Step 4: Run the whole crate and the gates**

Run: `cargo fmt --all --check && cargo clippy --workspace --all-targets -- -D warnings && cargo test -p anyway-route-core -p anyway-route-mobile`
Expected: PASS, with the wrapper from Task 2 gone.

- [ ] **Step 5: Commit**

```bash
git add crates/anyway-route-mobile/src/api.rs crates/anyway-route-mobile/src/lib.rs crates/anyway-route-mobile/src/listen.rs crates/anyway-route-mobile/tests/bindings.rs crates/anyway-route-mobile/tests/listen.rs
git commit -m "feat(mobile): set_listen, listen_report and the Listen columns over UniFFI"
```

---

### Task 7: The Swift RouteCore, FakeCore and the screens kept working (Mac)

**Files:**
- Modify: `apps/ios/AnywayAudio/Core/RouteCore.swift`, `Core/RustCore.swift`,
  `Core/FakeCore.swift`, `Core/CoreRules.swift`, `Listen/ListenModel.swift`,
  `Listen/ListeningView.swift`, `Listen/StreamsView.swift`
- Delete: `apps/ios/AnywayAudio/Listen/ListenSelection.swift`,
  `apps/ios/AnywayAudioTests/ListenSelectionTests.swift`
- Create: `apps/ios/AnywayAudio/Listen/ListenPatch.swift`, `apps/ios/AnywayAudioTests/ListenPatchTests.swift`
- Test: `apps/ios/AnywayAudioTests/ListenModelTests.swift`, `FakeCoreTests.swift`,
  `RustCoreLoopbackTests.swift`, `AudioSessionTests.swift` (the `RefusingCore` and any other
  `RouteCore` conformers)

**Interfaces:**
- Consumes: the UniFFI surface (Task 6).
- Produces (Swift app types in `RouteCore.swift`, mapped field for field in `RustCore`):
  `enum Ear { case left, right }`, `struct ListenSource: Hashable, Sendable { let stream: String; let channel: UInt16 }`,
  `struct ListenPatch: Equatable, Sendable { var left, right: ListenSource? }`,
  `enum ListenTiming: Equatable, Sendable { case silent, oneEar, oneStream, sharedClock, byArrival(String) }`,
  `struct ListenEarReport { let ear: Ear; let source: ListenSource; let stats: ListenStats }`,
  `struct ListenReport { let left, right: ListenEarReport?; let timing: ListenTiming }`.
  The protocol replaces `listen(stream:channels:)` and `stats()` with
  `func setListen(_ patch: ListenPatch) throws(CoreError)`, `func listenPatch() -> ListenPatch`,
  `func listenReport() -> ListenReport?`. `ListenPatch.swift` holds only
  `mutating func set(_ ear: Ear, _ source: ListenSource?)` and `mutating func toggle(_:_:)`,
  through `CoreRules.listenSet` and `CoreRules.listenToggle`, which call the core.
- `ListenModel`: `Current` holds `patch: ListenPatch` and `starting`. `listen(_ stream:, channel:)`
  patches that channel to both L and R. This is the Streams screen's tap: an explicit
  both-ears patch, not the retired rule. `setRight(_ channel: UInt16?)` sets R to that channel
  of L's stream, and `nil` means "same as left". `setEar(_ ear: Ear, _ source: ListenSource?)`
  is for the matrix to come. `report: ListenReport?` replaces `stats`. The worker,
  `interrupt` and audio-session handling stay as they are.

- [ ] **Step 1: Write the failing tests** (Swift Testing, as the files are):

```swift
@Test func listenPatchesBothEars() async throws {   // replaces listenStartsDualMono
    // model.listen(stream, channel: 1) -> core.calls.last == "setListen L=\(id):1 R=\(id):1"
}
@Test func rightMovesWithinTheStream() async throws {   // replaces addChannelGoesStereo
    // setRight(2) -> "setListen L=\(id):1 R=\(id):2"; setRight(nil) -> R back to \(id):1
}
@Test func eachEarTakesItsOwnStream() async throws {
    // setEar(.left, A:1), setEar(.right, B:2) -> FakeCore.listenReport() has left A, right B, timing byArrival
}
@Test func anEmptyEarIsSilent() async throws {
    // setEar(.right, nil) after both -> report.right == nil, timing oneEar
}
@Test func clearingBothEarsStops() async throws { /* stopClears, via setListen(empty): session deactivated, audio [true, false] */ }
// ListenPatchTests: set/toggle through CoreRules give what the core's tests give (Task 1 cases).
```

  `FakeCore.setListen` records `"setListen L=<stream>:<ch>|— R=<stream>:<ch>|—"` (the `—` is
  literal for an empty ear). Its `listenReport` gives the existing made-up stats per ear, with
  timing `.oneStream` when both ears name one stream, `.byArrival("the streams are not timed by one clock")`
  for two, `.oneEar` for one, and `nil` when empty. Keep `holdListens` and `interrupt` as they are.

- [ ] **Step 2: Run them to verify they fail**

Run (Mac): `cd apps/ios && ./scripts/build-core.sh && ./scripts/test.sh`
Expected: FAIL to build (`setListen` missing).

- [ ] **Step 3: Implement** the types, `RustCore` mapping, `FakeCore`, `CoreRules` and
  `ListenModel` per the Interfaces block. In `ListeningView`, the "Channels" line becomes
  "L: <stream> <ch> · R: <stream> <ch>", with "silent" for an empty ear. The Right picker
  keeps its "same as left" and per-channel entries. The "Measured" section is shown once for
  `.oneStream`, and once per ear, headed "Listen L" and "Listen R", otherwise. The timing
  shows as one line: "in step by timestamp", "by arrival: <why>", and nothing for one stream
  or one ear. `StreamsView`'s speaker icon is lit when either ear plays that stream. No other
  layout changes.

- [ ] **Step 4: Run the tests to verify they pass**

Run (Mac): `cd apps/ios && ./scripts/test.sh` and `cargo test -p anyway-route-mobile --test bindings` (it type-checks the Swift when `swiftc` is present)
Expected: PASS. Then run the app with `-fake-core` in the Simulator, tap a stream, set Right
to ch 2, and see "L: Stage out 1 · R: Stage out 2" with one Measured section.

- [ ] **Step 5: Commit**

```bash
git add apps/ios/AnywayAudio/Core apps/ios/AnywayAudio/Listen apps/ios/AnywayAudioTests
git rm apps/ios/AnywayAudio/Listen/ListenSelection.swift apps/ios/AnywayAudioTests/ListenSelectionTests.swift
git commit -m "feat(ios): RouteCore speaks Listen L and R; the Listening screen shows both"
```

---

## Decided in writing this plan (for the maintainer to check)

- The Streams screen's tap ("Listen to ch N") patches N to both L and R. This is an explicit
  patch of both columns, which the retired rule did implicitly.
- A patch that fails validation changes nothing. An ear that fails to start is cleared, the
  other keeps playing, and the reason names the ear ("Listen R: ...").
- A stopped stream stays patched and plays again when it returns. It is never unpatched
  automatically.
- A stall on one stream raises both ears' offsets: in step over one fewer gap.
- Alignment by RTP timestamp requires both streams to name one PTP grandmaster and domain (or
  both to be traceable), the same rate and both `mediaclk` offsets. Everything else plays by
  arrival, and the report says so with no skew number.
- After the leader stream returns, the follower is re-paired once it has been receiving for
  2 s. This is self-healing at the cost of one counted resync.
- The CSV keeps its header and writes one line per receive.
- The Listen columns are named "L" and "R" in the core's `ListenColumn`. The words may change
  with the mockups.

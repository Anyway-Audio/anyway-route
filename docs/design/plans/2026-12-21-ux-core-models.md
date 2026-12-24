# UX core models and the page on the core: Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Put every behaviour in section 11 of the UX standard (grouped matrix, folds and focus, trace, signal tree, location, lock, Listen columns) into `anyway-route-core`. Then the routing page computes its matrix, plans and channel states through the core's WASM build, and the JS copies are deleted (TODO 11).

**Architecture:** New pure modules under `crates/anyway-route-core/src/view/`. Each takes the `view::Device` mirrors the core already has and returns plain data. A new feature `engine` (on by default) holds the AES70 face and tokio back, so the core builds for `wasm32-unknown-unknown`. `tools/anyway-route-page` (the page's one WASM module, glue still named `anyway_control_web.js`) adds the core with JSON-string exports. `page.mjs` keeps its exported function names and signatures, so its Node tests stay the oracle. Each one becomes a thin call into the core. The draw code still gets the same `sends`/`receives`/`routes` shapes, so the page draws what it draws today.

**Tech Stack:** Rust 1.95 (workspace edition 2021), serde/serde_json (already dependencies), wasm-bindgen `=0.2.130` (already in Cargo.lock), Node 22 `node --test`, `scripts/page.sh`.

**Spec:** `docs/design/ux-standard.md` (approved 2026-12-21), sections 5 to 8 and 11. Also `docs/design/routing-page-v2.md`, `docs/routing-page.md`, and TODO item 11 in `aes-coordination/notes/TODO.md` (the list of page-vs-core differences).

## Global Constraints

- MSRV 1.95, workspace edition 2021 (unchanged). No new crates beyond the ones in Cargo.lock today. `wasm-bindgen` is pinned `=0.2.130`, the version the lock file and page.sh check.
- No screen work: no new page view, no SwiftUI, no new CSS. The page draws exactly what it draws today. The only changes allowed are the five settled differences D1 to D5 (Task 10). Each changed test expectation carries a comment naming its D-number.
- Proposals the mockups settle stay easy to change. Location grouping, the JACK │ APP split and the Listen columns are `MatrixOptions` fields, off by default. Red summary cells are a `Summary::problem` field the page does not draw yet.
- Words a person reads: "Send" and "Receive". Group labels `JACK` and `APP` (`ChannelKind::word`). "No location" exactly (`location::NO_LOCATION`). "Input" and "Output" only in device-page data (port names), never in matrix, tree or trace labels.
- There are no level meters. No level field or level text exists in any type, and the input and output steps of a trace have no measurement (`Mark::NotMeasured`, words "—").
- A location comes only from the device manager's DeviceRole (OcaDeviceManager property 3.6, `GetDeviceRole` method 3.7). An unread, refused or blank one is "No location". This plan reads DeviceRole but never sets it; serving it in Control is another plan.
- Names from the network are untrusted text: any length, any script, possibly empty. The core never parses them for meaning; the page puts them in the DOM only as text.
- Core order everywhere: `view::name_order`, then id. Blank test: `view::is_blank` (JavaScript `trim` whitespace, U+FEFF included).
- Every new `.rs`/`.mjs` file starts with `// SPDX-License-Identifier: AGPL-3.0-or-later` and `// Copyright (C) 2026 Chase Fiore`.
- From Task 9 on, any change to `page/`, `tools/anyway-route-page/` or `crates/anyway-route-core/` needs `scripts/page.sh --embed` before commit, and `scripts/page.sh --check` must pass (CI's page job).
- Examples and fixtures use only generic names: Stagebox A, Console, Laptop, FOH Booth, Stage, House. No real hostnames, addresses or device names. Addresses are from 192.0.2.0/24.
- Work on one branch, `feat/ux-core-models`, cut from main after the UX standard merges. It goes out as one PR at the end ("fewer, bigger PRs"). Each commit message ends with the session's attribution lines.

## Review Focus

1. **An engine the page or phone cannot reach.** Its receives and sends must read "unknown", never playing and never red. A trace or tree through it marks the unknown step `Unknown`, and a problem after it is still the first red step. Pinned in Task 6 (`an_unreachable_engine_is_unknown_never_red`) and Task 7 (`an_unreachable_receiver_is_no_problem_in_problems_only`).
2. **Two streams with one name.** An engine finds a stream by name and may play either. Trace and tree must follow the same stream the matrix draws the route on (first by destination) and carry its "cannot tell which" reason. Pinned in Task 6 (`a_trace_follows_the_stream_the_matrix_draws_for_a_shared_name`).
3. **Odd DeviceRole text.** Whitespace only, only slashes, `A//B`, leading or trailing slashes, punctuation-only levels such as `—`, control characters, one very long level. Each must give a sound location: blank ones are "No location", empty levels are dropped, and a punctuation-only level never near-matches another. Pinned in Task 3 (`odd_role_text_gives_a_sound_location`, `a_punctuation_only_level_matches_nothing`).
4. **An engine that receives its own send (loopback, or the phone listening to its own send).** The trace has one line per receive, no repeat and no endless walk. In "from here" the device's own send appears once, below. Pinned in Task 6 (`an_engine_receiving_its_own_send_traces_once`) and Task 7 (`from_here_shows_a_loopback_send_once`).
5. **A route on an output or input that a virtual card no longer has** (an admin lowered the count). The engine keeps the route, missing. Trace and tree must show that step as a problem in words, not drop it. Pinned in Task 6 (`a_route_on_an_output_taken_away_is_a_problem_in_the_trace`).

---

## File structure

| File | Responsibility |
|---|---|
| `crates/anyway-route-core/Cargo.toml` | feature `engine` (default): tokio and anyway-control-net become optional |
| `crates/anyway-route-core/src/lib.rs` | `#[cfg(feature = "engine")] pub mod control;` |
| `crates/anyway-route-core/src/core.rs` | `ENGINE_CAPS` moves here from `control/host.rs` (re-exported there) |
| `crates/anyway-route-core/src/view.rs` | `Device` gains `role` and `counter_reads`; `Sub` gains fields; `Call::SetMap` gains `kept`; `orphan_ids`; `map_key` pub; `js_space` pub(crate) |
| `crates/anyway-route-core/src/view/fixtures.rs` | test fixtures shared by all view tests (moved from `view/tests.rs`) |
| `crates/anyway-route-core/src/view/status.rs` (+ `status/tests.rs`) | counter reads, rises, the dropout rule, a subscription's state in words, send words |
| `crates/anyway-route-core/src/view/location.rs` (+ `location/tests.rs`) | path parsing, order, suggestions, near-duplicates, "No location" |
| `crates/anyway-route-core/src/view/matrix.rs` (+ `matrix/tests.rs`) | the grouped matrix: rows, columns, routes, channel kind, Listen columns |
| `crates/anyway-route-core/src/view/fold.rs` (+ `fold/tests.rs`) | rows and columns as drawn under folds, summary cells, focus |
| `crates/anyway-route-core/src/view/trace.rs` (+ `trace/tests.rs`) | trace up and down from a channel; steps, marks |
| `crates/anyway-route-core/src/view/tree.rs` (+ `tree/tests.rs`) | the signal tree, problems only, from here |
| `crates/anyway-route-core/src/view/lock.rs` (+ `lock/tests.rs`) | what a tap means, Locked or Unlocked |
| `crates/anyway-route-mobile/src/control.rs` | reads DeviceRole into `Device::role` |
| `tools/anyway-route-page/Cargo.toml`, `src/lib.rs` | adds the core (no default features), wasm-bindgen, serde_json |
| `tools/anyway-route-page/src/peer.rs` | the page's peer snapshot (JSON) → `view::Device` |
| `tools/anyway-route-page/src/route.rs` | the JS exports (JSON strings in and out) |
| `tools/anyway-route-cli/src/page.rs` | `page-inputs.txt` also records the core's and the page crate's sources |
| `page/page.mjs` | thin wrappers over the core; JS copies deleted; `useCore`; `peerSnapshot`; DeviceRole read |
| `page/tests/core.mjs` | loads the built WASM for Node tests |
| `page/tests/*.test.mjs` | import `./core.mjs`; expectations changed only for D1 to D5 |
| `docs/routing-page.md`, `CHANGELOG.md` | say the page runs on the core; the settled differences |

---

### Task 1: The core builds for the browser

**Files:**
- Modify: `crates/anyway-route-core/Cargo.toml`, `src/lib.rs`, `src/core.rs:613`, `src/control/host.rs:45`, `src/control/mod.rs:26`
- Modify: `.github/workflows/ci.yml` (whichever workflow holds the `page` job: add one step)

**Interfaces:**
- Produces: feature `engine` (in `default`). `anyway_route_core::core::ENGINE_CAPS: u32` (moved; `control::ENGINE_CAPS` still re-exports it). With `--no-default-features` the crate has every module except `control`.

- [ ] **Step 1: See it fail.** Run `cargo check -p anyway-route-core --no-default-features --target wasm32-unknown-unknown --locked`. Expected: FAIL in `mio` ("This wasm target is unsupported by mio") and `getrandom` (through tokio-tungstenite ← anyway-control-net).
- [ ] **Step 2: Gate the face.** `[features] default = ["engine"]` and `engine = ["dep:tokio", "dep:anyway-control-net"]`; mark those two dependencies `optional = true`. Gate `pub mod control;` with `#[cfg(feature = "engine")]`. Move `ENGINE_CAPS` (its doc comment too) into `core.rs` and have `control/host.rs` `pub use crate::core::ENGINE_CAPS`. If a further dependency fails on wasm32, gate the module that uses it behind `engine` the same way. Never gate `view` or anything `view` uses. Update the lib.rs doc to name the feature.
- [ ] **Step 3: Verify.** Run `cargo check -p anyway-route-core --no-default-features --target wasm32-unknown-unknown --locked`. Expected: PASS. Run `cargo test -p anyway-route-core --locked` and `cargo check --workspace --locked`. Expected: PASS, test counts unchanged.
- [ ] **Step 4: Guard it in CI.** In the page job, before `scripts/page.sh --check`, add a step `cargo check -p anyway-route-core --no-default-features --target wasm32-unknown-unknown --locked`.
- [ ] **Step 5: Commit** `feat(core): feature engine; the core builds for wasm32 without it`.

---

### Task 2: A channel's live state in the core

Ports the page's `counterRises`, `windowRises`, `DROPOUT_RULE`, `takeCounters`' window, `playerStatus`, `dropoutStatus`, `FINE_WORDS`, `SEND_WORDS`, `ENDPOINT_WORDS`, `formatHeard` and `orphanIds` (page.mjs 687-720, 735-740, 1414-1540, 2101-2106, 3374-3392). Their words stay exactly as they are.

**Files:**
- Create: `crates/anyway-route-core/src/view/fixtures.rs` (`#[cfg(test)]`; holds `port`, `out`, `out_named`, `inp`, `ports`, `stereo`, `sub`, `sub_in_set`, `send`, `engine`, `with`, `with_ports`, `state`, `seen` moved from `view/tests.rs`, all `pub(crate)`)
- Create: `crates/anyway-route-core/src/view/status.rs`, `status/tests.rs`
- Modify: `crates/anyway-route-core/src/view.rs` (`Device`, `Sub`, `Call::SetMap`, `orphan_ids`, `map_key`, `js_space`; `pub mod status;`, `#[cfg(test)] mod fixtures;`), `view/tests.rs` (`use super::fixtures::*;`), and every `Call::SetMap` construction or match in the workspace (mobile included)

**Interfaces:**
- Produces, in `view`:
  - `Device.counter_reads: Vec<status::CounterRead>`, oldest first (the reader keeps it with `status::take_read`)
  - `Sub` gains `set_id: u16`, `label: String`, `adaptation: Vec<u8>`, `second: Option<Second>`, with `pub struct Second { pub id: u32, pub destination: String }`. These are the page's `subscriptionsOf` fields: `redundant` is `set_id != 0`.
  - `Call::SetMap { id: u32, map: Vec<(u16, OcaPortID)>, kept: Vec<(u16, OcaPortID)> }`. `kept` holds the entries on ports the card no longer has, left out of `map` (the page's `kept`, read by `planShown`).
  - `pub fn orphan_ids(d: &Device) -> Vec<u32>`, `pub fn map_key(map: &[(u16, OcaPortID)]) -> Vec<(u16, u8, u16)>` (now pub), `pub(crate) fn js_space(c: char) -> bool`
- Produces, in `view::status`:
  - `pub const DROPOUT_RESYNCS: u64 = 1; pub const DROPOUT_GAPS: u64 = 10; pub const DROPOUT_LOST_OR_LATE: u64 = 10; pub const DROPOUT_WINDOW_MS: u64 = 60_000; pub const CLOCK_POLL_MS: u64 = 2_000;`
  - `pub struct CounterEntry { pub id: u32, pub lost: u64, pub late: u64, pub gaps: u64, pub resyncs: u64 }`
  - `pub struct CounterRead { pub at_ms: u64, pub entries: Vec<CounterEntry> }`
  - `pub struct Counts { pub resyncs: u64, pub lost: u64, pub late: u64, pub gaps: u64, pub ms: u64 }` and `Counts::lost_or_late(&self) -> u64`
  - `pub struct Rise { pub last: Counts, pub minute: Option<Counts>, pub dropping: bool }`
  - `pub fn counter_rises(before: &[CounterEntry], after: &[CounterEntry], ms: u64) -> BTreeMap<u32, Counts>`
  - `pub fn window_rises(reads: &[CounterRead]) -> BTreeMap<u32, Counts>`
  - `pub fn meets_dropout_rule(c: &Counts) -> bool`
  - `pub fn take_read(reads: &mut Vec<CounterRead>, read: CounterRead)` (pushes, then keeps the newest read at or before `at_ms - DROPOUT_WINDOW_MS` and every later one)
  - `pub fn rises(reads: &[CounterRead]) -> BTreeMap<u32, Rise>` (empty with fewer than two reads)
  - `#[derive(Serialize)] #[serde(rename_all = "lowercase")] pub enum StatusKind { Playing, Dropouts, NoSound, Silent, Off, Unknown }`, serialized as `"playing"`, `"dropouts"`, `"nosound"`, `"silent"`, `"off"`, `"unknown"`. `StatusKind::is_problem(self) -> bool` is true for Dropouts and NoSound. `StatusKind::severity(self) -> u8` ranks NoSound 5, Dropouts 4, Unknown 3, Off 2, Silent 1, Playing 0.
  - `#[derive(Clone, Debug, PartialEq, Serialize)] pub struct Status { pub kind: StatusKind, pub words: String, pub reason: String }`
  - `pub fn player_status(d: &Device, sub: Option<&Sub>) -> Status` (the page's `playerStatus`, with the rise from `rises(&d.counter_reads)`)
  - `pub fn sub_status(d: &Device, sub: &Sub) -> Status`: `player_status` when on; when off, `{Off, "Off", "turned off"}` if reachable, else `{Unknown, "Off", "turned off"}`. This is buildView's rule.
  - `pub fn send_text(fine: u8) -> String` (`SEND_WORDS`, else `"state {n}"`), `pub fn format_heard(ms: u64) -> String` (`formatHeard`)

- [ ] **Step 1: Move the fixtures** into `view/fixtures.rs` and have `view/tests.rs` use them. Run `cargo test -p anyway-route-core view::`. Expected: PASS, same count.
- [ ] **Step 2: Write the failing tests** in `status/tests.rs`. Port every case of view.test.mjs's "the counts that rose…", "the window's rises add up…", "with dropouts…", "a route whose stream has dropouts says so…", "the count beside it is the last minute's…", "a subscription's state says playing only while the engine says it receives", "a subscription the page cannot reach is unknown, never playing" and "without the extension, the standard state decides, and only Running plays". Use the same fixture numbers and expect the same `kind`, `words` and `reason` strings. Add:

```rust
#[test]
fn counts_that_fell_are_no_rise() {
    let a = [CounterEntry { id: 7, lost: 5, late: 0, gaps: 0, resyncs: 0 }];
    let b = [CounterEntry { id: 7, lost: 1, late: 0, gaps: 0, resyncs: 0 }];
    assert!(counter_rises(&a, &b, 2_000).is_empty());
}

#[test]
fn lost_and_late_are_kept_apart_and_judged_together() {
    let a = [CounterEntry { id: 7, lost: 0, late: 0, gaps: 0, resyncs: 0 }];
    let b = [CounterEntry { id: 7, lost: 6, late: 4, gaps: 0, resyncs: 0 }];
    let r = &counter_rises(&a, &b, 2_000)[&7];
    assert_eq!((r.lost, r.late, r.lost_or_late()), (6, 4, 10));
    assert!(meets_dropout_rule(r));
}

#[test]
fn the_window_keeps_one_read_at_or_before_its_start() {
    let mut reads = Vec::new();
    for at_ms in [0, 2_000, 61_000, 63_000] {
        take_read(&mut reads, CounterRead { at_ms, entries: vec![] });
    }
    assert_eq!(reads.iter().map(|r| r.at_ms).collect::<Vec<_>>(), [2_000, 61_000, 63_000]);
}

#[test]
fn an_orphan_is_a_subscription_on_no_output() {
    let d = with(engine("a", "Console"), vec![sub(3, "Stagebox A", vec![]), sub(4, "Laptop", stereo())]);
    assert_eq!(orphan_ids(&d), [3]);
}
```

- [ ] **Step 3: Run** `cargo test -p anyway-route-core view::status`. Expected: FAIL (module `status` not found).
- [ ] **Step 4: Implement** `status.rs` and the `view.rs` changes listed above. `subscriptions_of` fills the new `Sub` fields as page.mjs `subscriptionsOf` does: the first path of a redundant set only, and `second` from the set's later path. `route_plan` fills `kept` where the page's `setMap` does.
- [ ] **Step 5: Run** `cargo test -p anyway-route-core` and `cargo test -p anyway-route-mobile --locked`. Expected: PASS.
- [ ] **Step 6: Commit** `feat(core): a channel's live state (rises, dropout rule, words) in view::status`.

---

### Task 3: Location

**Files:**
- Create: `crates/anyway-route-core/src/view/location.rs`, `location/tests.rs`
- Modify: `crates/anyway-route-core/src/view.rs` (`Device.role`; `pub mod location;`), `crates/anyway-route-mobile/src/control.rs` (`Part::Manager` read), its tests

**Interfaces:**
- Produces:
  - `Device.role: Option<String>`: the DeviceRole as read. `None` means not read, refused or not served.
  - `pub const NO_LOCATION: &str = "No location";`
  - `#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)] pub struct Location(pub Vec<String>)` with:
    - `Location::parse(text: &str) -> Location`: split on `'/'`, trim each level of `js_space` at both ends, drop empty levels
    - `is_none(&self) -> bool`
    - `text(&self) -> String`: levels joined by `" / "`, `""` when none
    - `shown(&self) -> String`: `text()`, or `NO_LOCATION` when none
    - `key(&self) -> String`: `"l:" + text()`. A level cannot hold `'/'`, so the key is unique.
    - `of(d: &Device) -> Location`: parses `role`; `None` gives the empty location
  - `pub fn location_order(a: &Location, b: &Location) -> Ordering`: none last; otherwise level by level with `name_order`, a shorter prefix first
  - `pub fn normal(level: &str) -> String`: only `char::is_alphanumeric` characters, each `to_lowercase`d
  - `pub fn in_use(devices: &[Device]) -> Vec<Location>`: distinct, non-empty, in `location_order`
  - `pub fn suggestions(in_use: &[Location], typed: &str) -> Vec<String>`
  - `pub fn near_duplicate(in_use: &[Location], new: &Location) -> Option<Location>`

Rules the tests fix. `suggestions` treats the text before the last `'/'` as finished levels and the text after it as the level being typed. Each finished level is matched to an in-use level at that depth under the parent matched so far: an exact match first, else a match by `normal()`. Typing `"FOH B"` suggests `"FOH Booth"`. Typing `"foh booth / "` suggests `"FOH Booth / Rack A"` and `"FOH Booth / Rack B"`. The suggestions are the in-use levels at the next depth whose `normal()` starts with the typed level's `normal()`, each given as a full path in the in-use spelling, distinct, in `name_order`. An unmatched finished level gives no suggestions. `near_duplicate` resolves level by level under the resolved parent: an exact match keeps the level; else a candidate whose non-empty `normal()` equals the level's takes its spelling (the first in `name_order`); else the level stays as typed and the levels below it are not matched. It returns `Some` only when the result differs from `new`.

- [ ] **Step 1: Write the failing tests:**

```rust
fn paths(v: &[&str]) -> Vec<Location> { v.iter().map(|t| Location::parse(t)).collect() }

#[test]
fn a_path_is_levels_by_slash_shown_with_spaced_slashes() {
    let l = Location::parse("  FOH Booth/Rack B ");
    assert_eq!(l.0, ["FOH Booth", "Rack B"]);
    assert_eq!(l.text(), "FOH Booth / Rack B");
}

#[test]
fn odd_role_text_gives_a_sound_location() {
    for t in ["", "   ", "/", "///", " / / ", "\u{feff}"] {
        assert!(Location::parse(t).is_none(), "{t:?}");
        assert_eq!(Location::parse(t).shown(), "No location");
    }
    assert_eq!(Location::parse("/Stage//Left/").0, ["Stage", "Left"]);
    assert_eq!(Location::parse("Stage\u{7}").0, ["Stage\u{7}"]); // kept as text
    let long = "x".repeat(10_000);
    assert_eq!(Location::parse(&long).0, [long.clone()]);
}

#[test]
fn no_location_is_last_and_levels_order_one_by_one() {
    let mut v = paths(&["Stage", "", "FOH Booth / Rack B", "FOH Booth", "foh booth / Rack A"]);
    v.sort_by(location_order);
    let shown: Vec<_> = v.iter().map(Location::shown).collect();
    assert_eq!(shown, ["FOH Booth", "FOH Booth / Rack B", "foh booth / Rack A", "Stage", "No location"]);
}

#[test]
fn suggestions_come_level_by_level_in_the_spelling_in_use() {
    let u = paths(&["FOH Booth / Rack A", "FOH Booth / Rack B", "Stage"]);
    assert_eq!(suggestions(&u, ""), ["FOH Booth", "Stage"]);
    assert_eq!(suggestions(&u, "foh b"), ["FOH Booth"]);
    assert_eq!(suggestions(&u, "fohbooth / r"), ["FOH Booth / Rack A", "FOH Booth / Rack B"]);
    assert!(suggestions(&u, "House / ").is_empty());
}

#[test]
fn a_near_duplicate_asks_for_the_spelling_in_use() {
    let u = paths(&["FOH Booth / Rack B"]);
    assert_eq!(near_duplicate(&u, &Location::parse("FohBooth")), Some(Location::parse("FOH Booth")));
    assert_eq!(near_duplicate(&u, &Location::parse("foh-booth / RACK b")), Some(Location::parse("FOH Booth / Rack B")));
    assert_eq!(near_duplicate(&u, &Location::parse("FOH Booth / Rack C")), None);
    assert_eq!(near_duplicate(&u, &Location::parse("FOH Booth / Rack B")), None);
}

#[test]
fn a_punctuation_only_level_matches_nothing() {
    let u = paths(&["—", "Stage"]);
    assert_eq!(near_duplicate(&u, &Location::parse("-")), None);
    assert_eq!(near_duplicate(&u, &Location::parse("...")), None);
}

#[test]
fn a_device_with_no_role_read_has_no_location() {
    let mut d = engine("a", "Console");
    assert!(Location::of(&d).is_none());
    d.role = Some("Stage".into());
    assert_eq!(Location::of(&d).text(), "Stage");
}
```

- [ ] **Step 2: Run** `cargo test -p anyway-route-core view::location`. Expected: FAIL (module not found).
- [ ] **Step 3: Implement** `location.rs` and `Device.role`.
- [ ] **Step 4: The phone reads it.** In `control.rs` `read_parts`, `Part::Manager` also calls `oca_device_manager::get_device_role(1)` through `soft`. A refusal gives `None`; an answer gives `Some(text)`. `Read::apply` sets `d.role`. The device manager's PropertyChanged already triggers `Part::Manager`, so a change of property 3.6 is read again. Add a test beside the existing `Read` tests: a `Read` with `role: Some(Some("Stage"))` applied gives `d.role == Some("Stage")`, and `role: Some(None)` gives `None`.
- [ ] **Step 5: Run** `cargo test -p anyway-route-core view::location` and `cargo test -p anyway-route-mobile --locked`. Expected: PASS.
- [ ] **Step 6: Commit** `feat(core): locations from DeviceRole: paths, order, suggestions, near-duplicates`.

---

### Task 4: The grouped matrix

Ports buildView's rows, columns and routes (page.mjs 1623-1806 and `foundDevices` 1919-1955) into the core. It groups them by location and channel kind when asked, and adds the phone's Listen columns. With `MatrixOptions::default()` the result is exactly today's page view, with the core's names and order (D1, D2, D3: see Task 10).

**Files:**
- Create: `crates/anyway-route-core/src/view/matrix.rs`, `matrix/tests.rs`
- Modify: `crates/anyway-route-core/src/view.rs` (`pub mod matrix;`)

**Interfaces:**
- Consumes: `status::{Status, StatusKind, sub_status, send_text}`, `location::Location`, `view::{routing, engines, subscriptions_of, sends_of, ports_of, orphan_ids, display_name, name_order, address_host, Port}`.
- Produces (all `#[derive(Clone, Debug, PartialEq, Serialize)] #[serde(rename_all = "camelCase")]`; option types also `Deserialize, Default`):
  - `pub enum ChannelKind { Jack, App }`, `ChannelKind::word(self) -> &'static str` (`"JACK"`/`"APP"`), `pub fn channel_kind(d: &Device) -> Option<ChannelKind>`: `None` until `info` is read; `App` when caps bit `caps::SETTABLE_PORTS` is set; else `Jack`
  - `pub enum Side { Left, Right }`
  - `pub struct ListenFeed { pub name: String, pub destination: String, pub channel: u16, pub status: Status }`
  - `pub struct ListenColumns { pub left: Option<ListenFeed>, pub right: Option<ListenFeed> }`
  - `pub struct MatrixOptions { pub by_location: bool, pub split_kind: bool, pub listen: Option<ListenColumns> }`
  - Keys (the page's key formats, so the folds the page has stored stay valid): `pub fn group_key(name: &str, destination: &str) -> String` = `"{name}\u{0}{destination}"`; `pub fn row_key(name, destination, ch: u16) -> String` = `"s\u{1}{group_key}\u{1}{ch}"`; `pub fn col_key(device: &str, index: u16) -> String` = `"o\u{1}{device}\u{1}{index}"`; `pub const LISTEN_DEVICE: &str = "\u{2}listen";` (Listen columns are `col_key(LISTEN_DEVICE, 1 | 2)`); `pub const NOT_SEEN_DEVICE: &str = "\u{2}missing";`; a host device's key is `"\u{2}host\u{1}{host}"`
  - `pub enum RowKind { Engine, Host, None }` (serialized `"engine"`, `"host"`, `"none"`)
  - `pub struct RowChannel { pub key: String, pub n: u16, pub label: String, pub name: String, pub destination: String }`
  - `pub struct SendGroup { pub key: String, pub name: String, pub destination: String, pub detail: String, pub title: String, pub missing: bool, pub shared: bool, pub sending: Option<bool>, pub channels: Vec<RowChannel> }`
  - `pub struct SendDevice { pub key: String, pub name: String, pub kind: RowKind, pub dante: bool, pub ready: Option<bool>, pub note: String, pub note_title: String, pub groups: Vec<SendGroup> }`
  - `pub struct SendLocation { pub key: String, pub location: Location, pub name: String, pub devices: Vec<SendDevice> }`
  - `pub enum BlockKind { Outputs, Jack, App, Listen }` (block names `"Out"`, `"JACK"`, `"APP"`, `"Listen"`)
  - `pub enum ColTarget { Output { device: String, index: u16 }, Listen { side: Side } }`
  - `pub struct ColChannel { pub key: String, pub n: u16, pub label: String, pub target: ColTarget }`
  - `pub struct ColBlock { pub key: String, pub kind: BlockKind, pub name: String, pub channels: Vec<ColChannel> }` (key `"{device}\u{1}outputs"`, or `"{device}\u{1}listen"`)
  - `pub struct ReceiveDevice { pub key: String, pub name: String, pub reachable: bool, pub ready: bool, pub orphans: Vec<u32>, pub notes: Vec<String>, pub inputs: Vec<Port>, pub blocks: Vec<ColBlock> }`
  - `pub struct ReceiveLocation { pub key: String, pub location: Location, pub name: String, pub devices: Vec<ReceiveDevice> }`
  - `pub struct Matrix { pub by_location: bool, pub sends: Vec<SendLocation>, pub receives: Vec<ReceiveLocation>, pub routes: BTreeMap<String, BTreeMap<String, Status>> }` (row key → column key → the route's state) and `Matrix::route(&self, row: &str, col: &str) -> Option<&Status>`
  - `pub fn matrix(devices: &[Device], o: &MatrixOptions) -> Matrix`

Rules the tests fix:
- Without `by_location`, `sends` and `receives` each hold one location with key `"l:"`, name `""` and an empty location.
- With `by_location`, locations follow `location_order`, "No location" last. A host device takes the location of the AES70 device in `devices` whose `address_host(id)` is its host. Dante devices and "Not seen" have no location.
- Within a location the device order is: engines (by `name_order` of the shown name, then id), then hosts (by name), then "Not seen".
- Names: an engine's is `display_name(shown_name())`; a host's is `display_name` of its found name, else the host; a stream group's is `display_name(name)`.
- `split_kind` names an engine's block `JACK` or `APP` by `channel_kind`, and `"Out"` while the kind is `None`.
- `listen: Some(_)` adds, before every other column, a location with key `"l:\u{2}listen"`, name `""` and one device `LISTEN_DEVICE` named `"Listen"`. That device has one `Listen` block with channels `L` (n 1) and `R` (n 2). Each feed is routed from `row_key(name, destination, channel)` with its own `status`; a feed's stream that no row shows is added as a group under "Not seen".
- The words in `detail`, `title`, `note`, `note_title`, `notes` and each route's `reason` (the "one of N streams named …" and "another stream carries its name" suffixes included) are buildView's words, unchanged.

- [ ] **Step 1: Write the failing tests.** Port every buildView case of view.test.mjs ("the Send rows…", "the Receive columns…", "a route for each channel…", "of two streams of one name…", "a stream whose name another carries…", "an engine the page has lost keeps its routes…", "a turned-off subscription's routes are drawn off…", "a stream played on more channels…", "an engine not read yet…", "a device whose model is not the engine's is no receive", "a stream whose name holds the characters the page's keys are made with…", "subscriptions that play on no output are counted…") with `MatrixOptions::default()`, and assert the same keys, names, notes and route kinds. Then add:

```rust
fn located(mut d: Device, role: &str) -> Device { d.role = Some(role.into()); d }
fn names_of(m: &Matrix) -> Vec<(String, Vec<String>)> {
    m.receives.iter().map(|l| (l.name.clone(), l.devices.iter().map(|d| d.name.clone()).collect())).collect()
}

#[test]
fn by_location_groups_devices_no_location_last() {
    let ds = [located(engine("c", "Console"), "FOH Booth"), engine("l", "Laptop"), located(engine("s", "Stagebox A"), "Stage")];
    let m = matrix(&ds, &MatrixOptions { by_location: true, ..Default::default() });
    assert_eq!(names_of(&m), [
        ("FOH Booth".into(), vec!["Console".into()]),
        ("Stage".into(), vec!["Stagebox A".into()]),
        ("No location".into(), vec!["Laptop".into()]),
    ]);
}

#[test]
fn without_by_location_there_is_one_unnamed_group() {
    let ds = [located(engine("c", "Console"), "FOH Booth"), engine("l", "Laptop")];
    let m = matrix(&ds, &MatrixOptions::default());
    assert_eq!(names_of(&m), [("".into(), vec!["Console".into(), "Laptop".into()])]);
}

#[test]
fn split_kind_names_a_virtual_card_app_and_a_sound_device_jack() {
    // `card(d, settable)` sets info.caps with or without bit caps::SETTABLE_PORTS.
    let ds = [card(engine("c", "Console"), false), card(engine("l", "Laptop"), true), engine("s", "Stagebox A")];
    let m = matrix(&ds, &MatrixOptions { split_kind: true, ..Default::default() });
    let blocks: Vec<_> = m.receives[0].devices.iter().map(|d| d.blocks[0].name.clone()).collect();
    assert_eq!(blocks, ["JACK", "APP", "Out"]); // Stagebox A's info not read yet
}

#[test]
fn listen_columns_come_first_and_carry_the_phones_own_state() {
    let ds = [stagebox_sending()]; // send 1, 2 ch, send state destination 239.0.0.1:5004
    let playing = Status { kind: StatusKind::Playing, words: "Playing".into(), reason: "Stagebox A".into() };
    let feed = ListenFeed { name: "Stagebox A".into(), destination: "239.0.0.1:5004".into(), channel: 2, status: playing.clone() };
    let o = MatrixOptions { listen: Some(ListenColumns { left: Some(feed), right: None }), ..Default::default() };
    let m = matrix(&ds, &o);
    let first = &m.receives[0].devices[0];
    assert_eq!((first.key.as_str(), first.blocks[0].channels.len()), (LISTEN_DEVICE, 2));
    let row = row_key("Stagebox A", "239.0.0.1:5004", 2);
    assert_eq!(m.route(&row, &col_key(LISTEN_DEVICE, 1)), Some(&playing));
    assert_eq!(m.route(&row, &col_key(LISTEN_DEVICE, 2)), None);
}

#[test]
fn a_host_device_takes_the_location_its_aes70_device_reports() {
    // An engine sees a stream from 192.0.2.20; the AES70 device 192.0.2.20:65000 reports "Stage".
    let ds = [seeing(engine("c", "Console"), "Stagebox A", "192.0.2.20"), located(aes70("192.0.2.20:65000", "Stagebox A"), "Stage")];
    let m = matrix(&ds, &MatrixOptions { by_location: true, ..Default::default() });
    let stage = m.sends.iter().find(|l| l.name == "Stage").expect("Stage");
    assert_eq!(stage.devices[0].kind, RowKind::Host);
}
```

Add `card`, `stagebox_sending`, `seeing` and `aes70` to `view/fixtures.rs`. A send is a row only with a destination, so a sending fixture always has a send state that carries one.
- [ ] **Step 2: Run** `cargo test -p anyway-route-core view::matrix`. Expected: FAIL (module not found).
- [ ] **Step 3: Implement `matrix`.** Build on `routing(&engines(devices))` for the streams and routes. Do not compute them a second time.
- [ ] **Step 4: Run** `cargo test -p anyway-route-core view::`. Expected: PASS.
- [ ] **Step 5: Commit** `feat(core): the grouped matrix (location, device, send; JACK and APP; Listen)`.

---

### Task 5: Folds, summary cells and focus

Ports the page's draw-side `rowsOf`, `columnsOf` and `anyRoute` (page.mjs 4161-4206) and adds the location level, problem summaries and focus.

**Files:**
- Create: `crates/anyway-route-core/src/view/fold.rs`, `fold/tests.rs`
- Modify: `crates/anyway-route-core/src/view.rs` (`pub mod fold;`)

**Interfaces:**
- Consumes: `matrix::{Matrix, ...}` (Task 4).
- Produces (`Serialize`, camelCase; enums `#[serde(tag = "type", rename_all = "camelCase")]`):
  - Fold keys: rows `"r:{device}"`, `"r:{device}\u{1}{group key}"`, `"r:{location key}"`; columns `"c:{device}"`, `"c:{location key}"`; the column of an engine with no channels is `"e:{device}"`
  - `pub enum DrawnRow { Location { key: String, name: String, fold: Option<Vec<String>> }, Device { key: String, device: String, name: String, note: String, note_title: String, fold: Option<Vec<String>> }, Group { key: String, device: String, group: String, fold: Option<Vec<String>> }, Channel { key: String, device: String, group: String } }` (`fold`: the channel keys a folded header stands for)
  - `pub enum DrawnColumn { Location { key: String, name: String, fold: Vec<String> }, Empty { key: String, device: String }, Folded { key: String, device: String, fold: Vec<String> }, Channel { key: String, device: String, block: String } }`
  - `pub fn drawn_rows(m: &Matrix, folds: &BTreeSet<String>) -> Vec<DrawnRow>`
  - `pub fn drawn_columns(m: &Matrix, folds: &BTreeSet<String>) -> Vec<DrawnColumn>`
  - `#[derive(Serialize)] pub struct Summary { pub on: bool, pub problem: bool }`, and `pub fn summary(m: &Matrix, rows: &[String], cols: &[String]) -> Summary`: `on` if any route between them; `problem` if any of those routes `kind.is_problem()`
  - `pub fn focus(m: &Matrix, device: &str) -> Matrix`: keeps the device's own send groups and receive columns, the send groups routed to its columns, and the receive columns its groups are routed to. Devices and locations left empty are dropped; routes are kept only between rows and columns still there.

Rules: location rows and columns appear only when `m.by_location`. A device row with a note has `fold: None` and no rows under it, as today. An unfolded location has no column of its own (its header is a screen's), and a folded one is one `DrawnColumn::Location`.

- [ ] **Step 1: Write the failing tests:**

```rust
#[test]
fn unfolded_rows_are_device_group_channel_as_the_page_draws_them() {
    let m = matrix(&two_engines_one_route(), &MatrixOptions::default());
    let kinds: Vec<_> = drawn_rows(&m, &BTreeSet::new()).iter().map(|r| match r {
        DrawnRow::Device { .. } => "device", DrawnRow::Group { .. } => "group",
        DrawnRow::Channel { .. } => "channel", DrawnRow::Location { .. } => "location" }).collect();
    assert_eq!(kinds, ["device", "group", "channel", "channel", "device", "group", "channel", "channel"]);
}

#[test]
fn a_folded_device_is_one_row_standing_for_all_its_channels() {
    let m = matrix(&two_engines_one_route(), &MatrixOptions::default());
    let folds = BTreeSet::from(["r:s".to_string()]);
    let rows = drawn_rows(&m, &folds);
    let at = rows.iter().position(|r| matches!(r, DrawnRow::Device { device, .. } if device == "s")).unwrap();
    let DrawnRow::Device { fold: Some(f), .. } = &rows[at] else { panic!("{rows:?}") };
    assert_eq!(f.len(), 2);
    assert!(rows.get(at + 1).map_or(true, |r| matches!(r, DrawnRow::Device { .. })));
}

#[test]
fn a_summary_says_on_and_red_when_a_route_inside_is_a_problem() {
    let m = matrix(&one_route_without_sound(), &MatrixOptions::default());
    let rows: Vec<String> = m.routes.keys().cloned().collect();
    let cols: Vec<String> = m.routes.values().flat_map(|c| c.keys().cloned()).collect();
    assert_eq!(summary(&m, &rows, &cols), Summary { on: true, problem: true });
    assert_eq!(summary(&m, &rows, &[]), Summary { on: false, problem: false });
}

#[test]
fn location_headers_only_when_grouped_by_location_and_folded_columns_by_location() {
    let ds = located_console_and_stagebox(); // Console at "FOH Booth", Stagebox A at "Stage"
    let flat = matrix(&ds, &MatrixOptions::default());
    assert!(!drawn_rows(&flat, &BTreeSet::new()).iter().any(|r| matches!(r, DrawnRow::Location { .. })));
    let m = matrix(&ds, &MatrixOptions { by_location: true, ..Default::default() });
    let folds = BTreeSet::from(["c:l:FOH Booth".to_string()]);
    assert!(drawn_columns(&m, &folds).iter().any(|c| matches!(c, DrawnColumn::Location { name, .. } if name == "FOH Booth")));
}

#[test]
fn focus_keeps_a_device_and_what_it_is_connected_to_one_step_away() {
    // Stagebox A → Console; Laptop → nothing; Console → House amp.
    let m = matrix(&chain(), &MatrixOptions::default());
    let f = focus(&m, "c");
    let rows: Vec<_> = f.sends[0].devices.iter().map(|d| d.name.as_str()).collect();
    let cols: Vec<_> = f.receives[0].devices.iter().map(|d| d.name.as_str()).collect();
    assert_eq!(rows, ["Console", "Stagebox A"]);
    assert_eq!(cols, ["Console", "House amp"]);
}
```

Add the fixtures to `view/fixtures.rs`. `two_engines_one_route`: Console (`c`) and Stagebox A (`s`) each send 2 channels, and Console plays Stagebox A. `one_route_without_sound`. `located_console_and_stagebox`. `chain`.
- [ ] **Step 2: Run** `cargo test -p anyway-route-core view::fold`. Expected: FAIL.
- [ ] **Step 3: Implement** `fold.rs`.
- [ ] **Step 4: Run** `cargo test -p anyway-route-core view::`. Expected: PASS.
- [ ] **Step 5: Commit** `feat(core): folds, summary cells (on, problem) and focus on a device`.

---

### Task 6: Trace

**Files:**
- Create: `crates/anyway-route-core/src/view/trace.rs`, `trace/tests.rs`
- Modify: `crates/anyway-route-core/src/view.rs` (`pub mod trace;`)

**Interfaces:**
- Consumes: `matrix::{Matrix, ChannelKind, channel_kind, Side, ColTarget, LISTEN_DEVICE, row_key, col_key}`, `status::{rises, send_text, Status, StatusKind}`, `view::{ports_of, sends_of, device_row}`.
- Produces (`Serialize`, camelCase; `TraceFrom` also `Deserialize`, `#[serde(tag = "type", rename_all = "camelCase")]`):
  - `pub enum TraceFrom { Send { name: String, destination: String, channel: u16 }, Receive { device: String, output: u16 }, Input { device: String, input: u16 }, Listen { side: Side } }`
  - `pub enum Mark { Ok, Problem, AfterProblem, Off, Unknown, NotMeasured }`, and `Mark::of(kind: StatusKind) -> Mark`: Playing gives Ok; Dropouts and NoSound give Problem; Off and Silent give Off; Unknown gives Unknown
  - `pub enum StepKind { Input, Send, Receive, Output, Listen }`
  - `pub struct Step { pub kind: StepKind, pub device: String, pub device_name: String, pub label: String, pub channel_kind: Option<ChannelKind>, pub words: String, pub reason: String, pub mark: Mark, pub lost: Option<u64>, pub late: Option<u64>, pub clock: String }`
  - `pub struct Trace { pub lines: Vec<Vec<Step>>, pub note: String, pub rows: Vec<String>, pub cols: Vec<String> }` (`rows` and `cols`: the matrix keys to highlight)
  - `pub fn trace(m: &Matrix, devices: &[Device], from: &TraceFrom) -> Trace`
  - `pub fn mark_line(steps: &mut [Step])`

Rules the tests fix:
- One line is `[Input?, Send, Receive or Listen, Output?]`.
- **Input** step: present when the send is an engine's. Label is the input's port name; words `"—"`; mark `NotMeasured`, or `Problem` with `"the card no longer has this input"` when the port is gone.
- **Send** step: label `"{send name} {channel}"`.
  - An engine's send: fine 1 is `Ok` "sending"; fine 0 is `Off` "turned off"; another fine is `Problem` with `send_text`; unread or unreachable is `Unknown`.
  - Any other sender: `Ok` "seen on the network", or `Problem` "not seen on the network" for a stream no engine sees.
- **Receive** step: label `"receive {output}"`; words, reason and mark from the matrix's route status. `lost` and `late` come from the last rise while there is one; `clock` from `device_row(d).clock_state`.
- **Output** step: label is the port name; `NotMeasured`, or `Problem` with `"the card no longer has this output"`.
- **Listen** step: label `"Listen L"` or `"Listen R"`, with the feed's status; no Output step.
- Down from a send channel: one line per column routed from its row, in column order. With none, one line `[Input?, Send]` and the note `"not received anywhere"`.
- Up from a receive: the one row routed to it. With none, one line `[Output]` and the note `"nothing connected"`.
- From an input: every send channel carrying it, each followed down. With none, the note `"no send carries it"`.
- `mark_line`: the first `Problem` is the first bad step. If an `Off` step comes before it, that `Off` step is the first bad step and becomes `Problem` (the cause). Every step after the first bad one becomes `AfterProblem`. `Unknown` before the first bad step stays `Unknown`.

- [ ] **Step 1: Write the failing tests:**

```rust
fn marks(t: &Trace) -> Vec<Vec<Mark>> { t.lines.iter().map(|l| l.iter().map(|s| s.mark).collect()).collect() }

#[test]
fn down_from_a_send_channel_each_receive_is_a_line() {
    let (m, ds) = stagebox_to_console_and_amp(); // Stagebox A send ch 1 → Console out 3 and House amp out 1, both playing
    let t = trace(&m, &ds, &TraceFrom::Send { name: "Stagebox A".into(), destination: dest(&ds), channel: 1 });
    assert_eq!(t.lines.len(), 2);
    assert_eq!(t.lines[0].iter().map(|s| s.kind).collect::<Vec<_>>(), [StepKind::Input, StepKind::Send, StepKind::Receive, StepKind::Output]);
    assert_eq!(marks(&t)[0], [Mark::NotMeasured, Mark::Ok, Mark::Ok, Mark::NotMeasured]);
    assert_eq!(t.cols.len(), 2);
}

#[test]
fn up_from_a_receive_reaches_the_send_and_the_input_it_carries() {
    let (m, ds) = stagebox_to_console_and_amp();
    let t = trace(&m, &ds, &TraceFrom::Receive { device: "c".into(), output: 3 });
    let l = &t.lines[0];
    assert_eq!((l[0].label.as_str(), l[1].label.as_str(), l[2].label.as_str()), ("In 1", "Stagebox A 1", "receive 3"));
}

#[test]
fn the_first_bad_step_is_red_and_the_rest_are_after_a_problem() {
    let (m, ds) = send_turned_off_receive_without_sound();
    let t = trace(&m, &ds, &TraceFrom::Receive { device: "c".into(), output: 1 });
    assert_eq!(marks(&t)[0], [Mark::NotMeasured, Mark::Problem, Mark::AfterProblem, Mark::AfterProblem]);
}

#[test]
fn an_unreachable_engine_is_unknown_never_red() {
    let (m, ds) = route_into_unreachable_console();
    let t = trace(&m, &ds, &TraceFrom::Receive { device: "c".into(), output: 1 });
    assert_eq!(t.lines[0][2].mark, Mark::Unknown);
    assert!(!marks(&t)[0].contains(&Mark::Problem));
}

#[test]
fn a_trace_follows_the_stream_the_matrix_draws_for_a_shared_name() {
    let (m, ds) = two_streams_named_stagebox_a(); // destinations 239.0.0.1:5004 and 239.0.0.2:5004
    let t = trace(&m, &ds, &TraceFrom::Receive { device: "c".into(), output: 1 });
    assert!(t.rows[0].contains("239.0.0.1:5004"));
    assert!(t.lines[0][2].reason.contains("the page cannot tell which"));
}

#[test]
fn an_engine_receiving_its_own_send_traces_once() {
    let (m, ds) = loopback_console(); // Console's send 1 ch 1 → Console out 1
    let t = trace(&m, &ds, &TraceFrom::Send { name: "Console".into(), destination: dest(&ds), channel: 1 });
    assert_eq!(t.lines.len(), 1);
}

#[test]
fn a_route_on_an_output_taken_away_is_a_problem_in_the_trace() {
    let (m, ds) = route_on_missing_output(); // Laptop (virtual card) kept a route on out 3, now has 2
    let t = trace(&m, &ds, &TraceFrom::Send { name: "Stagebox A".into(), destination: dest(&ds), channel: 1 });
    let out = t.lines[0].last().unwrap();
    assert_eq!((out.mark, out.words.as_str()), (Mark::Problem, "the card no longer has this output"));
}

#[test]
fn nothing_connected_and_not_received_are_said() {
    let (m, ds) = stagebox_unrouted();
    assert_eq!(trace(&m, &ds, &TraceFrom::Receive { device: "c".into(), output: 1 }).note, "nothing connected");
    assert_eq!(trace(&m, &ds, &TraceFrom::Send { name: "Stagebox A".into(), destination: dest(&ds), channel: 1 }).note, "not received anywhere");
}
```

Add the named fixtures, each a `(Matrix, Vec<Device>)` built with `MatrixOptions::default()`, plus `dest(&ds)` to `view/fixtures.rs`.
- [ ] **Step 2: Run** `cargo test -p anyway-route-core view::trace`. Expected: FAIL.
- [ ] **Step 3: Implement** `trace.rs`.
- [ ] **Step 4: Run** `cargo test -p anyway-route-core view::`. Expected: PASS.
- [ ] **Step 5: Commit** `feat(core): trace up and down from any channel, health per step`.

---

### Task 7: The signal tree

**Files:**
- Create: `crates/anyway-route-core/src/view/tree.rs`, `tree/tests.rs`
- Modify: `crates/anyway-route-core/src/view.rs` (`pub mod tree;`)

**Interfaces:**
- Consumes: `trace::{Step, Mark, mark_line, ...}`, `matrix::Matrix` (the caller builds it with `by_location: true`; a matrix built without it gives one location named `""`).
- Produces (`Serialize`, camelCase; `TreeOptions` also `Deserialize, Default`):
  - `pub struct TreeOptions { pub problems_only: bool, pub from_here: Option<String> }`
  - `pub enum RootSide { All, Below, Above }`
  - `pub struct Leaf { pub channel: u16, pub step: Step }` (the Output or Listen step)
  - `pub struct Branch { pub device: String, pub device_name: String, pub location: String, pub channels: String, pub step: Step, pub problem: bool, pub leaves: Vec<Leaf> }`
  - `pub struct Root { pub key: String, pub device: String, pub device_name: String, pub channels: String, pub step: Step, pub side: RootSide, pub problem: bool, pub branches: Vec<Branch> }` (`key` is the group key; `step` the Send step)
  - `pub struct TreeLocation { pub key: String, pub name: String, pub roots: Vec<Root> }`, `pub struct Tree { pub locations: Vec<TreeLocation> }`
  - `pub fn tree(m: &Matrix, devices: &[Device], o: &TreeOptions) -> Tree`
  - `pub fn channel_ranges(chs: &[u16]) -> String`: sorted and distinct, runs as `"a-b"`, joined by `", "` (`[1,2,3,5,7,8]` gives `"1-3, 5, 7-8"`)

Rules the tests fix:
- One root per send group with any channel, in matrix row order, grouped by the matrix's send locations.
- One branch per receiving device, in matrix column order. Its step is the Receive step of the most severe of its routes (`StatusKind::severity`). `channels` are the stream channels it takes; leaves are its Output steps by stream channel.
- Marks: the root's Send step is marked as in a trace line. If the root is the first bad step, every branch step and leaf becomes `AfterProblem`; otherwise each branch is marked with `mark_line` over `[send, receive, leaves…]`. `problem` is true when any of a root's or branch's steps is `Problem` or `AfterProblem`. Unknown alone is no problem.
- `problems_only`: keep the roots with `problem`. Under a root that is itself bad keep every branch, otherwise only the branches with `problem`. Drop empty locations. Within each location the roots with problems come first, the order otherwise kept. This reordering happens only in this mode.
- `from_here: Some(device)`: roots are the device's own sends (`Below`, every branch) and the sends that feed it (`Above`, only the device's branch); within each location, `Below` roots come first. A send of the device that it also receives appears once, `Below`.

- [ ] **Step 1: Write the failing tests:**

```rust
#[test]
fn roots_are_sends_by_location_branches_are_receives_leaves_their_channels() {
    let (m, ds) = located_stage_to_foh(); // Stagebox A at "Stage" sends 1-8 → Console at "FOH Booth" outs 1-8
    let t = tree(&m, &ds, &TreeOptions::default());
    assert_eq!(t.locations[0].name, "Stage");
    let r = &t.locations[0].roots[0];
    assert_eq!((r.channels.as_str(), r.branches[0].channels.as_str(), r.branches[0].leaves.len()), ("1-8", "1-8", 8));
    assert_eq!(r.branches[0].location, "FOH Booth");
}

#[test]
fn channel_ranges_are_runs() {
    assert_eq!(channel_ranges(&[8, 1, 2, 3, 5, 7, 2]), "1-3, 5, 7-8");
    assert_eq!(channel_ranges(&[]), "");
}

#[test]
fn a_bad_send_makes_every_branch_after_a_problem() {
    let (m, ds) = send_turned_off_receive_without_sound();
    let r = &tree(&m, &ds, &TreeOptions::default()).locations[0].roots[0];
    assert_eq!(r.step.mark, Mark::Problem);
    assert!(r.branches.iter().all(|b| b.step.mark == Mark::AfterProblem));
}

#[test]
fn problems_only_keeps_bad_paths_problems_first() {
    let (m, ds) = one_good_one_bad_receive(); // Stagebox A → Console (playing), → House amp (no sound); Laptop → Console (playing)
    let t = tree(&m, &ds, &TreeOptions { problems_only: true, ..Default::default() });
    let roots: Vec<_> = t.locations.iter().flat_map(|l| &l.roots).collect();
    assert_eq!(roots.len(), 1);
    assert_eq!(roots[0].branches.iter().map(|b| b.device_name.as_str()).collect::<Vec<_>>(), ["House amp"]);
}

#[test]
fn an_unreachable_receiver_is_no_problem_in_problems_only() {
    let (m, ds) = route_into_unreachable_console();
    assert!(tree(&m, &ds, &TreeOptions { problems_only: true, ..Default::default() }).locations.is_empty());
}

#[test]
fn from_here_is_what_feeds_a_device_and_what_it_feeds() {
    let (m, ds) = chain_with_routes(); // Stagebox A → Console; Console → House amp
    let t = tree(&m, &ds, &TreeOptions { from_here: Some("c".into()), ..Default::default() });
    let sides: Vec<_> = t.locations.iter().flat_map(|l| &l.roots).map(|r| (r.device_name.as_str(), r.side)).collect();
    assert_eq!(sides, [("Console", RootSide::Below), ("Stagebox A", RootSide::Above)]);
}

#[test]
fn from_here_shows_a_loopback_send_once() {
    let (m, ds) = loopback_console();
    let t = tree(&m, &ds, &TreeOptions { from_here: Some("c".into()), ..Default::default() });
    assert_eq!(t.locations.iter().flat_map(|l| &l.roots).count(), 1);
}
```

Add `located_stage_to_foh`, `one_good_one_bad_receive` and `chain_with_routes` to `view/fixtures.rs`.
- [ ] **Step 2: Run** `cargo test -p anyway-route-core view::tree`. Expected: FAIL.
- [ ] **Step 3: Implement** `tree.rs`. Build the steps with `trace`'s step builders; make them `pub(super)` in `trace.rs` rather than writing them twice.
- [ ] **Step 4: Run** `cargo test -p anyway-route-core view::`. Expected: PASS.
- [ ] **Step 5: Commit** `feat(core): the signal tree (problems only, from here)`.

---

### Task 8: The lock

**Files:**
- Create: `crates/anyway-route-core/src/view/lock.rs`, `lock/tests.rs`
- Modify: `crates/anyway-route-core/src/view.rs` (`pub mod lock;`)

**Interfaces:**
- Consumes: `matrix`, `trace::TraceFrom`, `view::{route_plan, Plan}`.
- Produces (`Mode`, `Screen`, `Target` and `ValueOf` are `Serialize + Deserialize`; `Tap` and `Open` are `Serialize`; tagged camelCase):
  - `pub enum Mode { Locked, Unlocked }`, `pub enum Screen { Phone, Desktop }`; `Mode::default_for(s: Screen) -> Mode` (Phone gives Locked, Desktop gives Unlocked); `Mode::editable(self) -> bool`
  - `pub enum ValueOf { Route { row: String, col: String }, Send { name: String, destination: String, channel: u16 }, Receive { device: String, output: u16 }, Clock { device: String }, Alert { device: String, id: String, subscription: Option<u32>, send: Option<u32> } }`
  - `pub enum Target { Cell { row: String, col: String }, DeviceName { device: String }, Value { of: ValueOf } }`
  - `pub enum Open { Trace { from: TraceFrom }, Device { device: String, editable: bool }, Clock { device: String }, Alert { device: String, id: String } }`
  - `pub enum Tap { Plan { device: String, plan: Plan }, Listen { side: Side, feed: Option<(String, String, u16)> }, Open { open: Open }, Nothing { why: String } }` (Plan is serialized by the WASM crate, Task 9; the core derives nothing on `Call`)
  - `pub fn tap(m: &Matrix, devices: &[Device], mode: Mode, t: &Target) -> Tap`

Rules the tests fix:
- **A cell, Unlocked.** An Output target gives `Tap::Plan` from `route_plan(d, name, channel, output, !on)`, where `on` means the matrix has that route. A Listen target gives `Tap::Listen`: `feed` is `None` when on, else `Some((name, destination, channel))`.
- **A cell, Locked.** When on, it opens `Trace { Receive }` (or `Listen`). When off, it opens `Trace { Send }` for the row's channel.
- **A key no row or column has** gives `Nothing { why: "no such crossing" }`.
- **A device name** opens `Device { editable: mode == Unlocked && the device is an engine }`.
- **A value** does the same in either mode:
  - `Route` opens its cell's Locked trace; `Send` and `Receive` open their traces; `Clock` opens `Clock`.
  - `Alert` with `subscription` opens `Trace { Receive }` on that subscription's lowest output, and with `send` opens `Trace { Send }` on that send's channel 1.
  - Any other `Alert`, or one whose subscription plays on no output, opens `Alert`.

- [ ] **Step 1: Write the failing tests:**

```rust
#[test]
fn unlocked_a_crossing_patches_locked_it_opens_its_trace() {
    let (m, ds) = stagebox_unrouted();
    let cell = Target::Cell { row: row_of(&m, "Stagebox A", 1), col: col_key("c", 1) };
    assert!(matches!(tap(&m, &ds, Mode::Unlocked, &cell), Tap::Plan { device, plan: Ok(calls) } if device == "c" && !calls.is_empty()));
    assert!(matches!(tap(&m, &ds, Mode::Locked, &cell), Tap::Open { open: Open::Trace { from: TraceFrom::Send { channel: 1, .. } } }));
}

#[test]
fn a_crossing_on_traces_from_its_receive_when_locked() {
    let (m, ds) = stagebox_to_console_and_amp();
    let cell = Target::Cell { row: row_of(&m, "Stagebox A", 1), col: col_key("c", 3) };
    assert!(matches!(tap(&m, &ds, Mode::Locked, &cell), Tap::Open { open: Open::Trace { from: TraceFrom::Receive { output: 3, .. } } }));
}

#[test]
fn a_listen_crossing_asks_the_phone_not_an_engine() {
    let (m, ds) = stagebox_with_listen_left_on_ch2();
    let on = Target::Cell { row: row_of(&m, "Stagebox A", 2), col: col_key(LISTEN_DEVICE, 1) };
    assert!(matches!(tap(&m, &ds, Mode::Unlocked, &on), Tap::Listen { side: Side::Left, feed: None }));
}

#[test]
fn a_device_name_opens_its_page_editable_only_unlocked() {
    let (m, ds) = stagebox_unrouted();
    let t = Target::DeviceName { device: "c".into() };
    assert!(matches!(tap(&m, &ds, Mode::Locked, &t), Tap::Open { open: Open::Device { editable: false, .. } }));
    assert!(matches!(tap(&m, &ds, Mode::Unlocked, &t), Tap::Open { open: Open::Device { editable: true, .. } }));
}

#[test]
fn a_value_opens_what_it_comes_from_in_either_mode() {
    let (m, ds) = stagebox_to_console_and_amp();
    for mode in [Mode::Locked, Mode::Unlocked] {
        let clock = Target::Value { of: ValueOf::Clock { device: "c".into() } };
        assert!(matches!(tap(&m, &ds, mode, &clock), Tap::Open { open: Open::Clock { .. } }));
        let alert = Target::Value { of: ValueOf::Alert { device: "c".into(), id: "c#5#0".into(), subscription: Some(sub_id(&ds)), send: None } };
        assert!(matches!(tap(&m, &ds, mode, &alert), Tap::Open { open: Open::Trace { from: TraceFrom::Receive { output: 3, .. } } }));
    }
}

#[test]
fn the_phone_opens_locked_the_desktop_unlocked() {
    assert_eq!(Mode::default_for(Screen::Phone), Mode::Locked);
    assert_eq!(Mode::default_for(Screen::Desktop), Mode::Unlocked);
    assert!(!Mode::Locked.editable());
}

#[test]
fn a_crossing_no_one_has_does_nothing() {
    let (m, ds) = stagebox_unrouted();
    let t = Target::Cell { row: "s\u{1}nope".into(), col: col_key("c", 1) };
    assert!(matches!(tap(&m, &ds, Mode::Unlocked, &t), Tap::Nothing { .. }));
}
```

Add `row_of`, `stagebox_with_listen_left_on_ch2` and `sub_id` to `view/fixtures.rs`.
- [ ] **Step 2: Run** `cargo test -p anyway-route-core view::lock`. Expected: FAIL.
- [ ] **Step 3: Implement** `lock.rs`.
- [ ] **Step 4: Run** `cargo test -p anyway-route-core` and `cargo check -p anyway-route-core --no-default-features --target wasm32-unknown-unknown --locked`. Expected: PASS.
- [ ] **Step 5: Commit** `feat(core): the lock: what a tap means, Locked or Unlocked`.

---

### Task 9: The WASM bridge

**Files:**
- Modify: `tools/anyway-route-page/Cargo.toml`, `src/lib.rs`
- Create: `tools/anyway-route-page/src/peer.rs`, `src/route.rs`, `src/tests.rs`
- Modify: `tools/anyway-route-cli/src/page.rs` (`page_inputs`)
- Create: `page/tests/core.mjs`
- Modify: `page/page.mjs` (only `let core = null; export function useCore(glue)`, `export function peerSnapshot(p)`, and `start()` calling `useCore(glue)` after `await glue.default()`)

**Interfaces:**
- Consumes: Tasks 2 to 8.
- Produces: the dependencies `anyway-route-core = { path = "../../crates/anyway-route-core", default-features = false }`, `wasm-bindgen = "=0.2.130"`, `serde` and `serde_json` (the core's versions). `lib.rs` keeps `pub use anyway_control_web::*;` and adds `mod peer; mod route;`.
- Produces, in `peer.rs`: `pub fn devices(json: &str) -> Result<Vec<Device>, String>` and `pub fn device(json: &str) -> Result<Device, String>`. Each snapshot is `#[serde(default, rename_all = "camelCase")]`:

| Snapshot field (page) | `Device` field | Shape |
|---|---|---|
| `id` (peer.key) | `id` | string |
| `reachable` | `reachable` | bool |
| `engine` (peer.isAnyway) | `engine` | bool or null |
| `name` (identity.name) | `name` | string |
| `foundName` | `found_name` | string |
| `role` | `role` | string or null |
| `ports`, `endpoints`, `statuses` | `ports`, `endpoints`, `statuses` | anyway-control-web value JSON (PascalCase keys, enums as numbers, blobs as byte arrays); `null` for not read |
| `endpointsStale` | `endpoints_stale` | bool |
| `deviceInfo`, `states`, `sendStates`, `streamsSeen`, `devicesFound`, `alerts`, `health`, `clock`, `deviceStates` | the same fields | the shapes page.mjs's `readDeviceInfo`, `readState`, `readSendState`, `readStreamSeen`, `readFoundDevice`, `readAlert`, `readHealth`, `readClock` and `readDeviceState` return; fields the core does not read are left at `Default` |
| `counterReads` (`[{at, entries:[{id, lost, late, gaps, resyncs}]}]`) | `counter_reads` | `at` → `at_ms` |

- Produces, in `route.rs` (each `#[wasm_bindgen(js_name = …)]`, JSON strings in and out; a bad input returns `{"error": "..."}`):
  - Per engine (snapshot JSON as `peer`), the page's shapes exactly: `portsOf(peer)` → `{outputs, inputs}`; `subscriptionsOf(peer)` → `[{id, name, destination, map, redundant, setId, label, adaptation, second, on}]` (`map` as `[[ch, {Direction, Index}]]`); `sendsOf(peer)` → `[{id, name, destination, inputs, fine}]`; `orphanIds(peer)`; `freeSetId(peer)`; `routePlan(peer, name, channel, output, on)` and `pickPlan(peer, send, k, input)` → `{ops: [{method, args, kept?}]}` or `{error}` (`Call::Add` gives `{method: "AddEndpoint", args: [<newSubscription's object>, "Running"]}`, `Call::Start` gives `ApplyEndpointCommand` with `"Start"`)
  - Pure: `parseAdaptation(bytes: &[u8])` → `{name, destination}` or `null`; `nameProblem(name)` → `""` or the words; `newSubscription(name, mapJson, setId, label, adaptationJson)`; `refusalText(text)`, which finds `answered <Name>` in the text, maps the name to `OcaStatus` and gives `refusal_text`, else the text cut to 200 characters, else `"it failed"`; `displayName(name)`; `isBlank(name)`; `nameOrder(a, b)` → -1, 0 or 1; `optionLabel(name, channel)`; `mapKey(mapJson)`
  - Live state: `counterRises(beforeJson, afterJson, ms)` and `windowRises(readsJson)` → `[[id, {resyncs, lost, gaps, ms, dropping}]]`, where `lost` is lost plus late (the page's shape); `takeRead(readsJson, readJson)` → reads; `playerStatus(peer, subId | null)` and `subStatus(peer, subId)` → `{kind, words, reason}`; `sendText(fine)`
  - Location: `locationParse(text)` → `{levels, text, shown, key}`; `locationSuggestions(inUseJson, typed)`; `locationNearDuplicate(inUseJson, text)` → shown text or `null`
  - `#[wasm_bindgen] pub struct RouteView` with `#[wasm_bindgen(constructor)] new(peersJson, optionsJson) -> RouteView` (builds `Vec<Device>` and `Matrix` once) and methods `matrix()`, `rows(foldsJson)`, `columns(foldsJson)`, `summary(rowsJson, colsJson)`, `focus(device)` (a new `RouteView`), `trace(fromJson)`, `tree(optionsJson)`, `tap(mode, targetJson)` (`mode` is `"locked"` or `"unlocked"`), each returning JSON
- Produces, in `page.mjs`: `useCore(glue)` stores the glue in the module-level `core`. `peerSnapshot(p)` returns the snapshot above from a `Peer` or from a test fixture object; a field that is missing or `undefined` is left out.
- Produces, in `page/tests/core.mjs`: it loads `${process.env.PAGE ?? "tools/anyway-route-cli/page"}/anyway_control_web.js`, calls `initSync({ module: readFileSync(<that dir>/anyway_control_web_bg.wasm) })`, then `useCore(glue)`, and exports `glue`.

- [ ] **Step 1: Baseline the page before any change.** Build with `scripts/page.sh target/page-before` and `cargo build -p anyway-route-cli --locked`. Then run `FIREFOX=/usr/bin/firefox ANYWAY_ROUTE=target/debug/anyway-route PAGE=target/page-before SCREENSHOTS=target/shots-before node page/tests/e2e.mjs` (or with `CHROME=`). Expected: every check passes; the screenshots are kept for Task 11.
- [ ] **Step 2: Write the failing native tests** in `tools/anyway-route-page/src/tests.rs`. Use JSON written as page.mjs's readers and control-web write it:

```rust
#[test]
fn a_page_peer_becomes_the_cores_device() {
    let d = peer::device(r#"{"id":"ws://192.0.2.10:8080/","reachable":true,"engine":true,
        "name":"Console","role":"FOH Booth","ports":[{"Owner":4096,"ID":{"Direction":2,"Index":1},"Role":"Out 1"}],
        "endpoints":[],"statuses":[],"states":[{"id":4,"fine":3,"name":"Stagebox A"}],
        "counterReads":[{"at":2000,"entries":[{"id":4,"lost":1,"late":0,"gaps":0,"resyncs":0}]}]}"#).unwrap();
    assert_eq!((d.name.as_str(), d.role.as_deref(), d.engine), ("Console", Some("FOH Booth"), Some(true)));
    assert_eq!(d.ports.as_ref().unwrap()[0].role, "Out 1");
    assert_eq!(d.states[0].fine, 3);
    assert_eq!(d.counter_reads[0].at_ms, 2000);
}

#[test]
fn a_field_left_out_is_not_read_yet() {
    let d = peer::device(r#"{"id":"ws://192.0.2.10:8080/"}"#).unwrap();
    assert!(d.ports.is_none() && d.endpoints.is_none() && d.role.is_none() && d.engine.is_none());
}

#[test]
fn a_route_plan_is_the_pages_ops() {
    let peer = r#"{"id":"a","reachable":true,"engine":true,"ports":[{"Owner":4096,"ID":{"Direction":2,"Index":1},"Role":""}],"endpoints":[]}"#;
    let v: serde_json::Value = serde_json::from_str(&route::route_plan_json(peer, "Stagebox A", 1, 1, true)).unwrap();
    assert_eq!(v["ops"][0]["method"], "AddEndpoint");
    assert_eq!(v["ops"][0]["args"][1], "Running");
    assert_eq!(v["ops"][0]["args"][0]["ChannelMap"], serde_json::json!([[1, {"Direction": 2, "Index": 1}]]));
}
```

Each export wraps a plain `pub(crate) fn …_json(...) -> String` so native tests can call it.
- [ ] **Step 3: Run** `cargo test -p anyway-route-page --locked`. Expected: FAIL (`peer` not found).
- [ ] **Step 4: Implement** `peer.rs`, `route.rs` and the Cargo changes. Serialize the new core model types with their derives. Hand-write JSON only for the page shapes of the existing types (`Port`, `Sub`, `Call`, endpoints).
- [ ] **Step 5: Record the new inputs.** In `page_inputs`, hash every file under `tools/anyway-route-page/src/` and `crates/anyway-route-core/src/` (sorted, `tests.rs` and `*/tests.rs` and `fixtures.rs` included, since a change there needs no rebuild but is cheap to record), plus `crates/anyway-route-core/Cargo.toml`. Leave the `anyway-route-core <version>` lock line out, as the page crate's own version is left out.
- [ ] **Step 6: Build and embed.** Run `scripts/page.sh --embed`, then `scripts/page.sh --check`. Expected: "the page built into the program matches its source". Note the wasm size in the commit message (raw and gzip-9 from page.sh's table).
- [ ] **Step 7: Node can reach the core.** Add `page/tests/core.test.mjs`:

```js
import "./core.mjs";
import test from "node:test";
import assert from "node:assert/strict";
import { glue } from "./core.mjs";

test("the page's module holds the core", () => {
  assert.equal(glue.displayName("  "), "(no name)");
  assert.equal(JSON.parse(glue.locationParse("FOH Booth/Rack B")).shown, "FOH Booth / Rack B");
  const v = new glue.RouteView("[]", "{}");
  assert.deepEqual(JSON.parse(v.matrix()).routes, {});
  v.free();
});
```

Run `node --test page/tests/`. Expected: PASS (every existing test too).
- [ ] **Step 8: Run** `cargo test -p anyway-route-cli --bin anyway-route page:: --locked`. Expected: PASS.
- [ ] **Step 9: Commit** `feat(page): the core in the page's WebAssembly module (anyway-route-page)`.

---

### Task 10: The page's routing functions from the core; JS copies deleted

Each exported function keeps its name, signature and return shape and becomes a call into `core`. The JS bodies are deleted.

| page.mjs function | becomes |
|---|---|
| `portsOf`, `sendsOf`, `orphanIds`, `freeSetId`, `routePlan`, `pickPlan` | `JSON.parse(core.X(JSON.stringify(peerSnapshot(peer)), …))` |
| `subscriptionsOf` | the core's list, with `state`, `status` and `rise` attached by id from the peer (a lookup, no rule) |
| `parseAdaptation`, `nameProblem`, `newSubscription`, `mapKey`, `refusalText` | the core's |
| `counterRises`, `windowRises`, `playerStatus` | the core's; `Map`s rebuilt from the `[[id, v]]` pairs |
| `Peer.takeCounters` | `core.takeRead` for the window; `rises` from `counterRises`/`windowRises` as now |
| `FINE_WORDS`, `SEND_WORDS`, `ENDPOINT_WORDS`, `DROPOUT_RULE` | deleted, or derived once from `core` if still read by draw code |
| deleted outright | `sdpDestination`, `missingInputs`, `meetsDropoutRule`, `withDropouts`, `lastSpan`, `dropoutStatus`, `isOutput` (when unused) |

The settled differences (TODO 11). Every changed test expectation carries `// D1` … `// D5`:
- **D1 "(no name)".** Every name drawn passes through `core.displayName`: engines (`engineName`), streams, hosts (no "—" for a blank host name: the host's address, else "(no name)"), and subscriptions (no "subscription N", in `linkHealth`, `alertList` and `engineDetail`).
- **D2 order.** Every name sort in page.mjs uses `core.nameOrder`, then the key. This includes the clocks list and anything sorted with `localeCompare` today.
- **D3 served first.** Dropped: the served engine is ordered like any other. (In the matrix and the
  tree since 0.1.0-beta.6 it is first again, in a section "This device": the maintainer, 2026-12-23.)
- **D4 U+FEFF.** Every blank-name test on a name uses `core.isBlank` (nameProblem's `trim()` included).
- **D5 phone option label.** The narrow page's options use `core.optionLabel`, so a blank stream name reads "(no name) 1".

**Files:**
- Modify: `page/page.mjs`, `page/tests/view.test.mjs`, `page/tests/device.test.mjs`, `page/tests/network.test.mjs`, and any other test importing these
- Test: `node --test page/tests/`

- [ ] **Step 1: Every test file that calls a function above** gets `import "./core.mjs";` as its first import. Run `node --test page/tests/`. Expected: PASS (nothing delegates yet).
- [ ] **Step 2: Write the failing tests** for D1 to D5 in `view.test.mjs`:

```js
test("a blank name reads (no name) everywhere, never a dash or a number", () => {
  const a = engine("ws://192.0.2.11:8080/", " \ufeff", { endpoints: [sub(4, "")], states: [{ id: 4, fine: 3, name: "" }] });
  const v = buildView([a]);
  assert.equal(v.receives[0].name, "ws://192.0.2.11:8080/"); // the key: name and found name are blank
  assert.ok(v.sends.flatMap((d) => d.groups).every((g) => g.name !== ""));
  assert.equal(subscriptionsOf(a)[0].name, "");
  assert.equal(nameProblem("\ufeff"), "the stream has no name");
});

test("engines are in the core's order, the served one among them", () => {
  const v = buildView([engine("ws://b/", "b", { served: true }), engine("ws://a/", "B"), engine("ws://c/", "a")]);
  assert.deepEqual(v.receives.map((r) => r.name), ["a", "B", "b"]);
});
```

Run them. Expected: FAIL (the page still puts served first and uses localeCompare).
- [ ] **Step 3: Delegate** the functions in the table and apply D1 to D5. Run `node --test page/tests/`, and change only the expectations the D-rules change, each with its D comment. Any other failure is a bug in Tasks 2 to 9: fix it there, not in the test.
- [ ] **Step 4: Prove the copies are gone.** Run `grep -nE "function (sdpDestination|missingInputs|meetsDropoutRule|withDropouts|dropoutStatus)|localeCompare|\.trim\(\) === \"\"" page/page.mjs`. Expected: no output.
- [ ] **Step 5: Embed and check.** Run `scripts/page.sh --embed && scripts/page.sh --check && node --test page/tests/`. Expected: PASS.
- [ ] **Step 6: Commit** `refactor(page): routing plans, subscriptions, sends and states from the core; JS copies deleted (D1-D5)`.

---

### Task 11: The page's matrix from the core

`buildView`'s sends, receives and routes come from one `core.RouteView` per draw. The draw code's `rowsOf`, `columnsOf` and `anyRoute` come from its `rows`, `columns` and `summary`, and a crosspoint click goes through `tap` with `"unlocked"`. Each core object is adapted into the object the draw code reads today: the same field names, with the peer-only fields (`served`, `pending`, `error`, `links`) attached by key. The page reads DeviceRole and draws nothing from it.

**Files:**
- Modify: `page/page.mjs` (`buildView` 1623-1806, `foundDevices` only if nothing else uses it, `start()`'s `rowsOf`/`columnsOf`/`routeAt`/`anyRoute`/crosspoint click, `Peer`), `page/tests/*.test.mjs`, `page/tests/network.test.mjs` (DeviceRole), `docs/routing-page.md`, `CHANGELOG.md`, `crates/anyway-route-core/src/view.rs` (module doc: the page runs it now)

**Interfaces:**
- Consumes: `RouteView` (Task 9), with options `{}` (by_location, split_kind and listen off).
- Produces: `buildView`'s return shape is unchanged, plus `buildView(...).core`, the `RouteView` (freed by the next draw), so the draw code calls `rows`, `columns`, `summary` and `tap` on the same build. `Peer.role` is `null` until read and `""` for none. Folds keep their stored keys (Task 5's key formats are the page's).

- [ ] **Step 1: Write the failing tests.** In `network.test.mjs`, with the fake engine:

```js
test("a device's role is read from its device manager, and a device without one has none", async () => {
  // FakeEngine answers GetDeviceRole on ono 1 with "FOH Booth" for one peer and "member missing" for another.
  // ... drive both peers live ...
  assert.equal(withRole.role, "FOH Booth");
  assert.equal(without.role, null);
  assert.ok(without.unsupported.has("role"));
});
```

In `view.test.mjs`:

```js
test("the drawn rows and the summary come from the core", () => {
  const a = engine("ws://192.0.2.11:8080/", "Stagebox A", { endpoints: [send(1, "Stagebox A")], sendStates: [{ id: 1, fine: 1, name: "Stagebox A", destination: "239.0.0.1:5004" }] });
  const b = engine("ws://192.0.2.12:8080/", "Console", { endpoints: [sub(2, "Stagebox A")], states: [{ id: 2, fine: 1, name: "Stagebox A" }] });
  const v = buildView([a, b]);
  const rows = JSON.parse(v.core.rows("[]"));
  assert.deepEqual(rows.map((r) => r.type), ["device", "group", "channel", "channel", "device"]);
  const keys = rows.filter((r) => r.type === "channel").map((r) => r.key);
  const cols = JSON.parse(v.core.columns("[]")).map((c) => c.key);
  assert.deepEqual(JSON.parse(v.core.summary(JSON.stringify(keys), JSON.stringify(cols))), { on: true, problem: true }); // fine 1: no sound arriving
});
```

Run `node --test page/tests/`. Expected: FAIL.
- [ ] **Step 2: Implement.**
  - `buildView` builds `new core.RouteView(JSON.stringify(list.map(peerSnapshot)), "{}")` and maps `matrix()` into `sends` (flattening its one location), `receives` and `routes` (`Map`s from the nested objects). The clock, alert and event parts of `buildView` stay as they are, apart from D1 and D2.
  - `rowsOf` and `columnsOf` map `core.rows`/`core.columns` (with the `folded` set) into their current objects. `anyRoute(r, c)` becomes `summary(...).on`. The red summary is not drawn.
  - The crosspoint click calls `core.tap("unlocked", {type: "cell", row, col})` and runs the `plan` it gets on that device's peer, where today it calls `routable` and `routePlan`. `routable` stays exported for the narrow list.
  - `Peer.onLive` reads `callOn(DEVICE_MANAGER, "GetDeviceRole", [])` into `this.role`. `memberMissing` adds `"role"` to `unsupported`. `managerChanged` takes property `"3.6"` into `role`, and `peerSnapshot` sends it.
- [ ] **Step 3: Run** `node --test page/tests/` (a failure outside D1 to D5 is a bug to fix in the core, not in the test). Then run `scripts/page.sh --embed && scripts/page.sh --check`. Expected: PASS.
- [ ] **Step 4: End to end, compared with the baseline.** Run `cargo build -p anyway-route-cli --locked`. Then run `FIREFOX=/usr/bin/firefox ANYWAY_ROUTE=target/debug/anyway-route PAGE=tools/anyway-route-cli/page SCREENSHOTS=target/shots-after node page/tests/e2e.mjs`. Expected: every check passes. Compare `target/shots-after` with `target/shots-before` image by image. The only differences allowed are D1 to D3 (names, order); list each one in the commit message.
- [ ] **Step 5: Docs.**
  - `docs/routing-page.md`: one paragraph saying the page's routing logic (matrix, plans, channel states) is anyway-route-core's, run in the page's WebAssembly module, and the JavaScript only draws.
  - `CHANGELOG.md` under Unreleased, **Changed**: blank names read "(no name)"; names sort the same on every screen; the engine serving the page is no longer listed first.
  - `view.rs` module doc: the page runs it now.
- [ ] **Step 6: Whole check.** Run `cargo test --workspace --locked`, `cargo clippy --workspace --all-targets --locked -- -D warnings`, `cargo check -p anyway-route-core --no-default-features --target wasm32-unknown-unknown --locked`, `node --test page/tests/` and `scripts/page.sh --check`. Expected: all PASS.
- [ ] **Step 7: Commit** `feat(page): the matrix, folds and clicks from the core's model; DeviceRole read (TODO 11)`.

---

## Self-review

**1. Spec coverage (section 11 and the parts of 5 to 8 it names):**

| Spec item | Task |
|---|---|
| Grouped matrix: rows Location → Device → Send, columns Location → Device → JACK │ APP | 4 |
| Folds, summary cells, red for a problem inside | 5 |
| Focus on a device | 5 |
| Trace up and down from any channel, health per step, break in red | 6 |
| Signal tree: roots sends, branches receives, leaves JACK/APP channels; live health; first bad red, later "after a problem"; problems only; from here | 7 |
| Location: "/" levels, suggestions level by level, near-duplicates ignoring case, spaces and punctuation, "No location", non-engine placed by its AES70 location | 3, 4 |
| Location read from DeviceRole over AES70, absent counts as none | 3 (phone), 11 (page) |
| Lock: a tap is a plan or a view; values open their context in both modes; fields editable only unlocked; phone opens Locked, desktop Unlocked | 8 |
| Listen L/R as the phone's two mono receives, first columns, the phone's own | 4 (model), 8 (tap) |
| No level drawn or faked | Global Constraints; 6 (`NotMeasured`) |
| TODO 11: page on the core by WASM, JS copies deleted, differences settled | 9, 10, 11 |

Left to other plans by the brief: serving DeviceRole in Control and setting it; the two-stream listen engine; every screen (headers, location field, lock toggle, trace panel, tree view, phone grid); UniFFI exports of the new models for the app, which the phone screen plan adds with its screens.

**2. Step scan:** every code step names its file, signature and rule. Bodies appear only as tests. The word rules point at page.mjs lines to port verbatim rather than retyping them.

**3. Type consistency:** `Status`/`StatusKind` (Task 2) are used unchanged by 4 to 8. `Matrix`, `col_key`, `row_key`, `LISTEN_DEVICE` and `Side` (Task 4) are used by 5 to 9. `TraceFrom`, `Step` and `Mark` (Task 6) are used by 7 and 8. The WASM names in Task 9 are the ones Tasks 10 and 11 call.

**4. Review Focus:** each of the five lines has a named test in its owning task (3, 6, 7).

**5. Proportion:** the code blocks are tests and signatures; no function bodies.

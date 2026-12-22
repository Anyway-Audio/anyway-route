# The iPhone app to the UX standard: Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** The SwiftUI app (`apps/ios`) draws the approved phone mockups. It has one screen in place of the three tabs: Matrix │ Tree, an Alerts count that opens a sheet, and a Devices menu (search, scan code, add by address). It opens Locked. The grid has sticky headers and the Listen Left/Right columns first, a tap acts on the nearest cell, and a long press shows a callout first. The trace is a sheet with Listen's measured stats, and device pages are pushed and carry the Location field.

**Architecture:** Every rule is `anyway-route-core`'s, reached through anyway-route-mobile's UniFFI surface. Task 1 adds the Listen columns to the core matrix (from `ListenPatch::columns`). Tasks 2 and 3 add what the app needs beyond the page: a `RouteView` object, `act`, the listen words and the device edits. The alert list and the device page are the page's, moved into the core by page-screens Task 4, so no logic exists twice. The view models cross UniFFI as the same JSON the page's WASM `RouteView` returns (the core's serde derives). Swift decodes it with `Codable` structs that hold no rule. SwiftUI only draws, handles touches and keeps the phone's choices (lock, folds, focus).

**Tech Stack:** Rust 1.95 (anyway-route-core, anyway-route-mobile, UniFFI as in Cargo.lock), Swift 6, SwiftUI for iOS 18, XcodeGen, Swift Testing, `apps/ios/scripts/{build-core,gen,test}.sh` on the Mac, `xcrun simctl` for screenshots.

**Spec:** `docs/design/ux-standard.md` (sections 5 to 8 and 10, "The iPhone app"; 14). The approved phone mockups `docs/design/mockups/phone-*.html`, `mockups.css` and `mockups/png/phone-*.png` are the target, exactly. Visual language: `docs/design/routing-page-v2.md` and `page/page.css`. Core interfaces: `docs/design/plans/2026-12-21-ux-core-models.md` (matrix, fold, trace, tree, lock, location, status), `docs/design/plans/2026-12-21-ux-phone-listen.md` (`Ear`, `ListenSource`, `ListenPatch`, `ListenPatch::columns` as `view::listen_columns`, `ListenColumn`, MobileCore `set_listen`/`listen_patch`/`listen_report`/`listen_columns`, `ListenReport`, `ListenTiming`), `docs/design/plans/2026-12-21-ux-location-field.md` (DeviceRole), and `docs/design/plans/2026-12-21-ux-page-screens.md` Tasks 1 to 4 (`place`, `located`, `Root.name`/`count`/`folded`, `Here`, `TraceView`, `Crossing`, `Suggestion`, `Question`, `AlertItem`/`alert_list`, `DevicePage`/`device_page`, `view/fixtures.rs` `mockup_system`).

## Global Constraints

- Starts after these have merged: the core-models plan; the phone-listen plan, Tasks 1 to 7; the location-field plan's Route tasks; and page-screens Tasks 1 to 4. Built by the Mac session: every task runs with cargo and Xcode on the Mac. Branch `feat/ux-iphone-screens`; one PR. Commits end with the session's attribution lines.
- One base: no Swift code decides grouping, folding, summaries, focus, trace, the tree, locations, near-duplicates, alert order, what a tap means, or any words drawn from the core's data. A rule found missing is a Rust task in this plan.
- The JSON a `RouteView` method returns is the core's serde output (camelCase, enums tagged `"type"`), the same as the page's WASM `RouteView`. Swift's `Codable` structs mirror it field for field.
- The look is the page's: one typeface (the system's, `.body` at 13 pt, 11 pt small capitals with 0.08 em tracking for headings, 15 pt bold for titles), two weights, the 8 pt unit, hairlines (1 pt `line`, 2 pt `rule`), no cards and no chrome, black on white (white on black in dark), red only for "needs attention". Cells 24 pt; hit targets 44 pt.
- Words verbatim from the mockups and the core: `Locked`, `Unlocked`, `Matrix`, `Tree`, `Alerts`, `Devices`, `Listen`, `This phone`, `Left`, `Right`, `Receive →`, `Send ↓`, `Trace`, `Close`, `Measured · Listen Left`, `Problems only`, `From here`, `Location`, `Use …?`, `Keep …`. The Devices menu: `Search the network`, `Scan engine code`, `Add by address` (today's words).
- Opens Locked (`lock_default("phone")`). The choice is remembered in `UserDefaults` under `anyway-route-lock`. Folds are kept under `anyway-route-folded` and focus under `anyway-route-focus`.
- The Listen columns are the phone's own: only this app draws them. The phone never runs PTP. A Listen patch goes through `set_listen`, never through an engine.
- No level meter: `level —` where the core says not measured. "Also played to the speakers" is not drawn (no engine serves it).
- Accessibility: every crossing is an accessibility element with the core's `Crossing.label` and the button trait, and its default action is the tap. Tree rows and trace links are buttons. Dynamic Type grows the text, not the cells. The callout is for touch only.
- Portrait only, iPhone only (as `project.yml` has it). Deployment iOS 18.0. Swift 6 strict concurrency: core calls that can block (`act`, the edits) never run on the main actor.
- Generic names only in fixtures and tests (the mockups' sample system), addresses from 192.0.2.0/24.
- Every new `.rs`/`.swift` file starts with the two-line SPDX/copyright header. Stage only the files a task names; never `git add -A`.
- Gates: `cargo fmt --all --check`, `cargo clippy --workspace --all-targets -- -D warnings`, `cargo test -p anyway-route-core -p anyway-route-mobile`, `cd apps/ios && ./scripts/build-core.sh && ./scripts/test.sh`.

## Review Focus

1. **A large system** (64 engines of 64 channels: 4096 rows by 4096 columns). The grid scrolls without a hitch, because the cells are one `Canvas` drawing only what is on screen. Pinned in Task 7 (`GridGeometryTests.visibleRangeIsOnlyWhatIsOnScreen`, and an `XCTMetric` measure of one frame's draw at 4096 by 4096 under 8 ms on the Simulator).
2. **A long press near an edge or on a header.** The callout stays on screen, and a press outside the cells does nothing. Pinned in Task 7 (`calloutStaysOnScreen`, `nearestIsNilOutsideTheCells`).
3. **The system changes under an open callout or trace** (the route goes, an engine is lost). Letting go acts on what the core says then, through `act`, which plans again. A crossing that has gone does nothing and closes the callout. An open trace is drawn again and says the core's note. Pinned in Task 5 (`letGoAfterTheCrossingWentDoesNothing`, `aTraceIsDrawnAgainOnEveryChange`).
4. **Quick taps on Listen cells.** Each tap toggles the patch through the listen worker (`ListenModel`), off the main actor. The last tap wins, and an earlier start still under way is interrupted. Pinned in Task 5 (`quickListenTapsEndOnTheLast`, with `FakeCore.holdListens`).
5. **A VoiceOver person.** Every crossing on screen is reachable with its label, and a double tap acts. Pinned in Task 7 (`accessibilityCellsCarryTheCoresLabels`).

---

## File structure

| File | Responsibility |
|---|---|
| `crates/anyway-route-core/src/view/matrix.rs`, `trace.rs`, `lock.rs` (+ tests) | Listen columns from `ListenPatch::columns`; `Ear` as the one side type (Task 1) |
| `crates/anyway-route-core/src/view/sample.rs` | the mockups' sample system, behind feature `sample` (Task 1) |
| `crates/anyway-route-mobile/src/route_view.rs` | the UniFFI `RouteView` object (JSON out) (Task 2) |
| `crates/anyway-route-mobile/src/api.rs`, `lib.rs`, `control.rs` | `route_view`, `act`, `link_word`, `listen_note`, edits (Tasks 2, 3) |
| `crates/anyway-route-mobile/tests/bindings.rs`, `tests/control.rs` | the surface and the edits (Tasks 2, 3) |
| `apps/ios/AnywayAudio/Core/ViewModels.swift` | `Codable` mirrors of the core's JSON (Task 4) |
| `apps/ios/AnywayAudio/Core/RouteCore.swift`, `RustCore.swift`, `FakeCore.swift`, `CoreRules.swift` | the protocol's new calls (Task 4) |
| `apps/ios/AnywayAudio/Screen/ScreenModel.swift` | the one screen's state: lock, view, folds, focus, trace, callout (Task 5) |
| `apps/ios/AnywayAudio/Screen/ScreenView.swift`, `HeaderView.swift` | header, switch, Alerts sheet, Devices menu (Task 6) |
| `apps/ios/AnywayAudio/Screen/GridGeometry.swift`, `MatrixGrid.swift` | the grid (Task 7) |
| `apps/ios/AnywayAudio/Screen/TraceSheet.swift` | the trace sheet (Task 8) |
| `apps/ios/AnywayAudio/Screen/TreeView.swift` | the tree (Task 9) |
| `apps/ios/AnywayAudio/Screen/DevicePageView.swift` | the device page (Task 10) |
| `apps/ios/AnywayAudio/Assets.xcassets/Logo.imageset` | the page's logo (Task 6) |
| `apps/ios/scripts/shots.sh` | Simulator screenshots and `compare.html` (Task 11) |
| Deleted: `RootView.swift`'s `TabView`, `Listen/StreamsView.swift`, `Listen/ListeningView.swift`, `Devices/DevicesView.swift`, `Devices/DeviceDetailView.swift` | the three tabs go (Tasks 6, 10) |

---

### Task 1: Core: the Listen columns in the matrix

**Files:**
- Modify: `crates/anyway-route-core/src/view/matrix.rs`, `matrix/tests.rs`, `trace.rs`, `trace/tests.rs`, `lock.rs`, `lock/tests.rs`, `trace_view.rs`, `view/fixtures.rs`, `Cargo.toml` (feature `sample`)
- Create: `crates/anyway-route-core/src/view/sample.rs`

**Interfaces:**
- Consumes: `view::{Ear, ListenColumn, ListenSource, ListenPatch, listen_columns, StreamRow, stream_key}` (phone-listen Task 1); `status::Status`.
- Produces:
  - `pub struct ListenOptions { pub columns: Vec<ListenColumn>, pub left: Option<Status>, pub right: Option<Status> }`, and `MatrixOptions.listen: Option<ListenOptions>` (`serde(skip)`: the page never sends it). If the core-models build left `matrix::Side`, `ListenFeed` or `ListenColumns`, they are deleted. `Ear` is the one side type, used by `ColTarget::Listen { ear }`, `TraceFrom::Listen { ear }` and `Tap::Listen { ear, source: ListenSource }`. A Listen `Tap` means `ListenPatch::toggle(ear, source)`.
  - `ColChannel` gains `title: String`. For an output it is `"{device} · {label}"`. For Listen it is `"Listen Left: this phone's left ear"` or `"Listen Right: this phone's right ear"`.
  - With `listen: Some(_)`, the first receive location has key `"l:\u{2}listen"` and name `"Listen"`. It holds one device, key `LISTEN_DEVICE`, named `"This phone"`, with one `Listen` block named `""` and channels `Left` (n 1) and `Right` (n 2). Each column is routed from the row whose group's `stream_key(name, destination)` is the column's `current.stream`, at `current.channel`, with that ear's `Status` (`Unknown`, words `"—"`, when `None`). A current stream that no row shows is a group under "Not seen". The Listen location takes no fold.
  - `trace` from or through a Listen column: a `Listen` step, label `"Listen Left"` or `"Listen Right"`. `trace_view` gives it as page-screens Task 2 says (`"Left · this phone"`).
  - `crossing` to a Listen column: `to` `"→ Listen Left"`, and `then` from `tap` as for any cell.
  - `pub mod sample` (`#[cfg(any(test, feature = "sample"))]`) holds `pub fn mockup_devices() -> (Vec<Device>, ListenOptions)`. Its devices are page-screens Task 1's sample system, moved here; `view/fixtures.rs`'s `mockup_system()` now builds its `Matrix` from them, so the page plan's tests stand. Listen Left plays `Stage 1-8` channel 8 (Playing), and Right plays `Console mix` channel 2 (Playing).

- [ ] **Step 1: Write the failing tests** (`matrix/tests.rs`, `lock/tests.rs`):

```rust
#[test]
fn the_listen_columns_are_first_and_play_what_the_patch_says() {
    let (ds, listen) = mockup_devices();
    let m = matrix(&ds, &MatrixOptions { by_location: true, split_kind: true, listen: Some(listen) });
    let first = &m.receives[0];
    assert_eq!((first.key.as_str(), first.name.as_str()), ("l:\u{2}listen", "Listen"));
    let d = &first.devices[0];
    assert_eq!((d.key.as_str(), d.name.as_str()), (LISTEN_DEVICE, "This phone"));
    let labels: Vec<_> = d.blocks[0].channels.iter().map(|c| (c.label.as_str(), c.title.as_str())).collect();
    assert_eq!(labels, [("Left", "Listen Left: this phone's left ear"), ("Right", "Listen Right: this phone's right ear")]);
    let row = row_key("Stage 1-8", &dest_of(&ds, "s"), 8);
    assert_eq!(m.route(&row, &col_key(LISTEN_DEVICE, 1)).map(|s| s.kind), Some(StatusKind::Playing));
    assert_eq!(m.route(&row, &col_key(LISTEN_DEVICE, 2)), None);
}

#[test]
fn a_listen_crossing_toggles_the_phones_patch_in_either_mode_only_unlocked() {
    let (ds, listen) = mockup_devices();
    let m = matrix(&ds, &MatrixOptions { listen: Some(listen), ..Default::default() });
    let row = row_key("Stage 1-8", &dest_of(&ds, "s"), 3);
    let cell = Target::Cell { row: row.clone(), col: col_key(LISTEN_DEVICE, 2) };
    assert!(matches!(tap(&m, &ds, Mode::Unlocked, &cell),
        Tap::Listen { ear: Ear::Right, source } if source.channel == 3));
    assert!(matches!(tap(&m, &ds, Mode::Locked, &cell), Tap::Open { open: Open::Trace { from: TraceFrom::Send { channel: 3, .. } } }));
    let on = Target::Cell { row: row_key("Stage 1-8", &dest_of(&ds, "s"), 8), col: col_key(LISTEN_DEVICE, 1) };
    assert!(matches!(tap(&m, &ds, Mode::Locked, &on), Tap::Open { open: Open::Trace { from: TraceFrom::Listen { ear: Ear::Left } } }));
}

#[test]
fn without_listen_the_matrix_is_as_before() {
    let (ds, _) = mockup_devices();
    let m = matrix(&ds, &MatrixOptions { by_location: true, ..Default::default() });
    assert!(m.receives.iter().all(|l| l.key != "l:\u{2}listen"));
}
```

- [ ] **Step 2: Run** `cargo test -p anyway-route-core view::`. Expected: FAIL (`ListenOptions` not found).
- [ ] **Step 3: Implement** the above. Move the sample devices into `sample.rs` and add the `sample` feature (`sample = []`).
- [ ] **Step 4: Run** `cargo test -p anyway-route-core -p anyway-route-page --locked` and `cargo check -p anyway-route-core --no-default-features --target wasm32-unknown-unknown --locked`. Expected: PASS.
- [ ] **Step 5: Commit** `feat(core): the Listen columns in the matrix from ListenPatch::columns; Ear the one side type`.

---

### Task 2: Mobile: the RouteView object, act, and the listen words over UniFFI

**Files:**
- Create: `crates/anyway-route-mobile/src/route_view.rs`
- Modify: `crates/anyway-route-mobile/Cargo.toml` (`anyway-route-core` with feature `sample`), `src/lib.rs`, `src/api.rs`, `tests/bindings.rs`, `tests/listen.rs`

**Interfaces:**
- Consumes: Task 1; page-screens Tasks 1 to 4 (`trace_view`, `crossing`, `suggest`, `question`, `tree` with `folds`/`here`, `alert_list`, `device_page`); `MobileCore::{listen_columns, listen_report, listen_patch, set_listen}` and `ListenReport`/`ListenTiming` (phone-listen Task 6); `Control::{snapshot, write}`.
- Produces:
  - `#[derive(uniffi::Object)] pub struct RouteView`. It holds `Vec<Device>` and the `Matrix`, built `by_location: true, split_kind: true` with the Listen options. Its methods are `#[uniffi::export]`, and each returns the core's JSON:
    - `#[uniffi::constructor] fn sample() -> Arc<RouteView>`: from `view::sample::mockup_devices()`
    - `matrix() -> String`
    - `rows(folds: Vec<String>) -> String` and `columns(folds: Vec<String>) -> String`
    - `summary(rows: Vec<String>, cols: Vec<String>) -> String`
    - `focus(device: String) -> Arc<RouteView>`
    - `trace_view(from_json: String) -> String` (always `phone: true`)
    - `tree(options_json: String) -> String`
    - `tap(mode: String, target_json: String) -> String`. `Tap::Plan` is given as `{"type":"plan","device":…}`, without its calls.
    - `crossing(mode: String, row: String, col: String) -> Option<String>`
    - `alerts() -> String`, `device_page(id: String) -> Option<String>`
    - `location_suggest(except: String, typed: String) -> String` and `location_question(except: String, typed: String) -> Option<String>`

    `mode` is `"locked"` or `"unlocked"`. Bad JSON in gives `{"error":"…"}`, as the WASM bridge does.
  - `#[uniffi::export] fn lock_default(screen: String) -> String`
  - On `MobileCore`:
    - `route_view() -> Arc<RouteView>`: the snapshot, with `ListenOptions { columns: listen_columns(), left, right }`. Each ear's `Status` is `listen_status(report ear)`.
    - `act(mode: String, target_json: String) -> Result<String, CoreError>`. It plans again on a fresh `route_view()`, then:
      - `Plan`: `control.write(device, …)` with that plan.
      - `Listen`: `set_listen(listen_patch().toggle(ear, source))`.
      - `Open`: does nothing and hands the `Open` back.
      - `Nothing`: `Err(Refused { reason: why })`.

      It returns `{"said": "{crossing.short} · done" | "", "open": Open | null}`.
    - `link_word() -> String`: `"Live"` while any device is reachable, `"Searching"` while a search is under way with none, else `"No devices"`.
    - `listen_note() -> String`, from the `ListenReport`:
      - Both ears on different streams, `SharedClock`: `"Listen {other} plays {label}, a stream of its own, kept in step with {first}."`. The other ear is Right, and the first Left, when both play.
      - By arrival: the same, ending `", played by arrival: {why}."`
      - One stream on both ears: `"Both ears play {stream}."`
      - One ear: `""`.
  - `pub(crate) fn listen_status(e: &ListenEarReport) -> Status`:
    - `state` "playing" and not `unheard`: `Playing`, words `"Playing"`.
    - `unheard`: `NoSound`, with the not-heard words (`not_heard_word`).
    - Otherwise: `Unknown`, with `state` capitalised.

- [ ] **Step 1: Write the failing tests.** In `tests/bindings.rs`, add to the agreed surface:

```rust
"public class RouteView", "public static func sample() -> RouteView",
"func rows(folds: [String]) -> String", "func columns(folds: [String]) -> String",
"func traceView(fromJson: String) -> String", "func tree(optionsJson: String) -> String",
"func tap(mode: String, targetJson: String) -> String",
"func crossing(mode: String, row: String, col: String) -> String?",
"func alerts() -> String", "func devicePage(id: String) -> String?",
"func locationSuggest(except: String, typed: String) -> String",
"func locationQuestion(except: String, typed: String) -> String?",
"func lockDefault(screen: String) -> String",
"func routeView() -> RouteView", "func act(mode: String, targetJson: String) throws -> String",
"func linkWord() -> String", "func listenNote() -> String",
```

In `src/route_view.rs` (`mod tests`):

```rust
#[test]
fn the_sample_view_draws_listen_first_and_its_json_is_the_cores() {
    let v = RouteView::sample();
    let cols: serde_json::Value = serde_json::from_str(&v.columns(vec![])).unwrap();
    assert_eq!(cols[0]["type"], "channel");
    assert_eq!(cols[0]["device"], "\u{2}listen");
    let c: serde_json::Value = serde_json::from_str(&v.crossing("locked".into(), vox_row(&v), "o\u{1}\u{2}listen\u{1}1".into()).unwrap()).unwrap();
    assert_eq!(c["from"], "Stagebox A · Stage 1-8 · 8 Vox");
    assert_eq!(c["then"], "let go to trace");
}

#[test]
fn a_bad_target_is_an_error_in_json_not_a_panic() {
    let v = RouteView::sample();
    assert!(v.tap("locked".into(), "{".into()).contains("\"error\""));
}
```

`vox_row(&v)` is a test helper: the key of the `matrix()` row of Stage 1-8 channel 8.

In `tests/listen.rs`, add `act_on_a_listen_cell_toggles_the_ear`. With the loopback sender of phone-listen Task 3, `act("unlocked", cell(row of channel 1, Listen L))` makes `listen_patch().left` that source. Again, and it is `None`.
- [ ] **Step 2: Run** `cargo test -p anyway-route-mobile --test bindings --test listen && cargo test -p anyway-route-mobile route_view`. Expected: FAIL.
- [ ] **Step 3: Implement** the above. `act` always plans again, so a callout held over a change acts on what the core says at the moment it is let go.
- [ ] **Step 4: Run** the Rust gates (Global Constraints). Expected: PASS.
- [ ] **Step 5: Commit** `feat(mobile): RouteView over UniFFI (the core's JSON), act, link and listen words`.

---

### Task 3: Mobile: the device edits (name, location, channel names)

**Files:**
- Modify: `crates/anyway-route-mobile/src/control.rs`, `src/lib.rs`, `tests/control.rs`, `tests/bindings.rs`

**Interfaces:**
- Consumes: the control client's device manager proxy (`set_device_name`, `set_device_role`) and the transport object's `set_port_name`, as the page calls them (`SetDeviceName`, `SetDeviceRole`, `SetPortName`); Route serving SetDeviceRole (location-field plan).
- Produces:
  - On `Control`: `rename(id, name)`, `set_location(id, text)` and `name_port(id, output: bool, index: u16, name)`, each `-> Result<(), CoreError>`. Each refuses a text over 255 bytes (`"at most 255 bytes"`) before asking. Each reads the part again after the call, so the mirror shows the new value.
  - On `MobileCore`: `set_name(device, name)`, `set_location(device, text)` and `set_port_name(device, output, index, name)`, each `throws`.

- [ ] **Step 1: Write the failing tests** in `tests/control.rs`, against the fake engine that file already drives:

```rust
#[test]
fn a_location_is_set_and_read_back() {
    // control.set_location(id, "FOH Booth / Rack B") == Ok(()); snapshot role == Some("FOH Booth / Rack B")
}
#[test]
fn a_location_over_255_bytes_is_refused_before_asking() {
    // set_location(id, "é".repeat(128)) == Err(Refused{"at most 255 bytes"}); the fake engine saw no call
}
#[test]
fn a_rename_and_a_channel_name_are_kept() { /* SetDeviceName and SetPortName, read back */ }
```

Add the three `MobileCore` items to `bindings.rs`.
- [ ] **Step 2: Run** `cargo test -p anyway-route-mobile --test control --test bindings`. Expected: FAIL.
- [ ] **Step 3: Implement** the above.
- [ ] **Step 4: Run** the Rust gates. Expected: PASS.
- [ ] **Step 5: Commit** `feat(mobile): name, location and channel names set from the phone`.

---

### Task 4: Swift: the view models and the core's new calls

**Files:**
- Create: `apps/ios/AnywayAudio/Core/ViewModels.swift`, `apps/ios/AnywayAudioTests/ViewModelsTests.swift`
- Modify: `apps/ios/AnywayAudio/Core/RouteCore.swift`, `RustCore.swift`, `FakeCore.swift`, `CoreRules.swift`, every `RouteCore` conformer in the tests

**Interfaces:**
- Consumes: the UniFFI surface (Tasks 2, 3), after `./scripts/build-core.sh`.
- Produces:
  - `ViewModels.swift`: `Decodable` structs and enums that mirror the core's JSON, field for field:
    - `Mode` (`locked`, `unlocked`); `Ear`
    - `Status { kind: StatusKind; words, reason: String }`, and `StatusKind` (`playing`, `dropouts`, `nosound`, `silent`, `off`, `unknown`)
    - `DrawnRow` and `DrawnColumn`, enums decoded from `"type"`
    - `Summary`, `Crossing`
    - `TraceFrom` and `Target` (also `Encodable`), `ValueOf`
    - `Said`, `Line`, `StepView`, `TraceSection`, `TraceView`
    - `TreeOptions` (`Encodable`), `Tree`, `TreeLocation`, `Root`, `Branch`, `Leaf`, `Here`, `HereLine`, `Step`, `Mark`
    - `Tap`, `Open`, `Acted { said: String; open: Open? }`
    - `AlertItem`, `DevicePage`, `PortGroup`, `PageLine`, `Suggestion`, `Question`

    A tagged enum's unknown `"type"` decodes to a case `.unknown`, so a newer core never crashes an older app.
  - `protocol ScreenData: Sendable`: `rows(folds: Set<String>) -> [DrawnRow]`, `columns(folds:) -> [DrawnColumn]`, `summary(rows:cols:) -> Summary`, `focus(_ device: String) -> ScreenData`, `trace(_ from: TraceFrom) -> TraceView?`, `tree(_ o: TreeOptions) -> Tree?`, `crossing(_ mode: Mode, row: String, col: String) -> Crossing?`, `alerts() -> [AlertItem]`, `devicePage(_ id: String) -> DevicePage?`, `suggest(except: String, typed: String) -> [Suggestion]`, `question(except: String, typed: String) -> Question?`. `RustScreenData` wraps a `RouteView` and decodes its JSON.
  - On `RouteCore`: `screen() -> ScreenData`, `act(_ mode: Mode, _ target: Target) throws(CoreError) -> Acted`, `linkWord() -> String`, `listenNote() -> String`, `setName(device:name:) throws(CoreError)`, `setLocation(device:text:) throws(CoreError)`, `setPortName(device:output:index:name:) throws(CoreError)`. `CoreRules.lockDefault() -> Mode` calls `lockDefault(screen: "phone")`.
  - `FakeCore.screen()` is `RustScreenData(RouteView.sample())`. `FakeCore.act` records `"act <mode> <target>"` in `calls` and gives `Acted(said: crossing.short + " · done", open: …)`, from the sample's `tap`. A Listen tap goes through its existing `setListen`. The fake's edits record their calls.
  - The calls the retired screens used (`device(id:)`, `setFeed`, `setSendInput`, `streams()`) leave the protocol when Task 10 deletes their last user. Their Rust functions stay.

- [ ] **Step 1: Write the failing tests** (`ViewModelsTests.swift`, Swift Testing):

```swift
@Test func theSampleDecodesWithListenFirst() throws {
    let s = RustScreenData(RouteView.sample())
    let cols = s.columns(folds: [])
    guard case .channel(let key, let device, _) = cols.first else { Issue.record("\(cols.first as Any)"); return }
    #expect(device == "\u{2}listen" && key.hasSuffix("\u{1}1"))
    #expect(s.rows(folds: []).contains { if case .location(_, let name, _) = $0 { name == "Stage" } else { false } })
}
@Test func aTraceFromListenLeftEndsOnThisPhone() throws {
    let t = try #require(RustScreenData(RouteView.sample()).trace(.listen(ear: .left)))
    #expect(t.sections.last?.steps.last?.kind == "Listen")
}
@Test func anUnknownCaseDecodesAsUnknown() throws {
    let d = try JSONDecoder().decode(DrawnRow.self, from: Data(#"{"type":"fromTheFuture"}"#.utf8))
    #expect(d == .unknown)
}
@Test func theFakeActsThroughTheSample() throws { /* FakeCore().act(.unlocked, .cell(row:col:)) -> said ends " · done"; calls.last starts "act unlocked" */ }
```

- [ ] **Step 2: Run** (Mac) `cd apps/ios && ./scripts/build-core.sh && ./scripts/test.sh`. Expected: FAIL to build (`RustScreenData` missing).
- [ ] **Step 3: Implement** the above. Decoding is the only code; there is no rule in it.
- [ ] **Step 4: Run** `./scripts/test.sh`. Expected: PASS, with every existing test kept.
- [ ] **Step 5: Commit** `feat(ios): the core's view models in Swift (decoded, no rules)`.

---

### Task 5: Swift: the screen's state

**Files:**
- Create: `apps/ios/AnywayAudio/Screen/ScreenModel.swift`, `apps/ios/AnywayAudioTests/ScreenModelTests.swift`

**Interfaces:**
- Consumes: `RouteCore`, `ScreenData`, `CoreChanges`, `ListenModel` (its worker runs `act` for Listen targets).
- Produces: `@Observable @MainActor final class ScreenModel` with:
  - State: `mode: Mode` (read from `anyway-route-lock`, else `CoreRules.lockDefault()`; saved on every change), `view: View` (`.matrix`, `.tree`), `folds: Set<String>` (saved), `focus: String?` (saved; ignored when the device is not in the matrix), `treeOptions: TreeOptions`, `traced: TraceFrom?`, `callout: (row: String, col: String, crossing: Crossing)?`, `alertsShown: Bool`, `lastSaid: String`, `lastProblem: String?`.
  - Derived on every core change: `data: ScreenData` (`core.screen()`, then `focus`), `rows`, `columns`, `trace: TraceView?` (from `traced`), `tree: Tree?`, `alerts: [AlertItem]`, `link: String`, `listenNote: String`.
  - Actions:
    - `toggleLock()`, `toggleFold(_ key:)`, `setFocus(_:)`.
    - `tap(row:col:)`: runs `act` off the main actor, then shows `open` (sets `traced`, or pushes a device page) and puts `said` in `lastSaid`.
    - `press(row:col:)`: sets `callout` from `crossing`. `letGo()`: taps the callout's crossing, then clears it. `cancelPress()`.
    - `open(_ said: Said)`, `openAlert(_:)`: run `act` with the `Said`'s or the alert's `opens`.
    - `closeTrace()`.
  - `devicePath: [String]` for the navigation stack.

- [ ] **Step 1: Write the failing tests** (FakeCore, a fresh `UserDefaults(suiteName:)` per test):

```swift
@Test func opensLockedAndRemembers() async { /* new model: mode == .locked; toggleLock(); a second model on the same defaults: .unlocked */ }
@Test func lockedTapOpensTheTraceAndChangesNothing() async { /* tap(vox row, Listen L): traced == .listen(.left); FakeCore listen patch unchanged */ }
@Test func unlockedTapTogglesListen() async { /* toggleLock(); tap(row ch 3, Listen R): FakeCore.calls has "setListen L=… R=…:3" */ }
@Test func letGoAfterTheCrossingWentDoesNothing() async { /* press(r, c); the fake drops that row (sample changed); letGo(): no act recorded, callout nil */ }
@Test func aTraceIsDrawnAgainOnEveryChange() async { /* traced set; changes fire; trace re-read (the fake counts traceView calls) */ }
@Test func quickListenTapsEndOnTheLast() async { /* holdListens; three taps on Listen cells; let go; FakeCore's final patch is the third */ }
@Test func aFocusOnAGoneDeviceIsAllDevices() async { /* defaults focus "gone": focus == nil, rows are the full matrix */ }
```

- [ ] **Step 2: Run** `./scripts/test.sh`. Expected: FAIL (`ScreenModel` missing).
- [ ] **Step 3: Implement** the above. `act` runs in a `Task.detached`, and its result comes back to the main actor. Listen targets go to `ListenModel`'s worker, so its interrupt rule holds.
- [ ] **Step 4: Run** `./scripts/test.sh`. Expected: PASS.
- [ ] **Step 5: Commit** `feat(ios): the one screen's state (lock, folds, focus, trace, callout)`.

---

### Task 6: Swift: one screen: header, Matrix │ Tree, the Alerts sheet, the Devices menu

**Files:**
- Create: `apps/ios/AnywayAudio/Screen/ScreenView.swift`, `HeaderView.swift`, `apps/ios/AnywayAudio/Assets.xcassets/Logo.imageset/{Contents.json,logo.svg}`
- Modify: `apps/ios/AnywayAudio/RootView.swift` (the `TabView` goes: `RootView` is `ScreenView`), `App.swift` (builds `ScreenModel`; launch arguments `-open-view`, `-open-lock`), `apps/ios/AnywayAudio/Style/Style.swift` (the page's sizes: `unit = 8`, `cell = 24`, `target = 44`, `line`/`rule` widths, the 11 pt small-capitals modifier `smallCaps()`)
- Delete: `apps/ios/AnywayAudio/Listen/StreamsView.swift`, `Listen/ListeningView.swift`, `Devices/DevicesView.swift`

**Interfaces:**
- Consumes: `ScreenModel` (Task 5), `DevicesModel` (search, `offer`/`connect`), `ScanCodeView`, `AddAddressView`.
- Produces: `ScreenView(model:devices:)`. It holds a `NavigationStack(path: $model.devicePath)` with the header, the switch and the current view, and a `.navigationDestination(for: String.self)` for device pages (Task 10).

Drawing (phone-matrix.html):
- Header: `Logo` (the page's logo SVG from `page/index.html`, a template image, 28 pt high) at the left. At the right: the link's dot and `model.link` in small capitals, and the lock: a `Button` with the word `Locked`/`Unlocked` in small capitals, a 1 pt border, 24 pt high, `accessibilityAddTraits(.isSelected)` while Locked, and the hint from the mockup's title. Then a 2 pt rule.
- Switch row (44 pt): `Matrix` and `Tree` at the left (the current one bold, the other quiet), then a spacer, then `Alerts` with `count` in red when not 0, and `Devices`.
- `Alerts` opens a sheet of `model.alerts`: each a row with its level, `engine`, `about` and `text` (the page's `AlertItem`, acknowledgement aside: the phone keeps no alert book). A tap runs `openAlert` with its `opens`, which closes the sheet and opens the trace or the clock. Empty: `—`.
- `Devices` is a `Menu`:
  - `Search the network` (or a progress line while searching)
  - `Scan engine code` (the `ScanCodeView` sheet)
  - `Add by address` (the `AddAddressView` sheet)
  - a section `Devices` listing each device's name, `unreachable` in red when so; a choice pushes its page.

  The code-offer alert moves here from `DevicesView`, unchanged.
- `lastSaid` and `lastProblem` show as the page's status line under the switch.

- [ ] **Step 1: Write the failing tests** (`ScreenModelTests.swift`): `theAlertsCountIsTheCoresList` (the count equals `alerts.count` of the sample) and `aDeviceChosenInTheMenuIsPushed` (`model.openDevice("c")` makes `devicePath == ["c"]`).
- [ ] **Step 2: Run** `./scripts/test.sh`. Expected: FAIL.
- [ ] **Step 3: Implement** the views above, and delete the three tab screens. `App.swift`'s `-listen-stream` hand-check argument becomes `-listen-left <stream>:<channel>`, through `set_listen`.
- [ ] **Step 4: Run** `./scripts/test.sh`, then run the app in the Simulator with `-fake-core YES`. Expected: PASS. The header and switch read as phone-matrix.png's top 200 pt.
- [ ] **Step 5: Commit** `feat(ios): one screen: header with the lock, Matrix and Tree, Alerts sheet, Devices menu`.

---

### Task 7: Swift: the grid

**Files:**
- Create: `apps/ios/AnywayAudio/Screen/GridGeometry.swift`, `MatrixGrid.swift`, `apps/ios/AnywayAudioTests/GridGeometryTests.swift`

**Interfaces:**
- Consumes: `ScreenModel.rows`, `.columns`, `data.summary`, `trace?.rows`/`cols` (lit path), `tap`, `press`, `letGo`, `cancelPress`, `toggleFold`.
- Produces:
  - `struct GridGeometry`. It is built from the drawn row and column lists and the mockup's sizes: label column 144 pt (18 u); header rows 24, 136, 48 and 72 pt (h-loc, h-device, h-block, h-channel: `body.phone` in mockups.css); cell 24 pt; a location, device or group row 32/24/24 pt as the mockup draws them. It has:
    - `cellRect(row: Int, col: Int) -> CGRect`
    - `nearest(_ p: CGPoint) -> (row: Int, col: Int)?`: the channel cell whose centre is nearest `p`, if `p` is inside the cells' area and within 22 pt of that centre in each axis; else `nil`
    - `visible(_ viewport: CGRect) -> (rows: Range<Int>, cols: Range<Int>)`
    - `calloutOrigin(for cell: CGRect, size: CGSize, in bounds: CGRect) -> CGPoint`: 32 pt right of the cell's left edge and 8 pt above it, clamped 16 pt inside `bounds`, as the mockup's script places it
  - `MatrixGrid` is a 2D `ScrollView([.horizontal, .vertical])`. The cells are one `Canvas` that draws `visible(...)` only. The column headers are pinned at the top and the row labels at the left, both kept in step with `onScrollGeometryChange` (iOS 18), and the corner is fixed.
    - Marks, as page.css: a filled 12 pt square when on and playing; a 2 pt red outline when no sound or dropouts; grey when unknown; a dot for `Summary.on`, red when `problem`.
    - Rules: hairlines 1 pt between cells; 2 pt `rule` where a location begins, 1 pt where a device or a block begins.
    - The `lit` band (`--hl`) on the trace's rows and columns; a 2 pt outline on the tapped cell.
  - Headers: location names in small capitals with `▾`/`▸` fold buttons; device names on end (rotated −90°), with `place` muted before them; `JACK`/`APP` on end, quiet; channel names on end. The Listen device's header is plain text (`This phone`), with no fold.
  - Gestures: a `SpatialTapGesture` gives `nearest` to `tap`. A `LongPressGesture(minimumDuration: 0.5)` sequenced with a `DragGesture(minimumDistance: 0)` shows `callout` at `calloutOrigin`, `letGo` on its end, and `cancelPress` once the finger leaves the cell's 44 pt band.
  - The callout is the mockup's: 224 pt wide, a 2 pt border, the background colour, `from` in bold, `to`, and `then` in quiet small capitals.
  - Accessibility: `.accessibilityChildren` with one element per visible channel cell: its `Crossing.label`, the button trait, and its action the tap.

- [ ] **Step 1: Write the failing tests** (`GridGeometryTests.swift`):

```swift
@Test func nearestPicksTheCellUnderAFingerAndNilOutside() {
    let g = GridGeometry.sample(rows: 10, cols: 10)
    let c = g.cellRect(row: 3, col: 4)
    #expect(g.nearest(CGPoint(x: c.midX + 10, y: c.midY - 10))! == (3, 4))
    #expect(g.nearest(CGPoint(x: 10, y: 400)) == nil)   // the row labels
    #expect(g.nearest(CGPoint(x: c.midX, y: 20)) == nil) // the headers
}
@Test func visibleRangeIsOnlyWhatIsOnScreen() {
    let g = GridGeometry.sample(rows: 4096, cols: 4096)
    let v = g.visible(CGRect(x: 0, y: 0, width: 390, height: 844))
    #expect(v.cols.count <= 12 && v.rows.count <= 40)
}
@Test func calloutStaysOnScreen() {
    let g = GridGeometry.sample(rows: 10, cols: 30)
    let o = g.calloutOrigin(for: g.cellRect(row: 9, col: 29), size: CGSize(width: 224, height: 72), in: CGRect(x: 0, y: 0, width: 390, height: 844))
    #expect(o.x + 224 <= 390 - 16 && o.x >= 16)
}
@Test func accessibilityCellsCarryTheCoresLabels() { /* MatrixGrid.accessibilityCells(model) labels == the sample's Crossing.label for each visible cell */ }
@Test func oneFrameAt4096IsQuick() { /* measure the Canvas draw closure over visible(...) of a 4096×4096 geometry; median < 8 ms */ }
```

- [ ] **Step 2: Run** `./scripts/test.sh`. Expected: FAIL.
- [ ] **Step 3: Implement** the above. `GridGeometry.sample` is a test helper only.
- [ ] **Step 4: Run** `./scripts/test.sh`. Then, in the Simulator with `-fake-core YES`: pan both ways and see the headers stay. Long-press Vox × Left and see the mockup's callout. Let go and see the trace sheet. Expected: as phone-matrix.png.
- [ ] **Step 5: Commit** `feat(ios): the grid (sticky headers, Listen first, nearest-cell tap, long-press callout)`.

---

### Task 8: Swift: the trace sheet with Listen's measured stats

**Files:**
- Create: `apps/ios/AnywayAudio/Screen/TraceSheet.swift`
- Modify: `apps/ios/AnywayAudio/Screen/ScreenView.swift` (`.sheet(item: traced)`), `apps/ios/AnywayAudio/Listen/StatsFormat.swift` (only if a value the mockup shows is missing)

**Interfaces:**
- Consumes: `ScreenModel.trace` (`TraceView`, `phone: true`), `ListenModel.report` (phone-listen Task 7), `ScreenModel.listenNote`, `StatsFormat`.
- Produces: `TraceSheet(model:listen:)`.

Drawing (phone-trace.html):
- A sheet with `.presentationDetents([.height(screen − 208), .large])` (the mockup's sheet starts 26 u from the top) and a 2 pt top rule.
- The head is `Trace` (15 pt bold) and a `Close` button in small capitals (44 pt).
- Each section is an `h3`-style heading (skipped when `""`) with a 2 pt rule, then its steps. Each step is a row: `kind` in quiet small capitals in a 56 pt column, then `what` and each line under it, quiet. A problem line is red and bold, and a 1 pt hairline separates the steps.
- A `Said` with `opens` is a `Button` styled as text with a hairline underline (Locked); its action is `model.open(said)`. A `Said` with `at_ms` is the time in `HH:mm:ss`, 24 h.
- When the trace's last step is `Listen`: the heading `Measured · Listen Left` (or Right), then a two-column list, label left and value right, from that ear's `ListenStats`:
  - `State`, `Delay`, `Margin`, `Received`, `Lost`, `Late`, `Duplicated`, `Reordered`, `Jitter`, `Dropouts`, `Longest`, `Rate`, `Underruns`, `Resyncs`
  - formatted by `StatsFormat` (`ms`, `count`, `ppm`; `—` for not known)

  Then `listenNote` as a quiet paragraph.

- [ ] **Step 1: Write the failing test** (`ScreenModelTests.swift`): `listenTraceHasTheMeasuredLabelsInOrder`. A model view-state helper `TraceSheet.measuredLabels(report:)` returns the fourteen labels above, in order, for an ear with stats.
- [ ] **Step 2: Run** `./scripts/test.sh`. Expected: FAIL.
- [ ] **Step 3: Implement** the sheet.
- [ ] **Step 4: Run** `./scripts/test.sh`, and in the Simulator open Vox × Left (Locked). Expected: PASS, and the sheet reads as phone-trace.png.
- [ ] **Step 5: Commit** `feat(ios): the trace sheet, with Listen's measured stats`.

---

### Task 9: Swift: the tree

**Files:**
- Create: `apps/ios/AnywayAudio/Screen/TreeView.swift`

**Interfaces:**
- Consumes: `ScreenModel.tree` (`Tree`, with `treeOptions` and `folds`), `toggleFold`, `open`.
- Produces: `TreeView(model:)`.

Drawing (phone-tree.html):
- A tools row of two 44 pt text buttons: `Problems only` (a toggle, with the selected trait while on) and `From here`. `From here` is a `Menu` of the matrix's devices plus `Everything`, which clears it.
- A list with no insets and 1 pt hairlines:
  - a location row: small capitals, bold, a 2 pt rule above, and a `▾`/`▸` fold button
  - a root row: bold, with `place / ` muted, the device name, then `· {name} · {count} ch` muted, and the state on its second line. A root with no branches shows `▸` and no state line.
  - a branch row: indented 16 pt, with `{place} / ` muted, the name and `· ch {channels}`. Its second line is the state's mark and words (red and bold when a problem), then `· {lost} lost · {late} late · clock {clock}` muted.
  - a leaf row: indented 32 pt, 11 pt, quiet: `JACK`/`APP` in small capitals and the leaves' labels joined by ` · `, then `· after a problem` when so marked.
- From here: the `here` head (`Feeds it`, the device, `Receives · …` and `Sends · …` lines, `It feeds`), as the page's from-here view, on the same rows.
- A branch row opens `Trace { Receive }` on its first output, and a root opens `Trace { Send }` on its first channel, through `open`.

- [ ] **Step 1: Write the failing tests** (`ScreenModelTests.swift`): `problemsOnlyIsTheCoresFilter` (set `treeOptions.problemsOnly`, and the roots are the sample's core result: Console mix only) and `aBranchOpensItsTrace` (`traced` becomes `.receive(device: "amp", output: 1)`).
- [ ] **Step 2: Run** `./scripts/test.sh`. Expected: FAIL.
- [ ] **Step 3: Implement** the view.
- [ ] **Step 4: Run** `./scripts/test.sh`, and in the Simulator switch to Tree. Expected: PASS, and it reads as phone-tree.png.
- [ ] **Step 5: Commit** `feat(ios): the signal tree (problems only, from here)`.

---

### Task 10: Swift: the device page, with Location

**Files:**
- Create: `apps/ios/AnywayAudio/Screen/DevicePageView.swift`
- Delete: `apps/ios/AnywayAudio/Devices/DeviceDetailView.swift`; from `RouteCore`, `device(id:)`, `setFeed`, `setSendInput` and `streams()` and their `RustCore`/`FakeCore` bodies, if nothing else uses them (`grep -rn "setFeed\|setSendInput\|\.streams()\|device(id:" apps/ios` gives no output)
- Modify: `apps/ios/AnywayAudio/Screen/ScreenView.swift` (the destination)

**Interfaces:**
- Consumes: `ScreenData.devicePage`, `suggest`, `question`; `RouteCore.setName`, `setLocation`, `setPortName`; `ScreenModel.mode`.
- Produces: `DevicePageView(model:id:)`.

Drawing and behaviour (phone-device.html):
- A crumb, `Matrix / {name}`, as the back control.
- A `Device` block: facts in two columns, the label quiet. `Name` and `Location` are text fields with a 1 pt underline while Unlocked, and plain text while Locked.
- Location: while typing, `suggest(except: id, typed:)` lists under the field (a 1 pt `fg` rule above). Each row is 44 pt: `parent` muted, then `last`, then `in_use` (11 pt, quiet) at the right. A tap takes it.
- On submit, `question(except: id, typed:)`. When it gives a `Question`: the bold line `ask`, the quiet line `why`, then two 44 pt text buttons `take` and `keep`. Nothing is saved until one is chosen; with no question the typed text is saved. A blank text saves `""` (No location).
- `Inputs` and `Outputs` blocks: one column per `PortGroup` of `input_groups`/`output_groups`, headed `JACK`/`APP` with a 2 pt rule. Rows are 44 pt with the index muted and the name a field (Unlocked). `Also played to the speakers` is not drawn.
- `Sends` and `Receives` blocks: one row per `PageLine` of `send_lines`/`receive_lines`, `name` left and the mark and `words` right. A receive line opens its trace.
- Locked: no field is editable. Locking while a field is being edited puts the device's value back.
- Saves run off the main actor. A refusal shows in `lastProblem`.

- [ ] **Step 1: Write the failing tests** (`ScreenModelTests.swift`, with the model-side helpers `DevicePageState`):

```swift
@Test func aNearDuplicateIsAskedBeforeSaving() async { /* typed "FohBooth" on Laptop: question.ask == "Use FOH Booth?"; nothing in FakeCore.calls; take(): calls.last == "setLocation l FOH Booth" */ }
@Test func keepSavesWhatWasTyped() async { /* keep(): calls.last == "setLocation l FohBooth" */ }
@Test func lockedPagesAreReadOnlyAndLockingDropsAnEdit() async { /* editing name; toggleLock(): field back to "Laptop"; no setName call */ }
```

- [ ] **Step 2: Run** `./scripts/test.sh`. Expected: FAIL.
- [ ] **Step 3: Implement** the page, and delete what it replaces.
- [ ] **Step 4: Run** `./scripts/test.sh`, and in the Simulator open Laptop and type `Fo`, then `FohBooth` and submit. Expected: PASS, and it reads as phone-device.png and phone-device-duplicate.png.
- [ ] **Step 5: Commit** `feat(ios): the device page with Location (suggestions, near-duplicate question)`.

---

### Task 11: Screenshots against the mockups; README

**Files:**
- Create: `apps/ios/scripts/shots.sh`
- Modify: `apps/ios/AnywayAudio/App.swift` (launch arguments for each state), `apps/ios/README.md`

**Interfaces:**
- Consumes: everything above, with `-fake-core YES` (the sample system).
- Produces: `./scripts/shots.sh`. It builds for the Simulator (`SIM`, default `AnywayAudio Test`), boots it, and for each state launches the app with `xcrun simctl launch`, waits 2 s and runs `xcrun simctl io <sim> screenshot`. The shots go to `build/shots/<name>.png`, with the mockup PNGs' names:
  - `phone-matrix` (`-open-view matrix -open-callout vox-left`)
  - `phone-matrix-dark` (`xcrun simctl ui <sim> appearance dark` first)
  - `phone-trace` (`-open-trace listen-left`)
  - `phone-tree` (`-open-view tree`)
  - `phone-device` (`-open-device l -open-lock unlocked -open-typed Fo`)
  - `phone-device-duplicate` (`… -open-typed FohBooth -open-submit`)

  It then writes `build/shots/compare.html`, the page plan's side-by-side and 50 % overlay page, with the mockup PNGs by relative path from the repo, and prints its path.

How they are compared, by eye:
- Open `compare.html` and check each pair for:
  - the header (logo, link word, lock word, the 2 pt rule)
  - the switch row and the Alerts count in red
  - Listen Left/Right first under `This phone`, then the location rules (2 pt) and the device and kind rules (1 pt)
  - the sticky header heights and the corner words
  - the callout's place and three lines
  - the sheet's top and its Measured list
  - the tree's indents and its red on the first bad step only
  - the device page's 44 pt rows and the question
- Allowed differences, to note in the PR:
  - The Simulator's width (the iPhone 17's points, not the mockup's 390 pt) and the status bar.
  - SwiftUI's own sheet grabber.
  - The system font's metrics in place of the page's font stack.

- [ ] **Step 1: Write** the launch arguments in `App.swift` (read only when `-fake-core` is set, so they never act on a real system) and `shots.sh`.
- [ ] **Step 2: Run** (Mac) `cd apps/ios && ./scripts/build-core.sh && ./scripts/shots.sh`. Expected: six PNGs and `compare.html` in `build/shots/`.
- [ ] **Step 3: Check by eye** with `compare.html`, against the list above. A difference not on the allowed list is a bug: fix it in the task that owns it, and run again.
- [ ] **Step 4: README.** Describe the one screen: Matrix │ Tree, the lock (opens Locked), long press, the trace sheet, the Devices menu and Location. Name `scripts/shots.sh` beside `test.sh`.
- [ ] **Step 5: Whole check.** Run the Rust gates and `./scripts/test.sh`. Expected: PASS.
- [ ] **Step 6: Commit** `test(ios): the screens against the approved mockups (shots.sh, compare.html); README`.

---

## Self-review

**1. Spec coverage (section 10, "The iPhone app", and the phone mockups):**

| Spec / mockup item | Task |
|---|---|
| One screen, the three tabs go | 6 |
| Listen L and R the first two columns, the phone's own; patching to Listen is listening | 1, 2, 5 |
| Header: link state, the lock, Matrix │ Tree, Alerts as a count opening a sheet | 2 (`link_word`), 6 |
| Opens Locked; remembered | 2 (`lock_default`), 5 |
| Devices found, added by address or by code, from a menu | 6 |
| Grid: sticky row labels and column headers, pans both ways, 24 pt cells, 44 pt hit by row/column, tap nearest, long press shows names first | 7 |
| Rows Location → Device → Send; columns Location → Device → JACK │ APP; folds; summaries | 1 (Listen), page-screens 1, 7 |
| Trace as a sheet, Listen's measured stats in it | 2 (`listen_note`), 8 |
| Tree, problems only, from here | 9 |
| Device page pushed, Location with suggestions and the near-duplicate question, Inputs/Outputs JACK │ APP | page-screens 3 and 4, 2, 3, 10 |
| Alerts in Locked open their context | page-screens 4 (`opens`), 6 |
| One base: the alert list and device page are the page's, not a second copy | page-screens 4 |
| Mockups compared by eye | 11 |

**2. Step scan:**
- Rust steps name their signatures, rules and tests. Swift steps name each view's inputs, the mockup's sizes and words, and the model actions it calls.
- No Swift step decides a rule. The two pure Swift pieces, `GridGeometry` (touch geometry) and `measuredLabels` (the order of the stats shown), are drawing.

**3. Type consistency:**
- `ListenOptions`, `Ear` in `ColTarget`/`TraceFrom`/`Tap` and `ColChannel.title` (Task 1) are used by Tasks 2 and 7.
- `AlertItem` and `DevicePage` (page-screens Task 4) are used by Tasks 2, 4, 6 and 10.
- `RouteView`'s methods (Task 2) are what `RustScreenData` (Task 4) wraps.
- `ScreenModel`'s actions (Task 5) are what Tasks 6 to 10 call.

**4. Review Focus:** each of the five lines has a named test in its owning task (5, 7).

**5. Proportion:** the code blocks are tests and signatures. Views are given by their mockup and the sizes in mockups.css, not by SwiftUI bodies.

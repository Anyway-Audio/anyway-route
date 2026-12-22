# The routing page to the UX standard: Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** The routing page (`page/index.html`, `page.css`, `page.mjs`) draws the approved mockups: the lock word in the header, tabs Matrix · Tree · Clocks · Alerts, the matrix grouped Location → Device → JACK │ APP with location folds, red summaries and a focus picker, the trace as a panel (desktop) or a sheet (narrow and phone), the signal tree with problems only and from here, and the device page's Location field with suggestions and the near-duplicate question. The phone's picker list is retired: the phone page draws the matrix.

**Architecture:** Every rule comes from `anyway-route-core` through the page's WebAssembly module (`RouteView` and the JSON exports of the core-models plan). `page.mjs` only draws, handles input and keeps the browser's choices (lock, folds, focus). Where the mockups need words or a rule the core-models plan does not give, Tasks 1 to 4 add it to the core and its WASM export first. Task 4 also moves the page's alert list and device view (`alertList`, `engineDetail`) into the core, so the iPhone app uses the same ones: no logic exists twice. The mockups' markup and `mockups.css` are the contract: the page builds the same elements with the same classes, and the mockup CSS moves into `page.css`.

**Tech Stack:** Rust 1.95 (anyway-route-core, tools/anyway-route-page, wasm-bindgen `=0.2.130`), plain ES modules, Node 22 `node --test`, `scripts/page.sh`, `page/tests/e2e.mjs` (headless Chrome over DevTools or Firefox over WebDriver BiDi).

**Spec:** `docs/design/ux-standard.md` (sections 5 to 10 and 14). The approved mockups `docs/design/mockups/*.html`, `mockups.css` and `mockups/png/*.png` are the target, exactly, minus the dashed `.mock-note` paragraphs. Visual language: `docs/design/routing-page-v2.md` and today's `page/page.css`, unchanged. Core interfaces: `docs/design/plans/2026-12-21-ux-core-models.md` (Tasks 4 to 9: `matrix`, `fold`, `trace`, `tree`, `lock`, `location`, `status`, and `RouteView` in `tools/anyway-route-page/src/route.rs`). Location writes: `docs/design/plans/2026-12-21-ux-location-field.md` (DeviceRole served by Route).

## Global Constraints

- Starts after the core-models plan has merged (all 11 tasks) and Route serves SetDeviceRole (location-field plan Tasks 4 and 5). Branch `feat/ux-page-screens` from main; one PR at the end ("fewer, bigger PRs"). Commit messages end with the session's attribution lines.
- One base: `page.mjs` holds no rule for grouping, folding, summaries, focus, trace, the tree, locations, near-duplicates or what a tap means. It calls `RouteView` and the core's exports and draws what they return. A rule found missing is added to the core in Tasks 1 to 4 (or a new core task), never in JS. When this plan ends, `alertList` and `engineDetail` no longer exist in `page.mjs`.
- The look is v2's: one typeface, four sizes, two weights, the 8 px unit, hairlines, red only for "needs attention". No new colour, mark or icon. `mockups.css` moves into `page.css` rule for rule, minus `.mock-note` and the mockup-only `body[data-state]` rules. Inline `style=` attributes in the mockups become classes.
- Words are the mockups' and the core's, verbatim: `Locked`, `Unlocked`; the lock's titles `Locked: a tap looks; unlock to patch` and `Unlocked: a click patches; lock to look`; tabs `Matrix`, `Tree`, `Clocks`, `Alerts`; `Focus`, `All devices`; `Receive →`, `Send ↓`; `Trace`, `Close`; `Signal tree`, `Problems only`, `From here`, `Lost and late: the last 2 s.`; `Location`, `Locations in use`. "Send" and "Receive" everywhere; "Input" and "Output" only in the device page.
- Screens by width: phone below 700 px (`(max-width: 699px)`), narrow 700 to 1199 px, desktop 1200 px and up. Desktop: matrix with the trace panel at its right (`calc(38 * var(--u))`). Narrow and phone: the trace is the sheet. Phone: `body.phone`, tabs Matrix, Tree, then at the end Alerts and Clocks.
- Lock defaults: `Mode::default_for` through `core.lockDefault("phone" | "desktop")`. Phone (below 700 px) opens Locked, 700 px and up opens Unlocked. Each is remembered in `localStorage` as `anyway-route-lock-phone` and `anyway-route-lock-desktop` (`"locked"` or `"unlocked"`). Folds stay under `anyway-route-folded` (the core-models key formats). Focus is `anyway-route-focus`.
- Unlocking never changes anything by itself. Every question v2 asks before something goes silent stays.
- No level meter and no level column: the core's `NotMeasured` words (`—`) are drawn as `level —`, nothing else. "Also played to the speakers" is not drawn: no engine serves the speakers passthrough over AES70 yet.
- Accessibility as v2: every control is a `button`, `a` or form element in the Tab order with an `aria-label` where its text is not enough; the lock is a `button` with `aria-pressed` (true when Locked); tabs are links with `aria-current="page"`; the trace sheet is a `role="dialog" aria-modal="true"` that takes focus on its Close and gives it back to what opened it; Escape closes it and the panel.
- Names from the network are untrusted: put in the DOM as text only (`textContent`), never as HTML.
- Fixtures and examples use generic names only (Stagebox A, Console, Laptop, Amp rack, FOH Booth, Stage, House), addresses from 192.0.2.0/24.
- Every new `.rs`/`.mjs` file starts with `// SPDX-License-Identifier: AGPL-3.0-or-later` and `// Copyright (C) 2026 Chase Fiore`.
- Any change under `page/`, `tools/anyway-route-page/` or `crates/anyway-route-core/` is followed by `scripts/page.sh --embed` before its commit, and `scripts/page.sh --check` passes.
- Gates before each commit: `cargo test -p anyway-route-core -p anyway-route-page --locked`, `node --test page/tests/`, `cargo clippy --workspace --all-targets --locked -- -D warnings`.

## Review Focus

1. **Crossing 700 px or 1200 px during a visit** (a window resized, a phone turned). The panel becomes the sheet and back with the same trace open. The lock in force is kept and is saved for the new screen: resizing never unlocks. Pinned in Task 5 (`lockAfterResize keeps the mode in force`) and Task 8 (e2e "the trace moves from panel to sheet").
2. **What the browser kept is wrong or stale.** A lock value that is not one of the two words, a focus on a device that is gone, fold keys of devices no longer seen. Each falls back to the screen's default, "All devices", or is ignored, with no error. Pinned in Task 5 (`readLock`) and Task 7 (`readFocus`).
3. **The traced channel changes while the trace is open** (its route removed, its engine lost). The trace is drawn again from the core on every draw: it then says the core's note ("nothing connected", "not received anywhere") or marks the lost engine's step unknown, and stays open. The lit path follows. Pinned in Task 8 (e2e "a trace kept open while its route goes").
4. **Locking while a field is being edited or a question is open.** The edit is dropped (the field shows the engine's value again), nothing is written, and the question closes as "Keep". Pinned in Task 11 (e2e "locking drops an edit under way").
5. **A long or odd location** (255 bytes, a CJK name, `A//B`, only slashes). The header stays one cell wide per column, the name is cut with an ellipsis and whole in its `title`; blank ones read "No location". Pinned in Task 7 (e2e "a long location is cut, whole in its title") and the core's own tests.

---

## File structure

| File | Responsibility |
|---|---|
| `crates/anyway-route-core/src/view/matrix.rs`, `matrix/tests.rs` | locations grouped by their first level; `place` and `located` on devices (Task 1) |
| `crates/anyway-route-core/src/view/tree.rs`, `tree/tests.rs` | root name and count, tree folds, the "from here" summary, `names_run` (Task 1) |
| `crates/anyway-route-core/src/view/trace_view.rs` (+ `trace_view/tests.rs`) | the trace in the words the screens draw (Task 2) |
| `crates/anyway-route-core/src/view/lock.rs`, `lock/tests.rs` | `Crossing`: a crossing in words (Task 3) |
| `crates/anyway-route-core/src/view/location.rs`, `location/tests.rs` | `suggest` with counts, `question` (Task 3) |
| `crates/anyway-route-core/src/view/alerts.rs`, `device_page.rs` (+ tests) | the alert list and the device page, moved from page.mjs (Task 4) |
| `tools/anyway-route-page/src/route.rs`, `src/tests.rs`, `src/peer.rs` | the exports for Tasks 1 to 4; the snapshot fields Task 4 reads |
| `page/index.html` | header right side (link, lock), tabs, views, trace panel and sheet hosts |
| `page/page.css` | `mockups.css` rules moved in; phone and sheet rules |
| `page/page.mjs` | `alertList`, `engineDetail` deleted (Tasks 11, 12); `screenOf`, `readLock`, `lockAfterResize`, `tabOf`, `readFocus` (pure, exported); drawing of header, tabs, matrix, trace, tree, device page, alerts; `Peer.setRole`, `Network.setLocation`; the phone list deleted |
| `page/tests/screens.test.mjs` | the pure helpers above |
| `page/tests/core.test.mjs` | the new exports reach Node |
| `page/tests/e2e.mjs` | the new checks; screenshots named after the mockups; `compare.html` |
| `docs/routing-page.md`, `CHANGELOG.md` | what changed for a person |

---

### Task 1: Core: locations by their first level, and what the tree draws

The mockups group by a location's first level and show the rest before the device's name (`Rack B / Console` under FOH Booth). The tree draws a root's send name and channel count, folds, and a "from here" head the core-models tree does not give.

**Files:**
- Modify: `crates/anyway-route-core/src/view/matrix.rs`, `matrix/tests.rs`, `tree.rs`, `tree/tests.rs`, `view/fixtures.rs`
- Modify: `tools/anyway-route-page/src/route.rs` (nothing new: `RouteView.tree(optionsJson)` takes the new option), `src/tests.rs`

**Interfaces:**
- Consumes: `matrix::{matrix, Matrix, SendLocation, ReceiveLocation, SendDevice, ReceiveDevice}`, `location::{Location, NO_LOCATION}`, `tree::{tree, Tree, TreeLocation, Root, Branch, Leaf, TreeOptions, RootSide}`, `trace::Step` (core-models Tasks 3 to 7).
- Produces:
  - With `by_location`, `SendLocation` and `ReceiveLocation` are one per distinct first level (`Location.0[0]`), key `"l:{first level}"`, name the first level; "No location" last, key `"l:"`.
  - `SendDevice` and `ReceiveDevice` gain `place: String` (the levels after the first joined by `" / "`, `""` when none) and `located: String` (`Location::shown()` of the device: `"FOH Booth / Rack B"`, `"No location"`).
  - `Root` gains `name: String` (the send group's display name), `count: u16` (its channel count), `place: String`, `folded: bool`. `TreeLocation` gains `folded: bool`. `Branch` gains `place: String` (the receiving device's `located`, for its muted prefix).
  - `TreeOptions` gains `folds: BTreeSet<String>`: keys `"t:{location key}"` and `"t:{root key}"`. A folded location keeps its name and no roots; a folded root keeps its own step and no branches.
  - `Tree` gains `here: Option<Here>`, set with `from_here`:
    `pub struct Here { pub device: String, pub device_name: String, pub located: String, pub clock: String, pub receives: Vec<HereLine>, pub sends: Vec<HereLine> }`,
    `pub struct HereLine { pub words: String, pub step: Step }`. A receive line's words are `"{stream} → {names_run(outputs)}"` (`"Stage 1-8 → In 1-6"`), a send line's `"{send} · {n} ch"` (`"Console mix · 4 ch"`).
  - `pub fn names_run(names: &[String]) -> String`: names `"<p> <n>"` with one prefix `p` and consecutive `n` give `"<p> a-b"` (one name: itself); otherwise joined by `" · "`.

- [ ] **Step 1: Add the mockups' sample system** to `view/fixtures.rs` as `pub(crate) fn mockup_system() -> (Matrix, Vec<Device>)`, built `by_location: true, split_kind: true`. Tasks 2 to 4 and the iPhone plan use it. Ids are `s`, `c`, `l`, `amp` and `lobby`.
  - Stagebox A (`s`) at `Stage`: a sound device. It sends `Stage 1-8`, 8 ch (Kick, Snare, Hat, Bass DI, Guitar, Keys L, Keys R, Vox), and its outputs are Wedge 1 and Wedge 2.
  - Console (`c`) at `FOH Booth / Rack B`: a sound device. It sends `Console mix`, 4 ch (Main L, Main R, Wedge 1, Wedge 2), and its outputs are In 1 to In 8.
  - Laptop (`l`) at `FOH Booth`: a virtual card. Its inputs are Play L and Play R, and it sends `Laptop play`, 2 ch. Its outputs are Rec 1 to Rec 4.
  - Amp rack (`amp`) at `House`: outputs Main L, Main R, Fill L and Fill R. It holds a warn alert about its Console mix subscription.
  - Lobby speaker (`lobby`) at `House`: output Lobby.
  - Routes:
    - Stage 1-8 ch 1-6 to Console In 1-6, and ch 7-8 to Laptop Rec 3-4.
    - Console mix ch 1-2 to Amp rack Main L/R, with no sound arriving.
    - Console mix ch 1-2 to Laptop Rec 1-2, ch 1 to Lobby, and ch 3-4 to Stagebox A Wedge 1-2.
    - Laptop play 1-2 to Amp rack Fill L/R.
    - Every other receive is playing, and every send is sending.
  - Every engine's clock reads `locked`.
- [ ] **Step 2: Write the failing tests** (`matrix/tests.rs`, `tree/tests.rs`):

```rust
#[test]
fn a_location_groups_by_its_first_level_the_rest_is_the_place() {
    let ds = [located(engine("c", "Console"), "FOH Booth / Rack B"), located(engine("l", "Laptop"), "FOH Booth")];
    let m = matrix(&ds, &MatrixOptions { by_location: true, ..Default::default() });
    assert_eq!(m.receives.len(), 1);
    assert_eq!((m.receives[0].key.as_str(), m.receives[0].name.as_str()), ("l:FOH Booth", "FOH Booth"));
    let places: Vec<_> = m.receives[0].devices.iter().map(|d| (d.name.as_str(), d.place.as_str(), d.located.as_str())).collect();
    assert_eq!(places, [("Console", "Rack B", "FOH Booth / Rack B"), ("Laptop", "", "FOH Booth")]);
}

#[test]
fn names_run_shortens_a_run_and_joins_the_rest() {
    let n = |v: &[&str]| names_run(&v.iter().map(|s| s.to_string()).collect::<Vec<_>>());
    assert_eq!(n(&["In 1", "In 2", "In 3"]), "In 1-3");
    assert_eq!(n(&["In 7"]), "In 7");
    assert_eq!(n(&["Main L", "Main R"]), "Main L · Main R");
    assert_eq!(n(&["In 1", "In 3"]), "In 1 · In 3");
}

#[test]
fn a_root_says_its_send_and_count_and_folds() {
    let (m, ds) = mockup_system();
    let stage = |t: &Tree| t.locations.iter().find(|l| l.name == "Stage").cloned().expect("Stage");
    let r = stage(&tree(&m, &ds, &TreeOptions::default())).roots[0].clone();
    assert_eq!((r.name.as_str(), r.count), ("Stage 1-8", 8));
    let folded = tree(&m, &ds, &TreeOptions { folds: BTreeSet::from([format!("t:{}", r.key)]), ..Default::default() });
    let f = &stage(&folded).roots[0];
    assert!(f.folded && f.branches.is_empty());
}

#[test]
fn from_here_has_a_head_with_what_the_device_receives_and_sends() {
    let (m, ds) = mockup_system();
    let t = tree(&m, &ds, &TreeOptions { from_here: Some("c".into()), ..Default::default() });
    let h = t.here.expect("here");
    assert_eq!(h.receives.iter().map(|l| l.words.as_str()).collect::<Vec<_>>(), ["Stage 1-8 → In 1-6"]);
    assert_eq!(h.sends.iter().map(|l| l.words.as_str()).collect::<Vec<_>>(), ["Console mix · 4 ch"]);
}
```

In `tools/anyway-route-page/src/tests.rs`, add `a_tree_takes_folds_from_json`: `RouteView` with `{"byLocation":true}` and `tree(r#"{"folds":["t:l:Stage"]}"#)` gives a location with `"folded":true` and `"roots":[]`.
- [ ] **Step 3: Run** `cargo test -p anyway-route-core view::matrix view::tree && cargo test -p anyway-route-page --locked`. Expected: FAIL (fields `place`, `located`, `folds`, `here` and `names_run` not found).
- [ ] **Step 4: Implement** the fields and rules above in `matrix.rs` and `tree.rs`. Fold keys are `t:` plus the existing keys, so they cannot meet the matrix's `r:`/`c:` keys in the one stored set. Update the core-models tests that assumed one location per full path. Location order stays `location_order` (name order, "No location" last). The mockups' Stage-first order was the sample's, not a rule.
- [ ] **Step 5: Run** `cargo test -p anyway-route-core -p anyway-route-page --locked`. Expected: PASS.
- [ ] **Step 6: Embed, check, commit.** `scripts/page.sh --embed && scripts/page.sh --check`, then `git commit -m "feat(core): locations by their first level; the tree's root names, folds and from-here head"`.

---

### Task 2: Core: the trace in the words the screens draw

The trace panel and the sheet draw the same steps. Their headings, the words on each line, and which value opens what are one rule for the page and the app.

**Files:**
- Create: `crates/anyway-route-core/src/view/trace_view.rs`, `trace_view/tests.rs`
- Modify: `crates/anyway-route-core/src/view.rs` (`pub mod trace_view;`), `view/fixtures.rs`
- Modify: `tools/anyway-route-page/src/route.rs` (`RouteView.traceView(fromJson, optionsJson)`), `src/tests.rs`

**Interfaces:**
- Consumes: `trace::{trace, Trace, TraceFrom, Step, StepKind, Mark}`, `lock::{Target, ValueOf}`, `status::StatusKind`, `matrix::{Matrix, channel_kind, ChannelKind}`, `Device.alerts`.
- Produces (`Serialize`, camelCase; `TraceViewOptions` also `Deserialize, Default`):
  - `pub struct Said { pub words: String, pub opens: Option<Target>, pub at_ms: Option<u64> }`. A value that opens something is linked. With `at_ms` the screen draws that time in its own clock format in place of `words`.
  - `pub struct Line { pub parts: Vec<Said>, pub mark: Option<StatusKind>, pub problem: bool }` (`mark`: the state's square before the first part)
  - `pub struct StepView { pub kind: String, pub what: Vec<Said>, pub lines: Vec<Line>, pub dest: bool }` (`kind`: `"Jack"`, `"App"`, `"Send"`, `"Receive"` or `"Listen"`, drawn in small capitals)
  - `pub struct TraceSection { pub heading: String, pub steps: Vec<StepView> }`
  - `pub struct TraceView { pub what: String, pub sub: String, pub sections: Vec<TraceSection>, pub tools: Vec<Said>, pub note: String, pub rows: Vec<String>, pub cols: Vec<String> }`
  - `pub struct TraceViewOptions { pub phone: bool }`
  - `pub fn trace_view(m: &Matrix, devices: &[Device], from: &TraceFrom, o: &TraceViewOptions) -> TraceView`

Rules the tests fix (the mockups' words: desktop-matrix.html, desktop-matrix-locked.html, phone-trace.html):
- **From a send channel:** `what` `"{send} · {n} {channel name}"` (`"Console mix · 1 Main L"`), `sub` `"{located} / {device}, downstream: {k} receive"` + `"s"` when k ≠ 1. Sections: `"Starts"` (Input, Send), then one per line, headed `"{i} · {receiver located} / {receiver}"` (Receive, Output).
- **From a receive:** `what` `"{send} {n} → {device} {output name}"` (`"Console mix 1 → Amp rack Main L"`), `sub` `"{located} / {device}, upstream to where the sound starts"`. Sections `"Starts"` (Input, Send), `"Ends"` (Receive, Output), and `"Also from {send} {n}"`, holding the other receives of that send channel, each a Receive step with only its device name and its state. `tools`: `"Open {device}"` (opens `DeviceName`), and `"Alert"` when an alert of that device is about that subscription (opens its `ValueOf::Alert`).
- **Steps:**
  - Input: kind from the sending device's `channel_kind`. What: `"{device} in {n} · {port}"`, the device's name linked to `DeviceName`. Line: `"level —"`.
  - Send: what `"{send} · channel {n}"`, the send's name linked to `ValueOf::Send` unless the trace is from that send. Line: the mark and the state words in lower case, linked to `ValueOf::Send`, then `" · clock "` and the clock state linked to `ValueOf::Clock`.
  - Receive, playing: what `"{device} · {stream} {channel_ranges}"`, linked to `DeviceName`. Lines `"playing · {lost} lost · {late} late"` and `"clock {state}"`.
  - Receive, a problem: line 1 is the state words, `problem: true`, linked to `ValueOf::Receive`. With `NoSound`, line 2 is `"0 received in 2 s · since "` followed by a `Said` with the alert's `at_ms`, linked to that alert. Then `"clock {state}"`. Then, when the device has other receives, `"its other receive, {name}: {words}"` (`"receives"` when more than one, joined by `", "`), each state linked to its `ValueOf::Receive`.
  - Output: kind from the receiving device's `channel_kind`. What: `"{device} out {n} · {port}"`. Line: `"level —"`, or `"after a problem"` when its mark is `AfterProblem`. `dest: true`.
  - Listen: kind `"Listen"`, what `"Left · this phone"` or `"Right · this phone"`, line: the mark, the state words in lower case, `" · packet-timed"`. `dest: true`.
- **`phone: true`:** `what` and `sub` are `""`. A trace of one line is one section headed `""`. The first step's first line gets the start device's first location level and `" · "` before it (`"Stage · level —"`). Otherwise as above.
- `rows`, `cols` and `note` are the `Trace`'s.

- [ ] **Step 1: Write the failing tests** with Task 1's `mockup_system()`. `dest_of(&ds, id)` (add it to the fixtures) gives a device's first send's destination.

```rust
fn words(s: &[Said]) -> String { s.iter().map(|x| x.words.as_str()).collect() }

#[test]
fn from_a_receive_it_starts_ends_and_says_what_else_the_send_feeds() {
    let (m, ds) = mockup_system();
    let v = trace_view(&m, &ds, &TraceFrom::Receive { device: "amp".into(), output: 1 }, &TraceViewOptions::default());
    assert_eq!(v.what, "Console mix 1 → Amp rack Main L");
    assert_eq!(v.sub, "House / Amp rack, upstream to where the sound starts");
    assert_eq!(v.sections.iter().map(|s| s.heading.as_str()).collect::<Vec<_>>(), ["Starts", "Ends", "Also from Console mix 1"]);
    let rx = &v.sections[1].steps[0];
    assert_eq!((rx.kind.as_str(), words(&rx.what).as_str()), ("Receive", "Amp rack · Console mix 1-2"));
    assert!(rx.lines[0].problem && rx.lines[0].mark == Some(StatusKind::NoSound));
    assert_eq!(words(&v.sections[1].steps[1].lines[0].parts), "after a problem");
    assert_eq!(words(&v.tools), "Open Amp rackAlert");
}

#[test]
fn from_a_send_each_receive_is_a_numbered_section() {
    let (m, ds) = mockup_system();
    let v = trace_view(&m, &ds, &TraceFrom::Send { name: "Console mix".into(), destination: dest_of(&ds, "c"), channel: 1 }, &TraceViewOptions::default());
    assert_eq!(v.what, "Console mix · 1 Main L");
    assert_eq!(v.sub, "FOH Booth / Rack B / Console, downstream: 3 receives");
    assert_eq!(v.sections[1].heading, "1 · House / Amp rack");
}

#[test]
fn a_value_opens_what_it_comes_from() {
    let (m, ds) = mockup_system();
    let v = trace_view(&m, &ds, &TraceFrom::Receive { device: "amp".into(), output: 1 }, &TraceViewOptions::default());
    let send = &v.sections[0].steps[1];
    let clock = send.lines[0].parts.iter().find(|p| p.words == "locked").expect("clock");
    assert_eq!(clock.opens, Some(Target::Value { of: ValueOf::Clock { device: "c".into() } }));
}

#[test]
fn on_the_phone_the_first_step_says_where_and_there_is_no_title() {
    let (m, ds) = mockup_system();
    let v = trace_view(&m, &ds, &TraceFrom::Send { name: "Stage 1-8".into(), destination: dest_of(&ds, "s"), channel: 8 }, &TraceViewOptions { phone: true });
    assert_eq!((v.what.as_str(), v.sub.as_str()), ("", ""));
    assert_eq!(words(&v.sections[0].steps[0].lines[0].parts), "Stage · level —");
}
```

Add `a_trace_view_from_json` to `tools/anyway-route-page/src/tests.rs`: `traceView(r#"{"type":"receive","device":"amp","output":1}"#, "{}")` parses, and its `what` is the line above.
- [ ] **Step 2: Run** `cargo test -p anyway-route-core view::trace_view`. Expected: FAIL (module not found).
- [ ] **Step 3: Implement** `trace_view` on top of `trace` (no second walk). The clock state words are the ones the trace's `Step.clock` carries.
- [ ] **Step 4: Run** `cargo test -p anyway-route-core -p anyway-route-page --locked`. Expected: PASS.
- [ ] **Step 5: Embed, check, commit** `feat(core): the trace in the screens' words (sections, links, phone form)`.

---

### Task 3: Core: a crossing in words, location suggestions with counts, the near-duplicate question

**Files:**
- Modify: `crates/anyway-route-core/src/view/lock.rs`, `lock/tests.rs`, `location.rs`, `location/tests.rs`
- Modify: `tools/anyway-route-page/src/route.rs`, `src/tests.rs`; `page/tests/core.test.mjs`

**Interfaces:**
- Consumes: `lock::{tap, Mode, Target, Tap, Open}`, `location::{Location, in_use, near_duplicate, normal, location_order}`.
- Produces:
  - `pub struct Crossing { pub from: String, pub to: String, pub state: String, pub then: String, pub label: String, pub short: String }`, and `pub fn crossing(m: &Matrix, devices: &[Device], mode: Mode, row: &str, col: &str) -> Option<Crossing>`. This holds the callout's three lines, the `aria-label`/`title`, and the status line's words:
    - `from`: `"{device} · {send} · {n} {channel}"`
    - `to`: `"→ {receiver} {output}"`, or `"→ Listen Left"` / `"→ Listen Right"`
    - `state`: the route's words, or `"Off"` when there is no route
    - `then`: `"let go to trace"` when the tap opens a trace; Unlocked, `"let go to connect"` or `"let go to disconnect"`; `"cannot route: {why}"` for `Tap::Nothing`
    - `label`: v2's `"{device} channel {n} to {receiver} {output}, on, {state}"` (`"off"` when there is no route)
    - `short`: `"{send} {n} → {receiver} {output}"` (`"Laptop play 1 → Amp rack Fill L"`)
  - `pub struct Suggestion { pub text: String, pub parent: String, pub last: String, pub in_use: String }` and `pub fn suggest(devices: &[Device], except: &str, typed: &str) -> Vec<Suggestion>`. This replaces the core-models `suggestions` as the screens' call; `suggestions` stays as its building block.
    - Every in-use location, and each of its prefixes, whose level at the typed depth matches the typed level by `normal()` prefix, under finished levels matched as `suggestions` matches them. Distinct, in `location_order`.
    - `parent` is the levels before the last with `" / "` after them, drawn muted. `last` is the last level.
    - `in_use` is `"1 device"` or `"{n} devices"`, counting the devices at or below that path, not `except`.
    - Typing `"Fo"` with Laptop at `FOH Booth` and Console at `FOH Booth / Rack B` suggests `FOH Booth` (2 devices) then `FOH Booth / Rack B` (1 device), as phone-device.html draws.
  - `pub struct Question { pub ask: String, pub why: String, pub take: String, pub keep: String, pub text: String }` and `pub fn question(devices: &[Device], except: &str, typed: &str) -> Option<Question>`: `near_duplicate` over `in_use` without `except`. `ask` is `"Use {text}?"`, `why` `"In use by {in_use}"`, `take` `"Use {text}"`, `keep` `"Keep {typed shown}"`. `None` when there is no near duplicate, or when `typed` is blank.
  - WASM (`route.rs`): `RouteView.crossing(mode, row, col)` → JSON or `null`; `locationSuggest(peersJson, except, typed)`; `locationQuestion(peersJson, except, typed)` → JSON or `null`; `lockDefault(screen)` → `"locked"` or `"unlocked"` (`screen` is `"phone"` or `"desktop"`).

- [ ] **Step 1: Write the failing tests:**

```rust
#[test]
fn a_crossing_says_its_names_and_what_letting_go_does() {
    let (m, ds) = mockup_system();
    let row = row_key("Stage 1-8", &dest_of(&ds, "s"), 8);
    let c = crossing(&m, &ds, Mode::Locked, &row, &col_key("l", 4)).expect("crossing");
    assert_eq!(c.from, "Stagebox A · Stage 1-8 · 8 Vox");
    assert_eq!(c.to, "→ Laptop Rec 4");
    assert_eq!(c.then, "let go to trace");
    assert_eq!(crossing(&m, &ds, Mode::Unlocked, &row, &col_key("l", 4)).unwrap().then, "let go to disconnect");
    assert_eq!(crossing(&m, &ds, Mode::Unlocked, &row, &col_key("c", 8)).unwrap().then, "let go to connect");
    assert!(crossing(&m, &ds, Mode::Locked, "nope", "nope").is_none());
}

#[test]
fn suggestions_are_paths_in_use_with_how_many_devices() {
    let ds = [located(engine("c", "Console"), "FOH Booth / Rack B"), located(engine("l", "Laptop"), "FOH Booth"), located(engine("s", "Stagebox A"), "Stage")];
    let s = suggest(&ds, "x", "Fo");
    assert_eq!(s.iter().map(|x| (x.text.as_str(), x.in_use.as_str())).collect::<Vec<_>>(),
        [("FOH Booth", "2 devices"), ("FOH Booth / Rack B", "1 device")]);
    assert_eq!((s[1].parent.as_str(), s[1].last.as_str()), ("FOH Booth / ", "Rack B"));
}

#[test]
fn the_question_names_the_location_in_use_and_how_to_keep_ones_own() {
    let ds = [located(engine("c", "Console"), "FOH Booth / Rack B"), located(engine("l", "Laptop"), "FOH Booth"), engine("n", "New")];
    let q = question(&ds, "n", "FohBooth").expect("question");
    assert_eq!((q.ask.as_str(), q.why.as_str(), q.take.as_str(), q.keep.as_str()),
        ("Use FOH Booth?", "In use by 2 devices", "Use FOH Booth", "Keep FohBooth"));
    assert!(question(&ds, "n", "FOH Booth").is_none());
    assert!(question(&ds, "n", "   ").is_none());
}
```

In `page/tests/core.test.mjs` add: `glue.lockDefault("phone") === "locked"`, `glue.lockDefault("desktop") === "unlocked"`, and `JSON.parse(glue.locationQuestion(peers, "n", "FohBooth")).ask === "Use FOH Booth?"`, with `peers` the snapshots of the three engines above.
- [ ] **Step 2: Run** `cargo test -p anyway-route-core view::lock view::location`. Expected: FAIL.
- [ ] **Step 3: Implement** `crossing`, `suggest` and `question` and the four exports. `crossing` reads `tap` for `then`, so the words cannot disagree with what a tap does.
- [ ] **Step 4: Run** `cargo test -p anyway-route-core -p anyway-route-page --locked`, `scripts/page.sh --embed`, `node --test page/tests/`. Expected: PASS.
- [ ] **Step 5: Check, commit** `feat(core): a crossing in words; location suggestions with counts; the near-duplicate question`.

---

### Task 4: Core: the alert list and the device page, moved from page.mjs

The page's `alertList` (page.mjs 1210-1245) and `engineDetail` (2363-2503) move into the core with their words unchanged. Tasks 11 and 12 delete the JS copies, and the iPhone app uses the same functions. What the browser alone keeps (the alert book, cutoffs, trusted leaders) stays in `page.mjs`: it is the browser's storage, not a rule.

**Files:**
- Create: `crates/anyway-route-core/src/view/alerts.rs`, `alerts/tests.rs`, `device_page.rs`, `device_page/tests.rs`
- Modify: `crates/anyway-route-core/src/view.rs` (`pub mod alerts; pub mod device_page;`, the new `Device` fields), `view/fixtures.rs` (the alert on Amp rack is already in `mockup_system`)
- Modify: `tools/anyway-route-page/src/peer.rs` (the new snapshot fields), `src/route.rs` (`RouteView.alerts()`, `RouteView.devicePage(id)`), `src/tests.rs`; `page/page.mjs` (`peerSnapshot` sends the new fields; nothing else yet)

**Interfaces:**
- Consumes: `Device.{alerts, device_states, states, info, ports, reachable, clock}`, `lock::{Target, ValueOf}`, `matrix::{Matrix, channel_kind}`, `status::{sub_status, send_text, Status}`, `location::Location`, `view::{ports_of, sends_of, subscriptions_of, display_name, address_host}`, `tree::channel_ranges`.
- Produces, in `view`: `Device` gains `model: String`, `version: String`, `access: Option<Access>` (`pub struct Access { pub role: u8, pub locked: bool }`), `web_url: String`, `metrics_url: String`, `operational: Option<u8>` and `acknowledged: Vec<(u64, String)>` (seq, text). Each is filled by the page's snapshot (`identity.model`, `identity.version`, `access`, `webUrl`, `metricsUrl`, `operational`, `acknowledgedAlerts`) and left at `Default` by a reader that does not read it.
- Produces, in `view::alerts` (`Serialize`, camelCase):
  - `pub struct AlertItem { pub seq: u64, pub key: String, pub id: String, pub engine_id: String, pub engine_key: String, pub engine: String, pub engine_keeps: bool, pub acked: bool, pub level: String, pub text: String, pub since_ms: u64, pub about: String, pub subscription: Option<u32>, pub opens: Target }`. These are `alertList`'s fields, unchanged in meaning; `level` is `"fail"`, `"warn"` or `"info"`.
  - `opens` is `Target::Value { of: ValueOf::Alert { device: engine_key, id: key, subscription, send: None } }`.
  - `pub fn alert_list(devices: &[Device]) -> Vec<AlertItem>`: reachable devices only, fail first, then newest. `about` is the subscription's name, else `"subscription {id}"` (D1 gives `"(no name)"` for a blank name), else `"patch file"`, `"network"` or `"clock"` by kind.
- Produces, in `view::device_page` (`Serialize`, camelCase):
  - `pub struct Fact { pub label: String, pub value: String, pub href: Option<String>, pub problem: bool }`
  - `pub struct PortGroup { pub kind: String, pub ports: Vec<Port> }` (`kind` `"Jack"` or `"App"`)
  - `pub struct PageLine { pub name: String, pub words: String, pub mark: Option<StatusKind>, pub opens: Option<Target> }`
  - `pub struct DevicePage`. It holds every field `engineDetail` returns today, with the same meaning:
    - `name`, `can_operate`, `can_administer`, `why`, `admin_why`, `fault`
    - `facts: Vec<Fact>`: Model, Version, Device ID, Address, Page, Metrics, Uptime, State, Access, and Patch when pinned
    - `sends` and `receives` with their pick, channel, destination, state and label fields
    - `inputs`, `outputs`, `settable`, `alerts`

    It also holds:
    - `id: String`, `location: String` (`role` as read, `""` for none), `located: String`
    - `input_groups: Vec<PortGroup>` and `output_groups: Vec<PortGroup>`: one group of the device's kind; a second only when the core one day knows a port's kind
    - `card: String`: `"Virtual card, {i} in, {o} out"` (App), `"Sound device, {i} in, {o} out"` (Jack), `"—"` while not read
    - `send_lines` and `receive_lines: Vec<PageLine>`, the app's one-line form. A send line reads `"{n} ch · {kind} {ranges} · {Send words}"` (`"2 ch · App 1-2 · Sending"`). A receive line reads `"{Status words} → {kind} {output ranges}"` (`"Playing → App 3-4"`) and opens its trace. Both are in name order.
  - `pub fn device_page(m: &Matrix, devices: &[Device], id: &str) -> Option<DevicePage>`. `None` for a device that is not an engine, as `engineDetail` gives `null`.
- Produces, WASM: `RouteView.alerts()` → `[AlertItem]`; `RouteView.devicePage(id)` → `DevicePage` or `null`.

- [ ] **Step 1: Port the tests first.** Every `alertList` and `engineDetail` case in `page/tests/view.test.mjs` and `device.test.mjs` gets a Rust twin in `alerts/tests.rs` and `device_page/tests.rs`, with the same fixtures and expected words. Add:

```rust
#[test]
fn alerts_are_fail_first_then_newest_and_open_their_context() {
    let (_, ds) = mockup_system(); // Amp rack: a warn alert about its Console mix subscription
    let a = alert_list(&ds);
    assert_eq!((a[0].engine.as_str(), a[0].about.as_str()), ("Amp rack", "Console mix"));
    assert!(matches!(&a[0].opens, Target::Value { of: ValueOf::Alert { subscription: Some(_), .. } }));
}

#[test]
fn a_device_page_says_its_card_ports_by_kind_and_its_streams_in_words() {
    let (m, ds) = mockup_system();
    let p = device_page(&m, &ds, "l").expect("Laptop");
    assert_eq!((p.location.as_str(), p.card.as_str()), ("FOH Booth", "Virtual card, 2 in, 4 out"));
    assert_eq!(p.output_groups.iter().map(|g| g.kind.as_str()).collect::<Vec<_>>(), ["App"]);
    assert_eq!(p.send_lines[0].words, "2 ch · App 1-2 · Sending");
    assert_eq!(p.receive_lines.iter().map(|r| (r.name.as_str(), r.words.as_str())).collect::<Vec<_>>(),
        [("Console mix", "Playing → App 1-2"), ("Stage 1-8", "Playing → App 3-4")]);
}
```

In `tools/anyway-route-page/src/tests.rs`, add `alerts_and_a_device_page_from_json`. A snapshot with `acknowledgedAlerts` gives `"acked":true` on that alert, and `devicePage` of a non-engine is `null`.
- [ ] **Step 2: Run** `cargo test -p anyway-route-core view::alerts view::device_page && cargo test -p anyway-route-page --locked`. Expected: FAIL (modules not found).
- [ ] **Step 3: Implement** both, reusing `alerts_of`, `ports_of`, `sends_of`, `sub_status`, `send_text`, `channel_ranges` and `display_name`. Port the words from page.mjs verbatim (`ACCESS_WORDS`, `OPERATIONAL`, `formatUptime`, `WHY` reasons), each with a comment naming its page.mjs line.
- [ ] **Step 4: Run** `cargo test -p anyway-route-core -p anyway-route-page --locked`, `scripts/page.sh --embed`, `node --test page/tests/`. Expected: PASS (the JS copies are still there and still pass).
- [ ] **Step 5: Check, commit** `feat(core): the alert list and the device page, moved from page.mjs (words unchanged)`.

---

### Task 5: The header's lock, the tabs, and the screens by width

**Files:**
- Modify: `page/index.html` (header `.right` with `#link` and `button#lock.lock`; `nav.tabs#tabs`; `#overview` split into `section#view-matrix`, `#view-tree`, `#view-clocks`, `#view-alerts`), `page/page.css` (the header, tabs and `.side` rules of `mockups.css`), `page/page.mjs`
- Create: `page/tests/screens.test.mjs`

**Interfaces:**
- Consumes: `core.lockDefault(screen)` (Task 3).
- Produces (exported from `page.mjs`, pure):
  - `screenOf(width: number) -> "phone" | "narrow" | "desktop"` (below 700, below 1200, else)
  - `lockKey(screen) -> "anyway-route-lock-phone" | "anyway-route-lock-desktop"` (narrow and desktop share the desktop key)
  - `readLock(stored: string | null, screen) -> "locked" | "unlocked"`: the stored word when it is one of the two, else `core.lockDefault(screen === "phone" ? "phone" : "desktop")`
  - `lockAfterResize(current, from, to) -> "locked" | "unlocked"`: always `current`. It is a function so the rule is named and tested in one place.
  - `tabOf(hash: string) -> "matrix" | "tree" | "clocks" | "alerts"`: `#tree`, `#clocks`, `#alerts`, else `"matrix"`. A device route (`#device=…`) is not a tab; `deviceRoute` keeps parsing it.
- Produces (in `start()`): `let mode` (`"locked"` | `"unlocked"`), set at start from `readLock(kept(lockKey(screen)), screen)`. `document.body.classList` holds `locked` while Locked and `phone` below 700 px. `setMode(m)` saves to the current screen's key and redraws.

Drawing (the mockups' markup, desktop-matrix.html and phone-matrix.html):
- The lock is `<button type="button" class="lock" aria-pressed="…" title="…">Locked</button>`, with the word and the title from the Global Constraints.
- Tabs: desktop and narrow are `Matrix`, `Tree`, `Clocks`, `Alerts`. On the phone they are `Matrix` and `Tree`, then `<span class="end">` holding `Alerts` and `Clocks`. The current tab has `aria-current="page"`.
- `Alerts` carries `<span class="count red">{n}</span>` when standing alerts are more than 0.
- `p.status` moves under the tabs. The Matrix tab holds the routing block, orphans, "Pair a phone" and the notes. The Alerts tab holds the alerts and events blocks. The Clocks tab holds the clocks block.

- [ ] **Step 1: Write the failing tests** in `screens.test.mjs` (`import "./core.mjs"` first):

```js
test("the screen is told by width at 700 and 1200 px", () => {
  assert.deepEqual([390, 699, 700, 1199, 1200].map(screenOf), ["phone", "phone", "narrow", "narrow", "desktop"]);
});
test("readLock keeps a stored word and otherwise opens the phone locked, the rest unlocked", () => {
  assert.equal(readLock("unlocked", "phone"), "unlocked");
  assert.equal(readLock(null, "phone"), "locked");
  assert.equal(readLock("yes", "desktop"), "unlocked");
  assert.equal(readLock(null, "narrow"), "unlocked");
  assert.equal(lockKey("narrow"), "anyway-route-lock-desktop");
});
test("lockAfterResize keeps the mode in force", () => {
  assert.equal(lockAfterResize("locked", "phone", "desktop"), "locked");
  assert.equal(lockAfterResize("unlocked", "desktop", "phone"), "unlocked");
});
test("tabOf reads the address, a device route is no tab", () => {
  assert.deepEqual(["", "#tree", "#clocks", "#alerts", "#nope", "#device=engine%3Aws"].map(tabOf), ["matrix", "tree", "clocks", "alerts", "matrix", "matrix"]);
});
```

- [ ] **Step 2: Run** `node --test page/tests/screens.test.mjs`. Expected: FAIL (`screenOf` is not exported).
- [ ] **Step 3: Implement** the helpers and the drawing above. The `narrow` media query listener is replaced by one listener on `(max-width: 699px)` and one on `(max-width: 1199px)`. Each calls `lockAfterResize` and saves the result under the new screen's key. Clicking the lock toggles `mode`. Keyboard: the lock and the tabs are in the Tab order before the status line.
- [ ] **Step 4: Run** `node --test page/tests/` and `scripts/page.sh --embed && scripts/page.sh --check`. Expected: PASS.
- [ ] **Step 5: Commit** `feat(page): the lock in a word, remembered per screen; tabs Matrix, Tree, Clocks, Alerts`.

---

### Task 6: The matrix grouped by location, JACK │ APP, location folds, red summaries

**Files:**
- Modify: `page/page.mjs` (`buildView` options, `rowsOf`/`columnsOf` adapters, `buildMatrix`, `updateMatrix`, `deviceHead`), `page/page.css` (the matrix rules of `mockups.css`), `page/tests/view.test.mjs`, `page/tests/matrix-css.test.mjs`

**Interfaces:**
- Consumes: `new core.RouteView(peers, '{"byLocation":true,"splitKind":true}')`; `rows(folds)`, `columns(folds)` (`DrawnRow`/`DrawnColumn` with `Location` entries), `summary(rows, cols)` → `{on, problem}` (core-models Task 5); `place` and `located` (Task 1).
- Produces: `buildView(...)` takes `{ byLocation = true, splitKind = true }`, passed through to the core. The draw code reads `DrawnRow`/`DrawnColumn` types `location` as well.

Markup the tests and the eye check against (desktop-matrix.html):
- `thead` has four rows, `tr.h-loc`, `tr.h-device`, `tr.h-block` and `tr.h-channel`, with the corner cells `th.corner.c0` to `c3`. `c2` holds `<span class="axis">Receive →</span>` and `c3` holds `Send ↓`.
- An unfolded location column header is `<th colspan=n scope="colgroup">` holding a `button.fold` with `aria-expanded="true"`, the chevron `▾` and the name. The mockup draws a span; it is a button, so it can be reached by keyboard, with the same look.
- A folded location is one column: its `h-loc` cell holds `button.fold` with `▸` and `aria-expanded="false"`; its device row cell is `th.locname` with the name on end; then `th.blk`, then `th.ch.folded`, with summary cells under it.
- The device header is `<a class="dev fold-name">` with `<span class="pre">{place} / </span>` when `place` is not empty, and the title `"{located} / {name}"`. The block header `th.blk` holds `<span class="vb">JACK</span>` or `APP`.
- Rules: `bl-loc` where a location begins, `bl-dev` where a device begins, `bl-grp` where a second block of one device begins.
- Row headers are `tr.loc`, `tr.device`, `tr.group` and `tr.channel`. A location row is `th.rh[scope=rowgroup]` with `button.fold` (`aria-expanded`), then `td.rule[colspan]`.
- A summary cell is `td.sum` while `on`, and `td.sum.prob` while `problem`.
- The location fold keys are the core's (`r:l:…`, `c:l:…`), kept in the same `folded` set.

- [ ] **Step 1: Write the failing tests.** In `view.test.mjs`:

```js
test("rows and columns are grouped by location, the first level, with No location last", () => {
  const a = located(engine("ws://192.0.2.11:8080/", "Console", { /* sends Console mix */ }), "FOH Booth / Rack B");
  const b = engine("ws://192.0.2.12:8080/", "Laptop");
  const v = buildView([a, b]);
  const cols = JSON.parse(v.core.columns("[]"));
  const rows = JSON.parse(v.core.rows("[]"));
  assert.deepEqual(rows.filter((r) => r.type === "location").map((r) => r.name), ["FOH Booth", "No location"]);
  assert.equal(v.receives.find((d) => d.name === "Console").place, "Rack B");
  assert.ok(JSON.parse(v.core.columns(JSON.stringify(["c:l:FOH Booth"]))).some((c) => c.type === "location" && c.name === "FOH Booth"));
});
```

`located(peer, role)` sets `peer.role` (add it to the test helpers). In `matrix-css.test.mjs`:

```js
test("the location, device and kind rules are 2, 1 and 1 px", () => {
  assert.match(rule(".matrix .bl-loc")["border-left"], /^2px solid var\(--rule\)/);
  assert.match(rule(".matrix .bl-dev,\n.matrix .bl-grp")["border-left"], /^1px solid var\(--rule\)/);
});
test("a problem inside a folded group is a red dot, nothing else", () => {
  assert.equal(rule(".matrix td.sum.prob::after").background, "var(--red)");
});
```

- [ ] **Step 2: Run** `node --test page/tests/`. Expected: FAIL.
- [ ] **Step 3: Implement.** Pass the options through. Draw the markup above from `rows`/`columns`. Move the matrix part of `mockups.css` into `page.css`, keeping v2's cell sizes and the e2e `SQUARES` check true. `updateMatrix` sets `td.sum.prob` from `summary(...).problem`.
- [ ] **Step 4: Run** `node --test page/tests/`, `scripts/page.sh --embed && scripts/page.sh --check`. Expected: PASS.
- [ ] **Step 5: Commit** `feat(page): the matrix by location, JACK and APP, location folds, red summaries`.

---

### Task 7: Locked and Unlocked in the matrix; the focus picker

**Files:**
- Modify: `page/page.mjs` (`clickCell`, row and column channel names, device-name links, `buildMatrix`'s side cell), `page/page.css`, `page/tests/screens.test.mjs`

**Interfaces:**
- Consumes: `RouteView.tap(mode, targetJson)` → `Tap` (core-models Task 8); `RouteView.crossing(mode, row, col)` (Task 3); `RouteView.focus(device)` → `RouteView`.
- Produces:
  - `readFocus(stored: string | null, devices: string[]) -> string`: the stored device key when it is in `devices`, else `""` (All devices).
  - In `start()`: `let focus` (a device key or `""`), kept in `anyway-route-focus`. `openTrace(from)` (Task 8) and `openDevice(key, editable)` are called by the tap results.

Behaviour:
- A crosspoint `button.x` click calls `tap(mode, {type: "cell", row, col})`. `Tap::Plan` runs as today. `Tap::Open` with `Trace` calls `openTrace(from)`, and with `Device` calls `openDevice`. `Tap::Nothing` says its `why` in the status line.
- A cell's `aria-label` and `title` are `crossing(...).label`. The status line after a plan reads `"{short} · done"`, as v2 words an outcome.
- A channel's row name and its column name are `button.name` elements styled as the mockups' text. A row name opens `Trace { Send }` and a column name opens `Trace { Receive }`, in either mode.
- A device name (`a.dev`) calls `tap(mode, {type: "deviceName", device})`, which opens the device page, read-only while Locked.
- Focus (desktop and narrow only): `.side` under the Matrix heading holds `<label for="focus">Focus</label><select id="focus">`. Its options are `All devices`, then every device in the matrix in its order. A choice draws `focus(device)` in place of the whole matrix and is kept. While Locked the select is `disabled`, as desktop-matrix-locked.html draws it.
- `.block.with-trace` is the block's class on desktop while a trace is open.

- [ ] **Step 1: Write the failing test** (`screens.test.mjs`):

```js
test("readFocus keeps a device still seen, else all devices", () => {
  assert.equal(readFocus("ws://192.0.2.12:8080/", ["ws://192.0.2.11:8080/", "ws://192.0.2.12:8080/"]), "ws://192.0.2.12:8080/");
  assert.equal(readFocus("ws://192.0.2.99:8080/", ["ws://192.0.2.11:8080/"]), "");
  assert.equal(readFocus(null, []), "");
});
```

Add e2e checks to `page/tests/e2e.mjs` after step 7 (folding):
- "locked, a crosspoint opens its trace and changes nothing": lock, click a cell with a route, read the engines' routes (unchanged), and `aside.trace` is shown.
- "unlocked, a crosspoint patches as before": steps 1 to 4 unchanged.
- "the focus narrows to a device and what it is connected to": pick Engine B in `#focus`, and the row device names are B's own and its feeds.
- "a long location is cut, whole in its title": set Engine C's location to 120 two-byte characters plus `" / Rack B"` (SetDeviceRole over the test's own controller), and the `h-loc` cell's `title` holds it whole while the `SQUARES` check still passes.
- [ ] **Step 2: Run** `node --test page/tests/screens.test.mjs`. Expected: FAIL.
- [ ] **Step 3: Implement** the behaviour above.
- [ ] **Step 4: Run** `node --test page/tests/`, then build and run e2e. Run `scripts/page.sh target/page && cargo build -p anyway-route-cli --locked`, then `CHROME=<chrome> ANYWAY_ROUTE=target/debug/anyway-route PAGE=target/page node page/tests/e2e.mjs`. Expected: every check passes.
- [ ] **Step 5: Embed, check, commit** `feat(page): Locked looks, Unlocked patches; channel names trace; focus on a device`.

---

### Task 8: The trace: panel on the desktop, sheet below 1200 px

**Files:**
- Modify: `page/index.html` (`<aside class="trace" id="trace" aria-label="Trace" hidden>` inside the matrix block; `<div class="scrim" id="scrim" hidden>` and `<section class="sheet" id="sheet" role="dialog" aria-modal="true" aria-label="Trace" hidden>` at the end of `body`), `page/page.css` (the trace, steps, `.mk`, sheet and scrim rules of `mockups.css`), `page/page.mjs`

**Interfaces:**
- Consumes: `RouteView.traceView(fromJson, '{"phone":…}')` → `TraceView` (Task 2); `RouteView.tap(mode, {type: "value", of})` for each `Said.opens`.
- Produces: `openTrace(from)`, `closeTrace()`. `let traced` (the `TraceFrom` open, or `null`) is drawn again on every `draw()`.

Drawing (desktop-matrix.html, desktop-matrix-locked.html, phone-trace.html):
- The head is `.head` with `<h2>Trace</h2>` and `button.text` "Close". Then `p.what` and `p.sub` when they are not empty.
- Each section is an `h3` (left out when its heading is `""`) and an `ol.steps`. Each step is an `li` (`li.dest` when `dest`) holding `span.k`, a span with the `what` parts, then a `span.s` per line (`span.s.problem` when `problem`). A line's `mark` is `<span class="mk" data-kind="{kind}">`.
- A `Said` with `opens` is `<a class="ctx" href="#">`, and its click runs `tap(mode, opens)`. A `Said` with `at_ms` is drawn `new Date(at_ms).toLocaleTimeString([], {hour: "2-digit", minute: "2-digit", second: "2-digit", hour12: false})`.
- `tools` is `p.tools` of `button.text`, and `note` is `p.quiet`.
- The lit path: every `td` in a row of `rows` or a column of `cols` gets `lit`; each `th.ch` of `cols` and the row's `th.rh` get `hl`. The cell that opened the trace gets `tapped`.
- Desktop: the panel sits in the matrix block's third column and stays open while the person moves through the matrix. Below 1200 px: the scrim and the sheet; focus goes to Close on opening and back to the opener on closing. Escape closes either. A click on the scrim closes the sheet.

- [ ] **Step 1: Write the failing e2e checks** in `page/tests/e2e.mjs`:
  - "a trace from a row name": click a row's channel name. `#trace` shows `p.what` with the core's text, its `h3`s are `Starts` then `1 · …`, and that row's cells are `td.lit`.
  - "a trace kept open while its route goes": Unlocked, with the trace open from a receive, click its crosspoint off. `#trace` stays open and shows the core's note `nothing connected`, and no `td.lit` is left in that column.
  - "the trace moves from panel to sheet": at 1280 px open a trace, set the viewport to 760 px. `#sheet` is open with the same `p.what`, `document.activeElement` is its Close, and Escape closes it and gives focus back.
  - "in Locked mode a value opens what it comes from": click the trace's clock link `a.ctx` (text `locked` or `—` on loopback), and the clock's device view opens.
- [ ] **Step 2: Run** e2e as in Task 7 Step 4. Expected: FAIL (no `#trace`).
- [ ] **Step 3: Implement** the drawing and behaviour above.
- [ ] **Step 4: Run** `node --test page/tests/`, then e2e. Expected: every check passes.
- [ ] **Step 5: Embed, check, commit** `feat(page): the trace, a panel beside the matrix and a sheet on smaller screens`.

---

### Task 9: The phone page: the matrix in place of the picker list

**Files:**
- Modify: `page/index.html` (remove `#lists`), `page/page.css` (the `body.phone` and `.callout` rules of `mockups.css`; remove `.lists`), `page/page.mjs` (delete `optionsFor`, `buildLists`, `currentRow`, `updateLists`, the `#lists` change handler, the `small` branches of `draw()`; `routable` and the D5 `optionLabel` use go if nothing else reads them), `page/tests/*.test.mjs` (tests of the deleted functions go), `page/tests/e2e.mjs` (step 9)

**Interfaces:**
- Consumes: `RouteView.crossing(mode, row, col)`, `tap` (as Task 7).
- Produces: `nearestCell(table: HTMLTableElement, x: number, y: number) -> HTMLButtonElement | null`. It picks the `button.x` whose centre is nearest to the point, within the cell rows and columns the point falls between, and `null` outside the body of the grid.

Behaviour (phone-matrix.html):
- Below 700 px the matrix is drawn in `div.phone-grid` with the same `thead`/`tbody`. Its row label column is `calc(18 * var(--u))` and its headers are sticky both ways (the `body.phone .matrix` rules).
- Touch: a tap acts on `nearestCell`. A press held 500 ms shows `div.callout[role=tooltip]` over the cell with `crossing.from` (`p.from`), `crossing.to` and `crossing.then` (`p.then`), and outlines the cell `td.tapped`. Letting go acts. Moving past the cell's 44 px row and column, or a second finger, cancels with nothing done.
- Keyboard and screen reader: the same `button.x` cells with `crossing.label`. The callout is for touch only.
- The phone page has no Listen columns: they are the iPhone app's own.

- [ ] **Step 1: Write the failing e2e checks**, replacing step 9:
  - "on a phone the matrix is drawn, no list": at 390 px, `#lists` does not exist, `.phone-grid table.matrix` is shown, and the `SQUARES` check passes.
  - "a long press says the crossing before acting": Unlock, then press on a cell with CDP `Input.dispatchTouchEvent` (`touchStart`, wait 600 ms). `.callout .from` reads the core's `from`, and nothing is routed. `touchEnd`: the route is made and the engines say so. On Firefox, skip this check and say so in the log; WebDriver BiDi `input.performActions` with a `pointerType: "touch"` source is the follow-up.
  - "the phone opens Locked": a fresh profile at 390 px shows `button.lock` with the text `Locked` and `aria-pressed="true"`.
- [ ] **Step 2: Run** e2e. Expected: FAIL.
- [ ] **Step 3: Implement**, and delete the list code. Run `grep -nE "buildLists|updateLists|optionsFor|#lists|ui\.lists" page/page.mjs page/index.html page/page.css`. Expected: no output.
- [ ] **Step 4: Run** `node --test page/tests/`, then e2e. Expected: PASS.
- [ ] **Step 5: Embed, check, commit** `feat(page): the phone draws the matrix (tap, long press); the picker list is retired`.

---

### Task 10: The signal tree

**Files:**
- Modify: `page/index.html` (`#view-tree` block), `page/page.css` (the `table.tree` and `.ptree` rules of `mockups.css`), `page/page.mjs` (`drawTree`)

**Interfaces:**
- Consumes: `RouteView.tree(optionsJson)` with `{problemsOnly, fromHere, folds}` → `Tree` with `here` (core-models Task 7, Task 1). The matrix is built `byLocation: true`.
- Produces: `let treeOptions` (`problemsOnly`, `fromHere`), kept in `anyway-route-tree`. Tree folds are kept in the same `folded` set (`t:` keys).

Drawing (desktop-tree.html, phone-tree.html):
- Desktop and narrow: the heading `Signal tree`, and `.side` holding `<label><input type="checkbox"> Problems only</label>`, `<label><input type="checkbox"> From here</label>` and `<select aria-label="From here: device">`. Then `table.tree`, with the head `Send → receive → where it goes`, `State`, `Lost` and `Late` (`th.num` with the title `In the last 2 s`) and `Clock`.
- Rows:
  - `tr.loc` holds a `button.fold` with `▾`/`▸` and the name.
  - `tr.root` holds `span.g` (a `button.fold` when the root has branches, else the plain `▸`), `place`, `/`, the device name, and `<span class="pre">· {name} · {count} ch</span>`. A root with no branches adds `<span class="pre">· no receives</span>` after its state.
  - `tr.branch` holds `<span class="pre">{place} / </span>`, the name and `· ch {channels}`. Its state cell is `td.problem` when the step's mark is `Problem`. Lost and late are numbers, or `—` when unknown.
  - `tr.leaf` holds `span.kind` (`Jack`/`App`) and the leaves' labels joined by ` · `, and the state cell `after a problem` when so marked.
  - Then `p.quiet` `Lost and late: the last 2 s.`
- From here: the head `From here · {device_name}, one step each way`. `tr.loc` `Feeds it`, then the `Above` roots as branches. Then `tr.here` with `{located} / {device_name}` and the clock. Then `tr.root` `Receives · {words}` and `Sends · {words}` from `here`. Then `tr.loc` `It feeds`, and the `Below` roots' branches.
- Phone: tools `button.text` `Problems only` (`aria-pressed`) and `From here`. "From here" shows a `select` of the devices under it, and choosing one roots the tree. Then `ul.ptree` with `li.loc`, `li.root`, `li.branch` (two lines: the name, then the state with `· {lost} lost · {late} late · clock {state}`) and `li.leaf`.
- A branch is a `button` across its first cell (on the phone, the whole `li`). It opens `Trace { Receive }` on the branch's first output. A root opens `Trace { Send }` on its first channel.

- [ ] **Step 1: Write the failing e2e checks**:
  - "the tree's roots are sends, by location": `#tree` table rows `tr.root` name the engines' sends, under `tr.loc` rows of their locations.
  - "problems only keeps the bad path": with Engine A's send turned off and Engine B playing it, tick Problems only. Only that root and its branch remain, the branch's state cell is `td.problem`, and its leaf reads `after a problem`.
  - "from here roots the tree at a device": choose Engine B. `tr.here` names it, with `Feeds it` above and `It feeds` below.
  - "a branch opens its trace": click a branch, and the trace opens on its receive.
- [ ] **Step 2: Run** e2e. Expected: FAIL.
- [ ] **Step 3: Implement** `drawTree` from the `Tree`, with no filtering or ordering in JS.
- [ ] **Step 4: Run** `node --test page/tests/`, then e2e. Expected: PASS.
- [ ] **Step 5: Embed, check, commit** `feat(page): the signal tree (problems only, from here)`.

---

### Task 11: The device page: Location with suggestions and the question; Locked read-only

**Files:**
- Modify: `page/page.mjs` (`Peer.setRole`, `Network.setLocation`, `engineView`, `drawDevice`, `deviceEdit`, `field`; delete `engineDetail` and the helpers only it uses), `page/page.css` (`.loc-field`, `ul.suggest`, `.dup`, `.split` of `mockups.css`), `page/tests/network.test.mjs`, `page/tests/device.test.mjs` and `view.test.mjs` (the `engineDetail` cases go: their Rust twins are Task 4's)

**Interfaces:**
- Consumes: `RouteView.devicePage(id)` → `DevicePage` (Task 4), in place of `engineDetail(network.snapshots(), key)` everywhere it is called (`drawDevice`, `deviceEdit`); `core.locationSuggest(peersJson, except, typed)` and `core.locationQuestion(peersJson, except, typed)` (Task 3); `core.locationParse(text)` (core-models Task 9); `channel_kind` through the engine's `ReceiveDevice.blocks[0].kind`; Route's SetDeviceRole (location-field plan).
- Produces: `Peer.setRole(text) -> Promise`, which calls `callOn(DEVICE_MANAGER, "SetDeviceRole", [text])` and sets `this.role`. `Network.setLocation(key, text) -> Promise`: `labelProblem(text, { bytes: true })` first, as `renameEngine` does, then `peer.setRole`, then `onChange`.

Drawing and behaviour (phone-device.html):
- `Location` is the fact after `Name`, in `div.loc-field` holding `input.edit` (`aria-label="Location"`, `aria-autocomplete="list"`, `aria-controls` the list).
- While it is being typed, `ul.suggest[aria-label="Locations in use"]` lists `locationSuggest(...)`: each `li` is a `button` holding `<span class="lvl">{parent}</span>{last}` and `<span class="in-use">{in_use}</span>`. Up and Down move through them, Enter takes one, and Escape closes the list.
- On change (Enter, or leaving the field), when `locationQuestion` gives a `Question`: `div.dup` holds `p` `ask`, `p.why` `why`, and `p.tools` with `button.text` `take` and `keep`. Nothing is written until one of the two is chosen. Without a question the typed text is written. A blank text clears the location (`""`), and the matrix then shows the device under `No location`.
- `Inputs` and `Outputs` are each `div.split`, one column per `input_groups`/`output_groups` entry, headed `h3` `Jack` or `App`. A device with one kind draws one column (today's engines have one card). The rest of v2's device view (facts, sends, receives, their pickers) is drawn from the `DevicePage` fields as it was from `engineDetail`'s.
- Locked: every field, select and button that writes is `disabled`, with the title `Locked: unlock to edit`. Locking while a field is being edited puts the engine's value back and closes any question as "Keep".

- [ ] **Step 1: Write the failing tests.** In `network.test.mjs`, with the fake engine:

```js
test("a location is set with SetDeviceRole and read back", async () => {
  // FakeEngine answers SetDeviceRole on ono 1 and raises PropertyChanged 3.6.
  // ... drive the peer live, network.setLocation(peer.key, "FOH Booth / Rack B") ...
  assert.deepEqual(fake.calls.at(-1), { ono: 1, method: "SetDeviceRole", args: ["FOH Booth / Rack B"] });
  assert.equal(peer.role, "FOH Booth / Rack B");
});
test("a location over 255 bytes is refused before the engine is asked", async () => {
  await assert.rejects(network.setLocation(peer.key, "é".repeat(128)), /255/);
});
```

e2e checks (after step 8a):
- "the Location field suggests what is in use": type `FO` into Engine A's Location. `ul.suggest li` reads Engine B's location with `1 device`.
- "a near duplicate is asked about before saving": type `fohbooth` and press Enter. `.dup p` reads `Use FOH Booth?`, and the engine's DeviceRole is unchanged. Click `Use FOH Booth`, and the engine's DeviceRole is `FOH Booth`.
- "locking drops an edit under way": type into the Location and click the lock. The field shows the engine's value, and its DeviceRole is unchanged.
- [ ] **Step 2: Run** `node --test page/tests/network.test.mjs`, then e2e. Expected: FAIL.
- [ ] **Step 3: Implement** the above, then delete `engineDetail`. Run `grep -n "engineDetail" page/page.mjs page/tests/*.mjs`. Expected: no output.
- [ ] **Step 4: Run** `node --test page/tests/`, then e2e (step 8a's device-view checks must pass unchanged). Expected: PASS.
- [ ] **Step 5: Embed, check, commit** `feat(page): the device page from the core (engineDetail deleted); its Location (suggestions, near-duplicate question); read-only while Locked`.

---

### Task 12: Alerts and clocks in their tabs; Locked alerts open their context

**Files:**
- Modify: `page/page.mjs` (`buildView`'s alerts, `drawAlerts`, `alertItem`, `drawClocks`, the Alerts count of Task 5, `observeAlerts`/`alertSections`/`clearAlerts` callers; delete `alertList`, `engineAlertAbout`, `PATCH_FILE_ALERTS`, `NETWORK_ALERTS`), `page/tests/view.test.mjs` (the `alertList` cases go: their Rust twins are Task 4's), `page/tests/e2e.mjs`

**Interfaces:**
- Consumes: `RouteView.alerts()` → `[AlertItem]` (Task 4), in place of `alertList(peers)`; the alert book (`observeAlerts`, `alertSections`, `clearAlerts`) reads the same fields. `RouteView.tap(mode, item.opens)` (core-models Task 8).
- Produces: each alert's text is `a.ctx`. Its click runs that tap: a trace for a send or receive, the clock's view for a clock alert, the alert itself otherwise (no change of view). Clock names in the Clocks tab open the clock as today.

- [ ] **Step 1: Write the failing e2e check** "an alert about a receive opens its trace": turn Engine A's send off while B plays it, wait for B's alert, open the Alerts tab, and click its text. The Matrix tab shows with the trace open on B's receive.
- [ ] **Step 2: Run** e2e. Expected: FAIL.
- [ ] **Step 3: Implement** the above, then delete `alertList` and its helpers. Run `grep -nE "alertList|engineAlertAbout|PATCH_FILE_ALERTS|NETWORK_ALERTS" page/page.mjs page/tests/*.mjs`. Expected: no output.
- [ ] **Step 4: Run** `node --test page/tests/`, then e2e (step 8b's acknowledge and clear checks must pass unchanged). Expected: PASS.
- [ ] **Step 5: Embed, check, commit** `feat(page): alerts from the core (alertList deleted); alerts open their trace or clock; clocks and alerts in their tabs`.

---

### Task 13: Screenshots against the mockups; docs

**Files:**
- Modify: `page/tests/e2e.mjs` (a last step "the mockup scene"), `docs/routing-page.md`, `CHANGELOG.md`, `docs/design/routing-page-v2-*.png` (replaced by the new shots, as v2 did)

**Interfaces:**
- Consumes: everything above.
- Produces: with `SCREENSHOTS=<dir>`, `<dir>/ux/` holds one PNG per mockup PNG, of the same name: `desktop-matrix.png`, `desktop-matrix-locked.png`, `desktop-matrix-dark.png`, `desktop-tree.png`, `desktop-tree-problems.png`, `desktop-tree-fromhere.png`, `phone-matrix.png`, `phone-matrix-dark.png`, `phone-trace.png`, `phone-tree.png`, `phone-device.png` and `phone-device-duplicate.png`. It also holds `<dir>/ux/compare.html`.

The mockup scene: the three engines are set to the mockup's names and places, over the test's own AES70 connections:
- Engine A becomes `Stagebox A` at `Stage`, sending `Stage 1-8` (inputs named Kick to Vox).
- Engine B becomes `Console` at `FOH Booth / Rack B`, sending `Console mix` (Main L, Main R, Wedge 1, Wedge 2), with outputs In 1 to In 8.
- Engine C becomes `Laptop` at `FOH Booth`, with outputs Rec 1 to Rec 4.
- Routes as the mockup draws them, where three engines allow. One receive is left with no sound (a route from a send then turned off), so the red is there.
- The shots are taken at 1280 × 1000 (desktop) and 390 × 844 at 2× (phone), full page, as the mockups were. Dark is Chrome's `Emulation.setEmulatedMedia` with `prefers-color-scheme: dark`; on Firefox the two dark shots are skipped and the log says so.

How they are compared, by eye:
- `compare.html` is a static page the test writes. For each name it shows the mockup PNG (`docs/design/mockups/png/<name>`, by relative path from the repo) and the shot side by side at the same CSS width. A checkbox per pair lays the shot over the mockup at 50 % opacity.
- Open it in a browser and check each pair for:
  - the header: logo, link word, lock word and the rule under it
  - the tabs and the current one
  - the 2 px location rules and the 1 px device and kind rules
  - the header row heights, sticky, and the corner words
  - the trace panel's place and width, its section headings, the hairlines between steps, and the links only underlined while Locked
  - the tree's indentation, and its rules on location rows
  - the device page's field, suggestion rows (44 px) and the question
  - red only on the receive with no sound
- Allowed differences, to note in the PR:
  - The data: three engines in place of the mockups' six. No Dante unit, no Amp rack or Lobby speaker, so no House location.
  - No mixed `JACK │ APP` device: each engine reports one kind today.
  - Locations in name order (FOH Booth, House, Stage, then No location), not the mockups' Stage first.
  - Clock words read `—` on loopback, where no PTP runs.
  - "Also played to the speakers" is not drawn.

- [ ] **Step 1: Write the scene and the shots** in `e2e.mjs` and the `compare.html` writer (a template string; no dependency).
- [ ] **Step 2: Run** `scripts/page.sh target/page && cargo build -p anyway-route-cli --locked && CHROME=<chrome> ANYWAY_ROUTE=target/debug/anyway-route PAGE=target/page SCREENSHOTS=target/shots node page/tests/e2e.mjs`. Expected: every check passes, and `target/shots/ux/` holds the twelve PNGs and `compare.html`. Run it again with `FIREFOX=/usr/bin/firefox`. Expected: PASS, with the dark shots skipped.
- [ ] **Step 3: Check by eye** with `target/shots/ux/compare.html`, against the list above. Any difference not on the allowed list is a bug: fix it in the task that owns it, then run again.
- [ ] **Step 4: Docs.**
  - `docs/routing-page.md`: the lock, the tabs, grouping by location, focus, the trace, the tree and the Location field, in the page's words.
  - `CHANGELOG.md` under Unreleased, **Added**: those; **Removed**: the phone's picker list.
  - Replace `docs/design/routing-page-v2-{desktop,phone,device,device-phone}.png` with `desktop-matrix.png`, `phone-matrix.png` and the device shots, and point routing-page-v2.md's screenshot line at them.
- [ ] **Step 5: Whole check.** Run `cargo test --workspace --locked`, `cargo clippy --workspace --all-targets --locked -- -D warnings`, `node --test page/tests/` and `scripts/page.sh --check`. Expected: all PASS.
- [ ] **Step 6: Commit** `test(page): the screens against the approved mockups (compare.html); docs`.

---

## Self-review

**1. Spec coverage:**

| Spec / mockup item | Task |
|---|---|
| Lock in the header, a word, top right by the link; phone Locked, desktop Unlocked; remembered per screen (7) | 5 |
| Locked: cell opens trace, device name read-only page, values open their context; Unlocked patches (7, 8.1) | 7, 8, 12 |
| Tabs Matrix · Tree · Clocks · Alerts; phone Matrix, Tree, Alerts count (10) | 5 |
| Rows Location → Device → Send; columns Location → Device → JACK │ APP; folds; red summaries (8.1) | 1, 6 |
| Focus on a device (8.1) | 7 |
| Trace: from crosspoint, channel name, tree branch, alert; up and down; lit path; panel on desktop, sheet on narrow/phone (8.3) | 2, 7, 8, 10, 12 |
| Signal tree: roots sends by location, branches, leaves JACK/APP; first bad red, then "after a problem"; problems only; from here (8.2) | 1, 10 |
| Device: Location with suggestions and near-duplicate question; Inputs/Outputs JACK │ APP; read-only Locked (6, 8.4) | 3, 4, 11 |
| Alerts, events, clocks as v2; alerts open trace or clock (8.5) | 4, 5, 12 |
| One base: no logic twice (2, 11): `alertList` and `engineDetail` moved to the core, JS deleted | 4, 11, 12 |
| v2's phone picker list retired (10, 14) | 9 |
| Long press callout, tap the nearest cell (10, mockup) | 3, 9 |
| Accessibility as v2 (13: keyboard for tree and trace) | Global Constraints; 5, 8, 9, 10, 11 |
| Mockups compared by eye | 13 |

Not drawn, on purpose: the level (no engine reports one); "also played to the speakers" (not served); the Listen columns (the iPhone app's own).

**2. Step scan:** each code step names its file, its exported names and the mockup markup it builds. Rules live in the core tasks (1 to 4) as signatures and tests. The page tasks name only drawing and input.

**3. Type consistency:**
- `Said`, `Line`, `StepView`, `TraceSection` and `TraceView` (Task 2) are what Task 8 draws.
- `Crossing` (Task 3) is used by Tasks 7 and 9. `Suggestion` and `Question` (Task 3) are used by Task 11. `AlertItem` and `DevicePage` (Task 4) are drawn by Tasks 12 and 11, and used by the iPhone plan.
- `place`, `located`, `Root.name`/`count`/`folded`, `Here` and `HereLine` (Task 1) are drawn by Tasks 6 and 10.
- `readLock`, `lockKey`, `lockAfterResize`, `screenOf` and `tabOf` (Task 5), and `readFocus` (Task 7), are each defined once.

**4. Review Focus:** each of the five lines has a check in its owning task (5, 7, 8, 11).

**5. Proportion:** code blocks are tests and signatures. The markup is named by class against the mockup files rather than retyped.

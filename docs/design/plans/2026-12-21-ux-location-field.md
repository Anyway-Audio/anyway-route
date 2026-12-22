# A device's location (DeviceRole) Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** An engine keeps its location (a "/"-levelled path, never the device name) in the
device manager's standard DeviceRole, settable and readable over AES70 by any controller, saved
in the patch file and served again after a restart.

**Architecture:** Anyway Control already answers GetDeviceRole and raises PropertyChanged for
property 3.6 once a `DeviceManagerHook` accepts a role; the face does not set a hook for it, so
SetDeviceRole answers NotImplemented. Control gains a granted variant of the role hook (as the
name has), a `Change::SetDeviceRole` and a `Host::device_role`, so the face routes the role
through the host as it routes the name. Route keeps it as the patch's `location` (patch version
5, written only when a location is set), restores it at start, and says it in the history.

**Tech Stack:** Rust 1.95; anyway-control-device / anyway-control-face (Control repo
`~/projects/primo-mobile`, crates at 0.1.0-beta.6); anyway-route-core (Route repo); serde + toml
for the patch file.

**Spec:** `docs/design/ux-standard.md`, sections 6 ("The model", the Location bullets) and 11
(the table row "A device's location").

## Global Constraints

- The field holds the location only (a path, levels split by "/"); never the device's name
  (spec 6: "the device's name is not part of it and is added after it on screen").
- It is the device manager's DeviceRole (property 3.6, Get 3.7, Set 3.8), not an AnywayDevice
  property (spec 11, maintainer).
- SetDeviceRole needs Administer, as SetDeviceName does (already so in
  `crates/anyway-control-device/tests/access_table.txt`: `OcaDeviceManager.SetDeviceRole administer`).
- Text limit: 255 bytes (`anyway_control_device::MAX_TEXT_LEN`), refused with
  ParameterOutOfRange before any hook; a control character refused with ParameterError.
- Empty means "no location" and is allowed (it clears); only spaces is refused (ParameterError).
- The text is kept exactly as given: no trimming, no rewriting of " / " spacing. Parsing levels,
  suggestions and near-duplicates are the core's Location work in a later UX plan, not here.
- No UI in this plan (no page, no app).
- Rust 1.95 (`rust-version` in both workspaces); keep each repo's edition as it is.
- Standards are cited by clause only, never quoted (`~/standards` is copyrighted).
- Generic example names only in tests and docs (`Stage`, `FOH Booth / Rack B`).
- Control work: in a worktree of `~/projects/primo-mobile` from `origin/main`, branch
  `feat/device-role`, one PR. Route work: in its own worktree from Route's `origin/main`, branch
  `feat/location-field`, one PR (not in `wt/route-ux`, which other agents share).
- `gh` needs `env -u GH_TOKEN`. Commits end with the session's attribution lines.

## Review Focus

1. **Non-ASCII near the limit.** 127 two-byte characters (254 bytes) is accepted and round-trips
   through the patch file; 128 (256 bytes) is refused with ParameterOutOfRange and nothing is
   saved. Test in Task 5 (`a_location_of_254_bytes_is_kept_and_256_refused`) and the file rule
   in Task 4.
2. **Going back to an older Route.** A patch with a location is version 5, which beta.1 refuses
   (it starts empty and leaves the file alone); the first version 5 save keeps the exact older
   bytes as `patch.toml.v3` or `.v4`, once. Test in Task 4 (store).
3. **Clearing a location.** Setting "" writes the file back as version 3 (or 4 with a card) with
   no `location` key, so an older Route reads it again. Test in Task 4.
4. **A second controller.** A subscribed session is told once (PropertyChanged 3.6) when another
   sets the location; the same value again writes nothing, adds no history line and raises
   nothing. Tests in Task 2 and Task 5.
5. **Restart.** After a restart GetDeviceRole answers the saved location before anyone sets it,
   and the start itself writes nothing and adds no "location" history line. Tests in Task 2
   (face rebuilt on the same host) and Task 5 (engine reopened from its folder).

---

## What was checked (for the implementer; no task)

- **AES70.** AES70-1-2024 clause 8.2, Table 3, gives the device manager the Device's name and
  role. AES70-2-2024 B.3.2 lists the device manager methods a device must implement; GetDeviceName
  is among them, the role is not, so DeviceRole is optional. Its IDs (property 3.6, methods
  3.7/3.8, type OcaString) come from the class repository the generated code is made from
  (`crates/anyway-control-device/src/generated.rs`, `crates/anyway-control-client/src/generated.rs`).
  The PDFs give it no meaning beyond "role" (unverified past that); a free-text location fits.
- **Control today (origin/main 5dc72b0).** `DeviceManager::set_device_role`
  (`crates/anyway-control-device/src/managers.rs`) refuses over 255 bytes with
  ParameterOutOfRange, asks `DeviceManagerHook::set_device_role(from, role)` (default
  NotImplemented), keeps the value and raises PropertyChanged 3.6 when it differs (`keep`).
  The hook gets no `Grant` for the role, so the face cannot build a `ChangeSource` from it: Task 1.
  The face's `NameHook` (`crates/anyway-control-face/src/face.rs`) overrides only the name.
- **Route today.** `edit()` in `crates/anyway-route-core/src/control/host.rs` answers
  NotImplemented for any change it does not match (`_ =>`), and
  `a_device_name_the_patch_cannot_hold_is_refused_and_not_saved` in `control/tests.rs` asserts
  SetDeviceRole (3.8) is NotImplemented: Task 5 changes that assertion.
- **Pinning.** Route takes every Control crate from crates.io at `=0.1.0-beta.6`, and `deny.toml`
  denies git sources (`allow-git = []`). Until Control's release, Route builds against a git rev
  through `[patch.crates-io]` (Task 3); that cannot be published, so Route's own release waits for
  Task 6.

---

### Task 1: Control: the role hook knows who asks

**Files:**
- Modify: `crates/anyway-control-device/src/managers.rs` (trait `DeviceManagerHook`; `impl OcaDeviceManager for DeviceManager::set_device_role`)
- Test: `crates/anyway-control-device/tests/manager_hook.rs`
- Modify: `crates/anyway-control-device/README.md` (the hook section near "change or refuse `SetDeviceName`, `SetDeviceRole`"), `CHANGELOG.md` (Unreleased)

**Interfaces:**
- Produces:
  ```rust
  /// SetDeviceRole (3.8) with what the calling session was granted (None for local code).
  /// By default calls set_device_role; the manager always calls this one.
  fn set_device_role_granted(
      &mut self,
      from: Option<SessionId>,
      grant: Option<&Grant>,
      role: OcaString,
  ) -> Result<OcaString, OcaStatus>
  ```
  a default method on `DeviceManagerHook`, mirroring `set_device_name_granted`. Additive, not breaking.

- [ ] **Step 1: Write the failing tests** in `tests/manager_hook.rs`:
  - `the_role_hook_is_told_the_callers_grant`: a hook overriding only `set_device_role_granted`
    records `grant.map(|g| g.role)`; an Admin peer sets `"FOH Booth / Rack B"`; assert the
    recorded role is `Some(Role::Admin)`, `GetDeviceRole` answers the value, and a local
    `Device::with(manager, ..)` call records `None`.
  - `a_hook_with_only_set_device_role_still_decides`: the existing hooks that override
    `set_device_role` keep passing unchanged (run the existing role tests; no edit to them).
- [ ] **Step 2: Run** `cargo test -p anyway-control-device --test manager_hook` — expect a compile
  failure (no method `set_device_role_granted`).
- [ ] **Step 3: Add the default method** and make `set_device_role` in the manager call
  `hook.set_device_role_granted(cx.session(), cx.grant(), checked(role)?)`. Length is still checked
  before the hook.
- [ ] **Step 4: Run** `cargo test -p anyway-control-device` — all pass, including
  `tests/access_table.txt` unchanged.
- [ ] **Step 5: Docs.** README: one sentence that the role, like the name, has a `_granted`
  form. CHANGELOG Unreleased: "`anyway-control-device`: `DeviceManagerHook::set_device_role_granted`, the role with the caller's grant (default: `set_device_role`)."
- [ ] **Step 6: Commit** `anyway-control-device: the role hook is told the caller's grant`.

### Task 2: Control: the face serves DeviceRole through the host

**Files:**
- Modify: `crates/anyway-control-face/src/change.rs` (`Change`, `Change::need`)
- Modify: `crates/anyway-control-face/src/host.rs` (`Host`)
- Modify: `crates/anyway-control-face/src/face.rs` (`NameHook` → `ManagerHook`, `build`)
- Modify: `crates/anyway-control-face/src/testing.rs` (`Settings`, `encode_into`, `VirtualHost` `make`/`role`)
- Test: `crates/anyway-control-face/tests/face.rs`
- Modify: `crates/anyway-control-face/README.md` (host section), `CHANGELOG.md` (Unreleased)

**Interfaces:**
- Consumes: `DeviceManagerHook::set_device_role_granted` (Task 1).
- Produces:
  - `Change::SetDeviceRole(String)`: "The device manager's DeviceRole (3.6). Empty clears it."
    `need()` = `Need::Administer`; `endpoint()` = `None`.
  - `Host::device_role(&self) -> &str`, default `""` (a host that keeps none). Additive.
  - A host that does not handle `Change::SetDeviceRole` answers what its `apply` answers
    (Route's today: NotImplemented), so older hosts keep their behaviour.

- [ ] **Step 1: Write the failing tests** in `tests/face.rs`, after
  `the_device_name_is_set_through_the_host_by_an_admin`:
  - `the_device_role_is_set_through_the_host_by_an_admin`: admin `SET_DEVICE_ROLE`
    `"FOH Booth / Rack B"` → Ok; `r.host.lock().settings().role == "FOH Booth / Rack B"`;
    `r.writes() == before + 1`; the same value again → Ok, writes and history length unchanged;
    `"two\nlines"` → `ParameterError`; `"  "` → `ParameterError`; `"x".repeat(256)` →
    `ParameterOutOfRange`; `""` → Ok and role `""`; `store_mut().fail = true` then `"Gone"` →
    `DeviceError` and role unchanged; Operator peer → `PermissionDenied`; `GET_DEVICE_ROLE`
    answers the kept value.
  - `a_role_set_by_one_session_is_told_once_to_another`: viewer `subscribe(.., DEVICE_MANAGER, (1, 1))`;
    admin sets `"Stage"`; `changed(&notified(..), DEVICE_MANAGER) == vec![dm::PROP_DEVICE_ROLE]`;
    `value::<String>(.., DEVICE_MANAGER, dm::PROP_DEVICE_ROLE) == Some("Stage")`; the same
    value again → `changed(..)` empty.
  - `the_role_the_host_keeps_is_served_from_build`: set `"Stage"`, then build a new `Device` +
    face on the same `MutexCell<VirtualHost>` (a `rig_on(host)` helper beside `rig_with`); its
    `GET_DEVICE_ROLE` answers `"Stage"` and `r.writes()` did not grow from the rebuild.
- [ ] **Step 2: Run** `cargo test -p anyway-control-face --test face role` — expect failures
  (compile errors, then NotImplemented).
- [ ] **Step 3: Implement.**
  - `Change::SetDeviceRole(String)` in the Administer arm of `need()`.
  - `Host::device_role` with the default.
  - Rename `NameHook` to `ManagerHook`; add `set_device_role_granted`: if `h.device_role() == role`
    → `Ok(role)` without submitting; else `submit(h, &ChangeSource::of(grant), Change::SetDeviceRole(role.clone()))`
    then `Ok(role)`. No whitespace check here: the host refuses (its text rules are its own).
  - `build`: after `m.set_hook(hook)`, read `host.with(|h| h.device_role().to_string())`; when not
    empty, set it on the manager by a local call
    (`OcaDeviceManager::set_device_role(m, cx, role)`, generated trait); the hook sees the host's
    own value and submits nothing. A host role over 255 bytes is not served (the call refuses it;
    ignore the error, and document that a host must keep it within `MAX_TEXT_LEN`).
  - `VirtualHost`: `Settings.role: String` (default `""`), appended to `encode_into` after the
    labels; `make` handles `Change::SetDeviceRole(role)`: `""` accepted; else refuse
    `role.trim().is_empty() || role.chars().any(char::is_control)` with `Refused::BadText`, and
    over `MAX_TEXT_LEN` bytes with `Refused::TooLong`; history line `role set to "{role}"` (or
    `role cleared`); `device_role()` answers `settings.role`.
- [ ] **Step 4: Run** `cargo test -p anyway-control-face` and
  `cargo clippy --workspace --all-targets -- -D warnings` and `cargo fmt --all --check` — pass.
- [ ] **Step 5: Docs.** Face README: the device manager's role is the host's
  (`Host::device_role`, `Change::SetDeviceRole`, Administer), raised to subscribers when set.
  CHANGELOG Unreleased under `anyway-control-face`: the same in one line, plus "a host that does
  not handle `Change::SetDeviceRole` answers SetDeviceRole as its `apply` refuses it".
- [ ] **Step 6: Commit** `anyway-control-face: DeviceRole set and served through the host`.
- [ ] **Step 7: Push and open the Control PR** (`feat/device-role`, Tasks 1-2). Record its head
  commit SHA for Task 3 (after review fixes, the merged SHA on `origin/main`).

### Task 3: Route: build against Control's git rev until its release

**Files:**
- Modify: `Cargo.toml` (workspace root: `[patch.crates-io]`)
- Modify: `deny.toml` (`[sources] allow-git`)
- Modify: `Cargo.lock`

**Interfaces:**
- Consumes: the Control commit from Task 2 Step 7 (`<REV>`, a full SHA on Control's `main`).
- Produces: every `anyway-control-*` crate in Route's `Cargo.lock` resolved from
  `git+https://github.com/Anyway-Audio/anyway-control?rev=<REV>`.

- [ ] **Step 1:** List the Control crates in the lock: `grep -A1 'name = "anyway-control' Cargo.lock`.
- [ ] **Step 2:** Add one `[patch.crates-io]` entry per crate listed, each
  `{ git = "https://github.com/Anyway-Audio/anyway-control", rev = "<REV>" }`, under a comment:
  "Until Anyway Control 0.1.0-beta.7: DeviceRole (docs/design/plans/2026-12-21-ux-location-field.md). Remove with the release." The requirements stay `=0.1.0-beta.6` (the git crates still say that version; a patch must match it).
- [ ] **Step 3:** `deny.toml`: `allow-git = ["https://github.com/Anyway-Audio/anyway-control"]` with the same comment.
- [ ] **Step 4: Verify** `cargo update -p anyway-control-face` then `cargo tree -d | grep anyway-control`
  prints nothing (no crate twice), `cargo deny check sources` passes, `cargo test -p anyway-route-core`
  passes unchanged.
- [ ] **Step 5: Commit** `Build against Anyway Control <REV> until its next release (DeviceRole)`.

### Task 4: Route: `location` in the patch file (version 5)

**Files:**
- Modify: `crates/anyway-route-core/src/patch.rs`
- Modify: `crates/anyway-route-core/src/store.rs`
- Create: `crates/anyway-route-core/tests/fixtures/v5/location.toml`, `.../v5/location-card.toml`
- Create: `crates/anyway-route-core/tests/golden/v5/location.toml`
- Modify: `crates/anyway-route-core/tests/patch_file_golden.rs`
- Modify: `docs/patch-file.md`, `CHANGELOG.md` (Unreleased)

**Interfaces:**
- Produces:
  - `pub const LOCATION_VERSION: u32 = 5;` and `NEWEST_VERSION = LOCATION_VERSION`.
  - `Patch.location: String`, declared right after `name`, `#[serde(default, skip_serializing_if = "String::is_empty")]`.
  - `pub fn check_location(text: &str) -> Result<(), PatchError>`: `""` Ok; over `MAX_TEXT` (255)
    **bytes** → `PatchError::TooLong("location")`; any control character →
    `PatchError::BadText("location")`; only spaces → `PatchError::EmptyText("location")`.
    Display arms: `"the location is longer than 255 bytes"`, `"the location is only spaces"`.
  - `Patch::file_version()`: non-empty `location` → 5; else a card → 4; else 3.

**The decision:** a location is something a person chose and would lose, so by the Frozen rules
(`docs/patch-file.md`, "What may be added in a compatible way") it cannot be an optional field
of version 3 or 4: it is version 5 = version 4 plus `location`, written only when a location is
set, as version 4 is written only with a card. An engine with no location writes version 3 or 4
byte for byte as before, and an older Route still reads it.

- [ ] **Step 1: Write the failing tests** in `patch.rs`:
  - `a_location_makes_the_file_version_5_and_clearing_it_goes_back`: `Patch::new(..)` with
    `location = "FOH Booth / Rack B"` → `file_version() == 5`; with a card too → 5; cleared → 3
    (4 with the card); the serialized text has no `location` key when empty.
  - `a_version_5_file_reads_its_location_and_an_older_one_reads_past_it`: version 5 text with
    `location = "Stage"` → `p.location == "Stage"`; the same key in a version 3 or 4 file →
    `p.location == ""` and the file loads.
  - `a_version_5_location_the_rules_refuse_refuses_the_file`: `"a\u{7}b"`, `"   "` and
    `"é".repeat(128)` each → `ReadError::Contradicts(..)` naming "location"; `"é".repeat(127)` loads.
  - `a_version_6_file_is_refused`: `ReadError::Newer(6)`.
- [ ] **Step 2: Write the failing store tests** in `store.rs`, beside
  `the_first_save_of_a_virtual_card_keeps_the_version_3_bytes_once`:
  - `the_first_save_with_a_location_keeps_the_version_3_bytes_once`: save `sample()` (v3), load,
    set a location, save → `patch.toml.v3` holds the v3 bytes; a second save leaves it; an existing
    `.v3` (`b"not ours"`) is never touched.
  - `the_first_save_with_a_location_over_a_card_keeps_the_version_4_bytes_once`: as above from a
    v4 file → `.v4`.
  - `clearing_the_location_writes_version_3_again`: saved text starts `version = 3` and has no
    `location`.
- [ ] **Step 3: Run** `cargo test -p anyway-route-core patch:: store::` — expect failures.
- [ ] **Step 4: Implement.** Field, constants, `check_location`, `file_version`; `parse_file`:
  below version 5 set `p.location` empty (read past), at 5 `validate` calls `check_location`.
  `store.rs`: generalize `v3_bytes` to `frozen_bytes: RefCell<Option<(u32, Vec<u8>)>>`, the
  version (3 or 4) and bytes of the file at the path now; a save that writes a higher version
  keeps them as `.v{n}` once (same write-whole, never-over-an-existing-copy rule). The existing
  v3→v4 card test must pass unchanged.
- [ ] **Step 5: Fixtures and goldens.** `fixtures/v5/location.toml` (no card) and
  `location-card.toml` (with `[card]`); `golden/v5/location.toml`, made by the golden test's
  regenerate path and checked by eye; `patch_file_golden.rs` loads every v5 fixture and
  round-trips the v5 golden byte for byte. No existing fixture or golden is edited.
- [ ] **Step 6: Run** `cargo test -p anyway-route-core` (incl. `--test patch_file_golden`) — pass.
- [ ] **Step 7: Docs.** `docs/patch-file.md`: Versions (version 5 is version 4 with `location`,
  written only with one; the `.v3`/`.v4` copy); "Going back from version 5" (copy `.v3` or `.v4`
  back; the location is lost); Frozen gets *Version 5* (its one new refusal rule:
  `check_location`'s); a Top level row for `location` ("New in version 5. Where the engine is, as
  levels split by "/" (`FOH Booth / Rack B`); the engine's name is not part of it. Set over
  AES70 as the device manager's DeviceRole. Empty or left out: no location. At most 255 bytes,
  no control character, not only spaces."); the Tests paragraph names `golden/v5/`. CHANGELOG
  Unreleased: one line.
- [ ] **Step 8: Commit** `Patch file version 5: the engine's location`.

### Task 5: Route: SetDeviceRole saves the location, and the engine serves it from start

**Files:**
- Modify: `crates/anyway-route-core/src/core.rs` (`Core::set_location`)
- Modify: `crates/anyway-route-core/src/control/host.rs` (`edit`, `impl Host for EngineHost::device_role`)
- Test: `crates/anyway-route-core/src/control/tests.rs`, `core.rs` tests
- Modify: `docs/aes70.md`, `CHANGELOG.md` (Unreleased)

**Interfaces:**
- Consumes: `Change::SetDeviceRole`, `Host::device_role` (Task 2); `Patch.location`,
  `check_location` (Task 4).
- Produces: `pub fn set_location(&mut self, unix_ms: u64, location: String) -> Result<(), Refused>`
  on `Core`, built as `set_name` is (same value → `Ok` with nothing written or said;
  `check_location` → `Refused::Patch(..)`; `commit`). History lines, exactly:
  - set: `the engine's location is now "{new}" (was "{old}"); saved`
  - first: `the engine's location is now "{new}" (was none); saved`
  - cleared: `the engine's location was cleared (was "{old}"); saved`

- [ ] **Step 1: Write the failing tests** in `control/tests.rs` (add
  `GET_DEVICE_ROLE = 3.7`, `SET_DEVICE_ROLE = 3.8` beside the name constants):
  - `a_location_set_over_aes70_is_saved_in_the_patch`: set `"FOH Booth / Rack B"` → Ok;
    GetDeviceRole answers it; `saved(&d).location` equal; newest history line is the "first"
    form above; set `"Stage"` → the "set" form; set `""` → the "cleared" form and
    `saved(&d).location == ""`.
  - `a_location_the_patch_cannot_hold_is_refused_and_not_saved`: `"two\nlines"`, `"   "` →
    ParameterError; `"x".repeat(256)` → ParameterOutOfRange; the patch unchanged.
  - `a_location_of_254_bytes_is_kept_and_256_refused`: `"é".repeat(127)` Ok and saved;
    `"é".repeat(128)` ParameterOutOfRange.
  - `the_same_location_again_writes_nothing_and_says_nothing`: history length and file bytes
    unchanged; a subscribed second peer gets PropertyChanged 3.6 once for the first set, none
    for the repeat.
  - `a_pinned_engine_refuses_a_location_as_locked` and
    `a_location_that_cannot_be_saved_answers_device_error_and_is_not_kept` (as the name's tests do).
  - `the_location_is_served_after_a_restart`: set `"Stage"`, drop the core, `open(&d)` again,
    new rig → GetDeviceRole answers `"Stage"`, and no history line or save came from the start.
  - Edit `a_device_name_the_patch_cannot_hold_is_refused_and_not_saved`: drop the assertion that
    3.8 is NotImplemented (now covered above); the user-inventory code or another unhandled
    setter may take its place if the test wants one.
- [ ] **Step 2: Run** `cargo test -p anyway-route-core location` — expect failures.
- [ ] **Step 3: Implement.** `Core::set_location`; in `edit()`:
  `Change::SetDeviceRole(l) => done(core.set_location(unix_ms, l))`; `EngineHost::device_role`
  answers `&self.core.patch().location`. The refusal mapping (`refused()`) already maps
  `BadText`/`EmptyText` → BadText, `TooLong` → TooLong, `Pinned` → Locked, `NotSaved` → NotSaved.
- [ ] **Step 4: Run** `cargo test --workspace`, `cargo clippy --workspace --all-targets -- -D warnings`,
  `cargo fmt --all --check` — pass.
- [ ] **Step 5: Docs.** `docs/aes70.md`, after "The device name is the patch's `name`…": a
  paragraph **"The engine's location is DeviceRole (3.6), the patch's `location`."** Get 3.7, Set
  3.8 (Administer); the location only, levels by "/", never the name; saved before the answer,
  with a history line; subscribers told; refused as the name is (ParameterError for a control
  character or only spaces, ParameterOutOfRange past 255 bytes, Locked when pinned, DeviceError
  when not saved), except that empty is allowed and clears it; served again at start. Change the
  sentence "The other Sets on object 1 (role, user inventory code, message and the rest) answer
  NotImplemented" to drop "role". Cite AES70-1-2024 8.2 (Table 3) and AES70-2-2024 B.3.2 (not
  required, so optional). CHANGELOG Unreleased: one line.
- [ ] **Step 6: Commit** `The engine's location: DeviceRole over AES70, kept in the patch`.
- [ ] **Step 7: Push and open the Route PR** (`feat/location-field`, Tasks 3-5). Its body says
  it builds on Control `<REV>` by git and must not be released until Task 6.

### Task 6 (PM step, not agent work): Control release, then Route back on crates.io

- [ ] Merge the Control PR; release Anyway Control 0.1.0-beta.7 (all crates together, as beta.6).
- [ ] Then, in Route: every `anyway-control-*` requirement `=0.1.0-beta.7`
  (`grep -rn 'anyway-control' crates/*/Cargo.toml`); remove the `[patch.crates-io]` block and the `allow-git`
  entry (back to `[]`); `cargo update`; `cargo deny check sources`; `cargo test --workspace`.
  Only after this may Route be released.

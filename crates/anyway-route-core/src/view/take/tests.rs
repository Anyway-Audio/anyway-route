// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

use super::*;
use crate::view::fixtures::*;
use crate::view::matrix::{matrix, MatrixOptions};
use crate::view::{route_plan, route_planned, sends_of};
use anyway_control_device::model::{OcaIODirection, OcaMediaStreamEndpointState};

/// What an engine makes of a plan's calls.
fn apply(d: &mut Device, calls: &[Call]) {
    // An engine gives no ID a second time: past those the fixture's states name.
    let next = |d: &Device| {
        let ids = d.endpoints.iter().flatten().map(|e| e.id_internal);
        ids.max().unwrap_or(0).max(99) + 1
    };
    for c in calls {
        let id = next(d);
        let e = d.endpoints.get_or_insert_with(Vec::new);
        match c {
            Call::SetMap { id, map, kept } => {
                let x = e.iter_mut().find(|x| x.id_internal == *id).unwrap();
                x.channel_map.0 = map.iter().chain(kept).cloned().collect();
            }
            Call::Add { endpoint } => {
                let mut x = endpoint.clone();
                x.id_internal = id;
                e.push(x);
            }
            Call::Delete { id } => {
                e.retain(|x| x.id_internal != *id);
                d.states.retain(|s| s.endpoint != *id);
            }
            Call::DanteRoute { .. } => panic!("no line here"),
            Call::Start { id } => {
                for s in d.statuses.iter_mut().filter(|s| s.0 == *id) {
                    s.1.state = OcaMediaStreamEndpointState::Running;
                }
                for s in d.states.iter_mut().filter(|s| s.endpoint == *id) {
                    s.fine = 3;
                }
            }
        }
    }
}

fn plays(d: &Device, output: u16) -> Vec<Plays> {
    super::plays(&Known::new(std::slice::from_ref(d)), d, output)
}

/// A stream's channel by its name alone.
fn by(name: &str, channel: u16) -> Option<Of> {
    Some(Of {
        name: name.into(),
        channel,
        ..Of::default()
    })
}

fn redraw(ds: &[Device]) -> Matrix {
    let o = MatrixOptions {
        by_location: true,
        split_kind: true,
        home: None,
        #[cfg(feature = "phone")]
        listen: None,
    };
    matrix(ds, &o)
}

fn at<'a>(ds: &'a mut [Device], id: &str) -> &'a mut Device {
    ds.iter_mut().find(|d| d.id == id).unwrap()
}

fn route(ds: &mut [Device], id: &str, name: &str, ch: u16, out: u16, on: bool) {
    let calls = route_plan(at(ds, id), (name, ""), ch, out, on).unwrap();
    apply(at(ds, id), &calls);
}

/// A lock in Edit.
fn edit() -> Take {
    let mut t = Take::default();
    assert!(!t.press("Locked", 1, 1, true));
    assert_eq!(t.mode(), Mode::Edit);
    t
}

/// Every device's part of the take, carried out by the engines, but by those in `lost`.
fn carry(t: &mut Take, ds: &mut [Device], lost: &[&str]) {
    for id in t.devices("") {
        if lost.contains(&id.as_str()) {
            t.answered(&id, "the device did not answer", "14:32");
            continue;
        }
        let calls = t.plan(ds, &id).unwrap();
        apply(at(ds, &id), &calls);
        t.answered(&id, "", "14:32");
    }
}

fn now(ds: &[Device], id: &str, out: u16) -> Vec<(String, u16)> {
    let d = ds.iter().find(|d| d.id == id).unwrap();
    plays(d, out)
        .into_iter()
        .map(|p| (p.name, p.channel))
        .collect()
}

fn marks(t: &Take, m: &Matrix) -> Vec<(String, String)> {
    let s = t.state(m, 0, true);
    let shown = |[_, col, kind, _]: &[String; 4]| (col.replace('\u{1}', "/"), kind.clone());
    s.marks.iter().map(shown).collect()
}

/// "Press LOCKED to edit" is said when that is so, and when nothing else is said.
#[test]
fn how_to_begin_is_said_only_where_a_press_on_locked_begins_something() {
    let (m, mut ds) = mockup_system();
    let hint = |t: &mut Take, ds: &[Device], live| {
        t.check(&m, ds, 1000, live);
        t.state(&m, 1000, live).hint
    };
    let begins = "Press LOCKED to edit";
    let mut t = Take::default();
    assert_eq!(t.state(&m, 0, true).hint, "", "before anything is read");
    assert_eq!(hint(&mut t, &ds, true), begins);
    assert!(
        begins.contains(&t.word().to_uppercase()),
        "the button's own word"
    );
    assert_eq!(hint(&mut t, &ds, false), "", "the engine is gone");
    // Being read again is for a moment: the line does not come and go with it.
    ds.iter_mut().for_each(|d| d.endpoints_stale = true);
    assert_eq!(hint(&mut t, &ds, true), begins);
    ds.iter_mut().for_each(|d| d.endpoints_stale = false);
    t.press("Locked", 1, 1, true);
    assert_eq!(hint(&mut t, &ds, true), "", "Edit");
    t.edit(&m, &ds, &row_of(&m, "Laptop play", 2), &col_key("c", 2));
    assert_eq!(hint(&mut t, &ds, true), "", "an edit waits");
    assert!(t.press("Take 1", 100, 100, true));
    carry(&mut t, &mut ds, &[]);
    assert_eq!(hint(&mut t, &ds, true), "", "what was taken is said");
    let mut t = Take::default();
    t.hold(1, 1);
    assert_eq!(hint(&mut t, &ds, true), "", "Direct");
    // Nobody here takes an edit: pinned, locked by another controller, only to be looked at, away.
    let of = |f: &dyn Fn(&mut Device)| {
        let mut ds = ds.clone();
        ds.iter_mut().for_each(f);
        hint(&mut Take::default(), &ds, true)
    };
    let access = |role, locked| Some(crate::view::Access { role, locked });
    assert_eq!(of(&|d| d.access = access(2, false)), begins);
    assert_eq!(of(&|d| d.access = access(1, false)), "");
    assert_eq!(of(&|d| d.access = access(3, true)), "");
    assert_eq!(of(&|d| d.reachable = false), "");
    assert_eq!(of(&|d| d.endpoints = None), "");
    let pin = 1 << anyway_control_face::numbers::st::LOCKED;
    assert_eq!(of(&|d| d.info.get_or_insert_default().state |= pin), "");
}

#[test]
fn the_button_goes_from_locked_to_edit_to_take_to_locked() {
    let (m, mut ds) = mockup_system();
    let mut t = Take::default();
    assert_eq!((t.word(), t.mode()), ("Locked".into(), Mode::Locked));
    t.press("Locked", 1, 1, true);
    assert_eq!(t.word(), "Edit");
    let kick_off = t.edit(&m, &ds, &row_of(&m, "Stage 1-8", 1), &col_key("c", 1));
    assert_eq!(kick_off, "Kick → Console In 1 · off");
    let on = t.edit(&m, &ds, &row_of(&m, "Laptop play", 2), &col_key("c", 2));
    assert_eq!(on, "Play R → Console In 2");
    assert_eq!(t.word(), "Take 2");
    assert_eq!(
        now(&ds, "c", 1),
        [("Stage 1-8".to_string(), 1)],
        "nothing changed yet"
    );
    assert_eq!(
        marks(&t, &m),
        [
            ("o/c/1".into(), "going".into()),
            ("o/c/2".into(), "going".into()),
            ("o/c/2".into(), "coming".into())
        ]
    );
    assert!(t.press("Take 2", 100, 100, true));
    assert_eq!(t.word(), "Locked");
    carry(&mut t, &mut ds, &[]);
    let m = redraw(&ds);
    t.check(&m, &ds, 200, true);
    assert_eq!(t.state(&m, 200, true).quiet, "2 taken 14:32");
    assert_eq!(now(&ds, "c", 1), []);
    assert_eq!(now(&ds, "c", 2), [("Laptop play".to_string(), 2)]);
    // A double press does not unlock it again.
    t.press("Locked", 100 + REST_MS - 1, 900, true);
    assert_eq!(t.word(), "Locked");
    t.press("Locked", 100 + REST_MS, 901, true);
    assert_eq!(t.word(), "Edit");
    t.press("Edit", 2000, 2000, true);
    assert_eq!(t.word(), "Locked");
}

#[test]
fn an_edit_is_dropped_by_pressing_it_again_and_all_by_cancel() {
    let (m, ds) = mockup_system();
    let mut t = edit();
    let (kick, snare) = (row_of(&m, "Stage 1-8", 1), row_of(&m, "Stage 1-8", 2));
    let c1 = col_key("c", 1);
    t.edit(&m, &ds, &snare, &c1);
    assert_eq!(
        t.edit(&m, &ds, &snare, &c1),
        "Snare → Console In 1 · dropped"
    );
    assert_eq!(t.word(), "Edit");
    // Another in its place; then the one that plays: back to what plays now.
    t.edit(&m, &ds, &snare, &c1);
    t.edit(&m, &ds, &row_of(&m, "Stage 1-8", 3), &c1);
    assert_eq!(t.word(), "Take 1");
    assert!(t.edit(&m, &ds, &kick, &c1).ends_with("dropped"));
    assert_eq!(t.word(), "Edit");
    t.edit(&m, &ds, &kick, &c1);
    t.edit(&m, &ds, &snare, &col_key("l", 1));
    assert_eq!(t.cancel(), "2 cancelled");
    assert_eq!(t.word(), "Locked");
    assert!(marks(&t, &m).is_empty());
}

#[test]
fn held_it_is_direct_but_not_while_edits_wait() {
    let (m, ds) = mockup_system();
    let mut t = Take::default();
    assert_eq!(t.hold(1, 700), "");
    assert_eq!(t.word(), "Direct");
    t.press("Direct", 1000, 1000, true);
    assert_eq!(t.word(), "Locked");
    t.press("Locked", 1100, 1100, true);
    t.edit(&m, &ds, &row_of(&m, "Stage 1-8", 2), &col_key("c", 1));
    assert_eq!(t.hold(1200, 1900), "1 wait: TAKE or CANCEL first");
    assert_eq!(t.word(), "Take 1");
    // It ends by itself, and says so before; when the page is left, at once.
    let mut t = Take::default();
    t.hold(0, 0);
    t.pressed(1000);
    let quiet = |t: &Take, at| t.state(&m, at, true).quiet;
    t.check(&m, &ds, 1000 + DIRECT_MS - DIRECT_SAYS_MS - 1, true);
    assert_eq!(
        quiet(&t, 1000 + DIRECT_MS - DIRECT_SAYS_MS - 1),
        "Each press switches at once"
    );
    assert_eq!(
        quiet(&t, 1000 + DIRECT_MS - DIRECT_SAYS_MS),
        "Locks in 30 s"
    );
    assert!(t.beat(1000 + DIRECT_MS, 0));
    assert_eq!(t.word(), "Locked");
    t.hold(400_000, 400_000);
    t.away();
    assert_eq!(t.word(), "Locked");
}

#[test]
fn what_somebody_else_changed_leaves_the_count_and_says_so() {
    let (m, mut ds) = mockup_system();
    let mut t = edit();
    let snare = row_of(&m, "Stage 1-8", 2);
    t.edit(&m, &ds, &snare, &col_key("c", 1));
    t.edit(&m, &ds, &snare, &col_key("l", 1));
    route(&mut ds, "c", "Laptop play", 1, 1, true);
    let m = redraw(&ds);
    t.check(&m, &ds, 5000, true);
    assert_eq!(t.word(), "Take 1");
    assert_eq!(t.state(&m, 5000, true).bad, "Console In 1 changed since");
    assert!(marks(&t, &m).contains(&("o/c/1".into(), "refused".into())));
    // The count changed a moment ago, or while the button was down: no take.
    assert!(!t.press("Take 2", 4000, 5001, true));
    assert!(!t.press("Take 1", 5000 + REST_MS - 1, 6000, true));
    assert_eq!(t.word(), "Take 1");
    // Changed back, it stays out until it is planned anew.
    route(&mut ds, "c", "Stage 1-8", 1, 1, true);
    let m = redraw(&ds);
    t.check(&m, &ds, 6000, true);
    assert_eq!(t.word(), "Take 1");
    t.edit(&m, &ds, &snare, &col_key("c", 1));
    assert_eq!(t.word(), "Take 2");
    // Taken with one changed: the result says which.
    route(&mut ds, "c", "Laptop play", 1, 1, true);
    let m = redraw(&ds);
    t.check(&m, &ds, 7000, true);
    assert!(t.press("Take 1", 9000, 9000, true));
    carry(&mut t, &mut ds, &[]);
    let m = redraw(&ds);
    t.check(&m, &ds, 9100, true);
    assert_eq!(t.state(&m, 9100, true).bad, "1 of 2 taken 14:32");
    let l = t.list();
    assert_eq!(l.steps[0].red, "Console In 1 changed since");
    assert_eq!(l.steps[0].after, "Current: Laptop play · 1 Play L");
    assert_eq!(
        now(&ds, "c", 1),
        [("Laptop play".to_string(), 1)],
        "theirs stands"
    );
}

#[test]
fn done_elsewhere_already_there_is_nothing_left_to_take() {
    let (m, mut ds) = mockup_system();
    let mut t = edit();
    t.edit(&m, &ds, &row_of(&m, "Stage 1-8", 2), &col_key("c", 1));
    let before = redraw(&ds);
    t.check(&before, &ds, 4000, true);
    assert_eq!(t.state(&before, 4000, true).done, "");
    route(&mut ds, "c", "Stage 1-8", 2, 1, true);
    let m = redraw(&ds);
    t.check(&m, &ds, 5000, true);
    assert_eq!(t.word(), "Edit");
    // It is said by name, once.
    let done = "Snare → Console In 1 · already done elsewhere";
    assert_eq!(t.state(&m, 5000, true).done, done);
    t.check(&m, &ds, 5100, true);
    assert_eq!(t.state(&m, 5100, true).done, "");
}

/// A take that failed in part and that nobody has seen outlives a reload, as it was; in Direct it
/// does not stand before what a press did.
#[test]
fn a_failure_nobody_has_seen_outlives_a_reload() {
    let (m, mut ds) = mockup_system();
    let snare = row_of(&m, "Stage 1-8", 2);
    let mut t = edit();
    t.edit(&m, &ds, &snare, &col_key("c", 1));
    t.edit(&m, &ds, &snare, &col_key("l", 1));
    assert!(t.press("Take 2", 10, 10, true));
    carry(&mut t, &mut ds, &["l"]);
    let m = redraw(&ds);
    t.check(&m, &ds, 20, true);
    let list = t.list();
    assert_eq!(list.title, "1 of 2 taken");
    let mut kept = Take::restored(&t.saved(), "15:55");
    // Somebody changes what was taken, before the page has read it: it was taken all the same.
    route(&mut ds, "c", "Laptop play", 1, 1, true);
    let m = redraw(&ds);
    kept.check(&m, &ds, 5, true);
    let s = kept.state(&m, 5, true);
    assert_eq!((s.word.as_str(), s.failed), ("Locked", true));
    assert_eq!(s.bad, "1 of 2 taken 14:32", "by the time it was taken");
    assert_eq!(
        (kept.list().title, kept.list().again),
        (list.title, list.again)
    );
    assert_eq!(Take::restored(&kept.saved(), "16:00").saved(), kept.saved());
    kept.hold(2000, 2000);
    let s = kept.state(&m, 2000, true);
    assert_eq!((s.bad.as_str(), s.failed), ("", true));
    kept.hold(3000, 3000);
    assert_eq!(kept.state(&m, 3000, true).bad, "1 of 2 taken 14:32");
    // Seen, a reload ends it.
    t.opened();
    assert_eq!(t.saved(), "");
}

#[test]
fn a_change_in_the_last_instant_is_not_overwritten() {
    let (m, mut ds) = mockup_system();
    let mut t = edit();
    t.edit(&m, &ds, &row_of(&m, "Stage 1-8", 2), &col_key("c", 1));
    t.edit(&m, &ds, &row_of(&m, "Stage 1-8", 1), &col_key("c", 2));
    assert!(t.press("Take 2", 10, 10, true));
    route(&mut ds, "c", "Laptop play", 1, 1, true);
    carry(&mut t, &mut ds, &[]);
    let m = redraw(&ds);
    t.check(&m, &ds, 20, true);
    assert_eq!(now(&ds, "c", 1), [("Laptop play".to_string(), 1)]);
    assert_eq!(now(&ds, "c", 2), [("Stage 1-8".to_string(), 1)]);
    assert_eq!(t.state(&m, 20, true).bad, "1 of 2 taken 14:32");
}

#[test]
fn a_device_that_goes_is_waited_for_then_leaves_the_count() {
    let (m, mut ds) = mockup_system();
    let mut t = edit();
    let snare = row_of(&m, "Stage 1-8", 2);
    t.edit(&m, &ds, &snare, &col_key("c", 1));
    t.edit(&m, &ds, &snare, &col_key("l", 1));
    at(&mut ds, "c").reachable = false;
    t.check(&m, &ds, 1000, true);
    let s = t.state(&m, 1000, true);
    assert_eq!((s.word.as_str(), s.off), ("Take 2", true));
    assert_eq!(s.bad, "Console is not reachable");
    assert!(!t.press("Take 2", 3000, 3000, true));
    t.check(&m, &ds, 1000 + LOST_MS, true);
    let s = t.state(&m, 1000 + LOST_MS + REST_MS, true);
    assert_eq!((s.word.as_str(), s.off), ("Take 1", false));
    assert_eq!(s.bad, "Console is not reachable");
    // Back, and as it was: counted again.
    at(&mut ds, "c").reachable = true;
    t.check(&m, &ds, 20_000, true);
    assert_eq!(t.word(), "Take 2");
    // Its entry gone for good, and a card without the output.
    let without: Vec<Device> = ds.iter().filter(|d| d.id != "c").cloned().collect();
    t.check(&m, &without, 30_000, true);
    t.check(&m, &without, 30_000 + LOST_MS, true);
    assert_eq!(t.word(), "Take 1");
    let p = at(&mut ds, "l").ports.as_mut().unwrap();
    p.retain(|p| p.id != to_output(1, 1).1);
    t.check(&m, &ds, 50_000, true);
    t.check(&m, &ds, 50_000 + LOST_MS, true);
    assert_eq!(t.state(&m, 60_000, true).bad, "Laptop Rec 1 not found");
}

/// Send `i` of device `id`, named `name` with input `input` on its channel `ch`.
fn send_now(ds: &mut [Device], id: &str, name: &str, ch: u16, input: u16) {
    let d = at(ds, id);
    let e = d.endpoints.as_mut().unwrap();
    let e = e.iter_mut().find(|e| e.direction == OcaIODirection::Output);
    let e = e.unwrap();
    e.user_label = name.into();
    e.channel_map.0.retain(|x| x.0 != ch);
    e.channel_map.0.push(crate::view::from_input(ch, input));
    d.send_states[0].name = name.into();
}

/// Another device at `id`'s address, or the one that was there.
fn is_device(ds: &mut [Device], id: &str, aid: u8) {
    at(ds, id).info.as_mut().unwrap().aid = [aid; 16];
}

#[test]
fn a_send_that_goes_is_not_taken() {
    let (m, mut ds) = mockup_system();
    let mut t = edit();
    t.edit(&m, &ds, &row_of(&m, "Laptop play", 1), &col_key("c", 1));
    send_now(&mut ds, "l", "Other", 1, 1);
    let m = redraw(&ds);
    t.check(&m, &ds, 1000, true);
    assert_eq!(t.word(), "Take 0");
    assert_eq!(t.state(&m, 1000, true).bad, "Play L changed since");
    assert!(!t.press("Take 0", 20_000, 20_000, true));
    assert!(t.drop_edit(0).ends_with("dropped"));
    assert_eq!(t.word(), "Edit");
}

#[test]
fn a_stream_of_no_engine_that_goes_is_waited_for_and_from_elsewhere_is_another() {
    let (_, mut ds) = mockup_system();
    at(&mut ds, "s").streams_seen = vec![seen("Mic", "239.9.9.9:5004", 1, "192.0.2.77")];
    let m = redraw(&ds);
    let mut t = edit();
    t.edit(&m, &ds, &row_of(&m, "Mic", 1), &col_key("c", 1));
    let mut gone = ds.clone();
    at(&mut gone, "s").streams_seen.clear();
    let without = redraw(&gone);
    let mut u = t.clone();
    u.check(&without, &gone, 1000, true);
    assert!(u.state(&without, 1000, true).off);
    u.check(&without, &gone, 1000 + LOST_MS, true);
    assert_eq!(u.state(&without, 11_000, true).bad, "Mic 1 not found");
    at(&mut ds, "s").streams_seen[0] = seen("Mic", "239.9.9.9:5004", 1, "192.0.2.78");
    let m = redraw(&ds);
    t.check(&m, &ds, 1000, true);
    assert_eq!(t.state(&m, 1000, true).bad, "Mic 1 changed since");
}

#[test]
fn another_device_at_the_address_is_not_the_planned_one() {
    let (_, mut ds) = mockup_system();
    is_device(&mut ds, "c", 7);
    let m = redraw(&ds);
    let mut t = edit();
    let kick = row_of(&m, "Stage 1-8", 1);
    t.edit(&m, &ds, &kick, &col_key("c", 2));
    t.edit(&m, &ds, &kick, &col_key("l", 1));
    let planned = t.clone();
    is_device(&mut ds, "c", 8);
    t.check(&m, &ds, 1000, true);
    let s = t.state(&m, 1000, true);
    assert_eq!((s.word.as_str(), s.off), ("Take 1", true), "it rests");
    assert_eq!(s.bad, "Console is another device now");
    let s = t.state(&m, 1000 + REST_MS, true);
    assert_eq!((s.word.as_str(), s.off), ("Take 1", false));
    assert_eq!(s.bad, "Console is another device now");
    assert_eq!(t.list().steps[0].mark, "refused");
    // The first is back: it stays out until it is planned anew.
    is_device(&mut ds, "c", 7);
    t.check(&m, &ds, 2000, true);
    assert_eq!(t.word(), "Take 1");
    t.edit(&m, &ds, &kick, &col_key("c", 2));
    assert_eq!(t.word(), "Take 2");
    // It plays by chance what was planned: that is not done already.
    let mut t = planned.clone();
    let mut other = ds.clone();
    is_device(&mut other, "c", 8);
    route(&mut other, "c", "Stage 1-8", 1, 2, true);
    t.check(&redraw(&other), &other, 1000, true);
    assert_eq!(t.list().steps[0].red, "Console is another device now");
    // Another between the press and its turn.
    let mut t = planned;
    assert!(t.press("Take 2", 10, 10, true));
    is_device(&mut ds, "c", 8);
    let before = now(&ds, "c", 2);
    carry(&mut t, &mut ds, &[]);
    let m = redraw(&ds);
    t.check(&m, &ds, 20, true);
    assert_eq!(now(&ds, "c", 2), before);
    assert_eq!(now(&ds, "l", 1), [("Stage 1-8".to_string(), 1)]);
    let l = t.list();
    assert_eq!(l.title, "1 of 2 taken");
    assert_eq!(l.steps[0].red, "Console is another device now");
    assert_eq!(
        l.steps[0].after, "Current route not confirmed.",
        "what the other plays is not said"
    );
    // Not known yet which it is: neither planned on nor taken.
    at(&mut ds, "c").info = None;
    let mut t = edit();
    let said = t.edit(&m, &ds, &kick, &col_key("c", 3));
    assert!(said.contains("being read"), "{said}");
    // An engine that has no device info goes by its name.
    at(&mut ds, "c").unsupported.push("deviceInfo".into());
    t.edit(&m, &ds, &kick, &col_key("c", 3));
    assert_eq!(t.word(), "Take 1");
}

#[test]
fn without_an_id_a_device_is_its_address_and_name() {
    let (m, mut ds) = mockup_system();
    let mut t = edit();
    t.edit(&m, &ds, &row_of(&m, "Stage 1-8", 1), &col_key("c", 2));
    at(&mut ds, "c").name = "Monitor desk".into();
    let m = redraw(&ds);
    t.check(&m, &ds, 1000, true);
    // No ID on either side: it is not for certain another device.
    assert_eq!(
        t.state(&m, 1000, true).bad,
        "It is not certain that this is still Console. Press again to change it"
    );
}

#[test]
fn a_send_channel_with_another_input_is_not_the_planned_sound() {
    let kick_to_c2 = |ds: &[Device]| {
        let mut t = edit();
        let m = redraw(ds);
        t.edit(&m, ds, &row_of(&m, "Stage 1-8", 1), &col_key("c", 2));
        assert_eq!(t.word(), "Take 1");
        t
    };
    let (_, mut ds) = mockup_system();
    is_device(&mut ds, "s", 9);
    let bad = |t: &mut Take, ds: &[Device]| {
        let m = redraw(ds);
        t.check(&m, ds, 1000, true);
        (t.word(), t.state(&m, 1000, true).bad)
    };
    let out = |why: &str| ("Take 0".to_string(), why.to_string());
    // Another input; and back again, it stays out.
    let mut t = kick_to_c2(&ds);
    send_now(&mut ds, "s", "Stage 1-8", 1, 8);
    assert_eq!(bad(&mut t, &ds), out("Kick changed since"));
    assert_eq!(t.list().steps[0].what, "Stage 1-8 · 1 Kick");
    send_now(&mut ds, "s", "Stage 1-8", 1, 1);
    assert_eq!(bad(&mut t, &ds), out("Kick changed since"));
    // Another channel's input is no concern of it.
    let mut t = kick_to_c2(&ds);
    send_now(&mut ds, "s", "Stage 1-8", 2, 8);
    assert_eq!(bad(&mut t, &ds).0, "Take 1");
    // Renamed; made anew under the same name; another device sends it.
    send_now(&mut ds, "s", "Stage", 1, 1);
    assert_eq!(bad(&mut t, &ds), out("Kick changed since"));
    send_now(&mut ds, "s", "Stage 1-8", 1, 1);
    let mut t = kick_to_c2(&ds);
    let was = ds.clone();
    let s = at(&mut ds, "s");
    s.endpoints.as_mut().unwrap()[0].id_internal = 44;
    s.send_states[0].endpoint = 44;
    assert_eq!(bad(&mut t, &ds), out("Kick changed since"));
    let mut ds = was;
    let mut t = kick_to_c2(&ds);
    is_device(&mut ds, "s", 10);
    assert_eq!(bad(&mut t, &ds), out("Stagebox A is another device now"));
    // Its device out of reach: which input it carries cannot be told.
    is_device(&mut ds, "s", 9);
    let mut t = kick_to_c2(&ds);
    at(&mut ds, "s").reachable = false;
    let m = redraw(&ds);
    t.check(&m, &ds, 1000, true);
    let s = t.state(&m, 1000, true);
    assert_eq!(
        (s.off, s.bad.as_str()),
        (true, "Stagebox A is not reachable")
    );
    let said = edit().edit(&m, &ds, &row_of(&m, "Stage 1-8", 1), &col_key("c", 2));
    assert_eq!(said, "Stagebox A is not reachable");
    at(&mut ds, "s").reachable = true;
    assert_eq!(bad(&mut t, &ds).0, "Take 1");
    // What is to go off is not judged by its send.
    let mut u = edit();
    u.edit(&m, &ds, &row_of(&m, "Stage 1-8", 1), &col_key("c", 1));
    // Changed between the press and its turn.
    assert!(t.press("Take 1", 5000, 5000, true));
    assert_eq!(t.devices("c"), ["s"]);
    send_now(&mut ds, "s", "Stage 1-8", 1, 8);
    assert_eq!(bad(&mut u, &ds).0, "Take 1");
    carry(&mut t, &mut ds, &[]);
    assert_eq!(now(&ds, "c", 2), [("Stage 1-8".to_string(), 2)]);
    assert_eq!(t.list().steps[0].red, "Kick changed since");
}

/// Two renamed crosswise: the list says each device, input and output by the name it has now, and
/// a take right after that is refused, as after any change of what the list says.
#[test]
fn the_lists_names_are_those_of_now() {
    let (_, mut ds) = mockup_system();
    for (id, n) in [("c", 1), ("l", 2), ("s", 3)] {
        is_device(&mut ds, id, n);
    }
    let m = redraw(&ds);
    let mut t = edit();
    t.edit(&m, &ds, &row_of(&m, "Stage 1-8", 1), &col_key("c", 2));
    t.edit(&m, &ds, &row_of(&m, "Stage 1-8", 2), &col_key("l", 1));
    t.check(&m, &ds, 900, true);
    at(&mut ds, "c").name = "Laptop".into();
    at(&mut ds, "l").name = "Console".into();
    for (id, i, name) in [("s", 1, "Snare"), ("s", 2, "Kick"), ("c", 2, "Aux")] {
        let dir = if id == "s" {
            OcaIODirection::Input
        } else {
            OcaIODirection::Output
        };
        let p = at(&mut ds, id).ports.as_mut().unwrap().iter_mut();
        for p in p.filter(|p| p.id.direction == dir && p.id.index == i) {
            p.role = name.into();
        }
    }
    let m = redraw(&ds);
    t.check(&m, &ds, 1000, true);
    let said = |t: &Take| -> Vec<String> {
        let l = t.list().steps;
        l.iter()
            .map(|s| format!("{} {} {} {}", s.heading, s.out, s.what, s.after))
            .collect()
    };
    assert_eq!(
        said(&t),
        [
            "Console Rec 1 Stage 1-8 · 2 Kick Previous: Console mix · 1 Main L",
            "Laptop Aux Stage 1-8 · 1 Snare Previous: Stage 1-8 · 2 Kick",
        ]
    );
    assert!(!t.press("Take 2", 1000 + REST_MS - 1, 1800, true));
    assert!(t.press("Take 2", 1000 + REST_MS, 1800, true));
}

/// Stops subscription `id` of `d`, or starts it.
fn turned(d: &mut Device, id: u32, on: bool) {
    for s in d.states.iter_mut().filter(|s| s.endpoint == id) {
        s.fine = if on { 3 } else { 0 };
    }
}

#[test]
fn what_a_stopped_subscription_brings_is_said_before() {
    let (_, mut ds) = mockup_system();
    // Console's subscription to Stage 1-8, on its outputs 1 to 6.
    turned(at(&mut ds, "c"), 2, false);
    let m = redraw(&ds);
    let row = row_of(&m, "Stage 1-8", 8);
    let mut t = edit();
    let said = t.edit(&m, &ds, &row, &col_key("c", 1));
    let five = "In 2, In 3, In 4, In 5, In 6";
    assert_eq!(said, format!("Vox → Console In 1 · also starts: {five}"));
    assert_eq!(t.list().steps[0].also, format!("also starts: {five}"));
    // One of them with an edit of its own is not said twice.
    t.edit(&m, &ds, &row_of(&m, "Laptop play", 1), &col_key("c", 3));
    t.check(&m, &ds, 1000, true);
    assert_eq!(
        t.list().steps[0].also,
        "also starts: In 2, In 4, In 5, In 6"
    );
    assert_eq!(t.list().steps[1].also, "");
    // What it brings changes: no take in that moment; and none of it in the last instant.
    let mut late = t.clone();
    at(&mut ds, "c").endpoints.as_mut().unwrap()[1]
        .channel_map
        .0
        .retain(|x| x.0 != 6);
    let m = redraw(&ds);
    t.check(&m, &ds, 5000, true);
    assert_eq!(t.list().steps[0].also, "also starts: In 2, In 4, In 5");
    assert!(!t.press("Take 2", 5000 + REST_MS - 1, 6000, true));
    assert!(late.press("Take 2", 6000, 6000, true));
    let mut then = ds.clone();
    carry(&mut late, &mut then, &[]);
    let m = redraw(&then);
    late.check(&m, &then, 6001, true);
    assert_eq!(late.list().title, "1 of 2 taken");
    assert_eq!(late.list().steps[0].red, "Console In 1 changed since");
    assert!(plays(at(&mut then, "c"), 2).iter().all(|p| !p.on));
    // Taken: it says what it started.
    assert!(t.press("Take 2", 7000, 7000, true));
    carry(&mut t, &mut ds, &[]);
    let m = redraw(&ds);
    t.check(&m, &ds, 7001, true);
    assert_eq!(t.list().title, "2 taken");
    assert_eq!(t.list().steps[0].also, "also started: In 2, In 4, In 5");
    assert!(plays(at(&mut ds, "c"), 2).iter().all(|p| p.on));
}

/// Once the list was opened, each new fault is said again.
#[test]
fn a_fault_after_the_list_was_opened_is_said() {
    let (m, mut ds) = mockup_system();
    let mut t = edit();
    let snare = row_of(&m, "Stage 1-8", 2);
    t.edit(&m, &ds, &snare, &col_key("c", 1));
    t.edit(&m, &ds, &snare, &col_key("l", 1));
    t.edit(&m, &ds, &snare, &col_key("amp", 1));
    t.opened();
    route(&mut ds, "c", "Laptop play", 1, 1, true);
    let m = redraw(&ds);
    t.check(&m, &ds, 5000, true);
    let bad = |t: &Take, at| t.state(&m, at, true).bad;
    assert_eq!(bad(&t, 9000), "Console In 1 changed since");
    t.opened();
    t.check(&m, &ds, 9000, true);
    assert_eq!(bad(&t, 9000), "", "seen");
    let mut late = ds.clone();
    route(&mut late, "l", "Laptop play", 1, 1, true);
    t.check(&redraw(&late), &late, 10_000, true);
    assert_eq!(bad(&t, 20_000), "Laptop Rec 1 changed since");
    t.opened();
    // One that waits, and then leaves the count: said both times, seen or not.
    at(&mut late, "amp").reachable = false;
    t.check(&redraw(&late), &late, 30_000, true);
    assert_eq!(bad(&t, 30_000), "Amp rack is not reachable");
    t.opened();
    t.check(&redraw(&late), &late, 30_000 + LOST_MS, true);
    let s = t.state(&m, 50_000, true);
    assert_eq!((s.word.as_str(), s.off), ("Take 0", true));
    assert_eq!(s.bad, "Amp rack is not reachable");
    t.opened();
    let bad = t.state(&m, 50_000, true).bad;
    assert_eq!(bad, "Amp rack is not reachable", "a grey TAKE 0 says why");
}

/// A grey TAKE says why, in the line and at the line of the list; and nothing holds it for good.
#[test]
fn a_take_that_cannot_be_pressed_says_why() {
    let (m, mut ds) = mockup_system();
    let mut t = edit();
    let snare = row_of(&m, "Stage 1-8", 2);
    t.edit(&m, &ds, &snare, &col_key("c", 1));
    t.edit(&m, &ds, &snare, &col_key("l", 1));
    t.opened();
    let said = |t: &Take, at, live| {
        let s = t.state(&m, at, live);
        assert_eq!(
            s.off,
            !t.clone().press(&t.word(), at, at, live),
            "{}",
            s.bad
        );
        assert!(!s.off || !s.bad.is_empty());
        (s.word, s.bad)
    };
    at(&mut ds, "c").endpoints_stale = true;
    t.check(&m, &ds, 1000, true);
    let of = |w: &str, b: &str| (w.to_string(), b.to_string());
    assert_eq!(said(&t, 1000, true), of("Take 2", "Console is being read"));
    assert_eq!(t.list().steps[0].red, "Console is being read");
    assert_eq!(t.list().steps[0].mark, "coming");
    assert_eq!(t.list().steps[1].red, "");
    // Read for good, it leaves the count as a lost one does.
    t.check(&m, &ds, 1000 + LOST_MS - 1, true);
    assert_eq!(t.word(), "Take 2");
    t.check(&m, &ds, 1000 + LOST_MS, true);
    assert_eq!(
        said(&t, 12_000, true),
        of("Take 1", "Console is being read")
    );
    at(&mut ds, "c").endpoints_stale = false;
    t.check(&m, &ds, 20_000, true);
    assert_eq!(
        said(&t, 20_100, true),
        of("Take 2", "The list has just changed")
    );
    assert_eq!(said(&t, 21_000, true), of("Take 2", ""));
    assert_eq!(
        said(&t, 21_000, false),
        of("Take 2", "Not connected: TAKE waits")
    );
    // A plan that a reload kept.
    let again = Take::restored(&t.saved(), "");
    assert_eq!(said(&again, 1, true).1, "Console is being read");
    // The take before waits for a device that does not answer.
    assert!(t.press("Take 2", 21_000, 21_000, true));
    t.answered("c", "", "14:32");
    t.press("Locked", 30_000, 30_000, true);
    t.edit(&m, &ds, &snare, &col_key("amp", 1));
    assert_eq!(said(&t, 31_000, true).1, "The last TAKE waits for Laptop");
    t.answered("l", "", "14:33");
    assert!(!t.state(&m, 31_000, true).off);
}

/// A name that comes and goes holds TAKE once, not for good.
#[test]
fn a_name_that_flickers_does_not_hold_take() {
    let (_, mut ds) = mockup_system();
    is_device(&mut ds, "c", 7);
    let m = redraw(&ds);
    let mut t = edit();
    t.edit(&m, &ds, &row_of(&m, "Stage 1-8", 2), &col_key("c", 1));
    let mut held = 0;
    for i in 0..100u64 {
        let now = 1000 + i * 400;
        at(&mut ds, "c").name = ["Console", "Desk"][i as usize % 2].into();
        t.check(&redraw(&ds), &ds, now, true);
        held += u32::from(t.state(&m, now, true).off);
    }
    // The second change holds it on from the first.
    assert!((1..=5).contains(&held), "{held}");
    assert_eq!(t.list().steps[0].heading, "Desk");
    assert!(t.press("Take 1", 41_000, 41_000, true));
}

/// What failed, and nobody has seen, outlives the next take.
#[test]
fn a_failure_nobody_has_seen_outlives_the_next_take() {
    let (m, mut ds) = mockup_system();
    let snare = row_of(&m, "Stage 1-8", 2);
    let mut t = edit();
    t.edit(&m, &ds, &snare, &col_key("c", 1));
    t.edit(&m, &ds, &snare, &col_key("l", 1));
    t.edit(&m, &ds, &snare, &col_key("lobby", 1));
    assert!(t.press("Take 3", 10, 10, true));
    carry(&mut t, &mut ds, &["l", "lobby"]);
    let m = redraw(&ds);
    t.check(&m, &ds, 20, true);
    let seen = t.clone();
    let next = |mut t: Take, open: bool| {
        if open {
            t.opened();
        }
        let mut ds = ds.clone();
        t.press("Locked", 5000, 5000, true);
        assert_eq!(t.state(&m, 5000, true).failed, !open);
        t.edit(&m, &ds, &snare, &col_key("amp", 1));
        t.edit(&m, &ds, &snare, &col_key("lobby", 1));
        assert!(t.press("Take 2", 6000, 6000, true));
        // Reloaded in the middle of it.
        let kept = Take::restored(&t.saved(), "14:50");
        carry(&mut t, &mut ds, &[]);
        let m = redraw(&ds);
        [t, kept].map(|mut t| {
            t.check(&m, &ds, 6100, true);
            let l = t.list();
            (
                l.title,
                l.again,
                l.steps.len(),
                t.state(&m, 6100, true).failed,
            )
        })
    };
    let kept = (
        "2 taken, 1 not before".to_string(),
        "Plan again".to_string(),
        3,
        true,
    );
    assert_eq!(next(t, false), [kept.clone(), kept]);
    let gone = ("2 taken".to_string(), String::new(), 2, false);
    assert_eq!(next(seen, true), [gone.clone(), gone]);
}

/// Planned again after another device came to the address: the list says that it is another.
#[test]
fn planned_again_on_another_device_it_says_so() {
    let (_, mut ds) = mockup_system();
    is_device(&mut ds, "c", 7);
    let m = redraw(&ds);
    let snare = row_of(&m, "Stage 1-8", 2);
    let c1 = col_key("c", 1);
    let mut t = edit();
    t.edit(&m, &ds, &snare, &c1);
    t.edit(&m, &ds, &snare, &col_key("l", 1));
    let mut anew = t.clone();
    is_device(&mut ds, "c", 8);
    let was = "Previous: Stage 1-8 · 1 Kick · another device than before";
    anew.check(&m, &ds, 100, true);
    let said = "Snare → Console In 1 · another device than before";
    assert_eq!(anew.edit(&m, &ds, &snare, &c1), said);
    assert_eq!(anew.list().steps[0].after, was);
    assert!(t.press("Take 2", 10, 10, true));
    carry(&mut t, &mut ds, &[]);
    t.check(&redraw(&ds), &ds, 20, true);
    assert_eq!(t.again(&m, &ds), said);
    t.check(&m, &ds, 5000, true);
    assert_eq!(
        (t.word().as_str(), t.list().steps[0].after.as_str()),
        ("Take 1", was)
    );
    let mut kept = Take::restored(&t.saved(), "");
    kept.check(&m, &ds, 1, true);
    assert_eq!(kept.list().steps[0].after, was);
    // On the same one, nothing is said.
    let mut t = edit();
    t.edit(&m, &ds, &snare, &c1);
    route(&mut ds, "c", "Laptop play", 1, 1, true);
    let m = redraw(&ds);
    t.check(&m, &ds, 100, true);
    t.edit(&m, &ds, &snare, &c1);
    assert_eq!(t.list().steps[0].after, "Previous: Laptop play · 1 Play L");
}

/// Unlocked with nothing planned, it locks after a sleep, whichever clock stood still, and after
/// five minutes; edits that wait stay.
#[test]
fn what_is_unlocked_with_nothing_planned_ends_by_itself() {
    let (m, ds) = mockup_system();
    for direct in [true, false] {
        let open = || {
            let mut t = Take::default();
            if direct {
                t.hold(0, 0);
            } else {
                t.press("Locked", 0, 0, true);
            }
            assert!(!t.beat(1000, 50_000));
            assert!(!t.beat(2000, 51_000));
            t
        };
        for (now, wall) in [(2500, 73_000), (24_000, 51_500), (24_000, 73_000)] {
            let mut t = open();
            assert!(t.beat(now, wall));
            assert_eq!(t.word(), "Locked");
        }
        // A clock set back is no sleep; five minutes are.
        let mut t = open();
        assert!(!t.beat(3000, 10));
        let end = DIRECT_MS - DIRECT_SAYS_MS;
        assert_ne!(t.state(&m, end - 1, true).quiet, "Locks in 30 s");
        assert_eq!(t.state(&m, end, true).quiet, "Locks in 30 s");
        t.pressed(4000);
        for s in 4..304 {
            assert!(!t.beat(s * 1000 - 1, s * 1000), "{s}");
        }
        assert!(t.beat(304_000, 304_000));
    }
    let mut t = edit();
    t.edit(&m, &ds, &row_of(&m, "Stage 1-8", 2), &col_key("c", 1));
    t.beat(1000, 1000);
    assert!(!t.beat(2 * DIRECT_MS, 2 * DIRECT_MS));
    t.check(&m, &ds, 2 * DIRECT_MS, true);
    assert_eq!(t.word(), "Take 1");
    // The five minutes begin as the last edit goes.
    t.drop_edit(0);
    assert!(!t.beat(2 * DIRECT_MS + 1000, 2 * DIRECT_MS + 1000));
    assert_eq!(t.word(), "Edit");
}

#[test]
fn without_the_pages_own_link_the_edits_stay_and_take_waits() {
    let (m, ds) = mockup_system();
    let mut t = edit();
    t.edit(&m, &ds, &row_of(&m, "Stage 1-8", 2), &col_key("c", 1));
    t.check(&m, &[], 1000, false);
    assert!(t.state(&m, 1000, false).off);
    assert_eq!(t.word(), "Take 1");
    assert!(!t.press("Take 1", 2000, 2000, false));
    assert!(t.press("Take 1", 2000, 2000, true));
}

#[test]
fn a_part_that_fails_is_named_with_what_plays_now() {
    let (m, mut ds) = mockup_system();
    let mut t = edit();
    let snare = row_of(&m, "Stage 1-8", 2);
    t.edit(&m, &ds, &snare, &col_key("c", 1));
    t.edit(&m, &ds, &snare, &col_key("l", 1));
    t.edit(&m, &ds, &row_of(&m, "Console mix", 1), &col_key("amp", 1));
    assert!(t.press("Take 3", 10, 10, true));
    assert_eq!(t.devices(""), ["amp", "c", "l"]);
    carry(&mut t, &mut ds, &["l"]);
    let m = redraw(&ds);
    t.check(&m, &ds, 20, true);
    let s = t.state(&m, 20, true);
    assert_eq!((s.bad.as_str(), s.failed), ("2 of 3 taken 14:32", true));
    let l = t.list();
    assert_eq!(
        (l.title.as_str(), l.again.as_str()),
        ("2 of 3 taken", "Plan again")
    );
    let not = &l.steps[0];
    assert_eq!((not.heading.as_str(), not.mark), ("Not taken", "refused"));
    assert_eq!(not.what, "Laptop ← Stage 1-8 · 2 Snare");
    assert_eq!(not.red, "the device did not answer");
    assert_eq!(not.after, "Current: Console mix · 1 Main L");
    assert_eq!(l.steps[1].heading, "Taken 2");
    assert_eq!(
        (l.steps[1].what.as_str(), l.steps[1].mark),
        ("Amp rack · off", "none")
    );
    const UNSURE: &str = "Current route not confirmed.";
    // It gave no answer: what it plays is said only once it was read again.
    let mut silent = t.clone();
    silent.last[2].silent = true;
    silent.check(&m, &ds, 25, true);
    assert_eq!(silent.list().steps[0].after, UNSURE);
    silent.check(&m, &[], 26, true);
    silent.check(&m, &ds, 27, true);
    assert_ne!(silent.list().steps[0].after, UNSURE);
    // While it cannot be asked, nothing is said of what it plays.
    at(&mut ds, "l").reachable = false;
    let mut u = t.clone();
    u.check(&m, &ds, 30, true);
    assert_eq!(u.list().steps[0].after, UNSURE);
    at(&mut ds, "l").reachable = true;
    // Planned again, and taken.
    t.again(&m, &ds);
    assert_eq!(t.word(), "Take 1");
    assert!(t.press("Take 1", 5000, 5000, true));
    carry(&mut t, &mut ds, &[]);
    let m = redraw(&ds);
    t.check(&m, &ds, 5100, true);
    assert_eq!(t.state(&m, 5100, true).quiet, "1 taken 14:32");
}

#[test]
fn a_reload_keeps_the_edits_and_a_take_under_way_is_read_from_the_devices() {
    let (m, mut ds) = mockup_system();
    let mut t = edit();
    let snare = row_of(&m, "Stage 1-8", 2);
    t.edit(&m, &ds, &snare, &col_key("c", 1));
    t.edit(&m, &ds, &row_of(&m, "Console mix", 1), &col_key("amp", 1));
    let mut again = Take::restored(&t.saved(), "14:40");
    assert_eq!(again.word(), "Take 2");
    assert!(
        again.state(&m, 0, true).off,
        "until every device is read again"
    );
    again.check(&m, &ds, 1000, true);
    assert!(!again.state(&m, 1000, true).off);
    assert_eq!(again.saved(), t.saved());
    // Reloaded in mid-take: one engine had done its part.
    assert!(t.press("Take 2", 10, 10, true));
    let kept = t.saved();
    let calls = t.plan(&ds, "c").unwrap();
    apply(at(&mut ds, "c"), &calls);
    let m = redraw(&ds);
    let mut again = Take::restored(&kept, "14:40");
    again.check(&m, &ds, 2000, true);
    assert_eq!(again.word(), "Locked");
    assert_eq!(again.state(&m, 2000, true).bad, "1 of 2 taken 14:40");
    let cut = t.saved().replace("Snare", "");
    for bad in [
        "",
        "x",
        "\u{7}\u{7}",
        "\u{6}\u{6}\u{7}",
        &cut[..cut.len() / 2],
    ] {
        Take::restored(bad, "").check(&m, &ds, 1, true);
    }
    assert_eq!(Take::default().saved(), "");
}

#[test]
fn one_call_for_each_subscription() {
    let (_, ds) = mockup_system();
    let l = ds.iter().find(|d| d.id == "l").unwrap();
    // Two outputs from one subscription to another: one map each, the growing one first.
    let calls = take_plan(l, &[(1, by("Stage 1-8", 1)), (2, by("Stage 1-8", 2))]).unwrap();
    assert!(
        matches!(&calls[..], [Call::SetMap { id: 2, map, .. }, Call::Delete { id: 3 }] if map.len() == 4),
        "{calls:?}"
    );
    // Two new streams: two redundant sets of their own.
    let calls = take_plan(l, &[(1, by("A", 1)), (2, by("B", 1))]).unwrap();
    let sets: Vec<u16> = calls
        .iter()
        .filter_map(|c| match c {
            Call::Add { endpoint } => Some(endpoint.redundant_set_id),
            _ => None,
        })
        .collect();
    assert!(sets.len() == 2 && sets[0] != sets[1], "{calls:?}");
    assert!(take_plan(l, &[(9, None)]).is_err());
    assert_eq!(take_plan(l, &[(1, by("Console mix", 1))]), Ok(vec![]));
}

/// One edit alone is what a press in Direct does.
#[test]
fn a_take_of_one_is_the_single_presss_plan() {
    let (_, ds) = mockup_system();
    for d in &ds {
        for out in 1..=ports_of(d).0.len() as u16 {
            for (name, ch) in [
                ("Stage 1-8", 1),
                ("Stage 1-8", 7),
                ("Console mix", 2),
                ("New", 3),
            ] {
                let on = !plays(d, out)
                    .iter()
                    .any(|p| p.name == name && p.channel == ch);
                let line = (out, by(name, ch).filter(|_| on));
                let (mut a, mut b) = (d.clone(), d.clone());
                apply(&mut a, &take_plan(d, &[line]).unwrap());
                apply(&mut b, &route_plan(d, (name, ""), ch, out, on).unwrap());
                let all = |d: &Device| (1..=8).map(|o| plays(d, o)).collect::<Vec<_>>();
                assert_eq!(all(&a), all(&b), "{} {out} {name} {ch}", d.id);
            }
        }
    }
}

/// A small generator, the same at every run.
struct Dice(u64);
impl Dice {
    fn roll(&mut self, n: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 % n as u64) as usize
    }
}

/// Two locks on one system, and somebody with neither: whatever they do, an output that is said
/// to be taken plays what was planned, one that is not plays what it did or what another gave
/// it, and no output nobody named changes.
#[test]
fn whatever_two_people_do_what_is_said_is_what_plays() {
    let names = ["Stage 1-8", "Console mix", "Laptop play"];
    let ids = ["s", "c", "l", "amp", "lobby"];
    for seed in 1..=50u64 {
        let mut dice = Dice(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1);
        let (_, mut ds) = mockup_system();
        let mut locks = [Take::default(), Take::default()];
        let mut at_ms = 0;
        for _ in 0..60 {
            at_ms += 900;
            let m = redraw(&ds);
            for t in &mut locks {
                t.check(&m, &ds, at_ms - 899, true);
            }
            let who = dice.roll(2);
            match dice.roll(10) {
                0 => {
                    let id = ids[dice.roll(5)];
                    let out = 1 + dice.roll(ports_of(at(&mut ds, id)).0.len()) as u16;
                    let (name, ch) = (names[dice.roll(3)], 1 + dice.roll(2) as u16);
                    route(&mut ds, id, name, ch, out, true);
                }
                1 => {
                    let all: Vec<Vec<Plays>> = ids
                        .iter()
                        .flat_map(|id| {
                            let d = ds.iter().find(|d| d.id == *id).unwrap();
                            (1..=8).map(|o| plays(d, o)).collect::<Vec<_>>()
                        })
                        .collect();
                    let t = &mut locks[who];
                    if t.count() == 0 {
                        continue;
                    }
                    assert!(t.press(&t.word(), at_ms, at_ms, true), "{}", t.word());
                    let planned = t.last.clone();
                    let lost = ids[dice.roll(5)];
                    carry(t, &mut ds, &[lost]);
                    let m = redraw(&ds);
                    t.check(&m, &ds, at_ms, true);
                    for (i, id) in ids.iter().enumerate() {
                        for out in 1..=8u16 {
                            let d = ds.iter().find(|d| d.id == *id).unwrap();
                            let is = plays(d, out);
                            let p = t
                                .last
                                .iter()
                                .find(|p| p.edit.device == *id && p.edit.output == out);
                            match p {
                                Some(p) if p.taken => {
                                    assert!(p.edit.is(&is), "seed {seed}: {is:?} {:?}", p.edit)
                                }
                                _ => assert_eq!(
                                    is,
                                    all[i * 8 + out as usize - 1],
                                    "seed {seed}: {id} {out} {p:?}"
                                ),
                            }
                            if let Some(p) = p {
                                assert!(
                                    p.taken || !p.error.is_empty() || p.edit.fit == Fit::Changed
                                );
                                let bare = |l: &[Plays]| -> Vec<_> {
                                    let one = |p: &Plays| (p.name.clone(), p.channel, p.on);
                                    l.iter().map(one).collect()
                                };
                                let said = p.now.as_ref().map_or(&is, |n| &n.0);
                                assert_eq!(bare(said), bare(&is));
                            }
                        }
                    }
                    let left = t.last.iter().filter(|p| !p.taken).count();
                    let not = planned
                        .iter()
                        .filter(|p| p.answered || p.edit.device == lost)
                        .count();
                    assert_eq!(left, not, "seed {seed}");
                }
                2 => {
                    let mut t = Take::restored(&locks[who].saved(), "");
                    t.check(&m, &ds, at_ms, true);
                    assert_eq!(t.count(), locks[who].count());
                }
                _ => {
                    let t = &mut locks[who];
                    if t.mode() == Mode::Locked {
                        t.press("Locked", at_ms, at_ms, true);
                    }
                    let row = row_of(&m, names[dice.roll(3)], 1 + dice.roll(2) as u16);
                    let id = ids[dice.roll(5)];
                    let out = 1 + dice.roll(ports_of(at(&mut ds, id)).0.len()) as u16;
                    t.edit(&m, &ds, &row, &col_key(id, out));
                }
            }
        }
    }
}

/// What a line of the list says, as the press found it.
struct Said {
    /// Where the device that it names is.
    at: usize,
    output: u16,
    /// "Stage 1-8 · 1 Kick", or "off".
    what: String,
    also: Vec<String>,
}

/// What an output plays in words: each stream's channel and the input behind it, stopped ones in
/// brackets.
fn sounds(ds: &[Device], i: usize, output: u16) -> Vec<String> {
    let mut out = Vec::new();
    for p in plays(&ds[i], output) {
        let mut said = format!("{} · {}", p.name, p.channel);
        for d in ds {
            for s in sends_of(d).iter().filter(|s| s.name == p.name) {
                let input = s.inputs[usize::from(p.channel) - 1];
                let ins = ports_of(d).1;
                let name = &ins.iter().find(|x| x.index == input).unwrap().name;
                said = format!("{said} {name}");
            }
        }
        out.push(if p.on { said } else { format!("({said})") });
    }
    out.sort();
    out
}

/// Two pages and everybody else: devices that go and come back as others, renames (crosswise too),
/// sends whose inputs, names or IDs change, subscriptions stopped and started, all of it also
/// between the press and an engine's turn. A take does what the list said when it was pressed, or
/// says that it did not, and nothing else changes. Judged by the list's own words. TAKE_SEEDS: how many
/// systems.
#[test]
fn a_take_does_what_its_list_said_or_nothing() {
    let seeds = std::env::var("TAKE_SEEDS")
        .ok()
        .and_then(|n| n.parse().ok());
    let seeds: u64 = seeds.unwrap_or(150);
    let ids = ["s", "c", "l", "amp", "lobby"];
    let senders = [
        ("s", "Stage 1-8", 8),
        ("c", "Console mix", 4),
        ("l", "Laptop play", 2),
    ];
    let (mut takes, mut done, mut not, mut brought) = (0, 0, 0, 0);
    for seed in 1..=seeds {
        let mut dice = Dice(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1);
        let (_, mut ds) = mockup_system();
        // The last one gives no ID.
        for (i, id) in ids[..4].iter().enumerate() {
            is_device(&mut ds, id, i as u8 + 1);
        }
        let mut serial = 10u8;
        let mut shelf: Vec<Device> = Vec::new();
        let mut locks = [Take::default(), Take::default()];
        // Whom each edit was planned on, by its column: the check's own memory.
        let mut meant: [Vec<(String, [u8; 16], String)>; 2] = [Vec::new(), Vec::new()];
        let mut at_ms = 0;
        let mut change = |dice: &mut Dice, ds: &mut Vec<Device>| {
            let k = dice.roll(5);
            let (sid, _, n) = senders[dice.roll(3)];
            let ch = 1 + dice.roll(n) as u16;
            match dice.roll(11) {
                0 | 1 => {
                    let outs = ports_of(&ds[k]).0.len();
                    let out = 1 + dice.roll(outs) as u16;
                    let (_, name, n) = senders[dice.roll(3)];
                    let ch = 1 + dice.roll(n.min(2)) as u16;
                    let calls = route_plan(&ds[k], (name, ""), ch, out, true).unwrap();
                    apply(&mut ds[k], &calls);
                }
                2 => {
                    let j = dice.roll(5);
                    let name = ds[k].name.clone();
                    ds[k].name = std::mem::replace(&mut ds[j].name, name);
                }
                3 | 4 => {
                    // Another device at the address, at times by the same name; or an old one back.
                    let i = shelf.iter().position(|d| d.id == ds[k].id);
                    let mut d = match i.filter(|_| dice.roll(2) == 0) {
                        Some(i) => shelf.remove(i),
                        None => {
                            serial = serial.wrapping_add(1).max(10);
                            let mut d = ds[k].clone();
                            let info = d.info.as_mut().unwrap();
                            info.aid = if k == 4 { [0; 16] } else { [serial; 16] };
                            d
                        }
                    };
                    if k == 4 || dice.roll(2) == 0 {
                        serial = serial.wrapping_add(1).max(10);
                        d.name = format!("Box {seed}-{serial}");
                    }
                    if ds
                        .iter()
                        .enumerate()
                        .any(|(i, x)| i != k && x.name == d.name)
                    {
                        return;
                    }
                    shelf.push(std::mem::replace(&mut ds[k], d));
                }
                5 => {
                    let ins = ports_of(at(ds, sid)).1.len();
                    let name = at(ds, sid).send_states[0].name.clone();
                    send_now(ds, sid, &name, ch, 1 + dice.roll(ins) as u16);
                }
                6 => {
                    let d = at(ds, sid);
                    let ids = d.endpoints.iter().flatten().map(|e| e.id_internal);
                    let id = ids.max().unwrap_or(0).max(99) + 1;
                    let e = d.endpoints.as_mut().unwrap();
                    let e = e.iter_mut().find(|e| e.direction == OcaIODirection::Output);
                    e.unwrap().id_internal = id;
                    d.send_states[0].endpoint = id;
                }
                7 => {
                    // An input named anew.
                    let p = at(ds, sid).ports.as_mut().unwrap();
                    let mut ins = p
                        .iter_mut()
                        .filter(|p| p.id.direction == OcaIODirection::Input);
                    ins.nth(dice.roll(2)).unwrap().role = format!("Input {}", dice.roll(1000));
                }
                8 | 9 => {
                    let subs = subscriptions_of(&ds[k]);
                    if let Some(s) = subs.get(dice.roll(3)) {
                        if !ds[k].states.iter().any(|x| x.endpoint == s.id) {
                            ds[k].states.push(state(s.id, 3, &s.name));
                        }
                        turned(&mut ds[k], s.id, !s.on);
                    }
                }
                _ => ds[k].reachable = !ds[k].reachable,
            }
        };
        for _ in 0..80 {
            at_ms += 900;
            let m = redraw(&ds);
            for t in &mut locks {
                t.check(&m, &ds, at_ms - 899, true);
            }
            let who = dice.roll(2);
            match dice.roll(10) {
                0..3 => change(&mut dice, &mut ds),
                3 => {
                    let t = &mut locks[who];
                    let before = ds.clone();
                    let steps = t.list().steps;
                    if !t.press(&t.word(), at_ms, at_ms, true) {
                        continue;
                    }
                    let mut list: Vec<Said> = Vec::new();
                    for s in steps
                        .into_iter()
                        .filter(|s| s.red.is_empty() && !s.cancel.is_empty())
                    {
                        let i = ds.iter().position(|d| d.name == s.heading).unwrap();
                        let port = ports_of(&ds[i]).0.into_iter().find(|p| p.name == s.out);
                        let also = s.also.strip_prefix("also starts: ").unwrap_or("");
                        list.push(Said {
                            at: i,
                            output: port.unwrap().index,
                            what: s.what,
                            also: also.split(", ").map(str::to_string).collect(),
                        });
                    }
                    takes += 1;
                    for s in &list {
                        let d = &before[s.at];
                        let col = col_key(&d.id, s.output);
                        let m = meant[who].iter().find(|x| x.0 == col).unwrap();
                        assert_eq!(m.1, d.info.as_ref().unwrap().aid, "seed {seed}");
                        assert!(m.1 != [0; 16] || m.2 == d.name, "seed {seed}");
                    }
                    // Something else first, at times.
                    if dice.roll(2) == 0 {
                        change(&mut dice, &mut ds);
                        if dice.roll(3) == 0 {
                            change(&mut dice, &mut ds);
                        }
                    }
                    let then = ds.clone();
                    let lost: Vec<String> = ds
                        .iter()
                        .filter(|d| !d.reachable)
                        .map(|d| d.id.clone())
                        .collect();
                    let lost: Vec<&str> = lost.iter().map(String::as_str).collect();
                    carry(t, &mut ds, &lost);
                    t.check(&redraw(&ds), &ds, at_ms, true);
                    // An input renamed since the press is the same input: by the name it was said.
                    let named = |now: &[Device]| -> Vec<Device> {
                        let mut now = now.to_vec();
                        for (d, b) in now.iter_mut().zip(&before) {
                            if who_is(d) == who_is(b) {
                                d.ports.clone_from(&b.ports);
                            }
                        }
                        now
                    };
                    let (ds, then) = (named(&ds), named(&then));
                    let l = t.list();
                    let red = l.steps.iter().filter(|s| !s.red.is_empty()).count();
                    let mut took = 0;
                    for i in 0..ds.len() {
                        let same = who_is(&before[i]) == who_is(&ds[i]);
                        let of = list.iter().filter(|s| s.at == i && same);
                        let of: Vec<&Said> = of.collect();
                        let carried: Vec<bool> = of
                            .iter()
                            .map(|s| {
                                let is = sounds(&ds, i, s.output);
                                let want: &[String] = if s.what == "off" {
                                    &[]
                                } else {
                                    std::slice::from_ref(&s.what)
                                };
                                is == want && is != sounds(&then, i, s.output)
                            })
                            .collect();
                        for p in ports_of(&ds[i]).0 {
                            let k = of.iter().position(|s| s.output == p.index);
                            if k.is_some_and(|k| carried[k]) {
                                took += 1;
                                continue;
                            }
                            let (is, was) = (sounds(&ds, i, p.index), sounds(&then, i, p.index));
                            if is == was {
                                // Said to start with one that was carried out: it did.
                                continue;
                            }
                            let name = &ports_of(&before[i]).0[usize::from(p.index) - 1].name;
                            let said = of
                                .iter()
                                .zip(&carried)
                                .any(|(s, c)| *c && s.also.contains(name));
                            assert!(said, "seed {seed}: {} {name}: {was:?} {is:?}", ds[i].name);
                            brought += 1;
                        }
                        for (s, c) in of.iter().zip(&carried) {
                            for a in s.also.iter().filter(|a| *c && !a.is_empty()) {
                                let outs = ports_of(&before[i]).0;
                                let out = outs.iter().find(|p| p.name == *a).unwrap().index;
                                let is = plays(&ds[i], out);
                                assert!(is.iter().any(|p| p.on), "seed {seed}: {a} {is:?}");
                            }
                        }
                    }
                    // Whatever was not carried out is said, in red.
                    // One that somebody else made so meanwhile is so, too.
                    let already = t.last.iter().filter(|x| {
                        let i = ds.iter().position(|d| d.id == x.edit.device).unwrap();
                        let is = sounds(&ds, i, x.edit.output);
                        x.taken && is == sounds(&then, i, x.edit.output)
                    });
                    let taken = l.steps.len() - red;
                    assert_eq!(took + already.count(), taken, "seed {seed}: {l:?}");
                    done += took;
                    not += red;
                }
                4 => {
                    let mut t = Take::restored(&locks[who].saved(), "");
                    t.check(&m, &ds, at_ms, true);
                    let what = |t: &Take| -> Vec<ListStep> {
                        let l = t.list().steps.into_iter();
                        l.filter(|s| !s.cancel.is_empty()).collect()
                    };
                    if locks[who].edits.iter().all(|e| e.fit != Fit::Gone) {
                        assert_eq!(what(&t), what(&locks[who]), "seed {seed}");
                    }
                }
                _ => {
                    let t = &mut locks[who];
                    if t.mode() == Mode::Locked {
                        t.press("Locked", at_ms, at_ms, true);
                    }
                    let (sid, _, n) = senders[dice.roll(3)];
                    let name = at(&mut ds, sid).send_states[0].name.clone();
                    let k = dice.roll(5);
                    let row = row_of(&m, &name, 1 + dice.roll(n) as u16);
                    let out = 1 + dice.roll(ports_of(&ds[k]).0.len()) as u16;
                    let col = col_key(&ds[k].id, out);
                    let said = t.edit(&m, &ds, &row, &col);
                    // Planned: not refused, with an older edit of that column left as it was.
                    if said.contains(" → ") && t.edits.iter().any(|e| e.col() == col) {
                        meant[who].retain(|x| x.0 != col);
                        let aid = ds[k].info.as_ref().unwrap().aid;
                        meant[who].push((col, aid, ds[k].name.clone()));
                    }
                }
            }
        }
    }
    println!(
        "{takes} takes: {done} edits taken, {not} not and said so, {brought} brought and said"
    );
    assert!(
        takes > seeds * 3 && not > 0 && brought > 0,
        "{takes} {not} {brought}"
    );
}

fn who_is(d: &Device) -> ([u8; 16], String) {
    let aid = d.info.as_ref().unwrap().aid;
    let name = if aid == [0; 16] {
        d.name.clone()
    } else {
        String::new()
    };
    (aid, name)
}

#[test]
fn short_names_fit_and_no_two_are_alike() {
    // Helvetica's widths, in 1/1000 of the size, at 11 px and set a little closer.
    let px = |c: char| {
        let w = match c {
            'i' | 'j' | 'l' => 222,
            'f' | 't' | ' ' | '.' | 'I' => 278,
            'r' => 333,
            'c' | 'k' | 's' | 'v' | 'x' | 'y' | 'z' => 500,
            'w' | 'C' | 'D' | 'H' | 'N' | 'R' | 'U' => 722,
            'm' | 'M' => 833,
            '\'' => 191,
            '…' => 1000,
            'F' | 'T' | 'Z' => 611,
            c if c.is_uppercase() => 667,
            _ => 556,
        };
        f64::from(w - 20) * 0.011
    };
    let of = |l: &[(&str, f64)]| {
        let l: Vec<(String, f64)> = l.iter().map(|(n, w)| (n.to_string(), *w)).collect();
        let s = short_names(&l, &px);
        for (s, (_, w)) in s.iter().zip(&l) {
            assert!(s.chars().map(px).sum::<f64>() <= *w, "{s}");
        }
        s
    };
    assert_eq!(
        of(&[
            ("Console", 45.0),
            ("Broadcast Mac", 45.0),
            ("Stagebox A", 45.0),
            ("Stagebox B", 45.0),
            ("Front fill amp", 27.0),
            ("Morgan's MacBook Pro", 45.0),
            ("Morgan's iMac", 45.0),
            ("Rack 1 engine", 45.0),
        ]),
        [
            "Console",
            "Broadc…",
            "Stag…A",
            "Stag…B",
            "FFA",
            "MacBook",
            "iMac",
            "Rack 1"
        ]
    );
    let l = of(&[("Morgan's MacBook Pro", 45.0), ("Console", 45.0)]);
    assert_eq!(l[0], "Morgan's");
    let l = of(&[
        ("", 45.0),
        ("日本語のとても長い名前のデバイス", 45.0),
        ("X", 3.0),
    ]);
    assert_eq!(l.len(), 3);
}

#[test]
fn a_touched_column_says_its_device_output_kind_and_place() {
    let (m, _) = mockup_system();
    let w = column_words(&m, &col_key("l", 2)).unwrap();
    assert_eq!(w, ("Laptop · Rec 2".into(), " · Apps · FOH Booth".into()));
    assert_eq!(column_words(&m, "x"), None);
}

const BETA: &str = "239.1.1.1:5004";
const GAMMA: &str = "239.1.1.2:5004";

/// Beta and Gamma, set up alike, both send "Stage"; Console hears both and plays on two outputs.
fn twins() -> Vec<Device> {
    let sender = |id: &str, name: &str, to: &str| {
        let mut d = with(engine(id, name), vec![send(1, "Stage", &[1, 2])]);
        d.send_states = vec![send_state(1, 1, "Stage", to)];
        d
    };
    let mut c = engine("r", "Console");
    for (to, host) in [(BETA, "192.0.2.1"), (GAMMA, "192.0.2.2")] {
        c.streams_seen.push(seen("Stage", to, 2, host));
    }
    let mut ds = vec![c, sender("a", "Beta", BETA), sender("b", "Gamma", GAMMA)];
    for d in &mut ds {
        d.info = Some(Default::default());
    }
    ds
}

fn stage(to: &str) -> String {
    super::super::matrix::row_key("Stage", to, 1)
}

/// Where the streams go that the outputs of Console play, as the matrix draws them.
fn drawn(ds: &[Device]) -> Vec<(u16, &'static str)> {
    let m = redraw(ds);
    let mut out = Vec::new();
    for o in [1, 2] {
        for to in [BETA, GAMMA] {
            if m.route(&stage(to), &col_key("r", o)).is_some() {
                out.push((o, to));
            }
        }
    }
    out
}

/// Two devices with a send of the same name: the picked one plays, in a take and in Direct, also
/// beside an output that plays the other.
#[test]
fn of_two_sends_of_one_name_the_picked_one_plays() {
    let mut ds = twins();
    let c1 = col_key("r", 1);
    let mut at = 0;
    for (to, name) in [(BETA, "Beta"), (GAMMA, "Gamma"), (BETA, "Beta")] {
        let m = redraw(&ds);
        let mut t = edit();
        let said = t.edit(&m, &ds, &stage(to), &c1);
        assert_eq!(said, format!("{name} Stage 1 → Console Speakers L"));
        at += 10_000;
        t.check(&m, &ds, at, true);
        assert_eq!(t.list().steps[0].what, format!("{name} · Stage · 1 In 1"));
        assert!(t.press("Take 1", at + 1000, at + 1000, true));
        carry(&mut t, &mut ds, &[]);
        let m = redraw(&ds);
        t.check(&m, &ds, at + 1001, true);
        assert_eq!(t.list().title, "1 taken");
        assert_eq!(drawn(&ds), [(1, to)]);
    }
    // One of each: two subscriptions of one name.
    let direct = |ds: &mut Vec<Device>, to: &str, o: u16| {
        let m = redraw(ds);
        let target = crate::view::lock::Target::Cell {
            row: stage(to),
            col: col_key("r", o),
        };
        let tap = crate::view::lock::tap(&m, ds, Mode::Direct, &target);
        let crate::view::lock::Tap::Plan { plan, .. } = tap else {
            panic!("{tap:?}");
        };
        let calls = plan?;
        apply(at_r(ds), &calls);
        Ok::<_, String>(calls.len())
    };
    assert!(direct(&mut ds, GAMMA, 2).is_ok());
    assert_eq!(drawn(&ds), [(1, BETA), (2, GAMMA)]);
    assert!(direct(&mut ds, GAMMA, 1).is_ok());
    assert_eq!(drawn(&ds), [(1, GAMMA), (2, GAMMA)]);
    assert!(direct(&mut ds, BETA, 1).is_ok());
    assert_eq!(drawn(&ds), [(1, BETA), (2, GAMMA)]);
    assert!(direct(&mut ds, BETA, 1).is_ok(), "off again");
    assert_eq!(drawn(&ds), [(2, GAMMA)]);
    // Off, and another has put the namesake there meanwhile: that one stays.
    assert!(route_plan(&ds[0], ("Stage", GAMMA), 1, 2, false).is_ok());
    let not = route_plan(&ds[0], ("Stage", BETA), 1, 2, false).unwrap_err();
    assert!(not.contains("not there"), "{not}");
    // The picked one is away, though still heard of: its namesake would play.
    ds[1].reachable = false;
    assert_eq!(
        direct(&mut ds, BETA, 1),
        Err("Beta is not reachable".into())
    );
}

fn at_r(ds: &mut [Device]) -> &mut Device {
    at(ds, "r")
}

/// An engine that does not hear the picked one would play the other: refused, with the reason.
#[test]
fn a_send_that_cannot_be_told_from_another_is_refused() {
    const WHY: &str = "another send is called Stage, and Console cannot tell them apart";
    let c1 = col_key("r", 1);
    let mut ds = twins();
    let both = std::mem::take(&mut ds[0].streams_seen);
    for heard in [&both[1..], &[]] {
        ds[0].streams_seen = heard.to_vec();
        let m = redraw(&ds);
        assert_eq!(edit().edit(&m, &ds, &stage(BETA), &c1), WHY);
        let plan = route_planned(&ds[0], ("Stage", BETA, true), 1, 1, true);
        assert_eq!(plan.unwrap_err(), WHY);
    }
    // Not known where it goes, and two are heard.
    ds[0].streams_seen = both.clone();
    assert_eq!(
        route_plan(&ds[0], ("Stage", ""), 1, 1, true).unwrap_err(),
        WHY
    );
    // Planned while it was alone; then a second one appears, which Console hears and not the first.
    let gamma = ds.pop().unwrap();
    ds[0].streams_seen = both[..1].to_vec();
    let m = redraw(&ds);
    let mut t = edit();
    let said = t.edit(&m, &ds, &stage(BETA), &c1);
    assert_eq!(said, "Stage 1 → Console Speakers L", "alone, by its name");
    t.check(&m, &ds, 100, true);
    let alone = t.clone();
    ds.push(gamma);
    ds[0].streams_seen = both[1..].to_vec();
    let m = redraw(&ds);
    t.check(&m, &ds, 5000, true);
    let s = t.state(&m, 9000, true);
    assert_eq!((s.off, s.bad.as_str()), (true, WHY));
    t.check(&m, &ds, 5000 + LOST_MS, true);
    assert_eq!(t.word(), "Take 0");
    // In the last instant: not carried out.
    let mut late = alone.clone();
    assert!(late.press("Take 1", 6000, 6000, true));
    assert_eq!(late.plan(&ds, "r"), Ok(vec![]));
    late.answered("r", "", "14:32");
    late.check(&m, &ds, 6001, true);
    assert_eq!(late.list().steps[0].red, WHY);
    // Heard as well: it is told apart from now on, and the list names it.
    ds[0].streams_seen = both;
    let m = redraw(&ds);
    let mut t = alone;
    t.check(&m, &ds, 5000, true);
    assert_eq!(t.list().steps[0].what, "Beta · Stage · 1 In 1");
    assert!(t.state(&m, 5001, true).off, "the list has just changed");
    assert!(t.press("Take 1", 6000, 6000, true));
    carry(&mut t, &mut ds, &[]);
    assert_eq!(drawn(&ds), [(1, BETA)]);
}

/// A subscription by its name alone, which never played: the engine hears one of two sends of that
/// name, and the matrix draws it at the other. Drawn there, it can be taken off there.
#[test]
fn what_is_drawn_can_be_taken_off() {
    use crate::view::lock::{tap, Tap, Target};
    for heard in [Some(GAMMA), Some(BETA), None] {
        let mut ds = twins();
        let r = at_r(&mut ds);
        r.streams_seen.retain(|s| Some(&*s.destination) == heard);
        r.endpoints = Some(vec![sub(7, "Stage", vec![to_output(1, 1)])]);
        let [(1, to)] = drawn(&ds)[..] else {
            panic!("{:?}", drawn(&ds));
        };
        let m = redraw(&ds);
        let target = Target::Cell {
            row: stage(to),
            col: col_key("r", 1),
        };
        let Tap::Plan { plan, .. } = tap(&m, &ds, Mode::Direct, &target) else {
            panic!("no plan");
        };
        let off = Ok(vec![Call::Delete { id: 7 }]);
        assert_eq!(plan, off, "heard: {heard:?}");
        // As the page plans it again in its turn, and on the phone.
        assert_eq!(route_plan(&ds[0], ("Stage", to), 1, 1, false), off);
        assert_eq!(crate::view::feed_plan(&ds, &ds[0], 1, None), Some(off));
    }
}

/// Names that differ in case or spaces only are different names: an engine finds each by its own.
#[test]
fn names_that_only_look_alike_are_not_shared() {
    let mut ds = twins();
    for (i, name) in ["stage", "Stage "].into_iter().enumerate() {
        let mut d = twins().remove(0);
        d.id = format!("n{i}");
        d.name = format!("Other {i}");
        d.streams_seen.clear();
        d.endpoints = Some(vec![send(1, name, &[1, 2])]);
        let to = format!("239.1.2.{i}:5004");
        d.send_states = vec![send_state(1, 1, name, &to)];
        ds[0].streams_seen.push(seen(name, &to, 2, "192.0.2.9"));
        ds.push(d);
    }
    for (i, name) in ["stage", "Stage "].into_iter().enumerate() {
        let to = format!("239.1.2.{i}:5004");
        let of = stream_of(&ds[0], name, &to, 1, false).unwrap();
        assert_eq!((of.name.as_str(), of.sdp.as_str()), (name, ""));
    }
}

/// The picked one goes: its namesake takes over (a spare), and what is said is what plays.
#[test]
fn a_namesake_that_took_over_is_what_plays() {
    let mut ds = twins();
    let (m, c1) = (redraw(&ds), col_key("r", 1));
    let mut t = edit();
    t.edit(&m, &ds, &stage(BETA), &c1);
    assert!(t.press("Take 1", 10, 10, true));
    carry(&mut t, &mut ds, &[]);
    // Not announced any more; the subscription keeps Beta's description.
    ds[1].reachable = false;
    ds[1].send_states.clear();
    ds[0].streams_seen.remove(0);
    assert_eq!(drawn(&ds), [(1, GAMMA)]);
    // Gamma's, picked now, is there already.
    let of = Take::default();
    assert_eq!(of.count(), 0);
    let plan = route_plan(&ds[0], ("Stage", GAMMA), 1, 1, true);
    assert_eq!(plan, Ok(vec![]));
}

/// A plan that waits outlives a reload with the send it is of, and one an older page kept loads.
#[test]
fn a_kept_plan_knows_which_send_it_is_of() {
    let mut ds = twins();
    let m = redraw(&ds);
    let calls = route_plan(&ds[0], ("Stage", GAMMA), 1, 1, true).unwrap();
    apply(at_r(&mut ds), &calls);
    let mut t = edit();
    t.edit(&redraw(&ds), &ds, &stage(BETA), &col_key("r", 1));
    let new = t.saved();
    assert!(new.contains(&format!("\u{6}1 {GAMMA}\u{6}")), "{new:?}");
    let old = new.replace(&format!("\u{6}1 {GAMMA}\u{6}"), "\u{6}1\u{6}");
    let _ = m;
    for kept in [new, old] {
        let mut ds = ds.clone();
        let mut t = Take::restored(&kept, "");
        t.check(&redraw(&ds), &ds, 1000, true);
        assert_eq!(t.list().steps[0].what, "Beta · Stage · 1 In 1");
        assert_eq!(t.list().steps[0].after, "Previous: Gamma · Stage · 1 In 1");
        assert!(t.press("Take 1", 2000, 2000, true));
        carry(&mut t, &mut ds, &[]);
        assert_eq!(drawn(&ds), [(1, BETA)]);
    }
}

/// What a take begins besides changes a third time: TAKE rests each time. A name does not hold it
/// so (`a_name_that_flickers_does_not_hold_take`).
#[test]
fn each_change_of_what_it_brings_is_waited_for() {
    let (_, mut ds) = mockup_system();
    turned(at(&mut ds, "c"), 2, false);
    let m = redraw(&ds);
    let mut t = edit();
    t.edit(&m, &ds, &row_of(&m, "Stage 1-8", 8), &col_key("c", 1));
    t.check(&m, &ds, 1000, true);
    for (i, n) in [5, 4, 5, 4, 5].into_iter().enumerate() {
        let e = &mut at(&mut ds, "c").endpoints.as_mut().unwrap()[1];
        e.channel_map.0 = (1..=n).map(|o| to_output(o, o)).collect();
        let now = 2500 + i as u64 * 1500;
        t.check(&redraw(&ds), &ds, now, true);
        assert!(t.state(&m, now + 10, true).off, "change {i}");
        assert!(!t.state(&m, now + REST_MS, true).off, "change {i}");
    }
}

/// As many edits count as before, but others: TAKE rests.
#[test]
fn other_edits_that_count_are_waited_for() {
    let (m, mut ds) = mockup_system();
    let snare = row_of(&m, "Stage 1-8", 2);
    let mut t = edit();
    t.edit(&m, &ds, &snare, &col_key("c", 1));
    t.edit(&m, &ds, &snare, &col_key("l", 1));
    at(&mut ds, "l").reachable = false;
    t.check(&redraw(&ds), &ds, 1000, true);
    t.check(&redraw(&ds), &ds, 1000 + LOST_MS, true);
    let m = redraw(&ds);
    t.check(&m, &ds, 20_000, true);
    assert_eq!(t.word(), "Take 1");
    assert!(!t.state(&m, 20_000, true).off);
    // In one draw the laptop is back, and somebody changed the console's output.
    at(&mut ds, "l").reachable = true;
    route(&mut ds, "c", "Laptop play", 1, 1, true);
    let m = redraw(&ds);
    t.check(&m, &ds, 30_000, true);
    assert_eq!(t.word(), "Take 1");
    assert!(!t.press("Take 1", 30_010, 30_010, true));
    assert!(t.press("Take 1", 30_000 + REST_MS, 31_000, true));
}

/// Booth Mac plays Stagebox A's first on Speakers 1; its USB device and its television could not be
/// opened, with nothing routed to them.
fn booth() -> Vec<Device> {
    let mut b = with_outputs("b", 3);
    b.output_groups.last_mut().unwrap().state = 3;
    b.endpoints = Some(vec![sub(1, "Stagebox A", vec![to_output(1, 257)])]);
    vec![b, card(sender("s", "Stagebox A", "239.0.0.1:5004"), false)]
}

/// An edit to an output that failed with nothing routed to it is refused as it is made; to its
/// others, off it, and to one that something plays on, never.
#[test]
fn an_edit_to_an_output_that_failed_is_refused() {
    let mut ds = booth();
    let m = redraw(&ds);
    let mut t = edit();
    let row = row_of(&m, "Stagebox A", 1);
    let said = t.edit(&m, &ds, &row, &col_key("b", 513));
    assert_eq!(said, "Booth Mac: USB could not be opened");
    assert_eq!(t.word(), "Edit");
    let d = &ds[0];
    let why = Err("USB could not be opened".to_string());
    assert_eq!(take_plan(d, &[(513, by("Stagebox A", 1))]), why);
    // Both of its outputs at once: neither is a route it had before.
    let two = [(513, by("Stagebox A", 1)), (514, by("Stagebox A", 2))];
    assert_eq!(take_plan(d, &two), why);
    assert_eq!(take_plan(d, &[(513, None)]), Ok(vec![]), "off is never");
    // Something plays there: it is tried, also with the line that takes that away.
    let map = vec![to_output(1, 257), to_output(2, 514)];
    ds[0].endpoints = Some(vec![sub(1, "Stagebox A", map)]);
    let both = [(513, by("Stagebox A", 1)), (514, None)];
    assert!(!take_plan(&ds[0], &both).unwrap().is_empty());
    let mut t = edit();
    let said = t.edit(&redraw(&ds), &ds, &row, &col_key("b", 513));
    assert!(said.contains(" → "), "{said}");
}

/// One that fails while an edit waits for it leaves the count, and as TAKE is pressed is refused
/// alone: the device's other lines are taken.
#[test]
fn an_output_that_fails_refuses_its_own_line_only() {
    for late in [false, true] {
        let mut ds = booth();
        for g in &mut ds[0].output_groups {
            g.state = 1;
        }
        let m = redraw(&ds);
        let mut t = edit();
        let (one, two) = (row_of(&m, "Stagebox A", 1), row_of(&m, "Stagebox A", 2));
        t.edit(&m, &ds, &two, &col_key("b", 1));
        t.edit(&m, &ds, &one, &col_key("b", 513));
        t.edit(&m, &ds, &two, &col_key("b", 514));
        t.edit(&m, &ds, &one, &col_key("b", 257));
        assert_eq!(t.word(), "Take 4");
        t.check(&m, &ds, 1_000, true);
        let fail = |ds: &mut Vec<Device>| ds[0].output_groups[2].state = 3;
        let mut at = 3_000;
        if !late {
            // As a device that is away: waited for, and then left out.
            fail(&mut ds);
            t.check(&redraw(&ds), &ds, at, true);
            let bad = t.state(&redraw(&ds), at, true).bad;
            assert_eq!(bad, "Booth Mac: USB could not be opened");
            assert!(!t.press("Take 4", at, at, true));
            at += LOST_MS;
            t.check(&redraw(&ds), &ds, at, true);
            assert_eq!(t.word(), "Take 2");
            at += REST_MS;
        }
        assert!(t.press(&t.word(), at, at, true));
        if late {
            fail(&mut ds);
        }
        carry(&mut t, &mut ds, &[]);
        t.check(&redraw(&ds), &ds, at + 100, true);
        let plays = |o| now(&ds, "b", o);
        assert_eq!(plays(1), [("Stagebox A".to_string(), 2)]);
        assert_eq!(
            [plays(257), plays(513), plays(514)],
            [vec![], vec![], vec![]]
        );
        let red = t.list().steps.into_iter().filter(|s| !s.red.is_empty());
        let red: Vec<_> = red.map(|s| (s.out, s.red)).collect();
        assert_eq!(red.len(), 2, "{red:?}");
        assert!(
            red.iter().all(|r| r.1.contains("USB could not be opened")),
            "{red:?}"
        );
        assert_eq!(t.list().title, "2 of 4 taken");
        // Open again, those two are planned again and taken.
        ds[0].output_groups[2].state = 0;
        t.again(&redraw(&ds), &ds);
        assert_eq!(t.word(), "Take 2");
        t.check(&redraw(&ds), &ds, at + 20_000, true);
        assert!(t.press("Take 2", at + 30_000, at + 30_000, true));
        carry(&mut t, &mut ds, &[]);
        assert_eq!(now(&ds, "b", 513), [("Stagebox A".to_string(), 1)]);
        assert_eq!(now(&ds, "b", 514), [("Stagebox A".to_string(), 2)]);
    }
}

/// On a device's page the lock is Locked or Edit, whatever the matrix's is, and changes nothing of it.
#[cfg(feature = "phone")]
#[test]
fn a_devices_page_is_locked_or_edit_and_never_direct() {
    for (mode, word) in [
        (Mode::Locked, "Locked"),
        (Mode::Edit, "Edit"),
        (Mode::Direct, "Edit"),
    ] {
        assert_eq!(Fields::of(mode, 0).word(), word);
    }
    let mut f = Fields::of(Mode::Locked, 0);
    assert_eq!((f.open(), f.hint()), (false, "Press LOCKED to edit"));
    f.press("Edit", 10);
    assert!(!f.open(), "it said another word by then");
    f.press("Locked", 20);
    assert_eq!((f.open(), f.word(), f.hint()), (true, "Edit", ""));
    f.pressed(1_000);
    assert!(!f.beat(1_000 + DIRECT_MS - 1));
    assert!(f.beat(1_000 + DIRECT_MS) && !f.open());
}

/// One call for an engine's part of a take: each line says what its output is to play and what it
/// played; the answer is said line by line, and what was made can be undone.
#[test]
fn a_take_is_one_call_and_its_answer_is_said_at_each_line() {
    use anyway_control_face::wire::TakeResultEntry;
    let (m, ds) = mockup_system();
    let planned = |t: &mut Take| {
        t.edit(&m, &ds, &row_of(&m, "Stage 1-8", 1), &col_key("c", 1));
        t.edit(&m, &ds, &row_of(&m, "Laptop play", 2), &col_key("c", 2));
        let n = t.count();
        assert!(t.press(&format!("Take {n}"), 1, 1, true));
        n
    };
    let mut t = edit();
    let n = planned(&mut t);
    let call = t.one_call(&m, &ds, "c", [7; 8]).unwrap().unwrap();
    assert_eq!((call.number, call.lines.len()), ([7; 8], n));
    let off = &call.lines[0];
    assert!(off.asked && off.to.is_nothing() && off.expects.name == "Stage 1-8");
    let on = &call.lines[1];
    assert_eq!((on.to.name.as_str(), on.to.channel), ("Laptop play", 2));
    let answer = |applied, second| TakeAnswerEntry {
        applied,
        undo: if applied { [9; 16] } else { [0; 16] },
        results: vec![
            TakeResultEntry {
                output: 1,
                ..TakeResultEntry::default()
            },
            TakeResultEntry {
                output: 2,
                result: second,
                ..TakeResultEntry::default()
            },
        ],
        ..TakeAnswerEntry::default()
    };
    assert!(t.undo().is_empty(), "not while it is under way");
    t.answered_all("c", &answer(false, take_result::CHANGED_SINCE), "14:32");
    assert!(t.undo().is_empty(), "nothing was made");
    let why: Vec<&str> = t.last.iter().map(|t| t.error.as_str()).collect();
    assert_eq!(why[0], "another change on this device failed");
    assert!(why[1].ends_with(" changed since"), "{why:?}");

    let mut t = edit();
    planned(&mut t);
    t.answered_all("c", &answer(true, take_result::DONE), "14:32");
    assert!(t.last.iter().all(|t| t.error.is_empty()));
    assert_eq!(t.undo(), [("c".to_string(), [9; 16])]);
    assert_eq!(t.undoing().len(), 1);
    assert!(t.undo().is_empty() && t.undoing().is_empty(), "once");
}

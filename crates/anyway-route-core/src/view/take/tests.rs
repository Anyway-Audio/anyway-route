// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

use super::*;
use crate::view::fixtures::*;
use crate::view::matrix::{matrix, MatrixOptions};
use crate::view::route_plan;
use anyway_control_device::model::OcaMediaStreamEndpointState;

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
            Call::Delete { id } => e.retain(|x| x.id_internal != *id),
            Call::Start { id } => {
                for s in d.statuses.iter_mut().filter(|s| s.0 == *id) {
                    s.1.state = OcaMediaStreamEndpointState::Running;
                }
            }
        }
    }
}

fn redraw(ds: &[Device]) -> Matrix {
    let o = MatrixOptions {
        by_location: true,
        split_kind: true,
        home: None,
    };
    matrix(ds, &o)
}

fn at<'a>(ds: &'a mut [Device], id: &str) -> &'a mut Device {
    ds.iter_mut().find(|d| d.id == id).unwrap()
}

fn route(ds: &mut [Device], id: &str, name: &str, ch: u16, out: u16, on: bool) {
    let calls = route_plan(at(ds, id), name, ch, out, on).unwrap();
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
    for id in t.devices() {
        if lost.contains(&id.as_str()) {
            t.answered(&id, "the device did not answer", "14:32");
            continue;
        }
        let calls = t.plan(at(ds, &id)).unwrap();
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
        "Snare → Console In 1 · let go"
    );
    assert_eq!(t.word(), "Edit");
    // Another in its place; then the one that plays: back to what plays now.
    t.edit(&m, &ds, &snare, &c1);
    t.edit(&m, &ds, &row_of(&m, "Stage 1-8", 3), &c1);
    assert_eq!(t.word(), "Take 1");
    assert!(t.edit(&m, &ds, &kick, &c1).ends_with("let go"));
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
    t.check(&m, &ds, 1000 + DIRECT_MS, true);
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
    assert_eq!(
        t.state(&m, 5000, true).bad,
        "Console In 1 changed elsewhere"
    );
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
    assert_eq!(l.steps[0].red, "Console In 1 changed elsewhere");
    assert_eq!(l.steps[0].after, ". Plays Laptop play · 1 Play L");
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
    route(&mut ds, "c", "Stage 1-8", 2, 1, true);
    let m = redraw(&ds);
    t.check(&m, &ds, 5000, true);
    assert_eq!(t.word(), "Edit");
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
    assert_eq!(s.quiet, "Console is not reachable");
    assert!(!t.press("Take 2", 3000, 3000, true));
    t.check(&m, &ds, 1000 + LOST_MS, true);
    let s = t.state(&m, 1000 + LOST_MS, true);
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
    assert_eq!(t.state(&m, 60_000, true).bad, "Laptop Rec 1 not seen");
}

#[test]
fn a_send_that_goes_is_not_taken() {
    let (m, mut ds) = mockup_system();
    let mut t = edit();
    t.edit(&m, &ds, &row_of(&m, "Laptop play", 1), &col_key("c", 1));
    // Renamed: its row is another now.
    let e = &mut at(&mut ds, "l").endpoints.as_mut().unwrap()[0];
    e.user_label = "Other".into();
    at(&mut ds, "l").send_states[0].name = "Other".into();
    let c = at(&mut ds, "amp");
    c.endpoints.as_mut().unwrap().pop();
    let m = redraw(&ds);
    t.check(&m, &ds, 1000, true);
    assert_eq!(t.state(&m, 1000, true).off, true);
    t.check(&m, &ds, 1000 + LOST_MS, true);
    assert_eq!(t.word(), "Take 0");
    assert_eq!(t.state(&m, 11_000, true).bad, "Play L not seen");
    assert!(!t.press("Take 0", 20_000, 20_000, true));
    assert!(t.drop_edit(0).ends_with("let go"));
    assert_eq!(t.word(), "Edit");
}

#[test]
fn without_the_pages_own_link_the_edits_stay_and_take_waits() {
    let (m, ds) = mockup_system();
    let mut t = edit();
    t.edit(&m, &ds, &row_of(&m, "Stage 1-8", 2), &col_key("c", 1));
    t.check(&m, &[], 1000, false);
    assert_eq!(t.state(&m, 1000, false).off, true);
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
    assert_eq!(t.devices(), ["amp", "c", "l"]);
    carry(&mut t, &mut ds, &["l"]);
    let m = redraw(&ds);
    t.check(&m, &ds, 20, true);
    let s = t.state(&m, 20, true);
    assert_eq!((s.bad.as_str(), s.failed), ("2 of 3 taken 14:32", true));
    let l = t.list();
    assert_eq!(
        (l.title.as_str(), l.again.as_str()),
        ("2 of 3 taken", "Plan 1 again")
    );
    let not = &l.steps[0];
    assert_eq!((not.heading.as_str(), not.mark), ("Not taken", "refused"));
    assert_eq!(not.what, "Laptop ← Stage 1-8 · 2 Snare");
    assert_eq!(not.red, "the device did not answer");
    assert_eq!(not.after, ". Plays Console mix · 1 Main L as before");
    assert_eq!(l.steps[1].heading, "Taken 2");
    assert_eq!(
        (l.steps[1].what.as_str(), l.steps[1].mark),
        ("Amp rack · off", "none")
    );
    // It gave no answer: what it plays is said only once it was read again.
    let mut silent = t.clone();
    silent.last[2].silent = true;
    silent.check(&m, &ds, 25, true);
    assert_eq!(silent.list().steps[0].after, "");
    silent.check(&m, &[], 26, true);
    silent.check(&m, &ds, 27, true);
    assert_ne!(silent.list().steps[0].after, "");
    // While it cannot be asked, nothing is said of what it plays.
    at(&mut ds, "l").reachable = false;
    let mut u = t.clone();
    u.check(&m, &ds, 30, true);
    assert_eq!(u.list().steps[0].after, "");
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
    assert_eq!(
        again.state(&m, 0, true).off,
        true,
        "until every device is read again"
    );
    again.check(&m, &ds, 1000, true);
    assert_eq!(again.state(&m, 1000, true).off, false);
    assert_eq!(again.saved(), t.saved());
    // Reloaded in mid-take: one engine had done its part.
    assert!(t.press("Take 2", 10, 10, true));
    let kept = t.saved();
    let calls = t.plan(at(&mut ds, "c")).unwrap();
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
    let calls = take_plan(
        l,
        &[
            (1, Some(("Stage 1-8".into(), 1))),
            (2, Some(("Stage 1-8".into(), 2))),
        ],
    )
    .unwrap();
    assert!(
        matches!(&calls[..], [Call::SetMap { id: 2, map, .. }, Call::Delete { id: 3 }] if map.len() == 4),
        "{calls:?}"
    );
    // Two new streams: two redundant sets of their own.
    let calls = take_plan(l, &[(1, Some(("A".into(), 1))), (2, Some(("B".into(), 1)))]).unwrap();
    let sets: Vec<u16> = calls
        .iter()
        .filter_map(|c| match c {
            Call::Add { endpoint } => Some(endpoint.redundant_set_id),
            _ => None,
        })
        .collect();
    assert!(sets.len() == 2 && sets[0] != sets[1], "{calls:?}");
    assert!(take_plan(l, &[(9, None)]).is_err());
    assert_eq!(
        take_plan(l, &[(1, Some(("Console mix".into(), 1)))]),
        Ok(vec![])
    );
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
                let line = (out, on.then(|| (name.to_string(), ch)));
                let (mut a, mut b) = (d.clone(), d.clone());
                apply(&mut a, &take_plan(d, &[line]).unwrap());
                apply(&mut b, &route_plan(d, name, ch, out, on).unwrap());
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
                                assert_eq!(p.now.as_ref().map_or(&is, |n| &n.0), &is);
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
    assert_eq!(w, ("Laptop · Rec 2".into(), " · App · FOH Booth".into()));
    assert_eq!(column_words(&m, "x"), None);
}

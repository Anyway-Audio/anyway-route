// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

//! Take and Undo in the core: by hand first, then over random patches and lines.

use anyway_control_face::numbers::source_match::{DEVICE, NAME, NONE, SESSION};
use anyway_control_face::numbers::take_result::*;
use anyway_control_face::wire::{SourceKey, TakeAnswerEntry, TakeEntry, TakeLineEntry, FORMAT};

use super::*;
use crate::core::takes::TakeRefused;
use crate::network::FoundEngine;

/// The device whose sends come from 192.0.2.`n`.
fn dev(n: u8) -> [u8; 16] {
    [n; 16]
}

/// A stream `name` announced from 192.0.2.`host`, its session and its group by its number.
fn announce(c: &mut Core, name: &str, host: u8, session: u64) {
    let mut s = stream(name);
    s.origin = Ipv4Addr::new(192, 0, 2, host);
    s.session_id = session;
    s.destination = Ipv4Addr::new(239, 69, host, session as u8);
    s.channels = 8;
    let key = format!("sap 192.0.2.{host} {session}");
    c.found(
        1,
        1_000,
        Sighting {
            stream: s,
            key,
            heard_from: None,
            second: None,
            addresses: Vec::new(),
            keywords: None,
        },
    );
}

/// DNS-SD finds these devices: an ID's number, and the address it is at.
fn found_at(c: &mut Core, all: &[(u8, u8)]) {
    let one = |&(id, host): &(u8, u8)| FoundEngine {
        name: format!("Device {id}"),
        address: format!("192.0.2.{host}:65000"),
        aid: dev(id),
        ..FoundEngine::default()
    };
    c.set_engines(1_000, all.iter().map(one).collect());
}

fn key(name: &str, channel: u16) -> SourceKey {
    SourceKey {
        name: name.into(),
        channel,
        ..SourceKey::default()
    }
}

fn at(mut key: SourceKey, host: u8, session: u64) -> SourceKey {
    key.origin = format!("192.0.2.{host}");
    key.session_id = session;
    key
}

fn of(mut key: SourceKey, id: u8) -> SourceKey {
    key.device_id = dev(id);
    key
}

fn to(output: u16, to: SourceKey) -> TakeLineEntry {
    TakeLineEntry {
        output,
        to,
        ..TakeLineEntry::default()
    }
}

fn expects(mut l: TakeLineEntry, expects: SourceKey) -> TakeLineEntry {
    (l.asked, l.expects) = (true, expects);
    l
}

fn nothing(output: u16) -> TakeLineEntry {
    to(output, SourceKey::default())
}

fn ask(c: &mut Core, number: u8, lines: Vec<TakeLineEntry>) -> TakeAnswerEntry {
    let take = TakeEntry {
        format: FORMAT,
        number: [number; 8],
        lines,
        ..TakeEntry::default()
    };
    c.take_routes(2, 2_000, &take).unwrap()
}

fn undo(c: &mut Core, number: u8, id: [u8; 16]) -> TakeAnswerEntry {
    let take = TakeEntry {
        format: FORMAT,
        number: [number; 8],
        set: id,
        ..TakeEntry::default()
    };
    c.take_routes(3, 3_000, &take).unwrap()
}

/// (output, result, matched) of each line.
fn results(a: &TakeAnswerEntry) -> Vec<(u16, u8, u8)> {
    let one = |r: &anyway_control_face::wire::TakeResultEntry| (r.output, r.result, r.matched);
    a.results.iter().map(one).collect()
}

/// What each output plays.
fn plays(c: &Core) -> Vec<Option<(String, u16)>> {
    let n = c.patch().outputs.len() as u16;
    let one = |o| c.patch().plays(o).map(|(n, ch)| (n.to_string(), ch));
    (1..=n).map(one).collect()
}

/// `routed`, with A (sessions of 192.0.2.11), B (.12) and New (.13) announced.
fn show(d: &Dir) -> Core {
    let mut c = routed(d);
    announce(&mut c, "A", 11, 1);
    announce(&mut c, "B", 12, 1);
    announce(&mut c, "New", 13, 1);
    c.take_notices();
    c.take_actions();
    c
}

#[test]
fn a_take_over_the_wire_is_one_save_and_names_what_it_did() {
    let d = Dir::new("takes-once");
    let mut c = show(&d);
    let before = saved(&d);
    let a = ask(
        &mut c,
        1,
        vec![to(1, key("B", 2)), to(4, key("A", 1)), nothing(2)],
    );
    assert!(a.applied);
    assert_eq!(
        results(&a),
        [(1, DONE, NAME), (4, DONE, NAME), (2, DONE, NONE)]
    );
    assert_ne!(a.undo, [0; 16]);
    let is = |n: &str, ch| Some((n.to_string(), ch));
    assert_eq!(plays(&c), [is("B", 2), None, is("B", 1), is("A", 1)]);
    assert_eq!(bare(&saved(&d)), bare(c.patch()));
    // The copy kept from before the last save is the patch before the Take.
    let Loaded::Patch(p) = Store::at(d.0.join("patch.toml.previous")).load() else {
        panic!("no previous copy");
    };
    assert_eq!(bare(&p), bare(&before));
}

#[test]
fn a_wrong_expectation_changes_nothing_and_is_named() {
    let d = Dir::new("takes-changed");
    let mut c = show(&d);
    let before = c.patch().clone();
    let lines = vec![
        expects(to(1, key("New", 1)), key("A", 1)),
        expects(to(3, key("New", 1)), SourceKey::default()),
        expects(to(2, key("New", 1)), key("A", 1)),
        expects(to(4, key("New", 1)), key("A", 1)),
    ];
    let a = ask(&mut c, 1, lines);
    assert!(!a.applied);
    assert_eq!(a.undo, [0; 16]);
    let said: Vec<u8> = a.results.iter().map(|r| r.result).collect();
    assert_eq!(
        said,
        [NOT_DONE, CHANGED_SINCE, CHANGED_SINCE, CHANGED_SINCE]
    );
    assert_eq!(*c.patch(), before);
    assert_eq!(saved(&d), before);
    assert!(c.take_actions().is_empty());
}

#[test]
fn an_expectation_tells_two_senders_of_one_name_apart() {
    let d = Dir::new("takes-expect-twin");
    let mut c = show(&d);
    announce(&mut c, "New", 14, 4);
    let of_13 = at(key("New", 1), 13, 1);
    let of_14 = at(key("New", 1), 14, 4);
    assert!(ask(&mut c, 1, vec![to(4, of_13.clone())]).applied);
    let wrong = ask(&mut c, 2, vec![expects(nothing(4), of_14)]);
    assert_eq!(results(&wrong), [(4, CHANGED_SINCE, NONE)]);
    assert!(ask(&mut c, 3, vec![expects(nothing(4), of_13)]).applied);
}

#[test]
fn a_take_asked_again_answers_the_same_and_does_nothing_twice() {
    let d = Dir::new("takes-twice");
    let mut c = show(&d);
    let lines = || vec![expects(to(1, key("New", 1)), key("A", 1))];
    let first = ask(&mut c, 1, lines());
    assert!(first.applied);
    // Somebody else changes the output, then the first asks again: its answer was lost.
    assert!(ask(&mut c, 2, vec![to(1, key("B", 2))]).applied);
    let (patch, said) = (c.patch().clone(), lines_said(&c).len());
    c.take_actions();
    assert_eq!(ask(&mut c, 1, lines()), first);
    assert_eq!(*c.patch(), patch);
    assert_eq!(lines_said(&c).len(), said);
    assert!(c.take_actions().is_empty());
    // A refused one too.
    let refused = ask(&mut c, 3, lines());
    assert!(!refused.applied);
    assert!(ask(&mut c, 4, vec![to(1, key("A", 1))]).applied);
    assert_eq!(ask(&mut c, 3, lines()), refused);
    // The last eight are remembered.
    for n in 10..18 {
        ask(&mut c, n, vec![nothing(4)]);
    }
    assert!(ask(&mut c, 3, lines()).applied);
}

#[test]
fn two_swap_and_only_what_changes_is_touched() {
    let d = Dir::new("takes-swap");
    let mut c = show(&d);
    c.add(1, 1_000, sub(3, "New", &[(4, 1)], None)).unwrap();
    c.take_actions();
    let a = ask(&mut c, 1, vec![to(1, key("B", 1)), to(3, key("A", 1))]);
    assert!(a.applied);
    let is = |n: &str, ch| Some((n.to_string(), ch));
    assert_eq!(
        plays(&c),
        [is("B", 1), is("A", 2), is("A", 1), is("New", 1)]
    );
    // No session is left or joined: the two get their new maps, the third hears nothing of it.
    let acts = c.take_actions();
    let id = |a: &Action| match a {
        Action::Refeed { id } => *id,
        other => panic!("{other:?}"),
    };
    assert_eq!(acts.iter().map(id).collect::<Vec<_>>(), [1, 2]);
}

#[test]
fn what_cannot_be_saved_changes_nothing_and_may_be_asked_again() {
    let d = Dir::new("takes-unsaved");
    let mut c = show(&d);
    let before = c.patch().clone();
    let take = TakeEntry {
        format: FORMAT,
        number: [1; 8],
        lines: vec![to(1, key("New", 1))],
        ..TakeEntry::default()
    };
    break_folder(&d);
    let got = c.take_routes(2, 2_000, &take);
    assert!(
        matches!(got, Err(TakeRefused::Refused(Refused::NotSaved(_)))),
        "{got:?}"
    );
    assert_eq!(*c.patch(), before);
    assert!(c.undo_heads().is_empty());
    mend_folder(&d);
    assert!(c.take_routes(2, 2_000, &take).unwrap().applied);
}

#[test]
fn a_sender_is_found_by_its_device_also_at_a_new_address() {
    let d = Dir::new("takes-moved");
    let mut c = show(&d);
    found_at(&mut c, &[(1, 11), (2, 12), (3, 13)]);
    // Named as it was at .99, in another session: only the device says which it is.
    let moved = of(at(key("New", 3), 99, 77), 3);
    assert_eq!(
        results(&ask(&mut c, 1, vec![to(4, moved)])),
        [(4, DONE, DEVICE)]
    );
    assert_eq!(c.patch().plays(4), Some(("New", 3)));
    // Renamed meanwhile, its session the same.
    let renamed = of(at(key("Old name", 4), 99, 1), 3);
    assert_eq!(
        results(&ask(&mut c, 2, vec![to(4, renamed)])),
        [(4, DONE, DEVICE)]
    );
    assert_eq!(c.patch().plays(4), Some(("New", 4)));
    // By origin and session, where no device is named.
    let by = at(key("whatever", 1), 13, 1);
    assert_eq!(
        results(&ask(&mut c, 3, vec![to(4, by)])),
        [(4, DONE, SESSION)]
    );
}

#[test]
fn a_wrong_device_never_plays() {
    let d = Dir::new("takes-wrong");
    let mut c = show(&d);
    // Device 9 is away. Device 3 has its stream's name, and even its old address and session.
    found_at(&mut c, &[(1, 11), (2, 12), (3, 13)]);
    let before = c.patch().clone();
    for (n, away) in [
        of(key("New", 1), 9),
        of(at(key("New", 1), 99, 7), 9),
        of(at(key("New", 1), 13, 1), 9),
    ]
    .into_iter()
    .enumerate()
    {
        let a = ask(&mut c, n as u8 + 1, vec![to(4, away), to(1, key("B", 1))]);
        assert!(!a.applied);
        assert_eq!(
            results(&a),
            [(4, SOURCE_NOT_HEARD, NONE), (1, NOT_DONE, NAME)]
        );
    }
    // Where it is not known whose a stream is, a named device's is not taken by the name.
    found_at(&mut c, &[]);
    let a = ask(&mut c, 10, vec![to(4, of(key("New", 1), 9))]);
    assert_eq!(results(&a), [(4, SOURCE_NOT_HEARD, NONE)]);
    // Two have the name, and none is said.
    announce(&mut c, "New", 14, 4);
    let a = ask(&mut c, 11, vec![to(4, key("New", 1))]);
    assert_eq!(results(&a), [(4, SOURCE_NOT_HEARD, NONE)]);
    assert_eq!(c.patch().subscriptions, before.subscriptions);
}

/// Two devices send one name, and each is picked in turn. Both are announced, also where they have
/// one address and discovery puts one behind the other: so a route that lost its last output goes,
/// and the next pick is never made on what the other one left.
#[test]
fn a_route_to_one_of_two_of_a_name_goes_with_its_last_output() {
    for (case, hosts) in [[13, 14], [14, 13], [13, 13]].into_iter().enumerate() {
        for early in [0, 1] {
            let d = Dir::new(&format!("takes-twin-goes-{case}-{early}"));
            let mut c = show(&d);
            let session = |i: usize| 21 + i as u64;
            for i in [early, 1 - early] {
                announce(&mut c, "Twin", hosts[i], session(i));
            }
            found_at(&mut c, &[(3, hosts[0]), (4, hosts[1])]);
            let case = format!("{hosts:?}, {early} first");
            // As the page adds one: a description of its address alone.
            let bare = |i: usize| {
                let group = format!("239.69.{}.{}", hosts[i], session(i));
                [
                    "v=0\r\no=- 0 0 IN IP4 ",
                    &group,
                    "\r\ns=Twin\r\nc=IN IP4 ",
                    &group,
                    "/32\r\nt=0 0\r\nm=audio 5004 RTP/AVP 97\r\na=rtpmap:97 L24/48000/8\r\n",
                ]
                .concat()
            };
            // Of two at one address the earlier is not to be had by a take: it may be gone.
            if hosts[0] == hosts[1] && early == 1 {
                continue;
            }
            let mut s = sub(c.patch().next_id(), "Twin", &[(1, 1)], None);
            s.follow = Some(c.follow_of("Twin", Some(&bare(0))));
            s.paths[0].sdp = Some(bare(0));
            c.add(1, 1_000, s).unwrap();
            for (n, output) in [1, 2].into_iter().enumerate() {
                let it = of(at(key("Twin", 1), hosts[1], session(1)), 4);
                let a = ask(&mut c, n as u8 + 1, vec![to(output, it)]);
                assert_eq!(results(&a), [(output, DONE, DEVICE)], "{case}");
                let twins = c.patch().subscriptions.iter().filter(|s| s.name == "Twin");
                let on: Vec<_> = twins
                    .map(|s| (session_of(s).map(|x| x.1), s.map.len()))
                    .collect();
                assert_eq!(on, [(Some(session(1)), n + 1)], "{case}");
            }
        }
    }
}

/// A route switched off is on no stream: its description says which of the two it is to, so a pick
/// of the other one makes a route of its own.
#[test]
fn a_pick_never_lands_on_a_route_switched_off_to_the_other_of_its_name() {
    let d = Dir::new("takes-twin-off");
    let mut c = show(&d);
    announce(&mut c, "Twin", 13, 21);
    let mut first = stream("Twin");
    first.origin = Ipv4Addr::new(192, 0, 2, 13);
    first.session_id = 21;
    first.destination = Ipv4Addr::new(239, 69, 13, 21);
    let mut s = sub(c.patch().next_id(), "Twin", &[(1, 1)], Some(&first));
    s.enabled = false;
    let id = c.add(1, 1_000, s).unwrap();
    announce(&mut c, "Twin", 13, 22);
    found_at(&mut c, &[(3, 13), (4, 13)]);
    let a = ask(&mut c, 1, vec![to(2, of(at(key("Twin", 1), 13, 22), 4))]);
    assert_eq!(results(&a), [(2, DONE, DEVICE)]);
    let (on, _) = c.patch().playing(2).unwrap();
    assert_eq!(session_of(on).map(|x| x.1), Some(22));
    assert_ne!(on.id, id);
    assert!(!c.patch().get(id).unwrap().enabled);
}

/// Two engines of one computer have one address, by which a stream's device is told: this one's own
/// ID says nothing of what the other sends.
#[test]
fn a_second_engine_of_this_computer_is_not_taken_for_this_one() {
    let d = Dir::new("takes-neighbour");
    let mut c = show(&d);
    c.set_identity(crate::core::Identity {
        aid: dev(1),
        ..c.identity()
    });
    c.set_own_address(Ipv4Addr::new(192, 0, 2, 13));
    let theirs = |channel| of(at(key("New", channel), 13, 1), 2);
    let a = ask(&mut c, 1, vec![to(4, theirs(1))]);
    assert_eq!(results(&a), [(4, DONE, SESSION)]);
    // Once it plays, its address has told this engine's ID: it is no other stream for that.
    let told = crate::unit::Unit {
        device: Some(crate::network::device_id(&dev(1))),
        session: Some((Ipv4Addr::new(192, 0, 2, 13), 1)),
        ..Default::default()
    };
    let new = c.patch.subscriptions.iter_mut().find(|s| s.name == "New");
    new.unwrap().identity = Some(told.to_text());
    let next = expects(to(4, theirs(2)), theirs(1));
    assert_eq!(results(&ask(&mut c, 2, vec![next])), [(4, DONE, SESSION)]);
    let subs = c.patch().subscriptions.iter();
    assert_eq!(subs.filter(|s| s.name == "New").count(), 1);
    // A line made while this engine's ID was taken for the sender's: by its session it is the one
    // that plays.
    let own = of(at(key("New", 3), 13, 1), 1);
    let a = ask(&mut c, 3, vec![to(3, own)]);
    assert_eq!(results(&a), [(3, DONE, SESSION)]);
    // A third one is found and theirs is not: nobody's stream is refused for that.
    found_at(&mut c, &[(3, 13)]);
    let a = ask(&mut c, 5, vec![to(2, theirs(2))]);
    assert_eq!(results(&a), [(2, DONE, SESSION)]);
    // Found by DNS-SD, it is known by its device.
    found_at(&mut c, &[(2, 13)]);
    let a = ask(&mut c, 4, vec![to(3, theirs(4))]);
    assert_eq!(results(&a), [(3, DONE, DEVICE)]);
}

/// Two engines of one computer send by one name: the list has only the later, as after a restart. An
/// output on the earlier one is not on the later for that.
#[test]
fn of_two_of_one_name_and_address_the_picked_one_plays() {
    let d = Dir::new("takes-one-address");
    let mut c = show(&d);
    announce(&mut c, "New", 13, 9);
    // The earlier one is not in the list: a click routes it by its description.
    let mut earlier = stream("New");
    earlier.origin = Ipv4Addr::new(192, 0, 2, 13);
    earlier.session_id = 1;
    earlier.destination = Ipv4Addr::new(239, 69, 13, 1);
    earlier.channels = 8;
    let mut new = sub(90, "New", &[(1, 1)], Some(&earlier));
    new.follow = Some(c.follow_of("New", Some(&earlier.to_sdp())));
    let out = c.patch().playing(1).map(|p| p.0.id);
    out.into_iter()
        .for_each(|id| c.remove(1, 1_000, id).unwrap());
    c.add(1, 1_000, new).unwrap();
    let group = |c: &Core| {
        let id = c.patch().playing(1).unwrap().0.id;
        c.resolver.joined(id).unwrap().0.destination
    };
    let before = group(&c);
    let line = expects(to(1, at(key("New", 1), 13, 9)), at(key("New", 1), 13, 1));
    let a = ask(&mut c, 2, vec![line]);
    assert_eq!(results(&a), [(1, DONE, SESSION)]);
    assert_ne!(a.undo, [0; 16], "nothing was changed");
    assert_ne!(group(&c), before);
}

#[test]
fn of_two_senders_of_one_name_each_output_gets_its_own() {
    let d = Dir::new("takes-twins");
    let mut c = show(&d);
    announce(&mut c, "New", 14, 4);
    found_at(&mut c, &[(3, 13), (4, 14)]);
    let a = ask(
        &mut c,
        1,
        vec![to(1, of(key("New", 1), 3)), to(2, of(key("New", 1), 4))],
    );
    assert_eq!(results(&a), [(1, DONE, DEVICE), (2, DONE, DEVICE)]);
    let origin = |c: &Core, o| {
        c.patch()
            .playing(o)
            .unwrap()
            .0
            .stream_key()
            .origin
            .unwrap()
            .0
    };
    assert_eq!(origin(&c, 1), Ipv4Addr::new(192, 0, 2, 13));
    assert_eq!(origin(&c, 2), Ipv4Addr::new(192, 0, 2, 14));
    // The second channel goes where the first is, and swapping them swaps the devices.
    let a = ask(
        &mut c,
        2,
        vec![
            to(1, of(key("New", 2), 4)),
            to(2, of(key("New", 2), 3)),
            to(4, of(key("New", 1), 4)),
        ],
    );
    assert!(a.applied);
    assert_eq!(origin(&c, 1), Ipv4Addr::new(192, 0, 2, 14));
    assert_eq!(origin(&c, 2), Ipv4Addr::new(192, 0, 2, 13));
    assert_eq!(origin(&c, 4), Ipv4Addr::new(192, 0, 2, 14));
    let news = c.patch().subscriptions.iter().filter(|s| s.name == "New");
    assert_eq!(news.count(), 2);
}

#[test]
fn what_is_missing_is_named_beside_what_could_be_done() {
    let d = Dir::new("takes-missing");
    let mut c = show(&d);
    let before = c.patch().clone();
    let a = ask(
        &mut c,
        1,
        vec![
            to(1, key("New", 1)),
            to(9, key("New", 1)),
            to(4, key("Gone", 1)),
        ],
    );
    assert!(!a.applied);
    assert_eq!(
        results(&a),
        [
            (1, NOT_DONE, NAME),
            (9, NO_SUCH_OUTPUT, NAME),
            (4, SOURCE_NOT_HEARD, NONE)
        ]
    );
    assert_eq!(*c.patch(), before);
}

#[test]
fn a_take_there_is_no_room_for_says_so() {
    let d = Dir::new("takes-room");
    let store = Store::at(d.file()).with_profile(crate::profile::Profile::Small);
    let outputs = (1..=16).map(|n| format!("Out {n}")).collect();
    let mut c = Core::open(store, None, "Small", None, outputs, true, 0, 1_000);
    let most = c.patch().profile.subscriptions() as u16;
    for n in 1..=most + 1 {
        announce(&mut c, &format!("S{n}"), 20 + n as u8, 1);
    }
    let all = |n: std::ops::RangeInclusive<u16>| {
        n.map(|n| to(n, key(&format!("S{n}"), 1)))
            .collect::<Vec<_>>()
    };
    assert!(ask(&mut c, 1, all(1..=most)).applied);
    let before = c.patch().clone();
    let a = ask(&mut c, 2, all(1..=most + 1));
    assert!(!a.applied);
    assert_eq!(a.results.last().unwrap().result, NO_ROOM);
    assert!(a.results[..usize::from(most)]
        .iter()
        .all(|r| r.result == NOT_DONE));
    assert_eq!(*c.patch(), before);
    // One that ends within the limit is taken.
    let mut lines = all(most + 1..=most + 1);
    lines.push(nothing(1));
    assert!(ask(&mut c, 3, lines).applied);
}

#[test]
fn undo_leaves_what_somebody_changed_since_and_says_so() {
    let d = Dir::new("takes-undo-other");
    let mut c = show(&d);
    let a = ask(&mut c, 1, vec![to(1, key("New", 1)), to(4, key("New", 2))]);
    // Somebody else, on output 1; and then a Take of theirs.
    assert!(ask(&mut c, 2, vec![to(1, key("B", 2))]).applied);
    let u = undo(&mut c, 3, a.undo);
    assert!(u.applied);
    assert_eq!(results(&u), [(1, CHANGED_SINCE, NONE), (4, DONE, NONE)]);
    assert_eq!(c.patch().plays(1), Some(("B", 2)));
    assert_eq!(c.patch().plays(4), None);
    // The Undo is itself a Take that can be undone.
    let back = undo(&mut c, 4, u.undo);
    assert!(back.applied);
    assert_eq!(c.patch().plays(4), Some(("New", 2)));
    // Two people's Takes each have their own; the last four are kept.
    assert_eq!(c.undo_heads().len(), 4);
    assert!(ask(&mut c, 5, vec![nothing(1)]).applied);
    let take = TakeEntry {
        format: FORMAT,
        number: [9; 8],
        set: a.undo,
        ..TakeEntry::default()
    };
    assert_eq!(c.take_routes(3, 3_000, &take), Err(TakeRefused::NoSuchSet));
}

#[test]
fn undo_puts_back_a_stream_that_is_not_there_and_its_label() {
    let d = Dir::new("takes-undo-gone");
    let mut c = routed(&d);
    announce(&mut c, "New", 13, 1);
    // A and B are not announced: a click could not be sure, Undo is.
    let was = c.patch().clone();
    let a = ask(&mut c, 1, vec![to(3, key("New", 1)), to(1, key("New", 2))]);
    assert!(c.patch().subscriptions.iter().all(|s| s.name != "B"));
    let u = undo(&mut c, 2, a.undo);
    assert!(u.results.iter().all(|r| r.result == DONE));
    assert_eq!(alike(c.patch()), alike(&was));
    assert_eq!(bare(&saved(&d)), bare(c.patch()));
}

#[test]
fn the_undo_can_be_read_as_a_set() {
    use anyway_control_face::numbers::set_flags;
    use anyway_control_face::wire::SetLine;
    let d = Dir::new("takes-undo-set");
    let mut c = show(&d);
    let a = ask(&mut c, 7, vec![to(3, key("New", 1)), nothing(1)]);
    let set = c.undo_set(&a.undo).unwrap();
    assert_eq!((set.flags, set.take), (set_flags::UNDO, [7; 8]));
    let lines: Vec<_> = set.devices[0]
        .lines
        .iter()
        .map(|l| l.read().unwrap())
        .collect();
    let undo = |output, source, made| SetLine::Undo {
        output,
        source,
        made,
    };
    assert_eq!(
        lines,
        [
            undo(1, Some((0, 1)), None),
            undo(3, Some((1, 1)), Some((2, 1)))
        ]
    );
    let names: Vec<_> = set.sends.iter().map(|s| s.name.as_str()).collect();
    assert_eq!(names, ["A", "B", "New"]);
    // Its name is the set's that was taken: none here, and the page says when it was.
    let named = anyway_control_face::wire::SetEntry {
        name: "Before".into(),
        ..set
    };
    anyway_control_face::routes::check_set(&named).unwrap();
}

/// The subscriptions without the descriptions the network gave them, which are saved a little later.
fn bare(p: &Patch) -> Vec<Subscription> {
    let mut all = p.subscriptions.clone();
    let paths = all.iter_mut().flat_map(|s| &mut s.paths);
    paths.for_each(|p| p.sdp = None);
    all
}

/// The subscriptions without their numbers, in the order of what they are: an ID is never used
/// twice, so one made again has another.
fn alike(p: &Patch) -> Vec<Subscription> {
    let mut all = bare(p);
    for s in &mut all {
        s.id = 0;
        s.paths.iter_mut().for_each(|p| p.endpoint = 0);
    }
    all.sort_by_key(|s| format!("{s:?}"));
    all
}

/// A small generator of its own (no dependency): the same every run.
struct Dice(u64);
impl Dice {
    fn next(&mut self, n: u64) -> u64 {
        self.0 = (self.0)
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        (self.0 >> 33) % n
    }
}

const OUTPUTS: u16 = 6;
/// Streams' names and hosts: the last two are two devices' of one name.
const SENDS: [(&str, u8); 6] = [
    ("A", 11),
    ("B", 12),
    ("C", 13),
    ("D", 14),
    ("T", 15),
    ("T", 16),
];

/// A core with some of `SENDS` subscribed to, some off, some on no output.
fn random(d: &Dir, dice: &mut Dice, twins: bool) -> Core {
    let outputs = (1..=OUTPUTS).map(|n| format!("Out {n}")).collect();
    let store = Store::at(d.file());
    let mut c = Core::open(store, None, "Random", None, outputs, true, 0, 1_000);
    let sends = if twins { 6 } else { 4 };
    let mut free: Vec<u16> = (1..=OUTPUTS).collect();
    for _ in 0..dice.next(5) {
        let mut map = Vec::new();
        for _ in 0..dice.next(3) {
            if !free.is_empty() {
                let output = free.remove(dice.next(free.len() as u64) as usize);
                map.push((output, dice.next(3) as u16 + 1));
            }
        }
        let id = c.patch().next_id();
        let (name, host) = SENDS[dice.next(sends) as usize];
        let mut stored = stream(name);
        stored.origin = Ipv4Addr::new(192, 0, 2, host);
        stored.destination = Ipv4Addr::new(239, 69, host, 1);
        let stored = (host > 14).then_some(&stored);
        let mut s = sub(id, name, &map, stored);
        s.redundant_set = id as u16;
        s.enabled = dice.next(4) != 0;
        c.add(1, 1_000, s).unwrap();
    }
    for (name, host) in &SENDS[..sends as usize] {
        announce(&mut c, name, *host, 1);
    }
    c
}

fn random_lines(dice: &mut Dice, twins: bool) -> Vec<TakeLineEntry> {
    let sends = if twins { 6 } else { 4 };
    let mut outputs: Vec<u16> = (1..=OUTPUTS).collect();
    let mut lines = Vec::new();
    for _ in 0..=dice.next(u64::from(OUTPUTS)) {
        let output = outputs.remove(dice.next(outputs.len() as u64) as usize);
        let (name, host) = SENDS[dice.next(sends) as usize];
        let one = at(key(name, dice.next(3) as u16 + 1), host, 1);
        lines.push(match dice.next(4) {
            0 => nothing(output),
            _ => to(output, one),
        });
    }
    lines
}

/// Whatever the patch and the lines: a Take leaves the patch that its lines would have left one
/// after another, each a Take of its own; and, where no name is on two devices, the patch that
/// the page's clicks of today would have left.
#[test]
fn a_take_is_the_same_as_its_lines_one_after_another() {
    for round in 0..400 {
        let twins = round % 2 == 1;
        let tag = |t: &str| Dir::new(&format!("takes-random-{t}"));
        let (da, db, dc) = (tag("a"), tag("b"), tag("c"));
        let core = |d: &Dir| random(d, &mut Dice(round), twins);
        let (mut a, mut b, mut c) = (core(&da), core(&db), core(&dc));
        let lines = random_lines(&mut Dice(round + 7_000), twins);
        let start = a.patch().subscriptions.clone();
        let got = ask(&mut a, 1, lines.clone());
        assert!(got.applied, "round {round}: {got:?}");
        for (i, l) in lines.iter().enumerate() {
            assert!(ask(&mut b, i as u8 + 1, vec![l.clone()]).applied);
            if twins {
                continue;
            }
            let held = c.patch().subscriptions.iter().find_map(|s| {
                let e = s.map.iter().find(|e| e.output == l.output)?;
                Some((s.name.clone(), e.channel))
            });
            match (l.to.is_nothing(), held) {
                (false, _) => click(&mut c, &l.to.name, l.to.channel, l.output, true),
                (true, Some((name, channel))) => click(&mut c, &name, channel, l.output, false),
                (true, None) => {}
            }
        }
        let with = |c: &Core| (c.patch().subscriptions.clone(), c.patch().next_id());
        assert_eq!(
            with(&a),
            with(&b),
            "round {round}: from {start:?} with {lines:?}"
        );
        if !twins {
            assert_eq!(
                with(&a),
                with(&c),
                "round {round}: from {start:?} with {lines:?}"
            );
        }
        assert_eq!(bare(&saved(&da)), bare(a.patch()), "round {round}");
        for l in lines.iter().filter(|l| !l.to.is_nothing()) {
            let s = a.patch().playing(l.output).unwrap().0;
            // What it plays: the stream it is joined on, else the one it was made for.
            let joined = a.joined(s.id).map(|(j, _)| j.origin);
            let origin = joined.or(s.stream_key().origin.map(|(at, _)| at));
            let origin = origin.map(|at| at.to_string());
            assert!(
                origin.is_none_or(|o| o == l.to.origin),
                "round {round}: output {} from {start:?} with {lines:?} to {:?}",
                l.output,
                a.patch().subscriptions
            );
        }
    }
}

/// Undo puts back the subscriptions as they were, those that were off and on nothing among them.
#[test]
fn undo_puts_back_exactly_what_was_there() {
    for round in 0..400 {
        let d = Dir::new("takes-undo-random");
        let twins = round % 2 == 1;
        let mut c = random(&d, &mut Dice(round), twins);
        let was = alike(c.patch());
        let lines = random_lines(&mut Dice(round + 9_000), twins);
        let a = ask(&mut c, 1, lines.clone());
        let taken = alike(c.patch());
        if a.undo == [0; 16] {
            assert_eq!(was, taken, "round {round}");
            continue;
        }
        let u = undo(&mut c, 2, a.undo);
        assert!(
            u.results.iter().all(|r| r.result == DONE),
            "round {round}: {u:?}"
        );
        assert_eq!(alike(c.patch()), was, "round {round}: with {lines:?}");
        assert_eq!(bare(&saved(&d)), bare(c.patch()), "round {round}");
        // And again: the Take is back.
        if u.undo != [0; 16] {
            undo(&mut c, 3, u.undo);
            assert_eq!(alike(c.patch()), taken, "round {round}: with {lines:?}");
        }
    }
}

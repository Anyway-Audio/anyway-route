// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

//! The parts of the resolver that decide who plays and what is said, each by itself, in tables:
//! where the tests that go through whole networks reach a line only by chance, a change of it was
//! noticed by none of them.

// The tables' rows are tuples.
#![allow(clippy::type_complexity)]

use super::*;
use crate::unit::{By, Last};

const GROUP: &str = "239.10.0.1";
const SECOND: &str = "239.20.0.1";

fn host(n: u8) -> Ipv4Addr {
    Ipv4Addr::new(192, 0, 2, n)
}

/// `name` from host `n`, session `n`, at `group`.
fn of(name: &str, n: u8, group: &str) -> StreamInfo {
    StreamInfo {
        origin: host(n),
        session_id: n.into(),
        ..stream(name, group, 5004)
    }
}

/// An announcement of `s`, as sighting number `seen`, at `seen` seconds.
fn announced(s: StreamInfo, seen: u64) -> Source {
    Source {
        says: Arc::new(Announced {
            keywords: None,
            key: format!("sap {} {}", s.origin, s.session_id),
            heard_from: None,
            second: None,
            addresses: Vec::new(),
            at_ms: seen * 1_000,
            seen,
            born: seen,
            born_ms: seen * 1_000,
            named: seen,
            placed: seen,
            stream: s,
        }),
        over: None,
        behind: Vec::new(),
    }
}

/// "Pulpit", stored at the group from host 1, and playing from the hosts `from` since the time 0;
/// it is 100 s now.
fn playing_from(from: [Option<u8>; 2]) -> Sub {
    let stored = of("Pulpit", 1, GROUP);
    let mut patch = super::sub(1, "Pulpit", Some(&stored));
    if from[1].is_some() {
        patch.redundant_set = 7;
        patch.paths.push(PathEntry {
            endpoint: 2,
            sdp: Some(of("Pulpit", 1, SECOND).to_sdp()),
        });
    }
    let mut sub = Sub::new(&patch);
    sub.join(
        &mut Vec::new(),
        stored,
        None,
        Some("sap 192.0.2.1 1".into()),
        0,
    );
    let j = sub.joined.as_mut().unwrap();
    (j.from, j.last_packet_ms) = (from.map(|n| n.map(host)), Some(100_000));
    sub.state.fine = Fine::Receiving;
    sub.now_ms = 100_000;
    sub.plays_since = Some((at(GROUP), from.map(|n| n.map(host)), 0));
    sub.last_from = from[0].or(from[1]).map(host);
    sub.under_of = sub.last_from;
    sub.ever = true;
    sub
}

fn at(group: &str) -> Address {
    (group.parse().unwrap(), 5004)
}

/// Known by host `n`'s address on the first path.
fn known_by(sub: &mut Sub, n: u8) {
    sub.unit = Some(Unit {
        from: Some(host(n)),
        session: Some((host(n), n.into())),
        by: Some(By::Announcement),
        ..Unit::default()
    });
    (sub.known, sub.certain) = ([Some((at(GROUP), host(n))), None], [true; 2]);
}

/// Rule 22: what is said of a sender that nothing confirms.
#[test]
fn a_sender_that_nothing_confirms_is_said_unless_nothing_speaks_against_it() {
    type With = fn(&mut Sub);
    let nothing: With = |_| {};
    let cases: [(&str, With, [bool; 3], bool); 13] = [
        // (own name announced there, given by the description, its very device)
        ("nothing known, nothing for it", nothing, [false; 3], true),
        (
            "nothing known, its name",
            nothing,
            [true, false, false],
            false,
        ),
        (
            "nothing known, described",
            nothing,
            [false, true, false],
            false,
        ),
        (
            "another known, its name",
            |s| known_by(s, 1),
            [true, true, false],
            true,
        ),
        (
            "another known, its device",
            |s| known_by(s, 1),
            [false, false, true],
            false,
        ),
        (
            "another played last",
            |s| s.known[0] = Some((at(GROUP), host(1))),
            [true, true, false],
            true,
        ),
        (
            "it played last",
            |s| s.known[0] = Some((at(GROUP), host(9))),
            [true, false, false],
            false,
        ),
        (
            "in dispute",
            |s| {
                s.unit = Some(Unit {
                    disputed: true,
                    refused: false,
                    ..Unit::default()
                })
            },
            [true, false, false],
            true,
        ),
        (
            "said of it before",
            |s| s.strange = Some(host(9)),
            [true, true, false],
            true,
        ),
        (
            "said of another before",
            |s| s.strange = Some(host(8)),
            [true, false, false],
            false,
        ),
        ("a person's word", |s| s.vouched = true, [false; 3], false),
        (
            "a person's word, another known",
            |s| {
                known_by(s, 1);
                s.vouched = true
            },
            [false; 3],
            false,
        ),
        (
            "known by an address, unsaid",
            |s| known_by(s, 9),
            [false; 3],
            true,
        ),
    ];
    for (what, with, [own, given, device], said) in cases {
        let mut sub = playing_from([Some(9), None]);
        with(&mut sub);
        let strange = sub.strange;
        sub.doubted(host(9), own, given, device);
        assert_eq!(sub.state.flags.unit_replaced, said, "{what}");
        assert_eq!(sub.state.replaced.is_some(), said, "{what}");
        assert_eq!(sub.unconfirmed, said, "{what}");
        // One that took another's place is remembered as such; one of whom nothing is known not.
        let open = what.starts_with("nothing known");
        let now = if said && !open {
            Some(host(9))
        } else {
            strange
        };
        assert_eq!(sub.strange, now, "{what}");
        // It ends with what ends it, and only what it said.
        sub.confirm("over");
        assert!(
            !sub.state.flags.unit_replaced && sub.state.replaced.is_none(),
            "{what}"
        );
        sub.state.flags.unit_replaced = true;
        sub.confirm("another's flag");
        assert!(sub.state.flags.unit_replaced, "{what}");
    }
}

/// A changed source filter waits while anything plays, on one path of two as well, and until what is
/// joined had time to come up.
#[test]
fn a_new_source_filter_waits_for_silence() {
    let (old, new) = (Some(host(1)), Some(host(5)));
    for (what, fine, joined_ms, keeps) in [
        ("plays", Fine::Receiving, 0, true),
        ("found", Fine::Found, 0, true),
        ("missing", Fine::Missing, 0, false),
        ("missing, joined just now", Fine::Missing, 98_001, true),
        ("missing, joined 2 s ago", Fine::Missing, 98_000, false),
    ] {
        for (path, down) in [(0, None), (1, None), (0, Some((0, 0))), (1, Some((1, 0)))] {
            let mut sub = playing_from([Some(1), Some(101)]);
            (sub.state.fine, sub.path_down) = (fine, down);
            sub.joined.as_mut().unwrap().at_ms = joined_ms;
            assert_eq!(sub.keeps_filter(100_000), keeps, "{what}");
            assert_eq!(sub.filter_for(path, old, old, 100_000), old);
            assert!(!sub.filter_waits[path], "nothing waits");
            let taken = if keeps { old } else { new };
            assert_eq!(
                sub.filter_for(path, old, new, 100_000),
                taken,
                "{what}, {path}"
            );
            assert_eq!(sub.filter_waits[path], keeps, "{what}, {path}");
        }
    }
}

/// Rule 17: an announcement is held by who found or receives it, joined or stored.
#[test]
fn who_holds_an_announcement() {
    let its = announced(of("Pulpit", 1, GROUP), 1);
    let another = |name: &str, group: &str| announced(of(name, 2, group), 2);
    let sub = playing_from([Some(1), None]);
    assert!(sub.holds(&its));
    // Joined by another key; stored at that address under that name.
    assert!(sub.holds(&another("Pulpit", GROUP)));
    assert!(!sub.holds(&another("Vox", GROUP)));
    assert!(!sub.holds(&another("Pulpit", "239.10.0.2")));
    let mut unstored = playing_from([Some(1), None]);
    unstored.stored = None;
    assert!(unstored.holds(&its) && !unstored.holds(&another("Pulpit", GROUP)));
    unstored.joined.as_mut().unwrap().key = None;
    assert!(
        unstored.holds(&another("Vox", GROUP)),
        "joined with no announcement: by address"
    );
    for (fine, holds) in [
        (Fine::Found, true),
        (Fine::Receiving, true),
        (Fine::Missing, false),
        (Fine::FormatMismatch, false),
    ] {
        let mut sub = playing_from([Some(1), None]);
        sub.state.fine = fine;
        assert_eq!(sub.holds(&its), holds, "{fine:?}");
        sub.held = true;
        assert!(!sub.holds(&its));
        (sub.held, sub.enabled) = (false, false);
        assert!(!sub.holds(&its));
    }
}

/// Rule 21: whom it knows at an address: per path, and the second only with the first it was heard
/// with.
#[test]
fn whom_it_knows_goes_with_the_address() {
    let mut sub = playing_from([Some(1), Some(101)]);
    sub.known = [Some((at(GROUP), host(1))), Some((at(SECOND), host(101)))];
    assert_eq!(sub.known_at(0, at(GROUP)), Some(host(1)));
    assert_eq!(sub.known_at(1, at(SECOND)), Some(host(101)));
    assert_eq!(sub.known_at(0, at(SECOND)), None);
    assert_eq!(sub.known_at(1, at(GROUP)), None);
    sub.known[0] = Some((at("239.10.0.2"), host(1)));
    assert_eq!(
        sub.known_at(1, at(SECOND)),
        None,
        "heard with another first path"
    );
    assert_eq!(sub.known_at(0, at("239.10.0.2")), Some(host(1)));
}

/// Rule 19: with an address set, only what is announced there may be followed.
#[test]
fn an_address_that_was_set_lets_only_what_is_there_be_followed() {
    let mut sub = playing_from([Some(1), None]);
    let here = announced(of("Pulpit", 2, GROUP), 2);
    let there = announced(of("Pulpit", 2, "239.10.0.2"), 2);
    assert!(sub.may_follow(&here) && sub.may_follow(&there));
    sub.set[0] = true;
    assert!(sub.may_follow(&here) && !sub.may_follow(&there));
}

/// Rule 20: an announcement of its name behind which another name stood is told apart only while its
/// own plays, or for a short while after somebody's word.
#[test]
fn when_a_name_that_was_anothers_is_told() {
    type With = fn(&mut Sub);
    let old = |sub: &mut Sub| sub.now_ms = 200_000;
    let cases: [(&str, With, bool); 12] = [
        (
            "its own plays, confirmed so",
            |s| s.confirmed[0] = Some((host(9), (host(1), 1))),
            false,
        ),
        (
            "plays by its address",
            |s| {
                s.confirmed[0] = Some((host(9), (host(8), 8)));
                s.joined.as_mut().unwrap().from[0] = Some(host(1))
            },
            false,
        ),
        ("plays, nothing confirmed", |_| {}, false),
        (
            "plays, another's by all signs",
            |s| s.confirmed[0] = Some((host(9), (host(8), 8))),
            true,
        ),
        (
            "only listens",
            |s| s.joined.as_mut().unwrap().listening = true,
            true,
        ),
        ("silent", |s| s.state.fine = Fine::Missing, true),
        (
            "silent, just announced",
            |s| {
                s.state.fine = Fine::Missing;
                s.now_ms = 100_000 + RENAMED_MS;
            },
            false,
        ),
        (
            "silent, announced a moment longer ago",
            |s| {
                s.state.fine = Fine::Missing;
                s.now_ms = 100_001 + RENAMED_MS;
            },
            true,
        ),
        (
            "silent, a person said so just now",
            |s| {
                s.state.fine = Fine::Missing;
                s.accepted_ms = Some(199_000);
            },
            false,
        ),
        (
            "silent since the word",
            |s| {
                s.state.fine = Fine::Missing;
                s.accepted_ms = Some(199_000);
                s.heard_ms = Some(199_000);
            },
            true,
        ),
        (
            "silent since before the word",
            |s| {
                s.state.fine = Fine::Missing;
                s.accepted_ms = Some(199_000);
                s.heard_ms = Some(198_999);
            },
            false,
        ),
        (
            "not joined",
            |s| {
                s.joined = None;
            },
            true,
        ),
    ];
    let own = announced(of("Pulpit", 1, GROUP), 100);
    let after = Source {
        over: Some("Vox".into()),
        ..own.clone()
    };
    for (what, with, untold) in cases {
        let mut sub = playing_from([Some(9), None]);
        old(&mut sub);
        with(&mut sub);
        assert_eq!(sub.is_untold(&after), untold, "{what}");
        assert!(!sub.is_untold(&own), "{what}: no other name was there");
    }
}

fn both_paths(paths: [PathState; 2]) -> Report {
    Report {
        second_path: SecondPath::Played { paths },
        ..playing()
    }
}

/// What `heard_playing` has learned of one path: whom it knows there, whether for certain, and
/// under which session it is confirmed.
fn learned(sub: &Sub, path: usize) -> (Option<u8>, bool, Option<u64>) {
    let known = sub.known[path].map(|(_, a)| a.octets()[3]);
    let certain = known.is_some() && sub.certain[path];
    (known, certain, sub.confirmed[path].map(|(_, (_, id))| id))
}

/// Rules 20 and 21: what is learned of a sender (host 9) that plays, by what is announced there.
#[test]
fn what_is_learned_of_who_plays() {
    type With = fn(&mut Sub);
    let own = || announced(of("Pulpit", 1, GROUP), 1);
    let gives = || announced(of("Pulpit", 9, GROUP), 1);
    let vox = || announced(of("Vox", 3, GROUP), 1);
    let was_vox = || Source {
        over: Some("Vox".into()),
        ..own()
    };
    let nothing: With = |_| {};
    let doubt = |since_ms, weak, newcomer| {
        Some(Doubt {
            since_ms,
            weak,
            newcomer,
        })
    };
    let learned_long = (Some(9), false, Some(1));
    let unlearned = (None, false, None);
    let sure = |id| (Some(9), true, id);
    // Then: whether it is said that another shares the address, and whether a doubt is left.
    #[rustfmt::skip]
    let cases: Vec<(&str, Vec<Source>, With, (Option<u8>, bool, Option<u64>), bool)> = vec![
        ("nothing announced", vec![], nothing, unlearned, false),
        ("its announcement gives it", vec![gives()], nothing, sure(Some(9)), false),
        ("of two, the one that gives it", vec![own(), gives()], nothing, sure(Some(9)), false),
        ("announced, not given, for long", vec![own()], nothing, learned_long, false),
        ("for just as long as another's may take", vec![own()], |s| s.plays_since.as_mut().unwrap().2 = 65_000, learned_long, false),
        ("a moment less", vec![own()], |s| s.plays_since.as_mut().unwrap().2 = 65_001, unlearned, false),
        ("another name there", vec![own(), vox()], nothing, unlearned, true),
        ("another name alone", vec![vox()], nothing, unlearned, true),
        ("given, another name there", vec![gives(), vox()], nothing, (None, false, Some(9)), true),
        ("another name was there", vec![was_vox()], nothing, unlearned, false),
        ("a person's word", vec![], |s| s.vouched = true, sure(None), false),
        ("a person's word, another name there", vec![vox()], |s| s.vouched = true, unlearned, true),
        ("a source filter", vec![], |s| s.stored.as_mut().unwrap().source = Some(host(9)), sure(None), false),
        ("another's source filter", vec![], |s| s.stored.as_mut().unwrap().source = Some(host(8)), unlearned, false),
        ("a filter for another group", vec![], |s| { let st = s.stored.as_mut().unwrap(); st.source = Some(host(9)); st.port = 5006 }, unlearned, false),
        ("known for certain", vec![], |s| { s.known[0] = Some((at(GROUP), host(9))); s.certain[0] = true }, sure(None), false),
        ("known, not for certain", vec![], |s| s.known[0] = Some((at(GROUP), host(9))), (Some(9), false, None), false),
        ("another known for certain", vec![], |s| { s.known[0] = Some((at(GROUP), host(8))); s.certain[0] = true }, (Some(8), true, None), false),
        ("another known for certain, announced", vec![own()], |s| { s.known[0] = Some((at(GROUP), host(8))); s.certain[0] = true }, learned_long, false),
        ("its unit's address", vec![], |s| known_by(s, 9), sure(None), false),
        ("its unit's, in dispute", vec![], |s| { known_by(s, 9); (s.known, s.unit.as_mut().unwrap().disputed) = ([None; 2], true) }, unlearned, false),
        ("its device's address", vec![], |s| s.device_at = vec![host(9)], sure(None), false),
        ("another device's", vec![], |s| s.device_at = vec![host(8)], unlearned, false),
    ];
    for (what, sources, with, then, shared) in cases {
        let mut sub = playing_from([Some(9), None]);
        with(&mut sub);
        sub.state.stranger = Some(Stranger::NotYet(host(9)));
        sub.heard_playing(&sources, &playing());
        assert_eq!(learned(&sub, 0), then, "{what}");
        assert_eq!(sub.state.shared.is_some(), shared, "{what}");
        assert_eq!(sub.state.stranger, None, "{what}");
        assert!(!sub.vouched, "{what}: the word is used up");
        // The sessions it may be of, until one gives it.
        let given = sources
            .iter()
            .any(|s| s.stream.origin == host(9) && s.stream.name == "Pulpit");
        let ungiven = sources
            .iter()
            .filter(|s| s.stream.name == "Pulpit" && !given);
        assert_eq!(sub.under.len(), ungiven.count(), "{what}");
        // Heard again, nothing is learned twice.
        sub.heard_playing(&sources, &playing());
        assert_eq!(
            sub.under.len(),
            sub.under.iter().collect::<BTreeSet<_>>().len()
        );
    }
    // Taken in doubt: by nothing but its address there, or in the place of another.
    #[rustfmt::skip]
    let cases = [
        ("its name since announced", own(), doubt(0, true, false), false, false),
        ("a newcomer, nothing new announced", own(), doubt(1_001, true, true), false, false),
        ("a newcomer, announced as it came", own(), doubt(1_000, true, true), true, false),
        ("a newcomer, not for long", own(), doubt(65_001, false, false), false, false),
        ("no newcomer, for long", own(), doubt(65_000, false, false), true, false),
        ("the announcement gives it", gives(), doubt(99_000, true, true), true, true),
    ];
    for (what, source, doubt, learns, over) in cases {
        let mut sub = playing_from([Some(9), None]);
        sub.doubt = doubt;
        sub.heard_playing(&[source], &playing());
        assert_eq!(learned(&sub, 0).0.is_some(), learns, "{what}");
        assert_eq!(sub.confirmed[0].is_some(), learns, "{what}");
        assert_eq!(sub.doubt.is_none(), over, "{what}");
    }
    // The unit known before a dispute, back at its address, with its own session announced.
    for (session, settled) in [(1, true), (7, false)] {
        let mut sub = playing_from([Some(9), None]);
        known_by(&mut sub, 9);
        sub.known = [None; 2];
        let unit = sub.unit.as_mut().unwrap();
        (unit.disputed, unit.session) = (true, Some((host(1), session)));
        sub.heard_playing(&[own()], &playing());
        assert_eq!(learned(&sub, 0), (Some(9), settled, Some(1)));
        assert_eq!(sub.unit.as_ref().unwrap().disputed, !settled);
        assert_eq!(sub.unwritten, settled);
    }
}

/// The same of the second path, which goes by the first while both play, and by its own
/// announcement while it plays alone.
#[test]
fn what_is_learned_of_the_second_path() {
    use PathState::{Active, Silent};
    let twice = |n: u8| {
        let mut s = announced(of("Pulpit", n, GROUP), 1);
        Arc::make_mut(&mut s.says).second = Some(of("Pulpit", n, SECOND));
        s
    };
    let ask = |paths, sources: &[Source], first: Option<u8>| {
        let mut sub = playing_from([first, Some(109)]);
        sub.heard_playing(sources, &both_paths(paths));
        [learned(&sub, 0), learned(&sub, 1)]
    };
    let nothing = (None, false, None);
    // Both play: what the first's is, the second's is.
    let both = ask([Active; 2], &[twice(9)], Some(9));
    assert_eq!(both, [(Some(9), true, Some(9)), (Some(109), true, Some(9))]);
    let both = ask([Active; 2], &[twice(1)], Some(9));
    assert_eq!(
        both,
        [(Some(9), false, Some(1)), (Some(109), false, Some(1))]
    );
    // Of a path that is silent nothing is learned.
    let one = ask([Active, Silent], &[twice(9)], Some(9));
    assert_eq!(one, [(Some(9), true, Some(9)), nothing]);
    let two = ask([Silent, Active], &[twice(109)], Some(9));
    assert_eq!(two, [nothing, (Some(109), true, Some(109))]);
    // The second alone, given or not.
    let two = ask([Silent, Active], &[twice(109)], None);
    assert_eq!(two, [nothing, (Some(109), true, Some(109))]);
    let two = ask([Silent, Active], &[twice(1)], None);
    assert_eq!(two, [nothing, (Some(109), false, Some(1))]);
    // A person's word is for what plays then, on whichever path.
    for (paths, path) in [([Silent, Active], 1), ([Active; 2], 0)] {
        let mut sub = playing_from([Some(9), Some(109)]);
        sub.vouched = true;
        sub.heard_playing(&[], &both_paths(paths));
        assert!(learned(&sub, path).1 && !sub.vouched, "{paths:?}");
    }
}

/// The devices DNS-SD finds: each ID at an address.
fn found(ids: &[(u8, &str)]) -> Devices {
    let mut all = Devices::new();
    for (n, id) in ids {
        all.entry(host(*n)).or_default().insert(id.to_string());
    }
    all
}

/// Rule 22: the unit kept, and what is said, for each that plays from host 9 (or on the second path
/// from 109) beside the one it is known by.
#[test]
fn what_is_kept_of_the_unit_that_plays() {
    type With = fn(&mut Sub);
    let unit = |device: Option<&str>, from: Option<u8>, session: Option<u8>, by| Unit {
        device: device.map(str::to_string),
        from: from.map(host),
        session: session.map(|n| (host(n), n.into())),
        by: Some(by),
        ..Unit::default()
    };
    let gives = || announced(of("Pulpit", 9, GROUP), 1);
    let own = || announced(of("Pulpit", 1, GROUP), 1);
    let told: With = |s| (s.known[0], s.certain[0]) = (Some((at(GROUP), host(9))), true);
    let (ann, person) = (By::Announcement, By::Person);
    struct Case {
        what: &'static str,
        known: Option<Unit>,
        sources: Vec<Source>,
        devices: Devices,
        with: With,
        /// Then: whether another unit is said; the unit kept, but for whom it played last.
        said: bool,
        kept: Option<Unit>,
    }
    let case = |what,
                known: Option<Unit>,
                sources: Vec<Source>,
                ids: &[(u8, &str)],
                with,
                said,
                kept: Option<Unit>| Case {
        what,
        known,
        sources,
        devices: found(ids),
        with,
        said,
        kept,
    };
    let first = |s: u8| Some(unit(None, Some(9), Some(s), ann));
    let aa = |from, session| Some(unit(Some("aa"), Some(from), Some(session), ann));
    #[rustfmt::skip]
    let cases = vec![
        case("the first unit, announced", None, vec![gives()], &[], told, false, first(9)),
        case("and its device", None, vec![gives()], &[(9, "aa")], told, false, aa(9, 9)),
        case("of two devices there neither", None, vec![gives()], &[(9, "aa"), (9, "bb")], told, false, first(9)),
        case("not told to be its own, its name there", None, vec![own()], &[], |_| {}, false, None),
        case("its sessions change, its device the same", aa(9, 7), vec![gives()], &[(9, "aa")], told, false, aa(9, 9)),
        case("its device at another address", aa(8, 8), vec![gives()], &[(9, "aa")], told, false, aa(9, 9)),
        case("another device", aa(8, 8), vec![gives()], &[(9, "bb")], told, true, aa(8, 8)),
        case("a device with no ID", aa(8, 8), vec![gives()], &[], told, true, aa(8, 8)),
        case("one of two devices there is its own", aa(8, 8), vec![gives()], &[(9, "aa"), (9, "bb")], told, false, aa(9, 9)),
        case("its address and session", first(9), vec![gives()], &[], told, false, first(9)),
        case("its address, another session", first(7), vec![gives()], &[], told, true, first(7)),
        case("its address, announced as another's", first(9), vec![own()], &[], told, false, first(9)),
        case("its address, not announced", first(9), vec![], &[], told, false, first(9)),
        case("accepted, another session since", Some(unit(None, Some(9), Some(7), person)), vec![gives()], &[], told, false, Some(unit(None, Some(9), Some(9), person))),
        case("accepted at another address", Some(unit(None, Some(8), Some(8), person)), vec![gives()], &[], told, true, Some(unit(None, Some(8), Some(8), person))),
        case("a person's word now", aa(8, 8), vec![gives()], &[], |s| { (s.known[0], s.certain[0]) = (Some((at(GROUP), host(9))), true); s.accept_next = true }, false, Some(unit(None, Some(9), Some(9), person))),
        case("only by a source filter", None, vec![], &[], |s| { (s.known[0], s.certain[0]) = (Some((at(GROUP), host(9))), true); s.joined.as_mut().unwrap().stream.source = Some(host(9)) }, false, Some(unit(None, Some(9), Some(1), person))),
        case("only by the description's origin", None, vec![], &[], |s| { (s.known[0], s.certain[0]) = (Some((at(GROUP), host(9))), true); let j = s.joined.as_mut().unwrap(); (j.stream.origin, j.stream.session_id) = (host(9), 9) }, false, first(9)),
        case("by nothing that says who", None, vec![], &[], told, false, Some(unit(None, Some(9), None, ann))),
    ];
    for c in cases {
        let what = c.what;
        let mut sub = playing_from([Some(9), None]);
        sub.unit = c.known.clone();
        (c.with)(&mut sub);
        let mut acts = Vec::new();
        weigh_unit(&mut sub, &c.sources, &c.devices, 100_000, &mut acts);
        assert_eq!(sub.state.flags.unit_replaced, c.said, "{what}");
        assert_eq!(sub.state.replaced.is_some(), c.said, "{what}");
        let without_last = |u: Unit| Unit { last: None, ..u };
        assert_eq!(sub.unit.clone().map(without_last), c.kept, "{what}");
        // Whom it plays is remembered, whoever it is, once that is told.
        let last = sub
            .unit
            .as_ref()
            .and_then(|u| u.last)
            .map(|l| (l.at, l.from));
        let plays = c.kept.as_ref().map(|_| (at(GROUP), (host(9), None)));
        assert_eq!(last, plays, "{what}");
        let written = acts.iter().any(|a| matches!(a, Action::Remember { identity: Some(i), .. } if Unit::parse(i) == sub.unit));
        assert_eq!(written, c.kept.is_some(), "{what}");
        // Again: nothing new.
        acts.clear();
        sub.accept_next = false;
        weigh_unit(&mut sub, &c.sources, &c.devices, 100_000, &mut acts);
        assert!(acts.is_empty(), "{what}: {acts:?}");
    }
    // It is not weighed while it does not receive, or while alert 29 says that another shares it.
    for (fine, shared) in [(Fine::Found, false), (Fine::Receiving, true)] {
        let mut sub = playing_from([Some(9), None]);
        told(&mut sub);
        sub.unit = aa(8, 8);
        sub.state.fine = fine;
        let mut sources = vec![gives()];
        if shared {
            sources.push(announced(of("Vox", 3, GROUP), 1));
            sub.state.shared = Some("Vox".into());
        }
        let mut acts = Vec::new();
        weigh_unit(&mut sub, &sources, &found(&[]), 100_000, &mut acts);
        assert!(acts.is_empty() && !sub.state.flags.unit_replaced);
        assert_eq!(sub.unit, aa(8, 8));
    }
}

/// The same of a unit that plays on its second path alone.
#[test]
fn what_is_kept_of_a_unit_on_its_second_path_alone() {
    let twice = |n: u8| {
        let mut s = announced(of("Pulpit", n, GROUP), 1);
        Arc::make_mut(&mut s.says).second = Some(of("Pulpit", n, SECOND));
        s
    };
    let known = |device: Option<&str>, from: u8, second: Option<u8>| {
        let last = Last {
            at: at(GROUP),
            from: (host(from), second.map(host)),
            paired: second.is_some(),
        };
        Unit {
            device: device.map(str::to_string),
            from: Some(host(from)),
            session: Some((host(from), from.into())),
            last: Some(last),
            by: Some(By::Announcement),
            ..Unit::default()
        }
    };
    #[rustfmt::skip]
    let cases = [
        // known, announced, found by DNS-SD, whether another is said
        ("the second it was heard with", Some(known(None, 9, Some(109))), Some(9), None, false),
        ("not heard together", Some(known(None, 9, Some(108))), Some(9), None, true),
        ("its very session gives it", Some(known(None, 109, None)), Some(109), None, false),
        ("another's session gives it", Some(known(None, 9, None)), Some(109), None, true),
        ("its device", Some(known(Some("aa"), 9, None)), Some(109), Some("aa"), false),
        ("another device", Some(known(Some("aa"), 9, None)), Some(109), Some("bb"), true),
        ("a device with no ID", Some(known(None, 9, None)), Some(109), Some("bb"), true),
    ];
    for (what, unit, by, device, said) in cases {
        let mut sub = playing_from([None, Some(109)]);
        (sub.unit, sub.certain) = (unit.clone(), [true; 2]);
        sub.known = [Some((at(GROUP), host(9))), Some((at(SECOND), host(109)))];
        let sources: Vec<Source> = by.map(twice).into_iter().collect();
        let devices = found(&device.map(|d| (109, d)).into_iter().collect::<Vec<_>>());
        let mut acts = Vec::new();
        weigh_unit(&mut sub, &sources, &devices, 100_000, &mut acts);
        assert_eq!(sub.state.flags.unit_replaced, said, "{what}");
        assert_eq!(sub.unit, unit, "{what}: what is known stays");
    }
    // Nothing known: the announcement that gives it is; without one, nothing.
    for (by, session) in [(109, Some((host(109), 109))), (9, None)] {
        let mut sub = playing_from([None, Some(109)]);
        sub.known = [None, Some((at(SECOND), host(109)))];
        weigh_unit(
            &mut sub,
            &[twice(by)],
            &found(&[(109, "aa")]),
            100_000,
            &mut Vec::new(),
        );
        assert_eq!(sub.unit.as_ref().and_then(|u| u.session), session);
        assert_eq!(
            sub.unit.as_ref().and_then(|u| u.device.as_deref()),
            session.map(|_| "aa")
        );
        assert_eq!(sub.unit.and_then(|u| u.from), None);
    }
}

fn names(all: &[&Source]) -> Vec<String> {
    let mut all: Vec<_> = (all.iter())
        .map(|s| format!("{} {}", s.stream.name, s.stream.origin.octets()[3]))
        .collect();
    all.sort();
    all
}

/// Rule 20: which announcements at an address are its own, and which another name's.
#[test]
fn whose_an_announcement_at_its_address_is() {
    type With = fn(&mut Sub);
    let nothing: With = |_| {};
    let pulpit = |n| announced(of("Pulpit", n, GROUP), n.into());
    let vox = |n| announced(of("Vox", n, GROUP), n.into());
    let elsewhere = |name| announced(of(name, 4, "239.10.0.2"), 4);
    let behind = |front: Source, back: Source| Source {
        behind: vec![back],
        ..front
    };
    let placed = |mut s: Source, placed: u64, key: &str| {
        let a = Arc::make_mut(&mut s.says);
        (a.placed, a.key) = (placed, key.to_string());
        s
    };
    #[rustfmt::skip]
    let cases: Vec<(&str, Vec<Source>, With, &[&str], &[&str])> = vec![
        ("its name and another", vec![pulpit(1), vox(3)], nothing, &["Pulpit 1"], &["Vox 3"]),
        ("elsewhere is not there", vec![elsewhere("Pulpit"), elsewhere("Vox")], nothing, &[], &[]),
        ("its alias", vec![vox(3)], |s| s.aliases = vec![("sap 192.0.2.3 3".into(), 3)], &["Vox 3"], &[]),
        ("the stream a controller gave, by another name", vec![vox(1)], |s| (s.set[0], s.ever) = (true, false), &["Vox 1"], &[]),
        ("another session than the one given", vec![vox(3)], |s| (s.set[0], s.ever) = (true, false), &[], &["Vox 3"]),
        ("not once its own name was heard", vec![vox(1)], |s| s.set[0] = true, &[], &["Vox 1"]),
        ("nor when no controller gave it", vec![vox(1)], |s| s.ever = false, &[], &["Vox 1"]),
        ("another behind its own is what it was called before", vec![behind(pulpit(1), vox(3))], nothing, &["Pulpit 1"], &[]),
        ("another behind another still counts", vec![behind(vox(5), vox(3))], nothing, &[], &["Vox 3", "Vox 5"]),
        ("and one behind its own elsewhere", vec![behind(elsewhere("Pulpit"), vox(3))], nothing, &[], &["Vox 3"]),
        ("its alias behind another is no other", vec![behind(vox(5), vox(3))], |s| s.aliases = vec![("sap 192.0.2.3 3".into(), 3)], &[], &["Vox 5"]),
        // One announcer's names for the address: the newest stands.
        ("its own the newer", vec![placed(pulpit(1), 9, "sap 192.0.2.1 1"), placed(vox(1), 8, "sap 192.0.2.1 2")], nothing, &["Pulpit 1"], &[]),
        ("its own the older", vec![placed(pulpit(1), 8, "sap 192.0.2.1 1"), placed(vox(1), 9, "sap 192.0.2.1 2")], nothing, &[], &["Vox 1"]),
        ("two announcers' both stand", vec![placed(pulpit(1), 9, "sap 192.0.2.1 1"), placed(vox(3), 8, "sap 192.0.2.3 2")], nothing, &["Pulpit 1"], &["Vox 3"]),
        ("of one host's listings the newer stands", vec![placed(pulpit(1), 9, "ravenna 192.0.2.1 a"), placed(vox(1), 8, "ravenna 192.0.2.1 b")], nothing, &["Pulpit 1"], &[]),
        ("two hosts' listings both stand", vec![placed(pulpit(1), 9, "ravenna 192.0.2.1 a"), placed(vox(3), 8, "ravenna 192.0.2.3 b")], nothing, &["Pulpit 1"], &["Vox 3"]),
        ("one stream listed and announced under two names both stand", vec![placed(pulpit(1), 9, "ravenna 192.0.2.1 a"), placed(vox(1), 8, "sap 192.0.2.1 2")], nothing, &["Pulpit 1"], &["Vox 1"]),
    ];
    for (what, sources, with, own, others) in cases {
        let mut sub = playing_from([Some(9), None]);
        with(&mut sub);
        let (o, t) = announced_at(&sub, &sources, at(GROUP));
        assert_eq!(
            (names(&o), names(&t)),
            (
                own.iter().map(|s| s.to_string()).collect(),
                others.iter().map(|s| s.to_string()).collect()
            ),
            "{what}"
        );
    }
    // The newer of one announcer's elsewhere says nothing of this address.
    let sub = playing_from([Some(9), None]);
    let mut far = placed(vox(1), 9, "sap 192.0.2.1 2");
    let a = Arc::make_mut(&mut far.says);
    a.addresses = vec![at(GROUP)];
    a.stream.destination = "239.10.0.2".parse().unwrap();
    let near = placed(pulpit(1), 8, "sap 192.0.2.1 1");
    let all = [near, far];
    let (own, others) = announced_at(&sub, &all, at(GROUP));
    assert_eq!((own.len(), others.len()), (1, 1));
}

/// Rules 20 and 21: what `who` is told of a group: whether another name there is the very unit's
/// that plays, renamed; whether its own lives; and which newcomer has waited.
#[test]
fn what_is_told_of_a_group() {
    let ask = |with: &dyn Fn(&mut Sub), sources: &[Source]| {
        let mut sub = playing_from([Some(9), None]);
        sub.confirmed[0] = Some((host(9), (host(1), 1)));
        with(&mut sub);
        group(&sub, sources, 0, at(GROUP), None, 100_000)
    };
    let renamed =
        |with: &dyn Fn(&mut Sub), sources: &[Source]| ask(with, sources).others[0].renamed;
    let vox = |n: u8, id: u64| {
        let mut s = of("Vox", n, GROUP);
        s.session_id = id;
        announced(s, 5)
    };
    let nothing = |_: &mut Sub| {};
    assert!(
        renamed(&nothing, &[vox(1, 1)]),
        "the very session it is confirmed under"
    );
    assert!(
        renamed(&nothing, &[vox(1, 8)]),
        "its announcer, which gives its own name no more"
    );
    let own = || announced(of("Pulpit", 1, GROUP), 1);
    // (Listed at another address of its: of one host's names the newer stands alone.)
    let mut listed = own();
    Arc::make_mut(&mut listed.says).key = "ravenna 192.0.2.50 Pulpit".into();
    assert!(
        !renamed(&nothing, &[listed, vox(1, 8)]),
        "its announcer, which gives both"
    );
    assert!(!renamed(&nothing, &[vox(3, 3)]), "another's");
    let unconfirmed = |s: &mut Sub| s.confirmed[0] = None;
    assert!(!renamed(&unconfirmed, &[vox(1, 1)]));
    let under = |s: &mut Sub| s.under = vec![(host(3), 3)];
    assert!(
        renamed(&under, &[vox(3, 3)]),
        "one it may have been announced under"
    );
    assert!(!renamed(
        &|s: &mut Sub| {
            under(s);
            unconfirmed(s)
        },
        &[vox(3, 3)]
    ));
    // The session of the unit it is known by, when that is who plays: by its address or device.
    let unit = |from: u8| {
        move |s: &mut Sub| {
            s.unit = Some(Unit {
                from: Some(host(from)),
                session: Some((host(3), 3)),
                by: Some(By::Announcement),
                ..Unit::default()
            });
        }
    };
    assert!(renamed(&unit(9), &[vox(3, 3)]));
    assert!(!renamed(&unit(8), &[vox(3, 3)]), "another plays");
    assert!(renamed(
        &|s: &mut Sub| {
            unit(8)(s);
            s.device_at = vec![host(9)]
        },
        &[vox(3, 3)]
    ));
    assert!(
        !renamed(
            &|s: &mut Sub| {
                unit(9)(s);
                s.device_other = true
            },
            &[vox(3, 3)]
        ),
        "DNS-SD finds another"
    );
    // The other name is given for where its device is.
    assert!(renamed(
        &|s: &mut Sub| {
            unit(9)(s);
            s.device_at = vec![host(5)]
        },
        &[vox(5, 5)]
    ));
    assert!(
        !renamed(&|s: &mut Sub| s.device_at = vec![host(5)], &[vox(5, 5)]),
        "with no unit known"
    );
    // Its unit lives: announced anew since it was last heard.
    for (heard, alive) in [
        (None, true),
        (Some(999), true),
        (Some(1_000), false),
        (Some(2_000), false),
    ] {
        assert_eq!(
            ask(&|s: &mut Sub| s.heard_ms = heard, &[own()]).alive,
            alive
        );
    }
    // A newcomer has waited.
    for (since, waited) in [(65_000, Some(host(4))), (65_001, None)] {
        let g = ask(
            &|s: &mut Sub| s.newcomer = Some((host(4), since, 100_000)),
            &[],
        );
        assert_eq!(g.waited, waited);
    }
    // The name is announced, and only somewhere else.
    let there = || announced(of("Pulpit", 4, "239.10.0.2"), 4);
    assert!(ask(&nothing, &[there()]).elsewhere);
    assert!(!ask(&nothing, &[there(), own()]).elsewhere && !ask(&nothing, &[vox(3, 3)]).elsewhere);
    // Where its unit may be found, on the second path also by its own address, and by its
    // description's origin only while no other sender is known: that may announce for others. In a
    // dispute nowhere.
    let known = |s: &mut Sub| {
        unit(8)(s);
        s.device_at = vec![host(5)]
    };
    assert_eq!(ask(&known, &[]).device, [host(5), host(8)]);
    let mut sub = playing_from([Some(9), Some(109)]);
    known(&mut sub);
    assert_eq!(
        group(&sub, &[], 1, at(SECOND), None, 100_000).device,
        [host(5), host(8)]
    );
    sub.unit.as_mut().unwrap().from = None;
    assert_eq!(
        group(&sub, &[], 1, at(SECOND), None, 100_000).device,
        [host(5), host(3)]
    );
    sub.unit.as_mut().unwrap().from = Some(host(8));
    sub.unit.as_mut().unwrap().disputed = true;
    let g = group(&sub, &[], 0, at(GROUP), None, 100_000);
    assert!(g.disputed && g.device.is_empty());
}

/// Rule 20: one stream under two names, by SAP and as RAVENNA lists it.
#[test]
fn which_other_names_are_its_own_stream() {
    let listed = |s: StreamInfo, seen| {
        let mut a = announced(s, seen);
        Arc::make_mut(&mut a.says).key = "ravenna 192.0.2.1 Vox".into();
        a
    };
    let own = || announced(of("Pulpit", 1, GROUP), 1);
    let vox = || of("Vox", 1, GROUP);
    let ask = |sources: &[Source], named: &[&str]| {
        let mut sub = playing_from([Some(1), None]);
        sub.named = named.iter().map(|s| s.to_string()).collect();
        sub.learn_aliases(sources);
        sub.learn_aliases(sources);
        sub.aliases.len()
    };
    assert_eq!(ask(&[own(), listed(vox(), 2)], &[]), 1);
    assert_eq!(
        ask(
            &[
                own(),
                announced(
                    StreamInfo {
                        session_id: 2,
                        ..vox()
                    },
                    2
                )
            ],
            &[]
        ),
        0,
        "both by SAP"
    );
    assert_eq!(
        ask(
            &[
                own(),
                listed(
                    StreamInfo {
                        session_id: 2,
                        ..vox()
                    },
                    2
                )
            ],
            &[]
        ),
        0,
        "another session"
    );
    assert_eq!(
        ask(&[own(), listed(of("Vox", 1, "239.10.0.2"), 2)], &[]),
        0,
        "another address"
    );
    assert_eq!(ask(&[listed(vox(), 2)], &[]), 0, "its own is not announced");
    assert_eq!(
        ask(&[own(), listed(vox(), 2)], &["ravenna 192.0.2.1 Vox"]),
        0,
        "had its name before: renamed"
    );
    assert_eq!(
        ask(&[own(), listed(vox(), 2)], &["ravenna 192.0.2.1 gone"]),
        1,
        "one that is announced no more"
    );
    // Its alias as long as it says what it said then.
    let mut sub = playing_from([Some(1), None]);
    sub.learn_aliases(&[own(), listed(vox(), 2)]);
    sub.learn_aliases(&[listed(vox(), 2)]);
    assert_eq!(sub.aliases.len(), 1);
    sub.learn_aliases(&[listed(vox(), 3)]);
    assert!(sub.aliases.is_empty());
}

/// Rule 19: the group, port and filter a controller set stand, per path, against what is announced,
/// until the like is announced or somebody edits them.
#[test]
fn what_a_controller_set_stands_per_path_until_it_is_announced() {
    let filtered = |s: StreamInfo, n: u8| StreamInfo {
        source: Some(host(n)),
        ..s
    };
    let set = || {
        let first = filtered(of("Pulpit", 1, GROUP), 21);
        let mut patch = super::sub(1, "Pulpit", Some(&first));
        patch.redundant_set = 7;
        patch.paths.push(PathEntry {
            endpoint: 2,
            sdp: Some(filtered(of("Pulpit", 1, SECOND), 22).to_sdp()),
        });
        let mut sim = super::sim(&[]);
        sim.call(|r, now| r.upsert_set(now, &patch));
        let flags = |sim: &Sim| (sim.r.subs[&1].set, sim.r.subs[&1].filter_set);
        assert_eq!(flags(&sim), ([true; 2], [true; 2]));
        (sim, patch, flags)
    };
    let announce = |sim: &mut Sim, first: StreamInfo, second: StreamInfo| {
        let sighting = Sighting {
            keywords: None,
            key: key(1, 1),
            heard_from: None,
            second: Some(second),
            addresses: Vec::new(),
            stream: first,
        };
        sim.call(|r, now| r.found(now, sighting));
        let j = sim.r.subs[&1].joined.as_ref().unwrap();
        let of = |s: &StreamInfo| (s.destination.octets()[1], s.source.map(|a| a.octets()[3]));
        [of(&j.stream), of(j.second.as_ref().unwrap())]
    };
    let (one, two) = (|| of("Pulpit", 1, GROUP), || of("Pulpit", 1, SECOND));
    let far = || of("Pulpit", 1, "239.30.0.1");
    // Another second path announced: the one that was set stands; so do both filters.
    let (mut sim, _, flags) = set();
    assert_eq!(
        announce(&mut sim, one(), far()),
        [(10, Some(21)), (20, Some(22))]
    );
    assert_eq!(flags(&sim), ([false, true], [true; 2]));
    // Announced as it was set, with a filter like the first's: these are followed from now.
    announce(&mut sim, filtered(one(), 21), two());
    assert_eq!(flags(&sim), ([false; 2], [false, true]));
    announce(&mut sim, one(), filtered(two(), 22));
    assert_eq!(flags(&sim), ([false; 2], [false; 2]));
    assert_eq!(announce(&mut sim, one(), far())[1], (30, None));
    // An edit of one path is of that path; the same again is none.
    let (mut sim, mut patch, flags) = set();
    sim.upsert(&patch);
    assert_eq!(flags(&sim), ([true; 2], [true; 2]));
    patch.paths[1].sdp = Some(far().to_sdp());
    sim.upsert(&patch);
    assert_eq!(flags(&sim), ([true, false], [true, false]));
    patch.paths[0].sdp = Some(of("Pulpit", 1, "239.10.0.9").to_sdp());
    sim.upsert(&patch);
    assert_eq!(flags(&sim), ([false; 2], [false; 2]));
}

/// An edit that points it at another stream, or changes what it goes by, starts it afresh; any other
/// does not.
#[test]
fn an_edit_forgets_only_what_it_changes() {
    let stored = of("Pulpit", 1, GROUP);
    let patch = super::sub(1, "Pulpit", Some(&stored));
    let edited = |change: &dyn Fn(&mut Subscription)| {
        let mut sub = playing_from([Some(1), None]);
        sub.follow = patch.follow;
        sub.known[0] = Some((at(GROUP), host(1)));
        sub.aliases = vec![("ravenna x".into(), 1)];
        let mut patch = patch.clone();
        change(&mut patch);
        let left = sub.update(&patch);
        // Another stream; started afresh; who plays in doubt.
        (
            left,
            !sub.ever && sub.aliases.is_empty(),
            sub.doubt.is_some() && sub.known[0].is_none(),
        )
    };
    assert_eq!(edited(&|_| {}), (false, false, false));
    assert_eq!(edited(&|p| p.label = "Desk".into()), (false, false, false));
    assert!(edited(&|p| p.name = "Vox".into()).0);
    let another = StreamInfo {
        session_id: 5,
        ..stored.clone()
    };
    let of_another = |p: &mut Subscription| p.paths[0].sdp = Some(another.to_sdp());
    let (left, afresh, _) = edited(&of_another);
    assert!(left && afresh, "another session of its name");
    let newer = StreamInfo {
        session_version: 5,
        ..stored.clone()
    };
    assert_eq!(
        edited(&|p| p.paths[0].sdp = Some(newer.to_sdp())),
        (false, false, false)
    );
    assert_eq!(
        edited(&|p| p.follow = Some(Follow::Address)),
        (false, true, true)
    );
    // One that only listens plays nobody to doubt.
    let mut sub = playing_from([Some(1), None]);
    sub.joined.as_mut().unwrap().listening = true;
    let bare = Subscription {
        follow: Some(Follow::Address),
        ..patch.clone()
    };
    assert!(!sub.update(&bare) && sub.doubt.is_none());
    // A second path taken away takes each of its flags along.
    for flag in 0..4 {
        let mut sub = playing_from([Some(1), Some(101)]);
        let f = &mut sub.state.flags;
        match flag {
            0 => f.second_path_not_played = true,
            1 => f.first_path_down = true,
            2 => f.second_path_down = true,
            _ => {}
        }
        sub.path_down = Some((1, 0));
        sub.lines.clear();
        sub.update(&patch);
        assert_eq!(sub.state.flags, Flags::default(), "{flag}");
        assert_eq!(sub.lines.contains(&"second path removed".into()), flag < 3);
        assert_eq!(sub.path_down.is_none(), flag < 3);
    }
}

/// Rule 7: which addresses a missing streak has left, and when it may go to one again.
#[test]
fn a_streak_remembers_each_address_it_left() {
    let (a, b, c) = (GROUP, "239.10.0.2", "239.10.0.3");
    let mut sub = playing_from([Some(1), None]);
    sub.streak = Some(Streak {
        since_ms: 0,
        left: vec![(at(a), 1_000), (at(b), 2_000)],
        first: at(b),
        returned: false,
        moved_said: Vec::new(),
        turns_said: false,
    });
    sub.note_move(5_000, &of("Pulpit", 1, c));
    let streak = sub.streak.as_ref().unwrap();
    assert_eq!(streak.left, [(at(b), 2_000), (at(a), 5_000)]);
    assert!(!streak.returned);
    // Where it is it may always stay, also when it was left before.
    assert!(sub.may_move_to(&of("Pulpit", 1, a), 5_001));
    assert!(sub.may_move_to(&of("Pulpit", 1, c), 5_001), "never tried");
    assert!(
        sub.may_move_to(&of("Pulpit", 1, b), 5_001),
        "the first return"
    );
    sub.streak.as_mut().unwrap().returned = true;
    assert!(!sub.may_move_to(&of("Pulpit", 1, b), 31_999));
    assert!(sub.may_move_to(&of("Pulpit", 1, b), 32_000));
    sub.joined = None;
    assert!(
        sub.may_move_to(&of("Pulpit", 1, b), 5_001),
        "nothing is left for it"
    );
}

/// Rule 22: a person's word is for what played when it was given: the next one is weighed again.
#[test]
fn a_persons_word_ends_with_what_played() {
    let mut sub = playing_from([Some(9), None]);
    sub.shown = Some((Fine::Receiving, Flags::default()));
    sub.accept_next = true;
    sub.set_fine(Fine::Receiving, "nothing new");
    assert!(sub.accept_next);
    sub.set_fine(Fine::Missing, "missing");
    assert!(!sub.accept_next);
    // Given in a silence, it is for who plays next.
    sub.accept_next = true;
    sub.set_fine(Fine::Found, "found");
    sub.set_fine(Fine::Receiving, "receiving");
    assert!(sub.accept_next);
}

/// What was said of a silence, or of who shares its address, ends when it is off, held, on no output
/// or with no device, and only then.
#[test]
fn what_is_said_of_its_address_ends_when_it_does_not_run() {
    let run = |device: bool, change: &dyn Fn(&mut Sub)| {
        let mut sub = playing_from([Some(1), None]);
        sub.state.stranger = Some(Stranger::Several(host(3)));
        sub.state.shared = Some("Vox".into());
        sub.state.taken = Some("Vox".into());
        change(&mut sub);
        let sources = [announced(of("Pulpit", 1, GROUP), 1)];
        evaluate(&mut sub, &sources, device, 100_000, &mut Vec::new());
        assert_eq!(sub.state.taken, None);
        (
            sub.state.fine,
            sub.state.stranger.is_none() && sub.state.shared.is_none(),
        )
    };
    assert_eq!(run(true, &|_| {}), (Fine::Receiving, false));
    assert_eq!(run(false, &|_| {}), (Fine::NoOutputDevice, true));
    assert_eq!(run(true, &|s| s.enabled = false), (Fine::Disabled, true));
    assert_eq!(run(true, &|s| s.map.clear()), (Fine::NoOutputs, true));
    assert_eq!(run(true, &|s| s.held = true), (Fine::Held, true));
}

/// A stream that moves while it plays is joined with the filter its announcement gives there, not
/// with the one it had.
#[test]
fn a_stream_that_moves_takes_its_new_source_filter() {
    let filtered = |group: &str, n: u8, version: u64| StreamInfo {
        source: Some(host(n)),
        session_version: version,
        ..of("Pulpit", 1, group)
    };
    let mut sim = super::sim(&[super::sub(1, "Pulpit", None)]);
    sim.found(&filtered(GROUP, 1, 1), 1);
    sim.report(1, playing());
    let there = filtered("239.10.0.2", 5, 2);
    let acts = sim.found(&there, 1);
    assert_eq!(joins(&acts).last(), Some(&&there));
}

/// Two silent announcers of the name are tried in turn, once in 30 s each; that is said once.
#[test]
fn two_silent_addresses_are_tried_in_turn_and_that_is_said_once() {
    let (a, b) = (of("Pulpit", 1, GROUP), of("Pulpit", 2, "239.10.0.2"));
    let mut sim = super::sim(&[super::sub(1, "Pulpit", Some(&a))]);
    sim.found(&a, 1);
    sim.report(1, playing());
    sim.found(&b, 2);
    let (mut tried, mut said) = (Vec::new(), 0);
    for s in 0..150 {
        let acts = sim.at(s * 1_000);
        tried.extend(joins(&acts).iter().map(|j| (s, j.origin.octets()[3])));
        said += acts
            .iter()
            .filter(
                |a| matches!(a, Action::Say { line, .. } if line.contains("trying each in turn")),
            )
            .count();
    }
    assert_eq!(said, 1);
    let moves: Vec<u8> = tried.iter().map(|(_, n)| *n).collect();
    assert!(moves.starts_with(&[2, 1, 2, 1]), "{tried:?}");
    let far = tried.windows(3).all(|w| w[2].0 - w[0].0 >= 29);
    assert!(far, "an address again within 30 s: {tried:?}");
    // Neither is announced any more: joined again every 30 s all the same.
    sim.lost_as(&key(1, 1));
    sim.lost_as(&key(2, 2));
    let again: usize = (150..215).map(|s| joins(&sim.at(s * 1_000)).len()).sum();
    assert_eq!(again, 2);
}

/// The same for the second path: another address comes with its own filter.
#[test]
fn a_second_path_that_moves_takes_its_new_source_filter() {
    let filtered = |group: &str, n: u8| StreamInfo {
        source: Some(host(n)),
        ..of("Pulpit", 1, group)
    };
    let mut patch = super::sub(1, "Pulpit", Some(&of("Pulpit", 1, GROUP)));
    patch.redundant_set = 7;
    patch.paths.push(PathEntry {
        endpoint: 2,
        sdp: Some(filtered(SECOND, 22).to_sdp()),
    });
    let mut sim = super::sim(&[patch]);
    let mut tell = |second: StreamInfo| {
        let sighting = Sighting {
            keywords: None,
            stream: of("Pulpit", 1, GROUP),
            key: key(1, 1),
            heard_from: None,
            second: Some(second),
            addresses: Vec::new(),
        };
        sim.call(|r, now| r.found(now, sighting));
        let (_, second) = sim.r.joined(1).unwrap();
        second.map(|s| (s.destination, s.source))
    };
    let at = |s: StreamInfo| Some((s.destination, s.source));
    let old = filtered(SECOND, 22);
    assert_eq!(tell(old.clone()), at(old.clone()));
    assert_eq!(
        tell(filtered(SECOND, 23)),
        at(old),
        "at its address the new one waits"
    );
    let moved = filtered("239.20.0.2", 24);
    assert_eq!(tell(moved.clone()), at(moved));
}

/// Rule 24: when the announcement from the device's new address is taken before the stored one.
#[test]
fn when_a_device_that_moved_is_followed() {
    let there = announced(of("Pulpit", 7, GROUP), 5);
    let ask = |with: &dyn Fn(&mut Sub)| {
        let mut sub = playing_from([Some(1), None]);
        sub.device_at = vec![host(7)];
        with(&mut sub);
        sub.moved_to(&[&there]).is_some()
    };
    let silent = |s: &mut Sub| s.state.fine = Fine::Missing;
    let left = |s: &mut Sub| s.left = vec![(host(1), 0)];
    assert!(
        !ask(&|_| {}),
        "what plays stays, while it may be the device's"
    );
    assert!(ask(&left), "its device has left that address");
    assert!(ask(&silent));
    assert!(!ask(
        &|s| (s.device_at, s.state.fine) = (vec![], Fine::Missing)
    ));
    assert!(!ask(
        &|s| (s.device_at, s.state.fine) = (vec![host(1), host(7)], Fine::Missing)
    ));
    // A person said which it is: that one, and not while another plays.
    let person =
        |n: u8| move |s: &mut Sub| (s.person_moved, s.state.fine) = (Some(host(n)), Fine::Missing);
    assert!(ask(&person(7)) && !ask(&person(8)));
    let playing = |s: &mut Sub| {
        left(s);
        s.person_moved = Some(host(7));
    };
    assert!(!ask(&playing));
}

/// Rule 24: what makes an address one that its device has left, and what is only said.
#[test]
fn when_an_address_is_left() {
    let gives = |name: &str, n: u8, seen| announced(of(name, n, GROUP), seen);
    let ask = |ids: &[(u8, &str)], sources: &[Source], with: &dyn Fn(&mut Sub)| {
        let mut sub = playing_from([Some(1), None]);
        known_by(&mut sub, 1);
        sub.unit.as_mut().unwrap().device = Some("aa".into());
        (sub.from_ms, sub.stored) = (3_000, None);
        with(&mut sub);
        sub.locate(&found(ids), sources);
        (sub.has_left(host(1)), sub.elsewhere)
    };
    let nothing = |_: &mut Sub| {};
    let old = || gives("Pulpit", 1, 1);
    let moved = [(7, "aa")];
    assert_eq!(
        ask(&moved, &[old()], &nothing),
        (false, None),
        "DNS-SD alone"
    );
    assert_eq!(
        ask(&moved, &[old(), gives("Pulpit", 7, 4)], &nothing),
        (true, None)
    );
    assert_eq!(
        ask(&moved, &[old(), gives("Pulpit", 7, 3)], &nothing),
        (false, None),
        "announced before"
    );
    assert_eq!(
        ask(&moved, &[old(), gives("Vox", 7, 4)], &nothing),
        (false, None),
        "another stream of it"
    );
    assert_eq!(
        ask(&moved, &[old(), gives("Pulpit", 8, 4)], &nothing),
        (false, None),
        "another's"
    );
    // Where its own address was never announced, one announced elsewhere says nothing.
    assert_eq!(
        ask(&moved, &[gives("Pulpit", 7, 4)], &nothing),
        (false, None)
    );
    assert_eq!(
        ask(
            &moved,
            &[gives("Vox", 1, 1), gives("Pulpit", 7, 4)],
            &nothing
        ),
        (false, None)
    );
    assert_eq!(
        ask(&moved, &[old(), gives("Pulpit", 7, 4)], &|s| s.with_it =
            vec![host(7)]),
        (false, None)
    );
    // Another device there.
    assert_eq!(ask(&[(7, "aa"), (1, "bb")], &[], &nothing), (true, None));
    let beside = |s: &mut Sub| s.beside = ["bb".to_string()].into();
    assert_eq!(
        ask(&[(7, "aa"), (1, "bb")], &[], &beside),
        (false, None),
        "it was there with it"
    );
    assert_eq!(
        ask(&[(7, "aa"), (1, "aa")], &[], &nothing),
        (false, None),
        "it is there still"
    );
    assert_eq!(
        ask(&[], &[old(), gives("Pulpit", 7, 4)], &nothing),
        (false, None),
        "found nowhere"
    );
    // Another session there is said, and what a person accepted is not.
    let mut again = of("Pulpit", 1, GROUP);
    again.session_id = 77;
    let again = || announced(again.clone(), 2);
    assert_eq!(ask(&moved, &[again()], &nothing), (false, Some(host(7))));
    assert_eq!(
        ask(&moved, &[again()], &|s| s.accept_next = true),
        (false, None)
    );
    for (ago, said) in [(RENEWED_MS, true), (RENEWED_MS + 1, false)] {
        let renewed = |s: &mut Sub| (s.now_ms, s.renewed_ms) = (400_000, Some(400_000 - ago));
        assert_eq!(ask(&moved, &[old()], &renewed).1.is_some(), said);
    }
}

/// Rule 24: its own session, announced anew from an address since the device left that.
#[test]
fn when_a_device_is_back_at_an_address() {
    let mut sub = playing_from([Some(1), None]);
    known_by(&mut sub, 1);
    sub.left = vec![(host(1), 5_000)];
    let back = |id: u64, n: u8, seen| {
        let mut s = of("Pulpit", n, GROUP);
        s.session_id = id;
        announced(s, seen)
    };
    assert!(sub.is_back(&back(1, 1, 6)));
    assert!(!sub.is_back(&back(1, 1, 5)), "as it left");
    assert!(!sub.is_back(&back(2, 1, 6)), "another session");
    assert!(!sub.is_back(&back(1, 2, 6)), "another address");
}

/// Rule 21: one that plays by its address, whose name is announced for the first time: its own as far
/// as that says, and in doubt while it plays.
#[test]
fn a_first_announcement_puts_who_plays_by_address_in_doubt() {
    let own = announced(of("Pulpit", 1, GROUP), 1);
    let ask = |follow, ever, listening, source: &Source| {
        let mut sub = playing_from([Some(9), None]);
        (sub.follow, sub.ever) = (follow, ever);
        sub.joined.as_mut().unwrap().listening = listening;
        sub.learn_aliases(std::slice::from_ref(source));
        let weak = sub.doubt.map(|d| (d.weak, d.newcomer));
        (
            weak,
            sub.ever,
            sub.lines
                .iter()
                .any(|l| l.starts_with("another Pulpit is announced")),
        )
    };
    let doubt = Some((true, false));
    assert_eq!(ask(None, false, false, &own), (doubt, true, false));
    assert_eq!(
        ask(None, false, true, &own),
        (None, true, false),
        "nobody plays"
    );
    assert_eq!(
        ask(None, true, false, &own),
        (None, true, false),
        "announced before"
    );
    assert_eq!(
        ask(Some(Follow::Name), false, false, &own),
        (None, true, false)
    );
    assert_eq!(
        ask(Some(Follow::Address), false, false, &own),
        (None, true, false),
        "by its address for good"
    );
    assert_eq!(
        ask(Some(Follow::Sdp), false, false, &own),
        (doubt, true, false)
    );
    // By its SDP: another stream of the name is not it, and that is said.
    let another = announced(of("Pulpit", 4, "239.10.0.2"), 1);
    assert_eq!(
        ask(Some(Follow::Sdp), false, false, &another),
        (None, false, true)
    );
    assert_eq!(
        ask(Some(Follow::Sdp), true, false, &another),
        (None, true, false)
    );
}

/// Rule 20: when an address counts as another name's.
#[test]
fn when_an_address_is_taken() {
    let vox = || announced(of("Vox", 3, GROUP), 1);
    let own = || announced(of("Pulpit", 1, GROUP), 1);
    let ask = |sources: &[Source], with: &dyn Fn(&mut Sub)| {
        let mut sub = playing_from([Some(9), None]);
        with(&mut sub);
        taken_by(&sub, sources, 100_000)
    };
    let taken = Some("Vox".to_string());
    let confirmed = |s: &mut Sub| s.confirmed[0] = Some((host(9), (host(1), 1)));
    assert_eq!(ask(&[vox()], &|_| {}), taken);
    assert_eq!(
        ask(&[vox(), own()], &|_| {}),
        None,
        "its own is announced there too"
    );
    assert_eq!(ask(&[vox()], &confirmed), None, "what plays was confirmed");
    assert_eq!(
        ask(&[vox()], &|s| (s.follow, s.ever) =
            (Some(Follow::Address), false)),
        None
    );
    // Its first path is down, and the second goes on.
    let second = |s: &mut Sub| {
        confirmed(s);
        s.path_down = Some((0, 0));
    };
    assert_eq!(ask(&[vox()], &second), None);
    let silent = |s: &mut Sub| {
        confirmed(s);
        s.state.fine = Fine::Missing;
    };
    assert_eq!(ask(&[vox()], &silent), taken);
}

/// Rule 20: the other name at its address is offered as its own's new one, unless it is another entry
/// of the patch, or was somewhere else, or something else, before.
#[test]
fn when_another_name_is_offered() {
    let ask = |names: &[(u32, &str)],
               with: &dyn Fn(&mut Sub),
               change: &dyn Fn(&mut Announced),
               devices: &[(u8, &str)]| {
        let mut sub = playing_from([None, None]);
        (sub.state.fine, sub.state.taken) = (Fine::Missing, Some("Vox".into()));
        with(&mut sub);
        let mut vox = announced(of("Vox", 3, GROUP), 1);
        change(Arc::make_mut(&mut vox.says));
        let names: Vec<_> = names.iter().map(|(id, n)| (*id, n.to_string())).collect();
        renamed(&sub, &[vox], &found(devices), &names)
    };
    let (as_is, same) = (|_: &mut Sub| {}, |_: &mut Announced| {});
    let offered = Some(Renamed::Unknown);
    assert_eq!(ask(&[(1, "Pulpit")], &as_is, &same, &[]), offered);
    assert_eq!(
        ask(&[(1, "Vox")], &as_is, &same, &[]),
        offered,
        "its own entry"
    );
    assert_eq!(ask(&[(2, "Drums")], &as_is, &same, &[]), offered);
    assert_eq!(
        ask(&[(2, "Vox")], &as_is, &same, &[]),
        None,
        "another entry's"
    );
    assert_eq!(ask(&[], &|s| s.state.untold = true, &same, &[]), None);
    assert_eq!(
        ask(&[], &|s| s.state.taken = Some("Drums".into()), &same, &[]),
        None
    );
    assert_eq!(
        ask(&[], &as_is, &|a| a.placed = 2, &[]),
        None,
        "it was elsewhere before"
    );
    let known = |device: Option<&'static str>, session: u8| {
        move |s: &mut Sub| {
            known_by(s, session);
            s.unit.as_mut().unwrap().device = device.map(str::to_string);
        }
    };
    assert_eq!(
        ask(&[], &known(None, 3), &|a| a.placed = 2, &[]),
        Some(Renamed::SameSession)
    );
    assert_eq!(ask(&[], &known(None, 1), &same, &[(3, "aa")]), offered);
    assert_eq!(
        ask(&[], &known(Some("aa"), 1), &same, &[(3, "aa")]),
        Some(Renamed::SameDevice)
    );
    assert_eq!(ask(&[], &known(Some("aa"), 1), &same, &[(3, "bb")]), None);
}

/// Hosts heard for a whole window, each with its own stream or (`n`, `ssrc`) the stream `ssrc`.
fn window(number: u64, one: &[(u8, u8)], two: &[(u8, u8)]) -> Look {
    let of = |list: &[(u8, u8)]| {
        let of = |(n, ssrc): &(u8, u8)| Heard {
            from: host(*n),
            packets: 100,
            ssrc: (*ssrc).into(),
            sequence: 1,
            timestamp: 48,
        };
        list.iter().map(of).collect()
    };
    Look {
        number,
        paths: [of(one), of(two)],
    }
}

/// What a session is told by `settle`: per path whom to take; None: nothing. And whether over the
/// session that runs.
fn told(acts: &[Action]) -> Option<([Option<u8>; 2], bool, bool)> {
    acts.iter().rev().find_map(|a| match a {
        Action::Join {
            from,
            listen,
            over_running,
            ..
        } => Some((
            from.map(|a| a.map(|a| a.octets()[3])),
            *listen,
            *over_running,
        )),
        _ => None,
    })
}

/// Announced twice, on both paths, from host `n`.
fn pair_from(name: &str, n: u8) -> Source {
    let mut s = announced(of(name, n, GROUP), 1);
    Arc::make_mut(&mut s.says).second = Some(of(name, n, SECOND));
    s
}

/// Rule 21: a session joined again goes on with its senders, or listens.
#[test]
fn whom_a_session_joined_again_takes() {
    type With = fn(&mut Sub);
    let nothing: With = |_| {};
    let ask = |from: [Option<u8>; 2], sources: &[Source], with: With| {
        let mut sub = playing_from(from);
        sub.known = [
            from[0].map(|n| (at(GROUP), host(n))),
            from[1].map(|n| (at(SECOND), host(n))),
        ];
        with(&mut sub);
        let mut acts = Vec::new();
        sub.restart(&mut acts, 100_000, false);
        settle(&mut sub, sources, &found(&[]), None, 100_000, &mut acts);
        let j = sub.joined.as_ref().unwrap();
        assert_eq!(j.listening, told(&acts).unwrap().1);
        told(&acts).unwrap().0
    };
    let gives = [pair_from("Pulpit", 9)];
    let vox = [pair_from("Vox", 3)];
    let one = [Some(9), None];
    let two = [Some(9), Some(109)];
    assert_eq!(ask(one, &gives, nothing), one);
    assert_eq!(
        ask(one, &gives, |s| s.joined.as_mut().unwrap().last_packet_ms =
            Some(99_000)),
        one
    );
    assert_eq!(
        ask(one, &gives, |s| s.joined.as_mut().unwrap().last_packet_ms =
            Some(98_999)),
        [None; 2],
        "it sends no more"
    );
    assert_eq!(
        ask(one, &gives, |s| s.joined.as_mut().unwrap().last_packet_ms =
            None),
        [None; 2]
    );
    assert_eq!(
        ask(one, &vox, nothing),
        [None; 2],
        "another name has the address"
    );
    assert_eq!(ask(one, &[], nothing), one, "the one known");
    // A filter is the sender.
    let filter: With = |s| s.joined.as_mut().unwrap().stream.source = Some(host(5));
    assert_eq!(ask(one, &gives, filter), [Some(5), None]);
    assert_eq!(ask(one, &vox, filter), [None; 2]);
    // The second path goes on if it is known where that is sent now; else it is looked at first.
    assert_eq!(ask(two, &gives, nothing), two);
    assert_eq!(ask(two, &gives, |s| s.known[1] = None), one);
    assert_eq!(
        ask(two, &gives, |s| s.known[1] = Some((at(SECOND), host(8)))),
        one
    );
    // Another name alone on the second path speaks against both.
    let mut elsewhere = pair_from("Vox", 3);
    Arc::make_mut(&mut elsewhere.says).stream.destination = "239.10.0.2".parse().unwrap();
    let own = announced(of("Pulpit", 9, GROUP), 1);
    assert_eq!(ask(two, &[own, elsewhere], nothing), [None; 2]);
}

/// Rule 21: what plays, or has stopped, by what is announced now and by who is heard beside it.
#[test]
fn whom_a_session_that_runs_takes() {
    type With = fn(&mut Sub);
    let nothing: With = |_| {};
    let missing: With = |s| {
        s.state.fine = Fine::Missing;
        s.joined.as_mut().unwrap().last_packet_ms = Some(97_999);
    };
    let ask = |from: [Option<u8>; 2], sources: &[Source], look: Option<Look>, with: With| {
        let mut sub = playing_from(from);
        with(&mut sub);
        let mut acts = Vec::new();
        settle(
            &mut sub,
            sources,
            &found(&[]),
            look.as_ref(),
            100_000,
            &mut acts,
        );
        told(&acts)
    };
    let gives = |n| [pair_from("Pulpit", n)];
    let vox = [pair_from("Vox", 9)];
    let one = [Some(9), None];
    let listens = Some(([None; 2], true, false));
    assert_eq!(ask(one, &gives(9), None, nothing), None);
    assert_eq!(
        ask(one, &vox, None, nothing),
        listens,
        "renamed while it plays"
    );
    assert_eq!(
        ask(one, &vox, None, missing),
        listens,
        "or while it is silent"
    );
    assert_eq!(ask(one, &gives(9), None, missing), None);
    // Silent for more than 2 s, another is heard alone, and nothing says whose it is.
    let eight = || Some(window(1, &[(8, 8)], &[]));
    let takes = |n| Some(([Some(n), None], false, false));
    assert_eq!(ask(one, &gives(1), eight(), missing), takes(8));
    let just: With = |s| {
        s.state.fine = Fine::Missing;
        s.joined.as_mut().unwrap().last_packet_ms = Some(98_000);
    };
    assert_eq!(ask(one, &gives(1), eight(), just), None, "for just 2 s");
    let new: With = |s| {
        s.state.fine = Fine::Missing;
        let j = s.joined.as_mut().unwrap();
        (j.last_packet_ms, j.from_ms) = (None, 98_000);
    };
    assert_eq!(
        ask(one, &gives(1), eight(), new),
        None,
        "it has its time to begin"
    );
    // A window that was taken in, or that is none, says nothing.
    assert_eq!(
        ask(one, &gives(1), Some(window(0, &[(8, 8)], &[])), missing),
        None
    );
    let seen: With = |s| {
        s.state.fine = Fine::Missing;
        let j = s.joined.as_mut().unwrap();
        (j.last_packet_ms, j.look) = (Some(50_000), 1);
    };
    assert_eq!(ask(one, &gives(1), eight(), seen), None);
    // Heard again itself, the session just goes on.
    let nine = || Some(window(1, &[(9, 9)], &[]));
    assert_eq!(ask(one, &gives(9), nine(), missing), None);
    // What plays unconfirmed yields to the one its announcement gives.
    let both = || Some(window(1, &[(9, 9), (8, 8)], &[]));
    assert_eq!(ask(one, &gives(8), both(), nothing), takes(8));
    assert_eq!(ask(one, &gives(9), both(), nothing), None);
}

/// Rule 14 and 21: a second path that is closed or down, and a first that is.
#[test]
fn whom_the_other_path_of_two_takes() {
    type With = fn(&mut Sub);
    let nothing: With = |_| {};
    let ask = |from: [Option<u8>; 2], look: Look, with: With| {
        let mut sub = playing_from([from[0], Some(109)]);
        sub.joined.as_mut().unwrap().from = from.map(|n| n.map(host));
        with(&mut sub);
        let mut acts = Vec::new();
        let sources = [pair_from("Pulpit", 9)];
        settle(
            &mut sub,
            &sources,
            &found(&[]),
            Some(&look),
            100_000,
            &mut acts,
        );
        told(&acts)
    };
    let both = Some(([Some(9), Some(109)], false, true));
    let one = [Some(9), None];
    // The sender of the first's packets is the second's, joined over the session that runs.
    assert_eq!(ask(one, window(1, &[(9, 9)], &[(109, 9)]), nothing), both);
    assert_eq!(
        ask(one, window(1, &[(9, 9)], &[(109, 7)]), nothing),
        None,
        "another stream"
    );
    assert_eq!(
        ask(one, window(1, &[], &[(109, 9)]), nothing),
        None,
        "the first was not heard"
    );
    let two = [Some(9), Some(109)];
    assert_eq!(
        ask(two, window(1, &[(9, 9)], &[(109, 9)]), nothing),
        None,
        "it has them"
    );
    assert_eq!(
        ask(two, window(1, &[(9, 9)], &[(108, 9)]), nothing),
        Some(([Some(9), Some(108)], false, true))
    );
    // The second alone: the first is joined when it sends the same.
    let second = [None, Some(109)];
    let confirmed: With = |s| s.confirmed[1] = Some((host(109), (host(9), 9)));
    assert_eq!(
        ask(second, window(1, &[(9, 9)], &[(109, 9)]), confirmed),
        both
    );
    assert_eq!(
        ask(second, window(1, &[(9, 9)], &[(109, 7)]), confirmed),
        None,
        "what plays was confirmed"
    );
    assert_eq!(
        ask(
            second,
            window(1, &[(9, 9)], &[(109, 7), (108, 9)]),
            confirmed
        ),
        Some(([Some(9), Some(108)], false, false)),
        "and the one announced has its own second path beside it"
    );
    assert_eq!(
        ask(second, window(1, &[(9, 9)], &[(109, 7)]), nothing),
        Some(([Some(9), None], false, false)),
        "and was not"
    );
}

/// Rule 21: with what doubt one is taken that was heard while nobody played.
#[test]
fn how_sure_it_is_of_whom_it_takes() {
    type With = fn(&mut Sub);
    let nothing: With = |_| {};
    let ask = |sources: &[Source], with: With| {
        let mut sub = playing_from([None, None]);
        sub.state.fine = Fine::Found;
        sub.joined.as_mut().unwrap().listening = true;
        with(&mut sub);
        let mut acts = Vec::new();
        let look = window(1, &[(8, 8)], &[]);
        settle(
            &mut sub,
            sources,
            &found(&[]),
            Some(&look),
            100_000,
            &mut acts,
        );
        let watch = sub.joined.as_ref().unwrap().watch;
        let took = told(&acts).map(|(from, ..)| from[0]);
        (took, sub.doubt.map(|d| (d.weak, d.newcomer)), watch)
    };
    let own = |n| [pair_from("Pulpit", n)];
    let eight = Some(Some(8));
    let waited: With = |s| {
        known_by(s, 9);
        s.heard_ms = Some(50_000);
        s.newcomer = Some((host(8), 65_000, 99_900));
    };
    assert_eq!(ask(&own(8), nothing), (eight, None, false), "announced");
    assert_eq!(ask(&own(1), nothing), (eight, Some((false, false)), true));
    assert_eq!(
        ask(&[], nothing),
        (eight, Some((true, false)), true),
        "nothing announced"
    );
    assert_eq!(
        ask(&[], |s| (s.follow, s.ever) = (Some(Follow::Address), false)),
        (eight, None, false),
        "by its address"
    );
    assert_eq!(
        ask(&own(1), |s| {
            known_by(s, 9);
            s.heard_ms = Some(50_000)
        })
        .0,
        None,
        "in the place of another, not yet"
    );
    assert_eq!(
        ask(&own(1), waited),
        (eight, Some((true, true)), true),
        "but once it has waited"
    );
    let disputed: With = |s| {
        s.unit = Some(Unit {
            disputed: true,
            refused: false,
            ..Unit::default()
        });
        s.newcomer = Some((host(8), 65_000, 99_900));
    };
    assert_eq!(ask(&own(1), disputed), (eight, Some((true, true)), true));
    assert_eq!(
        ask(&own(1), |s| known_by(s, 8)),
        (eight, None, true),
        "the one known: only looked beside"
    );
    // The second path alone, by nothing but its name there.
    let alone = |n: u8, heard: u8| {
        let mut sub = playing_from([None, Some(109)]);
        sub.state.fine = Fine::Found;
        let j = sub.joined.as_mut().unwrap();
        (j.listening, j.from) = (true, [None; 2]);
        let mut acts = Vec::new();
        let look = window(1, &[], &[(heard, 8)]);
        settle(
            &mut sub,
            &own(n),
            &found(&[]),
            Some(&look),
            100_000,
            &mut acts,
        );
        (
            told(&acts).map(|(from, ..)| from),
            sub.doubt.map(|d| (d.weak, d.newcomer)),
        )
    };
    assert_eq!(alone(8, 8), (Some([None, Some(8)]), None));
    assert_eq!(alone(1, 8), (Some([None, Some(8)]), Some((false, false))));
    // A pair that was silent and is heard again, on both paths or on the first alone, goes on.
    for two in [&[(109, 9)][..], &[]] {
        let mut sub = playing_from([Some(9), Some(109)]);
        sub.known = [Some((at(GROUP), host(9))), Some((at(SECOND), host(109)))];
        sub.state.fine = Fine::Missing;
        sub.joined.as_mut().unwrap().last_packet_ms = Some(50_000);
        let mut acts = Vec::new();
        settle(
            &mut sub,
            &own(9),
            &found(&[]),
            Some(&window(1, &[(9, 9)], two)),
            100_000,
            &mut acts,
        );
        assert_eq!(told(&acts), None, "{two:?}");
    }
}

/// Rule 21: who has been heard alone while nobody plays, since when: another starts anew, and a gap
/// of 2 s ends it.
#[test]
fn how_long_a_newcomer_has_been_heard() {
    let ask = |last_ms: u64, heard: &[(u8, u8)]| {
        let mut sub = playing_from([None, None]);
        sub.state.fine = Fine::Found;
        sub.joined.as_mut().unwrap().listening = true;
        known_by(&mut sub, 9);
        sub.heard_ms = Some(50_000);
        sub.newcomer = Some((host(8), 90_000, last_ms));
        let own = [pair_from("Pulpit", 1)];
        settle(
            &mut sub,
            &own,
            &found(&[]),
            Some(&window(1, heard, &[])),
            100_000,
            &mut Vec::new(),
        );
        sub.newcomer
    };
    let since = |n, since_ms, last_ms| Some((host(n), since_ms, last_ms));
    assert_eq!(ask(99_900, &[(8, 8)]), since(8, 90_000, 100_000));
    assert_eq!(ask(99_900, &[(7, 7)]), since(7, 100_000, 100_000));
    assert_eq!(ask(98_000, &[]), since(8, 90_000, 98_000));
    assert_eq!(ask(97_999, &[]), None);
    assert_eq!(
        ask(98_000, &[(7, 7), (6, 6)]),
        since(8, 90_000, 98_000),
        "not alone"
    );
}

/// Rule 14: which path is down is known on through a session joined over the one that runs, and is
/// learned anew by any other.
#[test]
fn a_session_joined_over_the_running_one_keeps_which_path_is_down() {
    for (ssrc, down) in [(9, true), (7, false)] {
        let mut sub = playing_from([None, Some(109)]);
        (sub.path_down, sub.state.flags.first_path_down) = (Some((0, 50_000)), true);
        let own = [pair_from("Pulpit", 9)];
        let look = window(1, &[(9, 9)], &[(109, ssrc)]);
        settle(
            &mut sub,
            &own,
            &found(&[]),
            Some(&look),
            100_000,
            &mut Vec::new(),
        );
        assert_eq!(sub.path_down.is_some(), down);
        assert_eq!(sub.state.flags.first_path_down, down);
    }
}

/// Rule 21: a moved sender is named once it was heard for a while; every other reason at once, and
/// each once.
#[test]
fn when_the_reason_of_a_silence_is_said() {
    let mut sub = playing_from([Some(1), None]);
    let mut say = |ms: u64, who: Who, before: bool| {
        sub.now_ms = ms;
        sub.lines.clear();
        sub.say_who(who, before, at(GROUP));
        (sub.state.stranger.clone(), sub.lines.len())
    };
    let moved = |n: u8| Who::Moved(host(n));
    assert_eq!(say(1_000, moved(7), false), (None, 0));
    assert_eq!(say(999 + MOVED_SAID_MS, moved(7), false), (None, 0));
    let seven = Some(Stranger::Moved(host(7)));
    assert_eq!(
        say(1_000 + MOVED_SAID_MS, moved(7), false),
        (seven.clone(), 1)
    );
    assert_eq!(say(9_000, moved(7), false), (seven, 0));
    assert_eq!(
        say(9_100, moved(8), false),
        (None, 0),
        "another one's time begins"
    );
    assert_eq!(
        say(9_200, Who::Left(host(1)), false),
        (Some(Stranger::Left(host(1))), 1)
    );
    let vox = || Who::Anothers("Vox".into());
    assert_eq!(
        say(9_300, vox(), false),
        (Some(Stranger::Contested("Vox".into())), 1)
    );
    assert_eq!(
        say(9_400, vox(), true),
        (Some(Stranger::Before("Vox".into())), 1)
    );
    assert_eq!(say(9_500, Who::Nobody, false), (None, 0));
}

/// Rule 24: its device plays from another address: the old one is left, unless DNS-SD finds it there
/// still, or it is another device. And a unit is written once, when it changed.
#[test]
fn what_a_new_address_of_its_unit_leaves() {
    let unit = |device: Option<&str>, from: u8| Unit {
        device: device.map(str::to_string),
        from: Some(host(from)),
        ..Unit::default()
    };
    let ask = |was: Unit, is: Unit, device_at: &[u8]| {
        let mut sub = playing_from([Some(1), None]);
        sub.unit = Some(was);
        sub.device_at = device_at.iter().map(|n| host(*n)).collect();
        let mut acts = Vec::new();
        remember_unit(&mut sub, is.clone(), &mut acts);
        assert_eq!(sub.unit, Some(is.clone()));
        let written = acts.len();
        remember_unit(&mut sub, is, &mut acts);
        assert_eq!(acts.len(), written, "it is not written again");
        (sub.has_left(host(1)), written)
    };
    let aa = |from| unit(Some("aa"), from);
    assert_eq!(ask(aa(1), aa(7), &[7]), (true, 1));
    assert_eq!(ask(aa(1), aa(7), &[1, 7]), (false, 1), "it is there still");
    assert_eq!(
        ask(aa(1), unit(Some("bb"), 7), &[]),
        (false, 1),
        "another device"
    );
    assert_eq!(
        ask(unit(None, 1), unit(None, 7), &[]),
        (false, 1),
        "nothing tells the device"
    );
    assert_eq!(ask(aa(1), aa(1), &[]), (false, 0));
    // With no description to keep it with, it is written when there is one.
    let mut sub = playing_from([Some(1), None]);
    let sdp = sub.stored_sdp.take();
    let mut acts = Vec::new();
    remember_unit(&mut sub, aa(1), &mut acts);
    assert!(acts.is_empty() && sub.unwritten);
    sub.stored_sdp = sdp;
    remember_unit(&mut sub, aa(1), &mut acts);
    assert!(acts.len() == 1 && !sub.unwritten);
}

/// Rules 19 and 21: where its name is announced is shown while it stays, silent, at an address of its
/// own; and alert 33 only of what plays from the address its unit had.
#[test]
fn what_is_shown_of_where_it_is_announced_and_found() {
    let show = |announced_at: &str, with: &dyn Fn(&mut Sub)| {
        let (mut r, _) = Resolver::new(&[], true, 0);
        let mut sub = playing_from([Some(1), None]);
        with(&mut sub);
        r.subs.insert(1, sub);
        r.sources = vec![announced(of("Pulpit", 4, announced_at), 1)];
        r.finish(100_000, Vec::new());
        let state = r.state(1).unwrap();
        (state.announced_at.is_some(), state.elsewhere)
    };
    let there = "239.10.0.2";
    let missing = |s: &mut Sub| s.state.fine = Fine::Missing;
    let by = |follow, ever| {
        move |s: &mut Sub| {
            (s.follow, s.ever, s.state.fine) = (Some(follow), ever, Fine::Missing);
        }
    };
    assert_eq!(
        show(there, &missing),
        (false, None),
        "its name is followed there"
    );
    assert!(show(there, &by(Follow::Sdp, false)).0);
    assert!(!show(GROUP, &by(Follow::Sdp, false)).0, "it is there");
    assert!(!show(there, &by(Follow::Address, false)).0);
    assert!(
        show(there, &|s| {
            missing(s);
            s.set[0] = true
        })
        .0
    );
    assert!(!show(there, &|s| s.set[0] = true).0, "while it plays");
    let found = Some((host(1), host(7)));
    let elsewhere = |s: &mut Sub| {
        known_by(s, 1);
        s.elsewhere = Some(host(7));
    };
    assert_eq!(show(GROUP, &elsewhere).1, found);
    assert_eq!(
        show(GROUP, &|s| {
            elsewhere(s);
            missing(s)
        })
        .1,
        None
    );
    assert_eq!(
        show(GROUP, &|s| {
            elsewhere(s);
            s.unit.as_mut().unwrap().from = Some(host(2))
        })
        .1,
        None
    );
}

/// Rules 20 and 22: what was learned of a sender is of that sender: a session made again with it
/// keeps it, and another one starts from nothing.
#[test]
fn what_was_learned_of_a_sender_goes_with_it() {
    let own = [pair_from("Pulpit", 8)];
    for (heard, kept) in [(&[(9, 9)][..], true), (&[(9, 9), (8, 8)], false)] {
        let mut sub = playing_from([Some(9), None]);
        sub.known[0] = Some((at(GROUP), host(9)));
        sub.confirmed[0] = Some((host(9), (host(1), 1)));
        let mut acts = Vec::new();
        if kept {
            sub.restart(&mut acts, 100_000, false);
            settle(&mut sub, &own, &found(&[]), None, 100_000, &mut acts);
        } else {
            settle(
                &mut sub,
                &own,
                &found(&[]),
                Some(&window(1, heard, &[])),
                100_000,
                &mut acts,
            );
        }
        let from = told(&acts).unwrap().0[0];
        assert_eq!(from, Some(if kept { 9 } else { 8 }));
        assert_eq!(sub.confirmed[0].is_some(), kept);
    }
    // A session joined again while nothing is received confirms nothing.
    let mut sub = playing_from([Some(9), None]);
    sub.known[0] = Some((at(GROUP), host(9)));
    sub.confirmed[0] = Some((host(9), (host(1), 1)));
    sub.state.fine = Fine::Found;
    let mut acts = Vec::new();
    sub.restart(&mut acts, 100_000, false);
    settle(&mut sub, &own, &found(&[]), None, 100_000, &mut acts);
    assert_eq!(sub.confirmed[0], None);
    // The sessions it may be announced under.
    let own = [announced(of("Pulpit", 1, GROUP), 1)];
    for (before, under) in [
        (9, vec![(host(3), 3), (host(1), 1)]),
        (8, vec![(host(1), 1)]),
    ] {
        let mut sub = playing_from([Some(9), None]);
        (sub.under_of, sub.under) = (Some(host(before)), vec![(host(3), 3)]);
        sub.heard_playing(&own, &playing());
        assert_eq!(sub.under, under);
    }
}

/// The address its unit is known by confirms a sender on the first path alone; and a new sender
/// there takes along whom it knew on the second.
#[test]
fn what_its_units_address_says_of_each_path() {
    use PathState::{Active, Silent};
    let by_unit = |sub: &mut Sub, n: u8| {
        known_by(sub, n);
        (sub.known, sub.certain) = ([None; 2], [false; 2]);
    };
    let mut sub = playing_from([Some(9), None]);
    by_unit(&mut sub, 9);
    sub.heard_playing(&[], &playing());
    assert_eq!(learned(&sub, 0), (Some(9), true, None));
    let mut sub = playing_from([None, Some(109)]);
    by_unit(&mut sub, 109);
    sub.heard_playing(&[], &both_paths([Silent, Active]));
    assert_eq!(learned(&sub, 1), (None, false, None));
    for (first, second) in [(8, None), (9, Some(109))] {
        let mut sub = playing_from([Some(9), Some(109)]);
        sub.known = [
            Some((at(GROUP), host(first))),
            Some((at(SECOND), host(109))),
        ];
        sub.heard_playing(&[pair_from("Pulpit", 9)], &both_paths([Active, Silent]));
        assert_eq!(learned(&sub, 0).0, Some(9));
        assert_eq!(sub.known[1].map(|(_, a)| a), second.map(host));
    }
}

/// Rule 22: whom a person accepted plays again: whatever was said of another is over at once, also
/// while another name shares the address.
#[test]
fn whom_a_person_accepted_is_never_said_to_be_another() {
    for (by, from, fine, over) in [
        (By::Person, 9, Fine::Receiving, true),
        (By::Announcement, 9, Fine::Receiving, false),
        (By::Person, 8, Fine::Receiving, false),
        (By::Person, 9, Fine::Found, false),
    ] {
        let mut sub = playing_from([Some(9), None]);
        known_by(&mut sub, from);
        sub.unit.as_mut().unwrap().by = Some(by);
        (sub.state.fine, sub.state.shared) = (fine, Some("Vox".into()));
        sub.state.flags.unit_replaced = true;
        sub.state.replaced = Some("another".into());
        let sources = [announced(of("Vox", 3, GROUP), 1)];
        weigh_unit(&mut sub, &sources, &found(&[]), 100_000, &mut Vec::new());
        assert_eq!(
            !sub.state.flags.unit_replaced, over,
            "{by:?} {from} {fine:?}"
        );
    }
    // Nor one on the second path alone, by the first path's address.
    let mut sub = playing_from([None, Some(109)]);
    sub.unit = Some(Unit {
        by: Some(By::Person),
        session: Some((host(9), 9)),
        ..Unit::default()
    });
    (sub.state.flags.unit_replaced, sub.state.shared) = (true, Some("Vox".into()));
    weigh_unit(
        &mut sub,
        &[pair_from("Vox", 3)],
        &found(&[]),
        100_000,
        &mut Vec::new(),
    );
    assert!(sub.state.flags.unit_replaced);
}

/// Rule 21: for one played by its address, which name is announced for who sends is said when it
/// changes, unless it is its own; and after a while that nothing can be checked.
#[test]
fn which_name_plays_at_an_address_is_said_when_it_changes() {
    let mut sub = playing_from([Some(9), None]);
    (sub.follow, sub.ever) = (Some(Follow::Address), false);
    let mut weigh = |ms: u64, sources: &[Source]| {
        sub.lines.clear();
        weigh_unit(&mut sub, sources, &found(&[]), ms, &mut Vec::new());
        Line::joined(std::mem::take(&mut sub.lines)).to_string()
    };
    let vox = || announced(of("Vox", 9, GROUP), 1);
    let line = "played by its address: Vox is announced there";
    assert_eq!(
        weigh(0, &[announced(of("Drums", 3, GROUP), 1)]),
        "",
        "another sender's"
    );
    assert_eq!(
        weigh(0, &[announced(of("Drums", 9, "239.10.0.2"), 1)]),
        "",
        "another stream of it"
    );
    assert_eq!(weigh(0, &[vox()]), line);
    assert_eq!(weigh(0, &[vox()]), "");
    assert_eq!(weigh(0, &[]), "", "nothing announced changes nothing");
    assert_eq!(
        weigh(0, &[announced(of("Pulpit", 9, GROUP), 1)]),
        "",
        "its own name"
    );
    assert_eq!(weigh(0, &[vox()]), line);
    assert_eq!(weigh(UNANNOUNCED_MS - 1, &[vox()]), "");
    let unchecked = "played by its address alone: which device sends there cannot be checked";
    assert_eq!(weigh(UNANNOUNCED_MS, &[vox()]), unchecked);
    assert_eq!(weigh(UNANNOUNCED_MS + 1, &[vox()]), "");
}

/// Rule 22: a sender that nothing confirms, and what speaks for it: its description's origin; and of
/// two announcements that do not give it, the one followed is its session's.
#[test]
fn what_speaks_for_a_sender_that_is_not_announced() {
    for (origin, source, said) in [
        (1, None, true),
        (9, None, false),
        (1, Some(9), false),
        (1, Some(8), true),
    ] {
        let mut sub = playing_from([Some(9), None]);
        let stored = sub.stored.as_mut().unwrap();
        (stored.origin, stored.source) = (host(origin), source.map(host));
        weigh_unit(&mut sub, &[], &found(&[]), 100_000, &mut Vec::new());
        assert_eq!(sub.state.flags.unit_replaced, said, "{origin} {source:?}");
    }
    let two = [
        announced(of("Pulpit", 1, GROUP), 1),
        announced(of("Pulpit", 4, GROUP), 2),
    ];
    for (key, session) in [("sap 192.0.2.4 4", 4), ("sap 192.0.2.1 1", 1)] {
        let mut sub = playing_from([Some(9), None]);
        (sub.known[0], sub.certain[0]) = (Some((at(GROUP), host(9))), true);
        sub.joined.as_mut().unwrap().key = Some(key.into());
        weigh_unit(&mut sub, &two, &found(&[]), 100_000, &mut Vec::new());
        assert_eq!(
            sub.unit.unwrap().session,
            Some((host(session), session.into()))
        );
    }
}

/// Rule 22: a unit that plays unannounced keeps what was known of it, and learns its device.
#[test]
fn what_an_unannounced_unit_keeps() {
    let mut sub = playing_from([Some(9), None]);
    known_by(&mut sub, 9);
    weigh_unit(
        &mut sub,
        &[],
        &found(&[(9, "aa")]),
        100_000,
        &mut Vec::new(),
    );
    let unit = sub.unit.unwrap();
    assert_eq!(unit.device.as_deref(), Some("aa"));
    assert_eq!(unit.session, Some((host(9), 9)));
    assert_eq!(unit.last.map(|l| l.from.0), Some(host(9)));
}

/// Rule 22: an announcement that does not give the sender is of its unit only from its own announcer.
#[test]
fn which_session_a_known_device_is_kept_with() {
    for (origin, id, kept) in [(1, 1, 8), (8, 12, 12)] {
        let mut sub = playing_from([Some(9), None]);
        known_by(&mut sub, 8);
        sub.unit.as_mut().unwrap().device = Some("aa".into());
        (sub.known[0], sub.certain[0]) = (Some((at(GROUP), host(9))), true);
        let mut own = of("Pulpit", origin, GROUP);
        own.session_id = id;
        let own = announced(own, 1);
        sub.joined.as_mut().unwrap().key = Some(own.key.clone());
        weigh_unit(
            &mut sub,
            &[own],
            &found(&[(9, "aa")]),
            100_000,
            &mut Vec::new(),
        );
        assert!(!sub.state.flags.unit_replaced);
        assert_eq!(sub.unit.unwrap().session, Some((host(8), kept)));
    }
}

/// Rule 24: what DNS-SD finds is looked at at the next tick when it has changed, and once.
#[test]
fn a_change_of_the_devices_is_looked_at_once() {
    let (mut r, _) = Resolver::new(&[], true, 0);
    r.set_devices(found(&[(1, "aa")]));
    r.set_devices(found(&[(1, "aa")]));
    assert!(r.devices_new, "until it was looked at");
    r.tick(100);
    assert!(!r.devices_new);
    r.set_devices(found(&[(1, "aa")]));
    assert!(!r.devices_new, "the same again");
    r.set_devices(found(&[(7, "aa")]));
    assert!(r.devices_new);
}

/// A lost path whose sender has a new address is joined with that one, heard with the packets of the
/// path that plays, and its description says so (it is what NMOS shows as active); but not where a
/// controller set the old one as its filter.
#[test]
fn a_lost_first_path_goes_over_to_its_senders_new_address_unless_a_controller_set_the_old() {
    let filtered = |n: u8| StreamInfo {
        source: Some(host(n)),
        ..of("Pulpit", n, GROUP)
    };
    let mut own = announced(filtered(5), 1);
    Arc::make_mut(&mut own.says).second = Some(of("Pulpit", 5, SECOND));
    for set in [false, true] {
        let mut sub = playing_from([None, Some(109)]);
        sub.confirmed[1] = Some((host(109), (host(5), 5)));
        sub.filter_set[0] = set;
        sub.joined.as_mut().unwrap().stream = filtered(1);
        let mut acts = Vec::new();
        let look = window(1, &[(5, 9)], &[(109, 9)]);
        settle(
            &mut sub,
            &[own.clone()],
            &found(&[]),
            Some(&look),
            100_000,
            &mut acts,
        );
        let goes = (!set).then_some(([Some(5), Some(109)], false, true));
        assert_eq!(told(&acts), goes, "set {set}");
        let shown = sub.joined.as_ref().unwrap().stream.source;
        assert_eq!(shown, Some(host(if set { 1 } else { 5 })), "set {set}");
        // What the runner joins says the same.
        let joined = joins(&acts).last().map(|s| s.source);
        assert_eq!(joined, (!set).then_some(shown));
    }
}

/// Rule 20: an address that another name has only where the stream had moved to is left for the one
/// its description says, if that is its own.
#[test]
fn a_stream_whose_new_address_is_taken_goes_back_to_its_own() {
    let mut sim = super::sim(&[super::sub(1, "Pulpit", Some(&of("Pulpit", 1, GROUP)))]);
    sim.found(&of("Pulpit", 1, GROUP), 1);
    sim.report(1, playing());
    sim.found(&of("Pulpit", 2, "239.10.0.2"), 2);
    let acts = sim.at(3_000);
    assert_eq!(
        joins(&acts).last().map(|s| s.origin),
        Some(host(2)),
        "it moved"
    );
    let mut renamed = of("Vox", 2, "239.10.0.2");
    renamed.session_version = 2;
    let acts = sim.found(&renamed, 2);
    assert_eq!(joins(&acts).last().map(|s| s.origin), Some(host(1)), "back");
    let gone = |a: &Action| matches!(a, Action::Say { line, .. } if line.contains("is gone"));
    assert!(!acts.iter().any(gone), "nothing is gone: {acts:?}");
    assert_eq!(sim.r.state(1).unwrap().taken, None);
}

/// Rule 20: a person is asked only where the announcement of its name gives whom it played last.
#[test]
fn a_person_is_asked_where_the_name_gives_who_played() {
    let own = Source {
        over: Some("Vox".into()),
        ..announced(of("Pulpit", 1, GROUP), 1)
    };
    for (last, again) in [(None, true), (Some(1), true), (Some(9), false)] {
        let mut sub = playing_from([None, None]);
        (sub.state.fine, sub.last_from) = (Fine::Missing, last.map(host));
        evaluate(
            &mut sub,
            std::slice::from_ref(&own),
            true,
            100_000,
            &mut Vec::new(),
        );
        assert_eq!(sub.state.taken.as_deref(), Some("Vox"));
        assert!(sub.state.untold);
        assert_eq!(sub.state.again, again, "{last:?}");
    }
}

/// Rule 21: one that goes by its address for good is still described by what is announced there; one
/// that goes by its SDP until its own is announced is not.
#[test]
fn what_is_announced_at_an_address_describes_it() {
    let stored = of("Pulpit", 1, GROUP);
    let wide = StreamInfo {
        channels: 4,
        ..of("Pulpit", 7, GROUP)
    };
    let there = StreamInfo {
        destination: "239.10.0.2".parse().unwrap(),
        ..wide.clone()
    };
    let mut patch = super::sub(1, "Pulpit", Some(&stored));
    patch.follow = Some(Follow::Address);
    let mut sim = super::sim(&[patch]);
    assert!(joins(&sim.found(&there, 8)).is_empty(), "it is not moved");
    assert_eq!(joins(&sim.found(&wide, 7)), vec![&wide]);
}

/// Rule 19: the filter a controller set stands however long nothing comes.
#[test]
fn a_filter_that_was_set_stands_through_a_silence() {
    let filtered = |n: u8, version: u64| StreamInfo {
        source: Some(host(n)),
        session_version: version,
        ..of("Pulpit", 1, GROUP)
    };
    let patch = super::sub(1, "Pulpit", Some(&filtered(21, 1)));
    for (set, source) in [(true, 21), (false, 5)] {
        let mut sim = super::sim(&[]);
        match set {
            true => sim.call(|r, now| r.upsert_set(now, &patch)),
            false => sim.upsert(&patch),
        };
        sim.at(5_000);
        assert_eq!(sim.fine(1), Fine::Missing);
        sim.found(&filtered(5, 2), 1);
        assert_eq!(sim.r.joined(1).unwrap().0.source, Some(host(source)));
    }
}

/// Which announcements have had its name is known as long as they are held.
#[test]
fn announcements_that_are_gone_are_forgotten() {
    let mut sub = playing_from([Some(1), None]);
    sub.named = vec!["sap 192.0.2.8 8".into(), "sap 192.0.2.3 3".into()];
    let behind = Source {
        behind: vec![announced(of("Vox", 3, GROUP), 1)],
        ..announced(of("Pulpit", 1, GROUP), 2)
    };
    sub.learn_aliases(&[behind]);
    assert_eq!(sub.named, ["sap 192.0.2.3 3", "sap 192.0.2.1 1"]);
}

/// Rule 21: joined again, a first path whose sender another name gives too is not gone on with; a
/// known one's place is no newcomer's once its name was announced anew; and a session that takes the
/// place of what was silent is still the join it was.
#[test]
fn what_else_a_session_is_told_by() {
    let mut sub = playing_from([Some(9), None]);
    let both = [
        announced(of("Pulpit", 1, GROUP), 1),
        announced(of("Vox", 9, GROUP), 1),
    ];
    let mut acts = Vec::new();
    sub.restart(&mut acts, 100_000, false);
    settle(&mut sub, &both, &found(&[]), None, 100_000, &mut acts);
    assert_eq!(told(&acts), Some(([None; 2], true, false)));

    for (fine, at_ms) in [(Fine::Found, 98_000), (Fine::Receiving, 100_000)] {
        let mut sub = playing_from([Some(9), None]);
        known_by(&mut sub, 9);
        sub.heard_ms = None;
        sub.state.fine = fine;
        let j = sub.joined.as_mut().unwrap();
        (j.at_ms, j.listening) = (98_000, fine == Fine::Found);
        let own = [pair_from("Pulpit", if fine == Fine::Found { 1 } else { 8 })];
        let mut acts = Vec::new();
        settle(
            &mut sub,
            &own,
            &found(&[]),
            Some(&window(1, &[(8, 8)], &[])),
            100_000,
            &mut acts,
        );
        assert_eq!(told(&acts).unwrap().0[0], Some(8), "{fine:?}");
        assert_eq!(sub.joined.as_ref().unwrap().at_ms, at_ms, "{fine:?}");
        let doubt = (fine == Fine::Found).then_some((false, false));
        assert_eq!(sub.doubt.map(|d| (d.weak, d.newcomer)), doubt, "{fine:?}");
    }
}

/// Rule 21: one taken while nothing was announced: its name announced there makes it its own; only
/// elsewhere, it goes there.
#[test]
fn a_guess_is_settled_by_the_first_announcement() {
    let weak = |newcomer| Doubt {
        since_ms: 500,
        weak: true,
        newcomer,
    };
    let here = || announced(of("Pulpit", 1, GROUP), 1);
    let there = || announced(of("Pulpit", 4, "239.10.0.2"), 1);
    #[rustfmt::skip]
    let cases = [
        (vec![here()], false, Some(false), Some(9)),
        (vec![here(), there()], false, Some(false), Some(9)),
        (vec![there()], false, None, None),
        // In the place of the one known, its old announcement says nothing.
        (vec![here()], true, Some(true), Some(9)),
        (vec![], false, Some(true), Some(9)),
    ];
    for (sources, newcomer, then, plays) in cases {
        let mut sub = playing_from([Some(9), None]);
        sub.doubt = Some(weak(newcomer));
        evaluate(&mut sub, &sources, true, 100_000, &mut Vec::new());
        assert_eq!(
            sub.doubt.map(|d| d.weak),
            then,
            "{}",
            names(&sources.iter().collect::<Vec<_>>()).join(", ")
        );
        assert_eq!(sub.joined.and_then(|j| j.from[0]), plays.map(host));
    }
}

/// Rule 14: a stored second path gives its address, the first's description the rest.
#[test]
fn what_a_stored_second_path_gives() {
    let mut sub = playing_from([Some(9), Some(109)]);
    let second = sub.second.as_mut().unwrap();
    (second.port, second.ttl, second.source) = (6_000, 5, Some(host(7)));
    let first = StreamInfo {
        channels: 6,
        source: Some(host(1)),
        ..of("Pulpit", 1, GROUP)
    };
    let two = StreamInfo {
        destination: SECOND.parse().unwrap(),
        port: 6_000,
        ttl: 5,
        source: Some(host(7)),
        ..first.clone()
    };
    assert_eq!(sub.leg_two(&first, None), Some(two));
}

/// What is forgotten, and kept in the patch, when it can't be told who sends, and when a person
/// changes over to where its device is.
#[test]
fn what_a_dispute_and_a_change_over_leave_of_the_unit() {
    let last = Last {
        at: at(GROUP),
        from: (host(9), None),
        paired: false,
    };
    let known = || {
        let mut sub = playing_from([Some(9), None]);
        known_by(&mut sub, 9);
        let unit = sub.unit.as_mut().unwrap();
        (unit.last, unit.device) = (Some(last), Some("aa".into()));
        sub.vouched = true;
        sub
    };
    let mut sub = known();
    let mut acts = Vec::new();
    sub.dispute(&mut acts);
    let unit = sub.unit.clone().unwrap();
    assert!(unit.disputed && unit.last.is_none() && unit.device.is_some());
    assert!(sub.known == [None; 2] && !sub.vouched);
    assert!(
        matches!(&acts[..], [Action::Remember { identity: Some(i), .. }] if Unit::parse(i) == Some(unit))
    );

    let (mut r, _) = Resolver::new(&[], true, 0);
    let mut sub = known();
    sub.state.elsewhere = Some((host(9), host(7)));
    r.subs.insert(1, sub);
    r.change_over(100_000, 1).unwrap();
    let unit = r.subs[&1].unit.clone().unwrap();
    assert_eq!(
        (unit.from, unit.last, unit.by),
        (Some(host(7)), None, Some(By::Person))
    );
    assert!(r.change_over(100_000, 2).is_none());
}

/// Rule 16: past what it may hold a new announcement is turned away, said once; and what is held is
/// asked by name and by description.
#[test]
fn what_is_held_and_asked_for() {
    let mut sim = super::sim(&[]);
    sim.r.set_most(2);
    let all: Vec<StreamInfo> = (1..=4).map(|n| of(&format!("S {n}"), n, GROUP)).collect();
    let said: Vec<usize> = (all.iter())
        .map(|s| sim.found(s, s.origin.octets()[3]).len())
        .collect();
    assert_eq!(said, [0, 0, 1, 0]);
    let held = |name: &str| sim.r.is_announced(name);
    assert_eq!([held("S 1"), held("S 2"), held("S 3")], [true, true, false]);
    let as_given = |name: &str, s: &StreamInfo| sim.r.is_announced_as(name, &s.to_sdp());
    assert!(as_given("S 1", &all[0]));
    assert!(!as_given("S 1", &all[1]) && !as_given("S 3", &all[2]));
    let moved = StreamInfo {
        destination: "239.10.0.9".parse().unwrap(),
        ..all[0].clone()
    };
    assert!(as_given("S 1", &moved), "its session, at another address");
    let another = StreamInfo {
        session_id: 77,
        ..moved.clone()
    };
    assert!(!as_given("S 1", &another));
}

/// Rule 24: DNS-SD finds the device at its new address after that was announced: it is followed at the
/// next tick, whatever else happens, and only then.
#[test]
fn a_device_found_after_its_announcement_is_followed_at_the_next_tick() {
    let filtered = |n: u8| StreamInfo {
        source: Some(host(n)),
        session_id: 1,
        ..of("Pulpit", n, GROUP)
    };
    let (mut r, _) = Resolver::new(&[], true, 0);
    let mut sub = playing_from([Some(1), None]);
    known_by(&mut sub, 1);
    sub.unit.as_mut().unwrap().device = Some("aa".into());
    (sub.stored, sub.stored_sdp) = (Some(filtered(1)), Some(filtered(1).to_sdp()));
    sub.joined.as_mut().unwrap().stream = filtered(1);
    r.subs.insert(1, sub);
    r.set_devices(found(&[(1, "aa")]));
    for n in [1, 7] {
        let sighting = Sighting {
            keywords: None,
            stream: filtered(n),
            key: key(n, 1),
            heard_from: None,
            second: None,
            addresses: Vec::new(),
        };
        let acts = r.found(100_000, sighting);
        assert!(joins(&acts).is_empty(), "{acts:?}");
    }
    assert!(joins(&r.tick(100_100)).is_empty());
    r.set_devices(found(&[(7, "aa")]));
    let acts = r.tick(100_200);
    assert_eq!(joins(&acts).last().and_then(|s| s.source), Some(host(7)));
}

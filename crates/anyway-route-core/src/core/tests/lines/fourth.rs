// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

//! What the second look at beta.8 found (2026-12-26), each by the steps that showed it.

use super::found::{dante, doc_of, with_device};
use super::*;
use crate::core::lines::CARRY_HERE;
use crate::dante::peers::{PeerEvent, Presence};
use crate::unit::Unit as Known;

/// The source is picked as the page does it: by its name, origin and session.
fn pick(r: &mut Rig, uid: Id, channel: u16, unit: usize) {
    let u = r.units[unit].clone();
    let s =
        r.c.line_source(&u.name, channel, Some(host(u.host)), u.session);
    let (now, s) = (r.now, s.unwrap());
    r.c.route_line(now, now, uid, channel, Some(s)).unwrap();
    r.take();
}

/// What the first line's two channels carry.
fn on(r: &Rig) -> Vec<Option<(usize, u16)>> {
    let line = r.open.keys().next();
    let mut on = line.map_or(Vec::new(), |id| r.audio(*id));
    on.resize(2, None);
    on
}

/// The button, as the page sends it: what the engine says that the channel has.
fn press(r: &mut Rig, uid: Id, channel: u16) {
    let d = doc_of(r);
    let route = d.line(uid).unwrap().route(channel).unwrap();
    let its = crate::dante::document::session_of(route.sdp.as_deref()).unwrap();
    let s =
        r.c.line_source(&route.stream, route.from, Some(its.0), its.1);
    let (now, s) = (r.now, s.unwrap());
    r.c.route_line(now, now, uid, channel, Some(s)).unwrap();
    r.take();
}

/// The one picked is behind a gateway and its namesake was there all the time: nothing was written of
/// where the one picked sends from, and after a power cut the namesake was on the line for good.
#[test]
fn a_device_picked_behind_a_gateway_is_the_one_after_a_power_cut() {
    for later in [false, true] {
        for (first, wait) in [(0, 0), (1, 0), (0, 10_000), (1, 10_000)] {
            for before in [0, 10_000] {
                let behind = Unit {
                    by: Some(77),
                    ..Unit::new("Mic", 2)
                };
                let mut r = with_device("fourth-gateway", &[behind]);
                if !later {
                    r.come(Unit::new("Mic", 1));
                }
                let uid = r.add(9);
                pick(&mut r, uid, 1, 0);
                let known = r.kept().unwrap().known_of("Mic").0;
                let known = known.as_deref().and_then(Known::parse).unwrap();
                assert_eq!(known.from, Some(host(2)), "written at once");
                assert_eq!(known.session, Some((host(2), 2)));
                assert_eq!(known.last.unwrap().at, (group(2), 5004));
                r.run(before);
                if later {
                    r.come(Unit::new("Mic", 1));
                    r.run(before);
                }
                for cut in 1..=2 {
                    r.quiet = true;
                    r.restart_as_killed();
                    let keys = [r.units[0].key(), r.units[1].key()];
                    keys.iter().for_each(|k| r.withdraw(k));
                    r.announce(first);
                    r.run(wait);
                    r.announce(1 - first);
                    r.quiet = false;
                    r.run(120_000);
                    let tag =
                        format!("later {later}, first {first} by {wait}, {before}, cut {cut}");
                    assert_eq!(on(&r)[0], Some((0, 1)), "{tag}");
                }
            }
        }
    }
}

/// A device behind a gateway has another address. The button that accepts it did nothing, and the line
/// stayed silent.
#[test]
fn a_moved_device_behind_a_gateway_plays_after_one_press() {
    for namesake in [false, true] {
        for stereo in [false, true] {
            let behind = Unit {
                by: Some(77),
                ..Unit::new("Mic", 2)
            };
            let mut r = Rig::new("fourth-moved", &[behind]);
            if namesake {
                r.come(Unit::new("Mic", 1));
            }
            let uid = r.add(9);
            pick(&mut r, uid, 1, 0);
            if stereo {
                pick(&mut r, uid, 2, 0);
            }
            r.run(10_000);
            let key = r.units[0].key();
            r.withdraw(&key);
            let u = &mut r.units[0];
            (u.session, u.group, u.host) = (77, 50, 51);
            r.announce(0);
            r.run(60_000);
            let tag = format!("namesake {namesake}, stereo {stereo}");
            let offered = r.c.lines().unwrap().lines[0].acceptable[0];
            let (state, why) = r.channel(uid, 1);
            println!("{tag}: {offered} {state:?} {why:?} {:?}", on(&r));
            if offered {
                assert!(!namesake, "{tag}: which of the two is meant?");
                press(&mut r, uid, 1);
            } else if state != SourceState::Sent {
                // Two are announced: the person says which.
                let why = why.unwrap();
                assert!(why.ends_with("route the right one to the channel"), "{why}");
                assert!(
                    why.contains("239.10.0.1") && why.contains("239.10.0.50"),
                    "{why}"
                );
                pick(&mut r, uid, 1, 0);
            }
            r.run(20_000);
            assert_eq!(on(&r)[0], Some((0, 1)), "{tag}");
            if stereo {
                assert_eq!(on(&r)[1], Some((0, 2)), "{tag}");
            }
            r.restart_as_killed();
            r.run(60_000);
            assert_eq!(on(&r)[0], Some((0, 1)), "{tag}, after a power cut");
        }
    }
}

/// The same with the namesake there, and nobody picks: the same source given again says nothing of which
/// one is meant, and forgets nothing; after a power cut whoever plays is said to be another.
#[test]
fn a_namesake_never_takes_the_place_of_a_moved_device_without_a_word() {
    for given in [false, true] {
        let behind = Unit {
            by: Some(77),
            ..Unit::new("Mic", 2)
        };
        let mut r = Rig::new("fourth-unsaid", &[behind, Unit::new("Mic", 1)]);
        let uid = r.add(9);
        pick(&mut r, uid, 1, 0);
        r.run(10_000);
        let key = r.units[0].key();
        r.withdraw(&key);
        let u = &mut r.units[0];
        (u.session, u.group, u.host) = (77, 50, 51);
        r.announce(0);
        r.run(60_000);
        assert_eq!(on(&r)[0], None);
        let known = doc_of(&r).known_of("Mic");
        if given {
            press(&mut r, uid, 1);
            r.run(10_000);
        }
        assert_eq!((on(&r)[0], doc_of(&r).known_of("Mic")), (None, known));
        r.restart_as_killed();
        r.run(60_000);
        let said = r.alert(AlertKind::LineSource);
        assert!(
            on(&r)[0].is_none_or(|a| a.0 == 0) || said.is_some(),
            "given {given}: {:?}",
            r.channel(uid, 1)
        );
    }
}

/// Another device in the place of one behind a gateway, accepted by a person: it is the one after a power
/// cut too.
#[test]
fn an_accepted_device_behind_a_gateway_is_the_one_after_a_power_cut() {
    for wait in [100, 5_000] {
        let behind = Unit {
            by: Some(77),
            ..Unit::new("Mic", 2)
        };
        let mut r = Rig::new("fourth-accepted", &[behind]);
        let uid = r.add(9);
        pick(&mut r, uid, 1, 0);
        r.run(10_000);
        r.units[0].on = false;
        r.quiet = true;
        r.run(5_000);
        r.units.push(Unit {
            group: 2,
            ..Unit::new("Unsaid", 7)
        });
        r.run(6_000);
        assert_eq!(on(&r)[0], None, "{:?}", r.channel(uid, 1));
        assert!(r.c.lines().unwrap().lines[0].acceptable[0]);
        press(&mut r, uid, 1);
        r.run(2_000);
        assert_eq!(on(&r)[0], Some((1, 1)));
        r.run(wait);
        r.restart_as_killed();
        // Nobody says what it is called, then as before.
        let key = r.units[1].key();
        r.withdraw(&key);
        r.run(60_000);
        assert_eq!(on(&r)[0], Some((1, 1)), "{:?}", r.channel(uid, 1));
    }
}

/// The source plays and its own announcement is not there (just after a start, or it has run out): one
/// packet of anybody's that gives its session a line's name silenced it.
#[test]
fn a_forged_line_name_silences_no_source_that_is_not_announced() {
    let mut r = Rig::new("fourth-forged", &[Unit::new("Desk", 1)]);
    let uid = r.add(1);
    pick(&mut r, uid, 1, 0);
    r.run(5_000);
    r.quiet = true;
    let key = r.units[0].key();
    r.withdraw(&key);
    r.run(5_000);
    assert_eq!(on(&r)[0], Some((0, 1)));
    let mut odd = r.units[0].stream();
    odd.name = "Anyway Out 77".into();
    let sighting = Sighting {
        keywords: None,
        stream: odd,
        key: "sap 192.0.2.1 1 by 192.0.2.66".into(),
        heard_from: Some(host(66)),
        second: None,
        addresses: Vec::new(),
    };
    r.c.found(r.now, r.now, sighting);
    for _ in 0..100 {
        r.step();
        assert_eq!(on(&r)[0], Some((0, 1)));
    }
    pick(&mut r, uid, 2, 0);
    r.run(5_000);
    assert_eq!(on(&r), [Some((0, 1)), Some((0, 2))]);
}

/// A name that is a line's: the words of an ordinary subscription told the person to press what the
/// lines' panel does not have.
#[test]
fn a_renamed_source_is_said_with_what_the_panel_has() {
    let mut r = Rig::new("fourth-renamed", &[Unit::new("X", 1)]);
    r.c.set_engines(r.now, vec![dante(1, "X", 1)]);
    let uid = r.add(9);
    r.route(uid, 1, Some(("X", 1)));
    r.run(10_000);
    let key = r.units[0].key();
    r.withdraw(&key);
    r.units[0].name = "Y".into();
    r.units[0].session = 9;
    r.announce(0);
    r.run(60_000);
    let (state, why) = r.channel(uid, 1);
    let why = why.unwrap_or_default();
    assert_eq!(state, SourceState::Silent, "{why}");
    assert!(
        why.ends_with("If it is the same device, route Y to the channel"),
        "{why}"
    );
}

/// Another computer carries the lines, by this one's copy. While it is not heard at all, that it is
/// offline is said; heard and sending nothing, that it is to be looked at; and no button is named that
/// is not there (`view::lines::panel`).
#[test]
fn an_alert_of_another_computers_line_names_a_button_only_where_it_is() {
    let rack = Computer {
        id: Id([9; 16]),
        name: "Rack".into(),
        ..Computer::default()
    };
    let mut r = Rig::new("fourth-words", &[]);
    let one = r.add(1);
    r.add(2);
    r.c.set_line_carriers(r.now, r.now, vec![rack]).unwrap();
    r.take();
    r.run(60_000);
    let said = r.alert(AlertKind::LineSilent).unwrap();
    let offline = "Amp 1 is silent: Rack is offline, no other engine can carry it";
    assert!(said.contains(offline), "{said}");
    // It is found, and does not answer yet.
    let found = FoundEngine {
        name: "Rack".into(),
        address: format!("{}:65000", host(9)),
        aid: [9; 16],
        addresses: vec![host(9)],
        ..FoundEngine::default()
    };
    r.c.set_engines(r.now, vec![found]);
    r.run(20_000);
    let said = r.alert(AlertKind::LineSilent).unwrap();
    assert!(said.contains(offline), "{said}");
    // It answers, and sends nothing: look there.
    for _ in 0..20 {
        let there = Presence {
            id: Id([9; 16]),
            ..Presence::default()
        };
        r.c.peer_steps(r.now);
        r.c.peer_event(r.now, r.now, PeerEvent::Presence(Id([9; 16]), there));
        r.run(1_000);
    }
    let said = r.alert(AlertKind::LineSilent).unwrap();
    assert!(
        !said.contains(CARRY_HERE) && said.contains("look there"),
        "{said}"
    );
    // It sends one of the two.
    let line = doc_of(&r).line(one).unwrap().clone();
    r.others.push((9, line.group, line.ssrc()));
    r.run(60_000);
    let said = r.alert(AlertKind::LineSilent).unwrap();
    assert!(!said.contains(CARRY_HERE), "{said}");
    assert!(
        said.contains("Rack sends other Dante lines and not this one"),
        "{said}"
    );
}

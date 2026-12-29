// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

//! What the readers of beta.8 found (2026-12-26), each by the steps that showed it.

use super::found::{dante, doc_of, with_device};
use super::second::all_alerts;
use super::*;

/// One device picked, its namesake there too, and a power cut in which the namesake is up first; or the
/// one picked comes late. `times`: how often the same source is given for the channel.
fn after_a_power_cut(times: usize, late: bool) -> (Option<(usize, u16)>, Option<String>) {
    let mut r = with_device("third-again", &[Unit::new("X", 1)]);
    let both = vec![dante(1, "X", 1), dante(2, "X-2", 2)];
    r.c.set_engines(r.now, both.clone());
    let uid = r.add(9);
    for _ in 0..times {
        r.route(uid, 1, Some(("X", 1)));
        r.run(5_000);
    }
    let unit = r.kept().unwrap().known_of("X").0;
    r.come(Unit::new("X", 2));
    r.run(5_000);
    r.units[0].on = !late;
    r.restart_as_killed();
    if !late {
        // It sends, and only the namesake is announced so far.
        let key = r.units[0].key();
        r.withdraw(&key);
    }
    r.c.set_engines(r.now, both);
    r.run(10_000);
    r.units[0].on = true;
    r.announce(0);
    r.run(30_000);
    (r.audio(r.line())[0], unit)
}

/// The source given again is a person's word on the unit that plays: it was forgotten instead, and
/// after a power cut a namesake played for good.
#[test]
fn a_source_given_again_keeps_its_unit() {
    for times in 1..=4 {
        for late in [false, true] {
            let (audio, unit) = after_a_power_cut(times, late);
            let tag = format!("given {times} times, late: {late}");
            assert!(unit.is_some(), "{tag}: no unit in the file");
            assert_eq!(audio, Some((0, 1)), "{tag}");
        }
    }
}

/// Another device in the place of the one that a stereo route has: taking the channels off and on one
/// by one never helped. One press does, for all that carry it.
#[test]
fn a_replaced_device_on_two_channels_is_accepted_by_one_word() {
    let mut r = Rig::new("third-stereo", &[Unit::new("Mic", 1)]);
    r.c.set_engines(r.now, vec![dante(1, "Mic", 1)]);
    let uid = r.add(9);
    r.route(uid, 1, Some(("Mic", 1)));
    r.route(uid, 2, Some(("Mic", 2)));
    r.run(10_000);
    r.units[0].on = false;
    r.quiet = true;
    r.run(4_000);
    r.c.set_engines(r.now, vec![dante(5, "Mic", 1)]);
    r.units.push(Unit {
        group: 1,
        host: 1,
        ..Unit::new("Mic", 7)
    });
    r.run(60_000);
    assert_eq!(r.states(uid), [SourceState::Silent; 2]);
    let said = r.alert(AlertKind::LineSilent).unwrap();
    assert!(
        said.contains("If it is the right one, press It is the right one"),
        "{said}"
    );
    assert!(!said.contains("Route it again"), "{said}");
    r.route(uid, 1, Some(("Mic", 1)));
    r.run(3_000);
    assert_eq!(r.states(uid), [SourceState::Sent; 2]);
    r.run(6_000);
    assert_eq!(all_alerts(&r), "");
}

/// Of two of one name, the one picked is announced by a gateway: within seconds the other one was on
/// the line, and the line was silent for good once that had gone.
#[test]
fn the_picked_device_behind_a_gateway_stays() {
    let mut behind = Unit::new("Mic", 2);
    behind.by = Some(77);
    let mut r = Rig::new("third-gateway", &[Unit::new("Mic", 1), behind]);
    let uid = r.add(1);
    let u = r.units[1].clone();
    let pick = |r: &mut Rig| {
        let s = r.c.line_source("Mic", 1, Some(host(u.host)), u.session);
        let (now, s) = (r.now, s.unwrap());
        r.c.route_line(now, now, uid, 1, Some(s)).unwrap();
        r.take();
    };
    pick(&mut r);
    for _ in 0..30 {
        r.run(1_000);
        let on = r.open.keys().next().and_then(|id| r.audio(*id)[0]);
        assert!(on.is_none_or(|a| a.0 == 1), "the namesake: {on:?}");
    }
    assert_eq!(r.audio(r.line())[0], Some((1, 1)));
    // Its namesake goes, and a power cut.
    let key = r.units[0].key();
    r.units[0].on = false;
    r.withdraw(&key);
    r.run(10_000);
    assert_eq!(r.audio(r.line())[0], Some((1, 1)));
    r.units[0].on = true;
    r.announce(0);
    r.restart_as_killed();
    r.run(40_000);
    assert_eq!(r.audio(r.line())[0], Some((1, 1)));
}

/// A packet by which another host announces the source's own session under a line's name, over SAP or as
/// a RAVENNA listing: the line fell silent for minutes, and routing the source was refused.
#[test]
fn a_forged_announcement_neither_silences_nor_blocks_a_source() {
    for key in [
        "sap 192.0.2.1 1 by 192.0.2.66",
        "ravenna 192.0.2.66 Anyway Out 77",
    ] {
        let mut r = Rig::new("third-forged", &[Unit::new("Desk", 1), Unit::new("Mic", 2)]);
        let uid = r.add(1);
        r.route(uid, 1, Some(("Desk", 1)));
        r.run(5_000);
        let forged = |r: &mut Rig, stream: StreamInfo, key: &str| {
            let sighting = Sighting {
                keywords: None,
                stream,
                key: key.into(),
                heard_from: Some(host(66)),
                second: None,
                addresses: Vec::new(),
            };
            r.c.found(r.now, r.now, sighting);
        };
        let mut odd = r.units[0].stream();
        odd.name = "Anyway Out 77".into();
        forged(&mut r, odd, key);
        for _ in 0..50 {
            r.run(100);
            assert_eq!(r.audio(r.line())[0], Some((0, 1)), "{key}");
        }
        let (now, again) = (r.now, Some(source("Desk", 1)));
        assert_eq!(r.c.route_line(now, now, uid, 1, again), Ok(()), "{key}");
        // The source's own name, at the line's address.
        let mut odd = r.units[1].stream();
        odd.destination = doc_of(&r).lines[0].group;
        odd.origin = host(66);
        forged(&mut r, odd, "sap 192.0.2.66 2");
        let u = r.units[1].clone();
        let real = r.c.line_source("Mic", 1, Some(host(u.host)), u.session);
        let done = r.c.route_line(now, now, uid, 2, Some(real.unwrap()));
        assert_eq!(done, Ok(()), "{key}");
        r.run(5_000);
        assert_eq!(r.audio(r.line()), [Some((0, 1)), Some((1, 1))], "{key}");
    }
}

/// Another host announces a source's name, or its very session, with a Dante output block's keywords
/// (a=keywds): the source's channels were Loop, its subscription dropped, the line silent. Only the
/// source's own announcement makes it a block.
#[test]
fn a_forged_block_announcement_does_not_silence_a_source() {
    let mut r = Rig::new("third-forged-block", &[Unit::new("Desk", 1)]);
    let uid = r.add(1);
    r.route(uid, 1, Some(("Desk", 1)));
    r.run(5_000);
    assert_eq!(r.audio(r.line())[0], Some((0, 1)));
    let block = |stream: StreamInfo, key: &str, from: u8| Sighting {
        keywords: Some(BLOCK_KEYWORDS.into()),
        stream,
        key: key.into(),
        heard_from: Some(host(from)),
        second: None,
        addresses: Vec::new(),
    };
    // Its name, from another host's session; its own session, told by another host.
    let mut theirs = r.units[0].stream();
    theirs.origin = host(66);
    theirs.destination = group(7);
    let forged = [
        block(theirs, "sap 192.0.2.66 5", 66),
        block(r.units[0].stream(), "sap 192.0.2.1 1 by 192.0.2.66", 66),
    ];
    for sighting in forged {
        let key = sighting.key.clone();
        r.c.found(r.now, r.now, sighting);
        for _ in 0..50 {
            r.run(100);
            assert_eq!(r.audio(r.line())[0], Some((0, 1)), "{key}");
        }
        assert_eq!(r.states(uid)[0], SourceState::Sent, "{key}");
    }
    // Its own announcement says it is a block now.
    let key = r.units[0].key();
    r.c.found(r.now, r.now, block(r.units[0].stream(), &key, 1));
    r.run(3_000);
    assert_eq!(r.states(uid)[0], SourceState::Loop);
}

/// The SSRC is in every packet, so anybody can send it: with one computer to carry the lines, nobody
/// takes one that it sends, whatever the address and whatever sounds.
#[test]
fn nobody_takes_the_line_of_the_only_computer() {
    for (from, sound) in [(9, 0), (9, 3), (222, 3)] {
        let mut r = Rig::new("third-ssrc", &[]);
        r.add(1);
        r.run(8_000);
        let line = doc_of(&r).lines[0].clone();
        r.others.push((from, line.group, line.ssrc()));
        r.others_sound = sound;
        for _ in 0..1_200 {
            r.run(100);
            assert_eq!(r.open.len(), 1, "{from} has it at {} ms", r.now);
        }
        assert_eq!(r.opened, 1);
        let said = r.alert(AlertKind::LineAddressShared).unwrap();
        let at = format!("{} sends Anyway Out 1, though", host(from));
        assert!(said.contains(&at), "{said}");
    }
}

/// An engine that gets no processor time sends its packets after the 2 ms a Dante receiver gives them:
/// the page said "sent", and nothing else did.
#[test]
fn a_line_whose_packets_leave_late_is_said() {
    let mut r = Rig::new("third-late", &[]);
    r.add(1);
    r.run(40_000);
    assert_eq!(all_alerts(&r), "");
    r.late = 7;
    r.run(25_000);
    let said = r.alert(AlertKind::LineLoses).unwrap();
    assert!(
        said.contains("Anyway Out 1: about 5 % of its packets leave this computer too late"),
        "{said}"
    );
    // (The count since the open rises by none for a while.)
    r.late = 0;
    r.run(60_000);
    assert_eq!(all_alerts(&r), "");
}

/// The last line removed where another computer carries them: the next one was refused for good.
#[test]
fn after_the_last_line_of_another_computer_a_new_one_can_be_made() {
    let mut r = Rig::new("third-end", &[]);
    let uid = r.add(1);
    let other = Computer {
        id: Id([9; 16]),
        name: "Rack".into(),
        ..Computer::default()
    };
    r.c.set_line_carriers(r.now, r.now, vec![other]).unwrap();
    r.c.remove_line(r.now, r.now, uid).unwrap();
    assert_eq!(r.c.lines().unwrap().why_not, None);
    let next = r.add(2);
    r.run(3_000);
    assert_eq!(r.open.len(), 1);
    let doc = r.kept().unwrap();
    assert_eq!(doc.line(next).unwrap().number, 2, "1 was in use before");
}

/// A Dante receiver may hold on to a transmitter's name: that of a removed line is not another's next.
#[test]
fn a_removed_lines_number_is_not_given_again() {
    let mut r = Rig::new("third-number", &[]);
    let numbers = |r: &Rig| -> Vec<u16> {
        let doc = r.kept().unwrap();
        doc.lines.iter().map(|l| l.number).collect()
    };
    let one = r.add(1);
    let two = r.add(2);
    r.c.remove_line(r.now, r.now, two).unwrap();
    r.add(3);
    assert_eq!(numbers(&r), [1, 3]);
    r.c.remove_line(r.now, r.now, one).unwrap();
    r.restart_as_killed();
    r.run(LOOK_FIRST_MS);
    r.add(4);
    assert_eq!(numbers(&r), [3, 4]);
}

/// Each kind of the lines' alerts is about the engine on the wire, not about a number of the runner's.
#[test]
fn every_alert_of_the_lines_is_about_the_engine() {
    for kind in AlertKind::ALL {
        let name = kind.name();
        assert_eq!(
            kind.is_of_lines(),
            name.starts_with("line_") || name.starts_with("lines_"),
            "{name}"
        );
    }
}

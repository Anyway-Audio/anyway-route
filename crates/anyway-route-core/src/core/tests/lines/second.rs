// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

//! What the second review (2026-12-26) found, each by the steps that showed it.

use super::found::{doc_of, give};
use super::*;
use crate::dante::document::tests::computer;
use crate::dante::document::Avoid;
use crate::profile::Profile;

fn one(id: Id, name: &str) -> Vec<Computer> {
    let name = name.to_string();
    vec![Computer {
        id,
        name,
        ..Computer::default()
    }]
}

/// A line made on computer `by`, which was apart.
pub(super) fn more(d: &mut Document, by: Id, n: u8, channels: u16, seed: u64) -> Id {
    let avoid = Avoid {
        groups: BTreeSet::new(),
        sessions: Vec::new(),
        name: &|_| None,
    };
    let mut random = numbers(seed + u64::from(n));
    add_paired(
        d,
        by,
        host(10),
        receiver(n),
        channels,
        99,
        &avoid,
        &mut random,
    )
    .unwrap()
}

pub(super) fn all_alerts(r: &Rig) -> String {
    let all = r.c.health().alerts().iter();
    let all = all.map(|a| format!("{} {}", a.kind.number(), a.text));
    all.collect::<Vec<_>>().join("\n")
}

pub(super) fn since(r: &Rig, seq: u64) -> String {
    let all = r.c.history().since(seq);
    let all = all.iter().map(|e| e.line.clone());
    all.collect::<Vec<_>>().join("\n")
}

impl Rig {
    /// What the first channel of a line puts on the network.
    fn on(&self, uid: Id) -> Option<(usize, u16)> {
        let mut open = self.open.iter();
        let its = open.find(|(_, (s, _))| s.uid == uid.to_string());
        let audio = its.map(|(id, _)| self.audio(*id));
        audio?.first().copied().flatten()
    }
    fn sounding(&self) -> usize {
        let all = self.open.keys().map(|id| self.audio(*id));
        all.flatten().flatten().count()
    }
    /// Routes as the page is to do it: by the origin and the session of the one picked.
    fn pick(&mut self, uid: Id, channel: u16, unit: usize) -> Result<(), Refused> {
        let (now, u) = (self.now, self.units[unit].clone());
        let s = self
            .c
            .line_source(&u.name, 1, Some(host(u.host)), u.session)?;
        let done = self.c.route_line(now, now, uid, channel, Some(s));
        self.take();
        done
    }
    pub(super) fn word(&self, uid: Id, channel: usize) -> (SourceState, Option<String>) {
        let now = self.c.lines().unwrap();
        let line = now.lines.iter().find(|l| l.line.uid == uid).unwrap();
        let (state, why) = line.channels[channel - 1].clone();
        (state, why.map(String::from))
    }
}

/// The page's own way to another computer: a small one that held a copy took 16 lines and sent 4.
#[test]
fn lines_are_not_handed_to_a_computer_that_sends_fewer() {
    for copy_first in [false, true] {
        let mut r = Rig::new(&format!("second-small-{copy_first}"), &[]);
        r.c.patch.profile = Profile::Small;
        let mut d = Document::new(computer(1), "C1", &mut numbers(4));
        for n in 1..=10 {
            more(&mut d, computer(1), n, 2, 50);
        }
        if copy_first {
            assert_eq!(give(&mut r, &d), Ok(Holds::Given), "it sends none of them");
            r.run(2_000);
        }
        d.home_all_on(computer(1), OWN);
        d.set_chain(computer(1), one(OWN, "Small")).unwrap();
        let refused = give(&mut r, &d).unwrap_err().to_string();
        assert!(
            refused.contains("10 Dante output blocks, and this engine sends 4"),
            "{refused}"
        );
        r.run(5_000);
        assert!(r.open.is_empty(), "the first goes on");
        if copy_first {
            let chosen = r.c.set_line_carriers(r.now, r.now, one(OWN, "Small"));
            assert!(chosen.unwrap_err().to_string().contains("sends 4"));
        }
    }
}

/// Two computers apart each made lines: the sources of the joined ones took the places of those on
/// the air.
#[test]
fn sources_that_come_take_no_sources_place() {
    for (profile, own, theirs) in [(Profile::Small, 4u8, 2u8), (Profile::Ordinary, 32, 16)] {
        let mut units = Vec::new();
        units.extend((1..=own).map(|n| Unit::new(&format!("M{n:02}"), n)));
        units.extend((1..=theirs).map(|n| Unit::new(&format!("A{n:02}"), 100 + n)));
        let mut r = Rig::new(&format!("second-sources-{own}"), &units);
        r.c.patch.profile = profile;
        let mut other = None;
        for n in 0..own / 4 {
            let uid = r.c.add_amp(r.now, n + 1, 4).unwrap();
            if n == 0 {
                other = Some(doc_of(&r));
            }
            for c in 1..=4 {
                let name = format!("M{:02}", 4 * n + c);
                r.route(uid, c.into(), Some((&name, 1)));
            }
        }
        r.run(10_000);
        assert_eq!(r.sounding(), usize::from(own));
        let mut other = other.unwrap();
        let new = more(&mut other, computer(2), 60, 8, 900);
        for c in 1..=theirs.min(8) {
            let from = source(&format!("A{c:02}"), 1);
            other
                .set_route(computer(2), new, c.into(), Some(from), 99)
                .unwrap();
        }
        // First by its number and its uid, as one of two is.
        let line = other.lines.iter_mut().find(|l| l.uid == new).unwrap();
        (line.number, line.uid.0[0]) = (1, 0);
        let refused = give(&mut r, &other).unwrap_err().to_string();
        assert!(refused.contains("different sources"), "{refused}");
        for _ in 0..50 {
            r.step();
            assert_eq!(r.sounding(), usize::from(own));
        }
    }
}

/// Handed over by a document with more lines than it sends, the first stopped them all, and the other
/// had refused some.
#[test]
fn a_document_that_relieves_a_computer_silences_none_of_its_lines() {
    let mut r = Rig::new("second-relieved", &[]);
    (1..=10).for_each(|n| {
        r.add(n);
    });
    r.run(3_000);
    let mut other = doc_of(&r);
    (11..=14).for_each(|n| {
        r.add(n);
    });
    r.run(3_000);
    other.home_all_on(computer(2), computer(2));
    other
        .set_chain(computer(2), one(computer(2), "C2"))
        .unwrap();
    for n in 21..=24 {
        more(&mut other, computer(2), n, 2, 900);
    }
    let seq = r.c.history().last_seq();
    let refused = give(&mut r, &other).unwrap_err().to_string();
    assert!(
        refused.contains("18 Dante output blocks, and this engine sends 16: remove 2"),
        "{refused}"
    );
    assert!(
        since(&r, seq).contains(&refused),
        "the page is told a number only"
    );
    // Given again and again it is said once.
    for _ in 0..20 {
        r.run(100);
        give(&mut r, &other).unwrap_err();
    }
    assert_eq!(since(&r, seq).matches("was not taken").count(), 1);
    assert_eq!((r.open.len(), r.opened), (14, 14));
}

/// The one that was picked is off for the moment: 2 s later its namesake was on the line, "Sent",
/// and nothing said that it is another. Also with the power cut right after the pick.
#[test]
fn a_namesake_of_the_one_picked_is_said() {
    for cut in [None, Some(0), Some(300)] {
        let units = [Unit::new("X", 1), Unit::new("X", 2)];
        let mut r = Rig::new(&format!("second-pick-{cut:?}"), &units);
        let uid = r.add(1);
        r.units[1].on = false;
        r.pick(uid, 1, 1).unwrap();
        if let Some(ms) = cut {
            r.run(ms);
            r.restart_as_killed();
            // Its announcement is not lost with this computer's power.
            r.units[1].on = true;
            r.announce(1);
            r.units[1].on = false;
        }
        for _ in 0..600 {
            r.step();
            if r.on(uid).is_some() {
                break;
            }
        }
        r.run(1_000);
        assert_eq!(r.on(uid), Some((0, 1)), "{cut:?}");
        let said = r.alert(AlertKind::LineSource).unwrap_or_default();
        assert!(said.contains("on Amp 1, X: "), "{cut:?}: {said}");
        assert!(said.contains("press It is the right one"), "{said}");
        assert!(r.word(uid, 1).1.is_some());
        // It is back, and is picked again: that one, and nothing is in doubt.
        r.units[1].on = true;
        r.announce(1);
        r.run(1_000);
        r.pick(uid, 1, 1).unwrap();
        r.run(5_000);
        assert_eq!(r.on(uid), Some((1, 1)));
        assert_eq!(r.alert(AlertKind::LineSource), None);
    }
}

/// Picking one of two for one line moved every other line that had the other, without a word.
#[test]
fn a_pick_for_one_line_moves_no_other() {
    let units = [Unit::new("X", 1), Unit::new("X", 2)];
    let mut r = Rig::new("second-moves", &units);
    let (a, b) = (r.add(1), r.add(2));
    r.pick(a, 1, 0).unwrap();
    r.run(3_000);
    let refused = r.pick(b, 1, 1).unwrap_err().to_string();
    assert_eq!(refused, "Amp 1 carries the other X, the one at 192.0.2.1: take that away there first, or give one of the two another name");
    assert!(
        r.pick(a, 2, 1).is_err(),
        "nor the other channel of the same line"
    );
    r.run(3_000);
    assert_eq!((r.on(a), r.on(b)), (Some((0, 1)), None));
    assert_eq!(r.word(b, 1), (SourceState::None, None));
    // Which of the two it is, is there to be read.
    let word = r.word(a, 1).1.unwrap();
    assert_eq!(
        word,
        "two devices are named X: this is the one at 192.0.2.1"
    );
    // Its own channel may change over.
    r.pick(a, 1, 1).unwrap();
    r.run(3_000);
    assert_eq!(r.on(a), Some((1, 1)));
    r.pick(b, 1, 1).unwrap();
    r.run(3_000);
    assert_eq!(r.on(b), Some((1, 1)));
    // Not announced for a while and still sent, it is there.
    let key = r.units[1].key();
    r.withdraw(&key);
    r.run(1_000);
    assert_eq!(r.on(a), Some((1, 1)));
    assert!(r.pick(b, 1, 0).is_err());
    // Both have gone. A third is picked for one line: it is on both, and each is said.
    for i in 0..2 {
        let key = r.units[i].key();
        r.units[i].on = false;
        r.withdraw(&key);
    }
    r.run(5_000);
    let third = r.come(Unit::new("X", 3));
    let seq = r.c.history().last_seq();
    r.pick(b, 1, third).unwrap();
    r.run(3_000);
    assert_eq!((r.on(a), r.on(b)), (Some((2, 1)), Some((2, 1))));
    let said = since(&r, seq);
    let of_a = "Amp 1 channel 1: X is the one at 192.0.2.3 now, was the one at 192.0.2.2";
    assert!(said.contains(of_a), "{said}");
}

/// The document names the unit; the computer that got the lines was silent, since two have the name.
#[test]
fn lines_that_change_computers_keep_their_unit() {
    for (picked, late) in [(0, false), (1, false), (0, true), (1, true)] {
        let units = [Unit::new("X", 1), Unit::new("X", 2)];
        let mut a = Rig::new(&format!("second-from-{picked}-{late}"), &units);
        let uid = a.add(1);
        a.pick(uid, 1, picked).unwrap();
        a.run(3_000);
        let mut d = doc_of(&a);
        d.home_all_on(OWN, computer(2));
        d.set_chain(OWN, one(computer(2), "B")).unwrap();
        let mut b = Rig::new(&format!("second-to-{picked}-{late}"), &[]);
        b.c.stopping(b.now, b.now);
        b.c = start(&b.d, b.now, false, computer(2));
        // Three of the name: which one is there first says nothing.
        let mut there = vec![Unit::new("X", 3)];
        there.push(units[1 - picked].clone());
        if !late {
            there.push(units[picked].clone());
        }
        there.into_iter().for_each(|u| {
            b.come(u);
        });
        give(&mut b, &d).unwrap();
        b.run(1_000);
        if late {
            assert_eq!(b.on(uid), None);
            b.come(units[picked].clone());
        }
        b.run(2_000);
        assert_eq!(b.on(uid), Some((2, 1)), "{picked} {late}");
        assert_eq!(b.alert(AlertKind::LineSource), None);
    }
}

/// The other device was picked on another computer: this one, which sends the line, follows.
#[test]
fn one_picked_on_another_computer_is_the_one_here() {
    let units = [Unit::new("X", 1), Unit::new("X", 2)];
    let mut r = Rig::new("second-picked-there", &units);
    let uid = r.add(1);
    r.pick(uid, 1, 0).unwrap();
    r.run(3_000);
    let mut there = doc_of(&r);
    let mut s = source("X", 1);
    s.sdp = Some(units[1].stream().to_sdp());
    there.set_route(computer(2), uid, 1, Some(s), 32).unwrap();
    assert_eq!(give(&mut r, &there), Ok(Holds::Given));
    r.run(3_000);
    assert_eq!(r.on(uid), Some((1, 1)));
    assert_eq!(all_alerts(&r), "");
}

/// Picked there while this computer does not see it: the first goes on here, and that is said.
#[test]
fn one_picked_elsewhere_that_is_not_seen_here_is_said() {
    let mut r = Rig::new("second-unseen", &[Unit::new("X", 1)]);
    let uid = r.add(1);
    r.pick(uid, 1, 0).unwrap();
    r.run(3_000);
    let mut there = doc_of(&r);
    let mut s = source("X", 1);
    s.sdp = Some(Unit::new("X", 2).stream().to_sdp());
    there.set_route(computer(2), uid, 1, Some(s), 32).unwrap();
    assert_eq!(give(&mut r, &there), Ok(Holds::Given));
    r.run(3_000);
    assert_eq!(r.on(uid), Some((0, 1)));
    let said = r.alert(AlertKind::LineSource).unwrap_or_default();
    assert!(said.contains("on Amp 1, X: "), "{said}");
    // Another change there, which says nothing of the source, is no reason to begin again.
    r.route(uid, 1, Some(("X", 1)));
    r.run(3_000);
    assert_eq!(all_alerts(&r), "");
    let joins = r.joins;
    let mut there = doc_of(&r);
    there.set_block_delay(computer(2), uid, 10).unwrap();
    give(&mut r, &there).unwrap();
    r.run(3_000);
    assert_eq!((r.joins, all_alerts(&r)), (joins, String::new()));
}

/// After a power cut nothing is withdrawn, and the announcement stands for 5 minutes: it took 342 s
/// until any page said that the lines are dark.
#[test]
fn a_carrier_that_has_died_is_said_within_seconds() {
    let mut r = Rig::new("second-dies", &[]);
    r.add(1);
    r.run(3_000);
    r.c.set_line_carriers(r.now, r.now, one(computer(9), "Rack"))
        .unwrap();
    r.take();
    let line = doc_of(&r).lines[0].clone();
    r.others.push((9, line.group, line.ssrc()));
    let stream = StreamInfo {
        origin: line.origin,
        session_id: line.session_id,
        destination: line.group,
        ..super::super::stream(&line.name)
    };
    let sighting = Sighting {
        keywords: None,
        stream,
        key: "rack".into(),
        heard_from: Some(host(9)),
        second: None,
        addresses: Vec::new(),
    };
    r.c.found(r.now, r.now, sighting);
    r.run(60_000);
    assert_eq!(all_alerts(&r), "");
    for wait in [100, 2_500, 4_900] {
        r.run(wait);
        r.others.clear();
        let from = r.now;
        while r.alert(AlertKind::LineSilent).is_none() {
            r.step();
            assert!(r.now - from < 20_000, "not said");
        }
        let ms = r.now - from;
        assert!((10_000..=15_100).contains(&ms), "{ms} ms");
        let said = r.alert(AlertKind::LineSilent).unwrap();
        assert!(
            said.contains("Amp 1 is silent: Rack is offline, no other engine can carry it"),
            "{said}"
        );
        r.others.push((9, line.group, line.ssrc()));
        r.run(11_000);
        assert_eq!(all_alerts(&r), "");
    }
    // Another device at the address is not the line.
    r.others[0].2 ^= 1;
    r.run(16_000);
    assert!(r.alert(AlertKind::LineSilent).is_some());
    // Chosen again, this one sends, and watches nobody.
    r.others.clear();
    r.c.set_line_carriers(r.now, r.now, one(OWN, "Studio A"))
        .unwrap();
    r.take();
    r.run(6_000);
    assert_eq!((r.open.len(), all_alerts(&r)), (1, String::new()));
    let how: Vec<Listening> = r.listens.values().map(|l| l.1).collect();
    assert_eq!(how, [Listening::Steadily]);
}

/// All computers of a rack start together: one that is up first does not cry at once.
#[test]
fn a_carrier_that_starts_later_is_waited_for() {
    let mut r = Rig::new("second-later", &[]);
    r.add(1);
    r.c.set_line_carriers(r.now, r.now, one(computer(9), "Rack"))
        .unwrap();
    let line = doc_of(&r).lines[0].clone();
    r.restart();
    r.run(35_000);
    assert_eq!(all_alerts(&r), "");
    r.others.push((9, line.group, line.ssrc()));
    r.run(60_000);
    assert_eq!(all_alerts(&r), "");
    r.others.clear();
    r.restart();
    r.run(48_000);
    assert!(r.alert(AlertKind::LineSilent).is_some());
}

/// A second document took a second line: the alert forgot the first, the copy that had it was
/// written over, and after a restart nothing said so.
#[test]
fn what_was_taken_away_stays_said_and_can_be_had_back() {
    let mut r = Rig::new("second-away", &[]);
    (1..=3).for_each(|n| {
        r.add(n);
    });
    let mut d = doc_of(&r);
    let uids: Vec<Id> = d.lines.iter().map(|l| l.uid).collect();
    let before = r.d.0.join("dante.toml.before");
    for uid in &uids[..2] {
        d.remove_line(*uid).unwrap();
        give(&mut r, &d).unwrap();
        r.run(1_000);
    }
    let both = |r: &Rig| {
        let said = r.alert(AlertKind::LinesTakenAway).unwrap_or_default();
        for part in [
            "Amp 1",
            "Amp 2",
            "removed, by ",
            "stop Anyway Route here and copy dante.toml.before over dante.toml",
        ] {
            assert!(said.contains(part), "{said}");
        }
    };
    both(&r);
    let kept = fs::read_to_string(&before).unwrap();
    assert_eq!(Document::parse(&kept).unwrap().lines.len(), 3);
    r.restart_as_killed();
    r.run(1_000);
    both(&r);
    // As it says.
    r.c.stopping(r.now, r.now);
    fs::copy(&before, r.d.0.join(DANTE_FILE)).unwrap();
    r.restart_as_killed();
    r.run(3_000);
    assert_eq!((r.open.len(), all_alerts(&r)), (3, String::new()));
    // A person's change ends it too, for the next start as well.
    give(&mut r, &d).unwrap();
    r.run(100);
    both(&r);
    r.route(uids[2], 1, Some(("X", 1)));
    r.route(uids[2], 1, None);
    r.run(1_000);
    assert_eq!(all_alerts(&r), "");
    r.restart_as_killed();
    r.run(1_000);
    assert_eq!(all_alerts(&r), "");
    assert!(!before.exists());
}

/// A document that could not be saved had written the copy of what it did not take away.
#[test]
fn a_document_that_is_not_saved_leaves_no_copy() {
    let mut r = Rig::new("second-unsaved", &[]);
    r.add(1);
    let mut d = doc_of(&r);
    d.remove_line(d.lines[0].uid).unwrap();
    fs::create_dir(r.d.0.join("dante.toml.tmp")).unwrap();
    let why = give(&mut r, &d).unwrap_err().to_string();
    assert!(
        why.starts_with("the Dante output blocks could not be saved: "),
        "{why}"
    );
    assert!(!r.d.0.join("dante.toml.before").exists());
    assert_eq!(doc_of(&r).lines.len(), 1);
}

/// The same choice made on two computers is no conflict, and a computer is not told by 32 digits.
#[test]
fn two_versions_that_say_the_same_are_not_said() {
    let mut r = Rig::new("second-same", &[]);
    let uid = r.add(1);
    let mut there = doc_of(&r);
    let same = Some(source("Ours", 1));
    there.set_route(computer(2), uid, 1, same, 32).unwrap();
    there.set_block_delay(computer(2), uid, 10).unwrap();
    r.route(uid, 1, Some(("Ours", 1)));
    r.c.set_block_delay(r.now, r.now, uid, 10).unwrap();
    assert_eq!(give(&mut r, &there), Ok(Holds::Joined));
    r.run(1_000);
    assert_eq!(r.alert(AlertKind::LineVersions), None);
    let other = Some(source("Theirs", 1));
    there.set_route(computer(2), uid, 1, other, 32).unwrap();
    give(&mut r, &there).unwrap();
    r.run(1_000);
    let said = r.alert(AlertKind::LineVersions).unwrap();
    assert!(
        said.contains("the other version: Theirs channel 1"),
        "{said}"
    );
}

/// A gateway that announces another system's line again, under a name of its own.
#[test]
fn a_line_under_another_name_is_no_source() {
    let mut r = Rig::new("second-ring", &[]);
    let uid = r.add(1);
    let mut line = Unit::new("Anyway Out 7", 30);
    r.come(line.clone());
    (line.name, line.group) = ("anyway out 7 (2)".into(), 31);
    let again = Sighting {
        stream: line.stream(),
        ..sighting("gateway")
    };
    r.c.found(r.now, r.now, again);
    let to = Some(source("anyway out 7 (2)", 1));
    let refused = r.c.route_line(r.now, r.now, uid, 1, to);
    assert_eq!(refused, Err(Refused::Line(LineError::Loop)));
}

/// The parser's word is for the history; the alert is for a person.
#[test]
fn a_damaged_file_is_said_in_plain_words() {
    let mut r = Rig::new("second-damaged", &[]);
    let uid = r.add(1);
    r.c.set_block_delay(r.now, r.now, uid, 10).unwrap();
    fs::write(r.d.0.join(DANTE_FILE), "x").unwrap();
    r.restart_as_killed();
    r.run(1_000);
    let said = r.alert(AlertKind::LinesFile).unwrap();
    assert!(
        said.contains("dante.toml is damaged; the copy before it is used"),
        "{said}"
    );
    assert!(!said.contains("expected"), "{said}");
    assert!(since(&r, 0).contains("expected"));
}

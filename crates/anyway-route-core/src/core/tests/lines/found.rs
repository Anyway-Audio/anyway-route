// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

//! What the review of 2026-12-25 found, each by the steps that showed it.

use super::*;
use crate::dante::document::tests::{computer, device};
use crate::dante::store::DanteStore;
use crate::resolve::LINE_CLOCK_AGAIN_MS;

fn own_sub(r: &mut Rig, name: &str) -> u32 {
    let id = r.c.patch().next_id();
    let mut s = sub(id, name, &[(1, 1)], None);
    s.follow = Some(Follow::Name);
    r.c.add(r.now, r.now, s).unwrap();
    r.take();
    id
}

/// With a sound device, past the first look for other systems' lines.
pub(super) fn with_device(tag: &str, units: &[Unit]) -> Rig {
    let mut r = Rig::new(tag, units);
    r.device = true;
    r.restart();
    r.run(LOOK_FIRST_MS);
    r
}

pub(super) fn dante(n: u8, name: &str, at: u8) -> FoundEngine {
    FoundEngine {
        name: name.into(),
        address: host(at).to_string(),
        aid: device(n).0,
        caps: CAP_DANTE_FOUND,
        addresses: vec![host(at)],
        ..FoundEngine::default()
    }
}

pub(super) fn doc_of(r: &Rig) -> Document {
    r.c.lines().unwrap().document.unwrap().clone()
}

pub(super) fn give(r: &mut Rig, d: &Document) -> Result<Holds, Refused> {
    let out = r.c.take_lines(r.now, r.now, &d.to_shared_text().unwrap());
    r.take();
    out
}

/// `n` lines, which this engine carries.
fn many(n: u8) -> Document {
    let mut random = numbers(3);
    let mut d = Document::new(OWN, "Studio A", &mut random);
    for k in 1..=n {
        let avoid = crate::dante::document::Avoid {
            groups: BTreeSet::new(),
            sessions: Vec::new(),
            name: &|_| None,
        };
        let r = receiver(k);
        add_paired(&mut d, OWN, host(HOST), r, 8, 99, &avoid, &mut random).unwrap();
    }
    d
}

/// What the lines' file says is written by hand here, before the engine starts.
fn put_file(r: &mut Rig, d: &Document) {
    let file = r.d.0.join(DANTE_FILE);
    let _ = fs::remove_file(r.d.0.join("dante.toml.previous"));
    let _ = fs::remove_file(&file);
    DanteStore::beside(&r.d.file(), Mode::Normal)
        .save(d)
        .unwrap();
    r.restart_as_killed();
}

impl Rig {
    /// Started again without a word: what stands in the files is all it has.
    pub(super) fn restart_as_killed(&mut self) {
        let now = self.now;
        self.sessions.clear();
        self.beside.clear();
        self.open.clear();
        self.listens.clear();
        self.routes.clear();
        self.announced.clear();
        self.c = start(&self.d, now, self.device, OWN);
        for i in 0..self.units.len() {
            self.announce(i);
        }
    }
    pub(super) fn channel(&self, uid: Id, c: usize) -> (SourceState, Option<String>) {
        let now = self.c.lines().unwrap();
        let line = now.lines.iter().find(|l| l.line.uid == uid).unwrap();
        let (state, why) = line.channels[c - 1].clone();
        (state, why.map(String::from))
    }
    fn alerts(&self) -> Vec<String> {
        let all = self.c.health().alerts().iter();
        all.map(|a| format!("{} {}", a.kind.number(), a.text))
            .collect()
    }
    fn said_since(&self, seq: u64) -> Vec<String> {
        let all = self.c.history().since(seq);
        all.iter().map(|e| e.line.clone()).collect()
    }
}

/// The serious one: a device that was refused got onto the line 100 ms after a person switched off
/// their own subscription to the same source, for good and without an alert. What the resolver knew
/// of the silence went with the subscription they shared.
#[test]
fn what_a_person_does_with_their_own_subscription_puts_nothing_on_a_line() {
    // When the wrong device is on the line, after an edit; None: not within 5 minutes.
    let first = |what: &str, edit: &str| -> Option<u64> {
        let mut r = with_device("found-refused", &[Unit::new("X", 1)]);
        r.c.set_engines(r.now, vec![dante(1, "X", 1)]);
        let mine = (edit != "add").then(|| own_sub(&mut r, "X"));
        let uid = r.add(9);
        r.route(uid, 1, Some(("X", 1)));
        r.run(10_000);
        let line = r.line();
        assert_eq!(r.audio(line)[0], Some((0, 1)));
        // X stops, and another device sends to its group, from its address or its own.
        r.units[0].on = false;
        r.quiet = true;
        r.run(4_000);
        if what == "stranger" {
            r.units.push(Unit {
                group: 1,
                ..Unit::new("Mute", 7)
            });
        } else {
            r.c.set_engines(r.now, vec![dante(2, "Z", 1)]);
            r.units.push(Unit {
                group: 1,
                host: 1,
                ..Unit::new("Z", 7)
            });
        }
        r.run(6_000);
        assert_eq!(r.audio(line)[0], None);
        let from = r.now;
        match (edit, mine) {
            ("off", Some(id)) => r.c.set_enabled(r.now, r.now, id, false).unwrap(),
            ("remove", Some(id)) => r.c.remove(r.now, r.now, id).unwrap(),
            ("point elsewhere", Some(id)) => {
                r.c.set_source(r.now, r.now, id, "Y".into(), None).unwrap()
            }
            ("add", _) => {
                own_sub(&mut r, "X");
            }
            _ => {}
        }
        r.take();
        for _ in 0..3_000 {
            r.step();
            if r.audio(line)[0].is_some() {
                return Some(r.now - from);
            }
        }
        assert!(r.alert(AlertKind::LineSilent).is_some());
        None
    };
    for what in ["stranger", "another device"] {
        let none = first(what, "nothing");
        assert!(none.is_none_or(|ms| ms > 20_000), "{what}: {none:?}");
        for edit in ["off", "remove", "point elsewhere", "add"] {
            assert_eq!(first(what, edit), none, "{what}, {edit}");
        }
    }
}

/// Pointing their own subscription elsewhere wrote the other stream's description into the line's
/// route, and forgot the unit that was accepted.
#[test]
fn what_a_line_knows_of_its_source_is_its_own() {
    let mut r = with_device("found-point", &[Unit::new("X", 1), Unit::new("Y", 2)]);
    r.c.set_engines(r.now, vec![dante(1, "X", 1), dante(3, "spare", 3)]);
    let id = own_sub(&mut r, "X");
    let uid = r.add(9);
    r.route(uid, 1, Some(("X", 1)));
    r.run(3_000);
    let known = doc_of(&r).known_of("X");
    assert!(known.0.is_some() && known.1.is_some());
    let key = r.units[0].key();
    r.units[0].on = false;
    r.withdraw(&key);
    r.run(4_000);
    let y = r.units[1].stream().to_sdp();
    r.c.set_source(r.now, r.now, id, "Y".into(), Some(y))
        .unwrap();
    r.take();
    r.run(3_000);
    assert_eq!(doc_of(&r).known_of("X"), known);
    // So a spare of its name is known for one.
    r.come(Unit::new("X", 3));
    r.c.set_engines(r.now, vec![dante(3, "X", 3)]);
    r.run(60_000);
    assert_eq!(r.audio(r.line())[0], Some((2, 1)));
    assert!(r.alert(AlertKind::LineSource).is_some());
}

/// Another unit took over on a line, "Sent", and nobody was told.
#[test]
fn another_unit_on_a_line_is_said_until_a_person_routes_it_again() {
    let mut r = Rig::new("found-spare", &[Unit::new("X", 1)]);
    r.c.set_engines(r.now, vec![dante(1, "X", 1), dante(2, "X-spare", 2)]);
    let uid = r.add(9);
    r.route(uid, 1, Some(("X", 1)));
    r.run(10_000);
    assert_eq!(r.alert(AlertKind::LineSource), None);
    assert_eq!(r.channel(uid, 1), (SourceState::Sent, None));
    let key = r.units[0].key();
    r.units[0].on = false;
    r.withdraw(&key);
    r.run(5_000);
    r.come(Unit::new("X", 2));
    r.c.set_engines(r.now, vec![dante(2, "X", 2)]);
    r.run(60_000);
    assert_eq!(r.audio(r.line())[0], Some((1, 1)));
    let said = r.alert(AlertKind::LineSource).unwrap();
    assert!(said.contains("on Amp 9, X: "), "{said}");
    let (state, doubt) = r.channel(uid, 1);
    assert_eq!(state, SourceState::Sent);
    assert!(said.contains(&doubt.unwrap()));
    r.route(uid, 1, Some(("X", 1)));
    r.run(3_000);
    assert_eq!(r.alert(AlertKind::LineSource), None);
    assert_eq!(r.audio(r.line())[0], Some((1, 1)));
}

/// Taking channel 2 of the stream in place of channel 1 counted as routing it again.
#[test]
fn another_channel_of_a_source_accepts_nobody() {
    let when = |change: Option<(u16, u16)>| {
        let mut r = Rig::new("found-channel", &[Unit::new("X", 1)]);
        let uid = r.add(1);
        r.route(uid, 1, Some(("X", 1)));
        r.run(5_000);
        r.units[0].on = false;
        r.run(3_000);
        r.units.push(Unit {
            group: 1,
            ..Unit::new("Unknown", 7)
        });
        r.run(3_000);
        if let Some((channel, from)) = change {
            r.route(uid, channel, Some(("X", from)));
        }
        let from = r.now;
        let line = r.line();
        for _ in 0..500 {
            r.step();
            if r.audio(line).iter().flatten().any(|a| a.0 == 1) {
                return Some(r.now - from);
            }
        }
        None
    };
    let none = when(None);
    assert!(none.is_none_or(|ms| ms > 20_000), "{none:?}");
    assert_eq!(when(Some((1, 2))), none);
    assert_eq!(when(Some((2, 2))), none);
    assert_eq!(when(Some((1, 1))), Some(100), "the same again is a word");
}

/// Of two devices with one name, the one a person picks by its own description is the one sent on.
#[test]
fn of_two_devices_with_one_name_the_one_picked_is_sent() {
    for (picked, first) in [(0, 1), (1, 0)] {
        let units = [Unit::new("Mic", 1), Unit::new("Mic", 2)];
        let mut r = Rig::new(&format!("found-pick-{picked}"), &units);
        let uid = r.add(1);
        for pick in [first, picked] {
            let u = r.units[pick].clone();
            let source = r.c.line_source("Mic", 1, Some(host(u.host)), u.session);
            let (now, source) = (r.now, source.unwrap());
            r.c.route_line(now, now, uid, 1, Some(source)).unwrap();
            r.run(10_000);
            assert_eq!(r.audio(r.line())[0], Some((pick, 1)));
        }
        assert_eq!(r.sessions.len(), 1);
        // The name alone is nobody.
        let refused = r.c.line_source("Mic", 1, Some(host(9)), 1).unwrap_err();
        assert_eq!(refused.to_string(), "Mic is not announced from there");
        // One that is off is still known to the line.
        let u = r.units[picked].clone();
        r.withdraw(&u.key());
        let known = r.c.line_source("Mic", 2, Some(host(u.host)), u.session);
        assert_eq!(known.unwrap().from, 2);
    }
}

/// A listing is read once, when it appears: after a change of leader a line's source named the old
/// one for good, and was silent.
#[test]
fn a_listing_that_names_an_old_leader_is_asked_for_again() {
    for asked in [true, false] {
        let mut r = Rig::new(&format!("found-listing-{asked}"), &[]);
        let mut u = Unit::new("X", 1);
        r.units.push(u.clone());
        r.quiet = true;
        let listed = |r: &mut Rig, u: &Unit| {
            let sighting = Sighting {
                keywords: None,
                stream: u.stream(),
                key: "ravenna 192.0.2.1 X".into(),
                heard_from: None,
                second: None,
                addresses: Vec::new(),
            };
            r.c.found(r.now, r.now, sighting);
        };
        listed(&mut r, &u);
        let uid = r.add(1);
        r.route(uid, 1, Some(("X", 1)));
        r.run(5_000);
        let id = *r.sessions.keys().next().unwrap();
        assert!(!r.c.line_source_to_ask(r.now, id));
        r.c.set_clock(ClockState {
            locked: true,
            leader: Some("02-00-00-FF-FE-00-00-09".into()),
            ..ClockState::default()
        });
        r.run(100);
        assert!(r.c.line_source_to_ask(r.now, id));
        assert!(!r.c.line_source_to_ask(r.now, id), "not at every pass");
        assert_eq!(r.c.described_by(id), ["ravenna 192.0.2.1 X"]);
        let line = r.line();
        if asked {
            u.clock = Clock::OtherLeader; // which is the engine's by now
            listed(&mut r, &u);
            for _ in 0..1_000 {
                r.step();
                assert_eq!(r.audio(line)[0], Some((0, 1)));
            }
            assert!(!r.c.line_source_to_ask(r.now, id));
        } else {
            r.run(80_000);
            assert_eq!(r.audio(line)[0], None);
            let said = r.alert(AlertKind::LineOtherClock).unwrap();
            for part in [
                "X names the PTP leader 02-00-00-FF-FE-00-00-01",
                "follows 02-00-00-FF-FE-00-00-09",
            ] {
                assert!(said.contains(part), "{said}");
            }
            assert!(r.c.line_source_to_ask(r.now, id), "asked again and again");
        }
    }
}

/// A line's need of PTP broke a person's own sound every few seconds or minutes; and a source joined
/// while the lock was noisy was never tried again.
#[test]
fn a_source_not_timed_by_ptp_is_tried_again_and_a_persons_own_is_left_alone() {
    for (why, wait) in [
        (StreamClockWhy::NoisyLock, 30_000),
        (StreamClockWhy::Other, LINE_CLOCK_AGAIN_MS),
    ] {
        let mut r = with_device(&format!("found-noisy-{why:?}"), &[Unit::new("X", 1)]);
        let id = own_sub(&mut r, "X");
        r.clock_why = Some(why);
        r.run(5_000);
        let uid = r.add(1);
        r.route(uid, 1, Some(("X", 1)));
        r.run(1_000);
        let joins = r.joins;
        r.run(10 * wait);
        assert!((9..=11).contains(&(r.joins - joins)), "{}", r.joins - joins);
        assert_eq!(r.c.state(id).unwrap().fine, Fine::Receiving);
        assert_eq!(r.states(uid)[0], SourceState::NoClock);
        let said = r.alert(AlertKind::LineOtherClock).unwrap();
        let its = match why {
            StreamClockWhy::NoisyLock => "this computer's PTP lock was too unsteady",
            _ => "does not keep to it",
        };
        assert!(said.contains(its), "{said}");
        r.clock_why = None;
        r.run(6_000);
        assert_eq!(r.states(uid)[0], SourceState::Sent);
        assert_eq!(r.alert(AlertKind::LineOtherClock), None);
    }
}

/// Everything that keeps a whole line silent, each an hour's silence without a word before.
#[test]
fn a_line_that_is_not_sent_says_why() {
    type Case = (&'static str, fn(&mut Rig), &'static str);
    #[rustfmt::skip]
    let cases: Vec<Case> = vec![
        ("no path opens", |r| { r.broken = true; r.restart(); }, "it cannot be sent: no packet left"),
        ("nothing listens", |r| { r.deaf = true; r.restart(); }, "nothing listens there"),
        ("no lock", |r| { r.c.send_clock(r.now, r.now, PtpState::Unlocked); }, "waiting for the clock"),
        ("Wi-Fi", |r| r.c.send_link(r.now, r.now, LinkKind::Wireless), "needs a wired network"),
        ("no network", |r| r.c.send_link(r.now, r.now, LinkKind::Absent), "no network"),
        ("its packets read as another's", |r| { r.odd_address = true; r.restart(); }, "192.0.2.201 sends Amp 1"),
        ("rules of a newer version", |r| {
            let mut d = doc_of(r);
            d.chain.rules = 2;
            put_file(r, &d);
        }, "rules 2"),
        ("another carries them and is not there", |r| {
            let rack = Computer { id: computer(9), name: "Rack".into(), ..Computer::default() };
            r.c.set_line_carriers(r.now, r.now, vec![rack]).unwrap();
        }, "Amp 1 is silent: Rack is offline, no other engine can carry it"),
        ("this computer with a new device ID", |r| {
            r.c.stopping(r.now, r.now);
            r.sessions.clear();
            r.open.clear();
            r.listens.clear();
            r.c = start(&r.d, r.now, false, computer(8));
        }, "add this engine under Engines"),
        ("a send of the patch file has its address", |r| {
            r.c.set_inputs(r.now, r.now, vec!["In 1".into()]).unwrap();
            let mic = NewSend { name: "Mic".into(), sources: vec![1], enabled: true };
            r.c.add_send(r.now, r.now, mic).unwrap();
            r.c.stopping(r.now, r.now);
            let mut p = saved(&r.d);
            p.sends.last_mut().unwrap().group = doc_of(r).lines[0].group;
            Store::at(r.d.file()).save(&p).unwrap();
            r.restart_as_killed();
        }, "the send \"Mic\" has its address"),
        ("two lines of a file with one address", |r| {
            let mut d = doc_of(r);
            let mut twin = d.lines[0].clone();
            twin.uid = Id([0xee; 16]);
            twin.number = 2;
            twin.receiver = receiver(2);
            d.lines.push(twin);
            put_file(r, &d);
        }, "another block has its address"),
        ("one more than it sends, and one of them without an address of its own", |r| {
            let mut d = many(17);
            d.lines[1].group = d.lines[0].group;
            put_file(r, &d);
        }, "this engine sends 16 Dante output blocks, the most"),
        ("more lines in the file than it sends", |r| put_file(r, &many(20)), "this engine sends 16 Dante output blocks, the most"),
    ];
    for (n, (what, does, want)) in cases.into_iter().enumerate() {
        let mut r = Rig::new(&format!("found-why-{n}"), &[]);
        r.add(1);
        r.run(5_000);
        assert_eq!(r.alerts(), [""; 0], "{what}");
        does(&mut r);
        r.take();
        r.run(60_000);
        let said = r.alerts().join("\n");
        assert!(said.contains(want), "{what}: {said}");
        assert!(said.contains("Amp 1"), "{what}: {said}");
        let now = r.c.lines().unwrap();
        let why = now.lines.iter().filter_map(|l| l.why.clone());
        // By turns it stands by and sends beside itself.
        let of_a_copy = now.lines[0].standby.is_some() || now.lines[0].shared.is_some();
        assert!(
            why.into_iter().any(|w| w.contains(want)) || of_a_copy,
            "{what}"
        );
    }
}

/// What the alert says to do is what helps: the engine that has the copy is added to those that send,
/// beside the one that is gone for good, and sends.
#[test]
fn an_engine_with_a_copy_sends_once_it_is_added() {
    use crate::dante::document::Rank;
    let mut r = Rig::new("found-copy", &[]);
    let uid = r.add(1);
    r.run(5_000);
    r.c.stopping(r.now, r.now);
    r.sessions.clear();
    r.open.clear();
    r.listens.clear();
    r.c = start(&r.d, r.now, false, computer(8));
    r.run(60_000);
    let said = r.alert(AlertKind::LineSilent).unwrap();
    assert!(said.contains(crate::core::lines::ADD_HERE), "{said}");
    let gone = doc_of(&r).chain.computers[0].id;
    let chain = [(gone, Rank::None), (computer(8), Rank::None)];
    r.c.set_block_chain(r.now, r.now, &chain).unwrap();
    r.run(60_000);
    assert_eq!(r.alert(AlertKind::LineSilent), None);
    let by = r.c.block_senders(r.now);
    assert_eq!(by[&uid], [computer(8)].into());
}

/// Without a wired network it says of itself what it says of another: it cannot send.
#[test]
fn an_engine_that_cannot_send_says_so_of_itself() {
    use crate::core::lines::Carrier;
    let mut r = Rig::new("found-cannot", &[]);
    r.add(1);
    r.run(5_000);
    let state = |r: &Rig| r.c.line_carriers(r.now)[0].1;
    assert_eq!(state(&r), Carrier::Sends);
    r.c.send_link(r.now, r.now, LinkKind::Wireless);
    r.run(5_000);
    assert_eq!(state(&r), Carrier::Unknown);
}

/// The alert goes when the line is heard again, by whomever.
#[test]
fn a_line_that_another_computer_sends_is_not_silent() {
    let mut r = Rig::new("found-other", &[]);
    r.add(1);
    r.run(3_000);
    let rack = Computer {
        id: computer(9),
        name: "Rack".into(),
        ..Computer::default()
    };
    r.c.set_line_carriers(r.now, r.now, vec![rack]).unwrap();
    r.take();
    let line = doc_of(&r).lines[0].clone();
    // Nothing listens here: by its announcement alone.
    r.deaf = true;
    let announced = |r: &mut Rig, from: u8| {
        let stream = StreamInfo {
            origin: line.origin,
            session_id: line.session_id,
            destination: line.group,
            source: Some(host(from)),
            ..super::super::stream(&line.name)
        };
        let sighting = Sighting {
            keywords: None,
            stream,
            key: format!("sap {} {}", host(from), line.session_id),
            heard_from: Some(host(from)),
            second: None,
            addresses: Vec::new(),
        };
        r.c.found(r.now, r.now, sighting);
    };
    // Its own announcement, still up, is nobody's sound.
    announced(&mut r, HOST);
    r.run(60_000);
    assert!(r.alert(AlertKind::LineSilent).is_some());
    announced(&mut r, 9);
    r.run(6_000);
    assert_eq!(r.alerts(), [""; 0]);
    assert_eq!(r.c.lines().unwrap().lines[0].why, None);
    // What is added here would be sent by nobody.
    let refused = r.c.add_amp(r.now, 2, 2).unwrap_err();
    assert_eq!(
        refused.to_string(),
        "Rack carries the Dante output blocks: add it there"
    );
}

/// Words that sent the person to the wrong place.
#[test]
fn why_a_channel_is_silent_is_the_true_reason() {
    // More sources than are received, which only a file can ask for.
    let units: Vec<Unit> = (1..=40)
        .map(|n| Unit::new(&format!("Mic {n:02}"), n))
        .collect();
    let mut r = Rig::new("found-many", &units);
    let mut d = many(5);
    for (k, u) in units.iter().enumerate() {
        let uid = d.lines[k / 8].uid;
        let channel = (k % 8) as u16 + 1;
        d.set_route(OWN, uid, channel, Some(source(&u.name, 1)), 99)
            .unwrap();
    }
    put_file(&mut r, &d);
    r.run(20_000);
    let said = r.alert(AlertKind::LineSilent).unwrap();
    assert!(!said.contains("no audio arrives"), "{said}");
    assert!(
        said.contains("not received: the blocks carry 32 different sources already"),
        "{said}"
    );
    assert_eq!(r.sessions.len(), 32);
}

/// Off for 5 s, on for 2, again and again: each silence alone is too short for an alert.
#[test]
fn a_source_that_comes_and_goes_is_said() {
    let mut r = Rig::new("found-flaps", &[Unit::new("X", 1)]);
    let uid = r.add(1);
    r.route(uid, 1, Some(("X", 1)));
    r.run(3_000);
    let mut said = 0;
    for _ in 0..20 {
        r.units[0].on = false;
        r.run(5_000);
        said += u32::from(r.alert(AlertKind::LineSilent).is_some());
        r.units[0].on = true;
        r.announce(0);
        r.run(2_500);
    }
    assert!(said >= 18, "{said}");
    r.run(6_000);
    assert_eq!(r.alert(AlertKind::LineSilent), None);
    // One short break is none.
    r.units[0].on = false;
    r.run(4_000);
    r.units[0].on = true;
    r.announce(0);
    r.run(10_000);
    assert_eq!(r.alerts(), [""; 0]);
}

/// A send of the patch could be set to a line's address: the line closed, and its receiver got the
/// microphone.
#[test]
fn no_send_is_given_a_lines_address() {
    let mut r = Rig::new("found-send", &[]);
    r.add(1);
    r.run(3_000);
    let group = doc_of(&r).lines[0].group;
    r.c.set_inputs(r.now, r.now, vec!["In 1".into(), "In 2".into()])
        .unwrap();
    // Its random start is just there.
    r.c.random = {
        fn first() -> u32 {
            FIRST.with(|f| f.get())
        }
        first
    };
    let o = group.octets();
    FIRST.with(|f| f.set(u32::from(o[2]) * 254 + u32::from(o[3]) - 1));
    let mic = NewSend {
        name: "Mic".into(),
        sources: vec![1],
        enabled: false,
    };
    let id = r.c.add_send(r.now, r.now, mic).unwrap();
    let at = |r: &Rig| r.c.patch().send(id).unwrap().group;
    assert_ne!(at(&r), group);
    assert_ne!(r.c.repick_send_group(r.now, r.now, id), Ok(group));
    for on in [false, true] {
        let refused = r.c.route_send_to(r.now, r.now, id, (group, SEND_PORT), on);
        assert_eq!(refused, Err(Refused::Patch(PatchError::BadGroup(group))));
    }
    r.run(5_000);
    assert_eq!((r.open.len(), r.opened), (1, 1));
    // One that a file has there, switched off, is left off.
    r.c.stopping(r.now, r.now);
    let mut p = saved(&r.d);
    p.sends[0].group = group;
    Store::at(r.d.file()).save(&p).unwrap();
    r.restart_as_killed();
    r.run(5_000);
    assert_eq!(r.open.len(), 1);
    let refused = r.c.set_send_enabled(r.now, r.now, id, true);
    assert_eq!(refused, Err(Refused::Patch(PatchError::BadGroup(group))));
}

thread_local! {
    static FIRST: std::cell::Cell<u32> = const { std::cell::Cell::new(0) };
}

/// One document took every line away, for good, and nothing was said.
#[test]
fn a_document_that_takes_lines_away_is_said_with_who_gave_it() {
    let mut r = Rig::new("found-gone", &[Unit::new("X", 1)]);
    for n in 1..=3 {
        r.add(n);
    }
    r.run(3_000);
    let before = doc_of(&r);
    let mut d = before.clone();
    d.remove_line(before.lines[0].uid).unwrap();
    d.remove_line(before.lines[1].uid).unwrap();
    let left = before.lines[2].uid;
    d.set_route(computer(2), left, 1, Some(source("X", 1)), 32)
        .unwrap();
    let who = super::super::session(
        anyway_control_face::numbers::source_kind::ANONYMOUS,
        "Rack",
        "192.0.2.77:50000",
    );
    let seq = r.c.history().last_seq();
    let (now, text) = (r.now, d.to_shared_text().unwrap());
    let holds = r.c.made_by(who, |c| c.take_lines(now, now, &text));
    assert_eq!(holds, Ok(Holds::Given));
    r.take();
    r.run(3_000);
    assert_eq!(r.open.len(), 1);
    let said = r.said_since(seq).join("\n");
    for part in [
        "a document from Rack from 192.0.2.77:50000: Amp 1 removed",
        "Amp 2 removed",
        "Amp 3 channel 1: X channel 1, was nothing",
    ] {
        assert!(said.contains(part), "{said}");
    }
    let alert = r.alert(AlertKind::LinesTakenAway).unwrap();
    for part in [
        "Amp 1, Amp 2 removed, by a document",
        "Rack from 192.0.2.77",
        "dante.toml.before",
    ] {
        assert!(alert.contains(part), "{alert}");
    }
    // The way back on this computer.
    let kept = fs::read_to_string(r.d.0.join("dante.toml.before")).unwrap();
    assert_eq!(Document::parse(&kept).unwrap().lines.len(), 3);
    // It stands until a person changes something here.
    r.run(120_000);
    assert!(r.alert(AlertKind::LinesTakenAway).is_some());
    r.route(left, 2, Some(("X", 1)));
    r.run(100);
    assert_eq!(r.alert(AlertKind::LinesTakenAway), None);
}

/// Sixteen lines that came pushed a person's own off the air.
#[test]
fn lines_that_come_take_no_lines_place() {
    let mut r = Rig::new("found-front", &[]);
    for n in 1..=4 {
        r.add(n);
    }
    r.run(3_000);
    let open: Vec<u32> = r.open.keys().copied().collect();
    let mut d = doc_of(&r);
    let mut random = numbers(5);
    let mut more = |d: &mut Document, n: u8| {
        let avoid = crate::dante::document::Avoid {
            groups: BTreeSet::new(),
            sessions: Vec::new(),
            name: &|_| None,
        };
        let r = receiver(n);
        let uid = add_paired(d, computer(2), host(10), r, 2, 99, &avoid, &mut random).unwrap();
        // Before all the others, by number and by uid.
        let line = d.lines.iter_mut().find(|l| l.uid == uid).unwrap();
        (line.number, line.uid.0[0]) = (1, 0);
    };
    (20..32).for_each(|n| more(&mut d, n));
    let full = d.clone();
    more(&mut d, 40);
    let refused = give(&mut r, &d).unwrap_err();
    assert_eq!(refused.to_string(), "there would be 17 Dante output blocks, and this engine sends 16: remove 1 first, or let another engine send them");
    assert_eq!(doc_of(&r).lines.len(), 4);
    assert!(give(&mut r, &full).is_ok());
    r.run(3_000);
    assert_eq!(r.open.len(), 16);
    assert!(open.iter().all(|id| r.open.contains_key(id)));
    assert_eq!(r.opened, 16, "none was opened again");
}

/// A person's copy put back on an engine that lost its lines: "taken", and never written.
#[test]
fn a_document_given_back_is_there_after_a_restart() {
    let mut a = Rig::new("found-back-a", &[]);
    a.add(1);
    let text = doc_of(&a).to_text().unwrap();
    assert!(text.contains("own_id"));
    let mut r = Rig::new("found-back-b", &[]);
    assert_eq!(r.c.take_lines(r.now, r.now, &text), Ok(Holds::Given));
    r.take();
    assert_eq!(r.listens.len(), 1, "at once");
    assert_eq!(r.kept().unwrap().own_id, Some(OWN));
    r.restart_as_killed();
    r.run(3_000);
    assert_eq!(r.open.len(), 1);
}

/// Two halves joined have two lines of one number as a matter of course: that is no other system.
#[test]
fn two_own_lines_of_one_number_are_not_another_systems() {
    let mut r = Rig::new("found-number", &[]);
    r.add(1);
    r.run(3_000);
    let mut d = doc_of(&r);
    let mut twin = d.lines[0].clone();
    twin.uid = Id([0xee; 16]);
    twin.session_id += 1;
    twin.receiver = receiver(2);
    twin.group = Ipv4Addr::new(239, 69, 9, 9);
    d.lines.push(twin);
    assert_eq!(give(&mut r, &d), Ok(Holds::Given));
    for l in doc_of(&r).lines {
        let mut own = Unit::new(&l.name, HOST);
        own.session = l.session_id;
        let stream = StreamInfo {
            destination: l.group,
            ..own.stream()
        };
        let sighting = Sighting {
            keywords: None,
            stream,
            key: own.key(),
            heard_from: Some(host(HOST)),
            second: None,
            addresses: Vec::new(),
        };
        r.c.found(r.now, r.now, sighting);
    }
    r.run(5_000);
    let said = r.alert(AlertKind::LineNameTaken).unwrap();
    assert!(
        said.contains("two blocks of this system are named like Amp 1, at "),
        "{said}"
    );
    assert!(!said.contains("Another system"), "{said}");
}

/// Changed on two computers while they were apart: which one holds was said nowhere.
#[test]
fn two_versions_of_a_line_are_said_until_a_person_settles_it() {
    let mut r = Rig::new("found-versions", &[]);
    let uid = r.add(1);
    let mut there = doc_of(&r);
    there
        .set_route(computer(2), uid, 1, Some(source("Theirs", 1)), 32)
        .unwrap();
    r.route(uid, 1, Some(("Ours", 1)));
    assert_eq!(give(&mut r, &there), Ok(Holds::Joined));
    r.run(1_000);
    let said = r.alert(AlertKind::LineVersions).unwrap();
    assert!(
        said.contains("channel 1: Ours channel 1; the other version: Theirs channel 1"),
        "{said}"
    );
    r.route(uid, 1, Some(("Ours", 1)));
    r.run(1_000);
    assert_eq!(r.alert(AlertKind::LineVersions), None);
}

/// A person accepted the spare on the other computer: this one follows, though its own session went
/// by the old unit.
#[test]
fn a_unit_accepted_on_the_other_computer_is_the_one_here() {
    let mut r = Rig::new("found-accept", &[Unit::new("X", 1)]);
    r.c.set_engines(r.now, vec![dante(1, "X", 1)]);
    let uid = r.add(9);
    r.route(uid, 1, Some(("X", 1)));
    r.run(5_000);
    let mut there = doc_of(&r);
    r.units[0].on = false;
    r.run(5_000);
    r.come(Unit::new("X", 2));
    r.c.set_engines(r.now, vec![dante(2, "X", 2)]);
    r.run(40_000);
    assert_eq!(r.audio(r.line())[0], Some((1, 1)));
    assert!(r.alert(AlertKind::LineSource).is_some());
    let unit = format!(
        "device={};from=192.0.2.2;session=192.0.2.2/2;by=announcement",
        device(2)
    );
    there
        .set_route(computer(2), uid, 1, Some(source("X", 1)), 32)
        .unwrap();
    there.learn_source("X", Some(&unit), None);
    assert_eq!(give(&mut r, &there), Ok(Holds::Given));
    r.run(5_000);
    assert_eq!(r.audio(r.line())[0], Some((1, 1)));
    assert_eq!(r.alert(AlertKind::LineSource), None, "{:?}", r.alerts());
}

/// Nothing of a line looked for a file again that could not be read for a moment.
#[test]
fn a_file_that_can_be_read_again_is() {
    let mut r = Rig::new("found-unread", &[]);
    let uid = r.add(1);
    r.add(2);
    r.c.stopping(r.now, r.now);
    let file = r.d.0.join(DANTE_FILE);
    let text = fs::read(&file).unwrap();
    fs::remove_file(&file).unwrap();
    fs::create_dir(&file).unwrap();
    r.restart_as_killed();
    r.run(5_000);
    assert_eq!(r.open.len(), 1, "the copy before it, with one line");
    let said = r.alert(AlertKind::LinesFile).unwrap();
    assert!(said.contains("no block can be changed"), "{said}");
    let refused = r.c.set_block_delay(r.now, r.now, uid, 10);
    assert!(refused.is_err());
    fs::remove_dir(&file).unwrap();
    fs::write(&file, text).unwrap();
    r.run(31_000);
    assert_eq!((r.open.len(), r.opened), (2, 2), "the first goes on");
    assert_eq!(r.alerts(), [""; 0]);
    r.c.set_block_delay(r.now, r.now, uid, 10).unwrap();
}

#[test]
fn lines_that_were_lost_are_said_at_each_start_until_there_are_lines_again() {
    let mut r = Rig::new("found-lost", &[]);
    let uid = r.add(1);
    r.c.set_block_delay(r.now, r.now, uid, 10).unwrap();
    for f in [DANTE_FILE, "dante.toml.previous"] {
        fs::write(r.d.0.join(f), "x").unwrap();
    }
    for _ in 0..3 {
        r.restart_as_killed();
        r.run(LOOK_FIRST_MS);
        let said = r.alert(AlertKind::LinesFile).unwrap();
        assert!(said.contains("the lines are lost"), "{said}");
    }
    r.add(1);
    r.run(1_000);
    assert_eq!(r.alert(AlertKind::LinesFile), None);
    r.restart_as_killed();
    assert_eq!(r.alert(AlertKind::LinesFile), None);
}

/// The alerts of lines were told to controllers as a subscription's that nobody has.
#[cfg(feature = "engine")]
#[test]
fn an_alert_of_a_line_is_about_the_engine_on_the_wire_and_in_the_log() {
    let mut r = Rig::new("found-wire", &[]);
    let uid = r.add(1);
    r.route(uid, 1, Some(("Nobody", 1)));
    r.run(10_000);
    let alerts = r.c.health().alerts();
    let alert = alerts.iter().find(|a| a.kind == AlertKind::LineSilent);
    assert_eq!(
        crate::control::host::alert_entry(alert.unwrap()).endpoint,
        0
    );
    assert!(r.c.history().newest(50).iter().all(|e| e.subscription == 0));
}

/// Without a line carried, an ID that only a hand can give is a subscription's like any other.
#[test]
fn a_subscription_with_a_high_id_learns_as_any_does() {
    for id in [0x4000_0000, 0x5000_0001, u32::MAX - 1] {
        let mut r = Rig::new(&format!("found-high-{id}"), &[Unit::new("X", 1)]);
        r.c.stopping(r.now, r.now);
        let mut p = r.c.patch().clone();
        let mut s = sub(id, "X", &[(1, 1)], None);
        s.follow = Some(Follow::Name);
        p.subscriptions.push(s);
        p.last_id = id;
        Store::at(r.d.file()).save(&p).unwrap();
        r.device = true;
        r.restart_as_killed();
        r.run(LOOK_FIRST_MS);
        let uid = r.add(1);
        r.route(uid, 1, Some(("X", 2)));
        r.run(3_000);
        assert_eq!(r.c.state(id).unwrap().fine, Fine::Receiving);
        assert!(r.c.patch().subscriptions[0].paths[0].sdp.is_some());
        assert_eq!(r.audio(r.line())[0], Some((0, 2)));
        assert_eq!(r.sessions.len(), 2);
    }
}

/// Two devices of one name, the first picked for a person's own subscription and for a line. After a
/// power cut the namesake is up first: both go back to the one picked once it is there, announced or
/// only found and heard. Not once a person has picked the namesake.
#[test]
fn after_a_start_a_line_goes_back_to_the_picked_device() {
    for (late_ms, announced) in [(5_000, true), (60_000, true), (60_000, false)] {
        let mut r = with_device("found-start", &[Unit::new("X", 1)]);
        let both = vec![dante(1, "X", 1), dante(2, "X-2", 2)];
        r.c.set_engines(r.now, both.clone());
        let mine = own_sub(&mut r, "X");
        let uid = r.add(9);
        r.route(uid, 1, Some(("X", 1)));
        r.run(10_000);
        r.come(Unit::new("X", 2));
        r.run(10_000);
        let at = |r: &Rig| (r.taken(mine), r.audio(r.line())[0]);
        assert_eq!(at(&r), (Some(0), Some((0, 1))));

        r.units[0].on = false;
        r.restart_as_killed();
        r.c.set_engines(r.now, vec![dante(2, "X-2", 2)]);
        r.run(late_ms);
        r.units[0].on = true;
        r.c.set_engines(r.now, both.clone());
        r.quiet = !announced;
        if announced {
            r.announce(0);
        }
        r.run(15_000);
        assert_eq!(
            at(&r),
            (Some(0), Some((0, 1))),
            "{late_ms} ms late, announced: {announced}"
        );
        assert!(r.beside.is_empty(), "nobody is looked for any more");
    }
    // The namesake it is, where the one picked stays away; and a person's word ends the guess.
    let mut r = with_device("found-start-gone", &[Unit::new("X", 1)]);
    let uid = r.add(9);
    r.route(uid, 1, Some(("X", 1)));
    r.run(10_000);
    r.come(Unit::new("X", 2));
    r.units[0].on = false;
    r.restart_as_killed();
    r.run(20_000);
    assert_eq!(r.audio(r.line())[0], Some((1, 1)));
    assert!(!r.beside.is_empty(), "the one picked is listened for");
    r.route(uid, 1, Some(("X", 1)));
    r.units[0].on = true;
    r.announce(0);
    r.run(20_000);
    assert_eq!(r.audio(r.line())[0], Some((1, 1)));
    assert!(r.beside.is_empty());
}

/// Which device a line carries could not be written down: one line in the history, and after a power cut
/// another of its name is taken with no word.
#[cfg(unix)]
#[test]
fn what_the_lines_learn_and_cannot_be_saved_is_an_alert() {
    use std::os::unix::fs::PermissionsExt;
    let mut r = Rig::new("found-disk", &[Unit::new("X", 1)]);
    let uid = r.add(9);
    r.route(uid, 1, Some(("X", 1)));
    let folder = r.d.0.clone();
    let mode = |m| fs::set_permissions(&folder, fs::Permissions::from_mode(m)).unwrap();
    mode(0o555);
    if fs::write(folder.join("x"), "").is_ok() {
        // The superuser's: nothing refuses a write.
        return mode(0o755);
    }
    r.run(60_000);
    let said = r.alert(AlertKind::LinesFile).unwrap_or_default();
    mode(0o755);
    assert!(said.contains("is not saved"), "{said}");
    r.run(60_000);
    assert_eq!(r.alert(AlertKind::LinesFile), None);
    assert!(r.kept().unwrap().lines[0].routes[0].unit.is_some());
}

/// A lone device that led PTP is switched off, and another leads: the person was sent to look at clocks.
#[test]
fn a_source_that_led_ptp_and_is_off_brings_no_packets() {
    let mut r = Rig::new("found-led", &[Unit::new("X", 1)]);
    let uid = r.add(9);
    r.route(uid, 1, Some(("X", 1)));
    r.run(10_000);
    r.units[0].on = false;
    r.run(3_000);
    r.c.set_clock(ClockState {
        locked: true,
        leader: Some("02-00-00-FF-FE-00-00-07".into()),
        ..ClockState::default()
    });
    for _ in 0..60 {
        r.run(1_000);
        assert_eq!(r.alert(AlertKind::LineOtherClock), None);
    }
    let said = r.alert(AlertKind::LineSilent).unwrap();
    assert!(said.contains("X: no audio arrives"), "{said}");
    // It is back, and does not follow the new one: now it is the clock.
    r.units[0].on = true;
    r.announce(0);
    r.run(20_000);
    let said = r.alert(AlertKind::LineOtherClock).unwrap();
    assert!(said.contains("Different clocks"), "{said}");
}

/// Sixteen red alerts of one line each at a slow start, and the time that a network was away counted as
/// time in which the line was being opened.
#[test]
fn lines_that_are_being_opened_are_one_alert_after_their_time() {
    let mut r = Rig::new("found-opening", &[]);
    put_file(&mut r, &many(16));
    r.deaf = true;
    r.run(6_000);
    r.deaf = false;
    r.run(3_000);
    r.c.send_link(r.now, r.now, LinkKind::Absent);
    r.take();
    r.run(40_000);
    let said = r.alert(AlertKind::LineSilent).unwrap();
    assert!(said.contains("not sent: no network"), "{said}");
    r.broken = true;
    r.c.send_link(r.now, r.now, LinkKind::Wired);
    r.take();
    r.run(400);
    let alerts = r.alerts();
    assert!(alerts.is_empty(), "{alerts:?}");
}

/// The history had only what an alert said first.
#[test]
fn an_alert_of_a_line_that_says_something_else_is_in_the_history() {
    let mut r = Rig::new("found-told", &[Unit::new("X", 1), Unit::new("Y", 2)]);
    let uid = r.add(9);
    r.route(uid, 1, Some(("X", 1)));
    r.route(uid, 2, Some(("Y", 1)));
    r.run(5_000);
    r.units[0].on = false;
    r.units[1].on = false;
    r.run(20_000);
    let seq = r.c.history().last_seq();
    r.units[1].on = true;
    r.announce(1);
    r.run(30_000);
    let said = r.said_since(seq);
    let of = |s: &&String| s.contains("channel 1: X") && !s.contains("channel 2");
    assert_eq!(said.iter().filter(of).count(), 1, "{said:?}");
}

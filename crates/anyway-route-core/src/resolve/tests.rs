// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

//! Simulation tests: one or more per numbered rule of the resolver. Every call made through
//! `Sim` also checks rule 15 (one Changed and one Say per changed subscription, nothing else).

use std::net::Ipv4Addr;

use anyway_stream_proto::pcm::Encoding;
use anyway_stream_proto::ptp::ClockIdentity;
use anyway_stream_proto::sdp::{RefClock, StreamInfo};

use super::*;
use crate::patch::{Follow, MapEntry, PathEntry, Subscription};

const PTP: RefClock = RefClock::Ptp {
    grandmaster: ClockIdentity([0x02, 0, 0, 0xff, 0xfe, 0, 0, 0x01]),
    domain: 0,
};

/// An invented two-channel 48 kHz stream timed by PTP.
fn stream(name: &str, dest: &str, port: u16) -> StreamInfo {
    StreamInfo {
        name: name.to_string(),
        origin: Ipv4Addr::new(192, 0, 2, 10),
        session_id: 1,
        session_version: 1,
        destination: dest.parse().unwrap(),
        port,
        ttl: 32,
        payload_type: 97,
        encoding: Encoding::L24,
        sample_rate: 48_000,
        channels: 2,
        frames_per_packet: 48,
        ref_clock: PTP,
        media_clock_offset: Some(0),
        source: None,
    }
}

/// Subscription `id` to `name`, outputs 1 and 2 from channels 1 and 2, last timed by PTP.
fn sub(id: u32, name: &str, stored: Option<&StreamInfo>) -> Subscription {
    Subscription {
        id,
        label: format!("label {id}"),
        name: name.to_string(),
        identity: None,
        follow: Some(Follow::Name),
        enabled: true,
        last_ptp: true,
        redundant_set: 0,
        delay_us: None,
        map: vec![
            MapEntry {
                output: 1,
                channel: 1,
            },
            MapEntry {
                output: 2,
                channel: 2,
            },
        ],
        paths: vec![PathEntry {
            endpoint: id,
            sdp: stored.map(StreamInfo::to_sdp),
        }],
    }
}

fn with_identity(mut s: Subscription, identity: &str) -> Subscription {
    s.identity = Some(identity.to_string());
    s
}

/// The key of an announcement by host `n` of a session with this id.
fn key(n: u8, session_id: u64) -> String {
    format!("sap 192.0.2.{n} {session_id}")
}

/// Audio flowing and heard, timed by a locked PTP clock.
fn playing() -> Report {
    Report {
        joined: true,
        packet_age_ms: Some(1),
        playing: true,
        ptp: Some(true),
        ptp_locked: true,
        ptp_usable: true,
        stream_clock_why: None,
        grandmaster_changed: false,
        failed: None,
        no_room: None,
        change_waits: false,
        misread_ms: None,
        audio_bytes: 0,
        delay_ms: Some(2.0),
        counters: [0; 4],
        player: 1,
        second_path: SecondPath::None,
        look: Default::default(),
        beside: None,
        not_its_sender: None,
    }
}

/// No packet for `ms`.
fn silent_for(ms: u64) -> Report {
    Report {
        packet_age_ms: Some(ms),
        playing: false,
        ..playing()
    }
}

struct Sim {
    r: Resolver,
    now: u64,
    /// What `Resolver::new` returned.
    start: Vec<Action>,
}

fn sim(subs: &[Subscription]) -> Sim {
    sim_with_device(subs, true)
}

fn sim_with_device(subs: &[Subscription], device: bool) -> Sim {
    let (r, start) = Resolver::new(subs, device, 0);
    let ids: Vec<u32> = subs.iter().map(|s| s.id).collect();
    let after: Vec<Option<State>> = ids.iter().map(|&id| r.state(id).cloned()).collect();
    let before = vec![None; ids.len()];
    check_rule_15(&ids, &before, &after, &start);
    Sim { r, now: 0, start }
}

/// Rule 15: a subscription whose fine state or flags changed gets exactly one Changed (carrying
/// the new state) and one Say; one that did not gets no Changed and at most one Say.
fn check_rule_15(ids: &[u32], before: &[Option<State>], after: &[Option<State>], acts: &[Action]) {
    for (i, &id) in ids.iter().enumerate() {
        let changed: Vec<&State> = acts
            .iter()
            .filter_map(|a| match a {
                Action::Changed { id: c, state } if *c == id => Some(state),
                _ => None,
            })
            .collect();
        let says = acts
            .iter()
            .filter(|a| matches!(a, Action::Say { id: c, .. } if *c == id))
            .count();
        let moved = match (&before[i], &after[i]) {
            (Some(b), Some(a)) => b.fine != a.fine || b.flags != a.flags,
            (None, Some(_)) => true,
            _ => false,
        };
        assert!(
            says <= 1,
            "subscription {id}: {says} Says in one call: {acts:?}"
        );
        if moved {
            assert_eq!(changed.len(), 1, "subscription {id} changed: {acts:?}");
            assert_eq!(
                says, 1,
                "subscription {id} changed without one Say: {acts:?}"
            );
            assert_eq!(Some(changed[0]), after[i].as_ref());
        } else {
            assert!(
                changed.is_empty(),
                "subscription {id}: Changed without a change: {acts:?}"
            );
        }
    }
}

impl Sim {
    fn call(&mut self, f: impl FnOnce(&mut Resolver, u64) -> Vec<Action>) -> Vec<Action> {
        let ids: Vec<u32> = (1..=8).collect();
        let before: Vec<Option<State>> = ids.iter().map(|&id| self.r.state(id).cloned()).collect();
        let acts = f(&mut self.r, self.now);
        let after: Vec<Option<State>> = ids.iter().map(|&id| self.r.state(id).cloned()).collect();
        check_rule_15(&ids, &before, &after, &acts);
        acts
    }
    /// Moves the clock to `ms` and ticks.
    fn at(&mut self, ms: u64) -> Vec<Action> {
        self.now = ms;
        self.call(|r, now| r.tick(now))
    }
    /// Announced by host `from_host`, under the key of its session there.
    fn found(&mut self, s: &StreamInfo, from_host: u8) -> Vec<Action> {
        self.found_as(s, &key(from_host, s.session_id))
    }
    fn found_as(&mut self, s: &StreamInfo, key: &str) -> Vec<Action> {
        let sighting = Sighting {
            keywords: None,
            stream: s.clone(),
            key: key.to_string(),
            heard_from: None,
            second: None,
            addresses: Vec::new(),
        };
        self.call(|r, now| r.found(now, sighting))
    }
    /// Host `from_host` withdraws its session 1.
    fn lost(&mut self, from_host: u8) -> Vec<Action> {
        self.lost_as(&key(from_host, 1))
    }
    fn lost_as(&mut self, key: &str) -> Vec<Action> {
        self.call(|r, now| r.lost(now, key))
    }
    fn report(&mut self, id: u32, rep: Report) -> Vec<Action> {
        self.call(|r, now| r.report(now, id, rep))
    }
    fn upsert(&mut self, s: &Subscription) -> Vec<Action> {
        self.call(|r, now| r.upsert(now, s))
    }
    fn device(&mut self, present: bool) -> Vec<Action> {
        self.call(|r, now| r.device(now, present))
    }
    fn fine(&self, id: u32) -> Fine {
        self.r.state(id).unwrap().fine
    }
    fn flags(&self, id: u32) -> Flags {
        self.r.state(id).unwrap().flags
    }
}

fn joins(acts: &[Action]) -> Vec<&StreamInfo> {
    acts.iter()
        .filter_map(|a| match a {
            Action::Join { stream, .. } => Some(stream),
            _ => None,
        })
        .collect()
}

fn leaves(acts: &[Action]) -> usize {
    acts.iter()
        .filter(|a| matches!(a, Action::Leave { .. }))
        .count()
}

fn remembers(acts: &[Action]) -> Vec<&Action> {
    acts.iter()
        .filter(|a| matches!(a, Action::Remember { .. }))
        .collect()
}

/// The state a Changed for `id` carries, if there is one.
fn changed(acts: &[Action], id: u32) -> Option<&State> {
    acts.iter().find_map(|a| match a {
        Action::Changed { id: c, state } if *c == id => Some(state),
        _ => None,
    })
}

fn said(acts: &[Action], id: u32) -> Option<&str> {
    acts.iter().find_map(|a| match a {
        Action::Say { id: s, line } if *s == id => Some(line.as_str()),
        _ => None,
    })
}

// Rule 1

#[test]
fn a_restart_joins_the_stored_description_at_once() {
    let s = stream("Desk Mix", "239.10.0.1", 5004);
    let mut sim = sim(&[sub(1, "Desk Mix", Some(&s))]);
    assert_eq!(
        sim.start[0],
        Action::Join {
            id: 1,
            stream: s.clone(),
            second: None,
            wait_for_ptp_ms: PTP_WAIT_MS,
            stream_clock: false,
            listen: true,
            watch: false,
            from: Default::default(),
            over_running: false,
        }
    );
    assert_eq!(sim.fine(1), Fine::Found);
    assert!(said(&sim.start, 1).is_some());

    sim.now = 300;
    let acts = sim.report(
        1,
        Report {
            playing: false,
            ..playing()
        },
    );
    assert!(acts.is_empty(), "packets but nothing played yet: {acts:?}");
    assert_eq!(sim.fine(1), Fine::Found);

    let acts = sim.report(1, playing());
    assert_eq!(sim.fine(1), Fine::Receiving);
    assert_eq!(said(&acts, 1), Some("receiving"));
}

#[test]
fn last_timed_by_the_stream_clock_plays_at_once() {
    let s = stream("Desk Mix", "239.10.0.1", 5004);
    let mut stored = sub(1, "Desk Mix", Some(&s));
    stored.last_ptp = false;
    let sim = sim(&[stored]);
    assert!(matches!(
        sim.start[0],
        Action::Join {
            wait_for_ptp_ms: 0,
            ..
        }
    ));
}

#[test]
fn without_a_stored_description_it_is_missing_until_found() {
    let mut sim = sim(&[sub(1, "Desk Mix", None)]);
    assert!(joins(&sim.start).is_empty());
    assert_eq!(sim.fine(1), Fine::Missing);
    assert_eq!(said(&sim.start, 1), Some(NOT_ANNOUNCED));

    let s = stream("Desk Mix", "239.10.0.1", 5004);
    let acts = sim.found(&s, 10);
    assert_eq!(joins(&acts), vec![&s]);
    assert_eq!(sim.fine(1), Fine::Found);
    assert_eq!(
        remembers(&acts),
        vec![&Action::Remember {
            id: 1,
            sdp: s.to_sdp(),
            identity: None,
            name: None,
            last_ptp: None,
        }]
    );
}

/// A subscription by name alone never stops looking: a day of ticks (and of other streams
/// coming and going) with its stream announced nowhere changes nothing and says nothing more,
/// and the first sighting, however late, is joined at once.
#[test]
fn without_a_stored_description_it_keeps_looking_for_as_long_as_it_takes() {
    let mut sim = sim(&[sub(1, "Desk Mix", None)]);
    assert_eq!(said(&sim.start, 1), Some(NOT_ANNOUNCED));
    let other = stream("Stage", "239.10.0.9", 5004);
    let day = 24 * 3_600_000;
    for ms in (1_000..day).step_by(997) {
        let mut acts = sim.at(ms);
        if ms % 3_600_000 < 997 {
            acts.extend(sim.found(&other, 20));
        }
        assert!(
            joins(&acts).is_empty() && said(&acts, 1).is_none(),
            "at {ms} ms: {acts:?}"
        );
        assert_eq!(sim.fine(1), Fine::Missing);
    }
    sim.now = day;
    let s = stream("Desk Mix", "239.10.0.1", 5004);
    let acts = sim.found(&s, 10);
    assert_eq!(joins(&acts), vec![&s]);
    assert_eq!(sim.fine(1), Fine::Found);
}

#[test]
fn a_stored_description_that_does_not_parse_counts_as_none() {
    let mut s = sub(1, "Desk Mix", None);
    s.paths[0].sdp = Some("not a description".into());
    let sim = sim(&[s]);
    assert!(joins(&sim.start).is_empty());
    assert_eq!(sim.fine(1), Fine::Missing);
}

// Rule 2

#[test]
fn a_new_session_version_restarts_nothing() {
    let s = stream("Desk Mix", "239.10.0.1", 5004);
    let mut sim = sim(&[sub(1, "Desk Mix", Some(&s))]);
    sim.report(1, playing());

    assert!(sim.found(&s, 10).is_empty(), "the stored one, as stored");

    let mut v2 = s.clone();
    v2.session_version = 2;
    let acts = sim.found(&v2, 10);
    assert!(joins(&acts).is_empty());
    assert!(said(&acts, 1).is_none());
    assert_eq!(
        remembers(&acts),
        vec![&Action::Remember {
            id: 1,
            sdp: v2.to_sdp(),
            identity: None,
            name: None,
            last_ptp: None,
        }]
    );
    assert_eq!(sim.fine(1), Fine::Receiving);
    assert!(sim.found(&v2, 10).is_empty());
}

#[test]
fn the_same_stream_from_sap_then_ravenna_joins_once_and_says_nothing() {
    let mut sim = sim(&[sub(1, "Desk Mix", None)]);
    let s = stream("Desk Mix", "239.10.0.1", 5004);
    assert_eq!(joins(&sim.found(&s, 10)).len(), 1);
    // RAVENNA reports the same stream, from the same unit, with its own copy of the description.
    let mut ravenna = s.clone();
    ravenna.ttl = 15;
    let acts = sim.found(&ravenna, 10);
    assert!(joins(&acts).is_empty());
    assert!(said(&acts, 1).is_none());
    // Losing it from one of them, with packets flowing, changes nothing either (rule 10).
    sim.report(1, playing());
    assert!(sim.lost(10).is_empty());
}

#[test]
fn a_format_change_at_the_same_address_restarts_the_session() {
    let s = stream("Desk Mix", "239.10.0.1", 5004);
    let mut sim = sim(&[sub(1, "Desk Mix", Some(&s))]);
    sim.report(1, playing());
    let mut l16 = s.clone();
    l16.encoding = Encoding::L16;
    let acts = sim.found(&l16, 10);
    assert_eq!(joins(&acts), vec![&l16]);
    assert_eq!(leaves(&acts), 0);
    assert_eq!(sim.fine(1), Fine::Receiving);
}

/// A RAVENNA device's description is read once, when its session is listed: after a change only
/// SAP brings the new version, and the old one stands beside it.
#[test]
fn a_new_version_over_sap_is_followed_beside_the_old_description_of_a_ravenna_listing() {
    let ravenna = "ravenna 192.0.2.10 Desk Mix";
    let s = StreamInfo {
        channels: 4,
        ..stream("Desk Mix", "239.10.0.1", 5004)
    };
    let new = |change: fn(&mut StreamInfo)| {
        let mut new = s.clone();
        new.session_version = 2;
        change(&mut new);
        new
    };
    for next in [
        new(|s| s.channels = 2),
        new(|s| s.channels = 8),
        new(|s| s.encoding = Encoding::L16),
        new(|s| s.frames_per_packet = 6),
        new(|s| s.payload_type = 98),
        new(|s| s.destination = Ipv4Addr::new(239, 10, 0, 9)),
    ] {
        // Whichever was heard first, and whichever the subscription follows.
        for sap_first in [true, false] {
            let mut sim = sim(&[sub(1, "Desk Mix", None)]);
            if sap_first {
                sim.found(&s, 10);
                sim.found_as(&s, ravenna);
            } else {
                sim.found_as(&s, ravenna);
                sim.found(&s, 10);
            }
            sim.report(1, playing());
            assert_eq!(sim.fine(1), Fine::Receiving);
            let acts = sim.found(&next, 10);
            assert_eq!(joins(&acts), vec![&next], "SAP first: {sap_first}");
            // Off and on again: the new one, not what the listing still says.
            sim.report(1, playing());
            let mut off = sub(1, "Desk Mix", Some(&next));
            off.enabled = false;
            sim.upsert(&off);
            let acts = sim.upsert(&sub(1, "Desk Mix", Some(&next)));
            assert_eq!(joins(&acts), vec![&next], "SAP first: {sap_first}");
            // Listed anew, the listing may be the newer one.
            sim.report(1, playing());
            let third = StreamInfo {
                session_version: 3,
                channels: 6,
                ..next.clone()
            };
            let acts = sim.found_as(&third, ravenna);
            assert_eq!(joins(&acts), vec![&third], "SAP first: {sap_first}");
        }
    }
    // Too few channels for the map: the first plays on, and it says which is not sent.
    let mut sim = sim(&[sub(1, "Desk Mix", None)]);
    sim.found(&s, 10);
    sim.found_as(&s, ravenna);
    sim.report(1, playing());
    let acts = sim.found(&new(|s| s.channels = 1), 10);
    assert_eq!((leaves(&acts), joins(&acts).len()), (0, 1));
    assert_eq!(sim.fine(1), Fine::Receiving);
    assert_eq!(sim.r.state(1).unwrap().not_sent, [2]);
}

/// Rule 8: packets that are not as described are not "receiving": a format mismatch, until the new
/// description is joined, or they are as described again; and missing when they stop.
#[test]
fn packets_that_are_not_as_described_are_said_until_the_new_description_comes() {
    let old = stream("Desk Mix", "239.10.0.1", 5004);
    let misread = |ms| Report {
        misread_ms: Some(ms),
        ..playing()
    };
    let new = StreamInfo {
        session_version: 2,
        channels: 6,
        ..old.clone()
    };
    for told in [true, false] {
        let mut sim = sim(&[sub(1, "Desk Mix", Some(&old))]);
        sim.found(&old, 10);
        sim.report(1, playing());
        assert_eq!(sim.r.follows(1), Some("sap 192.0.2.10 1"));
        sim.report(1, misread(MISREAD_MS - 1));
        assert_eq!(sim.fine(1), Fine::Receiving, "it may come at once");
        let acts = sim.report(1, misread(MISREAD_MS));
        assert_eq!(said(&acts, 1), Some(MISREAD));
        assert_eq!((sim.fine(1), leaves(&acts)), (Fine::FormatMismatch, 0));
        for ms in 1..60 {
            let mut acts = sim.at(ms * 100);
            acts.extend(sim.report(1, misread(MISREAD_MS + ms * 100)));
            assert!(acts.is_empty(), "{acts:?}");
        }
        if told {
            assert_eq!(joins(&sim.found(&new, 10)), vec![&new]);
        }
        sim.report(1, playing());
        assert_eq!(sim.fine(1), Fine::Receiving);
        // They stop while they are misread: missing, 2 s later.
        sim.report(1, misread(MISREAD_MS));
        sim.report(1, silent_for(600));
        sim.at(9_000);
        assert_eq!(sim.fine(1), Fine::Missing);
    }
}

/// Rule 8: a sender away for longer than it takes to be missing comes back in another format: its
/// packets come, so it is not "missing", and what it says anew is followed.
#[test]
fn a_sender_that_comes_back_in_another_format_is_not_missing() {
    let old = stream("Desk Mix", "239.10.0.1", 5004);
    let new = StreamInfo {
        session_id: 2,
        channels: 6,
        ..old.clone()
    };
    let mut sim = sim(&[sub(1, "Desk Mix", Some(&old))]);
    sim.found_as(&old, "ravenna 192.0.2.10 A");
    sim.report(1, playing());
    sim.at(5_000);
    assert_eq!(sim.fine(1), Fine::Missing);
    let misread = |ms| Report {
        misread_ms: Some(ms),
        playing: false,
        ..playing()
    };
    sim.report(1, misread(0));
    let acts = sim.report(1, misread(MISREAD_MS));
    assert_eq!(said(&acts, 1), Some(MISREAD));
    assert_eq!(sim.fine(1), Fine::FormatMismatch);
    assert_eq!(
        joins(&sim.found_as(&new, "ravenna 192.0.2.10 B")),
        vec![&new]
    );
    sim.report(1, playing());
    assert_eq!(sim.fine(1), Fine::Receiving);
}

/// Rule 8: what is announced by then can't be played either: it is left, with the reason.
#[test]
fn packets_misread_and_a_description_that_cannot_be_played() {
    let old = stream("Desk Mix", "239.10.0.1", 5004);
    let new = StreamInfo {
        session_id: 2,
        sample_rate: 96_000,
        ..old.clone()
    };
    let mut sim = sim(&[]);
    sim.found_as(&old, "ravenna 192.0.2.10 A");
    sim.upsert(&sub(1, "Desk Mix", Some(&old)));
    sim.found_as(&new, "ravenna 192.0.2.10 B");
    sim.report(1, playing());
    let misread = Report {
        misread_ms: Some(MISREAD_MS),
        ..playing()
    };
    let acts = sim.report(1, misread);
    assert_eq!((leaves(&acts), sim.fine(1)), (1, Fine::FormatMismatch));
    assert!(said(&acts, 1)
        .unwrap()
        .contains("format mismatch: 96000 Hz"));
}

/// Rule 8: a device lists its stream anew under another name, in another format, and its old listing
/// is still held: what comes is not as that one says, so the newer is followed; an older one is not.
#[test]
fn a_newer_listing_is_followed_when_packets_are_not_as_the_old_one_says() {
    let old = stream("Desk Mix", "239.10.0.1", 5004);
    let new = StreamInfo {
        session_id: 2,
        channels: 6,
        ..old.clone()
    };
    let misread = Report {
        misread_ms: Some(MISREAD_MS),
        ..playing()
    };
    let keys = ["ravenna 192.0.2.10 A", "ravenna 192.0.2.10 B"];
    for newer in [true, false] {
        let mut sim = sim(&[]);
        if !newer {
            sim.found_as(&new, keys[1]);
        }
        sim.found_as(&old, keys[0]);
        sim.upsert(&sub(1, "Desk Mix", Some(&old)));
        if newer {
            sim.found_as(&new, keys[1]);
        }
        sim.report(1, playing());
        assert_eq!(sim.r.follows(1), Some(keys[0]));
        let mut asked = sim.r.described_by(1);
        asked.sort();
        assert_eq!(asked, keys, "each is read again");
        let acts = sim.report(1, misread.clone());
        if !newer {
            assert!(joins(&acts).is_empty());
            continue;
        }
        assert_eq!(joins(&acts), vec![&new]);
        assert_eq!(sim.r.follows(1), Some(keys[1]));
        sim.report(1, playing());
        assert_eq!(sim.fine(1), Fine::Receiving);
        // Wrong too: it stays, and does not go back and forth.
        for _ in 0..5 {
            assert!(joins(&sim.report(1, misread.clone())).is_empty());
            assert_eq!(sim.fine(1), Fine::FormatMismatch);
        }
    }
}

/// A sender that is back at once with another media clock offset is joined anew: read with the old
/// one it would be silent. One that names no PTP clock is not read by it, and plays on.
#[test]
fn a_new_media_clock_offset_is_joined_again() {
    let old = stream("Desk Mix", "239.10.0.1", 5004);
    let new = StreamInfo {
        session_version: 2,
        media_clock_offset: Some(900_000_000),
        ..old.clone()
    };
    let mut sim = sim(&[sub(1, "Desk Mix", Some(&old))]);
    sim.found(&old, 10);
    sim.report(1, playing());
    let acts = sim.found(&new, 10);
    assert_eq!((leaves(&acts), joins(&acts)), (0, vec![&new]));
    // Another announcer's of that name does not move what plays.
    let other = StreamInfo {
        media_clock_offset: Some(5),
        ..new.clone()
    };
    sim.report(1, playing());
    assert!(joins(&sim.found(&other, 11)).is_empty());
    let own_clock = |s: &StreamInfo| StreamInfo {
        ref_clock: RefClock::Local,
        ..s.clone()
    };
    let mut sim = self::sim(&[sub(1, "Desk Mix", Some(&own_clock(&old)))]);
    sim.found(&own_clock(&old), 10);
    sim.report(1, playing());
    assert!(joins(&sim.found(&own_clock(&new), 10)).is_empty());
}

/// A send loses channels that a subscription uses: those left play, and it is said which are
/// missing, until they come back. With none left it is silent, and says why.
#[test]
fn a_stream_that_loses_channels_plays_what_is_left_and_says_what_is_missing() {
    let of = |channels, session_version| StreamInfo {
        channels,
        session_version,
        ..stream("Desk Mix", "239.10.0.1", 5004)
    };
    let mut a = sub(1, "Desk Mix", None);
    let entry = |(output, channel): (u16, u16)| MapEntry { output, channel };
    a.map = [(1, 1), (2, 2), (3, 3), (4, 4), (5, 4)].map(entry).into();
    let mut sim = sim(&[a.clone()]);
    sim.found(&of(4, 1), 10);
    sim.report(1, playing());
    assert!(!sim.flags(1).channels_missing);
    for (channels, version, gone, line) in [
        (
            2,
            2,
            vec![3, 4],
            "channels 3 and 4 are not sent now: playing the others",
        ),
        (
            3,
            3,
            vec![4],
            "channel 4 is not sent now: playing the others",
        ),
        (8, 4, vec![], "all its channels are sent"),
        (
            1,
            5,
            vec![2, 3, 4],
            "channels 2, 3 and 4 are not sent now: playing the others",
        ),
    ] {
        let next = of(channels, version);
        let acts = sim.found(&next, 10);
        assert_eq!((leaves(&acts), joins(&acts)), (0, vec![&next]));
        let said = said(&acts, 1).unwrap();
        assert!(said.ends_with(line), "{said}");
        // Whatever is missing, the numbers may stand for other channels now.
        let changed = format!("its sender sends {channels} channels now, before ");
        assert!(said.starts_with(&changed), "{said}");
        sim.report(1, playing());
        assert_eq!(sim.fine(1), Fine::Receiving);
        assert_eq!(sim.r.state(1).unwrap().not_sent, gone);
        assert_eq!(sim.flags(1).channels_missing, !gone.is_empty());
    }
    // A person takes the outputs off what is gone: nothing is missing.
    a.map.truncate(1);
    let acts = sim.upsert(&a);
    assert_eq!(said(&acts, 1), Some("all its channels are sent"));
    // An output on what is not there alone: nothing to play.
    a.map = vec![entry((1, 2))];
    let acts = sim.upsert(&a);
    assert_eq!((leaves(&acts), sim.fine(1)), (1, Fine::FormatMismatch));
    assert_eq!(said(&acts, 1), Some("format mismatch: channel 2 of 1"));
    assert!(!sim.flags(1).channels_missing);
    // And back.
    let back = of(2, 6);
    assert_eq!(joins(&sim.found(&back, 10)), vec![&back]);
    sim.report(1, playing());
    assert_eq!(sim.fine(1), Fine::Receiving);
    // Silent, nothing is said to play.
    a.map.push(entry((2, 7)));
    sim.upsert(&a);
    assert!(sim.flags(1).channels_missing);
    sim.at(10_000);
    assert_eq!(sim.fine(1), Fine::Missing);
    assert!(!sim.flags(1).channels_missing);
}

/// It started again with the same session and counts its versions anew: what it says now stands,
/// also where nothing was heard of it for so long that its announcement had timed out.
#[test]
fn a_sender_that_started_again_with_a_lower_version_is_followed() {
    let ravenna = "ravenna 192.0.2.10 Desk Mix";
    let old = StreamInfo {
        session_version: 7,
        channels: 4,
        ..stream("Desk Mix", "239.10.0.1", 5004)
    };
    let now = StreamInfo {
        session_version: 1,
        channels: 2,
        ..old.clone()
    };
    for timed_out in [false, true] {
        let mut sim = sim(&[sub(1, "Desk Mix", None)]);
        sim.found(&old, 10);
        sim.found_as(&old, ravenna);
        sim.report(1, playing());
        if timed_out {
            assert_eq!(joins(&sim.lost(10)).len(), 0);
        }
        let acts = sim.found(&now, 10);
        assert_eq!(joins(&acts), vec![&now], "timed out: {timed_out}");
        // And the next version of it, and the listing read again.
        sim.report(1, playing());
        let next = StreamInfo {
            session_version: 2,
            channels: 8,
            ..old.clone()
        };
        let acts = sim.found(&next, 10);
        assert_eq!(joins(&acts), vec![&next], "timed out: {timed_out}");
        assert_eq!(joins(&sim.found_as(&next, ravenna)).len(), 0);
    }
    // A listing read a moment before the change, and told after it, is not taken for that.
    let mut sim = sim(&[sub(1, "Desk Mix", None)]);
    let next = StreamInfo {
        session_version: 8,
        channels: 2,
        ..old.clone()
    };
    sim.found(&next, 10);
    sim.report(1, playing());
    let acts = sim.found_as(&old, ravenna);
    assert_eq!((joins(&acts).len(), leaves(&acts)), (0, 0), "{acts:?}");
}

/// The key of what host `by` announces in the name of host 10, with its session.
fn forged_key(by: u8) -> String {
    format!("{} by 192.0.2.{by}", key(10, 1))
}

/// Rule 25: a packet sent from another address than the one it names changes nothing for a device
/// that announces or lists itself, whatever it gives, and its going neither.
#[test]
fn a_sap_packet_in_the_name_of_a_device_changes_nothing() {
    let s = StreamInfo {
        session_version: 5,
        ..stream("Desk Mix", "239.10.0.1", 5004)
    };
    let forged = |change: fn(&mut StreamInfo)| {
        let mut forged = s.clone();
        change(&mut forged);
        forged
    };
    for forged in [
        forged(|s| (s.session_version, s.channels) = (9, 1)),
        forged(|s| (s.session_version, s.channels) = (1, 1)),
        forged(|s| s.channels = 1),
        forged(|s| (s.session_version, s.channels) = (9, 8)),
        forged(|s| (s.session_version, s.destination) = (9, Ipv4Addr::new(239, 10, 0, 66))),
        forged(|s| (s.session_version, s.destination) = (1, Ipv4Addr::new(239, 10, 0, 66))),
        forged(|s| (s.session_version, s.name) = (9, "Vox".into())),
        forged(|s| (s.session_version, s.source) = (9, Some(Ipv4Addr::new(192, 0, 2, 66)))),
    ] {
        for own in [key(10, 1), "ravenna 192.0.2.10 Desk Mix".to_string()] {
            for forged_first in [false, true] {
                let mut sim = sim(&[sub(1, "Desk Mix", Some(&s))]);
                if forged_first {
                    sim.found_as(&forged, &forged_key(66));
                }
                sim.found_as(&s, &own);
                sim.report(1, playing());
                let mut acts = sim.found_as(&forged, &forged_key(66));
                acts.extend(sim.report(1, playing()));
                assert_eq!(sim.fine(1), Fine::Receiving, "{forged:?}");
                assert!(!sim.flags(1).name_conflict);
                acts.extend(sim.lost_as(&forged_key(66)));
                assert_eq!((joins(&acts).len(), leaves(&acts)), (0, 0), "{acts:?}");
                // Its own announcement gone, and silent for a while: it waits where it was.
                sim.found_as(&forged, &forged_key(66));
                let mut acts = sim.lost_as(&own);
                for ms in (3_000..20_000).step_by(1_000) {
                    acts.extend(sim.at(ms));
                }
                assert_eq!((joins(&acts).len(), leaves(&acts)), (0, 0), "{acts:?}");
                sim.report(1, playing());
                assert_eq!(sim.fine(1), Fine::Receiving, "{forged:?}");
            }
        }
    }
}

/// Rule 25: a device that cannot announce itself, whose stream a gateway announces: it is played,
/// who announces it is said, and it is followed as that one says. What a second host says of it is
/// not followed, until a person routes it again; and its own word goes before both.
#[test]
fn a_stream_that_only_another_host_announces_is_played_and_followed() {
    let s = stream("Desk Mix", "239.10.0.1", 5004);
    let of = |version: u64, last: u8| StreamInfo {
        session_version: version,
        destination: Ipv4Addr::new(239, 10, 0, last),
        ..s.clone()
    };
    for stored in [None, Some(&s)] {
        let mut sim = sim(&[sub(1, "Desk Mix", stored)]);
        let acts = sim.found_as(&s, &forged_key(7));
        assert_eq!(joins(&acts).len(), usize::from(stored.is_none()));
        let said = said(&acts, 1).unwrap().to_string();
        assert!(
            said.contains("Desk Mix is announced by 192.0.2.7, for 192.0.2.10"),
            "{said}"
        );
        sim.report(1, playing());
        assert_eq!(sim.fine(1), Fine::Receiving);
        let next = of(2, 2);
        let acts = sim.found_as(&next, &forged_key(7));
        assert_eq!(joins(&acts), vec![&next], "it moves");
        sim.report(1, playing());
        let acts = sim.found_as(&of(3, 3), &forged_key(66));
        assert!(joins(&acts).is_empty());
        let line = "Desk Mix is announced by 192.0.2.66, for 192.0.2.10: not followed";
        assert!(self::said(&acts, 1).unwrap().contains(line));
        // The first says no more.
        let acts = sim.lost_as(&forged_key(7));
        assert!(joins(&acts).is_empty());
        sim.at(10_000);
        assert_eq!(sim.fine(1), Fine::Missing);
        let mut acts = sim.call(|r, now| r.accept(now, 1));
        acts.extend(sim.at(10_100));
        assert_eq!(
            joins(&acts).last(),
            Some(&&of(3, 3)),
            "a person means that one"
        );
        sim.report(1, playing());
        // The device itself, elsewhere, once this falls silent.
        sim.found(&of(4, 4), 10);
        let acts = sim.at(20_000);
        assert_eq!(joins(&acts), vec![&of(4, 4)]);
    }
}

/// Rules 8 and 25: a stream that only a gateway announces was changed while the engine was off. Its
/// packets say that the stored description is not right any more: the gateway's is taken then, and
/// no sooner; but none of another device, another address, or another device's audio.
#[test]
fn a_gateways_new_description_counts_once_the_packets_are_not_as_the_stored_one() {
    let s = stream("Desk Mix", "239.10.0.1", 5004);
    let own = Some(s.origin);
    let other = Ipv4Addr::new(192, 0, 2, 66);
    let four = || StreamInfo {
        session_version: 9,
        channels: 4,
        ..s.clone()
    };
    #[rustfmt::skip]
    let cases = [
        (four(), true),
        (StreamInfo { channels: 2, media_clock_offset: Some(77), ..four() }, true),
        (StreamInfo { session_id: 7, ..four() }, true),
        (StreamInfo { source: own, ..four() }, true),
        (StreamInfo { source: Some(other), ..four() }, false),
        (StreamInfo { origin: other, ..four() }, false),
        (StreamInfo { destination: Ipv4Addr::new(239, 10, 0, 66), ..four() }, false),
    ];
    for (new, right) in cases {
        for told_first in [true, false] {
            let mut sim = sim(&[sub(1, "Desk Mix", Some(&s))]);
            let mut acts = Vec::new();
            if told_first {
                acts = sim.found_as(&new, &forged_key(7));
            }
            acts.extend(sim.report(1, playing()));
            let misread = || Report {
                misread_ms: Some(MISREAD_MS),
                playing: false,
                ..playing()
            };
            assert!(joins(&acts).is_empty(), "its packets fit: {new:?}");
            let mut acts = sim.report(1, misread());
            if !told_first {
                assert_eq!(sim.fine(1), Fine::FormatMismatch);
                acts.extend(sim.found_as(&new, &forged_key(7)));
            }
            // (It is listened to first, with no filter: rule 21.)
            let open = |s: &StreamInfo| StreamInfo {
                source: None,
                ..s.clone()
            };
            let taken: Vec<_> = joins(&acts).into_iter().map(open).collect();
            let expected = if right { vec![open(&new)] } else { Vec::new() };
            assert_eq!(taken, expected, "{new:?}");
            // Once they are not as that says either, the device's own word goes before it.
            if right {
                sim.report(1, playing());
                assert_eq!(sim.fine(1), Fine::Receiving);
                let itself = StreamInfo {
                    session_version: 10,
                    ..s.clone()
                };
                let mut acts = sim.found(&itself, 10);
                acts.extend(sim.report(1, misread()));
                assert_eq!(joins(&acts), vec![&itself]);
            }
        }
    }
}

/// Rule 25: another device announced the name itself for a while. While it does, the gateway's
/// stream is said not to be followed; gone, that one is followed again, also where it is by then.
#[test]
fn a_gateway_is_followed_again_once_nobody_announces_the_name_itself() {
    let s = stream("Desk Mix", "239.10.0.1", 5004);
    let moved = StreamInfo {
        session_version: 2,
        destination: Ipv4Addr::new(239, 10, 0, 2),
        ..s.clone()
    };
    for while_there in [true, false] {
        let mut sim = sim(&[sub(1, "Desk Mix", None)]);
        sim.found_as(&s, &forged_key(7));
        sim.report(1, playing());
        let other = StreamInfo {
            origin: Ipv4Addr::new(192, 0, 2, 20),
            ..stream("Desk Mix", "239.10.0.3", 5004)
        };
        sim.found(&other, 20);
        assert_eq!(sim.fine(1), Fine::Receiving, "it plays on");
        if while_there {
            let acts = sim.found_as(&moved, &forged_key(7));
            let line = "Desk Mix is announced by 192.0.2.7, for 192.0.2.10: not followed";
            assert!(said(&acts, 1).unwrap().contains(line), "{acts:?}");
        }
        let mut acts = sim.lost(20);
        if !while_there {
            acts.extend(sim.found_as(&moved, &forged_key(7)));
        }
        acts.extend(sim.report(1, playing()));
        acts.extend(sim.at(5_000));
        assert_eq!(joins(&acts), vec![&moved], "{while_there}");
    }
}

/// Rule 25: the many announcements a host sends in others' names do not keep a stream's own out.
#[test]
fn announcements_for_others_make_room_for_a_streams_own() {
    let mut sim = sim(&[sub(1, "Desk Mix", None)]);
    sim.r.set_most(4);
    for n in 0..4 {
        let other = stream(&format!("Fake {n}"), "239.10.0.9", 5004);
        sim.found_as(&other, &format!("sap 192.0.2.{n} 1 by 192.0.2.66"));
    }
    let s = stream("Desk Mix", "239.10.0.1", 5004);
    assert_eq!(joins(&sim.found(&s, 10)), vec![&s]);
}

/// Two streams a host gives one session id are two: neither stands behind the other.
#[test]
fn two_streams_of_one_session_id_are_both_there() {
    let a = StreamInfo {
        session_version: 2,
        ..stream("Mix A", "239.10.0.1", 5004)
    };
    let b = StreamInfo {
        session_version: 5,
        ..stream("Mix B", "239.10.0.2", 5004)
    };
    let keys = |a: &str, b: &str| [a.to_string(), b.to_string()];
    for [key_a, key_b] in [
        keys("ravenna 192.0.2.10 Mix A", "ravenna 192.0.2.10 Mix B"),
        keys("ravenna 192.0.2.10 Mix A", "sap 192.0.2.10 1"),
        keys("sap 192.0.2.10 1", "ravenna 192.0.2.10 Mix B"),
    ] {
        let mut sim = sim(&[]);
        sim.found_as(&a, &key_a);
        sim.found_as(&b, &key_b);
        let mut acts = sim.upsert(&sub(1, "Mix A", None));
        acts.extend(sim.upsert(&sub(2, "Mix B", None)));
        assert_eq!(joins(&acts), vec![&a, &b], "{key_a}, {key_b}");
    }
}

/// A sender that changes its format and not its version, told by SAP alone.
#[test]
fn a_new_format_with_the_old_version_is_followed_beside_the_listing() {
    let ravenna = "ravenna 192.0.2.10 Desk Mix";
    let s = StreamInfo {
        channels: 4,
        ..stream("Desk Mix", "239.10.0.1", 5004)
    };
    let next = StreamInfo {
        channels: 2,
        ..s.clone()
    };
    let mut sim = sim(&[sub(1, "Desk Mix", None)]);
    sim.found(&s, 10);
    sim.found_as(&s, ravenna);
    sim.report(1, playing());
    let acts = sim.found(&next, 10);
    assert_eq!(joins(&acts), vec![&next]);
    // The listing read again since: what it says then is the newer.
    sim.report(1, playing());
    let acts = sim.found_as(&s, ravenna);
    assert_eq!(joins(&acts), vec![&s]);
}

/// Another host that gives the origin and session of a stream, and a higher version, is not it.
#[test]
fn another_host_cannot_give_a_new_version_of_a_stream_received() {
    let s = stream("Desk Mix", "239.10.0.1", 5004);
    let forged = StreamInfo {
        session_version: 9,
        channels: 1,
        ..s.clone()
    };
    for key in ["sap 192.0.2.66 1", "ravenna 192.0.2.66 Desk Mix"] {
        let mut sim = sim(&[sub(1, "Desk Mix", None)]);
        sim.found(&s, 10);
        sim.report(1, playing());
        let acts = sim.found_as(&forged, key);
        assert_eq!((joins(&acts).len(), leaves(&acts)), (0, 0), "{acts:?}");
        assert_eq!(sim.fine(1), Fine::Receiving);
    }
}

// Rules 3, 4 and 5 are rules 20 to 22 now: `whose` below.

// Rule 6

#[test]
fn two_claimants_stay_with_the_one_matching_the_stored_description() {
    let s = stream("Desk Mix", "239.10.0.1", 5004);
    let mut sim = sim(&[sub(1, "Desk Mix", Some(&s))]);
    sim.found(&s, 10);
    sim.report(1, playing());
    let other = stream("Desk Mix", "239.10.0.2", 5004);
    let acts = sim.found(&other, 20);
    assert!(joins(&acts).is_empty() && leaves(&acts) == 0, "{acts:?}");
    assert_eq!(sim.fine(1), Fine::Receiving);
    // Said, and flagged, once.
    assert!(sim.flags(1).name_conflict);
    assert!(said(&acts, 1).unwrap().starts_with("conflict"));
    // When the other goes, the flag does.
    let acts = sim.lost(20);
    assert!(!sim.flags(1).name_conflict);
    assert!(joins(&acts).is_empty());
}

#[test]
fn two_claimants_and_neither_matches_is_silence_and_conflict() {
    let s = stream("Desk Mix", "239.10.0.1", 5004);
    let a = stream("Desk Mix", "239.10.0.2", 5004);
    let b = stream("Desk Mix", "239.10.0.3", 5004);
    let mut sim = sim(&[sub(1, "Desk Mix", Some(&s))]);
    sim.found(&s, 10);
    sim.report(1, playing());
    sim.found(&a, 20);
    sim.found(&b, 30);

    // The one it knew is withdrawn while its packets still arrive: it stays (rule 10).
    let acts = sim.lost(10);
    assert!(joins(&acts).is_empty() && leaves(&acts) == 0, "{acts:?}");
    assert_eq!(sim.fine(1), Fine::Receiving);
    // Then it falls silent: two others claim the name and neither is the stored one.
    sim.now = 3_000;
    let acts = sim.report(1, silent_for(2_999));
    assert_eq!(leaves(&acts), 1, "{acts:?}");
    assert!(joins(&acts).is_empty());
    assert_eq!(sim.fine(1), Fine::Conflict);
    assert!(!sim.flags(1).name_conflict, "the fine state says it");

    let acts = sim.lost(20);
    assert_eq!(joins(&acts), vec![&b], "the survivor is joined");
    assert_eq!(remembers(&acts).len(), 1);
    assert_eq!(sim.fine(1), Fine::Found);
}

#[test]
fn a_new_subscription_to_a_name_two_sources_claim_is_a_conflict() {
    let mut sim = sim(&[]);
    let a = stream("Desk Mix", "239.10.0.2", 5004);
    let b = stream("Desk Mix", "239.10.0.3", 5004);
    sim.found(&a, 20);
    sim.found(&b, 30);
    let acts = sim.upsert(&sub(1, "Desk Mix", None));
    assert!(joins(&acts).is_empty());
    assert_eq!(sim.fine(1), Fine::Conflict);
}

#[test]
fn a_lone_claimant_elsewhere_while_packets_arrive_is_a_conflict_not_a_move() {
    // Joined from the stored description, audio flowing; nobody has announced it.
    let s = stream("Desk Mix", "239.10.0.1", 5004);
    let mut sim = sim(&[sub(1, "Desk Mix", Some(&s))]);
    sim.report(1, playing());
    let elsewhere = stream("Desk Mix", "239.10.0.66", 5004);
    let acts = sim.found(&elsewhere, 66);
    assert!(
        joins(&acts).is_empty() && leaves(&acts) == 0,
        "stolen: {acts:?}"
    );
    assert!(remembers(&acts).is_empty(), "{acts:?}");
    assert_eq!(sim.fine(1), Fine::Receiving);
    assert!(sim.flags(1).name_conflict);
    assert!(said(&acts, 1).unwrap().starts_with("conflict"));
}

#[test]
fn a_second_announcer_cannot_change_the_format_of_a_stream_received() {
    let s = stream("Desk Mix", "239.10.0.1", 5004);
    let mut sim = sim(&[sub(1, "Desk Mix", Some(&s))]);
    sim.found(&s, 10);
    sim.report(1, playing());
    // Another host announces the same name, address and port at 44.1 kHz.
    let slow = StreamInfo {
        sample_rate: 44_100,
        ..s.clone()
    };
    let acts = sim.found(&slow, 66);
    assert_eq!(leaves(&acts), 0, "silenced: {acts:?}");
    assert!(
        joins(&acts).is_empty() && remembers(&acts).is_empty(),
        "{acts:?}"
    );
    assert_eq!(sim.fine(1), Fine::Receiving);
    // Even once the real announcement is withdrawn while its packets still come.
    let acts = sim.lost(10);
    assert_eq!(leaves(&acts), 0, "silenced: {acts:?}");
    assert_eq!(sim.fine(1), Fine::Receiving);
}

#[test]
fn a_claimant_while_the_stream_is_silent_is_followed() {
    // Said in the README: with the sender silent, someone else taking the name looks like a move.
    let s = stream("Desk Mix", "239.10.0.1", 5004);
    let mut sim = sim(&[sub(1, "Desk Mix", Some(&s))]);
    sim.found(&s, 10);
    sim.report(1, playing());
    sim.now = 3_000;
    sim.report(1, silent_for(2_999));
    assert_eq!(sim.fine(1), Fine::Missing);
    let elsewhere = stream("Desk Mix", "239.10.0.66", 5004);
    let acts = sim.found(&elsewhere, 66);
    assert_eq!(joins(&acts), vec![&elsewhere], "{acts:?}");
}

// Rule 7

#[test]
fn a_stream_announced_again_at_a_new_address_is_left_and_joined_there() {
    // The announcer's new version replaces its old one: no withdrawal comes first.
    let s = stream("Desk Mix", "239.10.0.1", 5004);
    let mut sim = sim(&[sub(1, "Desk Mix", Some(&s))]);
    sim.found(&s, 10);
    sim.report(1, playing());
    let moved = StreamInfo {
        session_version: 2,
        ..stream("Desk Mix", "239.10.0.9", 5006)
    };
    let acts = sim.found(&moved, 10);
    assert!(matches!(acts[0], Action::Leave { id: 1 }), "{acts:?}");
    assert_eq!(joins(&acts), vec![&moved]);
    // Remembered once packets arrive at the new address, not before.
    assert!(remembers(&acts).is_empty(), "{acts:?}");
    assert_eq!(sim.fine(1), Fine::Found);
    assert!(said(&acts, 1).unwrap().contains("239.10.0.9:5006"));
    assert!(!sim.flags(1).name_conflict);
    let acts = sim.report(1, playing());
    assert_eq!(remembers(&acts).len(), 1, "{acts:?}");
}

#[test]
fn a_sender_back_from_a_new_address_is_followed_once_the_old_session_is_silent() {
    // It comes back with a new origin, so a new key, with no withdrawal of the old one.
    let s = stream("Desk Mix", "239.10.0.1", 5004);
    let mut sim = sim(&[sub(1, "Desk Mix", Some(&s))]);
    sim.found(&s, 10);
    sim.report(1, playing());
    let back = stream("Desk Mix", "239.10.0.9", 5004);
    let acts = sim.found(&back, 11);
    assert!(joins(&acts).is_empty(), "moved while receiving: {acts:?}");
    sim.now = 3_000;
    let acts = sim.report(1, silent_for(2_999));
    assert_eq!(joins(&acts), vec![&back], "{acts:?}");
    assert_eq!(leaves(&acts), 1);
}

/// A session joined and running, with no packet heard yet.
fn never_heard() -> Report {
    Report {
        packet_age_ms: None,
        playing: false,
        ..playing()
    }
}

#[test]
fn two_silent_announcers_are_tried_in_turn_at_most_every_thirty_seconds_and_nothing_is_saved() {
    // A main and a spare both announce the name before a show; neither sends.
    let a = stream("Desk Mix", "239.10.0.1", 5004);
    let b = stream("Desk Mix", "239.10.0.2", 5004);
    let mut sim = sim(&[sub(1, "Desk Mix", Some(&a))]);
    sim.found(&a, 10);
    sim.found(&b, 20);
    let mut join_times = Vec::new();
    let mut remembered = 0;
    let mut lines = Vec::new();
    for ms in (500..=300_000).step_by(500) {
        let mut acts = sim.at(ms);
        acts.extend(sim.report(1, never_heard()));
        if ms % 1_000 == 0 {
            // Something else on the network changes (Paradiso's directory reports a new
            // version, never a mere repeat).
            let other = StreamInfo {
                session_version: ms,
                ..stream("Other Mix", "239.10.0.40", 5004)
            };
            acts.extend(sim.found(&other, 40));
        }
        join_times.extend(std::iter::repeat_n(ms, joins(&acts).len()));
        remembered += remembers(&acts).len();
        lines.extend(said(&acts, 1).map(str::to_string));
    }
    assert_eq!(remembered, 0, "nothing written to the patch: {lines:?}");
    assert!(join_times.len() >= 3, "it does try both: {join_times:?}");
    assert!(join_times.len() <= 11, "{join_times:?}");
    // The first move and the first return are at once; after them, at most one every 30 s.
    assert!(join_times[0] < 3_000, "{join_times:?}");
    assert!(join_times[1] < 6_000, "{join_times:?}");
    for pair in join_times[1..].windows(2) {
        assert!(pair[1] - pair[0] >= REJOIN_MISSING_MS, "{join_times:?}");
    }
    for address in ["239.10.0.1:5004", "239.10.0.2:5004"] {
        let moved = lines
            .iter()
            .filter(|l| l.contains(&format!("moved to {address}")))
            .count();
        assert!(moved <= 1, "{address}: {lines:?}");
    }
    let back = lines
        .iter()
        .filter(|l| l.contains("back to 239.10.0.1:5004"))
        .count();
    assert_eq!(back, 1, "{lines:?}");
    assert!(lines.len() <= 8, "{lines:?}");
    assert_eq!(sim.fine(1), Fine::Missing);
}

#[test]
fn a_live_sender_back_after_a_gap_is_played_again_within_seconds_beside_a_silent_rival() {
    // A sends; B announces the name and never sends. A stops for 3 s.
    let a = stream("Desk Mix", "239.10.0.1", 5004);
    let b = stream("Desk Mix", "239.10.0.2", 5004);
    let mut sim = sim(&[sub(1, "Desk Mix", Some(&a))]);
    sim.found(&a, 10);
    sim.report(1, playing());
    sim.found(&b, 20);
    let mut joined = Vec::new();
    let mut lines = Vec::new();
    let mut back_at = None;
    for ms in (500..=60_000).step_by(500) {
        let mut acts = sim.at(ms);
        let at_a = sim.r.subs[&1]
            .joined
            .as_ref()
            .is_some_and(|j| same_address(&j.stream, &a));
        let rep = match (at_a, ms >= 3_000) {
            (true, true) => playing(),
            (true, false) => silent_for(ms),
            (false, _) => never_heard(),
        };
        acts.extend(sim.report(1, rep));
        joined.extend(joins(&acts).into_iter().cloned());
        lines.extend(said(&acts, 1).map(str::to_string));
        if at_a && sim.fine(1) == Fine::Receiving && ms > 500 {
            back_at.get_or_insert(ms);
        }
    }
    // It tried B (A was silent), found B silent, and went back to A at once, not after 30 s.
    assert_eq!(joined, vec![b.clone(), a.clone()], "{lines:?}");
    let back_at = back_at.expect("never played A again");
    assert!(back_at <= 8_000, "back at {back_at} ms: {lines:?}");
    assert!(
        lines.iter().any(|l| l.contains("back to 239.10.0.1:5004")),
        "{lines:?}"
    );
    assert_eq!(sim.fine(1), Fine::Receiving);
}

#[test]
fn a_move_to_a_sending_address_is_followed_at_once_and_remembered_when_audio_arrives() {
    let a = stream("Desk Mix", "239.10.0.1", 5004);
    let b = stream("Desk Mix", "239.10.0.2", 5004);
    let mut sim = sim(&[sub(1, "Desk Mix", Some(&a))]);
    sim.found(&a, 10);
    sim.report(1, playing());
    sim.found(&b, 20);
    // A falls silent: B is joined at once, and nothing is stored yet.
    sim.now = 3_000;
    let acts = sim.report(1, silent_for(2_999));
    assert_eq!(joins(&acts), vec![&b], "{acts:?}");
    assert!(remembers(&acts).is_empty(), "{acts:?}");
    assert!(said(&acts, 1).unwrap().contains("moved to 239.10.0.2:5004"));
    // B's packets arrive: it is remembered, once.
    sim.now = 3_500;
    let acts = sim.report(1, playing());
    assert_eq!(
        remembers(&acts),
        vec![&Action::Remember {
            id: 1,
            sdp: b.to_sdp(),
            identity: None,
            name: None,
            last_ptp: None,
        }]
    );
    assert_eq!(sim.fine(1), Fine::Receiving);
    sim.now = 4_000;
    assert!(remembers(&sim.report(1, playing())).is_empty());
}

#[test]
fn lost_removes_the_announcement_by_its_key_whatever_its_name() {
    // A RAVENNA device lists the session under a name its description does not use.
    let mut sim = sim(&[]);
    let a = stream("Channel One", "239.10.0.2", 5004);
    let b = stream("Channel One", "239.10.0.3", 5004);
    sim.found_as(&a, "ravenna 192.0.2.9 Studio Mix");
    sim.found(&b, 30);
    sim.upsert(&sub(1, "Channel One", None));
    assert_eq!(sim.fine(1), Fine::Conflict);
    let acts = sim.lost_as("ravenna 192.0.2.9 Studio Mix");
    assert_eq!(joins(&acts), vec![&b]);
    assert!(sim.lost_as("ravenna 192.0.2.9 Nothing").is_empty());
}

// Rule 17 (Paradiso's directory reports a session once, and again only for a new version:
// no repeats are delivered here)

#[test]
fn just_after_a_move_an_unrelated_announcement_does_not_send_it_back() {
    let a = stream("Desk Mix", "239.10.0.1", 5004);
    let b = stream("Desk Mix", "239.10.0.2", 5004);
    let mut sim = sim(&[sub(1, "Desk Mix", Some(&a))]);
    sim.found(&a, 10);
    sim.report(1, playing());
    sim.found(&b, 20);
    let mut lines = Vec::new();
    let mut all = Vec::new();
    // A falls silent: at 2.5 s it follows B.
    sim.now = 2_500;
    all.extend(sim.report(1, silent_for(2_500)));
    assert_eq!(joins(&all), vec![&b], "{all:?}");
    // At 3 s something unrelated is announced.
    sim.now = 3_000;
    all.extend(sim.found(&stream("Other Mix", "239.10.0.40", 5004), 40));
    all.extend(sim.report(1, never_heard()));
    sim.now = 4_000;
    all.extend(sim.at(4_000));
    // B starts sending at 5 s.
    sim.now = 5_000;
    all.extend(sim.report(1, playing()));
    for a in &all {
        if let Action::Say { id: 1, line } = a {
            lines.push(line.clone());
        }
    }
    assert_eq!(joins(&all), vec![&b], "sent back to A: {all:?}");
    assert_eq!(sim.fine(1), Fine::Receiving, "{lines:?}");
    let moved = lines.iter().filter(|l| l.contains("moved to")).count();
    assert_eq!(moved, 1, "{lines:?}");
    assert_eq!(
        remembers(&all),
        vec![&Action::Remember {
            id: 1,
            sdp: b.to_sdp(),
            identity: None,
            name: None,
            last_ptp: None,
        }]
    );
}

#[test]
fn a_second_session_of_one_name_from_one_host_does_not_interrupt_audio_received() {
    // Host 10 announces S1 at G1, which plays; then S2 of the same name at G2.
    let s1 = stream("Desk Mix", "239.10.0.1", 5004);
    let mut sim = sim(&[sub(1, "Desk Mix", Some(&s1))]);
    sim.found(&s1, 10);
    sim.report(1, playing());
    let s2 = StreamInfo {
        session_id: 2,
        ..stream("Desk Mix", "239.10.0.2", 5004)
    };
    let acts = sim.found(&s2, 10);
    assert!(joins(&acts).is_empty() && leaves(&acts) == 0, "{acts:?}");
    assert!(sim.flags(1).name_conflict);
    assert!(said(&acts, 1).unwrap().starts_with("conflict"));
    // G1 goes on sending; other announcements come and go: it is never interrupted.
    for ms in (500..=60_000).step_by(500) {
        sim.now = ms;
        let mut acts = sim.report(1, playing());
        acts.extend(sim.at(ms));
        if ms % 5_000 == 0 {
            let other = StreamInfo {
                session_version: ms,
                ..stream("Other Mix", "239.10.0.40", 5004)
            };
            acts.extend(sim.found(&other, 40));
        }
        assert!(
            joins(&acts).is_empty() && leaves(&acts) == 0,
            "{ms}: {acts:?}"
        );
    }
    assert_eq!(sim.fine(1), Fine::Receiving);
    assert!(sim.flags(1).name_conflict);
}

#[test]
fn a_second_session_of_one_name_from_one_host_is_followed_when_the_first_is_silent() {
    let s1 = stream("Desk Mix", "239.10.0.1", 5004);
    let mut sim = sim(&[sub(1, "Desk Mix", Some(&s1))]);
    sim.found(&s1, 10);
    sim.report(1, playing());
    sim.now = 2_500;
    sim.report(1, silent_for(2_500));
    assert_eq!(sim.fine(1), Fine::Missing);
    let s2 = StreamInfo {
        session_id: 2,
        ..stream("Desk Mix", "239.10.0.2", 5004)
    };
    let acts = sim.found(&s2, 10);
    assert_eq!(joins(&acts), vec![&s2], "{acts:?}");
    assert!(!sim.flags(1).name_conflict, "{acts:?}");
}

#[test]
fn a_sender_restarted_at_a_new_group_under_a_new_session_id_is_followed_with_no_conflict() {
    let s = stream("Desk Mix", "239.10.0.1", 5004);
    let mut sim = sim(&[sub(1, "Desk Mix", Some(&s))]);
    sim.found(&s, 10);
    sim.report(1, playing());
    // It restarts: a new session id and a new group, announced within a second of its last
    // packet; its old announcement is not withdrawn.
    let restarted = StreamInfo {
        session_id: 2,
        ..stream("Desk Mix", "239.10.0.7", 5004)
    };
    sim.now = 1_000;
    let acts = sim.found(&restarted, 10);
    assert!(
        joins(&acts).is_empty(),
        "audio was still arriving: {acts:?}"
    );
    // The old group is silent: the new one is followed, and no conflict is left.
    sim.now = 2_500;
    let acts = sim.report(1, silent_for(2_500));
    assert_eq!(joins(&acts), vec![&restarted], "{acts:?}");
    assert!(!sim.flags(1).name_conflict, "{acts:?}");
    sim.now = 3_000;
    let acts = sim.report(1, playing());
    assert!(acts
        .iter()
        .any(|a| matches!(a, Action::Remember { sdp, .. } if *sdp == restarted.to_sdp())));
    assert_eq!(sim.fine(1), Fine::Receiving);
    assert!(!sim.flags(1).name_conflict);
}

#[test]
fn a_newer_session_that_goes_gives_back_the_one_it_replaced() {
    // Host 10 announces S1 at G1. One packet claiming host 10 (a forged origin, or a sender that
    // came and went) announces S2 of the same name at G1, which replaces S1, and then goes.
    let s1 = stream("Desk Mix", "239.10.0.1", 5004);
    let mut sim = sim(&[]);
    sim.found(&s1, 10);
    let s2 = StreamInfo {
        session_id: 2,
        ..s1.clone()
    };
    sim.found(&s2, 10);
    sim.lost_as(&key(10, 2));
    // S1 is still announced (its repeats are not passed on): a subscription to it finds it.
    let acts = sim.upsert(&sub(1, "Desk Mix", None));
    assert_eq!(joins(&acts), vec![&s1], "{acts:?}");
    assert_eq!(sim.fine(1), Fine::Found);
}

#[test]
fn a_replaced_session_that_goes_is_not_given_back() {
    let s1 = stream("Desk Mix", "239.10.0.1", 5004);
    let mut sim = sim(&[]);
    sim.found(&s1, 10);
    let s2 = StreamInfo {
        session_id: 2,
        ..s1.clone()
    };
    sim.found(&s2, 10);
    // S1 times out while replaced, then S2 goes: nothing is left.
    sim.lost_as(&key(10, 1));
    sim.lost_as(&key(10, 2));
    let acts = sim.upsert(&sub(1, "Desk Mix", None));
    assert!(joins(&acts).is_empty(), "{acts:?}");
    assert_eq!(sim.fine(1), Fine::Missing);
}

#[test]
fn a_new_version_of_a_replaced_session_does_not_replace_the_newer_one() {
    // A new version keeps a session's rank: S1 stays replaced while S2 is announced.
    let s1 = stream("Desk Mix", "239.10.0.1", 5004);
    let mut sim = sim(&[]);
    sim.found(&s1, 10);
    let s2 = StreamInfo {
        session_id: 2,
        ..s1.clone()
    };
    sim.found(&s2, 10);
    let s1_again = StreamInfo {
        session_version: 2,
        ..s1.clone()
    };
    sim.found(&s1_again, 10);
    let acts = sim.upsert(&sub(1, "Desk Mix", None));
    assert_eq!(joins(&acts), vec![&s2], "{acts:?}");
    // S2 goes: S1, in its new version, is given back.
    let acts = sim.lost_as(&key(10, 2));
    assert!(
        leaves(&acts) == 0 && joins(&acts).is_empty(),
        "same address: {acts:?}"
    );
    let acts = sim.upsert(&sub(2, "Desk Mix", None));
    assert_eq!(joins(&acts), vec![&s1_again], "{acts:?}");
}

#[test]
fn a_sender_restarted_at_the_same_group_with_a_new_format_is_played_in_the_new_format() {
    let s = stream("Desk Mix", "239.10.0.1", 5004);
    let mut sim = sim(&[sub(1, "Desk Mix", Some(&s))]);
    sim.found(&s, 10);
    sim.report(1, playing());
    let restarted = StreamInfo {
        session_id: 2,
        channels: 8,
        ..s.clone()
    };
    let acts = sim.found(&restarted, 10);
    assert_eq!(joins(&acts), vec![&restarted], "{acts:?}");
    assert_eq!(leaves(&acts), 0, "restarted with a fade: {acts:?}");
    assert_eq!(remembers(&acts).len(), 1, "{acts:?}");
    assert!(!sim.flags(1).name_conflict);
    // Silent for a moment, it stays with the new format.
    sim.now = 3_000;
    let acts = sim.report(1, silent_for(2_999));
    assert!(joins(&acts).is_empty(), "{acts:?}");
}

#[test]
fn two_announcers_of_one_name_are_still_two_sources() {
    // Different hosts: rule 6 as before, whatever the session ids.
    let s = stream("Desk Mix", "239.10.0.1", 5004);
    let mut sim = sim(&[sub(1, "Desk Mix", Some(&s))]);
    sim.found(&s, 10);
    sim.report(1, playing());
    let other = StreamInfo {
        session_id: 2,
        origin: Ipv4Addr::new(192, 0, 2, 20),
        ..stream("Desk Mix", "239.10.0.2", 5004)
    };
    let acts = sim.found(&other, 20);
    assert!(joins(&acts).is_empty() && leaves(&acts) == 0, "{acts:?}");
    assert!(sim.flags(1).name_conflict);
    // The other host's withdrawal ends the conflict; nothing was replaced.
    let acts = sim.lost_as(&key(20, 2));
    assert!(!sim.flags(1).name_conflict, "{acts:?}");
    assert!(joins(&acts).is_empty(), "{acts:?}");
    let acts = sim.lost(10);
    assert!(
        joins(&acts).is_empty() && leaves(&acts) == 0,
        "rule 10: {acts:?}"
    );
}

#[test]
fn a_streak_ends_when_the_subscription_is_disabled() {
    let a = stream("Desk Mix", "239.10.0.1", 5004);
    let b = stream("Desk Mix", "239.10.0.2", 5004);
    let mut sim = sim(&[sub(1, "Desk Mix", Some(&a))]);
    sim.found(&a, 10);
    sim.report(1, playing());
    sim.found(&b, 20);
    sim.now = 2_500;
    let acts = sim.report(1, silent_for(2_500));
    assert_eq!(joins(&acts), vec![&b]);
    // Moved to B; disabled; enabled again 10 s later.
    let mut off = sub(1, "Desk Mix", Some(&a));
    off.enabled = false;
    sim.now = 3_000;
    sim.upsert(&off);
    sim.now = 13_000;
    let acts = sim.upsert(&sub(1, "Desk Mix", Some(&a)));
    assert_eq!(
        joins(&acts),
        vec![&a],
        "the stored one, by rule 6: {acts:?}"
    );
    // A is silent: B is tried at once, as the first move of a new streak.
    sim.now = 15_500;
    let acts = sim.at(15_500);
    assert_eq!(joins(&acts), vec![&b], "{acts:?}");
    assert!(said(&acts, 1).unwrap().contains("moved to"), "{acts:?}");
}

// Round 3: a pending move whose announcement moves or goes; first sightings rank sessions

/// Runs 120 s of ticks with no discovery event and checks the subscription still has a session.
fn stays_joined_for_two_minutes(sim: &mut Sim, id: u32) {
    let start = sim.now;
    for ms in (start + 500..=start + 120_000).step_by(500) {
        sim.at(ms);
        let sub = &sim.r.subs[&id];
        assert!(
            sub.joined.is_some(),
            "at {ms} ms, left with no session in {:?}",
            sub.state.fine
        );
    }
}

/// From now on only `sender` sends: within 60 s the subscription is receiving it.
fn received_when_it_sends(sim: &mut Sim, sender: &StreamInfo) {
    let start = sim.now;
    for ms in (start + 500..=start + 60_000).step_by(500) {
        sim.at(ms);
        let at_sender = sim.r.subs[&1]
            .joined
            .as_ref()
            .is_some_and(|j| same_address(&j.stream, sender));
        sim.report(1, if at_sender { playing() } else { never_heard() });
        if sim.fine(1) == Fine::Receiving {
            assert!(at_sender);
            return;
        }
    }
    panic!("never received {sender:?}: {:?}", sim.fine(1));
}

/// The reviewer's sequence up to the move to B at 2.5 s; B is announced by host 20.
fn moved_to_b() -> (Sim, StreamInfo, StreamInfo) {
    let a = stream("Desk Mix", "239.10.0.1", 5004);
    let b = stream("Desk Mix", "239.10.0.2", 5004);
    let mut sim = sim(&[sub(1, "Desk Mix", Some(&a))]);
    sim.found(&a, 10);
    sim.report(1, playing());
    sim.found(&b, 20);
    sim.now = 2_500;
    let acts = sim.report(1, silent_for(2_500));
    assert_eq!(joins(&acts), vec![&b]);
    (sim, a, b)
}

#[test]
fn a_pending_move_follows_its_own_announcement_to_a_new_address_at_once() {
    let (mut sim, _a, _b) = moved_to_b();
    // At 3 s host 20 puts the same session at C (a new version, the same key).
    let c = StreamInfo {
        session_version: 2,
        ..stream("Desk Mix", "239.10.0.3", 5004)
    };
    sim.now = 3_000;
    let acts = sim.found(&c, 20);
    assert_eq!(joins(&acts), vec![&c], "{acts:?}");
    assert_ne!(sim.fine(1), Fine::Conflict);
    // C sends: received there.
    sim.now = 3_500;
    let acts = sim.report(1, playing());
    assert_eq!(sim.fine(1), Fine::Receiving);
    assert!(acts
        .iter()
        .any(|a| matches!(a, Action::Remember { sdp, .. } if *sdp == c.to_sdp())));
}

#[test]
fn a_pending_move_whose_announcement_moved_and_stays_silent_goes_back_to_a() {
    let (mut sim, a, _b) = moved_to_b();
    let c = StreamInfo {
        session_version: 2,
        ..stream("Desk Mix", "239.10.0.3", 5004)
    };
    sim.now = 3_000;
    sim.found(&c, 20);
    assert_ne!(sim.fine(1), Fine::Conflict);
    stays_joined_for_two_minutes(&mut sim, 1);
    // A sends: it is received there once its turn comes.
    received_when_it_sends(&mut sim, &a);
}

#[test]
fn a_pending_move_whose_announcement_is_withdrawn_beside_two_others_goes_back_to_a() {
    let (mut sim, a, _b) = moved_to_b();
    let d = stream("Desk Mix", "239.10.0.4", 5004);
    sim.now = 3_000;
    let acts = sim.found(&d, 30);
    assert!(joins(&acts).is_empty(), "{acts:?}");
    sim.now = 3_500;
    let acts = sim.lost(20);
    // The first return to where the streak began is made at once.
    assert_eq!(joins(&acts), vec![&a], "{acts:?}");
    assert_ne!(sim.fine(1), Fine::Conflict, "{acts:?}");
    stays_joined_for_two_minutes(&mut sim, 1);
    received_when_it_sends(&mut sim, &a);
}

#[test]
fn a_pending_move_withdrawn_while_missing_goes_back_to_a() {
    let (mut sim, a, _b) = moved_to_b();
    let d = stream("Desk Mix", "239.10.0.4", 5004);
    sim.found(&d, 30);
    sim.now = 5_000;
    sim.at(5_000);
    assert_eq!(sim.fine(1), Fine::Missing);
    let acts = sim.lost(20);
    assert_eq!(joins(&acts), vec![&a], "back at once: {acts:?}");
    stays_joined_for_two_minutes(&mut sim, 1);
    received_when_it_sends(&mut sim, &a);
}

fn two_sessions_from_host_10() -> (Sim, StreamInfo, StreamInfo) {
    let s1 = stream("Desk Mix", "239.10.0.1", 5004);
    let mut sim = sim(&[sub(1, "Desk Mix", Some(&s1))]);
    sim.found(&s1, 10);
    sim.report(1, playing());
    let s2 = StreamInfo {
        session_id: 2,
        ..stream("Desk Mix", "239.10.0.2", 5004)
    };
    sim.found(&s2, 10);
    assert!(sim.flags(1).name_conflict);
    (sim, s1, s2)
}

/// After a restart: the stored S2 (host 10, id 2) is joined at start and sighted, then a
/// stale S1 from host 10 arrives.
fn restart_with_a_stale_session_after_the_stored_one() -> (Sim, StreamInfo, StreamInfo) {
    let s2 = StreamInfo {
        session_id: 2,
        ..stream("Desk Mix", "239.10.0.2", 5004)
    };
    let s1 = stream("Desk Mix", "239.10.0.1", 5004);
    let mut sim = sim(&[sub(1, "Desk Mix", Some(&s2))]);
    assert_eq!(joins(&sim.start), vec![&s2]);
    sim.found(&s2, 10);
    sim.now = 200;
    let acts = sim.found(&s1, 10);
    assert!(joins(&acts).is_empty(), "{acts:?}");
    (sim, s1, s2)
}

#[test]
fn a_stale_session_sighted_after_the_stored_one_does_not_take_it_over() {
    let (mut sim, s1, _s2) = restart_with_a_stale_session_after_the_stored_one();
    assert!(sim.flags(1).name_conflict);
    // S2 sends.
    for ms in (500..=60_000).step_by(500) {
        sim.now = ms;
        let mut acts = sim.report(1, playing());
        acts.extend(sim.at(ms));
        assert!(!joins(&acts).contains(&&s1), "{ms}: {acts:?}");
        assert_eq!(leaves(&acts), 0, "{ms}: {acts:?}");
    }
    assert_eq!(sim.fine(1), Fine::Receiving);
    assert!(sim.flags(1).name_conflict);
}

#[test]
fn a_stale_session_sighted_after_the_stored_one_is_followed_once_the_stored_one_is_missing() {
    let (mut sim, s1, _s2) = restart_with_a_stale_session_after_the_stored_one();
    let mut joined_at = None;
    for ms in (500..=10_000).step_by(500) {
        sim.now = ms;
        let mut acts = sim.report(1, never_heard());
        acts.extend(sim.at(ms));
        if joins(&acts).contains(&&s1) {
            joined_at.get_or_insert(ms);
        }
    }
    let at = joined_at.expect("S1 never followed");
    assert!(at > MISSING_AFTER_MS && at <= 3_000, "{at}");
    assert!(!sim.flags(1).name_conflict);
}

#[test]
fn a_subscription_in_format_mismatch_does_not_hold_the_old_session() {
    // A's map needs channel 8; host 10's S1 at X has 2 channels.
    let s1 = stream("Desk Mix", "239.10.0.1", 5004);
    let mut a = sub(1, "Desk Mix", Some(&s1));
    a.map = vec![MapEntry {
        output: 3,
        channel: 8,
    }];
    let mut sim = sim(&[a]);
    sim.found(&s1, 10);
    assert_eq!(sim.fine(1), Fine::FormatMismatch);
    // The sender is reconfigured and restarts as S2 at Y with 8 channels.
    let s2 = StreamInfo {
        session_id: 2,
        channels: 8,
        ..stream("Desk Mix", "239.10.0.9", 5004)
    };
    sim.now = 1_000;
    let acts = sim.found(&s2, 10);
    assert_eq!(joins(&acts), vec![&s2], "{acts:?}");
    sim.now = 1_500;
    sim.report(1, playing());
    assert_eq!(sim.fine(1), Fine::Receiving);
}

#[test]
fn a_subscription_with_no_outputs_does_not_hold_the_old_session() {
    let s1 = stream("Desk Mix", "239.10.0.1", 5004);
    let mut a = sub(1, "Desk Mix", Some(&s1));
    a.map.clear();
    let mut sim = sim(&[a]);
    sim.found(&s1, 10);
    assert_eq!(sim.fine(1), Fine::NoOutputs);
    let s2 = StreamInfo {
        session_id: 2,
        ..stream("Desk Mix", "239.10.0.9", 5004)
    };
    sim.now = 1_000;
    sim.found(&s2, 10);
    // B, to the same name with nothing stored.
    let acts = sim.upsert(&sub(2, "Desk Mix", None));
    assert_eq!(joins(&acts), vec![&s2], "{acts:?}");
    sim.now = 1_500;
    sim.report(2, playing());
    assert_eq!(sim.fine(2), Fine::Receiving);
    assert!(!sim.flags(2).name_conflict);
}

#[test]
fn a_new_subscription_joined_to_the_old_session_is_not_left_in_conflict_by_the_restart() {
    // B joins S1 with nothing stored; before any audio, the sender restarts as S2 elsewhere.
    let s1 = stream("Desk Mix", "239.10.0.1", 5004);
    let mut sim = sim(&[sub(2, "Desk Mix", None)]);
    sim.found(&s1, 10);
    assert_eq!(sim.fine(2), Fine::Found);
    let s2 = StreamInfo {
        session_id: 2,
        ..stream("Desk Mix", "239.10.0.9", 5004)
    };
    sim.now = 1_000;
    sim.found(&s2, 10);
    for ms in (1_500..=10_000).step_by(500) {
        sim.at(ms);
        let on_s2 = sim.r.subs[&2]
            .joined
            .as_ref()
            .is_some_and(|j| same_address(&j.stream, &s2));
        sim.report(2, if on_s2 { playing() } else { never_heard() });
    }
    assert_eq!(sim.fine(2), Fine::Receiving);
    assert!(!sim.flags(2).name_conflict);
}

#[test]
fn a_new_version_of_the_session_received_does_not_retire_the_other() {
    let (mut sim, s1, s2) = two_sessions_from_host_10();
    let s1v2 = StreamInfo {
        session_version: 2,
        ..s1.clone()
    };
    let acts = sim.found(&s1v2, 10);
    assert!(joins(&acts).is_empty() && leaves(&acts) == 0, "{acts:?}");
    sim.now = 2_500;
    let acts = sim.report(1, silent_for(2_500));
    assert_eq!(joins(&acts), vec![&s2], "{acts:?}");
}

#[test]
fn a_new_version_of_the_other_session_restarts_nothing_and_it_is_followed_later() {
    let (mut sim, _s1, s2) = two_sessions_from_host_10();
    let s2v2 = StreamInfo {
        session_version: 2,
        ..s2.clone()
    };
    let acts = sim.found(&s2v2, 10);
    assert!(joins(&acts).is_empty() && leaves(&acts) == 0, "{acts:?}");
    assert_eq!(sim.fine(1), Fine::Receiving);
    sim.now = 2_500;
    let acts = sim.report(1, silent_for(2_500));
    assert_eq!(joins(&acts), vec![&s2v2], "{acts:?}");
}

#[test]
fn a_different_name_from_the_same_host_is_never_replaced() {
    let s1 = stream("Desk Mix", "239.10.0.1", 5004);
    let mut sim = sim(&[sub(1, "Desk Mix", None)]);
    sim.found(&s1, 10);
    assert_eq!(sim.fine(1), Fine::Found);
    let spare = StreamInfo {
        session_id: 3,
        ..stream("Spare Mix", "239.10.0.3", 5004)
    };
    let acts = sim.found(&spare, 10);
    assert!(leaves(&acts) == 0, "{acts:?}");
    assert!(sim.r.sources.iter().any(|s| s.key == key(10, 1)));
}

#[test]
fn a_session_from_another_host_never_replaces_a_silent_one() {
    // A is announced by host 10 and silent; host 20 announces the name with another id.
    let a = stream("Desk Mix", "239.10.0.1", 5004);
    let mut sim = sim(&[sub(1, "Desk Mix", Some(&a))]);
    sim.found(&a, 10);
    sim.now = 2_500;
    sim.at(2_500);
    assert_eq!(sim.fine(1), Fine::Missing);
    let b = StreamInfo {
        session_id: 2,
        ..stream("Desk Mix", "239.10.0.2", 5004)
    };
    sim.found(&b, 20);
    assert!(
        sim.r.sources.iter().any(|s| s.key == key(10, 1)),
        "host 10's source was replaced by host 20's"
    );
}

// Rule 16

#[test]
fn sources_past_the_most_held_are_not_looked_at_and_said_once() {
    let mut sim = sim(&[sub(1, "Desk Mix", None)]);
    for n in 0..MAX_SOURCES {
        let other = stream(&format!("Flood {n}"), "239.10.0.5", 5004);
        sim.found_as(&other, &format!("flood {n}"));
    }
    let s = stream("Desk Mix", "239.10.0.1", 5004);
    let acts = sim.found(&s, 10);
    assert!(joins(&acts).is_empty(), "{acts:?}");
    assert!(matches!(&acts[..], [Action::Say { id: 0, line }] if line.contains("2304")));
    assert!(sim.found(&s, 11).is_empty(), "said once");
    // A source already held is still taken; one that goes makes room.
    sim.lost_as("flood 3");
    assert_eq!(joins(&sim.found(&s, 10)), vec![&s]);
    // One that goes and comes at the edge is not said each time; full again after many went, it is.
    let says = |acts: &[Action]| acts.iter().any(|a| matches!(a, Action::Say { id: 0, .. }));
    sim.lost_as("flood 4");
    let (a, b) = (
        stream("A", "239.10.0.6", 5004),
        stream("B", "239.10.0.7", 5004),
    );
    assert!(!says(&sim.found_as(&a, "a")) && !says(&sim.found_as(&b, "b")));
    for n in 10..10 + MAX_SOURCES / 10 + 1 {
        sim.lost_as(&format!("flood {n}"));
    }
    for n in 0..MAX_SOURCES / 10 + 1 {
        assert!(!says(&sim.found_as(&a, &format!("again {n}"))));
    }
    assert!(says(&sim.found_as(&b, "b")));
}

/// As many as discovery tells of have room here, on every device: one turned away would not be told
/// again. (The two constants of discovery are held against its own in the engine's tests.)
#[test]
fn whoever_discovery_holds_is_looked_at() {
    use crate::profile::{Profile, RAVENNA_SESSIONS};
    for profile in [Profile::Ordinary, Profile::Small] {
        let mut sim = sim(&[sub(1, "Desk Mix", None)]);
        sim.r.set_most(profile.heard());
        for n in 0..profile.announced() * 5 / 4 + RAVENNA_SESSIONS - 1 {
            let other = stream(&format!("Flood {n}"), "239.10.0.5", 5004);
            sim.found_as(&other, &format!("flood {n}"));
        }
        let s = stream("Desk Mix", "239.10.0.1", 5004);
        assert_eq!(joins(&sim.found(&s, 10)), vec![&s], "{profile:?}");
    }
}

// Rule 8

#[test]
fn a_wrong_sample_rate_is_a_format_mismatch_until_a_sighting_fits() {
    let s = stream("Desk Mix", "239.10.0.1", 5004);
    let mut sim = sim(&[sub(1, "Desk Mix", Some(&s))]);
    let slow = StreamInfo {
        sample_rate: 44_100,
        ..s.clone()
    };
    let acts = sim.found(&slow, 10);
    assert_eq!(leaves(&acts), 1);
    assert!(joins(&acts).is_empty());
    assert!(remembers(&acts).is_empty());
    assert_eq!(sim.fine(1), Fine::FormatMismatch);
    assert_eq!(said(&acts, 1), Some("format mismatch: 44100 Hz"));

    let acts = sim.found(&s, 10);
    assert_eq!(joins(&acts), vec![&s]);
    assert_eq!(sim.fine(1), Fine::Found);
}

#[test]
fn a_map_with_no_channel_of_the_stream_is_a_format_mismatch() {
    let mono = StreamInfo {
        channels: 1,
        ..stream("Desk Mix", "239.10.0.1", 5004)
    };
    let mut s = sub(1, "Desk Mix", None);
    s.map.remove(0);
    let mut sim = sim(&[s.clone()]);
    let acts = sim.found(&mono, 10);
    assert!(joins(&acts).is_empty());
    assert_eq!(sim.fine(1), Fine::FormatMismatch);
    assert!(said(&acts, 1).unwrap().starts_with("format mismatch"));

    // Remapped to channel 1 only: it fits.
    s.map[0].channel = 1;
    let acts = sim.upsert(&s);
    assert_eq!(joins(&acts), vec![&mono]);
    assert_eq!(sim.fine(1), Fine::Found);
}

// Rule 9

#[test]
fn missing_after_two_seconds_and_back_when_audio_plays() {
    let s = stream("Desk Mix", "239.10.0.1", 5004);
    let mut sim = sim(&[sub(1, "Desk Mix", Some(&s))]);
    sim.now = 1_000;
    sim.report(1, playing());
    sim.now = 3_000;
    assert!(
        sim.report(1, silent_for(MISSING_AFTER_MS)).is_empty(),
        "2 s is not yet missing"
    );
    sim.now = 3_001;
    let acts = sim.report(1, silent_for(MISSING_AFTER_MS + 1));
    assert_eq!(sim.fine(1), Fine::Missing);
    assert_eq!(said(&acts, 1), Some("missing"));
    assert_eq!(leaves(&acts), 0);
    assert!(
        sim.at(10_000).is_empty(),
        "the session stays joined, said once"
    );

    sim.now = 13_000;
    let acts = sim.report(1, playing());
    assert_eq!(sim.fine(1), Fine::Receiving);
    assert_eq!(said(&acts, 1), Some("receiving again after 12 s"));
    assert!(joins(&acts).is_empty(), "heard with no discovery");
}

#[test]
fn packets_without_audio_played_are_still_missing() {
    let s = stream("Desk Mix", "239.10.0.1", 5004);
    let mut sim = sim(&[sub(1, "Desk Mix", Some(&s))]);
    sim.report(1, playing());
    sim.now = 2_500;
    sim.report(1, silent_for(2_500));
    assert_eq!(sim.fine(1), Fine::Missing);
    sim.now = 3_000;
    assert!(sim
        .report(
            1,
            Report {
                playing: false,
                ..playing()
            }
        )
        .is_empty());
    assert_eq!(sim.fine(1), Fine::Missing);
}

#[test]
fn no_packets_within_two_seconds_of_a_join_is_missing() {
    let s = stream("Desk Mix", "239.10.0.1", 5004);
    let mut sim = sim(&[sub(1, "Desk Mix", Some(&s))]);
    assert!(sim.at(MISSING_AFTER_MS).is_empty());
    let acts = sim.at(MISSING_AFTER_MS + 1);
    assert_eq!(sim.fine(1), Fine::Missing);
    assert_eq!(said(&acts, 1), Some("missing"));
    assert!(sim.at(5_000).is_empty(), "said once");
}

// Rule 10

#[test]
fn losing_the_announcement_while_audio_flows_changes_nothing() {
    let s = stream("Desk Mix", "239.10.0.1", 5004);
    let mut sim = sim(&[sub(1, "Desk Mix", Some(&s))]);
    sim.found(&s, 10);
    sim.report(1, playing());
    assert!(sim.lost(10).is_empty());
    sim.now = 30_000;
    assert!(sim.report(1, playing()).is_empty());
    assert_eq!(sim.fine(1), Fine::Receiving);
}

// Rule 11

#[test]
fn a_failed_session_is_said_once_and_retried_every_five_seconds() {
    let s = stream("Desk Mix", "239.10.0.1", 5004);
    let mut sim = sim(&[sub(1, "Desk Mix", Some(&s))]);
    sim.report(1, playing());
    sim.now = 100;
    let failing = Report {
        failed: Some("socket closed".into()),
        ..playing()
    };
    let acts = sim.report(1, failing.clone());
    assert_eq!(said(&acts, 1), Some("failed: socket closed"));
    assert!(joins(&acts).is_empty());
    sim.now = 200;
    assert!(
        said(&sim.report(1, failing.clone()), 1).is_none(),
        "said once"
    );

    assert!(joins(&sim.at(100 + RETRY_MS - 1)).is_empty());
    assert_eq!(joins(&sim.at(100 + RETRY_MS)), vec![&s]);
    assert!(joins(&sim.at(100 + RETRY_MS + 1)).is_empty());
    assert_eq!(joins(&sim.at(100 + 2 * RETRY_MS)), vec![&s]);

    sim.now = 100 + 2 * RETRY_MS + 10;
    sim.report(1, playing());
    assert!(
        joins(&sim.at(100 + 5 * RETRY_MS)).is_empty(),
        "healthy: no more retries"
    );
}

/// A person routes it elsewhere: it may well play there, and is joined at once.
#[test]
fn a_new_map_ends_the_wait_of_a_failed_session() {
    let s = stream("Desk Mix", "239.10.0.1", 5004);
    let mut one = sub(1, "Desk Mix", Some(&s));
    let mut sim = sim(&[one.clone()]);
    let failing = Report {
        failed: Some("output 7 is not on this device, which has 2".into()),
        ..playing()
    };
    sim.now = 100;
    sim.report(1, failing);
    sim.now = 200;
    one.map[0].output += 1;
    let acts = sim.r.upsert(sim.now, &one);
    assert_eq!(joins(&acts), vec![&s]);
    assert!(joins(&sim.at(199 + RETRY_MS)).is_empty(), "then as ever");
}

// Rule 12

#[test]
fn a_lock_arriving_on_the_stream_clock_rejoins_on_ptp() {
    let s = stream("Desk Mix", "239.10.0.1", 5004);
    let mut stored = sub(1, "Desk Mix", Some(&s));
    stored.last_ptp = false;
    let mut sim = sim(&[stored]);
    let on_own_clock = Report {
        ptp: Some(false),
        ptp_locked: false,
        ptp_usable: false,
        stream_clock_why: Some(StreamClockWhy::NoLock),
        ..playing()
    };
    let acts = sim.report(1, on_own_clock.clone());
    assert!(sim.flags(1).stream_clock);
    assert!(joins(&acts).is_empty());

    sim.now = 4_000;
    let acts = sim.report(
        1,
        Report {
            ptp_locked: true,
            ptp_usable: true,
            ..on_own_clock.clone()
        },
    );
    assert!(acts.contains(&Action::Join {
        id: 1,
        stream: s.clone(),
        second: None,
        wait_for_ptp_ms: 0,
        stream_clock: false,
        listen: true,
        watch: false,
        from: Default::default(),
        over_running: false,
    }));
    // Not stored on hope: only once a session runs on PTP.
    assert!(remembers(&acts).is_empty(), "{acts:?}");
    // The new session is on PTP, and that is stored.
    sim.now = 4_100;
    let acts = sim.report(1, playing());
    assert!(!sim.flags(1).stream_clock);
    assert!(acts.contains(&Action::Remember {
        id: 1,
        sdp: s.to_sdp(),
        identity: None,
        name: None,
        last_ptp: Some(true),
    }));
}

#[test]
fn a_lock_too_noisy_to_use_neither_restarts_nor_is_stored() {
    let s = stream("Desk Mix", "239.10.0.1", 5004);
    let mut stored = sub(1, "Desk Mix", Some(&s));
    stored.last_ptp = false;
    let mut sim = sim(&[stored]);
    // Over Wi-Fi: locked, but too noisy, so the session runs on the stream's clock.
    let noisy = Report {
        ptp: Some(false),
        ptp_locked: true,
        ptp_usable: false,
        stream_clock_why: Some(StreamClockWhy::NoisyLock),
        ..playing()
    };
    for ms in (0..20_000).step_by(1_000) {
        sim.now = ms;
        let acts = sim.report(1, noisy.clone());
        assert!(joins(&acts).is_empty(), "restarted at {ms}: {acts:?}");
        assert!(remembers(&acts).is_empty(), "stored at {ms}: {acts:?}");
    }
    // Started without a lock, then a lock comes that is too noisy: no restart either.
    let mut sim2 = self::sim(&[sub(2, "Desk Mix", Some(&s))]);
    let without = Report {
        ptp_locked: false,
        stream_clock_why: Some(StreamClockWhy::NoLock),
        ..noisy.clone()
    };
    sim2.report(2, without);
    let acts = sim2.report(2, noisy);
    assert!(joins(&acts).is_empty(), "{acts:?}");
}

#[test]
fn a_lost_lock_is_holdover_and_after_a_minute_the_stream_clock() {
    let s = stream("Desk Mix", "239.10.0.1", 5004);
    let mut sim = sim(&[sub(1, "Desk Mix", Some(&s))]);
    sim.report(1, playing());
    sim.now = 1_000;
    let unlocked = Report {
        ptp_locked: false,
        ..playing()
    };
    let acts = sim.report(1, unlocked.clone());
    assert!(sim.flags(1).clock_holdover);
    assert_eq!(said(&acts, 1), Some("clock holdover"));
    assert!(joins(&acts).is_empty());
    assert_eq!(sim.fine(1), Fine::Receiving, "keeps playing");

    // Packets keep coming (a report each second), with the clock still unlocked.
    for ms in (2_000..=60_000).step_by(1_000) {
        sim.now = ms;
        assert!(sim.report(1, unlocked.clone()).is_empty(), "at {ms}");
    }
    sim.now = 1_000 + 60_000 - 1;
    assert!(joins(&sim.report(1, unlocked.clone())).is_empty());
    sim.now = 1_000 + 60_000;
    let acts = sim.report(1, unlocked.clone());
    assert!(acts.contains(&Action::Join {
        id: 1,
        stream: s.clone(),
        second: None,
        wait_for_ptp_ms: 0,
        stream_clock: true,
        listen: true,
        watch: false,
        from: Default::default(),
        over_running: false,
    }));
    assert!(acts.contains(&Action::Remember {
        id: 1,
        sdp: s.to_sdp(),
        identity: None,
        name: None,
        last_ptp: Some(false),
    }));
    assert!(!sim.flags(1).clock_holdover);
}

#[test]
fn a_lock_that_returns_ends_holdover() {
    let s = stream("Desk Mix", "239.10.0.1", 5004);
    let mut sim = sim(&[sub(1, "Desk Mix", Some(&s))]);
    sim.report(1, playing());
    sim.report(
        1,
        Report {
            ptp_locked: false,
            ..playing()
        },
    );
    sim.now = 5_000;
    let acts = sim.report(1, playing());
    assert!(!sim.flags(1).clock_holdover);
    assert!(said(&acts, 1).is_some());
    for ms in (6_000..=120_000).step_by(1_000) {
        sim.now = ms;
        assert!(joins(&sim.report(1, playing())).is_empty(), "at {ms}");
    }
}

#[test]
fn a_new_grandmaster_is_flagged_for_ten_seconds() {
    let s = stream("Desk Mix", "239.10.0.1", 5004);
    let mut sim = sim(&[sub(1, "Desk Mix", Some(&s))]);
    sim.report(1, playing());
    sim.now = 1_000;
    let acts = sim.report(
        1,
        Report {
            grandmaster_changed: true,
            ..playing()
        },
    );
    assert!(sim.flags(1).clock_changed);
    assert_eq!(said(&acts, 1), Some("clock changed"));
    sim.now = 10_999;
    assert!(sim.report(1, playing()).is_empty());
    assert!(sim.flags(1).clock_changed);
    sim.now = 11_000;
    let acts = sim.report(1, playing());
    assert!(!sim.flags(1).clock_changed);
    assert!(said(&acts, 1).is_some());
}

// Rule 13

#[test]
fn disabled_leaves_and_reenabled_joins() {
    let s = stream("Desk Mix", "239.10.0.1", 5004);
    let mut stored = sub(1, "Desk Mix", Some(&s));
    let mut sim = sim(&[stored.clone()]);
    stored.enabled = false;
    let acts = sim.upsert(&stored);
    assert_eq!(acts[0], Action::Leave { id: 1 });
    assert_eq!(sim.fine(1), Fine::Disabled);
    assert_eq!(said(&acts, 1), Some("disabled"));
    assert!(sim.upsert(&stored).is_empty());
    stored.enabled = true;
    assert_eq!(joins(&sim.upsert(&stored)), vec![&s]);
    assert_eq!(sim.fine(1), Fine::Found);
}

#[test]
fn a_subscription_with_no_outputs_left_is_left() {
    let s = stream("Desk Mix", "239.10.0.1", 5004);
    let mut stored = sub(1, "Desk Mix", Some(&s));
    let mut sim = sim(&[stored.clone()]);
    stored.map.clear();
    let acts = sim.upsert(&stored);
    assert_eq!(leaves(&acts), 1);
    assert_eq!(sim.fine(1), Fine::NoOutputs);
}

#[test]
fn no_device_leaves_all_and_its_return_joins_again() {
    let a = stream("Desk Mix", "239.10.0.1", 5004);
    let b = stream("Stage Mix", "239.10.0.2", 5004);
    let subs = [sub(1, "Desk Mix", Some(&a)), sub(2, "Stage Mix", Some(&b))];
    let mut sim = sim(&subs);
    let acts = sim.device(false);
    assert_eq!(leaves(&acts), 2);
    assert_eq!(sim.fine(1), Fine::NoOutputDevice);
    assert_eq!(sim.fine(2), Fine::NoOutputDevice);
    assert_eq!(said(&acts, 1), Some("no output device"));
    assert!(sim.device(false).is_empty());
    let acts = sim.device(true);
    assert_eq!(joins(&acts), vec![&a, &b]);
    assert_eq!(sim.fine(1), Fine::Found);

    let sim = sim_with_device(&subs, false);
    assert!(joins(&sim.start).is_empty());
    assert_eq!(sim.fine(2), Fine::NoOutputDevice);
}

#[test]
fn a_removed_subscription_is_left() {
    let s = stream("Desk Mix", "239.10.0.1", 5004);
    let mut sim = sim(&[sub(1, "Desk Mix", Some(&s))]);
    let acts = sim.call(|r, now| r.remove(now, 1));
    assert_eq!(acts, vec![Action::Leave { id: 1 }]);
    assert!(sim.r.state(1).is_none());
}

// Rule 14

/// Subscription 1 to `first`, with a second path described as `second` (None: no description).
fn two_paths(first: &StreamInfo, second: Option<&StreamInfo>) -> Subscription {
    let mut two = sub(1, &first.name, Some(first));
    two.redundant_set = 7;
    two.paths.push(PathEntry {
        endpoint: 2,
        sdp: second.map(StreamInfo::to_sdp),
    });
    two
}

fn seconds(acts: &[Action]) -> Vec<Option<&StreamInfo>> {
    acts.iter()
        .filter_map(|a| match a {
            Action::Join { second, .. } => Some(second.as_ref()),
            _ => None,
        })
        .collect()
}

/// Both paths played; whether each brings the stream.
fn on_paths(first: bool, second: bool) -> Report {
    let state = |on| {
        if on {
            PathState::Active
        } else {
            PathState::Silent
        }
    };
    on_states(state(first), state(second))
}

fn on_states(first: PathState, second: PathState) -> Report {
    Report {
        second_path: SecondPath::Played {
            paths: [first, second],
        },
        ..playing()
    }
}

#[test]
fn a_second_path_is_joined_with_the_first() {
    let s = stream("Desk Mix", "239.10.0.1", 5004);
    let other = stream("Desk Mix", "239.20.0.1", 5004);
    let mut sim = sim(&[two_paths(&s, Some(&other))]);
    assert_eq!(joins(&sim.start), vec![&s]);
    assert_eq!(seconds(&sim.start), vec![Some(&other)]);
    assert!(!sim.flags(1).second_path_not_played);
    assert!(sim.upsert(&two_paths(&s, Some(&other))).is_empty());
    sim.report(1, on_paths(true, true));
    let flags = sim.flags(1);
    assert!(!flags.second_path_not_played && !flags.first_path_down && !flags.second_path_down);
    assert_eq!(sim.fine(1), Fine::Receiving);
}

#[test]
fn a_second_path_that_cannot_be_read_is_flagged_and_the_first_is_joined_alone() {
    let s = stream("Desk Mix", "239.10.0.1", 5004);
    let mut sim = sim(&[two_paths(&s, None)]);
    assert_eq!(joins(&sim.start), vec![&s]);
    assert_eq!(seconds(&sim.start), vec![None]);
    assert!(sim.flags(1).second_path_not_played);
    assert!(said(&sim.start, 1)
        .unwrap()
        .contains("second path not played: its description cannot be read"));
    assert!(sim.upsert(&two_paths(&s, None)).is_empty(), "said once");
}

#[test]
fn a_second_path_the_runner_cannot_take_is_flagged_until_it_is_played() {
    let s = stream("Desk Mix", "239.10.0.1", 5004);
    let other = stream("Desk Mix", "239.20.0.1", 5004);
    let mut sim = sim(&[two_paths(&s, Some(&other))]);
    let refused = Report {
        second_path: SecondPath::NotPlayed("leg 2 differs from the first in its channels".into()),
        ..playing()
    };
    let acts = sim.report(1, refused.clone());
    assert!(sim.flags(1).second_path_not_played);
    assert!(said(&acts, 1)
        .unwrap()
        .contains("second path not played: leg 2 differs from the first in its channels"));
    assert!(sim.report(1, refused).is_empty(), "said once");
    let acts = sim.report(1, on_paths(true, true));
    assert!(!sim.flags(1).second_path_not_played);
    assert_eq!(said(&acts, 1), Some("second path played"));
    // A report without a session changes nothing of it.
    let held = Report {
        joined: false,
        packet_age_ms: None,
        playing: false,
        second_path: SecondPath::None,
        ..playing()
    };
    sim.report(1, held);
    assert!(!sim.flags(1).second_path_not_played);
}

#[test]
fn a_path_that_brings_nothing_for_a_second_is_down_and_back_at_once() {
    let s = stream("Desk Mix", "239.10.0.1", 5004);
    let other = stream("Desk Mix", "239.20.0.1", 5004);
    let mut sim = sim(&[two_paths(&s, Some(&other))]);
    sim.report(1, on_paths(true, true));
    sim.now = 1_000;
    sim.report(1, on_paths(true, false));
    sim.now = 1_000 + PATH_DOWN_MS - 1;
    sim.report(1, on_paths(true, false));
    assert!(!sim.flags(1).second_path_down, "not before PATH_DOWN_MS");
    sim.now = 1_000 + PATH_DOWN_MS;
    let acts = sim.report(1, on_paths(true, false));
    assert!(sim.flags(1).second_path_down);
    assert_eq!(said(&acts, 1), Some("path 2 down"));
    assert_eq!(sim.fine(1), Fine::Receiving, "the stream is still received");
    // Neither path bringing it is the stream missing, not a path: the flags stay as they were.
    sim.now = 3_000;
    assert!(sim.report(1, on_paths(false, false)).is_empty());
    assert!(sim.flags(1).second_path_down);
    sim.now = 3_050;
    let acts = sim.report(1, on_paths(true, true));
    assert!(!sim.flags(1).second_path_down);
    assert_eq!(said(&acts, 1), Some("path 2 back"));
    // The first path down, a blip shorter than PATH_DOWN_MS says nothing.
    sim.now = 4_000;
    sim.report(1, on_paths(false, true));
    sim.now = 4_500;
    assert!(sim.report(1, on_paths(true, true)).is_empty());
    sim.now = 5_000;
    sim.report(1, on_paths(false, true));
    sim.now = 5_000 + PATH_DOWN_MS;
    let acts = sim.report(1, on_paths(false, true));
    assert!(sim.flags(1).first_path_down && !sim.flags(1).second_path_down);
    assert_eq!(said(&acts, 1), Some("path 1 down"));
    // The second going down brings the first back at once; the second is down only after
    // PATH_DOWN_MS.
    sim.now = 7_000;
    sim.report(1, on_paths(true, false));
    sim.now = 7_000 + PATH_DOWN_MS;
    let acts = sim.report(1, on_paths(true, false));
    assert!(!sim.flags(1).first_path_down);
    assert!(sim.flags(1).second_path_down);
    assert!(said(&acts, 1).unwrap().contains("path 2 down"));
    // Leaving ends the watch, and says so.
    let mut off = two_paths(&s, Some(&other));
    off.enabled = false;
    let acts = sim.upsert(&off);
    assert_eq!(leaves(&acts), 1);
    assert!(!sim.flags(1).second_path_down);
    assert!(said(&acts, 1).unwrap().contains("path 2 no longer watched"));
}

#[test]
fn a_second_path_added_or_removed_while_joined_joins_again() {
    let s = stream("Desk Mix", "239.10.0.1", 5004);
    let other = stream("Desk Mix", "239.20.0.1", 5004);
    let one = sub(1, "Desk Mix", Some(&s));
    let mut sim = sim(std::slice::from_ref(&one));
    assert_eq!(seconds(&sim.start), vec![None]);
    sim.report(1, playing());
    let acts = sim.upsert(&two_paths(&s, Some(&other)));
    assert_eq!(joins(&acts), vec![&s]);
    assert_eq!(seconds(&acts), vec![Some(&other)]);
    sim.report(1, on_paths(true, false));
    sim.now = PATH_DOWN_MS;
    sim.report(1, on_paths(true, false));
    assert!(sim.flags(1).second_path_down);
    // Removed: joined again on the first alone, its flags gone with it.
    let acts = sim.upsert(&one);
    assert_eq!(seconds(&acts), vec![None]);
    assert!(!sim.flags(1).second_path_down);
    assert_eq!(said(&acts, 1), Some("second path removed"));
    assert!(sim.upsert(&one).is_empty());
}

#[test]
fn the_second_path_takes_its_format_from_the_first_and_its_address_from_the_stored_one() {
    let s = stream("Desk Mix", "239.10.0.1", 5004);
    // Stored when the sender had another offset, payload type and name; only its address is used.
    let old = StreamInfo {
        name: "Old Desk Mix".into(),
        media_clock_offset: Some(1234),
        payload_type: 98,
        ..stream("Desk Mix", "239.20.0.1", 5006)
    };
    let sim = sim(&[two_paths(&s, Some(&old))]);
    let expect = StreamInfo {
        destination: "239.20.0.1".parse().unwrap(),
        port: 5006,
        ..s.clone()
    };
    assert_eq!(seconds(&sim.start), vec![Some(&expect)]);
    assert!(!sim.flags(1).second_path_not_played);
}

impl Sim {
    /// An `a=group:DUP` announcement by host 10 of `first` and `second`.
    fn found_dup(&mut self, first: &StreamInfo, second: &StreamInfo) -> Vec<Action> {
        let sighting = Sighting {
            keywords: None,
            stream: first.clone(),
            key: key(10, first.session_id),
            heard_from: None,
            second: Some(second.clone()),
            addresses: Vec::new(),
        };
        self.call(|r, now| r.found(now, sighting))
    }
}

#[test]
fn the_announced_second_path_is_followed_and_stored_once_it_brings_the_stream() {
    let s = stream("Desk Mix", "239.10.0.1", 5004);
    let stored = stream("Desk Mix", "239.20.0.1", 5004);
    let mut sim = sim(&[two_paths(&s, Some(&stored))]);
    sim.report(1, on_paths(true, true));
    // The sender restarts: a new version, the first section where it was, the second at a new
    // group and with a new offset on both.
    let first = StreamInfo {
        session_version: 2,
        media_clock_offset: Some(99),
        ..s.clone()
    };
    let moved = StreamInfo {
        session_version: 2,
        media_clock_offset: Some(99),
        ..stream("Desk Mix", "239.30.0.1", 5004)
    };
    let acts = sim.found_dup(&first, &moved);
    assert_eq!(seconds(&acts), vec![Some(&moved)], "{acts:?}");
    // Not stored on hope: only once the second path brings the stream.
    assert!(!acts
        .iter()
        .any(|a| matches!(a, Action::RememberSecond { .. })));
    let acts = sim.report(1, on_paths(true, false));
    assert!(!acts
        .iter()
        .any(|a| matches!(a, Action::RememberSecond { .. })));
    let acts = sim.report(1, on_paths(true, true));
    assert_eq!(
        acts.iter()
            .filter(
                |a| matches!(a, Action::RememberSecond { id: 1, sdp } if *sdp == moved.to_sdp())
            )
            .count(),
        1,
        "{acts:?}"
    );
    assert!(
        sim.report(1, on_paths(true, true)).is_empty(),
        "stored once"
    );
    // The same announcement again changes nothing.
    assert!(seconds(&sim.found_dup(&first, &moved)).is_empty());
    // A subscription with one path does not take an announced second.
    let one = sub(2, "Stage Mix", None);
    let mut sim = self::sim(&[one]);
    let stage = stream("Stage Mix", "239.40.0.1", 5004);
    let acts = sim.found_dup(&stage, &stream("Stage Mix", "239.41.0.1", 5004));
    assert_eq!(seconds(&acts), vec![None]);
}

#[test]
fn a_new_version_of_the_announced_second_path_joins_again_only_when_its_reception_changes() {
    let s = stream("Desk Mix", "239.10.0.1", 5004);
    let stored = stream("Desk Mix", "239.20.0.1", 5004);
    let mut sim = sim(&[two_paths(&s, Some(&stored))]);
    sim.report(1, on_paths(true, true));
    let announced = stream("Desk Mix", "239.30.0.1", 5004);
    assert_eq!(
        seconds(&sim.found_dup(&s, &announced)),
        vec![Some(&announced)]
    );
    sim.report(1, on_paths(true, true));
    // The sender redescribes for a new grandmaster: a new version and reference clock on both
    // sections, nothing a receiver of either path needs. No join again.
    let other_gm = RefClock::Ptp {
        grandmaster: ClockIdentity([0x02, 0, 0, 0xff, 0xfe, 0, 0, 0x02]),
        domain: 0,
    };
    let bump = |st: &StreamInfo| StreamInfo {
        session_version: 2,
        ref_clock: other_gm.clone(),
        ..st.clone()
    };
    let acts = sim.found_dup(&bump(&s), &bump(&announced));
    assert!(joins(&acts).is_empty(), "{acts:?}");
    assert_eq!(leaves(&acts), 0, "{acts:?}");
    // A new group for the second path does join again, there.
    let moved = StreamInfo {
        session_version: 3,
        ..bump(&stream("Desk Mix", "239.31.0.1", 5004))
    };
    let acts = sim.found_dup(
        &StreamInfo {
            session_version: 3,
            ..bump(&s)
        },
        &moved,
    );
    assert_eq!(seconds(&acts), vec![Some(&moved)], "{acts:?}");
}

#[test]
fn a_remap_after_the_second_path_was_stored_only_feeds_again() {
    let s = stream("Desk Mix", "239.10.0.1", 5004);
    let stored = stream("Desk Mix", "239.20.0.1", 5004);
    let mut sim = sim(&[two_paths(&s, Some(&stored))]);
    sim.report(1, on_paths(true, true));
    let announced = stream("Desk Mix", "239.30.0.1", 5004);
    sim.found_dup(&s, &announced);
    let acts = sim.report(1, on_paths(true, true));
    let sdp = acts
        .iter()
        .find_map(|a| match a {
            Action::RememberSecond { sdp, .. } => Some(sdp.clone()),
            _ => None,
        })
        .expect("stored");
    // The patch as Core holds it after storing, then a controller's remap.
    let mut patched = two_paths(&s, Some(&stored));
    patched.paths[1].sdp = Some(sdp);
    patched.map = vec![MapEntry {
        output: 2,
        channel: 1,
    }];
    let acts = sim.upsert(&patched);
    assert_eq!(
        acts.iter()
            .filter(|a| matches!(a, Action::Refeed { id: 1 }))
            .count(),
        1,
        "{acts:?}"
    );
    assert!(joins(&acts).is_empty(), "{acts:?}");
}

#[test]
fn a_path_that_disagrees_is_said_so() {
    let s = stream("Desk Mix", "239.10.0.1", 5004);
    let other = stream("Desk Mix", "239.20.0.1", 5004);
    let mut sim = sim(&[two_paths(&s, Some(&other))]);
    sim.report(1, on_paths(true, true));
    sim.now = 100;
    sim.report(1, on_states(PathState::Active, PathState::Disagrees));
    sim.now = 100 + PATH_DOWN_MS;
    let acts = sim.report(1, on_states(PathState::Active, PathState::Disagrees));
    assert!(sim.flags(1).second_path_down);
    assert_eq!(
        said(&acts, 1),
        Some("path 2 down: what it brings disagrees with path 1")
    );
}

#[test]
fn a_rename_keeps_the_second_path() {
    let s = stream("Desk Mix", "239.10.0.1", 5004);
    let other = stream("Desk Mix", "239.20.0.1", 5004);
    let mut sim = sim(&[two_paths(&s, Some(&other))]);
    let mut renamed = two_paths(&s, Some(&other));
    renamed.name = "Desk Mix B".into();
    renamed.paths[0].sdp = Some(
        StreamInfo {
            name: "Desk Mix B".into(),
            ..s.clone()
        }
        .to_sdp(),
    );
    sim.upsert(&renamed);
    assert!(!sim.flags(1).second_path_not_played);
}

// Rule 15

#[test]
fn a_call_that_changes_nothing_returns_nothing() {
    let s = stream("Desk Mix", "239.10.0.1", 5004);
    let stored = with_identity(
        sub(1, "Desk Mix", Some(&s)),
        "from=192.0.2.10;session=192.0.2.10/1;by=announcement",
    );
    let mut sim = sim(&[stored.clone(), sub(2, "Stage Mix", None)]);
    sim.found(&s, 10);
    sim.report(1, playing());
    sim.now = 500;
    assert!(sim.at(500).is_empty());
    assert!(sim.report(1, playing()).is_empty());
    assert!(sim.found(&s, 10).is_empty());
    assert!(sim.upsert(&stored).is_empty());
    assert!(sim.device(true).is_empty());
    assert!(sim.lost(99).is_empty());
    assert!(sim.report(9, playing()).is_empty());
    // Counters and delay are read through state(), not announced (two resyncs: fewer than
    // rule 18's three).
    let acts = sim.report(
        1,
        Report {
            delay_ms: Some(3.5),
            counters: [1, 2, 3, 2],
            ..playing()
        },
    );
    assert!(acts.is_empty(), "{acts:?}");
    let state = sim.r.state(1).unwrap();
    assert_eq!(state.delay_ms, Some(3.5));
    assert_eq!(state.counters, [1, 2, 3, 2]);
    assert_eq!(state.last_heard_unix_ms, None);
}

#[test]
fn a_change_of_state_and_flag_together_is_one_changed_and_one_say() {
    let known = with_identity(
        sub(1, "Desk Mix", None),
        "session=192.0.2.99/7;by=announcement",
    );
    let mut sim = sim(&[known]);
    sim.found(&stream("Desk Mix", "239.10.0.1", 5004), 10);
    let mut heard = silent_for(0);
    (heard.packet_age_ms, heard.look.number) = (None, 1);
    heard.look.paths[0] = vec![Heard {
        from: Ipv4Addr::new(192, 0, 2, 10),
        packets: 100,
        ssrc: 1,
        sequence: 1,
        timestamp: 48,
    }];
    sim.report(1, heard);
    let acts = sim.report(1, playing());
    assert_eq!(sim.fine(1), Fine::Receiving);
    assert!(sim.flags(1).unit_replaced);
    let line = said(&acts, 1).unwrap();
    assert!(
        line.contains("receiving") && line.contains("unit replaced"),
        "{line}"
    );
}

// Fix round 1: clock state belongs to one session.

#[test]
fn holdover_does_not_survive_a_new_session() {
    let s = stream("Desk Mix", "239.10.0.1", 5004);
    let mut sim = sim(&[sub(1, "Desk Mix", Some(&s))]);
    sim.report(1, playing());
    sim.now = 1_000;
    sim.report(
        1,
        Report {
            ptp_locked: false,
            ..playing()
        },
    );
    assert!(sim.flags(1).clock_holdover);
    sim.now = 2_000;
    let acts = sim.device(false);
    assert_eq!(leaves(&acts), 1);
    assert!(!sim.flags(1).clock_holdover, "no session, no holdover");
    sim.now = 3_000;
    assert_eq!(joins(&sim.device(true)).len(), 1);
    // The new session fell back to the stream's clock: that is not holdover.
    sim.now = 9_000;
    sim.report(
        1,
        Report {
            ptp: Some(false),
            ptp_locked: false,
            ..playing()
        },
    );
    assert!(sim.flags(1).stream_clock);
    assert!(!sim.flags(1).clock_holdover);
}

#[test]
fn a_new_session_whose_first_report_has_the_lock_rejoins_on_ptp() {
    let s = stream("Desk Mix", "239.10.0.1", 5004);
    let mut sim = sim(&[sub(1, "Desk Mix", Some(&s))]);
    sim.found(&s, 10);
    sim.report(1, playing());
    sim.lost(10);
    let moved = stream("Desk Mix", "239.10.0.9", 5006);
    assert_eq!(joins(&sim.found(&moved, 10)), vec![&moved]);
    sim.now = 6_000;
    let acts = sim.report(
        1,
        Report {
            ptp: Some(false),
            ptp_locked: true,
            ptp_usable: true,
            stream_clock_why: Some(StreamClockWhy::NoLock),
            ..playing()
        },
    );
    assert!(
        acts.contains(&Action::Join {
            id: 1,
            stream: moved.clone(),
            second: None,
            wait_for_ptp_ms: PTP_WAIT_MS,
            stream_clock: false,
            listen: true,
            watch: false,
            from: [None; 2],
            over_running: false,
        }),
        "{acts:?}"
    );
}

// Fix round 1: a misfit sighting that goes does not bring back the stale description.

#[test]
fn losing_a_misfit_sighting_keeps_the_format_mismatch() {
    let s = stream("Desk Mix", "239.10.0.1", 5004);
    let mut sim = sim(&[sub(1, "Desk Mix", Some(&s))]);
    let slow = StreamInfo {
        sample_rate: 44_100,
        ..s.clone()
    };
    sim.found(&slow, 10);
    assert_eq!(sim.fine(1), Fine::FormatMismatch);
    let acts = sim.lost(10);
    assert!(joins(&acts).is_empty(), "{acts:?}");
    assert_eq!(sim.fine(1), Fine::FormatMismatch);
    assert!(sim.at(30_000).is_empty());
    // Only a sighting that fits clears it.
    assert_eq!(joins(&sim.found(&s, 10)), vec![&s]);
    assert_eq!(sim.fine(1), Fine::Found);
}

// Fix round 1: an operator rename is a new source.

#[test]
fn an_operator_rename_leaves_the_old_stream_and_waits_for_the_new_name() {
    let s = stream("Desk Mix", "239.10.0.1", 5004);
    let stored = sub(1, "Desk Mix", Some(&s));
    let mut sim = sim(std::slice::from_ref(&stored));
    sim.found(&s, 10);
    sim.report(1, playing());
    let renamed = Subscription {
        name: "Stage Mix".into(),
        ..stored
    };
    let acts = sim.upsert(&renamed);
    assert_eq!(acts[0], Action::Leave { id: 1 });
    assert!(joins(&acts).is_empty());
    assert!(remembers(&acts).is_empty());
    assert_eq!(sim.fine(1), Fine::Missing);
    assert!(said(&acts, 1).unwrap().contains("Stage Mix"));
    assert!(sim.found(&s, 10).is_empty(), "the old stream is not heard");
    assert!(sim.upsert(&renamed).is_empty());
    let stage = stream("Stage Mix", "239.10.0.2", 5004);
    assert_eq!(joins(&sim.found(&stage, 20)), vec![&stage]);
    assert_eq!(sim.fine(1), Fine::Found);
}

#[test]
fn an_operator_rename_is_not_undone_by_the_old_unit() {
    let s = stream("Desk Mix", "239.10.0.1", 5004);
    let stored = with_identity(sub(1, "Desk Mix", Some(&s)), "unit-a");
    let mut sim = sim(std::slice::from_ref(&stored));
    sim.found(&s, 10);
    sim.report(1, playing());
    let acts = sim.upsert(&Subscription {
        name: "Stage Mix".into(),
        ..stored
    });
    assert_eq!(leaves(&acts), 1);
    assert!(remembers(&acts).is_empty(), "{acts:?}");
    assert_eq!(sim.fine(1), Fine::Missing);
    assert!(!sim.flags(1).renamed);
}

#[test]
fn an_operator_rename_with_a_description_joins_it() {
    let s = stream("Desk Mix", "239.10.0.1", 5004);
    let stored = sub(1, "Desk Mix", Some(&s));
    let mut sim = sim(&[stored]);
    sim.report(1, playing());
    let stage = stream("Stage Mix", "239.10.0.2", 5004);
    let acts = sim.upsert(&sub(1, "Stage Mix", Some(&stage)));
    assert_eq!(acts[0], Action::Leave { id: 1 });
    assert_eq!(joins(&acts), vec![&stage]);
    assert_eq!(sim.fine(1), Fine::Found);
}

// Task 5: what the runner needs from the resolver

#[test]
fn a_join_held_for_ptp_stays_found_until_its_session_starts() {
    let s = stream("Desk Mix", "239.10.0.1", 5004);
    let mut sim = sim(&[sub(1, "Desk Mix", Some(&s))]);
    assert!(matches!(
        sim.start[0],
        Action::Join {
            wait_for_ptp_ms: PTP_WAIT_MS,
            ..
        }
    ));
    // The runner holds the join until a lock or the end of the wait: no session, no failure.
    let held = Report {
        joined: false,
        packet_age_ms: None,
        playing: false,
        ptp: None,
        ptp_locked: false,
        ptp_usable: false,
        stream_clock_why: None,
        grandmaster_changed: false,
        failed: None,
        no_room: None,
        change_waits: false,
        misread_ms: None,
        audio_bytes: 0,
        delay_ms: None,
        counters: [0; 4],
        player: 1,
        second_path: SecondPath::None,
        look: Default::default(),
        beside: None,
        not_its_sender: None,
    };
    for ms in (0..=PTP_WAIT_MS).step_by(500) {
        sim.now = ms;
        sim.report(1, held.clone());
        sim.at(ms);
        assert_eq!(sim.fine(1), Fine::Found, "at {ms} ms");
    }
    // The session starts and nothing comes: missing the usual time after that.
    sim.now = PTP_WAIT_MS + 100;
    sim.report(
        1,
        Report {
            joined: true,
            ptp: Some(false),
            ..held
        },
    );
    sim.at(PTP_WAIT_MS + MISSING_AFTER_MS);
    assert_eq!(sim.fine(1), Fine::Found);
    sim.at(PTP_WAIT_MS + MISSING_AFTER_MS + 101);
    assert_eq!(sim.fine(1), Fine::Missing);
}

#[test]
fn a_join_with_no_wait_is_missing_after_the_usual_time() {
    let s = stream("Desk Mix", "239.10.0.1", 5004);
    let mut stored = sub(1, "Desk Mix", Some(&s));
    stored.last_ptp = false;
    let mut sim = sim(&[stored]);
    sim.at(MISSING_AFTER_MS + 1);
    assert_eq!(sim.fine(1), Fine::Missing);
}

fn refeeds(acts: &[Action]) -> Vec<u32> {
    acts.iter()
        .filter_map(|a| match a {
            Action::Refeed { id } => Some(*id),
            _ => None,
        })
        .collect()
}

#[test]
fn a_new_map_for_a_joined_subscription_refeeds_it() {
    let s = stream("Desk Mix", "239.10.0.1", 5004);
    let mut sim = sim(&[sub(1, "Desk Mix", Some(&s))]);
    sim.report(1, playing());
    let mut remapped = sub(1, "Desk Mix", Some(&s));
    remapped.map.push(MapEntry {
        output: 3,
        channel: 1,
    });
    let acts = sim.upsert(&remapped);
    assert_eq!(refeeds(&acts), vec![1], "{acts:?}");
    assert!(
        joins(&acts).is_empty(),
        "the session is not restarted: {acts:?}"
    );
    assert_eq!(leaves(&acts), 0);
    assert_eq!(acts.len(), 1, "a refeed changes and says nothing: {acts:?}");
    assert_eq!(sim.fine(1), Fine::Receiving);
    // The same map again is no change.
    let acts = sim.upsert(&remapped);
    assert!(refeeds(&acts).is_empty(), "{acts:?}");
}

#[test]
fn a_subscription_left_with_no_outputs_leaves_rather_than_refeeds() {
    let s = stream("Desk Mix", "239.10.0.1", 5004);
    let mut sim = sim(&[sub(1, "Desk Mix", Some(&s))]);
    sim.report(1, playing());
    let mut emptied = sub(1, "Desk Mix", Some(&s));
    emptied.map.clear();
    let acts = sim.upsert(&emptied);
    assert!(refeeds(&acts).is_empty(), "{acts:?}");
    assert_eq!(leaves(&acts), 1);
    assert_eq!(sim.fine(1), Fine::NoOutputs);
}

#[test]
fn a_remap_of_a_subscription_not_joined_only_evaluates_it() {
    let mut sim = sim(&[sub(1, "Desk Mix", None)]);
    let mut remapped = sub(1, "Desk Mix", None);
    remapped.map.pop();
    let acts = sim.upsert(&remapped);
    assert!(joins(&acts).is_empty(), "{acts:?}");
    assert!(refeeds(&acts).is_empty(), "{acts:?}");
    assert_eq!(sim.fine(1), Fine::Missing);
}

// Rule 8, with the engine's limits

#[test]
fn a_stream_of_more_channels_than_received_is_a_format_mismatch_and_never_joined() {
    let wide = StreamInfo {
        channels: 65_535,
        ..stream("Desk Mix", "239.10.0.1", 5004)
    };
    let mut sim = sim(&[sub(1, "Desk Mix", None)]);
    let acts = sim.found(&wide, 10);
    assert!(joins(&acts).is_empty(), "{acts:?}");
    assert_eq!(sim.fine(1), Fine::FormatMismatch);
    assert!(said(&acts, 1).unwrap().contains("65535 channels"));
    // Stored, it is not joined at start either.
    let sim = self::sim(&[sub(2, "Desk Mix", Some(&wide))]);
    assert!(joins(&sim.start).is_empty(), "{:?}", sim.start);
    // 65 is not, though Paradiso's receiver would take it: the limit is Anyway Route's own.
    let one_more = StreamInfo {
        channels: MAX_CHANNELS + 1,
        ..wide.clone()
    };
    assert_eq!(MAX_CHANNELS, 64);
    let sim = self::sim(&[sub(4, "Desk Mix", Some(&one_more))]);
    assert!(joins(&sim.start).is_empty(), "{:?}", sim.start);
    // 64 is received.
    let most = StreamInfo {
        channels: 64,
        ..wide.clone()
    };
    let sim = self::sim(&[sub(3, "Desk Mix", Some(&most))]);
    assert_eq!(joins(&sim.start), vec![&most]);
}

// Rule 9, for an interface that went and came back

#[test]
fn missing_for_thirty_seconds_is_joined_again_every_thirty_seconds_said_once() {
    let s = stream("Desk Mix", "239.10.0.1", 5004);
    let mut sim = sim(&[sub(1, "Desk Mix", Some(&s))]);
    sim.now = 1_000;
    sim.report(1, playing());
    // The last packet came at 1 s; reports go on, with nothing new.
    let mut rejoined = Vec::new();
    let mut lines = Vec::new();
    for ms in (2_000..=95_000).step_by(500) {
        sim.now = ms;
        let acts = sim.report(1, silent_for(ms - 1_000));
        if !joins(&acts).is_empty() {
            rejoined.push(ms);
            assert_eq!(leaves(&acts), 0, "a Join restarts it with a fade: {acts:?}");
        }
        lines.extend(said(&acts, 1).map(str::to_string));
    }
    assert_eq!(rejoined, [31_000, 61_000, 91_000]);
    let again: Vec<&String> = lines
        .iter()
        .filter(|l| l.contains("joining again"))
        .collect();
    assert_eq!(again.len(), 1, "{lines:?}");
    // Back: receiving, and a later loss is said again.
    sim.now = 96_000;
    let acts = sim.report(1, playing());
    assert_eq!(sim.fine(1), Fine::Receiving, "{acts:?}");
    sim.now = 98_001;
    sim.report(1, silent_for(2_001));
    sim.now = 126_001;
    let acts = sim.report(1, silent_for(30_001));
    assert_eq!(joins(&acts).len(), 1);
    assert!(said(&acts, 1).unwrap().contains("joining again"));
}

// Rule 18: resyncing

/// Playing, with the session's resync count at `resyncs`.
fn resyncs(resyncs: u64) -> Report {
    Report {
        counters: [0, 0, 0, resyncs],
        ..playing()
    }
}

/// Subscription 1 receiving its stored stream from time 0.
fn receiving() -> Sim {
    let s = stream("Desk Mix", "239.10.0.1", 5004);
    let mut sim = sim(&[sub(1, "Desk Mix", Some(&s))]);
    sim.now = 100;
    sim.report(1, resyncs(0));
    assert_eq!(sim.fine(1), Fine::Receiving);
    sim
}

#[test]
fn three_resyncs_in_ten_seconds_say_resyncing_and_a_quiet_ten_seconds_clear_it() {
    let mut sim = receiving();
    // One, then a second, 2 s apart: a step now and then is not resyncing.
    for (at, count) in [(1_000, 1), (3_000, 2)] {
        sim.now = at;
        let acts = sim.report(1, resyncs(count));
        assert!(acts.is_empty(), "{acts:?}");
        assert!(!sim.flags(1).resyncing);
    }
    // A third within 10 s of the first.
    sim.now = 5_000;
    let acts = sim.report(1, resyncs(3));
    assert!(sim.flags(1).resyncing);
    assert_eq!(
        said(&acts, 1),
        Some("resyncing: 3 resyncs in the last 10 s")
    );
    assert!(changed(&acts, 1).expect("a Changed").flags.resyncing);
    assert_eq!(
        sim.fine(1),
        Fine::Receiving,
        "still receiving: every packet comes"
    );
    // More, still resyncing: said once.
    for (i, at) in (6_000..12_000).step_by(100).enumerate() {
        sim.now = at;
        let acts = sim.report(1, resyncs(4 + i as u64 * 5));
        assert!(acts.is_empty(), "{acts:?}");
        assert!(sim.flags(1).resyncing);
    }
    // Then none more: 10 s later, fewer than 3 in the window.
    let last = 4 + 59 * 5;
    let mut cleared = None;
    for at in (12_000..30_000).step_by(100) {
        sim.now = at;
        let acts = sim.report(1, resyncs(last));
        if let Some(line) = said(&acts, 1) {
            assert_eq!(line, "no longer resyncing: no resyncs in the last 10 s");
            assert!(!changed(&acts, 1).expect("a Changed").flags.resyncing);
            cleared = Some(at);
            break;
        }
        assert!(sim.flags(1).resyncing, "at {at}");
    }
    // The last jump was seen at 11.9 s; none is left in the 10 to 11 s window 10 to 11 s on.
    let cleared = cleared.expect("cleared");
    assert!(
        (21_900..=23_000).contains(&cleared),
        "10 to 11 s after the last: {cleared}"
    );
    assert!(!sim.flags(1).resyncing);
}

#[test]
fn the_resync_storm_measured_on_a_device_with_no_clock_says_resyncing_within_a_second() {
    // 4498 resyncs in 20 s, read every 100 ms.
    let mut sim = receiving();
    let mut flagged = None;
    for tick in 1..=200u64 {
        sim.now = 100 + tick * 100;
        sim.report(1, resyncs(tick * 4498 / 200));
        if sim.flags(1).resyncing && flagged.is_none() {
            flagged = Some(sim.now);
        }
    }
    // The second report, 100 ms after the first, already brings 22.
    assert_eq!(flagged, Some(200));
}

#[test]
fn resyncing_is_cleared_without_a_line_when_receiving_stops_and_counts_anew_after() {
    let mut sim = receiving();
    for (at, count) in [(1_000, 1), (1_500, 2), (2_000, 3)] {
        sim.now = at;
        sim.report(1, resyncs(count));
    }
    assert!(sim.flags(1).resyncing);
    // No packets for 3 s: missing (rule 9), and not resyncing.
    sim.now = 5_000;
    // (The player's count stays at 3: a count that falls is a new session.)
    let mut acts = sim.report(
        1,
        Report {
            counters: [0, 0, 0, 3],
            ..silent_for(3_000)
        },
    );
    acts.extend(sim.at(5_100));
    assert_ne!(sim.fine(1), Fine::Receiving);
    // The new state's line is said, and no line of rule 18's own.
    assert!(said(&acts, 1).is_some(), "{acts:?}");
    assert!(
        !acts
            .iter()
            .any(|a| matches!(a, Action::Say { line, .. } if line.contains("resyncing"))),
        "{acts:?}"
    );
    assert!(!sim.flags(1).resyncing);
    // Back, in a new session whose count starts again: one jump is not three.
    sim.now = 6_000;
    sim.report(1, resyncs(0));
    sim.now = 6_500;
    sim.report(1, resyncs(1));
    assert_eq!(sim.fine(1), Fine::Receiving);
    assert!(!sim.flags(1).resyncing);
}

#[test]
fn a_resync_every_four_seconds_is_resyncing_throughout_said_once() {
    // A resync every 4 s for a minute, read every 100 ms: 2 or 3 fall in any 10 s, so the flag
    // is set once, at the third, and held while any is in the window.
    let mut sim = receiving();
    let mut count = 0;
    let mut lines = Vec::new();
    for at in (200..=60_000u64).step_by(100) {
        sim.now = at;
        if at % 4_000 == 0 {
            count += 1;
        }
        let acts = sim.report(1, resyncs(count));
        lines.extend(said(&acts, 1).map(str::to_string));
        if at >= 12_000 {
            assert!(sim.flags(1).resyncing, "at {at}");
        }
    }
    assert_eq!(lines, ["resyncing: 3 resyncs in the last 10 s"]);
    // Then none: cleared 10 to 11 s after the last (at 60 s), once.
    for at in (60_100..=75_000u64).step_by(100) {
        sim.now = at;
        let acts = sim.report(1, resyncs(count));
        lines.extend(said(&acts, 1).map(str::to_string));
        if at < 70_000 {
            assert!(sim.flags(1).resyncing, "at {at}");
        } else if at >= 71_000 {
            assert!(!sim.flags(1).resyncing, "at {at}");
        }
    }
    assert_eq!(
        lines[1..],
        ["no longer resyncing: no resyncs in the last 10 s"]
    );
}

#[test]
fn resyncs_counted_before_it_receives_are_not_counted() {
    // Found, its player already counting 10 resyncs before the first audio plays.
    let s = stream("Desk Mix", "239.10.0.1", 5004);
    let mut sim = sim(&[sub(1, "Desk Mix", Some(&s))]);
    sim.now = 100;
    sim.report(
        1,
        Report {
            playing: false,
            ..resyncs(10)
        },
    );
    assert_eq!(sim.fine(1), Fine::Found);
    sim.now = 200;
    sim.report(1, resyncs(10));
    assert_eq!(sim.fine(1), Fine::Receiving);
    // Two more since it receives: not three.
    for (at, count) in [(1_200, 11), (2_200, 12)] {
        sim.now = at;
        sim.report(1, resyncs(count));
        assert!(!sim.flags(1).resyncing, "at {at}");
    }
    // A third.
    sim.now = 3_200;
    sim.report(1, resyncs(13));
    assert!(sim.flags(1).resyncing);
}

#[test]
fn a_new_session_while_receiving_counts_its_resyncs_from_zero() {
    let mut sim = receiving();
    // Two resyncs, which leave the window.
    sim.now = 1_000;
    sim.report(1, resyncs(2));
    for at in (1_100..=15_000u64).step_by(100) {
        sim.now = at;
        sim.report(1, resyncs(2));
    }
    assert!(!sim.flags(1).resyncing);
    // A new player while receiving: its count starts again from 0, and already has one, then
    // three: three jumps of the new session.
    sim.now = 15_100;
    sim.report(1, resyncs(1));
    assert!(!sim.flags(1).resyncing);
    sim.now = 15_600;
    let acts = sim.report(1, resyncs(3));
    assert_eq!(sim.fine(1), Fine::Receiving);
    assert!(sim.flags(1).resyncing);
    assert_eq!(
        said(&acts, 1),
        Some("resyncing: 3 resyncs in the last 10 s")
    );
}

#[test]
fn a_new_session_while_resyncing_keeps_the_old_sessions_jumps_in_the_window() {
    let mut sim = receiving();
    for (at, count) in [(1_000, 1), (1_500, 2), (2_000, 3)] {
        sim.now = at;
        sim.report(1, resyncs(count));
    }
    assert!(sim.flags(1).resyncing);
    // A new player at 3 s, its count from 0: the old jumps are still within 10 s, so the flag
    // stays, with no line; its own jump at 4 s counts on top.
    let mut lines = Vec::new();
    for at in (3_000..=20_000u64).step_by(100) {
        sim.now = at;
        let acts = sim.report(1, resyncs(u64::from(at >= 4_000)));
        lines.extend(said(&acts, 1).map(|l| (at, l.to_string())));
        if at < 14_000 {
            assert!(sim.flags(1).resyncing, "at {at}");
        }
    }
    // Cleared once, 10 to 11 s after the new session's jump.
    assert_eq!(lines.len(), 1, "{lines:?}");
    let (at, line) = &lines[0];
    assert_eq!(line, "no longer resyncing: no resyncs in the last 10 s");
    assert!((14_000..=15_100).contains(at), "cleared at {at}");
    assert!(!sim.flags(1).resyncing);
}

/// Playing by player `player`, its resync count at `count`.
fn by_player(player: u64, count: u64) -> Report {
    Report {
        player,
        ..resyncs(count)
    }
}

#[test]
fn a_new_players_resyncs_all_count_though_its_first_count_is_past_the_old_ones() {
    let mut sim = receiving();
    // The first player jumps twice, which leaves the window.
    for at in (1_000..=15_000u64).step_by(100) {
        sim.now = at;
        sim.report(1, by_player(1, 2));
    }
    assert!(!sim.flags(1).resyncing);
    // A new player, seen first when it already counts 3: three jumps, not one.
    sim.now = 15_100;
    let acts = sim.report(1, by_player(2, 3));
    assert_eq!(
        said(&acts, 1),
        Some("resyncing: 3 resyncs in the last 10 s")
    );
}

#[test]
fn a_report_with_no_player_between_two_of_the_same_brings_no_new_resyncs() {
    let mut sim = receiving();
    for at in (1_000..=15_000u64).step_by(100) {
        sim.now = at;
        sim.report(1, by_player(1, 2));
    }
    // One look finds no player (its counts read 0), the next the same one, one jump on.
    sim.now = 15_100;
    sim.report(1, by_player(0, 0));
    for (at, count) in [(15_200, 2), (16_300, 3), (17_400, 4)] {
        sim.now = at;
        let acts = sim.report(1, by_player(1, count));
        assert_eq!(sim.fine(1), Fine::Receiving);
        assert!(!sim.flags(1).resyncing, "at {at}: {acts:?}");
    }
}

mod parts;
// It edits a face (control::host), which only the feature `engine` builds.
#[cfg(feature = "engine")]
mod whose;

// Rule 26

/// A Dante output block's source is received with no output and no sound device; everything else of
/// it is as for any subscription: it becomes Receiving, its unit is weighed, a spare is flagged.
#[test]
fn a_subscription_only_a_line_uses_is_received_with_no_output_and_no_sound_device() {
    let st = stream("Stage box : 1", "239.10.0.1", 5004);
    let mut patch = sub(1, "Stage box : 1", Some(&st));
    patch.map.clear();
    let (mut r, start) = Resolver::new(std::slice::from_ref(&patch), false, 0);
    assert!(!start.iter().any(|a| matches!(a, Action::Join { .. })));
    let acts = r.set_for_lines(0, true);
    assert!(acts.iter().any(|a| matches!(a, Action::Join { id: 1, .. })));
    assert_eq!(r.state(1).unwrap().fine, Fine::Found);
    assert!(r.is_listening(1), "it listens first, as any does");
    r.report(100, 1, playing());
    assert_eq!(r.state(1).unwrap().fine, Fine::Receiving);
    assert!(!r.state(1).unwrap().flags.channels_missing);
    // The device going and coming is nothing to it.
    assert!(r.device(200, true).is_empty());
    assert!(r.device(300, false).is_empty());
    // The line gone, it is as before.
    let acts = r.set_for_lines(400, false);
    assert!(acts.iter().any(|a| matches!(a, Action::Leave { id: 1 })));
    assert_eq!(r.state(1).unwrap().fine, Fine::NoOutputDevice);
    // Told before the subscription is there.
    let mut two = patch.clone();
    two.id = 2;
    r.set_for_lines(500, true);
    let acts = r.upsert(500, &two);
    assert!(acts.iter().any(|a| matches!(a, Action::Join { id: 2, .. })));
    // Switched off by a person, it is off.
    two.enabled = false;
    r.upsert(600, &two);
    assert_eq!(r.state(2).unwrap().fine, Fine::Disabled);
}

// Rule 28

/// Another sender on the two unicast paths of a stream that fell silent is said, once; a person who
/// routes the subscription again means that one, and it is joined anew.
#[test]
fn another_sender_on_two_unicast_paths_is_said_until_a_person_takes_it() {
    let s = stream("Desk Mix", "192.0.2.77", 5004);
    let mut sim = sim(&[sub(1, "Desk Mix", Some(&s))]);
    sim.report(1, playing());
    assert_eq!(sim.fine(1), Fine::Receiving);
    let other = Ipv4Addr::new(192, 0, 2, 99);
    let silent = |ms| Report {
        not_its_sender: Some(other),
        ..silent_for(ms)
    };
    sim.now += 2_500;
    let acts = sim.report(1, silent(2_500));
    assert_eq!(sim.fine(1), Fine::Missing);
    let line = said(&acts, 1).expect("said").to_string();
    assert!(line.contains("192.0.2.99 sends to its addresses"), "{line}");
    let stranger = |sim: &Sim| sim.r.state(1).unwrap().stranger.clone();
    assert_eq!(stranger(&sim), Some(Stranger::NotIts(other)));
    sim.now += 100;
    assert_eq!(said(&sim.report(1, silent(2_600)), 1), None);
    let acts = sim.r.accept(sim.now, 1);
    assert_eq!((leaves(&acts), joins(&acts).len()), (1, 1), "{acts:?}");
    sim.report(1, playing());
    assert_eq!(stranger(&sim), None);
}

/// The device of two unicast paths gets another address: silent while its old announcement stands, as
/// anybody can announce its name; then it is joined again at once, by the new one, and never called a stranger.
#[test]
fn a_device_of_two_unicast_paths_is_joined_again_once_only_its_new_address_is_announced() {
    let mut s = stream("Desk Mix", "192.0.2.77", 5004);
    s.origin = Ipv4Addr::new(192, 0, 2, 10);
    let mut two = sub(1, "Desk Mix", Some(&s));
    let mut second = s.clone();
    second.port = 5006;
    two.paths.push(PathEntry {
        endpoint: 11,
        sdp: Some(second.to_sdp()),
    });
    let mut sim = sim(&[two]);
    sim.found(&s, 10);
    for _ in 0..80 {
        sim.now += 100;
        sim.report(1, playing());
    }
    let other = Ipv4Addr::new(192, 0, 2, 99);
    let mut moved = s.clone();
    (moved.origin, moved.session_version) = (other, 2);
    let t0 = sim.now;
    let look = |sim: &mut Sim| {
        sim.now += 100;
        let silent = sim.now - t0;
        let report = Report {
            not_its_sender: (silent > 1_000).then_some(other),
            ..silent_for(silent)
        };
        let mut acts = sim.report(1, report);
        acts.extend(sim.r.tick(sim.now));
        acts
    };
    let stranger = |sim: &Sim| sim.r.state(1).unwrap().stranger.clone();
    for _ in 0..30 {
        look(&mut sim);
    }
    assert_eq!(stranger(&sim), Some(Stranger::NotIts(other)));
    sim.found(&moved, 99);
    // Rule 9 joins it again meanwhile, by the description that the first sender gave.
    let origins =
        |acts: &[Action]| -> Vec<Ipv4Addr> { joins(acts).iter().map(|s| s.origin).collect() };
    let mut again = Vec::new();
    for _ in 0..350 {
        again.extend(origins(&look(&mut sim)));
    }
    assert_eq!(again, [s.origin], "both are announced");
    assert_eq!(stranger(&sim), Some(Stranger::NotIts(other)));
    sim.lost(10);
    let acts = look(&mut sim);
    assert_eq!(origins(&acts), [other], "{acts:?}");
    assert_eq!(stranger(&sim), None);
    look(&mut sim);
    assert_eq!(stranger(&sim), None);
}

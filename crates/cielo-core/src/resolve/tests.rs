//! Simulation tests: one or more per numbered rule of the resolver. Every call made through
//! `Sim` also checks rule 15 (one Changed and one Say per changed subscription, nothing else).

use std::net::{IpAddr, Ipv4Addr};

use paradiso_proto::pcm::Encoding;
use paradiso_proto::ptp::ClockIdentity;
use paradiso_proto::sdp::{RefClock, StreamInfo};

use super::*;
use crate::patch::{MapEntry, PathEntry, Subscription};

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
        enabled: true,
        last_ptp: true,
        redundant_set: 0,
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

fn from(n: u8) -> IpAddr {
    IpAddr::V4(Ipv4Addr::new(192, 0, 2, n))
}

/// Audio flowing and heard, timed by a locked PTP clock.
fn playing() -> Report {
    Report {
        joined: true,
        packet_age_ms: Some(1),
        playing: true,
        ptp: Some(true),
        ptp_locked: true,
        grandmaster_changed: false,
        failed: None,
        delay_ms: Some(2.0),
        counters: [0; 4],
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
    fn found(&mut self, s: &StreamInfo, from_host: u8, identity: Option<&str>) -> Vec<Action> {
        let sighting = Sighting {
            stream: s.clone(),
            from: from(from_host),
            identity: identity.map(str::to_string),
        };
        self.call(|r, now| r.found(now, sighting))
    }
    fn lost(&mut self, name: &str, from_host: u8) -> Vec<Action> {
        self.call(|r, now| r.lost(now, name, from(from_host)))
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
            wait_for_ptp_ms: PTP_WAIT_MS,
            stream_clock: false,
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
    assert_eq!(said(&sim.start, 1), Some("missing"));

    let s = stream("Desk Mix", "239.10.0.1", 5004);
    let acts = sim.found(&s, 10, None);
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

    assert!(
        sim.found(&s, 10, None).is_empty(),
        "the stored one, as stored"
    );

    let mut v2 = s.clone();
    v2.session_version = 2;
    let acts = sim.found(&v2, 10, None);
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
    assert!(sim.found(&v2, 10, None).is_empty());
}

#[test]
fn the_same_stream_from_sap_then_ravenna_joins_once_and_says_nothing() {
    let mut sim = sim(&[sub(1, "Desk Mix", None)]);
    let s = stream("Desk Mix", "239.10.0.1", 5004);
    assert_eq!(joins(&sim.found(&s, 10, None)).len(), 1);
    // RAVENNA reports the same stream, from the same unit, with its own copy of the description.
    let mut ravenna = s.clone();
    ravenna.ttl = 15;
    let acts = sim.found(&ravenna, 10, None);
    assert!(joins(&acts).is_empty());
    assert!(said(&acts, 1).is_none());
    // Losing it from one of them, with packets flowing, changes nothing either (rule 10).
    sim.report(1, playing());
    assert!(sim.lost("Desk Mix", 10).is_empty());
}

#[test]
fn a_format_change_at_the_same_address_restarts_the_session() {
    let s = stream("Desk Mix", "239.10.0.1", 5004);
    let mut sim = sim(&[sub(1, "Desk Mix", Some(&s))]);
    sim.report(1, playing());
    let mut l16 = s.clone();
    l16.encoding = Encoding::L16;
    let acts = sim.found(&l16, 10, None);
    assert_eq!(joins(&acts), vec![&l16]);
    assert_eq!(leaves(&acts), 0);
    assert_eq!(sim.fine(1), Fine::Receiving);
}

#[test]
fn an_identity_is_learned_when_none_is_stored() {
    let s = stream("Desk Mix", "239.10.0.1", 5004);
    let mut sim = sim(&[sub(1, "Desk Mix", Some(&s))]);
    let acts = sim.found(&s, 10, Some("unit-a"));
    assert!(joins(&acts).is_empty());
    assert!(said(&acts, 1).is_none());
    assert_eq!(
        remembers(&acts),
        vec![&Action::Remember {
            id: 1,
            sdp: s.to_sdp(),
            identity: Some("unit-a".into()),
            name: None,
            last_ptp: None,
        }]
    );
    assert_eq!(sim.flags(1), Flags::default());
}

// Rule 3

#[test]
fn a_different_unit_with_the_name_is_joined_at_once_and_flagged() {
    let s = stream("Desk Mix", "239.10.0.1", 5004);
    let mut sim = sim(&[with_identity(sub(1, "Desk Mix", Some(&s)), "unit-a")]);
    sim.report(1, playing());

    let mut spare = s.clone();
    spare.origin = Ipv4Addr::new(192, 0, 2, 20);
    spare.session_id = 77;
    let acts = sim.found(&spare, 20, Some("unit-b"));
    assert_eq!(joins(&acts), vec![&spare]);
    assert!(sim.flags(1).unit_replaced);
    assert_eq!(said(&acts, 1), Some("unit replaced"));
    assert_eq!(
        remembers(&acts),
        vec![&Action::Remember {
            id: 1,
            sdp: spare.to_sdp(),
            identity: Some("unit-b".into()),
            name: None,
            last_ptp: None,
        }]
    );
    // It is now the unit it knows: the same sighting again does nothing.
    assert!(sim.found(&spare, 20, Some("unit-b")).is_empty());
}

// Rule 4

#[test]
fn the_same_unit_under_a_new_name_is_kept_and_renamed() {
    let s = stream("Desk Mix", "239.10.0.1", 5004);
    let mut sim = sim(&[with_identity(sub(1, "Desk Mix", Some(&s)), "unit-a")]);
    sim.report(1, playing());

    let renamed = StreamInfo {
        name: "Desk Mix 2".into(),
        ..s.clone()
    };
    let acts = sim.found(&renamed, 10, Some("unit-a"));
    assert!(joins(&acts).is_empty(), "same unit, same address: it stays");
    assert!(sim.flags(1).renamed);
    assert_eq!(said(&acts, 1), Some("renamed to Desk Mix 2"));
    assert_eq!(
        remembers(&acts),
        vec![&Action::Remember {
            id: 1,
            sdp: renamed.to_sdp(),
            identity: None,
            name: Some("Desk Mix 2".into()),
            last_ptp: None,
        }]
    );
    assert_eq!(sim.fine(1), Fine::Receiving);
    assert!(sim.found(&renamed, 10, Some("unit-a")).is_empty());
}

// Rule 5

#[test]
fn when_the_old_unit_is_renamed_and_another_has_the_name_the_name_is_followed() {
    let s = stream("Desk Mix", "239.10.0.1", 5004);
    let mut sim = sim(&[with_identity(sub(1, "Desk Mix", Some(&s)), "unit-a")]);
    sim.found(&s, 10, Some("unit-a"));
    sim.report(1, playing());

    // A second unit takes the name: it stays with the unit it knows.
    let other = stream("Desk Mix", "239.10.0.2", 5004);
    assert!(sim.found(&other, 20, Some("unit-b")).is_empty());
    // The old unit is renamed (seen under its new name first, then its old name goes).
    let old_renamed = StreamInfo {
        name: "Spare Desk".into(),
        ..s.clone()
    };
    assert!(sim.found(&old_renamed, 10, Some("unit-a")).is_empty());
    let acts = sim.lost("Desk Mix", 10);
    assert_eq!(leaves(&acts), 1);
    assert_eq!(joins(&acts), vec![&other]);
    assert!(sim.flags(1).renamed);
    assert!(!sim.flags(1).unit_replaced);
    assert!(said(&acts, 1).unwrap().contains("renamed"));
    assert_eq!(
        remembers(&acts),
        vec![&Action::Remember {
            id: 1,
            sdp: other.to_sdp(),
            identity: Some("unit-b".into()),
            name: None,
            last_ptp: None,
        }]
    );
}

// Rule 6

#[test]
fn two_claimants_stay_with_the_one_matching_the_stored_description() {
    let s = stream("Desk Mix", "239.10.0.1", 5004);
    let mut sim = sim(&[sub(1, "Desk Mix", Some(&s))]);
    sim.found(&s, 10, None);
    sim.report(1, playing());
    let other = stream("Desk Mix", "239.10.0.2", 5004);
    assert!(sim.found(&other, 20, None).is_empty());
    assert_eq!(sim.fine(1), Fine::Receiving);
}

#[test]
fn two_claimants_and_neither_matches_is_silence_and_conflict() {
    let s = stream("Desk Mix", "239.10.0.1", 5004);
    let a = stream("Desk Mix", "239.10.0.2", 5004);
    let b = stream("Desk Mix", "239.10.0.3", 5004);
    let mut sim = sim(&[sub(1, "Desk Mix", Some(&s))]);
    sim.found(&s, 10, None);
    sim.report(1, playing());
    assert!(sim.found(&a, 20, None).is_empty());
    assert!(sim.found(&b, 30, None).is_empty());

    // The one it knew goes; two others claim the name and neither is the stored one.
    let acts = sim.lost("Desk Mix", 10);
    assert_eq!(acts[0], Action::Leave { id: 1 });
    assert!(joins(&acts).is_empty());
    assert_eq!(sim.fine(1), Fine::Conflict);
    assert_eq!(said(&acts, 1), Some("conflict: two sources have this name"));

    let acts = sim.lost("Desk Mix", 20);
    assert_eq!(joins(&acts), vec![&b], "the survivor is joined");
    assert_eq!(remembers(&acts).len(), 1);
    assert_eq!(sim.fine(1), Fine::Found);
}

#[test]
fn a_new_subscription_to_a_name_two_sources_claim_is_a_conflict() {
    let mut sim = sim(&[]);
    let a = stream("Desk Mix", "239.10.0.2", 5004);
    let b = stream("Desk Mix", "239.10.0.3", 5004);
    sim.found(&a, 20, None);
    sim.found(&b, 30, None);
    let acts = sim.upsert(&sub(1, "Desk Mix", None));
    assert!(joins(&acts).is_empty());
    assert_eq!(sim.fine(1), Fine::Conflict);
}

// Rule 7

#[test]
fn a_stream_that_moved_is_left_and_joined_at_its_new_address() {
    let s = stream("Desk Mix", "239.10.0.1", 5004);
    let mut sim = sim(&[sub(1, "Desk Mix", Some(&s))]);
    sim.found(&s, 10, None);
    sim.report(1, playing());
    sim.lost("Desk Mix", 10);
    let moved = stream("Desk Mix", "239.10.0.9", 5006);
    let acts = sim.found(&moved, 10, None);
    assert!(matches!(acts[0], Action::Leave { id: 1 }), "{acts:?}");
    assert_eq!(joins(&acts), vec![&moved]);
    assert_eq!(remembers(&acts).len(), 1);
    assert_eq!(sim.fine(1), Fine::Found);
    assert!(said(&acts, 1).unwrap().contains("239.10.0.9:5006"));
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
    let acts = sim.found(&slow, 10, None);
    assert_eq!(leaves(&acts), 1);
    assert!(joins(&acts).is_empty());
    assert!(remembers(&acts).is_empty());
    assert_eq!(sim.fine(1), Fine::FormatMismatch);
    assert_eq!(said(&acts, 1), Some("format mismatch: 44100 Hz"));

    let acts = sim.found(&s, 10, None);
    assert_eq!(joins(&acts), vec![&s]);
    assert_eq!(sim.fine(1), Fine::Found);
}

#[test]
fn a_map_channel_above_the_stream_is_a_format_mismatch() {
    let mono = StreamInfo {
        channels: 1,
        ..stream("Desk Mix", "239.10.0.1", 5004)
    };
    let mut sim = sim(&[sub(1, "Desk Mix", None)]);
    let acts = sim.found(&mono, 10, None);
    assert!(joins(&acts).is_empty());
    assert_eq!(sim.fine(1), Fine::FormatMismatch);
    assert!(said(&acts, 1).unwrap().starts_with("format mismatch"));

    // Remapped to channel 1 only: it fits.
    let mut s = sub(1, "Desk Mix", None);
    s.map.truncate(1);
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
    sim.found(&s, 10, None);
    sim.report(1, playing());
    assert!(sim.lost("Desk Mix", 10).is_empty());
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
            ..on_own_clock.clone()
        },
    );
    assert!(acts.contains(&Action::Join {
        id: 1,
        stream: s.clone(),
        wait_for_ptp_ms: PTP_WAIT_MS,
        stream_clock: false,
    }));
    assert!(acts.contains(&Action::Remember {
        id: 1,
        sdp: s.to_sdp(),
        identity: None,
        name: None,
        last_ptp: Some(true),
    }));
    // The new session is on PTP.
    sim.now = 4_100;
    sim.report(1, playing());
    assert!(!sim.flags(1).stream_clock);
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

    sim.now = 30_000;
    assert!(sim.report(1, unlocked.clone()).is_empty());
    assert!(joins(&sim.at(1_000 + 60_000 - 1)).is_empty());
    let acts = sim.at(1_000 + 60_000);
    assert!(acts.contains(&Action::Join {
        id: 1,
        stream: s.clone(),
        wait_for_ptp_ms: 0,
        stream_clock: true,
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
    assert!(joins(&sim.at(120_000)).is_empty());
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

#[test]
fn a_second_path_is_flagged_once_and_the_first_is_run() {
    let s = stream("Desk Mix", "239.10.0.1", 5004);
    let other = stream("Desk Mix", "239.20.0.1", 5004);
    let mut two = sub(1, "Desk Mix", Some(&s));
    two.paths.push(PathEntry {
        endpoint: 2,
        sdp: Some(other.to_sdp()),
    });
    let mut sim = sim(&[two.clone()]);
    assert_eq!(joins(&sim.start), vec![&s]);
    assert!(sim.flags(1).second_path_unsupported);
    assert!(said(&sim.start, 1)
        .unwrap()
        .contains("second path not yet supported"));
    assert!(sim.upsert(&two).is_empty(), "said once");
    sim.report(1, playing());
    assert!(sim.flags(1).second_path_unsupported);
}

// Rule 15

#[test]
fn a_call_that_changes_nothing_returns_nothing() {
    let s = stream("Desk Mix", "239.10.0.1", 5004);
    let stored = sub(1, "Desk Mix", Some(&s));
    let mut sim = sim(&[stored.clone(), sub(2, "Stage Mix", None)]);
    sim.found(&s, 10, None);
    sim.report(1, playing());
    sim.now = 500;
    assert!(sim.at(500).is_empty());
    assert!(sim.report(1, playing()).is_empty());
    assert!(sim.found(&s, 10, None).is_empty());
    assert!(sim.upsert(&stored).is_empty());
    assert!(sim.device(true).is_empty());
    assert!(sim.lost("Nobody", 99).is_empty());
    assert!(sim.report(9, playing()).is_empty());
    // Counters and delay are read through state(), not announced.
    let acts = sim.report(
        1,
        Report {
            delay_ms: Some(3.5),
            counters: [1, 2, 3, 4],
            ..playing()
        },
    );
    assert!(acts.is_empty());
    let state = sim.r.state(1).unwrap();
    assert_eq!(state.delay_ms, Some(3.5));
    assert_eq!(state.counters, [1, 2, 3, 4]);
    assert_eq!(state.last_heard_unix_ms, None);
}

#[test]
fn a_change_of_state_and_flag_together_is_one_changed_and_one_say() {
    let mut sim = sim(&[with_identity(sub(1, "Desk Mix", None), "unit-a")]);
    let s = stream("Desk Mix", "239.10.0.1", 5004);
    let acts = sim.found(&s, 10, Some("unit-b"));
    assert_eq!(sim.fine(1), Fine::Found);
    assert!(sim.flags(1).unit_replaced);
    let line = said(&acts, 1).unwrap();
    assert!(
        line.contains("found") && line.contains("unit replaced"),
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
    sim.found(&s, 10, None);
    sim.report(1, playing());
    sim.lost("Desk Mix", 10);
    let moved = stream("Desk Mix", "239.10.0.9", 5006);
    assert_eq!(joins(&sim.found(&moved, 10, None)), vec![&moved]);
    sim.now = 6_000;
    let acts = sim.report(
        1,
        Report {
            ptp: Some(false),
            ptp_locked: true,
            ..playing()
        },
    );
    assert!(
        acts.contains(&Action::Join {
            id: 1,
            stream: moved.clone(),
            wait_for_ptp_ms: PTP_WAIT_MS,
            stream_clock: false,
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
    sim.found(&slow, 10, None);
    assert_eq!(sim.fine(1), Fine::FormatMismatch);
    let acts = sim.lost("Desk Mix", 10);
    assert!(joins(&acts).is_empty(), "{acts:?}");
    assert_eq!(sim.fine(1), Fine::FormatMismatch);
    assert!(sim.at(30_000).is_empty());
    // Only a sighting that fits clears it.
    assert_eq!(joins(&sim.found(&s, 10, None)), vec![&s]);
    assert_eq!(sim.fine(1), Fine::Found);
}

// Fix round 1: an operator rename is a new source.

#[test]
fn an_operator_rename_leaves_the_old_stream_and_waits_for_the_new_name() {
    let s = stream("Desk Mix", "239.10.0.1", 5004);
    let stored = sub(1, "Desk Mix", Some(&s));
    let mut sim = sim(std::slice::from_ref(&stored));
    sim.found(&s, 10, None);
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
    assert!(
        sim.found(&s, 10, None).is_empty(),
        "the old stream is not heard"
    );
    assert!(sim.upsert(&renamed).is_empty());
    let stage = stream("Stage Mix", "239.10.0.2", 5004);
    assert_eq!(joins(&sim.found(&stage, 20, None)), vec![&stage]);
    assert_eq!(sim.fine(1), Fine::Found);
}

#[test]
fn an_operator_rename_is_not_undone_by_the_old_unit() {
    let s = stream("Desk Mix", "239.10.0.1", 5004);
    let stored = with_identity(sub(1, "Desk Mix", Some(&s)), "unit-a");
    let mut sim = sim(std::slice::from_ref(&stored));
    sim.found(&s, 10, Some("unit-a"));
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
        grandmaster_changed: false,
        failed: None,
        delay_ms: None,
        counters: [0; 4],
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

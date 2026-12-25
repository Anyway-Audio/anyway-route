// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

use anyway_stream_proto::pcm::Encoding;
use anyway_stream_proto::ptp::ClockIdentity;

use super::super::document::tests::{device, receiver};
use super::*;

const LEADER: [u8; 8] = [2, 0, 0, 0xff, 0xfe, 0, 0, 1];
const CLOCK: LineClock = LineClock {
    domain: 0,
    leader: Some(LEADER),
    leader_ms: None,
};

fn stream(ref_clock: RefClock) -> StreamInfo {
    StreamInfo {
        name: "Stage box : 1".into(),
        origin: Ipv4Addr::new(192, 0, 2, 20),
        session_id: 1,
        session_version: 1,
        destination: Ipv4Addr::new(239, 69, 1, 1),
        port: 5004,
        ttl: 32,
        payload_type: 97,
        encoding: Encoding::L24,
        sample_rate: 48_000,
        channels: 2,
        frames_per_packet: 48,
        ref_clock,
        media_clock_offset: Some(0),
        source: None,
    }
}

fn ptp(leader: [u8; 8], domain: u8) -> RefClock {
    RefClock::Ptp {
        grandmaster: ClockIdentity(leader),
        domain,
    }
}

#[test]
fn a_source_is_sent_on_only_when_it_may_play_and_is_on_the_lines_clock() {
    use SourceState::{Loop, NoChannel, NoClock, OtherClock, Sent, Silent};
    let mut other = LEADER;
    other[7] = 9;
    let ours = || ptp(LEADER, 0);
    let (rec, found) = (Fine::Receiving, Fine::Found);
    type Row<'a> = (
        &'a str,
        Fine,
        RefClock,
        u16,
        Option<bool>,
        Option<u64>,
        (SourceState, bool),
    );
    #[rustfmt::skip]
    let rows: Vec<Row<'_>> = vec![
        ("plays", rec, ours(), 1, Some(true), None, (Sent, true)),
        ("its last channel", rec, ours(), 2, Some(true), None, (Sent, true)),
        ("not heard yet: given to the runner", found, ours(), 1, Some(true), None, (Silent, true)),
        ("its clock not told yet", rec, ours(), 1, None, None, (Silent, false)),
        ("traceable time", rec, RefClock::PtpTraceable, 1, Some(true), None, (Sent, true)),
        ("silent, its session still there", Fine::Missing, ours(), 1, Some(true), None, (Silent, true)),
        ("two of its name", Fine::Conflict, ours(), 1, Some(true), None, (Silent, false)),
        ("not as described", Fine::FormatMismatch, ours(), 1, Some(true), None, (Silent, false)),
        ("held", Fine::Held, ours(), 1, Some(true), None, (Silent, false)),
        ("no such channel", rec, ours(), 3, Some(true), None, (NoChannel, false)),
        ("channel 0", rec, ours(), 0, Some(true), None, (NoChannel, false)),
        ("another domain", rec, ptp(LEADER, 1), 1, Some(true), None, (OtherClock, false)),
        ("another leader from the start", rec, ptp(other, 0), 1, Some(true), None, (OtherClock, false)),
        ("another leader just now", rec, ptp(other, 0), 1, Some(true), Some(1_000), (Sent, true)),
        ("another leader for long", rec, ptp(other, 0), 1, Some(true), Some(LEADER_FIRST_MS), (OtherClock, false)),
        ("timed by its packets", rec, ours(), 1, Some(false), None, (NoClock, false)),
        ("its own clock", rec, RefClock::Local, 1, Some(true), None, (NoClock, false)),
        ("says no clock", rec, RefClock::Unknown, 1, Some(true), None, (NoClock, false)),
    ];
    let none = |_: Ipv4Addr| false;
    for (what, fine, clock, from, ptp, other_leader_ms, want) in rows {
        let s = stream(clock);
        let r = Received {
            fine,
            stream: Some(&s),
            clock: None,
            ptp,
            other_leader_ms,
        };
        assert_eq!(source_state(&r, from, CLOCK, &none), want, "{what}");
        // Without a session, or while it only listens, never.
        let r = Received { stream: None, ..r };
        assert!(
            !source_state(&r, from, CLOCK, &none).1,
            "{what}, no session"
        );
    }
    let s = stream(ours());
    let r = Received {
        fine: rec,
        stream: Some(&s),
        clock: None,
        ptp: Some(true),
        other_leader_ms: None,
    };
    // The sender played is another than the one whose description is followed.
    for (its, want) in [(ours(), Sent), (RefClock::Local, NoClock)] {
        let r = Received {
            clock: Some(&its),
            ..r
        };
        assert_eq!(source_state(&r, 1, CLOCK, &none).0, want);
    }
    let line = |a: Ipv4Addr| a == s.destination;
    assert_eq!(source_state(&r, 1, CLOCK, &line), (Loop, false));
    // The engine's own leader changed: its sources have the time to say so too.
    let s = stream(ptp(other, 0));
    for (ago, after, want) in [
        (0, Some(30_000), (Sent, true)),
        (LEADER_SAID_MS - 1, Some(LEADER_SAID_MS - 1), (Sent, true)),
        (LEADER_SAID_MS, Some(LEADER_SAID_MS), (OtherClock, false)),
        (0, None, (OtherClock, false)),
    ] {
        let r = Received {
            stream: Some(&s),
            other_leader_ms: after,
            ..r
        };
        let clock = LineClock {
            leader_ms: Some(ago),
            ..CLOCK
        };
        assert_eq!(
            source_state(&r, 1, clock, &none),
            want,
            "{ago} ms, {after:?}"
        );
    }
    // The leader is not known: the domain alone counts.
    let unknown = LineClock {
        leader: None,
        ..CLOCK
    };
    assert_eq!(source_state(&r, 1, unknown, &none), (Sent, true));
}

#[test]
fn a_persons_subscription_stands_for_a_source_only_by_name_and_unit() {
    let sub = Subscription {
        id: 1,
        label: String::new(),
        name: "Stage box : 1".into(),
        identity: Some("device=aa".into()),
        enabled: true,
        follow: Some(Follow::Name),
        last_ptp: true,
        redundant_set: 0,
        map: Vec::new(),
        paths: Vec::new(),
    };
    let of = |s: &Subscription, unit| may_share(s, "Stage box : 1", unit);
    assert!(of(&sub, None));
    assert!(of(&sub, Some("device=aa")));
    assert!(!of(&sub, Some("device=bb")), "known by another unit");
    let is = |change: fn(&mut Subscription)| {
        let mut s = sub.clone();
        change(&mut s);
        of(&s, None)
    };
    assert!(!is(|s| s.enabled = false));
    assert!(!is(|s| s.name.push('0')));
    // Whoever sends at an address is not a source a person chose by name.
    assert!(!is(|s| s.follow = Some(Follow::Address)));
    assert!(!is(|s| s.follow = Some(Follow::Sdp)));
    assert!(!is(|s| s.follow = None));
}

/// The table of the design's section 3: identity decides, never the name alone, and never an
/// address.
#[test]
fn how_a_receiver_is_seen() {
    let dante = |name: &str, n: Option<u8>, host: u8| FoundEngine {
        name: name.into(),
        address: format!("192.0.2.{host}"),
        aid: n.map_or([0; 16], |n| device(n).0),
        caps: CAP_DANTE_FOUND,
        ..FoundEngine::default()
    };
    let r = receiver(1); // "Amp 1"
    let look = |found: &[FoundEngine]| match seen(&r, found) {
        Seen::Itself(name) => format!("itself as {name}"),
        Seen::Other(id) => format!("other {}", id == device(2)),
        Seen::ByName => "by name".into(),
        Seen::No => "no".into(),
    };
    assert_eq!(look(&[dante("Amp 1", Some(1), 5)]), "itself as Amp 1");
    assert_eq!(look(&[dante("Left", Some(1), 5)]), "itself as Left");
    let both = [dante("Amp 1", Some(2), 6), dante("Left", Some(1), 5)];
    assert_eq!(look(&both), "itself as Left", "identity before the name");
    assert_eq!(look(&[dante("Amp 1", Some(2), 5)]), "other true");
    assert_eq!(look(&[dante("Amp 1", None, 5)]), "by name");
    // Another device at its old address is nothing to it.
    assert_eq!(look(&[dante("Amp 9", Some(9), 5)]), "no");
    // Nor is one that is no Dante device.
    let mut computer = dante("Amp 1", Some(1), 5);
    computer.caps = 1;
    assert_eq!(look(&[computer]), "no");
}

#[test]
fn no_word_of_a_receiver_says_that_it_plays() {
    let all = [
        ReceiverState::Here,
        ReceiverState::Renamed { was: "Amp".into() },
        ReceiverState::OtherUnit {
            device: device(2),
            model: String::new(),
        },
        ReceiverState::ByNameOnly,
        ReceiverState::Gone {
            since_unix_ms: Some(1),
        },
        ReceiverState::Unknown,
    ];
    let words: Vec<_> = all.iter().map(|s| s.words("Stage left amp")).collect();
    assert_eq!(
        words,
        [
            None,
            Some("Renamed: was Amp".into()),
            Some("Another unit answers to Stage left amp. Check its subscription".into()),
            Some("By name only: check".into()),
            Some("Stage left amp: not here".into()),
            None,
        ]
    );
    for w in words.into_iter().flatten() {
        let w = w.to_lowercase();
        assert!(!w.contains("playing") && !w.contains("connected"), "{w}");
    }
}

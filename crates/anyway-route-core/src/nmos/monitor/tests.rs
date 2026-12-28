// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

use super::*;
use crate::patch::PathEntry;

fn link(name: &str, up: Option<bool>) -> Link {
    Link {
        name: name.into(),
        up,
    }
}

fn level(r: &Reading) -> u8 {
    match r {
        Reading::NotUsed => 0,
        Reading::Healthy => 1,
        Reading::PartiallyHealthy(_) => 2,
        Reading::Unhealthy(_) => 3,
        Reading::NotMeasured(_) => 9,
    }
}

#[test]
fn a_link_is_up_only_when_the_system_says_so_or_packets_come_in_on_it() {
    let (a, b) = (link("eth0", Some(true)), link("eth1", Some(false)));
    let u = link("en0", None);
    for (links, heard, want, words) in [
        (vec![a.clone()], vec![], 1, ""),
        (vec![b.clone()], vec![], 3, "eth1 is down"),
        (vec![b.clone()], vec![true], 3, "eth1 is down"),
        (vec![a.clone(), b.clone()], vec![], 2, "eth1 is down"),
        (
            vec![b.clone(), link("eth2", Some(false))],
            vec![],
            3,
            "eth1, eth2 are down",
        ),
        (vec![u.clone()], vec![], 9, "en0"),
        (vec![u.clone()], vec![false], 9, "en0"),
        (vec![u.clone()], vec![true], 1, ""),
        (vec![a, u.clone()], vec![true, false], 9, "en0"),
        (vec![u, b], vec![], 2, "eth1 is down"),
        (vec![], vec![], 9, "not known"),
    ] {
        let r = link_reading(&links, &heard);
        assert_eq!(level(&r), want, "{links:?}");
        assert!(format!("{r:?}").contains(words), "{r:?}");
    }
}

fn point(lost: u32, late: u32) -> Option<LinkPoint> {
    Some(LinkPoint {
        lost,
        late,
        ..LinkPoint::default()
    })
}

#[test]
fn a_connection_is_healthy_only_while_packets_come_whole_and_in_time() {
    let none = Flags::default();
    let ok = point(0, 0);
    assert_eq!(
        connection_reading(Fine::Receiving, none, ok, Trouble::None),
        Reading::Healthy
    );
    // Not counted yet: not healthy.
    assert_eq!(
        level(&connection_reading(
            Fine::Receiving,
            none,
            None,
            Trouble::None
        )),
        9
    );
    for last in [point(1, 0), point(0, 1), point(2, 3)] {
        assert_eq!(
            level(&connection_reading(
                Fine::Receiving,
                none,
                last,
                Trouble::None
            )),
            3
        );
    }
    for fine in [
        Fine::Missing,
        Fine::Found,
        Fine::Conflict,
        Fine::FormatMismatch,
        Fine::NoOutputDevice,
        Fine::NoOutputs,
    ] {
        assert_eq!(
            level(&connection_reading(fine, none, ok, Trouble::None)),
            3,
            "{fine:?}"
        );
        assert_ne!(level(&stream_reading(fine, none, false)), 1, "{fine:?}");
    }
    // One of two paths: what BCP-008-01 calls a loss recovered.
    for flags in [
        Flags {
            first_path_down: true,
            ..none
        },
        Flags {
            second_path_down: true,
            ..none
        },
        Flags {
            second_path_not_played: true,
            ..none
        },
    ] {
        assert_eq!(
            level(&connection_reading(
                Fine::Receiving,
                flags,
                ok,
                Trouble::None
            )),
            2
        );
    }
    assert_eq!(
        stream_reading(Fine::Receiving, none, false),
        Reading::Healthy
    );
    let resyncing = Flags {
        resyncing: true,
        ..none
    };
    assert_eq!(level(&stream_reading(Fine::Receiving, resyncing, false)), 2);
    // Another unit's audio is not what was asked for, however well it comes.
    let replaced = Flags {
        unit_replaced: true,
        ..none
    };
    assert_eq!(level(&stream_reading(Fine::Receiving, replaced, false)), 2);
    assert_eq!(level(&stream_reading(Fine::FormatMismatch, none, false)), 3);
    assert_eq!(level(&stream_reading(Fine::Missing, none, false)), 9);
    // Not played is worse than what else there is to say; with no packets there is none of it.
    assert_eq!(level(&stream_reading(Fine::Receiving, none, true)), 3);
    assert_eq!(level(&stream_reading(Fine::Receiving, replaced, true)), 3);
    assert_eq!(level(&stream_reading(Fine::Missing, none, true)), 9);
}

#[test]
fn a_stream_that_stops_or_drops_out_is_seen_before_the_engine_calls_it_missing() {
    let ok = point(0, 0);
    for trouble in [Trouble::NoPackets, Trouble::Dropout] {
        let r = connection_reading(Fine::Receiving, Flags::default(), ok, trouble);
        assert_eq!(level(&r), 3);
    }
    let mut h = Heard {
        received: 0,
        moved_ms: 0,
        dropouts: 0,
        dropped_ms: None,
    };
    let counts = |received, dropouts| Counts {
        received,
        dropouts,
        ..Counts::default()
    };
    assert_eq!(h.read(&counts(100, 0), 1_000), Trouble::None);
    assert_eq!(h.read(&counts(100, 0), 1_499), Trouble::None);
    assert_eq!(h.read(&counts(100, 0), 1_500), Trouble::NoPackets);
    assert_eq!(h.read(&counts(120, 1), 1_600), Trouble::Dropout);
    assert_eq!(h.read(&counts(900, 1), 2_599), Trouble::Dropout);
    assert_eq!(h.read(&counts(901, 1), 2_600), Trouble::None);
}

const LEADER: &str = "00-1D-C1-FF-FE-12-34-56";
const OWN: &str = "02-00-00-FF-FE-00-00-01";

fn clock(role: ClockRole, locked: bool) -> ClockState {
    ClockState {
        role,
        locked,
        leader: (role == ClockRole::Following).then(|| LEADER.into()),
        own_identity: Some(OWN.into()),
        ..ClockState::default()
    }
}

#[test]
fn the_engines_clock_is_healthy_only_when_locked_to_a_leader() {
    let (none, internal) = clock_reading(&ClockState::none(0));
    assert_eq!((level(&none), internal.as_deref()), (0, Some("internal")));
    let at = |role, locked| {
        let (r, s) = clock_reading(&clock(role, locked));
        (level(&r), s)
    };
    assert_eq!(at(ClockRole::Leading, true), (0, Some(OWN.into())));
    assert_eq!(at(ClockRole::Following, true), (1, Some(LEADER.into())));
    assert_eq!(at(ClockRole::Following, false), (3, None));
    assert_eq!(at(ClockRole::Alone, false), (3, None));
}

fn subscription(refclk: Option<&str>) -> Subscription {
    let sdp = refclk.map(|r| {
        format!(
            "v=0\r\no=- 1 1 IN IP4 192.0.2.9\r\ns=x\r\nc=IN IP4 239.69.1.1/32\r\nt=0 0\r\nm=audio 5004 RTP/AVP 97\r\na=rtpmap:97 L24/48000/2\r\na=ptime:1\r\n{r}a=mediaclk:direct=0\r\n"
        )
    });
    Subscription {
        id: 1,
        label: "x".into(),
        name: "x".into(),
        identity: None,
        follow: None,
        enabled: true,
        last_ptp: true,
        redundant_set: 0,
        delay_us: None,
        map: vec![],
        paths: vec![PathEntry { endpoint: 1, sdp }],
    }
}

#[test]
fn a_receiver_is_synchronised_by_what_times_its_stream() {
    let ptp = format!("a=ts-refclk:ptp=IEEE1588-2008:{LEADER}:0\r\n");
    let other = format!("a=ts-refclk:ptp=IEEE1588-2008:{LEADER}:5\r\n");
    let locked = clock(ClockRole::Following, true);
    let alone = clock(ClockRole::Alone, false);
    let at = |refclk: Option<&str>, fine, flags, clock: &ClockState| {
        let s = subscription(refclk);
        let (r, source) = receiver_clock_reading(Some((&s, fine, flags)), clock);
        (level(&r), source)
    };
    let none = Flags::default();
    let own_time = Flags {
        stream_clock: true,
        ..none
    };
    let holdover = Flags {
        clock_holdover: true,
        ..none
    };
    let got = Fine::Receiving;
    assert_eq!(at(Some(&ptp), got, none, &locked), (1, Some(LEADER.into())));
    assert_eq!(at(Some(&ptp), got, holdover, &locked), (3, None));
    assert_eq!(at(Some(&ptp), got, own_time, &alone), (3, None));
    assert_eq!(
        at(Some(&ptp), got, own_time, &locked),
        (2, Some(LEADER.into()))
    );
    assert_eq!(at(Some(&ptp), Fine::Missing, none, &alone), (3, None));
    // Another domain's clock times it: its leader is not known here.
    assert_eq!(at(Some(&other), got, none, &alone), (1, None));
    // No PTP asked for: none used, and none missed.
    assert_eq!(
        at(Some(""), got, own_time, &alone),
        (0, Some("internal".into()))
    );
    assert_eq!(at(None, got, none, &locked), (9, None));
    // Nothing received: the engine's own clock.
    assert_eq!(
        receiver_clock_reading(None, &locked),
        clock_reading(&locked)
    );
}

#[test]
fn a_send_is_healthy_only_while_its_packets_leave() {
    let locked = clock(ClockRole::Following, true);
    let none = SendFlags::default();
    let (t, e, (s, source)) = send_readings(SendFine::Sending, none, false, false, &locked);
    assert_eq!([level(&t), level(&e), level(&s)], [1, 1, 1]);
    assert_eq!(source.as_deref(), Some(LEADER));
    let (t, e, _) = send_readings(SendFine::Sending, none, true, true, &locked);
    assert_eq!([level(&t), level(&e)], [3, 2]);
    let failing = SendFlags {
        packets_failing: true,
        ..none
    };
    let (t, ..) = send_readings(SendFine::Sending, failing, false, false, &locked);
    assert_eq!(level(&t), 3);
    for fine in [
        SendFine::Opening,
        SendFine::NeedsWired,
        SendFine::NoNetwork,
        SendFine::NoClock,
        SendFine::NoSource,
        SendFine::SourceMissing,
        SendFine::Failed,
        SendFine::Unsupported,
        SendFine::Conflict,
        SendFine::NameConflict,
    ] {
        let (t, e, _) = send_readings(fine, none, false, false, &locked);
        assert_eq!(level(&t), 3, "{fine:?}");
        assert_ne!(level(&e), 1, "{fine:?}");
    }
    // On its own clock: PTP is not used, whatever it does.
    let own = SendFlags {
        own_clock: true,
        ..none
    };
    let alone = clock(ClockRole::Alone, false);
    let (.., (s, source)) = send_readings(SendFine::Sending, own, false, false, &alone);
    assert_eq!((level(&s), source.as_deref()), (0, Some("internal")));
    let (.., (s, _)) = send_readings(SendFine::NoClock, none, false, false, &alone);
    assert_eq!(level(&s), 3);
}

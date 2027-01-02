// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

//! Rules 20 to 22: whose audio is played. By hand first, then over random sequences of units
//! that come, go, take over each other's names and addresses, and of engines started again. The
//! table that decides among the senders heard has its own tests, in `who`.

use anyway_control_face::{
    Change, EndpointId, FaceTime, MapEntry as FaceMap, ReceiverConfig, StreamRef,
};
use anyway_control_nmos::is05::{ReceiverLeg, ReceiverStaged, TransportFile};

mod accepted;
mod networks;

use super::*;
use crate::control::host::edit;
use crate::core::Core;
use crate::nmos::connection::activate_receiver;
use crate::store::{Loaded, Store};

const GROUP: &str = "239.10.0.1";
const SECOND: &str = "239.20.0.1";

fn host(n: u8) -> Ipv4Addr {
    Ipv4Addr::new(192, 0, 2, n)
}

/// `name` from host `n`, session `session`, at `group`.
fn from(name: &str, n: u8, session: u64, group: &str) -> StreamInfo {
    StreamInfo {
        origin: host(n),
        session_id: session,
        ..stream(name, group, 5004)
    }
}

/// `a` heard for a whole window, sending the stream `ssrc`: every sender's count goes by the
/// clock, so two that send one stream send the same packets.
fn sends(a: Ipv4Addr, ssrc: u32, now: u64) -> Heard {
    Heard {
        from: a,
        packets: LISTEN_MS as u32,
        ssrc,
        sequence: now as u16,
        timestamp: (now as u32).wrapping_mul(48),
    }
}

/// The runner's part: 100 ms in which these hosts send to the first path, and these to the
/// second, each with the host whose stream it is.
fn on_air_both(sim: &mut Sim, one: &[u8], two: &[(u8, u8)]) -> Vec<Action> {
    let one: Vec<_> = one.iter().map(|n| (*n, *n)).collect();
    on_air_as(sim, &one, two)
}

/// The same, each host with the stream it sends on the first path too: another number is another
/// start, or another unit at that address.
fn on_air_as(sim: &mut Sim, one: &[(u8, u8)], two: &[(u8, u8)]) -> Vec<Action> {
    on_air_beside(sim, one, two, None)
}

/// The same, with those heard where it listens beside what plays (rule 26).
fn on_air_beside(
    sim: &mut Sim,
    one: &[(u8, u8)],
    two: &[(u8, u8)],
    beside: Option<&[u8]>,
) -> Vec<Action> {
    sim.now += LISTEN_MS;
    let now = sim.now;
    let of = |n: u8, ssrc: u8| sends(host(n), ssrc.into(), now);
    let paths = [
        one.iter().map(|(n, s)| of(*n, *s)).collect::<Vec<_>>(),
        two.iter().map(|(n, s)| of(*n, *s)).collect(),
    ];
    let Some(j) = sim.r.subs[&1].joined.as_ref() else {
        return sim.at(now);
    };
    let plays = [0, 1].map(|p| j.from[p].is_some_and(|a| paths[p].iter().any(|h| h.from == a)));
    let any = plays[0] || plays[1];
    let mut report = playing();
    report.playing = any;
    report.packet_age_ms = if any {
        Some(0)
    } else {
        j.last_packet_ms.map(|t| now - t)
    };
    if j.second.is_some() {
        let of = |on| {
            if on {
                PathState::Active
            } else {
                PathState::Silent
            }
        };
        report.second_path = SecondPath::Played {
            paths: plays.map(of),
        };
    }
    let closed = j.second.is_some() && plays != [true; 2];
    let quiet = !any && j.last_packet_ms.is_none_or(|t| now - t >= 1_000);
    if j.listening || quiet || closed || j.watch {
        report.look = Look { number: now, paths };
    }
    report.beside = beside.map(|hosts| Window {
        number: now,
        heard: hosts.iter().map(|n| of(*n, *n)).collect(),
    });
    let mut acts = sim.report(1, report);
    acts.extend(sim.at(now));
    acts
}

fn on_air(sim: &mut Sim, hosts: &[u8]) -> Vec<Action> {
    on_air_both(sim, hosts, &[])
}

/// The same for `ms`.
fn on_air_for(sim: &mut Sim, ms: u64, hosts: &[u8]) -> Vec<Action> {
    (0..ms / LISTEN_MS)
        .flat_map(|_| on_air(sim, hosts))
        .collect()
}

/// Whose audio is played now.
fn plays(sim: &Sim) -> Option<Ipv4Addr> {
    let sub = &sim.r.subs[&1];
    let from = sub.joined.as_ref()?.from[0];
    from.filter(|_| sub.state.fine == Fine::Receiving)
}

/// Whom the joins among `acts` take, on the first path; None: they listen.
fn takes(acts: &[Action]) -> Vec<Option<Ipv4Addr>> {
    acts.iter()
        .filter_map(|a| match a {
            Action::Join { from, .. } => Some(from[0]),
            _ => None,
        })
        .collect()
}

fn untouched(acts: &[Action]) -> bool {
    leaves(acts) + joins(acts).len() == 0
}

fn all_said(acts: &[Action]) -> String {
    let lines = acts.iter().filter_map(|a| match a {
        Action::Say { line, .. } => Some(line.as_str()),
        _ => None,
    });
    lines.collect::<Vec<_>>().join("; ")
}

fn kept(acts: &[Action]) -> Option<Unit> {
    acts.iter().rev().find_map(|a| match a {
        Action::Remember {
            identity: Some(i), ..
        } => Unit::parse(i),
        _ => None,
    })
}

fn state(sim: &Sim) -> &State {
    sim.r.state(1).unwrap()
}

/// "Pulpit" announced from host 1, and received from host `n`.
fn pulpit_from(n: u8) -> Sim {
    let mut sim = sim(&[sub(1, "Pulpit", None)]);
    sim.found(&from("Pulpit", 1, 11, GROUP), 1);
    // One that its announcement does not give is known once it has sent for a while.
    let ms = if n == 1 { 1_000 } else { NEWCOMER_MS + 1_000 };
    let acts = on_air_for(&mut sim, ms, &[n]);
    assert_eq!(plays(&sim), Some(host(n)));
    if n != 1 {
        // However long it plays: nothing says that it is the one announced.
        assert_eq!(kept(&acts), None);
        return sim;
    }
    let unit = kept(&acts).expect("the unit is remembered");
    assert_eq!(unit.from, Some(host(n)));
    assert_eq!(unit.session, Some((host(1), 11)));
    assert_eq!(unit.last.map(|l| l.from.0), Some(host(n)));
    sim
}

fn pulpit() -> Sim {
    pulpit_from(1)
}

/// The engine starts again, "Pulpit" played from host 9 before.
fn started_again() -> Sim {
    let text = "from=192.0.2.9;session=192.0.2.1/11;last=192.0.2.9@239.10.0.1:5004;by=announcement";
    let stored = from("Pulpit", 1, 11, GROUP);
    sim(&[with_identity(sub(1, "Pulpit", Some(&stored)), text)])
}

/// Nobody sends for 2.5 s.
fn falls_silent(sim: &mut Sim) -> Vec<Action> {
    let acts = on_air_for(sim, 2_500, &[]);
    assert_eq!(sim.fine(1), Fine::Missing);
    acts
}

// Rule 20

#[test]
fn an_address_taken_by_another_name_is_left_and_both_are_named() {
    let mut sim = pulpit();
    sim.lost_as(&key(1, 11));
    falls_silent(&mut sim);
    let acts = sim.found(&from("Dressing room", 3, 33, GROUP), 3);
    assert_eq!(leaves(&acts), 1);
    assert!(joins(&acts).is_empty());
    assert_eq!(
        said(&acts, 1),
        Some("Pulpit is gone; its address is now used by Dressing room")
    );
    assert_eq!(state(&sim).taken.as_deref(), Some("Dressing room"));
    // It stays silent, whatever time passes and whoever sends.
    assert!(joins(&on_air_for(&mut sim, 120_000, &[3])).is_empty());
    assert_eq!(sim.fine(1), Fine::Missing);
    // The other goes: the stored address is listened to again. Who sent there was not to be told:
    // a lone sender waits, whoever it is, until its own name is announced.
    assert_eq!(takes(&sim.lost_as(&key(3, 33))), [None]);
    assert_eq!(state(&sim).taken, None);
    on_air_for(&mut sim, 1_000, &[3]);
    assert_eq!(state(&sim).stranger, Some(Stranger::NotYet(host(3))));
    on_air_for(&mut sim, 3_000, &[1]);
    assert_eq!(state(&sim).stranger, Some(Stranger::NotYet(host(1))));
    sim.found(&from("Pulpit", 1, 12, GROUP), 1);
    on_air_for(&mut sim, 300, &[1]);
    assert_eq!(plays(&sim), Some(host(1)));
}

#[test]
fn an_engine_started_after_the_address_was_taken_leaves_it_at_the_announcement() {
    let stored = from("Pulpit", 1, 11, GROUP);
    let text = "from=192.0.2.1;session=192.0.2.1/11;last=192.0.2.1@239.10.0.1:5004;by=announcement";
    let mut sim = sim(&[with_identity(sub(1, "Pulpit", Some(&stored)), text)]);
    assert_eq!(takes(&sim.start), [None], "it listens");
    on_air_for(&mut sim, 1_000, &[3]);
    assert_eq!(plays(&sim), None, "not its own sender");
    let acts = sim.found(&from("Dressing room", 3, 33, GROUP), 3);
    assert_eq!(leaves(&acts), 1);
}

#[test]
fn a_lost_announcement_does_not_stop_audio_still_coming_from_its_sender() {
    let mut sim = pulpit();
    assert!(sim.lost_as(&key(1, 11)).is_empty());
    let acts = sim.found(&from("Dressing room", 3, 33, GROUP), 3);
    assert!(untouched(&acts), "{acts:?}");
    assert_eq!(state(&sim).shared.as_deref(), None);
    // Both send: the session goes on with the one it has, and it is said that two have it.
    let acts = on_air_for(&mut sim, 20_000, &[1, 3]);
    assert!(untouched(&acts), "{acts:?}");
    assert_eq!(state(&sim).shared.as_deref(), Some("Dressing room"));
    // Its own stops: the other is not taken for it, and the address is the other's now.
    let acts = on_air_for(&mut sim, 2_500, &[3]);
    assert_eq!(leaves(&acts), 1);
    assert_eq!(state(&sim).taken.as_deref(), Some("Dressing room"));
    assert_eq!(state(&sim).shared, None);
}

#[test]
fn a_sender_no_announcement_gives_plays_on_when_another_name_comes_unless_that_one_gives_it() {
    for lost in [false, true] {
        let mut sim = pulpit_from(9);
        on_air_for(&mut sim, NEWCOMER_MS, &[9]);
        if lost {
            sim.lost_as(&key(1, 11));
        }
        // Announced from an address that is not the sender's.
        assert!(untouched(&sim.found(&from("Vox", 3, 33, GROUP), 3)));
        assert!(untouched(&on_air_for(&mut sim, 5_000, &[9, 3])));
        assert_eq!(plays(&sim), Some(host(9)));
        // One that gives the very address: that is whose it is.
        let acts = sim.found(&from("Drums", 9, 99, GROUP), 9);
        assert!(!untouched(&acts), "{acts:?}");
        on_air_for(&mut sim, 3_000, &[9]);
        assert_eq!(plays(&sim), None);
    }
}

/// Two announce its name while a sender that neither gives plays: it may be either's, also when
/// one of the two is gone before the sender is confirmed.
#[test]
fn a_sender_that_may_be_of_an_announcement_gone_since_is_renamed_with_it() {
    let mut sim = sim(&[sub(1, "Pulpit", None)]);
    sim.found(&from("Pulpit", 1, 11, GROUP), 1);
    sim.found(&from("Pulpit", 3, 33, GROUP), 3);
    on_air_for(&mut sim, 10_000, &[9]);
    sim.lost_as(&key(3, 33));
    on_air_for(&mut sim, NEWCOMER_MS + 5_000, &[9]);
    assert_eq!(plays(&sim), Some(host(9)));
    sim.found(&from("Vox", 3, 33, GROUP), 3);
    on_air_for(&mut sim, 3_000, &[9]);
    assert_eq!(plays(&sim), None);
    assert!(state(&sim).stranger.is_some());
}

#[test]
fn after_a_gap_two_names_at_one_address_are_not_told_and_none_is_played() {
    let mut sim = pulpit_from(9);
    sim.found(&from("Vox", 3, 33, GROUP), 3);
    on_air_for(&mut sim, 1_000, &[9]);
    falls_silent(&mut sim);
    on_air_for(&mut sim, 60_000, &[9]);
    assert_eq!(plays(&sim), None);
    assert_eq!(
        state(&sim).stranger,
        Some(Stranger::Contested("Vox".into()))
    );
    // The address its own announcement gives is told.
    on_air_for(&mut sim, 500, &[9, 1]);
    assert_eq!(plays(&sim), Some(host(1)));
}

#[test]
fn a_unit_renamed_is_not_played_under_its_old_name() {
    // From whatever address it sends.
    for n in [1, 9] {
        // The same session announces another name: a new version, with no withdrawal.
        let mut sim = pulpit_from(n);
        let acts = sim.found_as(&from("Vox 3", 1, 11, GROUP), &key(1, 11));
        assert_eq!(leaves(&acts), 1);
        assert_eq!(state(&sim).taken.as_deref(), Some("Vox 3"));
        on_air_for(&mut sim, 60_000, &[n]);
        assert_eq!(plays(&sim), None);
        // A new session does, the old one's withdrawal not heard.
        let mut sim = pulpit();
        assert_eq!(leaves(&sim.found(&from("Vox 3", 1, 12, GROUP), 1)), 1);
        // The new one goes: the old one still announced is given back.
        assert_eq!(joins(&sim.lost_as(&key(1, 12))).len(), 1);
    }
}

#[test]
fn a_unit_renamed_and_silent_since_is_played_when_a_person_routes_it_again() {
    let mut sim = sim(&[sub(1, "Pulpit", None)]);
    // It was "Vox", and that announcement has not timed out.
    sim.found(&from("Vox", 1, 11, GROUP), 1);
    sim.now = 1_000;
    sim.found(&from("Pulpit", 1, 12, GROUP), 1);
    on_air_for(&mut sim, 1_000, &[1]);
    assert_eq!(plays(&sim), Some(host(1)));
    falls_silent(&mut sim);
    assert_eq!(state(&sim).taken.as_deref(), Some("Vox"));
    assert!(state(&sim).untold);
    let acts = sim.call(|r, now| r.accept(now, 1));
    assert_eq!(takes(&acts), [None]);
    assert_eq!(state(&sim).taken, None);
    on_air_for(&mut sim, 500, &[1]);
    assert_eq!(plays(&sim), Some(host(1)));
    // Left alone, it is played again once the old name has timed out.
    falls_silent(&mut sim);
    assert_eq!(joins(&sim.lost_as(&key(1, 11))).len(), 1);
    on_air_for(&mut sim, 500, &[1]);
    assert_eq!(plays(&sim), Some(host(1)));
}

#[test]
fn a_unit_renamed_and_started_again_since_is_still_not_told_from_its_old_name() {
    let mut sim = sim(&[sub(1, "Pulpit", None)]);
    sim.found(&from("Vox", 1, 11, GROUP), 1);
    sim.now = 1_000;
    sim.found(&from("Pulpit", 1, 12, GROUP), 1);
    // Another session under the new name replaces the one that replaced "Vox".
    sim.now = 2_000;
    sim.found(&from("Pulpit", 1, 13, GROUP), 1);
    on_air_for(&mut sim, 1_000, &[1]);
    falls_silent(&mut sim);
    assert_eq!(state(&sim).taken.as_deref(), Some("Vox"));
    assert!(state(&sim).untold);
    // "Vox" has timed out: its own sender is listened for again.
    assert_eq!(joins(&sim.lost_as(&key(1, 11))).len(), 1);
}

#[test]
fn a_unit_renamed_a_while_ago_is_played_when_it_is_first_subscribed() {
    let mut sim = sim(&[]);
    sim.found(&from("Vox", 1, 11, GROUP), 1);
    sim.now = 1_000;
    sim.found(&from("Pulpit", 1, 12, GROUP), 1);
    sim.now = 100_000;
    sim.call(|r, now| r.upsert(now, &sub(1, "Pulpit", None)));
    on_air_for(&mut sim, 500, &[1]);
    assert_eq!(plays(&sim), Some(host(1)));
}

#[test]
fn a_unit_back_under_another_name_is_not_taken_for_a_newer_session_of_its_address() {
    let mut sim = pulpit();
    // Another session from there, and the first one's next version has another name.
    sim.found(&from("Pulpit", 1, 12, GROUP), 1);
    on_air_for(&mut sim, 1_000, &[1]);
    sim.found_as(&from("Vox", 1, 11, GROUP), &key(1, 11));
    on_air_for(&mut sim, 3_000, &[1]);
    assert_eq!(plays(&sim), None);
}

/// Rule 20: the other name may be its own unit's, renamed; and a person may take it over.
#[test]
fn a_renamed_unit_is_offered_and_another_device_or_two_names_are_not() {
    let offered = |ids: [Option<&str>; 2], names: &[&str]| {
        let mut sim = pulpit();
        let mut devices = Vec::new();
        devices.extend(ids[0].map(|id| (1, id)));
        with_devices(&mut sim, &devices);
        on_air(&mut sim, &[1]);
        sim.lost_as(&key(1, 11));
        falls_silent(&mut sim);
        with_devices(
            &mut sim,
            &ids[1].map(|id| (3, id)).into_iter().collect::<Vec<_>>(),
        );
        for (n, name) in names.iter().enumerate() {
            sim.found(&from(name, 3 + n as u8, 33, GROUP), 3 + n as u8);
        }
        assert!(state(&sim).taken.is_some());
        state(&sim).renamed
    };
    let same = [Some("aa"), Some("aa")];
    assert_eq!(offered(same, &["Vox 3"]), Some(Renamed::SameDevice));
    assert_eq!(offered([Some("aa"), Some("bb")], &["Vox 3"]), None);
    assert_eq!(
        offered([None, Some("bb")], &["Vox 3"]),
        Some(Renamed::Unknown)
    );
    assert_eq!(offered(same, &["Vox 3", "Drums"]), None);
    // Another stream, known from another address before, that moved in: this device's or not.
    for n in [1, 3] {
        let mut sim = pulpit();
        sim.found(&from("Drums", n, 33, "239.10.0.7"), n);
        sim.found(&from("Drums", n, 33, GROUP), n);
        if n == 3 {
            sim.lost_as(&key(1, 11));
            falls_silent(&mut sim);
            sim.found_as(&from("Drums", n, 33, GROUP), &key(n, 33));
        }
        assert_eq!(state(&sim).taken.as_deref(), Some("Drums"), "{n}");
        assert_eq!(state(&sim).renamed, None, "{n}");
        // Its own name at its new group is followed at once.
        let moved = from("Pulpit", 1, 11, "239.10.0.7");
        assert_eq!(joins(&sim.found(&moved, 1)), [&moved]);
    }
    // One that another entry of the patch plays.
    let mut sim = sim(&[sub(1, "Pulpit", None), sub(2, "Drums", None)]);
    sim.found(&from("Pulpit", 1, 11, GROUP), 1);
    on_air_for(&mut sim, 1_000, &[1]);
    sim.lost_as(&key(1, 11));
    falls_silent(&mut sim);
    sim.found(&from("Drums", 3, 33, GROUP), 3);
    assert_eq!(
        (state(&sim).taken.as_deref(), state(&sim).renamed),
        (Some("Drums"), None)
    );
    // In place: the same session.
    let mut sim = pulpit();
    sim.found_as(&from("Vox 3", 1, 11, GROUP), &key(1, 11));
    assert_eq!(state(&sim).renamed, Some(Renamed::SameSession));
    // Taken over by a person.
    sim.call(|r, now| {
        let patch = sub(1, "Vox 3", Some(&from("Vox 3", 1, 11, GROUP)));
        let mut acts = r.upsert(now, &patch);
        acts.extend(r.accept(now, 1));
        acts
    });
    on_air_for(&mut sim, 500, &[1]);
    assert_eq!(plays(&sim), Some(host(1)));
    assert_eq!((&state(&sim).taken, state(&sim).renamed), (&None, None));
}

#[test]
fn routing_again_does_not_play_another_name() {
    let mut sim = pulpit();
    sim.lost_as(&key(1, 11));
    falls_silent(&mut sim);
    sim.found(&from("Dressing room", 3, 33, GROUP), 3);
    let acts = sim.call(|r, now| r.accept(now, 1));
    assert!(joins(&acts).is_empty());
    assert_eq!(state(&sim).taken.as_deref(), Some("Dressing room"));
}

#[test]
fn one_stream_announced_under_two_names_two_ways_is_played() {
    let ravenna = "ravenna box Pulpit on box";
    let other = from("Pulpit on box", 1, 11, GROUP);
    let mut sim = pulpit_from(9);
    assert!(untouched(&sim.found_as(&other, ravenna)));
    // The one with its name is lost, and it stops for a while: it is still its own.
    assert!(untouched(&sim.lost_as(&key(1, 11))));
    falls_silent(&mut sim);
    on_air_for(&mut sim, 500, &[9]);
    assert_eq!(plays(&sim), Some(host(9)));
    // Renamed in place, and one of the two ways tells it first: not two names of one stream.
    for renamed in [ravenna, &key(1, 11)] {
        let mut sim = pulpit();
        assert!(untouched(
            &sim.found_as(&from("Pulpit", 1, 11, GROUP), ravenna)
        ));
        let vox = from("Vox", 1, 11, GROUP);
        sim.found_as(&vox, renamed);
        for k in [ravenna, &key(1, 11)] {
            sim.found_as(&vox, k);
        }
        on_air_for(&mut sim, 3_000, &[1]);
        assert_eq!(state(&sim).taken.as_deref(), Some("Vox"));
    }
}

// Rule 21

#[test]
fn a_newcomer_in_the_place_of_the_one_known_waits_and_a_person_can_play_it_now() {
    // The announcement of its own stays live after its power was pulled, or is lost.
    for lost in [false, true] {
        let mut sim = pulpit();
        if lost {
            sim.lost_as(&key(1, 11));
        }
        falls_silent(&mut sim);
        let acts = on_air_for(&mut sim, 1_000, &[4]);
        assert!(all_said(&acts).starts_with("not played yet: 192.0.2.4 sends"));
        assert_eq!(state(&sim).stranger, Some(Stranger::NotYet(host(4))));
        let acts = on_air_for(&mut sim, 30_000, &[4]);
        assert!(!all_said(&acts).contains("not played"), "said once");
        assert_eq!(plays(&sim), None);
        // Its own sender again: at once.
        let acts = on_air_for(&mut sim, 300, &[4, 1]);
        assert!(all_said(&acts).contains("receiving again"));
        assert_eq!((plays(&sim), &state(&sim).stranger), (Some(host(1)), &None));
        // The newcomer again, for as long as the wait is.
        falls_silent(&mut sim);
        on_air_for(&mut sim, NEWCOMER_MS + 500, &[4]);
        assert_eq!(plays(&sim), Some(host(4)));
        assert!(sim.flags(1).unit_replaced, "in doubt, and said");
        // Under an announcement that may be the old one's it stays so, until one is made anew.
        on_air_for(&mut sim, 2 * NEWCOMER_MS, &[4]);
        assert!(sim.flags(1).unit_replaced, "said for as long as it plays");
        let unit = sim.r.subs[&1].unit.clone().unwrap();
        assert_eq!(unit.from, Some(host(1)), "nothing of it is kept");
        sim.found(&from("Pulpit", 1, 12, GROUP), 1);
        on_air_for(&mut sim, NEWCOMER_MS + 500, &[4]);
        assert!(sim.flags(1).unit_replaced);
        // Or as soon as a person says so.
        falls_silent(&mut sim);
        on_air_for(&mut sim, 1_000, &[5]);
        assert_eq!(plays(&sim), None);
        sim.call(|r, now| r.accept(now, 1));
        on_air_for(&mut sim, 500, &[5]);
        assert_eq!(plays(&sim), Some(host(5)));
    }
}

#[test]
fn a_newcomer_played_after_the_wait_yields_to_its_own() {
    // Its own is heard again, under the announcement that never went.
    let mut sim = pulpit();
    falls_silent(&mut sim);
    on_air_for(&mut sim, NEWCOMER_MS + 500, &[4]);
    assert_eq!(plays(&sim), Some(host(4)));
    on_air_for(&mut sim, 500, &[4, 1]);
    assert_eq!(plays(&sim), Some(host(1)));
    // It is announced elsewhere.
    let mut sim = pulpit();
    falls_silent(&mut sim);
    on_air_for(&mut sim, NEWCOMER_MS + 500, &[4]);
    sim.lost_as(&key(1, 11));
    let moved = from("Pulpit", 1, 12, "239.10.0.9");
    assert_eq!(joins(&sim.found(&moved, 1)), [&moved]);
    // The newcomer announces another name, from whatever address: it was never confirmed.
    let mut sim = pulpit();
    falls_silent(&mut sim);
    on_air_for(&mut sim, NEWCOMER_MS + 500, &[4]);
    sim.found(&from("Vox", 3, 33, GROUP), 3);
    on_air_for(&mut sim, 3_000, &[4]);
    assert_eq!(plays(&sim), None);
}

#[test]
fn a_unit_back_with_a_new_address_is_played_once_its_name_is_announced() {
    let mut sim = pulpit();
    sim.lost_as(&key(1, 11));
    falls_silent(&mut sim);
    sim.found(&from("Pulpit", 7, 12, GROUP), 7);
    on_air_for(&mut sim, 500, &[7]);
    assert_eq!(plays(&sim), Some(host(7)));
    assert!(sim.flags(1).unit_replaced, "not told to be the same unit");
}

/// A known limit (CHANGELOG, 0.1.0-beta.4): the power of two devices of one name was pulled, and
/// one comes back at another address. Which of the three addresses is its own is not told until
/// the old announcements have timed out; a person who routes the stream says it at once.
#[test]
fn a_unit_back_elsewhere_waits_while_its_old_address_and_a_dead_namesake_are_announced() {
    const THIRD: &str = "239.30.0.1";
    let gone = || {
        let mut sim = pulpit();
        sim.found(&from("Pulpit", 2, 22, SECOND), 2);
        on_air_for(&mut sim, 5_000, &[]);
        sim.found(&from("Pulpit", 1, 12, THIRD), 1);
        assert!(takes(&on_air_for(&mut sim, 60_000, &[])).is_empty());
        assert_eq!(sim.fine(1), Fine::Conflict);
        sim
    };
    let mut sim = gone();
    sim.lost_as(&key(1, 11));
    sim.lost_as(&key(2, 22));
    on_air_for(&mut sim, 500, &[1]);
    assert_eq!(plays(&sim), Some(host(1)));
    let mut sim = gone();
    sim.upsert(&sub(1, "Pulpit", Some(&from("Pulpit", 1, 12, THIRD))));
    on_air_for(&mut sim, 500, &[1]);
    assert_eq!(plays(&sim), Some(host(1)));
}

#[test]
fn a_known_device_at_a_new_address_is_taken_with_no_announcement() {
    let mut sim = pulpit();
    with_devices(&mut sim, &[(1, "aa")]);
    on_air(&mut sim, &[1]);
    sim.lost_as(&key(1, 11));
    falls_silent(&mut sim);
    with_devices(&mut sim, &[(7, "aa")]);
    on_air_for(&mut sim, 500, &[7, 8]);
    assert_eq!(plays(&sim), Some(host(7)));
}

#[test]
fn a_sender_no_announcement_gives_is_its_own_through_new_sessions_and_restarts() {
    let mut sim = pulpit_from(9);
    // A new session of the unit.
    sim.lost_as(&key(1, 11));
    falls_silent(&mut sim);
    sim.found(&from("Pulpit", 1, 12, GROUP), 1);
    on_air_for(&mut sim, 500, &[9]);
    assert_eq!(plays(&sim), Some(host(9)));
    // The engine starts again, with nothing announced yet, and with it announced.
    for told in [false, true] {
        let mut sim = started_again();
        if told {
            sim.found(&from("Pulpit", 1, 12, GROUP), 1);
        }
        on_air_for(&mut sim, 500, &[9]);
        assert_eq!(plays(&sim), Some(host(9)), "announced: {told}");
    }
    // It has a new address, under the same announcement: after the wait.
    falls_silent(&mut sim);
    on_air_for(&mut sim, NEWCOMER_MS + 500, &[8]);
    assert_eq!(plays(&sim), Some(host(8)));
}

#[test]
fn a_stray_packet_and_many_strays_do_not_hold_a_sender_up() {
    let mut sim = sim(&[sub(1, "Pulpit", None)]);
    sim.found(&from("Pulpit", 1, 11, GROUP), 1);
    let mut look = Look {
        number: 1,
        ..Look::default()
    };
    let stray = |n: u8| Heard {
        packets: 1,
        ..sends(host(n), 0, 0)
    };
    look.paths[0] = (20..27).map(stray).collect();
    look.paths[0].push(sends(host(9), 9, 0));
    let mut report = silent_for(0);
    (report.packet_age_ms, report.look) = (None, look);
    assert_eq!(takes(&sim.report(1, report)), [Some(host(9))]);
}

#[test]
fn a_stream_never_announced_is_played_by_its_address_and_that_is_said() {
    let typed = from("Truck feed", 1, 5, GROUP);
    // As an older patch has it, which does not say what it is followed by.
    let entry = Subscription {
        follow: None,
        ..sub(1, "Truck feed", Some(&typed))
    };
    let mut sim = sim(std::slice::from_ref(&entry));
    let acts = on_air_for(&mut sim, 500, &[7]);
    assert_eq!(all_said(&acts), "receiving");
    let acts = on_air_for(&mut sim, UNANNOUNCED_MS, &[7]);
    assert!(all_said(&acts).starts_with("played by its address alone"));
    // Whoever sends.
    falls_silent(&mut sim);
    on_air_for(&mut sim, 500, &[8]);
    assert_eq!(plays(&sim), Some(host(8)));
    // Its name is announced: from then on by its name, which the patch keeps.
    let acts = sim.found(&typed, 1);
    assert!(acts.contains(&Action::FollowName { id: 1 }));
    // One that a person or a controller gave as an address stays one.
    let acts = sim.call(|r, now| {
        r.upsert(
            now,
            &Subscription {
                follow: Some(Follow::Address),
                ..entry
            },
        )
    });
    assert!(!acts.contains(&Action::FollowName { id: 1 }));
}

#[test]
fn a_bare_entry_is_played_whatever_is_announced_there() {
    let given = Subscription {
        follow: Some(Follow::Address),
        ..sub(1, "Given", Some(&from("Given", 0, 0, GROUP)))
    };
    let mut sim = sim(&[]);
    sim.found(&from("Dressing room", 3, 33, GROUP), 3);
    sim.call(|r, now| r.upsert_set(now, &given));
    on_air_for(&mut sim, 500, &[3]);
    assert!(untouched(&sim.found(&from("Vox", 3, 34, GROUP), 3)));
    assert_eq!(plays(&sim), Some(host(3)));
    assert!(untouched(&on_air_for(&mut sim, 1_000, &[3])));
    // Even with its own name announced, by another unit elsewhere.
    assert!(untouched(&sim.found(&from("Given", 5, 55, GROUP), 5)));
    assert_eq!(state(&sim).taken, None);
}

#[test]
fn an_address_a_controller_set_for_a_named_stream_is_left_when_another_has_it() {
    let given = Subscription {
        follow: Some(Follow::Name),
        ..sub(1, "Pulpit", Some(&from("Pulpit", 1, 11, GROUP)))
    };
    let mut sim = sim(&[]);
    // The same stream under the name its sender announces: it is the one given.
    sim.found(&from("Pulpit on box", 1, 11, GROUP), 1);
    sim.call(|r, now| r.upsert_set(now, &given));
    on_air_for(&mut sim, 500, &[1]);
    assert_eq!(plays(&sim), Some(host(1)));
    sim.lost_as(&key(1, 11));
    falls_silent(&mut sim);
    let acts = sim.found(&from("Dressing room", 3, 33, GROUP), 3);
    assert_eq!(state(&sim).taken.as_deref(), Some("Dressing room"));
    assert_eq!(leaves(&acts), 1);
    // Its own name elsewhere is followed: the address set stands no more.
    let own = from("Pulpit", 1, 12, "239.10.0.8");
    assert_eq!(joins(&sim.found(&own, 1)), [&own]);
}

#[test]
fn a_filter_in_the_description_is_whom_to_take() {
    let mut sim = sim(&[sub(1, "Pulpit", None)]);
    let filtered = StreamInfo {
        source: Some(host(8)),
        ..from("Pulpit", 1, 11, GROUP)
    };
    sim.found(&filtered, 1);
    on_air_for(&mut sim, 1_000, &[1]);
    assert_eq!(plays(&sim), None);
    on_air_for(&mut sim, 500, &[1, 8]);
    assert_eq!(plays(&sim), Some(host(8)));
}

/// A source filter in a description that nobody announces is a person's word about that sender:
/// no alert, also after the engine started again, and when it is announced with a new session.
#[test]
fn a_filter_in_a_description_given_is_a_persons_word() {
    let filtered = StreamInfo {
        source: Some(host(8)),
        ..from("Pulpit", 1, 11, GROUP)
    };
    let mut patch = sub(1, "Pulpit", Some(&filtered));
    patch.follow = Some(Follow::Name);
    let mut first = sim(&[patch.clone()]);
    let acts = on_air_for(&mut first, 5_000, &[8]);
    assert_eq!(plays(&first), Some(host(8)));
    assert!(!first.flags(1).unit_replaced);
    let unit = kept(&acts).expect("it is kept");
    assert_eq!((unit.from, unit.by), (Some(host(8)), Some(By::Person)));
    patch.identity = Some(unit.to_text());
    let mut again = sim(&[patch]);
    on_air_for(&mut again, 1_000, &[8]);
    assert_eq!(plays(&again), Some(host(8)));
    assert!(!again.flags(1).unit_replaced);
    let announced = StreamInfo {
        session_id: 12,
        ..filtered
    };
    again.found(&announced, 1);
    on_air_for(&mut again, 5_000, &[8]);
    assert_eq!(plays(&again), Some(host(8)));
    assert!(!again.flags(1).unit_replaced);
}

/// "Pulpit" with two paths, announced from host 1, never played.
fn pair() -> Sim {
    let first = from("Pulpit", 1, 11, GROUP);
    sim(&[two_paths(&first, Some(&from("Pulpit", 1, 11, SECOND)))])
}

fn announce_pair(sim: &mut Sim) -> Vec<Action> {
    let first = from("Pulpit", 1, 11, GROUP);
    let sighting = Sighting {
        keywords: None,
        stream: first,
        key: key(1, 11),
        heard_from: Some(host(1)),
        second: Some(from("Pulpit", 1, 11, SECOND)),
        addresses: Vec::new(),
    };
    sim.call(|r, now| r.found(now, sighting))
}

fn both_from(sim: &Sim) -> [Option<Ipv4Addr>; 2] {
    let j = sim.r.subs[&1].joined.as_ref();
    j.map(|j| j.from).unwrap_or_default()
}

fn on_air_both_for(sim: &mut Sim, ms: u64, one: &[u8], two: &[(u8, u8)]) -> Vec<Action> {
    let steps = 0..ms / LISTEN_MS;
    steps.flat_map(|_| on_air_both(sim, one, two)).collect()
}

#[test]
fn a_stranger_on_the_second_path_before_its_own_is_announced_is_never_played() {
    let mut patch = two_paths(
        &from("Pulpit", 1, 11, GROUP),
        Some(&from("Pulpit", 1, 11, SECOND)),
    );
    patch.follow = Some(Follow::Name);
    let mut sim = sim(&[patch]);
    on_air_both_for(&mut sim, 60_000, &[], &[(3, 3)]);
    assert_eq!(both_from(&sim), [None; 2]);
    announce_pair(&mut sim);
    on_air_both_for(&mut sim, 500, &[1], &[(3, 3)]);
    assert_eq!(both_from(&sim), [Some(host(1)), None]);
    // Its second path comes, late: joined beside what plays, from whatever address.
    let acts = on_air_both_for(&mut sim, 500, &[1], &[(3, 3), (2, 1)]);
    assert_eq!(both_from(&sim), [Some(host(1)), Some(host(2))]);
    let over: Vec<bool> = acts
        .iter()
        .filter_map(|a| match a {
            Action::Join { over_running, .. } => Some(*over_running),
            _ => None,
        })
        .collect();
    assert_eq!(over, [true]);
}

#[test]
fn both_paths_of_a_pair_have_their_own_sender() {
    let mut sim = pair();
    announce_pair(&mut sim);
    let acts = on_air_both_for(&mut sim, 500, &[1], &[(2, 1)]);
    assert_eq!(both_from(&sim), [Some(host(1)), Some(host(2))]);
    let last = kept(&acts).unwrap().last.unwrap();
    assert_eq!(last.from, (host(1), Some(host(2))));
    // The second path's sender stops and a stranger sends there: nothing is touched.
    let acts = on_air_both_for(&mut sim, 6_000, &[1], &[(9, 9)]);
    assert!(untouched(&acts), "{acts:?}");
    // Its own is back there with another address.
    on_air_both_for(&mut sim, 300, &[1], &[(9, 9), (5, 1)]);
    assert_eq!(both_from(&sim), [Some(host(1)), Some(host(5))]);
    // The first stops: the second plays on, alone, and a stranger on the first changes nothing.
    let acts = on_air_both_for(&mut sim, 60_000, &[9], &[(5, 1)]);
    assert!(untouched(&acts), "{acts:?}");
    // Both stop, and only strangers send: nothing plays.
    on_air_both_for(&mut sim, 5_000, &[9], &[(9, 9)]);
    assert_eq!(sim.fine(1), Fine::Missing);
    // The second path's own alone: known, so played.
    on_air_both_for(&mut sim, 500, &[], &[(5, 1)]);
    assert_eq!(sim.fine(1), Fine::Receiving);
    assert_eq!(both_from(&sim)[1], Some(host(5)));
    // And the first again, from an address of its own: both.
    on_air_both_for(&mut sim, 500, &[9, 1], &[(5, 1)]);
    assert_eq!(both_from(&sim), [Some(host(1)), Some(host(5))]);
}

// Rule 22

/// A unit that only its second path ever brought, given there by its announcement, is known by
/// that announcement: another in its place is flagged.
#[test]
fn a_unit_known_by_its_second_path_alone_is_missed_when_another_plays() {
    let mut sim = pair();
    let own = Sighting {
        keywords: None,
        stream: from("Pulpit", 7, 77, "239.10.0.9"),
        key: key(7, 77),
        heard_from: Some(host(7)),
        second: Some(from("Pulpit", 7, 77, SECOND)),
        addresses: Vec::new(),
    };
    sim.call(|r, now| r.found(now, own));
    announce_pair(&mut sim);
    let acts = on_air_both_for(&mut sim, 1_000, &[], &[(7, 7)]);
    assert_eq!(both_from(&sim), [None, Some(host(7))]);
    assert!(!sim.flags(1).unit_replaced);
    assert_eq!(kept(&acts).and_then(|u| u.session), Some((host(7), 77)));
    on_air_both_for(&mut sim, 3_000, &[], &[]);
    on_air_both_for(&mut sim, 60_000, &[9], &[]);
    assert_eq!(plays(&sim), Some(host(9)));
    assert!(sim.flags(1).unit_replaced);
}

/// The unit known sends no more, though its announcement stands, and a sender that no
/// announcement gives comes on the second path alone: alert 24 holds however long it plays.
#[test]
fn a_stranger_on_the_second_path_alone_is_not_known_by_time() {
    let mut sim = pair();
    announce_pair(&mut sim);
    on_air_both_for(&mut sim, 1_000, &[1], &[]);
    assert_eq!(plays(&sim), Some(host(1)));
    on_air_both_for(&mut sim, 3_000, &[], &[]);
    on_air_both_for(&mut sim, NEWCOMER_MS + 1_000, &[], &[(9, 9)]);
    assert_eq!(both_from(&sim)[1], Some(host(9)));
    assert_eq!(sim.fine(1), Fine::Receiving);
    for _ in 0..3 {
        on_air_both_for(&mut sim, NEWCOMER_MS, &[], &[(9, 9)]);
        assert!(sim.flags(1).unit_replaced, "time says nothing");
    }
}

/// A known limit: of two devices announced under the name, one played on the second path alone
/// plays on when the other sends on the first. Neither is another name's.
#[test]
fn of_two_devices_of_the_name_the_one_that_plays_on_the_second_path_stays() {
    let mut sim = pair();
    let announce = |sim: &mut Sim, n: u8, group: &str, second: Option<&str>| {
        let session = u64::from(n);
        let sighting = Sighting {
            keywords: None,
            stream: from("Pulpit", n, session, group),
            key: key(n, session),
            heard_from: Some(host(n)),
            second: second.map(|g| from("Pulpit", n, session, g)),
            addresses: Vec::new(),
        };
        sim.call(|r, now| r.found(now, sighting));
    };
    announce(&mut sim, 7, "239.10.0.9", Some(SECOND));
    on_air_both_for(&mut sim, 1_000, &[], &[(7, 7)]);
    assert_eq!(both_from(&sim), [None, Some(host(7))]);
    announce(&mut sim, 5, GROUP, None);
    on_air_both_for(&mut sim, 60_000, &[5], &[(7, 7)]);
    assert_eq!(both_from(&sim), [None, Some(host(7))]);
    assert!(sim.flags(1).name_conflict, "and that is shown");
    // It stops: the other one plays.
    on_air_both_for(&mut sim, 5_000, &[5], &[]);
    assert_eq!(plays(&sim), Some(host(5)));
}

/// A patch file of beta.9 may hold a stranger as the unit's second port. Written so, it is not
/// heard paired, and so not known: alone on the second path it is a stranger, flagged.
#[test]
fn a_stranger_written_as_the_second_port_by_an_old_patch_is_not_known_alone() {
    let text = "from=192.0.2.1;session=192.0.2.1/11;last=192.0.2.1,192.0.2.9@239.10.0.1:5004;by=announcement";
    let first = from("Pulpit", 1, 11, GROUP);
    let mut sim = sim(&[with_identity(
        two_paths(&first, Some(&from("Pulpit", 1, 11, SECOND))),
        text,
    )]);
    announce_pair(&mut sim);
    on_air_both_for(&mut sim, 60_000, &[], &[(9, 9)]);
    let plays = both_from(&sim)[1] == Some(host(9)) && sim.fine(1) == Fine::Receiving;
    assert!(!plays || sim.flags(1).unit_replaced, "played with no alert");
}

/// A person accepted a sender on the first path. It comes back on the second alone, from the same
/// address, with nothing that gives it: that is not asked again.
#[test]
fn whom_a_person_accepted_is_known_on_the_second_path_alone() {
    let mut sim = pair();
    announce_pair(&mut sim);
    on_air_both_for(&mut sim, 1_000, &[9], &[]);
    sim.call(|r, now| r.accept(now, 1));
    on_air_both_for(&mut sim, 1_000, &[9], &[]);
    assert_eq!(plays(&sim), Some(host(9)));
    on_air_both_for(&mut sim, 3_000, &[], &[]);
    on_air_both_for(&mut sim, 1_000, &[], &[(9, 9)]);
    assert_eq!(both_from(&sim)[1], Some(host(9)));
    assert_eq!(sim.fine(1), Fine::Receiving);
    assert!(!sim.flags(1).unit_replaced);
}

/// A person's yes holds against a name that is only announced: nobody sends for it.
#[test]
fn whom_a_person_accepted_holds_against_a_name_only_announced() {
    let mut sim = pair();
    announce_pair(&mut sim);
    // A stranger alone on the second path: asked, and a person says yes.
    on_air_both_for(&mut sim, 1_000, &[], &[(9, 9)]);
    sim.call(|r, now| r.accept(now, 1));
    on_air_both_for(&mut sim, 1_000, &[], &[(9, 9)]);
    assert_eq!(both_from(&sim)[1], Some(host(9)));
    let other = Sighting {
        keywords: None,
        stream: from("Vox", 7, 77, SECOND),
        key: key(7, 77),
        heard_from: Some(host(7)),
        second: None,
        addresses: Vec::new(),
    };
    sim.call(|r, now| r.found(now, other));
    on_air_both_for(&mut sim, 1_000, &[], &[(9, 9)]);
    assert_eq!(both_from(&sim)[1], Some(host(9)));
    assert_eq!(sim.fine(1), Fine::Receiving);
    assert!(!sim.flags(1).unit_replaced);
}

/// The unit known is off, and another of its name is heard on the second path alone.
#[test]
fn another_unit_on_the_second_path_alone_is_flagged() {
    let mut sim = pair();
    announce_pair(&mut sim);
    on_air_both_for(&mut sim, 1_000, &[1], &[(2, 1)]);
    assert!(!sim.flags(1).unit_replaced);
    // Its own second path alone is no other unit.
    on_air_both_for(&mut sim, 3_000, &[], &[]);
    on_air_both_for(&mut sim, 1_000, &[], &[(2, 1)]);
    assert_eq!(both_from(&sim)[1], Some(host(2)));
    assert!(!sim.flags(1).unit_replaced);
    on_air_both_for(&mut sim, 3_000, &[], &[]);
    // The announcement of the one known stands; the other's shares its second address only.
    let spare = Sighting {
        keywords: None,
        stream: from("Pulpit", 7, 77, "239.10.0.9"),
        key: key(7, 77),
        heard_from: Some(host(7)),
        second: Some(from("Pulpit", 7, 77, SECOND)),
        addresses: Vec::new(),
    };
    sim.call(|r, now| r.found(now, spare));
    on_air_both_for(&mut sim, 1_000, &[], &[(7, 7)]);
    assert_eq!(
        (both_from(&sim)[1], sim.fine(1)),
        (Some(host(7)), Fine::Receiving)
    );
    assert!(sim.flags(1).unit_replaced);
    assert!(state(&sim).replaced.is_some());
}

fn with_devices(sim: &mut Sim, ids: &[(u8, &str)]) {
    let mut devices = BTreeMap::new();
    for (n, id) in ids {
        let there: &mut BTreeSet<String> = devices.entry(host(*n)).or_default();
        there.insert(id.to_string());
    }
    sim.r.set_devices(devices);
}

#[test]
fn a_spare_is_played_and_flagged_until_a_person_accepts_it() {
    let mut sim = pulpit();
    with_devices(&mut sim, &[(1, "aa"), (2, "bb")]);
    let acts = on_air(&mut sim, &[1]);
    assert_eq!(kept(&acts).unwrap().device.as_deref(), Some("aa"));
    sim.lost_as(&key(1, 11));
    falls_silent(&mut sim);
    let acts = sim.found(&from("Pulpit", 2, 22, "239.10.0.2"), 2);
    assert_eq!(joins(&acts).len(), 1, "it takes over by name");
    let acts = on_air_for(&mut sim, 500, &[2]);
    assert!(sim.flags(1).unit_replaced);
    assert!(all_said(&acts).contains(
        "unit replaced: another unit has the name: device bb at 192.0.2.2, was device aa at 192.0.2.1"
    ));
    let known = kept(&acts).unwrap();
    assert_eq!(
        known.device.as_deref(),
        Some("aa"),
        "it is known by the first still"
    );
    assert_eq!(
        known.last.map(|l| l.from.0),
        Some(host(2)),
        "and plays this one"
    );
    on_air_for(&mut sim, 7_000, &[2]);
    assert!(sim.flags(1).unit_replaced, "it stays");
    let acts = sim.call(|r, now| r.accept(now, 1));
    assert!(!sim.flags(1).unit_replaced);
    assert_eq!(kept(&acts).unwrap().device.as_deref(), Some("bb"));
    on_air(&mut sim, &[2]);
    assert!(!sim.flags(1).unit_replaced);
}

/// Host `n` sends "Pulpit" to a group of its own from `after` ms on, and announces it `told` ms
/// after that.
#[derive(Clone, Copy)]
struct Twin {
    n: u8,
    after: u64,
    told: u64,
    /// DNS-SD finds it that long after its announcement; never, if it has no device ID ("").
    found: u64,
    device: &'static str,
}

impl Twin {
    fn stream(self) -> StreamInfo {
        let group = format!("239.10.0.{}", self.n);
        from("Pulpit", self.n, 11 * u64::from(self.n), &group)
    }
}

/// `ms` of a network of `twins`: who plays at each step of 100 ms.
fn with_twins(sim: &mut Sim, twins: &[Twin], ms: u64) -> Vec<Option<u8>> {
    let begin = sim.now;
    let steps = ms / LISTEN_MS;
    let step = |sim: &mut Sim| {
        let now = sim.now - begin;
        for t in twins.iter().filter(|t| t.after + t.told == now) {
            sim.found(&t.stream(), t.n);
        }
        let told = twins.iter().filter(|t| !t.device.is_empty());
        let told = told.filter(|t| now >= t.after + t.told + t.found);
        let ids: Vec<(u8, &str)> = told.map(|t| (t.n, t.device)).collect();
        with_devices(sim, &ids);
        let at = sim.r.subs[&1].joined.as_ref().map(|j| address(&j.stream));
        let on = twins.iter().filter(|t| now >= t.after);
        let there = on.clone().filter(|t| Some(address(&t.stream())) == at);
        let there: Vec<(u8, u8)> = there.map(|t| (t.n, t.n)).collect();
        let beside = sim.r.beside(1).map(|at| {
            let there = on.filter(|t| address(&t.stream()) == at);
            there.map(|t| t.n).collect::<Vec<u8>>()
        });
        on_air_beside(sim, &there, &[], beside.as_deref());
        plays(sim).map(|a| a.octets()[3])
    };
    (0..steps).map(|_| step(sim)).collect()
}

/// Rule 26: after a start the device that a person picked plays, though a namesake is heard first,
/// by its announcement or by DNS-SD, and whenever its own announcement comes.
#[test]
fn a_namesake_heard_first_after_a_start_is_not_played() {
    for (told, first) in [(0, 0), (0, 5_000), (100, 200), (300, 25_000), (1_000, 0)] {
        let mut sim = started_with_aa("");
        let of = |n, told, device| Twin {
            n,
            after: 0,
            told,
            found: 0,
            device,
        };
        let twins = [of(2, told, "bb"), of(1, first, "aa")];
        let who = with_twins(&mut sim, &twins, 60_000);
        assert!(who.iter().all(|w| *w != Some(2)), "{told} {first}: {who:?}");
        assert!(who[5..].iter().all(|w| *w == Some(1)), "{told} {first}");
        assert!(!sim.flags(1).unit_replaced);
    }
}

/// Rule 26: a namesake plays when the one picked is not there after a start, 2 s later than it did,
/// flagged; and gives way to that one if it comes within the first minutes. Later it plays on.
#[test]
fn a_namesake_plays_after_a_start_until_the_one_picked_has_started_too() {
    for (after, told) in [
        (3_000, 0),
        (40_000, 0),
        (40_000, 28_000),
        (290_000, 0),
        (310_000, 0),
    ] {
        let mut sim = started_with_aa("");
        let b = Twin {
            n: 2,
            after: 0,
            told: 0,
            found: 0,
            device: "bb",
        };
        let a = Twin {
            n: 1,
            after,
            told,
            found: 0,
            device: "aa",
        };
        let who = with_twins(&mut sim, &[b, a], after);
        let began = who.iter().position(|w| *w == Some(2));
        assert!(began.is_some_and(|i| i <= 25), "{began:?}");
        assert!(who[began.unwrap()..].iter().all(|w| *w == Some(2)));
        assert!(sim.flags(1).unit_replaced, "and that is said");
        let mut a = a;
        a.after = 0;
        // (The namesake was announced before.)
        let b = Twin { told: 1, ..b };
        let who = with_twins(&mut sim, &[b, a], 60_000);
        let back = who.iter().position(|w| *w == Some(1));
        if after > 300_000 {
            assert_eq!(back, None, "the namesake plays on");
            assert!(sim.flags(1).unit_replaced);
            continue;
        }
        // Its address alone does not say that it is not another device there.
        let known = (told / LISTEN_MS) as usize;
        let soon = back.is_some_and(|i| (known..=known + 35).contains(&i));
        assert!(soon, "{after} {told}: {back:?}");
        let silent = who.iter().filter(|w| w.is_none()).count();
        assert!(silent <= 3, "a short break only: {silent}");
        assert!(who[back.unwrap()..].iter().all(|w| *w == Some(1)));
        assert!(!sim.flags(1).unit_replaced);
    }
}

/// The network in which a namesake, host 2, plays 5 s after a start, and `more` is what the patch
/// says of the unit known.
fn guessed(more: &str) -> (Sim, Twin) {
    let mut sim = started_with_aa(more);
    let b = Twin {
        n: 2,
        after: 0,
        told: 0,
        found: 0,
        device: "bb",
    };
    let who = with_twins(&mut sim, &[b], 5_000);
    assert_eq!(who.last(), Some(&Some(2)));
    (sim, Twin { told: 1, ..b })
}

/// Rule 26: the one picked is announced and does not send yet: what plays is not touched for that.
/// It stops again once it has been gone back to: the namesake plays again.
#[test]
fn a_namesake_is_not_left_for_one_that_does_not_send() {
    let (mut sim, b) = guessed("");
    sim.found(&from("Pulpit", 1, 11, GROUP), 1);
    let who = with_twins(&mut sim, &[b], 60_000);
    assert!(who.iter().all(|w| *w == Some(2)), "{who:?}");
    let a = Twin {
        n: 1,
        after: 0,
        told: 1,
        found: 0,
        device: "aa",
    };
    let who = with_twins(&mut sim, &[b, a], 2_100);
    assert_eq!(who.last(), Some(&None), "listening there: {who:?}");
    let who = with_twins(&mut sim, &[b], 60_000);
    let again = who.iter().position(|w| *w == Some(2));
    assert!(again.is_some_and(|i| i <= 25), "{again:?}");
    assert!(who[again.unwrap()..].iter().all(|w| *w == Some(2)));
    // And it is gone back to when it sends on.
    let who = with_twins(&mut sim, &[b, a], 10_000);
    assert_eq!(who.last(), Some(&Some(1)));
}

/// "Pulpit" as it was known before a start, with no device ID.
fn started_with_no_id() -> Sim {
    let text = "from=192.0.2.1;session=192.0.2.1/11;last=192.0.2.1@239.10.0.1:5004;by=announcement";
    let stored = from("Pulpit", 1, 11, GROUP);
    sim(&[with_identity(sub(1, "Pulpit", Some(&stored)), text)])
}

/// Rule 26: two namesakes are told of before the one picked is given up: the first of them plays,
/// flagged, and gives way to the picked one: 60 s later, told of at 100 s.
#[test]
fn of_two_namesakes_told_at_once_after_a_start_one_plays() {
    let of = |n, after, told, device| Twin {
        n,
        after,
        told,
        found: 0,
        device,
    };
    for (id, apart) in [(true, 0), (true, 300), (true, 1_900), (false, 300)] {
        let mut sim = if id {
            started_with_aa("")
        } else {
            started_with_no_id()
        };
        let its = if id { "aa" } else { "" };
        let twins = [
            of(2, 0, 0, "bb"),
            of(3, 0, apart, "cc"),
            of(1, 60_000, 40_000, its),
        ];
        let who = with_twins(&mut sim, &twins, 59_000);
        let began = who.iter().position(|w| w.is_some()).expect("one plays");
        assert!(began <= 25, "{began}");
        assert!(who[began..].iter().all(|w| *w == Some(2)), "{id} {apart}");
        assert!(sim.flags(1).unit_replaced, "and that is said");

        let twins = [
            of(2, 0, 1, "bb"),
            of(3, 0, 1, "cc"),
            of(1, 1_000, 40_000, its),
        ];
        let who = with_twins(&mut sim, &twins, 60_000);
        let back = who.iter().position(|w| *w == Some(1)).expect("it is back");
        // Known by its device ID, it waits for its word; else by its address.
        let known = if id { 410 } else { 10 };
        assert!((known..=known + 35).contains(&back), "{id}: {back}");
        assert!(who[back..].iter().all(|w| *w == Some(1)));
        assert!(who.iter().filter(|w| w.is_none()).count() <= 3);
        assert!(!sim.flags(1).unit_replaced);
    }
}

/// Rule 26: the one picked has a new address and a new group, and a namesake is about. One of the
/// two plays, flagged, and the picked one for good once DNS-SD finds its ID, if it is known.
#[test]
fn one_that_moved_while_the_engine_was_off_is_not_silent_beside_a_namesake() {
    for (id, its_told, others_told) in [
        (false, 0, 200),
        (false, 200, 0),
        (true, 0, 800),
        (true, 800, 0),
    ] {
        let mut sim = if id {
            started_with_aa("")
        } else {
            started_with_no_id()
        };
        let of = |n, told, device| Twin {
            n,
            after: 0,
            told,
            found: 3_000,
            device,
        };
        let its = of(9, its_told, if id { "aa" } else { "" });
        let twins = [of(2, others_told, "bb"), its];
        let who = with_twins(&mut sim, &twins, 60_000);
        let first = if its_told < others_told { 9 } else { 2 };
        let what = format!("{id} {its_told}: {who:?}");
        assert!(who[25..].iter().all(|w| w.is_some()) || id, "{what}");
        assert_eq!(who[25], Some(first), "{what}");
        let plays = if id { 9 } else { first };
        assert!(who[70..].iter().all(|w| *w == Some(plays)), "{what}");
        assert_eq!(sim.flags(1).unit_replaced, !id, "{what}");
    }
}

/// Rule 26: the one picked is back in a format that its map cannot play: the namesake plays on.
#[test]
fn a_namesake_is_not_left_for_one_that_cannot_be_played() {
    let (mut sim, b) = guessed("");
    let its = StreamInfo {
        channels: 1,
        ..from("Pulpit", 1, 12, GROUP)
    };
    let mut patch = sub(1, "Pulpit", None);
    patch.map.retain(|m| m.channel == 2);
    sim.r.subs.get_mut(&1).unwrap().map = patch.map;
    sim.found(&its, 1);
    assert_eq!(sim.r.beside(1), None);
    let a = Twin {
        n: 1,
        told: 90_000,
        ..b
    };
    let who = with_twins(&mut sim, &[b, a], 60_000);
    assert!(who.iter().all(|w| *w == Some(2)), "{who:?}");
}

/// Rule 26: a person who says that the namesake is right ends the guess.
#[test]
fn a_namesake_accepted_by_a_person_plays_on() {
    let (mut sim, b) = guessed("");
    sim.call(|r, now| r.accept(now, 1));
    assert_eq!(sim.r.beside(1), None);
    let a = Twin {
        n: 1,
        device: "aa",
        ..b
    };
    let who = with_twins(&mut sim, &[b, a], 60_000);
    assert!(who.iter().all(|w| *w == Some(2)), "{who:?}");
    assert!(!sim.flags(1).unit_replaced);
}

/// Rules 22 and 26: another device at the address of the one picked, refused before the start, is
/// not gone back to, whether DNS-SD names it or nobody; the namesake plays. The one picked is, once
/// DNS-SD finds it there.
#[test]
fn a_namesake_is_not_left_for_one_that_is_refused() {
    for (device, more) in [
        (Some("cc"), ";refused"),
        (None, ";refused"),
        (Some("cc"), ""),
    ] {
        let (mut sim, b) = guessed(more);
        let at_its = |sim: &mut Sim, device: Option<&str>, ms: u64| -> Vec<Option<u8>> {
            let step = |sim: &mut Sim| {
                let its = device.map(|d| (1, d));
                let ids: Vec<(u8, &str)> = [(2, "bb")].into_iter().chain(its).collect();
                with_devices(sim, &ids);
                let at = sim.r.subs[&1].joined.as_ref().map(|j| address(&j.stream));
                let there = if at == Some(address(&b.stream())) {
                    2
                } else {
                    1
                };
                let beside = sim.r.beside(1).map(|_| [1u8]);
                on_air_beside(
                    sim,
                    &[(there, there)],
                    &[],
                    beside.as_ref().map(|b| b.as_slice()),
                );
                plays(sim).map(|a| a.octets()[3])
            };
            (0..ms / LISTEN_MS).map(|_| step(sim)).collect()
        };
        let who = at_its(&mut sim, device, 120_000);
        assert!(who.iter().all(|w| *w == Some(2)), "{device:?}: {who:?}");
        let who = at_its(&mut sim, Some("aa"), 5_000);
        assert_eq!(who.last(), Some(&Some(1)), "{device:?}");
        assert!(!sim.flags(1).unit_replaced);
    }
}

/// "Pulpit" from host 1, which DNS-SD finds as device "aa", falls silent for 10 s; `gone`: DNS-SD
/// says that it left. Then a device started since sends from there.
fn stood_in_for(filter: bool, gone: bool) -> Sim {
    let mut sim = if filter { an_engine(true) } else { pulpit() };
    with_devices(&mut sim, &[(1, "aa")]);
    on_air_for(&mut sim, 5_000, &[1]);
    if gone {
        with_devices(&mut sim, &[]);
    }
    on_air_for(&mut sim, 10_000, &[]);
    sim
}

/// `ms` in which host 1 sends the stream `ssrc`.
fn sends_as(sim: &mut Sim, ms: u64, ssrc: u8) -> Vec<Action> {
    (0..ms / LISTEN_MS)
        .flat_map(|_| on_air_as(sim, &[(1, ssrc)], &[]))
        .collect()
}

/// The engine starts again; "Pulpit" was device "aa" at host 1. `more`: what its unit's text says too.
fn started_with_aa(more: &str) -> Sim {
    let text = "device=aa;from=192.0.2.1;session=192.0.2.1/11;last=192.0.2.1@239.10.0.1:5004;by=announcement";
    let stored = from("Pulpit", 1, 11, GROUP);
    let patch = sub(1, "Pulpit", Some(&stored));
    sim(&[with_identity(patch, &format!("{text}{more}"))])
}

/// Rule 22: while the engine was off, another device took the known one's address, and sends there
/// with no announcement. Once DNS-SD has found that one alone there it is left, and that is said;
/// the known one plays when it is back.
#[test]
fn another_device_at_its_address_is_left_after_a_start_too() {
    for word in [0, 300, 5_000, 40_000] {
        let mut sim = started_with_aa("");
        on_air_for(&mut sim, word, &[1]);
        with_devices(&mut sim, &[(1, "bb")]);
        let acts = on_air_for(&mut sim, ANOTHER_STANDS_MS + 200, &[1]);
        assert_eq!(state(&sim).stranger, Some(Stranger::Another(host(1))));
        assert!(all_said(&acts).contains("it is another device than the one that sent Pulpit"));
        assert!(kept(&acts).unwrap().refused);
        for _ in 0..1_200 {
            assert_eq!(plays(&sim), None, "word after {word} ms");
            on_air(&mut sim, &[1]);
        }
        with_devices(&mut sim, &[(1, "aa")]);
        let acts = on_air_for(&mut sim, 500, &[1]);
        assert_eq!(plays(&sim), Some(host(1)), "its own is back");
        assert!(!kept(&acts).unwrap().refused);
    }
}

/// Rule 22: one refused before the engine was started again is refused from its first moment on,
/// and is not heard at all. The device itself is played once DNS-SD finds it, or finds nobody.
#[test]
fn one_refused_before_a_start_is_not_heard_after_it() {
    for word in [Some(0), Some(300), Some(2_000), Some(9_900), None] {
        let mut sim = started_with_aa(";refused");
        for ms in (0..60_000).step_by(LISTEN_MS as usize) {
            if word == Some(ms) {
                with_devices(&mut sim, &[(1, "bb")]);
            }
            on_air(&mut sim, &[1]);
            let refused = word.is_some() || ms < REFUSED_WAITS_MS;
            if refused || ms > REFUSED_WAITS_MS + 500 {
                assert_eq!(plays(&sim).is_none(), refused, "{word:?}, after {ms} ms");
            }
        }
    }
    let mut sim = started_with_aa(";refused");
    on_air_for(&mut sim, 1_000, &[1]);
    with_devices(&mut sim, &[(1, "aa")]);
    on_air_for(&mut sim, 500, &[1]);
    assert_eq!(plays(&sim), Some(host(1)));
    // A person says that it is right.
    let mut sim = started_with_aa(";refused");
    with_devices(&mut sim, &[(1, "bb")]);
    on_air_for(&mut sim, 5_000, &[1]);
    sim.call(|r, now| r.accept(now, 1));
    on_air_for(&mut sim, 5_000, &[1]);
    assert_eq!(plays(&sim), Some(host(1)));
}

/// The known device after an ordinary start is played from the first look on, without a break,
/// whenever DNS-SD finds it, if at all, and whatever else has its address: another program's ID on
/// that computer, found a moment before its own.
#[test]
fn the_known_device_is_not_silent_after_a_start() {
    let finds: [&[(u64, &[&str])]; 6] = [
        &[],
        &[(0, &["aa"])],
        &[(20_000, &["aa"])],
        &[(200, &["cc"]), (ANOTHER_STANDS_MS, &["aa", "cc"])],
        &[(200, &["aa"]), (5_000, &["aa", "cc"]), (90_000, &["cc"])],
        &[(200, &["aa"]), (90_000, &[])],
    ];
    // (`off`: both were started together, and the device sends that much later.)
    for (off, found) in [0, 1_000, 25_000]
        .into_iter()
        .flat_map(|off| finds.map(|f| (off, f)))
    {
        let mut sim = started_with_aa("");
        on_air_for(&mut sim, off, &[]);
        on_air_for(&mut sim, 200, &[1]);
        for ms in (0..120_000).step_by(LISTEN_MS as usize) {
            if let Some((_, ids)) = found.iter().find(|(at, _)| *at == ms) {
                let there: Vec<(u8, &str)> = ids.iter().map(|id| (1, *id)).collect();
                with_devices(&mut sim, &there);
            }
            on_air(&mut sim, &[1]);
            assert_eq!(plays(&sim), Some(host(1)), "{found:?}, after {ms} ms");
            assert!(!sim.flags(1).unit_replaced, "{found:?}, after {ms} ms");
        }
    }
}

fn theirs(filter: bool) -> StreamInfo {
    StreamInfo {
        source: filter.then(|| host(1)),
        ..from("Pulpit", 1, 77, GROUP)
    }
}

/// A device with the name and the address of the one that is gone, and no device ID, is a spare:
/// it plays at once, and that is said at once, not when its own announcement comes.
#[test]
fn a_spare_at_the_same_address_plays_and_is_said_at_once() {
    for filter in [true, false] {
        let mut sim = stood_in_for(filter, true);
        let acts = sends_as(&mut sim, 200, 9);
        assert_eq!(plays(&sim), Some(host(1)));
        assert!(sim.flags(1).unit_replaced, "{}", all_said(&acts));
        let said = state(&sim).replaced.clone().unwrap();
        assert!(
            said.contains("a unit with no known ID at 192.0.2.1, was device aa"),
            "{said}"
        );
        // For as long as it plays, also after its announcement and another silence.
        sends_as(&mut sim, 20_000, 9);
        sim.found(&theirs(filter), 1);
        assert!(untouched(&sends_as(&mut sim, 400_000, 9)));
        assert!(sim.flags(1).unit_replaced);
        on_air_for(&mut sim, 5_000, &[]);
        sends_as(&mut sim, 5_000, 9);
        assert_eq!(plays(&sim), Some(host(1)));
        assert!(sim.flags(1).unit_replaced);
        // Until a person says that it is right; and then after a silence too.
        let now = sim.now;
        sim.call(|r, _| r.accept(now, 1));
        sends_as(&mut sim, 5_000, 9);
        on_air_for(&mut sim, 5_000, &[]);
        sends_as(&mut sim, 5_000, 9);
        assert_eq!(plays(&sim), Some(host(1)));
        assert!(!sim.flags(1).unit_replaced);
    }
}

/// The device lost its power, and DNS-SD holds what it said for two minutes more: then the
/// spare's own announcement tells.
#[test]
fn a_spare_is_said_at_its_announcement_while_dns_sd_still_names_the_device_that_is_gone() {
    let mut sim = stood_in_for(true, false);
    sends_as(&mut sim, 5_000, 9);
    assert!(!sim.flags(1).unit_replaced, "nothing tells yet");
    sim.found(&theirs(true), 1);
    sends_as(&mut sim, 100, 9);
    assert_eq!(plays(&sim), Some(host(1)));
    assert!(sim.flags(1).unit_replaced);
    // Never announced: when DNS-SD lets go of the one that is gone.
    let mut sim = stood_in_for(true, false);
    sends_as(&mut sim, 60_000, 9);
    with_devices(&mut sim, &[]);
    sends_as(&mut sim, 200, 9);
    assert!(sim.flags(1).unit_replaced);
}

/// The device itself comes back: it plays at once, and at most until DNS-SD finds it again it is
/// said that nothing tells.
#[test]
fn the_device_itself_back_at_its_address_is_not_said_to_be_another() {
    // Its cable was out, for longer than DNS-SD holds it: its packets go on where they were.
    for (named, ms) in [
        (&[][..], 300_000),
        (&[(7, "aa")], 5_000),
        (&[(1, "aa")], 5_000),
    ] {
        let mut sim = stood_in_for(true, false);
        with_devices(&mut sim, named);
        on_air_for(&mut sim, ms, &[]);
        for _ in 0..600 {
            on_air(&mut sim, &[1]);
            assert!(!sim.flags(1).unit_replaced, "{named:?}");
        }
        assert_eq!(plays(&sim), Some(host(1)));
    }
    // It was started again, as an engine that is brought up to date: DNS-SD lost and finds it.
    let mut sim = stood_in_for(true, true);
    sends_as(&mut sim, 1_000, 9);
    assert_eq!(plays(&sim), Some(host(1)));
    with_devices(&mut sim, &[(1, "aa")]);
    let acts = sends_as(&mut sim, 100, 9);
    assert!(!sim.flags(1).unit_replaced);
    assert!(all_said(&acts).contains("it is the unit it was known by"));
    // The power was out for a moment: DNS-SD never lost it, and holds nothing for longer than
    // two minutes that is not said again.
    let mut sim = stood_in_for(true, false);
    sends_as(&mut sim, 130_000, 9);
    assert!(!sim.flags(1).unit_replaced);
    sim.found(&theirs(true), 1);
    sends_as(&mut sim, 1_000, 9);
    assert!(
        !sim.flags(1).unit_replaced,
        "a new session of a device that is there"
    );
}

/// One that states another device ID is no spare: not played, and it is said who sends.
#[test]
fn another_device_at_the_address_of_the_one_that_is_gone_is_silent() {
    for filter in [true, false] {
        let mut sim = stood_in_for(filter, true);
        sends_as(&mut sim, 1_000, 9);
        with_devices(&mut sim, &[(1, "bb")]);
        for _ in 0..4_000 {
            sends_as(&mut sim, 100, 9);
            assert_ne!(plays(&sim), Some(host(1)));
        }
        sim.found(&theirs(filter), 1);
        sends_as(&mut sim, 60_000, 9);
        assert_eq!(plays(&sim), None);
        assert_eq!(state(&sim).stranger, Some(Stranger::Another(host(1))));
        // The one it is known by is back.
        with_devices(&mut sim, &[(1, "aa")]);
        sim.found(
            &StreamInfo {
                session_id: 11,
                ..theirs(filter)
            },
            1,
        );
        sends_as(&mut sim, 1_000, 1);
        assert_eq!(plays(&sim), Some(host(1)));
        assert!(!sim.flags(1).unit_replaced);
    }
    // While DNS-SD names both, the old one from before: played and said, until its announcement
    // shows another session too.
    let mut sim = stood_in_for(true, false);
    with_devices(&mut sim, &[(1, "aa"), (1, "bb")]);
    sends_as(&mut sim, 1_000, 9);
    assert!(sim.flags(1).unit_replaced);
    sim.found(&theirs(true), 1);
    sends_as(&mut sim, 1_000, 9);
    assert_eq!(plays(&sim), None);
    // A person who routes it again means that one.
    sends_as(&mut sim, 5_000, 9);
    let now = sim.now;
    sim.call(|r, _| r.accept(now, 1));
    sends_as(&mut sim, 5_000, 9);
    assert_eq!(plays(&sim), Some(host(1)));
    assert!(!sim.flags(1).unit_replaced);
}

/// Two units are announced under the name at one address. One plays that no announcement gives (its
/// announcer's address is another), and the other, which its announcement gives, sends too: the
/// first may be a unit renamed, whose old announcement stands. It plays on, and that is said, until
/// a person says that it is right.
#[test]
fn one_that_no_announcement_gives_is_said_beside_one_that_is_given() {
    for ends in ["a person", "the other stops", "the other is withdrawn"] {
        let mut sim = pulpit_from(9);
        assert!(!sim.flags(1).unit_replaced);
        sim.found(&from("Pulpit", 5, 55, GROUP), 5);
        on_air_for(&mut sim, 1_000, &[9]);
        assert!(!sim.flags(1).unit_replaced, "nobody else sends");
        let acts = on_air_for(&mut sim, 1_000, &[9, 5]);
        assert!(untouched(&acts));
        assert!(sim.flags(1).unit_replaced);
        let said = state(&sim).replaced.clone().unwrap();
        assert!(said.contains("192.0.2.9 plays") && said.contains("192.0.2.5 sends too"));
        let hosts: &[u8] = match ends {
            "a person" => {
                let now = sim.now;
                sim.call(|r, _| r.accept(now, 1));
                &[9, 5]
            }
            "the other stops" => &[9],
            _ => {
                sim.lost_as(&key(5, 55));
                &[9, 5]
            }
        };
        let acts = on_air_for(&mut sim, 200_000, hosts);
        assert!(untouched(&acts), "{ends}");
        assert_eq!(plays(&sim), Some(host(9)));
        assert!(!sim.flags(1).unit_replaced, "{ends}");
    }
}

/// The person said which of the two is right. Routed again while the other is off, that answer
/// stands: the other, back, is not asked about once more. Of one that plays later it says nothing.
#[test]
fn an_answer_about_the_other_one_outlives_a_second_press() {
    let mut sim = pulpit_from(9);
    sim.found(&from("Pulpit", 5, 55, GROUP), 5);
    on_air_for(&mut sim, 1_000, &[9, 5]);
    assert!(sim.flags(1).unit_replaced);
    let press = |sim: &mut Sim| {
        let now = sim.now;
        sim.call(|r, _| r.accept(now, 1));
    };
    press(&mut sim);
    on_air_for(&mut sim, 5_000, &[9, 5]);
    on_air_for(&mut sim, 5_000, &[9]);
    press(&mut sim);
    on_air_for(&mut sim, 5_000, &[9]);
    let acts = on_air_for(&mut sim, 60_000, &[9, 5]);
    assert!(untouched(&acts));
    assert_eq!(plays(&sim), Some(host(9)));
    assert!(!sim.flags(1).unit_replaced, "asked again");
}

/// The device is started again with a new session, and another program on that computer is found at
/// its address that was not there before. Its own ID found there ends the silence: at once when
/// DNS-SD had lost it, else once its word can't be from before.
#[test]
fn the_device_itself_beside_a_new_program_is_not_silent_for_good() {
    for gone in [true, false] {
        let mut sim = stood_in_for(true, gone);
        let both = [(1, "aa"), (1, "cc")];
        with_devices(&mut sim, if gone { &both[1..] } else { &both });
        sim.found(&theirs(true), 1);
        sends_as(&mut sim, 5_000, 9);
        assert_eq!(
            plays(&sim),
            None,
            "gone {gone}: nothing says that it is there"
        );
        assert_eq!(state(&sim).stranger, Some(Stranger::Another(host(1))));
        with_devices(&mut sim, &both);
        sends_as(&mut sim, if gone { 1_000 } else { DNS_SD_LIVES_MS }, 9);
        assert_eq!(plays(&sim), Some(host(1)), "gone {gone}");
        assert!(!sim.flags(1).unit_replaced);
        assert!(untouched(&sends_as(&mut sim, 200_000, 9)));
        assert!(!sim.flags(1).unit_replaced);
    }
}

/// Rule 20, of a device that lists its streams the RAVENNA way: it was off for a moment, and gives
/// another name for the address now, in a listing or by SAP; its old one is still held (or another
/// device has its address now). It is not played as that.
#[test]
fn a_device_that_gives_the_address_another_name_is_not_played_under_the_old() {
    let (listed_a, listed_b) = ("ravenna 192.0.2.1 a", "ravenna 192.0.2.1 b");
    let (sap_a, sap_b) = (key(1, 11), key(1, 12));
    let ways = [
        (listed_a, listed_b),
        (sap_a.as_str(), listed_b),
        (listed_a, sap_b.as_str()),
    ];
    for (gap, (a, b)) in [0, 8_000].into_iter().flat_map(|g| ways.map(|w| (g, w))) {
        let what = format!("gap {gap}, {a} then {b}");
        let mut sim = sim(&[sub(1, "Pulpit", None)]);
        sim.found_as(&from("Pulpit", 1, 11, GROUP), a);
        on_air_for(&mut sim, 2_000, &[1]);
        assert_eq!(plays(&sim), Some(host(1)));
        on_air_for(&mut sim, gap, &[]);
        on_air_for(&mut sim, 100, &[1]);
        sim.found_as(&from("Drums", 1, 12, GROUP), b);
        for _ in 0..1_000 {
            assert_ne!(plays(&sim), Some(host(1)), "{what}");
            on_air(&mut sim, &[1]);
        }
        // Read again, the old one is no newer.
        sim.found_as(&from("Pulpit", 1, 11, GROUP), a);
        on_air_for(&mut sim, 60_000, &[1]);
        assert_eq!(plays(&sim), None, "{what}");
        // The new one gone, the old one counts again.
        sim.lost_as(b);
        on_air_for(&mut sim, 60_000, &[1]);
        assert_eq!(plays(&sim), Some(host(1)), "{what}");
    }
}

/// Rule 25: a gateway announces the stream of a device; the device itself announces another name for
/// the address it sends to: the gateway's word is old, or wrong, and that is not played, whichever
/// came first.
#[test]
fn a_gateways_word_gives_way_to_another_name_from_the_device_itself() {
    let gateway = |sim: &mut Sim| {
        let key = format!("{} by 192.0.2.7", key(1, 11));
        sim.found_as(&from("Pulpit", 1, 11, GROUP), &key);
    };
    for own in [key(1, 33), "ravenna 192.0.2.1 Drums".to_string()] {
        let drums = |sim: &mut Sim| sim.found_as(&from("Drums", 1, 33, GROUP), &own);
        let mut sim = sim(&[sub(1, "Pulpit", None)]);
        gateway(&mut sim);
        on_air_for(&mut sim, 2_000, &[1]);
        assert_eq!(plays(&sim), Some(host(1)));
        drums(&mut sim);
        for _ in 0..6_000 {
            assert_ne!(plays(&sim), Some(host(1)), "{own}");
            on_air(&mut sim, &[1]);
        }
        assert!(state(&sim).taken.is_some(), "{own}");
        // It is called so no more: the gateway's word counts again.
        sim.lost_as(&own);
        on_air_for(&mut sim, 40_000, &[1]);
        assert_eq!(plays(&sim), Some(host(1)), "{own}");
        let mut sim = self::sim(&[sub(1, "Pulpit", None)]);
        drums(&mut sim);
        gateway(&mut sim);
        on_air_for(&mut sim, 60_000, &[1]);
        assert_eq!(plays(&sim), None, "{own}");
    }
}

/// Rule 25: a sender that only a gateway's word gave is not confirmed once devices announce the name
/// themselves: it yields to the one that one of them gives and that sends.
#[test]
fn whom_a_gateway_gave_yields_to_whom_the_name_itself_gives() {
    let mut sim = sim(&[sub(1, "Pulpit", None)]);
    let by = format!("{} by 192.0.2.7", key(3, 33));
    sim.found_as(&from("Pulpit", 3, 33, GROUP), &by);
    on_air_for(&mut sim, 40_000, &[3]);
    assert_eq!(plays(&sim), Some(host(3)));
    // One that does not send, and one that does.
    sim.found(&from("Pulpit", 2, 22, GROUP), 2);
    on_air_for(&mut sim, 5_000, &[3]);
    assert_eq!(plays(&sim), Some(host(3)), "nobody else is there");
    sim.found(&from("Pulpit", 1, 11, GROUP), 1);
    on_air_for(&mut sim, 2_000, &[3, 1]);
    assert_eq!(plays(&sim), Some(host(1)));
}

/// Rule 25: the same when the gateway has taken its word back meanwhile, or gives that stream
/// another name now: nothing says any more that what plays is its own, and where another name is
/// announced too it is not played. While no device announces the name itself, it plays on.
/// (Seed 365001838 of the random networks, 2026-12-31.)
#[test]
fn whom_a_gateway_gave_is_not_confirmed_by_a_word_taken_back() {
    for then in ["says it still", "another name", "withdrawn"] {
        let mut sim = sim(&[sub(1, "Pulpit", None)]);
        let by = format!("{} by 192.0.2.7", key(3, 33));
        sim.found_as(&from("Pulpit", 3, 33, GROUP), &by);
        on_air_for(&mut sim, 2_000, &[3]);
        sim.found(&from("Vox", 4, 44, GROUP), 4);
        on_air_for(&mut sim, 2_000, &[3]);
        match then {
            "another name" => drop(sim.found_as(&from("Drums", 3, 33, GROUP), &by)),
            "withdrawn" => drop(sim.lost_as(&by)),
            _ => {}
        }
        on_air_for(&mut sim, 10_000, &[3]);
        assert_eq!(
            plays(&sim),
            Some(host(3)),
            "{then}: nobody else has the name"
        );
        // A device that announces the name itself there, and is not heard.
        sim.found(&from("Pulpit", 1, 11, GROUP), 1);
        on_air_for(&mut sim, 2_000, &[3]);
        assert_eq!(plays(&sim), None, "{then}");
        on_air_for(&mut sim, 2_000, &[3, 1]);
        assert_eq!(plays(&sim), Some(host(1)), "{then}");
    }
}

/// The unit it stands in for turns up at another address, with DNS-SD's word: what plays is still
/// another one, and that is still said (alert 33 is for the address its own unit had).
#[test]
fn a_spare_stays_flagged_when_the_unit_known_is_found_elsewhere() {
    let mut sim = pulpit();
    with_devices(&mut sim, &[(1, "aa")]);
    on_air(&mut sim, &[1]);
    // It starts again, as a new session.
    sim.lost_as(&key(1, 11));
    sim.found(&from("Pulpit", 1, 12, GROUP), 1);
    on_air(&mut sim, &[1]);
    sim.lost_as(&key(1, 12));
    falls_silent(&mut sim);
    with_devices(&mut sim, &[]);
    sim.found(&from("Pulpit", 2, 22, "239.10.0.2"), 2);
    on_air_for(&mut sim, 1_000, &[2]);
    assert!(sim.flags(1).unit_replaced);
    sim.found(&from("Pulpit", 7, 77, GROUP), 7);
    with_devices(&mut sim, &[(7, "aa")]);
    let acts = on_air_for(&mut sim, 60_000, &[2]);
    assert_eq!(plays(&sim), Some(host(2)));
    assert!(sim.flags(1).unit_replaced, "{}", all_said(&acts));
    assert!(state(&sim).replaced.is_some());
    assert_eq!(state(&sim).elsewhere, None);
}

#[test]
fn the_same_unit_back_is_not_flagged_and_one_not_told_is() {
    // By its device ID, with a new address and session.
    let mut sim = pulpit();
    with_devices(&mut sim, &[(1, "aa")]);
    on_air(&mut sim, &[1]);
    sim.lost_as(&key(1, 11));
    falls_silent(&mut sim);
    with_devices(&mut sim, &[(5, "aa")]);
    sim.found(&from("Pulpit", 5, 55, GROUP), 5);
    on_air_for(&mut sim, 500, &[5]);
    assert_eq!(plays(&sim), Some(host(5)));
    assert!(!sim.flags(1).unit_replaced);
    // With no device ID, and another session: not told, so flagged; back to the first: not.
    let mut sim = pulpit();
    sim.lost_as(&key(1, 11));
    falls_silent(&mut sim);
    sim.found(&from("Pulpit", 1, 12, GROUP), 1);
    let acts = on_air_for(&mut sim, 500, &[1]);
    assert!(sim.flags(1).unit_replaced);
    assert!(all_said(&acts).contains("cannot be told to be the same"));
    sim.lost_as(&key(1, 12));
    sim.found(&from("Pulpit", 1, 11, GROUP), 1);
    on_air(&mut sim, &[1]);
    assert!(!sim.flags(1).unit_replaced);
}

// Two at once.

#[test]
fn two_units_with_the_name_at_one_address_and_the_first_is_kept_while_it_plays() {
    let mut sim = pulpit();
    sim.found(&from("Pulpit", 2, 22, GROUP), 2);
    let acts = on_air_for(&mut sim, 30_000, &[1, 2]);
    assert!(untouched(&acts), "{acts:?}");
    assert!(!sim.flags(1).unit_replaced);
    // The first stops: the spare, announced and sending, is taken, and flagged.
    on_air_for(&mut sim, 3_000, &[2]);
    assert_eq!(plays(&sim), Some(host(2)));
    assert!(sim.flags(1).unit_replaced);
}

#[test]
fn many_sessions_of_one_announcer_are_held_without_slowing_down() {
    let mut sim = sim(&[sub(1, "Pulpit", None)]);
    let began = std::time::Instant::now();
    for n in 0..600 {
        sim.found(&from("Pulpit", 1, n, GROUP), 1);
    }
    let took = began.elapsed();
    // 300 took 2.4 s, and twice as many eight times that, when each looked at each other.
    assert!(took.as_secs() < 20, "{took:?}");
}

// --- random sequences

struct Rng(u64);

/// What else may happen in a network, beside devices that announce themselves by SAP in one format.
#[derive(Clone, Copy, Default, Debug)]
struct Also {
    /// Half the devices list their streams the RAVENNA way: read once, and again when asked.
    listings: bool,
    /// Hosts speak for others: true words, old ones and made up ones.
    gateways: bool,
    /// Devices change their number of channels; a listing does not tell.
    formats: bool,
    /// More happens, and at half the addresses DNS-SD finds a second device.
    crowded: bool,
    /// The engine starts again often, and DNS-SD tells it who is where up to 20 s later, or a
    /// device that has just started.
    starts: bool,
    /// Half the devices have the entry's name, on addresses of their own, and now and then the power
    /// of everything is cut: the engine and the devices start again, each of them 0 to 90 s later.
    namesakes: bool,
}

impl Rng {
    fn below(&mut self, n: u64) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 >> 11) % n
    }
    fn one_in(&mut self, n: u64) -> bool {
        self.below(n) == 0
    }
}

const NAMES: [&str; 3] = ["Pulpit", "Vox", "Drums"];
const GROUPS: [&str; 3] = ["239.10.0.1", "239.10.0.2", "239.10.0.3"];
const SECONDS: [&str; 3] = ["239.20.0.1", "239.20.0.2", "239.20.0.3"];

/// A unit on the network, sending one stream while it is on.
#[derive(Clone, Debug)]
struct Box_ {
    name: usize,
    host: u8,
    group: usize,
    session: u64,
    device: String,
    /// It sends from this address of its own, which no announcement gives (a second network
    /// interface, or another computer announces it).
    away: Option<u8>,
    /// It sends its stream twice (SMPTE ST 2022-7), the second leg from an address that its
    /// description does not give.
    twice: bool,
    on: bool,
    /// Since when it is on or off.
    changed: u64,
    /// Its announcements get through (lost ones do not stop its audio).
    announces: bool,
    /// It lists its stream the RAVENNA way.
    lists: bool,
    channels: u16,
}

impl Box_ {
    /// The key of its announcement.
    fn key(&self) -> String {
        match self.lists {
            true => format!("ravenna {} L{}", host(self.host), self.session),
            false => key(self.host, self.session),
        }
    }
}

/// The engine's discovery: what it holds, by key, told once and dropped 300 s after the last
/// repeat heard.
#[derive(Default)]
struct Directory {
    held: BTreeMap<String, (StreamInfo, u64, u64)>, // description, heard first, heard last
}

/// The runner: it listens to the paths and says whom it hears, or takes each path's sender. It
/// decides nothing.
#[derive(Default)]
struct Session {
    paths: [Path; 2],
    listening: bool,
    watch: bool,
    look: u64,
    looked: u64,
}

#[derive(Default)]
struct Path {
    at: Option<Address>,
    from: Option<Ipv4Addr>,
    /// The unit whose packets it had last, and when.
    sender: Option<usize>,
    last_packet: Option<u64>,
    /// The sessions that announced its own name there since it is that unit, without a gap of
    /// 2 s.
    own: Vec<(Ipv4Addr, u64)>,
    /// Since when it has been that unit so.
    since: u64,
    /// It is the sender, or the device, that was played before.
    known: bool,
}

/// What an entry goes by, as the way it was made says: whose audio is right for it.
#[derive(Clone, Debug, PartialEq)]
enum Goes {
    /// Its name.
    Name,
    /// The address a controller gave alone: whoever sends there.
    Address,
    /// The SDP it was typed in with: whoever sends to its address, until it is announced so.
    Sdp(Box<StreamInfo>),
    /// As a patch of before says nothing of it: its address, until its name is announced.
    Old,
}

/// The ways an entry comes into the patch.
const WAYS: [&str; 9] = [
    "its name, on the page",
    "an SDP typed in",
    "another entry pointed at its name",
    "another entry pointed at an SDP",
    "NMOS, an SDP",
    "NMOS, an address alone",
    "an old patch, its name",
    "an old patch, an SDP",
    "an old patch, an SDP and its unit",
];

struct World {
    seed: u64,
    rng: Rng,
    now: u64,
    units: Vec<Box_>,
    dir: Directory,
    /// When each address was last given up.
    freed: BTreeMap<u8, u64>,
    patch: Subscription,
    goes: Goes,
    /// The origin and session a controller gave: that stream is right under any name.
    given: Option<(Ipv4Addr, u64)>,
    /// When a person or a controller last made it.
    made: u64,
    /// A controller set its address, which stands.
    set: bool,
    r: Resolver,
    s: Session,
    log: Vec<String>,
    /// Seconds of audio of its own played, and joins made while its own played on.
    own_ms: u64,
    /// And both paths of one.
    both_ms: u64,
    /// Since when somebody sends to its address, and nobody is played, and no reason is given.
    mute_since: Option<u64>,
    /// Since when a unit of its own name, told of, sends where the first path is joined.
    right_since: Option<u64>,
    /// Nothing more happens to the units, and no announcement is lost.
    quiet: bool,
    also: Also,
    /// The channels of the description joined, and since when packets come that have others.
    channels: u16,
    misread_since: Option<u64>,
    /// When the engine started, and from when on DNS-SD tells it something.
    started: u64,
    finds_from: u64,
    /// Since when DNS-SD has found only other devices at the address of the one known.
    other_since: Option<u64>,
    /// After a start, while the one known sends as before: since when it is waited for.
    awaited: Option<u64>,
    starts: Starts,
    /// Whom it played last, and where that one sent; the start judged; and who gets its power back
    /// when.
    played: Option<(String, (Address, Ipv4Addr))>,
    judged: Option<Judged>,
    dark: Vec<(u64, usize)>,
}

/// What became of the engine's starts.
#[derive(Default)]
struct Starts {
    /// How long the device known was not heard after each, though it sent.
    waits: Vec<u64>,
    /// For how long another device was heard from its address.
    others_ms: u64,
    /// Rule 26: what was heard while the device that played before a start could be, until it was.
    picked: Picked,
}

/// Rule 26: one judge for every version of the resolver, by who really sends: of the starts of the
/// engine, for 5 minutes each or until the device that played before is heard.
#[derive(Default)]
struct Picked {
    starts: u64,
    /// While that device sends, with nobody else at its address: for how long a namesake was heard,
    /// and nobody.
    wrong_ms: u64,
    silent_ms: u64,
    /// From the moment it sent until it was heard, each; and those never heard.
    waits: Vec<u64>,
    never: u64,
    /// While it does not send and a namesake does, announced: for how long nobody was heard.
    spare_silent_ms: u64,
    /// The same with no other device of the name about: it moved, say.
    alone_silent_ms: u64,
}

/// The start that is judged now.
struct Judged {
    device: String,
    since: u64,
    /// Where it sent, and from which address.
    was: Option<(Address, Ipv4Addr)>,
    /// For how long it has sent and not been heard.
    waited_ms: u64,
}

impl World {
    fn new(seed: u64, also: Also) -> World {
        let mut rng = Rng(seed.wrapping_mul(0x9e37_79b9_7f4a_7c15) | 1);
        let units = (0..5)
            .map(|i| Box_ {
                name: match i {
                    0 => 0,
                    _ if also.namesakes && rng.one_in(2) => 0,
                    _ => rng.below(3) as usize,
                },
                host: 1 + i as u8,
                group: rng.below(3) as usize,
                session: 100 + i,
                device: format!("d{i}"),
                away: rng.one_in(3).then_some(100 + i as u8),
                twice: rng.one_in(2),
                on: i == 0 || rng.one_in(2),
                changed: 0,
                announces: true,
                lists: also.listings && rng.one_in(2),
                channels: 2,
            })
            .collect();
        let patch = sub(1, NAMES[0], None);
        let (r, _) = Resolver::new(&[], true, 0);
        let mut w = World {
            seed,
            rng,
            now: 0,
            units,
            dir: Directory::default(),
            freed: BTreeMap::new(),
            patch,
            goes: Goes::Name,
            set: false,
            given: None,
            made: 0,
            r,
            s: Session::default(),
            log: Vec::new(),
            own_ms: 0,
            both_ms: 0,
            mute_since: None,
            right_since: None,
            quiet: false,
            also,
            channels: 2,
            misread_since: None,
            started: 0,
            finds_from: 0,
            other_since: None,
            awaited: None,
            starts: Starts::default(),
            played: None,
            judged: None,
            dark: Vec::new(),
        };
        w.enter(seed.is_multiple_of(2));
        w
    }

    /// The entry comes into the patch in one of the ways there are, by the program's own code,
    /// and is read back from its file. What is announced by then, that code knows.
    fn enter(&mut self, two: bool) {
        let mut way = self.rng.below(WAYS.len() as u64) as usize;
        // The description given: a unit's, under the name of the entry, which it need not have.
        let of = self.units[self.rng.below(5) as usize].clone();
        let info = StreamInfo {
            name: NAMES[0].into(),
            ..Self::info(&of)
        };
        // A controller's file is the sender's own: it has the name the sender announces.
        if way == 4 && of.name != 0 {
            way = 0;
        }
        self.note(format!("entered by {}, {info:?}", WAYS[way]));
        let id = std::thread::current().id();
        let dir = std::env::temp_dir().join(format!("whose-{}-{id:?}", std::process::id()));
        // Each entry is made through the patch's file: what can fail here is the disk (a full
        // folder for temporary files, say), nothing of the resolver.
        let seed = self.seed;
        let refused = |e: &dyn std::fmt::Debug| -> ! {
            panic!(
                "seed {seed}: the entry could not be made in {}: {e:?}",
                dir.display()
            )
        };
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap_or_else(|e| refused(&e));
        let file = dir.join("patch.toml");
        let outputs = vec!["Out 1".into(), "Out 2".into()];
        let store = Store::at(file.clone());
        let mut c = Core::open(store, None, "whose", None, outputs, true, 0, 1_000);
        for (k, (stream, ..)) in &self.dir.held {
            let sighting = Sighting {
                keywords: None,
                stream: stream.clone(),
                key: k.clone(),
                heard_from: Some(stream.origin),
                second: None,
                addresses: Vec::new(),
            };
            c.found(0, 1_000, sighting);
        }
        let stream = |name: &str, sdp| StreamRef {
            name: name.into(),
            identity: None,
            sdp,
        };
        let add = |stream| {
            Change::AddReceiver(ReceiverConfig {
                label: "Desk".into(),
                enabled: true,
                stream,
                map: vec![FaceMap {
                    channel: 1,
                    output: 1,
                }],
                redundant_set: 0,
                second_path: None,
            })
        };
        let change = |c: &mut Core, change| {
            edit(c, &FaceTime::mono(0), change, None, &mut None).unwrap_or_else(|e| refused(&e));
        };
        let sdp = info.to_sdp();
        let own = |sdp| stream(NAMES[0], sdp);
        match way {
            0 => change(&mut c, add(own(None))),
            1 => change(&mut c, add(own(Some(sdp)))),
            2 | 3 => {
                change(&mut c, add(stream(NAMES[1], None)));
                let again = Change::SetSource {
                    id: EndpointId(1),
                    stream: own((way == 3).then_some(sdp)),
                };
                change(&mut c, again);
            }
            4 | 5 => {
                let staged = ReceiverStaged {
                    sender_id: None,
                    master_enable: true,
                    transport_file: TransportFile::sdp(sdp),
                    transport_params: vec![ReceiverLeg::default()],
                };
                let made = activate_receiver(&mut c, (0, 1_000), 1, &staged, way == 5);
                made.unwrap_or_else(|e| refused(&e));
            }
            _ => {
                let mut old = sub(1, NAMES[0], (way > 6).then_some(&info));
                old.follow = None;
                if way == 8 {
                    let at = info.origin;
                    old.identity = Some(format!(
                        "from={at};session={at}/{};by=announcement",
                        info.session_id
                    ));
                }
                c.add(0, 1_000, old).unwrap_or_else(|e| refused(&e));
            }
        }
        drop(c);
        let Loaded::Patch(saved) = Store::at(file).load() else {
            panic!("no patch");
        };
        let _ = std::fs::remove_dir_all(&dir);
        self.patch = saved.subscriptions[0].clone();
        // What a controller or an SDP named is that stream, whatever is announced; an SDP a
        // person gives is once it is announced so.
        self.set = matches!(way, 4 | 5);
        self.made = self.now;
        self.given = (way == 4).then_some((info.origin, info.session_id));
        self.goes = match way {
            1 | 3 => Goes::Sdp(Box::new(info)),
            5 => Goes::Address,
            6 | 7 => Goes::Old,
            _ => Goes::Name,
        };
        // An old patch comes with a start of the engine.
        if way > 5 {
            self.dir = Directory::default();
        }
        // One that a newer of its announcer replaced, at its address or under its name, is not
        // announced any more.
        let held: Vec<(StreamInfo, u64)> = self
            .dir
            .held
            .values()
            .map(|(i, first, _)| (i.clone(), *first))
            .collect();
        for (i, first) in &held {
            let replaced = held.iter().any(|(j, later)| {
                let same = address(j) == address(i) || j.name == i.name;
                j.origin == i.origin && same && later > first
            });
            if !replaced {
                self.proves(i);
            }
        }
        if two {
            self.patch.redundant_set = 7;
            self.patch.paths.push(PathEntry {
                endpoint: 2,
                sdp: Self::second(&of).filter(|_| way != 0).map(|s| s.to_sdp()),
            });
        }
        (self.s, self.right_since) = (Session::default(), None);
        (self.played, self.judged) = (None, None);
        if way > 5 {
            return self.start_again();
        }
        let acts = self.r.remove(self.now, 1);
        self.apply(acts);
        let acts = match way {
            4 | 5 => self.r.upsert_set(self.now, &self.patch),
            _ => self.r.upsert(self.now, &self.patch),
        };
        self.apply(acts);
    }

    /// An announcement heard may say that an entry goes by its name now.
    fn proves(&mut self, i: &StreamInfo) {
        let as_given = |g: &StreamInfo| {
            address(i) == address(g) || (i.origin, i.session_id) == (g.origin, g.session_id)
        };
        let named = match &self.goes {
            Goes::Sdp(given) => as_given(given),
            Goes::Old => true,
            _ => false,
        };
        if i.name == NAMES[0] && named {
            self.goes = Goes::Name;
        }
    }

    fn info(u: &Box_) -> StreamInfo {
        StreamInfo {
            channels: u.channels,
            session_version: u.channels.into(),
            ..from(NAMES[u.name], u.host, u.session, GROUPS[u.group])
        }
    }

    fn second(u: &Box_) -> Option<StreamInfo> {
        u.twice.then(|| StreamInfo {
            destination: SECONDS[u.group].parse().unwrap(),
            ..Self::info(u)
        })
    }

    /// Where a unit sends on a path, and from which address.
    fn sends(u: &Box_, path: usize) -> Option<(Address, Ipv4Addr)> {
        match path {
            _ if !u.on => None,
            0 => {
                let from = u
                    .away
                    .map_or(host(u.host), |n| Ipv4Addr::new(203, 0, 113, n));
                Some((address(&Self::info(u)), from))
            }
            _ => Self::second(u).map(|s| (address(&s), Ipv4Addr::new(198, 51, 100, u.host))),
        }
    }

    fn note(&mut self, what: String) {
        self.log.push(format!("{:>7} {what}", self.now));
    }

    fn apply(&mut self, acts: Vec<Action>) {
        for a in acts {
            match a {
                Action::Join {
                    stream,
                    second,
                    listen,
                    watch,
                    from,
                    over_running,
                    ..
                } => {
                    self.note(format!(
                        "join {} listen {listen} watch {watch} {from:?} {:?} over {over_running}",
                        stream.destination,
                        second.as_ref().map(|s| s.destination),
                    ));
                    self.channels = stream.channels;
                    let at = [Some(address(&stream)), second.as_ref().map(address)];
                    self.check_kept(at, from);
                    let old = std::mem::take(&mut self.s);
                    let mut kept = old.paths.into_iter();
                    let unit = self.patch.identity.as_deref().and_then(Unit::parse);
                    let known = [0, 1].map(|p| {
                        let unit = unit.as_ref();
                        let last = match (unit.and_then(|u| u.last), p) {
                            (Some(l), 0) => Some(l.from.0),
                            (Some(l), _) => l.from.1,
                            (None, 0) => unit.and_then(|u| u.from),
                            _ => None,
                        };
                        let device = unit.and_then(|u| u.device.as_ref());
                        from[p].is_some()
                            && (last == from[p]
                                || self.units.iter().any(|u| {
                                    Some(host(u.host)) == from[p] && Some(&u.device) == device
                                }))
                    });
                    self.s = Session {
                        looked: self.now,
                        listening: listen,
                        watch,
                        look: old.look,
                        paths: [0, 1].map(|p| {
                            let had = kept.next().unwrap();
                            let same = had.at == at[p] && had.from == from[p] && !listen;
                            Path {
                                at: at[p],
                                from: from[p],
                                // Or one its own announcement gives, whoever has the address.
                                known: known[p]
                                    || (same && had.known)
                                    || self.dir.held.values().any(|(i, ..)| {
                                        i.name == NAMES[0] && Some(i.origin) == from[p]
                                    }),
                                ..if same { had } else { Path::default() }
                            }
                        }),
                    };
                }
                Action::RememberSecond { sdp, .. } => {
                    self.patch.paths[1].sdp = Some(sdp);
                }
                Action::Watch { on, .. } => self.s.watch = on,
                Action::FollowName { .. } => self.patch.follow = Some(Follow::Name),
                Action::Leave { .. } => {
                    self.note("leave".into());
                    self.s = Session::default();
                }
                Action::Remember {
                    sdp,
                    identity,
                    last_ptp,
                    ..
                } => {
                    self.patch.paths[0].sdp = Some(sdp);
                    self.patch.identity = identity.or(self.patch.identity.take());
                    self.patch.last_ptp = last_ptp.unwrap_or(self.patch.last_ptp);
                }
                Action::Say { line, .. } => self.note(format!("says: {line}")),
                _ => {}
            }
        }
    }

    /// The engine starts again, from its patch.
    fn start_again(&mut self) {
        self.note("the engine starts again".into());
        self.dir = Directory::default();
        self.s = Session::default();
        let (r, acts) = Resolver::new(std::slice::from_ref(&self.patch), true, self.now);
        self.r = r;
        self.apply(acts);
        self.started = self.now;
        self.other_since = None;
        if self.also.starts {
            let late = [0, 300, 2_000, 6_000, 20_000][self.rng.below(5) as usize];
            self.finds_from = self.now + late;
        }
        self.awaited = self.known_sends().map(|_| self.now);
        self.judge_ends();
        // The one that a person picked, or that was the first of the name, told from all others.
        let unit = self.patch.identity.as_deref().and_then(Unit::parse);
        let its = |(_, (at, a)): &(String, (Address, Ipv4Addr))| {
            let unit = unit.as_ref().filter(|u| !u.disputed && u.from == Some(*a));
            let last = unit.and_then(|u| u.last);
            last.is_some_and(|l| l.at == *at && l.from.0 == *a)
        };
        let by_name = self.goes == Goes::Name && !self.set;
        let played = self.played.clone().filter(|p| by_name && its(p));
        self.judged = played.map(|(device, was)| {
            self.starts.picked.starts += 1;
            Judged {
                device,
                since: self.now,
                was: Some(was),
                waited_ms: 0,
            }
        });
    }

    /// Everything loses its power, and the engine and the devices start again.
    fn power_cut(&mut self) {
        self.note("the power is cut".into());
        self.dark.clear();
        for i in 0..self.units.len() {
            let u = &mut self.units[i];
            if u.on {
                (u.on, u.changed) = (false, self.now);
                self.freed.insert(u.host, self.now);
                let after = [1_000, 10_000, 90_000][self.rng.below(3) as usize];
                self.dark.push((self.now + 500 + self.rng.below(after), i));
            }
        }
        self.start_again();
    }

    /// Those whose power is back, as they were, each under a new session.
    fn power_back(&mut self) {
        let now = self.now;
        let (due, dark) = (self.dark.iter().copied()).partition(|(at, _)| *at <= now);
        self.dark = dark;
        let due: Vec<(u64, usize)> = due;
        for (_, i) in due {
            let host = self.units[i].host;
            if self.units[i].on || self.units.iter().any(|u| u.on && u.host == host) {
                continue;
            }
            let u = &mut self.units[i];
            (u.on, u.changed, u.session) = (true, now, 1_000 + now / 100);
            let u = u.clone();
            self.note(format!("unit {i}, its power is back: {u:?}"));
        }
    }

    fn judge_ends(&mut self) {
        if let Some(j) = self.judged.take().filter(|j| j.waited_ms > 0) {
            self.starts.picked.never += u64::from(j.waited_ms > 1_000);
        }
    }

    /// Rule 26: who is heard after a start, and who could be.
    fn judge(&mut self) {
        let heard = self.s.paths.iter();
        let heard = heard.filter(|p| p.last_packet == Some(self.now));
        let heard = heard.filter_map(|p| p.sender).next();
        if let Some(u) = heard.map(|i| &self.units[i]).filter(|u| u.name == 0) {
            if let Some(sent) = Self::sends(u, 0) {
                self.played = Some((u.device.clone(), sent));
            }
        }
        let Some(mut j) = self.judged.take() else {
            return;
        };
        let its = self.units.iter().position(|u| u.device == j.device);
        let Some(its) = its else {
            return;
        };
        let t = &mut self.starts.picked;
        if heard == Some(its) {
            if j.waited_ms > 0 {
                t.waits.push(j.waited_ms);
            }
            return;
        }
        let announced = |u: &Box_| {
            let told = self.dir.held.get(&u.key());
            told.is_some_and(|(i, ..)| i.name == NAMES[0] && address(i) == address(&Self::info(u)))
        };
        // With nobody else at its address by any name, as far as anything says.
        let clear = |i: usize| {
            let at = address(&Self::info(&self.units[i]));
            let mut all = self.units.iter().enumerate();
            !all.any(|(k, u)| k != i && Self::sends(u, 0).is_some_and(|(to, _)| to == at))
                && !(self.dir.held.values()).any(|(s, ..)| s.name != NAMES[0] && address(s) == at)
        };
        let can = |i: usize| {
            let u = &self.units[i];
            u.on && u.name == 0 && clear(i)
        };
        let sent = Self::sends(&self.units[its], 0);
        if can(its) && (announced(&self.units[its]) || sent == j.was) {
            j.waited_ms += 100;
            match heard {
                Some(i) if self.units[i].name == 0 => t.wrong_ms += 100,
                None => t.silent_ms += 100,
                _ => {}
            }
        } else if heard.is_none() && !self.units[its].on {
            let mut spares = 0..self.units.len();
            if spares.any(|i| i != its && can(i) && announced(&self.units[i])) {
                t.spare_silent_ms += 100;
            }
        }
        let others = self.units.iter().enumerate();
        let mut others = others.filter(|(i, u)| *i != its && u.on && u.name == 0);
        if heard.is_none() && can(its) && announced(&self.units[its]) && others.next().is_none() {
            t.alone_silent_ms += 100;
        }
        let over = self.now - j.since > 300_000;
        self.judged = Some(j);
        if over {
            self.judge_ends();
        }
    }

    /// The device the entry is known by, and the address it was at.
    fn known(&self) -> Option<(String, Ipv4Addr)> {
        let unit = self.patch.identity.as_deref().and_then(Unit::parse)?;
        let by_name = self.goes == Goes::Name && !self.set;
        unit.device.zip(unit.from).filter(|_| by_name)
    }

    /// The device known, if it sends under its name to where the first path is joined.
    fn known_sends(&self) -> Option<usize> {
        let (device, from) = self.known()?;
        let at = self.s.paths[0].at;
        self.units.iter().position(|u| {
            let sends = Self::sends(u, 0).is_some_and(|(to, a)| Some(to) == at && a == from);
            u.name == 0 && u.device == device && sends
        })
    }

    /// Rule 22, after a start: who is heard from the address of the device known.
    fn check_known(&mut self) {
        let heard = self.s.paths[0].sender;
        let heard = heard.filter(|_| self.s.paths[0].last_packet == Some(self.now));
        match self.known_sends() {
            None => self.awaited = None,
            Some(its) => {
                if let Some(since) = self.awaited.filter(|_| heard == Some(its)) {
                    self.starts.waits.push(self.now - since);
                    self.awaited = None;
                }
            }
        }
        let Some((device, from)) = self.known() else {
            self.other_since = None;
            return;
        };
        let there = self.r.devices.get(&from);
        let other = there.is_some_and(|ids| !ids.is_empty() && !ids.contains(&device));
        self.other_since = other.then(|| self.other_since.unwrap_or(self.now));
        let Some(u) = heard.map(|i| &self.units[i]) else {
            return;
        };
        // One that has the name and announces it is a spare: it takes over by name (alert 24).
        let told = self.dir.held.get(&u.key());
        let spare = u.name == 0 && told.is_some_and(|(i, ..)| i.name == NAMES[0]);
        if !spare && u.device != device && Self::sends(u, 0).is_some_and(|(_, a)| a == from) {
            self.starts.others_ms += 100;
            let told = self.other_since.is_some_and(|t| self.now - t > 4_000);
            assert!(
                !told,
                "another device is played at the address of {device}:\n{}",
                self.log.join("\n")
            );
        }
    }

    /// What happens to the network.
    fn happen(&mut self) {
        let i = self.rng.below(self.units.len() as u64) as usize;
        let what = self.rng.below(14);
        if what == 0 {
            self.start_again();
            return;
        }
        if what == 11 && self.rng.one_in(3) {
            let two = self.patch.paths.len() == 2;
            return self.enter(two);
        }
        if what >= 12 {
            // Streams change their groups in place: new versions of the same sessions. One moves,
            // or two change round, and one of the two may be heard long after the other.
            let j = self.rng.below(self.units.len() as u64) as usize;
            let (a, b) = (self.units[i].group, self.units[j].group);
            if what == 12 {
                self.units[i].group = self.rng.below(3) as usize;
            } else {
                (self.units[i].group, self.units[j].group) = (b, a);
            }
            for i in [i, j] {
                let u = self.units[i].clone();
                self.note(format!("unit {i} moved: {u:?}"));
            }
            return;
        }
        let was = self.units[i].clone();
        if was.on {
            match what {
                1 | 2 => {
                    self.units[i].on = false; // its power is pulled
                    self.units[i].changed = self.now;
                    self.freed.insert(was.host, self.now);
                }
                3 | 4 => {
                    self.units[i].on = false;
                    self.units[i].changed = self.now;
                    self.freed.insert(was.host, self.now);
                    let key = was.key();
                    if was.announces && self.dir.held.remove(&key).is_some() {
                        let acts = self.r.lost(self.now, &key);
                        self.apply(acts);
                    }
                }
                5 => self.units[i].announces = !was.announces,
                // Another address, under the same announcement.
                9 if was.away.is_some() => {
                    self.units[i].away = Some((100 + 5 * self.rng.below(30) + i as u64) as u8);
                }
                // Another name, in place: the same session's next version.
                10 => self.units[i].name = self.rng.below(3) as usize,
                _ => return,
            }
        } else {
            let (taken_by, names) = (self.rng.below(5) as usize, self.rng.below(3) as usize);
            let other = self.units[taken_by].clone();
            // A unit takes longer than the 2 s that make a stream missing to start with the
            // address of one just gone.
            let host_free = |h: u8, w: &World| {
                !w.units.iter().any(|u| u.host == h && u.on)
                    && w.freed.get(&h).is_none_or(|t| w.now - t >= 3_000)
            };
            let host = match self.rng.below(3) {
                // Another's old address, when that is off.
                0 if host_free(other.host, self) => other.host,
                1 => 20 + self.rng.below(200) as u8, // a new one
                _ if host_free(was.host, self) => was.host,
                _ => 20 + self.rng.below(200) as u8,
            };
            if !host_free(host, self) {
                return;
            }
            let session = 1_000 + self.now / 100;
            let keep = self.rng.one_in(2);
            let (now, legs) = (self.now, self.rng.one_in(2));
            let late = self.rng.one_in(4);
            let away = self
                .rng
                .one_in(3)
                .then(|| (100 + 5 * self.rng.below(30) + i as u64) as u8);
            let u = &mut self.units[i];
            u.on = true;
            u.changed = now;
            // Now and then its audio comes before its announcement.
            u.announces = !late;
            u.host = host;
            if !keep {
                (u.name, u.group, u.session) = (names, other.group, session);
                u.twice = legs;
                u.away = away;
            }
            // One address and name of the network, one unit: a unit does not keep a session id
            // another unit had at that address.
            if host != was.host {
                u.session = session;
            }
        }
        let u = self.units[i].clone();
        self.note(format!("unit {i}: {u:?}"));
    }

    /// A gateway announces one of the units, as it is or not, or withdraws that.
    fn speak_for_another(&mut self) {
        let i = self.rng.below(5) as usize;
        let mut info = Self::info(&self.units[i]);
        if self.rng.one_in(2) {
            info.destination = GROUPS[self.rng.below(3) as usize].parse().unwrap();
        }
        if self.rng.one_in(3) {
            info.name = NAMES[self.rng.below(3) as usize].into();
        }
        if self.rng.one_in(3) {
            (info.channels, info.session_version) = (8, info.session_version + 7);
        }
        let by = 252 + self.rng.below(3);
        let key = format!("sap {} {} by 192.0.2.{by}", info.origin, info.session_id);
        let acts = if self.rng.one_in(4) {
            self.r.lost(self.now, &key)
        } else {
            let (name, at) = (&info.name, info.destination);
            let line = format!("{key}: {name} at {at} of {} channels", info.channels);
            self.note(line);
            let sighting = Sighting {
                keywords: None,
                stream: info,
                key,
                heard_from: Some(host(252)),
                second: None,
                addresses: Vec::new(),
            };
            self.r.found(self.now, sighting)
        };
        self.apply(acts);
    }

    fn step(&mut self) {
        self.now += 100;
        if self.also.starts && !self.quiet && self.rng.one_in(200) {
            self.start_again();
        }
        if self.also.namesakes {
            if !self.quiet && self.rng.one_in(1_500) {
                self.power_cut();
            }
            self.power_back();
        }
        let often = if self.also.crowded { 15 } else { 60 };
        if !self.quiet && self.rng.one_in(often) {
            self.happen();
        }
        if self.also.formats && self.rng.one_in(200) {
            let i = self.rng.below(5) as usize;
            self.units[i].channels = 6 - self.units[i].channels;
            self.note(format!(
                "unit {i} sends {} channels",
                self.units[i].channels
            ));
        }
        if self.also.gateways && self.rng.one_in(40) {
            self.speak_for_another();
        }
        // Announcements, each unit's every 10 s, some lost.
        for i in 0..self.units.len() {
            let u = self.units[i].clone();
            let due = (self.now / 100 + 7 * i as u64).is_multiple_of(100);
            let fresh = !self.dir.held.contains_key(&u.key());
            if !(u.on && u.announces && (due || fresh) && (self.quiet || !self.rng.one_in(4))) {
                continue;
            }
            let (info, second) = (Self::info(&u), Self::second(&u));
            let k = u.key();
            let now = self.now;
            if u.lists {
                // Read once, and again each 5 s while its packets are not as it says.
                let asked = self.misread_since.is_some()
                    && now.is_multiple_of(5_000)
                    && self.r.described_by(1).contains(&k.as_str());
                if let Some((held, _, last)) = self.dir.held.get_mut(&k).filter(|_| !asked) {
                    if held.name == info.name && held.destination == info.destination {
                        *last = now;
                        continue;
                    }
                }
            }
            match self.dir.held.get_mut(&k) {
                Some((held, _, last)) if *held == info => *last = now,
                _ => {
                    self.dir.held.insert(k.clone(), (info.clone(), now, now));
                    self.note(format!(
                        "heard {} at {} from {}",
                        info.name, info.destination, u.host
                    ));
                    self.proves(&info);
                    let acts = self.r.found(
                        now,
                        Sighting {
                            keywords: None,
                            stream: info,
                            key: k,
                            heard_from: Some(host(u.host)),
                            second,
                            addresses: Vec::new(),
                        },
                    );
                    self.apply(acts);
                }
            }
        }
        let old: Vec<String> = self
            .dir
            .held
            .iter()
            .filter(|(_, (_, _, last))| self.now - last > 300_000)
            .map(|(k, _)| k.clone())
            .collect();
        for k in old {
            self.dir.held.remove(&k);
            self.note(format!("timed out {k}"));
            let acts = self.r.lost(self.now, &k);
            self.apply(acts);
        }
        // DNS-SD, right about who is where.
        if self.now.is_multiple_of(1_000) {
            let devices = self
                .units
                .iter()
                .filter(|u| u.on && (!self.also.starts || self.now >= self.finds_from))
                .map(|u| {
                    let two = self.also.crowded && u.session.is_multiple_of(2);
                    let beside = two.then(|| format!("beside {}", u.host));
                    let ids = [u.device.clone()].into_iter().chain(beside);
                    (host(u.host), ids.collect())
                })
                .collect();
            self.r.set_devices(devices);
        }
        self.receive();
        let acts = self.r.tick(self.now);
        self.apply(acts);
        self.check();
    }

    /// Who sends to `at` on path `path`, and which unit's stream (None: strays).
    fn on_path(&self, path: usize, at: Address) -> Vec<(usize, Ipv4Addr)> {
        let units = self.units.iter().enumerate();
        units
            .filter_map(|(i, u)| Some((i, Self::sends(u, path).filter(|(to, _)| *to == at)?.1)))
            .collect()
    }

    /// Its own audio playing on is never touched, whatever else sends there, unless it is the
    /// same senders' session with a path more or less, or its announcement is not to be told
    /// from another name's.
    fn check_kept(&self, at: [Option<Address>; 2], from: [Option<Ipv4Addr>; 2]) {
        for (p, path) in self.s.paths.iter().enumerate() {
            let Some(u) = path.sender.map(|i| &self.units[i]) else {
                continue;
            };
            let on = u.on && u.name == 0 && path.last_packet == Some(self.now);
            if !on || (path.at == at[p] && path.from == from[p]) {
                continue;
            }
            // The other path goes on.
            let other = &self.s.paths[1 - p];
            if other.from.is_some() && other.from == from[1 - p] && other.sender == path.sender {
                continue;
            }
            // Played on no announcement of its address, it yields; and one renamed to this name
            // since, or whose address another name's announcement gives, is not told.
            let told = self.dir.held.get(&u.key());
            let given = Some(host(u.host)) == path.from
                && p == 0
                && told.is_some_and(|(i, ..)| i.name == NAMES[0] && Some(address(i)) == path.at);
            let strange = self.dir.held.values().any(|(i, ..)| {
                i.origin == host(u.host) && i.name != NAMES[0] && Some(address(i)) == path.at
            });
            // At the address of the device it is known by, another one is not played.
            let unit = self.r.subs[&1].unit.as_ref();
            let another = unit.is_some_and(|k| {
                k.from == path.from && k.device.as_ref().is_some_and(|d| *d != u.device)
            });
            // So does one of whom nothing was announced since it plays.
            assert!(
                !given || strange || another || path.own.is_empty() || self.also.formats,
                "its own audio was interrupted:\n{}",
                self.log.join("\n")
            );
        }
    }

    fn receive(&mut self) {
        let Some(first) = self.s.paths[0].at else {
            return;
        };
        let now = self.now;
        let sending = [0, 1].map(|p| match self.s.paths[p].at {
            Some(at) => self.on_path(p, at),
            None => Vec::new(),
        });
        let taken = [0, 1].map(|p| {
            let from = self.s.paths[p].from;
            let its = sending[p].iter().find(|(_, a)| from == Some(*a));
            its.map(|(i, _)| *i)
        });
        // Paradiso holds a leg back that brings another stream than the one that plays: the one
        // that has played on, else the first.
        let plays_on = [0, 1].map(|p| self.s.paths[p].last_packet.is_some_and(|t| now - t <= 100));
        let held_back = match (taken, plays_on) {
            ([Some(a), Some(b)], [false, true]) if a != b => Some(0),
            ([Some(a), Some(b)], _) if a != b => Some(1),
            _ => None,
        };
        for (p, i) in taken.iter().enumerate() {
            let Some(i) = i.filter(|_| held_back != Some(p)) else {
                continue;
            };
            let u = &self.units[i];
            let path = &mut self.s.paths[p];
            if path.sender != Some(i) {
                self.log.push(format!(
                    "{now:>7} path {}: packets of unit {i} ({})",
                    p + 1,
                    NAMES[u.name]
                ));
            }
            // The engine calls it a gap at its first look after 2 s.
            if path.sender != Some(i) || path.last_packet.is_none_or(|t| now - t > 2_100) {
                path.own.clear();
                path.since = now;
            }
            // The session stayed with it through its silence.
            path.known |= path.last_packet.is_some_and(|t| now - t > 2_000);
            path.sender = Some(i);
            path.last_packet = Some(now);
            // Its own name announced there while this unit plays.
            for (s, ..) in self.dir.held.values() {
                let its = (s.origin, s.session_id);
                if s.name == NAMES[0] && address(s) == first && !path.own.contains(&its) {
                    path.own.push(its);
                }
            }
        }
        let paths = &self.s.paths;
        let plays = [0, 1].map(|p| paths[p].last_packet == Some(now));
        let closed = paths[1].at.is_some() && plays != [true; 2];
        let last = paths.iter().filter_map(|p| p.last_packet).max();
        let look = if self.s.listening || last.is_none_or(|t| now - t >= 1_000) {
            true
        } else {
            (closed || self.s.watch) && now >= self.s.looked + 1_000
        };
        let age = paths.iter().filter_map(|p| p.last_packet).max();
        let mut report = playing();
        report.packet_age_ms = age.map(|t| now - t);
        report.playing = age.is_some();
        let misread = self.s.paths.iter().any(|p| {
            let others = |i: usize| self.units[i].channels != self.channels;
            p.last_packet == Some(now) && p.sender.is_some_and(others)
        });
        self.misread_since = misread.then(|| self.misread_since.unwrap_or(now));
        report.misread_ms = self.misread_since.map(|t| now - t);
        report.playing &= !misread;
        if paths[1].at.is_some() && !self.s.listening {
            report.second_path = SecondPath::Played {
                paths: [0, 1].map(|p| match plays[p] {
                    true => PathState::Active,
                    false if held_back == Some(p) => PathState::Disagrees,
                    false => PathState::Silent,
                }),
            };
        }
        if look {
            self.s.look += 1;
            self.s.looked = now;
            report.look.number = self.s.look;
            for (p, sending) in sending.iter().enumerate() {
                let heard = &mut report.look.paths[p];
                *heard = sending
                    .iter()
                    .map(|(i, a)| sends(*a, *i as u32, now))
                    .collect();
                // Now and then somebody's packet that has nothing to do with it.
                if self.s.paths[p].at.is_some() && self.rng.one_in(8) {
                    heard.push(Heard {
                        packets: 1,
                        ..sends(Ipv4Addr::new(203, 0, 113, 99), 99, now)
                    });
                }
            }
        }
        report.beside = self.r.beside(1).map(|at| Window {
            number: now,
            heard: (self.on_path(0, at).iter())
                .map(|(i, a)| sends(*a, *i as u32, now))
                .collect(),
        });
        let acts = self.r.report(self.now, 1, report);
        self.apply(acts);
    }

    /// Every silence says why, unless nobody sends there.
    fn check_silence(&mut self) {
        let stored = self.r.subs[&1].stored.as_ref().map(address);
        let at = self.s.paths[0].at.or(stored);
        let sent = self.units.iter().filter_map(|u| Self::sends(u, 0));
        let there = sent.filter(|(to, _)| Some(*to) == at).count() > 0;
        let plays = self.s.paths.iter().any(|p| p.last_packet == Some(self.now));
        let state = self.r.state(1).unwrap();
        let said = state.taken.is_some()
            || state.stranger.is_some()
            || state.announced_at.is_some()
            || matches!(state.fine, Fine::Conflict | Fine::FormatMismatch);
        let mute = there && !plays && !said;
        self.mute_since = mute.then(|| self.mute_since.unwrap_or(self.now));
        assert!(
            // Its gap is noticed after 2 s; 2 s more when the one found then stops at once; and 2 s
            // more when its second path was joined again in the first gap.
            self.mute_since.is_none_or(|t| self.now - t <= 7_000),
            "silent with no reason given, {state:?}:\n{}",
            self.log.join("\n")
        );
    }

    fn check(&mut self) {
        self.check_silence();
        if self.also.starts {
            self.check_known();
        }
        self.judge();
        let first_at = self.s.paths[0].at;
        let right = self.units.iter().any(|u| {
            let told = self.dir.held.get(&u.key());
            // From an address its announcement does not give, it is not told from others.
            u.name == 0
                && u.away.is_none()
                && told.is_some_and(|(i, ..)| {
                    i.name == NAMES[0] && address(i) == address(&Self::info(u))
                })
                && Self::sends(u, 0).is_some_and(|(to, _)| Some(to) == first_at)
        });
        self.right_since = right.then(|| self.right_since.unwrap_or(self.now));
        let heard = [0, 1].map(|p| {
            let path = &self.s.paths[p];
            path.sender.filter(|_| path.last_packet == Some(self.now))
        });
        if let [Some(a), Some(b)] = heard {
            self.both_ms += 100;
            assert!(
                a == b,
                "units {a} and {b} are played as one stream:\n{}",
                self.log.join("\n")
            );
        }
        for (p, i) in heard.iter().enumerate() {
            let Some(u) = i.map(|i| &self.units[i]) else {
                continue;
            };
            if u.name == 0 {
                // In another format than was joined, or said to be, it is not heard.
                let fine = self.r.state(1).unwrap().fine;
                if !self.also.formats || u.channels == self.channels && fine == Fine::Receiving {
                    self.own_ms += 100;
                }
                return;
            }
            if self.goes != Goes::Name || self.given == Some((host(u.host), u.session)) {
                continue; // whoever sends there is right, or that one
            }
            let held = self.dir.held.get(&u.key());
            let Some((_, told, _)) = held
                .filter(|(i, ..)| i.name == NAMES[u.name] && address(i) == address(&Self::info(u)))
            else {
                // Nothing announced says whose it is; but its own is there to be played.
                // The one known before is not told apart from it, nor one renamed whose new name
                // was not heard yet: in place, or while the old one is held.
                let its = (host(u.host), u.session);
                let mut told = self.dir.held.values();
                let old = told.any(|(i, ..)| i.name == NAMES[0] && i.origin == host(u.host));
                // With two announcements of the name there, one that has played may be the other's.
                let names = |(i, ..): &&(StreamInfo, u64, u64)| {
                    i.name == NAMES[0] && Some(address(i)) == first_at
                };
                let two = self.dir.held.values().filter(names).count() > 1;
                // Known, renamed without a word, beside one that is announced: alert 24 says so,
                // or 29, in the networks known for it, where another name is announced there too.
                let state = self.r.state(1).unwrap();
                let replaced = state.replaced.as_deref();
                let said = replaced.is_some_and(|t| t.contains("which no announcement gives"))
                    || NOTHING_TELLS.contains(&self.seed) && state.shared.is_some();
                assert!(
                    old || two
                        || said
                        || self.s.paths.iter().any(|p| p.own.contains(&its))
                        || self.right_since.is_none_or(|t| self.now - t < 3_000),
                    "{} is played as {} though that one sends:\n{}",
                    NAMES[u.name],
                    NAMES[0],
                    self.log.join("\n")
                );
                continue;
            };
            // The same announcer gave the address its own name after that, and then a person
            // made the entry: that says which of the two it is.
            let newer = self.dir.held.values().any(|(i, first, _)| {
                i.name == NAMES[0]
                    && i.origin == host(u.host)
                    && address(i) == address(&Self::info(u))
                    && first > told
                    && self.made >= *first
            });
            if newer {
                continue;
            }
            // Taken under its own name's announcement and playing since, from an address that
            // the other's does not give: nothing ties it to that one.
            // Its own name came later than the engine waits.
            // (The second path goes by the first, which has played the same unit on.)
            let same = |q: &usize| heard[*q] == *i;
            let since = [0, p].into_iter().filter(same);
            let since = since.map(|q| self.s.paths[q].since).min();
            let late = since.is_some_and(|t| *told >= t + NEWCOMER_MS);
            let given = p == 0 && u.away.is_none();
            let kept = &self.s.paths[p].own;
            // One renamed in place was its own as its announcer said, however late it was.
            let renamed = kept.contains(&(host(u.host), u.session));
            // Nor does its announcement give the address it sends from: alert 24 says that nothing
            // tells whose that is.
            let replaced = self.r.state(1).unwrap().replaced.as_deref();
            let untold = NOTHING_TELLS.contains(&self.seed)
                && u.away.is_some()
                && replaced.is_some_and(|t| t.contains("sends, and nothing says that it is"));
            assert!(
                untold || late && !kept.is_empty() && !given && !renamed,
                "{} is played as {} though announced since {told}:\n{}",
                NAMES[u.name],
                NAMES[0],
                self.log.join("\n")
            );
        }
    }
}

/// One random network, which settles at the end: how long its own audio and both paths of it played.
fn a_network(seed: u64, also: Also) -> (u64, u64) {
    let w = settled(seed, also);
    (w.own_ms, w.both_ms)
}

/// The same, as it is at the end.
fn settled(seed: u64, also: Also) -> World {
    let mut w = World::new(seed, also);
    for _ in 0..12_000 {
        w.step();
    }
    // The network settles with one unit of the name, announced: it is played, at the latest
    // once the announcements of those gone without a word have timed out (with three
    // addresses under one name, rule 6 stays with the stored one until then).
    for u in &mut w.units {
        u.on = false;
    }
    w.dark.clear();
    let u = &mut w.units[0];
    (u.on, u.announces, u.name, u.host, u.session) = (true, true, 0, 250, 999_999);
    // An entry that goes by its address is played from there.
    let sdp = w.patch.paths[0].sdp.as_deref();
    if let (true, Some(sdp)) = (w.goes != Goes::Name || w.set, sdp) {
        let at = |g: &str| sdp.contains(&format!("{g}/"));
        u.group = GROUPS.iter().position(|g| at(g)).unwrap();
    }
    w.note("settled".into());
    w.quiet = true;
    let mut channels = w.units[0].channels;
    let mut within = |w: &mut World, ms: u64, what: &str| {
        let (mut by, before) = (w.now + ms, w.own_ms);
        while w.own_ms < before + 5_000 {
            // In a new format it is not heard until it is described anew, at most 10 s later.
            let new = w.units[0].channels != channels;
            (channels, by) = (w.units[0].channels, by + 10_000 * u64::from(new));
            assert!(
                w.now < by,
                "seed {seed}: {what}: not played:\n{}",
                w.log.join("\n")
            );
            w.step();
        }
    };
    within(&mut w, 380_000, "the only unit");
    // It starts again with a new session, then the engine does.
    for (what, session) in [("a new session", 1_000_000), ("and the engine again", 0)] {
        w.note(what.into());
        if session == 0 {
            w.start_again();
        } else {
            w.units[0].on = false;
            for _ in 0..40 {
                w.step();
            }
            (w.units[0].on, w.units[0].session) = (true, session);
        }
        // From an address no announcement gives, it is not told from those of another name
        // there: once they have timed out.
        // And while a unit gone without a word is still announced under the name at another
        // address, the entry may stay there (rule 6), as above.
        let stale = w
            .dir
            .held
            .values()
            .any(|(i, ..)| i.name == NAMES[0] && i.origin != host(w.units[0].host));
        let ms = if w.units[0].away.is_some() || stale {
            380_000
        } else {
            60_000
        };
        within(&mut w, ms, what);
    }
    // Another address, under the same announcement.
    if w.units[0].away.is_some() {
        w.note("a new address".into());
        w.units[0].away = Some(99);
        within(&mut w, 60_000, "a new address under the same announcement");
    }
    w
}

/// Networks in which two announcements of the name at one group took turns, each joined anew ten
/// times a second for good (166, 260); in which the known device, renamed, was played by its ID
/// alone beside the one that the name's announcement gives (251); and in which one at the
/// address its device has left was not named for 4 s (706, 1000).
#[test]
fn networks_that_went_wrong_before() {
    for seed in [166, 251, 260, 706, 1_000] {
        a_network(seed, Also::default());
    }
}

#[test]
fn audio_announced_under_another_name_is_never_played_whatever_happens() {
    // By hand, more of them, from another start for several runs side by side:
    // WHOSE_FROM=1001 WHOSE_SEEDS=1000 cargo test --release -p anyway-route-core whose
    let (mut own, mut both) = (0, 0);
    for seed in seeds(40) {
        let of = a_network(seed, Also::default());
        (own, both) = (own + of.0, both + of.1);
    }
    assert!(own > 0 && both > 0, "{own} {both}");
}

/// The same with an engine that is started again every 20 s or so, and told late by DNS-SD who is
/// where: another device at the address of the one known is not played for long, and that one is
/// not waited for.
#[test]
fn nor_after_many_starts_of_the_engine() {
    let (mut waits, mut others_ms) = (Vec::new(), 0);
    for seed in seeds(12) {
        let also = Also {
            starts: true,
            listings: seed % 2 == 1,
            crowded: seed % 4 >= 2,
            ..Also::default()
        };
        let w = settled(seed, also);
        waits.extend(w.starts.waits);
        others_ms += w.starts.others_ms;
    }
    waits.sort_unstable();
    let at = |part: usize| waits.get(waits.len() * part / 1_000).copied().unwrap_or(0);
    println!(
        "{} starts with the known device there; heard after {} ms (median), {} (90 %), {} (99 %), {} (99.9 %), {:?} at most; {} over 1 s; mean {} ms; another device heard from its address for {} s in all",
        waits.len(), at(500), at(900), at(990), at(999), waits.last(),
        waits.iter().filter(|w| **w > 1_000).count(),
        waits.iter().sum::<u64>() / waits.len().max(1) as u64, others_ms / 1_000
    );
    // (The few longer ones are those of any start: two names at one address, say.)
    assert!(at(900) <= 200 && at(970) <= 1_000, "{waits:?}");
}

/// Rule 26: networks in which half the devices have one name, the engine starts again often, and the
/// power of everything is cut now and then: the device that played before a start is heard after it,
/// and a namesake only while that one cannot be.
#[test]
fn the_one_that_played_before_a_start_plays_after_it() {
    let mut all = Picked::default();
    for seed in seeds(16) {
        let also = Also {
            starts: true,
            namesakes: true,
            listings: seed % 2 == 1,
            crowded: seed % 4 >= 2,
            gateways: seed % 8 >= 4,
            ..Also::default()
        };
        let one = settled(seed, also).starts.picked;
        all.starts += one.starts;
        all.wrong_ms += one.wrong_ms;
        all.silent_ms += one.silent_ms;
        all.never += one.never;
        all.spare_silent_ms += one.spare_silent_ms;
        all.alone_silent_ms += one.alone_silent_ms;
        all.waits.extend(one.waits);
    }
    let late = all.waits.iter().filter(|w| **w > 1_000).count() as u64 + all.never;
    println!(
        "{} starts; while the one that played before sends: a namesake heard for {} s, nobody for {} s ({} s of it with no namesake about); not heard within 1 s {late} times, {} of them never; while it does not and a namesake does: nobody heard for {} s",
        all.starts, all.wrong_ms / 1_000, all.silent_ms / 1_000, all.alone_silent_ms / 1_000,
        all.never, all.spare_silent_ms / 1_000
    );
    // (Before the rule: 160 ms a start, and one start of 25 late.)
    assert!(
        all.wrong_ms / all.starts <= 50,
        "a namesake is heard in its place"
    );
    assert!(late * 50 <= all.starts, "{late} late");
}

/// The seeds from 1 on, `runs` of them; or those given.
fn seeds(runs: u64) -> std::ops::Range<u64> {
    let given = |name| std::env::var(name).ok().and_then(|n| n.parse::<u64>().ok());
    let first = given("WHOSE_FROM").unwrap_or(1);
    first..first + given("WHOSE_SEEDS").unwrap_or(runs)
}

/// Networks looked at one by one, in which nothing on the network tells that a sender has another
/// name by now: there alone alert 29, or 24 for one that is announced, is enough. Any other
/// network that plays such a sender fails, to be looked at.
const NOTHING_TELLS: [u64; 4] = [1_500_506, 2_001_016, 2_202_190, 2_403_165];

/// Networks of the kinds below that went wrong before beta.7: a listing under a device's old name
/// played on (1400030, 1400094); a listing given up was the one asked again (1600108); a new
/// description that cannot be played (1600005); a sender back in another format stayed missing
/// (1700005); one that only a gateway had named played on beside the name's own (2300100). And
/// four in which nothing on the network tells that a sender has another name by now: alert 24 or 29
/// says so, no more (1500506, 2001016, 2202190, 2403165).
#[test]
fn mixed_networks_that_went_wrong_before() {
    let lists = Also {
        listings: true,
        ..Also::default()
    };
    let gateways = Also {
        gateways: true,
        ..Also::default()
    };
    let formats = Also {
        gateways: true,
        formats: true,
        ..lists
    };
    let crowded = Also {
        gateways: true,
        crowded: true,
        ..lists
    };
    for (seed, also) in [
        (1_400_030, lists),
        (1_400_094, lists),
        (1_500_506, lists),
        (1_600_005, formats),
        (1_600_108, formats),
        (1_700_005, formats),
        (2_300_100, crowded),
        (2_001_016, Also::default()),
        (2_202_190, gateways),
        (2_403_165, lists),
    ] {
        a_network(seed, also);
    }
}

/// The same with devices that list their streams, hosts that speak for others, formats that change
/// without a word, and more at once: each seed has one of four mixtures (more of them: as above).
#[test]
fn nor_with_listings_gateways_and_formats_that_change() {
    let (mut own, mut both) = (0, 0);
    for seed in seeds(8) {
        let mixed = seed % 4;
        let also = Also {
            listings: true,
            gateways: mixed != 0,
            formats: mixed % 2 == 1,
            crowded: mixed >= 2,
            ..Also::default()
        };
        let of = a_network(seed, also);
        (own, both) = (own + of.0, both + of.1);
    }
    assert!(own > 0 && both > 0, "{own} {both}");
}

// Rule 24

/// "Pulpit" as an engine announces it from host `n`: with itself as the source filter.
fn filtered(n: u8, session: u64) -> StreamInfo {
    StreamInfo {
        source: Some(host(n)),
        ..from("Pulpit", n, session, GROUP)
    }
}

/// "Pulpit" received from host 1, which DNS-SD finds as device "aa" when `known`.
fn an_engine(known: bool) -> Sim {
    let mut sim = sim(&[sub(1, "Pulpit", None)]);
    if known {
        with_devices(&mut sim, &[(1, "aa")]);
    }
    sim.found(&filtered(1, 11), 1);
    let acts = on_air_for(&mut sim, 1_000, &[1]);
    assert_eq!(plays(&sim), Some(host(1)));
    let unit = kept(&acts).unwrap();
    assert_eq!(unit.device.as_deref(), known.then_some("aa"));
    sim
}

/// Its address changes to host `n`; the old announcement stands.
fn moves(sim: &mut Sim, n: u8) {
    sim.found(&filtered(n, 11), n);
    with_devices(sim, &[(n, "aa")]);
}

#[test]
fn a_known_device_whose_address_changed_plays_again_at_once_and_back() {
    let mut sim = an_engine(true);
    for n in [7, 1, 9, 7] {
        on_air_for(&mut sim, 1_000, &[]);
        sim.found(&filtered(n, 11), n);
        let acts = on_air_for(&mut sim, 3_000, &[n]);
        assert!(!all_said(&acts).contains("not played"), "not said at once");
        moves(&mut sim, n);
        on_air_for(&mut sim, 500, &[n]);
        assert_eq!(plays(&sim), Some(host(n)));
        assert!(!sim.flags(1).unit_replaced);
        assert!(!sim.flags(1).name_conflict);
        // Remembered: an engine started again takes it from there.
        let stored = sim.r.subs[&1].stored.as_ref().unwrap();
        assert_eq!(stored.source, Some(host(n)));
        assert!(untouched(&on_air_for(&mut sim, 60_000, &[n])));
    }
}

#[test]
fn a_known_device_is_followed_when_dns_sd_finds_it_long_after_its_announcement() {
    let mut sim = an_engine(true);
    sim.found(&filtered(7, 11), 7);
    on_air_for(&mut sim, 40_000, &[7]);
    assert_eq!(plays(&sim), None);
    with_devices(&mut sim, &[(7, "aa")]);
    on_air_for(&mut sim, 2_500, &[7]);
    assert_eq!(plays(&sim), Some(host(7)));
}

/// The name, the session and the group are the same, and nothing tells the device: a person does.
#[test]
fn a_device_that_cannot_be_told_waits_for_a_person_and_says_who_sends() {
    let nobody: &[(u8, &str)] = &[];
    for (known, found) in [(false, nobody), (true, nobody), (true, &[(7, "bb")])] {
        let mut sim = an_engine(known);
        sim.found(&filtered(7, 11), 7);
        with_devices(&mut sim, found);
        let acts = on_air_for(&mut sim, 200_000, &[7]);
        assert_eq!(plays(&sim), None);
        assert_eq!(state(&sim).stranger, Some(Stranger::Moved(host(7))));
        assert!(all_said(&acts).contains("192.0.2.7"), "{}", all_said(&acts));
        let now = sim.now;
        sim.call(|r, _| r.accept(now, 1));
        on_air_for(&mut sim, 5_000, &[7]);
        assert_eq!(plays(&sim), Some(host(7)));
        assert_eq!(state(&sim).stranger, None);
        assert!(!sim.flags(1).unit_replaced);
    }
}

#[test]
fn a_person_who_routes_it_again_means_the_one_that_was_shown() {
    let mut sim = an_engine(false);
    sim.found(&filtered(7, 11), 7);
    on_air_for(&mut sim, 8_000, &[7]);
    assert_eq!(state(&sim).stranger, Some(Stranger::Moved(host(7))));
    sim.found(&filtered(8, 12), 8);
    let now = sim.now;
    sim.call(|r, _| r.accept(now, 1));
    on_air_for(&mut sim, 5_000, &[8]);
    assert_eq!(plays(&sim), None);
}

#[test]
fn a_device_that_takes_over_the_old_address_or_the_name_is_never_played() {
    // Another at the old address, with a stream of its own at the group; and the device moved.
    let mut sim = an_engine(true);
    sim.found(&from("Vox", 1, 33, GROUP), 1);
    on_air_for(&mut sim, 5_000, &[]);
    on_air_for(&mut sim, 5_000, &[1]);
    assert_eq!(plays(&sim), None);
    sim.found(&filtered(7, 11), 7);
    with_devices(&mut sim, &[(7, "aa"), (1, "bb")]);
    on_air_for(&mut sim, 5_000, &[1, 7]);
    assert_eq!(plays(&sim), Some(host(7)));
    // One that announces the name as from the device's new address, and names itself the sender.
    let mut sim = an_engine(true);
    let forged = StreamInfo {
        source: Some(host(9)),
        ..filtered(7, 11)
    };
    sim.found(&forged, 7);
    with_devices(&mut sim, &[(7, "aa")]);
    on_air_for(&mut sim, 60_000, &[9]);
    assert_eq!(plays(&sim), None);
    // One with the device's ID beside it, while the device sends, and while it is only silent.
    let mut sim = an_engine(true);
    sim.found(&filtered(9, 11), 9);
    with_devices(&mut sim, &[(1, "aa"), (9, "aa")]);
    assert!(untouched(&on_air_for(&mut sim, 60_000, &[1, 9])));
    on_air_for(&mut sim, 60_000, &[9]);
    assert_eq!(plays(&sim), None);
}

/// The device has moved: whoever is at its old address, with its name, its group and a source
/// filter of the same words, is not played from the moment that is known; also when it took over
/// with no gap, so that it plays by then.
#[test]
fn nothing_at_the_old_address_plays_once_the_device_is_known_to_have_moved() {
    let foreign = |filter: bool| StreamInfo {
        source: filter.then(|| host(1)),
        ..from("Pulpit", 1, 77, GROUP)
    };
    for (filter, gap) in [
        (true, 0),
        (true, 1_000),
        (true, 4_000),
        (false, 0),
        (false, 4_000),
    ] {
        let mut sim = match filter {
            true => an_engine(true),
            false => {
                let mut sim = pulpit();
                with_devices(&mut sim, &[(1, "aa")]);
                on_air(&mut sim, &[1]);
                sim
            }
        };
        on_air_for(&mut sim, gap, &[]);
        sim.found(&foreign(filter), 1);
        on_air_for(&mut sim, 3_000, &[1]);
        let new = StreamInfo {
            source: filter.then(|| host(7)),
            ..from("Pulpit", 7, 11, GROUP)
        };
        sim.found(&new, 7);
        with_devices(&mut sim, &[(7, "aa")]);
        let now = sim.now;
        sim.at(now);
        let what = format!("filter {filter}, gap {gap}");
        assert_ne!(plays(&sim), Some(host(1)), "{what}: at once");
        for _ in 0..50 {
            on_air(&mut sim, &[1, 7]);
            assert_ne!(plays(&sim), Some(host(1)), "{what}");
        }
        assert_eq!(plays(&sim), Some(host(7)), "{what}");
        // The device is off again.
        for _ in 0..4_000 {
            on_air(&mut sim, &[1]);
            assert_ne!(plays(&sim), Some(host(1)), "{what}");
        }
    }
}

/// DNS-SD names another address of a device that never moved (its second card's), or of another
/// device with its ID, and its own no more: it plays on, and again after a silence.
#[test]
fn a_device_that_never_moved_is_not_cut_when_dns_sd_names_another_address() {
    for filter in [true, false] {
        let mut sim = if filter { an_engine(true) } else { pulpit() };
        with_devices(&mut sim, &[(1, "aa")]);
        on_air_for(&mut sim, 1_000, &[1]);
        for named in [&[(7, "aa")][..], &[(1, "aa"), (7, "aa")], &[(7, "aa")], &[]] {
            with_devices(&mut sim, named);
            assert!(untouched(&on_air_for(&mut sim, 200_000, &[1])));
            assert_eq!(plays(&sim), Some(host(1)));
            on_air_for(&mut sim, 5_000, &[]);
            on_air_for(&mut sim, 1_000, &[1]);
            assert_eq!(plays(&sim), Some(host(1)), "after a silence");
            assert!(!sim.flags(1).unit_replaced);
        }
    }
}

/// The same of a redundant pair, whose second card DNS-SD names.
#[test]
fn a_pair_is_not_cut_when_dns_sd_names_its_second_card() {
    let mut sim = pair();
    with_devices(&mut sim, &[(1, "aa")]);
    announce_pair(&mut sim);
    on_air_both_for(&mut sim, 2_000, &[1], &[(101, 1)]);
    for named in [101, 7] {
        with_devices(&mut sim, &[(named, "aa")]);
        assert!(untouched(&on_air_both_for(
            &mut sim,
            200_000,
            &[1],
            &[(101, 1)]
        )));
        assert_eq!(both_from(&sim), [Some(host(1)), Some(host(101))]);
    }
}

/// A device announces its stream from both of its cards, and both send: DNS-SD names one, the
/// other or both.
#[test]
fn a_device_that_announces_from_two_addresses_is_not_cut() {
    let mut sim = sim(&[sub(1, "Pulpit", None)]);
    with_devices(&mut sim, &[(1, "aa"), (2, "aa")]);
    sim.found(&filtered(2, 11), 2);
    sim.found(&filtered(1, 11), 1);
    on_air_for(&mut sim, 1_000, &[1, 2]);
    let first = plays(&sim);
    assert!(first.is_some());
    for n in [1, 2, 1, 2] {
        with_devices(&mut sim, &[(n, "aa")]);
        assert!(untouched(&on_air_for(&mut sim, 60_000, &[1, 2])));
        assert_eq!(plays(&sim), first);
    }
}

/// The device moved, sees another at its group and so does not send, nor announce anything. One
/// that took over with no gap is not told from it, and plays on (a known limit), unless DNS-SD
/// finds another device there. Once the device has played from its new address, nobody at the old
/// one is played.
#[test]
fn one_that_took_over_with_no_gap_is_left_when_something_says_that_it_is_another() {
    let theirs = StreamInfo {
        session_id: 77,
        ..filtered(1, 11)
    };
    let mut sim = an_engine(true);
    sim.found(&theirs, 1);
    on_air_for(&mut sim, 3_000, &[1]);
    with_devices(&mut sim, &[(7, "aa")]);
    on_air_for(&mut sim, 60_000, &[1]);
    assert_eq!(plays(&sim), Some(host(1)));
    with_devices(&mut sim, &[(7, "aa"), (1, "bb")]);
    let now = sim.now;
    sim.at(now);
    for _ in 0..4_000 {
        assert_ne!(plays(&sim), Some(host(1)));
        on_air(&mut sim, &[1]);
    }
    assert_eq!(state(&sim).stranger, Some(Stranger::Left(host(1))));
    // A person says that it is the one all the same.
    let now = sim.now;
    sim.call(|r, _| r.accept(now, 1));
    on_air_for(&mut sim, 1_000, &[1]);
    assert_eq!(plays(&sim), Some(host(1)));

    let mut sim = an_engine(true);
    moves(&mut sim, 7);
    on_air_for(&mut sim, 5_000, &[7]);
    assert_eq!(plays(&sim), Some(host(7)));
    sim.lost_as(&key(7, 11));
    sim.found(&theirs, 1);
    for _ in 0..4_000 {
        on_air(&mut sim, &[1]);
        assert_ne!(plays(&sim), Some(host(1)));
    }
    assert_eq!(state(&sim).stranger, Some(Stranger::Left(host(1))));
    sim.found(&filtered(7, 11), 7);
    on_air_for(&mut sim, 5_000, &[7]);
    assert_eq!(plays(&sim), Some(host(7)));
}

/// A second card, or a copy with the device's ID, announces the stream later and sends beside it:
/// DNS-SD has named both, and then only the other. The one that plays has not moved.
#[test]
fn one_of_two_addresses_named_together_that_dns_sd_drops_is_no_move() {
    for filter in [true, false] {
        for announced_first in [true, false] {
            let mut sim = if filter { an_engine(true) } else { pulpit() };
            with_devices(&mut sim, &[(1, "aa")]);
            on_air_for(&mut sim, 1_000, &[1]);
            let second = StreamInfo {
                source: filter.then(|| host(2)),
                ..from("Pulpit", 2, 11, GROUP)
            };
            if announced_first {
                sim.found(&second, 2);
                on_air_for(&mut sim, 1_000, &[1, 2]);
            }
            with_devices(&mut sim, &[(1, "aa"), (2, "aa")]);
            on_air_for(&mut sim, 1_000, &[1, 2]);
            sim.found(&second, 2);
            on_air_for(&mut sim, 1_000, &[1, 2]);
            with_devices(&mut sim, &[(2, "aa")]);
            assert!(untouched(&on_air_for(&mut sim, 60_000, &[1, 2])));
            assert!(untouched(&on_air_for(&mut sim, 60_000, &[1])));
            assert_eq!(plays(&sim), Some(host(1)));
        }
    }
}

/// Two programs on one computer with two cards, each with its ID: the address is both's. DNS-SD
/// then names the one at the other card only: nothing has moved.
#[test]
fn two_devices_at_one_address_are_both_there() {
    let mut sim = an_engine(true);
    with_devices(&mut sim, &[(1, "aa"), (1, "dd"), (2, "aa"), (2, "dd")]);
    on_air_for(&mut sim, 5_000, &[1]);
    // Found there still, so a new session is no sign.
    let renewed = StreamInfo {
        session_id: 77,
        ..filtered(1, 11)
    };
    sim.found(&renewed, 1);
    with_devices(&mut sim, &[(1, "aa"), (1, "dd")]);
    assert!(untouched(&on_air_for(&mut sim, 400_000, &[1])));
    assert_eq!(state(&sim).elsewhere, None);
    assert!(!sim.flags(1).unit_replaced);
    with_devices(&mut sim, &[(1, "dd"), (2, "aa")]);
    assert!(untouched(&on_air_for(&mut sim, 60_000, &[1])));
    assert_eq!(state(&sim).elsewhere, None);
    // Its address changed, beside the same other program.
    let mut sim = an_engine(true);
    on_air_for(&mut sim, 1_000, &[]);
    sim.found(&filtered(7, 11), 7);
    with_devices(&mut sim, &[(7, "dd"), (7, "aa")]);
    on_air_for(&mut sim, 5_000, &[7]);
    assert_eq!(plays(&sim), Some(host(7)));
    assert!(!sim.flags(1).unit_replaced);
}

/// Another session at the old address while DNS-SD finds the device elsewhere: said, never cut. It
/// may be a stranger that took over with no gap, or the device itself, with two addresses, started
/// again; before DNS-SD names the other address, or after.
#[test]
fn another_session_at_the_old_address_is_said_and_nothing_is_cut() {
    for (filter, dns_first) in [(true, false), (true, true), (false, false), (false, true)] {
        let what = format!("filter {filter}, DNS-SD first {dns_first}");
        let mut sim = if filter { an_engine(true) } else { pulpit() };
        with_devices(&mut sim, &[(1, "aa")]);
        on_air_for(&mut sim, 1_000, &[1]);
        let renewed = StreamInfo {
            source: filter.then(|| host(1)),
            ..from("Pulpit", 1, 77, GROUP)
        };
        if dns_first {
            with_devices(&mut sim, &[(7, "aa")]);
            on_air_for(&mut sim, 5_000, &[1]);
            assert_eq!(state(&sim).elsewhere, None, "{what}: the same session");
            sim.found(&renewed, 1);
        } else {
            sim.found(&renewed, 1);
            on_air_for(&mut sim, 60_000, &[1]);
            assert_eq!(state(&sim).elsewhere, None, "{what}: found where it plays");
            with_devices(&mut sim, &[(7, "aa")]);
        }
        let acts = on_air_for(&mut sim, 1_000, &[1]);
        assert!(untouched(&acts), "{what}");
        let said = Some((host(1), host(7)));
        assert_eq!(state(&sim).elsewhere, said, "{what}");
        assert!(!sim.flags(1).unit_replaced, "{what}: said once");
        // It stays, also while DNS-SD names nothing, and after a gap.
        for named in [&[(7, "aa")][..], &[]] {
            with_devices(&mut sim, named);
            assert!(untouched(&on_air_for(&mut sim, 400_000, &[1])), "{what}");
            assert_eq!(state(&sim).elsewhere, said, "{what}");
        }
        on_air_for(&mut sim, 5_000, &[]);
        assert_eq!(state(&sim).elsewhere, None, "{what}: nothing plays");
        on_air_for(&mut sim, 1_000, &[1]);
        assert_eq!(plays(&sim), Some(host(1)), "{what}");
        assert_eq!(state(&sim).elsewhere, said, "{what}");
        // The two-card device, found where it plays again.
        with_devices(&mut sim, &[(1, "aa")]);
        assert!(untouched(&on_air_for(&mut sim, 1_000, &[1])), "{what}");
        assert_eq!(state(&sim).elsewhere, None, "{what}");
        assert!(!sim.flags(1).unit_replaced, "{what}");
    }
}

fn a_new_session_with_its_device_elsewhere() -> Sim {
    let mut sim = an_engine(true);
    let theirs = StreamInfo {
        session_id: 77,
        ..filtered(1, 11)
    };
    sim.found(&theirs, 1);
    on_air_for(&mut sim, 3_000, &[1]);
    with_devices(&mut sim, &[(7, "aa")]);
    on_air_for(&mut sim, 1_000, &[1]);
    assert_eq!(state(&sim).elsewhere, Some((host(1), host(7))));
    sim
}

#[test]
fn a_person_says_that_what_plays_is_right() {
    let mut sim = a_new_session_with_its_device_elsewhere();
    let now = sim.now;
    let acts = sim.call(|r, _| r.accept(now, 1));
    assert!(untouched(&acts));
    assert_eq!(state(&sim).elsewhere, None);
    assert!(untouched(&on_air_for(&mut sim, 400_000, &[1])));
    assert_eq!(state(&sim).elsewhere, None);
    assert!(!sim.flags(1).unit_replaced);
}

#[test]
fn a_person_changes_over_to_where_the_device_is() {
    let mut sim = a_new_session_with_its_device_elsewhere();
    let now = sim.now;
    sim.call(|r, _| r.change_over(now, 1).unwrap());
    assert_ne!(plays(&sim), Some(host(1)), "at once");
    for _ in 0..100 {
        on_air(&mut sim, &[1]);
        assert_ne!(plays(&sim), Some(host(1)));
    }
    assert_eq!(state(&sim).elsewhere, None);
    assert_eq!(state(&sim).stranger, Some(Stranger::Left(host(1))));
    sim.found(&filtered(7, 11), 7);
    on_air_for(&mut sim, 5_000, &[1, 7]);
    assert_eq!(plays(&sim), Some(host(7)));
    assert!(!sim.flags(1).unit_replaced);
    let now = sim.now;
    assert!(sim.r.change_over(now, 1).is_none(), "nothing is asked");
}

/// Back at an address it had left, with DNS-SD silent: its own session announced there anew.
#[test]
fn a_device_back_where_it_was_plays_without_dns_sd() {
    let mut sim = an_engine(true);
    on_air_for(&mut sim, 1_000, &[]);
    moves(&mut sim, 7);
    on_air_for(&mut sim, 5_000, &[7]);
    assert_eq!(plays(&sim), Some(host(7)));
    sim.lost_as(&key(1, 11));
    with_devices(&mut sim, &[]);
    on_air_for(&mut sim, 5_000, &[]);
    sim.found(&filtered(1, 11), 1);
    on_air_for(&mut sim, 5_000, &[1]);
    assert_eq!(plays(&sim), Some(host(1)));
}

/// Random networks: devices with one address or two, on one network or two, of which DNS-SD names
/// either, both or none; some move, strangers come and go at the addresses left. One that sends
/// on, unchanged, is never cut.
#[test]
fn a_device_that_sends_on_unchanged_is_never_cut() {
    for seed in 0..400 {
        let mut rng = Rng(seed * 2 + 1);
        let (filter, two, twin) = (rng.one_in(2), rng.one_in(3), rng.one_in(3));
        let of = |n: u8, session| StreamInfo {
            source: filter.then(|| host(n)),
            ..from("Pulpit", n, session, GROUP)
        };
        let sighting = |n: u8, session| {
            let stream = of(n, session);
            let second = two.then(|| StreamInfo {
                destination: SECOND.parse().unwrap(),
                source: filter.then(|| host(101)),
                ..stream.clone()
            });
            Sighting {
                keywords: None,
                key: key(n, session),
                heard_from: Some(host(n)),
                second,
                addresses: Vec::new(),
                stream,
            }
        };
        let patch = match two {
            true => two_paths(&of(1, 11), sighting(1, 11).second.as_ref()),
            false => sub(1, "Pulpit", None),
        };
        let mut sim = sim(&[patch]);
        let (mut at, mut spare) = (1u8, 2u8);
        with_devices(&mut sim, &[(at, "aa")]);
        sim.call(|r, now| r.found(now, sighting(at, 11)));
        let air = |sim: &mut Sim, ms, at: u8, other: Option<u8>| {
            let one: Vec<u8> = std::iter::once(at).chain(other).collect();
            let second = if two { vec![(101, at)] } else { Vec::new() };
            on_air_both_for(sim, ms, &one, &second)
        };
        air(&mut sim, 2_000, at, None);
        assert_eq!(plays(&sim), Some(host(at)), "seed {seed}");
        // A copy with its ID, or its second card, once it has been there with it.
        let mut copy: Option<u8> = None;
        for step in 0..12 {
            if step == 0 && twin {
                with_devices(&mut sim, &[(at, "aa"), (200, "aa")]);
                air(&mut sim, 1_000, at, None);
                sim.call(|r, now| r.found(now, sighting(200, if rng.one_in(2) { 11 } else { 12 })));
                copy = Some(200);
            }
            if !twin && rng.one_in(4) {
                // It moves, away for a while; a stranger may take its old address and name.
                let gone = on_air_both_for(&mut sim, 200 + rng.below(6_000), &[], &[]);
                drop(gone);
                let old = at;
                (at, spare) = (spare + 1, spare + 2);
                sim.call(|r, now| r.found(now, sighting(at, 11)));
                let stranger = rng.one_in(2).then_some(old);
                if let Some(old) = stranger {
                    sim.found(&of(old, 77), old);
                }
                with_devices(&mut sim, &[(at, "aa")]);
                air(&mut sim, 6_000, at, stranger);
                assert_eq!(plays(&sim), Some(host(at)), "seed {seed}: it moved");
                continue;
            }
            // It sends on; what DNS-SD names changes, and a device with its ID may come.
            let mut named = Vec::new();
            for n in [at, spare, 101] {
                if rng.one_in(2) && (n != 101 || two) {
                    named.push((n, "aa"));
                }
            }
            if twin && rng.one_in(2) {
                named.push((200, "aa"));
            }
            if rng.one_in(3) {
                named.push((201, "bb"));
            }
            with_devices(&mut sim, &named);
            let ms = 500 + rng.below(20_000);
            let sends = copy.filter(|_| rng.one_in(2));
            let acts = air(&mut sim, ms, at, sends);
            assert!(
                untouched(&acts),
                "seed {seed}, named {named:?}: {}",
                all_said(&acts)
            );
            assert_eq!(plays(&sim), Some(host(at)), "seed {seed}, named {named:?}");
        }
    }
}

#[test]
fn two_engines_that_swap_addresses_are_each_followed() {
    let vox = |n: u8| StreamInfo {
        source: Some(host(n)),
        ..from("Vox", n, 22, SECOND)
    };
    let mut sim = an_engine(true);
    sim.found(&vox(2), 2);
    with_devices(&mut sim, &[(1, "aa"), (2, "bb")]);
    on_air_for(&mut sim, 1_000, &[1]);
    // Both off, then each at the other's address; both old announcements stand.
    on_air_for(&mut sim, 2_500, &[]);
    sim.found(&filtered(2, 11), 2);
    sim.found(&vox(1), 1);
    with_devices(&mut sim, &[(2, "aa"), (1, "bb")]);
    on_air_for(&mut sim, 2_500, &[2]);
    assert_eq!(plays(&sim), Some(host(2)));
    assert!(!sim.flags(1).unit_replaced);
}

/// The first of two networks gives the device another address: the second path plays on, with no
/// break, and the first is followed.
#[test]
fn one_path_of_two_is_followed_to_its_new_address_while_the_other_plays() {
    let two = |n: u8| {
        let first = filtered(n, 11);
        let second = StreamInfo {
            destination: SECOND.parse().unwrap(),
            source: Some(host(101)),
            ..first.clone()
        };
        (first, second)
    };
    let announce = |sim: &mut Sim, n: u8| {
        let (stream, second) = two(n);
        let addresses = vec![address(&stream), address(&second)];
        let sighting = Sighting {
            keywords: None,
            stream,
            key: key(n, 11),
            heard_from: Some(host(n)),
            second: Some(second),
            addresses,
        };
        sim.call(|r, now| r.found(now, sighting));
    };
    let patch = two_paths(&two(1).0, Some(&two(1).1));
    let mut sim = sim(&[patch]);
    with_devices(&mut sim, &[(1, "aa")]);
    announce(&mut sim, 1);
    on_air_both_for(&mut sim, 2_000, &[1], &[(101, 1)]);
    assert_eq!(both_from(&sim), [Some(host(1)), Some(host(101))]);
    on_air_both_for(&mut sim, 3_000, &[], &[(101, 7)]);
    announce(&mut sim, 7);
    with_devices(&mut sim, &[(7, "aa")]);
    for _ in 0..50 {
        on_air_both(&mut sim, &[7], &[(101, 7)]);
        assert_eq!(sim.fine(1), Fine::Receiving);
    }
    assert_eq!(both_from(&sim), [Some(host(7)), Some(host(101))]);
}

/// A pair that was routed before it was announced (`filter`: none, or a sender's, on both paths).
fn pair_given(filter: Option<[u8; 2]>) -> (Sim, impl Fn(&mut Sim, [u8; 2])) {
    let described = |filter: Option<[u8; 2]>| {
        let of = |path: usize, group: &str| StreamInfo {
            source: filter.map(|f| host(f[path])),
            ..from("Pulpit", 1, 11, group)
        };
        (of(0, GROUP), of(1, SECOND))
    };
    let (first, second) = described(filter);
    let mut sim = sim(&[two_paths(&first, Some(&second))]);
    on_air_both_for(&mut sim, 2_000, &[1], &[(2, 1)]);
    assert_eq!(both_from(&sim), [Some(host(1)), Some(host(2))]);
    let announce = move |sim: &mut Sim, filter: [u8; 2]| {
        let (stream, second) = described(Some(filter));
        let sighting = Sighting {
            keywords: None,
            key: key(1, 11),
            heard_from: Some(host(1)),
            addresses: vec![address(&stream), address(&second)],
            second: Some(second),
            stream,
        };
        sim.call(|r, now| r.found(now, sighting));
    };
    (sim, announce)
}

/// Its announcement names the senders that play already: a path that is lost, for however long,
/// opens nothing, and is there again by itself.
#[test]
fn a_path_lost_opens_nothing_when_the_announcement_names_whom_it_plays() {
    for lost in [0, 1] {
        let (mut sim, announce) = pair_given(None);
        announce(&mut sim, [1, 2]);
        let (one, two): (&[u8], &[(u8, u8)]) = match lost {
            0 => (&[], &[(2, 1)]),
            _ => (&[1], &[]),
        };
        let mut acts = on_air_both_for(&mut sim, 60_000, one, two);
        acts.extend(on_air_both_for(&mut sim, 5_000, &[1], &[(2, 1)]));
        assert!(untouched(&acts), "path {lost}: {}", all_said(&acts));
        assert_eq!(both_from(&sim), [Some(host(1)), Some(host(2))]);
        assert_eq!(sim.fine(1), Fine::Receiving);
    }
}

/// The announcement names a new sender for the path that is lost: nothing is opened for it until it
/// sends the stream there; then it is joined once, over the session that plays. A stranger is not.
#[test]
fn a_path_lost_is_joined_from_its_new_sender_once_that_one_sends() {
    for lost in [0, 1] {
        let (mut sim, announce) = pair_given(Some([1, 2]));
        let named = if lost == 0 { [5, 2] } else { [1, 5] };
        let air = |sim: &mut Sim, ms, on_lost: &[(u8, u8)]| {
            (0..ms / LISTEN_MS)
                .flat_map(|_| match lost {
                    0 => on_air_as(sim, on_lost, &[(2, 1)]),
                    _ => on_air_as(sim, &[(1, 1)], on_lost),
                })
                .collect::<Vec<Action>>()
        };
        air(&mut sim, 1_000, &[]);
        announce(&mut sim, named);
        let mut acts = air(&mut sim, 60_000, &[]);
        acts.extend(air(&mut sim, 10_000, &[(9, 9)]));
        // Nor is one at the address announced that sends another stream.
        acts.extend(air(&mut sim, 10_000, &[(5, 9)]));
        assert!(untouched(&acts), "path {lost}: {}", all_said(&acts));
        let acts = air(&mut sim, 10_000, &[(9, 9), (5, 1)]);
        let over: Vec<bool> = acts
            .iter()
            .filter_map(|a| match a {
                Action::Join { over_running, .. } => Some(*over_running),
                _ => None,
            })
            .collect();
        assert_eq!((over, leaves(&acts)), (vec![true], 0), "path {lost}");
        assert_eq!(both_from(&sim), named.map(|n| Some(host(n))));
    }
}

/// A dispute that is over stays so in the patch when the second path plays alone from an address
/// of its own (the shared address is the same unit's, and is told): a start would wait for it.
#[test]
fn a_dispute_that_ended_on_the_second_path_from_its_own_address_is_over_in_the_patch() {
    let text = "from=192.0.2.11;session=192.0.2.11/100;by=person;disputed";
    let first = from("Pulpit", 11, 100, GROUP);
    let mut sim = sim(&[with_identity(
        two_paths(&first, Some(&from("Pulpit", 11, 100, SECOND))),
        text,
    )]);
    let pulpit = Sighting {
        keywords: None,
        stream: first,
        key: key(11, 100),
        heard_from: Some(host(11)),
        second: Some(from("Pulpit", 11, 100, SECOND)),
        addresses: Vec::new(),
    };
    sim.call(|r, now| r.found(now, pulpit));
    let drums = Sighting {
        keywords: None,
        stream: from("Drums", 11, 12, GROUP),
        key: key(11, 12),
        heard_from: Some(host(11)),
        second: None,
        addresses: Vec::new(),
    };
    sim.call(|r, now| r.found(now, drums));
    on_air_both_for(&mut sim, 5_000, &[11], &[(12, 11)]);
    let k = key(11, 12);
    let mut acts = sim.call(|r, now| r.lost(now, &k));
    acts.extend(on_air_both_for(&mut sim, 60_000, &[], &[(12, 11)]));
    assert_eq!(both_from(&sim)[1], Some(host(12)));
    let last = kept(&acts).expect("the end of the dispute is written");
    assert!(!last.disputed, "{last:?}");
}

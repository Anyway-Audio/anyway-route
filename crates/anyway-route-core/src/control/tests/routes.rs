// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

//! AnywayRoutes: changes of one channel map by several controllers, each made without knowing the
//! others'.

use super::*;
use anyway_control_face::numbers::{roles::ROUTES as ROLE, routes::CHANGE_ENDPOINT_CHANNEL_MAP};

type Entries = Vec<(u16, OcaPortID)>;

fn change(
    p: &mut Peer,
    dev: &mut Device,
    id: u32,
    set: Entries,
    clear: Entries,
) -> Result<(), OcaStatus> {
    let root = dev.root().ono();
    let tree = dev.tree();
    let ono = tree
        .children(root)
        .iter()
        .copied()
        .find(|&o| tree.role(o) == Some(ROLE))
        .expect("found by its role");
    let inputs = (id, OcaMultiMap(set), OcaMultiMap(clear));
    p.call(dev, ono, CHANGE_ENDPOINT_CHANNEL_MAP, &inputs)
}

/// One subscription (ID 1) with these entries, (channel, output).
fn one(tag: &str, map: &[(u16, u16)]) -> (Dir, Shared, Device, u32, Peer, Handles) {
    let d = Dir::new(tag);
    let core = open(&d);
    let (mut dev, t, _, mut p, h) = rig(&core);
    let ep = endpoint("Desk", map, 0);
    add(&mut p, &mut dev, t, &ep, EpState::Running).unwrap();
    (d, core, dev, t, p, h)
}

#[test]
fn two_changes_of_one_map_made_from_the_same_one_both_stand() {
    let (d, _core, mut dev, t, mut a, h) = one("routes-two", &[(1, 1)]);
    let mut b = Peer::connect(&mut dev);
    // Given whole, as AES70's own method has it, the second takes the first back: it stays so for
    // the controllers that use it.
    for (p, map) in [
        (&mut a, vec![(1u16, out(1)), (2, out(2))]),
        (&mut b, vec![(1, out(1)), (2, out(3))]),
    ] {
        let () = p
            .call(
                &mut dev,
                t,
                mta::SET_ENDPOINT_CHANNEL_MAP,
                &(1u32, OcaMultiMap(map)),
            )
            .unwrap();
    }
    assert_eq!(map_of(&saved(&d), 1), [(1, 1), (3, 2)]);
    // By what differs, all three stand: put on, put on, taken off.
    change(&mut a, &mut dev, 1, vec![(2, out(2))], vec![]).unwrap();
    change(&mut b, &mut dev, 1, vec![(2, out(4))], vec![]).unwrap();
    change(&mut a, &mut dev, 1, vec![], vec![(1, out(1))]).unwrap();
    assert_eq!(map_of(&saved(&d), 1), [(2, 2), (3, 2), (4, 2)]);
    // Everybody is told, as of any change of the endpoints.
    tell(&mut dev, &h);
    let shown = &get_endpoints(&mut b, &mut dev, t)[0].channel_map;
    assert_eq!(shown.0.len(), 3);
}

#[test]
fn of_one_crossing_the_later_change_holds_and_only_what_is_there_is_taken_off() {
    let (d, core, mut dev, _, mut p, _) = one("routes-same", &[(1, 1), (1, 2)]);
    let lines = |core: &Shared| lock(core).history().last_seq();
    change(&mut p, &mut dev, 1, vec![(2, out(1))], vec![(1, out(1))]).unwrap();
    assert_eq!(map_of(&saved(&d), 1), [(1, 2), (2, 1)]);
    // Channel 1 is off output 1 already; what somebody else put there stays, and nothing is said.
    let before = lines(&core);
    change(&mut p, &mut dev, 1, vec![], vec![(1, out(1))]).unwrap();
    change(&mut p, &mut dev, 1, vec![(2, out(1))], vec![]).unwrap();
    assert_eq!(map_of(&saved(&d), 1), [(1, 2), (2, 1)]);
    assert_eq!(lines(&core), before);
}

#[test]
fn a_subscription_goes_with_its_last_entry_unless_another_was_put_there_meanwhile() {
    let (d, _core, mut dev, t, mut p, _) = one("routes-last", &[(1, 1)]);
    change(&mut p, &mut dev, 1, vec![(2, out(2))], vec![]).unwrap();
    change(&mut p, &mut dev, 1, vec![], vec![(1, out(1))]).unwrap();
    assert_eq!(map_of(&saved(&d), 1), [(2, 2)]);
    change(&mut p, &mut dev, 1, vec![], vec![(2, out(2))]).unwrap();
    assert!(get_endpoints(&mut p, &mut dev, t).is_empty());
    // Gone: nothing is left to take off it, and nothing can be put on it.
    change(&mut p, &mut dev, 1, vec![], vec![(2, out(2))]).unwrap();
    assert_eq!(
        change(&mut p, &mut dev, 1, vec![(2, out(2))], vec![]),
        Err(OcaStatus::ParameterOutOfRange)
    );
}

#[test]
fn an_entry_takes_its_output_from_another_subscription() {
    let (d, _core, mut dev, t, mut p, _) = one("routes-other", &[(1, 1), (2, 2)]);
    let ep = endpoint("Stage", &[(1, 3)], 0);
    add(&mut p, &mut dev, t, &ep, EpState::Running).unwrap();
    change(&mut p, &mut dev, 2, vec![(1, out(2))], vec![]).unwrap();
    change(&mut p, &mut dev, 1, vec![], vec![(2, out(2))]).unwrap();
    assert_eq!(map_of(&saved(&d), 1), [(1, 1)]);
    assert_eq!(map_of(&saved(&d), 2), [(2, 1), (3, 1)]);
}

#[test]
fn bad_entries_are_refused_and_nothing_changes() {
    let (d, core, mut dev, _, mut p, _) = one("routes-bad", &[(1, 1)]);
    for bad in [
        (1, out(9)),
        (1, out(0)),
        (0, out(2)),
        (65, out(2)),
        (1, input(1)),
    ] {
        assert_eq!(
            change(&mut p, &mut dev, 1, vec![(2, out(2)), bad.clone()], vec![]),
            Err(OcaStatus::ParameterOutOfRange),
            "{bad:?}"
        );
    }
    let twice = vec![(1, out(2)), (2, out(2))];
    assert_eq!(
        change(&mut p, &mut dev, 1, twice, vec![]),
        Err(OcaStatus::ParameterOutOfRange)
    );
    assert_eq!(map_of(&saved(&d), 1), [(1, 1)]);
    // One who may only look may not.
    let grant = Grant::new(Principal::local(), Role::Viewer, Via::Local);
    let mut looks = Peer::connect_as(&mut dev, grant);
    assert_eq!(
        change(&mut looks, &mut dev, 1, vec![(2, out(2))], vec![]),
        Err(OcaStatus::PermissionDenied)
    );
    assert_eq!(map_of(&lock(&core).patch().clone(), 1), [(1, 1)]);
}

#[test]
fn a_change_not_saved_is_refused_as_any_other() {
    let (d, core, mut dev, _, mut p, _) = one("routes-unsaved", &[(1, 1)]);
    d.break_it();
    assert_eq!(
        change(&mut p, &mut dev, 1, vec![(2, out(2))], vec![]),
        Err(OcaStatus::DeviceError)
    );
    assert_eq!(map_of(&lock(&core).patch().clone(), 1), [(1, 1)]);
}

#[test]
fn two_channels_of_a_send_picked_at_once_both_stand() {
    let d = Dir::new("routes-send");
    let core = open_sending(&d);
    let (mut dev, t, _, mut p, _) = rig(&core);
    add(
        &mut p,
        &mut dev,
        t,
        &send_ep("Mix", &[1, 2]),
        EpState::Running,
    )
    .unwrap();
    let sources = |core: &Shared| lock(core).patch().sends[0].sources.clone();
    change(
        &mut p,
        &mut dev,
        1,
        vec![(1, input(3))],
        vec![(1, input(1))],
    )
    .unwrap();
    change(
        &mut p,
        &mut dev,
        1,
        vec![(2, input(4))],
        vec![(2, input(2))],
    )
    .unwrap();
    assert_eq!(sources(&core), [3, 4]);
    change(&mut p, &mut dev, 1, vec![], vec![(2, input(4))]).unwrap();
    assert_eq!(sources(&core), [3]);
    // No send without a channel, with a gap between them, or on an input that is not there.
    for (set, clear) in [
        (vec![], vec![(1, input(3))]),
        (vec![(3, input(1))], vec![]),
        (vec![(2, input(99))], vec![]),
        (vec![(2, out(1))], vec![]),
    ] {
        let got = change(&mut p, &mut dev, 1, set, clear);
        assert_eq!(got, Err(OcaStatus::ParameterOutOfRange));
    }
    assert_eq!(sources(&core), [3]);
}

/// A Take over AES70: answered with what it did, and the same again for its number; a set this
/// engine does not keep is not one it knows.
#[test]
fn a_take_over_aes70_is_answered_and_the_same_again() {
    use anyway_control_face::numbers::{routes::TAKE, take_result};
    let (d, _core, mut dev, _, mut p, _) = one("routes-take", &[(1, 1)]);
    let root = dev.root().ono();
    let tree = dev.tree();
    let ono = *tree
        .children(root)
        .iter()
        .find(|&&o| tree.role(o) == Some(ROLE))
        .unwrap();
    let line = |output, name: &str| TakeLineEntry {
        output,
        to: SourceKey {
            name: name.into(),
            channel: 1,
            ..SourceKey::default()
        },
        asked: true,
        expects: SourceKey {
            name: "Desk".into(),
            channel: 1,
            ..SourceKey::default()
        },
    };
    let take = TakeEntry {
        format: FORMAT,
        number: [3; 8],
        lines: vec![line(1, "Desk"), line(2, "Desk")],
        ..TakeEntry::default()
    };
    let (a,): (TakeAnswerEntry,) = p.call(&mut dev, ono, TAKE, &(take.clone(),)).unwrap();
    // Output 2 played nothing: nothing is changed, and it is named.
    assert!(!a.applied);
    let said: Vec<_> = a.results.iter().map(|r| (r.output, r.result)).collect();
    assert_eq!(
        said,
        [(1, take_result::NOT_DONE), (2, take_result::CHANGED_SINCE)]
    );
    let take = TakeEntry {
        number: [4; 8],
        lines: vec![line(2, "Desk")]
            .into_iter()
            .map(|mut l| {
                l.expects = SourceKey::default();
                l
            })
            .collect(),
        ..take
    };
    let (a,): (TakeAnswerEntry,) = p.call(&mut dev, ono, TAKE, &(take.clone(),)).unwrap();
    assert!(a.applied, "{a:?}");
    assert_eq!(map_of(&saved(&d), 1), [(1, 1), (2, 1)]);
    let (again,): (TakeAnswerEntry,) = p.call(&mut dev, ono, TAKE, &(take,)).unwrap();
    assert_eq!(again, a);
    let of_set = TakeEntry {
        format: FORMAT,
        number: [5; 8],
        set: [9; 16],
        ..TakeEntry::default()
    };
    let got = p.call::<_, (TakeAnswerEntry,)>(&mut dev, ono, TAKE, &(of_set,));
    assert_eq!(got.unwrap_err(), OcaStatus::ParameterOutOfRange);
}

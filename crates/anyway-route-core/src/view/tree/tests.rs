// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

use super::*;
use crate::view::fixtures::*;
use crate::view::to_output;
use crate::view::trace::StepKind;

#[test]
fn roots_are_sends_by_location_branches_are_receives_leaves_their_channels() {
    let (m, ds) = located_stage_to_foh();
    let t = tree(&m, &ds, &TreeOptions::default());
    assert_eq!(
        t.locations.len(),
        1,
        "FOH Booth sends nothing: no roots there"
    );
    assert_eq!(t.locations[0].name, "Stage");
    let r = &t.locations[0].roots[0];
    assert_eq!(
        (
            r.channels.as_str(),
            r.branches[0].channels.as_str(),
            r.branches[0].leaves.len()
        ),
        ("1-8", "1-8", 8)
    );
    assert_eq!(r.branches[0].location, "FOH Booth");
    assert_eq!(
        (r.side, r.problem, r.step.mark),
        (RootSide::All, false, Mark::Ok)
    );
    assert_eq!(r.branches[0].step.kind, StepKind::Receive);
    assert_eq!(r.branches[0].leaves[7].channel, 8);
    assert_eq!(r.branches[0].leaves[7].step.label, "Out 8");
}

#[test]
fn channel_ranges_are_runs() {
    assert_eq!(channel_ranges(&[8, 1, 2, 3, 5, 7, 2]), "1-3, 5, 7-8");
    assert_eq!(channel_ranges(&[]), "");
    assert_eq!(channel_ranges(&[4]), "4");
}

#[test]
fn a_bad_send_makes_every_branch_after_a_problem() {
    let (m, ds) = send_turned_off_receive_without_sound();
    let r = &tree(&m, &ds, &TreeOptions::default()).locations[0].roots[0];
    assert_eq!(r.step.mark, Mark::Problem);
    assert!(r.problem);
    assert!(r.branches.iter().all(|b| b.step.mark == Mark::AfterProblem));
    assert!(r
        .branches
        .iter()
        .flat_map(|b| &b.leaves)
        .all(|l| l.step.mark == Mark::AfterProblem));
}

#[test]
fn a_branch_takes_its_worst_route() {
    // Console plays Stagebox A's channel 1 (playing) and channel 2 (no sound) on two
    // subscriptions: its branch is the worse.
    let c = playing_on(
        playing_on(
            engine("c", "Console"),
            2,
            "Stagebox A",
            vec![to_output(1, 1)],
            3,
        ),
        3,
        "Stagebox A",
        vec![to_output(2, 2)],
        1,
    );
    let (m, ds) = drawn(vec![stagebox(), c]);
    let t = tree(&m, &ds, &TreeOptions::default());
    let r = t.locations[0]
        .roots
        .iter()
        .find(|r| r.device == "s")
        .unwrap();
    let b = &r.branches[0];
    assert_eq!(
        (b.step.mark, b.step.words.as_str(), b.channels.as_str()),
        (Mark::Problem, "No sound arriving", "1-2")
    );
    assert!(b.problem && r.problem);
}

#[test]
fn problems_only_keeps_bad_paths_problems_first() {
    let (m, ds) = one_good_one_bad_receive();
    let t = tree(
        &m,
        &ds,
        &TreeOptions {
            problems_only: true,
            ..Default::default()
        },
    );
    let roots: Vec<_> = t.locations.iter().flat_map(|l| &l.roots).collect();
    assert_eq!(roots.len(), 1);
    assert_eq!(
        roots[0]
            .branches
            .iter()
            .map(|b| b.device_name.as_str())
            .collect::<Vec<_>>(),
        ["House amp"]
    );
    // Without it, every root and branch, in matrix order.
    let all = tree(&m, &ds, &TreeOptions::default());
    let names: Vec<_> = all.locations[0]
        .roots
        .iter()
        .map(|r| r.device_name.as_str())
        .collect();
    assert_eq!(names, ["Laptop", "Stagebox A"]);
}

#[test]
fn problems_only_keeps_every_branch_of_a_bad_root() {
    let (m, ds) = send_turned_off_receive_without_sound();
    let t = tree(
        &m,
        &ds,
        &TreeOptions {
            problems_only: true,
            ..Default::default()
        },
    );
    assert_eq!(t.locations[0].roots[0].branches.len(), 1);
}

#[test]
fn an_unreachable_receiver_is_no_problem_in_problems_only() {
    let (m, ds) = route_into_unreachable_console();
    assert!(tree(
        &m,
        &ds,
        &TreeOptions {
            problems_only: true,
            ..Default::default()
        }
    )
    .locations
    .is_empty());
    let r = &tree(&m, &ds, &TreeOptions::default()).locations[0].roots[0];
    assert_eq!(r.branches[0].step.mark, Mark::Unknown);
    assert!(!r.problem);
}

#[test]
fn from_here_is_what_feeds_a_device_and_what_it_feeds() {
    let (m, ds) = chain_with_routes();
    let t = tree(
        &m,
        &ds,
        &TreeOptions {
            from_here: Some("c".into()),
            ..Default::default()
        },
    );
    let sides: Vec<_> = t
        .locations
        .iter()
        .flat_map(|l| &l.roots)
        .map(|r| (r.device_name.as_str(), r.side))
        .collect();
    assert_eq!(
        sides,
        [
            ("Console", RootSide::Below),
            ("Stagebox A", RootSide::Above)
        ]
    );
    let above = &t.locations[0].roots[1];
    assert_eq!(
        above
            .branches
            .iter()
            .map(|b| b.device.as_str())
            .collect::<Vec<_>>(),
        ["c"]
    );
}

#[test]
fn from_here_shows_a_loopback_send_once() {
    let (m, ds) = loopback_console();
    let t = tree(
        &m,
        &ds,
        &TreeOptions {
            from_here: Some("c".into()),
            ..Default::default()
        },
    );
    let roots: Vec<_> = t.locations.iter().flat_map(|l| &l.roots).collect();
    assert_eq!(roots.len(), 1);
    assert_eq!(roots[0].side, RootSide::Below);
}

/// A branch's leaves are its outputs side by side, not a chain: one output gone is a problem
/// of its own, and the next output still plays.
#[test]
fn a_leaf_gone_leaves_its_siblings_alone() {
    let (m, ds) = drawn(vec![
        stagebox(),
        card(
            playing_on(
                engine("l", "Laptop"),
                2,
                "Stagebox A",
                vec![to_output(1, 3), to_output(2, 1)],
                3,
            ),
            true,
        ),
    ]);
    let t = tree(&m, &ds, &TreeOptions::default());
    let b = &t.locations[0].roots[0].branches[0];
    let marks: Vec<(u16, String, Mark)> = b
        .leaves
        .iter()
        .map(|l| (l.channel, l.step.label.clone(), l.step.mark))
        .collect();
    assert_eq!(marks[0].2, Mark::Problem, "{marks:?}");
    assert_eq!(
        marks[1].2,
        Mark::NotMeasured,
        "an output is not measured: {marks:?}"
    );
    assert_eq!(b.step.mark, Mark::Ok);
}

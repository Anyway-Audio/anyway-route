// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

use std::collections::BTreeSet;

use super::*;
use crate::view::fixtures::*;
use crate::view::status::StatusKind;
use crate::view::to_output;
use crate::view::trace::StepKind;
#[cfg(feature = "phone")]
use crate::view::{
    matrix::{matrix, MatrixOptions},
    sample::mockup_devices,
};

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
    // A send's state is said as a receive's is: "Sending", as "Playing".
    assert_eq!(r.step.words, "Sending");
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

#[test]
fn names_run_shortens_a_run_and_joins_the_rest() {
    let n = |v: &[&str]| names_run(&v.iter().map(|s| s.to_string()).collect::<Vec<_>>());
    assert_eq!(n(&["In 1", "In 2", "In 3"]), "In 1-3");
    assert_eq!(n(&["In 7"]), "In 7");
    assert_eq!(n(&["Main L", "Main R"]), "Main L · Main R");
    assert_eq!(n(&["In 1", "In 3"]), "In 1 · In 3");
}

#[test]
fn a_root_says_its_send_and_count_and_folds() {
    let (m, ds) = mockup_system();
    let stage = |t: &Tree| {
        t.locations
            .iter()
            .find(|l| l.name == "Stage")
            .cloned()
            .expect("Stage")
    };
    let r = stage(&tree(&m, &ds, &TreeOptions::default())).roots[0].clone();
    assert_eq!((r.name.as_str(), r.count), ("Stage 1-8", 8));
    let folded = tree(
        &m,
        &ds,
        &TreeOptions {
            folds: BTreeSet::from([format!("t:{}", r.key)]),
            ..Default::default()
        },
    );
    let f = &stage(&folded).roots[0];
    assert!(f.folded && f.branches.is_empty());
    let loc = tree(
        &m,
        &ds,
        &TreeOptions {
            folds: BTreeSet::from(["t:l:Stage".to_string()]),
            ..Default::default()
        },
    );
    let l = loc.locations.iter().find(|l| l.name == "Stage").unwrap();
    assert!(l.folded && l.roots.is_empty());
}

/// A "from here" line with a right-to-left name at both ends: each side isolated, so that the
/// send reads first.
#[cfg(feature = "phone")]
#[test]
fn from_here_isolates_each_name_of_a_line() {
    let (m, ds) = right_to_left_route();
    let options = TreeOptions {
        from_here: Some("rx".into()),
        ..Default::default()
    };
    let h = tree(&m, &ds, &options).here.expect("here");
    let words: Vec<&str> = h.receives.iter().map(|l| l.words.as_str()).collect();
    let outputs = format!("{} · {}", iso("ראשי"), iso("צד"));
    assert_eq!(words, [format!("{} → {outputs}", iso("שידור"))]);
}

/// A port name with a bidi control cannot break out of a "from here" line's isolates.
#[cfg(feature = "phone")]
#[test]
fn a_port_name_cannot_break_out_of_a_from_here_line() {
    let (m, ds) = hostile_port_route();
    let options = TreeOptions {
        from_here: Some("rx".into()),
        ..Default::default()
    };
    let h = tree(&m, &ds, &options).here.expect("here");
    assert!(
        h.receives.iter().all(|l| reads_send_first(&l.words)),
        "{:?}",
        h.receives[0].words
    );
}

#[test]
fn from_here_has_a_head_with_what_the_device_receives_and_sends() {
    let (m, ds) = mockup_system();
    let t = tree(
        &m,
        &ds,
        &TreeOptions {
            from_here: Some("c".into()),
            ..Default::default()
        },
    );
    let h = t.here.expect("here");
    assert_eq!(
        h.receives
            .iter()
            .map(|l| l.words.as_str())
            .collect::<Vec<_>>(),
        [format!("{} → {} 1-6", iso("Stage 1-8"), iso("In"))]
    );
    assert_eq!(
        h.sends.iter().map(|l| l.words.as_str()).collect::<Vec<_>>(),
        ["Console mix · 4 ch"]
    );
}

#[test]
fn the_mockup_system_has_no_sound_only_on_amp_rack() {
    let (m, ds) = mockup_system();
    let bad: Vec<_> = m
        .routes
        .values()
        .flat_map(|c| c.iter())
        .filter(|(_, s)| s.kind == crate::view::status::StatusKind::NoSound)
        .map(|(k, _)| k.clone())
        .collect();
    assert_eq!(bad.len(), 2);
    assert!(bad.iter().all(|k| k.contains("amp")));
    assert_eq!(dest_of(&ds, "c"), "239.0.0.2:5004");
    assert_eq!(ds.iter().find(|d| d.id == "amp").unwrap().alerts.len(), 1);
}

#[test]
fn from_here_head_says_the_device_its_place_clock_and_each_lines_step() {
    let (m, ds) = mockup_system();
    let here = |id: &str| {
        tree(
            &m,
            &ds,
            &TreeOptions {
                from_here: Some(id.into()),
                ..Default::default()
            },
        )
        .here
    };
    let h = here("c").expect("here");
    assert_eq!(
        (
            h.device.as_str(),
            h.device_name.as_str(),
            h.located.as_str(),
            h.clock.as_str()
        ),
        ("c", "Console", "FOH Booth / Rack B", "Follower")
    );
    assert_eq!(h.receives.len(), 1);
    let r = &h.receives[0].step;
    assert_eq!(
        (r.kind, r.device.as_str(), r.label.as_str(), r.mark),
        (StepKind::Receive, "c", "Stage 1-8", Mark::Ok)
    );
    assert_eq!(h.sends.len(), 1);
    let s = &h.sends[0].step;
    assert_eq!(
        (s.kind, s.device.as_str(), s.label.as_str(), s.mark),
        (StepKind::Send, "c", "Console mix", Mark::Ok)
    );

    let s = here("s").expect("here");
    assert_eq!(
        (s.located.as_str(), s.clock.as_str()),
        ("Stage", "Follower")
    );
    assert!(s
        .receives
        .iter()
        .all(|l| l.words.starts_with(&iso("Console mix"))));
    assert_eq!(
        s.sends.iter().map(|l| l.words.as_str()).collect::<Vec<_>>(),
        ["Stage 1-8 · 8 ch"]
    );

    assert!(here("nobody").is_none());
}

#[test]
fn a_speaker_output_is_a_jack_block() {
    let (m, _) = mockup_system();
    let amp = m
        .receives
        .iter()
        .flat_map(|l| &l.devices)
        .find(|d| d.key == "amp")
        .expect("amp");
    assert_eq!(amp.blocks[0].kind, crate::view::matrix::BlockKind::Jack);
}

#[cfg(feature = "phone")]
#[test]
fn the_tree_is_of_the_engines_the_listen_columns_are_not_branches() {
    let (ds, listen) = mockup_devices();
    let with = |listen| {
        matrix(
            &ds,
            &MatrixOptions {
                by_location: true,
                listen,
                ..Default::default()
            },
        )
    };
    assert_eq!(
        tree(&with(Some(listen)), &ds, &TreeOptions::default()),
        tree(&with(None), &ds, &TreeOptions::default())
    );
}

#[test]
fn a_tap_traces_a_root_from_its_first_channel_and_a_branch_from_its_first_output() {
    let (m, ds) = located_stage_to_foh();
    let r = &tree(&m, &ds, &TreeOptions::default()).locations[0].roots[0];
    assert_eq!(
        r.from,
        TraceFrom::Send {
            name: "Stagebox A".into(),
            destination: "239.0.0.1:5004".into(),
            channel: 1
        }
    );
    assert_eq!(
        r.branches[0].from,
        TraceFrom::Receive {
            device: "c".into(),
            output: 1
        }
    );
}

#[test]
fn a_branch_says_its_leaves_by_kind_and_a_step_its_square() {
    let (m, ds) = send_turned_off_receive_without_sound();
    let r = &tree(&m, &ds, &TreeOptions::default()).locations[0].roots[0];
    // The send is the first bad step: its square is the problem's; after it, none.
    assert_eq!(r.square, Some(StatusKind::NoSound));
    let b = &r.branches[0];
    assert_eq!(b.square, None);
    assert!(!b.runs.is_empty());
    assert!(b
        .runs
        .iter()
        .all(|x| x.mark == Mark::AfterProblem && x.words == "after a problem"));
    assert_eq!(
        b.runs.iter().map(|x| x.labels.len()).sum::<usize>(),
        b.leaves.len()
    );
    let (m, ds) = located_stage_to_foh();
    let b = &tree(&m, &ds, &TreeOptions::default()).locations[0].roots[0].branches[0];
    assert_eq!(b.square, Some(StatusKind::Playing));
    assert!(b
        .runs
        .iter()
        .all(|x| x.mark == Mark::Ok && x.words.is_empty()));
}

#[test]
fn from_here_comes_split_into_what_feeds_it_and_what_it_feeds() {
    let (m, ds) = chain_with_routes();
    let t = tree(
        &m,
        &ds,
        &TreeOptions {
            from_here: Some("c".into()),
            ..Default::default()
        },
    );
    let h = t.here.expect("here");
    assert_eq!(
        h.above
            .iter()
            .map(|a| a.root.device_name.as_str())
            .collect::<Vec<_>>(),
        ["Stagebox A"]
    );
    assert!(h
        .above
        .iter()
        .all(|a| a.root.side == RootSide::Above && a.root.branches.len() == 1));
    assert!(!h.below.is_empty());
    assert!(h.below.iter().all(|b| !b.root.is_empty()));
    assert!(h.receives.iter().all(|l| l.square.is_some()));
}

/// The device the page is connected to is the first of the list; where it is said to be, on a
/// branch or above a device, is its location, not the name of its section.
#[test]
fn the_device_connected_to_is_first_and_its_location_is_said_as_it_is() {
    use crate::view::matrix::{matrix, MatrixOptions};
    let (_, ds) = located_stage_to_foh();
    let at = |home: &str| {
        let home = ds.iter().find(|d| d.role.as_deref() == Some(home)).unwrap();
        let o = MatrixOptions {
            by_location: true,
            home: Some(home.id.clone()),
            ..Default::default()
        };
        (matrix(&ds, &o), home.id.clone())
    };
    let (m, _) = at("Stage");
    let t = tree(&m, &ds, &TreeOptions::default());
    assert_eq!(t.locations[0].name, "This device");
    let receiver = t.locations[0].roots[0].branches[0].device.clone();
    let here = TreeOptions {
        from_here: Some(receiver),
        ..Default::default()
    };
    let h = tree(&m, &ds, &here).here.unwrap();
    assert_eq!(h.above[0].location, "Stage");
    let (m, _) = at("FOH Booth");
    let t = tree(&m, &ds, &TreeOptions::default());
    assert_eq!(t.locations[0].roots[0].branches[0].location, "FOH Booth");
}

/// A line of the head is tapped like a root or a branch: it names its own trace (the phone's;
/// the page draws the lines as text).
#[cfg(feature = "phone")]
#[test]
fn from_here_head_lines_name_their_traces() {
    let (m, ds) = mockup_system();
    let h = tree(
        &m,
        &ds,
        &TreeOptions {
            from_here: Some("c".into()),
            ..Default::default()
        },
    )
    .here
    .expect("here");
    let r = &h.receives[0];
    assert_eq!(
        r.from,
        TraceFrom::Receive {
            device: "c".into(),
            output: r.step.index
        }
    );
    let s = &h.sends[0];
    assert_eq!(
        s.from,
        TraceFrom::Send {
            name: "Console mix".into(),
            destination: "239.0.0.2:5004".into(),
            channel: 1
        }
    );
    let json = serde_json::to_value(s).expect("json");
    assert_eq!(json["from"]["type"], "send");
}

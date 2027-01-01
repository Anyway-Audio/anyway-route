// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

use super::*;
use crate::view::fixtures::*;
use crate::view::status::{CounterEntry, CounterRead};
#[cfg(feature = "phone")]
use crate::view::{
    matrix::{col_key, matrix, MatrixOptions, LISTEN_DEVICE},
    sample::mockup_devices,
    Ear,
};

fn marks(t: &Trace) -> Vec<Vec<Mark>> {
    t.lines
        .iter()
        .map(|l| l.iter().map(|s| s.mark).collect())
        .collect()
}

#[test]
fn down_from_a_send_channel_each_receive_is_a_line() {
    let (m, ds) = stagebox_to_console_and_amp();
    let t = trace(
        &m,
        &ds,
        &TraceFrom::Send {
            name: "Stagebox A".into(),
            destination: dest(&ds),
            channel: 1,
        },
    );
    assert_eq!(t.lines.len(), 2);
    assert_eq!(
        t.lines[0].iter().map(|s| s.kind).collect::<Vec<_>>(),
        [
            StepKind::Input,
            StepKind::Send,
            StepKind::Receive,
            StepKind::Output
        ]
    );
    assert_eq!(
        marks(&t)[0],
        [Mark::NotMeasured, Mark::Ok, Mark::Ok, Mark::NotMeasured]
    );
    assert_eq!(t.cols.len(), 2);
    assert_eq!(
        t.rows,
        [crate::view::matrix::row_key(
            "Stagebox A",
            "239.0.0.1:5004",
            1
        )]
    );
    // In column order: Console, then House amp.
    assert_eq!(t.lines[0][2].device_name, "Console");
    assert_eq!(t.lines[1][2].device_name, "House amp");
    // No level: the input and output steps measure nothing.
    assert_eq!(
        (t.lines[0][0].words.as_str(), t.lines[0][3].words.as_str()),
        ("—", "—")
    );
    assert_eq!(t.note, "");
}

#[test]
fn up_from_a_receive_reaches_the_send_and_the_input_it_carries() {
    let (m, ds) = stagebox_to_console_and_amp();
    let t = trace(
        &m,
        &ds,
        &TraceFrom::Receive {
            device: "c".into(),
            output: 3,
        },
    );
    assert_eq!(t.lines.len(), 1);
    let l = &t.lines[0];
    assert_eq!(
        (
            l[0].label.as_str(),
            l[1].label.as_str(),
            l[2].label.as_str(),
            l[3].label.as_str()
        ),
        ("In 1", "Stagebox A 1", "receive 3", "Out 3")
    );
    assert_eq!(
        (l[1].words.as_str(), l[2].words.as_str()),
        ("Sending", "Playing")
    );
    assert_eq!(t.cols, [crate::view::matrix::col_key("c", 3)]);
}

#[test]
fn the_first_bad_step_is_red_and_the_rest_are_after_a_problem() {
    let (m, ds) = send_turned_off_receive_without_sound();
    let t = trace(
        &m,
        &ds,
        &TraceFrom::Receive {
            device: "c".into(),
            output: 1,
        },
    );
    assert_eq!(
        marks(&t)[0],
        [
            Mark::NotMeasured,
            Mark::Problem,
            Mark::AfterProblem,
            Mark::AfterProblem
        ]
    );
    assert_eq!(t.lines[0][1].words, "Turned off");
}

#[test]
fn mark_line_keeps_unknown_before_the_first_bad_step_and_off_alone_is_no_problem() {
    let step = |mark| Step {
        mark,
        ..Step::default()
    };
    let mut l = [
        step(Mark::Unknown),
        step(Mark::Ok),
        step(Mark::Problem),
        step(Mark::Ok),
    ];
    mark_line(&mut l);
    assert_eq!(
        l.map(|s| s.mark),
        [Mark::Unknown, Mark::Ok, Mark::Problem, Mark::AfterProblem]
    );
    let mut l = [step(Mark::Ok), step(Mark::Off), step(Mark::NotMeasured)];
    mark_line(&mut l);
    assert_eq!(l.map(|s| s.mark), [Mark::Ok, Mark::Off, Mark::NotMeasured]);
}

#[test]
fn an_unreachable_engine_is_unknown_never_red() {
    let (m, ds) = route_into_unreachable_console();
    let t = trace(
        &m,
        &ds,
        &TraceFrom::Receive {
            device: "c".into(),
            output: 1,
        },
    );
    assert_eq!(t.lines[0][2].mark, Mark::Unknown);
    assert!(!marks(&t)[0].contains(&Mark::Problem));
    // A problem after an unknown step is still the first red one.
    let (m, mut ds) = route_into_unreachable_console();
    ds[1].ports = Some(vec![out(2)]);
    let t = trace(
        &m,
        &ds,
        &TraceFrom::Receive {
            device: "c".into(),
            output: 1,
        },
    );
    assert_eq!(
        marks(&t)[0],
        [Mark::NotMeasured, Mark::Ok, Mark::Unknown, Mark::Problem]
    );
}

#[test]
fn a_trace_follows_the_stream_the_matrix_draws_for_a_shared_name() {
    let (m, ds) = two_streams_named_stagebox_a();
    let t = trace(
        &m,
        &ds,
        &TraceFrom::Receive {
            device: "c".into(),
            output: 1,
        },
    );
    assert!(t.rows[0].contains("239.0.0.1:5004"), "{:?}", t.rows);
    assert!(t.lines[0][2].reason.contains("the page cannot tell which"));
}

#[test]
fn another_device_s_stream_is_seen_on_the_network_with_no_input_step() {
    let (m, ds) = seen_stagebox_to_console();
    let t = trace(
        &m,
        &ds,
        &TraceFrom::Receive {
            device: "c".into(),
            output: 1,
        },
    );
    let l = &t.lines[0];
    assert_eq!(
        l.iter().map(|s| s.kind).collect::<Vec<_>>(),
        [StepKind::Send, StepKind::Receive, StepKind::Output]
    );
    assert_eq!(
        (l[0].words.as_str(), l[0].mark),
        ("Found on the network", Mark::Ok)
    );
    assert_eq!(l[0].device_name, "192.0.2.20");
}

#[test]
fn an_engine_receiving_its_own_send_traces_once() {
    let (m, ds) = loopback_console();
    let t = trace(
        &m,
        &ds,
        &TraceFrom::Send {
            name: "Console".into(),
            destination: dest(&ds),
            channel: 1,
        },
    );
    assert_eq!(t.lines.len(), 1);
}

#[test]
fn a_route_on_an_output_taken_away_is_a_problem_in_the_trace() {
    let (m, ds) = route_on_missing_output();
    let t = trace(
        &m,
        &ds,
        &TraceFrom::Send {
            name: "Stagebox A".into(),
            destination: dest(&ds),
            channel: 1,
        },
    );
    let out = t.lines[0].last().unwrap();
    assert_eq!(
        (out.mark, out.words.as_str()),
        (Mark::Problem, "the card no longer has this output")
    );
    assert_eq!(
        out.channel_kind,
        Some(crate::view::matrix::ChannelKind::App)
    );
}

#[test]
fn nothing_connected_and_not_received_are_said() {
    let (m, ds) = stagebox_unrouted();
    let up = trace(
        &m,
        &ds,
        &TraceFrom::Receive {
            device: "c".into(),
            output: 1,
        },
    );
    assert_eq!(up.note, "nothing connected");
    assert_eq!(
        up.lines[0].iter().map(|s| s.kind).collect::<Vec<_>>(),
        [StepKind::Output]
    );
    let down = trace(
        &m,
        &ds,
        &TraceFrom::Send {
            name: "Stagebox A".into(),
            destination: dest(&ds),
            channel: 1,
        },
    );
    assert_eq!(down.note, "not received anywhere");
    assert_eq!(
        down.lines[0].iter().map(|s| s.kind).collect::<Vec<_>>(),
        [StepKind::Input, StepKind::Send]
    );
}

#[test]
fn from_an_input_every_send_carrying_it_is_followed() {
    let (m, ds) = stagebox_to_console_and_amp();
    let t = trace(
        &m,
        &ds,
        &TraceFrom::Input {
            device: "s".into(),
            input: 1,
        },
    );
    assert_eq!(t.lines.len(), 2);
    let none = trace(
        &m,
        &ds,
        &TraceFrom::Input {
            device: "c".into(),
            input: 1,
        },
    );
    assert_eq!(none.note, "no send carries it");
}

#[test]
fn an_input_taken_away_is_a_problem() {
    let (m, mut ds) = stagebox_to_console_and_amp();
    ds[0].ports = Some(vec![out(1), inp(2)]);
    let t = trace(
        &m,
        &ds,
        &TraceFrom::Receive {
            device: "c".into(),
            output: 3,
        },
    );
    assert_eq!(t.lines[0][0].words, "the card no longer has this input");
    assert_eq!(
        marks(&t)[0],
        [
            Mark::Problem,
            Mark::AfterProblem,
            Mark::AfterProblem,
            Mark::AfterProblem
        ]
    );
}

#[test]
fn a_receive_step_carries_its_last_counts_and_the_clock() {
    let (_, mut ds) = stagebox_to_console_and_amp();
    let e = |lost, late| CounterEntry {
        id: 5,
        lost,
        late,
        gaps: 0,
        resyncs: 0,
    };
    ds[1].counter_reads = vec![
        CounterRead {
            at_ms: 0,
            entries: vec![e(0, 0)],
        },
        CounterRead {
            at_ms: 2_000,
            entries: vec![e(3, 2)],
        },
    ];
    let m = crate::view::matrix::matrix(&ds, &Default::default());
    let t = trace(
        &m,
        &ds,
        &TraceFrom::Receive {
            device: "c".into(),
            output: 3,
        },
    );
    assert_eq!((t.lines[0][2].lost, t.lines[0][2].late), (Some(3), Some(2)));
    assert_eq!(t.lines[0][3].lost, None);
}

/// A receive with no sound arriving says when it was last heard as its own field (ms since
/// 1970), for the screen to say in local time.
#[test]
fn a_receive_last_heard_carries_the_time_not_words_of_it() {
    let (_, mut ds) = send_turned_off_receive_without_sound();
    ds[1].states[0].last_heard_unix_ms = 1_797_625_169_000;
    let m = crate::view::matrix::matrix(&ds, &crate::view::matrix::MatrixOptions::default());
    let t = trace(
        &m,
        &ds,
        &TraceFrom::Receive {
            device: "c".into(),
            output: 1,
        },
    );
    let receive = t.lines[0]
        .iter()
        .find(|s| s.kind == StepKind::Receive)
        .unwrap();
    assert!(!receive.reason.contains("last heard"), "{}", receive.reason);
    assert_eq!(receive.heard_ms, Some(1_797_625_169_000));
}

#[cfg(feature = "phone")]
/// The sample system with its Listen columns.
fn listening() -> (Matrix, Vec<Device>) {
    let (ds, listen) = mockup_devices();
    let m = matrix(
        &ds,
        &MatrixOptions {
            listen: Some(listen),
            ..Default::default()
        },
    );
    (m, ds)
}

#[cfg(feature = "phone")]
#[test]
fn up_from_a_listen_column_ends_on_a_listen_step() {
    let (m, ds) = listening();
    let t = trace(&m, &ds, &TraceFrom::Listen { ear: Ear::Left });
    assert_eq!(
        t.lines[0].iter().map(|s| s.kind).collect::<Vec<_>>(),
        [StepKind::Input, StepKind::Send, StepKind::Listen]
    );
    let end = t.lines[0].last().expect("an end");
    assert_eq!(
        (end.label.as_str(), end.device.as_str(), end.mark),
        ("Listen Left", LISTEN_DEVICE, Mark::Ok)
    );
    assert_eq!(t.cols, [col_key(LISTEN_DEVICE, 1)]);
}

#[cfg(feature = "phone")]
#[test]
fn down_from_a_send_channel_a_listen_column_is_a_line_without_an_output() {
    let (m, ds) = listening();
    let t = trace(
        &m,
        &ds,
        &TraceFrom::Send {
            name: "Stage 1-8".into(),
            destination: dest_of(&ds, "s"),
            channel: 8,
        },
    );
    assert_eq!(
        t.lines[0].iter().map(|s| s.kind).collect::<Vec<_>>(),
        [StepKind::Input, StepKind::Send, StepKind::Listen]
    );
    assert_eq!(t.lines[0][2].label, "Listen Left");
    assert!(t.lines.len() > 1, "and the engines that play it");
}

#[cfg(feature = "phone")]
#[test]
fn a_silent_listen_column_traces_to_itself() {
    let (ds, mut listen) = mockup_devices();
    listen.columns = crate::view::listen_columns(&Default::default(), &[]);
    let m = matrix(
        &ds,
        &MatrixOptions {
            listen: Some(listen),
            ..Default::default()
        },
    );
    let t = trace(&m, &ds, &TraceFrom::Listen { ear: Ear::Right });
    assert_eq!(t.note, "nothing connected");
    assert_eq!(
        (t.lines[0].len(), t.lines[0][0].label.as_str()),
        (1, "Listen Right")
    );
}

#[test]
fn a_send_channel_without_an_input_is_no_fault() {
    let (m, mut ds) = stagebox_to_console_and_amp();
    let destination = dest(&ds);
    // Channel 1 leaves the map; channel 2 keeps its number.
    for e in ds.iter_mut().flat_map(|d| d.endpoints.iter_mut().flatten()) {
        if e.direction == crate::view::OcaIODirection::Output {
            e.channel_map.0.retain(|(ch, _)| *ch != 1);
            e.channel_map.0.retain(|(ch, _)| *ch != 2);
            e.channel_map.0.push(crate::view::from_input(2, 1));
        }
    }
    let from = TraceFrom::Send {
        name: "Stagebox A".into(),
        destination,
        channel: 1,
    };
    let input = &trace(&m, &ds, &from).lines[0][0];
    assert_eq!(
        (input.label.as_str(), input.words.as_str(), input.mark),
        ("No input", "sends silence", Mark::NotMeasured)
    );
}

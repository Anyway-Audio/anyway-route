// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

use super::*;
use crate::view::fixtures::*;
use crate::view::lock::{tap, Mode, Open, Tap, Target, ValueOf};
use crate::view::matrix::{matrix, MatrixOptions};
use crate::view::status::StatusKind;
#[cfg(feature = "phone")]
use crate::view::{sample::mockup_devices, Ear};

fn words(s: &[Said]) -> String {
    s.iter().map(|x| x.words.as_str()).collect()
}

fn from_amp() -> TraceView {
    let (m, ds) = mockup_system();
    trace_view(
        &m,
        &ds,
        &TraceFrom::Receive {
            device: "amp".into(),
            output: 1,
        },
        &TraceViewOptions::default(),
    )
}

/// A trace up from a receive named right to left, of a send named so: each name isolated, the
/// channel by its own name, so that the send reads first.
#[cfg(feature = "phone")]
#[test]
fn a_traces_heading_isolates_each_name() {
    let (m, ds) = right_to_left_route();
    let from = TraceFrom::Receive {
        device: "rx".into(),
        output: 1,
    };
    let v = trace_view(&m, &ds, &from, &TraceViewOptions::default());
    assert_eq!(
        v.what,
        format!("{} 1 → {} {}", iso("שידור"), iso("מגבר"), iso("ראשי"))
    );
}

/// A port name with a bidi control cannot break out of the trace heading's isolates.
#[cfg(feature = "phone")]
#[test]
fn a_port_name_cannot_break_out_of_a_traces_heading() {
    let (m, ds) = hostile_port_route();
    let from = TraceFrom::Receive {
        device: "rx".into(),
        output: 1,
    };
    let v = trace_view(&m, &ds, &from, &TraceViewOptions::default());
    assert!(reads_send_first(&v.what), "{:?}", v.what);
}

#[test]
fn from_a_receive_it_starts_ends_and_says_what_else_the_send_feeds() {
    let v = from_amp();
    let what = format!(
        "{} 1 → {} {}",
        iso("Console mix"),
        iso("Amp rack"),
        iso("Main L")
    );
    assert_eq!(v.what, what);
    assert_eq!(
        v.sub,
        "House / Amp rack, upstream to where the sound starts"
    );
    assert_eq!(
        v.sections
            .iter()
            .map(|s| s.heading.as_str())
            .collect::<Vec<_>>(),
        ["Starts", "Ends", "Also from Console mix 1"]
    );
    let rx = &v.sections[1].steps[0];
    assert_eq!(
        (rx.kind.as_str(), words(&rx.what).as_str()),
        ("Receive", "Amp rack · Console mix 1-2")
    );
    assert!(rx.lines[0].problem && rx.lines[0].mark == Some(StatusKind::NoSound));
    assert_eq!(
        words(&v.sections[1].steps[1].lines[0].parts),
        "after a problem"
    );
    assert_eq!(words(&v.tools), "Open Amp rackAlert");
}

#[test]
fn the_receive_says_since_when_and_what_else_its_device_receives() {
    let v = from_amp();
    let rx = &v.sections[1].steps[0];
    let lines: Vec<String> = rx.lines.iter().map(|l| words(&l.parts)).collect();
    assert_eq!(
        lines[1].split(" · since ").next(),
        Some("0 received in 2 s")
    );
    assert_eq!(lines[2], "clock Follower");
    // Lower case, as the mockup: "its other receive, Laptop play: playing".
    assert_eq!(lines[3], "its other receive, Laptop play: playing");
    let since = rx.lines[1].parts.last().expect("a time");
    assert_eq!(
        since.at_ms,
        Some(1_766_349_666_000),
        "when the alert was raised, as the alert list says it"
    );
    assert!(matches!(
        since.opens,
        Some(Target::Value {
            of: ValueOf::Alert { .. }
        })
    ));
    assert_eq!(
        v.tools[1].opens, since.opens,
        "the Alert tool and the time open the same alert"
    );
    let also = &v.sections[2].steps;
    assert_eq!(also.len(), 2);
    assert_eq!(words(&also[0].what), "Laptop");
    assert_eq!(also[0].kind, "Receive");
    assert_eq!(words(&also[0].lines[0].parts), "Playing");
}

#[test]
fn from_a_send_each_receive_is_a_numbered_section() {
    let (m, ds) = mockup_system();
    let v = trace_view(
        &m,
        &ds,
        &TraceFrom::Send {
            name: "Console mix".into(),
            destination: dest_of(&ds, "c"),
            channel: 1,
        },
        &TraceViewOptions::default(),
    );
    assert_eq!(v.what, "Console mix · 1 Main L");
    assert_eq!(
        v.sub,
        "FOH Booth / Rack B / Console, downstream: 3 receives"
    );
    // The sections follow the trace's own line order (the matrix's columns: FOH Booth, House).
    assert_eq!(v.sections[0].heading, "Starts");
    assert_eq!(v.sections[1].heading, "1 · FOH Booth / Laptop");
    assert_eq!(v.sections[2].heading, "2 · House / Amp rack");
    assert_eq!(v.sections[3].heading, "3 · House / Lobby speaker");
    let laptop = &v.sections[1].steps;
    assert_eq!(words(&laptop[0].what), "Laptop · Console mix 1-2");
    assert_eq!(
        words(&laptop[0].lines[0].parts),
        "playing · — lost · — late"
    );
    assert_eq!(laptop[0].lines[0].mark, Some(StatusKind::Playing));
    assert!(!laptop[0].lines[0].problem);
    assert_eq!(words(&laptop[0].lines[1].parts), "clock Follower");
    // Each step's level is of its own channel, and says not measured until the screen has it.
    let of = |s: &StepView| {
        let said = &s.lines.last().unwrap().parts[0];
        assert_eq!(said.words, "level not measured");
        said.level_of.clone().unwrap()
    };
    assert_eq!(of(&laptop[1]), output_key("l", 1));
    assert_eq!(of(&laptop[0]), col_key("l", 1));
    let start = &v.sections[0].steps;
    assert_eq!(of(&start[0]), input_key("c", 1));
    assert_eq!(of(&start[1]), row_key("Console mix", &dest_of(&ds, "c"), 1));
    assert_eq!(laptop[1].kind, "Apps");
    // An app's channel is said by its block's word, a jack's in or out (as the mockups).
    assert_eq!(words(&laptop[1].what), "Laptop app 1 · Rec 1");
    assert_eq!(words(&v.sections[0].steps[0].what), "Console in 1 · Main L");
    assert_eq!(
        words(&v.sections[2].steps[1].what),
        "Amp rack out 1 · Main L"
    );
    // The trace is from this send: its name is not a link.
    assert_eq!(v.sections[0].steps[1].what[0].opens, None);
}

#[test]
fn a_value_opens_what_it_comes_from() {
    let v = from_amp();
    let send = &v.sections[0].steps[1];
    let clock = send.lines[0]
        .parts
        .iter()
        .find(|p| p.words == "Follower")
        .expect("clock");
    assert_eq!(
        clock.opens,
        Some(Target::Value {
            of: ValueOf::Clock { device: "c".into() }
        })
    );
    assert_eq!(words(&send.lines[0].parts), "sending · clock Follower");
    assert_eq!(
        send.what[0].opens,
        Some(Target::Value {
            of: ValueOf::Send {
                name: "Console mix".into(),
                destination: "239.0.0.2:5004".into(),
                channel: 1
            }
        })
    );
    let input = &v.sections[0].steps[0];
    assert_eq!(
        (input.kind.as_str(), words(&input.what).as_str()),
        ("Jack", "Console in 1 · Main L")
    );
    assert_eq!(words(&input.lines[0].parts), "level not measured");
    assert_eq!(
        input.what[0].opens,
        Some(Target::DeviceName { device: "c".into() })
    );
    let rx = &v.sections[1].steps[0];
    assert_eq!(
        rx.lines[0].parts[0].opens,
        Some(Target::Value {
            of: ValueOf::Receive {
                device: "amp".into(),
                output: 1
            }
        })
    );
    assert!(v.sections[1].steps[1].dest);
}

#[test]
fn on_the_phone_the_first_step_says_where_and_there_is_no_title() {
    let (m, ds) = mockup_system();
    let v = trace_view(
        &m,
        &ds,
        &TraceFrom::Send {
            name: "Stage 1-8".into(),
            destination: dest_of(&ds, "s"),
            channel: 8,
        },
        &TraceViewOptions { phone: true },
    );
    assert_eq!((v.what.as_str(), v.sub.as_str()), ("", ""));
    assert_eq!(v.sections.len(), 1);
    assert_eq!(v.sections[0].heading, "");
    assert_eq!(
        words(&v.sections[0].steps[0].lines[0].parts),
        "Stage · level not measured"
    );
}

#[test]
fn a_send_nothing_receives_is_a_start_and_a_note() {
    let (m, ds) = mockup_system();
    let v = trace_view(
        &m,
        &ds,
        &TraceFrom::Send {
            name: "Gone".into(),
            destination: "239.0.0.9:5004".into(),
            channel: 2,
        },
        &TraceViewOptions::default(),
    );
    assert_eq!(v.sections.len(), 1);
    assert_eq!(v.sections[0].heading, "Starts");
    assert_eq!(v.note, "not received anywhere");
    assert_eq!(
        (v.what.as_str(), v.sub.as_str()),
        ("Gone · 2", "downstream: 0 receives")
    );
}

#[cfg(feature = "phone")]
#[test]
fn a_listen_step_is_a_phone_destination() {
    let playing = crate::view::status::Status {
        kind: StatusKind::Playing,
        words: "Playing".into(),
        reason: String::new(),
        heard_ms: None,
    };
    let s = listen_step(crate::view::listen::Ear::Left, &playing);
    assert_eq!(
        (s.kind.as_str(), words(&s.what).as_str()),
        ("Listen", "Left · this phone")
    );
    assert!(s.dest);
    assert_eq!(words(&s.lines[0].parts), "playing · packet-timed");
}

fn view_of(ds: &[Device], from: TraceFrom) -> TraceView {
    let m = matrix(
        ds,
        &MatrixOptions {
            by_location: true,
            split_kind: true,
            home: None,
            #[cfg(feature = "phone")]
            listen: None,
        },
    );
    trace_view(&m, ds, &from, &TraceViewOptions::default())
}

fn amp_out1() -> TraceFrom {
    TraceFrom::Receive {
        device: "amp".into(),
        output: 1,
    }
}

#[test]
fn several_other_receives_are_listed_in_one_line() {
    let (_, mut ds) = mockup_system();
    let amp = ds.iter_mut().find(|d| d.id == "amp").unwrap();
    *amp = playing_on(
        amp.clone(),
        4,
        "Stage 1-8",
        vec![crate::view::to_output(1, 4)],
        3,
    );
    let v = view_of(&ds, amp_out1());
    let rx = &v.sections[1].steps[0];
    assert_eq!(
        words(&rx.lines[3].parts),
        "its other receives, Laptop play: playing, Stage 1-8: playing"
    );
}

#[test]
fn the_alert_tool_is_there_only_when_there_is_an_alert() {
    let (_, mut ds) = mockup_system();
    ds.iter_mut()
        .find(|d| d.id == "amp")
        .unwrap()
        .alerts
        .clear();
    let v = view_of(&ds, amp_out1());
    assert_eq!(words(&v.tools), "Open Amp rack");
    let since = v.sections[1].steps[0].lines[1].parts.last().unwrap();
    assert_eq!(since.opens, None);
    let (m, ds) = mockup_system();
    let v = trace_view(
        &m,
        &ds,
        &TraceFrom::Receive {
            device: "lobby".into(),
            output: 1,
        },
        &TraceViewOptions::default(),
    );
    assert_eq!(words(&v.tools), "Open Lobby speaker");
}

#[test]
fn the_alert_a_trace_links_opens_the_alert_itself_even_when_locked() {
    let (m, ds) = mockup_system();
    let v = trace_view(&m, &ds, &amp_out1(), &TraceViewOptions::default());
    let target = v.tools[1].opens.clone().expect("alert target");
    assert_eq!(
        target,
        Target::Value {
            of: ValueOf::Alert {
                device: "amp".into(),
                id: "amp#5".into(),
                subscription: None,
                send: None
            }
        }
    );
    for mode in [Mode::Locked, Mode::Edit, Mode::Direct] {
        assert!(matches!(
            tap(&m, &ds, mode, &target),
            Tap::Open { open: Open::Alert { ref device, ref id } } if device == "amp" && id == "amp#5"
        ));
    }
}

#[test]
fn two_streams_of_one_name_are_told_apart_by_their_row() {
    let (m, ds) = two_streams_named_stagebox_a();
    let v = trace_view(
        &m,
        &ds,
        &TraceFrom::Receive {
            device: "c".into(),
            output: 1,
        },
        &TraceViewOptions::default(),
    );
    let Some(Target::Value {
        of: ValueOf::Send { destination, .. },
    }) = v.sections[0]
        .steps
        .iter()
        .find(|s| s.kind == "Send")
        .and_then(|s| s.what[0].opens.clone())
    else {
        panic!("the send is linked");
    };
    let down = |dest: &str| {
        trace_view(
            &m,
            &ds,
            &TraceFrom::Send {
                name: "Stagebox A".into(),
                destination: dest.into(),
                channel: 1,
            },
            &TraceViewOptions::default(),
        )
    };
    assert_eq!(down(&destination).note, "");
    let other = ["239.0.0.1:5004", "239.0.0.2:5004"]
        .into_iter()
        .find(|d| *d != destination)
        .unwrap();
    assert_eq!(down(other).note, "not received anywhere");
}

#[test]
fn from_an_input_each_send_channel_it_feeds_is_a_numbered_section() {
    let (m, ds) = mockup_system();
    let v = trace_view(
        &m,
        &ds,
        &TraceFrom::Input {
            device: "c".into(),
            input: 1,
        },
        &TraceViewOptions::default(),
    );
    assert_eq!(v.what, "Console in 1 · Main L");
    assert_eq!(
        v.sub,
        "FOH Booth / Rack B / Console, downstream: 3 receives"
    );
    let heads: Vec<&str> = v.sections.iter().map(|s| s.heading.as_str()).collect();
    assert_eq!(
        heads,
        [
            "1 · Console mix 1",
            "2 · Console mix 1",
            "3 · Console mix 1"
        ]
    );
}

#[test]
fn one_device_sending_two_streams_of_a_name_is_traced_on_the_one_played() {
    let mut s = with(
        engine("s", "Stagebox A"),
        vec![
            send(1, "Stagebox A", &[1, 2]),
            send(2, "Stagebox A", &[1, 2]),
        ],
    );
    s.send_states = vec![
        send_state(1, 1, "Stagebox A", "239.0.0.1:5004"),
        send_state(2, 1, "Stagebox A", "239.0.0.2:5004"),
    ];
    let mut c = playing_on(
        engine("c", "Console"),
        2,
        "Stagebox A",
        vec![crate::view::to_output(1, 1)],
        3,
    );
    // Its description names the second stream.
    c.endpoints.as_mut().unwrap()[0].adaptation_data = b"anyway-route-stream 1\nname: Stagebox A\n\nv=0\r\nc=IN IP4 239.0.0.2/32\r\nm=audio 5004 RTP/AVP 97\r\n".to_vec();
    let (m, ds) = drawn(vec![s, c]);
    let played: Vec<&String> = m
        .routes
        .iter()
        .filter(|(_, c)| !c.is_empty())
        .map(|(r, _)| r)
        .collect();
    assert_eq!(played.len(), 1);
    assert!(
        played[0].contains("239.0.0.2:5004"),
        "the second stream is the one played"
    );
    let v = trace_view(
        &m,
        &ds,
        &TraceFrom::Receive {
            device: "c".into(),
            output: 1,
        },
        &TraceViewOptions::default(),
    );
    assert_eq!(v.rows, [played[0].clone()]);
    let send = v.sections[0]
        .steps
        .iter()
        .find(|s| s.kind == "Send")
        .unwrap();
    assert_eq!(
        send.what[0].opens,
        Some(Target::Value {
            of: ValueOf::Send {
                name: "Stagebox A".into(),
                destination: "239.0.0.2:5004".into(),
                channel: 1
            }
        })
    );
}

#[cfg(feature = "phone")]
fn listening(from: TraceFrom, phone: bool) -> TraceView {
    let (ds, listen) = mockup_devices();
    let m = matrix(
        &ds,
        &MatrixOptions {
            listen: Some(listen),
            ..Default::default()
        },
    );
    trace_view(&m, &ds, &from, &TraceViewOptions { phone })
}

#[cfg(feature = "phone")]
#[test]
fn a_listen_column_traces_to_this_phone() {
    let v = listening(TraceFrom::Listen { ear: Ear::Left }, true);
    let step = v
        .sections
        .last()
        .and_then(|s| s.steps.last())
        .expect("steps");
    assert_eq!(step.kind, "Listen");
    assert_eq!(words(&step.what), "Left · this phone");
    assert_eq!(words(&step.lines[0].parts), "playing · packet-timed");
    assert!(v.tools.is_empty());
    assert_eq!(
        v.sections.len(),
        1,
        "the one path, as the phone's mockup draws it"
    );

    let v = listening(TraceFrom::Listen { ear: Ear::Left }, false);
    assert_eq!(
        v.what,
        format!("{} 8 → {}", iso("Stage 1-8"), iso("Listen Left"))
    );
    assert_eq!(v.sub, "This phone, upstream to where the sound starts");
    let also = v.sections.last().expect("also");
    assert_eq!(also.heading, "Also from Stage 1-8 8");
}

#[cfg(feature = "phone")]
#[test]
fn only_a_listen_step_says_its_ear() {
    for ear in [Ear::Left, Ear::Right] {
        let v = listening(TraceFrom::Listen { ear }, true);
        let steps = &v.sections.last().expect("a section").steps;
        assert_eq!(steps.last().expect("steps").ear, Some(ear));
        assert!(steps
            .iter()
            .all(|s| s.ear.is_some() == (s.kind == "Listen")));
        let json = serde_json::to_value(steps).expect("json");
        assert_eq!(
            json.as_array().and_then(|a| a.last()).expect("a step")["ear"],
            serde_json::to_value(ear).expect("json")
        );
        assert!(json[0].get("ear").is_none(), "absent where there is none");
    }
}

#[cfg(feature = "phone")]
#[test]
fn a_send_that_the_phone_listens_to_shows_it_among_its_ends() {
    let ds = mockup_engines();
    let v = listening(
        TraceFrom::Send {
            name: "Stage 1-8".into(),
            destination: dest_of(&ds, "s"),
            channel: 8,
        },
        false,
    );
    assert!(v.sub.ends_with("downstream: 2 receives"), "{}", v.sub);
    assert_eq!(v.sections[1].heading, "1 · This phone");
    assert_eq!(v.sections[1].steps[0].kind, "Listen");
}

#[test]
fn a_send_that_is_the_problem_has_its_clock_on_a_line_of_its_own() {
    // The mockups' Console mix turned off: Amp rack's receive of it is after the problem.
    let (_, mut ds) = mockup_system();
    for st in &mut ds
        .iter_mut()
        .find(|d| d.id == "c")
        .expect("Console")
        .send_states
    {
        st.fine = 0;
    }
    let v = view_of(&ds, amp_out1());
    let send = v
        .sections
        .iter()
        .flat_map(|s| &s.steps)
        .find(|s| s.kind == "Send")
        .expect("the send");
    let lines: Vec<String> = send.lines.iter().map(|l| words(&l.parts)).collect();
    assert_eq!(lines[0], "turned off");
    assert!(send.lines[0].problem);
    assert!(lines[1].starts_with("clock "), "{lines:?}");
    assert!(!send.lines[1].problem);
    // A send that is well keeps its clock on its state's line.
    let (m, ds) = mockup_system();
    let ok = trace_view(&m, &ds, &amp_out1(), &TraceViewOptions::default());
    let send = &ok.sections[0].steps[1];
    assert_eq!(send.lines.len(), 2);
    assert_eq!(words(&send.lines[0].parts), "sending · clock Follower");
    assert_eq!(words(&send.lines[1].parts), "level not measured");
}

/// A playing receive's lost and late are the last read's; not read yet, a dash each (as the
/// tree says them), never "0".
#[test]
fn a_playing_receive_says_its_counts_or_a_dash_before_they_are_read() {
    use crate::view::status::{CounterEntry, CounterRead};
    let laptop = |ds: &[Device], m: &crate::view::matrix::Matrix| {
        let v = trace_view(
            m,
            ds,
            &TraceFrom::Receive {
                device: "l".into(),
                output: 1,
            },
            &TraceViewOptions::default(),
        );
        let step = v
            .sections
            .iter()
            .flat_map(|s| &s.steps)
            .find(|s| words(&s.what).starts_with("Laptop · Console mix"))
            .cloned()
            .expect("the Laptop's receive");
        words(&step.lines[0].parts)
    };
    let (m, mut ds) = mockup_system();
    assert_eq!(laptop(&ds, &m), "playing · — lost · — late");
    let e = |lost, late| CounterEntry {
        id: 3,
        lost,
        late,
        gaps: 0,
        resyncs: 0,
    };
    let l = ds.iter().position(|d| d.id == "l").unwrap();
    ds[l].counter_reads = vec![
        CounterRead {
            at_ms: 0,
            entries: vec![e(0, 0)],
        },
        CounterRead {
            at_ms: 2_000,
            entries: vec![e(3, 2)],
        },
    ];
    assert_eq!(laptop(&ds, &m), "playing · 3 lost · 2 late");
    ds[l].counter_reads[1].entries = vec![e(0, 0)];
    assert_eq!(laptop(&ds, &m), "playing · 0 lost · 0 late");
}

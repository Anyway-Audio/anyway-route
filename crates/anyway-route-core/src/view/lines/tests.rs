// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

use anyway_control_face::wire::{
    DanteCarrierEntry, DanteChannelEntry, DanteLinesEntry, DanteReceiverEntry, DeviceInfoEntry,
    FoundDeviceEntry,
};

use super::*;
use crate::view::fixtures::*;
use crate::view::lock::{crossing, labels, tap, Mode, Tap, Target};
use crate::view::matrix::{matrix, row_key, Matrix, MatrixOptions};
use crate::view::take::Take;
use crate::view::trace::{trace, Mark, TraceFrom};

const BOOTH: [u8; 16] = [5; 16];
const AT: &str = "239.69.21.1:5004";

fn dante_id(n: u8) -> [u8; 16] {
    let mut id = [0; 16];
    id[..8].copy_from_slice(&[2, 0, 0, 0xff, 0xfe, 0, 0, n]);
    id
}

fn line(number: u16, receiver: &str) -> DanteLineEntry {
    let silent = DanteChannelEntry {
        state: dante_source::NONE,
        ..DanteChannelEntry::default()
    };
    DanteLineEntry {
        uid: [number as u8; 16],
        number,
        name: format!("Anyway Out {number}"),
        group: format!("239.69.12.{number}"),
        port: 5004,
        channels: vec![silent.clone(), silent],
        receiver: DanteReceiverEntry {
            device_id: dante_id(number as u8),
            name: receiver.into(),
            model: String::new(),
        },
        receiver_state: dante_receiver::HERE,
        state: dante_line::SENDING,
        ..DanteLineEntry::default()
    }
}

fn source(channel: u16) -> DanteSourceEntry {
    DanteSourceEntry {
        stream: "Stage box : 1".into(),
        origin: "192.0.2.21".into(),
        session: 21,
        channel,
    }
}

/// "Booth", which hears "Stage box : 1" and carries lines to "Stage left amp" and "Lobby".
fn booth() -> Device {
    let mut d = seeing(engine("booth:1", "Booth"), "Stage box : 1", "192.0.2.21");
    d.info = Some(DeviceInfoEntry {
        aid: BOOTH,
        ..DeviceInfoEntry::default()
    });
    d.streams_seen[0].destination = AT.into();
    d.streams_seen[0].session_id = 21;
    // The lines themselves are announced too.
    let own = seen("Anyway Out 1", "239.69.12.1:5004", 2, "192.0.2.10");
    d.streams_seen.push(own);
    d.dante = Some(DanteLinesEntry {
        delay_ms: 5,
        chain: vec![DanteCarrierEntry {
            device_id: BOOTH,
            name: "Booth".into(),
            state: dante_carrier::SENDS,
        }],
        max_lines: 16,
        lines: vec![line(1, "Stage left amp"), line(2, "Lobby")],
        ..DanteLinesEntry::default()
    });
    d
}

fn drawn(d: &Device) -> Matrix {
    let o = MatrixOptions {
        by_location: true,
        split_kind: true,
        home: Some(d.id.clone()),
        #[cfg(feature = "phone")]
        listen: None,
    };
    matrix(std::slice::from_ref(d), &o)
}

/// What an engine makes of the calls.
fn apply(d: &mut Device, calls: &[Call]) {
    for c in calls {
        let Call::DanteRoute {
            uid,
            channel,
            source,
        } = c
        else {
            panic!("{c:?}");
        };
        let lines = &mut d.dante.as_mut().unwrap().lines;
        let line = lines.iter_mut().find(|l| l.uid == *uid).unwrap();
        let c = &mut line.channels[usize::from(*channel) - 1];
        c.source = source.clone();
        c.state = match source.channel {
            0 => dante_source::NONE,
            _ => dante_source::SENT,
        };
    }
}

fn row(ch: u16) -> String {
    row_key("Stage box : 1", AT, ch)
}

fn col(number: u16, ch: u16) -> String {
    col_key("booth:1", output_of(number, ch).unwrap())
}

#[test]
fn the_lines_are_receive_devices_in_a_section_of_their_own_after_all_others() {
    let d = booth();
    let m = drawn(&d);
    let last = m.receives.last().unwrap();
    assert_eq!((last.key.as_str(), last.name.as_str()), ("lines", "Dante"));
    let names: Vec<&str> = last.devices.iter().map(|d| d.name.as_str()).collect();
    assert_eq!(names, ["Stage left amp", "Lobby"]);
    let block = &last.devices[0].blocks[0];
    assert_eq!(
        (block.name.as_str(), block.kind),
        ("To do", BlockKind::Line),
        "the device's own name is over it, and that it is to be set up"
    );
    assert_eq!(block.words, "In Dante Controller: Anyway Out 1");
    let labels: Vec<&str> = block.channels.iter().map(|c| c.label.as_str()).collect();
    assert_eq!(labels, ["Stage left amp 1", "Stage left amp 2"]);
    let shorts: Vec<&str> = block.channels.iter().map(|c| c.short.as_str()).collect();
    assert_eq!(shorts, ["1", "2"]);
    // The engine's own outputs are as they were, and a line is no source.
    assert_eq!(m.receives[0].devices[0].blocks.len(), 1);
    let sends = m
        .sends
        .iter()
        .flat_map(|l| &l.devices)
        .flat_map(|d| &d.groups);
    let sends: Vec<&str> = sends.map(|g| g.name.as_str()).collect();
    assert_eq!(sends, ["Stage box : 1"]);
    // On the computer that carries them, and on no other that knows them.
    let mut other = d.clone();
    other.info.as_mut().unwrap().aid = [6; 16];
    assert_eq!(drawn(&other).receives.len(), 1);
    let mut old = d;
    old.dante = None;
    assert_eq!(drawn(&old).receives.len(), 1);
}

/// A computer's own sends are shaded on its own outputs, not on the Dante devices it sends to: those
/// are other devices.
#[test]
fn a_computers_own_send_is_not_its_own_on_a_dante_device() {
    let mut d = with_ports(booth(), vec![out(1), inp(1)]);
    d.endpoints = Some(vec![send(1, "Playback", &[1])]);
    d.send_states = vec![send_state(1, 1, "Playback", "239.0.0.9:5004")];
    let m = drawn(&d);
    let ds = [d];
    let row = row_key("Playback", "239.0.0.9:5004", 1);
    let at = |col: &str| crossing(&m, &ds, Mode::Locked, &row, col).unwrap().own;
    assert!(at(&col_key("booth:1", 1)));
    assert!(!at(&col(1, 1)));
    let drawn = labels(
        &m,
        &ds,
        std::slice::from_ref(&row),
        &[col_key("booth:1", 1), col(1, 1)],
    );
    let own: Vec<bool> = drawn[0].iter().flatten().map(|x| x.1).collect();
    assert_eq!(own, [true, false]);
}

/// Whatever the engine says, a Dante receiver never "plays".
#[test]
fn no_state_of_a_line_is_ever_drawn_as_playing() {
    let mut d = booth();
    d.dante.as_mut().unwrap().lines[0].channels[0].source = source(1);
    for line_state in 0..=6 {
        for state in 0..=7 {
            for text in ["", "Stage box : 1: no packets"] {
                let line = &mut d.dante.as_mut().unwrap().lines[0];
                line.state = line_state;
                line.channels[0].state = state;
                line.channels[0].text = text.into();
                let m = drawn(&d);
                let s = m.route(&row(1), &col(1, 1)).unwrap();
                assert_ne!(s.kind, StatusKind::Playing);
                assert!(!s.words.to_lowercase().contains("playing"));
                // Of a copy that stands by nobody hears anything.
                let heard = line_state != dante_line::NOT_OUR_TURN;
                let fault = heard && (state > 2 || state == 2 && !text.is_empty());
                assert_eq!(s.kind.is_problem(), fault, "{line_state} {state} {text}");
                if fault {
                    assert_eq!(s.reason, text);
                }
            }
        }
    }
}

#[test]
fn a_press_in_direct_routes_a_channel_and_again_takes_it_off() {
    let mut d = booth();
    let press = |d: &Device, r: &str, c: &str| {
        let t = Target::Cell {
            row: r.into(),
            col: c.into(),
        };
        match tap(&drawn(d), std::slice::from_ref(d), Mode::Direct, &t) {
            Tap::Plan { plan, .. } => plan,
            other => panic!("{other:?}"),
        }
    };
    let calls = press(&d, &row(2), &col(1, 1)).unwrap();
    let want = Call::DanteRoute {
        uid: [1; 16],
        channel: 1,
        source: source(2),
    };
    assert_eq!(calls, [want]);
    apply(&mut d, &calls);
    let m = drawn(&d);
    let s = m.route(&row(2), &col(1, 1)).unwrap();
    assert_eq!((s.kind, s.words.as_str()), (StatusKind::Unknown, "Sent"));
    assert!(s
        .reason
        .contains("whether Stage left amp plays it is not reported"));
    // Another source in its place is one call; off is one, too.
    let calls = press(&d, &row(1), &col(1, 1)).unwrap();
    assert_eq!(calls.len(), 1);
    let calls = press(&d, &row(2), &col(1, 1)).unwrap();
    apply(&mut d, &calls);
    assert!(drawn(&d).route(&row(2), &col(1, 1)).is_none());
}

/// Edits of lines and of a sound device wait for one TAKE.
#[test]
fn a_take_carries_out_what_is_planned_for_lines_beside_the_rest() {
    let mut d = booth();
    let mut t = Take::default();
    assert!(!t.press("Locked", 1_000, 1_000, true));
    let m = drawn(&d);
    let ds = std::slice::from_ref(&d);
    let said = t.edit(&m, ds, &row(1), &col(1, 2));
    assert!(said.ends_with("→ Stage left amp 2"), "{said}");
    t.edit(&m, ds, &row(2), &col(2, 1));
    t.edit(&m, ds, &row(2), &col_key("booth:1", 1));
    assert_eq!(t.word(), "Take 3");
    t.check(&m, ds, 3_000, true);
    assert!(t.press("Take 3", 5_000, 5_000, true));
    assert_eq!(t.devices(""), ["booth:1"]);
    let calls = t.plan(ds, "booth:1").unwrap();
    let (lines, rest): (Vec<Call>, Vec<Call>) = calls
        .into_iter()
        .partition(|c| matches!(c, Call::DanteRoute { .. }));
    assert_eq!((lines.len(), rest.len()), (2, 1));
    assert!(matches!(rest[0], Call::Add { .. }));
    apply(&mut d, &lines);
    assert!(drawn(&d).route(&row(1), &col(1, 2)).is_some());
    assert!(drawn(&d).route(&row(2), &col(2, 1)).is_some());
}

/// Planned, and somebody else routed the channel since: the edit is not carried out.
#[test]
fn an_edit_of_a_line_that_was_changed_since_is_left_out() {
    let mut d = booth();
    let mut t = Take::default();
    t.press("Locked", 1_000, 1_000, true);
    t.edit(&drawn(&d), std::slice::from_ref(&d), &row(1), &col(1, 1));
    let line = &mut d.dante.as_mut().unwrap().lines[0];
    line.channels[0].source = source(2);
    line.channels[0].state = dante_source::SENT;
    t.check(&drawn(&d), std::slice::from_ref(&d), 3_000, true);
    assert_eq!(t.count(), 0);
}

/// The line is removed and another one gets its number, for another receiver: what waits is for the line
/// it was planned on, before TAKE, in the engine's turn, and after a reload. It never comes back.
#[test]
fn an_edit_never_goes_to_another_line_of_its_number() {
    let anew = |d: &mut Device| {
        let l = d.dante.as_mut().unwrap();
        l.lines[1] = DanteLineEntry {
            uid: [0x99; 16],
            ..line(2, "Truck")
        };
    };
    let planned = |d: &Device| {
        let mut t = Take::default();
        t.press("Locked", 1_000, 1_000, true);
        let said = t.edit(&drawn(d), std::slice::from_ref(d), &row(1), &col(2, 1));
        assert!(said.ends_with("→ Lobby 1"), "{said}");
        t
    };
    // Seen before TAKE; the line gone for a while between.
    let mut d = booth();
    let mut t = planned(&d);
    let gone = d.dante.as_mut().unwrap().lines.pop().unwrap();
    t.check(&drawn(&d), std::slice::from_ref(&d), 3_000, true);
    t.check(&drawn(&d), std::slice::from_ref(&d), 20_000, true);
    assert_eq!(t.count(), 0);
    d.dante.as_mut().unwrap().lines.push(gone);
    anew(&mut d);
    for now in [21_000, 40_000] {
        t.check(&drawn(&d), std::slice::from_ref(&d), now, true);
        assert_eq!(t.count(), 0, "{}", t.word());
    }
    // Replaced between two looks, and after a reload.
    for reload in [false, true] {
        let mut d = booth();
        let mut t = planned(&d);
        if reload {
            t = Take::restored(&t.saved(), "");
        }
        anew(&mut d);
        t.check(&drawn(&d), std::slice::from_ref(&d), 3_000, true);
        assert_eq!(t.count(), 0, "reload: {reload}");
        let bad = t.state(&drawn(&d), 9_000, true).bad;
        assert!(bad.contains("Lobby 1 was removed"), "{bad}");
    }
    // Between the press and the engine's turn.
    let mut d = booth();
    let mut t = planned(&d);
    t.check(&drawn(&d), std::slice::from_ref(&d), 3_000, true);
    assert!(t.press("Take 1", 5_000, 5_000, true));
    anew(&mut d);
    assert_eq!(t.plan(std::slice::from_ref(&d), "booth:1").unwrap(), []);
}

#[test]
fn a_source_that_the_engine_does_not_hear_is_refused_and_one_that_is_gone_is_drawn() {
    let mut d = booth();
    d.dante.as_mut().unwrap().lines[0].channels[0].source = source(1);
    d.dante.as_mut().unwrap().lines[0].channels[0].state = dante_source::SILENT;
    d.streams_seen.remove(0);
    let m = drawn(&d);
    let gone = row_key("Stage box : 1", "", 1);
    assert_eq!(
        m.route(&gone, &col(1, 1)).unwrap().kind,
        StatusKind::NoSound
    );
    let of = Of {
        name: "Stage box : 1".into(),
        channel: 1,
        ..Of::default()
    };
    let why = call(&d, output_of(2, 1).unwrap(), Some(&of)).unwrap_err();
    assert_eq!(why, "Booth does not hear Stage box : 1 on the network");
    // What it has already is given again, as it is known.
    assert_eq!(call(&d, output_of(1, 1).unwrap(), Some(&of)), Ok(None));
}

#[test]
fn a_trace_ends_at_the_receiver_and_says_that_it_is_not_reported() {
    let mut d = booth();
    d.dante.as_mut().unwrap().lines[0].channels[0].source = source(1);
    d.dante.as_mut().unwrap().lines[0].channels[0].state = dante_source::SENT;
    let from = TraceFrom::Receive {
        device: d.id.clone(),
        output: output_of(1, 1).unwrap(),
    };
    let t = trace(&drawn(&d), std::slice::from_ref(&d), &from);
    let steps = &t.lines[0];
    let last = steps.last().unwrap();
    assert_eq!(last.device_name, "Stage left amp");
    assert_eq!(last.words, "what it plays is not reported");
    assert_eq!(last.mark, Mark::Unknown);
    let on = &steps[steps.len() - 2];
    assert_eq!(
        (on.label.as_str(), on.words.as_str()),
        ("sent on Anyway Out 1", "Sent")
    );
    // In the tree by the Dante device's name: "1" would read as an output of the computer.
    let t = crate::view::tree::tree(&drawn(&d), &[d], &Default::default());
    let mut runs = t.locations.iter().flat_map(|l| &l.roots);
    let run = &runs.find(|r| !r.branches.is_empty()).unwrap().branches[0].runs[0];
    assert_eq!(
        (run.kind.as_str(), &run.labels[0][..]),
        ("Dante", "Stage left amp 1")
    );
}

/// The panel's first line, as a person reads it: a fault with a "!" before it.
fn said(d: &Device, n: usize) -> Vec<String> {
    let p = panel(std::slice::from_ref(d), "booth:1");
    let says = p.rows[n].says.iter();
    says.map(|x| [if x.bad { "!" } else { "" }, &x.text].concat())
        .collect()
}

fn first(d: &mut Device) -> &mut DanteLineEntry {
    &mut d.dante.as_mut().unwrap().lines[0]
}

fn put(d: &mut Device, channel: usize, from: u16, state: u8, text: &str) {
    let c = &mut first(d).channels[channel - 1];
    c.source = source(from);
    c.state = state;
    c.text = text.into();
}

/// Three parts, one after the other: what the computer does, what a person does once, and what from then
/// on.
#[test]
fn a_device_just_added_says_who_does_what() {
    let d = booth();
    let p = panel(std::slice::from_ref(&d), "booth:1");
    assert_eq!(p.engine, "booth:1");
    assert_eq!(
        p.keep_on,
        "The matrix sends to Dante through Booth: keep it on."
    );
    let r = &p.rows[0];
    assert_eq!((r.receiver.as_str(), r.done), ("Stage left amp", false));
    assert_eq!(r.address, "239.69.12.1");
    assert_eq!(
        (r.computer.as_str(), r.sends.text.as_str(), r.sent),
        ("Booth", "Sends it a stream named Anyway Out 1", true)
    );
    let steps = |n: usize| -> Vec<String> {
        let mut d = d.clone();
        let line = first(&mut d);
        line.channels.resize(n, line.channels[0].clone());
        let r = panel(std::slice::from_ref(&d), "booth:1").rows.remove(0);
        r.steps.chunks(4).map(|s| s.join(" | ")).collect()
    };
    assert_eq!(
        steps(2),
        [
            "Device View, AES67 Config | AES67 Mode | Enabled | (restart if asked)",
            "Same tab | RTP Multicast Address Prefix | 239.69 | ",
            "Routing | Stage left amp, channels 1 and 2 | subscribe to the same channels of Anyway Out 1 | ",
        ]
    );
    assert!(steps(1)[2]
        .contains(" | Stage left amp, channel 1 | subscribe to channel 1 of Anyway Out 1"));
    assert!(steps(8)[2].contains(" | Stage left amp, channels 1 to 8 | "));
}

/// Done is a person's word alone; and nothing that is said then goes past what the computer sends.
#[test]
fn a_device_that_is_set_up_says_only_what_is_sent_to_it() {
    let mut d = booth();
    let row = |d: &Device| panel(std::slice::from_ref(d), "booth:1").rows.remove(0);
    let tag = |d: &Device| {
        let m = drawn(d);
        m.receives.last().unwrap().devices[0].blocks[0].name.clone()
    };
    assert!(!row(&d).done);
    first(&mut d).flags = SET_UP;
    assert_eq!((row(&d).done, tag(&d).as_str()), (true, ""));
    assert_eq!(row(&d).tag, "Done");
    assert_eq!(
        said(&d, 0),
        ["Booth sends it silence: nothing is chosen yet"]
    );
    assert_eq!(row(&d).hint, "Choose its sound in the matrix.");
    // In use, and nobody said so: not asked for, and not said to be done.
    first(&mut d).flags = 0;
    put(&mut d, 1, 1, dante_source::SENT, "");
    assert_eq!((row(&d).done, tag(&d).as_str()), (true, ""));
    assert_eq!((row(&d).tag, row(&d).routed), ("", true));
    // Just added, or its receiver replaced: to do whatever is routed to it.
    first(&mut d).flags = TO_DO;
    assert_eq!((row(&d).done, row(&d).tag), (false, "To do"));
    assert_eq!(tag(&d), "To do");
    // In use before, and nothing is routed to it now.
    first(&mut d).flags = IN_USE;
    first(&mut d).channels[0].source = DanteSourceEntry::default();
    assert_eq!((row(&d).done, row(&d).tag), (true, ""));
    first(&mut d).flags = 0;
    put(&mut d, 1, 1, dante_source::SENT, "");
    assert_eq!(said(&d, 0), ["Booth sends it Stage box : 1 1, —"]);
    put(&mut d, 2, 2, dante_source::SENT, "");
    assert_eq!(said(&d, 0), ["Booth sends it Stage box : 1 1, 2"]);
    assert_eq!(
        row(&d).hint,
        "Change it in the matrix, not in Dante Controller. No sound?"
    );
    first(&mut d).channels[1].source.stream = "Playback".into();
    assert_eq!(said(&d, 0), ["Booth sends it Stage box : 1 1, Playback 2"]);
    // Sent, and with a remark: said beside it.
    put(&mut d, 2, 2, dante_source::SENT, "Stage box : 1: late");
    assert_eq!(
        said(&d, 0),
        ["Booth sends it Stage box : 1 1, 2", "!Stage box : 1: late"]
    );
    put(&mut d, 2, 2, dante_source::UNKNOWN, "");
    assert_eq!(said(&d, 0), ["Starting"]);
}

/// The computer passes on what another device makes: that one is named, where all comes from it.
#[test]
fn what_another_device_makes_is_said_to_come_from_it() {
    let mut d = booth();
    put(&mut d, 1, 1, dante_source::SENT, "");
    put(&mut d, 2, 2, dante_source::SENT, "");
    let sends = vec![send(9, "Stage box : 1", &[1])];
    let desk = with(engine("192.0.2.21:80", "Desk"), sends.clone());
    let does = |all: &[Device]| panel(all, "booth:1").rows[0].says[0].text.clone();
    assert_eq!(
        does(&[d.clone(), desk.clone()]),
        "Booth sends it Stage box : 1 1, 2 from Desk"
    );
    // One of two, of which the other is not known.
    first(&mut d).channels[1].source.stream = "Playback".into();
    let two = "Booth sends it Stage box : 1 1, Playback 2";
    assert_eq!(does(&[d.clone(), desk]), two);
    // Its own.
    first(&mut d).channels[1].source.stream = "Stage box : 1".into();
    let own = with(d, sends);
    assert_eq!(does(&[own]), "Booth sends it Stage box : 1 1, 2");
}

/// A fault says what to start or to look at, and where, and that the settings in Dante Controller stay.
#[test]
fn a_source_that_is_gone_says_what_to_do() {
    let mut d = booth();
    let tag = |d: &Device| {
        let m = drawn(d);
        let b = m.receives.last().unwrap().devices[0].blocks[0].clone();
        (b.name, b.gone)
    };
    let none = "Stage box : 1 is not announced on the network, and nothing comes from it";
    put(&mut d, 1, 1, dante_source::SILENT, none);
    put(&mut d, 2, 2, dante_source::SILENT, none);
    // Announced, and silent all the same: the engine's own reason.
    assert_eq!(
        said(&d, 0),
        [
            "!Booth sends it silence",
            none,
            "Nothing to do in Dante Controller."
        ]
    );
    assert_eq!(tag(&d), ("Silent".to_string(), true));
    d.streams_seen.remove(0);
    let gone = said(&d, 0);
    assert_eq!(
        gone,
        [
            "!Booth sends it silence: Stage box : 1 does not arrive",
            "Check the device that sends it, and its network, or choose another sound in the matrix.",
            "Nothing to do in Dante Controller."
        ]
    );
    // The one device that has a send of that name.
    let mut desk = with(
        engine("192.0.2.21:80", "Desk"),
        vec![send(9, "Stage box : 1", &[1])],
    );
    let does = |all: &[Device]| panel(all, "booth:1").rows[0].says[1].text.clone();
    // It is on, or not read yet, or the page does not reach that device: nothing to start.
    let check = "Check Desk and its network, or choose another sound in the matrix.";
    assert_eq!(does(&[d.clone(), desk.clone()]), check);
    desk.send_states = vec![send_state(9, 3, "Stage box : 1", AT)];
    assert_eq!(does(&[d.clone(), desk.clone()]), check);
    desk.send_states[0].fine = 0;
    assert_eq!(
        does(&[d.clone(), desk.clone()]),
        "Stage box : 1 is off. Start it on Desk, or choose another sound in the matrix."
    );
    desk.reachable = false;
    assert_eq!(does(&[d.clone(), desk.clone()]), check);
    desk.reachable = true;
    let mut twin = desk.clone();
    twin.id = "twin:1".into();
    assert_eq!(
        does(&[d.clone(), desk.clone(), twin]),
        gone[1],
        "which of two is not known"
    );
    // Another device than the one the route was made from has a send of that name.
    desk.id = "192.0.2.22:80".into();
    assert_eq!(does(&[d.clone(), desk]), gone[1]);
    let p = panel(std::slice::from_ref(&d), "booth:1");
    assert_eq!(p.rows[0].hint, "", "the steps are not what is wrong");
    // One channel of two.
    put(&mut d, 1, 1, dante_source::SENT, "");
    assert_eq!(
        said(&d, 0)[0],
        "!Booth sends it silence on channel 2: Stage box : 1 does not arrive"
    );
    assert_eq!(tag(&d), (String::new(), false));
    put(&mut d, 2, 2, dante_source::OTHER_CLOCK, "Different clocks");
    assert_eq!(
        said(&d, 0)[..2],
        ["!Booth sends it silence on channel 2", "Different clocks"]
    );
    first(&mut d).state = dante_line::NO_CLOCK;
    assert_eq!(
        said(&d, 0),
        ["!Booth sends it silence: it has no PTP clock"]
    );
}

/// The device whose sound it is has lost power: its stream stands for some five minutes more, as announced,
/// and what to look at is said all the while, by the name that the page still has.
#[test]
fn a_source_whose_device_went_a_moment_ago_says_which_one_to_check() {
    let mut d = booth();
    let none = "Stage box : 1: no audio arrives";
    put(&mut d, 1, 1, dante_source::SILENT, none);
    put(&mut d, 2, 2, dante_source::SILENT, none);
    let mut desk = with(
        engine("192.0.2.21:80", "Desk"),
        vec![send(9, "Stage box : 1", &[1])],
    );
    desk.send_states = vec![send_state(9, 1, "Stage box : 1", AT)];
    let does = |all: &[Device]| -> Vec<String> {
        let p = panel(all, "booth:1");
        p.rows[0].says.iter().map(|x| x.text.clone()).collect()
    };
    // It is there, and sends: the engine's own reason.
    assert_eq!(does(&[d.clone(), desk.clone()])[1], none);
    desk.reachable = false;
    assert_eq!(
        does(&[d, desk])[..2],
        [
            "Booth sends it silence: Stage box : 1 does not arrive",
            "Check Desk and its network, or choose another sound in the matrix."
        ]
    );
}

#[test]
fn a_dante_device_that_is_gone_or_replaced_is_said() {
    let mut d = booth();
    first(&mut d).receiver_state = dante_receiver::GONE;
    let gone = "Stage left amp is not found on the network.";
    assert_eq!(said(&d, 0)[1], gone);
    first(&mut d).receiver_state = dante_receiver::OTHER_UNIT;
    first(&mut d).heard = dante_id(9);
    assert_eq!(said(&d, 0)[1], "!Another device is called Stage left amp now. If it is the replacement, it needs the steps too.");
    let r = &panel(std::slice::from_ref(&d), "booth:1").rows[0];
    assert_eq!(r.accept, "020000fffe0000090000000000000000");
    assert_ne!(r.hint, "");
}

#[test]
fn the_devices_found_that_nothing_is_sent_to_can_be_added() {
    let mut d = booth();
    d.devices_found = [("Stage left amp", 1), ("Stage right amp", 3), ("Lobby", 2)]
        .map(|(name, n)| FoundDeviceEntry {
            name: name.into(),
            address: format!("192.0.2.{n}"),
            aid: dante_id(n),
            caps: 1 << caps::DANTE_FOUND,
            ..FoundDeviceEntry::default()
        })
        .to_vec();
    let of = |d: &Device| panel(std::slice::from_ref(d), "booth:1");
    let p = of(&d);
    assert_eq!(p.why_not, "");
    let free: Vec<&str> = p.receivers.iter().map(|r| r.name.as_str()).collect();
    assert_eq!(free, ["Stage right amp"]);
    assert_eq!((p.channels.len(), p.channels[0].as_str()), (8, "1 channel"));
    assert_eq!(p.channels[7], "8 channels");
    // Why none can be added.
    for (does, want) in [
        (
            (|d| d.reachable = false) as fn(&mut Device),
            "Booth is not reachable",
        ),
        (
            |d| d.dante.as_mut().unwrap().max_lines = 2,
            "All 2 places are in use",
        ),
        (
            |d| d.dante.as_mut().unwrap().wait = 12,
            "Checking the network, up to 35 s",
        ),
        (|d| d.devices_found.clear(), "No other Dante device found"),
    ] {
        let mut d = d.clone();
        does(&mut d);
        assert_eq!(of(&d).why_not, want);
    }
}

/// The delay is a setting of the computer that sends, and of no other.
#[test]
fn the_delay_is_on_the_page_of_the_computer_that_sends() {
    let d = booth();
    let its = delay(&d).unwrap();
    assert_eq!(
        (its.label, its.now, its.choices),
        ("Delay to Dante", 5, [5, 10])
    );
    assert_eq!(delay(&rack(BOOTH, dante_carrier::SENDS)), None);
    let mut none = d;
    none.dante.as_mut().unwrap().lines.clear();
    assert_eq!(delay(&none), None);
}

/// The engine is gone: nothing it said is said as if it were so.
#[test]
fn the_panel_of_an_engine_that_is_gone_says_so_in_every_row() {
    let mut d = booth();
    d.reachable = false;
    let why = "Booth is not reachable: what it sends is not known";
    let p = panel(std::slice::from_ref(&d), "booth:1");
    for (n, r) in p.rows.iter().enumerate() {
        assert_eq!(said(&d, n), [["!", why].concat()]);
        assert_eq!(
            (r.sends.text.as_str(), r.sent, r.reachable),
            (why, false, false)
        );
    }
}

/// Another device than the one chosen: the source as the channel has it, once for both channels.
#[test]
fn a_source_that_may_be_another_device_is_given_again_as_it_is() {
    let mut d = booth();
    let line = &mut d.dante.as_mut().unwrap().lines[0];
    for (n, state) in [
        (0, dante_source::ANOTHER),
        (1, dante_source::MAY_BE_ANOTHER),
    ] {
        line.channels[n].source = source(n as u16 + 1);
        line.channels[n].state = state;
        line.channels[n].text = "another device".into();
    }
    let p = panel(std::slice::from_ref(&d), "booth:1");
    let want = Right {
        channel: 1,
        stream: "Stage box : 1".into(),
        origin: "192.0.2.21".into(),
        session: "21".into(),
        from: 1,
    };
    assert_eq!(p.rows[0].right, [want]);
    assert!(p.rows[0].says[0].bad && p.rows[1].right.is_empty());
    let s = drawn(&d).route(&row(2), &col(1, 2)).unwrap().clone();
    assert_eq!(s.kind, StatusKind::Dropouts);
}

/// Another computer's lines are announced, and the page does not reach it: none is offered here.
#[test]
fn no_line_is_offered_beside_another_computers() {
    let mut d = booth();
    d.dante = Some(DanteLinesEntry {
        max_lines: 16,
        ..DanteLinesEntry::default()
    });
    d.devices_found = vec![FoundDeviceEntry {
        name: "Amp".into(),
        aid: dante_id(3),
        caps: 1 << caps::DANTE_FOUND,
        ..FoundDeviceEntry::default()
    }];
    let p = panel(std::slice::from_ref(&d), "booth:1");
    assert_eq!(
        p.why_not,
        "192.0.2.10 already sends to Dante devices (Anyway Out 1): add it there. If that computer is gone for good, wait five minutes."
    );
    d.streams_seen.pop();
    let p = panel(std::slice::from_ref(&d), "booth:1");
    assert_eq!((p.why_not.as_str(), p.keep_on.as_str()), ("", ""));
}

/// "Rack", which has a copy of the lines by which `carrier` carries them.
fn rack(carrier: [u8; 16], state: u8) -> Device {
    let mut d = booth();
    (d.id, d.name) = ("rack:1".into(), "Rack".into());
    d.info.as_mut().unwrap().aid = [6; 16];
    let l = d.dante.as_mut().unwrap();
    l.system = [1; 16];
    l.chain[0].device_id = carrier;
    l.chain[0].state = state;
    l.text = match carrier == [6; 16] {
        true => String::new(),
        false => "Booth sends to the Dante devices".into(),
    };
    d
}

/// The way back when the computer that carries the lines is gone, and only what exists: nothing while it
/// sends and the page does not reach it; one that sends the same lines is told to stop where it is reached.
#[test]
fn the_lines_can_be_carried_here_when_their_computer_is_gone() {
    let of = |all: &[Device]| panel(all, "rack:1");
    let p = of(&[rack(BOOTH, dante_carrier::NOT_HERE)]);
    assert_eq!(
        (p.carry.engine.as_str(), p.carry.press.as_str()),
        ("rack:1", "Send from this computer")
    );
    assert_eq!(p.carry.device_id, "06".repeat(16));
    assert!(p.carry.stop.is_empty() && p.note.is_empty());
    let p = of(&[rack(BOOTH, dante_carrier::SENDS)]);
    assert_eq!(p.carry, Carry::default());
    // Its own computer is here: nothing to bring back.
    let mut b = booth();
    b.dante.as_mut().unwrap().system = [1; 16];
    let p = of(&[rack(BOOTH, dante_carrier::SENDS), b.clone()]);
    assert_eq!(
        (p.engine.as_str(), &p.carry),
        ("booth:1", &Carry::default())
    );
    // The one before came back, and sends them as well.
    let p = of(&[b.clone(), rack([6; 16], dante_carrier::READY)]);
    assert_eq!((p.engine.as_str(), p.rows.len()), ("rack:1", 2));
    assert_eq!(p.carry.engine, "rack:1");
    assert_eq!(
        p.carry.question,
        "Rack goes on sending to the Dante devices. No longer sends to them: Booth."
    );
    assert_eq!(p.carry.stop, ["booth:1"]);
    assert_eq!(
        p.note,
        "Booth and Rack both send to these devices, and only one computer should"
    );
    // Two computers with lines of their own: all are listed, each asked of its own engine.
    b.dante.as_mut().unwrap().system = [2; 16];
    let p = of(&[b, rack([6; 16], dante_carrier::SENDS)]);
    assert_eq!(p.carry, Carry::default());
    let engines: Vec<&str> = p.rows.iter().map(|r| r.engine.as_str()).collect();
    assert_eq!(engines, ["rack:1", "rack:1", "booth:1", "booth:1"]);
    assert!(p.note.contains("each send to Dante devices"), "{}", p.note);
}

/// "Booth" and "Rack" of one system, each carrying the lines by its own copy.
fn both() -> (Device, Device) {
    let (mut b, r) = (booth(), rack([6; 16], dante_carrier::SENDS));
    b.dante.as_mut().unwrap().system = [1; 16];
    (b, r)
}

fn stands_by(d: &mut Device) {
    let l = d.dante.as_mut().unwrap();
    l.chain[0].state = dante_carrier::READY;
    for line in &mut l.lines {
        line.state = dante_line::NOT_OUR_TURN;
        line.text = "192.0.2.6 sends it".into();
    }
}

/// The computer that carried the lines is back and stands by; its copy has the routes of before, and
/// lacks a line made since. It was offered to carry them again, with "nothing changes". Only the one
/// that sends them now is.
#[test]
fn a_computer_that_comes_back_is_not_offered_its_old_copy() {
    for home in ["booth:1", "rack:1"] {
        let (mut b, mut r) = both();
        stands_by(&mut b);
        let two = &mut b.dante.as_mut().unwrap().lines;
        two.pop();
        two[0].channels[0].source = source(1);
        two.push(DanteLineEntry {
            state: dante_line::NOT_OUR_TURN,
            ..line(7, "Truck")
        });
        r.dante.as_mut().unwrap().lines[0].channels[0].source = source(2);
        let p = panel(&[b.clone(), r.clone()], home);
        assert_eq!((p.engine.as_str(), p.rows.len()), ("rack:1", 2), "{home}");
        assert_eq!(p.carry.engine, "rack:1", "{home}");
        assert_eq!(p.carry.stop, ["booth:1"], "{home}");
        assert_eq!(p.carry.question, "Rack goes on sending to the Dante devices. No longer sends to them: Booth. Booth has this otherwise, and it is not sent: Anyway Out 1 channel 1: Stage box : 1 1, not Stage box : 1 2; Anyway Out 7 (Truck).");
        assert!(
            p.note
                .starts_with("Booth has these devices too, and stands by"),
            "{}",
            p.note
        );
        // Neither sends: which of the two copies is the one meant, nobody knows.
        stands_by(&mut r);
        let p = panel(&[b, r], home);
        assert_eq!(p.carry, Carry::default(), "{home}");
        assert!(!p.note.is_empty());
    }
}

/// The computer that carried the lines is back and stands by: the matrix has one column for each Dante
/// device, the one of the computer that sends, whichever of them the page is of. Two of one name could not
/// be told apart, and a press in the other changed nothing that is heard.
#[test]
fn a_device_that_two_computers_have_is_one_column() {
    let names = |all: &[Device]| -> Vec<(String, String)> {
        let o = MatrixOptions {
            by_location: true,
            split_kind: true,
            home: Some(all[0].id.clone()),
            ..Default::default()
        };
        let m = matrix(all, &o);
        let its = m.receives.iter().filter(|l| l.key == SECTION_KEY);
        let its = its.flat_map(|l| &l.devices);
        its.map(|d| {
            (
                d.name.clone(),
                d.key.split('\u{1}').next().unwrap().to_string(),
            )
        })
        .collect()
    };
    let one = |id: &str| {
        [("Stage left amp", id), ("Lobby", id)].map(|(n, id)| (n.to_string(), id.to_string()))
    };
    let (mut b, r) = both();
    stands_by(&mut b);
    b.dante.as_mut().unwrap().lines[0].channels[0].source = source(1);
    for all in [[b.clone(), r.clone()], [r.clone(), b.clone()]] {
        assert_eq!(names(&all), one("rack:1"));
        // Nor is a route of the other's drawn, which nobody hears.
        let o = MatrixOptions {
            home: Some("booth:1".into()),
            ..MatrixOptions::default()
        };
        assert!(matrix(&all, &o).routes.is_empty());
    }
    // It has one that the sender has not: nobody sends that.
    let mut more = b.clone();
    let l = &mut more.dante.as_mut().unwrap().lines;
    l.push(DanteLineEntry {
        state: dante_line::NOT_OUR_TURN,
        ..line(7, "Truck")
    });
    assert_eq!(names(&[more, r.clone()]), one("rack:1"));
    // The page still has the last word of the one that is off, which said that it sends.
    let (mut off, _) = both();
    off.reachable = false;
    assert_eq!(names(&[r.clone(), off.clone()]), one("rack:1"));
    // The page does not reach the one that sends: that one's all the same, as only it can be changed.
    let mut far = r.clone();
    far.reachable = false;
    assert_eq!(names(&[b.clone(), far]), one("rack:1"));
    // Two that both send are a fault, and both are there; so are those of two systems.
    let (b2, _) = both();
    assert_eq!(names(&[b2, r.clone()]).len(), 4);
    b.dante.as_mut().unwrap().system = [2; 16];
    assert_eq!(names(&[b, r]).len(), 4);
}

/// The one that sends is not on the page at all: what this one has is never said to be sent. (A press
/// there would change only its copy: the page refuses it, page.mjs.)
#[test]
fn a_copy_that_stands_by_is_never_said_to_be_sent() {
    let (mut b, _) = both();
    stands_by(&mut b);
    for state in [dante_source::UNKNOWN, dante_source::SENT] {
        let line = first(&mut b);
        line.channels[0].source = source(1);
        line.channels[0].state = state;
        let st = drawn(&b).routes[&row(1)][&col(1, 1)].clone();
        assert_eq!(
            (st.kind, st.words.as_str(), st.reason.as_str()),
            (
                StatusKind::Unknown,
                "Not sent from here",
                "Another computer sends to it"
            )
        );
    }
}

/// Removed on the computer that sends, while another one had a copy and was off: that is said, and nobody is
/// told to switch on a computer that is on; nor is the device offered to be sent again.
#[test]
fn a_device_removed_where_it_was_sent_from_is_a_left_over_copy() {
    let (mut b, mut r) = both();
    // Booth has given them up to Rack, and keeps a copy.
    let l = b.dante.as_mut().unwrap();
    l.chain = r.dante.as_ref().unwrap().chain.clone();
    l.chain[0].state = dante_carrier::NOT_HERE;
    for line in &mut l.lines {
        line.state = dante_line::NOT_OUR_TURN;
        line.text =
            "Rack sends to the Dante devices, and nothing is heard from it: switch it on".into();
    }
    r.dante.as_mut().unwrap().lines.clear();
    for home in ["booth:1", "rack:1"] {
        let p = panel(&[b.clone(), r.clone()], home);
        assert_eq!((p.engine.as_str(), p.rows.len()), ("booth:1", 2), "{home}");
        let row = &p.rows[0];
        assert_eq!(row.says.len(), 1);
        assert_eq!(
            (row.says[0].text.as_str(), row.says[0].bad),
            (
                "Removed on Rack. Booth has a copy yet: remove that too.",
                false
            )
        );
        assert_eq!(p.carry, Carry::default(), "{home}");
        assert_eq!(
            row.remove_ask,
            "Remove Stage left amp from the copy on Booth? What is sent stays as it is."
        );
    }
    // Rack is not reached: nothing is known of what it has.
    r.reachable = false;
    let p = panel(&[b, r], "booth:1");
    assert!(p.rows[0].says[0].text.contains("switch it on"));
    assert_eq!(p.carry.engine, "booth:1");
}

/// The page was open when the computer that carried the lines died: its last answer stood in the way,
/// and the button that the alert names was not there.
#[test]
fn a_page_that_was_open_offers_the_way_back() {
    let (mut b, _) = both();
    let mut r = rack(BOOTH, dante_carrier::NOT_HERE);
    r.dante.as_mut().unwrap().lines[0].channels[0].source = source(1);
    let l = b.dante.as_mut().unwrap();
    l.lines[0].channels[0].source = source(2);
    l.lines.push(line(3, "Truck"));
    b.reachable = false;
    let p = panel(&[b.clone(), r.clone()], "rack:1");
    assert_eq!((p.engine.as_str(), p.rows.len()), ("rack:1", 2));
    assert_eq!((p.carry.engine.as_str(), p.note.as_str()), ("rack:1", ""));
    assert!(p.carry.stop.is_empty());
    assert_eq!(p.carry.question, "Rack sends to the Dante devices from now on. Nothing changes in Dante Controller. It sends what its copy has, and nothing that was changed since: Anyway Out 1 (Stage left amp): Stage box : 1 1, nothing; Anyway Out 2 (Lobby): nothing, nothing. Booth had this otherwise, and it is not sent: Anyway Out 1 channel 1: Stage box : 1 2, not Stage box : 1 1; Anyway Out 3 (Truck). When Booth is back, press the button here again, so that it stops.");
    // Heard all the same: only the page does not reach it.
    let r = rack(BOOTH, dante_carrier::SENDS);
    let p = panel(&[b.clone(), r], "rack:1");
    assert_eq!(
        (p.engine.as_str(), &p.carry),
        ("booth:1", &Carry::default())
    );
    // No copy here.
    let mut r = rack(BOOTH, dante_carrier::NOT_HERE);
    r.dante.as_mut().unwrap().lines.clear();
    let p = panel(&[b, r], "rack:1");
    assert_eq!(
        (p.engine.as_str(), &p.carry),
        ("booth:1", &Carry::default())
    );
}

/// A file that names two computers sends nothing, and its alert names the button.
#[test]
fn a_file_that_names_two_computers_has_the_button() {
    let mut r = rack([6; 16], dante_carrier::READY);
    let l = r.dante.as_mut().unwrap();
    l.chain.push(DanteCarrierEntry {
        device_id: BOOTH,
        name: "Booth".into(),
        state: dante_carrier::NOT_HERE,
    });
    let p = panel(&[r], "rack:1");
    assert_eq!(p.carry.engine, "rack:1");
}

/// Before the first line the panel is the one of the engine the page is of; with none that does lines
/// there is no panel.
#[test]
fn the_panel_is_of_the_engine_that_carries_the_lines_or_would() {
    let none = Panel::default();
    let mut old = booth();
    old.dante = None;
    assert_eq!(panel(&[old.clone()], "booth:1"), none);
    let mut b = booth();
    b.dante = Some(DanteLinesEntry::default());
    let mut a = b.clone();
    a.id = "rack:1".into();
    assert_eq!(panel(&[b.clone(), a.clone()], "rack:1").engine, "rack:1");
    a.info.as_mut().unwrap().aid = [6; 16];
    let carries = booth();
    assert_eq!(panel(&[a, carries], "rack:1").engine, "booth:1");
}

/// The Dante devices are listed in the panel, where sound can be sent to them: not again among those that
/// send nothing, unless there is no panel.
#[test]
fn a_device_of_the_panel_is_not_among_those_that_send_nothing() {
    let mut d = booth();
    d.devices_found = [("Stage left amp", 1), ("Stage right amp", 3)]
        .map(|(name, n)| FoundDeviceEntry {
            name: name.into(),
            address: format!("192.0.2.{}", 30 + n),
            aid: dante_id(n),
            caps: 1 << caps::DANTE_FOUND,
            ..FoundDeviceEntry::default()
        })
        .to_vec();
    let silent = |d: &Device| -> Vec<String> {
        let m = drawn(d);
        let of = m.sends.iter().filter(|l| l.name == "Not sending");
        of.flat_map(|l| &l.devices)
            .map(|d| d.name.clone())
            .collect()
    };
    assert_eq!(silent(&d), [""; 0]);
    d.dante = None;
    assert_eq!(silent(&d), ["Stage left amp", "Stage right amp"]);
}

fn dante_found(name: &str, n: u8) -> FoundDeviceEntry {
    FoundDeviceEntry {
        name: name.into(),
        address: format!("192.0.2.{}", 30 + n),
        aid: dante_id(n),
        caps: 1 << caps::DANTE_FOUND,
        ..FoundDeviceEntry::default()
    }
}

/// Two computers on two cables: each Dante device that any of them finds is on the page, in the panel or
/// in the matrix; also while the computer that sends is gone.
#[test]
fn a_dante_device_that_another_computer_finds_is_on_the_page() {
    let mut b = booth();
    b.devices_found = vec![
        dante_found("Stage left amp", 1),
        dante_found("Stage right amp", 3),
    ];
    let mut hall = engine("hall:1", "Hall");
    let mut no_id = dante_found("Old box", 5);
    no_id.aid = [0; 16];
    hall.devices_found = vec![
        dante_found("Stage right amp", 3),
        dante_found("Far amp", 4),
        no_id,
    ];
    let mut none = hall.clone();
    none.dante = Some(DanteLinesEntry::default());
    for hall in [hall, none] {
        for reachable in [true, false] {
            b.reachable = reachable;
            let all = [b.clone(), hall.clone()];
            let p = panel(&all, "booth:1");
            assert_eq!(p.engine, "booth:1");
            let free: Vec<&str> = p.receivers.iter().map(|r| r.name.as_str()).collect();
            assert_eq!(free, ["Far amp", "Old box", "Stage right amp"]);
            let can: Vec<bool> = p.receivers.iter().map(|r| r.can).collect();
            assert_eq!(can, [false, false, true]);
            assert_eq!(
                p.receivers[0].remark,
                "Hall finds it on the network, Booth does not"
            );
            assert_eq!(p.receivers[2].remark, "not added");
        }
    }
}

// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

use anyway_control_face::numbers::caps;
use anyway_control_face::wire::{DeviceInfoEntry, FoundDeviceEntry};

use super::*;
use crate::view::fixtures::*;
use crate::view::lock::{crossing, labels, tap, Mode, Tap, Target};
use crate::view::matrix::{matrix, row_key, Matrix, MatrixOptions};
use crate::view::take::Take;
use crate::view::trace::{trace, Mark, TraceFrom};

const PI: [u8; 16] = [5; 16];
const RACK: [u8; 16] = [6; 16];
const HOME: &str = "booth:1";
const AT: &str = "239.69.21.1:5004";

fn block(number: u16, name: &str, size: usize) -> DanteBlockEntry {
    let silent = DanteBlockChannelEntry {
        state: dante_source::NONE,
        ..DanteBlockChannelEntry::default()
    };
    DanteBlockEntry {
        uid: [number as u8; 16],
        number,
        name: name.into(),
        group: format!("239.69.12.{number}"),
        port: 5004,
        channels: vec![silent; size],
        delay_ms: 5,
        home: PI,
        sender: PI,
        state: dante_line::SENDING,
        ..DanteBlockEntry::default()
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

fn node(device_id: [u8; 16], name: &str) -> DanteEngineEntry {
    DanteEngineEntry {
        device_id,
        name: name.into(),
        kind: dante_engine_kind::NODE,
        state: dante_carrier::READY,
        max_blocks: 16,
        max_channels: 128,
        ..DanteEngineEntry::default()
    }
}

fn conductor(device_id: [u8; 16], name: &str) -> DanteEngineEntry {
    DanteEngineEntry {
        kind: dante_engine_kind::CONDUCTOR,
        ..node(device_id, name)
    }
}

/// "Booth", which hears "Stage box : 1", is the home of "Stage amps" (its first channel "Amp L") and
/// "Lobby", and sends both.
fn booth() -> Device {
    let mut d = seeing(engine(HOME, "Booth"), "Stage box : 1", "192.0.2.21");
    d.info = Some(DeviceInfoEntry {
        aid: PI,
        ..DeviceInfoEntry::default()
    });
    d.streams_seen[0].destination = AT.into();
    d.streams_seen[0].session_id = 21;
    // The blocks themselves are announced too.
    let own = seen("Stage amps", "239.69.12.1:5004", 2, "192.0.2.10");
    d.streams_seen.push(own);
    let mut amps = block(1, "Stage amps", 2);
    amps.channels[0].label = "Amp L".into();
    d.dante = Some(DanteBlocksEntry {
        system: [1; 16],
        chain: vec![DanteEngineEntry {
            state: dante_carrier::SENDS,
            sends: 2,
            ..node(PI, "Booth")
        }],
        blocks: vec![amps, block(2, "Lobby", 2)],
        ..DanteBlocksEntry::default()
    });
    d
}

fn blocks(d: &mut Device) -> &mut Vec<DanteBlockEntry> {
    &mut d.dante.as_mut().unwrap().blocks
}

fn first(d: &mut Device) -> &mut DanteBlockEntry {
    &mut blocks(d)[0]
}

fn put(d: &mut Device, channel: usize, from: u16, state: u8, text: &str) {
    let c = &mut first(d).channels[channel - 1];
    c.source = source(from);
    c.state = state;
    c.text = text.into();
}

/// Nobody sends the block, and `why` says so.
fn silence(b: &mut DanteBlockEntry, why: &str) {
    (b.state, b.sender, b.text) = (dante_line::UNKNOWN, [0; 16], why.into());
}

/// "Rack", a conductor of the same chain, that stands by for all blocks of `d`; and `d` with it.
fn pair(mut d: Device) -> (Device, Device) {
    let l = d.dante.as_mut().unwrap();
    l.chain.push(conductor(RACK, "Rack PC"));
    let mut rack = d.clone();
    (rack.id, rack.name) = ("rack:1".into(), "Rack PC".into());
    rack.info.as_mut().unwrap().aid = RACK;
    for b in blocks(&mut rack) {
        b.state = dante_line::NOT_OUR_TURN;
    }
    (d, rack)
}

fn drawn_all(ds: &[Device], home: &str) -> Matrix {
    let o = MatrixOptions {
        by_location: true,
        split_kind: true,
        home: Some(home.into()),
        #[cfg(feature = "phone")]
        listen: None,
    };
    matrix(ds, &o)
}

fn drawn(d: &Device) -> Matrix {
    drawn_all(std::slice::from_ref(d), &d.id)
}

fn out_of(d: &Device) -> DanteOut {
    dante_out(std::slice::from_ref(d), HOME)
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
        let b = blocks(d).iter_mut().find(|l| l.uid == *uid).unwrap();
        let c = &mut b.channels[usize::from(*channel) - 1];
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
    col_key(HOME, output_of(number, ch).unwrap())
}

#[test]
fn a_block_is_one_receive_column_group_named_by_its_block_with_its_labels() {
    let mut d = booth();
    blocks(&mut d)[1] = block(2, "Lobby", 8);
    let m = drawn(&d);
    let last = m.receives.last().unwrap();
    assert_eq!(
        (last.key.as_str(), last.name.as_str()),
        ("dante-out", "Dante out")
    );
    let names: Vec<&str> = last.devices.iter().map(|d| d.name.as_str()).collect();
    assert_eq!(names, ["Stage amps", "Lobby"]);
    let heads: Vec<&ColBlock> = last.devices.iter().flat_map(|d| &d.blocks).collect();
    let said: Vec<(&str, BlockKind)> = heads.iter().map(|b| (b.name.as_str(), b.kind)).collect();
    let kind = BlockKind::DanteOut;
    assert_eq!(said, [("DANTE · 2 ch", kind), ("DANTE · 8 ch", kind)]);
    let of = |f: fn(&ColChannel) -> &String| -> Vec<&str> {
        heads[0].channels.iter().map(|c| f(c).as_str()).collect()
    };
    assert_eq!(of(|c| &c.label), ["Amp L", "2"]);
    assert_eq!(of(|c| &c.short), ["1", "2"]);
    // The engine's own outputs are as they were, and a block is no source.
    assert_eq!(m.receives[0].devices[0].blocks.len(), 1);
    let sends = m.sends.iter().flat_map(|l| &l.devices);
    let sends: Vec<&str> = sends
        .flat_map(|d| &d.groups)
        .map(|g| g.name.as_str())
        .collect();
    assert_eq!(sends, ["Stage box : 1"]);
    d.dante = None;
    assert_eq!(drawn(&d).receives.len(), 1);
}

#[test]
fn blocks_come_in_priority_order_in_the_matrix_and_the_list() {
    let mut d = booth();
    blocks(&mut d).reverse();
    let m = drawn(&d);
    let last = m.receives.last().unwrap();
    let names: Vec<&str> = last.devices.iter().map(|d| d.name.as_str()).collect();
    assert_eq!(names, ["Lobby", "Stage amps"]);
    let o = out_of(&d);
    let rows: Vec<(u16, &str, &str, &str)> = o
        .list
        .iter()
        .map(|r| (r.place, &*r.name, &*r.size, &*r.sent_by))
        .collect();
    assert_eq!(
        rows,
        [
            (1, "Lobby", "2 ch", "Booth"),
            (2, "Stage amps", "2 ch", "Booth")
        ]
    );
    assert_eq!(o.hint, "Top blocks are kept first when engines go offline.");
}

/// The column touched last says the block's name with the channel's.
#[test]
fn a_blocks_column_is_named_by_the_block_and_its_channel() {
    let d = booth();
    let b = &known(&d)[0];
    let col = col_key(&d.id, output_of(b.number, 1).unwrap());
    let (what, rest) = crate::view::take::column_words(&drawn(&d), &col).unwrap();
    assert_eq!(what, [&b.name, " · ", &label(b, 1)].concat());
    assert_eq!(rest, " · Dante out");
}

/// Two engines have every block, each its copy: one group of columns, of the engine of the page.
#[test]
fn a_block_that_two_engines_have_is_drawn_once() {
    let (d, rack) = pair(booth());
    let mut ds = [d, rack];
    let of = |ds: &[Device], home: &str| -> Vec<String> {
        let m = drawn_all(ds, home);
        let last = m.receives.iter().find(|r| r.key == SECTION_KEY).unwrap();
        let keys = last.devices.iter().map(|d| &d.blocks[0].channels[0].target);
        let of = |t: &ColTarget| match t {
            ColTarget::Output { device, .. } => device.clone(),
            #[cfg(feature = "phone")]
            _ => unreachable!(),
        };
        keys.map(of).collect()
    };
    assert_eq!(of(&ds, HOME), [HOME, HOME]);
    assert_eq!(of(&ds, "rack:1"), ["rack:1", "rack:1"]);
    // Lost, its last word gives way to that of one that answers.
    ds[0].reachable = false;
    assert_eq!(of(&ds, HOME), ["rack:1", "rack:1"]);
    ds[1].reachable = false;
    assert_eq!(of(&ds, HOME), [HOME, HOME]);
}

/// The sound of a block is what the engine that sends it says of it, on whichever engine's page.
#[test]
fn a_route_is_drawn_as_the_engine_that_sends_the_block_says() {
    let mut d = booth();
    put(&mut d, 1, 1, dante_source::SENT, "");
    let (mut d, mut rack) = pair(d);
    let of = |ds: &[Device]| {
        let m = drawn_all(ds, "rack:1");
        let col = col_key("rack:1", output_of(1, 1).unwrap());
        let s = m.route(&row(1), &col).unwrap().clone();
        (s.kind, s.words, s.reason)
    };
    let not = "whether the receiver plays it is not reported".to_string();
    let sent = |why: String| (StatusKind::Unknown, "Sent".to_string(), why);
    // The one that stands by receives nothing itself.
    put(
        &mut rack,
        1,
        1,
        dante_source::SILENT,
        "Stage box : 1: no packets",
    );
    assert_eq!(of(&[d.clone(), rack.clone()]), sent(not.clone()));
    // The page does not reach the one that sends.
    let why = ["Booth sends it; ", &not].concat();
    assert_eq!(of(&[rack.clone()]), sent(why));
    put(&mut d, 1, 1, dante_source::SILENT, "no packets");
    let silent = (StatusKind::NoSound, "Silent".into(), "no packets".into());
    assert_eq!(of(&[d, rack.clone()]), silent);
    // Nobody sends it.
    silence(first(&mut rack), "Stage amps is silent: Booth is offline");
    let (kind, _, why) = of(&[rack]);
    assert_eq!(kind, StatusKind::NoSound);
    assert_eq!(why, "Stage amps is silent: Booth is offline");
}

/// Whatever the engine says, a Dante receiver never "plays".
#[test]
fn no_state_of_a_block_is_ever_drawn_as_playing() {
    let mut d = booth();
    first(&mut d).channels[0].source = source(1);
    for block_state in 0..=6 {
        for state in 0..=7 {
            for text in ["", "Stage box : 1: no packets"] {
                let b = first(&mut d);
                b.state = block_state;
                b.channels[0].state = state;
                b.channels[0].text = text.into();
                let m = drawn(&d);
                let s = m.route(&row(1), &col(1, 1)).unwrap();
                assert_ne!(s.kind, StatusKind::Playing);
                assert!(!s.words.to_lowercase().contains("playing"));
                // What an engine that only names the sender has of it is not heard.
                let heard = block_state == dante_line::SENDING;
                let fault =
                    state > 2 || state > 1 && !text.is_empty() || state == 0 && !text.is_empty();
                if heard {
                    assert_eq!(s.kind.is_problem(), fault, "{state} {text}");
                    assert!(!fault || s.reason == text);
                } else {
                    assert!(!s.kind.is_problem(), "Booth sends it, by its own word");
                }
            }
        }
    }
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
        .contains("whether the receiver plays it is not reported"));
    // Another source in its place is one call; off is one, too.
    let calls = press(&d, &row(1), &col(1, 1)).unwrap();
    assert_eq!(calls.len(), 1);
    let calls = press(&d, &row(2), &col(1, 1)).unwrap();
    apply(&mut d, &calls);
    assert!(drawn(&d).route(&row(2), &col(1, 1)).is_none());
}

/// Edits of blocks and of a sound device wait for one TAKE.
#[test]
fn a_take_carries_out_what_is_planned_for_blocks_beside_the_rest() {
    let mut d = booth();
    let mut t = Take::default();
    assert!(!t.press("Locked", 1_000, 1_000, true));
    let m = drawn(&d);
    let ds = std::slice::from_ref(&d);
    let said = t.edit(&m, ds, &row(1), &col(1, 2));
    assert!(said.ends_with("→ Stage amps 2"), "{said}");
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
fn an_edit_of_a_block_that_was_changed_since_is_left_out() {
    let mut d = booth();
    let mut t = Take::default();
    t.press("Locked", 1_000, 1_000, true);
    t.edit(&drawn(&d), std::slice::from_ref(&d), &row(1), &col(1, 1));
    let line = first(&mut d);
    line.channels[0].source = source(2);
    line.channels[0].state = dante_source::SENT;
    t.check(&drawn(&d), std::slice::from_ref(&d), 3_000, true);
    assert_eq!(t.count(), 0);
}

/// The block is removed and another one gets its number, by another person: what waits is for the block
/// it was planned on, before TAKE, in the engine's turn, and after a reload. It never comes back.
#[test]
fn an_edit_never_goes_to_another_block_of_its_number() {
    let anew = |d: &mut Device| {
        blocks(d)[1] = DanteBlockEntry {
            uid: [0x99; 16],
            ..block(2, "Truck", 2)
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
    let gone = blocks(&mut d).pop().unwrap();
    t.check(&drawn(&d), std::slice::from_ref(&d), 3_000, true);
    t.check(&drawn(&d), std::slice::from_ref(&d), 20_000, true);
    assert_eq!(t.count(), 0);
    blocks(&mut d).push(gone);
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
    first(&mut d).channels[0].source = source(1);
    first(&mut d).channels[0].state = dante_source::SILENT;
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
fn the_trace_ends_at_the_block_not_reported() {
    let mut d = booth();
    first(&mut d).channels[0].source = source(1);
    first(&mut d).channels[0].state = dante_source::SENT;
    let from = TraceFrom::Receive {
        device: d.id.clone(),
        output: output_of(1, 1).unwrap(),
    };
    let t = trace(&drawn(&d), std::slice::from_ref(&d), &from);
    let steps = &t.lines[0];
    let last = steps.last().unwrap();
    assert_eq!(
        (last.device_name.as_str(), last.label.as_str()),
        ("Stage amps", "Amp L")
    );
    assert_eq!(last.words, "not reported");
    assert_eq!(last.mark, Mark::Unknown);
    let on = &steps[steps.len() - 2];
    assert_eq!(
        (on.label.as_str(), on.words.as_str()),
        ("sent on Stage amps", "Sent")
    );
    // In the tree by the block's name: a label alone would read as an output of the engine.
    let t = crate::view::tree::tree(&drawn(&d), &[d], &Default::default());
    let mut runs = t.locations.iter().flat_map(|l| &l.roots);
    let run = &runs.find(|r| !r.branches.is_empty()).unwrap().branches[0].runs[0];
    assert_eq!(
        (run.kind.as_str(), &run.labels[0][..]),
        ("Dante", "Stage amps Amp L")
    );
}

#[test]
fn when_room_runs_out_the_bottom_rows_are_the_red_ones() {
    let mut d = booth();
    let why = "Lobby is silent: Pi 1 is offline, and the engines left have no room for it";
    silence(&mut blocks(&mut d)[1], why);
    let o = out_of(&d);
    let said: Vec<(bool, &str)> = o.list.iter().map(|r| (r.bad, &*r.state)).collect();
    assert_eq!(
        said,
        [
            (false, "Sent, silent: nothing is routed to it yet"),
            (true, why)
        ]
    );
    assert_eq!(o.list[1].sent_by, "home Booth");
    let m = drawn(&d);
    let last = &m.receives.last().unwrap().devices;
    assert_eq!(
        (last[0].blocks[0].gone, last[1].blocks[0].gone),
        (false, true)
    );
    assert_eq!(last[1].blocks[0].words, why);
}

#[test]
fn a_blocks_state_names_the_channel_that_is_silent() {
    let mut d = booth();
    let said = |d: &Device| {
        let r = out_of(d).list.remove(0);
        (r.state, r.bad)
    };
    put(&mut d, 1, 1, dante_source::SENT, "");
    assert_eq!(said(&d), ("Sent".into(), false));
    put(&mut d, 2, 2, dante_source::MAY_BE_ANOTHER, "may be another");
    assert_eq!(said(&d), ("Channel 2: may be another".into(), true));
    put(&mut d, 1, 1, dante_source::SILENT, "no packets");
    assert_eq!(
        said(&d),
        ("Channel Amp L is silent: no packets".into(), true)
    );
    first(&mut d).state = dante_line::NO_CLOCK;
    first(&mut d).sender = [0; 16];
    assert_eq!(said(&d), ("Booth has no PTP clock".into(), true));
    d.reachable = false;
    let gone = "Booth is not reachable: what is sent is not known";
    assert_eq!(said(&d), (gone.into(), true));
}

#[test]
fn the_limits_line_counts_blocks_and_channels_of_this_engine() {
    let mut d = booth();
    blocks(&mut d)[0] = block(1, "Stage amps", 8);
    blocks(&mut d).push(DanteBlockEntry {
        home: RACK,
        ..block(3, "Truck", 8)
    });
    let (d, _) = pair(d);
    let o = out_of(&d);
    assert_eq!(o.limits, "Dante out: 2 of 16 blocks, 10 of 128 ch");
    assert_eq!(o.chain[1].limits, "Dante out: 1 of 16 blocks, 8 of 128 ch");
}

#[test]
fn the_add_form_offers_only_block_sizes_and_engines_with_room() {
    let (mut d, _) = pair(booth());
    let homes = |a: &AddForm| -> Vec<String> { a.homes.iter().map(|h| h.name.clone()).collect() };
    let a = out_of(&d).add;
    assert_eq!((a.why_not.as_str(), &a.sizes[..]), ("", &[1, 2, 4, 8][..]));
    assert_eq!(homes(&a), ["Booth", "Rack PC"]);
    assert_eq!(a.home, hex(&PI), "the engine of the page");
    let l = d.dante.as_mut().unwrap();
    // Full; then the node with the most free places, before a conductor.
    l.chain[0].max_blocks = 2;
    l.chain.push(DanteEngineEntry {
        max_blocks: 4,
        max_channels: 4,
        ..node([7; 16], "Pi 3")
    });
    let a = out_of(&d).add;
    assert_eq!(homes(&a), ["Rack PC", "Pi 3"]);
    assert_eq!(a.home, hex(&[7; 16]));
    // Not on one that is offline.
    let l = d.dante.as_mut().unwrap();
    l.chain[1].state = dante_carrier::NOT_HERE;
    let a = out_of(&d).add;
    assert_eq!(
        (homes(&a), &a.sizes[..]),
        (vec!["Pi 3".into()], &[1, 2, 4][..])
    );
    let l = d.dante.as_mut().unwrap();
    l.chain.pop();
    let full = "Every engine is full. Add a conductor, or remove a block.";
    assert_eq!(out_of(&d).add.why_not, full);
    d.dante.as_mut().unwrap().wait = 12;
    assert_eq!(out_of(&d).add.why_not, "Checking the network, up to 35 s");
    // Before the first block there is no chain: here.
    let mut d = booth();
    d.dante = Some(DanteBlocksEntry::default());
    let o = out_of(&d);
    assert_eq!(
        (homes(&o.add), o.add.why_not.as_str()),
        (vec!["Booth".into()], "")
    );
    assert_eq!(o.limits, "");
}

#[test]
fn a_block_sent_away_from_home_says_both() {
    let (mut d, _) = pair(booth());
    first(&mut d).sender = RACK;
    first(&mut d).state = dante_line::NOT_OUR_TURN;
    let o = out_of(&d);
    assert_eq!(o.list[0].sent_by, "home Booth · sent by Rack PC");
    assert_eq!((o.list[0].state.as_str(), o.list[0].bad), ("Sent", false));
    let v = block_view(std::slice::from_ref(&d), HOME, &hex(&[1; 16]));
    assert_eq!((v.home, v.sender.as_str()), (hex(&PI), "Rack PC"));
}

#[test]
fn take_over_is_offered_on_a_conductor_that_could_carry_a_block_it_does_not_send() {
    let (mut d, _) = pair(booth());
    let ask = |d: &Device| -> Vec<String> {
        let c = out_of(d).chain;
        c.into_iter().map(|c| c.take_over).collect()
    };
    let both = "Rack PC sends Stage amps and Lobby from now on, at the same addresses. Each is silent for about 500 ms.";
    assert_eq!(ask(&d), ["", both], "never on a node");
    // It has room for one, by the order.
    d.dante.as_mut().unwrap().chain[1].max_blocks = 1;
    let one =
        "Rack PC sends Stage amps from now on, at the same address. It is silent for about 500 ms.";
    assert_eq!(ask(&d)[1], one);
    for b in blocks(&mut d) {
        (b.home, b.sender) = (RACK, RACK);
    }
    assert_eq!(ask(&d)[1], "");
    blocks(&mut d)[1].sender = PI;
    assert!(
        ask(&d)[1].contains("sends Lobby from now on"),
        "its own, sent elsewhere"
    );
    d.dante.as_mut().unwrap().chain[1].state = dante_carrier::NOT_HERE;
    assert_eq!(ask(&d)[1], "");
    let row = &out_of(&d).chain[1];
    assert_eq!(
        (row.state.as_str(), row.bad, row.sends.as_str()),
        ("offline", true, "")
    );
}

#[test]
fn rebalance_is_offered_only_when_a_block_is_away_or_silent_with_room() {
    let (d, _) = pair(booth());
    let offered = |d: &Device| out_of(d).rebalance.offered;
    assert!(!offered(&d));
    let mut away = d.clone();
    first(&mut away).sender = RACK;
    first(&mut away).state = dante_line::NOT_OUR_TURN;
    let r = out_of(&away).rebalance;
    assert!(r.offered && r.question.ends_with("silent for about 500 ms."));
    // Its home is offline: it would stay where it is.
    away.dante.as_mut().unwrap().chain[0].state = dante_carrier::NOT_HERE;
    assert!(!offered(&away));
    let mut silent = d.clone();
    silence(&mut blocks(&mut silent)[1], "no room");
    assert!(offered(&silent));
    for c in &mut silent.dante.as_mut().unwrap().chain {
        c.max_blocks = 1;
    }
    silent.dante.as_mut().unwrap().chain[1].state = dante_carrier::NOT_HERE;
    assert!(!offered(&silent), "no engine has room");
}

#[test]
fn an_engine_below_class_version_7_is_told_to_update() {
    let (d, mut rack) = pair(booth());
    rack.dante = None;
    rack.unsupported = vec![MEMBER.into()];
    let words = "Rack PC runs an older version: update it for Dante out";
    let o = dante_out(&[d.clone(), rack.clone()], HOME);
    let c = &o.chain[1];
    assert_eq!((c.update.as_str(), c.take_over.as_str()), (words, ""));
    assert!(o.notes.is_empty());
    // Outside the chain too.
    let o = dante_out(&[booth(), rack.clone()], HOME);
    assert_eq!((o.notes, o.others.len()), (vec![words.to_string()], 0));
    // Its page alone has no section.
    assert_eq!(dante_out(&[rack], "rack:1"), DanteOut::default());
}

#[test]
fn an_engine_outside_the_chain_can_be_added_and_another_system_is_named() {
    let (_, mut rack) = pair(booth());
    rack.dante = Some(DanteBlocksEntry::default());
    let o = dante_out(&[booth(), rack.clone()], HOME);
    let names: Vec<&str> = o.others.iter().map(|x| x.name.as_str()).collect();
    assert_eq!((names, o.notes.len()), (vec!["Rack PC"], 0));
    rack.dante = booth().dante;
    rack.dante.as_mut().unwrap().system = [2; 16];
    let o = dante_out(&[booth(), rack], HOME);
    let words = "Rack PC has Dante output blocks of its own, apart from these";
    assert_eq!((o.others.len(), o.notes), (0, vec![words.to_string()]));
}

/// One with a copy of the blocks (its folder came from the engine that is gone, or it was taken out of
/// the chain) puts itself in from its own page: nothing else sends them.
#[test]
fn an_engine_with_a_copy_of_the_blocks_can_add_itself() {
    let mut d = booth();
    let l = d.dante.as_mut().unwrap();
    l.chain = vec![node(RACK, "Rack PC")];
    l.chain[0].state = dante_carrier::NOT_HERE;
    let o = out_of(&d);
    let names: Vec<&str> = o.others.iter().map(|x| x.name.as_str()).collect();
    assert_eq!((names, o.chain.len()), (vec!["Booth"], 1));
}

/// Opened from an engine that has no blocks, the section is that of the engine whose blocks the matrix
/// shows, and this one can be added to those that send.
#[test]
fn the_section_is_of_the_engine_whose_blocks_are_shown() {
    let (_, mut rack) = pair(booth());
    rack.dante = Some(DanteBlocksEntry::default());
    let o = dante_out(&[rack.clone(), booth()], &rack.id);
    assert_eq!((o.engine.as_str(), o.list.len()), (HOME, 2));
    assert_eq!(o.others.len(), 1);
    // Nobody has any: nothing is said of how many, and there is no chain to add to yet.
    let mut none = booth();
    none.dante = Some(DanteBlocksEntry::default());
    let o = dante_out(&[none, rack], HOME);
    assert_eq!((o.engine.as_str(), o.limits.as_str()), (HOME, ""));
    assert_eq!((o.others.len(), o.chain.len()), (0, 0));
}

/// Asked where the drop leaves a silent block above one that plays, naming what goes silent; never else.
#[test]
fn a_new_order_asks_only_where_a_silent_block_takes_the_place_of_one_that_plays() {
    let mut d = booth();
    blocks(&mut d).push(block(3, "Foyer", 2));
    silence(&mut blocks(&mut d)[2], "Foyer is silent: Pi 1 is offline");
    d.dante.as_mut().unwrap().chain[0].max_blocks = 2;
    let of = |d: &Device, order: [u8; 3]| {
        let uids: Vec<String> = order.iter().map(|n| hex(&[*n; 16])).collect();
        reorder(std::slice::from_ref(d), HOME, &uids)
    };
    let r = of(&d, [1, 3, 2]);
    assert!(r.take_over);
    assert_eq!(r.question, "Lobby goes silent so Foyer can play.");
    // On top: the lowest gives way still.
    assert_eq!(of(&d, [3, 1, 2]), r);
    // Two that play change places; nothing is changed.
    assert_eq!(of(&d, [2, 1, 3]), Reorder::default());
    assert_eq!(of(&d, [1, 2, 3]), Reorder::default());
    // A wide one needs the room of two.
    d.dante.as_mut().unwrap().chain[0].max_blocks = 16;
    d.dante.as_mut().unwrap().chain[0].max_channels = 4;
    blocks(&mut d)[2]
        .channels
        .resize(4, DanteBlockChannelEntry::default());
    let r = of(&d, [3, 1, 2]);
    assert_eq!(
        r.question,
        "Lobby and Stage amps go silent so Foyer can play."
    );
    // Below one of the two there is no room for it: the order alone.
    assert_eq!(of(&d, [1, 3, 2]), Reorder::default());
}

#[test]
fn a_block_opened_says_what_to_do_in_dante_controller() {
    let (mut d, _) = pair(booth());
    put(&mut d, 2, 2, dante_source::MAY_BE_ANOTHER, "may be another");
    let ds = [d];
    let v = block_view(&ds, HOME, &hex(&[1; 16]));
    assert_eq!((v.name.as_str(), v.size, v.delay_ms), ("Stage amps", 2, 5));
    assert_eq!(
        (v.labels, v.address.as_str()),
        (vec!["Amp L".into(), String::new()], "239.69.12.1")
    );
    assert_eq!(v.delays_ms, [5, 10]);
    let steps: Vec<String> = v.steps.chunks(4).map(|s| s.join(" | ")).collect();
    assert_eq!(
        steps,
        [
            "Device View, AES67 Config | AES67 Mode | Enabled | (restart if asked)",
            "Same tab | RTP Multicast Address Prefix | 239.69 | ",
            "Routing | Each channel of the receiver | subscribe to a channel of Stage amps | ",
            " | Amp L = Stage amps, channel 1 |  | ",
        ]
    );
    assert!(v
        .help
        .ends_with("One block takes one of 16 places on Booth, whatever its size."));
    assert_eq!(v.homes.len(), 2);
    let right = &v.right[0];
    assert_eq!(
        (right.channel, right.from, right.session.as_str()),
        (2, 2, "21")
    );
    // Removed meanwhile.
    assert_eq!(block_view(&ds, HOME, "00"), BlockView::default());
}

/// A Dante device with no AES67 stream has its row, and by it its view, which says what to turn on.
#[test]
fn a_dante_device_found_is_among_those_that_send_nothing() {
    let mut d = booth();
    d.devices_found = vec![FoundDeviceEntry {
        name: "AVIO".into(),
        address: "192.0.2.40".into(),
        aid: [9; 16],
        caps: 1 << caps::DANTE_FOUND,
        ..FoundDeviceEntry::default()
    }];
    let has = |d: &Device| {
        let m = drawn(d);
        let mut all = m.sends.iter().flat_map(|l| &l.devices);
        all.any(|x| x.name == "AVIO")
    };
    assert!(has(&d));
    d.dante = None;
    assert!(has(&d));
}

/// A small engine receives four sources: room for those of the block that comes is made too, and each that
/// goes silent for it is named.
#[test]
fn a_new_order_counts_the_sources_as_the_engine_does() {
    let mut d = booth();
    let all: Vec<DanteBlockEntry> = (1..=5)
        .map(|n| {
            let mut b = block(n, &format!("B{n}"), 2);
            let of = if n == 5 { 2 } else { 1 };
            for (k, c) in b.channels.iter_mut().take(of).enumerate() {
                c.source = source(1);
                c.source.stream = format!("Box {n}{k}");
            }
            b
        })
        .collect();
    *blocks(&mut d) = all;
    silence(&mut blocks(&mut d)[4], "no room");
    let c = &mut d.dante.as_mut().unwrap().chain[0];
    (c.max_blocks, c.max_channels) = (4, 32);
    let uids: Vec<String> = [1, 2, 5, 3, 4].iter().map(|n| hex(&[*n; 16])).collect();
    let r = reorder(&[d], HOME, &uids);
    assert_eq!(r.question, "B4 and B3 go silent so B5 can play.");
}

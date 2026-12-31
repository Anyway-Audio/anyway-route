// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

//! The page's buildView cases (`page/tests/view.test.mjs`, "the view"), with the core's names
//! and order (the engine serving the page is put first only where `home` names it), then the grouping
//! by location and by channel kind.

use super::*;
use crate::view::fixtures::*;
use crate::view::sample::{named_ports, sending};
use crate::view::status::StatusKind;
use crate::view::to_output;
#[cfg(feature = "phone")]
use crate::view::MAX_STREAM_CHANNEL;
#[cfg(feature = "phone")]
use crate::view::{
    listen_columns, sample::mockup_devices, stream_key, Ear, ListenPatch, ListenSource, StreamRow,
};
use anyway_control_face::wire::StreamSeenEntry;

fn devices_of(m: &Matrix) -> Vec<&SendDevice> {
    m.sends.iter().flat_map(|l| &l.devices).collect()
}

fn receives_of(m: &Matrix) -> Vec<&ReceiveDevice> {
    m.receives.iter().flat_map(|l| &l.devices).collect()
}

/// view.test.mjs's `routeList`: every route as (from, to, kind) in words, by `to` then `from`.
fn route_list(m: &Matrix) -> Vec<(String, String, StatusKind)> {
    let mut row = BTreeMap::new();
    for d in devices_of(m) {
        for g in &d.groups {
            for c in &g.channels {
                row.insert(c.key.clone(), format!("{} {}", g.name, c.n));
            }
        }
    }
    let mut col = BTreeMap::new();
    for d in receives_of(m) {
        for b in &d.blocks {
            for c in &b.channels {
                col.insert(c.key.clone(), format!("{} {}", d.name, c.label));
            }
        }
    }
    let mut out: Vec<_> = m
        .routes
        .iter()
        .flat_map(|(r, cs)| {
            let row = &row;
            let col = &col;
            cs.iter().map(move |(c, s)| {
                (
                    row.get(r).cloned().unwrap_or_else(|| r.clone()),
                    col.get(c).cloned().unwrap_or_else(|| c.clone()),
                    s.kind,
                )
            })
        })
        .collect();
    out.sort_by(|a, b| a.1.cmp(&b.1).then_with(|| a.0.cmp(&b.0)));
    out
}

fn flat(ds: &[Device]) -> Matrix {
    matrix(ds, &MatrixOptions::default())
}

/// "the Send rows: each engine's streams under it (its inputs are no rows), then other
/// devices' streams, then those not found"
#[test]
fn the_send_rows_are_engines_then_other_devices_then_those_not_seen() {
    let [a, b, c, amp] = network();
    let m = flat(&[c, b, amp, a]);
    let rows: Vec<(String, Vec<String>)> = devices_of(&m)
        .iter()
        .map(|d| {
            let groups = d.groups.iter().map(|g| {
                let chs: Vec<_> = g.channels.iter().map(|c| c.label.clone()).collect();
                format!("{}:{}", g.name, chs.join(","))
            });
            (d.name.clone(), groups.collect())
        })
        .collect();
    let want = |n: &str, g: &[&str]| {
        (
            n.to_string(),
            g.iter().map(|s| s.to_string()).collect::<Vec<_>>(),
        )
    };
    assert_eq!(
        rows,
        [
            // By name; no `home` is named here.
            want("Desk PC", &["Desk PC:1,2"]),
            want("Kitchen", &[]),
            want("Studio Mac", &["Studio Mac:1,2"]),
            want("192.0.2.20", &["Mono mic:1"]),
            want("Amp", &[]),
            want("Not found", &["Gone away:1"]),
        ]
    );
    let notes: Vec<_> = devices_of(&m).iter().map(|d| d.note.as_str()).collect();
    assert_eq!(notes, ["", "no sends", "", "", "no streams", ""]);
    let kinds: Vec<_> = devices_of(&m).iter().map(|d| d.kind).collect();
    use RowKind::*;
    assert_eq!(kinds, [Engine, Engine, Engine, Host, Host, None]);
    let studio = &devices_of(&m)[2].groups[0];
    // The detail is the count; the format is in the title.
    assert_eq!(studio.detail, "2 ch");
    assert!(studio.title.contains("L24 · 48 kHz"), "{}", studio.title);
    assert!(studio.title.contains("sending"), "{}", studio.title);
    assert_eq!(studio.sending, Some(true));
    let gone = &devices_of(&m)[5].groups[0];
    assert!(gone.missing);
    assert!(gone.title.contains("not found on the network"));
    assert_eq!(gone.sending, Option::None);
    assert_eq!(m.sends.len(), 1);
    assert_eq!(
        (m.sends[0].key.as_str(), m.sends[0].name.as_str()),
        ("l:", "")
    );
}

/// "the Receive columns: each engine's outputs only"
#[test]
fn the_receive_columns_are_each_engine_s_outputs() {
    let [a, b, c, amp] = network();
    let m = flat(&[c, b, amp, a]);
    let cols: Vec<_> = receives_of(&m)
        .iter()
        .map(|d| {
            let b: Vec<_> = d
                .blocks
                .iter()
                .map(|blk| {
                    let chs: Vec<_> = blk.channels.iter().map(|c| c.label.clone()).collect();
                    format!("{}:{}", blk.name, chs.join(","))
                })
                .collect();
            (d.name.clone(), b)
        })
        .collect();
    assert_eq!(
        cols,
        [
            (
                "Desk PC".to_string(),
                vec!["Out:Speakers L,Speakers R".to_string()]
            ),
            ("Kitchen".to_string(), vec!["Out:HDMI".to_string()]),
            (
                "Studio Mac".to_string(),
                vec!["Out:Speakers L,Speakers R".to_string()]
            ),
        ]
    );
    let first = &receives_of(&m)[0].blocks[0];
    assert_eq!(first.key, "ws://192.0.2.11:8080/\u{1}outputs");
    assert_eq!(first.kind, BlockKind::Outputs);
    assert_eq!(
        first.channels[0].target,
        ColTarget::Output {
            device: "ws://192.0.2.11:8080/".into(),
            index: 1
        }
    );
    assert_eq!(first.channels[0].key, col_key("ws://192.0.2.11:8080/", 1));
}

/// "a route for each channel each output plays, of its subscription's state"
#[test]
fn a_route_for_each_channel_each_output_plays() {
    let [a, b, c, _] = network();
    let m = flat(&[a, b, c]);
    let s = |x: &str| x.to_string();
    use StatusKind::*;
    assert_eq!(
        route_list(&m),
        [
            (s("Studio Mac 2"), s("Desk PC Speakers L"), Playing),
            (s("Gone away 1"), s("Desk PC Speakers R"), NoSound),
            (s("Desk PC 1"), s("Studio Mac Speakers L"), Playing),
            (s("Desk PC 2"), s("Studio Mac Speakers R"), Playing),
        ]
    );
    let row = row_key("Studio Mac", "239.69.0.10:5004", 2);
    let st = m
        .route(&row, &col_key("ws://192.0.2.11:8080/", 1))
        .expect("routed");
    assert_eq!(
        (st.words.as_str(), st.reason.as_str()),
        ("Playing", "Studio Mac")
    );
}

fn fedora_seen() -> Vec<StreamSeenEntry> {
    vec![
        seen("fedora", "239.69.0.10:5004", 2, "192.0.2.10"),
        seen("fedora", "239.69.0.11:5004", 2, "192.0.2.11"),
    ]
}

/// "of two streams of one name, the route goes to the one the subscription's description names"
#[test]
fn of_two_streams_of_one_name_the_route_goes_to_the_one_described() {
    let stored = b"anyway-route-stream 1\nname: fedora\n\nv=0\r\nc=IN IP4 239.69.0.11/32\r\nm=audio 5004 RTP/AVP 97\r\n";
    let mut e = sub(2, "fedora", stereo());
    e.adaptation_data = stored.to_vec();
    let mut a = with_ports(with(engine("ws://a/", "A"), vec![e]), vec![out(1), out(2)]);
    a.states = vec![state(2, 3, "fedora")];
    a.streams_seen = fedora_seen();
    let rows_on = |m: &Matrix| -> Vec<String> {
        m.routes
            .keys()
            .map(|k| k.split('\u{1}').nth(1).unwrap().to_string())
            .collect()
    };
    assert_eq!(
        rows_on(&flat(std::slice::from_ref(&a))),
        ["fedora\u{0}239.69.0.11:5004"; 2]
    );
    let mut b = a.clone();
    b.endpoints = Some(vec![sub(2, "fedora", stereo())]);
    let mb = flat(std::slice::from_ref(&b));
    assert_eq!(rows_on(&mb), ["fedora\u{0}239.69.0.10:5004"; 2]);
    let route = mb.routes.values().next().unwrap().values().next().unwrap();
    assert!(
        route.reason.contains("one of 2 streams named fedora"),
        "{}",
        route.reason
    );
    assert!(route.reason.contains("the page cannot tell which"));
    // While another is still heard on its outputs, the route says so, as the engine's alert does.
    let mut w = b.clone();
    let text = "Out 1 still on Desk: fedora has not come";
    w.alerts = vec![super::super::AlertEntry {
        kind: 49,
        endpoint: 2,
        text: text.into(),
        ..Default::default()
    }];
    let mw = flat(&[w]);
    let route = mw.routes.values().next().unwrap().values().next().unwrap();
    let why = route.reason.strip_suffix(text).expect(&route.reason);
    assert!(why.contains("the page cannot tell which; "), "{why}");
    let mut c = a.clone();
    c.states[0].flags = 64;
    let mc = flat(&[c]);
    let route = mc.routes.values().next().unwrap().values().next().unwrap();
    assert!(route.reason.contains("another stream carries its name"));
}

/// "a stream whose name another carries says so: an engine finds a stream by its name"
#[test]
fn a_stream_whose_name_another_carries_says_so() {
    let mut a = engine("ws://a/", "A");
    a.streams_seen = fedora_seen();
    let m = flat(&[a.clone()]);
    let groups: Vec<_> = devices_of(&m).into_iter().flat_map(|d| &d.groups).collect();
    assert_eq!(groups.len(), 2);
    for g in groups {
        assert!(g.shared);
        assert!(g.title.contains("another stream has this name"));
    }
    a.streams_seen.truncate(1);
    let one = flat(&[a]);
    assert!(
        !devices_of(&one)
            .into_iter()
            .flat_map(|d| &d.groups)
            .next()
            .unwrap()
            .shared
    );
}

/// "an engine the page has lost keeps its routes, drawn unknown, never playing, and is not ready"
#[test]
fn an_engine_lost_keeps_its_routes_drawn_unknown() {
    let [a, mut b, _, _] = network();
    b.reachable = false;
    let key = b.id.clone();
    let m = flat(&[a, b]);
    let d = receives_of(&m).into_iter().find(|d| d.key == key).unwrap();
    assert!(!d.reachable);
    assert!(!d.ready);
    let to_b: Vec<_> = route_list(&m)
        .into_iter()
        .filter(|(_, to, _)| to.starts_with("Desk PC "))
        .collect();
    assert!(!to_b.is_empty());
    assert!(to_b.iter().all(|(_, _, k)| *k == StatusKind::Unknown));
}

/// "a turned-off subscription's routes are drawn off, not playing"
#[test]
fn a_turned_off_subscription_s_routes_are_off() {
    let p = playing_on(engine("ws://a/", "A"), 2, "Stage", stereo(), 0);
    let kinds: Vec<_> = route_list(&flat(&[p])).into_iter().map(|r| r.2).collect();
    assert_eq!(kinds, [StatusKind::Off, StatusKind::Off]);
}

/// "a stream played on more channels than it is known to have shows them all"
#[test]
fn a_stream_played_on_more_channels_shows_them_all() {
    let p = with_ports(
        with(
            engine("ws://a/", "A"),
            vec![sub(2, "Far", vec![to_output(3, 1), to_output(1, 3)])],
        ),
        vec![out(1), out(2), out(3)],
    );
    let m = flat(&[p]);
    let g = &devices_of(&m)
        .into_iter()
        .find(|d| d.name == "Not found")
        .unwrap()
        .groups[0];
    let labels: Vec<_> = g.channels.iter().map(|c| c.label.as_str()).collect();
    assert_eq!(labels, ["1", "2", "3"]);
    let q = with_ports(
        with(
            engine("ws://a/", "A"),
            vec![sub(2, "Far", vec![to_output(1, 1), to_output(1, 2)])],
        ),
        vec![out(1), out(2)],
    );
    let r: Vec<_> = route_list(&flat(&[q]))
        .into_iter()
        .map(|r| (r.0, r.1))
        .collect();
    assert_eq!(
        r,
        [
            ("Far 1".to_string(), "A Out 1".to_string()),
            ("Far 1".to_string(), "A Out 2".to_string())
        ]
    );
}

/// "an engine not read yet is not ready, and has no columns yet"
#[test]
fn an_engine_not_read_yet_has_no_columns() {
    let mut p = engine("ws://a/", "A");
    p.endpoints = Option::None;
    p.ports = Option::None;
    let m = flat(&[p]);
    let r = receives_of(&m)[0];
    assert!(!r.ready);
    assert!(r.blocks.is_empty());
    // Its Send row is not said to have no sends: a dash until its ports are read.
    assert_eq!(devices_of(&m)[0].note, "—");
    assert_eq!(devices_of(&m)[0].ready, Some(false));
}

/// "a device whose model is not the engine's is no receive"
#[test]
fn a_device_that_is_no_engine_is_no_receive() {
    let m = flat(&[aes70("ws://a/", "A")]);
    assert!(receives_of(&m).is_empty());
    assert_eq!(devices_of(&m)[0].kind, RowKind::Host);
}

/// "a stream whose name holds the characters the page's keys are made with keeps its own rows
/// and routes"
#[test]
fn a_name_holding_the_key_characters_keeps_its_rows() {
    let odd = "a\u{1}b\u{3}c\u{0}d\u{202e}e";
    // The name written by hand: the writer of adaptation data writes a control character
    // as U+FFFD, and an engine refuses one, but the page reads what any device serves.
    let mut held = sub(2, "STREAM-NAME", vec![to_output(2, 1)]);
    held.adaptation_data = String::from_utf8(held.adaptation_data)
        .unwrap()
        .replace("STREAM-NAME", odd)
        .into_bytes();
    let p = with(engine("ws://a/", "A"), vec![held]);
    let m = flat(&[p]);
    let g = &devices_of(&m)
        .into_iter()
        .find(|d| d.name == "Not found")
        .unwrap()
        .groups[0];
    // In the apps shown with its control and bidi characters replaced (display_name), and still
    // its own rows and route: the subscription is matched by the name byte for byte.
    let shown = match cfg!(feature = "phone") {
        true => "a\u{fffd}b\u{fffd}c\u{fffd}d\u{fffd}e",
        false => odd,
    };
    assert_eq!(g.name, shown);
    assert_eq!(g.channels[1].name, odd);
    let r: Vec<_> = route_list(&m).into_iter().map(|r| (r.0, r.1)).collect();
    assert_eq!(r, [(format!("{shown} 2"), "A Speakers L".to_string())]);
}

/// "subscriptions that play on no output are counted on their engine"
#[test]
fn subscriptions_on_no_output_are_counted() {
    let p = with(
        engine("ws://a/", "A"),
        vec![
            sub(2, "Old", stereo()),
            sub(5, "Stray", vec![]),
            sub(6, "Stray 2", vec![]),
            sub(7, "Zone 2", vec![to_output(1, 3)]),
        ],
    );
    let m = flat(&[p]);
    assert_eq!(receives_of(&m)[0].orphans, [5, 6]);
    assert_eq!(receives_of(&m)[0].notes, ["2 subscriptions on no output"]);
    let q = with(engine("ws://a/", "A"), vec![sub(2, "Old", stereo())]);
    assert!(receives_of(&flat(&[q]))[0].orphans.is_empty());
}

/// D1: a blank name reads "(no name)", never a dash.
#[test]
fn a_blank_name_reads_no_name() {
    let mut a = engine("ws://192.0.2.11:8080/", " \u{feff}");
    a.endpoints = Some(vec![sub(4, "", stereo())]);
    let mut seen_blank = seen(" ", "239.69.0.60:5004", 2, "");
    seen_blank.host = String::new();
    a.streams_seen = vec![seen_blank];
    let m = flat(&[a]);
    // The engine's name and found name are blank: its key.
    assert_eq!(receives_of(&m)[0].name, "ws://192.0.2.11:8080/");
    let names: Vec<_> = devices_of(&m).iter().map(|d| d.name.as_str()).collect();
    assert!(!names.contains(&"—"), "{names:?}");
    assert!(devices_of(&m)
        .iter()
        .flat_map(|d| &d.groups)
        .all(|g| g.name == "(no name)"));
}

fn names_of(m: &Matrix) -> Vec<(String, Vec<String>)> {
    m.receives
        .iter()
        .map(|l| {
            (
                l.name.clone(),
                l.devices.iter().map(|d| d.name.clone()).collect(),
            )
        })
        .collect()
}

#[test]
fn by_location_groups_devices_no_location_last() {
    let ds = [
        located(engine("c", "Console"), "FOH Booth"),
        engine("l", "Laptop"),
        located(engine("s", "Stagebox A"), "Stage"),
    ];
    let m = matrix(
        &ds,
        &MatrixOptions {
            by_location: true,
            ..Default::default()
        },
    );
    assert_eq!(
        names_of(&m),
        [
            ("FOH Booth".into(), vec!["Console".into()]),
            ("Stage".into(), vec!["Stagebox A".into()]),
            ("No location".into(), vec!["Laptop".into()]),
        ]
    );
    assert!(m.by_location);
    assert_eq!(m.receives[0].key, "l:FOH Booth");
    assert_eq!(
        m.sends.iter().map(|l| l.name.as_str()).collect::<Vec<_>>(),
        ["FOH Booth", "Stage", "No location"]
    );
}

#[test]
fn without_by_location_there_is_one_unnamed_group() {
    let ds = [
        located(engine("c", "Console"), "FOH Booth"),
        engine("l", "Laptop"),
    ];
    let m = matrix(&ds, &MatrixOptions::default());
    assert_eq!(
        names_of(&m),
        [("".into(), vec!["Console".into(), "Laptop".into()])]
    );
    assert!(m.receives[0].location.is_none());
}

#[test]
fn split_kind_names_a_virtual_card_app_and_a_sound_device_jack() {
    let ds = [
        card(engine("c", "Console"), false),
        card(engine("l", "Laptop"), true),
        engine("s", "Stagebox A"),
    ];
    let m = matrix(
        &ds,
        &MatrixOptions {
            split_kind: true,
            ..Default::default()
        },
    );
    let blocks: Vec<_> = m.receives[0]
        .devices
        .iter()
        .map(|d| d.blocks[0].name.clone())
        .collect();
    assert_eq!(blocks, ["", "Apps", ""]); // Stagebox A's info not read yet
    let kinds: Vec<_> = m.receives[0]
        .devices
        .iter()
        .map(|d| d.blocks[0].kind)
        .collect();
    assert_eq!(kinds, [BlockKind::Jack, BlockKind::App, BlockKind::Outputs]);
    assert_eq!(ChannelKind::App.word(), "Apps");
    // Without it, every block is "Out".
    let m = matrix(&ds, &MatrixOptions::default());
    assert!(m.receives[0]
        .devices
        .iter()
        .all(|d| d.blocks[0].name == "Out"));
}

#[test]
fn a_host_device_takes_the_location_its_aes70_device_reports() {
    let ds = [
        seeing(engine("c", "Console"), "Stagebox A", "192.0.2.20"),
        located(aes70("192.0.2.20:65000", "Stagebox A"), "Stage"),
    ];
    let m = matrix(
        &ds,
        &MatrixOptions {
            by_location: true,
            ..Default::default()
        },
    );
    let stage = m.sends.iter().find(|l| l.name == "Stage").expect("Stage");
    assert_eq!(stage.devices[0].kind, RowKind::Host);
    assert_eq!(stage.devices[0].groups[0].name, "Stagebox A");
}

#[test]
fn a_page_peer_s_host_is_its_url_s() {
    // The page's keys are ws: URLs; the host of one is its URL's.
    let ds = [
        seeing(
            engine("ws://192.0.2.10:8080/", "Console"),
            "Stagebox A",
            "192.0.2.20",
        ),
        located(aes70("ws://192.0.2.20:8080/", "Stagebox A"), "Stage"),
    ];
    let m = matrix(
        &ds,
        &MatrixOptions {
            by_location: true,
            ..Default::default()
        },
    );
    let stage = m.sends.iter().find(|l| l.name == "Stage").expect("Stage");
    assert_eq!(stage.devices[0].key, "\u{2}host\u{1}192.0.2.20");
}

#[test]
fn keys_are_the_page_s() {
    assert_eq!(group_key("A", "239.0.0.1:5004"), "A\u{0}239.0.0.1:5004");
    assert_eq!(
        row_key("A", "239.0.0.1:5004", 2),
        "s\u{1}A\u{0}239.0.0.1:5004\u{1}2"
    );
    assert_eq!(col_key("ws://a/", 3), "o\u{1}ws://a/\u{1}3");
    assert_eq!(host_key("192.0.2.20"), "\u{2}host\u{1}192.0.2.20");
}

/// A Dante device's PTP clock identity is its device ID's first 8 bytes (its EUI-64), when the
/// last 8 are zero; any other ID is no clock (the page's `danteClockIdentity`).
#[test]
fn a_dante_device_s_clock_is_its_eui_64() {
    let mut avio = [0u8; 16];
    avio[..8].copy_from_slice(&[0x00, 0x1d, 0xc1, 0xff, 0xfe, 0x0a, 0x0b, 0x0c]);
    assert_eq!(dante_clock_identity(&avio), "00-1D-C1-FF-FE-0A-0B-0C");
    assert_eq!(dante_clock_identity(&[0; 16]), "");
    let mut other = avio;
    other[15] = 1;
    assert_eq!(dante_clock_identity(&other), "");
}

/// The page's foundDevices and normalUrl are the core's.
#[test]
fn the_devices_found_carry_a_dante_clock_and_urls_compare_normalized() {
    assert_eq!(normal_url("WS://Host:80"), "ws://host/");
    assert_eq!(normal_url("ws://192.0.2.10:8080"), "ws://192.0.2.10:8080/");
    let mut e = engine("ws://192.0.2.10:8080/", "Console");
    let mut aid = [0u8; 16];
    aid[..8].copy_from_slice(&[0x00, 0x1d, 0xc1, 0xff, 0xfe, 0x0a, 0x0b, 0x0c]);
    e.devices_found = vec![anyway_control_face::wire::FoundDeviceEntry {
        name: "AVIO".into(),
        address: "192.0.2.26".into(),
        aid,
        caps: 1 << anyway_control_face::numbers::caps::DANTE_FOUND,
        ..Default::default()
    }];
    let all = vec![e];
    let found = found_devices(&all, &all.iter().collect::<Vec<_>>());
    assert_eq!(
        found,
        [Found {
            host: "192.0.2.26".into(),
            name: "AVIO".into(),
            dante: true,
            clock: "00-1D-C1-FF-FE-0A-0B-0C".into(),
        }]
    );
}

/// The Send side's devices that are no engine are in the order of their names, not of their
/// addresses (the page's sort: order, then name).
#[test]
fn other_devices_are_listed_by_name() {
    let found = |name: &str, address: &str| anyway_control_face::wire::FoundDeviceEntry {
        name: name.into(),
        ws_url: format!("ws://{address}:65001/"),
        address: format!("{address}:65001"),
        ..Default::default()
    };
    let mut e = engine("ws://192.0.2.10:8080/", "Console");
    e.devices_found = vec![found("Zed", "192.0.2.20"), found("Alpha", "192.0.2.21")];
    let m = matrix(&[e], &MatrixOptions::default());
    let names: Vec<&str> = m.sends[0].devices.iter().map(|d| d.name.as_str()).collect();
    assert_eq!(names, ["Console", "Alpha", "Zed"]);
}

#[test]
fn a_location_groups_by_its_first_level_the_rest_is_the_place() {
    let ds = [
        located(engine("c", "Console"), "FOH Booth / Rack B"),
        located(engine("l", "Laptop"), "FOH Booth"),
    ];
    let m = matrix(
        &ds,
        &MatrixOptions {
            by_location: true,
            ..Default::default()
        },
    );
    assert_eq!(m.receives.len(), 1);
    assert_eq!(
        (m.receives[0].key.as_str(), m.receives[0].name.as_str()),
        ("l:FOH Booth", "FOH Booth")
    );
    let places: Vec<_> = m.receives[0]
        .devices
        .iter()
        .map(|d| (d.name.as_str(), d.place.as_str(), d.located.as_str()))
        .collect();
    assert_eq!(
        places,
        [
            ("Console", "Rack B", "FOH Booth / Rack B"),
            ("Laptop", "", "FOH Booth")
        ]
    );
}

#[cfg(feature = "phone")]
#[test]
fn the_listen_columns_are_first_and_play_what_the_patch_says() {
    let (ds, listen) = mockup_devices();
    let m = matrix(
        &ds,
        &MatrixOptions {
            by_location: true,
            split_kind: true,
            home: None,
            listen: Some(listen),
        },
    );
    let first = &m.receives[0];
    assert_eq!(
        (first.key.as_str(), first.name.as_str()),
        ("l:\u{2}listen", "Listen")
    );
    let d = &first.devices[0];
    assert_eq!(
        (d.key.as_str(), d.name.as_str()),
        (LISTEN_DEVICE, "This phone")
    );
    assert_eq!(
        (d.blocks.len(), d.blocks[0].kind, d.blocks[0].name.as_str()),
        (1, BlockKind::Listen, "")
    );
    let labels: Vec<_> = d.blocks[0]
        .channels
        .iter()
        .map(|c| (c.n, c.label.as_str()))
        .collect();
    assert_eq!(labels, [(1, "Left"), (2, "Right")]);
    let row = row_key("Stage 1-8", &dest_of(&ds, "s"), 8);
    assert_eq!(
        m.route(&row, &col_key(LISTEN_DEVICE, 1)).map(|s| s.kind),
        Some(StatusKind::Playing)
    );
    assert_eq!(m.route(&row, &col_key(LISTEN_DEVICE, 2)), None);
}

#[cfg(feature = "phone")]
#[test]
fn a_listen_stream_no_row_shows_is_under_not_found_and_an_unread_ear_is_unknown() {
    let (ds, mut listen) = mockup_devices();
    let gone = ListenPatch::default().set(
        Ear::Left,
        Some(ListenSource {
            stream: stream_key("Gone away", "239.0.0.9:5004"),
            channel: 2,
        }),
    );
    listen.columns = listen_columns(&gone, &[]);
    listen.left = None;
    let m = matrix(
        &ds,
        &MatrixOptions {
            listen: Some(listen),
            ..Default::default()
        },
    );
    let not_seen = devices_of(&m)
        .into_iter()
        .find(|d| d.key == NOT_SEEN_DEVICE)
        .expect("Not found");
    assert_eq!(not_seen.groups[0].name, "Gone away");
    let row = row_key("Gone away", "239.0.0.9:5004", 2);
    let st = m.route(&row, &col_key(LISTEN_DEVICE, 1)).expect("routed");
    assert_eq!((st.kind, st.words.as_str()), (StatusKind::Unknown, "—"));
}

/// A stream as the phone's own list gives it.
#[cfg(feature = "phone")]
fn heard(name: &str, destination: &str) -> StreamRow {
    StreamRow {
        id: stream_key(name, destination),
        name: name.to_string(),
        display_name: name.to_string(),
        origin: "192.0.2.40".to_string(),
        format: "L24 48 kHz".to_string(),
        channels: 2,
        stale: false,
        off: false,
    }
}

#[cfg(feature = "phone")]
fn listening(ds: &[Device], listen: ListenOptions) -> Matrix {
    matrix(
        ds,
        &MatrixOptions {
            listen: Some(listen),
            ..Default::default()
        },
    )
}

#[cfg(feature = "phone")]
fn row_count(m: &Matrix) -> usize {
    devices_of(m)
        .iter()
        .flat_map(|d| &d.groups)
        .map(|g| g.channels.len())
        .sum()
}

#[cfg(feature = "phone")]
#[test]
fn a_stream_only_the_phone_hears_is_a_row_under_not_found() {
    let (ds, mut listen) = mockup_devices();
    listen.heard = vec![heard("Lobby feed", "239.1.2.3:5004")];
    let m = listening(&ds, listen);
    let not_seen = devices_of(&m)
        .into_iter()
        .find(|d| d.key == NOT_SEEN_DEVICE)
        .expect("Not found");
    assert_eq!(not_seen.name, "Not found");
    let [g] = not_seen.groups.as_slice() else {
        panic!("one group: {:?}", not_seen.groups);
    };
    assert_eq!(g.name, "Lobby feed");
    assert_eq!(g.key, group_key("Lobby feed", "239.1.2.3:5004"));
    // The detail is the channel count; the format is in the title, as an engine's stream has it.
    assert_eq!(g.detail, "2 ch");
    assert!(g.title.contains("L24 48 kHz"), "{}", g.title);
    let rows: Vec<_> = g.channels.iter().map(|c| c.key.clone()).collect();
    assert_eq!(
        rows,
        [1, 2].map(|n| row_key("Lobby feed", "239.1.2.3:5004", n))
    );
    // It is on the network: neither its title nor a trace from it says otherwise.
    assert!(!g.missing);
    assert!(!g.title.contains("not seen"), "{}", g.title);
}

#[cfg(feature = "phone")]
#[test]
fn a_heard_stream_an_engine_reports_shows_once_as_the_engines_row() {
    let (ds, mut listen) = mockup_devices();
    let before = listening(&ds, listen.clone());
    listen.heard = vec![heard("Stage 1-8", "239.0.0.1:5004")];
    let m = listening(&ds, listen);
    assert_eq!(row_count(&m), row_count(&before));
    assert_eq!(m.sends, before.sends);
    assert!(devices_of(&m).iter().all(|d| d.key != NOT_SEEN_DEVICE));
}

#[cfg(feature = "phone")]
#[test]
fn a_heard_stream_already_on_an_ear_is_one_group() {
    let (ds, mut listen) = mockup_devices();
    let patch = ListenPatch::default().set(
        Ear::Left,
        Some(ListenSource {
            stream: stream_key("Lobby feed", "239.1.2.3:5004"),
            channel: 2,
        }),
    );
    listen.columns = listen_columns(&patch, &[]);
    listen.heard = vec![heard("Lobby feed", "239.1.2.3:5004")];
    let m = listening(&ds, listen);
    let groups: Vec<_> = devices_of(&m)
        .into_iter()
        .flat_map(|d| &d.groups)
        .filter(|g| g.name == "Lobby feed")
        .collect();
    assert_eq!(groups.len(), 1);
    assert_eq!(groups[0].channels.len(), 2);
    let row = row_key("Lobby feed", "239.1.2.3:5004", 2);
    assert!(m.route(&row, &col_key(LISTEN_DEVICE, 1)).is_some());
}

#[cfg(feature = "phone")]
fn groups_named<'a>(m: &'a Matrix, name: &str) -> Vec<&'a SendGroup> {
    devices_of(m)
        .into_iter()
        .flat_map(|d| &d.groups)
        .filter(|g| g.name == name)
        .collect()
}

/// An engine subscribed to "Far", which no engine reports.
#[cfg(feature = "phone")]
fn subscribed_to_far() -> [Device; 1] {
    [with(
        engine("ws://a/", "A"),
        vec![sub(2, "Far", vec![to_output(2, 1)])],
    )]
}

#[cfg(feature = "phone")]
/// The engine names the stream alone, the phone with its address: one group, under the
/// phone's key, with the route on its row.
#[test]
fn a_heard_stream_a_subscription_names_is_one_group_with_its_route() {
    let (_, mut listen) = mockup_devices();
    listen.columns = listen_columns(&ListenPatch::default(), &[]);
    listen.heard = vec![heard("Far", "239.1.2.3:5004")];
    let m = listening(&subscribed_to_far(), listen);
    let groups = groups_named(&m, "Far");
    assert_eq!(groups.len(), 1);
    assert_eq!(groups[0].key, group_key("Far", "239.1.2.3:5004"));
    assert_eq!(groups[0].channels.len(), 2);
    assert!(!groups[0].missing);
    let row = row_key("Far", "239.1.2.3:5004", 2);
    assert!(m.route(&row, &col_key("ws://a/", 1)).is_some());
    assert_eq!(m.routes.len(), 1);
}

#[cfg(feature = "phone")]
#[test]
fn a_subscription_to_a_name_two_heard_streams_have_is_drawn_on_the_first() {
    let (_, mut listen) = mockup_devices();
    listen.columns = listen_columns(&ListenPatch::default(), &[]);
    listen.heard = vec![
        heard("Far", "239.1.2.4:5004"),
        heard("Far", "239.1.2.3:5004"),
    ];
    let m = listening(&subscribed_to_far(), listen);
    let groups = groups_named(&m, "Far");
    assert_eq!(groups.len(), 2);
    assert!(groups.iter().all(|g| g.shared && !g.missing));
    let row = row_key("Far", "239.1.2.3:5004", 2);
    let st = m.route(&row, &col_key("ws://a/", 1)).expect("routed");
    assert!(
        st.reason.contains("one of 2 streams named Far"),
        "{}",
        st.reason
    );
    assert_eq!(m.routes.len(), 1);
}

#[cfg(feature = "phone")]
#[test]
fn a_heard_stream_with_an_engine_streams_name_marks_both_shared() {
    let (ds, mut listen) = mockup_devices();
    assert!(!groups_named(&listening(&ds, listen.clone()), "Stage 1-8")[0].shared);
    listen.heard = vec![heard("Stage 1-8", "239.1.2.3:5004")];
    let m = listening(&ds, listen);
    let groups = groups_named(&m, "Stage 1-8");
    assert_eq!(groups.len(), 2);
    for g in groups {
        assert!(g.shared, "{}", g.destination);
        assert!(
            g.title.contains("another stream has this name"),
            "{}",
            g.title
        );
    }
}

#[cfg(feature = "phone")]
/// Anyone on the network may announce any channel count: above what can be received, no rows.
#[test]
fn a_heard_stream_of_too_many_channels_is_no_row() {
    let (ds, mut listen) = mockup_devices();
    let before = row_count(&listening(&ds, listen.clone()));
    let of = |channels| StreamRow {
        channels,
        ..heard("Wide", "239.1.2.3:5004")
    };
    listen.heard = vec![of(MAX_STREAM_CHANNEL)];
    let m = listening(&ds, listen.clone());
    assert_eq!(row_count(&m), before + usize::from(MAX_STREAM_CHANNEL));
    listen.heard = vec![of(MAX_STREAM_CHANNEL + 1)];
    let m = listening(&ds, listen);
    assert_eq!(row_count(&m), before);
    assert!(groups_named(&m, "Wide").is_empty());
}

/// An engine reports what a LAN announcement said, and anyone may announce any channel count:
/// a stream seen of more than can be received is left out, as a heard one is.
#[cfg(feature = "phone")]
#[test]
fn an_engines_stream_of_too_many_channels_is_no_row() {
    let of = |channels| {
        let mut a = engine("ws://a/", "A");
        a.streams_seen = vec![seen("Wide", "239.69.0.60:5004", channels, "192.0.2.60")];
        flat(&[a])
    };
    let none = row_count(&flat(&[engine("ws://a/", "A")]));
    assert_eq!(
        row_count(&of(MAX_STREAM_CHANNEL)),
        none + usize::from(MAX_STREAM_CHANNEL)
    );
    let wide = of(MAX_STREAM_CHANNEL + 1);
    assert_eq!(row_count(&wide), none);
    assert!(groups_named(&wide, "Wide").is_empty());
    assert_eq!(row_count(&of(u16::MAX)), none);
}

#[test]
fn without_listen_the_matrix_is_as_before() {
    let ds = mockup_engines();
    let m = matrix(
        &ds,
        &MatrixOptions {
            by_location: true,
            ..Default::default()
        },
    );
    assert!(m.receives.iter().all(|l| l.key != "l:\u{2}listen"));
}

/// Each engine's channel row carries the name of the input it sends.
#[test]
fn a_channel_row_names_the_input_it_carries() {
    let ds = mockup_engines();
    let m = flat(&ds);
    let stage = devices_of(&m)
        .into_iter()
        .flat_map(|d| &d.groups)
        .find(|g| g.name == "Stage 1-8")
        .expect("Stage 1-8");
    let inputs: Vec<_> = stage.channels.iter().map(|c| c.input.as_str()).collect();
    assert_eq!(
        inputs,
        ["Kick", "Snare", "Hat", "Bass DI", "Guitar", "Keys L", "Keys R", "Vox"]
    );
    assert_eq!(stage.channels[7].label, "8");
    let json = serde_json::to_value(&stage.channels[7]).expect("serialises");
    assert_eq!(json["input"], "Vox");
}

#[test]
fn a_channel_whose_input_is_not_known_names_none() {
    // Three channels sent, one input listed.
    let d = sending(
        named_ports("s", "Box", &["Kick"], &[]),
        "Box",
        3,
        "239.0.0.9:5004",
    );
    let m = flat(&[d]);
    let channels = &devices_of(&m)[0].groups[0].channels;
    let inputs: Vec<_> = channels.iter().map(|c| c.input.as_str()).collect();
    assert_eq!(inputs, ["Kick", "", ""]);
    // Streams no engine here sends have no inputs to name.
    let [a, b, c, amp] = network();
    let m = flat(&[c, b, amp, a]);
    let elsewhere: Vec<_> = devices_of(&m)
        .into_iter()
        .filter(|d| d.kind != RowKind::Engine)
        .flat_map(|d| &d.groups)
        .flat_map(|g| &g.channels)
        .collect();
    assert!(!elsewhere.is_empty() && elsewhere.iter().all(|c| c.input.is_empty()));
}

fn at_home(home: &str, by_location: bool) -> MatrixOptions {
    MatrixOptions {
        by_location,
        home: Some(home.into()),
        ..MatrixOptions::default()
    }
}

/// Every section's name and its devices, of the rows and of the columns.
fn sections(m: &Matrix) -> [Vec<(String, Vec<String>)>; 2] {
    let of = |name: &str, devices: Vec<&String>| {
        (name.to_string(), devices.into_iter().cloned().collect())
    };
    [
        m.sends
            .iter()
            .map(|l| of(&l.name, l.devices.iter().map(|d| &d.name).collect()))
            .collect(),
        m.receives
            .iter()
            .map(|l| of(&l.name, l.devices.iter().map(|d| &d.name).collect()))
            .collect(),
    ]
}

/// The device the page is connected to is the first of the rows and of the columns, in a section
/// of its own; its location's section goes on without it, and goes when nobody else is there.
#[test]
fn the_device_connected_to_comes_first_and_in_one_place_only() {
    let [mut a, mut b, mut c, amp] = network();
    (a.role, b.role) = (Some("Stage / Rack B".into()), Some("Stage".into()));
    c.role = Some("Bar".into());
    let home = a.id.clone();
    let ds = [c, b, amp, a];
    let m = matrix(&ds, &at_home(&home, true));
    let plain = matrix(
        &ds,
        &MatrixOptions {
            by_location: true,
            ..MatrixOptions::default()
        },
    );
    let names = |s: &[(String, Vec<String>)]| s.iter().map(|x| x.0.clone()).collect::<Vec<_>>();
    for (mine, was) in sections(&m).iter().zip(&sections(&plain)) {
        assert_eq!(
            mine[0],
            ("This device".to_string(), vec!["Studio Mac".to_string()])
        );
        assert_eq!(names(&mine[1..]), names(was), "the others stay as they are");
        let stage = mine.iter().find(|s| s.0 == "Stage").unwrap();
        assert_eq!(stage.1, ["Desk PC"]);
        let all: Vec<&String> = mine.iter().flat_map(|s| &s.1).collect();
        assert_eq!(all.iter().filter(|n| **n == "Studio Mac").count(), 1);
    }
    // Where it is, is still said; and the routes are the same ones.
    assert_eq!(m.receives[0].devices[0].located, "Stage / Rack B");
    assert_eq!(m.routes, plain.routes);
    // Alone at its location: no empty section is left.
    let home = ds[0].id.clone();
    for s in sections(&matrix(&ds, &at_home(&home, true))) {
        assert_eq!(s[0].1, ["Kitchen"]);
        assert!(!names(&s).contains(&"Bar".to_string()));
    }
}

/// Renamed or moved, it is the same section: a fold of it holds, and nothing moves.
#[test]
fn the_section_of_the_device_connected_to_does_not_go_by_its_name_or_location() {
    let [mut a, b, c, amp] = network();
    let home = a.id.clone();
    let o = at_home(&home, true);
    let key = |a: &Device| {
        let m = matrix(&[a.clone(), b.clone(), c.clone(), amp.clone()], &o);
        (m.sends[0].key.clone(), m.receives[0].key.clone())
    };
    let was = key(&a);
    a.role = Some("Zoo".into());
    assert_eq!(key(&a), was);
    a.role = None;
    a.name = "Zebra".into();
    assert_eq!(key(&a), was);
}

/// Not grouped, it is the first of the one list; a device that is not there changes nothing.
#[test]
fn not_grouped_the_device_connected_to_is_first_and_an_unknown_one_changes_nothing() {
    let ds = network();
    let home = ds[0].id.clone();
    for s in sections(&matrix(&ds, &at_home(&home, false))) {
        assert_eq!(
            (s.len(), s[0].0.as_str(), s[0].1[0].as_str()),
            (1, "", "Studio Mac")
        );
    }
    for by_location in [false, true] {
        let plain = MatrixOptions {
            by_location,
            ..MatrixOptions::default()
        };
        assert_eq!(
            matrix(&ds, &at_home("nobody", by_location)),
            matrix(&ds, &plain)
        );
    }
}

/// A computer's sound outputs are groups of columns: the Speakers, the card (Apps) and the others,
/// each by its own numbers; another computer's card is behind the fold with the others.
#[test]
fn a_computers_sound_outputs_are_groups_of_columns() {
    let ds = [
        with_outputs("b", 1),
        sender("s", "Stagebox A", "239.0.0.1:5004"),
    ];
    let of = |home: Option<&str>| {
        let o = MatrixOptions {
            split_kind: true,
            home: home.map(str::to_string),
            ..MatrixOptions::default()
        };
        let m = matrix(&ds, &o);
        let booth = receives_of(&m).into_iter().find(|d| d.key == "b").unwrap();
        let block = |b: &ColBlock| {
            let short: Vec<&str> = b.channels.iter().map(|c| c.short.as_str()).collect();
            let more = if b.more { " (more)" } else { "" };
            format!("{}: {}{more}", b.name, short.join(" "))
        };
        booth.blocks.iter().map(block).collect::<Vec<_>>()
    };
    let others = ["USB: 1 2 (more)", "TV: Lobby 2 (more)"];
    let here = ["Speakers: 1 2", "Apps: 1 2"];
    assert_eq!(of(Some("b")), [&here[..], &others[..]].concat());
    let away = ["Speakers: 1 2", "Apps: 1 2 (more)"];
    assert_eq!(of(Some("s")), [&away[..], &others[..]].concat());
}

/// What is routed to an output that is gone is red and says why, and nothing else of the stream is.
#[test]
fn a_route_to_an_output_that_is_gone_is_a_problem() {
    let ds = |usb| {
        [
            with_outputs("b", usb),
            sender("s", "Stagebox A", "239.0.0.1:5004"),
        ]
    };
    let at = |m: &Matrix, ch, output| {
        let row = row_key("Stagebox A", "239.0.0.1:5004", ch);
        m.route(&row, &col_key("b", output)).unwrap().clone()
    };
    let m = flat(&ds(1));
    assert_eq!(at(&m, 1, 257).kind, StatusKind::Playing);
    assert_eq!(at(&m, 2, 514).kind, StatusKind::Playing);
    for (state, why) in [(2, "USB is not here"), (3, "USB could not be opened")] {
        let m = flat(&ds(state));
        assert_eq!(at(&m, 1, 257).kind, StatusKind::Playing);
        let usb = at(&m, 2, 514);
        assert_eq!(
            (usb.kind, usb.words.as_str()),
            (StatusKind::NoSound, "Silent")
        );
        assert_eq!(usb.reason, why);
        let blocks = &receives_of(&m)
            .into_iter()
            .find(|d| d.key == "b")
            .unwrap()
            .blocks;
        let gone: Vec<&str> = blocks
            .iter()
            .filter(|b| b.gone)
            .map(|b| b.name.as_str())
            .collect();
        assert_eq!(gone, ["USB"]);
        assert_eq!(blocks[0].words, "now Laptop");
    }
    let mut speakers = with_outputs("b", 1);
    speakers.output_groups[1].state = 2;
    let why = output_fault(&speakers.output_groups[1]);
    assert_eq!(why, "Speakers: Laptop is not here");
    speakers.output_groups[1].now.clear();
    let why = output_fault(&speakers.output_groups[1]);
    assert_eq!(why, "Speakers: no output chosen");
}

/// A device that came back with fewer outputs is one block still: what is routed to one it lacks
/// is silent, and the rest plays.
#[test]
fn an_output_its_device_lacks_is_silent() {
    let mut d = with_outputs("b", 1);
    let mut rest = d.output_groups[2].clone();
    d.output_groups[2].channels = 1;
    (rest.first, rest.channels, rest.state) = (514, 1, 2);
    d.output_groups.insert(3, rest);
    let m = flat(&[d, sender("s", "Stagebox A", "239.0.0.1:5004")]);
    let row = row_key("Stagebox A", "239.0.0.1:5004", 2);
    let usb = m.route(&row, &col_key("b", 514)).unwrap();
    assert_eq!(usb.kind, StatusKind::NoSound);
    assert_eq!(usb.reason, "USB has only 1 output now");
    let all = receives_of(&m);
    let blocks = &all.iter().find(|d| d.key == "b").unwrap().blocks;
    let usb = blocks.iter().find(|b| b.name == "USB").unwrap();
    assert_eq!((blocks.len(), usb.gone), (4, false));
    let short: Vec<&str> = usb.channels.iter().map(|c| c.short.as_str()).collect();
    assert_eq!(short, ["1", "2"]);
}

/// A device found that sends nothing stands last, under what is so of it, not among the senders that
/// have no location; one that says where it is stays there.
#[test]
fn devices_that_send_nothing_are_in_a_section_of_their_own() {
    let dante = |name: &str, address: &str| anyway_control_face::wire::FoundDeviceEntry {
        name: name.into(),
        address: address.into(),
        caps: 1 << anyway_control_face::numbers::caps::DANTE_FOUND,
        ..Default::default()
    };
    let mut e = seeing(
        card(engine("c", "Console"), false),
        "Stage box : 1",
        "192.0.2.21",
    );
    e.devices_found = vec![
        dante("Stage right amp", "192.0.2.32"),
        dante("Stage box", "192.0.2.21"),
        dante("Stage left amp", "192.0.2.31"),
    ];
    // Without the feature `phone` these are all there are.
    #[allow(clippy::needless_update)]
    let mut o = MatrixOptions {
        by_location: true,
        split_kind: true,
        home: Some("c".into()),
        ..Default::default()
    };
    let m = matrix(std::slice::from_ref(&e), &o);
    let of = |l: &SendLocation| {
        let names = l.devices.iter().map(|d| d.name.clone());
        (l.name.clone(), names.collect::<Vec<_>>())
    };
    let rows: Vec<_> = m.sends.iter().map(of).collect();
    assert_eq!(
        rows,
        [
            ("This device".to_string(), vec!["Console".to_string()]),
            ("No location".into(), vec!["Stage box".into()]),
            (
                "Not sending".into(),
                vec!["Stage left amp".into(), "Stage right amp".into()]
            ),
        ]
    );
    assert_eq!(m.sends[2].devices[0].note, "no AES67 flow");
    // An ordinary output needs no tag, wherever it stands.
    assert_eq!(m.receives[0].devices[0].blocks[0].name, "");
    assert_eq!(m.receives[0].devices[0].blocks[0].kind, BlockKind::Jack);
    // In one list each says it by itself.
    o.by_location = false;
    let m = matrix(&[e], &o);
    assert_eq!(m.sends.len(), 1);
    assert_eq!(m.receives[0].devices[0].blocks[0].name, "");
}

/// "Out 1" is "1" over its column, under its device's name; a name that a person gave stays. Two
/// outputs of one device never read alike, and in words each keeps its full name.
#[test]
fn an_outputs_number_stands_alone_and_never_for_two() {
    let short = |names: &[&str]| -> Vec<String> {
        let mut ports = Vec::new();
        for (i, n) in names.iter().enumerate() {
            ports.push(out_named(i as u16 + 1, n));
        }
        let m = flat(&[with_ports(engine("c", "Console"), ports)]);
        let c = &receives_of(&m)[0].blocks[0].channels;
        assert!(c.iter().zip(names).all(|(c, n)| c.label == *n));
        c.iter().map(|c| c.short.clone()).collect()
    };
    assert_eq!(short(&["Out 1", "Out 2"]), ["1", "2"]);
    assert_eq!(
        short(&["Main L", "Out 2", "Out 1"]),
        ["Main L", "2", "Out 1"]
    );
    assert_eq!(short(&["2", "Out 2"]), ["2", "Out 2"]);
}

/// A card without a tag that is gone is named, in red: else nothing over its columns would say so.
#[test]
fn a_card_without_a_tag_is_named_once_it_is_gone() {
    let of = |state| {
        let mut d = card(engine("b", "Booth"), false);
        d.output_groups = vec![OutputGroupEntry {
            name: "Card".into(),
            state,
            ..with_outputs("b", 1).output_groups[0].clone()
        }];
        let o = MatrixOptions {
            split_kind: true,
            ..Default::default()
        };
        let m = matrix(&[d], &o);
        let b = &receives_of(&m)[0].blocks[0];
        (b.name.clone(), b.gone)
    };
    assert_eq!(of(1), (String::new(), false));
    assert_eq!(of(2), ("Card".into(), true));
}

// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

//! device.test.mjs's `engineDetail` and `formatUptime` cases, its history and its clock among
//! them (the clock's own rows are view/clocks/tests.rs's).

use super::*;
use crate::view::fixtures::*;
use crate::view::lock::{Target, ValueOf};
use crate::view::matrix::{matrix, MatrixOptions};
use crate::view::{to_output, Access};
use anyway_control_device::model::{OcaIODirection, OcaMediaStreamEndpoint, OcaPort};
use anyway_control_face::adaptation;
use anyway_control_face::wire::{DeviceInfoEntry, DeviceStateEntry, StateEntry};

const AID: [u8; 16] = [
    0x01, 0x23, 0x45, 0x67, 0x89, 0xab, 0xcd, 0xef, 0x01, 0x23, 0x45, 0x67, 0x89, 0xab, 0xcd, 0xef,
];
const KEY: &str = "ws://192.0.2.10:65001/";
const NONE: &str = "—";

/// device.test.mjs's PORTS: Speakers L and R out; Mic, In 2 and In 3 in.
fn ports3() -> Vec<OcaPort> {
    vec![
        out_named(1, "Speakers L"),
        out_named(2, "Speakers R"),
        port(OcaIODirection::Input, 1, "Mic"),
        inp(2),
        inp(3),
    ]
}

/// device.test.mjs's `engine()`: Desk, read, a sound device; Stage received, Desk sent.
fn desk() -> Device {
    let mut d = with(
        with_ports(engine(KEY, "Desk"), ports3()),
        vec![
            sub(2, "Stage", vec![to_output(1, 1), to_output(2, 2)]),
            send(1, "Desk", &[1, 2]),
        ],
    );
    d.model = "Anyway Route engine".into();
    d.version = "0.1.0-alpha.1".into();
    d.info = Some(DeviceInfoEntry {
        aid: AID,
        uptime_s: 93784,
        ..DeviceInfoEntry::default()
    });
    d.web_url = "http://192.0.2.10:8080/".into();
    d.states = vec![StateEntry {
        delay_ms: 3.25,
        ..state(2, 3, "Stage")
    }];
    d.send_states = vec![send_state(1, 1, "Desk", "239.69.1.2:5004")];
    d
}

fn page(d: Device) -> DevicePage {
    let ds = [d];
    let m = crate::view::matrix::matrix(&ds, &Default::default());
    device_page(&m, &ds, &ds[0].id).expect("an engine")
}

fn fact<'a>(p: &'a DevicePage, label: &str) -> Option<&'a Fact> {
    p.facts.iter().find(|f| f.label == label)
}

fn value<'a>(p: &'a DevicePage, label: &str) -> &'a str {
    fact(p, label).map(|f| f.value.as_str()).unwrap_or("(none)")
}

#[test]
fn an_uptime_is_said_in_its_two_largest_units() {
    assert_eq!(format_uptime(Some(45)), "45 s");
    assert_eq!(format_uptime(Some(250)), "4 min 10 s");
    assert_eq!(format_uptime(Some(7500)), "2 h 5 min");
    assert_eq!(format_uptime(Some(93784)), "1 d 2 h");
    assert_eq!(format_uptime(Some(0)), "0 s");
    assert_eq!(format_uptime(None), NONE);
    // Past 2^53 the page reads a u64 as text, which is no number: a dash.
    assert_eq!(format_uptime(Some(u64::MAX)), NONE);
}

#[test]
fn an_engine_opened_shows_its_facts_channels_sends_and_receives() {
    let d = page(desk());
    assert_eq!(d.name, "Desk");
    assert!(d.editable);
    assert_eq!(value(&d, "Model"), "Anyway Route engine");
    assert_eq!(value(&d, "Version"), "0.1.0-alpha.1");
    assert_eq!(value(&d, "Address"), "192.0.2.10:65001");
    assert_eq!(value(&d, "Page"), "http://192.0.2.10:8080/");
    assert_eq!(
        fact(&d, "Page").unwrap().href.as_deref(),
        Some("http://192.0.2.10:8080/")
    );
    assert_eq!(
        value(&d, "Metrics"),
        NONE,
        "an engine that serves no metrics, or does not say"
    );
    assert_eq!(value(&d, "Uptime"), "1 d 2 h");
    assert_eq!(value(&d, "Device ID"), "0123456789abcdef0123456789abcdef");
    assert_eq!(value(&d, "Access"), NONE);
    assert!(
        fact(&d, "Patch").is_none(),
        "nothing said of a patch that takes changes"
    );
    let labels: Vec<&str> = d.facts.iter().map(|f| f.label.as_str()).collect();
    assert_eq!(
        labels,
        [
            "Model",
            "Card",
            "Version",
            "Device ID",
            "Address",
            "Page",
            "Metrics",
            "Uptime",
            "State",
            "Access"
        ]
    );
    assert_eq!(
        d.inputs
            .iter()
            .map(|x| (x.index, x.name.as_str()))
            .collect::<Vec<_>>(),
        [(1, "Mic"), (2, "In 2"), (3, "In 3")]
    );
    assert_eq!(
        d.outputs
            .iter()
            .map(|x| x.name.as_str())
            .collect::<Vec<_>>(),
        ["Speakers L", "Speakers R"]
    );
    assert_eq!(
        d.sends,
        [PageSend {
            id: 1,
            name: "Desk".into(),
            channels: 2,
            inputs: vec![
                InputPick {
                    index: 1,
                    missing: false
                },
                InputPick {
                    index: 2,
                    missing: false
                },
            ],
            destination: "239.69.1.2:5004".into(),
            sdp: String::new(),
            on: true,
            silent: false,
            words: "Sending".into(),
            problem: false,
        }]
    );
    assert_eq!(
        d.receives,
        [PageReceive {
            id: 2,
            name: "Stage".into(),
            label: String::new(),
            outputs: "1 → Speakers L, 2 → Speakers R".into(),
            path2: None,
            in_set: false,
            delay: "3.3 ms".into(),
            delay_set: String::new(),
            on: true,
            words: "Playing".into(),
            problem: false,
            replaced: String::new(),
            settle: None,
        }]
    );
}

#[test]
fn what_an_engine_asks_about_a_subscription_is_settled_by_one_press() {
    use crate::health::{ROUTE_AGAIN, SAME_DEVICE};
    use crate::view::fixtures::seen;
    let ask = |kind: u8, text: &str| crate::view::AlertEntry {
        seq: 9,
        kind,
        level: 1,
        endpoint: 2,
        since: Default::default(),
        text: text.into(),
    };
    // On the device page and on the alert alike: the button, the name it sends, what stands beside.
    let of = |e: &Device| {
        let d = page(e.clone());
        let a = d.alerts.iter().find(|a| a.seq == 9);
        let on_alert = a.and_then(|a| a.settle.clone());
        if a.is_some() {
            assert_eq!(on_alert, d.receives[0].settle);
        }
        d.receives[0]
            .settle
            .clone()
            .map(|s| (s.words, s.name, s.says))
    };
    let flag = |e: &mut Device, on: bool| {
        for s in e.states.iter_mut().filter(|s| s.endpoint == 2) {
            s.flags = u16::from(on);
        }
    };
    let own = |words| Some((words, "Stage".to_string(), String::new()));
    let mut e = desk();
    let text = "unit replaced: check that it is the right one: Stage was one unit, is another";
    e.alerts = vec![ask(24, text)];
    // The alert without the flag: said, nothing to press.
    assert_eq!(of(&e), None);
    assert_eq!(page(e.clone()).receives[0].replaced, text);
    flag(&mut e, true);
    assert_eq!(of(&e), own("Accept this unit"));
    // A sender that nothing names plays: the button too, with the engine's own sentence beside it,
    // so that a person sees that it is not known who they accept.
    let mut strange = e.clone();
    let unknown = "unit replaced: check that it is the right one: 192.0.2.9 sends, and nothing says that it is Stage, was 192.0.2.4";
    strange.alerts = vec![ask(24, unknown)];
    assert_eq!(of(&strange), own("Accept this unit"));
    assert_eq!(page(strange).receives[0].replaced, unknown);
    // The flag without the alert (its raising is on its way): no button before a person can read
    // whom they accept. Nor with another alert's sentence.
    let mut early = e.clone();
    early.alerts.clear();
    assert_eq!(of(&early), None);
    early.alerts = vec![ask(
        23,
        &format!("silent: which sends cannot be told. {ROUTE_AGAIN}"),
    )];
    assert_eq!(of(&early), None);
    // What is pressed holds what was read: the sentence too.
    assert_eq!(
        page(e.clone()).receives[0].settle.as_ref().unwrap().asked,
        text
    );
    // A viewer reads it, and is offered nothing in the alerts (the page's own line gives the
    // reason instead of the button).
    let mut viewer = e.clone();
    viewer.access = Some(crate::view::Access {
        role: 1,
        locked: false,
    });
    let seen_by = page(viewer);
    assert_eq!(
        seen_by.alerts.iter().find(|a| a.seq == 9).unwrap().settle,
        None
    );
    assert_eq!(seen_by.receives[0].replaced, text);
    assert!(!seen_by.why_reason.is_empty());
    // Out of reach: nothing can be pressed.
    let mut away = e.clone();
    away.reachable = false;
    assert_eq!(of(&away), None);
    // Perhaps another device: over to its own, as sent from where that is found, or it is right.
    let mut maybe = e.clone();
    flag(&mut maybe, false);
    let entry = "anyway-route-stream 1\nname: Stage\n\nv=0\r\no=- 7 1 IN IP4 192.0.2.4\r\nc=IN IP4 239.69.1.9/32\r\nm=audio 5004 RTP/AVP 97\r\na=source-filter: incl IN IP4 239.69.1.9 192.0.2.4\r\n";
    let sub = maybe.endpoints.as_mut().unwrap().iter_mut();
    sub.filter(|x| x.id_internal == 2)
        .for_each(|x| x.adaptation_data = entry.into());
    maybe.alerts = vec![ask(33, "another device may be playing: Its device is found at Stage. Its device is found at 192.0.2.7")];
    assert_eq!(
        of(&maybe),
        Some((
            "Change over",
            "Stage".to_string(),
            "to its device at 192.0.2.7".to_string()
        ))
    );
    let s = page(maybe.clone()).receives[0].settle.clone().unwrap();
    assert_eq!(s.right, "It is right");
    let sdp = entry.split_once("\n\n").unwrap().1;
    assert_eq!(s.description, sdp.replace("192.0.2.4", "192.0.2.7"));
    maybe.alerts = vec![ask(
        33,
        "another device may be playing: Its device is found at Stage",
    )];
    assert_eq!(of(&maybe), None);
    // The one accepted and the one announced both send: over to the other, or it is right.
    let both =
        "unit replaced: check that it is the right one: 192.0.2.4 plays. Also sending: 192.0.2.7";
    maybe.alerts = vec![ask(24, both)];
    flag(&mut maybe, true);
    let s = page(maybe.clone()).receives[0].settle.clone().unwrap();
    assert_eq!((s.words, s.right), ("Change over", "It is right"));
    assert_eq!(s.says, "to the one at 192.0.2.7");
    assert_eq!(s.description, sdp.replace("192.0.2.4", "192.0.2.7"));
    // No address there, or no description to change: it can be accepted still.
    maybe.alerts = vec![ask(24, "unit replaced: Also sending: Stage")];
    assert_eq!(of(&maybe), own("Accept this unit"));
    // Silent, and a person's word plays it.
    flag(&mut e, false);
    e.alerts = vec![ask(
        23,
        &format!("silent: which sends cannot be told. {ROUTE_AGAIN}"),
    )];
    assert_eq!(of(&e), own("Play it"));

    // Its device goes by a new name: the press takes that name, and shows it.
    let to = "239.69.1.9:5004";
    let e2 = e
        .endpoints
        .as_mut()
        .unwrap()
        .iter_mut()
        .find(|x| x.id_internal == 2)
        .unwrap();
    e2.adaptation_data =
        b"anyway-route-stream 1\nname: Stage\n\nv=0\nc=IN IP4 239.69.1.9/32\nm=audio 5004 RTP/AVP 97\n"
            .to_vec();
    let gone = |other: &str, more: &str| {
        ask(23, &format!("silent, not playing another device: Stage is gone; its address is now used by {other}{more}. {SAME_DEVICE}"))
    };
    let new = "Vox 3, left. B";
    e.streams_seen = vec![
        seen("Elsewhere", "239.69.1.8:5004", 2, "192.0.2.4"),
        seen(new, to, 2, "192.0.2.4"),
    ];
    let renamed = Some((
        "It's the same device: play it",
        new.to_string(),
        "Vox 3, left. B now uses this address.".to_string(),
    ));
    for more in [
        "",
        ", the same device by its ID",
        ", announced as the same session",
    ] {
        e.alerts = vec![gone(new, more)];
        assert_eq!(of(&e), renamed, "{more}");
    }
    // The list and the sentence of two moments: no button, rather than another name.
    e.alerts = vec![gone("Vox 4", "")];
    assert_eq!(of(&e), None);
    e.alerts = vec![gone("Vox 3, left. B2", "")];
    assert_eq!(of(&e), None);
    // A name that only begins like the one in the sentence, up to a point or a comma.
    for longer in [
        "Vox 3, left. B.5",
        "Vox 3, left. B, rear",
        "Vox 3, left. B. Rear",
    ] {
        for more in ["", ", the same device by its ID"] {
            e.alerts = vec![gone(longer, more)];
            assert_eq!(of(&e), None, "{longer}{more}");
        }
    }
    // Its address not known: no button, though the name is in the list.
    let mut nowhere = e.clone();
    nowhere.alerts = vec![gone(new, "")];
    for x in nowhere.endpoints.as_mut().unwrap() {
        if x.id_internal == 2 {
            x.adaptation_data = b"anyway-route-stream 1\nname: Stage\n".to_vec();
        }
    }
    assert_eq!(of(&nowhere), None);
    // Two other names at the address: none, whatever the sentence says.
    e.alerts = vec![gone(new, "")];
    let mut two = e.clone();
    two.streams_seen.push(seen("Third", to, 2, "192.0.2.5"));
    assert_eq!(of(&two), None);
    // One name seen from two senders is one name.
    let mut twice = e.clone();
    twice.streams_seen.push(seen(new, to, 2, "192.0.2.5"));
    assert_eq!(of(&twice), renamed);
    // The address is another device's, and the engine offers nothing.
    e.alerts = vec![ask(23, "silent, not playing another device: Stage is gone; its address is now used by Vox 3, left. B")];
    assert_eq!(of(&e), None);
}

#[test]
fn a_pinned_engine_is_shown_and_nothing_of_it_can_be_changed() {
    let mut e = desk();
    e.info = Some(DeviceInfoEntry {
        aid: AID,
        state: 2,
        uptime_s: 5,
        ..DeviceInfoEntry::default()
    });
    let d = page(e);
    assert!(!d.editable);
    assert_eq!(d.why, "pinned");
    assert_eq!(value(&d, "Patch"), "Pinned");
}

#[test]
fn an_engine_the_page_cannot_reach_is_shown_not_editable_its_values_a_dash() {
    let mut e = desk();
    e.reachable = false;
    let d = page(e);
    assert!(!d.editable);
    assert_eq!(d.why, "not reachable");
    assert_eq!(value(&d, "State"), NONE);
    let ds = [desk()];
    let m = crate::view::matrix::matrix(&ds, &Default::default());
    assert!(device_page(&m, &ds, "ws://elsewhere/").is_none());
    let mut unread = desk();
    unread.endpoints = None;
    unread.info = None;
    let u = page(unread);
    assert!(!u.editable);
    assert_eq!(u.why, "being read");
    assert_eq!(value(&u, "Uptime"), NONE);
    assert_eq!(u.card, NONE, "its kind is not read yet");
}

#[test]
fn a_device_that_is_no_engine_has_no_device_page() {
    let ds = [aes70("192.0.2.30:65000", "Amp")];
    let m = crate::view::matrix::matrix(&ds, &Default::default());
    assert!(device_page(&m, &ds, "192.0.2.30:65000").is_none());
}

#[test]
fn a_sends_state_words_and_problem_come_from_its_fine_state() {
    let mut e = desk();
    e.send_states = vec![send_state(1, 10, "Desk", "239.69.1.2:5004")];
    let d = page(e);
    assert!(d.sends[0].problem);
    assert!(d.sends[0].words.contains("announces its address"));
    let mut e = desk();
    e.send_states = vec![send_state(1, 0, "Desk", "239.69.1.2:5004")];
    let off = page(e);
    assert!(!off.sends[0].on);
    assert!(!off.sends[0].problem);
}

fn with_access(role: u8, locked: bool) -> Device {
    let mut e = desk();
    e.access = Some(Access { role, locked });
    e
}

#[test]
fn a_viewer_sees_every_control_disabled_and_why_an_operator_may_route_but_not_rename() {
    let viewer = page(with_access(1, false));
    assert!(!viewer.can_operate);
    assert!(!viewer.can_administer);
    assert_eq!(viewer.why, "viewer");
    assert_eq!(
        viewer.why_reason,
        "your access is viewer: changes need an operator"
    );
    assert_eq!(value(&viewer, "Access"), "Viewer");
    let op = page(with_access(2, false));
    assert!(op.can_operate);
    assert!(!op.can_administer);
    assert_eq!(op.admin_why, "needs admin");
    assert_eq!(
        op.admin_why_reason,
        "your access is operator: this needs an admin"
    );
    assert_eq!(op.why_reason, "");
    let admin = page(desk());
    assert!(
        admin.can_administer,
        "an engine that does not say gives full access"
    );
    let locked = page(with_access(3, true));
    assert!(!locked.can_operate);
    assert_eq!(locked.why, "locked");
    assert_eq!(locked.why_reason, "locked by another controller");
    assert_eq!(value(&page(with_access(7, false)), "Access"), "role 7");
}

#[test]
fn device_wide_faults_and_the_operational_state_are_said() {
    let mut e = desk();
    e.operational = Some(0);
    let ok = page(e);
    assert_eq!(value(&ok, "State"), "Normal");
    assert!(!fact(&ok, "State").unwrap().problem);
    let mut e = desk();
    e.device_states = vec![
        DeviceStateEntry {
            code: 1,
            text: "needs a wired network".into(),
        },
        DeviceStateEntry {
            code: 2,
            text: "no input device".into(),
        },
    ];
    e.operational = Some(3);
    let bad = page(e);
    assert_eq!(
        value(&bad, "State"),
        "Fault: needs a wired network, no input device"
    );
    assert!(bad.fault);
    assert!(fact(&bad, "State").unwrap().problem);
    // Device states read, none of them, and no operational state read: Normal, as page.mjs.
    let mut e = desk();
    e.device_states_read = true;
    assert_eq!(value(&page(e), "State"), "Normal");
    assert_eq!(
        value(&page(desk()), "State"),
        NONE,
        "nothing read: nothing said"
    );
    let mut e = desk();
    e.device_states_read = true;
    e.operational = Some(1);
    assert_eq!(value(&page(e), "State"), "Initializing");
    let mut e = desk();
    e.operational = Some(2);
    assert_eq!(value(&page(e), "State"), "Updating");
    let mut e = desk();
    e.operational = Some(9);
    assert_eq!(value(&page(e), "State"), "state 9");
}

#[test]
fn an_engines_page_address_is_a_link_only_when_it_is_http_or_https() {
    assert_eq!(
        web_href("http://192.0.2.10:8080/").as_deref(),
        Some("http://192.0.2.10:8080/")
    );
    assert_eq!(web_href("javascript:alert(1)"), None);
    assert_eq!(web_href("not a url"), None);
    let mut e = desk();
    e.web_url = "javascript:alert(1)".into();
    let d = page(e);
    let p = fact(&d, "Page").unwrap();
    assert_eq!(p.href, None);
    assert_eq!(p.value, "javascript:alert(1)", "said as text");
}

#[test]
fn the_metrics_link_is_the_engines_metrics_url_only_when_http() {
    let mut e = desk();
    e.metrics_url = "http://192.0.2.10:9100/metrics".into();
    let d = page(e);
    let m = fact(&d, "Metrics").unwrap();
    assert_eq!(m.value, "http://192.0.2.10:9100/metrics");
    assert_eq!(m.href.as_deref(), Some("http://192.0.2.10:9100/metrics"));
    let mut e = desk();
    e.metrics_url = "javascript:alert(1)".into();
    let odd = page(e);
    assert_eq!(fact(&odd, "Metrics").unwrap().href, None);
    assert_eq!(value(&odd, "Metrics"), NONE);
}

#[test]
fn a_second_path_is_shown_with_its_address_and_what_the_flags_say_of_the_two() {
    let mut path = sub(5, "Stage", vec![]);
    path.adaptation_data = b"anyway-route-stream 1\nname: Stage\n\nv=0\r\nc=IN IP4 239.2.2.2/32\r\nm=audio 5006 RTP/AVP 97\r\n".to_vec();
    path.redundant_set_id = 7;
    let mut e = desk();
    e.endpoints = Some(vec![
        sub_in_set(2, "Stage", vec![to_output(1, 1)], 7),
        path,
        send(1, "Desk", &[1]),
    ]);
    e.states = vec![StateEntry {
        flags: 256,
        delay_ms: 3.0,
        ..state(2, 3, "Stage")
    }];
    let d = page(e);
    assert_eq!(
        d.receives[0].path2,
        Some(Path2 {
            id: 5,
            destination: "239.2.2.2:5006".into(),
            words: "path 2 down".into(),
            problem: true,
        })
    );
    assert!(d.receives[0].in_set);
}

#[test]
fn a_hardware_devices_ports_are_fixed_a_virtual_cards_are_settable() {
    assert!(!page(desk()).settable);
    assert!(page(card(desk(), true)).settable);
}

#[test]
fn a_route_on_an_output_taken_away_is_kept_missing_and_said() {
    let mut e = card(desk(), true);
    e.endpoints = Some(vec![
        sub(2, "Stage", vec![to_output(1, 1), to_output(2, 3)]),
        send(1, "Desk", &[1, 5]),
    ]);
    let d = page(e);
    assert_eq!(d.receives[0].outputs, "1 → Speakers L, 2 → Out 3 (missing)");
    assert_eq!(
        d.sends[0].inputs,
        [
            InputPick {
                index: 1,
                missing: false
            },
            InputPick {
                index: 5,
                missing: true
            },
        ]
    );
}

#[test]
fn a_device_page_holds_its_own_alerts() {
    let (m, ds) = mockup_system();
    let amp = device_page(&m, &ds, "amp").expect("Amp rack");
    assert_eq!(
        amp.alerts
            .iter()
            .map(|a| a.about.as_str())
            .collect::<Vec<_>>(),
        ["Console mix"]
    );
    assert!(device_page(&m, &ds, "l").unwrap().alerts.is_empty());
    assert_eq!(
        (amp.card.as_str(), amp.located.as_str()),
        ("Sound device, 0 in, 4 out", "House")
    );
    assert_eq!(amp.input_groups.len(), 0, "no inputs: no group of them");
}

#[test]
fn a_device_page_says_its_card_ports_by_kind_and_its_streams_in_words() {
    let (m, ds) = mockup_system();
    let p = device_page(&m, &ds, "l").expect("Laptop");
    assert_eq!(
        (p.location.as_str(), p.card.as_str()),
        ("FOH Booth", "Virtual card, 2 in, 4 out")
    );
    assert_eq!(
        p.output_groups
            .iter()
            .map(|g| g.kind.as_str())
            .collect::<Vec<_>>(),
        ["Apps"]
    );
    assert_eq!(p.send_lines[0].words, "2 ch · Apps 1-2 · Sending");
    assert_eq!(
        p.receive_lines
            .iter()
            .map(|r| (r.name.as_str(), r.words.as_str()))
            .collect::<Vec<_>>(),
        [
            ("Console mix", "Playing → Apps 1-2"),
            ("Stage 1-8", "Playing → Apps 3-4")
        ]
    );
    assert_eq!(
        p.receive_lines[1].opens,
        Some(Target::Value {
            of: ValueOf::Receive {
                device: "l".into(),
                output: 3
            }
        })
    );
    // The card is a fact, right after the model (the approved mockup's).
    assert_eq!(
        p.facts
            .iter()
            .take(2)
            .map(|f| (f.label.as_str(), f.value.as_str()))
            .collect::<Vec<_>>()[1],
        ("Card", "Virtual card, 2 in, 4 out")
    );
    assert_eq!(p.facts[0].label, "Model");
    let c = device_page(&m, &ds, "c").expect("Console");
    assert_eq!(c.located, "FOH Booth / Rack B");
    assert_eq!(c.location, "FOH Booth / Rack B");
}

fn at(ms: u64) -> anyway_control_face::wire::WireTime {
    anyway_control_face::wire::WireTime {
        negative: false,
        seconds: ms / 1000,
        nanoseconds: (ms % 1000) as u32 * 1_000_000,
        source: anyway_control_face::numbers::time_source::SYSTEM,
    }
}

#[test]
fn who_made_a_change_is_said_with_how_it_came_and_from_where() {
    use anyway_control_face::wire::SourceEntry;
    let said = |kind, via, peer: &str| {
        super::source_text(&SourceEntry {
            kind,
            via,
            peer: peer.into(),
            ..SourceEntry::default()
        })
    };
    assert_eq!(said(2, 2, "192.0.2.7:4000"), "anonymous 192.0.2.7");
    assert_eq!(said(2, 1, "[2001:db8::9]:4000"), "anonymous 2001:db8::9");
    assert_eq!(said(2, 5, "192.0.2.99:4000"), "NMOS 192.0.2.99");
    assert_eq!(said(2, 5, ""), "NMOS, scheduled");
    assert_eq!(said(0, 0, ""), "the device");
}

#[test]
fn the_devices_history_is_listed_newest_first_each_line_about_its_endpoint() {
    use anyway_control_face::wire::{HistoryEntry, SourceEntry};
    let src = SourceEntry {
        kind: 2,
        via: 2,
        peer: "192.0.2.50:5000".into(),
        ..SourceEntry::default()
    };
    let line = |seq: u64, ms: u64, endpoint: u32, text: &str, source: &SourceEntry| HistoryEntry {
        seq,
        time: at(ms),
        endpoint,
        line: text.into(),
        source: source.clone(),
    };
    let mut d = desk();
    d.history = vec![
        line(9, 9000, 1, "renamed", &src),
        line(8, 8000, 2, "added", &src),
        line(7, 7000, 0, "engine started", &SourceEntry::default()),
        // A source with a name is said by it; an endpoint gone by its number; a kind not in the
        // register by its number.
        line(
            6,
            0,
            7,
            "removed",
            &SourceEntry {
                name: "Console".into(),
                ..src.clone()
            },
        ),
        line(
            5,
            5000,
            0,
            "x",
            &SourceEntry {
                kind: 9,
                ..SourceEntry::default()
            },
        ),
    ];
    let p = page(d);
    assert_eq!(
        p.history
            .iter()
            .map(|h| (h.about.as_str(), h.text.as_str(), h.who.as_str()))
            .collect::<Vec<_>>(),
        [
            ("Desk", "renamed", "anonymous 192.0.2.50"),
            ("Stage", "added", "anonymous 192.0.2.50"),
            ("engine", "engine started", "the device"),
            ("endpoint 7", "removed", "Console"),
            ("engine", "x", "source 9"),
        ]
    );
    assert_eq!(
        p.history
            .iter()
            .map(|h| (h.seq, h.time))
            .collect::<Vec<_>>(),
        [(9, 9000), (8, 8000), (7, 7000), (6, 0), (5, 5000)]
    );
}

#[test]
fn a_device_pages_clock_is_its_rows_its_settings_its_health_and_its_last_seconds() {
    use anyway_control_face::numbers::clock_known as k;
    use anyway_control_face::wire::{ClockEntry, ClockPointEntry, DeviceClockEntry, HealthEntry};
    let clock = |priority1: u8| DeviceClockEntry {
        clock: ClockEntry {
            domain: 5,
            role: 2,
            locked: true,
            known: k::OWN_IDENTITY | k::OWN_DATASET | k::LEADER_IDENTITY,
            leader_identity: "02-00-00-FF-FE-00-00-0A".into(),
            own_identity: "02-00-00-FF-FE-00-00-01".into(),
            own_priority1: 250,
            own_priority2: 128,
            own_class: 248,
            own_accuracy: 0xfe,
            own_variance: 0xffff,
            ..ClockEntry::default()
        },
        priority1,
        priority2: 7,
        never_lead: true,
    };
    let mut d = desk();
    d.clock = Some(clock(1));
    d.health = Some(HealthEntry {
        known: 1,
        path_delay_ns: 31_000,
        leader_changes: 2,
        ..HealthEntry::default()
    });
    d.clock_history = vec![ClockPointEntry {
        role: 2,
        locked: true,
        known: 2,
        path_delay_ns: 12_000,
        ..ClockPointEntry::default()
    }];
    let p = page(d.clone());
    assert!(p.clock.settable);
    assert_eq!(p.clock.role, "primary");
    assert_eq!(
        p.clock
            .rows
            .iter()
            .map(|r| r.label.as_str())
            .collect::<Vec<_>>(),
        [
            "Clock",
            "Follows",
            "Offset",
            "Jitter",
            "Steadiness",
            "Timestamping",
            "Role",
            "Rank",
            "Quality",
            "Domain",
            "Priority2",
            "Never lead",
            "Path delay",
            "Jitter, last minute",
            "Leader changes",
            "Last 1 s",
            "Path delay, last 1 s",
            "Jitter, last 1 s",
        ]
    );
    let row = |p: &DevicePage, label: &str| {
        p.clock
            .rows
            .iter()
            .find(|r| r.label == label)
            .map(|r| r.value.clone())
    };
    // The role not yet in force says so; once in force, the select above says it alone.
    assert!(row(&p, "Role")
        .unwrap()
        .starts_with("pinned primary; its clock still announces priority1 250"));
    assert_eq!(
        row(&p, "Rank").as_deref(),
        Some("1 of 1 clocks seen in domain 5")
    );
    assert_eq!(row(&p, "Domain").as_deref(), Some("5"));
    assert_eq!(row(&p, "Priority2").as_deref(), Some("7"));
    assert_eq!(row(&p, "Never lead").as_deref(), Some("yes"));
    assert_eq!(row(&p, "Path delay").as_deref(), Some("31.0 µs"));
    assert_eq!(
        row(&p, "Path delay, last 1 s").as_deref(),
        Some("12.0 µs to 12.0 µs")
    );
    let mut auto = d.clone();
    auto.clock = Some(clock(250));
    let a = page(auto);
    assert_eq!((a.clock.role, row(&a, "Role")), ("auto", None));
    // A viewer may not set it; a device without the engine object (Anyway Clock) has no health.
    let mut viewer = d.clone();
    viewer.access = Some(Access {
        role: 1,
        locked: false,
    });
    assert!(!page(viewer).clock.settable);
    let mut bare = d.clone();
    bare.has_engine = Some(false);
    let b = page(bare);
    assert!(b.clock.settable);
    assert_eq!(row(&b, "Path delay"), None);
    // A clock the device does not report, and one not reachable.
    let mut unsupported = d.clone();
    unsupported.unsupported = vec!["clock".into(), "health".into()];
    let u = page(unsupported);
    assert_eq!(
        row(&u, "Clock").as_deref(),
        Some("unknown (not reported by this device)")
    );
    assert_eq!(
        row(&u, "Path delay").as_deref(),
        Some("unknown (not reported by this engine)")
    );
    let mut lost = d;
    lost.reachable = false;
    let l = page(lost);
    assert!(!l.clock.settable);
    assert_eq!(row(&l, "Domain"), None);
    assert_eq!(row(&l, "Clock").as_deref(), Some("unknown (not reachable)"));
}

/// A newer engine may say a state this page has no words for: it is shown by its number and as a
/// problem, never as fine nor as switched off.
#[test]
fn a_state_with_no_words_here_is_shown_by_its_number_and_as_a_problem() {
    for n in [13, 40, 255] {
        let mut e = desk();
        for s in &mut e.states {
            s.fine = n;
        }
        for s in &mut e.send_states {
            s.fine = n;
        }
        let d = page(e.clone());
        let r = &d.receives[0];
        assert!(r.problem && r.on, "{n}: {r:?}");
        assert_eq!(r.words, "No sound arriving");
        let sub = crate::view::subscriptions_of(&e).remove(0);
        let st = crate::view::status::sub_status(&e, &sub);
        assert_eq!(st.reason, format!("state {n}"));
        assert_eq!(st.kind, StatusKind::NoSound);
        let s = &d.sends[0];
        assert!(s.problem && s.on, "{n}: {s:?}");
        assert_eq!(s.words, format!("State {}", n));
    }
}

/// A device with no page says what it is: never reached, being read, no engine, Dante, gone.
#[cfg(feature = "phone")]
#[test]
fn a_device_with_no_page_says_why() {
    use anyway_control_face::wire::FoundDeviceEntry;
    let mut finder = engine("e", "Engine");
    finder.devices_found.push(FoundDeviceEntry {
        name: "Stage box".into(),
        address: "192.0.2.40".into(),
        caps: 1 << anyway_control_face::numbers::caps::DANTE_FOUND,
        ..FoundDeviceEntry::default()
    });
    let never = Device {
        id: "192.0.2.7:65032".into(),
        ..Device::default()
    };
    let reading = Device {
        id: "192.0.2.8:65032".into(),
        reachable: true,
        name: "Rack".into(),
        ..Device::default()
    };
    let ds = vec![finder, aes70("192.0.2.9:65032", "Amp"), never, reading];
    let said = |id: &str| no_page(&ds, id).map(|p| (p.kind, p.words));
    assert_eq!(said("e"), None);
    assert_eq!(
        said("192.0.2.9:65032"),
        Some((
            NoPageKind::NotEngine,
            "Amp is an AES70 device, not an Anyway engine: it has no page here".into()
        ))
    );
    assert_eq!(
        said("192.0.2.7:65032"),
        Some((
            NoPageKind::NotReached,
            "192.0.2.7:65032 has not answered yet".into()
        ))
    );
    assert_eq!(
        said("192.0.2.8:65032"),
        Some((NoPageKind::BeingRead, "Rack is being read".into()))
    );
    assert_eq!(
        said("dante:192.0.2.40"),
        Some((
            NoPageKind::Dante,
            "Stage box is a Dante device: it is set up in Dante Controller".into()
        ))
    );
    assert_eq!(
        said("gone"),
        Some((NoPageKind::Gone, "This device is gone".into()))
    );
}

/// A send is known to be heard by nobody when it is off and no engine receives it, every one read.
#[test]
fn a_send_is_silent_only_when_that_is_sure() {
    let silent = |ds: &[Device]| {
        let m = crate::view::matrix::matrix(ds, &Default::default());
        device_page(&m, ds, "s").unwrap().sends[0].silent
    };
    let mut ds = two_engines_one_route();
    let sender = ds.iter().position(|d| d.id == "s").unwrap();
    assert!(!silent(&ds), "on, and received");
    ds[sender].send_states[0].fine = 0;
    assert!(!silent(&ds), "off, and received: heard again once it is on");
    ds[1 - sender].endpoints.as_mut().unwrap().pop();
    assert!(silent(&ds));
    // Another AES70 device receives nothing by our names; an engine not read may.
    ds.push(aes70("x", "Amp"));
    assert!(silent(&ds));
    let mut late = ds.clone();
    late[2].engine = None;
    assert!(!silent(&late));
    for change in [
        (|d| d.reachable = false) as fn(&mut Device),
        |d| d.endpoints = None,
        |d| d.endpoints_stale = true,
    ] {
        let mut x = ds.clone();
        change(&mut x[1 - sender]);
        assert!(!silent(&x));
    }
    ds[sender].send_states[0].fine = 1;
    assert!(!silent(&ds), "on: anything may receive it");
    ds[sender].send_states.clear();
    assert!(!silent(&ds), "its state is not known");
}

/// Each sound device's outputs apart, the Speakers with what they are now; the card's count is its
/// own, which is what a person sets.
#[test]
fn a_computers_other_outputs_are_groups_on_its_page() {
    let ds = [with_outputs("b", 1)];
    let m = matrix(&ds, &MatrixOptions::default());
    let page = device_page(&m, &ds, "b").unwrap();
    let groups = page.output_groups.iter();
    let groups: Vec<(&str, usize)> = groups.map(|g| (g.kind.as_str(), g.ports.len())).collect();
    let want = [
        ("Apps", 2),
        ("Speakers: now Laptop", 2),
        ("USB", 2),
        ("TV", 2),
    ];
    assert_eq!(groups, want);
    assert_eq!(page.card, "Virtual card, 0 in, 2 out");
}

/// A computer with several sound devices: a person reads 1 and 2 in each, never the engine's own
/// numbers, and a name only where it says more than the number under the group's name.
#[cfg(feature = "phone")]
#[test]
fn each_group_of_outputs_is_numbered_from_one() {
    let p = page(with_outputs("b", 1));
    let shown = |g: &PortGroup| -> Vec<(u16, String)> {
        g.shown.iter().map(|p| (p.n, p.name.clone())).collect()
    };
    let bare = vec![(1, String::new()), (2, String::new())];
    assert_eq!(shown(&p.output_groups[0]), bare, "Out 1, Out 2");
    assert_eq!(shown(&p.output_groups[1]), bare, "Speakers 1, Speakers 2");
    // Whose names were given by a person: they stay.
    let given = p.output_groups.iter().find(|g| g.ports[0].name == "Lobby");
    assert_eq!(shown(given.unwrap())[0], (1, "Lobby".to_string()));
    assert_eq!(p.output_groups[1].shown[0].index, 257, "what a save names");
    assert_eq!(p.receive_lines[0].words, "Playing → Speakers 1, USB 2");
    // Names of its own on the card, and one that a person called by a number.
    let named = page(with_ports(engine("c", "Desk"), ports3()));
    let inputs = shown(&named.input_groups[0]);
    assert_eq!(
        inputs,
        [(1, "Mic".into()), (2, String::new()), (3, String::new())]
    );
    let two = vec![out_named(1, "2"), out(2)];
    let two = page(with_ports(engine("c", "Desk"), two));
    assert_eq!(
        shown(&two.output_groups[0]),
        [(1, "2".into()), (2, "Out 2".into())]
    );
}

/// What is not known has no line of its own on the phone.
#[cfg(feature = "phone")]
#[test]
fn a_fact_not_known_is_left_out() {
    let facts = told(page(engine("c", "Desk")).facts);
    assert!(facts.iter().all(|f| f.value != NONE), "{facts:?}");
    assert!(facts.iter().any(|f| f.label == "Address"));
}

/// Channel by channel, for the phone: a channel says every output that plays it, an output what
/// it plays, and one with nothing says so; each has the matrix's key, by which its level comes.
#[cfg(feature = "phone")]
#[test]
fn each_channel_says_where_it_goes_and_each_output_what_it_plays() {
    let mut amp = with(
        with_ports(engine("ws://192.0.2.11:65001/", "Amp"), ports3()),
        vec![sub(3, "Desk", vec![to_output(1, 2)])],
    );
    amp.states = vec![state(3, 3, "Desk")];
    let ds = [desk(), amp];
    let m = matrix(&ds, &MatrixOptions::default());
    let said = |l: &[channels::PageChannel]| -> Vec<(u16, String, String)> {
        let one = |c: &channels::PageChannel| (c.n, c.name.clone(), c.words.clone());
        l.iter().map(one).collect()
    };
    let of = |n: u16, name: &str, words: &str| (n, name.to_string(), words.to_string());
    let p = device_page(&m, &ds, KEY).unwrap();
    assert_eq!(
        said(&p.sent),
        [
            of(1, "Mic", "→ Amp Speakers R"),
            of(2, "In 2", "Not routed")
        ]
    );
    assert_eq!((p.sent[0].mark.is_some(), p.sent[1].mark), (true, None));
    let a = device_page(&m, &ds, "ws://192.0.2.11:65001/").unwrap();
    assert_eq!(a.sent, []);
    assert_eq!(
        said(&a.played),
        [
            of(1, "Speakers L", "No source"),
            of(2, "Speakers R", "Desk · Mic")
        ]
    );
    // The keys are the matrix's: the route is found by them.
    assert!(m.route(&p.sent[0].key, &a.played[1].key).is_some());
    assert_eq!(
        (&a.played[0].opens, a.played[1].opens.is_some()),
        (&None, true)
    );
}

/// Two receivers are named and the others counted; the worst of the routes is said.
#[cfg(feature = "phone")]
#[test]
fn a_channel_with_many_receivers_names_two_and_says_the_worst() {
    let amp = |n: u8, fine: u8| {
        let id = format!("ws://192.0.2.{n}:65001/");
        let mut d = with(
            with_ports(engine(&id, &format!("Amp {n}")), ports3()),
            vec![sub(3, "Desk", vec![to_output(1, 1)])],
        );
        d.states = vec![state(3, fine, "Desk")];
        d
    };
    let ds = [desk(), amp(11, 3), amp(12, 3), amp(13, 3), amp(14, 3)];
    let m = matrix(&ds, &MatrixOptions::default());
    let p = device_page(&m, &ds, KEY).unwrap();
    let words = &p.sent[0].words;
    assert!(
        words.starts_with("→ Amp 11 Speakers L, Amp 12 Speakers L and 2 more"),
        "{words}"
    );
    let routes = p.sent[0].mark.unwrap().severity();
    let col = |d: &DevicePage| d.played[0].mark.unwrap().severity();
    let worst = ds[1..]
        .iter()
        .map(|d| col(&device_page(&m, &ds, &d.id).unwrap()));
    assert_eq!(Some(routes), worst.max());
}

/// The clock in a few words, for the phone; with the leader's name while it follows one, and
/// nothing of a device that does not answer.
#[cfg(feature = "phone")]
#[test]
fn the_clock_is_said_in_a_few_words() {
    use anyway_control_face::numbers::{clock_known as known, clock_role as role};
    use anyway_control_face::wire::{ClockEntry, DeviceClockEntry};
    let leading = "00-00-5E-FF-FE-00-53-01";
    let clock = |role: u8, locked: bool| DeviceClockEntry {
        clock: ClockEntry {
            role,
            locked,
            known: known::OWN_IDENTITY | known::LEADER_IDENTITY,
            leader_identity: leading.into(),
            own_identity: "00-00-5E-FF-FE-00-53-02".into(),
            ..ClockEntry::default()
        },
        ..DeviceClockEntry::default()
    };
    let said_with = |c: Option<DeviceClockEntry>, reachable: bool, known_there: u16| {
        let mut d = desk();
        (d.clock, d.reachable) = (c, reachable);
        let mut lead = engine("ws://192.0.2.11:65001/", "Satellite clock");
        let mut its = clock(role::LEADING, true);
        its.clock.own_identity = leading.into();
        its.clock.known |= known_there;
        lead.clock = Some(its);
        let ds = [d, lead];
        let m = matrix(&ds, &MatrixOptions::default());
        let p = device_page(&m, &ds, KEY).unwrap();
        (p.clock_short, p.clock_line)
    };
    let said = |c, reachable| said_with(c, reachable, known::OWN_DATASET);
    let of = |a: &str, b: &str| (a.to_string(), b.to_string());
    // A leader of no known name is not said by its number.
    assert_eq!(
        said_with(Some(clock(role::FOLLOWING, true)), true, 0),
        of("PTP locked", "PTP locked")
    );
    assert_eq!(
        said(Some(clock(role::FOLLOWING, true)), true),
        of("PTP locked", "PTP locked · Satellite clock")
    );
    assert_eq!(
        said(Some(clock(role::FOLLOWING, false)), true).0,
        "PTP not locked"
    );
    assert_eq!(
        said(Some(clock(role::LEADING, true)), true),
        of("PTP leader", "PTP leader")
    );
    assert_eq!(said(Some(clock(role::NONE, false)), true).0, "No PTP");
    assert_eq!(said(Some(clock(role::FOLLOWING, true)), false), of("", ""));
    assert_eq!(said(None, true), of("", ""));
}

/// The input's delay is a fact after the card; a device that does not say it has no such line.
#[test]
fn a_devices_page_says_its_inputs_delay() {
    use anyway_control_face::wire::LatencyEntry;
    let with = |kind, us| {
        let mut d = desk();
        d.latencies = vec![LatencyEntry {
            endpoint: 1,
            kind,
            us,
        }];
        page(d)
    };
    let d = with(latency_kind::INPUT, 12_000);
    assert_eq!(value(&d, "Input delay"), "12 ms");
    assert_eq!(d.facts[1].label, "Card");
    assert_eq!(d.facts[2].label, "Input delay");
    let d = with(latency_kind::INPUT, 12_500);
    assert_eq!(value(&d, "Input delay"), "12.5 ms");
    // A receiver's is no input's.
    let d = with(latency_kind::LINK_OFFSET, 12_000);
    assert!(fact(&d, "Input delay").is_none());
    assert!(fact(&page(desk()), "Input delay").is_none());
}

/// A send's description is the engine's, to the letter, and nothing while the send is not open.
#[test]
fn a_send_has_its_description_while_it_is_open() {
    let mut e = send(1, "Console mix", &[1]);
    let sdp = "v=0\r\ns=Console mix\r\n";
    let of = |e: &OcaMediaStreamEndpoint| {
        let mut d = engine("ws://192.0.2.10:8080/", "Console");
        d.endpoints = Some(vec![e.clone()]);
        page(d).sends[0].sdp.clone()
    };
    let to = "239.69.1.2:5004";
    e.adaptation_data = adaptation::write_send("Console mix", "1", to, Some(sdp));
    assert_eq!(of(&e), sdp);
    e.adaptation_data = adaptation::write_send("Console mix", "1", to, None);
    assert_eq!(of(&e), "");
}

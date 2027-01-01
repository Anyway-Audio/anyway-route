// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

//! The routing page's cases (`page/tests/view.test.mjs`, "routing, one channel at a time", and
//! `page/tests/device.test.mjs`, the virtual card's missing ports and redundant sets), each with
//! the same fixtures and the same expected calls, so that the phone and the page make the same
//! change for the same pick. Each test names the page test it ports.

use super::fixtures::*;
use super::*;
use crate::patch::MapEntry;
use anyway_control_device::model::OcaMediaStreamCastMode;
use anyway_control_device::model::OcaMediaStreamEndpointState as EpState;
use anyway_control_device::model::OcaStatus as Status;

/// The page's `ops(plan)`: each call's method and its first argument ("new" for an endpoint
/// added).
fn ops(plan: &Plan) -> Vec<(&'static str, String)> {
    plan.as_ref()
        .expect("a plan")
        .iter()
        .map(|c| match c {
            Call::SetMap { id, .. } => ("SetEndpointChannelMap", id.to_string()),
            Call::Add { .. } => ("AddEndpoint", "new".to_string()),
            Call::Delete { id } => ("DeleteEndpoint", id.to_string()),
            Call::Start { id } => ("ApplyEndpointCommand", id.to_string()),
            Call::DanteRoute { channel, .. } => ("SetDanteRoute", channel.to_string()),
        })
        .collect()
}

fn err(plan: Plan) -> String {
    plan.expect_err("an error")
}

// --- view.test.mjs, "routing, one channel at a time"

/// "a route to an engine with no subscription to the stream adds one, with that channel
/// alone, turned on"
#[test]
fn a_route_to_an_engine_without_the_stream_adds_a_subscription() {
    let p = with(engine("a", "A"), vec![send(1, "A", &[1, 2])]);
    let plan = route_plan(&p, ("Desk PC", ""), 2, 1, true).unwrap();
    assert_eq!(plan.len(), 1);
    let Call::Add { endpoint } = &plan[0] else {
        panic!("{plan:?}")
    };
    assert_eq!(endpoint.direction, OcaIODirection::Input);
    assert_eq!(endpoint.channel_map.0, vec![to_output(2, 1)]);
    assert_eq!(
        parse_adaptation(&endpoint.adaptation_data),
        Some(Named {
            name: "Desk PC".into(),
            destination: String::new()
        })
    );
    // The page's streamAdaptation, byte for byte.
    assert_eq!(
        endpoint.adaptation_data,
        b"anyway-route-stream 1\nname: Desk PC\n".to_vec()
    );
}

/// "a route from a stream the engine has already joins its subscription's map"
#[test]
fn a_route_from_a_stream_already_had_joins_its_map() {
    let p = with_ports(
        with(
            engine("a", "A"),
            vec![sub(2, "Desk", vec![to_output(1, 1)])],
        ),
        vec![out(1), out(2), out(3)],
    );
    assert_eq!(
        route_plan(&p, ("Desk", ""), 2, 3, true).unwrap(),
        vec![Call::SetMap {
            id: 2,
            map: vec![to_output(1, 1), to_output(2, 3)],
            kept: vec![],
        }]
    );
    // A turned-off one is turned on too.
    let mut off = p.clone();
    off.states = vec![state(2, 0, "Desk")];
    assert_eq!(
        ops(&route_plan(&off, ("Desk", ""), 2, 3, true)),
        vec![
            ("SetEndpointChannelMap", "2".into()),
            ("ApplyEndpointCommand", "2".into())
        ]
    );
}

/// "a route to an output another stream plays takes it: the other loses it, and is removed
/// when that was its last"
#[test]
fn a_route_takes_an_output_from_another_stream() {
    let p = with_ports(
        with(
            engine("a", "A"),
            vec![
                sub(2, "Old", vec![to_output(1, 1), to_output(2, 2)]),
                sub(3, "Lone", vec![to_output(1, 3)]),
            ],
        ),
        vec![out(1), out(2), out(3)],
    );
    let plan = route_plan(&p, ("New", ""), 1, 1, true);
    // The new route first, so the output is silent no longer than the engine takes.
    assert_eq!(
        ops(&plan),
        vec![
            ("AddEndpoint", "new".into()),
            ("SetEndpointChannelMap", "2".into())
        ]
    );
    assert_eq!(
        plan.unwrap()[1],
        Call::SetMap {
            id: 2,
            map: vec![to_output(2, 2)],
            kept: vec![],
        }
    );
    assert_eq!(
        ops(&route_plan(&p, ("New", ""), 1, 3, true)),
        vec![
            ("AddEndpoint", "new".into()),
            ("DeleteEndpoint", "3".into())
        ]
    );
    // Another channel of the same stream on that output: its own map changes, nothing else.
    assert_eq!(
        route_plan(&p, ("Old", ""), 2, 1, true).unwrap(),
        vec![Call::SetMap {
            id: 2,
            map: vec![to_output(2, 2), to_output(2, 1)],
            kept: vec![],
        }]
    );
    // Already so: nothing to do.
    assert_eq!(route_plan(&p, ("Old", ""), 1, 1, true).unwrap(), vec![]);
}

/// "a route turned off takes its entry out, and removes a subscription left with no output"
#[test]
fn a_route_turned_off_takes_its_entry_out() {
    let p = with_ports(
        with(
            engine("a", "A"),
            vec![
                sub(2, "Desk", stereo()),
                sub(3, "Lone", vec![to_output(1, 3)]),
            ],
        ),
        vec![out(1), out(2), out(3)],
    );
    assert_eq!(
        route_plan(&p, ("Desk", ""), 1, 1, false).unwrap(),
        vec![Call::SetMap {
            id: 2,
            map: vec![to_output(2, 2)],
            kept: vec![],
        }]
    );
    assert_eq!(
        route_plan(&p, ("Lone", ""), 1, 3, false).unwrap(),
        vec![Call::Delete { id: 3 }]
    );
    assert!(err(route_plan(&p, ("Desk", ""), 2, 1, false)).contains("not there"));
}

/// "of two paths, the first is planned for, and a two-path subscription keeps its second path"
#[test]
fn of_two_paths_the_first_is_planned_for() {
    let p = with(
        engine("a", "A"),
        vec![
            sub_in_set(2, "Two", stereo(), 4),
            sub_in_set(3, "Two", stereo(), 4),
        ],
    );
    assert_eq!(
        route_plan(&p, ("Two", ""), 1, 2, true).unwrap(),
        vec![Call::SetMap {
            id: 2,
            map: vec![to_output(1, 1), to_output(1, 2)],
            kept: vec![],
        }]
    );
}

/// "a two-path subscription is changed and removed by its first path's ID, both paths with it"
#[test]
fn a_two_path_subscription_is_removed_by_its_first_path() {
    let p = with(
        engine("a", "A"),
        vec![
            sub_in_set(2, "Two", vec![to_output(1, 1)], 4),
            sub_in_set(3, "Two", vec![to_output(1, 1)], 4),
        ],
    );
    assert_eq!(
        route_plan(&p, ("Two", ""), 1, 1, false).unwrap(),
        vec![Call::Delete { id: 2 }]
    );
    assert_eq!(
        ops(&route_plan(&p, ("Other", ""), 1, 1, true)),
        vec![
            ("AddEndpoint", "new".into()),
            ("DeleteEndpoint", "2".into())
        ]
    );
}

/// "an engine not read yet, or being read again, is not planned for"
#[test]
fn an_engine_not_read_is_not_planned_for() {
    let mut p = engine("a", "A");
    p.endpoints = None;
    assert!(err(route_plan(&p, ("S", ""), 1, 1, true)).contains("not been read yet"));
    assert!(err(pick_plan(&p, 1, 1, 1)).contains("not been read yet"));
    let mut stale = with(engine("a", "A"), vec![sub(2, "Old", stereo())]);
    stale.endpoints_stale = true;
    assert!(err(route_plan(&stale, ("S", ""), 1, 1, true)).contains("being read again"));
    assert!(err(pick_plan(&stale, 1, 1, 1)).contains("being read again"));
}

/// "a route the engine would refuse is not tried"
#[test]
fn a_route_the_engine_would_refuse_is_not_tried() {
    let p = engine("a", "A");
    assert!(err(route_plan(&p, ("a\tb", ""), 1, 1, true)).contains("control character"));
    assert!(err(route_plan(&p, ("S", ""), 1, 3, true)).contains("no such output"));
    assert!(err(route_plan(&p, ("S", ""), 0, 1, true)).contains("no such channel"));
    assert!(err(route_plan(&p, ("S", ""), 65, 1, true)).contains("no such channel"));
    assert!(err(route_plan(&p, ("  ", ""), 1, 1, true)).contains("no name"));
    // 256 bytes: 128 two-byte characters.
    let long: String = "é".repeat(128);
    assert!(err(route_plan(&p, (&long, ""), 1, 1, true)).contains("longer than 255 bytes"));
    // 255 bytes is still a name: 127 two-byte characters and one more byte.
    assert!(route_plan(&p, (&format!("{}x", "é".repeat(127)), ""), 1, 1, true).is_ok());
}

/// "a route leaves subscriptions that play on no output alone: the page cannot tell whose
/// they are"
#[test]
fn a_route_leaves_subscriptions_on_no_output_alone() {
    let p = with(
        engine("a", "A"),
        vec![sub(5, "Stray", vec![]), sub(6, "New", vec![])],
    );
    // One to the same stream with no output yet is joined, not doubled.
    assert_eq!(
        ops(&route_plan(&p, ("New", ""), 1, 1, true)),
        vec![("SetEndpointChannelMap", "6".into())]
    );
    assert_eq!(
        ops(&route_plan(&p, ("Other", ""), 1, 1, true)),
        vec![("AddEndpoint", "new".into())]
    );
}

/// "an input picked for a send's channel replaces the one it carried; one past the last adds a
/// channel"
#[test]
fn an_input_picked_replaces_the_one_carried() {
    let p = with(engine("a", "A"), vec![send(1, "A", &[1, 2])]);
    assert_eq!(
        pick_plan(&p, 1, 2, 1).unwrap(),
        vec![Call::SetMap {
            id: 1,
            map: vec![from_input(1, 1), from_input(2, 1)],
            kept: vec![],
        }]
    );
    assert_eq!(
        pick_plan(&p, 1, 3, 2).unwrap(),
        vec![Call::SetMap {
            id: 1,
            map: vec![from_input(1, 1), from_input(2, 2), from_input(3, 2)],
            kept: vec![],
        }]
    );
    assert_eq!(pick_plan(&p, 1, 1, 1).unwrap(), vec![]);
    assert!(err(pick_plan(&p, 1, 4, 1)).contains("no such channel"));
    assert!(err(pick_plan(&p, 1, 0, 1)).contains("no such channel"));
    assert!(err(pick_plan(&p, 1, 1, 3)).contains("no such input"));
    assert!(err(pick_plan(&p, 9, 1, 1)).contains("send is gone"));
    let full = with(
        engine("a", "A"),
        vec![send(1, "A", &[1, 2, 1, 2, 1, 2, 1, 2])],
    );
    assert!(err(pick_plan(&full, 1, 9, 1)).contains("at most 8"));
}

#[test]
fn a_channel_without_an_input_keeps_its_number() {
    let p = with(engine("a", "A"), vec![send(1, "A", &[1, 2])]);
    let set = |map| {
        vec![Call::SetMap {
            id: 1,
            map,
            kept: vec![],
        }]
    };
    assert_eq!(
        pick_plan(&p, 1, 1, 0).unwrap(),
        set(vec![from_input(2, 2)])
    );
    // The map leaves channel 1 out: channel 2 is still channel 2, and the send still has two.
    let mut gap = send(1, "A", &[1, 2]);
    gap.channel_map.0.remove(0);
    let p = with(engine("a", "A"), vec![gap]);
    assert_eq!(sends_of(&p)[0].inputs, vec![0, 2]);
    assert_eq!(pick_plan(&p, 1, 1, 0).unwrap(), vec![]);
    assert_eq!(
        pick_plan(&p, 1, 1, 1).unwrap(),
        set(vec![from_input(1, 1), from_input(2, 2)])
    );
    assert_eq!(
        pick_plan(&p, 1, 3, 1).unwrap(),
        set(vec![from_input(2, 2), from_input(3, 1)])
    );
    assert!(err(pick_plan(&p, 1, 2, 0)).contains("at least one channel"));
    assert_eq!(send_picks(&p)[0].current, None);
}

// --- device.test.mjs

/// device.test.mjs's engine: Desk, PORTS (two outputs, inputs Mic, 2, 3), Stage subscribed on
/// 1 and 2, send Desk on inputs 1 and 2.
fn desk() -> Device {
    Device {
        id: "192.0.2.10:65000".into(),
        reachable: true,
        engine: Some(true),
        name: "Desk".into(),
        ports: Some(vec![
            out_named(1, "Speakers L"),
            out_named(2, "Speakers R"),
            port(OcaIODirection::Input, 1, "Mic"),
            inp(2),
            inp(3),
        ]),
        endpoints: Some(vec![
            sub(2, "Stage", vec![to_output(1, 1), to_output(2, 2)]),
            send(1, "Desk", &[1, 2]),
        ]),
        states: vec![StateEntry {
            delay_ms: 3.25,
            ..state(2, 3, "Stage")
        }],
        send_states: vec![SendStateEntry {
            endpoint: 1,
            fine: 1,
            name: "Desk".into(),
            destination: "239.69.1.2:5004".into(),
            ..SendStateEntry::default()
        }],
        ..Device::default()
    }
}

/// "a new subscription gets a redundant set of its own, so a second path needs no remake"
#[test]
fn a_new_subscription_gets_a_set_of_its_own() {
    let mut p = desk();
    p.endpoints = Some(vec![
        sub_in_set(2, "Stage", vec![to_output(1, 1)], 1),
        send(1, "Desk", &[1]),
    ]);
    assert_eq!(free_set_id(&p), 2);
    let plan = route_plan(&p, ("Other", ""), 1, 2, true).unwrap();
    let add = plan
        .iter()
        .find_map(|c| match c {
            Call::Add { endpoint } => Some(endpoint),
            _ => None,
        })
        .expect("an AddEndpoint");
    assert_eq!(add.redundant_set_id, 2);
    assert_eq!(new_subscription("x", vec![], 0).redundant_set_id, 0);
}

/// "a route on an output taken away is kept, missing: said in the device view and kept through
/// an edit" (the virtual card: Stage plays channel 2 on output 3, which the card no longer has)
#[test]
fn a_route_on_an_output_taken_away_is_kept() {
    let mut p = desk();
    p.endpoints = Some(vec![
        sub(2, "Stage", vec![to_output(1, 1), to_output(2, 3)]),
        send(1, "Desk", &[1, 5]),
    ]);
    // A route made beside it: the map given leaves output 3 out (the engine refuses a port it
    // has not), and the engine keeps it.
    assert_eq!(
        route_plan(&p, ("Stage", ""), 2, 2, true).unwrap(),
        vec![Call::SetMap {
            id: 2,
            map: vec![to_output(1, 1), to_output(2, 2)],
            kept: vec![to_output(2, 3)],
        }]
    );
    // The last route it plays turned off: the subscription stays, for the route kept.
    assert_eq!(
        route_plan(&p, ("Stage", ""), 1, 1, false).unwrap(),
        vec![Call::SetMap {
            id: 2,
            map: vec![],
            kept: vec![to_output(2, 3)],
        }]
    );
}

/// "a send or subscription with a channel on a port taken away: an edit that would be refused
/// is said, not sent"
#[test]
fn a_send_with_an_input_taken_away_is_said() {
    let mut p = desk();
    p.endpoints = Some(vec![
        sub(2, "Stage", vec![to_output(1, 1), to_output(2, 3)]),
        send(1, "Desk", &[1, 5]),
    ]);
    assert_eq!(
        err(pick_plan(&p, 1, 1, 2)),
        "channel 2 takes an input the card no longer has: give it back first, or pick that channel again"
    );
    // That channel itself can be picked again: the map given then names inputs it has.
    assert_eq!(
        pick_plan(&p, 1, 2, 3).unwrap(),
        vec![Call::SetMap {
            id: 1,
            map: vec![from_input(1, 1), from_input(2, 3)],
            kept: vec![],
        }]
    );
    // Two gone: neither can be picked alone.
    p.endpoints = Some(vec![send(1, "Desk", &[7, 5])]);
    assert_eq!(
        err(pick_plan(&p, 1, 1, 2)),
        "channel 2 takes an input the card no longer has: give it back first"
    );
    p.endpoints = Some(vec![send(1, "Desk", &[7, 5, 6])]);
    assert_eq!(
        err(pick_plan(&p, 1, 1, 2)),
        "channels 2, 3 take inputs the card no longer has: give them back first"
    );
}

// --- the phone list (page.mjs buildLists, optionsFor, currentRow)

#[test]
fn the_phone_list_offers_every_stream_and_shows_what_feeds_each_output() {
    let mut a = with(
        engine("192.0.2.1:65000", "A"),
        vec![sub(2, "Desk", vec![to_output(2, 1)])],
    );
    a.streams_seen = vec![
        seen("Desk", "239.69.0.1:5004", 2, "192.0.2.20"),
        seen("Kitchen", "239.69.0.2:5004", 1, "192.0.2.21"),
    ];
    let b = with(
        engine("192.0.2.2:65000", "B"),
        vec![send(1, "B out", &[1, 2])],
    );
    let mut b = b;
    b.send_states = vec![SendStateEntry {
        endpoint: 1,
        fine: 1,
        name: "B out".into(),
        destination: "239.69.0.3:5004".into(),
        ..SendStateEntry::default()
    }];
    let devices = vec![a, b];
    let d = detail(&devices, "192.0.2.1:65000").unwrap();
    assert_eq!(d.row.kind, DeviceKind::Engine);
    assert_eq!(
        d.outputs
            .iter()
            .map(|o| o.label.as_str())
            .collect::<Vec<_>>(),
        ["Speakers L", "Speakers R"]
    );
    // The page's order: the streams engine B sends (an engine first), then those from other
    // addresses, by name.
    let groups: Vec<Vec<&str>> = d.outputs[0]
        .groups
        .iter()
        .map(|g| g.options.iter().map(|o| o.label.as_str()).collect())
        .collect();
    assert_eq!(
        groups,
        vec![
            vec!["B out 1", "B out 2"],
            vec!["Desk 1", "Desk 2"],
            vec!["Kitchen 1"]
        ]
    );
    assert_eq!(
        d.outputs[0].current,
        Some(FeedOption {
            stream: stream_key("Desk", "239.69.0.1:5004"),
            channel: 2,
            label: "Desk 2".into()
        })
    );
    assert_eq!(d.outputs[1].current, None);
    // The send picks: one per channel of each send, over the engine's inputs.
    let b = detail(&devices, "192.0.2.2:65000").unwrap();
    assert_eq!(
        b.sends,
        vec![
            SendPick {
                send: 1,
                send_name: "B out".into(),
                channel: 1,
                current: Some(1),
                inputs: vec![1, 2]
            },
            SendPick {
                send: 1,
                send_name: "B out".into(),
                channel: 2,
                current: Some(2),
                inputs: vec![1, 2]
            }
        ]
    );
}

#[test]
fn a_stream_no_engine_sees_is_offered_and_shown_as_feeding() {
    // view.test.mjs: a subscription to a stream no engine sees is listed under "Not found".
    let a = with(
        engine("192.0.2.1:65000", "A"),
        vec![sub(2, "Gone", vec![to_output(3, 2)])],
    );
    let devices = vec![a];
    let d = detail(&devices, "192.0.2.1:65000").unwrap();
    let g = &d.outputs[1].groups;
    assert_eq!(g.len(), 1);
    // Its channels run to the highest one played.
    assert_eq!(
        g[0].options
            .iter()
            .map(|o| o.label.as_str())
            .collect::<Vec<_>>(),
        ["Gone 1", "Gone 2", "Gone 3"]
    );
    assert_eq!(d.outputs[1].current.as_ref().unwrap().label, "Gone 3");
}

#[test]
fn of_two_streams_of_one_name_the_one_its_description_names_is_shown() {
    let mut e = sub(2, "Twin", vec![to_output(1, 1)]);
    e.adaptation_data = adaptation::write(&Adaptation {
        name: "Twin".into(),
        identity: None,
        sdp: Some(
            "v=0\r\no=- 1 1 IN IP4 192.0.2.30\r\ns=Twin\r\nc=IN IP4 239.69.0.9/32\r\nt=0 0\r\nm=audio 5004 RTP/AVP 96\r\n".into(),
        ),
    });
    let mut a = with(engine("192.0.2.1:65000", "A"), vec![e]);
    a.streams_seen = vec![
        seen("Twin", "239.69.0.8:5004", 2, "192.0.2.31"),
        seen("Twin", "239.69.0.9:5004", 2, "192.0.2.30"),
    ];
    let devices = vec![a];
    let d = detail(&devices, "192.0.2.1:65000").unwrap();
    assert_eq!(
        d.outputs[0].current.as_ref().unwrap().stream,
        stream_key("Twin", "239.69.0.9:5004")
    );
}

#[test]
fn a_pick_on_the_phone_list_is_the_page_s_route_plan() {
    // Picking a stream's channel for an output: routePlan(on); picking "—": routePlan(off) of
    // what fed it (feed_plan, from the same names).
    let a = with(
        engine("192.0.2.1:65000", "A"),
        vec![sub(2, "Desk", stereo())],
    );
    assert_eq!(
        route_plan(&a, ("Desk", ""), 2, 1, true).unwrap(),
        vec![Call::SetMap {
            id: 2,
            map: vec![to_output(2, 2), to_output(2, 1)],
            kept: vec![],
        }]
    );
    assert_eq!(
        route_plan(&a, ("Desk", ""), 2, 2, false).unwrap(),
        vec![Call::SetMap {
            id: 2,
            map: vec![to_output(1, 1)],
            kept: vec![],
        }]
    );
}

// --- the rows

#[test]
fn rows_say_kind_health_clock_and_reachability() {
    let mut a = engine("192.0.2.1:65000", "A");
    a.clock = Some(DeviceClockEntry {
        clock: anyway_control_face::wire::ClockEntry {
            role: clock_role::FOLLOWING,
            locked: true,
            ..Default::default()
        },
        priority1: 250,
        ..Default::default()
    });
    let mut b = engine("192.0.2.2:65000", "B");
    b.alerts = vec![AlertEntry {
        level: 1,
        text: "silence".into(),
        ..Default::default()
    }];
    b.devices_found = vec![
        FoundDeviceEntry {
            name: "AVIO 1".into(),
            address: "192.0.2.40".into(),
            caps: 1 << caps::DANTE_FOUND,
            ..Default::default()
        },
        FoundDeviceEntry {
            name: "Amp".into(),
            address: "192.0.2.41:65000".into(),
            ..Default::default()
        },
    ];
    let amp = Device {
        id: "192.0.2.41:65000".into(),
        reachable: true,
        engine: Some(false),
        name: "Amp".into(),
        ..Device::default()
    };
    let gone = Device {
        id: "192.0.2.42:65000".into(),
        found_name: "Far".into(),
        ..Device::default()
    };
    let devices = vec![a, b, amp, gone];
    let rows = rows(&devices);
    let r = |name: &str| rows.iter().find(|r| r.name == name).unwrap().clone();
    assert_eq!(rows.len(), 5);
    assert_eq!(r("A").health, Health::Fine);
    assert_eq!(
        (r("A").clock_role.as_str(), r("A").clock_state.as_str()),
        ("Auto", "Follower")
    );
    assert_eq!(r("B").health, Health::Attention);
    assert_eq!(r("AVIO 1").kind, DeviceKind::Dante);
    assert_eq!(r("AVIO 1").id, "dante:192.0.2.40");
    assert_eq!(r("Amp").kind, DeviceKind::Aes70);
    assert_eq!(r("Far").health, Health::Unknown);
    assert!(!r("Far").reachable);
    assert_eq!(
        aes70_found(&devices),
        vec![("192.0.2.41:65000".into(), "Amp".into())]
    );
    // A Dante device's detail has no pickers.
    let d = detail(&devices, "dante:192.0.2.40").unwrap();
    assert!(d.outputs.is_empty() && d.sends.is_empty());
    assert_eq!(detail(&devices, "nothing"), None);
    // An unreachable engine's detail has no pickers either.
    let mut off = devices.clone();
    off[0].reachable = false;
    assert!(detail(&off, "192.0.2.1:65000").unwrap().outputs.is_empty());
}

#[test]
fn names_from_the_network_come_through_as_they_are() {
    let long = "名".repeat(300);
    let devices = vec![
        engine("192.0.2.1:65000", &long),
        engine("192.0.2.2:65000", ""),
    ];
    let rows = rows(&devices);
    assert!(rows.iter().any(|r| r.name == long));
    // An empty name: the address, so the row is never blank (the app shows "(no name)" only
    // for an empty one).
    assert!(rows.iter().any(|r| r.name == "192.0.2.2:65000"));
}

#[test]
fn statuses_say_on_when_no_state_is_read() {
    let mut p = with(engine("a", "A"), vec![sub(2, "Desk", stereo())]);
    p.statuses = vec![(
        2,
        OcaMediaStreamEndpointStatus {
            state: EpState::NotReady,
            error_code: 0,
        },
    )];
    assert!(!subscriptions_of(&p)[0].on);
    assert_eq!(
        ops(&route_plan(&p, ("Desk", ""), 1, 2, true)),
        vec![
            ("SetEndpointChannelMap", "2".into()),
            ("ApplyEndpointCommand", "2".into())
        ]
    );
}

#[test]
fn adaptation_is_read_as_the_page_reads_it() {
    assert_eq!(
        parse_adaptation(b"cielo-stream 1\nname: Old\n")
            .unwrap()
            .name,
        "Old"
    );
    assert_eq!(parse_adaptation(b"anyway-route-send 1\nname: S\n"), None);
    assert_eq!(parse_adaptation(&[0xff]), None);
    let with_sdp = b"anyway-route-stream 1\nname: S\n\nv=0\r\nc=IN IP4 239.1.2.3/32\r\nm=audio 5004 RTP/AVP 96\r\nc=IN IP4 239.1.2.4\r\n";
    assert_eq!(
        parse_adaptation(with_sdp).unwrap().destination,
        "239.1.2.4:5004"
    );
}

#[test]
fn refusals_are_said_as_the_page_says_them() {
    assert_eq!(
        refusal_text(Status::Locked),
        "the engine's patch is pinned, or another controller has locked it"
    );
    assert_eq!(
        refusal_text(Status::BufferOverflow),
        "the engine has no room for another subscription"
    );
}

#[test]
fn fine_states_are_said_as_the_page_says_them() {
    use crate::resolve::Fine;
    // page.mjs FINE_WORDS, by fine number.
    let page = [
        (Fine::Disabled, "turned off"),
        (Fine::Missing, "the stream is not found on the network"),
        (Fine::Found, "the stream is found, not playing yet"),
        (Fine::Receiving, "playing"),
        (Fine::Conflict, "two sources on the network carry its name"),
        (Fine::FormatMismatch, "its format cannot be played here"),
        (Fine::NoOutputDevice, "this computer has no sound device"),
        (Fine::NoOutputs, "no outputs are given to it"),
    ];
    for (f, words) in page {
        assert_eq!(fine_text(f), words);
    }
}

#[test]
fn a_feed_pick_is_route_plan_on_and_nothing_is_route_plan_off_of_what_fed_it() {
    let a = with(
        engine("192.0.2.1:65000", "A"),
        vec![sub(2, "Desk", stereo())],
    );
    let devices = vec![a.clone()];
    let d = detail(&devices, "192.0.2.1:65000").unwrap();
    let current = d.outputs[0].current.clone().unwrap();
    // Nothing on output 1: Desk's channel 1 comes off it.
    assert_eq!(
        feed_plan(&devices, &a, 1, None).unwrap().unwrap(),
        vec![Call::SetMap {
            id: 2,
            map: vec![to_output(2, 2)],
            kept: vec![],
        }]
    );
    // What feeds it already: nothing to do.
    assert_eq!(
        feed_plan(&devices, &a, 1, Some(&current)).unwrap().unwrap(),
        vec![]
    );
    // An output nothing feeds, set to nothing: nothing to do.
    let b = with(engine("192.0.2.1:65000", "A"), vec![]);
    assert_eq!(
        feed_plan(std::slice::from_ref(&b), &b, 1, None)
            .unwrap()
            .unwrap(),
        vec![]
    );
    // Not an engine of the list given.
    assert!(feed_plan(&[], &a, 1, None).is_none());
}

// ---------------------------------------------------------------------
// Names, order and listening, for every controller (the phone's rules, one copy).

#[test]
fn a_name_is_shown_whole_or_as_no_name_when_blank() {
    assert_eq!(display_name("Stage left"), "Stage left");
    assert_eq!(display_name(" Booth "), " Booth ");
    assert_eq!(display_name(""), "(no name)");
    assert_eq!(display_name(" \t\n"), "(no name)");
    let long = "A".repeat(300);
    assert_eq!(display_name(&long), long);
}

#[test]
fn blank_is_what_the_page_trims_away() {
    // JavaScript's trim: its white space and line ends, U+FEFF included; U+0085 is not one.
    assert!(is_blank(""));
    assert!(is_blank(" \t\n\r\u{b}\u{c}\u{a0}\u{feff}\u{1680}\u{2000}\u{200a}\u{2028}\u{2029}\u{202f}\u{205f}\u{3000}"));
    assert!(!is_blank("\u{85}"));
    assert!(!is_blank("\u{200b}"));
    assert_eq!(display_name("\u{feff}"), "(no name)");
    if cfg!(feature = "phone") {
        // Not blank, but a control character: shown as one replaced.
        assert_eq!(display_name("\u{85}"), "\u{fffd}");
        // Not blank, but nothing left to show once its marks are dropped.
        assert_eq!(display_name("\u{200b}\u{200e}"), "(no name)");
    } else {
        assert_eq!(display_name("\u{85}"), "\u{85}");
    }
}

/// Names of any script, and emoji with their joiners and variation selectors, are shown as they
/// are: only controls, separators and the bidi controls are replaced.
#[test]
fn a_name_of_any_script_or_emoji_is_shown_as_it_is() {
    for name in [
        "👨\u{200d}👩\u{200d}👧\u{200d}👦 Family",
        "Stage ❤\u{fe0f}",
        "במה ראשית",
        "المسرح\u{200c}الرئيسي",
        "Booth\u{2060}A",
        "Bühne 👩\u{200d}🔧",
    ] {
        assert_eq!(display_name(name), name, "{name:?}");
    }
}

/// A direction mark in a Hebrew or Arabic name, or the zero width space of a Thai or Khmer
/// one, is dropped, not shown as U+FFFD: the name reads as it should, and cannot be turned
/// round by a mark.
#[cfg(feature = "phone")]
#[test]
fn a_names_direction_marks_and_zero_width_spaces_are_dropped() {
    for (name, shown) in [
        ("במה\u{200f} 2", "במה 2"),
        ("\u{200e}Stage A", "Stage A"),
        ("المسرح\u{61c} 1", "المسرح 1"),
        ("เวที\u{200b}หลัก", "เวทีหลัก"),
        ("ឆាក\u{200b}ធំ", "ឆាកធំ"),
    ] {
        assert_eq!(display_name(name), shown, "{name:?}");
    }
}

/// A name from the network cannot reorder or break the text it is shown in: its control,
/// line-breaking, bidi and format characters are replaced, wherever it is shown. Shown where
/// it asks for trust (the phone's "Add as mine"), it is short and isolated as well.
#[cfg(feature = "phone")]
#[test]
fn a_name_cannot_break_or_reorder_the_text_around_it() {
    let hostile = "Amp\n\u{202e}x at 192.0.2.1\u{2066}\u{200b}\u{2028}";
    let shown = display_name(hostile);
    // The zero width space is dropped (it hides nothing then), the others replaced.
    assert_eq!(shown, "Amp\u{fffd}\u{fffd}x at 192.0.2.1\u{fffd}\u{fffd}");
    let short = short_name(hostile);
    assert!(
        short.starts_with('\u{2068}') && short.ends_with('\u{2069}'),
        "{short:?}"
    );
    assert!(!short.contains(['\n', '\u{202e}', '\u{2066}']));
    let long = short_name(&"A".repeat(300));
    assert_eq!(
        long.chars().count(),
        SHORT_NAME + 3,
        "isolates and the ellipsis"
    );
    assert!(long.contains('…'));
    assert_eq!(short_name(""), "\u{2068}(no name)\u{2069}");
}

#[test]
fn a_device_with_a_blank_name_is_shown_by_the_name_it_was_found_by_then_its_address() {
    for blank in ["", "   ", "\u{feff}"] {
        let bare = rows(&[engine("192.0.2.1:65000", blank)]);
        assert_eq!(bare[0].display_name, "192.0.2.1:65000", "{blank:?}");
        let mut found = engine("192.0.2.1:65000", blank);
        found.found_name = "Desk".into();
        let found = rows(&[found]);
        assert_eq!(found[0].display_name, "Desk", "{blank:?}");
    }
}

#[test]
fn a_dante_device_with_a_blank_name_is_shown_by_its_host() {
    let row = dante_row(&Dante {
        id: dante_key("192.0.2.9"),
        host: "192.0.2.9".into(),
        name: " \u{feff}".into(),
    });
    assert_eq!(row.display_name, "192.0.2.9");
    let nothing = dante_row(&Dante {
        id: String::new(),
        host: String::new(),
        name: String::new(),
    });
    assert_eq!(nothing.display_name, "(no name)");
}

#[test]
fn names_differing_only_in_case_are_ordered_exactly_then_by_id() {
    use std::cmp::Ordering;
    assert_eq!(name_order("A", "a"), Ordering::Less);
    assert_eq!(name_order("a", "B"), Ordering::Less);
    let rows = rows(&[
        engine("192.0.2.2:65000", "a"),
        engine("192.0.2.1:65000", "A"),
        engine("192.0.2.3:65000", "A"),
    ]);
    let ids: Vec<&str> = rows.iter().map(|r| r.id.as_str()).collect();
    assert_eq!(
        ids,
        ["192.0.2.1:65000", "192.0.2.3:65000", "192.0.2.2:65000"]
    );
}

#[test]
fn engines_are_ordered_by_the_name_shown() {
    let all = [
        engine("192.0.2.9:65000", "   "),
        engine("192.0.2.1:65000", "#1 stage"),
    ];
    let order: Vec<&str> = engines(&all).iter().map(|d| d.id.as_str()).collect();
    // The blank one is shown by its address, which sorts after "#1 stage" (taken as it is,
    // "   " would sort first).
    assert_eq!(order, ["192.0.2.1:65000", "192.0.2.9:65000"]);
}

/// Two engines of one name are ordered by their ids in the order of names too (as the page
/// orders them: nameOrder of the name, then nameOrder of the key), not by the ids' bytes, in
/// which every capital letter comes before every small one.
#[test]
fn engines_of_one_name_are_ordered_by_id_in_the_order_of_names() {
    let all = [
        engine("B.example.com:65000", "Amp"),
        engine("a.example.com:65000", "Amp"),
        engine("c.example.com:65000", "Amp"),
    ];
    let order: Vec<&str> = engines(&all).iter().map(|d| d.id.as_str()).collect();
    assert_eq!(
        order,
        [
            "a.example.com:65000",
            "B.example.com:65000",
            "c.example.com:65000"
        ]
    );
}

#[test]
fn a_blank_name_is_passed_over_wherever_a_name_falls_back() {
    // A subscription whose state names it blank: the adaptation's name.
    let mut d = with(
        engine("192.0.2.1:65000", "E"),
        vec![sub(1, "Desk", stereo())],
    );
    d.states = vec![state(1, 1, " \u{feff}")];
    assert_eq!(subscriptions_of(&d)[0].name, "Desk");
    // A send whose state names it blank: its user label; with that blank too, "Send N".
    let mut s = with(
        engine("192.0.2.1:65000", "E"),
        vec![send(4, "Booth", &[1, 2])],
    );
    s.send_states = vec![SendStateEntry {
        endpoint: 4,
        name: "  ".into(),
        ..SendStateEntry::default()
    }];
    assert_eq!(sends_of(&s)[0].name, "Booth");
    if let Some(e) = s.endpoints.as_mut().and_then(|e| e.first_mut()) {
        e.user_label = "\t".into();
    }
    assert_eq!(sends_of(&s)[0].name, "Send 4");
    // A Dante device one engine names blank and another names: the name.
    let mut a = engine("192.0.2.1:65000", "A");
    a.devices_found = vec![FoundDeviceEntry {
        name: "   ".into(),
        address: "192.0.2.40".into(),
        caps: 1 << caps::DANTE_FOUND,
        ..Default::default()
    }];
    let mut b = engine("192.0.2.2:65000", "B");
    b.devices_found = vec![FoundDeviceEntry {
        name: "AVIO 1".into(),
        address: "192.0.2.40".into(),
        caps: 1 << caps::DANTE_FOUND,
        ..Default::default()
    }];
    assert_eq!(dante_found(&[a, b])[0].name, "AVIO 1");
}

#[test]
fn a_feed_label_of_a_blank_name_says_no_name() {
    assert_eq!(option_label("  ", 3), "(no name) 3");
    assert_eq!(option_label("Desk", 2), "Desk 2");
}

#[test]
fn devices_are_ordered_by_name_without_regard_to_case() {
    let rows = rows(&[
        engine("192.0.2.1:65000", "booth"),
        engine("192.0.2.2:65000", "Amp"),
        engine("192.0.2.3:65000", "Stage"),
    ]);
    let names: Vec<&str> = rows.iter().map(|r| r.display_name.as_str()).collect();
    assert_eq!(names, ["Amp", "booth", "Stage"]);
}

fn listen_row(id: &str, name: &str, channels: u16) -> StreamRow {
    StreamRow {
        id: id.into(),
        name: name.into(),
        display_name: display_name(name),
        origin: String::new(),
        format: String::new(),
        channels,
        stale: false,
        off: false,
    }
}

#[test]
fn each_ear_takes_its_own_source_and_an_empty_ear_is_silent() {
    let s = |stream: &str, channel| ListenSource {
        stream: stream.into(),
        channel,
    };
    let p = ListenPatch::default().set(Ear::Left, Some(s("a", 3)));
    assert_eq!(p.right, None);
    assert_eq!(
        p.receives(),
        vec![ListenReceive {
            stream: "a".into(),
            map: vec![MapEntry {
                output: 1,
                channel: 3
            }]
        }]
    );
    let p = p.set(Ear::Right, Some(s("b", 1)));
    assert_eq!(
        p.receives()
            .iter()
            .map(|r| r.stream.as_str())
            .collect::<Vec<_>>(),
        ["a", "b"]
    );
    assert_eq!(
        p.set(Ear::Left, Some(s("a", 0))).left,
        None,
        "channel 0 is no source"
    );
    assert!(ListenPatch::default().receives().is_empty());
    assert!(ListenPatch::default().is_empty());
    assert!(!p.is_empty());
    assert_eq!(p.get(Ear::Right), Some(&s("b", 1)));
    assert_eq!((Ear::Left.output(), Ear::Right.output()), (1, 2));
    assert_eq!((Ear::Left.name(), Ear::Right.name()), ("L", "R"));
}

#[test]
fn one_stream_on_both_ears_is_one_receive() {
    let s = |channel| ListenSource {
        stream: "a".into(),
        channel,
    };
    let p = ListenPatch {
        left: Some(s(1)),
        right: Some(s(2)),
    };
    assert_eq!(
        p.receives(),
        vec![ListenReceive {
            stream: "a".into(),
            map: vec![
                MapEntry {
                    output: 1,
                    channel: 1
                },
                MapEntry {
                    output: 2,
                    channel: 2
                }
            ]
        }]
    );
    let same = ListenPatch {
        left: Some(s(4)),
        right: Some(s(4)),
    };
    assert_eq!(
        same.receives()[0].map,
        vec![
            MapEntry {
                output: 1,
                channel: 4
            },
            MapEntry {
                output: 2,
                channel: 4
            }
        ]
    );
    // Only the right ear patched: its stream is the one receive, on output 2.
    let right = ListenPatch {
        left: None,
        right: Some(s(2)),
    };
    assert_eq!(
        right.receives(),
        vec![ListenReceive {
            stream: "a".into(),
            map: vec![MapEntry {
                output: 2,
                channel: 2
            }]
        }]
    );
}

#[test]
fn a_tap_on_the_source_an_ear_has_unpatches_it() {
    let s = ListenSource {
        stream: "a".into(),
        channel: 2,
    };
    let p = ListenPatch::default().toggle(Ear::Right, s.clone());
    assert_eq!(p.right, Some(s.clone()));
    assert_eq!(p.left, None);
    assert_eq!(p.toggle(Ear::Right, s).right, None);
}

#[test]
fn a_patch_is_checked_ear_by_ear() {
    let s = |stream: &str, channel| {
        Some(ListenSource {
            stream: stream.into(),
            channel,
        })
    };
    let count = |id: &str| (id == "a").then_some(2);
    assert_eq!(
        ListenPatch {
            left: s("a", 2),
            right: None
        }
        .check(count),
        Ok(())
    );
    assert_eq!(
        ListenPatch {
            left: s("a", 1),
            right: s("a", 3)
        }
        .check(count),
        Err((Ear::Right, "no such channel: the stream has 2".into()))
    );
    assert_eq!(
        ListenPatch {
            left: s("gone", 1),
            right: None
        }
        .check(count),
        Err((Ear::Left, "the stream is not on the network".into()))
    );
    // Left is reported first when both are bad.
    assert_eq!(
        ListenPatch {
            left: s("a", 3),
            right: s("gone", 1)
        }
        .check(count),
        Err((Ear::Left, "no such channel: the stream has 2".into()))
    );
}

#[test]
fn the_listen_columns_say_what_each_ear_plays() {
    let rows = [listen_row("a", "Stage out", 2)];
    let p = ListenPatch {
        left: Some(ListenSource {
            stream: "a".into(),
            channel: 2,
        }),
        right: None,
    };
    let c = listen_columns(&p, &rows);
    assert_eq!(
        c.iter().map(|c| c.name.as_str()).collect::<Vec<_>>(),
        ["L", "R"]
    );
    assert_eq!((c[0].ear, c[1].ear), (Ear::Left, Ear::Right));
    assert_eq!(
        c[0].current.as_ref().map(|o| o.label.as_str()),
        Some("Stage out 2")
    );
    assert_eq!(c[0].current.as_ref().map(|o| o.stream.as_str()), Some("a"));
    assert_eq!(c[1].current, None);
    // A stream no longer listed is labelled by the name in its key, else by the key.
    let gone = ListenPatch {
        left: Some(ListenSource {
            stream: "239.69.0.9:5004|Booth mix".into(),
            channel: 1,
        }),
        right: Some(ListenSource {
            stream: "odd".into(),
            channel: 3,
        }),
    };
    let c = listen_columns(&gone, &rows);
    assert_eq!(
        c[0].current.as_ref().map(|o| o.label.as_str()),
        Some("Booth mix 1")
    );
    assert_eq!(
        c[1].current.as_ref().map(|o| o.label.as_str()),
        Some("odd 3")
    );
}

/// "adaptation data is read in either line ending and either name, the SDP left alone": a
/// send's kind and the identity line too.
#[test]
fn adaptation_says_its_kind_and_identity() {
    let text = "cielo-stream 1\r\nname: Stage\r\nidentity: unit-1\r\n\r\nv=0\r\ns=Other\r\n";
    assert_eq!(
        read_adaptation(text.as_bytes()),
        Some(Adapted {
            kind: AdaptationKind::Stream,
            name: "Stage".into(),
            identity: "unit-1".into(),
            destination: String::new(),
        })
    );
    let send = read_adaptation(b"anyway-route-send 1\nname: S\n").unwrap();
    assert_eq!((send.kind, send.name.as_str()), (AdaptationKind::Send, "S"));
    assert_eq!(parse_adaptation(b"anyway-route-send 1\nname: S\n"), None);
    assert_eq!(read_adaptation(b"something else\n"), None);
    assert_eq!(read_adaptation(&[0xff, 0xfe]), None);
}

/// D4: a name of nothing but JavaScript's white space (U+FEFF included) has no name.
#[test]
fn a_name_of_only_a_byte_order_mark_has_no_name() {
    assert_eq!(name_problem("\u{feff}"), Some("the stream has no name"));
}

/// sendChannelsPlan's check: a send's channels (up to the count asked) on an input the engine
/// no longer has.
#[test]
fn a_send_on_an_input_gone_is_named_by_its_channel() {
    let d = with_ports(engine("a", "A"), ports());
    let map = vec![from_input(1, 1), from_input(2, 9)];
    assert_eq!(
        missing_inputs_of(&d, &map, 0).as_deref(),
        Some("channel 2 takes an input the card no longer has: give it back first, or pick that channel again")
    );
    assert_eq!(missing_inputs_of(&d, &map[..1], 0), None);
}

/// A leading byte order mark is no part of adaptation data's text (TextDecoder dropped it).
#[test]
fn adaptation_data_after_a_byte_order_mark_is_read() {
    let a = read_adaptation("\u{feff}anyway-route-stream 1\nname: Stage\n".as_bytes()).unwrap();
    assert_eq!((a.kind, a.name.as_str()), (AdaptationKind::Stream, "Stage"));
}

/// One stable sort for every list the view sorts: equal ones keep their order.
#[test]
fn the_view_s_sort_is_stable() {
    let mut v = vec![(2, 'a'), (1, 'b'), (2, 'c'), (1, 'd'), (0, 'e')];
    sort_with(&mut v, |a, b| a.0.cmp(&b.0));
    assert_eq!(v, [(0, 'e'), (1, 'b'), (1, 'd'), (2, 'a'), (2, 'c')]);
    let mut e: Vec<u8> = Vec::new();
    sort_with(&mut e, Ord::cmp);
    assert!(e.is_empty());
}

/// A name is refused as the page refuses one: blank, a control character, past 255 bytes or
/// 255 characters.
#[test]
fn a_name_is_refused_as_the_page_refuses_one() {
    assert_eq!(label_problem("Console"), None);
    assert_eq!(label_problem(""), Some("a name cannot be empty"));
    assert_eq!(label_problem(" \u{feff}"), Some("a name cannot be empty"));
    assert_eq!(
        label_problem("Con\tsole"),
        Some("a name cannot hold a control character")
    );
    assert_eq!(
        label_problem("a\u{7f}"),
        Some("a name cannot hold a control character")
    );
    assert_eq!(label_problem(&"a".repeat(255)), None);
    assert_eq!(
        label_problem(&"é".repeat(128)),
        Some("a name holds at most 255 bytes")
    );
    assert_eq!(
        label_problem(&"a".repeat(256)),
        Some("a name holds at most 255 bytes")
    );
}

#[cfg(feature = "phone")]
#[test]
fn what_moved_is_what_the_anchor_does_not_reach_through_the_same_lines() {
    let keys = |s: &str| s.split(' ').map(String::from).collect::<Vec<_>>();
    let before = keys("a b c d e");
    // A line inserted above the anchor, the scroll kept on it: only what is above moved.
    assert_eq!(moved(&before, &keys("a x b c d e"), Some("c")), ["a", "x"]);
    // At the top (no anchor): everything under the new line moved, nothing above it.
    assert_eq!(
        moved(&before, &keys("a x b c d e"), None),
        keys("x b c d e")
    );
    // One gone below the anchor: what was under it moved.
    assert_eq!(moved(&before, &keys("a b c e"), Some("b")), ["e"]);
    // Nothing changed, or added at the end: nothing moved but the new line.
    assert!(moved(&before, &before, Some("c")).is_empty());
    assert_eq!(moved(&before, &keys("a b c d e f"), None), ["f"]);
    // The anchor gone: from the top.
    assert_eq!(moved(&before, &keys("a b d e"), Some("c")), ["d", "e"]);
    assert_eq!(PRESS_SETTLE_MS, 800);
    assert_eq!(
        PRESS_MOVED,
        "The matrix moved as you pressed. Nothing changed; press again."
    );
}

/// An output that can never be opened (two devices have its ID) is there to be read, and is not
/// routed to; one that failed while something is routed to it still takes more, and gives it up.
#[test]
fn an_output_that_cannot_be_chosen_is_not_routed_to() {
    let mut d = with_outputs("b", 3);
    let why = Err("USB could not be opened".to_string());
    assert!(
        route_plan(&d, ("Stagebox A", ""), 1, 513, true).is_ok(),
        "in use"
    );
    let tv = d.output_groups.last_mut().unwrap();
    (tv.state, tv.name) = (3, "TV (two with one ID)".into());
    let no = Err("TV (two with one ID) could not be opened".to_string());
    assert_eq!(route_plan(&d, ("Stagebox A", ""), 1, 769, true), no);
    d.endpoints = Some(vec![sub(1, "Stagebox A", vec![to_output(1, 257)])]);
    assert_eq!(route_plan(&d, ("Stagebox A", ""), 1, 513, true), why);
    assert!(route_plan(&d, ("Stagebox A", ""), 1, 1, true).is_ok());
}

/// A send to a phone (docs/aes70.md, unicast) is that phone's own copy of a stream, not another
/// source: no screen lists it. Owner, 12-30: a second "Chase's MacBook Neo" appeared on listening.
#[test]
fn a_send_to_a_phone_is_not_another_stream() {
    let mut p = desk();
    p.endpoints = Some(vec![
        send(1, "Desk", &[1, 2]),
        send(3, "Desk (phone 50004)", &[1, 2]),
    ]);
    p.send_states.push(SendStateEntry {
        endpoint: 3,
        fine: 1,
        name: "Desk (phone 50004)".into(),
        destination: "192.0.2.7:50004".into(),
        ..SendStateEntry::default()
    });
    p.endpoints.as_mut().unwrap()[1].stream_cast_mode = OcaMediaStreamCastMode::Unicast;
    let streams = routing(&[&p]).streams;
    let names: Vec<&str> = streams.iter().map(|s| s.name.as_str()).collect();
    assert_eq!(names, ["Desk"]);
}

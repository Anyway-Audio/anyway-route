// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

//! view.test.mjs's and device.test.mjs's `alertList` cases. Those about the alert book
//! (observeAlerts, alertSections, clearAlerts) stay in the page: the book is the browser's.

use super::*;
use crate::view::fixtures::*;
use crate::view::lock::{Target, ValueOf};
use anyway_control_face::numbers::time_source;
use anyway_control_face::wire::{AlertEntry, DeviceInfoEntry, StateEntry, WireTime};

/// A time `ms` after 1970, as the engine's system clock says it.
fn at(ms: u64) -> WireTime {
    WireTime {
        seconds: ms / 1000,
        nanoseconds: (ms % 1000) as u32 * 1_000_000,
        source: time_source::SYSTEM,
        ..WireTime::default()
    }
}

fn alert(seq: u64, kind: u8, level: u8, id: u32, since: u64, text: &str) -> AlertEntry {
    AlertEntry {
        seq,
        kind,
        level,
        endpoint: id,
        since: at(since),
        text: text.into(),
    }
}

/// view.test.mjs's peers: `{key, reachable, identity: {name}, alerts}`, engines.
fn peer(key: &str, name: &str, alerts: Vec<AlertEntry>) -> Device {
    Device {
        id: key.into(),
        reachable: true,
        engine: Some(true),
        name: name.into(),
        alerts,
        ..Device::default()
    }
}

fn shape(a: &[AlertItem]) -> Vec<(&str, &str, &str)> {
    a.iter()
        .map(|x| (x.engine.as_str(), x.level.as_str(), x.about.as_str()))
        .collect()
}

#[test]
fn alerts_are_listed_fail_first_across_the_engines() {
    // view.test.mjs: "alerts are listed fail first and events newest first across the engines"
    let mut a = peer(
        "a",
        "Alpha",
        vec![
            alert(1, 5, 1, 2, 3000, "resyncing"),
            alert(2, 3, 2, 2, 1000, "silence: no packets"),
        ],
    );
    a.states = vec![StateEntry {
        fine: 1,
        ..state(2, 1, "Stage")
    }];
    let b = peer(
        "b",
        "Beta",
        vec![alert(1, 1, 2, 0, 2000, "the PTP clock is not locked")],
    );
    let alerts = alert_list(&[a.clone(), b]);
    assert_eq!(
        shape(&alerts),
        [
            ("Beta", "fail", "clock"),
            ("Alpha", "fail", "Stage"),
            ("Alpha", "warn", "Stage"),
        ]
    );
    a.reachable = false;
    assert!(alert_list(&[a]).is_empty());
}

#[test]
fn an_engines_alerts_about_its_patch_file_say_so_not_the_clock() {
    // view.test.mjs: "an engine's alerts about its patch file say so, not the clock"
    let engine = |kind: u8, level: u8| {
        peer(
            &format!("k{kind}"),
            "Alpha",
            vec![alert(1, kind, level, 0, 1000, "about the patch file")],
        )
    };
    let alerts = alert_list(&[
        engine(7, 1),
        engine(8, 2),
        engine(9, 1),
        engine(10, 0),
        engine(11, 1),
        engine(1, 2),
    ]);
    let got: Vec<(&str, &str)> = alerts
        .iter()
        .map(|x| (x.level.as_str(), x.about.as_str()))
        .collect();
    // Alike in level and time, by the engines' order: one name, then by key (k1 before k8), as
    // the page's buildView gave the engines.
    assert_eq!(
        got,
        [
            ("fail", "clock"),
            ("fail", "patch file"),
            ("warn", "patch file"),
            ("warn", "patch file"),
            ("warn", "patch file"),
            ("info", "patch file"),
        ]
    );
}

#[test]
fn an_engines_alerts_that_a_list_of_the_network_is_full_are_about_the_network() {
    // view.test.mjs: "an engine's alerts that a list of the network is full say it is about the network"
    let engine = |kind: u8| {
        peer(
            &format!("k{kind}"),
            "Alpha",
            vec![alert(1, kind, 1, 0, 1000, "more than it lists")],
        )
    };
    let about: Vec<String> = alert_list(&[engine(12), engine(13), engine(14)])
        .into_iter()
        .map(|x| x.about)
        .collect();
    assert_eq!(about, ["network", "network", "network"]);
}

const AID: [u8; 16] = [
    0x01, 0x23, 0x45, 0x67, 0x89, 0xab, 0xcd, 0xef, 0x01, 0x23, 0x45, 0x67, 0x89, 0xab, 0xcd, 0xef,
];

/// device.test.mjs's `alerting(alerts, more)`: its `engine()`, with alerts.
fn alerting(alerts: Vec<AlertEntry>) -> Device {
    Device {
        id: "ws://192.0.2.10:65001/".into(),
        reachable: true,
        engine: Some(true),
        name: "Desk".into(),
        info: Some(DeviceInfoEntry {
            aid: AID,
            uptime_s: 93784,
            ..DeviceInfoEntry::default()
        }),
        states: vec![state(2, 3, "Stage")],
        alerts,
        ..Device::default()
    }
}

#[test]
fn an_alert_is_known_by_the_engines_device_id_so_another_address_of_it_agrees() {
    // device.test.mjs: "an alert is known by the engine's device ID, so another address of it agrees"
    let a = &alert_list(&[alerting(vec![alert(4, 3, 1, 2, 1000, "x")])])[0];
    let mut other = alerting(vec![alert(4, 3, 1, 2, 1000, "x")]);
    other.id = "ws://192.0.2.10:65002/".into();
    let b = &alert_list(&[other])[0];
    assert_eq!(a.id, b.id);
    assert_eq!(a.id, "0123456789abcdef0123456789abcdef#4#1000");
    assert_ne!(a.key, b.key, "the key is the page's, by address");
    let mut unread = alerting(vec![alert(4, 3, 1, 2, 1000, "x")]);
    unread.info = None;
    let c = &alert_list(&[unread])[0];
    assert_ne!(c.id, a.id);
    assert_eq!(c.engine_id, "ws://192.0.2.10:65001/");
}

#[test]
fn alerts_acknowledged_on_the_engine_are_every_browsers() {
    // device.test.mjs: "alerts acknowledged on the engine are every browser's; an engine
    // without them uses the book" (the book's part stays in the page)
    let alerts = vec![
        alert(1, 3, 2, 0, 1000, "silence"),
        alert(2, 1, 1, 0, 2000, "clock unlocked"),
    ];
    let mut kept = alerting(alerts.clone());
    kept.acknowledged = Some(vec![(1, "silence".into())]);
    let list = alert_list(&[kept.clone()]);
    assert!(list.iter().all(|a| a.engine_keeps));
    let acked: Vec<u64> = list.iter().filter(|a| a.acked).map(|a| a.seq).collect();
    let standing: Vec<u64> = list.iter().filter(|a| !a.acked).map(|a| a.seq).collect();
    assert_eq!((acked, standing), (vec![1], vec![2]));
    // Another text than the one acknowledged: standing again.
    kept.alerts = vec![alert(1, 3, 2, 0, 1000, "silence for 10 s")];
    assert!(!alert_list(&[kept])[0].acked);
    // An engine that answers BadMethod (version 1): not kept by the engine, never acked here.
    let old = alerting(alerts);
    let list = alert_list(&[old]);
    assert!(list.iter().all(|a| !a.engine_keeps && !a.acked));
}

#[test]
fn an_alert_says_its_level_text_time_and_what_it_is_about() {
    let mut d = alerting(vec![
        alert(1, 3, 1, 2, 1500, "Stage: no sound arriving"),
        alert(2, 3, 1, 9, 1000, "gone"),
    ]);
    d.states.push(state(3, 3, " "));
    let list = alert_list(&[d]);
    let a = &list[0];
    assert_eq!(
        (
            a.key.as_str(),
            a.engine_key.as_str(),
            a.engine.as_str(),
            a.text.as_str(),
            a.since_ms,
            a.subscription
        ),
        (
            "ws://192.0.2.10:65001/#1",
            "ws://192.0.2.10:65001/",
            "Desk",
            "Stage: no sound arriving",
            1500,
            Some(2)
        )
    );
    // About a subscription the engine has no state of: "(no name)", as the page says.
    assert_eq!(list[1].about, "(no name)");
    // A time not set (source 0), or negative, is 0 (the page's readTime).
    let mut unset = alert(1, 1, 1, 0, 5000, "x");
    unset.since.source = 0;
    let mut tai = alert(2, 1, 1, 0, 40_000, "y");
    tai.since.source = time_source::PTP_TAI;
    let list = alert_list(&[alerting(vec![unset, tai])]);
    assert_eq!(
        list.iter().map(|a| a.since_ms).collect::<Vec<_>>(),
        [3000, 0]
    );
}

#[test]
fn alerts_are_fail_first_then_newest_and_open_their_context() {
    let (_, ds) = mockup_system(); // Amp rack: a warn alert about its Console mix subscription
    let a = alert_list(&ds);
    assert_eq!(
        (a[0].engine.as_str(), a[0].about.as_str()),
        ("Amp rack", "Console mix")
    );
    assert!(matches!(
        &a[0].opens,
        Target::Value {
            of: ValueOf::Alert {
                subscription: Some(_),
                ..
            }
        }
    ));
    let amp = ds.iter().find(|d| d.id == "amp").unwrap();
    assert_eq!(a[0].key, crate::view::alert_key(amp, &amp.alerts[0]));
    assert_eq!(
        a[0].opens,
        Target::Value {
            of: ValueOf::Alert {
                device: "amp".into(),
                id: "amp#5".into(),
                subscription: Some(2),
                send: None,
            }
        }
    );
}

#[test]
fn an_alert_about_the_clock_opens_the_clocks_view_one_about_the_patch_file_the_alert_itself() {
    let list = alert_list(&[alerting(vec![
        alert(1, 1, 2, 0, 3000, "PTP leader changed"),
        alert(2, 7, 1, 0, 2000, "patch file not written"),
    ])]);
    let key = "ws://192.0.2.10:65001/";
    assert_eq!(
        (list[0].about.as_str(), &list[0].opens),
        (
            "clock",
            &Target::Value {
                of: ValueOf::Clock { device: key.into() }
            }
        )
    );
    assert_eq!(
        (list[1].about.as_str(), &list[1].opens),
        (
            "patch file",
            &Target::Value {
                of: ValueOf::Alert {
                    device: key.into(),
                    id: format!("{key}#2"),
                    subscription: None,
                    send: None,
                }
            }
        )
    );
    // The controller's own leader alarms come first (none here), then the engines'.
    assert_eq!(
        alerts(
            &[alerting(vec![alert(1, 1, 2, 0, 3000, "x")])],
            &ClockOptions::default()
        )
        .len(),
        1
    );
}

#[test]
fn alerts_alike_in_level_and_time_keep_the_engines_name_order() {
    // Given in another order than their names: listed by name, as the page read the engines.
    let zulu = peer(
        "ws://192.0.2.12/",
        "Zulu",
        vec![alert(1, 3, 1, 2, 1000, "z")],
    );
    let alpha = peer(
        "ws://192.0.2.11/",
        "Alpha",
        vec![alert(1, 3, 1, 2, 1000, "a")],
    );
    let list = alert_list(&[zulu, alpha]);
    assert_eq!(
        list.iter().map(|a| a.engine.as_str()).collect::<Vec<_>>(),
        ["Alpha", "Zulu"]
    );
}

#[test]
fn two_engines_that_send_to_one_address_are_said_in_words() {
    let to = "239.0.0.1:5004";
    let mut a = sender("ws://192.0.2.7:65001/", "Laptop", to);
    let mut b = sender("ws://192.0.2.8:65001/", "Laptop", to);
    let words = |ds: &[Device]| -> Vec<String> {
        let mut ds = ds.to_vec();
        crate::view::same_id::set_apart(&mut ds);
        let all = alerts(&ds, &ClockOptions::default());
        all.into_iter()
            .filter(|x| x.engine_id == SENDS_ID)
            .map(|x| x.text)
            .collect()
    };
    let said = "Laptop (192.0.2.7) and Laptop (192.0.2.8) send to the same address; receivers get both mixed up. Give one of them a new address.";
    assert_eq!(words(&[a.clone(), b.clone()]), [said]);
    // One device ID: perhaps one engine at two addresses. Said once two senders are announced.
    let id = DeviceInfoEntry {
        aid: [7; 16],
        ..DeviceInfoEntry::default()
    };
    (a.info, b.info) = (Some(id.clone()), Some(id));
    a.streams_seen = vec![seen("Laptop", to, 2, "192.0.2.7")];
    assert!(words(&[a.clone(), b.clone()]).is_empty());
    let mut other = seen("Laptop", to, 2, "192.0.2.8");
    other.session_id += 1;
    a.streams_seen.push(other);
    assert_eq!(words(&[a.clone(), b.clone()]), [said]);
    // Turned off, out of reach, or to another address: nothing to say.
    let mut off = b.clone();
    off.send_states[0].fine = 0;
    assert!(words(&[a.clone(), off]).is_empty());
    let mut gone = b.clone();
    gone.reachable = false;
    assert!(words(&[a.clone(), gone]).is_empty());
    let mut moved = b;
    moved.send_states[0].destination = "239.0.0.9:5004".into();
    assert!(words(&[a, moved]).is_empty());
}

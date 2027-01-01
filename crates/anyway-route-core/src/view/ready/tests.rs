// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

//! Each fault that stands against "Ready", and each thing that was not looked at: with any of them the
//! answer never says plain "Ready".

use anyway_control_face::wire::{
    AlertEntry, ClockEntry, DanteBlockEntry, DanteBlocksEntry, DanteEngineEntry, DeviceClockEntry,
    DeviceInfoEntry, DeviceStateEntry, FoundDeviceEntry, HealthEntry, LinkHealthEntry,
    SetDeviceEntry,
};

use super::*;
use crate::view::fixtures::{aes70, two_engines_one_route};
use crate::view::status::{CounterEntry, CounterRead};

/// A system in which everything was looked at and is good.
struct Rig {
    devices: Vec<Device>,
    checks: Vec<(String, Checks)>,
    waiting: usize,
    set: Option<SetEntry>,
}

fn good(kind: u16) -> CheckEntry {
    CheckEntry {
        kind,
        result: is::GOOD,
        ..CheckEntry::default()
    }
}

fn rig() -> Rig {
    let mut devices = two_engines_one_route();
    let mut set = SetEntry {
        name: "Show".into(),
        ..SetEntry::default()
    };
    for (i, d) in devices.iter_mut().enumerate() {
        let aid = [i as u8 + 1; 16];
        d.info = Some(DeviceInfoEntry {
            aid,
            ..DeviceInfoEntry::default()
        });
        set.devices.push(SetDeviceEntry {
            device_id: aid,
            name: d.name.clone(),
            ..SetDeviceEntry::default()
        });
        d.device_states_read = true;
        d.has_engine = Some(true);
        d.version = "0.1.0-beta.10".into();
        d.unsupported = vec!["danteBlocks".into()];
        d.health = Some(HealthEntry {
            links: vec![LinkHealthEntry {
                endpoint: 2,
                grade: is::GOOD,
                ..LinkHealthEntry::default()
            }],
            ..HealthEntry::default()
        });
        let role = [clock_role::LEADING, clock_role::FOLLOWING][i];
        d.clock = Some(DeviceClockEntry {
            clock: ClockEntry {
                role,
                locked: true,
                own_identity: format!("clock {i}"),
                leader_identity: "clock 0".into(),
                ..ClockEntry::default()
            },
            ..DeviceClockEntry::default()
        });
        d.counter_reads = vec![read(0, 0), read(20_000, 0)];
    }
    let all = || check::KINDS.iter().map(|k| good(k.0)).collect();
    let checks = devices
        .iter()
        .map(|d| (d.id.clone(), Checks::Said(all(), 0)));
    Rig {
        checks: checks.collect(),
        devices,
        waiting: 0,
        set: Some(set),
    }
}

fn read(at_ms: u64, late: u64) -> CounterRead {
    CounterRead {
        at_ms,
        entries: vec![CounterEntry {
            id: 2,
            late,
            ..CounterEntry::default()
        }],
    }
}

/// The answer after `change`.
fn with(change: impl FnOnce(&mut Rig)) -> Ready {
    let mut r = rig();
    change(&mut r);
    ready(&r.devices, &[], &r.checks, r.waiting, r.set.as_ref())
}

/// What `change` brings is one line, of this level, that says `fact`.
#[track_caller]
fn one(level: u8, fact: &str, change: impl FnOnce(&mut Rig)) {
    let r = with(change);
    assert_eq!(r.lines.len(), 1, "{:?}", r.lines);
    assert_eq!((r.lines[0].level, r.lines[0].fact.as_str()), (level, fact));
    let verdict = match level {
        is::FAIL => "Not ready: 1 thing",
        is::NOT_CHECKED => "Ready, 1 thing not checked",
        _ => "Ready: 2 devices seen, warnings: 1",
    };
    assert_eq!(r.verdict(), verdict);
}

fn checks_of(r: &mut Rig) -> &mut Vec<CheckEntry> {
    match &mut r.checks[0].1 {
        Checks::Said(c, _) => c,
        _ => unreachable!(),
    }
}

#[test]
fn everything_looked_at_and_good_is_ready_and_names_the_devices() {
    let r = with(|_| {});
    assert_eq!(r.lines, []);
    assert_eq!(r.verdict(), "Ready: 2 devices seen");
    let text = "Ready: 2 devices seen\nConsole, Stagebox A\n\n";
    assert_eq!(r.text(), text);
}

#[test]
fn a_route_that_does_not_play_is_named_once() {
    let missing = ["Route Stagebox A: ", fine_words(1).unwrap()].concat();
    one(is::FAIL, &missing, |r| {
        r.devices[0].states[0].fine = 1;
        r.devices[0].alerts.push(AlertEntry {
            endpoint: 2,
            level: 2,
            text: "no sound".into(),
            ..AlertEntry::default()
        });
    });
    one(0, "Route Stagebox A: not read", |r| {
        r.devices[0].states.clear()
    });
}

#[test]
fn an_alert_worse_than_what_is_named_is_said_too() {
    let r = with(|r| {
        r.devices[0].health.as_mut().unwrap().links[0].grade = is::WARN;
        r.devices[0].alerts.push(AlertEntry {
            endpoint: 2,
            level: 2,
            text: "no sound".into(),
            ..AlertEntry::default()
        });
    });
    assert_eq!(r.verdict(), "Not ready: 1 thing, warnings: 1");
}

#[test]
fn late_packets_and_little_headroom() {
    one(is::FAIL, "Route Stagebox A: packets late or lost", |r| {
        r.devices[0].counter_reads[1] = read(20_000, 1);
    });
    one(is::WARN, "Route Stagebox A: little headroom", |r| {
        r.devices[0].health.as_mut().unwrap().links[0].grade = is::WARN;
    });
    let not_counted = "Route Stagebox A: late packets not counted yet";
    one(0, not_counted, |r| r.devices[0].counter_reads.clear());
    one(0, not_counted, |r| {
        r.devices[0].counter_reads[1] = read(2_000, 0)
    });
    one(0, "Route Stagebox A: headroom not read", |r| {
        r.devices[0].health.as_mut().unwrap().links.clear();
    });
}

#[test]
fn a_send_that_does_not_send() {
    let fact = ["Send Stagebox A: ", &send_text(8)].concat();
    one(is::FAIL, &fact, |r| r.devices[1].send_states[0].fine = 8);
    one(0, "Send Send 1: not read", |r| {
        r.devices[1].send_states.clear();
        for e in r.devices[1].endpoints.iter_mut().flatten() {
            e.user_label.clear();
        }
    });
}

#[test]
fn one_clock_leader() {
    fn clock(r: &mut Rig) -> &mut ClockEntry {
        &mut r.devices[1].clock.as_mut().unwrap().clock
    }
    one(
        is::FAIL,
        "PTP leaders: clock 0 in domain 0, clock 1 in domain 0",
        |r| {
            clock(r).role = clock_role::LEADING;
        },
    );
    one(
        is::FAIL,
        "PTP leaders: clock 0 in domain 0, clock 0 in domain 5",
        |r| {
            clock(r).domain = 5;
        },
    );
    one(is::FAIL, "PTP clock: not locked", |r| {
        clock(r).locked = false;
        r.devices[1].alerts.push(AlertEntry {
            kind: AlertKind::ClockUnlocked.number(),
            level: 2,
            ..AlertEntry::default()
        });
        r.checks[1].1 = r.checks[0].1.clone();
        let Checks::Said(c, _) = &mut r.checks[1].1 else {
            unreachable!()
        };
        c[3].result = is::FAIL;
    });
    one(is::FAIL, "PTP clock: no leader", |r| {
        clock(r).role = clock_role::ALONE
    });
    one(0, "PTP clock: leader not known", |r| {
        clock(r).role = clock_role::NONE
    });
    one(0, "PTP clock: leader not known", |r| {
        clock(r).leader_identity.clear()
    });
    one(0, "PTP clock: not read", |r| r.devices[1].clock = None);
}

#[test]
fn nothing_waits_for_take() {
    one(is::FAIL, "Changes waiting for TAKE: 2", |r| r.waiting = 2);
}

#[test]
fn the_dante_spare_stands_by() {
    fn blocks(r: &mut Rig, second: u8) -> &mut DanteBlocksEntry {
        let engine = |name: &str, state| DanteEngineEntry {
            name: name.into(),
            state,
            ..DanteEngineEntry::default()
        };
        r.devices[0].dante.insert(DanteBlocksEntry {
            total: 1,
            chain: vec![
                engine("Console", dante_carrier::SENDS),
                engine("Spare", second),
            ],
            blocks: vec![DanteBlockEntry {
                name: "Block".into(),
                state: dante_line::SENDING,
                ..DanteBlockEntry::default()
            }],
            ..DanteBlocksEntry::default()
        })
    }
    let r = with(|r| {
        blocks(r, dante_carrier::READY);
    });
    assert_eq!(r.lines, []);
    for state in [dante_carrier::NOT_HERE, dante_carrier::UNKNOWN] {
        one(is::FAIL, "Dante: does not stand by", |r| {
            blocks(r, state);
        });
    }
    one(is::WARN, "Dante: no spare", |r| {
        blocks(r, dante_carrier::READY).chain.pop();
    });
    one(is::FAIL, "Dante block not sent: Block", |r| {
        blocks(r, dante_carrier::READY).blocks[0].state = dante_line::FAILED;
    });
    one(0, "Dante blocks: not read", |r| {
        r.devices[0].unsupported.clear()
    });
}

#[test]
fn another_version_is_a_warning() {
    let fact = "Versions: 0.1.0-beta.9, 0.1.0-beta.10";
    one(is::WARN, fact, |r| {
        r.devices[0].version = "0.1.0-beta.9".into()
    });
    one(0, "Version: not read", |r| r.devices[0].version.clear());
}

#[test]
fn each_check_with_its_fault() {
    for (i, (kind, max_age)) in check::KINDS.into_iter().enumerate() {
        for level in [is::WARN, is::FAIL] {
            one(level, "what it says", |r| {
                checks_of(r)[i].result = level;
                checks_of(r)[i].text = "what it says".into();
            });
        }
        let not_checked = [kind_word(kind), "not checked"].concat();
        one(0, &not_checked, |r| {
            checks_of(r)[i].result = is::NOT_CHECKED
        });
        // A result this version does not know, one too old, one that grew old here, none at all.
        one(0, &not_checked, |r| checks_of(r)[i].result = 9);
        one(0, &not_checked, |r| {
            checks_of(r)[i].text = "it was good".into();
            checks_of(r)[i].age = max_age + 1;
        });
        one(0, &not_checked, |r| {
            checks_of(r).remove(i);
        });
    }
}

#[test]
fn a_check_grows_old_after_it_was_read() {
    let r = with(|r| {
        let Checks::Said(_, ago) = &mut r.checks[0].1 else {
            unreachable!()
        };
        *ago = 11;
    });
    let facts: Vec<&str> = r.lines.iter().map(|l| l.fact.as_str()).collect();
    assert_eq!(facts, ["PTP clock: not checked", "Sound: not checked"]);
    assert_eq!(r.verdict(), "Ready, 2 things not checked");
}

#[test]
fn an_engine_without_checks_or_with_no_answer_counts_as_not_checked() {
    one(0, "Own checks: update needed", |r| {
        r.checks[0].1 = Checks::TooOld
    });
    one(0, "Own checks: not read", |r| {
        r.checks.remove(0);
    });
    one(0, "Own checks: list cut short", |r| {
        let all = checks_of(r);
        all.resize(limits::CHECKS, good(check::CABLE));
    });
}

#[test]
fn a_device_not_reachable_or_not_read_is_never_passed_over() {
    one(is::FAIL, "Not reachable", |r| {
        r.devices[1].reachable = false
    });
    one(0, "Device: not read", |r| r.devices[1].engine = None);
    one(0, "Routes: not read", |r| {
        r.devices[1].endpoints_stale = true
    });
    one(0, "Routes: not read", |r| r.devices[1].endpoints = None);
    one(0, "Alerts: not read", |r| r.devices[1].health = None);
    one(0, "Alerts: not read", |r| {
        r.devices[1].unsupported.push("alerts".into())
    });
    one(0, "Alerts: not read", |r| {
        r.devices[1].device_states_read = false
    });
    one(is::FAIL, "State: not normal", |r| {
        r.devices[1].operational = Some(3)
    });
    one(is::FAIL, "needs a wired network", |r| {
        r.devices[1].device_states.push(DeviceStateEntry {
            code: 1,
            text: "needs a wired network".into(),
        });
    });
    let none = ready(&[], &[], &[], 0, None);
    assert_eq!(none.verdict(), "Not ready: 1 thing");
    let r = rig();
    let lost = ready(&r.devices, &["Spare"], &r.checks, 0, r.set.as_ref());
    assert_eq!(lost.verdict(), "Not ready: 1 thing");
}

#[test]
fn a_stranger_is_read_by_its_operational_state_alone() {
    let r = with(|r| {
        r.devices.push(Device {
            operational: Some(0),
            ..aes70("amp", "Amp")
        });
    });
    assert_eq!(r.verdict(), "Ready: 3 devices seen");
    one(0, "State: not read", |r| {
        r.devices.push(aes70("amp", "Amp"));
        r.devices.swap_remove(1);
        r.set.as_mut().unwrap().devices.pop();
    });
}

#[test]
fn the_set_of_the_show_names_who_must_be_there() {
    one(0, "No device list: open the set in Sets", |r| r.set = None);
    one(is::FAIL, "Not seen, in set Show", |r| {
        let all = &mut r.set.as_mut().unwrap().devices;
        all.push(SetDeviceEntry {
            name: "Stagebox B".into(),
            ..SetDeviceEntry::default()
        });
    });
}

#[test]
fn what_an_engine_found_and_nobody_read_is_not_checked_and_dante_is_named() {
    let found = |address: &str, caps| FoundDeviceEntry {
        name: "Third".into(),
        address: address.into(),
        caps,
        ..FoundDeviceEntry::default()
    };
    one(0, "Device: not read", |r| {
        r.devices[0].devices_found.push(found("192.0.2.9:65000", 0));
    });
    let r = with(|r| {
        let dante = found("192.0.2.9", 1 << caps::DANTE_FOUND);
        r.devices[0].devices_found.push(dante);
    });
    assert_eq!((r.lines.len(), r.dante), (0, vec!["Third".to_string()]));
}

#[test]
fn a_fact_of_several_devices_is_one_line_and_no_name_breaks_a_line() {
    let r = with(|r| {
        for d in &mut r.devices {
            d.version.clear();
        }
        r.devices[1].name = "Stage\nbox\tB".into();
    });
    assert_eq!(r.verdict(), "Ready, 1 thing not checked");
    let text = r.text();
    assert_eq!(text.lines().count(), 4, "{text}");
    let line = text.lines().last().unwrap();
    assert_eq!(line.split('\t').count(), 3, "{line}");
}

#[test]
fn an_engine_alone_that_runs_free_is_warned_of_and_a_standing_alert_is_not_hidden() {
    let r = with(|r| {
        r.devices.truncate(1);
        r.set.as_mut().unwrap().devices.truncate(1);
        r.devices[0].clock.as_mut().unwrap().clock.role = clock_role::ALONE;
    });
    assert_eq!(r.verdict(), "Ready: 1 device seen, warnings: 1");
    // Locked again, while the alert still stands.
    one(is::FAIL, "unlocked", |r| {
        r.devices[0].alerts.push(AlertEntry {
            kind: AlertKind::ClockUnlocked.number(),
            level: 2,
            text: "unlocked".into(),
            ..AlertEntry::default()
        });
    });
}

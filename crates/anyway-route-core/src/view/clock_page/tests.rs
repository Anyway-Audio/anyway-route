// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

use super::*;
use crate::view::fixtures::engine;
use anyway_control_face::wire::{AlertEntry, DeviceClockEntry, FoundDeviceEntry};

const SKY: &str = "00-00-5E-FF-FE-00-53-01";
const DANTE: &str = "00-1D-C1-FF-FE-12-34-56";

/// `d` with a clock of `role` in `domain`.
fn with(mut d: Device, role: u8, domain: u8, f: impl FnOnce(&mut ClockEntry)) -> Device {
    let mut clock = ClockEntry {
        domain,
        role,
        ..ClockEntry::default()
    };
    f(&mut clock);
    d.clock = Some(DeviceClockEntry {
        clock,
        priority1: 250,
        priority2: 128,
        never_lead: false,
    });
    d
}

/// Named `name`, following `leader` (class 6, 100 ns), `off` ns away from it.
fn follows(name: &str, leader: &str, off: i64) -> Device {
    with(engine(name, name), role::FOLLOWING, 0, |c| {
        c.locked = true;
        c.known = known::LEADER_IDENTITY | known::LEADER_QUALITY | known::OFFSET;
        c.leader_identity = leader.into();
        (c.leader_priority1, c.leader_class) = (128, 6);
        (c.leader_accuracy, c.leader_variance) = (0x21, 0x4e5d);
        c.offset_ns = off;
    })
}

/// Named `name`, leading as `identity` with `class`.
fn leads(name: &str, identity: &str, class: u8) -> Device {
    with(engine(name, name), role::LEADING, 0, |c| {
        c.locked = true;
        c.known = known::OWN_IDENTITY | known::OWN_DATASET;
        c.own_identity = identity.into();
        (c.own_priority1, c.own_priority2) = (250, 128);
        (c.own_class, c.own_accuracy, c.own_variance) = (class, 0xfe, 0xffff);
    })
}

fn entry(d: &mut Device) -> &mut ClockEntry {
    &mut d.clock.as_mut().unwrap().clock
}

fn page(devices: &[Device]) -> ClockPage {
    clock_page(devices, |_| false, true)
}

/// Each row as "name: state (off)", with "!" where it is a fault.
fn rows(rows: &[Row]) -> Vec<String> {
    let one = |r: &Row| {
        let fault = if r.problem { "!" } else { "" };
        format!("{fault}{}: {} ({})", r.name, r.state, r.off)
    };
    rows.iter().map(one).collect()
}

#[test]
fn all_in_step_as_in_the_picture() {
    let mut desk = follows("Desk", SKY, 41_200);
    desk.devices_found.push(FoundDeviceEntry {
        name: "AVIOAO2".into(),
        address: "192.0.2.7".into(),
        caps: 1 << caps::DANTE_FOUND,
        ..FoundDeviceEntry::default()
    });
    let p = page(&[desk, follows("Amp", SKY, -8_400), follows("Bar", SKY, -640)]);
    assert!(p.ok);
    assert_eq!(p.title, "Everyone is in step");
    assert_eq!(p.lines, ["All follow Clock 00-00-5E-FF-FE-00-53-01"]);
    let [c] = &p.clocks[..] else {
        panic!("{:?}", p.clocks)
    };
    assert_eq!((c.id.as_ref(), c.domain.as_str()), (None, ""));
    let said = [
        "Locked to a time reference.",
        "Says it is right to within 100 ns.",
    ];
    assert_eq!(c.said, said);
    let wants = [
        "Amp: Locked (8 µs)",
        "Bar: Locked (640 ns)",
        "Desk: Locked (41 µs)",
    ];
    assert_eq!(rows(&c.follow), wants);
    let silent = ["AVIOAO2: Dante device: does not report its clock ()"];
    assert_eq!(rows(&p.silent), silent);
    assert_eq!(p.note, "This phone needs no clock. It plays what arrives.");
}

#[test]
fn never_locked_while_the_engine_says_it_is_not() {
    let mut amp = follows("Amp", SKY, 9_000_000);
    entry(&mut amp).locked = false;
    // Locked by its clock, and its alert that it is not stands yet.
    let mut bar = follows("Bar", SKY, 40);
    bar.alerts.push(AlertEntry {
        kind: AlertKind::ClockUnlocked.number(),
        ..AlertEntry::default()
    });
    let p = page(&[follows("Desk", SKY, 10), bar.clone(), amp]);
    assert!(!p.ok);
    // The worst is named.
    assert_eq!(p.title, "Amp and 1 more are not in step");
    assert_eq!(
        rows(&p.clocks[0].follow),
        [
            "!Amp: Hears the clock, but is not locked (9000 µs)",
            "!Bar: Hears the clock, but is not locked (40 ns)",
            "Desk: Locked (10 ns)",
        ]
    );
    let p = page(&[follows("Desk", SKY, 10), bar]);
    assert_eq!(p.title, "Bar is not in step");
}

#[test]
fn two_that_lead_at_once_are_said_first() {
    let mut late = follows("Late", "00-00-5E-FF-FE-00-53-0A", 7);
    entry(&mut late).locked = false;
    let a = leads("Desk", "00-00-5E-FF-FE-00-53-0A", 248);
    let b = leads("Amp", "00-00-5E-FF-FE-00-53-0B", 248);
    let p = page(&[a.clone(), b, late]);
    assert_eq!(p.title, "2 clocks lead at once");
    assert_eq!(p.lines[1], "Late is not in step");
    assert!(
        p.lines[0].starts_with("There must be only one."),
        "{:?}",
        p.lines
    );
    let names: Vec<_> = p.clocks.iter().map(|c| (&*c.name, &*c.domain)).collect();
    assert_eq!(names, [("Desk", "Domain 0"), ("Amp", "Domain 0")]);
    // One that leads while others follow another: the same fault.
    let p = page(&[a, follows("Bar", SKY, 1)]);
    assert_eq!((p.title.as_str(), p.ok), ("2 clocks lead at once", false));
}

#[test]
fn several_domains_are_said_plainly_and_one_clock_in_two_is_one() {
    let in_three = |identity: &str| {
        let mut d = follows("Bar", identity, 5);
        entry(&mut d).domain = 3;
        d
    };
    let p = page(&[follows("Desk", SKY, 5), in_three("00-00-5E-FF-FE-00-53-0A")]);
    assert_eq!(p.title, "2 separate clocks are in use");
    assert_eq!(p.lines, ["Devices on different clocks can drift apart."]);
    let domains: Vec<_> = p.clocks.iter().map(|c| c.domain.as_str()).collect();
    assert_eq!(domains, ["Domain 3", "Domain 0"]);
    let p = page(&[follows("Desk", SKY, 5), in_three(SKY)]);
    assert_eq!(
        (p.title.as_str(), p.clocks.len()),
        ("Everyone is in step", 1)
    );
}

#[test]
fn who_hears_nobody_is_out_of_step_only_where_somebody_leads() {
    let alone = || with(engine("Van", "Van"), role::ALONE, 0, |_| {});
    let p = page(&[follows("Desk", SKY, 5), alone()]);
    assert_eq!(p.title, "Van is not in step");
    assert_eq!(
        rows(&p.alone),
        ["!Van: Hears no clock, runs on its own time ()"]
    );
    let p = page(&[alone()]);
    assert_eq!(p.title, "Nobody leads");
    assert_eq!(p.lines, ["Each device runs on its own time."]);
    assert!(!p.ok);
}

#[test]
fn what_is_not_said_is_not_wrong_and_what_is_old_is_not_said() {
    let idle = with(engine("Bar", "Bar"), role::NONE, 0, |_| {});
    let mut gone = follows("Gone", SKY, 5);
    gone.reachable = false;
    let mut other = engine("Mixer", "Mixer");
    other.engine = Some(false);
    let mut odd = with(engine("Odd", "Odd"), 9, 0, |_| {});
    entry(&mut odd).locked = true;
    let all = [
        follows("Desk", SKY, 5),
        idle.clone(),
        gone,
        follows("Hung", SKY, 5),
        other,
        odd,
        engine("Old", "Old"),
    ];
    let p = clock_page(&all, |id| id == "Hung", false);
    assert!(p.ok);
    assert_eq!(p.title, "Everyone is in step");
    let lines = [
        "All follow Clock 00-00-5E-FF-FE-00-53-01",
        "2 devices do not answer. Their clocks are not known.",
    ];
    assert_eq!(p.lines, lines);
    assert_eq!(rows(&p.idle), ["Bar:  ()"]);
    assert_eq!(
        rows(&p.silent),
        [
            "Gone: Does not answer ()",
            "Hung: Does not answer ()",
            "Odd: Does not report its clock ()",
            "Old: Does not report its clock ()",
            "Mixer: Does not report its clock ()",
        ]
    );
    assert_eq!(p.note, "");
    let p = page(&[idle]);
    assert_eq!((p.title.as_str(), p.ok), ("No clock runs here now", true));
    let p = page(&[]);
    assert_eq!(p.title, "No device says anything of its clock");
    assert!(!p.ok && p.clocks.is_empty());
}

#[test]
fn a_leader_is_named_and_said_to_be_what_it_says() {
    // A Dante device, by the number its own announcement gives.
    let mut desk = follows("Desk", DANTE, 5);
    (
        entry(&mut desk).leader_class,
        entry(&mut desk).leader_accuracy,
    ) = (248, 0xfe);
    let mut aid = [0; 16];
    aid[..8].copy_from_slice(&[0x00, 0x1d, 0xc1, 0xff, 0xfe, 0x12, 0x34, 0x56]);
    desk.devices_found.push(FoundDeviceEntry {
        name: "AVIO".into(),
        address: "192.0.2.7".into(),
        caps: 1 << caps::DANTE_FOUND,
        aid,
        ..FoundDeviceEntry::default()
    });
    let p = page(&[desk]);
    assert_eq!(p.clocks[0].name, "AVIO");
    assert_eq!(p.clocks[0].said, ["Names no time reference."]);
    assert_eq!(p.silent, []);

    // An engine: the best by what each says, unless a person set it to lead.
    let mut desk = leads("Desk", "00-00-5E-FF-FE-00-53-0A", 6);
    entry(&mut desk).own_accuracy = 0x23;
    let mut amp = follows("Amp", "00-00-5E-FF-FE-00-53-0A", 5);
    {
        let c = entry(&mut amp);
        c.known |= known::OWN_IDENTITY | known::OWN_DATASET;
        c.own_identity = "00-00-5E-FF-FE-00-53-0B".into();
        (c.own_class, c.own_accuracy, c.own_priority1) = (248, 0xfe, 250);
    }
    let p = page(&[desk.clone(), amp.clone()]);
    assert_eq!(
        p.clocks[0].said,
        [
            "Locked to a time reference.",
            "Says it is right to within 1 µs.",
            "Best clock here."
        ]
    );
    assert_eq!(p.clocks[0].id.as_deref(), Some("Desk"));
    desk.clock.as_mut().unwrap().priority1 = 1;
    entry(&mut desk).own_class = 187;
    let p = page(&[desk, amp]);
    let said = &p.clocks[0].said;
    assert_eq!(said[0], "Has lost its time reference, and runs on.");
    assert_eq!(said.last().unwrap(), "Set to lead.");
}

#[test]
fn one_that_does_not_name_its_leader_is_with_the_only_one() {
    let mut amp = follows("Amp", SKY, 5);
    entry(&mut amp).known = known::OFFSET;
    let p = page(&[amp.clone(), follows("Desk", SKY, 5)]);
    assert!(p.ok);
    let amps = "Amp: Locked, but does not say to which clock (5 ns)";
    assert!(rows(&p.clocks[0].follow).contains(&amps.to_string()));
    entry(&mut amp).known = 0;
    let p = page(&[amp]);
    assert_eq!(p.clocks[0].name, "A clock without a name");
    assert_eq!(p.clocks[0].said, ["Does not say how good it is."]);
    assert_eq!(p.clocks[0].follow[0].off, "not said");
}

#[test]
fn a_distance_is_whole() {
    let is = |ns| off_by(ns);
    assert_eq!(
        [is(0), is(999), is(1_000), is(1_500)],
        ["0 ns", "999 ns", "1 µs", "2 µs"]
    );
    assert_eq!([is(9_999_499), is(9_999_500)], ["9999 µs", "10 ms"]);
    assert_eq!(
        [is(9_999_499_999), is(u64::MAX)],
        ["9999 ms", "18446744073 s"]
    );
}

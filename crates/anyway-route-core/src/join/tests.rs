// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

use super::document::*;
use super::words::*;
use super::*;
use std::net::Ipv4Addr;
use std::path::Path;

struct Dir(PathBuf);

impl Dir {
    fn new(tag: &str) -> Dir {
        let name = format!("anyway-route-join-{tag}-{}", std::process::id());
        let dir = std::env::temp_dir().join(name);
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        Dir(dir)
    }
}

impl Drop for Dir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

const OWN: [u8; 16] = [7; 16];

fn id(n: u8) -> Id {
    Id([n; 16])
}

fn network(n: u8, name: &str) -> Network {
    Network {
        uid: id(n),
        name: name.into(),
        subnet: format!("192.0.2.{n}/24"),
        seen: Seen {
            leaders: vec!["00-1D-C1-FF-FE-12-34-56".into()],
            ..Seen::default()
        },
    }
}

fn crossing(n: u8) -> Crossing {
    Crossing {
        uid: id(100 + n),
        from: id(2),
        to: id(1),
        name: format!("Mic {n} (Theatre)"),
        stream: format!("Mic {n}"),
        source: Ipv4Addr::new(198, 51, 100, 21),
        source_session: 5,
        first: 1,
        channels: 2,
        session_id: 6,
        origin: Ipv4Addr::new(192, 0, 2, 10),
        group: Ipv4Addr::new(239, 69, 1, n),
        port: 5004,
        ssrc: 9,
        device: String::new(),
    }
}

fn joined() -> Document {
    let mut d = Document {
        own_id: Id(OWN),
        ..Document::default()
    };
    let join = Join {
        uid: id(3),
        home: id(1),
        other: id(2),
        port: "eth1".into(),
        address: Ipv4Addr::new(198, 51, 100, 10),
        ask: false,
        on: true,
        computer: "Rack Pi".into(),
    };
    d.set_join(join, [network(1, "Arena"), network(2, "Theatre")]);
    assert!(d.add(crossing(1)) && d.add(crossing(2)));
    d
}

/// The file with `from` changed to `to`, and its checksum line made anew.
fn edited(d: &Document, from: &str, to: &str) -> String {
    let text = d.to_text().unwrap();
    assert!(text.contains(from), "{text}");
    let body = text.replace(from, to);
    let at = body.rfind(crate::store::CHECKSUM_PREFIX).unwrap();
    let body = &body[..at];
    format!("{body}{}", crate::store::checksum_line(body))
}

#[test]
fn what_is_written_is_read_again_and_the_copy_before_serves_a_damaged_file() {
    let dir = Dir::new("file");
    assert!(matches!(load(&dir.0), Loaded::None));
    let first = joined();
    save(&dir.0, &first).unwrap();
    let mut second = first.clone();
    second.crossings.pop();
    save(&dir.0, &second).unwrap();
    let read = |dir: &Path| match load(dir) {
        Loaded::Document(d) => *d,
        other => panic!("{other:?}"),
    };
    assert_eq!(read(&dir.0), second);

    let file = dir.0.join(NETWORKS_FILE);
    let text = std::fs::read_to_string(&file).unwrap();
    std::fs::write(&file, text.replace("239.69.1.1", "239.69.1.9")).unwrap();
    assert_eq!(read(&dir.0), first);
    assert!(dir.0.join("networks.toml.damaged").exists());
}

#[test]
fn a_file_with_more_than_this_version_does_is_left_alone() {
    let d = joined();
    let time = format!("time_from = \"{}\"", id(1));
    let changes = [
        ("version = 1", "version = 2"),
        ("kind = \"port\"", "kind = \"link\""),
        ("comes_back = \"itself\"", "comes_back = \"never\""),
        ("shift_ms = 8", "shift_ms = 3"),
        ("on = true", "on = true\nsecond = 1"),
        (&time, &format!("time_from = \"{}\"", id(2))),
    ];
    for (from, to) in changes {
        let read = Document::parse(&edited(&d, from, to));
        assert!(matches!(read, Err(Unread::Newer(_))), "{to}: {read:?}");
    }
    let dir = Dir::new("newer");
    let text = edited(&d, "version = 1", "version = 2");
    std::fs::write(dir.0.join(NETWORKS_FILE), &text).unwrap();
    let mut desk = Desk::default();
    assert!(desk.open(dir.0.clone(), OWN, true).is_some());
    assert!(!desk.is_wanted() && !desk.is_joined());
    desk.order("{\"n\": 4, \"do\": \"ports\"}");
    assert!(desk.take_orders().is_empty() && desk.facts().contains("\"n\":4,\"ok\":false"));
    let kept = std::fs::read_to_string(dir.0.join(NETWORKS_FILE)).unwrap();
    assert_eq!(kept, text);
}

#[test]
fn a_file_that_contradicts_itself_is_damaged() {
    let d = joined();
    for (from, to) in [
        ("239.69.1.2", "239.69.1.1"),
        ("239.69.1.2", "192.0.2.1"),
        ("channels = 2", "channels = 9"),
        ("first = 1", "first = 0"),
    ] {
        let read = Document::parse(&edited(&d, from, to));
        assert!(matches!(read, Err(Unread::Damaged(_))), "{to}: {read:?}");
    }
}

#[test]
fn a_copied_folder_joins_nothing() {
    let dir = Dir::new("copied");
    save(&dir.0, &joined()).unwrap();
    let mut desk = Desk::default();
    assert!(desk.open(dir.0.clone(), [8; 16], true).is_some());
    assert!(!desk.is_joined() && !desk.is_wanted());
    let mut own = Desk::default();
    assert_eq!(own.open(dir.0.clone(), OWN, true), None);
    assert!(own.is_joined() && own.is_wanted());
}

#[test]
fn nothing_runs_until_a_person_orders_something() {
    let dir = Dir::new("idle");
    let mut desk = Desk::default();
    assert!(!desk.is_wanted(), "a program that gave no folder");
    assert_eq!(desk.open(dir.0.clone(), OWN, true), None);
    assert!(!desk.is_wanted() && desk.facts().is_empty());
    desk.order("nonsense");
    desk.order("{\"n\": 1, \"do\": \"sing\"}");
    assert!(!desk.is_wanted());
    desk.order("{\"n\": 2, \"do\": \"look\", \"port\": \"198.51.100.10\"}");
    assert!(desk.is_wanted() && !desk.is_joined());
    let port = "198.51.100.10".to_string();
    let order = Order::Look { port };
    assert_eq!(desk.take_orders(), [Numbered { n: 2, order }]);
    for n in 0..100 {
        desk.order(&format!("{{\"n\": {n}, \"do\": \"ports\"}}"));
    }
    assert_eq!(desk.take_orders().len(), ORDERS);
}

#[test]
fn an_ended_join_keeps_what_was_brought_over_for_the_same_two_networks() {
    let mut d = joined();
    assert_eq!(d.carried().count(), 2);
    d.join.as_mut().unwrap().on = false;
    assert!(d.carried().count() == 0 && d.crossings.len() == 2);
    // Another network at the same port has none of them.
    let mut join = d.join.clone().unwrap();
    (join.on, join.other) = (true, id(4));
    d.set_join(join.clone(), [network(1, "Arena"), network(4, "Studio")]);
    assert_eq!(d.carried().count(), 0);
    join.other = id(2);
    d.set_join(join, [network(1, "Arena"), network(2, "Theatre")]);
    assert_eq!(d.carried().count(), 2);
    assert_eq!(Document::parse(&d.to_text().unwrap()), Ok(d));
}

#[test]
fn many_networks_leave_room_for_the_two_joined() {
    let mut d = joined();
    for n in 10..40 {
        let mut join = d.join.clone().unwrap();
        join.other = id(n);
        d.set_join(join, [network(1, "Arena"), network(n, "Tour")]);
    }
    assert!(d.networks.len() == 16 && d.network(id(1)).is_some() && d.network(id(39)).is_some());
    assert!(d.crossings.is_empty(), "their network is forgotten");
    assert_eq!(Document::parse(&d.to_text().unwrap()), Ok(d));
}

#[test]
fn long_facts_are_cut_to_what_a_controller_can_be_given() {
    let stream = |n: usize| StreamFacts {
        key: format!("sap 198.51.100.21 {n}"),
        name: format!("Stream {n} \u{1F3A4}").repeat(6),
        from: "198.51.100.21".into(),
        channels: 8,
        why: String::new(),
    };
    let facts = Facts {
        streams: (0..1000).map(stream).collect(),
        ..Facts::default()
    };
    let text = facts.to_text();
    assert!(text.len() <= 60_000);
    let read: serde_json::Value = serde_json::from_str(&text).unwrap();
    let listed = read["streams"].as_array().unwrap().len();
    assert!(listed > 100 && listed + read["more"].as_u64().unwrap() as usize == 1000);
}

const NAMES: Names = Names {
    home: "Arena",
    other: "Theatre",
    computer: "Rack Pi",
};

fn look(winner: Winner, jump_ns: Option<i64>) -> Look<'static> {
    Look {
        names: NAMES,
        done: true,
        home: Some("Booth".into()),
        own: false,
        other: Some("Playback 2".into()),
        domains: None,
        winner,
        jump_ns,
    }
}

#[test]
fn the_question_says_what_a_join_does_before_it_is_pressed() {
    let big = look(Winner::Home, Some(3_200_000_000));
    assert!(big.why_not().is_empty() && !big.is_small());
    let then = big.then();
    assert_eq!(
        then[0].text,
        "Theatre gets the time of Booth, through Rack Pi"
    );
    let now = "Time in Theatre jumps by 3.2 s. Sound there may stop for up to 2 s";
    assert_eq!(then[1].text, now);
    assert!(look(Winner::Home, Some(-400_000)).is_small());
    assert!(!look(Winner::Home, None).is_small());
    assert!(look(Winner::Same, None).is_small());
    assert!(look(Winner::Other, Some(0))
        .why_not()
        .contains("Arena’s has to be"));
    assert!(!look(Winner::OneNetwork, Some(0)).why_not().is_empty());
    let mut other = look(Winner::Home, Some(0));
    other.domains = Some((0, 3));
    assert!(other.why_not().contains("PTP domain 0, Theatre domain 3"));
    other = look(Winner::Home, Some(0));
    other.done = false;
    assert!(!other.why_not().is_empty());
}

#[test]
fn sound_comes_over_only_where_both_networks_are_known_and_on_one_time() {
    let who = || "00-1D-C1-FF-FE-12-34-56".to_string();
    for clock in [
        Clock::HomesTime,
        Clock::OwnTime,
        Clock::Same(who()),
        Clock::HomeLost,
    ] {
        assert!(clock.carries(), "{clock:?}");
    }
    for clock in [
        Clock::NoClock,
        Clock::NoPort,
        Clock::NoCable,
        Clock::Listening,
        Clock::HomeNotKnown,
        Clock::Circle,
        Clock::Better(who()),
        Clock::FalseName(who()),
        Clock::OneNetwork,
        Clock::Asked,
        Clock::Hangs,
        Clock::Ended,
    ] {
        assert!(!clock.carries(), "{clock:?}");
    }
}

#[test]
fn a_time_reads_as_a_person_says_it() {
    for (ns, text) in [
        (3_200_000_000, "3.2 s ahead"),
        (-400_000, "0.4 ms behind"),
        (36_000_000, "36 ms ahead"),
        (999_600_000, "1.0 s ahead"),
        (7_200_000_000_000, "2.0 h ahead"),
        (1_700_000_000_000_000_000, "19676 days ahead"),
        (i64::MIN, "106752 days behind"),
    ] {
        assert_eq!(apart(ns), text);
    }
}

fn told(fault: Option<(FaultKind, u64)>) -> Facts {
    let fault = fault.map(|(kind, since_ms)| Fault {
        kind,
        text: "no cable".into(),
        detail: "port eth1, 198.51.100.11. Sound from Theatre is silent".into(),
        since_ms,
    });
    Facts {
        join: Some(JoinFacts {
            home: "Arena".into(),
            other: "Theatre".into(),
            rows: Vec::new(),
            asks: None,
            make_primary: String::new(),
            leader: String::new(),
            accuracy: String::new(),
            devices: 3,
            port: "eth1, 198.51.100.11".into(),
            fault,
        }),
        ..Facts::default()
    }
}

#[test]
fn what_is_wrong_with_a_join_is_one_alert_and_ends_by_itself() {
    let d = Dir::new("alerts");
    let mut core = crate::core::Core::open(
        crate::store::Store::at(d.0.join("patch.toml")),
        None,
        "Rack Pi",
        None,
        vec!["Out 1".into()],
        true,
        0,
        1_000,
    );
    let alerts = |core: &crate::core::Core| -> Vec<(u8, String)> {
        let all = core.health().alerts().iter();
        all.map(|a| (a.kind.number(), a.text.clone())).collect()
    };
    core.join_told(10_000, &told(Some((FaultKind::Cable, 9_500))));
    assert!(alerts(&core).is_empty(), "half a second");
    core.join_told(12_000, &told(Some((FaultKind::Cable, 9_500))));
    let text = "no cable to the joined network: Theatre, port eth1, 198.51.100.11. Sound from Theatre is silent";
    assert_eq!(alerts(&core), [(54, text.to_string())]);
    core.join_told(20_000, &told(Some((FaultKind::Clock, 15_000))));
    assert_eq!(alerts(&core).iter().map(|a| a.0).collect::<Vec<_>>(), [55]);
    core.join_told(30_000, &told(Some((FaultKind::Time, 25_000))));
    assert_eq!(alerts(&core).iter().map(|a| a.0).collect::<Vec<_>>(), [56]);
    core.join_told(31_000, &told(None));
    assert!(alerts(&core).is_empty());
    core.join_told(40_000, &told(Some((FaultKind::Cable, 35_000))));
    core.join_told(41_000, &Facts::default());
    assert!(alerts(&core).is_empty(), "no longer joined");
}

#[test]
fn a_clock_lost_at_home_is_no_fault_of_the_join() {
    let n = Names {
        home: "Arena",
        other: "Theatre",
        computer: "Rack Pi",
    };
    let kind = |c: Clock| c.fault(&n, "eth1, 198.51.100.11").map(|f| f.0);
    for fine in [
        Clock::HomesTime,
        Clock::OwnTime,
        Clock::HomeLost,
        Clock::NoClock,
        Clock::Listening,
    ] {
        assert_eq!(kind(fine), None);
    }
    assert_eq!(kind(Clock::NoPort), Some(FaultKind::Cable));
    assert_eq!(kind(Clock::Better("X".into())), Some(FaultKind::Clock));
    for time in [Clock::HomeJumped(5), Clock::Asked, Clock::Circle] {
        assert_eq!(kind(time), Some(FaultKind::Time));
    }
}

#[test]
fn a_sources_name_is_kept_and_a_file_without_one_reads() {
    let mut d = joined();
    d.crossings = vec![crossing(1)];
    let without = d.to_text().unwrap();
    assert!(!without.contains("device = "), "{without}");
    assert_eq!(Document::parse(&without).unwrap(), d);
    d.crossings[0].device = "Choir desk".into();
    assert_eq!(Document::parse(&d.to_text().unwrap()).unwrap(), d);
}

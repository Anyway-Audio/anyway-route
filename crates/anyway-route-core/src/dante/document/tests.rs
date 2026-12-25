// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

use super::*;

pub(crate) fn own() -> Id {
    computer(1)
}

pub(crate) fn computer(n: u8) -> Id {
    Id([n; 16])
}

pub(crate) fn device(n: u8) -> Id {
    Id([0, 0x1d, 0xc1, 0xff, 0xfe, 0, 0, n, 0, 0, 0, 0, 0, 0, 0, 0])
}

pub(crate) fn receiver(n: u8) -> Receiver {
    Receiver {
        device: device(n),
        name: format!("Amp {n}"),
        model: "Example".into(),
        paired_unix_ms: 1_766_450_000_000,
    }
}

/// Numbers that look random and are the same at each run.
pub(crate) fn numbers(seed: u64) -> impl FnMut() -> u64 {
    let mut x = seed.wrapping_mul(0x9e37_79b9_7f4a_7c15) | 1;
    move || {
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        x.wrapping_mul(0x2545_f491_4f6c_dd1d)
    }
}

fn nothing_there() -> Avoid<'static> {
    Avoid {
        groups: BTreeSet::new(),
        sessions: Vec::new(),
        name: &|_| false,
    }
}

const HERE: Ipv4Addr = Ipv4Addr::new(192, 0, 2, 10);

fn add(d: &mut Document, by: Id, n: u8, random: &mut dyn FnMut() -> u64) -> Result<Id, LineError> {
    d.add_line(by, HERE, receiver(n), 2, 16, &nothing_there(), random)
}

/// A document of `lines` stereo lines, for receivers 1 and up.
pub(crate) fn doc(lines: u8) -> Document {
    let mut random = numbers(7);
    let mut d = Document::new(own(), "Studio A", &mut random);
    for n in 1..=lines {
        add(&mut d, own(), n, &mut random).unwrap();
    }
    d
}

pub(crate) fn source(stream: &str, from: u16) -> Source {
    Source {
        stream: stream.into(),
        from,
        sdp: None,
    }
}

/// Routes `stream` to channel `channel` of the first line.
pub(crate) fn route(d: &mut Document, channel: u16, stream: &str, from: u16) {
    let uid = d.lines[0].uid;
    d.set_route(own(), uid, channel, Some(source(stream, from)), 32)
        .unwrap();
}

#[test]
fn a_document_is_read_back_as_written() {
    let mut d = doc(3);
    route(&mut d, 1, "Stage box : 1", 2);
    route(&mut d, 2, "Ein \"Name\" = [mit] # allem, 'é'", 64);
    let uid = d.lines[2].uid;
    d.remove_line(uid).unwrap();
    d.learn_source("Stage box : 1", Some("device=aa"), Some("v=0\r\n"));
    let text = d.to_text().unwrap();
    assert_eq!(Document::parse(&text), Ok(d.clone()), "{text}");
    let shared = d.to_shared_text().unwrap();
    assert!(!shared.contains("own_id") && !shared.contains("sdp"));
    assert_eq!(Document::parse(&shared).unwrap().chosen(), d.chosen());
}

#[test]
fn a_new_line_takes_what_nobody_has() {
    let mut random = numbers(3);
    let mut d = Document::new(own(), "Studio A", &mut random);
    let taken = ["Anyway Out 1", "Anyway Out 3"];
    let avoid = Avoid {
        name: &|n| taken.contains(&n),
        ..nothing_there()
    };
    // The next number skips what is announced.
    for (n, number) in [(1, 2), (2, 4), (3, 5)] {
        let uid = d
            .add_line(own(), HERE, receiver(n), 2, 16, &avoid, &mut random)
            .unwrap();
        assert_eq!(d.line(uid).unwrap().number, number);
    }
    // A removed line's number is free again; its uid, group and session are not used again.
    let old = d.lines[0].clone();
    d.remove_line(old.uid).unwrap();
    let uid = add(&mut d, own(), 4, &mut random).unwrap();
    let new = d.line(uid).unwrap();
    assert_eq!(new.number, 1);
    assert_ne!((new.uid, new.group), (old.uid, old.group));

    // Every group but one is announced.
    let free = Ipv4Addr::new(239, 69, 3, 7);
    let all = (0..=255u8).flat_map(|a| (1..=254u8).map(move |b| Ipv4Addr::new(239, 69, a, b)));
    let avoid = Avoid {
        groups: all.filter(|g| *g != free).collect(),
        ..nothing_there()
    };
    let uid = d
        .add_line(own(), HERE, receiver(5), 8, 16, &avoid, &mut random)
        .unwrap();
    assert_eq!(d.line(uid).unwrap().group, free);
}

#[test]
fn what_a_line_cannot_be_is_refused_and_changes_nothing() {
    let mut random = numbers(5);
    let mut d = doc(2);
    let before = d.clone();
    let mut add = |d: &mut Document, r: Receiver, channels, most| {
        let made = d.add_line(
            own(),
            HERE,
            r,
            channels,
            most,
            &nothing_there(),
            &mut random,
        );
        made.unwrap_err()
    };
    assert_eq!(add(&mut d, receiver(3), 0, 16), LineError::BadChannels(0));
    assert_eq!(add(&mut d, receiver(3), 9, 16), LineError::BadChannels(9));
    assert_eq!(add(&mut d, receiver(2), 2, 16), LineError::Paired(2));
    let full = add(&mut d, receiver(3), 2, 2);
    assert_eq!(full.to_string(), "2 of 2 Dante lines in use");
    let nobody = Receiver {
        device: Id::default(),
        ..receiver(3)
    };
    assert_eq!(add(&mut d, nobody, 2, 16), LineError::NoIdentity);
    let odd = Receiver {
        name: "a\nb".into(),
        ..receiver(3)
    };
    assert!(matches!(add(&mut d, odd, 2, 16), LineError::BadText(_)));

    let (uid, line) = (d.lines[0].uid, d.lines[1].clone());
    let mut set = |uid, channel, s: Source, most| {
        d.set_route(own(), uid, channel, Some(s), most).unwrap_err()
    };
    let s = || source("Stage box : 1", 1);
    assert_eq!(set(Id([9; 16]), 1, s(), 32), LineError::UnknownLine);
    assert_eq!(set(uid, 0, s(), 32), LineError::UnknownChannel(0));
    assert_eq!(set(uid, 3, s(), 32), LineError::UnknownChannel(3));
    assert_eq!(
        set(uid, 1, source("Stage", 0), 32),
        LineError::UnknownChannel(0)
    );
    assert_eq!(
        set(uid, 1, source("Stage", 65), 32),
        LineError::UnknownChannel(65)
    );
    assert!(matches!(
        set(uid, 1, source("", 1), 32),
        LineError::BadText(_)
    ));
    assert_eq!(set(uid, 1, s(), 0), LineError::TooManySources { of: 0 });
    // No loops: by address, and by name where there is no description.
    assert_eq!(set(uid, 1, source("Anyway Out 2", 1), 32), LineError::Loop);
    let sdp = format!(
        "v=0\r\no=- 1 1 IN IP4 192.0.2.10\r\ns=Other\r\nc=IN IP4 {}/32\r\nt=0 0\r\nm=audio 5004 RTP/AVP 96\r\na=rtpmap:96 L24/48000/2\r\na=ptime:1\r\n",
        line.group
    );
    let looped = Source {
        sdp: Some(sdp),
        ..source("Other", 1)
    };
    assert_eq!(set(uid, 1, looped, 32), LineError::Loop);

    assert_eq!(d.set_delay(own(), 7), Err(LineError::BadDelay(7)));
    let one = |n: u8| Computer {
        id: computer(n),
        name: "x".into(),
    };
    for chain in [
        vec![],
        vec![one(1), one(1)],
        vec![one(1), one(2)],
        vec![one(0)],
    ] {
        assert_eq!(d.set_chain(own(), chain), Err(LineError::BadChain));
    }
    let accept = |d: &mut Document, uid, dev| d.accept_receiver(own(), uid, dev, "", 0);
    assert_eq!(accept(&mut d, uid, device(2)), Err(LineError::Paired(2)));
    assert_eq!(
        accept(&mut d, uid, Id::default()),
        Err(LineError::NoIdentity)
    );
    assert_eq!(
        d.remove_line(Id([9; 16])).unwrap_err(),
        LineError::UnknownLine
    );
    assert_eq!(d, before);
}

#[test]
fn the_sources_of_all_lines_are_counted_each_once() {
    let mut d = doc(2);
    let uids = [d.lines[0].uid, d.lines[1].uid];
    let mut set = |uid, c, s: &str| d.set_route(own(), uid, c, Some(source(s, 1)), 2);
    assert_eq!(set(uids[0], 1, "A"), Ok(true));
    assert_eq!(set(uids[1], 1, "A"), Ok(true), "one source, two lines");
    assert_eq!(set(uids[0], 2, "B"), Ok(true));
    assert_eq!(
        set(uids[1], 2, "C"),
        Err(LineError::TooManySources { of: 2 })
    );
    assert_eq!(
        set(uids[0], 2, "C"),
        Ok(true),
        "in the place of the last of B"
    );
}

#[test]
fn each_change_is_counted_once_and_learning_is_not() {
    let mut d = doc(1);
    let uid = d.lines[0].uid;
    let count = |d: &Document| (d.lines[0].change_count(), d.chain.changes[&own()]);
    assert_eq!(count(&d), (1, 1));
    route(&mut d, 1, "Stage box : 1", 2);
    assert_eq!(count(&d), (2, 1));
    // Learned.
    assert!(d.learn_source("Stage box : 1", Some("device=aa"), Some("v=0\r\n")));
    assert!(!d.learn_source("Stage box : 1", Some("device=aa"), None));
    assert!(!d.learn_source("Another", Some("device=bb"), None));
    assert!(d.learn_receiver(uid, "Amp left"));
    assert_eq!(count(&d), (2, 1));
    // The same again is a person's word: what was known of its unit is forgotten.
    route(&mut d, 1, "Stage box : 1", 2);
    assert_eq!(count(&d), (3, 1));
    assert_eq!(d.lines[0].routes[0].unit, None);
    // Nothing where there is nothing, and the delay it has, change nothing.
    assert_eq!(d.set_route(own(), uid, 2, None, 32), Ok(false));
    assert_eq!(d.set_delay(own(), 5), Ok(false));
    assert_eq!(d.set_delay(own(), 10), Ok(true));
    assert_eq!(count(&d), (3, 2));
    d.accept_receiver(own(), uid, device(8), "New", 5).unwrap();
    assert_eq!(count(&d), (4, 2));
    assert_eq!(
        d.lines[0].receiver.name, "Amp left",
        "it answers to that name"
    );
    assert_eq!(d.set_route(own(), uid, 1, None, 32), Ok(true));
    assert_eq!((count(&d), d.lines[0].routes.len()), ((5, 2), 0));
    // On another computer: a count of its own.
    d.set_route(computer(2), uid, 1, Some(source("A", 1)), 32)
        .unwrap();
    let line = &d.lines[0];
    assert_eq!((line.changes[&own()], line.changes[&computer(2)]), (5, 1));
    assert_eq!(line.by, computer(2));
}

#[test]
fn a_receivers_id_is_a_units() {
    let aid = [0, 0x1d, 0xc1, 0xff, 0xfe, 0, 0, 1, 0, 0, 0, 0, 0, 0, 0, 0];
    let unit = crate::network::device_id(&aid);
    assert_eq!(Id(aid).to_string(), unit);
    assert_eq!(Id::parse(&unit), Some(Id(aid)));
    for odd in [
        "",
        "001dc1fffe000001",
        &unit.to_uppercase().replace('0', "O"),
    ] {
        assert_eq!(Id::parse(odd), None);
    }
}

#[test]
fn text_that_contradicts_itself_is_refused() {
    let mut d = doc(2);
    route(&mut d, 1, "Stage box : 1", 2);
    let parse = |d: &Document| Document::parse(&d.to_text().unwrap());
    assert!(parse(&d).is_ok());
    type Fault = (&'static str, fn(&mut Document));
    let changes: Vec<Fault> = vec![
        ("a line twice", |d| d.lines[1].uid = d.lines[0].uid),
        ("no such delay", |d| d.chain.delay_ms = 3),
        ("nobody carries", |d| d.chain.computers.clear()),
        ("a group of the control blocks", |d| {
            d.lines[0].group = Ipv4Addr::new(224, 0, 1, 129)
        }),
        ("PTP's port", |d| d.lines[0].port = 319),
        ("nine channels", |d| d.lines[0].channels = 9),
        ("no session", |d| d.lines[0].session_id = 0),
        ("no computer's address", |d| {
            d.lines[0].origin = Ipv4Addr::new(239, 1, 1, 1)
        }),
        ("a channel past the last", |d| {
            d.lines[0].routes[0].channel = 3
        }),
        ("from channel 0", |d| d.lines[0].routes[0].from = 0),
        ("a channel twice", |d| {
            let r = d.lines[0].routes[0].clone();
            d.lines[0].routes.push(r);
        }),
        ("there and removed", |d| d.gone.push(d.lines[0].uid)),
        ("by nobody", |d| d.lines[0].by = Id([9; 16])),
        ("no changes", |d| d.chain.changes.clear()),
    ];
    for (what, change) in changes {
        let mut bad = d.clone();
        change(&mut bad);
        let read = parse(&bad);
        assert!(
            matches!(read, Err(ReadError::Contradicts(_))),
            "{what}: {read:?}"
        );
    }
    assert_eq!(
        Document::parse("version = 9\nx = 1"),
        Err(ReadError::Newer(9))
    );
    for syntax in ["", "x", "version = 1", "version = \"1\""] {
        assert!(matches!(Document::parse(syntax), Err(ReadError::Syntax(_))));
    }
}

/// Two that were apart: different lines join; of one line, the version made on the computer that
/// stands earlier in the chain holds, and the other can still be had.
#[test]
fn copies_that_were_apart_become_one() {
    let mut a = doc(2);
    a.chain.computers.push(Computer {
        id: computer(2),
        name: "Rack".into(),
    });
    let mut b = a.clone();
    b.own_id = Some(computer(2));
    let (one, two) = (a.lines[0].uid, a.lines[1].uid);
    let set = |d: &mut Document, by, uid, s: &str| {
        d.set_route(by, uid, 1, Some(source(s, 1)), 32).unwrap();
    };
    // Older and newer.
    set(&mut b, computer(2), one, "B");
    let merged = a.merge(&b).unwrap();
    assert_eq!(a.whose(&b, &merged), Holds::Given);
    assert_eq!(b.whose(&a, &b.merge(&a).unwrap()), Holds::Kept);
    assert_eq!(merged.own_id, Some(own()), "each its own");
    // Both sides changed line 1, and B line 2.
    set(&mut a, own(), one, "A");
    set(&mut b, computer(2), one, "B again");
    set(&mut b, computer(2), two, "B");
    let merged = a.merge(&b).unwrap();
    assert_eq!(a.whose(&b, &merged), Holds::Joined);
    assert_eq!(merged.chosen(), b.merge(&a).unwrap().chosen());
    let plays = |d: &Document, uid| d.line(uid).unwrap().routes[0].stream.clone();
    assert_eq!(plays(&merged, one), "A", "the earlier computer's");
    assert_eq!(plays(&merged, two), "B");
    assert_eq!(merged.kept_lines.len(), 1);
    // Taking the other is a change like any other, and settles it on both.
    let mut chosen = merged.clone();
    chosen.use_kept(own(), one).unwrap();
    assert_eq!(plays(&chosen, one), "B again");
    assert!(chosen.kept_lines.is_empty());
    let settled = b.merge(&chosen).unwrap();
    assert_eq!(settled.chosen(), chosen.chosen());
    // A line removed on one side stays removed, whatever the other did with it.
    let mut c = chosen.clone();
    c.remove_line(two).unwrap();
    set(&mut chosen, computer(2), two, "C");
    for m in [c.merge(&chosen).unwrap(), chosen.merge(&c).unwrap()] {
        assert!(m.line(two).is_none() && m.kept_lines.is_empty());
    }
    let mut other = doc(1);
    other.system = Id([3; 16]);
    assert_eq!(a.merge(&other), Err(LineError::OtherSystem(other.system)));
}

#[test]
fn two_lines_made_apart_with_one_address_are_not_both_sent() {
    let mut a = doc(1);
    let mut b = a.clone();
    add(&mut a, own(), 2, &mut numbers(1)).unwrap();
    add(&mut b, computer(2), 3, &mut numbers(2)).unwrap();
    b.lines[1].group = a.lines[1].group;
    let m = a.merge(&b).unwrap();
    assert_eq!(m.lines.len(), 3);
    let shares = m.lines.iter().filter(|l| m.shares_address(l)).count();
    assert_eq!(shares, 1);
}

/// Up to five computers that change their copies and pass them on at random, lose messages, and
/// at the end meet in any order: all come to one document; every change that was made is in it or
/// was followed by another that knew of it; a removed line never comes back.
#[test]
fn random_histories_come_to_one_document() {
    for seed in 1..=400u64 {
        let mut random = numbers(seed);
        let computers = 2 + (random() % 4) as u8;
        let first = Document::new(own(), "Studio A", &mut random);
        let mut copies: Vec<Document> = (1..=computers)
            .map(|n| Document {
                own_id: Some(computer(n)),
                ..first.clone()
            })
            .collect();
        let mut removed = BTreeSet::new();
        // Each change to a line: which, by whom, and the count it was.
        let mut made: Vec<(Id, Id, u64)> = Vec::new();
        let mut next = 1u8;
        for _ in 0..60 {
            let i = (random() % u64::from(computers)) as usize;
            let me = computer(i as u8 + 1);
            let any = random() as usize;
            let line = |d: &Document| d.lines.get(any % d.lines.len().max(1)).map(|l| l.uid);
            match random() % 10 {
                0 | 1 => {
                    if let Ok(uid) = add(&mut copies[i], me, next, &mut random) {
                        made.push((uid, me, 1));
                    }
                    next += 1;
                }
                2..=4 => {
                    if let Some(uid) = line(&copies[i]) {
                        let s = source(&format!("S{}", random() % 5), 1 + (random() % 4) as u16);
                        let channel = 1 + (random() % 2) as u16;
                        copies[i].set_route(me, uid, channel, Some(s), 32).unwrap();
                        made.push((uid, me, copies[i].line(uid).unwrap().changes[&me]));
                    }
                }
                5 => {
                    if let Some(uid) = line(&copies[i]).filter(|_| random().is_multiple_of(3)) {
                        copies[i].remove_line(uid).unwrap();
                        removed.insert(uid);
                    }
                }
                6 => {
                    let ms = DELAYS_MS[(random() % 2) as usize];
                    copies[i].set_delay(me, ms).unwrap();
                    if random().is_multiple_of(4) {
                        let to = Computer {
                            id: computer(1 + (random() % u64::from(computers)) as u8),
                            name: String::new(),
                        };
                        copies[i].set_chain(me, vec![to]).unwrap();
                    }
                }
                7 => {
                    let s = format!("S{}", random() % 5);
                    let unit = format!("device={}", random() % 3);
                    copies[i].learn_source(&s, Some(&unit), None);
                }
                _ => {
                    let j = (random() % u64::from(computers)) as usize;
                    let given = copies[j].to_shared_text().unwrap();
                    let given = Document::parse(&given).unwrap();
                    copies[i] = copies[i].merge(&given).unwrap();
                    assert_eq!(copies[i].own_id, Some(me));
                }
            }
        }
        // All meet, in orders of their own.
        let mut ends = Vec::new();
        for _ in 0..6 {
            let mut order: Vec<usize> = (0..copies.len()).collect();
            for k in (1..order.len()).rev() {
                order.swap(k, (random() % (k as u64 + 1)) as usize);
            }
            let mut all = copies[order[0]].clone();
            for k in &order[1..] {
                all = match random() % 2 {
                    0 => all.merge(&copies[*k]).unwrap(),
                    _ => copies[*k].merge(&all).unwrap(),
                };
            }
            // Two halves that met before they met each other.
            assert_eq!(all.merge(&all).unwrap(), all);
            ends.push(all.chosen());
        }
        let (left, right) = copies.split_at(copies.len() / 2);
        let half = |h: &[Document]| {
            let first = h[0].clone();
            h[1..].iter().fold(first, |a, d| a.merge(d).unwrap())
        };
        ends.push(half(left).merge(&half(right)).unwrap().chosen());
        for e in &ends[1..] {
            assert_eq!(*e, ends[0], "seed {seed}");
        }
        let end = &ends[0];
        for (uid, by, count) in made.iter().filter(|(u, ..)| !removed.contains(u)) {
            let mut versions = end.lines.iter().chain(&end.kept_lines);
            let has = versions.any(|l| l.uid == *uid && l.changes.get(by) >= Some(count));
            assert!(has, "seed {seed}: change {count} of {by} to {uid} is lost");
        }
        assert!(end.lines.iter().all(|l| !removed.contains(&l.uid)));
        assert_eq!(Document::parse(&end.to_text().unwrap()).as_ref(), Ok(end));
    }
}

/// One source is received once, so what is known of its unit is known for every channel: else a
/// restart could take whoever sends for the unit accepted.
#[test]
fn a_second_route_of_a_source_knows_its_unit_and_routing_again_forgets_it_everywhere() {
    let mut d = doc(1);
    route(&mut d, 1, "Stage box : 1", 1);
    d.learn_source("Stage box : 1", Some("device=aa"), Some("v=0\r\n"));
    route(&mut d, 2, "Stage box : 1", 2);
    let units = |d: &Document| -> Vec<Option<String>> {
        d.lines[0].routes.iter().map(|r| r.unit.clone()).collect()
    };
    assert_eq!(
        units(&d),
        [Some("device=aa".into()), Some("device=aa".into())]
    );
    // Another channel of it is no word on the unit; the same source again is.
    route(&mut d, 2, "Stage box : 1", 3);
    assert_eq!(
        units(&d),
        [Some("device=aa".into()), Some("device=aa".into())]
    );
    route(&mut d, 2, "Stage box : 1", 3);
    assert_eq!(units(&d), [None, None]);
    assert!(d.lines[0].routes.iter().all(|r| r.sdp.is_some()));
}

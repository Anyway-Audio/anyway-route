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
    // Nothing of a removed line is given again, its number not until all have been.
    let old = d.lines[0].clone();
    d.remove_line(old.uid).unwrap();
    let uid = add(&mut d, own(), 4, &mut random).unwrap();
    let new = d.line(uid).unwrap();
    assert_eq!(new.number, 6);
    let mut full = d.clone();
    full.last_number = MOST_NUMBER;
    let uid = add(&mut full, own(), 6, &mut random).unwrap();
    assert_eq!(full.line(uid).unwrap().number, 1);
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
    // Another system's too: it could carry this one's, and the sound would go round.
    assert_eq!(set(uid, 1, source("Anyway Out 9", 1), 32), LineError::Loop);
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
        ("another mark", |d| d.lines[0].past.mark.count += 1),
        ("from a later version", |d| {
            d.lines[0].past.before[0].count = 99
        }),
        ("a version at another address", |d| {
            let mut other = d.lines[0].clone();
            other.group = Ipv4Addr::new(239, 69, 9, 9);
            other.past.mark.id += 1;
            d.kept_lines.push(other);
        }),
        ("too many versions", |d| {
            for n in 0..=MAX_KEPT as u64 {
                let mut other = d.lines[0].clone();
                other.past.mark.id += 1 + n as u32;
                d.kept_lines.push(other);
            }
        }),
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
    set(&mut chosen, own(), one, "B again");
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
    let mut far = 0;
    // By hand: HISTORIES=20000 cargo test --release -p anyway-route-core random_histories
    let seeds = std::env::var("HISTORIES").ok().and_then(|n| n.parse().ok());
    for seed in 1..=seeds.unwrap_or(400u64) {
        let mut random = numbers(seed);
        // In some, computers are put back to a copy they had before, or two have one identity (a
        // cloned disk); in some, one line is changed far more often than its versions are named.
        let odd = seed.is_multiple_of(3);
        let long = seed.is_multiple_of(5);
        let steps = match (long, seed.is_multiple_of(100)) {
            (_, true) => 4_000,
            (long, _) => 60 + 540 * u64::from(long),
        };
        let computers = 2 + (random() % 4) as u8;
        let first = Document::new(own(), "Studio A", &mut random);
        let mut copies: Vec<Document> = (1..=computers)
            .map(|n| Document {
                own_id: Some(computer(n)),
                ..first.clone()
            })
            .collect();
        if odd {
            copies[1].own_id = Some(own());
        }
        let mut removed = BTreeSet::new();
        // Each change to a line: which, by whom, and the count it was.
        let mut made: Vec<(Id, Id, u64)> = Vec::new();
        let mut next = 1u8;
        let mut backups: Vec<Vec<Document>> = vec![Vec::new(); usize::from(computers)];
        for _ in 0..steps {
            let i = (random() % u64::from(computers)) as usize;
            // The first is seldom there, and only takes what the others have.
            let away = long && i == 0;
            if away && !random().is_multiple_of(steps / 10) {
                continue;
            }
            let me = match odd && i == 1 {
                true => computer(1),
                false => computer(i as u8 + 1),
            };
            let any = match long && !random().is_multiple_of(4) {
                true => 0,
                false => random() as usize,
            };
            if odd && random().is_multiple_of(12) {
                match (random() % 3, backups[i].is_empty()) {
                    (0, false) => {
                        let k = random() as usize % backups[i].len();
                        copies[i] = backups[i][k].clone();
                    }
                    _ => backups[i].push(copies[i].clone()),
                }
            }
            let line = |d: &Document| d.lines.get(any % d.lines.len().max(1)).map(|l| l.uid);
            match if away { 9 } else { random() % 10 } {
                0 | 1 if !long || copies[i].lines.len() < 3 => {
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
                    if let Some(uid) =
                        line(&copies[i]).filter(|_| !long && random().is_multiple_of(3))
                    {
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
                _ if long && !away && !random().is_multiple_of(12) => {}
                _ => {
                    let j = (random() % u64::from(computers)) as usize;
                    let given = copies[j].to_shared_text().unwrap();
                    let given = Document::parse(&given).unwrap();
                    copies[i] = copies[i].merge(&given).unwrap();
                    assert_eq!(copies[i].own_id, Some(me));
                }
            }
        }
        // Every version that some computer has now.
        let held: Vec<Line> = copies
            .iter()
            .flat_map(|d| d.lines.iter().chain(&d.kept_lines).cloned())
            .collect();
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
        let gone: BTreeSet<Id> = end.gone.iter().copied().collect();
        for v in held.iter().filter(|v| !gone.contains(&v.uid)) {
            let ends = || {
                let all = end.lines.iter().chain(&end.kept_lines);
                all.filter(|l| l.uid == v.uid)
            };
            let same = |l: &&Line| l.past.mark == v.past.mark;
            let from = ends().any(|l| is_older(v, l));
            assert!(
                ends().any(|l| same(&l)) || from,
                "seed {seed}: {v:?} is lost"
            );
            let named = |l: &Line| l.past.before.contains(&v.past.mark);
            far += u32::from(!ends().any(|l| same(&l) || named(l)));
        }
        assert!(end.agrees(&first).is_ok());
        // Where some were put back, a change can be gone with the only copy that had it.
        let made = made.iter().filter(|_| !odd);
        for (uid, by, count) in made.filter(|(u, ..)| !removed.contains(u)) {
            let mut versions = end.lines.iter().chain(&end.kept_lines);
            let has = versions.any(|l| l.uid == *uid && l.changes.get(by) >= Some(count));
            assert!(has, "seed {seed}: change {count} of {by} to {uid} is lost");
        }
        assert!(odd || end.lines.iter().all(|l| !removed.contains(&l.uid)));
        assert_eq!(Document::parse(&end.to_text().unwrap()).as_ref(), Ok(end));
    }
    assert!(far > 0, "some versions were older than any named");
}

fn plays(d: &Document, uid: Id) -> &str {
    &d.line(uid).unwrap().routes[0].stream
}

fn set(d: &mut Document, by: Id, uid: Id, stream: &str) {
    d.set_route(by, uid, 1, Some(source(stream, 1)), 32)
        .unwrap();
}

/// Found by the review: with the counts alone, a person's newest change on a computer that had been
/// put back to an old copy was lost without a word (one change after it) or beat the others' (three).
#[test]
fn a_change_after_an_old_copy_was_put_back_is_never_lost() {
    for changes in 1..=3 {
        let old = doc(2);
        let uid = old.lines[0].uid;
        let mut a = old.clone();
        set(&mut a, own(), uid, "X");
        set(&mut a, own(), uid, "Y");
        let mut b = a.clone();
        b.own_id = Some(computer(2));
        let mut a = old.clone();
        for k in 1..=changes {
            set(&mut a, own(), uid, &format!("NEW {k}"));
        }
        for m in [a.merge(&b).unwrap(), b.merge(&a).unwrap()] {
            let mut all = vec![plays(&m, uid).to_string()];
            all.extend(m.kept_lines.iter().map(|l| l.routes[0].stream.clone()));
            all.sort();
            assert_eq!(all, [format!("NEW {changes}"), "Y".into()]);
        }
    }
    // The same for two computers with one disk.
    let base = doc(1);
    let uid = base.lines[0].uid;
    let (mut a, mut b) = (base.clone(), base);
    set(&mut a, own(), uid, "A");
    set(&mut b, own(), uid, "B 1");
    set(&mut b, own(), uid, "B 2");
    let m = a.merge(&b).unwrap();
    assert_eq!((m.lines.len(), m.kept_lines.len()), (1, 1));
    // The same change to the same version is one change.
    let mut c = a.clone();
    set(&mut c, own(), uid, "C");
    let mut d = a.clone();
    set(&mut d, own(), uid, "C");
    assert_eq!(c.merge(&d).unwrap(), c);
}

/// Found by the review: the word a person gave for a source on one line cleared its unit on all, but
/// was counted for that line alone.
#[test]
fn a_unit_accepted_is_accepted_on_every_line_and_on_the_other_computer() {
    let mut a = doc(2);
    let (one, two) = (a.lines[0].uid, a.lines[1].uid);
    set(&mut a, own(), one, "Stage : 1");
    set(&mut a, own(), two, "Stage : 1");
    a.learn_source("Stage : 1", Some("OLD"), None);
    let mut b = a.clone();
    b.own_id = Some(computer(2));
    set(&mut a, own(), two, "Stage : 1");
    let early = a.merge(&b).unwrap();
    assert_eq!(early.known_of("Stage : 1").0, None, "not the old one again");
    a.learn_source("Stage : 1", Some("NEW"), None);
    let given = Document::parse(&a.to_shared_text().unwrap()).unwrap();
    let b = b.merge(&given).unwrap();
    for l in &b.lines {
        assert_eq!(l.routes[0].unit.as_deref(), Some("NEW"));
    }
    assert!(b.kept_lines.is_empty());
}

/// Found by the review: with a version kept beside a line, choosing another computer to carry the
/// lines changed what the line plays.
#[test]
fn choosing_who_carries_the_lines_changes_what_none_of_them_plays() {
    let one = |n: u8| Computer {
        id: computer(n),
        name: format!("C{n}"),
    };
    let mut a = doc(1);
    let uid = a.lines[0].uid;
    let mut b = a.clone();
    set(&mut a, own(), uid, "A's");
    set(&mut b, computer(2), uid, "B's");
    let mut m = a.merge(&b).unwrap();
    assert_eq!(plays(&m, uid), "A's");
    m.set_chain(own(), vec![one(2)]).unwrap();
    assert_eq!((plays(&m, uid), m.kept_lines.len()), ("A's", 1));
    // Also for one that only has the other version, in either order.
    for d in [m.merge(&b).unwrap(), b.merge(&m).unwrap()] {
        assert_eq!((plays(&d, uid), d.kept_lines.len()), ("A's", 1));
    }
    // A person settles it.
    set(&mut m, own(), uid, "A's");
    assert!(m.kept_lines.is_empty());
    assert!(m.merge(&b).unwrap().kept_lines.is_empty());

    // Of two chains, the one that holds can be chosen again, which settles it.
    let (mut a, mut b) = (doc(1), doc(1));
    a.set_delay(own(), 10).unwrap();
    b.set_chain(computer(2), vec![one(2)]).unwrap();
    let mut m = a.merge(&b).unwrap();
    assert_eq!(m.kept_chains.len(), 1);
    let (ms, who) = (m.chain.delay_ms, m.chain.computers.clone());
    assert_eq!(m.clone().set_chain(own(), who), Ok(true));
    assert_eq!(m.set_delay(own(), ms), Ok(true));
    assert!(m.kept_chains.is_empty());
}

pub(crate) const MOST: Most = Most {
    audio: u64::MAX,
    sources: 32,
    lines: 16,
    bytes: 512 * 1024,
};

/// The one door for what comes from elsewhere: whatever is wrong with it, nothing here changes.
#[test]
fn a_document_given_changes_no_line_but_by_what_a_person_chose() {
    let me = own();
    let take = |here: Option<&Document>, given: &Document| {
        Document::take(here, me, &given.to_shared_text().unwrap(), MOST)
    };
    let mut here = doc(3);
    route(&mut here, 1, "Stage box : 1", 2);
    let uid = here.lines[0].uid;
    // Another computer changes a line: taken; and what it changes besides is refused.
    let changed = |f: fn(&mut Line)| {
        let mut d = here.clone();
        set(&mut d, computer(2), uid, "Other");
        f(&mut d.lines[0]);
        d.lines[0].mark();
        d
    };
    let (doc_, holds) = take(Some(&here), &changed(|_| {})).unwrap();
    assert_eq!((plays(&doc_, uid), holds), ("Other", Holds::Given));
    assert_eq!(doc_.own_id, here.own_id, "its own stays");
    let moves: Vec<fn(&mut Line)> = vec![
        |l| l.group = Ipv4Addr::new(239, 1, 2, 3),
        |l| l.port = 5006,
        |l| l.session_id += 1,
        |l| l.origin = Ipv4Addr::new(192, 0, 2, 99),
        |l| l.number = 9,
        |l| l.channels = 8,
    ];
    for f in moves {
        let refused = take(Some(&here), &changed(f)).unwrap_err();
        assert!(matches!(refused, LineError::Moved(_)), "{refused:?}");
    }
    // Counts near the top: nothing could be counted after them.
    let ahead = |by: u64| {
        let mut d = here.clone();
        d.lines[0].changes.insert(computer(2), by);
        d.lines[0].by = computer(2);
        d.lines[0].past = Past::after(std::iter::once(&here.lines[0].past));
        d.lines[0].mark();
        d
    };
    assert_eq!(
        take(Some(&here), &ahead(1 << 53)),
        Err(LineError::Ahead),
        "refused"
    );
    assert_eq!(take(None, &ahead(1 << 53)), Err(LineError::Ahead));
    assert!(take(Some(&here), &ahead(1 << 10)).is_ok());
    // Rules by which this version cannot make packets.
    let mut newer = here.clone();
    newer.chain.rules = 2;
    count(&mut newer.chain.changes, computer(2));
    newer.chain.by = computer(2);
    newer.chain.mark();
    let refused = take(Some(&here), &newer).unwrap_err();
    assert!(matches!(refused, LineError::Newer(_)), "{refused:?}");
    // One that names 256 computers would leave no place for the next change.
    let mut many = here.clone();
    for n in 0..=255u8 {
        let mut id = [n; 16];
        id[15] = 1;
        many.lines[0].changes.insert(Id(id), 1);
    }
    many.lines[0].mark();
    let refused = take(Some(&here), &many).unwrap_err();
    assert!(matches!(refused, LineError::Unreadable(_)), "{refused:?}");
    // More lines than this computer sends, or two at one address: a line that is here would lose its
    // place to one that comes.
    let mut random = numbers(77);
    let mut more = here.clone();
    for n in 20..34 {
        let of = more.lines.len() + 1;
        more.add_line(
            computer(2),
            HERE,
            receiver(n),
            2,
            of,
            &nothing_there(),
            &mut random,
        )
        .unwrap();
    }
    assert_eq!(
        take(Some(&here), &more).unwrap_err(),
        LineError::LinesPast { lines: 17, of: 16 }
    );
    let carried = Computer {
        id: computer(2),
        name: String::new(),
    };
    let mut elsewhere = here.clone();
    elsewhere.set_chain(own(), vec![carried]).unwrap();
    let mut both = elsewhere.clone();
    both.lines.clone_from(&more.lines);
    assert!(take(Some(&elsewhere), &both).is_ok(), "it sends none");
    let mut twin = here.clone();
    let twins = add(&mut twin, computer(2), 20, &mut random).unwrap();
    let group = here.lines[0].group;
    twin.lines
        .iter_mut()
        .find(|l| l.uid == twins)
        .unwrap()
        .group = group;
    assert!(matches!(
        take(Some(&here), &twin),
        Err(LineError::SameAddress(_))
    ));
    // Longer than can be passed on.
    let small = Most { bytes: 500, ..MOST };
    let text = here.to_shared_text().unwrap();
    assert_eq!(
        Document::take(None, me, &text, small),
        Err(LineError::TooLong { most: 500 })
    );
}

/// Where there is no line there is no system yet: the first document with lines is taken, and one
/// without tells nothing.
#[test]
fn a_computer_without_lines_can_join_any_system() {
    let me = computer(9);
    let take = |here: Option<&Document>, given: &Document| {
        Document::take(here, me, &given.to_text().unwrap(), MOST)
    };
    let strangers = Document::new(computer(2), "x", &mut numbers(9));
    assert_eq!(take(None, &strangers), Err(LineError::Empty));
    let mut mine = doc(1);
    let uid = mine.lines[0].uid;
    mine.remove_line(uid).unwrap();
    mine.system = Id([3; 16]);
    let (taken, holds) = take(Some(&mine), &doc(2)).unwrap();
    assert_eq!((taken.lines.len(), holds), (2, Holds::Given));
    assert_eq!(taken.own_id, Some(me), "never the one that was given");
    let mut other = doc(1);
    other.system = Id([4; 16]);
    let refused = take(Some(&taken), &other);
    assert_eq!(refused, Err(LineError::OtherSystem(other.system)));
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

/// Found by the second review: a change made on an old copy, or on a cloned disk, was lost without a
/// word once the other side was 34 changes ahead.
#[test]
fn a_change_on_an_old_copy_is_kept_beside_hundreds_and_past_that_is_told() {
    let named = MAX_BEFORE + 1;
    for ahead in [1, 33, 34, 200, named, named + 1, 2 * MAX_BEFORE] {
        let old = doc(1);
        let uid = old.lines[0].uid;
        let mut far = old.clone();
        for k in 0..ahead {
            set(&mut far, own(), uid, &format!("F{k}"));
        }
        let mut back = old.clone();
        set(&mut back, own(), uid, "Newest");
        for m in [back.merge(&far).unwrap(), far.merge(&back).unwrap()] {
            let kept = m.kept_lines.len() == 1;
            let (told, _) = back.overtaken(own(), &m);
            assert_eq!((kept, told.is_empty()), (ahead <= named, kept), "{ahead}");
        }
    }
    // An ordinary old copy has nothing to tell.
    let mut a = doc(1);
    let uid = a.lines[0].uid;
    set(&mut a, own(), uid, "X");
    let was = a.clone();
    set(&mut a, own(), uid, "Y");
    assert_eq!(was.overtaken(own(), &a), (Vec::new(), false));
}

/// Every line and the chain changed as often as is remembered: a small device can still pass it on.
#[test]
fn a_document_changed_hundreds_of_times_can_be_given_to_a_small_device() {
    use crate::profile::Profile;
    let mut random = numbers(9);
    let mut d = Document::new(own(), "Studio A", &mut random);
    let who = [computer(1), computer(2)];
    for n in 1..=16 {
        d.add_line(
            own(),
            HERE,
            receiver(n),
            8,
            16,
            &nothing_there(),
            &mut random,
        )
        .unwrap();
    }
    let uids: Vec<Id> = d.lines.iter().map(|l| l.uid).collect();
    let unit = "device=001dc1fffe0000010000000000000000;from=192.0.2.100;session=192.0.2.100/1766450000;last=192.0.2.100@239.69.200.200:5004;by=announcement";
    for k in 0..MAX_BEFORE + 20 {
        let by = who[k % 2];
        for (n, uid) in uids.iter().enumerate() {
            let c = (k % 8) as u16 + 1;
            let s = source(&format!("Stage box {:02} : 1", (n * 8 + k % 8) % 32), c);
            d.set_route(by, *uid, c, Some(s), 32).unwrap();
        }
        d.set_delay(by, DELAYS_MS[1 - k % 2]).unwrap();
    }
    for n in 0..32 {
        d.learn_source(&format!("Stage box {n:02} : 1"), Some(unit), None);
    }
    let bytes = d.to_shared_text().unwrap().len();
    let most = Profile::Small.document_bytes();
    assert!(bytes < most, "{bytes} of {most}");
}

/// "I have done this" is kept with the line, counted as a change, and passed on. A route is no such word:
/// only a line of 0.1.0-beta.8, which could not keep one, counts as set up while it is in use, and after.
#[test]
fn a_line_is_set_up_by_a_persons_word_alone() {
    let mut random = numbers(5);
    let mut d = Document::new(own(), "Booth", &mut random);
    let uid = add(&mut d, own(), 1, &mut random).unwrap();
    assert!(!d.lines[0].is_set_up());
    d.set_route(own(), uid, 1, Some(source("Desk", 1)), 32)
        .unwrap();
    assert!(!d.lines[0].is_set_up(), "routed, and nobody said so");
    let before = d.clone();
    let count = d.lines[0].change_count();
    assert_eq!(d.say_set_up(own(), uid, true), Ok(true));
    assert_eq!(d.say_set_up(own(), uid, true), Ok(false), "said already");
    assert!(d.lines[0].is_set_up());
    assert_eq!(d.lines[0].change_count(), count + 1);
    for text in [d.to_text().unwrap(), d.to_shared_text().unwrap()] {
        assert!(Document::parse(&text).unwrap().lines[0].is_set_up());
    }
    // A copy that has the word is the newer one.
    assert!(before.merge(&d).unwrap().lines[0].is_set_up());
    d.set_route(own(), uid, 1, None, 32).unwrap();
    assert!(d.lines[0].is_set_up(), "not asked for again");
    assert_eq!(d.say_set_up(own(), uid, false), Ok(true));
    assert!(!d.lines[0].is_set_up());
    let nobody = Id([0x77; 16]);
    assert_eq!(
        d.say_set_up(own(), nobody, true),
        Err(LineError::UnknownLine)
    );
}

fn of_beta_8(d: &Document) -> Document {
    let text = d.to_text().unwrap();
    let kept = text.lines().filter(|l| !l.starts_with("set_up"));
    Document::parse(&kept.collect::<Vec<_>>().join("\n")).unwrap()
}

#[test]
fn a_line_of_a_file_before_the_word_counts_by_its_use() {
    let mut random = numbers(5);
    let mut d = Document::new(own(), "Booth", &mut random);
    let uid = add(&mut d, own(), 1, &mut random).unwrap();
    let mut idle = of_beta_8(&d);
    d.set_route(own(), uid, 1, Some(source("Desk", 1)), 32)
        .unwrap();
    let mut old = of_beta_8(&d);
    assert!(old.lines[0].is_set_up());
    old.set_route(own(), uid, 1, None, 32).unwrap();
    assert!(old.lines[0].is_set_up(), "in use once");
    // One that was not in use when this version took the file over.
    assert!(!idle.lines[0].is_set_up());
    idle.set_route(own(), uid, 1, Some(source("Desk", 1)), 32)
        .unwrap();
    assert!(!idle.lines[0].is_set_up());
}

/// The replacement has none of the settings: whatever was said, and whatever is routed, it is to be set up.
#[test]
fn a_replacement_is_to_be_set_up_again() {
    let mut random = numbers(5);
    let mut d = Document::new(own(), "Booth", &mut random);
    let uid = add(&mut d, own(), 1, &mut random).unwrap();
    d.set_route(own(), uid, 1, Some(source("Desk", 1)), 32)
        .unwrap();
    let old = of_beta_8(&d);
    d.say_set_up(own(), uid, true).unwrap();
    for mut d in [d, old] {
        assert!(d.lines[0].is_set_up());
        d.accept_receiver(own(), uid, device(8), "New", 5).unwrap();
        assert!(!d.lines[0].is_set_up());
        let kept = Document::parse(&d.to_text().unwrap()).unwrap();
        assert!(!kept.lines[0].is_set_up());
        d.set_route(own(), uid, 2, Some(source("Desk", 2)), 32)
            .unwrap();
        assert!(!d.lines[0].is_set_up());
        assert_eq!(d.say_set_up(own(), uid, true), Ok(true));
        assert!(d.lines[0].is_set_up());
    }
}

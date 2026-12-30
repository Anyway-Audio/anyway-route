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
        name: &|_| None,
    }
}

const HERE: Ipv4Addr = Ipv4Addr::new(192, 0, 2, 10);

/// A block named as receiver `r`, of `channels`, sent by the chain's first computer and made on
/// `by`, where that has room for `most` blocks; with `r` as its receiver, as a line of beta.8 had
/// one, for what is left of the receivers until the view of blocks (Task 9) takes them away.
#[allow(clippy::too_many_arguments)]
pub(crate) fn add_paired(
    d: &mut Document,
    by: Id,
    origin: Ipv4Addr,
    r: Receiver,
    channels: u16,
    most: usize,
    avoid: &Avoid<'_>,
    random: &mut dyn FnMut() -> u64,
) -> Result<Id, LineError> {
    let room = Most {
        audio: 0,
        sources: 0,
        lines: most,
        bytes: 0,
        blocks: most,
        channels: most * 8,
    };
    let first = d.chain.computers[0].clone();
    // Its limits as this test has them, for the one call.
    let limits = |n: usize| u16::try_from(n).unwrap_or(u16::MAX).max(1);
    let lifted = Computer {
        max_blocks: limits(most),
        max_channels: limits(most * 8),
        ..first.clone()
    };
    d.chain.computers[0] = lifted.clone();
    let made = d.add_block(by, origin, &r.name, channels, &lifted, room, avoid, random);
    d.chain.computers[0] = first;
    let uid = made?;
    let line = d.lines.iter_mut().find(|l| l.uid == uid).unwrap();
    line.receiver = r;
    line.mark();
    Ok(uid)
}

fn add(d: &mut Document, by: Id, n: u8, random: &mut dyn FnMut() -> u64) -> Result<Id, LineError> {
    add_paired(d, by, HERE, receiver(n), 2, 16, &nothing_there(), random)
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
        name: &|key| {
            taken
                .iter()
                .find(|n| name_key(n) == key)
                .map(|n| n.to_string())
        },
        ..nothing_there()
    };
    // The next number skips what is announced.
    for (n, number) in [(1, 2), (2, 4), (3, 5)] {
        let uid = add_paired(&mut d, own(), HERE, receiver(n), 2, 16, &avoid, &mut random).unwrap();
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
    let uid = add_paired(&mut d, own(), HERE, receiver(5), 8, 16, &avoid, &mut random).unwrap();
    assert_eq!(d.line(uid).unwrap().group, free);
}

#[test]
fn what_a_line_cannot_be_is_refused_and_changes_nothing() {
    let mut random = numbers(5);
    let mut d = doc(2);
    let before = d.clone();
    let mut add = |d: &mut Document, r: Receiver, channels, most| {
        let made = add_paired(
            d,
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
    assert_eq!(add(&mut d, receiver(3), 0, 16), LineError::BadSize(0));
    assert_eq!(add(&mut d, receiver(3), 9, 16), LineError::BadSize(9));
    let full = add(&mut d, receiver(3), 2, 2);
    assert_eq!(
        full.to_string(),
        "2 of 2 Dante output blocks on Studio A. Add a conductor, or put the block on another engine"
    );
    let odd = Receiver {
        name: "a\nb".into(),
        ..receiver(3)
    };
    assert_eq!(add(&mut d, odd, 2, 16), LineError::BadName);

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

    assert_eq!(
        d.set_block_delay(own(), uid, 7),
        Err(LineError::BadDelay(7))
    );
    let one = |n: u8| Computer {
        id: computer(n),
        name: "x".into(),
        ..Computer::default()
    };
    for chain in [vec![], vec![one(1), one(1)], vec![one(0)]] {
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
    assert_eq!(d.set_block_delay(own(), uid, 5), Ok(false));
    assert_eq!(d.set_block_delay(own(), uid, 10), Ok(true));
    assert_eq!(count(&d), (4, 1), "a change of the block, not of the chain");
    d.accept_receiver(own(), uid, device(8), "New", 5).unwrap();
    assert_eq!(count(&d), (5, 1));
    assert_eq!(
        d.lines[0].receiver.name, "Amp left",
        "it answers to that name"
    );
    assert_eq!(d.set_route(own(), uid, 1, None, 32), Ok(true));
    assert_eq!((count(&d), d.lines[0].routes.len()), ((6, 1), 0));
    // On another computer: a count of its own.
    d.set_route(computer(2), uid, 1, Some(source("A", 1)), 32)
        .unwrap();
    let line = &d.lines[0];
    assert_eq!((line.changes[&own()], line.changes[&computer(2)]), (6, 1));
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
        ("a label with a comma", |d| {
            d.lines[0].labels[0] = "Amp L, main".into()
        }),
        ("a label short", |d| {
            d.lines[0].labels.pop();
        }),
        ("a name past 63 bytes", |d| d.lines[0].name = "n".repeat(64)),
        ("no name", |d| d.lines[0].name.clear()),
        ("no such block delay", |d| d.lines[0].delay_ms = 7),
        ("no home", |d| d.lines[0].home = Id::default()),
        ("a block twice in the order", |d| {
            d.order.blocks = vec![d.lines[0].uid, d.lines[0].uid]
        }),
        ("an order by nobody", |d| d.order.by = Id([9; 16])),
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
    for syntax in ["", "x", "version = 1", "version = 2", "version = \"1\""] {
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
        ..Computer::default()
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
        let mut made_by: Vec<(Id, Id, u64)> = Vec::new();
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
                        let size = copies[i].line(uid).unwrap().channels;
                        let channel = 1 + (random() % u64::from(size)) as u16;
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
                6 if random().is_multiple_of(2) => {
                    let d = &mut copies[i];
                    let blocks = d.block_order();
                    match (random() % 6, line(d)) {
                        // As for lines: in a long history, few, so one is changed far more often.
                        (0, _) if !long || d.lines.len() < 3 => {
                            let name = format!("Block {next}");
                            // Now and then one not in the chain, which joins it.
                            let home = Computer {
                                id: computer(1 + (random() % u64::from(computers)) as u8),
                                name: "Pi".into(),
                                ..Computer::default()
                            };
                            let made = d.add_block(
                                me,
                                HERE,
                                &name,
                                BLOCK_SIZES[(random() % 4) as usize],
                                &home,
                                MOST,
                                &nothing_there(),
                                &mut random,
                            );
                            if let Ok(uid) = made {
                                made_by.push((uid, me, 1));
                            }
                            next += 1;
                        }
                        (1, Some(uid)) => {
                            let name = format!("Name {}", random() % 7);
                            if d.rename_block(me, uid, &name, &nothing_there()) == Ok(true) {
                                made_by.push((uid, me, d.line(uid).unwrap().changes[&me]));
                            }
                        }
                        (2, Some(uid)) => {
                            let label = format!("L{}", random() % 3);
                            if d.set_label(me, uid, 1, &label) == Ok(true) {
                                made_by.push((uid, me, d.line(uid).unwrap().changes[&me]));
                            }
                        }
                        (3, Some(uid)) => {
                            let ms = DELAYS_MS[(random() % 2) as usize];
                            if d.set_block_delay(me, uid, ms) == Ok(true) {
                                made_by.push((uid, me, d.line(uid).unwrap().changes[&me]));
                            }
                        }
                        (4, _) => {
                            let mut order = blocks;
                            for k in (1..order.len()).rev() {
                                order.swap(k, (random() % (k as u64 + 1)) as usize);
                            }
                            d.set_order(me, &order).unwrap();
                        }
                        _ => {
                            d.rebalance(me);
                        }
                    }
                }
                6 => {
                    let to = Computer {
                        id: computer(1 + (random() % u64::from(computers)) as u8),
                        name: String::new(),
                        ..Computer::default()
                    };
                    // The home of every block stays.
                    let c = &copies[i];
                    let home = |id: Id| c.lines.iter().any(|l| l.home == id);
                    let homes = c.chain.computers.iter().filter(|k| home(k.id));
                    let mut chain: Vec<Computer> = homes.cloned().collect();
                    if !chain.iter().any(|k| k.id == to.id) {
                        chain.push(to);
                    }
                    copies[i].set_chain(me, chain).unwrap();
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
                    let merged = copies[i].merge(&given);
                    copies[i] = merged.unwrap_or_else(|e| panic!("seed {seed}: {e:?}"));
                    assert_eq!(copies[i].own_id, Some(me));
                }
            }
        }
        made.append(&mut made_by);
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
        // One order on every computer, naming each block once.
        let order = end.block_order();
        let all: BTreeSet<Id> = end.lines.iter().map(|l| l.uid).collect();
        assert_eq!(order.len(), all.len(), "seed {seed}");
        assert_eq!(order.iter().copied().collect::<BTreeSet<_>>(), all);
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
        ..Computer::default()
    };
    let mut a = doc(1);
    let uid = a.lines[0].uid;
    let mut b = a.clone();
    set(&mut a, own(), uid, "A's");
    set(&mut b, computer(2), uid, "B's");
    let mut m = a.merge(&b).unwrap();
    assert_eq!(plays(&m, uid), "A's");
    m.set_chain(own(), vec![one(1), one(2)]).unwrap();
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
    a.set_chain(own(), vec![one(1), one(3)]).unwrap();
    b.set_chain(computer(2), vec![one(1), one(2)]).unwrap();
    let mut m = a.merge(&b).unwrap();
    assert_eq!(m.kept_chains.len(), 1);
    let who = m.chain.computers.clone();
    assert_eq!(m.set_chain(own(), who), Ok(true));
    assert!(m.kept_chains.is_empty());
}

pub(crate) const MOST: Most = Most {
    audio: u64::MAX,
    sources: 32,
    lines: 16,
    bytes: 512 * 1024,
    blocks: 16,
    channels: 128,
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
        |l| {
            l.channels = 8;
            l.labels.resize(8, String::new());
        },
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
        let r = receiver(n);
        add_paired(
            &mut more,
            computer(2),
            HERE,
            r,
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
        ..Computer::default()
    };
    let mut elsewhere = here.clone();
    elsewhere.chain.computers = vec![carried];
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
        add_paired(
            &mut d,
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
        for uid in &uids {
            d.set_block_delay(by, *uid, DELAYS_MS[1 - k % 2]).unwrap();
        }
    }
    for n in 0..32 {
        d.learn_source(&format!("Stage box {n:02} : 1"), Some(unit), None);
    }
    let bytes = d.to_shared_text().unwrap().len();
    let most = Profile::Small.document_bytes();
    assert!(bytes < most, "{bytes} of {most}");
}

/// beta.8's file as the Pi of the 12-28 bench had it, its names and addresses invented.
pub(crate) const BETA8: &str = include_str!("../store/dante-v1-beta8.toml");

fn pi(n: u8, name: &str) -> Computer {
    Computer {
        id: computer(n),
        name: name.into(),
        ..Computer::default()
    }
}

/// A new system on "Pi 2" (computer 1) with blocks of these sizes, named "B1" and up.
fn blocks(sizes: &[u16]) -> Document {
    let mut random = numbers(11);
    let mut d = Document::new(own(), "Pi 2", &mut random);
    for (k, size) in sizes.iter().enumerate() {
        let name = format!("B{}", k + 1);
        let home = pi(1, "Pi 2");
        d.add_block(
            own(),
            HERE,
            &name,
            *size,
            &home,
            MOST,
            &nothing_there(),
            &mut random,
        )
        .unwrap();
    }
    d
}

fn add_block(
    d: &mut Document,
    name: &str,
    channels: u16,
    home: &Computer,
    most: Most,
) -> Result<Id, LineError> {
    let mut random = numbers(u64::from(channels) + d.lines.len() as u64);
    d.add_block(
        own(),
        HERE,
        name,
        channels,
        home,
        most,
        &nothing_there(),
        &mut random,
    )
}

#[test]
fn a_beta8_file_reads_as_blocks_with_the_same_addresses() {
    let old = v1::shape(BETA8).unwrap();
    let d = Document::parse(BETA8).unwrap();
    assert_eq!(d.version, DOCUMENT_VERSION);
    assert_eq!(
        (d.system, d.own_id, d.last_number),
        (old.system, old.own_id, old.last_number)
    );
    assert_eq!(d.lines.len(), old.lines.len());
    let first = old.chain.computers[0].id;
    for (block, line) in d.lines.iter().zip(&old.lines) {
        let was = (
            line.uid,
            line.number,
            line.session_id,
            line.origin,
            line.group,
            line.port,
        );
        let is = (
            block.uid,
            block.number,
            block.session_id,
            block.origin,
            block.group,
            block.port,
        );
        assert_eq!(is, was);
        assert_eq!(block.channels, line.channels);
        assert_eq!(block.routes, line.routes);
        let b = line.uid.0;
        assert_eq!(
            block.ssrc(),
            u32::from_be_bytes([b[0], b[1], b[2], b[3]]).max(1)
        );
        assert_eq!(block.delay_ms, 10, "the chain's, as beta.8 had it");
        assert_eq!(block.home, first);
        assert_eq!(
            block.labels,
            vec![String::new(); usize::from(line.channels)]
        );
        assert_eq!(
            block.receiver,
            Receiver::default(),
            "a block has no receiver"
        );
        assert_eq!((&block.changes, &block.past), (&line.changes, &line.past));
    }
    let by_number: Vec<Id> = old.lines.iter().map(|l| l.uid).collect();
    assert_eq!(d.block_order(), by_number);
    assert_eq!(d.order.blocks, by_number);
    // Written as version 2, it reads back the same, and as no other version.
    let text = d.to_text().unwrap();
    assert!(text.starts_with("version = 2\n"), "{text}");
    assert!(!text.contains("[line.receiver]"), "{text}");
    assert_eq!(Document::parse(&text), Ok(d.clone()));
    // Two engines that read the same file meet as one.
    assert_eq!(d.merge(&Document::parse(BETA8).unwrap()), Ok(d.clone()));
}

#[test]
fn a_migrated_block_is_named_as_task_0_chose() {
    assert_eq!(MIGRATED_NAME, MigratedName::Receiver);
    let names = |text: &str, how| -> Vec<String> {
        let d = v1::read(text, how).unwrap();
        d.lines.iter().map(|l| l.name.clone()).collect()
    };
    let third = BETA8.replace("number = 2", "number = 3");
    assert_eq!(
        names(&third, MigratedName::LineName),
        ["Anyway Out 1", "Anyway Out 3"]
    );
    assert_eq!(
        names(BETA8, MigratedName::Receiver),
        ["Stage left amp", "Desk adapter"]
    );
    let twins = BETA8.replace("name = \"Stage left amp\"", "name = \"desk  Adapter \"");
    assert_eq!(
        names(&twins, MigratedName::Receiver),
        ["desk  Adapter", "Desk adapter 2"]
    );
    let parsed = Document::parse(BETA8).unwrap();
    assert_eq!(parsed.lines[0].name, "Stage left amp");
}

#[test]
fn a_long_receiver_name_is_cut_cleanly_and_the_file_still_loads() {
    let with = |name: &str| {
        BETA8.replacen(
            "name = \"Stage left amp\"",
            &format!("name = \"{name}\""),
            1,
        )
    };
    let first = |name: &str| {
        let text = with(name);
        let d = Document::parse(&text).expect("a file beta.8 wrote loads");
        d.lines[0].name.clone()
    };
    // 255 bytes, its 63rd byte just after a space: the cut does not end in one.
    let spaced = format!("{} {}", "a".repeat(62), "b".repeat(192));
    assert_eq!(spaced.len(), 255);
    assert_eq!(first(&spaced), "a".repeat(62));
    // Multibyte characters around byte 63: never cut in half.
    let split = format!("{}{}", "a".repeat(62), "\u{e9}".repeat(100));
    assert_eq!(first(&split), "a".repeat(62));
    let whole = format!("{}\u{e9}{}", "a".repeat(61), "b".repeat(100));
    assert_eq!(first(&whole), format!("{}\u{e9}", "a".repeat(61)));
    let after = format!("{}\u{e9} {}", "a".repeat(60), "b".repeat(100));
    assert_eq!(first(&after), format!("{}\u{e9}", "a".repeat(60)));
}

#[test]
fn a_migrated_block_keeps_an_odd_size() {
    let odd = BETA8.replacen("channels = 2", "channels = 3", 1);
    let d = Document::parse(&odd).unwrap();
    assert_eq!((d.lines[0].channels, d.lines[0].labels.len()), (3, 3));
    assert_eq!(Document::parse(&d.to_text().unwrap()), Ok(d));
}

#[test]
fn a_new_block_of_3_is_refused() {
    let mut d = blocks(&[]);
    let before = d.clone();
    for size in [0, 3, 5, 6, 7, 9, 16] {
        assert_eq!(
            add_block(&mut d, "X", size, &pi(1, "Pi 2"), MOST),
            Err(LineError::BadSize(size))
        );
    }
    assert_eq!(d, before);
    assert_eq!(BLOCK_SIZES, [1, 2, 4, 8]);
    for (k, size) in BLOCK_SIZES.into_iter().enumerate() {
        let uid = add_block(&mut d, &format!("X{k}"), size, &pi(1, "Pi 2"), MOST).unwrap();
        let block = d.line(uid).unwrap();
        assert_eq!(
            (block.channels, block.labels.len()),
            (size, usize::from(size))
        );
        assert_eq!((block.delay_ms, block.home), (DELAYS_MS[0], own()));
        assert_eq!(block.receiver, Receiver::default());
    }
    assert_eq!(
        LineError::BadSize(3).to_string(),
        "a Dante output block has 1, 2, 4 or 8 channels, not 3"
    );
}

#[test]
fn a_name_like_another_in_case_or_spaces_is_refused() {
    let mut d = blocks(&[]);
    let home = pi(1, "Pi 2");
    let amps = add_block(&mut d, " Stage amps ", 8, &home, MOST).unwrap();
    assert_eq!(
        d.line(amps).unwrap().name,
        "Stage amps",
        "kept without its outer spaces"
    );
    let before = d.clone();
    for like in ["Stage Amps", "Stage amps ", "  stage   AMPS", "STAGE  AMPS"] {
        let refused = add_block(&mut d, like, 2, &home, MOST);
        assert_eq!(
            refused,
            Err(LineError::NameTaken("Stage amps".into())),
            "{like:?}"
        );
    }
    let foyer = add_block(&mut d, "Foyer", 2, &home, MOST).unwrap();
    let renamed = d.rename_block(own(), foyer, "stage amps", &nothing_there());
    assert_eq!(renamed, Err(LineError::NameTaken("Stage amps".into())));
    // Its own name in other letters is no other's.
    assert_eq!(
        d.rename_block(own(), amps, "Stage Amps", &nothing_there()),
        Ok(true)
    );
    assert_eq!(
        d.rename_block(own(), amps, "Stage Amps", &nothing_there()),
        Ok(false)
    );
    // A stream announced: the core asks by `name_key`, and is told the stream's own name.
    let announced = |key: &str| (key == "lobby speakers").then(|| "Lobby  speakers".to_string());
    let avoid = Avoid {
        name: &announced,
        ..nothing_there()
    };
    let mut random = numbers(4);
    let made = d.add_block(
        own(),
        HERE,
        "lobby speakers",
        2,
        &home,
        MOST,
        &avoid,
        &mut random,
    );
    assert_eq!(made, Err(LineError::NameTaken("Lobby  speakers".into())));
    let renamed = d.rename_block(own(), foyer, "LOBBY speakers", &avoid);
    assert_eq!(renamed, Err(LineError::NameTaken("Lobby  speakers".into())));
    assert_eq!(d.lines.len(), before.lines.len() + 1);
    assert_eq!(name_key("  Stage \t amps "), "stage amps");
    for like in ["Stage Amps", "Stage amps ", "lobby SPEAKERS"] {
        let refused = d.rename_block(own(), foyer, like, &avoid);
        assert!(matches!(refused, Err(LineError::NameTaken(_))), "{like:?}");
    }
    let words = LineError::NameTaken("Stage amps".into()).to_string();
    assert!(words.contains("Stage amps"), "{words}");
}

#[test]
fn a_label_with_a_comma_cr_or_lf_or_past_40_bytes_is_refused() {
    let mut d = blocks(&[2]);
    let uid = d.lines[0].uid;
    let before = d.clone();
    for bad in [
        "Amp L, main",
        "a\rb",
        "a\nb",
        "a\u{7}b",
        &"x".repeat(41),
        &"é".repeat(21),
    ] {
        assert_eq!(
            d.set_label(own(), uid, 1, bad),
            Err(LineError::BadLabel),
            "{bad:?}"
        );
    }
    assert_eq!(
        d.set_label(own(), uid, 3, "Sub"),
        Err(LineError::UnknownChannel(3))
    );
    assert_eq!(
        d.set_label(own(), uid, 0, "Sub"),
        Err(LineError::UnknownChannel(0))
    );
    assert_eq!(
        d.set_label(own(), Id([9; 16]), 1, "Sub"),
        Err(LineError::UnknownLine)
    );
    assert_eq!(d, before);
    assert_eq!(d.set_label(own(), uid, 2, &"x".repeat(40)), Ok(true));
    assert_eq!(d.set_label(own(), uid, 1, "Amp L"), Ok(true));
    assert_eq!(d.lines[0].labels, ["Amp L".to_string(), "x".repeat(40)]);
    assert_eq!(
        d.set_label(own(), uid, 1, ""),
        Ok(true),
        "a label can be taken away"
    );
}

#[test]
fn a_name_past_63_bytes_is_refused() {
    let mut d = blocks(&[]);
    let home = pi(1, "Pi 2");
    for bad in [
        "",
        "   ",
        "a\nb",
        "a\u{0}b",
        &"n".repeat(64),
        &"é".repeat(32),
    ] {
        assert_eq!(
            add_block(&mut d, bad, 2, &home, MOST),
            Err(LineError::BadName),
            "{bad:?}"
        );
    }
    let uid = add_block(&mut d, &"n".repeat(63), 2, &home, MOST).unwrap();
    let long = "m".repeat(64);
    assert_eq!(
        d.rename_block(own(), uid, &long, &nothing_there()),
        Err(LineError::BadName)
    );
}

#[test]
fn the_seventeenth_block_on_an_engine_is_refused_and_another_engine_has_room() {
    let mut d = blocks(&[1; 16]);
    let (a, b) = (pi(1, "Pi 2"), pi(2, "Rack PC"));
    let before = d.clone();
    let refused = add_block(&mut d, "Seventeen", 1, &a, MOST);
    assert_eq!(
        refused,
        Err(LineError::TooManyBlocks {
            on: "Pi 2".into(),
            of: 16
        })
    );
    assert_eq!(
        refused.unwrap_err().to_string(),
        "16 of 16 Dante output blocks on Pi 2. Add a conductor, or put the block on another engine"
    );
    assert_eq!(d, before, "refused before anything changes");
    let uid = add_block(&mut d, "Seventeen", 1, &b, MOST).unwrap();
    assert_eq!(d.line(uid).unwrap().home, computer(2));
    assert_eq!(
        d.chain.computers.last(),
        Some(&b),
        "a home not in the chain is put at its end"
    );
    assert_eq!(d.blocks_on(computer(1)), (16, 16));
    assert_eq!(d.blocks_on(computer(2)), (1, 1));
    // The small profile, here by what this engine takes, and for another by what it wrote.
    let small = Most {
        blocks: 4,
        channels: 32,
        ..MOST
    };
    let mut d = blocks(&[2; 4]);
    let refused = add_block(&mut d, "Fifth", 2, &a, small);
    assert_eq!(
        refused,
        Err(LineError::TooManyBlocks {
            on: "Pi 2".into(),
            of: 4
        })
    );
    let tiny = Computer {
        max_blocks: 4,
        max_channels: 32,
        ..pi(3, "Pi 3")
    };
    for k in 0..4 {
        add_block(&mut d, &format!("T{k}"), 8, &tiny, MOST).unwrap();
    }
    let refused = add_block(&mut d, "T4", 1, &tiny, MOST);
    assert_eq!(
        refused,
        Err(LineError::TooManyBlocks {
            on: "Pi 3".into(),
            of: 4
        })
    );
}

#[test]
fn the_channel_limit_binds_before_the_blocks_do() {
    let twelve = Most {
        channels: 12,
        ..MOST
    };
    let a = pi(1, "Pi 2");
    let mut d = blocks(&[]);
    add_block(&mut d, "One", 8, &a, twelve).unwrap();
    let refused = add_block(&mut d, "Two", 8, &a, twelve);
    assert_eq!(
        refused,
        Err(LineError::TooManyChannels {
            on: "Pi 2".into(),
            of: 12
        })
    );
    add_block(&mut d, "Two", 4, &a, twelve).unwrap();
    // Blocks are checked first, then channels.
    let both = Most {
        blocks: 2,
        ..twelve
    };
    let refused = add_block(&mut d, "Three", 8, &a, both);
    assert_eq!(
        refused,
        Err(LineError::TooManyBlocks {
            on: "Pi 2".into(),
            of: 2
        })
    );
}

#[test]
fn a_rename_label_delay_home_or_order_counts_one_change_and_learning_none() {
    let mut d = blocks(&[2, 2]);
    let (one, two) = (d.lines[0].uid, d.lines[1].uid);
    d.chain.computers.push(pi(2, "Rack PC"));
    let count = |d: &Document| {
        let line = d.line(one).unwrap().change_count();
        (
            line,
            changes_in(&d.order.changes),
            changes_in(&d.chain.changes),
        )
    };
    let start = count(&d);
    let nobody = nothing_there();
    assert_eq!(d.rename_block(own(), one, "Stage amps", &nobody), Ok(true));
    assert_eq!(d.rename_block(own(), one, "Stage amps", &nobody), Ok(false));
    assert_eq!(count(&d), (start.0 + 1, start.1, start.2));
    assert_eq!(d.set_label(own(), one, 1, "Amp L"), Ok(true));
    assert_eq!(d.set_label(own(), one, 1, "Amp L"), Ok(false));
    assert_eq!(d.set_block_delay(own(), one, 10), Ok(true));
    assert_eq!(d.set_block_delay(own(), one, 10), Ok(false));
    assert_eq!(
        d.set_block_delay(own(), one, 7),
        Err(LineError::BadDelay(7))
    );
    assert_eq!(d.set_home(own(), one, computer(2), None), Ok(true));
    assert_eq!(d.set_home(own(), one, computer(2), None), Ok(false));
    assert_eq!(
        d.set_home(own(), one, computer(9), None),
        Err(LineError::NobodyHere)
    );
    assert_eq!(count(&d), (start.0 + 4, start.1, start.2));
    assert_eq!(d.set_order(own(), &[two, one]), Ok(true));
    assert_eq!(d.set_order(own(), &[two, one]), Ok(false));
    assert!(d.rebalance(own()));
    assert_eq!(d.order.rebalance, 1);
    assert_eq!(count(&d), (start.0 + 4, start.1 + 2, start.2));
    // Learned: nothing is counted.
    d.set_route(own(), one, 1, Some(source("Stage box : 1", 1)), 32)
        .unwrap();
    let routed = count(&d);
    assert!(d.learn_source("Stage box : 1", Some("device=aa"), Some("v=0\r\n")));
    assert_eq!(count(&d), routed);
    // Each on the computer it was made on, and the other block untouched.
    let block = d.line(one).unwrap();
    assert_eq!(
        (block.name.as_str(), block.labels[0].as_str()),
        ("Stage amps", "Amp L")
    );
    assert_eq!(
        (block.delay_ms, block.home, block.by),
        (10, computer(2), own())
    );
    assert_eq!(d.line(two).unwrap().change_count(), 1);
    assert_eq!(Document::parse(&d.to_text().unwrap()), Ok(d.clone()));
}

#[test]
fn the_order_puts_a_new_block_last_and_forgets_a_removed_one() {
    let mut d = blocks(&[2, 2, 2]);
    let [a, b, c] = [0, 1, 2].map(|k| d.lines[k].uid);
    assert_eq!(d.block_order(), [a, b, c]);
    d.set_order(own(), &[c, a, b]).unwrap();
    let new = add_block(&mut d, "Last", 1, &pi(1, "Pi 2"), MOST).unwrap();
    assert_eq!(d.block_order(), [c, a, b, new]);
    d.remove_line(a).unwrap();
    assert_eq!(d.block_order(), [c, b, new]);
    // Named in part: those it does not name follow, by number.
    d.set_order(own(), &[new]).unwrap();
    assert_eq!(d.block_order(), [new, b, c]);
}

#[test]
fn set_order_refuses_an_id_twice_or_not_a_block() {
    let mut d = blocks(&[2, 2]);
    let (a, b) = (d.lines[0].uid, d.lines[1].uid);
    d.remove_line(b).unwrap();
    let before = d.clone();
    for bad in [vec![a, a], vec![Id([9; 16])], vec![a, b]] {
        assert_eq!(
            d.set_order(own(), &bad),
            Err(LineError::BadOrder),
            "{bad:?}"
        );
    }
    assert_eq!(d, before);
}

#[test]
fn rebalance_counts_one_change_of_the_order() {
    let mut d = blocks(&[2]);
    let was = d.order.clone();
    assert!(d.rebalance(computer(2)));
    assert_eq!(d.order.rebalance, was.rebalance + 1);
    assert_eq!(d.order.changes[&computer(2)], 1);
    assert_eq!(d.order.by, computer(2));
    assert_eq!(d.order.blocks, was.blocks);
    assert!(is_older(&was, &d.order));
    // Two pressed apart are two changes, and both are kept until one holds.
    let mut other = d.clone();
    d.rebalance(own());
    other.rebalance(computer(2));
    let m = d.merge(&other).unwrap();
    assert_eq!(m.order.rebalance, d.order.rebalance);
    assert_eq!(m.kept_orders.len(), 1);
}

#[test]
fn two_orders_set_apart_settle_alike_whichever_merges_first() {
    let mut a = blocks(&[2, 2, 2]);
    let [x, y, z] = [0, 1, 2].map(|k| a.lines[k].uid);
    a.chain.computers.push(pi(2, "Rack PC"));
    let mut b = a.clone();
    b.own_id = Some(computer(2));
    a.set_order(own(), &[z, y, x]).unwrap();
    b.set_order(computer(2), &[y, x, z]).unwrap();
    let (ab, ba) = (a.merge(&b).unwrap(), b.merge(&a).unwrap());
    assert_eq!(ab.chosen(), ba.chosen());
    assert_eq!(
        ab.block_order(),
        [z, y, x],
        "made on the computer first in the chain"
    );
    assert_eq!(ab.kept_orders.len(), 1);
    assert_eq!(ab.whose(&b, &ab), Holds::Kept);
    // Set again, it settles everywhere.
    let mut settled = ab.clone();
    settled.set_order(own(), &[z, y, x]).unwrap();
    assert!(settled.kept_orders.is_empty());
    assert!(b.merge(&settled).unwrap().kept_orders.is_empty());
    let text = settled.to_text().unwrap();
    assert_eq!(Document::parse(&text), Ok(settled));
}

#[test]
fn a_version_3_document_is_newer() {
    let text = BETA8.replace("version = 1", "version = 3");
    assert_eq!(Document::parse(&text), Err(ReadError::Newer(3)));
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

/// A description at 192.0.2.10 of `name`, sent to 239.69.200.1 (no block's of this system), saying
/// `keywords` where given.
fn described(name: &str, keywords: Option<&str>) -> String {
    let words = keywords.map_or(String::new(), |k| format!("a=keywds:{k}\r\n"));
    format!(
        "v=0\r\no=- 7 1 IN IP4 192.0.2.10\r\ns={name}\r\n{words}c=IN IP4 239.69.200.1/32\r\nt=0 0\r\nm=audio 5004 RTP/AVP 96\r\na=rtpmap:96 L24/48000/2\r\na=ptime:1\r\n"
    )
}

fn described_source(name: &str, keywords: Option<&str>) -> Source {
    Source {
        sdp: Some(described(name, keywords)),
        ..source(name, 1)
    }
}

/// Another system's block, renamed as anybody's stream may be: its description says what it is.
#[test]
fn a_block_named_like_any_stream_is_still_refused_as_a_source() {
    let mut d = doc(2);
    let uid = d.lines[0].uid;
    let block = described_source("Stage amps", Some(BLOCK_KEYWORDS));
    assert_eq!(
        d.set_route(own(), uid, 1, Some(block), 32),
        Err(LineError::Loop)
    );
    // The same name, described as nothing in particular, is anybody's stream.
    let stream = described_source("Stage amps", None);
    assert_eq!(d.set_route(own(), uid, 1, Some(stream), 32), Ok(true));
}

/// F9: the name says nothing where the description says something else.
#[test]
fn a_stream_named_anyway_out_3_with_other_keywords_is_routable() {
    assert!(!is_block("Anyway Out 3", Some("Stage")));
    let mut d = doc(2);
    let uid = d.lines[0].uid;
    let other = described_source("Anyway Out 3", Some("Stage"));
    assert_eq!(d.set_route(own(), uid, 1, Some(other), 32), Ok(true));
}

/// F9: beta.8's lines say nothing in their descriptions; their names tell them, until the release
/// after the next.
#[test]
fn a_beta8_line_named_anyway_out_3_without_keywords_is_a_block() {
    assert!(is_block("Anyway Out 3", None));
    assert!(is_block("Stage amps", Some(BLOCK_KEYWORDS)));
    assert!(!is_block("Stage amps", None));
    assert!(!is_block("Anyway Out 3 ", None));
    let mut d = doc(2);
    let uid = d.lines[0].uid;
    let beta8 = described_source("Anyway Out 3", None);
    assert_eq!(
        d.set_route(own(), uid, 1, Some(beta8), 32),
        Err(LineError::Loop)
    );
}

/// The one place that reads a description's keywords.
#[test]
fn a_blocks_keywords_are_read_from_its_description() {
    let block = described("Stage amps", Some(BLOCK_KEYWORDS));
    assert_eq!(keywords_of(&block).as_deref(), Some(BLOCK_KEYWORDS));
    assert_eq!(keywords_of(&described("Stage amps", None)), None);
    assert_eq!(keywords_of("not a description"), None);
    let d = doc(2);
    assert!(d.is_ours(d.lines[1].group));
    assert!(!d.is_ours(Ipv4Addr::new(239, 69, 200, 1)));
}

/// Task 3's finding: a block with a version kept beside it, which nobody changes, is carried on by
/// every change of the chain (`go_on`). Changed apart again and again on several engines, its
/// versions that say the same must become one, or merge would refuse past [`MAX_KEPT`] and the
/// engines would stop taking each other's documents.
#[test]
fn a_chain_changed_apart_again_and_again_never_piles_up_versions_of_a_block() {
    let mut base = doc(2);
    for n in 2..=4 {
        base.chain.computers.push(pi(n, &format!("Pi {n}")));
    }
    let mut all: Vec<Document> = (1..=4)
        .map(|n| {
            let mut d = base.clone();
            d.own_id = Some(computer(n));
            d
        })
        .collect();
    // Block 1 changed apart on 1 and 2: one version holds, one is kept.
    let one = base.lines[0].uid;
    for (k, s) in [(0, "A"), (1, "B")] {
        let by = computer(k as u8 + 1);
        all[k]
            .set_route(by, one, 1, Some(source(s, 1)), 32)
            .unwrap();
    }
    let heal = |all: &mut Vec<Document>| {
        let mut joined = all[0].clone();
        for d in all.iter().skip(1) {
            joined = joined.merge(d).unwrap();
        }
        for d in all.iter_mut() {
            *d = d.merge(&joined).unwrap();
        }
    };
    heal(&mut all);
    assert_eq!(all[0].kept_lines.len(), 1);
    for round in 0..40u8 {
        // Apart, every engine changes the chain: who comes first.
        for (k, d) in all.iter_mut().enumerate() {
            let by = computer(k as u8 + 1);
            let mut computers = d.chain.computers.clone();
            computers.rotate_left(usize::from(round % 4) + 1);
            d.chain.computers = computers;
            d.count_chain(by);
        }
        heal(&mut all);
        let versions = all[0].kept_lines.iter().filter(|l| l.uid == one).count();
        assert!(versions <= 4, "round {round}: {versions} kept");
        let digests: Vec<u64> = all.iter().map(Document::digest).collect();
        assert!(digests.iter().all(|d| *d == digests[0]), "round {round}");
    }
    // What a person chose apart still waits, once.
    let kept = all[0].kept_lines.iter().filter(|l| l.uid == one);
    let differ = kept.filter(|k| !k.says_the_same(all[0].line(one).unwrap()));
    assert_eq!(differ.count(), 1);
}

#[test]
fn take_over_makes_the_conductor_home_of_every_block_it_can_carry_and_no_other() {
    let (mut d, me) = (blocks(&[2; 6]), own());
    let order: Vec<Id> = d.block_order().into_iter().rev().collect();
    d.set_order(me, &order).unwrap();
    let was = d.clone();
    let rack = Computer {
        id: computer(9),
        name: "Rack PC".into(),
        max_blocks: 4,
        max_channels: 32,
        ..Computer::default()
    };
    // All but the first of the order: that arrives there too late.
    let moved = d.take_over(me, &rack, &|b| b.uid != order[0]).unwrap();
    assert_eq!(moved, order[1..5]);
    for b in &d.lines {
        let home = if moved.contains(&b.uid) {
            rack.id
        } else {
            was.line(b.uid).unwrap().home
        };
        assert_eq!(b.home, home);
    }
    assert!(d.is_carried_by(rack.id));
    assert_eq!(
        (d.order.rebalance, d.order.scope),
        (was.order.rebalance + 1, None)
    );
    assert_eq!(
        Document::parse(&d.to_shared_text().unwrap()).unwrap().order,
        d.order
    );
    // Again: it has them, and is full.
    assert!(d.take_over(me, &rack, &|_| true).unwrap().is_empty());
}

#[test]
fn an_order_with_a_block_that_takes_over_is_one_change() {
    let mut d = blocks(&[2, 2]);
    let was = d.clone();
    let order: Vec<Id> = d.block_order().into_iter().rev().collect();
    d.set_order_over(own(), &order, order[0]).unwrap();
    assert_eq!(d.block_order(), order);
    assert_eq!(d.change_total(), was.change_total() + 1);
    assert_eq!(d.order.scope, Some(order[0]));
    assert_eq!(
        Document::parse(&d.to_shared_text().unwrap()).unwrap().order,
        d.order
    );
    // A Rebalance after it is for all.
    d.rebalance(own());
    assert_eq!(d.order.scope, None);
    let twice = [order[0], order[0]];
    let refused = d.set_order_over(own(), &twice, order[0]);
    assert_eq!(refused, Err(LineError::BadOrder));
}

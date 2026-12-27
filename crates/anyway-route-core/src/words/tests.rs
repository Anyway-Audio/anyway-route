// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

use std::collections::BTreeSet;
use std::fmt::Write;

use super::*;

/// The message with its examples in its places.
fn example(m: &Message) -> Said {
    let mut said = Said::new(m.number);
    for (slot, p) in m.places.iter().enumerate() {
        let slot = slot as u8;
        said = match p.example {
            Example::Number(n) => said.number(slot, p.kind, n),
            Example::Text(t) => said.literal(slot, t),
            Example::List(all) => all.iter().fold(said, |s, t| s.literal(slot, t)),
        };
    }
    said
}

fn as_file() -> String {
    let mut out = String::from(
        "The sentences the engine sends with a number (src/words.rs): number, key, places, the\n\
         sentence, an example, the translator's note. Once released, a number never changes its\n\
         meaning or its places.\n\
         Rounding is part of how a place is written and never changes: a number shown to fewer\n\
         digits than it holds is rounded to the nearest on its f64 value, and an exact half goes\n\
         to the even digit (ms1, s0, min0, d1); us0 alone sends an exact half away from zero. A\n\
         decimal travels in thousandths, at most 1.5 of them off, and is meant to be shown with one\n\
         decimal.\n",
    );
    for m in MESSAGES {
        writeln!(out, "\n{} {}", m.number, m.key).unwrap();
        for (slot, p) in m.places.iter().enumerate() {
            let list = if matches!(p.example, Example::List(_)) {
                ", a list"
            } else {
                ""
            };
            let kind = format!("{:?}", p.kind).to_lowercase();
            writeln!(out, "  {slot} {}: {} {kind}{list}", p.name, p.kind as u8).unwrap();
        }
        writeln!(out, "  {}", m.english).unwrap();
        writeln!(out, "  {}", example(m).english().unwrap()).unwrap();
        writeln!(out, "  note: {}", m.note).unwrap();
    }
    out
}

#[test]
fn messages_txt_is_the_table() {
    let path = concat!(env!("CARGO_MANIFEST_DIR"), "/src/words/messages.txt");
    if std::env::var_os("ANYWAY_ROUTE_WRITE_MESSAGES").is_some() {
        std::fs::write(path, as_file()).unwrap();
    }
    assert_eq!(
        std::fs::read_to_string(path).unwrap(),
        as_file(),
        "once released, a number keeps its meaning and its places: new places are a new number \
         (ANYWAY_ROUTE_WRITE_MESSAGES=1 writes the file)"
    );
}

#[test]
fn every_message_is_whole_and_its_places_are_its_sentences() {
    let numbers: Vec<u16> = MESSAGES.iter().map(|m| m.number).collect();
    assert!(numbers.is_sorted_by(|a, b| a < b), "{numbers:?}");
    assert!(numbers[0] >= 1000);
    let keys: BTreeSet<&str> = MESSAGES.iter().map(|m| m.key).collect();
    assert_eq!(keys.len(), MESSAGES.len());
    for m in MESSAGES {
        let key = m.key;
        // Each place is in the sentence once, written in a way its kind has.
        let named: Vec<(&str, How)> = m
            .english
            .split('{')
            .skip(1)
            .map(|s| s.split_once('}').expect(key).0)
            .map(|p| p.split_once(':').unwrap_or((p, "")))
            .map(|(name, how)| (name, How::of(how).expect(key)))
            .collect();
        assert_eq!(named.len(), m.places.len(), "{key}");
        for p in m.places {
            let how: Vec<_> = named.iter().filter(|(n, _)| *n == p.name).collect();
            assert_eq!(how.len(), 1, "{key}: {}", p.name);
            assert!(how[0].1.suits(p.kind), "{key}: {}", p.name);
        }
        assert!(example(m).details.len() <= DETAILS_MAX, "{key}");
        assert!(!m.note.is_empty(), "{key}");
    }
}

#[test]
fn details_that_are_not_the_messages_make_no_sentence() {
    let good = Said::leader_thrashing(3, 600_000, &["A".into(), "B".into()]);
    assert_eq!(
        good.english().as_deref(),
        Some("PTP leader thrashing: 3 changes in 10 min, between A, B")
    );
    let with = |change: &dyn Fn(&mut Said)| {
        let mut said = good.clone();
        change(&mut said);
        said.english()
    };
    for (what, change) in [
        (
            "an unknown number",
            &(|s: &mut Said| s.message = 999) as &dyn Fn(&mut Said),
        ),
        ("the largest", &|s| s.message = u16::MAX),
        ("another message's", &|s| s.message = STEP_HELD),
        ("a slot too high", &|s| s.details[3].slot = 3),
        ("the highest slot", &|s| s.details[3].slot = 255),
        ("another kind", &|s| {
            s.details[0].kind = Kind::Duration as u8
        }),
        ("a kind of a later version", &|s| s.details[0].kind = 200),
        ("no kind", &|s| s.details[0].kind = 0),
        ("one missing", &|s| drop(s.details.remove(0))),
        ("an empty list", &|s| s.details.truncate(2)),
        ("none", &|s| s.details.clear()),
        ("one twice", &|s| s.details.push(s.details[0].clone())),
    ] {
        assert_eq!(with(change), None, "{what}");
    }
    // A place for one takes no list.
    let mut two = Said::master_contested("A");
    two = two.literal(0, "B");
    assert_eq!(two.english(), None);
}

#[test]
fn what_a_detail_holds_is_never_looked_at_again() {
    for hostile in [
        "{by}",
        "{to}",
        "{",
        "}",
        "{from:us0}",
        "<img src=x>",
        "\u{202e}abc",
        "\u{2069}",
        "a\r\nb",
        "",
    ] {
        assert_eq!(
            Said::leader_changed(hostile, "{from}").english(),
            Some(format!(
                "the PTP leader changed: from {hostile} to {{from}}"
            ))
        );
        assert_eq!(
            Said::leader_stepped(1_500_000, hostile).english(),
            Some(format!(
                "PTP leader's time jumped: by 1.5 ms, same leader {hostile}"
            ))
        );
    }
}

#[test]
fn a_decimal_in_thousandths_reads_as_the_number_did() {
    let mut nudged = 0;
    // Every rate of the windows the engine counts over, and those about a half.
    let rates = (10_000..10_050u64)
        .flat_map(|span| (0..4_000u64).map(move |n| n as f64 / (span as f64 / 1e3)))
        .chain([
            0.0,
            0.05,
            0.0625,
            0.25,
            0.35,
            12.3496,
            12.35,
            12.3504,
            1e9 / 7.0,
        ]);
    for x in rates {
        let t = thousandths(x);
        assert_eq!(format!("{:.1}", t as f64 / 1e3), format!("{x:.1}"), "{x}");
        assert!((t as f64 - x * 1e3).abs() <= 1.501, "{x}: {t}");
        nudged += u32::from(t != (x * 1e3).round() as i64);
    }
    assert!(nudged > 0, "the nearest alone is not enough");
    // Nothing the counts can give, and no panic.
    for x in [f64::NAN, f64::INFINITY, f64::MIN, f64::MAX] {
        thousandths(x);
    }
}

#[test]
fn an_exact_half_goes_to_the_even_digit_except_in_us0() {
    let at = |how: How, n: i64| {
        how.write(&Detail {
            slot: 0,
            kind: Kind::Duration as u8,
            number: n,
            text: String::new(),
        })
    };
    // 0.25 ms and 0.75 ms are exact in binary floating point; 2,500 ns is 2.5 µs.
    assert_eq!(at(How::Ms1, 250_000), "0.2 ms");
    assert_eq!(at(How::Ms1, 750_000), "0.8 ms");
    assert_eq!(at(How::S0, 2_500_000_000), "2 s");
    assert_eq!(at(How::S0, 3_500_000_000), "4 s");
    assert_eq!(at(How::Us0, 2_500), "3 µs");
    assert_eq!(at(How::Us0, 3_500), "4 µs");
}

/// What the log keeps of a sentence: who is in it is marked, and nothing else.
#[test]
fn a_sentence_as_a_line_marks_the_clocks_and_not_the_numbers() {
    let clock = "00-1D-C1-FF-FE-12-34-56";
    let marked = |s: Said| -> Vec<String> {
        let line = s.line().unwrap();
        assert_eq!(line, s.english().unwrap());
        let marks = line.marks().iter();
        marks.map(|m| line[m.start..m.end].to_string()).collect()
    };
    assert_eq!(marked(Said::leader_stepped(1_500_000, clock)), [clock]);
    assert_eq!(marked(Said::leader_changed(clock, "x")), [clock, "x"]);
    assert!(marked(Said::step_held(1_500_000, 0)).is_empty());
}

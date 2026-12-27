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
            Example::Text(t) if p.kind == Kind::Name => said.name(slot, t),
            Example::Text(t) => said.literal(slot, t),
            Example::List(all) => all.iter().fold(said, |s, t| match p.kind {
                Kind::Name => s.name(slot, t),
                _ => s.literal(slot, t),
            }),
        };
    }
    said
}

fn as_file() -> String {
    let mut out = String::from(
        "The sentences the engine sends with a number (src/words.rs): number, key, places, the\n\
         sentence, an example, the translator's note.\n\
         From the first release whose engine answers GetAlertDetails these never change: what a\n\
         number means, the order of its details, their kind, whether one is a list, the unit and\n\
         the sign. The wording, the key, the note and how a value is written may change.\n\
         Durations are nanoseconds; for a jump of the leader's time, new minus old.\n\
         How a value is written today: a number shown to fewer digits than it holds is rounded to\n\
         the nearest on its f64 value, and an exact half goes to the even digit (ms1, s0, min0,\n\
         d1); us0 alone sends an exact half away from zero. A decimal travels in thousandths, at\n\
         most 1.5 of them off, and is meant to be shown with one decimal.\n",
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
            let how = match p.how.name() {
                "" => String::new(),
                how => format!(", {how}"),
            };
            writeln!(
                out,
                "  {slot} {}: {} {kind}{list}{how}",
                p.name, p.kind as u8
            )
            .unwrap();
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
        "from the first release whose engine answers GetAlertDetails, a number keeps its meaning, \
         the order of its details, their kind, whether one is a list, the unit and the sign: a \
         change there is a new number; wording, key, note and how a value is written may change \
         (ANYWAY_ROUTE_WRITE_MESSAGES=1 writes the file)"
    );
}

/// What is wrong with a message of a table, if anything: the rules a sentence must keep.
fn faults(m: &Message) -> Result<(), String> {
    let key = m.key;
    let ok = |c: char| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_';
    if !key.starts_with("alert_") || !key.chars().all(ok) {
        return Err(format!(
            "{key}: a key is a to z, 0 to 9 and _, and begins with alert_"
        ));
    }
    if ["'{", "'}"].iter().any(|bad| m.english.contains(bad)) {
        return Err(format!("{key}: a straight apostrophe before a brace"));
    }
    let mut seen: Vec<&str> = Vec::new();
    let mut rest = m.english;
    while let Some((_, after)) = rest.split_once('{') {
        let Some((name, after)) = after.split_once('}') else {
            return Err(format!("{key}: a brace is not closed"));
        };
        if name.contains(':') || name.contains('{') {
            return Err(format!("{key}: a place is only its name, not {name:?}"));
        }
        let Some(p) = m.places.iter().find(|p| p.name == name) else {
            return Err(format!("{key}: unknown place {name:?}"));
        };
        if seen.contains(&name) {
            return Err(format!("{key}: {name} stands twice"));
        }
        if !p.how.suits(p.kind) {
            return Err(format!("{key}: how of {name} does not suit its kind"));
        }
        seen.push(name);
        rest = after;
    }
    if rest.contains('}') {
        return Err(format!("{key}: a brace is not opened"));
    }
    if seen.len() != m.places.len() {
        return Err(format!("{key}: a place is not in the sentence"));
    }
    Ok(())
}

#[test]
fn every_message_is_whole_and_its_places_are_its_sentences() {
    let numbers: Vec<u16> = MESSAGES.iter().map(|m| m.number).collect();
    assert!(numbers.is_sorted_by(|a, b| a < b), "{numbers:?}");
    assert!(numbers[0] >= 1000);
    let keys: BTreeSet<&str> = MESSAGES.iter().map(|m| m.key).collect();
    assert_eq!(keys.len(), MESSAGES.len());
    for m in MESSAGES {
        faults(m).unwrap();
        assert!(example(m).details.len() <= DETAILS_MAX, "{}", m.key);
        assert!(!m.note.is_empty(), "{}", m.key);
    }
}

fn at(name: &'static str, kind: Kind, how: How) -> Place {
    Place {
        name,
        kind,
        how,
        example: Example::Number(1),
    }
}

#[test]
fn a_table_with_a_fault_in_a_sentence_fails() {
    const NAME: &[Place] = &[Place {
        name: "by",
        kind: Kind::Name,
        how: How::Plain,
        example: Example::Text("n"),
    }];
    let good = Message {
        number: 1,
        key: "alert_x",
        english: "a {by} b",
        places: NAME,
        note: "n",
    };
    faults(&good).unwrap();
    let english = |english| Message { english, ..good };
    let key = |key| Message { key, ..good };
    let leaked: &'static [Place] = Box::leak(Box::new([at("by", Kind::Name, How::Ms1)]));
    let slow: &'static [Place] = Box::leak(Box::new([at("by", Kind::Duration, How::Plain)]));
    let odd: &'static [Place] = Box::leak(Box::new([at("by", Kind::Decimal, How::Us0)]));
    let ok: &'static [Place] = Box::leak(Box::new([at("by", Kind::Duration, How::Ms1)]));
    for (what, m) in [
        ("a colon in a place", english("a {by:ms1} b")),
        ("an unknown place", english("a {to} b")),
        ("an unclosed brace", english("a {by b")),
        ("an unopened brace", english("a {by} b}")),
        ("a place left out", english("a b")),
        ("a place twice", english("{by} {by}")),
        ("a nameless place", english("a {} b")),
        ("an apostrophe before a brace", english("it's '{by}")),
        ("an apostrophe before a closing brace", english("{by'}")),
        ("a key without alert_", key("clock_x")),
        ("a key with a dot", key("alert_clock.x")),
        ("a key with capitals", key("alert_X")),
        ("a key with a hyphen", key("alert_a-b")),
        (
            "a how that does not suit a name",
            Message {
                places: leaked,
                ..good
            },
        ),
        (
            "a duration written plain",
            Message {
                places: slow,
                ..good
            },
        ),
        (
            "a decimal as a duration",
            Message {
                places: odd,
                ..good
            },
        ),
    ] {
        assert!(faults(&m).is_err(), "{what}");
    }
    faults(&Message { places: ok, ..good }).unwrap();
}

/// How each value is written today, by message number and place; every other place is plain.
#[test]
fn how_each_value_is_written_is_what_it_was() {
    let fixed: &[(u16, &str, How)] = &[
        (1004, "by", How::Ms1),
        (1005, "by", How::Ms1),
        (1005, "last", How::Ms1),
        (1010, "by", How::Ms1),
        (1006, "from", How::Us0),
        (1006, "to", How::Us0),
        (1007, "from", How::Us0),
        (1007, "to", How::Us0),
        (1007, "low", How::Us0),
        (1007, "high", How::Us0),
        (1002, "span", How::Min0),
        (1009, "span", How::S0),
        (1008, "rate", How::D1),
        (1008, "stated", How::D1),
    ];
    for m in MESSAGES {
        for p in m.places {
            let want = fixed
                .iter()
                .find(|(n, name, _)| *n == m.number && *name == p.name)
                .map_or(How::Plain, |f| f.2);
            assert_eq!(p.how, want, "{} {}", m.number, p.name);
        }
    }
    assert_eq!(fixed.len(), 14);
}

/// The English of the examples, as it was before the places became plain: nobody sees a change.
#[test]
fn the_english_of_the_examples_is_byte_for_byte_what_it_was() {
    let was = [
        (1000, "the PTP clock is not locked"),
        (1001, "the PTP leader changed: from 00-1D-C1-FF-FE-12-34-56 to AC-DE-48-FF-FE-00-00-01"),
        (1002, "PTP leader thrashing: 3 changes in 10 min, between 00-1D-C1-FF-FE-12-34-56, AC-DE-48-FF-FE-00-00-01"),
        (1003, "PTP leader contested: another host sends as it: 00-1D-C1-FF-FE-12-34-56/1: one numbering with two contents, or two at once; the time may be pulled"),
        (1004, "PTP leader's time jumped: by -120.5 ms, same leader 00-1D-C1-FF-FE-12-34-56"),
        (1005, "PTP leader's time jumped: by 200.0 ms, leader 00-1D-C1-FF-FE-12-34-56 (the largest of 2 steps; last 1.5 ms, leader AC-DE-48-FF-FE-00-00-01)"),
        (1006, "PTP path delay jumped: 25 µs to 2025 µs, leader 00-1D-C1-FF-FE-12-34-56"),
        (1007, "PTP path delay jumped: 2025 µs to 400 µs, leader 00-1D-C1-FF-FE-12-34-56 (2 changes, between 400 µs and 2025 µs)"),
        (1008, "PTP traffic beyond what the leader states: Syncs from the leader at 64.0 a second, 8.0 stated"),
        (1009, "PTP traffic beyond what the leader states: 300 management messages refused for their rate in 10 s"),
        (1010, "PTP step held: the leader's time moved beyond --ptp-max-step, and the old time is kept: by 200.0 ms, domain 0"),
        (1011, "PTP leader refused: not in the trusted-leader list, so it is not followed: 00-1D-C1-FF-FE-12-34-56, AC-DE-48-FF-FE-00-00-01"),
        (1012, "Stage Left has not come: still heard on Out 1, Out 2: Desk Mix"),
        (1013, "Stage Left has not come: still heard on 32 outputs: Desk Mix"),
        (1014, "another PTP program runs on this computer: only one of them should serve"),
    ];
    assert_eq!(was.len(), MESSAGES.len());
    for (number, english) in was {
        let m = message(number).unwrap();
        assert_eq!(example(m).english().as_deref(), Some(english), "{number}");
    }
}

#[test]
fn the_notes_name_the_keys_they_mean() {
    for m in MESSAGES {
        assert!(!m.note.contains("clock."), "{}: {}", m.key, m.note);
    }
    assert!(message(1005)
        .unwrap()
        .note
        .starts_with("As alert_clock_leader_stepped,"));
    assert!(message(1007)
        .unwrap()
        .note
        .starts_with("As alert_clock_path_delay_jumped,"));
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
        "{by:ms1}",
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

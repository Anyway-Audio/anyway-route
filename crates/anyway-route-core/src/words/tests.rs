// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

use std::fmt::Write;

use serde_json::Value;

use super::*;

/// A file of `words/`.
fn file(name: &str) -> Value {
    let path = format!("{}/../../words/{name}", env!("CARGO_MANIFEST_DIR"));
    let text = std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("{path}: {e}"));
    serde_json::from_str(&text).unwrap()
}

/// What `words/about.json` says of a message, and its key.
fn about(about: &Value, m: &Message) -> (String, Value) {
    let all = about.as_object().unwrap();
    let (key, of) = all.iter().find(|(_, a)| a["number"] == m.number).unwrap();
    (key.clone(), of.clone())
}

/// The message with its examples in its places.
fn example(m: &Message) -> Said {
    let (_, about) = about(&file("about.json"), m);
    let mut said = Said::new(m.number);
    for (slot, p) in m.places.iter().enumerate() {
        let of = &about["places"][slot];
        assert_eq!(of["name"], p.name);
        let slot = slot as u8;
        said = match &of["example"] {
            Value::Number(n) => said.number(slot, p.kind, n.as_i64().unwrap()),
            Value::String(t) if p.kind == Kind::Name => said.name(slot, t),
            Value::String(t) => said.literal(slot, t),
            Value::Array(all) => all.iter().fold(said, |s, t| match p.kind {
                Kind::Name => s.name(slot, t.as_str().unwrap()),
                _ => s.literal(slot, t.as_str().unwrap()),
            }),
            other => panic!("{other}"),
        };
    }
    said
}

fn as_file() -> String {
    let mut out = String::from(
        "The sentences the engine sends with a number (words/, written by scripts/words.sh): number,\n\
         key, places, the sentence, an example, the translator's note.\n\
         From the first release whose engine answers GetAlertDetails these never change: what a\n\
         number means, the order of its details, their kind, whether one is a list, the unit and\n\
         the sign. The wording, the key, the note and how a value is written may change.\n\
         Durations are nanoseconds; for a jump of the leader's time, new minus old.\n\
         How a value is written today: a number shown to fewer digits than it holds is rounded to\n\
         the nearest on its f64 value, and an exact half goes to the even digit (ms1, s0, min0,\n\
         d1); us0 alone sends an exact half away from zero. A decimal travels in thousandths, at\n\
         most 1.5 of them off, and is meant to be shown with one decimal.\n",
    );
    let all = file("about.json");
    for m in MESSAGES {
        let (key, about) = about(&all, m);
        writeln!(out, "\n{} {key}", m.number).unwrap();
        for (slot, p) in m.places.iter().enumerate() {
            let list = if p.list { ", a list" } else { "" };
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
        writeln!(out, "  {}", IN_ENGLISH.sentence(m.number).unwrap()).unwrap();
        writeln!(out, "  {}", example(m).english().unwrap()).unwrap();
        writeln!(out, "  note: {}", about["note"].as_str().unwrap()).unwrap();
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
         (scripts/words.sh writes the file)"
    );
}

/// The numbers are in order and every place suits its kind (`tools/words` checks the sentences).
#[test]
fn every_message_is_whole_and_is_made_by_its_constructor() {
    let numbers: Vec<u16> = MESSAGES.iter().map(|m| m.number).collect();
    assert!(numbers.is_sorted_by(|a, b| a < b), "{numbers:?}");
    assert!(numbers[0] >= 1000);
    for m in MESSAGES {
        assert!(m.places.iter().all(|p| p.how.suits(p.kind)), "{}", m.number);
        assert!(example(m).details.len() <= DETAILS_MAX, "{}", m.number);
    }
    let made = [
        Said::unlocked(),
        Said::leader_changed("a", "b"),
        Said::leader_thrashing(3, 1, &["a".into()]),
        Said::leader_contested("a"),
        Said::leader_stepped(1, "a"),
        Said::leader_stepped_several((1, "a"), 2, (1, "b")),
        Said::path_delay_jumped(1, 2, "a"),
        Said::path_delay_jumped_several((1, 2), "a", 2, (1, 2)),
        Said::sync_rate(2.0, 1.0),
        Said::management_refused(2, 1),
        Said::step_held(1, 0),
        Said::leader_refused(&["a".into()]).unwrap(),
        Said::still_heard("a", &["b".into()], &["c".into()]),
        Said::still_heard("a", &[const { String::new() }; 9], &["c".into()]),
        Said::another_ptp(),
        Said::as_it_is("a"),
    ];
    // The rest are found by their English (words/parts.rs): each says something of its own.
    let (ours, found) = numbers.split_at(made.len());
    assert_eq!(made.each_ref().map(|s| s.message).as_slice(), ours);
    let english = |n: &u16| example(message(*n).unwrap()).english().unwrap();
    let all: std::collections::BTreeSet<String> = found.iter().map(english).collect();
    assert_eq!(all.len(), found.len());
    for said in made {
        assert!(said.english().is_some(), "{}", said.message);
        if said.message == AS_IT_IS {
            continue;
        }
        let pirate = said.shown(&words("en-x-pirate").unwrap(), "");
        assert_eq!(pirate.language.tag, "en-x-pirate", "{}", said.message);
    }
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
    for m in MESSAGES.iter().filter(|m| m.number <= ANOTHER_PTP) {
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
        (1012, "Out 1, Out 2 still on Desk Mix: Stage Left has not come"),
        (1013, "32 outputs still on Desk Mix: Stage Left has not come"),
        (1014, "another PTP program runs on this computer: only one of them should serve"),
    ];
    assert_eq!(was.last().unwrap().0, ANOTHER_PTP);
    for (number, english) in was {
        let m = message(number).unwrap();
        assert_eq!(example(m).english().as_deref(), Some(english), "{number}");
    }
}

/// The one text that changed with the plurals (0.1.0-beta.9); a count of one stands nowhere else.
#[test]
fn a_count_of_one_reads_as_one() {
    let head = "PTP traffic beyond what the leader states: ";
    for (n, rest) in [
        (0, "0 management messages refused for their rate in 10 s"),
        (1, "1 management message refused for its rate in 10 s"),
        (2, "2 management messages refused for their rate in 10 s"),
    ] {
        let said = Said::management_refused(n, 10_000);
        assert_eq!(said.english(), Some(format!("{head}{rest}")));
    }
}

/// `said` in Pirate, its places bare.
fn pirate(said: &Said) -> String {
    let shown = said.shown(&words("en-x-pirate").unwrap(), "the engine's English");
    assert_eq!(shown.language.tag, "en-x-pirate");
    shown.pieces.iter().map(|p| p.text.as_str()).collect()
}

/// Every fact, name and number of the English is in the Pirate.
#[test]
fn all_of_them_in_pirate() {
    let (a, b) = ("00-1D-C1-FF-FE-12-34-56", "AC-DE-48-FF-FE-00-00-01");
    let reads = [
        "Avast! The PTP clock be not locked".to_string(),
        format!("A new hand at the helm! The PTP leader changed: from {a} to {b}"),
        format!("Mutiny on the quarterdeck! PTP leader thrashing: 3 changes in 10 min, between {a}, {b}"),
        format!("Impostor aboard! Another host sends as the PTP leader {a}/1: one numbering with two contents, or two at once. The time may be pulled off course"),
        format!("Shiver me timbers! The PTP leader’s time jumped by -120.5 ms, and the same leader holds the helm: {a}"),
        format!("Shiver me timbers! The PTP leader’s time jumped by 200.0 ms, leader {a} (the largest o’ 2 steps; last 1.5 ms, leader {b})"),
        format!("Choppy waters! The PTP path delay jumped from 25 µs to 2025 µs, leader {a}"),
        format!("Choppy waters! The PTP path delay jumped from 2025 µs to 400 µs, leader {a} (2 changes, between 400 µs and 2025 µs)"),
        "More PTP traffic in the hold than the leader states: Syncs from the leader at 64.0 a second, 8.0 stated".into(),
        "More PTP traffic in the hold than the leader states: 300 management messages refused boardin’ for their rate in 10 s".into(),
        "Belay that PTP step! The leader’s time moved by 200.0 ms, beyond --ptp-max-step, so we hold fast to the old time (domain 0)".into(),
        format!("Not on the crew list! PTP leaders refused: they be not in the trusted-leader list, so we don’t follow ’em: {a}, {b}"),
        "Steady as she goes! Out 1, Out 2 still on Desk Mix: Stage Left has not come aboard".into(),
        "Steady as she goes! 32 outputs still on Desk Mix: Stage Left has not come aboard".into(),
        "Two captains on one ship! Another PTP program runs on this computer: only one of them should serve".into(),
    ];
    assert_eq!(reads.len(), usize::from(AS_IT_IS - UNLOCKED));
    for (m, reads) in MESSAGES.iter().zip(reads) {
        assert_eq!(pirate(&example(m)), reads, "{}", m.number);
    }
    // One of a thing, and one entry in a list, which no detail counts.
    for (said, reads) in [
        (
            Said::management_refused(1, 10_000),
            "1 management message refused boardin’ for its rate in 10 s",
        ),
        (
            Said::leader_refused(&[a.into()]).unwrap(),
            "PTP leader refused: it be not in the trusted-leader list, so we don’t follow it: 00-1D-C1-FF-FE-12-34-56",
        ),
        (
            Said::leader_stepped_several((1, a), 1, (1, b)),
            "(the largest o’ 1 step; last 0.0 ms, leader AC-DE-48-FF-FE-00-00-01)",
        ),
        (
            Said::path_delay_jumped_several((1, 2), a, 1, (0, 0)),
            "(1 change, between 0 µs and 0 µs)",
        ),
        (
            Said::leader_thrashing(1, 600_000, &[a.into()]),
            "1 change in 10 min, between 00-1D-C1-FF-FE-12-34-56",
        ),
    ] {
        let pirate = pirate(&said);
        assert!(pirate.ends_with(reads), "{pirate}");
    }
}

/// A language with one sentence, made up.
fn made_up(tag: &str, number: u16, text: &'static str) -> Words<'static> {
    let language = reader::LANGUAGES.iter().find(|l| l.tag == tag).unwrap();
    let sentences = Box::leak(Box::new([(number, text)]));
    Words {
        language,
        sentences,
    }
}

#[test]
fn a_language_writes_its_own_decimal_sign_comma_and_plural() {
    let bare = |s: &Shown| -> String { s.pieces.iter().map(|p| p.text.as_str()).collect() };
    let said = Said::leader_stepped(-120_500_000, "a.b");
    let text = "{leader}: {by}";
    for (tag, reads) in [
        ("de", "a.b: -120,5 ms"),
        ("es-ES", "a.b: -120,5 ms"),
        ("es-MX", "a.b: -120.5 ms"),
        ("ar", "a.b: -120.5 ms"),
    ] {
        let shown = said.shown(&made_up(tag, 1004, text), "e");
        assert_eq!(bare(&shown), reads, "{tag}");
        assert_eq!(shown.language.right_to_left, tag == "ar");
    }
    let six = "{clocks_count, plural, zero {} one {a clock: {clocks}} two {a pair: {clocks}} \
               few {{clocks_count} few: {clocks}} many {{clocks_count} many} other {}}";
    for (n, reads) in [
        (1, "a clock: c"),
        (2, "a pair: c، c"),
        (3, "3 few: c، c، c"),
        (12, "12 many"),
    ] {
        let said = Said::leader_refused(&vec!["c".to_string(); n]).unwrap();
        assert_eq!(bare(&said.shown(&made_up("ar", 1011, six), "e")), reads);
    }
    let shown = Said::leader_refused(&["c".into(), "d".into()])
        .unwrap()
        .shown(&made_up("ja", 1011, "{clocks}"), "e");
    assert_eq!(bare(&shown), "c、d");
}

#[test]
fn what_is_missing_or_unknown_is_the_engines_whole_english() {
    let english = "a new alert\u{202e} of a later engine";
    let as_english = |shown: Shown| {
        assert_eq!(shown.language, &ENGLISH);
        assert_eq!(shown.pieces.len(), 1);
        assert_eq!(shown.pieces[0].kind, None);
        assert_eq!(shown.text(), "a new alert\u{fffd} of a later engine");
    };
    let pirate = words("en-x-pirate").unwrap();
    // A number, a slot or a kind of a later engine.
    as_english(Said::new(1999).shown(&pirate, english));
    as_english(Said::unlocked().literal(0, "x").shown(&pirate, english));
    let mut later = Said::leader_contested("x");
    later.details[0].kind = 9;
    as_english(later.shown(&pirate, english));
    // English itself, and a language without the sentence or with one that cannot be read.
    as_english(Said::unlocked().shown(&IN_ENGLISH, english));
    let said = Said::leader_contested("x");
    for text in [
        "{",
        "{leaders}",
        "{leader, plural, other {a}}",
        "{leader_count}",
    ] {
        as_english(said.shown(&made_up("de", 1003, text), english));
    }
    as_english(said.shown(&made_up("de", 1004, "a {leader}"), english));
    assert!(words("de").is_none() && words("en").is_none() && words("x").is_none());
}

/// Names on a screen: cleaned, apart from the words, and never read as places.
#[test]
fn a_hostile_name_changes_nothing_around_it() {
    let words = made_up("ar", 1001, "من {from} إلى {to}");
    for (name, shows) in [
        ("{to}", "{to}"),
        ("{from, plural, other {x}}", "{from, plural, other {x}}"),
        ("'{", "'{"),
        ("#", "#"),
        ("<img src=x>", "<img src=x>"),
        ("a\u{202e}b\u{2069}c", "a\u{fffd}b\u{fffd}c"),
        (
            "a\r\n\u{0}\u{85}\u{2028}b",
            "a\u{fffd}\u{fffd}\u{fffd}\u{fffd}\u{fffd}b",
        ),
        ("\u{200f}a\u{200e}\u{61c}\u{200b}", "a"),
        ("ab\u{200d}ث", "ab\u{200d}ث"),
        ("", ""),
    ] {
        let shown = Said::leader_changed(name, "z").shown(&words, "e");
        let literal = |text: &str| Piece {
            kind: Some(Kind::Literal),
            text: text.into(),
        };
        let own = |text: &str| Piece {
            kind: None,
            text: text.into(),
        };
        assert_eq!(
            shown.pieces,
            [own("من "), literal(shows), own(" إلى "), literal("z")]
        );
        assert_eq!(
            shown.text(),
            format!("من \u{2066}{shows}\u{2069} إلى \u{2066}z\u{2069}")
        );
    }
    let long = "x".repeat(1 << 20);
    let shown = Said::leader_changed(&long, "z").shown(&words, "e");
    assert_eq!(shown.pieces[1].text.len(), 1 << 20);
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
    let mut two = Said::leader_contested("A");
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

/// The sentences that a screen alone shows.
#[test]
fn a_screens_own_sentence_takes_its_values_and_looks_at_none_again() {
    let two = "Routing: {a} to {b}";
    assert_eq!(fill(two, &[("b", "y"), ("a", "x")]), "Routing: x to y");
    assert_eq!(
        fill(two, &[("a", "{b}"), ("b", "}{a}")]),
        "Routing: {b} to }{a}"
    );
    assert_eq!(fill(two, &[("a", "x")]), "Routing: x to {b}");
    assert_eq!(fill("{a", &[("a", "x")]), "{a");
    assert_eq!(fill("", &[]), "");
}

/// Pirate has them all, with the same names and channels in them.
#[test]
fn a_screens_sentence_in_pirate_takes_the_same_values() {
    let (tag, all) = screen::LANGUAGES[0];
    assert_eq!(tag, "en-x-pirate");
    let of = |key: &str| all.iter().find(|x| x.0 == key).unwrap().1;
    let its = &[("a", "Stage amps"), ("count", "3")];
    assert_eq!(fill(of("dante_more"), its), "Stage amps an’ 3 more");
}

/// `words/sent.txt`: the numbers that engines send, with the kind of each detail in order (`*`: a
/// list), which never change once a release has answered GetAlertDetails. What follows the tab is for
/// people. New ones are added by scripts/words.sh; a line that is there is never written again.
#[test]
fn what_is_sent_by_number_never_changes() {
    let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../../words/sent.txt");
    let file = std::fs::read_to_string(path).unwrap_or_default();
    let is = |m: &Message| {
        let kinds = m.places.iter().map(|p| {
            let list = if p.list { "*" } else { "" };
            format!(" {:?}{list}", p.kind).to_lowercase()
        });
        format!("{}{}", m.number, kinds.collect::<String>())
    };
    let mut kept = std::collections::BTreeSet::new();
    for line in file.lines() {
        let fixed = line.split('\t').next().unwrap();
        let number = fixed.split(' ').next().unwrap().parse().unwrap();
        let m = message(number).unwrap_or_else(|| panic!("{number} was sent and is gone"));
        assert_eq!(
            is(m),
            fixed,
            "a number that was sent: make a new one instead"
        );
        assert!(kept.insert(number), "{number} twice");
    }
    let new = MESSAGES.iter().filter(|m| !kept.contains(&m.number));
    let new = new.map(|m| format!("{}\t{}\n", is(m), example(m).english().unwrap()));
    let new: String = new.collect();
    if std::env::var_os("ANYWAY_ROUTE_WRITE_MESSAGES").is_some() {
        std::fs::write(path, file + &new).unwrap();
        return;
    }
    assert!(
        new.is_empty(),
        "not in words/sent.txt (scripts/words.sh adds them):\n{new}"
    );
}

/// Each alert has a headline with a number: a new kind without one fails here, and a new reason in
/// an alert where a test raises it (health/alert.rs, `unnumbered`).
#[test]
fn every_alert_has_a_number() {
    use crate::health::AlertKind;
    // Their sentence holds more than the headline, and is made by a constructor.
    let made = [1, 2, 15, 16, 17, 18, 20, 21, 22, 49, 50];
    for kind in AlertKind::ALL {
        let said = crate::line::Line::from(kind.words()).said();
        let found = said.is_some_and(|s| s.len() == 1 && s[0].message > AS_IT_IS);
        assert_eq!(
            found,
            !made.contains(&kind.number()),
            "{kind:?}: {}",
            kind.words()
        );
    }
}

#[test]
fn a_line_says_its_sentences_by_number() {
    use crate::line;
    let (a, b) = (line::name("A {b}"), line::name("B"));
    let why = entry!(Error, Stream, "{} has no channel {} now", a, 3);
    let whole = entry!(
        Error,
        Stream,
        "{}, {}",
        b,
        entry!(Error, Stream, "channel {}: {}", 2, why)
    );
    let said = whole.said().unwrap();
    let english: Vec<String> = said.iter().filter_map(Said::english).collect();
    assert_eq!(english, ["B", "channel 2", "A {b} has no channel 3 now"]);
    assert_eq!(said[2].details[0].text, "A {b}");
    assert_eq!(said[2].details[1].number, 3);
    // Two that are equal by chance are two all the same.
    let text = entry!(Error, Stream, "{} and {} are both announced at one address, and nothing tells which of them sends: not played", b, b);
    assert_eq!(text.said().unwrap()[0].details.len(), 2);
    // A system's words go as they are, and words of ours without a number are found out.
    let text = entry!(
        Error,
        Stream,
        "{} cannot be received: {}",
        b,
        line::other("os error 5")
    );
    assert_eq!(text.said().unwrap()[1], Said::as_it_is("os error 5"));
    assert_eq!(entry!(Error, Stream, "{} hums", b).said(), None);
}

/// Every `entry!` and `refusal!` of the files whose lines go to controllers, raised by a test or
/// not: its words stand in a sentence with a number. Those of the log alone are named here.
#[test]
fn the_words_of_every_line_are_in_a_sentence_with_a_number() {
    const LOG_ONLY: [&str; 8] = [
        "writing the patch file took {} ms",
        "a source of kind {}",
        // The example of the macro itself.
        "no packets from {}",
        "via {}",
        "(by {}{}{}{})",
        "device ID: {} ({}{} for this run only: nothing is written beside the patch file)",
        "device ID: {} ({}{} and kept in {})",
        "device ID: {} ({}{}, but it cannot be kept in {}: {})",
    ];
    // Put together from a piece of a sentence each: a test raises all they can be.
    const IN_PIECES: [&str; 7] = [
        "took {} {}{}",
        "{} of its audio comes {}",
        "{} of its audio is lost on its way: look at the network between it and this computer",
        "too late for a delay of {} ms; how late is not measured yet",
        "too late for a delay of {} ms now and then: look at the network between it and this computer",
        "{} is sent with fewer channels than are used here: {} are not there, and the outputs on it are silent. Its channels may have moved up: check what the others play",
        "the patch file could not be read ({}); starting with an empty patch that takes changes; the bad file is kept as {}",
    ];
    const SIGNS: &[char] = &[' ', ',', '.', ':', ';', '(', ')', '[', ']'];
    fn files(dir: &std::path::Path, out: &mut Vec<std::path::PathBuf>) {
        for entry in std::fs::read_dir(dir).unwrap() {
            let path = entry.unwrap().path();
            let name = path.file_name().unwrap().to_string_lossy().into_owned();
            if path.is_dir() && !["tests", "words", "view", "log"].contains(&name.as_str()) {
                files(&path, out);
            } else if name.ends_with(".rs") && !name.contains("tests") {
                out.push(path);
            }
        }
    }
    let table: String = table::ENGLISH
        .iter()
        .map(|(_, e)| format!("{e}\n"))
        .collect();
    let table = table.replace('"', "");
    let core = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
    let mut all = Vec::new();
    files(&core.join("src"), &mut all);
    files(&core.join("../anyway-route/src"), &mut all);
    let mut lacks = String::new();
    for path in all {
        let text = std::fs::read_to_string(&path).unwrap();
        let code = text.split("\nmod tests {").next().unwrap();
        for made in code
            .split("entry!(")
            .flat_map(|c| c.split("refusal!("))
            .skip(1)
        {
            // The level, the area, and the form between quotes.
            let Some((before, form)) = made.split_once('"') else {
                continue;
            };
            if before.contains(')') || before.contains(';') {
                continue;
            }
            let form = form.replace("\\\"", "");
            let form = form.split('"').next().unwrap();
            let form = form
                .split("\\\n")
                .map(str::trim_start)
                .collect::<Vec<_>>()
                .join("");
            if LOG_ONLY.contains(&form.trim_start()) || IN_PIECES.contains(&form.as_str()) {
                continue;
            }
            let mut words = form
                .split(['{', '}'])
                .step_by(2)
                .map(|w| w.trim_matches(SIGNS));
            if !words.all(|w| w.len() < 2 || table.contains(w)) {
                lacks += &format!("{}: {form}\n", path.file_name().unwrap().display());
            }
        }
    }
    assert!(
        lacks.is_empty(),
        "no sentence in words/ has these words:\n{lacks}"
    );
}

/// What reaches the history and the alerts as a text is read by its words.
#[test]
fn a_text_made_before_it_was_a_line_has_its_numbers() {
    for text in [
        "\"Studio\" (3b8a) says domain 3; this engine stays on 0 (--ptp-domain)",
        "3b8a asks for a heartbeat only every 61 s, and a registry may drop the engine in between. Once one has, the engine sends one every 5 s",
        "the registry 192.0.2.9:80 refuses this engine (400). Controllers there do not see it. The registry's own log says why.",
        "the registry 192.0.2.9:80 refuses 5 of 9 entries: send Desk, send Mic, receiver Amp and 2 more (400, 500). Controllers there do not see them. The registry's own log says why. The engine is registered with 192.0.2.8:80 now, and has not sent them there either.",
        "/a/patch.toml is missing; and cannot read /a/patch.toml.previous: denied",
        "/a/patch.toml is 9000000 bytes, larger than a patch file can be (8388608 bytes): it is not read",
        "/a/patch.toml does not match its checksum line (crc32 0a0b0c0d, the line says 00000001): edited by hand without removing the line, or damaged",
        "\"Desk\" is over this device's limit: no room for its audio: 17 channels are used here, which take 9.5 MB, and 2.0 of its 16.0 MB for received audio are free",
        "239.1.2.300 is not a group or address a send may use",
        "dropout: 1.30 s without audio from 2027-01-01T00:00:00Z, 12 packets lost, 3 too late to play, the sender restarted, and the playout resynced; 2 more dropouts since the last such line, 45 ms without audio in all, the latest from 2027-01-01T00:00:00Z",
        "stopped receiving after 12 s: 1070 packets received, 30 lost, 2 late, 0 reordered, 1 resync; 1 dropout, 30 ms without audio in all (the last 4, 1.00 s, not said before, the latest from 2027-01-01T00:00:00Z); 4 more times since the last such line",
        "the engine is stopping: since it started, 1 packet received, 0 lost, 0 late, 0 reordered, 0 resyncs; no dropouts (it stopped receiving once more, not said before)",
        "nothing of 5 streams is played, though their packets arrive: Stage 1, Stage 2, Stage 3 and 2 more",
        "1 of 5 streams is played again; 4 are not: Stage 2, Stage 3, Stage 4 and 1 more",
    ] {
        let said = of_plain(text);
        assert!(!said.is_empty(), "no numbers: {text}");
        let english: Vec<String> = said.iter().filter_map(Said::english).collect();
        assert_eq!(english.len(), said.len());
        for one in &english {
            let bare = one.trim_matches(['.', ' ']);
            assert!(text.contains(bare), "{bare:?} is not in {text:?}");
        }
    }
}

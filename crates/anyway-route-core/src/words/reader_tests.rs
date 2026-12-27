// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

use super::*;

/// The sentence as text, a place as `<name>`; `n` is what every count is.
fn say(text: &str, plural: Plural, n: i64) -> Result<String, Broken> {
    let mut out = String::new();
    read(text, plural, &|_| Some(n), &mut |part| {
        match part {
            Part::Text(t) => out.push_str(t),
            Part::Place(p) => out.push_str(&format!("<{p}>")),
        }
        Some(())
    })?;
    Ok(out)
}

fn tag(tag: &str) -> Plural {
    LANGUAGES.iter().find(|l| l.tag == tag).unwrap().plural
}

#[test]
fn places_and_apostrophes() {
    for (text, reads) in [
        ("", ""),
        ("a", "a"),
        ("{by}", "<by>"),
        ("{ by }", "<by>"),
        ("a {by} b {to}", "a <by> b <to>"),
        ("{by}{by}", "<by><by>"),
        ("the leader's time", "the leader's time"),
        ("the leader''s time", "the leader's time"),
        ("''", "'"),
        ("dogs'", "dogs'"),
        ("l''{leader}", "l'<leader>"),
        ("l’{leader}", "l’<leader>"),
        ("Nr. # {by}", "Nr. # <by>"),
        ("20 µs — „{by}“ ですà", "20 µs — „<by>“ ですà"),
        ("a, plural, one b", "a, plural, one b"),
    ] {
        assert_eq!(say(text, Plural::One, 1).as_deref(), Ok(reads), "{text}");
    }
}

#[test]
fn a_plural_takes_the_exact_number_then_the_form_then_other() {
    let text = "{n, plural, =0 {none} one {{n} step} =7 {seven, {to}} other {{n} steps}}";
    for (n, reads) in [
        (0, "none"),
        (1, "<n> step"),
        (2, "<n> steps"),
        (7, "seven, <to>"),
        (-1, "<n> step"),
        (i64::MIN, "<n> steps"),
        (i64::MAX, "<n> steps"),
    ] {
        assert_eq!(say(text, Plural::One, n).as_deref(), Ok(reads), "{n}");
    }
    // The order they stand in does not count, nor the spaces between them, and `#` is the number.
    let odd = "{ n ,plural,\n\tother{# steps}\r\n one {# leader''s}}";
    assert_eq!(say(odd, Plural::One, 1).as_deref(), Ok("<n> leader's"));
    assert_eq!(say(odd, Plural::One, 5).as_deref(), Ok("<n> steps"));
    // A form that is not there: other.
    assert_eq!(say(odd, tag("ar"), 2).as_deref(), Ok("<n> steps"));
}

#[test]
fn what_is_not_ours_is_refused() {
    for (text, why) in [
        ("{", Broken::Brace),
        ("}", Broken::Brace),
        ("a {by", Broken::Brace),
        ("a by}", Broken::Brace),
        ("{}", Broken::Name),
        ("{ }", Broken::Name),
        ("{by:ms1}", Broken::Name),
        ("{By}", Broken::Name),
        ("{1}", Broken::Name),
        ("{b y}", Broken::Name),
        ("{{by}}", Broken::Name),
        ("{bÿ}", Broken::Name),
        ("l'{by}", Broken::Apostrophe),
        ("{by'}", Broken::Name),
        ("a'}", Broken::Apostrophe),
        ("{n, number}", Broken::Plural),
        ("a {n, plural, other {b}}", Broken::Plural),
        ("{n, plural, other {b}} a", Broken::Plural),
        ("{n, plural, other {b}} {n}", Broken::Form),
        ("{n, select, other {b}}", Broken::Plural),
        ("{n, selectordinal, other {b}}", Broken::Plural),
        ("{n, plural, offset:1 other {b}}", Broken::Form),
        (
            "{n, plural, other {{n, plural, other {b}}}}",
            Broken::Plural,
        ),
        (
            "{n, plural, other {a {to, select, other {b}}}}",
            Broken::Plural,
        ),
        ("{n, plural}", Broken::Plural),
        ("{n, plural,}", Broken::Other),
        ("{n, plural, one {b}}", Broken::Other),
        ("{n, plural, lots {a} other {b}}", Broken::Form),
        ("{n, plural, = {a} other {b}}", Broken::Form),
        ("{n, plural, =+1 {a} other {b}}", Broken::Form),
        ("{n, plural, =-1 {a} other {b}}", Broken::Form),
        ("{n, plural, =1.5 {a} other {b}}", Broken::Form),
        (
            "{n, plural, =99999999999999999999 {a} other {b}}",
            Broken::Form,
        ),
        ("{n, plural, other}", Broken::Brace),
        ("{n, plural, other {b}", Broken::Brace),
        ("{n, plural, {a} other {b}}", Broken::Form),
        ("{n, plural, one {a'} other {b}}", Broken::Apostrophe),
        ("{n, plural, one {'#} other {b}}", Broken::Apostrophe),
    ] {
        assert_eq!(say(text, Plural::One, 1), Err(why), "{text}");
    }
    // What the caller does not have.
    let put = &mut |_: Part| Some(());
    let one = "{n, plural, one {a} other {b}}";
    assert_eq!(read(one, Plural::One, &|_| None, put), Err(Broken::Unknown));
    assert_eq!(
        read("{by}", Plural::One, &|_| None, &mut |_| None),
        Err(Broken::Unknown)
    );
}

/// The rules of Unicode CLDR 49 for whole numbers, for each language.
#[test]
fn the_plural_table() {
    use Form::*;
    let numbers = [
        0u64, 1, 2, 3, 10, 11, 99, 100, 101, 102, 103, 111, 1_000_000,
    ];
    let forms = |tag_: &str| numbers.map(|n| tag(tag_).form(n));
    let one = |zero, million| {
        let mut all = [Other; 13];
        (all[0], all[1], all[12]) = (zero, One, million);
        all
    };
    for t in ["ja", "ko", "th", "zh-Hans"] {
        assert_eq!(forms(t), [Other; 13], "{t}");
    }
    for t in ["en", "en-x-pirate", "de"] {
        assert_eq!(forms(t), one(Other, Other), "{t}");
    }
    assert_eq!(forms("hi"), one(One, Other));
    for t in ["it", "es-MX", "es-ES"] {
        assert_eq!(forms(t), one(Other, Many), "{t}");
    }
    for t in ["fr-FR", "fr-CA", "pt-BR"] {
        assert_eq!(forms(t), one(One, Many), "{t}");
    }
    assert_eq!(
        forms("ar"),
        [Zero, One, Two, Few, Few, Many, Many, Other, Other, Other, Few, Many, Other]
    );
    assert_eq!(LANGUAGES.len(), 15);
}

/// A form a language has is one it asks for, or one that may be left out; a form for one number
/// alone is that.
#[test]
fn forms_asked_for_are_the_forms_there_are() {
    for l in LANGUAGES {
        let mut of = [0u32; 6];
        for n in (0..2_000).chain([1_000_000, 5_000_000]) {
            let form = l.plural.form(n);
            of[form as usize] += 1;
            assert!(
                l.plural.forms().contains(&form) || l.plural.may_lack(form),
                "{} {n}",
                l.tag
            );
        }
        for (form, _) in Form::ALL {
            let met = of[form as usize];
            assert_eq!(
                l.plural.forms().contains(&form) || l.plural.may_lack(form),
                met > 0
            );
            assert_eq!(
                l.plural.is_one_number(Case::Form(form)),
                met == 1,
                "{}",
                l.tag
            );
        }
    }
}

/// A made-up sentence with six forms, as Arabic has them, without the number for 1 and 2.
#[test]
fn six_forms() {
    let text = "{n, plural, zero {no step} one {a step} two {a pair} few {{n} steps f} \
                many {{n} steps m} other {{n} steps o}}";
    for (n, reads) in [
        (0, "no step"),
        (1, "a step"),
        (2, "a pair"),
        (3, "<n> steps f"),
        (110, "<n> steps f"),
        (11, "<n> steps m"),
        (100, "<n> steps o"),
        (202, "<n> steps o"),
    ] {
        assert_eq!(say(text, tag("ar"), n).as_deref(), Ok(reads), "{n}");
    }
}

#[test]
fn a_very_long_sentence_is_read_in_one_pass() {
    let long = "{by} '' ".repeat(200_000);
    assert_eq!(say(&long, Plural::One, 1).unwrap().len(), 7 * 200_000);
    for hostile in ["{", "}", "'", "{n, plural, ", "one {", "=1 {a} "] {
        let text = hostile.repeat(200_000);
        let _ = say(&text, Plural::One, 1);
        let _ = say(&format!("{{n, plural, {text}}}"), Plural::One, 1);
    }
}

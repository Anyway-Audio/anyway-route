// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

use std::collections::BTreeSet;

use super::exchange::{decode, import, read_json, read_xliff, write_xliff, Unit};
use super::reader::Plural;
use super::reader::Sentence;
use super::*;

/// The repository's own files.
fn ours() -> Files {
    let top = concat!(env!("CARGO_MANIFEST_DIR"), "/../../");
    files::from_disk(top.as_ref()).unwrap()
}

/// What `scripts/words.sh --check` does, so that CI does it too.
#[test]
fn everything_made_from_words_is_up_to_date() {
    let files = ours();
    let made = make(&files);
    assert_eq!(made.faults, [""; 0]);
    for (path, text) in &made.files {
        assert!(
            files.get(path) == Some(text),
            "{path} is not up to date: scripts/words.sh"
        );
    }
    assert_eq!(
        made.notes, [""; 0],
        "Pirate is ours, so it is whole and fits its English"
    );
    assert!(made.files.contains_key(&seen_of(PIRATE)));
}

const KEY: &str = "alert_a";

/// A source of one sentence: `english` with a count `n`, a name `who` and a list `all`.
fn small(english: &str) -> Files {
    let about = r#"{ "alert_a": { "number": 1000, "note": "n", "keep": ["PTP", "--ptp-max"], "room": 60,
        "places": [
            { "name": "n", "kind": "count", "example": 3 },
            { "name": "who", "kind": "name", "example": "x" },
            { "name": "all", "kind": "literal", "example": ["a", "b"] } ] } }"#;
    let mut en = Object::default();
    en.set(KEY, english.to_string());
    [(EN.into(), en.write()), (ABOUT.into(), about.into())].into()
}

const ENGLISH_: &str = "{n, plural, one {PTP --ptp-max: {n} by {who}: {all}} \
                        other {PTP --ptp-max: {n}s by {who}: {all}}}";

fn with(tag: &str, text: &str) -> Files {
    let mut files = small(ENGLISH_);
    files.insert(file_of(tag), one(text));
    files
}

fn one(text: &str) -> String {
    let mut o = Object::default();
    o.set(KEY, text.to_string());
    o.write()
}

fn faults(tag: &str, text: &str) -> Vec<String> {
    let source = Source::read(&small(ENGLISH_))
        .map_err(|f| f.join("\n"))
        .unwrap();
    source.faults(tag, KEY, text)
}

/// A sentence with everything in it that must be, around `x`.
fn whole(x: &str) -> String {
    format!("{x}PTP --ptp-max {{n}} {{who}} {{all}}")
}

fn plural(forms: &[(&str, &str)]) -> String {
    let forms = forms.iter().map(|(f, x)| format!(" {f} {{{x}}}"));
    format!("{{n, plural,{}}}", forms.collect::<String>())
}

#[test]
fn each_language_has_its_own_forms() {
    let (w, no_n) = (whole(""), "PTP --ptp-max {who} {all}");
    for (tag, forms, ok) in [
        ("de", vec!["one", "other"], true),
        ("de", vec!["other"], false),
        ("de", vec!["one", "few", "other"], false),
        ("de", vec!["one", "many", "other"], false),
        ("ja", vec!["other"], true),
        ("ja", vec!["one", "other"], false),
        ("fr", vec!["one", "other"], true),
        ("fr-CA", vec!["one", "many", "other"], true),
        ("es-MX", vec!["one", "other"], true),
        ("pt-BR", vec!["one", "many", "other"], true),
        ("it", vec!["one", "two", "other"], false),
        ("hi", vec!["one", "other"], true),
        ("hi", vec!["one", "many", "other"], false),
        (
            "ar",
            vec!["zero", "one", "two", "few", "many", "other"],
            true,
        ),
        ("ar", vec!["zero", "one", "two", "few", "other"], false),
        ("ar", vec!["one", "other"], false),
        ("de", vec!["=0", "one", "other"], true),
        ("de", vec!["one", "one", "other"], false),
        ("de", vec!["=0", "=0", "one", "other"], false),
    ] {
        let forms: Vec<(&str, &str)> = forms.iter().map(|f| (*f, w.as_str())).collect();
        let found = faults(tag, &plural(&forms));
        assert_eq!(found.is_empty(), ok, "{tag} {forms:?}: {found:?}");
    }
    // The number may be left out only where the form is for one number alone.
    for (tag, without, ok) in [
        ("ar", "zero", true),
        ("ar", "one", true),
        ("ar", "two", true),
        ("ar", "few", false),
        ("ar", "many", false),
        ("ar", "other", false),
        ("de", "one", true),
        ("de", "other", false),
        ("it", "one", true),
        ("fr-FR", "one", false),
        ("hi", "one", false),
        ("pt-BR", "one", false),
        ("fr-FR", "=1", true),
        ("ja", "other", false),
    ] {
        let mut forms: Vec<&str> = language(tag)
            .unwrap()
            .plural
            .forms()
            .iter()
            .map(|f| reader::Form::ALL.iter().find(|(g, _)| g == f).unwrap().1)
            .collect();
        if !forms.contains(&without) {
            forms.insert(0, without);
        }
        let of = |f: &str| if f == without { no_n } else { w.as_str() };
        let forms: Vec<(&str, &str)> = forms.iter().map(|f| (*f, of(f))).collect();
        let found = faults(tag, &plural(&forms));
        assert_eq!(found.is_empty(), ok, "{tag} {without}: {found:?}");
    }
    // One form for all: with a plural around it or without.
    assert_eq!(faults("ko", &whole("")), [""; 0]);
    assert!(!faults("de", &whole("")).is_empty());
}

#[test]
fn what_a_translation_may_not_do() {
    let good = |x: &str| plural(&[("one", &whole(x)), ("other", &whole(""))]);
    for fine in [
        "",
        "l’",
        "c'est ",
        "\u{200f}",
        "ab\u{200d}",
        "z. B. ",
        "100 % & ",
        "Nr. 5.2 ",
        "a -- b ",
        "(--ptp-max). ",
    ] {
        assert_eq!(faults("de", &good(fine)), [""; 0], "{fine:?}");
    }
    for (bad, why) in [
        ("{by} ", "there is no place {by}"),
        ("{n:ms1} ", "a place's name"),
        ("{who, select, other {}} ", "only a plural"),
        ("<b>", "HTML"),
        ("&lt;", "HTML"),
        ("&#8238;", "HTML"),
        ("\u{202e}", "U+202E"),
        ("\u{2066}", "U+2066"),
        ("\u{2069}", "U+2069"),
        ("\u{0}", "U+0000"),
        ("\n", "U+000A"),
        ("\u{85}", "U+0085"),
        ("\u{2028}", "U+2028"),
        ("\u{feff}", "U+FEFF"),
        ("\u{ad}", "U+00AD"),
        ("\u{2060}", "U+2060"),
        ("\u{e0041}", "U+E0041"),
        ("--no-serve ", "--no-serve: an option"),
        ("(--ptp-max=0) ", "--ptp-max=0: an option"),
        (" ", "a space at an end"),
        ("{ who} ", "to be written as"),
        ("# ", "to be written as"),
        ("it''s ", "to be written as"),
        ("l'{who} ", "write ’"),
        ("l''{who} ", "write ’"),
        (
            "see https://x.example/a ",
            "https://x.example/a: an address",
        ),
        ("see www.evil.com, ", "www.evil.com: an address"),
        ("evil.com ", "evil.com: an address"),
        ("a@b.example ", "a@b.example: an address"),
        ("192.0.2.1 ", "192.0.2.1: an address"),
        ("192.0.2.1:80 ", "192.0.2.1:80: an address"),
        ("2001:db8::1 ", "2001:db8::1: an address"),
        ("one very long sentence, which goes on ", "room for 60"),
    ] {
        let found = faults("de", &good(bad)).join("; ");
        assert!(found.contains(why), "{bad:?}: {found}");
    }
    for (whole, why) in [
        ("PTP --ptp-max {n} {who}", "{all} is missing"),
        (
            "PTP --ptp-max-step {n} {who} {all}",
            "--ptp-max must be there",
        ),
        ("PTP x--ptp-max {n} {who} {all}", "--ptp-max must be there"),
        ("PTP —ptp-max {n} {who} {all}", "--ptp-max must be there"),
        ("ptp --ptp-max {n} {who} {all}", "PTP must be there"),
        ("", "empty"),
    ] {
        let found = faults(
            "de",
            &plural(&[("one", whole), ("other", &super::tests::whole(""))]),
        );
        assert!(found.join("; ").contains(why), "{whole:?}: {found:?}");
    }
    // The plural is about what the English counts.
    let about_all = whole("");
    let text = format!("{{all_count, plural, one {{{about_all}}} other {{{about_all}}}}}");
    assert!(faults("de", &text)
        .join("")
        .contains("the plural is about n"));
    // How many a list has can be said, and need not be.
    assert_eq!(faults("de", &good("{all_count} ")), [""; 0]);
    let long = plural(&[("one", &whole(&"x".repeat(1 << 20))), ("other", &whole(""))]);
    assert_eq!(faults("de", &long).len(), 1);
    assert!(!faults("de", &"{".repeat(1 << 20)).is_empty());
    assert!(!faults("xx", &good("")).is_empty());
}

#[test]
fn a_fault_in_the_source_is_named() {
    let say = |files: &Files| match Source::read(files) {
        Ok(_) => String::new(),
        Err(faults) => faults.join("; "),
    };
    assert_eq!(say(&small(ENGLISH_)), "");
    let w = whole("");
    for (english, why) in [
        (whole("{who} "), "{who} is there twice"),
        (w.replace(" {all}", ""), "{all} is missing"),
        (w.replace("--ptp-max", "it"), "--ptp-max must be there"),
        (whole("it's '"), ""),
        (w.replace("{who}", "'{who}"), "write ’"),
        (w.replace("{who}", "{who:ms1}"), "a place's name"),
        (w.replace("{who}", "{who"), "a place's name"),
        (w.clone() + "}", "a brace"),
        (w.replace("{who}", "{}"), "a place's name"),
    ] {
        let found = say(&small(&english));
        assert_eq!(found.is_empty(), why.is_empty(), "{english}: {found}");
        assert!(found.contains(why), "{english}: {found}");
    }
    let files = small(ENGLISH_);
    let changed = |from: &str, to: &str| {
        let mut files = files.clone();
        let about = files[ABOUT].replacen(from, to, 1);
        assert_ne!(about, files[ABOUT], "{from}");
        files.insert(ABOUT.into(), about);
        say(&files)
    };
    for (from, to, why) in [
        (
            "\"note\": \"n\"",
            "\"note\": \" \"",
            "a translator needs a note",
        ),
        ("1000", "999", "begin at 1000"),
        ("alert_a", "alert_b", "nothing about alert_a"),
        ("\"count\",", "\"count\", \"how\": \"ms1\",", "how of n"),
        ("\"count\"", "\"duration\"", "how of n"),
        ("\"count\"", "\"thing\"", "unknown variant"),
        ("\"example\": 3", "\"example\": \"3\"", "example of n"),
        ("[\"a\", \"b\"]", "[]", "example of all"),
        ("\"name\": \"who\"", "\"name\": \"n\"", "there twice"),
        ("\"name\": \"who\"", "\"name\": \"all_count\"", "all_count"),
        (
            "\"name\": \"who\"",
            "\"name\": \"Who\"",
            "no name for a place",
        ),
        ("\"room\"", "\"rooms\"", "unknown field"),
        ("\"room\": 60", "\"room\": 6", "room for 6"),
    ] {
        let found = changed(from, to);
        assert!(found.contains(why), "{to}: {found}");
    }
    let mut twice = files.clone();
    twice.insert(EN.into(), "{\"alert_a\": \"x\", \"alert_a\": \"y\"}".into());
    assert!(say(&twice).contains("there twice"));
    // A key that is not ours.
    for key in ["clock_x", "alert_X", "alert_a-b", "alert.x"] {
        let swap = |path: &str| files[path].replace("alert_a", key);
        let files = [(EN.into(), swap(EN)), (ABOUT.into(), swap(ABOUT))].into();
        assert!(say(&files).contains("a key is"), "{key}");
    }
}

/// Runs `make` and keeps what it writes, as `scripts/words.sh` does.
fn run(files: &mut Files) -> Made {
    let made = make(files);
    assert_eq!(made.faults, [""; 0]);
    files.extend(made.files.clone());
    made
}

const DE: &str = "{n, plural, one {PTP --ptp-max: ein {n}, {who}: {all}} other {PTP --ptp-max: {n}, {who}: {all}}}";

#[test]
fn a_translation_whose_english_changed_is_not_shown_until_it_is_looked_at() {
    let mut files = with("de", DE);
    assert_eq!(run(&mut files).notes, [""; 0]);
    assert!(files[TABLE].contains("ein {n}"));
    let record = files[&seen_of("de")].clone();
    // Nothing changed: nothing is written again.
    assert_eq!(run(&mut files).files[&seen_of("de")], record);

    let newer = ENGLISH_.replace("by {who}", "from {who}");
    files.insert(EN.into(), one(&newer));
    let made = run(&mut files);
    assert!(
        made.notes[0].contains("the English has changed"),
        "{:?}",
        made.notes
    );
    assert!(!files[TABLE].contains("ein {n}") && !files[TABLE].contains("(\"de\""));
    // Run again, it is still so: the record is not renewed by itself.
    assert_eq!(run(&mut files).notes.len(), 1);
    assert_eq!(files[&seen_of("de")], record);

    // A person says that it still fits, or changes it.
    let mut looked = files.clone();
    looked.extend(same(&files, "de", KEY).unwrap());
    assert_eq!(run(&mut looked).notes, [""; 0]);
    assert!(looked[TABLE].contains("ein {n}"));
    assert_eq!(same(&files, "all", KEY).unwrap().len(), 1);
    let mut changed = files.clone();
    changed.insert(file_of("de"), one(&DE.replace("ein", "genau ein")));
    assert_eq!(run(&mut changed).notes, [""; 0]);
    assert!(changed[TABLE].contains("genau ein"));

    // The English back as it was: the translation fits again.
    files.insert(EN.into(), one(ENGLISH_));
    assert_eq!(run(&mut files).notes, [""; 0]);

    // An old translation whose places are gone holds nobody up, and cannot be passed as the same.
    let fewer = files[ABOUT].replace("--ptp-max", "--ptp-min");
    files.insert(ABOUT.into(), fewer);
    files.insert(EN.into(), one(&ENGLISH_.replace("--ptp-max", "--ptp-min")));
    assert_eq!(run(&mut files).notes.len(), 1);
    assert!(same(&files, "de", KEY)
        .unwrap_err()
        .contains("--ptp-min must be there"));
    assert!(same(&files, "de", "alert_b").is_err() && same(&files, "it", KEY).is_err());
}

#[test]
fn a_country_has_its_own_and_the_rest_from_the_common_file() {
    let es = DE.replace("ein", "uno");
    let mut files = with("es", &es);
    run(&mut files);
    let table = files[TABLE].clone();
    assert!(table.contains("(\"es-MX\", ES_MX)") && table.contains("(\"es-ES\", ES_ES)"));
    assert!(!table.contains("\"es\"") && table.matches("uno {n}").count() == 2);
    files.insert(file_of("es-MX"), one(&DE.replace("ein", "un")));
    run(&mut files);
    let table = files[TABLE].clone();
    assert!(table.matches("uno {n}").count() == 1 && table.matches(": un {n}").count() == 1);
    // The country's own is old: the common one, which fits, stands in.
    let old = files[&seen_of("es-MX")].replace(&fingerprint(ENGLISH_), "0000000000000000");
    files.insert(seen_of("es-MX"), old);
    run(&mut files);
    assert_eq!(files[TABLE].matches("uno {n}").count(), 2);
}

#[test]
fn faults_stop_everything_and_what_is_missing_does_not() {
    let mut files = with("de", "{\"");
    assert!(make(&files).files.is_empty());
    files = with("de", DE);
    files.insert(file_of("it"), "{ \"alert_z\": \"x\" }".into());
    let made = make(&files);
    assert!(made.faults[0].contains("no such key") && made.files.is_empty());
    files.insert(file_of("it"), "{\n}\n".into());
    assert_eq!(make(&files).faults, [""; 0]);
    files.insert(file_of("tlh"), one(DE));
    assert!(make(&files).faults[0].contains("not a language"));
    files.remove(&file_of("tlh"));
    files.insert(seen_of("ja"), "{\n}\n".into());
    assert!(make(&files).faults[0].contains("its language has no file"));
    files.insert(file_of("de"), "{\"a\": \"x\", \"a\": \"x\"}".into());
    assert!(make(&files).faults[0].contains("there twice"));
}

#[test]
fn what_would_not_be_seen_in_the_table_is_escaped() {
    let text = quoted("a\"b\\c\u{200f}d’\u{a0}ü");
    assert_eq!(text, "\"a\\\"b\\\\c\\u{200f}d’\\u{a0}ü\"");
}

/// One way to write a sentence, and it reads as before.
#[test]
fn canonical_is_one_way() {
    use super::check::canonical;
    for (text, reads) in [
        (
            "{ n ,plural,\n  other{# x}\r\n  one {it''s # x} }",
            "{n, plural, other {{n} x} one {it's {n} x}}",
        ),
        (
            "{n, plural, =0 {} other {a}}",
            "{n, plural, =0 {} other {a}}",
        ),
        (
            "{n, plural, one {dogs''} other {''{n}}}",
            "{n, plural, one {dogs''} other {''{n}}}",
        ),
        ("a '''' b", "a '''' b"),
        ("dogs' # {who }", "dogs' # {who}"),
    ] {
        assert_eq!(canonical(text).as_deref(), Ok(reads), "{text}");
        assert_eq!(canonical(reads).as_deref(), Ok(reads), "{text}");
    }
    assert!(canonical("{n, plural, one {a}}").is_err());
}

/// A made-up translation of every sentence of the repository.
fn made_up(files: &Files) -> Vec<(String, String)> {
    let source = Source::read(files).map_err(|f| f.join("\n")).unwrap();
    let all = source.english.0.iter();
    all.map(|(key, english)| {
        let made = english.replace("PTP ", "PTP-Ü & it’s ");
        let made = made.replace(" has only ", " hat nur ");
        let made = made.replace(" still on ", " immer noch auf ");
        let same = made == *english;
        let made = match same {
            true if english.contains(", plural,") => english
                .replace("one {", "one {Ü ")
                .replace("other {", "other {Ü "),
            true => format!("Ü {made}"),
            false => made,
        };
        (key.clone(), made)
    })
    .collect()
}

/// The file as Lokalise's documentation describes its JSON: other order, other escapes, `#`, two
/// apostrophes for one, line ends of Windows, and what is not translated empty, null, or English.
/// Not tried with Lokalise itself.
#[test]
fn json_comes_back_from_a_platform() {
    let files = ours();
    let words = made_up(&files);
    let english = Object::<String>::read(EN, &files[EN]).unwrap();
    let mut out = String::from("\u{feff}{\r\n");
    for (i, (key, text)) in words.iter().rev().enumerate() {
        // `#` is the count in a plural alone.
        let count = if text.contains(", plural,") {
            "# "
        } else {
            "{count} "
        };
        let text = text
            .replace('\'', "''")
            .replace("{count} ", count)
            .replace(", plural, one", ", plural,\n one");
        let quoted = serde_json::Value::from(text).to_string();
        let quoted = quoted.replace('’', "\\u2019").replace('/', "\\/");
        let value = match i {
            0 => "\"\"".into(),
            1 => "null".into(),
            3 => serde_json::Value::from(english.get(key).unwrap().as_str()).to_string(),
            2 => format!("{{ \"translation\": {quoted}, \"notes\": \"x\" }}"),
            _ => quoted,
        };
        out.push_str(&format!("    \"{key}\" : {value},\r\n"));
    }
    out.push_str("    \"alert_not_ours\": \"x\"\r\n}");
    let units = read_json(&decode(out.as_bytes()).unwrap()).unwrap();
    let done = import(&files, "de", &units, None).unwrap();
    assert_eq!(done.faults, ["alert_not_ours: no such key"]);
    assert_eq!(done.notes.len(), 1, "{:?}", done.notes);
    assert!(done.notes[0].contains("the English came back"));
    assert_eq!(done.taken, words.len() - 3);
    // Byte for byte what went out, in the English's order.
    let back = Object::<String>::read("de", &done.files["words/de.json"]).unwrap();
    let went: Vec<&(String, String)> = words
        .iter()
        .filter(|(k, _)| back.get(k).is_some())
        .collect();
    assert_eq!(back.0.iter().collect::<Vec<_>>(), went);
    let mut files = files.clone();
    files.extend(done.files.clone());
    let made = run(&mut files);
    assert_eq!(
        made.files["words/seen/de.json"],
        done.files["words/seen/de.json"]
    );
}

#[test]
fn xliff_goes_out_and_comes_back() {
    let mut files = ours();
    let words = made_up(&files);
    let out = write_xliff(&files, "de").unwrap();
    let (tag, units) = read_xliff(&out).unwrap();
    assert_eq!(tag.as_deref(), Some("de"));
    assert_eq!(units.len(), words.len());
    assert!(units.iter().all(|u| u.text.is_empty()));
    assert_eq!(import(&files, "de", &units, None).unwrap().taken, 0);
    let en = Object::<String>::read(EN, &files[EN]).unwrap();
    let english: Vec<&String> = en.0.iter().map(|(_, t)| t).collect();
    assert_eq!(
        units
            .iter()
            .map(|u| u.english.as_ref().unwrap())
            .collect::<Vec<_>>(),
        english
    );
    // Filled in, then saved by a program in its own way: names before the tags, marks, an older
    // translation beside, numbers for characters, and UTF-16.
    let mut other = out.clone();
    for (_, text) in &words {
        let text = text
            .replace('&', "&amp;")
            .replace('\'', "&#39;")
            .replace('Ü', "&#xDC;");
        let mark = format!(
            "<target state='translated'><mrk mtype=\"seg\" mid=\"0\">{text}</mrk></target>\
            <alt-trans><source>old</source><target>alt</target></alt-trans>"
        );
        other = other.replacen("<target state=\"needs-translation\"></target>", &mark, 1);
    }
    other = other
        .replace("trans-unit", "x:trans-unit")
        .replace("<source>", "<!-- <a> --><source>");
    other = other.replace("><source>PTP ", "><source><![CDATA[PTP]]> ");
    let bytes: Vec<u8> = [0xfeff]
        .into_iter()
        .chain(other.encode_utf16())
        .flat_map(u16::to_le_bytes)
        .collect();
    let (_, units) = read_xliff(&decode(&bytes).unwrap()).unwrap();
    let texts: Vec<(String, String)> = units
        .iter()
        .map(|u| (u.key.clone(), u.text.clone()))
        .collect();
    assert_eq!(texts, words);
    let done = import(&files, "de", &units, None).unwrap();
    assert_eq!(done.faults, [""; 0]);
    files.extend(done.files);
    run(&mut files);
    // Out again, with the translations in it, and back: the same.
    let again = write_xliff(&files, "de").unwrap();
    assert_eq!(again.matches("state=\"translated\"").count(), done.taken);
    let (_, units) = read_xliff(&again).unwrap();
    let done = import(&files, "de", &units, None).unwrap();
    assert_eq!(done.files[&file_of("de")], files[&file_of("de")]);
}

/// The English moved on while the translators had it.
#[test]
fn what_comes_back_late_is_kept_and_not_shown() {
    let mut files = small(&ENGLISH_.replace("by", "from"));
    let unit = |english: Option<&str>| Unit {
        key: KEY.into(),
        english: english.map(String::from),
        text: DE.into(),
    };
    let mut theirs = Object::default();
    theirs.set(KEY, ENGLISH_.to_string());
    for done in [
        import(&files, "de", &[unit(Some(ENGLISH_))], None).unwrap(),
        import(&files, "de", &[unit(None)], Some(&theirs)).unwrap(),
    ] {
        assert!(
            done.taken == 1 && done.notes[0].contains("another English"),
            "{:?}",
            done.notes
        );
        let mut files = files.clone();
        files.extend(done.files);
        assert_eq!(run(&mut files).notes.len(), 1);
        assert!(!files[TABLE].contains("ein {n}"));
    }
    let done = import(&files, "de", &[unit(None), unit(None)], None).unwrap();
    assert!(done.taken == 1 && done.faults[0].contains("there twice"));
    files.extend(done.files);
    assert_eq!(run(&mut files).notes, [""; 0]);
}

#[test]
fn a_file_that_is_hostile_or_broken_is_refused() {
    let head = "<xliff version=\"1.2\"><file target-language=\"de\"><body>";
    let unit = |x: &str| {
        format!("{head}<trans-unit id=\"alert_a\">{x}</trans-unit></body></file></xliff>")
    };
    for bad in [
        String::new(),
        "x".into(),
        "<html></html>".into(),
        "<!DOCTYPE x [<!ENTITY a \"b\">]><xliff version=\"1.2\"/>".into(),
        "<xliff version=\"2.0\"/>".into(),
        "<xliff/>".into(),
        unit("<target>&boom;</target>"),
        unit("<target>& </target>"),
        unit("<target>&#xD800;</target>"),
        unit("<target>a<g id=\"1\">b</g></target>"),
        unit("<target>a<x id=\"1\"/></target>"),
        unit("<target"),
        unit("<!-- "),
        unit("<target>a</target>").replace("</trans-unit></body></file></xliff>", ""),
        unit("<target><![CDATA[a"),
        format!("{head}<trans-unit id=\"a>"),
        format!("{head}<trans-unit id=a>"),
    ] {
        assert!(read_xliff(&bad).is_err(), "{bad}");
    }
    let (_, units) = read_xliff(&unit("<note from='a > b'/><target>a</target>")).unwrap();
    assert_eq!(units[0].text, "a");
    let (_, units) = read_xliff(&unit("<target>&#x202E;&lt;b></target>")).unwrap();
    assert_eq!(units[0].text, "\u{202e}<b>");
    let done = import(&small(ENGLISH_), "de", &units, None).unwrap();
    assert!(done.files.is_empty() && done.faults[0].contains("U+202E"));
    for bad in [
        "",
        "[]",
        "{\"a\": 1}",
        "{\"a\": [\"b\"]}",
        "{\"a\": \"b\", \"a\": \"c\"}",
        "{\"a\": {\"b\": \"c\"}}",
    ] {
        assert!(read_json(bad).is_err(), "{bad}");
    }
    assert!(decode(&[0xff, 0xfe, 0x00, 0xd8]).is_err() && decode(&[0xc3]).is_err());
    // English and Pirate do not travel.
    for tag in ["en", PIRATE, "xx"] {
        assert!(import(&ours(), tag, &[], None).is_err() && write_xliff(&ours(), tag).is_err());
    }
}

/// The languages of the decision: thirteen, and Pirate.
#[test]
fn the_languages() {
    let tags: BTreeSet<&str> = LANGUAGES.iter().map(|l| l.tag).collect();
    let want = "ar de en en-x-pirate es-ES es-MX fr-CA fr-FR hi it ja ko pt-BR th zh-Hans";
    assert_eq!(tags, want.split(' ').collect());
    assert_eq!(language("es").unwrap().plural, Plural::OneMany);
    assert_eq!(language("fr").unwrap().plural, Plural::ZeroOneMany);
    assert!(language("xx").is_none() && language("").is_none());
}

/// A sentence that a screen alone shows has no number, and is in no list of what the engine sends.
#[test]
fn a_screens_own_sentence_has_no_number() {
    let files = |key: &str, number: &str, text: &str| -> Files {
        let about = format!(
            r#"{{ "{key}": {{ {number}"note": "n", "places": [ {{ "name": "who", "kind": "name", "example": "x" }} ] }} }}"#
        );
        let mut en = Object::default();
        en.set(key, text.to_string());
        [(EN.into(), en.write()), (ABOUT.into(), about)].into()
    };
    let made = make(&files("dante_a", "", "to {who}"));
    assert_eq!(made.faults, [""; 0]);
    assert!(made.files[OF_SCREEN].contains("pub const DANTE_A: &str = \"to {who}\";"));
    assert!(!made.files[TABLE].contains("to {who}"));
    for (key, number, why) in [
        ("dante_a", "\"number\": 1000, ", "has no number"),
        ("alert_a", "", "needs a number"),
        (
            "other_a",
            "",
            "begins with alert_, event_, history_, refused_, app_ or dante_ or page_",
        ),
    ] {
        let faults = make(&files(key, number, "to {who}")).faults;
        assert!(faults.iter().any(|f| f.contains(why)), "{faults:?}");
    }
}

/// What a screen does with the files: each English sentence, its places filled, is found again by
/// its words, and its own translation comes back with the same in its places.
#[test]
fn every_sentence_is_found_by_its_english() {
    let files = ours();
    let source = Source::read(&files).unwrap();
    let pirate = Object::<String>::read("", &files[&file_of(PIRATE)]).unwrap();
    let mut flat = Vec::new();
    for (key, english) in &source.english.0 {
        flat.extend([english.as_str(), pirate.get(key).unwrap()]);
    }
    let mut told = told::Told::none();
    told.take(PIRATE, &flat.join("\0"), "");
    let mut wrong = Vec::new();
    for (key, english) in &source.english.0 {
        for n in [1, 3] {
            let filled = |sentence: &str| {
                let mut out = String::new();
                let places = &source.about.get(key).unwrap().places;
                reader::read(
                    sentence,
                    language(PIRATE).unwrap().plural,
                    &|_| Some(n),
                    &mut |p| {
                        match p {
                            reader::Part::Text(t) => out.push_str(t),
                            reader::Part::Place(name) => {
                                let at = places.iter().position(|p| p.name == name);
                                let count = Sentence::of(english).unwrap().count == Some(name);
                                match at {
                                    _ if count => out.push_str(&n.to_string()),
                                    Some(at) if places[at].is_list() => {
                                        out.push_str(&vec!["Xq"; n as usize].join(", "));
                                    }
                                    at => out.push_str(&format!("Xq{}", at.unwrap_or(9))),
                                }
                            }
                        }
                        Some(())
                    },
                )
                .unwrap();
                out
            };
            let (text, own) = (filled(english), filled(pirate.get(key).unwrap()));
            // One that is a place alone stays as it is.
            let said = told.say(&text).unwrap_or_else(|| text.clone());
            if said != own {
                wrong.push(format!("{key}: {text}: {said}, not {own}"));
            }
        }
    }
    assert_eq!(wrong, [""; 0]);
}

#[test]
fn a_sentence_of_the_page_in_no_language_file_is_seen() {
    let rust = r##"
        // "a comment is none"
        let a = format!("the device {name} is gone, {:.1} ms", x); let c = '"'; let r = r#"raw "text here" too"#;
        const B: &str = "Two words\tThree small words"; put("state"); x.expect("no such thing");
        mod tests { "not this one" }"##;
    let of = |js| {
        let all = inline::texts(rust, js);
        let all = all.iter().map(|t| (t.line, t.sentence()));
        all.collect::<Vec<_>>()
    };
    let text = |line, t: &str| (line, t.to_string());
    assert_eq!(
        of(false)[..3],
        [
            text(3, "the device {name} is gone, {value} ms"),
            text(4, "Two words"),
            text(4, "Three small words")
        ]
    );
    let js = r#"el("p", "quiet small", `${p.identity.name} sends ${n === 1 ? "one stream" : `${n} streams`}`); /"a b/.test('Is it?');"#;
    let all = inline::texts(js, true);
    let all: Vec<String> = all.iter().map(inline::Text::sentence).collect();
    assert_eq!(
        all,
        [
            "one stream",
            "{value} streams",
            "{name} sends {value}",
            "Is it?"
        ]
    );

    let mut files = Files::from([
        (
            EN.to_string(),
            r#"{"page_a": "one stream", "page_b": "{x} sends {y}"}"#.to_string(),
        ),
        ("page/a.mjs".to_string(), js.to_string()),
    ]);
    let (now, more) = inline::count(&files).unwrap();
    assert!(
        now.ends_with("\n   2 page/a.mjs\n") && more.is_empty(),
        "{now}"
    );
    files.insert(inline::INLINE.into(), now.replace("   2 ", "   1 "));
    assert_eq!(inline::count(&files).unwrap().1.len(), 1);
}

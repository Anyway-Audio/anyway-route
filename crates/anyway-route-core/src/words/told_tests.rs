// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

use super::*;

const NAMES: &str = "Solo\0Truck waits";

fn told(tag: &str, sentences: &[(&str, &str)]) -> Told {
    let flat: Vec<&str> = sentences.iter().flat_map(|s| [s.0, s.1]).collect();
    let mut told = Told::none();
    told.take(tag, &flat.join("\0"), NAMES);
    told
}

const STEPS: &str = "{count, plural, one {one step to {to}} other {{count} steps to {to}}}";

#[test]
fn a_sentence_is_found_by_its_english_and_its_places_stay() {
    let t = told(
        "en-x-pirate",
        &[
            ("Send", "Fire"),
            ("{computer} sends it", "{computer} be sendin’ it"),
            ("{a} sends it to {b}", "to {b} goes it, by {a}"),
            ("sends silence", "be silent"),
        ],
    );
    let say = |text: &str| t.say(text).unwrap_or_else(|| format!("= {text}"));
    assert_eq!(say("Send"), "Fire");
    assert_eq!(say("Rack PC sends it"), "Rack PC be sendin’ it");
    assert_eq!(say("Rack sends it to Truck"), "to Truck goes it, by Rack");
    assert_eq!(say("Sender"), "= Sender");
    assert_eq!(say(" sends it"), "=  sends it");
    assert_eq!(say(""), "= ");
    // What holds a place's braces is a value as any other.
    assert_eq!(say("{b} sends it to {a}"), "to {a} goes it, by {b}");
}

#[test]
fn a_name_is_never_a_sentence() {
    let t = told(
        "en-x-pirate",
        &[("Solo", "Alone"), ("{who} waits", "{who} be waitin’")],
    );
    assert_eq!(t.say("Solo"), None);
    assert_eq!(t.say("Truck waits"), None);
    assert_eq!(t.say("Solo waits").as_deref(), Some("Solo be waitin’"));
}

#[test]
fn a_count_takes_the_form_of_its_language() {
    let own = "{count, plural, one {{count} Schritt zu {to}} other {{count} Schritte zu {to}}}";
    let t = told("de", &[(STEPS, own)]);
    assert_eq!(t.say("one step to A").as_deref(), Some("1 Schritt zu A"));
    assert_eq!(t.say("7 steps to A").as_deref(), Some("7 Schritte zu A"));
    assert_eq!(t.say("1 steps to A"), None);
    assert_eq!(t.say("many steps to A"), None);
    let six = "{count, plural, zero {z{to}} one {o{to}} two {t{to}} few {f{to}} many {m{to}} other {x{to}}}";
    let t = told("ar", &[(STEPS, six)]);
    for (n, form) in [(0, "z"), (2, "t"), (3, "f"), (11, "m"), (100, "x")] {
        let said = t.say(&format!("{n} steps to A"));
        assert_eq!(said, Some(format!("{form}\u{2068}A\u{2069}")));
    }
}

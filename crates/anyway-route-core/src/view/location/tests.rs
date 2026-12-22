// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

use super::*;
use crate::view::fixtures::*;

fn paths(v: &[&str]) -> Vec<Location> {
    v.iter().map(|t| Location::parse(t)).collect()
}

#[test]
fn a_path_is_levels_by_slash_shown_with_spaced_slashes() {
    let l = Location::parse("  FOH Booth/Rack B ");
    assert_eq!(l.0, ["FOH Booth", "Rack B"]);
    assert_eq!(l.text(), "FOH Booth / Rack B");
    assert_eq!(l.shown(), "FOH Booth / Rack B");
    assert_eq!(l.key(), "l:FOH Booth / Rack B");
}

#[test]
fn odd_role_text_gives_a_sound_location() {
    for t in ["", "   ", "/", "///", " / / ", "\u{feff}"] {
        assert!(Location::parse(t).is_none(), "{t:?}");
        assert_eq!(Location::parse(t).shown(), "No location");
        assert_eq!(Location::parse(t).text(), "");
    }
    assert_eq!(Location::parse("/Stage//Left/").0, ["Stage", "Left"]);
    assert_eq!(Location::parse("Stage\u{7}").0, ["Stage\u{7}"]); // kept as text
    let long = "x".repeat(10_000);
    assert_eq!(Location::parse(&long).0, std::slice::from_ref(&long));
}

#[test]
fn no_location_is_last_and_levels_order_one_by_one() {
    let mut v = paths(&[
        "Stage",
        "",
        "FOH Booth / Rack B",
        "FOH Booth",
        "foh booth / Rack A",
    ]);
    v.sort_by(location_order);
    let shown: Vec<_> = v.iter().map(Location::shown).collect();
    assert_eq!(
        shown,
        [
            "FOH Booth",
            "FOH Booth / Rack B",
            "foh booth / Rack A",
            "Stage",
            "No location"
        ]
    );
}

#[test]
fn suggestions_come_level_by_level_in_the_spelling_in_use() {
    let u = paths(&["FOH Booth / Rack A", "FOH Booth / Rack B", "Stage"]);
    assert_eq!(suggestions(&u, ""), ["FOH Booth", "Stage"]);
    assert_eq!(suggestions(&u, "FOH B"), ["FOH Booth"]);
    assert_eq!(suggestions(&u, "foh b"), ["FOH Booth"]);
    assert_eq!(
        suggestions(&u, "foh booth / "),
        ["FOH Booth / Rack A", "FOH Booth / Rack B"]
    );
    assert_eq!(
        suggestions(&u, "fohbooth / r"),
        ["FOH Booth / Rack A", "FOH Booth / Rack B"]
    );
    assert!(suggestions(&u, "House / ").is_empty());
}

#[test]
fn a_near_duplicate_asks_for_the_spelling_in_use() {
    let u = paths(&["FOH Booth / Rack B"]);
    assert_eq!(
        near_duplicate(&u, &Location::parse("FohBooth")),
        Some(Location::parse("FOH Booth"))
    );
    assert_eq!(
        near_duplicate(&u, &Location::parse("foh-booth / RACK b")),
        Some(Location::parse("FOH Booth / Rack B"))
    );
    assert_eq!(
        near_duplicate(&u, &Location::parse("FOH Booth / Rack C")),
        None
    );
    assert_eq!(
        near_duplicate(&u, &Location::parse("FOH Booth / Rack B")),
        None
    );
    // A level left as typed: the levels below it are not matched.
    assert_eq!(near_duplicate(&u, &Location::parse("House / rack b")), None);
}

#[test]
fn a_punctuation_only_level_matches_nothing() {
    let u = paths(&["—", "Stage"]);
    assert_eq!(near_duplicate(&u, &Location::parse("-")), None);
    assert_eq!(near_duplicate(&u, &Location::parse("...")), None);
    assert_eq!(normal("—"), "");
    assert_eq!(normal("FOH-Booth 2"), "fohbooth2");
}

#[test]
fn a_device_with_no_role_read_has_no_location() {
    let mut d = engine("a", "Console");
    assert!(Location::of(&d).is_none());
    d.role = Some("Stage".into());
    assert_eq!(Location::of(&d).text(), "Stage");
}

#[test]
fn the_locations_in_use_are_distinct_and_in_order() {
    let mut a = engine("a", "Console");
    a.role = Some("Stage".into());
    let mut b = engine("b", "Laptop");
    b.role = Some("FOH Booth/ Rack B".into());
    let mut c = engine("c", "Stagebox A");
    c.role = Some(" Stage ".into());
    let d = engine("d", "House");
    let u = in_use(&[a, b, c, d]);
    assert_eq!(u, paths(&["FOH Booth / Rack B", "Stage"]));
}

#[test]
fn suggestions_are_paths_in_use_with_how_many_devices() {
    let ds = [
        located(engine("c", "Console"), "FOH Booth / Rack B"),
        located(engine("l", "Laptop"), "FOH Booth"),
        located(engine("s", "Stagebox A"), "Stage"),
    ];
    let s = suggest(&ds, "x", "Fo");
    assert_eq!(
        s.iter()
            .map(|x| (x.text.as_str(), x.in_use.as_str()))
            .collect::<Vec<_>>(),
        [
            ("FOH Booth", "2 devices"),
            ("FOH Booth / Rack B", "1 device")
        ]
    );
    assert_eq!(
        (s[1].parent.as_str(), s[1].last.as_str()),
        ("FOH Booth / ", "Rack B")
    );
}

#[test]
fn the_question_names_the_location_in_use_and_how_to_keep_ones_own() {
    let ds = [
        located(engine("c", "Console"), "FOH Booth / Rack B"),
        located(engine("l", "Laptop"), "FOH Booth"),
        engine("n", "New"),
    ];
    let q = question(&ds, "n", "FohBooth").expect("question");
    assert_eq!(
        (
            q.ask.as_str(),
            q.why.as_str(),
            q.take.as_str(),
            q.keep.as_str()
        ),
        (
            "Use FOH Booth?",
            "In use by 2 devices",
            "Use FOH Booth",
            "Keep FohBooth"
        )
    );
    assert!(question(&ds, "n", "FOH Booth").is_none());
    assert!(question(&ds, "n", "   ").is_none());
}

#[test]
fn the_device_being_edited_is_not_counted_in_what_is_offered_or_asked() {
    let ds = [
        located(engine("c", "Console"), "FOH Booth"),
        located(engine("n", "New"), "FOH Booth"),
    ];
    let s = suggest(&ds, "n", "Fo");
    assert_eq!(s.len(), 1);
    assert_eq!(s[0].in_use, "1 device");
    assert_eq!(suggest(&ds, "x", "Fo")[0].in_use, "2 devices");
    let q = question(&ds, "n", "FohBooth").unwrap();
    assert_eq!(q.why, "In use by 1 device");
    // Alone at its path, a device is offered nothing and asked nothing.
    let alone = [located(engine("n", "New"), "FOH Booth")];
    assert!(suggest(&alone, "n", "Fo").is_empty());
    assert!(question(&alone, "n", "FohBooth").is_none());
}

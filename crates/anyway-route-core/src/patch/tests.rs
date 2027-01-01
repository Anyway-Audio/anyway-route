// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

use super::*;

fn sub(id: u32, name: &str, map: &[(u16, u16)]) -> Subscription {
    Subscription {
        id,
        label: format!("label {id}"),
        name: name.to_string(),
        identity: None,
        follow: None,
        enabled: true,
        last_ptp: false,
        redundant_set: 0,
        delay_us: None,
        map: map
            .iter()
            .map(|&(output, channel)| MapEntry { output, channel })
            .collect(),
        paths: vec![PathEntry {
            endpoint: id,
            sdp: None,
        }],
    }
}

fn patch() -> Patch {
    Patch::new(
        "Anyway Route test",
        None,
        (1..=4).map(|n| format!("Out {n}")).collect(),
    )
}

#[test]
fn adding_a_map_takes_the_output_from_the_earlier_subscription() {
    let mut p = patch();
    p.add(sub(1, "a", &[(1, 1), (2, 2)])).unwrap();
    let lost = p.add(sub(2, "b", &[(2, 1)])).unwrap();
    assert_eq!(lost, vec![1]);
    assert_eq!(
        p.get(1).unwrap().map,
        vec![MapEntry {
            output: 1,
            channel: 1
        }]
    );
    assert_eq!(
        p.get(2).unwrap().map,
        vec![MapEntry {
            output: 2,
            channel: 1
        }]
    );
}

#[test]
fn set_map_takes_outputs_too() {
    let mut p = patch();
    p.add(sub(1, "a", &[(1, 1), (2, 2)])).unwrap();
    p.add(sub(2, "b", &[(3, 1)])).unwrap();
    let lost = p
        .set_map(
            2,
            vec![MapEntry {
                output: 1,
                channel: 1,
            }],
        )
        .unwrap();
    assert_eq!(lost, vec![1]);
    assert_eq!(
        p.get(1).unwrap().map,
        vec![MapEntry {
            output: 2,
            channel: 2
        }]
    );
    assert_eq!(p.set_map(9, vec![]), Err(PatchError::UnknownId(9)));
}

fn line(output: u16, to: Option<(&str, u16)>) -> RouteLine {
    RouteLine {
        output,
        to: to.map(|(n, c)| (n.to_string(), c)),
        expects: None,
    }
}

fn expecting(output: u16, to: Option<(&str, u16)>, was: Option<(&str, u16)>) -> RouteLine {
    RouteLine {
        expects: Some(was.map(|(n, c)| (n.to_string(), c))),
        ..line(output, to)
    }
}

/// Outputs 1 to 4; A on 1 and 2, B on 3, C turned off on 4.
fn routed() -> Patch {
    let mut p = Patch::new(
        "Engine",
        None,
        (1..=4).map(|n| format!("Out {n}")).collect(),
    );
    p.add(sub(1, "A", &[(1, 1), (2, 2)])).unwrap();
    p.add(sub(2, "B", &[(3, 1)])).unwrap();
    let mut c = sub(3, "C", &[(4, 1)]);
    c.enabled = false;
    p.add(c).unwrap();
    p
}

#[test]
fn an_output_plays_the_turned_on_subscription_that_has_it() {
    let p = routed();
    assert_eq!(p.plays(1), Some(("A", 1)));
    assert_eq!(p.plays(2), Some(("A", 2)));
    assert_eq!(p.plays(3), Some(("B", 1)));
    assert_eq!(p.plays(4), None, "turned off: nothing plays");
    assert_eq!(p.plays(5), None);
}

#[test]
fn a_take_makes_every_route_in_one_edit() {
    let p = routed();
    // 1 moves to B's channel 2; 3 goes silent, and B keeps 1; 4 gets A.
    let e = p
        .with_routes(&[
            line(1, Some(("B", 2))),
            line(3, None),
            line(4, Some(("A", 3))),
        ])
        .unwrap();
    let q = &e.patch;
    assert_eq!(q.plays(1), Some(("B", 2)));
    assert_eq!(q.plays(2), Some(("A", 2)));
    assert_eq!(q.plays(3), None);
    assert_eq!(q.plays(4), Some(("A", 3)));
    assert_eq!(e.changed, [1, 2]);
    assert!(e.added.is_empty());
    // C was turned off on output 4, and has no output left.
    assert_eq!(e.removed.iter().map(|s| s.id).collect::<Vec<_>>(), [3]);
    assert_eq!(
        e.outputs,
        [
            (1, Some(("A".to_string(), 1)), Some(("B".to_string(), 2))),
            (3, Some(("B".to_string(), 1)), None),
            (4, None, Some(("A".to_string(), 3))),
        ]
    );
    assert_eq!(p, routed(), "the patch it was made from is as it was");
}

#[test]
fn two_outputs_swap_in_one_take() {
    let p = routed();
    let e = p
        .with_routes(&[line(1, Some(("B", 1))), line(3, Some(("A", 1)))])
        .unwrap();
    assert_eq!(e.patch.plays(1), Some(("B", 1)));
    assert_eq!(e.patch.plays(3), Some(("A", 1)));
    assert_eq!(e.patch.plays(2), Some(("A", 2)));
    assert_eq!(e.changed, [1, 2]);
    assert!(e.added.is_empty() && e.removed.is_empty());
}

#[test]
fn a_take_to_a_stream_not_subscribed_adds_one_subscription_for_all_its_routes() {
    let p = routed();
    let e = p
        .with_routes(&[line(1, Some(("New", 1))), line(2, Some(("New", 2)))])
        .unwrap();
    assert_eq!(e.added, [4]);
    // A had outputs 1 and 2 only.
    assert_eq!(e.removed.iter().map(|s| s.id).collect::<Vec<_>>(), [1]);
    let new = e.patch.get(4).unwrap();
    assert_eq!((new.name.as_str(), new.enabled), ("New", true));
    assert_eq!(
        new.paths,
        [PathEntry {
            endpoint: 4,
            sdp: None
        }]
    );
    assert_eq!(new.redundant_set, 1, "the lowest set no subscription has");
    assert_eq!(e.patch.plays(1), Some(("New", 1)));
    assert_eq!(e.patch.plays(2), Some(("New", 2)));
    assert_eq!(e.patch.next_id(), 5);
}

#[test]
fn a_take_turns_on_the_subscription_it_routes_to_and_leaves_an_idle_one_alone() {
    let mut p = routed();
    // D plays on nothing, and is not of this take.
    p.add(sub(4, "D", &[])).unwrap();
    let e = p.with_routes(&[line(4, Some(("C", 1)))]).unwrap();
    assert_eq!(e.changed, [3]);
    assert!(e.patch.get(3).unwrap().enabled);
    assert_eq!(e.patch.plays(4), Some(("C", 1)));
    assert!(
        e.patch.get(4).is_some(),
        "one that played on nothing before stays"
    );
    assert!(e.removed.is_empty());
}

#[test]
fn a_take_that_asks_for_what_is_there_changes_nothing() {
    let p = routed();
    let e = p
        .with_routes(&[
            line(1, Some(("A", 1))),
            line(3, Some(("B", 1))),
            // Nothing has an entry on no output 5 here; output 4's is C's, turned off.
        ])
        .unwrap();
    assert!(e.is_empty());
    assert!(e.outputs.is_empty());
    assert_eq!(e.patch, p);
    assert!(p.with_routes(&[]).unwrap().is_empty());
}

#[test]
fn one_unexpected_output_refuses_the_whole_take() {
    let p = routed();
    let lines = [
        expecting(1, Some(("B", 2)), Some(("A", 1))),
        // Output 3 plays B's channel 1, not nothing.
        expecting(3, Some(("A", 3)), None),
    ];
    assert_eq!(p.with_routes(&lines), Err(PatchError::Changed(3)));
    // What is expected is compared with the patch before the take, not with the lines
    // before: both hold here.
    let e = p
        .with_routes(&[
            expecting(1, Some(("B", 1)), Some(("A", 1))),
            expecting(3, Some(("A", 1)), Some(("B", 1))),
            expecting(4, None, None),
        ])
        .unwrap();
    assert_eq!(e.patch.plays(1), Some(("B", 1)));
    assert_eq!(e.patch.plays(3), Some(("A", 1)));
}

#[test]
fn a_take_the_patch_cannot_hold_is_refused() {
    let p = routed();
    let bad = |lines: &[RouteLine]| p.with_routes(lines).unwrap_err();
    assert_eq!(bad(&[line(5, None)]), PatchError::UnknownOutput(5));
    assert_eq!(bad(&[line(0, None)]), PatchError::UnknownOutput(0));
    assert_eq!(
        bad(&[line(1, None), line(1, Some(("A", 1)))]),
        PatchError::DuplicateOutputInTake(1)
    );
    assert_eq!(bad(&[line(1, Some(("A", 0)))]), PatchError::BadChannel(0));
    assert_eq!(bad(&[line(1, Some(("A", 65)))]), PatchError::BadChannel(65));
    assert_eq!(
        bad(&[line(2, Some((" ", 1)))]),
        PatchError::BadStreamName(2)
    );
    assert_eq!(
        bad(&[line(2, Some(("a\nb", 1)))]),
        PatchError::BadStreamName(2)
    );
    let long = "n".repeat(MAX_TEXT + 1);
    assert_eq!(
        bad(&[line(2, Some((&long, 1)))]),
        PatchError::BadStreamName(2)
    );
    let many: Vec<RouteLine> = (0..=MAX_TAKE_LINES).map(|_| line(1, None)).collect();
    assert_eq!(bad(&many), PatchError::TooManyRoutes);
}

#[test]
fn a_full_engine_takes_a_change_that_ends_within_the_limit() {
    let outputs = (1..=MAX_SUBSCRIPTIONS)
        .map(|n| format!("Out {n}"))
        .collect();
    let mut p = Patch::new("Engine", None, outputs);
    for n in 1..=MAX_SUBSCRIPTIONS as u16 {
        p.add(sub(u32::from(n), &format!("S{n}"), &[(n, 1)]))
            .unwrap();
    }
    // One click's calls would add the 33rd before they removed the one it replaces.
    let e = p.with_routes(&[line(1, Some(("New", 1)))]).unwrap();
    assert_eq!(e.patch.subscriptions.len(), MAX_SUBSCRIPTIONS);
    assert_eq!(e.patch.plays(1), Some(("New", 1)));
    // A 33rd that replaces nothing is refused: output 1's subscription keeps an output.
    let mut two = p.clone();
    two.set_map(
        1,
        vec![MapEntry {
            output: 1,
            channel: 1,
        }],
    )
    .unwrap();
    let wide = Patch {
        outputs: (1..=MAX_SUBSCRIPTIONS + 1)
            .map(|n| format!("Out {n}"))
            .collect(),
        ..two
    };
    assert_eq!(
        wide.with_routes(&[line(33, Some(("New", 1)))]),
        Err(PatchError::TooMany(MAX_SUBSCRIPTIONS))
    );
}

#[test]
fn a_route_on_a_channel_the_card_no_longer_has_keeps_its_subscription() {
    let mut p = routed();
    // A virtual card cut to 2 outputs: B's route on 3 and C's on 4 are kept, missing.
    p.card = Some(Card {
        kind: CardKind::Null,
        outputs: 2,
        inputs: 0,
    });
    let mut a = p.get(1).unwrap().clone();
    a.map.push(MapEntry {
        output: 3,
        channel: 3,
    });
    p.set_map(2, vec![]).unwrap();
    p.get_mut(1).unwrap().map = a.map;
    assert_eq!(
        p.with_routes(&[line(3, None)]),
        Err(PatchError::UnknownOutput(3))
    );
    // A loses both outputs the card has, and stays for the one it has no longer.
    let e = p.with_routes(&[line(1, None), line(2, None)]).unwrap();
    assert!(e.removed.is_empty());
    assert_eq!(
        e.patch.get(1).unwrap().map,
        [MapEntry {
            output: 3,
            channel: 3
        }]
    );
}

#[test]
fn an_unknown_output_is_refused_and_nothing_changes() {
    let mut p = patch();
    p.add(sub(1, "a", &[(1, 1)])).unwrap();
    let before = p.clone();
    assert_eq!(
        p.add(sub(2, "b", &[(1, 1), (5, 1)])),
        Err(PatchError::UnknownOutput(5))
    );
    assert_eq!(
        p.add(sub(2, "b", &[(0, 1)])),
        Err(PatchError::UnknownOutput(0))
    );
    assert_eq!(
        p.set_map(
            1,
            vec![MapEntry {
                output: 9,
                channel: 1
            }]
        ),
        Err(PatchError::UnknownOutput(9))
    );
    assert_eq!(p, before);
}

#[test]
fn bad_maps_are_refused() {
    let mut p = patch();
    assert_eq!(
        p.add(sub(1, "a", &[(1, 1), (1, 2)])),
        Err(PatchError::DuplicateOutputInMap(1))
    );
    assert_eq!(
        p.add(sub(1, "a", &[(1, 0)])),
        Err(PatchError::BadChannel(0))
    );
    assert_eq!(p.add(sub(1, "", &[])), Err(PatchError::EmptyName));
    assert!(p.subscriptions.is_empty());
}

#[test]
fn an_id_is_not_reused_after_a_remove() {
    let mut p = patch();
    assert_eq!(p.next_id(), 1);
    p.add(sub(1, "a", &[])).unwrap();
    p.add(sub(2, "b", &[])).unwrap();
    let gone = p.remove(2).unwrap();
    assert_eq!(gone.id, 2);
    assert_eq!(p.next_id(), 3);
    assert_eq!(p.remove(2), Err(PatchError::UnknownId(2)));
    assert_eq!(p.add(sub(2, "c", &[])), Err(PatchError::BadId(2)));
}

#[test]
fn the_33rd_subscription_is_refused() {
    let mut p = patch();
    for _ in 0..MAX_SUBSCRIPTIONS {
        let id = p.next_id();
        p.add(sub(id, "s", &[])).unwrap();
    }
    let id = p.next_id();
    assert_eq!(
        p.add(sub(id, "s", &[])),
        Err(PatchError::TooMany(MAX_SUBSCRIPTIONS))
    );
}

#[test]
fn a_second_path_endpoint_raises_the_high_water_mark() {
    let mut p = patch();
    let mut s = sub(1, "a", &[]);
    s.paths.push(PathEntry {
        endpoint: 2,
        sdp: None,
    });
    p.add(s).unwrap();
    assert_eq!(p.next_id(), 3);
}

#[test]
fn next_id_at_the_top_refuses() {
    let mut p = patch();
    p.last_id = u32::MAX;
    assert_eq!(p.next_id(), u32::MAX);
    assert_eq!(
        p.add(sub(u32::MAX, "a", &[])),
        Err(PatchError::TooMany(MAX_SUBSCRIPTIONS))
    );
    assert!(p.subscriptions.is_empty());
}

#[test]
fn validate_raises_last_id_and_names_contradictions() {
    let mut p = patch();
    p.subscriptions.push(sub(5, "a", &[(1, 1)]));
    p.validate().unwrap();
    assert_eq!(p.last_id, 5);
    p.subscriptions[0].paths.push(PathEntry {
        endpoint: 9,
        sdp: None,
    });
    p.validate().unwrap();
    assert_eq!(p.last_id, 9);
    p.subscriptions.push(sub(6, "b", &[(1, 1)]));
    assert!(p.validate().unwrap_err().contains("output 1"));
    p.subscriptions[1] = sub(9, "b", &[]);
    assert!(p.validate().unwrap_err().contains("endpoint 9"));
    p.subscriptions[1] = sub(6, "b", &[]);
    p.subscriptions[0].paths.push(PathEntry {
        endpoint: 10,
        sdp: None,
    });
    assert!(p.validate().is_err());
}

#[test]
fn a_second_path_takes_the_next_id_and_can_be_removed() {
    let mut p = patch();
    p.add(sub(1, "a", &[])).unwrap();
    p.add(sub(2, "b", &[])).unwrap();
    assert_eq!(p.add_path(1, Some("v=0".into())), Ok(3));
    assert_eq!(p.get(1).unwrap().paths[1].endpoint, 3);
    assert_eq!(p.get(1).unwrap().paths[1].sdp.as_deref(), Some("v=0"));
    assert_eq!(p.next_id(), 4);
    // A third path, or a path for a subscription that does not exist, is refused.
    assert_eq!(
        p.add_path(1, None),
        Err(PatchError::TooMany(MAX_SUBSCRIPTIONS))
    );
    assert_eq!(p.add_path(9, None), Err(PatchError::UnknownId(9)));
    // Path 1's endpoint is not a second path.
    assert_eq!(p.remove_path(1), Err(PatchError::UnknownId(1)));
    assert_eq!(p.remove_path(3), Ok(1));
    assert_eq!(p.get(1).unwrap().paths.len(), 1);
    assert_eq!(p.remove_path(3), Err(PatchError::UnknownId(3)));
    // The endpoint id is not reused.
    assert_eq!(p.add_path(2, None), Ok(4));
    p.validate().unwrap();
}

#[test]
fn text_past_the_limits_or_with_control_characters_is_refused() {
    let long = "x".repeat(MAX_TEXT + 1);
    // 255 bytes: 127 two-byte characters and one more byte.
    let most = format!("{}x", "\u{e9}".repeat(MAX_TEXT / 2));
    assert_eq!(most.len(), MAX_TEXT);
    let mut p = patch();
    type Set = fn(&mut Subscription, &str);
    let cases: [(Set, PatchError, PatchError); 3] = [
        (
            |s, t| s.name = t.into(),
            PatchError::TooLong("name"),
            PatchError::BadText("name"),
        ),
        (
            |s, t| s.label = t.into(),
            PatchError::TooLong("label"),
            PatchError::BadText("label"),
        ),
        (
            |s, t| s.identity = Some(t.into()),
            PatchError::TooLong("identity"),
            PatchError::BadText("identity"),
        ),
    ];
    for (set, too_long, bad) in cases {
        let mut s = sub(1, "a", &[]);
        set(&mut s, &long);
        assert_eq!(p.add(s), Err(too_long));
        let mut s = sub(1, "a", &[]);
        set(&mut s, "a\nb");
        assert_eq!(p.add(s), Err(bad));
        let mut s = sub(1, "a", &[]);
        set(&mut s, &most);
        assert_eq!(s.check(), Ok(()));
    }
    let mut s = sub(1, "a", &[]);
    s.paths[0].sdp = Some("v".repeat(MAX_SDP + 1));
    assert_eq!(p.add(s), Err(PatchError::TooLong("sdp")));
    assert!(p.subscriptions.is_empty());
    p.add(sub(1, "a", &[])).unwrap();
    assert_eq!(
        p.add_path(1, Some("v".repeat(MAX_SDP + 1))),
        Err(PatchError::TooLong("sdp"))
    );
    assert_eq!(p.add_path(1, Some("v".repeat(MAX_SDP))), Ok(2));
}

#[test]
fn validate_refuses_text_past_the_limits() {
    let mut p = patch();
    p.subscriptions.push(sub(1, &"x".repeat(MAX_TEXT + 1), &[]));
    assert!(p.validate().unwrap_err().contains("name"));
    let mut p = patch();
    p.subscriptions.push(sub(1, "a", &[]));
    p.subscriptions[0].label = "a\u{7}b".into();
    assert!(p.validate().unwrap_err().contains("label"));
    let mut p = patch();
    p.outputs[1] = "x".repeat(MAX_TEXT + 1);
    assert!(p.validate().unwrap_err().contains("output 2"));
    // A device's long output names are cut when a patch is made, between characters.
    let p = Patch::new("a", None, vec!["x".repeat(MAX_TEXT + 9)]);
    assert_eq!(p.outputs[0].len(), MAX_TEXT);
    let p = Patch::new("a", None, vec![format!("xx{}", "\u{1F3B5}".repeat(64))]);
    assert_eq!(p.outputs[0], format!("xx{}", "\u{1F3B5}".repeat(63)));
}

#[test]
fn text_is_limited_to_255_bytes_at_a_change() {
    assert_eq!(MAX_TEXT, 255);
    assert_eq!(check_text("name", &"x".repeat(255)), Ok(()));
    assert_eq!(
        check_text("name", &"x".repeat(256)),
        Err(PatchError::TooLong("name"))
    );
    // A four-byte character across the limit: bytes 253 to 256.
    let across = format!("{}\u{1F3B5}", "x".repeat(252));
    assert_eq!(across.len(), 256);
    assert_eq!(
        check_text("name", &across),
        Err(PatchError::TooLong("name"))
    );
    // The same character ending on the limit.
    let fits = format!("{}\u{1F3B5}", "x".repeat(251));
    assert_eq!(fits.len(), 255);
    assert_eq!(check_text("name", &fits), Ok(()));
    // Cut between characters, never inside one.
    assert_eq!(cut_text(&across), "x".repeat(252));
    assert_eq!(cut_text(&fits), fits);
    assert_eq!(cut_text("short"), "short");
    assert_eq!(cut_text(""), "");
}

#[test]
fn a_longer_name_saved_before_still_loads_and_is_kept_until_it_is_changed() {
    // Saved while the limit was 255 characters: 255 four-byte characters, 1,020 bytes.
    let old = "\u{1F3B5}".repeat(MAX_TEXT);
    let mut p = patch();
    p.subscriptions.push(sub(1, &old, &[]));
    p.subscriptions[0].label = old.clone();
    assert_eq!(p.validate(), Ok(()));
    // From a file, as it is: read, checked, and the name and label whole.
    let text = format!(
            "version = 2\nname = \"n\"\noutputs = [\"o\"]\nlast_id = 1\n[[subscription]]\nid = 1\nlabel = \"{old}\"\nname = \"{old}\"\nenabled = true\nlast_ptp = false\nredundant_set = 0\n[[subscription.path]]\nendpoint = 1\n"
        );
    let (again, _) = Patch::parse_file(&text).unwrap();
    assert_eq!(again.subscriptions[0].name, old);
    assert_eq!(again.subscriptions[0].label, old);
    // More than 255 characters never loaded, and still does not.
    let mut p = patch();
    p.subscriptions
        .push(sub(1, &"\u{1F3B5}".repeat(MAX_TEXT + 1), &[]));
    assert!(p.validate().unwrap_err().contains("name"));
    // As it was, it passes a change of something else; changed, it meets the limit.
    let was = sub(1, &old, &[]);
    let mut now = was.clone();
    now.enabled = false;
    assert_eq!(now.check_change(&was), Ok(()));
    now.name = format!("{old}x");
    assert_eq!(now.check_change(&was), Err(PatchError::TooLong("name")));
    now.name = "\u{1F3B5}".repeat(64);
    assert_eq!(now.check_change(&was), Err(PatchError::TooLong("name")));
    now.name = "\u{1F3B5}".repeat(63);
    assert_eq!(now.check_change(&was), Ok(()));
    // A new one never takes it.
    assert_eq!(was.check(), Err(PatchError::TooLong("name")));
}

#[test]
fn feed_map_is_by_output_and_zero_based() {
    let mut p = patch();
    p.add(sub(1, "a", &[(3, 1), (4, 2)])).unwrap();
    assert_eq!(p.feed_map(1), Some(vec![None, None, Some(0), Some(1)]));
    assert_eq!(p.feed_map(2), None);
}

fn with_speakers() -> Patch {
    let mut p = patch();
    p.known_outputs.push(KnownOutput {
        block: SPEAKERS_BLOCK,
        was: None,
        id: String::new(),
        name: "Speakers".into(),
        outputs: vec!["Speakers 1".into(), "Speakers 2".into()],
    });
    p
}

/// Outputs beside the card have numbers of their own from 257 on, and the card's stay what
/// they were: in a map, by name, in a take, and in the file, which only then is version 6.
#[test]
fn outputs_beside_the_card_have_their_own_numbers() {
    let card = patch();
    let outputs = card.outputs.len() as u16;
    let mut p = with_speakers();
    assert_eq!(p.output_name(1), card.output_name(1));
    assert_eq!(p.output_name(257), Some("Speakers 1"));
    for n in [0, outputs + 1, 256, 259, 512, 513, u16::MAX] {
        assert!(!p.has_output(n) && p.output_name(n).is_none(), "{n}");
    }
    p.add(sub(1, "a", &[(1, 1), (258, 2)])).unwrap();
    let map = p.feed_map(1).unwrap();
    assert_eq!(map.len(), 258);
    let played: Vec<_> = (0..).zip(&map).filter(|(_, c)| c.is_some()).collect();
    assert_eq!(played, [(0, &Some(0)), (257, &Some(1))]);
    assert_eq!(
        p.add(sub(2, "b", &[(259, 1)])),
        Err(PatchError::UnknownOutput(259))
    );
    // A route to the speakers takes nothing from the card.
    let line = RouteLine {
        output: 257,
        to: Some(("b".into(), 1)),
        expects: Some(None),
    };
    let taken = p.with_routes(&[line]).unwrap().patch;
    assert_eq!(taken.plays(1), Some(("a", 1)));
    assert_eq!(taken.plays(257), Some(("b", 1)));

    assert_eq!((card.file_version(), p.file_version()), (3, 6));
    p.version = p.file_version();
    let text = toml::to_string(&p).unwrap();
    let (read, _) = Patch::parse_file(&text).unwrap();
    assert_eq!(read, p);
    // In an older file the table is no field, and a route on it is a contradiction.
    let old = text.replace("version = 6", "version = 5");
    assert!(matches!(
        Patch::parse_file(&old),
        Err(ReadError::Contradicts(_))
    ));
    for (was, bad) in [
        ("block = 1", "block = 0"),
        ("block = 1", "block = 31"),
        ("\"Speakers 1\", \"Speakers 2\"", ""),
    ] {
        assert!(text.contains(was), "{text}");
        let bad = Patch::parse_file(&text.replace(was, bad));
        assert!(matches!(bad, Err(ReadError::Contradicts(_))), "{bad:?}");
    }
    p.known_outputs.push(p.known_outputs[0].clone());
    assert!(p.validate().unwrap_err().contains("twice"));
}

const UID_A: &str = "00112233445566778899aabbccddeeff";
const UID_B: &str = "ffeeddccbbaa99887766554433221100";

fn with_inputs(n: usize) -> Patch {
    let mut p = patch();
    p.inputs = (1..=n).map(|i| format!("In {i}")).collect();
    p
}

fn send(id: u32, name: &str, uid: &str, session: u64, group_last: u8) -> SendStream {
    SendStream {
        id,
        uid: uid.to_string(),
        session_id: session,
        name: name.to_string(),
        enabled: true,
        group: Ipv4Addr::new(239, 69, 0, group_last),
        port: SEND_PORT,
        sources: vec![1, 2],
        format: Format::default(),
    }
}

#[test]
fn a_version_1_patch_migrates_and_keeps_what_it_had() {
    let mut p = patch();
    p.version = 1;
    p.add(sub(1, "a", &[(1, 1)])).unwrap();
    let before = p.clone();
    assert_eq!(p.migrate(), Some(1));
    assert_eq!(p.version, PATCH_VERSION);
    assert_eq!(p.subscriptions, before.subscriptions);
    assert_eq!(p.outputs, before.outputs);
    assert_eq!(p.last_id, before.last_id);
    assert!(p.sends.is_empty() && p.inputs.is_empty() && p.input_device.is_none());
    assert_eq!(p.migrate(), None);
}

#[test]
fn the_default_format_is_l24_48k_1_ms() {
    let f = Format::default();
    assert_eq!(
        (f.encoding.as_str(), f.sample_rate, f.frames_per_packet),
        ("L24", 48_000, 48)
    );
}

#[test]
fn sources_keep_their_order_and_nine_unknown_or_none_are_refused() {
    let p = with_inputs(8);
    assert_eq!(p.check_sources(&[3, 1, 2]), Ok(()));
    assert_eq!(p.check_sources(&[1, 2, 3, 4, 5, 6, 7, 8]), Ok(()));
    assert_eq!(
        p.check_sources(&[1, 2, 3, 4, 5, 6, 7, 8, 1]),
        Err(PatchError::BadSources)
    );
    assert_eq!(p.check_sources(&[]), Err(PatchError::BadSources));
    assert_eq!(p.check_sources(&[1, 9]), Err(PatchError::UnknownSource(9)));
    assert_eq!(p.check_sources(&[0]), Err(PatchError::UnknownSource(0)));
    let mut q = with_inputs(4);
    q.add_send(send(1, "s", UID_A, 7, 1)).unwrap();
    let mut again = send(2, "t", UID_B, 8, 2);
    again.sources = vec![4, 2, 3];
    q.add_send(again).unwrap();
    assert_eq!(q.send(2).unwrap().sources, vec![4, 2, 3]);
}

#[test]
fn a_seventeenth_send_is_refused() {
    let mut p = with_inputs(2);
    for n in 1..=16u32 {
        let uid = format!("{n:032x}");
        p.add_send(send(n, &format!("s{n}"), &uid, u64::from(n), n as u8))
            .unwrap();
    }
    let uid = format!("{:032x}", 17);
    assert_eq!(
        p.add_send(send(17, "s17", &uid, 17, 17)),
        Err(PatchError::TooManySends(MAX_SENDS))
    );
    assert_eq!(p.sends.len(), 16);
}

#[test]
fn two_sends_never_share_a_group_session_or_name() {
    let mut p = with_inputs(2);
    p.add_send(send(1, "a", UID_A, 7, 1)).unwrap();
    assert_eq!(
        p.add_send(send(2, "a", UID_B, 8, 2)),
        Err(PatchError::DuplicateSendName)
    );
    assert_eq!(
        p.add_send(send(2, "b", UID_B, 7, 2)),
        Err(PatchError::BadId(2))
    );
    assert_eq!(
        p.add_send(send(2, "b", UID_B, 8, 1)),
        Err(PatchError::BadId(2))
    );
    assert_eq!(
        p.add_send(send(2, "b", UID_A, 8, 2)),
        Err(PatchError::BadId(2))
    );
    assert_eq!(p.sends.len(), 1);
    p.add_send(send(2, "b", UID_B, 8, 2)).unwrap();
}

#[test]
fn a_send_id_must_be_above_every_id_and_is_not_reused() {
    let mut p = with_inputs(2);
    p.add(sub(1, "a", &[])).unwrap();
    assert_eq!(
        p.add_send(send(1, "s", UID_A, 7, 1)),
        Err(PatchError::BadId(1))
    );
    p.add_send(send(2, "s", UID_A, 7, 1)).unwrap();
    assert_eq!(p.last_id, 2);
    p.remove_send(2).unwrap();
    assert_eq!(p.next_id(), 3);
    assert_eq!(p.remove_send(2), Err(PatchError::UnknownId(2)));
}

#[test]
fn a_group_is_picked_in_the_range_and_not_one_in_use() {
    let none = BTreeSet::new();
    let mut p = with_inputs(2);
    let g = p.pick_group(&none, &mut || 0);
    assert_eq!(g, Ipv4Addr::new(239, 69, 0, 1));
    p.add_send(SendStream {
        group: g,
        ..send(1, "a", UID_A, 7, 1)
    })
    .unwrap();
    assert_eq!(p.pick_group(&none, &mut || 0), Ipv4Addr::new(239, 69, 0, 2));
    let last = p.pick_group(&none, &mut || u32::MAX);
    let o = last.octets();
    assert_eq!((o[0], o[1]), (239, 69));
    assert!(!(o[2] == 0 && o[3] == 0) && o[3] != 255, "{last}");
    for r in [1u32, 12345, 65023, 65024, 65025, u32::MAX] {
        let g = p.pick_group(&none, &mut || r).octets();
        assert!(g[3] >= 1 && g[3] <= 254, "{g:?}");
    }
}

#[test]
fn a_group_seen_in_an_announcement_is_not_picked() {
    let mut p = with_inputs(2);
    p.add_send(send(1, "a", UID_A, 7, 1)).unwrap();
    let announced: BTreeSet<Ipv4Addr> = [2, 3, 4]
        .into_iter()
        .map(|n| Ipv4Addr::new(239, 69, 0, n))
        .collect();
    assert_eq!(
        p.pick_group(&announced, &mut || 0),
        Ipv4Addr::new(239, 69, 0, 5)
    );
    // Groups outside the range picked from change nothing.
    let elsewhere: BTreeSet<Ipv4Addr> = [Ipv4Addr::new(239, 1, 2, 3)].into();
    assert_eq!(
        p.pick_group(&elsewhere, &mut || 0),
        Ipv4Addr::new(239, 69, 0, 2)
    );
}

#[test]
fn validate_refuses_what_a_send_may_not_be() {
    let good = {
        let mut p = with_inputs(2);
        p.add_send(send(1, "a", UID_A, 7, 1)).unwrap();
        p.add_send(send(2, "b", UID_B, 8, 2)).unwrap();
        p
    };
    let mut p = good.clone();
    p.last_id = 0;
    assert_eq!(p.validate(), Ok(()));
    assert_eq!(p.last_id, 2);
    let breaks: [fn(&mut Patch); 14] = [
        |p| p.sends[1].id = 1,
        |p| p.sends[1].uid = UID_A.into(),
        |p| p.sends[1].session_id = 7,
        |p| p.sends[1].group = Ipv4Addr::new(239, 69, 0, 1),
        |p| p.sends[1].name = "a".into(),
        |p| p.sends[1].sources = vec![3],
        |p| p.sends[1].sources = vec![],
        |p| p.sends[1].sources = vec![1; 9],
        |p| p.sends[1].uid = "xyz".into(),
        |p| p.sends[1].session_id = 0,
        |p| p.sends[1].session_id = u64::from(u32::MAX) + 1,
        |p| p.sends[1].name = String::new(),
        |p| p.sends[1].id = 0,
        (|p| {
            p.add(sub(2, "x", &[])).unwrap_err();
            p.subscriptions.push(sub(2, "x", &[]));
        }),
    ];
    for (i, b) in breaks.iter().enumerate() {
        let mut p = good.clone();
        b(&mut p);
        assert!(p.validate().is_err(), "break {i}");
    }
    let mut p = with_inputs(2);
    for n in 1..=17u32 {
        let uid = format!("{n:032x}");
        p.sends
            .push(send(n, &format!("s{n}"), &uid, u64::from(n), n as u8));
    }
    assert!(p.validate().is_err());
}

#[test]
fn an_unsupported_format_is_kept() {
    let mut p = with_inputs(2);
    let mut s = send(1, "a", UID_A, 7, 1);
    s.format = Format {
        encoding: "L16".into(),
        sample_rate: 96_000,
        frames_per_packet: 12,
    };
    p.add_send(s.clone()).unwrap();
    assert_eq!(p.validate(), Ok(()));
    assert_eq!(p.send(1).unwrap().format, s.format);
}

#[test]
fn a_send_needs_a_group_or_a_unicast_address_and_a_port() {
    let mut p = with_inputs(2);
    let mut s = send(1, "a", UID_A, 7, 1);
    for none in [
        Ipv4Addr::UNSPECIFIED,
        Ipv4Addr::new(240, 0, 0, 1),
        Ipv4Addr::BROADCAST,
    ] {
        s.group = none;
        assert_eq!(p.add_send(s.clone()), Err(PatchError::BadGroup(none)));
    }
    // A unicast address: a controller session's send.
    let mut one = s.clone();
    one.group = Ipv4Addr::new(192, 0, 2, 1);
    assert!(one.is_unicast());
    assert_eq!(one.check(), Ok(()));
    s.group = Ipv4Addr::new(239, 69, 0, 1);
    s.port = 0;
    assert_eq!(p.add_send(s.clone()), Err(PatchError::BadPort));
    s.port = SEND_PORT;
    p.add_send(s).unwrap();
    let mut q = p.clone();
    q.sends[0].group = Ipv4Addr::UNSPECIFIED;
    assert!(q.validate().unwrap_err().contains("group"));
    let mut q = p.clone();
    q.sends[0].port = 0;
    assert!(q.validate().unwrap_err().contains("port"));
    assert_eq!(p.validate(), Ok(()));
}

#[test]
fn a_new_patch_has_not_decided_its_default_send_and_a_file_without_the_field_has() {
    assert!(!patch().default_send_decided);
    let mut p = patch();
    p.default_send_decided = true;
    let text = toml::to_string(&p).unwrap();
    assert!(text.contains("default_send_decided = true"), "{text}");
    let without: String = text
        .lines()
        .filter(|l| !l.starts_with("default_send_decided"))
        .map(|l| format!("{l}\n"))
        .collect();
    assert!(
        toml::from_str::<Patch>(&without)
            .unwrap()
            .default_send_decided
    );
}

// The one entry that reads a patch file's text (Store::load and the fuzz target use it).
// A table of hostile inputs: each must come back as a value, never a panic or a hang.
#[test]
fn hostile_text_is_refused_or_read_and_never_panics() {
    let big_sdp = "x".repeat(MAX_SDP + 1);
    let deep = format!("a = {}1{}", "[".repeat(100_000), "]".repeat(100_000));
    let nested_tables = format!("[{}]\nx = 1", vec!["a"; 20_000].join("."));
    let huge_outputs = format!(
        "version = 2\nname = \"n\"\noutputs = [{}]\n",
        vec!["\"o\""; 200_000].join(",")
    );
    let many_subs: String = (0..5000)
            .map(|i| {
                format!(
                    "[[subscription]]\nid = {}\nlabel = \"l\"\nname = \"n{}\"\nenabled = true\nlast_ptp = false\nredundant_set = 0\n",
                    i + 1,
                    i
                )
            })
            .collect();
    // (what, text, whether it is read). The top-level name, device and input_device have no limit.
    let cases: Vec<(&str, String, bool)> = vec![
            ("empty", String::new(), false),
            ("oversize name", format!("version = 2\nname = \"{}\"\noutputs = []\n", "n".repeat(10_000_000)), true),
            ("deep array", deep, false),
            ("tables", nested_tables, false),
            ("duplicate key", "version = 2\nversion = 2\nname = \"n\"\noutputs = []\n".into(), false),
            ("duplicate table", "version = 2\nname = \"n\"\noutputs = []\n[send.format]\nencoding = \"L24\"\n[send.format]\nencoding = \"L24\"\n".into(), false),
            ("huge array", huge_outputs, true),
            ("too many subscriptions", format!("version = 2\nname = \"n\"\noutputs = []\n{many_subs}"), false),
            ("oversize sdp", format!("version = 2\nname = \"n\"\noutputs = [\"o\"]\n[[subscription]]\nid = 1\nlabel = \"l\"\nname = \"s\"\nenabled = true\nlast_ptp = false\nredundant_set = 0\n[[subscription.path]]\nendpoint = 1\nsdp = \"{big_sdp}\"\n"), false),
            ("control character", "version = 2\nname = \"a\\u0000b\"\noutputs = []\n".into(), true),
            ("version out of range", "version = 99999999999\nname = \"n\"\noutputs = []\n".into(), false),
            ("negative id", "version = 2\nname = \"n\"\noutputs = []\nlast_id = -1\n".into(), false),
            ("wrong type", "version = \"2\"\nname = 5\noutputs = 1\n".into(), false),
            ("nul bytes as text", "\u{0}\u{0}\u{0}".into(), false),
            ("bom", "\u{feff}version = 2\nname = \"n\"\noutputs = []\n".into(), true),
        ];
    for (what, text, may_be_read) in cases {
        let r = Patch::parse_file(&text);
        assert_eq!(r.is_ok(), may_be_read, "{what}: {:?}", r.err());
    }
}

#[test]
fn a_newer_file_whose_fields_changed_type_is_newer_not_damaged() {
    let text = "version = 99\nname = [\"now a list\"]\noutputs = 5\n";
    assert_eq!(Patch::parse_file(text), Err(ReadError::Newer(99)));
}

#[test]
fn parse_file_reports_which_way_a_file_is_refused() {
    assert!(matches!(
        Patch::parse_file("not [toml"),
        Err(ReadError::Syntax(_))
    ));
    assert!(matches!(
        Patch::parse_file("version = 8\nname = \"n\"\noutputs = []\n"),
        Err(ReadError::Newer(8))
    ));
    assert!(matches!(
            Patch::parse_file("version = 2\nname = \"n\"\noutputs = []\nlast_id = 0\n[[subscription]]\nid = 1\nlabel = \"l\"\nname = \"s\"\nenabled = true\nlast_ptp = false\nredundant_set = 0\n[[subscription.map]]\noutput = 1\nchannel = 1\n"),
            Err(ReadError::Contradicts(_))
        ));
    let (p, was) = Patch::parse_file("version = 1\nname = \"n\"\noutputs = []\n").unwrap();
    assert_eq!((p.version, was), (PATCH_VERSION, Some(1)));
}

#[test]
fn a_clock_role_is_read_from_version_3_and_read_past_in_an_older_file() {
    let v3 = "version = 3\nname = \"n\"\noutputs = []\n";
    for (line, want) in [
        ("", ClockPin::Auto),
        ("clock_role = \"auto\"\n", ClockPin::Auto),
        ("clock_role = \"primary\"\n", ClockPin::Primary),
        ("clock_role = \"backup\"\n", ClockPin::Backup),
    ] {
        let (p, was) = Patch::parse_file(&format!("{v3}{line}")).unwrap();
        assert_eq!((p.clock_role, was), (want, None), "{line}");
    }
    // In version 3 a value that is not a role refuses the file: it is never dropped.
    for line in [
        "clock_role = \"tertiary\"\n",
        "clock_role = \"Primary\"\n",
        "clock_role = 1\n",
        "clock_role = { x = 1 }\n",
    ] {
        match Patch::parse_file(&format!("{v3}{line}")) {
            Err(ReadError::Contradicts(why)) => assert!(why.starts_with("clock_role"), "{why}"),
            other => panic!("{line}: {other:?}"),
        }
    }
    // Version 1 and 2 do not have the field: whatever it holds is read past, as version 2
    // reads past any field it does not know, and the engine is automatic.
    for version in [1, 2] {
        for line in [
            "clock_role = \"primary\"\n",
            "clock_role = \"tertiary\"\n",
            "clock_role = 3\n",
        ] {
            let text = format!("version = {version}\nname = \"n\"\noutputs = []\n{line}");
            let (p, was) = Patch::parse_file(&text).unwrap();
            assert_eq!(
                (p.clock_role, p.version, was),
                (ClockPin::Auto, 3, Some(version)),
                "{text}"
            );
        }
    }
    let mut p = patch();
    p.clock_role = ClockPin::Backup;
    let text = toml::to_string(&p).unwrap();
    assert!(text.contains("clock_role = \"backup\""), "{text}");
    assert_eq!(
        Patch::parse_file(&text).unwrap().0.clock_role,
        ClockPin::Backup
    );
    assert_eq!(
        [ClockPin::Auto, ClockPin::Primary, ClockPin::Backup].map(ClockPin::priority1),
        [None, Some(PRIMARY_PRIORITY1), Some(BACKUP_PRIORITY1)]
    );
    assert_eq!(ClockPin::from_priority1(250, 250), Some(ClockPin::Auto));
    assert_eq!(ClockPin::from_priority1(128, 250), None);
}

#[test]
fn a_card_is_read_from_version_4_read_past_in_an_older_file_and_checked() {
    let v4 = "version = 4\nname = \"n\"\noutputs = [\"a\", \"b\", \"c\"]\ninputs = [\"i\"]\n";
    let (p, was) = Patch::parse_file(&format!(
        "{v4}[card]\nkind = \"null\"\noutputs = 2\ninputs = 1\n"
    ))
    .unwrap();
    assert_eq!(was, None);
    assert_eq!(p.version, CARD_VERSION);
    assert_eq!(
        p.card,
        Some(Card {
            kind: CardKind::Null,
            outputs: 2,
            inputs: 1
        })
    );
    assert_eq!(p.active_outputs(), ["a", "b"]);
    assert_eq!(p.active_inputs(), ["i"]);
    assert_eq!(p.file_version(), CARD_VERSION);
    // Without a card: every name is a port, and it is written as version 3.
    let (p, _) = Patch::parse_file(v4).unwrap();
    assert_eq!((p.card, p.active_outputs().len()), (None, 3));
    assert_eq!(p.file_version(), PATCH_VERSION);
    // In version 4 a card that does not read, or holds more than it may, refuses the file.
    for bad in [
        "[card]\nkind = \"usb\"\noutputs = 2\ninputs = 1\n",
        "[card]\nkind = \"null\"\noutputs = 2\n",
        "card = 3\n",
        "[card]\nkind = \"null\"\noutputs = 4\ninputs = 1\n",
        "[card]\nkind = \"null\"\noutputs = 2\ninputs = 2\n",
    ] {
        assert!(
            matches!(
                Patch::parse_file(&format!("{v4}{bad}")),
                Err(ReadError::Contradicts(_))
            ),
            "{bad}"
        );
    }
    let many = format!(
            "version = 4\nname = \"n\"\noutputs = [{}]\n[card]\nkind = \"null\"\noutputs = 65\ninputs = 0\n",
            vec!["\"o\""; 65].join(", ")
        );
    assert!(matches!(
        Patch::parse_file(&many),
        Err(ReadError::Contradicts(_))
    ));
    // Versions 1 to 3 do not have the field: whatever it holds is read past.
    for version in [1, 2, 3] {
        for card in [
            "[card]\nkind = \"null\"\noutputs = 2\ninputs = 0\n",
            "card = 3\n",
        ] {
            let text =
                format!("version = {version}\nname = \"n\"\noutputs = [\"a\", \"b\"]\n{card}");
            let (p, _) = Patch::parse_file(&text).unwrap();
            assert_eq!(p.card, None, "{text}");
        }
    }
    // A version above 6 is refused as newer.
    assert!(matches!(
        Patch::parse_file("version = 8\nname = \"n\"\noutputs = []\n"),
        Err(ReadError::Newer(8))
    ));
}

#[test]
fn a_location_makes_the_file_version_5_and_clearing_it_goes_back() {
    let mut p = patch();
    assert_eq!(p.file_version(), PATCH_VERSION);
    p.location = "FOH Booth / Rack B".into();
    assert_eq!(p.file_version(), LOCATION_VERSION);
    p.card = Some(Card {
        kind: CardKind::Null,
        outputs: 1,
        inputs: 0,
    });
    assert_eq!(p.file_version(), LOCATION_VERSION);
    p.location.clear();
    assert_eq!(p.file_version(), CARD_VERSION);
    p.card = None;
    assert_eq!(p.file_version(), PATCH_VERSION);
    assert!(!toml::to_string_pretty(&p).unwrap().contains("location"));
    p.location = "Stage".into();
    assert!(toml::to_string_pretty(&p)
        .unwrap()
        .contains("location = \"Stage\""));
}

#[test]
fn a_version_5_file_reads_its_location_and_an_older_one_reads_past_it() {
    let head = "name = \"n\"\noutputs = [\"a\"]\nlocation = \"Stage\"\n";
    let (p, was) = Patch::parse_file(&format!("version = 5\n{head}")).unwrap();
    assert_eq!((p.location.as_str(), was), ("Stage", None));
    for v in [3, 4] {
        let (p, _) = Patch::parse_file(&format!("version = {v}\n{head}")).unwrap();
        assert_eq!(p.location, "", "version {v}");
    }
}

#[test]
fn a_version_5_location_the_rules_refuse_refuses_the_file() {
    let text = |l: &str| {
        format!(
            "version = 5\nname = \"n\"\noutputs = []\nlocation = {}\n",
            toml::Value::String(l.to_string())
        )
    };
    for bad in [
        "a\u{7}b".to_string(),
        "   ".to_string(),
        "\u{e9}".repeat(128),
    ] {
        match Patch::parse_file(&text(&bad)) {
            Err(ReadError::Contradicts(why)) => assert!(why.contains("location"), "{why}"),
            other => panic!("{bad:?}: {other:?}"),
        }
    }
    let (p, _) = Patch::parse_file(&text(&"\u{e9}".repeat(127))).unwrap();
    assert_eq!(p.location.len(), 254);
    assert_eq!(check_location(""), Ok(()));
    assert_eq!(
        check_location("a\u{7}b").unwrap_err().to_string(),
        "the location holds a control character (a newline, a tab, ...)"
    );
}

#[test]
fn a_version_8_file_is_refused() {
    assert!(matches!(
        Patch::parse_file("version = 8\nname = \"n\"\noutputs = []\n"),
        Err(ReadError::Newer(8))
    ));
}

/// What version 7 added, written into an older file, is read past, whatever it is; in a version 7
/// file it refuses the file when it is wrong, and says where.
#[test]
fn a_choice_is_read_past_below_version_7_and_checked_in_it() {
    let text = |version: u32, delay: &str, message: &str| {
        format!(
            "version = {version}\nname = \"n\"\noutputs = [\"1\"]\n{message}\n\
             [[subscription]]\nid = 1\nlabel = \"\"\nname = \"Desk\"\nenabled = true\nlast_ptp = false\n\
             redundant_set = 0\ndelay_us = {delay}\npath = [{{ endpoint = 1 }}]\n"
        )
    };
    let good = "[message]\nto = \"http://a\"\nlevel = \"warn\"";
    let (p, _) = Patch::parse_file(&text(7, "1000", good)).unwrap();
    assert_eq!(p.subscriptions[0].delay_us, Some(1_000));
    assert_eq!(p.message.unwrap().level, MessageLevel::Warn);
    Patch::parse_file(&text(7, "250000", "")).unwrap();
    let long = format!(
        "[message]\nto = \"http://{}\"\nlevel = \"warn\"",
        "a".repeat(MAX_MESSAGE_TO)
    );
    for (delay, message, says) in [
        ("0", "", "delay_us"),
        ("999", "", "delay_us"),
        ("250001", "", "delay_us"),
        ("-1", "", "delay_us"),
        ("4294968296", "", "delay_us"),
        ("1.5", "", "delay_us"),
        ("\"2 ms\"", "", "delay_us"),
        ("[2000]", "", "delay_us"),
        ("1000", "message = 5", "message"),
        ("1000", "[message]\nto = \"http://a\"", "message"),
        (
            "1000",
            "[message]\nto = \"http://a\"\nlevel = \"loud\"",
            "message",
        ),
        (
            "1000",
            "[message]\nto = \"http://a\"\nlevel = \"warn\"\ncc = 1",
            "message",
        ),
        (
            "1000",
            "[message]\nto = \"ftp://a\"\nlevel = \"warn\"",
            "message",
        ),
        (
            "1000",
            "[message]\nto = \"http:///x\"\nlevel = \"warn\"",
            "message",
        ),
        (
            "1000",
            "[message]\nto = \"http://a b\"\nlevel = \"warn\"",
            "message",
        ),
        (
            "1000",
            "[message]\nto = \"http://a\\n\"\nlevel = \"warn\"",
            "message",
        ),
        ("1000", long.as_str(), "message"),
    ] {
        match Patch::parse_file(&text(7, delay, message)) {
            Err(ReadError::Contradicts(why)) => assert!(why.contains(says), "{why}"),
            other => panic!("{delay} {message}: {other:?}"),
        }
        for version in [3, 5, 6] {
            let (p, _) = Patch::parse_file(&text(version, delay, message))
                .unwrap_or_else(|e| panic!("version {version}: {delay} {message}: {e:?}"));
            assert_eq!((p.subscriptions[0].delay_us, p.message), (None, None));
        }
    }
}

/// A send's channel with no input: only from version 7 on, and never all of them.
#[test]
fn a_sends_channel_without_an_input_is_read_only_from_version_7_on() {
    let text = |version: u32, sources: &str| {
        format!(
            "version = {version}\nname = \"n\"\noutputs = []\ninputs = [\"1\", \"2\"]\n[[send]]\nid = 1\n\
             uid = \"00112233445566778899aabbccddeeff\"\nsession_id = 7\nname = \"Desk\"\nenabled = true\n\
             group = \"239.69.1.2\"\nport = 5004\nsources = {sources}\n"
        )
    };
    let (p, _) = Patch::parse_file(&text(7, "[0, 2]")).unwrap();
    assert_eq!(p.sends[0].sources, [0, 2]);
    assert_eq!(p.file_version(), CHOICES_VERSION);
    // A controller's own pick may not have one yet.
    assert!(p.check_sources(&[0, 2]).is_err());
    for (version, sources) in [
        (6, "[0, 2]"),
        (3, "[2, 0]"),
        (7, "[0]"),
        (7, "[0, 0]"),
        (7, "[]"),
        (7, "[0, 3]"),
        (7, "[1, 0, 0, 0, 0, 0, 0, 0, 0]"),
    ] {
        let read = Patch::parse_file(&text(version, sources));
        assert!(
            matches!(read, Err(ReadError::Contradicts(_))),
            "{version} {sources}"
        );
    }
}

/// A patch with nothing but a message is written so that it reads: the table stands after the keys.
#[test]
fn a_message_in_an_empty_patch_is_read_again() {
    let mut p = Patch::new("n", None, vec![]);
    p.message = Some(Message {
        to: "https://example.com".into(),
        level: MessageLevel::Warn,
    });
    p.version = p.file_version();
    let text = toml::to_string_pretty(&p).unwrap();
    assert_eq!(Patch::parse_file(&text).unwrap().0, p, "{text}");
}

/// One that goes by its description alone has no announcement that would bring it back: its last
/// route off, by a take or by another stream on its output, leaves it there.
#[test]
fn a_subscription_by_its_description_stays_without_outputs() {
    let mut p = routed();
    p.subscriptions[0].follow = Some(Follow::Sdp);
    let id = p.subscriptions[0].id;
    for to in [None, Some(("New", 1))] {
        let e = p.with_routes(&[line(1, to), line(2, to)]).unwrap();
        assert!(e.removed.is_empty(), "{to:?}");
        assert!(e.patch.get(id).is_some_and(|s| s.map.is_empty()), "{to:?}");
    }
}

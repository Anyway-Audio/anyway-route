// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

use super::*;
use crate::health::AlertKind;
use crate::view::fixtures::mockup_system;
use anyway_control_face::wire::{AlertEntry, StateEntry};

/// The mockup's console with one alert.
fn with_alert(kind: u8, about: bool, text: &str) -> Vec<Device> {
    let (_, mut ds) = mockup_system();
    let i = ds
        .iter()
        .position(|d| !subscriptions_of(d).is_empty())
        .unwrap();
    let id = subscriptions_of(&ds[i])[0].id;
    ds[i].states = vec![StateEntry {
        endpoint: id,
        name: "Music".into(),
        ..StateEntry::default()
    }];
    for d in &mut ds {
        d.alerts.clear();
    }
    ds[i].alerts = vec![AlertEntry {
        seq: 1,
        kind,
        level: 2,
        endpoint: if about { id } else { 0 },
        text: text.into(),
        ..AlertEntry::default()
    }];
    ds
}

fn only(ds: &[Device]) -> AlertFacts {
    let mut all = alert_facts(ds);
    assert_eq!(all.len(), 1);
    all.remove(0)
}

#[test]
fn a_silent_stream_is_said_by_its_outputs_and_its_source() {
    let ds = with_alert(3, true, "silence: no packets");
    let f = only(&ds);
    assert_eq!(
        (f.title.as_str(), f.detail.as_str()),
        ("No audio received", "No packets.")
    );
    assert_eq!((f.source.as_str(), f.press), ("Source: Music", "Trace"));
    let d = ds.iter().find(|d| d.id == f.alert.engine_key).unwrap();
    let on = outputs(d, subscriptions_of(d)[0].id);
    assert!(!on.is_empty());
    assert_eq!(f.place, format!("{} · {on}", d.shown_name()));
}

#[test]
fn what_the_engine_says_more_stands_in_place_of_what_comes_of_it() {
    let said = |text: &str| {
        let f = only(&with_alert(1, false, text));
        (f.title, f.source, f.detail, f.press)
    };
    let of = |detail: &str| {
        let title = "PTP clock not locked".to_string();
        (title, String::new(), detail.to_string(), "Clock")
    };
    assert_eq!(
        said("the PTP clock is not locked"),
        of("Dropouts possible.")
    );
    assert_eq!(
        said("the PTP clock is not locked: no leader heard"),
        of("No leader heard.")
    );
    // Said in other words: all of it.
    assert_eq!(said("no clock at all"), of("No clock at all."));
}

#[test]
fn every_kind_has_a_label_and_one_of_a_later_engine_keeps_its_sentence() {
    for k in AlertKind::ALL {
        let (title, comes) = label(k.number()).unwrap_or_else(|| panic!("{k:?}"));
        assert!(!title.ends_with('.') && title.len() < 40, "{title}");
        assert!(comes.is_empty() || comes.ends_with('.'), "{comes}");
    }
    let f = only(&with_alert(250, false, "the moon is out"));
    assert_eq!(
        (f.title.as_str(), f.detail.as_str()),
        ("The moon is out.", "")
    );
}

/// The app reads the facts beside what it read before.
#[test]
fn the_facts_stand_beside_the_alert_in_one_object() {
    let f = only(&with_alert(3, true, "silence: no packets"));
    let v = serde_json::to_value(&f).unwrap();
    for key in [
        "title", "where", "source", "detail", "press", "text", "level", "opens", "since",
    ] {
        assert!(v.get(key).is_some(), "{key}: {v}");
    }
}

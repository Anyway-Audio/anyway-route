// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

use super::*;
use crate::view::listen::{columns, ListenPatch};
use crate::view::matrix::{matrix, ListenOptions, MatrixOptions};
use crate::view::sample::{engine, mockup_devices, named_ports, send_state, sending};
use crate::view::streams::rows as streams;
use crate::view::Device;

fn drawn(devices: &[Device], listen: Option<ListenOptions>) -> Matrix {
    let o = MatrixOptions {
        by_location: true,
        split_kind: true,
        home: None,
        listen,
    };
    matrix(devices, &o)
}

/// Each row in a line: "Console / 1–2 Music", the stream's name between where a device has several.
fn told(p: &ListenPage) -> Vec<String> {
    let mut out = Vec::new();
    for d in &p.devices {
        for g in &d.groups {
            for r in &g.rows {
                let of = [&d.name, &g.name].map(String::as_str);
                let of: Vec<&str> = of.into_iter().filter(|s| !s.is_empty()).collect();
                out.push(format!("{} / {} {}", of.join(" / "), r.channels, r.name));
            }
        }
    }
    out
}

fn sender(name: &str, inputs: &[&str]) -> Device {
    let d = named_ports("d", "Desk", inputs, &[]);
    sending(d, name, inputs.len() as u16, "239.0.0.9:5004")
}

fn names(name: &str, inputs: &[&str]) -> Vec<String> {
    told(&listen_page(&drawn(&[sender(name, inputs)], None)))
}

#[test]
fn a_row_is_a_channel_or_a_pair_that_its_names_make() {
    let of = |inputs: &[&str]| -> Vec<String> {
        let all = names("Mix", inputs);
        let cut = |s: String| s.strip_prefix("Desk / ").unwrap().to_string();
        all.into_iter().map(cut).collect()
    };
    assert_eq!(
        of(&["Vocal", "Keys L", "Keys R", "Bass"]),
        ["1 Vocal", "2–3 Keys", "4 Bass"]
    );
    assert_eq!(of(&["Drums (left)", "Drums (Right)"]), ["1–2 Drums"]);
    assert_eq!(of(&["OH-L", "OH-R", "L", "R"]), ["1–2 OH", "3–4 Mix"]);
    assert_eq!(of(&["Vox (A) L", "Vox (A) R"]), ["1–2 Vox (A)"]);
    // A pair is left and right in this order, side by side, of one name.
    assert_eq!(of(&["Keys R", "Keys L"]), ["1 Keys R", "2 Keys L"]);
    assert_eq!(of(&["Keys L", "Pad R"]), ["1 Keys L", "2 Pad R"]);
    assert_eq!(of(&["Vocal", "Barrel"]), ["1 Vocal", "2 Barrel"]);
    // Two channels that nobody named are the stream's; more are not taken for pairs.
    assert_eq!(of(&["In 1", "In 2"]), ["1–2 Mix"]);
    assert_eq!(of(&["", ""]), ["1–2 Mix"]);
    assert_eq!(of(&["", "", ""]), ["1 In 1", "2 In 2", "3 In 3"]);
    assert_eq!(of(&["Vocal 1", "Vocal 2"]), ["1 Vocal 1", "2 Vocal 2"]);
    assert_eq!(of(&[""]), ["1 In 1"]);
    // Names of other scripts are cut at whole letters.
    assert_eq!(of(&["舞台左", "舞台右"]), ["1 舞台左", "2 舞台右"]);
    assert_eq!(of(&["Ж L", "Ж R"]), ["1–2 Ж"]);
}

#[test]
fn a_press_plays_a_channel_in_both_ears_and_a_pair_in_one_each() {
    let d = sender("Mix", &["Vocal", "Keys L", "Keys R"]);
    let page = listen_page(&drawn(&[d], None));
    let rows = &page.devices[0].groups[0].rows;
    let of = |n| ListenSource {
        stream: stream_key("Mix", "239.0.0.9:5004"),
        channel: n,
    };
    let ears = |r: &ListenRow| (r.left.clone(), r.right.clone(), r.levels.len());
    assert_eq!(ears(&rows[0]), (of(1), of(1), 1));
    assert_eq!(ears(&rows[1]), (of(2), of(3), 2));
    assert!(rows.iter().all(|r| r.playing.is_none()) && page.now.is_none());
}

/// What plays is told at its row and below; a mix made in the matrix below alone, each ear by itself.
#[test]
fn what_plays_is_told() {
    let (devices, mut listen) = mockup_devices();
    let page = listen_page(&drawn(&devices, Some(listen.clone())));
    let all = |p: &ListenPage| -> Vec<ListenRow> {
        let groups = p.devices.iter().flat_map(|d| d.groups.clone());
        groups.flat_map(|g| g.rows).collect()
    };
    assert!(all(&page).iter().all(|r| r.playing.is_none()));
    let now = page.now.unwrap();
    assert_eq!(now.what[0], "Left: Stagebox A · Vox");
    assert!(now.what[1].starts_with("Right: Console · "), "{now:?}");
    assert_eq!(now.status.kind, StatusKind::Playing);

    // Keys, both ears.
    let page = listen_page(&drawn(&devices, None));
    let keys = all(&page).into_iter().find(|r| r.name == "Keys").unwrap();
    let patch = ListenPatch {
        left: Some(keys.left.clone()),
        right: Some(keys.right.clone()),
    };
    listen.columns = columns(&patch, &streams(&devices, &Default::default()));
    let silent = Status {
        kind: StatusKind::NoSound,
        words: "No packets".into(),
        reason: String::new(),
        heard_ms: None,
    };
    listen.right = Some(silent.clone());
    let page = listen_page(&drawn(&devices, Some(listen.clone())));
    let on: Vec<ListenRow> = all(&page)
        .into_iter()
        .filter(|r| r.playing.is_some())
        .collect();
    assert_eq!(on.len(), 1);
    assert_eq!(
        (&on[0].key, &on[0].playing),
        (&keys.key, &Some(silent.clone()))
    );
    let now = page.now.unwrap();
    assert_eq!(now.what, ["Stagebox A · Keys 6–7"]);
    assert_eq!(now.status, silent, "the worse ear's");
}

#[test]
fn only_what_is_sent_now_is_a_row() {
    let mut d = sender("Mix", &["Vocal"]);
    assert_eq!(told(&listen_page(&drawn(&[d.clone()], None))).len(), 1);
    d.send_states = vec![send_state(1, 0, "Mix", "239.0.0.9:5004")];
    let idle = engine("e", "Idle");
    let page = listen_page(&drawn(&[d, idle], None));
    assert_eq!(page, ListenPage::default());
}

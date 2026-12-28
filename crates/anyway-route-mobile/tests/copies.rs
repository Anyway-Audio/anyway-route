// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

//! The records of anyway-route-app are declared again in this crate for UniFFI. The compiler
//! holds their fields to the originals, but not their documentation, which is what an app's
//! author reads in Swift: that is held here, by the source.

const APP: &[&str] = &[
    include_str!("../../anyway-route-app/src/api.rs"),
    include_str!("../../anyway-route-app/src/levels.rs"),
    include_str!("../../anyway-route-app/src/phone.rs"),
    include_str!("../../anyway-route-app/src/pairing.rs"),
    include_str!("../../anyway-route-app/src/listen_life.rs"),
];

const HERE: &[&str] = &[
    include_str!("../src/api.rs"),
    include_str!("../src/lib.rs"),
    include_str!("../src/pairing.rs"),
    include_str!("../src/listen_life.rs"),
];

/// The item whose first line is `lines[at]`, with the documentation above it, less attributes,
/// and links written as plain names (a link's path differs from crate to crate).
fn item(lines: &[&str], at: usize) -> Vec<String> {
    let above = |l: &&&str| l.starts_with("///") || l.starts_with("#[");
    let first = at - lines[..at].iter().rev().take_while(above).count();
    let end = at + lines[at..].iter().position(|l| *l == "}").unwrap();
    let kept = lines[first..=end].iter();
    kept.filter(|l| !l.trim_start().starts_with("#["))
        .map(|l| {
            l.replace("[`", "`")
                .replace("`]", "`")
                .replace("crate::", "")
        })
        .collect()
}

#[test]
fn what_a_record_says_of_itself_is_the_same_in_both_crates() {
    let mut compared = Vec::new();
    for here in HERE {
        let here: Vec<&str> = here.lines().collect();
        for (at, line) in here.iter().enumerate() {
            let is_item = line.starts_with("pub struct ") || line.starts_with("pub enum ");
            let remote = here[..at]
                .last()
                .is_some_and(|l| l.starts_with("#[uniffi::remote("));
            if !is_item || !remote {
                continue;
            }
            // One of anyway-route-core's own is not looked for: the app's crate has none.
            let original = APP.iter().find_map(|app| {
                let app: Vec<&str> = app.lines().collect();
                let there = app.iter().position(|l| l == line)?;
                Some(item(&app, there))
            });
            if let Some(original) = original {
                assert_eq!(item(&here, at), original, "{line}");
                compared.push(*line);
            }
        }
    }
    assert_eq!(compared.len(), 18, "{compared:#?}");
}

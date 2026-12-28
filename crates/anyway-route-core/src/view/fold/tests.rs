// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

use super::*;
use crate::view::fixtures::*;
use crate::view::matrix::{matrix, MatrixOptions};
#[cfg(feature = "phone")]
use crate::view::{matrix::LISTEN_DEVICE, sample::mockup_devices};

fn kinds(rows: &[DrawnRow]) -> Vec<&'static str> {
    rows.iter()
        .map(|r| match r {
            DrawnRow::Device { .. } => "device",
            DrawnRow::Group { .. } => "group",
            DrawnRow::Channel { .. } => "channel",
            DrawnRow::Location { .. } => "location",
        })
        .collect()
}

#[test]
fn unfolded_rows_are_device_group_channel_as_the_page_draws_them() {
    let m = matrix(&two_engines_one_route(), &MatrixOptions::default());
    assert_eq!(
        kinds(&drawn_rows(&m, &BTreeSet::new())),
        ["device", "group", "channel", "channel", "device", "group", "channel", "channel"]
    );
}

#[test]
fn a_folded_device_is_one_row_standing_for_all_its_channels() {
    let m = matrix(&two_engines_one_route(), &MatrixOptions::default());
    let folds = BTreeSet::from(["r:s".to_string()]);
    let rows = drawn_rows(&m, &folds);
    let at = rows
        .iter()
        .position(|r| matches!(r, DrawnRow::Device { device, .. } if device == "s"))
        .unwrap();
    let DrawnRow::Device { fold: Some(f), .. } = &rows[at] else {
        panic!("{rows:?}")
    };
    assert_eq!(f.len(), 2);
    assert!(rows
        .get(at + 1)
        .is_none_or(|r| matches!(r, DrawnRow::Device { .. })));
}

#[test]
fn a_folded_stream_is_one_row_and_a_device_with_a_note_has_none_under_it() {
    let ds = vec![
        engine("e", "Empty"),
        sender("s", "Stagebox A", "239.0.0.1:5004"),
    ];
    let m = matrix(&ds, &MatrixOptions::default());
    let group = format!(
        "r:s\u{1}{}",
        crate::view::matrix::group_key("Stagebox A", "239.0.0.1:5004")
    );
    let rows = drawn_rows(&m, &BTreeSet::from([group.clone()]));
    assert_eq!(kinds(&rows), ["device", "device", "group"]);
    let DrawnRow::Device { note, fold, .. } = &rows[0] else {
        panic!()
    };
    assert_eq!((note.as_str(), fold), ("no sends", &None));
    let DrawnRow::Group {
        key, fold: Some(f), ..
    } = &rows[2]
    else {
        panic!()
    };
    assert_eq!((key, f.len()), (&group, 2));
}

#[test]
fn columns_are_each_output_a_folded_engine_one_and_an_engine_with_none_empty() {
    let mut ds = two_engines_one_route();
    ds.push(with_ports(engine("z", "Zone"), vec![]));
    let m = matrix(&ds, &MatrixOptions::default());
    let cols = drawn_columns(&m, &BTreeSet::from(["c:c".to_string()]));
    let keys: Vec<_> = cols
        .iter()
        .map(|c| match c {
            DrawnColumn::Channel { key, .. } => key.clone(),
            DrawnColumn::Folded { key, fold, .. } => format!("{key}={}", fold.len()),
            DrawnColumn::Empty { key, .. } => key.clone(),
            DrawnColumn::Location { key, .. } => key.clone(),
            DrawnColumn::More { key, .. } => key.clone(),
        })
        .collect();
    assert_eq!(keys, ["c:c=2", "o\u{1}s\u{1}1", "o\u{1}s\u{1}2", "e:z"]);
}

#[test]
fn a_summary_says_on_and_red_when_a_route_inside_is_a_problem() {
    let m = matrix(&one_route_without_sound(), &MatrixOptions::default());
    let rows: Vec<String> = m.routes.keys().cloned().collect();
    let cols: Vec<String> = m.routes.values().flat_map(|c| c.keys().cloned()).collect();
    assert_eq!(
        summary(&m, &rows, &cols),
        Summary {
            on: true,
            problem: true
        }
    );
    assert_eq!(
        summary(&m, &rows, &[]),
        Summary {
            on: false,
            problem: false
        }
    );
    let fine = matrix(&two_engines_one_route(), &MatrixOptions::default());
    let rows: Vec<String> = fine.routes.keys().cloned().collect();
    let cols: Vec<String> = fine
        .routes
        .values()
        .flat_map(|c| c.keys().cloned())
        .collect();
    assert_eq!(
        summary(&fine, &rows, &cols),
        Summary {
            on: true,
            problem: false
        }
    );
}

#[test]
fn location_headers_only_when_grouped_by_location_and_folded_columns_by_location() {
    let ds = located_console_and_stagebox();
    let flat = matrix(&ds, &MatrixOptions::default());
    assert!(!drawn_rows(&flat, &BTreeSet::new())
        .iter()
        .any(|r| matches!(r, DrawnRow::Location { .. })));
    assert!(!drawn_columns(&flat, &BTreeSet::new())
        .iter()
        .any(|c| matches!(c, DrawnColumn::Location { .. })));
    let m = matrix(
        &ds,
        &MatrixOptions {
            by_location: true,
            ..Default::default()
        },
    );
    let rows = drawn_rows(&m, &BTreeSet::new());
    assert_eq!(kinds(&rows)[..2], ["location", "device"]);
    let folds = BTreeSet::from(["c:l:FOH Booth".to_string()]);
    let cols = drawn_columns(&m, &folds);
    assert!(cols
        .iter()
        .any(|c| matches!(c, DrawnColumn::Location { name, .. } if name == "FOH Booth")));
    // A folded location row stands for every channel under it.
    let rows = drawn_rows(&m, &BTreeSet::from(["r:l:Stage".to_string()]));
    let stage = rows
        .iter()
        .find_map(|r| match r {
            DrawnRow::Location { name, fold, .. } if name == "Stage" => Some(fold.clone()),
            _ => None,
        })
        .unwrap();
    assert_eq!(stage.map(|f| f.len()), Some(2));
}

#[test]
fn focus_keeps_a_device_and_what_it_is_connected_to_one_step_away() {
    let m = matrix(&chain(), &MatrixOptions::default());
    let f = focus(&m, "c");
    let rows: Vec<_> = f.sends[0].devices.iter().map(|d| d.name.as_str()).collect();
    let cols: Vec<_> = f.receives[0]
        .devices
        .iter()
        .map(|d| d.name.as_str())
        .collect();
    assert_eq!(rows, ["Console", "Stagebox A"]);
    assert_eq!(cols, ["Console", "House amp"]);
    // Routes only between what is left: Stagebox A → Console and Console → House amp.
    assert_eq!(f.routes.values().map(|c| c.len()).sum::<usize>(), 4);
    assert!(focus(&m, "nobody").sends.is_empty());
}

#[cfg(feature = "phone")]
#[test]
fn the_listen_columns_take_no_fold() {
    let (ds, listen) = mockup_devices();
    let m = matrix(
        &ds,
        &MatrixOptions {
            by_location: true,
            listen: Some(listen),
            ..Default::default()
        },
    );
    let folds = BTreeSet::from(["c:l:\u{2}listen".to_string(), format!("c:{LISTEN_DEVICE}")]);
    let cols = drawn_columns(&m, &folds);
    assert!(cols[..2]
        .iter()
        .all(|c| matches!(c, DrawnColumn::Channel { device, .. } if device == LISTEN_DEVICE)));
}

#[test]
fn the_matrix_lists_each_device_once_in_the_order_it_draws_them() {
    let m = matrix(&two_engines_one_route(), &MatrixOptions::default());
    let list = devices(&m);
    let keys: Vec<&str> = list.iter().map(|d| d.key.as_str()).collect();
    let mut once = keys.clone();
    once.sort_unstable();
    once.dedup();
    assert_eq!(once.len(), keys.len());
    assert!(!keys.contains(&NOT_SEEN_DEVICE));
    // The Send rows' devices come first, in row order.
    let rows: Vec<String> = drawn_rows(&m, &BTreeSet::new())
        .iter()
        .filter_map(|r| match r {
            DrawnRow::Device { device, .. } => Some(device.clone()),
            _ => None,
        })
        .filter(|d| d != NOT_SEEN_DEVICE)
        .collect();
    assert_eq!(
        &keys[..rows.len()],
        rows.iter().map(String::as_str).collect::<Vec<_>>()
    );
}

#[test]
fn the_summaries_of_a_draw_are_each_cells_own() {
    let (m, _) = mockup_system();
    // The rows and columns by device and by channel, and one standing for nothing: a channel
    // may stand under two of them.
    let mut rows: Vec<Vec<String>> = Vec::new();
    for d in m.sends.iter().flat_map(|l| &l.devices) {
        rows.push(send_channels(d).collect());
        rows.extend(send_channels(d).map(|k| vec![k]));
    }
    rows.push(Vec::new());
    let mut cols: Vec<Vec<String>> = Vec::new();
    for d in m.receives.iter().flat_map(|l| &l.devices) {
        cols.push(receive_channels(d).collect());
        cols.extend(receive_channels(d).map(|k| vec![k]));
    }
    cols.push(Vec::new());
    let all = summaries(&m, &rows, &cols);
    let mut problems = 0;
    for (i, r) in rows.iter().enumerate() {
        for (j, c) in cols.iter().enumerate() {
            let said: Vec<bool> = all
                .iter()
                .filter(|x| (x.0, x.1) == (i, j))
                .map(|x| x.2)
                .collect();
            let one = summary(&m, r, c);
            assert_eq!(
                said,
                if one.on { vec![one.problem] } else { vec![] },
                "{r:?} {c:?}"
            );
            problems += usize::from(one.problem);
        }
    }
    assert!(problems > 0 && all.len() > problems);
}

/// "From here" and Focus list the matrix's devices: not "Not seen", nor the phone's own ears.
#[cfg(feature = "phone")]
#[test]
fn the_devices_listed_are_neither_not_seen_nor_this_phone() {
    use crate::view::StreamRow;
    let (ds, mut listen) = mockup_devices();
    listen.heard = vec![StreamRow {
        id: "239.1.2.3:5004|Lobby feed".into(),
        name: "Lobby feed".into(),
        display_name: "Lobby feed".into(),
        origin: String::new(),
        format: String::new(),
        channels: 2,
        stale: false,
        off: false,
    }];
    let m = matrix(
        &ds,
        &MatrixOptions {
            by_location: true,
            split_kind: true,
            home: None,
            listen: Some(listen),
        },
    );
    // The matrix has both.
    assert!(m
        .sends
        .iter()
        .flat_map(|l| &l.devices)
        .any(|d| d.key == NOT_SEEN_DEVICE));
    assert!(m
        .receives
        .iter()
        .flat_map(|l| &l.devices)
        .any(|d| d.key == LISTEN_DEVICE));
    let mut keys: Vec<String> = devices(&m).into_iter().map(|d| d.key).collect();
    keys.sort();
    assert_eq!(keys, ["amp", "c", "l", "lobby", "s"]);
}

/// The others stay behind one narrow column until it is pressed; then they follow it, so that
/// nothing left of it moves. Its cell stands for what is routed inside.
#[test]
fn the_other_outputs_are_behind_a_fold() {
    let ds = [
        with_outputs("b", 2),
        sender("s", "Stagebox A", "239.0.0.1:5004"),
    ];
    let o = MatrixOptions {
        home: Some("b".into()),
        ..MatrixOptions::default()
    };
    let m = matrix(&ds, &o);
    let columns = |folds: &[String]| -> Vec<String> {
        let all = drawn_columns(&m, &folds.iter().cloned().collect());
        let of = |c: &DrawnColumn| match c {
            DrawnColumn::Channel { key, device, .. } if device == "b" => {
                Some(key.rsplit('\u{1}').next().unwrap().to_string())
            }
            DrawnColumn::More {
                count, open, fold, ..
            } => Some(format!("{count} {open} {}", fold.len())),
            _ => None,
        };
        all.iter().filter_map(of).collect()
    };
    let stand = ["257", "258", "1", "2"];
    if cfg!(feature = "phone") {
        // On the phone the device that something is routed to stands beside the fold, not in it.
        let shut = [&stand[..], &["513", "514", "1 false 2"]].concat();
        assert_eq!(columns(&[]), shut);
        let open = [&stand[..], &["513", "514", "1 true 0", "769", "770"]].concat();
        assert_eq!(columns(&[more_key("b")]), open);
        return;
    }
    assert_eq!(columns(&[]), [&stand[..], &["2 false 4"]].concat());
    let open = [&stand[..], &["2 true 0", "513", "514", "769", "770"]].concat();
    assert_eq!(columns(&[more_key("b")]), open);
    // Red: what is routed inside is not heard.
    let inside = drawn_columns(&m, &BTreeSet::new());
    let inside = inside.into_iter().find_map(|c| match c {
        DrawnColumn::More { fold, .. } => Some(fold),
        _ => None,
    });
    let rows: Vec<String> = m.routes.keys().cloned().collect();
    let sum = summary(&m, &rows, &inside.unwrap());
    assert_eq!((sum.on, sum.problem), (true, true));
    // A device with its card alone has no such column.
    let one = matrix(&two_engines_one_route(), &MatrixOptions::default());
    let all = drawn_columns(&one, &BTreeSet::new());
    assert!(!all.iter().any(|c| matches!(c, DrawnColumn::More { .. })));
}

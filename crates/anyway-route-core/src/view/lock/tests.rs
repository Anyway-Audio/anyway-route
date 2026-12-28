// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

use super::*;
use crate::view::fixtures::*;
use crate::view::matrix::{col_key, row_key};
#[cfg(feature = "phone")]
use crate::view::{
    matrix::{matrix, MatrixOptions, LISTEN_DEVICE},
    sample::mockup_devices,
    stream_key, Ear, StreamRow,
};

#[test]
fn direct_a_crossing_patches_locked_it_opens_its_trace() {
    let (m, ds) = stagebox_unrouted();
    let cell = Target::Cell {
        row: row_of(&m, "Stagebox A", 1),
        col: col_key("c", 1),
    };
    assert!(matches!(
        tap(&m, &ds, Mode::Direct, &cell),
        Tap::Plan { device, plan: Ok(calls), .. } if device == "c" && !calls.is_empty()
    ));
    assert!(matches!(
        tap(&m, &ds, Mode::Locked, &cell),
        Tap::Open {
            open: Open::Trace {
                from: TraceFrom::Send { channel: 1, .. }
            }
        }
    ));
}

#[test]
fn direct_a_crossing_on_turns_it_off() {
    let (m, ds) = stagebox_to_console_and_amp();
    let cell = Target::Cell {
        row: row_of(&m, "Stagebox A", 1),
        col: col_key("c", 3),
    };
    let Tap::Plan {
        plan: Ok(calls), ..
    } = tap(&m, &ds, Mode::Direct, &cell)
    else {
        panic!()
    };
    assert!(
        matches!(calls[..], [crate::view::Call::Delete { id: 5 }]),
        "{calls:?}"
    );
}

#[test]
fn a_crossing_on_traces_from_its_receive_when_locked() {
    let (m, ds) = stagebox_to_console_and_amp();
    let cell = Target::Cell {
        row: row_of(&m, "Stagebox A", 1),
        col: col_key("c", 3),
    };
    assert!(matches!(
        tap(&m, &ds, Mode::Locked, &cell),
        Tap::Open {
            open: Open::Trace {
                from: TraceFrom::Receive { output: 3, .. }
            }
        }
    ));
}

#[test]
fn a_device_name_opens_its_page_editable_but_when_locked() {
    let (m, ds) = stagebox_unrouted();
    let t = Target::DeviceName { device: "c".into() };
    assert!(matches!(
        tap(&m, &ds, Mode::Locked, &t),
        Tap::Open {
            open: Open::Device {
                editable: false,
                ..
            }
        }
    ));
    assert!(matches!(
        tap(&m, &ds, Mode::Direct, &t),
        Tap::Open {
            open: Open::Device { editable: true, .. }
        }
    ));
    // A device that is no engine is never edited here.
    let ds = vec![aes70("x", "Amp")];
    let m = crate::view::matrix::matrix(&ds, &Default::default());
    let t = Target::DeviceName { device: "x".into() };
    assert!(matches!(
        tap(&m, &ds, Mode::Direct, &t),
        Tap::Open {
            open: Open::Device {
                editable: false,
                ..
            }
        }
    ));
}

#[test]
fn a_value_opens_what_it_comes_from_in_either_mode() {
    let (m, ds) = stagebox_to_console_and_amp();
    for mode in [Mode::Locked, Mode::Edit, Mode::Direct] {
        let clock = Target::Value {
            of: ValueOf::Clock { device: "c".into() },
        };
        assert!(matches!(
            tap(&m, &ds, mode, &clock),
            Tap::Open {
                open: Open::Clock { .. }
            }
        ));
        let alert = Target::Value {
            of: ValueOf::Alert {
                device: "c".into(),
                id: "c#5#0".into(),
                subscription: Some(sub_id(&ds)),
                send: None,
            },
        };
        assert!(matches!(
            tap(&m, &ds, mode, &alert),
            Tap::Open {
                open: Open::Trace {
                    from: TraceFrom::Receive { output: 3, .. }
                }
            }
        ));
        let send = Target::Value {
            of: ValueOf::Alert {
                device: "s".into(),
                id: "s#9#0".into(),
                subscription: None,
                send: Some(1),
            },
        };
        assert!(matches!(
            tap(&m, &ds, mode, &send),
            Tap::Open {
                open: Open::Trace {
                    from: TraceFrom::Send { channel: 1, .. }
                }
            }
        ));
        let other = Target::Value {
            of: ValueOf::Alert {
                device: "c".into(),
                id: "c#1#0".into(),
                subscription: None,
                send: None,
            },
        };
        assert!(matches!(
            tap(&m, &ds, mode, &other),
            Tap::Open {
                open: Open::Alert { .. }
            }
        ));
        let route = Target::Value {
            of: ValueOf::Route {
                row: row_of(&m, "Stagebox A", 1),
                col: col_key("c", 3),
            },
        };
        assert!(matches!(
            tap(&m, &ds, mode, &route),
            Tap::Open {
                open: Open::Trace {
                    from: TraceFrom::Receive { output: 3, .. }
                }
            }
        ));
        let receive = Target::Value {
            of: ValueOf::Receive {
                device: "h".into(),
                output: 1,
            },
        };
        assert!(matches!(
            tap(&m, &ds, mode, &receive),
            Tap::Open {
                open: Open::Trace {
                    from: TraceFrom::Receive { output: 1, .. }
                }
            }
        ));
    }
}

#[test]
fn an_alert_on_a_subscription_on_no_output_opens_the_alert() {
    let (_, mut ds) = stagebox_to_console_and_amp();
    ds[1].endpoints.as_mut().unwrap()[0].channel_map.0.clear();
    let m = crate::view::matrix::matrix(&ds, &Default::default());
    let alert = Target::Value {
        of: ValueOf::Alert {
            device: "c".into(),
            id: "c#5#0".into(),
            subscription: Some(5),
            send: None,
        },
    };
    assert!(matches!(
        tap(&m, &ds, Mode::Locked, &alert),
        Tap::Open {
            open: Open::Alert { .. }
        }
    ));
}

#[test]
fn fields_can_be_changed_but_when_locked() {
    assert!(!Mode::Locked.editable());
    assert!(Mode::Edit.editable() && Mode::Direct.editable());
    assert_eq!(serde_json::to_string(&Mode::Locked).unwrap(), "\"locked\"");
}

#[test]
fn a_crossing_no_one_has_does_nothing() {
    let (m, ds) = stagebox_unrouted();
    let t = Target::Cell {
        row: "s\u{1}nope".into(),
        col: col_key("c", 1),
    };
    assert!(
        matches!(tap(&m, &ds, Mode::Direct, &t), Tap::Nothing { why } if why == "no such crossing")
    );
    let t = Target::Cell {
        row: row_of(&m, "Stagebox A", 1),
        col: col_key("c", 9),
    };
    assert!(matches!(
        tap(&m, &ds, Mode::Locked, &t),
        Tap::Nothing { .. }
    ));
}

#[test]
fn a_crossing_says_its_names_and_what_letting_go_does() {
    let (m, ds) = mockup_system();
    let row = row_key("Stage 1-8", &dest_of(&ds, "s"), 8);
    let c = crossing(&m, &ds, Mode::Locked, &row, &col_key("l", 4)).expect("crossing");
    let from = format!(
        "{} · {} · 8 {}",
        iso("Stagebox A"),
        iso("Stage 1-8"),
        iso("Vox")
    );
    assert_eq!(c.from, from);
    assert_eq!(c.to, format!("→ {} {}", iso("Laptop"), iso("Rec 4")));
    // Locked on a route: its state first, as the mockup's callout.
    assert_eq!(c.then, "playing · let go to trace");
    assert_eq!(
        crossing(&m, &ds, Mode::Direct, &row, &col_key("l", 4))
            .unwrap()
            .then,
        "let go to disconnect"
    );
    assert_eq!(
        crossing(&m, &ds, Mode::Direct, &row, &col_key("c", 8))
            .unwrap()
            .then,
        "let go to connect"
    );
    assert!(crossing(&m, &ds, Mode::Locked, "nope", "nope").is_none());
}

/// With right-to-left names at both ends, "A 1 → B 2" could be drawn with the sender and the
/// receiver swapped: each name in the words drawn is isolated. What VoiceOver says is in order,
/// and left as it is.
#[cfg(feature = "phone")]
#[test]
fn each_name_in_a_crossings_words_is_isolated() {
    let (m, ds) = right_to_left_route();
    let row = row_key("שידור", &dest_of(&ds, "tx"), 1);
    let c = crossing(&m, &ds, Mode::Locked, &row, &col_key("rx", 1)).expect("crossing");
    assert_eq!(
        c.short,
        format!("{} 1 → {} {}", iso("שידור"), iso("מגבר"), iso("ראשי"))
    );
    assert_eq!(c.to, format!("→ {} {}", iso("מגבר"), iso("ראשי")));
    let from = format!("{} · {} · 1", iso("מקור"), iso("שידור"));
    assert!(c.from.starts_with(&from), "{:?}", c.from);
    assert!(
        c.label.starts_with("שידור 1 → מגבר ראשי: on"),
        "{:?}",
        c.label
    );
}

/// A port name with a bidi control that would close its isolate early, or turn the line
/// round, cannot: the crossing's words still read send first.
#[cfg(feature = "phone")]
#[test]
fn a_port_name_cannot_break_out_of_a_crossings_isolates() {
    let (m, ds) = hostile_port_route();
    let row = row_key("שידור", &dest_of(&ds, "tx"), 1);
    let c = crossing(&m, &ds, Mode::Locked, &row, &col_key("rx", 1)).expect("crossing");
    // The short words name the channel by its input, "קלט".
    let at = |w: &str| c.short.find(w).unwrap();
    assert!(isolates_hold(&c.short) && at("קלט") < at("ראשי"), "{c:?}");
    assert!(isolates_hold(&c.from), "{:?}", c.from);
    assert!(isolates_hold(&c.to), "{:?}", c.to);
}

#[test]
fn a_crossings_words_are_v2s_verbatim() {
    let (m, ds) = mockup_system();
    let row = row_key("Laptop play", &dest_of(&ds, "l"), 1);
    let on = crossing(&m, &ds, Mode::Locked, &row, &col_key("amp", 3)).unwrap();
    let short = format!("{} → {} {}", iso("Play L"), iso("Amp rack"), iso("Fill L"));
    assert_eq!(on.short, short);
    assert_eq!(on.label, "Laptop play 1 → Amp rack Fill L: on, playing");
    assert_eq!(on.state, "Playing");
    let off = crossing(&m, &ds, Mode::Locked, &row, &col_key("amp", 1)).unwrap();
    assert_eq!(off.label, "Laptop play 1 → Amp rack Main L: off");
    assert_eq!(off.state, "Off");
}

#[test]
fn a_crossing_that_cannot_be_patched_says_why() {
    let (m, mut ds) = mockup_system();
    let row = row_key("Stage 1-8", &dest_of(&ds, "s"), 8);
    // The laptop's card no longer has Rec 4, though the matrix still draws its column.
    let l = ds.iter_mut().find(|d| d.id == "l").unwrap();
    l.ports
        .as_mut()
        .unwrap()
        .retain(|p| p.id.index != 4 || p.id.direction != OcaIODirection::Output);
    let c = crossing(&m, &ds, Mode::Direct, &row, &col_key("l", 4)).unwrap();
    assert_eq!(c.then, "cannot route: this engine has no such output");
}

#[test]
fn a_route_not_playing_adds_its_reason_to_the_label() {
    let (m, ds) = mockup_system();
    let row = row_key("Console mix", &dest_of(&ds, "c"), 1);
    let c = crossing(&m, &ds, Mode::Locked, &row, &col_key("amp", 1)).unwrap();
    assert_eq!(
        c.label,
        "Console mix 1 → Amp rack Main L: on, no sound arriving (the stream is not found on the network)"
    );
}

#[cfg(feature = "phone")]
#[test]
fn a_listen_crossing_toggles_the_phones_patch_in_either_mode_only_unlocked() {
    let (ds, listen) = mockup_devices();
    let m = matrix(
        &ds,
        &MatrixOptions {
            listen: Some(listen),
            ..Default::default()
        },
    );
    let row = row_key("Stage 1-8", &dest_of(&ds, "s"), 3);
    let cell = Target::Cell {
        row: row.clone(),
        col: col_key(LISTEN_DEVICE, 2),
    };
    assert!(matches!(
        tap(&m, &ds, Mode::Direct, &cell),
        Tap::Listen { ear: Ear::Right, source } if source.channel == 3
    ));
    // The phone's own ears change nothing at any device: in Edit too they are picked at once.
    assert_eq!(
        tap(&m, &ds, Mode::Edit, &cell),
        tap(&m, &ds, Mode::Direct, &cell)
    );
    assert!(matches!(
        tap(&m, &ds, Mode::Locked, &cell),
        Tap::Open {
            open: Open::Trace {
                from: TraceFrom::Send { channel: 3, .. }
            }
        }
    ));
    let on = Target::Cell {
        row: row_key("Stage 1-8", &dest_of(&ds, "s"), 8),
        col: col_key(LISTEN_DEVICE, 1),
    };
    assert!(matches!(
        tap(&m, &ds, Mode::Locked, &on),
        Tap::Open {
            open: Open::Trace {
                from: TraceFrom::Listen { ear: Ear::Left }
            }
        }
    ));
    // In Direct, the crossing that is on gives the source the ear plays, so that a toggle
    // silences it.
    assert!(matches!(
        tap(&m, &ds, Mode::Direct, &on),
        Tap::Listen { ear: Ear::Left, source }
            if source.stream == stream_key("Stage 1-8", &dest_of(&ds, "s")) && source.channel == 8
    ));
}

#[cfg(feature = "phone")]
#[test]
fn a_first_listen_from_a_heard_row() {
    let (ds, mut listen) = mockup_devices();
    let id = stream_key("Lobby feed", "239.1.2.3:5004");
    listen.heard = vec![StreamRow {
        id: id.clone(),
        name: "Lobby feed".to_string(),
        display_name: "Lobby feed".to_string(),
        origin: String::new(),
        format: String::new(),
        channels: 2,
        stale: false,
        off: false,
    }];
    let m = matrix(
        &ds,
        &MatrixOptions {
            listen: Some(listen),
            ..Default::default()
        },
    );
    let cell = Target::Cell {
        row: row_key("Lobby feed", "239.1.2.3:5004", 2),
        col: col_key(LISTEN_DEVICE, 1),
    };
    assert!(matches!(
        tap(&m, &ds, Mode::Direct, &cell),
        Tap::Listen { ear: Ear::Left, source } if source.stream == id && source.channel == 2
    ));
}

#[cfg(feature = "phone")]
#[test]
fn a_crossing_to_a_listen_column_is_said_as_listen() {
    let (ds, listen) = mockup_devices();
    let m = matrix(
        &ds,
        &MatrixOptions {
            listen: Some(listen),
            ..Default::default()
        },
    );
    let row = row_key("Stage 1-8", &dest_of(&ds, "s"), 8);
    let col = col_key(LISTEN_DEVICE, 1);
    let x = crossing(&m, &ds, Mode::Direct, &row, &col).expect("a crossing");
    assert_eq!(
        (x.to.clone(), x.state.as_str(), x.then.as_str()),
        (
            format!("→ {} {}", iso("Listen"), iso("Left")),
            "Playing",
            "let go to disconnect"
        )
    );
    assert_eq!(x.label, "Stage 1-8 8 → Listen Left: on, playing");
    let col = col_key(LISTEN_DEVICE, 2);
    let x = crossing(&m, &ds, Mode::Direct, &row, &col).expect("a crossing");
    assert_eq!(
        (x.to.clone(), x.then.as_str()),
        (
            format!("→ {} {}", iso("Listen"), iso("Right")),
            "let go to connect"
        )
    );
    let x = crossing(&m, &ds, Mode::Locked, &row, &col).expect("a crossing");
    assert_eq!(x.then, "let go to trace");
}

#[test]
fn a_devices_own_send_on_its_own_receive_is_own_and_still_patches() {
    let (m, ds) = mockup_system();
    let row = row_key("Laptop play", &dest_of(&ds, "l"), 1);
    let own = crossing(&m, &ds, Mode::Direct, &row, &col_key("l", 1)).unwrap();
    assert!(own.own);
    assert_eq!(own.then, "let go to connect");
    assert!(
        !crossing(&m, &ds, Mode::Direct, &row, &col_key("amp", 1))
            .unwrap()
            .own
    );
    let other = row_key("Stage 1-8", &dest_of(&ds, "s"), 1);
    assert!(
        !crossing(&m, &ds, Mode::Direct, &other, &col_key("l", 1))
            .unwrap()
            .own
    );
}

#[test]
fn the_labels_of_a_draw_are_each_crossings_own() {
    for (m, ds) in [mockup_system(), stagebox_to_console_and_amp()] {
        let mut rows: Vec<String> = rows_of(&m).into_iter().map(|r| r.key).collect();
        let mut cols: Vec<String> = cols_of(&m, &ds).into_iter().map(|c| c.0).collect();
        // Any order, and keys no longer there.
        rows.reverse();
        rows.insert(1, "nope".into());
        cols.push("nope".into());
        let all = labels(&m, &ds, &rows, &cols);
        assert_eq!(all.len(), rows.len());
        let mut on = 0;
        for (row, said) in rows.iter().zip(&all) {
            assert_eq!(said.len(), cols.len());
            for (col, said) in cols.iter().zip(said) {
                let one = crossing(&m, &ds, Mode::Direct, row, col).map(|c| (c.label, c.own));
                assert_eq!(*said, one, "{row} {col}");
                on += usize::from(one.is_some_and(|(l, _)| l.contains(": on")));
            }
        }
        assert!(on > 0, "a route among them");
    }
}

/// Whose a row and a column are says what [`Crossing::own`] says, for every crossing.
#[cfg(feature = "phone")]
#[test]
fn the_owners_of_a_row_and_a_column_say_whether_a_crossing_is_own() {
    let mut owns = 0;
    for (m, ds) in [
        loopback_console(),
        stagebox_to_console_and_amp(),
        mockup_system(),
    ] {
        let o = owners(&m, &ds);
        for r in crate::view::trace::rows_of(&m) {
            for (c, _, _) in crate::view::trace::cols_of(&m, &ds) {
                let x = crossing(&m, &ds, Mode::Locked, &r.key, &c).unwrap();
                let compared = o
                    .rows
                    .get(&r.key)
                    .is_some_and(|e| o.cols.get(&c) == Some(e));
                assert_eq!(compared, x.own, "{} × {c}", r.key);
                owns += usize::from(x.own);
            }
        }
    }
    assert!(owns > 0, "no own crossing to compare");
}

/// `own` for 200 cells: the core's whole crossing a cell, against the owners once and a
/// compare a cell (cargo test --release -p anyway-route-core --features phone -- --ignored
/// --nocapture own_for_200_cells).
#[cfg(feature = "phone")]
#[test]
#[ignore]
fn own_for_200_cells() {
    for n in [25usize, 100, 300] {
        let ds: Vec<Device> = (0..n)
            .map(|i| {
                sender(
                    &format!("e{i}"),
                    &format!("Engine {i}"),
                    &format!("239.0.{}.{}:5004", i / 250, i % 250),
                )
            })
            .collect();
        let m = crate::view::matrix::matrix(&ds, &MatrixOptions::default());
        let rows: Vec<String> = crate::view::trace::rows_of(&m)
            .into_iter()
            .take(10)
            .map(|r| r.key)
            .collect();
        let cols: Vec<String> = crate::view::trace::cols_of(&m, &ds)
            .into_iter()
            .take(20)
            .map(|c| c.0)
            .collect();
        let began = std::time::Instant::now();
        let mut a = 0;
        for r in &rows {
            for c in &cols {
                a += usize::from(crossing(&m, &ds, Mode::Locked, r, c).unwrap().own);
            }
        }
        let each = began.elapsed();
        let began = std::time::Instant::now();
        let o = owners(&m, &ds);
        let mut b = 0;
        for r in &rows {
            for c in &cols {
                b += usize::from(o.rows.get(r).is_some_and(|e| o.cols.get(c) == Some(e)));
            }
        }
        let once = began.elapsed();
        assert_eq!(a, b);
        println!(
            "{n} engines, {} cells: crossing a cell {:.1} ms, owners once {:.3} ms",
            rows.len() * cols.len(),
            each.as_secs_f64() * 1e3,
            once.as_secs_f64() * 1e3
        );
    }
}

/// The wanted state, not a toggle: a crossing already as wanted plans nothing.
#[cfg(feature = "phone")]
#[test]
fn a_tap_to_a_state_plans_that_state_and_nothing_when_it_holds() {
    let (m, ds) = stagebox_to_console_and_amp();
    let on = Target::Cell {
        row: row_of(&m, "Stagebox A", 1),
        col: col_key("c", 3),
    };
    assert!(matches!(
        tap_to(&m, &ds, Mode::Direct, &on, true),
        Tap::Plan { device, plan: Ok(calls), .. } if device == "c" && calls.is_empty()
    ));
    assert!(matches!(
        tap_to(&m, &ds, Mode::Direct, &on, false),
        Tap::Plan { plan: Ok(calls), .. } if matches!(calls[..], [crate::view::Call::Delete { id: 5 }])
    ));
    let (m, ds) = stagebox_unrouted();
    let off = Target::Cell {
        row: row_of(&m, "Stagebox A", 1),
        col: col_key("c", 1),
    };
    assert!(matches!(
        tap_to(&m, &ds, Mode::Direct, &off, false),
        Tap::Plan { plan: Ok(calls), .. } if calls.is_empty()
    ));
    assert!(matches!(
        tap_to(&m, &ds, Mode::Direct, &off, true),
        Tap::Plan { plan: Ok(calls), .. } if !calls.is_empty()
    ));
    // Locked, a look, whatever is wanted.
    assert_eq!(
        tap_to(&m, &ds, Mode::Locked, &off, true),
        tap(&m, &ds, Mode::Locked, &off)
    );
}

/// An ear wanted on plays the source; wanted off, it goes silent only if it plays that source.
#[cfg(feature = "phone")]
#[test]
fn an_ear_wanted_on_or_off_is_set_not_toggled() {
    use crate::view::listen::{ListenPatch, ListenSource};
    let a = ListenSource {
        stream: "a".into(),
        channel: 1,
    };
    let b = ListenSource {
        stream: "b".into(),
        channel: 2,
    };
    let playing = ListenPatch::default().set(Ear::Left, Some(a.clone()));
    // Asked twice to connect: still on, not turned off.
    assert_eq!(playing.want(Ear::Left, a.clone(), true), playing);
    assert_eq!(
        ListenPatch::default().want(Ear::Left, a.clone(), true),
        playing
    );
    assert_eq!(
        playing.want(Ear::Left, a.clone(), false),
        ListenPatch::default()
    );
    // Off for a source the ear no longer plays: the ear is left as it is.
    assert_eq!(playing.want(Ear::Left, b.clone(), false), playing);
    assert_eq!(
        playing.want(Ear::Right, b.clone(), true),
        playing.set(Ear::Right, Some(b))
    );
}

#[test]
fn in_edit_a_crossing_is_planned_not_patched() {
    let (m, ds) = stagebox_unrouted();
    let (row, col) = (row_of(&m, "Stagebox A", 1), col_key("c", 1));
    let cell = Target::Cell {
        row: row.clone(),
        col: col.clone(),
    };
    assert_eq!(tap(&m, &ds, Mode::Edit, &cell), Tap::Edit);
    let c = crossing(&m, &ds, Mode::Edit, &row, &col).unwrap();
    assert_eq!(c.then, "Edits wait for TAKE");
}

// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

use super::*;
use crate::view::fixtures::*;
use crate::view::matrix::{col_key, row_key};

#[test]
fn direct_a_crossing_patches_locked_it_opens_its_trace() {
    let (m, ds) = stagebox_unrouted();
    let cell = Target::Cell {
        row: row_of(&m, "Stagebox A", 1),
        col: col_key("c", 1),
    };
    assert!(matches!(
        tap(&m, &ds, Mode::Direct, &cell),
        Tap::Plan { device, plan: Ok(calls) } if device == "c" && !calls.is_empty()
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
    assert_eq!(c.from, "Stagebox A · Stage 1-8 · 8 Vox");
    assert_eq!(c.to, "→ Laptop Rec 4");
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

#[test]
fn a_crossings_words_are_v2s_verbatim() {
    let (m, ds) = mockup_system();
    let row = row_key("Laptop play", &dest_of(&ds, "l"), 1);
    let on = crossing(&m, &ds, Mode::Locked, &row, &col_key("amp", 3)).unwrap();
    assert_eq!(on.short, "Laptop play 1 → Amp rack Fill L");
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
        "Console mix 1 → Amp rack Main L: on, no sound arriving (the stream is not seen on the network)"
    );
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

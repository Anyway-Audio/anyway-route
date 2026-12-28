// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

//! What stands in the menus, as data, so that each system's menu can be tested on any system. Drawn by
//! src/shell.rs.

use crate::core::words::{self, MENU_MOST, NONE_YET, QUIT, clean};
use crate::core::{Engine, Shown};

/// The longest sentence shown, in characters.
const SAID: usize = 120;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Os {
    Mac,
    Windows,
    Linux,
}

impl Os {
    pub const HERE: Os = if cfg!(target_os = "macos") {
        Os::Mac
    } else if cfg!(windows) {
        Os::Windows
    } else {
        Os::Linux
    };
}

/// An item the system itself draws and does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum System {
    About,
    Services,
    Hide,
    HideOthers,
    ShowAll,
    Undo,
    Redo,
    Cut,
    Copy,
    Paste,
    SelectAll,
    Minimize,
    Maximize,
    Fullscreen,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Item {
    /// Its ID (what [`Act::read`] reads), words and shortcut.
    Act(String, String, Option<&'static str>),
    /// An engine: its ID, words, and whether it is the one in the window.
    Engine(String, String, bool),
    /// Words alone.
    Say(String),
    System(System),
    Line,
}

impl Item {
    /// Whether `now` is this item with other words at most, so that it can stay where it is.
    pub fn stays(&self, now: &Item) -> bool {
        match (self, now) {
            (Item::Act(a, _, k), Item::Act(b, _, l)) => a == b && k == l,
            (Item::Engine(a, ..), Item::Engine(b, ..)) => a == b,
            (Item::Say(_), Item::Say(_)) | (Item::Line, Item::Line) => true,
            (Item::System(a), Item::System(b)) => a == b,
            _ => false,
        }
    }
}

/// What an item does.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Act {
    Open,
    Choose(String),
    Other,
    Clocks,
    Reload,
    Browser,
    ZoomIn,
    ZoomOut,
    ZoomNone,
    Fullscreen,
    Close,
    Source,
    Quit,
}

const ACTS: [(&str, Act); 12] = [
    ("open", Act::Open),
    ("other", Act::Other),
    ("clocks", Act::Clocks),
    ("reload", Act::Reload),
    ("browser", Act::Browser),
    ("zoom-in", Act::ZoomIn),
    ("zoom-out", Act::ZoomOut),
    ("zoom-none", Act::ZoomNone),
    ("fullscreen", Act::Fullscreen),
    ("close", Act::Close),
    ("source", Act::Source),
    ("quit", Act::Quit),
];

impl Act {
    pub fn read(id: &str) -> Option<Act> {
        if let Some(engine) = id.strip_prefix("engine:") {
            return Some(Act::Choose(engine.to_string()));
        }
        ACTS.iter().find(|(n, _)| *n == id).map(|(_, a)| a.clone())
    }
}

fn act(id: &str, words: &str, key: Option<&'static str>) -> Item {
    Item::Act(id.to_string(), words.to_string(), key)
}

/// An engine's words in a menu, where `&` marks a shortcut's letter unless it is doubled.
fn engine(e: &Engine) -> Item {
    let words = words::menu_line(&e.listed, &e.state);
    Item::Engine(
        format!("engine:{}", e.id),
        words.replace('&', "&&"),
        e.chosen,
    )
}

fn engines(shown: &Shown) -> Vec<Item> {
    let mut items: Vec<Item> = shown.engines.iter().take(MENU_MOST).map(engine).collect();
    let more = shown.engines.len().saturating_sub(MENU_MOST);
    if more > 0 {
        items.push(act("other", &words::more(more), None));
    }
    items
}

/// What is to be said where the engines are listed: what does not work here, and when nothing was
/// watched.
fn besides(shown: &Shown) -> impl Iterator<Item = Item> {
    let say = |s: &String| Item::Say(clean(s, SAID).replace('&', "&&"));
    [&shown.trouble, &shown.gap].into_iter().flatten().map(say)
}

/// The menu "Engine", the one that changes. It is there over an engine's page too.
pub fn engine_menu(shown: &Shown) -> Vec<Item> {
    let mut items = engines(shown);
    if items.is_empty() {
        items.push(Item::Say(NONE_YET.into()));
    }
    items.extend(besides(shown));
    items.extend([
        Item::Line,
        act("other", words::ALL_ENGINES, Some("CmdOrCtrl+L")),
        act("clocks", words::CLOCK, Some("CmdOrCtrl+K")),
        act("browser", words::IN_BROWSER, None),
    ]);
    items
}

/// The tray's menu.
pub fn tray_menu(shown: &Shown) -> Vec<Item> {
    let mut items = vec![Item::Say(clean(&shown.summary, 80).replace('&', "&&"))];
    items.extend(engines(shown));
    items.extend(besides(shown));
    items.extend([
        Item::Line,
        act("open", words::OPEN_APP, None),
        act("quit", QUIT, None),
    ]);
    items
}

/// The menu bar: each menu's name and what is in it. "Engine" is [`engine_menu`]'s.
pub fn bar(os: Os, shown: &Shown) -> Vec<(&'static str, Vec<Item>)> {
    use System::*;
    let sys = Item::System;
    let source = act("source", words::SOURCE, None);
    let engine = (words::MENU_ENGINE, engine_menu(shown));
    let zoom = [
        act("reload", words::RELOAD, Some("CmdOrCtrl+R")),
        Item::Line,
        act("zoom-in", words::ZOOM_IN, Some("CmdOrCtrl+=")),
        act("zoom-out", words::ZOOM_OUT, Some("CmdOrCtrl+-")),
        act("zoom-none", words::ZOOM_NONE, Some("CmdOrCtrl+0")),
        Item::Line,
    ];
    match os {
        Os::Mac => {
            let mut view = zoom.to_vec();
            view.push(sys(Fullscreen));
            vec![
                (
                    words::APP,
                    vec![
                        sys(About),
                        // The list of engines, where the line on alerts is.
                        act("other", words::MENU_ALERTS, None),
                        Item::Line,
                        sys(Services),
                        Item::Line,
                        sys(Hide),
                        sys(HideOthers),
                        sys(ShowAll),
                        Item::Line,
                        act("quit", QUIT, Some("Cmd+Q")),
                    ],
                ),
                (
                    words::MENU_FILE,
                    vec![act("close", words::CLOSE_WINDOW, Some("Cmd+W"))],
                ),
                (
                    words::MENU_EDIT,
                    vec![
                        sys(Undo),
                        sys(Redo),
                        Item::Line,
                        sys(Cut),
                        sys(Copy),
                        sys(Paste),
                        sys(SelectAll),
                    ],
                ),
                engine,
                (words::MENU_VIEW, view),
                (words::MENU_WINDOW, vec![sys(Minimize), sys(Maximize)]),
                (words::MENU_HELP, vec![source]),
            ]
        }
        Os::Windows | Os::Linux => {
            let mut view = zoom.to_vec();
            view.push(act("fullscreen", words::FULL_SCREEN, Some("F11")));
            vec![
                (
                    words::MENU_FILE,
                    vec![
                        act("close", words::CLOSE_WINDOW, Some("Ctrl+W")),
                        Item::Line,
                        act("quit", QUIT, Some("Ctrl+Q")),
                    ],
                ),
                engine,
                (words::MENU_VIEW, view),
                (words::MENU_HELP, vec![source, sys(About)]),
            ]
        }
    }
}

/// What the shortcut `key` ("Ctrl+R") does.
#[cfg_attr(not(windows), allow(dead_code))]
pub fn by_key(os: Os, key: &str) -> Option<Act> {
    let all = bar(os, &crate::core::nothing());
    let is = |k: &str| k.replace("CmdOrCtrl", if os == Os::Mac { "Cmd" } else { "Ctrl" }) == key;
    all.iter()
        .flat_map(|(_, items)| items)
        .find_map(|i| match i {
            Item::Act(id, _, Some(k)) if is(k) => Act::read(id),
            _ => None,
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    const ALL: [Os; 3] = [Os::Mac, Os::Windows, Os::Linux];

    fn shown(names: &[&str]) -> Shown {
        let engine = |(i, n): (usize, &&str)| Engine {
            id: format!("id{i}"),
            name: n.to_string(),
            listed: words::listed(n, i == 0, None),
            state: "ok".into(),
            ok: true,
            answers: true,
            chosen: i == 1,
            own: false,
            here: i == 0,
        };
        Shown {
            summary: "2 engines, all well".into(),
            engines: names.iter().enumerate().map(engine).collect(),
            ..crate::core::nothing()
        }
    }

    fn all_items(os: Os, s: &Shown) -> Vec<Item> {
        bar(os, s).into_iter().flat_map(|(_, i)| i).collect()
    }

    #[test]
    fn every_item_does_something_on_every_system() {
        let s = shown(&["Console", "Stagebox A"]);
        for os in ALL {
            for item in all_items(os, &s).into_iter().chain(tray_menu(&s)) {
                if let Item::Act(id, ..) | Item::Engine(id, ..) = &item {
                    assert!(Act::read(id).is_some(), "{os:?}: {item:?}");
                }
            }
        }
        assert_eq!(Act::read("engine:a:b"), Some(Act::Choose("a:b".into())));
        assert_eq!(Act::read("x"), None);
    }

    #[test]
    fn the_same_things_can_be_done_on_every_system() {
        let s = shown(&["Console"]);
        for os in ALL {
            let items = all_items(os, &s);
            for id in [
                "close",
                "quit",
                "other",
                "browser",
                "reload",
                "zoom-in",
                "source",
                "engine:id0",
            ] {
                let has = |i: &Item| matches!(i, Item::Act(x, ..) | Item::Engine(x, ..) if x == id);
                assert!(items.iter().any(has), "{os:?} has no {id}");
            }
            let full = |i: &Item| {
                matches!(i, Item::System(System::Fullscreen))
                    || matches!(i, Item::Act(x, ..) if x == "fullscreen")
            };
            assert!(items.iter().any(full), "{os:?}");
        }
    }

    #[test]
    fn no_two_items_share_a_shortcut() {
        for os in ALL {
            let mut keys: Vec<String> = Vec::new();
            for item in all_items(os, &shown(&["Console"])) {
                if let Item::Act(_, _, Some(key)) = item {
                    let key = key.replace("CmdOrCtrl", if os == Os::Mac { "Cmd" } else { "Ctrl" });
                    assert!(!keys.contains(&key), "{os:?}: {key}");
                    keys.push(key);
                }
            }
        }
    }

    #[test]
    fn a_shortcut_is_found_by_its_keys() {
        for os in [Os::Windows, Os::Linux] {
            for (key, act) in [
                ("Ctrl+Q", Act::Quit),
                ("Ctrl+W", Act::Close),
                ("Ctrl+L", Act::Other),
                ("Ctrl+R", Act::Reload),
                ("Ctrl+=", Act::ZoomIn),
                ("Ctrl+-", Act::ZoomOut),
                ("Ctrl+0", Act::ZoomNone),
                ("F11", Act::Fullscreen),
            ] {
                assert_eq!(by_key(os, key), Some(act), "{os:?}: {key}");
            }
            for key in ["R", "Ctrl+C", "Ctrl+", ""] {
                assert_eq!(by_key(os, key), None, "{key}");
            }
        }
        assert_eq!(by_key(Os::Mac, "Cmd+Q"), Some(Act::Quit));
    }

    #[test]
    fn quitting_says_what_stops_and_what_goes_on() {
        let s = shown(&[]);
        for os in ALL {
            assert!(
                all_items(os, &s)
                    .iter()
                    .any(|i| matches!(i, Item::Act(id, w, _) if id == "quit" && w == QUIT))
            );
        }
        assert!(tray_menu(&s).contains(&act("quit", QUIT, None)));
        assert!(QUIT.contains("alerts stop") && QUIT.contains("audio goes on"));
    }

    #[test]
    fn the_tray_lists_each_engine_with_its_state() {
        let items = tray_menu(&shown(&["Console", "Stagebox & Co"]));
        assert_eq!(items[0], Item::Say("2 engines, all well".into()));
        assert_eq!(
            items[1],
            Item::Engine(
                "engine:id0".into(),
                "Console (this computer): ok".into(),
                false
            )
        );
        assert_eq!(
            items[2],
            Item::Engine("engine:id1".into(), "Stagebox && Co: ok".into(), true)
        );
    }

    #[test]
    fn an_engines_new_state_moves_nothing_and_another_engine_takes_no_ones_place() {
        let two = tray_menu(&shown(&["Console", "Stagebox A"]));
        let mut s = shown(&["Console", "Stagebox A"]);
        s.engines[0].state = "not reachable".into();
        s.engines[0].chosen = true;
        let stays =
            |a: &[Item], b: &[Item]| a.len() == b.len() && a.iter().zip(b).all(|(a, b)| a.stays(b));
        assert!(stays(&two, &tray_menu(&s)));
        s.engines[0].id = "another".into();
        assert!(!stays(&two, &tray_menu(&s)));
    }

    /// Only where the system has the person asked is there something to set up.
    #[test]
    fn the_mac_has_a_way_to_the_alerts() {
        let way = act("other", words::MENU_ALERTS, None);
        for os in ALL {
            let has = all_items(os, &shown(&["Console"])).contains(&way);
            assert_eq!(has, os == Os::Mac, "{os:?}");
        }
    }

    #[test]
    fn a_large_network_does_not_fill_the_screen() {
        let names: Vec<String> = (0..300).map(|i| format!("Engine {i}")).collect();
        let names: Vec<&str> = names.iter().map(String::as_str).collect();
        let items = tray_menu(&shown(&names));
        assert_eq!(items.len(), 1 + MENU_MOST + 1 + 3);
        assert!(items.contains(&act("other", "276 more…", None)));
    }
}

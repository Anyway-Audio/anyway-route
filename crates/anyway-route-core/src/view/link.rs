// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

//! The link sign of every controller, in one place: which device a controller is connected
//! to, whether all the devices it knows answer, and the words for it. The routing page's
//! header ("Laptop ● Live"), its panel ("3 of 4 live", each device with its state) and the
//! phone draw what [`link_summary`] gives; none of them makes the words itself.
//!
//! A device's name is what the device chose: it is text, never markup, to whoever draws it.

use std::cmp::Ordering;

use serde::{Deserialize, Serialize};

use super::version::compare;

/// A device's link, as the controller holds it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum LinkState {
    /// It answers.
    Live,
    /// Not yet answered since the controller began (never seen live).
    Connecting,
    /// It answered before and does not now.
    Lost,
}

/// One device the controller knows.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
pub struct LinkDevice {
    /// Its name as the matrix writes it; the address it was asked at while it has none.
    pub name: String,
    pub state: LinkState,
    /// Since when it is lost (Unix ms), where the controller or its engine knows; for one held
    /// live, when it was last heard.
    #[serde(default)]
    pub since_ms: Option<u64>,
    /// Connecting: how long it has been asked. Live: how long nothing was heard from it.
    #[serde(default)]
    pub waited_ms: u64,
    /// The one the controller is connected to: the engine that served the page. A controller
    /// with none (the phone, which holds every device alike) marks none.
    #[serde(default)]
    pub connected: bool,
    /// Not on the network any more: it was live, went silent and then left the list of devices
    /// found, with no goodbye. What the controller takes it away by; "" for any other.
    #[serde(default)]
    pub gone: String,
    /// What it is and the version it runs, as its device manager says them; "" while not read.
    #[serde(default)]
    pub model: String,
    #[serde(default)]
    pub version: String,
}

/// The button beside [`LinkSummary::behind`]: opens the list, which has each version.
pub const SHOW: &str = "Show";

/// The most characters of a version the list shows: it is the device's own text, and the name
/// beside it has to keep its room.
pub(super) const VERSION_SHOWN: usize = 32;

/// The button that takes one gone device away, and the one for all of them.
pub const REMOVE: &str = "Remove";
pub const REMOVE_ALL: &str = "Remove all";

/// A device asked this long with no answer counts as not live.
pub const ANSWER_LIMIT_MS: u64 = 10_000;
/// A device nothing was heard from this long counts as not live, though its connection stands:
/// twice the controllers' keep-alive (AES70-3 6.4) of 10 s. The connection itself is given up
/// after three.
pub const HEARD_LIMIT_MS: u64 = 20_000;

impl LinkDevice {
    /// Its state as the sign counts it, and whether it ever answered.
    fn counted(&self) -> (LinkState, bool) {
        match self.state {
            LinkState::Connecting if self.waited_ms >= ANSWER_LIMIT_MS => (LinkState::Lost, false),
            LinkState::Live if self.waited_ms >= HEARD_LIMIT_MS => (LinkState::Lost, true),
            s => (s, s != LinkState::Connecting),
        }
    }
}

/// What the sign says.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum LinkSign {
    /// Every device answers (one asked for less than [`ANSWER_LIMIT_MS`] takes nothing away).
    Good,
    /// The controller's own link is live and a device it knows does not answer.
    Degraded,
    /// The controller's own link is gone; with no connected device, none answers.
    Lost,
    /// No answer yet from the connected device; with none, from any.
    Searching,
    /// No device at all.
    None,
}

/// One line of the panel.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct LinkLine {
    pub name: String,
    pub state: LinkState,
    pub since_ms: Option<u64>,
    pub connected: bool,
    /// [`LinkDevice::gone`]: with it the line has a button, [`REMOVE`].
    pub gone: String,
    /// Its state in words: "Not reachable since 18:42"; no "since" where none is known.
    pub said: String,
    /// "Pi 2 · Not reachable since 18:42".
    pub text: String,
}

/// The sign, its words and the list.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct LinkSummary {
    pub state: LinkSign,
    /// The connected device's name; empty with none.
    pub name: String,
    /// The word beside the sign: "Live", "Lost", "No answer", "Connecting"; empty with no device.
    pub word: &'static str,
    /// In one line: "Laptop · Live"; with no connected device "3 of 4 live".
    pub text: String,
    /// For a screen reader: "Connected to Laptop, Live, 3 of 4 devices live".
    pub spoken: String,
    /// "3 of 4 live": the panel's first line.
    pub count: String,
    /// The words of the button for all gone devices, "" with fewer than two.
    pub remove_all: &'static str,
    /// "2 of 5 computers run an older version", with the button [`SHOW`]; "" when all of a kind
    /// run the same one. Only those that answer count, and each is held against its own model.
    pub behind: String,
    /// Those that do not answer first, then those being asked, then the live ones; by name.
    pub devices: Vec<LinkLine>,
}

/// The word beside the sign while a controller that was itself stopped (asleep, frozen) reads
/// what came meanwhile: the sign keeps its last state so long.
pub const CHECKING: &str = "Checking";

/// The words for a state.
pub fn state_words(state: LinkState) -> &'static str {
    match state {
        LinkState::Live => "Live",
        LinkState::Connecting => "Connecting",
        LinkState::Lost => "Not reachable",
    }
}

/// A time of day, `HH:MM`, for a Unix time in ms at `utc_offset_min` minutes east of UTC.
pub fn time_of_day(unix_ms: u64, utc_offset_min: i32) -> String {
    let minutes = (unix_ms / 60_000) as i64 + i64::from(utc_offset_min);
    let of_day = minutes.rem_euclid(24 * 60);
    format!("{:02}:{:02}", of_day / 60, of_day % 60)
}

/// Whether each of `devices` runs an older version than another of its model; nothing is said of
/// one that does not answer, or whose version is not known.
fn older(devices: &[LinkDevice]) -> Vec<bool> {
    let live = |d: &&LinkDevice| d.counted().0 == LinkState::Live;
    let before = |a: &LinkDevice, b: &LinkDevice| {
        a.model == b.model && compare(&a.version, &b.version) == Some(Ordering::Less)
    };
    let is_older = |d| live(&d) && devices.iter().filter(live).any(|o| before(d, o));
    devices.iter().map(is_older).collect()
}

/// The link sign for `devices`, with times of day said at `utc_offset_min` east of UTC.
pub fn link_summary(devices: &[LinkDevice], utc_offset_min: i32) -> LinkSummary {
    let total = devices.len();
    let count_of = |s: LinkState| devices.iter().filter(|d| d.counted().0 == s).count();
    let live = count_of(LinkState::Live);
    let lost = count_of(LinkState::Lost);
    let count = format!("{live} of {total} live");
    let connected = devices.iter().find(|d| d.connected);
    let state = match connected {
        _ if total == 0 => LinkSign::None,
        Some(c) if c.counted().0 == LinkState::Lost => LinkSign::Lost,
        Some(c) if c.counted().0 == LinkState::Connecting => LinkSign::Searching,
        None if live == 0 && lost > 0 => LinkSign::Lost,
        None if live == 0 => LinkSign::Searching,
        _ if lost > 0 => LinkSign::Degraded,
        _ => LinkSign::Good,
    };
    // The connected device never answered: nothing was lost.
    let unanswered = connected.is_some_and(|c| c.counted() == (LinkState::Lost, false));
    let word = match state {
        LinkSign::Lost if unanswered => "No answer",
        LinkSign::Good | LinkSign::Degraded => "Live",
        LinkSign::Lost => "Lost",
        LinkSign::Searching => "Connecting",
        LinkSign::None => "",
    };
    let name = connected.map(|c| c.name.clone()).unwrap_or_default();
    let text = match (connected, state) {
        (_, LinkSign::None) => "No device".to_string(),
        (Some(_), _) => format!("{name} \u{b7} {word}"),
        (None, _) if total == 1 => format!(
            "{} \u{b7} {}",
            devices[0].name,
            state_words(devices[0].counted().0)
        ),
        (None, _) => count.clone(),
    };
    let spoken = match (connected, state) {
        (_, LinkSign::None) => "No device".to_string(),
        (Some(_), LinkSign::Lost) if unanswered => format!("No answer from {name}"),
        (Some(_), LinkSign::Lost) => format!("Connection to {name} lost"),
        (Some(_), LinkSign::Searching) => format!("Connecting to {name}"),
        (Some(_), _) if total == 1 => format!("Connected to {name}, Live"),
        (Some(_), _) => format!("Connected to {name}, Live, {live} of {total} devices live"),
        (None, _) if total == 1 => {
            format!(
                "{}, {}",
                devices[0].name,
                state_words(devices[0].counted().0)
            )
        }
        (None, _) => format!("{live} of {total} devices live"),
    };
    let order = |s: LinkState| match s {
        LinkState::Lost => 0,
        LinkState::Connecting => 1,
        LinkState::Live => 2,
    };
    let old = older(devices);
    let behind = match old.iter().filter(|o| **o).count() {
        0 => String::new(),
        1 => format!("1 of {live} computers runs an older version"),
        n => format!("{n} of {live} computers run an older version"),
    };
    let mut lines: Vec<LinkLine> = devices
        .iter()
        .zip(old)
        .map(|(d, old)| {
            let (state, answered) = d.counted();
            let since_ms = d.since_ms.filter(|_| state == LinkState::Lost && answered);
            let mut said = state_words(state).to_string();
            if let Some(at) = since_ms {
                said.push_str(&format!(" since {}", time_of_day(at, utc_offset_min)));
            }
            // The versions stand there only when they differ.
            let version = &d.version;
            if !behind.is_empty() && state == LinkState::Live && compare(version, version).is_some()
            {
                said.push_str(" \u{b7} ");
                said.extend(version.chars().take(VERSION_SHOWN));
                if old {
                    said.push_str(", older");
                }
            }
            LinkLine {
                name: d.name.clone(),
                state,
                since_ms,
                connected: d.connected,
                gone: d.gone.clone(),
                text: format!("{} \u{b7} {said}", d.name),
                said,
            }
        })
        .collect();
    super::sort_with(&mut lines, |a, b| {
        (order(a.state), a.name.to_lowercase(), &a.name).cmp(&(
            order(b.state),
            b.name.to_lowercase(),
            &b.name,
        ))
    });
    LinkSummary {
        state,
        name,
        word,
        text,
        spoken,
        count,
        remove_all: if devices.iter().filter(|d| !d.gone.is_empty()).count() > 1 {
            REMOVE_ALL
        } else {
            ""
        },
        behind,
        devices: lines,
    }
}

/// What a controller says once when another device answers at its address (a name handed on to
/// another machine): `now` and `was` are their names, which may be the same.
pub fn handed_on_words(now: &str, was: &str) -> String {
    if now == was {
        format!("Another device answers here now, also named {now}.")
    } else {
        format!("Connected to {now} now (was {was}).")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dev(name: &str, state: LinkState, connected: bool) -> LinkDevice {
        LinkDevice {
            name: name.into(),
            state,
            since_ms: None,
            waited_ms: 0,
            connected,
            gone: String::new(),
            model: "Anyway Route engine".into(),
            version: String::new(),
        }
    }
    fn on(version: &str, d: LinkDevice) -> LinkDevice {
        LinkDevice {
            version: version.into(),
            ..d
        }
    }
    use LinkState::{Connecting, Live, Lost};

    #[test]
    fn no_device_is_none_and_says_so() {
        let s = link_summary(&[], 0);
        assert_eq!(
            (s.state, s.word, s.text.as_str(), s.count.as_str()),
            (LinkSign::None, "", "No device", "0 of 0 live")
        );
        assert_eq!(s.spoken, "No device");
        assert!(s.devices.is_empty() && s.name.is_empty());
    }

    #[test]
    fn one_device_live_lost_and_not_yet_answered() {
        let s = link_summary(&[dev("Laptop", Live, true)], 0);
        assert_eq!(
            (s.state, s.word, s.text.as_str()),
            (LinkSign::Good, "Live", "Laptop \u{b7} Live")
        );
        assert_eq!(
            (s.spoken.as_str(), s.count.as_str()),
            ("Connected to Laptop, Live", "1 of 1 live")
        );
        // Before the first answer the name is the address it was asked at.
        let s = link_summary(&[dev("192.0.2.10:8080", Connecting, true)], 0);
        assert_eq!(
            (s.state, s.word, s.text.as_str()),
            (
                LinkSign::Searching,
                "Connecting",
                "192.0.2.10:8080 \u{b7} Connecting"
            )
        );
        assert_eq!(s.spoken, "Connecting to 192.0.2.10:8080");
        // Lost: the name stays, so that one sees what was lost; "Live" would be untrue.
        let s = link_summary(&[dev("Laptop", Lost, true)], 0);
        assert_eq!(
            (s.state, s.word, s.text.as_str()),
            (LinkSign::Lost, "Lost", "Laptop \u{b7} Lost")
        );
        assert_eq!(s.spoken, "Connection to Laptop lost");
    }

    #[test]
    fn all_reachable_is_good_and_one_still_being_asked_takes_nothing_away() {
        let all = [
            dev("Laptop", Live, true),
            dev("Pi 1", Live, false),
            dev("Pi 2", Live, false),
        ];
        let s = link_summary(&all, 0);
        assert_eq!((s.state, s.count.as_str()), (LinkSign::Good, "3 of 3 live"));
        assert_eq!(s.spoken, "Connected to Laptop, Live, 3 of 3 devices live");
        let s = link_summary(&[all[0].clone(), dev("Pi 1", Connecting, false)], 0);
        assert_eq!(
            (s.state, s.word, s.count.as_str()),
            (LinkSign::Good, "Live", "1 of 2 live")
        );
    }

    #[test]
    fn a_gone_device_keeps_the_cross_and_several_can_go_at_once() {
        let gone = |name: &str| LinkDevice {
            gone: format!("id of {name}"),
            since_ms: Some(1_797_964_930_000),
            ..dev(name, Lost, false)
        };
        let s = link_summary(&[dev("Laptop", Live, true), gone("Pi 1")], 0);
        assert_eq!(
            (s.state, s.count.as_str()),
            (LinkSign::Degraded, "1 of 2 live")
        );
        assert_eq!(s.devices[0].gone, "id of Pi 1");
        assert_eq!(s.devices[0].said, "Not reachable since 18:42");
        assert_eq!((s.devices[1].gone.as_str(), s.remove_all), ("", ""));
        let s = link_summary(&[dev("Laptop", Live, true), gone("Pi 1"), gone("Pi 2")], 0);
        assert_eq!(s.remove_all, "Remove all");
    }

    #[test]
    fn who_runs_an_older_version_is_said_in_one_line_and_each_version_in_the_list() {
        let b9 = "0.1.0-beta.9";
        let b10 = "0.1.0-beta.10";
        let all = [
            on(b10, dev("Laptop", Live, true)),
            on(b9, dev("Pi 1", Live, false)),
            on(b10, dev("Pi 2", Live, false)),
        ];
        let s = link_summary(&all, 0);
        assert_eq!(s.behind, "1 of 3 computers runs an older version");
        let said: Vec<_> = s.devices.iter().map(|d| d.text.as_str()).collect();
        assert_eq!(
            said,
            [
                "Laptop \u{b7} Live \u{b7} 0.1.0-beta.10",
                "Pi 1 \u{b7} Live \u{b7} 0.1.0-beta.9, older",
                "Pi 2 \u{b7} Live \u{b7} 0.1.0-beta.10",
            ]
        );
        // It is no fault: the sign stays as it is.
        assert_eq!((s.state, s.word), (LinkSign::Good, "Live"));
        let two = [
            all[0].clone(),
            all[1].clone(),
            on(b9, dev("Pi 2", Live, false)),
        ];
        let s = link_summary(&two, 0);
        assert_eq!(s.behind, "2 of 3 computers run an older version");
    }

    #[test]
    fn a_version_in_the_list_is_one_and_not_longer_than_its_room() {
        let long = format!("0.1.0-beta.{}", "x".repeat(200));
        let s = link_summary(
            &[
                on("0.1.0", dev("Laptop", Live, true)),
                on(&long, dev("Pi 1", Live, false)),
                on("no version of ours", dev("Pi 2", Live, false)),
            ],
            0,
        );
        assert_eq!(s.behind, "1 of 3 computers runs an older version");
        assert_eq!(
            s.devices[1].said,
            format!("Live \u{b7} 0.1.0-beta.{}, older", "x".repeat(21))
        );
        assert_eq!(s.devices[2].said, "Live");
    }

    #[test]
    fn nothing_is_said_of_versions_that_agree_or_are_not_known() {
        let new = || on("0.1.0-beta.10", dev("Laptop", Live, true));
        let old = |d| on("0.1.0-beta.9", d);
        let other_model = LinkDevice {
            model: "Another".into(),
            ..old(dev("Box", Live, false))
        };
        let quiet = LinkDevice {
            waited_ms: HEARD_LIMIT_MS,
            ..old(dev("Pi 1", Live, false))
        };
        for (why, d) in [
            (
                "the same",
                LinkDevice {
                    connected: false,
                    ..new()
                },
            ),
            ("not read", dev("Pi 1", Live, false)),
            ("no version", on("?", dev("Pi 1", Live, false))),
            ("another model", other_model),
            // It may have been updated since it was last heard.
            ("not reachable", old(dev("Pi 1", Lost, false))),
            ("not heard", quiet),
        ] {
            let s = link_summary(&[new(), d], 0);
            assert_eq!(s.behind, "", "{why}");
            assert!(s.devices.iter().all(|d| !d.said.contains("beta")), "{why}");
        }
    }

    #[test]
    fn a_device_asked_too_long_counts_as_not_live() {
        let asked = |ms, connected| LinkDevice {
            waited_ms: ms,
            ..dev("Pi 1", Connecting, connected)
        };
        let list = |ms| [dev("Laptop", Live, true), asked(ms, false)];
        assert_eq!(
            link_summary(&list(ANSWER_LIMIT_MS - 1), 0).state,
            LinkSign::Good
        );
        let s = link_summary(&list(ANSWER_LIMIT_MS), 0);
        assert_eq!((s.state, s.word), (LinkSign::Degraded, "Live"));
        // It never answered: no time since.
        assert_eq!(s.devices[0].text, "Pi 1 \u{b7} Not reachable");
        assert_eq!(s.devices[0].state, Lost);
        // The connected one: nothing was lost, there was no answer.
        let s = link_summary(&[asked(ANSWER_LIMIT_MS, true)], 0);
        assert_eq!(
            (s.state, s.word, s.spoken.as_str()),
            (LinkSign::Lost, "No answer", "No answer from Pi 1")
        );
    }

    #[test]
    fn a_device_not_heard_for_twice_the_keep_alive_counts_as_not_live() {
        let quiet = |ms| LinkDevice {
            waited_ms: ms,
            // Last heard 2026-12-22 18:42:10 UTC.
            since_ms: Some(1_797_964_930_000),
            ..dev("Pi 1", Live, false)
        };
        let list = |ms| [dev("Laptop", Live, true), quiet(ms)];
        let s = link_summary(&list(HEARD_LIMIT_MS - 1), 0);
        assert_eq!(
            (s.state, s.devices[1].text.as_str(), s.devices[1].since_ms),
            (LinkSign::Good, "Pi 1 \u{b7} Live", None)
        );
        let s = link_summary(&list(HEARD_LIMIT_MS), 0);
        assert_eq!(
            (s.state, s.count.as_str()),
            (LinkSign::Degraded, "1 of 2 live")
        );
        assert_eq!(s.devices[0].said, "Not reachable since 18:42");
    }

    #[test]
    fn another_device_at_the_address_is_said_also_under_the_same_name() {
        assert_eq!(
            handed_on_words("Pi 2", "Pi 1"),
            "Connected to Pi 2 now (was Pi 1)."
        );
        assert_eq!(
            handed_on_words("Pi 1", "Pi 1"),
            "Another device answers here now, also named Pi 1."
        );
    }

    #[test]
    fn some_unreachable_is_degraded_with_the_missing_first_and_since_only_where_known() {
        let mut pi2 = dev("Pi 2", Lost, false);
        // 2026-12-22 18:42:10 UTC.
        pi2.since_ms = Some(1_797_964_930_000);
        let list = [
            dev("pi 1", Live, false),
            dev("Laptop", Live, true),
            pi2,
            dev("Booth", Lost, false),
            dev("Rack", Connecting, false),
        ];
        let s = link_summary(&list, 0);
        assert_eq!(
            (s.state, s.word, s.text.as_str(), s.count.as_str()),
            (
                LinkSign::Degraded,
                "Live",
                "Laptop \u{b7} Live",
                "2 of 5 live"
            )
        );
        let texts: Vec<&str> = s.devices.iter().map(|d| d.text.as_str()).collect();
        assert_eq!(
            texts,
            [
                "Booth \u{b7} Not reachable",
                "Pi 2 \u{b7} Not reachable since 18:42",
                "Rack \u{b7} Connecting",
                "Laptop \u{b7} Live",
                "pi 1 \u{b7} Live"
            ]
        );
        assert_eq!(
            s.devices
                .iter()
                .filter(|d| d.connected)
                .map(|d| d.name.as_str())
                .collect::<Vec<_>>(),
            ["Laptop"]
        );
        // The time of day is the reader's: New York, five hours west.
        let s = link_summary(&list, -300);
        assert!(
            s.devices[1].text.ends_with("since 13:42"),
            "{}",
            s.devices[1].text
        );
    }

    #[test]
    fn none_reachable_is_lost() {
        // The page: its own link gone, whatever the others do.
        let s = link_summary(&[dev("Laptop", Lost, true), dev("Pi 1", Live, false)], 0);
        assert_eq!(
            (s.state, s.word, s.count.as_str()),
            (LinkSign::Lost, "Lost", "1 of 2 live")
        );
        let s = link_summary(&[dev("Laptop", Lost, true), dev("Pi 1", Lost, false)], 0);
        assert_eq!((s.state, s.count.as_str()), (LinkSign::Lost, "0 of 2 live"));
    }

    #[test]
    fn a_controller_with_no_connected_device_goes_by_the_count() {
        // The phone: every device alike.
        let s = link_summary(&[dev("A", Live, false), dev("B", Live, false)], 0);
        assert_eq!(
            (s.state, s.text.as_str(), s.name.as_str()),
            (LinkSign::Good, "2 of 2 live", "")
        );
        let s = link_summary(
            &[
                dev("A", Live, false),
                dev("B", Lost, false),
                dev("C", Live, false),
                dev("D", Live, false),
            ],
            0,
        );
        assert_eq!(
            (s.state, s.text.as_str(), s.spoken.as_str()),
            (LinkSign::Degraded, "3 of 4 live", "3 of 4 devices live")
        );
        let s = link_summary(&[dev("A", Lost, false), dev("B", Lost, false)], 0);
        assert_eq!((s.state, s.word), (LinkSign::Lost, "Lost"));
        let s = link_summary(&[dev("A", Connecting, false)], 0);
        assert_eq!(
            (s.state, s.text.as_str()),
            (LinkSign::Searching, "A \u{b7} Connecting")
        );
        let s = link_summary(&[dev("Laptop", Lost, false)], 0);
        assert_eq!(
            (s.text.as_str(), s.spoken.as_str()),
            ("Laptop \u{b7} Not reachable", "Laptop, Not reachable")
        );
    }

    #[test]
    fn a_name_is_passed_on_as_it_is_markup_and_all() {
        let name = "<b>Desk</b> & \"co\"";
        let s = link_summary(&[dev(name, Live, true)], 0);
        assert_eq!(s.name, name);
        assert_eq!(s.devices[0].name, name);
    }

    #[test]
    fn a_time_of_day_wraps_at_midnight_either_way() {
        assert_eq!(time_of_day(0, 0), "00:00");
        assert_eq!(time_of_day(0, -1), "23:59");
        assert_eq!(time_of_day(23 * 3_600_000 + 59 * 60_000, 1), "00:00");
    }
}

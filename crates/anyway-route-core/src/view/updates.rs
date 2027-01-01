// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

//! What a page says of versions: the newest one there is, as the engines know it
//! ([`crate::versions`]), and in which order the computers of a system are updated, with what to
//! type on each.
//!
//! **The order:** first those that send no Dante lines, then the chain from its end to its front,
//! so that the one that sends changes last and the next has the new version by then.

use std::cmp::Ordering;

use super::link::VERSION_SHOWN;
use super::version::compare;

/// A device as the page knows it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Computer {
    pub name: String,
    pub model: String,
    pub version: String,
    /// Its place in the chain that sends Dante lines, from 1 at the front; 0: in none.
    pub chain: u32,
    /// Its "Newest Version" (`Versions::facts`); empty: an engine from before it, or not read.
    pub facts: String,
    /// It answers now.
    pub live: bool,
}

impl Computer {
    fn fact(&self, key: &str) -> &str {
        self.facts
            .lines()
            .find_map(|l| l.strip_prefix(key)?.strip_prefix('='))
            .unwrap_or_default()
    }
}

/// One step: the computer, what runs there, and what to type.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Step {
    pub name: String,
    pub runs: String,
    /// What to type there; empty: see `note`.
    pub command: String,
    /// Where there is no command: what to do.
    pub note: &'static str,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Updates {
    /// The switch "Look for new versions" as the page's engine has it; None: that engine has none.
    pub on: Option<bool>,
    /// Under the switch.
    pub said: Vec<String>,
    /// "0.1.0-beta.6 is out. This system runs 0.1.0-beta.5."; "": nothing newer is known.
    pub out: String,
    /// The version `out` is of: a browser that pressed it away keeps it away for that one.
    pub newest: String,
    /// The computers to update, in order.
    pub steps: Vec<Step>,
    /// Over the steps.
    pub order: &'static str,
}

pub const SWITCH: &str = "Look for new versions";
const WHAT: &str =
    "One computer asks anyway.audio once a day. It sends nothing about you. Nothing is installed.";
/// The switch's tooltip.
pub const SEEN: &str = "The site sees an internet address and the time, as with any web page.";
const ORDER: &str = "Update order: one at a time, the next once this one is Live again. The sound of each stops for a few seconds.";
const INSTALLER: &str = "Installer: github.com/Anyway-Audio/anyway-route/releases";
const OLDER: &str =
    "Update its package; then `anyway-route status` there gives the restart command";

/// `all`: every device the page knows, the page's own engine first. `today`: days since 1970-01-01.
pub fn updates(all: &[Computer], today: u32) -> Updates {
    let Some(home) = all.first() else {
        return Updates::default();
    };
    let on = match home.fact("look") {
        "on" => Some(true),
        "off" => Some(false),
        _ => None,
    };
    let route: Vec<&Computer> = all
        .iter()
        .filter(|c| c.live && c.model == home.model)
        .collect();
    let later = |a: &str, b: &str| compare(a, b) == Some(Ordering::Greater);
    // What the page's engine knows; an old answer may be older than what runs here.
    let newest = home.fact("newest");
    let oldest = route
        .iter()
        .map(|c| c.version.as_str())
        .reduce(|a, b| if later(a, b) { b } else { a })
        .unwrap_or_default();
    let out = on == Some(true) && later(newest, oldest);

    let mut said = vec![WHAT.to_string()];
    if on == Some(true) {
        said.push(match newest {
            "" => "No answer yet.".into(),
            _ => asked(home, newest, today),
        });
        for c in &route {
            let name = &c.name;
            match c.fact("asks") {
                "set" => said.push(format!("{name} never asks: set on the computer.")),
                "curl" => said.push(format!("{name} can't ask: no curl on the computer.")),
                "build" => said.push(format!("{name} never asks: not a released version.")),
                _ => {}
            }
        }
    }

    let mut behind: Vec<&Computer> = all
        .iter()
        .filter(|c| c.live && is_behind(c, all, if out { newest } else { "" }, &home.model))
        .collect();
    // The end of the chain first; those in none before it. By name where that leaves it open.
    behind.sort_by_key(|c| {
        let from_end = u32::MAX - c.chain;
        ((c.chain != 0).then_some(from_end), c.name.to_lowercase())
    });
    let steps: Vec<Step> = behind.into_iter().map(step).collect();
    Updates {
        on,
        said,
        out: match out {
            true => format!("{newest} is out. This system runs {}.", cut(oldest)),
            false => String::new(),
        },
        newest: if out { newest.into() } else { String::new() },
        order: if steps.is_empty() { "" } else { ORDER },
        steps,
    }
}

fn is_behind(c: &Computer, all: &[Computer], newest: &str, model: &str) -> bool {
    let than = |v: &str| compare(&c.version, v) == Some(Ordering::Less);
    (c.model == *model && than(newest))
        || all
            .iter()
            .any(|o| o.live && o.model == c.model && than(&o.version))
}

fn step(c: &Computer) -> Step {
    let command = c.fact("update");
    Step {
        name: c.name.clone(),
        runs: cut(&c.version),
        command: command.into(),
        note: match (command, c.facts.is_empty()) {
            ("", true) => OLDER,
            ("", false) => INSTALLER,
            _ => "",
        },
    }
}

fn cut(version: &str) -> String {
    version.chars().take(VERSION_SHOWN).collect()
}

/// "Newest: 0.1.0-beta.6. Asked today by Studio A."
fn asked(home: &Computer, newest: &str, today: u32) -> String {
    let when = match home.fact("day").parse::<u32>() {
        Ok(day) if day >= today => "today".to_string(),
        Ok(day) if day + 1 == today => "yesterday".to_string(),
        Ok(day) => format!("{} days ago", today - day),
        Err(_) => return format!("Newest: {newest}."),
    };
    match home.fact("by") {
        "" => format!("Newest: {newest}. Asked {when}."),
        by => format!("Newest: {newest}. Asked {when} by {by}."),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const BETA_5: &str = "0.1.0-beta.5";
    const KNOWS: &str = "look=on\nasks=yes\nnewest=0.1.0-beta.6\nday=100\nby=Studio A";

    fn on(name: &str, version: &str, chain: u32, facts: &str) -> Computer {
        Computer {
            name: name.into(),
            model: "Anyway Route engine".into(),
            version: version.into(),
            chain,
            facts: facts.into(),
            live: true,
        }
    }
    fn names(u: &Updates) -> Vec<&str> {
        u.steps.iter().map(|s| s.name.as_str()).collect()
    }

    #[test]
    fn a_newer_version_is_said_with_who_asked_and_when() {
        let all = [on("Studio A", BETA_5, 0, KNOWS)];
        let u = updates(&all, 100);
        assert_eq!(u.on, Some(true));
        assert_eq!(u.out, "0.1.0-beta.6 is out. This system runs 0.1.0-beta.5.");
        assert_eq!(u.newest, "0.1.0-beta.6");
        assert_eq!(
            u.said,
            [WHAT, "Newest: 0.1.0-beta.6. Asked today by Studio A."]
        );
        assert!(updates(&all, 101).said[1].contains("Asked yesterday by"));
        assert!(updates(&all, 103).said[1].contains("Asked 3 days ago by"));
        assert_eq!(names(&u), ["Studio A"]);
        assert_eq!(u.steps[0].note, INSTALLER);
    }

    #[test]
    fn nothing_is_out_where_it_runs_already_or_the_switch_is_off() {
        let u = updates(&[on("A", "0.1.0-beta.6", 0, KNOWS)], 100);
        assert_eq!((u.out.as_str(), u.order, u.steps.len()), ("", "", 0));
        // A day-old answer beside a system just updated.
        assert_eq!(updates(&[on("A", "0.1.0-beta.10", 0, KNOWS)], 101).out, "");
        let off = KNOWS.replace("look=on", "look=off");
        let u = updates(&[on("A", BETA_5, 0, &off)], 100);
        assert_eq!((u.on, u.out.as_str()), (Some(false), ""));
        assert_eq!(u.said, [WHAT]);
        let u = updates(&[on("A", BETA_5, 0, "look=on\nasks=yes")], 100);
        assert_eq!(u.said, [WHAT, "No answer yet."]);
        // An engine from before all this.
        assert_eq!(updates(&[on("A", BETA_5, 0, "")], 100).on, None);
        assert_eq!(updates(&[], 100), Updates::default());
    }

    #[test]
    fn the_chain_is_updated_from_its_end_and_who_sends_comes_last() {
        let apt = "look=on\nasks=set\nupdate=sudo apt";
        let all = [
            on("Main", BETA_5, 1, KNOWS),
            on("Third", BETA_5, 3, apt),
            on("Second", BETA_5, 2, ""),
            on("stage", BETA_5, 0, apt),
            on("Booth", BETA_5, 0, apt),
            on("New", "0.1.0-beta.6", 4, apt),
            Computer {
                live: false,
                ..on("Gone", BETA_5, 0, apt)
            },
        ];
        let u = updates(&all, 100);
        assert_eq!(names(&u), ["Booth", "stage", "Third", "Second", "Main"]);
        assert_eq!(u.steps[0].command, "sudo apt");
        assert_eq!((u.steps[3].command.as_str(), u.steps[3].note), ("", OLDER));
        assert_eq!(u.order, ORDER);
        assert!(u
            .said
            .contains(&"Third never asks: set on the computer.".into()));
        assert!(!u.said.iter().any(|s| s.starts_with("Gone")));
        // Only behind one another, nobody having asked: the same list.
        let quiet = all.clone().map(|c| Computer {
            facts: String::new(),
            ..c
        });
        assert_eq!(names(&updates(&quiet, 100)), names(&u));
        // Another maker's model is held against its own only.
        let mut clock = on("Clock", BETA_5, 0, "");
        clock.model = "Anyway Clock".into();
        let two = [on("A", BETA_5, 0, KNOWS), clock];
        assert_eq!(names(&updates(&two, 100)), ["A"]);
    }
}

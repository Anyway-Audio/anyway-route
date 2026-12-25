// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

//! What the apps say of the engines watched, in one place, so that phone and desktop say the
//! same. Few plain words, nothing that is not known: a connection that is gone says nothing of
//! the engine's sound.

use anyway_route_core::view::isolated;

use crate::history::{Event, EventKind};

/// The app's name.
pub const APP: &str = "Anyway";
/// The tray's and the menu's last entry.
pub const QUIT: &str = "Quit: alerts stop, audio goes on";
/// The list of engines while it is empty.
pub const NONE_YET: &str = "No engine found yet";
/// The field an address is typed in.
pub const ADDRESS_OF: &str = "Address of an engine";
/// Beside the name of an engine that runs on this computer.
pub const HERE: &str = "this computer";
/// The page of an engine that answers, but that the window cannot open.
pub const PAGE_STUCK: &str = "This engine's page does not open";
/// What a press held back outside the matrix says (the matrix: `view::PRESS_MOVED`).
pub const PAGE_MOVED: &str = "The page moved as you pressed. Nothing changed; press again.";
/// The window was closed on a desktop with no tray: a notification's title and body.
pub const GOES_ON: (&str, &str) = (
    "Anyway goes on watching",
    "This desktop has no tray, so the window is minimized. To stop, use File, Quit.",
);
/// While no engine has been found.
pub const LOOKING: &str = "Looking for engines";
/// Under it.
pub const LOOKING_LINES: [&str; 2] = [
    "None has answered yet on this network.",
    "If you know its address, type it.",
];
/// Engines are there and none is chosen.
pub const CHOOSE: &str = "Choose an engine";
/// Under what does not answer.
pub const TRIED_AGAIN: &str = "It is tried again by itself.";
/// Likewise.
pub const SOUND_UNKNOWN: &str = "Whether its sound goes on is not known from here.";
/// An engine with nothing to see to.
pub const OK: &str = "ok";
/// An engine kept from before, or typed, that has not answered since the app started.
pub const NOT_YET: &str = "has not answered yet";
/// An engine whose address another device has now.
pub const ANOTHER: &str = "another device answers at its address";
/// A second copy of the app on the same folder.
pub const SECOND: &str =
    "Anyway is running a second time: this one keeps nothing of what it sees or is told.";
/// Why nothing is kept, when a write does not end.
pub const DISK_HANGS: &str = "the disk does not answer";
/// The most characters of an alert's text shown.
pub const TEXT_MOST: usize = 200;
/// Every engine went within a few seconds.
pub const ALL_GONE: &str = "No engine answers any more";
/// Why nothing was watched.
pub const GAP_ASLEEP: &str = "This computer slept, or held the app up.";
pub const GAP_CLOSED: &str = "The app was closed.";
pub const GAP_NETWORK: &str = "This computer was off the network.";
/// This computer has no network now.
pub const NO_NETWORK: &str = "This computer is off the network.";
/// Under an engine whose page has not answered.
pub const PAGE_LINES: [&str; 2] = [
    "The engine itself answers, and it is watched.",
    "Its page is tried again by itself.",
];
/// Under an engine that serves no page.
pub const NO_PAGE_LINES: [&str; 2] = [
    "It answers, and it is watched.",
    "It was started without its page, or its version has none.",
];
/// Lets go of every engine that does not answer: what opens the question.
pub const FORGET_LOST: &str = "Forget those that do not answer";
/// Yes to [`forget_ask`], and beside one engine that does not answer.
pub const FORGET: &str = "Forget";
/// No to [`forget_ask`].
pub const KEEP: &str = "Keep";
/// The question before `n` engines that do not answer are let go of.
pub fn forget_ask(n: usize) -> String {
    match n {
        1 => "Forget 1 engine that does not answer?".to_string(),
        n => format!("Forget {n} engines that do not answer?"),
    }
}
/// An address nobody can type.
pub const TYPE_ADDRESS: &str = "Type an address or a name, for example 192.0.2.10";

/// A time of day where the person is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LocalTime {
    pub year: i32,
    /// From 1.
    pub month: u32,
    pub day: u32,
    /// From 0, Sunday.
    pub weekday: u32,
    pub hour: u32,
    pub minute: u32,
    /// How far ahead of UTC the clock is then, in minutes.
    pub offset_min: i32,
}

/// Seconds since 1970 as the person's clock shows them. The system's, given by the app's
/// object: a phone has its own way to ask.
pub type LocalClock = std::sync::Arc<dyn Fn(u64) -> LocalTime + Send + Sync>;

const DAYS: [&str; 7] = ["Sun", "Mon", "Tue", "Wed", "Thu", "Fri", "Sat"];
const MONTHS: [&str; 12] = [
    "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
];

/// `at` as it is said at `now` (both seconds since 1970): "14:05", with the day when it is not
/// today's, with the year when it is not this one.
pub fn time(clock: &LocalClock, at: u64, now: u64) -> String {
    let (t, today) = (clock(at), clock(now));
    let hour = format!("{:02}:{:02}", t.hour, t.minute);
    if (t.year, t.month, t.day) == (today.year, today.month, today.day) {
        return hour;
    }
    let day = DAYS[t.weekday as usize % 7];
    let month = MONTHS[(t.month as usize).saturating_sub(1) % 12];
    let year = if t.year == today.year {
        String::new()
    } else {
        format!(" {}", t.year)
    };
    format!("{day} {} {month}{year} {hour}", t.day)
}

/// How long, roughly: "40 s", "3 min", "2 h 5 min", "3 days".
pub fn long(ms: u64) -> String {
    let s = ms / 1000;
    match s {
        0..=89 => format!("{s} s"),
        90..=5_399 => format!("{} min", (s + 30) / 60),
        5_400..=172_799 => {
            let min = (s + 30) / 60;
            match min % 60 {
                0 => format!("{} h", min / 60),
                m => format!("{} h {m} min", min / 60),
            }
        }
        _ => format!("{} days", s / 86_400),
    }
}

/// Under [`ALL_GONE`], of `n` engines; `before`: others did not answer before that.
pub fn all_gone(n: usize, before: bool) -> String {
    let which = if before { " that still answered" } else { "" };
    format!("All {n}{which} went at once: this computer's own connection may be gone.")
}

/// So many records of the history are not in it: one device made too many.
pub fn left_out(n: usize) -> String {
    let records = if n == 1 { "record" } else { "records" };
    format!("{n} more {records} of it within an hour, left out here")
}

/// Likewise: the disk took none for a time.
pub fn left_unwritten(n: usize) -> String {
    let records = if n == 1 { "record" } else { "records" };
    format!("{n} {records} before this could not be written")
}

/// The app cannot start: reading its folder does not end.
pub fn folder_hangs(dir: &str) -> String {
    format!("The app cannot start: {DISK_HANGS}: {dir}")
}

/// When nothing was watched, from and to in seconds since 1970, and why.
///
/// Where the clock was set for summer time in between, both say which time they are in: "from
/// 01:30 to 01:10" would be read as nonsense. All are times of the zone the computer is in now,
/// also when it was in another then: what the person's own clock would have shown here.
pub fn gap(clock: &LocalClock, from: u64, to: u64, now: u64, why: &str) -> String {
    let (a, b) = (clock(from).offset_min, clock(to).offset_min);
    let zone = |offset| {
        if a == b {
            String::new()
        } else {
            utc_offset(offset)
        }
    };
    let from = time(clock, from, now) + &zone(a);
    let to = time(clock, to, now) + &zone(b);
    format!("Nothing was watched from {from} to {to}. {why}")
}

/// " (UTC-4)", " (UTC+5:30)".
fn utc_offset(min: i32) -> String {
    let (sign, min) = (if min < 0 { '-' } else { '+' }, min.unsigned_abs());
    match min % 60 {
        0 => format!(" (UTC{sign}{})", min / 60),
        m => format!(" (UTC{sign}{}:{m:02})", min / 60),
    }
}

/// The most characters of a name shown: what stands after it stays readable.
pub const NAME_MOST: usize = 40;

/// Text from the network as it is shown everywhere: one line, nothing in it that hides or turns
/// what is around it, at most `most` characters (then "…").
pub fn clean(text: &str, most: usize) -> String {
    let hides = |c: char| {
        c.is_control()
            || matches!(c, '\u{061c}' | '\u{200b}' | '\u{200e}' | '\u{200f}' | '\u{2028}'..='\u{202e}' | '\u{2060}'..='\u{206f}' | '\u{feff}')
    };
    let spaced = text
        .chars()
        .map(|c| if c.is_whitespace() { ' ' } else { c });
    let shown: String = spaced.filter(|c| !hides(*c)).collect();
    let shown = shown.trim();
    if shown.chars().count() <= most {
        return shown.to_string();
    }
    let cut: String = shown.chars().take(most.saturating_sub(1)).collect();
    format!("{}…", cut.trim_end())
}

/// A name from the network as it is shown: cleaned, or "(no name)".
pub fn name(text: &str) -> String {
    match clean(text, NAME_MOST) {
        shown if shown.is_empty() => "(no name)".to_string(),
        shown => shown,
    }
}

/// A name and where: "Desk at 192.0.2.10".
pub fn name_at(who: &str, at: &str) -> String {
    let at = at.strip_suffix(":65000").unwrap_or(at);
    format!("{} at {at}", name(who))
}

/// [`name_at`] where a name alone would do but two have it: no longer than a name may be.
pub fn name_apart(who: &str, at: &str) -> String {
    let at = at.strip_suffix(":65000").unwrap_or(at);
    match NAME_MOST.checked_sub(at.chars().count() + 4) {
        Some(room) if room >= 8 => match clean(who, room) {
            who if who.is_empty() => name(who.as_str()),
            who => format!("{who} at {at}"),
        },
        _ => name(who),
    }
}

/// What an engine says of others that state its device ID.
pub fn same_id(others: &[String]) -> String {
    match others {
        [one] => format!("{one} states the same device ID"),
        many => format!("{} others state the same device ID", many.len()),
    }
}

/// What one of two says that state one device ID and one name, and not whether they are one.
pub fn maybe_same(other: &str) -> String {
    format!("states the device ID of {other}: the same engine at another address, or a second one")
}

/// An engine that answered and does not any more.
pub fn lost(who: &str) -> String {
    format!("{} does not answer", isolated(&name(who)))
}

/// The engine chosen, at another address than it was.
pub fn now_at(who: &str, at: &str) -> String {
    format!("{} now", name_at(who, at))
}

/// Under it.
pub fn was_at(at: &str) -> String {
    let at = at.strip_suffix(":65000").unwrap_or(at);
    format!("It was at {at}. It was started again, or it is another with its device ID.")
}

/// Who answered at an address a person typed.
pub fn answered(who: &str, at: &str) -> String {
    format!("{} answered at {at}.", name(who))
}

/// Somebody answers where none was known.
pub fn answers_here(who: &str, at: &str) -> String {
    format!("{} answers at {at}", name(who))
}

/// What answers at an address typed is another kind of device.
pub fn no_engine(who: &str, at: &str) -> String {
    format!("{} is no Anyway engine", name_at(who, at))
}

/// An alert's `text` with what it is `about`, unless it says that itself.
pub fn alert(about: &str, text: &str) -> String {
    match about.is_empty() || text.contains(about) {
        true => text.to_string(),
        false => format!("{}: {text}", name(about)),
    }
}

/// The button that takes a device.
pub fn use_it(name: &str) -> String {
    format!("Use {}", isolated(&self::name(name)))
}

/// Another device answers where one the person chose was to be.
pub fn other_here(at: &str) -> String {
    format!("Another device answers at {at}")
}

/// Which: `was` is the one that did before.
pub fn other_who(name: &str, was: Option<&String>) -> String {
    match was {
        Some(was) => format!("It is {}; it was {was}.", isolated(&self::name(name))),
        None => format!("It is {}.", isolated(&self::name(name))),
    }
}

/// The disk took nothing: `why`, in the system's words.
pub fn not_kept(why: &str) -> String {
    format!("What is seen cannot be kept on this computer's disk ({why}).")
}

/// A record of the history in a sentence, without its time ([`time`] of `at / 1000`).
pub fn event(clock: &LocalClock, e: &Event, now: u64) -> String {
    let who = name(&e.name);
    let text = clean(&e.text, TEXT_MOST);
    match e.kind {
        EventKind::Found => format!("{who} was found"),
        EventKind::Lost => format!("{who} does not answer"),
        EventKind::AllLost => format!("{ALL_GONE}. {text}"),
        EventKind::Back => format!("{who} is back {text}"),
        EventKind::Unsteady => format!("{who} comes and goes"),
        EventKind::Steady => format!("{who} stays; {text}"),
        EventKind::Attention => format!("{who}: {text}"),
        EventKind::Settled => format!("{who}: over: {text}"),
        EventKind::Gap => gap(clock, e.from / 1000, e.at / 1000, now, &text),
        EventKind::ClockSet => text,
        EventKind::Dropped => format!("{who} left the list, which was full"),
        EventKind::LeftOut if e.name.is_empty() => text,
        EventKind::LeftOut | EventKind::Other => [who, text].join(": "),
    }
}

/// `n` engines in words.
pub fn engines(n: usize) -> String {
    match n {
        1 => "1 engine".to_string(),
        n => format!("{n} engines"),
    }
}

/// The names of several: three at most, and how many more. For a notification: plain text, with
/// no mark in it that a system would show as a box.
pub fn names(of: &[String]) -> String {
    const MOST: usize = 3;
    let said: Vec<String> = of.iter().take(MOST).map(|n| name(n)).collect();
    let said = said.join(", ");
    match of.len().saturating_sub(MOST) {
        0 => said,
        more => format!("{said} and {more} more"),
    }
}

/// All engines in a line: `off` of them do not answer, `ill` of the others need attention.
pub fn summary(all: usize, off: usize, ill: usize) -> String {
    if all == 0 {
        return LOOKING.to_string();
    }
    let mut said = vec![engines(all)];
    match off {
        0 => {}
        1 => said.push("1 does not answer".to_string()),
        n => said.push(format!("{n} do not answer")),
    }
    match ill {
        0 => {}
        1 => said.push("1 needs attention".to_string()),
        n => said.push(format!("{n} need attention")),
    }
    if off + ill == 0 {
        said.push(if all == 1 { "well" } else { "all well" }.to_string());
    }
    said.join(", ")
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// A clock in UTC, for tests.
    pub(crate) fn utc() -> LocalClock {
        std::sync::Arc::new(crate::local_time::utc)
    }

    /// New York at the end of summer time: four hours behind UTC until 2026-11-01 06:00 UTC,
    /// five from then.
    fn new_york() -> LocalClock {
        std::sync::Arc::new(|at| {
            let offset_min = if at < 1_793_512_800 { -240 } else { -300 };
            LocalTime {
                offset_min,
                ..crate::local_time::utc(at - offset_min.unsigned_abs() as u64 * 60)
            }
        })
    }

    /// 2026-12-25 14:05 UTC.
    pub(crate) const NOW: u64 = 1_798_207_500;

    #[test]
    fn a_time_says_its_day_only_when_it_is_another() {
        let c = utc();
        assert_eq!(time(&c, NOW, NOW), "14:05");
        assert_eq!(time(&c, NOW - 86_400, NOW), "Thu 24 Dec 14:05");
        assert_eq!(time(&c, NOW - 365 * 86_400, NOW), "Thu 25 Dec 2025 14:05");
    }

    #[test]
    fn a_gap_says_from_when_to_when_and_why() {
        assert_eq!(
            gap(&utc(), NOW - 15 * 3_600, NOW - 60, NOW, GAP_ASLEEP),
            "Nothing was watched from Thu 24 Dec 23:05 to 14:04. This computer slept, or held the app up."
        );
    }

    /// The night the clock is set back: asleep from 01:30 to 01:10, as the clock shows it.
    #[test]
    fn a_gap_over_the_end_of_summer_time_says_which_time_it_means() {
        let (from, to) = (1_793_511_000, 1_793_513_400);
        assert_eq!(
            gap(&new_york(), from, to, to + 60, GAP_ASLEEP),
            "Nothing was watched from 01:30 (UTC-4) to 01:10 (UTC-5). This computer slept, or held the app up."
        );
        // Not when it lies on one side.
        assert_eq!(
            gap(&new_york(), to, to + 3_600, to + 3_600, GAP_ASLEEP),
            "Nothing was watched from 01:10 to 02:10. This computer slept, or held the app up."
        );
        assert_eq!(utc_offset(330), " (UTC+5:30)");
    }

    /// The history keeps moments, not times of day: a laptop that has travelled says them in
    /// the zone it is in now, the days that belong to them too.
    #[test]
    fn a_laptop_that_travels_says_the_same_moment_in_the_zone_it_is_in() {
        let zone = |min: i32| -> LocalClock {
            std::sync::Arc::new(move |at: u64| LocalTime {
                offset_min: min,
                ..crate::local_time::utc(at.saturating_add_signed(i64::from(min) * 60))
            })
        };
        let at = NOW - 6 * 3_600;
        assert_eq!(time(&zone(60), at, NOW), "09:05");
        assert_eq!(time(&zone(-300), at, NOW), "03:05");
        assert_eq!(time(&zone(-600), at, NOW), "Thu 24 Dec 22:05");
    }

    #[test]
    fn a_record_of_the_history_is_a_sentence() {
        let said = |kind, text: &str| {
            let e = Event {
                at: NOW * 1000,
                from: (NOW - 3_600) * 1000,
                kind,
                engine: "x".into(),
                name: "Desk\u{202e}".into(),
                text: text.into(),
            };
            event(&utc(), &e, NOW)
        };
        assert_eq!(said(EventKind::Lost, ""), "Desk does not answer");
        assert_eq!(
            said(EventKind::Back, "after 3 min"),
            "Desk is back after 3 min"
        );
        assert_eq!(said(EventKind::Attention, "late\n"), "Desk: late");
        assert_eq!(
            said(EventKind::Gap, GAP_CLOSED),
            "Nothing was watched from 13:05 to 14:05. The app was closed."
        );
    }

    #[test]
    fn how_long_is_said_roughly() {
        let said = |s: u64| long(s * 1000);
        assert_eq!(said(40), "40 s");
        assert_eq!(said(180), "3 min");
        assert_eq!(said(7_500), "2 h 5 min");
        assert_eq!(said(7_200), "2 h");
        assert_eq!(said(3 * 86_400), "3 days");
    }

    #[test]
    fn the_summary_says_what_is_wrong_or_that_all_is_well() {
        assert_eq!(summary(0, 0, 0), "Looking for engines");
        assert_eq!(summary(1, 0, 0), "1 engine, well");
        assert_eq!(summary(3, 0, 0), "3 engines, all well");
        assert_eq!(summary(3, 1, 0), "3 engines, 1 does not answer");
        assert_eq!(
            summary(9, 2, 3),
            "9 engines, 2 do not answer, 3 need attention"
        );
    }

    #[test]
    fn the_question_before_forgetting_says_how_many() {
        assert_eq!(forget_ask(1), "Forget 1 engine that does not answer?");
        assert_eq!(forget_ask(3), "Forget 3 engines that do not answer?");
    }

    #[test]
    fn two_of_one_name_are_told_apart_by_their_address() {
        assert_eq!(name_apart("Desk", "192.0.2.10:65000"), "Desk at 192.0.2.10");
        let long = name_apart(&"D".repeat(90), "192.0.2.10:65001");
        assert!(long.ends_with("… at 192.0.2.10:65001"), "{long}");
        assert_eq!(name(&long), long, "it is a name still");
        let v6 = "[2001:db8:1111:2222:3333:4444:5555:6666]:65000";
        assert_eq!(name_apart("Desk", v6), "Desk");
    }

    #[test]
    fn at_most_three_names_are_said() {
        let of = |n: usize| -> Vec<String> { (0..n).map(|i| format!("E{i}")).collect() };
        let plain = |s: String| s.replace(['\u{2068}', '\u{2069}'], "");
        assert_eq!(plain(names(&of(5))), "E0, E1, E2 and 2 more");
        assert!(plain(names(&of(2))).contains("E1"));
    }
}

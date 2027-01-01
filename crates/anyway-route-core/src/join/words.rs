// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

//! What is said of two networks that are joined, or about to be: facts under labels. A clock is named by
//! its PTP identity; the page puts the device's name in its place where it knows one.

use super::{FaultKind, Row};

/// The names of the two networks and of this computer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Names<'a> {
    pub home: &'a str,
    pub other: &'a str,
    pub computer: &'a str,
}

/// A time as a person reads it: "3.2 s", "0.4 ms".
pub fn span(ns: i64) -> String {
    let ms = ns.unsigned_abs() as f64 / 1e6;
    match ms {
        ms if ms >= 86_400_000.0 => format!("{:.0} days", ms / 86_400_000.0),
        ms if ms >= 3_600_000.0 => format!("{:.1} h", ms / 3_600_000.0),
        ms if ms >= 999.5 => format!("{:.1} s", ms / 1_000.0),
        ms if ms >= 9.95 => format!("{ms:.0} ms"),
        ms if ms >= 0.1 => format!("{ms:.1} ms"),
        _ => "less than 0.1 ms".into(),
    }
}

/// "3.2 s ahead", "0.4 ms behind".
pub fn apart(ns: i64) -> String {
    let way = match ns.signum() {
        _ if ns.unsigned_abs() < 100_000 => "apart",
        -1 => "behind",
        _ => "ahead",
    };
    format!("{} {way}", span(ns))
}

/// A text that begins with a network no one has named yet.
pub fn sentence(text: &str) -> String {
    let mut all = text.chars();
    let first = all.next().map(|c| c.to_uppercase().to_string());
    first.unwrap_or_default() + all.as_str()
}

/// The most that passes without a jump.
pub const SMALL_NS: i64 = 1_000_000;

/// Whose time the other network would follow.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Winner {
    /// Home's, or that of a network with no clock: this computer's.
    Home,
    /// The other network's own clock: home's has to be the primary one first.
    Other,
    /// Both have one grandmaster already.
    Same,
    /// Both ports are in one network.
    OneNetwork,
}

/// What the look knows so far.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Look<'a> {
    pub names: Names<'a>,
    pub done: bool,
    /// The clock that leads at home; None: none is heard, and this computer leads.
    pub home: Option<String>,
    /// That clock is this computer's own.
    pub own: bool,
    pub other: Option<String>,
    /// The PTP domains, where they differ: home's, the other's.
    pub domains: Option<(u8, u8)>,
    pub winner: Winner,
    /// How far the other network's time moves.
    pub jump_ns: Option<i64>,
}

impl Look<'_> {
    /// Why it cannot be joined; empty: it can.
    pub fn why_not(&self) -> String {
        let n = &self.names;
        if let Some((home, other)) = self.domains {
            return format!(
                "{} uses PTP domain {home}, {} domain {other}. One domain for both is needed",
                n.home, n.other
            );
        }
        match self.winner {
            Winner::OneNetwork => "Both ports are in one network".into(),
            _ if !self.done => "Looking for clocks and streams".into(),
            Winner::Other => format!(
                "{}’s clock would win against {}’s; {}’s has to be the primary clock first",
                n.other, n.home, n.home
            ),
            _ => String::new(),
        }
    }

    /// Whether nothing jumps.
    pub fn is_small(&self) -> bool {
        self.winner == Winner::Same
            || self.other.is_none()
            || self.jump_ns.is_some_and(|ns| ns.abs() <= SMALL_NS)
    }

    /// What a join does.
    pub fn then(&self) -> Vec<Row> {
        let n = &self.names;
        let clock = match (&self.winner, &self.home) {
            (Winner::Same, _) => "Both run on one clock already. Only sound is joined".into(),
            (_, Some(clock)) if !self.own => format!(
                "{} gets the time of {clock}, through {}",
                n.other, n.computer
            ),
            _ => format!("{} gets the time of {}", n.other, n.computer),
        };
        let now = match (self.jump_ns, &self.other) {
            _ if self.winner == Winner::Same => "No change".into(),
            (_, None) => format!("No clock in {}: nothing jumps", n.other),
            (Some(ns), _) if ns.abs() <= SMALL_NS => {
                format!("Time in {} moves by {}, slowly", n.other, span(ns))
            }
            (Some(ns), _) => jumps(n.other, Some(ns)),
            (None, _) => jumps(n.other, None),
        };
        vec![
            Row::new("Clock", clock),
            Row::new("Now", now),
            Row::new(
                "Sound",
                format!("Anyone in {} can bring sound over from {}", n.home, n.other),
            ),
            Row::new(
                "",
                format!("Nothing in {} can be changed from here", n.other),
            ),
        ]
    }
}

fn jumps(other: &str, ns: Option<i64>) -> String {
    let by = match ns {
        Some(ns) => format!("by {}", span(ns)),
        None => "by an unknown amount".into(),
    };
    format!("Time in {other} jumps {by}. Sound there may stop for up to 2 s")
}

/// What the clock for the other network does, and why.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Clock {
    /// The engine has no clock running now.
    NoClock,
    /// No interface is in the other network's subnet.
    NoPort,
    /// The interface is in another subnet than it was.
    OtherSubnet(String),
    /// It could not be started.
    Refused(String),
    NoCable,
    Listening,
    HomeHasNoTime,
    NotProven,
    HomesTime,
    OwnTime,
    HomeLost,
    HomeJumped(i64),
    StepHeld,
    HomeNotKnown,
    Circle,
    Better(String),
    Same(String),
    FalseName(String),
    Wireless,
    OneNetwork,
    OtherDomain(u8),
    Asked,
    Hangs,
    Ended,
    /// What a later Anyway Stream says.
    Unknown(String),
}

impl Clock {
    /// Whether both networks are known to be the two that were joined, and run on one time: only then is
    /// anything brought over.
    pub fn carries(&self) -> bool {
        use Clock::*;
        matches!(
            self,
            HomesTime | OwnTime | Same(_) | HomeLost | HomeJumped(_) | StepHeld
        )
    }

    /// What is wrong, for an alert: the kind, a few words after the other network's name, and what the
    /// alert says after it. Not what is wrong with the clock at home: that has alerts of its own.
    pub fn fault(&self, n: &Names, port: &str) -> Option<(FaultKind, String, String)> {
        use Clock::*;
        let silent = format!("Sound from {} is silent", n.other);
        let (kind, text) = match self {
            NoCable => (FaultKind::Cable, "no cable".to_string()),
            NoPort => (FaultKind::Cable, "no port".to_string()),
            Better(who) | FalseName(who) => (FaultKind::Clock, format!("{who} leads")),
            NoClock | Listening | HomeHasNoTime | NotProven | HomesTime | OwnTime | HomeLost
            | Same(_) | Ended => return None,
            HomeJumped(_) | StepHeld => (FaultKind::Time, "old time".to_string()),
            Asked => (FaultKind::Time, "waiting for an answer".to_string()),
            _ => (FaultKind::Time, "time not followed".to_string()),
        };
        let detail = match kind {
            FaultKind::Cable => format!("port {port}. {silent}"),
            FaultKind::Clock => format!("{text}. {silent}"),
            FaultKind::Time => self.say(n, None).0,
        };
        Some((kind, text, detail))
    }

    /// The fact, and whether something is wrong. `leader`: who leads at home.
    pub fn say(&self, n: &Names, leader: Option<&str>) -> (String, bool) {
        let (home, other, computer) = (n.home, n.other, n.computer);
        let silent = format!("Sound from {other} is silent");
        let (text, bad) = match self {
            Clock::NoClock => ("PTP clock not running".into(), true),
            Clock::NoPort => (format!("No port in {other}. {silent}"), true),
            Clock::OtherSubnet(now) => (
                format!("The port is now in {now}. {other} is not joined"),
                true,
            ),
            Clock::Refused(why) => (format!("Not joined: {why}"), true),
            Clock::NoCable => (format!("No cable. {silent}"), true),
            Clock::Listening => ("Listening for clocks".into(), false),
            Clock::HomeHasNoTime => (format!("Waiting for the clock of {home}"), true),
            Clock::NotProven => (format!("Waiting for a steady clock in {home}"), false),
            Clock::HomesTime => {
                let of = leader.map_or(home.to_string(), str::to_string);
                (format!("Time of {of}, through {computer}"), false)
            }
            Clock::OwnTime => (format!("Time of {computer}"), false),
            Clock::HomeLost => (
                format!("Clock of {home} lost. {computer} keeps the time in {other}"),
                true,
            ),
            Clock::HomeJumped(ns) => (
                format!(
                    "Time in {home} jumped by {}. {other} keeps the old time",
                    span(*ns)
                ),
                true,
            ),
            Clock::StepHeld => (
                format!("Time step in {home} held back. {other} keeps the old time"),
                true,
            ),
            Clock::HomeNotKnown => (
                format!("Clock of {home} is none that was seen there before. {silent}"),
                true,
            ),
            Clock::Circle => (
                format!("Time runs in a circle. {computer} stopped passing it on"),
                true,
            ),
            Clock::Better(who) => (format!("{who} leads. {silent}"), true),
            Clock::Same(who) => (format!("Time of {home}, through {who}"), false),
            Clock::FalseName(who) => (
                format!("{who} gives another time under the name of {home}’s clock. {silent}"),
                true,
            ),
            Clock::Wireless => (
                "Wi-Fi cannot pass the clock on: a cable is needed".into(),
                true,
            ),
            Clock::OneNetwork => ("Both ports are in one network".into(), true),
            Clock::OtherDomain(d) => (
                format!("The clocks there are in PTP domain {d}. {silent}"),
                true,
            ),
            Clock::Asked => (format!("Waiting for an answer. {silent}"), true),
            Clock::Hangs => ("The clock for it stands still".into(), true),
            Clock::Ended => ("Ended".into(), false),
            Clock::Unknown(what) => (what.clone(), true),
        };
        (text, bad)
    }
}

/// What a person is asked while two networks are joined.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Ask {
    HomeWouldLose(String),
    /// By how much, and whether it is doubted for another reason than its size.
    Jump(Option<i64>, Option<Doubt>),
    OtherNotKnown,
    HomeNotKnown,
    PassesTimeOn(String),
    NameTaken,
    Unknown(String),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Doubt {
    Worse,
    Again,
}

impl Ask {
    /// The question's facts, and what the button says.
    pub fn say(&self, n: &Names) -> (String, String) {
        let (home, other) = (n.home, n.other);
        let (text, yes) = match self {
            Ask::HomeWouldLose(who) => (
                format!("{who} in {other} wins against the clock of {home}."),
                "Look again",
            ),
            Ask::Jump(ns, doubt) => {
                let why = match doubt {
                    Some(Doubt::Worse) => format!("The clock of {home} came back worse than it was. "),
                    Some(Doubt::Again) => format!("Third jump of the time in {home} within 10 minutes. "),
                    None => String::new(),
                };
                (format!("{why}{}.", jumps(other, *ns)), "Join again")
            }
            Ask::OtherNotKnown => (
                format!("No clock or device seen in {other} before is there. The network at this port may be another one."),
                "It is the same network",
            ),
            Ask::HomeNotKnown => (
                format!("No clock seen in {home} before is there. This network may be another one."),
                "It is the same network",
            ),
            Ask::PassesTimeOn(who) => (
                format!("{who} passes another network’s time on in {other}."),
                "Take its place",
            ),
            Ask::NameTaken => (
                "Another device uses the PTP identity of this computer.".into(),
                "Look again",
            ),
            Ask::Unknown(what) => (what.clone(), "Yes"),
        };
        (text, yes.to_string())
    }
}

/// Why a stream cannot be brought over; None: it can.
pub fn cannot_cross(rate: u32, ptp: bool, passed_on: bool) -> Option<&'static str> {
    match () {
        () if passed_on => Some("came from another network already"),
        () if rate != 48_000 => Some("not at 48 kHz"),
        () if !ptp => Some("not timed by PTP"),
        () => None,
    }
}

/// How a stream brought over does.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Carried {
    /// The networks are not on one time, or not known.
    Resting,
    Begins,
    /// So many packets' worth of audio came too late, or never, in the last minute.
    Plays {
        late: u64,
        lost: u64,
    },
    /// Not announced, and since when it is (as a person reads it).
    NotThere,
    OtherDevice(String),
    /// It is announced, and no packet comes.
    Silent,
    OtherClock,
    Cannot(String),
    Fault(String),
}

impl Carried {
    pub fn say(&self, other: &str) -> (String, bool) {
        match self {
            Carried::Resting => (format!("{other} is not joined: silent"), true),
            Carried::Begins => ("Begins".into(), false),
            Carried::Plays { late: 0, lost: 0 } => ("Playing, 8 ms later".into(), false),
            Carried::Plays { late, lost } => (
                format!("Playing, 8 ms later · last minute: {late} ms too late, {lost} ms lost"),
                true,
            ),
            Carried::NotThere => (format!("Not found in {other}: silent"), true),
            Carried::OtherDevice(from) => {
                (format!("Another device sends it: {from}. Silent"), true)
            }
            Carried::Silent => ("No packets: silent".into(), true),
            Carried::OtherClock => ("On another clock: silent".into(), true),
            Carried::Cannot(why) => (format!("Silent: {why}"), true),
            Carried::Fault(why) => (why.clone(), true),
        }
    }
}

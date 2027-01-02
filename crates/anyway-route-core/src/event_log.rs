// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

//! The event log: a bounded ring of typed, timestamped events (route changes and who made
//! them, changes of the PTP leader, alerts raised and cleared, the engine's start and stop),
//! newest kept. Unlike the history (words for people, one line each), each event has a kind a
//! program can act on, so that later work (scenes, secure control, support reports) builds on
//! it rather than on parsing lines.
//!
//! **Versioned.** The kinds are numbered on the wire (the extension's GetEvents); the set of
//! numbers is [`EVENT_LOG_VERSION`]. A later version only adds kinds (and new `Route` changes),
//! never renumbers or reuses one, so a reader that meets a number it does not know shows the
//! event's text and goes on. Version 1:
//!
//! | Kind | Number | Endpoint | Source | Text (for people) |
//! |---|---|---|---|---|
//! | engine started | 1 | 0 | `engine` | `engine started, version ...` |
//! | engine stopping | 2 | 0 | `engine` | `engine stopping` |
//! | route changed | 3 | the subscription or send | who made it (below) | `subscription "Desk": added`, and so on ([`RouteChange`]) |
//! | leader changed | 4 | 0 | `engine` | `PTP leader changed from <identity> to <identity>` |
//! | alert raised | 5 | the alert's | `engine` | `alert: <the alert's text>` |
//! | alert cleared | 6 | the alert's | `engine` | `alert cleared: <the alert's text>` |
//!
//! Version 2 adds:
//!
//! | Kind | Number | Endpoint | Source | Text (for people) |
//! |---|---|---|---|---|
//! | clock role set | 7 | 0 | who made it | `clock role set to pinned primary (priority1 1), was automatic (by quality)` |
//!
//! Version 3 adds what the engine's PTP clock told of (Anyway Stream's events; ER 1009 5.4, 5.5,
//! 5.12, 5.13), each also an alert:
//!
//! | Kind | Number | Endpoint | Source | Text (for people) |
//! |---|---|---|---|---|
//! | leader contested | 8 | 0 | `engine` | `PTP leader contested: another host sends as it: <port identity>: ...` |
//! | leader stepped | 9 | 0 | `engine` | `PTP leader's time jumped: by <ms> ms, same leader <identity>` |
//! | path delay jumped | 10 | 0 | `engine` | `PTP path delay jumped: <µs> µs to <µs> µs, leader <identity>` |
//!
//! **Sources** ([`Source`]) say how a change came: `aes70` (a controller over AES70, the routing
//! page among them), `patch-file` (read from the patch file at start), `engine` (the engine's
//! own doing). Each event also keeps who made it ([`LogEvent::who`], the device core's
//! structured Source): for `aes70`, the session's principal, role-bearing grant, way in and
//! peer, as the face was given them; for the others the engine itself, named `patch-file` for a
//! change read from the patch file. AnywayEngine's GetEvents carries `who`.

use crate::entry;
use crate::line::{self, Line};
use std::collections::VecDeque;

/// The version of the kinds' numbering.
pub const EVENT_LOG_VERSION: u8 = 3;
/// Events kept, newest first.
pub const EVENT_LOG_LEN: usize = 256;

/// Who made a change.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum Source {
    Aes70,
    PatchFile,
    Engine,
}

impl Source {
    pub fn as_str(self) -> &'static str {
        match self {
            Source::Aes70 => "aes70",
            Source::PatchFile => "patch-file",
            Source::Engine => "engine",
        }
    }
}

/// What a route change was.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum RouteChange {
    Added,
    Removed,
    SourceSet,
    MapSet,
    Enabled,
    Disabled,
    Renamed,
    SecondPathAdded,
    SecondPathRemoved,
    /// The delay was chosen, or is automatic again.
    DelaySet,
    /// A send was given another address by hand.
    AddressSet,
    /// At start: in the patch file.
    Loaded,
}

impl RouteChange {
    fn words(self) -> &'static str {
        match self {
            RouteChange::Added => "added",
            RouteChange::Removed => "removed",
            RouteChange::SourceSet => "source set",
            RouteChange::MapSet => "channels mapped",
            RouteChange::Enabled => "enabled",
            RouteChange::Disabled => "disabled",
            RouteChange::Renamed => "renamed",
            RouteChange::SecondPathAdded => "second path added",
            RouteChange::SecondPathRemoved => "second path removed",
            RouteChange::DelaySet => "delay set",
            RouteChange::AddressSet => "address set",
            RouteChange::Loaded => "in the patch file",
        }
    }
}

/// A subscription or a send, as an event names it.
#[derive(Clone, Debug, PartialEq)]
pub struct Named {
    /// "subscription" or "send".
    pub is: &'static str,
    pub name: String,
}

/// What happened. Version 1 of the kinds (see the module).
#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub enum Kind {
    EngineStarted,
    EngineStopping,
    RouteChanged {
        change: RouteChange,
        what: Named,
    },
    LeaderChanged {
        from: Option<String>,
        to: String,
    },
    AlertRaised {
        text: Line,
    },
    AlertCleared {
        text: Line,
    },
    /// The engine's clock role was set (version 2).
    ClockRoleSet {
        from: crate::patch::ClockPin,
        to: crate::patch::ClockPin,
    },
    /// What the engine's PTP clock told of (version 3).
    Clock {
        event: crate::health::ClockEvent,
    },
}

impl Kind {
    /// Its number on the wire.
    pub fn number(&self) -> u16 {
        match self {
            Kind::EngineStarted => 1,
            Kind::EngineStopping => 2,
            Kind::RouteChanged { .. } => 3,
            Kind::LeaderChanged { .. } => 4,
            Kind::AlertRaised { .. } => 5,
            Kind::AlertCleared { .. } => 6,
            Kind::ClockRoleSet { .. } => 7,
            Kind::Clock { event } => match event {
                crate::health::ClockEvent::Contested { .. } => 8,
                crate::health::ClockEvent::Stepped { .. } => 9,
                crate::health::ClockEvent::PathDelayChanged { .. } => 10,
            },
        }
    }

    /// Its text, for people.
    pub fn text(&self) -> String {
        match self {
            Kind::EngineStarted => format!("engine started, version {}", env!("CARGO_PKG_VERSION")),
            Kind::EngineStopping => "engine stopping".to_string(),
            Kind::RouteChanged { change, what } => {
                format!("{} {:?}: {}", what.is, what.name, change.words())
            }
            Kind::LeaderChanged { from, to } => format!(
                "PTP leader changed from {} to {to}",
                from.as_deref().unwrap_or("none")
            ),
            Kind::AlertRaised { text } => format!("alert: {text}"),
            Kind::AlertCleared { text } => format!("alert cleared: {text}"),
            Kind::ClockRoleSet { from, to } => {
                let priority1 = to
                    .priority1()
                    .map_or("by quality".to_string(), |p| format!("priority1 {p}"));
                format!(
                    "clock role set to {} ({priority1}), was {}",
                    to.words(),
                    from.words()
                )
            }
            Kind::Clock { event } => event.text(),
        }
    }

    /// Its text with the private parts marked.
    pub fn line(&self) -> Line {
        match self {
            Kind::RouteChanged { change, what } => {
                let name = line::name(&what.name);
                entry!(
                    Info,
                    Control,
                    "{} \"{}\": {}",
                    what.is,
                    name,
                    change.words()
                )
            }
            Kind::LeaderChanged { from, to } => {
                let from = from.as_deref().unwrap_or("none");
                let (from, to) = (line::id(from), line::id(to));
                entry!(Warn, Clock, "PTP leader changed from {} to {}", from, to)
            }
            Kind::Clock { event } => event.line(),
            Kind::EngineStarted => {
                let version = line::Built(env!("CARGO_PKG_VERSION"));
                entry!(Info, Clock, "engine started, version {}", version)
            }
            Kind::EngineStopping => entry!(Info, Clock, "engine stopping"),
            Kind::ClockRoleSet { from, to } => {
                let (to_words, from) = (to.words(), from.words());
                match to.priority1() {
                    Some(p) => entry!(
                        Info,
                        Clock,
                        "clock role set to {} (priority1 {}), was {}",
                        to_words,
                        p,
                        from
                    ),
                    None => entry!(
                        Info,
                        Clock,
                        "clock role set to {} (by quality), was {}",
                        to_words,
                        from
                    ),
                }
            }
            Kind::AlertRaised { text } => entry!(Info, Engine, "alert: {}", text),
            Kind::AlertCleared { text } => entry!(Info, Engine, "alert cleared: {}", text),
        }
    }
}

/// One event.
#[derive(Clone, Debug, PartialEq)]
pub struct LogEvent {
    /// Rises by one for each event.
    pub seq: u64,
    pub unix_ms: u64,
    /// The subscription or send it is about; 0 = the engine.
    pub endpoint: u32,
    pub source: Source,
    /// Who made it, as the device core's face carries it.
    pub who: anyway_control_face::Source,
    pub kind: Kind,
}

impl Source {
    /// Who a change of this source is made by when no session made it: the engine itself, named
    /// `patch-file` for what the patch file said.
    pub fn who(self) -> anyway_control_face::Source {
        let mut who = anyway_control_face::Source::device();
        if self == Source::PatchFile {
            who.name = self.as_str().to_string();
        }
        who
    }
}

/// The ring.
pub struct EventLog {
    events: VecDeque<LogEvent>,
    next_seq: u64,
}

impl Default for EventLog {
    fn default() -> EventLog {
        EventLog::new()
    }
}

impl EventLog {
    pub fn new() -> EventLog {
        EventLog {
            events: VecDeque::with_capacity(EVENT_LOG_LEN),
            next_seq: 1,
        }
    }

    /// Adds an event; the oldest goes once EVENT_LOG_LEN are kept. Returns its sequence number.
    pub fn add(&mut self, unix_ms: u64, endpoint: u32, source: Source, kind: Kind) -> u64 {
        self.add_by(unix_ms, endpoint, source, source.who(), kind)
    }

    /// As `add`, made by `who`.
    pub fn add_by(
        &mut self,
        unix_ms: u64,
        endpoint: u32,
        source: Source,
        who: anyway_control_face::Source,
        kind: Kind,
    ) -> u64 {
        if self.events.len() == EVENT_LOG_LEN {
            self.events.pop_front();
        }
        let seq = self.next_seq;
        self.next_seq += 1;
        self.events.push_back(LogEvent {
            seq,
            unix_ms,
            endpoint,
            source,
            who,
            kind,
        });
        seq
    }

    /// The number of the newest event; 0 with none.
    pub fn last_seq(&self) -> u64 {
        self.newest(1).next().map_or(0, |e| e.seq)
    }

    /// Up to `count` events, newest first.
    pub fn newest(&self, count: usize) -> impl Iterator<Item = &LogEvent> + '_ {
        self.events.iter().rev().take(count)
    }

    /// The events after sequence number `seq`, oldest first.
    pub fn since(&self, seq: u64) -> impl Iterator<Item = &LogEvent> + '_ {
        self.events.iter().filter(move |e| e.seq > seq)
    }

    pub fn len(&self) -> usize {
        self.events.len()
    }

    pub fn is_empty(&self) -> bool {
        self.events.is_empty()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_log_keeps_the_newest_events_numbered_in_order() {
        let mut log = EventLog::new();
        for i in 0..(EVENT_LOG_LEN as u64 + 10) {
            log.add(i, 0, Source::Engine, Kind::EngineStarted);
        }
        assert_eq!(log.len(), EVENT_LOG_LEN);
        let newest: Vec<u64> = log.newest(3).map(|e| e.seq).collect();
        let top = EVENT_LOG_LEN as u64 + 10;
        assert_eq!(newest, [top, top - 1, top - 2]);
        assert_eq!(log.since(top - 2).count(), 2);
    }

    #[test]
    fn kinds_keep_their_numbers_and_say_themselves() {
        let route = Kind::RouteChanged {
            change: RouteChange::Added,
            what: Named {
                is: "subscription",
                name: "Desk \"B\"".into(),
            },
        };
        assert_eq!(route.number(), 3);
        assert_eq!(route.text(), r#"subscription "Desk \"B\"": added"#);
        // The log marks the name as every other line has it.
        let line = route.line();
        assert_eq!(line, r#"subscription "Desk "B"": added"#);
        let mark = line.marks()[0];
        assert_eq!(&line[mark.start..mark.end], "Desk \"B\"");
        let leader = Kind::LeaderChanged {
            from: None,
            to: "00-1D-C1-FF-FE-12-34-56".into(),
        };
        assert_eq!(leader.number(), 4);
        assert!(leader.text().contains("from none to 00-1D"));
        assert_eq!(Kind::EngineStarted.number(), 1);
        assert_eq!(Kind::EngineStopping.number(), 2);
        assert_eq!(Kind::AlertRaised { text: "".into() }.number(), 5);
        assert_eq!(Kind::AlertCleared { text: "".into() }.number(), 6);
        assert_eq!(Source::PatchFile.as_str(), "patch-file");
        assert_eq!(Source::Aes70.as_str(), "aes70");
    }

    #[test]
    fn an_event_keeps_who_made_it() {
        let mut log = EventLog::new();
        log.add(1, 0, Source::Engine, Kind::EngineStarted);
        log.add(2, 3, Source::PatchFile, Kind::EngineStarted);
        let who = anyway_control_face::Source {
            kind: 3,
            name: "desk".into(),
            ..anyway_control_face::Source::default()
        };
        log.add_by(3, 3, Source::Aes70, who.clone(), Kind::EngineStopping);
        let got: Vec<_> = log.since(0).map(|e| e.who.clone()).collect();
        assert_eq!(got[0], anyway_control_face::Source::device());
        assert_eq!(got[1].name, "patch-file");
        assert_eq!(got[1].kind, 0);
        assert_eq!(got[2], who);
    }
}

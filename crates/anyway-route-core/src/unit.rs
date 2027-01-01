// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

//! Which unit (which piece of equipment) a stream comes from, as far as it can be told: what a
//! subscription keeps as its `identity`, so that a spare that takes over a stream's name is said
//! to be another unit (the flag "unit replaced"), and one that cannot be told is never taken for
//! the same.
//!
//! The evidence, strongest first: the device ID its DNS-SD announcement gives (an AES70 device's
//! `aid=`, a Dante device's cmc `id=`), then its description's origin with the session id. A
//! description's `ts-refclk` is not evidence: it names the grandmaster the unit follows, which
//! every unit on the network shares.

use std::net::Ipv4Addr;

use crate::entry;
use crate::line::{self, Line};

/// What a unit is known by: never by time that has passed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum By {
    /// An announcement (or the description given) that names the stream and gives the address it
    /// is sent from.
    Announcement,
    /// A person who routed the subscription while, or just before, that sender played.
    Person,
}

/// Of how many senders heard beside an accepted one the patch keeps that they were not meant.
pub const MOST_AGAINST: usize = 4;

/// What is known of the unit a stream comes from.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Unit {
    /// The device ID the device at the sender's address announces by DNS-SD, in hexadecimal.
    pub device: Option<String>,
    /// The address its first path's packets came from.
    pub from: Option<Ipv4Addr>,
    /// The origin's address and the session id of its description (SDP `o=`).
    pub session: Option<(Ipv4Addr, u64)>,
    /// Who was played last, this unit or one not accepted yet: whom a session takes first after
    /// a silence or a start. Says nothing of which unit it is.
    pub last: Option<Last>,
    /// It fell silent because it could not be told who sends: until that is settled no sender is
    /// known, and a lone one waits.
    pub disputed: bool,
    /// Another device was at its address and is not played (rule 22 of the resolver): an engine
    /// started again goes on refusing it, until DNS-SD has said who is there now.
    pub refused: bool,
    /// What it is known by.
    pub by: Option<By>,
    /// A person was asked about it, and said that it is right, while the stream was sent to this
    /// group and port: there it plays before the one that is announced (rule 29 of the resolver).
    pub accepted: Option<(Ipv4Addr, u16)>,
    /// Who sent beside it when they said so: not asked again, also after a start of the engine.
    pub against: Vec<Ipv4Addr>,
}

/// The senders last played, and the group and port of the first path then.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Last {
    pub at: (Ipv4Addr, u16),
    /// The first path's, and the second's when both were heard together.
    pub from: (Ipv4Addr, Option<Ipv4Addr>),
    /// The second was heard with the first when this was written. An older engine wrote a second
    /// with no such check, so a file without the word says nothing: it is heard paired again.
    pub paired: bool,
}

/// Whether two units are one.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Likeness {
    Same,
    Other,
    /// Nothing known of both tells.
    Unknown,
}

impl Unit {
    /// Whether `now` is this unit. A device ID decides where both have one. Without, the same
    /// origin and session id are the same unit (unless its packets are known to come from
    /// another address); different ones tell nothing (a unit started again may take a new
    /// session id, and with DHCP a new address).
    pub fn like(&self, now: &Unit) -> Likeness {
        if let (Some(a), Some(b)) = (&self.device, &now.device) {
            return if a == b {
                Likeness::Same
            } else {
                Likeness::Other
            };
        }
        let moved = matches!((self.from, now.from), (Some(a), Some(b)) if a != b);
        if self.session.is_some() && self.session == now.session && !moved {
            Likeness::Same
        } else {
            Likeness::Unknown
        }
    }

    /// This unit as last seen: `now`, with what `now` lacks kept.
    pub fn updated(&self, now: &Unit) -> Unit {
        Unit {
            device: now.device.clone().or_else(|| self.device.clone()),
            from: now.from.or(self.from),
            session: now.session.or(self.session),
            last: now.last.or(self.last),
            disputed: now.disputed,
            refused: now.refused,
            by: now.by.or(self.by),
            accepted: now.accepted.or(self.accepted),
            against: match now.accepted {
                Some(_) => now.against.clone(),
                None => self.against.clone(),
            },
        }
    }

    /// As the patch file keeps it: `device=<hex>;from=<address>;session=<origin>/<session id>;last=<address>[,<address>]@<group>:<port>;by=<announcement|person>;accepted=<group>:<port>;against=<address>[,<address>...];disputed;refused`,
    /// each part only when known.
    pub fn to_text(&self) -> String {
        let mut parts = Vec::new();
        if let Some(d) = &self.device {
            parts.push(format!("device={d}"));
        }
        if let Some(a) = self.from {
            parts.push(format!("from={a}"));
        }
        if let Some((origin, id)) = self.session {
            parts.push(format!("session={origin}/{id}"));
        }
        if let Some(Last { at, from, .. }) = self.last {
            let second = from.1.map(|a| format!(",{a}")).unwrap_or_default();
            parts.push(format!("last={}{second}@{}:{}", from.0, at.0, at.1));
            if self.last.is_some_and(|l| l.paired && l.from.1.is_some()) {
                parts.push("paired".to_string());
            }
        }
        match self.by {
            Some(By::Announcement) => parts.push("by=announcement".to_string()),
            Some(By::Person) => parts.push("by=person".to_string()),
            None => {}
        }
        if let Some((group, port)) = self.accepted {
            parts.push(format!("accepted={group}:{port}"));
            if !self.against.is_empty() {
                let all: Vec<String> = self.against.iter().map(Ipv4Addr::to_string).collect();
                parts.push(format!("against={}", all.join(",")));
            }
        }
        if self.disputed {
            parts.push("disputed".to_string());
        }
        if self.refused {
            parts.push("refused".to_string());
        }
        parts.join(";")
    }

    /// What `to_text` wrote; None for a text that says nothing of a unit. One that does not say
    /// what it is known by is not confirmed: only its device ID counts.
    pub fn parse(text: &str) -> Option<Unit> {
        let mut unit = Unit::default();
        let mut paired = false;
        for part in text.split(';') {
            match part.split_once('=') {
                Some(("device", d)) if !d.is_empty() => unit.device = Some(d.to_string()),
                Some(("from", a)) => unit.from = a.parse().ok(),
                Some(("last", l)) => unit.last = Last::parse(l),
                Some(("session", s)) => {
                    unit.session = s
                        .split_once('/')
                        .and_then(|(a, id)| Some((a.parse().ok()?, id.parse().ok()?)));
                }
                Some(("by", "announcement")) => unit.by = Some(By::Announcement),
                Some(("by", "person")) => unit.by = Some(By::Person),
                Some(("accepted", at)) => {
                    unit.accepted = at
                        .split_once(':')
                        .and_then(|(group, port)| Some((group.parse().ok()?, port.parse().ok()?)));
                }
                Some(("against", all)) => {
                    let all = all.split(',').filter_map(|a| a.parse().ok());
                    unit.against = all.take(MOST_AGAINST).collect();
                }
                None if part == "paired" => paired = true,
                None if part == "disputed" => unit.disputed = true,
                None if part == "refused" => unit.refused = true,
                _ => {}
            }
        }
        if let Some(last) = unit.last.as_mut() {
            last.paired = paired && last.from.1.is_some();
        }
        if unit.by.is_none() {
            (unit.from, unit.session, unit.last) = (None, None, None);
            (unit.accepted, unit.against) = (None, Vec::new());
        }
        (unit != Unit::default()).then_some(unit)
    }

    /// For people: its device ID, or its address and session.
    /// Whether it says which unit it is.
    pub fn is_known(&self) -> bool {
        self.device.is_some() || self.from.is_some() || self.session.is_some()
    }

    pub fn words(&self) -> Line {
        let at = self.from.or(self.session.map(|(origin, _)| origin));
        let at = at.map(|a| entry!(Info, Stream, " at {}", a));
        match (&self.device, self.session) {
            (Some(d), _) => entry!(Info, Stream, "device {}{}", line::id(d), at),
            (None, Some((_, id))) => {
                let id = line::id(id);
                entry!(
                    Info,
                    Stream,
                    "a unit with no known ID{}, session {}",
                    at,
                    id
                )
            }
            (None, None) => entry!(Info, Stream, "a unit with no known ID{}", at),
        }
    }
}

impl Last {
    fn parse(text: &str) -> Option<Last> {
        let (from, at) = text.split_once('@')?;
        let (group, port) = at.split_once(':')?;
        let (one, two) = match from.split_once(',') {
            Some((one, two)) => (one, Some(two.parse().ok()?)),
            None => (from, None),
        };
        Some(Last {
            at: (group.parse().ok()?, port.parse().ok()?),
            from: (one.parse().ok()?, two),
            paired: false,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn unit(device: Option<&str>, host: u8, session: u64) -> Unit {
        let at = Ipv4Addr::new(192, 0, 2, host);
        Unit {
            device: device.map(str::to_string),
            from: Some(at),
            session: Some((at, session)),
            last: None,
            disputed: false,
            refused: false,
            by: Some(By::Announcement),
            accepted: None,
            against: Vec::new(),
        }
    }

    #[test]
    fn a_device_id_decides_whatever_the_address_and_session() {
        let a = unit(Some("aa"), 1, 1);
        assert_eq!(a.like(&unit(Some("aa"), 9, 9)), Likeness::Same);
        assert_eq!(a.like(&unit(Some("bb"), 1, 1)), Likeness::Other);
    }

    #[test]
    fn without_a_device_id_only_the_same_session_from_the_same_address_is_the_same() {
        let a = unit(None, 1, 1);
        assert_eq!(a.like(&unit(None, 1, 1)), Likeness::Same);
        assert_eq!(a.like(&unit(Some("aa"), 1, 1)), Likeness::Same);
        assert_eq!(a.like(&unit(None, 1, 2)), Likeness::Unknown);
        assert_eq!(a.like(&unit(None, 2, 1)), Likeness::Unknown);
        let mut copied = unit(None, 1, 1);
        copied.from = Some(Ipv4Addr::new(192, 0, 2, 9));
        assert_eq!(a.like(&copied), Likeness::Unknown, "a copied description");
        assert_eq!(a.like(&Unit::default()), Likeness::Unknown);
    }

    #[test]
    fn it_is_read_back_as_written_and_other_text_is_no_unit() {
        let mut a = unit(Some("001dc1fffe0a0b0c0000000000000000"), 1, 77);
        for second in [None, Some(Ipv4Addr::new(198, 51, 100, 1))] {
            a.last = Some(Last {
                at: (Ipv4Addr::new(239, 1, 2, 3), 5004),
                from: (Ipv4Addr::new(192, 0, 2, 8), second),
                paired: second.is_some(),
            });
            for disputed in [false, true] {
                a.disputed = disputed;
                assert_eq!(Unit::parse(&a.to_text()), Some(a.clone()));
            }
        }
        // Older text says nothing of what it is known by: that is not confirmed, and no damage.
        let old = "device=aa;from=192.0.2.1;session=192.0.2.1/7;last=192.0.2.1@239.1.2.3:5004";
        let old = Unit::parse(old).unwrap();
        assert_eq!(
            (old.device.as_deref(), old.from, old.session, old.last),
            (Some("aa"), None, None, None)
        );
        assert_eq!(Unit::parse("from=192.0.2.1;session=192.0.2.1/7"), None);
        a.by = Some(By::Person);
        assert_eq!(Unit::parse(&a.to_text()), Some(a.clone()));
        assert_eq!(Unit::parse("example-unit-1"), None);
        assert_eq!(Unit::parse(""), None);
        let kept = a.updated(&unit(None, 3, 5));
        assert_eq!(kept.device, a.device);
        assert_eq!(kept.session, Some((Ipv4Addr::new(192, 0, 2, 3), 5)));
        assert_eq!(kept.last, a.last);
    }
}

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

/// What is known of the unit a stream comes from.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Unit {
    /// The device ID the device at the sender's address announces by DNS-SD, in hexadecimal.
    pub device: Option<String>,
    /// The address each path's packets came from.
    pub from: [Option<Ipv4Addr>; 2],
    /// The origin's address and the session id of its description (SDP `o=`).
    pub session: Option<(Ipv4Addr, u64)>,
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
        let moved = matches!((self.from[0], now.from[0]), (Some(a), Some(b)) if a != b);
        if self.session.is_some() && self.session == now.session && !moved {
            Likeness::Same
        } else {
            Likeness::Unknown
        }
    }

    /// This unit as last seen: `now`, with what `now` lacks kept.
    pub fn updated(&self, now: &Unit) -> Unit {
        // From another address, its second path's sender is another too.
        let moved = now.from[0].is_some() && now.from[0] != self.from[0];
        let second = self.from[1].filter(|_| !moved);
        Unit {
            device: now.device.clone().or_else(|| self.device.clone()),
            from: [now.from[0].or(self.from[0]), now.from[1].or(second)],
            session: now.session.or(self.session),
        }
    }

    /// As the patch file keeps it: `device=<hex>;from=<address>;second=<address>;session=<address>/<id>`,
    /// each part only when known.
    pub fn to_text(&self) -> String {
        let mut parts = Vec::new();
        if let Some(d) = &self.device {
            parts.push(format!("device={d}"));
        }
        for (key, a) in ["from", "second"].into_iter().zip(self.from) {
            if let Some(a) = a {
                parts.push(format!("{key}={a}"));
            }
        }
        if let Some((origin, id)) = self.session {
            parts.push(format!("session={origin}/{id}"));
        }
        parts.join(";")
    }

    /// What `to_text` wrote; None for a text that says nothing of a unit.
    pub fn parse(text: &str) -> Option<Unit> {
        let mut unit = Unit::default();
        for part in text.split(';') {
            match part.split_once('=') {
                Some(("device", d)) if !d.is_empty() => unit.device = Some(d.to_string()),
                Some(("from", a)) => unit.from[0] = a.parse().ok(),
                Some(("second", a)) => unit.from[1] = a.parse().ok(),
                Some(("session", s)) => {
                    unit.session = s
                        .split_once('/')
                        .and_then(|(a, id)| Some((a.parse().ok()?, id.parse().ok()?)));
                }
                _ => {}
            }
        }
        (unit != Unit::default()).then_some(unit)
    }

    /// For people: its device ID, or its address and session.
    pub fn words(&self) -> String {
        let at = self.from[0].or(self.session.map(|(origin, _)| origin));
        let at = at.map(|a| format!(" at {a}")).unwrap_or_default();
        match (&self.device, self.session) {
            (Some(d), _) => format!("device {d}{at}"),
            (None, Some((_, id))) => format!("a unit with no known ID{at}, session {id}"),
            (None, None) => format!("a unit with no known ID{at}"),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn unit(device: Option<&str>, host: u8, session: u64) -> Unit {
        let at = Ipv4Addr::new(192, 0, 2, host);
        Unit {
            device: device.map(str::to_string),
            from: [Some(at), None],
            session: Some((at, session)),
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
        copied.from[0] = Some(Ipv4Addr::new(192, 0, 2, 9));
        assert_eq!(a.like(&copied), Likeness::Unknown, "a copied description");
        assert_eq!(a.like(&Unit::default()), Likeness::Unknown);
    }

    #[test]
    fn it_is_read_back_as_written_and_other_text_is_no_unit() {
        let mut a = unit(Some("001dc1fffe0a0b0c0000000000000000"), 1, 77);
        a.from[1] = Some(Ipv4Addr::new(198, 51, 100, 1));
        assert_eq!(Unit::parse(&a.to_text()), Some(a.clone()));
        assert_eq!(Unit::parse("example-unit-1"), None);
        assert_eq!(Unit::parse(""), None);
        let kept = a.updated(&unit(None, 3, 5));
        assert_eq!(kept.device, a.device);
        assert_eq!(kept.session, Some((Ipv4Addr::new(192, 0, 2, 3), 5)));
        assert_eq!(
            kept.from[1], None,
            "it moved, and its second path's sender with it"
        );
        assert_eq!(a.updated(&unit(None, 1, 5)).from[1], a.from[1]);
    }
}

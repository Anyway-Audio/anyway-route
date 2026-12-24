// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

//! What a controller has scheduled, channel maps (IS-08) and changes of sends and receivers
//! (IS-05), in the history's words: when it is taken, deleted, made or fails. Else an output
//! changes at some hour by itself, and nothing says who asked for it.

use anyway_route::core::core::Core;
use anyway_route::core::nmos::mapping::send_id;
use anyway_route::core::nmos::model::is08::MAX_PENDING;
use anyway_route::core::nmos::model::{TaiTime, Uuid};
use serde_json::Value;

/// The ranges of outputs, and the sends, named of one map; the rest are "more".
const MAX_NAMED: usize = 4;

#[derive(Debug)]
struct Waiting {
    id: String,
    outputs: String,
    /// When it is due, and when and by whom it was asked for.
    due: String,
    at: String,
    by: String,
}

/// Those that wait and whose taking was said; one that was not (too many in a minute from one
/// address) says nothing later either.
#[derive(Debug, Default)]
pub struct Scheduled(Vec<Waiting>);

impl Scheduled {
    /// One was taken: `answer` is the API's 202. `unix_ms` and `tai` are now, `by` the peer. The line.
    pub fn taken(
        &mut self,
        core: &Core,
        answer: &[u8],
        (unix_ms, tai): (u64, TaiTime),
        by: &str,
    ) -> Option<String> {
        let v: Value = serde_json::from_slice(answer).ok()?;
        let (id, map) = v.as_object()?.iter().next()?;
        let due: TaiTime =
            serde_json::from_value(map["activation"]["activation_time"].clone()).ok()?;
        let left = due
            .checked_sub(tai)
            .map_or(0, |d| d.as_duration().as_millis());
        let w = Waiting {
            id: id.clone(),
            outputs: outputs(core, &map["action"]),
            due: iso(unix_ms.saturating_add(u64::try_from(left).unwrap_or(u64::MAX))),
            at: iso(unix_ms),
            by: host(by).to_string(),
        };
        let line = format!(
            "NMOS: a channel map for {} is scheduled for {}",
            w.outputs, w.due
        );
        if self.0.len() >= MAX_PENDING {
            self.0.remove(0);
        }
        self.0.push(w);
        Some(line)
    }

    /// The one at this request target was deleted. The line.
    pub fn deleted(&mut self, target: &str) -> Option<String> {
        let path = target.split(['?', '#']).next()?.trim_end_matches('/');
        let w = self.take(path.rsplit('/').next()?)?;
        Some(format!(
            "NMOS: the channel map for {} scheduled for {} is deleted",
            w.outputs, w.due
        ))
    }

    /// One was due: made, or `failed` and why. The line; a failure always has one.
    pub fn ended(&mut self, id: &str, failed: Option<&str>) -> Option<String> {
        let w = self.take(id);
        let what = w.map(|w| {
            let (outputs, at, by) = (w.outputs, w.at, w.by);
            format!("the channel map for {outputs}, scheduled at {at} by {by},")
        });
        match failed {
            None => Some(format!("NMOS: {} is made", what?)),
            Some(why) => {
                let what = what.unwrap_or_else(|| "a scheduled channel map".to_string());
                Some(format!(
                    "NMOS: {what} failed, and nothing of it was made: {why}"
                ))
            }
        }
    }

    fn take(&mut self, id: &str) -> Option<Waiting> {
        let id: Uuid = id.parse().ok()?;
        let at = self.0.iter().position(|w| w.id.parse() == Ok(id))?;
        Some(self.0.remove(at))
    }
}

/// A scheduled change of a send or receiver.
#[derive(Clone, Debug)]
struct Change {
    id: Uuid,
    name: String,
    /// In milliseconds since 1970: when it is due and when it was asked for, and by whom.
    due: u64,
    at: u64,
    by: String,
}

/// As [`Scheduled`], for IS-05. Those one request scheduled for one moment (a bulk request)
/// share their lines.
#[derive(Debug, Default)]
pub struct Changes(Vec<Change>);

impl Changes {
    /// A request scheduled these, each with its name and when it is due (from now, in
    /// milliseconds). The lines.
    pub fn taken(&mut self, new: Vec<(Uuid, String, u64)>, unix_ms: u64, by: &str) -> Vec<String> {
        let new = new.into_iter().map(|(id, name, left)| Change {
            id,
            name,
            due: unix_ms.saturating_add(left),
            at: unix_ms,
            by: host(by).to_string(),
        });
        let new: Vec<Change> = new.collect();
        self.0.retain(|c| new.iter().all(|n| n.id != c.id));
        self.0.extend(new.iter().cloned());
        together(new, |what, c| {
            format!("NMOS: a change of {what} is scheduled for {}", iso(c.due))
        })
    }

    /// A request deleted these. The lines.
    pub fn deleted(&mut self, ids: &[Uuid]) -> Vec<String> {
        let gone = ids.iter().filter_map(|id| self.take(*id)).collect();
        together(gone, |what, c| {
            format!(
                "NMOS: the change of {what} scheduled for {} is deleted",
                iso(c.due)
            )
        })
    }

    /// These were due: made, or failed and why; `name` for one whose taking was not said. The
    /// lines; a failure always has one.
    pub fn ended(
        &mut self,
        ended: Vec<(Uuid, Option<String>)>,
        name: impl Fn(Uuid) -> String,
    ) -> Vec<String> {
        let (mut made, mut failed) = (Vec::new(), Vec::new());
        for (id, why) in ended {
            match (self.take(id), why) {
                (Some(c), None) => made.push(c),
                (None, None) => {}
                (c, Some(why)) => {
                    let what = c.map_or_else(
                        || format!("a scheduled change of {}", name(id)),
                        |c| format!("the change of {}, {},", c.name, asked(&c)),
                    );
                    failed.push(format!("NMOS: {what} failed: {why}"));
                }
            }
        }
        let mut lines = together(made, |what, c| {
            format!("NMOS: the change of {what}, {}, is made", asked(c))
        });
        lines.extend(failed);
        lines
    }

    /// Lets go of those that wait no more, whatever ended them (a send removed, say).
    pub fn keep(&mut self, waits: impl Fn(Uuid) -> bool) {
        self.0.retain(|c| waits(c.id));
    }

    fn take(&mut self, id: Uuid) -> Option<Change> {
        let at = self.0.iter().position(|c| c.id == id)?;
        Some(self.0.remove(at))
    }
}

fn asked(c: &Change) -> String {
    format!("scheduled at {} by {}", iso(c.at), c.by)
}

/// One line for all that one request scheduled for one moment: `line` of their names and the
/// first.
fn together(mut all: Vec<Change>, line: impl Fn(&str, &Change) -> String) -> Vec<String> {
    let mut lines = Vec::new();
    while let Some(first) = all.first().cloned() {
        let same = |c: &Change| (iso(c.due), c.at, &c.by) == (iso(first.due), first.at, &first.by);
        let (these, rest): (Vec<Change>, Vec<Change>) = all.iter().cloned().partition(same);
        all = rest;
        let mut names: Vec<&str> = these.iter().map(|c| c.name.as_str()).collect();
        names.sort_unstable();
        let more = names.len().saturating_sub(MAX_NAMED);
        let more = if more > 0 {
            format!(" and {more} more")
        } else {
            String::new()
        };
        names.truncate(MAX_NAMED);
        lines.push(line(&format!("{}{more}", names.join(", ")), &first));
    }
    lines
}

/// The outputs and sends an action names: "outputs 3-4 and send Stage".
fn outputs(core: &Core, action: &Value) -> String {
    let (mut numbers, mut sends) = (Vec::new(), Vec::new());
    for (id, channels) in action.as_object().into_iter().flatten() {
        let first = id.strip_prefix("out-").and_then(|n| n.parse::<u32>().ok());
        if let Some(first) = first {
            let of = channels.as_object().into_iter().flatten();
            numbers.extend(of.filter_map(|(c, _)| Some(first + c.parse::<u16>().ok()? as u32)));
        } else if let Some(s) = core.patch().sends.iter().find(|s| send_id(s) == *id) {
            sends.push(format!("{:?}", s.name));
        }
    }
    numbers.sort_unstable();
    let mut ranges: Vec<(u32, u32)> = Vec::new();
    for n in &numbers {
        match ranges.last_mut() {
            Some((_, end)) if *n == *end + 1 => *end = *n,
            _ => ranges.push((*n, *n)),
        }
    }
    let ranges = ranges.iter().map(|(a, b)| match a == b {
        true => a.to_string(),
        false => format!("{a}-{b}"),
    });
    let named = |what: &str, many: usize, all: Vec<String>| {
        let s = if many == 1 { "" } else { "s" };
        let more = if all.len() > MAX_NAMED {
            " and more"
        } else {
            ""
        };
        let all = all[..all.len().min(MAX_NAMED)].join(", ");
        (many > 0).then(|| format!("{what}{s} {all}{more}"))
    };
    let both = [
        named("output", numbers.len(), ranges.collect()),
        named("send", sends.len(), sends),
    ];
    both.into_iter().flatten().collect::<Vec<_>>().join(" and ")
}

/// A peer's address without its port.
fn host(peer: &str) -> &str {
    let host = peer.rsplit_once(':').map_or(peer, |(h, _)| h);
    host.trim_start_matches('[').trim_end_matches(']')
}

/// A time to the nearest second, in UTC: `2026-12-23T19:15:00Z`. The engine does not know the
/// reader's time zone; the page writes such a time as the reader's own.
fn iso(unix_ms: u64) -> String {
    let s = unix_ms.saturating_add(500) / 1000;
    let (days, s) = (s / 86_400, s % 86_400);
    // The civil date of a day count, in years that begin on 1 March, so that a leap day is last.
    let z = days + 719_468;
    let (era, doe) = (z / 146_097, z % 146_097);
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + u64::from(month <= 2);
    let (h, m, s) = (s / 3600, s / 60 % 60, s % 60);
    format!("{year:04}-{month:02}-{day:02}T{h:02}:{m:02}:{s:02}Z")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_changes_of_one_request_share_a_line_and_a_failure_has_its_own() {
        let id = |n: u8| Uuid::new_v4([n; 16]);
        let new = |n: u8, left| (id(n), format!("receiver Out {n}"), left);
        let mut c = Changes::default();
        let six = (1..=6).map(|n| new(n, 60_000)).collect();
        let names = "receiver Out 1, receiver Out 2, receiver Out 3, receiver Out 4 and 2 more";
        assert_eq!(
            c.taken(six, 0, "192.0.2.99:4000"),
            [format!(
                "NMOS: a change of {names} is scheduled for 1970-01-01T00:01:00Z"
            )]
        );
        // At another moment: a line of its own.
        let two = vec![new(7, 1_000), new(8, 9_000)];
        assert_eq!(c.taken(two, 0, "192.0.2.99:4001").len(), 2);
        assert_eq!(
            c.deleted(&[id(7), id(9)]),
            ["NMOS: the change of receiver Out 7 scheduled for 1970-01-01T00:00:01Z is deleted"]
        );
        let mut ended: Vec<_> = (1..=5).map(|n| (id(n), None)).collect();
        ended.extend([
            (id(6), Some("no".to_string())),
            (id(9), Some("no".to_string())),
            (id(10), None),
        ]);
        let asked = "scheduled at 1970-01-01T00:00:00Z by 192.0.2.99,";
        assert_eq!(
            c.ended(ended, |_| "send Gone".into()),
            [
                format!("NMOS: the change of receiver Out 1, receiver Out 2, receiver Out 3, receiver Out 4 and 1 more, {asked} is made"),
                format!("NMOS: the change of receiver Out 6, {asked} failed: no"),
                "NMOS: a scheduled change of send Gone failed: no".to_string(),
            ]
        );
        c.keep(|_| false);
        assert!(c.0.is_empty());
    }

    #[test]
    fn times_and_addresses_are_written_out() {
        for (ms, text) in [
            (0, "1970-01-01T00:00:00Z"),
            (951_782_400_000, "2000-02-29T00:00:00Z"),
            (1_735_689_599_499, "2024-12-31T23:59:59Z"),
            (1_735_689_599_500, "2025-01-01T00:00:00Z"),
            (4_107_542_400_000, "2100-03-01T00:00:00Z"),
        ] {
            assert_eq!(iso(ms), text);
        }
        assert_eq!(host("192.0.2.99:4000"), "192.0.2.99");
        assert_eq!(host("[2001:db8::9]:4000"), "2001:db8::9");
    }
}

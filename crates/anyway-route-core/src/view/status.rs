// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

//! A channel's live state, one copy for every controller (the routing page's `counterRises`,
//! `windowRises`, `DROPOUT_RULE`, `takeCounters`' window and `playerStatus`): the counts that
//! rose between reads of a receiver's counter set, whether they are heard as dropouts, and a
//! subscription's state in the page's words.
//!
//! There are no level meters: nothing here measures or says a level.

use std::collections::BTreeMap;

use anyway_control_device::model::{OcaMediaStreamEndpointState, OcaMediaStreamEndpointStatus};
use anyway_control_face::wire::StateEntry;
use serde::{Deserialize, Serialize};

use super::Inserted;
use super::{Device, Sub};

/// When a stream that plays is said to play "with dropouts": what rose between two reads of
/// its counts ([`CLOCK_POLL_MS`] apart) at or past these (the page's `DROPOUT_RULE`).
///
/// A resync is the playout jumping to the stream's position, heard as a skip every time.
pub const DROPOUT_RESYNCS: u64 = 1;
/// Gaps played (silence where audio was missing), ten in 2 s: heard as crackle.
pub const DROPOUT_GAPS: u64 = 10;
/// Packets lost and packets late, together, ten in 2 s: heard as crackle.
pub const DROPOUT_LOST_OR_LATE: u64 = 10;
/// The window the count beside a stream with dropouts covers.
pub const DROPOUT_WINDOW_MS: u64 = 60_000;
/// How often a controller reads the counts (and the clock).
pub const CLOCK_POLL_MS: u64 = 2_000;

/// A receiver's counts, as its counter set gives them (the page's `readCounterSet`).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct CounterEntry {
    /// The endpoint's id.
    pub id: u32,
    pub lost: u64,
    pub late: u64,
    pub gaps: u64,
    pub resyncs: u64,
}

/// One read of every receiver's counts, at `at_ms`.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct CounterRead {
    pub at_ms: u64,
    pub entries: Vec<CounterEntry>,
}

/// What rose over `ms`.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
pub struct Counts {
    pub resyncs: u64,
    pub lost: u64,
    pub late: u64,
    pub gaps: u64,
    pub ms: u64,
}

impl Counts {
    /// Lost and late packets together (the same to a listener).
    pub fn lost_or_late(&self) -> u64 {
        self.lost.saturating_add(self.late)
    }
}

/// A receiver's rise: over the last read, and over the window (`None` with no window yet);
/// `dropping` is the dropout rule's verdict on the last read.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
pub struct Rise {
    pub last: Counts,
    pub minute: Option<Counts>,
    pub dropping: bool,
}

/// What rose between two reads `ms` apart, by receiver. A receiver not in both, or whose counts
/// fell (they were reset, or the device joined the stream again), is left out.
pub fn counter_rises(
    before: &[CounterEntry],
    after: &[CounterEntry],
    ms: u64,
) -> BTreeMap<u32, Counts> {
    let mut out = BTreeMap::new();
    for b in after {
        let Some(a) = before.iter().find(|a| a.id == b.id) else {
            continue;
        };
        let (Some(lost), Some(late), Some(gaps), Some(resyncs)) = (
            b.lost.checked_sub(a.lost),
            b.late.checked_sub(a.late),
            b.gaps.checked_sub(a.gaps),
            b.resyncs.checked_sub(a.resyncs),
        ) else {
            continue;
        };
        out.insert(
            b.id,
            Counts {
                resyncs,
                lost,
                late,
                gaps,
                ms,
            },
        );
    }
    out
}

/// The rises of a run of reads (oldest first) added up pair by pair, by receiver: a pair whose
/// counts fell adds nothing, so a reset in the window loses only its own interval.
pub fn window_rises(reads: &[CounterRead]) -> BTreeMap<u32, Counts> {
    let mut out: BTreeMap<u32, Counts> = BTreeMap::new();
    for pair in reads.windows(2) {
        let ms = pair[1].at_ms.saturating_sub(pair[0].at_ms);
        for (id, r) in counter_rises(&pair[0].entries, &pair[1].entries, ms) {
            let m = out.entry(id).or_default();
            m.resyncs = m.resyncs.saturating_add(r.resyncs);
            m.lost = m.lost.saturating_add(r.lost);
            m.late = m.late.saturating_add(r.late);
            m.gaps = m.gaps.saturating_add(r.gaps);
            m.ms = m.ms.saturating_add(r.ms);
        }
    }
    out
}

/// Whether counts that rose meet the dropout rule.
pub fn meets_dropout_rule(c: &Counts) -> bool {
    c.resyncs >= DROPOUT_RESYNCS
        || c.gaps >= DROPOUT_GAPS
        || c.lost_or_late() >= DROPOUT_LOST_OR_LATE
}

/// Keeps a new read: pushes it, then keeps the newest earlier read at or before the window's
/// start (`at_ms - DROPOUT_WINDOW_MS`) and every later one.
pub fn take_read(reads: &mut Vec<CounterRead>, read: CounterRead) {
    let at = read.at_ms;
    reads.push(read);
    let Some(start) = at.checked_sub(DROPOUT_WINDOW_MS) else {
        return;
    };
    let base = reads[..reads.len() - 1]
        .iter()
        .rposition(|r| r.at_ms <= start)
        .unwrap_or(0);
    reads.drain(..base);
}

/// Each receiver's rise from the reads kept (the page's `rises`): empty with fewer than two.
pub fn rises(reads: &[CounterRead]) -> BTreeMap<u32, Rise> {
    let [.., prev, last] = reads else {
        return BTreeMap::new();
    };
    let minute = window_rises(reads);
    counter_rises(
        &prev.entries,
        &last.entries,
        last.at_ms.saturating_sub(prev.at_ms),
    )
    .into_iter()
    .map(|(id, c)| {
        let dropping = meets_dropout_rule(&c);
        (
            id,
            Rise {
                last: c,
                minute: minute.get(&id).cloned(),
                dropping,
            },
        )
    })
    .inserted()
}

/// A channel's state as one kind.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum StatusKind {
    /// The engine says it receives.
    Playing,
    /// Playing, but its counts rose past the dropout rule in the last read or the window.
    Dropouts,
    /// Connected, no sound arriving.
    NoSound,
    /// Nothing connected, or its subscription turned off.
    Silent,
    /// A route turned off.
    Off,
    /// The controller cannot tell: never drawn as connected, never red.
    Unknown,
}

impl StatusKind {
    /// Red: dropouts, or no sound arriving.
    pub fn is_problem(self) -> bool {
        matches!(self, StatusKind::Dropouts | StatusKind::NoSound)
    }

    /// How bad it is, to pick the worst of several: no sound 5, dropouts 4, unknown 3, off 2,
    /// silent 1, playing 0.
    pub fn severity(self) -> u8 {
        match self {
            StatusKind::NoSound => 5,
            StatusKind::Dropouts => 4,
            StatusKind::Unknown => 3,
            StatusKind::Off => 2,
            StatusKind::Silent => 1,
            StatusKind::Playing => 0,
        }
    }
}

/// A channel's state: its kind, its words, and why. `heard_ms`: when a stream not arriving was
/// last heard (ms since 1970), for each screen to say in its own local time after the reason
/// ("; last heard 7:00:12 PM"); the words never hold a time.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Status {
    pub kind: StatusKind,
    pub words: String,
    pub reason: String,
    pub heard_ms: Option<u64>,
}

fn status(kind: StatusKind, words: &str, reason: impl Into<String>) -> Status {
    Status {
        kind,
        words: words.to_string(),
        reason: reason.into(),
        heard_ms: None,
    }
}

/// A subscription's fine state in the page's words (`FINE_WORDS`).
pub fn fine_words(fine: u8) -> Option<&'static str> {
    Some(match fine {
        0 => "turned off",
        1 => crate::words::screen::PAGE_STREAM_NOT_FOUND,
        2 => "the stream is found, not playing yet",
        3 => "playing",
        4 => "two sources on the network carry its name",
        5 => "its format cannot be played here",
        6 => "this computer has no sound device",
        7 => "no outputs are given to it",
        8 => "held: over this device's limit",
        _ => return None,
    })
}

/// A send's fine state in the page's words (`SEND_WORDS`), else "state n".
pub fn send_text(fine: u8) -> String {
    let words = match fine {
        0 => "turned off",
        1 => "sending",
        2 => "opening",
        3 => "needs a wired network",
        4 => "no network",
        5 => "no PTP clock",
        6 => "no input device",
        7 => "an input picked is beyond the device's",
        8 => "failed, trying again",
        9 => "a format it cannot send",
        10 => "another device announces its address",
        11 => "another device announces its name",
        12 => "held: over this device's limit",
        n => return format!("state {n}"),
    };
    words.to_string()
}

/// An endpoint's standard state, for a device whose AnywayDevice did not answer
/// (`ENDPOINT_WORDS`).
fn endpoint_words(state: OcaMediaStreamEndpointState) -> &'static str {
    match state {
        OcaMediaStreamEndpointState::NotReady => "turned off",
        OcaMediaStreamEndpointState::Ready => "looking for the stream, or no sound device",
        OcaMediaStreamEndpointState::Connected => "the stream is found, not playing yet",
        _ => "its state is not known",
    }
}

fn plural(n: u64, one: &str, many: &str) -> String {
    format!("{n} {}", if n == 1 { one } else { many })
}

/// A span of time in words: "the last minute", or "the last 12 s" for a shorter one.
fn last_span(ms: u64) -> String {
    if ms >= DROPOUT_WINDOW_MS - CLOCK_POLL_MS / 2 {
        return "the last minute".to_string();
    }
    format!("the last {} s", ((ms + 500) / 1000).max(1))
}

/// Whether a rise says "with dropouts": its last read met the rule, or the window held a resync
/// (so that one every few seconds holds the state, not a flicker).
fn with_dropouts(rise: &Rise) -> bool {
    rise.dropping
        || rise
            .minute
            .as_ref()
            .is_some_and(|m| m.resyncs >= DROPOUT_RESYNCS)
}

/// "Playing with dropouts", with its count and each counter in words.
fn dropout_status(name: &str, rise: &Rise) -> Status {
    let m = rise.minute.as_ref().unwrap_or(&rise.last);
    let lost = m.lost_or_late();
    let mut parts = Vec::new();
    if m.resyncs > 0 {
        parts.push(plural(m.resyncs, "resync", "resyncs"));
    }
    if lost > 0 {
        parts.push(plural(lost, "packet lost", "packets lost"));
    }
    if m.gaps > 0 {
        parts.push(plural(m.gaps, "gap played", "gaps played"));
    }
    let total = m.resyncs.saturating_add(lost).saturating_add(m.gaps);
    Status {
        kind: StatusKind::Dropouts,
        words: format!("Playing with dropouts · {total} in {}", last_span(m.ms)),
        reason: [name, ": ", &parts.join(", ")].concat(),
        heard_ms: None,
    }
}

/// What a player says from what is known of one subscription (the page's `playerStatus`):
/// its stream's name, whether its engine is reachable, its AnywayDevice state, its standard
/// status and its rise. Only fine state 3 ("receiving"), or Running where no state was read,
/// is playing. `found`: its engine hears the stream announced, as the matrix and the trace show it, so that
/// where nothing arrives only its packets are missing.
pub fn status_of(
    name: &str,
    reachable: bool,
    state: Option<&StateEntry>,
    endpoint: Option<&OcaMediaStreamEndpointStatus>,
    rise: Option<&Rise>,
    found: bool,
) -> Status {
    use StatusKind::*;
    if !reachable {
        return status(
            Unknown,
            "State unknown",
            "the page cannot reach this engine now",
        );
    }
    if let Some(s) = state {
        if s.fine == 3 {
            if let Some(r) = rise.filter(|r| with_dropouts(r)) {
                return dropout_status(name, r);
            }
            return status(Playing, "Playing", name);
        }
        if s.fine == 0 {
            return status(Silent, "Silent", "its subscription is turned off");
        }
        if s.fine == 7 {
            return status(Silent, "No outputs", "");
        }
        let reason = fine_words(s.fine + u8::from(found && s.fine == 1))
            .map(str::to_string)
            .unwrap_or_else(|| format!("state {}", s.fine));
        let mut out = status(NoSound, "No sound arriving", reason);
        if s.fine == 1 && s.last_heard_unix_ms > 0 {
            out.heard_ms = Some(s.last_heard_unix_ms);
        }
        return out;
    }
    if let Some(st) = endpoint {
        return match st.state {
            OcaMediaStreamEndpointState::Running => status(Playing, "Playing", name),
            OcaMediaStreamEndpointState::NotReady => {
                status(Silent, "Silent", "its subscription is turned off")
            }
            OcaMediaStreamEndpointState::ErrorHalt => {
                let why = match st.error_code {
                    1 => fine_words(4).unwrap_or_default().to_string(),
                    2 => fine_words(5).unwrap_or_default().to_string(),
                    6 => fine_words(8).unwrap_or_default().to_string(),
                    n => format!("error {n}"),
                };
                status(NoSound, "No sound arriving", why)
            }
            other => status(NoSound, "No sound arriving", endpoint_words(other)),
        };
    }
    status(Unknown, "State unknown", "its state has not been read yet")
}

/// What a player of `d` says from one of its subscriptions, or none ("Silent", nothing
/// connected), with the rise from `d.counter_reads`.
pub fn player_status(d: &Device, sub: Option<&Sub>) -> Status {
    let Some(sub) = sub else {
        if !d.reachable {
            return status_of("", false, None, None, None, false);
        }
        return status(StatusKind::Silent, "Silent", "nothing connected");
    };
    let state = d.states.iter().find(|s| s.endpoint == sub.id);
    let endpoint = d
        .statuses
        .iter()
        .find(|(id, _)| *id == sub.id)
        .map(|(_, s)| s);
    let rise = rises(&d.counter_reads).get(&sub.id).cloned();
    let found = d.hears(&sub.name);
    status_of(
        &sub.name,
        d.reachable,
        state,
        endpoint,
        rise.as_ref(),
        found,
    )
}

/// A subscription's state as its routes are drawn (buildView's rule): [`player_status`] while
/// it is on; turned off, "Off", or unknown when its engine is out of reach.
pub fn sub_status(d: &Device, sub: &Sub) -> Status {
    if sub.on {
        return player_status(d, Some(sub));
    }
    let kind = if d.reachable {
        StatusKind::Off
    } else {
        StatusKind::Unknown
    };
    status(kind, "Off", "turned off")
}

#[cfg(test)]
mod tests;

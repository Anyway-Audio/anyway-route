// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

//! How much of the network's devices is held, and how it is said.

use super::*;

/// A change is told once no other has come for this long, so that a burst of them (a site
/// that powers up) is one change, and not one for each service.
pub const BURST_QUIET: Duration = Duration::from_millis(100);

/// But not later than this after the first.
pub const BURST_MOST: Duration = Duration::from_secs(1);

/// The most devices that come, move or go at once and are each named in the history: past it
/// the first ones are, and how many more there are.
pub(super) const NAMED_AT_ONCE: usize = 20;

/// `lines` as they are said at once: past [`NAMED_AT_ONCE`] the rest are a count, so that a
/// thousand devices powered up together do not push everything else out of the history.
pub fn said_at_once(mut lines: Vec<String>) -> Vec<String> {
    if lines.len() > NAMED_AT_ONCE {
        let more = lines.len() - NAMED_AT_ONCE;
        lines.truncate(NAMED_AT_ONCE);
        lines.push(format!(
            "DNS-SD: and {more} more devices that came, moved or went at the same time"
        ));
    }
    lines
}

/// How long multicast DNS keeps a service that went without a word (its power cut): its PTR
/// and TXT live 75 minutes (RFC 6762, section 10), and it holds its place in the browse as long.
pub(super) const GONE_KEPT: Duration = Duration::from_secs(75 * 60);

/// How full a browse of multicast DNS is, as far as can be told from outside: it says nothing
/// of what it drops. The services found, and those lost within [`GONE_KEPT`], which may hold
/// their places still. That counts too many: one that said goodbye gave its place up at once,
/// and one that is back is counted twice. So what is said is that the browse *may* be full.
pub struct Room {
    pub(super) what: &'static str,
    pub(super) most: usize,
    pub(super) gone: VecDeque<tokio::time::Instant>,
    pub(super) full: bool,
}

impl Room {
    /// For the browse for `what` that holds what `profile` says.
    pub fn new(what: &'static str, profile: Profile) -> Room {
        Room {
            what,
            most: browse_limits(profile).max_instances,
            gone: VecDeque::new(),
            full: false,
        }
    }

    /// Takes one event of the browse.
    pub fn take(&mut self, event: &BrowseEvent) {
        if matches!(event, BrowseEvent::Lost { .. }) {
            self.lost(1);
        }
    }

    /// `n` services were lost now.
    pub fn lost(&mut self, n: usize) {
        let now = tokio::time::Instant::now();
        self.gone.extend(std::iter::repeat_n(now, n));
        let over = self.gone.len().saturating_sub(self.most);
        self.gone.drain(..over);
    }

    /// What is said when the browse, with `held` services found, may have become full, and when
    /// it has room again.
    pub fn said(&mut self, held: usize) -> Option<String> {
        while self.gone.front().is_some_and(|at| at.elapsed() > GONE_KEPT) {
            self.gone.pop_front();
        }
        let gone = self.gone.len();
        let full = held + gone >= self.most;
        if full == std::mem::replace(&mut self.full, full) {
            return None;
        }
        let what = self.what;
        Some(if full {
            format!(
                "DNS-SD: the browse for {what} may be full ({held} services found and {gone} gone in the last {} minutes, of {} it holds): new ones may not be listed until some of those run out",
                GONE_KEPT.as_secs() / 60,
                self.most
            )
        } else {
            format!("DNS-SD: the browse for {what} has room again")
        })
    }
}

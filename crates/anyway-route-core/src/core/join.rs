// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

//! The core's hold on the desk of two joined networks ([`crate::join`]), and what the work there needs
//! to know of this engine.

use std::collections::BTreeSet;
use std::net::Ipv4Addr;

use super::Core;
use crate::entry;
use crate::health::AlertKind;
use crate::join::{Desk, Facts, FaultKind};
use crate::line;

/// What is wrong with a join for less than this raises no alert.
const HOLDS_MS: u64 = 2000;

impl Core {
    pub fn join(&self) -> &Desk {
        &self.join
    }

    pub fn join_mut(&mut self) -> &mut Desk {
        &mut self.join
    }

    /// The work's facts, for a controller to read, and the alerts that are in them: each ends by itself.
    pub fn join_told(&mut self, unix_ms: u64, facts: &Facts) {
        self.join.set_facts(facts);
        let join = facts.join.as_ref();
        let fault = join.and_then(|j| j.fault.as_ref().map(|f| (&j.other, f)));
        let fault = fault.filter(|(_, f)| unix_ms.saturating_sub(f.since_ms) >= HOLDS_MS);
        for (of, kind) in [
            (FaultKind::Cable, AlertKind::JoinNoCable),
            (FaultKind::Clock, AlertKind::JoinOtherClock),
            (FaultKind::Time, AlertKind::JoinNotFollowed),
        ] {
            let detail = fault.filter(|(_, f)| f.kind == of);
            let detail = detail.map(|(other, f)| {
                entry!(
                    Error,
                    Clock,
                    "{}, {}",
                    line::name(other),
                    line::other(&f.detail)
                )
            });
            let (changes, moved) = self.health.hold_marked(kind, 0, unix_ms, detail);
            self.take_held(unix_ms, changes, moved);
        }
    }

    /// The groups that are taken at home: this engine's own, and those of the streams seen.
    pub fn groups_at_home(&self) -> BTreeSet<Ipv4Addr> {
        let mut all = self.taken_groups();
        all.extend(self.patch.sends.iter().map(|s| s.group));
        all
    }
}

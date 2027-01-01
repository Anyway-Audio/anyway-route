// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

//! The core's hold on the desk of two joined networks ([`crate::join`]), and what the work there needs
//! to know of this engine.

use std::collections::BTreeSet;
use std::net::Ipv4Addr;

use super::Core;
use crate::join::Desk;

impl Core {
    pub fn join(&self) -> &Desk {
        &self.join
    }

    pub fn join_mut(&mut self) -> &mut Desk {
        &mut self.join
    }

    /// The groups that are taken at home: this engine's own, and those of the streams seen.
    pub fn groups_at_home(&self) -> BTreeSet<Ipv4Addr> {
        let mut all = self.taken_groups();
        all.extend(self.patch.sends.iter().map(|s| s.group));
        all
    }
}

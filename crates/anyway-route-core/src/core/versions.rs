// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

//! The core's hold on [`Versions`]: who is who in what it says.

use super::Core;
use crate::versions::{Versions, Word};

impl Core {
    pub fn set_versions(&mut self, versions: Versions) {
        self.versions = versions;
    }

    pub fn versions(&self) -> &Versions {
        &self.versions
    }

    pub fn versions_mut(&mut self) -> &mut Versions {
        &mut self.versions
    }

    /// What the engines found say, looked at again and again.
    pub fn hear_versions(&mut self, others: &[([u8; 16], Word)], now_ms: u64, unix_s: u64) {
        let own = self.identity.aid;
        self.versions.hear(own, others, now_ms, unix_s);
    }

    /// The facts a controller reads ([`Versions::facts`]), with the names devices have now.
    pub fn version_facts(&self) -> String {
        self.versions.facts(|id| {
            if *id == self.identity.aid {
                return Some(self.patch.name.clone()).filter(|n| !n.is_empty());
            }
            let found = self.engines.iter().find(|e| e.aid == *id);
            found.map(|e| e.name.clone())
        })
    }
}

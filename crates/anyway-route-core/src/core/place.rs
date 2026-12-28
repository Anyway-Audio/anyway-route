// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

//! The place of this computer in the core ([`crate::place`]). Nothing sets it yet: its number is 0,
//! which is not announced.

use super::*;

impl Core {
    /// The place, as it was last set.
    pub fn place(&self) -> Place {
        self.place
    }

    /// Sets it, for what is announced and answered from now on. Nothing is saved here.
    pub fn set_place(&mut self, place: Place) {
        self.place = place;
    }
}

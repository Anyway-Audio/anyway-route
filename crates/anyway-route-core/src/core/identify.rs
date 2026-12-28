// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

//! What a controller's Identify makes this computer do: it shows its name where there is a screen, or
//! sounds a quiet tone on the outputs of the engine's own sound card that nothing is routed to. The switch
//! is the standard OcaIdentificationActuator's (AES70-2-2024, role `Identify`, object 64002); the engine's
//! code ends it after [`ENDS_AFTER_MS`].

use super::Core;

/// How long Identify lasts if nobody ends it.
pub const ENDS_AFTER_MS: u64 = 10_000;

/// What shows the computer, as the Label of the Identify object says.
pub const SCREEN: &str = "Screen";
pub const TONE: &str = "Tone";
pub const NOTHING: &str = "Nothing to show";

#[derive(Debug, Default)]
pub(super) struct State {
    active: bool,
    /// A screen of this engine shows its name: the page it serves, or the desktop app.
    screen: bool,
}

impl Core {
    /// A controller has switched Identify on or off (or it ended by itself).
    pub fn set_identifying(&mut self, on: bool) {
        self.identify.active = on;
    }

    pub fn identifying(&self) -> bool {
        self.identify.active
    }

    /// Whether a screen of this engine shows its name while it identifies (the page it serves; the
    /// desktop app). Said before the face is built, which takes the Label from it.
    pub fn set_shows_screen(&mut self, on: bool) {
        self.identify.screen = on;
    }

    /// The Label of the Identify object: what shows the computer.
    pub fn identify_label(&self) -> &'static str {
        if self.identify.screen {
            SCREEN
        } else if self.card_away() {
            NOTHING
        } else {
            TONE
        }
    }

    /// The outputs of the engine's own card, of `count`, that nothing is routed to (not even by a route
    /// that is switched off), by index from 0: the only ones a tone may sound on.
    pub fn unrouted_outputs(&self, count: usize) -> Vec<usize> {
        let routed = |o: usize| {
            let maps = self.patch.subscriptions.iter().flat_map(|s| &s.map);
            maps.into_iter().any(|m| usize::from(m.output) == o + 1)
        };
        (0..count.min(usize::from(crate::patch::BLOCK_OUTPUTS)))
            .filter(|o| !routed(*o))
            .collect()
    }
}

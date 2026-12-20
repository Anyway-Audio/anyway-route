// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

//! Which channels of a stream a controller listens to: one channel plays in both outputs (dual
//! mono, as Dante Controller and the routing page listen) until a second is chosen, which makes
//! it stereo, the first left and the second right.

/// The channels listened to, 1-based: one (dual mono) or two (left, right).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ListenSelection {
    pub channels: Vec<u16>,
}

impl ListenSelection {
    /// Listening starts on one channel, in both outputs.
    pub fn first(channel: u16) -> ListenSelection {
        ListenSelection {
            channels: vec![channel],
        }
    }

    /// The left channel: the first chosen.
    pub fn left(&self) -> u16 {
        self.channels.first().copied().unwrap_or(1)
    }

    /// One channel, played in both outputs.
    pub fn is_dual_mono(&self) -> bool {
        self.channels.len() < 2
    }

    /// `channel` on the right: stereo. The left channel again changes nothing; a new one
    /// replaces the right.
    pub fn add(&self, channel: u16) -> ListenSelection {
        if channel == self.left() {
            return self.clone();
        }
        ListenSelection {
            channels: vec![self.left(), channel],
        }
    }

    /// Back to the left channel alone, in both outputs.
    pub fn remove_second(&self) -> ListenSelection {
        ListenSelection::first(self.left())
    }
}

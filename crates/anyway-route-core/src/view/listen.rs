// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

//! Which channels of a stream a controller listens to: one channel plays in both outputs (dual
//! mono, as Dante Controller and the routing page listen) until a second is chosen, which makes
//! it stereo, the first left and the second right.
//!
//! Every function takes any selection (one made elsewhere, or by hand) and gives a sound one:
//! at most two channels, distinct, none 0. Whether they are channels of the stream is
//! [`ListenSelection::valid`]'s to say; the listen map is the last check.

/// The channels listened to, 1-based: none, one (dual mono) or two distinct ones (left, right).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ListenSelection {
    pub channels: Vec<u16>,
}

impl ListenSelection {
    /// Listening starts on one channel, in both outputs; on none for channel 0.
    pub fn first(channel: u16) -> ListenSelection {
        ListenSelection {
            channels: if channel == 0 { vec![] } else { vec![channel] },
        }
    }

    /// The selection made sound: channel 0 dropped, a repeat dropped, at most two.
    fn sound(&self) -> Vec<u16> {
        let mut out: Vec<u16> = Vec::with_capacity(2);
        for &c in &self.channels {
            if c != 0 && !out.contains(&c) && out.len() < 2 {
                out.push(c);
            }
        }
        out
    }

    /// One channel (or none), played in both outputs.
    pub fn is_dual_mono(&self) -> bool {
        self.sound().len() < 2
    }

    /// `channel` on the right: stereo. With none yet it is the first; the left channel again,
    /// or channel 0, changes nothing; a new one replaces the right.
    pub fn add(&self, channel: u16) -> ListenSelection {
        let now = self.sound();
        let channels = match now.first() {
            _ if channel == 0 => now,
            None => vec![channel],
            Some(&left) if left == channel => now,
            Some(&left) => vec![left, channel],
        };
        ListenSelection { channels }
    }

    /// Back to the left channel alone, in both outputs.
    pub fn remove_second(&self) -> ListenSelection {
        match self.sound().first() {
            Some(&left) => ListenSelection::first(left),
            None => ListenSelection { channels: vec![] },
        }
    }

    /// One or two distinct channels, each a channel of a stream of `channel_count`.
    pub fn valid(&self, channel_count: u16) -> bool {
        let c = &self.channels;
        (1..=2).contains(&c.len())
            && c.iter().all(|&ch| (1..=channel_count).contains(&ch))
            && (c.len() < 2 || c[0] != c[1])
    }
}

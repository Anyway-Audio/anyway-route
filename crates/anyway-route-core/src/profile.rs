// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

//! How much an engine holds: the ordinary limits, or those of a small device
//! (`--profile small`), one switch for all of them.
//!
//! The limits bound what the engine's own data takes with everything at its
//! limit, a hostile network included: 256 MB ordinarily, 32 MB on a small
//! device. What is past a limit is refused with the number, and what was
//! there stays. A small device lists fewer of its neighbours; an ordinary
//! engine always lists 1,024.

use std::collections::BTreeSet;

use anyway_stream_proto::sdp::ring_bytes;

use crate::network::{MAX_ENGINES, MAX_ENGINES_COUNTED};
use crate::patch::{MAX_SENDS, MAX_SUBSCRIPTIONS};
use crate::send_state::MAX_ANNOUNCED;

/// How much an engine holds. See the module's notes.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Profile {
    /// A computer.
    #[default]
    Ordinary,
    /// A device with little memory.
    Small,
}

/// The most RAVENNA sessions discovery holds (Anyway Stream's `ravenna::MAX_ENTRIES`).
pub const RAVENNA_SESSIONS: usize = 1024;

impl Profile {
    const fn of<T: Copy>(self, ordinary: T, small: T) -> T {
        match self {
            Profile::Ordinary => ordinary,
            Profile::Small => small,
        }
    }

    /// Streams the patch takes.
    pub fn subscriptions(self) -> usize {
        self.of(MAX_SUBSCRIPTIONS, 8)
    }

    /// Streams the patch sends.
    pub fn sends(self) -> usize {
        self.of(MAX_SENDS, 4)
    }

    /// Dante output blocks the engine sends, beside the patch's sends.
    pub fn blocks(self) -> usize {
        self.of(16, 4)
    }

    /// The channels of the Dante output blocks it sends, all together: as many as its blocks'
    /// places ([`Profile::blocks`]) of 8 channels each.
    pub fn block_channels(self) -> usize {
        self.of(128, 32)
    }

    /// Streams received for Dante output blocks alone, beside the patch's.
    pub fn line_sources(self) -> usize {
        self.of(MAX_SUBSCRIPTIONS, 4)
    }

    /// The memory received audio takes at most, all streams together, in bytes. What counts is
    /// what the streams' channels *used here* take ([`audio_bytes`]), not all they announce.
    pub fn audio_bytes(self) -> u64 {
        self.of(128 << 20, 8 << 20)
    }

    /// The same for the streams received for Dante output blocks: a share of its own, so that
    /// neither they nor the patch's take the other's room.
    pub fn line_audio_bytes(self) -> u64 {
        self.of(64 << 20, 8 << 20)
    }

    /// Announced streams held, to follow a name by and to draw.
    pub const fn announced(self) -> usize {
        self.of(MAX_ANNOUNCED, 256)
    }

    /// The most announcements discovery holds: over SAP a quarter more than [`Profile::announced`]
    /// (Anyway Stream's `DirectoryLimits::most_sessions`), and the RAVENNA sessions beside them.
    pub const fn heard(self) -> usize {
        let sap = self.announced();
        sap + sap / 4 + RAVENNA_SESSIONS
    }

    /// Other devices listed.
    pub fn engines(self) -> usize {
        self.of(MAX_ENGINES, 128)
    }

    /// Other devices counted, so that it can be said how many are not listed.
    pub fn engines_counted(self) -> usize {
        self.of(MAX_ENGINES_COUNTED, 2 * 128)
    }

    /// Controllers' sessions at once, over TCP and WebSocket together.
    pub fn sessions(self) -> usize {
        self.of(16, 6)
    }

    /// What waits for one controller that reads slowly, in bytes; past it its session ends.
    pub fn session_queue_bytes(self) -> usize {
        self.of(1 << 20, 256 << 10)
    }

    /// The Dante output blocks' document as it is passed on, in bytes: half of what a session
    /// queues, so that a computer that has one can give it.
    pub fn document_bytes(self) -> usize {
        self.session_queue_bytes() / 2
    }
}

/// What the received audio of a stream at `sample_rate` takes with `channels` of its channels
/// used, in bytes, as Anyway Stream's ring holds it: 65,536 frames at 48 kHz, for each a sample
/// of 4 bytes a channel and a mark of 8. A stereo stream at 48 kHz: 1 MB.
pub fn audio_bytes(sample_rate: u32, channels: u16) -> u64 {
    ring_bytes(sample_rate, channels) + 2 * ring_bytes(sample_rate, 1)
}

/// Bytes in MB (of 1,048,576), as the limits are told.
pub(crate) fn in_mb(bytes: u64) -> String {
    let tenths = (bytes * 10).div_ceil(1 << 20);
    match tenths % 10 {
        0 => format!("{}", tenths / 10),
        t => format!("{}.{t}", tenths / 10),
    }
}

/// Those of `on` (the ones switched on, in the patch's order) that run, of at most `most`: those
/// `running` keep their place, so that none is cut off for another; the first of the others
/// take what is left.
pub(crate) fn that_run(on: &[u32], most: usize, running: &BTreeSet<u32>) -> BTreeSet<u32> {
    let kept = on.iter().filter(|id| running.contains(id));
    let others = on.iter().filter(|id| !running.contains(id));
    kept.chain(others).take(most).copied().collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_runs_keeps_its_place_and_the_first_of_the_others_take_the_rest() {
        let run = |on: &[u32], running: &[u32]| -> Vec<u32> {
            let running = running.iter().copied().collect();
            that_run(on, 3, &running).into_iter().collect()
        };
        assert_eq!(
            run(&[5, 1, 4, 2], &[]),
            [1, 4, 5],
            "the first three, in the patch's order"
        );
        assert_eq!(run(&[5, 1, 4, 2], &[1, 4, 5]), [1, 4, 5]);
        assert_eq!(
            run(&[1, 4, 2], &[1, 4, 5]),
            [1, 2, 4],
            "one went: the next has room"
        );
        assert_eq!(run(&[5, 1, 4, 2], &[1, 2, 4]), [1, 2, 4], "back, it waits");
        assert_eq!(run(&[2], &[]), [2]);
    }

    /// The ordinary limits are the ones the patch file's format allows; a small device has less
    /// of everything.
    #[test]
    fn a_small_device_holds_less_of_everything() {
        let of = |p: Profile| {
            [
                p.subscriptions(),
                p.sends(),
                p.announced(),
                p.engines(),
                p.engines_counted(),
                p.sessions(),
                p.session_queue_bytes(),
                p.audio_bytes() as usize,
            ]
        };
        let (ordinary, small) = (of(Profile::default()), of(Profile::Small));
        assert_eq!(ordinary, [32, 16, 1024, 1024, 2048, 16, 1 << 20, 128 << 20]);
        assert!(small.iter().zip(&ordinary).all(|(s, o)| s < o));
    }
}

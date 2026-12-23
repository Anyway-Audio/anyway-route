// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

//! Which of the patch's streams and sends run, where the patch has more of them on than the
//! engine's profile takes (it was made on a larger one, say). An engine that would not start for
//! that would be a device in a rack that is silent for one stream too many: the first that fit
//! run, the others are held, and nothing that runs is cut off for another.
//!
//! **What sounded before a restart sounds after it**, with nothing kept for that: switching on,
//! or adding, one that would be held is refused, so every one that is held stands after all that
//! run in the patch's order, whatever is edited, and the first that fit are always the ones that
//! run.

use std::collections::BTreeSet;

use anyway_stream_proto::sdp::Sdp;

use crate::patch::{Patch, SendStream, Subscription};
use crate::profile::{audio_bytes, that_run};

/// What of the patch runs, and what is on and held.
#[derive(Clone, Debug, Default)]
pub(crate) struct Running {
    subs: BTreeSet<u32>,
    sends: BTreeSet<u32>,
    pub(crate) subs_held: BTreeSet<u32>,
    pub(crate) sends_held: BTreeSet<u32>,
}

/// The ids of those that are on, in the patch's order.
fn on(all: impl Iterator<Item = (u32, bool)>) -> Vec<u32> {
    all.filter(|(_, on)| *on).map(|(id, _)| id).collect()
}

fn subs_on(patch: &Patch) -> Vec<u32> {
    on(patch.subscriptions.iter().map(|s| (s.id, s.enabled)))
}

impl Running {
    /// Of `patch`, when `was` was before.
    pub(crate) fn of(patch: &Patch, was: &Running) -> Running {
        let run = |on: &[u32], most: usize, was: &BTreeSet<u32>| {
            let run = that_run(on, most, was);
            let held = on.iter().filter(|id| !run.contains(id)).copied().collect();
            (run, held)
        };
        let sends = on(patch.sends.iter().map(|s| (s.id, s.enabled)));
        let profile = patch.profile;
        let (subs, subs_held) = run(&subs_on(patch), profile.subscriptions(), &was.subs);
        let (sends, sends_held) = run(&sends, profile.sends(), &was.sends);
        Running {
            subs,
            sends,
            subs_held,
            sends_held,
        }
    }

    /// Those held now that were not, and those no longer held.
    pub(crate) fn changed(&self, now: &Running) -> Vec<u32> {
        let subs = self.subs_held.symmetric_difference(&now.subs_held);
        let sends = self.sends_held.symmetric_difference(&now.sends_held);
        subs.chain(sends).copied().collect()
    }

    /// What the received audio of those that run takes, in bytes.
    pub(crate) fn audio(&self, patch: &Patch) -> u64 {
        let run = patch.subscriptions.iter();
        run.filter(|s| self.subs.contains(&s.id))
            .map(audio_of)
            .sum()
    }

    /// How many that run must be switched off for held `id` to run: those held before it in the
    /// patch's order have the first places that come free.
    pub(crate) fn off_for(&self, patch: &Patch, id: u32) -> usize {
        let subs = patch.subscriptions.iter().map(|s| s.id);
        let sends = patch.sends.iter().map(|s| s.id);
        let count = |ids: &mut dyn Iterator<Item = u32>, held: &BTreeSet<u32>| {
            let before = ids.take_while(|i| *i != id);
            before.filter(|i| held.contains(i)).count() + 1
        };
        if self.subs_held.contains(&id) {
            count(&mut subs.into_iter(), &self.subs_held)
        } else {
            count(&mut sends.into_iter(), &self.sends_held)
        }
    }

    pub(crate) fn holds(&self, id: u32) -> bool {
        self.subs_held.contains(&id) || self.sends_held.contains(&id)
    }

    /// The first of `patch` that is on, was not on in `was`, and would be held.
    pub(crate) fn newly_held<'a>(&self, patch: &'a Patch, was: &Patch) -> Option<NewlyHeld<'a>> {
        let sub = patch.subscriptions.iter().find(|s| {
            self.subs_held.contains(&s.id) && was.get(s.id).is_none_or(|old| !old.enabled)
        });
        let send = patch.sends.iter().find(|s| {
            self.sends_held.contains(&s.id) && was.send(s.id).is_none_or(|old| !old.enabled)
        });
        sub.map(NewlyHeld::Subscription)
            .or(send.map(NewlyHeld::Send))
    }
}

/// How many of its stream's channels a subscription uses here.
pub(crate) fn channels_used(sub: &Subscription) -> u16 {
    let used: BTreeSet<u16> = sub.map.iter().map(|m| m.channel).collect();
    used.len() as u16
}

/// What its received audio takes: at the sample rate of the description it holds, or 48 kHz
/// while it has none.
pub(crate) fn audio_of(sub: &Subscription) -> u64 {
    let sdp = sub.paths.first().and_then(|p| p.sdp.as_deref());
    let rate = sdp
        .and_then(|text| Sdp::parse(text).ok())
        .and_then(|sdp| sdp.streams().first().map(|s| s.sample_rate));
    match channels_used(sub) {
        0 => 0,
        used => audio_bytes(rate.unwrap_or(48_000), used),
    }
}

/// See [`Running::newly_held`].
pub(crate) enum NewlyHeld<'a> {
    Subscription(&'a Subscription),
    Send(&'a SendStream),
}

// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

//! Live levels: what the engine is asked to measure, and what a level reads as, for the page
//! and the phone alike (docs/design/live-levels.md).

pub use anyway_control_face::meters::{Level, MeterFrame, PERIOD_MS};

use crate::patch::Patch;

/// The channels to be measured, in the order the AES70 face tells them.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct LevelPlan {
    /// The card's inputs and outputs in use.
    pub inputs: usize,
    pub outputs: usize,
    /// The other sound outputs listed: the number of each one's first output, and how many it
    /// has. Told after the card's, in this order, as the ports are: by place, not by number.
    pub more: Vec<(u16, usize)>,
    /// By output: the subscription routed to it and its stream's channel, from 0.
    pub receives: Vec<Option<(u32, u16)>>,
    /// Each send's ID and channels, in the order of the transport object's output endpoints.
    pub sends: Vec<(u32, usize)>,
}

impl LevelPlan {
    pub fn of(patch: &Patch) -> LevelPlan {
        LevelPlan::with(patch, Vec::new())
    }

    /// The same, with these other sound outputs beside the card.
    pub fn with(patch: &Patch, more: Vec<(u16, usize)>) -> LevelPlan {
        let outputs = patch.active_outputs().len();
        let mut receives = vec![None; outputs + more.iter().map(|(_, n)| n).sum::<usize>()];
        let place = |output: u16| {
            let mut from = outputs;
            for &(first, n) in &more {
                if let Some(at) = output.checked_sub(first).map(usize::from) {
                    if at < n {
                        return Some(from + at);
                    }
                }
                from += n;
            }
            usize::from(output).checked_sub(1).filter(|o| *o < outputs)
        };
        for s in &patch.subscriptions {
            for m in &s.map {
                if let Some(slot) = place(m.output).and_then(|o| receives.get_mut(o)) {
                    *slot = m.channel.checked_sub(1).map(|c| (s.id, c));
                }
            }
        }
        LevelPlan {
            inputs: patch.active_inputs().len(),
            outputs,
            more,
            receives,
            sends: patch
                .sends
                .iter()
                .map(|s| (s.id, s.sources.len()))
                .collect(),
        }
    }

    /// The plan's channels, none measured.
    pub fn unmeasured(&self) -> MeterFrame {
        let sends: Vec<usize> = self.sends.iter().map(|(_, n)| *n).collect();
        MeterFrame::sized(self.inputs, self.receives.len(), &sends)
    }
}

/// Who measures: the engine. Called from the control side, never from an audio thread.
pub trait LevelSource: Send {
    /// Somebody watches, or nobody does any more: measure, or stop.
    fn watch(&mut self, on: bool);
    /// What was measured since the last call, in the plan's shape; None for a channel that was
    /// not.
    fn read(&mut self, plan: &LevelPlan) -> MeterFrame;
}

/// A peak below this is silence: the noise of an open preamplifier is under it, speech in the
/// next room is not.
pub const SILENT_BELOW_DBFS: f64 = -60.0;
/// A peak from this on has reached full scale (within a step of 16-bit audio).
pub const CLIP_FROM_DBFS: f64 = anyway_control_face::meters::CLIP_DBFS as f64;
/// The lengths a meter's bar has while there is signal.
pub const BAR_STEPS: u8 = 12;

/// What a channel's meter shows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Presence {
    /// Nothing is known of it: never shown as silence.
    NotMeasured,
    Silent,
    /// Signal, and how long the bar is: 1 to [`BAR_STEPS`].
    Signal(u8),
    Clip,
}

impl Presence {
    /// Of a peak in dBFS, as the engine tells it (NaN: not measured).
    pub fn of(peak_db: f64) -> Presence {
        if peak_db.is_nan() {
            Presence::NotMeasured
        } else if peak_db >= CLIP_FROM_DBFS {
            Presence::Clip
        } else if peak_db < SILENT_BELOW_DBFS {
            Presence::Silent
        } else {
            let part = (peak_db - SILENT_BELOW_DBFS) / -SILENT_BELOW_DBFS;
            let step = (part * f64::from(BAR_STEPS)).floor() as u8;
            Presence::Signal((step + 1).min(BAR_STEPS))
        }
    }

    /// As one number, for a page: 0 not measured, 1 silent, 1 + the bar's length, 255 clip.
    pub fn code(self) -> u8 {
        match self {
            Presence::NotMeasured => 0,
            Presence::Silent => 1,
            Presence::Signal(n) => 1 + n,
            Presence::Clip => 255,
        }
    }
}

/// The code of each channel of a list of peak and RMS readings ([`Presence::code`]).
pub fn codes(readings: &[f64]) -> Vec<u8> {
    readings
        .as_chunks::<2>()
        .0
        .iter()
        .map(|[peak, _]| Presence::of(*peak).code())
        .collect()
}

/// A channel's level in words: "-18 dBFS peak, -24 RMS", "silent", "not measured", and with
/// "clip" before the numbers when it clipped.
pub fn words(peak_db: f64, rms_db: f64) -> String {
    let numbers = || format!("{} dBFS peak, {} RMS", whole(peak_db), whole(rms_db));
    match Presence::of(peak_db) {
        Presence::NotMeasured => "not measured".into(),
        Presence::Silent => "silent".into(),
        Presence::Signal(_) => numbers(),
        Presence::Clip => format!("clip, {}", numbers()),
    }
}

/// A level to the whole dB, never "-0".
fn whole(db: f64) -> i32 {
    db.round() as i32
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_is_not_measured_is_never_silence() {
        assert_eq!(Presence::of(f64::NAN), Presence::NotMeasured);
        assert_eq!(Presence::of(-144.0), Presence::Silent);
        assert_eq!(Presence::of(f64::NEG_INFINITY), Presence::Silent);
        assert_eq!(words(f64::NAN, f64::NAN), "not measured");
        assert_eq!(words(-144.0, -144.0), "silent");
        assert_eq!(codes(&[f64::NAN, f64::NAN, -144.0, -144.0]), [0, 1]);
    }

    #[test]
    fn a_bar_grows_from_the_silence_threshold_to_full_scale_and_clip_is_apart() {
        assert_eq!(Presence::of(-60.01), Presence::Silent);
        assert_eq!(Presence::of(-60.0), Presence::Signal(1));
        assert_eq!(Presence::of(-30.0), Presence::Signal(7));
        assert_eq!(Presence::of(-0.01), Presence::Signal(BAR_STEPS));
        assert_eq!(Presence::of(0.0), Presence::Clip);
        // The largest positive sample of 16-bit audio has clipped too.
        assert_eq!(
            Presence::of(20.0 * (32767.0f64 / 32768.0).log10()),
            Presence::Clip
        );
        let mut last = 0;
        for tenth in -600..0 {
            let Presence::Signal(n) = Presence::of(f64::from(tenth) / 10.0) else {
                panic!("{tenth}")
            };
            assert!(n >= last);
            last = n;
        }
        assert_eq!(last, BAR_STEPS);
        assert_eq!(words(-18.4, -23.6), "-18 dBFS peak, -24 RMS");
        assert_eq!(words(0.0, -3.01), "clip, 0 dBFS peak, -3 RMS");
        assert_eq!(words(-0.4, -9.0), "0 dBFS peak, -9 RMS");
    }
}

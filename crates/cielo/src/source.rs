// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! Where the sends' audio comes from: a sound device's input, or a tone a test can hear.

use std::sync::{Arc, Mutex, PoisonError};

use paradiso::capture::{CaptureSource, DEFAULT_CAPTURE_DELAY_MS};
use paradiso::clock::{ClockModel, MediaClock};
use paradiso::send_session::{PacketSource, SAMPLE_RATE};
use paradiso_audio::Input;

/// One send's audio: the packets, and how many of them had to be sent without the audio they
/// should have carried (a source gap).
pub trait SendFeed: PacketSource + Send {
    /// Packets sent without their audio, since the feed was made; read after each packet.
    fn source_gaps(&self) -> u64 {
        0
    }
}

/// The input a send is fed from: a sound device, or a test's tone.
pub trait SoundSource: Send {
    /// Its inputs.
    fn channels(&self) -> usize;
    /// Its last fatal error (it was unplugged); `None` while it captures.
    fn failed(&self) -> Option<String>;
    /// A feed of the inputs in `pick` (numbered from 0), in that order, one stream channel each.
    fn packet_source(&mut self, pick: &[u16]) -> Result<Box<dyn SendFeed>, String>;
}

/// Opens the input device; called at start and again while it is missing.
pub type SourceOpener = Box<dyn FnMut() -> Result<Box<dyn SoundSource>, String> + Send>;

/// A sound device's input, through Paradiso's [`Input`]; each feed is a [`CaptureSource`] at
/// the default capture delay.
pub struct DeviceSource(pub Input);

impl DeviceSource {
    /// Opens the default input device, or the one `device_name_part` names.
    pub fn open(device_name_part: Option<&str>) -> Result<DeviceSource, String> {
        Input::open(device_name_part)
            .map(DeviceSource)
            .map_err(|e| e.to_string())
    }

    pub fn description(&self) -> &str {
        &self.0.description
    }
}

/// A capture source, with its gaps counted: packets that needed audio not yet captured, or
/// that were asked for at a length other than the pick's.
struct Captured {
    source: CaptureSource,
    gaps: u64,
}

impl PacketSource for Captured {
    fn fill(
        &mut self,
        frame: i64,
        model: &ClockModel,
        media: &MediaClock,
        samples: &mut [f32],
    ) -> i64 {
        let mismatched = self.source.mismatched_packets();
        let first = self.source.fill(frame, model, media, samples);
        let short = self.source.take_margin_ms().is_some_and(|m| m < 0.0);
        if short || self.source.mismatched_packets() != mismatched {
            self.gaps += 1;
        }
        first
    }
}

impl SendFeed for Captured {
    fn source_gaps(&self) -> u64 {
        self.gaps
    }
}

impl SoundSource for DeviceSource {
    fn channels(&self) -> usize {
        self.0.channels()
    }

    fn failed(&self) -> Option<String> {
        self.0.failed()
    }

    fn packet_source(&mut self, pick: &[u16]) -> Result<Box<dyn SendFeed>, String> {
        let source = CaptureSource::new(
            self.0.reader(),
            self.0.channels(),
            self.0.rate(),
            pick,
            DEFAULT_CAPTURE_DELAY_MS,
        )
        .map_err(|e| e.to_string())?;
        Ok(Box::new(Captured { source, gaps: 0 }))
    }
}

/// The tone's frequency.
pub const TONE_HZ: f64 = 1000.0;

/// The level of a tone source's input `port` (from 0): -6 dBFS for the first, -12 for the
/// second, and so on, so that a test can tell which input a stream channel carries.
pub fn tone_level_db(port: u16) -> f64 {
    -6.0 * (f64::from(port) + 1.0)
}

/// A source of `channels` inputs, each a 1 kHz tone at its own level (see [`tone_level_db`]).
/// Clones share whether it has failed, so a test can unplug it.
#[derive(Clone)]
pub struct ToneSource {
    channels: usize,
    failed: Arc<Mutex<Option<String>>>,
}

impl ToneSource {
    pub fn new(channels: usize) -> ToneSource {
        ToneSource {
            channels,
            failed: Arc::new(Mutex::new(None)),
        }
    }

    /// `failed` returns it from then on.
    pub fn fail(&self, why: &str) {
        *self.failed.lock().unwrap_or_else(PoisonError::into_inner) = Some(why.to_string());
    }
}

/// A pick of a tone source's inputs.
struct ToneFeed {
    /// The amplitude of each stream channel.
    amplitudes: Vec<f32>,
    phase: f64,
    step: f64,
}

impl PacketSource for ToneFeed {
    fn fill(&mut self, frame: i64, _: &ClockModel, _: &MediaClock, samples: &mut [f32]) -> i64 {
        for frame_samples in samples.chunks_exact_mut(self.amplitudes.len()) {
            let s = self.phase.sin() as f32;
            for (out, a) in frame_samples.iter_mut().zip(&self.amplitudes) {
                *out = a * s;
            }
            self.phase = (self.phase + self.step) % std::f64::consts::TAU;
        }
        frame
    }
}

impl SendFeed for ToneFeed {}

impl SoundSource for ToneSource {
    fn channels(&self) -> usize {
        self.channels
    }

    fn failed(&self) -> Option<String> {
        self.failed
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }

    fn packet_source(&mut self, pick: &[u16]) -> Result<Box<dyn SendFeed>, String> {
        if pick.is_empty() || pick.len() > crate::core::patch::MAX_SEND_CHANNELS {
            return Err(format!("a pick of {} inputs cannot be sent", pick.len()));
        }
        if let Some(beyond) = pick.iter().find(|&&p| usize::from(p) >= self.channels) {
            return Err(format!(
                "input {} is picked and the source has {} inputs",
                beyond + 1,
                self.channels
            ));
        }
        Ok(Box::new(ToneFeed {
            amplitudes: pick
                .iter()
                .map(|&p| 10f64.powf(tone_level_db(p) / 20.0) as f32)
                .collect(),
            phase: 0.0,
            step: std::f64::consts::TAU * TONE_HZ / f64::from(SAMPLE_RATE),
        }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use paradiso::send_session::{check_channels, FRAMES_PER_PACKET};

    use crate::core::patch::MAX_SEND_CHANNELS;

    #[test]
    fn max_send_channels_is_paradisos_cap() {
        let cap = u16::try_from(MAX_SEND_CHANNELS).unwrap();
        assert!(check_channels(cap).is_ok());
        assert!(check_channels(cap + 1).is_err());
        let mut tone = ToneSource::new(16);
        let pick: Vec<u16> = (0..cap).collect();
        assert!(tone.packet_source(&pick).is_ok());
        let more: Vec<u16> = (0..=cap).collect();
        assert!(tone.packet_source(&more).is_err());
    }

    #[test]
    fn a_tone_source_gives_each_port_its_level_in_pick_order() {
        let mut tone = ToneSource::new(4);
        let pick = [3u16, 0, 2, 0];
        let mut feed = tone.packet_source(&pick).unwrap();
        let model = ClockModel::fixed(0, 0);
        let media = MediaClock {
            sample_rate: SAMPLE_RATE,
            offset: 0,
        };
        // 20 packets: 20 ms, twenty periods of the tone.
        let mut all = Vec::new();
        for n in 0..20 {
            let mut samples = vec![0f32; FRAMES_PER_PACKET as usize * pick.len()];
            let frame = n * i64::from(FRAMES_PER_PACKET);
            assert_eq!(feed.fill(frame, &model, &media, &mut samples), frame);
            all.extend(samples);
        }
        for (channel, &port) in pick.iter().enumerate() {
            let peak = all
                .iter()
                .skip(channel)
                .step_by(pick.len())
                .fold(0f32, |p, s| p.max(s.abs()));
            let level = 20.0 * f64::from(peak).log10();
            assert!(
                (level - tone_level_db(port)).abs() < 0.1,
                "channel {} carries input {} at {level:.2} dBFS",
                channel + 1,
                port + 1
            );
        }
        assert_eq!(feed.source_gaps(), 0);
        assert_eq!(tone_level_db(0), -6.0);
        assert_eq!(tone_level_db(3), -24.0);
    }

    #[test]
    fn a_tone_pick_beyond_its_inputs_is_refused_and_a_failure_is_shared() {
        let mut tone = ToneSource::new(2);
        let refused = tone.packet_source(&[0, 2]).err().unwrap();
        assert_eq!(refused, "input 3 is picked and the source has 2 inputs");
        assert!(tone.packet_source(&[]).is_err());
        let held = tone.clone();
        assert_eq!(held.failed(), None);
        tone.fail("unplugged");
        assert_eq!(held.failed().as_deref(), Some("unplugged"));
    }
}

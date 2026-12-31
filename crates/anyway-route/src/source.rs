// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

//! Where the sends' audio comes from: a sound device's input, or a tone a test can hear.

use std::sync::{Arc, Mutex, PoisonError};

use anyway_stream::capture::{CaptureReader, CaptureSource, DEFAULT_CAPTURE_DELAY_MS};
use anyway_stream::clock::{ClockModel, MediaClock};
use anyway_stream::send_session::{PacketSource, SAMPLE_RATE};
use anyway_stream_audio::{Input, InputProbe};

use crate::levels::InputPoint;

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
    /// Whether it gives audio all the time while it is open, so that a stop is a fault (a sound
    /// device); a virtual card may rest while no program plays to it.
    fn never_rests(&self) -> bool {
        false
    }
    /// How long after its capture its audio is sent, in ms; None for one that captures nothing.
    fn delay_ms(&self) -> Option<f64> {
        None
    }
    /// Its captured inputs, to read their levels from; None for one that captures nothing.
    fn input_point(&self) -> Option<InputPoint> {
        None
    }
}

/// Opens the input device; called at start and again while it is missing.
pub type SourceOpener = Box<dyn FnMut() -> Result<Box<dyn SoundSource>, String> + Send>;

/// A sound device's input, through Anyway Stream's [`Input`]; each feed is a [`CaptureSource`] at
/// the delay the device needs ([`Input::capture_delay_ms`]).
pub struct DeviceSource {
    input: Input,
}

impl DeviceSource {
    /// Opens the default input device, or the one `device_name_part` names. A USB card's own
    /// hardware on Linux is sent sooner than any other input ([`Input::open_short`]).
    pub fn open(device_name_part: Option<&str>) -> Result<DeviceSource, String> {
        crate::alsa_quiet::quiet_this_thread();
        Input::open_short(device_name_part, |_| {})
            .map(|input| DeviceSource { input })
            .map_err(|e| e.to_string())
    }

    /// [`DeviceSource::open`], but read and sent as every other input is, in step with them.
    pub fn open_in_step(device_name_part: Option<&str>) -> Result<DeviceSource, String> {
        crate::alsa_quiet::quiet_this_thread();
        Input::open(device_name_part)
            .map(|input| DeviceSource { input })
            .map_err(|e| e.to_string())
    }

    /// Reads the input device's inputs (the default device, or the one `device_name_part`
    /// names, found as [`DeviceSource::open`] finds it) without opening it: no stream is built
    /// or started, so the device's input stays off (on a Mac, no microphone indicator). Fails
    /// as [`DeviceSource::open`] does when the device is not found, will not give its
    /// configuration or has no inputs; a sample format `open` cannot capture is not checked
    /// here, and fails at the open.
    pub fn probe(device_name_part: Option<&str>) -> Result<InputProbe, String> {
        crate::alsa_quiet::quiet_this_thread();
        Input::probe(device_name_part).map_err(|e| e.to_string())
    }

    pub fn description(&self) -> &str {
        &self.input.description
    }
}

/// A capture source, with its gaps counted: packets that needed audio not yet captured, or
/// that were asked for at a length other than the pick's.
///
/// Its packets are stamped as sent, not as captured. [`CaptureSource`] gives the frame its audio
/// was captured at, its delay (12 or 25 ms) before the packet leaves, and a packet stamped
/// so arrives that much and 1 ms after its timestamp: a receiver with a short fixed delay (Dante's in AES67
/// mode has 2 ms) has nowhere to play it, and one of ours raises its own delay to reach it. So
/// the frame asked for is given back: the stream says when a sound was sent, not when it was
/// captured. Sounds captured together keep one timestamp, on one engine or several, where their
/// feeds are late by the same delay: all but a USB card's own hardware on Linux, which is sent
/// 13 ms sooner unless it is opened in step ([`DeviceSource::open_in_step`]).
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
        // The audio is the capture source's; the frame it was captured at is left aside.
        let _captured_at = self.source.fill(frame, model, media, samples);
        let short = self.source.take_margin_ms().is_some_and(|m| m < 0.0);
        if short || self.source.mismatched_packets() != mismatched {
            self.gaps += 1;
        }
        frame
    }
}

impl SendFeed for Captured {
    fn source_gaps(&self) -> u64 {
        self.gaps
    }
}

impl SoundSource for DeviceSource {
    fn channels(&self) -> usize {
        self.input.channels()
    }

    fn failed(&self) -> Option<String> {
        self.input.failed()
    }

    fn delay_ms(&self) -> Option<f64> {
        Some(self.input.capture_delay_ms())
    }

    fn packet_source(&mut self, pick: &[u16]) -> Result<Box<dyn SendFeed>, String> {
        let i = &self.input;
        captured_at(
            i.reader(),
            i.channels(),
            i.rate(),
            pick,
            i.capture_delay_ms(),
        )
    }

    fn never_rests(&self) -> bool {
        true
    }

    fn input_point(&self) -> Option<InputPoint> {
        Some(InputPoint {
            reader: self.input.reader(),
            channels: self.input.channels(),
            rate: self.input.rate(),
        })
    }
}

/// A feed from a capture buffer at the default capture delay, its gaps counted: what a sound
/// device's input gives, and the system card's inputs too. Its packets are stamped as sent
/// (see `Captured`).
pub fn captured(
    reader: CaptureReader,
    channels: usize,
    rate: u32,
    pick: &[u16],
) -> Result<Box<dyn SendFeed>, String> {
    captured_at(reader, channels, rate, pick, DEFAULT_CAPTURE_DELAY_MS)
}

/// [`captured`] at a delay of its own.
fn captured_at(
    reader: CaptureReader,
    channels: usize,
    rate: u32,
    pick: &[u16],
    delay_ms: f64,
) -> Result<Box<dyn SendFeed>, String> {
    let source =
        CaptureSource::new(reader, channels, rate, pick, delay_ms).map_err(|e| e.to_string())?;
    Ok(Box::new(Captured { source, gaps: 0 }))
}

/// The frequency of a tone source's input `port` (from 0): 1000 Hz for the first, 1500 for the
/// second, and so on, so that a test can tell which input a stream channel carries by its pitch
/// as well as by its level (an input swapped for one of the same level, or carried twice, shows).
pub fn tone_hz(port: u16) -> f64 {
    1000.0 + 500.0 * f64::from(port)
}

/// The level of a tone source's input `port` (from 0): -6 dBFS for the first, -12 for the
/// second, and so on, so that a test can tell which input a stream channel carries.
pub fn tone_level_db(port: u16) -> f64 {
    -6.0 * (f64::from(port) + 1.0)
}

/// A source of `channels` inputs, each a tone at its own frequency and level (see [`tone_hz`]
/// and [`tone_level_db`]).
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
    /// The phase and the step of each stream channel's tone, in radians.
    phases: Vec<f64>,
    steps: Vec<f64>,
}

impl PacketSource for ToneFeed {
    fn fill(&mut self, frame: i64, _: &ClockModel, _: &MediaClock, samples: &mut [f32]) -> i64 {
        for frame_samples in samples.chunks_exact_mut(self.amplitudes.len()) {
            for (c, out) in frame_samples.iter_mut().enumerate() {
                *out = self.amplitudes[c] * self.phases[c].sin() as f32;
                self.phases[c] = (self.phases[c] + self.steps[c]) % std::f64::consts::TAU;
            }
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
            phases: vec![0.0; pick.len()],
            steps: pick
                .iter()
                .map(|&p| std::f64::consts::TAU * tone_hz(p) / f64::from(SAMPLE_RATE))
                .collect(),
        }))
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use std::net::Ipv4Addr;

    use anyway_stream::capture;
    use anyway_stream::net;
    use anyway_stream::proto::rtp::RtpPacket;
    use anyway_stream::send_session::{
        check_channels, SecondaryLeg, SendConfig, SendSession, FRAMES_PER_PACKET,
    };

    use crate::core::patch::MAX_SEND_CHANNELS;

    /// The number a captured frame holds in each of the card's two channels: a ramp, so that a
    /// frame read twice, dropped or moved shows.
    fn ramp(frame: i64) -> [f32; 2] {
        let v = frame.rem_euclid(4_800) as f32 / 4_800.0 - 0.5;
        [v, -v / 2.0]
    }

    /// A sound device's input captured now, on a thread of its own: 10 ms blocks of a
    /// 1 kHz tone at -20 dBFS on both channels, each with the time its first frame was taken.
    pub(crate) struct Mic {
        pub(crate) reader: CaptureReader,
        stop: Arc<std::sync::atomic::AtomicBool>,
        thread: Option<std::thread::JoinHandle<()>>,
    }

    impl Mic {
        pub(crate) fn start() -> Mic {
            use std::sync::atomic::{AtomicBool, Ordering};
            let (mut writer, reader) = capture::buffer(2, SAMPLE_RATE, 65_536);
            let stop = Arc::new(AtomicBool::new(false));
            let stopping = stop.clone();
            let began = net::local_now_ns();
            let thread = std::thread::spawn(move || {
                for block in 0i64.. {
                    // A card hands a block over once its last frame is taken.
                    net::sleep_until(began + (block + 1) * 10_000_000);
                    if stopping.load(Ordering::Relaxed) {
                        return;
                    }
                    let samples: Vec<f32> = (0..480)
                        .flat_map(|n| {
                            let t = (block * 480 + n) as f64 / f64::from(SAMPLE_RATE);
                            [0.1 * (std::f64::consts::TAU * 1000.0 * t).sin() as f32; 2]
                        })
                        .collect();
                    writer.write(&samples, began + block * 10_000_000);
                }
            });
            Mic {
                reader,
                stop,
                thread: Some(thread),
            }
        }
    }

    impl Drop for Mic {
        fn drop(&mut self) {
            self.stop.store(true, std::sync::atomic::Ordering::Relaxed);
            if let Some(thread) = self.thread.take() {
                let _ = thread.join();
            }
        }
    }

    /// A captured feed says each packet's audio was taken when the packet is sent, not the
    /// capture delay before; the audio itself is what the capture source reads, bit for bit.
    #[test]
    fn a_captured_feed_is_stamped_as_sent_and_its_audio_is_untouched() {
        let (mut writer, reader) = capture::buffer(2, SAMPLE_RATE, 65_536);
        for block in 0..100i64 {
            let samples: Vec<f32> = (0..480).flat_map(|n| ramp(block * 480 + n)).collect();
            writer.write(&samples, block * 10_000_000);
        }
        let model = ClockModel::fixed(0, 0);
        let media = MediaClock {
            sample_rate: SAMPLE_RATE,
            offset: 0,
        };
        let pick = [1u16, 0, 1];
        let mut feed = captured(reader.clone(), 2, SAMPLE_RATE, &pick).unwrap();
        let mut plain =
            CaptureSource::new(reader, 2, SAMPLE_RATE, &pick, DEFAULT_CAPTURE_DELAY_MS).unwrap();
        let mut heard = 0.0f32;
        for packet in 0..500 {
            let frame = 24_000 + packet * i64::from(FRAMES_PER_PACKET);
            let (mut ours, mut theirs) = ([0f32; 48 * 3], [0f32; 48 * 3]);
            assert_eq!(feed.fill(frame, &model, &media, &mut ours), frame);
            assert_eq!(
                plain.fill(frame, &model, &media, &mut theirs),
                frame - 1_200
            );
            let bits = |s: &[f32]| s.iter().map(|x| x.to_bits()).collect::<Vec<_>>();
            assert_eq!(bits(&ours), bits(&theirs), "packet {packet}");
            heard = ours.iter().fold(heard, |p, s| p.max(s.abs()));
        }
        assert!(heard > 0.4, "{heard}");
        assert_eq!(feed.source_gaps(), 0);
    }

    /// How long after its timestamp each packet of these feeds arrived, in ms, less how late the
    /// machine woke to send it: 400 packets of each, in turns packet by packet, as one stream on
    /// two paths. The two paths carry the same packet, bit for bit. And how late the machine woke,
    /// in ms, for all of them.
    fn behind_their_timestamps(
        interface: Ipv4Addr,
        feeds: [&mut dyn SendFeed; 2],
    ) -> ([Vec<f64>; 2], Vec<f64>) {
        let groups = [251, 252].map(|last| Ipv4Addr::new(239, 69, 251, last));
        let sockets = groups.map(|group| {
            let socket = net::open_receiver(group, 5251, interface, true).expect("a member");
            socket
                .set_read_timeout(Some(std::time::Duration::from_secs(2)))
                .unwrap();
            socket
        });
        let mut config = SendConfig::new("anyway-route stamped as sent", 2);
        config.destination = Some(groups[0]);
        config.port = 5251;
        let mut second = SecondaryLeg::new(interface);
        second.destination = Some(groups[1]);
        config.secondary = Some(second);
        let model = ClockModel::fixed(net::local_now_ns(), net::system_tai_ns());
        let mut session = SendSession::open(interface, config, None, model).unwrap();
        let media = MediaClock {
            sample_rate: SAMPLE_RATE,
            offset: session.stream().media_clock_offset.unwrap_or(0),
        };
        let (mut behind, mut woken) = ([Vec::new(), Vec::new()], Vec::new());
        while woken.len() < 800 {
            // 0, 1, 1, 0: neither is always the one after the other, nor the one sent as a
            // block of the microphone's comes in.
            let which = [0, 1, 1, 0][woken.len() % 4];
            let sent = session.send_next(&mut *feeds[which]);
            if sent.resynced {
                continue;
            }
            let late_ms = sent.late_ns as f64 / 1e6;
            let mut packets = [[0u8; 2048]; 2];
            let mut lengths = [0; 2];
            for leg in 0..2 {
                lengths[leg] = sockets[leg].recv(&mut packets[leg]).expect("the packet");
                if leg == 0 {
                    let now = media.timestamp_at(model.ptp_ns(net::local_now_ns()));
                    let packet = RtpPacket::parse(&packets[0][..lengths[0]]).unwrap();
                    let frames = now.wrapping_sub(packet.header.timestamp) as i32;
                    behind[which].push(f64::from(frames) / 48.0 - late_ms);
                }
            }
            assert_eq!(packets[0][..lengths[0]], packets[1][..lengths[1]]);
            woken.push(late_ms);
        }
        (behind, woken)
    }

    /// On the network: a packet of captured audio arrives as soon after its timestamp as one of
    /// a tone does, so that a receiver with a short fixed delay can play it, and the same on both
    /// paths of a stream sent twice. How late a computer wakes to send is its own (about 0.1 ms on
    /// most, 1.5 and 2 ms in one run on a rented virtual Mac), so it is measured for each packet
    /// and taken off, and the two are sent in turns, packet by packet.
    #[test]
    fn a_captured_packet_arrives_as_soon_after_its_timestamp_as_a_tones_on_both_paths() {
        let Some(interface) = crate::discover::loopback() else {
            return;
        };
        let mic = Mic::start();
        let mut from_card = captured(mic.reader.clone(), 2, SAMPLE_RATE, &[0, 1]).unwrap();
        let mut from_tone = ToneSource::new(2).packet_source(&[0, 1]).unwrap();
        let (behind, woken) =
            behind_their_timestamps(interface, [&mut *from_tone, &mut *from_card]);
        // The median: a machine that holds the test off makes single packets late.
        let median = |mut all: Vec<f64>| {
            all.sort_by(f64::total_cmp);
            all[all.len() / 2]
        };
        let ([tone, card], woken) = (behind.map(median), median(woken));
        let said = format!(
            "behind its timestamp: a tone {tone:.2} ms, captured {card:.2} ms; woken {woken:.2} ms late"
        );
        eprintln!("{said}");
        // Stamped as captured it was 25 ms more than a tone's.
        assert!((card - tone).abs() < 0.25, "{said}");
        // Nor are both: a packet leaves once its last frame is there, 1 ms after its first.
        assert!(card < 25.0, "{said}");
    }

    /// All three sound sources (a device, the PipeWire card, the Mac card) make their feeds
    /// here: none makes a capture source of its own, which would be stamped otherwise. Read
    /// from the source, as each is built on its own system only.
    #[test]
    fn every_sound_source_makes_its_feeds_through_captured() {
        let src = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
        let (mut dirs, mut through) = (vec![src], Vec::new());
        while let Some(dir) = dirs.pop() {
            for entry in std::fs::read_dir(dir).unwrap() {
                let path = entry.unwrap().path();
                if path.is_dir() {
                    dirs.push(path);
                    continue;
                }
                let name = path.file_name().unwrap().to_string_lossy().into_owned();
                let text = std::fs::read_to_string(&path).unwrap_or_default();
                if text.contains("captured_at(i.reader()") || text.contains("::captured(reader") {
                    through.push(name.clone());
                }
                let own = ["new(", "for_stream("].map(|f| format!("CaptureSource::{f}"));
                assert!(
                    name == "source.rs" || !own.iter().any(|f| text.contains(f)),
                    "{name} makes a capture source of its own"
                );
            }
        }
        through.sort();
        assert_eq!(through, ["mac_card.rs", "pipewire_card.rs", "source.rs"]);
    }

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
        // Each channel's pitch, from its rising zero crossings over the 20 ms.
        for (channel, &port) in pick.iter().enumerate() {
            let samples: Vec<f32> = all
                .iter()
                .skip(channel)
                .step_by(pick.len())
                .copied()
                .collect();
            let rising = samples
                .windows(2)
                .filter(|w| w[0] < 0.0 && w[1] >= 0.0)
                .count();
            let hz = rising as f64 / 0.020;
            assert!(
                (hz - tone_hz(port)).abs() <= 50.0,
                "channel {} carries {hz} Hz, not input {}'s {} Hz",
                channel + 1,
                port + 1,
                tone_hz(port)
            );
        }
        assert_eq!(feed.source_gaps(), 0);
        assert_eq!(tone_hz(0), 1000.0);
        assert_eq!(tone_hz(2), 2000.0);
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

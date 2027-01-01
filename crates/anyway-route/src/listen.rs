// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

//! Listen in the browser: `GET /listen/<origin>/<session>?channels=1,2` on the page's listener (the
//! program serves it there), for the page's `<audio>`. Origin and session as GetStreamsSeen gives
//! them: the address of the SDP origin (`192.168.1.20`) and its session id, in decimal; channels
//! from 1, one or two of them (one is heard in both ears; default `1,2`, or `1` for a mono send).
//!
//! What is heard is one of the engine's own sends, as its thread fills it ([`crate::hear`]): the
//! listener joins the send's ring as a subscription to it does, and reads it every
//! [`LISTEN_EVERY`]. The answer is a WAV of 16 bit, two channels, at the send's rate, whose sizes
//! say "unknown" (0xFFFFFFFF), so that a browser plays it as it comes. A stream that is not one of
//! the engine's own sends is not heard here (404): a receiver of its own for those is not built.
//!
//! - **One listener on an engine:** another is refused (409) while it listens.
//! - **Never at a route's cost:** the send thread only ever try-locks the ring's slot, and writes
//!   only while somebody hears it; a send nobody hears costs nothing until a listener comes. The
//!   listener makes no ring above [`MAX_RING_BYTES`] (503) where no subscription has one already.
//! - **Ends:** when the page goes (the listener drops it and gives the ring back), or when the
//!   send has written nothing for [`QUIET_END`] (it was taken out).

use std::net::Ipv4Addr;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use anyway_stream::ring::RingReader;

use crate::hear::{HearOffer, HearSlot, KEPT_MS};

/// How often the listener reads the send's ring.
pub const LISTEN_EVERY: Duration = Duration::from_millis(20);

/// A ring the listener may make for a send that no subscription hears: 2 MB.
pub const MAX_RING_BYTES: usize = 2 << 20;

/// How long a send may write nothing before its listener ends.
pub const QUIET_END: Duration = Duration::from_secs(2);

/// The most read in one turn: 250 ms; a listener further behind starts again near the newest.
const MOST_MS: u32 = 250;

/// The engine's sends that may be listened to, and whether somebody listens.
#[derive(Default)]
pub struct Listen {
    offers: Mutex<Vec<HearOffer>>,
    taken: AtomicBool,
}

/// Why nobody may listen.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Refused {
    /// Not one of the engine's own sends, or no such channel (404).
    NotHere,
    /// Somebody listens already (409).
    Busy,
    /// No room for its ring (503).
    NoRoom,
}

impl Refused {
    /// What the answer says.
    pub fn said(self) -> &'static str {
        match self {
            Refused::NotHere => "not heard here",
            Refused::Busy => "somebody listens already",
            Refused::NoRoom => "no room to listen: the send is too large, or memory is short",
        }
    }
}

impl Listen {
    pub fn new() -> Arc<Listen> {
        Arc::default()
    }

    /// The engine's own open sends ([`crate::send_runner::SendPath::hears`]), at every pass: kept
    /// again only when another send opened or closed.
    pub fn set_offers(&self, offers: &[HearOffer]) {
        let mut held = self.offers.lock().unwrap_or_else(PoisonError::into_inner);
        let key = |o: &HearOffer| (o.generation, o.session_id, o.origin);
        if !held.iter().map(key).eq(offers.iter().map(key)) {
            *held = offers.to_vec();
        }
    }

    /// Whether somebody listens.
    pub fn taken(&self) -> bool {
        self.taken.load(Ordering::Relaxed)
    }

    /// A listener of `rest`, the target after `/listen/`.
    pub fn open(self: &Arc<Listen>, rest: &str) -> Result<Listener, Refused> {
        let (origin, session, channels) = parse(rest).ok_or(Refused::NotHere)?;
        let offer = {
            let offers = self.offers.lock().unwrap_or_else(PoisonError::into_inner);
            offers
                .iter()
                .find(|o| o.origin == origin && o.session_id == session)
                .cloned()
                .ok_or(Refused::NotHere)?
        };
        let picked = match channels {
            None if offer.channels == 1 => [0, 0],
            None => [0, 1],
            Some([a, b]) => [a, b],
        };
        if picked.iter().any(|&c| c >= offer.channels) {
            return Err(Refused::NotHere);
        }
        if self.taken.swap(true, Ordering::AcqRel) {
            return Err(Refused::Busy);
        }
        let bytes = ring_bytes(offer.rate, offer.channels);
        if offer.slot.users() == 0 && bytes > MAX_RING_BYTES {
            self.taken.store(false, Ordering::Release);
            return Err(Refused::NoRoom);
        }
        let reader = match offer.slot.join(offer.rate, offer.channels) {
            Ok(reader) => reader.of_channels(&picked),
            Err(_) => {
                self.taken.store(false, Ordering::Release);
                return Err(Refused::NoRoom);
            }
        };
        Ok(Listener {
            listen: self.clone(),
            slot: offer.slot.clone(),
            reader,
            rate: offer.rate,
            at: None,
            head: None,
            moved: Instant::now(),
            started: false,
            samples: Vec::new(),
        })
    }
}

/// What a send's ring takes, as [`HearSlot::join`] makes it.
fn ring_bytes(rate: u32, channels: u16) -> usize {
    (u64::from(rate) * KEPT_MS / 1000) as usize * usize::from(channels) * 4
}

/// `<origin>/<session>` and the channels asked for (from 0; one is given for both ears).
fn parse(rest: &str) -> Option<(Ipv4Addr, u64, Option<[u16; 2]>)> {
    let (path, query) = rest.split_once('?').unwrap_or((rest, ""));
    let (origin, session) = path.split_once('/')?;
    let origin: Ipv4Addr = origin.parse().ok()?;
    if session.is_empty() || !session.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let session: u64 = session.parse().ok()?;
    let mut channels = None;
    for pair in query.split('&').filter(|p| !p.is_empty()) {
        let (key, value) = pair.split_once('=')?;
        if key != "channels" || channels.is_some() {
            return None;
        }
        let list: Vec<u16> = value
            .split(',')
            .map(|c| c.parse::<u16>().ok().filter(|c| *c >= 1).map(|c| c - 1))
            .collect::<Option<_>>()?;
        channels = Some(match list[..] {
            [a] => [a, a],
            [a, b] => [a, b],
            _ => return None,
        });
    }
    Some((origin, session, channels))
}

/// One that listens: what the page's `<audio>` is sent, read from the send's ring.
pub struct Listener {
    listen: Arc<Listen>,
    slot: Arc<HearSlot>,
    reader: RingReader,
    rate: u32,
    /// The next frame to send.
    at: Option<u32>,
    /// The ring's head when last seen, and when it last moved.
    head: Option<u32>,
    moved: Instant,
    /// The WAV head is sent.
    started: bool,
    samples: Vec<f32>,
}

impl Listener {
    /// Appends to `out` what has come since the last turn (the WAV head first); false when it has
    /// ended (the send wrote nothing for [`QUIET_END`]). Never waits.
    pub fn fill(&mut self, out: &mut Vec<u8>) -> bool {
        self.fill_at(out, Instant::now())
    }

    fn fill_at(&mut self, out: &mut Vec<u8>, now: Instant) -> bool {
        if !self.started {
            out.extend_from_slice(&wav_head(self.rate));
            self.started = true;
        }
        let head = self.reader.head();
        if head != self.head {
            self.head = head;
            self.moved = now;
        } else if now.duration_since(self.moved) >= QUIET_END {
            return false;
        }
        let Some(head) = head else {
            return true;
        };
        let most = self.rate * MOST_MS / 1000;
        let at = match self.at {
            // Behind by more than a turn may hold, or ahead (the send started again): from a turn
            // before the newest.
            Some(at) if head.wrapping_sub(at) <= most => at,
            _ => head.wrapping_sub(self.rate * LISTEN_EVERY.as_millis() as u32 / 1000),
        };
        let frames = head.wrapping_sub(at) as usize;
        self.samples.clear();
        self.samples.resize(frames * 2, 0.0);
        self.reader.read(at, &mut self.samples);
        out.reserve(frames * 4);
        for s in &self.samples {
            let v = (s.clamp(-1.0, 1.0) * 32767.0).round() as i16;
            out.extend_from_slice(&v.to_le_bytes());
        }
        self.at = Some(head);
        true
    }
}

impl Drop for Listener {
    fn drop(&mut self) {
        self.slot.leave();
        self.listen.taken.store(false, Ordering::Release);
    }
}

/// A WAV head of 16 bit, two channels at `rate`, its sizes unknown (0xFFFFFFFF): a browser plays
/// it as it comes.
pub fn wav_head(rate: u32) -> [u8; 44] {
    let mut h = [0u8; 44];
    let mut put = |at: usize, bytes: &[u8]| h[at..at + bytes.len()].copy_from_slice(bytes);
    put(0, b"RIFF");
    put(4, &u32::MAX.to_le_bytes());
    put(8, b"WAVEfmt ");
    put(16, &16u32.to_le_bytes());
    put(20, &1u16.to_le_bytes());
    put(22, &2u16.to_le_bytes());
    put(24, &rate.to_le_bytes());
    put(28, &(rate * 4).to_le_bytes());
    put(32, &4u16.to_le_bytes());
    put(34, &16u16.to_le_bytes());
    put(36, b"data");
    put(40, &u32::MAX.to_le_bytes());
    h
}

#[cfg(test)]
mod tests {
    use super::*;
    use anyway_stream::clock::ClockModel;

    fn offer(channels: u16) -> HearOffer {
        HearOffer {
            origin: Ipv4Addr::new(192, 168, 1, 20),
            session_id: 77,
            name: "Mic".into(),
            rate: 48_000,
            channels,
            generation: 1,
            slot: HearSlot::new(),
        }
    }

    fn listen(offers: &[HearOffer]) -> Arc<Listen> {
        let listen = Listen::new();
        listen.set_offers(offers);
        listen
    }

    /// One packet of 48 frames, from `first`, each channel's sample its channel's number / 10.
    fn packet(slot: &HearSlot, first: i64, channels: u16) {
        let samples: Vec<f32> = (0..48)
            .flat_map(|_| (0..channels).map(|c| f32::from(c + 1) / 10.0))
            .collect();
        slot.put(first, &ClockModel::fixed(0, 0), &samples, 1);
    }

    #[test]
    fn the_wav_head_says_16_bit_two_channels_and_no_end() {
        let h = wav_head(48_000);
        assert_eq!(&h[0..4], b"RIFF");
        assert_eq!(&h[8..16], b"WAVEfmt ");
        assert_eq!(u16::from_le_bytes([h[22], h[23]]), 2);
        assert_eq!(u32::from_le_bytes(h[24..28].try_into().unwrap()), 48_000);
        assert_eq!(u32::from_le_bytes(h[28..32].try_into().unwrap()), 192_000);
        assert_eq!(u16::from_le_bytes([h[34], h[35]]), 16);
        assert_eq!(&h[36..40], b"data");
        assert_eq!(&h[40..44], &[0xFF; 4]);
        assert_eq!(&h[4..8], &[0xFF; 4]);
    }

    #[test]
    fn the_address_is_read_strictly() {
        let at = Ipv4Addr::new(10, 0, 0, 2);
        assert_eq!(parse("10.0.0.2/5"), Some((at, 5, None)));
        assert_eq!(
            parse("10.0.0.2/5?channels=3,4"),
            Some((at, 5, Some([2, 3])))
        );
        assert_eq!(parse("10.0.0.2/5?channels=2"), Some((at, 5, Some([1, 1]))));
        for bad in [
            "10.0.0.2",
            "10.0.0.2/",
            "10.0.0.2/+5",
            "10.0.0.2/5/6",
            "x/5",
            "10.0.0.2/5?channels=0",
            "10.0.0.2/5?channels=1,2,3",
            "10.0.0.2/5?channels=",
            "10.0.0.2/5?volume=3",
            "10.0.0.2/5?channels=1&channels=2",
        ] {
            assert_eq!(parse(bad), None, "{bad}");
        }
    }

    #[test]
    fn nobody_listens_and_the_send_does_nothing_for_it() {
        let o = offer(2);
        let l = listen(std::slice::from_ref(&o));
        // Offers alone make no ring: what the send thread puts is dropped at once.
        assert_eq!(o.slot.users(), 0);
        packet(&o.slot, 0, 2);
        assert_eq!(o.slot.last_ns(), None);
        assert!(!l.taken());
    }

    #[test]
    fn a_listener_hears_what_the_send_fills_as_16_bit_pairs() {
        let o = offer(2);
        let l = listen(std::slice::from_ref(&o));
        let mut ear = l.open("192.168.1.20/77?channels=2,1").unwrap();
        assert!(l.taken());
        assert_eq!(o.slot.users(), 1);
        let mut out = Vec::new();
        let t0 = Instant::now();
        assert!(ear.fill_at(&mut out, t0));
        assert_eq!(out.len(), 44, "the head, nothing written yet");
        packet(&o.slot, 0, 2);
        out.clear();
        assert!(ear.fill_at(&mut out, t0));
        packet(&o.slot, 48, 2);
        packet(&o.slot, 96, 2);
        out.clear();
        assert!(ear.fill_at(&mut out, t0));
        // The two packets that came since, channel 2 then channel 1.
        assert_eq!(out.len(), 96 * 4);
        let first = [
            i16::from_le_bytes([out[0], out[1]]),
            i16::from_le_bytes([out[2], out[3]]),
        ];
        assert_eq!(first, [6553, 3277]);
        // Nothing new: nothing sent.
        out.clear();
        assert!(ear.fill_at(&mut out, t0 + Duration::from_millis(20)));
        assert!(out.is_empty());
    }

    #[test]
    fn one_listener_at_a_time_and_the_ring_given_back_when_it_goes() {
        let o = offer(1);
        let l = listen(std::slice::from_ref(&o));
        let ear = l.open("192.168.1.20/77").unwrap();
        assert_eq!(l.open("192.168.1.20/77").err(), Some(Refused::Busy));
        drop(ear);
        assert!(!l.taken());
        assert_eq!(o.slot.users(), 0, "the ring is given back");
        packet(&o.slot, 0, 1);
        assert_eq!(o.slot.last_ns(), None, "and the send writes nothing more");
        let _again = l.open("192.168.1.20/77").unwrap();
    }

    #[test]
    fn what_is_not_an_own_send_or_too_large_is_refused() {
        let o = offer(2);
        let l = listen(std::slice::from_ref(&o));
        assert_eq!(l.open("192.168.1.21/77").err(), Some(Refused::NotHere));
        assert_eq!(l.open("192.168.1.20/78").err(), Some(Refused::NotHere));
        assert_eq!(
            l.open("192.168.1.20/77?channels=3").err(),
            Some(Refused::NotHere)
        );
        // 64 channels at 48 kHz: 6 MB of ring that nobody holds yet.
        let big = offer(64);
        let l = listen(std::slice::from_ref(&big));
        assert_eq!(l.open("192.168.1.20/77").err(), Some(Refused::NoRoom));
        assert!(!l.taken());
        // Where a subscription hears it already, the ring is there: listening costs no more.
        let _route = big.slot.join(48_000, 64).unwrap();
        assert!(l.open("192.168.1.20/77").is_ok());
    }

    #[test]
    fn a_send_quiet_for_two_seconds_ends_its_listener() {
        let o = offer(2);
        let l = listen(std::slice::from_ref(&o));
        let mut ear = l.open("192.168.1.20/77").unwrap();
        let t0 = Instant::now();
        let mut out = Vec::new();
        packet(&o.slot, 0, 2);
        assert!(ear.fill_at(&mut out, t0));
        assert!(ear.fill_at(&mut out, t0 + Duration::from_millis(1_900)));
        assert!(!ear.fill_at(&mut out, t0 + QUIET_END));
    }

    #[test]
    fn a_listener_far_behind_starts_again_near_the_newest() {
        let o = offer(2);
        let l = listen(std::slice::from_ref(&o));
        let mut ear = l.open("192.168.1.20/77").unwrap();
        let t0 = Instant::now();
        let mut out = Vec::new();
        packet(&o.slot, 0, 2);
        ear.fill_at(&mut out, t0);
        // Half a second more, read in one turn: only the last turn's worth of it is sent.
        for p in 1..=500 {
            packet(&o.slot, p * 48, 2);
        }
        out.clear();
        ear.fill_at(&mut out, t0);
        assert_eq!(out.len(), 960 * 4);
    }
}

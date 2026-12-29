// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

//! Keeping the phone's two listen receives in step.
//!
//! Each feed the sound output plays is timed on its own: every block it plays the frame its
//! clock gives for now, less its link offset. Two receives play the same instant in both ears
//! only if they share a clock, a media mapping and a link offset. So:
//!
//! - One stream on both ears is one receive: the same samples in both.
//! - Two streams always share one lateness counter, which the listener keeps at the larger of
//!   the two receives' own every [`LATE_EVERY`]: both told offsets rise together, and a stall
//!   on one stream also makes the other ear step once.
//! - When both streams name one PTP media clock ([`shared_timeline`]), the second feed (the
//!   follower) is played by the first's (the leader's) packet-recovered clock, shifted by the
//!   difference of their `mediaclk` offsets ([`FollowClock`]): the same sender-side instant
//!   plays in both ears. The phone runs no PTP; the clock is still recovered from packets.
//! - Otherwise each is timed by its own arrivals, and the report says so with no skew figure
//!   (none is known).
//!
//! The leader stopping (its receive not playing) puts the follower on its own clock, one step;
//! after the leader has played again for [`REPAIR_AFTER`] it is paired again, one more.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Duration;

use anyway_stream::clock::{ClockModel, ClockSource};
use anyway_stream::proto::sdp::{RefClock, StreamInfo};

/// How often the shared lateness is brought up to date and the leader looked at.
pub const LATE_EVERY: Duration = Duration::from_millis(20);
/// How long the leader plays again before the follower is paired with it again.
pub const REPAIR_AFTER: Duration = Duration::from_secs(2);

/// The frames to add to the leader's timeline to read the follower's, when the two streams'
/// timestamps come from one media clock: both name the same PTP grandmaster and domain (or both
/// say their time is traceable), at one rate, each with its `mediaclk` offset. None otherwise.
/// (Whether the feeds arrive stream-timed, media offset 0, is the caller's to check.)
pub fn shared_timeline(leader: &StreamInfo, follower: &StreamInfo) -> Option<u32> {
    let one_clock = match (&leader.ref_clock, &follower.ref_clock) {
        (
            RefClock::Ptp {
                grandmaster: a,
                domain: d,
            },
            RefClock::Ptp {
                grandmaster: b,
                domain: e,
            },
        ) => a == b && d == e,
        (RefClock::PtpTraceable, RefClock::PtpTraceable) => true,
        _ => false,
    };
    if !one_clock || leader.sample_rate != follower.sample_rate || leader.sample_rate == 0 {
        return None;
    }
    Some(
        follower
            .media_clock_offset?
            .wrapping_sub(leader.media_clock_offset?),
    )
}

/// A follower's clock: the leader's model shifted by `shift_frames` (read as a signed
/// difference, modulo 2^32) at `rate` while `paired` is set and the leader gives a model; its
/// own otherwise. Always stream-timed: both are recovered from packets.
pub struct FollowClock {
    leader: Arc<dyn ClockSource>,
    own: Arc<dyn ClockSource>,
    shift_ns: i64,
    paired: Arc<AtomicBool>,
}

impl FollowClock {
    pub fn new(
        leader: Arc<dyn ClockSource>,
        own: Arc<dyn ClockSource>,
        shift_frames: u32,
        rate: u32,
        paired: Arc<AtomicBool>,
    ) -> Self {
        let frames = i64::from(shift_frames as i32);
        let shift_ns = if rate == 0 {
            0
        } else {
            (i128::from(frames) * 1_000_000_000 / i128::from(rate)) as i64
        };
        FollowClock {
            leader,
            own,
            shift_ns,
            paired,
        }
    }

    fn shifted(&self, m: ClockModel) -> ClockModel {
        ClockModel {
            ptp_ref: m.ptp_ref.saturating_add(self.shift_ns),
            ..m
        }
    }
}

impl ClockSource for FollowClock {
    fn clock(&self) -> Option<ClockModel> {
        if self.paired.load(Ordering::Relaxed) {
            if let Some(m) = self.leader.clock() {
                return Some(self.shifted(m));
            }
        }
        self.own.clock()
    }

    fn try_clock(&self) -> Option<Option<ClockModel>> {
        if self.paired.load(Ordering::Relaxed) {
            match self.leader.try_clock() {
                Some(Some(m)) => return Some(Some(self.shifted(m))),
                // Being written this moment: the last answer stands.
                None => return None,
                Some(None) => {}
            }
        }
        self.own.try_clock()
    }

    fn stream_timed(&self) -> Option<bool> {
        Some(true)
    }

    /// Of the clock it reads: a feed listens to a clock that has just begun, and the two ears end at one
    /// delay only if both listen as long.
    fn began_ns(&self) -> Option<i64> {
        let leads = || self.leader.try_clock().is_none_or(|m| m.is_some());
        if self.paired.load(Ordering::Relaxed) && leads() {
            return self.leader.began_ns();
        }
        self.own.began_ns()
    }
}

/// How the ears are timed now.
#[derive(Clone, Debug, PartialEq, Eq, uniffi::Enum)]
pub enum ListenTiming {
    /// Nothing is listened to.
    Silent,
    /// One receive, on one ear.
    OneEar,
    /// One receive on both ears: the same samples.
    OneStream,
    /// Two receives, aligned by RTP timestamp.
    SharedClock,
    /// Two receives, each timed by its own packets; `why` says why.
    ByArrival { why: String },
}

/// Why two streams are timed by arrival.
pub const NOT_ONE_CLOCK: &str = "the streams are not timed by one clock";
pub const CANNOT_TELL: &str = "the phone cannot tell how the streams line up";

/// A leader that stopped, by its name as shown.
pub fn stopped(display_name: &str) -> String {
    format!("{display_name} stopped")
}

/// The lateness each feed is told, in its own frames, from each feed's own (`(frames,
/// sample rate)`): the latest of them in time, so that feeds of different rates are told one
/// lateness.
pub fn told_lateness(own: &[(u32, u32)]) -> Vec<u32> {
    // In u128: the latest in ns times the highest rate can pass u64.
    let ns =
        |(frames, rate): (u32, u32)| u128::from(frames) * 1_000_000_000 / u128::from(rate.max(1));
    let latest = own.iter().copied().map(ns).max().unwrap_or(0);
    own.iter()
        .map(|&(_, rate)| {
            u32::try_from((latest * u128::from(rate)).div_ceil(1_000_000_000)).unwrap_or(u32::MAX)
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use anyway_stream::proto::ptp::ClockIdentity;

    /// Review finding 8: the lateness every feed is told is the latest in time, in each
    /// feed's own frames. 480 frames at 48 kHz is 10 ms, 480 at 96 kHz 5 ms: both are told
    /// 10 ms.
    #[test]
    fn lateness_is_shared_in_time_not_frames() {
        assert_eq!(told_lateness(&[(480, 48_000), (480, 96_000)]), [480, 960]);
        assert_eq!(told_lateness(&[(96, 96_000), (480, 48_000)]), [960, 480]);
        assert_eq!(told_lateness(&[(0, 48_000), (0, 44_100)]), [0, 0]);
        assert_eq!(told_lateness(&[]), Vec::<u32>::new());
        // No overflow at the extremes: the latest at the lowest rate, told at the highest.
        assert_eq!(
            told_lateness(&[(u32::MAX, 8_000), (0, 384_000)]),
            [u32::MAX, u32::MAX]
        );
    }

    fn info(ref_clock: RefClock, rate: u32, offset: Option<u32>) -> StreamInfo {
        StreamInfo {
            name: "Stage out".into(),
            origin: std::net::Ipv4Addr::new(192, 0, 2, 1),
            session_id: 1,
            session_version: 1,
            destination: std::net::Ipv4Addr::new(239, 69, 0, 1),
            port: 5004,
            ttl: 1,
            payload_type: 97,
            encoding: anyway_stream::proto::pcm::Encoding::L24,
            sample_rate: rate,
            channels: 2,
            frames_per_packet: 48,
            ref_clock,
            media_clock_offset: offset,
            source: None,
        }
    }

    const G: ClockIdentity = ClockIdentity([0x02, 0, 0, 0xff, 0xfe, 0, 0, 1]);
    const H: ClockIdentity = ClockIdentity([0x02, 0, 0, 0xff, 0xfe, 0, 0, 2]);

    fn ptp(gm: ClockIdentity, domain: u8) -> RefClock {
        RefClock::Ptp {
            grandmaster: gm,
            domain,
        }
    }

    #[test]
    fn streams_of_one_ptp_clock_share_a_timeline() {
        let a = info(ptp(G, 0), 48_000, Some(100));
        let b = info(ptp(G, 0), 48_000, Some(40));
        assert_eq!(shared_timeline(&a, &b), Some(40u32.wrapping_sub(100)));
        assert_eq!(shared_timeline(&b, &a), Some(60));
        let none = [
            info(ptp(G, 1), 48_000, Some(40)),
            info(ptp(H, 0), 48_000, Some(40)),
            info(ptp(G, 0), 44_100, Some(40)),
            info(ptp(G, 0), 48_000, None),
            info(RefClock::Local, 48_000, Some(40)),
            info(RefClock::PtpTraceable, 48_000, Some(40)),
        ];
        for b in &none {
            assert_eq!(shared_timeline(&a, b), None, "{:?}", b.ref_clock);
            assert_eq!(shared_timeline(b, &a), None, "{:?}", b.ref_clock);
        }
        let local = info(RefClock::Local, 48_000, Some(0));
        assert_eq!(shared_timeline(&local, &local), None);
        let t = |o| info(RefClock::PtpTraceable, 48_000, Some(o));
        assert_eq!(shared_timeline(&t(5), &t(7)), Some(2));
    }

    struct Fixed(Option<ClockModel>);

    impl ClockSource for Fixed {
        fn clock(&self) -> Option<ClockModel> {
            self.0
        }
        fn try_clock(&self) -> Option<Option<ClockModel>> {
            Some(self.0)
        }
        fn stream_timed(&self) -> Option<bool> {
            Some(true)
        }
    }

    #[test]
    fn a_follow_clock_reads_the_leader_shifted_and_its_own_when_unpaired() {
        let leader = Arc::new(Fixed(Some(ClockModel::fixed(0, 1_000_000_000))));
        let own = Arc::new(Fixed(Some(ClockModel::fixed(0, 5))));
        let paired = Arc::new(AtomicBool::new(true));
        let f = FollowClock::new(leader, own, 48, 48_000, paired.clone());
        assert_eq!(f.clock().map(|m| m.ptp_ref), Some(1_001_000_000));
        assert_eq!(
            f.try_clock().flatten().map(|m| m.ptp_ref),
            Some(1_001_000_000)
        );
        assert_eq!(f.stream_timed(), Some(true));
        paired.store(false, Ordering::Relaxed);
        assert_eq!(f.clock(), Some(ClockModel::fixed(0, 5)));
        assert_eq!(f.try_clock(), Some(Some(ClockModel::fixed(0, 5))));
        assert_eq!(f.stream_timed(), Some(true));
    }

    #[test]
    fn a_shift_back_in_time_is_read_as_negative() {
        // 40 - 100: the follower's timestamps are 60 frames behind the leader's.
        let leader = Arc::new(Fixed(Some(ClockModel::fixed(0, 1_000_000_000))));
        let own = Arc::new(Fixed(None));
        let f = FollowClock::new(
            leader,
            own,
            40u32.wrapping_sub(100),
            48_000,
            Arc::new(AtomicBool::new(true)),
        );
        assert_eq!(
            f.clock().map(|m| m.ptp_ref),
            Some(1_000_000_000 - 1_250_000)
        );
    }

    #[test]
    fn a_leader_with_no_model_leaves_the_follower_on_its_own() {
        let leader = Arc::new(Fixed(None));
        let own = Arc::new(Fixed(Some(ClockModel::fixed(0, 5))));
        let f = FollowClock::new(leader, own, 48, 48_000, Arc::new(AtomicBool::new(true)));
        assert_eq!(f.clock(), Some(ClockModel::fixed(0, 5)));
        assert_eq!(f.try_clock(), Some(Some(ClockModel::fixed(0, 5))));
    }

    /// A clock of its own that began at a given time.
    struct Began(ClockModel, Option<i64>);

    impl ClockSource for Began {
        fn clock(&self) -> Option<ClockModel> {
            self.1.map(|_| self.0)
        }
        fn try_clock(&self) -> Option<Option<ClockModel>> {
            Some(self.clock())
        }
        fn stream_timed(&self) -> Option<bool> {
            Some(true)
        }
        fn began_ns(&self) -> Option<i64> {
            self.1
        }
    }

    #[test]
    fn a_follow_clock_says_when_the_clock_it_reads_began() {
        let clock = |began| Arc::new(Began(ClockModel::fixed(0, 1), began));
        let paired = Arc::new(AtomicBool::new(true));
        let of = |leader, own| FollowClock::new(leader, own, 0, 48_000, paired.clone());
        let both = of(clock(Some(70)), clock(Some(30)));
        assert_eq!(both.began_ns(), Some(70));
        assert_eq!(of(clock(None), clock(Some(30))).began_ns(), Some(30));
        paired.store(false, Ordering::Relaxed);
        assert_eq!(both.began_ns(), Some(30));
    }

    /// The two ears, added together on a card whose delay is another in each block, play at one delay:
    /// both listen to it for as long, whenever the leader's clock and the follower's own began.
    #[test]
    fn two_ears_added_together_are_at_one_delay() {
        use anyway_stream::clock::MediaClock;
        use anyway_stream::net::local_now_ns;
        use anyway_stream::playout::LinkOffset;
        use anyway_stream_audio::mixer::{feed_state, Mixer, MixerCommand};
        use anyway_stream_audio::{FeedConfig, FeedId};
        use std::sync::mpsc::sync_channel;

        const BLOCK: usize = 480;
        let media = MediaClock {
            sample_rate: 48_000,
            offset: 0,
        };
        let mut random = 7u64;
        let mut next = |most: i64| {
            random ^= random << 13;
            random ^= random >> 7;
            random ^= random << 17;
            (random % most as u64) as i64
        };
        for pair in 0..400 {
            let start = local_now_ns();
            let model = ClockModel::fixed(start, 1_797_000_000_000_000_000);
            let (tx, rx) = sync_channel(8);
            let (retired, _gone) = sync_channel(8);
            let mut mixer = Mixer::new(2, 48_000, rx, retired);
            let mut writers = Vec::new();
            let mut readers = Vec::new();
            for _ in 0..2 {
                let (writer, reader) = anyway_stream::ring::ring(1, 96_000);
                writers.push(writer);
                readers.push(reader);
            }
            let first = media.frame(model.ptp_ns(start));
            let mut stats = Vec::new();
            let adds = 40 + next(20);
            for block in 0..100i64 {
                let now = start + block * 10_000_000;
                for writer in &mut writers {
                    let at = media.timestamp(first + block * BLOCK as i64);
                    writer.put(at, &[0.5; BLOCK]);
                }
                if block == adds {
                    // Either may have begun just now, or long ago.
                    let began = [now - next(300) * 1_000_000, now - next(300) * 1_000_000];
                    let [leader, own] = began.map(|at| Arc::new(Began(model, Some(at))));
                    let paired = Arc::new(AtomicBool::new(true));
                    let follows = FollowClock::new(leader.clone(), own, 0, 48_000, paired);
                    let clocks: [Arc<dyn ClockSource>; 2] = [leader, Arc::new(follows)];
                    for (n, clock) in (0u32..).zip(clocks) {
                        let map = vec![(n == 0).then_some(0), (n == 1).then_some(0)];
                        let reader = readers[n as usize].clone();
                        let offset = LinkOffset::told(48_000, 2_880);
                        let config = FeedConfig::new(reader, clock, media, offset, 1, map);
                        let feed = feed_state(config, 48_000, 2).unwrap();
                        stats.push(feed.stats());
                        tx.try_send(MixerCommand::Add(FeedId(n), feed)).unwrap();
                    }
                }
                let ahead = 5_000_000 + next(3_000_000);
                mixer.render(&mut [0.0; 2 * BLOCK], now + ahead, ahead);
            }
            let delays = [&stats[0], &stats[1]].map(|s| s.offset().map(|(ms, _)| ms));
            assert!(delays[0].is_some());
            assert_eq!(delays[0], delays[1], "pair {pair}");
        }
    }
}

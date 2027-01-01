// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

//! The lines' side of the runner with real packets on loopback: a grandmaster, sources whose every
//! sample says which stream, channel and moment it is of, and what a line made of them puts on its
//! group. (Several computers, a network that loses packets and 16 lines are the lab's:
//! scripts/test-dante-lines.py.)
#![cfg(feature = "ptp")]

use std::cell::RefCell;
use std::sync::atomic::{AtomicBool, AtomicU64};
use std::time::Instant;

use anyway_route_core::send_state::{
    line_shift_frames, Close, Feed, LineRoutes, SendClock, SendSpec,
};
use anyway_stream::clock::{ClockModel, MediaClock};
use anyway_stream::proto::sdp::Sdp;
use anyway_stream::realtime::promote_current_thread;
use anyway_stream::send_session::{PacketSource, SendConfig, SendSession};

use super::super::tests::loopback_ptp_on;
use super::*;
use crate::line_relays::Relays;
use crate::send_runner::{SendPath, SessionSends};
use crate::sink::TestSink;

const DOMAIN: u8 = 116;
const SHIFT: u32 = 144;
const LINE: u32 = 900;
/// A packet of a line: number, timestamp, samples of two channels.
type Packet = (u16, u32, Vec<[i32; 2]>);

fn sample(stream: u8, channel: u16, at: u32) -> i32 {
    let mut x = (u64::from(stream) << 48) ^ (u64::from(channel) << 32) ^ u64::from(at);
    x = (x ^ (x >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    x = (x ^ (x >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
    ((x ^ (x >> 31)) % 8_388_606) as i32 + 1
}

struct Pattern(u8);

impl PacketSource for Pattern {
    fn fill(&mut self, frame: i64, _: &ClockModel, media: &MediaClock, out: &mut [f32]) -> i64 {
        for (n, pair) in out.chunks_mut(2).enumerate() {
            let at = media.timestamp(frame + n as i64);
            for (c, s) in (1..).zip(pair) {
                *s = sample(self.0, c, at) as f32 / 8_388_608.0;
            }
        }
        frame
    }
}

/// How late the machine woke a test's sources. (Not its own pauses: one that is longer changes nothing of
/// what a line carries, and on a hosted Mac 10 ms last 60.)
#[derive(Default)]
struct Late {
    packets: AtomicU64,
    /// Those that left so late that the line, 3 ms after them, may have to go without.
    late: AtomicU64,
    /// The latest, in ns.
    longest: AtomicU64,
}

thread_local! {
    static LATE: RefCell<Arc<Late>> = RefCell::default();
}

impl Late {
    fn packet(&self, late_ns: i64) {
        let late_ns = late_ns.max(0) as u64;
        self.packets.fetch_add(1, Ordering::Relaxed);
        self.late
            .fetch_add(u64::from(late_ns > 1_000_000), Ordering::Relaxed);
        self.longest.fetch_max(late_ns, Ordering::Relaxed);
    }

    /// More than two packets in a hundred, or one by 10 ms: nothing is told of a line by that.
    fn too_much(&self) -> bool {
        let of = |n: &AtomicU64| n.load(Ordering::Relaxed);
        of(&self.late) * 50 > of(&self.packets) || of(&self.longest) >= 10_000_000
    }
}

/// Runs `test`, again if it fails on a machine that woke its sources late, as a hosted Mac does: what a
/// source sends too late no line can carry. A failure on a machine that was in time counts at once; one
/// that is late every time is not judged, and that is said (as in tests/several_cards.rs).
fn judged(test: fn()) {
    for _ in 0..4 {
        let late = Arc::<Late>::default();
        LATE.set(late.clone());
        let Err(why) = std::panic::catch_unwind(test) else {
            return;
        };
        if !late.too_much() {
            std::panic::resume_unwind(why);
        }
        let of = |n: &AtomicU64| n.load(Ordering::Relaxed);
        eprintln!(
            "{} of {} packets of the sources left late, by up to {} ms: again",
            of(&late.late),
            of(&late.packets),
            of(&late.longest) / 1_000_000
        );
    }
    eprintln!("NOT JUDGED: this machine wakes late every time");
}

struct Lab {
    runner: Runner,
    sends: SessionSends,
    relays: Relays,
    group: Ipv4Addr,
    streams: Vec<StreamInfo>,
    interface: Ipv4Addr,
    stop: Arc<AtomicBool>,
    socket: UdpSocket,
    /// The packets of the line, as they came.
    heard: Vec<Packet>,
    /// Another line beside it, if one was opened: its ID, SSRC, socket and packets.
    beside: Option<(u32, u32, UdpSocket, Vec<Packet>)>,
    _gm: Arc<PtpService>,
}

impl Drop for Lab {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        self.sends.stop_all();
        self.runner.stop_all();
    }
}

impl Lab {
    /// Two sources of two channels, and a line of two.
    fn new(at: u16, last: u8) -> Option<Lab> {
        let interface = crate::discover::loopback()?;
        let network = anyway_stream::ptp_service::TestNetwork {
            group: Ipv4Addr::new(239, 255, 80, 77),
            event_port: at,
            general_port: at + 1,
            link: Some(anyway_stream::net::LinkKind::Wired),
        };
        let gm = PtpConfig::prefer(DOMAIN, 1);
        let gm = PtpService::start_for_test(interface, gm, network).expect("a grandmaster");
        let gm = Arc::new(gm);
        let wait = |what: &str, done: &mut dyn FnMut() -> bool| {
            let began = Instant::now();
            while !done() {
                assert!(began.elapsed() < Duration::from_secs(60), "{what}");
                std::thread::sleep(Duration::from_millis(20));
            }
        };
        wait("it never served", &mut || {
            gm.clock().is_some() && gm.status().role == Role::Leader
        });
        let stop = Arc::new(AtomicBool::new(false));
        let mut streams = Vec::new();
        for n in 1..=2u8 {
            let mut config = SendConfig::new(format!("anyway-route line source {last} {n}"), 2);
            config.destination = Some(Ipv4Addr::new(239, 69, 249, last + n));
            config.domain = DOMAIN;
            let model = gm.clock().unwrap();
            let mut s = SendSession::open(interface, config, Some(gm.clone()), model).unwrap();
            streams.push(s.stream().clone());
            let (stop, late) = (stop.clone(), LATE.with_borrow(Arc::clone));
            let source = std::thread::Builder::new().name(format!("source {n}"));
            let source = source.spawn(move || {
                // In real time where the system lets it, as the line's own thread: a Mac wakes any other late.
                promote_current_thread(1_000_000, 100_000);
                let mut pattern = Pattern(n);
                while !stop.load(Ordering::Relaxed) {
                    late.packet(s.send_next(&mut pattern).late_ns);
                }
            });
            source.unwrap();
        }
        let sink = TestSink::new(2, 48_000);
        let mut runner = Runner::new(interface, Box::new(move || Ok(Box::new(sink.clone()))));
        let asked = Arc::new(std::sync::Mutex::new(Vec::new()));
        runner.set_ptp_start(loopback_ptp_on(asked, at));
        runner.set_domain(DOMAIN);
        runner.set_may_serve(false);
        let clock = runner.ptp_service(DOMAIN).unwrap();
        wait("it never locked", &mut || clock.status().locked());
        let group = Ipv4Addr::new(239, 69, 249, last);
        let socket = net::open_receiver(group, 5004, interface, true).unwrap();
        socket.set_nonblocking(true).unwrap();
        let mut lab = Lab {
            runner,
            sends: SessionSends::new(interface, Box::new(|| Err("no input device".into()))),
            relays: Relays::default(),
            group,
            streams,
            interface,
            stop,
            socket,
            heard: Vec::new(),
            beside: None,
            _gm: gm,
        };
        let spec = lab.spec();
        lab.sends.open(&spec, Some(clock)).unwrap();
        lab.relays.opened(&spec);
        Some(lab)
    }

    fn spec(&self) -> SendSpec {
        SendSpec {
            id: LINE,
            name: format!("Anyway Out {}", self.group.octets()[3]),
            uid: "0123456789abcdef0123456789abcdef".into(),
            session_id: 77,
            group: self.group,
            port: 5004,
            feed: Feed::Line {
                channel_names: Vec::new(),
                channels: 2,
                shift_frames: SHIFT,
                ssrc: 0x0123_4567,
                origin: self.interface,
                passed_on: String::new(),
            },
            clock: SendClock::Ptp { domain: DOMAIN },
            generation: 1,
        }
    }

    /// Joins source `n` (from 1) under the ID `n`.
    fn join(&mut self, n: u8, over_running: bool) {
        let action = Action::Join {
            id: u32::from(n),
            stream: self.streams[usize::from(n) - 1].clone(),
            second: None,
            wait_for_ptp_ms: 5_000,
            stream_clock: false,
            listen: false,
            watch: false,
            from: [Some(self.interface), None],
            over_running,
        };
        let done = self.runner.apply_line(&action, channel_set(&[1, 2]));
        assert_eq!(done, Ok(()));
    }

    fn route(&mut self, one: Option<(u32, u16)>, two: Option<(u32, u16)>) {
        self.relays.routes(&LineRoutes {
            line: LINE,
            channels: vec![one, two],
        });
    }

    /// Passes of 10 ms.
    fn run(&mut self, ms: u64) {
        for _ in 0..ms / 10 {
            std::thread::sleep(Duration::from_millis(10));
            let now = local_now_ns();
            self.runner.line_reports(now);
            self.relays.step(&mut self.runner, &mut self.sends, now);
            read(&self.socket, 0x0123_4567, &mut self.heard);
            if let Some((_, ssrc, socket, heard)) = &mut self.beside {
                read(socket, *ssrc, heard);
            }
        }
    }

    /// Opens another line of two channels beside the first, `last` its group's last byte, sending a
    /// frame `shift_frames` after its timestamp; heard as a plain receiver hears it.
    fn open_beside(&mut self, id: u32, last: u8, shift_frames: u32) {
        let group = Ipv4Addr::new(239, 69, 249, last);
        let ssrc = 0x0123_4568;
        let first = self.spec();
        let spec = SendSpec {
            id,
            name: format!("Anyway Out {last}"),
            session_id: 78,
            group,
            feed: Feed::Line {
                channel_names: Vec::new(),
                channels: 2,
                shift_frames,
                ssrc,
                origin: self.interface,
                passed_on: String::new(),
            },
            ..first
        };
        let socket = net::open_receiver(group, 5004, self.interface, true).unwrap();
        socket.set_nonblocking(true).unwrap();
        let clock = self.runner.ptp_service(DOMAIN).unwrap();
        self.sends.open(&spec, Some(clock)).unwrap();
        self.relays.opened(&spec);
        self.beside = Some((id, ssrc, socket, Vec::new()));
    }

    /// Passes until `ms` have gone by, on a machine whose pauses last longer too: for what the lines do by time.
    fn run_for(&mut self, ms: u64) {
        let began = Instant::now();
        while began.elapsed() < Duration::from_millis(ms) {
            self.run(10);
        }
    }

    /// Of the packets heard: every number once and in order, whatever changed.
    fn no_packet_is_lost(&self) {
        for pair in self.heard.windows(2) {
            let (a, b) = (&pair[0], &pair[1]);
            assert_eq!(b.0, a.0.wrapping_add(1), "a packet is missing");
            assert_eq!(b.1, a.1.wrapping_add(48));
        }
    }

    /// How many of the packets heard have channel `c` (0 or 1) whole from `from`, are silent there,
    /// and are neither.
    fn count(&self, c: usize, from: (u8, u16)) -> (usize, usize, usize) {
        count(&self.heard, SHIFT, c, from)
    }
}

/// The packets that came at `socket` from SSRC `ssrc`, each of two channels of 48 frames.
fn read(socket: &UdpSocket, ssrc: u32, heard: &mut Vec<Packet>) {
    let mut buffer = [0u8; 2048];
    while let Ok((length, _)) = socket.recv_from(&mut buffer) {
        let word = |at: usize| u32::from_be_bytes(buffer[at..at + 4].try_into().unwrap());
        assert_eq!((length, word(8)), (12 + 288, ssrc));
        let value = |b: &[u8]| i32::from_be_bytes([b[0], b[1], b[2], 0]) >> 8;
        let frames = buffer[12..length].chunks(6);
        let frames = frames.map(|f| [value(&f[..3]), value(&f[3..])]);
        heard.push((word(0) as u16, word(4), frames.collect()));
    }
}

/// Of `heard`, sent `shift` frames after the source's timestamps: how many packets have channel `c`
/// whole from `from`, are silent there, and are neither.
fn count(heard: &[Packet], shift: u32, c: usize, from: (u8, u16)) -> (usize, usize, usize) {
    let mut out = (0, 0, 0);
    for (_, at, frames) in heard {
        let of = |n: usize| at.wrapping_add(n as u32).wrapping_sub(shift);
        let right = |(n, f): (usize, &[i32; 2])| f[c] == sample(from.0, from.1, of(n));
        if frames.iter().enumerate().all(right) {
            out.0 += 1;
        } else if frames.iter().all(|f| f[c] == 0) {
            out.1 += 1;
        } else {
            out.2 += 1;
        }
    }
    out
}

/// What a channel of a source has leaves on the channel of the line it is routed to, to the bit and
/// with its own timestamp and the shift; a change of route loses no packet and leaves no hole, and
/// nothing is heard that was not chosen.
#[test]
fn a_line_carries_what_it_is_told_to_and_a_change_of_route_leaves_no_hole() {
    judged(|| {
        let Some(mut lab) = Lab::new(42_304, 10) else {
            return;
        };
        lab.join(1, false);
        lab.join(2, false);
        lab.run(500);
        assert_eq!(lab.count(0, (1, 1)).0, 0, "silence before it is routed");
        assert!(lab.heard.len() > 300 && lab.count(0, (1, 1)).2 == 0);
        lab.route(Some((1, 2)), Some((2, 1)));
        lab.run(200);
        lab.heard.clear();
        lab.run(1_000);
        let all = lab.heard.len();
        // (A busy computer may be late with a packet of a source now and then.)
        assert!(
            lab.count(0, (1, 2)).0 > all * 9 / 10,
            "{:?}",
            lab.count(0, (1, 2))
        );
        assert!(
            lab.count(1, (2, 1)).0 > all * 9 / 10,
            "{:?}",
            lab.count(1, (2, 1))
        );
        let counted = lab.relays.carried(&mut lab.sends);
        let [(LINE, 1, channels)] = &counted[..] else {
            panic!("{counted:?}");
        };
        assert_eq!(channels[0].from, Some((1, 2)));
        assert!(channels[0].audio > 40_000 && channels[0].no_tap.is_none());
        // To and fro, 100 times.
        lab.heard.clear();
        for n in 0..100u32 {
            lab.route(Some((1 + n % 2, 1 + (n / 2 % 2) as u16)), Some((2, 1)));
            lab.run(20);
        }
        lab.no_packet_is_lost();
        let all = lab.heard.len();
        let of = |s, c| lab.count(0, (s, c)).0;
        let whole = of(1, 1) + of(1, 2) + of(2, 1) + of(2, 2);
        let silent = lab.count(0, (1, 1)).1;
        // A change is a fade over one packet, and no more: the next tap was taken a shift before.
        println!("measured: {whole} of {all} whole, {silent} silent, 100 changes");
        assert!(whole + 101 + all / 50 >= all, "{whole} of {all} whole");
        assert!(silent <= all / 50, "{silent} of {all} silent");
        assert!(
            lab.count(1, (2, 1)).0 > all * 9 / 10,
            "the other is untouched"
        );
        // To nothing: silence at once.
        lab.route(None, Some((2, 1)));
        lab.run(100);
        lab.heard.clear();
        lab.run(300);
        assert_eq!(lab.count(0, (1, 1)).1, lab.heard.len());
    });
}

/// Another source is chosen, which nobody receives yet, and no line needs the one before any more: that
/// one is sent on until the new one can be, however the join goes, but not for ever.
#[test]
fn a_change_to_a_source_not_received_yet_leaves_no_hole() {
    judged(|| {
        let Some(mut lab) = Lab::new(42_374, 90) else {
            return;
        };
        let mut now = 1;
        lab.join(now, false);
        lab.route(Some((1, 1)), None);
        lab.run(700);
        for listens_ms in [0, 100, 400, 1_500] {
            let next = 3 - now;
            lab.heard.clear();
            lab.runner.end_line_source(u32::from(now));
            assert!(!lab.runner.has_line_source(u32::from(now)));
            lab.route(Some((u32::from(next), 1)), None);
            // Until it is known who sends it: for less than the 2 s for which the one before is kept.
            lab.run_for(listens_ms);
            lab.join(next, false);
            lab.run(700);
            lab.no_packet_is_lost();
            let all = lab.heard.len();
            let (old, silent, _) = lab.count(0, (now, 1));
            let new = lab.count(0, (next, 1)).0;
            println!("measured: joined after {listens_ms} ms: {silent} ms silent, {old} old, {new} new of {all}");
            assert!(silent <= all / 100, "{silent} of {all} silent");
            assert!(
                old + new + 1 + all / 50 >= all && new > 500,
                "{old} {new} of {all}"
            );
            now = next;
        }
        // Nobody sends the next: the one before goes after 2 s, and with it what was held for it.
        lab.runner.end_line_source(u32::from(now));
        lab.route(Some((77, 1)), None);
        lab.run_for(1_000);
        assert_eq!(lab.runner.lines.going.len(), 1);
        lab.run_for(1_300);
        assert_eq!(lab.runner.lines.going.len(), 0);
        lab.heard.clear();
        lab.run(200);
        assert_eq!(lab.count(0, (now, 1)).1, lab.heard.len());
    });
}

/// A session that takes the place of another (a second path that came back, a lock that did): the one
/// before is sent on until the new one can be.
#[test]
fn a_session_in_the_place_of_another_leaves_no_hole() {
    judged(|| {
        let Some(mut lab) = Lab::new(42_314, 20) else {
            return;
        };
        lab.join(1, false);
        lab.route(Some((1, 1)), None);
        lab.run(700);
        lab.heard.clear();
        for _ in 0..5 {
            lab.join(1, true);
            lab.run(700);
        }
        lab.no_packet_is_lost();
        let (right, silent, other) = lab.count(0, (1, 1));
        let all = lab.heard.len();
        assert!(
            right > all * 9 / 10 && other <= all / 20,
            "{right} {silent} {other}"
        );
        assert_eq!(
            lab.runner.lines.sources[&1].held.replaced.len(),
            0,
            "let go of"
        );
        // One that is no such thing: what is left is sent on no more.
        let gone = Action::Leave { id: 1 };
        lab.runner.apply_line(&gone, ChannelSet::NONE).unwrap();
        lab.run(200);
        lab.heard.clear();
        lab.run(200);
        assert_eq!(lab.count(0, (1, 1)).1, lab.heard.len());
    });
}

/// A source chosen that cannot be sent on: the one before is not on the air for ever, and why is told.
#[test]
fn a_source_that_cannot_be_tapped_is_said_and_the_one_before_goes() {
    judged(|| {
        let Some(mut lab) = Lab::new(42_324, 30) else {
            return;
        };
        lab.join(1, false);
        lab.route(Some((1, 1)), None);
        lab.run(500);
        lab.route(Some((1, 7)), None);
        lab.run(200);
        let carried = lab.relays.carried(&mut lab.sends);
        let c = &carried[0].2[0];
        assert_eq!(c.from, Some((1, 1)), "until the new one is there");
        let why = c.no_tap.clone().unwrap();
        assert!(why.contains("the stream has 2 channels"), "{why}");
        lab.run(2_200);
        assert_eq!(lab.relays.carried(&mut lab.sends)[0].2[0].from, None);
        lab.route(Some((2, 1)), None);
        lab.run(100);
        let carried = lab.relays.carried(&mut lab.sends);
        let why = carried[0].2[0].no_tap.clone().unwrap();
        assert_eq!(why, "it has no session yet");
        lab.join(2, false);
        lab.run(300);
        lab.heard.clear();
        lab.run(300);
        assert!(lab.count(0, (2, 1)).0 > lab.heard.len() * 9 / 10);
        // A line that is closed and opened again is told anew what it carries.
        lab.relays.closed(LINE);
        lab.sends.close(LINE, Close::LeaveAnnounced);
        assert!(lab.relays.carried(&mut lab.sends).is_empty());
    });
}

/// The engine's clock is started again (it could not hear the network): nothing goes on on the old one.
#[test]
fn sources_are_joined_again_when_the_clock_is_started_again() {
    let Some(mut lab) = Lab::new(42_344, 50) else {
        return;
    };
    lab.join(1, false);
    lab.route(Some((1, 1)), None);
    lab.run(300);
    let was = Arc::downgrade(&lab.runner.ptp_service(DOMAIN).unwrap());
    lab.runner.keep_serving(None);
    assert!(lab.runner.running_ptp(DOMAIN).is_some(), "a source uses it");
    lab.sends.close(LINE, Close::LeaveAnnounced);
    lab.sends.stop_all();
    assert!(lab.runner.restart_clock(DOMAIN, "started again"));
    let reports = lab.runner.line_reports(local_now_ns());
    assert_eq!(reports[0].1.failed.as_deref(), Some("started again"));
    assert!(!reports[0].1.joined && !reports[0].1.playing);
    assert!(was.upgrade().is_none(), "nothing holds the old one");
}

/// The lines' audio has a share of its own: past it a source is held, whatever the patch leaves.
#[test]
fn a_source_past_the_lines_share_is_held() {
    let Some(mut lab) = Lab::new(42_334, 40) else {
        return;
    };
    let one = audio_bytes(48_000, 2);
    // (The patch's: no bound for the other tests of this program.)
    lab.runner.lines.shares = Some((u64::MAX / 2, one));
    lab.join(1, false);
    lab.join(2, false);
    lab.run(1_500);
    let reports = lab.runner.line_reports(local_now_ns());
    assert!(reports[0].1.playing && reports[0].1.no_room.is_none());
    assert_eq!(reports[1].1.no_room, Some(2), "two channels are used");
    let gone = Action::Leave { id: 1 };
    lab.runner.apply_line(&gone, ChannelSet::NONE).unwrap();
    lab.run(1_500);
    let reports = lab.runner.line_reports(local_now_ns());
    assert!(reports[0].1.playing && reports[0].1.no_room.is_none());
    lab.runner.lines.shares = None;
    anyway_stream::ring::set_buffer_limit(usize::MAX);
}

/// The resolver's rule 26 for a line's source: while a namesake plays, it is told who sends at the
/// address of the one picked; and nothing is lost of what plays.
#[test]
fn the_picked_sources_address_is_listened_to_beside_what_a_line_plays() {
    judged(|| {
        let Some(mut lab) = Lab::new(42_354, 70) else {
            return;
        };
        lab.join(1, false);
        lab.route(Some((1, 1)), None);
        lab.run(500);
        let beside = |lab: &mut Lab| {
            let reports = lab.runner.line_reports(local_now_ns());
            reports[0].1.beside.clone()
        };
        assert_eq!(beside(&mut lab), None);
        let ask = |lab: &mut Lab, stream| {
            let action = Action::Beside { id: 1, stream };
            lab.runner.apply_line(&action, ChannelSet::NONE).unwrap();
        };
        let there = Some(lab.streams[1].clone());
        ask(&mut lab, there.clone());
        lab.heard.clear();
        lab.run(1_000);
        let heard = beside(&mut lab).unwrap();
        assert!(heard.number >= 3, "{heard:?}");
        let [one] = heard.heard[..] else {
            panic!("{heard:?}");
        };
        assert!(one.from == lab.interface && one.is_steady());
        assert!(lab.count(0, (1, 1)).0 > lab.heard.len() * 9 / 10);
        // It goes on over a new join, ends when it is not asked any more, and with the source.
        lab.join(1, false);
        lab.run(300);
        assert!(beside(&mut lab).is_some());
        ask(&mut lab, None);
        assert_eq!(beside(&mut lab), None);
        ask(&mut lab, there);
        let gone = Action::Leave { id: 1 };
        lab.runner.apply_line(&gone, ChannelSet::NONE).unwrap();
        lab.join(1, false);
        assert_eq!(beside(&mut lab), None);
    });
}

/// The contract of listening (`send_state::Listening`).
#[test]
fn an_ear_tells_every_window_an_empty_one_too() {
    let Some(interface) = crate::discover::loopback() else {
        return;
    };
    let at = (Ipv4Addr::new(239, 69, 249, 60), 5004);
    let mut ear = LineEar::new(at, Listening::Closely);
    let ms = |n: i64| n * 1_000_000;
    // The time is the test's own.
    let mut windows = Vec::new();
    for t in (0..=1_000).step_by(50) {
        if let Some(Ok(heard)) = ear.step(interface, None, ms(t)) {
            windows.push((t, heard.len()));
        }
    }
    assert_eq!(
        windows[0],
        (600, 0),
        "not before the group is surely passed on"
    );
    assert_eq!(windows.len(), 5, "one after the other: {windows:?}");
    // Somebody sends.
    let socket = UdpSocket::bind((interface, 0)).unwrap();
    socket.set_multicast_loop_v4(true).unwrap();
    // By name: a Mac sends to a group by its route, whatever address the socket is bound to.
    let out = socket2::SockRef::from(&socket);
    out.set_multicast_if_v4(&interface).unwrap();
    let mut packet = [0u8; 300];
    packet[0] = 0x80;
    packet[8..12].copy_from_slice(&7u32.to_be_bytes());
    let mut told = Vec::new();
    for t in (1_050..=1_300).step_by(50) {
        for _ in 0..50 {
            socket.send_to(&packet, at).unwrap();
        }
        if let Some(Ok(heard)) = ear.step(interface, None, ms(t)) {
            told = heard;
        }
    }
    let [one] = told[..] else {
        panic!("{told:?}");
    };
    let one = one.heard;
    assert_eq!((one.from, one.ssrc), (interface, 7));
    assert!(one.packets >= 50, "{one:?}");
    // Less closely: one a second, and what came between is of no window.
    (ear.how, ear.next_ns) = (Listening::Steadily, 0);
    let mut windows = Vec::new();
    for t in (1_350..=4_350).step_by(50) {
        if let Some(Ok(_)) = ear.step(interface, None, ms(t)) {
            windows.push(t);
        }
    }
    assert!((3..=4).contains(&windows.len()), "{windows:?}");
    // Now and then, with the group joined only for that.
    let mut ear = LineEar::new(at, Listening::Seldom);
    ear.next_ns = 0;
    let (mut windows, mut open) = (0, 0);
    for t in (0..20_000).step_by(50) {
        windows += u32::from(matches!(ear.step(interface, None, ms(t)), Some(Ok(_))));
        open += u32::from(ear.socket.is_some());
    }
    assert_eq!(windows, 4);
    assert!(open * 50 <= 4 * 700, "{open}");
    // One that cannot be opened tells no window, and why once.
    let mut ear = LineEar::new(at, Listening::Closely);
    let all = (0..20_000).step_by(50);
    let all: Vec<_> = all
        .filter_map(|t| ear.step(Ipv4Addr::new(192, 0, 2, 77), None, ms(t)))
        .collect();
    assert!(matches!(&all[..], [Err(_)]), "{all:?}");
}

/// What an ear tells of a line's packets beside who sends them: on which channels they have audio, how old
/// the newest was; and what this computer's own sources have.
#[test]
fn an_ear_tells_what_a_lines_packets_carry_and_how_old_they_are() {
    judged(|| {
        let Some(mut lab) = Lab::new(42_364, 80) else {
            return;
        };
        let mut all = vec![0u8; 12 + 48 * 3 * 8];
        all[0] = 0x80;
        assert_eq!(sounds(&all, 0), 0);
        all[12 + 3 * 7 + 2] = 1;
        let last = all.len() - 1;
        all[last - 3 * 7] = 1;
        assert_eq!(
            (sounds(&all, 0), sounds(&all, 2)),
            (0b1000_0001, 0b1000_0011)
        );
        assert_eq!(sounds(&all[..last], 0), 0, "no line's packet");

        lab.join(1, false);
        lab.route(None, Some((1, 1)));
        lab.run(500);
        assert_eq!(
            lab.runner.line_sounds(&[None, Some((1, 2)), Some((9, 1))]),
            2
        );
        let at = (lab.group, 5004);
        lab.runner
            .listen_at_line(LINE, Some(at), Listening::Closely);
        let mut heard = Vec::new();
        for _ in 0..30 {
            lab.run(10);
            heard.extend(lab.runner.line_windows(local_now_ns()));
        }
        let Some((LINE, one)) = heard.last() else {
            panic!("{heard:?}");
        };
        let [one] = one[..] else {
            panic!("{heard:?}");
        };
        assert_eq!((one.heard.from, one.sounds), (lab.interface, 2));
        let age = one.age.unwrap();
        assert!((40..48 * 20).contains(&age), "{age} frames");
        lab.runner.listen_at_line(LINE, None, Listening::Closely);
    });
}

/// The source is joined anew over its running session, and before the lines play from the new one, another
/// source is chosen: what is sent of the first goes on until the second is there.
#[test]
fn a_change_of_source_just_after_its_session_was_replaced_has_no_hole() {
    judged(|| {
        let Some(mut lab) = Lab::new(43_374, 96) else {
            return;
        };
        let mut now = 1u8;
        lab.join(now, false);
        lab.route(Some((1, 1)), None);
        lab.run(700);
        for after in [0, 10, 20] {
            let next = 3 - now;
            lab.heard.clear();
            lab.join(now, true);
            lab.run(after);
            lab.runner.end_line_source(u32::from(now));
            lab.route(Some((u32::from(next), 1)), None);
            // By the clock: what was left is sent on for 2 s at most.
            lab.run_for(400);
            lab.join(next, false);
            lab.run(700);
            let (_, silent, _) = lab.count(0, (now, 1));
            let all = lab.heard.len();
            assert!(silent <= all / 100, "{after} ms after: {silent} of {all}");
            now = next;
        }
    });
}

/// Two unicast sources at one address and port of this computer: the system hands the packets of both to
/// either session, so the one that is left ends at once, also where the patch had it or is to have it.
#[test]
fn a_unicast_source_ends_before_another_is_received_at_its_port() {
    let of = |name: &str, session_id| StreamInfo {
        name: name.into(),
        origin: Ipv4Addr::LOCALHOST,
        session_id,
        session_version: 1,
        destination: Ipv4Addr::LOCALHOST,
        port: 5201,
        ttl: 32,
        payload_type: 97,
        encoding: anyway_stream::proto::pcm::Encoding::L24,
        sample_rate: 48_000,
        channels: 2,
        frames_per_packet: 48,
        ref_clock: anyway_stream::proto::sdp::RefClock::Local,
        media_clock_offset: Some(0),
        source: None,
    };
    let join = |id: u32, over_running| Action::Join {
        id,
        stream: of("anyway-route port of a line", u64::from(id)),
        second: None,
        wait_for_ptp_ms: 0,
        stream_clock: true,
        listen: false,
        watch: false,
        from: [None; 2],
        over_running,
    };
    let used = channel_set(&[1, 2]);
    let none = Box::new(|| Err("no sound device".into()));
    let mut runner = Runner::new(Ipv4Addr::LOCALHOST, none);
    // Left first, then the other joined.
    runner.apply_line(&join(1, false), used).unwrap();
    runner.end_line_source(1);
    assert_eq!(
        runner.lines.going.len(),
        1,
        "for as long as nobody needs its port"
    );
    runner.apply_line(&join(2, false), used).unwrap();
    assert_eq!(runner.lines.going.len(), 0);
    // The other joined first.
    runner.apply_line(&join(1, false), used).unwrap();
    runner.end_line_source(2);
    assert_eq!(runner.lines.going.len(), 0);
    // Joined again over itself.
    runner.apply_line(&join(1, true), used).unwrap();
    assert!(runner.lines.sources[&1].held.replaced.is_empty());
    assert!(runner.lines.sources[&1].held.session.is_some());
    runner.stop_all();
}

/// Two blocks of one source, one of 5 ms and one of 10 ms, with the shifts the core gives their
/// sends: a plain receiver of each hears the source whole, and the same samples come 5 ms (240
/// frames) later by the timestamps of the second.
#[test]
fn two_blocks_on_one_source_at_5_and_10_ms_are_5_ms_apart() {
    judged(|| {
        let Some(mut lab) = Lab::new(42_384, 100) else {
            return;
        };
        let (five, ten) = (line_shift_frames(5), line_shift_frames(10));
        assert_eq!((five, ten), (SHIFT, SHIFT + 240));
        lab.open_beside(LINE + 1, 103, ten);
        lab.join(1, false);
        lab.route(Some((1, 1)), None);
        lab.relays.routes(&LineRoutes {
            line: LINE + 1,
            channels: vec![Some((1, 1)), None],
        });
        lab.run(700);
        lab.heard.clear();
        lab.beside.as_mut().unwrap().3.clear();
        lab.run(1_000);
        let (heard, at_ten) = (&lab.heard, &lab.beside.as_ref().unwrap().3);
        // (A busy computer may be late with a packet of a source now and then.)
        let whole = count(heard, five, 0, (1, 1)).0;
        assert!(
            whole > heard.len() * 9 / 10,
            "5 ms: {whole} of {}",
            heard.len()
        );
        let whole = count(at_ten, ten, 0, (1, 1)).0;
        assert!(
            whole > at_ten.len() * 9 / 10,
            "10 ms: {whole} of {}",
            at_ten.len()
        );
        // The same samples, 240 frames apart.
        let by_time: BTreeMap<u32, &Vec<[i32; 2]>> =
            at_ten.iter().map(|(_, at, f)| (*at, f)).collect();
        let pairs = heard.iter().filter_map(|(_, at, frames)| {
            let later = by_time.get(&at.wrapping_add(240))?;
            Some(
                frames
                    .iter()
                    .zip(later.iter())
                    .all(|(a, b)| a[0] == b[0] && a[0] != 0),
            )
        });
        let (alike, all) = pairs.fold((0, 0), |(n, all), same| (n + usize::from(same), all + 1));
        assert!(all > 500 && alike > all * 9 / 10, "{alike} of {all} alike");
    });
}

/// A block renamed and labelled while it plays (`SendAction::Describe`): its session is described
/// anew, at a higher version announced over SAP and reported, under the same session; its packets
/// run on, none lost, and it carries what it carried throughout: the relay is the same one.
#[test]
fn a_block_described_anew_while_it_plays_runs_on_with_no_hole() {
    judged(|| {
        let Some(mut lab) = Lab::new(42_394, 110) else {
            return;
        };
        let sap_in = net::open_receiver(
            anyway_stream::proto::sap::MULTICAST,
            anyway_stream::proto::sap::PORT,
            lab.interface,
            true,
        )
        .unwrap();
        sap_in.set_nonblocking(true).unwrap();
        lab.join(1, false);
        lab.route(Some((1, 1)), None);
        lab.run(700);
        let before = lab.sends.reports();
        let [(LINE, report)] = &before[..] else {
            panic!("{before:?}");
        };
        let was = Sdp::parse(report.sdp.as_ref().unwrap()).unwrap().streams()[0].clone();
        lab.heard.clear();
        let names = vec!["Amp L".to_string(), "Amp R".to_string()];
        lab.sends.describe(LINE, "Foyer", &names);
        lab.run(700);
        lab.no_packet_is_lost();
        let (right, _, other) = lab.count(0, (1, 1));
        let all = lab.heard.len();
        assert!(all > 500, "{all} heard");
        assert!(
            right > all * 9 / 10 && other <= all / 20,
            "{right} {other} of {all}"
        );
        // Reported and announced anew, the same session at a higher version.
        let after = lab.sends.reports();
        let [(LINE, report)] = &after[..] else {
            panic!("{after:?}");
        };
        assert!(report.open && report.died.is_none(), "{report:?}");
        assert_eq!(report.generation, 1, "not opened again");
        let now = Sdp::parse(report.sdp.as_ref().unwrap()).unwrap().streams()[0].clone();
        assert_eq!(now.name, "Foyer");
        assert!(now.session_version > was.session_version);
        assert_eq!((now.session_id, now.origin), (was.session_id, was.origin));
        let at = format!("c=IN IP4 {}/", lab.group);
        let mut announced = Vec::new();
        let mut buffer = [0u8; 4096];
        while let Ok(n) = sap_in.recv(&mut buffer) {
            let Ok(packet) = anyway_stream::proto::sap::SapPacket::parse(&buffer[..n]) else {
                continue;
            };
            if packet.payload.contains(&at) {
                announced.push((packet.deletion, packet.payload.to_string()));
            }
        }
        assert!(
            announced.iter().all(|(deletion, _)| !deletion),
            "never withdrawn"
        );
        let last = &announced.last().expect("announced").1;
        assert!(last.contains("s=Foyer\r\n"), "{last}");
        assert!(last.contains("i=2 channels: Amp L, Amp R\r\n"), "{last}");
        let version = Sdp::parse(last).unwrap().streams()[0].session_version;
        assert_eq!(version, now.session_version);
    });
}

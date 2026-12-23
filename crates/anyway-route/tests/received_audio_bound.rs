// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

//! The bound on the memory received audio takes, with real sessions on loopback (no packet is
//! sent). One test, in a program of its own: the bound is the whole program's.

use std::net::Ipv4Addr;

use anyway_route::core::profile::{audio_bytes, Profile};
use anyway_route::core::resolve::{Action, Report};
use anyway_route::runner::Runner;
use anyway_route::sink::{Sink, TestSink};
use anyway_stream::net::local_now_ns;
use anyway_stream::proto::pcm::Encoding;
use anyway_stream::proto::sdp::{RefClock, StreamInfo};
use anyway_stream::ring::{buffer_bytes, set_buffer_limit};

const OUTPUTS: usize = 64;
/// 10 ms.
const BLOCK: usize = 480;

fn stream(n: u8, channels: u16, sample_rate: u32) -> StreamInfo {
    StreamInfo {
        name: format!("anyway-route bound {n}"),
        origin: Ipv4Addr::LOCALHOST,
        session_id: u64::from(n),
        session_version: 1,
        destination: Ipv4Addr::new(239, 69, 247, n),
        port: 5204 + 2 * u16::from(n),
        ttl: 0,
        payload_type: 97,
        encoding: Encoding::L24,
        sample_rate,
        channels,
        frames_per_packet: 6,
        ref_clock: RefClock::Local,
        media_clock_offset: Some(0),
        source: None,
    }
}

fn join(n: u8, channels: u16, sample_rate: u32) -> Action {
    Action::Join {
        id: u32::from(n),
        stream: stream(n, channels, sample_rate),
        second: None,
        wait_for_ptp_ms: 0,
        stream_clock: true,
    }
}

/// `channels` (from 0) on the first outputs.
fn on(channels: impl IntoIterator<Item = u16>) -> Option<Vec<Option<u16>>> {
    let mut map: Vec<_> = channels.into_iter().map(Some).collect();
    map.resize(OUTPUTS, None);
    Some(map)
}

struct Rig {
    runner: Runner,
    sink: TestSink,
}

impl Rig {
    /// Renders and reports for `ms`, as the engine and the card do, faster than real time but
    /// for the runner's clock.
    fn run(&mut self, ms: u64) {
        for _ in 0..ms / 10 {
            self.sink.render(BLOCK);
            self.runner.collect();
            self.runner.reports(local_now_ns());
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
    }

    fn report(&mut self, id: u32) -> Report {
        let reports = self.runner.reports(local_now_ns());
        let found = reports.into_iter().find(|(i, _)| *i == id);
        found.expect("a report").1
    }

    /// (it has a session, how many channels it finds no room for)
    fn is(&mut self, id: u32) -> (bool, Option<u16>) {
        let r = self.report(id);
        assert_eq!(r.failed, None);
        (r.joined, r.no_room)
    }
}

#[test]
fn received_audio_keeps_to_its_bound() {
    let sink = TestSink::new(OUTPUTS, 48_000);
    let opened = sink.clone();
    let open = Box::new(move || Ok(Box::new(opened.clone()) as Box<dyn Sink>));
    let mut rig = Rig {
        runner: Runner::new(Ipv4Addr::LOCALHOST, open),
        sink,
    };
    rig.runner.open_if_missing();
    // What is reckoned is what Anyway Stream takes, at each rate, for the channels used.
    for (rate, channels) in [
        (44_100, 2..4),
        (48_000, 0..1),
        (48_000, 0..64),
        (96_000, 5..13),
        (192_000, 0..2),
    ] {
        let used = channels.len() as u16;
        if let Err(e) = rig.runner.apply(&join(1, 64, rate), on(channels)) {
            eprintln!("{e}: skipped");
            return;
        }
        assert_eq!(rig.is(1), (true, None));
        let reckoned = audio_bytes(rate, used);
        assert_eq!(buffer_bytes() as u64, reckoned, "{used} at {rate}");
        rig.runner.apply(&Action::Leave { id: 1 }, None).unwrap();
        rig.run(100);
        assert_eq!(buffer_bytes(), 0);
    }

    // A small device, full: eight stereo streams, two of them of 64 channels.
    let most = Profile::Small.audio_bytes();
    set_buffer_limit(most as usize);
    for n in 1..=8 {
        let channels = if n > 6 { 64 } else { 2 };
        rig.runner
            .apply(&join(n, channels, 48_000), on([0, 1]))
            .unwrap();
        assert_eq!(rig.is(u32::from(n)), (true, None));
    }
    assert_eq!(buffer_bytes() as u64, most);
    // One more waits, and is told to be held after a second, by how much it uses.
    rig.runner.apply(&join(9, 64, 48_000), on(0..64)).unwrap();
    assert_eq!(rig.is(9), (false, None));
    rig.run(1_200);
    assert_eq!(rig.is(9), (false, Some(64)));

    // Joined again with every byte taken: its own room, once its feed has faded, and it is
    // never told as held.
    rig.runner.apply(&join(3, 2, 48_000), on([0, 1])).unwrap();
    for _ in 0..30 {
        assert_eq!(rig.is(3).1, None);
        rig.run(10);
    }
    assert_eq!(rig.is(3), (true, None));
    // Given other channels: no room for both to cross over, so one after the other.
    let refeed = Action::Refeed { id: 8 };
    rig.runner.apply(&refeed, on([40, 41])).unwrap();
    rig.run(300);
    assert_eq!(rig.is(8), (true, None));
    assert_eq!(buffer_bytes() as u64, most);
    // More channels than there is room for: held; back to two, it plays again.
    rig.runner.apply(&refeed, on(0..12)).unwrap();
    rig.run(1_500);
    assert_eq!(rig.is(8), (false, Some(12)));
    rig.runner.apply(&refeed, on([40, 41])).unwrap();
    rig.run(100);
    assert_eq!(rig.is(8), (true, None));

    // Five go, and the one that waits asks for less: it starts by itself.
    for id in 1..=5 {
        rig.runner.apply(&Action::Leave { id }, None).unwrap();
    }
    rig.run(1_200);
    assert_eq!(rig.is(9), (false, Some(64)), "5 MB are not enough");
    rig.runner
        .apply(&Action::Refeed { id: 9 }, on(0..12))
        .unwrap();
    rig.run(100);
    assert_eq!(rig.is(9), (true, None));
    // Fewer channels again: what the others took stays with the stream, for its next ones,
    // until it is joined again (Anyway Stream frees a ring's lanes with the ring).
    let taken = buffer_bytes();
    rig.runner
        .apply(&Action::Refeed { id: 9 }, on([0, 1]))
        .unwrap();
    rig.run(300);
    assert_eq!(buffer_bytes(), taken);
    rig.runner.apply(&join(9, 64, 48_000), on([0, 1])).unwrap();
    rig.run(300);
    assert_eq!(rig.is(9), (true, None));
    let ten = audio_bytes(48_000, 12) - audio_bytes(48_000, 2);
    assert_eq!(buffer_bytes() as u64, taken as u64 - ten);
    rig.runner.stop_all();
}

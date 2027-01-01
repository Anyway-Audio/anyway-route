// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

use super::*;
use anyway_stream::{capture, ring};

/// `frames` frames of `channels` channels, each a sine of its own amplitude.
fn sines(amplitudes: &[f32], frames: usize, from: usize) -> Vec<f32> {
    let mut out = Vec::new();
    for n in from..from + frames {
        // 1 kHz at 48 kHz: 48 samples a period, its peak on a sample.
        let s = (std::f32::consts::TAU * n as f32 / 48.0).sin();
        out.extend(amplitudes.iter().map(|a| a * s));
    }
    out
}

fn near(l: Option<Level>, peak: f32, rms: f32) {
    let l = l.expect("measured");
    assert!((l.peak_db - peak).abs() < 0.05, "{l:?}, not {peak}");
    assert!((l.rms_db - rms).abs() < 0.05, "{l:?}, not {rms}");
}

fn plan(inputs: usize, outputs: usize) -> LevelPlan {
    LevelPlan {
        inputs,
        outputs,
        receives: vec![None; outputs],
        more: Vec::new(),
        sends: Vec::new(),
    }
}

#[test]
fn a_tap_measures_each_channels_peak_and_rms_since_the_last_read() {
    let (levels, mut tap) = Levels::new(3);
    let mut taken = Taken::new(levels);
    assert_eq!(taken.read(), None, "nothing measured yet");
    for block in 0..10 {
        tap.measure(&sines(&[1.0, 0.5, 0.0], 480, block * 480));
    }
    let all = taken.read().unwrap();
    near(all[0], 0.0, -3.01);
    near(all[1], -6.02, -9.03);
    let silent = all[2].unwrap();
    assert_eq!(silent.peak_db, f32::NEG_INFINITY, "digital silence");
    assert_eq!(silent.rms_db, f32::NEG_INFINITY);
    // A read starts the next: a short peak shows in one period and not in the one after.
    tap.measure(&sines(&[0.1, 0.1, 0.1], 480, 0));
    near(taken.read().unwrap()[0], -20.0, -23.01);
    assert_eq!(taken.read(), None);
}

#[test]
fn a_tap_measures_nothing_while_nobody_watches() {
    let (levels, mut tap) = Levels::new(1);
    tap.measure(&[1.0; 48]);
    let mut taken = Taken::new(levels.clone());
    assert_eq!(taken.read(), None);
    tap.measure(&[0.5; 48]);
    near(taken.read().unwrap()[0], -6.02, -6.02);
    drop(taken);
    tap.measure(&[1.0; 48]);
    assert_eq!(levels.totals().unwrap().0, 48);
    // Watched again, what was before does not count.
    let mut taken = Taken::new(levels);
    tap.measure(&[0.25; 48]);
    near(taken.read().unwrap()[0], -12.04, -12.04);
}

#[test]
fn a_very_quiet_channel_measured_in_small_blocks_keeps_its_level() {
    // One step of 24-bit audio, a packet of 48 frames at a time.
    let (levels, mut tap) = Levels::new(1);
    let mut taken = Taken::new(levels);
    for _ in 0..2_000 {
        tap.measure(&[1.0 / 8_388_608.0; 48]);
    }
    near(taken.read().unwrap()[0], -138.47, -138.47);
}

#[test]
fn a_channel_with_samples_that_are_not_numbers_has_no_level_and_the_others_do() {
    for bad in [f32::NAN, f32::INFINITY, f32::MAX] {
        let (levels, mut tap) = Levels::new(2);
        let mut taken = Taken::new(levels);
        tap.measure(&[bad, 0.5, 0.5, 0.5]);
        tap.measure(&[0.5; 96]);
        let all = taken.read().unwrap();
        assert_eq!(all[0], None, "{bad}: neither silent nor a lower level");
        near(all[1], -6.02, -6.02);
        tap.measure(&[0.5; 96]);
        near(taken.read().unwrap()[0], -6.02, -6.02);
    }
    // As the inputs and the received streams are read, too.
    let (mut writer, capture) = capture::buffer(2, 48_000, 48_000);
    let mut follow = Follow::new(1, capture, 2, 48_000);
    let (mut scratch, mut marks) = (Vec::new(), Vec::new());
    writer.write(&[0.5; 960], 0);
    follow.read(&mut scratch, &mut marks);
    writer.write(&[0.5; 960], 0);
    writer.write(&[f32::NAN, 0.5].repeat(480), 0);
    follow.read(&mut scratch, &mut marks);
    let all = follow.levels.unwrap();
    assert_eq!(all[0], None);
    near(all[1], -6.02, -6.02);
}

#[test]
fn a_sample_far_below_any_audio_is_silence() {
    let (levels, mut tap) = Levels::new(1);
    let mut taken = Taken::new(levels);
    tap.measure(&[1e-39, -1e-25, 9e-11]);
    let all = taken.read().unwrap();
    assert_eq!(all[0].unwrap().peak_db, f32::NEG_INFINITY);
}

#[test]
fn a_reader_that_goes_does_not_stop_the_one_that_took_its_place() {
    let (levels, mut tap) = Levels::new(1);
    let old = Taken::new(levels.clone());
    let mut new = Taken::new(levels);
    drop(old);
    // Off until the next read, which turns it on again.
    new.read();
    tap.measure(&[0.5; 48]);
    near(new.read().unwrap()[0], -6.02, -6.02);
}

#[test]
fn a_reader_that_starts_while_a_block_is_being_written_counts_from_after_it() {
    let (levels, mut tap) = Levels::new(1);
    let mut first = Taken::new(levels.clone());
    tap.measure(&[1.0; 4_800]);
    first.read().unwrap();
    drop(first);
    // The writer held up in the middle of a block, as a reader sees it.
    levels.writing.fetch_add(1, Ordering::Relaxed);
    let mut taken = Taken::new(levels.clone());
    levels.writing.fetch_add(1, Ordering::Relaxed);
    assert_eq!(taken.read(), None);
    tap.measure(&[0.5; 48]);
    near(taken.read().unwrap()[0], -6.02, -6.02);
}

/// The outputs of a card with the click guard (PipeWire's and the Mac's) are measured as the
/// guard hands them on: what the card gets, held back and faded.
#[test]
fn a_guarded_cards_outputs_are_measured() {
    use anyway_stream::playout::LinkOffset;
    use anyway_stream::stream_clock::SharedStreamClock;
    use anyway_stream_audio::FeedConfig;

    let (mut front, mut mixer, mut guard) = crate::mixer_front::MixerFront::new(2, 48_000, 480);
    let mut taken = Taken::new(front.levels());
    let (mut writer, stream) = ring::ring(1, 65_536);
    let clock = Arc::new(SharedStreamClock::new());
    clock.publish(Some(ClockModel::fixed(0, 0)));
    let media = MediaClock {
        sample_rate: 48_000,
        offset: 0,
    };
    let map = vec![None, Some(0)];
    let offset = LinkOffset::fixed(48_000, 2_400);
    front
        .add(FeedConfig::new(stream, clock, media, offset, 1, map))
        .unwrap();
    let mut data = vec![0.0f32; 960];
    let mut heard = 0.0f32;
    // Half a second, read after its last 100 ms: past the start's fade.
    for block in 0..50i64 {
        // The stream comes as it is played.
        writer.put(block as u32 * 480, &[0.5; 480]);
        if block == 40 {
            taken.read();
        }
        guard.render(&mut mixer, &mut data, block * 10_000_000, 5_000_000);
        heard = heard.max(data[959]);
    }
    assert!((heard - 0.5).abs() < 0.01, "the card is given {heard}");
    let all = taken.read().expect("the guard's outputs are measured");
    assert_eq!(all[0].unwrap().peak_db, f32::NEG_INFINITY);
    near(all[1], -6.02, -6.02);
}

#[test]
fn a_read_during_the_measuring_never_mixes_two_blocks() {
    let (levels, mut tap) = Levels::new(2);
    let mut taken = Taken::new(levels);
    let stop = Arc::new(AtomicBool::new(false));
    let s = stop.clone();
    let writer = std::thread::spawn(move || {
        let block = [0.5f32; 960];
        while !s.load(Ordering::Relaxed) {
            tap.measure(&block);
            std::thread::sleep(std::time::Duration::from_micros(20));
        }
    });
    let mut reads = 0;
    // As many as it takes, on a machine with other work too.
    let end = std::time::Instant::now() + std::time::Duration::from_secs(60);
    while reads < 2_000 && std::time::Instant::now() < end {
        if let Some(all) = taken.read() {
            reads += 1;
            for l in all {
                near(l, -6.02, -6.02);
            }
        }
    }
    stop.store(true, Ordering::Relaxed);
    writer.join().unwrap();
    assert_eq!(reads, 2_000);
}

/// A reader on a hub whose points a test sets.
fn reader() -> (Arc<LevelHub>, LevelReader) {
    let hub = Arc::new(LevelHub::default());
    let mut reader = LevelReader::new(hub.clone());
    reader.watch(true);
    (hub, reader)
}

#[test]
fn the_inputs_are_read_from_the_capture_buffer() {
    let (mut writer, capture) = capture::buffer(2, 48_000, 48_000);
    let (hub, mut reader) = reader();
    let point = |reader: &CaptureReader| InputPoint {
        reader: reader.clone(),
        channels: 2,
        rate: 48_000,
    };
    hub.set_points(Points {
        inputs: Some((1, point(&capture))),
        ..Points::default()
    });
    writer.write(&sines(&[1.0, 1.0], 480, 0), 0);
    let none = vec![None, None, None];
    assert_eq!(reader.read(&plan(3, 0)).inputs, none, "from now on");
    for block in 0..10 {
        writer.write(&sines(&[0.5, 0.0], 480, block * 480), 0);
    }
    let inputs = reader.read(&plan(3, 0)).inputs;
    near(inputs[0], -6.02, -9.03);
    assert_eq!(inputs[1].unwrap().peak_db, f32::NEG_INFINITY);
    assert_eq!(inputs[2], None, "an input the device does not have");
    // Nothing captured since: not measured, not silent.
    assert_eq!(reader.read(&plan(3, 0)).inputs, none);
    // The device let go of.
    hub.set_points(Points::default());
    writer.write(&sines(&[1.0, 1.0], 480, 0), 0);
    assert_eq!(reader.read(&plan(3, 0)).inputs, none);
}

#[test]
fn a_received_channel_is_read_by_the_output_it_is_routed_to() {
    let (mut writer, stream) = ring::ring(4, 65_536);
    let (hub, mut reader) = reader();
    hub.set_points(Points {
        receives: vec![(
            7,
            1,
            ReceivePoint {
                reader: stream,
                channels: 4,
                rate: 48_000,
            },
        )],
        ..Points::default()
    });
    let mut plan = plan(0, 4);
    plan.receives = vec![Some((7, 2)), None, Some((7, 0)), Some((9, 0))];
    // Near the wrap of the stream's 32-bit frame count.
    let start = u32::MAX - 2_000;
    let mut at = start;
    let mut send = |amplitudes: &[f32; 4], packets: usize| {
        for _ in 0..packets {
            writer.put(at, &sines(amplitudes, 48, at.wrapping_sub(start) as usize));
            at = at.wrapping_add(48);
        }
        at
    };
    send(&[1.0; 4], 20);
    assert_eq!(reader.read(&plan).receives, [None; 4]);
    send(&[0.1, 1.0, 0.5, 1.0], 100);
    let got = reader.read(&plan).receives;
    // The first 10 ms are from before: louder.
    assert!(got[0].is_some() && got[2].is_some());
    assert_eq!((got[1], got[3]), (None, None));
    send(&[0.1, 1.0, 0.5, 1.0], 100);
    let got = reader.read(&plan).receives;
    near(got[0], -6.02, -9.03);
    near(got[2], -20.0, -23.01);
    // The packets stop: not measured, not silent.
    reader.read(&plan);
    assert_eq!(reader.read(&plan).receives, [None; 4]);
}

#[test]
fn a_streams_lost_packets_do_not_count_as_silence() {
    let (mut writer, stream) = ring::ring(1, 65_536);
    let (hub, mut reader) = reader();
    hub.set_points(Points {
        receives: vec![(
            1,
            1,
            ReceivePoint {
                reader: stream,
                channels: 1,
                rate: 48_000,
            },
        )],
        ..Points::default()
    });
    let mut plan = plan(0, 1);
    plan.receives = vec![Some((1, 0))];
    writer.put(0, &[0.5; 480]);
    writer.put(480, &[0.5; 480]);
    reader.read(&plan);
    // Every other packet is lost.
    for packet in (20..120u32).step_by(2) {
        writer.put(packet * 48, &[0.5; 48]);
    }
    let got = reader.read(&plan).receives[0];
    near(got, -6.02, -6.02);
}

#[test]
fn a_stream_that_starts_again_elsewhere_is_followed_from_there() {
    let (mut writer, stream) = ring::ring(1, 65_536);
    let mut follow = Follow::new(1, stream, 1, 48_000);
    let (mut scratch, mut marks) = (Vec::new(), Vec::new());
    writer.put(1_000_000, &[0.5; 4_800]);
    follow.read(&mut scratch, &mut marks);
    assert!(follow.levels.is_none());
    writer.reset();
    writer.put(500, &[0.25; 4_800]);
    follow.read(&mut scratch, &mut marks);
    writer.put(5_300, &[0.25; 4_800]);
    follow.read(&mut scratch, &mut marks);
    near(follow.levels.as_ref().unwrap()[0], -12.04, -12.04);
}

#[test]
fn a_reader_that_ends_turns_the_measuring_off() {
    let (hub, mut reader) = reader();
    let (levels, _tap) = Levels::new(1);
    hub.set_points(Points {
        outputs: Some(levels.clone().into()),
        ..Points::default()
    });
    reader.read(&plan(0, 1));
    assert!(hub.watched() && levels.watched.load(Ordering::Relaxed));
    reader.scratch.resize(960, 0.0);
    reader.watch(false);
    assert_eq!(reader.scratch.capacity(), 0, "and lets its memory go");
    reader.watch(true);
    reader.read(&plan(0, 1));
    drop(reader);
    assert!(!hub.watched() && !levels.watched.load(Ordering::Relaxed));
}

/// A sound device opened directly: Anyway Stream's `Output` measures in its own callback, and its
/// levels are read as the engine's own are.
#[test]
fn a_device_opened_directly_is_measured_and_not_watched_as_a_thread() {
    let (hub, mut reader) = reader();
    let (card, mut card_tap) = anyway_stream::levels::Levels::new(2);
    let (other, mut other_tap) = anyway_stream::levels::Levels::new(1);
    hub.set_points(Points {
        outputs: Some(SinkLevels::Device(card.clone())),
        others: vec![(1, SinkLevels::Device(other))],
        ..Points::default()
    });
    let mut plan = plan(0, 2);
    plan.more = vec![(BLOCK_OUTPUTS + 1, 1)];
    // Held by the reader of a server that is ending: read as soon as that one has gone.
    let held = card.watch().unwrap();
    assert_eq!(reader.read(&plan).outputs, [None; 3]);
    drop(held);
    assert_eq!(reader.read(&plan).outputs, [None; 3], "nothing played yet");
    for block in 0..10 {
        card_tap.measure(&sines(&[0.5, 0.0], 480, block * 480));
        other_tap.measure(&sines(&[0.25], 480, block * 480));
    }
    let outputs = reader.read(&plan).outputs;
    near(outputs[0], -6.02, -9.03);
    assert_eq!(outputs[1].unwrap().peak_db, f32::NEG_INFINITY);
    near(outputs[2], -12.04, -15.05);
    // It counts no blocks: never taken for a thread that stands still.
    assert_eq!(hub.threads(), []);
    // Nobody watches: it stops measuring, and another may watch.
    reader.watch(false);
    assert!(card.watch().is_some());
}

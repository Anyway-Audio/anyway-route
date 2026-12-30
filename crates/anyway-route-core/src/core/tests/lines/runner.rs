// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

//! What the core tells the runner of the lines, and what it makes of the runner's word: "Sent" means
//! that audio goes out.

use super::found::{doc_of, give};
use super::second::{all_alerts, more, since};
use super::*;
use crate::dante::document::tests::computer;
use crate::dropouts::Sample;
use crate::profile::Profile;

fn playing(tag: &str) -> (Rig, Id) {
    let mut r = Rig::new(tag, &[Unit::new("Mic", 1), Unit::new("Desk", 2)]);
    let uid = r.add(1);
    r.route(uid, 1, Some(("Mic", 1)));
    r.run(5_000);
    assert_eq!(r.word(uid, 1), (SourceState::Sent, None));
    (r, uid)
}

/// The source arrived, and nothing of it went out: "Sent", for good, and no alert.
#[test]
fn what_arrives_and_does_not_go_out_is_not_sent() {
    let cases = [
        (Relay::Late, "too late for a delay of 5 ms: choose 10 ms"),
        // Found by the lab: now and then one was in time, and it was "Sent".
        (
            Relay::MostLate,
            "too late for a delay of 5 ms: choose 10 ms",
        ),
        (Relay::Lost, "lost on their way"),
        (Relay::NotHeld, "none of its audio is there"),
        (Relay::NoTap, "its session is not timed by PTP yet"),
        (Relay::NoWord, "the engine does not say"),
    ];
    for (n, (relay, why)) in cases.into_iter().enumerate() {
        let (mut r, uid) = playing(&format!("runner-relay-{n}"));
        r.relay = relay;
        r.run(2_500);
        let (state, word) = r.word(uid, 1);
        assert_eq!(state, SourceState::NotSent, "{relay:?}");
        let word = word.unwrap();
        assert!(
            word.starts_with("Mic arrives, and is not sent: ") && word.contains(why),
            "{word}"
        );
        r.run(8_000);
        let said = r.alert(AlertKind::LineSilent).unwrap_or_default();
        assert!(
            said.contains("Amp 1, channel 1: Mic") && said.contains(why),
            "{said}"
        );
        r.relay = Relay::Goes;
        r.run(6_000);
        assert_eq!(r.word(uid, 1).0, SourceState::Sent);
        assert_eq!(all_alerts(&r), "");
        // What was missing stays readable until 10 s have gone by without it.
        r.run(20_000);
        assert_eq!(r.word(uid, 1), (SourceState::Sent, None));
    }
    // At 10 ms there is no longer one to choose.
    let (mut r, uid) = playing("runner-relay-10");
    r.c.set_block_delay(r.now, r.now, uid, 10).unwrap();
    r.take();
    r.relay = Relay::Late;
    r.run(3_000);
    let word = r.word(uid, 1).1.unwrap();
    assert!(
        word.contains("too late for a delay of 10 ms now and then: look at the network"),
        "{word}"
    );
}

/// 10 ms is offered only where it covers how late the source is measured to be (8 ms after the
/// timestamps, with Dante's 2 ms): a source 25 ms late (as an old sender's was) is too late for any
/// delay, and one not measured yet is offered none.
#[test]
fn ten_ms_is_offered_only_where_it_cures_the_lateness() {
    let cases = [
        (
            Some(8),
            "too late for a delay of 5 ms: choose 10 ms (up to 8 ms late)",
        ),
        (
            Some(9),
            "up to 9 ms late, too late for any delay: its sender sends late (an old one may)",
        ),
        (
            Some(25),
            "up to 25 ms late, too late for any delay: its sender sends late (an old one may)",
        ),
        (
            None,
            "too late for a delay of 5 ms; how late is not measured yet",
        ),
    ];
    for (n, (late_ms, words)) in cases.into_iter().enumerate() {
        let (mut r, uid) = playing(&format!("runner-late-{n}"));
        r.source_late_ms = late_ms;
        r.relay = Relay::Late;
        r.run(2_500);
        let word = r.word(uid, 1).1.unwrap();
        assert!(word.contains(words), "{late_ms:?}: {word}");
        assert_eq!(word.contains("choose 10 ms"), n == 0, "{word}");
    }
    let (mut r, uid) = playing("runner-late-some");
    r.source_late_ms = Some(25);
    r.relay = Relay::SomeLate;
    r.run(30_000);
    let word = r.word(uid, 1).1.unwrap();
    assert_eq!(word, "about 2 % of its audio comes up to 25 ms late, too late for any delay: its sender sends late (an old one may), or the network between it and this computer holds it");
}

/// Some of it too late: it is sent, and that is there to be read; an alert where it is more than one in a
/// hundred for 20 s. What is said stands still while the figure wavers.
#[test]
fn what_goes_out_in_part_says_so() {
    let (mut r, uid) = playing("runner-some");
    r.relay = Relay::FewLate;
    r.run(60_000);
    let few = "less than 1 % of its audio comes too late for a delay of 5 ms: choose 10 ms (up to 6 ms late)";
    assert_eq!(r.word(uid, 1), (SourceState::Sent, Some(few.into())));
    assert_eq!(all_alerts(&r), "");
    r.relay = Relay::SomeLate;
    r.run(15_000);
    assert_eq!(all_alerts(&r), "", "not for a moment");
    r.run(20_000);
    let (state, word) = r.word(uid, 1);
    let much =
        "about 2 % of its audio comes too late for a delay of 5 ms: choose 10 ms (up to 6 ms late)";
    assert_eq!((state, word.as_deref()), (SourceState::Sent, Some(much)));
    let said = r.alert(AlertKind::LineLoses).unwrap();
    assert_eq!(
        said,
        format!("a Dante output block loses audio: Amp 1, channel 1: Mic: {much}")
    );
    r.relay = Relay::Goes;
    r.run(45_000);
    assert_eq!(r.word(uid, 1), (SourceState::Sent, None));
    assert_eq!(all_alerts(&r), "");
}

/// A packet of 4 ms cannot be sent on 3 ms after its first sample: known before one has come.
#[test]
fn a_source_whose_packets_are_too_long_for_the_delay_is_said_at_once() {
    let mut long = Unit::new("Mic", 1);
    long.format.1 = 192;
    let mut r = Rig::new("runner-long", &[long]);
    let uid = r.add(1);
    r.route(uid, 1, Some(("Mic", 1)));
    r.run(1_000);
    let said = r.alert(AlertKind::LineLoses).unwrap();
    assert_eq!(
        said,
        "a Dante output block loses audio: Amp 1, channel 1: Mic: its packets are 4 ms long: choose 10 ms"
    );
    r.c.set_block_delay(r.now, r.now, uid, 10).unwrap();
    r.take();
    r.run(10_000);
    assert_eq!(all_alerts(&r), "");
}

/// "format mismatch" said nothing of what to do.
#[test]
fn a_source_at_another_rate_is_said_with_the_rate() {
    let mut fast = Unit::new("Mic", 1);
    fast.format = (96_000, 96);
    let mut r = Rig::new("runner-rate", &[fast]);
    let uid = r.add(1);
    r.route(uid, 1, Some(("Mic", 1)));
    r.run(10_000);
    assert_eq!(
        r.alert(AlertKind::LineSilent).unwrap(),
        "a Dante output block is silent: Amp 1, channel 1: Mic is at 96000 Hz, and a Dante output block carries 48000 Hz only: set it to 48000 Hz"
    );
}

/// The old source goes on until the new one is taken over: that is not the new one's audio.
#[test]
fn a_channel_that_still_carries_another_is_not_sent() {
    let (mut r, uid) = playing("runner-old");
    r.relay = Relay::Old;
    r.route(uid, 1, Some(("Desk", 1)));
    r.run(5_000);
    assert_eq!(r.word(uid, 1).0, SourceState::NotSent);
    r.relay = Relay::Goes;
    r.run(500);
    assert_eq!(r.word(uid, 1), (SourceState::Sent, None));
}

/// A line opened again began with silence, and nobody told the runner what it carries.
#[test]
fn what_a_line_carries_is_told_right_after_each_open() {
    let (mut r, uid) = playing("runner-routes");
    let now = r.now;
    let told = |r: &mut Rig| -> Vec<&'static str> {
        let acts = r.c.take_send_actions();
        let all =
            acts.iter().filter_map(|a| match a {
                SendAction::Open { .. } => Some("open"),
                SendAction::Close { .. } => Some("close"),
                SendAction::Routes(l) => {
                    assert_eq!(l.channels[1], None);
                    assert!(
                        l.channels[0].is_some_and(|(id, from)| from == 1 && r.c.is_line_source(id))
                    );
                    Some("routes")
                }
                _ => None,
            });
        all.collect()
    };
    r.c.set_block_delay(now, now, uid, 10).unwrap();
    assert_eq!(told(&mut r), ["close", "open", "routes"]);
    // After a loss of the clock too, at the window that opens it.
    r.c.send_clock(now, now, PtpState::Unlocked);
    assert_eq!(told(&mut r), ["close"]);
    r.c.send_clock(now, now, PtpState::Following);
    let id = *r.listens.keys().next().unwrap();
    r.c.line_heard(now + 600, now, id, &[], 0);
    assert_eq!(told(&mut r), ["open", "routes"]);
    // One that carries nothing is told nothing.
    r.c.route_line(now, now, uid, 1, None).unwrap();
    r.c.take_send_actions();
    r.c.set_block_delay(now, now, uid, 5).unwrap();
    assert_eq!(told(&mut r), ["close", "open"]);
}

#[test]
fn the_runner_can_tell_what_is_for_a_line() {
    let (mut r, _) = playing("runner-whose");
    let source = *r.sessions.keys().next().unwrap();
    let line = r.line();
    assert!(r.c.is_line_source(source) && !r.c.is_line_source(line) && !r.c.is_line_source(1));
    assert!(r.c.sends_lines());
    // Without its lines it needs no clock for them.
    let other = vec![Computer {
        id: computer(9),
        name: "Rack".into(),
        ..Computer::default()
    }];
    r.c.set_line_carriers(r.now, r.now, other).unwrap();
    assert!(!r.c.sends_lines());
    let d = Dir::new("runner-none");
    let none = Core::open(
        Store::at(d.file()),
        None,
        "A",
        None,
        Vec::new(),
        false,
        0,
        0,
    );
    assert!(!none.sends_lines() && !none.is_line_source(1));
}

/// The runner's words of a line's source went to an endpoint that does not exist, its counts nowhere,
/// and a session that could not start read "no packets".
#[test]
fn what_is_said_of_a_lines_source_reaches_a_person() {
    let (mut r, uid) = playing("runner-words");
    let (source, line) = (*r.sessions.keys().next().unwrap(), r.line());
    let seq = r.c.history().last_seq();
    r.c.say(r.now, source, "joined on PTP");
    r.c.say(r.now, line, "opened late");
    let all = r.c.history().since(seq);
    let all: Vec<(u32, &str)> = all
        .iter()
        .map(|e| (e.subscription, e.line.as_str()))
        .collect();
    let want = [
        (0, "for the Dante output blocks, Mic: joined on PTP"),
        (0, "Amp 1: opened late"),
    ];
    assert_eq!(all, want);
    for n in 0..3u64 {
        let sample = Sample {
            session: 1,
            packets: 1_000 * n,
            lost: 7 * n,
            rate: 48_000,
            packet_frames: 48,
            ..Sample::default()
        };
        r.c.sample(r.now + n, r.now, source, &sample);
    }
    assert_eq!(r.c.counters(source).map(|c| c.since_start.lost), Some(14));
    // Counted no more once it is received no more.
    r.failed = Some("too many open files".into());
    r.units[0].on = false;
    r.run(15_000);
    let said = r.alert(AlertKind::LineSilent).unwrap();
    assert!(
        said.contains("Mic cannot be received: too many open files"),
        "{said}"
    );
    r.route(uid, 1, None);
    assert_eq!(r.c.counters(source), None);
    assert!(r
        .c
        .history()
        .newest(200)
        .iter()
        .all(|e| e.subscription == 0));
}

/// The lines' audio was counted nowhere: 160 MB of 128, and a person's own stream was held for it.
#[test]
fn the_lines_have_a_share_of_the_memory_and_no_more() {
    let units: Vec<Unit> = (1..=4).map(|n| Unit::new(&format!("Box {n}"), n)).collect();
    let mut r = Rig::new("runner-memory", &units);
    r.c.patch.profile = Profile::Small;
    let small = Profile::Small;
    let uids: Vec<Id> = (1..=4).map(|n| r.c.add_amp(r.now, n, 8).unwrap()).collect();
    let mut refused = None;
    let mut taken = 0;
    'all: for (n, uid) in uids.iter().enumerate() {
        for c in 1..=8 {
            let to = Some(source(&format!("Box {}", n + 1), c));
            match r.c.route_line(r.now, r.now, *uid, c, to) {
                Ok(()) => taken += 1,
                Err(e) => {
                    refused = Some(e.to_string());
                    break 'all;
                }
            }
        }
    }
    // 0.5 MB for each of four sources and 0.25 MB for a channel.
    assert_eq!(taken, 24);
    let refused = refused.unwrap();
    assert!(
        refused.contains("would take 8.3 MB, and this engine has 8 MB for it"),
        "{refused}"
    );
    assert!(doc_of(&r).audio_bytes() <= small.line_audio_bytes());
    // One used already costs nothing more, and one that is taken away makes room.
    r.route(uids[3], 8, Some(("Box 1", 1)));
    r.take();
    // A document that asks for more is refused as an edit is.
    let mut d = doc_of(&r);
    let new = more(&mut d, computer(2), 20, 8, 900);
    let gone = d.lines.iter().find(|l| l.uid == uids[3]).unwrap().uid;
    d.remove_line(gone).unwrap();
    for c in 1..=8 {
        let from = Some(source("Box 4", c + 8));
        d.set_route(computer(2), new, c, from, 99).unwrap();
    }
    let seq = r.c.history().last_seq();
    let refused = give(&mut r, &d).unwrap_err().to_string();
    assert!(refused.contains("has 8 MB for it: use fewer"), "{refused}");
    assert!(since(&r, seq).contains(&refused));
    // What the runner is to keep of a source.
    r.run(1_000);
    let boxes: Vec<u32> = r.sessions.keys().copied().collect();
    let of = |id: &u32| r.c.line_source_channels(*id).len();
    assert_eq!(boxes.iter().map(of).sum::<usize>(), 24);
    assert_eq!(r.c.line_source_channels(1), [0; 0]);
}

/// Two blocks playing the same source, the first at 5 ms, the second at 10 ms.
fn two_playing(tag: &str) -> (Rig, Id, Id) {
    let mut r = Rig::new(tag, &[Unit::new("Mic", 1)]);
    let (a, b) = (r.add(1), r.add(2));
    r.route(a, 1, Some(("Mic", 1)));
    r.route(b, 1, Some(("Mic", 1)));
    r.c.set_block_delay(r.now, r.now, b, 10).unwrap();
    r.run(5_000);
    assert_eq!(r.word(a, 1), (SourceState::Sent, None));
    assert_eq!(r.word(b, 1), (SourceState::Sent, None));
    (r, a, b)
}

/// The send of block `uid` as it is open now, and its shift in frames.
fn sent(r: &Rig, uid: Id) -> (SendSpec, u32) {
    let mut open = r.open.values().map(|(s, _)| s);
    let spec = open.find(|s| s.uid == uid.to_string()).unwrap().clone();
    let Feed::Line { shift_frames, .. } = spec.feed else {
        panic!("no line");
    };
    (spec, shift_frames)
}

/// A block's delay is its own: changing it opens that block again (the same session, group and
/// SSRC) and leaves the other open as it was, so its packets run on without a gap. The history says
/// which block it was; nothing of it is in the chain.
#[test]
fn changing_one_blocks_delay_reopens_that_block_alone() {
    let (mut r, a, b) = two_playing("runner-block-delay");
    let ((spec_a, shift_a), (spec_b, shift_b)) = (sent(&r, a), sent(&r, b));
    // (5 - 2) and (10 - 2) ms in frames: Dante's 2 ms are its receiver's.
    assert_eq!((shift_a, shift_b), (144, 384));
    let seq = r.c.history().last_seq();
    let acts = {
        r.c.set_block_delay(r.now, r.now, a, 10).unwrap();
        r.c.take_send_actions()
    };
    let ids = |want: u32| {
        acts.iter().any(|act| match act {
            SendAction::Open { spec } => spec.id == want,
            SendAction::Close { id, .. } => *id == want,
            SendAction::Routes(l) => l.line == want,
            _ => false,
        })
    };
    assert!(ids(spec_a.id), "{acts:?}");
    assert!(!ids(spec_b.id), "the other is left alone: {acts:?}");
    let opened = acts.iter().find_map(|act| match act {
        SendAction::Open { spec } => Some(spec.clone()),
        _ => None,
    });
    let opened = opened.unwrap();
    assert_eq!(
        (opened.session_id, opened.group, opened.port),
        (spec_a.session_id, spec_a.group, spec_a.port)
    );
    let Feed::Line {
        shift_frames, ssrc, ..
    } = opened.feed
    else {
        panic!("no line");
    };
    let Feed::Line { ssrc: was, .. } = spec_a.feed else {
        panic!("no line");
    };
    assert_eq!((shift_frames, ssrc), (384, was));
    let said = since(&r, seq);
    assert!(said.ends_with("\nAmp 1: delay to Dante 10 ms"), "{said}");
    assert!(said.lines().all(|l| l.starts_with("Amp 1: ")), "{said}");
    let now = r.c.lines().unwrap();
    let delays: Vec<u16> = now.lines.iter().map(|l| l.delay_ms).collect();
    assert_eq!(delays, [10, 10]);
    assert_eq!(now.document.unwrap().chain.delay_ms, 5, "not the chain's");
    // The same again changes nothing, and none but 5 or 10 is taken.
    let seq = r.c.history().last_seq();
    r.c.set_block_delay(r.now, r.now, a, 10).unwrap();
    assert!(r.c.take_send_actions().is_empty());
    assert_eq!(since(&r, seq), "");
    let refused = r.c.set_block_delay(r.now, r.now, b, 7);
    assert_eq!(refused, Err(Refused::Line(LineError::BadDelay(7))));
    assert!(since(&r, seq).starts_with("Amp 2 was not given another delay: "));
}

/// The words of a source too late, by the delay of the block it is on: 8 ms late is cured by 10 ms
/// on a block of 5 ms, and only now and then too late on one of 10 ms; 25 ms late is too late for
/// any, and its sender is the one to look at, on each.
#[test]
fn a_source_8_ms_late_on_a_5_ms_block_asks_for_10_ms_and_one_25_ms_late_names_its_sender() {
    let (mut r, a, b) = two_playing("runner-block-late");
    r.source_late_ms = Some(8);
    r.relay = Relay::Late;
    r.run(2_500);
    let word = |r: &Rig, uid| r.word(uid, 1).1.unwrap();
    let (on_a, on_b) = (word(&r, a), word(&r, b));
    assert!(
        on_a.contains("too late for a delay of 5 ms: choose 10 ms (up to 8 ms late)"),
        "{on_a}"
    );
    assert!(
        on_b.contains("too late for a delay of 10 ms now and then: look at the network"),
        "{on_b}"
    );
    r.source_late_ms = Some(25);
    r.run(2_500);
    for uid in [a, b] {
        let w = word(&r, uid);
        assert!(
            w.contains(
                "up to 25 ms late, too late for any delay: its sender sends late (an old one may)"
            ),
            "{w}"
        );
        assert!(!w.contains("choose 10 ms"), "{w}");
    }
}

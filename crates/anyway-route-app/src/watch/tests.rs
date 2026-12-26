// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

use super::*;

/// An alert numbered `number`, about `subject`.
fn alert(number: u64, subject: &str, text: &str) -> Failed {
    Failed {
        number,
        subject: subject.into(),
        text: text.into(),
        acknowledged: false,
    }
}

/// One whose number and subject do not matter.
fn silent() -> Vec<Failed> {
    vec![alert(1, "silent 1", "Console mix: no sound arriving")]
}

const WALL: u64 = 1_798_207_500_000;

/// Engines, and a clock that steps by half a second.
struct Run {
    w: Watch,
    now: u64,
    network: bool,
    seen: Vec<Seen>,
    events: Vec<(u64, EventKind, String)>,
    told: Vec<(u64, Notice)>,
}

impl Run {
    /// `n` engines that answer, at the start of the app.
    fn started(n: usize) -> Run {
        let seen = (0..n)
            .map(|i| Seen {
                id: format!("id{i:02}"),
                name: format!("E{i:02}"),
                up: true,
                ..Seen::default()
            })
            .collect();
        Run {
            w: Watch::new(0),
            now: 0,
            network: true,
            seen,
            events: Vec::new(),
            told: Vec::new(),
        }
    }

    /// `n` engines that have answered for a while.
    fn of(n: usize) -> Run {
        let mut run = Run::started(n);
        run.pass(QUIET + 500);
        run.events.clear();
        assert_eq!(run.told, [], "nothing is told of a start");
        run
    }

    fn pass(&mut self, ms: u64) {
        let end = self.now + ms;
        while self.now < end {
            let (events, told) = self
                .w
                .look(self.now, WALL + self.now, self.network, &self.seen);
            let event = |e: Event| (self.now, e.kind, e.name);
            self.events.extend(events.into_iter().map(event));
            self.told.extend(told.into_iter().map(|n| (self.now, n)));
            self.now += 500;
        }
    }

    fn titles(&mut self) -> Vec<String> {
        let told = std::mem::take(&mut self.told);
        told.into_iter().map(|(_, n)| n.title).collect()
    }

    fn kinds(&mut self) -> Vec<EventKind> {
        std::mem::take(&mut self.events)
            .into_iter()
            .map(|(_, k, _)| k)
            .collect()
    }
}

#[test]
fn a_loss_is_told_within_four_seconds_and_the_return_with_how_long_it_was() {
    let mut r = Run::of(3);
    let at = r.now;
    r.seen[1].up = false;
    r.pass(60_000);
    assert!(r.told[0].0 - at <= 4_000, "{}", r.told[0].0 - at);
    assert_eq!(
        r.told[0].1,
        Notice {
            title: "E01 does not answer".into(),
            body: "Whether its sound goes on is not known from here.".into()
        }
    );
    assert_eq!(r.titles().len(), 1, "once");
    r.seen[1].up = true;
    r.pass(60_000);
    assert_eq!(
        r.told[0].1,
        Notice {
            title: "E01 is back".into(),
            body: "It did not answer for 60 s.".into()
        }
    );
    assert_eq!(r.titles().len(), 1);
    assert_eq!(r.kinds(), [EventKind::Lost, EventKind::Back]);
}

#[test]
fn a_blink_is_in_the_history_and_not_told() {
    let mut r = Run::of(1);
    r.seen[0].up = false;
    r.pass(1_000);
    r.seen[0].up = true;
    r.pass(60_000);
    assert_eq!(r.titles(), [""; 0]);
    assert_eq!(r.kinds(), [EventKind::Lost, EventKind::Back]);
}

/// Lost, and back before the loss was told (it waited for others): neither is told.
#[test]
fn a_loss_over_before_it_was_told_takes_its_return_with_it() {
    let mut r = Run::of(1);
    r.seen[0].up = false;
    r.pass(2_500);
    assert_eq!(r.told, []);
    r.seen[0].up = true;
    r.pass(60_000);
    assert_eq!(r.titles(), [""; 0]);
}

/// Two streams fall silent one after the other, with one text (finding 4): both are told.
#[test]
fn a_second_alert_that_reads_alike_is_told_too() {
    let mut r = Run::of(1);
    r.seen[0].failed = vec![alert(1, "silent 1", "silence: no packets")];
    r.pass(30_000);
    assert_eq!(r.titles(), ["E00 needs attention"]);
    r.seen[0]
        .failed
        .push(alert(2, "silent 2", "silence: no packets"));
    r.pass(30_000);
    assert_eq!(r.titles(), ["E00 needs attention"]);
    // One of them is over: only that.
    r.events.clear();
    r.seen[0].failed.remove(0);
    r.pass(10_000);
    assert_eq!(r.kinds(), [EventKind::Settled]);
}

/// A text that changes every second (a count in it) is one alert, told with what it says then.
#[test]
fn an_alert_whose_text_keeps_changing_is_told_once() {
    let mut r = Run::of(1);
    for n in 0..60 {
        r.seen[0].failed = vec![alert(1, "late", &format!("{n} packets late"))];
        r.pass(1_000);
    }
    assert_eq!(r.told.len(), 1);
    assert_ne!(r.told[0].1.body, "0 packets late");
    assert_eq!(r.kinds(), [EventKind::Attention]);
}

#[test]
fn an_acknowledged_alert_is_not_told_and_not_over() {
    let mut r = Run::of(1);
    r.seen[0].failed = silent();
    r.seen[0].failed[0].acknowledged = true;
    r.pass(30_000);
    assert_eq!(r.titles(), [""; 0]);
    // Told, then acknowledged: it goes on.
    let mut r = Run::of(1);
    r.seen[0].failed = silent();
    r.pass(30_000);
    r.seen[0].failed[0].acknowledged = true;
    r.pass(30_000);
    assert_eq!(r.kinds(), [EventKind::Attention]);
    r.seen[0].failed.clear();
    r.pass(1_000);
    assert_eq!(r.kinds(), [EventKind::Settled]);
}

/// The cable of this computer is pulled, and its interfaces say nothing of it (finding 6).
#[test]
fn all_engines_gone_at_once_is_one_sentence_about_this_computer() {
    let mut r = Run::of(20);
    for i in 0..20 {
        r.seen[i].up = false;
        if i % 5 == 4 {
            r.pass(500);
        }
    }
    r.pass(60_000);
    let told: Vec<&Notice> = r.told.iter().map(|t| &t.1).collect();
    assert_eq!(
        told,
        [&Notice {
            title: "No engine answers any more".into(),
            body: "All 20 went at once: this computer's own connection may be gone.".into(),
        }]
    );
    assert!(r.kinds().contains(&EventKind::AllLost));
}

/// This computer's own Wi-Fi goes three times: no engine comes and goes.
#[test]
fn an_engine_is_not_blamed_for_this_computers_connection_nor_for_a_wake() {
    let mut r = Run::of(4);
    for wake in [false, false, true, true] {
        if wake {
            r.w.quiet(r.now);
            r.pass(500);
        }
        for s in &mut r.seen {
            s.up = false;
        }
        r.pass(20_000);
        for s in &mut r.seen {
            s.up = true;
        }
        r.pass(40_000);
    }
    let kinds = r.kinds();
    assert!(!kinds.contains(&EventKind::Unsteady), "{kinds:?}");
    assert!(!r.titles().iter().any(|t| t.contains("come")));
}

/// Names and texts come from the network (finding 8).
#[test]
fn what_an_engine_calls_itself_cannot_hide_what_is_said_of_it() {
    let mut r = Run::of(2);
    r.seen[0].name = format!("\u{202e}{}\n\u{7}", "long ".repeat(50));
    r.seen[0].up = false;
    r.pass(10_000);
    let n = r.told.remove(0).1;
    let ends = n.title.ends_with(" does not answer");
    assert!(ends && n.title.contains('…'), "{n:?}");
    assert!(n.title.chars().count() <= 60, "{n:?}");
    r.seen[1].failed = vec![alert(1, "x", "a\u{202e}b\nc\u{7}")];
    r.pass(10_000);
    assert_eq!(r.told[0].1.body, "ab c");
}

/// A switch goes: its 20 engines fall silent over two seconds, and come back over three.
#[test]
fn a_switch_that_goes_is_told_once() {
    let mut r = Run::of(25);
    for i in 0..20 {
        r.seen[i].up = false;
        if i % 5 == 4 {
            r.pass(500);
        }
    }
    r.pass(120_000);
    let plain = |s: &str| s.replace(['\u{2068}', '\u{2069}'], "");
    assert_eq!(r.told.len(), 1, "{:?}", r.told);
    assert_eq!(r.told[0].1.title, "20 engines do not answer");
    assert_eq!(plain(&r.told[0].1.body), "E00, E01, E02 and 17 more");
    r.told.clear();
    for i in 0..20 {
        r.seen[i].up = true;
        if i % 5 == 4 {
            r.pass(500);
        }
    }
    r.pass(120_000);
    assert_eq!(r.titles(), ["20 engines are back"]);
}

#[test]
fn one_that_comes_and_goes_is_told_as_such_and_then_left_alone() {
    let mut r = Run::of(2);
    for _ in 0..100 {
        r.seen[0].up = false;
        r.pass(10_000);
        r.seen[0].up = true;
        r.pass(10_000);
    }
    let titles = r.titles();
    assert_eq!(
        titles,
        [
            "E00 does not answer",
            "E00 is back",
            "E00 does not answer",
            "E00 is back",
            "E00 comes and goes"
        ]
    );
    // 100 losses: seven lines, not two hundred.
    assert_eq!(r.kinds().len(), 7);
    r.pass(STEADY_AFTER + 10_000);
    assert_eq!(r.titles(), ["E00 stays"]);
    assert_eq!(r.kinds(), [EventKind::Steady]);
    // And told of again as any other.
    r.seen[0].up = false;
    r.pass(10_000);
    assert_eq!(r.titles(), ["E00 does not answer"]);
}

#[test]
fn an_unsteady_one_that_stays_away_is_told() {
    let mut r = Run::of(1);
    for _ in 0..3 {
        r.seen[0].up = false;
        r.pass(1_000);
        r.seen[0].up = true;
        r.pass(1_000);
    }
    r.pass(10_000);
    assert_eq!(r.titles(), ["E00 comes and goes"]);
    r.seen[0].up = false;
    r.pass(GONE_AFTER + 10_000);
    assert_eq!(r.titles(), ["E00 does not answer"]);
}

#[test]
fn what_fails_is_told_once_with_its_words() {
    let mut r = Run::of(3);
    r.seen[2].failed = silent();
    r.pass(300_000);
    assert_eq!(
        r.told.iter().map(|t| &t.1).collect::<Vec<_>>(),
        [&Notice {
            title: "E02 needs attention".into(),
            body: "Console mix: no sound arriving".into()
        }]
    );
    r.told.clear();
    // Over, and raised again and again: not told within ten minutes, then once more.
    for n in 0..20 {
        r.seen[2].failed.clear();
        r.pass(5_000);
        r.seen[2].failed = vec![alert(2 + n, "silent 1", "Console mix: no sound arriving")];
        r.pass(5_000);
    }
    assert_eq!(r.titles(), [""; 0]);
    r.pass(SAME_AGAIN);
    assert_eq!(r.titles(), ["E02 needs attention"]);
}

/// An alert that stands while the app starts, on an engine it knew and on one it finds: shown,
/// in the history once, never told; and told if it is raised anew much later.
#[test]
fn what_had_failed_before_the_start_is_not_told() {
    let mut r = Run::of(1);
    let old = silent();
    r.seen.push(Seen {
        id: "kept".into(),
        name: "Kept".into(),
        ..Seen::default()
    });
    r.pass(2_000);
    (r.seen[1].up, r.seen[1].failed) = (true, old.clone());
    r.seen.push(Seen {
        id: "found".into(),
        name: "Found".into(),
        up: true,
        failed: old.clone(),
        ..Seen::default()
    });
    r.pass(3_600_000);
    // Lost and back with the same alert: it is the same.
    r.seen[2].up = false;
    r.pass(60_000);
    r.seen[2].up = true;
    r.pass(3_600_000);
    assert_eq!(r.titles(), ["Found does not answer", "Found is back"]);
    let noted = r.kinds();
    let noted = noted.iter().filter(|k| **k == EventKind::Attention);
    assert_eq!(noted.count(), 2);
    r.seen[1].failed.clear();
    r.pass(SAME_AGAIN);
    r.seen[1].failed = old;
    r.pass(60_000);
    assert_eq!(r.titles(), ["Kept needs attention"]);
}

#[test]
fn a_fault_over_in_a_moment_is_not_told() {
    let mut r = Run::of(1);
    r.seen[0].failed = vec![alert(1, "late", "late")];
    r.pass(2_000);
    r.seen[0].failed.clear();
    r.pass(60_000);
    assert_eq!(r.titles(), [""; 0]);
    assert_eq!(r.kinds(), []);
}

#[test]
fn many_faults_at_once_are_one_notice() {
    let mut r = Run::of(20);
    for s in &mut r.seen {
        s.failed = vec![alert(1, "clock", "clock lost"), silent().remove(0)];
    }
    r.pass(120_000);
    assert_eq!(r.titles(), ["20 engines need attention"]);
}

#[test]
fn the_computers_own_network_gone_is_told_as_that() {
    let mut r = Run::of(20);
    r.network = false;
    r.pass(5_000);
    for s in &mut r.seen {
        s.up = false;
    }
    r.pass(300_000);
    assert_eq!(r.titles(), ["This computer is off the network"]);
    assert_eq!(r.kinds(), [], "no engine was seen to be lost");
    r.network = true;
    r.pass(5_000);
    for s in &mut r.seen[1..] {
        s.up = true;
    }
    r.pass(60_000);
    // All but one are back: only that one is told.
    assert_eq!(
        r.titles(),
        [
            "This computer is on the network again",
            "E00 does not answer"
        ]
    );
    assert_eq!(r.kinds(), [EventKind::Gap, EventKind::Lost]);
}

#[test]
fn after_a_wake_the_engines_have_time_to_answer_again() {
    let mut r = Run::of(5);
    r.now += 8 * 3_600_000;
    r.w.quiet(r.now);
    for s in &mut r.seen {
        s.up = false;
    }
    r.pass(8_000);
    for s in &mut r.seen[..3] {
        s.up = true;
    }
    r.pass(120_000);
    assert_eq!(r.titles(), ["2 engines do not answer"]);
}

/// The app has just started: an engine that was seen well and went is told in the normal time.
#[test]
fn a_loss_right_after_the_start_is_told_in_the_normal_time() {
    let mut r = Run::started(2);
    r.pass(5_000);
    let at = r.now;
    r.seen[0].up = false;
    r.pass(10_000);
    let after = r.told[0].0 - at;
    assert!(after <= 4_000, "{after} ms");
}

/// Likewise after a wake, for one that has answered again since.
#[test]
fn one_that_answered_since_the_wake_is_not_kept_quiet() {
    let mut r = Run::of(3);
    r.w.quiet(r.now);
    r.pass(500);
    r.seen[0].up = false;
    r.seen[1].up = false;
    r.pass(3_000);
    r.seen[0].up = true;
    r.pass(3_000);
    assert_eq!(r.told, []);
    let at = r.now;
    r.seen[0].up = false;
    r.pass(5_000);
    assert_eq!(r.told[0].1.title, "E00 does not answer");
    assert!(r.told[0].0 - at <= 4_000);
}

#[test]
fn an_engine_that_never_answered_is_neither_lost_nor_back() {
    let mut r = Run::of(1);
    r.seen.push(Seen {
        id: "kept".into(),
        name: "Kept".into(),
        ..Seen::default()
    });
    r.pass(120_000);
    r.seen[1].up = true;
    r.pass(120_000);
    assert_eq!(r.titles(), [""; 0]);
    assert_eq!(r.kinds(), [EventKind::Found]);
}

#[test]
fn one_no_longer_watched_is_not_told_of() {
    let mut r = Run::of(2);
    r.seen[0].up = false;
    r.pass(2_000);
    r.seen.remove(0);
    r.pass(60_000);
    assert_eq!(r.titles(), [""; 0]);
}

/// The worst: 200 engines, each lost, back and failing at random, for an hour.
#[test]
fn no_storm_tells_more_than_the_budget() {
    let mut r = Run::of(200);
    let mut x = 1u64;
    for _ in 0..3_600 {
        for s in &mut r.seen {
            x ^= x << 13;
            x ^= x >> 7;
            x ^= x << 17;
            if x.is_multiple_of(20) {
                s.up = !s.up;
            }
            if x % 20 == 1 {
                s.failed = vec![alert(x, &format!("{}", x % 97), "fault")];
            }
        }
        r.pass(1_000);
    }
    let told = r.told.len() as u64;
    // The budget, what one look may tell past it, and one a REFILL.
    let most = 5 + 7 + 3_600_000 / REFILL;
    assert!(told <= most, "{told} told, {most} at most");
    let writes = r.events.len();
    // About a line a minute and engine: the alerts' ends and beginnings.
    assert!(writes < 200 * 3_600 / 10, "{writes}");
}

/// One was switched off yesterday and stays listed; now this computer's cable is pulled (review
/// n1).
#[test]
fn one_long_gone_does_not_hide_that_all_others_went_at_once() {
    let mut r = Run::of(6);
    r.seen[0].up = false;
    r.pass(400_000);
    assert_eq!(r.titles(), ["E00 does not answer"]);
    for s in &mut r.seen {
        s.up = false;
    }
    r.pass(60_000);
    assert_eq!(r.told[0].1.title, words::ALL_GONE);
    assert_eq!(r.told[0].1.body, words::all_gone(5, true));
    assert_eq!(r.titles().len(), 1);
}

/// All go together and all but one come back: that one is told by its name (review n2).
#[test]
fn of_all_gone_the_one_that_stays_gone_is_told_by_name() {
    let mut r = Run::of(3);
    for s in &mut r.seen {
        s.up = false;
    }
    r.pass(30_000);
    assert_eq!(r.titles(), [words::ALL_GONE]);
    let back = r.now;
    (r.seen[1].up, r.seen[2].up) = (true, true);
    r.pass(600_000);
    let named = r
        .told
        .iter()
        .find(|(_, n)| n.title == "E00 does not answer");
    let took = named.expect("told by name").0 - back;
    assert!(took <= 24_000, "after {took} ms");
    assert_eq!(r.titles(), ["2 engines are back", "E00 does not answer"]);
}

/// The network comes and goes after all were gone: the one that stays gone is told by name all
/// the same.
#[test]
fn one_that_stays_gone_is_named_though_the_others_come_and_go() {
    let mut r = Run::of(3);
    let mut back = None;
    r.pass(1_000);
    for _ in 0..8 {
        r.seen.iter_mut().for_each(|s| s.up = false);
        r.pass(10_000);
        back = back.or(Some(r.now));
        (r.seen[1].up, r.seen[2].up) = (true, true);
        r.pass(12_000);
    }
    let named: Vec<u64> = r
        .told
        .iter()
        .filter(|(_, n)| n.title == "E00 does not answer")
        .map(|(t, _)| *t)
        .collect();
    assert_eq!(named.len(), 1, "{:?}", r.told);
    let took = named[0] - back.unwrap();
    assert!(took <= AFTER_ALL_MOST + 25_000, "after {took} ms");
}

/// The last of them is seen to be gone a moment after that was told: it is not told again.
#[test]
fn that_all_are_gone_is_told_once() {
    let mut r = Run::of(4);
    r.seen[0].up = false;
    r.pass(1_000);
    r.seen[1].up = false;
    r.pass(1_500);
    (r.seen[2].up, r.seen[3].up) = (false, false);
    r.pass(120_000);
    assert_eq!(r.titles(), [words::ALL_GONE]);
}

/// One engine that is listed at two addresses is told by its name when it goes.
#[test]
fn one_engine_at_two_addresses_is_not_all_engines_at_once() {
    let mut r = Run::of(2);
    r.seen[1].again = true;
    r.pass(1_000);
    r.seen.iter_mut().for_each(|s| s.up = false);
    r.pass(60_000);
    assert_eq!(r.titles(), ["2 engines do not answer"]);
}

/// Told as lost by one name, back for a moment by another, and gone again: told by the name it has.
#[test]
fn one_renamed_between_two_losses_is_told_by_its_new_name() {
    let mut r = Run::of(3);
    r.seen[0].up = false;
    r.pass(10_000);
    assert_eq!(r.titles(), ["E00 does not answer"]);
    (r.seen[0].up, r.seen[0].name) = (true, "Desk".into());
    r.pass(1_000);
    r.seen[0].up = false;
    r.pass(60_000);
    assert_eq!(r.titles(), ["Desk does not answer"]);
    // By the same name it is not told twice.
    r.seen[0].up = true;
    r.pass(1_000);
    r.seen[0].up = false;
    r.pass(50_000);
    assert_eq!(r.titles().len(), 1, "it comes and goes by now");
}

/// Alerts at random, among losses, wakes and a network that flaps (review n12): each that stands is
/// told and in the history, once, by a name.
#[test]
fn alerts_at_random_are_each_told_once() {
    const IN_TIME: u64 = 150_000;
    /// Since when it stands with its engine up, whose it is, whether it is in the history, and told.
    struct Raised(u64, usize, bool, bool);
    for seed in 1..=150u64 {
        let mut s = seed.wrapping_mul(0x9e37_79b9_7f4a_7c15) | 1;
        let mut dice = |n: u64| {
            s ^= s << 13;
            s ^= s >> 7;
            s ^= s << 17;
            s % n
        };
        let mut r = Run::started(4);
        let mut all: BTreeMap<String, Raised> = BTreeMap::new();
        let mut number = 0;
        for t in (0..3_600_000u64).step_by(500) {
            if t > 1_000 && dice(100) == 0 {
                let i = dice(4) as usize;
                let e = &mut r.seen[i];
                match dice(4) {
                    0 | 1 => {
                        number += 1;
                        let text = format!("<{number}>");
                        e.failed.push(alert(number, &format!("s{number}"), &text));
                        all.insert(text, Raised(t, i, false, false));
                    }
                    2 if !e.failed.is_empty() => {
                        all.remove(&e.failed.remove(0).text);
                    }
                    _ => e.up = !e.up,
                }
            }
            if dice(2_000) == 0 {
                let up = dice(2) == 0;
                r.seen.iter_mut().for_each(|e| e.up = up);
            }
            if dice(3_000) == 0 {
                r.w.quiet(t);
            }
            let (events, notices) = r.w.look(t, WALL + t, true, &r.seen);
            for e in events.iter().filter(|e| e.kind == EventKind::Attention) {
                let raised = all.get_mut(&e.text).expect("it stands");
                assert!(!std::mem::replace(&mut raised.2, true), "{seed}: {e:?}");
            }
            for n in notices.iter().filter(|n| n.title.contains("attention")) {
                let said = format!("{} {}", n.title, n.body);
                for raised in all.values_mut().filter(|a| a.2) {
                    let name = &r.seen[raised.1].name;
                    raised.3 |= said.contains(name.as_str()) || said.contains(" more");
                }
            }
            for (text, raised) in &mut all {
                if !r.seen[raised.1].up {
                    raised.0 = t;
                }
                assert!(raised.3 || t - raised.0 < IN_TIME, "{seed}: {text} at {t}");
            }
        }
    }
}

/// Connected, and it answers nothing: told as any loss, once, with a line of its own; that its
/// connection goes as well adds none.
#[test]
fn an_engine_that_is_connected_and_does_not_answer_is_told_once() {
    let mut r = Run::of(3);
    (r.seen[1].up, r.seen[1].silent) = (false, true);
    r.pass(30_000);
    r.seen[1].silent = false;
    r.pass(30_000);
    assert_eq!(r.titles(), ["E01 does not answer"]);
    r.seen[1].up = true;
    r.pass(30_000);
    assert_eq!(r.titles(), ["E01 is back"]);
    assert_eq!(r.kinds(), [EventKind::Silent, EventKind::Back]);
}

#[test]
fn an_engine_that_stood_still_for_a_moment_is_neither_told_nor_written_down() {
    let mut r = Run::of(2);
    (r.seen[1].up, r.seen[1].silent) = (false, true);
    r.pass(1_000);
    (r.seen[1].up, r.seen[1].silent) = (true, false);
    r.pass(60_000);
    assert_eq!(r.titles(), [""; 0]);
    assert_eq!(r.kinds(), []);
}

/// Two that are connected and do not answer: their connections stand, so this computer's does.
/// They are told by name.
#[test]
fn engines_that_are_connected_and_silent_are_not_all_gone_at_once() {
    let mut r = Run::of(2);
    for s in &mut r.seen {
        (s.up, s.silent) = (false, true);
    }
    r.pass(30_000);
    assert_eq!(r.told.len(), 1);
    assert_eq!(
        r.told[0].1,
        Notice {
            title: "2 engines do not answer".into(),
            body: "E00, E01".into()
        }
    );
    assert_eq!(r.kinds(), [EventKind::Silent, EventKind::Silent]);
}

/// The cable is pulled while one of them had been asked something: it is silent first, and then
/// all are gone.
#[test]
fn a_pulled_cable_is_told_as_one_though_one_engine_was_silent_first() {
    let mut r = Run::of(3);
    (r.seen[0].up, r.seen[0].silent) = (false, true);
    r.pass(3_000);
    for s in &mut r.seen {
        (s.up, s.silent) = (false, false);
    }
    r.pass(30_000);
    assert_eq!(r.titles(), ["No engine answers any more"]);
}

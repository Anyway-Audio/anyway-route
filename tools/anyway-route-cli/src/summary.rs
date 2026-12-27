// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

//! How things stand, as entries of the log: the clock, what is wrong with the engine, and each
//! route that is not wholly well, and each Dante line. A report made after a crash, or with no engine running, has nothing else to tell it by.

use anyway_route::core::core::{Core, LineNow};
use anyway_route::core::dante::line::SourceState;
use anyway_route::core::line::{self, Built, Line};
use anyway_route::core::network::ClockRole;
use anyway_route::core::resolve::{Fine, State};
use anyway_route::core::send_state::{SendFine, SendState};
use anyway_route::core::{entry, health, health::Health};
use anyway_route::log::report::SUMMARY;

/// The first, once the routes have had their time.
const FIRST_MS: u64 = 15_000;
const HOUR_MS: u64 = 3_600_000;
/// For an alert no sooner after the last than this.
const ALERT_MS: u64 = 600_000;
/// The most routes named in one.
const MOST: usize = 64;

/// When the next is due.
pub struct Due {
    at_ms: u64,
    last_ms: Option<u64>,
    /// The newest alert seen.
    alert: u64,
    /// One was raised since the last summary.
    raised: bool,
}

impl Due {
    pub fn new(now_ms: u64) -> Due {
        Due {
            at_ms: now_ms + FIRST_MS,
            last_ms: None,
            alert: 0,
            raised: false,
        }
    }

    pub fn is_now(&mut self, now_ms: u64, health: &Health) -> bool {
        let newest = health.alerts().iter().map(|a| a.seq).max().unwrap_or(0);
        self.raised |= newest > self.alert;
        self.alert = self.alert.max(newest);
        let again = self
            .last_ms
            .is_some_and(|t| now_ms.saturating_sub(t) >= ALERT_MS);
        let due = now_ms >= self.at_ms || (self.raised && again);
        if due {
            (self.last_ms, self.at_ms, self.raised) = (Some(now_ms), now_ms + HOUR_MS, false);
        }
        due
    }
}

/// The entries, each with the route it is about.
pub fn lines(core: &Core) -> Vec<(u32, Line)> {
    let clock = core.clock();
    let role = match clock.role {
        ClockRole::None => "no PTP clock runs",
        ClockRole::Leading => "leads",
        ClockRole::Following => "follows",
        ClockRole::Alone => "runs by itself",
        #[allow(unreachable_patterns)]
        _ => "another role",
    };
    let leader = clock
        .leader
        .as_deref()
        .map(|l| entry!(Info, Clock, ", leader {}", line::id(l)));
    let offset = clock
        .offset_ns
        .map(|ns| entry!(Info, Clock, ", offset {} us", ns / 1000));
    let patch = core.patch();
    let on = |all: usize, well: usize| Built(format!("{well} of {all}"));
    let subs: Vec<_> = patch.subscriptions.iter().filter(|s| s.enabled).collect();
    let sends: Vec<_> = patch.sends.iter().filter(|s| s.enabled).collect();
    let hears = |id| core.state(id).map(|s| s.fine) == Some(Fine::Receiving);
    let goes = |id| core.send_state(id).map(|s| s.fine) == Some(SendFine::Sending);
    let mut lines = vec![(
        0,
        entry!(
            Info,
            Engine,
            "{}clock: {}{}{}{}; {} subscriptions receive, {} sends are sent, {} alerts",
            SUMMARY,
            role,
            if clock.locked { ", locked" } else { "" },
            leader,
            offset,
            on(subs.len(), subs.iter().filter(|s| hears(s.id)).count()),
            on(sends.len(), sends.iter().filter(|s| goes(s.id)).count()),
            core.health().alerts().len()
        ),
    )];
    let of = |id: u32| {
        let all = core.health().alerts().iter();
        let bad = all.filter(|a| a.level() != health::Level::Info || a.endpoint == 0);
        bad.filter(move |a| a.endpoint == id)
    };
    let engine = of(0).map(|a| {
        let (level, area) = (a.line("").level, a.line("").area);
        let line = entry!(Info, Engine, "{}{}", SUMMARY, a.line("alert: "));
        (0, line.at(level).of(area))
    });
    let route = |id: u32, kind, name, wrong: Vec<Line>| {
        let alerts = of(id).map(|a| a.line(""));
        let why: Vec<Line> = wrong.into_iter().chain(alerts).collect();
        (!why.is_empty()).then(|| {
            let (name, why) = (line::name(name), line::joined(&why, "; "));
            let line = entry!(Warn, Stream, "{}{} {}: {}", SUMMARY, kind, name, why);
            (id, line)
        })
    };
    let heard = subs.iter().filter_map(|s| {
        let wrong = core.state(s.id).map(wrong_with).unwrap_or_default();
        route(s.id, "subscription", &s.name, wrong)
    });
    let sent = sends.iter().filter_map(|s| {
        let wrong = core.send_state(s.id).map(wrong_with_send);
        route(s.id, "send", &s.name, wrong.unwrap_or_default())
    });
    lines.extend(dante_lines(core));
    let mut all = engine.chain(heard).chain(sent);
    lines.extend(all.by_ref().take(MOST));
    let more = all.count();
    if more > 0 {
        lines.push((0, entry!(Warn, Engine, "{}and {} more", SUMMARY, more)));
    }
    // One piece of work, however much is wrong.
    let whole = lines.into_iter().map(|(id, line)| (id, line.of_work()));
    whole.collect()
}

/// Each Dante line, well or not, and before them how many are. Nothing where there is none.
fn dante_lines(core: &Core) -> Vec<(u32, Line)> {
    let Some(now) = core.lines().filter(|n| !n.lines.is_empty()) else {
        return Vec::new();
    };
    let why_not = now.why_not.map(|why| entry!(Info, Stream, "; {}", why));
    let delay_ms = now.document.map_or(0, |d| d.chain.delay_ms);
    let (mut well, all) = (0, now.lines.len());
    let mut each = Vec::new();
    for l in &now.lines {
        let wrong = wrong_with_line(core, l);
        well += usize::from(wrong.is_empty());
        if each.len() == MOST {
            continue;
        }
        let (name, to) = (line::name(l.line.name()), &l.line.receiver.name);
        let how = match (wrong.is_empty(), l.send.is_some()) {
            (true, true) => "well".into(),
            (true, false) => "another computer sends it".into(),
            (false, _) => entry!(Info, Stream, "{}", line::joined(&wrong, "; ")),
        };
        let seen = l.receiver.words(to);
        let seen = seen.map(|w| entry!(Info, Stream, "; its receiver: {}", w));
        let line = entry!(
            Info,
            Stream,
            "{}Dante line {} for {}: {}{}",
            SUMMARY,
            name,
            line::name(to),
            how,
            seen
        );
        let level = match wrong.is_empty() {
            true => line::Level::Info,
            false => line::Level::Warn,
        };
        each.push((0, line.at(level)));
    }
    let head = entry!(
        Info,
        Stream,
        "{}Dante lines: {} of {} are well, {} ms{}",
        SUMMARY,
        well,
        all,
        delay_ms,
        why_not
    );
    each.insert(0, (0, head));
    each
}

/// Why a Dante line is not well: nothing of it is sent, a channel is silent or in doubt, or an
/// alert of its own stands. What holds for all of them is the engine's alert too.
fn wrong_with_line(core: &Core, l: &LineNow) -> Vec<Line> {
    let all = core.health().alerts().iter();
    let its = all.filter(|a| a.endpoint != 0 && Some(a.endpoint) == l.alerts_at);
    let alerts: Vec<Line> = its.map(|a| a.line("")).collect();
    let mut wrong: Vec<Line> = l.why.iter().cloned().collect();
    if wrong.is_empty() {
        for (n, (state, why)) in (1u16..).zip(&l.channels) {
            let is_well = matches!(state, SourceState::None | SourceState::Sent);
            let why = why.clone().or_else(|| {
                // (Of a line that is not sent here nothing is known.)
                (!is_well && *state != SourceState::Unknown).then(|| words(state))
            });
            wrong.extend(why.map(|why| entry!(Info, Stream, "channel {}: {}", n, why)));
        }
        let fine = l.send.map(|s| s.fine).filter(|f| *f != SendFine::Sending);
        wrong.extend(fine.filter(|_| wrong.is_empty()).map(words));
    }
    // An alert has the same reason, and says more.
    wrong.retain(|w| !alerts.iter().any(|a| a.contains(w.as_str())));
    wrong.extend(alerts);
    wrong
}

/// A state of this program's own, in words.
fn words(state: impl std::fmt::Debug) -> Line {
    let state = format!("{state:?}").to_lowercase();
    entry!(Info, Stream, "{}", Built(state))
}

/// What is not well with a subscription, though it may play.
fn wrong_with(s: &State) -> Vec<Line> {
    let f = &s.flags;
    let mut wrong: Vec<Line> = [
        (f.first_path_down, "first path down"),
        (f.second_path_down, "second path down"),
        (f.second_path_not_played, "second path not played"),
        (f.resyncing, "keeps resyncing"),
        (f.clock_holdover, "its clock is lost"),
        (f.name_conflict, "another source has its name"),
        (f.unit_replaced, "another unit"),
    ]
    .into_iter()
    .filter(|(is, _)| *is)
    .map(|(_, words)| words.into())
    .collect();
    if !s.not_sent.is_empty() {
        let channels = line::joined(&s.not_sent, ", ");
        wrong.push(entry!(Info, Stream, "channels not sent: {}", channels));
    }
    if s.fine != Fine::Receiving {
        wrong.insert(0, words(s.fine));
    }
    wrong
}

fn wrong_with_send(s: &SendState) -> Vec<Line> {
    let mut wrong = Vec::new();
    if s.fine != SendFine::Sending {
        wrong.push(words(s.fine));
    }
    if s.flags.packets_failing {
        wrong.push("packets fail to leave".into());
    }
    if s.flags.name_taken {
        wrong.push("another source has its name".into());
    }
    wrong
}

#[cfg(test)]
mod tests {
    use super::*;
    use anyway_route::core::health::AlertKind;
    use anyway_route::core::patch::RouteLine;
    use anyway_route::core::resolve::Flags;
    use anyway_route::core::store::{Mode, Store};

    #[test]
    fn a_stream_that_plays_and_is_not_wholly_well_says_what_is_wrong() {
        let well = State {
            fine: Fine::Receiving,
            flags: Flags::default(),
            last_heard_unix_ms: None,
            delay_ms: None,
            counters: [0; 4],
            taken: None,
            untold: false,
            again: false,
            renamed: None,
            announced_at: None,
            stranger: None,
            shared: None,
            replaced: None,
            elsewhere: None,
            not_sent: Vec::new(),
        };
        assert!(wrong_with(&well).is_empty());
        let flags = Flags {
            second_path_down: true,
            resyncing: true,
            channels_missing: true,
            ..Flags::default()
        };
        let half = State {
            flags,
            not_sent: vec![3, 4],
            ..well.clone()
        };
        let wrong = wrong_with(&half);
        let wrong = entry!(Info, Stream, "{}", line::joined(&wrong, "; "));
        assert_eq!(
            wrong,
            "second path down; keeps resyncing; channels not sent: 3, 4"
        );
        let missing = State {
            fine: Fine::Missing,
            ..well
        };
        assert_eq!(wrong_with(&missing), ["missing"]);
    }

    #[test]
    fn it_names_every_route_and_the_engines_own_alerts() {
        let file = std::env::temp_dir().join(format!("anyway-sum-{}.toml", std::process::id()));
        // Read-only: an alert of the engine's own.
        let store = Store::at(file).with_mode(Mode::ReadOnly);
        let outputs = (1..=64).map(|n| format!("Out {n}")).collect();
        let mut core = Core::open(store, None, "x", None, outputs, true, 0, 1_000);
        let routes: Vec<RouteLine> = (1..=32)
            .map(|n| RouteLine {
                output: n,
                to: Some((format!("Stream {n}"), 1)),
                expects: None,
            })
            .collect();
        core.take(0, 1_000, &routes, None).unwrap();
        core.tick(60_000, 60_000);
        let all = lines(&core);
        assert!(all
            .iter()
            .all(|(_, l)| l.is_of_work() && l.starts_with(SUMMARY)));
        for n in 1..=32 {
            let of = format!("subscription Stream {n}: ");
            assert!(
                all.iter().any(|(id, l)| *id != 0 && l.contains(&of)),
                "{all:?}"
            );
        }
        let own = |l: &Line| l.contains("alert: read-only: changes are kept in memory only");
        assert!(all.iter().any(|(id, l)| *id == 0 && own(l)), "{all:?}");
    }

    #[test]
    fn each_dante_line_is_named_with_how_it_stands() {
        use anyway_route::core::core::Identity;
        use anyway_route::core::dante::document::{Id, Receiver};
        use anyway_route::core::dante::line::LOOK_FIRST_MS;
        let d = std::env::temp_dir().join(format!("anyway-sum-dante-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        let store = Store::at(d.join("patch.toml"));
        let mut core = Core::open(store, None, "x", None, Vec::new(), true, 0, 1_000);
        let own = "192.0.2.7".parse().unwrap();
        let identity = Identity {
            aid: [7; 16],
            caps: 0,
        };
        core.carry_lines(0, 1_000, identity, own);
        let of_lines = |core: &Core| {
            let all = lines(core).into_iter().map(|(_, l)| l);
            let all = all.filter(|l| l.contains("Dante line") && !l.contains("alert: "));
            all.collect::<Vec<_>>()
        };
        assert!(of_lines(&core).is_empty(), "an engine without says nothing");
        let mut now = LOOK_FIRST_MS;
        for n in 1..=16u8 {
            let receiver = Receiver {
                device: Id([n; 16]),
                name: format!("Amp {n}"),
                model: String::new(),
                paired_unix_ms: 0,
            };
            core.add_line(now, now, receiver, 2).unwrap();
        }
        for _ in 0..10 {
            now += 1_000;
            core.tick(now, now);
        }
        let all = of_lines(&core);
        assert_eq!(all.len(), 17, "{all:#?}");
        assert_eq!(all[0], "the state now: Dante lines: 0 of 16 are well, 5 ms");
        for (n, l) in (1..).zip(&all[1..]) {
            let of = format!("{SUMMARY}Dante line Anyway Out {n} for Amp {n}: ");
            assert!(l.starts_with(&of) && l.len() > of.len() + 5, "{l}");
            assert_eq!((l.level, l.area), (line::Level::Warn, line::Area::Stream));
            assert!(l.is_of_work());
        }
        std::fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn it_is_due_after_the_start_each_hour_and_soon_after_an_alert() {
        let mut health = Health::new();
        let mut due = Due::new(0);
        assert!(!due.is_now(FIRST_MS - 1, &health));
        assert!(due.is_now(FIRST_MS, &health));
        assert!(!due.is_now(FIRST_MS + 1, &health));
        health.hold(AlertKind::PatchNotSaved, true, 1, "why".into());
        // Not again within ten minutes; then for the alert, once.
        assert!(!due.is_now(FIRST_MS + 2, &health));
        assert!(due.is_now(FIRST_MS + ALERT_MS, &health));
        assert!(!due.is_now(FIRST_MS + 2 * ALERT_MS, &health));
        assert!(due.is_now(FIRST_MS + ALERT_MS + HOUR_MS, &health));
    }
}

// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

//! Random networks once more, written by the reviewer of rules 20 to 22 on a model of their own:
//! every silence, cut and wrong unit is measured and put in a class, and nothing is excused but
//! by the assertions at the end. One computer may announce for all units.

use super::*;

#[derive(Clone, Debug)]
struct U {
    name: usize,
    group: usize,
    origin: u8,
    from: u8,
    session: u64,
    on: bool,
    twice: bool,
    from2: u8,
    period: u64,
    next: u64,
    deaf_until: u64,
    since: u64,
    dev: Option<String>,
}
#[derive(Default)]
pub struct Tally {
    max: BTreeMap<&'static str, (u64, u64, u64)>,
    log: BTreeMap<&'static str, String>,
    total: BTreeMap<&'static str, u64>,
    own_ms: u64,
    /// How often a session that had failed was joined at once for a new map.
    anew: u64,
}
impl Tally {
    fn add(&mut self, class: &'static str, ms: u64, seed: u64, at: u64, log: &[String]) {
        let m = self.max.entry(class).or_default();
        *self.total.entry(class).or_default() += 1;
        if ms > m.0 {
            let lines = std::env::var("RV_LOG").ok().and_then(|v| v.parse().ok());
            let lines = lines.unwrap_or(34);
            *m = (ms, seed, at);
            self.log.insert(
                class,
                log.iter()
                    .rev()
                    .take(lines)
                    .rev()
                    .cloned()
                    .collect::<Vec<_>>()
                    .join("\n"),
            );
        }
    }
}
fn info(u: &U) -> StreamInfo {
    from(NAMES[u.name], u.origin, u.session, GROUPS[u.group])
}
fn second(u: &U) -> Option<StreamInfo> {
    u.twice.then(|| StreamInfo {
        destination: SECONDS[u.group].parse().unwrap(),
        ..info(u)
    })
}

/// Whether what plays is confirmed as its own, or an alert says that it is not (rule 22). With
/// nothing known of its unit, its name announced there, or its description, is enough.
fn is_said(r: &Resolver, second_alone: bool) -> bool {
    let s = &r.subs[&1];
    let Some(j) = s
        .joined
        .as_ref()
        .filter(|_| s.state.fine == Fine::Receiving)
    else {
        return true;
    };
    let at = [Some(address(&j.stream)), j.second.as_ref().map(address)];
    let known =
        |p: usize| j.from[p].is_some() && at[p].is_some_and(|at| s.known_at(p, at) == j.from[p]);
    let unit = s.unit.clone().unwrap_or_default();
    let its = unit.from.is_none() || j.from[0].is_none() || unit.from == j.from[0];
    // Where what plays is sent: the second path's address while that plays alone.
    let here = at[1].filter(|_| j.from[0].is_none());
    let here = here.unwrap_or(address(&j.stream));
    let own = r
        .sources
        .iter()
        .any(|a| a.stream.name == s.name && is_at(a, here));
    let mut described = [&s.stored, &s.second].into_iter().flatten();
    let described = described.any(|d| Some(d.origin) == j.from[0]);
    // DNS-SD finds the very device it is known by where it sends.
    let device = j.from.iter().flatten().any(|a| s.device_at.contains(a));
    // An announcement of its name gives the second path's sender, while that plays alone.
    // (The session may still wait for the first path's sender, which is silent.)
    let second = j.from[1].filter(|_| j.from[0].is_none() || second_alone);
    let given = second.zip(at[1]).is_some_and(|(b, at)| {
        let its = |a: &Source| a.stream.name == s.name && is_at(a, at);
        r.sources
            .iter()
            .any(|a| its(a) && claims(a).any(|c| c == b))
    });
    // It is the very announcement that its unit is known by.
    let its_own = second.zip(at[1]).is_some_and(|(b, at)| {
        let its = |a: &Source| a.stream.name == s.name && is_at(a, at);
        let known = |a: &Source| unit.session == Some((a.stream.origin, a.stream.session_id));
        r.sources
            .iter()
            .any(|a| its(a) && known(a) && claims(a).any(|c| c == b))
    });
    device
        || (given && !unit.is_known())
        || (its_own && !unit.disputed)
        // Or it is the address the unit known sends from.
        || (second.is_some() && unit.from == second && !unit.disputed)
        || s.state.flags.unit_replaced
        || s.state.shared.is_some()
        || ((known(0) || known(1)) && its)
        || (!unit.is_known() && !unit.disputed && (own || described))
}

pub fn run(seed: u64, secs: u64, t: &mut Tally) {
    run_with(seed, secs, t, false);
}

/// `edits`: a person routes it to other outputs all the while, and at times it cannot be played on
/// those it has (the session fails), so that it is joined again at once with a new map (rule 11).
fn run_with(seed: u64, secs: u64, t: &mut Tally, edits: bool) {
    // Of its own, so that the network is the one it is without.
    let mut hand = edits.then(|| Rng(seed.wrapping_mul(0x9e37_79b9_7f4a_7c15) | 1));
    let mut fails = false;
    let mut rng = Rng(seed.wrapping_mul(0xd134_2543_de82_ef95) | 1);
    let proxy = rng.one_in(3); // one computer announces for all the units
    let mut n = 10u8;
    let mut fresh = || {
        n = if n >= 180 { 10 } else { n + 1 };
        n
    };
    let mut units: Vec<U> = (0..4 + rng.below(3) as usize)
        .map(|i| {
            let from = fresh();
            let away = proxy || rng.one_in(3);
            U {
                name: if i == 0 { 0 } else { rng.below(3) as usize },
                group: if i == 0 { 0 } else { rng.below(3) as usize },
                origin: if proxy {
                    200
                } else if away {
                    fresh()
                } else {
                    from
                },
                from,
                session: 50 + i as u64,
                on: i == 0 || rng.one_in(2),
                twice: rng.one_in(2),
                from2: if rng.one_in(2) { from } else { fresh() },
                period: [5_000, 30_000, 60_000][rng.below(3) as usize],
                next: rng.below(20_000),
                deaf_until: 0,
                since: 0,
                dev: rng.one_in(2).then(|| format!("d{i}")),
            }
        })
        .collect();
    let mut patch = sub(1, NAMES[0], None);
    patch.follow = Some(Follow::Name);
    if rng.one_in(2) {
        patch.redundant_set = 7;
        patch.paths.push(PathEntry {
            endpoint: 2,
            sdp: None,
        });
    }
    // In one network of four only a Dante output block uses it (rule 27): no output, no sound
    // device. By the seed itself, so that the networks of the other seeds stay what they were. (Not
    // where a person changes the outputs.)
    let line = seed % 4 == 1 && !edits;
    if line {
        patch.map.clear();
    }
    let (mut r, _) = Resolver::new(std::slice::from_ref(&patch), !line, 0);
    if line {
        r.set_for_lines(0, true);
    }
    let mut dir: BTreeMap<String, (StreamInfo, u64)> = BTreeMap::new();
    let mut log: Vec<String> = Vec::new();
    let (mut now, mut session) = (0u64, 1_000u64);
    let mut look = 0u64;
    // class -> since when
    let mut wrong: Option<(&'static str, u64)> = None;
    let mut silent: Option<u64> = None;
    let mut had: Option<(usize, u64)> = None;
    // When the engine heard what each announcement says now; who is played, since when with no
    // gap of 2 s, and when last.
    let mut heard_at: BTreeMap<String, u64> = BTreeMap::new();
    let mut began: Option<(usize, u64, u64)> = None;
    // The announcements that gave its own name to the address played while that unit played.
    let mut named: std::collections::BTreeSet<String> = Default::default();
    // For how many steps who plays was unconfirmed and that not said.
    let mut unsaid = 0;
    // Whether it has had the address of a unit of its own name, gone without a word, since then.
    let mut gone = false;
    let take = |acts: Vec<Action>, patch: &mut Subscription, log: &mut Vec<String>, now: u64| {
        for a in acts {
            match a {
                Action::Remember {
                    sdp,
                    identity,
                    last_ptp,
                    ..
                } => {
                    patch.paths[0].sdp = Some(sdp);
                    if identity.is_some() {
                        patch.identity = identity;
                    }
                    if let Some(l) = last_ptp {
                        patch.last_ptp = l;
                    }
                }
                Action::RememberSecond { sdp, .. } => patch.paths[1].sdp = Some(sdp),
                Action::Watch { .. } => {}
                Action::FollowName { .. } => patch.follow = Some(Follow::Name),
                Action::Join {
                    stream,
                    from,
                    listen,
                    ..
                } => log.push(format!(
                    "{now:>8} join {} {from:?} listen {listen}",
                    stream.destination
                )),
                Action::Say { line, .. } => log.push(format!("{now:>8} says {line}")),
                _ => {}
            }
        }
    };
    while now < secs * 1_000 {
        now += 100;
        if now < (secs - 420) * 1_000 && rng.one_in(120) {
            let i = rng.below(units.len() as u64) as usize;
            let host_new = fresh();
            let u = &mut units[i];
            match rng.below(12) {
                0 | 1 => {
                    u.on = false;
                    u.since = now;
                    log.push(format!("{now:>8} unit {i} power pulled"));
                }
                2 => {
                    if u.on {
                        u.on = false;
                        u.since = now;
                        let k = key(u.origin, u.session);
                        log.push(format!("{now:>8} unit {i} off, withdrawn"));
                        if dir.remove(&k).is_some() {
                            let a = r.lost(now, &k);
                            take(a, &mut patch, &mut log, now);
                        }
                    }
                }
                3..=5 => {
                    if !u.on && now - u.since > 3_000 {
                        u.on = true;
                        u.since = now;
                        u.next = now + [0, 500, 8_000, 40_000][rng.below(4) as usize];
                        if rng.one_in(2) {
                            session += 1;
                            u.session = session;
                        }
                        if rng.one_in(3) {
                            u.name = rng.below(3) as usize;
                            u.group = rng.below(3) as usize;
                            session += 1;
                            u.session = session;
                        }
                        if rng.one_in(3) {
                            let away = u.origin != u.from;
                            u.from = host_new;
                            if !away {
                                u.origin = u.from;
                            }
                        }
                        log.push(format!("{now:>8} unit {i} on {u:?}"));
                    }
                }
                6 => {
                    u.deaf_until = now + 20_000 + rng.below(400_000);
                    log.push(format!(
                        "{now:>8} unit {i} announcements lost until {}",
                        u.deaf_until
                    ));
                }
                7 => {
                    if u.on {
                        u.name = rng.below(3) as usize;
                        if rng.one_in(2) {
                            let k = key(u.origin, u.session);
                            if rng.one_in(2) && dir.remove(&k).is_some() {
                                let a = r.lost(now, &k);
                                take(a, &mut patch, &mut log, now);
                            }
                            session += 1;
                            u.session = session;
                        }
                        u.next = now;
                        log.push(format!("{now:>8} unit {i} renamed in place {u:?}"));
                    }
                }
                8 => {
                    if u.origin != u.from && u.on {
                        u.from = host_new;
                        log.push(format!("{now:>8} unit {i} new sending address {}", u.from));
                    }
                }
                9 => {
                    log.push(format!("{now:>8} ENGINE again {:?}", patch.identity));
                    dir.clear();
                    // It knows no more than the patch says.
                    named.clear();
                    let (q, a) = Resolver::new(std::slice::from_ref(&patch), !line, now);
                    r = q;
                    take(a, &mut patch, &mut log, now);
                    if line {
                        let a = r.set_for_lines(now, true);
                        take(a, &mut patch, &mut log, now);
                    }
                    had = None;
                    for u in &mut units {
                        u.next = now + rng.below(u.period);
                    }
                }
                _ => {}
            }
        }
        for u in units.iter_mut() {
            if !u.on || now < u.next {
                continue;
            }
            u.next = now + u.period;
            if now < u.deaf_until {
                continue;
            }
            let (k, s) = (key(u.origin, u.session), info(u));
            match dir.get_mut(&k) {
                Some((h, l)) if *h == s => *l = now,
                _ => {
                    dir.insert(k.clone(), (s.clone(), now));
                    heard_at.insert(k.clone(), now);
                    log.push(format!(
                        "{now:>8} heard {} at {} origin {} session {}",
                        s.name, s.destination, u.origin, u.session
                    ));
                    let a = r.found(
                        now,
                        Sighting {
                            keywords: None,
                            stream: s,
                            key: k,
                            heard_from: Some(host(u.origin)),
                            second: second(u),
                            addresses: Vec::new(),
                        },
                    );
                    take(a, &mut patch, &mut log, now);
                }
            }
        }
        let old: Vec<String> = dir
            .iter()
            .filter(|(_, (_, l))| now - l > 300_000)
            .map(|(k, _)| k.clone())
            .collect();
        for k in old {
            dir.remove(&k);
            log.push(format!("{now:>8} timed out {k}"));
            let a = r.lost(now, &k);
            take(a, &mut patch, &mut log, now);
        }
        if now % 1_000 == 0 {
            r.set_devices(
                units
                    .iter()
                    .filter(|u| u.on && u.dev.is_some())
                    .map(|u| (host(u.from), u.dev.iter().cloned().collect()))
                    .collect(),
            );
        }
        // The air, and what the session takes of it.
        let (at, from, listening, last, watch) = match r.subs[&1].joined.as_ref() {
            Some(j) => (
                [Some(address(&j.stream)), j.second.as_ref().map(address)],
                j.from,
                j.listening,
                j.last_packet_ms,
                r.subs[&1].doubt.is_some(),
            ),
            None => ([None, None], [None; 2], false, None, false),
        };
        let air = [0, 1].map(|p| {
            units
                .iter()
                .enumerate()
                .filter_map(|(i, u)| {
                    let (to, a) = if p == 0 {
                        (Some(address(&info(u))), u.from)
                    } else {
                        (second(u).as_ref().map(address), u.from2)
                    };
                    (u.on && to.is_some() && to == at[p]).then_some((i, host(a)))
                })
                .collect::<Vec<_>>()
        });
        let mut got = [0, 1].map(|p| {
            air[p]
                .iter()
                .find(|(_, a)| !listening && from[p] == Some(*a))
                .map(|(i, _)| *i)
        });
        let mut disagrees = None;
        if let [Some(a), Some(b)] = got {
            if a != b {
                let back = usize::from(!matches!(had, Some((h, _)) if h == b));
                got[back] = None;
                disagrees = Some(back);
            }
        }
        let plays = got[0].or(got[1]);
        if let Some(hand) = &mut hand {
            if hand.one_in(200) {
                fails = !fails;
                log.push(format!("{now:>8} the outputs fail: {fails}"));
            }
            if hand.one_in(60) {
                // Another than it had.
                let had = patch.map[0].output;
                patch.map[0].output = 1 + (had + hand.below(63) as u16) % 64;
                log.push(format!("{now:>8} routed to {}", patch.map[0].output));
                let was = r.subs[&1].joined.as_ref();
                let failed = was.is_some_and(|j| j.retry_at_ms.is_some());
                let a = r.upsert(now, &patch);
                if failed {
                    // At once: joined, or left when its address is known to be another's by now.
                    // Of whom is judged below, as at every join.
                    let moves =
                        |a: &Action| matches!(a, Action::Join { .. } | Action::Leave { .. });
                    assert!(a.iter().any(moves), "seed {seed} at {now}: {a:?}");
                    t.anew += 1;
                }
                take(a, &mut patch, &mut log, now);
            }
        }
        let plays = plays.filter(|_| !fails);
        if at[0].is_some() && fails {
            let mut rep = playing();
            (rep.playing, rep.packet_age_ms) = (false, None);
            rep.failed = Some("output 7 is not on this device, which has 2".into());
            let a = r.report(now, 1, rep);
            take(a, &mut patch, &mut log, now);
        } else if at[0].is_some() {
            let mut rep = playing();
            rep.playing = plays.is_some();
            rep.packet_age_ms = if plays.is_some() {
                Some(0)
            } else {
                last.map(|t| now - t)
            };
            if at[1].is_some() {
                rep.second_path = SecondPath::Played {
                    paths: [0, 1].map(|p| {
                        if got[p].is_some() {
                            PathState::Active
                        } else if disagrees == Some(p) {
                            PathState::Disagrees
                        } else {
                            PathState::Silent
                        }
                    }),
                };
            }
            if listening
                || watch
                || (plays.is_none() && last.is_none_or(|t| now - t >= 1_000))
                || (at[1].is_some() && (got[0].is_none() || got[1].is_none()) && now % 1_000 == 0)
            {
                look += 1;
                rep.look = Look {
                    number: look,
                    paths: [0, 1].map(|p| {
                        air[p]
                            .iter()
                            .map(|(i, a)| sends(*a, *i as u32, now))
                            .collect()
                    }),
                };
            }
            rep.beside = r.beside(1).map(|at| Window {
                number: now,
                heard: (units.iter().enumerate())
                    .filter(|(_, u)| u.on && address(&info(u)) == at)
                    .map(|(i, u)| sends(host(u.from), i as u32, now))
                    .collect(),
            });
            let a = r.report(now, 1, rep);
            take(a, &mut patch, &mut log, now);
        }
        let a = r.tick(now);
        take(a, &mut patch, &mut log, now);

        if let Some(i) = plays {
            let start = began.filter(|(p, _, last)| *p == i && now - last <= 2_000);
            gone &= start.is_some();
            if start.is_none() {
                named.clear();
            }
            let own = dir
                .iter()
                .filter(|(_, (s, _))| s.name == NAMES[0] && Some(address(s)) == at[0]);
            named.extend(own.map(|(k, _)| k.clone()));
            began = Some((i, start.map_or(now, |(_, t, _)| t), now));
        }

        // At every moment: who plays and is not confirmed as its own has an alert.
        unsaid = if plays.is_some() && !is_said(&r, got[0].is_none()) {
            unsaid + 1
        } else {
            0
        };
        if unsaid > 1 {
            t.add("UNSAID: not confirmed, no alert", 100, seed, now, &log);
        }

        // What is wrong.
        let class = plays.filter(|i| units[*i].name != 0).map(|i| {
            let u = &units[i];
            let k = key(u.origin, u.session);
            // Its name came later than the engine waits for it: by then what played was its own as
            // far as anything said.
            let start = began.filter(|(p, ..)| *p == i).map_or(now, |(_, t, _)| t);
            let late = heard_at.get(&k).is_some_and(|t| *t >= start + NEWCOMER_MS);
            // But one renamed in place was its own as its announcer said: the same session, or
            // the same announcer that announces its own name there no more.
            let origin = format!("sap {} ", host(u.origin));
            let still = dir.iter().any(|(k, (s, _))| {
                k.starts_with(&origin) && s.name == NAMES[0] && Some(address(s)) == at[0]
            });
            let renamed =
                named.contains(&k) || (!still && named.iter().any(|k| k.starts_with(&origin)));
            let late = late && !renamed;
            let sent = if got[0].is_some() { u.from } else { u.from2 };
            let mut held = dir.values();
            gone |=
                sent != u.origin && held.any(|(s, _)| s.name == NAMES[0] && s.origin == host(sent));
            match dir.get(&k) {
                Some(_) if gone => "wrong, at the address that its own announcement gives",
                Some((s, _)) if late && s.name == NAMES[u.name] => {
                    "wrong, its own name heard later than the engine waits"
                }
                Some((s, _)) if s.name == NAMES[u.name] && s.destination == info(u).destination => {
                    let shared = r.subs[&1].state.shared.is_some();
                    match (u.from == u.origin && got[0].is_some(), shared) {
                        (true, _) => "WRONG announced, by the very sender",
                        (false, false) => "WRONG announced, sender not given, NO alert",
                        (false, true) => "WRONG announced, sender not given, alert 29",
                    }
                }
                _ => "wrong, not announced (or under the old name)",
            }
        });
        match (wrong, class) {
            (Some((c, s)), k) if k != Some(c) => {
                t.add(c, now - s, seed, s, &log);
                wrong = k.map(|k| (k, now));
            }
            (None, Some(k)) => wrong = Some((k, now)),
            _ => {}
        }
        if plays.is_some_and(|i| units[i].name == 0) {
            t.own_ms += 100;
        }
        // The right one there, announced, and nobody else in any way at its group.
        let right: Vec<usize> = (0..units.len())
            .filter(|i| {
                let u = &units[*i];
                u.on && u.name == 0
                    && dir
                        .get(&key(u.origin, u.session))
                        .is_some_and(|(s, _)| *s == info(u))
            })
            .collect();
        let clear = right.len() == 1 && {
            let g = info(&units[right[0]]);
            let others = units
                .iter()
                .enumerate()
                .any(|(i, u)| i != right[0] && u.on && u.group == units[right[0]].group);
            !others
                && dir
                    .values()
                    .all(|(s, _)| (s.name == NAMES[0]) == (s.destination == g.destination))
        };
        if clear && plays != Some(right[0]) {
            silent.get_or_insert(now);
        } else if let Some(s) = silent.take() {
            let c = if units.iter().any(|u| u.origin != u.from) {
                "silent though alone and announced (some sender away)"
            } else {
                "silent though alone and announced"
            };
            t.add(c, now - s, seed, s, &log);
        }
        // Its own cut while it sent on.
        if let Some((h, _)) = had {
            let u = &units[h];
            if u.name == 0
                && plays != Some(h)
                && u.on
                && u.since + 200 < now
                && Some(address(&info(u))) == at[0].or(Some(address(&info(u))))
            {
                let sess = dir
                    .get(&key(u.origin, u.session))
                    .map(|(s, _)| s.name.clone());
                let given = u.from == u.origin;
                let other = dir
                    .values()
                    .any(|(s, _)| s.name != NAMES[0] && s.destination == info(u).destination);
                let c = match (sess.as_deref(), given, other) {
                    (Some("Pulpit"), true, false) => "CUT announced given, no other name there",
                    (Some("Pulpit"), true, true) => "CUT announced given, other name there",
                    (Some("Pulpit"), false, false) => "CUT announced away, no other name there",
                    (Some("Pulpit"), false, true) => "CUT announced away, other name there",
                    (_, _, true) => "CUT not announced, other name there",
                    (_, _, false) => "CUT not announced, no other name",
                };
                t.add(c, 1, seed, now, &log);
            }
        }
        had = plays.map(|i| (i, now));
    }
    if let Some((c, s)) = wrong {
        t.add(c, now - s, seed, s, &log);
    }
    if let Some(s) = silent {
        t.add("silent at the end", now - s, seed, s, &log);
    }
}

/// What must not be: the classes of `run` that no network may show.
fn never(t: &Tally) {
    let never = [
        "WRONG announced, by the very sender",
        "WRONG announced, sender not given, NO alert",
        "WRONG announced, sender not given, alert 29",
        "UNSAID: not confirmed, no alert",
    ];
    for c in never {
        let log = t.log.get(c).cloned().unwrap_or_default();
        assert!(!t.total.contains_key(c), "{c}:\n{log}");
    }
}

/// Networks in which a spare played with alert 24 gone once DNS-SD found the unit it stands in for
/// somewhere else, and three in which only the second path played, told by its own announcement; in
/// the last its name is announced there, from another address of its own, and nothing is known of
/// its unit.
#[test]
fn a_spare_is_still_said_when_the_unit_it_replaced_turns_up() {
    let mut t = Tally::default();
    for seed in [443, 5255, 8562, 10_267, 3_622, 12_294, 360_009_273] {
        run(seed, 1_800, &mut t);
    }
    never(&t);
}

/// The same networks, routed elsewhere all the while, also as the outputs fail: whoever it may play
/// is as before, and a new map is tried at once. RV_FROM and RV_SEEDS as below.
#[test]
fn a_new_map_never_brings_another_unit() {
    let of = |n: &str, d| {
        let given = std::env::var(n).ok().and_then(|v| v.parse().ok());
        given.unwrap_or(d)
    };
    let mut t = Tally::default();
    let first = of("RV_FROM", 1);
    for seed in first..first + of("RV_SEEDS", 40) {
        run_with(seed, 1_800, &mut t, true);
    }
    println!(
        "{} joined at once; its own played for {} s",
        t.anew,
        t.own_ms / 1_000
    );
    assert!(t.anew > 0 && t.own_ms > 0);
    never(&t);
}

#[test]
fn audio_announced_as_another_names_in_time_is_never_played() {
    // By hand: RV_FROM=1 RV_SEEDS=1500 cargo test --release -p anyway-route-core networks -- --nocapture
    let of = |n: &str, d| {
        let given = std::env::var(n).ok().and_then(|v| v.parse().ok());
        given.unwrap_or(d)
    };
    let mut t = Tally::default();
    let first = of("RV_FROM", 1);
    for seed in first..first + of("RV_SEEDS", 60) {
        run(seed, 1_800, &mut t);
    }
    println!("its own played for {} h", t.own_ms / 3_600_000);
    for (c, m) in &t.max {
        println!(
            "{c}: {} times, longest {} ms (seed {}, at {})",
            t.total[c], m.0, m.1, m.2
        );
    }
    for (c, l) in &t.log {
        println!("\n#### {c}\n{l}");
    }
    assert!(t.own_ms > 0);
    never(&t);
}

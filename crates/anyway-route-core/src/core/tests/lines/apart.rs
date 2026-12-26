// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

//! A person's own subscriptions and the lines share an engine and nothing else. Three engines are
//! on one random network: one with a person's edits and lines, one with the same edits and no line,
//! one with the same lines and no edit. At every moment the first plays for the person what the
//! second does, and sends on its lines what the third does.

use super::*;

/// What happens to the network, the same for each engine.
#[derive(Clone, Copy, Debug)]
enum Event {
    Off {
        unit: usize,
        said: bool,
    },
    On {
        unit: usize,
        session: Option<u64>,
    },
    Rename {
        unit: usize,
        name: usize,
        session: u64,
    },
    Move {
        unit: usize,
        at: u8,
        session: u64,
    },
    Come {
        name: usize,
        at: u8,
        group: u8,
        session: u64,
    },
    Leader {
        theirs: bool,
    },
    Clock {
        unit: usize,
        ours: bool,
    },
}

fn happen(r: &mut Rig, e: Event) {
    match e {
        Event::Off { unit, said } => {
            let key = r.units[unit].key();
            r.units[unit].on = false;
            if said {
                r.withdraw(&key);
            }
        }
        Event::On { unit, session } => {
            let u = &mut r.units[unit];
            u.on = true;
            u.session = session.unwrap_or(u.session);
            r.announce(unit);
        }
        Event::Rename {
            unit,
            name,
            session,
        } => {
            r.units[unit].name = NAMES[name].into();
            r.units[unit].session = session;
            r.announce(unit);
        }
        Event::Move { unit, at, session } => {
            let u = &mut r.units[unit];
            (u.host, u.group, u.session) = (at, at, session);
            r.announce(unit);
        }
        Event::Come {
            name,
            at,
            group,
            session,
        } => {
            r.come(Unit {
                group,
                session,
                ..Unit::new(NAMES[name], at)
            });
        }
        Event::Leader { theirs } => r.c.set_clock(ClockState {
            locked: true,
            leader: Some(format!(
                "02-00-00-FF-FE-00-00-0{}",
                1 + 8 * u8::from(theirs)
            )),
            ..ClockState::default()
        }),
        Event::Clock { unit, ours } => {
            r.units[unit].clock = match ours {
                true => Clock::Ours,
                false => Clock::OtherLeader,
            };
            r.announce(unit);
        }
    }
    r.take();
}

/// The person's sessions, and what is shown of them; then the lines'.
type Side = (Vec<String>, Vec<String>);

fn sides(r: &Rig) -> Side {
    let ids: BTreeSet<u32> = r.c.patch().subscriptions.iter().map(|s| s.id).collect();
    let session = |(id, s): (&u32, &Session)| {
        format!("{id}: {:?} {:?} {} {}", s.at, s.from, s.listening, s.by_ptp)
    };
    let of = |mine: bool| {
        let all = r.sessions.iter();
        let all = all.filter(|(id, _)| ids.contains(id) == mine);
        all.map(session).collect::<Vec<_>>()
    };
    let (mut person, mut lines) = (of(true), of(false));
    // Not the words: whether a name is played here already is in some of them.
    let state = |id: &u32| {
        let of = r.c.state(*id).map(|s| (s.fine, s.flags));
        format!("{id}: {of:?}")
    };
    person.extend(ids.iter().map(state));
    let told = r.routes.iter().map(|(id, r)| format!("{id}: {r:?}"));
    lines.extend(told);
    let now = r.c.lines().unwrap();
    for l in &now.lines {
        let states: Vec<SourceState> = l.channels.iter().map(|c| c.0).collect();
        lines.push(format!("{states:?}"));
    }
    (person, lines)
}

/// Both engines at once: `f` on each.
fn on(rigs: [&mut Rig; 2], mut f: impl FnMut(&mut Rig)) {
    for r in rigs {
        f(r);
        r.take();
    }
}

fn network(seed: u64) -> Result<(), String> {
    let mut random = numbers(seed * 31 + 5);
    let mut below = move |n: u64| random() % n;
    let made = |tag: &str| {
        let units: Vec<Unit> = (0..3).map(|k| Unit::new(NAMES[k], k as u8 + 1)).collect();
        let mut r = Rig::new(&format!("apart-{tag}-{seed}"), &units);
        r.device = true;
        r.restart();
        r.run(LOOK_FIRST_MS);
        r
    };
    let (mut all, mut person, mut lines) = (made("all"), made("person"), made("lines"));
    // The uids are made at random by the engine: each line by its place.
    let mut uids: Vec<[Id; 2]> = Vec::new();
    for n in 1..=2 {
        uids.push([all.add(n), lines.add(n)]);
    }
    let mut log: Vec<String> = Vec::new();
    let (mut fresh, mut session, mut theirs) = (20u8, 1_000u64, false);
    for _ in 0..9_000 {
        if below(80) == 0 {
            (session, fresh) = (session + 1, fresh % 180 + 20);
            let unit = below(all.units.len() as u64) as usize;
            let name = below(3) as usize;
            let out = 1 + below(4) as u16;
            let channel = 1 + below(2) as u16;
            let which = below(4);
            let ids = all.c.patch().subscriptions.iter().map(|s| s.id);
            let ids: Vec<u32> = ids.collect();
            let id = ids.get(below(3) as usize).copied();
            let next = all.c.patch().next_id();
            let event = match below(16) {
                0 | 1 => Some(Event::Off {
                    unit,
                    said: below(2) == 0,
                }),
                2..=4 => Some(Event::On {
                    unit,
                    session: (below(2) == 0).then_some(session),
                }),
                5 => Some(Event::Rename {
                    unit,
                    name,
                    session,
                }),
                6 => Some(Event::Move {
                    unit,
                    at: fresh,
                    session,
                }),
                7 if all.units.len() < 6 => Some(Event::Come {
                    name,
                    at: fresh,
                    group: match below(3) {
                        0 => all.units[unit].group,
                        _ => fresh,
                    },
                    session,
                }),
                8 => {
                    theirs = !theirs;
                    Some(Event::Leader { theirs })
                }
                9 => Some(Event::Clock {
                    unit,
                    ours: below(3) != 0,
                }),
                // The person's own.
                10..=12 => {
                    let now = all.now;
                    on([&mut all, &mut person], |r| match (id, which) {
                        (None, _) => {
                            let mut own = sub(next, NAMES[name], &[(out, channel)], None);
                            own.follow = Some(Follow::Name);
                            r.c.add(now, now, own).unwrap();
                        }
                        (Some(id), 0) => r.c.remove(now, now, id).unwrap(),
                        (Some(id), 1) => {
                            let on = r.c.patch().get(id).unwrap().enabled;
                            r.c.set_enabled(now, now, id, !on).unwrap();
                        }
                        (Some(id), 2) => {
                            let sdp = r.units[unit].stream().to_sdp();
                            let its = (r.units[unit].name == NAMES[name]).then_some(sdp);
                            let name = NAMES[name].to_string();
                            r.c.set_source(now, now, id, name, its).unwrap();
                        }
                        (Some(id), _) => {
                            let map = vec![MapEntry {
                                output: out,
                                channel,
                            }];
                            r.c.set_map(now, now, id, map).unwrap();
                        }
                    });
                    log.push(format!("{now} person: {id:?} {which} {}", NAMES[name]));
                    None
                }
                // The lines'.
                _ => {
                    let line = below(2) as usize;
                    let to = (which != 0).then_some((NAMES[name], out));
                    all.route(uids[line][0], channel, to);
                    lines.route(uids[line][1], channel, to);
                    log.push(format!("{} line {line}.{channel}: {to:?}", all.now));
                    None
                }
            };
            if let Some(e) = event {
                log.push(format!("{} {e:?}", all.now));
                for r in [&mut all, &mut person, &mut lines] {
                    happen(r, e);
                }
            }
        }
        for r in [&mut all, &mut person, &mut lines] {
            r.step();
        }
        let (both, own, sent) = (sides(&all), sides(&person), sides(&lines));
        let odd = match (both.0 == own.0, both.1 == sent.1) {
            (true, true) => continue,
            (false, _) => format!("the person's: {:#?}\nwithout lines: {:#?}", both.0, own.0),
            _ => format!("the lines': {:#?}\nwithout edits: {:#?}", both.1, sent.1),
        };
        let last: Vec<&String> = log.iter().rev().take(20).collect();
        return Err(format!("seed {seed} at {}: {odd}\n{last:#?}", all.now));
    }
    Ok(())
}

#[test]
fn a_persons_subscriptions_and_the_lines_change_nothing_of_each_other() {
    // By hand: APART_FROM=1 APART=1000 cargo test --release -p anyway-route-core nothing_of_each_other
    let of = |n: &str, d| {
        let given = std::env::var(n).ok().and_then(|v| v.parse().ok());
        given.unwrap_or(d)
    };
    let first = of("APART_FROM", 1u64);
    let all = first..first + of("APART", 8);
    let wrong: Vec<String> = all.filter_map(|seed| network(seed).err()).collect();
    assert!(
        wrong.is_empty(),
        "{} networks, first:\n{}",
        wrong.len(),
        wrong[0]
    );
}

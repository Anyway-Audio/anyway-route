// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

use super::*;

const MIN: u64 = 60_000;
/// 2027-01-01, the site's day at the beginning of each test.
const TODAY: u32 = 20_819;
const UNIX: u64 = TODAY as u64 * 86_400;

struct Dir(PathBuf);
impl Dir {
    fn new(name: &str) -> Dir {
        let at = format!("anyway-versions-{}-{name}", std::process::id());
        let dir = Dir(std::env::temp_dir().join(at));
        let _ = std::fs::remove_dir_all(&dir.0);
        std::fs::create_dir_all(&dir.0).unwrap();
        dir
    }
}
impl Drop for Dir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn engine(asks: Asks) -> Versions {
    Versions::start(asks, None, false, String::new(), 0, UNIX)
}

/// A network of engines, each hearing all others, for `minutes`; who asked when.
fn run(
    engines: &mut [(u8, Versions)],
    from: u64,
    minutes: u64,
    reaches: impl Fn(u8) -> bool,
) -> Vec<(u8, u64)> {
    let mut asked = Vec::new();
    for m in from..from + minutes {
        let (now, unix) = (m * MIN, UNIX + m * 60);
        let words: Vec<_> = engines
            .iter()
            .map(|(id, v)| ([*id; 16], v.word()))
            .collect();
        for (id, v) in engines.iter_mut() {
            let others: Vec<_> = words.iter().filter(|w| w.0 != [*id; 16]).cloned().collect();
            v.hear([*id; 16], &others, now, unix);
            if v.due(now, unix) {
                asked.push((*id, m));
                if reaches(*id) {
                    let answer = Newest {
                        version: "0.1.0-beta.11".into(),
                        day: (unix / 86_400) as u32,
                        by: [*id; 16],
                    };
                    v.answered(answer, now, unix);
                }
            }
        }
    }
    asked
}

#[test]
fn one_engine_of_five_asks_once_a_day_and_all_know() {
    let mut all: Vec<_> = (1..=5).rev().map(|id| (id, engine(Asks::Yes))).collect();
    let asked = run(&mut all, 0, 3 * 24 * 60 + 60, |_| true);
    assert_eq!(asked, [(1, 10), (1, 1450), (1, 2890), (1, 4330)]);
    for (_, v) in &all {
        assert_eq!(v.newest().unwrap().by, [1; 16]);
        assert_eq!(v.newest().unwrap().day, TODAY + 3);
    }
}

#[test]
fn where_the_first_gets_no_answer_the_second_asks_ten_minutes_later() {
    let mut all: Vec<_> = (1..=3).map(|id| (id, engine(Asks::Yes))).collect();
    let asked = run(&mut all, 0, 24 * 60 + 60, |id| id != 1);
    assert_eq!(asked, [(1, 10), (2, 20), (1, 1461), (2, 1470)]);
    assert_eq!(all[0].1.newest().unwrap().by, [2; 16]);
    // Nobody reaches it: each tries once a day, no more.
    let mut all: Vec<_> = (1..=3).map(|id| (id, engine(Asks::Yes))).collect();
    let asked = run(&mut all, 0, 24 * 60, |_| false);
    assert_eq!(asked, [(1, 10), (2, 20), (3, 30)]);
    // One that never asks is not waited for.
    let mut all = vec![(1, engine(Asks::SetOnComputer)), (2, engine(Asks::Yes))];
    assert_eq!(run(&mut all, 0, 60, |_| true), [(2, 10)]);
    assert!(all[0].1.newest().is_some());
}

#[test]
fn only_an_engine_that_may_asks_and_none_while_it_is_off() {
    for asks in [Asks::SetOnComputer, Asks::NoCurl, Asks::NoRelease] {
        assert_eq!(run(&mut [(1, engine(asks))], 0, 3 * 1440, |_| true), []);
    }
    let mut all = vec![(1, engine(Asks::Yes)), (2, engine(Asks::Yes))];
    assert!(all[1].1.set(false));
    assert_eq!(run(&mut all, 0, 2 * 1440, |_| true), []);
    assert!(!all[0].1.switch().on, "the other was told");
}

#[test]
fn the_later_change_of_the_switch_holds_and_off_of_two_alike() {
    let word = |on, changes| Word {
        switch: Switch { on, changes },
        ..Word::default()
    };
    let mut v = engine(Asks::Yes);
    let mut hears = |w| {
        v.hear([9; 16], &[([1; 16], w)], 0, UNIX);
        v.switch().on
    };
    assert!(
        !hears(word(false, 0)),
        "two that differ at the same number: off"
    );
    assert!(!hears(word(true, 0)));
    assert!(hears(word(true, 5)));
    assert!(hears(word(false, 4)));
    v.set(false);
    assert_eq!(v.switch().changes, 6);
    v.set(false);
    assert_eq!(v.switch().changes, 6, "no change, no number");
}

#[test]
fn a_restart_of_the_program_does_not_ask_again_within_the_day() {
    let dir = Dir::new("restart");
    let start =
        |now, unix| Versions::start(Asks::Yes, Some(&dir.0), false, String::new(), now, unix);
    let mut v = start(0, UNIX);
    assert!(!v.due(FIRST_MS - 1, UNIX + 599));
    assert!(v.due(FIRST_MS, UNIX + 600));
    assert!(!v.due(FIRST_MS, UNIX + 600), "said once");
    v.set(false);
    v.set(true);
    // No answer came. Five hours later the program is started again.
    let mut v = start(0, UNIX + 5 * 3600);
    assert_eq!(
        v.switch(),
        Switch {
            on: true,
            changes: 2
        }
    );
    let left = 19 * 3_600_000 + 600_000;
    assert!(!v.due(left - 1000, UNIX));
    assert!(v.due(left, UNIX + 86_400 + 600));
    v.answered(
        Newest {
            version: "0.1.0".into(),
            day: TODAY,
            by: [7; 16],
        },
        left,
        UNIX + 86_400 + 600,
    );
    // A clock that stands before the last question: a whole day, not for ever.
    let mut v = start(0, 1_000);
    assert_eq!(v.newest().unwrap().version, "0.1.0");
    assert!(!v.due(DAY_MS - 1, 2_000));
    assert!(v.due(DAY_MS, 2_000));
    // A damaged file is none.
    std::fs::write(dir.0.join(VERSIONS_FILE), "format = 1\nlook = false\n").unwrap();
    assert!(start(0, UNIX).switch().on);
}

#[test]
fn a_false_day_keeps_nobody_from_asking_for_good() {
    let mut v = engine(Asks::Yes);
    let lie = Word {
        newest: Some(Newest {
            version: "9.9.9".into(),
            day: u32::MAX,
            by: [1; 16],
        }),
        ..Word::default()
    };
    let others = [([1; 16], lie)];
    v.hear([2; 16], &others, 0, UNIX);
    assert!(!v.due(FIRST_MS, UNIX));
    v.hear([2; 16], &others, DAY_MS, UNIX);
    assert!(v.due(DAY_MS, UNIX));
    let truth = Newest {
        version: "0.1.0".into(),
        day: TODAY,
        by: [2; 16],
    };
    v.answered(truth.clone(), DAY_MS, UNIX);
    v.hear([2; 16], &others, DAY_MS + MIN, UNIX);
    assert_eq!(v.newest(), Some(&truth));
}

#[test]
fn the_word_is_read_as_it_is_written_and_nothing_else_is() {
    let word = Word {
        switch: Switch {
            on: false,
            changes: 3,
        },
        asks: true,
        newest: Some(Newest {
            version: "0.1.0-beta.6".into(),
            day: TODAY,
            by: [0xab; 16],
        }),
    };
    let said = word.strings();
    assert_eq!(said[0], "look=0,3,1");
    let of = |i: usize| said[i].split_once('=').unwrap().1;
    assert_eq!(Word::read(of(0), Some(of(1))), Some(word.clone()));
    let without = Word {
        newest: None,
        ..word
    };
    for bad in [
        "",
        "x,1,00",
        "0.1,20819,ab",
        "<b>,20819,abababababababababababababababab",
    ] {
        assert_eq!(Word::read(of(0), Some(bad)), Some(without.clone()), "{bad}");
    }
    for bad in ["", "1", "1,2", "2,1,1", "1,-1,1", "1,4000000000,1"] {
        assert_eq!(Word::read(bad, None), None, "{bad}");
    }
}

#[test]
fn a_controller_reads_the_facts_and_a_pinned_engine_changes_nothing() {
    let mut v = Versions::start(Asks::NoCurl, None, true, "apt".into(), 0, UNIX);
    assert!(!v.set(false));
    assert_eq!(v.facts(|_| None), "look=on\nasks=curl\nupdate=apt");
    v.answered(
        Newest {
            version: "0.1.0".into(),
            day: TODAY,
            by: [1; 16],
        },
        0,
        UNIX,
    );
    let said = v.facts(|id| (id == &[1; 16]).then(|| "Studio\nA".into()));
    assert_eq!(
        said,
        "look=on\nasks=curl\nnewest=0.1.0\nday=20819\nby=Studio A\nupdate=apt"
    );
}

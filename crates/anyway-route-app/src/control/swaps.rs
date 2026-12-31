// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

//! Devices that take each other's addresses, go, come back, and gain or lose a device ID: no act
//! reaches another device than the one the person saw, and one device is one entry.

use super::tests::{connects, task, told};
use super::*;
use crate::known::{Known, Who};

fn ids(control: &Control) -> Vec<(String, String, bool)> {
    let row = |d: Device| (d.id.clone(), d.shown_name(), d.reachable);
    control.snapshot().into_iter().map(row).collect()
}

fn row(id: &str, name: &str, up: bool) -> (String, String, bool) {
    (id.into(), name.into(), up)
}

const A: &str = "192.0.2.41:65000";
const B: &str = "192.0.2.42:65000";
const NET: &str = "192.0.2.77";

fn keyed(place: &str, n: u8) -> String {
    format!("{place}#{}", Who::hex(&[n; 16]))
}

/// The phone's core over what is in `dir`.
fn phone(rt: &tokio::runtime::Runtime, dir: &std::path::Path) -> Control {
    let net: std::net::IpAddr = NET.parse().unwrap();
    let reach: ReachNow = Arc::new(move || Reach {
        own: vec![(net, 24)],
        ..Reach::default()
    });
    let known = Known::load(dir.join(crate::known::FILE));
    Control::remembering(rt.handle().clone(), Arc::new(|| {}), known, reach)
}

struct Bench {
    rt: tokio::runtime::Runtime,
    dir: std::path::PathBuf,
}

impl Bench {
    fn new(tag: &str) -> Bench {
        let dir = std::env::temp_dir().join(format!("anyway-swaps-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let rt = tokio::runtime::Runtime::new().unwrap();
        Bench { rt, dir }
    }
}

impl Drop for Bench {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

/// Nobody answers at `place` any more.
fn silent(control: &Control, place: &str) {
    let mut inner = lock(&control.inner);
    if let Some(id) = inner.carried(place) {
        inner.off(&id);
        inner.meets(&id);
    }
}

fn hours_pass(control: &Control) {
    let mut inner = lock(&control.inner);
    let past = LEAVE_AFTER + Duration::from_secs(1);
    for at in inner.left.values_mut() {
        *at = at.checked_sub(past).unwrap();
    }
    inner.leave(Instant::now());
}

/// The owner's case: Lobby answers where Monitors was. Both are there; each by its own name.
#[test]
fn another_at_a_known_ones_address_has_a_row_of_its_own_and_works_at_once() {
    for phone_s in [false, true] {
        let bench = Bench::new(if phone_s { "own-p" } else { "own-d" });
        let (_rt, desk, dir) = told();
        let control = if phone_s {
            phone(&bench.rt, &bench.dir)
        } else {
            desk
        };
        control.add_address("192.0.2.41", 65000);
        connects(&control, A, "Monitors", Some([1; 16]));
        connects(&control, A, "Lobby", Some([2; 16]));
        let lobby = keyed(A, 2);
        assert_eq!(
            ids(&control),
            [row(A, "Monitors", false), row(&lobby, "Lobby", true)]
        );
        assert_eq!(control.note_of(A), None, "nothing is asked");
        let saved = control.saved_as(A).unwrap();
        assert_eq!(
            (saved.name.as_str(), saved.aid),
            ("Monitors", Some([1; 16]))
        );
        assert!(!control.can_forget(&lobby));
        // Back at another address: its row lives, and stays the one entry.
        silent(&control, A);
        control.found_nearby("192.0.2.42", 65000, "Monitors".into());
        assert_eq!(connects(&control, B, "Monitors", Some([1; 16])), A);
        assert_eq!(connects(&control, A, "Lobby", Some([2; 16])), lobby);
        assert_eq!(
            ids(&control),
            [row(A, "Monitors", true), row(&lobby, "Lobby", true)]
        );
        assert_eq!(
            (control.place_of(A), control.place_of(&lobby)),
            (B.into(), A.into())
        );
        control.shutdown();
        let _ = std::fs::remove_dir_all(&dir);
    }
}

/// Remove, on the grey row: Monitors goes, and Lobby at its address goes on.
#[test]
fn the_old_one_is_forgotten_and_the_new_one_stays() {
    let bench = Bench::new("forget");
    let control = phone(&bench.rt, &bench.dir);
    control.add_address("192.0.2.41", 65000);
    connects(&control, A, "Monitors", Some([1; 16]));
    let lobby = connects(&control, A, "Lobby", Some([2; 16]));
    assert!(control.can_forget(A));
    let there = control.shown_now(&lobby).unwrap();
    let ask = Shown {
        id: A.into(),
        ..there
    };
    assert!(
        control.forget(&ask).is_err(),
        "it is not Lobby that is saved"
    );
    control.forget(&control.saved_as(A).unwrap()).unwrap();
    assert_eq!(ids(&control), [row(&lobby, "Lobby", true)]);
    assert!(
        lock(&control.inner).found.places.contains_key(A),
        "as any found one"
    );
    // An act that still names Monitors finds nobody, whoever is added there.
    control.use_all([lobby.as_str()]);
    silent(&control, A);
    assert_eq!(control.add(A).split_once("#t").map(|x| x.0), Some(A));
    connects(&control, A, "Foyer", Some([3; 16]));
    assert_eq!(control.shown_now(A), None);
    control.shutdown();
}

/// Two saved, dead addresses of one computer (the owner's Mac): one entry, and Remove takes both.
#[test]
fn one_device_at_several_saved_addresses_is_one_entry() {
    let bench = Bench::new("mac");
    let id = Who::hex(&[7; 16]);
    let text = format!(
        "{}\n{A}\n# id {id} Mac\n# answered 1797900000\n{B}\n# id {id} Mac\n",
        crate::known::HEAD
    );
    let file = bench.dir.join(crate::known::FILE);
    std::fs::write(&file, text).unwrap();
    let control = phone(&bench.rt, &bench.dir);
    assert_eq!(ids(&control), [row(B, "Mac", false)]);
    control.found_nearby("192.0.2.43", 65000, "Mac".into());
    assert_eq!(
        connects(&control, "192.0.2.43:65000", "Mac", Some([7; 16])),
        B
    );
    assert_eq!(ids(&control), [row(B, "Mac", true)]);
    control.forget(&control.saved_as(B).unwrap()).unwrap();
    assert_eq!(ids(&control), []);
    let left = std::fs::read_to_string(&file).unwrap();
    assert!(!left.contains(&id), "{left}");
    control.shutdown();
}

/// Only found, never used: ten minutes silent and it leaves; a restart ends it too. One that was
/// used stays, over a restart too, until it is removed.
#[test]
fn what_was_only_found_leaves_the_list_and_what_was_used_stays() {
    let bench = Bench::new("leave");
    let control = phone(&bench.rt, &bench.dir);
    for (n, name) in [(41, "Amp"), (42, "Desk")] {
        control.found_nearby(&format!("192.0.2.{n}"), 65000, name.into());
    }
    connects(&control, A, "Amp", Some([1; 16]));
    connects(&control, B, "Desk", None);
    control.use_all([B]);
    connects(&control, B, "Lobby", Some([3; 16]));
    silent(&control, A);
    silent(&control, B);
    assert_eq!(ids(&control).len(), 3, "shown as they were");
    assert!(control.can_forget(B) && !control.can_forget(A));
    lock(&control.inner).leave(Instant::now());
    assert_eq!(ids(&control).len(), 3);
    hours_pass(&control);
    assert_eq!(ids(&control), [row(B, "Desk", false)]);
    control.shutdown();
    let control = phone(&bench.rt, &bench.dir);
    assert_eq!(ids(&control), [row(B, "Desk", false)]);
    // Another there first after the start: still two.
    control.found_nearby("192.0.2.42", 65000, "Lobby".into());
    let lobby = connects(&control, B, "Lobby", Some([3; 16]));
    assert_eq!(lobby, keyed(B, 3));
    control.use_all([lobby.as_str()]);
    silent(&control, B);
    control.shutdown();
    let control = phone(&bench.rt, &bench.dir);
    assert_eq!(ids(&control).len(), 2, "each by its key");
    assert_eq!(control.shown_now(&lobby).unwrap().name, "Lobby");
    control.forget(&control.saved_as(B).unwrap()).unwrap();
    assert_eq!(ids(&control), [row(&lobby, "Lobby", false)]);
    control.shutdown();
}

/// Lists as builds 2, 3 and 4 write them: every device is there, as who it was.
#[test]
fn the_lists_of_earlier_builds_are_carried_over() {
    let bench = Bench::new("builds");
    let (one, two) = (Who::hex(&[1; 16]), Who::hex(&[2; 16]));
    let head = crate::known::HEAD;
    let known = format!(
        "{head}\n# answers noted since 1797900000\n{A}\n# id {one} Monitors\n# answered 1797900000\n\
         ? 192.0.2.50:65000\nstudio.local:65000\n# answered 1797900000\n# name Amp\n192.0.2.51:65000\n"
    );
    std::fs::write(bench.dir.join(crate::known::FILE), known).unwrap();
    // Build 2 kept no list of those used.
    let control = phone(&bench.rt, &bench.dir);
    let own = [
        row(A, "Monitors", false),
        row("studio.local:65000", "Amp", false),
        row("192.0.2.51:65000", "192.0.2.51:65000", false),
        row("192.0.2.50:65000", "192.0.2.50:65000", false),
    ];
    assert_eq!(ids(&control), own);
    control.shutdown();
    let used = format!(
        "# the devices this phone has used, and those it was told not to use\n\
         yes {one} Monitors\nyes {two} Desk\n at {B}\nno {} Lobby\nyes - Amp\n at studio.local:65000\n",
        Who::hex(&[3; 16])
    );
    std::fs::write(bench.dir.join(crate::used::FILE), used).unwrap();
    let control = phone(&bench.rt, &bench.dir);
    let mut all = own.to_vec();
    all.push(row(B, "Desk", false));
    assert_eq!(ids(&control), all);
    // The first to answer at an address typed and never reached is the one meant; and the one
    // that was refused is a device like any other.
    let typed = "192.0.2.51:65000";
    assert_eq!(connects(&control, typed, "Lobby", Some([3; 16])), typed);
    assert_eq!(connects(&control, A, "Monitors", Some([1; 16])), A);
    // The very lists, written anew: a second device at one address too.
    let foyer = connects(&control, A, "Foyer", Some([4; 16]));
    control
        .add_shown(&control.shown_now(&foyer).unwrap())
        .unwrap();
    silent(&control, A);
    silent(&control, typed);
    let before: BTreeSet<_> = ids(&control).into_iter().collect();
    control.shutdown();
    let control = phone(&bench.rt, &bench.dir);
    assert_eq!(ids(&control).into_iter().collect::<BTreeSet<_>>(), before);
    assert!(before.contains(&row(&foyer, "Foyer", false)));
    control.shutdown();
}

/// An ID read late, or another one in a session: nothing of it is kept as the device's before.
#[test]
fn an_id_that_changes_in_a_session_is_another_device() {
    let bench = Bench::new("session");
    let control = phone(&bench.rt, &bench.dir);
    control.add_address("192.0.2.41", 65000);
    connects(&control, A, "Monitors", Some([1; 16]));
    let read = |aid: u8, name: &str| Read {
        name: Some(name.into()),
        device: Some(DeviceRead {
            info: Some(DeviceInfoEntry {
                aid: [aid; 16],
                ..DeviceInfoEntry::default()
            }),
            states: Vec::new(),
            send_states: Vec::new(),
            latencies: Vec::new(),
            device_states: Vec::new(),
            clock: None,
            access: None,
        }),
        ..Read::default()
    };
    let ticket = control.ticket(A);
    control.apply_read(A, ticket, read(2, "Lobby"), |_| {});
    assert_eq!(control.shown_now(A).unwrap().name, "Monitors");
    // Its ID could not be read: it is another, by its name, until it says it.
    let bare = connects(&control, A, "Monitors", None);
    assert_ne!(bare, A);
    assert!(lock(&control.inner).no_id_yet(&bare));
    control.apply_read(&bare, ticket + 1, read(1, "Monitors"), |_| {});
    assert_eq!(
        lock(&control.inner).is[&bare].aid,
        None,
        "not taken for it: it connects anew"
    );
    assert_eq!(connects(&control, A, "Monitors", Some([1; 16])), A);
    control.shutdown();
}

/// It has moved while its old connection still stands: once that ends, its row goes on there.
#[test]
fn one_that_moved_before_its_connection_ended_is_one_entry_again() {
    let bench = Bench::new("moved");
    let control = phone(&bench.rt, &bench.dir);
    control.add_address("192.0.2.41", 65000);
    connects(&control, A, "Moved", Some([1; 16]));
    control.found_nearby("192.0.2.42", 65000, "".into());
    assert_eq!(connects(&control, B, "Moved", Some([1; 16])), B);
    assert_eq!(ids(&control).len(), 2);
    silent(&control, A);
    assert_eq!(ids(&control), [row(B, "Moved", true)]);
    silent(&control, B);
    assert_eq!(connects(&control, B, "Moved", Some([1; 16])), A);
    assert_eq!(ids(&control), [row(A, "Moved", true)]);
    control.shutdown();
}

/// Numbers of a fixed seed.
struct Dice(u64);

impl Dice {
    fn roll(&mut self, n: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 % n as u64) as usize
    }
}

/// A device of the network.
#[derive(Clone, Debug)]
struct Thing {
    aid: Option<[u8; 16]>,
    name: String,
    at: Option<usize>,
}

struct World {
    things: Vec<Thing>,
    /// By place: the thing on the connection up, and its row.
    on: BTreeMap<usize, (usize, String)>,
    /// What a person saw at some time: a row and the thing it was. An act may name it any time
    /// later: none of these is forgotten.
    seen: BTreeMap<String, usize>,
    /// By row: the last move that was said of it. What was planned before is not carried out.
    moves: BTreeMap<String, u64>,
    /// The rows there were at the last look, of devices that had said who they are, and are not
    /// removed since.
    listed: BTreeSet<String>,
    log: Vec<String>,
}

/// The things 0 and 6 are of one image: they say one ID.
const COPY: [u8; 16] = [1; 16];

fn address(n: usize) -> String {
    format!("192.0.2.{}:65000", 40 + n)
}

impl World {
    /// The connections are as the network is: each ended whose device is not there any more, and
    /// one made to each that is.
    fn settle(&mut self, control: &Control) {
        // Twice: one that moved is met again as its old connection ends.
        for _ in 0..3 {
            for place in 0..4 {
                let there = self.things.iter().position(|t| t.at == Some(place));
                let on = self.on.get(&place).cloned();
                let at = address(place);
                let known = |id: &String| {
                    let inner = lock(&control.inner);
                    let again = inner.is.get(id).and_then(|is| is.aid);
                    let twice = |o: &&Device| {
                        let is = inner.is.get(&o.id).and_then(|is| is.aid);
                        o.id != *id && is == again && again.is_some() && is != Some(COPY)
                    };
                    inner.way.get(id) == Some(&at) && !inner.devices.iter().any(|d| twice(&d))
                };
                match (&on, there) {
                    (Some((thing, id)), Some(now)) if *thing == now && known(id) => continue,
                    (Some(_), _) => {
                        silent(control, &at);
                        self.on.remove(&place);
                        let there = &lock(&control.inner).is;
                        self.listed.retain(|id| there.contains_key(id));
                    }
                    (None, _) => {}
                }
                let Some(now) = there else { continue };
                let t = &self.things[now];
                control.found_nearby(&format!("192.0.2.{}", 40 + place), 65000, t.name.clone());
                if lock(&control.inner).tasks.contains_key(&at) {
                    let id = connects(control, &at, &t.name, t.aid);
                    self.on.insert(place, (now, id));
                }
            }
        }
    }

    fn check(&mut self, control: &Control) {
        let log = self.log.join("\n");
        let listed = control.snapshot();
        for (place, (thing, id)) in &self.on {
            // Everything that answers is listed, by its own name, and can be acted on.
            let d = listed.iter().find(|d| d.id == *id);
            let d = d.unwrap_or_else(|| panic!("{log}\n{id} at {place} is not listed"));
            assert_eq!(
                (&d.name, d.reachable),
                (&self.things[*thing].name, true),
                "{log}"
            );
            // Another with its ID may have the row: then that is said, and what was planned
            // is planned again.
            let moved = control.moves().get(id).copied();
            if moved != self.moves.get(id).copied() {
                assert!(moved.is_some(), "{log}\n{id} was moved, and is not");
                let said = control.note_of(id).is_some() || !self.listed.contains(id);
                assert!(said, "{log}\nnot said of {id}");
                self.moves.extend(moved.map(|n| (id.clone(), n)));
                // The person looks at it.
                control.use_all([id.as_str()]);
                self.seen.insert(id.clone(), *thing);
            }
            // An act on a row reaches what is on the row's connection, and that is who was seen.
            let was = *self.seen.entry(id.clone()).or_insert(*thing);
            assert_eq!(was, *thing, "{log}\nan act on {id} reaches another device");
            assert!(lock(&control.inner).conns.contains_key(id), "{log}");
        }
        let inner = lock(&control.inner);
        self.listed = listed.iter().map(|d| d.id.clone()).collect();
        self.listed.retain(|id| inner.is.contains_key(id));
        for id in inner.conns.keys() {
            assert!(
                self.on.values().any(|(_, on)| on == id),
                "{log}\n{id} has a connection"
            );
        }
        // One device, one entry.
        let aids = listed.iter().filter_map(|d| inner.is.get(&d.id)?.aid);
        let aids: Vec<_> = aids.filter(|aid| *aid != COPY).collect();
        let once: BTreeSet<_> = aids.iter().collect();
        assert_eq!(
            once.len(),
            aids.len(),
            "{log}\none device twice: {:?}",
            inner.is
        );
    }
}

/// Two hundred, or the one asked for (`ANYWAY_SWAPS_SEED`).
fn seeds() -> Vec<u64> {
    let one = std::env::var("ANYWAY_SWAPS_SEED").ok();
    one.map_or_else(|| (1..=200).collect(), |s| vec![s.parse().unwrap()])
}

#[test]
fn no_act_ever_reaches_a_device_other_than_the_one_the_person_saw() {
    for seed in seeds() {
        let bench = Bench::new(&format!("random-{seed}"));
        let mut control = phone(&bench.rt, &bench.dir);
        let mut dice = Dice(seed.wrapping_mul(0x9e37_79b9_7f4a_7c15));
        let thing = |n: usize| Thing {
            aid: (n % 3 != 2).then_some([(n % 6) as u8 + 1; 16]),
            name: format!("Device {n}"),
            at: (n < 3).then_some(n),
        };
        let mut w = World {
            things: (0..7).map(thing).collect(),
            on: BTreeMap::new(),
            seen: BTreeMap::new(),
            moves: BTreeMap::new(),
            listed: BTreeSet::new(),
            log: vec![format!("seed {seed}")],
        };
        w.settle(&control);
        w.check(&control);
        for _ in 0..60 {
            let (n, place) = (dice.roll(7), dice.roll(4));
            let rows: Vec<String> = control.snapshot().into_iter().map(|d| d.id).collect();
            let row = (!rows.is_empty()).then(|| rows[dice.roll(rows.len())].clone());
            let what = dice.roll(12);
            w.log
                .push(format!("{what}: thing {n}, place {place}, {row:?}"));
            match (what, row) {
                // It goes to that place, and what was there to its own, or nowhere.
                (0..=3, _) => {
                    let from = w.things[n].at;
                    for t in w.things.iter_mut().filter(|t| t.at == Some(place)) {
                        t.at = from.filter(|_| what < 2);
                    }
                    w.things[n].at = Some(place);
                }
                (4, _) => w.things[n].at = None,
                // An ID gained, or lost, with the connection (a new version of its software).
                (5, _) => {
                    let mine = [(n % 6) as u8 + 1; 16];
                    w.things[n].aid = w.things[n].aid.is_none().then_some(mine);
                    if let Some(at) = w.things[n].at {
                        silent(&control, &address(at));
                        w.on.remove(&at);
                    }
                }
                (6 | 7, Some(row)) => control.use_all([row.as_str()]),
                (8, Some(row)) if control.can_forget(&row) => {
                    control.forget(&control.saved_as(&row).unwrap()).unwrap();
                    w.on.retain(|_, (_, on)| *on != row);
                    w.listed.remove(&row);
                }
                (9, _) => {
                    control.add_address(&format!("192.0.2.{}", 40 + place), 65000);
                }
                (10, _) => hours_pass(&control),
                (11, _) => {
                    // Only what was used, or is the person's, is planned on over a restart.
                    let stays = |id: &String| lock(&control.inner).stays(id);
                    w.seen.retain(|id, _| stays(id));
                    // Of two with one ID, one is kept over it: an act on the other finds nobody,
                    // or one with another ID.
                    let copies: Vec<String> = {
                        let inner = lock(&control.inner);
                        let copies = inner.is.iter().filter(|(_, is)| is.aid == Some(COPY));
                        copies.map(|(id, _)| id.clone()).collect()
                    };
                    // Each device by its ID: of two entries of one, either may be the one listed.
                    let whose = |control: &Control, id: String| {
                        let aid = lock(&control.inner).is.get(&id).and_then(|is| is.aid);
                        aid.map_or(id, |aid| Who::hex(&aid))
                    };
                    let stay = rows.into_iter().filter(stays);
                    let stay: BTreeSet<String> = stay.map(|id| whose(&control, id)).collect();
                    control.shutdown();
                    control = phone(&bench.rt, &bench.dir);
                    w.on.clear();
                    w.moves.clear();
                    let there: Vec<String> = control.snapshot().into_iter().map(|d| d.id).collect();
                    w.seen
                        .retain(|id, _| !copies.contains(id) || there.contains(id));
                    w.listed = there.into_iter().collect();
                    w.listed
                        .retain(|id| lock(&control.inner).is.contains_key(id));
                    let now = control.snapshot().into_iter();
                    let now: BTreeSet<String> = now.map(|d| whose(&control, d.id)).collect();
                    assert_eq!(now, stay, "{}", w.log.join("\n"));
                }
                _ => {}
            }
            w.settle(&control);
            let on = &w.on;
            w.log.push(format!("  so: {on:?}"));
            w.check(&control);
        }
        control.shutdown();
    }
    let _ = task;
}

/// Two devices that say one ID, both seen at once; one goes silent.
#[test]
fn a_clone_never_takes_the_row_of_the_one_seen() {
    let bench = Bench::new("rev-clone");
    let control = phone(&bench.rt, &bench.dir);
    control.add_address("192.0.2.41", 65000);
    assert_eq!(connects(&control, A, "Stage left", Some([1; 16])), A);
    let first = control.moves().get(A).copied();
    control.found_nearby("192.0.2.42", 65000, "Lobby".into());
    let lobby = connects(&control, B, "Lobby", Some([1; 16]));
    assert_ne!(lobby, A);
    assert_eq!(ids(&control).len(), 2, "both answer: they are two");
    silent(&control, A);
    let two = |up| [row(A, "Stage left", up), row(&lobby, "Lobby", true)];
    assert_eq!(ids(&control), two(false), "its row stays, grey");
    // Connected anew, at once and much later: with its own row.
    assert_eq!(connects(&control, B, "Lobby", Some([1; 16])), lobby);
    hours_pass(&control);
    assert_eq!(connects(&control, B, "Lobby", Some([1; 16])), lobby);
    assert_eq!(ids(&control), two(false));
    // Stage left is back, at its own address, and is the person's own as before.
    assert_eq!(connects(&control, A, "Stage left", Some([1; 16])), A);
    assert_eq!(ids(&control), two(true));
    assert_eq!(control.moves().get(A).copied(), first);
    // The same with the clone that was only found: gone, it is no other's row.
    silent(&control, B);
    assert_eq!(ids(&control).len(), 2);
    assert_eq!(control.note_of(A), None);
    control.shutdown();
}

/// A clone that is found within seconds of the other's silence, by another name.
#[test]
fn another_name_at_another_address_just_then_is_another_device() {
    let bench = Bench::new("just-then");
    let control = phone(&bench.rt, &bench.dir);
    control.add_address("192.0.2.41", 65000);
    connects(&control, A, "Stage left", Some([1; 16]));
    silent(&control, A);
    control.found_nearby("192.0.2.42", 65000, "Lobby".into());
    let lobby = connects(&control, B, "Lobby", Some([1; 16]));
    assert_eq!(
        ids(&control),
        [row(A, "Stage left", false), row(&lobby, "Lobby", true)]
    );
    control.shutdown();
}

/// Long after the first went, or by its very name, nothing tells a clone from it: the row says so,
/// until somebody acts on it. The same running device is known by its number.
#[test]
fn one_with_the_same_id_elsewhere_is_said() {
    let bench = Bench::new("elsewhere");
    let control = phone(&bench.rt, &bench.dir);
    control.add_address("192.0.2.41", 65000);
    connects(&control, A, "Desk", Some([1; 16]));
    let moves = |control: &Control| control.moves().get(A).copied();
    silent(&control, A);
    control.found_nearby("192.0.2.42", 65000, "Desk".into());
    assert_eq!(connects(&control, B, "Desk", Some([1; 16])), A);
    let said = "A device with the same ID is now at another address: 192.0.2.42:65000. \
                If it is the same, plan again.";
    assert_eq!(control.note_of(A).as_deref(), Some(said));
    let first = moves(&control).unwrap();
    // It connects again there: nothing new.
    assert_eq!(connects(&control, B, "Desk", Some([1; 16])), A);
    assert_eq!(moves(&control), Some(first));
    control.use_all([A]);
    assert_eq!(control.note_of(A), None);
    // Hours later, by another name.
    silent(&control, B);
    hours_pass(&control);
    assert_eq!(connects(&control, A, "Lobby", Some([1; 16])), A);
    assert!(control.note_of(A).is_some() && moves(&control) > Some(first));
    control.use_all([A]);
    control.shutdown();
    // Over a restart: where it was last is known.
    let control = phone(&bench.rt, &bench.dir);
    assert_eq!(connects(&control, A, "Lobby", Some([1; 16])), A);
    assert_eq!(control.note_of(A), None);
    silent(&control, A);
    control.shutdown();
    let control = phone(&bench.rt, &bench.dir);
    control.found_nearby("192.0.2.42", 65000, "Desk".into());
    assert_eq!(connects(&control, B, "Desk", Some([1; 16])), A);
    assert!(control.note_of(A).is_some());
    control.use_all([A]);
    // The number that it drew at its start says that it is the very same.
    let there = |place: &str, name: &str, run: u8| {
        lock(&control.inner).stop(place);
        task(&control, place);
        let at = place.parse().unwrap();
        let is = Is::new(Some([1; 16]), name);
        let id = lock(&control.inner)
            .answers(place, is, at, Some([run; 16]))
            .0;
        control.update(&id, |d| (d.engine, d.reachable) = (Some(true), true));
        id
    };
    assert_eq!(there(B, "Desk", 5), A);
    silent(&control, B);
    let known = moves(&control);
    assert_eq!(there(A, "Desk", 5), A);
    assert_eq!((moves(&control), control.note_of(A)), (known, None));
    silent(&control, A);
    assert_eq!(there(B, "Desk", 6), A);
    assert!(
        control.note_of(A).is_some(),
        "another one, or started again"
    );
    control.shutdown();
}

/// The levels' order of engines is that of the rows drawn.
#[test]
fn levels_go_by_the_order_of_the_rows() {
    let bench = Bench::new("rev-order");
    let control = phone(&bench.rt, &bench.dir);
    control.found_nearby("192.0.2.42", 65000, "Found".into());
    connects(&control, B, "Found", Some([2; 16]));
    control.add_address("192.0.2.41", 65000);
    connects(&control, A, "Own", Some([1; 16]));
    let drawn: Vec<String> = control.snapshot().into_iter().map(|d| d.id).collect();
    let mut inner = lock(&control.inner);
    let view = inner.view();
    let order: Vec<String> = inner.in_order(&view).map(|d| d.id.clone()).collect();
    assert_eq!((&drawn, drawn[0].as_str()), (&order, A));
    drop(inner);
    control.shutdown();
}

/// Remove, the address typed again, and the file as an older build reads it.
#[test]
fn removed_and_typed_again() {
    let bench = Bench::new("rev-typed");
    let control = phone(&bench.rt, &bench.dir);
    control.add_address("192.0.2.41", 65000);
    connects(&control, A, "Monitors", Some([1; 16]));
    control.forget(&control.saved_as(A).unwrap()).unwrap();
    control.add_address("192.0.2.41", 65000);
    connects(&control, A, "Monitors", Some([1; 16]));
    let file = std::fs::read_to_string(bench.dir.join(crate::known::FILE)).unwrap();
    assert!(file.lines().any(|l| l == A), "an older build finds it");
    assert!(!file.contains("#t"), "{file}");
    assert_eq!(ids(&control), [row(A, "Monitors", true)]);
    assert!(control.can_forget(A));
    control.shutdown();
}

/// The person types an address where a new device is, whose key is one's that moved.
#[test]
fn an_address_typed_is_the_one_there() {
    let bench = Bench::new("rev-moved");
    let control = phone(&bench.rt, &bench.dir);
    control.add_address("192.0.2.41", 65000);
    connects(&control, A, "Monitors", Some([1; 16]));
    silent(&control, A);
    control.found_nearby("192.0.2.42", 65000, "Monitors".into());
    assert_eq!(connects(&control, B, "Monitors", Some([1; 16])), A);
    // A new device is put at A; the person types its address before it has answered.
    let typed = control.add(A);
    assert_ne!(typed, A);
    assert_eq!(connects(&control, A, "Lobby", Some([2; 16])), typed);
    assert!(
        lock(&control.inner).found.is_own(&typed),
        "what was typed is saved"
    );
    assert_eq!(control.place_of(A), B);
    control.shutdown();
}

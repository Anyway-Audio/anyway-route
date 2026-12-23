// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

//! Rules 20 to 22: whose audio is played. By hand first, then over random sequences of units
//! that come, go, take over each other's names and addresses, and of engines started again.

use super::*;

const GROUP: &str = "239.10.0.1";

fn host(n: u8) -> Ipv4Addr {
    Ipv4Addr::new(192, 0, 2, n)
}

/// `name` from host `n`, session `session`, at `group`.
fn from(name: &str, n: u8, session: u64, group: &str) -> StreamInfo {
    StreamInfo {
        origin: host(n),
        session_id: session,
        ..stream(name, group, 5004)
    }
}

/// Audio played from the first of these hosts, in look `look`, which heard them all.
fn heard(look: u64, hosts: &[u8]) -> Report {
    Report {
        senders: Senders {
            look,
            paths: [hosts.iter().map(|n| host(*n)).collect(), Vec::new()],
        },
        from: [hosts.first().map(|n| host(*n)), None],
        ..playing()
    }
}

/// Nothing played for 5 s, while a look hears these hosts.
fn quiet(look: u64, hosts: &[u8]) -> Report {
    Report {
        packet_age_ms: Some(5_000),
        playing: false,
        from: [None; 2],
        ..heard(look, hosts)
    }
}

/// Whose packets the joins among `acts` take, on the first path.
fn takes(acts: &[Action]) -> Vec<TakeFrom> {
    acts.iter()
        .filter_map(|a| match a {
            Action::Join { from, .. } => Some(from[0].clone()),
            _ => None,
        })
        .collect()
}

fn only(n: u8) -> TakeFrom {
    TakeFrom::Only(host(n))
}

fn find(own: &[u8], others: &[u8]) -> TakeFrom {
    let list = |of: &[u8]| of.iter().map(|n| host(*n)).collect();
    TakeFrom::Find {
        own: list(own),
        others: list(others),
    }
}

fn kept(acts: &[Action]) -> Option<Unit> {
    acts.iter().find_map(|a| match a {
        Action::Remember {
            identity: Some(i), ..
        } => Unit::parse(i),
        _ => None,
    })
}

/// "Pulpit" from host 1, announced, received and heard from there.
fn pulpit() -> Sim {
    let mut sim = sim(&[sub(1, "Pulpit", None)]);
    sim.found(&from("Pulpit", 1, 11, GROUP), 1);
    let acts = sim.report(1, heard(1, &[1]));
    assert_eq!(sim.fine(1), Fine::Receiving);
    let unit = kept(&acts).expect("the unit is remembered");
    assert_eq!(
        (unit.from[0], unit.session),
        (Some(host(1)), Some((host(1), 11)))
    );
    sim
}

/// Its packets stop, and the subscription is missing.
fn falls_silent(sim: &mut Sim) -> Vec<Action> {
    let now = sim.now;
    sim.now = now + 2_100;
    let acts = sim.report(1, silent_for(2_100));
    assert_eq!(sim.fine(1), Fine::Missing);
    acts
}

// Rule 20

#[test]
fn an_address_taken_by_another_name_is_left_and_both_are_named() {
    let mut sim = pulpit();
    sim.lost_as(&key(1, 11));
    falls_silent(&mut sim);
    let acts = sim.found(&from("Dressing room", 3, 33, GROUP), 3);
    assert_eq!(leaves(&acts), 1);
    assert!(joins(&acts).is_empty());
    assert_eq!(
        said(&acts, 1),
        Some("Pulpit is gone; its address is now used by Dressing room")
    );
    let state = sim.r.state(1).unwrap();
    assert_eq!(state.taken.as_deref(), Some("Dressing room"));
    // It stays silent, whatever time passes.
    for s in 1..120 {
        assert!(joins(&sim.at(10_000 + s * 1_000)).is_empty());
    }
    assert_eq!(sim.fine(1), Fine::Missing);
    // The other goes: the stored address is watched again, for its own sender alone.
    let acts = sim.lost_as(&key(3, 33));
    assert_eq!(takes(&acts), [only(1)]);
    assert_eq!(sim.r.state(1).unwrap().taken, None);
    // And its own comes back, elsewhere, with another host's address: followed at once.
    let acts = sim.found(&from("Pulpit", 9, 12, "239.10.0.9"), 9);
    assert_eq!(joins(&acts), [&from("Pulpit", 9, 12, "239.10.0.9")]);
    assert_eq!(takes(&acts), [find(&[9], &[])]);
}

#[test]
fn an_engine_started_after_the_address_was_taken_leaves_it_at_the_announcement() {
    let stored = from("Pulpit", 1, 11, GROUP);
    let unit = Unit {
        device: None,
        from: [Some(host(1)), None],
        session: Some((host(1), 11)),
    };
    let s = with_identity(sub(1, "Pulpit", Some(&stored)), &unit.to_text());
    let mut sim = sim(&[s]);
    assert_eq!(takes(&sim.start), [only(1)], "its own sender alone");
    let acts = sim.found(&from("Dressing room", 3, 33, GROUP), 3);
    assert_eq!(leaves(&acts), 1);
}

#[test]
fn a_lost_announcement_does_not_stop_audio_still_coming_from_its_sender() {
    let mut sim = pulpit();
    assert!(sim.lost_as(&key(1, 11)).is_empty());
    let acts = sim.found(&from("Dressing room", 3, 33, GROUP), 3);
    assert_eq!(leaves(&acts) + joins(&acts).len(), 0, "{acts:?}");
    // Both send: the session goes on with the one it has.
    for look in 2..20 {
        sim.now += 1_000;
        let acts = sim.report(1, heard(look, &[1, 3]));
        assert_eq!(leaves(&acts) + joins(&acts).len(), 0, "{acts:?}");
    }
    // Its own stops: the other is not taken for it, and the address is the other's now.
    let acts = falls_silent(&mut sim);
    assert_eq!(leaves(&acts), 1);
    assert_eq!(
        sim.r.state(1).unwrap().taken.as_deref(),
        Some("Dressing room")
    );
}

#[test]
fn a_unit_renamed_is_not_played_under_its_old_name() {
    // The same session announces another name: a new version, with no withdrawal.
    let mut sim = pulpit();
    let acts = sim.found_as(&from("Vox 3", 1, 11, GROUP), &key(1, 11));
    assert_eq!(leaves(&acts), 1);
    assert_eq!(sim.r.state(1).unwrap().taken.as_deref(), Some("Vox 3"));
    // A new session does, the old one's withdrawal not heard.
    let mut sim = pulpit();
    let acts = sim.found(&from("Vox 3", 1, 12, GROUP), 1);
    assert_eq!(leaves(&acts), 1);
    // The new one goes: the old one still announced is given back.
    let acts = sim.lost_as(&key(1, 12));
    assert_eq!(joins(&acts).len(), 1);
}

#[test]
fn a_unit_renamed_and_silent_since_is_played_when_a_person_routes_it_again() {
    let mut sim = sim(&[sub(1, "Pulpit", None)]);
    // It was "Vox", and that announcement has not timed out.
    sim.found(&from("Vox", 1, 11, GROUP), 1);
    sim.now = 1_000;
    sim.found(&from("Pulpit", 1, 12, GROUP), 1);
    sim.report(1, heard(1, &[1]));
    assert_eq!(sim.fine(1), Fine::Receiving);
    falls_silent(&mut sim);
    let state = sim.r.state(1).unwrap();
    assert_eq!((state.taken.as_deref(), state.untold), (Some("Vox"), true));
    let acts = sim.call(|r, now| r.accept(now, 1));
    assert_eq!(takes(&acts), [find(&[1], &[])]);
    assert_eq!(sim.r.state(1).unwrap().taken, None);
    sim.report(1, heard(2, &[1]));
    assert_eq!(sim.fine(1), Fine::Receiving);
    // Left alone, it is played again once the old name has timed out.
    falls_silent(&mut sim);
    assert_eq!(takes(&sim.lost_as(&key(1, 11))), [find(&[1], &[])]);
}

#[test]
fn a_unit_renamed_and_started_again_since_is_still_not_told_from_its_old_name() {
    let mut sim = sim(&[sub(1, "Pulpit", None)]);
    sim.found(&from("Vox", 1, 11, GROUP), 1);
    sim.now = 1_000;
    sim.found(&from("Pulpit", 1, 12, GROUP), 1);
    // Another session under the new name replaces the one that replaced "Vox".
    sim.now = 2_000;
    sim.found(&from("Pulpit", 1, 13, GROUP), 1);
    sim.report(1, heard(1, &[1]));
    falls_silent(&mut sim);
    let state = sim.r.state(1).unwrap();
    assert_eq!((state.taken.as_deref(), state.untold), (Some("Vox"), true));
    // "Vox" has timed out: its own sender is waited for again.
    assert_eq!(joins(&sim.lost_as(&key(1, 11))).len(), 1);
}

#[test]
fn routing_again_does_not_play_another_name() {
    let mut sim = pulpit();
    sim.lost_as(&key(1, 11));
    falls_silent(&mut sim);
    sim.found(&from("Dressing room", 3, 33, GROUP), 3);
    let acts = sim.call(|r, now| r.accept(now, 1));
    assert!(joins(&acts).is_empty());
    assert_eq!(
        sim.r.state(1).unwrap().taken.as_deref(),
        Some("Dressing room")
    );
}

#[test]
fn one_stream_announced_under_two_names_two_ways_is_played() {
    let mut sim = pulpit();
    let acts = sim.found_as(
        &from("Pulpit on box", 1, 11, GROUP),
        "ravenna box Pulpit on box",
    );
    assert_eq!(leaves(&acts) + joins(&acts).len(), 0, "{acts:?}");
}

// Rule 21

#[test]
fn the_sender_is_chosen_from_its_announcements_else_the_only_one_nobody_claims() {
    let h = |of: &[u8]| of.iter().map(|n| host(*n)).collect::<Vec<_>>();
    let choose = |heard: &[u8], own: &[u8], others: &[u8], listened| {
        choose_sender(&h(heard), &h(own), &h(others), listened)
    };
    assert_eq!(choose(&[], &[1], &[], true), None);
    assert_eq!(
        choose(&[3, 1], &[1], &[], false),
        Some(host(1)),
        "announced"
    );
    assert_eq!(choose(&[4], &[1], &[], false), None, "listens on");
    assert_eq!(
        choose(&[4], &[1], &[], true),
        Some(host(4)),
        "not its origin"
    );
    assert_eq!(
        choose(&[4], &[1], &[3], true),
        None,
        "it may be the other's"
    );
    assert_eq!(choose(&[3], &[1], &[3], true), None, "another name's");
    assert_eq!(choose(&[4, 5], &[1], &[], true), None, "not told");
    assert_eq!(
        choose(&[4, 5], &[], &[], false),
        Some(host(4)),
        "by its address alone"
    );
}

#[test]
fn audio_back_from_another_sender_with_nothing_announced_is_not_taken_for_it() {
    let mut sim = pulpit();
    sim.lost_as(&key(1, 11));
    let acts = falls_silent(&mut sim);
    assert_eq!(takes(&acts), [only(1)]);
    // The other sends: it is said once.
    let acts = sim.report(1, quiet(1, &[4]));
    assert!(said(&acts, 1)
        .unwrap()
        .starts_with("not played: 192.0.2.4 sends"));
    assert!(sim.report(1, quiet(2, &[4])).is_empty());
    // Its own sender again: played.
    let acts = sim.report(1, heard(3, &[1]));
    assert!(said(&acts, 1).unwrap().starts_with("receiving again"));
}

#[test]
fn a_unit_back_with_a_new_address_is_played_once_its_name_is_announced() {
    let mut sim = pulpit();
    sim.lost_as(&key(1, 11));
    falls_silent(&mut sim);
    sim.now += 5_000;
    let acts = sim.found(&from("Pulpit", 7, 12, GROUP), 7);
    assert_eq!(takes(&acts), [find(&[7], &[])], "joined again at once");
    let acts = sim.report(1, heard(1, &[7]));
    assert_eq!(sim.fine(1), Fine::Receiving);
    assert!(joins(&acts).is_empty());
    assert!(sim.flags(1).unit_replaced, "not told to be the same unit");
}

#[test]
fn a_known_device_at_a_new_address_is_taken_with_no_announcement() {
    let mut sim = pulpit();
    sim.r
        .set_devices(BTreeMap::from([(host(1), Some("aa".into()))]));
    sim.report(1, heard(2, &[1]));
    falls_silent(&mut sim);
    sim.r.set_devices(BTreeMap::from([
        (host(1), Some("aa".into())),
        (host(7), Some("aa".into())),
    ]));
    let acts = sim.report(1, quiet(1, &[7]));
    assert_eq!(takes(&acts), [only(7)]);
}

#[test]
fn others_announced_at_the_address_are_never_chosen() {
    let mut sim = sim(&[sub(1, "Pulpit", None)]);
    sim.found(&from("Dressing room", 3, 33, GROUP), 3);
    let acts = sim.found(&from("Pulpit", 1, 11, GROUP), 1);
    assert_eq!(takes(&acts), [find(&[1], &[3])]);
    // One announced while the runner still listens is told to it.
    let acts = sim.found(&from("Vox", 4, 44, GROUP), 4);
    assert_eq!(takes(&acts), [find(&[1], &[3, 4])]);
    let acts = sim.report(1, quiet(1, &[3]));
    assert!(said(&acts, 1).unwrap().contains("not played: 192.0.2.3"));
}

#[test]
fn a_sender_that_is_not_the_descriptions_origin_is_held_to_as_well() {
    // Announced by another computer for it.
    let mut sim = sim(&[sub(1, "Pulpit", None)]);
    let acts = sim.found(&from("Pulpit", 50, 11, GROUP), 50);
    assert_eq!(takes(&acts), [find(&[50], &[])]);
    let acts = sim.report(1, heard(1, &[1]));
    assert!(joins(&acts).is_empty());
    let acts = falls_silent(&mut sim);
    assert_eq!(takes(&acts), [only(1)]);
}

#[test]
fn a_sender_that_announces_another_name_later_is_left_though_its_own_is_announced() {
    // It was no announcement's when it was chosen.
    let mut sim = sim(&[sub(1, "Pulpit", None)]);
    sim.found(&from("Pulpit", 50, 11, GROUP), 50);
    sim.report(1, heard(1, &[3]));
    let acts = sim.found(&from("Dressing room", 3, 33, GROUP), 3);
    assert_eq!(takes(&acts), [find(&[50], &[3])]);
}

#[test]
fn a_stream_never_announced_is_played_by_its_address_and_that_is_said() {
    let typed = from("Truck feed", 1, 5, GROUP);
    let mut sim = sim(&[sub(1, "Truck feed", Some(&typed))]);
    assert_eq!(takes(&sim.start), [find(&[], &[])]);
    assert_eq!(said(&sim.report(1, heard(1, &[1])), 1), Some("receiving"));
    sim.now += UNANNOUNCED_MS;
    let acts = sim.report(1, heard(2, &[1]));
    assert!(said(&acts, 1)
        .unwrap()
        .starts_with("played by its address alone"));
    let acts = falls_silent(&mut sim);
    assert_eq!(takes(&acts), Vec::<TakeFrom>::new(), "still whoever sends");
}

#[test]
fn an_address_a_controller_set_alone_is_played_whatever_is_announced_there() {
    let given = from("Given", 0, 0, GROUP);
    let mut sim = sim(&[]);
    sim.found(&from("Dressing room", 3, 33, GROUP), 3);
    let acts = sim.call(|r, now| r.upsert_set(now, &sub(1, "Given", Some(&given)), true));
    assert_eq!(takes(&acts), [find(&[], &[])]);
    sim.report(1, heard(1, &[3]));
    let acts = sim.found(&from("Vox", 3, 34, GROUP), 3);
    assert_eq!(leaves(&acts) + joins(&acts).len(), 0);
    assert_eq!(sim.fine(1), Fine::Receiving);
}

#[test]
fn an_address_a_controller_set_for_a_named_stream_is_left_when_another_has_it() {
    let given = from("Pulpit", 1, 11, GROUP);
    let mut sim = sim(&[]);
    // The same stream under the name its sender announces: it is the one given.
    sim.found(&from("Pulpit on box", 1, 11, GROUP), 1);
    let acts = sim.call(|r, now| r.upsert_set(now, &sub(1, "Pulpit", Some(&given)), false));
    assert_eq!(takes(&acts), [find(&[1], &[])]);
    sim.lost_as(&key(1, 11));
    let acts = sim.found(&from("Dressing room", 3, 33, GROUP), 3);
    assert_eq!(
        sim.r.state(1).unwrap().taken.as_deref(),
        Some("Dressing room")
    );
    assert_eq!(leaves(&acts), 1);
    // Its own name elsewhere is followed: the address set stands no more.
    let own = from("Pulpit", 1, 12, "239.10.0.8");
    assert_eq!(joins(&sim.found(&own, 1)), [&own]);
}

#[test]
fn a_filter_in_the_description_is_whom_to_take() {
    let mut sim = sim(&[sub(1, "Pulpit", None)]);
    let filtered = StreamInfo {
        source: Some(host(8)),
        ..from("Pulpit", 1, 11, GROUP)
    };
    let acts = sim.found(&filtered, 1);
    assert_eq!(takes(&acts), [only(8)]);
}

#[test]
fn both_paths_of_a_pair_have_their_own_sender() {
    let first = from("Pulpit", 1, 11, GROUP);
    let second = from("Pulpit", 2, 11, "239.20.0.1");
    let mut sim = sim(&[two_paths(&first, Some(&second))]);
    sim.call(|r, now| {
        r.found(
            now,
            Sighting {
                stream: first.clone(),
                key: key(1, 11),
                heard_from: Some(host(1)),
                second: Some(second.clone()),
                addresses: Vec::new(),
            },
        )
    });
    let both = |look, one: &[u8], two: &[u8], a, b| {
        let mut r = heard(look, one);
        r.senders.paths[1] = two.iter().map(|n| host(*n)).collect();
        r.from = [Some(host(1)), Some(host(2))];
        r.second_path = SecondPath::Played { paths: [a, b] };
        r
    };
    use PathState::{Active, Silent};
    let acts = sim.report(1, both(1, &[1], &[2], Active, Active));
    assert_eq!(kept(&acts).unwrap().from, [Some(host(1)), Some(host(2))]);
    // The second path's sender stops and a stranger sends there: nothing is touched.
    for look in 2..8 {
        sim.now += 1_000;
        let acts = sim.report(1, both(look, &[1], &[9], Active, Silent));
        assert_eq!(joins(&acts).len() + leaves(&acts), 0, "{acts:?}");
    }
    // Both stop: each path is joined for its own sender.
    sim.now += 2_100;
    let mut silent = both(8, &[], &[9], Silent, Silent);
    silent.packet_age_ms = Some(2_100);
    silent.playing = false;
    let acts = sim.report(1, silent);
    let froms: Vec<_> = acts
        .iter()
        .filter_map(|a| match a {
            Action::Join { from, .. } => Some(from.clone()),
            _ => None,
        })
        .collect();
    assert_eq!(froms, [[only(1), only(2)]]);
}

// Rule 22

fn with_devices(sim: &mut Sim, ids: &[(u8, &str)]) {
    sim.r.set_devices(
        ids.iter()
            .map(|(n, id)| (host(*n), Some(id.to_string())))
            .collect(),
    );
}

#[test]
fn a_spare_is_played_and_flagged_until_a_person_accepts_it() {
    let mut sim = pulpit();
    with_devices(&mut sim, &[(1, "aa"), (2, "bb")]);
    let acts = sim.report(1, heard(2, &[1]));
    assert_eq!(kept(&acts).unwrap().device.as_deref(), Some("aa"));
    sim.lost_as(&key(1, 11));
    falls_silent(&mut sim);
    sim.now += 1_000;
    let acts = sim.found(&from("Pulpit", 2, 22, "239.10.0.2"), 2);
    assert_eq!(joins(&acts).len(), 1, "it takes over by name");
    let acts = sim.report(1, heard(1, &[2]));
    assert!(sim.flags(1).unit_replaced);
    assert!(said(&acts, 1).unwrap().contains(
        "unit replaced: another unit has the name: device bb at 192.0.2.2, was device aa at 192.0.2.1"
    ));
    assert_eq!(kept(&acts), None, "the unit it is known by is kept");
    for look in 2..9 {
        sim.report(1, heard(look, &[2]));
    }
    assert!(sim.flags(1).unit_replaced, "it stays");
    let acts = sim.call(|r, now| r.accept(now, 1));
    assert!(!sim.flags(1).unit_replaced);
    assert_eq!(kept(&acts).unwrap().device.as_deref(), Some("bb"));
    sim.report(1, heard(9, &[2]));
    assert!(!sim.flags(1).unit_replaced);
}

#[test]
fn the_same_unit_back_is_not_flagged_and_one_not_told_is() {
    // By its device ID, with a new address and session.
    let mut sim = pulpit();
    with_devices(&mut sim, &[(1, "aa")]);
    sim.report(1, heard(2, &[1]));
    sim.lost_as(&key(1, 11));
    falls_silent(&mut sim);
    with_devices(&mut sim, &[(5, "aa")]);
    sim.now += 1_000;
    sim.found(&from("Pulpit", 5, 55, GROUP), 5);
    sim.report(1, heard(1, &[5]));
    assert_eq!(sim.fine(1), Fine::Receiving);
    assert!(!sim.flags(1).unit_replaced);
    // With no device ID, and another session: not told, so flagged; back to the first: not.
    let mut sim = pulpit();
    sim.lost_as(&key(1, 11));
    falls_silent(&mut sim);
    sim.now += 1_000;
    sim.found(&from("Pulpit", 1, 12, GROUP), 1);
    let acts = sim.report(1, heard(1, &[1]));
    assert!(sim.flags(1).unit_replaced);
    assert!(said(&acts, 1)
        .unwrap()
        .contains("cannot be told to be the same"));
    sim.lost_as(&key(1, 12));
    sim.found(&from("Pulpit", 1, 11, GROUP), 1);
    sim.report(1, heard(2, &[1]));
    assert!(!sim.flags(1).unit_replaced);
}

// Rule 3 of the owner's: two at once.

#[test]
fn two_units_with_the_name_at_one_address_and_the_first_is_kept_while_it_plays() {
    let mut sim = pulpit();
    sim.found(&from("Pulpit", 2, 22, GROUP), 2);
    for look in 2..30 {
        sim.now += 1_000;
        let acts = sim.report(1, heard(look, &[1, 2]));
        assert_eq!(joins(&acts).len() + leaves(&acts), 0, "{acts:?}");
    }
    assert!(!sim.flags(1).unit_replaced);
    // The first stops: the spare, announced and sending, is taken at the next look, and flagged.
    falls_silent(&mut sim);
    let acts = sim.report(1, quiet(1, &[2]));
    assert_eq!(takes(&acts), [only(2)]);
    sim.report(1, heard(2, &[2]));
    assert!(sim.flags(1).unit_replaced);
}

// --- random sequences

struct Rng(u64);
impl Rng {
    fn below(&mut self, n: u64) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 >> 11) % n
    }
    fn one_in(&mut self, n: u64) -> bool {
        self.below(n) == 0
    }
}

const NAMES: [&str; 3] = ["Pulpit", "Vox", "Drums"];
const GROUPS: [&str; 3] = ["239.10.0.1", "239.10.0.2", "239.10.0.3"];
const SECONDS: [&str; 3] = ["239.20.0.1", "239.20.0.2", "239.20.0.3"];

/// A unit on the network, sending one stream while it is on.
#[derive(Clone, Debug)]
struct Box_ {
    name: usize,
    host: u8,
    group: usize,
    session: u64,
    device: String,
    /// It sends its stream twice (SMPTE ST 2022-7), the second leg from an address that its
    /// description does not give.
    twice: bool,
    on: bool,
    /// Since when it is on or off.
    changed: u64,
    /// Its announcements get through (lost ones do not stop its audio).
    announces: bool,
}

/// The engine's discovery: what it holds, by key, told once and dropped 300 s after the last
/// repeat heard.
#[derive(Default)]
struct Directory {
    held: BTreeMap<String, (StreamInfo, u64, u64)>, // description, heard first, heard last
}

/// The runner's session: on each path it listens for its sender ([`choose_sender`]), then takes
/// that one's packets only.
#[derive(Default)]
struct Session {
    paths: [Path; 2],
    look: u64,
    looked: u64,
}

#[derive(Default)]
struct Path {
    at: Option<(Address, TakeFrom)>,
    from: Option<Ipv4Addr>,
    /// Whom the listening heard, and when first.
    listened: Vec<Ipv4Addr>,
    first: Option<u64>,
    /// The unit whose packets it had last, and when.
    sender: Option<usize>,
    last_packet: Option<u64>,
    seen: Vec<Ipv4Addr>,
}

struct World {
    rng: Rng,
    now: u64,
    units: Vec<Box_>,
    dir: Directory,
    /// When each address was last given up.
    freed: BTreeMap<u8, u64>,
    patch: Subscription,
    r: Resolver,
    s: Session,
    log: Vec<String>,
    /// Seconds of audio of its own played, and joins made while its own played on.
    own_ms: u64,
    /// And both paths of one.
    both_ms: u64,
    /// Nothing more happens to the units, and no announcement is lost.
    quiet: bool,
}

impl World {
    fn new(seed: u64) -> World {
        let mut rng = Rng(seed.wrapping_mul(0x9e37_79b9_7f4a_7c15) | 1);
        let units = (0..5)
            .map(|i| Box_ {
                name: if i == 0 { 0 } else { rng.below(3) as usize },
                host: 1 + i as u8,
                group: rng.below(3) as usize,
                session: 100 + i,
                device: format!("d{i}"),
                twice: rng.one_in(2),
                on: i == 0 || rng.one_in(2),
                changed: 0,
                announces: true,
            })
            .collect();
        let mut patch = sub(1, NAMES[0], None);
        let two = seed.is_multiple_of(2);
        if two {
            patch.redundant_set = 7;
            patch.paths.push(PathEntry {
                endpoint: 2,
                sdp: None,
            });
        }
        let (r, _) = Resolver::new(std::slice::from_ref(&patch), true, 0);
        World {
            rng,
            now: 0,
            units,
            dir: Directory::default(),
            freed: BTreeMap::new(),
            patch,
            r,
            s: Session::default(),
            log: Vec::new(),
            own_ms: 0,
            both_ms: 0,
            quiet: false,
        }
    }

    fn info(u: &Box_) -> StreamInfo {
        from(NAMES[u.name], u.host, u.session, GROUPS[u.group])
    }

    fn second(u: &Box_) -> Option<StreamInfo> {
        u.twice.then(|| StreamInfo {
            destination: SECONDS[u.group].parse().unwrap(),
            ..Self::info(u)
        })
    }

    /// Where a unit sends on a path, and from which address.
    fn sends(u: &Box_, path: usize) -> Option<(Address, Ipv4Addr)> {
        match path {
            _ if !u.on => None,
            0 => Some((address(&Self::info(u)), host(u.host))),
            _ => Self::second(u).map(|s| (address(&s), Ipv4Addr::new(198, 51, 100, u.host))),
        }
    }

    fn note(&mut self, what: String) {
        self.log.push(format!("{:>7} {what}", self.now));
    }

    fn apply(&mut self, acts: Vec<Action>) {
        for a in acts {
            match a {
                Action::Join {
                    stream,
                    second,
                    from,
                    ..
                } => {
                    self.note(format!(
                        "join {} {:?}, {:?}",
                        stream.destination,
                        from[0],
                        second.as_ref().map(|s| (s.destination, &from[1]))
                    ));
                    // Its own audio playing on, whatever else sends there, is never touched.
                    if let Some(u) = self.s.paths[0].sender.map(|i| &self.units[i]) {
                        let on =
                            u.on && u.name == 0 && self.s.paths[0].last_packet == Some(self.now);
                        let strange = self.dir.held.values().any(|(i, ..)| {
                            i.origin == host(u.host)
                                && i.name != NAMES[0]
                                && address(i) == address(&stream)
                        });
                        assert!(
                            !on || strange,
                            "its own audio was interrupted:\n{}",
                            self.log.join("\n")
                        );
                    }
                    let mut at = [Some(address(&stream)), second.as_ref().map(address)];
                    let mut from = from.into_iter();
                    self.s = Session {
                        looked: self.now,
                        paths: std::array::from_fn(|p| {
                            let from = from.next().unwrap();
                            Path {
                                from: match &from {
                                    TakeFrom::Only(a) => Some(*a),
                                    TakeFrom::Find { .. } | TakeFrom::Paired => None,
                                },
                                at: at[p].take().map(|at| (at, from)),
                                ..Path::default()
                            }
                        }),
                        ..Session::default()
                    };
                }
                Action::RememberSecond { sdp, .. } => {
                    self.patch.paths[1].sdp = Some(sdp);
                }
                Action::Leave { .. } => {
                    self.note("leave".into());
                    self.s = Session::default();
                }
                Action::Remember {
                    sdp,
                    identity,
                    last_ptp,
                    ..
                } => {
                    self.patch.paths[0].sdp = Some(sdp);
                    self.patch.identity = identity.or(self.patch.identity.take());
                    self.patch.last_ptp = last_ptp.unwrap_or(self.patch.last_ptp);
                }
                Action::Say { line, .. } => self.note(format!("says: {line}")),
                _ => {}
            }
        }
    }

    /// What happens to the network.
    fn happen(&mut self) {
        let i = self.rng.below(self.units.len() as u64) as usize;
        let what = self.rng.below(9);
        if what == 0 {
            // The engine starts again, from its patch.
            self.note("the engine starts again".into());
            self.dir = Directory::default();
            self.s = Session::default();
            let (r, acts) = Resolver::new(std::slice::from_ref(&self.patch), true, self.now);
            self.r = r;
            self.apply(acts);
            return;
        }
        let was = self.units[i].clone();
        if was.on {
            match what {
                1 | 2 => {
                    self.units[i].on = false; // its power is pulled
                    self.units[i].changed = self.now;
                    self.freed.insert(was.host, self.now);
                }
                3 | 4 => {
                    self.units[i].on = false;
                    self.units[i].changed = self.now;
                    self.freed.insert(was.host, self.now);
                    let key = key(was.host, was.session);
                    if was.announces && self.dir.held.remove(&key).is_some() {
                        let acts = self.r.lost(self.now, &key);
                        self.apply(acts);
                    }
                }
                5 => self.units[i].announces = !was.announces,
                _ => return,
            }
        } else {
            let (taken_by, names) = (self.rng.below(5) as usize, self.rng.below(3) as usize);
            let other = self.units[taken_by].clone();
            // A unit takes longer than the 2 s that make a stream missing to start with the
            // address of one just gone.
            let host_free = |h: u8, w: &World| {
                !w.units.iter().any(|u| u.host == h && u.on)
                    && w.freed.get(&h).is_none_or(|t| w.now - t >= 3_000)
            };
            let host = match self.rng.below(3) {
                // Another's old address, when that is off.
                0 if host_free(other.host, self) => other.host,
                1 => 20 + self.rng.below(200) as u8, // a new one
                _ if host_free(was.host, self) => was.host,
                _ => 20 + self.rng.below(200) as u8,
            };
            if !host_free(host, self) {
                return;
            }
            let session = 1_000 + self.now / 100;
            let keep = self.rng.one_in(2);
            let (now, legs) = (self.now, self.rng.one_in(2));
            let u = &mut self.units[i];
            u.on = true;
            u.changed = now;
            u.announces = true;
            u.host = host;
            if !keep {
                (u.name, u.group, u.session) = (names, other.group, session);
                u.twice = legs;
            }
            // One address and name of the network, one unit: a unit does not keep a session id
            // another unit had at that address.
            if host != was.host {
                u.session = session;
            }
        }
        let u = self.units[i].clone();
        self.note(format!("unit {i}: {u:?}"));
    }

    fn step(&mut self) {
        self.now += 100;
        if !self.quiet && self.rng.one_in(60) {
            self.happen();
        }
        // Announcements, each unit's every 10 s, some lost.
        for i in 0..self.units.len() {
            let u = self.units[i].clone();
            let due = (self.now / 100 + 7 * i as u64).is_multiple_of(100);
            let fresh = !self.dir.held.contains_key(&key(u.host, u.session));
            if !(u.on && u.announces && (due || fresh) && (self.quiet || !self.rng.one_in(4))) {
                continue;
            }
            let (info, second) = (Self::info(&u), Self::second(&u));
            let k = key(u.host, u.session);
            let now = self.now;
            match self.dir.held.get_mut(&k) {
                Some((held, _, last)) if *held == info => *last = now,
                _ => {
                    self.dir.held.insert(k.clone(), (info.clone(), now, now));
                    self.note(format!(
                        "heard {} at {} from {}",
                        info.name, info.destination, u.host
                    ));
                    let acts = self.r.found(
                        now,
                        Sighting {
                            stream: info,
                            key: k,
                            heard_from: Some(host(u.host)),
                            second,
                            addresses: Vec::new(),
                        },
                    );
                    self.apply(acts);
                }
            }
        }
        let old: Vec<String> = self
            .dir
            .held
            .iter()
            .filter(|(_, (_, _, last))| self.now - last > 300_000)
            .map(|(k, _)| k.clone())
            .collect();
        for k in old {
            self.dir.held.remove(&k);
            self.note(format!("timed out {k}"));
            let acts = self.r.lost(self.now, &k);
            self.apply(acts);
        }
        // DNS-SD, right about who is where.
        if self.now.is_multiple_of(1_000) {
            let devices = self
                .units
                .iter()
                .filter(|u| u.on)
                .map(|u| (host(u.host), Some(u.device.clone())))
                .collect();
            self.r.set_devices(devices);
        }
        self.receive();
        let acts = self.r.tick(self.now);
        self.apply(acts);
        self.check();
    }

    fn receive(&mut self) {
        if self.s.paths[0].at.is_none() {
            return;
        }
        let looks = self.now >= self.s.looked + 1_000 || self.s.look == 0;
        for p in 0..2 {
            // Units heard on the first path, none of them taken: the second is not opened for one
            // of them, nor for one that no announcement gives.
            let first_at = self.s.paths[0].at.as_ref().map(|(at, _)| *at);
            let on_first: Vec<usize> = (0..self.units.len())
                .filter(|i| {
                    Self::sends(&self.units[*i], 0).is_some_and(|(to, _)| Some(to) == first_at)
                })
                .collect();
            // Once a session runs, a path it does not receive opens for its stream alone.
            let started = self.s.paths.iter().any(|p| p.from.is_some());
            // The unit that the other path plays now.
            let one = &self.s.paths[1 - p];
            let twin = one.sender.filter(|_| one.last_packet == Some(self.now));
            let path = &mut self.s.paths[p];
            let Some((at, from)) = path.at.clone() else {
                continue;
            };
            let sending: Vec<(usize, Ipv4Addr)> = self
                .units
                .iter()
                .enumerate()
                .filter_map(|(i, u)| Some((i, Self::sends(u, p).filter(|(to, _)| *to == at)?.1)))
                .collect();
            // While the other path plays, this one carries the same stream (the same RTP
            // packets) or is closed.
            if let Some(twin) = twin.filter(|_| path.last_packet != Some(self.now - 100)) {
                let others: &[Ipv4Addr] = match &from {
                    TakeFrom::Find { others, .. } => others,
                    TakeFrom::Only(_) | TakeFrom::Paired => &[],
                };
                let its = sending.iter().find(|(i, _)| *i == twin).map(|(_, a)| *a);
                path.from = its.filter(|a| !others.contains(a));
            } else if let (None, false, TakeFrom::Find { own, others }) =
                (path.from, started, &from)
            {
                for (_, a) in &sending {
                    if !path.listened.contains(a) {
                        path.listened.push(*a);
                        path.first.get_or_insert(self.now);
                    }
                }
                let listened = path.first.is_some_and(|t| self.now - t >= LISTEN_MS);
                path.from = choose_sender(&path.listened, own, others, listened).filter(|a| {
                    let its = sending.iter().find(|(_, b)| a == b).map(|(i, _)| *i);
                    let theirs = its.is_some_and(|i| on_first.contains(&i));
                    p == 0 || on_first.is_empty() || (own.contains(a) && !theirs)
                });
            }
            let taken = sending.iter().find(|(_, a)| path.from == Some(*a));
            if let Some((i, _)) = taken {
                if path.sender != Some(*i) {
                    self.log.push(format!(
                        "{:>7} path {}: packets of unit {i} ({})",
                        self.now,
                        p + 1,
                        NAMES[self.units[*i].name]
                    ));
                }
                path.sender = Some(*i);
                path.last_packet = Some(self.now);
            }
            if looks {
                path.seen = sending.iter().map(|(_, a)| *a).collect();
            }
        }
        if looks {
            self.s.look += 1;
            self.s.looked = self.now;
        }
        let paths = &self.s.paths;
        let age = paths.iter().filter_map(|p| p.last_packet).max();
        let mut report = playing();
        report.packet_age_ms = age.map(|t| self.now - t);
        report.playing = age.is_some();
        report.senders = Senders {
            look: self.s.look,
            paths: [0, 1].map(|p| paths[p].seen.clone()),
        };
        report.from = [0, 1].map(|p| paths[p].from);
        if paths[1].at.is_some() {
            report.second_path = SecondPath::Played {
                paths: [0, 1].map(|p| match paths[p].last_packet {
                    Some(t) if t == self.now => PathState::Active,
                    _ => PathState::Silent,
                }),
            };
        }
        let acts = self.r.report(self.now, 1, report);
        self.apply(acts);
    }

    fn check(&mut self) {
        let heard = [0, 1].map(|p| {
            let path = &self.s.paths[p];
            path.sender.filter(|_| path.last_packet == Some(self.now))
        });
        if let [Some(a), Some(b)] = heard {
            self.both_ms += 100;
            assert!(
                a == b,
                "units {a} and {b} are played as one stream:\n{}",
                self.log.join("\n")
            );
        }
        for u in heard.into_iter().flatten().map(|i| &self.units[i]) {
            if u.name == 0 {
                self.own_ms += 100;
                return;
            }
            let Some((_, told, _)) = self.dir.held.get(&key(u.host, u.session)) else {
                continue; // nothing announced says whose it is
            };
            panic!(
                "{} is played as {} though announced since {told}:\n{}",
                NAMES[u.name],
                NAMES[0],
                self.log.join("\n")
            );
        }
    }
}

#[test]
fn audio_announced_under_another_name_is_never_played_whatever_happens() {
    // By hand, more of them, from another start for several runs side by side:
    // WHOSE_FROM=1001 WHOSE_SEEDS=1000 cargo test --release -p anyway-route-core whose
    let given = |name| std::env::var(name).ok().and_then(|n| n.parse::<u64>().ok());
    let first = given("WHOSE_FROM").unwrap_or(1);
    let seeds = given("WHOSE_SEEDS").unwrap_or(40);
    let (mut own, mut both) = (0, 0);
    for seed in first..first + seeds {
        let mut w = World::new(seed);
        for _ in 0..12_000 {
            w.step();
        }
        // The network settles with one unit of the name, announced: it is played, at the latest
        // once the announcements of those gone without a word have timed out (with three
        // addresses under one name, rule 6 stays with the stored one until then).
        for u in &mut w.units {
            u.on = false;
        }
        let u = &mut w.units[0];
        (u.on, u.announces, u.name, u.host, u.session) = (true, true, 0, 250, 999_999);
        w.note("settled".into());
        let from = w.now;
        w.quiet = true;
        let before = w.own_ms;
        while w.now < from + 380_000 {
            w.step();
        }
        assert!(
            w.own_ms > before + 40_000,
            "seed {seed}: not played:\n{}",
            w.log.join("\n")
        );
        own += w.own_ms;
        both += w.both_ms;
    }
    assert!(own > 0 && both > 0, "{own} {both}");
}

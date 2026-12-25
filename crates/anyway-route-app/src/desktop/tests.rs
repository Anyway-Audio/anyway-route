// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

use super::*;

#[test]
fn what_a_person_types_is_an_address_or_a_name_or_is_refused_in_words() {
    let ok = |t: &str| address(t).unwrap();
    assert_eq!(ok(" 192.0.2.10 "), "192.0.2.10:65000");
    assert_eq!(ok("192.0.2.10:65001"), "192.0.2.10:65001");
    assert_eq!(ok("2001:db8::1"), "[2001:db8::1]:65000");
    assert_eq!(ok("[2001:db8::1]"), "[2001:db8::1]:65000");
    assert_eq!(ok("[2001:db8::1]:65001"), "[2001:db8::1]:65001");
    assert_eq!(ok("console.example"), "console.example:65000");
    assert_eq!(ok("console:65001"), "console:65001");
    for bad in [
        "",
        "  ",
        "192.0.2",
        "192.0.2.300",
        "192.0.2.10:0",
        "192.0.2.10:x",
        "http://192.0.2.10/",
        "a b",
        ":65000",
    ] {
        let why = address(bad).unwrap_err();
        assert!(why.ends_with("for example 192.0.2.10"), "{bad}: {why}");
    }
}

#[test]
fn an_engines_page_is_at_the_address_connected_to_whatever_it_says() {
    let at = |s: &str| s.parse().unwrap();
    let v4 = at("192.0.2.10:65000");
    let url = |said: &str| page_url(v4, said);
    assert_eq!(
        url("http://198.51.100.1:8080/evil"),
        Some("http://192.0.2.10:8080/".into())
    );
    assert_eq!(
        url("http://192.0.2.10/"),
        Some("http://192.0.2.10:80/".into())
    );
    assert_eq!(
        url("http://[2001:db8::2]/"),
        Some("http://192.0.2.10:80/".into())
    );
    for none in [
        "",
        "https://192.0.2.10:8443/",
        "javascript:alert(1)",
        "http://x:0/",
        "http://x:y/",
    ] {
        assert_eq!(url(none), None, "{none}");
    }
    let page = "http://x:8080/";
    assert_eq!(
        page_url(at("[2001:db8::1]:65000"), page),
        Some("http://[2001:db8::1]:8080/".into())
    );
    assert_eq!(
        page_url(at("[::ffff:192.0.2.10]:65000"), page),
        Some("http://192.0.2.10:8080/".into())
    );
    assert_eq!(page_url(at("[fe80::1%4]:65000"), page), None);
}

#[test]
fn one_with_no_device_id_is_known_by_address_and_name_together() {
    let a = known_by(None, "192.0.2.10:65000", "Amp");
    assert_ne!(a, known_by(None, "192.0.2.11:65000", "Amp"));
    assert_ne!(a, known_by(None, "192.0.2.10:65000", "Desk"));
    let id = known_by(Some([7; 16]), "192.0.2.10:65000", "Amp");
    assert_eq!(id, known_by(Some([7; 16]), "192.0.2.11:65000", "Desk"));
}

/// What [`Inside`] makes of what is seen, with no network: the engines are given.
struct Bench {
    inside: Inside,
    now: u64,
    dir: PathBuf,
    _runtime: tokio::runtime::Runtime,
}

/// An engine that answers: at 192.0.2.`at`, with device ID `aid` (0: none), number `n` (0: none).
fn up(at: u8, aid: u8, name: &str, conn: u64, n: u8) -> Watched {
    let id = format!("192.0.2.{at}:65000");
    let of = |b: u8| (b != 0).then_some([b; 16]);
    Watched {
        at: id.parse().ok(),
        id,
        aid: of(aid),
        name: name.into(),
        own: false,
        engine: Some(true),
        up: true,
        instance: of(n),
        conn,
        page: "http://192.0.2.1:8080/".into(),
        attention: false,
        failed: Vec::new(),
        warned: Vec::new(),
        other: None,
    }
}

fn bench_in(dir: PathBuf) -> Bench {
    let runtime = tokio::runtime::Runtime::new().unwrap();
    std::fs::create_dir_all(&dir).unwrap();
    let shared = Arc::new(Shared {
        post: Mutex::default(),
        wake: Condvar::new(),
        shown: Mutex::new(Arc::new(nothing())),
        notices: Mutex::default(),
    });
    let control = Control::new(runtime.handle().clone(), Arc::new(|| {}));
    let disk::Found { disk, gap, chosen } = Disk::open(&dir, 0);
    let clock = crate::words::tests::utc();
    let handle = runtime.handle().clone();
    Bench {
        inside: Inside::new(control, disk, gap, chosen, clock, shared, handle),
        now: 1_000,
        dir,
        _runtime: runtime,
    }
}

fn bench(tag: &str) -> Bench {
    let dir = std::env::temp_dir().join(format!("anyway-bench-{}-{tag}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    bench_in(dir)
}

impl Bench {
    /// A second later this is seen.
    fn see(&mut self, all: &[Watched]) -> Shown {
        self.now += 1_000;
        let wall = crate::words::tests::NOW * 1_000 + self.now;
        self.inside.gather(all.to_vec(), self.now, wall, &[]);
        self.inside.shown(wall / 1_000, true, &[])
    }

    fn row(&self) -> Option<String> {
        self.inside.chosen.as_ref().map(|c| c.row.clone())
    }

    fn choose(&mut self, s: &Shown, name: &str) {
        let e = s.engines.iter().find(|e| e.name == name).unwrap();
        self.inside.choose_id(&e.id);
    }

    /// Started again, with what is on the disk.
    fn again(mut self) -> Bench {
        let dir = self.dir.clone();
        self.inside.disk.end();
        drop(self);
        bench_in(dir)
    }
}

fn names(s: &Shown) -> Vec<(&str, &str)> {
    s.engines
        .iter()
        .map(|e| (e.name.as_str(), e.state.as_str()))
        .collect()
}

/// What the window is on: the row; None while it says something.
fn on(b: &Bench) -> Option<String> {
    b.inside.page.as_ref().map(|(row, _)| row.clone())
}

fn offer(s: &Shown) -> Option<String> {
    match &s.view {
        View::Say { offer, .. } => offer.as_ref().map(|(id, _)| id.clone()),
        View::Page { .. } => None,
    }
}

/// Two engines from one image, with names of their own (finding 1): each stays itself whoever
/// is connected first, and the window stays with the one chosen.
#[test]
fn a_clone_with_another_name_never_takes_the_window() {
    for (a, b) in [(1, 2), (2, 1)] {
        let mut bench = bench(&format!("clone-{a}"));
        let (desk, lobby) = (up(10, 7, "Desk", a, 1), up(11, 7, "Lobby", b, 2));
        let s = bench.see(&[desk.clone(), lobby.clone()]);
        let said = [
            ("Desk", "Lobby at 192.0.2.11 states the same device ID"),
            ("Lobby", "Desk at 192.0.2.10 states the same device ID"),
        ];
        assert_eq!(names(&s), said);
        assert!(s.engines.iter().all(|e| !e.ok));
        let ids: Vec<String> = s.engines.iter().map(|e| e.id.clone()).collect();
        assert_ne!(ids[0], ids[1]);
        bench.choose(&s, "Lobby");
        for _ in 0..5 {
            let s = bench.see(&[desk.clone(), lobby.clone()]);
            assert_eq!(s.title, "Lobby");
            assert_eq!(on(&bench).as_deref(), Some("192.0.2.11:65000"));
            assert_eq!(
                s.engines.iter().map(|e| e.id.clone()).collect::<Vec<_>>(),
                ids
            );
        }
        // The one chosen goes: the other is offered, not opened.
        let s = bench.see(std::slice::from_ref(&desk));
        assert_eq!((s.title.as_str(), on(&bench)), ("Lobby", None));
        assert_eq!(offer(&s).as_ref(), Some(&ids[0]));
        // Started again while it is off: still not.
        let mut bench = bench.again();
        let s = bench.see(std::slice::from_ref(&desk));
        assert_eq!((s.title.as_str(), on(&bench)), ("Lobby", None));
        assert!(offer(&s).is_some());
        assert_eq!(bench.row().as_deref(), Some("192.0.2.11:65000"));
        // And it is back.
        bench.see(&[desk.clone(), up(11, 7, "Lobby", 9, 3)]);
        assert_eq!(on(&bench).as_deref(), Some("192.0.2.11:65000"));
    }
}

/// The same with one name (finding 2), whether they say a number or, older, none.
#[test]
fn a_clone_with_the_same_name_is_not_shown_in_its_place() {
    for (tag, n) in [("numbers", [1, 2]), ("none", [0, 0])] {
        let mut b = bench(tag);
        let both = [up(10, 7, "Route", 1, n[0]), up(11, 7, "Route", 2, n[1])];
        let s = b.see(&both);
        assert_eq!(s.engines.len(), 2, "{tag}");
        assert!(s
            .engines
            .iter()
            .all(|e| e.state.contains("states the same device ID")));
        b.inside.choose_id(&s.engines[0].id);
        b.see(&both);
        let was = on(&b).unwrap();
        let other: Vec<Watched> = both.iter().filter(|w| w.id != was).cloned().collect();
        let s = b.see(&other);
        assert_eq!(on(&b), None, "{tag}");
        assert!(offer(&s).is_some());
        assert_eq!(s.summary, "2 engines, 1 does not answer");
    }
}

/// One engine on Wi-Fi and cable (finding 3): one number at both. Renamed, it says so on one
/// connection a moment before the other; the cable is pulled, and the window goes on.
#[test]
fn one_engine_at_two_addresses_is_one_and_followed() {
    let mut b = bench("two-ways");
    let s = b.see(&[up(10, 7, "Route", 1, 5), up(11, 7, "Route", 2, 5)]);
    assert_eq!(names(&s), [("Route", "ok")]);
    let id = s.engines[0].id.clone();
    b.inside.choose_id(&id);
    let s = b.see(&[up(10, 7, "Desk", 1, 5), up(11, 7, "Route", 2, 5)]);
    assert_eq!(s.engines.len(), 1);
    let s = b.see(&[up(10, 7, "Desk", 1, 5), up(11, 7, "Desk", 2, 5)]);
    assert_eq!(names(&s), [("Desk", "ok")]);
    let was = on(&b).unwrap();
    let left = if was.contains(".10:") {
        up(11, 7, "Desk", 2, 5)
    } else {
        up(10, 7, "Desk", 1, 5)
    };
    let s = b.see(std::slice::from_ref(&left));
    assert_eq!((names(&s), on(&b)), (vec![("Desk", "ok")], Some(left.id)));
    assert_eq!(s.engines[0].id, id);
}

/// Its address changed while it ran: followed, no question. Started again at another: offered.
#[test]
fn a_new_address_is_followed_by_the_number_alone() {
    let mut b = bench("moved");
    let s = b.see(&[up(10, 7, "Desk", 1, 5)]);
    b.inside.choose_id(&s.engines[0].id);
    b.see(&[up(10, 7, "Desk", 1, 5)]);
    b.see(&[]);
    let s = b.see(&[up(20, 7, "Desk", 2, 5)]);
    assert_eq!(on(&b).as_deref(), Some("192.0.2.20:65000"));
    assert_eq!(names(&s), [("Desk", "ok")]);
    // Started again: another number, at the same address goes on as before.
    b.see(&[]);
    b.see(&[up(20, 7, "Desk", 3, 6)]);
    assert_eq!(on(&b).as_deref(), Some("192.0.2.20:65000"));
    // At a new one it is offered, and one press takes it.
    b.see(&[]);
    let s = b.see(&[up(30, 7, "Desk", 4, 8)]);
    assert_eq!((names(&s), on(&b)), (vec![("Desk", "ok")], None));
    b.inside.choose_id(&offer(&s).unwrap());
    b.see(&[up(30, 7, "Desk", 4, 8)]);
    assert_eq!(on(&b).as_deref(), Some("192.0.2.30:65000"));
}

/// An engine that does not answer stays until a person forgets it.
#[test]
fn what_is_lost_stays_in_the_list_until_it_is_forgotten() {
    let mut b = bench("stays");
    b.see(&[
        up(10, 7, "Desk", 1, 1),
        up(11, 8, "Lobby", 2, 2),
        up(12, 9, "Amp", 3, 3),
    ]);
    b.see(&[up(10, 7, "Desk", 1, 1)]);
    b.now += 7 * 86_400_000;
    let s = b.see(&[up(10, 7, "Desk", 1, 1)]);
    assert_eq!(s.summary, "3 engines, 2 do not answer");
    b.inside.act(Act::ForgetLost);
    let s = b.see(&[up(10, 7, "Desk", 1, 1)]);
    assert_eq!(s.summary, "1 engine, well");
}

/// A device that says another ID and name at each connection, or on one, does not fill the list.
#[test]
fn a_device_that_is_always_another_fills_no_list() {
    let mut b = bench("hostile");
    for n in 1..=200u8 {
        b.see(&[up(10, n, &format!("Desk {n}"), 1, 0)]);
    }
    assert_eq!(b.see(&[]).engines.len(), 1, "on one connection it is one");
    for n in 1..=200u8 {
        b.see(&[up(10, n, &format!("Desk {n}"), 1_000 + u64::from(n), 0)]);
        b.see(&[]);
    }
    assert!(b.see(&[]).engines.len() <= LOST_AT_ONE + 1);
    // Many addresses: the most, and what went is said.
    let all = |k: u32| -> Vec<Watched> {
        let one = |n: u32| {
            let mut w = up(1, 0, &format!("E{k} {n}"), u64::from(k * 1_000 + n), 0);
            w.id = format!("198.51.{k}.{n}:65000");
            w.at = w.id.parse().ok();
            w
        };
        (0..200).map(one).collect()
    };
    for k in 0..5 {
        b.see(&all(k));
    }
    let s = b.see(&all(5));
    assert_eq!(s.engines.len(), LISTED_MOST);
    assert!(
        s.engines.iter().filter(|e| e.ok).count() == 200,
        "never one that answers"
    );
}

/// What the person typed and is no engine is called so.
#[test]
fn a_device_that_is_no_engine_is_called_so() {
    let mut b = bench("no-engine");
    b.inside.chosen = Some(Chosen {
        id: None,
        row: "192.0.2.10:65000".into(),
        place: "192.0.2.10:65000".into(),
        name: String::new(),
    });
    let mut amp = up(10, 0, "Amp", 1, 0);
    (amp.engine, amp.own) = (Some(false), true);
    let s = b.see(&[amp]);
    assert_eq!(s.engines, []);
    let View::Say { heading, .. } = &s.view else {
        panic!("{s:?}")
    };
    assert_eq!(heading, "Amp at 192.0.2.10 is no Anyway engine");
}

/// Two copies on one folder: the second reads what the first kept, keeps nothing, and says so.
#[test]
fn a_second_copy_reads_only_and_says_so() {
    let mut first = bench("second");
    let desk = up(10, 7, "Desk", 1, 1);
    let s = first.see(std::slice::from_ref(&desk));
    first.inside.choose_id(&s.engines[0].id);
    assert_eq!(first.see(std::slice::from_ref(&desk)).trouble, None);
    let file = first.dir.join(CHOSEN);
    let kept = || std::fs::read_to_string(&file).unwrap_or_default();
    while !kept().contains("192.0.2.10") {
        std::thread::sleep(Duration::from_millis(5));
    }
    let mut second = bench_in(first.dir.clone());
    let lobby = up(11, 8, "Lobby", 1, 2);
    let s = second.see(&[desk.clone(), lobby.clone()]);
    assert_eq!(
        (s.title.as_str(), s.trouble.as_deref()),
        ("Desk", Some(words::SECOND))
    );
    let id = s.engines[1].id.clone();
    second.inside.choose_id(&id);
    assert_eq!(second.see(&[desk, lobby]).title, "Lobby");
    second.inside.disk.end();
    assert!(kept().contains("192.0.2.10"), "{}", kept());
    // Once the first has ended, the next one keeps again.
    let dir = first.dir.clone();
    first.inside.disk.end();
    let mut third = bench_in(dir);
    assert_eq!(third.see(&[]).trouble, None);
}

/// Nobody else on the computer reads which engines there are.
#[cfg(unix)]
#[test]
fn what_is_kept_is_for_the_user_alone() {
    use std::os::unix::fs::PermissionsExt;
    let mut b = bench("private");
    let s = b.see(&[up(10, 7, "Desk", 1, 1)]);
    b.inside.choose_id(&s.engines[0].id);
    b.inside
        .disk
        .events(vec![gap_event(awake::Gap { from: 1, to: 2 }, "x")]);
    b.inside.disk.end();
    let mut seen = 0;
    for f in std::fs::read_dir(&b.dir).unwrap() {
        let f = f.unwrap();
        let mode = f.metadata().unwrap().permissions().mode();
        assert_eq!(mode & 0o077, 0, "{f:?} {mode:o}");
        seen += 1;
    }
    assert!(seen >= 4, "{seen}");
    let new = b.dir.join("made");
    make(&new).unwrap();
    assert_eq!(
        std::fs::metadata(new).unwrap().permissions().mode() & 0o077,
        0
    );
}

/// Two of one image; the one chosen is off and the other gets its address (review n4).
#[test]
fn a_clone_that_gets_the_address_of_the_one_chosen_is_only_offered() {
    let mut b = bench("n4");
    let s = b.see(&[up(10, 7, "Desk", 1, 1), up(11, 7, "Lobby", 2, 2)]);
    b.choose(&s, "Desk");
    b.see(&[up(10, 7, "Desk", 1, 1), up(11, 7, "Lobby", 2, 2)]);
    b.see(&[]);
    let s = b.see(&[up(10, 7, "Lobby", 3, 2)]);
    assert_eq!((s.title.as_str(), on(&b)), ("Desk", None));
    let lobby = s.engines.iter().find(|e| e.name == "Lobby").unwrap();
    assert_eq!(offer(&s).as_ref(), Some(&lobby.id));
    assert_eq!(s.engines.len(), 2);
}

/// The list full of lost ones from ports of one address (review n7).
#[test]
fn one_address_with_many_ports_pushes_nobody_out() {
    let mut b = bench("n7");
    let s = b.see(&[up(10, 7, "Desk", 1, 1), up(11, 8, "Amp", 2, 2)]);
    b.choose(&s, "Desk");
    b.see(&[]);
    for k in 0..150u32 {
        let one = |i| {
            let mut w = up(66, 0, &format!("X{k} {i}"), u64::from(10 + k * 4 + i), 0);
            w.id = format!("192.0.2.66:{}", 1_000 + k * 4 + i);
            w.at = w.id.parse().ok();
            w
        };
        let four: Vec<Watched> = (0..4).map(one).collect();
        b.see(&four);
    }
    let s = b.see(&[]);
    let has = |n: &str| s.engines.iter().any(|e| e.name == n);
    assert!(has("Desk"), "the chosen one");
    assert!(has("Amp"), "a real one that is lost");
}

/// Desk went to another address, and the person types it (review n8). No engine says a number.
#[test]
fn a_new_address_typed_for_an_engine_that_is_listed_leaves_no_ghost() {
    let mut b = bench("n8");
    b.see(&[up(10, 7, "Desk", 1, 0)]);
    b.see(&[]);
    let mut typed = up(20, 0, "", 0, 0);
    (typed.up, typed.own, typed.engine) = (false, true, None);
    b.see(std::slice::from_ref(&typed));
    let mut there = up(20, 7, "Desk", 2, 0);
    there.own = true;
    let s = b.see(std::slice::from_ref(&there));
    assert_eq!(names(&s), [("Desk", "ok")]);
    assert!(!s.problem, "{}", s.summary);
}

// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

use super::*;

mod random;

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

impl Drop for Bench {
    fn drop(&mut self) {
        self.inside.disk.end();
        if !self.stays {
            let _ = std::fs::remove_dir_all(&self.dir);
        }
    }
}

/// What [`Inside`] makes of what is seen, with no network: the engines are given.
struct Bench {
    inside: Inside,
    now: u64,
    dir: PathBuf,
    /// Its folder is another's too.
    stays: bool,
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
        old: None,
        instance: of(n),
        conn,
        // No page: nothing is asked for on a network.
        page: String::new(),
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
    control.hold_to_loopback();
    let disk::Found {
        disk, gap, chosen, ..
    } = Disk::open(&dir, 0).unwrap();
    let clock = crate::words::tests::utc();
    let handle = runtime.handle().clone();
    let mut inside = Inside::new(control, disk, gap, chosen, clock, shared, handle);
    inside.watch = Watch::new(0);
    Bench {
        inside,
        now: 1_000,
        dir,
        stays: false,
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
        self.stays = true;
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
        // Without a number it may be one engine at two addresses: said once.
        let said = s.engines.iter().filter(|e| !e.ok);
        let said: Vec<&str> = said.map(|e| e.state.as_str()).collect();
        let sure = "Route at 192.0.2.10 states the same device ID";
        match n {
            [0, 0] => assert_eq!(
                said,
                ["states the device ID of Route at 192.0.2.10: the same engine at another address, or a second one"]
            ),
            _ => assert!(said.len() == 2 && said.contains(&sure), "{said:?}"),
        }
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
    let gone = |s: &Shown| {
        let lost = s.engines.iter().filter(|e| !e.answers);
        lost.map(|e| e.id.clone()).collect::<Vec<_>>()
    };
    b.inside.act(Act::ForgetLost(gone(&s)));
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
    assert_eq!(s.brief, Some(words::SECOND_BRIEF));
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

/// The address of one saved, which does not answer or not as itself.
fn down(at: u8, aid: u8, name: &str) -> Watched {
    let mut w = up(at, aid, name, 0, 0);
    (w.up, w.own, w.at, w.engine) = (false, true, None, None);
    w
}

/// Started while the engine chosen is off and a clone has its address (its number is not known any
/// more): the name tells them apart.
#[test]
fn a_clone_at_the_address_of_the_one_chosen_is_not_opened_after_a_start() {
    let mut b = bench("clone-start");
    let s = b.see(&[up(10, 7, "Desk", 1, 1)]);
    b.choose(&s, "Desk");
    b.see(&[up(10, 7, "Desk", 1, 1)]);
    let mut b = b.again();
    let s = b.see(&[down(10, 7, "Desk")]);
    assert_eq!(names(&s), [("Desk", words::NOT_YET)]);
    let mut lobby = up(10, 7, "Lobby", 1, 2);
    lobby.own = true;
    let s = b.see(std::slice::from_ref(&lobby));
    assert_eq!((s.title.as_str(), on(&b)), ("Desk", None));
    assert!(offer(&s).is_some());
    // Desk has not answered since the start, and its ID answers where it was: no ghost of it.
    assert_eq!(names(&s), [("Lobby", "ok")]);
    assert!(!s.problem);
}

/// A clone has the address of one that is lost, and the person lets go of that one: the address
/// stays saved, for the clone.
#[test]
fn to_forget_one_takes_no_address_from_another() {
    let mut b = bench("address");
    b.see(&[up(10, 7, "Desk", 1, 1)]);
    b.see(&[]);
    let mut lobby = up(10, 7, "Lobby", 2, 2);
    lobby.own = true;
    let s = b.see(std::slice::from_ref(&lobby));
    assert_eq!(s.summary, "2 engines, 1 does not answer");
    let control = b.inside.control.clone();
    control.add("192.0.2.10:65000");
    b.inside.forget(&s.engines[0].id);
    assert!(control.saved_as("192.0.2.10:65000").is_some());
    let s = b.see(&[lobby]);
    assert_eq!(names(&s), [("Lobby", "ok")]);
}

/// The one chosen was renamed while the app was closed, and the person takes the offer (review
/// n9): one engine, in the window, after another start too.
#[test]
fn one_renamed_while_the_app_was_closed_is_taken_by_one_press() {
    let mut b = bench("n9");
    let s = b.see(&[up(10, 7, "Desk", 1, 1)]);
    b.choose(&s, "Desk");
    b.see(&[up(10, 7, "Desk", 1, 1)]);
    let mut b = b.again();
    b.see(&[down(10, 7, "Desk")]);
    let mut w = up(10, 7, "Stage", 1, 2);
    w.own = true;
    let s = b.see(std::slice::from_ref(&w));
    b.inside.choose_id(&offer(&s).unwrap());
    let s = b.see(std::slice::from_ref(&w));
    assert_eq!((names(&s), on(&b).is_some()), (vec![("Stage", "ok")], true));
    let mut b = b.again();
    // The list still has its old name.
    b.see(&[down(10, 7, "Desk")]);
    let s = b.see(&[w]);
    assert_eq!((names(&s), on(&b).is_some()), (vec![("Stage", "ok")], true));
}

/// Taken in the place of one that is gone: that one goes from the list by the same press, unless
/// the two are known to be two.
#[test]
fn what_is_taken_in_the_place_of_another_leaves_no_ghost_of_it() {
    // Another ID at the address: the mirror says who, and nothing else of it.
    let mut b = bench("taken-other");
    let mut desk = up(10, 7, "Desk", 1, 1);
    desk.own = true;
    let s = b.see(std::slice::from_ref(&desk));
    b.choose(&s, "Desk");
    b.see(std::slice::from_ref(&desk));
    let mut w = down(10, 7, "Desk");
    let (aid, name) = (Some([8; 16]), "Lobby".to_string());
    w.other = Some(control::Other {
        aid,
        name,
        first: false,
    });
    b.see(&[w]);
    b.inside.taken_at("192.0.2.10:65000");
    let mut lobby = up(10, 8, "Lobby", 2, 2);
    lobby.own = true;
    let s = b.see(&[lobby]);
    assert_eq!((names(&s), on(&b).is_some()), (vec![("Lobby", "ok")], true));
    // One ID, another name; seen elsewhere before, or not.
    for known in [false, true] {
        let mut b = bench(&format!("taken-{known}"));
        let mut both = vec![up(10, 7, "Desk", 1, 1)];
        if known {
            both.push(up(11, 7, "Lobby", 2, 2));
        }
        let s = b.see(&both);
        b.choose(&s, "Desk");
        b.see(&both);
        b.see(&[]);
        let lobby = up(10, 7, "Lobby", 3, 2);
        let s = b.see(std::slice::from_ref(&lobby));
        b.inside.choose_id(&offer(&s).unwrap());
        let s = b.see(&[lobby]);
        assert_eq!(s.engines.len(), if known { 2 } else { 1 }, "{known}");
        assert!(on(&b).is_some());
    }
}

/// The engine chosen goes to a new address, and a clone of its name gets the old one, at once.
#[test]
fn the_window_goes_with_the_engine_and_not_with_its_address() {
    let mut b = bench("swap");
    let s = b.see(&[up(10, 7, "Route", 1, 1)]);
    b.choose(&s, "Route");
    b.see(&[up(10, 7, "Route", 1, 1)]);
    for all in [
        [up(10, 7, "Route", 2, 2), up(20, 7, "Route", 3, 1)],
        [up(20, 7, "Route", 3, 1), up(10, 7, "Route", 2, 2)],
    ] {
        b.see(&all);
        assert_eq!(on(&b).as_deref(), Some("192.0.2.20:65000"));
    }
}

/// One that was renamed while the app was closed is that one still, unless it is the one chosen.
#[test]
fn one_renamed_while_the_app_was_closed_is_listed_once() {
    let mut b = bench("renamed-closed");
    b.see(&[down(10, 7, "Desk")]);
    let mut w = up(10, 7, "Stage", 1, 1);
    w.own = true;
    assert_eq!(names(&b.see(&[w])), [("Stage", "ok")]);
}

/// Typed by its name and found by its address: one engine, reached at one place.
#[test]
fn one_engine_reached_twice_at_one_address_is_one() {
    for aid in [7, 0] {
        let mut b = bench(&format!("reached-{aid}"));
        let mut typed = up(10, aid, "Desk", 1, 0);
        typed.id = "desk.example:65000".into();
        let s = b.see(&[typed, up(10, aid, "Desk", 2, 0)]);
        assert_eq!(names(&s), [("Desk", "ok")]);
    }
}

/// What is typed and turns out to be no engine leaves no row that waits for it for ever.
#[test]
fn a_device_that_turns_out_to_be_no_engine_leaves_no_ghost() {
    let mut b = bench("no-engine-later");
    let mut typed = down(10, 0, "");
    assert_eq!(b.see(std::slice::from_ref(&typed)).engines.len(), 1);
    (typed.engine, typed.up, typed.name) = (Some(false), true, "Amp".into());
    let s = b.see(&[typed]);
    assert_eq!(s.engines, []);
    assert!(!s.problem);
}

/// An address nobody has answered at yet, chosen in the list: whoever answers is meant.
#[test]
fn a_blank_row_that_is_chosen_waits_for_whoever_answers() {
    let mut b = bench("blank");
    let s = b.see(&[down(10, 0, "")]);
    b.inside.choose_id(&s.engines[0].id);
    b.see(&[up(10, 7, "Desk", 1, 1)]);
    assert_eq!(on(&b).as_deref(), Some("192.0.2.10:65000"));
}

/// One saved that never answered, and the first who does: not "another".
#[test]
fn the_first_to_answer_is_not_called_another() {
    let mut b = bench("first");
    let s = b.see(&[down(10, 0, "")]);
    b.inside.choose_id(&s.engines[0].id);
    let heading = |b: &mut Bench, first| {
        let mut w = down(10, 0, "");
        let (aid, name) = (Some([7; 16]), "Desk".to_string());
        w.other = Some(control::Other { aid, name, first });
        let s = b.see(&[w]);
        assert!(offer(&s).is_some());
        match s.view {
            View::Say { heading, .. } => heading,
            View::Page { .. } => panic!("a page"),
        }
    };
    assert_eq!(heading(&mut b, true), "Desk answers at 192.0.2.10:65000");
    assert_eq!(
        heading(&mut b, false),
        "Another device answers at 192.0.2.10:65000"
    );
}

/// Those the person was shown are let go of: not one that answers by now, nor one lost since.
#[test]
fn only_those_that_were_shown_as_lost_are_forgotten() {
    let mut b = bench("asked");
    let (one, two, three) = (
        up(10, 1, "One", 1, 1),
        up(11, 2, "Two", 2, 2),
        up(12, 3, "Three", 3, 3),
    );
    b.see(&[one.clone(), two, three.clone()]);
    let s = b.see(std::slice::from_ref(&three));
    let asked = s.engines.iter().filter(|e| !e.answers);
    let asked = asked.map(|e| e.id.clone()).collect();
    // One is back and Three is gone while the question is open.
    b.see(std::slice::from_ref(&one));
    b.inside.act(Act::ForgetLost(asked));
    let s = b.see(&[one]);
    let left: Vec<&str> = s.engines.iter().map(|e| e.name.as_str()).collect();
    assert_eq!(left, ["One", "Three"]);
}

/// A loss is told before its row may go, whatever fills the list meanwhile.
#[test]
fn a_loss_that_is_not_told_yet_keeps_its_row() {
    let mut b = bench("untold");
    let wall = crate::words::tests::NOW * 1_000;
    let look = |b: &mut Bench, all: Vec<Watched>| {
        b.now += 500;
        b.inside.look_at(b.now, wall + b.now, true, all, &[]);
        std::mem::take(&mut *lock(&b.inside.shared.notices))
    };
    // Six devices at one address, one of them real, which go one after the other.
    let at = |port: u16, name: &str| {
        let mut w = up(10, 0, name, u64::from(port), 0);
        w.id = format!("192.0.2.10:{port}");
        w.at = w.id.parse().ok();
        w
    };
    let mut all: Vec<Watched> = (1..=6).map(|n| at(n, &format!("E{n}"))).collect();
    all.push(up(11, 9, "Stays", 99, 9));
    look(&mut b, all.clone());
    let mut told = Vec::new();
    for _ in 0..6 {
        all.remove(0);
        told.extend(look(&mut b, all.clone()));
    }
    for _ in 0..20 {
        told.extend(look(&mut b, all.clone()));
    }
    let titles: Vec<&str> = told.iter().map(|t| t.title.as_str()).collect();
    assert_eq!(titles, ["5 engines do not answer", "E6 does not answer"]);
    assert_eq!(lock(&b.inside.shared.shown).engines.len(), LOST_AT_ONE + 1);
}

/// While the engine chosen is off, a clone of its name comes up elsewhere and is taken for it, as
/// nobody can tell. Then the one chosen is back where it was: the window goes back to it.
#[test]
fn the_one_chosen_is_back_in_the_window_though_a_clone_was_taken_for_it() {
    let mut b = bench("back");
    let s = b.see(&[up(10, 7, "Route", 1, 0)]);
    b.choose(&s, "Route");
    b.see(&[up(10, 7, "Route", 1, 0)]);
    b.see(&[]);
    let clone = up(20, 7, "Route", 2, 2);
    let s = b.see(std::slice::from_ref(&clone));
    assert_eq!((s.engines.len(), on(&b)), (1, None));
    assert!(offer(&s).is_some());
    let s = b.see(&[clone, up(10, 7, "Route", 3, 0)]);
    assert_eq!(s.engines.len(), 2);
    assert_eq!(on(&b).as_deref(), Some("192.0.2.10:65000"));
}

/// A clone that is known, with its number, gets the address of the one chosen, whose name it has:
/// offered.
#[test]
fn a_known_clone_of_the_same_name_is_not_opened_either() {
    let mut b = bench("known-clone");
    let both = [up(10, 7, "Route", 1, 1), up(11, 7, "Route", 2, 2)];
    let s = b.see(&both);
    b.inside.choose_id(&s.engines[0].id);
    b.see(&both);
    let was = on(&b).unwrap();
    b.see(&[]);
    let (at, n) = if was.contains(".10:") {
        (10, 2)
    } else {
        (11, 1)
    };
    let s = b.see(&[up(at, 7, "Route", 3, n)]);
    assert_eq!(on(&b), None);
    assert!(offer(&s).is_some());
}

/// The person saved it at two addresses, and takes another at one of them: it stays in the list for
/// the other.
#[test]
fn one_saved_at_another_address_too_stays_when_its_place_is_taken() {
    let mut b = bench("two-saved");
    let own = |mut w: Watched| {
        w.own = true;
        w
    };
    // At 12, and then at 10.
    let s = b.see(&[own(up(12, 7, "Desk", 1, 1))]);
    b.choose(&s, "Desk");
    b.see(&[own(up(12, 7, "Desk", 1, 1))]);
    b.see(&[down(12, 7, "Desk"), own(up(10, 7, "Desk", 2, 1))]);
    assert_eq!(on(&b).as_deref(), Some("192.0.2.10:65000"));
    let mut w = down(10, 7, "Desk");
    let (aid, name) = (Some([8; 16]), "Lobby".to_string());
    w.other = Some(control::Other {
        aid,
        name,
        first: false,
    });
    b.see(&[w, down(12, 7, "Desk")]);
    b.inside.taken_at("192.0.2.10:65000");
    let s = b.see(&[own(up(10, 8, "Lobby", 3, 3)), down(12, 7, "Desk")]);
    assert_eq!(s.summary, "2 engines, 1 does not answer");
    assert!(
        s.engines[0].state.starts_with("does not answer since"),
        "{s:?}"
    );
    assert_eq!(s.title, "Lobby");
}

/// Connected, and it answers nothing: neither "ok" nor gone. The window stays on it, and the
/// person's "forget those that do not answer" lets go of none that is connected.
#[test]
fn one_that_is_connected_and_does_not_answer_is_said_with_the_time_of_what_is_shown() {
    let mut b = bench("silent");
    let (desk, mut lobby) = (up(10, 7, "Desk", 1, 1), up(11, 8, "Lobby", 2, 2));
    let s = b.see(&[desk.clone(), lobby.clone()]);
    assert_eq!(names(&s), [("Desk", "ok"), ("Lobby", "ok")]);
    b.choose(&s, "Lobby");
    b.see(&[desk.clone(), lobby.clone()]);
    // A minute ago, by the steady clock.
    b.now += 120_000;
    let old = |b: &Bench, now_and_then| control::Old {
        good: b.now + 1_000 - 60_000,
        now_and_then,
    };
    lobby.old = Some(old(&b, false));
    let s = b.see(&[desk.clone(), lobby.clone()]);
    let said = [
        ("Desk", "ok"),
        ("Lobby", "Not answering. Shown as of 14:06."),
    ];
    assert_eq!(names(&s), said);
    assert_eq!(s.summary, "2 engines, 1 does not answer");
    assert!(s.problem && !s.engines[1].ok && s.engines[1].answers);
    assert_eq!(on(&b).as_deref(), Some("192.0.2.11:65000"));
    // Reached at another address too, where it answers: it does.
    let mut there = up(12, 8, "Lobby", 3, 2);
    there.own = true;
    let s = b.see(&[desk.clone(), lobby.clone(), there]);
    assert_eq!(names(&s), [("Desk", "ok"), ("Lobby", "ok")]);
    lobby.old = None;
    let s = b.see(&[desk, lobby]);
    assert_eq!(names(&s), [("Desk", "ok"), ("Lobby", "ok")]);
}

/// "Not answering" since 14:06, and then its connection goes: it has not answered since then, not
/// since the connection went.
#[test]
fn one_that_was_silent_before_it_was_lost_is_lost_since_then() {
    let mut b = bench("silent-lost");
    let mut desk = up(10, 7, "Desk", 1, 1);
    b.see(std::slice::from_ref(&desk));
    let good = b.now + 60_000;
    b.now += 900_000;
    let now_and_then = false;
    desk.old = Some(control::Old { good, now_and_then });
    let s = b.see(std::slice::from_ref(&desk));
    assert_eq!(names(&s), [("Desk", "Not answering. Shown as of 14:06.")]);
    let s = b.see(&[down(10, 7, "Desk")]);
    assert_eq!(names(&s), [("Desk", "does not answer since 14:06")]);
    // One that answered now and then was there until now.
    let mut b = bench("now-and-then-lost");
    b.see(std::slice::from_ref(&up(10, 7, "Desk", 1, 1)));
    let good = b.now;
    b.now += 60_000;
    let now_and_then = true;
    desk.old = Some(control::Old { good, now_and_then });
    let s = b.see(std::slice::from_ref(&desk));
    let state = "Answers only now and then. Shown as of 14:05.";
    assert_eq!(names(&s), [("Desk", state)]);
    assert_eq!(s.summary, "1 engine, 1 needs attention");
    let s = b.see(&[down(10, 7, "Desk")]);
    assert_eq!(names(&s), [("Desk", "does not answer since 14:06")]);
}

fn listed(s: &Shown) -> Vec<&str> {
    s.engines.iter().map(|e| e.listed.as_str()).collect()
}

/// Two engines on this computer, each with a state folder of its own, have the computer's name.
#[test]
fn two_of_one_name_on_this_computer_are_told_apart_by_their_ports() {
    let mut b = bench("one-name-here");
    let here = |port: u16, aid, conn| {
        let mut w = up(10, aid, "Desk", conn, aid);
        w.id = format!("127.0.0.1:{port}");
        w.at = w.id.parse().ok();
        w
    };
    let (one, two) = (here(65_000, 7, 1), here(65_010, 8, 2));
    let s = b.see(std::slice::from_ref(&one));
    assert_eq!(listed(&s), ["Desk (this computer)"]);
    let s = b.see(&[one.clone(), two.clone(), up(11, 9, "Lobby", 3, 9)]);
    assert_eq!(
        listed(&s),
        [
            "Desk (this computer, port 65000)",
            "Desk (this computer, port 65010)",
            "Lobby"
        ]
    );
    // The window says which of the two it is on.
    assert_eq!(s.title, "Desk (this computer, port 65000)");
    // One does not answer: still told apart.
    let s = b.see(std::slice::from_ref(&two));
    assert!(!s.engines[0].answers && s.engines[1].answers);
    assert_ne!(s.engines[0].listed, s.engines[1].listed);
}

#[test]
fn two_of_one_name_elsewhere_are_told_apart_by_their_addresses() {
    let mut b = bench("one-name-there");
    let s = b.see(&[up(10, 7, "Desk", 1, 1), up(11, 8, "Desk", 2, 2)]);
    assert_eq!(listed(&s), ["Desk (192.0.2.10)", "Desk (192.0.2.11)"]);
    let mut s = b.see(&[up(10, 7, "Desk", 1, 1), up(11, 8, "Lobby", 2, 2)]);
    s.engines.sort_by(|a, b| a.name.cmp(&b.name));
    assert_eq!(listed(&s), ["Desk", "Lobby"]);
}

/// A laptop that wakes for a moment now and then: the night is said, not the last moment of it.
#[test]
fn a_long_gap_is_not_hidden_by_a_short_one_and_a_short_one_is_said_for_an_hour() {
    const H: u64 = 3_600_000;
    let gap = |from: u64, to: u64| gap_event(awake::Gap { from, to }, words::GAP_ASLEEP);
    let (night, moment) = (gap(H, 8 * H), gap(9 * H, 9 * H + 60_000));
    let all = [moment.clone(), night.clone()];
    let said = |now| gap_said(all.iter(), now).cloned();
    assert_eq!(said(9 * H + 120_000), Some(night.clone()));
    assert_eq!(said(31 * H), Some(night));
    assert_eq!(said(33 * H), None);
    let one = |now| gap_said([&moment].into_iter(), now).cloned();
    assert_eq!(one(10 * H), Some(moment.clone()));
    assert_eq!(one(11 * H), None);
}

// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

use std::sync::atomic::{AtomicI64, AtomicU64, Ordering};
use std::time::Instant;

use anyway_route_core::line::name;

use super::*;

/// Clocks a test sets.
#[derive(Default)]
struct Hands {
    mono_ms: AtomicU64,
    /// How far the computer's clock is from the other.
    apart_ms: AtomicI64,
    slept_ms: Option<AtomicU64>,
}

const NEW_YEAR: i64 = 1_800_000_000_000;

impl Hands {
    fn new() -> Arc<Hands> {
        let h = Hands::default();
        h.apart_ms.store(NEW_YEAR, Ordering::Relaxed);
        Arc::new(h)
    }

    fn go(&self, ms: u64) {
        self.mono_ms.fetch_add(ms, Ordering::Relaxed);
    }
}

impl Time for Hands {
    fn now(&self) -> (u64, u64) {
        let mono = self.mono_ms.load(Ordering::Relaxed);
        let wall = mono as i64 + self.apart_ms.load(Ordering::Relaxed);
        (mono, wall as u64)
    }

    fn slept_ms(&self) -> Option<u64> {
        self.slept_ms.as_ref().map(|s| s.load(Ordering::Relaxed))
    }
}

struct Dir(PathBuf);

impl Dir {
    fn new(tag: &str) -> Dir {
        let d = std::env::temp_dir().join(format!("anyway-log-{}-{tag}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        Dir(d)
    }

    fn options(&self, time: &Arc<Hands>) -> Options {
        Options {
            folder: Some(self.0.clone()),
            state: Some(self.0.clone()),
            stem: "patch".into(),
            small: true,
            version: "9.9",
            boot: None,
            time: time.clone(),
            panics: |_| (),
        }
    }

    fn open(&self, time: &Arc<Hands>) -> Log {
        let (log, trouble) = Log::open(self.options(time));
        assert_eq!(trouble, None);
        log
    }

    fn text(&self) -> String {
        std::fs::read_to_string(names(&self.0, "patch").log).unwrap_or_default()
    }

    /// The texts of the entries, each of which must read as one.
    fn said(&self) -> Vec<String> {
        let text = self.text();
        let entries = text
            .lines()
            .map(|l| entry::read(l).expect(l).text.to_string());
        entries.collect()
    }
}

impl Drop for Dir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

const SOON: Duration = Duration::from_secs(20);

/// Has the writer look at the clocks.
fn wake(log: &Log) {
    log.0.changed.notify_all();
    std::thread::sleep(Duration::from_millis(50));
    log.flush(SOON);
}

#[test]
fn entries_are_numbered_through_a_run_and_the_runs_counted() {
    let (d, t) = (Dir::new("runs"), Hands::new());
    let log = d.open(&t);
    log.line(
        12,
        line_of!(Warn, Stream, "no packets from {}", name("Desk")),
    );
    log.end(How::Stopped, "".into(), SOON);
    let log = d.open(&t);
    log.flush(SOON);
    let text = d.text();
    let heads: Vec<&str> = text.lines().map(|l| l.split(' ').next().unwrap()).collect();
    assert_eq!(
        heads,
        ["1.000001", "1.000002", "1.000003", "2.000001", "2.000002"]
    );
    assert!(
        text.contains(" W stream [12] no packets from Desk\tname:16-20\n"),
        "{text}"
    );
    assert_eq!(d.said()[4], "the run before (1, version 9.9) was stopped");
}

#[test]
fn a_file_that_cannot_be_written_costs_entries_and_says_how_many() {
    let (d, t) = (Dir::new("gap"), Hands::new());
    // A folder where the file goes.
    let file = names(&d.0, "patch").log;
    std::fs::create_dir_all(&file).unwrap();
    let (log, trouble) = Log::open(d.options(&t));
    assert!(trouble.unwrap().contains("cannot be written"));
    let long = "x".repeat(900);
    for n in 0..200 {
        log.say(line_of!(Info, Engine, "{} {}", n, name(&long)));
        if n % 10 == 0 {
            log.flush(SOON);
        }
    }
    log.flush(SOON);
    std::fs::remove_dir(&file).unwrap();
    log.say("too soon");
    log.flush(SOON);
    assert_eq!(d.text(), "");
    t.go(61_000);
    log.say("written again");
    log.flush(SOON);
    let said = d.said();
    let told = said.last().unwrap();
    assert!(
        told.starts_with("the log could not be written from 2027-"),
        "{told}"
    );
    // Every entry is there or counted: the start's line and the trouble, 200, and the two after.
    let (_, after) = told.split_once("Z: ").unwrap();
    let missing: usize = after.split(' ').next().unwrap().parse().unwrap();
    assert!(missing > 100);
    assert_eq!(missing + said.len() - 1, 2 + 200 + 2, "{told}");
}

/// Needs a small disk of its own: scripts/test-log-disk.sh.
#[test]
#[ignore]
fn a_full_disk_leaves_no_half_line_and_once_freed_the_log_goes_on() {
    let disk = PathBuf::from(std::env::var("ANYWAY_SMALL_DISK").unwrap());
    let d = Dir(disk.join("log"));
    std::fs::create_dir_all(&d.0).unwrap();
    let t = Hands::new();
    let ballast = disk.join("ballast");
    let log = d.open(&t);
    log.flush(SOON);
    // Fills all but a few pages, so that a batch is cut in its middle.
    std::fs::write(&ballast, vec![1u8; 200 << 10]).unwrap();
    let long = "y".repeat(700);
    for n in 0..200 {
        log.say(line_of!(Info, Engine, "{} {}", n, Built(&long)));
        if n % 7 == 0 {
            log.flush(SOON);
        }
    }
    log.flush(SOON);
    let full = d.text();
    assert!(
        full.ends_with('\n') && d.said().len() < 200,
        "{}",
        d.said().len()
    );
    std::fs::remove_file(&ballast).unwrap();
    t.go(61_000);
    log.say("written again");
    log.flush(SOON);
    let said = d.said();
    assert!(said.iter().any(|l| l == "written again"));
    assert!(
        said.last().unwrap().contains("entries are missing"),
        "{said:?}"
    );
}

#[test]
fn a_tail_cut_short_or_of_nothing_harms_only_itself() {
    let (d, t) = (Dir::new("tail"), Hands::new());
    d.open(&t).end(How::Stopped, "".into(), SOON);
    let file = names(&d.0, "patch").log;
    let whole = std::fs::read(&file).unwrap();
    for tail in [&b"1.000004 2027-01-0"[..], &[0; 4096]] {
        std::fs::write(&file, [&whole[..], tail].concat()).unwrap();
        let log = d.open(&t);
        log.end(How::Stopped, "".into(), SOON);
        let text = String::from_utf8_lossy(&std::fs::read(&file).unwrap()).into_owned();
        let bad = text.lines().filter(|l| entry::read(l).is_none()).count();
        assert_eq!(bad, 1, "{text}");
        assert!(text.lines().filter_map(entry::read).any(|e| e.run >= 2));
    }
}

#[test]
fn the_files_stay_within_their_limit_and_so_does_a_storm() {
    let (d, t) = (Dir::new("storm"), Hands::new());
    let log = d.open(&t);
    t.go(STARTING_MS);
    let began = Instant::now();
    let mut said = 0u64;
    // Of ever new kinds, or the rest would only be counted.
    while said < 300_000 && began.elapsed() < Duration::from_secs(30) {
        log.line(1, format!("{said} {}", "z".repeat(200)).into());
        said += 1;
        if said.is_multiple_of(10_000) {
            t.go(MOVE);
        }
        assert!(lock(&log.0.queue).bytes <= log.0.most_bytes + 1024);
    }
    log.flush(SOON);
    let n = names(&d.0, "patch");
    for f in [&n.log, &n.old] {
        assert!(std::fs::metadata(f).map_or(0, |m| m.len()) <= 1 << 20);
    }
}

const MOVE: u64 = 61_000;

#[test]
fn a_thousand_lines_at_the_start_are_all_there() {
    let (d, t) = (Dir::new("start"), Hands::new());
    let log = d.open(&t);
    for n in 0..1_000u32 {
        log.start(line_of!(
            Info,
            Stream,
            "subscription [{}] \"{}\"",
            n,
            name("a stream of some name")
        ));
    }
    log.flush(SOON);
    let there = d
        .said()
        .iter()
        .filter(|l| l.starts_with("subscription"))
        .count();
    assert_eq!(there, 1_000);
}

#[test]
fn whoever_speaks_never_waits_for_the_disk() {
    let (d, t) = (Dir::new("held"), Hands::new());
    let log = d.open(&t);
    log.flush(SOON);
    // The writer stands where it takes its notes in, before it writes.
    let held = lock(&log.0.notes);
    log.say("one");
    let began = Instant::now();
    for n in 0..5_000u32 {
        log.line(
            n,
            line_of!(Info, Stream, "{} {}", n, Built("w".repeat(500))),
        );
    }
    assert!(
        began.elapsed() < Duration::from_secs(5),
        "{:?}",
        began.elapsed()
    );
    drop(held);
    log.flush(SOON);
    assert!(d
        .said()
        .iter()
        .any(|l| l.contains("entries were left out here")));
}

#[test]
fn a_file_that_cannot_be_renamed_is_written_on_to_twice_its_limit() {
    let (d, t) = (Dir::new("rename"), Hands::new());
    let n = names(&d.0, "patch");
    // A folder with something in it where the old file goes; on Windows, a program that reads
    // the log and lets nobody rename it.
    #[cfg(not(windows))]
    std::fs::create_dir_all(n.old.join("in the way")).unwrap();
    let log = d.open(&t);
    log.flush(SOON);
    #[cfg(windows)]
    let reader = {
        use std::os::windows::fs::OpenOptionsExt;
        const READ_AND_WRITE: u32 = 3;
        let mut how = std::fs::OpenOptions::new();
        how.read(true)
            .share_mode(READ_AND_WRITE)
            .open(&n.log)
            .unwrap()
    };
    t.go(STARTING_MS);
    let fill = |times: u32| {
        for k in 0..times {
            log.say(format!("{k:5} {}", "q".repeat(1000)));
            if k % 20 == 0 {
                log.flush(SOON);
            }
            if k % 500 == 499 {
                // So many kinds a minute are told apart.
                t.go(MOVE);
            }
        }
        log.flush(SOON);
        t.go(MOVE);
        std::fs::metadata(&n.log).unwrap().len()
    };
    let len = fill(1_300);
    assert!(len > 1 << 20 && len <= 2 << 20, "{len}");
    let len = fill(1_300);
    assert!(len <= 2 << 20, "{len}");
    #[cfg(not(windows))]
    std::fs::remove_dir_all(&n.old).unwrap();
    #[cfg(windows)]
    drop(reader);
    let len = fill(10);
    assert!(len < 1 << 20 && n.old.is_file(), "{len}");
}

#[test]
fn a_clock_set_is_said_once_and_the_order_holds() {
    let (d, t) = (Dir::new("clock"), Hands::new());
    let log = d.open(&t);
    let moved = || {
        d.said()
            .iter()
            .filter(|l| l.contains("clock moved"))
            .count()
    };
    for hours in [-3i64, 3] {
        let before = moved();
        t.apart_ms.fetch_add(hours * 3_600_000, Ordering::Relaxed);
        for _ in 0..5 {
            t.go(COMPARE_MS);
            log.say(line_of!(Info, Engine, "at {}", t.now().0));
            log.flush(SOON);
        }
        assert_eq!(moved(), before + 1);
    }
    let said = d.said();
    assert!(said.contains(&"the computer's clock moved by -3 h 0 min 0 s (it was set)".into()));
    let set = "the computer's clock moved by +3 h 0 min 0 s (set, or the computer slept)";
    assert!(said.contains(&set.into()), "{said:?}");
    let text = d.text();
    let heads: Vec<&str> = text.lines().map(|l| &l[..8]).collect();
    assert!(heads.is_sorted());
}

#[test]
fn a_quiet_day_with_a_clock_that_drifts_says_nothing_and_a_sleep_is_told() {
    let d = Dir::new("quiet");
    let mut h = Hands::default();
    h.apart_ms.store(NEW_YEAR, Ordering::Relaxed);
    h.slept_ms = Some(AtomicU64::new(0));
    let t = Arc::new(h);
    let log = d.open(&t);
    log.flush(SOON);
    let entries = d.said().len();
    // The writer's own thread is not waited for: its looks are made here.
    let mut w = Writer {
        log: log.clone(),
        run: 1,
        number: 0,
        files: None,
        failing: None,
        kept: VecDeque::new(),
        kept_bytes: 0,
        synced: None,
        compared: (0, NEW_YEAR as u64, Some(0)),
        sync_waits: false,
        sync_at_ms: 0,
    };
    // 24 hours at 100 ppm.
    for _ in 0..8_640 {
        t.go(COMPARE_MS);
        t.apart_ms.fetch_add(1, Ordering::Relaxed);
        let (mono, wall) = t.now();
        w.compare(mono, wall);
    }
    assert!(w.kept.is_empty(), "{:?}", w.kept);
    t.go(COMPARE_MS);
    t.apart_ms.fetch_add(7_200_000, Ordering::Relaxed);
    t.slept_ms
        .as_ref()
        .unwrap()
        .store(7_200_000, Ordering::Relaxed);
    let (mono, wall) = t.now();
    w.compare(mono, wall);
    assert_eq!(w.kept.len(), 1);
    assert!(w.kept[0].contains("the computer slept for 2 h 0 min 0 s"));
    assert_eq!(d.said().len(), entries);
}

#[test]
fn two_logs_of_one_name_do_not_write_one_file() {
    let (d, t) = (Dir::new("two"), Hands::new());
    let first = d.open(&t);
    let (second, trouble) = Log::open(d.options(&t));
    assert!(trouble.unwrap().contains("another program writes the log"));
    second.say("of the second");
    second.flush(SOON);
    first.say("of the first");
    first.flush(SOON);
    let said = d.said();
    assert!(said.contains(&"of the first".into()) && !said.contains(&"of the second".into()));
    // Another patch's in the same folder has files of its own.
    let mut other = d.options(&t);
    other.stem = "stage".into();
    assert_eq!(Log::open(other).1, None);
}

#[test]
fn started_again_and_again_a_start_is_one_line() {
    let (d, t) = (Dir::new("again"), Hands::new());
    let mut lines = Vec::new();
    for _ in 0..8 {
        let log = d.open(&t);
        for _ in 0..30 {
            log.start("a line of the start");
        }
        log.end(How::Stopped, "".into(), SOON);
        lines.push(d.said().len());
        t.go(2_000);
    }
    let more: Vec<usize> = lines.windows(2).map(|w| w[1] - w[0]).collect();
    assert!(more[..2].iter().all(|m| *m > 30), "{more:?}");
    assert!(more[4..].iter().all(|m| *m == 1), "{more:?}");
    assert!(d.said().last().unwrap().starts_with("started again, "));
}

#[test]
fn a_panic_on_a_thread_that_may_not_wait_is_noted_by_the_writer() {
    let (d, t) = (Dir::new("panic"), Hands::new());
    let log = d.open(&t);
    let hook = log.clone();
    let before = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        if std::thread::current().name() == Some("a thread that plays") {
            hook.panicked(info);
        } else {
            before(info);
        }
    }));
    let plays = std::thread::Builder::new().name("a thread that plays".into());
    let done = plays.spawn(|| {
        for _ in 0..1_000 {
            let _ = std::panic::catch_unwind(|| panic!("the fault of {}", "every pass"));
        }
    });
    done.unwrap().join().unwrap();
    wake(&log);
    let _ = std::panic::take_hook();
    let note = std::fs::read_to_string(crash_file(&d.0, "patch")).unwrap();
    assert_eq!(note.matches("run 1, ").count(), 1, "{note}");
    assert!(note.contains("thread a thread that plays") && note.contains("tests.rs:"));
    assert!(note.contains("the fault of every pass"));
    let said = d.said().into_iter().filter(|l| l.starts_with("a panic in"));
    assert_eq!(said.count(), 1);
}

#[test]
fn without_a_folder_nothing_is_written() {
    let (d, t) = (Dir::new("none"), Hands::new());
    let (log, trouble) = Log::open(Options {
        folder: None,
        state: None,
        ..d.options(&t)
    });
    assert_eq!(trouble, None);
    log.say("kept in memory");
    log.end(How::Error, "why".into(), SOON);
    assert_eq!(std::fs::read_dir(&d.0).unwrap().count(), 0);
}

/// Runs one of the ignored tests below as a program of its own, on its main thread.
fn program(name: &str, folder: &Path) -> std::process::Command {
    let mut c = std::process::Command::new(std::env::current_exe().unwrap());
    let name = format!("log::tests::{name}");
    c.args([
        "--ignored",
        "--exact",
        &name,
        "--nocapture",
        "--test-threads=1",
    ])
    .env("ANYWAY_LOG_TEST", folder)
    .stdout(std::process::Stdio::piped())
    .stderr(std::process::Stdio::null());
    c
}

fn of_the_program() -> Log {
    let folder = PathBuf::from(std::env::var("ANYWAY_LOG_TEST").unwrap());
    let d = std::mem::ManuallyDrop::new(Dir(folder));
    d.open(&Hands::new())
}

#[test]
#[ignore = "a program of another test"]
fn says_a_line_and_waits() {
    let log = of_the_program();
    log.line(3, "the last line".into());
    println!("said");
    std::thread::sleep(SOON);
}

#[test]
fn an_entry_is_in_the_file_though_the_program_is_killed_at_once() {
    use std::io::BufRead;
    let d = Dir::new("killed");
    for n in 1..=100 {
        let mut child = program("says_a_line_and_waits", &d.0).spawn().unwrap();
        let out = std::io::BufReader::new(child.stdout.take().unwrap());
        let said = out
            .lines()
            .map_while(Result::ok)
            .any(|l| l.contains("said"));
        assert!(said);
        std::thread::sleep(Duration::from_millis(20));
        child.kill().unwrap();
        child.wait().unwrap();
        let there = d.said().iter().filter(|l| *l == "the last line").count();
        // The mark counts the starts of ten minutes, and later ones leave out their ordinary lines.
        assert_eq!(there, n);
        std::fs::remove_file(mark_file(&d.0, "patch")).unwrap();
    }
}

#[test]
#[ignore = "a program of another test"]
fn panics_on_its_main_thread() {
    let log = of_the_program();
    let hook = log.clone();
    std::panic::set_hook(Box::new(move |info| hook.panicked(info)));
    // The harness may run a test on a thread of its own.
    let main = std::thread::Builder::new().name("main".into());
    let ends = main.spawn(|| panic!("the fault that ends it")).unwrap();
    assert!(ends.join().is_err());
    log.end(How::Panic, log.last_panic(), SOON);
}

#[test]
fn a_panic_on_the_main_thread_is_noted_with_the_way_there() {
    let d = Dir::new("main");
    let done = program("panics_on_its_main_thread", &d.0).status().unwrap();
    assert!(done.success());
    let note = std::fs::read_to_string(crash_file(&d.0, "patch")).unwrap();
    assert!(note.contains("thread main") && note.contains("the fault that ends it"));
    assert!(
        note.contains("panics_on_its_main_thread"),
        "the way there: {note}"
    );
    let log = d.open(&Hands::new());
    log.flush(SOON);
    let told = "ended with a fault in the program: a panic in thread main, at ";
    assert!(d.said().iter().any(|l| l.contains(told)), "{:?}", d.said());
}

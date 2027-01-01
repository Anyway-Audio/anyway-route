// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

use std::sync::atomic::{AtomicI64, AtomicU64, Ordering};
use std::time::Instant;

use anyway_route_core::core::Core;
use anyway_route_core::event_log::Source;
use anyway_route_core::health::{Alert, AlertKind};
use anyway_route_core::line::name;
use anyway_route_core::patch::RouteLine;
use anyway_route_core::store::Store;

use super::*;

/// Clocks a test sets.
#[derive(Default)]
struct Hands {
    mono_ms: AtomicU64,
    /// How far the computer's clock is from the other.
    apart_ms: AtomicI64,
    slept_ms: Option<AtomicU64>,
    /// While a test has this, the writer stands still, as on a disk that does not answer: it
    /// asks for [`Time::synced`] as it opens its files and each [`COMPARE_MS`].
    held: Mutex<()>,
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

    fn synced(&self) -> Option<bool> {
        drop(lock(&self.held));
        None
    }
}

/// A program that a test starts has every open file of this one, with its lock, for the moment until it
/// runs: a log that has ended would be held for so long. So none starts while a log is opened.
static STARTS: Mutex<()> = Mutex::new(());

pub(crate) fn started(program: &mut std::process::Command) -> std::process::Child {
    let _one = lock(&STARTS);
    program.spawn().unwrap()
}

fn open(o: Options) -> (Log, Option<Line>) {
    let _none = lock(&STARTS);
    // On Linux a start returns a moment before the new program has let go of these files.
    let log = o.folder.as_ref().map(|f| names(f, o.stem.as_ref()).log);
    let asked = Instant::now();
    while asked.elapsed() < Duration::from_millis(500) {
        let file = log.as_ref().and_then(|l| std::fs::File::open(l).ok());
        if file.is_none_or(|f| f.try_lock().is_ok()) {
            break;
        }
        std::thread::sleep(Duration::from_millis(1));
    }
    Log::open(o)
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
        let (log, trouble) = open(self.options(time));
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

/// The mark is written beside the log's own work.
fn until_there(file: &Path) {
    let began = Instant::now();
    while !file.exists() {
        assert!(began.elapsed() < SOON);
        std::thread::sleep(Duration::from_millis(5));
    }
}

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
    let (log, trouble) = open(d.options(&t));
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
    // Every entry is there or counted: the start's line, 200, and the two after.
    let (_, after) = told.split_once("Z: ").unwrap();
    let missing: usize = after.split(' ').next().unwrap().parse().unwrap();
    assert!(missing > 100);
    assert_eq!(missing + said.len() - 1, 1 + 200 + 2, "{told}");
    // And people were told, once each way.
    assert!(log.news().unwrap().ends_with("is written again"));
    assert_eq!(log.news(), None);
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
    t.go(flood::STARTING_MS);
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
    let held = lock(&t.held);
    t.go(COMPARE_MS);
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
    t.go(flood::STARTING_MS);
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
    // The writer's own thread would see these clocks half set: it is gone, and its looks are
    // made here.
    log.end(How::Stopped, "".into(), SOON);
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
        marks: None,
        notes: crash::Notes::new(None, 1),
        brief: None,
        told_written: true,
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
}

#[test]
fn two_logs_of_one_name_do_not_write_one_file() {
    let (d, t) = (Dir::new("two"), Hands::new());
    let first = d.open(&t);
    let (second, trouble) = open(d.options(&t));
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
    assert_eq!(open(other).1, None);
}

#[test]
fn started_again_and_again_a_start_is_a_few_lines() {
    let (d, t) = (Dir::new("again"), Hands::new());
    let mut lines = Vec::new();
    for _ in 0..8 {
        let log = d.open(&t);
        for _ in 0..30 {
            log.start("a line of the start");
        }
        log.end(How::Error, "why".into(), SOON);
        lines.push(d.said().len());
        t.go(2_000);
    }
    let more: Vec<usize> = lines.windows(2).map(|w| w[1] - w[0]).collect();
    assert!(more[..2].iter().all(|m| *m > 30), "{more:?}");
    // That it started, how the one before ended, how many were left out, and its own end.
    assert!(more[4..].iter().all(|m| *m == 4), "{more:?}");
    let left_out = "30 entries of this start were left out".to_string();
    assert!(d.said().contains(&left_out), "{:?}", d.said());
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
    let (log, trouble) = open(Options {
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
        let mut child = started(&mut program("says_a_line_and_waits", &d.0));
        let out = std::io::BufReader::new(child.stdout.take().unwrap());
        let said = out
            .lines()
            .map_while(Result::ok)
            .any(|l| l.contains("said"));
        assert!(said);
        // Some ms on a quiet computer; the program does nothing more for it.
        let there = || d.said().iter().filter(|l| *l == "the last line").count();
        // While it is written a line may be read in part: one write is seen page by page.
        let ended = || d.text().matches("the last line\n").count();
        let asked = Instant::now();
        while ended() < n && asked.elapsed() < Duration::from_secs(2) {
            std::thread::sleep(Duration::from_millis(2));
        }
        child.kill().unwrap();
        child.wait().unwrap();
        let there = there();
        // The mark counts the starts of ten minutes, and later ones leave out their ordinary lines.
        assert_eq!(there, n);
        // There if it was written before the kill.
        let _ = std::fs::remove_file(mark_file(&d.0, "patch"));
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
    let done = started(&mut program("panics_on_its_main_thread", &d.0))
        .wait()
        .unwrap();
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

/// An alert as the engine's history says it.
fn alert(kind: AlertKind, endpoint: u32, text: &str) -> Line {
    let alert = Alert {
        seq: 1,
        kind,
        endpoint,
        since_unix_ms: 0,
        text: text.into(),
        said: None,
        marked: None,
        parts: Vec::new(),
    };
    alert.line("alert: ")
}

#[test]
fn in_a_storm_of_one_alert_each_other_one_is_still_told() {
    let (d, t) = (Dir::new("alerts"), Hands::new());
    let log = d.open(&t);
    t.go(flood::STARTING_MS);
    for id in 1..=200 {
        log.line(id, alert(AlertKind::Silence, id, "silence: no packets"));
    }
    log.line(
        0,
        alert(AlertKind::ClockUnlocked, 0, "the PTP clock is not locked"),
    );
    t.go(MOVE);
    log.say("a minute later");
    log.flush(SOON);
    let said = d.said();
    assert!(
        said.iter().any(|l| l.contains("clock is not locked")),
        "{said:?}"
    );
    // Every stream a patch may have is named, and the count says of what the rest are.
    let named = said
        .iter()
        .filter(|l| *l == "alert: silence: no packets")
        .count();
    assert!((32..200).contains(&named), "{named}");
    let count = said.iter().find(|l| l.contains(" more ")).unwrap();
    assert!(
        count.starts_with(&format!("{} more ", 200 - named)),
        "{count}"
    );
    assert!(count.contains("silence: no packets"), "{count}");
}

/// The alerts of the most Dante output blocks that an engine takes, 16 or on a small device 4, all
/// at once: each line's own three, raised and over again, at the length that eight silent channels
/// make them; and what each of their sources says.
#[test]
fn sixteen_dante_lines_that_fail_at_once_are_all_told() {
    all_lines_fail("dante", false, 16, 64);
    all_lines_fail("dante-small", true, 4, 8);
}

/// `streams`: those of the lines and those of the patch.
fn all_lines_fail(tag: &str, small: bool, lines: u32, streams: u32) {
    let (d, t) = (Dir::new(tag), Hands::new());
    let (log, trouble) = open(Options {
        small,
        ..d.options(&t)
    });
    assert_eq!(trouble, None);
    log.flush(SOON);
    t.go(flood::STARTING_MS);
    let long = "channel 1: Stage box of the choir is not announced; ".repeat(16);
    let mut all = Vec::new();
    for n in 1..=lines {
        for kind in [
            AlertKind::LineSilent,
            AlertKind::LineAddressShared,
            AlertKind::LineLoses,
        ] {
            let text = format!("Anyway Out {n} fails: {long}");
            all.push(alert(kind, 1_000 + n, &text));
            all.push(alert(kind, 1_000 + n, &text).of_kind("alert cleared: ", "it"));
        }
    }
    // Without words of a form, as dropouts are said: told apart by their own, not by what a line
    // puts before them.
    for n in 0..streams {
        let before = || line_of!(Info, Stream, "for the Dante output blocks, {}: ", name(n));
        for own in ["stopped receiving after 3 s", "receives again, 2 s without"] {
            all.push(before().then(Line::from(own.to_string())));
        }
    }
    let bytes: usize = all.iter().map(|l| l.len() + APART).sum();
    // They fit though nothing is written meanwhile.
    let room = if small { 64 << 10 } else { 256 << 10 };
    assert!(bytes < room, "{bytes}");
    for l in &all {
        log.line(0, l.clone());
    }
    t.go(MOVE);
    log.flush(SOON);
    let said = d.said();
    for l in &all {
        assert!(said.iter().any(|s| *l == **s), "{l}");
    }
    assert!(!said.iter().any(|l| l.contains(" more within a minute")));
}

#[test]
fn why_the_watchdog_ends_the_program_is_never_left_out() {
    let (d, t) = (Dir::new("watchdog"), Hands::new());
    let log = d.open(&t);
    t.go(flood::STARTING_MS);
    for n in 0..500 {
        log.say(line_of!(
            Warn,
            Sound,
            "{}",
            Built(format!("the output ran empty {n} times"))
        ));
    }
    let why = "watchdog: hung; ending the program";
    log.line(0, line_of!(Error, Engine, "{}", Built(why)));
    log.end(How::Watchdog, why.into(), SOON);
    assert!(d.said().iter().any(|l| l == why), "{:?}", d.said().last());
}

#[test]
fn what_the_start_used_up_silences_nothing_after_it() {
    let (d, t) = (Dir::new("used-up"), Hands::new());
    let log = d.open(&t);
    let missing = |n: u32| line_of!(Warn, Stream, "missing for {} s", n);
    for n in 0..500 {
        log.line(n, missing(n));
    }
    log.flush(SOON);
    t.go(flood::STARTING_MS + 1_000);
    log.line(7, missing(9_999));
    log.flush(SOON);
    assert!(d.said().contains(&"missing for 9999 s".into()));
}

#[test]
fn while_the_disk_hangs_the_lines_of_what_was_left_out_do_not_pile_up() {
    let (d, t) = (Dir::new("pile"), Hands::new());
    let log = d.open(&t);
    log.flush(SOON);
    let held = lock(&t.held);
    t.go(COMPARE_MS);
    log.say("one");
    // Many minutes, each with many kinds of line said more than a minute allows of one kind.
    let word = |k: u32| {
        format!(
            "kind{}",
            "abcdefghijklmnopqrstuvwxyz"
                .repeat(2)
                .chars()
                .cycle()
                .skip(k as usize)
                .take(6)
                .collect::<String>()
        )
    };
    for _minute in 0..400 {
        t.go(61_000);
        for k in 0..60u32 {
            let w = word(k);
            for _ in 0..100 {
                log.say(line_of!(
                    Warn,
                    Engine,
                    "words {} stand here",
                    Built(w.clone())
                ));
            }
        }
    }
    let q = lock(&log.0.queue);
    assert!(
        q.bytes <= log.0.most_bytes / 4 * 5 + APART + 512,
        "{} bytes waiting, limit {}",
        q.bytes,
        log.0.most_bytes
    );
    drop(q);
    drop(held);
    log.flush(SOON);
}

#[test]
fn what_was_left_out_is_counted_at_the_end_too() {
    let (d, t) = (Dir::new("count-at-end"), Hands::new());
    let log = d.open(&t);
    t.go(flood::STARTING_MS);
    for n in 0..500u32 {
        log.line(n, line_of!(Error, Stream, "failed: {}", n));
    }
    log.end(How::Stopped, "".into(), SOON);
    let said = d.said();
    let kept = said.iter().filter(|l| l.starts_with("failed: ")).count();
    let counted = said
        .iter()
        .find_map(|l| l.split_once(" more "))
        .expect("a count");
    assert_eq!(counted.0.parse::<usize>().unwrap() + kept, 500);
}

#[test]
fn takes_of_64_routes_are_in_the_log_whole() {
    let (d, t) = (Dir::new("take"), Hands::new());
    let log = d.open(&t);
    t.go(flood::STARTING_MS);
    let outputs = (1..=64).map(|n| format!("Out {n}")).collect();
    let store = Store::at(d.0.join("patch.toml"));
    let sink: Arc<dyn Sink> = Arc::new(log.clone());
    let mut core = Core::open(store, Some(sink), "x", None, outputs, true, 0, 1_000);
    let mut who = Source::Aes70.who();
    (who.kind, who.name) = (2, "desk".into());
    for channel in [1, 2, 3] {
        let to = |output| RouteLine {
            output,
            to: Some(("Stage".into(), channel)),
            expects: None,
        };
        let lines: Vec<RouteLine> = (1..=64).map(to).collect();
        let taken = core.made_by(who.clone(), |c| c.take(2_000, 2_000, &lines, None));
        assert_eq!(taken.unwrap().outputs.len(), 64);
    }
    log.flush(SOON);
    let said = d.said();
    assert_eq!(
        said.iter().filter(|l| l.starts_with("output ")).count(),
        3 * 64
    );
}

#[test]
fn a_run_that_was_stopped_is_no_part_of_a_loop() {
    let (d, t) = (Dir::new("by-hand"), Hands::new());
    for _ in 0..8 {
        let log = d.open(&t);
        log.end(How::Stopped, "".into(), SOON);
        t.go(2_000);
    }
    let log = d.open(&t);
    log.start("a line of the start");
    log.flush(SOON);
    let said = d.said();
    assert!(
        !said.iter().any(|l| l.starts_with("started again")),
        "{said:?}"
    );
    assert_eq!(said.last().unwrap(), "a line of the start");
}

#[test]
fn in_a_loop_a_warning_stays() {
    let (d, t) = (Dir::new("loop-warns"), Hands::new());
    for _ in 0..6 {
        let log = d.open(&t);
        log.start(line_of!(Warn, Sound, "real-time priority: refused"));
        log.start("an ordinary line");
        log.end(How::Error, "no address".into(), SOON);
        t.go(2_000);
    }
    let said = d.said();
    assert!(said.iter().any(|l| l.starts_with("started again")));
    let count = |of: &str| said.iter().filter(|l| l.contains(of)).count();
    assert_eq!(count("real-time priority: refused"), 6);
    // Each start but the first says how the one before ended.
    assert_eq!(count("ended with an error: no address"), 5);
    assert!(count("an ordinary line") < 6);
}

#[test]
fn two_logs_in_one_folder_never_tell_of_each_others_end() {
    let (d, t) = (Dir::new("one-log-dir"), Hands::new());
    let of = |who: &str| {
        let state = d.0.join(who);
        std::fs::create_dir_all(&state).unwrap();
        Options {
            state: Some(state),
            ..d.options(&t)
        }
    };
    // The first runs, and the second beside it is stopped in order, several times.
    let (first, trouble) = open(of("a"));
    assert_eq!(trouble, None);
    for _ in 0..3 {
        let (second, trouble) = open(of("b"));
        assert!(trouble.is_some());
        second.end(How::Stopped, "".into(), SOON);
        t.go(1_000);
    }
    first.flush(SOON);
    // The first is killed: its file is let go of, and its marks have no end.
    let marks = [d.0.join("a"), d.0.clone()].map(|f| mark_file(&f, "patch"));
    until_there(&marks[1]);
    let marks = marks.map(|m| (std::fs::read(&m).unwrap(), m));
    first.end(How::Stopped, "".into(), SOON);
    for (was, mark) in marks {
        std::fs::write(mark, was).unwrap();
    }
    t.go(1_000);
    // The second has the folder of logs to itself, and is stopped in order there.
    let (second, trouble) = open(of("b"));
    assert_eq!(trouble, None);
    second.end(How::Stopped, "".into(), SOON);
    let (first, _) = open(of("a"));
    first.flush(SOON);
    let said = d.said();
    let told = said.iter().rfind(|l| l.contains("the run before")).unwrap();
    assert!(told.starts_with("the run before (1, "), "{told}");
    assert!(told.contains("did not end in order"), "{told}");
}

#[test]
fn a_run_that_ends_writes_what_it_kept_if_the_disk_can_again() {
    let (d, t) = (Dir::new("last-write"), Hands::new());
    let file = names(&d.0, "patch").log;
    std::fs::create_dir_all(&file).unwrap();
    let (log, trouble) = open(d.options(&t));
    assert!(trouble.is_some());
    log.say("said meanwhile");
    log.flush(SOON);
    std::fs::remove_dir(&file).unwrap();
    t.go(20_000);
    log.end(How::Error, "the reason".into(), SOON);
    let said = d.said();
    assert!(said.contains(&"said meanwhile".into()), "{said:?}");
    assert!(
        said.contains(&"the program ends: the reason".into()),
        "{said:?}"
    );
}

#[cfg(unix)]
#[test]
fn a_log_that_is_deleted_is_begun_anew() {
    let (d, t) = (Dir::new("deleted"), Hands::new());
    let log = d.open(&t);
    log.flush(SOON);
    std::fs::remove_file(names(&d.0, "patch").log).unwrap();
    t.go(COMPARE_MS);
    log.say("said after");
    log.flush(SOON);
    let said = d.said();
    assert!(said.contains(&"said after".into()), "{said:?}");
    assert!(said.iter().any(|l| l.contains("was deleted")), "{said:?}");
}

#[test]
fn an_entry_after_the_clock_was_set_stands_after_the_line_that_says_so() {
    let (d, t) = (Dir::new("set"), Hands::new());
    let log = d.open(&t);
    log.flush(SOON);
    t.go(3_000);
    t.apart_ms.fetch_add(3 * 3_600_000, Ordering::Relaxed);
    log.say("after the set");
    log.flush(SOON);
    let said = d.said();
    let at = |of: &str| said.iter().position(|l| l.contains(of));
    assert!(at("clock moved by +3 h").expect("told") < at("after the set").unwrap());
}

#[test]
fn a_disk_that_does_not_answer_holds_neither_the_start_nor_the_end() {
    let (d, t) = (Dir::new("hangs"), Hands::new());
    let held = lock(&t.held);
    let began = Instant::now();
    let (log, trouble) = open(d.options(&t));
    assert!(trouble.unwrap().contains("does not answer"));
    // Far more than there is room for: one line waits for it, and not each.
    for _ in 0..2_000 {
        log.start(line_of!(Info, Engine, "{}", Built("s".repeat(100))));
    }
    assert!(
        began.elapsed() < Duration::from_secs(4),
        "{:?}",
        began.elapsed()
    );
    drop(held);
    log.flush(SOON);
    assert!(d.said()[0].starts_with("the program starts"));
    log.news();
    log.say("and on");
    log.flush(SOON);
    // It hangs again as the program ends.
    let held = lock(&t.held);
    t.go(COMPARE_MS);
    let began = Instant::now();
    log.end(How::Stopped, "".into(), Duration::from_millis(200));
    assert!(
        began.elapsed() < Duration::from_secs(2),
        "{:?}",
        began.elapsed()
    );
    drop(held);
    log.flush(SOON);
    assert!(d
        .said()
        .contains(&"the program ends, as it was told".into()));
}

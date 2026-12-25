// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

use super::*;

fn folder(tag: &str) -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!("anyway-disk-{}-{tag}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    dir
}

fn event(n: u64) -> Event {
    Event {
        at: n,
        from: 0,
        kind: EventKind::Lost,
        engine: "a".into(),
        name: "A".into(),
        text: String::new(),
    }
}

/// `f`, which has to end within `most`: a wait without a limit is a red test, not one that hangs.
fn within<T: Send + 'static>(most: Duration, f: impl FnOnce() -> T + Send + 'static) -> T {
    let (say, said) = channel();
    std::thread::spawn(move || drop(say.send(f())));
    said.recv_timeout(most).expect("it ends in time")
}

/// Until the thread that writes has said how it went, at most 10 s.
#[cfg(unix)]
fn until(what: &str, f: impl Fn() -> bool) {
    let began = Instant::now();
    while !f() {
        assert!(began.elapsed() < Duration::from_secs(10), "{what}");
        std::thread::sleep(Duration::from_millis(5));
    }
}

/// A disk that hangs: nothing waits for it, not even the end, and it is said. The newest of each
/// state and of the history is what waits.
#[test]
fn a_disk_that_hangs_holds_nothing_up_and_is_said() {
    let (mut disk, _open) = Disk::hung();
    assert_eq!(disk.trouble(), None);
    let start = Instant::now();
    for n in 1..=3_000 {
        disk.mark(n);
        disk.chosen(n.to_string());
        disk.events(vec![event(n)]);
    }
    assert!(start.elapsed() < Duration::from_millis(500));
    {
        let w = lock(&disk.mail.waiting);
        assert_eq!((w.mark, w.chosen.as_deref()), (Some(3_000), Some("3000")));
        assert_eq!((w.events.len(), w.missed), (WAITING, 3_000 - WAITING));
        assert_eq!(w.events.back().map(|e| e.at), Some(3_000));
    }
    let long = steady_ms().saturating_sub(HUNG_MS + 1).max(1);
    disk.mail.began.store(long, Ordering::SeqCst);
    assert!(disk.trouble().unwrap().contains(words::DISK_HANGS));
    assert_eq!(disk.brief(), Some(words::NOT_KEPT_BRIEF));
    let took = within(END + Duration::from_secs(2), move || {
        let start = Instant::now();
        disk.end();
        start.elapsed()
    });
    assert!(took >= END, "it waits for what is to be written: {took:?}");
}

/// What the disk does not take is said, tried again by itself.
#[cfg(unix)]
#[test]
fn what_is_not_taken_is_tried_again_by_itself() {
    let dir = folder("again");
    let mut disk = Disk::open(&dir, 1).unwrap().disk;
    disk.events(vec![event(1)]);
    disk.chosen("one".into());
    let file = dir.join(CHOSEN);
    until("written", || file.exists());
    // A folder where the file is made: it cannot be.
    let part = file.with_extension("part");
    std::fs::create_dir(&part).unwrap();
    std::fs::remove_file(&file).unwrap();
    disk.chosen("two".into());
    until("said", || disk.trouble().is_some());
    assert!(!file.exists());
    std::fs::remove_dir(&part).unwrap();
    until("written after all", || disk.trouble().is_none());
    assert_eq!(std::fs::read_to_string(&file).unwrap(), "two");
    disk.end();
    let _ = std::fs::remove_dir_all(&dir);
}

/// Records the disk did not take are counted, and the count is written once it does.
#[test]
fn records_that_were_not_taken_are_counted() {
    let dir = folder("missed");
    std::fs::create_dir_all(&dir).unwrap();
    let mut history = History::open(&dir, crate::history::LIMIT);
    history.add(vec![event(1)]);
    let mut writer = Writer {
        mail: Arc::default(),
        // A file where its folder should be.
        history: History::open(&dir.join(crate::history::FILE), 1_000),
        marker: Marker::new(&dir),
        chosen: Kept::new(dir.join(CHOSEN)),
        known: Arc::new(Kept::new(dir.join("k"))),
    };
    let of = |all: std::ops::Range<u64>| Waiting {
        events: all.map(event).collect(),
        ..Waiting::default()
    };
    assert!(writer.write(of(2..5)).is_some());
    let missed = std::mem::take(&mut *lock(&writer.mail.waiting));
    assert_eq!(missed.missed, 3);
    writer.history = history;
    assert_eq!(writer.write(missed), None);
    assert_eq!(writer.write(of(5..6)), None);
    let kept = History::open(&dir, crate::history::LIMIT).newest(9);
    assert_eq!(kept.len(), 3);
    assert_eq!(kept[1].text, words::left_unwritten(3));
    let _ = std::fs::remove_dir_all(&dir);
}

/// One that is just ending holds the folder a little longer: the next waits for it. One that goes
/// on is another copy.
#[test]
fn the_folder_is_waited_for_a_little() {
    let dir = folder("lock");
    let first = Disk::open(&dir, 1).unwrap().disk;
    let second = Disk::open(&dir, 1).unwrap().disk;
    assert!(second.second && second.trouble().is_some());
    let ends = std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(700));
        drop(first);
    });
    assert!(!Disk::open(&dir, 1).unwrap().disk.second);
    ends.join().unwrap();
    let _ = std::fs::remove_dir_all(&dir);
}

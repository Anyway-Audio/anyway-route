// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

//! Levels are measured on real-time threads: a block measured, watched or not, neither
//! allocates nor frees, and the thread makes no system call.

use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;

use anyway_route::core::levels::{LevelPlan, LevelSource};
use anyway_route::levels::{LevelHub, LevelReader, Levels, Points};

thread_local! {
    /// Whether this thread is being counted, and its allocations and frees.
    static COUNTING: Cell<bool> = const { Cell::new(false) };
    static COUNTED: Cell<usize> = const { Cell::new(0) };
}

struct Counting;

/// Never allocates: the cells need no initialising.
fn count() {
    if COUNTING.try_with(Cell::get).unwrap_or(false) {
        let _ = COUNTED.try_with(|c| c.set(c.get() + 1));
    }
}

// SAFETY: every call is passed on to the system allocator unchanged.
unsafe impl GlobalAlloc for Counting {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        count();
        unsafe { System.alloc(layout) }
    }
    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        count();
        unsafe { System.dealloc(ptr, layout) }
    }
    unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, new_size: usize) -> *mut u8 {
        count();
        unsafe { System.realloc(ptr, layout, new_size) }
    }
}

#[global_allocator]
static ALLOCATOR: Counting = Counting;

fn counted(work: impl FnOnce()) -> usize {
    let before = COUNTED.with(Cell::get);
    COUNTING.with(|c| c.set(true));
    work();
    COUNTING.with(|c| c.set(false));
    COUNTED.with(Cell::get) - before
}

#[test]
fn a_block_measured_allocates_nothing_watched_or_not() {
    // The count sees what it should.
    assert_eq!(counted(|| drop(std::hint::black_box(vec![0u8; 64]))), 2);

    let (levels, mut tap) = Levels::new(64);
    let block = vec![0.25f32; 480 * 64];
    assert_eq!(counted(|| tap.measure(&block)), 0, "nobody watches");

    let hub = std::sync::Arc::new(LevelHub::default());
    let mut reader = LevelReader::new(hub.clone());
    reader.watch(true);
    hub.set_points(Points {
        outputs: Some(levels),
        ..Points::default()
    });
    let plan = LevelPlan {
        outputs: 64,
        ..LevelPlan::default()
    };
    reader.read(&plan);
    // From the first block on, of any length, a longer one too.
    let long = vec![0.25f32; 4_800 * 64];
    let n = counted(|| {
        for frames in [48, 1, 480, 0] {
            tap.measure(&block[..frames * 64]);
        }
        tap.measure(&long);
    });
    assert_eq!(n, 0);
    let got = reader.read(&plan).outputs;
    assert!(got.iter().all(|l| l.is_some_and(|l| l.peak_db < -12.0)));
}

/// The system calls this thread has made cannot be counted from inside it, but one that blocks
/// or is waited for gives up the processor, and Linux counts those: none for a thread that
/// measures for a while.
#[cfg(target_os = "linux")]
#[test]
fn a_thread_that_measures_never_waits() {
    let voluntary = || -> u64 {
        std::fs::read_to_string("/proc/thread-self/status")
            .unwrap()
            .lines()
            .find_map(|l| l.strip_prefix("voluntary_ctxt_switches:"))
            .unwrap()
            .trim()
            .parse()
            .unwrap()
    };
    let (levels, mut tap) = Levels::new(8);
    let hub = std::sync::Arc::new(LevelHub::default());
    hub.set_points(Points {
        outputs: Some(levels),
        ..Points::default()
    });
    let stop = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
    let s = stop.clone();
    // Read as fast as it can be, so that any lock between the two would be fought for.
    let reading = std::thread::spawn(move || {
        let mut reader = LevelReader::new(hub);
        reader.watch(true);
        let plan = LevelPlan {
            outputs: 8,
            ..LevelPlan::default()
        };
        while !s.load(std::sync::atomic::Ordering::Relaxed) {
            std::hint::black_box(reader.read(&plan));
        }
    });
    let block = vec![0.25f32; 48 * 8];
    let before = voluntary();
    for _ in 0..200_000 {
        tap.measure(std::hint::black_box(&block));
    }
    let waits = voluntary() - before;
    stop.store(true, std::sync::atomic::Ordering::Relaxed);
    reading.join().unwrap();
    assert_eq!(waits, 0);
}

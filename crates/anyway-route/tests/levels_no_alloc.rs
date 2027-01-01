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
        outputs: Some(levels.into()),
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

/// The card's thread through every sort of change: a feed that waits, one taken back unheard, one that
/// begins in the place of another, and streams that break off, whose outputs the guard fades.
#[test]
fn a_change_of_feeds_allocates_nothing_on_the_cards_thread() {
    use std::sync::Arc;

    use anyway_route::mixer_front::MixerFront;
    use anyway_stream::clock::{ClockModel, ClockSource, MediaClock};
    use anyway_stream::playout::LinkOffset;
    use anyway_stream::ring::ring;
    use anyway_stream_audio::{FeedConfig, FeedStart};

    struct Fixed(ClockModel);
    impl ClockSource for Fixed {
        fn clock(&self) -> Option<ClockModel> {
            Some(self.0)
        }
        fn try_clock(&self) -> Option<Option<ClockModel>> {
            Some(Some(self.0))
        }
    }

    const BLOCK: usize = 480;
    let (mut front, mut mixer, mut guard) = MixerFront::new(2, 48_000, BLOCK);
    let began = 1_000_000_000_000;
    let ptp = 1_797_000_000_000_000_000;
    let clock = Arc::new(Fixed(ClockModel::fixed(began, ptp)));
    let media = MediaClock {
        sample_rate: 48_000,
        offset: 0,
    };
    let (mut writers, mut readers) = (Vec::new(), Vec::new());
    for _ in 0..3 {
        let (writer, reader) = ring(1, 96_000);
        writers.push(writer);
        readers.push(reader);
    }
    let first = media.frame(ptp);
    let mut data = vec![0.0f32; 2 * BLOCK];
    let mut all = Vec::new();
    let mut allocated = 0;
    for block in 0..400i64 {
        // The third stream never comes, the first stops at 3 s, and the second twice for a while.
        for (n, writer) in writers.iter_mut().enumerate() {
            let sends = match n {
                0 => block < 300,
                1 => block % 100 < 80,
                _ => false,
            };
            if sends {
                let at = media.timestamp(first + block * BLOCK as i64);
                writer.put(at, &[0.5; BLOCK]);
            }
        }
        let mut add = |front: &mut MixerFront, n: usize| {
            let offset = LinkOffset::automatic(48_000, 480);
            let map = vec![Some(0), (n != 1).then_some(0)];
            let reader = readers[n].clone();
            let config = FeedConfig::new(reader, clock.clone(), media, offset, 1, map);
            all.push(front.add(config).unwrap());
        };
        match block {
            30 => add(&mut front, 0),
            100 => add(&mut front, 2),
            150 => assert!(front.remove_unheard(all[1].0)),
            160 => add(&mut front, 1),
            250 => front.remove(all[2].0),
            _ => front.collect(),
        }
        let now = began + block * 10_000_000;
        allocated += counted(|| guard.render(&mut mixer, &mut data, now + 5_000_000, 5_000_000));
    }
    assert_eq!(allocated, 0);
    let starts: Vec<FeedStart> = all.iter().map(|(_, stats)| stats.start()).collect();
    use FeedStart::{Began, Never};
    assert_eq!(starts, [Began, Never, Began]);
}

/// A thread that measures makes no system call, so it can take no lock that another holds, nor
/// wait for anything else: from a point on the kernel ends the program at the first one it makes.
///
/// Not by the kernel's count of the times the thread gave up the processor of its own will
/// (`voluntary_ctxt_switches`): the kernel counts there too that it moved a page of the
/// program's memory, or took it back, and let the thread wait for it. On a machine short of
/// memory that happens to a thread that only reads and writes.
#[cfg(target_os = "linux")]
mod system_calls {
    use std::process::Command;
    use std::sync::atomic::{AtomicU32, Ordering};
    use std::sync::Arc;

    use super::*;

    /// Set for this test program run as the one the kernel may end: "measures", or "calls" for
    /// a thread that does make a system call.
    const AS: &str = "ANYWAY_ROUTE_LEVELS_CHILD";
    const DONE: &str = "measured to the end";
    /// The signal that ends a program for a system call it may not make.
    const SIGSYS: i32 = 31;

    #[repr(C)]
    struct Instruction {
        code: u16,
        jt: u8,
        jf: u8,
        k: u32,
    }

    #[repr(C)]
    struct Program {
        len: u16,
        filter: *const Instruction,
    }

    extern "C" {
        fn prctl(option: i32, ...) -> i32;
    }

    /// From here on any system call of this thread ends the program. A filter, not the strict
    /// mode, which a container (it has a filter already) refuses.
    fn forbid_system_calls() {
        const PR_SET_NO_NEW_PRIVS: i32 = 38;
        const PR_SET_SECCOMP: i32 = 22;
        const SECCOMP_MODE_FILTER: usize = 2;
        const SECCOMP_RET_KILL_PROCESS: u32 = 0x8000_0000;
        const BPF_RET: u16 = 0x06;
        let all = [Instruction {
            code: BPF_RET,
            jt: 0,
            jf: 0,
            k: SECCOMP_RET_KILL_PROCESS,
        }];
        let program = Program {
            len: 1,
            filter: all.as_ptr(),
        };
        // SAFETY: the arguments are those of prctl(2) for these options, each a word wide; the
        // program and its one instruction outlive the calls, and the kernel keeps a copy.
        unsafe {
            assert_eq!(
                prctl(PR_SET_NO_NEW_PRIVS, 1usize, 0usize, 0usize, 0usize),
                0
            );
            let program = std::ptr::from_ref(&program);
            assert_eq!(prctl(PR_SET_SECCOMP, SECCOMP_MODE_FILTER, program), 0);
        }
    }

    /// Runs `name` of this program again as `what`: whether it came to its end, and the signal
    /// that ended it.
    fn child(name: &str, what: &str) -> (bool, Option<i32>) {
        use std::os::unix::process::ExitStatusExt;
        let out = Command::new(std::env::current_exe().unwrap())
            .args([name, "--exact", "--nocapture"])
            .env(AS, what)
            .output()
            .unwrap();
        let said = String::from_utf8_lossy(&out.stdout).contains(DONE);
        (said && out.status.success(), out.status.signal())
    }

    #[test]
    fn a_thread_that_measures_makes_no_system_call() {
        if let Ok(what) = std::env::var(AS) {
            return measures(what == "calls");
        }
        let name = "system_calls::a_thread_that_measures_makes_no_system_call";
        assert_eq!(
            child(name, "calls"),
            (false, Some(SIGSYS)),
            "it would be seen"
        );
        assert_eq!(child(name, "measures"), (true, None));
    }

    /// Measures for a while on a thread that may make no system call, and ends the program.
    fn measures(and_calls: bool) {
        let blocks = if and_calls { 1_000 } else { 200_000 };
        let (levels, mut tap) = Levels::new(8);
        let hub = Arc::new(LevelHub::default());
        hub.set_points(Points {
            outputs: Some(levels.into()),
            ..Points::default()
        });
        let mut reader = LevelReader::new(hub);
        reader.watch(true);
        let done = Arc::new(AtomicU32::new(0));
        let d = done.clone();
        std::thread::spawn(move || {
            let block = vec![0.25f32; 48 * 8];
            forbid_system_calls();
            for _ in 0..blocks {
                tap.measure(std::hint::black_box(&block));
            }
            if and_calls {
                std::thread::yield_now();
            }
            d.store(1, Ordering::Release);
            // Even its end would be a system call: the program ends without it.
            loop {
                std::hint::spin_loop();
            }
        });
        let plan = LevelPlan {
            outputs: 8,
            ..LevelPlan::default()
        };
        // Read as fast as it can be, so that any lock between the two would be fought for: one
        // that has to be waited for is a system call.
        let mut heard = false;
        while done.load(Ordering::Acquire) == 0 {
            heard |= reader.read(&plan).outputs.iter().any(Option::is_some);
        }
        assert!(heard, "it was measured while somebody watched");
        println!("{DONE}");
        std::process::exit(0);
    }
}

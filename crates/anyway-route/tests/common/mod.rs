// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

//! What a test in real time needs to tell its own breaks from a busy machine's.

/// What each thread of this program has waited for a processor so far, in ns, as the system
/// counts it (Linux; nothing elsewhere).
pub fn waits() -> std::collections::BTreeMap<std::ffi::OsString, u64> {
    let tasks = std::fs::read_dir("/proc/self/task").into_iter().flatten();
    let wait = |task: std::fs::DirEntry| {
        let line = std::fs::read_to_string(task.path().join("schedstat")).ok()?;
        let ns = line.split_whitespace().nth(1)?.parse().ok()?;
        Some((task.file_name(), ns))
    };
    tasks.flatten().filter_map(wait).collect()
}

/// The most any thread has waited since `before`, in ms.
pub fn waited_ms(before: &std::collections::BTreeMap<std::ffi::OsString, u64>) -> u64 {
    let more = |(task, ns): (std::ffi::OsString, u64)| {
        ns.saturating_sub(before.get(&task).copied().unwrap_or(0))
    };
    waits().into_iter().map(more).max().unwrap_or(0) / 1_000_000
}

/// A break in a time in which a thread waited this long for a processor may be the machine's.
pub const WAITED_MS: u64 = 10;

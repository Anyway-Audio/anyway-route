// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

//! Keeping the program's memory in place, on Linux.
//!
//! On a machine short of memory the kernel takes pages of a program back, its code first, which
//! it can read again from the disk; with swap its data too. An audio thread that needs one then
//! waits for the disk: seconds, on an SD card. So what the program uses is locked. Only what it
//! uses (`MCL_ONFAULT`), which takes no more memory: locked at once, every thread's reserved
//! stack would be filled, some three times as much.
//!
//! Only where the system sets no limit to it (docs/service.md). The kernel counts what is
//! reserved against the limit, not what is used, and it refuses any new memory past it: a
//! program that locked under a limit would come to its end at some later allocation.

/// Locks what the program uses and will use. The line to say when it is not locked.
#[cfg(target_os = "linux")]
pub fn in_place() -> Option<String> {
    let why = match limit() {
        None => match lock_on_use() {
            Ok(()) => return None,
            Err(e) => e.to_string(),
        },
        Some(bytes) => format!("this user may lock {} MB", bytes / (1024 * 1024)),
    };
    Some(format!(
        "memory: not locked ({why}); the sound may break up if this computer runs short of memory. docs/service.md says how to allow it"
    ))
}

/// Elsewhere nothing is locked, nor said: no other system locks what is in use in one call.
#[cfg(not(target_os = "linux"))]
pub fn in_place() -> Option<String> {
    None
}

/// How much this process may lock, in bytes; None: as much as it likes.
#[cfg(target_os = "linux")]
fn limit() -> Option<libc::rlim_t> {
    let read = |file| std::fs::read_to_string(file).unwrap_or_default();
    if may_ignore_the_limit(&read("/proc/self/status"), &read("/proc/self/uid_map")) {
        return None;
    }
    let mut l = libc::rlimit {
        rlim_cur: 0,
        rlim_max: 0,
    };
    // SAFETY: getrlimit writes the one structure given; setrlimit reads it. A soft limit under
    // the hard one is the user's own to raise.
    unsafe {
        if libc::getrlimit(libc::RLIMIT_MEMLOCK, &mut l) != 0 {
            return Some(0);
        }
        if l.rlim_max == libc::RLIM_INFINITY && l.rlim_cur != l.rlim_max {
            l.rlim_cur = l.rlim_max;
            if libc::setrlimit(libc::RLIMIT_MEMLOCK, &l) != 0 {
                return Some(0);
            }
        }
    }
    (l.rlim_cur != libc::RLIM_INFINITY).then_some(l.rlim_cur)
}

/// Whether a process with this `/proc/self/status` and `/proc/self/uid_map` has `CAP_IPC_LOCK`,
/// for which there is no limit. The system's own only: in a user namespace (a container without
/// root) a process shows the right and is held to the limit all the same.
#[cfg(target_os = "linux")]
fn may_ignore_the_limit(status: &str, uid_map: &str) -> bool {
    const CAP_IPC_LOCK: u64 = 14;
    let caps = status.lines().find_map(|l| l.strip_prefix("CapEff:"));
    let caps = caps.and_then(|c| u64::from_str_radix(c.trim(), 16).ok());
    let everyone = u32::MAX.to_string();
    let own = uid_map.split_whitespace().eq(["0", "0", everyone.as_str()]);
    own && caps.is_some_and(|c| c >> CAP_IPC_LOCK & 1 == 1)
}

#[cfg(target_os = "linux")]
fn lock_on_use() -> std::io::Result<()> {
    // SAFETY: changes no memory's content or address, only that it stays. Linux 4.4 or newer
    // (an older one answers that the flag is not known).
    let r = unsafe { libc::mlockall(libc::MCL_CURRENT | libc::MCL_FUTURE | libc::MCL_ONFAULT) };
    match r {
        0 => Ok(()),
        _ => Err(std::io::Error::last_os_error()),
    }
}

#[cfg(all(test, target_os = "linux"))]
mod tests {
    use super::may_ignore_the_limit;

    #[test]
    fn the_right_to_lock_without_a_limit_is_read_from_the_status() {
        for (caps, may) in [
            ("0000000000000000", false),
            ("0000000000004000", true),
            ("000001ffffffffff", true),
            // The two the system unit gives: ports under 1024, and real-time priority.
            ("0000000000800400", false),
            ("what", false),
        ] {
            let status = format!("Name:\tx\nCapPrm:\t{caps}\nCapEff:\t{caps}\nThreads:\t1\n");
            let system = "         0          0 4294967295\n";
            assert_eq!(may_ignore_the_limit(&status, system), may, "{caps}");
            // In a container without root.
            let container = "         0       1000          1\n         1     524288      65536\n";
            assert!(!may_ignore_the_limit(&status, container));
            assert!(!may_ignore_the_limit(&status, ""));
        }
        assert!(!may_ignore_the_limit("", "0 0 4294967295"));
    }
}

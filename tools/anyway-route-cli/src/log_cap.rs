// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

//! A cap on the program's output file under launchd (macOS). The agent's plist sends standard
//! output and error to one file (`~/Library/Logs/anyway-route/output.log`), which launchd
//! opens for appending and never rotates. While `run` runs, the program looks at that file
//! every [`LOOK`]; when it is over [`MOST_BYTES`], the file is renamed to `<name>.1` (an
//! older one is replaced) and a new file is opened in its place on standard output and error.
//! So at most about twice [`MOST_BYTES`] stays on disk. Nothing is done when the output is a
//! terminal, a pipe or the journal, a file not opened for appending (a shell's `>`), or a
//! file of another user.

use std::os::fd::RawFd;
use std::time::Duration;

/// The size over which the output file is rotated.
pub const MOST_BYTES: u64 = 5 * 1024 * 1024;
/// How often it is looked at.
pub const LOOK: Duration = Duration::from_secs(60);

fn fstat(fd: RawFd) -> std::io::Result<libc::stat> {
    let mut st = std::mem::MaybeUninit::<libc::stat>::zeroed();
    // SAFETY: st is a valid out pointer for fstat.
    if unsafe { libc::fstat(fd, st.as_mut_ptr()) } != 0 {
        return Err(std::io::Error::last_os_error());
    }
    // SAFETY: fstat succeeded, so it filled st.
    Ok(unsafe { st.assume_init() })
}

/// The path of the file `fd` is open on (F_GETPATH).
fn fd_path(fd: RawFd) -> std::io::Result<std::ffi::CString> {
    let mut buf = vec![0u8; libc::PATH_MAX as usize];
    // SAFETY: F_GETPATH writes at most PATH_MAX bytes, NUL included, into buf.
    if unsafe { libc::fcntl(fd, libc::F_GETPATH, buf.as_mut_ptr()) } == -1 {
        return Err(std::io::Error::last_os_error());
    }
    let end = buf.iter().position(|b| *b == 0).unwrap_or(buf.len());
    buf.truncate(end);
    std::ffi::CString::new(buf).map_err(std::io::Error::other)
}

/// When the file `fds[0]` is open on is a regular file of this user, opened for appending and
/// over `most` bytes: renames it to `<path>.1` and opens a new, empty file at its path on each
/// of `fds` that is open on the same file. True when it did.
///
/// `base`, when given, is the path the output was first found at: a file at any other path
/// (the older copy, which the descriptors would still be on had a new file not been made in
/// its place) is never rotated, so no `.1.1` is ever made.
pub fn rotate(fds: &[RawFd], most: u64, base: Option<&std::ffi::CStr>) -> std::io::Result<bool> {
    let Some(&first) = fds.first() else {
        return Ok(false);
    };
    let st = fstat(first)?;
    // SAFETY: getuid has no preconditions and cannot fail.
    let me = unsafe { libc::getuid() };
    if st.st_mode & libc::S_IFMT != libc::S_IFREG
        || u64::try_from(st.st_size).unwrap_or(0) <= most
        || st.st_uid != me
    {
        return Ok(false);
    }
    // SAFETY: F_GETFL takes no argument.
    let flags = unsafe { libc::fcntl(first, libc::F_GETFL) };
    if flags == -1 {
        return Err(std::io::Error::last_os_error());
    }
    if flags & libc::O_APPEND == 0 {
        return Ok(false);
    }
    let path = fd_path(first)?;
    if base.is_some_and(|b| b != path.as_c_str()) {
        return Ok(false);
    }
    let mut older = path.as_bytes().to_vec();
    older.extend_from_slice(b".1");
    let older = std::ffi::CString::new(older).map_err(std::io::Error::other)?;
    // SAFETY: both are NUL-terminated paths.
    if unsafe { libc::rename(path.as_ptr(), older.as_ptr()) } != 0 {
        return Err(std::io::Error::last_os_error());
    }
    // A new file only: never one that appeared at the path meanwhile, nor a link.
    // SAFETY: path is NUL-terminated; the mode is passed as the variadic argument open takes.
    let new = unsafe {
        libc::open(
            path.as_ptr(),
            libc::O_WRONLY
                | libc::O_APPEND
                | libc::O_CREAT
                | libc::O_EXCL
                | libc::O_NOFOLLOW
                | libc::O_CLOEXEC,
            libc::c_uint::from(0o600u16),
        )
    };
    if new == -1 {
        let e = std::io::Error::last_os_error();
        // Put the file back where it was, so that the output goes on at its own path.
        // SAFETY: both are NUL-terminated paths.
        unsafe { libc::rename(older.as_ptr(), path.as_ptr()) };
        return Err(e);
    }
    for &fd in fds {
        let same = fstat(fd).is_ok_and(|s| s.st_dev == st.st_dev && s.st_ino == st.st_ino);
        // SAFETY: new and fd are open descriptors; dup2 replaces fd with a copy of new.
        if same && unsafe { libc::dup2(new, fd) } == -1 {
            let e = std::io::Error::last_os_error();
            // SAFETY: new is ours.
            unsafe { libc::close(new) };
            return Err(e);
        }
    }
    // SAFETY: new is ours, and each fd that was the old file is now a copy of it.
    unsafe { libc::close(new) };
    Ok(true)
}

/// Looks at standard output and error every [`LOOK`] (and at once), on a thread of its own,
/// and rotates them as [`rotate`] says; a rotation is said in the new file.
pub fn watch() {
    let _ = std::thread::Builder::new()
        .name("anyway-output-cap".into())
        .spawn(|| {
            // Where the output is at the first look: the only path rotated.
            let base = fd_path(libc::STDOUT_FILENO).ok();
            loop {
            if let Ok(true) = rotate(&[libc::STDOUT_FILENO, libc::STDERR_FILENO], MOST_BYTES, base.as_deref()) {
                eprintln!(
                    "anyway-route: the output file was over {} MiB, so it started again; the earlier output is in the same file name with .1",
                    MOST_BYTES / (1024 * 1024)
                );
            }
            std::thread::sleep(LOOK);
            }
        });
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;
    use std::os::fd::AsRawFd;

    fn dir(name: &str) -> std::path::PathBuf {
        let d = std::env::temp_dir().join(format!("anyway-log-cap-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    fn appended(path: &std::path::Path) -> std::fs::File {
        std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(path)
            .unwrap()
    }

    #[test]
    fn a_file_over_the_cap_is_rotated_keeping_one_older_and_written_anew() {
        let d = dir("over");
        let path = d.join("output.log");
        let (mut out, mut err) = (appended(&path), appended(&path));
        out.write_all(&[b'a'; 100]).unwrap();
        assert!(rotate(&[out.as_raw_fd(), err.as_raw_fd()], 50, None).unwrap());
        assert_eq!(
            std::fs::metadata(d.join("output.log.1")).unwrap().len(),
            100
        );
        assert_eq!(std::fs::metadata(&path).unwrap().len(), 0);
        out.write_all(b"x").unwrap();
        err.write_all(b"y").unwrap();
        assert_eq!(std::fs::read(&path).unwrap(), b"xy");
        assert_eq!(
            std::fs::metadata(d.join("output.log.1")).unwrap().len(),
            100
        );

        // Again: the older copy is replaced, never a third kept.
        out.write_all(&[b'b'; 60]).unwrap();
        assert!(rotate(&[out.as_raw_fd(), err.as_raw_fd()], 50, None).unwrap());
        assert_eq!(std::fs::metadata(d.join("output.log.1")).unwrap().len(), 62);
        assert_eq!(std::fs::read_dir(&d).unwrap().count(), 2);
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn a_file_under_the_cap_or_not_appended_is_left_alone() {
        let d = dir("left");
        let path = d.join("output.log");
        let mut out = appended(&path);
        out.write_all(&[b'a'; 50]).unwrap();
        assert!(!rotate(&[out.as_raw_fd()], 50, None).unwrap());
        // Written as a shell's `>` does: not appended, so never rotated (its offset would
        // leave a hole).
        let plain_path = d.join("plain.log");
        let mut plain = std::fs::File::create(&plain_path).unwrap();
        plain.write_all(&[b'a'; 100]).unwrap();
        assert!(!rotate(&[plain.as_raw_fd()], 50, None).unwrap());
        assert!(!d.join("output.log.1").exists() && !d.join("plain.log.1").exists());
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn a_descriptor_left_on_the_older_copy_is_never_rotated_again() {
        let d = dir("older");
        let base = d.join("output.log");
        std::fs::write(&base, b"").unwrap();
        let base = std::fs::canonicalize(&base).unwrap();
        let older = d.join("output.log.1");
        let mut out = appended(&older);
        out.write_all(&[b'a'; 100]).unwrap();
        let base = std::ffi::CString::new(base.as_os_str().as_encoded_bytes()).unwrap();
        assert!(!rotate(&[out.as_raw_fd()], 50, Some(&base)).unwrap());
        assert!(!d.join("output.log.1.1").exists());
        // At the path it was found at, it is rotated as before.
        let mut at_base = appended(std::path::Path::new(base.to_str().unwrap()));
        at_base.write_all(&[b'b'; 100]).unwrap();
        assert!(rotate(&[at_base.as_raw_fd()], 50, Some(&base)).unwrap());
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn only_the_descriptors_on_the_rotated_file_are_moved() {
        let d = dir("other");
        let path = d.join("output.log");
        let other_path = d.join("other.log");
        let mut out = appended(&path);
        let mut other = appended(&other_path);
        out.write_all(&[b'a'; 100]).unwrap();
        assert!(rotate(&[out.as_raw_fd(), other.as_raw_fd()], 50, None).unwrap());
        other.write_all(b"z").unwrap();
        assert_eq!(std::fs::read(&other_path).unwrap(), b"z");
        assert_eq!(std::fs::metadata(&path).unwrap().len(), 0);
        let _ = std::fs::remove_dir_all(&d);
    }
}

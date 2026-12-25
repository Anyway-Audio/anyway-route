// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

//! One running app per person, on macOS: a second start gives its arguments to the first and ends.
//! (On Linux and Windows tauri-plugin-single-instance does this over the session bus and a window
//! message. Here it uses a socket of a fixed name in /tmp, where any other user of the computer can
//! put one, and the app would end at each start.)
//!
//! In the app's own folder, which only its person can write: `one.lock`, held by the first for as
//! long as it runs, and `one.sock`, on which it listens.

use std::fs::{DirBuilder, File, TryLockError};
use std::io::{self, Read, Write};
use std::os::unix::fs::{DirBuilderExt, PermissionsExt};
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::Path;
use std::time::{Duration, Instant};

/// How long a second start waits for a first that is only just starting itself.
const WAIT: Duration = Duration::from_secs(3);
/// The longest arguments taken.
const MOST: u64 = 64 * 1024;

pub enum One {
    /// This is the first. Held until the app ends.
    First(#[cfg_attr(test, allow(dead_code))] File),
    /// Another runs, and has the arguments.
    Second,
}

/// Whether this start is the first with `folder`; if so, `told` gets the arguments of each later
/// one. An error: it cannot be known, and the app runs.
pub fn start(
    folder: &Path,
    args: &[String],
    told: impl Fn(Vec<String>) + Send + 'static,
) -> io::Result<One> {
    if !folder.exists() {
        DirBuilder::new()
            .recursive(true)
            .mode(0o700)
            .create(folder)?;
    }
    let lock = File::create(folder.join("one.lock"))?;
    let path = folder.join("one.sock");
    match lock.try_lock() {
        Ok(()) => {}
        Err(TryLockError::WouldBlock) => {
            tell(&path, args)?;
            return Ok(One::Second);
        }
        Err(TryLockError::Error(e)) => return Err(e),
    }
    // The lock is this one's, so a socket still there is a dead app's.
    let _ = std::fs::remove_file(&path);
    let listener = UnixListener::bind(&path)?;
    std::fs::set_permissions(&path, PermissionsExt::from_mode(0o600))?;
    std::thread::spawn(move || {
        for stream in listener.incoming().flatten() {
            let _ = stream.set_read_timeout(Some(WAIT));
            let mut text = String::new();
            if stream.take(MOST).read_to_string(&mut text).is_ok() {
                told(text.split_terminator('\0').map(String::from).collect());
            }
        }
    });
    Ok(One::First(lock))
}

fn tell(path: &Path, args: &[String]) -> io::Result<()> {
    let end = Instant::now() + WAIT;
    let mut stream = loop {
        match UnixStream::connect(path) {
            Ok(stream) => break stream,
            Err(e) if Instant::now() > end => return Err(e),
            Err(_) => std::thread::sleep(Duration::from_millis(50)),
        }
    };
    let text: String = args.iter().map(|a| format!("{a}\0")).collect();
    stream.write_all(text.as_bytes())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::mpsc::channel;

    fn args(of: &[&str]) -> Vec<String> {
        of.iter().map(|a| a.to_string()).collect()
    }

    #[test]
    fn a_second_start_gives_its_arguments_to_the_first() {
        // Short: a socket's path has 104 bytes at most on macOS.
        let folder = std::env::temp_dir().join(format!("aw-one-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&folder);
        let (to, heard) = channel();
        let tell = move |a| to.send(a).unwrap();
        let first = start(&folder, &args(&["app"]), tell.clone()).unwrap();
        assert!(matches!(first, One::First(_)));
        let mode = |p: &Path| std::fs::metadata(p).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode(&folder), 0o700);
        assert_eq!(mode(&folder.join("one.sock")), 0o600);

        let more = args(&["app", "--engine", "192.0.2.10", ""]);
        let second = start(&folder, &more, |_| unreachable!()).unwrap();
        assert!(matches!(second, One::Second));
        assert_eq!(heard.recv_timeout(WAIT).unwrap(), more);

        // The first is gone, and has left its socket behind.
        drop(first);
        assert!(folder.join("one.sock").exists());
        assert!(matches!(start(&folder, &[], tell).unwrap(), One::First(_)));
        std::fs::remove_dir_all(&folder).unwrap();
    }
}

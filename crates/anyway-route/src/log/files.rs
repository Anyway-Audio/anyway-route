// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

//! The log's two files: the one written, and the full one before it. One program writes them at a
//! time. A write that fails leaves no half line: the file is cut back to its last whole one.

use std::fs::{File, OpenOptions};
use std::io::{Error, ErrorKind, Read, Result, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::time::Duration;

/// How long a file that cannot be renamed is written on before that is tried again.
const AGAIN_MS: u64 = 60_000;

pub struct Files {
    path: PathBuf,
    old: PathBuf,
    /// The file is renamed before it would pass this.
    limit: u64,
    file: Option<File>,
    /// Its length up to the last whole line.
    len: u64,
    rename_at_ms: u64,
}

impl Files {
    pub fn new(path: PathBuf, old: PathBuf, limit: u64) -> Files {
        Files {
            path,
            old,
            limit,
            file: None,
            len: 0,
            rename_at_ms: 0,
        }
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    /// Opens the file for this program alone. A last line that was cut short (a full disk, a power
    /// cut) is ended, so that the next one stands by itself.
    pub fn open(&mut self) -> Result<()> {
        if let Some(dir) = self.path.parent().filter(|d| !d.as_os_str().is_empty()) {
            std::fs::create_dir_all(dir)?;
        }
        let mut file = own(&self.path)?;
        let len = file.seek(SeekFrom::End(0))?;
        self.len = len;
        if len > 0 {
            file.seek(SeekFrom::Start(len - 1))?;
            let mut last = [0];
            file.read_exact(&mut last)?;
            if last != *b"\n" {
                file.write_all(b"\n")?;
                self.len += 1;
            }
        }
        self.file = Some(file);
        Ok(())
    }

    /// Whether the open file is no longer the one at its path: it was deleted or moved away.
    /// The next write begins a new one.
    pub fn is_gone(&mut self) -> bool {
        let Some(file) = &self.file else {
            return false;
        };
        let gone = match std::fs::metadata(&self.path) {
            #[cfg(unix)]
            Ok(there) => {
                use std::os::unix::fs::MetadataExt;
                file.metadata()
                    .is_ok_and(|own| (own.dev(), own.ino()) != (there.dev(), there.ino()))
            }
            #[cfg(not(unix))]
            Ok(_) => {
                let _ = file;
                false
            }
            Err(e) => e.kind() == ErrorKind::NotFound,
        };
        if gone {
            self.file = None;
        }
        gone
    }

    /// Writes whole lines, or nothing of them.
    pub fn write(&mut self, lines: &[u8], now_ms: u64) -> Result<()> {
        if self.file.is_none() {
            self.open()?;
        }
        if self.len > 0 && self.len + lines.len() as u64 > self.limit {
            self.start_afresh(lines.len() as u64, now_ms)?;
        }
        let Some(file) = &mut self.file else {
            return Err(Error::other("not open"));
        };
        let written = file
            .seek(SeekFrom::Start(self.len))
            .and_then(|_| file.write_all(lines));
        if written.is_err() {
            // Where even that fails, the next open ends the half line.
            if file.set_len(self.len).is_err() {
                self.file = None;
            }
            return written;
        }
        self.len += lines.len() as u64;
        Ok(())
    }

    /// The full file becomes the old one. When it cannot be renamed (another program holds it),
    /// it is written on, to twice its limit.
    fn start_afresh(&mut self, more: u64, now_ms: u64) -> Result<()> {
        let mut why = ErrorKind::StorageFull.into();
        if now_ms >= self.rename_at_ms {
            self.sync();
            self.file = None;
            match std::fs::rename(&self.path, &self.old) {
                Ok(()) => return self.open(),
                Err(e) => why = e,
            }
            self.rename_at_ms = now_ms + AGAIN_MS;
            self.open()?;
        }
        if self.len + more <= 2 * self.limit {
            return Ok(());
        }
        Err(why)
    }

    /// Has the system put what was written on the disk.
    pub fn sync(&self) {
        if let Some(file) = &self.file {
            let _ = file.sync_data();
        }
    }
}

/// Opens a file for reading and writing, and refuses it to other writers. Readers are let in.
#[cfg(windows)]
fn own(path: &Path) -> Result<File> {
    use std::os::windows::fs::OpenOptionsExt;
    const FILE_SHARE_READ: u32 = 1;
    const FILE_SHARE_DELETE: u32 = 4;
    let mut how = OpenOptions::new();
    how.read(true).write(true).create(true).truncate(false);
    how.share_mode(FILE_SHARE_READ | FILE_SHARE_DELETE);
    how.open(path)
}

#[cfg(not(windows))]
fn own(path: &Path) -> Result<File> {
    let mut how = OpenOptions::new();
    how.read(true).write(true).create(true).truncate(false);
    let file = how.open(path)?;
    match file.try_lock() {
        Err(std::fs::TryLockError::WouldBlock) => Err(ErrorKind::ResourceBusy.into()),
        // A file system without locks: it is written all the same.
        _ => Ok(file),
    }
}

/// Whether opening failed because another program writes the file.
pub fn is_held(e: &Error) -> bool {
    const ERROR_SHARING_VIOLATION: i32 = 32;
    e.kind() == ErrorKind::ResourceBusy
        || (cfg!(windows) && e.raw_os_error() == Some(ERROR_SHARING_VIOLATION))
}

/// How long until a write that failed is tried again.
pub const RETRY: Duration = Duration::from_millis(AGAIN_MS);

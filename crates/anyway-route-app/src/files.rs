// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

//! A file the core keeps, written whole and put in place (a stop halfway leaves the old one),
//! out of the way of the locks the screens wait on: the text is made where the change is, and
//! written after, in the order it was made (a later text is never overwritten by an earlier).

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Mutex, OnceLock, PoisonError};

/// What takes a text and its number to be written on a thread of its own.
type Hand = Box<dyn Fn(u64, String) + Send + Sync>;

pub struct Kept {
    path: PathBuf,
    /// The next text's number.
    next: AtomicU64,
    /// The number of the text written last: taken while writing.
    written: Mutex<u64>,
    /// Why the last write failed; None when it did not.
    trouble: Mutex<Option<String>>,
    /// Nothing is written: another app keeps the file.
    only_read: AtomicBool,
    /// Who writes in place of the thread a text is made on; none: that thread itself.
    hand: OnceLock<Hand>,
}

impl Kept {
    pub fn new(path: PathBuf) -> Kept {
        Kept {
            path,
            next: AtomicU64::new(1),
            written: Mutex::new(0),
            trouble: Mutex::new(None),
            only_read: AtomicBool::new(false),
            hand: OnceLock::new(),
        }
    }

    pub fn path(&self) -> &std::path::Path {
        &self.path
    }

    /// From now on nothing is written.
    pub fn only_read(&self) {
        self.only_read.store(true, Ordering::SeqCst);
    }

    /// A number for a text made now (where the change is, under its lock): its order.
    pub fn number(&self) -> u64 {
        self.next.fetch_add(1, Ordering::SeqCst)
    }

    /// From now on [`Kept::keep`] gives each text to `hand`, which returns at once and has
    /// [`Kept::write`] called on a thread that may wait for the disk. Once.
    pub fn by(&self, hand: impl Fn(u64, String) + Send + Sync + 'static) {
        let _ = self.hand.set(Box::new(hand));
    }

    /// `text`, numbered `number`, is to be in the file: written here, or by who does
    /// ([`Kept::by`]).
    pub fn keep(&self, number: u64, text: String) {
        match self.hand.get() {
            Some(hand) => hand(number, text),
            None => self.write(number, &text),
        }
    }

    /// Writes `text`, numbered `number`, unless a later one is written already. The same one may
    /// be tried again.
    pub fn write(&self, number: u64, text: &str) {
        let mut written = self.written.lock().unwrap_or_else(PoisonError::into_inner);
        if number < *written || self.only_read.load(Ordering::SeqCst) {
            return;
        }
        let trouble = put(&self.path, text).err().map(|e| e.to_string());
        *self.trouble.lock().unwrap_or_else(PoisonError::into_inner) = trouble;
        *written = number;
    }

    /// Why what was to be written last is not in the file; None when it is.
    pub fn trouble(&self) -> Option<String> {
        self.trouble
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }
}

/// `options` for a file of the app's own: made readable by the user alone (names of a site's
/// devices are in it). On Windows the user's folders are already.
pub(crate) fn private(options: &mut std::fs::OpenOptions) -> &mut std::fs::OpenOptions {
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(options, 0o600);
    options
}

/// Writes `text` beside `path`, syncs it, puts it in place by a rename, and syncs the folder:
/// a loss of power then leaves the old file or the new one, never an empty one (a rename can
/// reach the disk before the bytes of a file that was not synced).
fn put(path: &std::path::Path, text: &str) -> std::io::Result<()> {
    use std::io::Write;
    let part = path.with_extension("part");
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create(true).truncate(true);
    let mut file = private(&mut options).open(&part)?;
    file.write_all(text.as_bytes())?;
    file.sync_all()?;
    synced(&part);
    drop(file);
    std::fs::rename(&part, path)?;
    // Best effort: a folder is opened to sync on Unix only.
    #[cfg(unix)]
    if let Some(dir) = path.parent() {
        if let Ok(d) = std::fs::File::open(dir) {
            let _ = d.sync_all();
            synced(dir);
        }
    }
    Ok(())
}

/// A path was synced (kept only in tests, by thread).
fn synced(path: &std::path::Path) {
    #[cfg(test)]
    SYNCED.with(|s| s.borrow_mut().push(path.to_path_buf()));
    #[cfg(not(test))]
    let _ = path;
}

#[cfg(test)]
thread_local! {
    static SYNCED: std::cell::RefCell<Vec<PathBuf>> = const { std::cell::RefCell::new(Vec::new()) };
}

#[cfg(test)]
mod tests {
    use super::*;

    // System review 2026-12-22, finding 10.
    #[test]
    fn a_text_is_synced_before_it_is_put_in_place_and_its_folder_after() {
        let dir = std::env::temp_dir().join(format!("anyway-kept-sync-{}", std::process::id()));
        let _ = std::fs::create_dir_all(&dir);
        let kept = Kept::new(dir.join("f.txt"));
        SYNCED.with(|s| s.borrow_mut().clear());
        kept.write(kept.number(), "kept");
        let synced = SYNCED.with(|s| std::mem::take(&mut *s.borrow_mut()));
        assert_eq!(synced[0], dir.join("f.part"));
        #[cfg(unix)]
        assert_eq!(synced[1..], *std::slice::from_ref(&dir));
        assert_eq!(std::fs::read_to_string(dir.join("f.txt")).unwrap(), "kept");
        assert!(!dir.join("f.part").exists());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn an_earlier_text_written_after_a_later_one_is_not_kept() {
        let dir = std::env::temp_dir().join(format!("anyway-kept-{}", std::process::id()));
        let _ = std::fs::create_dir_all(&dir);
        let kept = Kept::new(dir.join("f.txt"));
        let (a, b) = (kept.number(), kept.number());
        kept.write(b, "later");
        kept.write(a, "earlier");
        assert_eq!(std::fs::read_to_string(dir.join("f.txt")).unwrap(), "later");
        let _ = std::fs::remove_dir_all(&dir);
    }
}

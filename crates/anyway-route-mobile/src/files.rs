// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

//! A file the core keeps, written whole and put in place (a stop halfway leaves the old one),
//! out of the way of the locks the screens wait on: the text is made where the change is, and
//! written after, in the order it was made (a later text is never overwritten by an earlier).

use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Mutex, PoisonError};

pub struct Kept {
    path: PathBuf,
    /// The next text's number.
    next: AtomicU64,
    /// The number of the text written last: taken while writing.
    written: Mutex<u64>,
}

impl Kept {
    pub fn new(path: PathBuf) -> Kept {
        Kept {
            path,
            next: AtomicU64::new(1),
            written: Mutex::new(0),
        }
    }

    /// A number for a text made now (where the change is, under its lock): its order.
    pub fn number(&self) -> u64 {
        self.next.fetch_add(1, Ordering::SeqCst)
    }

    /// Writes `text`, numbered `number`, unless a later one is written already.
    pub fn write(&self, number: u64, text: &str) {
        let mut written = self.written.lock().unwrap_or_else(PoisonError::into_inner);
        if number <= *written {
            return;
        }
        let part = self.path.with_extension("part");
        let _ = std::fs::write(&part, text).and_then(|()| std::fs::rename(&part, &self.path));
        *written = number;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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

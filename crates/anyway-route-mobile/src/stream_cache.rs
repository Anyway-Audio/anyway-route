// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

//! The streams last listed, kept in the core's state for the next start: shown, as stale, until
//! an engine is read or SAP heard, so a phone that starts where nothing answers yet still shows
//! what was there. One stream a line: id, name, origin, format and channels, by tabs.

use std::path::PathBuf;
use std::sync::Mutex;

use anyway_route::core::view::{self as model, StreamRow};

/// The file in the core's state directory.
pub const FILE: &str = "streams-last.tsv";

/// The most kept.
pub const MOST: usize = 512;

pub struct StreamCache {
    path: PathBuf,
    /// What the file holds, as written last.
    rows: Mutex<Vec<StreamRow>>,
}

/// A field with no tab or line break in it.
fn field(s: &str) -> String {
    s.chars()
        .map(|c| {
            if c == '\t' || c == '\n' || c == '\r' {
                ' '
            } else {
                c
            }
        })
        .collect()
}

impl StreamCache {
    pub fn load(path: PathBuf) -> StreamCache {
        let text = std::fs::read_to_string(&path).unwrap_or_default();
        let rows = text
            .lines()
            .filter_map(|line| {
                let f: Vec<&str> = line.split('\t').collect();
                let [id, name, origin, format, channels] = f.as_slice() else {
                    return None;
                };
                Some(StreamRow {
                    id: (*id).to_string(),
                    name: (*name).to_string(),
                    display_name: model::display_name(name),
                    origin: (*origin).to_string(),
                    format: (*format).to_string(),
                    channels: channels.parse().ok()?,
                    stale: true,
                })
            })
            .filter(|r| !r.id.is_empty())
            .take(MOST)
            .collect();
        StreamCache {
            path,
            rows: Mutex::new(rows),
        }
    }

    /// The rows kept, each stale.
    pub fn stale(&self) -> Vec<StreamRow> {
        self.rows
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone()
    }

    /// Keeps `rows` (seen now) for the next start; written only when they differ from what is
    /// kept.
    pub fn keep(&self, rows: &[StreamRow]) {
        let kept: Vec<StreamRow> = rows
            .iter()
            .take(MOST)
            .map(|r| StreamRow {
                stale: true,
                ..r.clone()
            })
            .collect();
        let mut held = self
            .rows
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if *held == kept {
            return;
        }
        let text: String = kept
            .iter()
            .map(|r| {
                format!(
                    "{}\t{}\t{}\t{}\t{}\n",
                    field(&r.id),
                    field(&r.name),
                    field(&r.origin),
                    field(&r.format),
                    r.channels
                )
            })
            .collect();
        let part = self.path.with_extension("part");
        let _ = std::fs::write(&part, text).and_then(|()| std::fs::rename(&part, &self.path));
        *held = kept;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn row(id: &str, name: &str) -> StreamRow {
        StreamRow {
            id: id.into(),
            name: name.into(),
            display_name: model::display_name(name),
            origin: "192.0.2.20".into(),
            format: "L24 48 kHz".into(),
            channels: 8,
            stale: false,
        }
    }

    fn temp(tag: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("anyway-streams-{}-{tag}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d.join(FILE)
    }

    #[test]
    fn what_is_kept_is_loaded_again_as_stale() {
        let path = temp("again");
        StreamCache::load(path.clone()).keep(&[
            row("239.69.1.1:5004|A", "A"),
            row("239.69.1.2:5004|B\tC", "B\tC"),
        ]);
        let back = StreamCache::load(path).stale();
        assert_eq!(back.len(), 2);
        assert!(back.iter().all(|r| r.stale));
        assert_eq!(back[0].name, "A");
        assert_eq!(back[0].channels, 8);
        assert_eq!(
            back[1].name, "B C",
            "a tab in a name does not split the line"
        );
    }

    #[test]
    fn lines_that_are_not_rows_are_passed_over() {
        let path = temp("junk");
        std::fs::write(
            &path,
            "junk\n\t\t\t\t2\nx\ty\tz\tw\tmany\n239.69.1.1:5004|A\tA\t\t\t2\n",
        )
        .unwrap();
        let back = StreamCache::load(path).stale();
        assert_eq!(back.len(), 1);
        assert_eq!(back[0].id, "239.69.1.1:5004|A");
    }
}

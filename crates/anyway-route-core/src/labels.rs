// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

//! The Labels a controller gives the face's three objects (SetLabel, AES70-1-2024 8.3.2): kept
//! in their own file beside the patch file, `labels.toml`, so they survive a restart. Not in the
//! patch file: a label is a person's choice, which an older Anyway Route would drop at its next
//! save of the patch (docs/patch-file.md, "Frozen"); in a file of its own an older Anyway Route
//! leaves it alone. See docs/aes70.md, "Labels".

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::patch::check_text_saved;

/// The file beside the patch file that keeps the labels.
pub const LABELS_FILE: &str = "labels.toml";

/// The largest labels file read; a larger one does not read.
const MAX_FILE_BYTES: u64 = 16 * 1024;

/// One of the face's objects that takes a Label.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LabelOf {
    /// The transport object, role `Streams`.
    Streams,
    /// AnywayDevice.
    Device,
    /// AnywayEngine.
    Engine,
}

impl LabelOf {
    /// The key in the file, and the word the history uses.
    pub fn key(self) -> &'static str {
        match self {
            LabelOf::Streams => "streams",
            LabelOf::Device => "device",
            LabelOf::Engine => "engine",
        }
    }
}

/// The labels set, one per object; `None` when none was set (the object then answers as the
/// face says with no label). An empty label is a label set to empty.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Labels {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub streams: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub device: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub engine: Option<String>,
}

impl Labels {
    pub fn get(&self, of: LabelOf) -> Option<&str> {
        self.slot(of).as_deref()
    }

    pub fn set(&mut self, of: LabelOf, label: String) {
        *self.slot_mut(of) = Some(label);
    }

    fn slot(&self, of: LabelOf) -> &Option<String> {
        match of {
            LabelOf::Streams => &self.streams,
            LabelOf::Device => &self.device,
            LabelOf::Engine => &self.engine,
        }
    }

    fn slot_mut(&mut self, of: LabelOf) -> &mut Option<String> {
        match of {
            LabelOf::Streams => &mut self.streams,
            LabelOf::Device => &mut self.device,
            LabelOf::Engine => &mut self.engine,
        }
    }

    /// The file's text: a comment line, then one key per label set.
    pub fn to_text(&self) -> String {
        let body = toml::to_string(self).unwrap_or_default();
        format!("# The Labels set over AES70 (SetLabel), kept by Anyway Route.\n{body}")
    }

    /// Reads the file's text. Refused whole when it is not TOML, has a key it does not know, or
    /// holds a label the patch would refuse as text (too long, a control character).
    pub fn parse(text: &str) -> Result<Labels, String> {
        let labels: Labels = toml::from_str(text).map_err(|e| e.message().to_string())?;
        for of in [LabelOf::Streams, LabelOf::Device, LabelOf::Engine] {
            if let Some(l) = labels.get(of) {
                check_text_saved("label", l).map_err(|e| format!("{}: {e}", of.key()))?;
            }
        }
        Ok(labels)
    }
}

/// The labels file beside the patch file `patch`.
pub fn path_beside(patch: &Path) -> PathBuf {
    patch
        .parent()
        .unwrap_or_else(|| Path::new("."))
        .join(LABELS_FILE)
}

/// Reads the labels at `path`: none when there is no file; none, and the line that says why,
/// when it does not read. A file that does not read is left where it is; the next label set
/// replaces it.
pub fn load(path: &Path) -> (Labels, Option<String>) {
    let read = std::fs::metadata(path).and_then(|m| {
        if m.len() > MAX_FILE_BYTES {
            Err(std::io::Error::other(format!(
                "larger than {MAX_FILE_BYTES} bytes"
            )))
        } else {
            std::fs::read_to_string(path)
        }
    });
    let text = match read {
        Ok(t) => t,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return (Labels::default(), None),
        Err(e) => return (Labels::default(), Some(unread(path, &e.to_string()))),
    };
    match Labels::parse(&text) {
        Ok(l) => (l, None),
        Err(why) => (Labels::default(), Some(unread(path, &why))),
    }
}

fn unread(path: &Path, why: &str) -> String {
    format!(
        "the labels file {} does not read ({why}): the objects' labels start unset, and the next label set replaces the file",
        path.display()
    )
}

/// Writes the labels to `path`, whole or not at all (a synced temporary file renamed over it).
pub fn save(path: &Path, labels: &Labels) -> std::io::Result<()> {
    crate::ident::write_whole(path, labels.to_text().as_bytes())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dir(name: &str) -> PathBuf {
        let d =
            std::env::temp_dir().join(format!("anyway-route-labels-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn labels_round_trip_through_the_file() {
        let d = dir("round");
        let path = d.join(LABELS_FILE);
        assert_eq!(load(&path), (Labels::default(), None));
        let mut l = Labels::default();
        l.set(LabelOf::Device, "Stage left".into());
        l.set(LabelOf::Streams, String::new());
        save(&path, &l).unwrap();
        assert_eq!(load(&path), (l.clone(), None));
        assert_eq!(l.get(LabelOf::Engine), None);
        assert_eq!(l.get(LabelOf::Streams), Some(""));
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn a_file_that_does_not_read_gives_no_labels_and_says_so() {
        let d = dir("bad");
        let path = d.join(LABELS_FILE);
        for bad in [
            "not toml [",
            "other = \"x\"\n",
            "device = \"a\u{7}b\"\n",
            "device = 3\n",
        ] {
            std::fs::write(&path, bad).unwrap();
            let (l, why) = load(&path);
            assert_eq!(l, Labels::default(), "{bad}");
            assert!(why.unwrap().contains("does not read"), "{bad}");
        }
        std::fs::write(&path, "x".repeat(MAX_FILE_BYTES as usize + 1)).unwrap();
        assert!(load(&path).1.unwrap().contains("larger than"));
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn the_file_is_beside_the_patch_file() {
        assert_eq!(
            path_beside(Path::new("/state/patch.toml")),
            Path::new("/state/labels.toml")
        );
    }
}

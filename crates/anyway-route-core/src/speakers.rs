// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

//! What the engine remembers of the Speakers from one start to the next, in a file of its own
//! beside the patch file (`speakers.toml`): which output of the computer they were, so that an
//! engine that starts again does not take another in the place of one pulled out. It is of this
//! computer and not of the patch, so it is not in the patch file. Without the file nothing is
//! known, and the Speakers are the output the computer uses.

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

/// The file beside the patch file.
pub const SPEAKERS_FILE: &str = "speakers.toml";
/// The largest one read.
const MAX_FILE_BYTES: u64 = 64 * 1024;

fn yes() -> bool {
    true
}

fn is_yes(v: &bool) -> bool {
    *v
}

/// What is remembered.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SpeakersWere {
    /// What plays on App 1 and 2 was heard on the speakers, as far as is known; false once the
    /// engine ran without them. Only then is a route on App ever made on the Speakers too.
    #[serde(default = "yes", skip_serializing_if = "is_yes")]
    pub app_heard: bool,
    /// The output they were: the system's ID and name of it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub on: Option<(String, String)>,
    /// The output the computer used then.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub used: Option<String>,
    /// Since which start of the computer (the system's ID of it); None: not known.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub boot: Option<String>,
}

impl Default for SpeakersWere {
    fn default() -> SpeakersWere {
        SpeakersWere {
            app_heard: true,
            on: None,
            used: None,
            boot: None,
        }
    }
}

pub fn path_beside(patch: &Path) -> PathBuf {
    let folder = patch.parent().unwrap_or_else(|| Path::new("."));
    folder.join(SPEAKERS_FILE)
}

/// Reads the file: nothing known when there is none, and the line that says why when it does not
/// read. The next change replaces it.
pub fn load(path: &Path) -> (SpeakersWere, Option<String>) {
    let read = std::fs::metadata(path).and_then(|m| match m.len() > MAX_FILE_BYTES {
        true => Err(std::io::Error::other("it is too large")),
        false => std::fs::read_to_string(path),
    });
    let why = match read {
        Ok(text) => match toml::from_str(&text) {
            Ok(were) => return (were, None),
            Err(e) => e.message().to_string(),
        },
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            return (SpeakersWere::default(), None)
        }
        Err(e) => e.to_string(),
    };
    // What App was heard on is not known: nothing is made louder for a guess.
    let were = SpeakersWere {
        app_heard: false,
        ..SpeakersWere::default()
    };
    let line = format!(
        "{} does not read ({why}): which output the Speakers were is not known",
        path.display()
    );
    (were, Some(line))
}

pub fn save(path: &Path, were: &SpeakersWere) -> std::io::Result<()> {
    let body = toml::to_string(were).map_err(std::io::Error::other)?;
    let text = format!("# Which output the Speakers were, kept by Anyway Route.\n{body}");
    crate::ident::write_whole(path, text.as_bytes())
}

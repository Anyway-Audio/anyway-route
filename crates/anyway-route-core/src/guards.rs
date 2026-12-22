// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

//! The engine's PTP guard a controller sets over AES70 (AnywayEngine's SetTrustedLeaders, F61;
//! SMPTE ER 1009 5.2): the trusted-leader list, kept in its own file beside the patch file,
//! `ptp-guards.toml`, so that it is in force from the next start on, before any controller
//! connects. Not in the patch file, for the reason the labels are not (labels.rs): an older
//! Anyway Route would drop it at its next save of the patch. Off (the default) is no
//! `trusted_leaders` key; on with no clock listed is an empty list. See docs/aes70.md, "The
//! PTP guards".

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

/// The file beside the patch file that keeps the guards.
pub const GUARDS_FILE: &str = "ptp-guards.toml";

/// The most grandmasters the list holds (Anyway Stream's allow-list, and the face's).
pub const TRUSTED_LEADERS_MAX: usize = 64;

/// The largest guards file read; a larger one does not read.
const MAX_FILE_BYTES: u64 = 16 * 1024;

/// The guards kept.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Guards {
    /// The grandmasters the engine's clocks may follow, each as eight hex bytes joined by `-`
    /// in upper case (`00-1D-C1-FF-FE-12-34-56`); None: the list is off, and the best clock
    /// heard leads.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub trusted_leaders: Option<Vec<String>>,
}

/// A clock identity as the list keeps it: eight hex bytes joined by `-`, either case, given in
/// upper case; None for any other text, and for all ones and all zero, which name no one clock
/// (IEEE 1588-2019 7.5.2.2.3).
pub fn identity(text: &str) -> Option<[u8; 8]> {
    let mut out = [0u8; 8];
    let mut parts = text.split('-');
    for o in &mut out {
        let p = parts.next()?;
        if p.len() != 2 || !p.bytes().all(|b| b.is_ascii_hexdigit()) {
            return None;
        }
        *o = u8::from_str_radix(p, 16).ok()?;
    }
    (parts.next().is_none() && out != [0; 8] && out != [0xff; 8]).then_some(out)
}

/// An identity as the list writes it.
pub fn identity_text(id: &[u8; 8]) -> String {
    id.iter()
        .map(|b| format!("{b:02X}"))
        .collect::<Vec<_>>()
        .join("-")
}

/// `list` as the engine keeps it: each identity in upper case, once (the first of each kept);
/// Err names what is wrong: text that is no clock identity, or more than
/// [`TRUSTED_LEADERS_MAX`] different clocks.
pub fn checked(list: &[String]) -> Result<Vec<String>, String> {
    let mut out: Vec<String> = Vec::new();
    for text in list {
        let id = identity(text).ok_or_else(|| format!("\"{text}\" is not a clock identity"))?;
        let text = identity_text(&id);
        if !out.contains(&text) {
            out.push(text);
        }
    }
    if out.len() > TRUSTED_LEADERS_MAX {
        return Err(format!(
            "{} clocks listed; the list holds at most {TRUSTED_LEADERS_MAX}",
            out.len()
        ));
    }
    Ok(out)
}

impl Guards {
    /// The file's text: a comment, then the list when it is on.
    pub fn to_text(&self) -> String {
        let body = toml::to_string(self).unwrap_or_default();
        format!(
            "# The PTP guards set over AES70 (AnywayEngine SetTrustedLeaders), kept by Anyway Route.\n\
             # trusted_leaders: the only grandmasters this engine's clocks follow; no key: every clock may lead.\n{body}"
        )
    }

    /// Reads the file's text. Refused whole when it is not TOML or lists what [`checked`]
    /// refuses. A key it does not know is read past ([`unknown_keys`] names them): a later
    /// release's file must not read as damage after a downgrade, since a file that does not
    /// read closes the list.
    pub fn parse(text: &str) -> Result<Guards, String> {
        let guards: Guards = toml::from_str(text).map_err(|e| e.message().to_string())?;
        Ok(Guards {
            trusted_leaders: guards.trusted_leaders.as_deref().map(checked).transpose()?,
        })
    }
}

/// The top-level keys of a guards file's text that this version does not know (a later
/// release's), in the file's order; none for text that is not TOML.
pub fn unknown_keys(text: &str) -> Vec<String> {
    toml::from_str::<toml::Table>(text)
        .map(|t| {
            t.keys()
                .filter(|k| k.as_str() != "trusted_leaders")
                .cloned()
                .collect()
        })
        .unwrap_or_default()
}

/// The guards file beside the patch file `patch`.
pub fn path_beside(patch: &Path) -> PathBuf {
    patch
        .parent()
        .unwrap_or_else(|| Path::new("."))
        .join(GUARDS_FILE)
}

/// Reads the guards at `path`: off when there is no file. A file that is there and does not
/// read gives the list **on and empty** (only the engine's own clock may lead) and the line
/// that says why: a guard someone set is not dropped because its file was damaged. The file is
/// left where it is; the next list set replaces it. A file with keys this version does not
/// know (a later release's, after a downgrade) is no damage: the list is as the file gives it,
/// and the line names the keys read past.
pub fn load(path: &Path) -> (Guards, Option<String>) {
    let read = std::fs::metadata(path).and_then(|m| {
        if m.len() > MAX_FILE_BYTES {
            Err(std::io::Error::other(format!(
                "larger than {MAX_FILE_BYTES} bytes"
            )))
        } else {
            std::fs::read_to_string(path)
        }
    });
    let closed = Guards {
        trusted_leaders: Some(Vec::new()),
    };
    let text = match read {
        Ok(t) => t,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return (Guards::default(), None),
        Err(e) => return (closed, Some(unread(path, &e.to_string()))),
    };
    match Guards::parse(&text) {
        Ok(g) => {
            let unknown = unknown_keys(&text);
            let line = (!unknown.is_empty()).then(|| {
                format!(
                    "the PTP guards file {} has keys this version does not know ({}), as a later version writes: read past, and the trusted-leader list is as the file gives it; setting the list from this version writes the file without them",
                    path.display(),
                    unknown.join(", ")
                )
            });
            (g, line)
        }
        Err(why) => (closed, Some(unread(path, &why))),
    }
}

fn unread(path: &Path, why: &str) -> String {
    format!(
        "the PTP guards file {} does not read ({why}): the trusted-leader list is on with no clock listed, so only this engine's own clock may lead, until a controller sets the list again (or the file is removed and the engine restarted)",
        path.display()
    )
}

/// Writes the guards to `path`, whole or not at all.
pub fn save(path: &Path, guards: &Guards) -> std::io::Result<()> {
    crate::ident::write_whole(path, guards.to_text().as_bytes())
}

#[cfg(test)]
mod tests {
    use super::*;

    const A: &str = "00-1D-C1-FF-FE-12-34-56";

    fn dir(name: &str) -> PathBuf {
        let d =
            std::env::temp_dir().join(format!("anyway-route-guards-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn an_identity_is_eight_hex_bytes_and_names_one_clock() {
        assert_eq!(
            identity(A),
            Some([0x00, 0x1d, 0xc1, 0xff, 0xfe, 0x12, 0x34, 0x56])
        );
        assert_eq!(
            identity("ac-de-48-ff-fe-00-00-01")
                .map(|i| identity_text(&i))
                .as_deref(),
            Some("AC-DE-48-FF-FE-00-00-01")
        );
        for bad in [
            "",
            "00-1D-C1-FF-FE-12-34",
            "00-1D-C1-FF-FE-12-34-56-78",
            "00-1D-C1-FF-FE-12-34-5G",
            "001DC1FFFE123456",
            "+0-1D-C1-FF-FE-12-34-56",
            "FF-FF-FF-FF-FF-FF-FF-FF",
            "00-00-00-00-00-00-00-00",
        ] {
            assert_eq!(identity(bad), None, "{bad:?}");
        }
    }

    #[test]
    fn a_list_is_kept_in_upper_case_once_each_and_at_most_64() {
        let list = vec![A.to_lowercase(), A.to_string()];
        assert_eq!(checked(&list), Ok(vec![A.to_string()]));
        assert!(checked(&["x".to_string()]).is_err());
        let many: Vec<String> = (0..65)
            .map(|n| format!("00-00-00-FF-FE-00-01-{n:02X}"))
            .collect();
        assert!(checked(&many).is_err());
        assert_eq!(checked(&many[..64]).map(|l| l.len()), Ok(64));
    }

    #[test]
    fn the_guards_round_trip_and_off_is_no_key() {
        let d = dir("round");
        let path = d.join(GUARDS_FILE);
        assert_eq!(load(&path), (Guards::default(), None), "no file: off");
        for list in [Some(vec![A.to_string()]), Some(Vec::new()), None] {
            let g = Guards {
                trusted_leaders: list,
            };
            save(&path, &g).unwrap();
            assert_eq!(load(&path), (g, None));
        }
        assert!(!std::fs::read_to_string(&path)
            .unwrap()
            .contains("trusted_leaders ="));
        let _ = std::fs::remove_dir_all(&d);
    }

    /// A file a later release wrote, with a key this one does not know, is not damage: after a
    /// downgrade the list stays as the file gives it (the house grandmaster is still
    /// followed), and the key read past is said.
    #[test]
    fn a_key_of_a_later_release_is_read_past_and_said() {
        let d = dir("newer");
        let path = d.join(GUARDS_FILE);
        std::fs::write(
            &path,
            format!("version = 2\ntrusted_leaders = [\"{A}\"]\n[later]\nmax_step_ms = 50\n"),
        )
        .unwrap();
        let (g, line) = load(&path);
        assert_eq!(g.trusted_leaders, Some(vec![A.to_string()]));
        let line = line.expect("said");
        assert!(line.contains("later") && line.contains("version"), "{line}");
        assert!(
            line.contains("read past") && !line.contains("does not read"),
            "{line}"
        );
        // With no list in it, the list is off, as with any file with no such key.
        std::fs::write(&path, "other = 1\n").unwrap();
        let (g, line) = load(&path);
        assert_eq!(g.trusted_leaders, None);
        assert!(line.expect("said").contains("other"));
        let _ = std::fs::remove_dir_all(&d);
    }

    /// A damaged file does not turn a guard off: the list reads on and empty, and it is said.
    #[test]
    fn a_file_that_does_not_read_leaves_only_the_engines_own_clock_and_says_so() {
        let d = dir("bad");
        let path = d.join(GUARDS_FILE);
        for bad in [
            "trusted_leaders = [\"not a clock\"]\n",
            "trusted_leaders = 3\n",
            "not toml [",
        ] {
            std::fs::write(&path, bad).unwrap();
            let (g, line) = load(&path);
            assert_eq!(g.trusted_leaders, Some(Vec::new()), "{bad:?}");
            let line = line.expect("said");
            assert!(
                line.contains("does not read") && line.contains("own clock"),
                "{line}"
            );
            assert_eq!(
                std::fs::read_to_string(&path).unwrap(),
                bad,
                "left as it is"
            );
        }
        let _ = std::fs::remove_dir_all(&d);
    }
}

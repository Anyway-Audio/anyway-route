//! The patch file on disk: written safely, never overwritten when it cannot be read.

use crate::patch::{Patch, PATCH_VERSION};
use std::ffi::OsString;
use std::io;
use std::path::{Path, PathBuf};

pub struct Store {
    path: PathBuf,
    unreadable: bool,
}

pub enum Loaded {
    Patch(Patch),
    Absent,
    /// The reason, for the history.
    Unreadable(String),
}

/// Where the patch file lives by default. Systems other than macOS, Linux and Windows
/// get `patch.toml` in the current folder; an app there passes its own path.
pub fn default_path() -> PathBuf {
    #[cfg(target_os = "macos")]
    {
        if let Some(home) = std::env::var_os("HOME") {
            return PathBuf::from(home).join("Library/Application Support/Cielo/patch.toml");
        }
    }
    #[cfg(target_os = "linux")]
    {
        if let Some(x) = std::env::var_os("XDG_CONFIG_HOME").filter(|v| !v.is_empty()) {
            return PathBuf::from(x).join("cielo/patch.toml");
        }
        if let Some(home) = std::env::var_os("HOME") {
            return PathBuf::from(home).join(".config/cielo/patch.toml");
        }
    }
    #[cfg(target_os = "windows")]
    {
        if let Some(a) = std::env::var_os("APPDATA") {
            return PathBuf::from(a).join("Cielo\\patch.toml");
        }
    }
    PathBuf::from("patch.toml")
}

fn with_suffix(path: &Path, suffix: &str) -> PathBuf {
    let mut s: OsString = path.as_os_str().to_owned();
    s.push(suffix);
    PathBuf::from(s)
}

impl Store {
    pub fn at(path: PathBuf) -> Store {
        Store {
            path,
            unreadable: false,
        }
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    pub fn load(&mut self) -> Loaded {
        let text = match std::fs::read_to_string(&self.path) {
            Ok(t) => t,
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Loaded::Absent,
            Err(e) => {
                self.unreadable = true;
                return Loaded::Unreadable(format!("cannot read {}: {e}", self.path.display()));
            }
        };
        match toml::from_str::<Patch>(&text) {
            Ok(p) if p.version > PATCH_VERSION => {
                self.unreadable = true;
                Loaded::Unreadable(format!(
                    "{} is version {}, newer than this program understands ({PATCH_VERSION})",
                    self.path.display(),
                    p.version
                ))
            }
            Ok(p) => Loaded::Patch(p),
            Err(e) => {
                self.unreadable = true;
                Loaded::Unreadable(format!("cannot parse {}: {e}", self.path.display()))
            }
        }
    }

    /// Writes <file>.tmp, syncs it, renames the current file to <file>.previous, renames the temporary into place.
    /// After load() returned Unreadable, save() refuses with an error and writes nothing, for the life of this Store.
    pub fn save(&self, patch: &Patch) -> io::Result<()> {
        use std::io::Write;
        if self.unreadable {
            return Err(io::Error::new(
                io::ErrorKind::PermissionDenied,
                "the patch file could not be read, so it is left alone",
            ));
        }
        let text = toml::to_string_pretty(patch).map_err(io::Error::other)?;
        if let Some(dir) = self.path.parent().filter(|d| !d.as_os_str().is_empty()) {
            std::fs::create_dir_all(dir)?;
        }
        let tmp = with_suffix(&self.path, ".tmp");
        {
            let mut f = std::fs::File::create(&tmp)?;
            f.write_all(text.as_bytes())?;
            f.sync_all()?;
        }
        if self.path.exists() {
            std::fs::rename(&self.path, with_suffix(&self.path, ".previous"))?;
        }
        std::fs::rename(&tmp, &self.path)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::patch::{MapEntry, PathEntry, Subscription};
    use std::fs;

    struct Dir(PathBuf);
    impl Dir {
        fn new(tag: &str) -> Dir {
            let d = std::env::temp_dir().join(format!("cielo-store-{}-{tag}", std::process::id()));
            let _ = fs::remove_dir_all(&d);
            fs::create_dir_all(&d).unwrap();
            Dir(d)
        }
        fn file(&self) -> PathBuf {
            self.0.join("patch.toml")
        }
    }
    impl Drop for Dir {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn sample() -> Patch {
        let mut p = Patch::new(
            "Cielo test",
            Some("Example Device"),
            vec!["Out 1".into(), "Out 2".into()],
        );
        p.add(Subscription {
            id: 1,
            label: "Desk".into(),
            name: "Example Stream".into(),
            identity: Some("abc".into()),
            enabled: true,
            last_ptp: true,
            redundant_set: 0,
            map: vec![MapEntry {
                output: 2,
                channel: 1,
            }],
            paths: vec![PathEntry {
                endpoint: 1,
                sdp: Some("v=0\ns=Example Stream\n".into()),
            }],
        })
        .unwrap();
        p
    }

    #[test]
    fn a_patch_round_trips() {
        let d = Dir::new("rt");
        let mut s = Store::at(d.file());
        assert!(matches!(s.load(), Loaded::Absent));
        s.save(&sample()).unwrap();
        let mut s2 = Store::at(d.file());
        match s2.load() {
            Loaded::Patch(p) => assert_eq!(p, sample()),
            _ => panic!("not loaded"),
        }
    }

    #[test]
    fn saving_keeps_the_previous_copy() {
        let d = Dir::new("prev");
        let s = Store::at(d.file());
        let first = sample();
        s.save(&first).unwrap();
        let mut second = first.clone();
        second.name = "Changed".into();
        s.save(&second).unwrap();
        let prev = fs::read_to_string(d.0.join("patch.toml.previous")).unwrap();
        assert_eq!(toml::from_str::<Patch>(&prev).unwrap(), first);
        assert!(!d.0.join("patch.toml.tmp").exists());
    }

    #[test]
    fn a_damaged_file_is_never_overwritten() {
        let d = Dir::new("bad");
        fs::write(d.file(), b"this is [not toml").unwrap();
        let mut s = Store::at(d.file());
        assert!(matches!(s.load(), Loaded::Unreadable(_)));
        assert!(s.save(&sample()).is_err());
        assert_eq!(fs::read(d.file()).unwrap(), b"this is [not toml");
        assert!(!d.0.join("patch.toml.previous").exists());
    }

    #[test]
    fn a_newer_version_is_unreadable() {
        let d = Dir::new("ver");
        let text = toml::to_string(&sample())
            .unwrap()
            .replace("version = 1", "version = 2");
        fs::write(d.file(), &text).unwrap();
        let mut s = Store::at(d.file());
        assert!(matches!(s.load(), Loaded::Unreadable(_)));
        assert!(s.save(&sample()).is_err());
        assert_eq!(fs::read_to_string(d.file()).unwrap(), text);
    }

    #[test]
    fn a_leftover_temporary_does_not_hide_the_file() {
        let d = Dir::new("tmp");
        Store::at(d.file()).save(&sample()).unwrap();
        fs::write(d.0.join("patch.toml.tmp"), b"half a wri").unwrap();
        let mut s = Store::at(d.file());
        assert!(matches!(s.load(), Loaded::Patch(_)));
        s.save(&sample()).unwrap();
    }

    #[test]
    fn an_absent_file_is_absent() {
        let d = Dir::new("absent");
        let mut s = Store::at(d.file());
        assert!(matches!(s.load(), Loaded::Absent));
        s.save(&sample()).unwrap();
    }
}

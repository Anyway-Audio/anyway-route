// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

//! A newer program beside the one that runs: an update of the package, or of the install line,
//! puts the new version in place and stops nothing. The engine that runs goes on, and says so
//! here: in its history, in its supervisor's status, and to `anyway-route status`.
//!
//! **What is not mixed, old with new.** The engine reads no file of its installation once it
//! runs: the routing page, its module and the notices are in the program itself, whose file the
//! system keeps for the process though another has taken its name. It starts no program of its
//! own package. Its service file is read by the supervisor, with the new program, when the
//! service is started again.
//!
//! The version of the new file is read from its bytes ([`MARK`]); it is not run.

use std::io::{ErrorKind, Read};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, SystemTime};

use anyway_route::core::store::{running_on, Running};

/// This program's version.
pub const VERSION: &str = env!("CARGO_PKG_VERSION");

/// The version in every program file, where another copy of the program finds it.
#[used]
static MARK: [u8; MARKED.len()] = {
    let mut bytes = [0; MARKED.len()];
    let mut i = 0;
    while i < bytes.len() {
        bytes[i] = MARKED.as_bytes()[i];
        i += 1;
    }
    bytes
};
const MARKED: &str = concat!("<anyway-route version ", env!("CARGO_PKG_VERSION"), ">");
const BEGINS: &[u8] = b"<anyway-route version ";

/// The version a program file's bytes name; None for a file from before it was in there, or
/// that is not the program.
fn version_in(bytes: &[u8]) -> Option<String> {
    let mut rest = bytes;
    while let Some(at) = rest.windows(BEGINS.len()).position(|w| w == BEGINS) {
        rest = &rest[at + BEGINS.len()..];
        let end = rest.iter().take(64).position(|b| *b == b'>');
        let text = end.and_then(|end| std::str::from_utf8(&rest[..end]).ok());
        if let Some(version) = text.filter(|v| is_version(v)) {
            return Some(version.to_string());
        }
    }
    None
}

/// The same of a file read in pieces: the whole of it, some 13 MB, is no memory to take from an
/// engine that plays. Each piece begins with the end of the one before, so that a mark lying
/// across two is seen whole in the second.
fn version_of(mut file: impl Read) -> std::io::Result<Option<String>> {
    const PIECE: usize = 64 * 1024;
    // The mark's beginning, a version of at most 64 bytes, and its end.
    const KEPT: usize = BEGINS.len() + 65;
    let mut piece = vec![0; KEPT + PIECE];
    let mut kept = 0;
    loop {
        let n = match file.read(&mut piece[kept..]) {
            Ok(0) => return Ok(None),
            Ok(n) => n,
            Err(e) if e.kind() == ErrorKind::Interrupted => continue,
            Err(e) => return Err(e),
        };
        let have = kept + n;
        if let Some(version) = version_in(&piece[..have]) {
            return Ok(Some(version));
        }
        kept = have.min(KEPT);
        piece.copy_within(have - kept..have, 0);
    }
}

fn is_version(text: &str) -> bool {
    text.starts_with(|c: char| c.is_ascii_digit())
        && text.contains('.')
        && text
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '+'))
}

/// Which file is at a path: another once one has been renamed over it.
#[derive(Clone, Debug, PartialEq)]
struct Which {
    length: u64,
    changed: Option<SystemTime>,
    number: u64,
}

fn which(path: &Path) -> Option<Which> {
    let meta = std::fs::metadata(path).ok()?;
    #[cfg(unix)]
    let number = std::os::unix::fs::MetadataExt::ino(&meta);
    #[cfg(not(unix))]
    let number = 0;
    Some(Which {
        length: meta.len(),
        changed: meta.modified().ok(),
        number,
    })
}

/// Looks at the program's own file.
struct Look {
    path: PathBuf,
    /// The file last judged, and the one seen at the look before, when it was another.
    judged: Which,
    before: Option<Which>,
}

/// What a look found, when it is not what the last one did.
#[derive(Clone, Debug, PartialEq)]
enum Found {
    /// This version again.
    Same,
    /// Another, by its version when it says one.
    Other(Option<String>),
}

impl Look {
    fn new(path: PathBuf) -> Option<Look> {
        let judged = which(&path)?;
        Some(Look {
            path,
            judged,
            before: None,
        })
    }

    /// Another file, the same at two looks running: one still being put there is left alone.
    fn look(&mut self) -> Option<Found> {
        let now = which(&self.path).filter(|now| *now != self.judged);
        let steady = now.is_some() && now == self.before;
        self.before = now;
        let now = self.before.clone().filter(|_| steady)?;
        let version = version_of(std::fs::File::open(&self.path).ok()?).ok()?;
        self.judged = now;
        self.before = None;
        Some(match version {
            Some(v) if v == VERSION => Found::Same,
            other => Found::Other(other),
        })
    }
}

/// How often the program's file is looked at: one `stat`.
const EVERY: Duration = Duration::from_secs(5);

/// Whether a newer program is in place, as the watching thread last found.
#[derive(Clone, Default)]
pub struct Newer {
    found: Arc<Mutex<Option<Found>>>,
}

impl Newer {
    /// Starts looking at this program's own file, in a thread of its own: reading a new one may
    /// take a while on a slow card. Without one (no such path) nothing is ever found.
    pub fn watch() -> Newer {
        // A mark that nothing uses can be dropped by a linker that removes unused data (as
        // some packagers' build flags make it do), and the next version would then be told
        // without its number. Reading it here keeps it in the file.
        std::hint::black_box(&MARK);
        let newer = Newer::default();
        let look = std::env::current_exe().ok().and_then(Look::new);
        if let Some(mut look) = look {
            let found = newer.found.clone();
            let _ = std::thread::Builder::new()
                .name("route-newer".into())
                .spawn(move || {
                    let mut other = false;
                    loop {
                        std::thread::sleep(EVERY);
                        let now = look.look();
                        // This version put there once more is no news, unless another was.
                        let Some(now) = now.filter(|now| other || *now != Found::Same) else {
                            continue;
                        };
                        other = now != Found::Same;
                        *found.lock().unwrap_or_else(PoisonError::into_inner) = Some(now);
                    }
                });
        }
        newer
    }

    /// What was found since the last call: the line for the history, and the words for the
    /// supervisor's status (none: it is this version again).
    pub fn take(&self) -> Option<(String, Option<String>)> {
        let found = self
            .found
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .take()?;
        Some(match found {
            Found::Same => (
                format!("the program in place is {VERSION} again, as this one"),
                None,
            ),
            Found::Other(version) => {
                let named =
                    version.map_or("another version".into(), |v| format!("Anyway Route {v}"));
                (
                    format!("{named} is installed and ready; this one, {VERSION}, runs on until the engine is started again (anyway-route status says how)"),
                    Some(format!("{named} is ready, taken up when this is started again")),
                )
            }
        })
    }
}

/// An engine that `anyway-route status` found.
#[derive(Clone, Debug, PartialEq)]
struct Runs {
    /// None: an engine from before it said its version, or one that is `starting`.
    version: Option<String>,
    /// A supervisor starts it, and it has said nothing yet.
    starting: bool,
    /// What it says of itself, when a supervisor has it.
    says: String,
    /// The command that starts it again; None when it was started by hand.
    again: Option<String>,
}

/// The lines of `anyway-route status`.
fn lines(engines: &[Runs]) -> Vec<String> {
    if engines.is_empty() {
        return vec![format!(
            "Anyway Route {VERSION} is installed. No engine runs as a service or on this user's own patch."
        )];
    }
    engines
        .iter()
        .map(|e| {
            if e.starting {
                return "The engine is starting; its version is not known yet.".into();
            }
            if e.version.as_deref() == Some(VERSION) {
                let says = match e.says.as_str() {
                    "" => String::new(),
                    says => format!(": {says}"),
                };
                return format!("Anyway Route {VERSION} runs{says}.");
            }
            let runs = e.version.as_deref().unwrap_or("an earlier version");
            let how = match &e.again {
                Some(command) => command.clone(),
                None => "stop it, and start it again".into(),
            };
            // After a step back to an older release the engine is the newer of the two: the
            // program in place is not "ready", it is the older one.
            if e.version.as_deref().is_some_and(|v| is_later(v, VERSION)) {
                return format!("Anyway Route {runs} runs, a later version than the {VERSION} in place. To change over to the one in place (its sound stops for a few seconds): {how}");
            }
            format!("Anyway Route {VERSION} is ready; {runs} still runs. To change over (its sound stops for a few seconds): {how}")
        })
        .collect()
}

/// The numbers of a version, and its pre-release part: `0.1.0-beta.9` is ([0, 1, 0], [beta, 9]).
fn parts(v: &str) -> (Vec<u64>, Option<Vec<String>>) {
    let v = v.split('+').next().unwrap_or(v);
    let (core, pre) = match v.split_once('-') {
        Some((core, pre)) => (core, Some(pre)),
        None => (v, None),
    };
    let numbers = core.split('.').map(|n| n.parse().unwrap_or(0)).collect();
    (
        numbers,
        pre.map(|p| p.split('.').map(String::from).collect()),
    )
}

/// Whether version `a` is later than `b`, as semantic versioning orders them: a release is
/// later than its own pre-releases, and `beta.10` than `beta.9`.
fn is_later(a: &str, b: &str) -> bool {
    let ((na, pa), (nb, pb)) = (parts(a), parts(b));
    if na != nb {
        return na > nb;
    }
    match (pa, pb) {
        (None, Some(_)) => true,
        (Some(pa), Some(pb)) => {
            let before = |x: &String, y: &String| match (x.parse::<u64>(), y.parse::<u64>()) {
                (Ok(x), Ok(y)) => x.cmp(&y),
                (Ok(_), Err(_)) => std::cmp::Ordering::Less,
                (Err(_), Ok(_)) => std::cmp::Ordering::Greater,
                _ => x.cmp(y),
            };
            pa.iter()
                .zip(&pb)
                .map(|(x, y)| before(x, y))
                .find(|o| o.is_ne())
                .map_or(pa.len() > pb.len(), |o| o.is_gt())
        }
        _ => false,
    }
}

/// The version and the rest of a status line of the engine's ([`status_text`]).
#[cfg(any(target_os = "linux", test))]
fn from_status(text: &str) -> (Option<String>, String) {
    match text.split_once(", ") {
        Some((v, says)) if is_version(v) => (
            Some(v.to_string()),
            says.split("; ").next().unwrap_or(says).to_string(),
        ),
        _ => (None, text.to_string()),
    }
}

/// The engine's status line for its supervisor: its version, what it does, and a newer program
/// that is ready.
pub fn status_text(does: &str, ready: Option<&str>) -> String {
    match ready {
        Some(ready) => format!("{VERSION}, {does}; {ready}"),
        None => format!("{VERSION}, {does}"),
    }
}

/// `systemctl show`'s answer for a service that is up, as an engine.
#[cfg(any(target_os = "linux", test))]
fn from_systemd(answer: &str, again: &str) -> Option<Runs> {
    let of = |key: &str| {
        let line = answer.lines().find_map(|l| l.strip_prefix(key));
        line.unwrap_or_default().to_string()
    };
    if !matches!(of("ActiveState=").as_str(), "active" | "activating") {
        return None;
    }
    let (version, says) = from_status(&of("StatusText="));
    Some(Runs {
        version,
        starting: of("ActiveState=") == "activating" && says.is_empty(),
        says,
        again: Some(again.into()),
    })
}

#[cfg(target_os = "linux")]
fn services() -> Vec<Runs> {
    let ask = |user: bool, again: &str| {
        let mut systemctl = std::process::Command::new("systemctl");
        if user {
            systemctl.arg("--user");
        }
        let args = ["show", "-p", "ActiveState", "-p", "StatusText"];
        let out = systemctl.args(args).arg("anyway-route.service").output();
        let out = out.ok().filter(|out| out.status.success())?;
        from_systemd(&String::from_utf8_lossy(&out.stdout), again)
    };
    [
        ask(true, "systemctl --user restart anyway-route"),
        ask(false, "sudo systemctl restart anyway-route"),
    ]
    .into_iter()
    .flatten()
    .collect()
}

#[cfg(not(target_os = "linux"))]
fn services() -> Vec<Runs> {
    Vec::new()
}

/// How the engine on this user's own store is started again, where no service answered.
fn again_here() -> Option<String> {
    #[cfg(target_os = "macos")]
    {
        let home = PathBuf::from(std::env::var_os("HOME")?);
        let agents = home.join("Library/LaunchAgents");
        if agents.join("audio.anyway.route.plist").exists() {
            return Some("launchctl kickstart -k gui/$(id -u)/audio.anyway.route".into());
        }
        if agents.join("homebrew.mxcl.anyway-route.plist").exists() {
            return Some("brew services restart anyway-route".into());
        }
    }
    None
}

/// `anyway-route status`: which version runs, and whether a newer one is ready.
#[allow(clippy::print_stdout)] // Not the engine.
pub fn status(patch: &Path) {
    let mut engines = services();
    if engines.is_empty() {
        let version = match running_on(patch) {
            Running::No => None,
            Running::Version(v) => Some(Some(v)),
            Running::Unknown => Some(None),
        };
        engines.extend(version.map(|version| Runs {
            version,
            starting: false,
            says: String::new(),
            again: again_here(),
        }));
    }
    for line in lines(&engines) {
        println!("{line}");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_program_file_names_its_version_and_other_bytes_do_not() {
        // This very program, which has the mark and the words it is looked for by.
        let own = std::fs::read(std::env::current_exe().unwrap()).unwrap();
        assert_eq!(version_in(&own).as_deref(), Some(VERSION));
        assert_eq!(std::str::from_utf8(&MARK).unwrap(), MARKED);
        let file = |v: &str| [b"\x7fELF <anyway-route version ", v.as_bytes(), b"> more"].concat();
        assert_eq!(
            version_in(&file("9.8.7-rc.1")).as_deref(),
            Some("9.8.7-rc.1")
        );
        for no in ["", "one", "1", "1.0 beta", "1.0;rm"] {
            assert_eq!(version_in(&file(no)), None, "{no:?}");
        }
        assert_eq!(
            version_in(b"<anyway-route version 1.2.3"),
            None,
            "cut short"
        );
    }

    #[test]
    fn a_mark_is_found_wherever_the_pieces_of_a_file_end() {
        /// Gives at most so many bytes at a time.
        struct Few<'a>(&'a [u8], usize);
        impl Read for Few<'_> {
            fn read(&mut self, into: &mut [u8]) -> std::io::Result<usize> {
                let n = self.1.min(into.len()).min(self.0.len());
                into[..n].copy_from_slice(&self.0[..n]);
                self.0 = &self.0[n..];
                Ok(n)
            }
        }
        // The longest there is; and the words it is looked for by, before it.
        let version = format!("9.8.7-{}", "a".repeat(57));
        let mark = format!("<anyway-route version ><anyway-route version {version}>");
        let ends = 64 * 1024 + BEGINS.len() + 65;
        for at in (ends - 200..ends + 200).chain([0, 3]) {
            let mut bytes = vec![b'<'; at];
            bytes.extend_from_slice(mark.as_bytes());
            bytes.resize(at + 100_000, 0);
            assert_eq!(
                version_of(&bytes[..]).unwrap(),
                Some(version.clone()),
                "at {at}"
            );
        }
        let bytes = [&[b'<'; 300][..], mark.as_bytes()].concat();
        for few in 1..200 {
            assert_eq!(
                version_of(Few(&bytes, few)).unwrap(),
                Some(version.clone()),
                "{few}"
            );
        }
        assert_eq!(
            version_of(Few(&bytes[..bytes.len() - 1], 7)).unwrap(),
            None,
            "cut short"
        );
        let own = std::fs::File::open(std::env::current_exe().unwrap()).unwrap();
        assert_eq!(version_of(own).unwrap().as_deref(), Some(VERSION));
    }

    #[test]
    fn a_file_put_in_place_of_the_program_is_told_once_it_is_whole() {
        let dir = std::env::temp_dir().join(format!("anyway-route-newer-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("program");
        let put = |version: &str| {
            let new = dir.join("new");
            std::fs::write(&new, format!("x<anyway-route version {version}>")).unwrap();
            std::fs::rename(&new, &path).unwrap();
        };
        put(VERSION);
        let mut look = Look::new(path.clone()).unwrap();
        assert_eq!(look.look(), None);
        put("99.0.0");
        assert_eq!(look.look(), None, "seen once: it may still be written");
        assert_eq!(look.look(), Some(Found::Other(Some("99.0.0".into()))));
        assert_eq!(look.look(), None, "told once");
        // Written on between two looks.
        std::fs::write(&path, "half").unwrap();
        assert_eq!(look.look(), None);
        std::fs::write(&path, "half and more").unwrap();
        assert_eq!(look.look(), None);
        assert_eq!(look.look(), Some(Found::Other(None)));
        // Gone for a moment, and this version back.
        std::fs::remove_file(&path).unwrap();
        assert_eq!(look.look(), None);
        put(VERSION);
        assert_eq!((look.look(), look.look()), (None, Some(Found::Same)));
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn status_says_in_one_line_what_runs_and_what_is_ready() {
        let again = "systemctl --user restart anyway-route";
        let of = |status: &str| {
            let answer = format!("ActiveState=active\nStatusText={status}\n");
            lines(&[from_systemd(&answer, again).unwrap()])
        };
        assert_eq!(
            of(&status_text("running on 192.0.2.10", None)),
            [format!(
                "Anyway Route {VERSION} runs: running on 192.0.2.10."
            )]
        );
        let old = of("0.0.9, running on 192.0.2.10; Anyway Route 1.0.0 is ready, taken up when this is started again");
        assert_eq!(old, [format!("Anyway Route {VERSION} is ready; 0.0.9 still runs. To change over (its sound stops for a few seconds): {again}")]);
        // After a step back: the engine is the later version, and the program in place is no
        // "ready" one.
        let later = of("99.0.0, running on 192.0.2.10");
        assert!(!later[0].contains("is ready"), "{later:?}");
        assert!(later[0].contains("99.0.0 runs"), "{later:?}");
        for (a, b) in [
            ("0.1.0-beta.10", "0.1.0-beta.9"),
            ("0.1.0", "0.1.0-beta.9"),
            ("0.2.0-alpha.1", "0.1.9"),
        ] {
            assert!(is_later(a, b) && !is_later(b, a), "{a} {b}");
        }
        assert!(!is_later(VERSION, VERSION));
        // An engine from before it said its version.
        let earlier = of("running on 192.0.2.10");
        assert!(
            earlier[0].contains("an earlier version still runs"),
            "{earlier:?}"
        );
        // Just started: whether it is an old one is not known.
        let starting = from_systemd("ActiveState=activating\nStatusText=\n", again).unwrap();
        assert_eq!(
            lines(&[starting]),
            ["The engine is starting; its version is not known yet."]
        );
        assert_eq!(
            from_systemd("ActiveState=inactive\nStatusText=\n", again),
            None
        );
        assert_eq!(
            lines(&[]),
            [format!(
                "Anyway Route {VERSION} is installed. No engine runs as a service or on this user's own patch."
            )]
        );
    }
}

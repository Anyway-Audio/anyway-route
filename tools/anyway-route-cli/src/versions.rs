// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

//! The daily question: whether there is a newer version, asked of anyway.audio with the system's
//! own `curl` (docs/service.md, "Is there a newer version?"). When, and by which engine of a
//! system, is the core's ([`anyway_route::core::versions`]); here is how. It tells only: nothing is
//! downloaded or installed.
//!
//! `curl` is started by its full path with fixed arguments, no shell and an empty environment, in a
//! thread of its own that has given up its rights. An answer is one file of a known form, straight
//! from the site: a redirect, more than 4 KB, or anything else is none.

use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::mpsc::{channel, Receiver};
use std::time::{SystemTime, UNIX_EPOCH};

use anyway_route::core::control::build_number;
use anyway_route::core::core::{lock, Shared};
use anyway_route::core::versions::{is_version, Asks, Newest, Versions};

use crate::dnssd::Dnssd;

mod how;
#[cfg(test)]
mod tests;

const SITE: &str = "https://anyway.audio/versions.json";
/// What the site may say: the file, and the lines before it.
const MOST_FILE: usize = 4 * 1024;
const MOST_HEAD: usize = 16 * 1024;
const EVERY_MS: u64 = 1_000;

/// The system's `curl`.
fn curl() -> PathBuf {
    if cfg!(windows) {
        system_root().join("System32").join("curl.exe")
    } else {
        "/usr/bin/curl".into()
    }
}

fn system_root() -> PathBuf {
    let root = std::env::var_os("SystemRoot").filter(|r| !r.is_empty());
    root.map_or_else(|| r"C:\Windows".into(), PathBuf::from)
}

/// Whether this program may ask at all: only one built by our release process does (it has a build
/// number), never as a test, and not where `--no-version-check` is given.
fn asks(off: bool, build: u64, in_ci: bool, curl: &Path) -> Asks {
    if off {
        Asks::SetOnComputer
    } else if build == 0 || in_ci {
        Asks::NoRelease
    } else if !curl.exists() {
        Asks::NoCurl
    } else {
        Asks::Yes
    }
}

fn unix_s() -> u64 {
    let now = SystemTime::now().duration_since(UNIX_EPOCH);
    now.map_or(0, |d| d.as_secs())
}

/// Asks when it is this engine's turn. Looked at from the session's loop.
pub struct Asker {
    off: bool,
    answer: Option<Receiver<Option<(String, u32)>>>,
    look_at: u64,
    site: Site,
}

impl Asker {
    /// `folder`: of the patch file, None where nothing may be written beside it.
    pub fn start(
        core: &Shared,
        off: bool,
        folder: Option<&Path>,
        pinned: bool,
        now_ms: u64,
    ) -> Self {
        // An engine that cannot write down when it asked would ask again after every start.
        let off = off || folder.is_none();
        let asker = Asker {
            off,
            answer: None,
            look_at: now_ms,
            site: Site::ours(),
        };
        let asks = asker.asks();
        let how = how::to_update();
        let versions = Versions::start(asks, folder, pinned, how, now_ms, unix_s());
        lock(core).set_versions(versions);
        asker
    }

    fn asks(&self) -> Asks {
        let in_ci = std::env::var_os("CI").is_some();
        asks(self.off, build_number(), in_ci, &self.site.program)
    }

    pub fn look(&mut self, core: &Shared, dnssd: Option<&Dnssd>, now_ms: u64) {
        if now_ms < self.look_at {
            return;
        }
        self.look_at = now_ms + EVERY_MS;
        let heard = dnssd.map(Dnssd::words).unwrap_or_default();
        let asks = self.asks();
        let (due, word) = {
            let mut core = lock(core);
            core.versions_mut().set_asks(asks);
            core.hear_versions(&heard, now_ms, unix_s());
            if let Some(Ok(got)) = self.answer.as_ref().map(Receiver::try_recv) {
                self.answer = None;
                if let Some((version, day)) = got {
                    let by = core.identity().aid;
                    let answer = Newest { version, day, by };
                    core.versions_mut().answered(answer, now_ms, unix_s());
                }
            }
            let due = core.versions_mut().due(now_ms, unix_s());
            (due, core.versions().word())
        };
        if due {
            let (told, answer) = channel();
            let site = self.site.clone();
            let asked = std::thread::Builder::new()
                .name("route-versions".into())
                .spawn(move || {
                    give_up_rights();
                    let _ = told.send(site.ask());
                });
            self.answer = asked.is_ok().then_some(answer);
        }
        if let Some(d) = dnssd {
            d.say_word(&word);
        }
    }
}

/// `curl` and its arguments.
#[derive(Clone)]
struct Site {
    program: PathBuf,
    arguments: Vec<String>,
}

impl Site {
    fn ours() -> Site {
        Site::at(SITE, "=https")
    }

    fn at(url: &str, protocol: &str) -> Site {
        // `--disable` is first: no person's settings are read. `--include`: the answer's status and
        // the site's date stand before the file.
        let arguments = [
            "--disable",
            "--silent",
            "--fail",
            "--include",
            "--proto",
            protocol,
            "--max-redirs",
            "0",
            "--max-time",
            "5",
            "--max-filesize",
            "4096",
            "--noproxy",
            "*",
            "--user-agent",
            "anyway-route",
            url,
        ];
        Site {
            program: curl(),
            arguments: arguments.map(String::from).into(),
        }
    }

    /// The newest version of Route and the site's day; None for no answer, whatever the reason.
    fn ask(&self) -> Option<(String, u32)> {
        let mut command = Command::new(&self.program);
        command
            .args(&self.arguments)
            .env_clear()
            .current_dir(if cfg!(windows) {
                system_root()
            } else {
                "/".into()
            })
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::null());
        #[cfg(windows)]
        {
            // Without it Windows opens no socket; and no window for it.
            command.env("SystemRoot", system_root());
            std::os::windows::process::CommandExt::creation_flags(&mut command, 0x0800_0000);
        }
        let mut child = command.spawn().ok()?;
        let mut said = Vec::new();
        let most = (MOST_HEAD + MOST_FILE) as u64 + 1;
        let read = child
            .stdout
            .take()
            .map(|out| out.take(most).read_to_end(&mut said));
        // Enough read: `--max-filesize` alone lets a file through that comes without its length.
        if said.len() as u64 == most {
            let _ = child.kill();
        }
        let well = child.wait().is_ok_and(|s| s.success());
        (well && matches!(read, Some(Ok(_)))).then(|| answer(&said))?
    }
}

/// An HTTP answer with its head, as `curl --include` prints it.
fn answer(said: &[u8]) -> Option<(String, u32)> {
    let mut rest = said;
    loop {
        let end = rest.windows(4).position(|w| w == b"\r\n\r\n")?;
        let head = std::str::from_utf8(&rest[..end]).ok()?;
        let file = &rest[end + 4..];
        let status = head.split(' ').nth(1)?.trim();
        // "103 Early Hints", say: the answer comes after it.
        if status.len() == 3 && status.starts_with('1') {
            rest = file;
            continue;
        }
        if !head.starts_with("HTTP/") || !status.starts_with("200") || file.len() > MOST_FILE {
            return None;
        }
        let date = head.lines().find_map(|l| {
            let (key, value) = l.split_once(':')?;
            key.eq_ignore_ascii_case("date").then(|| value.trim())
        })?;
        return Some((route_of(file)?, day_of(date)?));
    }
}

/// `{ "format": 1, "route": "0.1.0-beta.5", ... }`.
fn route_of(file: &[u8]) -> Option<String> {
    let all: serde_json::Value = serde_json::from_slice(file).ok()?;
    if all.get("format")?.as_u64() != Some(1) {
        return None;
    }
    let version = all.get("route")?.as_str()?;
    is_version(version).then(|| version.to_string())
}

/// The day of `Fri, 01 Jan 2027 18:03:59 GMT` (RFC 9110 section 5.6.7), since 1970-01-01.
fn day_of(date: &str) -> Option<u32> {
    const MONTHS: &str = "JanFebMarAprMayJunJulAugSepOctNovDec";
    let mut f = date.split(' ').skip(1);
    let day: i64 = f.next()?.parse().ok().filter(|d| (1..=31).contains(d))?;
    let name = f.next().filter(|m| m.len() == 3)?;
    let month = MONTHS.find(name).filter(|at| at % 3 == 0)? as i64 / 3 + 1;
    let year: i64 = f
        .next()?
        .parse()
        .ok()
        .filter(|y| (2026..=9999).contains(y))?;
    // Days from the civil calendar, the year begun in March.
    let (y, m) = if month > 2 {
        (year, month - 3)
    } else {
        (year - 1, month + 9)
    };
    let of_year = (153 * m + 2) / 5 + day - 1;
    let days = y * 365 + y / 4 - y / 100 + y / 400 + of_year - 719_468;
    u32::try_from(days).ok()
}

/// Takes from this thread, and so from what it starts, the rights the engine has: ports below
/// 1024 and real-time priority. `curl` needs none. (The limit `RLIMIT_RTPRIO` is the whole
/// program's, and stays.)
fn give_up_rights() {
    #[cfg(target_os = "linux")]
    // SAFETY: prctl(2) with these two options takes plain numbers, touches no memory and changes
    // the calling thread only.
    unsafe {
        let none: libc::c_ulong = 0;
        libc::prctl(
            libc::PR_CAP_AMBIENT,
            libc::PR_CAP_AMBIENT_CLEAR_ALL as libc::c_ulong,
            none,
            none,
            none,
        );
        let yes: libc::c_ulong = 1;
        libc::prctl(libc::PR_SET_NO_NEW_PRIVS, yes, none, none, none);
    }
}

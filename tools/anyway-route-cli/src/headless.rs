// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

//! `sudo anyway-route headless`: makes a box of a server Linux with Anyway Route's package, which
//! nobody logs in to (docs/service.md, "A headless box"), and `--undo`, which puts back what was
//! there.
//!
//! What was there is written down before anything is changed ([`Before`], in [`HELD`]), and only
//! once: a second run changes what is not as it should be, and the first state stays the one
//! `--undo` goes back to. An engine that runs as the system service is never started again by
//! this: what it takes up at its next start is said, with the command.

use std::fs;
use std::io::{self, Read};
use std::os::unix::fs::{MetadataExt, OpenOptionsExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::time::Duration;

use serde::{Deserialize, Serialize};

mod options;
#[cfg(test)]
mod tests;

use options::{card_of, file_with, given, without_places};

/// What was there, and the files as they were.
const HELD: &str = "var/lib/anyway-route-headless";
/// Where `--undo` keeps the box's own patch, when there was none before, and the files changed since.
const KEPT: &str = "var/lib/anyway-route.headless";
const STATE: &str = "var/lib/anyway-route";
const UNIT: &str = "anyway-route.service";
const OPTIONS: &str = "etc/default/anyway-route";
const WATCHDOG: &str = "etc/systemd/system.conf.d/50-anyway-route.conf";
const JOURNAL: &str = "etc/systemd/journald.conf.d/50-anyway-route.conf";
const UPDATES: &str = "etc/apt/apt.conf.d/61anyway-route-headless";
/// Every file this writes.
const FILES: [&str; 4] = [OPTIONS, WATCHDOG, JOURNAL, UPDATES];

const WATCHDOG_TEXT: &str = "\
# Written by `anyway-route headless`; `anyway-route headless --undo` takes it away.
# A computer that hangs is started again by its hardware watchdog.
[Manager]
RuntimeWatchdogSec=15s
RebootWatchdogSec=2min
";
const JOURNAL_TEXT: &str = "\
# Written by `anyway-route headless`; `anyway-route headless --undo` takes it away.
# The system's log in memory, so that a memory card is not worn. It is gone at a restart.
[Journal]
Storage=volatile
RuntimeMaxUse=32M
";
const UPDATES_TEXT: &str = "\
// Written by `anyway-route headless`; `anyway-route headless --undo` takes it away.
// Security updates install themselves each day. The computer is not started again for them, and
// the engine goes on (/etc/needrestart/conf.d/anyway-route.conf, of the package).
APT::Periodic::Update-Package-Lists \"1\";
APT::Periodic::Unattended-Upgrade \"1\";
Unattended-Upgrade::Automatic-Reboot \"false\";
";

/// The computer: its files below `root`, and its programs.
pub trait System {
    /// What the program printed, when it ended well.
    fn run(&mut self, program: &str, args: &[&str]) -> Option<String>;
    fn wait(&mut self, time: Duration);
}

/// The one this runs on.
pub struct ThisComputer;

impl System for ThisComputer {
    fn run(&mut self, program: &str, args: &[&str]) -> Option<String> {
        let out = std::process::Command::new(program)
            .args(args)
            .stdin(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .output()
            .ok()?;
        let said = String::from_utf8_lossy(&out.stdout).trim().to_string();
        out.status.success().then_some(said)
    }
    fn wait(&mut self, time: Duration) {
        std::thread::sleep(time);
    }
}

/// A file as it was.
#[derive(Serialize, Deserialize)]
struct FileBefore {
    path: String,
    /// Kept as `files/<its place in the list>`; false: there was none.
    was: bool,
    /// What this wrote there last, to know whether a person changed it since.
    wrote: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
struct UserBefore {
    name: String,
    enabled: bool,
    active: bool,
}

/// The service's folder as it was.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
enum StateBefore {
    None,
    /// A folder with no patch: set aside as `state` where a person's patch took its place.
    NoPatch,
    Patch,
}

/// What was there before the first run.
#[derive(Serialize, Deserialize)]
struct Before {
    format: u32,
    files: Vec<FileBefore>,
    enabled: bool,
    active: bool,
    users: Vec<UserBefore>,
    state: StateBefore,
}

/// One person's engine: who, and their home.
struct Person {
    name: String,
    uid: String,
    folder: PathBuf,
}

/// What was done, as "what: how" lines.
type Said = Vec<(&'static str, String)>;

pub struct Headless<'a, S: System> {
    root: PathBuf,
    system: &'a mut S,
    /// Who typed `sudo`.
    sudo_user: Option<String>,
    said: Said,
}

fn why(what: &str) -> impl Fn(io::Error) -> String + '_ {
    move |e| format!("{what}: {e}")
}

impl<'a, S: System> Headless<'a, S> {
    pub fn new(root: &Path, system: &'a mut S, sudo_user: Option<String>) -> Self {
        Headless {
            root: root.into(),
            system,
            sudo_user: sudo_user.filter(|u| !u.is_empty() && u != "root"),
            said: Vec::new(),
        }
    }

    fn at(&self, path: &str) -> PathBuf {
        self.root.join(path)
    }

    fn say(&mut self, what: &'static str, how: impl Into<String>) {
        self.said.push((what, how.into()));
    }

    fn has_program(&self, name: &str) -> bool {
        let folders = ["usr/bin", "usr/sbin", "bin", "sbin"];
        folders.iter().any(|f| self.at(f).join(name).exists())
    }

    // --- What was there.

    fn held(&self) -> Result<Option<Before>, String> {
        let file = self.at(HELD).join("before.json");
        let text = match fs::read_to_string(&file) {
            Ok(text) => text,
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(None),
            Err(e) => return Err(format!("{}: {e}", file.display())),
        };
        let before: Before =
            serde_json::from_str(&text).map_err(|e| format!("{}: {e}", file.display()))?;
        if before.format != 1 {
            return Err(format!(
                "{}: written by a later version of Anyway Route",
                file.display()
            ));
        }
        Ok(Some(before))
    }

    fn hold(&self, before: &Before) -> Result<(), String> {
        let text = serde_json::to_string_pretty(before).map_err(|e| e.to_string())?;
        write(&self.at(HELD).join("before.json"), &text)
    }

    /// Looks, and writes down what is there, before anything is changed.
    fn first_look(&mut self, people: &[Person]) -> Result<Before, String> {
        let held = self.at(HELD);
        let files = held.join("files");
        fs::create_dir_all(&files).map_err(why("/var/lib/anyway-route-headless"))?;
        let _ = fs::set_permissions(&held, fs::Permissions::from_mode(0o700));
        let mut list = Vec::new();
        for (i, path) in FILES.iter().enumerate() {
            let from = self.at(path);
            let was = from.exists();
            if was {
                fs::copy(&from, files.join(i.to_string())).map_err(why(path))?;
            }
            list.push(FileBefore {
                path: (*path).into(),
                was,
                wrote: None,
            });
        }
        let is = |s: &mut S, what| s.run("systemctl", &[what, "--quiet", UNIT]).is_some();
        let (enabled, active) = (is(self.system, "is-enabled"), is(self.system, "is-active"));
        let mut users = Vec::new();
        for p in people {
            let is = |h: &mut Self, what| h.as_person(p, &[what, "--quiet", UNIT]).is_some();
            let (enabled, active) = (is(self, "is-enabled"), is(self, "is-active"));
            if enabled || active {
                users.push(UserBefore {
                    name: p.name.clone(),
                    enabled,
                    active,
                });
            }
        }
        let state = self.at(STATE);
        let before = Before {
            format: 1,
            files: list,
            enabled,
            active,
            users,
            state: match (state.exists(), state.join("patch.toml").exists()) {
                (false, _) => StateBefore::None,
                (true, false) => StateBefore::NoPatch,
                (true, true) => StateBefore::Patch,
            },
        };
        self.hold(&before)?;
        Ok(before)
    }

    /// Writes one of [`FILES`], unless it reads so already. Whether it did.
    fn put(&self, before: &mut Before, path: &str, text: &str) -> Result<bool, String> {
        let to = self.at(path);
        if fs::read_to_string(&to).is_ok_and(|now| now == text) {
            return Ok(false);
        }
        if let Some(f) = before.files.iter_mut().find(|f| f.path == path) {
            f.wrote = Some(text.into());
        }
        self.hold(before)?;
        write(&to, text)?;
        Ok(true)
    }

    // --- The people whose own service runs, or could.

    fn as_person(&mut self, p: &Person, args: &[&str]) -> Option<String> {
        let runtime = format!("XDG_RUNTIME_DIR=/run/user/{}", p.uid);
        let mut all = vec!["-u", &p.name, "--", "env", &runtime, "systemctl", "--user"];
        all.extend(args);
        self.system.run("runuser", &all)
    }

    fn person(&mut self, who: &str) -> Option<Person> {
        let line = self.system.run("getent", &["passwd", who])?;
        let mut fields = line.split(':');
        let (name, uid) = (fields.next()?.to_string(), fields.nth(1)?.to_string());
        let folder = self.at(fields.nth(2)?.trim_start_matches('/'));
        Some(Person { name, uid, folder })
    }

    /// Those whose systemd manager runs.
    fn people(&mut self) -> Vec<Person> {
        let mut ids: Vec<String> = fs::read_dir(self.at("run/user"))
            .into_iter()
            .flatten()
            .flatten()
            .filter(|d| d.path().join("systemd/private").exists())
            .map(|d| d.file_name().to_string_lossy().into_owned())
            .collect();
        ids.sort();
        ids.iter().filter_map(|id| self.person(id)).collect()
    }

    // --- The set-up.

    fn refuse(&self) -> Result<(), String> {
        if !self.at("run/systemd/system").is_dir() {
            return Err("needs a Linux that runs on systemd".into());
        }
        let units = ["etc", "usr/lib", "lib"].map(|d| self.at(d).join("systemd/system").join(UNIT));
        if !units.iter().any(|unit| unit.exists()) {
            return Err(
                "needs the Anyway Route package (the service anyway-route.service is not installed): https://github.com/Anyway-Audio/anyway-route/blob/main/docs/getting-started/linux.md".into(),
            );
        }
        Ok(())
    }

    /// `card`: the sound card asked for; None: none, and a second run leaves it as it is.
    pub fn set_up(mut self, card: Option<&str>) -> Result<Said, String> {
        self.refuse()?;
        let people = self.people();
        let held = self.held()?;
        let again = held.is_some();
        let mut before = match held {
            Some(b) => b,
            None => self.first_look(&people)?,
        };
        let runs = self
            .system
            .run("systemctl", &["is-active", "--quiet", UNIT])
            .is_some();

        // Who had it so far: their options and their patch, read before their service ends.
        let source = self.whose(&people, &before);
        let changed = self.options(&mut before, source.as_ref(), card, again)?;
        let mut off = Vec::new();
        for p in &people {
            if self
                .as_person(p, &["is-enabled", "--quiet", UNIT])
                .is_some()
                || self.as_person(p, &["is-active", "--quiet", UNIT]).is_some()
            {
                if self.as_person(p, &["disable", "--now", UNIT]).is_none() {
                    return Err(format!(
                        "the service of {} could not be stopped. As {}: systemctl --user disable --now anyway-route",
                        p.name, p.name
                    ));
                }
                off.push(p.name.clone());
            }
        }
        self.patch(source.as_ref().filter(|_| !runs))?;
        self.watchdog(&mut before)?;
        self.journal(&mut before)?;
        self.updates(&mut before)?;

        if self.system.run("systemctl", &["enable", UNIT]).is_none() {
            return Err("systemctl enable anyway-route failed".into());
        }
        let mut service = String::from("anyway-route.service, from boot");
        if !off.is_empty() {
            service += &format!("; off: the service of {}", off.join(", "));
        }
        if !runs {
            self.system.run("systemctl", &["start", "--no-block", UNIT]);
        } else if changed {
            service += "; runs with the options before until: sudo systemctl restart anyway-route";
        }
        self.said.insert(0, ("Service", service));
        self.forwarding();
        self.page();
        self.say("Undo", "sudo anyway-route headless --undo");
        Ok(self.said)
    }

    /// The person whose patch and options are taken along: who typed sudo, or the only one whose
    /// service was on.
    fn whose(&mut self, people: &[Person], before: &Before) -> Option<Person> {
        if let Some(p) = self.sudo_user.clone().and_then(|u| self.person(&u)) {
            if self.folder_of(&p).join("patch.toml").exists() || before.users.is_empty() {
                return Some(p);
            }
        }
        let [only] = before.users.as_slice() else {
            return None;
        };
        let name = &people.iter().find(|p| p.name == only.name)?.name;
        self.person(name)
    }

    fn options_of(&self, p: &Person) -> String {
        fs::read_to_string(p.folder.join(".config/anyway-route/service.env")).unwrap_or_default()
    }

    /// Where a person's engine keeps its patch.
    fn folder_of(&self, p: &Person) -> PathBuf {
        let given = options::place(&given(&self.options_of(p)).unwrap_or_default());
        match given.filter(|g| g.starts_with('/')) {
            Some(dir) => self.at(dir.trim_start_matches('/')),
            None => p.folder.join(".config/anyway-route"),
        }
    }

    /// `/etc/default/anyway-route`. Whether it was changed.
    fn options(
        &mut self,
        before: &mut Before,
        source: Option<&Person>,
        card: Option<&str>,
        again: bool,
    ) -> Result<bool, String> {
        let now = fs::read_to_string(self.at(OPTIONS)).unwrap_or_default();
        let (text, from) = match (given(&now), source) {
            (Some(_), _) => (now, None),
            (None, Some(p)) => {
                let theirs = self.options_of(p);
                let none = given(&theirs).is_none();
                // What else stands there is the system's own; only a file without options is filled.
                (
                    if none { now } else { now + &theirs },
                    (!none).then(|| p.name.clone()),
                )
            }
            (None, None) => (now, None),
        };
        let args = given(&text).unwrap_or_default();
        let card = match (card, again) {
            (Some(card), _) => card.to_string(),
            (None, true) => card_of(&args).unwrap_or_else(|| "null".into()),
            (None, false) => "null".into(),
        };
        let args = without_places(&args, &card);
        let text = file_with(&text, &args);
        let changed = self.put(before, OPTIONS, &text)?;
        let from = from.map_or(String::new(), |who| format!("; taken from {who}'s service"));
        self.say("Options", format!("{args} (/{OPTIONS}{from})"));
        Ok(changed)
    }

    /// The patch of the person who had it so far, where the service has none yet.
    fn patch(&mut self, source: Option<&Person>) -> Result<(), String> {
        let state = self.at(STATE);
        if state.join("patch.toml").exists() {
            self.say("Patch", format!("/{STATE}, as it was"));
            return Ok(());
        }
        let from = source.map(|p| self.folder_of(p));
        let Some(from) = from.filter(|f| f.join("patch.toml").exists()) else {
            self.say("Patch", format!("new, in /{STATE}"));
            return Ok(());
        };
        if state.exists() {
            let aside = self.at(HELD).join("state");
            if !aside.exists() {
                self.move_state(&aside)?;
            }
        }
        // Whole or not at all: under another name until every file is there. systemd gives the
        // folder to the service's own user at the start (DynamicUser=).
        let new = self.at("var/lib/.anyway-route.new");
        let _ = fs::remove_dir_all(&new);
        copy_folder(&from, &new).map_err(why("the patch could not be taken along"))?;
        fs::rename(&new, &state).map_err(why("the patch could not be taken along"))?;
        self.say("Patch", format!("copied from {}", self.shown(&from)));
        Ok(())
    }

    fn shown(&self, path: &Path) -> String {
        let below = path.strip_prefix(&self.root).unwrap_or(path);
        Path::new("/").join(below).display().to_string()
    }

    /// Moves the service's folder, which systemd keeps as a link into /var/lib/private.
    fn move_state(&self, to: &Path) -> Result<(), String> {
        let state = self.at(STATE);
        let link = fs::symlink_metadata(&state).is_ok_and(|m| m.is_symlink());
        let real = if link {
            self.at("var/lib/private/anyway-route")
        } else {
            state.clone()
        };
        if real.exists() {
            fs::rename(&real, to).map_err(why("/var/lib/anyway-route"))?;
        }
        if link {
            fs::remove_file(&state).map_err(why("/var/lib/anyway-route"))?;
        }
        Ok(())
    }

    fn watchdog(&mut self, before: &mut Before) -> Result<(), String> {
        if !self.at("dev/watchdog").exists() {
            self.say(
                "Hardware watchdog",
                "none found: a computer that hangs stays so",
            );
            return Ok(());
        }
        if self.put(before, WATCHDOG, WATCHDOG_TEXT)? {
            // Reads its settings again; the services go on.
            self.system.run("systemctl", &["daemon-reexec"]);
        }
        self.say("Hardware watchdog", "on, 15 s");
        Ok(())
    }

    fn journal(&mut self, before: &mut Before) -> Result<(), String> {
        if self.put(before, JOURNAL, JOURNAL_TEXT)? {
            // The services keep their connection to it, and go on.
            self.system
                .run("systemctl", &["restart", "systemd-journald.service"]);
        }
        let mut how = String::from("in memory, 32 MB at most, gone at a restart");
        let active = ["is-active", "--quiet", "rsyslog.service"];
        if self.system.run("systemctl", &active).is_some() {
            how += "; rsyslog still writes /var/log/syslog to the disk";
        }
        self.say("System log", how);
        Ok(())
    }

    fn updates(&mut self, before: &mut Before) -> Result<(), String> {
        if !self.at("etc/apt/apt.conf.d").is_dir() {
            self.say(
                "Security updates",
                "not set up: this is not done on a system without apt",
            );
            return Ok(());
        }
        self.put(before, UPDATES, UPDATES_TEXT)?;
        let mut how = if self.has_program("unattended-upgrade") {
            String::from("automatic; the computer is not started again for them")
        } else {
            String::from("NOT automatic: sudo apt install unattended-upgrades")
        };
        if self.has_program("needrestart") {
            how += match self.at("etc/needrestart/conf.d/anyway-route.conf").exists() {
                true => "; the engine goes on",
                false => "; needrestart STARTS THE ENGINE AGAIN: /etc/needrestart/conf.d/anyway-route.conf is missing",
            };
        }
        self.say("Security updates", how);
        Ok(())
    }

    /// Looked at only: what switched it on may need it.
    fn forwarding(&mut self) {
        let on = |path: &str| {
            fs::read_to_string(self.at(path)).is_ok_and(|v| v.trim() != "0" && !v.trim().is_empty())
        };
        let v4 = on("proc/sys/net/ipv4/ip_forward");
        let v6 = on("proc/sys/net/ipv6/conf/all/forwarding");
        let how = match (v4, v6) {
            (false, false) => "off: nothing passes between the networks".to_string(),
            _ => {
                let which = match (v4, v6) {
                    (true, true) => "IPv4 and IPv6",
                    (true, _) => "IPv4",
                    _ => "IPv6",
                };
                format!("WARNING: on ({which}), switched on by something else (Docker or a VPN does that): this computer passes packets between its networks")
            }
        };
        self.say("Forwarding", how);
    }

    /// Where the page is, once the engine says its address.
    fn page(&mut self) {
        let text = fs::read_to_string(self.at(OPTIONS)).unwrap_or_default();
        let Some(port) = options::page_port(&given(&text).unwrap_or_default()) else {
            self.say("Page", "none (by its options)");
            return;
        };
        let show = ["show", "-p", "StatusText", "--value", UNIT];
        let mut address = None;
        for _ in 0..30 {
            let status = self.system.run("systemctl", &show).unwrap_or_default();
            address = running_on(&status);
            if address.is_some() {
                break;
            }
            self.system.wait(Duration::from_secs(1));
        }
        let name = fs::read_to_string(self.at("proc/sys/kernel/hostname")).unwrap_or_default();
        let name = crate::local_name(Some(&name));
        let by_name = name.map_or(String::new(), |n| format!("http://{n}.local:{port}/"));
        let how = match address {
            Some(a) => format!("http://{a}:{port}/  {by_name}"),
            None => format!("{by_name}  the engine does not run yet: journalctl -u anyway-route"),
        };
        self.say("Page", how.trim().to_string());
    }

    // --- And back.

    pub fn undo(mut self) -> Result<Said, String> {
        let Some(before) = self.held()? else {
            return Err("nothing to undo: `anyway-route headless` was not run here".into());
        };
        let quiet = |what| [what, "--quiet", UNIT];
        if !before.active {
            self.system.run("systemctl", &["stop", UNIT]);
            if self.system.run("systemctl", &quiet("is-active")).is_some() {
                return Err(
                    "the service could not be stopped: systemctl status anyway-route".into(),
                );
            }
        }
        if !before.enabled {
            self.system.run("systemctl", &["disable", UNIT]);
        }
        self.say(
            "Service",
            match (before.enabled, before.active) {
                (true, _) => "anyway-route.service, as it was",
                (false, true) => "anyway-route.service: not from boot, as it was; it runs",
                (false, false) => "anyway-route.service: off, as it was",
            },
        );
        let kept = self.free(KEPT);
        self.patch_back(&before, &kept)?;

        let mut changed = Vec::new();
        for (i, f) in before.files.iter().enumerate() {
            let at = self.at(&f.path);
            let now = fs::read(&at).ok();
            let held = self.at(HELD).join("files").join(i.to_string());
            let was = match f.was {
                true => Some(fs::read(&held).map_err(why(&f.path))?),
                false => None,
            };
            if now == was {
                continue;
            }
            // Changed by a person since: not lost.
            let ours = f.wrote.as_ref().map(|t| t.as_bytes());
            if let Some(now) = now.as_deref().filter(|now| Some(*now) != ours) {
                let to = kept.join(f.path.replace('/', "-"));
                fs::create_dir_all(&kept).map_err(why(&f.path))?;
                fs::write(&to, now).map_err(why(&f.path))?;
                let how = format!("/{}, changed since: kept as {}", f.path, self.shown(&to));
                self.say("File", how);
            }
            match f.was {
                true => put_back(&held, &at).map_err(why(&f.path))?,
                false => fs::remove_file(&at).map_err(why(&f.path))?,
            }
            changed.push(f.path.clone());
        }
        let has = |path: &str| changed.iter().any(|c| c == path);
        if has(WATCHDOG) {
            self.system.run("systemctl", &["daemon-reexec"]);
        }
        if has(JOURNAL) {
            self.system
                .run("systemctl", &["restart", "systemd-journald.service"]);
        }
        let back = match changed.len() {
            0 => "as they were".to_string(),
            _ => format!("as they were: /{}", changed.join(", /")),
        };
        self.say("Files", back);
        if before.active && has(OPTIONS) {
            self.say(
                "Options",
                "taken up at: sudo systemctl restart anyway-route",
            );
        }
        for u in &before.users {
            let Some(p) = self.person(&u.name) else {
                continue;
            };
            let on = (!u.enabled || self.as_person(&p, &["enable", UNIT]).is_some())
                && (!u.active || self.as_person(&p, &["start", "--no-block", UNIT]).is_some());
            let how = match on {
                true => format!("of {}: on, as it was", u.name),
                false => format!(
                    "of {}: NOT on again. As {}: systemctl --user enable --now anyway-route",
                    u.name, u.name
                ),
            };
            self.say("Service", how);
        }
        fs::remove_dir_all(self.at(HELD)).map_err(why("/var/lib/anyway-route-headless"))?;
        Ok(self.said)
    }

    /// The service's folder as it was; what the box had in it since is kept beside it.
    fn patch_back(&mut self, before: &Before, kept: &Path) -> Result<(), String> {
        if before.state == StateBefore::Patch {
            self.say("Patch", format!("/{STATE}, with the changes since"));
            return Ok(());
        }
        let aside = self.at(HELD).join("state");
        // A folder that had no patch, and was not set aside, is still the same one.
        if before.state == StateBefore::NoPatch && !aside.exists() {
            return Ok(());
        }
        if self.at(STATE).exists() {
            fs::create_dir_all(kept).map_err(why("/var/lib/anyway-route.headless"))?;
            let _ = fs::set_permissions(kept, fs::Permissions::from_mode(0o700));
            let to = kept.join("state");
            self.move_state(&to)?;
            let how = format!(
                "the box's own, with its changes: kept in {}",
                self.shown(&to)
            );
            self.say("Patch", how);
        }
        if aside.exists() {
            fs::rename(&aside, self.at(STATE)).map_err(why("/var/lib/anyway-route"))?;
        }
        Ok(())
    }

    /// `path`, or the first of `path-2`, `path-3` ... that is not there.
    fn free(&self, path: &str) -> PathBuf {
        let names = (2..).map(|n| format!("{path}-{n}"));
        std::iter::once(path.to_string())
            .chain(names)
            .map(|p| self.at(&p))
            .find(|p| !p.exists())
            .unwrap_or_else(|| self.at(path))
    }
}

/// The address in the engine's status: "0.1.0-beta.10, running on 192.0.2.10".
fn running_on(status: &str) -> Option<std::net::Ipv4Addr> {
    let rest = status.split("running on ").nth(1)?;
    rest.split(|c: char| c != '.' && !c.is_ascii_digit())
        .next()?
        .parse()
        .ok()
}

/// Whole or not at all, its folder made.
fn write(to: &Path, text: &str) -> Result<(), String> {
    let of = |e: io::Error| format!("{}: {e}", to.display());
    if let Some(dir) = to.parent() {
        fs::create_dir_all(dir).map_err(of)?;
    }
    // A name that neither systemd nor apt reads.
    let mut new = to.as_os_str().to_owned();
    new.push(".anyway-new~");
    let new = PathBuf::from(new);
    let mode = fs::metadata(to).map_or(0o644, |m| m.mode() & 0o7777);
    let written = fs::File::create(&new).and_then(|mut f| {
        io::Write::write_all(&mut f, text.as_bytes())?;
        f.sync_all()
    });
    written.map_err(of)?;
    fs::set_permissions(&new, fs::Permissions::from_mode(mode)).map_err(of)?;
    fs::rename(&new, to).map_err(of)
}

/// The file kept, with its bytes and its mode, at its old place.
fn put_back(held: &Path, to: &Path) -> io::Result<()> {
    let mut new = to.as_os_str().to_owned();
    new.push(".anyway-new~");
    fs::copy(held, &new)?;
    fs::rename(&new, to)
}

/// A person's folder, without what is theirs alone: the options of their service, the lock, the
/// log. Links are not followed: root reads here what a user wrote.
fn copy_folder(from: &Path, to: &Path) -> io::Result<()> {
    fs::create_dir(to)?;
    fs::set_permissions(to, fs::Permissions::from_mode(0o700))?;
    for entry in fs::read_dir(from)? {
        let entry = entry?;
        let name = entry.file_name();
        let text = name.to_string_lossy();
        let theirs = text.starts_with("service.env")
            || text.ends_with(".lock")
            || text.ends_with(".tmp")
            || text.contains(".log");
        let kind = entry.file_type()?;
        if theirs || kind.is_symlink() {
            continue;
        }
        if kind.is_dir() {
            copy_folder(&entry.path(), &to.join(&name))?;
        } else if kind.is_file() {
            let mut file = fs::OpenOptions::new()
                .read(true)
                .custom_flags(libc::O_NOFOLLOW)
                .open(entry.path())?;
            let mut bytes = Vec::new();
            file.read_to_end(&mut bytes)?;
            fs::write(to.join(&name), bytes)?;
        }
    }
    Ok(())
}

/// The command. Its answer: what is said, and whether it went well.
pub fn command(card: Option<&str>, undo: bool) -> Result<String, String> {
    // SAFETY: geteuid(2) has no arguments, touches no memory and cannot fail.
    if unsafe { libc::geteuid() } != 0 {
        let undo = if undo { " --undo" } else { "" };
        return Err(format!("needs root: sudo anyway-route headless{undo}"));
    }
    let mut system = ThisComputer;
    let user = std::env::var("SUDO_USER").ok();
    let box_ = Headless::new(Path::new("/"), &mut system, user);
    let said = if undo {
        box_.undo()?
    } else {
        box_.set_up(card).map_err(|e| {
            format!("{e}\nTo go on: run it again. To go back: sudo anyway-route headless --undo")
        })?
    };
    Ok(table(&said))
}

fn table(said: &Said) -> String {
    let line = |(what, how): &(&str, String)| format!("{what:<18} {how}");
    said.iter().map(line).collect::<Vec<_>>().join("\n")
}

// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

//! The set-up and its undo in a folder that stands for the computer, with a systemd that only
//! remembers. With a real one: packaging/linux/test-headless.sh.

use std::collections::{BTreeMap, BTreeSet};

use super::options::page_port;
use super::*;

/// The services that are on and that run, by "system" or a person's name, and what was asked.
#[derive(Default)]
struct Fake {
    enabled: BTreeSet<String>,
    active: BTreeSet<String>,
    people: BTreeMap<String, String>,
    asked: Vec<String>,
}

impl Fake {
    fn with(people: &[&str]) -> Fake {
        let line = |(i, n): (usize, &&str)| {
            let uid = 1000 + i;
            (
                n.to_string(),
                format!("{n}:x:{uid}:{uid}::/home/{n}:/bin/sh"),
            )
        };
        Fake {
            people: people.iter().enumerate().map(line).collect(),
            ..Fake::default()
        }
    }
    fn on(mut self, who: &str) -> Fake {
        self.enabled.insert(who.into());
        self.active.insert(who.into());
        self
    }
    fn systemctl(&mut self, who: &str, args: &[&str]) -> Option<String> {
        let is = |set: &BTreeSet<String>| set.contains(who).then(String::new);
        if args.last() != Some(&UNIT) {
            return (args[0] != "is-active").then(String::new);
        }
        let now = args.contains(&"--now");
        match args[0] {
            "is-enabled" => return is(&self.enabled),
            "is-active" => return is(&self.active),
            "enable" => drop(self.enabled.insert(who.into())),
            "disable" => {
                self.enabled.remove(who);
                if now {
                    self.active.remove(who);
                }
            }
            "start" => drop(self.active.insert(who.into())),
            "stop" => drop(self.active.remove(who)),
            "show" => {
                let on = is(&self.active)?;
                return Some(format!("{on}0.1.0-beta.10, running on 192.0.2.10; more"));
            }
            other => panic!("systemctl {other}"),
        }
        Some(String::new())
    }
}

impl System for Fake {
    fn run(&mut self, program: &str, args: &[&str]) -> Option<String> {
        self.asked.push(format!("{program} {}", args.join(" ")));
        match program {
            "getent" => {
                let uid = |l: &&String| l.split(':').nth(2) == Some(args[1]);
                let line = self.people.get(args[1]);
                line.or_else(|| self.people.values().find(uid)).cloned()
            }
            "runuser" => self.systemctl(args[1], &args[7..]),
            "systemctl" => self.systemctl("system", args),
            other => panic!("{other}"),
        }
    }
    fn wait(&mut self, _: Duration) {}
}

/// A folder that stands for a computer with the package, and is taken away at the end.
struct Root(PathBuf);

impl Root {
    fn new(name: &str) -> Root {
        let at = format!("anyway-headless-{}-{name}", std::process::id());
        let root = Root(std::env::temp_dir().join(at));
        let _ = fs::remove_dir_all(&root.0);
        for (file, text) in [
            ("run/systemd/system/.keep", ""),
            ("usr/lib/systemd/system/anyway-route.service", "[Service]\n"),
            ("etc/apt/apt.conf.d/20auto-upgrades", "theirs\n"),
            ("etc/needrestart/conf.d/anyway-route.conf", "ours\n"),
            ("usr/bin/unattended-upgrade", ""),
            ("usr/sbin/needrestart", ""),
            ("dev/watchdog", ""),
            ("proc/sys/net/ipv4/ip_forward", "0\n"),
            ("proc/sys/kernel/hostname", "anyway-3f2a\n"),
        ] {
            root.put(file, text);
        }
        root
    }
    fn put(&self, file: &str, text: &str) {
        let at = self.0.join(file);
        fs::create_dir_all(at.parent().unwrap()).unwrap();
        fs::write(at, text).unwrap();
    }
    fn read(&self, file: &str) -> String {
        fs::read_to_string(self.0.join(file)).unwrap_or_else(|e| panic!("{file}: {e}"))
    }
    /// Every file with its bytes and mode, and every folder.
    fn all(&self) -> BTreeMap<String, String> {
        fn walk(dir: &Path, root: &Path, out: &mut BTreeMap<String, String>) {
            for e in fs::read_dir(dir).unwrap().flatten() {
                let (path, kind) = (e.path(), e.file_type().unwrap());
                let name = path.strip_prefix(root).unwrap().display().to_string();
                if kind.is_dir() {
                    walk(&path, root, out);
                } else {
                    let mode = e.metadata().unwrap().mode() & 0o7777;
                    let bytes = fs::read(&path).unwrap_or_default();
                    out.insert(
                        name,
                        format!("{mode:o} {}", String::from_utf8_lossy(&bytes)),
                    );
                }
            }
        }
        let mut out = BTreeMap::new();
        walk(&self.0, &self.0, &mut out);
        out
    }
    fn person(&self, uid: u32, name: &str, options: &str, patch: &str) {
        self.put(&format!("run/user/{uid}/systemd/private"), "");
        let dir = format!("home/{name}/.config/anyway-route");
        self.put(&format!("{dir}/service.env"), options);
        self.put(&format!("{dir}/patch.toml"), patch);
        self.put(&format!("{dir}/device-id"), "the id");
        self.put(&format!("{dir}/patch.toml.lock"), "1");
        self.put(&format!("{dir}/patch.engine.log"), "long");
    }
}

impl Drop for Root {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn set_up(root: &Root, system: &mut Fake, sudo: Option<&str>, card: Option<&str>) -> String {
    let of = Headless::new(&root.0, system, sudo.map(String::from));
    table(&of.set_up(card).unwrap())
}

fn undo(root: &Root, system: &mut Fake) -> String {
    table(&Headless::new(&root.0, system, None).undo().unwrap())
}

#[track_caller]
fn has(said: &str, what: &str) {
    assert!(said.contains(what), "not said: {what}\n{said}");
}

#[test]
fn a_fresh_box_gets_the_service_and_undo_leaves_nothing_of_it() {
    let root = Root::new("fresh");
    let before = root.all();
    let mut system = Fake::default();
    let said = set_up(&root, &mut system, None, None);
    assert_eq!(root.read(OPTIONS), "ANYWAY_ROUTE_ARGS=--card null\n");
    assert!(system.enabled.contains("system") && system.active.contains("system"));
    has(
        &said,
        "http://192.0.2.10:8080/  http://anyway-3f2a.local:8080/",
    );
    has(&said, "on, 15 s");
    has(&said, "off: nothing passes between the networks");
    has(
        &said,
        "automatic; the computer is not started again for them; the engine goes on",
    );
    assert!(system
        .asked
        .contains(&"systemctl daemon-reexec".to_string()));
    // What the engine made since.
    root.put("var/lib/anyway-route/patch.toml", "the box's");
    let said = undo(&root, &mut system);
    has(&said, "kept in /var/lib/anyway-route.headless/state");
    assert!(system.enabled.is_empty() && system.active.is_empty());
    let mut after = root.all();
    let kept = after.remove("var/lib/anyway-route.headless/state/patch.toml");
    assert!(kept.unwrap().ends_with("the box's"));
    assert_eq!(after, before);
}

#[test]
fn a_persons_patch_and_options_are_taken_along_and_given_back() {
    let root = Root::new("person");
    let options =
        "RUST_LOG=info\nANYWAY_ROUTE_ARGS=--name \"Rack Pi\" --card virtual --interface eth1\n";
    root.person(1000, "ada", options, "ada's");
    root.put(OPTIONS, "# the system's own\n");
    fs::set_permissions(root.0.join(OPTIONS), fs::Permissions::from_mode(0o640)).unwrap();
    // Nothing a person links to is read as root.
    root.put("etc/shadow", "secret");
    let link = root.0.join("home/ada/.config/anyway-route/labels.toml");
    std::os::unix::fs::symlink(root.0.join("etc/shadow"), link).unwrap();
    let before = root.all();
    let mut system = Fake::with(&["ada"]).on("ada");
    let said = set_up(&root, &mut system, Some("ada"), None);
    has(&said, "off: the service of ada");
    has(&said, "copied from /home/ada/.config/anyway-route");
    assert_eq!(
        root.read(OPTIONS),
        "# the system's own\nANYWAY_ROUTE_ARGS=\"--name \\\"Rack Pi\\\" --interface eth1 --card null\"\n"
    );
    let state = root.0.join(STATE);
    let mut names: Vec<_> = fs::read_dir(&state)
        .unwrap()
        .flatten()
        .map(|e| e.file_name())
        .collect();
    names.sort();
    assert_eq!(names, ["device-id", "patch.toml"]);
    assert_eq!(system.active, BTreeSet::from(["system".to_string()]));
    // The engine of the person ended before its files were read.
    let at = |what: &str| system.asked.iter().position(|a| a.contains(what)).unwrap();
    assert!(at("disable --now") < at("systemctl enable"));

    has(&undo(&root, &mut system), "of ada: on, as it was");
    assert_eq!(system.active, BTreeSet::from(["ada".to_string()]));
    assert_eq!(system.enabled, BTreeSet::from(["ada".to_string()]));
    let mut after = root.all();
    after.retain(|name, _| !name.starts_with(KEPT));
    assert_eq!(after, before);
}

#[test]
fn of_a_persons_variables_the_options_alone_reach_the_system_service() {
    let root = Root::new("variables");
    let theirs = "LD_PRELOAD=/tmp/x.so\nANYWAY_ROUTE_ARGS=--interface eth0\nRUST_LOG=trace\n";
    root.person(1000, "ada", theirs, "");
    root.put(OPTIONS, "# The system's own\nTZ=UTC\n");
    set_up(
        &root,
        &mut Fake::with(&["ada"]).on("ada"),
        Some("ada"),
        None,
    );
    let now = root.read(OPTIONS);
    has(
        &now,
        "# The system's own\nTZ=UTC\nANYWAY_ROUTE_ARGS=--interface eth0",
    );
    assert!(
        !now.contains("LD_PRELOAD") && !now.contains("RUST_LOG"),
        "{now}"
    );
    assert_eq!(
        options::file_with("", "--name a\nLD_PRELOAD=x")
            .lines()
            .count(),
        1
    );
}

#[test]
fn run_again_it_changes_nothing_and_starts_nothing_again() {
    let root = Root::new("again");
    let before = root.all();
    let mut system = Fake::default();
    set_up(&root, &mut system, None, Some("device"));
    has(&root.read(OPTIONS), "--card device");
    let once = root.all();
    system.asked.clear();
    let said = set_up(&root, &mut system, None, None);
    assert_eq!(root.all(), once);
    let changes = |a: &String| {
        ["restart", "start ", "stop", "daemon-reexec"]
            .iter()
            .any(|c| a.contains(c))
    };
    assert!(!system.asked.iter().any(changes), "{:?}", system.asked);
    assert!(!said.contains("until"), "{said}");
    // Another card: the engine that runs goes on, and is told of.
    system.asked.clear();
    let said = set_up(&root, &mut system, None, Some("null"));
    has(&said, "until: sudo systemctl restart anyway-route");
    assert!(!system.asked.iter().any(changes), "{:?}", system.asked);
    // And undo still goes back to before the first.
    undo(&root, &mut system);
    assert_eq!(root.all(), before);
}

#[test]
fn a_system_service_that_ran_before_runs_on_with_its_patch() {
    let root = Root::new("system");
    root.put(OPTIONS, "ANYWAY_ROUTE_ARGS=--interface eth0\n");
    root.put("var/lib/private/anyway-route/patch.toml", "the system's");
    let link = root.0.join(STATE);
    std::os::unix::fs::symlink(root.0.join("var/lib/private/anyway-route"), link).unwrap();
    root.person(1000, "ada", "", "ada's");
    let before = root.all();
    let mut system = Fake::with(&["ada"]).on("system");
    let said = set_up(&root, &mut system, Some("ada"), None);
    has(&said, "/var/lib/anyway-route, as it was");
    has(&said, "until: sudo systemctl restart anyway-route");
    assert_eq!(
        root.read(OPTIONS),
        "ANYWAY_ROUTE_ARGS=--interface eth0 --card null\n"
    );
    let said = undo(&root, &mut system);
    has(&said, "taken up at: sudo systemctl restart anyway-route");
    assert_eq!(system.active, BTreeSet::from(["system".to_string()]));
    assert!(
        !system.asked.iter().any(|a| a.contains("stop")),
        "{:?}",
        system.asked
    );
    assert_eq!(root.all(), before);
}

#[test]
fn a_file_changed_since_is_kept_beside_and_the_old_one_is_back() {
    let root = Root::new("edited");
    let mut system = Fake::default();
    set_up(&root, &mut system, None, None);
    root.put(OPTIONS, "ANYWAY_ROUTE_ARGS=--interface eth7\n");
    has(&undo(&root, &mut system), "changed since: kept as");
    assert!(!root.0.join(OPTIONS).exists());
    let kept = root.read("var/lib/anyway-route.headless/etc-default-anyway-route");
    assert_eq!(kept, "ANYWAY_ROUTE_ARGS=--interface eth7\n");
    let again = Headless::new(&root.0, &mut system, None).undo();
    assert!(again.unwrap_err().contains("nothing to undo"));
}

#[test]
fn what_is_missing_or_in_the_way_is_said() {
    let root = Root::new("missing");
    for gone in [
        "dev/watchdog",
        "usr/bin/unattended-upgrade",
        "etc/needrestart/conf.d/anyway-route.conf",
    ] {
        fs::remove_file(root.0.join(gone)).unwrap();
    }
    root.put("proc/sys/net/ipv4/ip_forward", "1\n");
    let said = set_up(&root, &mut Fake::default(), None, None);
    has(&said, "none found: a computer that hangs stays so");
    has(&said, "NOT automatic: sudo apt install unattended-upgrades");
    has(&said, "needrestart STARTS THE ENGINE AGAIN");
    has(&said, "WARNING: on (IPv4)");
    assert!(!root.0.join(WATCHDOG).exists());
    fs::remove_file(root.0.join("usr/lib/systemd/system/anyway-route.service")).unwrap();
    let refused = Headless::new(&root.0, &mut Fake::default(), None).set_up(None);
    assert!(refused
        .unwrap_err()
        .contains("needs the Anyway Route package"));
}

#[test]
fn the_options_are_read_as_systemd_reads_them() {
    let file = "A=1\nANYWAY_ROUTE_ARGS=--old\n  ANYWAY_ROUTE_ARGS=\"--name \\\"Rack Pi\\\"  --state-dir=/srv/a\"\nB=2";
    let args = given(file).unwrap();
    assert_eq!(args, "--name \"Rack Pi\"  --state-dir=/srv/a");
    assert_eq!(options::place(&args).as_deref(), Some("/srv/a"));
    assert_eq!(
        options::place("--patch /srv/b/patch.toml").as_deref(),
        Some("/srv/b")
    );
    let args = without_places(&args, "null");
    assert_eq!(args, "--name \"Rack Pi\" --card null");
    let again = file_with(file, &args);
    assert_eq!(
        again,
        "A=1\nANYWAY_ROUTE_ARGS=\"--name \\\"Rack Pi\\\" --card null\"\nB=2\n"
    );
    assert_eq!(given(&again).as_deref(), Some(args.as_str()));
    assert_eq!(
        given("ANYWAY_ROUTE_ARGS='--name x'").as_deref(),
        Some("--name x")
    );
    assert_eq!(given("# ANYWAY_ROUTE_ARGS=--no"), None);
    assert_eq!(page_port("--card null"), Some(8080));
    assert_eq!(page_port("--web 8090"), Some(8090));
    assert_eq!(page_port("--web=8090 --no-page"), None);
}

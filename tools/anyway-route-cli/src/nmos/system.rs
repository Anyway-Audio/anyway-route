// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

//! The IS-09 System API, read once when the node starts (docs/nmos.md, "System parameters").
//!
//! It is found by multicast DNS, so nothing proves who runs it. What it says is therefore never
//! put over what a person has set: the heartbeat interval is used (nobody sets one here); the
//! PTP domain, when it differs, and another system than last time are only said, by an alert each.

use std::collections::BTreeMap;
use std::net::{IpAddr, SocketAddr};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use anyway_control_discovery::net::anyway_dns::browser::BrowseEvent;
use anyway_control_discovery::net::anyway_dns::driver::Mdns;
use anyway_control_discovery::net::anyway_dns::sd::ServiceType;
use anyway_route::core::ident;
use anyway_route::core::nmos::model::is09::{
    Global, Reader, System, SystemChange, SystemIdentity, GLOBAL_PATH, SERVICE_TYPE,
};
use tokio::sync::watch;

use super::{http_get, lock_node, Shared_, MAX_FOUND};

/// The file beside the patch file that keeps which system the engine was last in.
pub const SYSTEM_FILE: &str = "nmos-system";
/// The longest one System API is waited for.
pub const SYSTEM_WAIT: Duration = Duration::from_secs(2);
/// A heartbeat interval above this is an alert: registries commonly drop a node after 12 s.
pub const SLOW_HEARTBEAT: Duration = Duration::from_secs(60);
const PASS: Duration = Duration::from_millis(250);

/// What the engine compares the system's parameters with.
#[derive(Clone, Debug, Default)]
pub struct Ours {
    /// The PTP domain the engine is on; none when it is on its own clock.
    pub domain: Option<u8>,
    /// Where [`SYSTEM_FILE`] is; none when nothing is written beside the patch file.
    pub file: Option<PathBuf>,
}

/// What a System API read says: a line for the history, and what is not as the engine is.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Told {
    /// For the history.
    pub lines: Vec<String>,
    /// It is another system than the last time: which, and which that was.
    pub other: Option<String>,
    /// Its PTP domain is not the engine's.
    pub domain: Option<String>,
    /// It asks for heartbeats further apart than [`SLOW_HEARTBEAT`].
    pub slow: Option<String>,
}

/// The System APIs that could not be read, for the history: one line a minute, with how many more
/// there were, whatever names they go by (anybody may announce any number).
#[derive(Default)]
struct Unread {
    said: Option<Instant>,
    more: u32,
}

/// How often [`Unread`] has a line.
const UNREAD_EVERY: Duration = Duration::from_secs(60);

impl Unread {
    fn line(&mut self, now: Instant, name: &str, why: &str) -> Option<String> {
        let soon = |t: Instant| now.saturating_duration_since(t) < UNREAD_EVERY;
        if self.said.is_some_and(soon) {
            self.more = self.more.saturating_add(1);
            return None;
        }
        self.said = Some(now);
        let more = match std::mem::take(&mut self.more) {
            0 => String::new(),
            n => format!(" ({n} more failed since the last line)"),
        };
        let name: String = name.chars().take(64).collect();
        Some(format!("NMOS: System API {name:?} not read: {why}{more}"))
    }
}

/// Finds a System API, reads its global resource and uses it; ends when that is done, or when
/// the node stops. Lines for the history go to `say`; what was read, to `tell`.
pub async fn read(
    node: Shared_,
    mdns: Mdns,
    development: bool,
    ours: Ours,
    say: Arc<dyn Fn(String) + Send + Sync>,
    tell: impl FnOnce(Told) + Send,
    mut stop: watch::Receiver<bool>,
) {
    let browse = match ServiceType::new(SERVICE_TYPE, "local")
        .map_err(|e| e.to_string())
        .and_then(|t| mdns.browse(vec![t]).map_err(|e| e.to_string()))
    {
        Ok(b) => b,
        Err(e) => return say(format!("NMOS: cannot browse for a System API: {e}")),
    };
    let start = Instant::now();
    let mut found: BTreeMap<String, (System, SocketAddr)> = BTreeMap::new();
    let mut reader = Reader::new(ident::random_u64());
    let mut unread = Unread::default();
    while !*stop.borrow() {
        while let Some(e) = browse.next_event() {
            take(&mut found, e, development);
        }
        reader.set_systems(found.values().map(|(s, _)| s.clone()).collect());
        if let Some(name) = reader.poll(start.elapsed()) {
            let at = found.get(&name).map(|(_, at)| *at);
            let got = match at {
                Some(at) => tokio::task::spawn_blocking(move || fetch(at))
                    .await
                    .unwrap_or_else(|_| Err("the read failed".into())),
                None => Err("it is gone".into()),
            };
            reader.answer(start.elapsed(), got.is_ok());
            match got {
                Ok(global) => {
                    lock_node(&node)
                        .registrar
                        .set_heartbeat_interval(global.heartbeat_interval());
                    return tell(told(&name, &global, &ours));
                }
                Err(e) => {
                    if let Some(line) = unread.line(Instant::now(), &name, &e) {
                        say(line);
                    }
                }
            }
        }
        tokio::select! {
            _ = tokio::time::sleep(PASS) => {}
            _ = stop.changed() => {}
        }
    }
}

fn take(found: &mut BTreeMap<String, (System, SocketAddr)>, e: BrowseEvent, development: bool) {
    match e {
        BrowseEvent::Found(info) | BrowseEvent::Updated(info) => {
            let get = |k: &str| std::str::from_utf8(info.txt.get(k).flatten()?).ok();
            let keys = ["pri", "api_ver", "api_proto", "api_auth"];
            let txt = keys.iter().filter_map(|k| Some((*k, get(k)?)));
            let system = System::from_txt(&info.instance, txt, development);
            let at = info.addresses.iter().find(|a| a.is_ipv4());
            let room = found.len() < MAX_FOUND || found.contains_key(&info.instance);
            match (system, at) {
                (Some(s), Some(a)) if room => {
                    found.insert(info.instance.clone(), (s, SocketAddr::new(*a, info.port)));
                }
                _ => {
                    found.remove(&info.instance);
                }
            }
        }
        BrowseEvent::Lost { instance, .. } => {
            found.remove(&instance);
        }
        _ => {}
    }
}

fn fetch(at: SocketAddr) -> Result<Global, String> {
    let nowhere =
        |a: std::net::Ipv4Addr| a.is_unspecified() || a.is_multicast() || a.is_broadcast();
    if matches!(at.ip(), IpAddr::V4(a) if nowhere(a)) {
        return Err(format!("{at} is not an address to ask"));
    }
    match http_get(
        at,
        &at.to_string(),
        GLOBAL_PATH,
        Instant::now() + SYSTEM_WAIT,
    )? {
        (200, body) => Global::from_json(&body),
        (status, _) => Err(format!("it answered {status}")),
    }
}

/// A system's label as a line or a file can hold it.
fn plain(label: &str) -> String {
    let kept = label.chars().filter(|c| !c.is_control());
    kept.take(64).collect::<String>().trim().to_string()
}

/// A system for people: its label, if it has one, and its ID.
fn named(label: &str, id: impl std::fmt::Display) -> String {
    match label {
        "" => id.to_string(),
        l => format!("{l:?} ({id})"),
    }
}

/// What the system read says beside what the engine is, and the system kept for the next start.
fn told(name: &str, global: &Global, ours: &Ours) -> Told {
    let system = global.system();
    let label = plain(&global.core.label);
    let mut out = Told::default();
    out.lines.push(format!(
        "NMOS: system {} read from {name:?}: a heartbeat every {} s",
        named(&label, system.id),
        global.is04.heartbeat_interval
    ));
    if let Some(m) = ours.domain.and_then(|d| global.domain_mismatch(d)) {
        out.domain = Some(format!(
            "{} says domain {}; this engine stays on {} (--ptp-domain)",
            named(&label, system.id),
            m.system,
            m.ours
        ));
    }
    if global.heartbeat_interval() > SLOW_HEARTBEAT {
        out.slow = Some(format!(
            "{} asks for a heartbeat only every {} s, and a registry may drop the engine in between. Once one has, the engine sends one every 5 s",
            named(&label, system.id),
            global.is04.heartbeat_interval
        ));
    }
    let Some(file) = &ours.file else { return out };
    let last = stored(file);
    let change = SystemChange::compare(last.as_ref().map(|(s, _)| *s), system);
    match (change, &last) {
        (SystemChange::Other, Some((was, its_label))) => {
            out.other = Some(format!(
                "now {}, before {}. The engine may have been moved; its routes and sends are as they were",
                named(&label, system.id),
                named(its_label, was.id)
            ));
        }
        (SystemChange::Updated, _) => {
            let line = "NMOS: the system's parameters changed since the last time";
            out.lines.push(line.into());
        }
        _ => {}
    }
    if change != SystemChange::Same {
        let text = format!("{} {} {label}\n", system.id, system.version);
        if let Err(e) = ident::write_whole(file, text.as_bytes()) {
            out.lines.push(format!(
                "NMOS: the system cannot be kept in {}: {e}",
                file.display()
            ));
        }
    }
    out
}

/// The system kept, and its label.
fn stored(file: &Path) -> Option<(SystemIdentity, String)> {
    let text = std::fs::read_to_string(file).ok()?;
    let mut parts = text.trim().splitn(3, ' ');
    let id = parts.next()?.parse().ok()?;
    let version = parts.next()?.parse().ok()?;
    Some((
        SystemIdentity { id, version },
        plain(parts.next().unwrap_or_default()),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn global(id: &str, version: &str, domain: u8) -> Global {
        let text = format!(
            r#"{{"id": "{id}", "version": "{version}", "label": "Plant\n", "description": "", "tags": {{}},
            "is04": {{"heartbeat_interval": 8}}, "ptp": {{"announce_receipt_timeout": 3, "domain_number": {domain}}}}}"#
        );
        Global::from_json(text.as_bytes()).unwrap()
    }

    #[test]
    fn systems_that_fail_are_one_line_a_minute() {
        let (mut u, start) = (Unread::default(), Instant::now());
        let lines: Vec<String> = (0..600u64)
            .filter_map(|n| {
                let at = start + Duration::from_millis(n * 250);
                u.line(at, &format!("sys-{n}"), "it answered 500")
            })
            .collect();
        assert_eq!(lines.len(), 3, "{lines:?}");
        assert_eq!(
            lines[0],
            "NMOS: System API \"sys-0\" not read: it answered 500"
        );
        assert!(lines[1].ends_with("(239 more failed since the last line)"));
    }

    #[test]
    fn a_system_is_said_and_kept_and_changes_nothing_a_person_set() {
        let dir = std::env::temp_dir().join(format!("anyway-route-system-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let ours = Ours {
            domain: Some(110),
            file: Some(dir.join(SYSTEM_FILE)),
        };
        let (a, b) = (
            "3b8be755-08ff-452b-b217-c9151eb21193",
            "4b8be755-08ff-452b-b217-c9151eb21193",
        );
        let said = |g: &Global| told("sys", g, &ours);
        let first = said(&global(a, "10:0", 127));
        assert_eq!((first.lines.len(), &first.other), (1, &None), "{first:?}");
        assert!(first.lines[0].contains("\"Plant\"") && first.lines[0].contains("every 8 s"));
        let domain = first.domain.unwrap();
        assert!(domain.contains("says domain 127; this engine stays on 110"));
        assert_eq!(first.slow, None);
        let mut slow = global(a, "10:0", 110);
        slow.is04.heartbeat_interval = 60;
        assert_eq!(said(&slow).slow, None);
        slow.is04.heartbeat_interval = 61;
        assert!(said(&slow).slow.unwrap().contains("only every 61 s"));
        let quiet = |t: Told| (t.lines.len(), t.other, t.domain) == (1, None, None);
        assert!(quiet(said(&global(a, "10:0", 110))), "the same system");
        assert!(said(&global(a, "11:0", 110)).lines[1].contains("changed since"));
        // Another: named, new and old.
        let other = said(&global(b, "1:0", 110)).other.unwrap();
        let names = format!("now \"Plant\" ({b}), before \"Plant\" ({a})");
        assert!(other.contains(&names), "{other}");
        assert!(
            quiet(said(&global(b, "1:0", 110))),
            "the next start: no more"
        );
        // Kept without a label, as by a build before labels were kept.
        std::fs::write(dir.join(SYSTEM_FILE), format!("{a} 1:0\n")).unwrap();
        let other = said(&global(b, "1:0", 110)).other.unwrap();
        assert!(other.contains(&format!("before {a}.")), "{other}");
        std::fs::write(dir.join(SYSTEM_FILE), "x").unwrap();
        assert!(quiet(said(&global(b, "1:0", 110))), "unreadable: the first");
        std::fs::remove_dir_all(&dir).unwrap();
    }
}

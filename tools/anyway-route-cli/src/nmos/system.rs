// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

//! The IS-09 System API, read once when the node starts (docs/nmos.md, "System parameters").
//!
//! It is found by multicast DNS, so nothing proves who runs it. What it says is therefore never
//! put over what a person has set: the heartbeat interval is used (nobody sets one here); the
//! PTP domain, when it differs, and another system than last time are only said.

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
const PASS: Duration = Duration::from_millis(250);

/// What the engine compares the system's parameters with.
#[derive(Clone, Debug, Default)]
pub struct Ours {
    /// The PTP domain the engine is on; none when it is on its own clock.
    pub domain: Option<u8>,
    /// Where [`SYSTEM_FILE`] is; none when nothing is written beside the patch file.
    pub file: Option<PathBuf>,
}

/// Finds a System API, reads its global resource and uses it; ends when that is done, or when
/// the node stops. Lines for the history go to `say`.
pub async fn read(
    node: Shared_,
    mdns: Mdns,
    development: bool,
    ours: Ours,
    say: Arc<dyn Fn(String) + Send + Sync>,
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
                    for l in lines(&name, &global, &ours) {
                        say(l);
                    }
                    return;
                }
                Err(e) => say(format!("NMOS: System API {name:?} not read: {e}")),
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

/// What the history says of the system read, and the system kept for the next start.
fn lines(name: &str, global: &Global, ours: &Ours) -> Vec<String> {
    let system = global.system();
    let label: String = global
        .core
        .label
        .chars()
        .filter(|c| !c.is_control())
        .take(64)
        .collect();
    let mut out = vec![format!(
        "NMOS: system {label:?} ({}) read from {name:?}: a heartbeat every {} s",
        system.id, global.is04.heartbeat_interval
    )];
    if let Some(m) = ours.domain.and_then(|d| global.domain_mismatch(d)) {
        out.push(format!(
            "NMOS: the system's PTP domain is {}; this engine stays on {} (--ptp-domain)",
            m.system, m.ours
        ));
    }
    let Some(file) = &ours.file else { return out };
    let change = SystemChange::compare(stored(file), system);
    match change {
        SystemChange::Other => out.push(
            "NMOS: this is another system than the last time: the engine may have been moved. Its routes and sends are as they were".into(),
        ),
        SystemChange::Updated => out.push("NMOS: the system's parameters changed since the last time".into()),
        _ => {}
    }
    if change != SystemChange::Same {
        let text = format!("{} {}\n", system.id, system.version);
        if let Err(e) = ident::write_whole(file, text.as_bytes()) {
            out.push(format!(
                "NMOS: the system cannot be kept in {}: {e}",
                file.display()
            ));
        }
    }
    out
}

fn stored(file: &Path) -> Option<SystemIdentity> {
    let text = std::fs::read_to_string(file).ok()?;
    let (id, version) = text.trim().split_once(' ')?;
    Some(SystemIdentity {
        id: id.parse().ok()?,
        version: version.parse().ok()?,
    })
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
        let said = |g: &Global| lines("sys", g, &ours);
        let first = said(&global(a, "10:0", 127));
        assert_eq!(first.len(), 2, "{first:?}");
        assert!(first[0].contains("\"Plant\"") && first[0].contains("every 8 s"));
        assert!(first[1].contains("PTP domain is 127; this engine stays on 110"));
        assert_eq!(said(&global(a, "10:0", 110)).len(), 1, "the same system");
        assert!(said(&global(a, "11:0", 110))[1].contains("changed since"));
        assert!(said(&global(b, "1:0", 110))[1].contains("another system"));
        assert_eq!(said(&global(b, "1:0", 110)).len(), 1, "said once");
        std::fs::write(dir.join(SYSTEM_FILE), "x").unwrap();
        assert_eq!(
            said(&global(b, "1:0", 110)).len(),
            1,
            "unreadable: the first"
        );
        std::fs::remove_dir_all(&dir).unwrap();
    }
}

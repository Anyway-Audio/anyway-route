// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

//! What firewalld lets in, read at start (Linux): a zone that drops IGMP, PTP or the engine's
//! ports is said, with the lines that open them. Dropped IGMP is the quiet one: the computer
//! never answers the network's "who still wants this group?" queries, so a switch with IGMP
//! snooping stops sending it each multicast group about 70 s after it was joined (a stream,
//! and the SAP announcements, by which new streams are found); the engine's join again every
//! 30 s while a stream is missing brings it back for another 70 s. Dropped PTP (319-320/udp)
//! keeps the other clocks from being heard, so the engine may take the clock itself.

use std::process::Command;

/// What the engine needs let in: `(what firewall-cmd queries, what it is, to open it)`.
pub fn needed(tcp: &[u16]) -> Vec<(String, String, String)> {
    let mut list = vec![
        (
            "--query-protocol=igmp".to_string(),
            "IGMP".to_string(),
            "--add-protocol=igmp".to_string(),
        ),
        (
            "--query-port=319/udp".to_string(),
            "PTP 319/udp".to_string(),
            "--add-port=319-320/udp".to_string(),
        ),
        (
            "--query-port=320/udp".to_string(),
            "PTP 320/udp".to_string(),
            "--add-port=319-320/udp".to_string(),
        ),
    ];
    for (port, what) in [(5004, "audio"), (9875, "SAP"), (5353, "multicast DNS")] {
        list.push((
            format!("--query-port={port}/udp"),
            format!("{what} {port}/udp"),
            format!("--add-port={port}/udp"),
        ));
    }
    for port in tcp {
        list.push((
            format!("--query-port={port}/tcp"),
            format!("{port}/tcp"),
            format!("--add-port={port}/tcp"),
        ));
    }
    list
}

/// The line for a zone that lets in none of `missing` (each `(what, to open it)`), or None
/// when nothing is missing.
pub fn line(zone: &str, missing: &[(String, String)]) -> Option<String> {
    if missing.is_empty() {
        return None;
    }
    let what: Vec<&str> = missing.iter().map(|(w, _)| w.as_str()).collect();
    let mut open: Vec<&str> = Vec::new();
    for (_, o) in missing {
        if !open.contains(&o.as_str()) {
            open.push(o);
        }
    }
    let open = open.join(" ");
    let mut why = Vec::new();
    if what.contains(&"IGMP") {
        why.push("a stream stops about 70 s after it is joined on a switch with IGMP snooping, and new streams are not found");
    }
    if what.iter().any(|w| w.starts_with("PTP")) {
        why.push("other PTP clocks are not heard");
    }
    let why = if why.is_empty() {
        String::new()
    } else {
        format!(" ({})", why.join("; "))
    };
    Some(format!(
        "firewall: firewalld's zone {zone} does not let in {}{why}; open them with: sudo firewall-cmd --zone={zone} {open} && sudo firewall-cmd --permanent --zone={zone} {open}",
        what.join(", ")
    ))
}

/// Reads firewalld (when it runs) for the zone of `interface`, else the default zone, and
/// returns the line to say, if any. Runs `firewall-cmd`, which needs no root to query: about
/// 0.2 s a call, so call it off the engine's thread.
pub fn check(interface: Option<&str>, tcp: &[u16]) -> Option<String> {
    let run = |args: &[&str]| -> Option<(bool, String)> {
        let out = Command::new("firewall-cmd").args(args).output().ok()?;
        Some((
            out.status.success(),
            String::from_utf8_lossy(&out.stdout).trim().to_string(),
        ))
    };
    if !run(&["--state"])?.0 {
        return None;
    }
    let zone = interface
        .and_then(|i| run(&[&format!("--get-zone-of-interface={i}")]))
        .filter(|(ok, z)| *ok && !z.is_empty())
        .or_else(|| run(&["--get-default-zone"]).filter(|(ok, _)| *ok))?
        .1;
    let zone_arg = format!("--zone={zone}");
    let missing: Vec<(String, String)> = needed(tcp)
        .into_iter()
        // Only a clear "no" (status 1): an error says nothing of the zone.
        .filter(|(query, _, _)| {
            Command::new("firewall-cmd")
                .args([zone_arg.as_str(), query.as_str()])
                .output()
                .is_ok_and(|o| o.status.code() == Some(1))
        })
        .map(|(_, what, open)| (what, open))
        .collect();
    line(&zone, &missing)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_zone_that_drops_igmp_and_ptp_is_said_with_the_lines_that_open_them() {
        let needed = needed(&[8080]);
        let missing: Vec<(String, String)> = needed
            .iter()
            .filter(|(q, _, _)| q.contains("igmp") || q.contains("319") || q.contains("320"))
            .map(|(_, w, o)| (w.clone(), o.clone()))
            .collect();
        assert_eq!(
            line("Desk", &missing).unwrap(),
            "firewall: firewalld's zone Desk does not let in IGMP, PTP 319/udp, PTP 320/udp (a stream stops about 70 s after it is joined on a switch with IGMP snooping, and new streams are not found; other PTP clocks are not heard); open them with: sudo firewall-cmd --zone=Desk --add-protocol=igmp --add-port=319-320/udp && sudo firewall-cmd --permanent --zone=Desk --add-protocol=igmp --add-port=319-320/udp"
        );
        assert_eq!(line("Desk", &[]), None);
        assert_eq!(
            line("Desk", &[("8080/tcp".into(), "--add-port=8080/tcp".into())]).unwrap(),
            "firewall: firewalld's zone Desk does not let in 8080/tcp; open them with: sudo firewall-cmd --zone=Desk --add-port=8080/tcp && sudo firewall-cmd --permanent --zone=Desk --add-port=8080/tcp"
        );
    }

    #[test]
    fn the_engines_own_tcp_ports_are_queried() {
        let queries: Vec<String> = needed(&[65000, 65001]).into_iter().map(|n| n.0).collect();
        assert!(queries.contains(&"--query-protocol=igmp".to_string()));
        assert!(queries.contains(&"--query-port=65001/tcp".to_string()));
        assert!(queries.contains(&"--query-port=9875/udp".to_string()));
    }
}

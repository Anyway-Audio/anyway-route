// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

//! What the firewall lets in, read at start (Linux): a firewalld zone that drops IGMP, PTP or
//! the engine's ports is said, with the lines that open them; an active ufw, or a bare nftables
//! ruleset, is read for IGMP alone, as far as an ordinary user may read it. Dropped IGMP is the quiet one: the computer
//! never answers the network's "who still wants this group?" queries, so a switch with IGMP
//! snooping stops sending it each multicast group about 70 s after it was joined (a stream,
//! and the SAP announcements, by which new streams are found); the engine's join again every
//! 30 s while a stream is missing brings it back for another 70 s. Dropped PTP (319-320/udp)
//! keeps the other clocks from being heard, so the engine may take the clock itself.

use std::process::Command;

/// What the engine needs let in: `(what firewall-cmd queries, what it is, to open it)`. A need
/// with a firewalld service of its own (`ptp`, `mdns`) is let in by that service too
/// ([`service_of`]).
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
    let mut tcp = tcp.to_vec();
    tcp.sort_unstable();
    tcp.dedup();
    for port in tcp {
        list.push((
            format!("--query-port={port}/tcp"),
            format!("{port}/tcp"),
            format!("--add-port={port}/tcp"),
        ));
    }
    list
}

/// The firewalld service that lets a need in as well as its port: `ptp` (319-320/udp) and
/// `mdns` (5353/udp), as firewalld ships them.
pub fn service_of(query: &str) -> Option<&'static str> {
    match query {
        "--query-port=319/udp" | "--query-port=320/udp" => Some("ptp"),
        "--query-port=5353/udp" => Some("mdns"),
        _ => None,
    }
}

/// The commands that open `open` (`--add-port=..`, `--add-protocol=..`, `--add-service=..`) in
/// `zone`, joined with `&&`: now, then permanently. firewall-cmd takes only one kind of
/// `--add-*` option in a call (they are one mutually exclusive group in its parser: "argument
/// --add-port: not allowed with argument --add-protocol"), so each kind is a call of its own;
/// the same kind may repeat in one call.
pub fn open_commands(zone: &str, open: &[&str]) -> String {
    let mut calls: Vec<(&str, Vec<&str>)> = Vec::new();
    for o in open {
        let kind = o.split('=').next().unwrap_or(o);
        match calls.iter_mut().find(|(k, _)| *k == kind) {
            Some((_, args)) => args.push(o),
            None => calls.push((kind, vec![o])),
        }
    }
    let mut cmds = Vec::new();
    for permanent in [false, true] {
        for (_, args) in &calls {
            let perm = if permanent { " --permanent" } else { "" };
            cmds.push(format!(
                "sudo firewall-cmd{perm} --zone={zone} {}",
                args.join(" ")
            ));
        }
    }
    cmds.join(" && ")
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
    let mut why = Vec::new();
    if what.contains(&"IGMP") {
        why.push(IGMP_WHY);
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
        "firewall: firewalld's zone {zone} does not let in {}{why}; open them with: {}",
        what.join(", "),
        open_commands(zone, &open)
    ))
}

/// The ufw rule that lets IGMP in. `ufw allow <port>` rules open ports only: IGMP is a protocol
/// of its own, and ufw's input policy drops it.
pub const UFW_IGMP: &str = "sudo ufw allow in proto igmp from any to 224.0.0.0/4";

/// What dropped IGMP does, as every line here says it.
const IGMP_WHY: &str = "a stream stops about 70 s after it is joined on a switch with IGMP snooping, and new streams are not found";

/// Whether ufw is switched on, from its `/etc/ufw/ufw.conf` (`ENABLED=yes`), which any user
/// may read; `ufw status` needs root.
pub fn ufw_enabled(conf: &str) -> bool {
    conf.lines().any(|l| {
        l.trim()
            .strip_prefix("ENABLED=")
            .is_some_and(|v| v.trim().trim_matches('"').eq_ignore_ascii_case("yes"))
    })
}

/// Whether any of ufw's rule files (`user.rules`, `before.rules`: iptables-restore text) holds
/// a rule that accepts IGMP on an input chain.
pub fn ufw_lets_igmp_in(rules: &[&str]) -> bool {
    rules.iter().flat_map(|r| r.lines()).any(|l| {
        let l = l.trim();
        let words: Vec<&str> = l.split_whitespace().collect();
        let chain_in = words
            .windows(2)
            .any(|w| w[0] == "-A" && w[1].to_ascii_lowercase().contains("input"));
        let igmp = words
            .windows(2)
            .any(|w| w[0] == "-p" && (w[1].eq_ignore_ascii_case("igmp") || w[1] == "2"));
        let accept = words.windows(2).any(|w| w[0] == "-j" && w[1] == "ACCEPT");
        !l.starts_with('#') && chain_in && igmp && accept
    })
}

/// The line for an active ufw: None when its rules let IGMP in, the rule to add when they do
/// not, and, when the rules cannot be read (`lets` None: they are root's, and the engine is
/// not), that it is not known, with the rule.
pub fn ufw_line(lets: Option<bool>) -> Option<String> {
    match lets {
        Some(true) => None,
        Some(false) => Some(format!(
            "firewall: ufw is active and does not let in IGMP ({IGMP_WHY}); open it with: {UFW_IGMP}"
        )),
        None => Some(format!(
            "firewall: ufw is active and its rules cannot be read from here, so whether it lets in IGMP is not known; if it does not, {IGMP_WHY}. The rule that opens it (once is enough): {UFW_IGMP}"
        )),
    }
}

/// A line to say of the firewall, and whether what it says was read (`certain`) or could
/// not be (the firewall's rules are root's): a line that is not certain cannot be put right
/// by anything the reader does, so it is said once ([`first_time`]), not at every start.
#[derive(Debug, PartialEq, Eq)]
pub struct Said {
    pub text: String,
    pub certain: bool,
}

/// [`ufw_line`] as [`Said`]: not certain when the rules could not be read.
pub fn ufw_said(lets: Option<bool>) -> Option<Said> {
    ufw_line(lets).map(|text| Said {
        text,
        certain: lets.is_some(),
    })
}

/// The file in the store's folder that keeps the last line said once.
const NOTED_FILE: &str = "firewall-noted";

/// Whether `line` is to be said: true the first time for the store whose folder is `dir`,
/// and again only after another line was said; the line is kept in `firewall-noted` there.
/// True with no folder to keep it in (None: an engine that writes nothing beside its patch
/// file) or when it cannot be kept: better said twice than never.
pub fn first_time(dir: Option<&std::path::Path>, line: &str) -> bool {
    let Some(dir) = dir else {
        return true;
    };
    let file = dir.join(NOTED_FILE);
    if std::fs::read_to_string(&file).is_ok_and(|kept| kept.trim_end() == line) {
        return false;
    }
    let _ = std::fs::write(&file, format!("{line}\n"));
    true
}

/// Whether an nftables ruleset (`nft list ruleset`) has a chain on the input hook that drops
/// by default while no rule anywhere accepts IGMP. Rules that accept it some other way (a
/// whole interface, a whole address range) are not followed: the line says "may".
pub fn nft_drops_igmp(ruleset: &str) -> bool {
    let drops = ruleset
        .lines()
        .any(|l| l.contains("hook input") && l.contains("policy drop"));
    let accepts = ruleset.lines().any(|l| {
        let words: Vec<&str> = l
            .split(|c: char| c.is_whitespace() || matches!(c, ',' | '{' | '}' | ';'))
            .filter(|w| !w.is_empty())
            .collect();
        let igmp = words.contains(&"igmp")
            || words
                .windows(2)
                .any(|w| matches!(w[0], "protocol" | "l4proto") && w[1] == "2");
        igmp && words.contains(&"accept")
    });
    drops && !accepts
}

/// The line for an nftables ruleset that [`nft_drops_igmp`].
pub fn nft_line() -> String {
    format!(
        "firewall: nftables has an input chain that drops by default and no rule that accepts IGMP, so IGMP may be dropped ({IGMP_WHY}); a rule that lets it in, in that chain: ip protocol igmp accept"
    )
}

/// Reads the firewall that runs for what it drops of what the engine needs, and returns the
/// line to say, if any: firewalld ([`firewalld`]: every need, by zone), else ufw (IGMP only:
/// its rule files are root's, so most often it can only be said that it is not known), else a
/// bare nftables ruleset (IGMP only, and only where `nft` may list it: as root). A firewall it
/// cannot read is not guessed at. A line that is not certain (ufw's rules, unread) is for
/// [`first_time`]: said once for a store. Call it off the engine's thread.
pub fn check(interface: Option<&str>, tcp: &[u16]) -> Option<Said> {
    let certain = |text| Said {
        text,
        certain: true,
    };
    let firewalld_runs = Command::new("firewall-cmd")
        .arg("--state")
        .output()
        .is_ok_and(|o| o.status.success());
    if firewalld_runs {
        return firewalld(interface, tcp).map(certain);
    }
    if std::fs::read_to_string("/etc/ufw/ufw.conf").is_ok_and(|c| ufw_enabled(&c)) {
        let files: Vec<String> = ["/etc/ufw/user.rules", "/etc/ufw/before.rules"]
            .iter()
            .filter_map(|f| std::fs::read_to_string(f).ok())
            .collect();
        // Both must be read to say no; either is enough to say yes.
        let refs: Vec<&str> = files.iter().map(String::as_str).collect();
        let lets = match (ufw_lets_igmp_in(&refs), files.len()) {
            (true, _) => Some(true),
            (false, 2) => Some(false),
            (false, _) => None,
        };
        return ufw_said(lets);
    }
    let nft = Command::new("nft")
        .args(["list", "ruleset"])
        .output()
        .ok()?;
    (nft.status.success() && nft_drops_igmp(&String::from_utf8_lossy(&nft.stdout)))
        .then(|| certain(nft_line()))
}

/// Reads firewalld (which runs) for the zone of `interface`, else the default zone, and
/// returns the line to say, if any. Runs `firewall-cmd`, which needs no root to query: about
/// 0.2 s a call.
fn firewalld(interface: Option<&str>, tcp: &[u16]) -> Option<String> {
    let run = |args: &[&str]| -> Option<(bool, String)> {
        let out = Command::new("firewall-cmd").args(args).output().ok()?;
        Some((
            out.status.success(),
            String::from_utf8_lossy(&out.stdout).trim().to_string(),
        ))
    };
    let zone = interface
        .and_then(|i| run(&[&format!("--get-zone-of-interface={i}")]))
        .filter(|(ok, z)| *ok && !z.is_empty())
        .or_else(|| run(&["--get-default-zone"]).filter(|(ok, _)| *ok))?
        .1;
    let zone_arg = format!("--zone={zone}");
    // A zone whose target accepts everything (`trusted`) lets everything in; its queries say
    // no all the same. The target is read from the permanent configuration only.
    if run(&["--permanent", &zone_arg, "--get-target"])
        .is_some_and(|(ok, target)| ok && target == "ACCEPT")
    {
        return None;
    }
    // Only a clear "no" (status 1): an error says nothing of the zone.
    let no = |query: &str| {
        Command::new("firewall-cmd")
            .args([zone_arg.as_str(), query])
            .output()
            .is_ok_and(|o| o.status.code() == Some(1))
    };
    let missing: Vec<(String, String)> = needed(tcp)
        .into_iter()
        .filter(|(query, _, _)| {
            no(query) && service_of(query).is_none_or(|s| no(&format!("--query-service={s}")))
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
            "firewall: firewalld's zone Desk does not let in IGMP, PTP 319/udp, PTP 320/udp (a stream stops about 70 s after it is joined on a switch with IGMP snooping, and new streams are not found; other PTP clocks are not heard); open them with: sudo firewall-cmd --zone=Desk --add-protocol=igmp && sudo firewall-cmd --zone=Desk --add-port=319-320/udp && sudo firewall-cmd --permanent --zone=Desk --add-protocol=igmp && sudo firewall-cmd --permanent --zone=Desk --add-port=319-320/udp"
        );
        assert_eq!(line("Desk", &[]), None);
        assert_eq!(
            line("Desk", &[("8080/tcp".into(), "--add-port=8080/tcp".into())]).unwrap(),
            "firewall: firewalld's zone Desk does not let in 8080/tcp; open them with: sudo firewall-cmd --zone=Desk --add-port=8080/tcp && sudo firewall-cmd --permanent --zone=Desk --add-port=8080/tcp"
        );
    }

    #[test]
    fn one_kind_of_add_option_per_firewall_cmd_call() {
        let open = [
            "--add-port=319-320/udp",
            "--add-protocol=igmp",
            "--add-service=mdns",
            "--add-port=8080/tcp",
        ];
        let cmds = open_commands("public", &open);
        assert_eq!(
            cmds,
            "sudo firewall-cmd --zone=public --add-port=319-320/udp --add-port=8080/tcp && sudo firewall-cmd --zone=public --add-protocol=igmp && sudo firewall-cmd --zone=public --add-service=mdns && sudo firewall-cmd --permanent --zone=public --add-port=319-320/udp --add-port=8080/tcp && sudo firewall-cmd --permanent --zone=public --add-protocol=igmp && sudo firewall-cmd --permanent --zone=public --add-service=mdns"
        );
        // No call mixes kinds, whatever the zone and needs.
        for (zone, kinds) in [("Desk", &open[..]), ("x", &open[..2])] {
            for call in open_commands(zone, kinds).split(" && ") {
                let n = ["--add-port", "--add-protocol", "--add-service"]
                    .iter()
                    .filter(|k| call.contains(*k))
                    .count();
                assert_eq!(n, 1, "{call}");
                assert!(call.contains(&format!("--zone={zone} ")));
            }
        }
    }

    #[test]
    fn the_engines_own_tcp_ports_are_queried() {
        let queries: Vec<String> = needed(&[65000, 65001]).into_iter().map(|n| n.0).collect();
        assert!(queries.contains(&"--query-protocol=igmp".to_string()));
        assert!(queries.contains(&"--query-port=65001/tcp".to_string()));
        assert!(queries.contains(&"--query-port=9875/udp".to_string()));
        // A port given twice (the page's and the WebSocket's, say) is queried once.
        let twice: Vec<String> = needed(&[8080, 8080]).into_iter().map(|n| n.0).collect();
        assert_eq!(twice.iter().filter(|q| q.contains("8080")).count(), 1);
        assert_eq!(service_of("--query-port=319/udp"), Some("ptp"));
        assert_eq!(service_of("--query-port=5353/udp"), Some("mdns"));
        assert_eq!(service_of("--query-protocol=igmp"), None);
    }
    // System review 2026-12-22, finding 3: ufw drops IGMP unless a rule lets it in, and the
    // check read firewalld only.
    #[test]
    fn ufw_is_active_when_its_file_says_enabled() {
        assert!(ufw_enabled("# comment\nENABLED=yes\nLOGLEVEL=low\n"));
        assert!(ufw_enabled("ENABLED=\"yes\"\n"));
        assert!(!ufw_enabled("ENABLED=no\n"));
        assert!(!ufw_enabled("#ENABLED=yes\n"));
        assert!(!ufw_enabled(""));
    }

    #[test]
    fn ufw_lets_igmp_in_only_by_a_rule_that_accepts_it_on_input() {
        // As `ufw allow in proto igmp from any to 224.0.0.0/4` writes it.
        let allowed = "### tuple ### allow igmp any 224.0.0.0/4 any 0.0.0.0/0 in\n-A ufw-user-input -p igmp -d 224.0.0.0/4 -j ACCEPT\n";
        assert!(ufw_lets_igmp_in(&[allowed]));
        // By hand in before.rules, by number.
        assert!(ufw_lets_igmp_in(&[
            "",
            "-A ufw-before-input -p 2 -j ACCEPT\n"
        ]));
        // The ports alone, a commented rule, a rule that drops it, a rule on output: not let in.
        let ports = "-A ufw-user-input -p udp --dport 5004 -j ACCEPT\n-A ufw-user-input -p udp -m multiport --dports 319:320 -j ACCEPT\n";
        assert!(!ufw_lets_igmp_in(&[ports]));
        assert!(!ufw_lets_igmp_in(&[
            "# -A ufw-before-input -p igmp -j ACCEPT\n"
        ]));
        assert!(!ufw_lets_igmp_in(&["-A ufw-user-input -p igmp -j DROP\n"]));
        assert!(!ufw_lets_igmp_in(&[
            "-A ufw-user-output -p igmp -j ACCEPT\n"
        ]));
        assert!(!ufw_lets_igmp_in(&[]));
    }

    #[test]
    fn an_active_ufw_without_igmp_is_said_with_the_line_that_opens_it() {
        assert_eq!(ufw_line(Some(true)), None);
        let missing = ufw_line(Some(false)).unwrap();
        assert!(
            missing.starts_with("firewall: ufw is active and does not let in IGMP"),
            "{missing}"
        );
        assert!(missing.contains("about 70 s"), "{missing}");
        assert!(missing.ends_with(UFW_IGMP), "{missing}");
        assert_eq!(
            UFW_IGMP,
            "sudo ufw allow in proto igmp from any to 224.0.0.0/4"
        );
        // Its rules cannot be read (the engine is not root): said as not known, with the line.
        let unknown = ufw_line(None).unwrap();
        assert!(unknown.contains("cannot be read"), "{unknown}");
        assert!(unknown.contains(UFW_IGMP), "{unknown}");
    }

    #[test]
    fn nftables_is_said_only_when_an_input_chain_drops_by_default_and_nothing_accepts_igmp() {
        let drops = "table inet filter {\n\tchain input {\n\t\ttype filter hook input priority filter; policy drop;\n\t\tct state established,related accept\n\t\tudp dport 5004 accept\n\t}\n\tchain forward {\n\t\ttype filter hook forward priority filter; policy drop;\n\t}\n}\n";
        assert!(nft_drops_igmp(drops));
        for accept in [
            "\t\tip protocol igmp accept\n",
            "\t\tmeta l4proto igmp accept\n",
            "\t\tmeta l4proto { icmp, igmp } accept\n",
            "\t\tip protocol 2 accept\n",
        ] {
            let with = drops.replace("\t\tudp dport 5004 accept\n", accept);
            assert!(!nft_drops_igmp(&with), "{accept}");
        }
        // An input chain that accepts by default, no input chain, nothing at all: not said.
        assert!(!nft_drops_igmp(&drops.replace(
            "hook input priority filter; policy drop",
            "hook input priority filter; policy accept"
        )));
        assert!(!nft_drops_igmp("table inet filter {\n\tchain forward {\n\t\ttype filter hook forward priority filter; policy drop;\n\t}\n}\n"));
        assert!(!nft_drops_igmp(""));
        // A rule that drops IGMP is no accept.
        assert!(nft_drops_igmp(
            &drops.replace("udp dport 5004 accept", "ip protocol igmp drop")
        ));
        let line = nft_line();
        assert!(
            line.starts_with("firewall: nftables has an input chain that drops by default"),
            "{line}"
        );
        assert!(line.contains("ip protocol igmp accept"), "{line}");
    }

    /// ufw's rules are root's: from a user service they can never be read, so the line that
    /// says it is not known would be said at every start, for ever, and nothing the reader
    /// does could stop it. It is said once for a store, and again only when it changes.
    #[test]
    fn a_line_that_cannot_be_settled_is_said_once_for_a_store() {
        let dir = std::env::temp_dir().join(format!("anyway-route-fw-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let unknown = ufw_said(None).unwrap();
        assert!(!unknown.certain);
        assert!(first_time(Some(&dir), &unknown.text));
        assert!(!first_time(Some(&dir), &unknown.text), "said again");
        assert!(!first_time(Some(&dir), &unknown.text));
        // Another line (another version's words, another firewall) is said, once.
        assert!(first_time(Some(&dir), "firewall: something else"));
        assert!(!first_time(Some(&dir), "firewall: something else"));
        assert!(first_time(Some(&dir), &unknown.text));
        // With nowhere to keep it (--read-only, --pinned), or a folder that cannot be
        // written, it is said: better twice than never.
        assert!(first_time(None, &unknown.text));
        assert!(first_time(Some(&dir.join("not/there")), &unknown.text));
        // What is known is said at every start until it is put right.
        assert!(ufw_said(Some(false)).unwrap().certain);
        let _ = std::fs::remove_dir_all(&dir);
    }
}

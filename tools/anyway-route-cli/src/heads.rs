// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

//! The request heads the program reads from the network on its two small HTTP listeners, the
//! metrics endpoint's and the NMOS node's, and their Host rules: text from any peer, read
//! before anything is known of it. Only the standard library is used here, so that the fuzz
//! targets (`fuzz/fuzz_targets/metrics_head.rs`, `nmos_head.rs`) build this file as it is,
//! without the program around it; `metrics.rs` and `nmos.rs` name what is here as their own.

use std::net::{Ipv4Addr, Ipv6Addr};

/// The one path the metrics endpoint serves.
pub const METRICS_PATH: &str = "/metrics";

/// An IPv4 literal as browsers and the web listener read one: four decimal parts, no leading
/// zero.
pub fn strict_v4(text: &str) -> Option<Ipv4Addr> {
    let parts: Vec<&str> = text.split('.').collect();
    if parts.len() != 4 {
        return None;
    }
    let mut out = [0u8; 4];
    for (o, p) in out.iter_mut().zip(&parts) {
        if p.is_empty() || p.len() > 3 || (p.len() > 1 && p.starts_with('0')) {
            return None;
        }
        if !p.bytes().all(|b| b.is_ascii_digit()) {
            return None;
        }
        *o = p.parse().ok()?;
    }
    Some(Ipv4Addr::from(out))
}

/// The Host rule: a private, link-local or loopback address, a `.local` name or `localhost`,
/// with or without a port.
pub fn metrics_host_allowed(host: &str) -> bool {
    let host = host.trim().to_ascii_lowercase();
    let (name, port) = if let Some(rest) = host.strip_prefix('[') {
        match rest.split_once(']') {
            Some((inner, after)) => (format!("[{inner}]"), after.strip_prefix(':')),
            None => return false,
        }
    } else {
        match host.rsplit_once(':') {
            Some((n, p)) => (n.to_string(), Some(p)),
            None => (host.clone(), None),
        }
    };
    if let Some(p) = port {
        let ok = !p.is_empty()
            && !p.starts_with('0')
            && p.bytes().all(|b| b.is_ascii_digit())
            && p.parse::<u16>().is_ok_and(|n| n > 0);
        if !ok {
            return false;
        }
    }
    if let Some(inner) = name.strip_prefix('[').and_then(|n| n.strip_suffix(']')) {
        if inner.contains('%') || inner.contains('.') {
            return false;
        }
        return match inner.parse::<Ipv6Addr>() {
            Ok(v6) => {
                let s = v6.segments()[0];
                v6.is_loopback() || s & 0xfe00 == 0xfc00 || s & 0xffc0 == 0xfe80
            }
            Err(_) => false,
        };
    }
    if let Some(v4) = strict_v4(&name) {
        return v4.is_private() || v4.is_link_local() || v4.is_loopback();
    }
    if name == "localhost" {
        return true;
    }
    let Some(label) = name.strip_suffix(".local") else {
        return false;
    };
    let labels: Vec<&str> = label.split('.').collect();
    !label.is_empty()
        && labels
            .iter()
            .all(|l| !l.is_empty() && l.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-'))
}

/// A request line with no control character in it: a bare CR or LF, a tab, a NUL would be
/// carried in the method or the target into whatever writes them out.
fn request_line_ok(line: &str) -> bool {
    !line.chars().any(char::is_control)
}

/// A header line with no control byte in it but a tab (a header's own white space): no NUL,
/// no ESC, no bare CR or LF.
fn header_line_ok(line: &str) -> bool {
    !line.chars().any(|c| c.is_control() && c != '\t')
}

/// What a request asks, read from its head.
#[derive(Debug, PartialEq, Eq)]
pub enum Asked {
    /// GET (false) or HEAD (true) of /metrics.
    Metrics { head: bool },
    /// An answer to refuse it with: status and reason.
    Refused(u16, &'static str),
}

/// Reads a request head (without its final blank line).
pub fn read_request(head: &str) -> Asked {
    let mut lines = head.split("\r\n");
    let Some(first) = lines.next().filter(|l| request_line_ok(l)) else {
        return Asked::Refused(400, "Bad Request");
    };
    let parts: Vec<&str> = first.split(' ').collect();
    let [method, target, version] = parts[..] else {
        return Asked::Refused(400, "Bad Request");
    };
    if version != "HTTP/1.1" && version != "HTTP/1.0" {
        return Asked::Refused(400, "Bad Request");
    }
    let mut hosts = Vec::new();
    let mut origin = false;
    for line in lines {
        if !header_line_ok(line) {
            return Asked::Refused(400, "Bad Request");
        }
        let Some((name, value)) = line.split_once(':') else {
            return Asked::Refused(400, "Bad Request");
        };
        match name.to_ascii_lowercase().as_str() {
            "host" => hosts.push(value.trim()),
            "origin" => origin = true,
            _ => {}
        }
    }
    let [host] = hosts[..] else {
        return Asked::Refused(400, "Bad Request");
    };
    if !metrics_host_allowed(host) || origin {
        return Asked::Refused(403, "Forbidden");
    }
    let head = match method {
        "GET" => false,
        "HEAD" => true,
        _ => return Asked::Refused(405, "Method Not Allowed"),
    };
    let path = target.split('?').next().unwrap_or("");
    if path != METRICS_PATH {
        return Asked::Refused(404, "Not Found");
    }
    Asked::Metrics { head }
}

/// A request head as read, before the body.
#[derive(Debug, PartialEq, Eq)]
pub struct Head {
    pub method: String,
    pub target: String,
    /// `Host`, let in by the Host rule.
    pub host: String,
    pub origin: Option<String>,
    pub content_type: Option<String>,
    /// `Sec-WebSocket-Key`, when the request asks to upgrade to WebSocket version 13.
    pub websocket_key: Option<String>,
    pub request_headers: Option<String>,
    pub content_length: usize,
}

/// Reads an NMOS request head (without its final blank line) under the Host rule (`hosts`)
/// and the Origin rule (`origin_allowed`), with a body of at most `max_body` bytes: the
/// request, or the status to refuse it with. A head with no Host, or with two, is refused
/// (400): none of two is picked. The Host and the Content-Type are kept as received, for the
/// NMOS API's own checks.
pub fn read_nmos_head(
    head: &str,
    hosts: Hosts,
    max_body: usize,
    origin_allowed: &dyn Fn(&str) -> bool,
) -> Result<Head, u16> {
    let mut lines = head.split("\r\n");
    let first = lines.next().filter(|l| request_line_ok(l)).ok_or(400u16)?;
    let parts: Vec<&str> = first.split(' ').collect();
    let [method, target, version] = parts[..] else {
        return Err(400);
    };
    if version != "HTTP/1.1" && version != "HTTP/1.0" {
        return Err(400);
    }
    if !target.starts_with('/') {
        return Err(400);
    }
    let (mut host, mut origin, mut acrh, mut length) = (Vec::new(), None, None, None);
    let (mut content_type, mut key) = (None, None);
    let (mut upgrade, mut connection, mut version_13) = (false, false, false);
    let has = |value: &str, token: &str| {
        value
            .split(',')
            .any(|t| t.trim().eq_ignore_ascii_case(token))
    };
    for line in lines {
        // A bare CR or LF, or another control byte, inside a line is refused, not taken
        // into a value.
        if !header_line_ok(line) {
            return Err(400);
        }
        let (name, value) = line.split_once(':').ok_or(400u16)?;
        if name.is_empty() || !name.bytes().all(is_token) {
            return Err(400);
        }
        let value = value.trim_matches([' ', '\t']);
        match name.to_ascii_lowercase().as_str() {
            "host" => host.push(value),
            // Written back in the answer: no control byte at all, a tab included.
            "origin" | "access-control-request-headers" if value.chars().any(char::is_control) => {
                return Err(400);
            }
            "origin" => {
                if origin.replace(value.to_string()).is_some() {
                    return Err(400);
                }
            }
            "content-type" => {
                if content_type.replace(value.to_string()).is_some() {
                    return Err(400);
                }
            }
            "upgrade" => upgrade |= has(value, "websocket"),
            "connection" => connection |= has(value, "upgrade"),
            "sec-websocket-version" => version_13 = value == "13",
            "sec-websocket-key" => {
                if key.replace(value.to_string()).is_some() {
                    return Err(400);
                }
            }
            "access-control-request-headers" => acrh = Some(value.to_string()),
            "content-length" => {
                if value.is_empty() || !value.bytes().all(|b| b.is_ascii_digit()) {
                    return Err(400);
                }
                let n: usize = value.parse().map_err(|_| 413u16)?;
                if length.replace(n).is_some_and(|m| m != n) {
                    return Err(400);
                }
            }
            "transfer-encoding" => return Err(411),
            _ => {}
        }
    }
    let [host] = host[..] else {
        return Err(400);
    };
    if !nmos_host_allowed(host, hosts) {
        return Err(403);
    }
    if origin.as_deref().is_some_and(|o| !origin_allowed(o)) {
        return Err(403);
    }
    let content_length = length.unwrap_or(0);
    if content_length > max_body {
        return Err(413);
    }
    Ok(Head {
        method: method.into(),
        target: target.into(),
        host: host.into(),
        origin,
        content_type,
        websocket_key: key.filter(|k| upgrade && connection && version_13 && !k.is_empty()),
        request_headers: acrh,
        content_length,
    })
}

/// A header name's characters (RFC 9110 `tchar`).
fn is_token(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b"!#$%&'*+-.^_`|~".contains(&b)
}

/// The names an NMOS listener answers to on one connection.
#[derive(Clone, Copy, Debug, Default)]
pub struct Hosts<'a> {
    /// Names listed by the user, served as written (ASCII case ignored).
    pub names: &'a [String],
    /// This computer's own `.local` names, each without the `.local`, in lower case
    /// ([`own_local_names`]).
    pub own_local: &'a [String],
    /// Whether the connection came in on an address open to the network (not loopback):
    /// only there is a `.local` name served.
    pub network: bool,
}

/// This computer's `.local` names, without the `.local`, from what the system calls it
/// (`raw`: its host name; the first label counts): the system's own name for it and the
/// name anyway-dns answers for it (`<name>-mdns`). Empty when the name cannot be a `.local`
/// name as written (letters, digits and inner hyphens, at most 63 bytes).
pub fn own_local_names(raw: &str) -> Vec<String> {
    let label = raw
        .trim()
        .split('.')
        .next()
        .unwrap_or("")
        .to_ascii_lowercase();
    let ok = !label.is_empty()
        && label.len() <= 63
        && label
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-')
        && !label.starts_with('-')
        && !label.ends_with('-');
    if !ok {
        return Vec::new();
    }
    vec![format!("{label}-mdns"), label]
}

/// Whether `label` is `own`, or `own` as a responder renames it after a name conflict
/// (RFC 6762 section 9: `own-2`, `own-3`, ...).
fn is_own_local(label: &str, own: &str) -> bool {
    match label.strip_prefix(own) {
        Some("") => true,
        Some(rest) => rest.strip_prefix('-').is_some_and(|n| {
            !n.is_empty()
                && n.len() <= 4
                && !n.starts_with('0')
                && n.bytes().all(|b| b.is_ascii_digit())
                && n != "1"
        }),
        None => false,
    }
}

/// The Host rule against DNS rebinding: an IP literal (a rebinding attack needs a name),
/// `localhost`, one of `hosts.names`, or, on a connection open to the network, one of this
/// computer's own `.local` names; with or without a port. Another computer's `.local` name is
/// refused: any host of the network can answer for a `.local` name of its choosing.
pub fn nmos_host_allowed(host: &str, hosts: Hosts) -> bool {
    let host = host.trim().to_ascii_lowercase();
    if let Some(rest) = host.strip_prefix('[') {
        let Some((inner, after)) = rest.split_once(']') else {
            return false;
        };
        return port_ok(after) && inner.parse::<std::net::Ipv6Addr>().is_ok();
    }
    let (name, after) = match host.rfind(':') {
        Some(i) => (&host[..i], &host[i..]),
        None => (host.as_str(), ""),
    };
    if !port_ok(after) {
        return false;
    }
    if strict_v4(name).is_some() || name == "localhost" {
        return true;
    }
    let label_ok =
        |l: &str| !l.is_empty() && l.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-');
    let name = name.strip_suffix('.').unwrap_or(name);
    if hosts.names.iter().any(|n| n.eq_ignore_ascii_case(name)) {
        return true;
    }
    match name.strip_suffix(".local") {
        Some(label) => {
            hosts.network
                && label_ok(label)
                && hosts.own_local.iter().any(|o| is_own_local(label, o))
        }
        None => false,
    }
}

/// The name in a Host the rule let in, without its port, when it is a name: what the NMOS
/// API's own Host check is told to serve. None for an IP literal and for `localhost`, which
/// that check serves by itself.
pub fn host_name_of(host: &str) -> Vec<String> {
    let host = host.trim();
    if host.starts_with('[') {
        return Vec::new();
    }
    let name = host.rfind(':').map_or(host, |i| &host[..i]);
    let name = name.strip_suffix('.').unwrap_or(name);
    if strict_v4(name).is_some() || name.eq_ignore_ascii_case("localhost") {
        return Vec::new();
    }
    vec![name.to_string()]
}

/// `""` or `":<port>"` with a port of 1 to 65535 and no leading zero.
fn port_ok(after: &str) -> bool {
    match after.strip_prefix(':') {
        None => after.is_empty(),
        Some(p) => {
            !p.is_empty()
                && !p.starts_with('0')
                && p.bytes().all(|b| b.is_ascii_digit())
                && p.parse::<u16>().is_ok_and(|n| n > 0)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Found by the fuzz target `nmos_head`: a header line with a bare CR or LF was refused,
    /// the request line was not, so a target could carry a line break into whatever writes
    /// it out (a history line, a log).
    #[test]
    fn a_request_line_with_a_bare_cr_or_lf_or_a_control_character_is_refused() {
        for line in [
            "GET /x\ny HTTP/1.1",
            "GET /x\ry HTTP/1.1",
            "GET\n /x HTTP/1.1",
            "GET /x\u{0}y HTTP/1.1",
            "GET /x\ty HTTP/1.1",
            "GET /x\u{7f} HTTP/1.1",
        ] {
            let head = format!("{line}\r\nHost: localhost");
            assert_eq!(
                read_nmos_head(&head, Hosts::default(), 1024, &|_| true),
                Err(400),
                "{line:?}"
            );
            let head = head.replace("/x", "/metrics");
            assert_eq!(
                read_request(&head),
                Asked::Refused(400, "Bad Request"),
                "{line:?}"
            );
        }
        let ok = "GET /x HTTP/1.1\r\nHost: localhost";
        assert!(read_nmos_head(ok, Hosts::default(), 1024, &|_| true).is_ok());
        assert_eq!(
            read_request("GET /metrics HTTP/1.1\r\nHost: localhost"),
            Asked::Metrics { head: false }
        );
    }

    /// A header line is refused for a control byte as the request line is: NUL, ESC, a bare
    /// CR or LF (a tab between a name and its value is a header's own). Origin and
    /// Access-Control-Request-Headers are written back in the answer, so their values take
    /// no control byte at all.
    #[test]
    fn a_header_line_with_a_control_byte_is_refused_by_both_readers() {
        for bad in [
            "X-A: b\u{0}c",
            "X-A: b\u{1b}[31m",
            "X-A: b\rc",
            "X-A: b\nc",
            "X-A: b\u{7f}",
            "Origin: http://example.com\u{0}",
            "Access-Control-Request-Headers: a\u{1b}b",
            "Origin: http://exa\tmple.com",
            "Access-Control-Request-Headers: a\tb",
        ] {
            let head = format!("GET /x HTTP/1.1\r\nHost: localhost\r\n{bad}");
            assert_eq!(
                read_nmos_head(&head, Hosts::default(), 1024, &|_| true),
                Err(400),
                "{bad:?}"
            );
        }
        for bad in ["X-A: b\u{0}c", "X-A: b\u{1b}[31m", "X-A: b\rc", "X-A: b\nc"] {
            let head = format!("GET /metrics HTTP/1.1\r\nHost: localhost\r\n{bad}");
            assert_eq!(
                read_request(&head),
                Asked::Refused(400, "Bad Request"),
                "{bad:?}"
            );
        }
        // A tab as a header's white space is taken, as before.
        let ok = "GET /x HTTP/1.1\r\nHost:\tlocalhost\r\nAccept: a,\tb";
        assert!(read_nmos_head(ok, Hosts::default(), 1024, &|_| true).is_ok());
        assert_eq!(
            read_request("GET /metrics HTTP/1.1\r\nHost:\tlocalhost\r\nAccept: a,\tb"),
            Asked::Metrics { head: false }
        );
    }
}

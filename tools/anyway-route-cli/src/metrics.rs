// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

//! The `/metrics` endpoint (`anyway-route run --metrics <port>`): the engine's metrics in the
//! Prometheus text format (`anyway_route_core::metrics`), read-only, on a port of the
//! `--interface` address.
//!
//! **Its own port.** The web listener (anyway-control-net 0.1.0-alpha.9) serves only a table of
//! files fixed at start, so `/metrics` cannot be one of its paths; it is served here, beside
//! it, under the same rules:
//!
//! - **Peers**: loopback, and peers on the subnet of the address the connection arrived at (an
//!   interface of this computer holds both), or link-local peers on a link-local address: the
//!   rule of anyway-control-net's `PeerFilter::LocalSubnets`, with its `IpPrefix::local_subnets`.
//!   Any other peer's connection is closed unanswered.
//! - **Host**: every request names in its `Host` a private (RFC 1918), link-local or loopback
//!   address, a `.local` name or `localhost` (the web listener's rule against DNS rebinding);
//!   another is 403.
//! - **No browser pages**: a request with an `Origin` is 403. A scraper sends none; a page's
//!   `fetch` from another site does.
//! - **Read-only**: `GET` and `HEAD` of `/metrics` only (a query is ignored); another method is
//!   405, another path 404. Nothing it is sent changes anything.
//! - **Bounded**: one request per connection (`Connection: close`), its head at most
//!   [`MAX_HEAD_BYTES`] within [`HEAD_TIMEOUT`], at most [`MAX_CONNECTIONS`] at once (a
//!   connection past them is closed unanswered), the answer written within [`WRITE_TIMEOUT`].

use std::io;
use std::net::{IpAddr, SocketAddr};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

use anyway_control_net::device::IpPrefix;
use anyway_route::core::core::{lock, Shared};
use anyway_route::core::metrics::{format as format_metrics, snapshot, Options, CONTENT_TYPE};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::Semaphore;

pub const MAX_HEAD_BYTES: usize = 4096;
pub const HEAD_TIMEOUT: Duration = Duration::from_secs(5);
pub const WRITE_TIMEOUT: Duration = Duration::from_secs(5);
pub const MAX_CONNECTIONS: usize = 4;
/// The path served.
pub use crate::heads::METRICS_PATH as PATH;

/// When the program started: the first call fixes it, so `main` calls it first thing.
pub fn started() -> (Instant, u64) {
    static START: OnceLock<(Instant, u64)> = OnceLock::new();
    *START.get_or_init(|| {
        let unix = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_secs());
        (Instant::now(), unix)
    })
}

/// The interfaces' prefixes, read again at most once a second.
pub(crate) struct Subnets {
    read: Option<Instant>,
    prefixes: Vec<IpPrefix>,
}

impl Subnets {
    pub(crate) fn new() -> Subnets {
        Subnets {
            read: None,
            prefixes: Vec::new(),
        }
    }

    pub(crate) fn get(&mut self) -> &[IpPrefix] {
        if self
            .read
            .is_none_or(|at| at.elapsed() >= Duration::from_secs(1))
        {
            // While they cannot be read, the last list read is used.
            if let Ok(p) = IpPrefix::local_subnets() {
                self.prefixes = p;
            }
            self.read = Some(Instant::now());
        }
        &self.prefixes
    }
}

fn link_local(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v4) => v4.is_link_local(),
        IpAddr::V6(v6) => v6.segments()[0] & 0xffc0 == 0xfe80,
    }
}

/// The peer rule: loopback, link-local to link-local, or a subnet holding both ends.
pub fn peer_allowed(peer: IpAddr, local: IpAddr, subnets: &[IpPrefix]) -> bool {
    let (peer, local) = (peer.to_canonical(), local.to_canonical());
    if peer.is_loopback() {
        return true;
    }
    if link_local(peer) && link_local(local) && peer.is_ipv4() == local.is_ipv4() {
        return true;
    }
    subnets
        .iter()
        .any(|p| p.contains(peer) && p.contains(local))
}

#[cfg(test)]
pub use crate::heads::metrics_host_allowed as host_allowed;
pub use crate::heads::{read_request, Asked};

fn answer(status: u16, reason: &str, content_type: &str, body: &[u8], head_only: bool) -> Vec<u8> {
    let mut out = format!(
        "HTTP/1.1 {status} {reason}\r\nContent-Type: {content_type}\r\nContent-Length: {}\r\n\
         Cache-Control: no-store\r\nX-Content-Type-Options: nosniff\r\nConnection: close\r\n",
        body.len()
    );
    if status == 405 {
        out.push_str("Allow: GET, HEAD\r\n");
    }
    out.push_str("\r\n");
    let mut out = out.into_bytes();
    if !head_only {
        out.extend_from_slice(body);
    }
    out
}

async fn read_head(stream: &mut TcpStream) -> Option<String> {
    let mut buf = Vec::with_capacity(512);
    let mut chunk = [0u8; 512];
    while !buf.windows(4).any(|w| w == b"\r\n\r\n") {
        if buf.len() > MAX_HEAD_BYTES {
            return None;
        }
        let n = stream.read(&mut chunk).await.ok()?;
        if n == 0 {
            return None;
        }
        buf.extend_from_slice(&chunk[..n]);
    }
    let end = buf.windows(4).position(|w| w == b"\r\n\r\n")?;
    if end > MAX_HEAD_BYTES {
        return None;
    }
    String::from_utf8(buf[..end].to_vec()).ok()
}

async fn serve_one(mut stream: TcpStream, core: Shared, options: Options) {
    let head = match tokio::time::timeout(HEAD_TIMEOUT, read_head(&mut stream)).await {
        Ok(Some(h)) => h,
        Ok(None) => {
            let bytes = answer(400, "Bad Request", "text/plain", b"", false);
            let _ = tokio::time::timeout(WRITE_TIMEOUT, stream.write_all(&bytes)).await;
            return;
        }
        Err(_) => return,
    };
    let bytes = match read_request(&head) {
        Asked::Metrics { head } => {
            // Read under the core's lock, written after it is let go.
            let mut snap = snapshot(&lock(&core), options);
            let (at, unix) = started();
            snap.uptime_seconds = at.elapsed().as_secs_f64();
            snap.start_time_seconds = unix;
            let body = format_metrics(&snap);
            answer(200, "OK", CONTENT_TYPE, body.as_bytes(), head)
        }
        Asked::Refused(status, reason) => answer(status, reason, "text/plain", b"", false),
    };
    let _ = tokio::time::timeout(WRITE_TIMEOUT, async {
        stream.write_all(&bytes).await?;
        stream.shutdown().await
    })
    .await;
}

/// Binds the endpoint's port.
pub async fn bind(addr: SocketAddr) -> io::Result<TcpListener> {
    TcpListener::bind(addr).await
}

/// Serves `/metrics` on `listener` until the task is dropped.
pub async fn serve(listener: TcpListener, core: Shared, options: Options) {
    let places = Arc::new(Semaphore::new(MAX_CONNECTIONS));
    let subnets = Arc::new(Mutex::new(Subnets {
        read: None,
        prefixes: Vec::new(),
    }));
    loop {
        let Ok((stream, peer)) = listener.accept().await else {
            // A failed accept (out of descriptors, say): try again shortly.
            tokio::time::sleep(Duration::from_millis(100)).await;
            continue;
        };
        let Ok(local) = stream.local_addr() else {
            continue;
        };
        let allowed = {
            let mut s = subnets.lock().unwrap_or_else(|p| p.into_inner());
            peer_allowed(peer.ip(), local.ip(), s.get())
        };
        if !allowed {
            continue;
        }
        let Ok(place) = places.clone().try_acquire_owned() else {
            continue;
        };
        let core = core.clone();
        tokio::spawn(async move {
            serve_one(stream, core, options).await;
            drop(place);
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::Ipv4Addr;

    // Invented addresses and names (no machine's): the rule needs local ones, since public and
    // documentation addresses are refused.
    #[test]
    fn the_host_rule_is_the_web_listeners() {
        for ok in [
            "10.0.0.1",
            "172.16.0.1",
            "192.168.0.1:9100",
            "169.254.2.30:9100",
            "127.0.0.1:9100",
            "localhost:9100",
            "Kitchen.local:9100",
            "a.b.local",
            "[::1]:9100",
            "[fe80::1]",
            "[fd00::1]:9100",
        ] {
            assert!(host_allowed(ok), "{ok}");
        }
        for refused in [
            "example.com",
            "203.0.113.5",
            "100.64.0.1",
            "192.168.0.010",
            "2130706433",
            "0x7f.0.0.1",
            "127.1",
            "kitchen.local.",
            ".local",
            "[2001:db8::1]",
            "[fe80::1%eth0]",
            "169.254.2.30:0",
            "169.254.2.30:080",
            "169.254.2.30:99999",
            "[::1",
        ] {
            assert!(!host_allowed(refused), "{refused}");
        }
    }

    #[test]
    fn only_get_and_head_of_metrics_from_a_named_local_host_and_no_page() {
        let r = |head: &str| read_request(head);
        assert_eq!(
            r("GET /metrics HTTP/1.1\r\nHost: 169.254.2.30:9100\r\nAccept: */*"),
            Asked::Metrics { head: false }
        );
        assert_eq!(
            r("HEAD /metrics?x=1 HTTP/1.1\r\nHost: localhost"),
            Asked::Metrics { head: true }
        );
        assert_eq!(
            r("POST /metrics HTTP/1.1\r\nHost: localhost"),
            Asked::Refused(405, "Method Not Allowed")
        );
        assert_eq!(
            r("GET / HTTP/1.1\r\nHost: localhost"),
            Asked::Refused(404, "Not Found")
        );
        assert_eq!(
            r("GET /metrics HTTP/1.1\r\nHost: evil.example"),
            Asked::Refused(403, "Forbidden")
        );
        assert_eq!(
            r("GET /metrics HTTP/1.1\r\nHost: localhost\r\nOrigin: http://169.254.2.31"),
            Asked::Refused(403, "Forbidden")
        );
        assert_eq!(
            r("GET /metrics HTTP/1.1"),
            Asked::Refused(400, "Bad Request")
        );
        assert_eq!(
            r("GET /metrics HTTP/1.1\r\nHost: localhost\r\nHost: localhost"),
            Asked::Refused(400, "Bad Request")
        );
        assert_eq!(r("nonsense"), Asked::Refused(400, "Bad Request"));
    }

    #[test]
    fn peers_are_those_of_the_local_subnet() {
        let p = |a: [u8; 4]| IpAddr::V4(Ipv4Addr::from(a));
        let lan = IpPrefix::new(p([10, 0, 0, 0]), 24).unwrap();
        let local = p([10, 0, 0, 1]);
        assert!(peer_allowed(p([10, 0, 0, 77]), local, &[lan]));
        assert!(!peer_allowed(p([10, 0, 1, 77]), local, &[lan]));
        assert!(peer_allowed(p([127, 0, 0, 1]), local, &[]));
        assert!(peer_allowed(p([169, 254, 1, 1]), p([169, 254, 9, 9]), &[]));
        assert!(!peer_allowed(p([169, 254, 1, 1]), local, &[]));
    }

    /// The system's list names every interface's link-local addresses (since Anyway Base
    /// 0.1.0-beta.15): they let in nobody whom the rule does not let in without them. The AES70
    /// port and the page have the same list and rule (anyway-control-net's `LocalSubnets`).
    #[test]
    fn link_local_addresses_in_the_systems_list_let_in_nobody_more() {
        let ip = |a: &str| a.parse::<IpAddr>().unwrap();
        let fe80 = |p: &IpPrefix| matches!(p.addr(), IpAddr::V6(a) if a.is_unicast_link_local());
        let listed = IpPrefix::local_subnets().unwrap();
        assert!(!listed.iter().any(fe80), "{listed:?}");
        // Windows' cards with no address of their own, now listed too.
        let without = [IpPrefix::new(ip("192.0.2.0"), 24).unwrap()];
        let with = [
            without[0],
            IpPrefix::new(IpAddr::V4(Ipv4Addr::new(169, 254, 0, 0)), 16).unwrap(),
        ];
        // Built, so that no address of a real link is written.
        let v6 = |first, last| IpAddr::V6(std::net::Ipv6Addr::new(first, 0, 0, 0, 0, 0, 0, last));
        let v4 = |a: [u8; 4]| IpAddr::V4(Ipv4Addr::from(a));
        let mut all = vec![ip("192.0.2.1"), ip("192.0.2.9"), ip("198.51.100.9")];
        all.extend([[169, 254, 1, 1], [169, 254, 9, 9], [127, 0, 0, 1]].map(v4));
        all.extend([v6(0xfe80, 1), v6(0xfe80, 2), v6(0xfd00, 1), v6(0, 1)]);
        for (peer, local) in all.iter().flat_map(|p| all.iter().map(move |l| (*p, *l))) {
            let may = |list| peer_allowed(peer, local, list);
            assert_eq!(may(&with), may(&without), "{peer} at {local}");
        }
        assert!(!peer_allowed(v6(0xfe80, 2), ip("192.0.2.1"), &with));
        assert!(!peer_allowed(v6(0xfe80, 2), v6(0xfd00, 1), &with));
    }
}

// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

//! The engine's sends listed the RAVENNA way, besides SAP: each is a multicast DNS service
//! (`_rtsp._tcp`, subtype `_ravenna_session`, named as the send) whose description is served
//! over RTSP and HTTP by Anyway Stream's describe server.
//!
//! SAP is heard only when it repeats: once a send's first burst is over (1, 2, 4, 8 and 16 s
//! after it opens), every 30 s. An engine or device that starts later, or subscribes later,
//! waits up to 30 s for it. Multicast DNS is asked: a browser that starts asks at once and is
//! answered within a second or so, so another Anyway Route engine (whose discovery is Anyway
//! Stream's `Browser`, SAP and RAVENNA both) and RAVENNA devices find the send without waiting
//! for its next announcement.
//!
//! The listing and the server are Anyway Stream's (`describe_server`); this only keeps one entry
//! per send in step with what the send machine opens and closes. Nothing here runs on a send
//! thread. A send whose listing fails is still sent and announced over SAP; the failure is said
//! once.

use std::collections::BTreeMap;
use std::io;
use std::net::{Ipv4Addr, SocketAddrV4};

use anyway_dns::driver::{InterfaceChoice, Mdns, MdnsConfig};
use anyway_route_core::send_state::MAX_ANNOUNCED;
use anyway_stream::describe_server::{
    self, Advertised, Catalogue, DescribeServer, Described, ServerConfig,
};

/// One send listed.
struct Listed {
    /// The description served, as last given.
    sdp: String,
    /// Dropped before `described`, so that the goodbye goes while the description is still
    /// served.
    advertised: Option<Advertised>,
    described: Described,
}

/// The engine's sends, served and listed on one interface.
pub struct Listing {
    catalogue: Catalogue,
    server: DescribeServer,
    mdns: Mdns,
    listed: BTreeMap<u32, Listed>,
    /// Lines to say: a send that could not be listed, a listing renamed by a conflict.
    lines: Vec<String>,
}

impl Listing {
    /// Serves descriptions on `address` (any free port) and lists them with multicast DNS on the
    /// interface holding `address` only.
    pub fn start(address: Ipv4Addr) -> io::Result<Listing> {
        let mut config = MdnsConfig::default();
        config.interfaces = InterfaceChoice::Addresses(vec![address]);
        config.include_loopback = address.is_loopback();
        Listing::start_with(address, Mdns::start(config)?)
    }

    /// As `start`, with the multicast DNS driver given (a test's, on a network of its own).
    pub fn start_with(address: Ipv4Addr, mdns: Mdns) -> io::Result<Listing> {
        let catalogue = Catalogue::new(MAX_ANNOUNCED);
        let mut config = ServerConfig::new(SocketAddrV4::new(address, 0));
        // Names in .local: this machine's over multicast DNS (RFC 6762).
        config.host_names = vec!["*.local".to_string()];
        let server = DescribeServer::start(catalogue.clone(), config)?;
        Ok(Listing {
            catalogue,
            server,
            mdns,
            listed: BTreeMap::new(),
            lines: Vec::new(),
        })
    }

    /// The describe server's address.
    pub fn server_address(&self) -> SocketAddrV4 {
        self.server.local_addr()
    }

    /// Lists send `id`, the session `session_id` named `name`, described by `sdp`. The same
    /// session listed again only has its description replaced; another session (a rename, a new
    /// session id) takes the old one's place.
    pub fn list(&mut self, id: u32, session_id: u64, name: &str, sdp: &str) {
        if let Some(held) = self.listed.get_mut(&id) {
            if held.described.session_id() == session_id && held.described.name() == name {
                if held.sdp != sdp {
                    held.described.offer(sdp);
                    held.sdp = sdp.to_string();
                }
                return;
            }
        }
        self.unlist(id);
        let described = match self.catalogue.add(session_id, name, sdp) {
            Ok(described) => described,
            Err(e) => {
                self.lines.push(format!(
                    "send {name:?} is not listed the RAVENNA way (SAP only): {e}"
                ));
                return;
            }
        };
        let port = self.server.local_addr().port();
        let advertised = match describe_server::advertise(&self.mdns, &described, port) {
            Ok(advertised) => Some(advertised),
            Err(e) => {
                self.lines.push(format!(
                    "send {name:?} is not listed the RAVENNA way (SAP only): {e}"
                ));
                None
            }
        };
        self.listed.insert(
            id,
            Listed {
                sdp: sdp.to_string(),
                advertised,
                described,
            },
        );
    }

    /// A new description of send `id`, if it is listed.
    pub fn update(&mut self, id: u32, sdp: &str) {
        if let Some(held) = self.listed.get_mut(&id) {
            if held.sdp != sdp || held.described.owed() {
                held.described.offer(sdp);
                held.sdp = sdp.to_string();
            }
        }
    }

    /// Takes send `id`'s listing down (a goodbye), if it has one.
    pub fn unlist(&mut self, id: u32) {
        if let Some(mut held) = self.listed.remove(&id) {
            drop(held.advertised.take());
        }
    }

    /// Takes every listing down.
    pub fn unlist_all(&mut self) {
        let ids: Vec<u32> = self.listed.keys().copied().collect();
        for id in ids {
            self.unlist(id);
        }
    }

    /// Whether send `id` is listed (for tests).
    pub fn is_listed(&self, id: u32) -> bool {
        self.listed.contains_key(&id)
    }

    /// The lines to say since the last call: failures, and listings a conflict renamed.
    pub fn take_lines(&mut self) -> Vec<String> {
        for held in self.listed.values_mut() {
            if held.described.owed() {
                let sdp = held.sdp.clone();
                held.described.offer(&sdp);
            }
            if let Some((from, to)) = held.advertised.as_ref().and_then(Advertised::poll) {
                self.lines.push(format!(
                    "send {from:?} is listed the RAVENNA way as {to:?}: another device lists that name"
                ));
            }
        }
        std::mem::take(&mut self.lines)
    }
}

impl Drop for Listing {
    fn drop(&mut self) {
        self.unlist_all();
    }
}

#[cfg(test)]
mod tests {
    use std::io::{Read, Write};
    use std::net::TcpStream;

    use anyway_dns::driver::TestNetwork;

    use super::*;

    fn get(at: SocketAddrV4, path: &str) -> String {
        let mut c = TcpStream::connect(at).unwrap();
        write!(c, "GET {path} HTTP/1.0\r\nHost: 127.0.0.1\r\n\r\n").unwrap();
        let mut answer = String::new();
        c.read_to_string(&mut answer).unwrap();
        answer
    }

    /// A new version of a send's description is served from then on.
    #[test]
    fn a_new_description_is_served_at_once() {
        let Some(interface) = crate::discover::loopback() else {
            return;
        };
        let network = TestNetwork {
            group: Ipv4Addr::new(239, 255, 83, 48),
            port: 40_000 + ((std::process::id() + 7) % 20_000) as u16,
        };
        let mdns = Mdns::start_for_test(MdnsConfig::default(), network)
            .expect("multicast DNS on loopback");
        let mut listing = Listing::start_with(interface, mdns).unwrap();
        let first = "v=0\r\no=- 41 1 IN IP4 127.0.0.1\r\ns=Desk\r\nt=0 0\r\n";
        let second = "v=0\r\no=- 41 2 IN IP4 127.0.0.1\r\ns=Desk\r\nt=0 0\r\na=ts-refclk:ptp=IEEE1588-2008:traceable\r\n";
        listing.list(1, 41, "Desk", first);
        assert!(get(listing.server_address(), "/sdp/41.sdp").ends_with(first));
        listing.update(1, second);
        assert!(get(listing.server_address(), "/sdp/41.sdp").ends_with(second));
        // Listed again under the same session and name: replaced in place, not added twice.
        listing.list(1, 41, "Desk", first);
        assert!(get(listing.server_address(), "/sdp/41.sdp").ends_with(first));
        assert!(listing.take_lines().is_empty());
        listing.unlist(1);
        assert!(get(listing.server_address(), "/sdp/41.sdp").starts_with("HTTP/1.1 404"));
    }
}

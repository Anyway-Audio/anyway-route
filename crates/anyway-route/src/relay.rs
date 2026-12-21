// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

//! The relays carried out: each stream the core says is relayed (anyway-route-core's
//! `relay`) is received on its group, on the engine's interface, by a thread of its own, and
//! each datagram that arrives is sent on, its bytes unchanged, by unicast to every destination
//! of that stream. The engine's pass tells the forwarder the relays at each round
//! ([`Forwarder::follow`]) and gives the core their counts.
//!
//! A group is joined by a socket of the relay's own, whether or not a subscription of the
//! engine has joined it too: the system keeps the membership while either holds it, and leaves
//! the group when the last goes (the relay's socket is closed when its last relay ends). The
//! membership is kept as a receive keeps it (Anyway Stream's `Membership`): when the interface
//! goes and comes back, the group is joined again. A group that cannot be joined (the
//! interface away at start) is tried again every second, and said once.
//!
//! RTCP is not relayed: a phone times the stream by its packets alone.

use std::collections::BTreeMap;
use std::io;
use std::net::{Ipv4Addr, SocketAddrV4, UdpSocket};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::Duration;

use anyway_stream::link::Membership;
use anyway_stream::net::{self, local_now_ns};

/// One relay as the forwarder takes it: its ID, the stream's group and port, the destination.
pub type Route = (u32, Ipv4Addr, u16, SocketAddrV4);

/// The largest datagram relayed whole (a jumbo frame's payload); a longer one is cut.
const DATAGRAM_MAX: usize = 9_216;

/// How long a thread waits after a join that failed.
const REJOIN_MS: u64 = 1_000;

/// What a group's thread and the pass share.
#[derive(Default)]
struct Shared {
    /// The destinations, by relay ID.
    to: Mutex<Vec<(u32, SocketAddrV4)>>,
    /// Datagrams and bytes sent, by relay ID.
    counts: Mutex<BTreeMap<u32, (u64, u64)>>,
    /// Why the group could not be joined, while it cannot.
    failing: Mutex<Option<String>>,
    stop: AtomicBool,
}

struct Group {
    shared: Arc<Shared>,
    thread: Option<JoinHandle<()>>,
    /// The failure last said.
    said: Option<String>,
}

impl Drop for Group {
    fn drop(&mut self) {
        self.shared.stop.store(true, Ordering::Relaxed);
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

/// The relays' threads, by group and port.
pub struct Forwarder {
    interface: Ipv4Addr,
    groups: BTreeMap<(Ipv4Addr, u16), Group>,
}

impl Forwarder {
    /// Relays nothing yet; joins groups on `interface`.
    pub fn new(interface: Ipv4Addr) -> Forwarder {
        Forwarder {
            interface,
            groups: BTreeMap::new(),
        }
    }

    /// Carries out `routes`, the relays running now: a group no relay is of any more is left
    /// (its thread stopped, its socket closed), a new one joined. Returns the lines to say: a
    /// group that cannot be joined, once until it is, and a thread that could not start.
    pub fn follow(&mut self, routes: &[Route]) -> Vec<String> {
        let mut wanted: BTreeMap<(Ipv4Addr, u16), Vec<(u32, SocketAddrV4)>> = BTreeMap::new();
        for &(id, group, port, to) in routes {
            wanted.entry((group, port)).or_default().push((id, to));
        }
        self.groups.retain(|key, _| wanted.contains_key(key));
        let mut lines = Vec::new();
        for (key, to) in wanted {
            if !self.groups.contains_key(&key) {
                match start(self.interface, key) {
                    Ok(g) => {
                        self.groups.insert(key, g);
                    }
                    Err(e) => {
                        lines.push(format!("relay of {}:{}: cannot start: {e}", key.0, key.1));
                        continue;
                    }
                }
            }
            let Some(g) = self.groups.get_mut(&key) else {
                continue;
            };
            g.shared
                .counts
                .lock()
                .unwrap_or_else(|p| p.into_inner())
                .retain(|id, _| to.iter().any(|(i, _)| i == id));
            *g.shared.to.lock().unwrap_or_else(|p| p.into_inner()) = to;
            let failing = g
                .shared
                .failing
                .lock()
                .unwrap_or_else(|p| p.into_inner())
                .clone();
            if failing != g.said {
                if let Some(why) = &failing {
                    lines.push(format!("relay of {}:{}: {why}", key.0, key.1));
                } else if g.said.is_some() {
                    lines.push(format!("relay of {}:{}: joined", key.0, key.1));
                }
                g.said = failing;
            }
        }
        lines
    }

    /// Each relay's datagrams and bytes sent so far.
    pub fn counts(&self) -> Vec<(u32, u64, u64)> {
        self.groups
            .values()
            .flat_map(|g| {
                g.shared
                    .counts
                    .lock()
                    .unwrap_or_else(|p| p.into_inner())
                    .iter()
                    .map(|(&id, &(p, b))| (id, p, b))
                    .collect::<Vec<_>>()
            })
            .collect()
    }

    /// The groups joined now (for the tests).
    pub fn groups(&self) -> Vec<(Ipv4Addr, u16)> {
        self.groups.keys().copied().collect()
    }

    /// Stops every relay.
    pub fn stop_all(&mut self) {
        self.groups.clear();
    }
}

fn start(interface: Ipv4Addr, (group, port): (Ipv4Addr, u16)) -> io::Result<Group> {
    let shared = Arc::new(Shared::default());
    let send = UdpSocket::bind((Ipv4Addr::UNSPECIFIED, 0))?;
    let theirs = shared.clone();
    let thread = std::thread::Builder::new()
        .name("route-relay".into())
        .spawn(move || forward(&theirs, &send, interface, group, port))?;
    Ok(Group {
        shared,
        thread: Some(thread),
        said: None,
    })
}

/// A group's thread: joins it, and sends on what arrives, until stopped.
fn forward(shared: &Shared, send: &UdpSocket, interface: Ipv4Addr, group: Ipv4Addr, port: u16) {
    let mut joined: Option<(UdpSocket, Membership)> = None;
    let mut buf = vec![0u8; DATAGRAM_MAX];
    while !shared.stop.load(Ordering::Relaxed) {
        let Some((socket, membership)) = joined.as_mut() else {
            match net::open_receiver(group, port, interface, true) {
                Ok(s) => {
                    joined = Some((s, Membership::joined(group, interface)));
                    *shared.failing.lock().unwrap_or_else(|p| p.into_inner()) = None;
                }
                Err(e) => {
                    *shared.failing.lock().unwrap_or_else(|p| p.into_inner()) =
                        Some(format!("cannot join the group: {e}; trying again"));
                    let mut waited = 0;
                    while waited < REJOIN_MS && !shared.stop.load(Ordering::Relaxed) {
                        std::thread::sleep(Duration::from_millis(50));
                        waited += 50;
                    }
                }
            }
            continue;
        };
        membership.poll(socket, local_now_ns());
        // The receiver's read timeout (50 ms) bounds the wait, so a stop is seen.
        let n = match socket.recv_from(&mut buf) {
            Ok((n, _)) => n,
            Err(e) if net::is_timeout(&e) || net::is_interrupted(&e) => continue,
            Err(_) => {
                std::thread::sleep(Duration::from_millis(10));
                continue;
            }
        };
        let to = shared.to.lock().unwrap_or_else(|p| p.into_inner()).clone();
        let mut sent = Vec::with_capacity(to.len());
        for (id, dest) in to {
            if send.send_to(&buf[..n], dest).is_ok() {
                sent.push(id);
            }
        }
        let mut counts = shared.counts.lock().unwrap_or_else(|p| p.into_inner());
        for id in sent {
            let c = counts.entry(id).or_default();
            c.0 += 1;
            c.1 += n as u64;
        }
    }
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;
    use std::time::Instant;

    use anyway_route_core::core::{Core, Notice};
    use anyway_route_core::network::SeenStream;
    use anyway_route_core::relay::{RelayRefused, RELAY_LEASE_MS};
    use anyway_route_core::store::Store;

    use super::*;

    struct Dir(PathBuf);
    impl Dir {
        fn new(tag: &str) -> Dir {
            let d = std::env::temp_dir()
                .join(format!("anyway-route-relay-{}-{tag}", std::process::id()));
            let _ = std::fs::remove_dir_all(&d);
            std::fs::create_dir_all(&d).unwrap();
            Dir(d)
        }
        fn core(&self) -> Core {
            Core::open(
                Store::at(self.0.join("patch.toml")),
                None,
                "Anyway Route test",
                None,
                vec!["Out 1".into(), "Out 2".into()],
                true,
                0,
                1_000,
            )
        }
    }
    impl Drop for Dir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    const ORIGIN: Ipv4Addr = Ipv4Addr::new(192, 0, 2, 20);

    fn seen(group: Ipv4Addr, port: u16) -> SeenStream {
        SeenStream {
            name: "Stage".into(),
            origin: ORIGIN,
            session_id: 7,
            host: ORIGIN.into(),
            destination: group,
            port,
            channels: 2,
            encoding: "L24",
            sample_rate: 48_000,
            packet_time_us: 1_000,
            sdp: format!(
                "v=0\r\no=- 7 1 IN IP4 {ORIGIN}\r\ns=Stage\r\nc=IN IP4 {group}/32\r\nt=0 0\r\n\
                 m=audio {port} RTP/AVP 97\r\nc=IN IP4 {group}/32\r\na=rtpmap:97 L24/48000/2\r\n"
            ),
        }
    }

    fn routes(core: &Core) -> Vec<Route> {
        core.relays()
            .iter()
            .map(|r| (r.id, r.group, r.port, r.to))
            .collect()
    }

    /// A phone's socket on loopback, with a short read timeout.
    fn phone() -> (UdpSocket, SocketAddrV4) {
        let s = UdpSocket::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
        s.set_read_timeout(Some(Duration::from_millis(100)))
            .unwrap();
        let port = s.local_addr().unwrap().port();
        (s, SocketAddrV4::new(Ipv4Addr::LOCALHOST, port))
    }

    /// An RTP datagram of sequence number `seq`, its payload marked.
    fn rtp(seq: u16) -> Vec<u8> {
        let mut p = vec![0x80, 97];
        p.extend_from_slice(&seq.to_be_bytes());
        p.extend_from_slice(&[0, 0, 0, 48, 0xde, 0xad, 0xbe, 0xef]);
        p.extend((0..288).map(|i| (i as u8) ^ (seq as u8)));
        p
    }

    /// Sends datagrams to the group until `phone` hears one, for at most 3 s (the relay's
    /// thread joins the group a moment after it starts): what it heard.
    fn until_heard(tx: &UdpSocket, group: Ipv4Addr, port: u16, phone: &UdpSocket) -> Vec<u8> {
        let began = Instant::now();
        let mut seq = 0u16;
        let mut buf = [0u8; 2048];
        while began.elapsed() < Duration::from_secs(3) {
            seq = seq.wrapping_add(1);
            tx.send_to(&rtp(seq), (group, port)).unwrap();
            if let Ok((n, _)) = phone.recv_from(&mut buf) {
                return buf[..n].to_vec();
            }
        }
        panic!("nothing relayed in 3 s");
    }

    /// Whether `phone` hears anything in 300 ms of sending to the group.
    fn hears(tx: &UdpSocket, group: Ipv4Addr, port: u16, phone: &UdpSocket) -> bool {
        let mut buf = [0u8; 2048];
        // What was in flight when the relay stopped.
        while phone.recv_from(&mut buf).is_ok() {}
        for seq in 0..3 {
            tx.send_to(&rtp(seq), (group, port)).unwrap();
            if phone.recv_from(&mut buf).is_ok() {
                return true;
            }
        }
        false
    }

    #[test]
    fn a_relay_forwards_the_streams_datagrams_unchanged_and_stops_when_its_lease_lapses() {
        let Some(lo) = crate::discover::loopback() else {
            return;
        };
        let d = Dir::new("lease");
        let mut core = d.core();
        let group = Ipv4Addr::new(239, 69, 250, 31);
        let port = 5_031;
        core.seen_announced(1_000, "sap 192.0.2.20 7", vec![seen(group, port)]);
        let (rx, to) = phone();
        let (id, sdp) = core
            .start_relay(0, 1_000, (ORIGIN, 7, group, port), to)
            .unwrap();
        assert!(sdp.contains(&format!("c=IN IP4 {}\r\n", to.ip())), "{sdp}");
        assert!(
            sdp.contains(&format!("m=audio {} RTP/AVP 97", to.port())),
            "{sdp}"
        );
        assert!(core.take_notices().contains(&Notice::Relays));

        let mut f = Forwarder::new(lo);
        assert!(f.follow(&routes(&core)).is_empty());
        assert_eq!(f.groups(), [(group, port)]);
        // Sent out of loopback after the relay's socket joined (Windows sends nothing to a
        // group no socket has joined).
        let tx = net::open_sender(lo, 1, 0).unwrap();
        let got = until_heard(&tx, group, port, &rx);
        let seq = u16::from_be_bytes([got[2], got[3]]);
        assert_eq!(got, rtp(seq), "the datagram's bytes, unchanged");
        let counted = f.counts();
        assert_eq!(counted.len(), 1);
        assert_eq!(counted[0].0, id);
        assert!(counted[0].1 >= 1 && counted[0].2 >= got.len() as u64);
        core.relay_counts(&counted);
        assert_eq!(core.relays()[0].packets, counted[0].1);

        // Renewed, it outlives its first lease; not renewed again, it lapses.
        core.renew_relay(RELAY_LEASE_MS - 1, id).unwrap();
        core.tick(RELAY_LEASE_MS + 1, 1_000);
        assert_eq!(core.relays().len(), 1);
        core.tick(2 * RELAY_LEASE_MS, 1_000);
        assert!(core.relays().is_empty());
        assert!(core.take_notices().contains(&Notice::Relays));
        f.follow(&routes(&core));
        assert!(f.groups().is_empty(), "the group is left");
        assert!(!hears(&tx, group, port, &rx));
    }

    #[test]
    fn a_relay_stops_when_its_stream_is_withdrawn_and_shares_a_group_with_another() {
        let Some(lo) = crate::discover::loopback() else {
            return;
        };
        let d = Dir::new("withdrawn");
        let mut core = d.core();
        let group = Ipv4Addr::new(239, 69, 250, 32);
        let port = 5_032;
        core.seen_announced(1_000, "sap 192.0.2.20 7", vec![seen(group, port)]);
        let (a, to_a) = phone();
        let (b, to_b) = phone();
        core.start_relay(0, 1_000, (ORIGIN, 7, group, port), to_a)
            .unwrap();
        core.start_relay(0, 1_000, (ORIGIN, 7, group, port), to_b)
            .unwrap();
        let mut f = Forwarder::new(lo);
        f.follow(&routes(&core));
        assert_eq!(f.groups().len(), 1, "one socket for both");
        let tx = net::open_sender(lo, 1, 0).unwrap();
        until_heard(&tx, group, port, &a);
        until_heard(&tx, group, port, &b);
        // An unknown stream is refused; the stream withdrawn ends both relays.
        assert_eq!(
            core.start_relay(0, 1_000, (ORIGIN, 8, group, port), to_a),
            Err(RelayRefused::UnknownStream)
        );
        core.seen_withdrawn(2_000, "sap 192.0.2.20 7");
        assert!(core.relays().is_empty());
        f.follow(&routes(&core));
        assert!(f.groups().is_empty());
        assert!(!hears(&tx, group, port, &a));
        let said: Vec<String> = core
            .history()
            .since(0)
            .into_iter()
            .map(|e| e.line)
            .filter(|l| l.starts_with("relay "))
            .collect();
        assert_eq!(said.len(), 4, "{said:?}");
        assert!(said[3].ends_with("stopped: its stream is no longer announced"));
    }
}

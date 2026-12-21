// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

//! The relays: a stream the engine sees announced, forwarded by unicast to a controller that
//! cannot hear multicast (a phone on Wi-Fi). A controller starts one over AES70 (AnywayEngine's
//! StartRelay), names the stream by its announcement (origin, session ID, group and port) and
//! a destination, and renews its lease; the engine forwards each RTP datagram it receives on
//! the stream's group, its bytes unchanged, to the destination, until the lease lapses, the
//! controller stops it or the stream is no longer announced. This is the table the core keeps;
//! the engine's forwarder (anyway-route's relay.rs) carries it out.
//!
//! Bounded: [`MAX_RELAYS`] in all, [`MAX_RELAYS_PER_DESTINATION`] to one address.

use std::net::{Ipv4Addr, SocketAddrV4};

use crate::network::SeenStream;

/// The most relays at once.
pub const MAX_RELAYS: usize = 16;
/// The most relays to one destination address (any port).
pub const MAX_RELAYS_PER_DESTINATION: usize = 4;
/// A relay's lease: it stops this long after it was started or last renewed. A controller
/// renews it well before (every third of it, say).
pub const RELAY_LEASE_MS: u64 = 20_000;

/// One relay.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Relay {
    pub id: u32,
    /// The stream: its announcement's origin and session ID, its group and port, its name.
    pub origin: Ipv4Addr,
    pub session_id: u64,
    pub group: Ipv4Addr,
    pub port: u16,
    pub name: String,
    /// Where its datagrams go.
    pub to: SocketAddrV4,
    /// When its lease lapses (the engine's now_ms).
    pub expires_ms: u64,
    /// Datagrams and their bytes forwarded so far.
    pub packets: u64,
    pub bytes: u64,
}

impl Relay {
    /// Whether it relays `s`.
    pub fn is_of(&self, s: &SeenStream) -> bool {
        (self.origin, self.session_id, self.group, self.port)
            == (s.origin, s.session_id, s.destination, s.port)
    }

    /// The seconds left of its lease at `now_ms`, rounded up.
    pub fn lease_left_s(&self, now_ms: u64) -> u16 {
        let ms = self.expires_ms.saturating_sub(now_ms);
        u16::try_from(ms.div_ceil(1_000)).unwrap_or(u16::MAX)
    }
}

/// Why a relay was refused.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RelayRefused {
    /// [`MAX_RELAYS`] are running.
    Full,
    /// [`MAX_RELAYS_PER_DESTINATION`] go to that address.
    DestinationFull,
    /// No stream seen is of that origin, session, group and port.
    UnknownStream,
    /// No relay has that ID.
    UnknownRelay,
}

impl std::fmt::Display for RelayRefused {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            RelayRefused::Full => "the engine relays as many streams as it can",
            RelayRefused::DestinationFull => "that address is sent as many streams as it may be",
            RelayRefused::UnknownStream => "no such stream is announced",
            RelayRefused::UnknownRelay => "no such relay",
        })
    }
}

/// The relays running.
#[derive(Debug, Default)]
pub struct Relays {
    list: Vec<Relay>,
    last_id: u32,
    /// Raised by one when a relay starts or ends (not for its counts).
    generation: u32,
}

impl Relays {
    pub fn list(&self) -> &[Relay] {
        &self.list
    }

    pub fn generation(&self) -> u32 {
        self.generation
    }

    fn changed(&mut self) {
        self.generation = self.generation.wrapping_add(1);
    }

    /// Starts a relay of `stream` to `to` at `now_ms`, or renews the one that relays it there
    /// already. Returns its ID, and whether it is new.
    pub fn start(
        &mut self,
        now_ms: u64,
        stream: &SeenStream,
        to: SocketAddrV4,
    ) -> Result<(u32, bool), RelayRefused> {
        let expires_ms = now_ms.saturating_add(RELAY_LEASE_MS);
        if let Some(r) = self.list.iter_mut().find(|r| r.is_of(stream) && r.to == to) {
            r.expires_ms = expires_ms;
            return Ok((r.id, false));
        }
        if self.list.len() >= MAX_RELAYS {
            return Err(RelayRefused::Full);
        }
        if self.list.iter().filter(|r| r.to.ip() == to.ip()).count() >= MAX_RELAYS_PER_DESTINATION {
            return Err(RelayRefused::DestinationFull);
        }
        let mut id = self.last_id;
        loop {
            id = id.wrapping_add(1);
            if id != 0 && !self.list.iter().any(|r| r.id == id) {
                break;
            }
        }
        self.last_id = id;
        self.list.push(Relay {
            id,
            origin: stream.origin,
            session_id: stream.session_id,
            group: stream.destination,
            port: stream.port,
            name: stream.name.clone(),
            to,
            expires_ms,
            packets: 0,
            bytes: 0,
        });
        self.changed();
        Ok((id, true))
    }

    /// Renews relay `id`'s lease at `now_ms`.
    pub fn renew(&mut self, now_ms: u64, id: u32) -> Result<(), RelayRefused> {
        let r = self
            .list
            .iter_mut()
            .find(|r| r.id == id)
            .ok_or(RelayRefused::UnknownRelay)?;
        r.expires_ms = now_ms.saturating_add(RELAY_LEASE_MS);
        Ok(())
    }

    /// Stops relay `id`.
    pub fn stop(&mut self, id: u32) -> Result<Relay, RelayRefused> {
        let at = self
            .list
            .iter()
            .position(|r| r.id == id)
            .ok_or(RelayRefused::UnknownRelay)?;
        self.changed();
        Ok(self.list.remove(at))
    }

    /// Ends the relays for which `keep` is false, and returns them.
    pub fn end_unless(&mut self, keep: impl Fn(&Relay) -> bool) -> Vec<Relay> {
        let (kept, ended): (Vec<Relay>, Vec<Relay>) = std::mem::take(&mut self.list)
            .into_iter()
            .partition(|r| keep(r));
        self.list = kept;
        if !ended.is_empty() {
            self.changed();
        }
        ended
    }

    /// Ends the relays whose lease lapsed by `now_ms`.
    pub fn expire(&mut self, now_ms: u64) -> Vec<Relay> {
        self.end_unless(|r| r.expires_ms > now_ms)
    }

    /// Relay `id` has forwarded `packets` datagrams of `bytes` in all so far.
    pub fn count(&mut self, id: u32, packets: u64, bytes: u64) {
        if let Some(r) = self.list.iter_mut().find(|r| r.id == id) {
            r.packets = packets;
            r.bytes = bytes;
        }
    }
}

/// The description `sdp` of a stream as its relay to `to` delivers it: every connection line
/// (`c=`, session and media level) names `to`'s address, with no TTL; the audio media line's
/// port is `to`'s; the lines that only hold for the multicast stream (`a=source-filter`, which
/// names the sender's address, not the engine's, and `a=rtcp`, as RTCP is not relayed) are
/// left out. The rest is kept as it is. Lines end in CRLF.
pub fn unicast_sdp(sdp: &str, to: SocketAddrV4) -> String {
    let mut out = String::with_capacity(sdp.len());
    for line in sdp.lines() {
        let line = line.trim_end_matches('\r');
        if line.starts_with("a=source-filter:") || line.starts_with("a=rtcp:") {
            continue;
        }
        if line.starts_with("c=") {
            out.push_str(&format!("c=IN IP4 {}", to.ip()));
        } else if let Some(rest) = line.strip_prefix("m=audio ") {
            let after = rest.split_once(' ').map_or("", |(_, after)| after);
            out.push_str(&format!("m=audio {} {after}", to.port()));
        } else {
            out.push_str(line);
        }
        out.push_str("\r\n");
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn stream(name: &str, group: [u8; 4], session: u64) -> SeenStream {
        SeenStream {
            name: name.into(),
            origin: Ipv4Addr::new(192, 0, 2, 20),
            session_id: session,
            host: Ipv4Addr::new(192, 0, 2, 20).into(),
            destination: Ipv4Addr::from(group),
            port: 5004,
            channels: 2,
            encoding: "L24",
            sample_rate: 48_000,
            packet_time_us: 1_000,
            sdp: String::new(),
        }
    }

    fn to(last: u8, port: u16) -> SocketAddrV4 {
        SocketAddrV4::new(Ipv4Addr::new(192, 0, 2, last), port)
    }

    #[test]
    fn a_relay_is_started_renewed_and_lapses() {
        let mut r = Relays::default();
        let s = stream("Stage", [239, 69, 3, 4], 7);
        let (id, new) = r.start(1_000, &s, to(77, 5004)).unwrap();
        assert!(new);
        assert_eq!(r.list()[0].lease_left_s(1_000), 20);
        assert_eq!(r.list()[0].lease_left_s(1_001), 20, "rounded up");
        let g = r.generation();
        // The same stream to the same place: the same relay, renewed, nothing changed.
        assert_eq!(r.start(5_000, &s, to(77, 5004)).unwrap(), (id, false));
        assert_eq!(r.generation(), g);
        r.renew(15_000, id).unwrap();
        assert!(r.expire(34_999).is_empty());
        let ended = r.expire(35_000);
        assert_eq!(ended.len(), 1);
        assert_ne!(r.generation(), g);
        assert_eq!(r.renew(35_000, id), Err(RelayRefused::UnknownRelay));
        assert_eq!(r.stop(id), Err(RelayRefused::UnknownRelay));
    }

    #[test]
    fn relays_past_the_caps_are_refused() {
        let mut r = Relays::default();
        let streams: Vec<SeenStream> = (0..20)
            .map(|n| stream("S", [239, 69, 3, n], u64::from(n)))
            .collect();
        for s in &streams[..MAX_RELAYS_PER_DESTINATION] {
            r.start(0, s, to(77, 5004)).unwrap();
        }
        assert_eq!(
            r.start(0, &streams[5], to(77, 6000)),
            Err(RelayRefused::DestinationFull)
        );
        let mut last = 78;
        while r.list().len() < MAX_RELAYS {
            let n = r.list().len();
            r.start(0, &streams[n], to(last, 5004)).unwrap();
            if r.list()
                .iter()
                .filter(|x| x.to.ip() == to(last, 0).ip())
                .count()
                == MAX_RELAYS_PER_DESTINATION
            {
                last += 1;
            }
        }
        assert_eq!(
            r.start(0, &streams[19], to(99, 5004)),
            Err(RelayRefused::Full)
        );
        // Stopping one makes room.
        let id = r.list()[0].id;
        r.stop(id).unwrap();
        r.start(0, &streams[19], to(99, 5004)).unwrap();
        // IDs are never 0 and never shared.
        let mut ids: Vec<u32> = r.list().iter().map(|x| x.id).collect();
        ids.sort();
        ids.dedup();
        assert_eq!(ids.len(), MAX_RELAYS);
        assert!(!ids.contains(&0));
    }

    #[test]
    fn the_description_is_made_unicast_to_the_destination() {
        let sdp =
            "v=0\r\no=- 7 3 IN IP4 192.0.2.20\r\ns=Stage\r\nc=IN IP4 239.69.3.4/32\r\nt=0 0\r\n\
                   a=clock-domain:PTPv2 0\r\nm=audio 5004 RTP/AVP 97\r\nc=IN IP4 239.69.3.4/32\r\n\
                   a=source-filter: incl IN IP4 239.69.3.4 192.0.2.20\r\na=rtcp:5005\r\n\
                   a=rtpmap:97 L24/48000/2\r\na=ptime:1\r\n";
        assert_eq!(
            unicast_sdp(sdp, to(77, 50_000)),
            "v=0\r\no=- 7 3 IN IP4 192.0.2.20\r\ns=Stage\r\nc=IN IP4 192.0.2.77\r\nt=0 0\r\n\
             a=clock-domain:PTPv2 0\r\nm=audio 50000 RTP/AVP 97\r\nc=IN IP4 192.0.2.77\r\n\
             a=rtpmap:97 L24/48000/2\r\na=ptime:1\r\n"
        );
        // Bare newlines are read too.
        assert_eq!(
            unicast_sdp("v=0\nc=IN IP4 239.1.1.1/8\n", to(77, 6000)),
            "v=0\r\nc=IN IP4 192.0.2.77\r\n"
        );
    }

    #[test]
    fn the_relays_of_a_stream_no_longer_seen_end() {
        let mut r = Relays::default();
        let a = stream("A", [239, 69, 3, 4], 7);
        let b = stream("B", [239, 69, 3, 5], 8);
        r.start(0, &a, to(77, 5004)).unwrap();
        r.start(0, &b, to(77, 5006)).unwrap();
        let ended = r.end_unless(|x| x.is_of(&b));
        assert_eq!(ended.len(), 1);
        assert_eq!(ended[0].name, "A");
        assert_eq!(r.list().len(), 1);
        r.count(r.list()[0].id, 3, 900);
        assert_eq!((r.list()[0].packets, r.list()[0].bytes), (3, 900));
    }
}

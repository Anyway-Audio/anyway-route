// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

//! SAP heard on the phone's interface (multicast; no multicast DNS, so RAVENNA sessions only
//! come through the engines). The list itself is anyway-route-core's `view::streams`.

use std::collections::BTreeMap;
use std::net::Ipv4Addr;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use anyway_route::discover::{Discover, SapOnly};
use anyway_route_core::view::streams::key_of;
use anyway_stream::browse::{SessionKey, StreamEvent};
use anyway_stream::discovery::{EXPIRY_NS, MAX_SESSIONS};
use anyway_stream::proto::sdp::StreamInfo;

/// What SAP announces now, by announcement.
#[derive(Default)]
struct Heard {
    streams: BTreeMap<String, (SessionKey, StreamInfo)>,
    /// Heard before SAP was joined again ([`Sap::rejoin`]), by key: dropped at that instant
    /// unless announced again first (the new browse never heard them, so it cannot say they
    /// went).
    carried: BTreeMap<String, Instant>,
    /// The interface the browse that heard them joined SAP on.
    interface: Option<Ipv4Addr>,
}

impl Heard {
    /// Announced now. Within [`MAX_SESSIONS`] with what is carried: a carried one goes to
    /// make room; with none carried, a new one past it is left out, as SAP's directory does.
    ///
    /// What a host announces for another one (a packet that comes from another address than the
    /// origin it names) never takes the place of that one's own word for the same session, and
    /// goes when that comes.
    fn found(&mut self, key: SessionKey, stream: StreamInfo) {
        self.lost(&key);
        let by_another = |k: &SessionKey| k.announced_by_another().is_some();
        let of = (stream.origin, stream.session_id);
        let same = self
            .streams
            .iter()
            .filter(|(_, (_, s))| (s.origin, s.session_id) == of);
        if by_another(&key) {
            if same.into_iter().any(|(_, (k, _))| !by_another(k)) {
                return;
            }
        } else {
            let gone: Vec<SessionKey> = same
                .filter(|(_, (k, _))| by_another(k))
                .map(|(_, (k, _))| k.clone())
                .collect();
            for k in gone {
                self.lost(&k);
            }
        }
        let k = key_of(&stream);
        self.carried.remove(&k);
        let new = !self.streams.contains_key(&k);
        if new && self.streams.len() >= MAX_SESSIONS && !self.evict_carried() {
            return;
        }
        self.streams.insert(k, (key, stream));
    }

    /// Drops the carried stream due soonest; false when none is carried.
    fn evict_carried(&mut self) -> bool {
        let Some(k) = self
            .carried
            .iter()
            .min_by_key(|(_, until)| **until)
            .map(|(k, _)| k.clone())
        else {
            return false;
        };
        self.carried.remove(&k);
        self.streams.remove(&k);
        true
    }

    fn lost(&mut self, key: &SessionKey) {
        let gone: Vec<String> = self
            .streams
            .iter()
            .filter(|(_, (k, _))| k == key)
            .map(|(s, _)| s.clone())
            .collect();
        for s in gone {
            self.streams.remove(&s);
            self.carried.remove(&s);
        }
    }

    /// Everything heard now is carried into a browse on `interface`, until `until`: one
    /// carried already keeps its first deadline (coming back to the app again and again keeps
    /// nothing for ever). Nothing is carried onto another interface: what was heard was of
    /// that network. Kept within [`MAX_SESSIONS`].
    fn carry(&mut self, until: Instant, interface: Ipv4Addr) {
        if self.interface.is_some_and(|i| i != interface) {
            self.streams.clear();
            self.carried.clear();
        }
        self.interface = Some(interface);
        for k in self.streams.keys() {
            self.carried.entry(k.clone()).or_insert(until);
        }
        while self.streams.len() > MAX_SESSIONS && self.evict_carried() {}
    }

    /// Drops what was carried past its time; true when anything went.
    fn prune(&mut self, now: Instant) -> bool {
        let gone: Vec<String> = self
            .carried
            .iter()
            .filter(|(_, until)| now > **until)
            .map(|(k, _)| k.clone())
            .collect();
        for k in &gone {
            self.carried.remove(k);
            self.streams.remove(k);
        }
        !gone.is_empty()
    }
}

/// What a browse heard, to be carried into the next ([`Sap::rejoin`]).
pub struct Kept(Arc<Mutex<Heard>>);

fn lock(heard: &Mutex<Heard>) -> MutexGuard<'_, Heard> {
    heard.lock().unwrap_or_else(PoisonError::into_inner)
}

/// The SAP browse, on a thread of its own.
pub struct Sap {
    heard: Arc<Mutex<Heard>>,
    stop: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
}

impl Sap {
    /// Listens for SAP on `interface`; `changed` is called when what is announced changes. An
    /// interface where SAP cannot be joined gives no streams from SAP (the engines' still
    /// come).
    pub fn start(interface: Ipv4Addr, changed: Arc<dyn Fn() + Send + Sync>) -> Sap {
        let heard = Heard {
            interface: Some(interface),
            ..Heard::default()
        };
        Sap::start_with(interface, changed, Arc::new(Mutex::new(heard)))
    }

    /// SAP joined again on `interface`, keeping what `kept` heard there: each stream stays
    /// listed until it is announced again, or until SAP would have held it unheard
    /// ([`EXPIRY_NS`]) from the first rejoin. On another interface nothing is kept.
    pub fn rejoin(kept: Kept, interface: Ipv4Addr, changed: Arc<dyn Fn() + Send + Sync>) -> Sap {
        let hold = Duration::from_nanos(u64::try_from(EXPIRY_NS).unwrap_or(0));
        lock(&kept.0).carry(Instant::now() + hold, interface);
        Sap::start_with(interface, changed, kept.0)
    }

    /// Ends this browse: its thread, to be waited for (outside any lock), and what it heard,
    /// for [`Sap::rejoin`]. What it heard stays readable here meanwhile.
    pub fn end(&mut self) -> (Option<JoinHandle<()>>, Kept) {
        self.stop.store(true, Ordering::Relaxed);
        (self.thread.take(), Kept(self.heard.clone()))
    }

    fn start_with(
        interface: Ipv4Addr,
        changed: Arc<dyn Fn() + Send + Sync>,
        heard: Arc<Mutex<Heard>>,
    ) -> Sap {
        let stop = Arc::new(AtomicBool::new(false));
        let thread = SapOnly::start(interface).ok().and_then(|mut sap| {
            let (heard, stop) = (heard.clone(), stop.clone());
            std::thread::Builder::new()
                .name("mobile-sap".into())
                .spawn(move || {
                    let mut events = Vec::new();
                    while !stop.load(Ordering::Relaxed) {
                        events.clear();
                        let polled = sap.poll(&mut events).is_ok();
                        let told = {
                            let mut h = lock(&heard);
                            let pruned = h.prune(Instant::now());
                            let any = polled && !events.is_empty();
                            for e in events.drain(..) {
                                match e {
                                    StreamEvent::Found { stream, key, .. } => h.found(key, stream),
                                    StreamEvent::Lost { key, .. } => h.lost(&key),
                                    _ => {}
                                }
                            }
                            pruned || any
                        };
                        if told {
                            changed();
                        }
                    }
                })
                .ok()
        });
        Sap {
            heard,
            stop,
            thread,
        }
    }

    /// The streams announced now, by key.
    pub fn heard(&self) -> BTreeMap<String, StreamInfo> {
        let mut h = lock(&self.heard);
        // Also here: a browse that could not join has no thread to drop what was carried.
        h.prune(Instant::now());
        h.streams
            .iter()
            .map(|(k, (_, s))| (k.clone(), s.clone()))
            .collect()
    }
}

impl Drop for Sap {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{Duration, Instant};

    fn info(name: &str) -> StreamInfo {
        let sdp = format!(
            "v=0\r\no=- 1 1 IN IP4 192.0.2.10\r\ns={name}\r\nc=IN IP4 239.69.1.1/32\r\nt=0 0\r\nm=audio 5004 RTP/AVP 96\r\na=rtpmap:96 L24/48000/2\r\n"
        );
        anyway_stream::proto::sdp::Sdp::parse(&sdp)
            .expect("a description")
            .streams()
            .remove(0)
    }

    const HERE: Ipv4Addr = Ipv4Addr::new(192, 0, 2, 7);

    fn key(id: u64) -> SessionKey {
        SessionKey::Sap {
            origin: "192.0.2.10".parse().unwrap(),
            session_id: id,
        }
    }

    /// As the phone's older crate had it for 0.1.0-beta.7: a gateway's word for a device gives
    /// way to that device's own, whichever came first.
    #[test]
    fn what_another_host_says_of_a_stream_gives_way_to_its_own_word() {
        let at = |group: u8| {
            let mut s = info("Desk");
            s.destination = Ipv4Addr::new(239, 69, 7, group);
            s
        };
        let origin = "192.0.2.10".parse().unwrap();
        let by = SessionKey::SapBy {
            origin,
            session_id: 1,
            sender: "192.0.2.66".parse().unwrap(),
        };
        for own_first in [true, false] {
            let mut h = Heard::default();
            let mut both = [(key(1), at(1)), (by.clone(), at(6))];
            if !own_first {
                both.reverse();
            }
            for (key, stream) in both {
                h.found(key, stream);
                assert_eq!(h.streams.len(), 1);
            }
            assert_eq!(h.streams.into_values().next(), Some((key(1), at(1))));
        }
        let mut h = Heard::default();
        h.found(by, at(6));
        assert_eq!(h.streams.len(), 1, "a gateway's alone is heard");
    }

    /// One stream heard on [`HERE`].
    fn heard_one(name: &str) -> (Heard, String) {
        let stream = info(name);
        let mut h = Heard {
            interface: Some(HERE),
            ..Heard::default()
        };
        let k = key_of(&stream);
        h.streams.insert(k.clone(), (key(1), stream));
        (h, k)
    }

    /// What was heard is carried across a rejoin, and dropped if its sender is not announced
    /// again within the time SAP holds a session unheard.
    #[test]
    fn what_was_heard_is_carried_until_announced_again_or_held_too_long() {
        let (mut h, k) = heard_one("Carried");
        let now = Instant::now();
        h.carry(now + Duration::from_secs(300), HERE);
        assert!(!h.prune(now + Duration::from_secs(299)));
        assert!(h.streams.contains_key(&k));
        assert!(h.prune(now + Duration::from_secs(301)));
        assert!(h.streams.is_empty());
    }

    /// One announced again after the rejoin is no longer carried: it is kept as SAP keeps it.
    #[test]
    fn one_announced_again_is_no_longer_carried() {
        let (mut h, k) = heard_one("Again");
        let now = Instant::now();
        h.carry(now + Duration::from_secs(300), HERE);
        let (key, stream) = h.streams[&k].clone();
        h.found(key, stream);
        assert!(!h.prune(now + Duration::from_secs(301)));
        assert!(h.streams.contains_key(&k));
    }

    /// A rejoin after a rejoin (each foreground) keeps the first deadline: a stream not
    /// announced again is not kept for ever by coming back to the app.
    #[test]
    fn carrying_again_does_not_extend_the_deadline() {
        let (mut h, k) = heard_one("Carried twice");
        let now = Instant::now();
        h.carry(now + Duration::from_secs(300), HERE);
        h.carry(now + Duration::from_secs(600), HERE);
        h.carry(now + Duration::from_secs(900), HERE);
        assert!(h.prune(now + Duration::from_secs(301)));
        assert!(!h.streams.contains_key(&k));
    }

    /// What is carried is from the network it was heard on: SAP joined on another interface
    /// keeps none of it.
    #[test]
    fn another_interface_keeps_nothing_carried() {
        let (mut h, _) = heard_one("Elsewhere");
        h.carry(
            Instant::now() + Duration::from_secs(300),
            Ipv4Addr::new(192, 0, 2, 99),
        );
        assert!(h.streams.is_empty());
        assert!(h.carried.is_empty());
    }

    /// Carried and new together stay within what SAP's directory holds ([`MAX_SESSIONS`]):
    /// a carried one goes first to make room for one announced now.
    #[test]
    fn the_carried_and_the_new_are_bounded_carried_going_first() {
        let mut h = Heard {
            interface: Some(HERE),
            ..Heard::default()
        };
        for n in 0..MAX_SESSIONS as u64 {
            h.found(key(n), info(&format!("Old {n}")));
        }
        h.carry(Instant::now() + Duration::from_secs(300), HERE);
        assert_eq!(h.streams.len(), MAX_SESSIONS);
        let fresh = info("Fresh");
        let fresh_key = key_of(&fresh);
        h.found(key(1_000_000), fresh);
        assert_eq!(h.streams.len(), MAX_SESSIONS);
        assert!(h.streams.contains_key(&fresh_key));
        assert_eq!(h.carried.len(), MAX_SESSIONS - 1);
        // Full with none carried: one more new is left out, as the directory does.
        let mut full = Heard::default();
        for n in 0..MAX_SESSIONS as u64 {
            full.found(key(n), info(&format!("Now {n}")));
        }
        let extra = info("Extra");
        let extra_key = key_of(&extra);
        full.found(key(2_000_000), extra);
        assert_eq!(full.streams.len(), MAX_SESSIONS);
        assert!(!full.streams.contains_key(&extra_key));
    }
}

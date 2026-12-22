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

use anyway_route::core::view::streams::key_of;
use anyway_route::discover::{Discover, SapOnly};
use anyway_stream::browse::{SessionKey, StreamEvent};
use anyway_stream::discovery::EXPIRY_NS;
use anyway_stream::proto::sdp::StreamInfo;

/// What SAP announces now, by announcement.
#[derive(Default)]
struct Heard {
    streams: BTreeMap<String, (SessionKey, StreamInfo)>,
    /// Heard before SAP was joined again ([`Sap::rejoin`]), by key: dropped at that instant
    /// unless announced again first (the new browse never heard them, so it cannot say they
    /// went).
    carried: BTreeMap<String, Instant>,
}

impl Heard {
    fn found(&mut self, key: SessionKey, stream: StreamInfo) {
        self.lost(&key);
        let k = key_of(&stream);
        self.carried.remove(&k);
        self.streams.insert(k, (key, stream));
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

    /// Everything heard now is carried until `until`.
    fn carry(&mut self, until: Instant) {
        for k in self.streams.keys() {
            self.carried.insert(k.clone(), until);
        }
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
        Sap::start_with(interface, changed, Arc::new(Mutex::new(Heard::default())))
    }

    /// SAP joined again on `interface`, keeping what `kept` heard: each stream stays listed
    /// until it is announced again, or until SAP would have held it unheard ([`EXPIRY_NS`]).
    pub fn rejoin(kept: Kept, interface: Ipv4Addr, changed: Arc<dyn Fn() + Send + Sync>) -> Sap {
        let hold = Duration::from_nanos(u64::try_from(EXPIRY_NS).unwrap_or(0));
        lock(&kept.0).carry(Instant::now() + hold);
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

    fn heard_one(name: &str) -> (Heard, String) {
        let stream = info(name);
        let key = SessionKey::Sap {
            origin: "192.0.2.10".parse().unwrap(),
            session_id: 1,
        };
        let mut h = Heard::default();
        let k = key_of(&stream);
        h.streams.insert(k.clone(), (key, stream));
        (h, k)
    }

    /// What was heard is carried across a rejoin, and dropped if its sender is not announced
    /// again within the time SAP holds a session unheard.
    #[test]
    fn what_was_heard_is_carried_until_announced_again_or_held_too_long() {
        let (mut h, k) = heard_one("Carried");
        let now = Instant::now();
        h.carry(now + Duration::from_secs(300));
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
        h.carry(now + Duration::from_secs(300));
        let (key, stream) = h.streams[&k].clone();
        h.found(key, stream);
        assert!(!h.prune(now + Duration::from_secs(301)));
        assert!(h.streams.contains_key(&k));
    }
}

// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

//! SAP heard on the phone's interface (multicast; no multicast DNS, so RAVENNA sessions only
//! come through the engines). The list itself is anyway-route-core's `view::streams`.

use std::collections::BTreeMap;
use std::net::Ipv4Addr;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::thread::JoinHandle;

use anyway_route::core::view::streams::key_of;
use anyway_route::discover::{Discover, SapOnly};
use anyway_stream::browse::{SessionKey, StreamEvent};
use anyway_stream::proto::sdp::StreamInfo;

/// What SAP announces now, by announcement.
#[derive(Default)]
struct Heard {
    streams: BTreeMap<String, (SessionKey, StreamInfo)>,
}

/// The SAP browse, on a thread of its own.
pub struct Sap {
    heard: Arc<Mutex<Heard>>,
    stop: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
}

/// Holds a stream announced. What a host announces for another one (a packet that comes from
/// another address than the origin it names) never takes the place of that one's own word for the
/// same session, and goes when that comes.
fn take(streams: &mut BTreeMap<String, (SessionKey, StreamInfo)>, key: SessionKey, s: StreamInfo) {
    let of = (s.origin, s.session_id);
    let same = |(_, t): &(SessionKey, StreamInfo)| (t.origin, t.session_id) == of;
    let by_another = |k: &SessionKey| k.announced_by_another().is_some();
    if by_another(&key) {
        if streams.values().any(|t| same(t) && !by_another(&t.0)) {
            return;
        }
    } else {
        streams.retain(|_, t| !(same(t) && by_another(&t.0)));
    }
    streams.insert(key_of(&s), (key, s));
}

impl Sap {
    /// Listens for SAP on `interface`; `changed` is called when what is announced changes. An
    /// interface where SAP cannot be joined gives no streams from SAP (the engines' still
    /// come).
    pub fn start(interface: Ipv4Addr, changed: Arc<dyn Fn() + Send + Sync>) -> Sap {
        let heard = Arc::new(Mutex::new(Heard::default()));
        let stop = Arc::new(AtomicBool::new(false));
        let thread = SapOnly::start(interface).ok().and_then(|mut sap| {
            let (heard, stop) = (heard.clone(), stop.clone());
            std::thread::Builder::new()
                .name("mobile-sap".into())
                .spawn(move || {
                    let mut events = Vec::new();
                    while !stop.load(Ordering::Relaxed) {
                        events.clear();
                        if sap.poll(&mut events).is_err() {
                            continue;
                        }
                        if events.is_empty() {
                            continue;
                        }
                        {
                            let mut h = heard.lock().unwrap_or_else(PoisonError::into_inner);
                            for e in events.drain(..) {
                                match e {
                                    StreamEvent::Found { stream, key, .. } => {
                                        h.streams.retain(|_, (k, _)| *k != key);
                                        take(&mut h.streams, key, stream);
                                    }
                                    StreamEvent::Lost { key, .. } => {
                                        h.streams.retain(|_, (k, _)| *k != key)
                                    }
                                    _ => {}
                                }
                            }
                        }
                        changed();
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
        self.heard
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .streams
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
    use anyway_stream::proto::sdp::Sdp;
    use std::net::IpAddr;

    fn desk(group: u8) -> StreamInfo {
        let text = format!(
            "v=0\r\no=- 7 1 IN IP4 192.0.2.5\r\ns=Desk\r\nt=0 0\r\nm=audio 5004 RTP/AVP 97\r\n\
             c=IN IP4 239.69.7.{group}/32\r\na=rtpmap:97 L24/48000/2\r\na=ptime:1\r\n"
        );
        Sdp::parse(&text).unwrap().streams().remove(0)
    }

    #[test]
    fn what_another_host_says_of_a_stream_gives_way_to_its_own_word() {
        let origin = IpAddr::from([192, 0, 2, 5]);
        let own = SessionKey::Sap {
            origin,
            session_id: 7,
        };
        let by = SessionKey::SapBy {
            origin,
            session_id: 7,
            sender: IpAddr::from([192, 0, 2, 66]),
        };
        for own_first in [true, false] {
            let mut held = BTreeMap::new();
            let mut both = [(own.clone(), desk(1)), (by.clone(), desk(6))];
            if !own_first {
                both.reverse();
            }
            for (key, stream) in both {
                take(&mut held, key, stream);
                assert_eq!(held.len(), 1);
            }
            assert_eq!(held.into_values().next(), Some((own.clone(), desk(1))));
        }
        let mut held = BTreeMap::new();
        take(&mut held, by, desk(6));
        assert_eq!(held.len(), 1, "a gateway's alone is heard");
    }
}

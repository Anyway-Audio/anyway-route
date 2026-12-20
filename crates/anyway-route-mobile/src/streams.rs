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
                                        h.streams.insert(key_of(&stream), (key, stream));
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

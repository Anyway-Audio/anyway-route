// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

//! The streams on the network: what SAP announces (multicast on the phone's interface; no
//! multicast DNS, so RAVENNA sessions only come through the engines), and what every engine
//! says it sees (StreamsSeen) or sends.
//!
//! A stream's id is its destination and name ([`model::stream_key`]): the routing page keys
//! streams the same way, and the engines route by name.

use std::collections::BTreeMap;
use std::net::Ipv4Addr;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::thread::JoinHandle;

use anyway_route::discover::{Discover, SapOnly};
use anyway_stream::browse::{SessionKey, StreamEvent};
use anyway_stream::proto::pcm::Encoding;
use anyway_stream::proto::sdp::{Sdp, StreamInfo};

use crate::api::StreamRow;
use crate::model::{self, Device};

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

/// The key of a stream as SAP describes it.
pub fn key_of(s: &StreamInfo) -> String {
    model::stream_key(&s.name, &format!("{}:{}", s.destination, s.port))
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

/// "L24 48 kHz", "L16 44.1 kHz".
pub fn format_of(encoding: &str, rate: u32) -> String {
    if encoding.is_empty() || rate == 0 {
        return String::new();
    }
    let khz = f64::from(rate) / 1000.0;
    format!("{encoding} {khz} kHz")
}

/// Every stream: those the engines know (in the routing page's order), then those only SAP
/// announces, by name.
pub fn rows(devices: &[Device], heard: &BTreeMap<String, StreamInfo>) -> Vec<StreamRow> {
    let engines = model::engines(devices);
    let routing = model::routing(&engines);
    let mut out: Vec<StreamRow> = routing
        .streams
        .iter()
        .filter(|s| !s.missing)
        .map(|s| {
            let sap = heard.get(&s.key);
            StreamRow {
                id: s.key.clone(),
                name: s.name.clone(),
                origin: if s.origin.is_empty() {
                    sap.map(|x| x.origin.to_string()).unwrap_or_default()
                } else {
                    s.origin.clone()
                },
                format: match sap {
                    Some(x) => format_of(x.encoding.name(), x.sample_rate),
                    None => format_of(&s.encoding, s.sample_rate),
                },
                channels: s.channels.or(sap.map(|x| x.channels)).unwrap_or_default(),
            }
        })
        .collect();
    let mut only_sap: Vec<StreamRow> = heard
        .iter()
        .filter(|(k, _)| !out.iter().any(|r| &r.id == *k))
        .map(|(k, s)| StreamRow {
            id: k.clone(),
            name: s.name.clone(),
            origin: s.origin.to_string(),
            format: format_of(s.encoding.name(), s.sample_rate),
            channels: s.channels,
        })
        .collect();
    only_sap.sort_by(|a, b| a.name.cmp(&b.name).then(a.id.cmp(&b.id)));
    out.extend(only_sap);
    out
}

/// The description to receive stream `id` by: SAP's when it is announced, else one made from
/// what an engine says of it (StreamsSeen), with the encoding's own payload type and the
/// sender's own clock.
pub fn description(
    devices: &[Device],
    heard: &BTreeMap<String, StreamInfo>,
    id: &str,
) -> Option<StreamInfo> {
    if let Some(s) = heard.get(id) {
        return Some(s.clone());
    }
    let seen = devices
        .iter()
        .flat_map(|d| d.streams_seen.iter())
        .find(|s| model::stream_key(&s.name, &s.destination) == id)?;
    let (group, port) = seen.destination.rsplit_once(':')?;
    let group: Ipv4Addr = group.parse().ok()?;
    let port: u16 = port.parse().ok()?;
    let encoding = Encoding::from_name(&seen.encoding)?;
    let origin: Ipv4Addr = seen.origin.parse().unwrap_or(Ipv4Addr::UNSPECIFIED);
    let pt = encoding.default_payload_type();
    let ptime_ms = seen.packet_time_us as f64 / 1000.0;
    let sdp = format!(
        "v=0\r\no=- {sid} 0 IN IP4 {origin}\r\ns={name}\r\nc=IN IP4 {group}/32\r\nt=0 0\r\n\
         m=audio {port} RTP/AVP {pt}\r\na=rtpmap:{pt} {enc}/{rate}/{ch}\r\na=ptime:{ptime_ms}\r\n\
         a=ts-refclk:local\r\na=mediaclk:direct=0\r\n",
        sid = seen.session_id,
        name = seen.name,
        enc = encoding.name(),
        rate = seen.sample_rate,
        ch = seen.channels,
    );
    Sdp::parse(&sdp).ok()?.streams().into_iter().next()
}

#[cfg(test)]
mod tests {
    use super::*;
    use anyway_control_face::wire::StreamSeenEntry;

    #[test]
    fn a_stream_an_engine_sees_has_a_description_made_for_it() {
        let d = Device {
            streams_seen: vec![StreamSeenEntry {
                name: "Desk".into(),
                origin: "192.0.2.20".into(),
                session_id: 7,
                host: "192.0.2.20".into(),
                destination: "239.69.0.1:5004".into(),
                channels: 2,
                encoding: "L24".into(),
                sample_rate: 48_000,
                packet_time_us: 1000,
                own: false,
            }],
            ..Device::default()
        };
        let id = model::stream_key("Desk", "239.69.0.1:5004");
        let s = description(std::slice::from_ref(&d), &BTreeMap::new(), &id).unwrap();
        assert_eq!(s.name, "Desk");
        assert_eq!(s.destination, Ipv4Addr::new(239, 69, 0, 1));
        assert_eq!((s.port, s.channels, s.sample_rate), (5004, 2, 48_000));
        assert_eq!(s.frames_per_packet, 48);
        assert_eq!(key_of(&s), id);
        assert!(description(&[d], &BTreeMap::new(), "nothing").is_none());
        assert_eq!(format_of("L24", 44_100), "L24 44.1 kHz");
        assert_eq!(format_of("L24", 48_000), "L24 48 kHz");
    }
}

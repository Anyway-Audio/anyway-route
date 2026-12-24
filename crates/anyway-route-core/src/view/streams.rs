// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

//! The streams on the network, from what every engine says it sees (StreamsSeen) or sends, and
//! what SAP announces where the controller hears it. No I/O: the controller gives what it heard.
//!
//! A stream's id is its destination and name ([`super::stream_key`]): the routing page keys
//! streams the same way, and the engines route by name.

use std::collections::BTreeMap;
use std::net::Ipv4Addr;

use anyway_control_device::model::OcaMediaStreamCastMode;
use anyway_stream_proto::pcm::Encoding;
use anyway_stream_proto::sdp::{Sdp, StreamInfo};

use super::{Device, StreamRow};
use crate::view as model;

/// The key of a stream as SAP describes it.
pub fn key_of(s: &StreamInfo) -> String {
    model::stream_key(&s.name, &format!("{}:{}", s.destination, s.port))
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
/// announces, by name. A send to a phone (unicast, made for one listener) is left out. A send of
/// an engine that no longer answers, and a stream the engines see from such an engine's host,
/// is `stale`; a send switched off is `off`. A stream the phone hears announced is neither.
pub fn rows(devices: &[Device], heard: &BTreeMap<String, StreamInfo>) -> Vec<StreamRow> {
    let engines = model::engines(devices);
    let routing = model::routing(&engines);
    // The engines that no longer answer, by host: what is seen from there is theirs.
    let gone_hosts: Vec<&str> = engines
        .iter()
        .filter(|e| !e.reachable)
        .map(|e| model::address_host(&e.id))
        .collect();
    let mut out: Vec<StreamRow> = routing
        .streams
        .iter()
        .filter(|s| !s.missing)
        .filter_map(|s| {
            let sap = heard.get(&s.key);
            let (stale, off) = match s.send_of.map(|i| engines[i]) {
                _ if sap.is_some() => (false, false),
                Some(e) => {
                    let send = model::sends_of(e)
                        .into_iter()
                        .find(|x| model::stream_key(&x.name, &x.destination) == s.key);
                    let to_phone = send.as_ref().is_some_and(|x| {
                        e.endpoints.iter().flatten().any(|ep| {
                            ep.id_internal == x.id
                                && ep.stream_cast_mode == OcaMediaStreamCastMode::Unicast
                        })
                    });
                    if to_phone {
                        return None;
                    }
                    (
                        !e.reachable,
                        // Switched off, or held over its device's limit: not sent.
                        e.reachable && send.is_some_and(|x| matches!(x.fine, Some(0 | 12))),
                    )
                }
                None => (gone_hosts.contains(&s.origin.as_str()), false),
            };
            Some(StreamRow {
                id: s.key.clone(),
                name: s.name.clone(),
                display_name: model::display_name(&s.name),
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
                stale,
                off,
            })
        })
        .collect();
    let mut only_sap: Vec<StreamRow> = heard
        .iter()
        .filter(|(k, _)| !out.iter().any(|r| &r.id == *k))
        .map(|(k, s)| StreamRow {
            id: k.clone(),
            name: s.name.clone(),
            display_name: model::display_name(&s.name),
            origin: s.origin.to_string(),
            format: format_of(s.encoding.name(), s.sample_rate),
            channels: s.channels,
            stale: false,
            off: false,
        })
        .collect();
    super::sort_with(&mut only_sap, |a, b| {
        model::name_order(&a.display_name, &b.display_name).then(a.id.cmp(&b.id))
    });
    out.extend(only_sap);
    out
}

/// Whether stream `id` of `rows` is being sent, as far as the controller can tell: listed,
/// neither stale nor off. One that is not and is not heard is not sent, not lost on the way.
pub fn is_sent(rows: &[StreamRow], id: &str) -> bool {
    rows.iter().any(|r| r.id == id && !r.stale && !r.off)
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

    fn seen(name: &str, destination: &str) -> Device {
        Device {
            streams_seen: vec![StreamSeenEntry {
                name: name.into(),
                origin: "192.0.2.20".into(),
                session_id: 7,
                host: "192.0.2.20".into(),
                destination: destination.into(),
                channels: 2,
                encoding: "L24".into(),
                sample_rate: 48_000,
                packet_time_us: 1000,
                own: false,
            }],
            ..Device::default()
        }
    }

    /// Heard over SAP only (as the phone hears them), from the descriptions made for them.
    fn heard(streams: &[(&str, &str)]) -> BTreeMap<String, StreamInfo> {
        streams
            .iter()
            .map(|(name, destination)| {
                let d = seen(name, destination);
                let id = model::stream_key(name, destination);
                (
                    id.clone(),
                    description(&[d], &BTreeMap::new(), &id).unwrap(),
                )
            })
            .collect()
    }

    #[test]
    fn streams_only_sap_announces_are_ordered_like_devices_and_named_when_blank() {
        let heard = heard(&[
            ("Beta", "239.69.0.2:5004"),
            ("alpha", "239.69.0.1:5004"),
            ("", "239.69.0.3:5004"),
        ]);
        let rows = rows(&[], &heard);
        let shown: Vec<&str> = rows.iter().map(|r| r.display_name.as_str()).collect();
        assert_eq!(shown, ["(no name)", "alpha", "Beta"]);
        assert_eq!(rows[0].name, "");
    }

    #[test]
    fn a_stream_an_engine_knows_with_a_blank_name_says_no_name() {
        let mut d = seen("   ", "239.69.0.4:5004");
        d.id = "192.0.2.1:65000".into();
        d.engine = Some(true);
        d.reachable = true;
        d.name = "Engine".into();
        let rows = rows(&[d], &BTreeMap::new());
        let row = rows
            .iter()
            .find(|r| r.name == "   ")
            .expect("the engine's stream is listed");
        assert_eq!(row.display_name, "(no name)");
    }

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
    /// An engine with send `id` named `name` to `destination`, in state `fine` (0: switched
    /// off, 1: sending).
    fn sending(id: &str, name: &str, destination: &str, fine: u8) -> Device {
        use anyway_control_device::model::{OcaIODirection, OcaMultiMap};
        let mut e = model::new_subscription(name, Vec::new(), 0);
        e.id_internal = 1;
        e.direction = OcaIODirection::Output;
        e.user_label = name.into();
        e.channel_map = OcaMultiMap(vec![model::from_input(1, 1), model::from_input(2, 2)]);
        Device {
            id: id.into(),
            reachable: true,
            engine: Some(true),
            name: "Engine".into(),
            endpoints: Some(vec![e]),
            send_states: vec![anyway_control_face::wire::SendStateEntry {
                endpoint: 1,
                fine,
                flags: 0,
                name: name.into(),
                uid: String::new(),
                destination: destination.into(),
                sent: 0,
            }],
            ..Device::default()
        }
    }

    fn row<'a>(rows: &'a [StreamRow], name: &str) -> Option<&'a StreamRow> {
        rows.iter().find(|r| r.name == name)
    }

    #[test]
    fn a_send_of_an_engine_that_answers_is_listed_live() {
        let d = sending("192.0.2.1:65000", "Desk", "239.69.0.1:5004", 1);
        let rows = rows(&[d], &BTreeMap::new());
        let r = row(&rows, "Desk").expect("listed");
        assert!(!r.stale && !r.off, "{r:?}");
    }

    #[test]
    fn a_send_of_an_engine_that_no_longer_answers_is_stale() {
        let mut d = sending("192.0.2.1:65000", "Desk", "239.69.0.1:5004", 1);
        d.reachable = false;
        let rows = rows(&[d], &BTreeMap::new());
        assert!(row(&rows, "Desk").expect("listed").stale);
    }

    #[test]
    fn a_switched_off_send_is_listed_off_not_stale() {
        let d = sending("192.0.2.1:65000", "Desk", "239.69.0.1:5004", 0);
        let rows = rows(&[d], &BTreeMap::new());
        let r = row(&rows, "Desk").expect("listed");
        assert!(r.off && !r.stale, "{r:?}");
    }

    #[test]
    fn a_send_to_a_phone_is_not_listed() {
        use anyway_control_device::model::OcaMediaStreamCastMode;
        let mut d = sending(
            "192.0.2.1:65000",
            "Desk (phone 50000)",
            "192.0.2.9:50000",
            1,
        );
        d.endpoints.as_mut().unwrap()[0].stream_cast_mode = OcaMediaStreamCastMode::Unicast;
        let rows = rows(&[d], &BTreeMap::new());
        assert!(row(&rows, "Desk (phone 50000)").is_none(), "{rows:?}");
    }

    #[test]
    fn a_stream_seen_from_an_engine_that_no_longer_answers_is_stale() {
        let mut gone = sending("192.0.2.20:65100", "Other", "239.69.0.9:5004", 1);
        gone.reachable = false;
        let mut watcher = seen("Gone engine's", "239.69.0.2:5004");
        watcher.id = "192.0.2.1:65000".into();
        watcher.engine = Some(true);
        watcher.reachable = true;
        let rows = rows(&[gone, watcher], &BTreeMap::new());
        // seen() gives the stream the origin 192.0.2.20, the gone engine's host.
        assert!(row(&rows, "Gone engine's").expect("listed").stale);
    }

    #[test]
    fn a_stream_seen_from_any_other_sender_is_live() {
        let mut watcher = seen("Dante", "239.69.0.2:5004");
        watcher.id = "192.0.2.1:65000".into();
        watcher.engine = Some(true);
        watcher.reachable = true;
        let rows = rows(&[watcher], &BTreeMap::new());
        let r = row(&rows, "Dante").expect("listed");
        assert!(!r.stale && !r.off, "{r:?}");
    }

    #[test]
    fn a_stream_the_phone_hears_announced_is_live_whatever_the_engines_say() {
        let mut d = sending("192.0.2.1:65000", "Desk", "239.69.0.1:5004", 1);
        d.reachable = false;
        let heard = heard(&[("Desk", "239.69.0.1:5004")]);
        let rows = rows(&[d], &heard);
        let r = row(&rows, "Desk").expect("listed");
        assert!(!r.stale && !r.off, "{r:?}");
        assert!(is_sent(&rows, &r.id));
    }

    #[test]
    fn only_a_live_stream_is_sent() {
        let on = sending("192.0.2.1:65000", "On", "239.69.0.1:5004", 1);
        let off = sending("192.0.2.2:65000", "Off", "239.69.0.2:5004", 0);
        let mut gone = sending("192.0.2.3:65000", "Gone", "239.69.0.3:5004", 1);
        gone.reachable = false;
        let rows = rows(&[on, off, gone], &BTreeMap::new());
        let sent = |n: &str| is_sent(&rows, &row(&rows, n).unwrap().id);
        assert!(sent("On"));
        assert!(!sent("Off"));
        assert!(!sent("Gone"));
        assert!(!is_sent(&rows, "nothing"));
    }
}

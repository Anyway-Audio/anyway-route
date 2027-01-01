// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

//! A stream's description (SDP) pasted by a person, for a stream that no engine finds: a subscription
//! of one engine with that description and no outputs, which AddEndpoint takes as it is. The stream
//! is then a Send row, and routed as any other.
//!
//! The text comes from a stranger. Its length is looked at first; then it is read by the reader that
//! the engine's own descriptions go through ([`Sdp`], fuzzed), and a refusal names the line.

use std::net::Ipv4Addr;

use anyway_control_device::model::OcaMediaStreamEndpoint;
use anyway_control_face::adaptation::{self, sendable_group, sendable_port, Adaptation};
use anyway_stream_proto::pcm::Encoding;
use anyway_stream_proto::sdp::{
    ring_bytes, Attribute, Media, Sdp, MAX_RING_BYTES, MAX_SAMPLE_RATE,
};

use super::{
    address_host, display_name, name_problem, new_subscription, readable, unsafe_in_a_name,
};
use super::{subscriptions_of, Device, MAX_STREAM_CHANNEL};
use crate::patch::MAX_SDP;

/// The number, from 1, of the first line from line `from` on that begins so; 0 for none.
fn line_of(text: &str, from: usize, begins: &str) -> usize {
    let mut all = text.lines().zip(1..).skip(from.saturating_sub(1));
    all.find(|(l, _)| l.starts_with(begins)).map_or(0, |x| x.1)
}

/// "line 4: " and why, which is the two together; with no line, why alone.
#[inline(never)]
fn at(line: usize, a: &str, b: &str) -> String {
    match line {
        0 => [a, b].concat(),
        n => ["line ", &n.to_string(), ": ", a, b].concat(),
    }
}

/// The first line that the reader refuses, and its words.
fn refused(text: &str) -> Option<String> {
    // With these before it, a part of a description lacks nothing: what is refused is its last line.
    let mut part = "v=0\no=- 0 0 IN IP4 0.0.0.0\n".to_string();
    for (n, line) in text.lines().enumerate() {
        part.push_str(line);
        part.push('\n');
        if let Err(e) = Sdp::parse(&part) {
            return Some(at(n + 1, &e.0, ""));
        }
    }
    None
}

/// The subscription of engine `d` that `text` becomes, and what is said of it: its name, channels and
/// address. Or why there is none, which quotes no more of the text than a line of a screen holds, and
/// nothing that could break or turn that line.
pub fn pasted(d: &Device, text: &str) -> Result<(OcaMediaStreamEndpoint, String), String> {
    let safe = |c: char| if unsafe_in_a_name(c) { '\u{fffd}' } else { c };
    read(d, text).map_err(|why| why.chars().take(160).map(safe).collect())
}

/// What is taken of a stream that an engine reads: its channels and its address, or why it is not to be
/// received.
type Taken = Result<(u16, String), String>;

/// `media` of `sdp`, whose line is `line` (an error: not read, so that the next is), as [`Sdp::streams`] and the engine take it (a test holds the
/// two together: that one reads clocks and packet times too, which weigh more than this screen).
fn taken(d: &Device, sdp: &Sdp, media: &Media, text: &str, line: usize) -> Result<Taken, String> {
    let format = line_of(text, line, "a=rtpmap:");
    let value = media.attributes.iter().find(|a| a.name == "rtpmap");
    let Some(value) = value.and_then(|a| a.value.as_deref()) else {
        return Err(at(line, "missing a=rtpmap line", ""));
    };
    let read = || {
        let (payload, format) = value.split_once(' ')?;
        let payload: u8 = payload.parse().ok()?;
        let mut parts = format.trim().split('/');
        let encoding = parts.next()?;
        let rate: u32 = parts.next()?.parse().ok()?;
        let channels: u16 = parts.next().map_or(Some(1), |c| c.parse().ok())?;
        let its = media.formats.first()?.parse() == Ok(payload);
        (its && rate > 0 && channels > 0).then_some((encoding, rate, channels))
    };
    let Some((encoding, rate, channels)) = read() else {
        return Err(at(format, "format not read: ", value));
    };
    if Encoding::from_name(encoding).is_none() {
        return Err(at(format, "encoding not read: ", encoding));
    }
    let mut all = media.attributes.iter().chain(&sdp.attributes);
    let key = |a: &Attribute| {
        ["crypto", "key-mgmt"]
            .iter()
            .any(|k| a.name.eq_ignore_ascii_case(k))
    };
    if !media.protocol.eq_ignore_ascii_case("RTP/AVP") {
        return Err(at(line, "profile not read: ", &media.protocol));
    }
    if all.any(key) {
        return Err(at(line, "encrypted stream", ""));
    }
    if rate > MAX_SAMPLE_RATE || ring_bytes(rate, channels) > MAX_RING_BYTES {
        return Err(at(format, "sample rate too high", ""));
    }
    let Some(c) = media.connection.or(sdp.connection) else {
        return Err(at(line, "missing c= line", ""));
    };
    if channels > MAX_STREAM_CHANNEL {
        let n = channels.to_string();
        return Ok(Err(at(format, &n, " channels, at most 64")));
    }
    let to = c.address.to_string();
    // A stream to one address is this engine's only at its own, where the page knows that.
    let here = address_host(&d.id).parse::<Ipv4Addr>().ok();
    let other = here.is_some_and(|h| !h.is_loopback() && h != c.address);
    let why = match c.address.is_multicast() {
        true if !sendable_group(c.address) => ": reserved multicast address",
        false if other => ": neither multicast nor this device",
        _ => "",
    };
    if !why.is_empty() {
        let own = media.connection.map_or(0, |_| line_of(text, line, "c="));
        let its = if own > 0 { own } else { line_of(text, 1, "c=") };
        return Ok(Err(at(its, &to, why)));
    }
    let port = media.port.to_string();
    if !sendable_port(media.port) {
        return Ok(Err(at(line, &port, ": reserved port")));
    }
    Ok(Ok((channels, [&to, ":", &port].concat())))
}

fn read(d: &Device, text: &str) -> Result<(OcaMediaStreamEndpoint, String), String> {
    readable(d)?;
    let text = text.trim_end();
    if text.is_empty() {
        return Err("no text".into());
    }
    // (As it is kept: each line ends in two.)
    if text.len() + text.lines().count() + 1 > MAX_SDP {
        return Err(at(0, &MAX_SDP.to_string(), " bytes at most"));
    }
    let sdp = match Sdp::parse(text) {
        Ok(sdp) => sdp,
        Err(e) => return Err(refused(text).unwrap_or(e.0)),
    };
    let named = line_of(text, 1, "s=");
    if named == 0 {
        return Err("missing s= line".into());
    }
    if let Some(why) = name_problem(&sdp.name) {
        return Err(at(named, why, ""));
    }
    // The first that an engine can take, as it does; else why the first is none.
    let (mut line, mut found) = (0, Err("missing m=audio line".to_string()));
    for (n, m) in sdp.media.iter().enumerate() {
        line = line_of(text, line + 1, "m=");
        if m.kind == "audio" && found.is_err() {
            let its = taken(d, &sdp, m, text, line);
            if its.is_ok() || sdp.media[..n].iter().all(|m| m.kind != "audio") {
                found = its;
            }
        }
    }
    let (channels, to) = found??;
    // An engine takes a stream by its name, and the matrix draws it by that.
    let name = display_name(&sdp.name);
    let known = d.streams_seen.iter().any(|x| x.name == sdp.name);
    if known || subscriptions_of(d).iter().any(|x| x.name == sdp.name) {
        return Err(at(named, &name, " is already known"));
    }
    let mut e = new_subscription(&sdp.name, Vec::new(), 0);
    let lines: Vec<&str> = text.lines().filter(|l| !l.is_empty()).collect();
    e.adaptation_data = adaptation::write(&Adaptation {
        name: sdp.name,
        identity: None,
        sdp: Some(lines.join("\r\n") + "\r\n"),
    });
    let n = channels.to_string();
    let said = [&name, ", ", &n, " ch, ", &to].concat();
    Ok((e, said))
}

#[cfg(test)]
mod tests {
    use super::super::fixtures::{engine, out, seeing};
    use super::super::matrix::{matrix, MatrixOptions};
    use super::super::status::{player_status, StatusKind};
    use super::super::{parse_adaptation, route_plan, to_output, Call, StateEntry};
    use super::*;

    const TEXT: &str = "v=0\no=- 1 1 IN IP4 192.0.2.50\ns=Stagebox A\nc=IN IP4 239.69.10.20/32\nt=0 0\nm=audio 5004 RTP/AVP 97\na=rtpmap:97 L24/48000/8\na=ptime:1\n";

    fn console() -> Device {
        let mut d = engine("ws://192.0.2.10:8080/", "Console");
        d.ports = Some(vec![out(1), out(2)]);
        d
    }
    fn why(text: &str) -> String {
        pasted(&console(), text).expect_err(text)
    }

    #[test]
    fn a_description_becomes_a_subscription_with_it_and_no_outputs() {
        let (e, said) = pasted(&console(), TEXT).unwrap();
        assert_eq!(said, "Stagebox A, 8 ch, 239.69.10.20:5004");
        assert!(e.channel_map.0.is_empty());
        let named = parse_adaptation(&e.adaptation_data).unwrap();
        assert_eq!(named.name, "Stagebox A");
        assert_eq!(named.destination, "239.69.10.20:5004");
        // Kept as the reader of the engine has it, whatever ends its lines and stands around it.
        let other = ["\r\n\n", &TEXT.replace('\n', "\r\n\r\n")].concat();
        assert_eq!(pasted(&console(), &other).unwrap().0, e);
        let kept = String::from_utf8(e.adaptation_data).unwrap();
        let (_, kept) = kept.split_once("\n\n").unwrap();
        assert_eq!(Sdp::parse(kept), Sdp::parse(TEXT));
    }

    #[test]
    fn a_stream_pasted_has_all_its_rows_and_its_route_is_the_subscription() {
        let (mut e, _) = pasted(&console(), TEXT).unwrap();
        e.id_internal = 4;
        let mut d = console();
        d.endpoints = Some(vec![e]);
        let m = matrix(std::slice::from_ref(&d), &MatrixOptions::default());
        let rows = m.sends.iter().flat_map(|l| &l.devices);
        let group = rows.flat_map(|x| &x.groups).next().unwrap();
        assert_eq!(
            (group.name.as_str(), group.channels.len()),
            ("Stagebox A", 8)
        );
        let calls = route_plan(&d, ("Stagebox A", ""), 7, 2, true).unwrap();
        assert!(
            matches!(&calls[..], [Call::SetMap { id: 4, map, .. }] if map.len() == 1),
            "{calls:?}"
        );
    }

    /// Nobody announces it, and it was added on purpose: a heading of its own, no fault while its
    /// packets come or nothing is asked of it, and its last route leaves it there.
    #[test]
    fn a_stream_pasted_is_no_lost_one_and_stays_when_its_last_route_goes() {
        let (mut e, _) = pasted(&console(), TEXT).unwrap();
        e.id_internal = 4;
        let seen = |fine: u8, map: &[u16], e: &OcaMediaStreamEndpoint| {
            let mut d = console();
            let mut e = e.clone();
            e.channel_map.0 = map.iter().map(|o| to_output(1, *o)).collect();
            d.endpoints = Some(vec![e]);
            d.states = vec![StateEntry {
                endpoint: 4,
                fine,
                name: "Stagebox A".into(),
                ..StateEntry::default()
            }];
            d
        };
        let row = |d: &Device| {
            let m = matrix(std::slice::from_ref(d), &MatrixOptions::default());
            let mut all = m.sends.iter().flat_map(|l| &l.devices);
            let its = all.find(|x| !x.groups.is_empty()).unwrap();
            (its.name.clone(), its.groups[0].missing)
        };
        let under = |missing| ("Added by description".to_string(), missing);
        assert_eq!(row(&seen(7, &[], &e)), under(false), "no outputs");
        assert_eq!(row(&seen(3, &[1], &e)), under(false), "it plays");
        assert_eq!(row(&seen(1, &[1], &e)), under(true), "nothing comes");
        let d = seen(7, &[], &e);
        let status = player_status(&d, subscriptions_of(&d).first());
        assert_eq!(
            (status.kind, status.words.as_str()),
            (StatusKind::Silent, "No outputs")
        );
        let off = |d: &Device| route_plan(d, ("Stagebox A", ""), 1, 1, false).unwrap();
        let calls = off(&seen(3, &[1], &e));
        assert!(
            matches!(&calls[..], [Call::SetMap { id: 4, map, .. }] if map.is_empty()),
            "{calls:?}"
        );
        // Once announced, its identity stands beside it: lost, it is not found; off, it goes.
        let text = String::from_utf8(e.adaptation_data.clone()).unwrap();
        let mut known = adaptation::parse(text.as_bytes()).unwrap();
        known.identity = Some("00-1d-c1-ff-fe-00-00-01".into());
        e.adaptation_data = adaptation::write(&known);
        let d = seen(3, &[1], &e);
        assert_eq!(row(&d), ("Not found".to_string(), true));
        assert!(matches!(&off(&d)[..], [Call::Delete { id: 4 }]));
    }

    #[test]
    fn a_refusal_names_the_line() {
        let with = |from: &str, to: &str| why(&TEXT.replace(from, to));
        assert_eq!(why(" \n "), "no text");
        assert_eq!(
            why(&["v=0\n", &"a=x\n".repeat(2000)].concat()),
            "4096 bytes at most"
        );
        assert!(why("hello").starts_with("line 1: line without `=`"));
        assert!(with("o=- 1 1 IN IP4 192.0.2.50", "o=- 1").starts_with("line 2: origin"));
        assert!(with("239.69.10.20/32", "nowhere").starts_with("line 4: "));
        assert!(with("m=audio 5004", "m=audio x").starts_with("line 6: bad media port"));
        assert_eq!(with("v=0\n", ""), "missing v= line");
        assert_eq!(with("s=Stagebox A\n", ""), "missing s= line");
        assert_eq!(
            with("s=Stagebox A", "s= "),
            "line 3: the stream has no name"
        );
        assert_eq!(with("m=audio", "m=video"), "missing m=audio line");
        assert_eq!(
            with("a=rtpmap:97 L24/48000/8\n", ""),
            "line 6: missing a=rtpmap line"
        );
        assert_eq!(
            with("c=IN IP4 239.69.10.20/32\n", ""),
            "line 5: missing c= line"
        );
        assert_eq!(with("L24", "opus"), "line 7: encoding not read: opus");
        assert_eq!(
            with("RTP/AVP", "RTP/SAVP"),
            "line 6: profile not read: RTP/SAVP"
        );
        assert_eq!(
            with("a=ptime:1", "a=crypto:1 x"),
            "line 6: encrypted stream"
        );
        assert_eq!(with("/48000/", "/768000/"), "line 7: sample rate too high");
        assert_eq!(
            with("/48000/8", "/48000/65"),
            "line 7: 65 channels, at most 64"
        );
        assert_eq!(
            with("239.69.10.20", "224.0.1.129"),
            "line 4: 224.0.1.129: reserved multicast address"
        );
        assert_eq!(
            with("239.69.10.20", "192.0.2.99"),
            "line 4: 192.0.2.99: neither multicast nor this device"
        );
        assert_eq!(with("5004", "319"), "line 6: 319: reserved port");
    }

    #[test]
    fn a_name_the_engine_knows_is_not_taken_twice() {
        let d = seeing(console(), "Stagebox A", "192.0.2.50");
        let known = "line 3: Stagebox A is already known";
        assert_eq!(pasted(&d, TEXT).unwrap_err(), known);
        let mut d = console();
        d.endpoints = Some(vec![pasted(&d, TEXT).unwrap().0]);
        assert_eq!(pasted(&d, TEXT).unwrap_err(), known);
    }

    #[test]
    fn no_text_from_a_stranger_stands_in_a_refusal_as_it_is() {
        let long = ["v=0\n\u{202e}\u{7}", &"x".repeat(3000)].concat();
        let said = why(&long);
        assert!(
            said.starts_with("line 2: ") && said.chars().count() <= 160,
            "{said}"
        );
        assert!(!said.contains(['\u{202e}', '\u{7}']), "{said}");
    }

    /// What is taken here the engine's own reader takes too, and alike: else a stream would be added
    /// that the engine never receives, without a word.
    #[test]
    fn what_is_taken_is_what_the_engine_reads() {
        let two = [
            TEXT,
            "m=video 5010 RTP/AVP 98\na=rtpmap:98 raw/90000\nm=audio 5006 RTP/AVP 98\nc=IN IP4 239.69.10.21/32\na=rtpmap:98 L16/96000\n",
        ]
        .concat();
        // The first audio is none an engine takes: the second is.
        let second = two.replace("97 L24", "97 opus");
        assert!(pasted(&console(), &second)
            .unwrap()
            .1
            .ends_with("1 ch, 239.69.10.21:5006"));
        let mut read = 0;
        for text in [TEXT, &two, &second] {
            for n in 0..=text.len() {
                let end = (n + 1).min(text.len());
                let turned = ["", "=", "\n", "\u{0}", "/", "9", " ", "é", "a=x\n"];
                for turned in turned.map(|t| [&text[..n], t, &text[end..]].concat()) {
                    let Ok((e, said)) = pasted(&console(), &turned) else {
                        continue;
                    };
                    let kept = String::from_utf8(e.adaptation_data).unwrap();
                    let (_, kept) = kept.split_once("\n\n").unwrap();
                    let all = Sdp::parse(kept).unwrap().streams();
                    let s = &all[0];
                    let to = [&s.destination.to_string(), ":", &s.port.to_string()].concat();
                    assert_eq!(
                        said,
                        [&s.name, ", ", &s.channels.to_string(), " ch, ", &to].concat()
                    );
                    read += 1;
                }
            }
        }
        assert!(read > 1000, "{read}");
    }
}

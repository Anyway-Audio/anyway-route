// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

//! A Dante device to be received, in steps: what to set once in Dante Controller, then its route.
//!
//! **A step is done only by what an engine reports:** the device found (DNS-SD), its AES67 flow
//! announced from its own address, a route of that flow playing. That AES67 mode is on, or that the
//! device was restarted, no engine can see, and it is said so, also once a flow is there: a flow
//! says that they are no longer in the way, not that anybody looked.
//!
//! The places in Dante Controller are named as it has them, in English alone, and as
//! [`super::blocks`] and docs/getting-started/first-route.md do.

use anyway_control_face::numbers::caps;

use super::matrix::{row_key, Matrix};
use super::status::StatusKind;
use super::trace::push_once as once;
use super::{address_host, display_name, sends_of, Device};

/// How a step stands.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mark {
    /// Nothing can see it.
    Unseen,
    /// Seen.
    Done,
    /// To be done: it would be seen.
    Open,
    /// Done, and not as it should be.
    Fault,
}

/// What to do, a line a step: where, what, its value and a remark, with tabs between; "{" stands for the
/// device's name.
const TO_DO: &str = "Network\tDante device\t{\t
Device View, AES67 Config\tAES67 Mode\tEnabled\t(on some devices: RTP Config)
Device View\tDevice restart\tIf asked\t
Routing, Device, Create Multicast Flow\t{, AES67 Flow, its channels\tCreate\t
Matrix\tSend {, Receive any output\tRoute\t";

const UNSEEN: &str = "Not visible from here";

/// How each step of [`TO_DO`] stands, and what an engine says of it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Steps {
    pub name: String,
    pub all: [(Mark, String); 5],
}

/// The steps for the Dante device at address `host`; none where no engine ever found one there.
pub fn steps(m: &Matrix, devices: &[Device], host: &str) -> Option<Steps> {
    let mut name = None;
    let mut found_by = Vec::new();
    for d in devices.iter().filter(|d| d.is_engine()) {
        let mut its = d
            .devices_found
            .iter()
            .filter(|f| (f.caps >> caps::DANTE_FOUND) & 1 == 1 && address_host(&f.address) == host);
        if let Some(f) = its.next() {
            name.get_or_insert(display_name(&f.name));
            // What an engine out of reach once said is no word on now.
            if d.reachable {
                once(&mut found_by, &display_name(&d.shown_name()));
            }
        }
    }
    let name = name?;
    let found = match found_by.is_empty() {
        true => (Mark::Open, "Not found now".to_string()),
        false => (Mark::Done, ["Found by ", &found_by.join(", ")].concat()),
    };
    let (sent, played) = match flow(devices, host) {
        None => (
            (
                Mark::Open,
                "No AES67 flow announced; takes up to 60 s".into(),
            ),
            (Mark::Open, "After the flow".into()),
        ),
        Some(f) => ((Mark::Done, f.words()), route(m, devices, &f)),
    };
    let unseen = || (Mark::Unseen, UNSEEN.to_string());
    Some(Steps {
        name,
        all: [found, unseen(), unseen(), sent, played],
    })
}

/// The flows announced from a Dante device's address.
struct Flow {
    /// Name, destination and channels of each.
    streams: Vec<(String, String, u16)>,
    seen_by: Vec<String>,
}

impl Flow {
    /// "AVIO-1 : 2, 2 ch, 239.69.1.2:5004; seen by Console".
    fn words(&self) -> String {
        let (name, to, channels) = &self.streams[0];
        let more = match self.streams.len() {
            1 => String::new(),
            n => [" and ", &(n - 1).to_string(), " more"].concat(),
        };
        let (name, n) = (display_name(name), channels.to_string());
        let by = self.seen_by.join(", ");
        [&name, ", ", &n, " ch, ", to, &more, "; seen by ", &by].concat()
    }
}

/// What the engines in reach hear announced from `host`, but for what an engine sends: one can run on
/// the computer of a Dante card, at its address.
fn flow(devices: &[Device], host: &str) -> Option<Flow> {
    let mut out = Flow {
        streams: Vec::new(),
        seen_by: Vec::new(),
    };
    let sent_here = |name: &str, to: &str| {
        devices.iter().any(|d| {
            let own = |s: &anyway_control_face::wire::StreamSeenEntry| {
                s.own && s.name == name && s.destination == to
            };
            let send = |s: &super::Send| s.name == name && s.destination == to;
            d.streams_seen.iter().any(own) || sends_of(d).iter().any(send)
        })
    };
    for d in devices.iter().filter(|d| d.is_engine() && d.reachable) {
        for s in d.streams_seen.iter().filter(|s| s.host == host) {
            if sent_here(&s.name, &s.destination) {
                continue;
            }
            let of = (s.name.clone(), s.destination.clone(), s.channels);
            if !out.streams.contains(&of) {
                out.streams.push(of);
            }
            once(&mut out.seen_by, &display_name(&d.shown_name()));
        }
    }
    (!out.streams.is_empty()).then_some(out)
}

/// How the routes of `flow` stand: done where one plays; else what the first says of itself.
fn route(m: &Matrix, devices: &[Device], flow: &Flow) -> (Mark, String) {
    let mut plays = Vec::new();
    let mut other = None;
    for (name, to, channels) in &flow.streams {
        for channel in 1..=*channels {
            let Some(its) = m.routes.get(&row_key(name, to, channel)) else {
                continue;
            };
            for (col, status) in its {
                let id = col.split('\u{1}').nth(1).unwrap_or_default();
                let d = devices.iter().find(|d| d.id == id);
                let on = d.map_or(String::new(), |d| display_name(&d.shown_name()));
                if status.kind == StatusKind::Playing {
                    once(&mut plays, &on);
                } else if other.is_none() {
                    other = Some((on, status));
                }
            }
        }
    }
    if !plays.is_empty() {
        return (Mark::Done, ["Plays on ", &plays.join(", ")].concat());
    }
    let Some((on, s)) = other else {
        return (Mark::Open, "Not routed".to_string());
    };
    let mark = match s.kind.is_problem() {
        true => Mark::Fault,
        false => Mark::Open,
    };
    let why = if s.reason.is_empty() { "" } else { ": " };
    (mark, [&on, ": ", &s.words, why, &s.reason].concat())
}

/// For a screen: a line a step, its mark ("0" not visible, "1" done, "2" to do, "3" a fault), what to
/// do in four and its state, with tabs between.
pub fn text(steps: &Steps) -> String {
    let mut out = String::new();
    // A name from the network may hold anything.
    let put = |out: &mut String, s: &str| {
        out.extend(s.chars().map(|c| if c.is_control() { ' ' } else { c }));
    };
    for (to_do, (mark, state)) in TO_DO.lines().zip(&steps.all) {
        out.push(char::from(b'0' + *mark as u8));
        out.push('\t');
        for c in to_do.chars() {
            match c {
                '{' => put(&mut out, &steps.name),
                c => out.push(c),
            }
        }
        out.push('\t');
        put(&mut out, state);
        out.push('\n');
    }
    out
}

#[cfg(test)]
mod tests {
    use super::super::fixtures::{engine, playing_on, seeing, seen};
    use super::super::matrix::{matrix, MatrixOptions};
    use super::super::to_output;
    use super::Mark::*;
    use super::*;
    use anyway_control_face::wire::FoundDeviceEntry;

    const AMP: &str = "192.0.2.31";

    /// An engine that finds the Dante device "Stagebox A" at [`AMP`].
    fn finds(id: &str, name: &str) -> Device {
        let mut d = engine(id, name);
        d.devices_found = vec![FoundDeviceEntry {
            name: "Stagebox A".into(),
            address: [AMP, ":8800"].concat(),
            caps: 1 << caps::DANTE_FOUND,
            ..FoundDeviceEntry::default()
        }];
        d
    }
    fn console() -> Device {
        finds("ws://192.0.2.10:8080/", "Console")
    }
    fn of(devices: &[Device]) -> Vec<(Mark, String)> {
        let m = matrix(devices, &MatrixOptions::default());
        steps(&m, devices, AMP).map_or(Vec::new(), |s| s.all.into())
    }
    fn marks(devices: &[Device]) -> Vec<Mark> {
        of(devices).into_iter().map(|x| x.0).collect()
    }

    #[test]
    fn a_device_found_is_all_that_is_done_before_its_flow_is_announced() {
        let all = of(&[console(), finds("ws://192.0.2.11:8080/", "Rack")]);
        assert_eq!(all[0], (Done, "Found by Console, Rack".into()));
        assert_eq!(all[1], (Unseen, UNSEEN.into()));
        assert_eq!(all[2], (Unseen, UNSEEN.into()));
        assert_eq!(all[3].0, Open);
        assert_eq!(all[4], (Open, "After the flow".into()));
        // What finds no Dante device has no steps.
        let none = engine("ws://192.0.2.10:8080/", "Console");
        assert_eq!(of(&[none]), []);
    }

    #[test]
    fn a_device_last_seen_by_an_engine_out_of_reach_is_not_done() {
        let mut d = seeing(console(), "Stagebox A : 2", AMP);
        d.reachable = false;
        assert_eq!(marks(&[d]), [Open, Unseen, Unseen, Open, Open]);
    }

    #[test]
    fn the_flow_is_done_by_its_announcement_from_the_devices_own_address() {
        let d = seeing(console(), "Stagebox A : 2", AMP);
        let all = of(&[d]);
        assert_eq!(
            all[3],
            (
                Done,
                "Stagebox A : 2, 2 ch, 239.69.0.50:5004; seen by Console".into()
            )
        );
        // No engine saw a mode or a restart: a flow does not change that.
        assert_eq!((all[1].0, all[2].0), (Unseen, Unseen));
        assert_eq!(all[4], (Open, "Not routed".into()));
        // By its name alone, from another address, it is another's.
        let d = seeing(console(), "Stagebox A : 2", "192.0.2.77");
        assert_eq!(marks(&[d])[3], Open);
    }

    #[test]
    fn what_an_engine_sends_from_that_address_is_no_flow_of_the_device() {
        let mut d = console();
        let mut own = seen("Console mix", "239.69.0.60:5004", 2, AMP);
        own.own = true;
        d.streams_seen = vec![own];
        // Another engine hears it too, and there it is not "own".
        let mut other = finds("ws://192.0.2.11:8080/", "Rack");
        other.streams_seen = vec![seen("Console mix", "239.69.0.60:5004", 2, AMP)];
        assert_eq!(marks(&[d, other])[3..], [Open, Open]);
    }

    /// A route of the flow's first channel, in the engine's state `fine`.
    fn routed(fine: u8) -> Device {
        let d = seeing(console(), "Stagebox A : 2", AMP);
        playing_on(d, 7, "Stagebox A : 2", vec![to_output(1, 1)], fine)
    }

    #[test]
    fn the_route_is_done_only_while_it_plays() {
        assert_eq!(of(&[routed(3)])[4], (Done, "Plays on Console".into()));
        for fine in [0, 1, 2, 4, 5, 6, 7, 8] {
            let (mark, words) = of(&[routed(fine)]).remove(4);
            assert_ne!(mark, Done, "state {fine}");
            assert!(words.starts_with("Console: "), "{words}");
        }
        let (mark, words) = of(&[routed(4)]).remove(4);
        assert_eq!(mark, Fault, "{words}");
        // The engine is out of reach: what it played is no word on now.
        let mut d = routed(3);
        d.reachable = false;
        assert_eq!(marks(&[d])[4], Open);
    }

    #[test]
    fn a_line_a_step_whatever_a_name_holds() {
        let mut d = console();
        d.devices_found[0].name = "A\tB\n3\tC".into();
        let m = matrix(std::slice::from_ref(&d), &MatrixOptions::default());
        let text = text(&steps(&m, &[d], AMP).unwrap());
        assert_eq!(text.lines().count(), 5);
        assert!(text.lines().all(|l| l.split('\t').count() == 6), "{text}");
        // In the apps a name shows such characters as U+FFFD (`display_name`).
        let name = if cfg!(feature = "phone") {
            "A\u{fffd}B\u{fffd}3\u{fffd}C"
        } else {
            "A B 3 C"
        };
        let to = |n: usize| text.lines().nth(n).unwrap();
        assert!(to(0).starts_with(&format!("1\tNetwork\tDante device\t{name}\t\tFound")));
        assert_eq!(
            to(1),
            "0\tDevice View, AES67 Config\tAES67 Mode\tEnabled\t(on some devices: RTP Config)\tNot visible from here"
        );
        assert!(to(3).contains(&format!(
            "\t{name}, AES67 Flow, its channels\tCreate\t\tNo AES67"
        )));
    }
}

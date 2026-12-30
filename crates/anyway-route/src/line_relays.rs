// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

//! What each channel of an open Dante output block carries: the taps of its relay, kept as the core
//! said ([`LineRoutes`]) once a pass, and what comes of it told back ([`Carried`]).
//!
//! A tap is taken a shift and a packet before it is given to the relay, since a channel that nobody
//! used has nothing from before: the source before plays on until then, so that a change of route, or
//! a session that takes the place of another, has no hole. One that nobody received yet has to bring
//! as much first, and the session of the source before is kept for as long
//! ([`Runner::end_line_source`]). But no longer than [`CHANGE_NS`]: a person chose another source, and
//! the old one is not to stay on the air for that.

use std::collections::BTreeMap;

use anyway_route_core::entry;
use anyway_route_core::line::{self, Line as Words};
use anyway_route_core::send_state::{Carried, Feed, LineRoutes, SendSpec};
use anyway_stream::relay::Tap;

use crate::runner::Runner;
use crate::send_runner::SendPath;

/// How long a channel's source before plays on while the one chosen cannot be tapped.
const CHANGE_NS: i64 = 2_000_000_000;
/// A packet of a line, and of most sources: 1 ms.
const PACKET_NS: i64 = 1_000_000;
/// A tap set later than this after it was taken is taken anew: a relay takes one that was taken less than
/// a second ago, and whose source has brought something since, for one that runs.
const TAP_NS: i64 = 500_000_000;

/// A channel of a source: its subscription's ID, and the channel, from 1.
type From = (u32, u16);
/// The same, of one session of it.
type Key = (From, u64);

#[derive(Default)]
struct Channel {
    /// What the relay has.
    on: Option<(Key, Tap)>,
    /// What it is to have, and from when that holds the shift.
    next: Option<(Key, Tap, i64)>,
    /// Since when it is to have another than it has.
    changing_ns: Option<i64>,
    no_tap: Option<Words>,
}

struct Line {
    generation: u64,
    shift_ns: i64,
    routes: Vec<Option<From>>,
    channels: Vec<Channel>,
}

/// The open lines.
#[derive(Default)]
pub(crate) struct Relays(BTreeMap<u32, Line>);

impl Relays {
    /// A line's path is opened: it begins with silence.
    pub fn opened(&mut self, spec: &SendSpec) {
        let Feed::Line {
            channels,
            shift_frames,
            ..
        } = spec.feed
        else {
            return;
        };
        let line = Line {
            generation: spec.generation,
            shift_ns: i64::from(shift_frames) * 1_000_000 / 48,
            routes: vec![None; channels.into()],
            channels: (0..channels).map(|_| Channel::default()).collect(),
        };
        self.0.insert(spec.id, line);
    }

    pub fn is_open(&self, id: u32) -> bool {
        self.0.contains_key(&id)
    }

    pub fn closed(&mut self, id: u32) {
        self.0.remove(&id);
    }

    pub fn routes(&mut self, r: &LineRoutes) {
        if let Some(line) = self.0.get_mut(&r.line) {
            let mut routes = r.channels.clone();
            routes.resize(line.channels.len(), None);
            line.routes = routes;
        }
    }

    /// Brings every relay to what it is to carry, by the sessions as they are now.
    pub fn step(&mut self, runner: &mut Runner, sends: &mut dyn SendPath, now_ns: i64) {
        for (id, line) in &mut self.0 {
            let shift_ns = line.shift_ns;
            let mut changed = false;
            for (c, to) in line.channels.iter_mut().zip(&line.routes) {
                changed |= c.step(*to, shift_ns, runner, now_ns);
            }
            if !changed {
                continue;
            }
            let taps = line.channels.iter();
            let taps = taps.map(|c| c.on.as_ref().map(|(_, tap)| tap.clone()));
            if let Err(why) = sends.set_taps(*id, taps.collect()) {
                // Tried again whole at the next pass.
                let why = entry!(Error, Stream, "{}", line::other(why));
                for c in &mut line.channels {
                    (c.on, c.next, c.no_tap) = (None, None, Some(why.clone()));
                }
            }
        }
    }

    /// What each channel of each line puts on the network, by its relay's counts.
    pub fn carried(&self, sends: &mut dyn SendPath) -> Vec<(u32, u64, Vec<Carried>)> {
        if self.0.is_empty() {
            return Vec::new();
        }
        let mut out = Vec::new();
        for (id, generation, counts) in sends.relayed() {
            let line = self.0.get(&id).filter(|l| l.generation == generation);
            let Some(line) = line else {
                continue;
            };
            let all = line.channels.iter().zip(counts).map(|(c, n)| Carried {
                from: c.on.as_ref().map(|((from, _), _)| *from),
                no_tap: c.no_tap.clone(),
                audio: n.audio,
                late: n.late,
                lost: n.lost,
                not_held: n.not_held,
                // The runner's to say (Engine::read_send_reports).
                late_ms: None,
            });
            out.push((id, generation, all.collect()));
        }
        out
    }
}

impl Channel {
    /// One pass; true when the relay is to be given what it carries anew.
    fn step(&mut self, to: Option<From>, shift_ns: i64, runner: &mut Runner, now_ns: i64) -> bool {
        let ready_ns = shift_ns + PACKET_NS;
        let has = self.on.as_ref().map(|(key, _)| *key);
        let Some(from) = to else {
            *self = Channel::default();
            return has.is_some();
        };
        let session = runner.line_session(from.0, ready_ns, now_ns);
        let want = session.map(|session| (from, session));
        if want.is_some() && want == has {
            (self.next, self.changing_ns, self.no_tap) = (None, None, None);
            return false;
        }
        let since = *self.changing_ns.get_or_insert(now_ns);
        match want {
            None => (self.next, self.no_tap) = (None, Some("it has no session yet".into())),
            Some(key)
                if self
                    .next
                    .as_ref()
                    .is_some_and(|(k, _, at)| *k == key && now_ns < at + TAP_NS) => {}
            Some(key) => match runner.line_tap(from.0, key.1, from.1) {
                Ok(tap) => {
                    // In place of silence there is nothing to wait for.
                    let wait = if has.is_some() { ready_ns } else { 0 };
                    self.next = Some((key, tap, now_ns.saturating_add(wait)));
                    self.no_tap = None;
                }
                Err(why) => (self.next, self.no_tap) = (None, Some(why)),
            },
        }
        // The one before is still on the air until the new one has what a relay needs of it.
        let ready = has.is_none() || runner.line_is_ready(from.0, ready_ns, now_ns);
        if ready && self.next.as_ref().is_some_and(|(.., at)| now_ns >= *at) {
            self.on = self.next.take().map(|(key, tap, _)| (key, tap));
            (self.changing_ns, self.no_tap) = (None, None);
            return true;
        }
        // The source before is not what was chosen.
        let of_another = has.is_some_and(|((id, channel), _)| (id, channel) != from);
        if of_another && now_ns.saturating_sub(since) >= CHANGE_NS {
            self.on = None;
            return true;
        }
        false
    }
}

// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

//! A stream of the other network, sent again at home: received by its port there, and given sample by
//! sample to a relay that sends each [`SHIFT_MS`] after its own time, as a stream with a fixed identity.
//!
//! What is sent is the other stream's audio only while that is on home's clock, which its packets show:
//! they come within the shift of their timestamps. What a description says of the clock is not enough
//! ("traceable" says nothing of whose), and it may name the clock that led before the networks were joined
//! for [`OLD_NAME_NS`] at most. Otherwise the stream at home is silent.

use std::collections::VecDeque;
use std::net::Ipv4Addr;
use std::sync::Arc;

use anyway_route_core::entry;
use anyway_route_core::join::document::{Crossing, SHIFT_MS};
use anyway_route_core::join::words::Carried;
use anyway_route_core::line::{self, Line};
use anyway_route_core::send_state::{Close, Feed, SendClock, SendSpec};
use anyway_stream::foot::Foot;
use anyway_stream::proto::ptp::ClockIdentity;
use anyway_stream::proto::sdp::{RefClock, StreamInfo};
use anyway_stream::ptp_service::PtpService;
use anyway_stream::receive_session::{
    OnSyncFailure, ReceiveClock, ReceiveOptions, ReceiveSession, ReceiveTarget, StreamDescription,
};
use anyway_stream::ring::ChannelSet;

use super::other::{Heard, Streams};
use crate::send_runner::{SendPath, SessionSends};

const S: i64 = 1_000_000_000;
const MS: i64 = 1_000_000;
/// The frames a sample is held for.
const SHIFT_FRAMES: u32 = SHIFT_MS * 48;
/// How far before its time a packet may seem to come: the two clocks' error.
const EARLY_NS: i64 = -2 * MS;
/// A description that names another clock than home's is believed to be from before the join for so long.
const OLD_NAME_NS: i64 = 60 * S;
/// What was seen of the packets' way counts for so long.
const FRESH_NS: i64 = 3 * S;
/// After this long without a packet a source is silent.
const QUIET_NS: i64 = 2 * S;
/// How long until something that failed is tried again.
const AGAIN_NS: i64 = 5 * S;
/// The losses told of: those of the last minute.
const MINUTE_NS: i64 = 60 * S;

/// The clock at home, as it is now.
pub struct HomeClock<'a> {
    pub service: &'a Arc<PtpService>,
    pub grandmaster: Option<ClockIdentity>,
    pub domain: u8,
}

/// One session on the source.
struct Source {
    key: String,
    stream: StreamInfo,
    from: Ipv4Addr,
    session: ReceiveSession,
    began_ns: i64,
    /// Since when its description names another clock.
    other_name_ns: Option<i64>,
}

/// What is to be received the same way.
fn is_same(a: &StreamInfo, b: &StreamInfo) -> bool {
    let of = |s: &StreamInfo| StreamInfo {
        ref_clock: RefClock::Unknown,
        session_version: 0,
        name: String::new(),
        ..s.clone()
    };
    of(a) == of(b)
}

impl Source {
    fn open(
        key: &str,
        heard: &Heard,
        crossing: &Crossing,
        foot: &Foot,
        clock: &HomeClock,
        now_ns: i64,
    ) -> Result<Source, String> {
        let target = ReceiveTarget::one(foot.address, &heard.stream).by_its_interface_only();
        let mut options = ReceiveOptions::default();
        // It is timed by PTP or silent: never by its packets, which a relay could not send on.
        options.on_sync_failure = OnSyncFailure::Report;
        options.used = channels(crossing);
        let description = StreamDescription::of(&heard.stream);
        // From the device that offers it alone, unless its description names others.
        let sources = match description.sources.is_empty() {
            true => vec![heard.stream.source.unwrap_or(heard.stream.origin)],
            false => description.sources.clone(),
        };
        let description = description.sources(sources);
        let service = Some(clock.service.clone());
        let session =
            ReceiveSession::start_with(target, ReceiveClock::Ptp(service), options, description)
                .map_err(|e| e.to_string())?;
        Ok(Source {
            key: key.to_string(),
            stream: heard.stream.clone(),
            from: heard.from,
            session,
            began_ns: now_ns,
            other_name_ns: None,
        })
    }

    /// Whether its audio may be sent on now. Err: why not.
    fn judge(&mut self, clock: &HomeClock, now_ns: i64) -> Result<(), Carried> {
        let heard = self.session.last_packet_ns().unwrap_or(self.began_ns);
        if now_ns - heard > QUIET_NS {
            return Err(Carried::Silent);
        }
        let ours = match &self.stream.ref_clock {
            RefClock::PtpTraceable => true,
            RefClock::Ptp {
                grandmaster,
                domain,
            } => *domain == clock.domain && Some(*grandmaster) == clock.grandmaster,
            _ => false,
        };
        if ours {
            self.other_name_ns = None;
        } else {
            let since = *self.other_name_ns.get_or_insert(now_ns);
            if now_ns - since > OLD_NAME_NS {
                return Err(Carried::OtherClock);
            }
        }
        let seen = self.session.transit_seen();
        match seen.filter(|t| now_ns - t.until_ns < FRESH_NS) {
            Some(t) if t.least_ns < EARLY_NS || t.least_ns > i64::from(SHIFT_MS) * MS => {
                Err(Carried::OtherClock)
            }
            Some(_) => Ok(()),
            None if now_ns - self.began_ns > 2 * FRESH_NS => Err(Carried::OtherClock),
            None => Err(Carried::Begins),
        }
    }
}

/// The channels of the source that come over, from 0.
fn channels(c: &Crossing) -> ChannelSet {
    ChannelSet::of(c.first - 1..c.first - 1 + c.channels)
}

/// One stream that is brought over.
pub struct Carry {
    pub crossing: Crossing,
    /// Its number for the send threads.
    id: u32,
    generation: u64,
    is_open: bool,
    again_ns: i64,
    fault: Option<String>,
    on: Option<Source>,
    /// What takes the place of `on` once it can: the source was described anew.
    next: Option<Source>,
    /// The relay has the audio of `on`.
    is_tapped: bool,
    pub state: Carried,
    /// What the relay had counted, in ms, a second apart: when, too late, lost.
    counts: VecDeque<(i64, u64, u64)>,
}

impl Carry {
    pub fn new(id: u32, crossing: Crossing) -> Carry {
        Carry {
            crossing,
            id,
            generation: 0,
            is_open: false,
            again_ns: 0,
            fault: None,
            on: None,
            next: None,
            is_tapped: false,
            state: Carried::Resting,
            counts: VecDeque::new(),
        }
    }

    /// Lets go of everything that holds the clock at home. What is announced stays so, where the stream
    /// is to go on.
    pub fn let_go(&mut self, sends: &mut SessionSends, how: Close) {
        (self.on, self.next, self.is_tapped) = (None, None, false);
        if self.is_open || how == Close::Withdraw {
            sends.close(self.id, how);
        }
        self.is_open = false;
        self.counts.clear();
        self.state = Carried::Resting;
    }

    /// The stream of the other network it is of: that of its device and session, or of its device and name.
    pub fn find<'a>(&self, streams: &'a Streams) -> Result<(&'a String, &'a Heard), Carried> {
        let c = &self.crossing;
        let named = |h: &Heard| h.stream.name == c.stream;
        let own = |h: &Heard| h.stream.origin == c.source;
        let all = || streams.all();
        let found = all()
            .find(|(_, h)| own(h) && h.stream.session_id == c.source_session && named(h))
            .or_else(|| all().find(|(_, h)| own(h) && named(h)))
            .or_else(|| all().find(|(_, h)| own(h) && h.stream.session_id == c.source_session));
        if let Some(found) = found {
            return Ok(found);
        }
        match all().find(|(_, h)| named(h)) {
            Some((_, h)) => Err(Carried::OtherDevice(h.from.to_string())),
            None => Err(Carried::NotThere),
        }
    }

    /// The stream it is of now, by its key.
    pub fn key(&self) -> &str {
        self.on.as_ref().map_or("", |s| &s.key)
    }

    /// One pass, while both networks are known and on one time.
    pub fn step(
        &mut self,
        streams: &Streams,
        foot: &Foot,
        clock: &HomeClock,
        sends: &mut SessionSends,
        now_ns: i64,
    ) {
        self.open(clock, sends, now_ns);
        self.state = match self.source(streams, foot, clock, sends, now_ns) {
            Ok(()) => self.plays(now_ns),
            Err(why) => why,
        };
        if let Some(fault) = &self.fault {
            self.state = Carried::Fault(fault.clone());
        }
        if !matches!(self.state, Carried::Plays { .. }) && self.is_tapped {
            self.is_tapped = false;
            let silent = (0..self.crossing.channels).map(|_| None).collect();
            let _ = sends.set_taps(self.id, silent);
        }
    }

    fn open(&mut self, clock: &HomeClock, sends: &mut SessionSends, now_ns: i64) {
        if self.is_open || now_ns < self.again_ns {
            return;
        }
        self.generation += 1;
        let c = &self.crossing;
        let spec = SendSpec {
            id: self.id,
            name: c.name.clone(),
            uid: c.uid.to_string(),
            session_id: c.session_id,
            group: c.group,
            port: c.port,
            feed: Feed::Line {
                channels: c.channels,
                shift_frames: SHIFT_FRAMES,
                ssrc: c.ssrc,
                origin: c.origin,
                channel_names: Vec::new(),
                passed_on: c.from.to_string(),
            },
            clock: SendClock::Ptp {
                domain: clock.domain,
            },
            generation: self.generation,
        };
        match sends.open(&spec, Some(clock.service.clone())) {
            Ok(()) => (self.is_open, self.fault) = (true, None),
            Err(why) => self.failed(format!("Not sent: {why}"), now_ns),
        }
    }

    fn failed(&mut self, why: String, now_ns: i64) {
        self.fault = Some(why);
        (self.is_open, self.is_tapped) = (false, false);
        self.again_ns = now_ns + AGAIN_NS;
    }

    /// The send thread has ended.
    pub fn died(&mut self, id: u32, why: &str, now_ns: i64) {
        if self.id == id && self.is_open {
            self.failed(format!("Not sent: {why}"), now_ns);
        }
    }

    /// Brings the source up to what is announced, and its audio to the relay.
    fn source(
        &mut self,
        streams: &Streams,
        foot: &Foot,
        clock: &HomeClock,
        sends: &mut SessionSends,
        now_ns: i64,
    ) -> Result<(), Carried> {
        let (key, heard) = match self.find(streams) {
            Ok(found) => found,
            // An announcement may be lost while the stream plays on.
            Err(Carried::NotThere) if self.on.is_some() => {
                let on = self.on.as_mut().ok_or(Carried::NotThere)?;
                let judged = on.judge(clock, now_ns);
                if judged == Err(Carried::Silent) {
                    (self.on, self.next) = (None, None);
                    return Err(Carried::NotThere);
                }
                return judged;
            }
            Err(why) => {
                (self.on, self.next) = (None, None);
                return Err(why);
            }
        };
        let last = self.crossing.first + self.crossing.channels - 1;
        let why = heard.why.map(str::to_string);
        let why = why.or_else(|| {
            (heard.stream.channels < last)
                .then(|| format!("it has {} channels now", heard.stream.channels))
        });
        if let Some(why) = why {
            (self.on, self.next) = (None, None);
            return Err(Carried::Cannot(why));
        }
        for s in self.on.iter_mut().chain(self.next.iter_mut()) {
            if is_same(&s.stream, &heard.stream) && s.from == heard.from {
                // Only the clock's name, or its own, is new.
                s.stream = heard.stream.clone();
                s.key = key.clone();
            }
        }
        let is_new = |s: &Option<Source>| s.as_ref().is_none_or(|s| s.stream != heard.stream);
        if is_new(&self.on) && is_new(&self.next) && now_ns >= self.again_ns {
            match Source::open(key, heard, &self.crossing, foot, clock, now_ns) {
                Ok(new) => self.next = Some(new),
                Err(why) => {
                    self.again_ns = now_ns + AGAIN_NS;
                    return Err(Carried::Cannot(why));
                }
            }
        }
        if let Some(mut next) = self.next.take() {
            match next.judge(clock, now_ns) {
                Ok(()) => {
                    self.on = Some(next);
                    self.is_tapped = false;
                }
                Err(why) => {
                    self.next = Some(next);
                    // The one before plays on while it still comes.
                    let plays = self
                        .on
                        .as_mut()
                        .is_some_and(|s| s.judge(clock, now_ns).is_ok());
                    if !plays {
                        return Err(why);
                    }
                }
            }
        }
        let on = self.on.as_mut().ok_or(Carried::Begins)?;
        on.judge(clock, now_ns)?;
        if !self.is_open {
            return Err(Carried::Begins);
        }
        if !self.is_tapped {
            let first = self.crossing.first - 1;
            let taps = (first..first + self.crossing.channels).map(|c| on.session.tap(c));
            let taps = taps.map(|t| t.map(Some)).collect::<Result<Vec<_>, _>>();
            let taps = taps.map_err(|e| Carried::Cannot(e.to_string()))?;
            sends.set_taps(self.id, taps).map_err(Carried::Cannot)?;
            self.is_tapped = true;
        }
        Ok(())
    }

    fn plays(&self, now_ns: i64) -> Carried {
        let minute = self.counts.iter().find(|c| now_ns - c.0 <= MINUTE_NS);
        let (late, lost) = match (minute, self.counts.back()) {
            (Some(a), Some(b)) => (b.1.saturating_sub(a.1), b.2.saturating_sub(a.2)),
            _ => (0, 0),
        };
        Carried::Plays { late, lost }
    }

    /// The relay's counts, once a second: the worst channel's.
    pub fn count(&mut self, id: u32, late: u64, lost: u64, now_ns: i64) {
        if self.id != id || !self.is_tapped {
            return;
        }
        // The first is what was missing until the source was there.
        self.counts
            .push_back((now_ns, late.div_ceil(48), lost.div_ceil(48)));
        while self
            .counts
            .front()
            .is_some_and(|c| now_ns - c.0 > MINUTE_NS)
        {
            self.counts.pop_front();
        }
    }

    /// What is said in the history when it begins or stops to play.
    pub fn line(&self, other: &str) -> Line {
        let (text, bad) = self.state.say(other);
        let name = line::name(&self.crossing.name);
        match bad {
            true => entry!(Warn, Stream, "{}: {}", name, line::other(text)),
            false => entry!(Info, Stream, "{}: {}", name, line::other(text)),
        }
    }
}

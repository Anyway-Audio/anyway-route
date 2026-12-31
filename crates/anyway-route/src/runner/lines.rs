// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

//! What the Dante output blocks receive, and whom they hear at their addresses: a receiving session
//! for each source of a line, with no player and no map ([`Runner::apply_line`]), the taps by which
//! a relay sends its channels on, and an ear for each line's group.
//!
//! Beside the patch's joins, never among them: nothing here is touched by a feed or a sound device,
//! and with no line there is nothing here at all. The memory of its audio is a share of its own: the
//! program's limit is the patch's share and what is held here ([`Runner::give_lines_a_share`]).
//!
//! All of it runs on the engine's thread. An ear reads what has come and never waits.

use super::*;
use anyway_route_core::entry;
use anyway_route_core::line::{self, Area, Level, Line as Words};
use anyway_route_core::profile::audio_bytes;
use anyway_route_core::resolve::LineHeard;
use anyway_route_core::send_state::{Listening, LINE_LISTEN_MS, LINE_WATCH_MS};
use anyway_stream::clock::{ClockModel, MediaClock};
use anyway_stream::delivery::FrameState;
use anyway_stream::relay::Tap;

/// How long a replaced session is kept beside the new one after that could be tapped: some passes, in
/// which each relay changes over.
const CHANGES_OVER_NS: i64 = 500_000_000;
/// How long until an ear that could not be opened is tried again.
const EAR_AGAIN_NS: i64 = 5_000_000_000;
/// How often a line that is sent is listened to.
const STEADILY_NS: i64 = 1_000_000_000;
/// An ear's room in the system for what comes between two passes: twice what an open line sends in 100 ms
/// (it counts what a packet takes there, 2.3 KB for 8 channels, and gives twice what is asked for). The
/// megabyte that a stream's socket has would be filled with this engine's own packets, for each line.
const EAR_BYTES: usize = 256 << 10;
/// The frames of a line's packet, and the bytes of a sample.
const PACKET_FRAMES: usize = 48;
const SAMPLE: usize = 3;
/// How far back a source is looked at for audio: a window of listening.
const SOUNDS_FRAMES: u32 = 48 * LISTEN_MS as u32;
/// How long before a window a group is joined that is heard only now and then: as long as a switch may
/// take to pass it on, and a little more.
const JOINED_NS: i64 = LINE_LISTEN_MS as i64 * 1_000_000;

/// A line's source.
struct Source {
    held: Held,
    /// The channels the lines carry of it, from 0.
    used: ChannelSet,
    /// Since when its session has had packets.
    comes_ns: Option<i64>,
    /// The session it took the place of, which is in `Held::replaced`: its number, and since when.
    before: Option<(u64, i64)>,
    /// The packets last counted, and how long they are in all, in ms.
    packets: (u64, u64),
    sent_ms: f64,
}

impl Source {
    /// Whether channels of its session can be sent on with no break: it has had packets for `ns`.
    fn is_ready(&self, ns: i64, now_ns: i64) -> bool {
        let since = self.comes_ns.map(|t| now_ns.saturating_sub(t));
        self.held.session.is_some() && since.is_some_and(|t| t >= ns)
    }
}

/// The channels of a line's packet that are not digital silence, a bit each, beside those of `known`.
fn sounds(packet: &[u8], known: u8) -> u8 {
    let payload = packet.get(12..).filter(|_| packet[0] == 0x80);
    let one = PACKET_FRAMES * SAMPLE;
    let payload =
        payload.filter(|p| p.len().is_multiple_of(one) && (1..=8).contains(&(p.len() / one)));
    let Some(payload) = payload else {
        return known;
    };
    let step = payload.len() / PACKET_FRAMES;
    let quiet = |c: &usize| known & (1 << c) == 0;
    let has = |c: &usize| {
        let mut frames = payload.chunks_exact(step);
        frames.any(|f| f[c * SAMPLE..][..SAMPLE] != [0; SAMPLE])
    };
    let new = (0..step / SAMPLE).filter(quiet).filter(has);
    new.fold(known, |all, c| all | 1 << c)
}

/// Counts a packet in a window's table, which when full drops who sent the fewest.
fn count_line(table: &mut Vec<LineHeard>, new: Heard, packet: &[u8]) {
    if let Some(h) = table.iter_mut().find(|h| h.heard.from == new.from) {
        let packets = h.heard.packets.saturating_add(1);
        h.heard = Heard { packets, ..new };
        h.sounds = sounds(packet, h.sounds);
        return;
    }
    if table.len() >= EAR_SENDERS {
        let fewest = (0..table.len()).min_by_key(|i| table[*i].heard.packets);
        table.swap_remove(fewest.unwrap_or(0));
    }
    table.push(LineHeard {
        heard: new,
        sounds: sounds(packet, 0),
        age: None,
    });
}

fn newest(h: &LineHeard) -> (Ipv4Addr, u32) {
    (h.heard.from, h.heard.timestamp)
}

/// Who sends to a line's address, heard as closely as the core asks ([`Listening`]).
struct LineEar {
    at: (Ipv4Addr, u16),
    how: Listening,
    socket: Option<(UdpSocket, Membership)>,
    joined_ns: i64,
    /// A packet has come since: the network passes the group on.
    passes: bool,
    table: Vec<LineHeard>,
    /// When the window under way ends.
    until_ns: Option<i64>,
    /// When the next one begins, or the group is joined for it.
    next_ns: i64,
    /// Why it cannot be opened, as it was said.
    refused: Option<String>,
}

impl LineEar {
    fn new(at: (Ipv4Addr, u16), how: Listening) -> LineEar {
        // The lines of another computer are not all heard in one moment.
        let place = u64::from(u32::from(at.0)) * 617 % LINE_WATCH_MS;
        let next_ns = match how {
            Listening::Seldom => local_now_ns().saturating_add(place as i64 * 1_000_000),
            _ => 0,
        };
        LineEar {
            at,
            how,
            socket: None,
            joined_ns: 0,
            passes: false,
            table: Vec::new(),
            until_ns: None,
            next_ns,
            refused: None,
        }
    }

    fn open(&mut self, interface: Ipv4Addr, now_ns: i64) -> std::io::Result<()> {
        let (group, port) = self.at;
        let socket = net::open_receiver(group, port, interface, true)?;
        socket.set_nonblocking(true)?;
        let _ = socket2::SockRef::from(&socket).set_recv_buffer_size(EAR_BYTES);
        let mut membership = Membership::joined(group, interface);
        membership.heard(i64::MIN);
        self.socket = Some((socket, membership));
        (self.joined_ns, self.passes, self.until_ns) = (now_ns, false, None);
        self.table.clear();
        Ok(())
    }

    /// Takes in what came; whether anything did. `clock`: the one the lines are timed by.
    fn read(&mut self, now_ns: i64, clock: Option<ClockModel>) -> bool {
        let Some((socket, membership)) = self.socket.as_mut() else {
            return false;
        };
        membership.poll(socket, now_ns);
        let mut packet = [0u8; 2048];
        let mut any = false;
        let had: Vec<(Ipv4Addr, u32)> = self.table.iter().map(newest).collect();
        for _ in 0..EAR_PACKETS {
            match socket.recv_from(&mut packet) {
                Ok((length, SocketAddr::V4(from))) => {
                    membership.heard(now_ns);
                    any = true;
                    if let Some(new) = heard(*from.ip(), &packet[..length]) {
                        count_line(&mut self.table, new, &packet[..length]);
                    }
                }
                Ok(_) => {}
                Err(e) if e.kind() == std::io::ErrorKind::Interrupted => {}
                Err(_) => break,
            }
        }
        // The queue is empty now, so the newest one has just come.
        if let Some(clock) = clock {
            let media = MediaClock {
                sample_rate: 48_000,
                offset: 0,
            };
            let now = media.timestamp_at(clock.ptp_ns(local_now_ns()));
            for h in self.table.iter_mut().filter(|h| !had.contains(&newest(h))) {
                let age = now.wrapping_sub(h.heard.timestamp) as i32;
                h.age = Some(h.age.map_or(age, |a| a.min(age)));
            }
        }
        any
    }

    /// One pass: a window that has ended, or why nothing can be heard, once.
    fn step(
        &mut self,
        interface: Ipv4Addr,
        clock: Option<ClockModel>,
        now_ns: i64,
    ) -> Option<Result<Vec<LineHeard>, String>> {
        if self.socket.is_none() {
            if now_ns < self.next_ns {
                return None;
            }
            if let Err(e) = self.open(interface, now_ns) {
                self.next_ns = now_ns.saturating_add(EAR_AGAIN_NS);
                let why = e.to_string();
                let new = self.refused.as_ref() != Some(&why);
                self.refused = Some(why.clone());
                return new.then_some(Err(why));
            }
            self.refused = None;
        }
        if self.passes && self.how == Listening::Steadily && self.until_ns.is_none() {
            // What comes between the windows is left to the system to drop.
            if now_ns < self.next_ns {
                if let Some((socket, membership)) = self.socket.as_mut() {
                    membership.poll(socket, now_ns);
                }
                return None;
            }
        }
        self.passes |= self.read(now_ns, clock);
        let Some(until_ns) = self.until_ns else {
            // Between windows: what came is of no window. An empty one counts only once the group
            // is surely passed on.
            self.table.clear();
            let sure = self.passes || now_ns.saturating_sub(self.joined_ns) >= JOINED_NS;
            if sure && (now_ns >= self.next_ns || self.how == Listening::Closely) {
                self.until_ns = Some(now_ns.saturating_add(LISTEN_NS));
            }
            return None;
        };
        if now_ns < until_ns {
            return None;
        }
        self.until_ns = None;
        match self.how {
            Listening::Closely => self.until_ns = Some(now_ns.saturating_add(LISTEN_NS)),
            Listening::Steadily => {
                self.next_ns = now_ns.saturating_add(STEADILY_NS - 2 * LISTEN_NS);
            }
            Listening::Seldom => {
                self.socket = None;
                let every = LINE_WATCH_MS as i64 * 1_000_000 - JOINED_NS - LISTEN_NS;
                self.next_ns = now_ns.saturating_add(every);
            }
        }
        Some(Ok(std::mem::take(&mut self.table)))
    }
}

struct Going {
    session: ReceiveSession,
    until_ns: i64,
    ports: Vec<(Ipv4Addr, u16)>,
}

/// What the lines have of the runner.
#[derive(Default)]
pub(super) struct LineSide {
    sources: BTreeMap<u32, Source>,
    ears: BTreeMap<u32, LineEar>,
    /// Sessions of sources that no line is to carry any more, and until when: what is sent of them goes
    /// on until the relays have the source chosen in their place. With the unicast ports they are at.
    going: Vec<Going>,
    /// The most bytes the patch's received audio takes, and the lines'.
    shares: Option<(u64, u64)>,
    /// For the engine to say ([`Runner::take_line_notes`]).
    notes: Vec<(u32, Words)>,
    /// How late each source's audio is here ([`Runner::measure_line_lateness`]).
    lateness: BTreeMap<u32, Lateness>,
}

/// How far a source's newest frame lags behind the clock: the most in a second, in frames, and the
/// last second's, in ms.
#[derive(Clone, Copy, Debug, Default)]
struct Lateness {
    since_ns: i64,
    most: Option<i32>,
    late_ms: Option<u32>,
}

/// How long one measure of a source's lateness is taken over.
const LATENESS_NS: i64 = 1_000_000_000;
/// A newest frame older than this is of a stream that has stopped, not a late one: 100 ms, as a
/// relay takes it.
const STOPPED_FRAMES: i32 = 4_800;

impl LineSide {
    pub(super) fn joins(&self) -> impl Iterator<Item = &Held> {
        self.sources.values().map(|s| &s.held)
    }

    /// What the sessions here hold.
    fn holds(&self) -> u64 {
        let all = self.sources.values().map(|s| &s.held);
        let sessions = all.flat_map(|h| h.session.iter().chain(h.replaced.iter().map(|(_, s)| s)));
        let going = self.going.iter().map(|g| &g.session);
        sessions.chain(going).map(|s| s.buffer_bytes() as u64).sum()
    }

    /// See [`Runner::free_ports`].
    pub(super) fn free_ports(&mut self, ports: &[(Ipv4Addr, u16)]) {
        self.going
            .retain(|g| g.ports.iter().all(|p| !ports.contains(p)));
    }

    /// Lets the whole program take the patch's share and what is held here, and `more`.
    fn bound(&self, more: u64) {
        if let Some((patch, _)) = self.shares {
            let most = patch.saturating_add(self.holds()).saturating_add(more);
            anyway_stream::ring::set_buffer_limit(usize::try_from(most).unwrap_or(usize::MAX));
        }
    }

    /// Whether a source's audio of `needs` bytes fits the lines' share, beside the other sources. (A
    /// session that is replaced goes on for a moment beside the new one, past it.)
    fn fits(&self, needs: u64) -> bool {
        let sessions = self
            .sources
            .values()
            .filter_map(|s| s.held.session.as_ref());
        let others: u64 = sessions.map(|s| s.buffer_bytes() as u64).sum();
        self.shares
            .is_none_or(|(_, lines)| others.saturating_add(needs) <= lines)
    }
}

fn needs(stream: &StreamInfo, used: ChannelSet) -> u64 {
    audio_bytes(stream.sample_rate, how_many(used))
}

/// The channels `all` of the lines, from 1, as a set from 0.
pub fn channel_set(all: &[u16]) -> ChannelSet {
    ChannelSet::of(all.iter().filter_map(|c| c.checked_sub(1)))
}

impl Runner {
    /// The engine carries Dante output blocks: `patch` bytes are the most that the patch's received
    /// audio takes from now on, and `lines` the lines'. Without this call the limit is the
    /// program's own.
    pub fn give_lines_a_share(&mut self, patch: u64, lines: u64) {
        self.lines.shares = Some((patch, lines));
        self.lines.bound(0);
    }

    /// Once a pass: how far each source's newest frame lags behind the clock now, the time the relay
    /// sends a frame on being its timestamp plus the shift. What a relay needs for its shift to cover
    /// it: the most in a second (a source that comes 25 ms after its timestamps is late for any delay).
    pub fn measure_line_lateness(&mut self, now_ns: i64) {
        let LineSide {
            sources, lateness, ..
        } = &mut self.lines;
        lateness.retain(|id, _| sources.contains_key(id));
        for (id, s) in sources.iter() {
            let session = s.held.session.as_ref().filter(|x| !x.stream_timed());
            let clock = s.held.domain.and_then(|d| self.ptp.get(&d));
            let clock = clock.and_then(|c| c.service.clock());
            let head = session.and_then(|x| x.reader().head());
            let (Some(session), Some(clock), Some(head)) = (session, clock, head) else {
                lateness.remove(id);
                continue;
            };
            let now = session.media().timestamp_at(clock.ptp_ns(local_now_ns()));
            let age = now.wrapping_sub(head) as i32;
            let l = lateness.entry(*id).or_insert(Lateness {
                since_ns: now_ns,
                ..Lateness::default()
            });
            if age <= STOPPED_FRAMES {
                l.most = Some(l.most.map_or(age, |m| m.max(age)));
            }
            if now_ns.saturating_sub(l.since_ns) >= LATENESS_NS {
                l.late_ms = l.most.map(|f| (f.max(0) as u32).div_ceil(48));
                (l.since_ns, l.most) = (now_ns, None);
            }
        }
    }

    /// How late source `id`'s audio is here, in ms, as last measured; None when it is not.
    pub fn line_source_late_ms(&self, id: u32) -> Option<u32> {
        self.lines.lateness.get(&id).and_then(|l| l.late_ms)
    }

    /// The sources received for lines.
    pub fn line_sources(&self) -> Vec<u32> {
        self.lines.sources.keys().copied().collect()
    }

    pub fn has_line_source(&self, id: u32) -> bool {
        self.lines.sources.contains_key(&id)
    }

    /// As [`Runner::apply`], for a source of the lines, which carry `used` of its channels.
    pub fn apply_line(&mut self, action: &Action, used: ChannelSet) -> Result<(), String> {
        let (id, over) = match action {
            Action::Join {
                id, over_running, ..
            } => (*id, *over_running),
            Action::Leave { id } => {
                self.beside.remove(id);
                self.lines.sources.remove(id);
                self.lines.bound(0);
                return Ok(());
            }
            Action::Beside { id, stream } => {
                self.listen_beside(*id, stream.as_ref());
                return Ok(());
            }
            Action::Watch { id, on } => {
                if let Some(s) = self.lines.sources.get_mut(id) {
                    s.held.watch = *on;
                }
                return Ok(());
            }
            _ => return Ok(()),
        };
        let mut old = self.lines.sources.remove(&id);
        if !over {
            // Another sender, or another address: nothing of the one before is sent on.
            old = None;
        }
        self.join_line(id, action, used, old)
    }

    /// A source is not chosen any more: it is received no longer, but for what the relays still send of
    /// it, for 2 s at most. (One that is left for who sends it ends at once: `apply_line`.)
    pub fn end_line_source(&mut self, id: u32) {
        self.beside.remove(&id);
        let source = self.lines.sources.remove(&id);
        let until = local_now_ns().saturating_add(OUTGOING_NS);
        // (Not where another is received at its unicast port already: see `unicast_ports`.)
        let source = source.map(|s| (s.held.unicast_ports(), s.held));
        if let Some((ports, held)) = source.filter(|(ports, _)| !self.is_received_at(ports)) {
            // The relays may play from the one before the newest yet.
            let replaced = held.replaced.into_iter().map(|(_, s)| s);
            let sessions = held.session.into_iter().chain(replaced);
            self.lines.going.extend(sessions.map(|session| Going {
                session,
                until_ns: until,
                ports: ports.clone(),
            }));
        }
        self.lines.bound(0);
    }

    fn join_line(
        &mut self,
        id: u32,
        action: &Action,
        used: ChannelSet,
        old: Option<Source>,
    ) -> Result<(), String> {
        let Action::Join {
            stream,
            second,
            wait_for_ptp_ms,
            stream_clock,
            listen,
            watch,
            from,
            ..
        } = action
        else {
            return Ok(());
        };
        let now_ns = local_now_ns();
        let never = self.ptp_policy == PtpPolicy::Never;
        let domain = ptp_domain(stream, self.domain).filter(|_| !never);
        let mut held = Held::new(stream, Vec::new(), domain, *stream_clock || never);
        held.second = second.clone();
        (held.listening, held.watch, held.from) = (*listen, *watch, *from);
        let ports = held.unicast_ports();
        self.free_ports(&ports, now_ns);
        let mut old = old.filter(|o| o.held.session.is_some() && !o.held.is_at_one_of(&ports));
        let (ptp, ptp_error) = match held.domain.map(|d| self.ptp_service(d)) {
            Some(Ok(service)) => (Some(service), None),
            Some(Err(e)) => (None, Some(e)),
            None => (None, None),
        };
        let locked = ptp.as_ref().is_some_and(|p| p.clock().is_some());
        let hold = !listen && old.is_none() && !held.stream_clock && ptp.is_some() && !locked;
        let wait_ns = i64::try_from(wait_for_ptp_ms.saturating_mul(1_000_000)).unwrap_or(i64::MAX);
        let mut new = Source {
            held,
            used,
            comes_ns: None,
            before: None,
            packets: (0, 0),
            sent_ms: old.as_ref().map_or(0.0, |o| o.sent_ms),
        };
        let started = if hold && wait_ns > 0 {
            new.held.wait_until_ns = Some(now_ns.saturating_add(wait_ns));
            Ok(())
        } else {
            let sessions = old.iter().flat_map(|o| {
                let replaced = o.held.replaced.iter().map(|(_, s)| s);
                o.held.session.iter().chain(replaced)
            });
            let beside = sessions.map(|s| s.buffer_bytes() as u64).sum();
            self.start_line(&mut new, ptp, beside, now_ns)
        };
        if let Some(mut was) = old.take() {
            if new.held.session.is_none() {
                // It could not be opened: what is received goes on, and it is tried again.
                let (least, most) = self.second_retry_ns;
                let waited = was.held.waiting.as_ref().map(|w| w.wait_ns);
                let wait_ns = waited.map_or(least, |w| w.saturating_mul(2).clamp(least, most));
                let why = match &started {
                    Err(why) => why.clone(),
                    Ok(()) => NO_MEMORY_BESIDE.to_string(),
                };
                was.held.waiting = Some(Waiting {
                    action: action.clone(),
                    why: why.clone(),
                    at_ns: now_ns.saturating_add(wait_ns),
                    wait_ns,
                });
                self.lines.sources.insert(id, was);
                let line = format!("{why}; what is received goes on, and it is tried again");
                return waited.map_or(Err(line), |_| Ok(()));
            }
            new.before = Some((was.held.session_number, now_ns));
            let number = was.held.session_number;
            new.held.old_ports = was.held.unicast_ports();
            let session = was.held.session.take();
            new.held.replaced = session.map(|s| (number, s)).into_iter().collect();
        }
        self.lines.sources.insert(id, new);
        self.lines.bound(0);
        combine([started, ptp_error.map_or(Ok(()), Err)])
    }

    /// Opens a source's session, or listens who sends it. `beside`: what the session it takes the place
    /// of holds.
    fn start_line(
        &self,
        s: &mut Source,
        ptp: Option<Arc<PtpService>>,
        beside: u64,
        now_ns: i64,
    ) -> Result<(), String> {
        let held = &mut s.held;
        held.wait_until_ns = None;
        if held.listening {
            return held.listen(self.interfaces(), now_ns);
        }
        let no_room = held.no_room.take();
        let needs = needs(&held.stream, s.used);
        let opened = if self.lines.fits(needs) {
            self.lines.bound(needs + beside);
            let (interfaces, retry) = (self.interfaces(), self.second_retry_ns);
            match open(interfaces, held, ptp, s.used, now_ns, retry) {
                Ok(session) => Ok(Some(session)),
                Err(e) if e.kind() == std::io::ErrorKind::OutOfMemory => Ok(None),
                Err(e) => Err(e),
            }
        } else {
            Ok(None)
        };
        match opened {
            Ok(Some(session)) => {
                held.session = Some(session);
                held.session_number = next_number();
                held.started_ns = now_ns;
                s.comes_ns = None;
                Ok(())
            }
            Ok(None) => {
                held.retry_at_ns = None;
                held.no_room = Some(NoRoom::again(no_room, now_ns));
                Ok(())
            }
            Err(e) => {
                held.retry_at_ns = None;
                let why = format!("the stream could not be joined: {e}");
                held.failed = Some(why.clone());
                Err(why)
            }
        }
    }

    /// After `apply_line` panicked: a failed join, which the resolver joins again.
    pub fn abandon_line(&mut self, action: &Action, why: &str) {
        let (Action::Join { id, .. } | Action::Leave { id }) = action else {
            return;
        };
        self.lines.sources.remove(id);
        if let Action::Join { stream, .. } = action {
            let s = Source {
                held: Held::failed(stream, why),
                used: ChannelSet::NONE,
                comes_ns: None,
                before: None,
                packets: (0, 0),
                sent_ms: 0.0,
            };
            self.lines.sources.insert(*id, s);
        }
    }

    /// The clock of `domain` is started anew ([`Runner::restart_clock`]): the sources timed by the old
    /// one are failed joins, which the resolver joins again.
    pub(super) fn lines_lose_clock(&mut self, domain: u8, why: &str) {
        for s in self.lines.sources.values_mut() {
            if s.held.domain == Some(domain) {
                s.held = Held {
                    second: s.held.second.take(),
                    ..Held::failed(&s.held.stream.clone(), why)
                };
                (s.comes_ns, s.before) = (None, None);
            }
        }
        self.lines.going.clear();
        self.lines.bound(0);
    }

    /// The channels the lines carry of a source now.
    pub fn use_for_lines(&mut self, id: u32, used: ChannelSet) {
        let Some(s) = self.lines.sources.get(&id).filter(|s| s.used != used) else {
            return;
        };
        let more = needs(&s.held.stream, used);
        self.lines.bound(more);
        if let Some(s) = self.lines.sources.get_mut(&id) {
            let session = s.held.session.as_ref();
            // Refused, it is asked again at the next pass; the tap says why.
            if session.is_none_or(|session| session.use_channels(used).is_ok()) {
                s.used = used;
            }
        }
        self.lines.bound(0);
    }

    /// One report and one sample for each source, as [`Runner::reports`] gives them for the patch's
    /// joins. "Playing" is that its packets come and can be sent on.
    pub fn line_reports(&mut self, now_ns: i64) -> Vec<(u32, Report, Sample)> {
        let mut out = Vec::with_capacity(self.lines.sources.len());
        let had = self.lines.going.len();
        self.lines.going.retain(|g| now_ns < g.until_ns);
        if had > self.lines.going.len() {
            self.lines.bound(0);
        }
        for id in self.line_sources() {
            let Some(mut s) = self.lines.sources.remove(&id) else {
                continue;
            };
            let clock = s.held.domain.and_then(|d| self.ptp.get(&d));
            let ptp = clock.map(|c| c.service.clone());
            let due = s.held.waiting.as_ref().filter(|w| now_ns >= w.at_ns);
            if let Some(action) = due.map(|w| w.action.clone()) {
                let used = s.used;
                if let Err(line) = self.join_line(id, &action, used, Some(s)) {
                    self.lines.notes.push((id, of_stream(line)));
                }
                match self.lines.sources.remove(&id) {
                    Some(again) => s = again,
                    None => continue,
                }
            }
            let locked = ptp.as_ref().is_some_and(|p| p.clock().is_some());
            let held_for = s.held.wait_until_ns;
            let waited = held_for.is_some_and(|until| locked || now_ns >= until);
            let none = s.held.session.is_none();
            let room = s.held.no_room.is_some_and(|n| none && now_ns >= n.again_ns);
            if waited || room {
                let started = self.start_line(&mut s, ptp.clone(), 0, now_ns);
                // Of one that failed the report says why.
                if let (Err(line), None) = (started, &s.held.failed) {
                    self.lines.notes.push((id, of_stream(line)));
                }
            }
            if s.held.listening {
                s.held.ear.read(now_ns);
            } else {
                s.held.look(self.interfaces(), now_ns);
            }
            self.both_paths(&mut s, ptp.clone(), now_ns);
            let session = s.held.session.as_ref();
            if s.comes_ns.is_none() && session.is_some_and(|s| s.last_packet_ns().is_some()) {
                s.comes_ns = Some(now_ns);
            }
            let over = s.before.is_some_and(|(_, since)| {
                let waited = now_ns.saturating_sub(since);
                waited >= OUTGOING_NS + CHANGES_OVER_NS || s.is_ready(CHANGES_OVER_NS, now_ns)
            });
            if over {
                s.before = None;
                s.held.replaced.clear();
            }
            let (mut report, mut sample) =
                report(&Cards::default(), &mut s.held, ptp.as_deref(), now_ns);
            let sends = |session: &ReceiveSession| {
                let held = !session.stream_timed() && !session.anchor().read().playing;
                session.last_packet_ns().is_some() && !held
            };
            let replaced = s.held.replaced.iter().map(|(_, s)| s);
            let sessions = s.held.session.iter().chain(replaced);
            report.playing = sessions.into_iter().any(sends);
            report.beside = window_beside(&mut self.beside, id, self.interface, now_ns);
            report.no_room = report.no_room.map(|_| how_many(s.used));
            // It has no player: what comes counts as played. (Whether it goes out, the line says.)
            let (number, had) = s.packets;
            let new = match number == sample.session {
                true => sample.packets.saturating_sub(had),
                false => sample.packets,
            };
            s.packets = (sample.session, sample.packets);
            let rate = f64::from(sample.rate.max(1));
            s.sent_ms += new as f64 * f64::from(sample.packet_frames) * 1_000.0 / rate;
            sample.played_ms = s.sent_ms;
            sample.feed = sample.session;
            sample.margin_ms = (new > 0).then_some(1_000.0);
            out.push((id, report, sample));
            self.lines.sources.insert(id, s);
        }
        if !out.is_empty() {
            self.lines.bound(0);
        }
        out
    }

    /// A source on one path of two, as the other could not be joined: both are tried again, and the
    /// session on both takes the place of this one with no break.
    fn both_paths(&mut self, s: &mut Source, ptp: Option<Arc<PtpService>>, now_ns: i64) {
        let held = &mut s.held;
        let due = held.session.is_some() && held.retry_at_ns.is_some_and(|at| now_ns >= at);
        let Some(second) = held.second.clone().filter(|_| due) else {
            return;
        };
        let mut options = ReceiveOptions::default();
        options.stream_clock = held.stream_clock;
        options.used = s.used;
        // `s` is not among the sources now: what it holds counts too.
        let mine = held.session.as_ref().map_or(0, |s| s.buffer_bytes() as u64);
        self.lines.bound(mine + needs(&held.stream, s.used));
        match open_both(self.interfaces(), held, &second, ptp, options) {
            Ok(session) => {
                (held.second_refused, held.alone, held.retry_at_ns) = (None, None, None);
                s.before = Some((held.session_number, now_ns));
                let (number, old) = (held.session_number, held.session.replace(session));
                held.replaced = old.map(|old| (number, old)).into_iter().collect();
                held.session_number = next_number();
                (held.started_ns, s.comes_ns) = (now_ns, None);
            }
            Err(e) => {
                held.second_refused = Some(match e.kind() {
                    std::io::ErrorKind::OutOfMemory => ONE_PATH_NO_MEMORY.to_string(),
                    _ => e.to_string(),
                });
                let (least, most) = self.second_retry_ns;
                held.retry_wait_ns = held.retry_wait_ns.saturating_mul(2).clamp(least, most);
                held.retry_at_ns = Some(now_ns.saturating_add(held.retry_wait_ns));
            }
        }
    }

    /// The session a line is to send a source on from now: its newest, or, until that has had packets
    /// for `shift_ns`, the one it takes the place of. None: it has none.
    pub(crate) fn line_session(&self, id: u32, shift_ns: i64, now_ns: i64) -> Option<u64> {
        let s = self.lines.sources.get(&id).filter(|s| !s.held.listening)?;
        let waits = |since: i64| now_ns.saturating_sub(since) < OUTGOING_NS;
        match s.before {
            Some((old, since)) if !s.is_ready(shift_ns, now_ns) && waits(since) => Some(old),
            _ => s.held.session.as_ref().map(|_| s.held.session_number),
        }
    }

    /// Whether the newest session of a source has had packets for `shift_ns`: from then on a tap of it has
    /// what a relay needs.
    pub(crate) fn line_is_ready(&self, id: u32, shift_ns: i64, now_ns: i64) -> bool {
        let s = self.lines.sources.get(&id);
        s.is_some_and(|s| s.is_ready(shift_ns, now_ns))
    }

    /// Channel `channel` (from 1) of the session numbered `session` of a source, for a relay.
    pub(crate) fn line_tap(&mut self, id: u32, session: u64, channel: u16) -> Result<Tap, Words> {
        let gone = || Words::from("its session has just ended");
        let s = self.lines.sources.get(&id).ok_or_else(gone)?;
        let one = needs(&s.held.stream, ChannelSet::of([0]));
        let old = s.before.filter(|(number, _)| *number == session);
        let session = match old {
            Some(_) => s.held.replaced.first().map(|(_, s)| s),
            None => s.held.session.as_ref(),
        };
        // One that nobody used yet takes memory.
        self.lines.bound(one);
        let tap = session.ok_or_else(gone)?.tap(channel.wrapping_sub(1));
        self.lines.bound(0);
        tap.map_err(|e| entry!(Error, Stream, "{}", line::other(e)))
    }

    /// Listens to who sends at a line's address from now on, as closely as `how` says; or no more.
    pub fn listen_at_line(&mut self, id: u32, at: Option<(Ipv4Addr, u16)>, how: Listening) {
        let Some(at) = at else {
            self.lines.ears.remove(&id);
            return;
        };
        match self.lines.ears.get_mut(&id).filter(|e| e.at == at) {
            Some(ear) => (ear.how, ear.next_ns) = (how, 0),
            None => {
                self.lines.ears.insert(id, LineEar::new(at, how));
            }
        }
    }

    /// What there is to say of the lines and their sources since the last call.
    pub fn take_line_notes(&mut self) -> Vec<(u32, Words)> {
        std::mem::take(&mut self.lines.notes)
    }

    /// The windows of listening that have ended, each with who was heard in it. An ear that cannot
    /// be opened tells none, and says why.
    pub fn line_windows(&mut self, now_ns: i64) -> Vec<(u32, Vec<LineHeard>)> {
        let mut out = Vec::new();
        let clock = self.ptp.get(&self.domain).and_then(|c| c.service.clock());
        for (id, ear) in &mut self.lines.ears {
            match ear.step(self.interface, clock, now_ns) {
                Some(Ok(heard)) => out.push((*id, heard)),
                Some(Err(why)) => {
                    let why = line::other(why);
                    let line = entry!(Warn, Stream, "nobody can be heard at its address: {}", why);
                    self.lines.notes.push((*id, line));
                }
                None => {}
            }
        }
        out
    }

    /// Which of these channels of the lines' sources (a subscription and a channel from 1, for each channel
    /// of a line) had audio in the last window's length, a bit each: what a line that another computer
    /// sends would have from this one.
    pub fn line_sounds(&self, of: &[Option<(u32, u16)>]) -> u8 {
        let mut out = 0;
        for (n, (id, channel)) in (0..8).zip(of).filter_map(|(n, of)| Some((n, (*of)?))) {
            let source = self.lines.sources.get(&id);
            let session = source.and_then(|s| s.held.session.as_ref());
            let Some(session) = session.filter(|s| !s.stream_timed()) else {
                continue;
            };
            let mut reader = session.reader().of_channels(&[channel.wrapping_sub(1)]);
            let Some(head) = reader.head() else {
                continue;
            };
            let (mut samples, mut marks) = ([0.0f32; 480], [FrameState::NotHeld; 480]);
            let mut chunks = (1..=SOUNDS_FRAMES / 480).map(|k| {
                reader.read_marked(head.wrapping_sub(k * 480), &mut samples, &mut marks);
                let mut all = samples.iter().zip(&marks);
                all.any(|(s, m)| *s != 0.0 && *m == FrameState::Audio)
            });
            if chunks.any(|sounds| sounds) {
                out |= 1 << n;
            }
        }
        out
    }

    /// The lines' sessions and ears end with the engine.
    pub(super) fn stop_lines(&mut self) {
        for id in std::mem::take(&mut self.lines.sources).keys() {
            self.beside.remove(id);
        }
        self.lines.ears.clear();
        self.lines.going.clear();
    }
}

/// What stands in the way of a source, from the system or a library: private as a whole.
fn of_stream(why: String) -> Words {
    Words::from(why).of(Area::Stream).at(Level::Error)
}

#[cfg(test)]
mod tests;

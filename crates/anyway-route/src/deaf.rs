// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

//! Whether the send domain's clock can hear the network's PTP, and so whether it may lead.
//!
//! A clock that may serve listens, hears no better leader, and serves (Anyway Stream's best
//! leader choice). That choice is only as good as what comes in: where the machine drops PTP
//! arrivals (a firewall that does not let UDP 319 and 320 in, as Fedora's default zone does), the
//! clock hears nothing, serves, and the network has a second leader beside its grandmaster. Its
//! Announces and Syncs go out, so every other clock sees a rival; it never sees the grandmaster,
//! so it never gives way.
//!
//! Two signs, either of which keeps the clock from leading (it is started again to follow only):
//!
//! - **Nothing comes in at all.** A serving clock hears its own messages back (multicast loopback
//!   is on), and a firewall that drops PTP drops that copy too (checked on Fedora's firewalld: a
//!   multicast datagram looped back to a port the zone does not open is not received, one to an
//!   open port is). So a clock that has served for [`DEAF_MS`] and has received not one message
//!   on its ports, its own included, cannot hear the network. Judged on Linux only, where that is
//!   known to hold; elsewhere only the second sign is.
//! - **Another grandmaster is in use, and none of its messages come in.** A stream announced from
//!   another address names, in its `ts-refclk`, the PTP grandmaster it is timed by. If this
//!   engine has never heard another clock (in any domain), or the stream began to name that
//!   grandmaster more than [`NEWS_MS`] after it last did, the grandmaster lives where this clock
//!   does not hear it: the choice of the best leader cannot be made, and the clock must not lead.
//!
//! **A leader that is gone is not one that is unheard.** Its name stands in announcements for
//! minutes after it died. An engine that heard other clocks until then knows that PTP reaches it,
//! and an announcement that was there before says nothing new; so it leads, if it is the best of
//! those left (IEEE 1588-2019 9.2.6.12, 9.3).
//!
//! What this cannot tell apart, and what the engine does then:
//!
//! - PTP stops reaching a running engine while its own messages still come back (a switch that
//!   drops the multicast group, on Linux too; a firewall outside Linux), and the grandmaster lives:
//!   it looks as if the leader died, and the engine leads, until a stream begins to name the
//!   grandmaster anew. The lesser harm: it announces its true quality, so every clock that hears
//!   both keeps to the better one. But this engine's own streams are on another time, and it plays
//!   the grandmaster's streams by its own clock, which drifts from that, for as long as their
//!   announcement stands. Following only would silence every engine of a network each time a leader
//!   dies.
//! - A grandmaster died before this engine started, no other clock is there, and a device still
//!   announces a stream timed by it: the engine follows only, and is tried again now and then.
//!   It has never heard anybody, so a firewall is as likely, and a second leader beside a living
//!   grandmaster would last. With any other clock on the network it hears that one, and leads.
//!   The same for an engine alone whose grandmaster died while it ran, when the announcement timed
//!   out and is found again minutes later: that is a stream that names it anew. It follows only,
//!   up to 306 s without a clock at a time, as it did before.
//!
//! A clock kept from leading follows only, and may lead again once it hears another clock's
//! messages ([`HEARD_AGAIN`] of them, and with a wait that doubles between the times it is
//! started), or, for the second sign, once no stream names another grandmaster.

use std::collections::BTreeMap;
use std::net::{IpAddr, Ipv4Addr};

use anyway_stream::browse::StreamEvent;
use anyway_stream::proto::ptp::ClockIdentity;
use anyway_stream::proto::sdp::RefClock;
use anyway_stream::ptp_service::ReceiveCounts;

/// How long a serving clock may hear nothing before it is found deaf: five of its Announces (one
/// a second), past the listening it does before serving.
pub const DEAF_MS: u64 = 5_000;

/// How long after the last message of another clock a stream that begins to name a grandmaster is
/// still old news: a device may name the leader it lost a while after losing it (its clock's
/// timeout, 6 to 7 s, the 3 s the engine holds a lost lock, and the way of the announcement).
pub const NEWS_MS: u64 = 30_000;

/// How long after a clock was started again for its hearing it may be started again to lead, or
/// tried again: the first wait, doubled while it flips back, to the most.
pub const RESTART_WAIT_MS: (u64, u64) = (30_000, 300_000);

/// The grandmasters streams on the network say they are timed by, by announcement: what each
/// stream announced from another address than the engine's names in its `ts-refclk`, as
/// (grandmaster, domain).
#[derive(Debug, Default)]
pub struct TimedBy {
    by_key: BTreeMap<String, Vec<Named>>,
}

/// A grandmaster an announcement names, and since when it has.
#[derive(Debug, Clone, Copy)]
struct Named {
    grandmaster: ClockIdentity,
    domain: u8,
    since_ms: u64,
}

impl TimedBy {
    /// Takes in discovery's events: a Found replaces what its announcement said before (a new
    /// version of a session is found again under the same key), a Lost removes it. Streams
    /// announced from `own` (this engine's sends) are left out. An announcement found again that
    /// names the grandmaster it named before has named it since then.
    pub fn note(&mut self, events: &[StreamEvent], own: Ipv4Addr, now_ms: u64) {
        let mut before = BTreeMap::new();
        for event in events {
            let key = event.key().to_string();
            match event {
                StreamEvent::Found { stream, from, .. } => {
                    let before = before
                        .entry(key.clone())
                        .or_insert_with(|| self.by_key.remove(&key).unwrap_or_default());
                    if *from == IpAddr::V4(own) {
                        continue;
                    }
                    if let RefClock::Ptp {
                        grandmaster,
                        domain,
                    } = stream.ref_clock
                    {
                        let named = self.by_key.entry(key).or_default();
                        let same = |n: &&Named| n.grandmaster == grandmaster && n.domain == domain;
                        if !named.iter().any(|n| same(&n)) {
                            named.push(Named {
                                grandmaster,
                                domain,
                                since_ms: before.iter().find(same).map_or(now_ms, |n| n.since_ms),
                            });
                        }
                    }
                }
                StreamEvent::Lost { .. } => {
                    self.by_key.remove(&key);
                }
                _ => {}
            }
        }
    }

    /// A grandmaster in `domain` other than `own` that a stream on the network names, if any.
    pub fn other_grandmaster(&self, domain: u8, own: ClockIdentity) -> Option<ClockIdentity> {
        self.others(domain, own).next().map(|n| n.grandmaster)
    }

    /// As [`TimedBy::other_grandmaster`], but only one whose naming is a sign of its life to a
    /// clock that last heard another clock at `heard_ms` (None: never): a stream began to name it
    /// more than [`NEWS_MS`] after that, and has for [`DEAF_MS`]. An announcement that was there
    /// before, and only still stands, says nothing: the grandmaster it names may have died since.
    pub fn grandmaster_in_use(
        &self,
        domain: u8,
        own: ClockIdentity,
        heard_ms: Option<u64>,
        now_ms: u64,
    ) -> Option<ClockIdentity> {
        self.others(domain, own)
            .find(|n| {
                now_ms.saturating_sub(n.since_ms) >= DEAF_MS
                    && heard_ms.is_none_or(|at| n.since_ms > at.saturating_add(NEWS_MS))
            })
            .map(|n| n.grandmaster)
    }

    fn others(&self, domain: u8, own: ClockIdentity) -> impl Iterator<Item = &Named> {
        self.by_key
            .values()
            .flatten()
            .filter(move |n| n.domain == domain && n.grandmaster != own)
    }
}

/// Messages of other clocks a PTP service has heard: Announces, Syncs, Follow_Ups and
/// Delay_Resps of its domain, and anything of another domain.
pub fn foreign_heard(c: &ReceiveCounts) -> u64 {
    c.announces_heard
        .saturating_add(c.syncs_heard)
        .saturating_add(c.follow_ups_heard)
        .saturating_add(c.delay_resps_heard)
        .saturating_add(c.other_domain)
}

/// What one clock (one service; a new one starts it over) has heard, and since when it serves.
#[derive(Debug, Default)]
pub struct Hearing {
    service: usize,
    received: u64,
    foreign: u64,
    started_ms: u64,
    /// When the received count last rose (anything at all, its own messages back included).
    received_at_ms: Option<u64>,
    /// When the count of other clocks' messages last rose.
    foreign_at_ms: Option<u64>,
    /// Since when it has been the leader, while it is.
    leader_since_ms: Option<u64>,
    /// Other clocks' messages counted at the first reading of this clock.
    foreign_base: u64,
    /// When another clock's message last came in, on this clock or one before it (at least
    /// HEARD_AGAIN of them on that clock). The only thing kept when the clock is started again:
    /// the network's PTP reached this engine until then. A count first read late (a clock that
    /// only followed, then taken for the sends) is taken as heard at that reading.
    heard_ms: Option<u64>,
}

/// Other clocks' messages a clock kept from leading must hear (within DEAF_MS of the last) before
/// it may lead again: one stray datagram is not hearing the network.
pub const HEARD_AGAIN: u64 = 3;

/// What the engine should do with its send domain's clock.
#[derive(Debug, PartialEq, Eq)]
pub enum Verdict {
    /// As it is.
    Stay,
    /// Start it again to follow only: it cannot hear the network.
    FollowOnly(Deaf),
    /// It was kept from leading and may lead again.
    MayLead(Heard),
}

/// Why a clock cannot hear the network.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Deaf {
    /// Nothing came in at all, its own messages back included.
    NothingReceived,
    /// No other clock's message came in, and a stream on the network names this grandmaster.
    Unheard(ClockIdentity),
}

/// Why a clock kept from leading may lead again.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Heard {
    /// Another clock's messages come in.
    Others,
    /// No stream names another grandmaster any more.
    NoOtherGrandmaster,
    /// Not heard, but tried again: the engine starts a clock kept from leading again to serve,
    /// now and then, to see whether it still hears nothing (a firewall opened on a network with
    /// no other clock is otherwise never seen).
    TryAgain,
}

impl Hearing {
    /// Takes in a reading of the clock `service` (a number the engine gives each clock it
    /// holds, to tell a new one): its receive counts and whether it is the leader now.
    pub fn read(&mut self, service: usize, counts: &ReceiveCounts, leader: bool, now_ms: u64) {
        let foreign = foreign_heard(counts);
        if self.service != service {
            *self = Hearing {
                service,
                started_ms: now_ms,
                foreign_base: foreign,
                heard_ms: self.heard_ms,
                ..Hearing::default()
            };
        }
        if counts.received > self.received {
            self.received = counts.received;
            self.received_at_ms = Some(now_ms);
        }
        if foreign > self.foreign {
            self.foreign = foreign;
            self.foreign_at_ms = Some(now_ms);
            if foreign >= HEARD_AGAIN {
                self.heard_ms = Some(now_ms);
            }
        }
        self.leader_since_ms = if leader {
            Some(self.leader_since_ms.unwrap_or(now_ms))
        } else {
            None
        };
    }

    /// Whether another clock's message came in within DEAF_MS.
    fn others_lately(&self, now_ms: u64) -> bool {
        self.foreign_at_ms
            .is_some_and(|at| now_ms.saturating_sub(at) < DEAF_MS)
    }

    /// Whether it hears other clocks: HEARD_AGAIN of their messages since it was first read,
    /// the last within DEAF_MS.
    fn hears_others(&self, now_ms: u64) -> bool {
        self.others_lately(now_ms) && self.foreign.saturating_sub(self.foreign_base) >= HEARD_AGAIN
    }

    /// The verdict now. `kept` is why the clock is already kept from leading, if it is; `other`
    /// is another grandmaster of its domain: for a clock kept, any that a stream names
    /// ([`TimedBy::other_grandmaster`]), and for one that is not, only one that is in use as far
    /// as this engine can tell ([`TimedBy::grandmaster_in_use`]); `loopback_judged` is whether a clock that receives
    /// nothing at all, its own messages included, is judged deaf (Linux); `pinned` is whether
    /// the clock is pinned primary or backup, which the second sign (a stream naming another
    /// grandmaster, which may be stale or from another network) does not demote: only
    /// receiving nothing at all does. A clock kept because nothing came in at all may lead
    /// again only once another clock's messages come in: no stream naming another grandmaster
    /// does not make it hear (the engine also tries it again now and then; see engine.rs).
    pub fn verdict(
        &self,
        kept: Option<Deaf>,
        other: Option<ClockIdentity>,
        loopback_judged: bool,
        pinned: bool,
        now_ms: u64,
    ) -> Verdict {
        if let Some(why) = kept {
            if self.hears_others(now_ms) {
                return Verdict::MayLead(Heard::Others);
            }
            if other.is_none() && matches!(why, Deaf::Unheard(_)) {
                return Verdict::MayLead(Heard::NoOtherGrandmaster);
            }
            return Verdict::Stay;
        }
        let Some(since) = self.leader_since_ms else {
            return Verdict::Stay;
        };
        if now_ms.saturating_sub(since) < DEAF_MS {
            return Verdict::Stay;
        }
        // Nothing since it began to serve, its own Announces back included.
        let nothing = self.received_at_ms.is_none_or(|at| at < since);
        if loopback_judged && nothing {
            return Verdict::FollowOnly(Deaf::NothingReceived);
        }
        let others_since_serving = self.foreign_at_ms.is_some_and(|at| at >= since);
        match other {
            Some(gm) if !pinned && !others_since_serving && !self.others_lately(now_ms) => {
                Verdict::FollowOnly(Deaf::Unheard(gm))
            }
            _ => Verdict::Stay,
        }
    }

    /// Since when this clock has been read, for a line.
    pub fn started_ms(&self) -> u64 {
        self.started_ms
    }
}

/// One reading of the send domain's clock.
pub struct Reading {
    /// The number the engine gives each clock it holds, to tell a new one.
    pub service: usize,
    pub counts: ReceiveCounts,
    pub identity: ClockIdentity,
    /// Whether it is the leader now.
    pub leader: bool,
}

/// Whether the send domain's clock may lead, kept from one clock to the next.
#[derive(Debug, Default)]
pub struct Guard {
    hearing: Hearing,
    /// Why the clock is kept from leading, while it is.
    kept: Option<Deaf>,
    /// When it was last started again for its hearing.
    restarted_at_ms: Option<u64>,
    /// The doublings of RESTART_WAIT_MS since it last flipped back.
    doubled: u32,
}

impl Guard {
    /// The clock is kept from leading: it follows only.
    pub fn kept(&self) -> bool {
        self.kept.is_some()
    }

    /// Nothing needs the clock any more; its next start is judged afresh.
    pub fn let_go(&mut self) {
        if self.kept.take().is_some() {
            self.doubled = 0;
        }
    }

    fn restart_wait_ms(&self) -> u64 {
        (RESTART_WAIT_MS.0 << self.doubled.min(8)).min(RESTART_WAIT_MS.1)
    }

    /// Takes in a reading. Some when the clock must be started again now, to follow only or to
    /// lead if it is the best ([`Guard::kept`] says which), with the line that says why.
    pub fn judge(
        &mut self,
        clock: &Reading,
        timed_by: &TimedBy,
        domain: u8,
        loopback_judged: bool,
        pinned: bool,
        now_ms: u64,
    ) -> Option<String> {
        self.hearing
            .read(clock.service, &clock.counts, clock.leader, now_ms);
        let other = if self.kept() {
            timed_by.other_grandmaster(domain, clock.identity)
        } else {
            timed_by.grandmaster_in_use(domain, clock.identity, self.hearing.heard_ms, now_ms)
        };
        let mut verdict = self
            .hearing
            .verdict(self.kept, other, loopback_judged, pinned, now_ms);
        let since_restart = self.restarted_at_ms.map(|at| now_ms.saturating_sub(at));
        let waited = since_restart.is_none_or(|ms| ms >= self.restart_wait_ms());
        // Kept, and not heard: tried again now and then (automatic only: a pinned clock that
        // served to try would take the lead), so that a firewall opened on a network with no
        // other clock is seen.
        if verdict == Verdict::Stay && self.kept() && !pinned && waited {
            verdict = Verdict::MayLead(Heard::TryAgain);
        }
        let line = match verdict {
            Verdict::Stay => return None,
            // At once.
            Verdict::FollowOnly(why) => {
                self.kept = Some(why);
                deaf_line(why, domain)
            }
            // Only after the wait, doubling while it flips back, so that the streams of its
            // domain are not left again and again.
            Verdict::MayLead(_) if !waited => return None,
            Verdict::MayLead(why) => {
                self.kept = None;
                heard_line(why, domain)
            }
        };
        self.doubled = match since_restart {
            Some(ms) if ms < RESTART_WAIT_MS.1 * 2 => (self.doubled + 1).min(8),
            _ => 0,
        };
        self.restarted_at_ms = Some(now_ms);
        Some(line)
    }
}

/// The line said when the clock is kept from leading.
pub fn deaf_line(why: Deaf, domain: u8) -> String {
    let (what, cause) = match why {
        Deaf::NothingReceived => (
            format!(
                "its clock in PTP domain {domain} has served for {} s and received nothing on UDP ports 319 and 320, not even its own messages back",
                DEAF_MS / 1000
            ),
            "PTP from the network does not reach it".to_string(),
        ),
        Deaf::Unheard(gm) => (
            format!(
                "a stream on the network names grandmaster {gm} in PTP domain {domain}, and its clock has not heard that grandmaster, nor any other clock since the stream began to name it"
            ),
            format!(
                "Either PTP from the network does not reach it, or {gm} is gone and the stream's announcement is out of date"
            ),
        ),
    };
    format!(
        "the engine's clock does not lead, and follows only: {what}. {cause}, so it cannot tell whether a better leader is there; a firewall that does not let UDP 319 and 320 in does this (firewalld: firewall-cmd --permanent --add-port=319-320/udp, then firewall-cmd --reload). It may lead again once it hears another clock, and it is tried again now and then (from 30 s apart to 5 min)"
    )
}

/// The line said when it may lead again.
pub fn heard_line(why: Heard, domain: u8) -> String {
    match why {
        Heard::Others => format!(
            "the engine's clock hears other clocks in PTP domain {domain} again: it is started again, to lead if it is the best"
        ),
        Heard::NoOtherGrandmaster => format!(
            "no stream on the network names another grandmaster in PTP domain {domain} now: the engine's clock is started again, to lead if it hears no better one"
        ),
        Heard::TryAgain => format!(
            "the engine's clock in PTP domain {domain} is started again to see whether it hears the network now: it leads if it does and hears no better clock, and follows only again if it does not"
        ),
    }
}

#[cfg(test)]
mod simulated;

#[cfg(test)]
mod tests {
    use super::*;

    fn gm(last: u8) -> ClockIdentity {
        ClockIdentity([0x02, 0, 0, 0xFF, 0xFE, 0, 0, last])
    }

    fn counts(received: u64, foreign: u64) -> ReceiveCounts {
        // `#[non_exhaustive]`: built from the default.
        let mut c = ReceiveCounts::default();
        c.received = received;
        c.announces_heard = foreign;
        c
    }

    /// A clock that serves from `at` and is read every second to `until` with the counts given.
    fn serve(h: &mut Hearing, from: u64, until: u64, c: impl Fn(u64) -> ReceiveCounts) {
        let mut t = from;
        while t <= until {
            h.read(1, &c(t), true, t);
            t += 1_000;
        }
    }

    #[test]
    fn a_clock_that_receives_nothing_at_all_is_kept_from_leading_on_linux_only() {
        let mut h = Hearing::default();
        serve(&mut h, 0, 4_000, |_| counts(0, 0));
        assert_eq!(
            h.verdict(None, None, true, false, 4_000),
            Verdict::Stay,
            "not yet"
        );
        serve(&mut h, 5_000, 5_000, |_| counts(0, 0));
        assert_eq!(
            h.verdict(None, None, true, false, 5_000),
            Verdict::FollowOnly(Deaf::NothingReceived)
        );
        // Where loopback is not judged, nothing received alone is no sign.
        assert_eq!(h.verdict(None, None, false, false, 5_000), Verdict::Stay);
    }

    #[test]
    fn a_clock_that_hears_its_own_messages_back_and_nobody_else_leads() {
        // A lone leader on a network with no other clock: its own Announces come back.
        let mut h = Hearing::default();
        serve(&mut h, 0, 20_000, |t| counts(t / 100, 0));
        assert_eq!(h.verdict(None, None, true, false, 20_000), Verdict::Stay);
    }

    #[test]
    fn a_clock_that_hears_no_other_while_a_stream_names_another_grandmaster_is_kept() {
        let mut h = Hearing::default();
        // Its own messages come back (no firewall on loopback), nothing of the grandmaster.
        serve(&mut h, 0, 6_000, |t| counts(t / 100, 0));
        assert_eq!(
            h.verdict(None, Some(gm(1)), true, false, 6_000),
            Verdict::FollowOnly(Deaf::Unheard(gm(1)))
        );
        // A pinned clock is not demoted on that sign alone.
        assert_eq!(
            h.verdict(None, Some(gm(1)), true, true, 6_000),
            Verdict::Stay
        );
        // With no stream naming another grandmaster, it leads.
        assert_eq!(h.verdict(None, None, true, false, 6_000), Verdict::Stay);
    }

    #[test]
    fn a_clock_that_hears_other_clocks_leads_by_the_leader_choice() {
        // It hears another (worse) clock's Announces: the leader choice is made on what it hears.
        let mut h = Hearing::default();
        serve(&mut h, 0, 10_000, |t| counts(t / 100, t / 1_000));
        assert_eq!(
            h.verdict(None, Some(gm(1)), true, false, 10_000),
            Verdict::Stay
        );
    }

    #[test]
    fn a_follower_is_never_judged() {
        let mut h = Hearing::default();
        for t in (0..=20_000).step_by(1_000) {
            h.read(1, &counts(0, 0), false, t);
        }
        assert_eq!(
            h.verdict(None, Some(gm(1)), true, false, 20_000),
            Verdict::Stay
        );
    }

    #[test]
    fn a_clock_kept_from_leading_may_lead_once_it_hears_another_or_nobody_is_named() {
        let mut h = Hearing::default();
        h.read(2, &counts(0, 0), false, 0);
        h.read(2, &counts(0, 0), false, 10_000);
        let unheard = Some(Deaf::Unheard(gm(1)));
        let nothing = Some(Deaf::NothingReceived);
        assert_eq!(
            h.verdict(unheard, Some(gm(1)), true, false, 10_000),
            Verdict::Stay
        );
        assert_eq!(
            h.verdict(unheard, None, true, false, 10_000),
            Verdict::MayLead(Heard::NoOtherGrandmaster)
        );
        // Kept because nothing came in at all: no stream naming a grandmaster is no hearing.
        assert_eq!(h.verdict(nothing, None, true, false, 10_000), Verdict::Stay);
        // One stray message is not hearing the network.
        h.read(2, &counts(1, 1), false, 10_500);
        assert_eq!(
            h.verdict(unheard, Some(gm(1)), true, false, 10_500),
            Verdict::Stay
        );
        // The firewall is opened: the grandmaster's Announces come in.
        h.read(2, &counts(3, 3), false, 11_000);
        for kept in [unheard, nothing] {
            assert_eq!(
                h.verdict(kept, Some(gm(1)), true, false, 11_000),
                Verdict::MayLead(Heard::Others)
            );
        }
        // And once they stop for DEAF_MS, it is kept as it was.
        h.read(2, &counts(3, 2), false, 16_000);
        assert_eq!(
            h.verdict(nothing, Some(gm(1)), true, false, 16_000),
            Verdict::Stay
        );
    }

    #[test]
    fn a_new_clock_starts_the_reading_over() {
        let mut h = Hearing::default();
        serve(&mut h, 0, 10_000, |_| counts(0, 0));
        // Started again (another service): it has not served yet.
        h.read(9, &counts(0, 0), false, 11_000);
        assert_eq!(h.verdict(None, None, true, false, 11_000), Verdict::Stay);
        assert_eq!(h.started_ms(), 11_000);
    }

    #[test]
    fn streams_name_grandmasters_by_announcement_and_own_streams_are_left_out() {
        use anyway_stream::browse::{SessionKey, Via};
        use anyway_stream::proto::sdp::Sdp;
        let sdp = |gm: &str, domain: u8| {
            format!(
                "v=0\r\no=- 1 1 IN IP4 192.0.2.2\r\ns=a\r\nc=IN IP4 239.69.0.1/32\r\nt=0 0\r\nm=audio 5004 RTP/AVP 96\r\na=rtpmap:96 L24/48000/2\r\na=ptime:1\r\na=ts-refclk:ptp=IEEE1588-2008:{gm}:{domain}\r\na=mediaclk:direct=0\r\n"
            )
        };
        let found = |gm: &str, domain: u8, from: [u8; 4], id: u64| {
            let stream = Sdp::parse(&sdp(gm, domain))
                .unwrap()
                .streams()
                .into_iter()
                .next()
                .unwrap();
            let from = IpAddr::V4(Ipv4Addr::from(from));
            StreamEvent::Found {
                stream,
                from,
                via: Via::Sap,
                key: SessionKey::Sap {
                    origin: from,
                    session_id: id,
                },
            }
        };
        let own = Ipv4Addr::new(192, 0, 2, 9);
        let mut t = TimedBy::default();
        t.note(
            &[
                found("02-00-00-FF-FE-00-00-01", 0, [192, 0, 2, 2], 1),
                found("02-00-00-FF-FE-00-00-07", 0, [192, 0, 2, 9], 2),
                found("02-00-00-FF-FE-00-00-05", 5, [192, 0, 2, 3], 3),
            ],
            own,
            0,
        );
        assert_eq!(t.other_grandmaster(0, gm(7)), Some(gm(1)));
        assert_eq!(
            t.other_grandmaster(0, gm(1)),
            None,
            "the one named is this clock"
        );
        assert_eq!(t.other_grandmaster(5, gm(7)), Some(gm(5)));
        // A sign of its life to a clock that never heard another, and to none that heard one
        // before the stream named it. The same said again later is no news either.
        t.note(
            &[found("02-00-00-FF-FE-00-00-01", 0, [192, 0, 2, 2], 1)],
            own,
            90_000,
        );
        let in_use = |heard, now| t.grandmaster_in_use(0, gm(7), heard, now);
        assert_eq!(in_use(None, DEAF_MS - 1), None);
        assert_eq!(in_use(None, DEAF_MS), Some(gm(1)));
        assert_eq!(in_use(Some(1_000), 200_000), None);
        // Another stream begins to name it, long after.
        let anew = found("02-00-00-FF-FE-00-00-01", 0, [192, 0, 2, 4], 4);
        t.note(&[anew], own, 90_000);
        let in_use = |heard| t.grandmaster_in_use(0, gm(7), heard, 200_000);
        assert_eq!(in_use(Some(1_000)), Some(gm(1)));
        assert_eq!(in_use(Some(89_000)), None, "heard just before");
        t.note(
            &[StreamEvent::Lost {
                name: "a".into(),
                from: IpAddr::V4(Ipv4Addr::new(192, 0, 2, 4)),
                via: Via::Sap,
                key: SessionKey::Sap {
                    origin: IpAddr::V4(Ipv4Addr::new(192, 0, 2, 4)),
                    session_id: 4,
                },
            }],
            own,
            200_000,
        );
        // A new version of the session names this clock: no other grandmaster then.
        t.note(
            &[found("02-00-00-FF-FE-00-00-07", 0, [192, 0, 2, 2], 1)],
            own,
            0,
        );
        assert_eq!(t.other_grandmaster(0, gm(7)), None);
    }

    /// Two clocks on the loopback, in Anyway Stream's test network (no privilege needed).
    mod on_loopback {
        use std::time::{Duration, Instant};

        use anyway_stream::net::LinkKind;
        use anyway_stream::ordinary_clock::Role;
        use anyway_stream::ptp_service::{PtpConfig, PtpService, TestNetwork};

        use super::*;
        use crate::runner::ptp_config;
        use anyway_route_core::patch::ClockPin;

        fn network(port: u16) -> TestNetwork {
            TestNetwork {
                group: Ipv4Addr::new(239, 255, 80, 78),
                event_port: port,
                general_port: port + 1,
                link: Some(LinkKind::Wired),
            }
        }

        /// The engine's clock in its automatic role, as the runner starts it to serve.
        fn engines(port: u16) -> PtpService {
            PtpService::start_for_test(
                Ipv4Addr::LOCALHOST,
                ptp_config(0, Some(ClockPin::Auto)),
                network(port),
            )
            .expect("a loopback clock starts")
        }

        /// Reads `clock` into `hearing` every 100 ms until `done` says so, or panics at `secs`.
        fn watch(
            clock: &PtpService,
            hearing: &mut Hearing,
            began: Instant,
            secs: u64,
            what: &str,
            mut done: impl FnMut(&Hearing, u64) -> bool,
        ) -> u64 {
            loop {
                let now = began.elapsed().as_millis() as u64;
                let status = clock.status();
                hearing.read(1, &clock.receive_counts(), status.role == Role::Leader, now);
                if done(hearing, now) {
                    return now;
                }
                assert!(now < secs * 1_000, "{what}: not within {secs} s");
                std::thread::sleep(Duration::from_millis(100));
            }
        }

        /// The sign "nothing came in at all" holds only because a serving clock hears its own
        /// messages back: one alone on a network that lets PTP in is never found deaf. That
        /// sign is judged on Linux only, and so is this.
        #[cfg(target_os = "linux")]
        #[test]
        fn a_serving_clock_hears_its_own_messages_back_and_is_not_found_deaf() {
            let clock = engines(42_190);
            let mut hearing = Hearing::default();
            let began = Instant::now();
            watch(
                &clock,
                &mut hearing,
                began,
                30,
                "served for DEAF_MS",
                |h, now| {
                    h.leader_since_ms
                        .is_some_and(|since| now >= since + DEAF_MS + 1_000)
                },
            );
            let counts = clock.receive_counts();
            assert!(counts.own_announces > 0, "{counts:?}");
            assert!(counts.received > 0, "{counts:?}");
            let now = began.elapsed().as_millis() as u64;
            assert_eq!(hearing.verdict(None, None, true, false, now), Verdict::Stay);
        }

        /// The choice of the best leader, as the engine's clock makes it: serving alone, it gives way
        /// to a better clock that appears (here a pinned primary, priority1 1), and follows it.
        #[test]
        fn the_engines_clock_gives_way_to_a_better_leader_that_appears() {
            let ours = engines(42_192);
            let mut hearing = Hearing::default();
            let began = Instant::now();
            watch(&ours, &mut hearing, began, 30, "served alone", |h, _| {
                h.leader_since_ms.is_some()
            });
            let better = PtpService::start_for_test(
                Ipv4Addr::LOCALHOST,
                PtpConfig::prefer(0, 1),
                network(42_192),
            )
            .expect("the better clock starts");
            let gave_way = watch(&ours, &mut hearing, began, 60, "gave way", |_, _| {
                ours.status().role == Role::Follower
            });
            assert_eq!(
                ours.status().grandmaster(),
                Some(better.status().identity),
                "it follows the better clock"
            );
            // And while it follows, it hears it: never found deaf.
            let now = began.elapsed().as_millis() as u64;
            assert!(now >= gave_way);
            assert_eq!(hearing.verdict(None, None, true, false, now), Verdict::Stay);
            assert!(foreign_heard(&ours.receive_counts()) > 0);
        }

        /// What a firewall that drops PTP does: run under a network namespace that drops the
        /// test ports, where the clock hears nothing, its own messages included:
        ///
        /// ```text
        /// unshare -rn sh -c 'ip link set lo up && nft add table inet t &&
        ///   nft add chain inet t in "{ type filter hook input priority 0; }" &&
        ///   nft add rule inet t in udp dport 42194-42195 drop &&
        ///   cargo test -p anyway-route --lib dropped -- --ignored'
        /// ```
        #[test]
        #[ignore = "needs a network namespace whose firewall drops UDP 42194-42195 (see its comment)"]
        fn a_serving_clock_whose_arrivals_are_dropped_is_found_deaf() {
            let clock = engines(42_194);
            let mut hearing = Hearing::default();
            let began = Instant::now();
            watch(&clock, &mut hearing, began, 30, "found deaf", |h, now| {
                h.verdict(None, None, true, false, now)
                    == Verdict::FollowOnly(Deaf::NothingReceived)
            });
            assert_eq!(clock.receive_counts().received, 0);
        }
    }
}

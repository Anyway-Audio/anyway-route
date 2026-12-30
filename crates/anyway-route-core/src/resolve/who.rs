// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

//! Rule 21 of the resolver: who, of those heard on a multicast group, a subscription plays. Pure,
//! and the one place it is decided: [`first`] for the only or first path, [`second`] for the
//! second of two. The live announcements for the group and port decide first, the senders'
//! addresses only where those do not:
//!
//! | Announced there, live | Played |
//! |---|---|
//! | its name alone | a sender its announcements give (the one last played, if they give it), or the one last played there, or the only one heard, whatever its address; one that is new while another was played there before, once it has sent for [`NEWCOMER_MS`], or its name was announced anew since |
//! | another name alone | nobody, and it is said who has the address |
//! | its name and another | a sender its announcements give and the other's do not; else nobody, and it is said |
//! | nothing | the sender last played there; one that is new only as above, and only while nothing says where its unit is: no announcement of its name elsewhere, and no other path that does not carry the same |
//!
//! The sender its announcements give is looked for while another plays under them, and played as
//! soon as it sends. Whom the patch knows is known by an announcement that gives the sender, or by
//! a person ([`is_certain`]); a sender that has only played for long is known in memory alone, for
//! the wait of the next one.
//!
//! After a silence for want of telling who sends (in dispute) no sender is known, and one that
//! sends alone and is not given by its own name's announcement waits as a new one does.
//!
//! A sender confirmed as its own while its name was announced there, with no gap since, plays on
//! in every row, unless the other name is tied to it: the other announcement gives its address and
//! none of its own does, or it is of the origin and session its own was (renamed in place).
//!
//! A bare entry (an address, with no name to go by) takes whoever sends there. A source filter is
//! the sender. The second path's sender is the one that sends the first path's packets (SMPTE ST
//! 2022-7); while nobody is heard on the first, it is decided as the first's would be, but an
//! unknown one only where its own name is announced.

//!
//! The other half of the question, for a group that is this engine's own: who may *send* a Dante
//! output block ([`line`]). Its receivers play whatever comes to the address, so one engine sends
//! it: the one the placement seats there ([`crate::dante::place`]), and of two that meet, the later
//! in the block's fresh order stops at once. Listening tells what announcements cannot: a sender
//! that announces nothing, and another engine that sends the same block.

use std::net::Ipv4Addr;

use anyway_stream_proto::sdp::StreamInfo;

/// How long a window of listening is.
pub const LISTEN_MS: u64 = 100;
/// How long a sender new in the place of the one known has to have been heard, with nothing but
/// the subscription's name announced there (or nothing at all), before it is played. An
/// announcement stays live for up to 300 s after its unit lost its power, so another unit in its
/// place would be taken for it; in this time that one's own announcement comes (senders repeat
/// theirs about every 30 s).
pub const NEWCOMER_MS: u64 = 35_000;

/// One sender heard in a window of [`LISTEN_MS`], with its newest packet's RTP header.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Heard {
    pub from: Ipv4Addr,
    /// Its packets in the window.
    pub packets: u32,
    pub ssrc: u32,
    pub sequence: u16,
    pub timestamp: u32,
}

impl Heard {
    /// Whether it sends a stream, not a stray packet: three packets in a window. Not measured by
    /// the packet time of its description: that may be out of date, or not be given at all.
    pub fn is_steady(&self) -> bool {
        self.packets >= 3
    }

    /// Whether these are the packets of the sender that sent `before`, `ms` earlier, which has sent
    /// on since (heard or not): one SSRC, and sequence numbers and timestamps as far on as that
    /// time, within 2 s. One that has started again counts from anywhere.
    pub fn goes_on(&self, before: &Heard, ms: u64, stream: &StreamInfo) -> bool {
        let packets = ms * 1_000 / stream.packet_time_us().max(1);
        let near = |apart: i64, a_second: u64| apart.unsigned_abs() <= 2 * a_second;
        let sequence = self.sequence.wrapping_sub(before.sequence);
        let sequence = sequence.wrapping_sub(packets as u16) as i16;
        let frames = ms * u64::from(stream.sample_rate) / 1_000;
        let timestamp = self.timestamp.wrapping_sub(before.timestamp);
        let timestamp = timestamp.wrapping_sub(frames as u32) as i32;
        (self.from, self.ssrc) == (before.from, before.ssrc)
            && near(sequence.into(), 1_000_000 / stream.packet_time_us().max(1))
            && near(timestamp.into(), stream.sample_rate.into())
    }

    /// Whether the two send one stream (SMPTE ST 2022-7: the same RTP packets on both paths, one
    /// at most some seconds behind the other): one SSRC, and timestamps as far apart as the
    /// sequence numbers are, at `frames` a packet.
    pub fn is_twin(&self, other: &Heard, frames: u32) -> bool {
        let packets = i32::from(self.sequence.wrapping_sub(other.sequence) as i16);
        let apart = self.timestamp.wrapping_sub(other.timestamp) as i32;
        self.ssrc == other.ssrc && Some(apart) == packets.checked_mul(frames as i32)
    }
}

/// What is known of a group and port a path is sent to.
#[derive(Clone, Debug, Default)]
pub struct Group {
    /// The entry is an address alone: no name counts.
    pub bare: bool,
    /// The only sender the description allows.
    pub filter: Option<Ipv4Addr>,
    /// Whether its own name is announced there, and the addresses those announcements give.
    pub own: Option<Vec<Ipv4Addr>>,
    /// The sender each announcement of its name gives there: its source filter, else its origin.
    pub senders: Vec<Ipv4Addr>,
    /// The other names announced there.
    pub others: Vec<Other>,
    /// Another name that a host announces there for another (rule 25): it takes the address from
    /// nobody, but keeps one that nothing tells from being played there.
    pub hint: Option<String>,
    /// The sender playing there now, confirmed as its own, with no gap since.
    pub confirmed: Option<Ipv4Addr>,
    /// The sender last played there.
    pub known: Option<Ipv4Addr>,
    /// Which is confirmed: by an announcement that gives it, or by a person.
    pub certain: bool,
    /// A person routed it, and who sends now, or next, is what they mean.
    pub vouched: bool,
    /// The addresses where DNS-SD finds the device it is known by.
    pub device: Vec<Ipv4Addr>,
    /// The addresses the device it is known by had, and has left: nobody there is it.
    pub left: Vec<Ipv4Addr>,
    /// Its name is announced somewhere else.
    pub elsewhere: bool,
    /// It fell silent because it could not be told who sends, and nothing has settled it since:
    /// one that sends alone waits, whatever is announced anew.
    pub disputed: bool,
    /// Its name was announced anew since its audio stopped: its unit lives, and need not be the one
    /// known.
    pub alive: bool,
    /// The newcomer that has been heard for [`NEWCOMER_MS`].
    pub waited: Option<Ipv4Addr>,
}

/// Another name announced at a group.
#[derive(Clone, Debug)]
pub struct Other {
    pub name: String,
    /// The addresses its announcement gives.
    pub claims: Vec<Ipv4Addr>,
    /// It is the unit's of the sender confirmed: its origin and session, or its device.
    pub renamed: bool,
    /// Not announced any more as far as is known, but the same announcer's name for the address
    /// before its own, with no withdrawal heard.
    pub before: bool,
}

/// Whom to play, of those heard.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Who {
    Play(Ipv4Addr),
    /// Nobody heard that could be it: go on listening.
    Nobody,
    /// This one sends, in the place of the one known: not yet.
    NotYet(Ipv4Addr),
    /// This one sends, nothing is announced there, and its name is announced (or its other path
    /// is) elsewhere.
    Elsewhere(Ipv4Addr),
    /// Its name is announced from this address, which sends, and not from the source filter's.
    Moved(Ipv4Addr),
    /// This one sends from an address that the device it is known by has left.
    Left(Ipv4Addr),
    /// Several send, and nothing tells which is its own.
    Several(Ipv4Addr),
    /// This other name is announced there, and the sender is not told to be its own.
    Anothers(String),
}

/// Who is played on the only or the first path, of the steady senders `heard`.
pub fn first(g: &Group, heard: &[Heard]) -> Who {
    let gone = heard.iter().find(|h| !g.bare && g.left.contains(&h.from));
    let claimed = |a| g.own.as_ref().is_some_and(|own| own.contains(&a));
    if let Some(gone) = gone {
        let others = heard.iter().filter(|h| !g.left.contains(&h.from));
        return match first(g, &others.copied().collect::<Vec<Heard>>()) {
            Who::Nobody => Who::Left(gone.from),
            // The name is announced from there, and not from where its device is found: that one may
            // have another name by now.
            Who::Play(a) if claimed(gone.from) && !claimed(a) && g.confirmed != Some(a) => {
                Who::Left(gone.from)
            }
            who => who,
        };
    }
    let has = |a: Ipv4Addr| heard.iter().any(|h| h.from == a);
    let of = |list: &[Ipv4Addr]| {
        // The one last played before any other.
        g.known
            .filter(|k| list.contains(k) && has(*k))
            .or_else(|| list.iter().copied().find(|a| has(*a)))
    };
    let play = |a: Option<Ipv4Addr>| a.map_or(Who::Nobody, Who::Play);
    if g.bare {
        let most = heard.iter().max_by_key(|h| h.packets).map(|h| h.from);
        return play(
            g.filter
                .filter(|a| has(*a))
                .or(g.known.filter(|k| g.filter.is_none() && has(*k)))
                .or(most.filter(|_| g.filter.is_none())),
        );
    }
    let own = g.own.as_deref().unwrap_or_default();
    if let Some(a) = g.confirmed.filter(|a| has(*a)) {
        let tied = |o: &Other| !own.contains(&a) && (o.renamed || o.claims.contains(&a));
        match g.others.iter().find(|o| tied(o)) {
            None => return Who::Play(a),
            Some(o) => return Who::Anothers(o.name.clone()),
        }
    }
    if let (None, Some(o)) = (&g.own, g.others.first()) {
        return Who::Anothers(o.name.clone());
    }
    if let Some(a) = g.filter {
        let moved = || g.senders.iter().copied().find(|s| has(*s));
        return match has(a) {
            true => Who::Play(a),
            false => moved().map_or(Who::Nobody, Who::Moved),
        };
    }
    if let Some(o) = g.others.first() {
        let told: Vec<Ipv4Addr> = own
            .iter()
            .filter(|a| !g.others.iter().any(|o| o.claims.contains(a)))
            .copied()
            .collect();
        return match of(&told) {
            Some(a) => Who::Play(a),
            None if heard.is_empty() => Who::Nobody,
            None => Who::Anothers(o.name.clone()),
        };
    }
    let known = || g.known.filter(|k| has(*k)).or_else(|| of(&g.device));
    if let Some(a) = of(own).or_else(known) {
        return Who::Play(a);
    }
    if let (None, Some(hint), [_, ..]) = (&g.own, &g.hint, heard) {
        return Who::Anothers(hint.clone());
    }
    match heard {
        [] => Who::Nobody,
        [one] if g.own.is_none() && g.elsewhere => Who::Elsewhere(one.from),
        [one] if g.waited == Some(one.from) => Who::Play(one.from),
        [one] if !g.disputed && (g.known.is_none() || g.alive) => Who::Play(one.from),
        [one] => Who::NotYet(one.from),
        [one, ..] => Who::Several(one.from),
    }
}

/// Whether the group's announcements, or what was played before, say the sender is its own.
pub fn is_told(g: &Group, a: Ipv4Addr) -> bool {
    let given = |own: &Vec<Ipv4Addr>| own.contains(&a);
    g.own.as_ref().is_some_and(given)
        || g.device.contains(&a)
        || [g.known, g.filter, g.confirmed].contains(&Some(a))
}

/// Whether it is confirmed that the sender is its own: an announcement or the description gives
/// it, or it is the known device, or the one confirmed before. Time says nothing of that.
pub fn is_certain(g: &Group, a: Ipv4Addr) -> bool {
    let given = |own: &Vec<Ipv4Addr>| own.contains(&a);
    g.own.as_ref().is_some_and(given)
        || g.device.contains(&a)
        || g.filter == Some(a)
        || (g.certain && g.known == Some(a))
}

/// Who is played on the two paths of one subscription, of the steady senders heard on each; and,
/// where that is nobody, why.
pub fn both(g: [&Group; 2], heard: [&[Heard]; 2], frames: u32) -> ([Option<Ipv4Addr>; 2], Who) {
    let one = first(g[0], heard[0]);
    // Of a bare entry whose first path was played, only the second path played with it.
    let other = g[0].bare && g[0].known.is_some();
    let alone = second(g[1], heard, None, frames).filter(|a| !other || g[1].known == Some(*a));
    let Who::Play(a) = one else {
        return ([None, alone], one);
    };
    let twin = second(g[1], heard, Some(a), frames);
    if twin.is_none() && !g[0].bare && !g[0].vouched && !is_told(g[0], a) {
        // Only a guess: a sender told on the other path is no guess.
        if alone.is_some_and(|b| is_told(g[1], b)) {
            return ([None, alone], one);
        }
        // Nothing announced, and not on both paths: not told to be its own.
        if g[0].own.is_none() {
            return ([None; 2], Who::Elsewhere(a));
        }
    }
    ([Some(a), twin], one)
}

/// Who is played on the second path, of the steady senders heard on each; `playing` is the first
/// path's sender, played or about to be. `frames`: a packet's.
pub fn second(
    g: &Group,
    heard: [&[Heard]; 2],
    playing: Option<Ipv4Addr>,
    frames: u32,
) -> Option<Ipv4Addr> {
    let anothers = !g.bare && g.own.is_none() && !g.others.is_empty();
    let one = playing.and_then(|a| heard[0].iter().find(|h| h.from == a));
    if let Some(one) = one {
        return heard[1]
            .iter()
            .find(|h| h.is_twin(one, frames) && !anothers)
            .map(|h| h.from);
    }
    // Nobody to compare with. Others heard on the first path send the like of their own here.
    let theirs = |h: &Heard| heard[0].iter().any(|o| h.is_twin(o, frames));
    let rest: Vec<Heard> = heard[1].iter().filter(|h| !theirs(h)).copied().collect();
    let Who::Play(a) = first(g, &rest) else {
        return None;
    };
    (g.bare || is_told(g, a) || (g.own.is_some() && heard[0].is_empty())).then_some(a)
}

/// How long a block that has opened may still give way: whoever sent there before may be heard
/// only now, as a switch takes its time to pass a group on. Of two that send one block, the later
/// in its fresh order has stopped within this.
pub const LINE_SETTLE_MS: u64 = 3_000;
/// Alone for this long after it opened, it is settled.
pub const LINE_ALONE_MS: u64 = 1_500;
/// How long the one that sends has been silent on every channel while this computer, which stands
/// by, has audio for one, before that is said.
pub const LINE_COVERS_MS: u64 = 3_000;
/// How often an engine that waits for a block listens whether it is sent; the seated one opens
/// after one of these with nobody heard, the one at place k of the block's fresh order after
/// k + 2 of them.
pub const LINE_WATCH_MS: u64 = 5_000;

/// One sender heard in a window on a Dante line's group, with what its packets carry.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LineHeard {
    pub heard: Heard,
    /// The channels that were not digital silence throughout, a bit each, the first the lowest.
    pub sounds: u8,
    /// How long after the time of its first sample its newest packet was read, in frames: the least in
    /// the window. None where this engine has no clock to tell.
    pub age: Option<i32>,
}

impl LineHeard {
    /// Whether it sends a line steadily: a fifth of the packets of a window, whose packet time is known,
    /// 1 ms, whoever sends it.
    pub fn is_steady(&self) -> bool {
        u64::from(self.heard.packets) >= LISTEN_MS / 5
    }
}

/// What this computer has for a line, beside what another one sends of it at the same time: said
/// to a person, never a reason to send.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Sound {
    /// Neither has more than the other: both silent, both with audio on the same channels, or each with
    /// some that the other has not. Or it is not known.
    Alike { silent: bool },
    /// The other one has audio on every channel where this one has, and on one more, for this long.
    Less(u64),
    /// The other way round; and whether the other is silent on every channel.
    More { ms: u64, silent: bool },
}

/// Where a Dante line of this engine stands.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Stands {
    /// It is not sent.
    Waits,
    /// It was opened this long ago, and is not settled.
    New(u64),
    /// It is sent, and another computer has sent it too for this long (0: none does).
    Settled(u64),
}

/// A Dante output block's group, and what the placement ([`crate::dante::place`]) says of it here.
#[derive(Clone, Copy)]
pub struct LineGroup<'a> {
    /// This engine's own addresses, first the one the line leaves from: what comes from there is
    /// its own.
    pub ours: &'a [Ipv4Addr],
    /// The SSRC of the line's packets, the same whichever computer makes them.
    pub ssrc: u32,
    pub stands: Stands,
    /// The placement seats the block on this engine.
    pub seated: bool,
    /// This engine's index in the block's fresh order; None where it is not in it.
    pub place: Option<usize>,
    /// Until then this engine stays out of the block (Take over now, Rebalance: Task 8a).
    pub yield_until: Option<u64>,
    /// It opens after one window with nobody heard, wherever it is placed.
    pub forced: bool,
    /// The chain has no other engine: seated, it opens as soon as nobody is heard, as a block
    /// that one engine carries always did; and a copy is nobody's word (the SSRC is in every
    /// packet, for all to copy), so it goes on beside one.
    pub alone: bool,
    /// It has read another engine's document, or waited for that ([`crate::core::Core::settled_with_peers`]).
    pub settled: bool,
    pub now_ms: u64,
    /// How long nobody else has been heard steady there; None before the first window.
    pub quiet_ms: Option<u64>,
    /// Another engine's index in the block's fresh order, by its address.
    pub place_of: &'a dyn Fn(Ipv4Addr) -> Option<usize>,
}

/// Who sends on a Dante line's group.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OnLine {
    /// This engine alone may.
    Ours,
    /// This device did before: the line is not started, or stopped again.
    Taken(Ipv4Addr),
    /// This device came to a line that is sent: it goes on, and that is said.
    Intruder(Ipv4Addr),
    /// This computer sends the line, and this engine stands by.
    Standby(Ipv4Addr),
    /// This computer sends the line too, and is later in its order: it stops.
    Beside(Ipv4Addr),
    /// Nobody is heard, and it is not this engine's turn yet: it stays out.
    Waits,
}

/// Whether a block may be sent, of the steady senders `heard` on its group:
///
/// | This engine | Heard steady on the block's group, not from it | It |
/// |---|---|---|
/// | Sends | nobody | goes on (sticky) |
/// | Sends | a copy (same SSRC) from an engine earlier in the fresh order | stops at once: `Standby` |
/// | Sends | a copy from one later in the fresh order | goes on; the later one stops |
/// | Sends | a stranger (another SSRC) | goes on, `Intruder`; just opened, it gives way: `Taken` |
/// | Sends, `yield_until` not past | anybody or nobody | stops: `Standby` |
/// | Waits, not `settled` | anybody or nobody | waits |
/// | Waits, `seated` or `forced` | nobody for one [`LINE_WATCH_MS`] | opens |
/// | Waits, not seated, `place` = k | nobody for (k + 2) x [`LINE_WATCH_MS`] | opens |
/// | Waits | anybody | waits: `Standby` or `Taken` |
///
/// Where the order does not tell (an engine not heard yet, after a network was cut), the lower
/// address goes on; with a chain of one, the one that sends, and of two that open together (a
/// copied folder) the lower address.
pub fn line(g: LineGroup<'_>, heard: &[Heard]) -> OnLine {
    let others = || heard.iter().filter(|h| !g.ours.contains(&h.from));
    // Of several the same one each time, so that what is said does not change at every look.
    let stranger = others().filter(|h| h.ssrc != g.ssrc).map(|h| h.from).min();
    let copies = || others().filter(|h| h.ssrc == g.ssrc).map(|h| h.from);
    let copy = copies().min();
    let lower = |a: Ipv4Addr| g.ours.first().is_none_or(|own| a < *own);
    let earlier = |a: &Ipv4Addr| match ((g.place_of)(*a), g.place) {
        (Some(theirs), Some(mine)) => theirs < mine,
        // A chain of one: of two that open together (a copied folder), the lower address.
        _ if g.alone => matches!(g.stands, Stands::New(_)) && lower(*a),
        _ => lower(*a),
    };
    let yields = g.yield_until.is_some_and(|t| g.now_ms < t);
    match g.stands {
        Stands::New(_) | Stands::Settled(_) => {
            if let Some(a) = copies().filter(earlier).min() {
                return OnLine::Standby(a);
            }
            if yields {
                return copy.or(stranger).map_or(OnLine::Waits, OnLine::Standby);
            }
            match (stranger, copy) {
                // Just opened: that one was there first, and was not heard yet.
                (Some(a), _) if matches!(g.stands, Stands::New(_)) => OnLine::Taken(a),
                (Some(a), _) => OnLine::Intruder(a),
                (None, Some(a)) => OnLine::Beside(a),
                (None, None) => OnLine::Ours,
            }
        }
        Stands::Waits => {
            if let Some(a) = stranger {
                return OnLine::Taken(a);
            }
            if let Some(a) = copy {
                return OnLine::Standby(a);
            }
            let need = match (g.seated || g.forced, g.place) {
                (true, _) if g.alone => Some(0),
                (true, _) => Some(LINE_WATCH_MS),
                (false, Some(k)) => Some((k as u64 + 2) * LINE_WATCH_MS),
                (false, None) => None,
            };
            let quiet = g.quiet_ms.zip(need).is_some_and(|(q, n)| q >= n);
            match g.settled && !yields && quiet {
                true => OnLine::Ours,
                false => OnLine::Waits,
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(n: u8) -> Ipv4Addr {
        Ipv4Addr::new(192, 0, 2, n)
    }

    fn steady(hosts: &[u8]) -> Vec<Heard> {
        hosts.iter().map(|n| sends(*n, u32::from(*n), 0)).collect()
    }

    /// Host `n` sending the stream `ssrc`, `behind` packets behind.
    fn sends(n: u8, ssrc: u32, behind: u16) -> Heard {
        let sequence = 10u16.wrapping_sub(behind);
        Heard {
            from: at(n),
            packets: 100,
            ssrc,
            sequence,
            timestamp: 48u32.wrapping_mul(1_000 + 10 - u32::from(behind)),
        }
    }

    fn list(hosts: &[u8]) -> Vec<Ipv4Addr> {
        hosts.iter().map(|n| at(*n)).collect()
    }

    /// Own announced from `own`, "Vox" from `others`, `known` played before.
    fn group(own: Option<&[u8]>, others: Option<&[u8]>, known: Option<u8>) -> Group {
        Group {
            own: own.map(list),
            others: others
                .map(|o| Other {
                    name: "Vox".into(),
                    claims: list(o),
                    renamed: false,
                    before: false,
                })
                .into_iter()
                .collect(),
            known: known.map(at),
            ..Group::default()
        }
    }

    #[test]
    fn the_table() {
        use Who::{Elsewhere, Nobody, NotYet, Play, Several};
        let vox = || Who::Anothers("Vox".into());
        let waited = |g: Group| Group {
            waited: Some(at(if g.own.is_some() { 8 } else { 4 })),
            ..g
        };
        let elsewhere = |g: Group| Group {
            elsewhere: true,
            ..g
        };
        let one: Option<&[u8]> = Some(&[1]);
        let three: Option<&[u8]> = Some(&[3]);
        #[rustfmt::skip]
        let rows: Vec<(&str, Group, &[u8], Who)> = vec![
            // (a) Its name alone: whatever the address.
            ("nobody sends", group(one, None, None), &[], Nobody),
            ("the announced", group(one, None, None), &[1], Play(at(1))),
            ("the announced, of two", group(one, None, None), &[9, 1], Play(at(1))),
            ("from elsewhere, never played", group(one, None, None), &[9], Play(at(9))),
            ("the one known, from elsewhere", group(one, None, Some(9)), &[9], Play(at(9))),
            ("the announced before the one known", group(one, None, Some(9)), &[9, 1], Play(at(1))),
            ("two announced, one of them known", group(Some(&[1, 2]), None, Some(2)), &[1, 2], Play(at(2))),
            ("the announced in its place", group(one, None, Some(9)), &[1], Play(at(1))),
            ("a new one in its place", group(one, None, Some(9)), &[8], NotYet(at(8))),
            ("and after the wait", waited(group(one, None, Some(9))), &[8], Play(at(8))),
            ("and at once when its name is announced anew", Group { alive: true, ..group(one, None, Some(9)) }, &[8], Play(at(8))),
            ("but not when it was in dispute", Group { alive: true, disputed: true, ..group(one, None, None) }, &[8], NotYet(at(8))),
            ("two unknown", waited(group(one, None, None)), &[8, 7], Several(at(8))),
            // (b) Another name alone: nobody, however long it played.
            ("another's", group(None, three, None), &[3], vox()),
            ("another's, the one known", group(None, three, Some(9)), &[9], vox()),
            ("another's, silent", group(None, three, Some(9)), &[], vox()),
            // (c) Both: an address of its own alone.
            ("both, its own sends", group(one, three, None), &[3, 1], Play(at(1))),
            ("both, the other sends", group(one, three, Some(1)), &[3], vox()),
            ("both, one that neither gives", group(one, three, Some(9)), &[9], vox()),
            ("both give one address", group(one, one, Some(1)), &[1], vox()),
            ("both, silent", group(one, three, None), &[], Nobody),
            // (d) Nothing.
            ("the one known", group(None, None, Some(1)), &[1], Play(at(1))),
            ("a new one in its place", group(None, None, Some(1)), &[4], NotYet(at(4))),
            ("and after the wait", waited(group(None, None, Some(1))), &[4], Play(at(4))),
            ("never played", group(None, None, None), &[4], Play(at(4))),
            ("its unit is announced elsewhere", elsewhere(waited(group(None, None, None))), &[4], Elsewhere(at(4))),
            ("the one known, announced elsewhere", elsewhere(group(None, None, Some(1))), &[1], Play(at(1))),
        ];
        for (what, g, heard, want) in rows {
            assert_eq!(first(&g, &steady(heard)), want, "{what}: {g:?}");
        }
        // Confirmed, and no gap since: it plays on, unless the other name is tied to it.
        let playing = |g: Group| Group {
            confirmed: Some(at(9)),
            ..g
        };
        let nine = steady(&[9]);
        assert_eq!(
            first(&playing(group(None, three, Some(9))), &nine),
            Play(at(9))
        );
        assert_eq!(
            first(&playing(group(one, three, Some(9))), &nine),
            Play(at(9))
        );
        assert_eq!(
            first(&playing(group(one, Some(&[9]), Some(9))), &nine),
            vox()
        );
        assert_eq!(
            first(&playing(group(None, Some(&[9]), Some(9))), &nine),
            vox()
        );
        let both = playing(group(Some(&[9]), Some(&[9]), Some(9)));
        assert_eq!(first(&both, &nine), Play(at(9)));
        let mut renamed = playing(group(None, three, Some(9)));
        renamed.others[0].renamed = true;
        assert_eq!(first(&renamed, &nine), vox());
        // The device known, at another address.
        let moved = Group {
            device: vec![at(6)],
            ..group(None, None, Some(1))
        };
        assert_eq!(first(&moved, &steady(&[6])), Play(at(6)));
        // (e) A bare entry: whoever sends, whatever is announced; the one it plays first.
        let bare = Group {
            bare: true,
            ..group(None, three, None)
        };
        assert_eq!(first(&bare, &steady(&[3])), Play(at(3)));
        let known = Group {
            known: Some(at(8)),
            ..bare.clone()
        };
        assert_eq!(first(&known, &steady(&[3, 8])), Play(at(8)));
        assert_eq!(first(&known, &steady(&[3])), Play(at(3)));
        // A source filter is the sender, and stands aside for another name alone.
        let filter = |g: Group| Group {
            filter: Some(at(5)),
            ..g
        };
        let own = filter(group(one, None, Some(1)));
        assert_eq!(first(&own, &steady(&[1, 5])), Play(at(5)));
        assert_eq!(first(&own, &steady(&[1])), Nobody);
        assert_eq!(first(&filter(bare), &steady(&[3])), Nobody);
        let taken = filter(group(None, three, None));
        assert_eq!(first(&taken, &steady(&[5])), vox());
    }

    /// Every row of [`line`]'s table, for an engine at places 0, 1 and 2 of the block's fresh
    /// order; the engines at 192.0.2.(20 + k) are at place k.
    #[test]
    fn the_table_of_a_block() {
        use OnLine::{Beside, Intruder, Ours, Standby, Taken, Waits};
        use Stands::{New, Settled};
        const LINE: u32 = 77;
        let c = |n: u8| (n, LINE);
        let x = |n: u8| (n, 5);
        let place_of = |a: Ipv4Addr| a.octets()[3].checked_sub(20).map(usize::from);
        // (what, stands, seated, yield_until, forced, settled, quiet, heard, at place 0, 1, 2)
        type Row = (
            &'static str,
            Stands,
            bool,
            Option<u64>,
            bool,
            bool,
            Option<u64>,
            Vec<(u8, u32)>,
            [OnLine; 3],
        );
        let w = LINE_WATCH_MS;
        let waits = Stands::Waits;
        #[rustfmt::skip]
        let rows: Vec<Row> = vec![
            ("sends, nobody", Settled(0), false, None, false, true, Some(0), vec![], [Ours, Ours, Ours]),
            ("just opened, nobody", New(100), true, None, false, true, Some(0), vec![], [Ours, Ours, Ours]),
            ("sends, its own packets", Settled(0), false, None, false, true, Some(0), vec![c(10)], [Ours, Ours, Ours]),
            ("sends, a copy from place 1", Settled(0), true, None, false, true, Some(0), vec![c(21)], [Beside(at(21)), Ours, Standby(at(21))]),
            ("just opened, a copy from place 0", New(0), true, None, false, true, Some(0), vec![c(20)], [Ours, Standby(at(20)), Standby(at(20))]),
            ("sends, a copy of no place: the lower address", Settled(0), true, None, false, true, Some(0), vec![c(9)], [Standby(at(9)); 3]),
            ("sends, a stranger", Settled(0), true, None, false, true, Some(0), vec![x(9)], [Intruder(at(9)); 3]),
            ("just opened, a stranger: it was first", New(100), true, None, false, true, Some(0), vec![x(9)], [Taken(at(9)); 3]),
            ("sends, yields, nobody", Settled(0), true, Some(2_000), false, true, Some(0), vec![], [Waits; 3]),
            ("sends, yields, a copy later", Settled(0), true, Some(2_000), false, true, Some(0), vec![c(22)], [Standby(at(22)), Standby(at(22)), Waits]),
            ("sends, yielded before", Settled(0), true, Some(1_000), false, true, Some(0), vec![], [Ours; 3]),
            ("waits, not settled", waits, true, None, true, false, Some(60_000), vec![], [Waits; 3]),
            ("waits, seated, nobody for one window", waits, true, None, false, true, Some(w), vec![], [Ours; 3]),
            ("waits, seated, not yet", waits, true, None, false, true, Some(w - 1), vec![], [Waits; 3]),
            ("waits, forced", waits, false, None, true, true, Some(w), vec![], [Ours; 3]),
            ("waits, seated, before any window", waits, true, None, false, true, None, vec![], [Waits; 3]),
            ("waits, seated, yields", waits, true, Some(2_000), false, true, Some(w), vec![], [Waits; 3]),
            ("waits, not seated, two windows", waits, false, None, false, true, Some(2 * w), vec![], [Ours, Waits, Waits]),
            ("waits, not seated, three windows", waits, false, None, false, true, Some(3 * w), vec![], [Ours, Ours, Waits]),
            ("waits, not seated, four windows", waits, false, None, false, true, Some(4 * w), vec![], [Ours; 3]),
            ("waits, a copy", waits, true, None, false, true, Some(60_000), vec![c(30)], [Standby(at(30)); 3]),
            ("waits, a stranger", waits, true, None, true, true, Some(60_000), vec![x(30), c(31)], [Taken(at(30)); 3]),
        ];
        for (what, stands, seated, yield_until, forced, settled, quiet_ms, heard, want) in rows {
            for (k, want) in want.into_iter().enumerate() {
                let ours = [at(20 + k as u8), at(10)];
                let from: Vec<u8> = heard.iter().map(|h| h.0).collect();
                let mut all = steady(&from);
                all.iter_mut().zip(&heard).for_each(|(h, w)| h.ssrc = w.1);
                let g = LineGroup {
                    ours: &ours,
                    ssrc: LINE,
                    stands,
                    seated,
                    place: Some(k),
                    yield_until,
                    forced,
                    alone: false,
                    settled,
                    now_ms: 1_500,
                    quiet_ms,
                    place_of: &place_of,
                };
                assert_eq!(line(g, &all), want, "{what}, at place {k}");
            }
        }
        // Not in the order at all: it never opens by itself, only seated or forced.
        let g = LineGroup {
            ours: &[at(10)],
            ssrc: LINE,
            stands: waits,
            seated: false,
            place: None,
            yield_until: None,
            forced: false,
            alone: false,
            settled: true,
            now_ms: 0,
            quiet_ms: Some(u64::MAX),
            place_of: &place_of,
        };
        assert_eq!(line(g, &[]), Waits);
        // Alone in the order and seated: as soon as nobody is heard.
        let g = LineGroup {
            seated: true,
            alone: true,
            quiet_ms: Some(0),
            ..g
        };
        assert_eq!(line(g, &[]), Ours);
        assert_eq!(
            line(
                LineGroup {
                    settled: false,
                    ..g
                },
                &[]
            ),
            Waits
        );
        // A chain of one: a copy from a lower address takes nothing from the one that sends.
        let mut copy = steady(&[9]);
        copy[0].ssrc = LINE;
        let sends = LineGroup {
            stands: Settled(0),
            place: Some(0),
            ..g
        };
        assert_eq!(line(sends, &copy), Beside(at(9)));
        assert_eq!(
            line(
                LineGroup {
                    alone: false,
                    ..sends
                },
                &copy
            ),
            Standby(at(9))
        );
    }

    /// What confirms a sender, each alone: time and having played do not.
    #[test]
    fn who_is_certain() {
        let nothing = || group(None, None, None);
        let g = |g: Group| is_certain(&g, at(1));
        assert!(!g(nothing()));
        assert!(g(group(Some(&[2, 1]), None, None)), "announced");
        assert!(!g(group(Some(&[2]), None, None)));
        let device = |n| Group {
            device: vec![at(n)],
            ..nothing()
        };
        assert!(g(device(1)) && !g(device(2)), "the device");
        let filter = |n| Group {
            filter: Some(at(n)),
            ..nothing()
        };
        assert!(g(filter(1)) && !g(filter(2)), "the source filter");
        let known = |n, certain| Group {
            certain,
            ..group(None, None, Some(n))
        };
        assert!(g(known(1, true)), "confirmed before");
        assert!(!g(known(1, false)), "played last, and no more");
        assert!(!g(known(2, true)));
    }

    /// The packets of one start go on as time does, whatever was not heard between; another start
    /// does not, by its SSRC, its sequence numbers or its timestamps.
    #[test]
    fn a_sender_that_goes_on_is_told_from_one_that_started_again() {
        let stream = StreamInfo {
            name: "Pulpit".into(),
            origin: at(1),
            session_id: 1,
            session_version: 1,
            destination: Ipv4Addr::new(239, 10, 0, 1),
            port: 5004,
            ttl: 32,
            payload_type: 97,
            encoding: anyway_stream_proto::pcm::Encoding::L24,
            sample_rate: 48_000,
            channels: 2,
            frames_per_packet: 48,
            ref_clock: anyway_stream_proto::sdp::RefClock::Local,
            media_clock_offset: None,
            source: None,
        };
        let before = Heard {
            sequence: 65_000,
            timestamp: u32::MAX - 100,
            ..sends(1, 7, 0)
        };
        let after = |ms: u64, late: i64| Heard {
            sequence: before.sequence.wrapping_add((ms as i64 + late) as u16),
            timestamp: before
                .timestamp
                .wrapping_add(((ms as i64 + late) * 48) as u32),
            ..before
        };
        // 40 minutes: both have gone round.
        for ms in [0, 2_500, 400_000, 2_400_000] {
            for late in [-2_000, 0, 2_000] {
                assert!(after(ms, late).goes_on(&before, ms, &stream), "{ms} {late}");
            }
            for other in [
                after(ms, 2_100),
                after(ms, -2_100),
                Heard {
                    ssrc: 8,
                    ..after(ms, 0)
                },
                Heard {
                    from: at(2),
                    ..after(ms, 0)
                },
                Heard {
                    sequence: after(ms, 9_000).sequence,
                    ..after(ms, 0)
                },
                Heard {
                    timestamp: after(ms, 9_000).timestamp,
                    ..after(ms, 0)
                },
            ] {
                assert!(!other.goes_on(&before, ms, &stream), "{ms} {other:?}");
            }
        }
    }

    #[test]
    fn a_stray_packet_is_no_sender() {
        let of = |packets| Heard {
            packets,
            ..sends(1, 1, 0)
        };
        assert!(!of(2).is_steady() && of(3).is_steady());
    }

    #[test]
    fn a_guess_on_one_path_gives_way_to_what_the_other_tells() {
        let nothing = group(None, None, None);
        let mine = group(Some(&[1]), None, None);
        let of = |g: [&Group; 2], one: &[Heard], two: &[Heard]| both(g, [one, two], 48).0;
        // Never played, nothing announced: on both paths it is played, on one alone it is not.
        let (one, two) = ([sends(4, 7, 0)], [sends(5, 7, 0)]);
        let played = [Some(at(4)), Some(at(5))];
        assert_eq!(of([&nothing, &nothing], &one, &two), played);
        assert_eq!(of([&nothing, &nothing], &one, &[]), [None; 2]);
        assert_eq!(of([&nothing, &nothing], &[], &two), [None; 2]);
        // One that is not told on the first path, its own on the second.
        let own = [sends(1, 9, 0)];
        assert_eq!(of([&mine, &mine], &one, &own), [None, Some(at(1))]);
        assert_eq!(of([&mine, &mine], &one, &[]), [Some(at(4)), None]);
        // A bare entry: whoever, but no stranger on the second in place of the first's.
        let bare = |known: Option<u8>| Group {
            bare: true,
            ..group(None, None, known)
        };
        assert_eq!(
            of([&bare(None), &bare(None)], &[], &two),
            [None, Some(at(5))]
        );
        assert_eq!(of([&bare(Some(4)), &bare(None)], &[], &two), [None; 2]);
        assert_eq!(
            of([&bare(Some(4)), &bare(Some(5))], &[], &two),
            [None, Some(at(5))]
        );
    }

    #[test]
    fn the_second_path_carries_the_firsts_packets() {
        let two = |g: &Group, one: &[Heard], two: &[Heard], playing: Option<u8>| {
            second(g, [one, two], playing.map(at), 48)
        };
        let mine = group(Some(&[1]), None, None);
        let first = [sends(1, 77, 0)];
        // The same packets, behind or not, from whatever address; past a wrap as well.
        assert_eq!(two(&mine, &first, &[sends(9, 77, 0)], Some(1)), Some(at(9)));
        assert_eq!(
            two(&mine, &first, &[sends(9, 77, 400)], Some(1)),
            Some(at(9))
        );
        // Another stream's, even from an announced address, and one of the same SSRC.
        assert_eq!(two(&mine, &first, &[sends(1, 78, 0)], Some(1)), None);
        let other = Heard {
            timestamp: 5,
            ..sends(9, 77, 0)
        };
        assert_eq!(two(&mine, &first, &[other], Some(1)), None);
        // Another name's address: closed.
        let taken = group(None, Some(&[3]), None);
        assert_eq!(two(&taken, &first, &[sends(9, 77, 0)], Some(1)), None);
        // Nobody on the first path: announced there, whoever; else the one known alone.
        assert_eq!(two(&mine, &[], &[sends(9, 77, 0)], None), Some(at(9)));
        let nothing = group(None, None, None);
        assert_eq!(two(&nothing, &[], &[sends(9, 77, 0)], None), None);
        let known = group(None, None, Some(9));
        assert_eq!(two(&known, &[], &[sends(9, 77, 0)], None), Some(at(9)));
        assert_eq!(two(&taken, &[], &[sends(9, 77, 0)], None), None);
        // Others on the first path, not its own: what they send here is theirs, and one that no
        // announcement gives is not taken beside them.
        let strangers = [sends(3, 33, 0)];
        assert_eq!(two(&mine, &strangers, &[sends(1, 33, 0)], None), None);
        assert_eq!(two(&mine, &strangers, &[sends(9, 77, 0)], None), None);
        assert_eq!(
            two(&mine, &strangers, &[sends(1, 77, 0)], None),
            Some(at(1))
        );
    }
}

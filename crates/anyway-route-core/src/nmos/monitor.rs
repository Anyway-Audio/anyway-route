// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

//! What the engine measures of each Receiver and Sender, as the BCP-008-01 and BCP-008-02
//! statuses take it (docs/nmos.md, "Status monitoring"). Read from the engine's states each
//! time; the reporting delay, the counters and the messages are
//! `anyway_control_nmos::ncp::monitor`'s.
//!
//! Nothing the engine does not measure is given as healthy: it is `Reading::NotMeasured`, with
//! why, which a controller sees as partially healthy and in words. The messages name the cause
//! and hold no figure that moves by itself, since each change of a message is told to every
//! controller.

use std::collections::BTreeMap;
use std::time::Duration;

use anyway_control_nmos::ncp::monitor::{Count, Observation, Reading};
use anyway_control_nmos::ncp::{Direction, Monitored};
use anyway_control_nmos::Uuid;
use anyway_stream_proto::sdp::{RefClock, Sdp};

use super::{holder, ids, receiver_firsts, receiver_id, NodeSettings};
use crate::core::Core;
use crate::dropouts::Counts;
use crate::health::{AlertKind, Level, LinkPoint};
use crate::network::{ClockRole, ClockState};
use crate::patch::Subscription;
use crate::resolve::{Fine, Flags};
use crate::send_state::{SendFine, SendFlags, SendState};

/// How long a subscription said to be receiving may go with no packet before its connection is
/// said to have none: the engine itself waits 2 s before it says missing.
pub const NO_PACKETS_MS: u64 = 500;
/// How long a send said to be sending may go with no packet more counted before what is said of
/// it is not known: the engine calls one that stalls failed after 1 s, so this is the engine
/// itself not looking.
pub const COUNT_STOPPED_MS: u64 = 2_000;
/// How long the engine's passes may show nothing (its health takes a point a second) before
/// nothing it says is taken for true any more.
pub const ENGINE_SILENT_MS: u64 = 2_000;
/// How long a connection is said to be bad after a dropout ended.
pub const DROPOUT_SAID_MS: u64 = 1_000;
/// How long a send that failed to put a packet out, or ran short of audio, is said to have,
/// after the last time.
pub const SEND_TROUBLE_MS: u64 = 1_000;

/// One network interface, as the program reads it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Link {
    /// Its name, as the operating system calls it.
    pub name: String,
    /// Whether it is up; none when this system does not say.
    pub up: Option<bool>,
}

/// The `linkStatus` of a Receiver or Sender that uses `links`. `heard` says, for each, that
/// packets came in on it just now: an interface that hears is up, whatever the system says of
/// it.
pub fn link_reading(links: &[Link], heard: &[bool]) -> Reading {
    let up = |i: usize| match links[i].up {
        None if heard.get(i) == Some(&true) => Some(true),
        up => up,
    };
    let named = |want: Option<bool>| -> Vec<&str> {
        (0..links.len())
            .filter(|&i| up(i) == want)
            .map(|i| links[i].name.as_str())
            .collect()
    };
    let (down, unknown) = (named(Some(false)), named(None));
    let are = |names: &[&str]| {
        let verb = if names.len() == 1 { "is" } else { "are" };
        format!("{} {verb} down", names.join(", "))
    };
    if links.is_empty() {
        Reading::NotMeasured("the interface is not known".into())
    } else if down.len() == links.len() {
        Reading::Unhealthy(are(&down))
    } else if !down.is_empty() {
        Reading::PartiallyHealthy(are(&down))
    } else if !unknown.is_empty() {
        Reading::NotMeasured(format!(
            "this system does not say whether {} has a link",
            unknown.join(", ")
        ))
    } else {
        Reading::Healthy
    }
}

/// What the counts of a subscription being received show.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Trouble {
    #[default]
    None,
    /// No packet for [`NO_PACKETS_MS`].
    NoPackets,
    /// Sound was missing (dropouts.rs), up to [`DROPOUT_SAID_MS`] ago.
    Dropout,
}

/// Silent since what is at its address is not its own (the resolver's rules 20 and 21).
const OTHER_THERE: &str = "not received: another device is at its address, and is not played";

/// The `connectionStatus` of an enabled subscription: do its packets come, whole and in time.
/// `last` is the newest second of its history; `trouble` is what the packets themselves show
/// before, or without, a change of its state.
pub fn connection_reading(
    fine: Fine,
    flags: Flags,
    last: Option<LinkPoint>,
    trouble: Trouble,
) -> Reading {
    let bad = |why: &str| Reading::Unhealthy(why.into());
    match fine {
        Fine::Receiving => {}
        Fine::Missing => return bad("no packets"),
        Fine::Found => return bad("the stream is announced, and no packet has come yet"),
        Fine::Conflict => return bad("not received: two sources announce this stream"),
        Fine::FormatMismatch => return bad("not received: a format the engine cannot play"),
        Fine::NoOutputDevice => return bad("not received: there is no output device"),
        Fine::NoOutputs => return bad("not received: it is on no output"),
        Fine::Held => return bad("not received: over this device's limit"),
        Fine::Disabled => return Reading::NotMeasured("the subscription is off".into()),
    }
    match trouble {
        Trouble::NoPackets => return bad("no packets"),
        Trouble::Dropout => return bad("the sound dropped out"),
        Trouble::None => {}
    }
    let Some(last) = last else {
        return Reading::NotMeasured("packets come; their loss is not counted yet".into());
    };
    if last.lost > 0 || last.late > 0 {
        return bad(match (last.lost > 0, last.late > 0) {
            (true, true) => "packets lost, and packets too late to play",
            (true, false) => "packets lost",
            _ => "packets too late to play",
        });
    }
    let partly = |why: &str| Reading::PartiallyHealthy(why.into());
    if flags.first_path_down {
        partly("nothing comes on the first path: the second carries the stream")
    } else if flags.second_path_down {
        partly("nothing comes on the second path")
    } else if flags.second_path_not_played {
        partly("the second path is not received")
    } else {
        Reading::Healthy
    }
}

/// The `streamStatus` of an enabled subscription: can what comes be played as it is described.
/// `unplayed`: packets come and nothing of them is played ([`Core::is_unplayed`]).
pub fn stream_reading(fine: Fine, flags: Flags, unplayed: bool) -> Reading {
    match fine {
        Fine::Receiving if unplayed => Reading::Unhealthy(
            "nothing of it is played, though its packets arrive: the sound card may stand still"
                .into(),
        ),
        Fine::FormatMismatch => Reading::Unhealthy("a format the engine cannot play".into()),
        Fine::Receiving if flags.resyncing => Reading::PartiallyHealthy(
            "the playout jumps again and again: the stream's timing is not steady".into(),
        ),
        Fine::Receiving if flags.unit_replaced => Reading::PartiallyHealthy(
            "it plays, from another device than the one it is known by".into(),
        ),
        Fine::Receiving if flags.channels_missing => Reading::PartiallyHealthy(
            "its sender does not send all the channels used here: the others play".into(),
        ),
        Fine::Receiving => Reading::Healthy,
        _ => Reading::NotMeasured("no packets to look at".into()),
    }
}

/// The synchronisation of the engine itself, and its source: for what no stream decides.
pub fn clock_reading(clock: &ClockState) -> (Reading, Option<String>) {
    let internal = || Some("internal".to_string());
    match clock.role {
        ClockRole::None => (Reading::NotUsed, internal()),
        // Itself the source.
        ClockRole::Leading => (
            Reading::NotUsed,
            clock.own_identity.clone().or_else(internal),
        ),
        ClockRole::Following if clock.locked => (Reading::Healthy, clock.leader.clone()),
        ClockRole::Following => (
            Reading::Unhealthy("PTP: a leader is heard, and the clock is not locked to it".into()),
            None,
        ),
        ClockRole::Alone => (Reading::Unhealthy("PTP: no leader is heard".into()), None),
    }
}

/// The synchronisation of a Receiver and its source. A subscription being received tells it
/// better than the engine's clock does: by what its session is timed. One whose description
/// names no PTP clock uses none.
pub fn receiver_clock_reading(
    held: Option<(&Subscription, Fine, Flags)>,
    clock: &ClockState,
) -> (Reading, Option<String>) {
    let Some((sub, fine, flags)) = held.filter(|(s, _, _)| s.enabled) else {
        return clock_reading(clock);
    };
    let description = sub.paths.first().and_then(|p| p.sdp.as_deref());
    if description.is_none() {
        return (
            Reading::NotMeasured("the stream has no description yet".into()),
            None,
        );
    }
    let named = description
        .and_then(|t| Sdp::parse(t).ok())
        .and_then(|s| s.streams().into_iter().next())
        .map(|s| s.ref_clock);
    let domain = match named {
        Some(RefClock::Ptp { domain, .. }) => Some(domain),
        Some(RefClock::PtpTraceable) => None,
        // Timed by its own packets, as it asks.
        _ => return (Reading::NotUsed, Some("internal".into())),
    };
    let (own, source) = clock_reading(clock);
    if fine != Fine::Receiving {
        return (own, source);
    }
    let same = domain.is_none_or(|d| d == clock.domain);
    if flags.clock_holdover {
        let why = "the PTP clock it is timed by lost its lock: it plays on by the last known time";
        (Reading::Unhealthy(why.into()), None)
    } else if flags.stream_clock && same && clock.locked {
        let why = "PTP is locked, and this stream is timed by its own packets instead";
        (Reading::PartiallyHealthy(why.into()), source)
    } else if flags.stream_clock {
        let why = "no PTP lock: this stream is timed by its own packets instead";
        (Reading::Unhealthy(why.into()), None)
    } else if same {
        (own, source)
    } else {
        // Timed by a PTP clock of another domain, whose leader the engine's state does not name.
        (Reading::Healthy, None)
    }
}

/// The transmission, the essence and the synchronisation of an enabled send. `failing` and
/// `short`: a packet failed to leave, or left late for want of audio, a moment ago.
pub fn send_readings(
    fine: SendFine,
    flags: SendFlags,
    failing: bool,
    short: bool,
    clock: &ClockState,
) -> (Reading, Reading, (Reading, Option<String>)) {
    let bad = |why: &str| Reading::Unhealthy(why.into());
    let transmission = match fine {
        SendFine::Sending if flags.packets_failing => bad("no packet leaves: each one fails"),
        SendFine::Sending if failing => bad("packets failed to leave"),
        SendFine::Sending => Reading::Healthy,
        SendFine::Opening => bad("opening: no packet has left yet"),
        SendFine::NeedsWired => bad("not sent: the network is not a wired one"),
        SendFine::NoNetwork => bad("not sent: there is no network"),
        SendFine::NoClock => bad("not sent: there is no PTP lock"),
        SendFine::NoSource => bad("not sent: there is no input device"),
        SendFine::SourceMissing => bad("not sent: the input device has too few inputs"),
        SendFine::Failed => bad("no packet leaves"),
        SendFine::Unsupported => bad("not sent: a format the engine cannot send"),
        SendFine::Conflict => bad("not sent: another device announces this address"),
        SendFine::NameConflict => bad("not sent: another device announces this name"),
        SendFine::Held => bad("not sent: over this device's limit"),
        SendFine::Disabled => Reading::NotMeasured("the send is off".into()),
    };
    let essence = match fine {
        SendFine::Sending if short => {
            Reading::PartiallyHealthy("the input gave too little audio in time".into())
        }
        // The input is there and gives audio. Silence is not looked for.
        SendFine::Sending => Reading::Healthy,
        SendFine::NoSource => bad("there is no input device"),
        SendFine::SourceMissing => bad("the input device has too few inputs"),
        SendFine::Unsupported => bad("a format the engine cannot send"),
        _ => Reading::NotMeasured("nothing is being sent".into()),
    };
    let own = flags.own_clock;
    let clock = if own {
        (Reading::NotUsed, Some("internal".into()))
    } else if fine == SendFine::NoClock && clock.role != ClockRole::Following {
        (Reading::Unhealthy("PTP: no leader is heard".into()), None)
    } else {
        clock_reading(clock)
    };
    (transmission, essence, clock)
}

/// The Receivers and Senders to monitor: those the node describes, by the same rules
/// ([`super::describe`]).
pub fn monitored(resources: &anyway_control_nmos::api::NodeResources) -> Vec<Monitored> {
    let receivers = resources
        .receivers
        .iter()
        .map(|r| (Direction::Receiver, &r.core));
    let senders = resources
        .senders
        .iter()
        .map(|s| (Direction::Sender, &s.core));
    receivers
        .chain(senders)
        .map(|(direction, core)| Monitored {
            id: core.id,
            direction,
            label: core.label.clone(),
        })
        .collect()
}

/// The device manager's `operationalState`: whether the engine itself works (it does while its
/// patch could be read), and the failing alerts of the clock and the engine.
pub fn operational_state(core: &Core) -> (bool, Option<String>) {
    let mut failing: Vec<&str> = core
        .health()
        .alerts()
        .iter()
        .filter(|a| a.level() == Level::Fail)
        // A stream's own trouble is its monitor's to say.
        .filter(|a| a.kind != AlertKind::Silence)
        .map(|a| a.kind.name())
        .collect();
    failing.dedup();
    let works = !failing.contains(&AlertKind::PatchUnreadable.name());
    let details = (!failing.is_empty()).then(|| format!("alerts: {}", failing.join(", ")));
    (works, details)
}

/// What a send's counts showed, to tell a new failure from an old one.
#[derive(Clone, Copy, Debug, Default)]
struct Seen {
    generation: u64,
    sent: u64,
    moved_ms: u64,
    failed: u64,
    short: u64,
    failed_ms: Option<u64>,
    short_ms: Option<u64>,
}

/// A subscription's counts when last read, and when they moved.
#[derive(Clone, Copy, Debug)]
struct Heard {
    received: u64,
    moved_ms: u64,
    dropouts: u64,
    dropped_ms: Option<u64>,
}

impl Heard {
    /// Whether packets came since the last look, by these counts.
    fn came(&self, counts: &Counts) -> bool {
        counts.received != self.received
    }

    /// Takes the counts at `now_ms`: what they show.
    fn read(&mut self, counts: &Counts, now_ms: u64) -> Trouble {
        if self.came(counts) {
            (self.received, self.moved_ms) = (counts.received, now_ms);
        }
        if counts.dropouts > self.dropouts {
            self.dropped_ms = Some(now_ms);
        }
        self.dropouts = counts.dropouts;
        if now_ms >= self.moved_ms + NO_PACKETS_MS {
            Trouble::NoPackets
        } else if self
            .dropped_ms
            .is_some_and(|t| now_ms < t + DROPOUT_SAID_MS)
        {
            Trouble::Dropout
        } else {
            Trouble::None
        }
    }
}

/// Reads the engine for the monitors, keeping only what tells news from history.
#[derive(Debug, Default)]
pub struct Reader {
    sends: BTreeMap<u32, Seen>,
    heard: BTreeMap<u32, Heard>,
    /// How often packets were seen to come in or go out, by Receiver and Sender: rises only
    /// for what is on it now, whatever was before.
    alive: BTreeMap<Uuid, u64>,
    /// Which activation each Receiver and Sender was last in.
    taken: BTreeMap<Uuid, u64>,
    /// The engine's last health point, and when it was first seen here.
    pulse: Option<(u64, u64)>,
}

fn count(name: &str, description: &str, value: u64, run: u64) -> Vec<Count> {
    vec![Count {
        name: name.into(),
        description: description.into(),
        value,
        run,
    }]
}

impl Reader {
    /// Each Receiver and Sender as the engine has it at `now` (its monotonic time). `links`
    /// are the node's interfaces in the order of `settings.interfaces`; `activation` gives a
    /// resource's numbers: what it is connected to ([`receives`](super::connection::receives),
    /// [`sends`](super::connection::sends)), and which activation it is in
    /// ([`taken`](super::connection::taken)).
    pub fn read(
        &mut self,
        core: &Core,
        settings: &NodeSettings,
        links: &[Link],
        now: Duration,
        activation: &dyn Fn(Direction, Uuid) -> (u64, Option<u64>),
    ) -> Vec<(Direction, Uuid, Observation)> {
        let ids = ids(core);
        let patch = core.patch();
        let now_ms = u64::try_from(now.as_millis()).unwrap_or(u64::MAX);
        let mut out = Vec::new();
        let mut taken = BTreeMap::new();
        self.heard.retain(|id, _| patch.get(*id).is_some());
        for first in receiver_firsts(patch.outputs.len()) {
            let id = receiver_id(&ids, first);
            let held = holder(patch, first);
            let (number, take) = activation(Direction::Receiver, id);
            taken.insert(id, take);
            let o = self.receiver(core, id, held, links, (now_ms, number));
            out.push((Direction::Receiver, id, o));
        }
        self.sends.retain(|id, _| patch.send(*id).is_some());
        for send in &patch.sends {
            let id = ids.sender(&send.uid);
            let (number, take) = activation(Direction::Sender, id);
            taken.insert(id, take);
            let o = match core.send_state(send.id) {
                Some(st) => {
                    let st = st.clone();
                    self.sender(
                        core,
                        id,
                        (send.id, send.enabled && !core.is_held(send.id)),
                        &st,
                        links,
                        (now_ms, number),
                    )
                }
                None => {
                    let active = send.enabled && !core.is_held(send.id);
                    unread(active, number, settings, links)
                }
            };
            out.push((Direction::Sender, id, o));
        }
        self.alive
            .retain(|id, _| out.iter().any(|(_, seen, _)| seen == id));
        self.taken.retain(|id, _| taken.contains_key(id));
        for (_, id, o) in &mut out {
            // A change made elsewhere (the page, say) is no activation: the last one stays.
            let last = self.taken.entry(*id).or_default();
            *last = taken.get(id).copied().flatten().unwrap_or(*last);
            o.taken = *last;
        }
        if !self.engine_looks(core, now_ms) {
            for (_, _, o) in &mut out {
                let unknown = || Reading::NotMeasured("the engine has stopped looking".into());
                (o.link, o.connection) = (unknown(), unknown());
                (o.synchronization, o.stream) = (unknown(), unknown());
                o.source = None;
            }
        }
        out
    }

    /// Whether the engine's passes go on: a health point is taken in them once a second. An
    /// engine that hangs leaves every state as it last was.
    fn engine_looks(&mut self, core: &Core, now_ms: u64) -> bool {
        let point = core.health().clock_history().next().map(|p| p.at_ms);
        match (point, self.pulse) {
            (Some(at), Some((last, since))) if at == last => now_ms < since + ENGINE_SILENT_MS,
            (Some(at), _) => {
                self.pulse = Some((at, now_ms));
                true
            }
            (None, _) => false,
        }
    }

    /// Counts that packets were seen, for the resource `id`; the count.
    fn alive(&mut self, id: Uuid, moved: bool) -> u64 {
        let n = self.alive.entry(id).or_default();
        *n += u64::from(moved);
        *n
    }

    fn receiver(
        &mut self,
        core: &Core,
        resource: Uuid,
        held: Option<&Subscription>,
        links: &[Link],
        (now_ms, activation): (u64, u64),
    ) -> Observation {
        let state = held.and_then(|s| core.state(s.id).map(|st| (s, st.fine, st.flags)));
        let receiving = state.is_some_and(|(_, f, _)| f == Fine::Receiving);
        // An idle Receiver counts too (zero): the engine can tell loss.
        let counts: Counts = held
            .and_then(|s| core.counters(s.id))
            .unwrap_or_default()
            .since_start;
        let (trouble, came) = held.map_or((Trouble::None, false), |s| {
            let heard = self.heard.entry(s.id).or_insert(Heard {
                received: counts.received,
                moved_ms: now_ms,
                dropouts: counts.dropouts,
                dropped_ms: None,
            });
            let came = heard.came(&counts);
            (heard.read(&counts, now_ms), came)
        });
        let alive = self.alive(resource, came);
        let receiving = receiving && trouble != Trouble::NoPackets;
        let unplayed = held.is_some_and(|s| core.is_unplayed(s.id));
        let two = held.is_some_and(|s| s.paths.len() > 1);
        let heard = state.map_or([false; 2], |(_, _, f)| {
            [
                receiving && !f.first_path_down,
                receiving && two && !f.second_path_down && !f.second_path_not_played,
            ]
        });
        let (synchronization, source) = receiver_clock_reading(state, core.clock());
        let last = held.and_then(|s| core.health().link_newest(s.id));
        let unknown = || Reading::NotMeasured("the engine has not looked at it yet".into());
        let run = held.map_or(0, |s| u64::from(s.id));
        let other = held
            .and_then(|s| core.state(s.id))
            .is_some_and(|st| st.taken.is_some() || st.stranger.is_some());
        Observation {
            // As in IS-05: one held over the device's limit does not run.
            active: held.is_some_and(|s| s.enabled && !core.is_held(s.id)),
            activation,
            taken: 0,
            alive,
            link: link_reading(links, &heard),
            connection: state.map_or_else(unknown, |(_, f, g)| match f {
                Fine::Missing if other => Reading::Unhealthy(OTHER_THERE.into()),
                _ => connection_reading(f, g, last, trouble),
            }),
            synchronization,
            source,
            stream: state.map_or_else(unknown, |(_, f, g)| match trouble {
                Trouble::NoPackets if f == Fine::Receiving => {
                    stream_reading(Fine::Missing, g, false)
                }
                _ => stream_reading(f, g, unplayed),
            }),
            lost: count("Lost packets", "Packets that never came", counts.lost, run),
            late: count(
                "Late packets",
                "Packets that came too late to be played",
                counts.late,
                run,
            ),
        }
    }

    fn sender(
        &mut self,
        core: &Core,
        resource: Uuid,
        (id, active): (u32, bool),
        st: &SendState,
        links: &[Link],
        (now_ms, activation): (u64, u64),
    ) -> Observation {
        let [sent, failed, _, short] = st.counters;
        let first = !self.sends.contains_key(&id);
        let seen = self.sends.entry(id).or_default();
        if seen.generation != st.generation {
            // The counts of a new open start from zero.
            (seen.generation, seen.failed, seen.short) = (st.generation, 0, 0);
            (seen.sent, seen.moved_ms) = (0, now_ms);
        }
        let went = !first && sent > seen.sent;
        if first || went {
            seen.moved_ms = now_ms;
        }
        seen.sent = sent;
        let stopped = st.fine == SendFine::Sending && now_ms >= seen.moved_ms + COUNT_STOPPED_MS;
        if !first && failed > seen.failed {
            seen.failed_ms = Some(now_ms);
        }
        if !first && short > seen.short {
            seen.short_ms = Some(now_ms);
        }
        (seen.failed, seen.short) = (failed, short);
        let lately = |at: Option<u64>| at.is_some_and(|t| now_ms < t + SEND_TROUBLE_MS);
        let (mut transmission, mut essence, (synchronization, source)) = send_readings(
            st.fine,
            st.flags,
            lately(seen.failed_ms),
            lately(seen.short_ms),
            core.clock(),
        );
        if stopped {
            let unknown = || Reading::NotMeasured("the count of packets sent has stopped".into());
            (transmission, essence) = (unknown(), unknown());
        }
        let alive = self.alive(resource, went);
        // A send goes out on the first interface only. A lock to a leader is packets heard.
        let clock = core.clock();
        let heard = clock.role == ClockRole::Following && clock.locked;
        let mut errors = count(
            "Failed packets",
            "Packets the network refused",
            failed,
            st.generation,
        );
        errors.extend(count(
            "Late packets",
            "Packets sent late, the input having given too little audio",
            short,
            st.generation,
        ));
        Observation {
            active,
            activation,
            taken: 0,
            alive,
            link: link_reading(&links[..links.len().min(1)], &[heard]),
            connection: transmission,
            synchronization,
            source,
            stream: essence,
            lost: errors,
            late: Vec::new(),
        }
    }
}

/// A send the machine has no state of yet.
fn unread(active: bool, activation: u64, settings: &NodeSettings, links: &[Link]) -> Observation {
    let unknown = || Reading::NotMeasured("the engine has not looked at it yet".into());
    Observation {
        active,
        activation,
        taken: 0,
        alive: 0,
        link: link_reading(&links[..links.len().min(1)], &[]),
        connection: unknown(),
        synchronization: if settings.own_clock {
            Reading::NotUsed
        } else {
            unknown()
        },
        source: settings.own_clock.then(|| "internal".into()),
        stream: unknown(),
        lost: Vec::new(),
        late: Vec::new(),
    }
}

#[cfg(test)]
mod tests;

// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

//! What the engine holds as the face reads it: receivers, senders, the clock, alerts, events.

use super::*;

/// A subscription as the face keeps a receiver.
pub fn receiver_config(s: &Subscription) -> ReceiverConfig {
    ReceiverConfig {
        label: s.label.clone(),
        enabled: s.enabled,
        stream: StreamRef {
            name: s.name.clone(),
            identity: s.identity.clone(),
            sdp: s.paths.first().and_then(|p| p.sdp.clone()),
        },
        map: s
            .map
            .iter()
            .map(|m| FaceMap {
                channel: m.channel,
                output: m.output,
            })
            .collect(),
        redundant_set: s.redundant_set,
        second_path: s.paths.get(1).map(|p| SecondPath {
            endpoint: EndpointId(p.endpoint),
            sdp: p.sdp.clone(),
        }),
    }
}

pub(super) fn face_fine(f: Fine) -> FaceFine {
    match f {
        Fine::Disabled => FaceFine::Disabled,
        Fine::Missing => FaceFine::Missing,
        Fine::Found => FaceFine::Found,
        Fine::Receiving => FaceFine::Receiving,
        Fine::Conflict => FaceFine::Conflict,
        Fine::FormatMismatch => FaceFine::FormatMismatch,
        Fine::NoOutputDevice => FaceFine::NoOutputDevice,
        Fine::NoOutputs => FaceFine::NoOutputs,
        Fine::Held => FaceFine::Held,
    }
}

/// A subscription's flags as the register's bits.
pub fn flag_bits(f: &Flags) -> u16 {
    use anyway_control_face::numbers::flags as n;
    [
        (f.unit_replaced, n::UNIT_REPLACED),
        (f.renamed, n::RENAMED),
        (f.clock_holdover, n::CLOCK_HOLDOVER),
        (f.clock_changed, n::CLOCK_CHANGED),
        (f.stream_clock, n::STREAM_CLOCK),
        (f.second_path_not_played, n::SECOND_PATH_NOT_PLAYED),
        (f.name_conflict, n::NAME_CONFLICT),
        (f.first_path_down, n::FIRST_PATH_DOWN),
        (f.second_path_down, n::SECOND_PATH_DOWN),
        (f.resyncing, n::RESYNCING),
        (f.channels_missing, n::CHANNELS_MISSING),
    ]
    .iter()
    .filter(|(on, _)| *on)
    .fold(0, |bits, (_, bit)| bits | bit)
}

/// A subscription's state as the face reads a receiver's status.
pub fn receiver_status(st: &State) -> ReceiverStatus {
    ReceiverStatus {
        fine: face_fine(st.fine),
        flags: flag_bits(&st.flags),
        last_heard_unix_ms: st.last_heard_unix_ms.unwrap_or(0),
        delay_ms: st.delay_ms.unwrap_or(0.0),
        counters: st.counters,
    }
}

pub(super) fn face_send_fine(f: SendFine) -> FaceSendFine {
    match f {
        SendFine::Disabled => FaceSendFine::Disabled,
        SendFine::Sending => FaceSendFine::Sending,
        SendFine::Opening => FaceSendFine::Opening,
        SendFine::NeedsWired => FaceSendFine::NeedsWired,
        SendFine::NoNetwork => FaceSendFine::NoNetwork,
        SendFine::NoClock => FaceSendFine::NoClock,
        SendFine::NoSource => FaceSendFine::NoSource,
        SendFine::SourceMissing => FaceSendFine::SourceMissing,
        SendFine::Failed => FaceSendFine::Failed,
        SendFine::Unsupported => FaceSendFine::Unsupported,
        SendFine::Conflict => FaceSendFine::Conflict,
        SendFine::NameConflict => FaceSendFine::NameConflict,
        SendFine::Held => FaceSendFine::Held,
    }
}

/// A send's flags as the register's bits.
pub fn send_flag_bits(f: &SendFlags) -> u16 {
    use anyway_control_face::numbers::send_flags as n;
    [
        (f.high_latency, n::HIGH_LATENCY),
        (f.own_clock, n::OWN_CLOCK),
        (f.packets_failing, n::PACKETS_FAILING),
        (f.serving_clock, n::SERVING_CLOCK),
        (f.name_taken, n::NAME_TAKEN),
    ]
    .iter()
    .filter(|(on, _)| *on)
    .fold(0, |bits, (_, bit)| bits | bit)
}

/// A send as the face keeps a sender.
pub fn sender_config(s: &SendStream) -> SenderConfig {
    SenderConfig {
        name: s.name.clone(),
        enabled: s.enabled,
        uid: s.uid.clone(),
        format: anyway_control_face::SendFormat {
            encoding: s.format.encoding.clone(),
            sample_rate: s.format.sample_rate,
            frames_per_packet: s.format.frames_per_packet,
        },
        group: s.group,
        port: s.port,
        session: u32::try_from(s.session_id).unwrap_or(u32::MAX),
        sources: s.sources.clone(),
    }
}

/// A send's state as the face reads a sender's status.
pub fn sender_status(st: &SendState) -> SenderStatus {
    SenderStatus {
        fine: face_send_fine(st.fine),
        flags: send_flag_bits(&st.flags),
        sdp: st.sdp.clone(),
        counters: st.counters,
        generation: st.generation,
    }
}

pub(super) fn role_number(r: ClockRole) -> u8 {
    match r {
        ClockRole::None => clock_role::NONE,
        ClockRole::Leading => clock_role::LEADING,
        ClockRole::Following => clock_role::FOLLOWING,
        ClockRole::Alone => clock_role::ALONE,
    }
}

/// A clock state as the face carries it: unknown fields 0 or empty, their bits clear.
pub fn clock_entry(c: &ClockState) -> ClockEntry {
    use anyway_control_face::numbers::clock_known as k;
    let mut e = ClockEntry {
        domain: c.domain,
        role: role_number(c.role),
        locked: c.locked,
        ..ClockEntry::default()
    };
    if let Some(id) = &c.leader {
        e.known |= k::LEADER_IDENTITY;
        e.leader_identity = id.clone();
    }
    if let Some(q) = c.leader_quality {
        e.known |= k::LEADER_QUALITY;
        (e.leader_priority1, e.leader_class) = (q.priority1, q.class);
        (e.leader_accuracy, e.leader_variance) = (q.accuracy, q.variance);
    }
    if let Some(id) = &c.own_identity {
        e.known |= k::OWN_IDENTITY;
        e.own_identity = id.clone();
    }
    if let Some(d) = c.own_dataset {
        e.known |= k::OWN_DATASET;
        (e.own_priority1, e.own_priority2) = (d.quality.priority1, d.priority2);
        (e.own_class, e.own_accuracy) = (d.quality.class, d.quality.accuracy);
        e.own_variance = d.quality.variance;
    }
    if let Some(ns) = c.offset_ns {
        e.known |= k::OFFSET;
        e.offset_ns = ns;
    }
    if let Some(ns) = c.jitter_ns {
        e.known |= k::JITTER;
        e.jitter_ns = ns;
    }
    if let Some(v) = c.steadiness {
        e.known |= k::STEADINESS;
        e.steadiness = v;
    }
    if let Some(t) = c.timestamping {
        e.known |= k::TIMESTAMPING;
        e.timestamping = match t {
            Timestamping::Software => 1,
            Timestamping::Hardware => 2,
        };
    }
    e
}

/// The engine's clock settings as kept: its domain, the priority1 its role announces (the
/// patch's `clock_role`: [`PRIMARY_PRIORITY1`], [`BACKUP_PRIORITY1`], or for automatic the
/// engine's own, as its clock says it or [`ENGINE_PRIORITY1`]) and its priority2. What the clock
/// announces now is in the clock entry's own dataset: the two differ until the engine applies
/// a role just set. The engine never leads only when its clock is run that way, which it does
/// not say here.
pub fn clock_settings(c: &ClockState, pin: ClockPin) -> ClockSettings {
    let own = c.own_dataset.map(|d| d.quality.priority1);
    let auto = own
        .filter(|p| ![PRIMARY_PRIORITY1, BACKUP_PRIORITY1].contains(p))
        .unwrap_or(ENGINE_PRIORITY1);
    ClockSettings {
        domain: c.domain,
        priority1: pin.priority1().unwrap_or(auto),
        priority2: c.own_dataset.map_or(ENGINE_PRIORITY2, |d| d.priority2),
        never_lead: false,
    }
}

pub(crate) fn wire_time(unix_ms: u64) -> WireTime {
    face_time(0, unix_ms).into()
}

pub fn alert_entry(a: &Alert) -> AlertEntry {
    AlertEntry {
        seq: a.seq,
        kind: a.kind.number(),
        level: a.level().number(),
        endpoint: a.about(),
        since: wire_time(a.since_unix_ms),
        text: a.text.clone(),
    }
}

/// What an alert says, as numbers and details (`words/`). The face leaves out an entry over its
/// bounds: a controller then shows the English.
pub fn alert_details(a: &Alert) -> AlertDetailsEntry {
    let detail = |d: &crate::words::Detail| DetailEntry {
        slot: d.slot,
        kind: d.kind,
        number: d.number,
        text: d.text.clone(),
    };
    let part = |said: &crate::words::Said| PartEntry {
        message: said.message,
        details: said.details.iter().map(detail).collect(),
    };
    AlertDetailsEntry {
        seq: a.seq,
        text: a.text.clone(),
        parts: a.parts.iter().map(part).collect(),
    }
}

pub fn event_entry(e: &LogEvent) -> EventEntry {
    EventEntry {
        seq: e.seq,
        time: wire_time(e.unix_ms),
        version: EVENT_LOG_VERSION,
        kind: e.kind.number(),
        endpoint: e.endpoint,
        source: (&e.who).into(),
        text: e.kind.text(),
    }
}

/// A description as the face reads it: the first stream's channels, the widest stream's, the
/// encoding, rate and packet time.
pub fn stream_facts(sdp: &str) -> Option<StreamFacts> {
    let parsed = Sdp::parse(sdp).ok()?;
    let streams = parsed.streams();
    let first = streams.first()?;
    let packet_time_us = match first.sample_rate {
        0 => 0,
        rate => (u64::from(first.frames_per_packet) * 1_000_000 / u64::from(rate)) as u32,
    };
    Some(StreamFacts {
        channels: first.channels,
        widest: streams.iter().map(|s| s.channels).max().unwrap_or(0),
        encoding: first.encoding.name().to_string(),
        sample_rate: first.sample_rate,
        packet_time_us,
    })
}

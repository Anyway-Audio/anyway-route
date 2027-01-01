// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

//! The engine's metrics in the Prometheus text exposition format (version 0.0.4), for the
//! `/metrics` endpoint. Pure: it reads the core and writes text.
//!
//! Names follow Prometheus's conventions: the prefix `anyway_route_`, base units (seconds),
//! `_total` on counters, `_info` on a series that only carries labels. Labels carry no private
//! data by default: a subscription or send is labelled by its endpoint number
//! (`subscription="3"`), alerts by their kind and level. A stream's name (which people often
//! write their own names into) and the PTP leader's clock identity (often made from a network
//! card's hardware address) are left out unless [`Options::names`] is set, and then only in
//! `anyway_route_subscription_info`, `anyway_route_send_info` and
//! `anyway_route_clock_leader_info`.

use std::fmt::Write as _;

use crate::core::Core;
use crate::dropouts::Counts;
use crate::health::{AlertKind, Level};
use crate::network::ClockRole;
use crate::resolve::Fine;
use crate::store::Mode;

/// The Content-Type of the answer.
pub const CONTENT_TYPE: &str = "text/plain; version=0.0.4; charset=utf-8";

/// What the metrics may say.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Options {
    /// Also give the names of subscriptions and sends, and the leader's identity, as labels.
    pub names: bool,
}

/// A family under its name, then under the name it had before, with the name to ask for instead:
/// both are written for one release, for dashboards that ask for the old one.
type Renamed = [(&'static str, Option<&'static str>); 2];
const PTP_LEADER_MESSAGES: Renamed = [
    ("anyway_route_ptp_leader_messages_total", None),
    (
        "anyway_route_ptp_master_messages_total",
        Some("anyway_route_ptp_leader_messages_total"),
    ),
];
const PTP_LEADER_INTERVAL: Renamed = [
    ("anyway_route_ptp_leader_interval_seconds", None),
    (
        "anyway_route_ptp_master_interval_seconds",
        Some("anyway_route_ptp_leader_interval_seconds"),
    ),
];
const PTP_LEADER_RATIO: Renamed = [
    ("anyway_route_ptp_leader_sync_rate_ratio", None),
    (
        "anyway_route_ptp_master_sync_rate_ratio",
        Some("anyway_route_ptp_leader_sync_rate_ratio"),
    ),
];

/// The HELP of a [`Renamed`] family.
fn help_of(now: Option<&str>, help: &str) -> String {
    match now {
        None => help.to_string(),
        Some(now) => format!("Deprecated, use {now}. {help}"),
    }
}

/// A label value as the format writes it: `\`, `"` and line feeds escaped.
pub fn escape(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    for c in value.chars() {
        match c {
            '\\' => out.push_str("\\\\"),
            '"' => out.push_str("\\\""),
            '\n' => out.push_str("\\n"),
            c => out.push(c),
        }
    }
    out
}

struct Out(String);

impl Out {
    fn family(&mut self, name: &str, kind: &str, help: &str) {
        let _ = writeln!(self.0, "# HELP {name} {help}");
        let _ = writeln!(self.0, "# TYPE {name} {kind}");
    }

    fn sample(&mut self, name: &str, labels: &str, value: impl std::fmt::Display) {
        if labels.is_empty() {
            let _ = writeln!(self.0, "{name} {value}");
        } else {
            let _ = writeln!(self.0, "{name}{{{labels}}} {value}");
        }
    }
}

fn seconds(ns: i64) -> f64 {
    ns as f64 / 1e9
}

fn fine_name(f: Fine) -> &'static str {
    match f {
        Fine::Disabled => "disabled",
        Fine::Missing => "missing",
        Fine::Found => "found",
        Fine::Receiving => "receiving",
        Fine::Conflict => "conflict",
        Fine::FormatMismatch => "format_mismatch",
        Fine::NoOutputDevice => "no_output_device",
        Fine::NoOutputs => "no_outputs",
        Fine::Held => "held",
    }
}

/// How the patch file stands.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum PatchState {
    /// Read as it was written (or new).
    #[default]
    Ok,
    /// Read from its previous copy (the PatchRecovered alert stands).
    Recovered,
    /// Neither could be read: the engine runs on an empty patch (the PatchUnreadable alert).
    Unreadable,
}

/// One subscription, as the metrics read it.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct SubscriptionSnapshot {
    pub id: u32,
    /// Its stream name; only with [`Options::names`].
    pub name: Option<String>,
    pub enabled: bool,
    /// The silence alert stands for it.
    pub silent: bool,
    pub fine: Option<Fine>,
    /// The grade's number: 0 off (or no point yet), 1 OK, 2 warn, 3 fail.
    pub grade: u8,
    pub counts: Counts,
    pub longest_unplayed_ms: u64,
    pub missing_total: u64,
    pub headroom_ms: Option<f64>,
}

/// One send, as the metrics read it.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct SendSnapshot {
    pub id: u32,
    /// Its stream name; only with [`Options::names`].
    pub name: Option<String>,
    pub sending: bool,
    pub sent: u64,
    pub failed: u64,
    pub resyncs: u64,
    /// Packets the source had too little audio for: the send was late with them.
    pub source_gaps: u64,
}

/// Interruptions of the sound devices opened directly, since the engine started.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct CardCounts {
    /// Times the input stopped for a moment, and for how long in all.
    pub input_stops: u64,
    pub input_stopped_ms: u64,
    /// Errors the output got over: its buffer ran empty, most often.
    pub output_errors: u64,
}

/// What the metrics say, read from the core in one go (under its lock) so that the text can be
/// written after the lock is let go. Each subscription's summary is worked out once.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Snapshot {
    /// Seconds since the program started, and when it did (unix seconds). Not the core's to
    /// know: whoever serves the text sets them; [`snapshot`] leaves them 0.
    pub uptime_seconds: f64,
    pub start_time_seconds: u64,
    pub patch: PatchState,
    pub patch_mode: Mode,
    pub role: ClockRole,
    pub locked: bool,
    pub domain: u8,
    pub offset_ns: Option<i64>,
    pub path_delay_ns: Option<i64>,
    pub jitter_ns: Option<i64>,
    /// The leader's identity; only with [`Options::names`].
    pub leader: Option<String>,
    pub leader_changes: u64,
    /// What the PTP clock received; None while no clock runs.
    pub ptp: Option<crate::network::PtpCounts>,
    /// The Sync rate from the leader followed against the rate it states.
    pub sync_ratio: Option<f64>,
    /// The steps the step guard holds, by PTP domain.
    pub steps_held: Vec<(u8, i64)>,
    pub subscriptions: Vec<SubscriptionSnapshot>,
    pub sends: Vec<SendSnapshot>,
    /// What the sound devices count.
    pub card: CardCounts,
    /// Alerts raised now and since the start, in the order of [`AlertKind::ALL`].
    pub alerts: Vec<(AlertKind, [u64; 2])>,
    pub healthy: bool,
    /// The received audio of all streams, in bytes, and the most it may take.
    pub audio_bytes: [u64; 2],
    /// Streams seen announced and devices found, each held and at most.
    pub announced: [u64; 2],
    pub devices: [u64; 2],
}

/// Reads what the metrics say from the core.
pub fn snapshot(core: &Core, options: Options) -> Snapshot {
    let health = core.health();
    let clock = core.clock();
    let names = options.names;
    let subscriptions = core
        .patch()
        .subscriptions
        .iter()
        .map(|s| {
            let summary = health.link_summary(s.id);
            SubscriptionSnapshot {
                id: s.id,
                name: names.then(|| s.name.clone()),
                enabled: s.enabled,
                silent: health
                    .alerts()
                    .iter()
                    .any(|a| a.kind == AlertKind::Silence && a.endpoint == s.id),
                fine: core.state(s.id).map(|st| st.fine),
                grade: summary
                    .as_ref()
                    .and_then(|l| l.grade)
                    .map_or(0, |g| g.number()),
                counts: core.counters(s.id).unwrap_or_default().since_start,
                longest_unplayed_ms: core.counters(s.id).map_or(0, |c| c.longest_unplayed_ms),
                missing_total: summary.as_ref().map_or(0, |l| l.missing_total),
                headroom_ms: summary.and_then(|l| l.headroom_ms),
            }
        })
        .collect();
    let sends = core
        .patch()
        .sends
        .iter()
        .map(|s| {
            let st = core.send_state(s.id);
            SendSnapshot {
                id: s.id,
                name: names.then(|| s.name.clone()),
                sending: st.is_some_and(|st| st.fine == crate::send_state::SendFine::Sending),
                sent: st.map_or(0, |st| st.counters[0]),
                failed: st.map_or(0, |st| st.counters[1]),
                resyncs: st.map_or(0, |st| st.counters[2]),
                source_gaps: st.map_or(0, |st| st.counters[3]),
            }
        })
        .collect();
    let patch = if health
        .alerts()
        .iter()
        .any(|a| a.kind == AlertKind::PatchUnreadable)
    {
        PatchState::Unreadable
    } else if health
        .alerts()
        .iter()
        .any(|a| a.kind == AlertKind::PatchRecovered)
    {
        PatchState::Recovered
    } else {
        PatchState::Ok
    };
    let mut snap = Snapshot {
        patch,
        patch_mode: core.store_mode(),
        role: clock.role,
        locked: clock.locked,
        domain: clock.domain,
        offset_ns: clock.offset_ns,
        path_delay_ns: clock.path_delay_ns,
        jitter_ns: clock.jitter_ns,
        leader: clock.leader.clone().filter(|_| names),
        leader_changes: health.clock_summary().leader_changes,
        ptp: core.ptp_counts().copied(),
        sync_ratio: health.sync_ratio(),
        steps_held: core.steps_held().to_vec(),
        subscriptions,
        sends,
        card: core.card(),
        healthy: !health.alerts().iter().any(|a| a.level() == Level::Fail),
        audio_bytes: [core.audio_held(), core.audio_limit()],
        announced: [
            core.streams_seen_count() as u64,
            core.patch().profile.announced() as u64,
        ],
        devices: [
            core.engines().len() as u64,
            core.patch().profile.engines() as u64,
        ],
        ..Snapshot::default()
    };
    let counts = |kind| {
        let now = health.alerts().iter().filter(|a| a.kind == kind).count() as u64;
        (kind, [now, health.raised_total(kind)])
    };
    snap.alerts = AlertKind::ALL.into_iter().map(counts).collect();
    snap
}

/// The metrics, as of now: [`snapshot`] then [`format()`].
pub fn render(core: &Core, options: Options) -> String {
    format(&snapshot(core, options))
}

/// A counter family: its name, its help and how its value is read.
type Counter = (&'static str, &'static str, fn(&SubscriptionSnapshot) -> f64);

/// A send's counter family, as [`Counter`] is a subscription's.
type SendCounter = (&'static str, &'static str, fn(&SendSnapshot) -> u64);

/// The text of a snapshot.
pub fn format(snap: &Snapshot) -> String {
    let mut o = Out(String::new());

    o.family("anyway_route_info", "gauge", "The engine's version.");
    o.sample(
        "anyway_route_info",
        &format!("version=\"{}\"", escape(env!("CARGO_PKG_VERSION"))),
        1,
    );

    o.family(
        "anyway_route_clock_role",
        "gauge",
        "1 for the PTP clock's role now (none, leading, following, alone), 0 for the others.",
    );
    for (role, name) in [
        (ClockRole::None, "none"),
        (ClockRole::Leading, "leading"),
        (ClockRole::Following, "following"),
        (ClockRole::Alone, "alone"),
    ] {
        o.sample(
            "anyway_route_clock_role",
            &format!("role=\"{name}\""),
            u8::from(snap.role == role),
        );
    }
    o.family(
        "anyway_route_clock_locked",
        "gauge",
        "1 when the PTP clock has a time to give (following and locked, or leading).",
    );
    o.sample("anyway_route_clock_locked", "", u8::from(snap.locked));
    o.family("anyway_route_clock_domain", "gauge", "The PTP domain.");
    o.sample("anyway_route_clock_domain", "", snap.domain);
    for (name, help, value) in [
        (
            "anyway_route_clock_offset_seconds",
            "This clock less the leader's, as measured now.",
            snap.offset_ns,
        ),
        (
            "anyway_route_clock_path_delay_seconds",
            "The mean path delay to the leader, as measured now.",
            snap.path_delay_ns,
        ),
        (
            "anyway_route_clock_jitter_seconds",
            "The scatter (RMS) of the leader's Sync arrivals around the clock's fit.",
            snap.jitter_ns,
        ),
    ] {
        // A value not known is left out, as the format means it to be.
        if let Some(ns) = value {
            o.family(name, "gauge", help);
            o.sample(name, "", seconds(ns));
        }
    }
    o.family(
        "anyway_route_clock_leader_changes_total",
        "counter",
        "Changes of the PTP leader followed since the engine started.",
    );
    o.sample(
        "anyway_route_clock_leader_changes_total",
        "",
        snap.leader_changes,
    );
    if let Some(p) = &snap.ptp {
        o.family(
            "anyway_route_ptp_received_total",
            "counter",
            "Datagrams the PTP clock read on its two ports, before any check, since it started.",
        );
        o.sample("anyway_route_ptp_received_total", "", p.received);
        o.family(
            "anyway_route_ptp_messages_total",
            "counter",
            "PTP messages of other clocks accepted, by type, since the clock started (ER 1009 5.4 to 5.7: compare the rate with the leader's stated interval).",
        );
        for (t, n) in [
            ("announce", p.announces),
            ("sync", p.syncs),
            ("follow_up", p.follow_ups),
            ("delay_resp", p.delay_resps),
        ] {
            o.sample(
                "anyway_route_ptp_messages_total",
                &format!("type=\"{t}\""),
                n,
            );
        }
        o.family(
            "anyway_route_ptp_refused_total",
            "counter",
            "PTP datagrams refused before the clock read them, by why, since the clock started.",
        );
        for (why, n) in [
            ("malformed", p.malformed),
            ("other_domain", p.other_domain),
            ("off_link", p.off_link),
            ("not_for_us", p.not_for_us),
        ] {
            o.sample(
                "anyway_route_ptp_refused_total",
                &format!("why=\"{why}\""),
                n,
            );
        }
        o.family(
            "anyway_route_ptp_delay_reqs_sent_total",
            "counter",
            "Delay_Reqs the clock sent to the leaders it followed, since it started.",
        );
        o.sample(
            "anyway_route_ptp_delay_reqs_sent_total",
            "",
            p.delay_reqs_sent,
        );
        o.family(
            "anyway_route_ptp_delay_resps_missing_total",
            "counter",
            "Of those, the ones that got no Delay_Resp within 1 s, since the clock started (ER 1009 5.6).",
        );
        o.sample(
            "anyway_route_ptp_delay_resps_missing_total",
            "",
            p.delay_resps_missing,
        );
        // Each of these also under its name of before, for one release (docs/metrics.md).
        for (name, now) in PTP_LEADER_MESSAGES {
            o.family(
                name,
                "counter",
                &help_of(now, "Syncs and Announces from the port of the leader followed, before any check, since the clock started (ER 1009 5.4, 5.5)."),
            );
            for (t, n) in [("sync", p.leader_syncs), ("announce", p.leader_announces)] {
                o.sample(name, &format!("type=\"{t}\""), n);
            }
        }
        // Only an interval of -7..=4: 127 is none stated, anything else is suspect.
        let in_range = |log: Option<i8>| log.filter(|l| (-7..=4).contains(l));
        let intervals = [
            ("sync", in_range(p.leader_sync_log_interval)),
            ("announce", in_range(p.leader_announce_log_interval)),
        ];
        if intervals.iter().any(|(_, log)| log.is_some()) {
            for (name, now) in PTP_LEADER_INTERVAL {
                o.family(
                    name,
                    "gauge",
                    &help_of(
                        now,
                        "The interval the leader followed states for its Syncs and its Announces.",
                    ),
                );
                for (t, log) in intervals {
                    if let Some(log) = log {
                        o.sample(name, &format!("type=\"{t}\""), 2f64.powi(i32::from(log)));
                    }
                }
            }
        }
        if let Some(ratio) = snap.sync_ratio {
            for (name, now) in PTP_LEADER_RATIO {
                o.family(
                    name,
                    "gauge",
                    &help_of(now, "Syncs from the leader followed over the last 10 s against the rate it states (1 as stated; over 1.5 raises ptp_excess_traffic)."),
                );
                o.sample(name, "", ratio);
            }
        }
        o.family(
            "anyway_route_ptp_management_received_total",
            "counter",
            "PTP management messages heard (not the clock's own), since it started (ER 1009 5.8, 5.9).",
        );
        o.sample(
            "anyway_route_ptp_management_received_total",
            "",
            p.management_received,
        );
        o.family(
            "anyway_route_ptp_management_total",
            "counter",
            "PTP management messages by how they were taken, since the clock started.",
        );
        for (outcome, n) in [
            ("answered", p.management_answered),
            ("not_supported", p.management_not_supported),
            ("ignored", p.management_ignored),
            ("rate_limited", p.management_rate_limited),
        ] {
            o.sample(
                "anyway_route_ptp_management_total",
                &format!("outcome=\"{outcome}\""),
                n,
            );
        }
    }
    if !snap.steps_held.is_empty() {
        o.family(
            "anyway_route_ptp_step_held_seconds",
            "gauge",
            "The step of the leader's time the step guard (--ptp-max-step) holds, new minus old, by PTP domain; only while one is held.",
        );
        for (domain, by_ns) in &snap.steps_held {
            o.sample(
                "anyway_route_ptp_step_held_seconds",
                &format!("domain=\"{domain}\""),
                *by_ns as f64 / 1e9,
            );
        }
    }
    if let Some(leader) = &snap.leader {
        o.family(
            "anyway_route_clock_leader_info",
            "gauge",
            "The PTP leader's clock identity.",
        );
        o.sample(
            "anyway_route_clock_leader_info",
            &format!("leader=\"{}\"", escape(leader)),
            1,
        );
    }

    let subs = &snap.subscriptions;
    if subs.iter().any(|s| s.name.is_some()) {
        o.family(
            "anyway_route_subscription_info",
            "gauge",
            "A subscription's stream name.",
        );
        for s in subs {
            if let Some(name) = &s.name {
                o.sample(
                    "anyway_route_subscription_info",
                    &format!("subscription=\"{}\",name=\"{}\"", s.id, escape(name)),
                    1,
                );
            }
        }
    }
    let label = |id: u32| format!("subscription=\"{id}\"");
    if !subs.is_empty() {
        o.family(
            "anyway_route_subscription_enabled",
            "gauge",
            "1 when the subscription is enabled.",
        );
        for s in subs {
            o.sample(
                "anyway_route_subscription_enabled",
                &label(s.id),
                u8::from(s.enabled),
            );
        }
        o.family(
            "anyway_route_subscription_state",
            "gauge",
            "1 for the subscription's fine state now.",
        );
        for s in subs {
            o.sample(
                "anyway_route_subscription_state",
                &format!(
                    "{},state=\"{}\"",
                    label(s.id),
                    fine_name(s.fine.unwrap_or(Fine::Missing))
                ),
                1,
            );
        }
        o.family(
            "anyway_route_subscription_grade",
            "gauge",
            "The link's grade: 0 off, 1 OK, 2 warn, 3 fail.",
        );
        for s in subs {
            o.sample("anyway_route_subscription_grade", &label(s.id), s.grade);
        }
        o.family(
            "anyway_route_subscription_silent",
            "gauge",
            "1 while the silence alert stands for the subscription (enabled, no packet for 2 s, held 5 s).",
        );
        for s in subs {
            o.sample(
                "anyway_route_subscription_silent",
                &label(s.id),
                u8::from(s.silent),
            );
        }
        let counts: [Counter; 9] = [
            (
                "anyway_route_subscription_packets_received_total",
                "Packets taken from the stream since the engine started.",
                |s| s.counts.received as f64,
            ),
            (
                "anyway_route_subscription_packets_lost_total",
                "Packets that never arrived since the engine started.",
                |s| s.counts.lost as f64,
            ),
            (
                "anyway_route_subscription_packets_late_total",
                "Packets that arrived too late to be kept since the engine started.",
                |s| s.counts.late as f64,
            ),
            (
                "anyway_route_subscription_packets_reordered_total",
                "Packets that arrived after a later one since the engine started.",
                |s| s.counts.reordered as f64,
            ),
            (
                "anyway_route_subscription_packets_duplicated_total",
                "Packets whose sequence number had already arrived (among the last 1,024), since the engine started.",
                |s| s.counts.duplicates as f64,
            ),
            (
                "anyway_route_subscription_resyncs_total",
                "Times the playout jumped its position to the stream's since the engine started.",
                |s| s.counts.resyncs as f64,
            ),
            (
                "anyway_route_subscription_dropouts_total",
                "Dropouts (audio not played for 20 ms or more while receiving) since the engine started.",
                |s| s.counts.dropouts as f64,
            ),
            (
                "anyway_route_subscription_dropout_seconds_total",
                "The dropouts' total length since the engine started.",
                |s| s.counts.dropout_ms as f64 / 1000.0,
            ),
            (
                "anyway_route_subscription_missing_total",
                "Times the subscription went missing (no packet for 2 s) since the engine started.",
                |s| s.missing_total as f64,
            ),
        ];
        for (name, help, value) in counts {
            o.family(name, "counter", help);
            for s in subs {
                o.sample(name, &label(s.id), value(s));
            }
        }
        o.family(
            "anyway_route_subscription_unplayed_longest_seconds",
            "gauge",
            "The longest time in which packets arrived all along and nothing of them was played since the engine started, one that goes on included, as its passes see it (about 0.1 s apart).",
        );
        for s in subs {
            o.sample(
                "anyway_route_subscription_unplayed_longest_seconds",
                &label(s.id),
                s.longest_unplayed_ms as f64 / 1000.0,
            );
        }
        if subs.iter().any(|s| s.headroom_ms.is_some()) {
            o.family(
                "anyway_route_subscription_headroom_seconds",
                "gauge",
                "The tightest headroom over the last 10 s: how much later packets could have come before silence was played.",
            );
            for s in subs {
                if let Some(ms) = s.headroom_ms {
                    o.sample(
                        "anyway_route_subscription_headroom_seconds",
                        &label(s.id),
                        ms / 1000.0,
                    );
                }
            }
        }
    }

    let sends = &snap.sends;
    if !sends.is_empty() {
        if sends.iter().any(|s| s.name.is_some()) {
            o.family("anyway_route_send_info", "gauge", "A send's stream name.");
            for s in sends {
                if let Some(name) = &s.name {
                    o.sample(
                        "anyway_route_send_info",
                        &format!("send=\"{}\",name=\"{}\"", s.id, escape(name)),
                        1,
                    );
                }
            }
        }
        o.family(
            "anyway_route_send_sending",
            "gauge",
            "1 while the send is sending.",
        );
        for s in sends {
            o.sample(
                "anyway_route_send_sending",
                &format!("send=\"{}\"", s.id),
                u8::from(s.sending),
            );
        }
        let send_counts: [SendCounter; 4] = [
            (
                "anyway_route_send_packets_sent_total",
                "Packets sent since the send was last opened, as of its last report.",
                |s| s.sent,
            ),
            (
                "anyway_route_send_packets_failed_total",
                "Packets that failed to leave since the send was last opened.",
                |s| s.failed,
            ),
            (
                "anyway_route_send_packets_late_total",
                "Packets the source had too little audio for (the capture was late; they went out with silence) since the send was last opened.",
                |s| s.source_gaps,
            ),
            (
                "anyway_route_send_resyncs_total",
                "Times the send jumped its position to the clock's since it was last opened.",
                |s| s.resyncs,
            ),
        ];
        for (name, help, value) in send_counts {
            o.family(name, "counter", help);
            for s in sends {
                o.sample(name, &format!("send=\"{}\"", s.id), value(s));
            }
        }
    }

    o.family(
        "anyway_route_input_device_stops_total",
        "counter",
        "Times the sound device's input stopped for a moment (its buffer ran over) since the engine started: the sends have silence there. Not for a virtual card.",
    );
    o.sample(
        "anyway_route_input_device_stops_total",
        "",
        snap.card.input_stops,
    );
    o.family(
        "anyway_route_input_device_stopped_seconds_total",
        "counter",
        "How long those stops were in all, about.",
    );
    o.sample(
        "anyway_route_input_device_stopped_seconds_total",
        "",
        snap.card.input_stopped_ms as f64 / 1_000.0,
    );
    o.family(
        "anyway_route_output_device_errors_total",
        "counter",
        "Errors the sound device's output got over (its buffer ran empty, most often) since the engine started. Not for a virtual card.",
    );
    o.sample(
        "anyway_route_output_device_errors_total",
        "",
        snap.card.output_errors,
    );

    // Set by whoever serves the text; left out while they are not.
    if snap.start_time_seconds != 0 {
        o.family(
            "anyway_route_uptime_seconds",
            "gauge",
            "Seconds since the program started.",
        );
        o.sample("anyway_route_uptime_seconds", "", snap.uptime_seconds);
        o.family(
            "anyway_route_start_time_seconds",
            "gauge",
            "When the program started, in seconds since the Unix epoch: a change is a restart.",
        );
        o.sample(
            "anyway_route_start_time_seconds",
            "",
            snap.start_time_seconds,
        );
    }
    for ([held, most], [name, limit], what) in [
        (
            snap.audio_bytes,
            [
                "anyway_route_received_audio_bytes",
                "anyway_route_received_audio_limit_bytes",
            ],
            "memory the received audio of all streams takes",
        ),
        (
            snap.announced,
            [
                "anyway_route_announced_streams",
                "anyway_route_announced_streams_limit",
            ],
            "streams seen announced on the network",
        ),
        (
            snap.devices,
            [
                "anyway_route_devices_found",
                "anyway_route_devices_found_limit",
            ],
            "other devices listed",
        ),
    ] {
        o.family(name, "gauge", &format!("The {what}."));
        o.sample(name, "", held);
        o.family(limit, "gauge", &format!("The most: {what}."));
        o.sample(limit, "", most);
    }
    o.family(
        "anyway_route_patch_state",
        "gauge",
        "1 for how the patch file stands now: ok, recovered (read from its previous copy) or unreadable (an empty patch).",
    );
    for (state, name) in [
        (PatchState::Ok, "ok"),
        (PatchState::Recovered, "recovered"),
        (PatchState::Unreadable, "unreadable"),
    ] {
        o.sample(
            "anyway_route_patch_state",
            &format!("state=\"{name}\""),
            u8::from(snap.patch == state),
        );
    }
    o.family(
        "anyway_route_patch_mode",
        "gauge",
        "1 for what the engine may do with the patch file: normal, read_only or pinned.",
    );
    for (mode, name) in [
        (Mode::Normal, "normal"),
        (Mode::ReadOnly, "read_only"),
        (Mode::Pinned, "pinned"),
    ] {
        o.sample(
            "anyway_route_patch_mode",
            &format!("mode=\"{name}\""),
            u8::from(snap.patch_mode == mode),
        );
    }

    o.family(
        "anyway_route_alerts",
        "gauge",
        "Alerts raised now, by kind and level.",
    );
    for (kind, [now, _]) in &snap.alerts {
        for name in [Some(kind.name()), kind.deprecated_name()]
            .into_iter()
            .flatten()
        {
            o.sample(
                "anyway_route_alerts",
                &format!("kind=\"{name}\",level=\"{}\"", kind.level().name()),
                *now,
            );
        }
    }
    o.family(
        "anyway_route_alerts_raised_total",
        "counter",
        "Alerts raised since the engine started, by kind.",
    );
    for (kind, [_, raised]) in &snap.alerts {
        for name in [Some(kind.name()), kind.deprecated_name()]
            .into_iter()
            .flatten()
        {
            o.sample(
                "anyway_route_alerts_raised_total",
                &format!("kind=\"{name}\""),
                *raised,
            );
        }
    }
    o.family(
        "anyway_route_healthy",
        "gauge",
        "1 when no alert of level fail is raised.",
    );
    o.sample("anyway_route_healthy", "", u8::from(snap.healthy));
    o.0
}

#[cfg(test)]
mod tests;

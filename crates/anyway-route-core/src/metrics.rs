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
use crate::health::{AlertKind, Level};
use crate::network::ClockRole;
use crate::resolve::Fine;

/// The Content-Type of the answer.
pub const CONTENT_TYPE: &str = "text/plain; version=0.0.4; charset=utf-8";

/// What the metrics may say.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Options {
    /// Also give the names of subscriptions and sends, and the leader's identity, as labels.
    pub names: bool,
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
    }
}

/// The metrics, as of now.
pub fn render(core: &Core, options: Options) -> String {
    let mut o = Out(String::new());
    let health = core.health();
    let clock = core.clock();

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
            u8::from(clock.role == role),
        );
    }
    o.family(
        "anyway_route_clock_locked",
        "gauge",
        "1 when the PTP clock has a time to give (following and locked, or leading).",
    );
    o.sample("anyway_route_clock_locked", "", u8::from(clock.locked));
    o.family("anyway_route_clock_domain", "gauge", "The PTP domain.");
    o.sample("anyway_route_clock_domain", "", clock.domain);
    for (name, help, value) in [
        (
            "anyway_route_clock_offset_seconds",
            "This clock less the leader's, as measured now.",
            clock.offset_ns,
        ),
        (
            "anyway_route_clock_path_delay_seconds",
            "The mean path delay to the leader, as measured now.",
            clock.path_delay_ns,
        ),
        (
            "anyway_route_clock_jitter_seconds",
            "The scatter (RMS) of the leader's Sync arrivals around the clock's fit.",
            clock.jitter_ns,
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
        health.clock_summary().leader_changes,
    );
    if options.names {
        if let Some(leader) = &clock.leader {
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
    }

    let subs = &core.patch().subscriptions;
    if options.names && !subs.is_empty() {
        o.family(
            "anyway_route_subscription_info",
            "gauge",
            "A subscription's stream name.",
        );
        for s in subs {
            o.sample(
                "anyway_route_subscription_info",
                &format!("subscription=\"{}\",name=\"{}\"", s.id, escape(&s.name)),
                1,
            );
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
            let fine = core.state(s.id).map_or(Fine::Missing, |st| st.fine);
            o.sample(
                "anyway_route_subscription_state",
                &format!("{},state=\"{}\"", label(s.id), fine_name(fine)),
                1,
            );
        }
        o.family(
            "anyway_route_subscription_grade",
            "gauge",
            "The link's grade: 0 off, 1 OK, 2 warn, 3 fail.",
        );
        for s in subs {
            let grade = health
                .link_summary(s.id)
                .and_then(|l| l.grade)
                .map_or(0, |g| g.number());
            o.sample("anyway_route_subscription_grade", &label(s.id), grade);
        }
        let counts = [
            (
                "anyway_route_subscription_packets_received_total",
                "Packets taken from the stream since the engine started.",
            ),
            (
                "anyway_route_subscription_packets_lost_total",
                "Packets that never arrived since the engine started.",
            ),
            (
                "anyway_route_subscription_packets_late_total",
                "Packets that arrived too late to be kept since the engine started.",
            ),
            (
                "anyway_route_subscription_packets_reordered_total",
                "Packets that arrived after a later one since the engine started.",
            ),
            (
                "anyway_route_subscription_resyncs_total",
                "Times the playout jumped its position to the stream's since the engine started.",
            ),
            (
                "anyway_route_subscription_dropouts_total",
                "Dropouts (audio not played for 20 ms or more while receiving) since the engine started.",
            ),
            (
                "anyway_route_subscription_dropout_seconds_total",
                "The dropouts' total length since the engine started.",
            ),
            (
                "anyway_route_subscription_missing_total",
                "Times the subscription went missing (no packet for 2 s) since the engine started.",
            ),
        ];
        for (i, (name, help)) in counts.iter().enumerate() {
            o.family(name, "counter", help);
            for s in subs {
                let c = core.counters(s.id).unwrap_or_default().since_start;
                let missing = health.link_summary(s.id).map_or(0, |l| l.missing_total);
                let value = match i {
                    0 => c.received as f64,
                    1 => c.lost as f64,
                    2 => c.late as f64,
                    3 => c.reordered as f64,
                    4 => c.resyncs as f64,
                    5 => c.dropouts as f64,
                    6 => c.dropout_ms as f64 / 1000.0,
                    _ => missing as f64,
                };
                o.sample(name, &label(s.id), value);
            }
        }
        let headrooms: Vec<(u32, f64)> = subs
            .iter()
            .filter_map(|s| Some((s.id, health.link_summary(s.id)?.headroom_ms?)))
            .collect();
        if !headrooms.is_empty() {
            o.family(
                "anyway_route_subscription_headroom_seconds",
                "gauge",
                "The tightest headroom over the last 10 s: how much later packets could have come before silence was played.",
            );
            for (id, ms) in headrooms {
                o.sample(
                    "anyway_route_subscription_headroom_seconds",
                    &label(id),
                    ms / 1000.0,
                );
            }
        }
    }

    let sends = &core.patch().sends;
    if !sends.is_empty() {
        if options.names {
            o.family("anyway_route_send_info", "gauge", "A send's stream name.");
            for s in sends {
                o.sample(
                    "anyway_route_send_info",
                    &format!("send=\"{}\",name=\"{}\"", s.id, escape(&s.name)),
                    1,
                );
            }
        }
        o.family(
            "anyway_route_send_sending",
            "gauge",
            "1 while the send is sending.",
        );
        for s in sends {
            let on = core
                .send_state(s.id)
                .is_some_and(|st| st.fine == crate::send_state::SendFine::Sending);
            o.sample(
                "anyway_route_send_sending",
                &format!("send=\"{}\"", s.id),
                u8::from(on),
            );
        }
        o.family(
            "anyway_route_send_packets_sent",
            "gauge",
            "Packets sent since the send was last opened, as of its last report.",
        );
        for s in sends {
            let sent = core.send_state(s.id).map_or(0, |st| st.counters[0]);
            o.sample(
                "anyway_route_send_packets_sent",
                &format!("send=\"{}\"", s.id),
                sent,
            );
        }
    }

    o.family(
        "anyway_route_alerts",
        "gauge",
        "Alerts raised now, by kind and level.",
    );
    for kind in AlertKind::ALL {
        let n = health.alerts().iter().filter(|a| a.kind == kind).count();
        o.sample(
            "anyway_route_alerts",
            &format!("kind=\"{}\",level=\"{}\"", kind.name(), kind.level().name()),
            n,
        );
    }
    o.family(
        "anyway_route_alerts_raised_total",
        "counter",
        "Alerts raised since the engine started, by kind.",
    );
    for kind in AlertKind::ALL {
        o.sample(
            "anyway_route_alerts_raised_total",
            &format!("kind=\"{}\"", kind.name()),
            health.raised_total(kind),
        );
    }
    let fail = health.alerts().iter().any(|a| a.level() == Level::Fail);
    o.family(
        "anyway_route_healthy",
        "gauge",
        "1 when no alert of level fail is raised.",
    );
    o.sample("anyway_route_healthy", "", u8::from(!fail));
    o.0
}

#[cfg(test)]
mod tests;

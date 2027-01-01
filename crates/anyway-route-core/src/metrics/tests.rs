// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

use std::path::PathBuf;

use super::*;
use crate::health::ClockEvent;
use crate::network::ClockState;
use crate::patch::{MapEntry, PathEntry, Subscription};
use crate::store::Store;

struct Dir(PathBuf);
impl Dir {
    fn new(tag: &str) -> Dir {
        let d = std::env::temp_dir().join(format!(
            "anyway-route-core-metrics-{}-{tag}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        Dir(d)
    }
}
impl Drop for Dir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn core(d: &Dir) -> Core {
    let mut c = Core::open(
        Store::at(d.0.join("patch.toml")),
        None,
        "Metrics test",
        None,
        vec!["Out 1".into(), "Out 2".into()],
        true,
        0,
        1_000,
    );
    c.add(
        1,
        1_000,
        Subscription {
            id: 1,
            label: "label 1".into(),
            name: "Alice's \"desk\"".into(),
            identity: None,
            follow: None,
            enabled: true,
            last_ptp: true,
            redundant_set: 0,
            delay_us: None,
            map: vec![MapEntry {
                output: 1,
                channel: 1,
            }],
            paths: vec![PathEntry {
                endpoint: 1,
                sdp: None,
            }],
        },
    )
    .unwrap();
    c.set_clock(ClockState {
        role: ClockRole::Following,
        locked: true,
        leader: Some("00-1D-C1-FF-FE-12-34-56".into()),
        jitter_ns: Some(1_500),
        path_delay_ns: Some(42_000),
        ..ClockState::none(0)
    });
    for s in 0..=6u64 {
        c.tick(s * 1000, 1_000 + s * 1000);
    }
    c
}

/// Every line is a comment or `name{labels} value`, every family has HELP and TYPE first,
/// and every name has the prefix.
fn check_format(text: &str) {
    let mut typed = std::collections::BTreeSet::new();
    for line in text.lines() {
        if let Some(rest) = line.strip_prefix("# TYPE ") {
            let (name, kind) = rest.split_once(' ').unwrap();
            assert!(["gauge", "counter"].contains(&kind), "{line}");
            assert!(
                typed.insert(name.to_string()),
                "one TYPE per family: {name}"
            );
            continue;
        }
        if line.starts_with("# HELP ") {
            continue;
        }
        let name_end = line.find(['{', ' ']).unwrap();
        let name = &line[..name_end];
        assert!(name.starts_with("anyway_route_"), "{line}");
        assert!(typed.contains(name), "a sample before its TYPE: {line}");
        let value = line.rsplit(' ').next().unwrap();
        assert!(value.parse::<f64>().is_ok(), "{line}");
    }
}

#[test]
fn the_metrics_are_in_the_text_format_with_no_names_by_default() {
    let d = Dir::new("plain");
    let c = core(&d);
    let text = render(&c, Options::default());
    check_format(&text);
    assert!(text.contains("anyway_route_clock_locked 1\n"));
    assert!(text.contains("anyway_route_clock_role{role=\"following\"} 1\n"));
    assert!(text.contains("anyway_route_clock_path_delay_seconds 0.000042\n"));
    assert!(text.contains("anyway_route_clock_jitter_seconds 0.0000015\n"));
    assert!(
        !text.contains("anyway_route_clock_offset_seconds"),
        "not known: left out"
    );
    assert!(text.contains("anyway_route_subscription_packets_lost_total{subscription=\"1\"} 0\n"));
    assert!(
        text.contains("anyway_route_subscription_state{subscription=\"1\",state=\"missing\"} 1\n")
    );
    assert!(text.contains("anyway_route_alerts{kind=\"silence\",level=\"fail\"} 1\n"));
    assert!(text.contains("anyway_route_alerts_raised_total{kind=\"silence\"} 1\n"));
    assert!(text.contains("anyway_route_subscription_missing_total{subscription=\"1\"} 1\n"));
    assert!(text.contains("anyway_route_healthy 0\n"));
    assert!(!text.contains("Alice"), "no stream name");
    assert!(!text.contains("00-1D"), "no clock identity");
}

#[test]
fn names_are_given_only_when_asked_for_and_escaped() {
    let d = Dir::new("names");
    let c = core(&d);
    let text = render(&c, Options { names: true });
    check_format(&text);
    assert!(text.contains(
        "anyway_route_subscription_info{subscription=\"1\",name=\"Alice's \\\"desk\\\"\"} 1\n"
    ));
    assert!(text.contains("anyway_route_clock_leader_info{leader=\"00-1D-C1-FF-FE-12-34-56\"} 1\n"));
    assert_eq!(escape("a\\b\nc\""), "a\\\\b\\nc\\\"");
}

/// A strict reader of the text format (0.0.4): the first thing a scraper would refuse. Each
/// family has one HELP and one TYPE, both before its samples and together; a sample's name is
/// the family's; a counter's name ends in `_total`; label names and values are well formed; a
/// series appears once; a value is a number. Returns the samples as (name, labels, value).
type Sample = (String, Vec<(String, String)>, f64);

fn parse_strict(text: &str) -> Vec<Sample> {
    assert!(text.ends_with('\n'), "ends with a line feed");
    let mut helped = std::collections::BTreeSet::new();
    let mut kinds = std::collections::BTreeMap::new();
    let mut current: Option<String> = None;
    let mut seen = std::collections::BTreeSet::new();
    let mut out = Vec::new();
    let name_ok = |n: &str| {
        !n.is_empty()
            && !n.as_bytes()[0].is_ascii_digit()
            && n.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')
    };
    for line in text.lines() {
        assert!(!line.is_empty(), "no blank lines");
        if let Some(rest) = line.strip_prefix("# HELP ") {
            let (name, help) = rest.split_once(' ').expect(line);
            assert!(name_ok(name) && !help.is_empty(), "{line}");
            assert!(helped.insert(name.to_string()), "one HELP: {name}");
            current = Some(name.to_string());
            continue;
        }
        if let Some(rest) = line.strip_prefix("# TYPE ") {
            let (name, kind) = rest.split_once(' ').expect(line);
            assert_eq!(current.as_deref(), Some(name), "TYPE follows its HELP");
            assert!(["gauge", "counter"].contains(&kind), "{line}");
            if kind == "counter" {
                assert!(name.ends_with("_total"), "a counter ends in _total: {name}");
            } else {
                assert!(
                    !name.ends_with("_total"),
                    "only a counter ends in _total: {name}"
                );
            }
            assert!(kinds.insert(name.to_string(), kind.to_string()).is_none());
            continue;
        }
        assert!(!line.starts_with('#'), "{line}");
        let (series, value) = line.rsplit_once(' ').expect(line);
        let value: f64 = value.parse().expect(line);
        assert!(value.is_finite(), "{line}");
        let (name, labels) = match series.split_once('{') {
            None => (series, Vec::new()),
            Some((n, rest)) => {
                let inner = rest.strip_suffix('}').expect(line);
                let mut labels = Vec::new();
                let mut chars = inner.chars().peekable();
                while chars.peek().is_some() {
                    let mut k = String::new();
                    while let Some(&c) = chars.peek() {
                        if c == '=' {
                            break;
                        }
                        k.push(c);
                        chars.next();
                    }
                    assert!(name_ok(&k) && !k.contains(':'), "{line}");
                    assert_eq!(chars.next(), Some('='), "{line}");
                    assert_eq!(chars.next(), Some('"'), "{line}");
                    let mut v = String::new();
                    loop {
                        match chars.next().expect(line) {
                            '"' => break,
                            '\\' => match chars.next().expect(line) {
                                '\\' => v.push('\\'),
                                '"' => v.push('"'),
                                'n' => v.push('\n'),
                                c => panic!("bad escape {c}: {line}"),
                            },
                            c => v.push(c),
                        }
                    }
                    labels.push((k, v));
                    match chars.next() {
                        None => break,
                        Some(',') => {}
                        c => panic!("{c:?}: {line}"),
                    }
                }
                (n, labels)
            }
        };
        assert!(name_ok(name), "{line}");
        assert_eq!(
            current.as_deref(),
            Some(name),
            "samples follow their family: {line}"
        );
        assert!(kinds.contains_key(name), "TYPE before samples: {line}");
        assert!(
            seen.insert(series.to_string()),
            "one sample per series: {line}"
        );
        out.push((name.to_string(), labels, value));
    }
    assert_eq!(helped.len(), kinds.len());
    out
}

fn value(samples: &[Sample], name: &str, labels: &[(&str, &str)]) -> Option<f64> {
    samples
        .iter()
        .find(|(n, l, _)| {
            n == name
                && l.len() == labels.len()
                && labels
                    .iter()
                    .all(|(k, v)| l.iter().any(|(lk, lv)| lk == k && lv == v))
        })
        .map(|s| s.2)
}

#[test]
fn the_whole_text_passes_a_strict_parser_with_and_without_names() {
    let d = Dir::new("strict");
    let c = core(&d);
    for names in [false, true] {
        let samples = parse_strict(&render(&c, Options { names }));
        assert!(value(&samples, "anyway_route_healthy", &[]).is_some());
    }
    // An empty patch too, and a snapshot filled with the awkward values.
    parse_strict(&format(&Snapshot::default()));
    let snap = Snapshot {
        subscriptions: vec![SubscriptionSnapshot {
            id: 7,
            name: Some("a\\b\"c\nd".into()),
            fine: Some(Fine::Receiving),
            ..Default::default()
        }],
        leader: Some("x\"y".into()),
        ..Default::default()
    };
    let samples = parse_strict(&format(&snap));
    let info = samples
        .iter()
        .find(|s| s.0 == "anyway_route_subscription_info")
        .unwrap();
    assert_eq!(info.1[1].1, "a\\b\"c\nd", "the escapes read back");
}

#[test]
fn each_receive_has_duplicates_and_silence_and_each_send_its_failures() {
    let snap = Snapshot {
        uptime_seconds: 12.5,
        start_time_seconds: 1_800_000_000,
        patch: PatchState::Recovered,
        patch_mode: crate::store::Mode::Pinned,
        subscriptions: vec![SubscriptionSnapshot {
            id: 2,
            silent: true,
            fine: Some(Fine::Missing),
            counts: Counts {
                duplicates: 9,
                ..Counts::default()
            },
            ..Default::default()
        }],
        sends: vec![SendSnapshot {
            id: 4,
            sending: true,
            sent: 100,
            failed: 3,
            resyncs: 2,
            source_gaps: 5,
            ..Default::default()
        }],
        ..Default::default()
    };
    let s = parse_strict(&format(&snap));
    let sub = [("subscription", "2")];
    assert_eq!(
        value(
            &s,
            "anyway_route_subscription_packets_duplicated_total",
            &sub
        ),
        Some(9.0)
    );
    assert_eq!(
        value(&s, "anyway_route_subscription_silent", &sub),
        Some(1.0)
    );
    let send = [("send", "4")];
    assert_eq!(
        value(&s, "anyway_route_send_packets_sent_total", &send),
        Some(100.0)
    );
    assert_eq!(
        value(&s, "anyway_route_send_packets_failed_total", &send),
        Some(3.0)
    );
    assert_eq!(
        value(&s, "anyway_route_send_packets_late_total", &send),
        Some(5.0)
    );
    assert_eq!(
        value(&s, "anyway_route_send_resyncs_total", &send),
        Some(2.0)
    );
    assert_eq!(value(&s, "anyway_route_uptime_seconds", &[]), Some(12.5));
    assert_eq!(
        value(&s, "anyway_route_start_time_seconds", &[]),
        Some(1_800_000_000.0)
    );
    assert_eq!(
        value(&s, "anyway_route_patch_state", &[("state", "recovered")]),
        Some(1.0)
    );
    assert_eq!(
        value(&s, "anyway_route_patch_state", &[("state", "ok")]),
        Some(0.0)
    );
    assert_eq!(
        value(&s, "anyway_route_patch_state", &[("state", "unreadable")]),
        Some(0.0)
    );
    assert_eq!(
        value(&s, "anyway_route_patch_mode", &[("mode", "pinned")]),
        Some(1.0)
    );
    assert_eq!(
        value(&s, "anyway_route_patch_mode", &[("mode", "normal")]),
        Some(0.0)
    );
}

#[test]
fn the_snapshot_reads_silence_and_the_patch_state_from_the_core() {
    let d = Dir::new("silent");
    let c = core(&d);
    // The fixture runs 6 s with the subscription missing: the silence alert stands for it.
    let snap = snapshot(&c, Options::default());
    assert!(snap.subscriptions[0].silent);
    assert_eq!(snap.patch, PatchState::Ok);
    assert_eq!(snap.patch_mode, crate::store::Mode::Normal);
}

#[test]
fn series_stay_within_the_patch_s_limits() {
    // 32 subscriptions and 16 sends is the most a patch holds; the text stays small and every
    // label value is a number or one of a fixed set.
    let snap = Snapshot {
        subscriptions: (1..=32)
            .map(|id| SubscriptionSnapshot {
                id,
                fine: Some(Fine::Receiving),
                headroom_ms: Some(1.0),
                counts: Counts {
                    received: u64::MAX,
                    lost: u64::MAX,
                    late: u64::MAX,
                    reordered: u64::MAX,
                    duplicates: u64::MAX,
                    resyncs: u64::MAX,
                    dropouts: u64::MAX,
                    dropout_ms: u64::MAX,
                },
                missing_total: u64::MAX,
                ..Default::default()
            })
            .collect(),
        sends: (1..=16)
            .map(|id| SendSnapshot {
                id,
                ..Default::default()
            })
            .collect(),
        ..Default::default()
    };
    let text = format(&snap);
    let s = parse_strict(&text);
    assert!(s.len() < 1_000, "{} series", s.len());
    assert!(text.len() < 64 * 1024, "{} bytes", text.len());
    assert!(
        !text.contains("anyway_route_uptime_seconds"),
        "not set: left out"
    );
}

// ER 1009 5.4 to 5.7 (F65): the PTP messages the clock received, by type, and those refused,
// by why, as counters a user can graph and alert on.
#[test]
fn the_ptp_messages_received_are_counted_by_type_and_refusal() {
    let d = Dir::new("ptp-counts");
    let mut c = core(&d);
    let samples = parse_strict(&render(&c, Options::default()));
    assert!(
        value(
            &samples,
            "anyway_route_ptp_messages_total",
            &[("type", "sync")]
        )
        .is_none(),
        "no clock: no series"
    );
    c.set_ptp_counts(
        0,
        1_700_000_000_000,
        Some(crate::network::PtpCounts {
            received: 100,
            accepted: 90,
            malformed: 1,
            other_domain: 4,
            off_link: 3,
            not_for_us: 2,
            announces: 10,
            syncs: 40,
            follow_ups: 38,
            delay_resps: 2,
            ..crate::network::PtpCounts::default()
        }),
    );
    let samples = parse_strict(&render(&c, Options::default()));
    for (t, n) in [
        ("announce", 10.0),
        ("sync", 40.0),
        ("follow_up", 38.0),
        ("delay_resp", 2.0),
    ] {
        assert_eq!(
            value(&samples, "anyway_route_ptp_messages_total", &[("type", t)]),
            Some(n),
            "{t}"
        );
    }
    assert_eq!(
        value(&samples, "anyway_route_ptp_received_total", &[]),
        Some(100.0)
    );
    for (why, n) in [
        ("malformed", 1.0),
        ("other_domain", 4.0),
        ("off_link", 3.0),
        ("not_for_us", 2.0),
    ] {
        assert_eq!(
            value(&samples, "anyway_route_ptp_refused_total", &[("why", why)]),
            Some(n),
            "{why}"
        );
    }
}

// F65: the follower's Delay_Reqs and their missing answers (ER 1009 5.6), the Syncs and
// Announces from the leader followed with the intervals it states, and the measured Sync rate
// against the stated one (5.4, 5.5), the management messages (5.8, 5.9), and a held step (F66).
#[test]
fn the_ptp_counters_a_user_compares_are_in_the_metrics() {
    let d = Dir::new("ptp-more");
    let mut c = core(&d);
    let at = |s: u64| crate::network::PtpCounts {
        delay_reqs_sent: 50,
        delay_resps_missing: 3,
        leader_syncs: s * 16,
        leader_announces: 40,
        leader_sync_log_interval: Some(-3),
        leader_announce_log_interval: Some(0),
        management_received: 9,
        management_answered: 4,
        management_not_supported: 2,
        management_ignored: 1,
        management_rate_limited: 2,
        ..crate::network::PtpCounts::default()
    };
    for s in 0..=20 {
        c.set_ptp_counts(s * 1000, 1_700_000_000_000 + s * 1000, Some(at(s)));
    }
    c.set_steps_held(1_700_000_020_000, &[(110, -200_000_000)]);
    let samples = parse_strict(&render(&c, Options::default()));
    let v = |n: &str, l: &[(&str, &str)]| value(&samples, n, l);
    assert_eq!(v("anyway_route_ptp_delay_reqs_sent_total", &[]), Some(50.0));
    assert_eq!(
        v("anyway_route_ptp_delay_resps_missing_total", &[]),
        Some(3.0)
    );
    // Under the name and, for one release, under the one it had before.
    for was in ["leader", "master"] {
        let messages = format!("anyway_route_ptp_{was}_messages_total");
        let interval = format!("anyway_route_ptp_{was}_interval_seconds");
        assert_eq!(v(&messages, &[("type", "sync")]), Some(320.0));
        assert_eq!(v(&messages, &[("type", "announce")]), Some(40.0));
        assert_eq!(v(&interval, &[("type", "sync")]), Some(0.125));
        assert_eq!(v(&interval, &[("type", "announce")]), Some(1.0));
        let ratio = format!("anyway_route_ptp_{was}_sync_rate_ratio");
        assert_eq!(v(&ratio, &[]), Some(2.0));
    }
    assert_eq!(
        v("anyway_route_ptp_management_received_total", &[]),
        Some(9.0)
    );
    for (outcome, n) in [
        ("answered", 4.0),
        ("not_supported", 2.0),
        ("ignored", 1.0),
        ("rate_limited", 2.0),
    ] {
        assert_eq!(
            v("anyway_route_ptp_management_total", &[("outcome", outcome)]),
            Some(n),
            "{outcome}"
        );
    }
    assert_eq!(
        v("anyway_route_ptp_step_held_seconds", &[("domain", "110")]),
        Some(-0.2)
    );
    c.set_steps_held(1_700_000_020_500, &[]);
    // Not following: no intervals, no ratio, nothing held.
    c.set_ptp_counts(
        21_000,
        1_700_000_021_000,
        Some(crate::network::PtpCounts::default()),
    );
    let samples = parse_strict(&render(&c, Options::default()));
    for n in [
        "anyway_route_ptp_leader_interval_seconds",
        "anyway_route_ptp_leader_sync_rate_ratio",
        "anyway_route_ptp_master_interval_seconds",
        "anyway_route_ptp_master_sync_rate_ratio",
        "anyway_route_ptp_step_held_seconds",
    ] {
        assert!(samples.iter().all(|(name, _, _)| name != n), "{n}");
    }
}

// An interval out of -7..=4 (127: none stated; else suspect) is not a rate: no interval series.
#[test]
fn a_stated_interval_out_of_range_has_no_interval_series() {
    let d = Dir::new("ptp-interval-range");
    let mut c = core(&d);
    for (log, shown) in [(0i8, true), (-3, true), (127, false), (-128, false)] {
        c.set_ptp_counts(
            0,
            1_700_000_000_000,
            Some(crate::network::PtpCounts {
                leader_sync_log_interval: Some(log),
                ..crate::network::PtpCounts::default()
            }),
        );
        let samples = parse_strict(&render(&c, Options::default()));
        assert_eq!(
            value(
                &samples,
                "anyway_route_ptp_master_interval_seconds",
                &[("type", "sync")]
            )
            .is_some(),
            shown,
            "{log}"
        );
    }
}

#[test]
fn a_sound_devices_interruptions_are_counted() {
    let snap = Snapshot {
        card: CardCounts {
            input_stops: 3,
            input_stopped_ms: 2_850,
            output_errors: 7,
        },
        ..Snapshot::default()
    };
    let text = format(&snap);
    check_format(&text);
    for line in [
        "anyway_route_input_device_stops_total 3",
        "anyway_route_input_device_stopped_seconds_total 2.85",
        "anyway_route_output_device_errors_total 7",
    ] {
        assert!(text.lines().any(|l| l == line), "{line}: {text}");
    }
}

// The alert kind is under its name and, for one release, under the one it had before.
#[test]
fn a_contested_leader_is_counted_under_both_kinds() {
    let d = Dir::new("contested-kinds");
    let mut c = core(&d);
    c.clock_event(
        1_700_000_000_000,
        ClockEvent::Contested {
            leader: "00-1D-C1-FF-FE-12-34-56/1".into(),
        },
    );
    let samples = parse_strict(&render(&c, Options::default()));
    for kind in ["leader_contested", "master_contested"] {
        let now = [("kind", kind), ("level", "fail")];
        assert_eq!(value(&samples, "anyway_route_alerts", &now), Some(1.0));
        let raised = [("kind", kind)];
        let n = value(&samples, "anyway_route_alerts_raised_total", &raised);
        assert_eq!(n, Some(1.0), "{kind}");
    }
}

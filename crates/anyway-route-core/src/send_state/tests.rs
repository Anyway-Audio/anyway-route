// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

//! Simulation tests: one or more per numbered rule of the send machine. Every call made through
//! `Sim` also checks rule S9 (one Changed and one Say per changed send, nothing else; one Device
//! and one engine line per change of the device states, none otherwise).

use std::collections::BTreeMap;
use std::net::Ipv4Addr;

use super::*;
use crate::dante::document::Line;
use crate::patch::{Format, SendStream, SEND_PORT};

const DOMAIN: u8 = 0;

/// Send `id` named `name`, of inputs 1 and 2, to 239.69.0.`id`, enabled, in the stored format.
fn send(id: u32, name: &str) -> SendStream {
    SendStream {
        id,
        uid: format!("{id:032x}"),
        session_id: 1_000 + u64::from(id),
        name: name.to_string(),
        enabled: true,
        group: Ipv4Addr::new(239, 69, 0, id as u8),
        port: SEND_PORT,
        sources: vec![1, 2],
        format: Format::default(),
    }
}

fn wifi_allowed() -> SendRules {
    SendRules {
        allow_wifi: true,
        ..SendRules::default()
    }
}

/// `sent` packets have left, none failed.
fn sent(sent: u64) -> SendReport {
    SendReport {
        open: true,
        sent,
        failed: 0,
        resyncs: 0,
        source_gaps: 0,
        late: 0,
        sdp: Some("v=0 (an invented description)".to_string()),
        died: None,
        generation: 0,
    }
}

/// Another origin's announcement, from host `n` of the documentation range, at this address.
fn other(n: u8, group: Ipv4Addr, port: u16) -> Announced {
    Announced {
        key: format!("sap 192.0.2.{n} 77"),
        session_id: 77,
        group,
        port,
    }
}

struct Sim {
    m: SendMachine,
    now: u64,
    /// What `SendMachine::new` returned.
    start: Vec<SendAction>,
    /// The generation of each send's last Open, which `report` puts in its reports.
    gens: BTreeMap<u32, u64>,
}

fn note_gens(gens: &mut BTreeMap<u32, u64>, acts: &[SendAction]) {
    for spec in opens(acts) {
        gens.insert(spec.id, spec.generation);
    }
}

fn sim(sends: &[SendStream]) -> Sim {
    sim_with(sends, SendRules::default())
}

fn sim_with(sends: &[SendStream], rules: SendRules) -> Sim {
    let (m, start) = SendMachine::new(sends, rules, 0);
    let ids: Vec<u32> = (1..=8).collect();
    let after: Vec<Option<SendState>> = ids.iter().map(|&id| m.state(id).cloned()).collect();
    let before: Vec<Option<SendState>> = vec![None; ids.len()];
    check_rule_s9(&ids, &before, &after, &[], m.device_states(), &start);
    let mut gens = BTreeMap::new();
    note_gens(&mut gens, &start);
    Sim {
        m,
        now: 0,
        start,
        gens,
    }
}

/// Rule S9: a send whose fine state or flags changed gets exactly one Changed (carrying the new
/// state) and one Say; one that did not gets no Changed and at most one Say. The device states
/// get one Device (with the new set) and one engine line when they change, and none otherwise.
fn check_rule_s9(
    ids: &[u32],
    before: &[Option<SendState>],
    after: &[Option<SendState>],
    dev_before: &[DeviceState],
    dev_after: &[DeviceState],
    acts: &[SendAction],
) {
    for (i, &id) in ids.iter().enumerate() {
        let changed: Vec<&SendState> = acts
            .iter()
            .filter_map(|a| match a {
                SendAction::Changed { id: c, state } if *c == id => Some(state),
                _ => None,
            })
            .collect();
        let says = acts
            .iter()
            .filter(|a| matches!(a, SendAction::Say { id: c, .. } if *c == id))
            .count();
        let moved = match (&before[i], &after[i]) {
            (Some(b), Some(a)) => b.fine != a.fine || b.flags != a.flags,
            (None, Some(_)) => true,
            _ => false,
        };
        assert!(says <= 1, "send {id}: {says} Says in one call: {acts:?}");
        if moved {
            assert_eq!(changed.len(), 1, "send {id} changed: {acts:?}");
            assert_eq!(says, 1, "send {id} changed without one Say: {acts:?}");
            assert_eq!(Some(changed[0]), after[i].as_ref());
        } else {
            assert!(
                changed.is_empty(),
                "send {id}: Changed without a change: {acts:?}"
            );
        }
    }
    let devices: Vec<&Vec<DeviceState>> = acts
        .iter()
        .filter_map(|a| match a {
            SendAction::Device { states } => Some(states),
            _ => None,
        })
        .collect();
    let engine_says = acts
        .iter()
        .filter(|a| matches!(a, SendAction::Say { id: 0, .. }))
        .count();
    if dev_before != dev_after {
        assert_eq!(devices, vec![&dev_after.to_vec()], "device: {acts:?}");
        assert_eq!(engine_says, 1, "device change without one line: {acts:?}");
    } else {
        assert!(devices.is_empty(), "Device without a change: {acts:?}");
        assert_eq!(engine_says, 0, "an engine line without a change: {acts:?}");
    }
}

impl Sim {
    fn call(
        &mut self,
        f: impl FnOnce(&mut SendMachine, u64) -> Vec<SendAction>,
    ) -> Vec<SendAction> {
        let ids: Vec<u32> = (1..=8).collect();
        let before: Vec<Option<SendState>> =
            ids.iter().map(|&id| self.m.state(id).cloned()).collect();
        let dev_before = self.m.device_states().to_vec();
        let acts = f(&mut self.m, self.now);
        let after: Vec<Option<SendState>> =
            ids.iter().map(|&id| self.m.state(id).cloned()).collect();
        check_rule_s9(
            &ids,
            &before,
            &after,
            &dev_before,
            self.m.device_states(),
            &acts,
        );
        note_gens(&mut self.gens, &acts);
        acts
    }
    /// Moves the clock to `ms` as a healthy engine would: a pass at least every 100 ms, each
    /// reading the runner (every open send's count as last reported, so flat unless the test
    /// reported a rise) and then ticking.
    fn at(&mut self, ms: u64) -> Vec<SendAction> {
        // The engine reads the runner more than once in a pass: at the start of this move too.
        let mut all = self.pass();
        while self.now < ms {
            self.now = (self.now + 100).min(ms);
            all.extend(self.pass());
        }
        all
    }
    /// One pass at the present time: the open sends' reports, then the tick.
    fn pass(&mut self) -> Vec<SendAction> {
        let flat: Vec<(u32, SendReport)> = self
            .m
            .sends
            .iter()
            .filter_map(|(id, send)| {
                send.open.as_ref().map(|o| {
                    let report = SendReport {
                        sent: o.sent,
                        failed: o.failed,
                        generation: o.spec.generation,
                        ..sent(o.sent)
                    };
                    (*id, report)
                })
            })
            .collect();
        let mut acts = Vec::new();
        for (id, report) in flat {
            acts.extend(self.report_as(id, report));
        }
        acts.extend(self.call(|m, now| m.tick(now)));
        acts
    }
    fn upsert(&mut self, s: &SendStream) -> Vec<SendAction> {
        self.call(|m, now| m.upsert(now, s))
    }
    fn remove(&mut self, id: u32) -> Vec<SendAction> {
        self.call(|m, now| m.remove(now, id))
    }
    fn link(&mut self, kind: LinkKind) -> Vec<SendAction> {
        self.call(|m, now| m.link(now, kind))
    }
    fn clock(&mut self, ptp: PtpState) -> Vec<SendAction> {
        self.call(|m, now| m.clock(now, ptp))
    }
    fn clock_changed(&mut self, how: ClockChange) -> Vec<SendAction> {
        self.call(|m, now| m.clock_changed(now, how))
    }
    fn source(&mut self, channels: Option<usize>) -> Vec<SendAction> {
        self.call(|m, now| m.source(now, channels))
    }
    /// A report from the send's current open.
    fn report(&mut self, id: u32, r: SendReport) -> Vec<SendAction> {
        let generation = self.gens.get(&id).copied().unwrap_or(0);
        self.report_as(id, SendReport { generation, ..r })
    }
    /// A report as it is, whatever open it is from.
    fn report_as(&mut self, id: u32, r: SendReport) -> Vec<SendAction> {
        self.call(|m, now| m.report(now, id, r))
    }
    fn announced(&mut self, a: Announced) -> Vec<SendAction> {
        self.call(|m, now| m.announced(now, a))
    }
    fn withdrawn(&mut self, key: &str) -> Vec<SendAction> {
        self.call(|m, now| m.withdrawn(now, key))
    }
    fn fine(&self, id: u32) -> SendFine {
        self.m.state(id).unwrap().fine
    }
    fn flags(&self, id: u32) -> SendFlags {
        self.m.state(id).unwrap().flags
    }
    /// A wired network, a PTP master followed, and an input device of `channels` inputs.
    fn ready(&mut self, channels: usize) -> Vec<SendAction> {
        let mut acts = self.link(LinkKind::Wired);
        acts.extend(self.clock(PtpState::Following));
        acts.extend(self.source(Some(channels)));
        acts
    }
    /// Ready, opened and sending.
    fn sending(&mut self, id: u32) {
        self.ready(2);
        self.report(id, sent(10));
        assert_eq!(self.fine(id), SendFine::Sending);
    }
}

fn opens(acts: &[SendAction]) -> Vec<&SendSpec> {
    acts.iter()
        .filter_map(|a| match a {
            SendAction::Open { spec } => Some(spec),
            _ => None,
        })
        .collect()
}

fn closes(acts: &[SendAction]) -> Vec<(u32, Close)> {
    acts.iter()
        .filter_map(|a| match a {
            SendAction::Close { id, how } => Some((*id, *how)),
            _ => None,
        })
        .collect()
}

fn resyncs(acts: &[SendAction]) -> Vec<u32> {
    acts.iter()
        .filter_map(|a| match a {
            SendAction::Resync { id } => Some(*id),
            _ => None,
        })
        .collect()
}

fn said(acts: &[SendAction], id: u32) -> Option<&str> {
    acts.iter().find_map(|a| match a {
        SendAction::Say { id: s, line } if *s == id => Some(line.as_str()),
        _ => None,
    })
}

/// Nothing at all came of a call: no action, no line.
fn quiet(acts: &[SendAction]) {
    assert!(acts.is_empty(), "expected nothing: {acts:?}");
}

// Rule S1

#[test]
fn a_new_send_starts_with_no_network_until_a_link_is_told() {
    let mut sim = sim(&[send(1, "Desk")]);
    assert_eq!(sim.fine(1), SendFine::NoNetwork);
    assert!(said(&sim.start, 1).unwrap().contains("no network"));
    assert!(opens(&sim.start).is_empty());
    // Said once, not once per tick.
    quiet(&sim.at(1_000));
    quiet(&sim.at(60_000));
}

#[test]
fn a_disabled_send_is_disabled_whatever_else_holds() {
    let mut s = send(1, "Desk");
    s.enabled = false;
    let mut sim = sim(&[s]);
    assert_eq!(sim.fine(1), SendFine::Disabled);
    let acts = sim.ready(2);
    assert!(opens(&acts).is_empty());
    assert_eq!(sim.fine(1), SendFine::Disabled);
    quiet(&sim.at(10_000));
}

#[test]
fn the_first_condition_that_holds_decides_the_state() {
    let mut sim = sim(&[send(1, "Desk")]);
    // Wired, no clock, no source: no source comes before no clock.
    sim.link(LinkKind::Wired);
    assert_eq!(sim.fine(1), SendFine::NoSource);
    sim.source(Some(2));
    assert_eq!(sim.fine(1), SendFine::NoClock);
    // A conflict comes before a missing source.
    sim.announced(other(9, Ipv4Addr::new(239, 69, 0, 1), SEND_PORT));
    sim.source(None);
    assert_eq!(sim.fine(1), SendFine::Conflict);
    // Wi-Fi comes before a conflict; no network before Wi-Fi.
    sim.link(LinkKind::Wireless);
    assert_eq!(sim.fine(1), SendFine::NeedsWired);
    sim.link(LinkKind::Absent);
    assert_eq!(sim.fine(1), SendFine::NoNetwork);
}

// Rule S2

#[test]
fn on_wifi_it_needs_a_wired_network_and_opens_when_wired_returns() {
    let mut sim = sim(&[send(1, "Desk")]);
    sim.clock(PtpState::Following);
    sim.source(Some(2));
    let acts = sim.link(LinkKind::Wireless);
    assert_eq!(sim.fine(1), SendFine::NeedsWired);
    assert!(said(&acts, 1).unwrap().contains("needs a wired network"));
    assert!(opens(&acts).is_empty());
    quiet(&sim.at(5_000));
    // The same link told again changes nothing and says nothing.
    quiet(&sim.link(LinkKind::Wireless));
    // It recovers by itself.
    let acts = sim.link(LinkKind::Wired);
    assert_eq!(sim.fine(1), SendFine::Opening);
    let spec = opens(&acts)[0];
    assert_eq!(spec.clock, SendClock::Ptp { domain: DOMAIN });
    assert_eq!(sim.flags(1), SendFlags::default());
}

#[test]
fn an_unknown_link_kind_is_treated_as_not_wired() {
    let mut sim = sim(&[send(1, "Desk")]);
    sim.clock(PtpState::Following);
    sim.source(Some(2));
    let acts = sim.link(LinkKind::Unknown);
    assert_eq!(sim.fine(1), SendFine::NeedsWired);
    let line = said(&acts, 1).unwrap();
    assert!(line.contains("needs a wired network") && line.contains("not known"));
    assert_eq!(sim.m.device_states(), &[DeviceState::NeedsWiredNetwork]);
    assert!(opens(&acts).is_empty());
    quiet(&sim.at(5_000));
}

#[test]
fn allowed_on_wifi_it_opens_on_its_own_clock_marked_high_latency() {
    let mut sim = sim_with(&[send(1, "Desk")], wifi_allowed());
    sim.source(Some(2));
    // No PTP lock is needed on its own clock.
    let acts = sim.link(LinkKind::Wireless);
    assert_eq!(sim.fine(1), SendFine::Opening);
    assert_eq!(opens(&acts)[0].clock, SendClock::Own);
    let f = sim.flags(1);
    assert!(f.high_latency && f.own_clock);
    assert!(said(&acts, 1).unwrap().contains("high latency"));
    assert!(sim.m.device_states().is_empty());
    sim.report(1, sent(5));
    assert_eq!(sim.fine(1), SendFine::Sending);
    // An unknown kind is not wired either: still its own clock, still high latency.
    quiet(&sim.link(LinkKind::Unknown));
}

#[test]
fn allowed_on_wifi_a_wired_link_returning_reopens_on_ptp() {
    let mut sim = sim_with(&[send(1, "Desk")], wifi_allowed());
    sim.source(Some(2));
    sim.clock(PtpState::Following);
    sim.link(LinkKind::Wireless);
    sim.report(1, sent(5));
    let acts = sim.link(LinkKind::Wired);
    // Same session and group: the description stays announced across the reopen.
    assert_eq!(closes(&acts), vec![(1, Close::LeaveAnnounced)]);
    assert_eq!(opens(&acts)[0].clock, SendClock::Ptp { domain: DOMAIN });
    assert_eq!(sim.fine(1), SendFine::Opening);
    assert_eq!(sim.flags(1), SendFlags::default());
}

// Rule S3

#[test]
fn without_a_lock_it_waits_then_opens() {
    let mut sim = sim(&[send(1, "Desk")]);
    sim.link(LinkKind::Wired);
    let acts = sim.source(Some(2));
    assert_eq!(sim.fine(1), SendFine::NoClock);
    assert!(opens(&acts).is_empty());
    quiet(&sim.at(30_000));
    quiet(&sim.clock(PtpState::Unlocked));
    let acts = sim.clock(PtpState::Following);
    assert_eq!(sim.fine(1), SendFine::Opening);
    assert_eq!(opens(&acts).len(), 1);
}

#[test]
fn a_sending_send_that_loses_its_lock_withdraws_and_waits() {
    let mut sim = sim(&[send(1, "Desk")]);
    sim.sending(1);
    let acts = sim.clock(PtpState::Unlocked);
    assert_eq!(closes(&acts), vec![(1, Close::Withdraw)]);
    assert_eq!(sim.fine(1), SendFine::NoClock);
    assert_eq!(sim.m.state(1).unwrap().sdp, None);
    let acts = sim.clock(PtpState::Following);
    assert_eq!(opens(&acts).len(), 1);
}

#[test]
fn on_its_own_clock_by_rule_it_needs_no_lock() {
    let rules = SendRules {
        allow_wifi: false,
        clock: SendClock::Own,
    };
    let mut sim = sim_with(&[send(1, "Desk")], rules);
    sim.link(LinkKind::Wired);
    let acts = sim.source(Some(2));
    assert_eq!(sim.fine(1), SendFine::Opening);
    assert_eq!(opens(&acts)[0].clock, SendClock::Own);
    let f = sim.flags(1);
    assert!(f.own_clock && !f.high_latency);
    // PTP news means nothing to it.
    quiet(&sim.clock(PtpState::Serving));
    quiet(&sim.clock_changed(ClockChange::Stepped));
}

#[test]
fn serving_as_the_ptp_master_it_sends_and_says_so_once() {
    let mut sim = sim(&[send(1, "Desk")]);
    sim.link(LinkKind::Wired);
    sim.source(Some(2));
    // No master on the wire: the engine serves, and the send opens on that clock.
    let acts = sim.clock(PtpState::Serving);
    assert_eq!(sim.fine(1), SendFine::Opening);
    assert_eq!(opens(&acts)[0].clock, SendClock::Ptp { domain: DOMAIN });
    assert!(sim.flags(1).serving_clock);
    assert!(said(&acts, 1).unwrap().contains("serves as the PTP master"));
    sim.report(1, sent(5));
    assert_eq!(sim.fine(1), SendFine::Sending);
    assert!(sim.flags(1).serving_clock);
    quiet(&sim.clock(PtpState::Serving));
    sim.now = 900;
    quiet(&sim.report(1, sent(50)));
    quiet(&sim.at(1_500));
}

#[test]
fn a_master_taking_over_by_slewing_keeps_the_send_running() {
    let mut sim = sim(&[send(1, "Desk")]);
    sim.link(LinkKind::Wired);
    sim.source(Some(2));
    sim.clock(PtpState::Serving);
    sim.report(1, sent(5));
    let acts = sim.clock(PtpState::Following);
    assert!(opens(&acts).is_empty() && closes(&acts).is_empty());
    assert!(!sim.flags(1).serving_clock);
    assert!(said(&acts, 1)
        .unwrap()
        .contains("follows the network's PTP master"));
    let acts = sim.clock_changed(ClockChange::Slewed);
    assert!(opens(&acts).is_empty() && closes(&acts).is_empty() && resyncs(&acts).is_empty());
    assert!(said(&acts, 1).unwrap().contains("carries on"));
    assert_eq!(sim.fine(1), SendFine::Sending);
    quiet(&sim.at(500));
}

#[test]
fn a_master_taking_over_by_stepping_resynchronises_the_send() {
    let mut sim = sim(&[send(1, "Desk"), send(2, "Booth")]);
    sim.link(LinkKind::Wired);
    sim.source(Some(2));
    sim.clock(PtpState::Serving);
    sim.report(1, sent(5));
    // Send 2 is disabled: not open, nothing to tell it.
    let mut off = send(2, "Booth");
    off.enabled = false;
    sim.upsert(&off);
    sim.clock(PtpState::Following);
    sim.now = 900;
    let acts = sim.clock_changed(ClockChange::Stepped);
    assert_eq!(resyncs(&acts), vec![1]);
    assert!(opens(&acts).is_empty() && closes(&acts).is_empty());
    assert!(said(&acts, 1).unwrap().contains("resynchronising"));
    assert!(said(&acts, 2).is_none());
    // A resync restarts the wait for packets: no stall counted across it.
    quiet(&sim.at(1_500));
    assert_eq!(sim.fine(1), SendFine::Sending);
}

// Rule S4

#[test]
fn another_origin_at_the_group_and_port_is_a_conflict_said_once() {
    let mut sim = sim(&[send(1, "Desk")]);
    sim.sending(1);
    let group = Ipv4Addr::new(239, 69, 0, 1);
    // Another port of the group is no conflict.
    quiet(&sim.announced(other(9, group, 5006)));
    let acts = sim.announced(other(8, group, SEND_PORT));
    assert_eq!(sim.fine(1), SendFine::Conflict);
    assert_eq!(closes(&acts), vec![(1, Close::Withdraw)]);
    assert!(said(&acts, 1).unwrap().contains("conflict"));
    // Said once: not again for the same announcement, a second one, or time passing.
    quiet(&sim.announced(other(8, group, SEND_PORT)));
    quiet(&sim.announced(other(7, group, SEND_PORT)));
    quiet(&sim.at(60_000));
    quiet(&sim.link(LinkKind::Wired));
}

#[test]
fn its_own_announcement_is_not_a_conflict() {
    let mut sim = sim(&[send(1, "Desk")]);
    sim.sending(1);
    // Its own session, seen by the browser, even from an address the machine once had.
    let own = Announced {
        key: "sap 192.0.2.50 1001".to_string(),
        session_id: 1_001,
        group: Ipv4Addr::new(239, 69, 0, 1),
        port: SEND_PORT,
    };
    quiet(&sim.announced(own));
    assert_eq!(sim.fine(1), SendFine::Sending);
}

/// One announcement of several streams: each its own entry under the one key.
fn streams(n: u8, groups: &[Ipv4Addr]) -> Vec<Announced> {
    groups
        .iter()
        .map(|&group| other(n, group, SEND_PORT))
        .collect()
}

#[test]
fn a_conflict_is_seen_on_any_stream_of_an_announcement() {
    let mut sim = sim(&[send(1, "Desk")]);
    sim.sending(1);
    let first = Ipv4Addr::new(239, 69, 9, 9);
    let ours = Ipv4Addr::new(239, 69, 0, 1);
    let acts =
        sim.call(|m, now| m.announced_streams(now, "sap 192.0.2.8 77", streams(8, &[first, ours])));
    assert_eq!(sim.fine(1), SendFine::Conflict);
    assert_eq!(closes(&acts), vec![(1, Close::Withdraw)]);
    assert_eq!(
        sim.m.announced_groups(),
        [first, ours].into_iter().collect()
    );
    // The same streams again: nothing.
    quiet(
        &sim.call(|m, now| {
            m.announced_streams(now, "sap 192.0.2.8 77", streams(8, &[first, ours]))
        }),
    );
    // A new version with the second stream gone: every stream of the key is replaced.
    let acts =
        sim.call(|m, now| m.announced_streams(now, "sap 192.0.2.8 77", streams(8, &[first])));
    assert_eq!(sim.fine(1), SendFine::Opening);
    assert_eq!(opens(&acts).len(), 1);
    assert_eq!(sim.m.announced_groups(), [first].into_iter().collect());
    // Withdrawn: all its streams go.
    sim.withdrawn("sap 192.0.2.8 77");
    assert!(sim.m.announced_groups().is_empty());
}

#[test]
fn a_conflict_ends_when_the_other_announcement_is_withdrawn() {
    let mut sim = sim(&[send(1, "Desk")]);
    sim.sending(1);
    let group = Ipv4Addr::new(239, 69, 0, 1);
    sim.announced(other(8, group, SEND_PORT));
    sim.announced(other(7, group, SEND_PORT));
    // One of two going is not enough.
    quiet(&sim.withdrawn("sap 192.0.2.8 77"));
    assert_eq!(sim.fine(1), SendFine::Conflict);
    // A key never held changes nothing.
    quiet(&sim.withdrawn("sap 192.0.2.99 1"));
    let acts = sim.withdrawn("sap 192.0.2.7 77");
    assert_eq!(sim.fine(1), SendFine::Opening);
    let spec = opens(&acts)[0];
    // The stored address, unchanged: nothing here moves it.
    assert_eq!((spec.group, spec.port), (group, SEND_PORT));
}

#[test]
fn a_conflict_ends_when_a_person_repicks_the_address() {
    let mut sim = sim(&[send(1, "Desk")]);
    sim.sending(1);
    let old = Ipv4Addr::new(239, 69, 0, 1);
    sim.announced(other(8, old, SEND_PORT));
    assert_eq!(sim.fine(1), SendFine::Conflict);
    let mut s = send(1, "Desk");
    s.group = Ipv4Addr::new(239, 69, 3, 9);
    let acts = sim.upsert(&s);
    assert_eq!(sim.fine(1), SendFine::Opening);
    let spec = opens(&acts)[0];
    assert_eq!(spec.group, Ipv4Addr::new(239, 69, 3, 9));
    // The same session: only the address changed.
    assert_eq!(spec.session_id, 1_001);
    assert!(said(&acts, 1).unwrap().contains("239.69.3.9:5004"));
}

#[test]
fn a_new_address_while_sending_withdraws_the_old_one_and_reopens() {
    let mut sim = sim(&[send(1, "Desk")]);
    sim.sending(1);
    let mut s = send(1, "Desk");
    s.port = 5008;
    let acts = sim.upsert(&s);
    assert_eq!(closes(&acts), vec![(1, Close::Withdraw)]);
    assert_eq!(opens(&acts)[0].port, 5008);
    assert_eq!(sim.fine(1), SendFine::Opening);
}

#[test]
fn past_the_bound_only_announcements_at_a_sends_address_are_held() {
    let mut sim = sim(&[send(1, "Desk")]);
    sim.sending(1);
    let far = Ipv4Addr::new(239, 69, 200, 1);
    for n in 0..MAX_ANNOUNCED {
        let a = Announced {
            key: format!("sap 192.0.2.1 {n}"),
            session_id: n as u64 + 5_000,
            group: far,
            port: SEND_PORT,
        };
        quiet(&sim.announced(a));
    }
    // A new key at no send's address is turned away.
    quiet(&sim.announced(other(9, Ipv4Addr::new(239, 69, 0, 9), SEND_PORT)));
    // One at a send's address is held (in the place of another), so the conflict is seen.
    let acts = sim.announced(other(8, Ipv4Addr::new(239, 69, 0, 1), SEND_PORT));
    assert_eq!(sim.fine(1), SendFine::Conflict);
    assert_eq!(closes(&acts), vec![(1, Close::Withdraw)]);
    // The one turned away is not held: that address is free.
    let mut s = send(1, "Desk");
    s.group = Ipv4Addr::new(239, 69, 0, 9);
    sim.upsert(&s);
    assert_eq!(sim.fine(1), SendFine::Opening);
    // The others are still held.
    s.group = far;
    sim.upsert(&s);
    assert_eq!(sim.fine(1), SendFine::Conflict);
}

#[test]
fn a_repick_into_another_conflict_says_the_new_one() {
    let mut sim = sim(&[send(1, "Desk")]);
    sim.sending(1);
    let second = Ipv4Addr::new(239, 69, 4, 4);
    sim.announced(other(8, Ipv4Addr::new(239, 69, 0, 1), SEND_PORT));
    sim.announced(other(7, second, SEND_PORT));
    let mut s = send(1, "Desk");
    s.group = second;
    let acts = sim.upsert(&s);
    assert_eq!(sim.fine(1), SendFine::Conflict);
    let line = said(&acts, 1).unwrap();
    assert!(
        line.contains("conflict") && line.contains("239.69.4.4:5004"),
        "{line}"
    );
    assert!(opens(&acts).is_empty());
}

// Rule S5

#[test]
fn no_input_device_is_said_on_the_send_and_on_the_device() {
    let mut sim = sim(&[send(1, "Desk")]);
    sim.link(LinkKind::Wired);
    sim.clock(PtpState::Following);
    assert_eq!(sim.fine(1), SendFine::NoSource);
    assert_eq!(sim.m.device_states(), &[DeviceState::NoInputDevice]);
    // Raised at start already, when the machine began without a source.
    assert!(sim.start.contains(&SendAction::Device {
        states: vec![DeviceState::NoInputDevice]
    }));
    assert!(said(&sim.start, 0).unwrap().contains("no input device"));
    let acts = sim.source(Some(2));
    assert!(sim.m.device_states().is_empty());
    assert!(said(&acts, 0).is_some());
    assert_eq!(sim.fine(1), SendFine::Opening);
    sim.report(1, sent(3));
    // Losing it while sending withdraws, on the send and on the device.
    let acts = sim.source(None);
    assert_eq!(closes(&acts), vec![(1, Close::Withdraw)]);
    assert_eq!(sim.fine(1), SendFine::NoSource);
    assert!(said(&acts, 1).unwrap().contains("no input device"));
    assert_eq!(sim.m.device_states(), &[DeviceState::NoInputDevice]);
}

/// Never another input in its place: the send waits, and says which channel.
#[test]
fn a_channel_without_an_input_is_not_sent_as_another_input() {
    let mut s = send(1, "Desk");
    s.sources = vec![2, 0];
    let mut sim = sim(&[s]);
    let acts = sim.ready(2);
    assert_eq!(sim.fine(1), SendFine::SourceMissing);
    assert!(opens(&acts).is_empty());
    let says = |a: &SendAction| matches!(a, SendAction::Say { id: 1, line } if line.as_str().contains("channel 2 has no input"));
    assert!(acts.iter().any(says), "{acts:?}");
}

#[test]
fn a_source_beyond_the_device_is_source_missing() {
    let mut s = send(1, "Desk");
    s.sources = vec![1, 4];
    let mut sim = sim(&[s]);
    let acts = sim.ready(2);
    assert_eq!(sim.fine(1), SendFine::SourceMissing);
    assert!(opens(&acts).is_empty());
    // A device, though short, is a device.
    assert!(sim.m.device_states().is_empty());
    let line = acts
        .iter()
        .filter_map(|a| match a {
            SendAction::Say { id: 1, line } => Some(line.as_str()),
            _ => None,
        })
        .next_back()
        .unwrap();
    assert!(line.contains("input 4"), "{line}");
    quiet(&sim.at(10_000));
    let acts = sim.source(Some(4));
    assert_eq!(sim.fine(1), SendFine::Opening);
    assert_eq!(opens(&acts)[0].feed, Feed::Inputs(vec![1, 4]));
}

// Rule S6

#[test]
fn opening_becomes_sending_only_once_packets_leave() {
    let mut sim = sim(&[send(1, "Desk")]);
    sim.ready(2);
    assert_eq!(sim.fine(1), SendFine::Opening);
    // Open, but nothing out yet.
    quiet(&sim.report(1, sent(0)));
    assert_eq!(sim.fine(1), SendFine::Opening);
    sim.now = 200;
    let acts = sim.report(1, sent(4));
    assert_eq!(sim.fine(1), SendFine::Sending);
    assert!(said(&acts, 1).unwrap().contains("sending"));
    let st = sim.m.state(1).unwrap();
    assert_eq!(st.counters, [4, 0, 0, 0]);
    assert!(st.sdp.is_some());
    // More packets change the counters, not the state, and say nothing.
    sim.now = 400;
    quiet(&sim.report(1, sent(400)));
    assert_eq!(sim.m.state(1).unwrap().counters[0], 400);
}

#[test]
fn packets_failing_is_flagged_and_cleared_once() {
    let mut sim = sim(&[send(1, "Desk")]);
    sim.sending(1);
    let failing = |sent_n: u64, failed: u64| SendReport {
        failed,
        ..sent(sent_n)
    };
    sim.now = 100;
    let acts = sim.report(1, failing(20, 3));
    assert!(sim.flags(1).packets_failing);
    assert!(said(&acts, 1).unwrap().contains("failing"));
    assert_eq!(sim.fine(1), SendFine::Sending);
    sim.now = 200;
    quiet(&sim.report(1, failing(30, 9)));
    sim.now = 300;
    let acts = sim.report(1, failing(40, 9));
    assert!(!sim.flags(1).packets_failing);
    assert!(said(&acts, 1).is_some());
    sim.now = 400;
    quiet(&sim.report(1, failing(50, 9)));
}

#[test]
fn a_stalled_or_dead_send_fails_and_reopens_after_retry_ms() {
    // A stall: open, and no packet for STALL_MS.
    let mut sim = sim(&[send(1, "Desk")]);
    sim.ready(2);
    sim.now = 100;
    sim.report(1, sent(5));
    quiet(&sim.at(100 + STALL_MS - 1));
    let acts = sim.at(100 + STALL_MS);
    assert_eq!(sim.fine(1), SendFine::Failed);
    assert_eq!(closes(&acts), vec![(1, Close::LeaveAnnounced)]);
    assert!(said(&acts, 1).unwrap().contains("no packet"));
    let failed_at = 100 + STALL_MS;
    quiet(&sim.at(failed_at + RETRY_MS - 1));
    let acts = sim.at(failed_at + RETRY_MS);
    assert_eq!(opens(&acts).len(), 1);
    // Retries say nothing and keep the state until packets leave.
    assert!(said(&acts, 1).is_none());
    assert_eq!(sim.fine(1), SendFine::Failed);
    let acts = sim.report(1, sent(1));
    assert_eq!(sim.fine(1), SendFine::Sending);
    assert!(said(&acts, 1).unwrap().contains("sending again"));

    // A death: the runner's path died.
    let mut sim = sim_with(&[send(1, "Desk")], SendRules::default());
    sim.ready(2);
    let acts = sim.report(
        1,
        SendReport {
            open: false,
            died: Some("the socket closed".to_string()),
            ..sent(0)
        },
    );
    assert_eq!(sim.fine(1), SendFine::Failed);
    assert_eq!(closes(&acts), vec![(1, Close::LeaveAnnounced)]);
    assert!(said(&acts, 1).unwrap().contains("the socket closed"));
    let acts = sim.at(RETRY_MS);
    assert_eq!(opens(&acts).len(), 1);
}

#[test]
fn a_failing_streak_is_said_once_not_once_per_retry() {
    let mut sim = sim(&[send(1, "Desk")]);
    sim.ready(2);
    let mut t = STALL_MS;
    sim.at(t);
    assert_eq!(sim.fine(1), SendFine::Failed);
    for _ in 0..5 {
        t += RETRY_MS;
        let acts = sim.at(t);
        assert_eq!(opens(&acts).len(), 1);
        assert!(said(&acts, 1).is_none());
        t += STALL_MS;
        let acts = sim.at(t);
        assert_eq!(closes(&acts), vec![(1, Close::LeaveAnnounced)]);
        assert!(said(&acts, 1).is_none());
        // A death in the streak is not said either.
        let acts = sim.report(
            1,
            SendReport {
                died: Some("gone".to_string()),
                ..sent(0)
            },
        );
        assert!(said(&acts, 1).is_none());
    }
    assert_eq!(sim.fine(1), SendFine::Failed);
    // A disable ends the streak; a new failure is said again.
    let mut off = send(1, "Desk");
    off.enabled = false;
    sim.upsert(&off);
    sim.upsert(&send(1, "Desk"));
    assert_eq!(sim.fine(1), SendFine::Opening);
    let acts = sim.at(t + STALL_MS);
    assert!(said(&acts, 1).is_some());
}

#[test]
fn a_report_for_a_closed_or_unknown_send_changes_nothing() {
    let mut sim = sim(&[send(1, "Desk")]);
    quiet(&sim.report(1, sent(5)));
    quiet(&sim.report(7, sent(5)));
    assert_eq!(sim.fine(1), SendFine::NoNetwork);
}

#[test]
fn an_unsupported_format_is_never_opened() {
    let mut s = send(1, "Desk");
    s.format.sample_rate = 96_000;
    let mut sim = sim(&[s.clone()]);
    assert_eq!(sim.fine(1), SendFine::Unsupported);
    assert!(said(&sim.start, 1).unwrap().contains("96000"));
    let acts = sim.ready(2);
    assert!(opens(&acts).is_empty());
    quiet(&sim.at(60_000));
    // A send that is sending and is changed to a format it cannot send is withdrawn.
    let mut sim = sim_with(&[send(1, "Desk")], SendRules::default());
    sim.sending(1);
    s.format = Format {
        encoding: "L16".to_string(),
        ..Format::default()
    };
    let acts = sim.upsert(&s);
    assert_eq!(sim.fine(1), SendFine::Unsupported);
    assert_eq!(closes(&acts), vec![(1, Close::Withdraw)]);
}

// Rule S7

#[test]
fn a_rename_reopens_leaving_announced() {
    let mut sim = sim(&[send(1, "Desk")]);
    sim.sending(1);
    let acts = sim.upsert(&send(1, "Lectern"));
    assert_eq!(closes(&acts), vec![(1, Close::LeaveAnnounced)]);
    let spec = opens(&acts)[0];
    assert_eq!(spec.name, "Lectern");
    assert_eq!(
        (spec.session_id, spec.group, spec.port),
        (1_001, Ipv4Addr::new(239, 69, 0, 1), SEND_PORT)
    );
    assert!(said(&acts, 1).unwrap().contains("Lectern"));
    assert_eq!(sim.fine(1), SendFine::Opening);
    // The same send again changes nothing.
    quiet(&sim.upsert(&send(1, "Lectern")));
}

#[test]
fn a_new_pick_of_sources_reopens_leaving_announced() {
    let mut sim = sim(&[send(1, "Desk")]);
    sim.sending(1);
    let mut s = send(1, "Desk");
    s.sources = vec![2, 1];
    let acts = sim.upsert(&s);
    assert_eq!(closes(&acts), vec![(1, Close::LeaveAnnounced)]);
    assert_eq!(opens(&acts)[0].feed, Feed::Inputs(vec![2, 1]));
    assert_eq!(opens(&acts)[0].session_id, 1_001);
}

#[test]
fn a_rename_while_closed_opens_nothing_but_is_said() {
    let mut sim = sim(&[send(1, "Desk")]);
    let acts = sim.upsert(&send(1, "Lectern"));
    assert!(opens(&acts).is_empty() && closes(&acts).is_empty());
    assert!(said(&acts, 1).unwrap().contains("Lectern"));
    // Opened later, it opens under the new name.
    let acts = sim.ready(2);
    assert_eq!(opens(&acts)[0].name, "Lectern");
}

#[test]
fn disabling_or_losing_the_interface_withdraws() {
    let mut sim = sim(&[send(1, "Desk")]);
    sim.sending(1);
    let mut off = send(1, "Desk");
    off.enabled = false;
    let acts = sim.upsert(&off);
    assert_eq!(closes(&acts), vec![(1, Close::Withdraw)]);
    assert_eq!(sim.fine(1), SendFine::Disabled);
    sim.upsert(&send(1, "Desk"));
    sim.report(1, sent(20));
    assert_eq!(sim.fine(1), SendFine::Sending);
    let acts = sim.link(LinkKind::Absent);
    assert_eq!(closes(&acts), vec![(1, Close::Withdraw)]);
    assert_eq!(sim.fine(1), SendFine::NoNetwork);
    sim.link(LinkKind::Wired);
    sim.report(1, sent(20));
    let acts = sim.link(LinkKind::Wireless);
    assert_eq!(closes(&acts), vec![(1, Close::Withdraw)]);
    assert_eq!(sim.fine(1), SendFine::NeedsWired);
    // A disabled send is not withdrawn twice.
    sim.upsert(&off);
    quiet(&sim.link(LinkKind::Absent));
}

#[test]
fn a_removal_withdraws_and_is_forgotten() {
    let mut sim = sim(&[send(1, "Desk")]);
    sim.sending(1);
    let acts = sim.remove(1);
    assert_eq!(closes(&acts), vec![(1, Close::Withdraw)]);
    assert!(sim.m.state(1).is_none());
    quiet(&sim.remove(1));
    quiet(&sim.at(60_000));
}

#[test]
fn a_send_added_later_opens_when_all_is_ready() {
    let mut sim = sim(&[]);
    sim.ready(2);
    let acts = sim.upsert(&send(3, "Booth"));
    assert_eq!(sim.fine(3), SendFine::Opening);
    let spec = opens(&acts)[0];
    assert_eq!(
        spec,
        &SendSpec {
            id: 3,
            name: "Booth".to_string(),
            uid: format!("{:032x}", 3),
            session_id: 1_003,
            group: Ipv4Addr::new(239, 69, 0, 3),
            port: SEND_PORT,
            feed: Feed::Inputs(vec![1, 2]),
            clock: SendClock::Ptp { domain: DOMAIN },
            generation: 1,
        }
    );
}

// Rule S8

#[test]
fn device_states_are_raised_once_per_change() {
    let mut sim = sim(&[send(1, "Desk"), send(2, "Booth")]);
    // At start: no source, so no input device (no link yet, so not "needs wired").
    assert_eq!(sim.m.device_states(), &[DeviceState::NoInputDevice]);
    let acts = sim.link(LinkKind::Wireless);
    assert_eq!(
        sim.m.device_states(),
        &[DeviceState::NeedsWiredNetwork, DeviceState::NoInputDevice]
    );
    assert!(said(&acts, 0).unwrap().contains("wired"));
    // Nothing new: no Device, no line, whatever is told again.
    quiet(&sim.link(LinkKind::Wireless));
    quiet(&sim.at(10_000));
    // One send disabled leaves the other enabled: the states hold.
    let mut off = send(1, "Desk");
    off.enabled = false;
    let acts = sim.upsert(&off);
    assert!(!acts.iter().any(|a| matches!(a, SendAction::Device { .. })));
    // Both disabled: the device states clear, in one Device.
    let mut off2 = send(2, "Booth");
    off2.enabled = false;
    sim.upsert(&off2);
    assert!(sim.m.device_states().is_empty());
    // A wired link clears "needs wired" even with sends enabled.
    sim.upsert(&send(1, "Desk"));
    assert_eq!(
        sim.m.device_states(),
        &[DeviceState::NeedsWiredNetwork, DeviceState::NoInputDevice]
    );
    sim.link(LinkKind::Wired);
    assert_eq!(sim.m.device_states(), &[DeviceState::NoInputDevice]);
    // Removing the last enabled send clears the rest.
    sim.remove(1);
    assert!(sim.m.device_states().is_empty());
}

#[test]
fn allowed_on_wifi_the_device_does_not_need_a_wired_network() {
    let mut sim = sim_with(&[send(1, "Desk")], wifi_allowed());
    sim.source(Some(2));
    sim.link(LinkKind::Wireless);
    assert!(sim.m.device_states().is_empty());
}

#[test]
fn device_state_codes_are_the_extension_codes() {
    assert_eq!(DeviceState::NeedsWiredNetwork.code(), 1);
    assert_eq!(DeviceState::NoInputDevice.code(), 2);
}

// Rule S6 and S7: a failed send waiting to try again still has its announcement up.

/// Sending at 0, stalled at STALL_MS: Failed, closed leaving announced, retry due at
/// STALL_MS + RETRY_MS.
fn failed_and_waiting() -> Sim {
    let mut sim = sim(&[send(1, "Desk")]);
    sim.sending(1);
    let acts = sim.at(STALL_MS);
    assert_eq!(closes(&acts), vec![(1, Close::LeaveAnnounced)]);
    assert_eq!(sim.fine(1), SendFine::Failed);
    sim.now = STALL_MS + 1_000;
    sim
}

/// After the withdrawal, nothing is left to withdraw, and no retry comes.
fn nothing_left(sim: &mut Sim) {
    let acts = sim.link(LinkKind::Absent);
    assert!(closes(&acts).is_empty(), "{acts:?}");
    let acts = sim.at(STALL_MS + RETRY_MS);
    assert!(opens(&acts).is_empty(), "{acts:?}");
}

#[test]
fn a_failed_send_leaves_its_announcement_up_until_the_retry() {
    let mut sim = failed_and_waiting();
    quiet(&sim.at(STALL_MS + RETRY_MS - 1));
    let acts = sim.at(STALL_MS + RETRY_MS);
    // The retry opens on the same session and address.
    let spec = opens(&acts)[0];
    assert_eq!(
        (spec.session_id, spec.group),
        (1_001, Ipv4Addr::new(239, 69, 0, 1))
    );
}

#[test]
fn a_failed_send_waiting_to_retry_is_withdrawn_when_disabled() {
    let mut sim = failed_and_waiting();
    let mut off = send(1, "Desk");
    off.enabled = false;
    let acts = sim.upsert(&off);
    assert_eq!(closes(&acts), vec![(1, Close::Withdraw)]);
    assert_eq!(sim.fine(1), SendFine::Disabled);
    nothing_left(&mut sim);
}

#[test]
fn a_failed_send_waiting_to_retry_is_withdrawn_when_removed() {
    let mut sim = failed_and_waiting();
    let acts = sim.remove(1);
    assert_eq!(closes(&acts), vec![(1, Close::Withdraw)]);
    quiet(&sim.at(STALL_MS + RETRY_MS));
}

#[test]
fn a_failed_send_waiting_to_retry_is_withdrawn_on_a_conflict() {
    let mut sim = failed_and_waiting();
    let acts = sim.announced(other(8, Ipv4Addr::new(239, 69, 0, 1), SEND_PORT));
    assert_eq!(closes(&acts), vec![(1, Close::Withdraw)]);
    assert_eq!(sim.fine(1), SendFine::Conflict);
    nothing_left(&mut sim);
}

#[test]
fn a_failed_send_waiting_to_retry_is_withdrawn_when_the_network_goes() {
    let mut sim = failed_and_waiting();
    let acts = sim.link(LinkKind::Absent);
    assert_eq!(closes(&acts), vec![(1, Close::Withdraw)]);
    assert_eq!(sim.fine(1), SendFine::NoNetwork);
    nothing_left(&mut sim);
}

#[test]
fn a_failed_send_waiting_to_retry_is_withdrawn_on_wifi() {
    let mut sim = failed_and_waiting();
    let acts = sim.link(LinkKind::Wireless);
    assert_eq!(closes(&acts), vec![(1, Close::Withdraw)]);
    assert_eq!(sim.fine(1), SendFine::NeedsWired);
    nothing_left(&mut sim);
}

#[test]
fn a_failed_send_waiting_to_retry_is_withdrawn_when_its_clock_is_lost() {
    let mut sim = failed_and_waiting();
    let acts = sim.clock(PtpState::Unlocked);
    assert_eq!(closes(&acts), vec![(1, Close::Withdraw)]);
    assert_eq!(sim.fine(1), SendFine::NoClock);
    nothing_left(&mut sim);
}

#[test]
fn a_failed_send_waiting_to_retry_is_withdrawn_when_its_input_device_goes() {
    let mut sim = failed_and_waiting();
    let acts = sim.source(None);
    assert_eq!(closes(&acts), vec![(1, Close::Withdraw)]);
    assert_eq!(sim.fine(1), SendFine::NoSource);
    nothing_left(&mut sim);
}

#[test]
fn a_failed_send_repicked_withdraws_the_old_address_before_the_retry_opens_the_new() {
    let mut sim = failed_and_waiting();
    let mut s = send(1, "Desk");
    s.group = Ipv4Addr::new(239, 69, 3, 9);
    let acts = sim.upsert(&s);
    assert_eq!(closes(&acts), vec![(1, Close::Withdraw)]);
    assert!(opens(&acts).is_empty());
    assert_eq!(sim.fine(1), SendFine::Failed);
    let acts = sim.at(STALL_MS + RETRY_MS);
    assert!(closes(&acts).is_empty());
    assert_eq!(opens(&acts)[0].group, Ipv4Addr::new(239, 69, 3, 9));
    // A rename while waiting keeps the address: nothing is withdrawn.
    let mut sim = failed_and_waiting();
    let acts = sim.upsert(&send(1, "Lectern"));
    assert!(closes(&acts).is_empty() && opens(&acts).is_empty());
}

// Reports belong to one open.

#[test]
fn a_late_report_from_an_earlier_open_is_ignored() {
    let mut sim = sim(&[send(1, "Desk")]);
    sim.sending(1);
    let old = sim.gens[&1];
    let acts = sim.upsert(&send(1, "Lectern"));
    assert_eq!(opens(&acts)[0].generation, old + 1);
    assert_eq!(sim.fine(1), SendFine::Opening);
    quiet(&sim.report_as(
        1,
        SendReport {
            generation: old,
            ..sent(500)
        },
    ));
    assert_eq!(sim.fine(1), SendFine::Opening);
    assert_eq!(sim.m.state(1).unwrap().counters, [0; 4]);
    sim.report(1, sent(1));
    assert_eq!(sim.fine(1), SendFine::Sending);
}

#[test]
fn a_report_with_no_path_open_fails_the_send() {
    let mut sim = sim(&[send(1, "Desk")]);
    sim.sending(1);
    let acts = sim.report(
        1,
        SendReport {
            open: false,
            ..sent(10)
        },
    );
    assert_eq!(sim.fine(1), SendFine::Failed);
    assert_eq!(closes(&acts), vec![(1, Close::LeaveAnnounced)]);
    assert!(said(&acts, 1).unwrap().contains("no open path"));
}

// Rule S3, asserted.

#[test]
fn a_slew_is_said_once_per_take_over() {
    let mut sim = sim(&[send(1, "Desk")]);
    sim.link(LinkKind::Wired);
    sim.source(Some(2));
    sim.clock(PtpState::Serving);
    sim.report(1, sent(5));
    sim.clock(PtpState::Following);
    assert!(said(&sim.clock_changed(ClockChange::Slewed), 1).is_some());
    for _ in 0..10 {
        quiet(&sim.clock_changed(ClockChange::Slewed));
    }
    // The next take-over is said again.
    sim.clock(PtpState::Serving);
    sim.clock(PtpState::Following);
    assert!(said(&sim.clock_changed(ClockChange::Slewed), 1).is_some());
}

#[test]
fn a_step_while_opening_resynchronises_and_restarts_the_wait() {
    let mut sim = sim(&[send(1, "Desk")]);
    sim.ready(2);
    assert_eq!(sim.fine(1), SendFine::Opening);
    sim.now = 800;
    let acts = sim.clock_changed(ClockChange::Stepped);
    assert_eq!(resyncs(&acts), vec![1]);
    assert_eq!(sim.fine(1), SendFine::Opening);
    // The wait for packets runs from the step, not the open.
    quiet(&sim.at(800 + STALL_MS - 1));
    sim.at(800 + STALL_MS);
    assert_eq!(sim.fine(1), SendFine::Failed);
}

#[test]
fn a_sending_send_whose_source_goes_missing_withdraws() {
    let mut s = send(1, "Desk");
    s.sources = vec![1, 3];
    let mut sim = sim(&[s]);
    sim.ready(4);
    sim.report(1, sent(5));
    assert_eq!(sim.fine(1), SendFine::Sending);
    let acts = sim.source(Some(2));
    assert_eq!(closes(&acts), vec![(1, Close::Withdraw)]);
    assert_eq!(sim.fine(1), SendFine::SourceMissing);
    assert!(said(&acts, 1).unwrap().contains("input 3"));
}

#[test]
fn the_serving_flag_holds_across_a_failed_retry() {
    let mut sim = sim(&[send(1, "Desk")]);
    sim.link(LinkKind::Wired);
    sim.source(Some(2));
    sim.clock(PtpState::Serving);
    sim.report(1, sent(5));
    sim.at(STALL_MS);
    assert_eq!(sim.fine(1), SendFine::Failed);
    assert!(sim.flags(1).serving_clock);
    let acts = sim.at(STALL_MS + RETRY_MS);
    assert_eq!(opens(&acts).len(), 1);
    assert!(sim.flags(1).serving_clock);
    sim.report(1, sent(1));
    assert_eq!(sim.fine(1), SendFine::Sending);
    assert!(sim.flags(1).serving_clock);
}

// Time.

#[test]
fn time_going_backwards_neither_stalls_nor_retries_early() {
    let mut sim = sim(&[send(1, "Desk")]);
    sim.now = 10_000;
    sim.ready(2);
    quiet(&sim.at(2_000));
    assert_eq!(sim.fine(1), SendFine::Opening);
    sim.at(10_000 + STALL_MS);
    assert_eq!(sim.fine(1), SendFine::Failed);
    quiet(&sim.at(3_000));
    let acts = sim.at(10_000 + STALL_MS + RETRY_MS);
    assert_eq!(opens(&acts).len(), 1);
}

#[test]
fn a_failure_at_the_end_of_time_does_not_overflow() {
    let mut sim = sim(&[send(1, "Desk")]);
    sim.now = u64::MAX - STALL_MS;
    sim.ready(2);
    let acts = sim.at(u64::MAX);
    assert_eq!(sim.fine(1), SendFine::Failed);
    // The retry falls due at the end of time rather than past it, so it is made at once.
    assert_eq!(closes(&acts), vec![(1, Close::LeaveAnnounced)]);
    assert_eq!(opens(&acts).len(), 1);
}

#[test]
fn an_open_the_engine_holds_back_is_not_a_stall_until_it_stops_saying_so() {
    // S6: the engine holds an open for a clock that is lost for a moment (its lock-loss hold,
    // longer than STALL_MS) and says so at each pass: the send waits Opening, not Failed.
    let mut sim = sim(&[send(1, "Desk")]);
    sim.ready(2);
    assert_eq!(sim.fine(1), SendFine::Opening);
    let mut t = 0;
    while t < 3 * STALL_MS {
        t += 50;
        sim.now = t;
        sim.call(|m, now| {
            m.open_waits(now, 1);
            Vec::new()
        });
        quiet(&sim.at(t));
        assert_eq!(sim.fine(1), SendFine::Opening, "at {t} ms");
    }
    // Not said any more: it stalls STALL_MS after the last time.
    quiet(&sim.at(t + STALL_MS - 1));
    sim.at(t + STALL_MS);
    assert_eq!(sim.fine(1), SendFine::Failed);
    // Naming a send with no open, or none, does nothing.
    sim.m.open_waits(t + STALL_MS, 1);
    sim.m.open_waits(t + STALL_MS, 99);
}

#[test]
fn a_stall_is_judged_only_from_reports_that_show_no_rise() {
    // A pass that took 1.2 s (the engine thread was held), after which the count had risen.
    let mut sim = sim(&[send(1, "Desk")]);
    sim.ready(2);
    sim.now = 100;
    sim.report(1, sent(5));
    sim.now = 1_300;
    quiet(&sim.report(1, sent(1_205)));
    assert_eq!(sim.fine(1), SendFine::Sending);
    quiet(&sim.call(|m, now| m.tick(now)));

    // Time passing with no report read (a pass that could not read one) is never a stall.
    sim.now = 10_000;
    quiet(&sim.call(|m, now| m.tick(now)));
    assert_eq!(sim.fine(1), SendFine::Sending);

    // A long pass, then a flat report: nothing says the count was flat before it, so it takes
    // STALL_MS more of flat reports to fail.
    sim.now = 10_100;
    quiet(&sim.report(1, sent(1_205)));
    assert_eq!(sim.fine(1), SendFine::Sending);
    let mut acts = Vec::new();
    while sim.now < 10_100 + STALL_MS {
        assert_eq!(sim.fine(1), SendFine::Sending, "at {}", sim.now);
        sim.now += 100;
        acts = sim.report(1, sent(1_205));
    }
    assert_eq!(sim.fine(1), SendFine::Failed);
    assert_eq!(closes(&acts), vec![(1, Close::LeaveAnnounced)]);

    // A real stall: flat reports a healthy pass apart, across STALL_MS from the first.
    let mut sim = sim_with(&[send(1, "Desk")], SendRules::default());
    sim.ready(2);
    sim.sending(1);
    let from = sim.now;
    let mut t = from;
    quiet(&sim.report(1, sent(10)));
    while t + 100 < from + STALL_MS {
        t += 100;
        sim.now = t;
        quiet(&sim.report(1, sent(10)));
    }
    sim.now = from + STALL_MS;
    sim.report(1, sent(10));
    assert_eq!(sim.fine(1), SendFine::Failed);
}

/// Sending, its count last risen at the present time, then flat reports `every` ms apart for
/// `reports` of them (the first at once); the time of the report that failed it, if any.
fn flat_reports_until_failed(every: u64, reports: u64) -> Option<u64> {
    let mut sim = sim(&[send(1, "Desk")]);
    sim.sending(1);
    let from = sim.now;
    for n in 0..reports {
        sim.now = from + n * every;
        sim.report(1, sent(10));
        if sim.fine(1) == SendFine::Failed {
            return Some(sim.now - from);
        }
    }
    None
}

#[test]
fn a_stall_is_found_at_any_pass_rate() {
    // 100 ms apart: STALL_MS after the first flat report.
    assert_eq!(flat_reports_until_failed(100, 50), Some(STALL_MS));
    // 600 ms apart: the third report, 1.2 s after the first (never moved on by the others).
    assert_eq!(flat_reports_until_failed(600, 20), Some(1_200));
    // 2 s apart: the second.
    assert_eq!(flat_reports_until_failed(2_000, 5), Some(2_000));
}

#[test]
fn a_count_that_keeps_rising_between_flat_reports_never_stalls() {
    let mut sim = sim(&[send(1, "Desk")]);
    sim.sending(1);
    let from = sim.now;
    // Rise, flat, rise, flat, ... 400 ms apart, for 10 s.
    for n in 0..25u64 {
        sim.now = from + n * 400;
        sim.report(1, sent(10 + n / 2 * 5 + 5 * (n % 2)));
        assert_ne!(sim.fine(1), SendFine::Failed, "at {} ms", n * 400);
    }
    assert_eq!(sim.fine(1), SendFine::Sending);
}

#[test]
fn a_send_nothing_is_heard_of_fails_after_no_report_ms() {
    // Opened, and never a report: failed as a path that died, with its own line.
    let mut sim = sim(&[send(1, "Desk")]);
    sim.ready(2);
    sim.now = NO_REPORT_MS - 1;
    quiet(&sim.call(|m, now| m.tick(now)));
    assert_eq!(sim.fine(1), SendFine::Opening);
    sim.now = NO_REPORT_MS;
    let acts = sim.call(|m, now| m.tick(now));
    assert_eq!(sim.fine(1), SendFine::Failed);
    assert_eq!(closes(&acts), vec![(1, Close::LeaveAnnounced)]);
    assert!(said(&acts, 1)
        .unwrap()
        .contains("no report from the send for 10 s"));

    // An engine pass held for 1.2 s or 5 s between reports is not it, and a report of any kind
    // starts the time again.
    let mut sim = sim_with(&[send(1, "Desk")], SendRules::default());
    sim.sending(1);
    for (n, held) in [1_200u64, 5_000, 9_999].into_iter().enumerate() {
        sim.now += held;
        quiet(&sim.call(|m, now| m.tick(now)));
        assert_eq!(sim.fine(1), SendFine::Sending);
        sim.report(1, sent(20 + n as u64));
    }

    // Not counted while the engine says it holds the open back.
    let mut sim = sim_with(&[send(1, "Desk")], SendRules::default());
    sim.ready(2);
    for _ in 0..5 {
        sim.now += 5_000;
        sim.call(|m, now| {
            m.open_waits(now, 1);
            Vec::new()
        });
        quiet(&sim.call(|m, now| m.tick(now)));
    }
    assert_eq!(sim.fine(1), SendFine::Opening);
}

#[test]
fn a_send_to_a_unicast_address_opens_on_wifi_with_no_ptp_lock_on_its_own_clock() {
    let mut phone = send(1, "Phone");
    phone.group = Ipv4Addr::new(192, 0, 2, 7);
    let mut s = sim(&[phone.clone(), send(2, "Desk")]);
    // Wi-Fi, not allowed by the start options, and no PTP lock: the group send waits.
    s.link(LinkKind::Wireless);
    s.clock(PtpState::Unlocked);
    let acts = s.source(Some(2));
    let opened = opens(&acts);
    assert_eq!(opened.len(), 1, "{acts:?}");
    assert_eq!((opened[0].id, opened[0].clock), (1, SendClock::Own));
    assert_eq!(s.fine(2), SendFine::NeedsWired);
    assert!(s
        .m
        .device_states()
        .contains(&DeviceState::NeedsWiredNetwork));
    s.report(1, sent(10));
    assert_eq!(s.fine(1), SendFine::Sending);
    assert!(s.flags(1).own_clock);
    // A wired link and a lock: the group send opens on PTP; the phone's is not reopened.
    let mut acts = s.link(LinkKind::Wired);
    acts.extend(s.clock(PtpState::Following));
    let opened = opens(&acts);
    assert_eq!(opened.len(), 1, "{acts:?}");
    assert_eq!(opened[0].id, 2);
    assert!(closes(&acts).is_empty(), "{acts:?}");
    // The phone's send alone on Wi-Fi: no NeedsWiredNetwork.
    s.remove(2);
    s.link(LinkKind::Wireless);
    assert!(!s
        .m
        .device_states()
        .contains(&DeviceState::NeedsWiredNetwork));
    assert_eq!(s.fine(1), SendFine::Sending);
}

// Rule S10

const LINE: u32 = 7;
const OURS: [Ipv4Addr; 1] = [Ipv4Addr::new(192, 0, 2, 10)];

fn line() -> Line {
    let mut line = crate::dante::document::tests::doc(1).lines.remove(0);
    line.group = Ipv4Addr::new(239, 69, 12, 7);
    line
}

/// Host `n` of the documentation range, sending steadily for a whole window.
fn from(n: u8) -> Heard {
    Heard {
        from: Ipv4Addr::new(192, 0, 2, n),
        packets: 100,
        ssrc: 1,
        sequence: 1,
        timestamp: 48,
    }
}

/// With audio on both channels, and on time.
fn sounding(heard: &[Heard]) -> Vec<LineHeard> {
    let of = |h: &Heard| LineHeard {
        heard: *h,
        sounds: 3,
        age: Some(60),
    };
    heard.iter().map(of).collect()
}

impl Sim {
    fn line(&mut self, delay_ms: u16) -> Vec<SendAction> {
        self.call(|m, now| {
            let line = Line { delay_ms, ..line() };
            let acts = m.upsert_line(now, LINE, &line);
            m.line_lacks(LINE, false);
            acts
        })
    }
    fn heard(&mut self, hosts: &[u8]) -> Vec<SendAction> {
        let heard: Vec<Heard> = hosts.iter().map(|n| from(*n)).collect();
        self.window(&sounding(&heard), 3)
    }
    /// A line on a good network, listened to, open and sending.
    /// The line's chain has other engines, none of them placed: of two copies, the lower address
    /// goes on.
    fn several(&mut self) {
        let placed = Placed {
            single: false,
            ..Placed::default()
        };
        self.m.line_placed(LINE, placed);
    }

    fn line_sending(&mut self) {
        self.link(LinkKind::Wired);
        self.clock(PtpState::Following);
        self.line(5);
        self.at(self.now + LINE_LISTEN_MS);
        self.heard(&[]);
        self.report(LINE, sent(10));
        assert_eq!(self.fine(LINE), SendFine::Sending);
        // Alone long enough to be settled.
        self.packets(LINE_ALONE_MS);
        self.heard(&[]);
    }
    /// The line's packets leave for `ms` more.
    fn packets(&mut self, ms: u64) {
        for _ in 0..ms / 100 {
            self.at(self.now + 100);
            let so_far = self.m.sends[&LINE].open.as_ref().unwrap().sent;
            self.report(LINE, sent(so_far + 100));
        }
    }
    fn who(&self) -> OnLine {
        self.m.line_who(LINE)
    }
    /// A window in which this very line comes from hosts `copies`.
    fn copies(&mut self, copies: &[u8]) -> Vec<SendAction> {
        let ssrc = line().ssrc();
        let heard: Vec<Heard> = copies.iter().map(|n| Heard { ssrc, ..from(*n) }).collect();
        self.window(&sounding(&heard), 3)
    }
    fn window(&mut self, heard: &[LineHeard], sources: u8) -> Vec<SendAction> {
        self.call(|m, now| m.line_heard(now, LINE, &OURS, heard, sources))
    }
}

fn at(n: u8) -> Ipv4Addr {
    Ipv4Addr::new(192, 0, 2, n)
}

fn listens(acts: &[SendAction]) -> Vec<bool> {
    let all = acts.iter().filter_map(|a| match a {
        SendAction::Listen { id, at, .. } => {
            assert_eq!(*id, LINE);
            Some(at.is_some())
        }
        _ => None,
    });
    all.collect()
}

/// A block is announced under its own name, not under the one beta.8 gave its lines ("Anyway Out 1").
#[test]
fn a_block_is_announced_under_its_own_name() {
    let mut sim = sim(&[]);
    sim.link(LinkKind::Wired);
    sim.clock(PtpState::Following);
    let mut block = line();
    block.name = "Stage amps".into();
    assert_ne!(
        block.name,
        block.name(),
        "a name that is not the legacy one"
    );
    sim.call(|m, now| {
        let acts = m.upsert_line(now, LINE, &block);
        m.line_lacks(LINE, false);
        acts
    });
    let mut acts = sim.at(LINE_LISTEN_MS);
    acts.extend(sim.heard(&[]));
    let spec = opens(&acts)[0].clone();
    assert_eq!(spec.name, "Stage amps");
}

#[test]
fn a_line_is_sent_with_no_input_device_once_it_was_listened_for_others() {
    let mut sim = sim(&[]);
    sim.link(LinkKind::Wired);
    sim.clock(PtpState::Following);
    let acts = sim.line(5);
    assert_eq!(listens(&acts), [true]);
    assert!(opens(&acts).is_empty(), "not before it was listened");
    assert_eq!(sim.fine(LINE), SendFine::Opening);
    // Nobody heard, but not for long enough; long enough, but nothing has listened.
    assert!(opens(&sim.heard(&[])).is_empty());
    let mut other = sim_with(&[], SendRules::default());
    other.link(LinkKind::Wired);
    other.clock(PtpState::Following);
    other.line(5);
    assert!(opens(&other.at(60_000)).is_empty());

    let mut acts = sim.at(LINE_LISTEN_MS);
    acts.extend(sim.heard(&[]));
    let spec = opens(&acts)[0].clone();
    let line = line();
    assert_eq!((spec.group, spec.port), (line.group, SEND_PORT));
    assert_eq!(spec.session_id, line.session_id);
    assert_eq!(spec.name, "Amp 1");
    // No labels: each channel by its number (LABELS_IN_SDP).
    let feed = Feed::Line {
        channel_names: vec!["1".into(), "2".into()],
        channels: 2,
        shift_frames: 144,
        ssrc: line.ssrc(),
        origin: line.origin,
    };
    assert_eq!(spec.feed, feed);
    assert!(sim.m.device_states().is_empty(), "it needs no input device");
    // The delay is what it is opened as; the announcement stays.
    sim.report(LINE, sent(5));
    let acts = sim.line(10);
    assert_eq!(closes(&acts), [(LINE, Close::LeaveAnnounced)]);
    assert!(matches!(
        opens(&acts)[0].feed,
        Feed::Line {
            shift_frames: 384,
            ..
        }
    ));
    quiet(&sim.line(10));
}

#[test]
fn a_line_needs_a_wired_network_and_the_ptp_clock_whatever_the_options_say() {
    let mut sim = sim_with(&[], wifi_allowed());
    sim.line(5);
    assert_eq!(sim.fine(LINE), SendFine::NoNetwork);
    sim.link(LinkKind::Wireless);
    assert_eq!(sim.fine(LINE), SendFine::NeedsWired);
    sim.link(LinkKind::Wired);
    assert_eq!(sim.fine(LINE), SendFine::NoClock);
    let own = SendRules {
        clock: SendClock::Own,
        ..SendRules::default()
    };
    let mut sim = sim_with(&[], own);
    sim.ready(2);
    let acts = sim.line(5);
    assert_eq!(sim.fine(LINE), SendFine::NoClock);
    assert!(listens(&acts).is_empty() && opens(&acts).is_empty());
}

/// A second computer with a copy of the lines, or any other that sends there first.
#[test]
fn a_line_is_not_started_beside_another_and_starts_when_that_has_gone() {
    let mut sim = sim(&[]);
    sim.link(LinkKind::Wired);
    sim.clock(PtpState::Following);
    sim.line(5);
    sim.at(LINE_LISTEN_MS);
    let acts = sim.heard(&[9]);
    assert!(opens(&acts).is_empty());
    assert_eq!(sim.fine(LINE), SendFine::Conflict);
    let why = said(&acts, LINE).unwrap();
    assert_eq!(
        why,
        "192.0.2.9 already sends to Amp 1's address: not sent beside it"
    );
    assert_eq!(sim.who(), OnLine::Taken(at(9)));
    // Heard again after a moment of silence, and after 5 s of it.
    sim.at(sim.now + 1_000);
    quiet(&sim.heard(&[]));
    sim.at(sim.now + 1_000);
    quiet(&sim.heard(&[9]));
    for _ in 0..RETRY_MS / 1_000 - 1 {
        sim.at(sim.now + 1_000);
        quiet(&sim.heard(&[]));
    }
    sim.at(sim.now + 1_000);
    assert_eq!(opens(&sim.heard(&[])).len(), 1);
    assert_eq!(sim.who(), OnLine::Ours);
}

/// The contract of listening: an empty window is a word, a missing one is none.
#[test]
fn one_that_is_not_told_of_any_window_stands_by_for_nobody() {
    for copy in [false, true] {
        let mut sim = sim(&[]);
        sim.link(LinkKind::Wired);
        sim.clock(PtpState::Following);
        sim.line(5);
        sim.at(LINE_LISTEN_MS);
        match copy {
            true => sim.copies(&[9]),
            false => sim.heard(&[9]),
        };
        assert_eq!(sim.fine(LINE), SendFine::Conflict);
        sim.at(sim.now + LINE_SETTLE_MS - 1);
        assert_eq!(sim.fine(LINE), SendFine::Conflict);
        let acts = sim.at(sim.now + 1);
        assert!(opens(&acts).is_empty(), "it is not sent for that");
        assert_eq!(
            (sim.fine(LINE), sim.who()),
            (SendFine::Opening, OnLine::Ours)
        );
        sim.at(sim.now + 60_000);
        let Some(LineWhy::It(why)) = sim.m.line_why_not(LINE) else {
            panic!("nothing is said");
        };
        assert!(why.contains("nothing listens there"), "{why}");
    }
}

/// One that stood by and listened now and then is to listen closely from here on: the windows it had until
/// then came seconds apart, and that is no deafness. (The lab's half_dead, 2026-12-30: "the line is silent"
/// for 0.15 s of one that was sent all the time.)
#[test]
fn one_that_begins_to_listen_closely_is_given_the_time_for_it() {
    let mut sim = standing_by();
    let placed = |seated| Placed {
        seated,
        single: false,
        ..Placed::default()
    };
    sim.m.line_placed(LINE, placed(false));
    sim.at(sim.now + 100);
    sim.copies(&[9]);
    sim.at(sim.now + LINE_WATCH_MS);
    assert_eq!(sim.who(), OnLine::Standby(at(9)));
    sim.m.line_placed(LINE, placed(true));
    let from = sim.now;
    sim.at(from + LINE_SETTLE_MS - 1);
    assert_eq!(sim.who(), OnLine::Standby(at(9)));
    // Then it is.
    sim.at(from + LINE_SETTLE_MS);
    assert_eq!(sim.who(), OnLine::Ours);
    let Some(LineWhy::It(why)) = sim.m.line_why_not(LINE) else {
        panic!("nothing is said");
    };
    assert!(why.contains("nothing listens there"), "{why}");
}

/// How closely the runner is to listen is told where it changes, and only there.
#[test]
fn a_line_that_is_sent_alone_is_listened_to_less_closely() {
    let how = |acts: &[SendAction]| -> Vec<Listening> {
        let all = acts.iter().filter_map(|a| match a {
            SendAction::Listen { how, .. } => Some(*how),
            _ => None,
        });
        all.collect()
    };
    let mut sim = sim(&[]);
    sim.link(LinkKind::Wired);
    sim.clock(PtpState::Following);
    assert_eq!(how(&sim.line(5)), [Listening::Closely]);
    sim.at(LINE_LISTEN_MS);
    assert_eq!(how(&sim.heard(&[])), []);
    sim.report(LINE, sent(1));
    sim.packets(LINE_ALONE_MS);
    assert_eq!(how(&sim.heard(&[10])), [Listening::Steadily]);
    assert_eq!(how(&sim.heard(&[10])), []);
    assert_eq!(how(&sim.copies(&[9])), [Listening::Closely], "both send");
}

#[test]
fn a_line_that_is_sent_goes_on_when_a_stranger_comes_and_names_it() {
    let mut sim = sim(&[]);
    sim.line_sending();
    quiet(&sim.heard(&[10]));
    let acts = sim.heard(&[10, 9]);
    assert!(closes(&acts).is_empty());
    let why = said(&acts, LINE).unwrap();
    assert_eq!(why, "192.0.2.9 sends to Amp 1's address too: Amp 1 goes on");
    assert_eq!(sim.who(), OnLine::Intruder(at(9)));
    quiet(&sim.heard(&[10, 9]));
    // Stray packets are nobody's stream.
    let stray = Heard {
        packets: 2,
        ..from(9)
    };
    let acts = sim.window(&sounding(&[from(10), stray]), 3);
    assert!(said(&acts, LINE).unwrap().contains("no more"));
    // An announcement there does not stop it: it says nothing of who sends.
    let l = line();
    quiet(&sim.announced(other(9, l.group, l.port)));
}

/// It lost its clock, or its path died, and another came meanwhile: that one was there first.
#[test]
fn a_line_that_stopped_does_not_come_back_beside_another() {
    let mut a = sim(&[]);
    a.line_sending();
    let acts = a.clock(PtpState::Unlocked);
    assert_eq!(closes(&acts), [(LINE, Close::LeaveAnnounced)]);
    assert_eq!(listens(&acts), [false]);
    quiet(&a.heard(&[9]));
    let acts = a.clock(PtpState::Following);
    assert_eq!(listens(&acts), [true]);
    assert!(opens(&acts).is_empty());
    a.at(a.now + LINE_LISTEN_MS);
    a.heard(&[9]);
    assert_eq!(a.fine(LINE), SendFine::Conflict);

    let mut b = sim(&[]);
    b.line_sending();
    let died = SendReport {
        open: false,
        died: Some("gone".into()),
        ..sent(10)
    };
    b.report(LINE, died);
    b.heard(&[9]);
    assert_eq!(b.fine(LINE), SendFine::Conflict);
    assert!(opens(&b.at(b.now + 2 * RETRY_MS)).is_empty());
}

/// Just opened, it hears a device that sends another stream there: a switch passed the group on late,
/// and that one was there first.
#[test]
fn a_line_that_has_just_opened_gives_way_to_a_device_it_did_not_hear_before() {
    let mut sim = sim(&[]);
    sim.link(LinkKind::Wired);
    sim.clock(PtpState::Following);
    sim.line(5);
    sim.at(LINE_LISTEN_MS);
    assert_eq!(opens(&sim.heard(&[])).len(), 1);
    // Its own packets come back before the first report that they left: that is nobody else.
    quiet(&sim.copies(&[10]));
    let acts = sim.heard(&[10, 9]);
    assert_eq!(closes(&acts), [(LINE, Close::LeaveAnnounced)]);
    assert_eq!(sim.who(), OnLine::Taken(at(9)));
}

/// This very line from another computer: one of the two sends, and the other takes over 0.4 s after
/// it has gone.
#[test]
fn of_two_computers_with_one_line_one_sends_and_the_other_stands_by() {
    // The other was first.
    let mut sim = sim(&[]);
    sim.link(LinkKind::Wired);
    sim.clock(PtpState::Following);
    sim.line(5);
    sim.several();
    sim.at(LINE_LISTEN_MS);
    let acts = sim.copies(&[12]);
    assert_eq!(sim.who(), OnLine::Standby(at(12)));
    let why = said(&acts, LINE).unwrap();
    assert_eq!(why, "192.0.2.12 sends Amp 1: this computer stands by");
    // Seated, it opens once that one is gone: COPY_GONE_MS, in a chain of several as in one of one.
    for _ in 0..COPY_GONE_MS / 100 - 1 {
        sim.at(sim.now + 100);
        quiet(&sim.copies(&[]));
    }
    sim.at(sim.now + 100);
    assert_eq!(opens(&sim.copies(&[])).len(), 1);
    sim.report(LINE, sent(10));
    // It is back, at the higher address, which knows no order here: this one goes on, and that one
    // stops at once.
    quiet(&sim.copies(&[10]));
    let acts = sim.copies(&[10, 12]);
    assert!(closes(&acts).is_empty());
    assert_eq!(sim.who(), OnLine::Beside(at(12)));
    sim.packets(LINE_SETTLE_MS);
    assert!(closes(&sim.copies(&[10, 12])).is_empty());

    // Both settled, on two halves of a network that joins again: the lower address goes on, and
    // the higher stops in the first window that hears the other.
    for (other, gives_way) in [(9, true), (12, false)] {
        let mut sim = self::sim(&[]);
        sim.line_sending();
        sim.several();
        let mut gave = false;
        for k in 1..=100u64 {
            sim.packets(100);
            let acts = sim.copies(&[10, other]);
            gave = !closes(&acts).is_empty();
            if gave {
                assert_eq!(sim.who(), OnLine::Standby(at(9)));
                assert_eq!(k, 1, "at once");
                break;
            }
        }
        assert_eq!(gave, gives_way);
    }
}

/// One that stands by, the line sent by 192.0.2.9.
fn standing_by() -> Sim {
    let mut sim = sim(&[]);
    sim.link(LinkKind::Wired);
    sim.clock(PtpState::Following);
    sim.line(5);
    sim.at(LINE_LISTEN_MS);
    sim.copies(&[9]);
    assert_eq!(sim.who(), OnLine::Standby(at(9)));
    sim
}

/// `n` windows, in each `packets` of the line from 192.0.2.9, `age` frames old, with audio on `sounds`,
/// while this computer has audio for `sources`.
fn windows(sim: &mut Sim, n: u64, packets: u32, age: i32, sounds: u8, sources: u8) {
    for _ in 0..n {
        sim.at(sim.now + 100);
        let heard = Heard {
            packets,
            ssrc: line().ssrc(),
            timestamp: sim.now as u32 * 48,
            ..from(9)
        };
        let all = [LineHeard {
            heard,
            sounds,
            age: Some(age),
        }];
        sim.window(&all, sources);
        if sim.who() != OnLine::Standby(at(9)) {
            return;
        }
    }
}

/// The review of 2026-12-26 had a computer deaf to the source send silence for good, while the
/// other one stood by with the audio. The audio no longer decides who sends (design 7a: one rule,
/// the placement): it is said ([`Backs`]), and the one that sends goes on.
#[test]
fn one_that_stands_by_stays_out_whatever_the_other_sends() {
    let mut sim = standing_by();
    windows(&mut sim, 25, 100, 60, 0, 3);
    windows(&mut sim, 100, 100, 60, 0, 1);
    assert_eq!(sim.who(), OnLine::Standby(at(9)));
    assert_eq!(sim.fine(LINE), SendFine::Conflict);
}

/// What one that stands by finds wrong with the line, in words of its own.
#[test]
fn one_that_stands_by_finds_what_is_wrong_with_the_line() {
    let backs = |sim: &Sim| sim.m.line_backs(LINE).unwrap().clone();
    let mut sim = standing_by();
    windows(&mut sim, 100, 100, 60, 3, 3);
    assert_eq!(backs(&sim), Backs::default());
    // A window is as long as a pass takes, and holds as many packets.
    windows(&mut sim, 65, 40, 60, 3, 3);
    assert_eq!(backs(&sim).arrive, Some(40));
    windows(&mut sim, 65, 100, 48 * 100, 3, 3);
    let late = Backs {
        late_ms: Some(99),
        ..Backs::default()
    };
    assert_eq!(backs(&sim), late);
    windows(&mut sim, 65, 100, 60, 1, 3);
    let lacks = Backs {
        silent: 2,
        ..Backs::default()
    };
    assert_eq!(backs(&sim), lacks, "the second channel");
    assert_eq!(sim.fine(LINE), SendFine::Conflict, "it is said, and left");
    // It stands still again and again.
    let mut sim = standing_by();
    for n in 0..4 {
        // Taken over as by a chain of one; given back as by one of two, to the lower address.
        sim.m.line_placed(LINE, Placed::default());
        windows(&mut sim, 40, 100, 60, 3, 3);
        assert_eq!(backs(&sim).often, n >= 3, "after {n}");
        for _ in 0..4 {
            sim.at(sim.now + 100);
            sim.copies(&[]);
        }
        assert_eq!(sim.who(), OnLine::Ours);
        sim.report(LINE, sent(10));
        sim.several();
        sim.copies(&[9, 10]);
        assert_eq!(sim.who(), OnLine::Standby(at(9)));
    }
}

/// A backup listens for 0.1 s every 5 s: what is lost is counted in each of those, as nothing is known of
/// what came between. (The lab's half_dead, 2026-12-30: said in one run of two.) One bad one is no loss.
#[test]
fn a_backup_that_listens_now_and_then_finds_what_is_lost_too() {
    let backs = |sim: &Sim| sim.m.line_backs(LINE).unwrap().clone();
    let mut sim = standing_by();
    let now_and_then = |sim: &mut Sim, packets: &[u32]| {
        for n in packets {
            sim.at(sim.now + LINE_WATCH_MS - 100);
            windows(sim, 1, *n, 60, 3, 3);
            assert_eq!(sim.who(), OnLine::Standby(at(9)));
        }
    };
    sim.m.line_placed(
        LINE,
        Placed {
            seated: false,
            single: false,
            ..Placed::default()
        },
    );
    now_and_then(&mut sim, &[100, 100, 98, 100, 30, 100, 100, 20, 100]);
    assert_eq!(backs(&sim).arrive, None);
    now_and_then(&mut sim, &[41, 38, 40, 37]);
    assert!(
        matches!(backs(&sim).arrive, Some(38..=41)),
        "{:?}",
        backs(&sim)
    );
    now_and_then(&mut sim, &[100, 100, 100, 100]);
    assert_eq!(backs(&sim), Backs::default());
    // One each second (Listening::Steadily, before a block moves): the second between is not one of loss
    // (bench 2026-12-30: "only 84 arrive", with none lost).
    let mut steadily = standing_by();
    windows(&mut steadily, 80, 100, 60, 3, 3);
    assert_eq!(backs(&steadily), Backs::default());
    for _ in 0..8 {
        steadily.at(steadily.now + 900);
        windows(&mut steadily, 1, 100, 60, 3, 3);
        assert_eq!(backs(&steadily), Backs::default());
    }
    // And what is lost from then on is found, though it listened closely before.
    for _ in 0..8 {
        steadily.at(steadily.now + 900);
        windows(&mut steadily, 1, 60, 60, 3, 3);
    }
    assert_eq!(backs(&steadily).arrive, Some(60));
    // It begins to listen closely: the first two windows alone are no measure either.
    let mut closely = standing_by();
    windows(&mut closely, 1, 100, 60, 3, 3);
    closely.at(closely.now + LINE_WATCH_MS - 100);
    windows(&mut closely, 1, 100, 60, 3, 3);
    windows(&mut closely, 1, 60, 60, 3, 3);
    assert_eq!(backs(&closely), Backs::default());
    windows(&mut closely, 60, 100, 60, 3, 3);
    assert_eq!(backs(&closely), Backs::default());
}

#[test]
fn why_a_line_is_not_sent_is_told() {
    let mut sim = sim(&[]);
    let why = |sim: &Sim| sim.m.line_why_not(LINE);
    let all = |w: &'static str| Some(LineWhy::AllOfThem(w.into()));
    sim.line(5);
    assert_eq!(why(&sim), all("no network"));
    sim.link(LinkKind::Wired);
    assert_eq!(why(&sim), all("waiting for the clock"));
    sim.clock(PtpState::Following);
    assert_eq!(why(&sim), all("it is being opened"));
    // Not told of a window for 3 s.
    sim.at(LINE_SETTLE_MS);
    let Some(LineWhy::It(w)) = why(&sim) else {
        panic!();
    };
    assert!(w.contains("nothing listens there"), "{w}");
    sim.heard(&[]);
    sim.report(LINE, sent(10));
    assert_eq!(why(&sim), None);
    let died = SendReport {
        open: false,
        died: Some("no route to host".into()),
        ..sent(10)
    };
    sim.report(LINE, died);
    let Some(LineWhy::It(w)) = why(&sim) else {
        panic!();
    };
    assert_eq!(w, "it cannot be sent: no route to host");
}

#[test]
fn a_line_is_withdrawn_only_when_it_is_removed() {
    for removed in [true, false] {
        let mut sim = sim(&[]);
        sim.line_sending();
        let acts = sim.call(|m, _| m.end_line(LINE, removed));
        let how = match removed {
            true => Close::Withdraw,
            false => Close::LeaveAnnounced,
        };
        assert_eq!(closes(&acts), [(LINE, how)]);
        assert_eq!(listens(&acts), [false]);
        assert!(sim.m.state(LINE).is_none());
    }
}

/// A block's channel names in its description: its labels, and the channel's number where a label
/// is empty or could not be written there (a comma; past the 31 bytes a description's name holds).
#[test]
fn a_blocks_channel_names_are_its_labels_or_the_channels_numbers() {
    let mut line = line();
    line.channels = 4;
    line.labels = vec!["Amp L".into(), String::new(), "L, R".into(), "x".repeat(32)];
    assert_eq!(channel_names(&line), ["Amp L", "2", "3", "4"]);
    line.labels.truncate(1);
    assert_eq!(channel_names(&line), ["Amp L", "2", "3", "4"]);
}

/// A Dante output block whose name or channel names alone change is described anew; anything else
/// that changes beside them opens it again, and so does a rename of a send from the inputs.
#[test]
fn only_a_lines_name_and_channel_names_are_described_anew() {
    let line = SendSpec {
        id: LINE,
        name: "Stage amps".into(),
        uid: "u".into(),
        session_id: 7,
        group: Ipv4Addr::new(239, 69, 0, 9),
        port: SEND_PORT,
        feed: Feed::Line {
            channels: 2,
            shift_frames: 144,
            ssrc: 9,
            origin: Ipv4Addr::new(192, 0, 2, 1),
            channel_names: vec!["1".into(), "2".into()],
        },
        clock: SendClock::Ptp { domain: DOMAIN },
        generation: 3,
    };
    let mut renamed = line.clone();
    renamed.name = "Foyer".into();
    renamed.generation = 0;
    if let Feed::Line { channel_names, .. } = &mut renamed.feed {
        channel_names[1] = "Amp R".into();
    }
    assert_eq!(
        described_anew(&line, &renamed),
        Some(("Foyer".into(), vec!["1".into(), "Amp R".into()]))
    );
    let mut moved = renamed.clone();
    moved.group = Ipv4Addr::new(239, 69, 0, 10);
    assert_eq!(described_anew(&line, &moved), None);
    let mut later = renamed.clone();
    if let Feed::Line { shift_frames, .. } = &mut later.feed {
        *shift_frames = 384;
    }
    assert_eq!(described_anew(&line, &later), None);
    let inputs = SendSpec {
        feed: Feed::Inputs(vec![1, 2]),
        ..line.clone()
    };
    let inputs_renamed = SendSpec {
        name: "Foyer".into(),
        ..inputs.clone()
    };
    assert_eq!(described_anew(&inputs, &inputs_renamed), None);
}

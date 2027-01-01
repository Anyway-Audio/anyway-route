// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

//! The engine's facts as AnywayEngine reads them.

use super::*;

impl EngineFacts for EngineHost<'_> {
    fn streams_seen(&self, start: u32, count: u16, out: &mut Vec<StreamSeenEntry>) -> Page {
        let (page, total) = self
            .core
            .streams_seen_page(start as usize, usize::from(count));
        out.extend(page.into_iter().map(|(s, own)| StreamSeenEntry {
            name: s.name,
            origin: s.origin.to_string(),
            session_id: s.session_id,
            host: s.host.to_string(),
            destination: format!("{}:{}", s.destination, s.port),
            channels: s.channels,
            encoding: s.encoding.to_string(),
            sample_rate: s.sample_rate,
            packet_time_us: s.packet_time_us,
            own,
        }));
        Page {
            total: total as u32,
            generation: self.core.generations().0,
        }
    }

    fn devices_found(&self, start: u32, count: u16, out: &mut Vec<FoundDeviceEntry>) -> Page {
        let found = self.core.engines();
        out.extend(
            found
                .iter()
                .skip(start as usize)
                .take(usize::from(count))
                .map(|e| FoundDeviceEntry {
                    name: e.name.clone(),
                    ws_url: e.ws_url.clone(),
                    address: e.address.clone(),
                    aid: e.aid,
                    caps: e.caps,
                }),
        );
        Page {
            total: found.len() as u32,
            generation: self.core.generations().1,
        }
    }

    fn web_url(&self) -> &str {
        self.core.web_url()
    }

    fn metrics_url(&self) -> &str {
        self.core.metrics_url()
    }

    fn alerts(&self, out: &mut Vec<AlertEntry>) {
        out.extend(self.core.health().alerts().iter().map(alert_entry));
    }

    fn alert_details(&self) -> Option<Vec<AlertDetailsEntry>> {
        Some(
            self.core
                .health()
                .alerts()
                .iter()
                .map(alert_details)
                .collect(),
        )
    }

    fn health(&self) -> HealthEntry {
        let h = self.core.health();
        let c = h.clock_summary();
        let mut e = HealthEntry {
            leader_changes: c.leader_changes,
            ..HealthEntry::default()
        };
        if let Some(d) = c.path_delay_ns {
            e.known |= 1;
            e.path_delay_ns = d;
        }
        if let Some((lo, hi)) = c.offset_range_ns {
            e.known |= 2;
            (e.offset_min_ns, e.offset_max_ns) = (lo, hi);
        }
        if let Some((lo, hi)) = c.jitter_range_ns {
            e.known |= 4;
            (e.jitter_min_ns, e.jitter_max_ns) = (lo, hi);
        }
        e.links = self
            .core
            .patch()
            .subscriptions
            .iter()
            .map(|s| {
                let l = h.link_summary(s.id).unwrap_or_default();
                LinkHealthEntry {
                    endpoint: s.id,
                    grade: l.grade.map_or(0, Grade::number),
                    known: u16::from(l.headroom_ms.is_some()),
                    lost: l.lost,
                    late: l.late,
                    resyncs: l.resyncs,
                    missing_seconds: l.missing_s,
                    headroom_ms: l.headroom_ms.unwrap_or(0.0) as f32,
                    missing_total: l.missing_total,
                }
            })
            .collect();
        e
    }

    fn clock_history(&self, count: u16, out: &mut Vec<ClockPointEntry>) {
        out.extend(
            self.core
                .health()
                .clock_history()
                .take(usize::from(count))
                .map(|p| {
                    let mut e = ClockPointEntry {
                        time: wire_time(p.unix_ms),
                        role: role_number(p.role),
                        locked: p.locked,
                        ..ClockPointEntry::default()
                    };
                    if let Some(v) = p.offset_ns {
                        e.known |= 1;
                        e.offset_ns = v;
                    }
                    if let Some(v) = p.path_delay_ns {
                        e.known |= 2;
                        e.path_delay_ns = v;
                    }
                    if let Some(v) = p.jitter_ns {
                        e.known |= 4;
                        e.jitter_ns = v;
                    }
                    if let Some(l) = &p.leader {
                        e.known |= 8;
                        e.leader = identity_text(l);
                    }
                    e
                }),
        );
    }

    fn events(&self, start: u32, count: u16, out: &mut Vec<EventEntry>) -> Page {
        let log = self.core.events();
        out.extend(
            log.newest(usize::MAX)
                .skip(start as usize)
                .take(usize::from(count))
                .map(event_entry),
        );
        Page {
            total: log.len() as u32,
            generation: log.newest(1).next().map_or(0, |e| e.seq as u32),
        }
    }

    fn events_since(&self, seq: u64, out: &mut Vec<EventEntry>) {
        out.extend(self.core.events().since(seq).map(event_entry));
    }

    /// The trusted-leader list the core keeps, which the engine gives its clocks.
    fn trusted_leaders(&self, out: &mut Vec<String>) -> bool {
        match self.core.trusted_leaders() {
            Some(list) => {
                out.extend(list.iter().cloned());
                true
            }
            None => false,
        }
    }

    /// The step the engine read as held on its clocks (the engine's own domain's first).
    fn step_held(&self) -> Option<i64> {
        self.core.step_held()
    }

    /// From class version 7 the lines are blocks: GetDanteLines answers NotImplemented.
    fn dante_blocks(&self) -> Option<DanteBlocksEntry> {
        dante::blocks(self.core, self.now.mono_ms)
    }

    fn dante_document(&self) -> Option<Vec<u8>> {
        dante::document(self.core)
    }

    /// What another engine of the chain reads of this one.
    fn dante_presence(&self) -> Option<DantePresenceEntry> {
        dante::presence(self.core)
    }

    fn output_groups(&self, out: &mut Vec<OutputGroupEntry>) {
        let more = self.core.output_groups();
        if more.is_empty() {
            return;
        }
        // With one device there is nothing to tell apart; with more, the card is a group too.
        let card = self.core.patch();
        out.push(OutputGroupEntry {
            first: 1,
            channels: card.active_outputs().len() as u16,
            name: self.core.card_word().to_string(),
            state: if self.core.card_away() { 2 } else { 1 },
            ..OutputGroupEntry::default()
        });
        out.extend(more.into_iter().map(|g| {
            let speakers = g.block == SPEAKERS_BLOCK;
            let (next_id, next) = g.next.unwrap_or_default();
            OutputGroupEntry {
                first: g.first,
                channels: g.channels,
                kind: if speakers { 1 } else { 2 },
                name: g.name,
                now: if speakers { g.now } else { String::new() },
                next,
                next_id,
                state: match g.state {
                    _ if !g.there => 2,
                    OutputState::Failed(_) => 3,
                    OutputState::Plays => 1,
                    OutputState::Ready => 0,
                },
            }
        }));
    }

    fn clocks_heard(&self, start: u32, count: u16, out: &mut Vec<ClockHeardEntry>) -> Option<Page> {
        checks::clocks_heard(self.core, start, count, out)
    }
}

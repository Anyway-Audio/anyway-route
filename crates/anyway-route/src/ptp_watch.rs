// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

//! What the engine's PTP clock (Anyway Stream's `PtpService::events`) tells of that the alerts
//! say (ER 1009 5.4, 5.5, 5.12, 5.13): another host sending as the master followed
//! (`MasterContested`), the leader's time stepping while the leader stays the same, and the path
//! delay jumping. Stream detects these; this reads them for the core ([`ClockEvent`]).
//!
//! **A step of the leader.** Stream says `TimeStepped` just before the `Locked` that it joins,
//! so a step is told only once that `Locked` names the grandmaster the clock was locked to
//! before. A step after a sleep (`Resumed`) is the machine's, and one on a change of
//! grandmaster, or after this clock served its own time, is a handover: neither is told.

use std::sync::Arc;

use anyway_route_core::health::ClockEvent;
use anyway_stream::ordinary_clock::{PtpEvent, Timed};
use anyway_stream::proto::ptp::ClockIdentity;
use anyway_stream::ptp_service::PtpService;

/// Reads one PTP service's events, and starts again for a new one.
#[derive(Default)]
pub struct PtpWatch {
    /// The service read (by address), and the cursor in its events.
    service: Option<(usize, u64)>,
    /// The grandmaster the clock last locked to, while it follows.
    locked_to: Option<ClockIdentity>,
    /// A step said, waiting for the `Locked` it joins.
    step_ns: Option<i64>,
    /// The machine slept since the last `Locked`.
    resumed: bool,
}

impl PtpWatch {
    /// The events of `service` since the last read, for the core.
    pub fn read(&mut self, service: &Arc<PtpService>) -> Vec<ClockEvent> {
        let id = Arc::as_ptr(service) as usize;
        if self.service.map(|(s, _)| s) != Some(id) {
            *self = PtpWatch {
                service: Some((id, 0)),
                ..PtpWatch::default()
            };
        }
        let Some((_, cursor)) = &mut self.service else {
            return Vec::new();
        };
        let events = service.events(cursor);
        self.take(&events)
    }

    /// No service runs: the next one read starts afresh, even at the address of the last.
    pub fn reset(&mut self) {
        *self = PtpWatch::default();
    }

    /// What `events` (oldest first) tell of.
    pub fn take(&mut self, events: &[Timed]) -> Vec<ClockEvent> {
        let mut out = Vec::new();
        for e in events {
            match &e.event {
                PtpEvent::MasterContested { master } => out.push(ClockEvent::Contested {
                    master: format!("{}/{}", master.clock, master.port),
                }),
                PtpEvent::PathDelayChanged {
                    grandmaster,
                    from_ns,
                    to_ns,
                } => out.push(ClockEvent::PathDelayChanged {
                    leader: grandmaster.to_string(),
                    from_ns: *from_ns,
                    to_ns: *to_ns,
                }),
                PtpEvent::TimeStepped { by_ns } => self.step_ns = Some(*by_ns),
                PtpEvent::Resumed { .. } => self.resumed = true,
                PtpEvent::Serving { .. } => {
                    self.locked_to = None;
                    self.step_ns = None;
                }
                PtpEvent::Locked { grandmaster } => {
                    if let (Some(by_ns), Some(was), false) =
                        (self.step_ns, self.locked_to, self.resumed)
                    {
                        if was == *grandmaster {
                            out.push(ClockEvent::Stepped {
                                leader: grandmaster.to_string(),
                                by_ns,
                            });
                        }
                    }
                    self.locked_to = Some(*grandmaster);
                    self.step_ns = None;
                    self.resumed = false;
                }
                _ => {}
            }
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use anyway_stream::proto::ptp::PortIdentity;

    const A: ClockIdentity = ClockIdentity([0x00, 0x1D, 0xC1, 0xFF, 0xFE, 0x12, 0x34, 0x56]);
    const B: ClockIdentity = ClockIdentity([0x02, 0x00, 0x00, 0xFF, 0xFE, 0x00, 0x00, 0x01]);

    fn timed(events: Vec<PtpEvent>) -> Vec<Timed> {
        events
            .into_iter()
            .enumerate()
            .map(|(i, event)| Timed {
                at_local_ns: i as i64,
                sequence: i as u64 + 1,
                event,
            })
            .collect()
    }

    #[test]
    fn a_step_is_told_only_when_the_same_grandmaster_locks_again() {
        let mut w = PtpWatch::default();
        let first = w.take(&timed(vec![
            PtpEvent::Following { grandmaster: A },
            PtpEvent::Locked { grandmaster: A },
        ]));
        assert!(first.is_empty(), "the first lock is no step");
        let same = w.take(&timed(vec![
            PtpEvent::TimeStepped { by_ns: 80_000_000 },
            PtpEvent::Locked { grandmaster: A },
        ]));
        assert_eq!(
            same,
            [ClockEvent::Stepped {
                leader: A.to_string(),
                by_ns: 80_000_000
            }]
        );
        let handover = w.take(&timed(vec![
            PtpEvent::Following { grandmaster: B },
            PtpEvent::TimeStepped { by_ns: 90_000_000 },
            PtpEvent::Locked { grandmaster: B },
        ]));
        assert!(handover.is_empty(), "a change of grandmaster is a handover");
    }

    #[test]
    fn a_step_after_a_sleep_or_after_serving_is_not_the_leaders() {
        let mut w = PtpWatch::default();
        w.take(&timed(vec![PtpEvent::Locked { grandmaster: A }]));
        let slept = w.take(&timed(vec![
            PtpEvent::Resumed {
                slept_ns: 5_000_000_000,
            },
            PtpEvent::TimeStepped { by_ns: 1_000 },
            PtpEvent::Locked { grandmaster: A },
        ]));
        assert!(slept.is_empty());
        let served = w.take(&timed(vec![
            PtpEvent::Serving { carried_on: true },
            PtpEvent::Following { grandmaster: A },
            PtpEvent::TimeStepped { by_ns: 70_000_000 },
            PtpEvent::Locked { grandmaster: A },
        ]));
        assert!(served.is_empty());
    }

    #[test]
    fn a_reset_forgets_the_lock_so_a_new_service_starts_afresh() {
        let mut w = PtpWatch::default();
        w.take(&timed(vec![PtpEvent::Locked { grandmaster: A }]));
        w.reset();
        let told = w.take(&timed(vec![
            PtpEvent::TimeStepped { by_ns: 80_000_000 },
            PtpEvent::Locked { grandmaster: A },
        ]));
        assert!(told.is_empty(), "a new service's first lock is no step");
    }

    #[test]
    fn a_contested_master_and_a_path_delay_jump_are_told_as_they_come() {
        let mut w = PtpWatch::default();
        let told = w.take(&timed(vec![
            PtpEvent::MasterContested {
                master: PortIdentity { clock: A, port: 1 },
            },
            PtpEvent::PathDelayChanged {
                grandmaster: A,
                from_ns: 30_000,
                to_ns: 3_030_000,
            },
        ]));
        assert_eq!(
            told,
            [
                ClockEvent::Contested {
                    master: format!("{A}/1")
                },
                ClockEvent::PathDelayChanged {
                    leader: A.to_string(),
                    from_ns: 30_000,
                    to_ns: 3_030_000
                }
            ]
        );
    }
}

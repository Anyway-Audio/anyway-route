// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

//! The computer's sound outputs on macOS and Windows ([`crate::outputs`]), through Anyway
//! Stream's list of them. Both systems let several programs, and several outputs of one, play at
//! once. (On Linux PipeWire does that: `pipewire_outputs`. Without it, a sound device is one
//! program's alone, and no others are offered.)
//!
//! A thread asks the system every [`EVERY`], and nothing of the engine waits for it.

use std::sync::mpsc::{sync_channel, RecvTimeoutError, SyncSender};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use anyway_stream_audio::{default_output, output_holds, outputs, OutputInfo};

use crate::outputs::{Look, Open, System, SystemOutput};
use crate::sink::{DeviceSink, Sink};

/// How often the system is asked. Windows opens each device for a moment to say what it is.
const EVERY: Duration = Duration::from_millis(if cfg!(windows) { 2_000 } else { 500 });

/// The Core Audio UID of the Anyway Card, the engine's own on macOS (its first name, kept so that
/// programs that chose the card find it again).
const CARD_UID: &str = "ParadisoCard_UID";

/// Whether an ID, `coreaudio:UID`, is the engine's own card's.
fn is_card(id: &str) -> bool {
    id.split_once(':').is_some_and(|(_, uid)| uid == CARD_UID)
}

/// The computer's outputs, asked for until dropped.
pub struct DeviceOutputs {
    seen: Arc<Mutex<Option<Look>>>,
    /// Dropped, the thread ends after its look.
    _ends: SyncSender<()>,
}

impl DeviceOutputs {
    pub fn new() -> DeviceOutputs {
        let seen: Arc<Mutex<Option<Look>>> = Arc::default();
        let (ends, ended) = sync_channel(0);
        let shared = seen.clone();
        // Without a thread no output is ever listed: the engine plays on its card.
        let _ = std::thread::Builder::new()
            .name("route-outputs".into())
            .spawn(move || {
                let mut last = Look::default();
                loop {
                    let look = look();
                    // An error to list them is no sign that they are gone.
                    if let Some(look) = look.filter(|l| *l != last) {
                        last = look.clone();
                        *shared.lock().unwrap_or_else(PoisonError::into_inner) = Some(look);
                    }
                    if ended.recv_timeout(EVERY) != Err(RecvTimeoutError::Timeout) {
                        return;
                    }
                }
            });
        DeviceOutputs { seen, _ends: ends }
    }
}

impl Default for DeviceOutputs {
    fn default() -> DeviceOutputs {
        DeviceOutputs::new()
    }
}

/// What there is now, without the engine's own card and any combined output that has it inside,
/// or may have: what is played there would come back into the engine.
fn look() -> Option<Look> {
    let ours = |o: &OutputInfo| {
        is_card(&o.id) || o.combined && output_holds(&o.id, CARD_UID) != Some(false)
    };
    let all = outputs().ok()?;
    let outputs = all.into_iter().filter(|o| o.channels > 0 && !ours(o));
    Some(Look {
        outputs: outputs
            .map(|o| SystemOutput {
                id: o.id,
                name: o.name,
                channels: u16::try_from(o.channels).unwrap_or(u16::MAX),
                priority: 0,
            })
            .collect(),
        default: default_output(),
    })
}

impl System for DeviceOutputs {
    fn look(&mut self) -> Option<Look> {
        let mut seen = self.seen.lock().unwrap_or_else(PoisonError::into_inner);
        seen.take()
    }

    fn open(&self) -> Open {
        Arc::new(|ask| DeviceSink::open_id(&ask.id).map(|s| Box::new(s) as Box<dyn Sink>))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_engines_own_card_is_known_by_its_uid() {
        assert!(is_card("coreaudio:ParadisoCard_UID"));
        assert!(!is_card("coreaudio:BuiltInSpeakerDevice"));
        assert!(!is_card("ParadisoCard_UID"));
    }

    /// Whatever this computer has: listed without the card, and once told, told again only when
    /// something changed.
    #[test]
    fn the_outputs_are_looked_at_from_a_thread() {
        let mut outputs = DeviceOutputs::new();
        let began = std::time::Instant::now();
        while began.elapsed() < Duration::from_secs(3) {
            if let Some(look) = outputs.look() {
                assert!(look
                    .outputs
                    .iter()
                    .all(|o| o.channels > 0 && !is_card(&o.id)));
                assert!(outputs.look().is_none());
                return;
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        eprintln!("no sound output on this computer");
    }
}

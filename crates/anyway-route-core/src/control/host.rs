// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

//! Anyway Route's engine as a host of the device core's face (`anyway_control_face::Host`) and as
//! an engine (`EngineFacts`): the face reads the patch, the states and the engine's facts
//! through these, and asks for every edit as one `Change`, which the core applies and saves
//! before it answers. The face checks the input, the session's role and the hook before the core
//! sees a change; the core keeps its own rules (the patch's limits, a pinned patch) and answers
//! a refusal as the face's `Refused`.

use std::net::{Ipv4Addr, SocketAddr, SocketAddrV4};
use std::sync::{Arc, Mutex};

use anyway_control_face::numbers::{caps, clock_role};
use anyway_control_face::routes::RoutesFacts;
use anyway_control_face::wire::{
    AlertDetailsEntry, AlertEntry, CheckEntry, ClockEntry, ClockHeardEntry, ClockPointEntry,
    DanteBlocksEntry, DantePresenceEntry, EventEntry, FoundDeviceEntry, HealthEntry,
    LinkHealthEntry, OutputGroupEntry, PartEntry, ReasonEntry, ReportEntry, StreamSeenEntry,
    WireTime,
};
use anyway_control_face::{
    Applied, Change, ChangeSource, ClockSettings, ClockStatus, DeviceFacts, DeviceLimits,
    DeviceState as FaceDeviceState, EndpointId, EngineFacts, FaceObject, FaceTime,
    Fine as FaceFine, History, HostCell, Latency, MapEntry as FaceMap, NewSender,
    Notice as FaceNotice, Page, PortRef, Ports, ReceiverConfig, ReceiverStatus,
    Refused as FaceRefused, SecondPath, SendFine as FaceSendFine, SenderConfig, SenderStatus,
    StreamFacts, StreamRef,
};
use anyway_stream_proto::sdp::Sdp;

use super::{checks, dante, routes, sound};
use crate::core::outputs::OutputState;
use crate::core::{lock, Core, NewSend, Notice, Refused, Shared};
use crate::event_log::{LogEvent, EVENT_LOG_VERSION};
use crate::health::{identity_text, Alert, Grade};
use crate::history::face_time;
use crate::labels::LabelOf;
use crate::network::{ClockRole, ClockState, Timestamping};
use crate::patch::{
    ClockPin, MapEntry, PatchError, PathEntry, SendStream, Subscription, BACKUP_PRIORITY1,
    MAX_CHANNELS, MAX_SEND_CHANNELS, PRIMARY_PRIORITY1, SEND_PORT, SPEAKERS_BLOCK,
};
use crate::profile::Profile;
use crate::resolve::{Fine, Flags, State};
use crate::send_state::{SendFine, SendFlags, SendState};
use crate::words::part_entries;

pub use crate::core::ENGINE_CAPS;

mod edit;
mod engine;
mod entries;

pub use edit::*;
pub use entries::*;

/// What an engine keeps, in GetDeviceInfo; a subscription takes a stream of at most 64
/// channels, a send at most 8.
pub fn engine_limits(profile: Profile) -> DeviceLimits {
    DeviceLimits {
        max_senders: profile.sends() as u16,
        max_receivers: profile.subscriptions() as u16,
        max_channels_per_send: MAX_SEND_CHANNELS as u16,
        max_channels_per_receive: MAX_CHANNELS,
        history_size: crate::history::HISTORY_LEN as u16,
    }
}

/// The engine's priority2 as a computer's ordinary clock announces it (the device core's
/// defaults for an engine: priority1 250, priority2 128).
pub const ENGINE_PRIORITY2: u8 = 128;
/// An engine's priority1, when its clock has not said its own.
pub const ENGINE_PRIORITY1: u8 = 250;

/// A clock giving (now_ms, unix_ms): the engine's monotonic milliseconds and the wall clock.
pub type Clock = Arc<dyn Fn() -> (u64, u64) + Send + Sync>;

/// The core as the face holds it: the shared core and the engine's clock. The face calls the
/// core only through it, and never calls the device while inside it.
#[derive(Clone)]
pub struct CoreCell {
    pub core: Shared,
    pub clock: Clock,
}

impl HostCell for CoreCell {
    fn with<R>(&self, f: impl FnOnce(&mut dyn anyway_control_face::Host) -> R) -> R {
        let mut guard = lock(&self.core);
        let (now_ms, unix_ms) = (self.clock)();
        let mut host = EngineHost {
            core: &mut guard,
            now: face_time(now_ms, unix_ms),
        };
        f(&mut host)
    }
}

/// The core, with the time the face is called at.
pub(super) struct EngineHost<'a> {
    pub(super) core: &'a mut Core,
    now: FaceTime,
}

impl EngineHost<'_> {
    /// What one of this engine's texts says, by number.
    fn said(&self, text: &str) -> Vec<crate::words::Said> {
        if let Some(said) = self.core.history().said(text) {
            return said.to_vec();
        }
        let events = self.core.events().newest(usize::MAX);
        let mut events = events.filter(|e| e.kind.text() == text);
        if let Some(e) = events.next() {
            return e.kind.line().numbers();
        }
        let of_blocks = dante::texts(self.core);
        if let Some(line) = of_blocks.iter().find(|l| *l == text) {
            return line.numbers();
        }
        let mut states = self.core.face_device_states().iter();
        match states.any(|s| s.text == text) {
            true => crate::words::of_plain(text),
            false => Vec::new(),
        }
    }
}

impl anyway_control_face::Host for EngineHost<'_> {
    /// The engine takes only a unicast address (and its port) from a send's adaptation data:
    /// a send for the session that asks, to its own address (see [`edit`] and
    /// [`may_send_to`]). Any other text is not read, as before.
    fn takes_unicast_send_address(&self) -> bool {
        true
    }

    /// A send to a unicast address goes only to the asking session's own address
    /// ([`may_send_to`]).
    fn authorize(
        &self,
        src: &ChangeSource,
        change: &Change,
    ) -> Result<(), anyway_control_device::Refusal> {
        may_send_to(src, change)
    }

    /// The Label set on the object, kept by the core beside the patch file.
    fn object_label(&self, object: FaceObject) -> Option<String> {
        label_of(object)
            .and_then(|of| self.core.object_label(of))
            .map(str::to_string)
    }

    /// The OCP.1 port, the DNS-SD name announced and the interface served on, as the program
    /// told the core; before it has, no port and no interface.
    fn control_network(&self) -> anyway_control_face::ControlNetworkFacts {
        self.core.control_network().clone()
    }

    fn instance(&self) -> Option<[u8; 16]> {
        self.core.instance()
    }

    fn info(&self) -> DeviceFacts {
        let identity = self.core.identity();
        // A virtual card's ports are set over AES70 (AddPort, DeletePort); a hardware device's
        // are fixed.
        let settable = if self.core.patch().card.is_some() {
            1 << caps::SETTABLE_PORTS
        } else {
            0
        };
        DeviceFacts {
            aid: identity.aid,
            caps: identity.caps | settable,
            state: self.core.state_bits(),
            boot_counter: 0,
            restart_count: 0,
            uptime_s: self.now.mono_ms.saturating_sub(self.core.opened_ms()) / 1000,
            limits: engine_limits(self.core.patch().profile),
            updating: false,
        }
    }

    fn now(&self) -> FaceTime {
        self.now.clone()
    }

    fn name(&self) -> &str {
        &self.core.patch().name
    }

    fn device_role(&self) -> &str {
        &self.core.patch().location
    }

    fn receivers(&self, f: &mut dyn FnMut(EndpointId, &ReceiverConfig, Option<&ReceiverStatus>)) {
        for s in &self.core.patch().subscriptions {
            let status = self.core.state(s.id).map(receiver_status);
            f(EndpointId(s.id), &receiver_config(s), status.as_ref());
        }
    }

    fn senders(&self, f: &mut dyn FnMut(EndpointId, &SenderConfig, Option<&SenderStatus>)) {
        for s in &self.core.patch().sends {
            let status = self.core.send_state(s.id).map(sender_status);
            f(EndpointId(s.id), &sender_config(s), status.as_ref());
        }
    }

    fn ports(&self) -> Ports<'_> {
        // A virtual card's channels in use; the names past them are kept for routes on channels
        // removed, and are not ports.
        Ports {
            outputs: self.core.patch().active_outputs(),
            inputs: self.core.patch().active_inputs(),
        }
    }

    /// Those of the computer's other sound outputs, after the card's, by their own numbers.
    fn more_outputs(&self, f: &mut dyn FnMut(u16, &str)) {
        for (known, names) in self.core.listed_outputs() {
            for (number, name) in (known.first()..).zip(names) {
                f(number, name);
            }
        }
    }

    fn device_states(&self) -> &[FaceDeviceState] {
        self.core.face_device_states()
    }

    fn clock(&self) -> Option<ClockStatus> {
        let c = self.core.clock();
        Some(ClockStatus {
            entry: clock_entry(c),
            settings: clock_settings(c, self.core.clock_pin()),
        })
    }

    /// The delay of each send's input.
    fn latencies(&self, f: &mut dyn FnMut(EndpointId, Latency)) {
        sound::latencies(self.core, f);
    }

    fn takes_send_gaps(&self) -> bool {
        sound::TAKES_SEND_GAPS
    }

    fn moves_sends(&self) -> bool {
        sound::MOVES_SENDS
    }

    fn identifies(&self) -> Option<String> {
        sound::identifies(self.core)
    }

    fn checks(&self) -> Option<Vec<CheckEntry>> {
        checks::checks(self.core, self.now.mono_ms)
    }

    fn report(&self) -> Result<ReportEntry, FaceRefused> {
        checks::report(self.core)
    }

    fn routes(&self) -> Option<&dyn RoutesFacts> {
        Some(self)
    }

    fn stream_facts(&self, sdp: &str) -> Option<StreamFacts> {
        stream_facts(sdp)
    }

    fn apply(
        &mut self,
        now: FaceTime,
        src: &ChangeSource,
        change: Change,
    ) -> Result<Applied, FaceRefused> {
        self.now = now.clone();
        // Its history lines and events carry who made it.
        let mut why = None;
        let done = self.core.made_by(src.source(), |core| {
            edit(core, &now, change, src.grant.peer, &mut why)
        });
        self.core.why_refused = why;
        done
    }

    fn refusal(&mut self) -> Option<ReasonEntry> {
        self.core.why_refused.take()
    }

    fn text_details(&self, texts: &[String]) -> Option<Vec<Vec<PartEntry>>> {
        let parts = |t: &String| part_entries(&self.said(t));
        Some(texts.iter().map(parts).collect())
    }

    fn take_notices(&mut self, out: &mut Vec<FaceNotice>) {
        for n in self.core.take_notices() {
            let more: &[FaceNotice] = match n {
                Notice::Endpoints => &[FaceNotice::Endpoints],
                // A stream's own flag follows the sends.
                Notice::Sends => &[FaceNotice::Endpoints, FaceNotice::StreamsSeen],
                Notice::Status(_) | Notice::SendStatus(_) => &[FaceNotice::Status],
                Notice::Device => &[FaceNotice::DeviceStates],
                Notice::History(_) => &[FaceNotice::History],
                Notice::StreamsSeen => &[FaceNotice::StreamsSeen],
                Notice::Engines => &[FaceNotice::DevicesFound],
                Notice::Clock => &[FaceNotice::Clock],
                Notice::ClockGuards => &[FaceNotice::ClockGuards],
                Notice::Alerts => &[FaceNotice::Alerts],
                Notice::Event(_) => &[FaceNotice::Event],
                Notice::Ports => &[FaceNotice::Ports],
                Notice::Lines => &[FaceNotice::DanteLines],
                Notice::Sets => &[FaceNotice::Sets],
                Notice::Checks => &[FaceNotice::Checks],
            };
            for m in more {
                if !out.contains(m) {
                    out.push(*m);
                }
            }
        }
    }

    fn history(&self) -> &History {
        self.core.history().ring()
    }

    fn engine(&self) -> Option<&dyn EngineFacts> {
        Some(self)
    }
}

/// The core shared with its lock, as the tests and the program hold it.
pub fn cell(core: Shared, clock: Clock) -> CoreCell {
    CoreCell { core, clock }
}

/// For a host that is only the core (a test, say): the core behind a plain mutex.
pub type SharedCore = Arc<Mutex<Core>>;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::NewPatch;
    use crate::send_state::SendRules;
    use crate::store::Store;
    use anyway_control_face::SendAt;

    /// `edit` itself (the hook not asked) makes a send to a unicast address only to the
    /// asking session's own: the check where the send is made, not only in `may_send_to`.
    #[test]
    fn edit_makes_a_send_to_a_unicast_address_only_to_the_sessions_own() {
        let d = std::env::temp_dir().join(format!("anyway-route-host-edit-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        let mut core = Core::open_with(
            Store::at(d.join("patch.toml")),
            None,
            NewPatch {
                name: "Anyway Route test".into(),
                device: None,
                outputs: vec!["Out 1".into()],
                input_device: Some("Example Input".into()),
                inputs: vec!["In 1".into(), "In 2".into()],
                send_name: String::new(),
                card: None,
            },
            SendRules::default(),
            true,
            0,
            1_000,
        );
        let ask = |group: [u8; 4]| Change::AddSender {
            sender: NewSender {
                name: "Phone".into(),
                enabled: true,
                sources: vec![1],
            },
            at: SendAt {
                group: Some(Ipv4Addr::from(group)),
                port: Some(50_004),
                session: None,
            },
        };
        let now = FaceTime::mono(10);
        let phone: SocketAddr = "192.0.2.7:50123".parse().unwrap();
        let mapped: SocketAddr = "[::ffff:192.0.2.7]:50123".parse().unwrap();
        // Another host's address, no peer, refused; nothing made.
        assert_eq!(
            edit(&mut core, &now, ask([192, 0, 2, 8]), Some(phone), &mut None),
            Err(FaceRefused::NotImplemented)
        );
        assert_eq!(
            edit(&mut core, &now, ask([192, 0, 2, 7]), None, &mut None),
            Err(FaceRefused::NotImplemented)
        );
        assert!(core.patch().sends.is_empty());
        // Its own, as IPv4 or IPv4-mapped IPv6: made.
        assert!(matches!(
            edit(
                &mut core,
                &now,
                ask([192, 0, 2, 7]),
                Some(mapped),
                &mut None
            ),
            Ok(Applied::Endpoint(_))
        ));
        assert_eq!(core.patch().sends.len(), 1);
        let _ = std::fs::remove_dir_all(&d);
    }

    /// A history line, an event, a device state and a refusal each have their numbers; a text that
    /// is nobody's has none.
    #[test]
    fn every_kind_of_text_is_found_with_its_numbers() {
        use anyway_control_face::Host as _;
        let d = std::env::temp_dir().join(format!(
            "anyway-route-texts-host-edit-{}",
            std::process::id()
        ));
        let _ = std::fs::create_dir_all(&d);
        let mut core = Core::open_with(
            Store::at(d.join("patch.toml")),
            None,
            NewPatch {
                name: "Anyway Route test".into(),
                device: None,
                outputs: vec!["Out 1".into()],
                input_device: Some("Example Input".into()),
                inputs: vec!["In 1".into(), "In 2".into()],
                send_name: String::new(),
                card: None,
            },
            SendRules::default(),
            true,
            0,
            1_000,
        );
        core.say(1, 0, crate::entry!(Info, Engine, "receiving"));
        core.log(
            1,
            0,
            crate::event_log::Source::Engine,
            crate::event_log::Kind::EngineStopping,
        );
        let now = FaceTime::mono(0);
        let mut host = EngineHost {
            core: &mut core,
            now: now.clone(),
        };
        let texts = ["receiving", "engine stopping", "nobody said this"].map(String::from);
        let all = host.text_details(&texts).unwrap();
        assert_eq!(all.iter().map(Vec::len).collect::<Vec<_>>(), [1, 1, 0]);
        let none = Change::Remove(EndpointId(4_000_000));
        assert!(host.apply(now, &ChangeSource::device(), none).is_err());
        let why = host.refusal().unwrap();
        assert_eq!(why.text, "no subscription or send 4000000");
        assert!(host.refusal().is_none());
    }
}

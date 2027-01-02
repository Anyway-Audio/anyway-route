// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

//! The engine's checks of itself (AnywayDevice GetChecks): each says what was seen of it, and when. They
//! are made only of what the engine has been told anyway: nothing is sent, opened or waited for. What
//! nobody looked at is "not checked", with the reason, and never good: a controller makes "Ready" of
//! these.

use anyway_control_face::numbers::{check, check_result as is};
use anyway_control_face::wire::CheckEntry;

use super::{Core, Notice};
use crate::health::AlertKind;
use crate::network::{ClockRole, PtpCounts};
use crate::resolve::Fine;
use crate::store::Mode;
use crate::words::part_entries;

/// When each thing was last seen, in now_ms. A look that stops coming grows old, and a reader takes an
/// old one for "not checked".
#[derive(Default)]
pub(super) struct Looked {
    /// The engine's last pass.
    pass: u64,
    clock: Option<u64>,
    /// The Syncs and Announces from other clocks, as last counted, and when they last rose.
    ptp: u64,
    multicast: Option<u64>,
    cable: Option<u64>,
    /// Whether the sound card's thread went round.
    sound: Option<(u64, bool)>,
    /// The patch file was last written.
    saved: Option<u64>,
    /// What controllers were last told, without the ages.
    said: Vec<(u16, u8, String)>,
}

impl Looked {
    pub(super) fn clock(&mut self) {
        self.clock = Some(self.pass);
    }

    pub(super) fn cable(&mut self) {
        self.cable = Some(self.pass);
    }

    pub(super) fn saved(&mut self) {
        self.saved = Some(self.pass);
    }

    /// A count that fell is another clock's, just started: only a rise says that something came.
    pub(super) fn ptp(&mut self, now_ms: u64, counts: Option<&PtpCounts>) {
        let now = counts.map_or(0, |c| c.syncs.saturating_add(c.announces));
        if now > self.ptp {
            self.multicast = Some(now_ms);
        }
        self.ptp = now;
    }
}

impl Core {
    /// Whether the sound card's thread went round as the program saw it just now.
    pub fn sound_goes_round(&mut self, now_ms: u64, goes: bool) {
        self.looked.sound = Some((now_ms, goes));
    }

    /// Once a pass. Controllers are told when a result or a text changed.
    pub(super) fn look_at_checks(&mut self, now_ms: u64) {
        self.looked.pass = now_ms;
        let checks = self.checks(now_ms).into_iter();
        let now: Vec<_> = checks.map(|c| (c.kind, c.result, c.text)).collect();
        if now != self.looked.said {
            self.looked.said = now;
            self.notices.push(Notice::Checks);
        }
    }

    /// Every check there is, one of each kind, with its age at `now_ms`.
    pub fn checks(&self, now_ms: u64) -> Vec<CheckEntry> {
        let l = &self.looked;
        let one = |kind, (result, at, text): (u8, Option<u64>, String)| CheckEntry {
            kind,
            result,
            age: at.map_or(0, |at| {
                u32::try_from(now_ms.saturating_sub(at) / 1000).unwrap_or(u32::MAX)
            }),
            parts: part_entries(&crate::words::of_plain(&text)),
            text,
            ..CheckEntry::default()
        };
        vec![
            one(check::MULTICAST, self.multicast()),
            one(
                check::QUERIER,
                not("IGMP querier: not looked for. Check IGMP snooping on the switch"),
            ),
            one(check::CABLE, self.cable()),
            one(check::CLOCK, self.clock_runs()),
            one(check::SOUND, self.sound()),
            one(check::FILES, self.files()),
            one(check::DISCOVERY, self.discovery(l.pass)),
            one(check::MESSAGE, self.message(l.pass)),
        ]
    }

    fn stands(&self, kind: AlertKind) -> bool {
        self.health.alerts().iter().any(|a| a.kind == kind)
    }

    /// PTP goes to a group as the audio does, and a switch keeps both from a port alike. Streams are
    /// no proof here: one from this computer arrives with no cable at all.
    fn multicast(&self) -> Seen {
        match self.looked.multicast {
            Some(at) => (is::GOOD, Some(at), "Multicast: PTP received".into()),
            None => not("Multicast: no PTP from another device received yet"),
        }
    }

    fn cable(&self) -> Seen {
        let at = self.looked.cable;
        let Some(i) = self
            .control_network
            .interfaces
            .first()
            .filter(|_| at.is_some())
        else {
            return not("Cable: network interface not read");
        };
        let mbits = i.speed_bps / 1_000_000;
        if i.wireless {
            return (is::WARN, at, "Network: Wi-Fi. Use a cable".into());
        }
        match (i.link_up, mbits) {
            (false, _) => (is::FAIL, at, "Cable: no link. Check cable and switch".into()),
            (_, 0) => not("Cable: speed not known"),
            (_, 1..1000) => {
                let text = format!("Cable: {mbits} Mbit/s. Use a port and cable of 1 Gbit/s");
                (is::WARN, at, text)
            }
            // The kind asks for energy saving too, which nothing here reads: half a look is not good.
            _ => (
                is::NOT_CHECKED,
                at,
                format!("Cable: {mbits} Mbit/s; energy saving (EEE) not read. Switch it off at the switch"),
            ),
        }
    }

    fn clock_runs(&self) -> Seen {
        let Some(at) = self.looked.clock else {
            return not("PTP clock: not read yet");
        };
        let (result, text) = match (self.clock.role, self.clock.locked) {
            (ClockRole::Leading, _) => (is::GOOD, "PTP clock: leader"),
            (ClockRole::Following, true) => (is::GOOD, "PTP clock: locked to the leader"),
            (ClockRole::Following, false) => (
                is::FAIL,
                "PTP clock: not locked. Check the leader and the network",
            ),
            (ClockRole::Alone, _) => (
                is::WARN,
                "PTP clock: free-running, no leader. Check the clock settings",
            ),
            (ClockRole::None, _) => (is::NOT_CHECKED, "PTP clock: none runs"),
        };
        (result, Some(at), text.into())
    }

    fn sound(&self) -> Seen {
        let (at, goes) = self.looked.sound.unzip();
        let away = |s: &crate::patch::Subscription| {
            let state = self.states.get(&s.id);
            s.enabled && state.is_some_and(|s| s.fine == Fine::NoOutputDevice)
        };
        if self.patch.subscriptions.iter().any(away) {
            let text = "Sound output: no device. Connect or choose one";
            return (is::FAIL, Some(self.looked.pass), text.into());
        }
        let still = "Sound card: stands still. Check the sound device";
        if self.stands(AlertKind::SoundGivenUp) {
            return (is::FAIL, Some(self.looked.pass), still.into());
        }
        match goes {
            Some(false) => (is::FAIL, at, still.into()),
            Some(true) => (is::GOOD, at, "Sound card: runs".into()),
            // Its thread is seen only while something plays, and never on a card opened directly.
            None => not("Sound card: not known whether it runs"),
        }
    }

    fn files(&self) -> Seen {
        let pass = Some(self.looked.pass);
        let bad = [
            AlertKind::PatchNotSaved,
            AlertKind::PatchUnreadable,
            AlertKind::LinesFile,
        ];
        if self.save_failing || bad.into_iter().any(|k| self.stands(k)) {
            let text = "Patch file: not saved. Check the disk and the file's rights";
            return (is::FAIL, pass, text.into());
        }
        match (self.store.store_mode(), self.looked.saved) {
            (Mode::ReadOnly, _) => {
                let text = "Patch file: read-only. Changes are lost at a restart";
                (is::WARN, pass, text.into())
            }
            // Chosen at the start, and no change is taken that could be lost.
            (Mode::Pinned, _) => (is::GOOD, pass, "Patch file: pinned".into()),
            (_, Some(at)) => (is::GOOD, Some(at), "Patch file: saved".into()),
            _ => not("Patch file: no save since the start"),
        }
    }

    fn discovery(&self, pass: u64) -> Seen {
        if self.stands(AlertKind::KeysNotAnnounced) {
            let text = "Discovery: this device is not announced. Check the network";
            return (is::WARN, Some(pass), text.into());
        }
        // Those found leave the list by themselves when they are announced no more.
        match self.engines.is_empty() {
            false => (is::GOOD, Some(pass), "Discovery: devices found".into()),
            true => not("Discovery: no other device found"),
        }
    }

    fn message(&self, pass: u64) -> Seen {
        match self.patch.message {
            None => (is::GOOD, Some(pass), "Message address: none set".into()),
            Some(_) => not("Message address: not tried"),
        }
    }
}

/// A result, when it was seen, and what it says: whole, with what to do.
type Seen = (u8, Option<u64>, String);

fn not(why: &str) -> Seen {
    (is::NOT_CHECKED, None, why.into())
}

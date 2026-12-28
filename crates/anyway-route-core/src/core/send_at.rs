// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

//! A send's address chosen by a person: a group, a port or both. Its session and name stay; receivers lose
//! it for a moment and follow it by name.

use std::net::Ipv4Addr;

use anyway_control_face::adaptation::{sendable_group, sendable_port};

use super::{Core, Refused};
use crate::event_log::RouteChange;
use crate::patch::PatchError;

/// Why an address is not taken.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AddressTaken {
    /// No send may go there, or one of this engine's sends or Dante lines does.
    Ours,
    /// Another device announces a stream there.
    Announced,
}

impl Core {
    /// Sends `id` to `group` and `port` (None: as it is). Refused, changing nothing, where nothing may be
    /// sent, where a send or line of this engine is, and where another device announces a stream.
    pub fn set_send_address(
        &mut self,
        now_ms: u64,
        unix_ms: u64,
        id: u32,
        group: Option<Ipv4Addr>,
        port: Option<u16>,
    ) -> Result<Result<(), AddressTaken>, Refused> {
        let send = self.patch.send(id).ok_or(PatchError::UnknownId(id))?;
        // A send to a unicast address goes where its session asked.
        if send.is_unicast() {
            return Err(PatchError::BadGroup(send.group).into());
        }
        let (group, port) = (group.unwrap_or(send.group), port.unwrap_or(send.port));
        if (group, port) == (send.group, send.port) {
            return Ok(Ok(()));
        }
        let ours = self.patch.sends.iter().filter(|o| o.id != id);
        let ours = ours.map(|o| o.group).any(|g| g == group);
        if !sendable_group(group)
            || !sendable_port(port)
            || ours
            || self.line_groups().contains(&group)
        {
            return Ok(Err(AddressTaken::Ours));
        }
        let own: Vec<u64> = self.patch.sends.iter().map(|s| s.session_id).collect();
        let announced = self.sends.announcements().iter();
        let mut others = announced.filter(|a| !own.contains(&a.session_id));
        if others.any(|a| a.group == group) {
            return Ok(Err(AddressTaken::Announced));
        }
        let what = (id, RouteChange::AddressSet);
        self.edit_send(now_ms, unix_ms, what, |s| (s.group, s.port) = (group, port))?;
        Ok(Ok(()))
    }
}

// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! Who may change the device: the seam where access levels plug in.
//!
//! Every call that changes what any controller sees asks `Access` first, with the session the
//! request came on, before its input is checked, and answers the refusal without touching
//! the host: on the transport object AddEndpoint, DeleteEndpoint, ApplyEndpointCommand,
//! SetEndpointUserLabel, SetEndpointChannelMap, SetEndpointAdaptationData and
//! ResetEndpointCounterSet (the offsets are shared); on the extension RepickSendGroup; on the
//! device manager every setter (name, role, user inventory code, enabled, message, logging).
//! Reads are not asked.
//!
//! Locks: aes70-device runs the lock methods (LockTotal, LockReadOnly, Unlock) itself, before
//! any object is called, with no hook to ask. The device manager, the subscription manager and
//! the root block are always built not lockable (aes70-device has made them lockable since
//! 0.1.0-alpha.6; Cielo keeps alpha.5's behaviour, so no controller can lock the whole device).
//! An `Access` that does not allow locks (`allows_locks`, false unless said) has every object
//! of the face made not lockable when the face is built, and no session can lock another out.
//! Objects a host adds after `build_with` must be made not lockable by it
//! (`Device::set_lockable`). Cielo's engine uses `Open`, which refuses nothing and leaves the
//! engine's own objects lockable.
//!
//! The trait is expected to grow: it is told only the session, not the object or the edit,
//! which is enough for "may this session write" but not for finer levels.
//!
//! Not settled here: Primo Mobile's access levels and its peer filter are being reviewed on
//! their own branch. Once they land, an `Access` answers from the session's level (a read-only
//! session refused with the status Primo answers); the card service's subnet filter closes a
//! connection at accept, before any session exists, and is not this seam.

use aes70_device::model::OcaStatus;
use aes70_device::SessionId;

pub trait Access: Send + Sync {
    /// Ok if the session may make an edit; else the status to answer. `None` is a request that
    /// came on no session (the device itself).
    fn edit(&self, session: Option<SessionId>) -> Result<(), OcaStatus>;

    /// Whether the face's objects may be locked. False: they are built not lockable.
    fn allows_locks(&self) -> bool {
        false
    }
}

/// Every session may edit: Cielo's rule ("anyone who can reach the port can patch").
#[derive(Clone, Copy, Debug, Default)]
pub struct Open;

impl Access for Open {
    fn edit(&self, _session: Option<SessionId>) -> Result<(), OcaStatus> {
        Ok(())
    }

    fn allows_locks(&self) -> bool {
        true
    }
}

// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! Who may change the device: the seam where access levels plug in.
//!
//! Every edit the face makes for a controller (endpoints, their maps, labels, adaptation data
//! and commands; the device name; a send's re-pick) asks its `Access` first, with the session
//! the request came on, and answers the refusal without touching the host. Reads are not
//! asked. Cielo's engine uses `Open`, which refuses nothing, as before.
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
}

/// Every session may edit: Cielo's rule ("anyone who can reach the port can patch").
#[derive(Clone, Copy, Debug, Default)]
pub struct Open;

impl Access for Open {
    fn edit(&self, _session: Option<SessionId>) -> Result<(), OcaStatus> {
        Ok(())
    }
}

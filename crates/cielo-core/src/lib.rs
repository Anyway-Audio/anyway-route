// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! Cielo's core: the patch, the patch file, the event history, the resolver and the AES70 face.
//! Nothing here depends on a particular operating system: the face serves over TCP with aes70-net (on tokio),
//! which builds for the desktop and mobile systems alike.

pub mod control;
pub mod core;
pub mod dropouts;
pub mod history;
pub mod ident;
pub mod patch;
pub mod resolve;
pub mod send_state;
pub mod store;

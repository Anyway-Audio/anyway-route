// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

//! What the engine knows of the network beyond its patch, for a controller that draws the whole
//! network from one engine (the routing page): the other AES70 devices it finds by DNS-SD. See
//! docs/aes70.md, "What the engine sees on the network".

/// At most this many devices found are kept (anyway-control-discovery's `TableLimits::default`).
pub const MAX_ENGINES: usize = 256;

/// One AES70 device found by DNS-SD: where a controller reaches it. DNS-SD does not say which is
/// an Anyway Route engine; a controller tells them by the device manager's model.
#[derive(Clone, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
pub struct FoundEngine {
    /// Its DNS-SD instance name (its device name; numbered after a conflict).
    pub name: String,
    /// `ws://a.b.c.d:port/path`, from its `_ocaws._tcp` service; empty when it offers none.
    pub ws_url: String,
    /// `a.b.c.d:port`, from its `_oca._tcp` service; empty when it offers none.
    pub address: String,
}

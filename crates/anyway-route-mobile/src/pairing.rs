// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

//! An engine's pairing code ([`anyway_route_app::pairing`]), for Swift.

pub use anyway_route_app::pairing::EngineCode;

/// What a code says.
#[uniffi::remote(Record)]
pub struct EngineCode {
    /// The engine's name ("" when the code gives none).
    pub name: String,
    /// Its addresses in the code's order, as devices are keyed (`192.0.2.10:65000`,
    /// `[2001:db8::1]:65000`), each once.
    pub addresses: Vec<String>,
}

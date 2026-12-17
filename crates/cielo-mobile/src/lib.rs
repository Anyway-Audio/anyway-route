// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

//! Anyway Route on phones: the core the iOS and Android apps call.
//!
//! This crate is a scaffold. The design it follows:
//!
//! - The phone receives first; sending from the phone is a later stage.
//! - Streams are packet-timed only. The phone never starts PTP and never sends PTP packets.
//! - The API mirrors cielo's `Host` trait: subscriptions that are added, enabled, mapped and
//!   removed, plus states, counters, history, outputs and the listen address.
//! - Stats and the session log use cielo's own model, so phone runs compare with hardware runs.
//! - The apps live in `apps/ios` and `apps/android` and call this crate through generated
//!   bindings; the binding tool is decided when the API lands.

#[cfg(test)]
mod tests {
    #[test]
    fn crate_builds() {}
}

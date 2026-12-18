// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

//! Anyway Route on phones: the core the iOS and Android apps call.
//!
//! This crate is a scaffold. The design it follows:
//!
//! - The phone receives first; sending from the phone is a later stage.
//! - The MVP is unicast only: no multicast discovery (no SAP, no mDNS browsing) and no PTP.
//! - Streams are packet-timed only. The phone never starts PTP and never sends PTP packets.
//!   The planned mechanism is a `PtpPolicy::Never` runner option plus a cargo feature that
//!   compiles PTP out of the mobile build. `PtpPolicy` does not exist in `anyway-stream` or
//!   `anyway-route-core` yet; it lands with the first real change.
//! - The API mirrors `anyway-route-core`'s `Host` trait: subscriptions that are added, enabled, mapped and
//!   removed, plus states, counters, history, outputs and the listen address.
//! - Stats and the session log use Anyway Route's own model, so phone runs compare with hardware runs.
//! - The apps live in `apps/ios` and `apps/android` and call this crate through generated
//!   bindings; the binding tool is decided when the API lands.

#[cfg(test)]
mod tests {
    #[test]
    fn crate_builds() {}
}

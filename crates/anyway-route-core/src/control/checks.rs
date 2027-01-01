// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

//! What the engine says of its own health over AES70: its checks, its report, and the PTP clocks it
//! heard. Only the checks are done yet (`core/checks.rs`). These are called with the core held: they answer what is known,
//! and start nothing.

use anyway_control_face::wire::{CheckEntry, ClockHeardEntry, ReportEntry};
use anyway_control_face::{Page, Refused as FaceRefused};

use crate::core::Core;

/// The checks, one of each kind, with their ages at `now_ms`.
pub(super) fn checks(core: &Core, now_ms: u64) -> Option<Vec<CheckEntry>> {
    Some(core.checks(now_ms))
}

/// The report, blanked.
pub(super) fn report(_core: &Core) -> Result<ReportEntry, FaceRefused> {
    Err(FaceRefused::NotImplemented)
}

/// The clocks heard, `count` of them from `start` on; `None`: not implemented.
pub(super) fn clocks_heard(
    _core: &Core,
    _start: u32,
    _count: u16,
    _out: &mut Vec<ClockHeardEntry>,
) -> Option<Page> {
    None
}

// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

//! What a program needs to give its report over AES70 (AnywayDevice GetReport).

use std::sync::Arc;

pub use anyway_control_device::model::OcaLongBlob;
pub use anyway_control_face::wire::{ReportCodeEntry, ReportEntry, FORMAT};
pub use anyway_control_face::Refused;

/// Gives the report. It is asked with the core held, so it only answers what is there, and has a new
/// one made elsewhere; [`Refused::NotYet`] until that is there.
pub type Reports = Arc<dyn Fn() -> Result<ReportEntry, Refused> + Send + Sync>;

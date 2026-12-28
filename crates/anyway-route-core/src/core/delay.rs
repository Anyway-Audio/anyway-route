// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

//! The delay a person chose for a received stream, and a send's address and gaps, in the core. Not
//! written yet: `control/sound.rs` answers NotImplemented. The patch keeps all of them
//! (`Subscription::delay_us`, 0 in `SendStream::sources`: `patch/delay.rs`, `patch/send.rs`), and a
//! send with a gap waits (`send_state.rs`).

// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

//! Takes and recalls of a set in the core: whom each line's source is (by device ID and uid, then
//! origin and session, then a name that only one has), all or nothing, one save, the last answers and
//! the Undos kept. Not written yet: `control/routes.rs` answers NotImplemented. What there is to build
//! on: `Core::take_map` and `Core::take_routes` (`core.rs`), `Patch::with_map` and `with_routes`
//! (`patch/take.rs`), and the file of a set (`sets.rs`).

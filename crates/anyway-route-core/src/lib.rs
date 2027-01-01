// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

//! Anyway Route's core: the patch, the patch file, the event history, the resolver and the AES70 face.
//! Nothing here depends on a particular operating system: the face serves over TCP with anyway-control-net (on tokio),
//! which builds for the desktop and mobile systems alike.
//!
//! Feature `engine` (on by default) holds the face ([`control`]) and the tokio and
//! anyway-control-net it serves on. Without it the crate builds for `wasm32-unknown-unknown`:
//! the routing page runs [`view`] in its WebAssembly module.

// An output that is full or that nobody reads must neither end the engine nor hold it.
#![cfg_attr(not(test), deny(clippy::print_stdout, clippy::print_stderr))]

#[cfg(feature = "engine")]
pub mod control;
pub mod core;
pub mod dante;
pub mod dropouts;
pub mod event_log;
pub mod guards;
pub mod health;
pub mod history;
pub mod ident;
pub mod join;
pub mod labels;
pub mod levels;
pub mod line;
pub mod metrics;
pub mod network;
pub mod nmos;
pub mod patch;
pub mod place;
pub mod profile;
pub mod reach;
pub mod read;
pub mod replace;
pub mod report;
pub mod resolve;
pub mod running;
#[cfg(test)]
mod seeds;
pub mod send_state;
pub mod sets;
pub mod speakers;
pub mod store;
pub mod system;
pub mod unit;
pub mod versions;
pub mod view;
pub mod words;

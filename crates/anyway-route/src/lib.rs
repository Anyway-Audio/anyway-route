// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

//! Anyway Route's engine: the sessions that receive the patched streams and the sound device they play
//! on, the sessions that send the patch's sends from the input device, and the thread that keeps
//! them in step with the core.

// An output that is full or that nobody reads must neither end the engine nor hold it.
#![cfg_attr(not(test), deny(clippy::print_stdout, clippy::print_stderr))]

pub use anyway_route_core as core;

pub mod alsa_quiet;
pub mod backoff;
pub mod boot;
pub mod card;
pub mod deaf;
pub mod declick;
#[cfg(any(target_os = "macos", windows))]
pub mod device_outputs;
pub mod discover;
pub mod engine;
pub mod hear;
mod input_gaps;
mod join;
pub mod levels;
mod line_relays;
pub mod listen;
pub mod listing;
pub mod log;
#[cfg(target_os = "macos")]
pub mod mac_card;
pub mod mixer_front;
pub mod outputs;
pub mod peers;
#[cfg(all(target_os = "linux", feature = "pipewire"))]
pub mod pipewire_card;
#[cfg(all(target_os = "linux", feature = "pipewire"))]
pub mod pipewire_outputs;
pub mod places;
pub mod ptp_watch;
mod reread;
pub mod runner;
pub mod send_runner;
#[cfg(test)]
mod sim;
pub mod sink;
pub mod source;

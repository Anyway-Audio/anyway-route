// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! Cielo's engine: the sessions that receive the patched streams and the sound device they play
//! on, the sessions that send the patch's sends from the input device, and the thread that keeps
//! them in step with the core.

pub use cielo_core as core;

pub mod discover;
pub mod engine;
pub mod runner;
pub mod send_runner;
pub mod sink;
pub mod source;

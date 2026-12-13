// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! Cielo's engine: the sessions that receive the patched streams, the sound device they play
//! on, and the thread that keeps both in step with the core.

pub use cielo_core as core;

pub mod engine;
pub mod runner;
pub mod sink;

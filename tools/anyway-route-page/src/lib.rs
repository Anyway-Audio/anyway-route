// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

//! The routing page's WebAssembly module (`page/`, built by `scripts/page.sh`): anyway-control-web's
//! controller core with its JavaScript exports (the class `Engine`), and anyway-route-core's
//! routing model (`route`: the matrix, plans, channel states, trace, tree and lock), which the
//! page runs in place of JavaScript copies. A crate of its own so that the workspace's lock file
//! fixes the version of anyway-control-web and of wasm-bindgen the module is built with.

pub use anyway_control_web::*;

pub mod answers;
pub mod dante_source;
pub mod input;
mod out;
pub mod paste;
pub mod peer;
pub mod ready;
pub mod route;
pub mod sets;
pub mod updates;
pub mod words;

#[cfg(test)]
mod tests;

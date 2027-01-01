// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

//! The one core of the Anyway apps, on iPhone, Mac, Windows and Linux: finding and watching
//! engines, what the screens say, in which words, states and order, and what a press does. A
//! shell (Swift through `anyway-route-mobile`'s UniFFI layer, a desktop window) draws it and
//! holds no rule of its own. No type of a shell's toolkit is in it.
//!
//! - The routing model is anyway-route-core's `view` (shared with every controller): mirrors
//!   in, rows and picks out; a pick in, the AES70 calls the routing page makes out.
//! - [`control`]: the AES70 mirrors (OCP.1 over TCP) and the writes.
//! - [`route_view`]: the screens, as JSON; [`take`]: the screen's lock, with what waits for TAKE.
//! - [`watch`], [`history`], [`awake`], [`words`]: what is told of the engines and when, what
//!   is kept of it, when nothing was watched, and the words for all of it. For every app: no
//!   feature, no thread, no toolkit.
//! - [`alerts`]: whether the app may notify, and what the window says of it.
//! - [`links`], [`page_life`]: which links lead out of an engine's page, and what is said while
//!   there is none in the window.
//! - **Where a new screen's data goes.** What it shows is worked out from the mirrors in
//!   anyway-route-core's `view`, as rows and words that say nothing of a toolkit (the clocks are
//!   there: `view::clocks`), with the feature `phone` around what the routing page does not
//!   show: the page's size has a limit. Reading more from a device is a part of
//!   [`control`]'s read, kept in its `Device`. [`route_view`] gives the screen out as one JSON
//!   from one snapshot, and anyway-route-mobile only passes that on. What changes many times a
//!   second (levels) is no part of the snapshot, or every change would draw the matrix anew: it
//!   has a reading of its own ([`levels`]). Its sentences are `app_*` in `words/`.
//! - Feature `desktop`: `desktop::App`, the desktop app's one object.
//! - Feature `listen` (the phone): `phone::MobileCore`, the phone's one object; `listen`,
//!   Route's engine playing Listen L and R, packet-timed, never on PTP; `streams`, SAP heard
//!   on the phone's interface. Without the feature no audio engine is built in.

pub mod alerts;
pub mod api;
pub mod awake;
pub mod control;
#[cfg(feature = "desktop")]
pub mod desktop;
pub mod files;
pub mod history;
pub mod known;
pub mod levels;
mod line;
pub mod links;
#[cfg(feature = "listen")]
pub mod listen;
pub mod listen_life;
#[cfg(feature = "listen")]
pub mod listen_timing;
pub mod local_time;
pub mod page_life;
pub mod pairing;
#[cfg(feature = "listen")]
pub mod phone;
#[cfg(feature = "listen")]
pub mod phone_send;
pub mod report;
pub mod route_view;
pub mod search;
pub mod sets;
pub mod stream_cache;
#[cfg(feature = "listen")]
pub mod streams;
pub mod take;
mod talk;
pub mod used;
pub mod watch;
pub mod words;

pub use anyway_route_core::view;
pub use api::*;
#[cfg(feature = "listen")]
pub use phone::*;
pub use route_view::{lock_default, RouteView};

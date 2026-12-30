// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

//! Dante output blocks: streams the engine sends for Dante receivers in AES67 mode. A line is made
//! for one receiver, with an address and a session that never change; a person subscribes the
//! receiver to it once, in Dante Controller, and from then on chooses on Route's page what each of
//! its channels carries. The engine receives that source and sends it on, network to network.
//!
//! A line carries only the source a person chose for the channel. While that is missing, or it
//! cannot be told whose the audio is, the channel is silent: nothing else is ever sent in its
//! place. And what the receiver does with the line is never known: a state says "sending" and
//! "not reported", never that the receiver plays.
//!
//! - [`document`]: the lines and what they carry, one document for all the computers of a system.
//! - [`store`]: the file it is kept in, beside the patch file.
//! - [`line`](mod@line): what a line's channels carry now, and what is seen of its receiver.

pub mod document;
pub mod line;
pub mod peers;
pub mod place;
pub mod store;

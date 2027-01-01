// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

//! A Dante device to be received, in steps, for the page: in the module's second part. What is done is
//! the core's word ([`anyway_route_core::view::dante_source`]).

use anyway_route_core::view::dante_source::{steps, text};
use wasm_bindgen::prelude::*;

use crate::route::RouteView;

#[wasm_bindgen]
impl RouteView {
    /// [`text`] of the steps for the Dante device at address `host`; "" where none was found.
    #[wasm_bindgen(js_name = danteSource)]
    pub fn dante_source(&self, host: &str) -> String {
        match &self.matrix {
            Ok(m) => steps(m, &self.devices, host).map_or(String::new(), |s| text(&s)),
            Err(_) => String::new(),
        }
    }
}

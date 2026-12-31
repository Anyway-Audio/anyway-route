// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

//! The saved sets for the page: in the module's second part. What they say and do is the core's
//! ([`anyway_route_core::view::sets::panel`]), as it is in the apps.

use wasm_bindgen::prelude::*;

use crate::route::{Lock, RouteView};

#[wasm_bindgen]
impl Lock {
    /// [`anyway_route_core::view::sets::panel::Panel::bytes`]
    #[wasm_bindgen(js_name = setsBytes)]
    pub fn sets_bytes(&mut self, what: &str, of: &str, bytes: &[u8]) -> Vec<u8> {
        self.sets.bytes(what, of, bytes)
    }

    /// [`anyway_route_core::view::sets::panel::Panel::say`]
    pub fn sets(&mut self, what: &str, view: &RouteView, arg: &str) -> String {
        let now = match &view.matrix {
            Ok(m) => Ok((m, view.devices.as_slice())),
            Err(why) => Err(why.as_str()),
        };
        self.sets.say(what, &mut self.take, now, arg)
    }
}

// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

//! A stream's description (SDP) pasted, for the page: in the module's second part. It is read by the
//! core ([`anyway_route_core::view::paste`]).

use anyway_route_core::view::{paste, Call};
use wasm_bindgen::prelude::*;

/// What `text` becomes on engine `peer`: `{ops, said}`, or `{error}`.
#[wasm_bindgen(js_name = pastePlan)]
pub fn paste_plan(peer: &str, text: &str) -> String {
    crate::route::with_peer(peer, |d| match paste::pasted(d, text) {
        Err(why) => crate::route::plan_value(&Err(why)),
        Ok((endpoint, said)) => {
            let mut plan = crate::route::plan_value(&Ok(vec![Call::Add { endpoint }]));
            plan["said"] = said.into();
            plan
        }
    })
}

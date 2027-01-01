// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

//! The newest version and the order of updating, for the page: in the module's second part. The
//! words are the core's ([`anyway_route_core::view::updates`]).

use anyway_route_core::view::blocks::dante_out;
use anyway_route_core::view::updates::{updates, Computer, SEEN, SWITCH};
use serde_json::json;
use wasm_bindgen::prelude::*;

use crate::route::RouteView;

impl RouteView {
    /// `facts`: of each engine that gave them, its key and the facts, `\u{1f}` between and
    /// `\u{1e}` after.
    pub(crate) fn updates_json(&self, home: &str, today: u32, facts: &str) -> String {
        let chain = dante_out(&self.devices, home).chain;
        let facts_of = |key: &str| {
            let mut all = facts.split('\u{1e}');
            all.find_map(|f| f.strip_prefix(key)?.strip_prefix('\u{1f}'))
        };
        let mut all: Vec<Computer> = Vec::new();
        for d in self.devices.iter().filter(|d| d.engine == Some(true)) {
            let aid = d
                .info
                .as_ref()
                .map(|i| anyway_route_core::ident::hex(&i.aid));
            let at = chain
                .iter()
                .position(|c| aid.as_ref() == Some(&c.device_id));
            let computer = Computer {
                name: d.shown_name(),
                model: d.model.clone(),
                version: d.version.clone(),
                chain: at.map_or(0, |at| at as u32 + 1),
                facts: facts_of(&d.id).unwrap_or_default().into(),
                live: d.reachable,
            };
            if d.id == home {
                all.insert(0, computer);
            } else {
                all.push(computer);
            }
        }
        let u = updates(&all, today);
        let steps: Vec<_> = u
            .steps
            .iter()
            .map(|s| json!([s.name, s.runs, s.command, s.note]))
            .collect();
        json!({ "on": u.on, "label": SWITCH, "title": SEEN, "said": u.said, "out": u.out, "newest": u.newest, "order": u.order, "steps": steps })
            .to_string()
    }
}

#[wasm_bindgen]
impl RouteView {
    /// [`anyway_route_core::view::updates::Updates`], for a page of engine `home`. `today`: days
    /// since 1970-01-01.
    pub fn updates(&self, home: &str, today: u32, facts: &str) -> String {
        self.updates_json(home, today, facts)
    }
}

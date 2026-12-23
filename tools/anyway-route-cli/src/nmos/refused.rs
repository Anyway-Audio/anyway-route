// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

//! What the NMOS registry refuses of the engine (IS-04 "Node Encounters HTTP 400"), in words: an
//! alert while it does, and a line in the history. The registrar says what is refused as it
//! happens; what is refused now is kept here, since a refused entry is not seen by the
//! controllers of that registry and nothing else says so.

use std::collections::{BTreeMap, BTreeSet};

use anyway_route::core::nmos::model::api::NodeResources;
use anyway_route::core::nmos::model::Uuid;

/// The most entries named; how many more there are is said.
pub const MAX_NAMED: usize = 3;
/// The most characters of a name.
const MAX_NAME: usize = 64;

/// What the registry was sent and refused, or took, since the engine last registered afresh.
#[derive(Debug, Default)]
pub struct Refused {
    /// Its address, as last heard.
    registry: String,
    refused: BTreeMap<Uuid, u16>,
    taken: BTreeSet<Uuid>,
}

/// How a person knows an entry: `send Stage left`. The node and the device are the engine.
fn name_of(r: &NodeResources, id: Uuid) -> Option<(u8, String)> {
    let label = |l: &str| l.chars().take(MAX_NAME).collect::<String>();
    if r.node.core.id == id || r.devices.iter().any(|d| d.core.id == id) {
        return Some((0, "this engine".into()));
    }
    if let Some(s) = r.senders.iter().find(|s| s.core.id == id) {
        return Some((1, format!("send {}", label(&s.core.label))));
    }
    if let Some(s) = r.receivers.iter().find(|s| s.core.id == id) {
        return Some((2, format!("receiver {}", label(&s.core.label))));
    }
    if let Some(s) = r.sources.iter().find(|s| s.core.id == id) {
        return Some((3, format!("source {}", label(&s.core.label))));
    }
    let f = r.flows.iter().find(|f| f.core.id == id)?;
    Some((4, format!("flow {}", label(&f.core.label))))
}

/// What controllers have of `many` entries, `older` of which the registry holds as they were.
fn seen(many: usize, older: usize) -> &'static str {
    match (many, older) {
        (1, 0) => "Controllers there do not see it.",
        (1, _) => "Controllers there see it as it was before.",
        (_, 0) => "Controllers there do not see them.",
        (m, o) if m == o => "Controllers there see them as they were before.",
        _ => "Controllers there do not see them, or see them as they were before.",
    }
}

const WHY: &str = "The registry's own log says why.";

impl Refused {
    /// The registry took entry `id`.
    pub fn took(&mut self, id: Uuid) {
        self.refused.remove(&id);
        self.taken.insert(id);
    }

    /// The registry at `registry` refused entry `id`. The line for the history; none when it is
    /// no entry of the engine any more, or one below the device when that is refused itself.
    pub fn refuse(
        &mut self,
        r: &NodeResources,
        registry: &str,
        id: Uuid,
        status: u16,
    ) -> Option<String> {
        let (_, name) = name_of(r, id)?;
        self.registry = registry.to_string();
        let below = name != "this engine" && self.engine(r).is_some();
        self.refused.insert(id, status);
        let seen = seen(1, usize::from(self.taken.contains(&id)));
        (!below).then(|| {
            format!(
                "NMOS: the registry {registry} refuses {name} ({status}). {seen} {WHY} It is sent again when it changes"
            )
        })
    }

    /// The registry has forgotten all of it, or is another: everything is sent afresh.
    pub fn afresh(&mut self) {
        self.refused.clear();
        self.taken.clear();
    }

    /// The node or the device, if it is refused, and the status.
    fn engine(&self, r: &NodeResources) -> Option<(Uuid, u16)> {
        let all = std::iter::once(r.node.core.id).chain(r.devices.iter().map(|d| d.core.id));
        all.filter_map(|id| Some((id, *self.refused.get(&id)?)))
            .next()
    }

    /// The alert's words, after `NMOS: `; none while nothing is refused.
    pub fn alert(&self, r: &NodeResources) -> Option<String> {
        let registry = &self.registry;
        if let Some((id, status)) = self.engine(r) {
            let seen = seen(1, usize::from(self.taken.contains(&id)));
            return Some(format!(
                "the registry {registry} refuses this engine ({status}). {seen} {WHY}"
            ));
        }
        let mut names: Vec<((u8, String), Uuid)> = self
            .refused
            .keys()
            .filter_map(|id| Some((name_of(r, *id)?, *id)))
            .collect();
        names.sort();
        let many = names.len();
        if many == 0 {
            return None;
        }
        let older = names.iter().filter(|(_, id)| self.taken.contains(id));
        let seen = seen(many, older.count());
        let statuses: BTreeSet<u16> = names.iter().map(|(_, id)| self.refused[id]).collect();
        let statuses: Vec<String> = statuses.iter().map(u16::to_string).collect();
        let named: Vec<&str> = names
            .iter()
            .take(MAX_NAMED)
            .map(|((_, name), _)| name.as_str())
            .collect();
        let more = match many.saturating_sub(MAX_NAMED) {
            0 => String::new(),
            n => format!(" and {n} more"),
        };
        let all = 1
            + r.devices.len()
            + r.sources.len()
            + r.flows.len()
            + r.senders.len()
            + r.receivers.len();
        Some(format!(
            "the registry {registry} refuses {many} of {all} entries: {}{more} ({}). {seen} {WHY}",
            named.join(", "),
            statuses.join(", ")
        ))
    }
}

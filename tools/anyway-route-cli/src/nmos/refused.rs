// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

//! What the NMOS registry refuses of the engine (IS-04 "Node Encounters HTTP 400"), in words: an
//! alert while it does, and a line in the history. The registrar says what is refused as it
//! happens; what is refused now is kept here, since a refused entry is not seen by the
//! controllers of that registry and nothing else says so.

use std::collections::{BTreeMap, BTreeSet};
use std::time::{Duration, Instant};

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
    /// The line last said of each entry refused.
    said: BTreeMap<Uuid, String>,
}

/// How a person knows an entry: `send Stage left`. The node and the device are the engine.
pub fn name_of(r: &NodeResources, id: Uuid) -> Option<(u8, String)> {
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
        self.said.remove(&id);
        self.taken.insert(id);
    }

    /// Lets go of what is no entry of the engine any more.
    pub fn keep(&mut self, r: &NodeResources) {
        let is = |id: &Uuid| name_of(r, *id).is_some();
        self.refused.retain(|id, _| is(id));
        self.said.retain(|id, _| is(id));
        self.taken.retain(is);
    }

    /// The registry at `registry` refused entry `id`. The line for the history; none when it is
    /// no entry of the engine any more, or one below the device when that is refused itself, or
    /// with `again` (the registry was sent everything once more) when the line would be the last
    /// one again.
    pub fn refuse(
        &mut self,
        r: &NodeResources,
        registry: &str,
        (id, status): (Uuid, u16),
        again: bool,
    ) -> Option<String> {
        let (_, name) = name_of(r, id)?;
        self.registry = registry.to_string();
        let below = name != "this engine" && self.engine(r).is_some();
        self.refused.insert(id, status);
        let seen = seen(1, usize::from(self.taken.contains(&id)));
        let line = format!(
            "NMOS: the registry {registry} refuses {name} ({status}). {seen} {WHY} It is sent again when it changes"
        );
        if below || (again && self.said.get(&id) == Some(&line)) {
            return None;
        }
        self.said.insert(id, line.clone());
        Some(line)
    }

    /// The registry has forgotten all of it, or is another: everything is sent afresh. What was
    /// last said stays, to know it again.
    pub fn afresh(&mut self) {
        self.refused.clear();
        self.taken.clear();
    }

    /// How many IDs are kept.
    #[cfg(test)]
    pub fn kept(&self) -> usize {
        let all = self.refused.keys().chain(self.said.keys());
        all.chain(&self.taken).collect::<BTreeSet<_>>().len()
    }

    /// The node or the device, if it is refused, and the status.
    fn engine(&self, r: &NodeResources) -> Option<(Uuid, u16)> {
        let all = std::iter::once(r.node.core.id).chain(r.devices.iter().map(|d| d.core.id));
        all.filter_map(|id| Some((id, *self.refused.get(&id)?)))
            .next()
    }

    /// The alert's words, after `NMOS: `; none while nothing is refused. `in_use`: the address
    /// of the registry the engine is registered with now. After a failover it may be another,
    /// one that still held the engine: what was refused is not sent there as it is.
    pub fn alert(&self, r: &NodeResources, in_use: Option<&str>) -> Option<String> {
        let words = self.words(r)?;
        let entries = self.refused.keys().filter(|id| name_of(r, **id).is_some());
        let it = match entries.count() > 1 && self.engine(r).is_none() {
            true => "them",
            false => "it",
        };
        Some(match in_use.filter(|now| *now != self.registry) {
            Some(now) => format!(
                "{words} The engine is registered with {now} now, and has not sent {it} there either."
            ),
            None => words,
        })
    }

    fn words(&self, r: &NodeResources) -> Option<String> {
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

/// How soon a registry forgets the engine again for that to be the same trouble going on.
const ROUND: Duration = Duration::from_secs(120);
/// How often a line says that it goes on.
pub const ROUNDS_EVERY: Duration = Duration::from_secs(600);

/// A registry that forgets the engine at every heartbeat (or holds it at another version each
/// time) is sent everything again and again: said once, then counted.
#[derive(Debug, Default)]
pub struct Rounds(Option<Going>);

#[derive(Debug)]
struct Going {
    registry: String,
    /// When the last round began.
    last: Instant,
    /// When a line was last said, and the rounds since.
    said: Instant,
    untold: u32,
    /// More than one round.
    again: bool,
}

impl Going {
    fn count(&mut self) -> Option<String> {
        let n = std::mem::take(&mut self.untold);
        (n > 0).then(|| {
            let s = if n == 1 { "" } else { "s" };
            let registry = &self.registry;
            format!("NMOS: the registry {registry} had to be sent everything {n} more time{s}")
        })
    }
}

impl Rounds {
    /// A round begins at `registry`, and `line` says so. What to say of it.
    pub fn begin(&mut self, now: Instant, registry: &str, line: String) -> Vec<String> {
        if let Some(g) = &mut self.0 {
            let soon = now.saturating_duration_since(g.last) <= ROUND;
            if g.registry == registry && soon {
                (g.last, g.again) = (now, true);
                g.untold += 1;
                if now.saturating_duration_since(g.said) < ROUNDS_EVERY {
                    return Vec::new();
                }
                g.said = now;
                return g.count().into_iter().collect();
            }
        }
        let rest = self.end();
        self.0 = Some(Going {
            registry: registry.to_string(),
            last: now,
            said: now,
            untold: 0,
            again: false,
        });
        rest.into_iter().chain([line]).collect()
    }

    /// Whether everything is being sent once more: what goes with that has been said.
    pub fn again(&self) -> bool {
        self.0.as_ref().is_some_and(|g| g.again)
    }

    /// Whether the rounds are this registry's.
    pub fn at(&self, registry: &str) -> bool {
        self.0.as_ref().is_some_and(|g| g.registry == registry)
    }

    /// When none began for a while they are over: how many there were, if that is untold.
    pub fn idle(&mut self, now: Instant) -> Option<String> {
        let g = self.0.as_ref()?;
        if now.saturating_duration_since(g.last) <= ROUND {
            return None;
        }
        self.end()
    }

    /// Something else happened, so every line is said from here on. The rounds untold.
    pub fn end(&mut self) -> Option<String> {
        self.0.take()?.count()
    }
}

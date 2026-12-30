// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

//! Version 1 of the document, as 0.1.0-beta.8 wrote it: Dante lines, each for one receiver, and one
//! delay for the system. Read only: each line becomes a block of version 2 with everything a
//! receiver was subscribed to unchanged (`uid`, and so the SSRC; number, session, origin, group,
//! port, channels) and what it carried, its counts and its marks. What a block has that a line had
//! not is the same on every computer that reads the same file: the name ([`MigratedName`]), empty
//! labels, the chain's delay, the chain's first computer as its home, and the blocks' order by number.
//! So two engines that read one file meet as one.

use std::collections::{BTreeMap, BTreeSet};
use std::net::Ipv4Addr;

use serde::Deserialize;

use super::{
    line_name, name_key, Chain, Changes, Computer, Document, Id, Line, MigratedName, Order, Past,
    ReadError, Receiver, Route, DOCUMENT_VERSION, MAX_NAME_BYTES,
};

#[derive(Debug, Deserialize)]
pub(crate) struct V1Document {
    pub system: Id,
    #[serde(default)]
    pub own_id: Option<Id>,
    #[serde(default)]
    pub last_number: u16,
    pub chain: V1Chain,
    #[serde(default, rename = "line")]
    pub lines: Vec<V1Line>,
    #[serde(default)]
    pub gone: Vec<Id>,
    #[serde(default)]
    pub kept_chains: Vec<V1Chain>,
    #[serde(default)]
    pub kept_lines: Vec<V1Line>,
}

#[derive(Debug, Deserialize)]
pub(crate) struct V1Chain {
    pub rules: u32,
    pub delay_ms: u16,
    pub computers: Vec<V1Computer>,
    pub changes: Changes,
    pub by: Id,
    pub past: Past,
}

#[derive(Debug, Deserialize)]
pub(crate) struct V1Computer {
    pub id: Id,
    pub name: String,
}

#[derive(Debug, Deserialize)]
pub(crate) struct V1Line {
    pub uid: Id,
    pub number: u16,
    pub session_id: u64,
    pub origin: Ipv4Addr,
    pub group: Ipv4Addr,
    pub port: u16,
    pub channels: u16,
    pub changes: Changes,
    pub by: Id,
    pub past: Past,
    #[serde(default)]
    pub confirmed: u64,
    pub receiver: V1Receiver,
    #[serde(default, rename = "route")]
    pub routes: Vec<Route>,
}

#[derive(Debug, Deserialize)]
pub(crate) struct V1Receiver {
    #[allow(dead_code)]
    pub device: Id,
    pub name: String,
}

/// The text's version 1 shape, unchecked.
pub(crate) fn shape(text: &str) -> Result<V1Document, ReadError> {
    toml::from_str(text).map_err(|e| ReadError::Syntax(e.message().to_string()))
}

/// The document of version 2 that a version 1 text becomes, its blocks named by `name`. Not yet
/// checked or settled: [`Document::parse`] does both, as for a text of version 2.
pub fn read(text: &str, name: MigratedName) -> Result<Document, ReadError> {
    let old = shape(text)?;
    let names = names(&old.lines, name);
    let delay_ms = old.chain.delay_ms;
    let home = old.chain.computers.first().map_or(old.chain.by, |c| c.id);
    let block = |l: V1Line| {
        let name = names.get(&l.uid).cloned();
        Line {
            name: name.unwrap_or_else(|| line_name(l.number)),
            labels: vec![String::new(); usize::from(l.channels)],
            delay_ms,
            home,
            uid: l.uid,
            number: l.number,
            session_id: l.session_id,
            origin: l.origin,
            group: l.group,
            port: l.port,
            channels: l.channels,
            changes: l.changes,
            by: l.by,
            past: l.past,
            confirmed: l.confirmed,
            set_up: None,
            receiver: Receiver::default(),
            routes: l.routes,
        }
    };
    let mut by_number: Vec<(u16, Id)> = old.lines.iter().map(|l| (l.number, l.uid)).collect();
    by_number.sort_unstable();
    let mut order = Order {
        blocks: by_number.into_iter().map(|(_, uid)| uid).collect(),
        rebalance: 0,
        scope: None,
        changes: Changes::from([(old.chain.by, 1)]),
        by: old.chain.by,
        past: Past::default(),
    };
    order.mark();
    Ok(Document {
        version: DOCUMENT_VERSION,
        system: old.system,
        own_id: old.own_id,
        last_number: old.last_number,
        chain: chain(old.chain),
        order,
        lines: old.lines.into_iter().map(block).collect(),
        gone: old.gone,
        kept_chains: old.kept_chains.into_iter().map(chain).collect(),
        kept_orders: Vec::new(),
        kept_lines: old.kept_lines.into_iter().map(block).collect(),
    })
}

fn chain(c: V1Chain) -> Chain {
    let computers = c.computers.into_iter().map(|c| Computer {
        id: c.id,
        name: c.name,
        ..Computer::default()
    });
    Chain {
        rules: c.rules,
        delay_ms: c.delay_ms,
        computers: computers.collect(),
        changes: c.changes,
        by: c.by,
        past: c.past,
    }
}

/// Each line's block name, by `uid`: in the order of their numbers, the second of two alike
/// (by [`name_key`]) with " 2" after it, the third " 3".
fn names(lines: &[V1Line], how: MigratedName) -> BTreeMap<Id, String> {
    let mut lines: Vec<&V1Line> = lines.iter().collect();
    lines.sort_unstable_by_key(|l| (l.number, l.uid));
    let mut taken = BTreeSet::new();
    let mut out = BTreeMap::new();
    for l in lines {
        let base = match how {
            MigratedName::LineName => line_name(l.number),
            MigratedName::Receiver => {
                let name = cut(l.receiver.name.trim(), MAX_NAME_BYTES).trim_end();
                Some(name.to_string()).filter(|n| !n.is_empty())
            }
            .unwrap_or_else(|| line_name(l.number)),
        };
        let mut name = base.clone();
        for k in 2.. {
            if !taken.contains(&name_key(&name)) {
                break;
            }
            let more = format!(" {k}");
            name = format!(
                "{}{more}",
                cut(&base, MAX_NAME_BYTES - more.len()).trim_end()
            );
        }
        taken.insert(name_key(&name));
        out.insert(l.uid, name);
    }
    out
}

/// At most `bytes` of `text`, whole characters.
fn cut(text: &str, bytes: usize) -> &str {
    let mut end = bytes.min(text.len());
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    &text[..end]
}

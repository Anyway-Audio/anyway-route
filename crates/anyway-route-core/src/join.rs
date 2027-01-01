// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

//! Two networks joined by this computer, which has a port in each: what is kept of it
//! ([`document`]), what is said of it ([`words`]), what a person orders, and the facts a controller
//! reads. The work is the engine's (`anyway-route`, `join`); the core only holds the desk where the
//! orders lie and the facts are put.
//!
//! Off until a person joins two networks: with no file and no order nothing runs, and the desk is empty.
//! (docs/networks-file.md)

use std::collections::VecDeque;
use std::path::PathBuf;

use serde::{Deserialize, Serialize};

use crate::dante::document::Id;

pub mod document;
pub mod words;

use document::{Document, Loaded};

/// The most orders that wait.
const ORDERS: usize = 16;
/// The longest order read, in bytes.
const ORDER_BYTES: usize = 4096;
/// The longest name of a network, in characters.
pub const NAME_CHARS: usize = 32;

/// What a person orders. One is answered by [`Facts::said`], under its number.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(tag = "do", rename_all = "snake_case", deny_unknown_fields)]
pub enum Order {
    /// Which ports of this computer could be joined.
    Ports,
    /// Listens in the network at this port: who leads, which streams there are.
    Look {
        port: String,
    },
    /// Listens no more.
    Cancel,
    /// Joins the network looked at.
    Join {
        home: String,
        other: String,
        /// A person is asked before the other network's time jumps again.
        ask: bool,
        /// The jump shown was none, or up to 1 ms.
        #[serde(default)]
        small: bool,
    },
    End,
    /// Yes to the question of this number.
    Yes {
        question: u64,
    },
    /// Brings a stream of the other network home, from channel `first` on.
    Carry {
        key: String,
        #[serde(default = "one")]
        first: u16,
    },
    Drop {
        uid: String,
    },
    /// The device that sends the stream now is the right one.
    Right {
        uid: String,
    },
}

fn one() -> u16 {
    1
}

/// An order with the number its answer is given under.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Numbered {
    pub n: u32,
    pub order: Order,
}

/// Reads an order's text: `{"n": 7, "do": "look", "port": "192.0.2.10"}`.
pub fn read_order(text: &str) -> Result<Numbered, String> {
    if text.len() > ORDER_BYTES {
        return Err("the order is too long".into());
    }
    let mut value: serde_json::Value =
        serde_json::from_str(text).map_err(|e| format!("the order does not read: {e}"))?;
    let n = value.as_object_mut().and_then(|o| o.remove("n"));
    let n = n.and_then(|n| u32::try_from(n.as_u64()?).ok());
    let n = n.ok_or("the order has no number")?;
    let order =
        serde_json::from_value(value).map_err(|e| format!("the order does not read: {e}"))?;
    Ok(Numbered { n, order })
}

/// A name a person gives a network, as it is kept.
pub fn network_name(name: &str) -> Result<String, String> {
    let name = name.trim();
    if name.is_empty() {
        return Err("a network needs a name".into());
    }
    if name.chars().count() > NAME_CHARS {
        return Err(format!("a name has at most {NAME_CHARS} characters"));
    }
    if name.chars().any(char::is_control) {
        return Err("a name has no control characters".into());
    }
    Ok(name.to_string())
}

/// One line of a table: what it is about, and the fact.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
pub struct Row {
    pub label: String,
    pub text: String,
    /// Something is wrong.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub bad: bool,
}

impl Row {
    pub fn new(label: &str, text: impl Into<String>) -> Row {
        Row {
            label: label.into(),
            text: text.into(),
            bad: false,
        }
    }

    pub fn bad(label: &str, text: impl Into<String>, bad: bool) -> Row {
        Row {
            bad,
            ..Row::new(label, text)
        }
    }
}

/// A port of this computer beside the one the engine is on.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Port {
    pub address: String,
    pub name: String,
    pub subnet: String,
    /// Why it cannot be joined; empty: it can.
    pub why: String,
}

/// What the look found.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct LookFacts {
    pub port: String,
    /// It has listened for long enough.
    pub done: bool,
    /// Label, this network, the other one.
    pub both: Vec<(String, String, String)>,
    /// What a join does.
    pub then: Vec<Row>,
    /// Why it cannot be joined; empty: it can.
    pub why: String,
    /// The clock at home that has to be made the primary one first, by its PTP identity.
    pub make_primary: String,
    /// The other network's time moves by 1 ms at most.
    pub small: bool,
    /// The names it had, when it was joined before.
    pub home: String,
    pub other: String,
}

/// The join as it is.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct JoinFacts {
    pub home: String,
    pub other: String,
    pub rows: Vec<Row>,
    pub asks: Option<AskFacts>,
    /// The clock at home that has to be made the primary one, by its PTP identity.
    pub make_primary: String,
    /// Whose time the other network has now, by its PTP identity; empty: not home's.
    pub leader: String,
    /// How good it is there: "within 1 ms"; empty: not known.
    pub accuracy: String,
    /// The devices known there.
    pub devices: usize,
    /// The port there: its name and address.
    pub port: String,
    pub fault: Option<Fault>,
}

/// What is wrong with a join, for an alert of its own each.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum FaultKind {
    /// No cable, or no port, in the other network.
    Cable,
    /// Another clock leads there.
    Clock,
    /// The time from home is not given there.
    Time,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Fault {
    pub kind: FaultKind,
    /// In a few words, after the network's name: "no cable".
    pub text: String,
    /// What the alert says after the network's name.
    #[serde(skip)]
    pub detail: String,
    /// Since when, in ms since 1970.
    pub since_ms: u64,
}

/// A question that waits for a person.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct AskFacts {
    pub question: u64,
    pub text: String,
    /// What the button says.
    pub yes: String,
}

/// A stream of the other network.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct StreamFacts {
    pub key: String,
    pub name: String,
    pub from: String,
    pub channels: u16,
    /// Why it cannot be brought over; empty: it can.
    pub why: String,
}

/// A stream brought over.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct CrossingFacts {
    pub uid: String,
    pub name: String,
    /// The stream it is, by [`StreamFacts::key`]; empty while it is not there.
    pub key: String,
    pub first: u16,
    pub channels: u16,
    pub group: String,
    /// What it is called in the other network, and the device that sends it there: its name where one is
    /// known, and its address.
    pub stream: String,
    pub device: String,
    pub from: String,
    pub text: String,
    pub bad: bool,
    /// Another device sends under the name: a person may say that it is right.
    pub other_device: bool,
}

/// How the last order ended.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Said {
    pub n: u32,
    pub ok: bool,
    pub text: String,
}

/// What a controller reads, as JSON. Fields are only ever added.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
pub struct Facts {
    /// Why this computer cannot join networks; empty: it can.
    pub why: String,
    pub computer: String,
    pub ports: Vec<Port>,
    pub look: Option<LookFacts>,
    pub join: Option<JoinFacts>,
    pub streams: Vec<StreamFacts>,
    /// How many more there are than are listed.
    pub more: usize,
    pub crossings: Vec<CrossingFacts>,
    /// The most that can be brought over.
    pub most: usize,
    pub said: Option<Said>,
}

/// The longest facts, in bytes: an OCA string holds 65,535 characters.
const FACTS_BYTES: usize = 60_000;

impl Facts {
    /// The text, with as many streams as it has room for.
    pub fn to_text(&self) -> String {
        let text = |f: &Facts| serde_json::to_string(f).unwrap_or_default();
        let whole = text(self);
        if whole.len() <= FACTS_BYTES {
            return whole;
        }
        let mut less = self.clone();
        while text(&less).len() > FACTS_BYTES && !less.streams.is_empty() {
            let n = less.streams.len() / 2;
            less.more += less.streams.len() - n;
            less.streams.truncate(n);
        }
        text(&less)
    }
}

/// Where the orders lie and the facts are put, between the face and the engine.
#[derive(Debug, Default)]
pub struct Desk {
    /// The folder of the patch file, and whether it may be written; None: no program gave one (a phone,
    /// a test), and nothing can be joined.
    dir: Option<PathBuf>,
    /// Why nothing can be joined here.
    why: String,
    own: Option<Id>,
    document: Option<Document>,
    orders: VecDeque<Numbered>,
    facts: String,
}

impl Desk {
    /// Opens it: `dir` is the folder of the patch file, `own` this device's ID. What is to be said of the
    /// file, if anything. With no file there, nothing runs until a person orders something.
    pub fn open(&mut self, dir: PathBuf, own: [u8; 16], writes: bool) -> Option<String> {
        let own = Id(own);
        self.own = Some(own);
        if !writes {
            self.refuse("The files of this engine are fixed".into());
        }
        let said = match document::load(&dir) {
            Loaded::None => None,
            Loaded::Document(d) if d.own_id != own => Some(
                "networks.toml is another computer's (a copied folder): no networks are joined"
                    .into(),
            ),
            Loaded::Document(d) => {
                self.document = Some(*d);
                None
            }
            Loaded::LeftAlone(why) => {
                let why = format!("networks.toml is left alone: {why}");
                self.refuse(why.clone());
                Some(why)
            }
        };
        self.dir = Some(dir);
        said
    }

    /// Nothing can be joined, and why.
    pub fn refuse(&mut self, why: String) {
        self.why = why;
        let facts = Facts {
            why: self.why.clone(),
            ..Facts::default()
        };
        self.facts = facts.to_text();
    }

    /// Whether the engine has something to do for it: a join that is kept, or an order.
    pub fn is_wanted(&self) -> bool {
        self.why.is_empty() && self.dir.is_some() && (self.is_joined() || !self.orders.is_empty())
    }

    /// Whether two networks are joined, so that the clock has to run.
    pub fn is_joined(&self) -> bool {
        self.why.is_empty() && self.document.as_ref().is_some_and(Document::is_on)
    }

    /// What is kept: the folder, this device's ID, and the document.
    pub fn kept(&self) -> Option<(PathBuf, Id, Option<Document>)> {
        Some((self.dir.clone()?, self.own?, self.document.clone()))
    }

    pub fn set_document(&mut self, document: Option<Document>) {
        self.document = document;
    }

    /// An order's text from a controller. One that does not read is answered at once.
    pub fn order(&mut self, text: &str) {
        let refused = |n: u32, text: String| Facts {
            why: self.why.clone(),
            said: Some(Said { n, ok: false, text }),
            ..Facts::default()
        };
        match read_order(text) {
            Ok(order) if !self.why.is_empty() || self.dir.is_none() => {
                let why = match self.why.as_str() {
                    "" => "Networks cannot be joined by this program",
                    why => why,
                };
                self.facts = refused(order.n, why.to_string()).to_text();
            }
            Ok(order) if self.orders.len() < ORDERS => self.orders.push_back(order),
            // A full desk, or no order: the running facts are not touched, and nobody waits for a number.
            _ => {}
        }
    }

    pub fn take_orders(&mut self) -> Vec<Numbered> {
        self.orders.drain(..).collect()
    }

    pub fn set_facts(&mut self, facts: &Facts) {
        self.facts = facts.to_text();
    }

    /// What a controller reads; empty: nothing was asked yet.
    pub fn facts(&self) -> &str {
        &self.facts
    }
}

#[cfg(test)]
mod tests;

// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

//! `networks.toml`, beside the patch file: the networks this computer knows, the join of two of them, and
//! the streams that are brought over (docs/networks-file.md).
//!
//! It is written so that more can come later (a second computer that stands by, several joins) with the
//! same file: every network, join and stream has a random ID, and the join names its computers in a list.
//! This version carries out one join, by this computer, through a port of its own, with the time going
//! from home to the other network. A file that holds anything else is left alone, and nothing is joined.

use std::collections::BTreeSet;
use std::io;
use std::net::Ipv4Addr;
use std::path::Path;

use serde::{Deserialize, Serialize};

use crate::dante::document::Id;
use crate::sets::read_most;
use crate::store::{
    aside, check_checksum, checksum_line, second_name, sync_folder, with_suffix, write_whole,
    CHECKSUM_PREFIX,
};

/// The file, in the folder of the patch file.
pub const NETWORKS_FILE: &str = "networks.toml";
const VERSION: u32 = 1;
const MAX_FILE_BYTES: usize = 1 << 20;
/// The channels brought over as one stream.
pub const MOST_CHANNELS: u16 = 8;
/// How long after its timestamp a sample leaves again.
pub const SHIFT_MS: u32 = 8;
/// The networks kept: one that was joined once is known again.
const NETWORKS: usize = 16;
/// The streams kept, those of networks not joined now among them.
const CROSSINGS: usize = 64;

/// What was seen of a network, by which it is known again: clocks by their PTP identities.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Seen {
    pub leaders: Vec<String>,
    pub devices: Vec<String>,
    pub replaced: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Network {
    pub uid: Id,
    pub name: String,
    /// A hint, never the identity.
    pub subnet: String,
    pub seen: Seen,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Join {
    pub uid: Id,
    /// Where the time comes from, and the streams go to.
    pub home: Id,
    pub other: Id,
    /// The interface in the other network, and the address it had: hints, as the subnet.
    pub port: String,
    pub address: Ipv4Addr,
    /// A person is asked before the other network's time jumps.
    pub ask: bool,
    /// Off: a person ended it. What was brought over rests until the same two are joined again.
    pub on: bool,
    /// This computer's name, for the list of those that may join the two.
    pub computer: String,
}

/// A stream of the other network that is sent again at home. Its identity never changes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Crossing {
    pub uid: Id,
    /// The networks it comes from and goes to.
    pub from: Id,
    pub to: Id,
    /// What it is called at home.
    pub name: String,
    /// The stream: its name, and the address and session of its description.
    pub stream: String,
    pub source: Ipv4Addr,
    pub source_session: u64,
    /// Its first channel here, from 1, and how many.
    pub first: u16,
    pub channels: u16,
    pub session_id: u64,
    pub origin: Ipv4Addr,
    pub group: Ipv4Addr,
    pub port: u16,
    pub ssrc: u32,
    /// The name of the device that sends it, as last known.
    pub device: String,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Document {
    /// The computer whose file it is: a copied folder joins nothing.
    pub own_id: Id,
    pub networks: Vec<Network>,
    pub join: Option<Join>,
    pub crossings: Vec<Crossing>,
}

/// What the file gave.
#[derive(Debug)]
pub enum Loaded {
    None,
    Document(Box<Document>),
    /// It is not to be written over, and nothing is joined: why.
    LeftAlone(String),
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Text {
    version: u32,
    own_id: String,
    #[serde(default)]
    network: Vec<NetworkText>,
    #[serde(default)]
    join: Vec<JoinText>,
    #[serde(default)]
    crossing: Vec<CrossingText>,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct NetworkText {
    uid: String,
    name: String,
    subnet: String,
    #[serde(default)]
    seen: Seen,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct JoinText {
    uid: String,
    networks: [String; 2],
    time_from: String,
    comes_back: String,
    kind: String,
    on: bool,
    computer: Vec<ComputerText>,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct ComputerText {
    id: String,
    name: String,
    port: String,
    address: Ipv4Addr,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct CrossingText {
    uid: String,
    from: String,
    to: String,
    name: String,
    stream: String,
    source: Ipv4Addr,
    source_session: u64,
    first: u16,
    channels: u16,
    shift_ms: u32,
    session_id: u64,
    origin: Ipv4Addr,
    group: Ipv4Addr,
    port: u16,
    ssrc: u32,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    device: String,
}

/// Why a file does not give a document.
#[derive(Debug, PartialEq, Eq)]
pub enum Unread {
    Damaged(String),
    /// Sound, and more than this version carries out.
    Newer(String),
}

impl Document {
    pub fn network(&self, uid: Id) -> Option<&Network> {
        self.networks.iter().find(|n| n.uid == uid)
    }

    pub fn network_mut(&mut self, uid: Id) -> Option<&mut Network> {
        self.networks.iter_mut().find(|n| n.uid == uid)
    }

    /// Whether two networks are joined.
    pub fn is_on(&self) -> bool {
        self.join.as_ref().is_some_and(|j| j.on)
    }

    /// What is brought over in the join that is on.
    pub fn carried(&self) -> impl Iterator<Item = &Crossing> {
        let on = self.join.as_ref().filter(|j| j.on);
        let pair = on.map(|j| (j.other, j.home));
        let all = self.crossings.iter();
        all.filter(move |c| pair == Some((c.from, c.to)))
    }

    /// Joins `home` to `other`, in place of the join there was. None of `seen` is a name of more than one.
    pub fn set_join(&mut self, join: Join, networks: [Network; 2]) {
        for n in networks {
            match self.networks.iter_mut().find(|o| o.uid == n.uid) {
                Some(old) => *old = n,
                None => self.networks.push(n),
            }
        }
        while self.networks.len() > NETWORKS {
            let mut old = self.networks.iter();
            let old = old.position(|n| n.uid != join.home && n.uid != join.other);
            let Some(old) = old else { break };
            let gone = self.networks.remove(old).uid;
            self.crossings.retain(|c| c.from != gone && c.to != gone);
        }
        self.join = Some(join);
    }

    /// Keeps a stream; false: there are too many.
    pub fn add(&mut self, crossing: Crossing) -> bool {
        if self.crossings.len() >= CROSSINGS {
            return false;
        }
        self.crossings.push(crossing);
        true
    }

    pub fn to_text(&self) -> Result<String, String> {
        let network = |n: &Network| NetworkText {
            uid: n.uid.to_string(),
            name: n.name.clone(),
            subnet: n.subnet.clone(),
            seen: n.seen.clone(),
        };
        let join = |j: &Join| JoinText {
            uid: j.uid.to_string(),
            networks: [j.home.to_string(), j.other.to_string()],
            time_from: j.home.to_string(),
            comes_back: if j.ask { "ask" } else { "itself" }.into(),
            kind: "port".into(),
            on: j.on,
            computer: vec![ComputerText {
                id: self.own_id.to_string(),
                name: j.computer.clone(),
                port: j.port.clone(),
                address: j.address,
            }],
        };
        let crossing = |c: &Crossing| CrossingText {
            uid: c.uid.to_string(),
            from: c.from.to_string(),
            to: c.to.to_string(),
            name: c.name.clone(),
            stream: c.stream.clone(),
            source: c.source,
            source_session: c.source_session,
            first: c.first,
            channels: c.channels,
            shift_ms: SHIFT_MS,
            session_id: c.session_id,
            origin: c.origin,
            group: c.group,
            port: c.port,
            ssrc: c.ssrc,
            device: c.device.clone(),
        };
        let text = Text {
            version: VERSION,
            own_id: self.own_id.to_string(),
            network: self.networks.iter().map(network).collect(),
            join: self.join.iter().map(join).collect(),
            crossing: self.crossings.iter().map(crossing).collect(),
        };
        let mut text = toml::to_string(&text).map_err(|e| e.to_string())?;
        text.push_str(&checksum_line(&text));
        Ok(text)
    }

    /// Reads the file's text, its checksum line too: an address changed by a damaged disk would be
    /// another stream's.
    pub fn parse(text: &str) -> Result<Document, Unread> {
        #[derive(Deserialize)]
        struct VersionOnly {
            version: u32,
        }
        let damaged = |why: &str| Unread::Damaged(why.to_string());
        let last = text.lines().last();
        if !last.is_some_and(|l| l.starts_with(CHECKSUM_PREFIX)) {
            return Err(damaged("it has no checksum line: it was cut short"));
        }
        check_checksum(text).map_err(Unread::Damaged)?;
        let e = |e: toml::de::Error| Unread::Damaged(e.message().to_string());
        let VersionOnly { version } = toml::from_str(text).map_err(e)?;
        if version > VERSION {
            let why = format!("it is version {version}, of a newer Anyway Route");
            return Err(Unread::Newer(why));
        }
        // Sound by its checksum: what this version does not know is a later one's.
        let t: Text = toml::from_str(text).map_err(|e| Unread::Newer(e.message().to_string()))?;
        t.read()
    }
}

impl Text {
    fn read(self) -> Result<Document, Unread> {
        let damaged = |why: &str| Unread::Damaged(why.to_string());
        let newer = |why: &str| Unread::Newer(why.to_string());
        let id = |text: &str| {
            let id = Id::parse(text).filter(|i| *i != Id::default());
            id.ok_or_else(|| damaged("an ID is not one"))
        };
        let own_id = id(&self.own_id)?;
        let networks = self.network.into_iter().map(|n| {
            Ok(Network {
                uid: id(&n.uid)?,
                name: n.name,
                subnet: n.subnet,
                seen: n.seen,
            })
        });
        let networks = networks.collect::<Result<Vec<Network>, Unread>>()?;
        let known: BTreeSet<Id> = networks.iter().map(|n| n.uid).collect();
        if known.len() != networks.len() {
            return Err(damaged("two networks have one ID"));
        }
        if self.join.len() > 1 {
            return Err(newer("it joins more than two networks"));
        }
        let mut join = None;
        for j in self.join {
            let (home, other) = (id(&j.networks[0])?, id(&j.networks[1])?);
            if home == other || !known.contains(&home) || !known.contains(&other) {
                return Err(damaged("the networks joined are not two that it has"));
            }
            if j.kind != "port" {
                return Err(newer("the networks are joined by other means than a port"));
            }
            if id(&j.time_from)? != home {
                return Err(newer("the time comes from the other network"));
            }
            let ask = match j.comes_back.as_str() {
                "itself" => false,
                "ask" => true,
                _ => return Err(newer("comes_back is neither \"itself\" nor \"ask\"")),
            };
            let [ref c] = j.computer[..] else {
                return Err(newer("not one computer joins the networks"));
            };
            if id(&c.id)? != own_id {
                return Err(newer("another computer joins the networks"));
            }
            join = Some(Join {
                uid: id(&j.uid)?,
                home,
                other,
                port: c.port.clone(),
                address: c.address,
                ask,
                on: j.on,
                computer: c.name.clone(),
            });
        }
        let mut crossings: Vec<Crossing> = Vec::new();
        for c in self.crossing {
            if c.shift_ms != SHIFT_MS {
                return Err(newer("a stream comes over with another delay"));
            }
            let last = c.first.checked_add(c.channels);
            let good = c.first > 0
                && (1..=MOST_CHANNELS).contains(&c.channels)
                && last.is_some()
                && c.group.is_multicast()
                && c.port != 0
                && !c.name.is_empty();
            let c = Crossing {
                uid: id(&c.uid)?,
                from: id(&c.from)?,
                to: id(&c.to)?,
                name: c.name,
                stream: c.stream,
                source: c.source,
                source_session: c.source_session,
                first: c.first,
                channels: c.channels,
                session_id: c.session_id,
                origin: c.origin,
                group: c.group,
                port: c.port,
                ssrc: c.ssrc,
                device: c.device,
            };
            let twice = crossings
                .iter()
                .any(|o| o.uid == c.uid || o.group == c.group);
            if !good || twice || !known.contains(&c.from) || !known.contains(&c.to) {
                return Err(damaged("a stream brought over contradicts the rest"));
            }
            crossings.push(c);
        }
        Ok(Document {
            own_id,
            networks,
            join,
            crossings,
        })
    }
}

fn read(path: &Path) -> Result<Option<Document>, Unread> {
    let bytes = match read_most(path, MAX_FILE_BYTES) {
        Ok(bytes) => bytes,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(None),
        // Nothing is known of its bytes: not to be written over.
        Err(e) => return Err(Unread::Newer(format!("it cannot be read ({e})"))),
    };
    let text = String::from_utf8(bytes).map_err(|_| Unread::Damaged("it is not text".into()))?;
    Document::parse(&text).map(Some)
}

/// The document kept in `dir`. A damaged file is set aside, and the copy before it read.
pub fn load(dir: &Path) -> Loaded {
    let path = dir.join(NETWORKS_FILE);
    let damaged = match read(&path) {
        Ok(Some(d)) => return Loaded::Document(Box::new(d)),
        Ok(None) => false,
        Err(Unread::Newer(why)) => return Loaded::LeftAlone(why),
        Err(Unread::Damaged(why)) => {
            if !matches!(aside(&path), Ok(Some(_))) {
                return Loaded::LeftAlone(format!("it is damaged ({why})"));
            }
            true
        }
    };
    match read(&with_suffix(&path, ".previous")) {
        Ok(Some(d)) => Loaded::Document(Box::new(d)),
        _ if damaged => Loaded::LeftAlone("it was damaged, and set aside".into()),
        _ => Loaded::None,
    }
}

/// Writes it whole, with a copy of the one before.
pub fn save(dir: &Path, document: &Document) -> io::Result<()> {
    let wrong = |why: String| io::Error::new(io::ErrorKind::InvalidData, why);
    let text = document.to_text().map_err(wrong)?;
    if Document::parse(&text).as_ref() != Ok(document) {
        return Err(wrong("it would not be read again".into()));
    }
    let path = dir.join(NETWORKS_FILE);
    let previous = with_suffix(&path, ".previous");
    let kept = with_suffix(&path, ".previous.tmp");
    let had = path.exists();
    if had {
        second_name(&path, &kept)?;
    }
    write_whole(&path, text.as_bytes())?;
    if had {
        std::fs::rename(&kept, &previous)?;
    }
    sync_folder(&path);
    Ok(())
}

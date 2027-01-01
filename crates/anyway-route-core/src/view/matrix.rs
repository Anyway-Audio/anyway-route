// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

//! The routing matrix, one copy for every controller (the routing page's `buildView` rows,
//! columns and routes, and `foundDevices`): Send rows by device and stream, Receive columns by
//! engine and output, and the state of every route. Grouped by location (`by_location`) and by
//! channel kind (`split_kind`: Apps, or no tag) when asked; with [`MatrixOptions::default`] it is
//! the page's view as it is drawn today.
//!
//! Keys are the page's (`row_key`, `col_key`, [`group_key`]), so that the folds a page has
//! stored stay valid. Names are shown with [`display_name`] and ordered with [`name_order`].

use crate::words::screen;
use std::collections::BTreeMap;

use anyway_control_face::numbers::caps;
use anyway_control_face::wire::OutputGroupEntry;
use serde::{Deserialize, Serialize};

use super::location::{location_order, Location, NO_LOCATION};
use super::sorted::{SortedMap, SortedSet};
use super::status::{send_text, sub_status, Status, StatusKind};
use super::Inserted;
use super::{
    address_host, display_name, engines, is_blank, name_order, orphan_ids, ports_of, routing,
    sends_of, subscriptions_of, Device, Port,
};
use crate::health::{AlertKind, SPARE_NAME};
// The phone's own (feature `phone`): its Listen columns and the streams it hears.
#[cfg(feature = "phone")]
use super::{
    listen::{Ear, ListenColumn},
    pick_named, stream_key, stream_name, KnownStream, Routing, StreamRow, MAX_STREAM_CHANNEL,
};
use crate::words::screen as words;

/// What drives an engine's outputs: a sound device's jacks, or a virtual card's channels that
/// apps play into.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ChannelKind {
    Jack,
    App,
}

impl ChannelKind {
    /// What it is called: "Jack" or "Apps".
    pub fn word(self) -> &'static str {
        match self {
            ChannelKind::Jack => "Jack",
            ChannelKind::App => words::PAGE_APPS,
        }
    }
}

/// An engine's channel kind: none until its info is read; Apps when its ports are settable (a
/// virtual card), else Jack.
pub fn channel_kind(d: &Device) -> Option<ChannelKind> {
    let info = d.info.as_ref()?;
    Some(if (info.caps >> caps::SETTABLE_PORTS) & 1 == 1 {
        ChannelKind::App
    } else {
        ChannelKind::Jack
    })
}

/// What drives output `index`: the card's kind, or a sound device beside it, which has jacks.
pub(super) fn output_kind(d: &Device, index: u16) -> Option<ChannelKind> {
    match d.output_group(index) {
        Some(g) if g.kind != 0 => Some(ChannelKind::Jack),
        _ => channel_kind(d),
    }
}

/// The number of the first output of the device `g` is of. Of one that has fewer outputs now than
/// are listed, the rest is a group of its own, after that of the others.
pub(super) fn first_of(g: &OutputGroupEntry) -> u16 {
    (g.first.saturating_sub(1) & !255) + 1
}

/// Why what is routed to a sound device is not heard, in a line; "" while it is.
pub fn output_fault(g: &OutputGroupEntry) -> String {
    let name = match g.now.as_str() {
        "" => g.name.clone(),
        now => [&g.name, ": ", now].concat(),
    };
    let has = g.first - first_of(g).min(g.first);
    match g.state {
        2 if has > 0 => {
            let s = if has == 1 { "" } else { "s" };
            format!("{name} has only {has} output{s} now")
        }
        2 if g.kind == 1 && g.now.is_empty() => [&name, ": no output chosen"].concat(),
        2 => [&name, " is not here"].concat(),
        3 => [&name, " could not be opened"].concat(),
        _ => String::new(),
    }
}

/// The name of the section of the device the controller is connected to.
pub const THIS_DEVICE: &str = "This device";
/// Its key: the same whatever the device is called and wherever it is, so that a fold of it holds.
const THIS_DEVICE_KEY: &str = "home";

/// The location a section stands for, as shown: its name, but for the section of the device
/// connected to, which is that device's own location.
pub(super) fn section_location(key: &str, name: &str, location: &Location) -> String {
    match key {
        THIS_DEVICE_KEY => location.shown(),
        _ => name.to_string(),
    }
}

/// What the matrix groups by. Each is off by default.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct MatrixOptions {
    /// Rows and columns under their device's location, "No location" last.
    pub by_location: bool,
    /// An engine's outputs named by their kind in place of "Out": Apps, and an ordinary output by
    /// nothing.
    pub split_kind: bool,
    /// The key of the device the controller is connected to: listed first, in a section of its
    /// own ([`THIS_DEVICE`]), and not under its location.
    pub home: Option<String>,
    /// The phone's own Listen Left and Right columns, first, under "This phone". Only the
    /// phone gives them (feature `phone`); the page is built without it.
    #[cfg(feature = "phone")]
    #[serde(skip)]
    pub listen: Option<ListenOptions>,
}

/// What the phone's Listen columns play, and how each ear is doing.
#[cfg(feature = "phone")]
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ListenOptions {
    /// From `ListenPatch::columns`.
    pub columns: Vec<ListenColumn>,
    /// Each ear's state; None when not known.
    pub left: Option<Status>,
    pub right: Option<Status>,
    /// The streams the phone itself hears, less any stale or off: each that no engine shows
    /// is a row, so that a first listen can start on it.
    pub heard: Vec<StreamRow>,
}

#[cfg(feature = "phone")]
impl ListenOptions {
    /// What `ear` plays: its stream's key and channel.
    fn current(&self, ear: Ear) -> Option<(&str, u16)> {
        self.columns
            .iter()
            .find(|c| c.ear == ear)
            .and_then(|c| c.current.as_ref())
            .filter(|f| f.channel != 0)
            .map(|f| (f.stream.as_str(), f.channel))
    }

    fn status(&self, ear: Ear) -> Status {
        match ear {
            Ear::Left => &self.left,
            Ear::Right => &self.right,
        }
        .clone()
        .unwrap_or_else(|| Status {
            kind: StatusKind::Unknown,
            words: NONE.to_string(),
            reason: String::new(),
            heard_ms: None,
        })
    }
}

/// The key of the Receive device "This phone", which holds the Listen columns.
pub const LISTEN_DEVICE: &str = "\u{2}listen";

/// A stream's key: its name and destination (the page's `sourceKey`).
pub fn group_key(name: &str, destination: &str) -> String {
    [name, "\u{0}", destination].concat()
}

/// A row's key: a stream's channel (the page's `streamRowKey`).
pub fn row_key(name: &str, destination: &str, ch: u16) -> String {
    format!("s\u{1}{}\u{1}{ch}", group_key(name, destination))
}

/// A column's key: an engine's output (the page's `outputColKey`).
pub fn col_key(device: &str, index: u16) -> String {
    format!("o\u{1}{device}\u{1}{index}")
}

/// The key of the Send rows' "Not found" device: no device, but the sends that no engine sees.
pub const NOT_SEEN_DEVICE: &str = "\u{2}missing";
/// The key of "Added by description", beside it: streams that nobody announces and a person added.
pub const DESCRIBED_DEVICE: &str = "\u{2}described";

/// The key of the Send rows' device at `host` that is no engine.
pub fn host_key(host: &str) -> String {
    ["\u{2}host\u{1}", host].concat()
}

/// What a Send device is.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum RowKind {
    /// An engine.
    Engine,
    /// Another device, by its address.
    Host,
    /// Not a device: the streams no engine sees, or those from no known address.
    #[default]
    None,
}

/// One row: a stream's channel.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RowChannel {
    pub key: String,
    pub n: u16,
    pub label: String,
    /// The name of the input the channel carries, when an engine sends it ("Kick"), else "".
    pub input: String,
    /// The stream's name and destination, as the network gives them.
    pub name: String,
    pub destination: String,
}

/// A stream, with its channels.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SendGroup {
    pub key: String,
    /// As shown.
    pub name: String,
    pub destination: String,
    /// "2 ch L24 48 kHz" and the like.
    pub detail: String,
    /// What is known of it, in words.
    pub title: String,
    /// No engine sees it and the phone does not hear it: a subscription or an ear names it.
    pub missing: bool,
    /// Another stream carries its name.
    pub shared: bool,
    /// For an engine's send: whether it sends.
    pub sending: Option<bool>,
    pub channels: Vec<RowChannel>,
}

/// A device of the Send side.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SendDevice {
    pub key: String,
    pub name: String,
    pub kind: RowKind,
    /// A Dante device (not an engine's own address).
    pub dante: bool,
    /// For an engine: whether its ports are read.
    pub ready: Option<bool>,
    /// What it says in place of rows when it sends nothing ("" when it sends).
    pub note: String,
    pub note_title: String,
    /// The levels of its location after the first, joined by " / " ("" when none).
    pub place: String,
    /// Its location as shown: "FOH Booth / Rack B", or "No location".
    pub located: String,
    pub groups: Vec<SendGroup>,
}

/// The Send devices at one location.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SendLocation {
    pub key: String,
    pub location: Location,
    /// As shown: "" when not grouped by location.
    pub name: String,
    pub devices: Vec<SendDevice>,
}

/// The kind of a block of columns.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum BlockKind {
    /// An engine's outputs ("Out").
    Outputs,
    /// A sound device's.
    Jack,
    /// A virtual card's ("Apps").
    App,
    /// The phone's two ears (no name; feature `phone`).
    #[cfg(feature = "phone")]
    Listen,
    /// A Dante output block's channels ([`super::blocks`]).
    DanteOut,
}

/// What a column is.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum ColTarget {
    Output {
        device: String,
        index: u16,
    },
    /// One of the phone's ears (feature `phone`).
    #[cfg(feature = "phone")]
    Listen {
        ear: Ear,
    },
}

/// One column.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ColChannel {
    pub key: String,
    pub n: u16,
    pub label: String,
    /// The same over its column: "1" for "Out 1", and for "Speakers 1" under its block's name.
    pub short: String,
    pub target: ColTarget,
}

/// A block of one engine's columns.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ColBlock {
    pub key: String,
    pub kind: BlockKind,
    pub name: String,
    /// More of it, for its title: which device the Speakers are now, or why it is silent.
    pub words: String,
    /// It is not here, or could not be opened: nothing of it is heard.
    pub gone: bool,
    /// Behind the fold of the device's other outputs ([`super::fold::DrawnColumn::More`]).
    pub more: bool,
    pub channels: Vec<ColChannel>,
}

/// An engine of the Receive side.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ReceiveDevice {
    pub key: String,
    pub name: String,
    /// The levels of its location after the first, joined by " / " ("" when none).
    pub place: String,
    /// Its location as shown: "FOH Booth / Rack B", or "No location".
    pub located: String,
    pub reachable: bool,
    /// Reachable, and its endpoints read and not being read again.
    pub ready: bool,
    /// Its subscriptions that play on no output.
    pub orphans: Vec<u32>,
    pub notes: Vec<String>,
    pub inputs: Vec<Port>,
    pub blocks: Vec<ColBlock>,
}

/// The Receive devices at one location.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ReceiveLocation {
    pub key: String,
    pub location: Location,
    pub name: String,
    pub devices: Vec<ReceiveDevice>,
}

/// The matrix.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Matrix {
    pub by_location: bool,
    pub sends: Vec<SendLocation>,
    pub receives: Vec<ReceiveLocation>,
    /// Row key → column key → the route's state.
    pub routes: BTreeMap<String, BTreeMap<String, Status>>,
}

impl Matrix {
    /// The state of the route from `row` to `col`, if there is one.
    pub fn route(&self, row: &str, col: &str) -> Option<&Status> {
        self.routes.get(row)?.get(col)
    }
}

/// What a Dante device with no stream says (the page's `DANTE_ONLY_SHORT`), and its title.
const DANTE_ONLY_SHORT: &str = "no AES67 flow";
const DANTE_ONLY: &str =
    "To hear it here, turn on AES67 and create a multicast flow in Dante Controller";
/// The section of the devices found that send nothing, and its key.
const NOT_SENDING: &str = "Not sending";
const NOT_SENDING_KEY: &str = "silent";
/// A value not known yet.
const NONE: &str = "—";

/// A device found that is no engine here (the page's `foundDevices`): `clock` is a Dante
/// device's PTP clock identity ("" when not known, and for any other device).
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Found {
    pub host: String,
    pub name: String,
    pub dante: bool,
    pub clock: String,
}

/// A Dante device's PTP clock identity from its device ID: its EUI-64 (the first 8 bytes, as
/// `00-1D-C1-FF-FE-0A-0B-0C`) when the last 8 are zero; "" for any other ID.
pub fn dante_clock_identity(aid: &[u8; 16]) -> String {
    if *aid == [0; 16] || aid[8..] != [0; 8] {
        return String::new();
    }
    aid[..8]
        .iter()
        .map(|b| format!("{b:02X}"))
        .collect::<Vec<_>>()
        .join("-")
}

/// A URL as compared: scheme and host lowercased, the default port dropped, "/" for no path
/// (as the page's `normalUrl` takes it).
pub fn normal_url(url: &str) -> String {
    let Some((scheme, rest)) = url.split_once("://") else {
        return url.to_string();
    };
    let scheme = scheme.to_ascii_lowercase();
    let (authority, path) = match rest.find(['/', '?', '#']) {
        Some(at) => (&rest[..at], &rest[at..]),
        None => (rest, ""),
    };
    let mut authority = authority.to_ascii_lowercase();
    let default = match scheme.as_str() {
        "ws" | "http" => ":80",
        "wss" | "https" => ":443",
        _ => "",
    };
    if !default.is_empty() && authority.ends_with(default) {
        authority.truncate(authority.len() - default.len());
    }
    let path = if path.is_empty() || path.starts_with(['?', '#']) {
        ["/", path].concat()
    } else {
        path.to_string()
    };
    [scheme.as_str(), "://", &authority, &path].concat()
}

/// The devices found that are no engine the controller has: each engine's DevicesFound entry
/// that is not a device it has opened, and each device opened that is no engine. A device found
/// as a Dante device is listed by its address whatever else is there.
pub fn found_devices(devices: &[Device], engines: &[&Device]) -> Vec<Found> {
    let mut aids = SortedSet::new();
    let keys: SortedSet<String> = devices.iter().map(|d| normal_url(&d.id)).inserted();
    let mut hosts: SortedMap<&str, bool> = SortedMap::new();
    for p in engines {
        let aid = p.info.as_ref().map(|i| i.aid).filter(|a| *a != [0; 16]);
        if let Some(a) = aid {
            aids.insert(a);
        }
        let h = hosts.or_insert(address_host(&p.id), true);
        *h = *h && aid.is_some();
    }
    let mut out = Vec::new();
    // The engines of one network find the same devices, mostly in one order: an entry that is
    // the first engine's at that place says nothing more (what is left out below depends on the
    // entry, not on whose it is), and is passed over.
    let first = engines.first().map_or(&[][..], |p| &p.devices_found[..]);
    for (n, p) in engines.iter().enumerate() {
        for (i, f) in p.devices_found.iter().enumerate() {
            if n > 0 && first.get(i) == Some(f) {
                continue;
            }
            if (f.caps >> caps::DANTE_FOUND) & 1 == 1 {
                let host = address_host(&f.address);
                if !host.is_empty() {
                    out.push(Found {
                        host: host.to_string(),
                        name: f.name.clone(),
                        dante: true,
                        clock: dante_clock_identity(&f.aid),
                    });
                }
                continue;
            }
            let aid = (f.aid != [0; 16]).then_some(f.aid);
            if aid.is_some_and(|a| aids.contains(&a)) {
                continue;
            }
            if !f.ws_url.is_empty() && keys.contains(&normal_url(&f.ws_url)) {
                continue;
            }
            let host = match address_host(&f.address) {
                "" => address_host(&f.ws_url),
                h => h,
            };
            if host.is_empty() {
                continue;
            }
            if let Some(all_said) = hosts.get(host) {
                if aid.is_none() || !all_said {
                    continue;
                }
            }
            out.push(Found {
                host: host.to_string(),
                name: f.name.clone(),
                dante: false,
                clock: String::new(),
            });
        }
    }
    for p in devices.iter().filter(|d| d.engine == Some(false)) {
        let host = address_host(&p.id);
        if !host.is_empty() {
            out.push(Found {
                host: host.to_string(),
                name: p.name.clone(),
                dante: false,
                clock: String::new(),
            });
        }
    }
    out
}

/// A sample rate in kHz as the page writes it (48, 44.1).
fn khz(rate: u32) -> String {
    let v = f64::from(rate) / 1000.0;
    format!("{v}")
}

/// A Send device as it is built: its order (engines by their index, then the other devices,
/// then "Not found"), its location.
struct Building {
    device: SendDevice,
    order: usize,
    location: Location,
}

/// The matrix of `devices`, grouped as `o` asks.
pub fn matrix(devices: &[Device], o: &MatrixOptions) -> Matrix {
    let MatrixOptions { home, .. } = o;
    let list = engines(devices);
    let r = routing(&list);
    let n = list.len();
    // A stream the phone hears, or an ear plays, has its rows, under "Not seen" when no
    // engine knows it. Without the feature `phone` (the page) no stream is heard.
    #[cfg(feature = "phone")]
    let (r, heard_keys) = listen_rows(r, &list, o);
    #[cfg(not(feature = "phone"))]
    let is_heard = |_: &str| false;
    #[cfg(feature = "phone")]
    let is_heard = |key: &str| heard_keys.contains(key);

    // The Send side, by device.
    let mut built: Vec<Building> = Vec::new();
    let mut at_key: SortedMap<String, usize> = SortedMap::new();
    fn device_at(
        built: &mut Vec<Building>,
        at_key: &mut SortedMap<String, usize>,
        make: impl FnOnce() -> Building,
    ) -> usize {
        let b = make();
        if let Some(&i) = at_key.get(&b.device.key) {
            return i;
        }
        at_key.insert(b.device.key.clone(), built.len());
        built.push(b);
        built.len() - 1
    }
    let engine_device = |p: &Device, i: usize| Building {
        device: SendDevice {
            key: p.id.clone(),
            name: display_name(&p.shown_name()),
            kind: RowKind::Engine,
            dante: false,
            ready: Some(p.ports.is_some()),
            note: String::new(),
            note_title: String::new(),
            place: Location::of(p).place(),
            located: Location::of(p).shown(),
            groups: Vec::new(),
        },
        order: i,
        location: Location::of(p),
    };
    for (i, p) in list.iter().enumerate() {
        device_at(&mut built, &mut at_key, || engine_device(p, i));
    }
    // The other devices found, by address: a Dante device's name wins at its address.
    let mut host_names: Vec<(String, String)> = Vec::new();
    // Where each host is in that list: with hundreds of devices, each found by every engine,
    // walking the list for each was most of a draw.
    let mut host_at: SortedMap<String, usize> = SortedMap::new();
    let mut dante_hosts: SortedSet<String> = SortedSet::new();
    for f in found_devices(devices, &list) {
        let named = host_at.get(&f.host).copied();
        if f.dante && !is_blank(&f.name) && !dante_hosts.contains(&f.host) {
            match named {
                Some(i) => host_names[i].1 = f.name.clone(),
                None => {
                    host_at.insert(f.host.clone(), host_names.len());
                    host_names.push((f.host.clone(), f.name.clone()));
                }
            }
        } else {
            match named {
                None => {
                    host_at.insert(f.host.clone(), host_names.len());
                    host_names.push((f.host.clone(), f.name.clone()));
                }
                Some(i) if is_blank(&host_names[i].1) && !is_blank(&f.name) => {
                    host_names[i].1 = f.name.clone()
                }
                Some(_) => {}
            }
        }
        if f.dante {
            dante_hosts.insert(f.host);
        }
    }
    let engine_hosts: SortedSet<&str> = list.iter().map(|p| address_host(&p.id)).inserted();
    let host_device = |host: &str| {
        let found = host_at.get(host).map_or("", |i| host_names[*i].1.as_str());
        let dante = dante_hosts.contains(host) && !engine_hosts.contains(host);
        let location = if dante || host.is_empty() {
            Location::default()
        } else {
            devices
                .iter()
                .find(|d| address_host(&d.id) == host)
                .map(Location::of)
                .unwrap_or_default()
        };
        Building {
            device: SendDevice {
                key: host_key(host),
                name: display_name(if is_blank(found) { host } else { found }),
                kind: if host.is_empty() {
                    RowKind::None
                } else {
                    RowKind::Host
                },
                dante,
                ready: None,
                note: String::new(),
                note_title: String::new(),
                place: location.place(),
                located: location.shown(),
                groups: Vec::new(),
            },
            order: n,
            location,
        }
    };
    for (host, _) in &host_names {
        device_at(&mut built, &mut at_key, || host_device(host));
    }
    let mut named: SortedMap<&str, usize> = SortedMap::new();
    for s in r.streams.iter().filter(|s| !s.missing || is_heard(&s.key)) {
        *named.or_default(s.name.as_str()) += 1;
    }
    for s in &r.streams {
        if super::blocks::is_a_block(&list, &s.destination) {
            continue;
        }
        let at = if s.missing {
            device_at(&mut built, &mut at_key, || Building {
                device: SendDevice {
                    key: if s.described {
                        DESCRIBED_DEVICE
                    } else {
                        NOT_SEEN_DEVICE
                    }
                    .to_string(),
                    name: if s.described {
                        words::PAGE_DESCRIBED
                    } else {
                        words::PAGE_NOT_FOUND
                    }
                    .to_string(),
                    kind: RowKind::None,
                    dante: false,
                    ready: None,
                    note: String::new(),
                    note_title: String::new(),
                    place: String::new(),
                    located: NO_LOCATION.to_string(),
                    groups: Vec::new(),
                },
                order: n + 2 - usize::from(s.described),
                location: Location::default(),
            })
        } else if let Some(i) = s.send_of {
            device_at(&mut built, &mut at_key, || engine_device(list[i], i))
        } else {
            let host = s.hosts.first().map(String::as_str).unwrap_or("");
            device_at(&mut built, &mut at_key, || host_device(host))
        };
        let send = s.send_of.and_then(|i| {
            sends_of(list[i])
                .into_iter()
                .rfind(|x| x.name == s.name && x.destination == s.destination)
                .map(|x| (x, ports_of(list[i]).1))
        });
        let send_words = send
            .as_ref()
            .and_then(|(x, _)| x.fine)
            .map(send_text)
            .unwrap_or_default();
        // On no network at all: no engine sees it and the phone does not hear it.
        let missing = s.missing && (s.silent || !s.described) && !is_heard(&s.key);
        let shared = !missing && named.get(s.name.as_str()).copied().unwrap_or(0) > 1;
        // The detail is the channel count; the format is in the title.
        let mut facts = Vec::new();
        if let Some(c) = s.channels {
            facts.push(format!("{c} ch"));
        }
        let shown = display_name(&s.name);
        let mut title = vec![shown.clone()];
        if !s.encoding.is_empty() {
            title.push(s.encoding.clone());
        }
        if s.sample_rate != 0 {
            title.push(format!("{} kHz", khz(s.sample_rate)));
        }
        if missing {
            title.push("not found on the network".to_string());
        }
        if !s.destination.is_empty() {
            title.push(s.destination.clone());
        }
        if !s.hosts.is_empty() {
            title.push(["from ", &s.hosts.join(", ")].concat());
        }
        if !send_words.is_empty() {
            title.push(send_words.clone());
        }
        if shared {
            title.push(
                "another stream has this name: picked, this one plays; when it goes, the other takes over"
                    .to_string(),
            );
        }
        built[at].device.groups.push(SendGroup {
            key: group_key(&s.name, &s.destination),
            name: shown,
            destination: s.destination.clone(),
            detail: facts.join(" "),
            title: title.join(" · "),
            missing,
            shared,
            sending: s.send_of.map(|_| send_words == "sending"),
            channels: (1..=s.count())
                .map(|ch| RowChannel {
                    key: row_key(&s.name, &s.destination, ch),
                    n: ch,
                    label: ch.to_string(),
                    input: send
                        .as_ref()
                        .and_then(|(x, inputs)| {
                            let i = *x.inputs.get(usize::from(ch) - 1)?;
                            match i {
                                0 => Some(screen::PAGE_NO_INPUT.to_string()),
                                _ => inputs.iter().find(|p| p.index == i).map(|p| p.name.clone()),
                            }
                        })
                        .unwrap_or_default(),
                    name: s.name.clone(),
                    destination: s.destination.clone(),
                })
                .collect(),
        });
    }
    for b in &mut built {
        let d = &mut b.device;
        d.note = if !d.groups.is_empty() {
            String::new()
        } else if d.dante {
            DANTE_ONLY_SHORT.to_string()
        } else if d.kind != RowKind::Engine {
            "no streams".to_string()
        } else if d.ready == Some(false) {
            NONE.to_string()
        } else {
            "no sends".to_string()
        };
        if d.note == DANTE_ONLY_SHORT {
            d.note_title = DANTE_ONLY.to_string();
        }
    }
    super::sort_with(&mut built, |a, b| {
        a.order
            .cmp(&b.order)
            .then_with(|| match a.order < n {
                true => std::cmp::Ordering::Equal,
                false => name_order(&a.device.name, &b.device.name),
            })
            .then_with(|| a.device.key.cmp(&b.device.key))
    });

    // The Receive side and the routes.
    let mut receives: Vec<(Location, ReceiveDevice)> = Vec::new();
    let mut routes: BTreeMap<String, BTreeMap<String, Status>> = BTreeMap::new();
    let stream_of: SortedMap<&str, &super::KnownStream> =
        r.streams.iter().map(|s| (s.key.as_str(), s)).inserted();
    for (i, p) in list.iter().enumerate() {
        let (outputs, inputs) = ports_of(p);
        let ready = p.reachable && p.endpoints.is_some() && !p.endpoints_stale;
        let (kind, name) = match (o.split_kind, channel_kind(p)) {
            (true, Some(ChannelKind::Jack)) => (BlockKind::Jack, ""),
            (true, Some(ChannelKind::App)) => (BlockKind::App, ChannelKind::App.word()),
            (true, None) => (BlockKind::Outputs, ""),
            _ => (BlockKind::Outputs, "Out"),
        };
        // An output that a person called "2" stands beside the second one, which is then "Out 2".
        let digits = |o: &Port| !o.name.is_empty() && o.name.bytes().all(|b| b.is_ascii_digit());
        let numbered = outputs.iter().any(digits);
        let mut blocks: Vec<ColBlock> = Vec::new();
        for out in outputs {
            let group = p.output_group(out.index);
            let first = group.map_or(1, first_of);
            let key = match group {
                Some(g) if g.kind != 0 => format!("{}\u{1}outputs {first}", p.id),
                _ => [&p.id, "\u{1}outputs"].concat(),
            };
            if blocks.last().is_none_or(|b| b.key != key) {
                let fault = group.map(output_fault).unwrap_or_default();
                let (kind, name) = match group {
                    Some(g) if g.kind != 0 => (BlockKind::Jack, display_name(&g.name)),
                    // (One without a tag is named once something is wrong with it.)
                    Some(g) if name.is_empty() && !fault.is_empty() => {
                        (kind, display_name(&g.name))
                    }
                    _ => (kind, name.to_string()),
                };
                let speakers = p.output_groups.iter().any(|g| g.kind == 1);
                blocks.push(ColBlock {
                    key,
                    kind,
                    name,
                    gone: !fault.is_empty(),
                    words: match group {
                        Some(g) if fault.is_empty() && !g.now.is_empty() => {
                            ["now ", &g.now].concat()
                        }
                        _ => fault,
                    },
                    // Of another computer one hears the speakers; its card is for its own programs.
                    more: match group.map(|g| g.kind) {
                        Some(2) => true,
                        Some(0) => {
                            speakers && kind == BlockKind::App && home.as_ref() != Some(&p.id)
                        }
                        _ => false,
                    },
                    channels: Vec::new(),
                });
            }
            let Some(block) = blocks.last_mut() else {
                continue;
            };
            let n = (out.index - first + 1).to_string();
            let of = out.name.strip_suffix(&n).map(str::trim_end);
            let its = |g: &OutputGroupEntry| {
                of == Some(g.name.strip_suffix(SPARE_NAME).unwrap_or(&g.name))
            };
            let unnamed = of == Some("Out") && group.is_none_or(|g| g.kind == 0);
            let plain = !numbered && (unnamed || group.is_some_and(its));
            block.channels.push(ColChannel {
                key: col_key(&p.id, out.index),
                n: out.index,
                short: if plain { n } else { out.name.clone() },
                label: out.name,
                target: ColTarget::Output {
                    device: p.id.clone(),
                    index: out.index,
                },
            });
        }
        // The speakers, the card, and then the others.
        super::sort_with(&mut blocks, |a, b| {
            let rank = |b: &ColBlock| (b.more, !b.key.ends_with(" 257"));
            rank(a).cmp(&rank(b))
        });
        for sub in subscriptions_of(p) {
            let Some((key, count)) = r.matched.get(&(i, sub.id)) else {
                continue;
            };
            let Some(s) = stream_of.get(key.as_str()) else {
                continue;
            };
            let mut st = sub_status(p, &sub);
            if *count > 1 {
                st.reason += &format!(
                    "; one of {count} streams named {}: the page cannot tell which",
                    sub.name
                );
            }
            if p.states
                .iter()
                .find(|x| x.endpoint == sub.id)
                .is_some_and(|x| x.flags & 64 != 0)
            {
                st.reason += "; another stream carries its name";
            }
            let waits = |a: &&super::AlertEntry| {
                a.endpoint == sub.id && a.kind == AlertKind::StillHeard.number()
            };
            if let Some(a) = p.alerts.iter().find(waits) {
                // Not silent: what these outputs played before is heard.
                st.reason += "; ";
                st.reason += &a.text;
            }
            for (ch, port) in &sub.map {
                if !super::is_output(port) {
                    continue;
                }
                let mut st = st.clone();
                // Received, and not heard here: its output is away.
                let fault = p.output_group(port.index).map(output_fault);
                if let Some(fault) = fault.filter(|f| !f.is_empty() && st.kind != StatusKind::Off) {
                    st.kind = StatusKind::NoSound;
                    st.words = "Silent".to_string();
                    st.reason = fault;
                }
                routes
                    .entry(row_key(&s.name, &s.destination, *ch))
                    .or_default()
                    .insert(col_key(&p.id, port.index), st);
            }
        }
        for ((_, output), (key, ch)) in r.routes.iter().filter(|(at, _)| at.0 == i) {
            let block = super::blocks::block_at(p, *output);
            let Some((s, (block, channel))) = stream_of.get(key.as_str()).zip(block) else {
                continue;
            };
            if !super::blocks::is_shown(&list, p, o.home.as_deref()) {
                continue;
            }
            routes
                .entry(row_key(&s.name, &s.destination, *ch))
                .or_default()
                .insert(
                    col_key(&p.id, *output),
                    super::blocks::status(&list, p, block, channel),
                );
        }
        let orphans = orphan_ids(p);
        let mut notes = Vec::new();
        if !orphans.is_empty() {
            let n = orphans.len();
            notes.push(format!(
                "{n} {} on no output",
                if n == 1 {
                    "subscription"
                } else {
                    "subscriptions"
                }
            ));
        }
        receives.push((
            Location::of(p),
            ReceiveDevice {
                key: p.id.clone(),
                name: display_name(&p.shown_name()),
                place: Location::of(p).place(),
                located: Location::of(p).shown(),
                reachable: p.reachable,
                ready,
                orphans,
                notes,
                inputs,
                blocks,
            },
        ));
    }

    let blocks: Vec<ReceiveDevice> = list
        .iter()
        .flat_map(|p| super::blocks::devices(&list, p, o.home.as_deref()))
        .collect();
    let mut sends: Vec<SendLocation> = by_location(
        built.into_iter().map(|b| (b.location, b.device)).collect(),
        o,
        |d| &d.key,
    )
    .into_iter()
    .map(|(key, location, name, devices)| SendLocation {
        key,
        location,
        name,
        devices,
    })
    .collect();
    // A device found that sends nothing, and says no place, is no sender without a location: they are
    // listed last, by what they have in common.
    let last = sends.last_mut();
    if let Some(l) =
        last.filter(|l| o.by_location && l.key != THIS_DEVICE_KEY && l.location.is_none())
    {
        let nothing = |d: &mut SendDevice| d.kind == RowKind::Host && d.groups.is_empty();
        let devices: Vec<SendDevice> = l.devices.extract_if(.., nothing).collect();
        let silent = SendLocation {
            key: NOT_SENDING_KEY.to_string(),
            location: Location::default(),
            name: NOT_SENDING.to_string(),
            devices,
        };
        let (none_left, any) = (l.devices.is_empty(), !silent.devices.is_empty());
        if none_left {
            sends.pop();
        }
        if any {
            sends.push(silent);
        }
    }
    let mut receives: Vec<ReceiveLocation> = by_location(receives, o, |d| &d.key)
        .into_iter()
        .map(|(key, location, name, devices)| ReceiveLocation {
            key,
            location,
            name,
            devices,
        })
        .collect();
    #[cfg(feature = "phone")]
    if let Some(listen) = &o.listen {
        for ear in [Ear::Left, Ear::Right] {
            let Some((key, channel)) = listen.current(ear) else {
                continue;
            };
            if let Some(s) = r.streams.iter().find(|s| s.key == key) {
                routes
                    .entry(row_key(&s.name, &s.destination, channel))
                    .or_default()
                    .insert(col_key(LISTEN_DEVICE, ear.output()), listen.status(ear));
            }
        }
        receives.insert(0, listen_location());
    }
    // The Dante output blocks come after every device, in a section of their own.
    if !blocks.is_empty() {
        match receives.last_mut().filter(|_| !o.by_location) {
            Some(all) => all.devices.extend(blocks),
            None => receives.push(ReceiveLocation {
                key: super::blocks::SECTION_KEY.to_string(),
                location: Location::default(),
                name: super::blocks::SECTION.to_string(),
                devices: blocks,
            }),
        }
    }
    Matrix {
        by_location: o.by_location,
        sends,
        receives,
        routes,
    }
}

/// The streams the phone hears (`o.listen`), and those its ears play, added to `r` as rows
/// under "Not seen" when no engine knows them; with the keys of those heard.
#[cfg(feature = "phone")]
fn listen_rows<'a>(
    mut r: Routing,
    list: &[&Device],
    o: &'a MatrixOptions,
) -> (Routing, SortedSet<&'a str>) {
    let mut heard_keys: SortedSet<&str> = SortedSet::new();
    if let Some(listen) = &o.listen {
        // Anyone on the network may announce any channel count: a stream of more than can be
        // received is left out.
        for s in listen
            .heard
            .iter()
            .filter(|s| s.channels <= MAX_STREAM_CHANNEL)
        {
            hear(&mut r.streams, s);
            heard_keys.insert(s.id.as_str());
        }
        fold_named(&mut r, list, &heard_keys);
        for ear in [Ear::Left, Ear::Right] {
            if let Some((key, channel)) = listen.current(ear) {
                play(&mut r.streams, key, channel);
            }
        }
    }
    (r, heard_keys)
}

/// Lists a stream the phone hears. A stream an engine reports stays as the engine says it.
#[cfg(feature = "phone")]
fn hear(streams: &mut Vec<KnownStream>, s: &StreamRow) {
    if streams.iter().any(|k| k.key == s.id) {
        return;
    }
    play(streams, &s.id, 0);
    let at = streams.len() - 1;
    streams[at].channels = (s.channels != 0).then_some(s.channels);
    // The format whole ("L24 48 kHz"): the rate is left unsaid, so the row's title reads as an
    // engine's stream does.
    streams[at].encoding = s.format.clone();
}

/// A subscription to a name no engine reports is listed by the name alone, with no address.
/// Where the phone hears streams of that name, it is drawn on one of them instead, picked as
/// [`routing`] picks, and the listing by name goes. (`Routing::routes`, not drawn from here,
/// is left as it is.)
#[cfg(feature = "phone")]
fn fold_named(r: &mut Routing, list: &[&Device], heard: &SortedSet<&str>) {
    let mut folded: SortedSet<String> = SortedSet::new();
    for (i, p) in list.iter().enumerate() {
        for sub in subscriptions_of(p) {
            let alone = stream_key(&sub.name, "");
            if r.matched.get(&(i, sub.id)).is_none_or(|(k, _)| *k != alone) {
                continue;
            }
            let named: Vec<usize> = (0..r.streams.len())
                .filter(|&at| {
                    let s = &r.streams[at];
                    s.name == sub.name && s.key != alone && heard.contains(s.key.as_str())
                })
                .collect();
            if named.is_empty() {
                continue;
            }
            let (at, count) = pick_named(&r.streams, named, &sub.destination);
            for (ch, port) in &sub.map {
                if super::is_output(port) {
                    r.streams[at].used = r.streams[at].used.max(*ch);
                }
            }
            r.matched
                .insert((i, sub.id), (r.streams[at].key.clone(), count));
            folded.insert(alone);
        }
    }
    r.streams.retain(|s| !folded.contains(&s.key));
}

/// Gives the stream `key` a channel `channel` to play, adding it as not seen if no engine
/// knows it.
#[cfg(feature = "phone")]
fn play(streams: &mut Vec<KnownStream>, key: &str, channel: u16) {
    if let Some(s) = streams.iter_mut().find(|s| s.key == key) {
        s.used = s.used.max(channel);
        return;
    }
    streams.push(KnownStream {
        key: key.to_string(),
        name: stream_name(key).unwrap_or_else(|| key.to_string()),
        destination: key.split_once('|').map_or("", |(d, _)| d).to_string(),
        channels: None,
        encoding: String::new(),
        sample_rate: 0,
        hosts: Vec::new(),
        origin: String::new(),
        send_of: None,
        missing: true,
        described: false,
        silent: false,
        used: channel,
    });
}

/// The phone's own Receive location: "This phone", with its two ears.
#[cfg(feature = "phone")]
fn listen_location() -> ReceiveLocation {
    let channels = [Ear::Left, Ear::Right]
        .into_iter()
        .map(|ear| ColChannel {
            key: col_key(LISTEN_DEVICE, ear.output()),
            n: ear.output(),
            label: ear.side().to_string(),
            short: ear.side().to_string(),
            target: ColTarget::Listen { ear },
        })
        .collect();
    ReceiveLocation {
        key: "l:\u{2}listen".to_string(),
        location: Location::default(),
        name: "Listen".to_string(),
        devices: vec![ReceiveDevice {
            key: LISTEN_DEVICE.to_string(),
            name: "This phone".to_string(),
            place: String::new(),
            located: String::new(),
            reachable: true,
            ready: true,
            orphans: Vec::new(),
            notes: Vec::new(),
            inputs: Vec::new(),
            blocks: vec![ColBlock {
                key: format!("{LISTEN_DEVICE}\u{1}listen"),
                kind: BlockKind::Listen,
                name: String::new(),
                words: String::new(),
                gone: false,
                more: false,
                channels,
            }],
        }],
    }
}

/// Devices (in their order) under the first level of their locations, in [`location_order`]; one unnamed group
/// when not grouped. The device connected to is first: in a section of its own, or the first of
/// the one group. Each group: its key, its location, its name, its devices.
fn by_location<T>(
    mut items: Vec<(Location, T)>,
    o: &MatrixOptions,
    key: impl Fn(&T) -> &String,
) -> Vec<(String, Location, String, Vec<T>)> {
    let at = items
        .iter()
        .position(|(_, d)| Some(key(d)) == o.home.as_ref());
    let mut home = at.map(|i| items.remove(i));
    if !o.by_location {
        if let Some(h) = home.take() {
            items.insert(0, h);
        }
        return vec![(
            Location::default().key(),
            Location::default(),
            String::new(),
            items.into_iter().map(|(_, d)| d).collect(),
        )];
    }
    let mut groups: Vec<(Location, Vec<T>)> = Vec::new();
    for (l, d) in items {
        let l = l.first();
        match groups.iter_mut().find(|(g, _)| *g == l) {
            Some((_, v)) => v.push(d),
            None => groups.push((l, vec![d])),
        }
    }
    super::sort_with(&mut groups, |a, b| location_order(&a.0, &b.0));
    let mut out = Vec::new();
    if let Some((l, d)) = home {
        let l = l.first();
        out.push((THIS_DEVICE_KEY.into(), l, THIS_DEVICE.into(), vec![d]));
    }
    out.extend(
        groups
            .into_iter()
            .map(|(l, v)| (l.key(), l.clone(), l.shown(), v)),
    );
    out
}

#[cfg(test)]
mod tests;

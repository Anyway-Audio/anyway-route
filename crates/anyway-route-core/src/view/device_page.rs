// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

//! An engine opened: what it is, what it sends and receives, and what of it the engine lets a
//! person change (page.mjs's `engineDetail`, its words unchanged), and the same in the app's
//! one-line form.
//! Its clock is [`super::clocks`]'s.

#[cfg(feature = "phone")]
pub mod channels;

use serde::Serialize;

use anyway_control_face::wire::SourceEntry;

use super::alerts::{alert_list, time_ms, AlertItem};
use super::clocks::{page_clock, PageClock};
use super::location::Location;
use super::lock::{Target, ValueOf};
use anyway_control_face::numbers::latency_kind;
use anyway_control_face::wire::OutputGroupEntry;

use super::matrix::{channel_kind, normal_url, ChannelKind, Matrix};
use super::status::{send_text, sub_status, StatusKind};
use super::tree::channel_ranges;
use super::{
    display_name, is_output, name_order, pinned, ports_of, sends_of, sort_with, subscriptions_of,
    url_authority, Device, Port,
};

/// page.mjs `NONE`: a value not known.
const NONE: &str = "—";

/// One fact of the device: its label, its value as said, a link when it is one (http or https
/// only), and whether it is red.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Fact {
    pub label: String,
    pub value: String,
    pub href: Option<String>,
    pub problem: bool,
}

/// The device's ports of one kind: "Jack" (a sound device's) or "Apps" (a virtual card's).
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PortGroup {
    pub kind: String,
    pub ports: Vec<Port>,
    /// The same as a person reads them (feature `phone`), in the ports' order.
    #[cfg(feature = "phone")]
    pub shown: Vec<PortShown>,
}

/// A port under its group's name (feature `phone`): `n` from 1 in each group, never the engine's own
/// number for it, and `name` only where it says more than the number under that name does: a name
/// that a person gave, but not "Out 1", nor "Speakers 1" under Speakers.
#[cfg(feature = "phone")]
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PortShown {
    pub index: u16,
    pub n: u16,
    pub name: String,
}

/// `ports` of the group that begins at `first`, whose device is called `name`; `word`: what an unnamed
/// one of the engine's own is called ("In", "Out").
#[cfg(feature = "phone")]
fn port_shown(ports: &[Port], first: u16, name: &str, word: &str) -> Vec<PortShown> {
    let digits = |p: &Port| !p.name.is_empty() && p.name.bytes().all(|b| b.is_ascii_digit());
    let numbered = ports.iter().any(digits);
    let shown = |p: &Port| {
        let n = p.index.saturating_sub(first) + 1;
        let of = p.name.strip_suffix(&n.to_string()).map(str::trim_end);
        let name = name.strip_suffix(crate::health::SPARE_NAME).unwrap_or(name);
        let plain = !numbered && of.is_some_and(|of| of == word || of == name);
        PortShown {
            index: p.index,
            n,
            name: if plain { String::new() } else { p.name.clone() },
        }
    };
    ports.iter().map(shown).collect()
}

/// A send or a receive in one line (the app's form): its name, its words, its mark, and what a
/// tap on it opens.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PageLine {
    pub name: String,
    pub words: String,
    pub mark: Option<StatusKind>,
    pub opens: Option<Target>,
}

/// One channel of a send's pick: the input it carries, missing when the card no longer has it
/// (kept).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct InputPick {
    pub index: u16,
    pub missing: bool,
}

/// A send, as `engineDetail` gives it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PageSend {
    pub id: u32,
    pub name: String,
    pub channels: u16,
    pub inputs: Vec<InputPick>,
    pub destination: String,
    /// Its description (SDP), as the engine gives it while the send is open; else "".
    pub sdp: String,
    pub on: bool,
    /// It is off and no engine receives it, all of them read: for sure nobody hears a change of it.
    pub silent: bool,
    pub words: String,
    pub problem: bool,
}

/// A receive's second path (ST 2022-7): its endpoint, its address, and what the state's flags
/// say of the two paths.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Path2 {
    pub id: u32,
    pub destination: String,
    pub words: String,
    pub problem: bool,
}

/// A receive (a subscription), as `engineDetail` gives it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PageReceive {
    pub id: u32,
    pub name: String,
    pub label: String,
    /// "1 → Speakers L, 2 → Out 3 (missing)", or a dash.
    pub outputs: String,
    pub path2: Option<Path2>,
    pub in_set: bool,
    pub delay: String,
    /// The delay a person chose, in milliseconds ("20", "2.5"); "" when it is automatic.
    pub delay_set: String,
    pub on: bool,
    pub words: String,
    pub problem: bool,
    /// The engine is not sure of its device ([`super::replaced`]): the engine's sentence ("" when
    /// it raises none), and the press that settles it.
    pub replaced: String,
    pub settle: Option<super::replaced::Settle>,
}

/// An engine opened.
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DevicePage {
    pub id: String,
    pub name: String,
    /// Its location as read ("" for none), and as shown ("No location").
    pub location: String,
    pub located: String,
    pub reachable: bool,
    /// Reachable, and its endpoints read and not being read again.
    pub ready: bool,
    /// Pinned: its patch file decides.
    pub locked: bool,
    pub can_operate: bool,
    pub can_administer: bool,
    pub editable: bool,
    /// What holds the controls back: "not reachable", "being read", "pinned", "locked",
    /// "viewer", else "". `admin_why` also "needs admin".
    pub why: String,
    pub admin_why: String,
    /// The same in a sentence (page.mjs's `WHY`), "" when nothing holds them back.
    pub why_reason: String,
    pub admin_why_reason: String,
    /// It says a device-wide fault.
    pub fault: bool,
    pub facts: Vec<Fact>,
    pub inputs: Vec<Port>,
    pub outputs: Vec<Port>,
    pub input_groups: Vec<PortGroup>,
    pub output_groups: Vec<PortGroup>,
    /// Its outputs and inputs are set by a person (a virtual card), not its hardware's.
    pub settable: bool,
    /// "Virtual card, 2 in, 4 out", "Sound device, …", or a dash while its kind is not read.
    pub card: String,
    pub sends: Vec<PageSend>,
    pub receives: Vec<PageReceive>,
    pub send_lines: Vec<PageLine>,
    pub receive_lines: Vec<PageLine>,
    pub alerts: Vec<AlertItem>,
    /// Its history, newest first.
    pub history: Vec<HistoryItem>,
    pub clock: PageClock,
    /// Channel by channel, for the phone: what it sends and where that is played, and what each
    /// of its outputs plays.
    #[cfg(feature = "phone")]
    pub sent: Vec<channels::PageChannel>,
    #[cfg(feature = "phone")]
    pub played: Vec<channels::PageChannel>,
    /// "PTP locked", and "PTP locked · Satellite clock".
    #[cfg(feature = "phone")]
    pub clock_short: String,
    #[cfg(feature = "phone")]
    pub clock_line: String,
}

/// One line of the device's history (page.mjs `engineDetail`'s `history`): its number, its
/// time (ms since 1970, 0 not known), what it is about (a send's or receive's name, "endpoint
/// n" for one gone, "engine" for the device), its text and who made it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct HistoryItem {
    pub seq: u64,
    pub time: u64,
    pub about: String,
    pub text: String,
    pub who: String,
}

/// The description kept with endpoint `id`: what stands after the first blank line of its adaptation data.
fn sdp_of(d: &Device, id: u32) -> String {
    let mut all = d.endpoints.iter().flatten();
    let its = all.find(|e| e.id_internal == id);
    let text = its.and_then(|e| std::str::from_utf8(&e.adaptation_data).ok());
    let sdp = text.and_then(|t| t.split_once("\n\n"));
    sdp.map_or(String::new(), |x| x.1.to_string())
}

/// Who made a change, as the page says it: its name; else "NMOS" or its kind in words (the
/// register's source_kind), and its address (page.mjs `sourceText`, `SOURCE_KINDS`).
pub fn source_text(s: &SourceEntry) -> String {
    if !s.name.is_empty() {
        return s.name.clone();
    }
    if s.via == VIA_NMOS && s.peer.is_empty() {
        return "NMOS, scheduled".to_string();
    }
    let what = match s.kind {
        _ if s.via == VIA_NMOS => "NMOS".to_string(),
        n => kind_text(n),
    };
    match peer_host(&s.peer) {
        "" => what,
        host => format!("{what} {host}"),
    }
}

/// The register's via "nmos".
const VIA_NMOS: u8 = 5;

/// A peer's address without its port.
fn peer_host(peer: &str) -> &str {
    let host = peer.rsplit_once(':').map_or(peer, |(h, _)| h);
    host.trim_start_matches('[').trim_end_matches(']')
}

fn kind_text(kind: u8) -> String {
    match kind {
        0 => "the device",
        1 => "local",
        2 => "anonymous",
        3 => "a paired controller",
        4 => "a site member",
        5 => "an engine",
        6 => "a token",
        255 => "other",
        n => return format!("source {n}"),
    }
    .to_string()
}

/// Seconds as the two largest units ("1 d 2 h", "4 min 10 s"); a dash when not known
/// (page.mjs `formatUptime`; past 2^53 the page reads a u64 as text, no number).
pub fn format_uptime(seconds: Option<u64>) -> String {
    let Some(mut s) = seconds.filter(|s| *s < 1 << 53) else {
        return NONE.to_string();
    };
    let mut parts: Vec<String> = Vec::new();
    for (n, word) in [(86400, "d"), (3600, "h"), (60, "min"), (1, "s")] {
        if parts.is_empty() && s < n && n > 1 {
            continue;
        }
        parts.push(format!("{} {word}", s / n));
        s %= n;
        if parts.len() == 2 {
            break;
        }
    }
    parts.join(" ")
}

/// A page's address as a link only when it is http: or https: (an engine says it; never
/// script), as written the normal way (page.mjs `webHref`); `None` otherwise.
pub fn web_href(url: &str) -> Option<String> {
    let (scheme, rest) = url.split_once("://")?;
    let host = rest.split(['/', '?', '#']).next().unwrap_or("");
    (matches!(scheme.to_ascii_lowercase().as_str(), "http" | "https") && !host.is_empty())
        .then(|| normal_url(url))
}

/// The host and port of a URL, or the text itself (page.mjs `hostOf`).
fn host_of(url: &str) -> String {
    url_authority(url).unwrap_or(url).to_string()
}

/// GetMyAccess's role in one word (page.mjs `ACCESS_WORDS`).
fn access_word(role: u8) -> String {
    match role {
        1 => "Viewer".into(),
        2 => "Operator".into(),
        3 => "Admin".into(),
        n => format!("role {n}"),
    }
}

/// OcaDeviceGenericState in one word (page.mjs `OPERATIONAL`, `operationalWord`).
fn operational_word(v: u8) -> String {
    match v {
        0 => "Normal".into(),
        1 => "Initializing".into(),
        2 => "Updating".into(),
        3 => "Fault".into(),
        4 => "Shutdown".into(),
        n => format!("state {n}"),
    }
}

/// Why a control is held back, in a sentence (page.mjs `engineView`'s `WHY`).
fn why_reason(why: &str) -> String {
    match why {
        "not reachable" => "the page cannot reach this engine now",
        "being read" => "this engine is being read",
        "pinned" => "pinned: its patch file decides, and changes are refused",
        "locked" => "locked by another controller",
        "viewer" => "your access is viewer: changes need an operator",
        "needs admin" => "your access is operator: this needs an admin",
        other => other,
    }
    .to_string()
}

/// page.mjs `capital`: the first letter upper case (the words it is given are the core's own,
/// ASCII: no Unicode case tables in the page module).
pub(super) fn capital(s: &str) -> String {
    let mut out = s.to_string();
    if let Some(f) = out.get_mut(..1) {
        f.make_ascii_uppercase();
    }
    out
}

/// A number with one decimal, as JavaScript's `toFixed(1)` rounds it (half away from zero).
fn fixed1(x: f64) -> String {
    format!("{:.1}", (x * 10.0).round() / 10.0)
}

/// A subscription's flags about its two paths (page.mjs `PATH_FLAGS`).
const NOT_PLAYED: u16 = 32;
const FIRST_DOWN: u16 = 128;
const SECOND_DOWN: u16 = 256;

fn fact(label: &str, value: impl Into<String>) -> Fact {
    Fact {
        label: label.into(),
        value: value.into(),
        href: None,
        problem: false,
    }
}

/// `facts` that say something (feature `phone`): a value that is not known has no line of its own.
#[cfg(feature = "phone")]
pub fn told(facts: Vec<Fact>) -> Vec<Fact> {
    facts.into_iter().filter(|f| f.value != NONE).collect()
}

/// The outputs `indices` of `d` in a line, each sound device's by its own numbers (feature `phone`):
/// "Apps 1-2, Speakers 1".
#[cfg(feature = "phone")]
fn outputs_line(d: &Device, word: &str, indices: &[u16]) -> String {
    let mut groups: Vec<(&str, Vec<u16>)> = Vec::new();
    for &i in indices {
        let (name, n) = match d.output_group(i) {
            Some(g) if g.kind != 0 => (g.name.as_str(), i.saturating_sub(g.first) + 1),
            _ => (word, i),
        };
        match groups.iter_mut().find(|g| g.0 == name) {
            Some(g) => g.1.push(n),
            None => groups.push((name, vec![n])),
        }
    }
    let said: Vec<String> = groups
        .iter()
        .map(|(name, of)| format!("{name} {}", channel_ranges(of)))
        .collect();
    said.join(", ")
}

fn groups(kind: Option<ChannelKind>, ports: &[Port], word: &str) -> Vec<PortGroup> {
    let _ = word;
    if ports.is_empty() {
        return Vec::new();
    }
    vec![PortGroup {
        kind: kind.map(ChannelKind::word).unwrap_or("").to_string(),
        #[cfg(feature = "phone")]
        shown: port_shown(ports, 1, "", word),
        ports: ports.to_vec(),
    }]
}

/// The outputs, those of each sound device apart; the Speakers say which one they are now.
fn output_groups(d: &Device, ports: &[Port]) -> Vec<PortGroup> {
    let of = |g: &OutputGroupEntry| {
        let mine = |p: &&Port| d.output_group(p.index).is_some_and(|x| x.first == g.first);
        let kind = match (g.kind, g.now.as_str()) {
            _ if super::matrix::first_of(g) != g.first => super::matrix::output_fault(g),
            (0, _) => channel_kind(d)
                .map(ChannelKind::word)
                .unwrap_or("")
                .to_string(),
            (_, "") => g.name.clone(),
            (_, now) => format!("{}: now {now}", g.name),
        };
        let ports: Vec<Port> = ports.iter().filter(mine).cloned().collect();
        PortGroup {
            kind,
            #[cfg(feature = "phone")]
            shown: port_shown(
                &ports,
                g.first,
                &g.name,
                if g.kind == 0 { "Out" } else { &g.name },
            ),
            ports,
        }
    };
    if d.output_groups.is_empty() {
        return groups(channel_kind(d), ports, "Out");
    }
    let all = d.output_groups.iter().map(of);
    all.filter(|g| !g.ports.is_empty()).collect()
}

/// Why nothing of `d` can be changed from here now, in one word; "" when it can.
pub(super) fn why_not(d: &Device) -> &'static str {
    if !d.reachable {
        "not reachable"
    } else if d.endpoints.is_none() || d.endpoints_stale {
        "being read"
    } else if pinned(d) {
        "pinned"
    } else if d.access.is_some_and(|a| a.locked) {
        "locked"
    } else if d.access.is_some_and(|a| a.role < 2) {
        "viewer"
    } else {
        ""
    }
}

/// Why nothing can be routed to `d` whoever presses, though it answers and is read (feature
/// `phone`): known before a press, and said there, not after TAKE.
#[cfg(feature = "phone")]
pub fn held_back(d: &Device) -> Option<String> {
    use crate::words::screen;
    let sentence = match why_not(d) {
        "pinned" => screen::APP_PINNED,
        "locked" => screen::APP_LOCKED,
        "viewer" => screen::APP_VIEWER,
        _ => return None,
    };
    let device = super::short_name(&d.shown_name());
    Some(crate::words::fill(sentence, &[("device", &device)]))
}

/// Engine `id` opened (page.mjs `engineDetail`), or `None` for a device that is no engine.
/// What it can be asked to change follows its access (a viewer changes nothing, an operator
/// routes, an admin also renames and sets the clock) and its patch (pinned: nothing).
pub fn device_page(m: &Matrix, devices: &[Device], id: &str) -> Option<DevicePage> {
    let d = devices.iter().find(|d| d.id == id && d.is_engine())?;
    let locked = pinned(d);
    let ready = d.reachable && d.endpoints.is_some() && !d.endpoints_stale;
    let role = d.access.map_or(3, |a| a.role);
    let why = why_not(d);
    let can_operate = why.is_empty();
    let can_administer = can_operate && role >= 3;
    let admin_why = if !why.is_empty() {
        why
    } else if role < 3 {
        "needs admin"
    } else {
        ""
    };
    let fault = !d.device_states.is_empty();
    let state = if fault {
        let each: Vec<String> = d
            .device_states
            .iter()
            .map(|s| {
                if s.text.is_empty() {
                    format!("state {}", s.code)
                } else {
                    s.text.clone()
                }
            })
            .collect();
        format!("Fault: {}", each.join(", "))
    } else if let Some(op) = d.operational.filter(|&op| op != 0) {
        operational_word(op)
    } else if d.device_states_read || d.operational.is_some() {
        "Normal".to_string()
    } else {
        NONE.to_string()
    };
    let or_none = |s: &str| {
        if s.is_empty() {
            NONE.to_string()
        } else {
            s.to_string()
        }
    };
    let info = d.info.as_ref();
    let page = match web_href(&d.web_url) {
        _ if d.web_url.is_empty() => fact("Page", NONE),
        href => Fact {
            href,
            ..fact("Page", d.web_url.clone())
        },
    };
    let metrics = match web_href(&d.metrics_url) {
        Some(href) if !d.metrics_url.is_empty() => Fact {
            href: Some(href),
            ..fact("Metrics", d.metrics_url.clone())
        },
        _ => fact("Metrics", NONE),
    };
    let mut facts = vec![
        fact("Model", or_none(&d.model)),
        fact("Version", or_none(&d.version)),
        fact(
            "Device ID",
            info.filter(|i| i.aid != [0; 16])
                .map_or(NONE.to_string(), |i| crate::ident::hex(&i.aid)),
        ),
        fact("Address", or_none(&host_of(&d.id))),
        page,
        metrics,
        fact(
            "Uptime",
            info.map_or(NONE.to_string(), |i| format_uptime(Some(i.uptime_s))),
        ),
        Fact {
            problem: fault,
            ..fact("State", if d.reachable { state } else { NONE.into() })
        },
        fact(
            "Access",
            d.access.map_or(NONE.to_string(), |a| access_word(a.role)),
        ),
    ];
    if locked {
        facts.push(fact("Patch", "Pinned"));
    }

    let (outputs, inputs) = ports_of(d);
    let has_in = |i: u16| inputs.iter().any(|p| p.index == i);
    let out_name = |i: u16| outputs.iter().find(|p| p.index == i).map(|p| &p.name);
    let kind = channel_kind(d);
    let send_list = sends_of(d);
    // The names every engine receives; none when one of them cannot say.
    let mut received = Some(Vec::new());
    for x in devices.iter().filter(|x| x.engine != Some(false)) {
        let read = x.reachable && x.endpoints.is_some() && !x.endpoints_stale;
        match &mut received {
            Some(r) if read => r.extend(subscriptions_of(x).into_iter().map(|s| s.name)),
            _ => received = None,
        }
    }
    let sends: Vec<PageSend> = send_list
        .iter()
        .map(|s| PageSend {
            id: s.id,
            name: s.name.clone(),
            channels: s.inputs.len() as u16,
            inputs: s
                .inputs
                .iter()
                .map(|&index| InputPick {
                    index,
                    missing: index != 0 && !has_in(index),
                })
                .collect(),
            destination: or_none(&s.destination),
            sdp: sdp_of(d, s.id),
            on: s.fine.is_none_or(|f| f != 0),
            silent: s.fine == Some(0) && received.as_ref().is_some_and(|r| !r.contains(&s.name)),
            words: s.fine.map_or(NONE.to_string(), |f| capital(&send_text(f))),
            problem: s.fine.is_some_and(|f| f > 2),
        })
        .collect();

    let subs = subscriptions_of(d);
    let mut receives: Vec<PageReceive> = Vec::new();
    let mut receive_lines: Vec<PageLine> = Vec::new();
    for s in &subs {
        let status = sub_status(d, s);
        let mut map: Vec<(u16, u16)> = s
            .map
            .iter()
            .filter(|(_, p)| is_output(p))
            .map(|(ch, p)| (*ch, p.index))
            .collect();
        sort_with(&mut map, |a, b| a.1.cmp(&b.1).then(a.0.cmp(&b.0)));
        let said: Vec<String> = map
            .iter()
            .map(|&(ch, i)| match out_name(i) {
                Some(n) => format!("{ch} → {n}"),
                None => format!("{ch} → Out {i} (missing)"),
            })
            .collect();
        let st = d.states.iter().find(|x| x.endpoint == s.id);
        let delay = match st {
            Some(x) if x.delay_ms > 0.0 => format!("{} ms", fixed1(f64::from(x.delay_ms))),
            _ => NONE.to_string(),
        };
        let chosen =
            |l: &&super::LatencyEntry| l.kind == latency_kind::LINK_OFFSET && l.endpoint == s.id;
        let delay_set = d.latencies.iter().find(chosen);
        let delay_set = delay_set.map_or(String::new(), |l| (f64::from(l.us) / 1000.0).to_string());
        let flags = st.map_or(0, |x| x.flags);
        let path2 = s.second.as_ref().map(|two| {
            let words: Vec<&str> = [
                (NOT_PLAYED, "not played"),
                (FIRST_DOWN, "path 1 down"),
                (SECOND_DOWN, "path 2 down"),
            ]
            .into_iter()
            .filter(|(bit, _)| flags & bit != 0)
            .map(|(_, w)| w)
            .collect();
            Path2 {
                id: two.id,
                destination: or_none(&two.destination),
                problem: !words.is_empty(),
                words: words.join(", "),
            }
        });
        let name = display_name(&s.name);
        let indices: Vec<u16> = map.iter().map(|&(_, i)| i).collect();
        let line_words = if indices.is_empty() {
            status.words.clone()
        } else {
            let k = kind.map_or("Out", ChannelKind::word);
            #[cfg(feature = "phone")]
            let said = format!("{} → {}", status.words, outputs_line(d, k, &indices));
            #[cfg(not(feature = "phone"))]
            let said = format!("{} → {k} {}", status.words, channel_ranges(&indices));
            said
        };
        receive_lines.push(PageLine {
            name: name.clone(),
            words: line_words,
            mark: Some(status.kind),
            opens: indices.iter().min().map(|&output| Target::Value {
                of: ValueOf::Receive {
                    device: d.id.clone(),
                    output,
                },
            }),
        });
        receives.push(PageReceive {
            id: s.id,
            name,
            label: s.label.clone(),
            outputs: if said.is_empty() {
                NONE.to_string()
            } else {
                said.join(", ")
            },
            path2,
            in_set: s.set_id != 0,
            delay,
            delay_set,
            on: s.on,
            words: status.words,
            problem: status.kind.is_problem(),
            replaced: super::replaced::asked_text(d, s.id).to_string(),
            settle: super::replaced::settle(d, s.id),
        });
    }
    sort_with(&mut receive_lines, |a, b| name_order(&a.name, &b.name));

    let mut send_lines: Vec<PageLine> = send_list
        .iter()
        .zip(&sends)
        .map(|(s, p)| {
            let k = kind.map_or("In", ChannelKind::word);
            PageLine {
                name: s.name.clone(),
                words: format!(
                    "{} ch · {k} {} · {}",
                    s.inputs.len(),
                    channel_ranges(
                        &s.inputs
                            .iter()
                            .copied()
                            .filter(|i| *i != 0)
                            .collect::<Vec<_>>()
                    ),
                    p.words
                ),
                mark: s.fine.map(|f| match f {
                    0 => StatusKind::Off,
                    1 => StatusKind::Playing,
                    2 => StatusKind::Unknown,
                    _ => StatusKind::NoSound,
                }),
                opens: (!s.inputs.is_empty()).then(|| Target::Value {
                    of: ValueOf::Send {
                        name: s.name.clone(),
                        destination: s.destination.clone(),
                        channel: 1,
                    },
                }),
            }
        })
        .collect();
    sort_with(&mut send_lines, |a, b| name_order(&a.name, &b.name));

    // Every engine is a Receive device of the matrix, which holds its location as shown.
    let located = m
        .receives
        .iter()
        .flat_map(|l| &l.devices)
        .find(|x| x.key == d.id)
        .map(|x| x.located.clone())
        .unwrap_or_else(|| Location::of(d).shown());
    // The card's own: the computer's other outputs are beside it.
    let own = |p: &&Port| d.output_group(p.index).is_none_or(|g| g.kind == 0);
    let outs = outputs.iter().filter(own).count();
    let card = match kind {
        Some(ChannelKind::App) => {
            format!("Virtual card, {} in, {} out", inputs.len(), outs)
        }
        Some(ChannelKind::Jack) => {
            format!("Sound device, {} in, {} out", inputs.len(), outs)
        }
        None => NONE.to_string(),
    };
    // The card, right after the model (the approved mockup's facts).
    facts.insert(1, fact("Card", card.clone()));
    // Only where it is told: an engine with no input open, or an older one, says none.
    if let Some(l) = d.latencies.iter().find(|l| l.kind == latency_kind::INPUT) {
        facts.insert(
            2,
            fact("Input delay", format!("{} ms", f64::from(l.us) / 1000.0)),
        );
    }
    let about = |id: u32| {
        receives
            .iter()
            .find(|r| r.id == id)
            .map(|r| r.name.clone())
            .or_else(|| sends.iter().find(|s| s.id == id).map(|s| s.name.clone()))
            .unwrap_or_else(|| format!("endpoint {id}"))
    };
    let history = d
        .history
        .iter()
        .map(|h| HistoryItem {
            seq: h.seq,
            time: time_ms(&h.time),
            about: if h.endpoint == 0 {
                "engine".into()
            } else {
                about(h.endpoint)
            },
            text: h.line.clone(),
            who: source_text(&h.source),
        })
        .collect();
    #[cfg(feature = "phone")]
    let (clock_short, clock_line) = {
        let engines: Vec<&Device> = devices.iter().filter(|x| x.is_engine()).collect();
        channels::clock(d, &super::clocks::clock_ranking(&engines))
    };
    Some(DevicePage {
        #[cfg(feature = "phone")]
        sent: channels::sent(m, devices, d),
        #[cfg(feature = "phone")]
        played: channels::played(m, d),
        #[cfg(feature = "phone")]
        clock_short,
        #[cfg(feature = "phone")]
        clock_line,
        clock: page_clock(d, devices, can_administer),
        history,
        id: d.id.clone(),
        name: d.shown_name(),
        location: d.role.clone().unwrap_or_default(),
        located,
        reachable: d.reachable,
        ready,
        locked,
        can_operate,
        can_administer,
        editable: can_operate,
        why: why.to_string(),
        admin_why: admin_why.to_string(),
        why_reason: if why.is_empty() {
            String::new()
        } else {
            why_reason(why)
        },
        admin_why_reason: if admin_why.is_empty() {
            String::new()
        } else {
            why_reason(admin_why)
        },
        fault,
        facts,
        input_groups: groups(kind, &inputs, "In"),
        output_groups: output_groups(d, &outputs),
        settable: kind == Some(ChannelKind::App),
        card,
        inputs,
        outputs,
        sends,
        receives,
        send_lines,
        receive_lines,
        alerts: alert_list(std::slice::from_ref(d)),
    })
}

/// What a device with no page is (feature `phone`): what is drawn in place of its page.
#[cfg(feature = "phone")]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum NoPageKind {
    /// Not among the devices any more.
    Gone,
    /// Its address is known, and it has not answered.
    NotReached,
    /// It answered and is being read.
    BeingRead,
    /// An AES70 device that is no Anyway engine.
    NotEngine,
    /// A Dante device an engine found.
    Dante,
}

/// Device `id` has no page (feature `phone`): what it is, and the words drawn in its page's
/// place.
#[cfg(feature = "phone")]
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct NoPage {
    pub kind: NoPageKind,
    pub words: String,
}

/// Why device `id` has no page (feature `phone`); none when it has one ([`device_page`]).
#[cfg(feature = "phone")]
pub fn no_page(devices: &[Device], id: &str) -> Option<NoPage> {
    let said = |kind, words: String| Some(NoPage { kind, words });
    if let Some(x) = super::dante_found(devices).into_iter().find(|x| x.id == id) {
        return said(
            NoPageKind::Dante,
            format!(
                "{} is a Dante device: it is set up in Dante Controller",
                display_name(&x.name)
            ),
        );
    }
    let Some(d) = devices.iter().find(|d| d.id == id) else {
        return said(NoPageKind::Gone, "This device is gone".into());
    };
    let name = d.shown_name();
    match d.engine {
        Some(true) => None,
        Some(false) => said(
            NoPageKind::NotEngine,
            format!("{name} is an AES70 device, not an Anyway engine: it has no page here"),
        ),
        None if d.reachable => said(NoPageKind::BeingRead, format!("{name} is being read")),
        None => said(
            NoPageKind::NotReached,
            format!("{name} has not answered yet"),
        ),
    }
}

#[cfg(test)]
mod tests;

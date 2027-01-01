// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

//! The routing model's JavaScript exports: JSON strings in and out, in the shapes page.mjs's
//! functions give, so that the page's functions become thin calls into the core. A bad input
//! gives `{"error": "..."}`, never a panic.
//!
//! Each export wraps a plain `…_json` function, which the native tests call.

use anyway_control_device::model::{OcaMediaStreamEndpoint, OcaPortID, OcaStatus};
use anyway_control_device::ocp1::{from_bytes, to_bytes};
use anyway_control_face::wire::{FoundDeviceEntry, StreamSeenEntry, TakeAnswerEntry};
use anyway_route_core::ident;
use anyway_route_core::levels;
use anyway_route_core::view::clocks::ClockOptions;
use anyway_route_core::view::matrix::MatrixOptions;
use anyway_route_core::view::trace_view::TraceViewOptions;
use anyway_route_core::view::tree::TreeOptions;
use anyway_route_core::view::{
    self, fold, location, lock, matrix, status, take, trace_view, tree, AdaptationKind, Call,
    Device, Plan,
};
use serde_json::{json, Value};
use std::collections::BTreeSet;
use std::rc::Rc;
use wasm_bindgen::prelude::*;

use crate::peer;

fn error(why: impl std::fmt::Display) -> String {
    json!({ "error": why.to_string() }).to_string()
}

fn port_json(p: &OcaPortID) -> Value {
    json!({ "Direction": p.direction as u8, "Index": p.index })
}

fn map_json(map: &[(u16, OcaPortID)]) -> Value {
    Value::Array(
        map.iter()
            .map(|(ch, p)| json!([ch, port_json(p)]))
            .collect(),
    )
}

/// An endpoint as the page's `newSubscription` writes one.
fn endpoint_json(e: &OcaMediaStreamEndpoint) -> Value {
    json!({
        "IDInternal": e.id_internal,
        "IDExternal": [],
        "Direction": e.direction as u8,
        "UserLabel": e.user_label,
        "NetworkAssignmentIDs": [],
        "StreamModeCapabilityIDs": [],
        "ClockONo": 0,
        "ChannelMapDynamic": true,
        "ChannelMap": map_json(&e.channel_map.0),
        "AlignmentLevel": 0,
        "CurrentStreamMode": { "FrameFormat": 0, "EncodingType": "", "SamplingRate": 0, "ChannelCount": 0, "PacketTime": 0 },
        "SecurityType": 0,
        "StreamCastMode": e.stream_cast_mode as u8,
        "AdaptationData": e.adaptation_data,
        "RedundantSetID": e.redundant_set_id,
    })
}

/// A plan as the page's `{ops: [{method, args, kept?}]}` or `{error}`.
pub(crate) fn plan_value(plan: &Plan) -> Value {
    match plan {
        Err(why) => json!({ "error": why }),
        Ok(calls) => {
            let ops: Vec<Value> = calls
                .iter()
                .map(|c| match c {
                    Call::SetMap { id, map, kept } if kept.is_empty() => {
                        json!({ "method": "SetEndpointChannelMap", "args": [id, map_json(map)] })
                    }
                    Call::SetMap { id, map, kept } => json!({
                        "method": "SetEndpointChannelMap",
                        "args": [id, map_json(map)],
                        "kept": map_json(kept),
                    }),
                    Call::Add { endpoint } => {
                        json!({ "method": "AddEndpoint", "args": [endpoint_json(endpoint), "Running"] })
                    }
                    Call::Delete { id } => json!({ "method": "DeleteEndpoint", "args": [id] }),
                    Call::DanteRoute {
                        uid,
                        channel,
                        source,
                    } => json!({
                        "method": "SetDanteRoute",
                        "args": [peer::hex(uid), channel, {
                            "stream": source.stream,
                            "origin": source.origin,
                            "session": source.session.to_string(),
                            "channel": source.channel,
                        }],
                    }),
                    Call::Start { id } => {
                        json!({ "method": "ApplyEndpointCommand", "args": [id, "Start"] })
                    }
                })
                .collect();
            json!({ "ops": ops })
        }
    }
}

pub(crate) fn with_peer(peer: &str, f: impl FnOnce(&Device) -> Value) -> String {
    match peer::device(peer) {
        Ok(d) => f(&d).to_string(),
        Err(e) => error(e),
    }
}

// ---------------------------------------------------------------------
// Per engine.

pub(crate) fn ports_of_json(peer: &str) -> String {
    with_peer(peer, |d| {
        let (outputs, inputs) = view::ports_of(d);
        let list = |v: Vec<view::Port>| -> Value {
            v.into_iter()
                .map(|p| json!({ "index": p.index, "name": p.name }))
                .collect()
        };
        json!({ "outputs": list(outputs), "inputs": list(inputs) })
    })
}

pub(crate) fn subscriptions_of_json(peer: &str) -> String {
    with_peer(peer, |d| {
        view::subscriptions_of(d)
            .into_iter()
            .map(|s| {
                json!({
                    "id": s.id,
                    "name": s.name,
                    "destination": s.destination,
                    "map": map_json(&s.map),
                    "redundant": s.set_id != 0,
                    "setId": s.set_id,
                    "label": s.label,
                    "adaptation": s.adaptation,
                    "second": s.second.map(|x| json!({ "id": x.id, "destination": x.destination })),
                    "on": s.on,
                })
            })
            .collect()
    })
}

pub(crate) fn sends_of_json(peer: &str) -> String {
    with_peer(peer, |d| {
        view::sends_of(d)
            .into_iter()
            .map(|s| {
                json!({ "id": s.id, "name": s.name, "destination": s.destination, "inputs": s.inputs, "fine": s.fine })
            })
            .collect()
    })
}

pub(crate) fn orphan_ids_json(peer: &str) -> String {
    with_peer(peer, |d| json!(view::orphan_ids(d)))
}

pub(crate) fn free_set_id_json(peer: &str) -> String {
    with_peer(peer, |d| json!(view::free_set_id(d)))
}

pub(crate) fn route_plan_json(
    peer: &str,
    of: (&str, &str, bool),
    channel: u16,
    output: u16,
    on: bool,
) -> String {
    with_peer(peer, |d| {
        plan_value(&view::route_planned(d, of, channel, output, on).map(|p| p.0))
    })
}

pub(crate) fn pick_plan_json(peer: &str, send: u32, k: u16, input: u16) -> String {
    with_peer(peer, |d| plan_value(&view::pick_plan(d, send, k, input)))
}

pub(crate) fn missing_inputs_json(peer: &str, map: &str, k: u16) -> String {
    let map = match peer::map(map) {
        Ok(m) => m,
        Err(e) => return error(e),
    };
    match peer::device(peer) {
        Ok(d) => view::missing_inputs_of(&d, &map, k).unwrap_or_default(),
        Err(e) => error(e),
    }
}

/// Why send map `map` cannot be given again (its channels other than `k` on an input gone), or "".
#[wasm_bindgen(js_name = missingInputs)]
pub fn missing_inputs(peer: &str, map: &str, k: u16) -> String {
    missing_inputs_json(peer, map, k)
}

#[wasm_bindgen(js_name = portsOf)]
pub fn ports_of(peer: &str) -> String {
    ports_of_json(peer)
}

#[wasm_bindgen(js_name = subscriptionsOf)]
pub fn subscriptions_of(peer: &str) -> String {
    subscriptions_of_json(peer)
}

#[wasm_bindgen(js_name = sendsOf)]
pub fn sends_of(peer: &str) -> String {
    sends_of_json(peer)
}

#[wasm_bindgen(js_name = orphanIds)]
pub fn orphan_ids(peer: &str) -> String {
    orphan_ids_json(peer)
}

#[wasm_bindgen(js_name = freeSetId)]
pub fn free_set_id(peer: &str) -> String {
    free_set_id_json(peer)
}

#[wasm_bindgen(js_name = routePlan)]
pub fn route_plan(
    peer: &str,
    name: &str,
    to: &str,
    shared: bool,
    channel: u16,
    output: u16,
    on: bool,
) -> String {
    route_plan_json(peer, (name, to, shared), channel, output, on)
}

#[wasm_bindgen(js_name = pickPlan)]
pub fn pick_plan(peer: &str, send: u32, k: u16, input: u16) -> String {
    pick_plan_json(peer, send, k, input)
}

// ---------------------------------------------------------------------
// Pure.

pub(crate) fn parse_adaptation_json(bytes: &[u8]) -> String {
    match view::read_adaptation(bytes) {
        None => "null".to_string(),
        Some(a) => json!({
            "kind": match a.kind { AdaptationKind::Stream => "stream", AdaptationKind::Send => "send" },
            "name": a.name,
            "identity": a.identity,
            "destination": a.destination,
        })
        .to_string(),
    }
}

pub(crate) fn name_problem_json(name: &str) -> String {
    view::name_problem(name).unwrap_or("").to_string()
}

pub(crate) fn new_subscription_json(
    name: &str,
    map: &str,
    set_id: u16,
    label: &str,
    adaptation: &str,
) -> String {
    let map = match peer::map(map) {
        Ok(m) => m,
        Err(e) => return error(e),
    };
    let mut e = view::new_subscription(name, map, set_id);
    e.user_label = label.to_string();
    if let Ok(Some(bytes)) =
        peer::read_with(adaptation, |v| peer::option(v, |x| peer::seq(x, peer::u8_)))
    {
        e.adaptation_data = bytes;
    }
    endpoint_json(&e).to_string()
}

/// The words of a refusal named in `text` ("answered Locked"), else the text cut to 200
/// characters, else "it failed".
pub(crate) fn refusal_text_json(text: &str) -> String {
    let named = text.split("answered ").skip(1).find_map(|rest| {
        let name: String = rest
            .chars()
            .take_while(|c| c.is_ascii_alphabetic())
            .collect();
        Some(match name.as_str() {
            "ParameterOutOfRange" => OcaStatus::ParameterOutOfRange,
            "ParameterError" => OcaStatus::ParameterError,
            "BufferOverflow" => OcaStatus::BufferOverflow,
            "DeviceError" => OcaStatus::DeviceError,
            "NotImplemented" => OcaStatus::NotImplemented,
            "Locked" => OcaStatus::Locked,
            "Timeout" => OcaStatus::Timeout,
            "PermissionDenied" => OcaStatus::PermissionDenied,
            _ => return None,
        })
    });
    if let Some(status) = named {
        return view::refusal_text(status);
    }
    let cut: String = text.chars().take(200).collect();
    if cut.is_empty() {
        "it failed".to_string()
    } else {
        cut
    }
}

pub(crate) fn map_key_json(map: &str) -> String {
    match peer::map(map) {
        Ok(m) => view::map_key(&m)
            .iter()
            .map(|(ch, dir, index)| format!("{ch}:{dir}:{index}"))
            .collect::<Vec<_>>()
            .join(","),
        Err(e) => error(e),
    }
}

#[wasm_bindgen(js_name = parseAdaptation)]
pub fn parse_adaptation(bytes: &[u8]) -> String {
    parse_adaptation_json(bytes)
}

#[wasm_bindgen(js_name = nameProblem)]
pub fn name_problem(name: &str) -> String {
    name_problem_json(name)
}

#[wasm_bindgen(js_name = newSubscription)]
pub fn new_subscription(
    name: &str,
    map: &str,
    set_id: u16,
    label: &str,
    adaptation: &str,
) -> String {
    new_subscription_json(name, map, set_id, label, adaptation)
}

#[wasm_bindgen(js_name = refusalText)]
pub fn refusal_text(text: &str) -> String {
    refusal_text_json(text)
}

#[wasm_bindgen(js_name = displayName)]
pub fn display_name(name: &str) -> String {
    view::display_name(name)
}

#[wasm_bindgen(js_name = isBlank)]
pub fn is_blank(name: &str) -> bool {
    view::is_blank(name)
}

/// -1, 0 or 1.
#[wasm_bindgen(js_name = nameOrder)]
pub fn name_order(a: &str, b: &str) -> i32 {
    view::name_order(a, b) as i32
}

#[wasm_bindgen(js_name = mapKey)]
pub fn map_key(map: &str) -> String {
    map_key_json(map)
}

// ---------------------------------------------------------------------
// Live state.

/// The page's rise: lost and late together, as `lost`.
fn rise_value(c: &status::Counts, dropping: Option<bool>) -> Value {
    let mut v =
        json!({ "resyncs": c.resyncs, "lost": c.lost_or_late(), "gaps": c.gaps, "ms": c.ms });
    if let Some(d) = dropping {
        v["dropping"] = json!(d);
    }
    v
}

pub(crate) fn counter_rises_json(before: &str, after: &str, ms: f64) -> String {
    let (Ok(a), Ok(b)) = (peer::counters(before), peer::counters(after)) else {
        return error("not a list of counts");
    };
    let out: Vec<Value> = status::counter_rises(&a, &b, ms.max(0.0) as u64)
        .iter()
        .map(|(id, c)| json!([id, rise_value(c, Some(status::meets_dropout_rule(c)))]))
        .collect();
    Value::Array(out).to_string()
}

pub(crate) fn window_rises_json(reads: &str) -> String {
    let Ok(r) = peer::reads(reads) else {
        return error("not a list of reads");
    };
    let out: Vec<Value> = status::window_rises(&r)
        .iter()
        .map(|(id, c)| json!([id, rise_value(c, None)]))
        .collect();
    Value::Array(out).to_string()
}

fn read_value(r: &status::CounterRead) -> Value {
    json!({ "at": r.at_ms, "entries": r.entries.iter().map(|e| json!({
        "id": e.id, "lost": e.lost, "late": e.late, "gaps": e.gaps, "resyncs": e.resyncs,
    })).collect::<Vec<_>>() })
}

pub(crate) fn take_read_json(reads: &str, read: &str) -> String {
    let (Ok(mut v), Ok(r)) = (peer::reads(reads), peer::read(read)) else {
        return error("not a read");
    };
    status::take_read(&mut v, r);
    Value::Array(v.iter().map(read_value).collect()).to_string()
}

#[wasm_bindgen(js_name = counterRises)]
pub fn counter_rises(before: &str, after: &str, ms: f64) -> String {
    counter_rises_json(before, after, ms)
}

#[wasm_bindgen(js_name = windowRises)]
pub fn window_rises(reads: &str) -> String {
    window_rises_json(reads)
}

pub(crate) fn link_summary_json(devices: &str, utc_offset_min: f64) -> String {
    use anyway_route_core::view::link::{link_summary, LinkDevice, LinkSign, LinkState};
    // Read and written as plain JSON values, as the rest of this file does: the types' own
    // (de)serialisers would be built into the page a second time, for some 8,000 bytes.
    let Ok(Value::Array(list)) = serde_json::from_str::<Value>(devices) else {
        return error("not a list of devices");
    };
    let state = |v: &Value| match v.as_str() {
        Some("live") => Some(LinkState::Live),
        Some("connecting") => Some(LinkState::Connecting),
        Some("lost") => Some(LinkState::Lost),
        _ => None,
    };
    let mut d = Vec::with_capacity(list.len());
    for v in &list {
        let (Some(name), Some(state)) = (v["name"].as_str(), state(&v["state"])) else {
            return error("not a list of devices");
        };
        d.push(LinkDevice {
            name: name.to_string(),
            state,
            since_ms: v["since_ms"].as_u64(),
            waited_ms: v["waited_ms"].as_u64().unwrap_or(0),
            connected: v["connected"].as_bool().unwrap_or(false),
            gone: v["gone"].as_str().unwrap_or("").to_string(),
            model: v["model"].as_str().unwrap_or("").to_string(),
            version: v["version"].as_str().unwrap_or("").to_string(),
        });
    }
    let words = |s: LinkState| match s {
        LinkState::Live => "live",
        LinkState::Connecting => "connecting",
        LinkState::Lost => "lost",
    };
    let sum = link_summary(&d, utc_offset_min as i32);
    let lines: Vec<Value> = sum
        .devices
        .iter()
        .map(|l| {
            json!({ "name": l.name, "state": words(l.state), "since_ms": l.since_ms,
                "connected": l.connected, "gone": l.gone, "said": l.said, "text": l.text })
        })
        .collect();
    let sign = match sum.state {
        LinkSign::Good => "good",
        LinkSign::Degraded => "degraded",
        LinkSign::Lost => "lost",
        LinkSign::Searching => "searching",
        LinkSign::None => "none",
    };
    json!({ "state": sign, "name": sum.name, "word": sum.word, "text": sum.text,
        "spoken": sum.spoken, "count": sum.count, "remove": view::link::REMOVE,
        "removeAll": sum.remove_all, "behind": sum.behind, "show": view::link::SHOW,
        "devices": lines })
    .to_string()
}

/// The sign's word while the page reads what came while it was stopped (view::link::CHECKING).
#[wasm_bindgen(js_name = linkChecking)]
pub fn link_checking() -> String {
    anyway_route_core::view::link::CHECKING.to_string()
}

/// What is said when another device answers at the page's address
/// (view::link::handed_on_words).
#[wasm_bindgen(js_name = handedOnWords)]
pub fn handed_on_words(now: &str, was: &str) -> String {
    anyway_route_core::view::link::handed_on_words(now, was)
}

/// The link sign: its state, words and list (view::link::link_summary). `devices` is a JSON
/// list of `{ name, state: "live"|"connecting"|"lost", since_ms, waited_ms, connected, model,
/// version }`.
#[wasm_bindgen(js_name = linkSummary)]
pub fn link_summary(devices: &str, utc_offset_min: f64) -> String {
    link_summary_json(devices, utc_offset_min)
}

#[wasm_bindgen(js_name = takeRead)]
pub fn take_read(reads: &str, read: &str) -> String {
    take_read_json(reads, read)
}

// ---------------------------------------------------------------------
// Devices found and addresses.

pub(crate) fn found_devices_json(list: &str, engines: &str) -> String {
    let (list, engines) = match (peer::devices(list), peer::devices(engines)) {
        (Ok(l), Ok(e)) => (l, e),
        (Err(e), _) | (_, Err(e)) => return error(e),
    };
    let refs: Vec<&Device> = engines.iter().collect();
    let out: Vec<Value> = matrix::found_devices(&list, &refs)
        .into_iter()
        .map(|f| {
            if f.dante {
                json!({ "host": f.host, "name": f.name, "dante": true, "clock": f.clock })
            } else {
                json!({ "host": f.host, "name": f.name })
            }
        })
        .collect();
    Value::Array(out).to_string()
}

/// The devices found that are no engine the page has (`list` and `engines`: peer snapshots), as
/// the page's `foundDevices` gave them: `[{host, name}]`, a Dante device `{host, name, dante,
/// clock}`.
#[wasm_bindgen(js_name = foundDevices)]
pub fn found_devices(list: &str, engines: &str) -> String {
    found_devices_json(list, engines)
}

/// A URL as compared (view::matrix::normal_url).
#[wasm_bindgen(js_name = normalUrl)]
pub fn normal_url(url: &str) -> String {
    matrix::normal_url(url)
}

/// The host of an address or URL (view::address_host).
#[wasm_bindgen(js_name = addressHost)]
pub fn address_host(address: &str) -> String {
    view::address_host(address).to_string()
}

/// A Dante device's PTP clock identity from its device ID (32 hex digits), or "".
#[wasm_bindgen(js_name = danteClockIdentity)]
pub fn dante_clock_identity(aid: &str) -> String {
    let a = aid.to_ascii_lowercase();
    if a.len() != 32 || !a.bytes().all(|b| b.is_ascii_hexdigit()) {
        return String::new();
    }
    let mut bytes = [0u8; 16];
    for (i, b) in bytes.iter_mut().enumerate() {
        *b = u8::from_str_radix(&a[2 * i..2 * i + 2], 16).unwrap_or(0);
    }
    matrix::dante_clock_identity(&bytes)
}

// ---------------------------------------------------------------------
// Levels.

/// What each channel's meter shows, of a list of peak and RMS readings as an engine tells it
/// (`levels::Presence::code`: 0 not measured, 1 silent, 2 to 13 signal, 255 clip).
#[wasm_bindgen(js_name = levelCodes)]
pub fn level_codes(readings: &[f64]) -> Vec<u8> {
    levels::codes(readings)
}

/// A channel's level in words ("-18 dBFS peak, -24 RMS", "silent", "not measured").
#[wasm_bindgen(js_name = levelWords)]
pub fn level_words(peak_db: f64, rms_db: f64) -> String {
    levels::words(peak_db, rms_db)
}

// ---------------------------------------------------------------------
// Location.

fn location_value(l: &location::Location) -> Value {
    json!({ "levels": l.0, "text": l.text(), "shown": l.shown(), "key": l.key() })
}

#[wasm_bindgen(js_name = locationParse)]
pub fn location_parse(text: &str) -> String {
    location_value(&location::Location::parse(text)).to_string()
}

pub(crate) fn location_suggest_json(peers: &str, except: &str, typed: &str) -> String {
    match peer::devices(peers) {
        Ok(d) => json!(location::suggest(&d, except, typed)).to_string(),
        Err(e) => error(e),
    }
}

pub(crate) fn location_question_json(peers: &str, except: &str, typed: &str) -> String {
    match peer::devices(peers) {
        Ok(d) => json!(location::question(&d, except, typed)).to_string(),
        Err(e) => error(e),
    }
}

/// What to offer while a location is typed for device `except`: `[{text, parent, last, inUse}]`.
#[wasm_bindgen(js_name = locationSuggest)]
pub fn location_suggest(peers_json: &str, except: &str, typed: &str) -> String {
    location_suggest_json(peers_json, except, typed)
}

/// The near-duplicate question for what is typed, or `null`.
#[wasm_bindgen(js_name = locationQuestion)]
pub fn location_question(peers_json: &str, except: &str, typed: &str) -> String {
    location_question_json(peers_json, except, typed)
}

/// What each device is called in the phone's short header (view::take::short_names): `names` as
/// `[[name, px]]`, `chars` the width of each character in them (`{"A": 7.3}`).
#[wasm_bindgen(js_name = shortNames)]
pub fn short_names(names: &str, chars: &str) -> String {
    fn px(v: &Value) -> Result<f64, serde_json::Error> {
        Ok(v.as_f64().unwrap_or(0.0))
    }
    let names = match peer::read_with(names, |v| peer::seq(v, |x| peer::pair(x, peer::string, px)))
    {
        Ok(n) => n,
        Err(e) => return error(e),
    };
    let chars: Value = serde_json::from_str(chars).unwrap_or_default();
    let wide = |c: char| {
        chars[c.encode_utf8(&mut [0; 4]) as &str]
            .as_f64()
            .unwrap_or(0.0)
    };
    json!(take::short_names(&names, &wide)).to_string()
}

// ---------------------------------------------------------------------
// The lock and what waits for TAKE.

/// The lock of the page (view::take::Take). Few exports, each with a verb: every one of them
/// costs the module some 500 bytes. Times are the page's own clock, in ms.
#[wasm_bindgen]
pub struct Lock {
    pub(crate) take: take::Take,
    pub(crate) sets: anyway_route_core::view::sets::panel::Panel,
}

#[wasm_bindgen]
impl Lock {
    /// As the page opens: locked, or the edits a reload kept (`saved`). `clock`: the time in words.
    #[wasm_bindgen(constructor)]
    pub fn new(saved: &str, clock: &str) -> Lock {
        Lock {
            take: take::Take::restored(saved, clock),
            sets: Default::default(),
        }
    }

    /// On what a press found drawn. `state`: the edits against `view`, then what a draw needs
    /// (view::take::State, by place); `edit`: a press on the crossing of `row` and `col`, in
    /// words; `again`: what was not taken planned again, and what to know of it. `live`: the page's own link is.
    pub fn on(
        &mut self,
        what: &str,
        view: &RouteView,
        row: &str,
        col: &str,
        now: f64,
        live: bool,
    ) -> String {
        let Ok(m) = &view.matrix else {
            return String::new();
        };
        match what {
            "edit" => self.take.edit(m, &view.devices, row, col),
            "again" => self.take.again(m, &view.devices),
            _ => {
                self.take.check(m, &view.devices, now as u64, live);
                let s = self.take.state(m, now as u64, live);
                let mode = match s.mode {
                    lock::Mode::Locked => "locked",
                    lock::Mode::Edit => "edit",
                    lock::Mode::Direct => "direct",
                };
                let marks = s.marks.iter().map(|m| texts(m)).collect();
                Value::Array(vec![
                    texts(&[mode.into(), s.word, s.bad, s.quiet, s.done, s.hint.into()]),
                    s.planned.into(),
                    s.off.into(),
                    s.failed.into(),
                    Value::Array(marks),
                ])
                .to_string()
            }
        }
    }

    /// With no view: `press` (`text`: the button's word as it went down; "take" when it is one),
    /// `hold`, `pressed` (in the matrix, in Direct, or a field), `away`, `cancel`, `opened` (the
    /// list), `drop` (`text`: which), `answered` (`text`: the device, `more`: why not), `devices`
    /// (one a line; those that send to `text`, when it is one of them), `saved`, `beat`
    /// (`down`: the time on the wall; "locked" when it locked), `undo` (what undoes the last take: a
    /// device and an ID, a line each) and `undoing` (the same, and it is offered no more). `down`:
    /// when the button went down.
    pub fn act(
        &mut self,
        what: &str,
        text: &str,
        more: &str,
        down: f64,
        now: f64,
        live: bool,
    ) -> String {
        let (t, down, now) = (&mut self.take, down as u64, now as u64);
        match what {
            "press" if t.press(text, down, now, live) => return "take".into(),
            "hold" => return t.hold(down, now),
            "pressed" => t.pressed(now),
            "away" => t.away(),
            "cancel" => return t.cancel(),
            "opened" => t.opened(),
            "drop" => return t.drop_edit(text.parse().unwrap_or(usize::MAX)),
            "answered" => {
                let (device, clock) = text.split_once('\n').unwrap_or((text, ""));
                t.answered(device, more, clock);
            }
            "devices" => return t.devices(text).join("\n"),
            "beat" if t.beat(now, down) => return "locked".into(),
            "undo" | "undoing" => {
                let all = match what {
                    "undo" => t.undo().to_vec(),
                    _ => t.undoing(),
                };
                let line = |(k, id): &(String, [u8; 16])| [k, "\n", &ident::hex(id)].concat();
                return all.iter().map(line).collect::<Vec<_>>().join("\n");
            }
            "saved" => return t.saved(),
            _ => {}
        }
        String::new()
    }

    /// The take's calls on engine `id` of `peers` (its snapshot and its senders'), as `routePlan`
    /// gives one route's.
    pub fn plan(&mut self, peers: &str, id: &str) -> String {
        plan_value(&peer::devices(peers).and_then(|d| self.take.plan(&d, id))).to_string()
    }

    /// The take's part on engine `id` as AnywayRoutes Take's input, `number` its eight bytes;
    /// nothing when it goes by [`Lock::plan`]'s calls, or not at all (which says why).
    pub fn call(&mut self, view: &RouteView, peers: &str, id: &str, number: &[u8]) -> Vec<u8> {
        let made = (|| {
            let m = view.matrix.as_ref().ok()?;
            let d = peer::devices(peers).ok()?;
            let call = self.take.one_call(m, &d, id, number.try_into().ok()?);
            to_bytes(&call.ok()??).ok()
        })();
        made.unwrap_or_default()
    }

    /// Engine `id`'s answer to it. Whether anything was changed there.
    pub fn answer(&mut self, id: &str, bytes: &[u8], clock: &str) -> bool {
        match from_bytes::<TakeAnswerEntry>(bytes) {
            Ok(a) => {
                self.take.answered_all(id, &a, clock);
                a.applied && a.undo != [0; 16]
            }
            Err(_) => {
                let why = "the device's answer could not be read";
                self.take.answered(id, why, clock);
                true
            }
        }
    }

    /// The list (the module's second part): its title, what stands under it, "Plan n again", and
    /// each line's heading, output, words, mark, red words, words after them, what a press on its
    /// mark does, and what it starts besides.
    pub fn list(&self) -> String {
        let l = self.take.list();
        let mut out = vec![texts(&[l.title, l.sub, l.again])];
        for s in l.steps {
            let mark = s.mark.to_string();
            out.push(texts(&[
                s.heading, s.out, s.what, mark, s.red, s.after, s.cancel, s.also,
            ]));
        }
        Value::Array(out).to_string()
    }
}

/// A list of texts.
#[inline(never)]
fn texts(t: &[String]) -> Value {
    let mut out = Vec::with_capacity(t.len());
    for x in t {
        out.push(Value::String(x.clone()));
    }
    Value::Array(out)
}

// ---------------------------------------------------------------------
// The matrix, built once per draw.

/// The routing view of a list of peers: their devices and their matrix, built once.
#[wasm_bindgen]
pub struct RouteView {
    /// Shared by a view and the views focused from it.
    pub(crate) devices: Rc<Vec<Device>>,
    pub(crate) matrix: Result<matrix::Matrix, String>,
}

/// The long lists every engine gives (the streams and the devices it sees), read once and kept
/// by engine until the page gives them anew: on a large network they are nearly all of what the
/// engines say, and hardly ever change from one draw to the next.
#[wasm_bindgen]
#[derive(Default)]
pub struct Lists {
    of: Vec<(String, Vec<StreamSeenEntry>, Vec<FoundDeviceEntry>)>,
}

#[wasm_bindgen]
impl Lists {
    #[wasm_bindgen(constructor)]
    pub fn new() -> Lists {
        Lists::default()
    }

    /// Engine `peer`'s lists (a snapshot with its `id`, `streamsSeen` and `devicesFound`).
    /// What is not an engine's snapshot leaves them as they were.
    pub fn set(&mut self, peer: &str) {
        let Ok(d) = peer::device(peer) else {
            return;
        };
        self.of.retain(|x| x.0 != d.id);
        self.of.push((d.id, d.streams_seen, d.devices_found));
    }

    /// Drops those of engines not in `ids` (a JSON list).
    pub fn keep(&mut self, ids: &str) {
        if let Ok(ids) = keys(ids) {
            self.of.retain(|x| ids.contains(&x.0));
        }
    }
}

// The options the page gives, read by hand as their serde form reads them (pinned by
// `options_read_as_the_core_reads_them`).
peer::members!(strict MatrixOptions {
    "byLocation" => by_location: peer::boolean,
    "splitKind" => split_kind: peer::boolean,
    "home" => home: |v| peer::option(v, peer::string),
});
peer::members!(strict TreeOptions {
    "problemsOnly" => problems_only: peer::boolean,
    "fromHere" => from_here: |v| peer::option(v, peer::string),
    "folds" => folds: |v| Ok(set(peer::seq(v, peer::string)?)),
});

peer::members!(strict ClockOptions {
    "known" => known: |v| peer::seq(v, peer::string),
    "seen" => seen: |v| peer::seq(v, |x| peer::pair(x, peer::string, peer::u64_)),
    "now" => now: peer::u64_,
    "settleMs" => settle_ms: peer::u64_,
});

peer::members!(strict TraceViewOptions {
    "phone" => phone: peer::boolean,
});

/// "locked", "edit" or "direct".
pub(crate) fn mode_of(mode: &str) -> Result<lock::Mode, String> {
    match mode {
        "locked" => Ok(lock::Mode::Locked),
        "edit" => Ok(lock::Mode::Edit),
        "direct" => Ok(lock::Mode::Direct),
        _ => Err(format!(
            "unknown variant `{mode}`, expected one of `locked`, `edit`, `direct`"
        )),
    }
}

/// Keys as a set (`BTreeSet` built by `extend`, not `collect`: the page module is smaller).
fn set(keys: Vec<String>) -> BTreeSet<String> {
    let mut f = BTreeSet::new();
    f.extend(keys);
    f
}

fn keys(json: &str) -> Result<Vec<String>, String> {
    peer::read_with(json, |v| peer::seq(v, peer::string))
}

impl RouteView {
    /// The view of `peers` (snapshots) with `options` (MatrixOptions).
    pub(crate) fn build(peers: &str, options: &str) -> Result<RouteView, String> {
        RouteView::build_with(peers, options, &Lists::default())
    }

    /// The same, each engine's long lists from `lists` where it holds them.
    pub(crate) fn build_with(
        peers: &str,
        options: &str,
        lists: &Lists,
    ) -> Result<RouteView, String> {
        let mut devices = peer::devices(peers)?;
        for (id, seen, found) in &lists.of {
            if let Some(d) = devices.iter_mut().find(|d| d.id == *id) {
                d.streams_seen.clone_from(seen);
                d.devices_found.clone_from(found);
            }
        }
        let o = peer::read_with(options, peer::record::<MatrixOptions>)?;
        let m = matrix::matrix(&devices, &o);
        Ok(RouteView {
            devices: Rc::new(devices),
            matrix: Ok(m),
        })
    }

    fn on(&self, f: impl FnOnce(&matrix::Matrix) -> Result<Value, String>) -> String {
        match self.matrix.as_ref().map_err(Clone::clone).and_then(f) {
            Ok(v) => v.to_string(),
            Err(e) => error(e),
        }
    }

    pub(crate) fn matrix_json(&self) -> String {
        self.on(|m| crate::out::value(m).map_err(|e| e.to_string()))
    }

    pub(crate) fn devices_json(&self) -> String {
        self.on(|m| crate::out::value(fold::devices(m)).map_err(|e| e.to_string()))
    }

    pub(crate) fn rows_json(&self, folds: &str) -> String {
        self.on(|m| {
            crate::out::value(fold::drawn_rows(m, &set(keys(folds)?))).map_err(|e| e.to_string())
        })
    }

    pub(crate) fn columns_json(&self, folds: &str) -> String {
        self.on(|m| {
            crate::out::value(fold::drawn_columns(m, &set(keys(folds)?))).map_err(|e| e.to_string())
        })
    }

    pub(crate) fn summaries_json(&self, rows: &str, cols: &str) -> String {
        self.on(|m| {
            let lists =
                |json| peer::read_with(json, |v| peer::seq(v, |x| peer::seq(x, peer::string)));
            let on = fold::summaries(m, &lists(rows)?, &lists(cols)?);
            Ok(on
                .into_iter()
                .map(|(r, c, problem)| json!([r, c, problem]))
                .collect())
        })
    }

    pub(crate) fn labels_json(&self, rows: &str, cols: &str) -> String {
        self.on(|m| {
            let all = lock::labels(m, &self.devices, &keys(rows)?, &keys(cols)?);
            let cell = |c: Option<(String, bool)>| {
                c.map_or(Value::Null, |(label, own)| json!([label, own]))
            };
            Ok(all
                .into_iter()
                .map(|r| r.into_iter().map(cell).collect::<Value>())
                .collect())
        })
    }

    #[cfg(test)]
    pub(crate) fn trace_json(&self, from: &str) -> String {
        self.on(|m| {
            let from = crate::input::trace_from(from)?;
            crate::out::value(view::trace::trace(m, &self.devices, &from))
                .map_err(|e| e.to_string())
        })
    }

    pub(crate) fn trace_view_json(&self, from: &str, options: &str) -> String {
        self.on(|m| {
            let from = crate::input::trace_from(from)?;
            let o = peer::read_with(options, peer::record::<TraceViewOptions>)?;
            crate::out::value(trace_view::trace_view(m, &self.devices, &from, &o))
                .map_err(|e| e.to_string())
        })
    }

    pub(crate) fn tree_json(&self, options: &str) -> String {
        self.on(|m| {
            let o = peer::read_with(options, peer::record::<TreeOptions>)?;
            crate::out::value(tree::tree(m, &self.devices, &o)).map_err(|e| e.to_string())
        })
    }

    pub(crate) fn crossing_json(&self, mode: &str, row: &str, col: &str) -> String {
        self.on(|m| {
            let mode = mode_of(mode)?;
            crate::out::value(lock::crossing(m, &self.devices, mode, row, col))
                .map_err(|e| e.to_string())
        })
    }

    pub(crate) fn alerts_json(&self, options: &str) -> String {
        self.on(|_| {
            let o = peer::read_with(options, peer::record::<ClockOptions>)?;
            crate::out::value(view::alerts::alerts(&self.devices, &o)).map_err(|e| e.to_string())
        })
    }

    pub(crate) fn device_page_json(&self, id: &str) -> String {
        self.on(|m| {
            crate::out::value(view::device_page::device_page(m, &self.devices, id))
                .map_err(|e| e.to_string())
        })
    }

    pub(crate) fn dante_out_json(&self, home: &str) -> String {
        self.on(|_| {
            crate::out::value(view::blocks::dante_out(&self.devices, home))
                .map_err(|e| e.to_string())
        })
    }

    pub(crate) fn block_view_json(&self, home: &str, uid: &str) -> String {
        self.on(|_| {
            crate::out::value(view::blocks::block_view(&self.devices, home, uid))
                .map_err(|e| e.to_string())
        })
    }

    pub(crate) fn block_order_json(&self, home: &str, uids: &str) -> String {
        self.on(|_| {
            let uids: Vec<String> = uids.split(' ').map(str::to_string).collect();
            crate::out::value(view::blocks::reorder(&self.devices, home, &uids))
                .map_err(|e| e.to_string())
        })
    }

    pub(crate) fn clocks_json(&self, options: &str) -> String {
        self.on(|_| {
            let o = peer::read_with(options, peer::record::<ClockOptions>)?;
            crate::out::value(view::clocks::clocks_tab(&self.devices, &o))
                .map_err(|e| e.to_string())
        })
    }

    pub(crate) fn tap_json(&self, mode: &str, target: &str) -> String {
        self.on(|m| {
            let mode = mode_of(mode)?;
            let t = crate::input::target(target)?;
            Ok(match lock::tap(m, &self.devices, mode, &t) {
                lock::Tap::Plan { device, plan, also } => {
                    json!({ "type": "plan", "device": device, "plan": plan_value(&plan), "also": also })
                }
                lock::Tap::Edit => json!({ "type": "edit" }),
                lock::Tap::Open { open } => json!({ "type": "open", "open": open }),
                lock::Tap::Nothing { why } => json!({ "type": "nothing", "why": why }),
                // Built with the apps in one workspace there is one more, the phone's Listen; the
                // page's matrix has no such columns.
                #[allow(unreachable_patterns)]
                _ => Value::Null,
            })
        })
    }
}

#[wasm_bindgen]
impl RouteView {
    /// The view of `peersJson` (a list of peer snapshots) with `optionsJson` (MatrixOptions).
    /// A bad input gives a view whose every answer is `{"error"}`.
    #[wasm_bindgen(constructor)]
    pub fn new(peers: &str, options: &str) -> RouteView {
        RouteView::build(peers, options).unwrap_or_else(|e| RouteView {
            devices: Rc::default(),
            matrix: Err(e),
        })
    }

    /// The same, each engine's long lists from `lists` where it holds them (left out of `peers`).
    #[wasm_bindgen(js_name = withLists)]
    pub fn with_lists(peers: &str, options: &str, lists: &Lists) -> RouteView {
        RouteView::build_with(peers, options, lists).unwrap_or_else(|e| RouteView {
            devices: Rc::default(),
            matrix: Err(e),
        })
    }

    pub fn matrix(&self) -> String {
        self.matrix_json()
    }

    /// The matrix's devices, each once, in the order it draws them (`[{key, name}]`).
    pub fn devices(&self) -> String {
        self.devices_json()
    }

    pub fn rows(&self, folds: &str) -> String {
        self.rows_json(folds)
    }

    pub fn columns(&self, folds: &str) -> String {
        self.columns_json(folds)
    }

    /// The cells on, of a whole draw: `rows` and `cols` are lists of the channel keys each drawn
    /// row and column stands for; `[[row, column, problem]]` by their places. As the
    /// core's `fold::summary` cell by cell.
    pub fn summaries(&self, rows: &str, cols: &str) -> String {
        self.summaries_json(rows, cols)
    }

    /// Every crossing of `rows` by `cols` (lists of keys), row by row: `[label, own]` as
    /// `crossing` says them, `null` where one is gone.
    pub fn labels(&self, rows: &str, cols: &str) -> String {
        self.labels_json(rows, cols)
    }

    /// The view focused on one device (a new view).
    pub fn focus(&self, device: &str) -> RouteView {
        RouteView {
            devices: Rc::clone(&self.devices),
            matrix: self
                .matrix
                .as_ref()
                .map(|m| fold::focus(m, device))
                .map_err(Clone::clone),
        }
    }

    /// The trace in the words the screens draw; `options`: `{"phone": bool}`.
    #[wasm_bindgen(js_name = traceView)]
    pub fn trace_view(&self, from: &str, options: &str) -> String {
        self.trace_view_json(from, options)
    }

    pub fn tree(&self, options: &str) -> String {
        self.tree_json(options)
    }

    /// A crossing in words (or `null` when it is gone); `mode`: "locked", "edit" or "direct".
    pub fn crossing(&self, mode: &str, row: &str, col: &str) -> String {
        self.crossing_json(mode, row, col)
    }

    /// A column in words, `[its device and output, the rest]`, or `null` when it is gone.
    #[wasm_bindgen(js_name = columnWords)]
    pub fn column_words(&self, col: &str) -> String {
        self.on(|m| Ok(json!(take::column_words(m, col))))
    }

    /// `mode`: "locked", "edit" or "direct".
    pub fn tap(&self, mode: &str, target: &str) -> String {
        self.tap_json(mode, target)
    }

    /// The leader alarms raised, then every engine's alerts, fail first, then newest
    /// (`[AlertItem]`); `options`: ClockOptions (`{known, seen, now, settleMs}`).
    pub fn alerts(&self, options: &str) -> String {
        self.alerts_json(options)
    }

    /// The Clocks tab (`{items: [ClockItem], leadersNow, seen}`): each engine's clock by name,
    /// then the clocks no engine is; `options` as for `alerts`.
    pub fn clocks(&self, options: &str) -> String {
        self.clocks_json(options)
    }

    /// The section "Dante out" (`blocks::DanteOut`), for a page of engine `home`.
    #[wasm_bindgen(js_name = danteOut)]
    pub fn dante_out(&self, home: &str) -> String {
        self.dante_out_json(home)
    }

    /// Dante output block `uid` opened (`blocks::BlockView`; its `uid` is "" where there is none).
    #[wasm_bindgen(js_name = blockView)]
    pub fn block_view(&self, home: &str, uid: &str) -> String {
        self.block_view_json(home, uid)
    }

    /// What a new order of the blocks would silence (`blocks::Reorder`): `uids` top first, a space
    /// between.
    #[wasm_bindgen(js_name = blockOrder)]
    pub fn block_order(&self, home: &str, uids: &str) -> String {
        self.block_order_json(home, uids)
    }

    /// Engine `id` opened (`DevicePage`), or `null` for a device that is no engine.
    #[wasm_bindgen(js_name = devicePage)]
    pub fn device_page(&self, id: &str) -> String {
        self.device_page_json(id)
    }
}

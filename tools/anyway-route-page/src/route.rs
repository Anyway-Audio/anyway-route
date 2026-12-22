// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

//! The routing model's JavaScript exports: JSON strings in and out, in the shapes page.mjs's
//! functions give, so that the page's functions become thin calls into the core. A bad input
//! gives `{"error": "..."}`, never a panic.
//!
//! Each export wraps a plain `…_json` function, which the native tests call.

use anyway_control_device::model::{OcaMediaStreamEndpoint, OcaPortID, OcaStatus};
use anyway_route_core::view::clocks::ClockOptions;
use anyway_route_core::view::matrix::MatrixOptions;
use anyway_route_core::view::trace_view::TraceViewOptions;
use anyway_route_core::view::tree::TreeOptions;
use anyway_route_core::view::{
    self, fold, location, lock, matrix, status, trace, trace_view, tree, AdaptationKind, Call,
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
        "StreamCastMode": 0,
        "AdaptationData": e.adaptation_data,
        "RedundantSetID": e.redundant_set_id,
    })
}

/// A plan as the page's `{ops: [{method, args, kept?}]}` or `{error}`.
fn plan_value(plan: &Plan) -> Value {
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
                    Call::Start { id } => {
                        json!({ "method": "ApplyEndpointCommand", "args": [id, "Start"] })
                    }
                })
                .collect();
            json!({ "ops": ops })
        }
    }
}

fn with_peer(peer: &str, f: impl FnOnce(&Device) -> Value) -> String {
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
    name: &str,
    channel: u16,
    output: u16,
    on: bool,
) -> String {
    with_peer(peer, |d| {
        plan_value(&view::route_plan(d, name, channel, output, on))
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
pub fn route_plan(peer: &str, name: &str, channel: u16, output: u16, on: bool) -> String {
    route_plan_json(peer, name, channel, output, on)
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

/// What the page's `playerStatus(sub, reachable)` is given: a subscription's name, its state,
/// its status and its rise as the page keeps them.
#[derive(Default)]
struct StatusIn {
    name: String,
    /// No subscription: nothing connected.
    none: bool,
    reachable: bool,
    state: Option<StateIn>,
    status: Option<EndpointStatusIn>,
    rise: Option<RiseIn>,
}

#[derive(Default)]
struct StateIn {
    fine: u8,
    flags: u16,
    last_heard: f64,
}

#[derive(Default)]
struct EndpointStatusIn {
    state: u8,
    error_code: u16,
}

#[derive(Default)]
struct CountsIn {
    resyncs: u64,
    lost: u64,
    gaps: u64,
    ms: u64,
}

impl CountsIn {
    fn model(&self) -> status::Counts {
        status::Counts {
            resyncs: self.resyncs,
            lost: self.lost,
            late: 0,
            gaps: self.gaps,
            ms: self.ms,
        }
    }
}

/// The last counts, flattened into the rise's own object.
#[derive(Default)]
struct RiseIn {
    last: CountsIn,
    dropping: bool,
    minute: Option<CountsIn>,
}

// Read strictly, as serde's derive (`#[serde(default)]`) read them: a member of the wrong
// shape is an error.
peer::members!(strict StatusIn {
    "name" => name: peer::string,
    "none" => none: peer::boolean,
    "reachable" => reachable: peer::boolean,
    "state" => state: |v| peer::option(v, peer::record::<StateIn>),
    "status" => status: |v| peer::option(v, peer::record::<EndpointStatusIn>),
    "rise" => rise: |v| peer::option(v, rise_in),
});
peer::members!(strict StateIn {
    "fine" => fine: peer::u8_,
    "flags" => flags: peer::u16_,
    "lastHeard" => last_heard: peer::f64_,
});
peer::members!(strict EndpointStatusIn {
    "State" => state: peer::u8_,
    "ErrorCode" => error_code: peer::u16_,
});
peer::members!(strict CountsIn {
    "resyncs" => resyncs: peer::u64_,
    "lost" => lost: peer::u64_,
    "gaps" => gaps: peer::u64_,
    "ms" => ms: peer::u64_,
});

/// A rise: an object only (serde's `flatten` reads no array); its own members first, then the
/// last counts from the others.
fn rise_in(v: &Value) -> Result<RiseIn, serde_json::Error> {
    let Value::Object(o) = v else {
        return Err(peer::wrong(v, "struct RiseIn"));
    };
    let mut r = RiseIn::default();
    for (k, x) in o {
        match k.as_str() {
            "dropping" => r.dropping = peer::boolean(x)?,
            "minute" => r.minute = peer::option(x, peer::record::<CountsIn>)?,
            _ => {}
        }
    }
    for (k, x) in o {
        if k != "dropping" && k != "minute" {
            peer::Members::set(&mut r.last, k, x)?;
        }
    }
    Ok(r)
}

pub(crate) fn status_of_json(json: &str) -> String {
    let s: StatusIn = match peer::read_with(json, peer::record::<StatusIn>) {
        Ok(s) => s,
        Err(e) => return error(e),
    };
    if s.none {
        let d = Device {
            reachable: s.reachable,
            ..Device::default()
        };
        return json!(status::player_status(&d, None)).to_string();
    }
    let state = s.state.map(|x| anyway_control_face::wire::StateEntry {
        fine: x.fine,
        flags: x.flags,
        name: s.name.clone(),
        last_heard_unix_ms: x.last_heard.max(0.0) as u64,
        ..Default::default()
    });
    // A standard state outside the ones known is Unknown: "its state is not known".
    let endpoint = s.status.map(
        |x| anyway_control_device::model::OcaMediaStreamEndpointStatus {
            state: x
                .state
                .try_into()
                .unwrap_or(anyway_control_device::model::OcaMediaStreamEndpointState::Unknown),
            error_code: x.error_code,
        },
    );
    let rise = s.rise.map(|r| status::Rise {
        last: r.last.model(),
        minute: r.minute.as_ref().map(CountsIn::model),
        dropping: r.dropping,
    });
    json!(status::status_of(
        &s.name,
        s.reachable,
        state.as_ref(),
        endpoint.as_ref(),
        rise.as_ref()
    ))
    .to_string()
}

#[wasm_bindgen(js_name = counterRises)]
pub fn counter_rises(before: &str, after: &str, ms: f64) -> String {
    counter_rises_json(before, after, ms)
}

#[wasm_bindgen(js_name = windowRises)]
pub fn window_rises(reads: &str) -> String {
    window_rises_json(reads)
}

#[wasm_bindgen(js_name = takeRead)]
pub fn take_read(reads: &str, read: &str) -> String {
    take_read_json(reads, read)
}

/// The page's `playerStatus(sub, reachable)`: `{name, reachable, state, status, rise}`.
#[wasm_bindgen(js_name = statusOf)]
pub fn status_of(json: &str) -> String {
    status_of_json(json)
}

/// The rule "with dropouts" is judged by: `{resyncs, gaps, lostOrLate, windowMs, pollMs}`.
#[wasm_bindgen(js_name = dropoutRule)]
pub fn dropout_rule() -> String {
    json!({
        "resyncs": status::DROPOUT_RESYNCS,
        "gaps": status::DROPOUT_GAPS,
        "lostOrLate": status::DROPOUT_LOST_OR_LATE,
        "windowMs": status::DROPOUT_WINDOW_MS,
        "pollMs": status::CLOCK_POLL_MS,
    })
    .to_string()
}

#[wasm_bindgen(js_name = sendText)]
pub fn send_text(fine: u8) -> String {
    status::send_text(fine)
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
// Location.

fn location_value(l: &location::Location) -> Value {
    json!({ "levels": l.0, "text": l.text(), "shown": l.shown(), "key": l.key() })
}

fn in_use(json: &str) -> Result<Vec<location::Location>, String> {
    let v = peer::read_with(json, |v| peer::seq(v, peer::string))?;
    Ok(v.iter().map(|t| location::Location::parse(t)).collect())
}

#[wasm_bindgen(js_name = locationParse)]
pub fn location_parse(text: &str) -> String {
    location_value(&location::Location::parse(text)).to_string()
}

#[wasm_bindgen(js_name = locationSuggestions)]
pub fn location_suggestions(in_use_json: &str, typed: &str) -> String {
    match in_use(in_use_json) {
        Ok(u) => json!(location::suggestions(&u, typed)).to_string(),
        Err(e) => error(e),
    }
}

#[wasm_bindgen(js_name = locationNearDuplicate)]
pub fn location_near_duplicate(in_use_json: &str, text: &str) -> String {
    match in_use(in_use_json) {
        Ok(u) => match location::near_duplicate(&u, &location::Location::parse(text)) {
            Some(l) => json!(l.shown()).to_string(),
            None => "null".to_string(),
        },
        Err(e) => error(e),
    }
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

/// How a screen opens: "locked" or "unlocked"; `screen`: "phone" or "desktop". Any screen other
/// than "phone" is the desktop (the narrow screen shares the desktop's default).
#[wasm_bindgen(js_name = lockDefault)]
pub fn lock_default(screen: &str) -> String {
    let screen = match screen {
        "phone" => lock::Screen::Phone,
        _ => lock::Screen::Desktop,
    };
    match lock::Mode::default_for(screen) {
        lock::Mode::Locked => "locked",
        lock::Mode::Unlocked => "unlocked",
    }
    .to_string()
}

// ---------------------------------------------------------------------
// The matrix, built once per draw.

/// The routing view of a list of peers: their devices and their matrix, built once.
#[wasm_bindgen]
pub struct RouteView {
    /// Shared by a view and the views focused from it.
    devices: Rc<Vec<Device>>,
    matrix: Result<matrix::Matrix, String>,
}

// The options the page gives, read by hand as their serde form reads them (pinned by
// `options_read_as_the_core_reads_them`).
peer::members!(strict MatrixOptions {
    "byLocation" => by_location: peer::boolean,
    "splitKind" => split_kind: peer::boolean,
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

/// "locked" or "unlocked".
pub(crate) fn mode_of(mode: &str) -> Result<lock::Mode, String> {
    match mode {
        "locked" => Ok(lock::Mode::Locked),
        "unlocked" => Ok(lock::Mode::Unlocked),
        _ => Err(format!(
            "unknown variant `{mode}`, expected `locked` or `unlocked`"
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
        let devices = peer::devices(peers)?;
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

    pub(crate) fn summary_json(&self, rows: &str, cols: &str) -> String {
        self.on(|m| {
            crate::out::value(fold::summary(m, &keys(rows)?, &keys(cols)?))
                .map_err(|e| e.to_string())
        })
    }

    pub(crate) fn trace_json(&self, from: &str) -> String {
        self.on(|m| {
            let from = crate::input::trace_from(from)?;
            crate::out::value(trace::trace(m, &self.devices, &from)).map_err(|e| e.to_string())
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
                lock::Tap::Plan { device, plan } => {
                    json!({ "type": "plan", "device": device, "plan": plan_value(&plan) })
                }
                lock::Tap::Open { open } => json!({ "type": "open", "open": open }),
                // The page's matrix has no Listen columns (it never asks for them).
                lock::Tap::Listen { ear, source } => {
                    json!({ "type": "listen", "ear": ear, "source": source })
                }
                lock::Tap::Nothing { why } => json!({ "type": "nothing", "why": why }),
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

    pub fn summary(&self, rows: &str, cols: &str) -> String {
        self.summary_json(rows, cols)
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

    pub fn trace(&self, from: &str) -> String {
        self.trace_json(from)
    }

    /// The trace in the words the screens draw; `options`: `{"phone": bool}`.
    #[wasm_bindgen(js_name = traceView)]
    pub fn trace_view(&self, from: &str, options: &str) -> String {
        self.trace_view_json(from, options)
    }

    pub fn tree(&self, options: &str) -> String {
        self.tree_json(options)
    }

    /// A crossing in words (or `null` when it is gone); `mode`: "locked" or "unlocked".
    pub fn crossing(&self, mode: &str, row: &str, col: &str) -> String {
        self.crossing_json(mode, row, col)
    }

    /// `mode`: "locked" or "unlocked".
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

    /// Engine `id` opened (`DevicePage`), or `null` for a device that is no engine.
    #[wasm_bindgen(js_name = devicePage)]
    pub fn device_page(&self, id: &str) -> String {
        self.device_page_json(id)
    }
}

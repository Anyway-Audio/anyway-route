// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

//! The page's tagged inputs, read by hand from JSON: where a trace starts and what was tapped.
//! serde's derive reads an internally tagged enum by buffering it (its `Content`), which costs the
//! page's module tens of kilobytes; these read the same JSON the core's serde form writes (pinned
//! by `a_tagged_input_reads_as_the_core_writes_it`).

use anyway_route_core::view::{lock, trace};
use serde_json::{Map, Value};

type Obj = Map<String, Value>;

fn object(json: &str) -> Result<Obj, String> {
    match serde_json::from_str::<Value>(json).map_err(|e| e.to_string())? {
        Value::Object(o) => Ok(o),
        _ => Err("expected an object".into()),
    }
}

fn tag(o: &Obj) -> Result<&str, String> {
    o.get("type")
        .and_then(Value::as_str)
        .ok_or_else(|| "missing field `type`".to_string())
}

fn text(o: &Obj, k: &str) -> Result<String, String> {
    o.get(k)
        .and_then(Value::as_str)
        .map(str::to_string)
        .ok_or_else(|| format!("field `{k}`: expected a string"))
}

fn uint<T: TryFrom<u64>>(o: &Obj, k: &str) -> Result<T, String> {
    o.get(k)
        .and_then(Value::as_u64)
        .and_then(|n| T::try_from(n).ok())
        .ok_or_else(|| format!("field `{k}`: expected a whole number in range"))
}

/// A field that may be absent or null.
fn maybe<T: TryFrom<u64>>(o: &Obj, k: &str) -> Result<Option<T>, String> {
    match o.get(k) {
        None | Some(Value::Null) => Ok(None),
        Some(_) => uint(o, k).map(Some),
    }
}

fn unknown(t: &str) -> String {
    format!("unknown variant `{t}`")
}

/// Where a trace starts (`trace::TraceFrom`).
pub fn trace_from(json: &str) -> Result<trace::TraceFrom, String> {
    let o = object(json)?;
    Ok(match tag(&o)? {
        "send" => trace::TraceFrom::Send {
            name: text(&o, "name")?,
            destination: text(&o, "destination")?,
            channel: uint(&o, "channel")?,
        },
        "receive" => trace::TraceFrom::Receive {
            device: text(&o, "device")?,
            output: uint(&o, "output")?,
        },
        "input" => trace::TraceFrom::Input {
            device: text(&o, "device")?,
            input: uint(&o, "input")?,
        },
        t => return Err(unknown(t)),
    })
}

fn value_of(o: &Obj) -> Result<lock::ValueOf, String> {
    Ok(match tag(o)? {
        "route" => lock::ValueOf::Route {
            row: text(o, "row")?,
            col: text(o, "col")?,
        },
        "send" => lock::ValueOf::Send {
            name: text(o, "name")?,
            destination: text(o, "destination")?,
            channel: uint(o, "channel")?,
        },
        "receive" => lock::ValueOf::Receive {
            device: text(o, "device")?,
            output: uint(o, "output")?,
        },
        "clock" => lock::ValueOf::Clock {
            device: text(o, "device")?,
        },
        "alert" => lock::ValueOf::Alert {
            device: text(o, "device")?,
            id: text(o, "id")?,
            subscription: maybe(o, "subscription")?,
            send: maybe(o, "send")?,
        },
        t => return Err(unknown(t)),
    })
}

/// What was tapped (`lock::Target`).
pub fn target(json: &str) -> Result<lock::Target, String> {
    let o = object(json)?;
    Ok(match tag(&o)? {
        "cell" => lock::Target::Cell {
            row: text(&o, "row")?,
            col: text(&o, "col")?,
        },
        "deviceName" => lock::Target::DeviceName {
            device: text(&o, "device")?,
        },
        "value" => match o.get("of") {
            Some(Value::Object(of)) => lock::Target::Value { of: value_of(of)? },
            _ => return Err("field `of`: expected an object".into()),
        },
        t => return Err(unknown(t)),
    })
}

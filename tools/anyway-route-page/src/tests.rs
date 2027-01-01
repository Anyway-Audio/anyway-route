// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

//! The bridge's native tests: JSON written as page.mjs's readers and anyway-control-web write it.

use crate::{peer, route};
use serde_json::{json, Value};

fn parse(s: &str) -> Value {
    serde_json::from_str(s).unwrap()
}

#[test]
fn a_page_peer_becomes_the_cores_device() {
    let d = peer::device(
        r#"{"id":"ws://192.0.2.10:8080/","reachable":true,"engine":true,
        "name":"Console","role":"FOH Booth","ports":[{"Owner":4096,"ID":{"Direction":2,"Index":1},"Role":"Out 1"}],
        "endpoints":[],"statuses":[],"states":[{"id":4,"fine":3,"name":"Stagebox A"}],
        "counterReads":[{"at":2000,"entries":[{"id":4,"lost":1,"late":0,"gaps":0,"resyncs":0}]}]}"#,
    )
    .unwrap();
    assert_eq!(
        (d.name.as_str(), d.role.as_deref(), d.engine),
        ("Console", Some("FOH Booth"), Some(true))
    );
    assert_eq!(d.ports.as_ref().unwrap()[0].role, "Out 1");
    assert_eq!(d.states[0].fine, 3);
    assert_eq!(d.counter_reads[0].at_ms, 2000);
}

#[test]
fn a_field_left_out_is_not_read_yet() {
    let d = peer::device(r#"{"id":"ws://192.0.2.10:8080/"}"#).unwrap();
    assert!(d.ports.is_none() && d.endpoints.is_none() && d.role.is_none() && d.engine.is_none());
    assert!(peer::device("[").is_err());
}

#[test]
fn every_member_the_core_reads_comes_through() {
    let d = peer::device(
        r#"{"id":"a","engine":true,"reachable":true,
        "endpoints":[{"IDInternal":2,"Direction":1,"UserLabel":"L","ChannelMap":[[1,{"Direction":2,"Index":1}]],
          "AdaptationData":[97],"RedundantSetID":3}],
        "statuses":[[2,{"State":4,"ErrorCode":0}]],
        "deviceInfo":{"aid":"000102030405060708090a0b0c0d0e0f","caps":131072,"state":2},
        "sendStates":[{"id":1,"fine":1,"name":"S","destination":"239.0.0.1:5004","sent":"9007199254740993"}],
        "streamsSeen":[{"name":"X","origin":"o","host":"192.0.2.20","destination":"239.0.0.2:5004","channels":2,"encoding":"L24","sampleRate":48000,"packetTime":1000,"own":false,"sessionId":"1"}],
        "devicesFound":[{"name":"F","wsUrl":"ws://192.0.2.30/","address":"192.0.2.30:65000","aid":"00000000000000000000000000000000","caps":65536}],
        "alerts":[{"seq":1,"kind":3,"level":2,"id":2,"since":0,"text":"t"}],
        "health":{"links":[{"id":2,"grade":2}]},
        "clock":{"domain":0,"role":2,"locked":true,"settings":{"priority1":1,"priority2":128,"neverLead":false}},
        "deviceStates":[{"code":3,"text":"x"}],
        "states":[{"id":2,"fine":1,"flags":64,"name":"X","lastHeard":1797856496000}]}"#,
    )
    .unwrap();
    let e = &d.endpoints.as_ref().unwrap()[0];
    assert_eq!(
        (
            e.id_internal,
            e.user_label.as_str(),
            e.redundant_set_id,
            e.adaptation_data.as_slice()
        ),
        (2, "L", 3, &[97u8][..])
    );
    assert_eq!(e.channel_map.0[0].1.index, 1);
    assert_eq!(d.statuses[0].0, 2);
    let info = d.info.as_ref().unwrap();
    assert_eq!((info.aid[15], info.caps, info.state), (15, 131072, 2));
    assert_eq!(d.send_states[0].sent, 9_007_199_254_740_993);
    assert_eq!(d.streams_seen[0].sample_rate, 48000);
    assert_eq!(
        (d.devices_found[0].ws_url.as_str(), d.devices_found[0].caps),
        ("ws://192.0.2.30/", 65536)
    );
    assert_eq!((d.alerts[0].level, d.alerts[0].endpoint), (2, 2));
    assert_eq!(d.health.as_ref().unwrap().links[0].grade, 2);
    let c = d.clock.as_ref().unwrap();
    assert_eq!((c.clock.role, c.clock.locked, c.priority1), (2, true, 1));
    assert_eq!(d.device_states[0].code, 3);
    assert_eq!(
        (d.states[0].flags, d.states[0].last_heard_unix_ms),
        (64, 1797856496000)
    );
}

#[test]
fn a_route_plan_is_the_pages_ops() {
    let peer = r#"{"id":"a","reachable":true,"engine":true,"ports":[{"Owner":4096,"ID":{"Direction":2,"Index":1},"Role":""}],"endpoints":[]}"#;
    let v = parse(&route::route_plan_json(
        peer,
        ("Stagebox A", "", false),
        1,
        1,
        true,
    ));
    assert_eq!(v["ops"][0]["method"], "AddEndpoint");
    assert_eq!(v["ops"][0]["args"][1], "Running");
    assert_eq!(
        v["ops"][0]["args"][0]["ChannelMap"],
        json!([[1, {"Direction": 2, "Index": 1}]])
    );
    assert_eq!(v["ops"][0]["args"][0]["RedundantSetID"], 1);
    let off = parse(&route::route_plan_json(
        peer,
        ("Stagebox A", "", false),
        1,
        1,
        false,
    ));
    assert_eq!(off["error"], "that route is not there");
}

#[test]
fn a_kept_route_and_a_start_are_said_as_the_page_says_them() {
    let peer = r#"{"id":"a","reachable":true,"engine":true,
      "ports":[{"Owner":4096,"ID":{"Direction":2,"Index":1},"Role":""},{"Owner":4096,"ID":{"Direction":2,"Index":2},"Role":""}],
      "endpoints":[{"IDInternal":2,"Direction":1,"ChannelMap":[[1,{"Direction":2,"Index":1}],[2,{"Direction":2,"Index":3}]],
        "AdaptationData":[97,110,121,119,97,121,45,114,111,117,116,101,45,115,116,114,101,97,109,32,49,10,110,97,109,101,58,32,83,10],"RedundantSetID":0}],
      "states":[{"id":2,"fine":0,"name":"S"}]}"#;
    let v = parse(&route::route_plan_json(peer, ("S", "", false), 2, 2, true));
    assert_eq!(
        v["ops"],
        json!([
            {"method": "SetEndpointChannelMap", "args": [2, [[1, {"Direction": 2, "Index": 1}], [2, {"Direction": 2, "Index": 2}]]],
             "kept": [[2, {"Direction": 2, "Index": 3}]]},
            {"method": "ApplyEndpointCommand", "args": [2, "Start"]}
        ])
    );
}

#[test]
fn a_bad_input_is_an_error_not_a_panic() {
    assert!(parse(&route::route_plan_json("{", ("S", "", false), 1, 1, true))["error"].is_string());
    assert!(parse(&route::ports_of_json("null"))["error"].is_string());
}

#[test]
fn the_pure_helpers_are_the_cores() {
    assert_eq!(
        route::name_problem_json("\u{feff}"),
        "the stream has no name"
    );
    assert_eq!(route::name_problem_json("Studio"), "");
    assert_eq!(
        route::refusal_text_json("the call answered Locked"),
        "the engine's patch is pinned, or another controller has locked it"
    );
    assert_eq!(route::refusal_text_json(""), "it failed");
    assert_eq!(route::refusal_text_json("lost"), "lost");
    let a = parse(&route::parse_adaptation_json(
        b"anyway-route-send 1\nname: S\n",
    ));
    assert_eq!(
        (a["kind"].as_str(), a["name"].as_str()),
        (Some("send"), Some("S"))
    );
    assert_eq!(route::parse_adaptation_json(b"x"), "null");
    assert_eq!(
        route::map_key_json(
            "[[2,{\"Direction\":2,\"Index\":1}],[1,{\"Direction\":2,\"Index\":2}]]"
        ),
        "1:2:2,2:2:1"
    );
}

#[test]
fn the_route_view_draws_the_matrix() {
    let peers = r#"[{"id":"ws://s/","reachable":true,"engine":true,"name":"Stagebox A",
        "ports":[{"Owner":4096,"ID":{"Direction":1,"Index":1},"Role":""},{"Owner":4096,"ID":{"Direction":1,"Index":2},"Role":""}],
        "endpoints":[{"IDInternal":1,"Direction":2,"UserLabel":"Stagebox A","ChannelMap":[[1,{"Direction":1,"Index":1}],[2,{"Direction":1,"Index":2}]],"AdaptationData":[],"RedundantSetID":0}],
        "sendStates":[{"id":1,"fine":1,"name":"Stagebox A","destination":"239.0.0.1:5004"}]}]"#;
    let v = route::RouteView::build(peers, "{}").unwrap();
    let m = parse(&v.matrix_json());
    assert_eq!(
        m["sends"][0]["devices"][0]["groups"][0]["channels"][1]["label"],
        "2"
    );
    let rows = parse(&v.rows_json("[]"));
    assert_eq!(
        rows.as_array()
            .unwrap()
            .iter()
            .map(|r| r["type"].as_str().unwrap())
            .collect::<Vec<_>>(),
        ["device", "group", "channel", "channel"]
    );
    let t = parse(&v.trace_json(
        r#"{"type":"send","name":"Stagebox A","destination":"239.0.0.1:5004","channel":1}"#,
    ));
    assert_eq!(t["note"], "not received anywhere");
    let tap = parse(&v.tap_json("locked", r#"{"type":"deviceName","device":"ws://s/"}"#));
    assert_eq!(
        tap,
        json!({"type": "open", "open": {"type": "device", "device": "ws://s/", "editable": false}})
    );
}

#[test]
fn a_value_of_the_wrong_shape_is_left_out_never_the_whole_peer() {
    let d = peer::device(
        r#"{"id":"a","engine":true,"reachable":true,"name":7,
        "ports":[{"Owner":1,"ID":null,"Role":"x"},{"Owner":4096,"ID":{"Direction":2,"Index":1},"Role":null}],
        "states":[null,{"id":2,"fine":3,"name":"S","lastHeard":"soon"}],
        "deviceInfo":"no","health":{"links":["x",{"id":2,"grade":1}]}}"#,
    )
    .unwrap();
    assert_eq!(d.name, "");
    assert_eq!(d.ports.as_ref().unwrap().len(), 1);
    assert_eq!(d.ports.as_ref().unwrap()[0].role, "");
    assert_eq!(
        (
            d.states.len(),
            d.states[0].fine,
            d.states[0].last_heard_unix_ms
        ),
        (1, 3, 0)
    );
    assert!(d.info.is_none());
    assert_eq!(d.health.as_ref().unwrap().links.len(), 1);
    // One snapshot of a list that is no object is left out; the others are read.
    assert_eq!(peer::devices(r#"[1,{"id":"b"}]"#).unwrap().len(), 1);
}

#[test]
fn devices_found_and_addresses_are_the_cores() {
    let e = r#"[{"id":"ws://192.0.2.10:8080/","engine":true,"reachable":true,
      "devicesFound":[{"name":"AVIO","wsUrl":"","address":"192.0.2.26","aid":"001dc1fffe0a0b0c0000000000000000","caps":65536},
        {"name":"Amp","wsUrl":"ws://192.0.2.30:65001/","address":"192.0.2.30:65001","aid":"00000000000000000000000000000000","caps":0}]}]"#;
    assert_eq!(
        parse(&route::found_devices_json(e, e)),
        json!([
            {"host": "192.0.2.26", "name": "AVIO", "dante": true, "clock": "00-1D-C1-FF-FE-0A-0B-0C"},
            {"host": "192.0.2.30", "name": "Amp"}
        ])
    );
    assert_eq!(
        route::address_host("ws://[2001:db8::1]:65001/"),
        "2001:db8::1"
    );
    assert_eq!(
        route::normal_url("ws://192.0.2.10:8080"),
        "ws://192.0.2.10:8080/"
    );
    assert_eq!(route::dante_clock_identity("xyz"), "");
}

#[test]
fn a_peers_statuses_are_read_whatever_their_state() {
    let d = peer::device(r#"{"id":"a","statuses":[[2,{"State":9,"ErrorCode":0}]]}"#).unwrap();
    assert_eq!(d.statuses.len(), 1);
}

/// The tagged inputs (where a trace starts, what was tapped) are read by hand to keep the module
/// small; what they read is what the core's own serde form writes, every variant.
#[test]
fn a_tagged_input_reads_as_the_core_writes_it() {
    use anyway_route_core::view::{lock, trace};
    let froms = [
        trace::TraceFrom::Send {
            name: "Stage".into(),
            destination: "239.69.0.1".into(),
            channel: 3,
        },
        trace::TraceFrom::Receive {
            device: "a".into(),
            output: 2,
        },
        trace::TraceFrom::Input {
            device: "a".into(),
            input: 1,
        },
    ];
    for f in froms {
        let v = serde_json::to_value(&f).unwrap();
        assert_eq!(crate::input::trace_from(&v.to_string()), Ok(f));
    }
    let ofs = [
        lock::ValueOf::Route {
            row: "r".into(),
            col: "c".into(),
        },
        lock::ValueOf::Send {
            name: "Stage".into(),
            destination: "239.69.0.1".into(),
            channel: 1,
        },
        lock::ValueOf::Receive {
            device: "a".into(),
            output: 4,
        },
        lock::ValueOf::Clock { device: "a".into() },
        lock::ValueOf::Alert {
            device: "a".into(),
            id: "x".into(),
            subscription: Some(7),
            send: None,
        },
    ];
    let mut targets = vec![
        lock::Target::Cell {
            row: "r".into(),
            col: "c".into(),
        },
        lock::Target::DeviceName { device: "a".into() },
    ];
    targets.extend(ofs.into_iter().map(|of| lock::Target::Value { of }));
    for t in targets {
        let v = serde_json::to_value(&t).unwrap();
        assert_eq!(crate::input::target(&v.to_string()), Ok(t));
    }
    // What is not one of them is an error, as before.
    assert!(crate::input::target(r#"{"type":"nope"}"#).is_err());
    assert!(crate::input::trace_from(r#"{"type":"send","name":"S"}"#).is_err());
    assert!(crate::input::target(r#"{"type":"cell","row":"r","col":3}"#).is_err());
}

#[test]
fn a_tree_takes_folds_from_json() {
    let peers = r#"[{"id":"ws://s/","reachable":true,"engine":true,"name":"Stagebox A","role":"Stage",
        "ports":[{"Owner":4096,"ID":{"Direction":1,"Index":1},"Role":""}],
        "endpoints":[{"IDInternal":1,"Direction":2,"UserLabel":"Stagebox A","ChannelMap":[[1,{"Direction":1,"Index":1}]],"AdaptationData":[],"RedundantSetID":0}],
        "sendStates":[{"id":1,"fine":1,"name":"Stagebox A","destination":"239.0.0.1:5004"}]}]"#;
    let v = route::RouteView::build(peers, r#"{"byLocation":true}"#).unwrap();
    let t = parse(&v.tree_json(r#"{"folds":["t:l:Stage"]}"#));
    assert_eq!(t["locations"][0]["folded"], true);
    assert_eq!(t["locations"][0]["roots"], json!([]));
    let open = parse(&v.tree_json("{}"));
    assert_eq!(open["locations"][0]["roots"][0]["count"], 1);
}

#[test]
fn a_trace_view_from_json() {
    let peers = r#"[
        {"id":"ws://c/","reachable":true,"engine":true,"name":"Console","role":"FOH Booth",
         "ports":[{"Owner":4096,"ID":{"Direction":1,"Index":1},"Role":"Main L"}],
         "endpoints":[{"IDInternal":1,"Direction":2,"UserLabel":"Console mix","ChannelMap":[[1,{"Direction":1,"Index":1}]],"AdaptationData":[],"RedundantSetID":0}],
         "sendStates":[{"id":1,"fine":1,"name":"Console mix","destination":"239.0.0.2:5004"}]},
        {"id":"ws://amp/","reachable":true,"engine":true,"name":"Amp rack","role":"House",
         "ports":[{"Owner":4096,"ID":{"Direction":2,"Index":1},"Role":"Main L"}],
         "endpoints":[{"IDInternal":2,"Direction":1,"UserLabel":"Console mix","ChannelMap":[[1,{"Direction":2,"Index":1}]],"AdaptationData":[],"RedundantSetID":0}],
         "states":[{"id":2,"fine":3,"name":"Console mix"}]}]"#;
    let v = route::RouteView::build(peers, r#"{"byLocation":true}"#).unwrap();
    let t = parse(&v.trace_view_json(
        r#"{"type":"receive","device":"ws://amp/","output":1}"#,
        "{}",
    ));
    // In a build of the whole workspace the phone's crate turns on the core's feature `phone`,
    // which isolates each name (U+2068, U+2069); the page's own build has none.
    let what = t["what"].as_str().unwrap();
    assert_eq!(
        what.replace(['\u{2068}', '\u{2069}'], ""),
        "Console mix 1 → Amp rack Main L"
    );
    assert_eq!(t["sections"][0]["heading"], "Starts");
    let phone = parse(&v.trace_view_json(
        r#"{"type":"receive","device":"ws://amp/","output":1}"#,
        r#"{"phone":true}"#,
    ));
    assert_eq!(phone["what"], "");
    assert!(v.trace_view_json("{}", "{}").contains("error"));
    assert!(v
        .trace_view_json(
            r#"{"type":"receive","device":"x","output":1}"#,
            r#"{"phone":3}"#
        )
        .contains("error"));
}

/// The peer's and the page's structs are read by hand (peer::Members) as serde's derive read
/// them, error for error: an object by name, an array by place, a member of the wrong shape left
/// out (peer).
#[test]
fn members_read_as_serdes_derive_read_them() {
    // By place: `[Owner, ID, Role]`; an entry longer than its struct is left out.
    let d = peer::device(
        r#"{"id":"a","ports":[[4097,{"Direction":1,"Index":3},"In"],[1,{"Direction":1,"Index":3},"x","extra"]],
        "statuses":[[2,{"State":4,"ErrorCode":0}],[3,{"State":4},5],[70000,{}]]}"#,
    )
    .unwrap();
    let ports = d.ports.unwrap();
    assert_eq!(
        (ports.len(), ports[0].owner, ports[0].role.as_str()),
        (1, 4097, "In")
    );
    assert_eq!(d.statuses.len(), 2);
    // Errors in serde's words.
    let err = |r: Result<Device, String>| r.unwrap_err();
    use anyway_route_core::view::Device;
    assert_eq!(
        err(peer::device("null")),
        "invalid type: null, expected struct Snapshot"
    );
    assert_eq!(
        err(peer::device(
            "[1,2,3,4,5,6,7,8,9,10,11,12,13,14,15,16,17,18,19,20,21,22,23,24,25,26,27,28,29,30,31,32,33,34]"
        )),
        "invalid length 34, expected fewer elements in array"
    );
    assert_eq!(
        peer::map("[[1]]").unwrap_err(),
        "invalid length 1, expected a tuple of size 2"
    );
    assert_eq!(
        peer::map(r#"[[1,{"Direction":2,"Index":1},3]]"#).unwrap_err(),
        "invalid length 3, expected fewer elements in array"
    );
    assert_eq!(
        peer::map("[[70000,{}]]").unwrap_err(),
        "invalid value: integer `70000`, expected u16"
    );
    assert_eq!(
        peer::counters("{}").unwrap_err(),
        "invalid type: map, expected a sequence"
    );
}

/// The options and the lock's mode are read by hand as the core's serde form reads them.
#[test]
fn options_read_as_the_core_reads_them() {
    use anyway_route_core::view::{lock, matrix::MatrixOptions, tree::TreeOptions};
    let inputs = [
        "{}",
        "null",
        "[]",
        "[true]",
        "[true,false]",
        "[true,false,null]",
        "[true,null,[\"a\"],1]",
        "7",
        r#"{"byLocation":true,"splitKind":true,"x":1}"#,
        r#"{"byLocation":true,"home":"ws://a/"}"#,
        r#"{"home":null}"#,
        r#"{"home":3}"#,
        r#"{"byLocation":1}"#,
        r#"{"splitKind":null}"#,
        r#"{"problemsOnly":true,"fromHere":"ws://a/","folds":["t:b","t:a","t:b"]}"#,
        r#"{"fromHere":null,"folds":[]}"#,
        r#"{"fromHere":3}"#,
        r#"{"folds":"x"}"#,
        r#"{"folds":[1]}"#,
        r#"{"problemsOnly":"x","folds":[1]}"#,
    ];
    // As the page read them before: by way of a Value.
    fn by_serde<T: serde::de::DeserializeOwned>(s: &str) -> Result<T, String> {
        T::deserialize(parse(s)).map_err(|e| e.to_string())
    }
    for s in inputs {
        let serde_m = by_serde::<MatrixOptions>(s);
        let serde_t = by_serde::<TreeOptions>(s);
        let hand_m = crate::peer::read_with(s, crate::peer::record::<MatrixOptions>);
        let hand_t = crate::peer::read_with(s, crate::peer::record::<TreeOptions>);
        assert_eq!(hand_m, serde_m, "{s}");
        assert_eq!(hand_t, serde_t, "{s}");
    }
    for m in ["locked", "edit", "direct", "unlocked", "Locked", ""] {
        let serde_mode = serde_json::from_value::<lock::Mode>(json!(m)).map_err(|e| e.to_string());
        assert_eq!(route::mode_of(m), serde_mode, "{m}");
    }
}

#[test]
fn locations_and_the_lock_answer_from_peers_and_screens() {
    let peers = r#"[{"id":"c","engine":true,"name":"Console","role":"FOH Booth / Rack B"},
        {"id":"l","engine":true,"name":"Laptop","role":"FOH Booth"},
        {"id":"n","engine":true,"name":"New"}]"#;
    let s = parse(&route::location_suggest_json(peers, "n", "Fo"));
    assert_eq!(s[0]["text"], "FOH Booth");
    assert_eq!(s[0]["inUse"], "2 devices");
    assert_eq!(s[1]["parent"], "FOH Booth / ");
    let q = parse(&route::location_question_json(peers, "n", "FohBooth"));
    assert_eq!(q["ask"], "Use FOH Booth?");
    assert_eq!(q["keep"], "Keep FohBooth");
    assert_eq!(
        route::location_question_json(peers, "n", "FOH Booth"),
        "null"
    );
    let v = route::RouteView::build("[]", "{}").unwrap();
    assert_eq!(v.crossing_json("locked", "a", "b"), "null");
    assert!(v.crossing_json("bad", "a", "b").contains("error"));
}

#[test]
fn alerts_and_a_device_page_from_json() {
    let peers = r#"[{"id":"ws://192.0.2.10:65001/","reachable":true,"engine":true,"name":"Amp rack",
        "identity":{"model":"Anyway Route engine","version":"0.1.0"},
        "ports":[{"Owner":4096,"ID":{"Direction":2,"Index":1},"Role":"Main L"}],"endpoints":[],
        "deviceInfo":{"aid":"0123456789abcdef0123456789abcdef","caps":0,"state":0,"uptime":250},
        "states":[{"id":2,"fine":1,"name":"Console mix"}],
        "alerts":[{"seq":5,"kind":3,"level":1,"id":2,"since":1766349666000,"text":"no sound"},
                  {"seq":6,"kind":1,"level":2,"id":0,"since":1766349667000,"text":"clock"}],
        "acknowledgedAlerts":[{"seq":5,"text":"no sound"}],
        "access":{"role":2,"locked":false},"operational":"NormalOperation"},
        {"id":"192.0.2.30:65000","reachable":true,"engine":false,"name":"Other"}]"#;
    let v = route::RouteView::build(peers, "{}").unwrap();
    let a = parse(&v.alerts_json("{}"));
    assert_eq!(a[0]["about"], "clock", "fail first");
    assert_eq!(a[0]["acked"], false);
    assert_eq!(a[1]["acked"], true);
    assert_eq!(a[1]["engineKeeps"], true);
    assert_eq!(a[1]["key"], "ws://192.0.2.10:65001/#5");
    assert_eq!(
        a[1]["id"],
        "0123456789abcdef0123456789abcdef#5#1766349666000"
    );
    assert_eq!(a[1]["since"], 1766349666000u64);
    assert_eq!(
        a[0]["opens"]["of"],
        json!({"type": "clock", "device": "ws://192.0.2.10:65001/"})
    );
    assert_eq!(a[1]["about"], "Console mix");
    assert_eq!(a[1]["opens"]["of"]["type"], "alert");
    assert_eq!(a[1]["opens"]["of"]["subscription"], 2);
    let p = parse(&v.device_page_json("ws://192.0.2.10:65001/"));
    assert_eq!(p["name"], "Amp rack");
    assert_eq!(p["canOperate"], true);
    assert_eq!(p["canAdminister"], false);
    assert_eq!(p["adminWhy"], "needs admin");
    let facts: Vec<(String, String)> = p["facts"]
        .as_array()
        .unwrap()
        .iter()
        .map(|f| {
            (
                f["label"].as_str().unwrap().into(),
                f["value"].as_str().unwrap().into(),
            )
        })
        .collect();
    let fact = |l: &str| facts.iter().find(|(k, _)| k == l).map(|(_, v)| v.as_str());
    assert_eq!(fact("Model"), Some("Anyway Route engine"));
    assert_eq!(fact("Uptime"), Some("4 min 10 s"));
    assert_eq!(fact("State"), Some("Normal"));
    assert_eq!(fact("Access"), Some("Operator"));
    assert_eq!(p["card"], "Sound device, 0 in, 1 out");
    assert_eq!(p["outputGroups"][0]["kind"], "Jack");
    assert_eq!(v.device_page_json("192.0.2.30:65000"), "null");
    assert_eq!(v.device_page_json("ws://nowhere/"), "null");
    // An engine that does not keep its alerts (no acknowledgedAlerts): never acked here.
    let old = route::RouteView::build(
        r#"[{"id":"a","reachable":true,"engine":true,"alerts":[{"seq":1,"kind":1,"level":1,"id":0,"since":0,"text":"x"}],"acknowledgedAlerts":null}]"#,
        "{}",
    )
    .unwrap();
    let a = parse(&old.alerts_json("{}"));
    assert_eq!(
        (a[0]["engineKeeps"].clone(), a[0]["acked"].clone()),
        (json!(false), json!(false))
    );
    assert!(route::RouteView::build("x", "{}").is_err());
}

#[test]
fn a_full_snapshot_comes_through_member_by_member() {
    use anyway_control_device::model::{OcaIODirection, OcaMediaStreamEndpointState};
    // Every member set to a value other than its default: pins each hand-typed key.
    let d = peer::device(
        r#"{"id":"ws://192.0.2.10:65001/","reachable":true,"engine":true,"name":"Console",
        "foundName":"Console found","role":"FOH Booth",
        "ports":[{"Owner":4096,"ID":{"Direction":2,"Index":3},"Role":"Main L"}],
        "endpoints":[{"IDInternal":2,"Direction":1,"UserLabel":"L","ChannelMap":[[1,{"Direction":2,"Index":3}]],
          "AdaptationData":[97],"RedundantSetID":3}],
        "endpointsStale":true,
        "statuses":[[2,{"State":4,"ErrorCode":7}]],
        "deviceInfo":{"aid":"000102030405060708090a0b0c0d0e0f","caps":131072,"state":2,"uptime":93784},
        "states":[{"id":2,"fine":1,"flags":64,"name":"X","identity":"ident","lastHeard":1797856496000,"delay":3.5}],
        "sendStates":[{"id":1,"fine":2,"flags":8,"name":"S","uid":"u1","destination":"239.0.0.1:5004","sent":9}],
        "streamsSeen":[{"name":"N","origin":"o","sessionId":"11","host":"192.0.2.20","destination":"239.0.0.2:5004",
          "channels":2,"encoding":"L24","sampleRate":48000,"packetTime":1000,"own":true}],
        "devicesFound":[{"name":"F","wsUrl":"ws://192.0.2.30/","address":"192.0.2.30:65000",
          "aid":"0f0e0d0c0b0a09080706050403020100","caps":65536}],
        "alerts":[{"seq":4,"kind":3,"level":2,"id":2,"since":1500,"text":"t"}],
        "health":{"links":[{"id":2,"grade":2}],"known":5,"pathDelayNs":31000,"offsetMinNs":-20,"offsetMaxNs":30,
          "jitterMinNs":400,"jitterMaxNs":900,"leaderChanges":"9007199254740993"},
        "clock":{"domain":5,"role":2,"locked":true,"settings":{"priority1":1,"priority2":128,"neverLead":true},
          "known":255,"leader":{"identity":"L-ID","priority1":128,"clockClass":6,"accuracy":33,"variance":20061},
          "own":{"identity":"O-ID","priority1":250,"priority2":127,"clockClass":248,"accuracy":254,"variance":65535},
          "offsetNs":-1500,"jitterNs":830,"steadiness":17,"timestamping":2},
        "deviceStates":[{"code":3,"text":"x"}],
        "counterReads":[{"at":2000,"entries":[{"id":2,"lost":1,"late":2,"gaps":3,"resyncs":4}]}],
        "identity":{"name":"ignored","model":"Anyway Route engine","version":"0.1.0"},
        "access":{"role":2,"locked":true},
        "webUrl":"http://192.0.2.10:8080/","metricsUrl":"http://192.0.2.10:9100/metrics",
        "operational":3,
        "acknowledgedAlerts":[{"seq":4,"text":"t"}],
        "hasEngine":false,
        "history":[{"seq":9,"time":9500,"id":2,"line":"renamed",
          "source":{"kind":3,"principal":"p","name":"Laptop","via":2,"peer":"192.0.2.50:5000"}},
          {"seq":8,"time":0,"id":0,"line":"x","source":"Console"}],
        "clockHistory":[{"time":2000,"role":2,"locked":true,"known":7,"offsetNs":-3,"pathDelayNs":12000,
          "jitterNs":300,"leader":"L-ID"}],
        "unsupported":["clock",7,"health"]}"#,
    )
    .unwrap();
    assert_eq!(
        (
            d.id.as_str(),
            d.reachable,
            d.engine,
            d.name.as_str(),
            d.found_name.as_str(),
            d.role.as_deref()
        ),
        (
            "ws://192.0.2.10:65001/",
            true,
            Some(true),
            "Console",
            "Console found",
            Some("FOH Booth")
        )
    );
    let port = &d.ports.as_ref().unwrap()[0];
    assert_eq!(
        (port.owner, port.id.index, port.role.as_str()),
        (4096, 3, "Main L")
    );
    assert_eq!(port.id.direction, OcaIODirection::Output);
    let e = &d.endpoints.as_ref().unwrap()[0];
    assert_eq!(
        (
            e.id_internal,
            e.user_label.as_str(),
            e.redundant_set_id,
            e.adaptation_data.as_slice(),
            e.channel_map.0[0].1.index
        ),
        (2, "L", 3, &[97u8][..], 3)
    );
    assert_eq!(e.direction, OcaIODirection::Input);
    assert_eq!(e.channel_map.0[0].0, 1, "the stream channel");
    assert_eq!(e.channel_map.0[0].1.direction, OcaIODirection::Output);
    assert!(d.endpoints_stale);
    assert_eq!((d.statuses[0].0, d.statuses[0].1.error_code), (2, 7));
    assert_eq!(
        d.statuses[0].1.state,
        OcaMediaStreamEndpointState::try_from(4).unwrap()
    );
    let i = d.info.as_ref().unwrap();
    assert_eq!(
        (i.aid[15], i.caps, i.state, i.uptime_s),
        (15, 131072, 2, 93784)
    );
    let s = &d.states[0];
    assert_eq!(
        (
            s.endpoint,
            s.fine,
            s.flags,
            s.name.as_str(),
            s.identity.as_str(),
            s.last_heard_unix_ms,
            s.delay_ms
        ),
        (2, 1, 64, "X", "ident", 1797856496000, 3.5)
    );
    let s = &d.send_states[0];
    assert_eq!(
        (
            s.endpoint,
            s.fine,
            s.flags,
            s.name.as_str(),
            s.uid.as_str(),
            s.destination.as_str(),
            s.sent
        ),
        (1, 2, 8, "S", "u1", "239.0.0.1:5004", 9)
    );
    let s = &d.streams_seen[0];
    assert_eq!(
        (
            s.name.as_str(),
            s.origin.as_str(),
            s.session_id,
            s.host.as_str(),
            s.destination.as_str()
        ),
        ("N", "o", 11, "192.0.2.20", "239.0.0.2:5004")
    );
    assert_eq!(
        (
            s.channels,
            s.encoding.as_str(),
            s.sample_rate,
            s.packet_time_us,
            s.own
        ),
        (2, "L24", 48000, 1000, true)
    );
    let f = &d.devices_found[0];
    assert_eq!(
        (
            f.name.as_str(),
            f.ws_url.as_str(),
            f.address.as_str(),
            f.aid[0],
            f.caps
        ),
        ("F", "ws://192.0.2.30/", "192.0.2.30:65000", 15, 65536)
    );
    let a = &d.alerts[0];
    assert_eq!(
        (a.seq, a.kind, a.level, a.endpoint, a.text.as_str()),
        (4, 3, 2, 2, "t")
    );
    assert_eq!((a.since.seconds, a.since.nanoseconds), (1, 500_000_000));
    assert_eq!(d.health.as_ref().unwrap().links[0].endpoint, 2);
    assert_eq!(d.health.as_ref().unwrap().links[0].grade, 2);
    let c = d.clock.as_ref().unwrap();
    assert_eq!(
        (
            c.clock.domain,
            c.clock.role,
            c.clock.locked,
            c.priority1,
            c.priority2,
            c.never_lead
        ),
        (5, 2, true, 1, 128, true)
    );
    assert_eq!(
        (d.device_states[0].code, d.device_states[0].text.as_str()),
        (3, "x")
    );
    assert!(d.device_states_read);
    let r = &d.counter_reads[0];
    let ce = &r.entries[0];
    assert_eq!(
        (r.at_ms, ce.id, ce.lost, ce.late, ce.gaps, ce.resyncs),
        (2000, 2, 1, 2, 3, 4)
    );
    assert_eq!(
        (d.model.as_str(), d.version.as_str()),
        ("Anyway Route engine", "0.1.0")
    );
    let x = d.access.as_ref().unwrap();
    assert_eq!((x.role, x.locked), (2, true));
    assert_eq!(
        (d.web_url.as_str(), d.metrics_url.as_str()),
        ("http://192.0.2.10:8080/", "http://192.0.2.10:9100/metrics")
    );
    assert_eq!(d.operational, Some(3));
    assert_eq!(d.acknowledged, Some(vec![(4, "t".to_string())]));
    let h = d.health.as_ref().unwrap();
    assert_eq!(
        (
            h.known,
            h.path_delay_ns,
            h.offset_min_ns,
            h.offset_max_ns,
            h.jitter_min_ns,
            h.jitter_max_ns,
            h.leader_changes
        ),
        (5, 31000, -20, 30, 400, 900, 9007199254740993)
    );
    let k = &c.clock;
    assert_eq!(
        (
            k.known,
            k.leader_identity.as_str(),
            k.leader_priority1,
            k.leader_class,
            k.leader_accuracy,
            k.leader_variance
        ),
        (255, "L-ID", 128, 6, 33, 20061)
    );
    assert_eq!(
        (
            k.own_identity.as_str(),
            k.own_priority1,
            k.own_priority2,
            k.own_class,
            k.own_accuracy,
            k.own_variance
        ),
        ("O-ID", 250, 127, 248, 254, 65535)
    );
    assert_eq!(
        (k.offset_ns, k.jitter_ns, k.steadiness, k.timestamping),
        (-1500, 830, 17, 2)
    );
    assert_eq!(d.has_engine, Some(false));
    let l = &d.history[0];
    assert_eq!(
        (
            l.seq,
            l.time.seconds,
            l.time.nanoseconds,
            l.endpoint,
            l.line.as_str()
        ),
        (9, 9, 500_000_000, 2, "renamed")
    );
    let s = &l.source;
    assert_eq!(
        (
            s.kind,
            s.principal.as_str(),
            s.name.as_str(),
            s.via,
            s.peer.as_str()
        ),
        (3, "p", "Laptop", 2, "192.0.2.50:5000")
    );
    assert_eq!(
        d.history[1].source.name, "Console",
        "a source as text is its name"
    );
    let p = &d.clock_history[0];
    assert_eq!(
        (
            p.time.seconds,
            p.role,
            p.locked,
            p.known,
            p.offset_ns,
            p.path_delay_ns,
            p.jitter_ns,
            p.leader.as_str()
        ),
        (2, 2, true, 7, -3, 12000, 300, "L-ID")
    );
    assert_eq!(
        d.unsupported,
        ["clock", "health"],
        "a member that is no name is left out"
    );
    // The operational state by its name, as anyway-control-web may give it.
    let n = peer::device(r#"{"id":"a","operational":"NormalOperation"}"#).unwrap();
    assert_eq!(n.operational, Some(0));
    let n = peer::device(r#"{"id":"a","operational":"Shutdown"}"#).unwrap();
    assert_eq!(n.operational, Some(4));
    let n = peer::device(r#"{"id":"a"}"#).unwrap();
    assert_eq!(
        (n.operational, n.access.is_none(), n.acknowledged.is_none()),
        (None, true, true)
    );
    assert!(!n.device_states_read, "left out: not read");
    let n = peer::device(r#"{"id":"a","deviceStates":[]}"#).unwrap();
    assert!(n.device_states_read && n.device_states.is_empty());
}

#[test]
fn answers_serialise_as_serde_json_serialises_them() {
    use anyway_route_core::view::{
        alerts, device_page, fold, lock, matrix, trace, trace_view, tree,
    };
    use std::collections::BTreeSet;
    fn same<T: serde::Serialize>(what: &str, t: T) {
        assert_eq!(
            crate::out::value(&t).unwrap().to_string(),
            serde_json::to_value(&t).unwrap().to_string(),
            "{what}"
        );
    }
    let peers = r#"[
        {"id":"ws://c/","reachable":true,"engine":true,"name":"Console","role":"FOH Booth",
         "ports":[{"Owner":4096,"ID":{"Direction":1,"Index":1},"Role":"Main L"},{"Owner":4096,"ID":{"Direction":2,"Index":1},"Role":"Ch 1"}],
         "endpoints":[{"IDInternal":1,"Direction":2,"UserLabel":"Console mix","ChannelMap":[[1,{"Direction":1,"Index":1}]],"AdaptationData":[],"RedundantSetID":0},
                      {"IDInternal":3,"Direction":1,"UserLabel":"Gone","ChannelMap":[[1,{"Direction":2,"Index":1}]],"AdaptationData":[],"RedundantSetID":0}],
         "sendStates":[{"id":1,"fine":1,"name":"Console mix","destination":"239.0.0.2:5004"}],
         "states":[{"id":3,"fine":2,"name":"Gone","delay":1.25}],
         "deviceInfo":{"aid":"000102030405060708090a0b0c0d0e0f","caps":131072,"uptime":90061},
         "alerts":[{"seq":1,"kind":3,"level":2,"id":3,"since":1797856496123,"text":"late"}],
         "clock":{"domain":0,"role":2,"locked":true,"settings":{"priority1":1,"priority2":128}}},
        {"id":"ws://amp/","reachable":true,"engine":true,"name":"Amp rack","role":"House",
         "ports":[{"Owner":4096,"ID":{"Direction":2,"Index":1},"Role":"Main L"}],
         "endpoints":[{"IDInternal":2,"Direction":1,"UserLabel":"Console mix","ChannelMap":[[1,{"Direction":2,"Index":1}]],"AdaptationData":[],"RedundantSetID":0}],
         "states":[{"id":2,"fine":3,"name":"Console mix"}]}]"#;
    let devices = peer::devices(peers).unwrap();
    for o in [
        matrix::MatrixOptions::default(),
        matrix::MatrixOptions {
            by_location: true,
            split_kind: true,
            ..Default::default()
        },
    ] {
        let m = matrix::matrix(&devices, &o);
        same("matrix", &m);
        same("devices", fold::devices(&m));
        same("rows", fold::drawn_rows(&m, &BTreeSet::new()));
        same("columns", fold::drawn_columns(&m, &BTreeSet::new()));
        same("alerts", alerts::alert_list(&devices));
        same(
            "tree",
            tree::tree(&m, &devices, &tree::TreeOptions::default()),
        );
        for id in ["ws://c/", "ws://amp/", "none"] {
            same("device page", device_page::device_page(&m, &devices, id));
            same("focus", fold::focus(&m, id));
        }
        let froms = [
            trace::TraceFrom::Send {
                name: "Console mix".into(),
                destination: "239.0.0.2:5004".into(),
                channel: 1,
            },
            trace::TraceFrom::Receive {
                device: "ws://amp/".into(),
                output: 1,
            },
            trace::TraceFrom::Input {
                device: "ws://c/".into(),
                input: 1,
            },
        ];
        for f in &froms {
            same("trace", trace::trace(&m, &devices, f));
            for phone in [false, true] {
                let o = trace_view::TraceViewOptions { phone };
                same("trace view", trace_view::trace_view(&m, &devices, f, &o));
            }
        }
        for mode in [lock::Mode::Locked, lock::Mode::Edit, lock::Mode::Direct] {
            let rows = fold::drawn_rows(&m, &BTreeSet::new());
            let cols = fold::drawn_columns(&m, &BTreeSet::new());
            for r in &rows {
                for c in &cols {
                    let r = serde_json::to_value(r).unwrap();
                    let c = serde_json::to_value(c).unwrap();
                    let (r, c) = (
                        r["key"].as_str().unwrap_or(""),
                        c["key"].as_str().unwrap_or(""),
                    );
                    same("crossing", lock::crossing(&m, &devices, mode, r, c));
                }
            }
        }
    }
    // The values serde_json gives for the shapes the derive can write.
    same("float", (1.5f32, f64::NAN, 0.1f32, -0.0f64));
    same("text", ('x', "a\u{1}b", String::new()));
    same("options", (Some(1u8), None::<u8>, ()));
    same("numbers", (i64::MIN, u64::MAX, -1i8, 65535u16));
    same("bytes", serde_bytes_like(&[1, 2, 255]));
    let mut map = std::collections::BTreeMap::new();
    map.insert(3u32, "c");
    map.insert(1u32, "a");
    same("number keys", &map);
    same(
        "bool keys",
        std::collections::BTreeMap::from([(true, 1), (false, 2)]),
    );
    assert!(crate::out::value(std::collections::BTreeMap::from([((1, 2), 1)])).is_err());
    assert!(serde_json::to_value(std::collections::BTreeMap::from([((1, 2), 1)])).is_err());
}

/// A value serialised as bytes (`serialize_bytes`).
fn serde_bytes_like(b: &[u8]) -> impl serde::Serialize + '_ {
    struct Bytes<'a>(&'a [u8]);
    impl serde::Serialize for Bytes<'_> {
        fn serialize<S: serde::Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
            s.serialize_bytes(self.0)
        }
    }
    Bytes(b)
}

#[test]
fn the_clocks_tab_and_a_device_pages_clock_and_history_from_json() {
    let peers = r#"[{"id":"ws://192.0.2.11:65001/","reachable":true,"engine":true,"name":"Stagebox A",
        "ports":[],"endpoints":[{"IDInternal":2,"Direction":2,"UserLabel":"Stage","ChannelMap":[],
          "AdaptationData":[],"RedundantSetID":0}],
        "clock":{"domain":0,"role":1,"locked":true,"known":12,
          "own":{"identity":"02-00-00-FF-FE-00-00-01","priority1":1,"priority2":128,"clockClass":248,
            "accuracy":254,"variance":65535},
          "settings":{"priority1":1,"priority2":128,"neverLead":false}},
        "health":{"known":1,"pathDelayNs":900,"leaderChanges":0},
        "history":[{"seq":3,"time":4000,"id":2,"line":"renamed","source":{"kind":2}}],
        "clockHistory":[{"time":1000,"role":1,"locked":true,"known":2,"pathDelayNs":900}],
        "unsupported":[]},
        {"id":"ws://192.0.2.12:65001/","reachable":true,"engine":true,"name":"Console","clock":null,
          "unsupported":["clock"]}]"#;
    let v = route::RouteView::build(peers, "{}").unwrap();
    let tab = parse(&v.clocks_json("{}"));
    let c = tab["items"].as_array().unwrap();
    assert_eq!(c.len(), 2);
    assert_eq!(
        (
            &c[0]["key"],
            &c[0]["name"],
            &c[0]["settable"],
            &c[0]["role"]
        ),
        (
            &json!("ws://192.0.2.12:65001/"),
            &json!("Console"),
            &json!(false),
            &json!("auto")
        )
    );
    assert_eq!(
        c[0]["rows"][0]["value"],
        "unknown (not reported by this device)"
    );
    assert_eq!(
        c[1]["summary"],
        json!({"state": "Leader", "offset": "—", "rank": "1/1", "warning": "", "alarm": false, "title": ""})
    );
    assert_eq!(c[1]["role"], "primary");
    assert_eq!(
        c[1]["rows"][0],
        json!({"label": "Clock", "value": "leading: it serves as a PTP leader, domain 0"})
    );
    let p = parse(&v.device_page_json("ws://192.0.2.11:65001/"));
    assert_eq!(p["clock"]["settable"], true);
    assert_eq!(p["clock"]["role"], "primary");
    let labels: Vec<&str> = p["clock"]["rows"]
        .as_array()
        .unwrap()
        .iter()
        .map(|r| r["label"].as_str().unwrap())
        .collect();
    assert!(labels.contains(&"Never lead") && labels.contains(&"Last 1 s"));
    assert!(
        !labels.contains(&"Role"),
        "the role in force is the select's"
    );
    assert_eq!(
        p["history"],
        json!([{"seq": 3, "time": 4000, "about": "Stage", "text": "renamed", "who": "anonymous"}])
    );
}

#[test]
fn the_clocks_options_are_read_and_a_leader_alarm_settles_from_json() {
    use anyway_route_core::view::clocks::ClockOptions;
    let read = |s: &str| crate::peer::read_with(s, crate::peer::record::<ClockOptions>);
    assert_eq!(read("{}"), Ok(ClockOptions::default()));
    assert_eq!(
        read(r#"{"known":["x"],"seen":[["clocks#a#0",5]],"now":9,"settleMs":3}"#),
        Ok(ClockOptions {
            known: vec!["x".into()],
            seen: vec![("clocks#a#0".into(), 5)],
            now: 9,
            settle_ms: 3,
        })
    );
    assert!(read(r#"{"seen":[["a"]]}"#).is_err());
    assert!(read(r#"{"now":"soon"}"#).is_err());
    // Two engines follow a clock that is no engine's, at priority1 0: an unknown leader.
    let follower = |id: &str, own: &str| {
        format!(
            r#"{{"id":"{id}","reachable":true,"engine":true,"name":"{id}","clock":{{"domain":0,"role":2,
            "locked":true,"known":{k},"leader":{{"identity":"02-00-00-FF-FE-AA-BB-CC","priority1":0,
            "clockClass":248,"accuracy":254,"variance":65535}},"own":{{"identity":"{own}"}},
            "settings":{{"priority1":250,"priority2":128,"neverLead":false}}}}}}"#,
            k = 1 | 2 | 4
        )
    };
    let peers = format!(
        "[{},{}]",
        follower("ws://192.0.2.11/", "02-00-00-FF-FE-00-00-01"),
        follower("ws://192.0.2.12/", "02-00-00-FF-FE-00-00-02")
    );
    let v = route::RouteView::build(&peers, "{}").unwrap();
    let id = "clocks#unknown-0-02-00-00-FF-FE-AA-BB-CC#0";
    let early = format!(r#"{{"now":2000,"settleMs":10000,"seen":[["{id}",1000]]}}"#);
    assert_eq!(parse(&v.alerts_json(&early)), json!([]));
    let tab = parse(&v.clocks_json(&early));
    assert_eq!(tab["seen"], json!([[id, 1000]]));
    assert_eq!(tab["leadersNow"], json!(["02-00-00-FF-FE-AA-BB-CC"]));
    assert_eq!(tab["items"][2]["summary"]["alarm"], false, "not yet");
    let late = format!(r#"{{"now":11000,"settleMs":10000,"seen":[["{id}",1000]]}}"#);
    let a = parse(&v.alerts_json(&late));
    assert_eq!(
        (
            &a[0]["id"],
            &a[0]["since"],
            &a[0]["engine"],
            &a[0]["opens"]["of"]
        ),
        (
            &json!(id),
            &json!(1000),
            &json!("Clocks"),
            &json!({"type": "clock", "device": "clock:02-00-00-FF-FE-AA-BB-CC"})
        )
    );
    let tab = parse(&v.clocks_json(&late));
    assert_eq!(tab["items"][2]["key"], "clock:02-00-00-FF-FE-AA-BB-CC");
    assert_eq!(tab["items"][2]["summary"]["alarm"], true);
    assert!(v.clocks_json("7").contains("error"));
}

#[test]
fn the_levels_exports_say_what_the_core_does() {
    assert_eq!(
        crate::route::level_codes(&[f64::NAN, f64::NAN, -144.0, -144.0, 0.0, -3.0]),
        [0, 1, 255]
    );
    assert_eq!(
        crate::route::level_words(f64::NAN, f64::NAN),
        "not measured"
    );
}

#[test]
fn the_link_summary_reads_the_pages_devices_and_gives_the_cores_words() {
    let devices = r#"[{"name":"Laptop","state":"live","since_ms":null,"connected":true},
        {"name":"Pi 2","state":"lost","since_ms":1797964930000,"connected":false,"key":"ignored"}]"#;
    let v: serde_json::Value =
        serde_json::from_str(&crate::route::link_summary_json(devices, 0.0)).unwrap();
    assert_eq!(v["state"], "degraded");
    assert_eq!(v["text"], "Laptop \u{b7} Live");
    assert_eq!(v["count"], "1 of 2 live");
    assert_eq!(
        v["devices"][0]["text"],
        "Pi 2 \u{b7} Not reachable since 18:42"
    );
    assert_eq!(v["devices"][1]["connected"], true);
    // What is no list of devices is said, not guessed at.
    let bad: serde_json::Value =
        serde_json::from_str(&crate::route::link_summary_json("{}", 0.0)).unwrap();
    assert!(bad["error"].is_string(), "{bad}");
}

#[test]
fn a_view_with_the_long_lists_kept_is_the_view_of_the_whole_snapshots() {
    let seen = r#"[{"name":"Mic","origin":"192.0.2.9","sessionId":"7","host":"192.0.2.9","destination":"239.0.0.1:5004","channels":2,"encoding":"L24","sampleRate":48000,"packetTime":1000,"own":false}]"#;
    let found = r#"[{"name":"Box","wsUrl":"","address":"192.0.2.77","aid":"0123456789abcdef0123456789abcdef","caps":65536}]"#;
    let peer = |lists: &str| {
        format!(
            r#"{{"id":"ws://192.0.2.1:8080/","reachable":true,"engine":true,"name":"Desk"{lists}}}"#
        )
    };
    let whole = format!(
        "[{}]",
        peer(&format!(r#","streamsSeen":{seen},"devicesFound":{found}"#))
    );
    let mut lists = route::Lists::default();
    lists.set(&format!(
        r#"{{"id":"ws://192.0.2.1:8080/","streamsSeen":{seen},"devicesFound":{found}}}"#
    ));
    let light = format!("[{}]", peer(""));
    let of = |v: route::RouteView| (v.matrix_json(), v.devices_json());
    let old = of(route::RouteView::build(&whole, "{}").unwrap());
    assert!(old.0.contains("Mic") && old.0.contains("Box"), "{}", old.0);
    assert_eq!(
        of(route::RouteView::build_with(&light, "{}", &lists).unwrap()),
        old
    );
    // What is not a snapshot changes nothing; an engine that went takes its lists with it.
    lists.set("[]");
    lists.keep("not a list");
    assert_eq!(
        of(route::RouteView::build_with(&light, "{}", &lists).unwrap()),
        old
    );
    lists.keep("[]");
    let gone = of(route::RouteView::build_with(&light, "{}", &lists).unwrap());
    assert!(!gone.0.contains("Mic") && !gone.0.contains("Box"));
}

#[test]
fn an_edit_waits_in_the_lock_until_its_take() {
    let peers = r#"[{"id":"ws://c/","reachable":true,"engine":true,"name":"Console",
        "deviceInfo":{"aid":"0102030405060708090a0b0c0d0e0f10"},
        "ports":[{"Owner":1,"ID":{"Direction":2,"Index":1},"Role":"Out 1"}],"endpoints":[],
        "streamsSeen":[{"name":"Mix","destination":"239.0.0.1:5004","host":"192.0.2.9","channels":2}]}]"#;
    let v = route::RouteView::build(peers, "{}").unwrap();
    let m = parse(&v.matrix_json());
    let sends = &m["sends"][0]["devices"];
    let from = sends
        .as_array()
        .unwrap()
        .iter()
        .find(|d| d["groups"][0].is_object());
    let row = from.unwrap()["groups"][0]["channels"][1]["key"].clone();
    let col = m["receives"][0]["devices"][0]["blocks"][0]["channels"][0]["key"].clone();
    let (row, col) = (row.as_str().unwrap(), col.as_str().unwrap());
    let t = parse(&v.tap_json(
        "edit",
        &json!({"type":"cell","row":row,"col":col}).to_string(),
    ));
    assert_eq!(t, json!({"type": "edit"}));
    let mut l = route::Lock::new("", "");
    let state = |l: &mut route::Lock, v, now| parse(&l.on("state", v, "", "", now, true));
    assert_eq!(l.act("press", "Locked", "", 1.0, 1.0, true), "");
    assert_eq!(
        l.on("edit", &v, row, col, 1.0, true),
        "Mix 2 → Console Out 1"
    );
    let s = state(&mut l, &v, 2.0);
    let marks = json!([[row, col, "coming", "planned on"]]);
    assert_eq!(
        s,
        json!([
            ["edit", "Take 1", "", "Edits wait for TAKE", "", ""],
            true,
            false,
            false,
            marks
        ])
    );
    assert_eq!(
        parse(&l.list())[0],
        json!(["1 planned", "Nothing changes until TAKE.", ""])
    );
    assert_eq!(parse(&l.list())[1][2], "Mix · 2");
    assert_eq!(parse(&l.list())[1][7], "");
    let kept = l.act("saved", "", "", 0.0, 0.0, true);
    assert_eq!(l.act("press", "Take 1", "", 3.0, 3.0, true), "take");
    assert_eq!(l.act("devices", "", "", 0.0, 0.0, true), "ws://c/");
    let one = parse(peers)[0].to_string();
    assert_eq!(l.act("devices", "ws://c/", "", 0.0, 0.0, true), "");
    assert_eq!(
        parse(&l.plan("[]", "ws://c/")),
        json!({"error": "not reachable"})
    );
    assert_eq!(
        parse(&l.plan(peers, "ws://c/")),
        parse(&route::route_plan_json(
            &one,
            ("Mix", "", false),
            2,
            1,
            true
        ))
    );
    l.act("answered", "ws://c/\n14:32", "it failed", 0.0, 0.0, true);
    assert_eq!(state(&mut l, &v, 4.0)[0][2], "0 of 1 taken 14:32");
    let mut l = route::Lock::new(&kept, "");
    assert_eq!(state(&mut l, &v, 5.0)[0][1], "Take 1");
    l.act("cancel", "", "", 0.0, 0.0, true);
    l.act("hold", "", "", 10.0, 10.0, true);
    assert_eq!(l.act("beat", "", "", 1000.0, 1000.0, true), "");
    assert_eq!(l.act("beat", "", "", 23_000.0, 1100.0, true), "locked");
    assert_eq!(parse(&v.column_words(col)), json!(["Console · Out 1", ""]));
    let short = route::short_names(r#"[["Console",45],["Ab Cd",9]]"#, r#"{"C":5,"o":5,"A":4}"#);
    assert_eq!(parse(&short), json!(["Console", "Ab Cd"]));
}

// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

//! The face over a host other than Anyway Route's core, and its access seam: driven as a controller
//! drives it, through bytes, with Peer.

use std::fs;
use std::net::Ipv4Addr;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use anyway_control_device::model::object_numbers::DEVICE_MANAGER;
use anyway_control_device::model::{
    oca_media_transport_application as mta, MethodId, OcaIODirection, OcaMediaStreamEndpoint,
    OcaMediaStreamEndpointCommand as Command, OcaMediaStreamEndpointState as EpState, OcaMultiMap,
    OcaPortID, OcaStatus,
};
use anyway_control_device::testing::Peer;
use anyway_control_device::{Device, SessionId};

use super::adaptation::{self, SendAt};
use super::*;
use crate::core::{Core, NewPatch, NewSend, Notice, Refused};
use crate::dropouts::Counters;
use crate::history::History;
use crate::patch::{MapEntry, Patch, Subscription};
use crate::resolve::State;
use crate::send_state::{DeviceState, SendRules, SendState};
use crate::store::Store;

struct Dir(PathBuf);
impl Dir {
    fn new(tag: &str) -> Dir {
        let d =
            std::env::temp_dir().join(format!("anyway-route-host-{}-{tag}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        fs::create_dir_all(&d).unwrap();
        Dir(d)
    }
}
impl Drop for Dir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn core(d: &Dir) -> Core {
    Core::open_with(
        Store::at(d.0.join("patch.toml")),
        None,
        NewPatch {
            name: "Host test".into(),
            device: None,
            outputs: (1..=4).map(|n| format!("Out {n}")).collect(),
            input_device: Some("Example Input".into()),
            inputs: (1..=4).map(|n| format!("In {n}")).collect(),
            send_name: String::new(),
        },
        SendRules::default(),
        true,
        0,
        1_000,
    )
}

/// A host that takes a send's address from the adaptation data, as the sound card's service
/// is to: it keeps what it was asked and lets Anyway Route's core do the rest.
struct Taking {
    core: Core,
    asked: Vec<SendAt>,
}

impl Host for Taking {
    fn patch(&self) -> &Patch {
        self.core.patch()
    }
    fn state(&self, id: u32) -> Option<&State> {
        self.core.state(id)
    }
    fn send_state(&self, id: u32) -> Option<&SendState> {
        self.core.send_state(id)
    }
    fn device_states(&self) -> &[DeviceState] {
        self.core.device_states()
    }
    fn history(&self) -> &History {
        self.core.history()
    }
    fn counters(&self, id: u32) -> Option<Counters> {
        self.core.counters(id)
    }
    fn take_notices(&mut self) -> Vec<Notice> {
        self.core.take_notices()
    }
    fn set_name(&mut self, unix_ms: u64, name: String) -> Result<(), Refused> {
        self.core.set_name(unix_ms, name)
    }
    fn add(&mut self, now_ms: u64, unix_ms: u64, sub: Subscription) -> Result<u32, Refused> {
        self.core.add(now_ms, unix_ms, sub)
    }
    fn add_path(&mut self, n: u64, u: u64, id: u32, sdp: Option<String>) -> Result<u32, Refused> {
        self.core.add_path(n, u, id, sdp)
    }
    fn remove(&mut self, n: u64, u: u64, id: u32) -> Result<(), Refused> {
        self.core.remove(n, u, id)
    }
    fn remove_path(&mut self, n: u64, u: u64, endpoint: u32) -> Result<(), Refused> {
        self.core.remove_path(n, u, endpoint)
    }
    fn set_map(&mut self, n: u64, u: u64, id: u32, map: Vec<MapEntry>) -> Result<(), Refused> {
        self.core.set_map(n, u, id, map)
    }
    fn set_enabled(&mut self, n: u64, u: u64, id: u32, on: bool) -> Result<(), Refused> {
        self.core.set_enabled(n, u, id, on)
    }
    fn set_label(&mut self, n: u64, u: u64, id: u32, label: String) -> Result<(), Refused> {
        self.core.set_label(n, u, id, label)
    }
    fn set_source(
        &mut self,
        n: u64,
        u: u64,
        id: u32,
        name: String,
        sdp: Option<String>,
    ) -> Result<(), Refused> {
        self.core.set_source(n, u, id, name, sdp)
    }
    fn takes_send_address(&self) -> bool {
        true
    }
    fn add_send_at(&mut self, n: u64, u: u64, s: NewSend, at: &SendAt) -> Result<u32, Refused> {
        self.asked.push(at.clone());
        self.core.add_send(n, u, s)
    }
    fn remove_send(&mut self, n: u64, u: u64, id: u32) -> Result<(), Refused> {
        self.core.remove_send(n, u, id)
    }
    fn set_send_enabled(&mut self, n: u64, u: u64, id: u32, on: bool) -> Result<(), Refused> {
        self.core.set_send_enabled(n, u, id, on)
    }
    fn rename_send(&mut self, n: u64, u: u64, id: u32, name: String) -> Result<(), Refused> {
        self.core.rename_send(n, u, id, name)
    }
    fn set_send_sources(&mut self, n: u64, u: u64, id: u32, s: Vec<u16>) -> Result<(), Refused> {
        self.core.set_send_sources(n, u, id, s)
    }
    fn repick_send_group(&mut self, n: u64, u: u64, id: u32) -> Result<Ipv4Addr, Refused> {
        self.core.repick_send_group(n, u, id)
    }
}

fn input(n: u16) -> OcaPortID {
    OcaPortID {
        direction: OcaIODirection::Input,
        index: n,
    }
}

/// An output endpoint carrying inputs 1 and 2, with this adaptation data.
fn send_ep(name: &str, data: &str) -> OcaMediaStreamEndpoint {
    OcaMediaStreamEndpoint {
        id_internal: 0,
        id_external: Vec::new(),
        direction: OcaIODirection::Output,
        user_label: name.to_string(),
        network_assignment_i_ds: Vec::new(),
        stream_mode_capability_i_ds: Vec::new(),
        clock_o_no: 0,
        channel_map_dynamic: true,
        channel_map: OcaMultiMap(vec![(1, input(1)), (2, input(2))]),
        alignment_level: 0.0,
        current_stream_mode: transport::no_stream_mode(),
        security_type: anyway_control_device::model::OcaSecurityType::None,
        stream_cast_mode: anyway_control_device::model::OcaMediaStreamCastMode::Multicast,
        adaptation_data: data.as_bytes().to_vec(),
        redundant_set_id: 0,
    }
}

fn add(
    p: &mut Peer,
    dev: &mut Device,
    t: u32,
    ep: &OcaMediaStreamEndpoint,
) -> Result<OcaMediaStreamEndpoint, OcaStatus> {
    p.call(dev, t, mta::ADD_ENDPOINT, &(ep.clone(), EpState::Running))
        .map(|(e,)| e)
}

fn served(host: SharedHost, access: Arc<dyn Access>) -> (Device, u32, u32, Peer) {
    let Face {
        mut device,
        transport,
        extension,
    } = build_with(host, Arc::new(|| (5, 5_000)), access);
    let peer = Peer::connect(&mut device);
    (device, transport.ono(), extension.ono(), peer)
}

#[test]
fn a_host_that_takes_an_address_is_given_what_the_adaptation_data_asks() {
    let d = Dir::new("taking");
    let taking = Arc::new(Mutex::new(Taking {
        core: core(&d),
        asked: Vec::new(),
    }));
    let (mut dev, t, _, mut p) = served(taking.clone(), Arc::new(Open));
    let data = "anyway-route-send 1\nname: Desk\ngroup: 239.69.1.2:5006\nsession: 9\n";
    let got = add(&mut p, &mut dev, t, &send_ep("Desk", data)).unwrap();
    assert_eq!(got.user_label, "Desk");
    // No adaptation data: the host picks everything.
    add(&mut p, &mut dev, t, &send_ep("Booth", "")).unwrap();
    let h = lock(&taking);
    assert_eq!(
        h.asked,
        vec![
            SendAt {
                group: Some(Ipv4Addr::new(239, 69, 1, 2)),
                port: Some(5006),
                session: Some(9),
            },
            SendAt::default(),
        ]
    );
    assert_eq!(h.patch().sends.len(), 2);
}

#[test]
fn a_host_that_takes_an_address_refuses_bad_data_and_stores_nothing() {
    let d = Dir::new("taking-bad");
    let taking = Arc::new(Mutex::new(Taking {
        core: core(&d),
        asked: Vec::new(),
    }));
    let (mut dev, t, _, mut p) = served(taking.clone(), Arc::new(Open));
    for (data, status) in [
        ("not the format", OcaStatus::ParameterError),
        (
            "anyway-route-send 1\nname: D\nport: x\n",
            OcaStatus::ParameterError,
        ),
        (
            "anyway-route-send 1\nname: D\ngroup: 192.0.2.1\n",
            OcaStatus::ParameterOutOfRange,
        ),
        (
            "anyway-route-send 1\nname: D\nport: 0\n",
            OcaStatus::ParameterOutOfRange,
        ),
        (
            "anyway-route-send 1\nname: D\nsession: 0\n",
            OcaStatus::ParameterOutOfRange,
        ),
    ] {
        assert_eq!(
            add(&mut p, &mut dev, t, &send_ep("D", data)),
            Err(status),
            "{data}"
        );
    }
    let h = lock(&taking);
    assert!(h.asked.is_empty());
    assert!(h.patch().sends.is_empty());
}

#[test]
fn what_get_endpoint_answers_for_a_send_can_be_given_back_as_it_is() {
    let d = Dir::new("taking-round-trip");
    let taking = Arc::new(Mutex::new(Taking {
        core: core(&d),
        asked: Vec::new(),
    }));
    let (mut dev, t, _, mut p) = served(taking.clone(), Arc::new(Open));
    let first = add(&mut p, &mut dev, t, &send_ep("Desk", "")).unwrap();
    let back = adaptation::parse_send(&first.adaptation_data).unwrap();
    let mut again = first.clone();
    again.user_label = "Desk 2".into();
    add(&mut p, &mut dev, t, &again).unwrap();
    assert_eq!(lock(&taking).asked[1], back.at);
}

#[test]
fn anyway_routes_engine_does_not_read_a_sends_adaptation_data() {
    let d = Dir::new("engine-ignores");
    let engine = Arc::new(Mutex::new(core(&d)));
    let (mut dev, t, _, mut p) = served(engine.clone(), Arc::new(Open));
    add(&mut p, &mut dev, t, &send_ep("Desk", "not the format")).unwrap();
    add(
        &mut p,
        &mut dev,
        t,
        &send_ep("Booth", "anyway-route-send 1\nname: D\ngroup: 192.0.2.1\n"),
    )
    .unwrap();
    assert_eq!(lock(&engine).patch().sends.len(), 2);
}

/// Refuses every edit; counts the sessions it was asked about.
struct ReadOnly(Mutex<Vec<Option<SessionId>>>);

impl Access for ReadOnly {
    fn edit(&self, session: Option<SessionId>) -> Result<(), OcaStatus> {
        self.0.lock().unwrap().push(session);
        Err(OcaStatus::PermissionDenied)
    }
}

#[test]
fn an_access_that_refuses_refuses_every_edit_and_nothing_changes() {
    let d = Dir::new("read-only");
    let engine = Arc::new(Mutex::new(core(&d)));
    // One send and one subscription, made before the face is served.
    let (send, sub) = {
        let mut c = lock(&engine);
        let send = c
            .add_send(
                0,
                0,
                NewSend {
                    name: "Desk".into(),
                    sources: vec![1, 2],
                    enabled: true,
                },
            )
            .unwrap();
        let id = c.patch().next_id();
        let sub = Subscription {
            id,
            label: "In".into(),
            name: "Stream".into(),
            identity: None,
            enabled: true,
            last_ptp: false,
            redundant_set: 0,
            map: vec![MapEntry {
                output: 1,
                channel: 1,
            }],
            paths: vec![crate::patch::PathEntry {
                endpoint: id,
                sdp: None,
            }],
        };
        (send, c.add(0, 0, sub).unwrap())
    };
    let before = lock(&engine).patch().clone();
    let access = Arc::new(ReadOnly(Mutex::new(Vec::new())));
    let (mut dev, t, x, mut p) = served(engine.clone(), access.clone());
    let denied: Result<(), OcaStatus> = Err(OcaStatus::PermissionDenied);
    let refused = Err(OcaStatus::PermissionDenied);

    let new_sub = {
        let mut e = send_ep("x", "anyway-route-stream 1\nname: Other\n");
        e.direction = OcaIODirection::Input;
        e.channel_map = OcaMultiMap(vec![(
            1,
            OcaPortID {
                direction: OcaIODirection::Output,
                index: 2,
            },
        )]);
        e
    };
    assert_eq!(add(&mut p, &mut dev, t, &new_sub), refused);
    assert_eq!(add(&mut p, &mut dev, t, &send_ep("Booth", "")), refused);
    for id in [send, sub] {
        let r: Result<(), _> = p.call(&mut dev, t, mta::DELETE_ENDPOINT, &(id,));
        assert_eq!(r, denied);
        let r: Result<(), _> = p.call(
            &mut dev,
            t,
            mta::APPLY_ENDPOINT_COMMAND,
            &(id, Command::StopAndDisconnect),
        );
        assert_eq!(r, denied);
        let r: Result<(), _> = p.call(
            &mut dev,
            t,
            mta::SET_ENDPOINT_USER_LABEL,
            &(id, "New".to_string()),
        );
        assert_eq!(r, denied);
    }
    let r: Result<(), _> = p.call(
        &mut dev,
        t,
        mta::SET_ENDPOINT_CHANNEL_MAP,
        &(send, OcaMultiMap(vec![(1u16, input(3))])),
    );
    assert_eq!(r, denied);
    let r: Result<(), _> = p.call(
        &mut dev,
        t,
        mta::SET_ENDPOINT_ADAPTATION_DATA,
        &(sub, b"anyway-route-stream 1\nname: Other\n".to_vec()),
    );
    assert_eq!(r, denied);
    let r: Result<(String,), _> = p.call(&mut dev, x, extension::REPICK_SEND_GROUP, &(send,));
    assert_eq!(r, Err(OcaStatus::PermissionDenied));
    let set_name = MethodId { level: 3, index: 5 };
    let r: Result<(), _> = p.call(&mut dev, DEVICE_MANAGER, set_name, &("New".to_string(),));
    assert_eq!(r, denied);

    // Reads are not asked, and answer.
    let asked = access.0.lock().unwrap().len();
    let (all,): (Vec<OcaMediaStreamEndpoint>,) =
        p.call(&mut dev, t, mta::GET_ENDPOINTS, &()).unwrap();
    assert_eq!(all.len(), 2);
    assert_eq!(access.0.lock().unwrap().len(), asked);
    // Every refusal was asked with the controller's session.
    assert!(access.0.lock().unwrap().iter().all(|s| s.is_some()));
    assert_eq!(lock(&engine).patch(), &before);
}

/// A core with one send (endpoint 1), served with a refusing access.
fn refusing(d: &Dir) -> (Arc<Mutex<Core>>, Arc<ReadOnly>, Device, u32, u32, Peer) {
    let engine = Arc::new(Mutex::new(core(d)));
    lock(&engine)
        .add_send(
            0,
            0,
            NewSend {
                name: "Desk".into(),
                sources: vec![1, 2],
                enabled: true,
            },
        )
        .unwrap();
    let access = Arc::new(ReadOnly(Mutex::new(Vec::new())));
    let (dev, t, x, p) = served(engine.clone(), access.clone());
    (engine, access, dev, t, x, p)
}

#[test]
fn a_refused_session_cannot_reset_counters() {
    let d = Dir::new("refused-reset");
    let (_, access, mut dev, t, _, mut p) = refusing(&d);
    let r: Result<(), _> = p.call(&mut dev, t, mta::RESET_ENDPOINT_COUNTER_SET, &(1u32, 0u16));
    assert_eq!(r, Err(OcaStatus::PermissionDenied));
    assert_eq!(access.0.lock().unwrap().len(), 1);
}

#[test]
fn a_refused_session_is_refused_every_device_manager_setter() {
    let d = Dir::new("refused-manager");
    let (_, _, mut dev, _, _, mut p) = refusing(&d);
    let text = |index| (MethodId { level: 3, index }, true);
    for (method, is_text) in [text(5), text(8), text(10), text(18)] {
        assert!(is_text);
        let r: Result<(), _> = p.call(&mut dev, DEVICE_MANAGER, method, &("x".to_string(),));
        assert_eq!(r, Err(OcaStatus::PermissionDenied), "{method:?}");
    }
    for index in [12, 25] {
        let method = MethodId { level: 3, index };
        let r: Result<(), _> = p.call(&mut dev, DEVICE_MANAGER, method, &(true,));
        assert_eq!(r, Err(OcaStatus::PermissionDenied), "{method:?}");
    }
}

#[test]
fn under_a_refusing_access_no_session_can_lock_an_object() {
    use anyway_control_device::model::oca_root;
    let d = Dir::new("refused-lock");
    let (_, _, mut dev, t, x, mut p) = refusing(&d);
    // The managers and the root block too: anyway-control-device made them lockable in 0.1.0-alpha.6.
    for ono in [t, x, 1, 4, 100] {
        for method in [
            oca_root::SET_LOCK_NO_READ_WRITE,
            oca_root::SET_LOCK_NO_WRITE,
        ] {
            let r: Result<(), _> = p.call(&mut dev, ono, method, &());
            assert_eq!(r, Err(OcaStatus::NotImplemented), "{ono} {method:?}");
        }
        let (lockable,): (bool,) = p.call(&mut dev, ono, oca_root::GET_LOCKABLE, &()).unwrap();
        assert!(!lockable);
    }
}

#[test]
fn with_open_access_objects_lock_as_before() {
    use anyway_control_device::model::oca_root;
    let d = Dir::new("open-lock");
    let engine = Arc::new(Mutex::new(core(&d)));
    let (mut dev, t, _, mut p) = served(engine, Arc::new(Open));
    let r: Result<(), _> = p.call(&mut dev, t, oca_root::SET_LOCK_NO_WRITE, &());
    assert_eq!(r, Ok(()));
}

#[test]
fn with_open_access_the_managers_and_the_root_block_still_refuse_locks() {
    // As in anyway-control-device 0.1.0-alpha.5: a controller cannot lock the whole device out of a
    // running engine. The engine's own objects lock as before.
    use anyway_control_device::model::oca_root;
    let d = Dir::new("open-manager-lock");
    let engine = Arc::new(Mutex::new(core(&d)));
    let (mut dev, t, x, mut p) = served(engine, Arc::new(Open));
    for ono in [1, 4, 100] {
        for method in [
            oca_root::SET_LOCK_NO_READ_WRITE,
            oca_root::SET_LOCK_NO_WRITE,
        ] {
            let r: Result<(), _> = p.call(&mut dev, ono, method, &());
            assert_eq!(r, Err(OcaStatus::NotImplemented), "{ono} {method:?}");
        }
        let (lockable,): (bool,) = p.call(&mut dev, ono, oca_root::GET_LOCKABLE, &()).unwrap();
        assert!(!lockable, "{ono}");
    }
    let r: Result<(), _> = p.call(&mut dev, t, oca_root::SET_LOCK_NO_WRITE, &());
    assert_eq!(r, Ok(()));
    let (lockable,): (bool,) = p.call(&mut dev, x, oca_root::GET_LOCKABLE, &()).unwrap();
    assert!(lockable);
}

#[test]
fn a_refused_session_is_refused_before_its_input_is_checked() {
    let d = Dir::new("refused-first");
    let (_, _, mut dev, t, _, mut p) = refusing(&d);
    // Endpoint 1 is a send: adaptation data on it would be a ParameterError.
    let r: Result<(), _> = p.call(
        &mut dev,
        t,
        mta::SET_ENDPOINT_ADAPTATION_DATA,
        &(1u32, b"x".to_vec()),
    );
    assert_eq!(r, Err(OcaStatus::PermissionDenied));
    // A bad input endpoint, and an output endpoint with an empty label.
    let mut bad = send_ep("", "");
    assert_eq!(
        add(&mut p, &mut dev, t, &bad),
        Err(OcaStatus::PermissionDenied)
    );
    bad.direction = OcaIODirection::Input;
    assert_eq!(
        add(&mut p, &mut dev, t, &bad),
        Err(OcaStatus::PermissionDenied)
    );
}

/// The block after `from`'s first `{`, braces counted, without its braces.
fn block_after(text: &str, from: usize) -> &str {
    let open = from + text[from..].find('{').expect("a block");
    let mut depth = 0;
    for (i, c) in text[open..].char_indices() {
        match c {
            '{' => depth += 1,
            '}' => {
                depth -= 1;
                if depth == 0 {
                    return &text[open + 1..open + i];
                }
            }
            _ => {}
        }
    }
    panic!("an unclosed block")
}

/// Each method of an impl block, by name, with its body.
fn methods(source: &str, header: &str) -> Vec<(String, String)> {
    let start = source.find(header).unwrap_or_else(|| panic!("no {header}"));
    let block = block_after(source, start);
    let mut found = Vec::new();
    let mut at = 0;
    while let Some(i) = block[at..].find("fn ") {
        let i = at + i;
        let name: String = block[i + 3..]
            .chars()
            .take_while(|c| c.is_alphanumeric() || *c == '_')
            .collect();
        let body = block_after(block, i);
        at = i + 3 + body.len();
        found.push((name, body.to_string()));
    }
    found
}

/// A guard for methods added later: every method of the face that is not a read asks
/// `access` before anything else it does. Reads are the methods named get_*; the transport's
/// OcaNetworkApplication part has only reads.
#[test]
fn every_method_that_is_not_a_read_asks_access_first() {
    let transport = include_str!("transport.rs");
    let manager = include_str!("mod.rs");
    let extension = include_str!("extension.rs");
    let ask_t = "self.access.edit(cx.session())?;";
    let ask_m = "self.access.edit(from)?;";
    let mut checked = 0;
    for (source, header, ask) in [
        (
            transport,
            "impl OcaMediaTransportApplication for Transport",
            ask_t,
        ),
        (transport, "impl OcaNetworkApplication for Transport", ask_t),
        (manager, "impl DeviceManagerHook for NameHook", ask_m),
        (extension, "    fn repick(", ask_t),
    ] {
        let found = if header.starts_with("impl") {
            methods(source, header)
        } else {
            let at = source.find(header).unwrap();
            vec![("repick".into(), block_after(source, at).to_string())]
        };
        for (name, body) in found {
            if name.starts_with("get_") {
                continue;
            }
            assert!(
                body.trim_start().starts_with(ask),
                "{name} does not ask access first"
            );
            checked += 1;
        }
    }
    // 7 transport edits, 6 device manager setters, the re-pick.
    assert_eq!(checked, 14);
    // The extension's own methods: reads, the re-pick (above), and SetLabel refused.
    let dispatch = block_after(extension, extension.find("fn dispatch(").unwrap());
    let match_block = block_after(dispatch, dispatch.find("match method").unwrap());
    for line in match_block.lines().map(str::trim) {
        if let Some(arm) = line
            .strip_suffix(" => {")
            .or_else(|| line.split(" => ").next())
        {
            let constant = arm.chars().any(|c| c.is_ascii_uppercase())
                && arm.chars().all(|c| c.is_ascii_uppercase() || c == '_');
            if constant {
                assert!(
                    arm.starts_with("GET_") || arm == "REPICK_SEND_GROUP" || arm == "SET_LABEL",
                    "the extension's method {arm} is neither a read nor guarded"
                );
            }
        }
    }
    assert!(match_block.contains("SET_LABEL => Err(OcaStatus::NotImplemented)"));
}

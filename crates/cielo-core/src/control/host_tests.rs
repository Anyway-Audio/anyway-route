// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! The face over a host other than Cielo's core, and its access seam: driven as a controller
//! drives it, through bytes, with Peer.

use std::fs;
use std::net::Ipv4Addr;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use aes70_device::model::object_numbers::DEVICE_MANAGER;
use aes70_device::model::{
    oca_media_transport_application as mta, MethodId, OcaIODirection, OcaMediaStreamEndpoint,
    OcaMediaStreamEndpointCommand as Command, OcaMediaStreamEndpointState as EpState, OcaMultiMap,
    OcaPortID, OcaStatus,
};
use aes70_device::testing::Peer;
use aes70_device::{Device, SessionId};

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
        let d = std::env::temp_dir().join(format!("cielo-host-{}-{tag}", std::process::id()));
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
/// is to: it keeps what it was asked and lets Cielo's core do the rest.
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
        security_type: aes70_device::model::OcaSecurityType::None,
        stream_cast_mode: aes70_device::model::OcaMediaStreamCastMode::Multicast,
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
    let data = "cielo-send 1\nname: Desk\ngroup: 239.69.1.2:5006\nsession: 9\n";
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
            "cielo-send 1\nname: D\nport: x\n",
            OcaStatus::ParameterError,
        ),
        (
            "cielo-send 1\nname: D\ngroup: 192.0.2.1\n",
            OcaStatus::ParameterOutOfRange,
        ),
        (
            "cielo-send 1\nname: D\nport: 0\n",
            OcaStatus::ParameterOutOfRange,
        ),
        (
            "cielo-send 1\nname: D\nsession: 0\n",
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
fn cielos_engine_does_not_read_a_sends_adaptation_data() {
    let d = Dir::new("engine-ignores");
    let engine = Arc::new(Mutex::new(core(&d)));
    let (mut dev, t, _, mut p) = served(engine.clone(), Arc::new(Open));
    add(&mut p, &mut dev, t, &send_ep("Desk", "not the format")).unwrap();
    add(
        &mut p,
        &mut dev,
        t,
        &send_ep("Booth", "cielo-send 1\nname: D\ngroup: 192.0.2.1\n"),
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
        let mut e = send_ep("x", "cielo-stream 1\nname: Other\n");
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
        &(sub, b"cielo-stream 1\nname: Other\n".to_vec()),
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

// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

//! The AES70 face on Anyway Route's engine, driven as a controller drives it: through bytes, with
//! Peer, against a core on a patch file in a temporary folder. The face's own rules are tested in
//! anyway-control-face against its VirtualHost; these test what the engine does behind them.

use std::fs;
use std::net::Ipv4Addr;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use anyway_control_device::model::{
    oca_media_transport_application as mta, oca_network_application as na, oca_root,
    oca_subscription_manager as sm, EventId, MethodId, OcaClassID, OcaClassIdentification,
    OcaCounter, OcaCounterSet, OcaDeviceGenericState, OcaDeviceOperationalState, OcaEvent,
    OcaEventID, OcaIODirection, OcaMap, OcaMediaFrameFormat, OcaMediaStreamCastMode,
    OcaMediaStreamEndpoint, OcaMediaStreamEndpointCommand as Command,
    OcaMediaStreamEndpointState as EpState, OcaMediaStreamEndpointStatus, OcaMediaStreamMode,
    OcaMultiMap, OcaNotificationDeliveryMode, OcaPort, OcaPortID, OcaStatus, PropertyId,
};
use anyway_control_device::ocp1::{decode_pdu, from_bytes, to_bytes, Pdu, PropertyChangedRaw};
use anyway_control_device::testing::Peer;
use anyway_control_device::{Device, Grant, Principal, Role, Via};
use anyway_control_face::adaptation::{self, Adaptation};
use anyway_control_face::numbers::{self, class_index, device as dv, engine as en, roles};
use anyway_control_face::transport::no_stream_mode;
use anyway_control_face::wire::*;
use anyway_stream_proto::pcm::Encoding;
use anyway_stream_proto::ptp::ClockIdentity;
use anyway_stream_proto::sdp::{RefClock, StreamInfo};

use super::*;
use crate::core::{lock, Core, NewPatch, Shared};
use crate::health::AlertKind;
use crate::network::{FoundEngine, SeenStream};
use crate::patch::{
    Card, CardKind, Follow, MapEntry, Patch, PatchError, PathEntry, Subscription, SEND_PORT,
};
use crate::resolve::{Report, SecondPath, Sighting};
use crate::send_state::{Announced, LinkKind, PtpState, SendReport, SendRules};
use crate::store::{Loaded, Store};

mod checks;
mod dante;
mod join;
mod not_yet;
mod place;
mod routes;
mod sets;
mod sound;
mod versions;

struct Dir(PathBuf);
impl Dir {
    fn new(tag: &str) -> Dir {
        let d =
            std::env::temp_dir().join(format!("anyway-route-control-{}-{tag}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        let _ = fs::remove_file(&d);
        fs::create_dir_all(&d).unwrap();
        Dir(d)
    }
    fn file(&self) -> PathBuf {
        self.0.join("patch.toml")
    }
    /// The folder goes, and a file takes its place, so the patch file cannot be written.
    fn break_it(&self) {
        fs::remove_dir_all(&self.0).unwrap();
        fs::write(&self.0, b"in the way").unwrap();
    }
}
impl Drop for Dir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
        let _ = fs::remove_file(&self.0);
    }
}

fn open(d: &Dir) -> Shared {
    Arc::new(Mutex::new(Core::open(
        Store::at(d.file()),
        None,
        "Anyway Route test",
        None,
        (1..=4).map(|n| format!("Out {n}")).collect(),
        true,
        0,
        1_000,
    )))
}

fn saved(d: &Dir) -> Patch {
    match Store::at(d.file()).load() {
        Loaded::Patch(p) => p,
        _ => panic!("no patch in the file"),
    }
}

/// The face's objects and the cell it reaches the core through, for announce.
type Handles = (face::Face, CoreCell);

/// A device for the core, its clock fixed, with a controller connected (an admin, as
/// `Peer::connect` grants): the device, the transport's and AnywayDevice's object numbers, the
/// controller and the handles.
fn rig(core: &Shared) -> (Device, u32, u32, Peer, Handles) {
    let Face {
        mut device,
        objects,
        cell,
        ..
    } = build(core.clone(), Arc::new(|| (5, 5_000)));
    let peer = Peer::connect(&mut device);
    (
        device,
        objects.transport.ono(),
        objects.device.ono(),
        peer,
        (objects, cell),
    )
}

/// AnywayEngine's object number.
fn engine_ono(h: &Handles) -> u32 {
    h.0.engine.expect("an engine has AnywayEngine").ono()
}

fn tell(dev: &mut Device, h: &Handles) {
    announce(dev, &h.0, &h.1);
}

fn stream(name: &str) -> StreamInfo {
    StreamInfo {
        name: name.to_string(),
        origin: Ipv4Addr::new(192, 0, 2, 10),
        session_id: 1,
        session_version: 1,
        destination: "239.69.1.1".parse().unwrap(),
        port: 5004,
        ttl: 32,
        payload_type: 97,
        encoding: Encoding::L24,
        sample_rate: 48_000,
        channels: 2,
        frames_per_packet: 48,
        ref_clock: RefClock::Ptp {
            grandmaster: ClockIdentity([0x02, 0, 0, 0xff, 0xfe, 0, 0, 0x01]),
            domain: 0,
        },
        media_clock_offset: Some(0),
        source: None,
    }
}

fn out(n: u16) -> OcaPortID {
    OcaPortID {
        direction: OcaIODirection::Output,
        index: n,
    }
}

/// An input endpoint for a stream, its map given as (stream channel, output) pairs.
fn endpoint(name: &str, map: &[(u16, u16)], set: u16) -> OcaMediaStreamEndpoint {
    OcaMediaStreamEndpoint {
        id_internal: 0,
        id_external: Vec::new(),
        direction: OcaIODirection::Input,
        user_label: format!("{name} label"),
        network_assignment_i_ds: Vec::new(),
        stream_mode_capability_i_ds: Vec::new(),
        clock_o_no: 0,
        channel_map_dynamic: true,
        channel_map: OcaMultiMap(map.iter().map(|&(c, o)| (c, out(o))).collect()),
        alignment_level: 0.0,
        current_stream_mode: no_stream_mode(),
        security_type: anyway_control_device::model::OcaSecurityType::None,
        stream_cast_mode: OcaMediaStreamCastMode::Unknown,
        adaptation_data: adaptation::write(&Adaptation {
            name: name.to_string(),
            identity: None,
            sdp: None,
        }),
        redundant_set_id: set,
    }
}

fn add(
    p: &mut Peer,
    dev: &mut Device,
    t: u32,
    ep: &OcaMediaStreamEndpoint,
    state: EpState,
) -> Result<OcaMediaStreamEndpoint, OcaStatus> {
    p.call(dev, t, mta::ADD_ENDPOINT, &(ep.clone(), state))
        .map(|(e,)| e)
}

fn get_endpoints(p: &mut Peer, dev: &mut Device, t: u32) -> Vec<OcaMediaStreamEndpoint> {
    let (all,): (Vec<OcaMediaStreamEndpoint>,) = p.call(dev, t, mta::GET_ENDPOINTS, &()).unwrap();
    all
}

fn status(p: &mut Peer, dev: &mut Device, t: u32, id: u32) -> EpState {
    let (s,): (OcaMediaStreamEndpointStatus,) =
        p.call(dev, t, mta::GET_ENDPOINT_STATUS, &(id,)).unwrap();
    s.state
}

fn command(p: &mut Peer, dev: &mut Device, t: u32, id: u32, c: Command) -> Result<(), OcaStatus> {
    p.call(dev, t, mta::APPLY_ENDPOINT_COMMAND, &(id, c))
}

/// The map in the file, sorted, as (output, channel).
fn map_of(patch: &Patch, id: u32) -> Vec<(u16, u16)> {
    let mut m: Vec<(u16, u16)> = patch
        .get(id)
        .unwrap()
        .map
        .iter()
        .map(|e| (e.output, e.channel))
        .collect();
    m.sort();
    m
}

fn sub(id: u32, name: &str, map: &[(u16, u16)], sdp: Option<String>) -> Subscription {
    Subscription {
        id,
        label: format!("label {id}"),
        name: name.to_string(),
        identity: None,
        follow: None,
        enabled: true,
        last_ptp: false,
        redundant_set: 0,
        delay_us: None,
        map: map
            .iter()
            .map(|&(output, channel)| MapEntry { output, channel })
            .collect(),
        paths: vec![PathEntry { endpoint: id, sdp }],
    }
}

fn subscribe(p: &mut Peer, dev: &mut Device, emitter: u32, event: EventId) {
    let () = p
        .call(
            dev,
            anyway_control_device::model::object_numbers::SUBSCRIPTION_MANAGER,
            sm::ADD_SUBSCRIPTION2,
            &(
                OcaEvent {
                    emitter_o_no: emitter,
                    event_id: OcaEventID {
                        def_level: event.level,
                        event_index: event.index,
                    },
                },
                OcaNotificationDeliveryMode::Normal,
                Vec::<u8>::new(),
            ),
        )
        .unwrap();
}

const CHANGED: EventId = EventId { level: 1, index: 1 };

/// The (emitter, event, data) of every notification sent to a controller since it last looked.
fn notified(p: &mut Peer, dev: &mut Device) -> Vec<(u32, EventId, Vec<u8>)> {
    p.poll(dev);
    let mut all = Vec::new();
    for pdu in p.take_notifications() {
        if let Pdu::Notifications2(ns) = decode_pdu(&pdu).unwrap().pdu {
            for n in ns {
                all.push((n.emitter, n.event, n.data.to_vec()));
            }
        }
    }
    all
}

/// The properties whose change one emitter notified, in order.
fn changed(all: &[(u32, EventId, Vec<u8>)], emitter: u32) -> Vec<PropertyId> {
    all.iter()
        .filter(|(e, ev, _)| *e == emitter && *ev == CHANGED)
        .map(|(_, _, data)| PropertyChangedRaw::parse(data).unwrap().property)
        .collect()
}

/// The new value of a property one emitter raised.
fn raised<T: anyway_control_device::ocp1::Decode>(
    all: &[(u32, EventId, Vec<u8>)],
    emitter: u32,
    property: PropertyId,
) -> T {
    all.iter()
        .filter(|(e, ev, _)| *e == emitter && *ev == CHANGED)
        .map(|(_, _, data)| PropertyChangedRaw::parse(data).unwrap())
        .find(|r| r.property == property)
        .map(|r| from_bytes(r.value).unwrap())
        .expect("the property raised")
}

/// The data of each event `event` one emitter sent.
fn events_of<T: anyway_control_device::ocp1::Decode>(
    all: &[(u32, EventId, Vec<u8>)],
    emitter: u32,
    event: EventId,
) -> Vec<T> {
    all.iter()
        .filter(|(e, ev, _)| *e == emitter && *ev == event)
        .map(|(_, _, data)| from_bytes(data).unwrap())
        .collect()
}

/// A wire time as Unix milliseconds.
fn ms(t: &WireTime) -> u64 {
    t.seconds * 1000 + u64::from(t.nanoseconds) / 1_000_000
}

#[test]
fn the_ports_are_the_patch_outputs() {
    let d = Dir::new("ports");
    let core = open(&d);
    let (mut dev, t, _, mut p, _) = rig(&core);
    let (ports,): (Vec<OcaPort>,) = p.call(&mut dev, t, mta::GET_PORTS, &()).unwrap();
    let want: Vec<OcaPort> = (1..=4)
        .map(|n| OcaPort {
            owner: t,
            id: out(n),
            role: format!("Out {n}"),
        })
        .collect();
    assert_eq!(ports, want);
    let (name,): (String,) = p.call(&mut dev, t, mta::GET_PORT_NAME, &(out(3),)).unwrap();
    assert_eq!(name, "Out 3");
    for missing in [
        out(0),
        out(5),
        OcaPortID {
            direction: OcaIODirection::Input,
            index: 1,
        },
    ] {
        let got: Result<(String,), _> = p.call(&mut dev, t, mta::GET_PORT_NAME, &(missing,));
        assert_eq!(got, Err(OcaStatus::ParameterOutOfRange));
    }
    let (per_channel,): (u16,) = p
        .call(&mut dev, t, mta::GET_MAX_PORTS_PER_CHANNEL, &())
        .unwrap();
    assert_eq!(per_channel, 1);
    let (channels,): (u16,) = p
        .call(&mut dev, t, mta::GET_MAX_CHANNELS_PER_ENDPOINT, &())
        .unwrap();
    // One number for both directions: a subscription's 64 (a send takes 8).
    assert_eq!(channels, 64);
}

#[test]
fn the_transport_is_streams_in_the_root_block_and_the_rest_is_not_implemented() {
    let d = Dir::new("label");
    let core = open(&d);
    let (mut dev, t, _, mut p, _) = rig(&core);
    assert_eq!(t, numbers::objects::STREAMS);
    let (label,): (String,) = p.call(&mut dev, t, na::GET_LABEL, &()).unwrap();
    assert_eq!(label, "Streams");
    let (owner,): (u32,) = p.call(&mut dev, t, na::GET_OWNER, &()).unwrap();
    assert_eq!(owner, 100);
    let path: (Vec<String>, Vec<u32>) = p.call(&mut dev, t, na::GET_PATH, &()).unwrap();
    assert_eq!(path, (vec!["Streams".to_string()], vec![t]));
    let (role,): (String,) = p
        .call(&mut dev, t, MethodId { level: 1, index: 5 }, &())
        .unwrap();
    assert_eq!(role, roles::STREAMS);
    let got: Result<(OcaPortID,), _> = p.call(
        &mut dev,
        t,
        mta::ADD_PORT,
        &("x".to_string(), OcaIODirection::Output),
    );
    // A hardware device's ports are fixed (the device does not say they are settable).
    assert_eq!(got, Err(OcaStatus::InvalidRequest));
}

/// SetLabel on the face's three objects (AES70-1-2024 8.3.2) is kept in the labels file beside
/// the patch file, so a restarted engine answers it; the patch file is not touched.
#[test]
fn a_label_set_on_the_face_objects_survives_a_restart() {
    let d = Dir::new("object-labels");
    let before = {
        let core = open(&d);
        let (mut dev, t, x, mut p, h) = rig(&core);
        let e = engine_ono(&h);
        let before = fs::read(d.file()).unwrap();
        for (ono, label) in [(t, "Stage streams"), (x, "Stage rack"), (e, "")] {
            let got: Result<(), _> = p.call(&mut dev, ono, na::SET_LABEL, &(label.to_string(),));
            assert_eq!(got, Ok(()), "{ono}");
        }
        // Text the patch could not hold is refused, and changes nothing.
        let bad: Result<(), _> = p.call(&mut dev, x, na::SET_LABEL, &("a\u{7}b".to_string(),));
        assert!(bad.is_err());
        before
    };
    assert_eq!(
        fs::read(d.file()).unwrap(),
        before,
        "the patch file is not written"
    );
    assert!(d.0.join(crate::labels::LABELS_FILE).exists());
    let core = open(&d);
    let (mut dev, t, x, mut p, h) = rig(&core);
    let e = engine_ono(&h);
    for (ono, label) in [(t, "Stage streams"), (x, "Stage rack"), (e, "")] {
        let (got,): (String,) = p.call(&mut dev, ono, na::GET_LABEL, &()).unwrap();
        assert_eq!(got, label, "{ono}");
    }
}

/// A pinned engine refuses SetLabel as it refuses every edit, and writes nothing.
#[test]
fn a_pinned_engine_refuses_a_label() {
    let d = Dir::new("object-labels-pinned");
    drop(open(&d));
    let core = Arc::new(Mutex::new(Core::open(
        Store::at(d.file()).with_mode(crate::store::Mode::Pinned),
        None,
        "Anyway Route test",
        None,
        (1..=4).map(|n| format!("Out {n}")).collect(),
        true,
        0,
        1_000,
    )));
    let (mut dev, _, x, mut p, _) = rig(&core);
    let got: Result<(), _> = p.call(&mut dev, x, na::SET_LABEL, &("Rack".to_string(),));
    assert_eq!(got, Err(OcaStatus::Locked));
    assert!(!d.0.join(crate::labels::LABELS_FILE).exists());
}

#[test]
fn an_added_endpoint_is_in_the_file_and_in_get_endpoints() {
    let d = Dir::new("added");
    let core = open(&d);
    let (mut dev, t, _, mut p, _) = rig(&core);
    let sdp = stream("Stream A").to_sdp();
    let mut ep = endpoint("Stream A", &[(1, 2), (1, 3), (2, 1)], 0);
    ep.adaptation_data = adaptation::write(&Adaptation {
        name: "Stream A".into(),
        identity: Some("unit-7".into()),
        sdp: Some(sdp.clone()),
    });
    let got = add(&mut p, &mut dev, t, &ep, EpState::Running).unwrap();
    assert_eq!(got.id_internal, 1);
    assert_eq!(got.id_external, b"unit-7".to_vec());
    assert_eq!(got.direction, OcaIODirection::Input);
    assert_eq!(got.user_label, "Stream A label");
    assert!(got.channel_map_dynamic);
    assert_eq!(
        got.channel_map,
        OcaMultiMap(vec![(1, out(2)), (1, out(3)), (2, out(1))])
    );
    assert_eq!(got.adaptation_data, ep.adaptation_data);
    assert_eq!(got.redundant_set_id, 0);
    assert_eq!(got.current_stream_mode.sampling_rate, 48_000.0);
    assert_eq!(got.current_stream_mode.channel_count, 2);

    let file = saved(&d);
    assert_eq!(file.subscriptions.len(), 1);
    let s = &file.subscriptions[0];
    assert_eq!(
        (s.id, s.name.as_str(), s.label.as_str()),
        (1, "Stream A", "Stream A label")
    );
    assert_eq!(s.identity.as_deref(), Some("unit-7"));
    assert!(s.enabled);
    assert_eq!(s.paths[0].sdp.as_deref(), Some(sdp.as_str()));
    assert_eq!(map_of(&file, 1), [(1, 2), (2, 1), (3, 1)]);

    assert_eq!(get_endpoints(&mut p, &mut dev, t), vec![got.clone()]);
    let (one,): (OcaMediaStreamEndpoint,) =
        p.call(&mut dev, t, mta::GET_ENDPOINT, &(1u32,)).unwrap();
    assert_eq!(one, got);
    let none: Result<(OcaMediaStreamEndpoint,), _> =
        p.call(&mut dev, t, mta::GET_ENDPOINT, &(9u32,));
    assert_eq!(none, Err(OcaStatus::ParameterOutOfRange));

    // Without a description the stream mode is the empty one; the external ID can carry the identity.
    let mut b = endpoint("Stream B", &[], 0);
    b.id_external = b"unit-8".to_vec();
    let got = add(&mut p, &mut dev, t, &b, EpState::Ready).unwrap();
    assert_eq!(got.id_internal, 2);
    assert_eq!(got.current_stream_mode, no_stream_mode());
    assert_eq!(got.id_external, b"unit-8".to_vec());
    assert_eq!(
        saved(&d).subscriptions[1].identity.as_deref(),
        Some("unit-8")
    );
}

#[test]
fn an_endpoint_on_an_unknown_port_is_refused_and_not_stored() {
    let d = Dir::new("unknown-port");
    let core = open(&d);
    let (mut dev, t, _, mut p, _) = rig(&core);
    let mut input_port = endpoint("Stream A", &[], 0);
    input_port.channel_map = OcaMultiMap(vec![(
        1,
        OcaPortID {
            direction: OcaIODirection::Input,
            index: 1,
        },
    )]);
    for ep in [
        endpoint("Stream A", &[(1, 5)], 0),
        endpoint("Stream A", &[(1, 1), (2, 0)], 0),
        input_port,
        // Channel 0, a channel past 64, and one output fed twice.
        endpoint("Stream A", &[(0, 1)], 0),
        endpoint("Stream A", &[(65, 1)], 0),
        endpoint("Stream A", &[(1, 1), (2, 1)], 0),
    ] {
        assert_eq!(
            add(&mut p, &mut dev, t, &ep, EpState::Running),
            Err(OcaStatus::ParameterOutOfRange),
            "{:?}",
            ep.channel_map
        );
    }
    assert!(saved(&d).subscriptions.is_empty());
    assert!(get_endpoints(&mut p, &mut dev, t).is_empty());
}

/// The resolver's rule 21: a stream added is followed by its name when that is announced, or when
/// the name is all that was given, as on the page before its device is on; one typed in with an
/// SDP, by that until it is announced as the SDP says.
#[test]
fn an_endpoint_is_followed_by_its_name_unless_an_sdp_that_nothing_announces_is_all_there_is() {
    let d = Dir::new("follow");
    let core = open(&d);
    let (mut dev, t, _, mut p, _) = rig(&core);
    let sighted = |name: &str| Sighting {
        keywords: None,
        stream: stream(name),
        key: format!("sap {name}"),
        heard_from: None,
        second: None,
        addresses: Vec::new(),
    };
    lock(&core).found(1, 1, sighted("Stream A"));
    let given = [
        ("Stream A", true),
        ("Truck feed", true),
        ("Not on yet", false),
    ];
    for (i, (name, sdp)) in given.into_iter().enumerate() {
        let mut ep = endpoint(name, &[(1, 1 + i as u16)], 0);
        ep.adaptation_data = adaptation::write(&Adaptation {
            name: name.into(),
            identity: None,
            sdp: sdp.then(|| stream(name).to_sdp()),
        });
        add(&mut p, &mut dev, t, &ep, EpState::Running).unwrap();
    }
    let follow = |id| lock(&core).patch().get(id).unwrap().follow;
    assert_eq!(follow(1), Some(Follow::Name));
    assert_eq!(follow(2), Some(Follow::Sdp));
    assert_eq!(follow(3), Some(Follow::Name));
    let mut other = sighted("Truck feed");
    other.stream.origin = Ipv4Addr::new(192, 0, 2, 99);
    other.stream.destination = Ipv4Addr::new(239, 69, 9, 9);
    other.key.push_str(" other");
    lock(&core).found(2, 2, other);
    assert_eq!(follow(2), Some(Follow::Sdp), "another device's");
    let said = |c: &Core| {
        c.history()
            .newest(9)
            .iter()
            .any(|e| e.line.contains("another Truck feed is announced"))
    };
    assert!(said(&lock(&core)));
    // The device itself, started again since: a new session.
    let mut again = sighted("Truck feed");
    again.stream.session_id += 1;
    lock(&core).found(2, 2, again);
    assert_eq!(follow(2), Some(Follow::Name));
    // Routed again, or to another, while nothing announces it.
    for key in ["sap Stream A", "sap Truck feed", "sap Truck feed other"] {
        lock(&core).lost(3, 3, key);
    }
    let route = |name: &str, sdp: bool| {
        let sdp = sdp.then(|| stream(name).to_sdp());
        lock(&core).set_source(4, 4, 1, name.into(), sdp).unwrap();
        follow(1)
    };
    assert_eq!(route("Stream A", true), Some(Follow::Name));
    assert_eq!(route("Stream B", false), Some(Follow::Name));
    assert_eq!(route("Stream C", true), Some(Follow::Sdp));
    // Its own name again, which nothing announces: as it was.
    assert_eq!(route("Stream C", false), Some(Follow::Sdp));
}

#[test]
fn an_output_endpoint_on_output_ports_is_refused() {
    let d = Dir::new("output");
    let core = open(&d);
    let (mut dev, t, _, mut p, _) = rig(&core);
    let mut ep = endpoint("Stream A", &[(1, 1)], 0);
    ep.direction = OcaIODirection::Output;
    assert_eq!(
        add(&mut p, &mut dev, t, &ep, EpState::Running),
        Err(OcaStatus::ParameterOutOfRange)
    );
    assert!(saved(&d).subscriptions.is_empty());
}

#[test]
fn an_endpoint_without_a_stream_name_is_a_parameter_error() {
    let d = Dir::new("no-name");
    let core = open(&d);
    let (mut dev, t, _, mut p, _) = rig(&core);
    for data in [
        b"v=0\r\n".to_vec(),
        b"anyway-route-stream 1\nname: \n".to_vec(),
        Vec::new(),
    ] {
        let mut ep = endpoint("Stream A", &[(1, 1)], 0);
        ep.adaptation_data = data;
        assert_eq!(
            add(&mut p, &mut dev, t, &ep, EpState::Running),
            Err(OcaStatus::ParameterError)
        );
    }
    let mut ep = endpoint("Stream A", &[(1, 1)], 0);
    ep.id_external = vec![0xff];
    assert_eq!(
        add(&mut p, &mut dev, t, &ep, EpState::Running),
        Err(OcaStatus::ParameterError)
    );
    assert!(saved(&d).subscriptions.is_empty());
}

#[test]
fn a_second_endpoint_in_a_redundant_set_is_a_second_path() {
    let d = Dir::new("second");
    let core = open(&d);
    let (mut dev, t, _, mut p, _) = rig(&core);
    let first = add(
        &mut p,
        &mut dev,
        t,
        &endpoint("Stream A", &[(1, 1)], 7),
        EpState::Running,
    )
    .unwrap();
    assert_eq!((first.id_internal, first.redundant_set_id), (1, 7));
    let sdp_b = stream("Stream A").to_sdp();
    // Its own map, label and initial status are not used: the subscription's stand.
    let mut second = endpoint("Stream A", &[(2, 3)], 7);
    second.user_label = "Other label".into();
    second.adaptation_data = adaptation::write(&Adaptation {
        name: "Stream A".into(),
        identity: None,
        sdp: Some(sdp_b.clone()),
    });
    let got = add(&mut p, &mut dev, t, &second, EpState::NotReady).unwrap();
    assert_eq!(got.user_label, "Stream A label");
    assert!(saved(&d).subscriptions[0].enabled);
    assert_eq!(map_of(&saved(&d), 1), [(1, 1)]);
    assert_eq!((got.id_internal, got.redundant_set_id), (2, 7));
    assert_eq!(got.channel_map, OcaMultiMap(vec![(1, out(1))]));
    assert_eq!(got.adaptation_data, second.adaptation_data);

    let file = saved(&d);
    assert_eq!(file.subscriptions.len(), 1);
    let paths = &file.subscriptions[0].paths;
    assert_eq!(paths.len(), 2);
    assert_eq!(paths[1].endpoint, 2);
    assert_eq!(paths[1].sdp.as_deref(), Some(sdp_b.as_str()));
    assert_eq!(file.subscriptions[0].redundant_set, 7);
    let ids: Vec<u32> = get_endpoints(&mut p, &mut dev, t)
        .iter()
        .map(|e| e.id_internal)
        .collect();
    assert_eq!(ids, [1, 2]);
    // Its description can be read, so it is played with the first: it reads as the
    // subscription does (Missing, so Ready).
    assert_eq!(status(&mut p, &mut dev, t, 2), EpState::Ready);
    assert_eq!(status(&mut p, &mut dev, t, 1), EpState::Ready);
    let (statuses,): (OcaMap<u32, OcaMediaStreamEndpointStatus>,) = p
        .call(&mut dev, t, mta::GET_ENDPOINT_STATUSES, &())
        .unwrap();
    let states: Vec<(u32, EpState)> = statuses.0.iter().map(|(id, s)| (*id, s.state)).collect();
    assert_eq!(states, [(1, EpState::Ready), (2, EpState::Ready)]);

    // The set has both its paths: a third endpoint in it is refused, and nothing is stored.
    let before = saved(&d);
    assert_eq!(
        add(
            &mut p,
            &mut dev,
            t,
            &endpoint("Stream A", &[(1, 2)], 7),
            EpState::Running,
        ),
        Err(OcaStatus::ParameterOutOfRange)
    );
    assert_eq!(saved(&d), before);

    // Deleting the second path leaves the subscription with its first.
    let () = p.call(&mut dev, t, mta::DELETE_ENDPOINT, &(2u32,)).unwrap();
    let file = saved(&d);
    assert_eq!(file.subscriptions[0].paths.len(), 1);
    assert_eq!(file.subscriptions.len(), 1);
    let ids: Vec<u32> = get_endpoints(&mut p, &mut dev, t)
        .iter()
        .map(|e| e.id_internal)
        .collect();
    assert_eq!(ids, [1]);
}

#[test]
fn a_second_path_naming_another_stream_is_refused() {
    let d = Dir::new("second-other");
    let core = open(&d);
    let (mut dev, t, _, mut p, _) = rig(&core);
    add(
        &mut p,
        &mut dev,
        t,
        &endpoint("Stream A", &[(1, 1)], 7),
        EpState::Running,
    )
    .unwrap();
    let before = saved(&d);
    assert_eq!(
        add(
            &mut p,
            &mut dev,
            t,
            &endpoint("Stream B", &[(1, 1)], 7),
            EpState::Running,
        ),
        Err(OcaStatus::ParameterError)
    );
    assert_eq!(saved(&d), before);
}

#[test]
fn stop_and_disconnect_disables_and_connect_and_start_enables() {
    let d = Dir::new("enable");
    let core = open(&d);
    let (mut dev, t, _, mut p, _) = rig(&core);
    add(
        &mut p,
        &mut dev,
        t,
        &endpoint("Stream A", &[(1, 1)], 0),
        EpState::Running,
    )
    .unwrap();
    assert_eq!(status(&mut p, &mut dev, t, 1), EpState::Ready);

    command(&mut p, &mut dev, t, 1, Command::StopAndDisconnect).unwrap();
    assert!(!saved(&d).subscriptions[0].enabled);
    assert_eq!(status(&mut p, &mut dev, t, 1), EpState::NotReady);
    command(&mut p, &mut dev, t, 1, Command::ConnectAndStart).unwrap();
    assert!(saved(&d).subscriptions[0].enabled);
    assert_eq!(status(&mut p, &mut dev, t, 1), EpState::Ready);

    for (c, enabled) in [
        (Command::Disconnect, false),
        (Command::Connect, true),
        (Command::Stop, false),
        (Command::Start, true),
        (Command::Stop, false),
        (Command::SetReady, true),
        (Command::Stop, false),
        (Command::None, false),
    ] {
        command(&mut p, &mut dev, t, 1, c).unwrap();
        assert_eq!(saved(&d).subscriptions[0].enabled, enabled, "{c:?}");
    }
    assert_eq!(
        command(&mut p, &mut dev, t, 9, Command::ConnectAndStart),
        Err(OcaStatus::ParameterOutOfRange)
    );

    // Added NotReady: stored disabled.
    let got = add(
        &mut p,
        &mut dev,
        t,
        &endpoint("Stream B", &[], 0),
        EpState::NotReady,
    )
    .unwrap();
    assert!(!saved(&d).get(got.id_internal).unwrap().enabled);
    assert_eq!(
        status(&mut p, &mut dev, t, got.id_internal),
        EpState::NotReady
    );
}

#[test]
fn a_new_map_replaces_the_old_one_and_takes_outputs() {
    let d = Dir::new("map");
    let core = open(&d);
    let (mut dev, t, _, mut p, _) = rig(&core);
    add(
        &mut p,
        &mut dev,
        t,
        &endpoint("Stream A", &[(1, 1), (2, 2)], 0),
        EpState::Running,
    )
    .unwrap();
    add(
        &mut p,
        &mut dev,
        t,
        &endpoint("Stream B", &[(1, 3)], 0),
        EpState::Running,
    )
    .unwrap();
    let new_map = OcaMultiMap(vec![(1, out(2)), (2, out(3))]);
    let () = p
        .call(
            &mut dev,
            t,
            mta::SET_ENDPOINT_CHANNEL_MAP,
            &(2u32, new_map.clone()),
        )
        .unwrap();
    let file = saved(&d);
    assert_eq!(map_of(&file, 2), [(2, 1), (3, 2)]);
    assert_eq!(map_of(&file, 1), [(1, 1)]);
    let all = get_endpoints(&mut p, &mut dev, t);
    assert_eq!(all[0].channel_map, OcaMultiMap(vec![(1, out(1))]));
    assert_eq!(all[1].channel_map, new_map);
    let bad: Result<(), _> = p.call(
        &mut dev,
        t,
        mta::SET_ENDPOINT_CHANNEL_MAP,
        &(2u32, OcaMultiMap(vec![(1u16, out(9))])),
    );
    assert_eq!(bad, Err(OcaStatus::ParameterOutOfRange));
    let unknown: Result<(), _> = p.call(
        &mut dev,
        t,
        mta::SET_ENDPOINT_CHANNEL_MAP,
        &(9u32, OcaMultiMap(vec![(1u16, out(1))])),
    );
    assert_eq!(unknown, Err(OcaStatus::ParameterOutOfRange));
    assert_eq!(map_of(&saved(&d), 2), [(2, 1), (3, 2)]);
}

#[test]
fn the_label_and_the_adaptation_data_are_set_in_the_file() {
    let d = Dir::new("label-data");
    let core = open(&d);
    let (mut dev, t, _, mut p, _) = rig(&core);
    add(
        &mut p,
        &mut dev,
        t,
        &endpoint("Stream A", &[(1, 1)], 0),
        EpState::Running,
    )
    .unwrap();
    let () = p
        .call(
            &mut dev,
            t,
            mta::SET_ENDPOINT_USER_LABEL,
            &(1u32, "Stage".to_string()),
        )
        .unwrap();
    assert_eq!(saved(&d).subscriptions[0].label, "Stage");
    let sdp = stream("Stream Z").to_sdp();
    let data = adaptation::write(&Adaptation {
        name: "Stream Z".into(),
        identity: None,
        sdp: Some(sdp.clone()),
    });
    let () = p
        .call(
            &mut dev,
            t,
            mta::SET_ENDPOINT_ADAPTATION_DATA,
            &(1u32, data.clone()),
        )
        .unwrap();
    let s = saved(&d).subscriptions[0].clone();
    assert_eq!(s.name, "Stream Z");
    assert_eq!(s.paths[0].sdp.as_deref(), Some(sdp.as_str()));
    assert_eq!(get_endpoints(&mut p, &mut dev, t)[0].adaptation_data, data);
    let bad: Result<(), _> = p.call(
        &mut dev,
        t,
        mta::SET_ENDPOINT_ADAPTATION_DATA,
        &(1u32, b"nonsense".to_vec()),
    );
    assert_eq!(bad, Err(OcaStatus::ParameterError));
    let unknown: Result<(), _> = p.call(
        &mut dev,
        t,
        mta::SET_ENDPOINT_USER_LABEL,
        &(9u32, "x".to_string()),
    );
    assert_eq!(unknown, Err(OcaStatus::ParameterOutOfRange));
}

#[test]
fn a_deleted_endpoint_is_gone_from_the_file() {
    let d = Dir::new("delete");
    let core = open(&d);
    let (mut dev, t, _, mut p, _) = rig(&core);
    add(
        &mut p,
        &mut dev,
        t,
        &endpoint("Stream A", &[(1, 1)], 0),
        EpState::Running,
    )
    .unwrap();
    let () = p.call(&mut dev, t, mta::DELETE_ENDPOINT, &(1u32,)).unwrap();
    assert!(saved(&d).subscriptions.is_empty());
    assert!(get_endpoints(&mut p, &mut dev, t).is_empty());
    let again: Result<(), _> = p.call(&mut dev, t, mta::DELETE_ENDPOINT, &(1u32,));
    assert_eq!(again, Err(OcaStatus::ParameterOutOfRange));
}

fn report(counters: [u64; 4]) -> Report {
    Report {
        joined: false,
        packet_age_ms: None,
        playing: false,
        ptp: None,
        ptp_locked: false,
        ptp_usable: false,
        stream_clock_why: None,
        grandmaster_changed: false,
        failed: None,
        no_room: None,
        change_waits: false,
        misread_ms: None,
        audio_bytes: 0,
        delay_ms: None,
        counters,
        player: 1,
        second_path: SecondPath::None,
        look: Default::default(),
        beside: None,
        not_its_sender: None,
    }
}

#[test]
fn counters_come_from_the_state_and_a_reset_keeps_an_offset() {
    let d = Dir::new("counters");
    let core = open(&d);
    let (mut dev, t, _, mut p, _) = rig(&core);
    add(
        &mut p,
        &mut dev,
        t,
        &endpoint("Stream A", &[(1, 1)], 0),
        EpState::Running,
    )
    .unwrap();
    lock(&core).report(10, 10_000, 1, report([3, 1, 0, 2]));
    let (set,): (OcaCounterSet,) = p
        .call(&mut dev, t, mta::GET_ENDPOINT_COUNTER_SET, &(1u32,))
        .unwrap();
    assert_eq!(set.id, 1u32.to_be_bytes().to_vec());
    let roles: Vec<&str> = set.counters.iter().map(|c| c.role.as_str()).collect();
    assert_eq!(
        roles,
        ["Lost packets", "Late packets", "Gaps played", "Resyncs"]
    );
    let values: Vec<u64> = set.counters.iter().map(|c| c.value).collect();
    assert_eq!(values, [3, 1, 0, 2]);
    let ids: Vec<u16> = set.counters.iter().map(|c| c.id).collect();
    assert_eq!(ids, [1, 2, 3, 4]);
    let (lost,): (OcaCounter,) = p
        .call(&mut dev, t, mta::GET_ENDPOINT_COUNTER, &(1u32, 1u16))
        .unwrap();
    assert_eq!(lost.value, 3);
    let bad: Result<(OcaCounter,), _> =
        p.call(&mut dev, t, mta::GET_ENDPOINT_COUNTER, &(1u32, 5u16));
    assert_eq!(bad, Err(OcaStatus::ParameterOutOfRange));
    let unknown: Result<(OcaCounterSet,), _> =
        p.call(&mut dev, t, mta::GET_ENDPOINT_COUNTER_SET, &(9u32,));
    assert_eq!(unknown, Err(OcaStatus::ParameterOutOfRange));

    let () = p
        .call(&mut dev, t, mta::RESET_ENDPOINT_COUNTER_SET, &(1u32, 0u16))
        .unwrap();
    let (lost,): (OcaCounter,) = p
        .call(&mut dev, t, mta::GET_ENDPOINT_COUNTER, &(1u32, 1u16))
        .unwrap();
    assert_eq!(lost.value, 0);
    lock(&core).report(11, 11_000, 1, report([5, 1, 0, 2]));
    let (sets,): (OcaMap<u32, OcaCounterSet>,) = p
        .call(&mut dev, t, mta::GET_ENDPOINT_COUNTER_SETS, &())
        .unwrap();
    assert_eq!(sets.0.len(), 1);
    let values: Vec<u64> = sets.0[0].1.counters.iter().map(|c| c.value).collect();
    assert_eq!(values, [2, 0, 0, 0]);
    // The offset is not in the file.
    assert_eq!(saved(&d), *lock(&core).patch());
}

#[test]
fn an_edit_that_cannot_be_saved_answers_device_error() {
    let d = Dir::new("not-saved");
    let core = open(&d);
    let (mut dev, t, _, mut p, _) = rig(&core);
    add(
        &mut p,
        &mut dev,
        t,
        &endpoint("Stream A", &[(1, 1)], 0),
        EpState::Running,
    )
    .unwrap();
    let before = lock(&core).patch().clone();
    d.break_it();
    assert_eq!(
        add(
            &mut p,
            &mut dev,
            t,
            &endpoint("Stream B", &[(1, 2)], 0),
            EpState::Running
        ),
        Err(OcaStatus::DeviceError)
    );
    assert_eq!(
        command(&mut p, &mut dev, t, 1, Command::StopAndDisconnect),
        Err(OcaStatus::DeviceError)
    );
    let label: Result<(), _> = p.call(
        &mut dev,
        t,
        mta::SET_ENDPOINT_USER_LABEL,
        &(1u32, "Stage".to_string()),
    );
    assert_eq!(label, Err(OcaStatus::DeviceError));
    let map: Result<(), _> = p.call(
        &mut dev,
        t,
        mta::SET_ENDPOINT_CHANNEL_MAP,
        &(1u32, OcaMultiMap(vec![(1u16, out(2))])),
    );
    assert_eq!(map, Err(OcaStatus::DeviceError));
    let deleted: Result<(), _> = p.call(&mut dev, t, mta::DELETE_ENDPOINT, &(1u32,));
    assert_eq!(deleted, Err(OcaStatus::DeviceError));
    assert_eq!(*lock(&core).patch(), before);
    assert_eq!(get_endpoints(&mut p, &mut dev, t).len(), 1);
    assert_eq!(status(&mut p, &mut dev, t, 1), EpState::Ready);
}

#[test]
fn subscribers_are_told_of_endpoints_statuses_and_history() {
    let d = Dir::new("told");
    let core = open(&d);
    let (mut dev, t, x, mut p, h) = rig(&core);
    subscribe(&mut p, &mut dev, t, CHANGED);
    subscribe(&mut p, &mut dev, x, CHANGED);
    subscribe(&mut p, &mut dev, x, dv::EVENT_HISTORY_ADDED);
    tell(&mut dev, &h);
    notified(&mut p, &mut dev);

    // An edit and a state change, through the core.
    lock(&core)
        .add(1, 1_000, sub(1, "Stream A", &[(1, 1)], None))
        .unwrap();
    lock(&core).found(
        2,
        2_000,
        Sighting {
            keywords: None,
            stream: stream("Stream A"),
            key: "sap 192.0.2.10 1".to_string(),
            heard_from: None,
            second: None,
            addresses: Vec::new(),
        },
    );
    assert!(lock(&core).has_notices());
    assert!(
        notified(&mut p, &mut dev).is_empty(),
        "nothing before announce"
    );
    tell(&mut dev, &h);
    assert!(!lock(&core).has_notices());
    let all = notified(&mut p, &mut dev);
    let on_transport = changed(&all, t);
    assert!(
        on_transport.contains(&mta::PROP_ENDPOINTS),
        "{on_transport:?}"
    );
    assert!(
        on_transport.contains(&mta::PROP_ENDPOINT_STATUSES),
        "{on_transport:?}"
    );
    assert_eq!(changed(&all, x), [dv::PROP_STATES]);
    let lines: Vec<HistoryEntry> = events_of::<HistoryEntry>(&all, x, dv::EVENT_HISTORY_ADDED)
        .into_iter()
        .filter(|e| e.endpoint == 1)
        .collect();
    let want: Vec<HistoryEntry> = lock(&core)
        .history()
        .ring()
        .since(0)
        .map(HistoryEntry::from)
        .filter(|e| ms(&e.time) >= 1_000 && e.endpoint == 1)
        .collect();
    assert!(!want.is_empty());
    assert_eq!(lines, want);

    // Told once: a second announce has nothing to say.
    tell(&mut dev, &h);
    assert!(notified(&mut p, &mut dev).is_empty());
}

#[test]
fn a_controllers_own_edit_is_announced_once() {
    let d = Dir::new("once");
    let core = open(&d);
    let (mut dev, t, _, mut p, h) = rig(&core);
    let mut other = Peer::connect(&mut dev);
    subscribe(&mut p, &mut dev, t, CHANGED);
    subscribe(&mut other, &mut dev, t, CHANGED);
    tell(&mut dev, &h);
    notified(&mut p, &mut dev);
    notified(&mut other, &mut dev);

    add(
        &mut p,
        &mut dev,
        t,
        &endpoint("Stream A", &[(1, 1)], 0),
        EpState::Running,
    )
    .unwrap();
    let own = notified(&mut p, &mut dev);
    let seen = notified(&mut other, &mut dev);
    for got in [&own, &seen] {
        let props = changed(got, t);
        assert_eq!(props, [mta::PROP_ENDPOINTS], "{props:?}");
    }
    let list: Vec<OcaMediaStreamEndpoint> = raised(&own, t, mta::PROP_ENDPOINTS);
    assert_eq!(list, get_endpoints(&mut p, &mut dev, t));

    // The core still has the edit's notice; announce raises the statuses only.
    assert!(lock(&core).has_notices());
    tell(&mut dev, &h);
    let after = changed(&notified(&mut p, &mut dev), t);
    assert_eq!(after, [mta::PROP_ENDPOINT_STATUSES]);

    // A change made by local code is announced.
    lock(&core).set_label(3, 3_000, 1, "Stage".into()).unwrap();
    tell(&mut dev, &h);
    assert_eq!(
        changed(&notified(&mut p, &mut dev), t),
        [mta::PROP_ENDPOINTS]
    );
}

#[test]
fn get_states_and_get_history_decode() {
    let d = Dir::new("states");
    let core = open(&d);
    let (mut dev, _, x, mut p, _) = rig(&core);
    {
        let mut c = lock(&core);
        c.add(1, 1_000, sub(1, "Stream A", &[(1, 1)], None))
            .unwrap();
        let mut b = sub(2, "Stream B", &[(2, 1)], None);
        b.identity = Some("unit-9".into());
        b.enabled = false;
        c.add(1, 1_000, b).unwrap();
        c.add_path(1, 1_000, 1, None).unwrap();
        c.report(
            2,
            2_000,
            1,
            Report {
                packet_age_ms: Some(500),
                delay_ms: Some(2.5),
                ..report([0; 4])
            },
        );
    }
    let (states,): (Vec<StateEntry>,) = p.call(&mut dev, x, dv::GET_STATES, &()).unwrap();
    assert_eq!(
        states,
        [
            StateEntry {
                endpoint: 1,
                fine: numbers::fine::MISSING,
                flags: numbers::flags::SECOND_PATH_NOT_PLAYED,
                name: "Stream A".into(),
                identity: String::new(),
                last_heard_unix_ms: 1_500,
                delay_ms: 2.5,
            },
            StateEntry {
                endpoint: 2,
                fine: numbers::fine::DISABLED,
                flags: 0,
                name: "Stream B".into(),
                identity: "unit-9".into(),
                last_heard_unix_ms: 0,
                delay_ms: 0.0,
            },
        ]
    );
    // The wire layout: id, state, flags, name, identity, last heard, delay.
    #[rustfmt::skip]
    let want: &[u8] = &[
        0, 0, 0, 2,                     // endpoint 2
        0,                              // Disabled
        0, 0,                           // no flags
        0, 8, b'S', b't', b'r', b'e', b'a', b'm', b' ', b'B',
        0, 6, b'u', b'n', b'i', b't', b'-', b'9',
        0, 0, 0, 0, 0, 0, 0, 0,         // never heard
        0, 0, 0, 0,                     // no delay
    ];
    assert_eq!(to_bytes(&states[1]).unwrap(), want);

    let (lines,): (Vec<HistoryEntry>,) = p.call(&mut dev, x, dv::GET_HISTORY, &(2u16,)).unwrap();
    let newest = lock(&core).history().newest(2);
    assert_eq!(lines.len(), 2);
    assert!(lines[0].seq > lines[1].seq);
    for (got, e) in lines.iter().zip(&newest) {
        assert_eq!(
            (got.seq, ms(&got.time), got.endpoint, got.line.as_str()),
            (e.seq, e.unix_ms, e.subscription, e.line.as_str())
        );
        // Times are the system clock's.
        assert_eq!(got.time.source, numbers::time_source::SYSTEM);
    }
    let (all,): (Vec<HistoryEntry>,) = p.call(&mut dev, x, dv::GET_HISTORY, &(u16::MAX,)).unwrap();
    assert_eq!(all.len(), lock(&core).history().since(0).len());
    let none: Result<(Vec<HistoryEntry>,), _> = p.call(&mut dev, x, dv::GET_HISTORY, &());
    assert_eq!(none, Err(OcaStatus::ParameterError));
}

#[test]
fn a_new_subscription_reads_missing_or_no_outputs() {
    // The core gives a subscription its state as it is added (the face would read one with
    // none as Missing): Missing until its stream is found, NoOutputs while it plays nowhere.
    let d = Dir::new("no-state");
    let core = open(&d);
    let (mut dev, _, x, mut p, _) = rig(&core);
    {
        let mut c = lock(&core);
        c.add(1, 1_000, sub(1, "Stream D", &[(1, 1)], None))
            .unwrap();
        c.add(1, 1_000, sub(2, "Stream E", &[], None)).unwrap();
    }
    let (states,): (Vec<StateEntry>,) = p.call(&mut dev, x, dv::GET_STATES, &()).unwrap();
    let got: Vec<(u32, u8, u16)> = states
        .iter()
        .map(|s| (s.endpoint, s.fine, s.flags))
        .collect();
    assert_eq!(
        got,
        [
            (1, numbers::fine::MISSING, 0),
            (2, numbers::fine::NO_OUTPUTS, 0)
        ]
    );
}

#[test]
fn the_device_and_engine_objects_have_the_registers_class_ids_and_are_agents() {
    let d = Dir::new("class");
    let core = open(&d);
    let (mut dev, _, x, mut p, h) = rig(&core);
    let e = engine_ono(&h);
    assert_eq!((x, e), (numbers::objects::DEVICE, numbers::objects::ENGINE));
    for (ono, index, role, version) in [
        (
            x,
            class_index::DEVICE,
            roles::DEVICE,
            numbers::DEVICE_CLASS_VERSION,
        ),
        (
            e,
            class_index::ENGINE,
            roles::ENGINE,
            numbers::ENGINE_CLASS_VERSION,
        ),
    ] {
        let (id,): (OcaClassIdentification,) = p
            .call(&mut dev, ono, MethodId { level: 1, index: 1 }, &())
            .unwrap();
        assert_eq!(id.class_id, OcaClassID(numbers::class_id(index).to_vec()));
        assert_eq!(id.class_version, version);
        assert_eq!(dev.tree().role(ono), Some(role));
        let (label,): (String,) = p
            .call(&mut dev, ono, MethodId { level: 2, index: 1 }, &())
            .unwrap();
        assert_eq!(label, role);
    }
    // The organisation ID (00 00 00, undefined authority) is the register's.
    let o = numbers::ORGANISATION_ID;
    assert_eq!(
        numbers::class_id(class_index::DEVICE),
        [
            1,
            2,
            0xFFFF,
            u16::from(o[0]),
            (u16::from(o[1]) << 8) | u16::from(o[2]),
            2
        ]
    );
    // Past their last members.
    for (ono, index) in [(x, 19), (e, 42)] {
        let none: Result<(), _> = p.call(&mut dev, ono, MethodId { level: 3, index }, &());
        assert_eq!(none, Err(OcaStatus::BadMethod), "{ono}");
    }
}

fn seen(name: &str, host: [u8; 4], group: [u8; 4], session: u64) -> SeenStream {
    SeenStream {
        name: name.into(),
        origin: Ipv4Addr::from(host),
        session_id: session,
        host: std::net::IpAddr::V4(Ipv4Addr::from(host)),
        destination: Ipv4Addr::from(group),
        port: SEND_PORT,
        channels: 2,
        encoding: "L24",
        sample_rate: 48_000,
        packet_time_us: 1_000,
    }
}

/// One page of a paged AnywayEngine list: (total, generation, items).
type Paged<T> = (u32, u32, Vec<T>);

fn streams_seen(p: &mut Peer, dev: &mut Device, e: u32) -> Paged<StreamSeenEntry> {
    p.call(dev, e, en::GET_STREAMS_SEEN, &(0u32, 64u16))
        .unwrap()
}

#[test]
fn the_streams_seen_are_read_and_raised_with_the_engines_own_marked() {
    let d = Dir::new("streams-seen");
    let core = open_sending(&d);
    let (mut dev, t, _, mut p, h) = rig(&core);
    let e = engine_ono(&h);
    subscribe(&mut p, &mut dev, e, CHANGED);
    tell(&mut dev, &h);
    notified(&mut p, &mut dev);
    let (total, _, list) = streams_seen(&mut p, &mut dev, e);
    assert_eq!((total, list.len()), (0, 0));

    lock(&core).seen_announced(
        1_000,
        "sap 192.0.2.20 7",
        vec![seen("Studio", [192, 0, 2, 20], [239, 69, 3, 4], 7)],
    );
    tell(&mut dev, &h);
    let all = notified(&mut p, &mut dev);
    assert_eq!(changed(&all, e), [en::PROP_STREAMS_SEEN]);
    let studio = StreamSeenEntry {
        name: "Studio".into(),
        origin: "192.0.2.20".into(),
        session_id: 7,
        host: "192.0.2.20".into(),
        destination: format!("239.69.3.4:{SEND_PORT}"),
        channels: 2,
        encoding: "L24".into(),
        sample_rate: 48_000,
        packet_time_us: 1_000,
        own: false,
    };
    let (total, generation, list) = streams_seen(&mut p, &mut dev, e);
    assert_eq!(total, 1);
    assert_eq!(list, std::slice::from_ref(&studio));
    // The property raises the list's generation only.
    let raised_generation: u32 = raised(&all, e, en::PROP_STREAMS_SEEN);
    assert_eq!(raised_generation, generation, "raised with the generation");

    // The same again is not raised again.
    lock(&core).seen_announced(
        1_000,
        "sap 192.0.2.20 7",
        vec![seen("Studio", [192, 0, 2, 20], [239, 69, 3, 4], 7)],
    );
    tell(&mut dev, &h);
    assert!(changed(&notified(&mut p, &mut dev), e).is_empty());
    assert_eq!(streams_seen(&mut p, &mut dev, e).1, generation);

    // A send of this engine, heard announced, is its own: by session id, group and port.
    add(
        &mut p,
        &mut dev,
        t,
        &send_ep("Stage mix", &[1, 2]),
        EpState::Running,
    )
    .unwrap();
    let mine = saved(&d).sends[0].clone();
    lock(&core).seen_announced(
        1_000,
        "sap 192.0.2.10 mine",
        vec![SeenStream {
            destination: mine.group,
            ..seen("Stage mix", [192, 0, 2, 10], [0, 0, 0, 0], mine.session_id)
        }],
    );
    tell(&mut dev, &h);
    let all = notified(&mut p, &mut dev);
    assert!(changed(&all, e).contains(&en::PROP_STREAMS_SEEN));
    let (_, newer, list) = streams_seen(&mut p, &mut dev, e);
    assert_ne!(newer, generation);
    let own: Vec<(&str, bool)> = list.iter().map(|s| (s.name.as_str(), s.own)).collect();
    assert_eq!(own, [("Stage mix", true), ("Studio", false)]);
    // Paged: one from the second.
    let (total, _, page): Paged<StreamSeenEntry> = p
        .call(&mut dev, e, en::GET_STREAMS_SEEN, &(1u32, 1u16))
        .unwrap();
    assert_eq!(total, 2);
    assert_eq!(page, std::slice::from_ref(&studio));

    // Withdrawn, it goes.
    lock(&core).seen_withdrawn(1_000, "sap 192.0.2.20 7");
    tell(&mut dev, &h);
    assert!(changed(&notified(&mut p, &mut dev), e).contains(&en::PROP_STREAMS_SEEN));
    let names: Vec<String> = streams_seen(&mut p, &mut dev, e)
        .2
        .into_iter()
        .map(|s| s.name)
        .collect();
    assert_eq!(names, ["Stage mix"]);
}

#[test]
fn the_engines_found_are_read_and_raised_and_the_web_url_is_read() {
    let d = Dir::new("engines");
    let core = open(&d);
    let (mut dev, _, _, mut p, h) = rig(&core);
    let e = engine_ono(&h);
    subscribe(&mut p, &mut dev, e, CHANGED);
    tell(&mut dev, &h);
    notified(&mut p, &mut dev);
    let found = |p: &mut Peer, dev: &mut Device| -> Paged<FoundDeviceEntry> {
        p.call(dev, e, en::GET_DEVICES_FOUND, &(0u32, 64u16))
            .unwrap()
    };
    assert!(found(&mut p, &mut dev).2.is_empty());
    let (url,): (String,) = p.call(&mut dev, e, en::GET_WEB_URL, &()).unwrap();
    assert_eq!(url, "", "no web listener");

    let kitchen = FoundEngine {
        addresses: Vec::new(),
        name: "Kitchen".into(),
        ws_url: "ws://192.0.2.11:8080/".into(),
        address: "192.0.2.11:65000".into(),
        aid: [7; 16],
        caps: 1 << numbers::caps::ENGINE_FACTS,
    };
    lock(&core).set_engines(1_000, vec![kitchen.clone()]);
    tell(&mut dev, &h);
    let all = notified(&mut p, &mut dev);
    assert_eq!(changed(&all, e), [en::PROP_DEVICES_FOUND]);
    let (total, generation, list) = found(&mut p, &mut dev);
    assert_eq!(total, 1);
    assert_eq!(
        list,
        [FoundDeviceEntry {
            name: "Kitchen".into(),
            ws_url: "ws://192.0.2.11:8080/".into(),
            address: "192.0.2.11:65000".into(),
            aid: [7; 16],
            caps: 1 << numbers::caps::ENGINE_FACTS,
        }]
    );
    let raised_generation: u32 = raised(&all, e, en::PROP_DEVICES_FOUND);
    assert_eq!(raised_generation, generation);
    // The same list again is not raised; an empty one is.
    lock(&core).set_engines(1_000, vec![kitchen]);
    tell(&mut dev, &h);
    assert!(changed(&notified(&mut p, &mut dev), e).is_empty());
    lock(&core).set_engines(1_000, Vec::new());
    tell(&mut dev, &h);
    assert_eq!(
        changed(&notified(&mut p, &mut dev), e),
        [en::PROP_DEVICES_FOUND]
    );
    assert_eq!(found(&mut p, &mut dev).0, 0);

    lock(&core).set_web_url("http://192.0.2.10:8080/".into());
    let (url,): (String,) = p.call(&mut dev, e, en::GET_WEB_URL, &()).unwrap();
    assert_eq!(url, "http://192.0.2.10:8080/");
}

#[test]
fn adaptation_data_round_trips_and_rejects_other_text() {
    for a in [
        Adaptation {
            name: "Stream A".into(),
            identity: None,
            sdp: None,
        },
        Adaptation {
            name: " Stage left: 1 ".into(),
            identity: Some("unit-7".into()),
            sdp: None,
        },
        Adaptation {
            name: "Stream A".into(),
            identity: Some("unit-7".into()),
            sdp: Some(stream("Stream A").to_sdp()),
        },
        Adaptation {
            name: "Stream A".into(),
            identity: None,
            sdp: Some("v=0\r\ns=Stream A\r\n".into()),
        },
    ] {
        assert_eq!(adaptation::parse(&adaptation::write(&a)), Ok(a.clone()));
    }
    assert_eq!(
        adaptation::write(&Adaptation {
            name: "Stream A".into(),
            identity: Some("unit-7".into()),
            sdp: Some("v=0\r\n".into()),
        }),
        b"anyway-route-stream 1\nname: Stream A\nidentity: unit-7\n\nv=0\r\n".to_vec()
    );
    // Header lines may end in CRLF.
    assert_eq!(
        adaptation::parse(b"anyway-route-stream 1\r\nname: Stream A\r\n"),
        Ok(Adaptation {
            name: "Stream A".into(),
            identity: None,
            sdp: None,
        })
    );
    for bad in [
        &b""[..],
        b"\xff\xfe",
        b"v=0\r\ns=Stream A\r\n",
        b"anyway-route-stream 2\nname: Stream A\n",
        b"anyway-route-stream 1\n",
        b"anyway-route-stream 1\nname: \n",
        b"anyway-route-stream 1\nidentity: x\nname: Stream A\n",
        b"anyway-route-stream 1\nname: Stream A\ncolour: blue\n",
        b"anyway-route-stream 1\nname: Stream A\nidentity: x\nidentity: y\n",
        b"anyway-route-stream 1\nname: Stream A\nidentity: \n",
    ] {
        assert!(
            adaptation::parse(bad).is_err(),
            "{:?}",
            String::from_utf8_lossy(bad)
        );
    }
}

#[test]
fn text_over_the_limits_is_refused_and_not_stored() {
    use crate::patch::{MAX_SDP, MAX_TEXT};
    let d = Dir::new("limits");
    let core = open(&d);
    let (mut dev, t, _, mut p, _) = rig(&core);
    let long = "x".repeat(MAX_TEXT + 1);
    let data = |name: &str, identity: Option<&str>, sdp: Option<String>| {
        adaptation::write(&Adaptation {
            name: name.into(),
            identity: identity.map(str::to_string),
            sdp,
        })
    };
    let ok = endpoint("Stream A", &[(1, 1)], 0);
    let mut cases: Vec<(&str, OcaMediaStreamEndpoint, OcaStatus)> = Vec::new();
    let mut e = ok.clone();
    e.adaptation_data = data(&long, None, None);
    cases.push(("name", e, OcaStatus::ParameterOutOfRange));
    let mut e = ok.clone();
    e.user_label = long.clone();
    cases.push(("label", e, OcaStatus::ParameterOutOfRange));
    let mut e = ok.clone();
    e.adaptation_data = data("Stream A", Some(&long), None);
    cases.push(("identity", e, OcaStatus::ParameterOutOfRange));
    let mut e = ok.clone();
    e.id_external = long.clone().into_bytes();
    cases.push(("external id", e, OcaStatus::ParameterOutOfRange));
    let mut e = ok.clone();
    e.adaptation_data = data("Stream A", None, Some("v".repeat(MAX_SDP + 1)));
    cases.push(("sdp", e, OcaStatus::ParameterOutOfRange));
    let mut e = ok.clone();
    // Written by hand: the writer no longer writes a control character (it writes U+FFFD),
    // so that what a controller is refused for is what another program could still send.
    let raw = |name: &str| {
        String::from_utf8(data("STREAM-NAME", None, None))
            .unwrap()
            .replace("STREAM-NAME", name)
            .into_bytes()
    };
    e.adaptation_data = raw("Stream\tA");
    cases.push(("name with a tab", e, OcaStatus::ParameterError));
    let mut e = ok.clone();
    e.adaptation_data = raw("Stream\rA");
    cases.push(("name with a carriage return", e, OcaStatus::ParameterError));
    let mut e = ok.clone();
    e.user_label = "Two\nlines".into();
    cases.push(("label with a newline", e, OcaStatus::ParameterError));
    let mut e = ok.clone();
    e.id_external = b"unit\n7".to_vec();
    cases.push(("identity with a newline", e, OcaStatus::ParameterError));
    for (what, e, want) in cases {
        assert_eq!(
            add(&mut p, &mut dev, t, &e, EpState::Running),
            Err(want),
            "{what}"
        );
        assert!(saved(&d).subscriptions.is_empty(), "{what}");
    }

    // At the limits it is taken (255 bytes: 63 four-byte characters and three more bytes);
    // edits past them are refused and change nothing.
    let mut e = ok.clone();
    let most = format!("{}abc", "\u{1F3B5}".repeat(MAX_TEXT / 4));
    assert_eq!(most.len(), MAX_TEXT);
    e.user_label = most.clone();
    e.adaptation_data = data(&most, Some(&most), Some("v".repeat(MAX_SDP)));
    add(&mut p, &mut dev, t, &e, EpState::Running).unwrap();
    let before = saved(&d);
    let label: Result<(), _> = p.call(
        &mut dev,
        t,
        mta::SET_ENDPOINT_USER_LABEL,
        &(1u32, long.clone()),
    );
    assert_eq!(label, Err(OcaStatus::ParameterOutOfRange));
    let label: Result<(), _> = p.call(
        &mut dev,
        t,
        mta::SET_ENDPOINT_USER_LABEL,
        &(1u32, "a\nb".to_string()),
    );
    assert_eq!(label, Err(OcaStatus::ParameterError));
    let source: Result<(), _> = p.call(
        &mut dev,
        t,
        mta::SET_ENDPOINT_ADAPTATION_DATA,
        &(1u32, data("Stream A", None, Some("v".repeat(MAX_SDP + 1)))),
    );
    assert_eq!(source, Err(OcaStatus::ParameterOutOfRange));
    let source: Result<(), _> = p.call(
        &mut dev,
        t,
        mta::SET_ENDPOINT_ADAPTATION_DATA,
        &(1u32, data(&long, None, None)),
    );
    assert_eq!(source, Err(OcaStatus::ParameterOutOfRange));
    assert_eq!(saved(&d), before);
}

/// The largest patch the limits allow: 32 subscriptions, each with two paths, every text at
/// MAX_TEXT four-byte characters, every description MAX_SDP bytes, 64 outputs each fed. Per
/// endpoint: label 1020 bytes, external ID 1020, adaptation data (name 1020, identity 1020,
/// description 4096, about 40 of header), map 64 x 5, about 70 of fixed fields: about 8.6 KB;
/// 64 endpoints: about 550 KB, well under anyway-control-device's 1 MiB queue and PDU limits.
#[test]
fn the_largest_patch_answers_get_endpoints_under_a_mebibyte() {
    use crate::patch::{MAX_SDP, MAX_SUBSCRIPTIONS, MAX_TEXT};
    let d = Dir::new("largest");
    let most = format!("{}abc", "\u{1F3B5}".repeat(MAX_TEXT / 4));
    let core = Arc::new(Mutex::new(Core::open(
        Store::at(d.file()),
        None,
        "Anyway Route test",
        None,
        (0..64).map(|_| most.clone()).collect(),
        true,
        0,
        1_000,
    )));
    let (mut dev, t, _, mut p, _) = rig(&core);
    {
        let mut c = lock(&core);
        for n in 0..MAX_SUBSCRIPTIONS as u32 {
            let id = c.patch().next_id();
            let mut s = sub(id, &most, &[], Some("v".repeat(MAX_SDP)));
            s.label = most.clone();
            s.identity = Some(most.clone());
            // Each fed from every output it can have: the last one added takes them all.
            if n == MAX_SUBSCRIPTIONS as u32 - 1 {
                s.map = (1..=64)
                    .map(|o| MapEntry {
                        output: o,
                        channel: 1,
                    })
                    .collect();
            }
            c.add(1, 1_000, s).unwrap();
            c.add_path(1, 1_000, id, Some("v".repeat(MAX_SDP))).unwrap();
        }
    }
    let all = get_endpoints(&mut p, &mut dev, t);
    assert_eq!(all.len(), 2 * MAX_SUBSCRIPTIONS);
    let bytes = to_bytes(&all).unwrap().len();
    // Generous for the maps: as if every endpoint had all 64 outputs.
    let worst = bytes + 2 * MAX_SUBSCRIPTIONS * 64 * 5;
    assert!(worst < 640 * 1024, "{worst} bytes");
}

#[test]
fn an_endpoint_whose_stream_has_too_many_channels_is_refused_and_not_stored() {
    use crate::patch::MAX_CHANNELS;
    let d = Dir::new("wide");
    let core = open(&d);
    let (mut dev, t, _, mut p, _) = rig(&core);
    let wide = StreamInfo {
        channels: MAX_CHANNELS + 1,
        ..stream("Stream W")
    };
    let mut ep = endpoint("Stream W", &[(1, 1)], 0);
    ep.adaptation_data = adaptation::write(&Adaptation {
        name: "Stream W".into(),
        identity: None,
        sdp: Some(wide.to_sdp()),
    });
    let got = add(&mut p, &mut dev, t, &ep, EpState::Ready);
    assert_eq!(got.err(), Some(OcaStatus::ParameterOutOfRange));
    assert!(saved(&d).subscriptions.is_empty());
    // Nor can an endpoint be pointed at one.
    let ep = add(
        &mut p,
        &mut dev,
        t,
        &endpoint("Stream A", &[(1, 1)], 0),
        EpState::Ready,
    )
    .unwrap();
    let data = adaptation::write(&Adaptation {
        name: "Stream W".into(),
        identity: None,
        sdp: Some(wide.to_sdp()),
    });
    let got: Result<(), _> = p.call(
        &mut dev,
        t,
        mta::SET_ENDPOINT_ADAPTATION_DATA,
        &(ep.id_internal, data),
    );
    assert_eq!(got, Err(OcaStatus::ParameterOutOfRange));
    assert_eq!(saved(&d).get(ep.id_internal).unwrap().name, "Stream A");
    // At the most, it is taken.
    let most = StreamInfo {
        channels: MAX_CHANNELS,
        ..stream("Stream M")
    };
    let mut ep = endpoint("Stream M", &[(1, 2)], 0);
    ep.adaptation_data = adaptation::write(&Adaptation {
        name: "Stream M".into(),
        identity: None,
        sdp: Some(most.to_sdp()),
    });
    assert!(add(&mut p, &mut dev, t, &ep, EpState::Ready).is_ok());
}

const GET_DEVICE_NAME: MethodId = MethodId { level: 3, index: 4 };
const SET_DEVICE_NAME: MethodId = MethodId { level: 3, index: 5 };
const GET_DEVICE_ROLE: MethodId = MethodId { level: 3, index: 7 };
const SET_DEVICE_ROLE: MethodId = MethodId { level: 3, index: 8 };

#[test]
fn a_device_name_set_over_aes70_is_saved_in_the_patch() {
    let d = Dir::new("device-name");
    let core = open(&d);
    let (mut dev, _, _, mut p, _) = rig(&core);
    let (name,): (String,) = p
        .call(&mut dev, DEVICE_MANAGER, GET_DEVICE_NAME, &())
        .unwrap();
    assert_eq!(name, "Anyway Route test");
    let done: Result<(), _> = p.call(
        &mut dev,
        DEVICE_MANAGER,
        SET_DEVICE_NAME,
        &("Stage left".to_string(),),
    );
    assert_eq!(done, Ok(()));
    let (name,): (String,) = p
        .call(&mut dev, DEVICE_MANAGER, GET_DEVICE_NAME, &())
        .unwrap();
    assert_eq!(name, "Stage left");
    assert_eq!(saved(&d).name, "Stage left");
    assert_eq!(lock(&core).patch().name, "Stage left");
    let core = lock(&core);
    let last = core.history().newest(1).pop().expect("a history line");
    assert_eq!(
        last.line,
        "the engine is now named \"Stage left\" (was \"Anyway Route test\"); saved"
    );
}

#[test]
fn a_device_name_the_patch_cannot_hold_is_refused_and_not_saved() {
    let d = Dir::new("device-name-bad");
    let core = open(&d);
    let (mut dev, _, _, mut p, _) = rig(&core);
    for (bad, status) in [
        ("", OcaStatus::ParameterError),
        ("   ", OcaStatus::ParameterError),
        ("two\nlines", OcaStatus::ParameterError),
    ] {
        let got: Result<(), _> = p.call(
            &mut dev,
            DEVICE_MANAGER,
            SET_DEVICE_NAME,
            &(bad.to_string(),),
        );
        assert_eq!(got, Err(status), "{bad:?}");
    }
    let long: Result<(), _> = p.call(
        &mut dev,
        DEVICE_MANAGER,
        SET_DEVICE_NAME,
        &("x".repeat(256),),
    );
    assert_eq!(long, Err(OcaStatus::ParameterOutOfRange));
    // The manager's other settable items are not Anyway Route's (the user inventory code).
    let code: Result<(), _> = p.call(
        &mut dev,
        DEVICE_MANAGER,
        MethodId {
            level: 3,
            index: 10,
        },
        &("INV-7".to_string(),),
    );
    assert_eq!(code, Err(OcaStatus::NotImplemented));
    let (name,): (String,) = p
        .call(&mut dev, DEVICE_MANAGER, GET_DEVICE_NAME, &())
        .unwrap();
    assert_eq!(name, "Anyway Route test");
    assert_eq!(saved(&d).name, "Anyway Route test");
}

#[test]
fn a_device_name_that_cannot_be_saved_answers_device_error_and_is_not_kept() {
    let d = Dir::new("device-name-not-saved");
    let core = open(&d);
    let (mut dev, _, _, mut p, _) = rig(&core);
    d.break_it();
    let got: Result<(), _> = p.call(
        &mut dev,
        DEVICE_MANAGER,
        SET_DEVICE_NAME,
        &("Stage left".to_string(),),
    );
    assert_eq!(got, Err(OcaStatus::DeviceError));
    let (name,): (String,) = p
        .call(&mut dev, DEVICE_MANAGER, GET_DEVICE_NAME, &())
        .unwrap();
    assert_eq!(name, "Anyway Route test");
    assert_eq!(lock(&core).patch().name, "Anyway Route test");
}

#[test]
fn setting_the_device_name_it_already_has_writes_no_history() {
    let d = Dir::new("device-name-same");
    let core = open(&d);
    let (mut dev, _, _, mut p, _) = rig(&core);
    let before = lock(&core).history().newest(1);
    let got: Result<(), _> = p.call(
        &mut dev,
        DEVICE_MANAGER,
        SET_DEVICE_NAME,
        &("Anyway Route test".to_string(),),
    );
    assert_eq!(got, Ok(()));
    assert_eq!(lock(&core).history().newest(1), before);
}

fn set_role(p: &mut Peer, dev: &mut Device, role: &str) -> Result<(), OcaStatus> {
    p.call(dev, DEVICE_MANAGER, SET_DEVICE_ROLE, &(role.to_string(),))
}

fn get_role(p: &mut Peer, dev: &mut Device) -> String {
    let (role,): (String,) = p.call(dev, DEVICE_MANAGER, GET_DEVICE_ROLE, &()).unwrap();
    role
}

fn newest_line(core: &Shared) -> String {
    lock(core)
        .history()
        .newest(1)
        .pop()
        .expect("a history line")
        .line
}

#[test]
fn a_location_set_over_aes70_is_saved_in_the_patch() {
    let d = Dir::new("location");
    let core = open(&d);
    let (mut dev, _, _, mut p, _) = rig(&core);
    assert_eq!(get_role(&mut p, &mut dev), "");
    assert_eq!(set_role(&mut p, &mut dev, "FOH Booth / Rack B"), Ok(()));
    assert_eq!(get_role(&mut p, &mut dev), "FOH Booth / Rack B");
    assert_eq!(saved(&d).location, "FOH Booth / Rack B");
    assert_eq!(
        newest_line(&core),
        "the engine's location is now \"FOH Booth / Rack B\" (was none); saved"
    );
    assert_eq!(set_role(&mut p, &mut dev, "Stage"), Ok(()));
    assert_eq!(
        newest_line(&core),
        "the engine's location is now \"Stage\" (was \"FOH Booth / Rack B\"); saved"
    );
    assert_eq!(set_role(&mut p, &mut dev, ""), Ok(()));
    assert_eq!(
        newest_line(&core),
        "the engine's location was cleared (was \"Stage\"); saved"
    );
    assert_eq!(saved(&d).location, "");
    assert_eq!(get_role(&mut p, &mut dev), "");
    // The name is not touched by any of it.
    assert_eq!(saved(&d).name, "Anyway Route test");
}

#[test]
fn a_location_the_patch_cannot_hold_is_refused_and_not_saved() {
    let d = Dir::new("location-bad");
    let core = open(&d);
    let (mut dev, _, _, mut p, _) = rig(&core);
    assert_eq!(set_role(&mut p, &mut dev, "Stage"), Ok(()));
    let lines = lock(&core).history().newest(1000).len();
    for bad in ["two\nlines", "   "] {
        assert_eq!(
            set_role(&mut p, &mut dev, bad),
            Err(OcaStatus::ParameterError),
            "{bad:?}"
        );
    }
    assert_eq!(
        set_role(&mut p, &mut dev, &"x".repeat(256)),
        Err(OcaStatus::ParameterOutOfRange)
    );
    assert_eq!(saved(&d).location, "Stage");
    assert_eq!(get_role(&mut p, &mut dev), "Stage");
    assert_eq!(lock(&core).history().newest(1000).len(), lines);
}

#[test]
fn a_location_of_254_bytes_is_kept_and_256_refused() {
    let d = Dir::new("location-bytes");
    let core = open(&d);
    let (mut dev, _, _, mut p, _) = rig(&core);
    let ok = "\u{e9}".repeat(127);
    assert_eq!(ok.len(), 254);
    assert_eq!(set_role(&mut p, &mut dev, &ok), Ok(()));
    assert_eq!(saved(&d).location, ok);
    assert_eq!(
        set_role(&mut p, &mut dev, &"\u{e9}".repeat(128)),
        Err(OcaStatus::ParameterOutOfRange)
    );
    assert_eq!(saved(&d).location, ok);
}

#[test]
fn the_same_location_again_writes_nothing_and_says_nothing() {
    let d = Dir::new("location-same");
    let core = open(&d);
    let (mut dev, _, _, mut p, _) = rig(&core);
    let mut other = Peer::connect(&mut dev);
    subscribe(&mut other, &mut dev, DEVICE_MANAGER, CHANGED);
    notified(&mut other, &mut dev);
    assert_eq!(set_role(&mut p, &mut dev, "Stage"), Ok(()));
    let all = notified(&mut other, &mut dev);
    assert_eq!(
        changed(&all, DEVICE_MANAGER),
        [anyway_control_device::model::oca_device_manager::PROP_DEVICE_ROLE]
    );
    let lines = lock(&core).history().newest(1000).len();
    let bytes = fs::read(d.file()).unwrap();
    assert_eq!(set_role(&mut p, &mut dev, "Stage"), Ok(()));
    assert_eq!(lock(&core).history().newest(1000).len(), lines);
    assert_eq!(fs::read(d.file()).unwrap(), bytes);
    let all = notified(&mut other, &mut dev);
    assert!(changed(&all, DEVICE_MANAGER).is_empty());
}

#[test]
fn a_pinned_engine_refuses_a_location_as_locked() {
    let d = Dir::new("location-pinned");
    drop(open(&d));
    let core = Arc::new(Mutex::new(Core::open(
        Store::at(d.file()).with_mode(crate::store::Mode::Pinned),
        None,
        "Anyway Route test",
        None,
        (1..=4).map(|n| format!("Out {n}")).collect(),
        true,
        0,
        1_000,
    )));
    let (mut dev, _, _, mut p, _) = rig(&core);
    assert_eq!(set_role(&mut p, &mut dev, "Stage"), Err(OcaStatus::Locked));
    assert_eq!(get_role(&mut p, &mut dev), "");
    assert_eq!(saved(&d).location, "");
}

#[test]
fn an_operator_or_a_viewer_cannot_set_the_location() {
    let d = Dir::new("location-roles");
    let core = open(&d);
    let (mut dev, _, _, mut admin, _) = rig(&core);
    assert_eq!(set_role(&mut admin, &mut dev, "Stage"), Ok(()));
    let lines = lock(&core).history().newest(1000).len();
    let bytes = fs::read(d.file()).unwrap();
    for role in [Role::Operator, Role::Viewer] {
        let mut p = Peer::connect_as(&mut dev, Grant::new(Principal::anonymous(), role, Via::Tcp));
        assert_eq!(
            set_role(&mut p, &mut dev, "Rack B"),
            Err(OcaStatus::PermissionDenied),
            "{role:?}"
        );
        assert_eq!(
            set_role(&mut p, &mut dev, ""),
            Err(OcaStatus::PermissionDenied)
        );
        // Reading is anyone's.
        assert_eq!(get_role(&mut p, &mut dev), "Stage");
    }
    assert_eq!(saved(&d).location, "Stage");
    assert_eq!(fs::read(d.file()).unwrap(), bytes);
    assert_eq!(lock(&core).history().newest(1000).len(), lines);
}

#[test]
fn a_location_that_cannot_be_saved_answers_device_error_and_is_not_kept() {
    let d = Dir::new("location-not-saved");
    let core = open(&d);
    let (mut dev, _, _, mut p, _) = rig(&core);
    d.break_it();
    assert_eq!(
        set_role(&mut p, &mut dev, "Stage"),
        Err(OcaStatus::DeviceError)
    );
    assert_eq!(get_role(&mut p, &mut dev), "");
    assert_eq!(lock(&core).patch().location, "");
}

#[test]
fn the_location_is_served_after_a_restart() {
    let d = Dir::new("location-restart");
    {
        let core = open(&d);
        let (mut dev, _, _, mut p, _) = rig(&core);
        assert_eq!(set_role(&mut p, &mut dev, "Stage"), Ok(()));
    }
    let bytes = fs::read(d.file()).unwrap();
    let core = open(&d);
    let (mut dev, _, _, mut p, _) = rig(&core);
    assert_eq!(get_role(&mut p, &mut dev), "Stage");
    assert_eq!(
        fs::read(d.file()).unwrap(),
        bytes,
        "the start saved nothing"
    );
    let said = lock(&core).history().newest(1000);
    assert!(
        said.iter().all(|l| !l.line.contains("location")),
        "the start said nothing of the location: {said:?}"
    );
}

#[test]
fn get_history_answers_at_most_16_kib_and_pages_back_by_sequence() {
    let d = Dir::new("history-pages");
    let core = open(&d);
    {
        let mut c = lock(&core);
        for i in 0..1000u32 {
            c.say(
                10_000 + u64::from(i),
                i % 5,
                format!("{i:04} {}", "z".repeat(2_000)),
            );
        }
    }
    let (mut dev, _, x, mut p, _) = rig(&core);
    let (first,): (Vec<HistoryEntry>,) =
        p.call(&mut dev, x, dv::GET_HISTORY, &(u16::MAX,)).unwrap();
    let size = to_bytes(&first).unwrap().len();
    assert!(size <= 16 * 1024, "{size}");
    // About 2 KB a line: the newest that fit.
    assert!(first.len() > 4 && first.len() < 9, "{}", first.len());
    assert!(first[0].line.starts_with("0999 "), "newest first");
    // Page back: lines older than the oldest one answered.
    let before = first.last().unwrap().seq;
    let (next,): (Vec<HistoryEntry>,) = p
        .call(&mut dev, x, dv::GET_HISTORY, &(u16::MAX, before))
        .unwrap();
    assert_eq!(next[0].seq, before - 1);
    assert!(to_bytes(&next).unwrap().len() <= 16 * 1024);
    let (two,): (Vec<HistoryEntry>,) = p
        .call(&mut dev, x, dv::GET_HISTORY, &(2u16, before))
        .unwrap();
    assert_eq!(
        two.iter().map(|e| e.seq).collect::<Vec<_>>(),
        [before - 1, before - 2]
    );
}

fn state_with(flags: crate::resolve::Flags, counters: [u64; 4]) -> crate::resolve::State {
    crate::resolve::State {
        fine: crate::resolve::Fine::Receiving,
        flags,
        again: false,
        renamed: None,
        announced_at: None,
        stranger: None,
        shared: None,
        last_heard_unix_ms: None,
        delay_ms: None,
        counters,
        taken: None,
        untold: false,
        replaced: None,
        elsewhere: None,
        beside: None,
        not_sent: Vec::new(),
    }
}

#[test]
fn a_name_conflict_is_flag_64() {
    let state = state_with(
        crate::resolve::Flags {
            name_conflict: true,
            ..Default::default()
        },
        [0; 4],
    );
    let s = host::receiver_status(&state);
    assert_eq!(s.flags, numbers::flags::NAME_CONFLICT);
    assert_eq!(s.flags, 64);
}

#[test]
fn resyncing_is_flag_512() {
    let state = state_with(
        crate::resolve::Flags {
            resyncing: true,
            ..Default::default()
        },
        [0, 0, 0, 40],
    );
    let s = host::receiver_status(&state);
    assert_eq!(
        (s.fine.number(), s.flags),
        (numbers::fine::RECEIVING, numbers::flags::RESYNCING),
        "receiving, resyncing"
    );
    assert_eq!(s.flags, 512);
    assert_eq!(s.counters, [0, 0, 0, 40]);
}

// The send side: sends as output endpoints, the inputs as input ports.

/// A core on a new patch with four outputs and ten inputs, and no default send (no computer
/// name is given).
fn open_sending_with(d: &Dir, rules: SendRules) -> Shared {
    Arc::new(Mutex::new(Core::open_with(
        Store::at(d.file()),
        None,
        NewPatch {
            card: None,
            name: "Anyway Route test".into(),
            device: None,
            outputs: (1..=4).map(|n| format!("Out {n}")).collect(),
            input_device: Some("Example Input".into()),
            inputs: (1..=10).map(|n| format!("In {n}")).collect(),
            send_name: String::new(),
        },
        rules,
        true,
        0,
        1_000,
    )))
}

fn open_sending(d: &Dir) -> Shared {
    open_sending_with(d, SendRules::default())
}

fn input(n: u16) -> OcaPortID {
    OcaPortID {
        direction: OcaIODirection::Input,
        index: n,
    }
}

/// An output endpoint, its map given as (stream channel, port).
fn send_ep_map(name: &str, map: &[(u16, OcaPortID)]) -> OcaMediaStreamEndpoint {
    OcaMediaStreamEndpoint {
        direction: OcaIODirection::Output,
        user_label: name.to_string(),
        channel_map: OcaMultiMap(map.to_vec()),
        adaptation_data: Vec::new(),
        ..endpoint("unused", &[], 0)
    }
}

/// An output endpoint carrying these inputs, in this order.
fn send_ep(name: &str, sources: &[u16]) -> OcaMediaStreamEndpoint {
    let map: Vec<(u16, OcaPortID)> = (1..).zip(sources).map(|(k, &s)| (k, input(s))).collect();
    send_ep_map(name, &map)
}

fn send_states(p: &mut Peer, dev: &mut Device, x: u32) -> Vec<SendStateEntry> {
    let (all,): (Vec<SendStateEntry>,) = p.call(dev, x, dv::GET_SEND_STATES, &()).unwrap();
    all
}

fn device_states(p: &mut Peer, dev: &mut Device, x: u32) -> Vec<DeviceStateEntry> {
    let (all,): (Vec<DeviceStateEntry>,) = p.call(dev, x, dv::GET_DEVICE_STATES, &()).unwrap();
    all
}

fn full_status(p: &mut Peer, dev: &mut Device, t: u32, id: u32) -> OcaMediaStreamEndpointStatus {
    let (s,): (OcaMediaStreamEndpointStatus,) =
        p.call(dev, t, mta::GET_ENDPOINT_STATUS, &(id,)).unwrap();
    s
}

fn destination(core: &Shared, id: u32) -> String {
    let c = lock(core);
    let s = c.patch().send(id).unwrap();
    format!("{}:{}", s.group, s.port)
}

/// What the runner reports of a send's open path.
fn sent(packets: u64, generation: u64) -> SendReport {
    SendReport {
        open: true,
        sent: packets,
        failed: 0,
        resyncs: 1,
        source_gaps: 2,
        late: 0,
        sdp: Some("v=0\r\ns=Stage mix\r\n".into()),
        died: None,
        generation,
    }
}

const DEVICE_MANAGER: u32 = anyway_control_device::model::object_numbers::DEVICE_MANAGER;
const GET_OPERATIONAL_STATE: MethodId = MethodId {
    level: 3,
    index: 23,
};

fn operational_state(p: &mut Peer, dev: &mut Device) -> OcaDeviceOperationalState {
    let (s,): (OcaDeviceOperationalState,) = p
        .call(dev, DEVICE_MANAGER, GET_OPERATIONAL_STATE, &())
        .unwrap();
    s
}

#[test]
fn ports_list_outputs_then_sources() {
    let d = Dir::new("send-ports");
    let core = open_sending(&d);
    let (mut dev, t, _, mut p, _) = rig(&core);
    let (ports,): (Vec<OcaPort>,) = p.call(&mut dev, t, mta::GET_PORTS, &()).unwrap();
    let outputs = (1..=4).map(|n| OcaPort {
        owner: t,
        id: out(n),
        role: format!("Out {n}"),
    });
    let inputs = (1..=10).map(|n| OcaPort {
        owner: t,
        id: input(n),
        role: format!("In {n}"),
    });
    assert_eq!(ports, outputs.chain(inputs).collect::<Vec<_>>());
    let (name,): (String,) = p
        .call(&mut dev, t, mta::GET_PORT_NAME, &(input(7),))
        .unwrap();
    assert_eq!(name, "In 7");
    let (name,): (String,) = p.call(&mut dev, t, mta::GET_PORT_NAME, &(out(4),)).unwrap();
    assert_eq!(name, "Out 4");
    for missing in [input(0), input(11), out(5)] {
        let got: Result<(String,), _> =
            p.call(&mut dev, t, mta::GET_PORT_NAME, &(missing.clone(),));
        assert_eq!(got, Err(OcaStatus::ParameterOutOfRange), "{missing:?}");
    }
}

#[test]
fn max_endpoint_counts_are_16_outputs_and_32_inputs() {
    let d = Dir::new("send-counts");
    let core = open_sending(&d);
    let (mut dev, t, _, mut p, _) = rig(&core);
    // The model's order: MaxOutputCount, then MaxInputCount.
    let counts: (u16, u16) = p
        .call(&mut dev, t, mta::GET_MAX_ENDPOINT_COUNTS, &())
        .unwrap();
    assert_eq!(counts, (16, 32));
}

#[test]
fn an_output_endpoint_is_added_with_its_pick_and_saved() {
    let d = Dir::new("send-added");
    let core = open_sending(&d);
    let (mut dev, t, _, mut p, _) = rig(&core);
    let got = add(
        &mut p,
        &mut dev,
        t,
        &send_ep("Stage mix", &[3, 1, 7]),
        EpState::Running,
    )
    .unwrap();
    let file = saved(&d);
    assert_eq!(file.sends.len(), 1);
    let s = &file.sends[0];
    assert_eq!(
        (s.id, s.name.as_str(), s.sources.as_slice(), s.enabled),
        (1, "Stage mix", &[3, 1, 7][..], true)
    );
    assert_eq!(s.port, SEND_PORT);
    assert_eq!(got.id_internal, 1);
    assert_eq!(got.id_external, s.uid.as_bytes().to_vec());
    assert_eq!(got.direction, OcaIODirection::Output);
    assert_eq!(got.user_label, "Stage mix");
    assert!(got.channel_map_dynamic);
    assert_eq!(
        got.channel_map,
        OcaMultiMap(vec![(1, input(3)), (2, input(1)), (3, input(7))])
    );
    assert_eq!(
        got.current_stream_mode,
        OcaMediaStreamMode {
            frame_format: OcaMediaFrameFormat::RTP,
            encoding_type: "L24".into(),
            sampling_rate: 48_000.0,
            channel_count: 3,
            packet_time: 0.001,
        }
    );
    assert_eq!(got.stream_cast_mode, OcaMediaStreamCastMode::Multicast);
    assert_eq!(got.redundant_set_id, 0);
    // Not open yet: no description.
    assert_eq!(
        String::from_utf8(got.adaptation_data.clone()).unwrap(),
        format!(
            "anyway-route-send 1\nname: Stage mix\nidentity: {}\ngroup: {}:{SEND_PORT}\n",
            s.uid, s.group
        )
    );
    assert_eq!(get_endpoints(&mut p, &mut dev, t), vec![got.clone()]);
    let (one,): (OcaMediaStreamEndpoint,) =
        p.call(&mut dev, t, mta::GET_ENDPOINT, &(1u32,)).unwrap();
    assert_eq!(one, got);
    // No network yet.
    assert_eq!(
        full_status(&mut p, &mut dev, t, 1),
        OcaMediaStreamEndpointStatus {
            state: EpState::Ready,
            error_code: 0
        }
    );

    // NotReady stores it disabled; a map given out of channel order is the same pick; an
    // input may be carried twice.
    let ep = send_ep_map("Desk", &[(2, input(5)), (1, input(4)), (3, input(4))]);
    let b = add(&mut p, &mut dev, t, &ep, EpState::NotReady).unwrap();
    assert_eq!(b.id_internal, 2);
    let file = saved(&d);
    assert_eq!(file.sends[1].sources, [4, 5, 4]);
    assert!(!file.sends[1].enabled);
    assert_eq!(status(&mut p, &mut dev, t, 2), EpState::NotReady);
    // Its group is its own.
    assert_ne!(file.sends[0].group, file.sends[1].group);
}

#[test]
fn an_output_map_with_a_gap_a_repeat_or_nine_channels_is_refused() {
    use crate::patch::MAX_TEXT;
    let d = Dir::new("send-refused");
    let core = open_sending(&d);
    let (mut dev, t, _, mut p, _) = rig(&core);
    let nine: Vec<u16> = (1..=9).collect();
    for (ep, want) in [
        (
            send_ep_map("A", &[(1, input(1)), (3, input(2))]),
            OcaStatus::ParameterOutOfRange,
        ),
        (
            send_ep_map("A", &[(1, input(1)), (1, input(2))]),
            OcaStatus::ParameterOutOfRange,
        ),
        (send_ep("A", &nine), OcaStatus::ParameterOutOfRange),
        (send_ep("A", &[]), OcaStatus::ParameterOutOfRange),
        (
            send_ep_map("A", &[(0, input(1))]),
            OcaStatus::ParameterOutOfRange,
        ),
        (send_ep("A", &[11]), OcaStatus::ParameterOutOfRange),
        (send_ep("A", &[0]), OcaStatus::ParameterOutOfRange),
        (
            send_ep_map("A", &[(1, out(1))]),
            OcaStatus::ParameterOutOfRange,
        ),
        (send_ep("", &[1]), OcaStatus::ParameterError),
        (send_ep("two\nlines", &[1]), OcaStatus::ParameterError),
        (
            send_ep(&"x".repeat(MAX_TEXT + 1), &[1]),
            OcaStatus::ParameterOutOfRange,
        ),
        // A send has no second path.
        (
            OcaMediaStreamEndpoint {
                redundant_set_id: 3,
                ..send_ep("A", &[1])
            },
            OcaStatus::ParameterOutOfRange,
        ),
    ] {
        assert_eq!(
            add(&mut p, &mut dev, t, &ep, EpState::Running),
            Err(want),
            "{:?} {:?}",
            ep.user_label,
            ep.channel_map
        );
    }
    assert!(saved(&d).sends.is_empty());
    assert!(get_endpoints(&mut p, &mut dev, t).is_empty());

    // Eight channels is the most; a name another send has is refused.
    let eight: Vec<u16> = (1..=8).collect();
    add(
        &mut p,
        &mut dev,
        t,
        &send_ep("Send 1", &eight),
        EpState::Running,
    )
    .unwrap();
    assert_eq!(
        add(
            &mut p,
            &mut dev,
            t,
            &send_ep("Send 1", &[2]),
            EpState::Running
        ),
        Err(OcaStatus::ParameterError)
    );
    for n in 2..=16 {
        add(
            &mut p,
            &mut dev,
            t,
            &send_ep(&format!("Send {n}"), &[1]),
            EpState::Running,
        )
        .unwrap();
    }
    assert_eq!(
        add(
            &mut p,
            &mut dev,
            t,
            &send_ep("Send 17", &[1]),
            EpState::Running
        ),
        Err(OcaStatus::BufferOverflow)
    );
    assert_eq!(saved(&d).sends.len(), 16);
}

#[test]
fn a_send_renamed_by_its_label_is_saved() {
    let d = Dir::new("send-renamed");
    let core = open_sending(&d);
    let (mut dev, t, _, mut p, _) = rig(&core);
    add(
        &mut p,
        &mut dev,
        t,
        &send_ep("Stage mix", &[1, 2]),
        EpState::Running,
    )
    .unwrap();
    add(
        &mut p,
        &mut dev,
        t,
        &send_ep("Desk", &[3]),
        EpState::Running,
    )
    .unwrap();
    let before = saved(&d).sends[0].clone();
    let label = |p: &mut Peer, dev: &mut Device, name: &str| -> Result<(), OcaStatus> {
        p.call(
            dev,
            t,
            mta::SET_ENDPOINT_USER_LABEL,
            &(1u32, name.to_string()),
        )
    };
    label(&mut p, &mut dev, "Front of house").unwrap();
    let after = saved(&d).sends[0].clone();
    // Only the name changes: the address, uid and session stay.
    assert_eq!(
        after,
        crate::patch::SendStream {
            name: "Front of house".into(),
            ..before.clone()
        }
    );
    assert_eq!(
        get_endpoints(&mut p, &mut dev, t)[0].user_label,
        "Front of house"
    );
    assert_eq!(label(&mut p, &mut dev, ""), Err(OcaStatus::ParameterError));
    assert_eq!(
        label(&mut p, &mut dev, "Desk"),
        Err(OcaStatus::ParameterError)
    );
    assert_eq!(saved(&d).sends[0].name, "Front of house");

    // The map sets the pick.
    let map = |p: &mut Peer, dev: &mut Device, m: Vec<(u16, OcaPortID)>| -> Result<(), OcaStatus> {
        p.call(
            dev,
            t,
            mta::SET_ENDPOINT_CHANNEL_MAP,
            &(1u32, OcaMultiMap(m)),
        )
    };
    map(
        &mut p,
        &mut dev,
        vec![(1, input(9)), (2, input(2)), (3, input(4))],
    )
    .unwrap();
    assert_eq!(saved(&d).sends[0].sources, [9, 2, 4]);
    assert_eq!(
        get_endpoints(&mut p, &mut dev, t)[0].channel_map,
        OcaMultiMap(vec![(1, input(9)), (2, input(2)), (3, input(4))])
    );
    // A gap is a channel with no input (tests/sound.rs).
    for bad in [
        vec![],
        (1..=9).map(|k| (k, input(k))).collect(),
        vec![(1, input(11))],
        vec![(1, out(1))],
    ] {
        assert_eq!(
            map(&mut p, &mut dev, bad.clone()),
            Err(OcaStatus::ParameterOutOfRange),
            "{bad:?}"
        );
    }
    assert_eq!(saved(&d).sends[0].sources, [9, 2, 4]);

    // The adaptation data of a send is the engine's.
    let data: Result<(), _> = p.call(
        &mut dev,
        t,
        mta::SET_ENDPOINT_ADAPTATION_DATA,
        &(1u32, b"anyway-route-send 1\nname: X\n".to_vec()),
    );
    assert_eq!(data, Err(OcaStatus::ParameterError));

    // Commands enable and disable it.
    command(&mut p, &mut dev, t, 1, Command::StopAndDisconnect).unwrap();
    assert!(!saved(&d).sends[0].enabled);
    assert_eq!(status(&mut p, &mut dev, t, 1), EpState::NotReady);
    command(&mut p, &mut dev, t, 1, Command::ConnectAndStart).unwrap();
    assert!(saved(&d).sends[0].enabled);
    command(&mut p, &mut dev, t, 1, Command::None).unwrap();
    assert_eq!(
        command(&mut p, &mut dev, t, 9, Command::None),
        Err(OcaStatus::ParameterOutOfRange)
    );
    assert_eq!(
        command(&mut p, &mut dev, t, 9, Command::Start),
        Err(OcaStatus::ParameterOutOfRange)
    );
    let unknown: Result<(), _> = p.call(
        &mut dev,
        t,
        mta::SET_ENDPOINT_USER_LABEL,
        &(9u32, "X".to_string()),
    );
    assert_eq!(unknown, Err(OcaStatus::ParameterOutOfRange));

    // Deleted, it is gone.
    let () = p.call(&mut dev, t, mta::DELETE_ENDPOINT, &(1u32,)).unwrap();
    assert_eq!(saved(&d).sends.len(), 1);
    assert_eq!(get_endpoints(&mut p, &mut dev, t).len(), 1);
    let again: Result<(), _> = p.call(&mut dev, t, mta::DELETE_ENDPOINT, &(1u32,));
    assert_eq!(again, Err(OcaStatus::ParameterOutOfRange));
}

#[test]
fn send_and_device_states_are_read_and_raised() {
    let d = Dir::new("send-states");
    let core = open_sending(&d);
    let (mut dev, t, x, mut p, h) = rig(&core);
    subscribe(&mut p, &mut dev, t, CHANGED);
    subscribe(&mut p, &mut dev, x, CHANGED);
    tell(&mut dev, &h);
    notified(&mut p, &mut dev);
    assert!(send_states(&mut p, &mut dev, x).is_empty());
    assert!(device_states(&mut p, &mut dev, x).is_empty());

    add(
        &mut p,
        &mut dev,
        t,
        &send_ep("Stage mix", &[1, 2]),
        EpState::Running,
    )
    .unwrap();
    // The controller's own edit is raised at once; the states with announce.
    assert_eq!(
        changed(&notified(&mut p, &mut dev), t),
        [mta::PROP_ENDPOINTS]
    );
    tell(&mut dev, &h);
    let all = notified(&mut p, &mut dev);
    assert_eq!(changed(&all, t), [mta::PROP_ENDPOINT_STATUSES]);
    assert_eq!(
        changed(&all, x),
        [dv::PROP_SEND_STATES, dv::PROP_DEVICE_STATES]
    );
    let uid = saved(&d).sends[0].uid.clone();
    let at = destination(&core, 1);
    let entry = |fine: u8, flags: u16, sent: u64| SendStateEntry {
        endpoint: 1,
        fine,
        flags,
        name: "Stage mix".into(),
        uid: uid.clone(),
        destination: at.clone(),
        sent,
    };
    use numbers::{device_state as ds, send_fine as sf, send_flags as sg};
    // No network yet, and no input device.
    assert_eq!(
        send_states(&mut p, &mut dev, x),
        [entry(sf::NO_NETWORK, 0, 0)]
    );
    assert_eq!(
        device_states(&mut p, &mut dev, x),
        [DeviceStateEntry {
            code: ds::NO_INPUT_DEVICE,
            text: "no input device".into()
        }]
    );
    // What was raised is what is read.
    let r: Vec<SendStateEntry> = raised(&all, x, dv::PROP_SEND_STATES);
    assert_eq!(r, [entry(sf::NO_NETWORK, 0, 0)]);
    // The wire layouts.
    #[rustfmt::skip]
    let want: &[u8] = &[
        0, 0, 0, 1,                          // endpoint 1
        4,                                   // NoNetwork
        0, 0,                                // no flags
        0, 9, b'S', b't', b'a', b'g', b'e', b' ', b'm', b'i', b'x',
    ];
    let bytes = to_bytes(&entry(4, 0, 0)).unwrap();
    assert_eq!(&bytes[..want.len()], want);
    let mut tail = vec![0, 32];
    tail.extend(uid.as_bytes());
    tail.extend((at.len() as u16).to_be_bytes());
    tail.extend(at.as_bytes());
    tail.extend(0u64.to_be_bytes());
    assert_eq!(&bytes[want.len()..], tail);
    assert_eq!(
        to_bytes(&DeviceStateEntry {
            code: 2,
            text: "ab".into()
        })
        .unwrap(),
        [0, 2, 0, 2, b'a', b'b']
    );

    // A network, a clock the engine serves itself, an input device: opening, serving the clock.
    {
        let mut c = lock(&core);
        c.send_link(1, 1_000, LinkKind::Wired);
        c.send_clock(1, 1_000, PtpState::Serving);
        c.send_source(1, 1_000, Some(10));
    }
    tell(&mut dev, &h);
    let all = notified(&mut p, &mut dev);
    assert!(changed(&all, x).contains(&dv::PROP_SEND_STATES));
    assert!(changed(&all, x).contains(&dv::PROP_DEVICE_STATES));
    assert_eq!(
        send_states(&mut p, &mut dev, x),
        [entry(sf::OPENING, sg::SERVING_CLOCK, 0)]
    );
    assert!(device_states(&mut p, &mut dev, x).is_empty());
    assert_eq!(status(&mut p, &mut dev, t, 1), EpState::Connected);

    // Packets leave: sending, the count read; the description is in the adaptation data.
    lock(&core).send_report(2, 2_000, 1, sent(5, 1));
    tell(&mut dev, &h);
    assert_eq!(
        send_states(&mut p, &mut dev, x),
        [entry(sf::SENDING, sg::SERVING_CLOCK, 5)]
    );
    assert_eq!(status(&mut p, &mut dev, t, 1), EpState::Running);
    let data = String::from_utf8(
        get_endpoints(&mut p, &mut dev, t)[0]
            .adaptation_data
            .clone(),
    )
    .unwrap();
    assert!(
        data.ends_with(&format!("group: {at}\n\nv=0\r\ns=Stage mix\r\n")),
        "{data:?}"
    );

    // Another origin announces at its address: conflict, ErrorHalt, nothing moves.
    lock(&core).send_announced(
        3,
        3_000,
        Announced {
            key: "sap other".into(),
            session_id: 4242,
            group: saved(&d).sends[0].group,
            port: SEND_PORT,
        },
    );
    tell(&mut dev, &h);
    assert!(changed(&notified(&mut p, &mut dev), x).contains(&dv::PROP_SEND_STATES));
    assert_eq!(
        send_states(&mut p, &mut dev, x),
        [entry(sf::CONFLICT, 0, 5)]
    );
    assert_eq!(
        full_status(&mut p, &mut dev, t, 1),
        OcaMediaStreamEndpointStatus {
            state: EpState::ErrorHalt,
            error_code: numbers::error_halt::SEND_CONFLICT,
        }
    );
    assert_eq!(destination(&core, 1), at);

    // The person re-picks: a new address, saved, raised, and the send opens there.
    let (new,): (String,) = p
        .call(&mut dev, x, dv::REPICK_SEND_GROUP, &(1u32,))
        .unwrap();
    assert_ne!(new, at);
    assert_eq!(destination(&core, 1), new);
    let s = &saved(&d).sends[0];
    assert_eq!(format!("{}:{}", s.group, s.port), new);
    let r = notified(&mut p, &mut dev);
    assert_eq!(changed(&r, x), [dv::PROP_SEND_STATES]);
    let states = send_states(&mut p, &mut dev, x);
    assert_eq!(
        (states[0].fine, states[0].destination.as_str()),
        (sf::OPENING, new.as_str())
    );
    tell(&mut dev, &h);
    let after = notified(&mut p, &mut dev);
    assert!(changed(&after, t).contains(&mta::PROP_ENDPOINTS));
    assert!(changed(&after, t).contains(&mta::PROP_ENDPOINT_STATUSES));
    assert_eq!(status(&mut p, &mut dev, t, 1), EpState::Connected);
    // Only a send is re-picked.
    let got: Result<(String,), _> = p.call(&mut dev, x, dv::REPICK_SEND_GROUP, &(9u32,));
    assert_eq!(got, Err(OcaStatus::ParameterOutOfRange));
    let got: Result<(String,), _> = p.call(&mut dev, x, dv::REPICK_SEND_GROUP, &());
    assert_eq!(got, Err(OcaStatus::ParameterError));

    // A network that is not wired, Wi-Fi not allowed: needs wired, device state 1.
    lock(&core).send_link(4, 4_000, LinkKind::Wireless);
    tell(&mut dev, &h);
    assert_eq!(send_states(&mut p, &mut dev, x)[0].fine, sf::NEEDS_WIRED);
    assert_eq!(
        device_states(&mut p, &mut dev, x),
        [DeviceStateEntry {
            code: ds::NEEDS_WIRED_NETWORK,
            text: "needs a wired network".into()
        }]
    );
    // Told once.
    notified(&mut p, &mut dev);
    tell(&mut dev, &h);
    assert!(notified(&mut p, &mut dev).is_empty());
}

#[test]
fn a_send_on_a_network_that_is_not_wired_is_flagged_high_latency_when_allowed() {
    use numbers::{send_fine as sf, send_flags as sg};
    let d = Dir::new("send-wifi");
    let rules = SendRules {
        allow_wifi: true,
        ..SendRules::default()
    };
    let core = open_sending_with(&d, rules);
    let (mut dev, t, x, mut p, _) = rig(&core);
    add(
        &mut p,
        &mut dev,
        t,
        &send_ep("Stage mix", &[1]),
        EpState::Running,
    )
    .unwrap();
    {
        let mut c = lock(&core);
        c.send_source(1, 1_000, Some(10));
        c.send_link(1, 1_000, LinkKind::Wireless);
    }
    let s = &send_states(&mut p, &mut dev, x)[0];
    // Opening, high latency on its own clock.
    assert_eq!(
        (s.fine, s.flags),
        (sf::OPENING, sg::HIGH_LATENCY | sg::OWN_CLOCK)
    );
    assert!(device_states(&mut p, &mut dev, x).is_empty());
    // Packets failing to leave.
    let mut r = sent(0, 1);
    r.failed = 3;
    lock(&core).send_report(2, 2_000, 1, r);
    assert_eq!(
        send_states(&mut p, &mut dev, x)[0].flags,
        sg::HIGH_LATENCY | sg::OWN_CLOCK | sg::PACKETS_FAILING
    );
}

#[test]
fn operational_state_follows_device_states() {
    use anyway_control_device::model::oca_device_manager as dm;
    let d = Dir::new("send-operational");
    let core = open_sending(&d);
    let (mut dev, t, _, mut p, h) = rig(&core);
    subscribe(&mut p, &mut dev, DEVICE_MANAGER, CHANGED);
    let normal = OcaDeviceOperationalState {
        generic: OcaDeviceGenericState::NormalOperation,
        details: Vec::new(),
    };
    assert_eq!(operational_state(&mut p, &mut dev), normal);

    // An enabled send and no input device: Fault, code 2.
    add(
        &mut p,
        &mut dev,
        t,
        &send_ep("Stage mix", &[1]),
        EpState::Running,
    )
    .unwrap();
    notified(&mut p, &mut dev);
    tell(&mut dev, &h);
    assert_eq!(
        changed(&notified(&mut p, &mut dev), DEVICE_MANAGER),
        [dm::PROP_OPERATIONAL_STATE]
    );
    assert_eq!(
        operational_state(&mut p, &mut dev),
        OcaDeviceOperationalState {
            generic: OcaDeviceGenericState::Fault,
            details: vec![0, 2],
        }
    );
    // Both at once, in code order.
    lock(&core).send_link(1, 1_000, LinkKind::Wireless);
    tell(&mut dev, &h);
    assert_eq!(
        operational_state(&mut p, &mut dev).details,
        vec![0, 1, 0, 2]
    );
    // None: normal again, raised.
    {
        let mut c = lock(&core);
        c.send_link(2, 2_000, LinkKind::Wired);
        c.send_source(2, 2_000, Some(10));
    }
    notified(&mut p, &mut dev);
    tell(&mut dev, &h);
    assert_eq!(
        changed(&notified(&mut p, &mut dev), DEVICE_MANAGER),
        [dm::PROP_OPERATIONAL_STATE]
    );
    assert_eq!(operational_state(&mut p, &mut dev), normal);

    // A device built on a core already in a device state shows it before any announce.
    lock(&core).send_source(3, 3_000, None);
    let (mut dev2, _, _, mut p2, _) = rig(&core);
    assert_eq!(
        operational_state(&mut p2, &mut dev2),
        OcaDeviceOperationalState {
            generic: OcaDeviceGenericState::Fault,
            details: vec![0, 2],
        }
    );
}

#[test]
fn a_controllers_send_edits_survive_a_restart() {
    let d = Dir::new("send-restart");
    let core = open_sending(&d);
    let (mut dev, t, _, mut p, h) = rig(&core);
    add(
        &mut p,
        &mut dev,
        t,
        &endpoint("Stream A", &[(1, 1)], 0),
        EpState::Running,
    )
    .unwrap();
    add(
        &mut p,
        &mut dev,
        t,
        &send_ep("Stage mix", &[1, 2]),
        EpState::Running,
    )
    .unwrap();
    add(
        &mut p,
        &mut dev,
        t,
        &send_ep("Desk", &[3]),
        EpState::Running,
    )
    .unwrap();
    let () = p
        .call(
            &mut dev,
            t,
            mta::SET_ENDPOINT_USER_LABEL,
            &(2u32, "Front of house".to_string()),
        )
        .unwrap();
    let () = p
        .call(
            &mut dev,
            t,
            mta::SET_ENDPOINT_CHANNEL_MAP,
            &(2u32, OcaMultiMap(vec![(1u16, input(6)), (2, input(5))])),
        )
        .unwrap();
    command(&mut p, &mut dev, t, 3, Command::Stop).unwrap();
    let x = lock(&core).patch().clone();
    let before = get_endpoints(&mut p, &mut dev, t);
    // Subscriptions first, then sends.
    let ids: Vec<(u32, OcaIODirection)> = before
        .iter()
        .map(|e| (e.id_internal, e.direction))
        .collect();
    assert_eq!(
        ids,
        [
            (1, OcaIODirection::Input),
            (2, OcaIODirection::Output),
            (3, OcaIODirection::Output)
        ]
    );
    drop((dev, p, h, core));

    let core = open(&d);
    let (mut dev, t, _, mut p, _) = rig(&core);
    assert_eq!(get_endpoints(&mut p, &mut dev, t), before);
    let after = lock(&core).patch().clone();
    assert_eq!(after.sends, x.sends);
    assert_eq!(after.sends[0].name, "Front of house");
    assert_eq!(after.sends[0].sources, [6, 5]);
    assert!(!after.sends[1].enabled);
    assert_eq!(status(&mut p, &mut dev, t, 3), EpState::NotReady);
}

#[test]
fn send_counters_are_sent_failed_resyncs_and_source_gaps() {
    let d = Dir::new("send-counters");
    let core = open_sending(&d);
    let (mut dev, t, _, mut p, _) = rig(&core);
    add(
        &mut p,
        &mut dev,
        t,
        &send_ep("Stage mix", &[1]),
        EpState::Running,
    )
    .unwrap();
    {
        let mut c = lock(&core);
        c.send_link(1, 1_000, LinkKind::Wired);
        c.send_clock(1, 1_000, PtpState::Following);
        c.send_source(1, 1_000, Some(10));
        let mut r = sent(7, 1);
        r.failed = 1;
        c.send_report(2, 2_000, 1, r);
    }
    let (set,): (OcaCounterSet,) = p
        .call(&mut dev, t, mta::GET_ENDPOINT_COUNTER_SET, &(1u32,))
        .unwrap();
    assert_eq!(set.id, 1u32.to_be_bytes().to_vec());
    let roles: Vec<&str> = set.counters.iter().map(|c| c.role.as_str()).collect();
    assert_eq!(
        roles,
        ["Sent packets", "Failed packets", "Resyncs", "Source gaps"]
    );
    let values: Vec<u64> = set.counters.iter().map(|c| c.value).collect();
    assert_eq!(values, [7, 1, 1, 2]);
    let (c,): (OcaCounter,) = p
        .call(&mut dev, t, mta::GET_ENDPOINT_COUNTER, &(1u32, 1u16))
        .unwrap();
    assert_eq!(c.value, 7);
    let () = p
        .call(&mut dev, t, mta::RESET_ENDPOINT_COUNTER_SET, &(1u32, 0u16))
        .unwrap();
    lock(&core).send_report(3, 3_000, 1, sent(10, 1));
    let (sets,): (OcaMap<u32, OcaCounterSet>,) = p
        .call(&mut dev, t, mta::GET_ENDPOINT_COUNTER_SETS, &())
        .unwrap();
    let values: Vec<u64> = sets.0[0].1.counters.iter().map(|c| c.value).collect();
    assert_eq!(values, [3, 0, 0, 0]);
    // A new open counts from zero again, and the offset of the reset goes with the old open:
    // the counter rises from there and never falls back, also past the old offset.
    lock(&core).send_report(
        4,
        4_000,
        1,
        SendReport {
            died: Some("gone".into()),
            ..sent(10, 1)
        },
    );
    lock(&core).tick(10_000, 10_000);
    let read = |p: &mut Peer, dev: &mut Device| -> u64 {
        let (c,): (OcaCounter,) = p
            .call(dev, t, mta::GET_ENDPOINT_COUNTER, &(1u32, 1u16))
            .unwrap();
        c.value
    };
    let mut last = 0;
    for (now, packets) in [
        (10_001, 2),
        (10_002, 6),
        (10_003, 7),
        (10_004, 8),
        (10_005, 30),
    ] {
        lock(&core).send_report(now, now, 1, sent(packets, 2));
        let v = read(&mut p, &mut dev);
        assert_eq!(v, packets, "at {packets}");
        assert!(v >= last);
        last = v;
    }
    // Not read between the reopen and the climb past the old offset: the same.
    let () = p
        .call(&mut dev, t, mta::RESET_ENDPOINT_COUNTER_SET, &(1u32, 0u16))
        .unwrap();
    lock(&core).send_report(
        10_006,
        10_006,
        1,
        SendReport {
            died: Some("gone".into()),
            ..sent(30, 2)
        },
    );
    lock(&core).tick(20_000, 20_000);
    lock(&core).send_report(20_001, 20_001, 1, sent(45, 3));
    assert_eq!(read(&mut p, &mut dev), 45);
}

#[test]
fn a_send_edit_that_cannot_be_saved_answers_device_error() {
    let d = Dir::new("send-not-saved");
    let core = open_sending(&d);
    let (mut dev, t, x, mut p, _) = rig(&core);
    add(
        &mut p,
        &mut dev,
        t,
        &send_ep("Stage mix", &[1]),
        EpState::Running,
    )
    .unwrap();
    let before = lock(&core).patch().clone();
    d.break_it();
    assert_eq!(
        add(
            &mut p,
            &mut dev,
            t,
            &send_ep("Desk", &[2]),
            EpState::Running
        ),
        Err(OcaStatus::DeviceError)
    );
    assert_eq!(
        command(&mut p, &mut dev, t, 1, Command::Stop),
        Err(OcaStatus::DeviceError)
    );
    let label: Result<(), _> = p.call(
        &mut dev,
        t,
        mta::SET_ENDPOINT_USER_LABEL,
        &(1u32, "Other".to_string()),
    );
    assert_eq!(label, Err(OcaStatus::DeviceError));
    let map: Result<(), _> = p.call(
        &mut dev,
        t,
        mta::SET_ENDPOINT_CHANNEL_MAP,
        &(1u32, OcaMultiMap(vec![(1u16, input(2))])),
    );
    assert_eq!(map, Err(OcaStatus::DeviceError));
    let repick: Result<(String,), _> = p.call(&mut dev, x, dv::REPICK_SEND_GROUP, &(1u32,));
    assert_eq!(repick, Err(OcaStatus::DeviceError));
    let deleted: Result<(), _> = p.call(&mut dev, t, mta::DELETE_ENDPOINT, &(1u32,));
    assert_eq!(deleted, Err(OcaStatus::DeviceError));
    assert_eq!(*lock(&core).patch(), before);
}

#[test]
fn renaming_the_device_leaves_the_send_name() {
    let d = Dir::new("send-device-name");
    let core = open_sending(&d);
    let (mut dev, t, _, mut p, _) = rig(&core);
    add(
        &mut p,
        &mut dev,
        t,
        &send_ep("Stage mix", &[1]),
        EpState::Running,
    )
    .unwrap();
    let () = p
        .call(
            &mut dev,
            DEVICE_MANAGER,
            SET_DEVICE_NAME,
            &("Stage left".to_string(),),
        )
        .unwrap();
    assert_eq!(saved(&d).name, "Stage left");
    assert_eq!(saved(&d).sends[0].name, "Stage mix");
    assert_eq!(
        get_endpoints(&mut p, &mut dev, t)[0].user_label,
        "Stage mix"
    );
}

#[test]
fn every_provisional_rule_is_listed_in_the_documentation() {
    let doc = include_str!("../../../../docs/aes70.md");
    let listed = &doc[doc.find("## Provisional").expect("a Provisional section")..];
    for rule in PROVISIONAL {
        assert!(listed.contains(&format!("- {rule}\n")), "{rule}");
    }
}

#[test]
fn a_repick_raises_the_send_states_at_once_and_each_change_once() {
    let d = Dir::new("send-repick-once");
    let core = open_sending(&d);
    let (mut dev, t, x, mut p, h) = rig(&core);
    add(
        &mut p,
        &mut dev,
        t,
        &send_ep("Stage mix", &[1]),
        EpState::Running,
    )
    .unwrap();
    subscribe(&mut p, &mut dev, t, CHANGED);
    subscribe(&mut p, &mut dev, x, CHANGED);
    tell(&mut dev, &h);
    notified(&mut p, &mut dev);

    let (new,): (String,) = p
        .call(&mut dev, x, dv::REPICK_SEND_GROUP, &(1u32,))
        .unwrap();
    // The core has the re-pick's notices: the engine's pass wakes the announcer for them.
    assert!(lock(&core).has_notices());
    let at_once = notified(&mut p, &mut dev);
    assert_eq!(changed(&at_once, x), [dv::PROP_SEND_STATES]);
    // What the announce raises: the endpoints, once, with the new address; the send states
    // not again.
    tell(&mut dev, &h);
    let all = notified(&mut p, &mut dev);
    let on_t: Vec<_> = changed(&all, t)
        .into_iter()
        .filter(|id| *id == mta::PROP_ENDPOINTS)
        .collect();
    assert_eq!(on_t, [mta::PROP_ENDPOINTS]);
    assert!(changed(&all, x).is_empty(), "{:?}", changed(&all, x));
    let data = String::from_utf8(
        get_endpoints(&mut p, &mut dev, t)[0]
            .adaptation_data
            .clone(),
    )
    .unwrap();
    assert!(data.contains(&format!("group: {new}\n")), "{data:?}");
    tell(&mut dev, &h);
    assert!(notified(&mut p, &mut dev).is_empty());
    // A refused re-pick changes nothing and leaves no notice.
    let got: Result<(String,), _> = p.call(&mut dev, x, dv::REPICK_SEND_GROUP, &(9u32,));
    assert_eq!(got, Err(OcaStatus::ParameterOutOfRange));
    assert!(!lock(&core).has_notices());
}

/// GetCounters (AnywayRouteSubscriptions 3.6) is withdrawn with its class: the transport's
/// counter sets carry each endpoint's lost, late, gaps and resyncs, and the receive counts
/// since receiving and since the start stay the core's own (`Core::counters`), not on the face.
#[test]
fn the_cores_counters_are_each_subscriptions_counts_since_receiving_and_since_start() {
    let d = Dir::new("counters-core");
    let core = open(&d);
    let sample = |packets: u64, lost: u64| crate::dropouts::Sample {
        session: 1,
        packets,
        lost,
        feed: 1,
        resyncs: 1,
        margin_ms: Some(2.0),
        reach_frames: 32,
        rate: 48_000,
        packet_frames: 48,
        ..Default::default()
    };
    {
        let mut c = lock(&core);
        let s = stream("Stream A");
        c.add(1, 1_000, sub(1, "Stream A", &[(1, 1)], Some(s.to_sdp())))
            .unwrap();
        c.add(1, 1_000, sub(2, "Stream B", &[(2, 1)], None))
            .unwrap();
        c.sample(2, 2_000, 1, &sample(10, 0));
        let heard = Report {
            joined: true,
            packet_age_ms: Some(1),
            playing: true,
            ..report([0; 4])
        };
        c.report(2, 2_000, 1, heard);
        c.sample(3, 3_000, 1, &sample(110, 4));
    }
    let c = lock(&core);
    let a = c.counters(1).expect("sampled");
    assert_eq!(a.receiving_since_unix_ms, Some(2_000));
    assert_eq!(
        (
            a.since_start.received,
            a.since_start.lost,
            a.since_start.resyncs
        ),
        (110, 4, 1)
    );
    assert_eq!(
        (a.since_receiving.received, a.since_receiving.lost),
        (100, 4)
    );
    // One never sampled reads all zero.
    assert_eq!(c.counters(2).unwrap_or_default(), Default::default());
}

#[test]
fn the_clock_is_read_and_raised_when_more_than_its_measured_values_change() {
    use crate::network::{ClockQuality, ClockRole, ClockState, Timestamping};
    use numbers::clock_known as k;
    let d = Dir::new("clock");
    let core = open(&d);
    let (mut dev, _, x, mut p, h) = rig(&core);
    subscribe(&mut p, &mut dev, x, CHANGED);
    tell(&mut dev, &h);
    notified(&mut p, &mut dev);
    let get = |p: &mut Peer, dev: &mut Device| -> DeviceClockEntry {
        let (c,): (DeviceClockEntry,) = p.call(dev, x, dv::GET_CLOCK, &()).unwrap();
        c
    };
    // No clock in domain 0; the settings an engine announces until its clock says its own.
    assert_eq!(
        get(&mut p, &mut dev),
        DeviceClockEntry {
            clock: ClockEntry::default(),
            priority1: host::ENGINE_PRIORITY1,
            priority2: host::ENGINE_PRIORITY2,
            never_lead: false,
        }
    );

    let following = ClockState {
        domain: 0,
        role: ClockRole::Following,
        locked: true,
        leader: Some("00-1D-C1-FF-FE-12-34-56".into()),
        leader_quality: Some(ClockQuality {
            priority1: 128,
            class: 6,
            accuracy: 0x21,
            variance: 0x4e5d,
        }),
        own_identity: Some("02-00-00-FF-FE-00-00-01".into()),
        jitter_ns: Some(812),
        timestamping: Some(Timestamping::Software),
        ..ClockState::none(0)
    };
    lock(&core).set_clock(following.clone());
    tell(&mut dev, &h);
    let all = notified(&mut p, &mut dev);
    assert_eq!(changed(&all, x), [dv::PROP_CLOCK]);
    let want = ClockEntry {
        domain: 0,
        role: numbers::clock_role::FOLLOWING,
        locked: true,
        known: k::LEADER_IDENTITY
            | k::LEADER_QUALITY
            | k::OWN_IDENTITY
            | k::JITTER
            | k::TIMESTAMPING,
        leader_identity: "00-1D-C1-FF-FE-12-34-56".into(),
        leader_priority1: 128,
        leader_class: 6,
        leader_accuracy: 0x21,
        leader_variance: 0x4e5d,
        own_identity: "02-00-00-FF-FE-00-00-01".into(),
        jitter_ns: 812,
        timestamping: 1,
        ..ClockEntry::default()
    };
    let got = get(&mut p, &mut dev);
    assert_eq!(got.clock, want);
    let r: DeviceClockEntry = raised(&all, x, dv::PROP_CLOCK);
    assert_eq!(r, got);

    // A new jitter is read, not raised; losing the lock is raised.
    lock(&core).set_clock(ClockState {
        jitter_ns: Some(1_500),
        ..following.clone()
    });
    tell(&mut dev, &h);
    assert!(changed(&notified(&mut p, &mut dev), x).is_empty());
    assert_eq!(get(&mut p, &mut dev).clock.jitter_ns, 1_500);
    lock(&core).set_clock(ClockState {
        locked: false,
        jitter_ns: None,
        ..following
    });
    tell(&mut dev, &h);
    assert_eq!(changed(&notified(&mut p, &mut dev), x), [dv::PROP_CLOCK]);
    let c = get(&mut p, &mut dev).clock;
    assert!(!c.locked && c.known & k::JITTER == 0 && c.jitter_ns == 0);
}

#[test]
fn alerts_health_clock_history_and_events_are_read_and_raised() {
    let d = Dir::new("health");
    let core = open(&d);
    let (mut dev, _, _, mut p, h) = rig(&core);
    let e = engine_ono(&h);
    subscribe(&mut p, &mut dev, e, CHANGED);
    subscribe(&mut p, &mut dev, e, en::EVENT_EVENT_ADDED);
    tell(&mut dev, &h);
    notified(&mut p, &mut dev);

    lock(&core)
        .add(1, 1_000, sub(1, "Stream A", &[(1, 1)], None))
        .unwrap();
    tell(&mut dev, &h);
    let all = notified(&mut p, &mut dev);
    let events: Vec<EventEntry> = events_of(&all, e, en::EVENT_EVENT_ADDED);
    assert_eq!(events.len(), 1, "{events:?}");
    assert_eq!(
        (events[0].version, events[0].kind, events[0].endpoint),
        (crate::event_log::EVENT_LOG_VERSION, 3, 1)
    );
    // Made by the engine's own code, not a session: the device itself.
    assert_eq!(events[0].source, SourceEntry::default());
    assert_eq!(events[0].text, "subscription \"Stream A\": added");

    // Missing from the start: silence after 5 s, raised as the Alerts property.
    for s in 0..=6u64 {
        lock(&core).tick(s * 1000, 2_000 + s * 1000);
    }
    tell(&mut dev, &h);
    let all = notified(&mut p, &mut dev);
    assert!(changed(&all, e).contains(&en::PROP_ALERTS));
    let (alerts,): (Vec<AlertEntry>,) = p.call(&mut dev, e, en::GET_ALERTS, &()).unwrap();
    assert_eq!(alerts.len(), 1);
    assert_eq!(
        (alerts[0].kind, alerts[0].level, alerts[0].endpoint),
        (3, 2, 1)
    );
    assert_eq!(alerts[0].text, "silence: no packets");
    let r: Vec<AlertEntry> = raised(&all, e, en::PROP_ALERTS);
    assert_eq!(r, alerts);

    let (health,): (HealthEntry,) = p.call(&mut dev, e, en::GET_HEALTH, &()).unwrap();
    assert_eq!(health.links.len(), 1);
    assert_eq!(health.links[0].endpoint, 1);
    assert_eq!(health.links[0].grade, 3, "fail");
    assert_eq!(health.links[0].missing_total, 1);
    assert_eq!(health.known, 0, "no clock: nothing known");

    let (points,): (Vec<ClockPointEntry>,) = p
        .call(&mut dev, e, en::GET_CLOCK_HISTORY, &(3u16,))
        .unwrap();
    assert_eq!(points.len(), 3);
    assert!(ms(&points[0].time) > ms(&points[1].time), "newest first");

    let (total, generation, log): Paged<EventEntry> =
        p.call(&mut dev, e, en::GET_EVENTS, &(0u32, 10u16)).unwrap();
    let kinds: Vec<u16> = log.iter().map(|e| e.kind).collect();
    assert_eq!(
        kinds,
        [5, 3, 1],
        "alert raised, route added, engine started"
    );
    assert_eq!(total, 3);
    // The generation is the newest event's sequence number.
    assert_eq!(u64::from(generation), log[0].seq);
}

/// An edit over AES70 is made by the session: its history line and its event carry the
/// session's source (its principal, name and way in); the engine's own doing is the device's.
#[test]
fn an_edit_over_aes70_records_the_sessions_source_in_the_history_and_the_event() {
    let d = Dir::new("source");
    let core = open(&d);
    let (mut dev, t, x, _, h) = rig(&core);
    let e = engine_ono(&h);
    let grant = Grant::new(
        Principal::anonymous().with_name("tester"),
        Role::Operator,
        Via::Tcp,
    );
    let mut p = Peer::connect_as(&mut dev, grant);
    subscribe(&mut p, &mut dev, x, dv::EVENT_HISTORY_ADDED);
    subscribe(&mut p, &mut dev, e, en::EVENT_EVENT_ADDED);
    tell(&mut dev, &h);
    notified(&mut p, &mut dev);

    add(
        &mut p,
        &mut dev,
        t,
        &endpoint("Stream A", &[(1, 1)], 0),
        EpState::Running,
    )
    .unwrap();
    tell(&mut dev, &h);
    let all = notified(&mut p, &mut dev);
    let tester = SourceEntry {
        kind: numbers::source_kind::ANONYMOUS,
        principal: String::new(),
        name: "tester".into(),
        via: numbers::via::TCP,
        peer: String::new(),
    };
    let events: Vec<EventEntry> = events_of(&all, e, en::EVENT_EVENT_ADDED);
    assert_eq!(events.len(), 1, "{events:?}");
    assert_eq!(events[0].text, "subscription \"Stream A\": added");
    assert_eq!(events[0].source, tester);
    let lines: Vec<HistoryEntry> = events_of(&all, x, dv::EVENT_HISTORY_ADDED);
    let added: Vec<&HistoryEntry> = lines.iter().filter(|l| l.endpoint == 1).collect();
    assert!(!added.is_empty(), "{lines:?}");
    // The event goes to every subscriber alike, a viewer too: it says the kind and the way
    // in, not who. An operator reads the line again for that.
    let unnamed = SourceEntry {
        name: String::new(),
        ..tester.clone()
    };
    assert!(added.iter().all(|l| l.source == unnamed), "{added:?}");
    let (read,): (Vec<HistoryEntry>,) = p.call(&mut dev, x, dv::GET_HISTORY, &(8u16,)).unwrap();
    let read: Vec<&HistoryEntry> = read.iter().filter(|l| l.endpoint == 1).collect();
    assert!(!read.is_empty());
    assert!(read.iter().all(|l| l.source == tester), "{read:?}");
    // The core's own ring says the same.
    let ring = lock(&core).history().newest(1);
    assert_eq!(ring[0].source.name, "tester");

    // The engine's own change after it is the device's.
    lock(&core).set_label(3, 3_000, 1, "Stage".into()).unwrap();
    tell(&mut dev, &h);
    let all = notified(&mut p, &mut dev);
    let events: Vec<EventEntry> = events_of(&all, e, en::EVENT_EVENT_ADDED);
    assert!(!events.is_empty());
    assert!(events.iter().all(|e| e.source == SourceEntry::default()));
    let lines: Vec<HistoryEntry> = events_of(&all, x, dv::EVENT_HISTORY_ADDED);
    assert!(lines.iter().all(|l| l.source == SourceEntry::default()));

    // A viewer is refused before the core is asked, and nothing is said.
    let mut viewer = Peer::connect_as(
        &mut dev,
        Grant::new(Principal::anonymous(), Role::Viewer, Via::Tcp),
    );
    let before = lock(&core).patch().clone();
    assert_eq!(
        add(
            &mut viewer,
            &mut dev,
            t,
            &endpoint("Stream B", &[(1, 2)], 0),
            EpState::Running,
        ),
        Err(OcaStatus::PermissionDenied)
    );
    assert_eq!(*lock(&core).patch(), before);
    assert!(!lock(&core).has_notices());
}

// From the old host tests: the engine as the face's host.

#[test]
fn anyway_routes_engine_reads_nothing_of_a_sends_adaptation_data_but_a_unicast_address() {
    let d = Dir::new("engine-ignores");
    let core = open_sending(&d);
    let (mut dev, t, _, mut p, _) = rig(&core);
    let with_data = |name: &str, data: &str| OcaMediaStreamEndpoint {
        adaptation_data: data.as_bytes().to_vec(),
        ..send_ep(name, &[1, 2])
    };
    // Text of another format: not read, not refused, as before.
    add(
        &mut p,
        &mut dev,
        t,
        &with_data("Desk", "not the format"),
        EpState::Running,
    )
    .unwrap();
    // A group, port and session id asked of a multicast send, even ones a send may not use:
    // the engine's to pick, not refused.
    let asked = "anyway-route-send 1\nname: D\ngroup: 224.0.1.129\nport: 319\nsession: 0\n";
    add(
        &mut p,
        &mut dev,
        t,
        &with_data("Booth", asked),
        EpState::Running,
    )
    .unwrap();
    let sends = lock(&core).patch().sends.clone();
    assert_eq!(sends.len(), 2);
    assert!(sends.iter().all(|s| s.port == SEND_PORT
        && s.group.is_multicast()
        && s.group != Ipv4Addr::new(224, 0, 1, 129)));
    // A unicast address that is not the session's own: refused, whatever the role.
    assert_eq!(
        add(
            &mut p,
            &mut dev,
            t,
            &with_data("Other", "anyway-route-send 1\nname: O\ngroup: 192.0.2.1\n"),
            EpState::Running,
        ),
        Err(OcaStatus::PermissionDenied)
    );
    assert_eq!(lock(&core).patch().sends.len(), 2);
}

#[test]
fn what_get_endpoint_answers_for_a_send_can_be_given_back_as_it_is() {
    let d = Dir::new("send-round-trip");
    let core = open_sending(&d);
    let (mut dev, t, _, mut p, _) = rig(&core);
    let first = add(
        &mut p,
        &mut dev,
        t,
        &send_ep("Desk", &[1, 2]),
        EpState::Running,
    )
    .unwrap();
    let mut again = first.clone();
    again.user_label = "Desk 2".into();
    let second = add(&mut p, &mut dev, t, &again, EpState::Running).unwrap();
    assert_eq!(second.user_label, "Desk 2");
    // The engine picks its own address: the data given back is not read.
    let file = saved(&d);
    assert_eq!(file.sends.len(), 2);
    assert_ne!(file.sends[0].group, file.sends[1].group);
}

#[test]
fn the_engines_own_objects_lock_and_the_managers_and_the_root_block_do_not() {
    // A controller cannot lock the whole device out of a running engine (the face's default,
    // lock_everything off); the engine's own objects lock as any object does.
    let d = Dir::new("lock");
    let core = open(&d);
    let (mut dev, t, x, mut p, h) = rig(&core);
    let e = engine_ono(&h);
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
    for ono in [x, e] {
        let (lockable,): (bool,) = p.call(&mut dev, ono, oca_root::GET_LOCKABLE, &()).unwrap();
        assert!(lockable, "{ono}");
    }
    let r: Result<(), _> = p.call(&mut dev, t, oca_root::SET_LOCK_NO_WRITE, &());
    assert_eq!(r, Ok(()));
}

/// The alerts of `kind` GetAlerts answers now; GetAlertDetails says the same by numbers.
fn alerts_of(p: &mut Peer, dev: &mut Device, e: u32, kind: AlertKind) -> Vec<AlertEntry> {
    use anyway_control_face::wire::AlertDetailsEntry;
    let (alerts,): (Vec<AlertEntry>,) = p.call(dev, e, en::GET_ALERTS, &()).unwrap();
    let all: Result<(u32, u32, Vec<AlertDetailsEntry>), _> =
        p.call(dev, e, en::GET_ALERT_DETAILS, &(0u32, 16u16));
    let (total, _, details) = all.unwrap();
    assert_eq!(total as usize, alerts.len());
    for (a, d) in alerts.iter().zip(&details) {
        assert_eq!((a.seq, &a.text), (d.seq, &d.text));
        // The English puts some names in quotation marks.
        let text = a.text.replace('"', "");
        let mut rest = text.as_str();
        for part in &d.parts {
            let detail = |d: &DetailEntry| crate::words::Detail {
                slot: d.slot,
                kind: d.kind,
                number: d.number,
                text: d.text.clone(),
            };
            let said = crate::words::Said {
                message: part.message,
                details: part.details.iter().map(detail).collect(),
            };
            let english = said.english().expect("a number of the table's");
            let english = english.replace('"', "");
            let at = rest.find(&english);
            let at = at.unwrap_or_else(|| panic!("{english:?} is not in {:?}", a.text));
            rest = &rest[at + english.len()..];
        }
    }
    alerts
        .into_iter()
        .filter(|a| a.kind == kind.number())
        .collect()
}

/// A device's address changed and nothing tells that it is the same one: the alert says who sends,
/// never that no packets come, and pointing the subscription at its name again (one press) plays it.
/// With its device ID found at the new address it plays by itself.
#[test]
fn a_device_at_another_address_is_played_by_its_id_or_by_a_person() {
    use crate::resolve::{Fine, Heard};
    for known in [false, true] {
        let d = Dir::new("moved");
        let core = open(&d);
        let mut c = lock(&core);
        let at = |n: u8| Ipv4Addr::new(192, 0, 2, n);
        let at_host = at;
        let found = |n: u8| crate::network::FoundEngine {
            addresses: Vec::new(),
            name: "Engine".into(),
            ws_url: String::new(),
            address: format!("192.0.2.{n}:65000"),
            aid: [7; 16],
            caps: 0,
        };
        let seen = |n: u8| Sighting {
            keywords: None,
            stream: StreamInfo {
                origin: at(n),
                source: Some(at(n)),
                ..stream("Pulpit")
            },
            key: format!("sap 192.0.2.{n} 7"),
            heard_from: Some(at(n)),
            second: None,
            addresses: Vec::new(),
        };
        // Host `n` sends for `secs`, from `ms` on.
        let on_air = |c: &mut Core, ms: u64, secs: u64, n: u8| {
            let mut last = None;
            for now in (ms..ms + secs * 1_000).step_by(100) {
                let plays = c.resolver_takes(1).contains(&Some(at(n)));
                last = if plays { Some(now) } else { last };
                let mut r = Report {
                    joined: true,
                    playing: plays,
                    packet_age_ms: last.map(|t| now - t),
                    ..report([0; 4])
                };
                r.look.number = now;
                r.look.paths[0] = vec![Heard {
                    from: at(n),
                    packets: 100,
                    ssrc: 1,
                    sequence: now as u16,
                    timestamp: now as u32 * 48,
                }];
                c.report(now, now, 1, r);
                c.tick(now, now);
                c.take_actions();
            }
            c.state(1).unwrap().fine
        };
        c.add(1, 1, sub(1, "Pulpit", &[(1, 1), (2, 2)], None))
            .unwrap();
        c.set_engines(1, if known { vec![found(1)] } else { Vec::new() });
        c.found(1, 1, seen(1));
        assert_eq!(on_air(&mut c, 100, 5, 1), Fine::Receiving);
        c.found(6_000, 6_000, seen(2));
        c.set_engines(6_000, if known { vec![found(2)] } else { Vec::new() });
        let fine = on_air(&mut c, 6_000, 30, 2);
        let alerts = c.health().alerts();
        let of = |kind: AlertKind| alerts.iter().find(|a| a.kind == kind);
        if known {
            assert_eq!(fine, Fine::Receiving);
            assert!(of(AlertKind::AddressTaken).is_none() && of(AlertKind::UnitReplaced).is_none());
            // Another session there, and its device found elsewhere: said, and it plays on. A
            // description from there changes over, and leaves the patch's stream as it is; the
            // name alone says that what plays is right.
            let mut ms = 40_000;
            let mut session = 7;
            for (right, group) in [(true, None), (false, None), (false, Some([239, 9, 9, 9]))] {
                session += 1;
                c.set_engines(ms, vec![found(2)]);
                on_air(&mut c, ms, 2, 2);
                let mut renewed = seen(2);
                renewed.key = format!("sap 192.0.2.2 {session}");
                renewed.stream.session_id = session;
                c.found(ms + 2_000, ms + 2_000, renewed.clone());
                on_air(&mut c, ms + 2_000, 2, 2);
                c.set_engines(ms + 4_000, vec![found(3)]);
                assert_eq!(on_air(&mut c, ms + 4_000, 2, 2), Fine::Receiving);
                let of = |c: &Core| {
                    let mut all = c.health().alerts().iter();
                    all.find(|a| a.kind == AlertKind::MayBeAnother)
                        .map(|a| a.text.clone())
                };
                assert_eq!(of(&c).as_deref(), Some("another device may be playing: Pulpit plays from 192.0.2.2 as a new session: another device may have that address now, or its own has two addresses and started again. Its device is found at 192.0.2.3"));
                let at = ms + 6_000;
                let was = c.patch().get(1).unwrap().paths.clone();
                let sdp = StreamInfo {
                    origin: at_host(3),
                    source: Some(at_host(3)),
                    destination: group.map_or(renewed.stream.destination, Ipv4Addr::from),
                    ..renewed.stream
                };
                let sdp = (!right).then(|| sdp.to_sdp());
                c.set_source(at, at, 1, "Pulpit".into(), sdp).unwrap();
                assert_eq!(c.patch().get(1).unwrap().paths, was);
                let fine = on_air(&mut c, at + 100, 5, 2);
                // To another group it is an ordinary change: the name is followed, as anybody announces it.
                assert_eq!(fine == Fine::Receiving, right || group.is_some());
                assert_eq!(of(&c), None);
                ms += 20_000;
            }
            continue;
        }
        assert_eq!(fine, Fine::Missing);
        assert!(of(AlertKind::Silence).is_none(), "packets come");
        let text = of(AlertKind::AddressTaken).unwrap().text.clone();
        assert!(text.contains("192.0.2.2, which sends"), "{text}");
        assert!(text.ends_with(crate::health::ROUTE_AGAIN), "{text}");
        c.set_source(40_000, 40_000, 1, "Pulpit".into(), None)
            .unwrap();
        assert_eq!(on_air(&mut c, 40_100, 5, 2), Fine::Receiving);
        assert!(!c.state(1).unwrap().flags.unit_replaced);
    }
}

/// A person accepted the one that stands in, and the one announced sends again: alert 24 gives its
/// address, a description from there changes over, and the same press leads back.
#[test]
fn two_that_send_are_named_and_a_press_changes_over_and_back() {
    use crate::health::ALSO_SENDING;
    use crate::resolve::Heard;
    let d = Dir::new("beside");
    let core = open(&d);
    let mut c = lock(&core);
    let at = |n: u8| Ipv4Addr::new(192, 0, 2, n);
    let from = |n: u8| StreamInfo {
        origin: at(n),
        source: None, // a source filter would admit no other
        ..stream("Pulpit")
    };
    let mut last = None;
    let mut on_air = |c: &mut Core, ms: u64, secs: u64, all: &[u8]| {
        for now in (ms..ms + secs * 1_000).step_by(100) {
            let plays = |n: &u8| c.resolver_takes(1).contains(&Some(at(*n)));
            let playing = all.iter().any(plays);
            last = if playing { Some(now) } else { last };
            let mut r = Report {
                joined: true,
                playing,
                packet_age_ms: last.map(|t| now - t),
                ..report([0; 4])
            };
            r.look.number = now;
            r.look.paths[0] = (all.iter())
                .map(|n| Heard {
                    from: at(*n),
                    packets: 100,
                    ssrc: u32::from(*n),
                    sequence: now as u16,
                    timestamp: now as u32 * 48,
                })
                .collect();
            c.report(now, now, 1, r);
            c.tick(now, now);
            c.take_actions();
        }
        c.resolver_takes(1)[0]
    };
    let told = |c: &Core| {
        let mut all = c.health().alerts().iter();
        let a = all.find(|a| a.kind == AlertKind::UnitReplaced)?;
        Some(a.text.rsplit_once(ALSO_SENDING)?.1.to_string())
    };
    c.add(1, 1, sub(1, "Pulpit", &[(1, 1), (2, 2)], None))
        .unwrap();
    c.found(
        1,
        1,
        Sighting {
            keywords: None,
            stream: from(1),
            key: "sap 192.0.2.1 7".into(),
            heard_from: Some(at(1)),
            second: None,
            addresses: Vec::new(),
        },
    );
    assert_eq!(on_air(&mut c, 100, 5, &[1]), Some(at(1)));
    on_air(&mut c, 5_100, 3, &[]);
    on_air(&mut c, 8_100, 1, &[4]);
    c.set_source(10_000, 10_000, 1, "Pulpit".into(), None)
        .unwrap();
    assert_eq!(on_air(&mut c, 10_100, 5, &[4]), Some(at(4)));
    assert_eq!(told(&c), None);
    let mut ms = 16_000;
    assert_eq!(on_air(&mut c, ms, 10, &[1, 4]), Some(at(4)));
    assert_eq!(told(&c).as_deref(), Some("192.0.2.1"));
    c.set_source(
        ms + 10_000,
        ms + 10_000,
        1,
        "Pulpit".into(),
        Some(from(1).to_sdp()),
    )
    .unwrap();
    ms += 10_100;
    assert_eq!(on_air(&mut c, ms, 10, &[1, 4]), Some(at(1)));
    assert_eq!(told(&c), None);
    // Accepted once more while the announced one is silent; then that one plays, and back again.
    on_air(&mut c, ms + 10_000, 3, &[]);
    on_air(&mut c, ms + 13_000, 1, &[4]);
    ms += 14_000;
    c.set_source(ms, ms, 1, "Pulpit".into(), None).unwrap();
    assert_eq!(on_air(&mut c, ms + 100, 3, &[4]), Some(at(4)));
    assert_eq!(on_air(&mut c, ms + 3_100, 4, &[1]), Some(at(1)));
    assert_eq!(on_air(&mut c, ms + 7_100, 4, &[1, 4]), Some(at(1)));
    assert_eq!(told(&c).as_deref(), Some("192.0.2.4"));
    ms += 11_100;
    c.set_source(ms, ms, 1, "Pulpit".into(), Some(from(4).to_sdp()))
        .unwrap();
    assert_eq!(on_air(&mut c, ms + 100, 10, &[1, 4]), Some(at(4)));
    assert_eq!(told(&c), None);
}

/// A device renamed in place is silent until a person takes its new name into the subscription:
/// one press, one save, the map kept. When another name has come to the address meanwhile, the
/// one the person saw is waited for, and nobody is played.
#[test]
fn a_renamed_device_is_taken_over_by_the_name_a_person_saw() {
    use crate::resolve::{Action, Fine};
    for gone in [false, true] {
        let d = Dir::new("renamed");
        let core = open(&d);
        let named = |name: &str, session| StreamInfo {
            session_id: session,
            ..stream(name)
        };
        let seen = |s: &StreamInfo| Sighting {
            keywords: None,
            stream: s.clone(),
            key: format!("sap {}", s.session_id),
            heard_from: Some(s.origin),
            second: None,
            addresses: Vec::new(),
        };
        let mut number = 0;
        let mut on_air = |c: &mut Core, ms: u64| {
            for ms in [ms, ms + 100] {
                number += 1;
                let mut r = Report {
                    joined: true,
                    ..report([0; 4])
                };
                r.look.number = number;
                r.look.paths[0] = vec![crate::resolve::Heard {
                    from: stream("").origin,
                    packets: 100,
                    ssrc: 1,
                    sequence: number as u16,
                    timestamp: number as u32 * 48,
                }];
                let acts = c.take_actions();
                let takes = |a: &Action| matches!(a, Action::Join { listen: false, .. });
                r.playing = acts.iter().any(takes);
                r.packet_age_ms = r.playing.then_some(0);
                c.report(ms, ms, 1, r);
            }
            c.state(1).unwrap().fine
        };
        let mut c = lock(&core);
        c.add(1, 1, sub(1, "Pulpit", &[(1, 1), (2, 2)], None))
            .unwrap();
        c.found(1, 1, seen(&named("Pulpit", 7)));
        assert_eq!(on_air(&mut c, 100), Fine::Receiving);
        // The same session under another name.
        let vox = named("Vox 3", 7);
        c.found(1_000, 1_000, seen(&vox));
        let state = c.state(1).unwrap();
        assert_eq!(state.taken.as_deref(), Some("Vox 3"));
        assert_eq!(state.renamed, Some(crate::resolve::Renamed::SameSession));
        let text = c.health().alerts().last().unwrap().text.clone();
        assert!(text.ends_with(crate::health::SAME_DEVICE), "{text}");
        if gone {
            c.lost(1_500, 1_500, "sap 7");
            c.found(1_500, 1_500, seen(&named("Drums", 8)));
        }
        let before = c.patch().get(1).unwrap().clone();
        c.set_source(2_000, 2_000, 1, "Vox 3".into(), None).unwrap();
        let after = saved(&d).get(1).unwrap().clone();
        assert_eq!((&after.map, after.name.as_str()), (&before.map, "Vox 3"));
        assert_eq!(after.follow, Some(Follow::Name));
        let fine = on_air(&mut c, 2_100);
        let state = c.state(1).unwrap();
        if gone {
            assert_eq!(fine, Fine::Missing);
        } else {
            assert_eq!((fine, &state.taken), (Fine::Receiving, &None));
        }
    }
}

/// The resolver's rules 20 and 22 as a controller sees them: the alert that names both devices,
/// the flag and the alert of a unit replaced, and a person's acceptance.
#[test]
fn an_address_taken_and_a_unit_replaced_are_told_and_a_unit_is_accepted() {
    let d = Dir::new("whose");
    let core = open(&d);
    let (mut dev, t, x, mut p, h) = rig(&core);
    let e = engine_ono(&h);
    let from = |name: &str, n: u8, session: u64| StreamInfo {
        origin: Ipv4Addr::new(192, 0, 2, n),
        session_id: session,
        ..stream(name)
    };
    let sighted = |s: &StreamInfo| Sighting {
        keywords: None,
        stream: s.clone(),
        key: format!("sap {} {}", s.origin, s.session_id),
        heard_from: Some(s.origin),
        second: None,
        addresses: Vec::new(),
    };
    let playing = || Report {
        joined: true,
        packet_age_ms: Some(0),
        playing: true,
        ..report([0; 4])
    };
    // Host `n` is heard, and played.
    let mut number = 0;
    let mut hears = |c: &mut Core, ms: u64, n: u8| {
        number += 1;
        let mut heard = Report {
            joined: true,
            ..report([0; 4])
        };
        heard.look.number = number;
        heard.look.paths[0] = vec![crate::resolve::Heard {
            from: Ipv4Addr::new(192, 0, 2, n),
            packets: 100,
            ssrc: 1,
            sequence: 1,
            timestamp: 48,
        }];
        c.report(ms, ms, 1, heard);
        c.report(ms + 1, ms + 1, 1, playing());
    };
    let silent = || Report {
        joined: true,
        packet_age_ms: Some(2_500),
        ..report([0; 4])
    };
    let of = |p: &mut Peer, dev: &mut Device| -> StateEntry {
        let (states,): (Vec<StateEntry>,) = p.call(dev, x, dv::GET_STATES, &()).unwrap();
        states.into_iter().next().unwrap()
    };
    let replaced =
        |s: &StateEntry| s.flags & anyway_control_face::numbers::flags::UNIT_REPLACED != 0;
    use crate::nmos::monitor::Reader;
    use anyway_control_nmos::ncp::monitor::Reading;
    // The first Receiver's connection and stream, as the NMOS status monitors have them.
    let monitored = |ms: u64| {
        let settings = crate::nmos::NodeSettings {
            address: "192.0.2.10".parse().unwrap(),
            port: 3212,
            hostname: None,
            interfaces: vec![],
            own_clock: false,
            aes70_tcp: None,
            aes70_ws: None,
            connection_api: true,
            ncp: true,
            second_address: None,
        };
        let now = std::time::Duration::from_millis(ms);
        let mut c = lock(&core);
        c.tick(ms, ms);
        let all = Reader::default().read(&c, &settings, &[], now, &|_, _| (1, None));
        (all[0].2.connection.clone(), all[0].2.stream.clone())
    };
    {
        let mut c = lock(&core);
        c.add(1, 1, sub(1, "Pulpit", &[(1, 1)], None)).unwrap();
        c.found(1, 1, sighted(&from("Pulpit", 1, 11)));
        hears(&mut c, 10, 1);
        // Its box goes, and another device takes the address.
        c.lost(20, 20, "sap 192.0.2.1 11");
        c.report(3_000, 3_000, 1, silent());
        c.found(4_000, 4_000, sighted(&from("Dressing room", 3, 33)));
    }
    let taken = alerts_of(&mut p, &mut dev, e, AlertKind::AddressTaken);
    assert_eq!(taken.len(), 1);
    assert_eq!((taken[0].endpoint, taken[0].level), (1, 2));
    assert_eq!(
        taken[0].text,
        "silent, not playing another device: Pulpit is gone; its address is now used by Dressing room. If it is the same device, take its new name to play it"
    );
    assert!(!replaced(&of(&mut p, &mut dev)));
    let (connection, _) = monitored(4_001);
    assert!(
        matches!(&connection, Reading::Unhealthy(why) if why.contains("another device")),
        "{connection:?}"
    );

    // A spare with the name, elsewhere: played, and flagged.
    let spare = StreamInfo {
        destination: "239.69.1.9".parse().unwrap(),
        ..from("Pulpit", 2, 22)
    };
    {
        let mut c = lock(&core);
        c.found(5_000, 5_000, sighted(&spare));
        hears(&mut c, 5_100, 2);
    }
    assert!(alerts_of(&mut p, &mut dev, e, AlertKind::AddressTaken).is_empty());
    let told = alerts_of(&mut p, &mut dev, e, AlertKind::UnitReplaced);
    assert_eq!(told.len(), 1);
    assert_eq!((told[0].endpoint, told[0].level), (1, 1));
    assert!(told[0].text.contains("192.0.2.2") && told[0].text.contains("192.0.2.1"));
    assert!(replaced(&of(&mut p, &mut dev)));
    let (_, stream) = monitored(5_102);
    assert!(
        matches!(&stream, Reading::PartiallyHealthy(why) if why.contains("another device")),
        "{stream:?}"
    );
    // It outlives the engine.
    let known = saved(&d).subscriptions[0].identity.clone().unwrap();
    assert!(known.contains("192.0.2.1/11"), "{known}");

    // Accepted: the subscription is pointed at its own stream again.
    let data = adaptation::write(&Adaptation {
        name: "Pulpit".into(),
        identity: None,
        sdp: None,
    });
    let () = p
        .call(
            &mut dev,
            t,
            mta::SET_ENDPOINT_ADAPTATION_DATA,
            &(1u32, data),
        )
        .unwrap();
    assert!(!replaced(&of(&mut p, &mut dev)));
    assert!(alerts_of(&mut p, &mut dev, e, AlertKind::UnitReplaced).is_empty());
    lock(&core).report(5_200, 5_200, 1, playing());
    assert!(!replaced(&of(&mut p, &mut dev)), "it stays accepted");
}

#[test]
fn another_device_with_this_devices_id_is_said_while_it_is_found() {
    let d = Dir::new("same-device-id");
    let core = open(&d);
    let (mut dev, _, _, mut p, h) = rig(&core);
    let e = engine_ono(&h);
    let own = [9; 16];
    let id = lock(&core).identity();
    lock(&core).set_identity(crate::core::Identity { aid: own, ..id });
    let found = |name: &str, address: &str, aid| FoundEngine {
        name: name.into(),
        address: address.into(),
        aid,
        ..FoundEngine::default()
    };
    let other = found("Desk", "192.0.2.6:65001", [7; 16]);
    let none = found("Old box", "192.0.2.5:65001", [0; 16]);
    lock(&core).set_engines(1_000, vec![other.clone(), none.clone()]);
    assert!(alerts_of(&mut p, &mut dev, e, AlertKind::SameDeviceId).is_empty());
    let twin = found("Laptop (2)", "192.0.2.7:65001", own);
    lock(&core).set_engines(2_000, vec![other.clone(), none, twin.clone()]);
    let a = alerts_of(&mut p, &mut dev, e, AlertKind::SameDeviceId);
    assert_eq!(a.len(), 1, "{a:?}");
    assert_eq!((a[0].endpoint, a[0].level), (0, 1));
    assert_eq!(
        a[0].text,
        "Another device has this device's ID: Laptop (2) at 192.0.2.7:65001"
    );
    // More of them: one alert still, which names four and counts the others.
    lock(&core).set_engines(3_000, vec![twin; 6]);
    let a = alerts_of(&mut p, &mut dev, e, AlertKind::SameDeviceId);
    assert_eq!(a.len(), 1, "{a:?}");
    assert!(a[0].text.ends_with(" and 2 more"), "{}", a[0].text);
    assert_eq!(a[0].text.matches("Laptop (2) at").count(), 4);
    lock(&core).set_engines(4_000, vec![other]);
    assert!(alerts_of(&mut p, &mut dev, e, AlertKind::SameDeviceId).is_empty());
}

/// A small device that starts on a patch of a larger one tells a controller what does not run,
/// from the first question on.
#[test]
fn a_controller_reads_what_of_the_patch_does_not_run() {
    use crate::profile::Profile;
    let d = Dir::new("over-profile");
    let full = open(&d);
    for id in 1..=9 {
        let stream = sub(id, &format!("Stream {id}"), &[], None);
        lock(&full).add(1, 1_000, stream).unwrap();
    }
    drop(full);
    let small = Store::at(d.file()).with_profile(Profile::Small);
    let core = Core::open(small, None, "Small", None, Vec::new(), true, 0, 1_000);
    let core: Shared = Arc::new(Mutex::new(core));
    let (mut dev, t, x, mut p, h) = rig(&core);
    let alerts = alerts_of(
        &mut p,
        &mut dev,
        engine_ono(&h),
        AlertKind::PatchOverProfile,
    );
    assert_eq!(alerts.len(), 1);
    assert!(
        alerts[0].text.contains("not played: \"Stream 9\""),
        "{:?}",
        alerts[0]
    );
    assert_eq!(saved(&d).subscriptions.len(), 9);
    // The ninth is told as held, in both faces, and switching it on is refused.

    let (states,): (Vec<StateEntry>,) = p.call(&mut dev, x, dv::GET_STATES, &()).unwrap();
    let fine: Vec<u8> = states.iter().map(|s| s.fine).collect();
    assert_eq!(fine, [7, 7, 7, 7, 7, 7, 7, 7, 8]);

    let (s,): (OcaMediaStreamEndpointStatus,) = p
        .call(&mut dev, t, mta::GET_ENDPOINT_STATUS, &(9u32,))
        .unwrap();
    assert_eq!((s.state, s.error_code), (EpState::ErrorHalt, 6));
    let on = command(&mut p, &mut dev, t, 9, Command::ConnectAndStart);
    assert_eq!(on, Err(OcaStatus::BufferOverflow));
}

#[test]
fn more_devices_found_than_are_listed_are_counted_and_said() {
    use crate::network::MAX_ENGINES;
    let d = Dir::new("engines-cap");
    let core = open(&d);
    let (mut dev, _, _, mut p, h) = rig(&core);
    let e = engine_ono(&h);
    let device = |i: usize| FoundEngine {
        name: format!("Device {i:05}"),
        ..FoundEngine::default()
    };
    let over = MAX_ENGINES + 5;
    lock(&core).set_engines(1_000, (0..over).map(device).collect());
    tell(&mut dev, &h);
    // Every page of the list is whole up to the cap, and the last says where it ends.
    let (total, _, last): Paged<FoundDeviceEntry> = p
        .call(
            &mut dev,
            e,
            en::GET_DEVICES_FOUND,
            &(MAX_ENGINES as u32 - 2, 64u16),
        )
        .unwrap();
    assert_eq!(total as usize, MAX_ENGINES);
    assert_eq!(last.len(), 2);
    assert_eq!(last[1].name, format!("Device {:05}", MAX_ENGINES - 1));
    // Not silently: an alert says how many were found and how many are listed.
    let full = alerts_of(&mut p, &mut dev, e, AlertKind::DevicesFoundFull);
    assert_eq!(full.len(), 1, "{full:?}");
    assert!(
        full[0]
            .text
            .ends_with(&format!("{over} found, the first {MAX_ENGINES} listed")),
        "{}",
        full[0].text
    );
    assert!(lock(&core)
        .history()
        .newest(50)
        .iter()
        .any(|l| l.line.starts_with("alert: the devices found are more")));
    // It stands once while the list stays over, its count kept true, and clears when all fit.
    lock(&core).set_engines(1_000, (0..over + 1).map(device).collect());
    let full = alerts_of(&mut p, &mut dev, e, AlertKind::DevicesFoundFull);
    assert_eq!(full.len(), 1);
    assert!(
        full[0].text.ends_with(&format!(
            "{} found, the first {MAX_ENGINES} listed",
            over + 1
        )),
        "{}",
        full[0].text
    );
    lock(&core).set_engines(2_000, (0..MAX_ENGINES).map(device).collect());
    assert!(alerts_of(&mut p, &mut dev, e, AlertKind::DevicesFoundFull).is_empty());
    let (total, _, _): Paged<FoundDeviceEntry> = p
        .call(&mut dev, e, en::GET_DEVICES_FOUND, &(0u32, 0u16))
        .unwrap();
    assert_eq!(total as usize, MAX_ENGINES);
}

#[test]
fn more_announcements_than_are_held_are_counted_and_said() {
    use crate::network::MAX_ANNOUNCEMENTS_SEEN;
    let d = Dir::new("seen-cap");
    let core = open(&d);
    let (mut dev, _, _, mut p, h) = rig(&core);
    let e = engine_ono(&h);
    let over = MAX_ANNOUNCEMENTS_SEEN + 3;
    for i in 0..over {
        let group = [239, 69, (i >> 8) as u8, i as u8];
        lock(&core).seen_announced(
            1_000,
            &format!("sap {i}"),
            vec![seen(&format!("S{i:05}"), [192, 0, 2, 20], group, i as u64)],
        );
    }
    tell(&mut dev, &h);
    // Every stream held is listed, past the old 256.
    let (total, _, _) = streams_seen(&mut p, &mut dev, e);
    assert_eq!(total as usize, MAX_ANNOUNCEMENTS_SEEN);
    let full = alerts_of(&mut p, &mut dev, e, AlertKind::StreamsSeenFull);
    assert_eq!(full.len(), 1, "{full:?}");
    assert!(
        full[0].text.ends_with(&format!(
            "{MAX_ANNOUNCEMENTS_SEEN} announcements listed, the most; 3 more heard and waiting"
        )),
        "{}",
        full[0].text
    );
    // One heard again is not counted again; one more is, in the same alert.
    lock(&core).seen_announced(
        1_500,
        &format!("sap {}", over - 1),
        vec![seen("again", [192, 0, 2, 20], [239, 69, 9, 9], 1)],
    );
    lock(&core).seen_announced(
        1_500,
        "sap one more",
        vec![seen("one more", [192, 0, 2, 20], [239, 69, 9, 8], 2)],
    );
    let full = alerts_of(&mut p, &mut dev, e, AlertKind::StreamsSeenFull);
    assert_eq!(full.len(), 1, "{full:?}");
    assert!(
        full[0].text.ends_with("; 4 more heard and waiting"),
        "{}",
        full[0].text
    );
    // Discovery tells an announcement once: a held one that ends makes room, and the first
    // waiting is listed without being told again; the alert stands for the three still waiting.
    lock(&core).seen_withdrawn(2_000, "sap 0");
    tell(&mut dev, &h);
    let names: Vec<String> = (0..MAX_ANNOUNCEMENTS_SEEN as u32)
        .step_by(64)
        .flat_map(|start| {
            let (_, _, page): Paged<StreamSeenEntry> = p
                .call(&mut dev, e, en::GET_STREAMS_SEEN, &(start, 64u16))
                .unwrap();
            page.into_iter().map(|s| s.name)
        })
        .collect();
    assert_eq!(names.len(), MAX_ANNOUNCEMENTS_SEEN);
    assert!(!names.iter().any(|n| n == "S00000"));
    let full = alerts_of(&mut p, &mut dev, e, AlertKind::StreamsSeenFull);
    assert_eq!(full.len(), 1, "{full:?}");
    assert!(
        full[0].text.ends_with("; 3 more heard and waiting"),
        "{}",
        full[0].text
    );
    // One waiting that ends stops waiting (its own withdrawal); the others still stand.
    lock(&core).seen_withdrawn(2_100, "sap one more");
    let full = alerts_of(&mut p, &mut dev, e, AlertKind::StreamsSeenFull);
    assert!(
        full[0].text.ends_with("; 2 more heard and waiting"),
        "{}",
        full[0].text
    );
    // Room for all: the alert clears only when none waits.
    lock(&core).seen_withdrawn(2_200, "sap 1");
    assert_eq!(
        alerts_of(&mut p, &mut dev, e, AlertKind::StreamsSeenFull).len(),
        1
    );
    lock(&core).seen_withdrawn(2_300, "sap 2");
    assert!(alerts_of(&mut p, &mut dev, e, AlertKind::StreamsSeenFull).is_empty());
    assert_eq!(
        streams_seen(&mut p, &mut dev, e).0 as usize,
        MAX_ANNOUNCEMENTS_SEEN
    );
}

#[test]
fn the_streams_seen_alert_stands_while_the_sap_directory_drops() {
    use crate::core::{SAP_DROPS_OUTSTANDING_MS, SAP_MAX_SESSIONS};
    let d = Dir::new("sap-drops");
    let core = open(&d);
    let (mut dev, _, _, mut p, h) = rig(&core);
    let e = engine_ono(&h);
    let standing =
        |p: &mut Peer, dev: &mut Device| alerts_of(p, dev, e, AlertKind::StreamsSeenFull);
    // Room, nothing dropped: no alert.
    lock(&core).sap_directory(1_000, 1_000, 0, 10);
    assert!(standing(&mut p, &mut dev).is_empty());
    // Full: it stands at once, before any drop.
    lock(&core).sap_directory(2_000, 2_000, 0, SAP_MAX_SESSIONS);
    let full = standing(&mut p, &mut dev);
    assert_eq!(full.len(), 1);
    assert!(
        full[0].text.contains("SAP directory is full"),
        "{}",
        full[0].text
    );
    // A drop, then room (a session expired): it stands while a dropped one may still repeat.
    lock(&core).sap_directory(3_000, 3_000, 4, SAP_MAX_SESSIONS);
    lock(&core).sap_directory(4_000, 4_000, 4, SAP_MAX_SESSIONS - 1);
    assert_eq!(standing(&mut p, &mut dev).len(), 1);
    // A repeat dropped again (the count rises) keeps it up from then.
    lock(&core).sap_directory(200_000, 200_000, 5, SAP_MAX_SESSIONS - 1);
    lock(&core).sap_directory(
        200_000 + SAP_DROPS_OUTSTANDING_MS,
        200_000 + SAP_DROPS_OUTSTANDING_MS,
        5,
        SAP_MAX_SESSIONS - 1,
    );
    assert_eq!(standing(&mut p, &mut dev).len(), 1);
    // Room and no drop for the directory's expiry: nothing dropped still announces. It clears,
    // and is said in the history.
    lock(&core).sap_directory(
        200_001 + SAP_DROPS_OUTSTANDING_MS,
        200_001 + SAP_DROPS_OUTSTANDING_MS,
        5,
        SAP_MAX_SESSIONS - 1,
    );
    assert!(standing(&mut p, &mut dev).is_empty());
    let lines: Vec<String> = lock(&core)
        .history()
        .newest(10)
        .into_iter()
        .map(|l| l.line)
        .collect();
    assert!(
        lines
            .iter()
            .any(|l| l.starts_with("alert cleared: the streams seen")),
        "{lines:?}"
    );
    // Dropping again raises it again.
    lock(&core).sap_directory(600_000, 600_000, 6, SAP_MAX_SESSIONS - 1);
    assert_eq!(standing(&mut p, &mut dev).len(), 1);
}

#[test]
fn each_flag_is_the_registers_bit() {
    use crate::resolve::Flags;
    use crate::send_state::SendFlags;
    use numbers::{flags as f, send_flags as sf};
    let one = |set: fn(&mut Flags)| {
        let mut flags = Flags::default();
        set(&mut flags);
        host::flag_bits(&flags)
    };
    assert_eq!(one(|x| x.unit_replaced = true), f::UNIT_REPLACED);
    assert_eq!(one(|x| x.renamed = true), f::RENAMED);
    assert_eq!(one(|x| x.clock_holdover = true), f::CLOCK_HOLDOVER);
    assert_eq!(one(|x| x.clock_changed = true), f::CLOCK_CHANGED);
    assert_eq!(one(|x| x.stream_clock = true), f::STREAM_CLOCK);
    assert_eq!(
        one(|x| x.second_path_not_played = true),
        f::SECOND_PATH_NOT_PLAYED
    );
    assert_eq!(one(|x| x.name_conflict = true), f::NAME_CONFLICT);
    assert_eq!(one(|x| x.first_path_down = true), f::FIRST_PATH_DOWN);
    assert_eq!(one(|x| x.second_path_down = true), f::SECOND_PATH_DOWN);
    assert_eq!(one(|x| x.resyncing = true), f::RESYNCING);
    let send = |set: fn(&mut SendFlags)| {
        let mut flags = SendFlags::default();
        set(&mut flags);
        host::send_flag_bits(&flags)
    };
    assert_eq!(send(|x| x.high_latency = true), sf::HIGH_LATENCY);
    assert_eq!(send(|x| x.own_clock = true), sf::OWN_CLOCK);
    assert_eq!(send(|x| x.packets_failing = true), sf::PACKETS_FAILING);
    assert_eq!(send(|x| x.serving_clock = true), sf::SERVING_CLOCK);
    assert_eq!(send(|x| x.name_taken = true), sf::NAME_TAKEN);
    assert_eq!(send(|_| {}), 0);
}

#[test]
fn a_pinned_engine_reads_as_locked() {
    use crate::store::Mode;
    use anyway_control_face::wire::{AccessEntry, DeviceInfoEntry};
    let d = Dir::new("pinned-locked");
    let core: Shared = Arc::new(Mutex::new(Core::open(
        Store::at(d.file()).with_mode(Mode::Pinned),
        None,
        "Anyway Route test",
        None,
        (1..=4).map(|n| format!("Out {n}")).collect(),
        true,
        0,
        1_000,
    )));
    let (mut dev, _, x, mut p, _) = rig(&core);
    let (info,): (DeviceInfoEntry,) = p.call(&mut dev, x, dv::GET_DEVICE_INFO, &()).unwrap();
    assert_eq!(info.state, 1 << numbers::st::LOCKED);
    let (access,): (AccessEntry,) = p.call(&mut dev, x, dv::GET_MY_ACCESS, &()).unwrap();
    assert!(access.locked);
    // Not pinned: not locked.
    let d = Dir::new("unpinned");
    let core = open(&d);
    let (mut dev, _, x, mut p, _) = rig(&core);
    let (info,): (DeviceInfoEntry,) = p.call(&mut dev, x, dv::GET_DEVICE_INFO, &()).unwrap();
    assert_eq!(info.state, 0);
    let (access,): (AccessEntry,) = p.call(&mut dev, x, dv::GET_MY_ACCESS, &()).unwrap();
    assert!(!access.locked);
}

/// Which run of the program answers (GetInstance): nothing until the program says, then the same
/// at each read; and the program draws it once.
#[test]
fn the_instance_is_the_programs_and_one_for_its_run() {
    let d = Dir::new("instance");
    let core = open(&d);
    let (mut dev, _, x, mut p, _) = rig(&core);
    let read = |p: &mut Peer, dev: &mut Device| -> Result<([u8; 16],), OcaStatus> {
        p.call(dev, x, dv::GET_INSTANCE, &())
    };
    assert_eq!(read(&mut p, &mut dev), Err(OcaStatus::NotImplemented));
    let drawn = crate::ident::instance();
    assert_ne!(drawn, [0; 16]);
    assert_eq!(crate::ident::instance(), drawn);
    lock(&core).set_instance(drawn);
    assert_eq!(read(&mut p, &mut dev), Ok((drawn,)));
    assert_eq!(read(&mut p, &mut dev), Ok((drawn,)));
}

#[test]
fn a_clock_role_is_set_over_aes70_as_its_priority1_and_kept_in_the_patch() {
    use crate::event_log::Kind;
    use crate::patch::ClockPin;
    let d = Dir::new("clock-role");
    let core = open(&d);
    let (mut dev, _, x, mut p, _) = rig(&core);
    let set = |p: &mut Peer, dev: &mut Device, settings: (u8, u8, u8, bool)| {
        p.call::<_, ()>(dev, x, dv::SET_CLOCK_SETTINGS, &settings)
    };
    let kept = |p: &mut Peer, dev: &mut Device| {
        let (c,): (DeviceClockEntry,) = p.call(dev, x, dv::GET_CLOCK, &()).unwrap();
        c.priority1
    };
    assert_eq!(kept(&mut p, &mut dev), host::ENGINE_PRIORITY1);

    // Pinned primary: priority1 1, saved, said in the history and the event log.
    assert_eq!(set(&mut p, &mut dev, (0, 1, 128, false)), Ok(()));
    assert_eq!(saved(&d).clock_role, ClockPin::Primary);
    assert_eq!(kept(&mut p, &mut dev), 1);
    let line = lock(&core).history().newest(1).pop().unwrap();
    assert!(
        line.line.contains("pinned primary (priority1 1)"),
        "{}",
        line.line
    );
    let event = lock(&core).events().newest(1).next().cloned().unwrap();
    assert_eq!(
        event.kind,
        Kind::ClockRoleSet {
            from: ClockPin::Auto,
            to: ClockPin::Primary
        }
    );
    assert_eq!(event.kind.number(), 7);

    // Backup, then automatic again (the engine's own 250): the file says nothing of it then.
    assert_eq!(set(&mut p, &mut dev, (0, 2, 128, false)), Ok(()));
    assert_eq!(saved(&d).clock_role, ClockPin::Backup);
    assert_eq!(set(&mut p, &mut dev, (0, 250, 128, false)), Ok(()));
    assert_eq!(saved(&d).clock_role, ClockPin::Auto);
    assert!(!fs::read_to_string(d.file()).unwrap().contains("clock_role"));
    assert_eq!(kept(&mut p, &mut dev), host::ENGINE_PRIORITY1);

    // Anything else is out of range, and changes nothing: another priority1, another domain,
    // another priority2, never leading.
    for bad in [
        (0, 3, 128, false),
        (0, 128, 128, false),
        (1, 1, 128, false),
        (0, 1, 127, false),
        (0, 1, 128, true),
    ] {
        assert_eq!(
            set(&mut p, &mut dev, bad),
            Err(OcaStatus::ParameterOutOfRange),
            "{bad:?}"
        );
    }
    assert_eq!(saved(&d).clock_role, ClockPin::Auto);
}

#[test]
fn a_pinned_patch_refuses_a_clock_role() {
    use crate::store::Mode;
    let d = Dir::new("clock-role-pinned");
    let core: Shared = Arc::new(Mutex::new(Core::open(
        Store::at(d.file()).with_mode(Mode::Pinned),
        None,
        "Anyway Route test",
        None,
        (1..=4).map(|n| format!("Out {n}")).collect(),
        true,
        0,
        1_000,
    )));
    let (mut dev, _, x, mut p, _) = rig(&core);
    let got: Result<(), _> = p.call(
        &mut dev,
        x,
        dv::SET_CLOCK_SETTINGS,
        &(0u8, 1u8, 128u8, false),
    );
    assert!(got.is_err());
    assert_eq!(lock(&core).patch().clock_role, crate::patch::ClockPin::Auto);
}

#[test]
fn an_engine_that_serves_no_clock_refuses_a_pin_and_reports_none() {
    let d = Dir::new("clock-role-no-serve");
    let core = open(&d);
    let (mut dev, _, x, mut p, _) = rig(&core);
    lock(&core)
        .set_clock_pin(1_000, crate::patch::ClockPin::Backup)
        .unwrap();
    lock(&core).set_clock_servable(false);
    let (c,): (DeviceClockEntry,) = p.call(&mut dev, x, dv::GET_CLOCK, &()).unwrap();
    assert_eq!(
        c.priority1,
        host::ENGINE_PRIORITY1,
        "a kept pin it cannot honour is not reported"
    );
    let got: Result<(), _> = p.call(
        &mut dev,
        x,
        dv::SET_CLOCK_SETTINGS,
        &(0u8, 1u8, 128u8, false),
    );
    assert_eq!(got, Err(OcaStatus::NotImplemented));
    assert_eq!(saved(&d).clock_role, crate::patch::ClockPin::Backup);
    // The role the file already keeps is refused too, not taken as done.
    let got: Result<(), _> = p.call(
        &mut dev,
        x,
        dv::SET_CLOCK_SETTINGS,
        &(0u8, 2u8, 128u8, false),
    );
    assert_eq!(got, Err(OcaStatus::NotImplemented));
    // Automatic is always taken.
    let got: Result<(), _> = p.call(
        &mut dev,
        x,
        dv::SET_CLOCK_SETTINGS,
        &(0u8, 250u8, 128u8, false),
    );
    assert_eq!(got, Ok(()));
    assert_eq!(saved(&d).clock_role, crate::patch::ClockPin::Auto);
}

#[test]
fn a_port_is_named_over_aes70_saved_said_and_raised() {
    let d = Dir::new("port-name");
    let core = open(&d);
    let (mut dev, t, _, mut p, h) = rig(&core);
    subscribe(&mut p, &mut dev, t, CHANGED);
    let set =
        |p: &mut Peer, dev: &mut Device, port: OcaPortID, name: &str| -> Result<(), OcaStatus> {
            p.call(dev, t, mta::SET_PORT_NAME, &(port, name.to_string()))
        };
    set(&mut p, &mut dev, out(2), "Right").unwrap();
    // In the file's outputs (the same field: no new patch version), said, and raised.
    assert_eq!(saved(&d).outputs, ["Out 1", "Right", "Out 3", "Out 4"]);
    assert!(lock(&core)
        .history()
        .newest(5)
        .iter()
        .any(|l| l.line == "output 2 is now named \"Right\" (was \"Out 2\"); saved"));
    let all = notified(&mut p, &mut dev);
    let ports: Vec<OcaPort> = raised(&all, t, mta::PROP_PORTS);
    assert_eq!(ports[1].role, "Right");
    // Told once: the announcer does not raise it again.
    tell(&mut dev, &h);
    assert!(changed(&notified(&mut p, &mut dev), t).is_empty());
    let (name,): (String,) = p.call(&mut dev, t, mta::GET_PORT_NAME, &(out(2),)).unwrap();
    assert_eq!(name, "Right");
    // Refused, changing nothing: a port it does not have, an empty name, a control character.
    let input = OcaPortID {
        direction: OcaIODirection::Input,
        index: 1,
    };
    assert_eq!(
        set(&mut p, &mut dev, input, "Mic"),
        Err(OcaStatus::ParameterOutOfRange),
        "no inputs"
    );
    assert_eq!(
        set(&mut p, &mut dev, out(5), "x"),
        Err(OcaStatus::ParameterOutOfRange)
    );
    assert_eq!(
        set(&mut p, &mut dev, out(1), "  "),
        Err(OcaStatus::ParameterError)
    );
    assert_eq!(
        set(&mut p, &mut dev, out(1), "a\nb"),
        Err(OcaStatus::ParameterError)
    );
    assert_eq!(saved(&d).outputs[0], "Out 1");
    // An operator may not: names are an admin's.
    let mut op = Peer::connect_as(
        &mut dev,
        Grant::new(Principal::anonymous(), Role::Operator, Via::Tcp),
    );
    assert_eq!(
        set(&mut op, &mut dev, out(1), "Left"),
        Err(OcaStatus::PermissionDenied)
    );
}

#[test]
fn an_input_is_named_and_the_core_says_it() {
    let d = Dir::new("input-name");
    let core = open(&d);
    lock(&core)
        .set_inputs(1_000, 1_000, vec!["In 1".into(), "In 2".into()])
        .unwrap();
    lock(&core)
        .set_port_name(2_000, false, 2, "Guitar".into())
        .unwrap();
    assert_eq!(saved(&d).inputs, ["In 1", "Guitar"]);
    // The same name again changes nothing and says nothing.
    let lines = lock(&core).history().newest(100).len();
    lock(&core)
        .set_port_name(3_000, false, 2, "Guitar".into())
        .unwrap();
    assert_eq!(lock(&core).history().newest(100).len(), lines);
}

#[test]
fn the_metrics_url_alerts_acknowledged_and_events_cleared_are_the_engines() {
    let d = Dir::new("engine-v2");
    let core = open(&d);
    let (mut dev, t, _, mut p, h) = rig(&core);
    let e = engine_ono(&h);
    let (url,): (String,) = p.call(&mut dev, e, en::GET_METRICS_URL, &()).unwrap();
    assert_eq!(url, "", "no --metrics");
    lock(&core).set_metrics_url("http://192.0.2.10:9100/metrics".into());
    let (url,): (String,) = p.call(&mut dev, e, en::GET_METRICS_URL, &()).unwrap();
    assert_eq!(url, "http://192.0.2.10:9100/metrics");
    // An alert standing, acknowledged: every controller reads it.
    lock(&core).set_engines(
        1_000,
        (0..crate::network::MAX_ENGINES + 1)
            .map(|i| FoundEngine {
                name: format!("D{i}"),
                ..FoundEngine::default()
            })
            .collect(),
    );
    tell(&mut dev, &h);
    let a = alerts_of(&mut p, &mut dev, e, AlertKind::DevicesFoundFull).remove(0);
    let () = p
        .call(&mut dev, e, en::ACKNOWLEDGE_ALERT, &(a.seq, a.text.clone()))
        .unwrap();
    let mut other = Peer::connect(&mut dev);
    let (acked,): (Vec<AcknowledgedAlertEntry>,) = other
        .call(&mut dev, e, en::GET_ACKNOWLEDGED_ALERTS, &())
        .unwrap();
    assert_eq!(acked.len(), 1);
    assert_eq!(acked[0].seq, a.seq);
    // Events: an edit logs one; ClearEvents keeps it as the cutoff and the log whole.
    add(
        &mut p,
        &mut dev,
        t,
        &endpoint("Desk", &[(1, 1)], 0),
        EpState::Running,
    )
    .unwrap();
    tell(&mut dev, &h);
    let () = p.call(&mut dev, e, en::CLEAR_EVENTS, &()).unwrap();
    let (cut,): (EventsClearedEntry,) = other
        .call(&mut dev, e, en::GET_EVENTS_CLEARED, &())
        .unwrap();
    let (total, _, newest): Paged<EventEntry> = other
        .call(&mut dev, e, en::GET_EVENTS, &(0u32, 1u16))
        .unwrap();
    assert!(total >= 1);
    assert_eq!(cut.seq, newest[0].seq);
}

fn add_port(
    p: &mut Peer,
    dev: &mut Device,
    t: u32,
    name: &str,
    mode: OcaIODirection,
) -> Result<OcaPortID, OcaStatus> {
    let (id,): (OcaPortID,) = p.call(dev, t, mta::ADD_PORT, &(name.to_string(), mode))?;
    Ok(id)
}

fn delete_port(p: &mut Peer, dev: &mut Device, t: u32, port: OcaPortID) -> Result<(), OcaStatus> {
    p.call(dev, t, mta::DELETE_PORT, &(port,))
}

fn caps_of(p: &mut Peer, dev: &mut Device, x: u32) -> u32 {
    let (info,): (DeviceInfoEntry,) = p.call(dev, x, dv::GET_DEVICE_INFO, &()).unwrap();
    info.caps
}

#[test]
fn a_hardware_devices_ports_are_fixed() {
    let d = Dir::new("ports-fixed");
    let core = open(&d);
    let (mut dev, t, x, mut p, _) = rig(&core);
    assert_eq!(
        caps_of(&mut p, &mut dev, x) & (1 << numbers::caps::SETTABLE_PORTS),
        0
    );
    assert_eq!(
        add_port(&mut p, &mut dev, t, "", OcaIODirection::Output),
        Err(OcaStatus::InvalidRequest)
    );
    assert_eq!(
        delete_port(&mut p, &mut dev, t, out(4)),
        Err(OcaStatus::InvalidRequest)
    );
    assert_eq!(saved(&d).outputs.len(), 4);
    // The core refuses them too, should anything but the face ask.
    assert_eq!(
        lock(&core).add_port(1_000, 1_000, true, String::new()),
        Err(crate::core::Refused::Patch(PatchError::PortsFixed))
    );
}

#[test]
fn a_virtual_cards_counts_are_set_over_aes70_and_routes_on_a_removed_channel_are_kept_missing() {
    let d = Dir::new("ports-virtual");
    let core = open(&d);
    lock(&core)
        .set_card(1_000, 1_000, Some(CardKind::Null))
        .unwrap();
    // A patch that had four outputs keeps them; it had no inputs, so it has two.
    let p0 = saved(&d);
    assert_eq!(p0.version, crate::patch::CARD_VERSION);
    assert_eq!(
        p0.card,
        Some(Card {
            kind: CardKind::Null,
            outputs: 4,
            inputs: 2
        })
    );
    assert_eq!(p0.inputs, ["In 1", "In 2"]);
    let (mut dev, t, x, mut p, h) = rig(&core);
    assert_ne!(
        caps_of(&mut p, &mut dev, x) & (1 << numbers::caps::SETTABLE_PORTS),
        0
    );
    subscribe(&mut p, &mut dev, t, CHANGED);
    add(
        &mut p,
        &mut dev,
        t,
        &endpoint("Desk", &[(1, 1), (2, 4)], 0),
        EpState::Running,
    )
    .unwrap();
    // Down to three outputs: output 4 is no port, and the route there is kept, missing.
    delete_port(&mut p, &mut dev, t, out(4)).unwrap();
    let (ports,): (Vec<OcaPort>,) = p.call(&mut dev, t, mta::GET_PORTS, &()).unwrap();
    assert_eq!(ports.len(), 3 + 2);
    let file = saved(&d);
    assert_eq!(file.card.unwrap().outputs, 3);
    assert_eq!(
        file.outputs.len(),
        4,
        "the name is kept for the channel's return"
    );
    let mut m = map_of(&file, 1);
    m.sort();
    assert_eq!(m, [(1, 1), (4, 2)]);
    let lines: Vec<String> = lock(&core)
        .history()
        .newest(10)
        .iter()
        .map(|l| l.line.clone())
        .collect();
    assert!(
        lines.iter().any(|l| l == "output 4 removed; saved"),
        "{lines:?}"
    );
    assert!(
        lines
            .iter()
            .any(|l| l == "\"Desk\" channel 2 on output 4 is kept in the patch, missing"),
        "{lines:?}"
    );
    let all = notified(&mut p, &mut dev);
    let raised_ports: Vec<OcaPort> = raised(&all, t, mta::PROP_PORTS);
    assert_eq!(raised_ports.len(), 5);
    // A controller reads the route on the channel that is gone, and cannot name that channel.
    let eps = get_endpoints(&mut p, &mut dev, t);
    assert!(eps[0]
        .channel_map
        .0
        .iter()
        .any(|(c, port)| *c == 2 && *port == out(4)));
    let set: Result<(), _> = p.call(
        &mut dev,
        t,
        mta::SET_ENDPOINT_CHANNEL_MAP,
        &(1u32, OcaMultiMap(vec![(1u16, out(4))])),
    );
    assert_eq!(set, Err(OcaStatus::ParameterOutOfRange));
    // A new map keeps the missing route.
    let () = p
        .call(
            &mut dev,
            t,
            mta::SET_ENDPOINT_CHANNEL_MAP,
            &(1u32, OcaMultiMap(vec![(1u16, out(2))])),
        )
        .unwrap();
    let mut m = map_of(&saved(&d), 1);
    m.sort();
    assert_eq!(m, [(2, 1), (4, 2)]);
    // Output 4 back: its name and its route come back.
    assert_eq!(
        add_port(&mut p, &mut dev, t, "", OcaIODirection::Output),
        Ok(out(4))
    );
    assert_eq!(saved(&d).outputs[3], "Out 4");
    assert!(lock(&core)
        .history()
        .newest(5)
        .iter()
        .any(|l| l.line == "\"Desk\" channel 2 on output 4 is back"));
    // Inputs, named on the way in; only the last goes; at most 64.
    assert_eq!(
        add_port(&mut p, &mut dev, t, "Talk", OcaIODirection::Input),
        Ok(input(3))
    );
    assert_eq!(saved(&d).inputs, ["In 1", "In 2", "Talk"]);
    assert_eq!(
        delete_port(&mut p, &mut dev, t, input(1)),
        Err(OcaStatus::InvalidRequest)
    );
    for n in 5..=64 {
        assert_eq!(
            add_port(&mut p, &mut dev, t, "", OcaIODirection::Output),
            Ok(out(n))
        );
    }
    assert_eq!(
        add_port(&mut p, &mut dev, t, "", OcaIODirection::Output),
        Err(OcaStatus::BufferOverflow)
    );
    tell(&mut dev, &h);
    // An operator may not change the device's shape.
    let mut op = Peer::connect_as(
        &mut dev,
        Grant::new(Principal::anonymous(), Role::Operator, Via::Tcp),
    );
    assert_eq!(
        delete_port(&mut op, &mut dev, t, out(64)),
        Err(OcaStatus::PermissionDenied)
    );
}

#[test]
fn a_send_on_a_removed_input_is_kept_and_said() {
    let d = Dir::new("ports-send");
    let core = open_sending(&d);
    lock(&core)
        .set_card(1_000, 1_000, Some(CardKind::Null))
        .unwrap();
    lock(&core)
        .add_send(
            1_000,
            1_000,
            crate::core::NewSend {
                name: "Desk".into(),
                sources: vec![1, 2],
                enabled: true,
            },
        )
        .unwrap();
    let before = saved(&d);
    let send = before.sends[0].clone();
    assert_eq!(before.card.unwrap().inputs, 10);
    for _ in 0..9 {
        lock(&core).delete_port(2_000, 2_000, false).unwrap();
    }
    let after = saved(&d);
    assert_eq!(after.sends[0].sources, [1, 2], "kept");
    assert_eq!(after.card.unwrap().inputs, 1);
    assert_eq!(after.inputs.len(), 10);
    let line = format!(
        "send \"{}\" takes input 2, which is kept in the patch, missing",
        send.name
    );
    assert!(lock(&core)
        .history()
        .newest(5)
        .iter()
        .any(|l| l.line == line));
}

/// An output endpoint of inputs 1 and 2 whose adaptation data asks for `group`.
fn send_to(name: &str, group: &str) -> OcaMediaStreamEndpoint {
    OcaMediaStreamEndpoint {
        adaptation_data: format!("anyway-route-send 1\nname: {name}\ngroup: {group}\n")
            .into_bytes(),
        ..send_ep(name, &[1, 2])
    }
}

/// A session with `role` connected from `peer`, its keep-alive `seconds` (None: none set).
fn session_from(dev: &mut Device, role: Role, peer: &str, seconds: Option<u16>) -> Peer {
    let grant = Grant::new(Principal::anonymous(), role, Via::Tcp).with_peer(peer.parse().unwrap());
    let mut p = Peer::connect_as(dev, grant);
    if let Some(s) = seconds {
        p.keep_alive(dev, anyway_control_device::ocp1::KeepAlive::Seconds(s));
    }
    p
}

/// A phone's session: an operator connected from `peer`, its keep-alive 2 s.
fn phone(dev: &mut Device, peer: &str) -> Peer {
    session_from(dev, Role::Operator, peer, Some(2))
}

#[test]
fn a_session_gets_a_send_to_its_own_address_for_its_life_only() {
    let d = Dir::new("unicast-send");
    let core = open_sending(&d);
    let (mut dev, t, x, mut admin, _) = rig(&core);
    let mut p = phone(&mut dev, "192.0.2.7:50123");
    let running = EpState::Running;

    // Its own address, at the port it listens on: taken, as a unicast endpoint.
    let got = add(
        &mut p,
        &mut dev,
        t,
        &send_to("Phone", "192.0.2.7:50004"),
        running,
    )
    .unwrap();
    assert_eq!(got.stream_cast_mode, OcaMediaStreamCastMode::Unicast);
    let held = lock(&core).patch().sends[0].clone();
    assert_eq!(
        (held.group, held.port),
        (Ipv4Addr::new(192, 0, 2, 7), 50004)
    );
    assert!(held.is_unicast());
    assert_eq!(
        String::from_utf8(got.adaptation_data).unwrap(),
        format!(
            "anyway-route-send 1\nname: Phone\nidentity: {}\ngroup: 192.0.2.7:50004\n",
            held.uid
        )
    );
    // Never written, nor the file saved at all (no write, no previous copy turned over).
    assert!(saved(&d).sends.is_empty());
    let file_before = fs::read(d.file()).unwrap();
    // No port asked: 5004.
    add(
        &mut p,
        &mut dev,
        t,
        &send_to("Phone 2", "192.0.2.7"),
        running,
    )
    .unwrap();
    assert_eq!(lock(&core).patch().sends[1].port, SEND_PORT);

    // Another host's address: refused by the face, nothing made.
    assert_eq!(
        add(
            &mut p,
            &mut dev,
            t,
            &send_to("Other", "192.0.2.8:50004"),
            running
        ),
        Err(OcaStatus::PermissionDenied)
    );
    // Its group is its session's: not re-picked.
    let repick: Result<(String,), _> = p.call(&mut dev, x, dv::REPICK_SEND_GROUP, &(1u32,));
    assert_eq!(repick, Err(OcaStatus::ParameterOutOfRange));
    // A session with no peer address (the test's admin) has no own address to name.
    assert_eq!(
        add(
            &mut admin,
            &mut dev,
            t,
            &send_to("Desk", "192.0.2.9:50004"),
            running
        ),
        Err(OcaStatus::PermissionDenied)
    );
    // An administrator names its own address only, as any session does.
    let mut boss = session_from(&mut dev, Role::Admin, "192.0.2.20:50200", Some(2));
    assert_eq!(
        add(
            &mut boss,
            &mut dev,
            t,
            &send_to("Boss", "192.0.2.9"),
            running
        ),
        Err(OcaStatus::PermissionDenied)
    );
    // No keep-alive, or one past 10 s: the send would outlive a phone gone quiet.
    let mut silent = session_from(&mut dev, Role::Operator, "192.0.2.21:50201", None);
    assert_eq!(
        add(
            &mut silent,
            &mut dev,
            t,
            &send_to("Silent", "192.0.2.21"),
            running
        ),
        Err(OcaStatus::ParameterError)
    );
    let mut slow = session_from(&mut dev, Role::Operator, "192.0.2.22:50202", Some(11));
    assert_eq!(
        add(
            &mut slow,
            &mut dev,
            t,
            &send_to("Slow", "192.0.2.22"),
            running
        ),
        Err(OcaStatus::ParameterError)
    );
    assert_eq!(lock(&core).patch().sends.len(), 2);
    // At most MAX_UNICAST_SENDS at once; a group send is not counted.
    add(
        &mut p,
        &mut dev,
        t,
        &send_to("Phone 3", "192.0.2.7:50006"),
        running,
    )
    .unwrap();
    add(
        &mut p,
        &mut dev,
        t,
        &send_to("Phone 4", "192.0.2.7:50008"),
        running,
    )
    .unwrap();
    assert_eq!(
        add(
            &mut p,
            &mut dev,
            t,
            &send_to("Phone 5", "192.0.2.7:50010"),
            running
        ),
        Err(OcaStatus::BufferOverflow)
    );
    assert_eq!(fs::read(d.file()).unwrap(), file_before);
    // Nor twice to one address and port.
    lock(&core).end_unicast_sends(10, 10_000, &[]);
    assert_eq!(
        fs::read(d.file()).unwrap(),
        file_before,
        "ending them saves nothing"
    );
    let mut p = phone(&mut dev, "192.0.2.7:50124");
    add(
        &mut p,
        &mut dev,
        t,
        &send_to("Phone", "192.0.2.7:50004"),
        running,
    )
    .unwrap();
    assert_eq!(
        add(
            &mut p,
            &mut dev,
            t,
            &send_to("Again", "192.0.2.7:50004"),
            running
        ),
        Err(OcaStatus::ParameterOutOfRange)
    );
    add(&mut admin, &mut dev, t, &send_ep("Desk", &[1]), running).unwrap();
    assert_eq!(saved(&d).sends.len(), 1, "the group send is written");

    // Held while its session is open; ended, and said, once it is not.
    let session: std::net::SocketAddr = "192.0.2.7:50124".parse().unwrap();
    assert_eq!(
        lock(&core).end_unicast_sends(20, 20_000, &[(session, Some(2_000))]),
        0
    );
    // Ended though the patch file cannot be written.
    d.break_it();
    let other: std::net::SocketAddr = "192.0.2.7:50125".parse().unwrap();
    assert_eq!(
        lock(&core).end_unicast_sends(30, 30_000, &[(other, Some(2_000))]),
        1
    );
    let c = lock(&core);
    let names: Vec<&str> = c.patch().sends.iter().map(|s| s.name.as_str()).collect();
    assert_eq!(names, ["Desk"]);
    let line = "send \"Phone\" to 192.0.2.7:50004 ended: the session from 192.0.2.7:50124 is no longer open";
    assert!(c.history().newest(5).iter().any(|l| l.line == line));
    assert!(c.history().newest(20).iter().any(|l| l.line
        == "send \"Phone\" goes to 192.0.2.7:50004, for the session from 192.0.2.7:50124, while it is open"));
}

#[test]
fn a_send_to_a_unicast_address_in_the_patch_file_is_dropped_as_the_engine_opens() {
    let d = Dir::new("unicast-in-file");
    let core = open_sending(&d);
    let (mut dev, t, _, mut admin, _) = rig(&core);
    add(
        &mut admin,
        &mut dev,
        t,
        &send_ep("Desk", &[1]),
        EpState::Running,
    )
    .unwrap();
    let group = lock(&core).patch().sends[0].group.to_string();
    drop(core);
    // Written by hand (or by another program): the send now goes to a unicast address.
    let text = fs::read_to_string(d.file()).unwrap();
    assert!(text.contains(&group));
    fs::write(d.file(), text.replace(&group, "192.0.2.30")).unwrap();
    let core = open_sending(&d);
    let c = lock(&core);
    assert!(c.patch().sends.is_empty());
    let line = "send \"Desk\" in the patch file goes to the unicast address 192.0.2.30:5004; such a send is only an AES70 session's, so it is dropped (the next save leaves it out)";
    assert!(
        c.history().newest(20).iter().any(|l| l.line == line),
        "{:?}",
        c.history().newest(20)
    );
}

#[test]
fn a_pinned_engine_refuses_a_send_to_a_phone_as_locked() {
    use crate::store::Mode;
    let d = Dir::new("unicast-pinned");
    drop(open_sending(&d));
    let core: Shared = Arc::new(Mutex::new(Core::open_with(
        Store::at(d.file()).with_mode(Mode::Pinned),
        None,
        NewPatch {
            name: "Anyway Route test".into(),
            device: None,
            outputs: (1..=4).map(|n| format!("Out {n}")).collect(),
            input_device: Some("Example Input".into()),
            inputs: (1..=10).map(|n| format!("In {n}")).collect(),
            send_name: String::new(),
            card: None,
        },
        SendRules::default(),
        true,
        0,
        1_000,
    )));
    let (mut dev, t, _, _, _) = rig(&core);
    let mut p = phone(&mut dev, "192.0.2.7:50123");
    assert_eq!(
        add(
            &mut p,
            &mut dev,
            t,
            &send_to("Phone", "192.0.2.7:50004"),
            EpState::Running
        ),
        Err(OcaStatus::Locked)
    );
    assert!(lock(&core).patch().sends.is_empty());
}

/// A session that asked with a short keep-alive and then turns it off, or sets a long one, loses
/// its send at the next sweep (the device's interval as it stands, as the sweep reads it).
#[test]
fn a_send_to_a_phone_ends_when_its_session_turns_its_keep_alive_off_or_long() {
    use anyway_control_device::ocp1::{encode_pdu, KeepAlive};
    let d = Dir::new("unicast-keep-alive");
    let core = open_sending(&d);
    let (mut dev, t, _, _, _) = rig(&core);
    let sweep = |dev: &Device, core: &Shared, now: u64| {
        let open: Vec<_> = dev
            .grants()
            .filter_map(|(s, g)| Some((g.peer?, dev.keep_alive_ms(s))))
            .collect();
        lock(core).end_unicast_sends(now, now, &open)
    };
    let names = |core: &Shared| -> Vec<String> {
        lock(core)
            .patch()
            .sends
            .iter()
            .map(|s| s.name.clone())
            .collect()
    };
    // Off (an interval of 0, which encode_pdu will not write: the raw PDU).
    let mut p = session_from(&mut dev, Role::Operator, "192.0.2.7:50123", Some(10));
    add(
        &mut p,
        &mut dev,
        t,
        &send_to("Phone", "192.0.2.7"),
        EpState::Running,
    )
    .unwrap();
    assert_eq!(sweep(&dev, &core, 100), 0);
    p.send_raw(&mut dev, &[0x3b, 0, 1, 0, 0, 0, 11, 4, 0, 1, 0, 0]);
    assert_eq!(dev.keep_alive_ms(p.session()), None);
    assert_eq!(sweep(&dev, &core, 200), 1);
    assert!(names(&core).is_empty());
    let line = "send \"Phone\" to 192.0.2.7:5004 ended: the session from 192.0.2.7:50123 turned its keep-alive off, which a send to a phone needs";
    assert!(lock(&core)
        .history()
        .newest(5)
        .iter()
        .any(|l| l.line == line));
    // Raised to 60 s.
    let mut q = session_from(&mut dev, Role::Operator, "192.0.2.8:50124", Some(10));
    add(
        &mut q,
        &mut dev,
        t,
        &send_to("Tablet", "192.0.2.8"),
        EpState::Running,
    )
    .unwrap();
    let mut pdu = Vec::new();
    encode_pdu(&Pdu::KeepAlive(KeepAlive::Seconds(60)), &mut pdu).unwrap();
    q.send_raw(&mut dev, &pdu);
    assert_eq!(sweep(&dev, &core, 300), 1);
    assert!(names(&core).is_empty());
    let line = "send \"Tablet\" to 192.0.2.8:5004 ended: the session from 192.0.2.8:50124 set its keep-alive to 60000 ms, past the 10 s a send to a phone needs";
    assert!(lock(&core)
        .history()
        .newest(5)
        .iter()
        .any(|l| l.line == line));
}

/// The control network object says how this engine is controlled, as the program told the
/// core: the OCP.1 port, the interface served on, and the DNS-SD name announced (a conflict
/// rename followed); before it is told, no port and no interface, and the name the engine's
/// name gives.
#[test]
#[allow(deprecated)]
fn the_control_network_says_the_port_the_interface_and_the_name_announced() {
    use anyway_control_device::model::oca_application_network as an;
    use anyway_control_face::{ControlNetworkFacts, HostCell, SystemInterface};
    let d = Dir::new("control-network");
    let core = open(&d);
    let (mut dev, _, _, mut p, h) = rig(&core);
    let on = h.0.control_network.ono();
    let service = |p: &mut Peer, dev: &mut Device| {
        let (id,): (Vec<u8>,) = p.call(dev, on, an::GET_SERVICE_ID, &()).unwrap();
        String::from_utf8(id).unwrap()
    };
    assert_eq!(
        h.1.with(|host| host.control_network()),
        ControlNetworkFacts::default()
    );
    assert_eq!(service(&mut p, &mut dev), "Anyway Route test");
    let interface = SystemInterface {
        index: 2,
        hostname: "studio".into(),
        address: "192.0.2.10".into(),
        prefix_len: 24,
        mac: [2, 0, 0, 0, 0, 1],
        link_up: true,
        speed_bps: 1_000_000_000,
        wireless: false,
    };
    {
        let mut c = lock(&core);
        c.set_control_port(65000);
        c.set_control_interfaces(vec![interface.clone()]);
        c.set_control_service_name(Some("Anyway Route test (2)".into()));
    }
    assert_eq!(
        h.1.with(|host| host.control_network()),
        ControlNetworkFacts {
            port: 65000,
            service_name: Some("Anyway Route test (2)".into()),
            interfaces: vec![interface],
        }
    );
    assert_eq!(service(&mut p, &mut dev), "Anyway Route test (2)");
    // Withdrawn (the server stopped, or --no-announce): the name the engine's name gives.
    lock(&core).set_control_service_name(None);
    assert_eq!(service(&mut p, &mut dev), "Anyway Route test");
}

const GM_A: &str = "00-1D-C1-FF-FE-12-34-56";
const GM_B: &str = "AC-DE-48-FF-FE-00-00-01";

fn trusted_of(p: &mut Peer, dev: &mut Device, e: u32) -> TrustedLeadersEntry {
    let (t,): (TrustedLeadersEntry,) = p.call(dev, e, en::GET_TRUSTED_LEADERS, &()).unwrap();
    t
}

fn set_trusted(
    p: &mut Peer,
    dev: &mut Device,
    e: u32,
    on: bool,
    ids: &[&str],
) -> Result<(), OcaStatus> {
    let ids: Vec<String> = ids.iter().map(|s| s.to_string()).collect();
    p.call(dev, e, en::SET_TRUSTED_LEADERS, &(on, ids))
}

/// F61: the trusted-leader list set over AES70 is the engine's own: kept by the core for the
/// engine to give its clocks, saved beside the patch file, read again at the next start, said
/// in the history, and raised to subscribers.
#[test]
fn the_trusted_leaders_are_kept_saved_and_read_again() {
    let d = Dir::new("trusted-leaders");
    let core = open(&d);
    let (mut dev, _, _, mut p, h) = rig(&core);
    let e = engine_ono(&h);
    subscribe(&mut p, &mut dev, e, CHANGED);
    assert_eq!(
        trusted_of(&mut p, &mut dev, e),
        TrustedLeadersEntry::default()
    );
    assert_eq!(lock(&core).trusted_leaders(), None, "off by default");
    let before = lock(&core).clock_guards_generation();
    let file = d.0.join(crate::guards::GUARDS_FILE);
    assert!(!file.exists());

    // Lower case is the same identity; a clock named twice is kept once.
    set_trusted(
        &mut p,
        &mut dev,
        e,
        true,
        &[GM_A, "ac-de-48-ff-fe-00-00-01", GM_A],
    )
    .unwrap();
    {
        let c = lock(&core);
        assert_eq!(
            c.trusted_leaders(),
            Some(&[GM_A.to_string(), GM_B.to_string()][..])
        );
        assert_ne!(c.clock_guards_generation(), before, "the engine sees it");
        let line = c.history().newest(1)[0].line.clone();
        assert!(
            line.contains("trusted PTP leaders") && line.contains(GM_A) && line.contains("saved"),
            "{line}"
        );
    }
    let now = trusted_of(&mut p, &mut dev, e);
    assert!(now.on);
    assert_eq!(now.leaders, [GM_A, GM_B]);
    tell(&mut dev, &h);
    let told = notified(&mut p, &mut dev);
    assert!(
        changed(&told, e).contains(&en::PROP_TRUSTED_LEADERS),
        "{:?}",
        changed(&told, e)
    );
    let text = fs::read_to_string(&file).unwrap();
    assert!(text.contains(GM_A) && text.contains(GM_B), "{text}");

    // The next start reads it: the guard is on before any controller connects.
    drop((dev, p, h));
    drop(core);
    let core = open(&d);
    assert_eq!(
        lock(&core).trusted_leaders(),
        Some(&[GM_A.to_string(), GM_B.to_string()][..])
    );
    let (mut dev, _, _, mut p, h) = rig(&core);
    let e = engine_ono(&h);
    assert_eq!(trusted_of(&mut p, &mut dev, e).leaders, [GM_A, GM_B]);

    // On with no clock listed: only the engine's own may lead. Then off: the file says so.
    set_trusted(&mut p, &mut dev, e, true, &[]).unwrap();
    assert_eq!(lock(&core).trusted_leaders(), Some(&[][..]));
    assert!(trusted_of(&mut p, &mut dev, e).on);
    set_trusted(&mut p, &mut dev, e, false, &[]).unwrap();
    assert_eq!(lock(&core).trusted_leaders(), None);
    drop((dev, p, h));
    drop(core);
    assert_eq!(lock(&open(&d)).trusted_leaders(), None);
}

/// A pinned engine refuses the list as it refuses every edit; one that cannot write its file
/// refuses it and keeps the list it had.
#[test]
fn the_trusted_leaders_are_refused_when_pinned_or_not_saved() {
    let d = Dir::new("trusted-leaders-pinned");
    let core: Shared = Arc::new(Mutex::new(Core::open(
        Store::at(d.file()).with_mode(crate::store::Mode::Pinned),
        None,
        "Anyway Route test",
        None,
        vec!["Out 1".into()],
        true,
        0,
        1_000,
    )));
    let (mut dev, _, _, mut p, h) = rig(&core);
    let e = engine_ono(&h);
    assert_eq!(
        set_trusted(&mut p, &mut dev, e, true, &[GM_A]),
        Err(OcaStatus::Locked)
    );
    assert_eq!(lock(&core).trusted_leaders(), None);
    assert!(!d.0.join(crate::guards::GUARDS_FILE).exists());

    let d = Dir::new("trusted-leaders-not-saved");
    let core = open(&d);
    let (mut dev, _, _, mut p, h) = rig(&core);
    let e = engine_ono(&h);
    set_trusted(&mut p, &mut dev, e, true, &[GM_A]).unwrap();
    d.break_it();
    assert_eq!(
        set_trusted(&mut p, &mut dev, e, true, &[GM_B]),
        Err(OcaStatus::DeviceError)
    );
    assert_eq!(
        lock(&core).trusted_leaders(),
        Some(&[GM_A.to_string()][..]),
        "an edit refused changes nothing"
    );
}

/// F66: the step the engine's step guard holds is read over AES70, raised to subscribers when
/// it changes, and accepted there: the accept waits for the engine, which gives it to the
/// clock, and the step no longer reads as held meanwhile.
#[test]
fn a_held_step_is_read_raised_and_accepted() {
    let d = Dir::new("held-step");
    let core = open(&d);
    let (mut dev, _, _, mut p, h) = rig(&core);
    let e = engine_ono(&h);
    subscribe(&mut p, &mut dev, e, CHANGED);
    let held = |p: &mut Peer, dev: &mut Device| {
        let (s,): (HeldStepEntry,) = p.call(dev, e, en::GET_HELD_STEP, &()).unwrap();
        s
    };
    let accept = |p: &mut Peer, dev: &mut Device, by: i64| {
        p.call::<_, ()>(dev, e, en::ACCEPT_HELD_STEP, &(by,))
    };
    assert_eq!(held(&mut p, &mut dev), HeldStepEntry::default());
    assert_eq!(
        accept(&mut p, &mut dev, 200_000_000),
        Err(OcaStatus::ParameterOutOfRange),
        "none is held"
    );

    // The engine's own domain (0 here) holds one; so does a clock of another domain.
    lock(&core).set_steps_held(2_000, &[(0, 200_000_000), (110, -5_000_000)]);
    tell(&mut dev, &h);
    let told = notified(&mut p, &mut dev);
    assert!(
        changed(&told, e).contains(&en::PROP_HELD_STEP),
        "{:?}",
        changed(&told, e)
    );
    assert_eq!(
        held(&mut p, &mut dev),
        HeldStepEntry {
            held: true,
            by_ns: 200_000_000
        },
        "the engine's own domain's first"
    );
    // Read again, the same: nothing raised.
    lock(&core).set_steps_held(3_000, &[(0, 200_000_000), (110, -5_000_000)]);
    tell(&mut dev, &h);
    assert!(!changed(&notified(&mut p, &mut dev), e).contains(&en::PROP_HELD_STEP));

    // The clock's figure creeps (the two rates differ): within 1 ms it is the same step, read
    // as first read, so that what a controller read can still be accepted; nothing is raised.
    lock(&core).set_steps_held(3_500, &[(0, 200_000_900), (110, -5_000_000)]);
    tell(&mut dev, &h);
    assert!(!changed(&notified(&mut p, &mut dev), e).contains(&en::PROP_HELD_STEP));
    assert_eq!(held(&mut p, &mut dev).by_ns, 200_000_000);
    // Further off, it is another step: read anew and raised; and back.
    lock(&core).set_steps_held(3_600, &[(0, 203_000_000), (110, -5_000_000)]);
    tell(&mut dev, &h);
    assert!(changed(&notified(&mut p, &mut dev), e).contains(&en::PROP_HELD_STEP));
    assert_eq!(held(&mut p, &mut dev).by_ns, 203_000_000);
    assert_eq!(
        accept(&mut p, &mut dev, 200_000_000),
        Err(OcaStatus::ParameterOutOfRange),
        "no longer the step held"
    );
    lock(&core).set_steps_held(3_700, &[(0, 200_000_000), (110, -5_000_000)]);

    // Another step than the one held is not accepted.
    assert_eq!(
        accept(&mut p, &mut dev, 1),
        Err(OcaStatus::ParameterOutOfRange)
    );
    assert!(lock(&core).step_accepts().is_empty());

    accept(&mut p, &mut dev, 200_000_000).unwrap();
    {
        let c = lock(&core);
        assert_eq!(c.step_accepts(), [(0, 200_000_000)]);
        let line = c.history().newest(1)[0].line.clone();
        assert!(
            line.contains("accepted") && line.contains("200.0 ms") && line.contains("domain 0"),
            "{line}"
        );
    }
    // The other domain's is the one held now, as a controller reads it.
    assert_eq!(
        held(&mut p, &mut dev),
        HeldStepEntry {
            held: true,
            by_ns: -5_000_000
        }
    );
    // The engine has not yet given it to the clock: it waits, and its alert stands.
    lock(&core).set_steps_held(4_000, &[(0, 200_000_000), (110, -5_000_000)]);
    assert_eq!(lock(&core).step_accepts(), [(0, 200_000_000)]);
    assert_eq!(alerts_of(&mut p, &mut dev, e, AlertKind::StepHeld).len(), 2);
    // Given: the clock holds it no longer, and nothing waits.
    lock(&core).set_steps_held(5_000, &[(110, -5_000_000)]);
    assert!(lock(&core).step_accepts().is_empty());
    assert_eq!(alerts_of(&mut p, &mut dev, e, AlertKind::StepHeld).len(), 1);
    accept(&mut p, &mut dev, -5_000_000).unwrap();
    assert_eq!(held(&mut p, &mut dev), HeldStepEntry::default());
    lock(&core).set_steps_held(6_000, &[]);
    assert!(lock(&core).step_accepts().is_empty());
    assert_eq!(held(&mut p, &mut dev), HeldStepEntry::default());
}

/// A pinned engine fixes its patch, not its clock: a held step is still accepted there.
/// Any program on the network could call DisableNotifications (OcaSubscriptionManager 3.3)
/// and silence the engine for every page and phone for as long as it stayed connected. Until
/// there are roles (F4) the engine refuses it to every session; the caller carries on, and
/// notifications go on for all.
#[test]
fn disable_notifications_is_refused_and_notifications_go_on() {
    let d = Dir::new("no-quiet");
    let core = open(&d);
    let (mut dev, _, _, mut p, h) = rig(&core);
    let e = engine_ono(&h);
    subscribe(&mut p, &mut dev, e, CHANGED);
    let manager = anyway_control_device::model::object_numbers::SUBSCRIPTION_MANAGER;
    assert_eq!(
        p.call::<_, ()>(&mut dev, manager, sm::DISABLE_NOTIFICATIONS, &()),
        Err(OcaStatus::PermissionDenied)
    );
    // The same session goes on: it may still ask for them to be on, and call anything else.
    p.call::<_, ()>(&mut dev, manager, sm::RE_ENABLE_NOTIFICATIONS, &())
        .unwrap();
    // And a change is still told.
    lock(&core).set_steps_held(2_000, &[(0, 7_000_000)]);
    tell(&mut dev, &h);
    let told = notified(&mut p, &mut dev);
    assert!(
        changed(&told, e).contains(&en::PROP_HELD_STEP),
        "a change is still told after the refused call: {:?}",
        changed(&told, e)
    );
}

#[test]
fn a_pinned_engine_refuses_to_accept_a_held_step() {
    let d = Dir::new("held-step-pinned");
    let core: Shared = Arc::new(Mutex::new(Core::open(
        Store::at(d.file()).with_mode(crate::store::Mode::Pinned),
        None,
        "Anyway Route test",
        None,
        vec!["Out 1".into()],
        true,
        0,
        1_000,
    )));
    let (mut dev, _, _, mut p, h) = rig(&core);
    let e = engine_ono(&h);
    lock(&core).set_steps_held(2_000, &[(0, 7_000_000)]);
    // Until secure control (F4) every session may administer: on an engine someone pinned,
    // a peer of its subnet must not release a step that, before, took someone at the machine.
    assert_eq!(
        p.call::<_, ()>(&mut dev, e, en::ACCEPT_HELD_STEP, &(7_000_000i64,)),
        Err(OcaStatus::Locked)
    );
    assert!(lock(&core).step_accepts().is_empty());
    assert_eq!(lock(&core).step_held(), Some(7_000_000), "still held");
}

/// GetLatencies gives each send the delay of the input it is fed from, and nothing while no input
/// is open: a delay not known is never given as none.
#[test]
fn a_controller_reads_how_long_after_its_capture_a_send_leaves() {
    use anyway_control_face::wire::LatencyEntry;
    let d = Dir::new("input-delay");
    let core = open_sending(&d);
    let (mut dev, t, x, mut p, _) = rig(&core);
    for (name, inputs) in [("Stage mix", &[1u16, 2][..]), ("Desk", &[3][..])] {
        let send = send_ep(name, inputs);
        add(&mut p, &mut dev, t, &send, EpState::Running).unwrap();
    }
    let mut read = || -> Vec<LatencyEntry> {
        let (all,) = p.call(&mut dev, x, dv::GET_LATENCIES, &()).unwrap();
        all
    };
    assert_eq!(read(), []);
    let of = |endpoint, us| LatencyEntry {
        endpoint,
        kind: numbers::latency_kind::INPUT,
        us,
    };
    core.lock().unwrap().input_delay_us = Some(12_000);
    assert_eq!(read(), [of(1, 12_000), of(2, 12_000)]);
    core.lock().unwrap().input_delay_us = Some(25_000);
    assert_eq!(read(), [of(1, 25_000), of(2, 25_000)]);
}

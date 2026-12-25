// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

use std::collections::HashMap;
use std::fs;
use std::path::PathBuf;

use anyway_control_nmos::is04::Registration;
use serde::Serialize;
use serde_json::{json, Value};

use super::*;
use crate::core::{Identity, NewPatch, NewSend};
use crate::patch::{Follow, MapEntry, PathEntry};
use crate::send_state::SendRules;
use crate::store::Store;

// ---- The AMWA schemas (tests/amwa-schemas), with boon (draft-04, `$ref` across files). ----

pub const IS04: &str = "is-04-v1.3.3";

fn fixtures() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/amwa-schemas")
}

pub struct Validator {
    set: String,
    compiler: boon::Compiler,
    schemas: boon::Schemas,
    compiled: HashMap<String, boon::SchemaIndex>,
}

fn url(set: &str, file: &str) -> String {
    format!("http://amwa.fixtures.invalid/{set}/schemas/{file}")
}

impl Validator {
    pub fn new(set: &str) -> Validator {
        let mut compiler = boon::Compiler::new();
        compiler.set_default_draft(boon::Draft::V4);
        compiler.enable_format_assertions();
        let dir = fixtures().join(set).join("schemas");
        for e in fs::read_dir(&dir).unwrap() {
            let p = e.unwrap().path();
            let name = p.file_name().unwrap().to_str().unwrap().to_string();
            let v: Value = serde_json::from_slice(&fs::read(&p).unwrap()).unwrap();
            compiler.add_resource(&url(set, &name), v).unwrap();
        }
        Validator {
            set: set.into(),
            compiler,
            schemas: boon::Schemas::new(),
            compiled: HashMap::new(),
        }
    }

    pub fn validate(&mut self, schema: &str, v: &Value) -> Result<(), String> {
        let i = match self.compiled.get(schema) {
            Some(i) => *i,
            None => {
                let i = self
                    .compiler
                    .compile(&url(&self.set, schema), &mut self.schemas)
                    .unwrap_or_else(|e| panic!("{} {schema}: {e:#}", self.set));
                self.compiled.insert(schema.into(), i);
                i
            }
        };
        self.schemas.validate(v, i).map_err(|e| format!("{e:#}"))
    }

    pub fn check<T: Serialize + ?Sized>(&mut self, schema: &str, v: &T) {
        let v = serde_json::to_value(v).unwrap();
        if let Err(e) = self.validate(schema, &v) {
            panic!(
                "{} {schema}: {e}\n{}",
                self.set,
                serde_json::to_string_pretty(&v).unwrap()
            );
        }
    }
}

/// Every resource, each list and each registration body, against the IS-04 v1.3.3 schemas.
pub fn check_is04(r: &NodeResources) {
    let mut v = Validator::new(IS04);
    v.check("node.json", &r.node);
    for d in &r.devices {
        v.check("device.json", d);
    }
    for s in &r.sources {
        v.check("source.json", s);
        v.check("source_audio.json", s);
    }
    for f in &r.flows {
        v.check("flow.json", f);
        v.check("flow_audio_raw.json", f);
    }
    for s in &r.senders {
        v.check("sender.json", s);
    }
    for x in &r.receivers {
        v.check("receiver.json", x);
        v.check("receiver_audio.json", x);
    }
    v.check("devices.json", &r.devices);
    v.check("sources.json", &r.sources);
    v.check("flows.json", &r.flows);
    v.check("senders.json", &r.senders);
    v.check("receivers.json", &r.receivers);
    for reg in r.registrations() {
        v.check("registrationapi-resource-post-request.json", &reg);
    }
}

// ---- An engine. ----

struct Dir(PathBuf);
impl Dir {
    fn new(tag: &str) -> Dir {
        let d =
            std::env::temp_dir().join(format!("anyway-route-nmos-{}-{tag}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        fs::create_dir_all(&d).unwrap();
        Dir(d)
    }
    fn file(&self) -> PathBuf {
        self.0.join("patch.toml")
    }
}
impl Drop for Dir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

const AID: [u8; 16] = [0x5a; 16];

fn open(d: &Dir, outputs: usize) -> Core {
    let mut c = Core::open_with(
        Store::at(d.file()),
        None,
        NewPatch {
            // The default send, on the virtual card's inputs.
            card: Some(crate::patch::CardKind::Virtual),
            name: "Studio A".into(),
            device: Some("Example Output".into()),
            outputs: (1..=outputs).map(|n| format!("Out {n}")).collect(),
            input_device: Some("Example Input".into()),
            inputs: (1..=4).map(|n| format!("Mic {n}")).collect(),
            send_name: "studio-a".into(),
        },
        SendRules::default(),
        true,
        0,
        1_000,
    );
    c.set_identity(Identity { aid: AID, caps: 0 });
    c
}

fn settings() -> NodeSettings {
    NodeSettings {
        address: "192.0.2.10".parse().unwrap(),
        port: DEFAULT_PORT,
        hostname: Some("studio-a".into()),
        interfaces: vec![NodeInterface {
            name: "en0".into(),
            mac: [0x02, 0, 0, 0, 0, 0x01],
        }],
        own_clock: false,
        aes70_tcp: Some(65000),
        aes70_ws: Some(65001),
        connection_api: true,
        ncp: true,
        second_address: None,
    }
}

fn subscribe(c: &mut Core, name: &str, outputs: &[u16]) -> u32 {
    let id = c.patch().next_id();
    c.add(
        0,
        1_000,
        Subscription {
            id,
            label: name.into(),
            name: name.into(),
            identity: None,
            follow: None,
            enabled: true,
            last_ptp: false,
            redundant_set: 0,
            map: outputs
                .iter()
                .enumerate()
                .map(|(i, &o)| MapEntry {
                    output: o,
                    channel: i as u16 + 1,
                })
                .collect(),
            paths: vec![PathEntry {
                endpoint: id,
                sdp: None,
            }],
        },
    )
    .unwrap()
}

fn t(secs: u64) -> TaiTime {
    TaiTime::new(secs, 0).unwrap()
}

// ---- Tests. ----

#[test]
fn an_engine_is_one_node_one_device_a_sender_per_send_and_a_receiver_per_output_pair() {
    let d = Dir::new("shape");
    let c = open(&d, 5);
    let r = describe(&c, &settings());
    assert_eq!(r.devices.len(), 1);
    // The new patch's default send.
    assert_eq!(c.patch().sends.len(), 1);
    assert_eq!((r.sources.len(), r.flows.len(), r.senders.len()), (1, 1, 1));
    let labels: Vec<&str> = r.receivers.iter().map(|x| x.core.label.as_str()).collect();
    assert_eq!(labels, ["Out 1-2", "Out 3-4", "Out 5"]);
    assert_eq!(r.receivers[2].core.description, "Out 5");
    assert_eq!(r.receivers[0].core.description, "Out 1, Out 2");
    let dev = &r.devices[0];
    assert_eq!(dev.node_id, r.node.core.id);
    assert_eq!(dev.senders, vec![r.senders[0].core.id]);
    assert_eq!(dev.receivers.len(), 3);
    assert_eq!(dev.core.label, "Studio A");
    assert_eq!(r.node.href, "http://192.0.2.10:3212/");
    // The send's channels carry the inputs' names.
    let ch: Vec<&str> = r.sources[0]
        .channels
        .iter()
        .map(|c| c.label.as_str())
        .collect();
    assert_eq!(ch, ["Mic 1", "Mic 2"]);
    assert_eq!(r.flows[0].media_type, "audio/L24");
    assert_eq!(r.flows[0].bit_depth, 24);
    assert_eq!(r.sources[0].clock_name.as_deref(), Some(PTP_CLOCK));
    assert_eq!(
        r.senders[0].manifest_href.as_deref(),
        Some(
            format!(
                "http://192.0.2.10:3212/x-nmos/connection/v1.1/single/senders/{}/transportfile",
                r.senders[0].core.id
            )
            .as_str()
        )
    );
    // Without the Connection API: the device core's /sdp/ path, or nothing.
    let mut s = settings();
    s.connection_api = false;
    let send = c.patch().sends[0].id;
    assert_eq!(
        describe(&c, &s).senders[0].manifest_href,
        Some(format!("http://192.0.2.10:65001/sdp/{send}"))
    );
    s.aes70_ws = None;
    assert_eq!(describe(&c, &s).senders[0].manifest_href, None);
    check_is04(&r);
}

#[test]
fn a_send_to_a_unicast_address_is_neither_described_nor_routed_over_is05() {
    use std::net::{Ipv4Addr, SocketAddr, SocketAddrV4};
    let d = Dir::new("unicast");
    let mut c = open(&d, 2);
    let before = describe(&c, &settings());
    let phone: SocketAddr = "192.0.2.7:50123".parse().unwrap();
    let id = c
        .add_unicast_send(
            0,
            1_000,
            NewSend {
                name: "Phone".into(),
                sources: vec![1],
                enabled: true,
            },
            SocketAddrV4::new(Ipv4Addr::new(192, 0, 2, 7), 50004),
            phone,
        )
        .unwrap();
    assert_eq!(c.patch().sends.len(), 2);
    let r = describe(&c, &settings());
    // The default send alone: no Sender, Flow or Source for the phone's.
    assert_eq!(
        (r.senders.len(), r.flows.len(), r.sources.len()),
        (
            before.senders.len(),
            before.flows.len(),
            before.sources.len()
        )
    );
    assert!(r.senders.iter().all(|s| s.core.label != "Phone"));
    assert_eq!(r.devices[0].senders, before.devices[0].senders);
    // IS-05 cannot move it, nor turn it off: it is not NMOS's.
    let to = (Ipv4Addr::new(239, 69, 1, 2), 5004);
    assert!(matches!(
        c.route_send_to(10, 2_000, id, to, false),
        Err(crate::core::Refused::Patch(crate::patch::PatchError::UnknownId(n))) if n == id
    ));
    let held = c.patch().send(id).unwrap();
    assert_eq!(
        (held.group, held.port, held.enabled),
        (Ipv4Addr::new(192, 0, 2, 7), 50004, true)
    );
}

#[test]
fn every_resource_meets_the_is04_v1_3_schemas_in_every_shape() {
    let d = Dir::new("schemas");
    let mut c = open(&d, 4);
    // No outputs, no sends, no clock, no interface, no AES70: still valid.
    let mut bare = settings();
    bare.interfaces.clear();
    bare.hostname = None;
    bare.aes70_tcp = None;
    bare.aes70_ws = None;
    bare.connection_api = false;
    check_is04(&describe(&c, &bare));
    // Two sends, a subscription, a second interface, an own-clock send.
    c.add_send(
        0,
        1_000,
        NewSend {
            name: "Talkback: B".into(),
            sources: vec![3],
            enabled: false,
        },
    )
    .unwrap();
    subscribe(&mut c, "Program", &[1, 2]);
    let mut s = settings();
    s.own_clock = true;
    s.interfaces.push(NodeInterface {
        name: "en1".into(),
        mac: [0x02, 0, 0, 0, 0, 0x02],
    });
    let r = describe(&c, &s);
    assert_eq!(r.senders.len(), 2);
    assert_eq!(r.receivers[0].interface_bindings, ["en0", "en1"]);
    assert_eq!(r.sources[1].clock_name.as_deref(), Some(OWN_CLOCK));
    check_is04(&r);
}

#[test]
fn the_validator_refuses_what_the_schemas_refuse() {
    // Without this, a validator that passed everything would pass the tests above.
    let d = Dir::new("refuse");
    let c = open(&d, 2);
    let r = describe(&c, &settings());
    let mut v = Validator::new(IS04);
    let mut node = serde_json::to_value(&r.node).unwrap();
    assert!(v.validate("node.json", &node).is_ok());
    node["version"] = json!("1.5");
    assert!(v.validate("node.json", &node).is_err());
    let mut sender = serde_json::to_value(&r.senders[0]).unwrap();
    sender["id"] = json!("3B8BE755-08FF-452B-B217-C9151EB21193");
    assert!(v.validate("sender.json", &sender).is_err());
}

#[test]
fn bcp_002_tags_name_the_product_and_group_each_resource() {
    let d = Dir::new("tags");
    let c = open(&d, 2);
    let r = describe(&c, &settings());
    let tag = |core: &ResourceCore, k: &str| -> Vec<String> {
        core.tags.get(k).cloned().unwrap_or_default()
    };
    assert_eq!(
        tag(&r.node.core, bcp002::ASSET_MANUFACTURER),
        ["Anyway Audio"]
    );
    assert_eq!(
        tag(&r.devices[0].core, bcp002::ASSET_PRODUCT),
        ["Anyway Route"]
    );
    assert_eq!(
        tag(&r.devices[0].core, bcp002::ASSET_INSTANCE_ID),
        [r.node.core.id.to_string()]
    );
    let send = &c.patch().sends[0].name;
    assert_eq!(
        tag(&r.senders[0].core, bcp002::GROUPHINT),
        [format!("{}:Audio", bcp002::component(send))]
    );
    assert_eq!(
        tag(&r.receivers[0].core, bcp002::GROUPHINT),
        ["Outputs:Out 1-2"]
    );
}

#[test]
fn ids_are_the_device_cores_and_survive_restarts_renames_and_format_changes() {
    let d = Dir::new("ids");
    let mut c = open(&d, 2);
    let r1 = describe(&c, &settings());
    assert_eq!(
        *r1.node.core.id.as_bytes(),
        anyway_control_face::id::nmos_node_id(&AID),
        "the node ID is the device core's NMOS node ID of the device ID"
    );
    let send = c.patch().sends[0].id;
    c.rename_send(0, 1_000, send, "Renamed".into()).unwrap();
    let r2 = describe(&c, &settings());
    assert_eq!(r2.senders[0].core.id, r1.senders[0].core.id);
    assert_eq!(r2.senders[0].core.label, "Renamed");
    drop(c);
    // The same patch file and device ID, opened again.
    let c = open(&d, 2);
    let r3 = describe(&c, &settings());
    assert_eq!(r3.node.core.id, r1.node.core.id);
    assert_eq!(r3.senders[0].core.id, r1.senders[0].core.id);
    assert_eq!(r3.receivers[0].core.id, r1.receivers[0].core.id);
    // Another engine (another device ID) has other IDs.
    let mut other = open(&Dir::new("ids-other"), 2);
    other.set_identity(Identity {
        aid: [0x11; 16],
        caps: 0,
    });
    assert_ne!(describe(&other, &settings()).node.core.id, r1.node.core.id);
}

#[test]
fn a_receiver_is_whichever_subscription_holds_its_first_output() {
    let d = Dir::new("receivers");
    let mut c = open(&d, 4);
    let r = describe(&c, &settings());
    assert!(r.receivers.iter().all(|x| !x.subscription.active));
    let id = subscribe(&mut c, "Program", &[3, 4]);
    let r = describe(&c, &settings());
    assert!(!r.receivers[0].subscription.active);
    assert!(r.receivers[1].subscription.active);
    assert_eq!(r.receivers[1].subscription.sender_id, None);
    c.set_enabled(0, 1_000, id, false).unwrap();
    assert!(!describe(&c, &settings()).receivers[1].subscription.active);
    assert_eq!(holder(c.patch(), 3).map(|s| s.id), Some(id));
    assert_eq!(holder(c.patch(), 1).map(|s| s.id), None);
    assert_eq!((receiver_of(1), receiver_of(2), receiver_of(5)), (1, 1, 5));
    assert_eq!((receiver_of(0), receiver_of(u16::MAX)), (0, u16::MAX));
}

#[test]
fn a_mono_subscription_on_the_pairs_second_output_is_its_receiver() {
    let d = Dir::new("mono");
    let mut c = open(&d, 4);
    let id = subscribe(&mut c, "Talkback", &[4]);
    assert_eq!(holder(c.patch(), 3).map(|s| s.id), Some(id));
    assert!(describe(&c, &settings()).receivers[1].subscription.active);
    // The first output's holder comes first when two share the pair.
    let first = subscribe(&mut c, "Program", &[3]);
    assert_eq!(holder(c.patch(), 3).map(|s| s.id), Some(first));
}

#[test]
fn a_receiver_is_bound_to_each_interface_and_a_sender_to_the_first() {
    let d = Dir::new("bindings");
    let c = open(&d, 2);
    let r = describe(&c, &settings());
    assert_eq!(r.receivers[0].interface_bindings, ["en0"]);
    assert_eq!(r.senders[0].interface_bindings, ["en0"]);
    let mut s = settings();
    s.interfaces.push(NodeInterface {
        name: "en1".into(),
        mac: [0x02, 0, 0, 0, 0, 0x02],
    });
    let r = describe(&c, &s);
    assert_eq!(r.receivers[0].interface_bindings, ["en0", "en1"]);
    assert_eq!(r.senders[0].interface_bindings, ["en0"]);
}

#[test]
fn a_send_of_an_encoding_raw_audio_cannot_describe_is_left_out() {
    let d = Dir::new("encoding");
    let c = open(&d, 2);
    assert_eq!(bit_depth("AM824"), None);
    assert_eq!((bit_depth("l16"), bit_depth("L24")), (Some(16), Some(24)));
    assert_eq!(describe(&c, &settings()).flows[0].bit_depth, 24);
}

#[test]
fn the_ptp_clock_names_its_grandmaster_and_meets_the_schema() {
    use crate::network::{ClockQuality, ClockRole, ClockState};
    let d = Dir::new("clock");
    let mut c = open(&d, 2);
    c.set_clock(ClockState {
        role: ClockRole::Following,
        locked: true,
        leader: Some("00-1D-C1-FF-FE-12-34-56".into()),
        leader_quality: Some(ClockQuality {
            priority1: 128,
            class: 6,
            accuracy: 0x21,
            variance: 0x4e5d,
        }),
        ..ClockState::default()
    });
    let r = describe(&c, &settings());
    let v = serde_json::to_value(&r.node).unwrap();
    assert_eq!(
        v["clocks"][0],
        json!({"name": "clk0", "ref_type": "ptp", "traceable": true, "version": "IEEE1588-2008",
               "gmid": "00-1d-c1-ff-fe-12-34-56", "locked": true})
    );
    check_is04(&r);
    // Leading: its own identity; a class other than 6 is not traceable.
    c.set_clock(ClockState {
        role: ClockRole::Leading,
        locked: true,
        own_identity: Some("02-00-00-FF-FE-00-00-01".into()),
        ..ClockState::default()
    });
    let v = serde_json::to_value(describe(&c, &settings()).node).unwrap();
    assert_eq!(v["clocks"][0]["gmid"], "02-00-00-ff-fe-00-00-01");
    assert_eq!(v["clocks"][0]["traceable"], false);
    // An identity that does not read: clk0 stays, internal.
    c.set_clock(ClockState {
        role: ClockRole::Following,
        leader: Some("not a clock".into()),
        ..ClockState::default()
    });
    let v = serde_json::to_value(describe(&c, &settings()).node).unwrap();
    assert_eq!(
        v["clocks"][0],
        json!({"name": "clk0", "ref_type": "internal"})
    );
}

#[test]
fn versions_stay_while_unchanged_and_rise_when_a_resource_changes() {
    let d = Dir::new("versions");
    let mut c = open(&d, 2);
    let mut first = describe(&c, &settings());
    let all = Versions::carry(None, &mut first, t(100));
    assert_eq!(all.changed.len(), 1 + 1 + 1 + 1 + 1 + 1);
    assert!(matches!(all.changed[0], Registration::Node(_)));
    assert_eq!(first.node.core.version, t(100));

    // Nothing changed: no version moves, nothing to register.
    let mut same = describe(&c, &settings());
    assert!(Versions::carry(Some(&first), &mut same, t(200)).is_empty());
    assert_eq!(same, first);

    // A subscription on outputs 1-2: only that Receiver changes.
    subscribe(&mut c, "Program", &[1, 2]);
    let mut next = describe(&c, &settings());
    let ch = Versions::carry(Some(&same), &mut next, t(300));
    assert_eq!(ch.changed.len(), 1);
    assert!(matches!(&ch.changed[0], Registration::Receiver(r) if r.core.version == t(300)));
    assert_eq!(next.senders[0].core.version, t(100));

    // A change in the same nanosecond still rises (strictly later).
    let send = c.patch().sends[0].id;
    c.set_send_enabled(0, 1_000, send, false).unwrap();
    let mut later = describe(&c, &settings());
    Versions::carry(Some(&next), &mut later, t(50));
    assert!(later.senders[0].core.version > next.senders[0].core.version);

    // A send removed: its Sender, Flow and Source go, the Device changes.
    c.remove_send(0, 1_000, send).unwrap();
    let mut gone = describe(&c, &settings());
    let ch = Versions::carry(Some(&later), &mut gone, t(400));
    assert_eq!(
        ch.removed,
        vec![
            later.senders[0].core.id,
            later.flows[0].core.id,
            later.sources[0].core.id
        ]
    );
    assert!(ch
        .changed
        .iter()
        .any(|r| matches!(r, Registration::Device(_))));
}

#[test]
fn a_stand_in_mac_is_locally_administered_and_stable() {
    let m = stand_in_mac(&[0xff; 16]);
    assert_eq!(m[0] & 0x03, 0x02);
    assert_eq!(m, stand_in_mac(&[0xff; 16]));
}

// ---- IS-05: the Connection API on the core. ----

mod is05 {
    use std::sync::atomic::AtomicU64;
    use std::sync::{Arc, Mutex};

    use anyway_control_nmos::api::{Api, Cors, Request};
    use anyway_control_nmos::is05::{PortOrAuto, ReceiverLeg};

    use super::super::connection::*;
    use super::*;
    use crate::core::{lock, Shared};
    use crate::patch::MAX_SDP;

    pub(super) const DESK: &str = "v=0\r\no=- 1 1 IN IP4 192.0.2.20\r\ns=Desk A\r\nc=IN IP4 239.69.1.2/32\r\nt=0 0\r\na=source-filter: incl IN IP4 239.69.1.2 192.0.2.20\r\nm=audio 5004 RTP/AVP 98\r\na=rtpmap:98 L24/48000/2\r\na=ptime:1\r\na=ts-refclk:ptp=IEEE1588-2008:00-1D-C1-FF-FE-12-34-56:0\r\na=mediaclk:direct=0\r\n";

    struct Node {
        core: Shared,
        settings: NodeSettings,
        api: Api,
        served: Served,
        edits: Arc<AtomicU64>,
        activated: Activated,
        find: Option<Arc<dyn FindTransportFile>>,
        /// The engine's clock, in milliseconds.
        now_ms: Arc<AtomicU64>,
        _dir: Dir,
    }

    impl Node {
        fn new(name: &str, outputs: usize) -> Node {
            Node::with(name, outputs, settings())
        }

        fn with(name: &str, outputs: usize, settings: NodeSettings) -> Node {
            let d = Dir::new(name);
            let core = Arc::new(Mutex::new(open(&d, outputs)));
            let snap = snapshot(&lock(&core), &settings);
            let mut api = Api::new(snap.resources.clone(), Cors::default());
            let mut served = Served::default();
            sync(&mut api, &mut served, snap, t(10));
            Node {
                core,
                settings,
                api,
                served,
                edits: Arc::new(AtomicU64::new(0)),
                activated: Activated::default(),
                find: None,
                now_ms: Arc::new(AtomicU64::new(0)),
                _dir: d,
            }
        }

        fn face(&self) -> CoreFace {
            CoreFace {
                core: self.core.clone(),
                settings: self.settings.clone(),
                now: {
                    let now_ms = self.now_ms.clone();
                    Arc::new(move || {
                        let now = now_ms.load(std::sync::atomic::Ordering::SeqCst);
                        (now, now + 2_000)
                    })
                },
                tai: Arc::new(|| t(20)),
                edits: self.edits.clone(),
                known: Default::default(),
                activated: self.activated.clone(),
                who: CoreFace::source(Some("192.0.2.99:40000".parse().unwrap())),
                find: self.find.clone(),
            }
        }

        fn call(&mut self, method: &str, target: &str, body: Option<Value>) -> (u16, Value) {
            let body = body.map(|b| b.to_string()).unwrap_or_default();
            // As a controller on the network sends it: the API refuses a change with no Host,
            // and one whose body is not said to be JSON.
            let req = Request::new(method, target)
                .with_host("192.0.2.10:3212")
                .with_json(body.as_bytes());
            let mut face = self.face();
            let r = self.api.handle(&req, t(20), &mut face);
            settle(&mut self.api, &self.activated);
            let v = serde_json::from_slice(&r.body).unwrap_or(Value::Null);
            (r.status, v)
        }

        fn sync(&mut self, at: u64) -> Synced {
            let snap = snapshot(&lock(&self.core), &self.settings);
            sync(&mut self.api, &mut self.served, snap, t(at))
        }

        fn receiver(&self, i: usize) -> Uuid {
            self.api.resources().receivers[i].core.id
        }

        fn sender(&self, i: usize) -> Uuid {
            self.api.resources().senders[i].core.id
        }
    }

    fn immediate() -> Value {
        json!({"mode": "activate_immediate"})
    }

    #[test]
    fn a_receiver_activated_with_an_sdp_is_a_subscription_to_that_stream_on_its_outputs() {
        let mut n = Node::new("rx", 4);
        let rx = n.receiver(1);
        let sender = "8d1d7b7c-0b3c-4d63-9f2c-6f9d5a0e1b11";
        let (status, body) = n.call(
            "PATCH",
            &format!("/x-nmos/connection/v1.1/single/receivers/{rx}/staged"),
            Some(json!({
                "sender_id": sender,
                "master_enable": true,
                "activation": immediate(),
                "transport_file": {"data": DESK, "type": "application/sdp"},
            })),
        );
        assert_eq!(status, 200, "{body}");
        Validator::new("is-05-v1.1.2").check("receiver-response-schema.json", &body);
        {
            let c = lock(&n.core);
            let s = c.patch().subscriptions.last().unwrap();
            assert_eq!(s.name, "Desk A");
            assert!(s.enabled);
            assert_eq!(
                s.map,
                [
                    MapEntry {
                        output: 3,
                        channel: 1
                    },
                    MapEntry {
                        output: 4,
                        channel: 2
                    }
                ]
            );
            assert_eq!(s.paths[0].sdp.as_deref(), Some(DESK));
        }
        assert_eq!(n.edits.load(std::sync::atomic::Ordering::SeqCst), 1);
        let (_, active) = n.call(
            "GET",
            &format!("/x-nmos/connection/v1.1/single/receivers/{rx}/active"),
            None,
        );
        assert_eq!(active["sender_id"], sender);
        assert_eq!(active["master_enable"], true);
        let leg = &active["transport_params"][0];
        assert_eq!(leg["multicast_ip"], "239.69.1.2");
        assert_eq!(leg["source_ip"], "192.0.2.20");
        assert_eq!(leg["interface_ip"], "192.0.2.10");
        assert_eq!(leg["destination_port"], 5004);
        Validator::new("is-05-v1.1.2").check("receiver-response-schema.json", &active);
        // The refresh keeps what IS-05 set, and IS-04 shows it.
        let before = n.api.resources().receivers[1].core.version;
        let synced = n.sync(30);
        let r = &n.api.resources().receivers[1];
        assert_eq!(
            r.subscription.sender_id.map(|u| u.to_string()).as_deref(),
            Some(sender)
        );
        assert!(r.subscription.active);
        assert!(r.core.version >= before);
        assert!(synced.queued.is_empty());
        let (_, active) = n.call(
            "GET",
            &format!("/x-nmos/connection/v1.1/single/receivers/{rx}/active"),
            None,
        );
        assert_eq!(active["sender_id"], sender);
        check_is04(n.api.resources());
    }

    #[test]
    fn master_enable_false_disables_and_a_change_from_elsewhere_clears_the_sender_id() {
        let mut n = Node::new("rxoff", 2);
        let rx = n.receiver(0);
        let target = format!("/x-nmos/connection/v1.2/single/receivers/{rx}/staged");
        let (s, _) = n.call(
            "PATCH",
            &target,
            Some(
                json!({"sender_id": "8d1d7b7c-0b3c-4d63-9f2c-6f9d5a0e1b11", "master_enable": true,
                         "activation": immediate(),
                         "transport_file": {"data": DESK, "type": "application/sdp"}}),
            ),
        );
        assert_eq!(s, 200);
        n.sync(30);
        let (s, body) = n.call(
            "PATCH",
            &target,
            Some(json!({"master_enable": false, "activation": immediate()})),
        );
        assert_eq!(s, 200, "{body}");
        let id = lock(&n.core).patch().subscriptions[0].id;
        assert!(!lock(&n.core).patch().subscriptions[0].enabled);
        // Enabled again, with no transport file: the subscription there is enabled.
        let (s, _) = n.call(
            "PATCH",
            &target,
            Some(json!({"master_enable": true, "activation": immediate()})),
        );
        assert_eq!(s, 200);
        assert!(lock(&n.core).patch().subscriptions[0].enabled);
        n.sync(40);
        // Disabled from the page: /active follows, and the sender_id IS-05 set is let go.
        lock(&n.core).set_enabled(0, 3_000, id, false).unwrap();
        n.sync(50);
        let (_, active) = n.call(
            "GET",
            &format!("/x-nmos/connection/v1.2/single/receivers/{rx}/active"),
            None,
        );
        assert_eq!(active["master_enable"], false);
        assert_eq!(active["sender_id"], Value::Null);
        assert!(!n.api.resources().receivers[0].subscription.active);
        Validator::new("is-05-v1.2.0").check("receiver-response-schema.json", &active);
    }

    #[test]
    fn a_receiver_with_nothing_to_receive_or_a_bad_sdp_is_refused_and_nothing_changes() {
        let mut n = Node::new("rxbad", 2);
        let rx = n.receiver(0);
        let target = format!("/x-nmos/connection/v1.1/single/receivers/{rx}/staged");
        let (s, body) = n.call(
            "PATCH",
            &target,
            Some(json!({"master_enable": true, "activation": immediate()})),
        );
        // No transport file, none held and no group to look for one at: IS-05's 500.
        assert_eq!(s, 500, "{body}");
        let (s, _) = n.call(
            "PATCH",
            &target,
            Some(json!({"master_enable": true, "activation": immediate(),
                         "transport_file": {"data": "not an sdp", "type": "application/sdp"}})),
        );
        assert_eq!(s, 400);
        let (s, _) = n.call(
            "PATCH",
            &target,
            Some(json!({"transport_file": {"data": "x".repeat(MAX_SDP + 1), "type": "application/sdp"}})),
        );
        assert_eq!(s, 400);
        assert!(lock(&n.core).patch().subscriptions.is_empty());
    }

    #[test]
    fn a_sender_is_enabled_disabled_and_sent_to_another_group_that_can_be_sent_to() {
        let mut n = Node::new("tx", 2);
        let tx = n.sender(0);
        let send = lock(&n.core).patch().sends[0].clone();
        let target = format!("/x-nmos/connection/v1.1/single/senders/{tx}/staged");
        let (s, body) = n.call(
            "PATCH",
            &target,
            Some(json!({"master_enable": false, "activation": immediate()})),
        );
        assert_eq!(s, 200, "{body}");
        Validator::new("is-05-v1.1.2").check("sender-response-schema.json", &body);
        assert!(!lock(&n.core).patch().sends[0].enabled);
        let (s, _) = n.call(
            "PATCH",
            &target,
            Some(json!({"master_enable": true, "activation": immediate()})),
        );
        assert_eq!(s, 200);
        assert!(lock(&n.core).patch().sends[0].enabled);
        // A group in the control block, a port PTP uses: refused at staging, nothing staged.
        for bad in [
            json!({"transport_params": [{"destination_ip": "224.0.1.129"}]}),
            json!({"transport_params": [{"destination_port": 319}]}),
            json!({"transport_params": [{"destination_ip": "192.0.2.50"}]}),
        ] {
            let (s, body) = n.call("PATCH", &target, Some(bad.clone()));
            assert_eq!(s, 400, "{bad} {body}");
        }
        assert_eq!(lock(&n.core).patch().sends[0].group, send.group);
        // auto: the send's own; staged keeps `auto`, /active shows what it is.
        let (s, body) = n.call(
            "PATCH",
            &target,
            Some(json!({"transport_params": [{"destination_ip": "auto"}], "activation": immediate()})),
        );
        assert_eq!(s, 200, "{body}");
        assert_eq!(body["transport_params"][0]["destination_ip"], "auto");
        let (_, active) = n.call(
            "GET",
            &format!("/x-nmos/connection/v1.1/single/senders/{tx}/active"),
            None,
        );
        assert_eq!(
            active["transport_params"][0]["destination_ip"],
            send.group.to_string()
        );
        // Another group and port: the send goes there.
        let (s, body) = n.call(
            "PATCH",
            &target,
            Some(json!({"receiver_id": "8d1d7b7c-0b3c-4d63-9f2c-6f9d5a0e1b11",
                         "transport_params": [{"destination_ip": "239.70.1.1", "destination_port": 5010}],
                         "activation": immediate()})),
        );
        assert_eq!(s, 200, "{body}");
        {
            let c = lock(&n.core);
            let sent = &c.patch().sends[0];
            assert_eq!(
                (sent.group.to_string(), sent.port),
                ("239.70.1.1".to_string(), 5010)
            );
        }
        // IS-05 shows the receiver_id a controller gave. IS-04 has null, whatever was given
        // ("Behaviour: Nodes": only a unicast Sender names its Receiver, and the engine's NMOS
        // Senders are multicast): in what is registered at once, and after each pass.
        let given = "8d1d7b7c-0b3c-4d63-9f2c-6f9d5a0e1b11";
        let path = format!("/x-nmos/connection/v1.1/single/senders/{tx}/active");
        let registered = take_changed(&mut n.api);
        assert!(
            !registered.is_empty(),
            "registered again: its port is another"
        );
        for r in &registered {
            if let Registration::Sender(s) = r {
                assert_eq!(s.subscription.receiver_id, None);
                assert!(s.subscription.active);
            }
        }
        for pass in 0..2 {
            let s4 = &n.api.resources().senders[0];
            assert_eq!(s4.subscription.receiver_id, None, "pass {pass}");
            assert!(s4.subscription.active);
            let (_, active) = n.call("GET", &path, None);
            assert_eq!(active["receiver_id"], given, "pass {pass}");
            n.sync(30 + pass);
        }
        let (_, c) = n.call(
            "GET",
            &format!("/x-nmos/connection/v1.1/single/senders/{tx}/constraints"),
            None,
        );
        assert_eq!(
            c[0].as_object().unwrap().keys().collect::<Vec<_>>(),
            [
                "destination_ip",
                "destination_port",
                "rtp_enabled",
                "source_ip",
                "source_port"
            ]
        );
        Validator::new("is-05-v1.1.2").check("constraints-schema.json", &c);
        // A sender's destination_ip is a multicast group a send may use, not any value.
        assert!(
            c[0]["destination_ip"]["pattern"].is_string(),
            "{}",
            c[0]["destination_ip"]
        );
    }

    #[test]
    fn a_receivers_transport_params_are_written_into_its_sdp_and_read_back() {
        let mut n = Node::new("rxparams", 2);
        let rx = n.receiver(0);
        let target = format!("/x-nmos/connection/v1.1/single/receivers/{rx}/staged");
        let (s, _) = n.call(
            "PATCH",
            &target,
            Some(json!({"master_enable": true, "activation": immediate(),
                         "transport_file": {"data": DESK, "type": "application/sdp"}})),
        );
        assert_eq!(s, 200);
        // Another port and group, no transport file: the subscription's SDP is rewritten.
        let (s, body) = n.call(
            "PATCH",
            &target,
            Some(json!({"transport_params": [{"destination_port": 5020, "multicast_ip": "239.69.9.9"}],
                         "activation": immediate()})),
        );
        assert_eq!(s, 200, "{body}");
        let stored = lock(&n.core).patch().subscriptions[0].paths[0]
            .sdp
            .clone()
            .unwrap();
        assert!(stored.contains("239.69.9.9"), "{stored}");
        assert!(stored.contains("m=audio 5020 "), "{stored}");
        let (_, active) = n.call(
            "GET",
            &format!("/x-nmos/connection/v1.1/single/receivers/{rx}/active"),
            None,
        );
        assert_eq!(active["transport_params"][0]["destination_port"], 5020);
        assert_eq!(active["transport_params"][0]["multicast_ip"], "239.69.9.9");
        assert_eq!(active["master_enable"], true);
        // A unicast address is not a group to join.
        let (s, _) = n.call(
            "PATCH",
            &target,
            Some(json!({"transport_params": [{"multicast_ip": "192.0.2.70"}], "activation": immediate()})),
        );
        assert_eq!(s, 400);
    }

    #[test]
    fn a_receiver_with_nothing_in_the_patch_is_parked_with_what_is05_set() {
        let mut n = Node::new("parked", 2);
        let rx = n.receiver(0);
        let (s, body) = n.call(
            "PATCH",
            &format!("/x-nmos/connection/v1.2/single/receivers/{rx}/staged"),
            Some(json!({"sender_id": "8d1d7b7c-0b3c-4d63-9f2c-6f9d5a0e1b11",
                         "transport_params": [{"destination_port": 5030, "multicast_ip": "239.69.3.3"}],
                         "activation": immediate()})),
        );
        assert_eq!(s, 200, "{body}");
        assert!(lock(&n.core).patch().subscriptions.is_empty());
        n.sync(30);
        let (_, active) = n.call(
            "GET",
            &format!("/x-nmos/connection/v1.2/single/receivers/{rx}/active"),
            None,
        );
        assert_eq!(active["master_enable"], false);
        assert_eq!(active["transport_params"][0]["destination_port"], 5030);
        assert_eq!(active["transport_params"][0]["interface_ip"], "192.0.2.10");
        assert_eq!(active["sender_id"], "8d1d7b7c-0b3c-4d63-9f2c-6f9d5a0e1b11");
        Validator::new("is-05-v1.2.0").check("receiver-response-schema.json", &active);
        // IS-04 names no Sender while parked.
        let r = &n.api.resources().receivers[0];
        assert_eq!(r.subscription.sender_id, None);
        assert!(!r.subscription.active);
        // Enabled with no transport file: none is found for 239.69.3.3:5030, refused (500);
        // still parked.
        let (s, _) = n.call(
            "PATCH",
            &format!("/x-nmos/connection/v1.2/single/receivers/{rx}/staged"),
            Some(json!({"master_enable": true, "activation": immediate()})),
        );
        assert_eq!(s, 500);
        assert!(lock(&n.core).patch().subscriptions.is_empty());
    }

    #[test]
    fn a_receiver_whose_enabling_was_refused_can_still_be_parked() {
        let mut n = Node::new("failpark", 2);
        let rx = n.receiver(0);
        let target = format!("/x-nmos/connection/v1.1/single/receivers/{rx}/staged");
        let (s, b) = n.call("PATCH", &target, Some(json!({"master_enable": true, "sender_id": "8d1d7b7c-0b3c-4d63-9f2c-6f9d5a0e1b11", "transport_params": [{"multicast_ip": "233.252.0.1"}]})));
        assert_eq!(s, 200, "{b}");
        let (s, b) = n.call("PATCH", &target, Some(json!({"activation": immediate()})));
        assert_eq!(s, 500, "{b}");
        let (s, b) = n.call("PATCH", &target, Some(json!({"master_enable": false})));
        assert_eq!(s, 200, "{b}");
        let (s, b) = n.call("PATCH", &target, Some(json!({"activation": immediate()})));
        assert_eq!(s, 200, "{b}");
    }

    #[test]
    fn every_connection_answer_meets_the_is05_schemas_in_both_versions() {
        let mut n = Node::new("schemas05", 3);
        let (tx, rx) = (n.sender(0), n.receiver(0));
        for (v, set) in [("v1.1", "is-05-v1.1.2"), ("v1.2", "is-05-v1.2.0")] {
            let mut val = Validator::new(set);
            for (kind, id, schema) in [
                ("senders", tx, "sender-response-schema.json"),
                ("receivers", rx, "receiver-response-schema.json"),
            ] {
                let base = format!("/x-nmos/connection/{v}/single/{kind}/{id}");
                for (path, schema) in [
                    ("staged", schema),
                    ("active", schema),
                    ("constraints", "constraints-schema.json"),
                    ("transporttype", "transporttype-response-schema.json"),
                ] {
                    let (s, body) = n.call("GET", &format!("{base}/{path}"), None);
                    if s == 200 {
                        val.check(schema, &body);
                    } else {
                        panic!("{base}/{path}: {s} {body}");
                    }
                }
            }
        }
    }

    #[test]
    fn a_send_removed_leaves_the_connection_api_and_the_rest_keep_their_staging() {
        let mut n = Node::new("gone", 2);
        lock(&n.core)
            .add_send(
                0,
                1_000,
                NewSend {
                    name: "Talkback".into(),
                    sources: vec![2],
                    enabled: true,
                },
            )
            .unwrap();
        n.sync(30);
        assert_eq!(n.served.senders.len(), 2);
        let (keep, gone) = (n.sender(1), n.sender(0));
        // Stage something on the one that stays.
        let (s, _) = n.call(
            "PATCH",
            &format!("/x-nmos/connection/v1.1/single/senders/{keep}/staged"),
            Some(json!({"master_enable": false})),
        );
        assert_eq!(s, 200);
        let first = lock(&n.core).patch().sends[0].id;
        lock(&n.core).remove_send(0, 2_000, first).unwrap();
        n.sync(40);
        assert_eq!(n.served.senders.len(), 1);
        let (s, _) = n.call(
            "GET",
            &format!("/x-nmos/connection/v1.1/single/senders/{gone}/staged"),
            None,
        );
        assert_eq!(s, 404);
        let (_, staged) = n.call(
            "GET",
            &format!("/x-nmos/connection/v1.1/single/senders/{keep}/staged"),
            None,
        );
        assert_eq!(staged["master_enable"], false);
        let (_, list) = n.call("GET", "/x-nmos/connection/v1.1/single/senders/", None);
        assert_eq!(list, json!([format!("{keep}/")]));
    }

    /// The history's lines about an endpoint (edits; not the device's notices).
    fn history_len(n: &Node) -> usize {
        lock(&n.core)
            .history()
            .ring()
            .lines()
            .filter(|l| l.endpoint != 0)
            .count()
    }

    #[test]
    fn only_a_change_of_what_is_received_is_another_activation() {
        let mut n = Node::new("receives", 2);
        let rx = n.receiver(0);
        let mut activate =
            |sender: Option<&str>, sdp: &str| {
                let (s, body) = n.call(
                "PATCH",
                &format!("/x-nmos/connection/v1.1/single/receivers/{rx}/staged"),
                Some(json!({"master_enable": true, "sender_id": sender, "activation": immediate(),
                            "transport_file": {"data": sdp, "type": "application/sdp"}})),
            );
                assert_eq!(s, 200, "{body}");
                let active = n.api.receiver_active(rx).unwrap();
                // The clock of these tests stands still, and the number is of the time.
                assert!(taken(active).is_some());
                receives(&active.params)
            };
        let first = activate(None, DESK);
        let id = "8d1d7b7c-0b3c-4d63-9f2c-6f9d5a0e1b11";
        let origin = DESK.lines().find(|l| l.starts_with("o=")).unwrap();
        let moved_on = DESK.replace(origin, "o=- 1 99 IN IP4 192.0.2.20");
        let more_text = format!("{DESK}a=x-anything:1\r\n");
        assert_ne!(moved_on, DESK);
        for (sender, sdp) in [
            (None, DESK),
            (Some(id), DESK),
            (None, moved_on.as_str()),
            (None, more_text.as_str()),
        ] {
            assert_eq!(activate(sender, sdp), first, "{sender:?} {sdp}");
        }
        for (from, to) in [
            ("239.69.1.2", "239.69.1.3"),
            ("audio 5004", "audio 5006"),
            ("L24/48000/2", "L24/48000/1"),
            ("L24/48000/2", "L16/48000/2"),
        ] {
            let sdp = DESK.replace(from, to);
            assert_ne!(sdp, DESK, "{from}");
            assert_ne!(activate(None, &sdp), first, "{to}");
        }
    }

    #[test]
    fn a_leg_that_is_off_is_not_received() {
        use anyway_control_nmos::is05::{PortOrAuto, ReceiverLeg, ReceiverStaged, TransportFile};
        let leg = |on: bool, port: u16| ReceiverLeg {
            multicast_ip: Some(Some("239.69.1.2".parse().unwrap())),
            destination_port: Some(PortOrAuto::Port(port)),
            rtp_enabled: Some(on),
            ..ReceiverLeg::default()
        };
        let of = |first: ReceiverLeg, second: ReceiverLeg| {
            receives(&ReceiverStaged {
                sender_id: None,
                master_enable: true,
                transport_file: TransportFile::default(),
                transport_params: vec![first, second],
            })
        };
        let one = of(leg(true, 5004), leg(false, 5004));
        assert_eq!(of(leg(true, 5004), leg(false, 5006)), one);
        assert_ne!(of(leg(true, 5006), leg(false, 5004)), one);
        assert_ne!(of(leg(true, 5004), leg(true, 5004)), one);
    }

    #[test]
    fn an_activation_is_one_edit_and_one_history_line() {
        let mut n = Node::new("one", 2);
        let rx = n.receiver(0);
        let at = history_len(&n);
        let (s, body) = n.call(
            "PATCH",
            &format!("/x-nmos/connection/v1.1/single/receivers/{rx}/staged"),
            Some(json!({"master_enable": true, "activation": immediate(),
                        "transport_file": {"data": DESK, "type": "application/sdp"}})),
        );
        assert_eq!(s, 200, "{body}");
        assert_eq!(history_len(&n), at + 1);
        // Turned off and on again: a line for each, whoever does it to win time.
        for on in [false, true] {
            let at = history_len(&n);
            let (s, body) = n.call(
                "PATCH",
                &format!("/x-nmos/connection/v1.1/single/receivers/{rx}/staged"),
                Some(json!({"master_enable": on, "activation": immediate()})),
            );
            assert_eq!(s, 200, "{body}");
            assert_eq!(history_len(&n), at + 1);
        }
        // A send moved and disabled at once: one line too.
        let tx = n.sender(0);
        let at = history_len(&n);
        let (s, body) = n.call(
            "PATCH",
            &format!("/x-nmos/connection/v1.1/single/senders/{tx}/staged"),
            Some(json!({"master_enable": false, "activation": immediate(),
                        "transport_params": [{"destination_ip": "239.70.1.2", "destination_port": 5012}]})),
        );
        assert_eq!(s, 200, "{body}");
        assert_eq!(history_len(&n), at + 1);
        let send = lock(&n.core).patch().sends[0].clone();
        assert_eq!(
            (send.group.to_string(), send.port, send.enabled),
            ("239.70.1.2".into(), 5012, false)
        );
        // The same again changes nothing and moves nothing.
        let edits = n.edits.load(std::sync::atomic::Ordering::SeqCst);
        let (s, _) = n.call(
            "PATCH",
            &format!("/x-nmos/connection/v1.1/single/senders/{tx}/staged"),
            Some(json!({"master_enable": false, "activation": immediate()})),
        );
        assert_eq!(s, 200);
        assert_eq!(history_len(&n), at + 1);
        assert_eq!(n.edits.load(std::sync::atomic::Ordering::SeqCst), edits);
    }

    #[test]
    fn a_group_another_send_uses_is_refused_and_nothing_changes() {
        let mut n = Node::new("dup", 2);
        {
            let mut c = lock(&n.core);
            c.add_send(
                0,
                1_500,
                crate::core::NewSend {
                    name: "second".into(),
                    sources: vec![1, 2],
                    enabled: true,
                },
            )
            .unwrap();
        }
        n.sync(15);
        let (taken, before) = {
            let c = lock(&n.core);
            (c.patch().sends[1].group, c.patch().clone())
        };
        let tx = n.sender(0);
        let (s, body) = n.call(
            "PATCH",
            &format!("/x-nmos/connection/v1.1/single/senders/{tx}/staged"),
            Some(json!({"master_enable": false, "activation": immediate(),
                        "transport_params": [{"destination_ip": taken.to_string()}]})),
        );
        assert_eq!(s, 400, "{body}");
        assert_eq!(lock(&n.core).patch(), &before);
    }

    #[test]
    fn a_receiver_is_refused_a_group_or_port_the_engine_does_not_join_when_staged() {
        let mut n = Node::new("rxbad", 2);
        let rx = n.receiver(0);
        let target = format!("/x-nmos/connection/v1.1/single/receivers/{rx}/staged");
        let ptp = DESK
            .replace("239.69.1.2", "224.0.1.129")
            .replace("m=audio 5004", "m=audio 319");
        let before = lock(&n.core).patch().clone();
        for body in [
            json!({"transport_file": {"data": ptp, "type": "application/sdp"}}),
            json!({"transport_file": {"data": DESK, "type": "application/sdp"},
                   "transport_params": [{"multicast_ip": "224.0.0.251"}]}),
            json!({"transport_file": {"data": DESK, "type": "application/sdp"},
                   "transport_params": [{"destination_port": 9875}]}),
            json!({"transport_params": [{"multicast_ip": "224.0.1.129"}]}),
        ] {
            let (s, answer) = n.call("PATCH", &target, Some(body.clone()));
            assert_eq!(s, 400, "{body} {answer}");
        }
        assert_eq!(lock(&n.core).patch(), &before);
    }

    #[test]
    fn a_receiver_parked_with_an_sdp_keeps_it_and_is_enabled_without_one() {
        let mut n = Node::new("park", 2);
        let rx = n.receiver(0);
        let target = format!("/x-nmos/connection/v1.1/single/receivers/{rx}/staged");
        let (s, body) = n.call(
            "PATCH",
            &target,
            Some(json!({"master_enable": false, "activation": immediate(),
                        "transport_file": {"data": DESK, "type": "application/sdp"}})),
        );
        assert_eq!(s, 200, "{body}");
        n.sync(30);
        let (_, active) = n.call(
            "GET",
            &format!("/x-nmos/connection/v1.1/single/receivers/{rx}/active"),
            None,
        );
        assert_eq!(active["transport_file"]["data"], DESK);
        let (s, body) = n.call(
            "PATCH",
            &target,
            Some(json!({"master_enable": true, "activation": immediate(),
                        "transport_file": {"data": null, "type": null}})),
        );
        assert_eq!(s, 200, "{body}");
        let c = lock(&n.core);
        let sub = &c.patch().subscriptions[0];
        assert!(sub.enabled);
        assert_eq!(sub.name, "Desk A");
    }

    #[test]
    fn a_change_from_elsewhere_leaves_what_a_controller_staged() {
        let mut n = Node::new("stagedkeep", 2);
        let tx = n.sender(0);
        let target = format!("/x-nmos/connection/v1.1/single/senders/{tx}/staged");
        let (s, body) = n.call(
            "PATCH",
            &target,
            Some(json!({"transport_params": [{"destination_port": 5010}]})),
        );
        assert_eq!(s, 200, "{body}");
        let id = lock(&n.core).patch().sends[0].id;
        let enabled = lock(&n.core).patch().sends[0].enabled;
        lock(&n.core)
            .set_send_enabled(0, 3_000, id, !enabled)
            .unwrap();
        n.sync(30);
        let (_, staged) = n.call("GET", &target, None);
        assert_eq!(staged["transport_params"][0]["destination_port"], 5010);
        let (_, active) = n.call(
            "GET",
            &format!("/x-nmos/connection/v1.1/single/senders/{tx}/active"),
            None,
        );
        assert_eq!(active["master_enable"], !enabled);
    }

    /// IS-05: an immediate activation answers "once the transport parameters have been
    /// applied". A send that reopens on the activation answers when the runner has reported
    /// its new description, so the transport file read right after is the new one, not a 404
    /// (AMWA nmos-testing IS-05-01 test_25 and test_27, run against a real registry,
    /// 2026-12-20).
    #[test]
    fn a_sender_activated_answers_once_its_send_has_reopened_with_the_new_description() {
        use crate::send_state::{LinkKind, PtpState, SendAction, SendFine, SendReport};
        use anyway_control_nmos::api::{Face, TransportFileAnswer};
        use std::sync::atomic::Ordering;
        let mut n = Node::new("txreopen", 2);
        {
            let mut c = lock(&n.core);
            c.send_link(0, 1_000, LinkKind::Wired);
            c.send_clock(0, 1_000, PtpState::Following);
            c.send_source(0, 1_000, Some(2));
            c.take_send_actions();
        }
        let tx = n.sender(0);
        let id = lock(&n.core).patch().sends[0].id;
        // The runner: on an open, reports it sending, with its description, 40 ms later.
        let core = n.core.clone();
        let stop = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let stopping = stop.clone();
        let runner = std::thread::spawn(move || {
            while !stopping.load(Ordering::SeqCst) {
                let acts = lock(&core).take_send_actions();
                for a in acts {
                    if let SendAction::Open { spec } = a {
                        std::thread::sleep(std::time::Duration::from_millis(40));
                        let sdp = format!(
                            "v=0\r\ns=x\r\nc=IN IP4 {}/32\r\nt=0 0\r\nm=audio {} RTP/AVP 97\r\n",
                            spec.group, spec.port
                        );
                        lock(&core).send_report(
                            100,
                            1_000,
                            spec.id,
                            SendReport {
                                open: true,
                                sent: 1,
                                failed: 0,
                                resyncs: 0,
                                source_gaps: 0,
                                sdp: Some(sdp),
                                died: None,
                                generation: spec.generation,
                            },
                        );
                    }
                }
                std::thread::sleep(std::time::Duration::from_millis(2));
            }
        });
        let (s, body) = n.call(
            "PATCH",
            &format!("/x-nmos/connection/v1.1/single/senders/{tx}/staged"),
            Some(json!({"master_enable": true,
                         "transport_params": [{"destination_ip": "239.70.2.2", "destination_port": 5012}],
                         "activation": immediate()})),
        );
        assert_eq!(s, 200, "{body}");
        let file = n.face().sender_transport_file(tx).map(|a| match a {
            TransportFileAnswer::Sdp(b) => String::from_utf8(b).unwrap(),
            other => panic!("{other:?}"),
        });
        stop.store(true, Ordering::SeqCst);
        runner.join().unwrap();
        let file = file.expect("the transport file right after the activation's answer");
        assert!(file.contains("c=IN IP4 239.70.2.2/32"), "{file}");
        assert!(file.contains("m=audio 5012 "), "{file}");
        assert_eq!(
            lock(&n.core).send_state(id).unwrap().fine,
            SendFine::Sending
        );
    }

    /// A send that cannot open (no network) is not waited for: the answer comes at once.
    #[test]
    fn a_sender_that_cannot_open_is_not_waited_for() {
        let mut n = Node::new("txnowait", 2);
        let tx = n.sender(0);
        let t0 = std::time::Instant::now();
        let (s, body) = n.call(
            "PATCH",
            &format!("/x-nmos/connection/v1.1/single/senders/{tx}/staged"),
            Some(
                json!({"transport_params": [{"destination_ip": "239.70.2.3"}],
                         "activation": immediate()}),
            ),
        );
        assert_eq!(s, 200, "{body}");
        assert!(
            // Waiting for the send to open would take the whole open timeout.
            t0.elapsed() < connection::REOPEN_WAIT,
            "{:?}",
            t0.elapsed()
        );
    }

    #[test]
    fn a_senders_leg_cannot_be_turned_off_alone() {
        let mut n = Node::new("rtpoff", 2);
        let tx = n.sender(0);
        let target = format!("/x-nmos/connection/v1.1/single/senders/{tx}/staged");
        let (s, answer) = n.call(
            "PATCH",
            &target,
            Some(json!({"transport_params": [{"rtp_enabled": false}]})),
        );
        assert_eq!(s, 400, "{answer}");
    }

    #[test]
    fn master_enable_false_takes_the_pairs_outputs_from_a_wider_subscription() {
        let mut n = Node::new("wide", 4);
        let id = subscribe(&mut lock(&n.core), "Wide", &[1, 2, 3, 4]);
        n.sync(15);
        let rx = n.receiver(1);
        let (s, body) = n.call(
            "PATCH",
            &format!("/x-nmos/connection/v1.1/single/receivers/{rx}/staged"),
            Some(json!({"master_enable": false, "activation": immediate()})),
        );
        assert_eq!(s, 200, "{body}");
        let c = lock(&n.core);
        let sub = c.patch().get(id).unwrap();
        assert!(sub.enabled);
        assert_eq!(sub.map.iter().map(|m| m.output).collect::<Vec<_>>(), [1, 2]);
    }

    #[test]
    fn a_scheduled_activation_is_applied_when_it_comes_due() {
        let mut n = Node::new("sched", 2);
        let rx = n.receiver(0);
        let (s, body) = n.call(
            "PATCH",
            &format!("/x-nmos/connection/v1.2/single/receivers/{rx}/staged"),
            Some(json!({"master_enable": true,
                        "activation": {"mode": "activate_scheduled_relative", "requested_time": "2:0"},
                        "transport_file": {"data": DESK, "type": "application/sdp"}})),
        );
        assert_eq!(s, 202, "{body}");
        assert!(lock(&n.core).patch().subscriptions.is_empty());
        let mut face = n.face();
        assert!(n.api.poll(t(21), &mut face).is_empty());
        let done = n.api.poll(t(23), &mut face);
        assert_eq!(done.len(), 1);
        assert!(done[0].result.is_ok());
        assert_eq!(lock(&n.core).patch().subscriptions[0].name, "Desk A");
    }

    #[test]
    fn a_two_leg_receiver_takes_a_one_stream_transport_file() {
        let mut n = Node::with(
            "twoleg",
            2,
            NodeSettings {
                second_address: Some("198.51.100.10".parse().unwrap()),
                ..settings()
            },
        );
        let rx = n.receiver(0);
        let (s, body) = n.call(
            "PATCH",
            &format!("/x-nmos/connection/v1.1/single/receivers/{rx}/staged"),
            Some(json!({"master_enable": true, "activation": immediate(),
                        "transport_file": {"data": DESK, "type": "application/sdp"}})),
        );
        assert_eq!(s, 200, "{body}");
        let legs = body["transport_params"].as_array().unwrap();
        assert_eq!(legs.len(), 2);
        assert_eq!(legs[1]["rtp_enabled"], false);
        Validator::new("is-05-v1.1.2").check("receiver-response-schema.json", &body);
    }

    /// One stream sent twice (`a=group:DUP`), to a group on each of two networks.
    const TWICE: &str = "v=0\r\no=- 9 9 IN IP4 192.0.2.20\r\ns=Desk A\r\nt=0 0\r\na=group:DUP one two\r\nm=audio 5004 RTP/AVP 98\r\nc=IN IP4 239.69.1.2/32\r\na=rtpmap:98 L24/48000/2\r\na=ptime:1\r\na=ts-refclk:ptp=IEEE1588-2008:traceable\r\na=mediaclk:direct=0\r\na=mid:one\r\nm=audio 5006 RTP/AVP 98\r\nc=IN IP4 239.70.1.2/32\r\na=rtpmap:98 L24/48000/2\r\na=ptime:1\r\na=ts-refclk:ptp=IEEE1588-2008:traceable\r\na=mediaclk:direct=0\r\na=mid:two\r\n";

    fn two_legs(name: &str) -> Node {
        let second_address = Some("198.51.100.10".parse().unwrap());
        Node::with(
            name,
            2,
            NodeSettings {
                second_address,
                ..settings()
            },
        )
    }

    impl Node {
        /// Activates Receiver 0 at once with these keys.
        fn activate(&mut self, keys: Value) -> (u16, Value) {
            let rx = self.receiver(0);
            let mut body = json!({"master_enable": true, "activation": immediate()});
            for (k, v) in keys.as_object().unwrap() {
                body[k] = v.clone();
            }
            let target = format!("/x-nmos/connection/v1.1/single/receivers/{rx}/staged");
            self.call("PATCH", &target, Some(body))
        }
        fn active(&mut self) -> Value {
            let rx = self.receiver(0);
            let target = format!("/x-nmos/connection/v1.1/single/receivers/{rx}/active");
            let (s, body) = self.call("GET", &target, None);
            assert_eq!(s, 200);
            Validator::new("is-05-v1.1.2").check("receiver-response-schema.json", &body);
            body
        }
        /// The address of each path of the one subscription.
        fn paths(&self) -> Vec<String> {
            let c = lock(&self.core);
            let s = &c.patch().subscriptions[0];
            s.paths
                .iter()
                .map(|p| {
                    let i = anyway_stream_proto::sdp::Sdp::parse(p.sdp.as_deref().unwrap())
                        .unwrap()
                        .streams()
                        .remove(0);
                    format!("{}:{}", i.destination, i.port)
                })
                .collect()
        }
        /// The joins asked of the runner since the last call: whether each has a second path.
        fn joins(&self) -> Vec<bool> {
            let acts = lock(&self.core).take_actions();
            acts.iter()
                .filter_map(|a| match a {
                    crate::resolve::Action::Join { second, .. } => Some(second.is_some()),
                    _ => None,
                })
                .collect()
        }
    }

    fn sdp_file(sdp: &str) -> Value {
        json!({"data": sdp, "type": "application/sdp"})
    }

    #[test]
    fn a_second_leg_is_received_as_the_subscriptions_second_path() {
        let mut n = two_legs("second-leg");
        let (s, body) = n.activate(json!({"transport_file": sdp_file(TWICE)}));
        assert_eq!(s, 200, "{body}");
        assert_eq!(n.paths(), ["239.69.1.2:5004", "239.70.1.2:5006"]);
        assert_eq!(n.joins().last(), Some(&true), "joined on both");
        let legs = n.active()["transport_params"].clone();
        assert_eq!(legs[1]["rtp_enabled"], true);
        assert_eq!(legs[1]["multicast_ip"], "239.70.1.2");
        assert_eq!(legs[1]["destination_port"], 5006);
        assert_eq!(legs[1]["interface_ip"], "198.51.100.10");
        // Moved by its parameters: the path keeps its endpoint.
        let endpoint = |n: &Node| lock(&n.core).patch().subscriptions[0].paths[1].endpoint;
        let was = endpoint(&n);
        let (s, body) =
            n.activate(json!({"transport_params": [{}, {"multicast_ip": "239.70.1.9"}]}));
        assert_eq!(s, 200, "{body}");
        assert_eq!(n.paths(), ["239.69.1.2:5004", "239.70.1.9:5006"]);
        assert_eq!((endpoint(&n), n.joins().last()), (was, Some(&true)));
        // Turned off: one edit, one event, and received on the first alone.
        let at = lock(&n.core).events().len();
        let (s, body) = n.activate(json!({"transport_params": [{}, {"rtp_enabled": false}]}));
        assert_eq!(s, 200, "{body}");
        assert_eq!(n.paths(), ["239.69.1.2:5004"]);
        assert_eq!(n.joins(), [false]);
        {
            let c = lock(&n.core);
            assert_eq!(c.events().len(), at + 1);
            let last = c.events().newest(1).next().unwrap().kind.text();
            assert!(last.contains("second path removed"), "{last}");
        }
        assert_eq!(n.active()["transport_params"][1]["rtp_enabled"], false);
    }

    #[test]
    fn a_second_leg_is_given_by_its_parameters_or_refused() {
        let mut n = two_legs("leg-params");
        let file = sdp_file(DESK);
        // Turned on, and nothing says where it is: refused, and nothing is received.
        let (s, body) = n.activate(json!({"transport_file": file,
            "transport_params": [{}, {"rtp_enabled": true}]}));
        assert_eq!(s, 400, "{body}");
        assert!(lock(&n.core).patch().subscriptions.is_empty());
        // The first leg off with the second on is not something the engine does: said.
        let (s, _) = n.activate(json!({"transport_file": file,
            "transport_params": [{"rtp_enabled": false}, {}]}));
        assert_eq!(s, 400);
        // A group the engine does not join.
        let (s, _) = n.activate(json!({"transport_file": file,
            "transport_params": [{}, {"rtp_enabled": true, "multicast_ip": "224.0.1.129"}]}));
        assert_eq!(s, 400);
        let (s, body) = n.activate(json!({"transport_file": file,
            "transport_params": [{}, {"rtp_enabled": true, "multicast_ip": "239.70.1.2",
                "destination_port": 5008, "source_ip": null}]}));
        assert_eq!(s, 200, "{body}");
        assert_eq!(n.paths(), ["239.69.1.2:5004", "239.70.1.2:5008"]);
        assert_eq!(n.joins(), [true]);
        // Turned off and on again: both paths are kept, as the map is.
        let rx = n.receiver(0);
        let target = format!("/x-nmos/connection/v1.1/single/receivers/{rx}/staged");
        for on in [false, true] {
            let body = json!({"master_enable": on, "activation": immediate()});
            assert_eq!(n.call("PATCH", &target, Some(body)).0, 200);
            assert_eq!(n.paths().len(), 2, "{on}");
        }
    }

    #[test]
    fn two_streams_that_are_not_one_sent_twice_are_not_two_legs() {
        let mut n = two_legs("not-dup");
        let two = TWICE.replace("a=group:DUP one two\r\n", "");
        let (s, body) = n.activate(json!({"transport_file": sdp_file(&two)}));
        assert_eq!(s, 200, "{body}");
        assert_eq!(n.paths(), ["239.69.1.2:5004"]);
        assert_eq!(n.active()["transport_params"][1]["rtp_enabled"], false);
        // An engine on one network has one leg, and takes the first.
        let mut n = Node::new("one-net", 2);
        let (s, body) = n.activate(json!({"transport_file": sdp_file(TWICE)}));
        assert_eq!(s, 200, "{body}");
        assert_eq!(body["transport_params"].as_array().unwrap().len(), 1);
        assert_eq!(n.paths(), ["239.69.1.2:5004"]);
    }

    impl Node {
        fn at_ms(&self, ms: u64) {
            self.now_ms.store(ms, std::sync::atomic::Ordering::SeqCst);
        }
        /// The runner says subscription 1 plays.
        fn plays(&self, ms: u64) {
            self.plays_on(ms, crate::resolve::SecondPath::None);
        }
        /// The runner listens, and hears one stream on both paths, from these.
        fn hears(&self, ms: u64, from: [Option<std::net::Ipv4Addr>; 2]) {
            let mut report = Self::played(crate::resolve::SecondPath::None);
            (report.playing, report.packet_age_ms) = (false, None);
            report.look.number = ms;
            report.look.paths = from.map(|a| {
                let heard = |from| crate::resolve::Heard {
                    from,
                    packets: 100,
                    ssrc: 1,
                    sequence: 1,
                    timestamp: 48,
                };
                a.map(heard).into_iter().collect()
            });
            self.report(ms, report);
        }
        /// Subscription 1 plays, with what each path brings.
        fn plays_on(&self, ms: u64, second_path: crate::resolve::SecondPath) {
            self.report(ms, Self::played(second_path));
        }
        fn played(second_path: crate::resolve::SecondPath) -> crate::resolve::Report {
            crate::resolve::Report {
                joined: true,
                packet_age_ms: Some(0),
                playing: true,
                ptp: Some(false),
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
                counters: [0; 4],
                second_path,
                player: 1,
                look: Default::default(),
            }
        }
        fn report(&self, ms: u64, report: crate::resolve::Report) {
            let mut c = lock(&self.core);
            let id = c.patch().subscriptions[0].id;
            c.report(ms, ms + 2_000, id, report);
        }
    }

    #[test]
    fn the_same_activation_again_joins_the_stream_again_and_says_so() {
        let mut n = Node::new("again", 2);
        assert_eq!(n.activate(json!({"transport_file": sdp_file(DESK)})).0, 200);
        assert_eq!(n.joins(), [false]);
        n.plays(1_000);
        n.at_ms(10_000);
        let (at, patch) = (history_len(&n), lock(&n.core).patch().clone());
        assert_eq!(n.activate(json!({})).0, 200);
        assert_eq!(n.joins(), [false], "joined again");
        assert!(history_len(&n) > at);
        assert_eq!(lock(&n.core).patch(), &patch, "nothing else changes");
        // Off, and off again: nothing to join.
        for _ in 0..2 {
            assert_eq!(n.activate(json!({"master_enable": false})).0, 200);
        }
        assert!(n.joins().is_empty());
    }

    #[test]
    fn a_controller_that_repeats_itself_cannot_keep_a_stream_down() {
        let mut n = Node::new("repeats", 2);
        assert_eq!(n.activate(json!({"transport_file": sdp_file(DESK)})).0, 200);
        n.plays(500);
        n.joins();
        let at = history_len(&n);
        // Every 5 s for ten minutes, on a stream that plays: one break, at the first.
        let mut breaks = 0;
        for i in 1..=120 {
            n.at_ms(i * 5_000);
            assert_eq!(n.activate(json!({})).0, 200);
            breaks += n.joins().len();
            n.plays(i * 5_000 + 1_000);
        }
        assert_eq!(breaks, 1);
        assert!(history_len(&n) <= at + 6, "and the history is not filled");
        // Quiet for 30 s, then once: it acts again.
        n.at_ms(600_000 + 30_000);
        assert_eq!(n.activate(json!({})).0, 200);
        assert_eq!(n.joins().len(), 1);
        // A stream that does not play: again at most every 30 s, so it has time to come up.
        let mut n = Node::new("repeats-stuck", 2);
        assert_eq!(n.activate(json!({"transport_file": sdp_file(DESK)})).0, 200);
        n.joins();
        let mut tries = 0;
        for i in 1..=12 {
            n.at_ms(i * 5_000);
            assert_eq!(n.activate(json!({})).0, 200);
            tries += n.joins().len();
        }
        assert_eq!(tries, 2, "at 5 s and at 35 s");
    }

    /// A Receiver, and a Sender, held over the device's limit: `/active` and IS-04 never say it
    /// is active, and an activation that would have it run is an error and changes nothing.
    #[test]
    fn one_held_over_the_limit_is_not_active_and_cannot_be_activated() {
        use crate::profile::Profile;
        let mut n = Node::new("held", 20);
        {
            // Ten streams, a pair of outputs each, and five sends: a small device plays 8 and
            // sends 4.
            let mut c = lock(&n.core);
            for id in 2..=5 {
                let send = crate::core::NewSend {
                    name: format!("Send {id}"),
                    sources: vec![1],
                    enabled: true,
                };
                c.add_send(0, 1_423, send).unwrap();
            }
        }
        for i in 0..10 {
            let rx = n.receiver(i);
            let (s, body) = n.call(
                "PATCH",
                &format!("/x-nmos/connection/v1.1/single/receivers/{rx}/staged"),
                Some(json!({"master_enable": true, "activation": immediate(),
                            "transport_file": sdp_file(DESK)})),
            );
            assert_eq!(s, 200, "{body}");
        }
        let small = Core::open_with(
            Store::at(n._dir.file()).with_profile(Profile::Small),
            None,
            NewPatch {
                card: None,
                name: String::new(),
                device: None,
                outputs: Vec::new(),
                input_device: None,
                inputs: Vec::new(),
                send_name: String::new(),
            },
            SendRules::default(),
            true,
            0,
            2_000,
        );
        *lock(&n.core) = small;
        n.sync(30);
        let active = |r: &crate::nmos::NodeResources| -> (Vec<bool>, Vec<bool>) {
            let rx = r.receivers.iter().map(|r| r.subscription.active);
            (
                rx.collect(),
                r.senders.iter().map(|s| s.subscription.active).collect(),
            )
        };
        let mut eight = vec![true; 10];
        eight[8..].fill(false);
        let four = vec![true, true, true, true, false];
        assert_eq!(active(n.api.resources()), (eight, four));
        let patch = lock(&n.core).patch().clone();
        for (kind, id) in [("receivers", n.receiver(9)), ("senders", n.sender(4))] {
            let at = format!("/x-nmos/connection/v1.1/single/{kind}/{id}");
            let (_, now) = n.call("GET", &format!("{at}/active"), None);
            assert_eq!(now["master_enable"], false, "{kind}");
            let on = json!({"master_enable": true, "activation": immediate()});
            for _ in 0..2 {
                let (status, body) = n.call("PATCH", &format!("{at}/staged"), Some(on.clone()));
                assert_eq!(status, 423, "{body}");
                assert!(
                    body.to_string().contains("over this device's limit"),
                    "{body}"
                );
            }
            let (_, now) = n.call("GET", &format!("{at}/active"), None);
            assert_eq!(now["master_enable"], false, "{kind}");
        }
        assert_eq!(*lock(&n.core).patch(), patch);
        // One that plays is switched off: the next has its place, and is active.
        let rx = n.receiver(0);
        let (s, _) = n.call(
            "PATCH",
            &format!("/x-nmos/connection/v1.1/single/receivers/{rx}/staged"),
            Some(json!({"master_enable": false, "activation": immediate()})),
        );
        assert_eq!(s, 200);
        n.sync(40);
        let (rx, _) = active(n.api.resources());
        assert_eq!((rx[0], rx[8], rx[9]), (false, true, false));
    }

    #[test]
    fn a_senders_same_activation_again_opens_its_send_again() {
        use crate::send_state::{Close, LinkKind, PtpState, SendAction};
        let mut n = Node::new("send-again", 2);
        {
            let mut c = lock(&n.core);
            c.send_link(0, 2_000, LinkKind::Wired);
            c.send_source(0, 2_000, Some(4));
            c.send_clock(0, 2_000, PtpState::Following);
            c.take_send_actions();
        }
        let tx = n.sender(0);
        let target = format!("/x-nmos/connection/v1.1/single/senders/{tx}/staged");
        let again = |n: &mut Node, ms: u64| {
            n.at_ms(ms);
            let body = json!({"master_enable": true, "activation": immediate()});
            assert_eq!(n.call("PATCH", &target, Some(body)).0, 200);
            let acts = lock(&n.core).take_send_actions();
            let closed = |a: &SendAction| {
                matches!(
                    a,
                    SendAction::Close {
                        how: Close::LeaveAnnounced,
                        ..
                    }
                )
            };
            let opened = |a: &SendAction| matches!(a, SendAction::Open { .. });
            assert_eq!(acts.iter().any(closed), acts.iter().any(opened));
            acts.iter().filter(|a| opened(a)).count()
        };
        // Its first: the send is on already, on the session and group it has.
        let first = again(&mut n, 1_000);
        assert_eq!(first, 1);
        assert_eq!(again(&mut n, 6_000), 0);
        assert_eq!(again(&mut n, 40_000), 1);
        // Sent to A, B, then A at once: it ends at A, while repeats are held back.
        for (i, port) in [5010, 5010, 5012, 5010, 5010].into_iter().enumerate() {
            n.at_ms(41_000 + i as u64 * 100);
            let body = json!({"master_enable": true, "activation": immediate(),
                "transport_params": [{"destination_port": port}]});
            assert_eq!(n.call("PATCH", &target, Some(body)).0, 200);
            let c = lock(&n.core);
            let send = &c.patch().sends[0];
            assert_eq!(send.port, port);
        }
        let last = lock(&n.core).take_send_actions();
        let last = last.iter().rev().find_map(|a| match a {
            SendAction::Open { spec } => Some(spec.port),
            _ => None,
        });
        assert_eq!(last, Some(5010));
    }

    /// One of a few streams: `twice` sends it to a second group, on `n`'s own addresses, all
    /// different. 1 is another device's stream of the same name as 0; 4 is another stream of
    /// 0's device, which gives every stream the same origin and session number.
    fn stream_sdp(n: u8, twice: bool) -> String {
        let name = ["Desk A", "Desk A", "Desk B", "Desk C", "Desk D"][usize::from(n)];
        let media = |group: String, port: u16, mid: &str| {
            format!(
                "m=audio {port} RTP/AVP 98\r\nc=IN IP4 {group}/32\r\na=rtpmap:98 L24/48000/2\r\na=ptime:1\r\na=ts-refclk:ptp=IEEE1588-2008:traceable\r\na=mediaclk:direct=0\r\n{mid}"
            )
        };
        let o = if n == 4 { 0 } else { n };
        let head = format!("v=0\r\no=- 7{o} 1 IN IP4 192.0.2.2{o}\r\ns={name}\r\nt=0 0\r\n");
        let one = format!("239.69.10.{n}");
        if !twice {
            return head + &media(one, 5004, "");
        }
        head + "a=group:DUP one two\r\n"
            + &media(one, 5004, "a=mid:one\r\n")
            + &media(format!("239.70.10.{n}"), 5006, "a=mid:two\r\n")
    }

    fn streams_of(sdp: &str) -> Vec<anyway_stream_proto::sdp::StreamInfo> {
        anyway_stream_proto::sdp::Sdp::parse(sdp).unwrap().streams()
    }

    /// The stream, announced: with `move_second` its second leg at another group than its file
    /// says, and with a source filter, which its file has not.
    fn sighting(n: u8, twice: bool, move_second: bool) -> crate::resolve::Sighting {
        let mut streams = streams_of(&stream_sdp(n, twice)).into_iter();
        let mut stream = streams.next().unwrap();
        stream.source = move_second.then_some(stream.origin);
        let second = streams.next().map(|mut s| {
            if move_second {
                s.destination = std::net::Ipv4Addr::new(239, 70, 20, n);
            }
            s
        });
        crate::resolve::Sighting {
            stream,
            key: format!("sap 192.0.2.2{n} 7{n}"),
            heard_from: None,
            addresses: Vec::new(),
            second,
        }
    }

    /// The resolver's rules 20 to 22 as IS-05 sets them.
    #[test]
    fn a_stream_named_is_left_when_another_has_its_address_and_an_address_alone_is_not() {
        use crate::resolve::Sighting;
        let named = |n: &Node| {
            let c = lock(&n.core);
            let id = c.patch().subscriptions[0].id;
            c.state(id).unwrap().taken.clone()
        };
        let other = |at: &Sighting| {
            let mut s = at.clone();
            (s.stream.name, s.stream.session_id) = ("Dressing room".into(), 99);
            s.stream.origin = "192.0.2.99".parse().unwrap();
            s.key = "sap 192.0.2.99 99".into();
            s
        };
        let was = sighting(1, false, false);
        let (group, port) = (was.stream.destination, was.stream.port);
        let address = json!({"transport_params": [{"multicast_ip": group.to_string(), "destination_port": port}]});
        for (what, params, left) in [
            (
                "sdp",
                json!({"transport_file": sdp_file(&stream_sdp(1, false))}),
                true,
            ),
            ("address", address, false),
        ] {
            let mut n = Node::new(&format!("whose-{what}"), 2);
            lock(&n.core).found(1, 1, was.clone());
            let (s, body) = n.activate(params);
            assert_eq!(s, 200, "{body}");
            assert_eq!(n.joins().len(), 1);
            {
                let mut c = lock(&n.core);
                c.lost(2, 2, &was.key);
                c.found(3, 3, other(&was));
            }
            assert_eq!(
                named(&n).as_deref(),
                left.then_some("Dressing room"),
                "{what}"
            );
        }
    }

    #[test]
    fn another_devices_stream_of_the_same_name_a_controller_chose_is_no_unit_replaced() {
        let mut n = Node::new("chosen", 2);
        let give = |n: &mut Node, origin: &str| {
            let sdp = stream_sdp(1, false).replace("192.0.2.21", origin);
            assert!(sdp.contains(origin));
            assert_eq!(n.activate(json!({"transport_file": sdp_file(&sdp)})).0, 200);
        };
        give(&mut n, "192.0.2.21");
        n.plays(1_000);
        let unit = |n: &Node| lock(&n.core).patch().subscriptions[0].identity.clone();
        let replaced = |n: &Node| {
            let c = lock(&n.core);
            let id = c.patch().subscriptions[0].id;
            c.state(id).unwrap().flags.unit_replaced
        };
        // Known by what announces it, as any unit.
        lock(&n.core).found(1_100, 1_100, sighting(1, false, false));
        n.hears(1_150, [Some("192.0.2.21".parse().unwrap()), None]);
        n.plays(1_200);
        assert!(unit(&n).unwrap().contains("192.0.2.21/"), "{:?}", unit(&n));
        give(&mut n, "192.0.2.77");
        let mut other = sighting(1, false, false);
        other.stream.origin = "192.0.2.77".parse().unwrap();
        other.key = "sap 192.0.2.77 1".into();
        lock(&n.core).lost(1_300, 1_300, &sighting(1, false, false).key);
        lock(&n.core).found(1_400, 1_400, other);
        n.hears(1_450, [Some("192.0.2.77".parse().unwrap()), None]);
        n.plays(1_500);
        assert!(!replaced(&n));
        assert!(unit(&n).unwrap().contains("192.0.2.77/"), "{:?}", unit(&n));
    }

    /// A leg as /active writes one: its group, port and source filter.
    type LegAt = (std::net::Ipv4Addr, u16, Option<std::net::Ipv4Addr>);

    /// The runner's side: what each subscription was last told to join.
    /// (and how many joins were over the session that ran).
    #[derive(Default)]
    struct Told(HashMap<u32, (LegAt, Option<LegAt>)>, usize);

    impl Told {
        /// Takes the actions since the last call; how many joins there were.
        fn take(&mut self, n: &Node) -> usize {
            use crate::resolve::Action;
            let at = |s: &anyway_stream_proto::sdp::StreamInfo| (s.destination, s.port, s.source);
            let mut joins = 0;
            for a in lock(&n.core).take_actions() {
                match a {
                    Action::Join {
                        id,
                        stream,
                        second,
                        over_running,
                        ..
                    } => {
                        joins += 1;
                        self.1 += usize::from(over_running);
                        self.0.insert(id, (at(&stream), second.as_ref().map(at)));
                    }
                    Action::Leave { id } => {
                        self.0.remove(&id);
                    }
                    _ => {}
                }
            }
            joins
        }
        /// What Receiver 0's subscription is joined on, if it is.
        fn receiver(&self, n: &Node) -> Option<(LegAt, Option<LegAt>)> {
            let c = lock(&n.core);
            let id = held_by(c.patch(), 1)?.id;
            self.0.get(&id).copied()
        }
    }

    /// The legs /active shows as on.
    fn shown(n: &mut Node) -> Vec<Option<LegAt>> {
        let legs = n.active()["transport_params"].clone();
        let addr = |v: &Value| v.as_str().map(|a| a.parse().unwrap());
        legs.as_array()
            .unwrap()
            .iter()
            .map(|l| {
                (l["rtp_enabled"] == true && !l["multicast_ip"].is_null()).then(|| {
                    let port = l["destination_port"].as_u64().unwrap() as u16;
                    (
                        addr(&l["multicast_ip"]).unwrap(),
                        port,
                        addr(&l["source_ip"]),
                    )
                })
            })
            .collect()
    }

    impl Node {
        /// The engine started again on these interfaces: the patch is kept, NMOS's own is not.
        fn restarted(&mut self, second_address: Option<std::net::Ipv4Addr>) {
            self.settings.second_address = second_address;
            let snap = snapshot(&lock(&self.core), &self.settings);
            self.api = Api::new(snap.resources.clone(), Cors::default());
            self.served = Served::default();
            sync(&mut self.api, &mut self.served, snap, t(30));
        }
    }

    #[test]
    fn an_address_given_alone_stays_one_through_a_restart_and_a_turn_off_and_on() {
        let mut n = Node::new("bare", 2);
        let follow = |n: &Node| lock(&n.core).patch().subscriptions[0].follow;
        let seen = sighting(3, false, false);
        lock(&n.core).found(0, 2_000, seen.clone());
        let at = json!([{"multicast_ip": seen.stream.destination.to_string(),
                         "destination_port": seen.stream.port}]);
        assert_eq!(n.activate(json!({"transport_params": at})).0, 200);
        assert_eq!(follow(&n), Some(Follow::Address));
        n.restarted(None);
        for on in [false, true] {
            let (s, body) = n.activate(json!({"master_enable": on}));
            assert_eq!(s, 200, "{body}");
            assert_eq!(follow(&n), Some(Follow::Address), "on: {on}");
        }
        // A file names a device.
        let file = sdp_file(&any_stream(4, true, true));
        assert_eq!(n.activate(json!({"transport_file": file})).0, 200);
        assert_eq!(follow(&n), Some(Follow::Name));
    }

    #[test]
    fn a_second_legs_address_goes_with_its_stream() {
        let mut n = two_legs("leg-goes");
        let mut told = Told::default();
        let a =
            |n: &mut Node| n.activate(json!({"transport_file": sdp_file(&stream_sdp(0, true))}));
        assert_eq!(a(&mut n).0, 200);
        // B from a file of one leg: the leg is off, and A's group is gone from it.
        let b = sdp_file(&stream_sdp(2, false));
        let (s, body) = n.activate(json!({"transport_file": b}));
        assert_eq!(s, 200, "{body}");
        assert_eq!(body["transport_params"][1]["multicast_ip"], Value::Null);
        // Turned on with no address: refused, and B plays on alone.
        let on = json!({"transport_params": [{}, {"rtp_enabled": true}]});
        assert_eq!(n.activate(on.clone()).0, 400);
        told.take(&n);
        assert_eq!(told.receiver(&n).unwrap().1, None);
        // In one request, and with a stream of A's name from another device.
        for other in [2, 1] {
            assert_eq!(a(&mut n).0, 200);
            let file = sdp_file(&stream_sdp(other, false));
            let mut both = on.clone();
            both["transport_file"] = file;
            assert_eq!(n.activate(both).0, 400, "stream {other}");
        }
        // Started again on one network: A's second path goes when B takes A's place.
        assert_eq!(a(&mut n).0, 200);
        assert_eq!(n.paths().len(), 2);
        n.restarted(None);
        assert_eq!(n.activate(json!({"transport_file": b})).0, 200);
        assert_eq!(n.paths(), ["239.69.10.2:5004"]);
        told.take(&n);
        assert_eq!(told.receiver(&n).unwrap().1, None);
    }

    #[test]
    fn an_address_a_controller_gives_stands_against_the_announcement() {
        for (first, twice) in [(true, false), (false, true)] {
            let mut n = two_legs(&format!("stands{first}"));
            let mut told = Told::default();
            lock(&n.core).found(0, 2_000, sighting(0, twice, false));
            let file = sdp_file(&stream_sdp(0, twice));
            assert_eq!(n.activate(json!({"transport_file": file})).0, 200);
            n.plays(500);
            told.take(&n);
            let leg = json!({"multicast_ip": "239.99.1.1", "destination_port": 5010});
            let legs = if first {
                json!([leg, {}])
            } else {
                json!([{}, leg])
            };
            let (s, body) = n.activate(json!({"transport_params": legs}));
            assert_eq!(s, 200, "{body}");
            // Announced again as it was: the controller's address stands.
            lock(&n.core).found(600, 2_600, sighting(0, twice, false));
            told.take(&n);
            n.sync(40);
            let set = Some(("239.99.1.1".parse().unwrap(), 5010, None));
            let (one, two) = told.receiver(&n).unwrap();
            assert_eq!(if first { Some(one) } else { two }, set);
            assert_eq!(shown(&mut n)[usize::from(!first)], set);
        }
    }

    #[test]
    fn a_devices_other_stream_does_not_take_the_second_leg_of_the_first() {
        // Two streams of one device with one session number, and two that have the same name
        // as well: only their addresses tell them apart.
        let renamed = |twice| stream_sdp(4, twice).replace("Desk D", "Desk A");
        for same_name in [false, true] {
            let b = |twice| {
                if same_name {
                    renamed(twice)
                } else {
                    stream_sdp(4, twice)
                }
            };
            let mut n = two_legs(&format!("one-device{same_name}"));
            let mut told = Told::default();
            let a = sdp_file(&stream_sdp(0, true));
            assert_eq!(n.activate(json!({"transport_file": a})).0, 200);
            let (s, body) = n.activate(json!({"transport_file": sdp_file(&b(false)),
                "transport_params": [{}, {"rtp_enabled": true}]}));
            assert_eq!(s, 400, "{body}");
            // Found by its Sender's ID, sent once: the leg goes off, not to A's group.
            struct Only(String);
            impl FindTransportFile for Only {
                fn sender_sdp(&self, _: Uuid) -> Result<String, String> {
                    Ok(self.0.clone())
                }
            }
            n.find = Some(Arc::new(Only(b(false))));
            assert_eq!(n.activate(json!({"transport_file": a})).0, 200);
            let to = Uuid::new_v4([0x45; 16]);
            let (s, body) = n.activate(json!({"sender_id": to,
                "transport_file": {"data": null, "type": null}}));
            assert_eq!(s, 200, "{body}");
            told.take(&n);
            let (one, two) = told.receiver(&n).unwrap();
            assert_eq!((one.0.to_string().as_str(), two), ("239.69.10.4", None));
            // Started again on one network, B takes A's place: A's second path goes.
            assert_eq!(
                n.activate(json!({"sender_id": null, "transport_file": a}))
                    .0,
                200
            );
            n.restarted(None);
            let file = sdp_file(&b(false));
            assert_eq!(n.activate(json!({"transport_file": file})).0, 200);
            assert_eq!(n.paths(), ["239.69.10.4:5004"]);
        }
    }

    #[test]
    fn a_receiver_follows_its_sender_whatever_their_source_filters_say() {
        let from = Some(std::net::Ipv4Addr::new(192, 0, 2, 23));
        for (file, announced) in [(None, None), (from, None), (None, from), (from, from)] {
            let mut n = Node::new(&format!("follows{file:?}{announced:?}"), 2);
            let mut told = Told::default();
            let mut stream = streams_of(&stream_sdp(3, false)).remove(0);
            stream.source = file;
            let sdp = sdp_file(&stream.to_sdp());
            assert_eq!(n.activate(json!({"transport_file": sdp})).0, 200);
            n.plays(500);
            let mut seen = sighting(3, false, false);
            seen.stream.source = announced;
            lock(&n.core).found(600, 2_600, seen.clone());
            told.take(&n);
            assert_eq!(
                told.receiver(&n).unwrap().0 .2,
                file,
                "the filter given stands"
            );
            // The sender moves to another group.
            seen.stream.destination = std::net::Ipv4Addr::new(239, 69, 30, 3);
            seen.stream.session_version += 1;
            lock(&n.core).found(700, 2_700, seen);
            told.take(&n);
            let now = told.receiver(&n).unwrap().0;
            assert_eq!(now.0.to_string(), "239.69.30.3", "{file:?} {announced:?}");
        }
    }

    #[test]
    fn announcements_that_differ_in_their_filter_do_not_cut_a_playing_stream() {
        let mut n = Node::new("filter-flaps", 2);
        let mut told = Told::default();
        // Subscribed by name, as on the page.
        subscribe(&mut lock(&n.core), "Desk C", &[1]);
        let mut seen = sighting(3, false, false);
        lock(&n.core).found(0, 2_000, seen.clone());
        n.plays(500);
        told.take(&n);
        let mut joins = 0;
        for i in 0..40u64 {
            seen.stream.source = (i % 2 == 0).then_some(seen.stream.origin);
            seen.stream.session_version += 1;
            lock(&n.core).found(1_000 + i, 3_000 + i, seen.clone());
            joins += told.take(&n);
            n.sync(50 + i);
            assert_eq!(shown(&mut n)[0], told.receiver(&n).map(|r| r.0));
        }
        assert_eq!(joins, 0);
        // It falls silent, and only another filter is announced now: joined with that, and not
        // at each change, so that it has time to come up.
        seen.stream.source = Some(seen.stream.origin);
        lock(&n.core).found(2_000, 4_000, seen.clone());
        lock(&n.core).tick(6_000, 8_000);
        told.take(&n);
        assert_eq!(told.receiver(&n).unwrap().0 .2, seen.stream.source);
        let mut joins = 0;
        for i in 0..40u64 {
            seen.stream.source = (i % 2 == 0).then_some(seen.stream.origin);
            lock(&n.core).found(6_010 + i, 8_010 + i, seen.clone());
            joins += told.take(&n);
        }
        assert_eq!(joins, 0);
    }

    #[test]
    fn a_leg_that_is_down_is_joined_with_the_new_filter_while_the_other_plays() {
        use crate::resolve::{PathState, SecondPath};
        for leg in [0, 1] {
            let mut n = two_legs(&format!("leg-filter{leg}"));
            let mut told = Told::default();
            let file = sdp_file(&any_stream(3, true, true));
            assert_eq!(n.activate(json!({"transport_file": file})).0, 200);
            let mut seen = any_sighting(3, true, true, false);
            let old = seen.stream.source;
            let new = Some(std::net::Ipv4Addr::new(192, 0, 2, 82));
            // Joined with the filters announced, both paths playing.
            lock(&n.core).tick(3_000, 5_000);
            lock(&n.core).found(3_100, 5_100, seen.clone());
            n.hears(3_200, [old, old]);
            let mut both = [PathState::Active; 2];
            let mut joins = 0;
            // The sender's interface is replaced: a new address, on this leg alone. Then what
            // announces it goes between the two addresses.
            for s in 0..100u64 {
                let ms = 4_000 + s * 500;
                if s == 4 {
                    told.take(&n);
                    let (one, two) = told.receiver(&n).unwrap();
                    assert_eq!([one.2, two.unwrap().2], [old, old], "joined as announced");
                    both[leg] = PathState::Silent;
                }
                if s == 5 || s > 40 {
                    let to = if s % 2 == 1 { new } else { old };
                    if leg == 0 {
                        seen.stream.source = to;
                    } else {
                        seen.second.as_mut().unwrap().source = to;
                    }
                    lock(&n.core).found(ms, ms + 2_000, seen.clone());
                }
                n.plays_on(ms, SecondPath::Played { paths: both });
                lock(&n.core).tick(ms, ms + 2_000);
                let now = told.take(&n);
                joins += if s > 4 { now } else { 0 };
                // Down from step 4: not joined before 2 s of it, and no later than the next tick.
                if (5..=40).contains(&s) {
                    let (one, two) = told.receiver(&n).unwrap();
                    let is = [one.2, two.unwrap().2];
                    let mut want = [old; 2];
                    want[leg] = if s >= 9 { new } else { old };
                    if s != 8 {
                        assert_eq!(is, want, "leg {leg}, step {s}");
                    }
                    assert_eq!(joins, usize::from(is[leg] == new), "leg {leg}, step {s}");
                }
            }
            // Every 30 s at most while the other leg plays, whatever is announced.
            assert_eq!(joins, 2, "leg {leg}");
            assert_eq!(told.1, 2, "each over the session that runs: no break");
        }
    }

    #[test]
    fn set_to_a_then_b_then_a_at_once_ends_at_a() {
        let mut n = two_legs("aba");
        let mut told = Told::default();
        let (a, b) = (stream_sdp(0, true), stream_sdp(2, true));
        let mut ms = 1_000;
        // Each also twice, so that the bound on repeats is in force all the while.
        for (i, sdp) in [&a, &a, &b, &a, &b, &b, &a, &a, &a].into_iter().enumerate() {
            ms += 200;
            n.at_ms(ms);
            assert_eq!(n.activate(json!({"transport_file": sdp_file(sdp)})).0, 200);
            told.take(&n);
            n.sync(20 + i as u64);
            let want = if sdp == &a { 0 } else { 2 };
            let (one, two) = told.receiver(&n).unwrap();
            assert_eq!(one.0.octets(), [239, 69, 10, want], "step {i}");
            assert_eq!(two.unwrap().0.octets(), [239, 70, 10, want], "step {i}");
            assert_eq!(shown(&mut n), [Some(one), two], "step {i}");
        }
    }

    #[test]
    fn set_to_what_is_saved_but_no_longer_joined_is_not_a_repeat() {
        // Joined at A as its sender announced it; the sender then moved a leg, and the
        // Receiver with it. A controller that sets A again wants A, at once and each time.
        for leg in [0, 1] {
            let mut n = two_legs(&format!("moved-since{leg}"));
            let mut told = Told::default();
            // With a file that does not differ from the description saved, the patch stays as it
            // is: only what is joined says that something changed.
            let file = json!({"transport_file": sdp_file(&stream_sdp(0, true))});
            assert_eq!(n.activate(file).0, 200);
            let saved = |n: &Node| {
                let c = lock(&n.core);
                let paths = &c.patch().subscriptions[0].paths;
                [0, 1].map(|i| paths[i].sdp.clone().unwrap())
            };
            let legs = json!([{"multicast_ip": "239.69.10.0", "destination_port": 5004},
                {"multicast_ip": "239.70.10.0", "destination_port": 5006, "rtp_enabled": true}]);
            for i in 0..3u64 {
                let ms = 1_000 + i * 1_000;
                n.at_ms(ms);
                let mut seen = sighting(0, true, false);
                lock(&n.core).found(ms, ms + 2_000, seen.clone());
                n.plays(ms);
                let to = std::net::Ipv4Addr::new(239, 69, 50, 1 + i as u8);
                if leg == 0 {
                    seen.stream.destination = to;
                } else {
                    seen.second.as_mut().unwrap().destination = to;
                }
                lock(&n.core).found(ms + 100, ms + 2_100, seen);
                told.take(&n);
                let at = |r: (LegAt, Option<LegAt>)| [r.0 .0, r.1.unwrap().0];
                assert_eq!(
                    at(told.receiver(&n).unwrap())[leg],
                    to,
                    "followed, leg {leg}"
                );
                n.at_ms(ms + 200);
                let before = saved(&n);
                let file = json!({"transport_file": sdp_file(&before[0]),
                    "transport_params": legs});
                assert_eq!(n.activate(file).0, 200);
                assert_eq!(saved(&n), before, "leg {leg}, {i}");
                told.take(&n);
                n.sync(20 + i);
                let is = told.receiver(&n).unwrap();
                assert_eq!(
                    at(is).map(|g| g.to_string()),
                    ["239.69.10.0", "239.70.10.0"],
                    "leg {leg}, {i}"
                );
                assert_eq!(shown(&mut n), [Some(is.0), is.1]);
            }
            // The address alone: it stays there, wherever the sender goes.
            n.at_ms(5_000);
            let alone = json!({"transport_file": {"data": null, "type": null},
                "transport_params": legs});
            assert_eq!(n.activate(alone).0, 200);
            n.plays(5_000);
            told.take(&n);
            let is = told.receiver(&n);
            let mut seen = sighting(0, true, false);
            seen.stream.destination = std::net::Ipv4Addr::new(239, 69, 50, 9);
            lock(&n.core).found(5_100, 7_100, seen);
            lock(&n.core).tick(9_000, 11_000);
            assert_eq!(told.take(&n), 0, "leg {leg}");
            assert_eq!(told.receiver(&n), is, "leg {leg}");
        }
    }

    /// Repeats what is set ten times, a second apart, while the stream plays; how many joins.
    fn repeats(n: &mut Node, told: &mut Told, from_ms: u64, keys: &Value) -> usize {
        told.take(n);
        let mut joins = 0;
        for i in 0..10 {
            let ms = from_ms + i * 1_000;
            n.at_ms(ms);
            n.plays(ms);
            assert_eq!(n.activate(keys.clone()).0, 200);
            lock(&n.core).tick(ms + 500, ms + 2_500);
            joins += told.take(n);
        }
        joins
    }

    #[test]
    fn a_controller_that_repeats_itself_breaks_the_sound_once_whatever_the_filters_say() {
        let from = Some(std::net::Ipv4Addr::new(192, 0, 2, 23));
        let other = Some(std::net::Ipv4Addr::new(192, 0, 2, 24));
        // The file's filter; the announcement's; and what it changes to while the stream plays.
        for (file, announced, later) in [
            (None, from, from),
            (from, None, None),
            (from, from, other),
            (from, from, None),
            (None, None, from),
            (from, other, from),
        ] {
            for (with_file, by_page) in [(true, false), (false, false), (false, true)] {
                let tag = format!("repeat{file:?}{announced:?}{later:?}{with_file}{by_page}");
                let mut n = Node::new(&tag, 2);
                let mut told = Told::default();
                let mut stream = streams_of(&stream_sdp(3, false)).remove(0);
                stream.source = file;
                let sdp = stream.to_sdp();
                let mut seen = sighting(3, false, false);
                seen.stream.source = announced;
                if by_page {
                    // Subscribed by name: nothing a controller gave stands.
                    let mut c = lock(&n.core);
                    c.found(0, 2_000, seen.clone());
                    let id = subscribe(&mut c, "Desk C", &[1, 2]);
                    c.set_source(0, 2_000, id, "Desk C".into(), Some(sdp.clone()))
                        .unwrap();
                } else {
                    let keys = json!({"transport_file": sdp_file(&sdp)});
                    assert_eq!(n.activate(keys).0, 200);
                }
                n.plays(500);
                lock(&n.core).found(600, 2_600, seen.clone());
                n.plays(1_000);
                seen.stream.source = later;
                lock(&n.core).found(1_100, 3_100, seen);
                n.sync(20);
                let keys = if with_file {
                    json!({"transport_file": sdp_file(&sdp)})
                } else {
                    json!({})
                };
                // Its first over NMOS may be a change: the page's subscription had no address
                // given. What comes after it is a repeat.
                n.at_ms(1_500);
                assert_eq!(n.activate(keys.clone()).0, 200);
                let joins = repeats(&mut n, &mut told, 2_000, &keys);
                assert!(joins <= 1, "{tag}: {joins} joins");
            }
        }
    }

    /// Whatever filters are given and announced, on either leg, and whatever falls silent: a
    /// controller that repeats itself ten times, a second apart, while the stream plays breaks it
    /// for what it changes and for the one repeat the bound allows, not each time. Nearly always
    /// that is twice at most; four times where the filters asked for and announced cross.
    #[test]
    fn repeats_each_second_are_bounded_whatever_the_filters_do() {
        use crate::resolve::{PathState, SecondPath};
        let mut x = 0x2545_f491_4f6c_dd1du64;
        let mut random = move |n: u64| {
            x ^= x << 13;
            x ^= x >> 7;
            x ^= x << 17;
            x % n
        };
        let runs: u64 = std::env::var("ANYWAY_TEST_RUNS").map_or(60, |n| n.parse().unwrap());
        let filters = [
            None,
            Some(std::net::Ipv4Addr::new(192, 0, 2, 81)),
            Some(std::net::Ipv4Addr::new(192, 0, 2, 82)),
        ];
        let (mut most, mut sum, mut refused) = (0, 0, 0);
        for run in 0..runs {
            let mut n = two_legs(&format!("bounded{run}"));
            let mut told = Told::default();
            // The file, with a filter on each leg or none.
            let mut sdp = stream_sdp(3, true);
            let mut legs = streams_of(&sdp);
            for l in &mut legs {
                l.source = filters[random(3) as usize];
                if let Some(a) = l.source {
                    let c = format!("c=IN IP4 {}/32\r\n", l.destination);
                    let f = format!("{c}a=source-filter: incl IN IP4 {} {a}\r\n", l.destination);
                    sdp = sdp.replace(&c, &f);
                }
            }
            assert_eq!(streams_of(&sdp)[1].source, legs[1].source);
            let given = json!([{"source_ip": legs[0].source},
                {"rtp_enabled": true, "source_ip": legs[1].source}]);
            let file = json!({"transport_file": sdp_file(&sdp)});
            // What is repeated: the file, the legs without it, neither, or nothing at all.
            let none = json!({"data": null, "type": null});
            let all = [
                file.clone(),
                json!({"transport_file": none, "transport_params": given}),
                json!({"transport_file": none}),
                json!({}),
            ];
            let keys = all[random(4) as usize].clone();
            let (s, body) = n.activate(file);
            assert_eq!(s, 200, "{body}");
            let mut seen = sighting(3, true, false);
            let (mut by_repeats, mut log) = (0, Vec::new());
            for i in 0..40u64 {
                let ms = 1_000 + i * 500;
                n.at_ms(ms);
                if random(3) != 0 {
                    seen.stream.source = filters[random(3) as usize];
                    seen.second.as_mut().unwrap().source = filters[random(3) as usize];
                    lock(&n.core).found(ms, ms + 2_000, seen.clone());
                }
                // One path at least plays; the other for a while, or not.
                let down = (run / 7 + i / 8) % 3;
                let on = |p: u64| {
                    if down == p {
                        PathState::Silent
                    } else {
                        PathState::Active
                    }
                };
                let paths = [on(0), on(1)];
                n.plays_on(ms, SecondPath::Played { paths });
                lock(&n.core).tick(ms, ms + 2_000);
                let by_resolver = told.take(&n);
                let mut asked = 0;
                if i >= 20 && i % 2 == 0 {
                    n.sync(20 + i);
                    let (s, body) = n.activate(keys.clone());
                    // 400: a file of two streams is not rewritten to what is joined by now.
                    assert!(matches!(s, 200 | 400), "{body}");
                    refused += usize::from(s == 400);
                    asked = told.take(&n);
                    by_repeats += asked;
                }
                log.push(format!(
                    "{ms}: {by_resolver} {asked} {:?}",
                    told.receiver(&n)
                ));
            }
            most = most.max(by_repeats);
            sum += by_repeats;
            assert!(
                by_repeats <= 4,
                "run {run}, {by_repeats} joins, {keys}:\n{}",
                log.join("\n")
            );
        }
        println!("most {most}, {sum} in {runs} runs, {refused} refused");
        assert!(sum > 0);
    }

    #[test]
    fn a_name_tells_two_streams_apart_and_a_file_is_the_whole_description() {
        let a = sdp_file(&stream_sdp(0, true));
        let one_leg = stream_sdp(0, false);
        // The same stream, and one that differs in its name alone: a file with one leg does not
        // say where the second is, and the one held is not taken for it.
        for file in [one_leg.clone(), one_leg.replace("s=Desk A", "s=Desk Z")] {
            let mut n = two_legs(&format!("whole{}", file.contains("Desk Z")));
            assert_eq!(n.activate(json!({"transport_file": a})).0, 200);
            let (s, body) = n.activate(json!({"transport_file": sdp_file(&file),
                "transport_params": [{}, {"rtp_enabled": true}]}));
            assert_eq!(s, 400, "{body}");
            assert_eq!(n.paths().len(), 2, "as it was");
        }
        // On one network, a second path saved stays with its stream, and only with that.
        for (file, paths) in [
            (one_leg.clone(), 2),
            (one_leg.replace("s=Desk A", "s=Desk Z"), 1),
        ] {
            let mut n = two_legs(&format!("stays{paths}"));
            assert_eq!(n.activate(json!({"transport_file": a})).0, 200);
            n.restarted(None);
            assert_eq!(
                n.activate(json!({"transport_file": sdp_file(&file)})).0,
                200
            );
            assert_eq!(n.paths().len(), paths);
        }
    }

    #[test]
    fn a_changed_source_filter_joins_again() {
        let mut n = Node::new("filter", 2);
        let mut told = Told::default();
        let file = sdp_file(&stream_sdp(3, false));
        assert_eq!(n.activate(json!({"transport_file": file})).0, 200);
        n.plays(500);
        told.take(&n);
        for i in 1..=20u8 {
            let filter = std::net::Ipv4Addr::new(192, 0, 2, 100 + i);
            let legs = json!([{"source_ip": filter.to_string()}]);
            assert_eq!(n.activate(json!({"transport_params": legs})).0, 200);
            assert_eq!(told.take(&n), 1, "change {i}");
            assert_eq!(told.receiver(&n).unwrap().0 .2, Some(filter));
        }
        // The same again (the next quiet time): with the filter it has now.
        n.at_ms(100_000);
        assert_eq!(n.activate(json!({})).0, 200);
        assert_eq!(told.take(&n), 1);
        let now = told.receiver(&n).unwrap().0;
        assert_eq!(now.2, Some("192.0.2.120".parse().unwrap()));
    }

    #[test]
    fn a_receiver_moved_by_its_sender_id_stays_there_when_it_is_set_again() {
        let mut n = two_legs("moved-again");
        n.find = Some(Arc::new(Files));
        let mut told = Told::default();
        let a = sdp_file(&stream_sdp(0, true));
        assert_eq!(n.activate(json!({"transport_file": a})).0, 200);
        // To Sender 2's stream, sent twice, then to Sender 3's, sent once.
        for (last, second) in [(10u8, Some("239.70.10.2")), (3, None)] {
            let id = [vec![0x44; 15], vec![last]].concat();
            let id = Uuid::new_v4(id.try_into().unwrap());
            let none = json!({"data": null, "type": null});
            let (s, body) = n.activate(json!({"sender_id": id, "transport_file": none}));
            assert_eq!(s, 200, "{body}");
            told.take(&n);
            let there = told.receiver(&n).unwrap();
            assert_eq!(there.0 .0.to_string(), format!("239.69.10.{}", last & 7));
            assert_eq!(there.1.map(|l| l.0.to_string()).as_deref(), second);
            // Set again with nothing changed.
            n.at_ms((20 - u64::from(last)) * 100_000);
            assert_eq!(n.activate(json!({})).0, 200);
            assert_eq!(told.take(&n), 1);
            assert_eq!(told.receiver(&n).unwrap(), there);
        }
    }

    #[test]
    fn a_receiver_whose_sender_moved_a_leg_still_goes_to_another_by_its_sender_id() {
        let mut n = two_legs("moved-leg");
        n.find = Some(Arc::new(Files));
        let mut told = Told::default();
        // Subscribed over AES70, on both paths; then the sender announces its second elsewhere.
        let id = subscribe(&mut lock(&n.core), "Desk A", &[1, 2]);
        {
            let mut c = lock(&n.core);
            let [one, two] = [true, false].map(|first| {
                let mut s = streams_of(&stream_sdp(0, true));
                s.swap_remove(usize::from(!first)).to_sdp()
            });
            c.set_source(0, 1_000, id, "Desk A".into(), Some(one))
                .unwrap();
            c.add_path(0, 1_000, id, Some(two)).unwrap();
            c.found(0, 2_000, sighting(0, true, true));
        }
        n.restarted(n.settings.second_address);
        told.take(&n);
        assert_eq!(shown(&mut n)[1].unwrap().0.to_string(), "239.70.20.0");
        let to = Uuid::new_v4([vec![0x44; 15], vec![10]].concat().try_into().unwrap());
        let (s, body) = n.activate(json!({"sender_id": to,
            "transport_file": {"data": null, "type": null}}));
        assert_eq!(s, 200, "{body}");
        told.take(&n);
        let (one, second) = told.receiver(&n).unwrap();
        let groups = (one.0.to_string(), second.unwrap().0.to_string());
        assert_eq!(groups, ("239.69.10.2".into(), "239.70.10.2".into()));
    }

    #[test]
    fn an_address_given_against_the_senders_own_stands_when_it_is_set_again() {
        let mut n = Node::new("against", 2);
        n.find = Some(Arc::new(Files));
        let mut told = Told::default();
        let a = sdp_file(&stream_sdp(0, false));
        assert_eq!(n.activate(json!({"transport_file": a})).0, 200);
        let id = Uuid::new_v4([vec![0x44; 15], vec![3]].concat().try_into().unwrap());
        let (s, body) = n.activate(json!({"sender_id": id,
            "transport_file": {"data": null, "type": null},
            "transport_params": [{"multicast_ip": "239.88.1.1"}]}));
        assert_eq!(s, 200, "{body}");
        for i in 0..3u64 {
            told.take(&n);
            let group = told.receiver(&n).unwrap().0 .0;
            assert_eq!(group.to_string(), "239.88.1.1", "time {i}");
            n.at_ms((i + 1) * 100_000);
            assert_eq!(n.activate(json!({})).0, 200);
        }
    }

    /// The registry's transport files: a Sender's ID ends in the stream's number, and 8 more for
    /// one sent twice.
    struct Files;
    impl FindTransportFile for Files {
        fn sender_sdp(&self, sender: Uuid) -> Result<String, String> {
            let last = sender.as_bytes()[15];
            Ok(stream_sdp((last & 7) % 5, last & 8 != 0))
        }
    }

    /// How many streams `any_stream` has.
    const ANY: u64 = 24;

    /// The property test's streams: origin, name and first group each vary apart from the
    /// others, so any two may have some of them in common. The second groups are all different,
    /// and the session's version (which nothing goes by) tells which it is.
    fn any_stream(n: u8, twice: bool, filter: bool) -> String {
        let (o, name, group) = (n % 2, n / 2 % 3, n / 6 % 4);
        let media = |group: String, port: u16, mid: &str| {
            let filter = if filter {
                format!("a=source-filter: incl IN IP4 {group} 192.0.2.2{o}\r\n")
            } else {
                String::new()
            };
            format!(
                "m=audio {port} RTP/AVP 98\r\nc=IN IP4 {group}/32\r\n{filter}a=rtpmap:98 L24/48000/2\r\na=ptime:1\r\na=ts-refclk:ptp=IEEE1588-2008:traceable\r\na=mediaclk:direct=0\r\n{mid}"
            )
        };
        let head = format!(
            "v=0\r\no=- 0 {} IN IP4 192.0.2.2{o}\r\ns=Desk {name}\r\nt=0 0\r\n",
            n + 1
        );
        let one = format!("239.69.10.{group}");
        if !twice {
            return head + &media(one, 5004, "");
        }
        head + "a=group:DUP one two\r\n"
            + &media(one, 5004, "a=mid:one\r\n")
            + &media(format!("239.70.10.{n}"), 5006, "a=mid:two\r\n")
    }

    /// The second groups that are stream `n`'s own: as described, and as announced elsewhere.
    fn own(n: u8) -> [std::net::Ipv4Addr; 2] {
        [10, 20].map(|at| std::net::Ipv4Addr::new(239, 70, at, n))
    }

    fn any_sighting(n: u8, twice: bool, filter: bool, moved: bool) -> crate::resolve::Sighting {
        let mut streams = streams_of(&any_stream(n, twice, filter)).into_iter();
        let stream = streams.next().unwrap();
        let second = streams.next().map(|mut s| {
            s.destination = own(n)[usize::from(moved)];
            s
        });
        crate::resolve::Sighting {
            stream,
            key: format!("sap {n}"),
            heard_from: None,
            addresses: Vec::new(),
            second,
        }
    }

    struct AnyFiles;
    impl FindTransportFile for AnyFiles {
        fn sender_sdp(&self, sender: Uuid) -> Result<String, String> {
            let last = sender.as_bytes()[15];
            Ok(any_stream(last % 24, last >= 24, last.is_multiple_of(5)))
        }
    }

    /// After any sequence of requests, announcements and changes made elsewhere: what /active
    /// shows of both legs is what the engine has joined; an address given in a request that was
    /// answered 200 is joined; and the second path is never another stream's.
    /// (`ANYWAY_TEST_RUNS` for more than 30 runs.)
    #[test]
    fn what_active_shows_is_what_is_joined_whatever_was_asked() {
        let mut x = 0x9e37_79b9_7f4a_7c15u64;
        let mut random = move |n: u64| {
            x ^= x << 13;
            x ^= x >> 7;
            x ^= x << 17;
            (x % n) as u8
        };
        let (mut both, mut refused) = (0, 0);
        let runs: u32 = std::env::var("ANYWAY_TEST_RUNS").map_or(30, |n| n.parse().unwrap());
        for run in 0..runs {
            let two = run % 4 != 0;
            let mut n = if two {
                two_legs(&format!("any{run}"))
            } else {
                Node::new(&format!("any{run}"), 2)
            };
            n.find = Some(Arc::new(AnyFiles));
            let mut told = Told::default();
            // The second groups that are the current stream's: its own, and those given for it.
            let mut current: Option<u8> = None;
            let mut given: Vec<std::net::Ipv4Addr> = Vec::new();
            let mut activated = [Value::Null, Value::Null];
            // What is announced: name and groups, by key.
            let mut announced: HashMap<String, (String, Vec<std::net::Ipv4Addr>)> = HashMap::new();
            let mut log: Vec<String> = Vec::new();
            for step in 1..=30u64 {
                let ms = step * 700;
                n.at_ms(ms);
                let op = random(12);
                // The group it has, off or on.
                let before = held_by(lock(&n.core).patch(), 1)
                    .and_then(|s| s.paths[0].sdp.as_deref())
                    .map(|sdp| streams_of(sdp).remove(0).destination);
                let mut asked: Option<(Value, u16)> = None;
                let mut staged = Value::Null;
                match op {
                    0..=7 => {
                        let mut leg = |on: bool| {
                            let mut l = json!({});
                            if random(3) == 0 {
                                l["multicast_ip"] =
                                    json!(format!("239.80.{}.{}", u8::from(on), random(200)));
                            }
                            if random(4) == 0 {
                                l["destination_port"] = json!(5020 + u16::from(random(4)) * 2);
                            }
                            if random(4) == 0 {
                                l["source_ip"] = match random(3) {
                                    0 => Value::Null,
                                    a => json!(format!("192.0.2.{}", 60 + a)),
                                };
                            }
                            if on && random(2) == 0 {
                                l["rtp_enabled"] = json!(random(3) != 0);
                            }
                            l
                        };
                        let mut legs = vec![leg(false)];
                        if two {
                            legs.push(leg(true));
                        }
                        let mut body = json!({"transport_params": legs});
                        match random(5) {
                            0 | 1 => {
                                let sdp = any_stream(random(ANY), random(2) == 0, random(3) == 0);
                                body["transport_file"] = sdp_file(&sdp);
                            }
                            2 => {
                                let id = [vec![0x44; 15], vec![random(48)]].concat();
                                let id = Uuid::new_v4(id.try_into().unwrap());
                                body["sender_id"] = json!(id);
                                body["transport_file"] = json!({"data": null, "type": null});
                            }
                            _ => {}
                        }
                        if random(6) == 0 {
                            body["master_enable"] = json!(false);
                        }
                        let (s, reply) = n.activate(body.clone());
                        (asked, staged) = (Some((body, s)), reply);
                    }
                    8 => {
                        let s = any_sighting(
                            random(ANY),
                            random(2) == 0,
                            random(3) == 0,
                            random(3) == 0,
                        );
                        let groups = [Some(&s.stream), s.second.as_ref()];
                        let groups = groups.into_iter().flatten().map(|s| s.destination);
                        announced.insert(s.key.clone(), (s.stream.name.clone(), groups.collect()));
                        lock(&n.core).found(ms, ms + 2_000, s);
                    }
                    9 => {
                        let i = random(ANY);
                        announced.remove(&format!("sap {i}"));
                        lock(&n.core).lost(ms, ms + 2_000, &format!("sap {i}"));
                    }
                    10 => {
                        // Over AES70: turned off or on.
                        let mut c = lock(&n.core);
                        if let Some(id) = c.patch().subscriptions.first().map(|s| s.id) {
                            c.set_enabled(ms, ms + 2_000, id, random(2) == 0).unwrap();
                        }
                    }
                    _ => {
                        if told.receiver(&n).is_some() {
                            n.plays(ms);
                        }
                    }
                }
                told.take(&n);
                n.sync(100 + step);
                log.push(format!("{op} {asked:?} -> {:?}", told.receiver(&n)));
                let legs = shown(&mut n);
                let why = || format!("run {run}, step {step}:\n{}", log.join("\n"));
                let stream = {
                    let c = lock(&n.core);
                    held_by(c.patch(), 1)
                        .and_then(|s| s.paths[0].sdp.as_deref())
                        .map(|sdp| streams_of(sdp).remove(0))
                        .map(|s| s.session_version as u8 - 1)
                };
                if stream.is_some() && stream != current {
                    // Another announced under the name: the second path saved, or given, stays
                    // with the name (rules 14 and 19) until this one announces its own.
                    // A request for the file or Sender of the last one is for the same stream.
                    let of = ["sender_id", "transport_file"].map(|k| staged[k].clone());
                    if asked.is_some() && of != activated {
                        given.clear();
                    }
                    given.extend(
                        current
                            .filter(|_| asked.is_none())
                            .into_iter()
                            .flat_map(own),
                    );
                    current = stream;
                }
                if matches!(asked, Some((_, 200))) {
                    activated = ["sender_id", "transport_file"].map(|k| staged[k].clone());
                }
                // The second group of the file activated (perhaps staged before) is given too, if
                // it has one: another announced under its name at its first group may be the one
                // held by now.
                if let Some((_, 200)) = &asked {
                    let file = staged["transport_file"]["data"]
                        .as_str()
                        .map(str::to_string);
                    let of_sender = || {
                        let id: Uuid = staged["sender_id"].as_str()?.parse().ok()?;
                        AnyFiles.sender_sdp(id).ok()
                    };
                    if let Some(sdp) = file.or_else(of_sender) {
                        given.extend(streams_of(&sdp).get(1).map(|s| s.destination));
                    }
                }
                // One refused only when it was activated stays staged, as given for what is
                // received (its Sender is staged with it).
                if let Some((body, s)) = &asked {
                    for (i, leg) in body["transport_params"]
                        .as_array()
                        .unwrap()
                        .iter()
                        .enumerate()
                    {
                        let Some(g) = leg["multicast_ip"].as_str() else {
                            continue;
                        };
                        let g: std::net::Ipv4Addr = g.parse().unwrap();
                        if i == 1 {
                            given.push(g);
                        }
                        // With a sender_id, the group it has already is not one given (staging
                        // starts as a copy of /active): the Receiver goes to the Sender.
                        if i == 0 && before == Some(g) && body["sender_id"].is_string() {
                            continue;
                        }
                        // Joined where the controller said, if the leg is on. An address given
                        // alone is, whatever is announced there; with an SDP or a sender_id, a
                        // device is named, and where another name is announced its stream is not
                        // (the resolver's rule 20).
                        let names_one = staged["transport_file"]["data"].is_string()
                            || staged["sender_id"].is_string();
                        let name = held_by(lock(&n.core).patch(), 1).map(|s| s.name.clone());
                        let asked_at: Vec<std::net::Ipv4Addr> = [0, 1]
                            .iter()
                            .filter_map(|i| {
                                staged["transport_params"][i]["multicast_ip"]
                                    .as_str()?
                                    .parse()
                                    .ok()
                            })
                            .collect();
                        let anothers = announced.values().any(|(other, groups)| {
                            Some(other) != name.as_ref()
                                && groups.iter().any(|g| asked_at.contains(g))
                        });
                        if anothers && names_one {
                            continue;
                        }
                        if let (Some((one, two)), true) = (
                            told.receiver(&n),
                            *s == 200 && body["master_enable"].is_null(),
                        ) {
                            let joined = if i == 0 { Some(one) } else { two };
                            let on = i == 0 || legs[1].is_some();
                            assert!(!on || joined.is_some_and(|j| j.0 == g), "{}", why());
                        }
                    }
                }
                let Some((one, second)) = told.receiver(&n) else {
                    continue;
                };
                assert_eq!(legs[0], Some(one), "{}", why());
                if two {
                    assert_eq!(legs[1], second, "{}", why());
                }
                if let Some((group, ..)) = second {
                    both += 1;
                    let own = own(current.unwrap());
                    assert!(own.contains(&group) || given.contains(&group), "{}", why());
                }
                refused += usize::from(matches!(asked, Some((_, 400))));
            }
        }
        assert!(both > 60 && refused > 20, "{both} {refused}");
    }

    #[test]
    fn an_sdp_rewritten_keeps_all_but_its_addresses() {
        let leg = ReceiverLeg {
            multicast_ip: Some(Some("239.69.9.9".parse().unwrap())),
            destination_port: Some(PortOrAuto::Port(5006)),
            source_ip: Some(None),
            ..ReceiverLeg::default()
        };
        let out = with_leg(DESK, Some(&leg)).unwrap();
        let kept = |text: &str| {
            text.lines()
                .filter(|l| {
                    !l.starts_with("c=")
                        && !l.starts_with("m=")
                        && !l.starts_with("a=source-filter")
                })
                .map(str::to_string)
                .collect::<Vec<_>>()
        };
        assert_eq!(kept(&out), kept(DESK));
        assert!(out.contains("c=IN IP4 239.69.9.9/32\r\n"));
        assert!(out.contains("m=audio 5006 RTP/AVP 98\r\n"));
        assert!(!out.contains("source-filter"));
        // A source given back: a filter line for it.
        let leg = ReceiverLeg {
            source_ip: Some(Some("192.0.2.21".parse().unwrap())),
            ..ReceiverLeg::default()
        };
        let out = with_leg(DESK, Some(&leg)).unwrap();
        assert!(out.contains("a=source-filter: incl IN IP4 239.69.1.2 192.0.2.21\r\n"));
        // Two streams: not rewritten.
        let two = format!("{DESK}m=audio 5004 RTP/AVP 98\r\na=rtpmap:98 L24/48000/2\r\n");
        assert!(with_leg(&two, Some(&leg)).is_err());
        assert_eq!(with_leg(&two, None).unwrap(), two);
    }

    #[test]
    fn parking_with_an_sdp_and_nothing_held_keeps_it_with_no_outputs() {
        let mut n = Node::new("parkempty", 4);
        let rx = n.receiver(0);
        let (s, body) = n.call(
            "PATCH",
            &format!("/x-nmos/connection/v1.1/single/receivers/{rx}/staged"),
            Some(json!({"master_enable": false, "activation": immediate(),
                        "transport_file": {"data": DESK, "type": "application/sdp"}})),
        );
        assert_eq!(s, 200, "{body}");
        let c = lock(&n.core);
        let p = &c.patch().subscriptions[0];
        assert!(!p.enabled);
        assert!(p.map.is_empty());
        assert_eq!(p.paths[0].sdp.as_deref(), Some(DESK));
    }

    #[test]
    fn a_receiver_holding_an_sdp_it_could_not_take_now_can_still_be_turned_off() {
        let mut n = Node::new("offbad", 2);
        let id = subscribe(&mut lock(&n.core), "Old", &[1, 2]);
        let bad = DESK
            .replace("239.69.1.2", "224.0.1.129")
            .replace("m=audio 5004", "m=audio 319");
        {
            let mut c = lock(&n.core);
            let mut sub = c.patch().get(id).unwrap().clone();
            sub.paths[0].sdp = Some(bad);
            c.replace_subscription(0, 1_500, sub).unwrap();
        }
        n.sync(15);
        let rx = n.receiver(0);
        let map_before = lock(&n.core).patch().get(id).unwrap().map.clone();
        let (s, body) = n.call(
            "PATCH",
            &format!("/x-nmos/connection/v1.1/single/receivers/{rx}/staged"),
            Some(json!({"master_enable": false, "activation": immediate()})),
        );
        assert_eq!(s, 200, "{body}");
        let c = lock(&n.core);
        let sub = c.patch().get(id).unwrap();
        assert!(!sub.enabled);
        // Parking keeps the map as it was.
        assert_eq!(sub.map, map_before);
    }

    #[test]
    fn a_source_filter_added_goes_last_and_line_ends_are_kept() {
        let open_sdp = "v=0\no=- 1 1 IN IP4 192.0.2.20\ns=Desk B\nc=IN IP4 192.0.2.30\nt=0 0\nm=audio 5004 RTP/AVP 98\na=rtpmap:98 L24/48000/2\na=ptime:1\n";
        let leg = ReceiverLeg {
            multicast_ip: Some(Some("239.69.9.9".parse().unwrap())),
            source_ip: Some(Some("192.0.2.21".parse().unwrap())),
            ..ReceiverLeg::default()
        };
        let out = with_leg(open_sdp, Some(&leg)).unwrap();
        assert!(!out.contains('\r'));
        let lines: Vec<&str> = out.lines().collect();
        assert_eq!(lines[3], "c=IN IP4 239.69.9.9/32");
        assert_eq!(lines[4], "t=0 0");
        assert_eq!(
            *lines.last().unwrap(),
            "a=source-filter: incl IN IP4 239.69.9.9 192.0.2.21"
        );
    }

    // ---- A Receiver given transport parameters and no transport file. ----

    const SENDER: &str = "8d1d7b7c-0b3c-4d63-9f2c-6f9d5a0e1b11";

    /// A registry that knows one Sender's transport file (or says why not), and notes whether
    /// it was asked with the core's lock held.
    struct FakeRegistry {
        answer: Result<String, String>,
        core: Shared,
        calls: std::sync::atomic::AtomicUsize,
        asked_locked: std::sync::atomic::AtomicBool,
        asked_for: Mutex<Vec<Uuid>>,
    }

    impl FakeRegistry {
        fn new(n: &Node, answer: Result<&str, &str>) -> Arc<FakeRegistry> {
            Arc::new(FakeRegistry {
                answer: answer.map(str::to_string).map_err(str::to_string),
                core: n.core.clone(),
                calls: Default::default(),
                asked_locked: Default::default(),
                asked_for: Default::default(),
            })
        }

        fn calls(&self) -> usize {
            self.calls.load(std::sync::atomic::Ordering::SeqCst)
        }
    }

    impl FindTransportFile for FakeRegistry {
        fn sender_sdp(&self, sender: Uuid) -> Result<String, String> {
            use std::sync::atomic::Ordering::SeqCst;
            self.calls.fetch_add(1, SeqCst);
            if self.core.try_lock().is_err() {
                self.asked_locked.store(true, SeqCst);
            }
            self.asked_for.lock().unwrap().push(sender);
            self.answer.clone()
        }
    }

    fn sighted(c: &mut crate::core::Core, sdp: &str, key: &str) {
        let stream = anyway_stream_proto::sdp::Sdp::parse(sdp).unwrap().streams()[0].clone();
        c.found(
            0,
            1_500,
            crate::resolve::Sighting {
                stream,
                key: key.into(),
                heard_from: None,
                second: None,
                addresses: Vec::new(),
            },
        );
    }

    fn params_only(sender: Option<&str>, leg: Value) -> Value {
        json!({"sender_id": sender, "master_enable": true, "activation": immediate(),
               "transport_params": [leg]})
    }

    #[test]
    fn a_receiver_given_a_sender_id_and_no_sdp_takes_the_senders_file_from_the_registry() {
        let mut n = Node::new("viareg", 2);
        let reg = FakeRegistry::new(&n, Ok(DESK));
        n.find = Some(reg.clone());
        let rx = n.receiver(0);
        let (s, body) = n.call(
            "PATCH",
            &format!("/x-nmos/connection/v1.1/single/receivers/{rx}/staged"),
            Some(params_only(
                Some(SENDER),
                json!({"multicast_ip": "239.69.1.2", "destination_port": 5004}),
            )),
        );
        assert_eq!(s, 200, "{body}");
        assert_eq!(reg.calls(), 1);
        assert_eq!(
            reg.asked_for.lock().unwrap()[0].to_string(),
            SENDER,
            "the Sender named is asked for"
        );
        assert!(
            !reg.asked_locked.load(std::sync::atomic::Ordering::SeqCst),
            "the registry is asked with the core's lock let go"
        );
        {
            let c = lock(&n.core);
            let sub = &c.patch().subscriptions[0];
            assert!(sub.enabled);
            assert_eq!(sub.name, "Desk A");
            // The Sender's file as the registry gave it: its source filter kept, though the
            // staged source_ip was null.
            assert_eq!(sub.paths[0].sdp.as_deref(), Some(DESK));
        }
        let (_, active) = n.call(
            "GET",
            &format!("/x-nmos/connection/v1.1/single/receivers/{rx}/active"),
            None,
        );
        assert_eq!(active["sender_id"], SENDER);
        assert_eq!(active["transport_file"]["data"], DESK);
        assert_eq!(active["transport_params"][0]["source_ip"], "192.0.2.20");
    }

    #[test]
    fn a_registry_file_at_another_group_or_port_is_not_used_and_discovery_is_asked_instead() {
        let mut n = Node::new("regclash", 2);
        let reg = FakeRegistry::new(&n, Ok(DESK));
        n.find = Some(reg.clone());
        let rx = n.receiver(0);
        let target = format!("/x-nmos/connection/v1.1/single/receivers/{rx}/staged");
        let at_other = params_only(
            Some(SENDER),
            json!({"multicast_ip": "239.69.9.9", "destination_port": 5004}),
        );
        let (s, body) = n.call("PATCH", &target, Some(at_other.clone()));
        assert_eq!(s, 500, "{body}");
        let error = body["error"].as_str().unwrap();
        assert!(error.contains("239.69.9.9:5004"), "{error}");
        assert!(error.contains("239.69.1.2:5004"), "{error}");
        assert!(lock(&n.core).patch().subscriptions.is_empty());
        // The same with the port only.
        let other_port = params_only(Some(SENDER), json!({"destination_port": 5006}));
        let (s, body) = n.call("PATCH", &target, Some(other_port));
        assert_eq!(s, 500, "{body}");
        assert!(lock(&n.core).patch().subscriptions.is_empty());
        // A stream found at the group given is taken in its place.
        let desk_b = DESK
            .replace("Desk A", "Desk B")
            .replace("239.69.1.2", "239.69.9.9");
        sighted(&mut lock(&n.core), &desk_b, "sap 192.0.2.20 2");
        let (s, body) = n.call("PATCH", &target, Some(at_other));
        assert_eq!(s, 200, "{body}");
        let c = lock(&n.core);
        assert_eq!(c.patch().subscriptions[0].name, "Desk B");
    }

    #[test]
    fn a_receiver_given_only_a_group_and_port_takes_the_stream_discovery_found_there() {
        let mut n = Node::new("viadisc", 2);
        let rx = n.receiver(0);
        let target = format!("/x-nmos/connection/v1.2/single/receivers/{rx}/staged");
        let other = DESK
            .replace("Desk A", "Desk C")
            .replace("239.69.1.2", "239.69.7.7");
        sighted(&mut lock(&n.core), &other, "sap 192.0.2.21 1");
        sighted(&mut lock(&n.core), DESK, "sap 192.0.2.20 1");
        // Another port, or another source, at the group: not that stream.
        for leg in [
            json!({"multicast_ip": "239.69.1.2", "destination_port": 5006}),
            json!({"multicast_ip": "239.69.1.2", "source_ip": "192.0.2.99"}),
        ] {
            let (s, body) = n.call("PATCH", &target, Some(params_only(None, leg)));
            assert_eq!(s, 500, "{body}");
            assert!(lock(&n.core).patch().subscriptions.is_empty());
        }
        let (s, body) = n.call(
            "PATCH",
            &target,
            Some(params_only(
                None,
                json!({"multicast_ip": "239.69.1.2", "destination_port": 5004,
                       "source_ip": "192.0.2.20"}),
            )),
        );
        assert_eq!(s, 200, "{body}");
        let c = lock(&n.core);
        let sub = &c.patch().subscriptions[0];
        assert!(sub.enabled);
        assert_eq!(sub.name, "Desk A");
        let held = anyway_stream_proto::sdp::Sdp::parse(sub.paths[0].sdp.as_deref().unwrap())
            .unwrap()
            .streams()[0]
            .clone();
        let found = anyway_stream_proto::sdp::Sdp::parse(DESK)
            .unwrap()
            .streams()[0]
            .clone();
        assert_eq!(
            held, found,
            "the stream as discovery found it: no format assumed"
        );
    }

    #[test]
    fn a_receiver_with_no_file_given_and_none_found_is_500_and_says_where_it_looked() {
        let mut n = Node::new("nofile", 2);
        let reg = FakeRegistry::new(&n, Err("Sender not known to the registry"));
        n.find = Some(reg.clone());
        let rx = n.receiver(0);
        let (s, body) = n.call(
            "PATCH",
            &format!("/x-nmos/connection/v1.1/single/receivers/{rx}/staged"),
            Some(params_only(
                Some(SENDER),
                json!({"multicast_ip": "239.69.3.3", "destination_port": 5030}),
            )),
        );
        assert_eq!(s, 500, "{body}");
        let error = body["error"].as_str().unwrap();
        assert!(
            error.contains("no transport file was given and none was found for 239.69.3.3:5030"),
            "{error}"
        );
        assert!(
            error.contains("Sender not known to the registry"),
            "{error}"
        );
        assert_eq!(reg.calls(), 1);
        // Nothing changed, and no format was guessed.
        assert!(lock(&n.core).patch().subscriptions.is_empty());
        n.sync(30);
        let (_, active) = n.call(
            "GET",
            &format!("/x-nmos/connection/v1.1/single/receivers/{rx}/active"),
            None,
        );
        assert_eq!(active["master_enable"], false);
        assert_eq!(active["transport_file"]["data"], Value::Null);
    }

    #[test]
    fn parking_given_parameters_only_asks_no_registry_and_is_still_allowed() {
        let mut n = Node::new("parknoask", 2);
        let reg = FakeRegistry::new(&n, Ok(DESK));
        n.find = Some(reg.clone());
        let rx = n.receiver(0);
        let (s, body) = n.call(
            "PATCH",
            &format!("/x-nmos/connection/v1.2/single/receivers/{rx}/staged"),
            Some(json!({"sender_id": SENDER, "master_enable": false, "activation": immediate(),
                        "transport_params": [{"multicast_ip": "239.69.3.3", "destination_port": 5030}]})),
        );
        assert_eq!(s, 200, "{body}");
        assert_eq!(reg.calls(), 0);
        assert!(lock(&n.core).patch().subscriptions.is_empty());
        // A file given is used as before: the registry is not asked.
        let (s, body) = n.call(
            "PATCH",
            &format!("/x-nmos/connection/v1.2/single/receivers/{rx}/staged"),
            Some(
                json!({"sender_id": SENDER, "master_enable": true, "activation": immediate(),
                        "transport_file": {"data": DESK, "type": "application/sdp"}}),
            ),
        );
        assert_eq!(s, 200, "{body}");
        assert_eq!(reg.calls(), 0);
        // Held, with no sender_id: the held file, no registry asked.
        let (s, body) = n.call(
            "PATCH",
            &format!("/x-nmos/connection/v1.2/single/receivers/{rx}/staged"),
            Some(json!({"sender_id": null, "master_enable": true, "activation": immediate()})),
        );
        assert_eq!(s, 200, "{body}");
        assert_eq!(reg.calls(), 0);
    }

    #[test]
    fn a_held_receiver_moved_to_another_sender_takes_that_senders_file() {
        let mut n = Node::new("moved", 2);
        let desk_b = DESK
            .replace("Desk A", "Desk B")
            .replace("239.69.1.2", "239.69.9.9");
        let reg = FakeRegistry::new(&n, Ok(&desk_b));
        n.find = Some(reg.clone());
        let rx = n.receiver(0);
        let target = format!("/x-nmos/connection/v1.1/single/receivers/{rx}/staged");
        let (s, body) = n.call(
            "PATCH",
            &target,
            Some(json!({"master_enable": true, "activation": immediate(),
                        "transport_file": {"data": DESK, "type": "application/sdp"}})),
        );
        assert_eq!(s, 200, "{body}");
        // A sender_id with no file (the staged one cleared): the registry's, not the old
        // stream under the new name.
        let mut moved = params_only(
            Some(SENDER),
            json!({"multicast_ip": "239.69.9.9", "destination_port": 5004}),
        );
        moved["transport_file"] = json!({"data": null, "type": null});
        let (s, body) = n.call("PATCH", &target, Some(moved));
        assert_eq!(s, 200, "{body}");
        assert_eq!(reg.calls(), 1);
        assert_eq!(lock(&n.core).patch().subscriptions[0].name, "Desk B");
    }

    #[test]
    fn a_receiver_given_only_a_sender_id_takes_it_on_whatever_port_it_sends_to() {
        let mut n = Node::new("onlyid", 2);
        // Nothing held: /active, so the staging, shows port 5004 with no group.
        let elsewhere = DESK.replace("m=audio 5004", "m=audio 5006");
        let reg = FakeRegistry::new(&n, Ok(&elsewhere));
        n.find = Some(reg.clone());
        let rx = n.receiver(0);
        let (s, body) = n.call(
            "PATCH",
            &format!("/x-nmos/connection/v1.1/single/receivers/{rx}/staged"),
            Some(json!({"sender_id": SENDER, "master_enable": true, "activation": immediate()})),
        );
        assert_eq!(s, 200, "{body}");
        let c = lock(&n.core);
        assert_eq!(
            c.patch().subscriptions[0].paths[0].sdp.as_deref(),
            Some(elsewhere.as_str())
        );
    }

    #[test]
    fn a_held_receiver_switched_by_sender_id_alone_takes_the_new_senders_stream() {
        let mut n = Node::new("switch", 2);
        let desk_b = DESK
            .replace("Desk A", "Desk B")
            .replace("239.69.1.2", "239.69.9.9")
            .replace("m=audio 5004", "m=audio 5006");
        let reg = FakeRegistry::new(&n, Ok(&desk_b));
        n.find = Some(reg.clone());
        let rx = n.receiver(0);
        let target = format!("/x-nmos/connection/v1.1/single/receivers/{rx}/staged");
        let (s, body) = n.call(
            "PATCH",
            &target,
            Some(json!({"master_enable": true, "activation": immediate(),
                        "transport_file": {"data": DESK, "type": "application/sdp"}})),
        );
        assert_eq!(s, 200, "{body}");
        n.sync(30);
        // The staged leg still holds Desk A's group and port (copied from /active); only the
        // sender_id changes and the staged file is cleared.
        let (s, body) = n.call(
            "PATCH",
            &target,
            Some(
                json!({"sender_id": SENDER, "master_enable": true, "activation": immediate(),
                        "transport_file": {"data": null, "type": null}}),
            ),
        );
        assert_eq!(s, 200, "{body}");
        assert_eq!(reg.calls(), 1);
        let c = lock(&n.core);
        assert_eq!(c.patch().subscriptions[0].name, "Desk B");
        assert_eq!(
            c.patch().subscriptions[0].paths[0].sdp.as_deref(),
            Some(desk_b.as_str())
        );
    }
}

/// IS-08: the patch as a channel map, and a change to it as one edit.
mod is08 {
    use std::sync::atomic::{AtomicU64, Ordering};
    use std::sync::{Arc, Mutex};

    use anyway_control_nmos::api::{Api, Cors, HttpResponse, Request};
    use anyway_control_nmos::is05::Activation;
    use anyway_control_nmos::is08::{Action, ChannelMapping, Io, MapFace, Parent, Route};

    use super::*;
    use crate::core::{lock, Shared};
    use crate::nmos::connection::{snapshot, CoreFace};
    use crate::nmos::mapping::*;

    const SDP: &str = "v=0\r\no=- 7 7 IN IP4 192.0.2.20\r\ns=Stage\r\nc=IN IP4 239.69.7.7/32\r\nt=0 0\r\nm=audio 5004 RTP/AVP 97\r\na=rtpmap:97 L24/48000/8\r\na=ptime:1\r\na=ts-refclk:ptp=IEEE1588-2008:02-00-00-FF-FE-00-00-01:0\r\na=mediaclk:direct=0\r\n";

    struct Bench {
        _d: Dir,
        core: Shared,
        map: CoreMap,
        edits: Arc<AtomicU64>,
    }

    /// Six outputs: "Stage" (8 channels, described) on 1 and 2, "Talk" on 5; a send of Mic 1
    /// and Mic 2.
    fn bench(tag: &str) -> Bench {
        let d = Dir::new(&format!("is08-{tag}"));
        let mut c = open(&d, 6);
        let stage = subscribe(&mut c, "Stage", &[1, 2]);
        c.set_source(0, 1_000, stage, "Stage".into(), Some(SDP.into()))
            .unwrap();
        subscribe(&mut c, "Talk", &[5]);
        c.take_notices();
        let core: Shared = Arc::new(Mutex::new(c));
        let edits = Arc::new(AtomicU64::new(0));
        let map = CoreMap {
            core: core.clone(),
            known: Default::default(),
            now: Arc::new(|| (0, 2_000)),
            tai: Arc::new(|| t(50)),
            edits: edits.clone(),
            who: CoreFace::source(Some("192.0.2.99:4000".parse().unwrap())),
        };
        Bench {
            _d: d,
            core,
            map,
            edits,
        }
    }

    impl Bench {
        fn stream(&self, name: &str) -> String {
            let c = lock(&self.core);
            let mut all = c.patch().subscriptions.iter();
            let s = all.find(|s| s.name == name).unwrap();
            stream_id(&ids(&c), &s.stream_key())
        }
        fn send(&self) -> String {
            send_id(&lock(&self.core).patch().sends[0])
        }
        fn patch(&self) -> Patch {
            lock(&self.core).patch().clone()
        }
        fn plays(&self, output: u16) -> Option<(String, u16)> {
            let p = self.patch();
            p.plays(output).map(|(n, c)| (n.to_string(), c))
        }
        /// Checked and applied, as the API does.
        fn make(&mut self, a: &Action) -> Result<(), u16> {
            let a = &self.map.renamed(a.clone());
            self.map.io().check(a).map_err(|e| e.code)?;
            self.map.apply(a, t(1)).map(|_| ()).map_err(|e| e.code)
        }
    }

    fn whole(io: &Io) -> Action {
        io.outputs.iter().fold(Action::new(), |a, (id, o)| {
            o.map
                .iter()
                .enumerate()
                .fold(a, |a, (c, e)| a.with(id, c as u32, e.clone()))
        })
    }

    #[test]
    fn the_patch_is_the_channel_map() {
        let mut b = bench("shape");
        let io = b.map.io();
        let ids = ids(&lock(&b.core));
        let (stage, talk, send) = (b.stream("Stage"), b.stream("Talk"), b.send());
        let outputs: Vec<&str> = io.outputs.keys().map(String::as_str).collect();
        assert_eq!(outputs, ["out-1", "out-3", "out-5", send.as_str()]);
        assert_eq!(io.inputs.len(), 3);
        let one = &io.outputs["out-1"];
        assert_eq!(one.name, "Out 1-2");
        assert_eq!(one.source_id, None);
        assert_eq!(
            one.map,
            [Some(Route::new(&stage, 0)), Some(Route::new(&stage, 1))]
        );
        assert_eq!(io.outputs["out-5"].map, [Some(Route::new(&talk, 0)), None]);
        let s = &io.outputs[&send];
        assert_eq!(
            s.map,
            [Some(Route::new(CARD, 0)), Some(Route::new(CARD, 1))]
        );
        let uid = b.patch().sends[0].uid.clone();
        assert_eq!(s.source_id, Some(ids.source(&uid)));
        // A stream has the channels of its description, and the Receiver that plays it.
        assert_eq!(io.inputs[&stage].channels.len(), 8);
        assert_eq!(io.inputs[&stage].parent, Parent::Receiver(ids.receiver(1)));
        assert_eq!(io.inputs[&talk].parent, Parent::Receiver(ids.receiver(5)));
        assert_eq!(io.inputs[CARD].channels[3], "Mic 4");
        // Streams go to outputs, the card's inputs to sends; a send's channel is never empty.
        for bad in [
            Action::new().with("out-1", 0, Some(Route::new(CARD, 0))),
            Action::new().with(&send, 0, Some(Route::new(&stage, 0))),
            Action::new().with(&send, 0, None),
        ] {
            assert_eq!(b.make(&bad), Err(400));
        }
        assert_eq!(b.edits.load(Ordering::SeqCst), 0);
        // Listed as a control of the Device.
        let r = describe(&lock(&b.core), &settings());
        assert!(r.devices[0].controls.iter().any(|c| {
            c.kind == "urn:x-nmos:control:cm-ctrl/v1.0"
                && c.href == "http://192.0.2.10:3212/x-nmos/channelmapping/v1.0/"
        }));
    }

    /// The engine stopped and started again: the patch file and the device ID are kept, what is
    /// in memory is not.
    fn restarted(b: Bench) -> Bench {
        let Bench {
            _d,
            core,
            map,
            edits,
        } = b;
        let path = lock(&core).store_path().parent().unwrap().to_path_buf();
        assert!(path.starts_with(&_d.0));
        drop((core, map));
        let core: Shared = Arc::new(Mutex::new(open(&_d, 6)));
        let map = CoreMap {
            core: core.clone(),
            known: Default::default(),
            now: Arc::new(|| (0, 2_000)),
            tai: Arc::new(|| t(50)),
            edits: edits.clone(),
            who: CoreFace::source(None),
        };
        Bench {
            _d,
            core,
            map,
            edits,
        }
    }

    #[test]
    fn a_map_a_controller_saved_fits_after_a_restart() {
        let mut b = bench("restart");
        let stage = b.stream("Stage");
        // A third stream, off: its route is in the patch too.
        let off = subscribe(&mut lock(&b.core), "Spare", &[6]);
        lock(&b.core).set_enabled(0, 1_000, off, false).unwrap();
        let before = b.map.io();
        let saved = whole(&before);
        let mut b = restarted(b);
        let after = b.map.io();
        assert_eq!(
            after.inputs, before.inputs,
            "each with its ID, name and channels"
        );
        assert_eq!(after.outputs, before.outputs);
        // Something else is routed over one of the outputs, then the saved map is made again.
        let other = Action::new().with("out-1", 0, Some(Route::new(&stage, 5)));
        assert_eq!(b.make(&other), Ok(()));
        assert_eq!(b.make(&saved), Ok(()));
        assert_eq!(b.map.io().outputs, before.outputs);
        // One whose last route went is listed until the engine stops, and no longer.
        let talk = b.stream("Talk");
        assert_eq!(b.make(&Action::new().with("out-5", 0, None)), Ok(()));
        assert!(b.map.io().inputs.contains_key(&talk));
        let mut b = restarted(b);
        assert!(!b.map.io().inputs.contains_key(&talk));
    }

    #[test]
    fn a_map_starts_and_stops_nothing_it_does_not_name() {
        let mut b = bench("named");
        let stage = b.stream("Stage");
        let id = b.patch().subscriptions[0].id;
        lock(&b.core).set_enabled(0, 1_000, id, false).unwrap();
        assert_eq!((b.plays(1), b.plays(2)), (None, None));
        let off = b.patch().subscriptions[0].clone();
        // Output 3 is named, 1 is named with nothing, 2 is not named.
        let a = Action::new()
            .with("out-3", 0, Some(Route::new(&stage, 4)))
            .with("out-1", 0, None);
        assert_eq!(b.make(&a), Ok(()));
        assert_eq!(b.plays(3), Some(("Stage".into(), 5)));
        assert_eq!((b.plays(1), b.plays(2)), (None, None));
        assert_eq!(b.patch().subscriptions[0], off, "off, and with its routes");
        // The one it plays by is its own: turned on again, the first is as it was.
        lock(&b.core).set_enabled(0, 1_000, id, true).unwrap();
        assert_eq!(b.plays(1), Some(("Stage".into(), 1)));
        assert_eq!(b.plays(3), Some(("Stage".into(), 5)));
        // Its description goes with the stream: the same Input, not a second.
        assert_eq!(b.map.io().inputs.len(), 3);
        // Named, an output is taken from the one that is off; the rest of that stays.
        lock(&b.core).set_enabled(0, 1_000, id, false).unwrap();
        let a = Action::new().with("out-1", 1, Some(Route::new(&stage, 7)));
        assert_eq!(b.make(&a), Ok(()));
        assert_eq!((b.plays(1), b.plays(2)), (None, Some(("Stage".into(), 8))));
        lock(&b.core).set_enabled(0, 1_000, id, true).unwrap();
        assert_eq!(b.plays(1), Some(("Stage".into(), 1)));
        assert_eq!(b.plays(2), Some(("Stage".into(), 8)));
    }

    #[test]
    fn two_devices_that_send_one_name_are_two_inputs() {
        let mut b = bench("two-devices");
        // Another device's "Stage", on output 6.
        let other = SDP
            .replace("o=- 7 7 IN IP4 192.0.2.20", "o=- 7 7 IN IP4 192.0.2.30")
            .replace("239.69.7.7", "239.69.8.8");
        let origin = |b: &Bench, output: u16| {
            let p = b.patch();
            let key = p.playing(output).map(|(s, _)| s.stream_key());
            key.map(|k| k.origin.unwrap().0.to_string())
        };
        {
            let mut c = lock(&b.core);
            let id = subscribe(&mut c, "Second", &[6]);
            c.set_source(0, 1_000, id, "Stage".into(), Some(other))
                .unwrap();
        }
        let io = b.map.io();
        let names: Vec<&str> = io.inputs.values().map(|i| i.name.as_str()).collect();
        for name in ["Stage (192.0.2.20)", "Stage (192.0.2.30)", "Talk"] {
            assert!(names.contains(&name), "{names:?}");
        }
        let saved = whole(&io);
        // The second one's only route cleared, then the saved map written back.
        assert_eq!(b.make(&Action::new().with("out-5", 1, None)), Ok(()));
        assert_eq!(origin(&b, 6), None);
        assert_eq!(b.make(&saved), Ok(()));
        assert_eq!(
            origin(&b, 6).as_deref(),
            Some("192.0.2.30"),
            "the second one"
        );
        assert_eq!(origin(&b, 1).as_deref(), Some("192.0.2.20"));
        assert_eq!(b.map.io(), io, "and it reads as it did");
        // It is received at its own address, though the other has its name.
        use crate::resolve::Action as Act;
        let joined: Vec<_> = lock(&b.core)
            .take_actions()
            .into_iter()
            .filter_map(|a| match a {
                Act::Join { stream, .. } => Some(stream.destination.to_string()),
                _ => None,
            })
            .collect();
        assert_eq!(joined.last().map(String::as_str), Some("239.69.8.8"));
        // An output goes from one to the other, by name the same.
        let first = b.stream("Stage");
        let a = Action::new().with("out-5", 1, Some(Route::new(&first, 0)));
        assert_eq!(b.make(&a), Ok(()));
        assert_eq!(origin(&b, 6).as_deref(), Some("192.0.2.20"));
        let lines = lock(&b.core).history().newest(3);
        let said = "\"Stage (192.0.2.20)\" channel 1, was \"Stage (192.0.2.30)\" channel 1";
        assert!(lines.iter().any(|e| e.line.contains(said)), "{lines:?}");
    }

    #[test]
    fn an_old_identifier_stands_for_the_stream_while_its_sender_is_the_same() {
        use crate::resolve::{Action as Act, Sighting};
        let stream = |sdp: &str| {
            let sdp = anyway_stream_proto::sdp::Sdp::parse(sdp).unwrap();
            sdp.streams().remove(0)
        };
        let again = SDP.replace("o=- 7 7", "o=- 8 1");
        let moved = again.replace("239.69.7.7", "239.69.7.9");
        let spare = SDP.replace("o=- 7 7 IN IP4 192.0.2.20", "o=- 9 1 IN IP4 192.0.2.30");
        let talk = SDP
            .replace("s=Stage", "s=Talk")
            .replace("239.69.7.7", "239.69.9.9");
        for (tag, name, sdp, same) in [
            // Its device numbers its session anew; and sends it elsewhere at once.
            ("again", "Stage", &again, true),
            ("moved", "Stage", &moved, true),
            // Known by its name alone, and now described.
            ("first", "Talk", &talk, true),
            // Another device takes the name over.
            ("spare", "Stage", &spare, false),
        ] {
            let mut b = bench(&format!("became-{tag}"));
            let saved = whole(&b.map.io());
            let old = b.stream(name);
            let found = |b: &Bench, sdp: &str, key: &str| {
                let seen = Sighting {
                    stream: stream(sdp),
                    key: key.into(),
                    heard_from: None,
                    second: None,
                    addresses: Vec::new(),
                };
                // Long enough after for a move to be followed.
                for ms in [10, 40_000] {
                    lock(&b.core).found(ms, ms + 1_000, seen.clone());
                    lock(&b.core).tick(ms + 1, ms + 1_001);
                }
            };
            if tag == "moved" {
                // Followed there: a move waits for its time, which is the resolver's to test.
                let id = b.patch().subscriptions[0].id;
                lock(&b.core)
                    .set_source(0, 1_000, id, name.into(), Some(sdp.clone()))
                    .unwrap();
            } else {
                found(&b, sdp, "sap 1");
            }
            let new = b.stream(name);
            assert_ne!(new, old, "{tag}: followed, and saved so");
            let io = b.map.io();
            assert!(!io.inputs.contains_key(&old) && io.inputs.contains_key(&new));
            assert_eq!(io.inputs.len(), 3, "{tag}: listed once");
            assert!(
                io.inputs.values().any(|i| i.name == name),
                "{tag}: by its name"
            );
            let before = b.patch();
            lock(&b.core).take_actions();
            let edits = b.edits.load(Ordering::SeqCst);
            assert_eq!(
                b.make(&saved),
                if same { Ok(()) } else { Err(400) },
                "{tag}"
            );
            // Either way what plays is let be: nothing is joined, and nothing saved.
            assert_eq!(b.patch(), before, "{tag}");
            assert_eq!(b.edits.load(Ordering::SeqCst), edits);
            let joins = |a: &Act| matches!(a, Act::Join { .. } | Act::Leave { .. });
            assert!(!lock(&b.core).take_actions().iter().any(joins), "{tag}");
            // And it can be routed by the old one, to the stream as it is now.
            let a = Action::new().with("out-3", 0, Some(Route::new(&old, 0)));
            assert_eq!(b.make(&a), if same { Ok(()) } else { Err(400) }, "{tag}");
            let now = b.map.io().outputs["out-3"].map[0].clone();
            assert_eq!(now, same.then(|| Route::new(&new, 0)), "{tag}");
        }
        // Numbered anew twice, and back again: each one it had stands for the last.
        let mut b = bench("became-twice");
        let first = b.stream("Stage");
        let id = b.patch().subscriptions[0].id;
        let mut had = vec![first.clone()];
        for sdp in [&again, &SDP.replace("o=- 7 7", "o=- 9 1"), &SDP.to_string()] {
            b.map.io();
            lock(&b.core)
                .set_source(0, 1_000, id, "Stage".into(), Some(sdp.clone()))
                .unwrap();
            let now = b.stream("Stage");
            for old in &had {
                let a = Action::new().with("out-3", 1, Some(Route::new(old, 2)));
                assert_eq!(b.make(&a), Ok(()));
                let to = b.map.io().outputs["out-3"].map[1].clone();
                assert_eq!(to, Some(Route::new(&now, 2)));
            }
            had.push(now);
        }
        assert_eq!(had[0], had[3]);
        // Unrouted when that happened, and connected again: the same.
        let mut b = bench("became-later");
        let old = b.stream("Stage");
        let clear = Action::new().with("out-1", 0, None).with("out-1", 1, None);
        assert_eq!(b.make(&clear), Ok(()));
        assert!(b.map.io().inputs.contains_key(&old));
        let id = subscribe(&mut lock(&b.core), "Later", &[3]);
        lock(&b.core)
            .set_source(0, 1_000, id, "Stage".into(), Some(again.clone()))
            .unwrap();
        assert!(!b.map.io().inputs.contains_key(&old));
        let a = Action::new().with("out-1", 0, Some(Route::new(&old, 0)));
        assert_eq!(b.make(&a), Ok(()));
        assert_eq!(b.map.io().inputs.len(), 3);
        // Two streams of one device with one name are two, also when one is cleared.
        let mut b = bench("became-two");
        let id = subscribe(&mut lock(&b.core), "Second", &[6]);
        lock(&b.core)
            .set_source(0, 1_000, id, "Stage".into(), Some(moved.clone()))
            .unwrap();
        let saved = whole(&b.map.io());
        assert_eq!(b.make(&Action::new().with("out-5", 1, None)), Ok(()));
        assert_eq!(b.make(&saved), Ok(()));
        let p = b.patch();
        let sdp = p.playing(6).unwrap().0.paths[0].sdp.clone().unwrap();
        assert!(sdp.contains("239.69.7.9"), "the second one: {sdp}");
        // Pointed at a stream of another name, a subscription leaves the first to be routed.
        let mut b = bench("became-other");
        let old = b.stream("Stage");
        let id = b.patch().subscriptions[0].id;
        b.map.io();
        lock(&b.core)
            .set_source(0, 1_000, id, "Other".into(), None)
            .unwrap();
        assert!(b.map.io().inputs.contains_key(&old));
    }

    #[test]
    fn a_stream_routed_again_by_a_map_goes_by_what_it_went_by() {
        use crate::patch::Follow;
        for follow in [Follow::Address, Follow::Sdp, Follow::Name] {
            let mut b = bench(&format!("follow-{follow:?}"));
            let mut s = b.patch().subscriptions[0].clone();
            s.follow = Some(follow);
            {
                let mut c = lock(&b.core);
                c.remove(0, 1_000, s.id).unwrap();
                s.id = c.patch().next_id();
                s.paths[0].endpoint = s.id;
                c.add(0, 1_000, s.clone()).unwrap();
            }
            let id = s.id;
            let saved = whole(&b.map.io());
            let outputs: Vec<u16> = b
                .patch()
                .get(id)
                .unwrap()
                .map
                .iter()
                .map(|m| m.output)
                .collect();
            let none = outputs.iter().fold(Action::new(), |a, o| {
                a.with(
                    format!("out-{}", (o - 1) / 2 * 2 + 1),
                    u32::from((o - 1) % 2),
                    None,
                )
            });
            assert_eq!(b.make(&none), Ok(()));
            assert!(
                b.patch().get(id).is_none(),
                "no output plays it: it is gone"
            );
            assert_eq!(b.make(&saved), Ok(()));
            let p = b.patch();
            let again = p.playing(outputs[0]).unwrap().0;
            assert_eq!((again.name.as_str(), again.follow), ("Stage", Some(follow)));
        }
    }

    #[test]
    fn a_map_read_before_a_stream_was_renamed_is_refused() {
        use crate::resolve::Sighting;
        let stream = |sdp: &str| {
            let sdp = anyway_stream_proto::sdp::Sdp::parse(sdp).unwrap();
            sdp.streams().remove(0)
        };
        let named = SDP.replace("s=Stage", "s=Stage left");
        let anew = named.replace("o=- 7 7", "o=- 8 1");
        for (tag, sdp, by_sender) in [
            // By a person, who takes the stream's new name.
            ("person", &named, false),
            // By the sender itself, in the same session or with a new one: that is no word of
            // whose stream it is now, and the subscription keeps its name.
            ("sender", &named, true),
            ("sender-anew", &anew, true),
        ] {
            let mut b = bench(&format!("renamed-{tag}"));
            let id = b.patch().subscriptions[0].id;
            let found = |b: &Bench, sdp: &str, ms: u64| {
                let seen = Sighting {
                    stream: stream(sdp),
                    key: "sap 1".into(),
                    heard_from: None,
                    second: None,
                    addresses: Vec::new(),
                };
                lock(&b.core).found(ms, ms + 1_000, seen);
            };
            found(&b, SDP, 10);
            let saved = whole(&b.map.io());
            let old = b.stream("Stage");
            if by_sender {
                found(&b, sdp, 20);
                let before = b.patch();
                assert_eq!(before.get(id).unwrap().name, "Stage", "{tag}");
                assert_eq!(b.make(&saved), Ok(()), "{tag}: it means the same");
                assert_eq!(b.patch(), before, "{tag}");
                continue;
            }
            lock(&b.core)
                .set_source(20, 1_020, id, "Stage left".into(), Some(sdp.clone()))
                .unwrap();
            let before = b.patch();
            assert_eq!(before.get(id).unwrap().name, "Stage left", "{tag}");
            let io = b.map.io();
            assert!(!io.inputs.contains_key(&old), "{tag}: not there any more");
            assert_eq!(io.inputs.len(), 3, "{tag}");
            assert_eq!(b.make(&saved), Err(400), "{tag}");
            assert_eq!(b.patch(), before, "{tag}: what plays is let be");
            assert_eq!(b.make(&whole(&io)), Ok(()), "{tag}: as it reads now");
            assert_eq!(b.patch(), before);
        }
    }

    #[test]
    fn many_changes_a_minute_are_counted_in_the_history() {
        let mut b = bench("many");
        let stage = b.stream("Stage");
        let now = Arc::new(AtomicU64::new(0));
        let clock = now.clone();
        b.map.now = Arc::new(move || {
            let ms = clock.load(Ordering::SeqCst);
            (ms, ms + 2_000)
        });
        let seen = lock(&b.core).history().newest(1)[0].seq;
        let events = lock(&b.core).events().len();
        for n in 0..100 {
            now.store(n * 100, Ordering::SeqCst);
            let a = Action::new().with("out-3", 0, Some(Route::new(&stage, (n % 8) as u32)));
            assert_eq!(b.make(&a), Ok(()));
            b.map.tell_rest();
        }
        assert_eq!(b.plays(3), Some(("Stage".into(), 4)), "each is made");
        let took = |b: &Bench, what: &str| {
            let c = lock(&b.core);
            let all = c.history().since(seen);
            all.iter().filter(|e| e.line.contains(what)).count()
        };
        assert_eq!(took(&b, "took 1 route"), MAX_TOLD as usize);
        let logged = lock(&b.core).events().len() - events;
        assert!(logged <= MAX_TOLD as usize * 2, "{logged}");
        assert_eq!(took(&b, "more change"), 0);
        now.store(TOLD_MS, Ordering::SeqCst);
        b.map.tell_rest();
        b.map.tell_rest();
        assert_eq!(took(&b, "95 more changes by 192.0.2.99 within a minute"), 1);
        // The next minute's are told again.
        assert_eq!(b.make(&Action::new().with("out-3", 0, None)), Ok(()));
        assert_eq!(took(&b, "took 1 route"), MAX_TOLD as usize + 1);
    }

    #[test]
    fn a_pinned_engine_is_locked_not_broken() {
        let mut b = bench("pinned");
        let a = Action::new().with("out-1", 0, None);
        let before = b.patch();
        *lock(&b.core) = Core::open(
            Store::at(b._d.file()).with_mode(crate::store::Mode::Pinned),
            None,
            "Studio A",
            None,
            Vec::new(),
            true,
            0,
            1_000,
        );
        lock(&b.core).set_identity(Identity { aid: AID, caps: 0 });
        assert_eq!(b.plays(1), Some(("Stage".into(), 1)));
        assert_eq!(b.make(&a), Err(423));
        assert_eq!(b.patch(), before);
    }

    #[test]
    fn a_change_is_one_edit_with_the_history_of_a_take() {
        let mut b = bench("edit");
        let (stage, send) = (b.stream("Stage"), b.send());
        let a = Action::new()
            .with("out-3", 0, Some(Route::new(&stage, 6)))
            .with("out-3", 1, Some(Route::new(&stage, 7)))
            .with("out-5", 0, None)
            .with(&send, 1, Some(Route::new(CARD, 3)));
        let seen = lock(&b.core).history().newest(1)[0].seq;
        assert_eq!(b.make(&a), Ok(()));
        assert_eq!(b.plays(3), Some(("Stage".into(), 7)));
        assert_eq!(b.plays(4), Some(("Stage".into(), 8)));
        assert_eq!(
            b.plays(1),
            Some(("Stage".into(), 1)),
            "not named: as it was"
        );
        assert_eq!(b.plays(5), None);
        assert_eq!(b.patch().sends[0].sources, [1, 4]);
        assert_eq!(b.edits.load(Ordering::SeqCst), 1);
        // Saved as it is.
        let c = lock(&b.core);
        let text = fs::read_to_string(c.store_path()).unwrap();
        assert_eq!(&Patch::parse_file(&text).unwrap().0, c.patch());
        let said = c.history().since(seen);
        assert!(said
            .iter()
            .any(|e| e.line.contains("took 3 routes (NMOS channel map)")));
        // Each line names NMOS and the controller's address, as a change over IS-05 does.
        assert!(!said.is_empty() && said.iter().all(|e| e.source == CoreFace::source(Some("192.0.2.99:4000".parse().unwrap()))));
    }

    #[test]
    fn a_change_that_cannot_be_saved_changes_nothing() {
        let mut b = bench("unsaved");
        let before = b.patch();
        let (stage, send) = (b.stream("Stage"), b.send());
        let a = Action::new()
            .with("out-3", 0, Some(Route::new(&stage, 6)))
            .with(&send, 1, Some(Route::new(CARD, 3)));
        // The folder goes, and a file takes its place.
        let dir = lock(&b.core).store_path().parent().unwrap().to_path_buf();
        fs::remove_dir_all(&dir).unwrap();
        fs::write(&dir, "x").unwrap();
        assert_eq!(b.make(&a), Err(500));
        fs::remove_file(&dir).unwrap();
        assert_eq!(b.patch(), before);
        assert_eq!(b.edits.load(Ordering::SeqCst), 0);
    }

    #[test]
    fn a_map_written_back_as_it_is_changes_nothing() {
        let mut b = bench("same");
        // One turned off plays nothing: its outputs read null, and null leaves it alone.
        let talk = b.patch().subscriptions[1].id;
        lock(&b.core).set_enabled(0, 1_000, talk, false).unwrap();
        let before = b.patch();
        let io = b.map.io();
        assert_eq!(io.outputs["out-5"].map, [None, None]);
        assert_eq!(b.make(&whole(&io)), Ok(()));
        assert_eq!(b.patch(), before);
        assert_eq!(b.edits.load(Ordering::SeqCst), 0);
        // Routed again, it plays there by a subscription of its own; the one off stays off.
        let a = Action::new().with("out-5", 1, Some(Route::new(b.stream("Talk"), 0)));
        assert_eq!(b.make(&a), Ok(()));
        assert!(!b.patch().get(talk).unwrap().enabled);
        assert_eq!((b.plays(5), b.plays(6)), (None, Some(("Talk".into(), 1))));
    }

    #[test]
    fn a_stream_cleared_everywhere_can_be_routed_again() {
        let mut b = bench("again");
        let stage = b.stream("Stage");
        let clear = Action::new().with("out-1", 0, None).with("out-1", 1, None);
        assert_eq!(b.make(&clear), Ok(()));
        assert!(b.patch().subscriptions.iter().all(|s| s.name != "Stage"));
        let io = b.map.io();
        assert_eq!(io.inputs[&stage].channels.len(), 8);
        assert_eq!(io.inputs[&stage].parent, Parent::None);
        let a = Action::new().with("out-3", 0, Some(Route::new(&stage, 5)));
        assert_eq!(b.make(&a), Ok(()));
        assert_eq!(b.plays(3), Some(("Stage".into(), 6)));
        let p = b.patch();
        let s = p.subscriptions.iter().find(|s| s.name == "Stage").unwrap();
        assert_eq!(s.paths[0].sdp.as_deref(), Some(SDP), "its description too");
        // Removed on the page: the same. Only so many are kept, the oldest let go first.
        for n in 0..=MAX_KNOWN {
            let id = subscribe(&mut lock(&b.core), &format!("S{n}"), &[6]);
            b.map.io();
            lock(&b.core).remove(0, 1_000, id).unwrap();
        }
        let io = b.map.io();
        // Never described, so known by their names alone.
        let named = |name: &str| {
            let name = name.to_string();
            let key = crate::patch::StreamKey { name, origin: None };
            stream_id(&ids(&lock(&b.core)), &key)
        };
        assert!(!io.inputs.contains_key(&named("S0")));
        assert!(io.inputs.contains_key(&named("S1")));
        // The card, Stage and Talk beside them.
        assert_eq!(io.inputs.len(), MAX_KNOWN + 3);
    }

    #[test]
    fn any_change_makes_what_it_names_and_leaves_the_rest() {
        let mut b = bench("random");
        // With another device's "Stage", and subscriptions turned off and on in between.
        let names = {
            let mut names = vec![b.stream("Stage"), b.stream("Talk")];
            let other = SDP.replace("192.0.2.20", "192.0.2.30");
            let mut c = lock(&b.core);
            let id = subscribe(&mut c, "Second", &[6]);
            c.set_source(0, 1_000, id, "Stage".into(), Some(other))
                .unwrap();
            let key = c.patch().get(id).unwrap().stream_key();
            names.push(stream_id(&ids(&c), &key));
            names
        };
        let mut x = 0x2545_f491_4f6c_dd1du64;
        let mut random = |n: u64| {
            x ^= x << 13;
            x ^= x >> 7;
            x ^= x << 17;
            x % n
        };
        let send = b.send();
        for _ in 0..400 {
            if random(3) == 0 {
                let subs = b.patch().subscriptions;
                if let Some(s) = subs.get(random(6) as usize) {
                    let mut c = lock(&b.core);
                    c.set_enabled(0, 1_000, s.id, !s.enabled).unwrap();
                }
            }
            let before = b.map.io();
            let mut a = Action::new();
            for _ in 0..random(5) {
                let output = ["out-1", "out-3", "out-5"][random(3) as usize];
                let to = match random(4) {
                    0 => None,
                    n => {
                        let id = &names[n as usize - 1];
                        let most = before.inputs[id].channels.len() as u64;
                        Some(Route::new(id, random(most) as u32))
                    }
                };
                a = a.with(output, random(2) as u32, to);
            }
            if random(3) == 0 {
                a = a.with(
                    &send,
                    random(2) as u32,
                    Some(Route::new(CARD, random(4) as u32)),
                );
            }
            assert_eq!(b.make(&a), Ok(()));
            let after = b.map.io();
            for (id, o) in &after.outputs {
                for (c, now) in o.map.iter().enumerate() {
                    let asked = a.entries().find(|(o, at, _)| o == id && *at as usize == c);
                    let want = match asked {
                        Some((_, _, to)) => to,
                        None => before.outputs[id].map[c].as_ref(),
                    };
                    assert_eq!(now.as_ref(), want, "{id} {c}");
                }
            }
        }
    }

    #[test]
    fn a_changed_map_bumps_the_device_and_the_sends_source() {
        let mut b = bench("versions");
        let s = settings();
        let snap = |b: &Bench| snapshot(&lock(&b.core), &s);
        let first = snap(&b);
        let mut api = Api::new(first.resources.clone(), Cors::default());
        assert!(first.mapped.bump(&first.mapped, &mut api, t(9)).is_empty());
        let a = Action::new().with("out-5", 0, None);
        assert_eq!(b.make(&a), Ok(()));
        let second = snap(&b);
        let out = second.mapped.bump(&first.mapped, &mut api, t(9));
        assert_eq!(out.len(), 1);
        assert_eq!(api.resources().devices[0].core.version, t(9));
        // A send's inputs, changed over AES70: its Source as well.
        let id = b.patch().sends[0].id;
        lock(&b.core)
            .set_send_sources(0, 1_000, id, vec![2, 1])
            .unwrap();
        let out = snap(&b).mapped.bump(&second.mapped, &mut api, t(10));
        assert!(matches!(
            out[..],
            [Registration::Device(_), Registration::Source(_)]
        ));
        assert_eq!(api.resources().sources[0].core.version, t(10));
    }

    #[test]
    fn a_scheduled_activation_reaches_the_engine_when_it_is_due() {
        let mut b = bench("api");
        let mut api = ChannelMapping::new(Uuid::new_v4([4; 16]), Cors::default());
        let a = Action::new().with("out-3", 1, Some(Route::new(b.stream("Talk"), 0)));
        let post = |api: &mut ChannelMapping, b: &mut Bench, body: Value| -> HttpResponse {
            let body = body.to_string();
            let req = Request::new("POST", "/x-nmos/channelmapping/v1.0/map/activations")
                .with_host("192.0.2.10:3212")
                .with_json(body.as_bytes());
            api.handle(&req, t(20), &mut b.map)
        };
        let body = json!({"activation": {"mode": "activate_scheduled_relative", "requested_time": "3:0"},
            "action": a.json()});
        assert_eq!(post(&mut api, &mut b, body).status, 202);
        assert_eq!(b.plays(4), None);
        assert_eq!(api.next_deadline(), Some(t(23)));
        // The page changes the same outputs meanwhile: what the activation names is made then.
        assert!(api.poll(t(23), &mut b.map)[0].result.is_ok());
        assert_eq!(b.plays(4), Some(("Talk".into(), 1)));
        let now = a.request(Activation::IMMEDIATE);
        assert_eq!(
            post(&mut api, &mut b, now).status,
            200,
            "again: nothing to do, and no error"
        );
    }
}

/// A device that is full says so as one that is locked: it takes it once something is off.
#[test]
fn what_a_full_device_refuses_is_423_with_the_limit() {
    use crate::core::Refused;
    use crate::nmos::connection::refused;
    let held = refused(Refused::Held {
        name: "Stage".into(),
        played: true,
        most: 8,
        on: 9,
        off: 1,
    });
    let room = refused(Refused::NoRoom {
        name: "Stage".into(),
        channels: 8,
        needs: 1 << 20,
        free: 0,
        most: 8 << 20,
    });
    for e in [held, room] {
        assert_eq!(e.code, 423);
        assert!(e.error.contains("over this device's limit"), "{e:?}");
    }
}

/// The readings of a running core, as the monitors take them.
mod monitors {
    use std::time::Duration;

    use anyway_control_nmos::ncp::monitor::{Observation, Reading};
    use anyway_control_nmos::ncp::Direction;

    use super::*;
    use crate::dropouts::{Sample, FIRST_MS, UNPLAYED_MS};
    use crate::nmos::connection::{receiver_active, sender_active};
    use crate::nmos::monitor::{Link, Reader};
    use crate::resolve::{Report, SecondPath};
    use crate::send_state::{LinkKind, PtpState, SendAction, SendReport};

    struct Bench {
        core: Core,
        reader: Reader,
        /// The Sender's activation, as the Connection API has it.
        take: Option<u64>,
        ms: u64,
        sent: u64,
    }

    impl Bench {
        fn new(tag: &str) -> (Dir, Bench) {
            let d = Dir::new(tag);
            let mut core = open(&d, 2);
            core.send_link(0, 1_000, LinkKind::Wired);
            core.send_clock(0, 1_000, PtpState::Following);
            core.send_source(0, 1_000, Some(4));
            let b = Bench {
                core,
                reader: Reader::default(),
                take: Some(1),
                ms: 0,
                sent: 0,
            };
            (d, b)
        }

        /// One pass of the engine, 250 ms on: the send reports `more` packets.
        fn pass(&mut self, more: u64) {
            self.ms += 250;
            self.sent += more;
            for a in self.core.take_send_actions() {
                if let SendAction::Open { spec } = a {
                    self.sent = more;
                    self.report(spec.id, spec.generation);
                }
            }
            let send = self.core.patch().sends[0].id;
            let generation = self.core.send_state(send).unwrap().generation;
            self.report(send, generation);
            self.core.tick(self.ms, 1_000 + self.ms);
        }

        fn report(&mut self, id: u32, generation: u64) {
            let report = SendReport {
                open: true,
                sent: self.sent,
                failed: 0,
                resyncs: 0,
                source_gaps: 0,
                sdp: None,
                died: None,
                generation,
            };
            self.core.send_report(self.ms, 1_000 + self.ms, id, report);
        }

        /// The Sender as read now, the engine having had a pass or not.
        fn look(&mut self) -> Observation {
            let up = [Link {
                name: "en0".into(),
                up: Some(true),
            }];
            let now = Duration::from_millis(self.ms);
            let (_, _, o) = self
                .reader
                .read(&self.core, &settings(), &up, now, &|_, _| (1, self.take))
                .into_iter()
                .find(|(d, _, _)| *d == Direction::Sender)
                .unwrap();
            o
        }
    }

    #[test]
    fn an_engine_that_stops_looking_is_not_believed() {
        let (_d, mut b) = Bench::new("pulse");
        assert!(matches!(b.look().link, Reading::NotMeasured(_)), "not yet");
        for _ in 0..12 {
            b.pass(250);
            b.look();
        }
        let o = b.look();
        assert_eq!(
            (&o.connection, &o.link),
            (&Reading::Healthy, &Reading::Healthy)
        );
        // The passes stop; every state stays as it was.
        let mut healthy = 0;
        for _ in 0..12 {
            b.ms += 250;
            healthy += u32::from(b.look().link == Reading::Healthy);
        }
        assert!(healthy <= 8, "{healthy} looks");
        let o = b.look();
        for r in [&o.link, &o.connection, &o.synchronization, &o.stream] {
            assert!(matches!(r, Reading::NotMeasured(_)), "{r:?}");
        }
        assert_eq!(o.source, None);
        b.pass(250);
        assert_eq!(b.look().link, Reading::Healthy);
    }

    /// By this a monitor sees a take that changes nothing, which BCP-008 has as a new start
    /// (and the row `nmos.monitor-new-start` holds back when it is repeated).
    #[test]
    fn a_take_that_changes_nothing_is_seen_and_a_change_elsewhere_is_none() {
        let (_d, mut b) = Bench::new("takes");
        let first = b.look();
        b.take = Some(2);
        let again = b.look();
        assert_ne!(again.taken, first.taken);
        assert_eq!(again.activation, first.activation);
        // The page changes it: the Connection API then shows no activation.
        b.take = None;
        assert_eq!(b.look().taken, again.taken);
        b.take = Some(3);
        assert_ne!(b.look().taken, again.taken);
    }

    /// BCP-008-01 and -02, the rules AMWA's tool leaves to a person: worse at once and counted,
    /// better after the delay; a new source; a reset; turned off, which counts nothing.
    #[test]
    fn a_monitor_worsens_at_once_recovers_after_the_delay_and_counts_what_got_worse() {
        use anyway_control_nmos::ncp::monitor::{Count, Monitor};
        let (_d, mut b) = Bench::new("rules");
        for _ in 0..12 {
            b.pass(250);
            b.look();
        }
        let good = b.look();
        assert_eq!(good.connection, Reading::Healthy);
        let mut m = Monitor::new();
        let at = Duration::from_millis;
        let look = |m: &mut Monitor, ms, o: Observation| {
            m.observe(&o, at(ms));
            let of = |i| m.property(4, i).unwrap();
            // The connection, its count and its message; the synchronisation; the overall one.
            (of(4), of(6), of(5), of(7), m.property(3, 1).unwrap())
        };
        let lost = |value| Count {
            name: "Lost packets".into(),
            description: String::new(),
            value,
            run: 1,
        };
        let well = |alive, lost_so_far| Observation {
            alive,
            synchronization: Reading::Healthy,
            source: Some("A".into()),
            lost: vec![lost(lost_so_far)],
            ..good.clone()
        };
        let bad = |alive, lost_so_far| Observation {
            connection: Reading::Unhealthy("packets lost".into()),
            ..well(alive, lost_so_far)
        };
        look(&mut m, 0, well(1, 0));
        assert_eq!(look(&mut m, 10_000, well(2, 0)).0, 1);
        let worse = look(&mut m, 10_250, bad(3, 7));
        assert_eq!((worse.0, worse.1, worse.4), (3.into(), 1.into(), 3.into()));
        assert_eq!(worse.2, "packets lost");
        // Well again: shown once it has held for 3 s, with what it was; no step to better counts.
        assert_eq!(look(&mut m, 11_000, well(4, 7)).0, 3);
        assert_eq!(look(&mut m, 13_900, well(5, 7)).0, 3);
        let again = look(&mut m, 14_000, well(6, 7));
        assert_eq!((again.0, again.1), (1.into(), 1.into()));
        assert_eq!(again.2, "Previously: packets lost");
        // Another leader: partially healthy for a while, though both were well.
        let other = |alive| Observation {
            source: Some("B".into()),
            ..well(alive, 7)
        };
        assert_eq!(look(&mut m, 20_000, other(7)).3, 2);
        assert_eq!(look(&mut m, 23_000, other(8)).3, 1);
        // A reset takes counts and messages.
        assert_eq!(m.lost()[0]["value"], 7);
        m.reset();
        let reset = look(&mut m, 23_250, other(9));
        assert_eq!((reset.1, reset.2), (0.into(), Value::Null));
        assert_eq!(m.lost()[0]["value"], 0);
        // Turned off: inactive at once, and nothing counted.
        let off = Observation {
            active: false,
            ..other(9)
        };
        let off = look(&mut m, 23_500, off);
        assert_eq!((off.0, off.1, off.4), (0.into(), 0.into(), 0.into()));
        // On again, and packets are lost. A take that changes nothing is a new start: healthy,
        // count and message gone, and after the delay what is true. The next one is held back.
        look(&mut m, 60_000, well(10, 7));
        let take = |taken, alive| Observation {
            taken,
            ..bad(alive, 9)
        };
        let fault = |m: &mut Monitor, ms, o| {
            let seen = look(m, ms, o);
            (seen.0, seen.1, seen.2.is_null())
        };
        let (healthy, faulty) = ((1.into(), 0.into(), true), (3.into(), 1.into(), false));
        assert_eq!(fault(&mut m, 70_000, take(good.taken, 11)), faulty);
        assert_eq!(fault(&mut m, 91_000, take(good.taken + 1, 12)), healthy);
        assert_eq!(fault(&mut m, 94_000, take(good.taken + 1, 13)), faulty);
        assert_eq!(fault(&mut m, 95_000, take(good.taken + 2, 14)), faulty);
    }

    #[test]
    fn a_send_whose_count_stands_still_is_not_healthy() {
        let (_d, mut b) = Bench::new("count");
        for _ in 0..12 {
            b.pass(250);
            b.look();
        }
        let before = b.look();
        assert_eq!(before.connection, Reading::Healthy);
        // The engine's passes go on and hear nothing of the send: no report at all.
        for _ in 0..9 {
            b.ms += 250;
            b.core.tick(b.ms, 1_000 + b.ms);
            b.look();
        }
        let o = b.look();
        assert_ne!(o.connection, Reading::Healthy);
        assert_ne!(o.stream, Reading::Healthy);
        assert_eq!(o.alive, before.alive, "nothing left");
        b.pass(250);
        assert_eq!(b.look().alive, before.alive + 1);
    }

    /// What the monitors of `core` read, by direction, in the patch's order.
    fn read(core: &Core, reader: &mut Reader, ms: u64, want: Direction) -> Vec<Observation> {
        let up = [Link {
            name: "en0".into(),
            up: Some(true),
        }];
        let now = Duration::from_millis(ms);
        let all = reader.read(core, &settings(), &up, now, &|_, _| (1, Some(1)));
        let of = all.into_iter().filter(|(d, _, _)| *d == want);
        of.map(|(_, _, o)| o).collect()
    }

    /// A subscription on outputs 1 and 2, whose card plays or stands still.
    struct Card {
        _dir: Dir,
        core: Core,
        reader: Reader,
        id: u32,
        ms: u64,
        packets: u64,
        played_ms: f64,
    }

    impl Card {
        fn new(tag: &str) -> Card {
            let dir = Dir::new(tag);
            let mut core = open(&dir, 2);
            let map = |n| MapEntry {
                output: n,
                channel: n,
            };
            let id = core.patch().next_id();
            let desk = Subscription {
                id,
                label: "Desk A".into(),
                name: "Desk A".into(),
                identity: None,
                follow: None,
                enabled: true,
                last_ptp: true,
                redundant_set: 0,
                map: vec![map(1), map(2)],
                paths: vec![PathEntry {
                    endpoint: id,
                    sdp: Some(is05::DESK.into()),
                }],
            };
            core.add(0, 1_000, desk).unwrap();
            Card {
                _dir: dir,
                core,
                reader: Reader::default(),
                id,
                ms: 0,
                packets: 0,
                played_ms: 0.0,
            }
        }

        /// One pass, 250 ms on, in which packets come or not and the card plays them or not;
        /// what the Receiver's monitor reads then.
        fn pass(&mut self, comes: bool, plays: bool, no_room: Option<u16>) -> Observation {
            self.ms += 250;
            self.packets += if comes { 250 } else { 0 };
            self.played_ms += if plays { 250.0 } else { 0.0 };
            let sample = Sample {
                session: 1,
                packets: self.packets,
                feed: 1,
                played_ms: self.played_ms,
                rate: 48_000,
                packet_frames: 48,
                ..Sample::default()
            };
            let joined = no_room.is_none();
            let report = Report {
                joined,
                packet_age_ms: comes.then_some(1),
                playing: joined,
                no_room,
                player: 1,
                ptp: None,
                ptp_locked: false,
                ptp_usable: false,
                stream_clock_why: None,
                grandmaster_changed: false,
                failed: None,
                change_waits: false,
                misread_ms: None,
                audio_bytes: 0,
                delay_ms: Some(2.0),
                counters: [0; 4],
                second_path: SecondPath::None,
                look: Default::default(),
            };
            let (ms, unix_ms) = (self.ms, 1_000 + self.ms);
            self.core.sample(ms, unix_ms, self.id, &sample);
            self.core.report(ms, unix_ms, self.id, report);
            self.core.tick(ms, unix_ms);
            read(&self.core, &mut self.reader, ms, Direction::Receiver).remove(0)
        }

        /// How long it is until the stream reads unhealthy, the card taking nothing.
        fn seen_after(&mut self) -> u64 {
            let began = self.ms;
            loop {
                let o = self.pass(true, false, None);
                assert!(self.ms < began + 10_000, "never seen: {:?}", o.stream);
                assert_eq!(o.connection, Reading::Healthy, "its packets come");
                if let Reading::Unhealthy(why) = o.stream {
                    assert!(why.contains("nothing of it is played"), "{why}");
                    return self.ms - began;
                }
            }
        }
    }

    #[test]
    fn a_card_that_stands_still_while_packets_come_is_unhealthy_until_it_plays() {
        let mut c = Card::new("card-stands");
        for _ in 0..12 {
            c.pass(true, true, None);
        }
        assert_eq!(c.pass(true, true, None).stream, Reading::Healthy);
        // It stops: said as soon as the history does. It goes on for as long as it lasts.
        assert_eq!(c.seen_after(), UNPLAYED_MS);
        for _ in 0..20 {
            let o = c.pass(true, false, None);
            assert!(matches!(o.stream, Reading::Unhealthy(_)), "{:?}", o.stream);
        }
        assert_eq!(c.pass(true, true, None).stream, Reading::Healthy);
        // With no packets either, it is not the card.
        let mut last = c.pass(false, false, None);
        for _ in 0..12 {
            last = c.pass(false, false, None);
            assert!(!matches!(last.stream, Reading::Unhealthy(_)), "{last:?}");
        }
        assert!(matches!(last.connection, Reading::Unhealthy(_)));
        // One that never played has a little longer to begin.
        let mut c = Card::new("card-never");
        c.pass(true, false, None);
        assert_eq!(c.seen_after(), FIRST_MS);
    }

    /// What IS-05 calls off is inactive here, though the patch has it on: over the number of
    /// sends that run, or with no memory for its audio.
    #[test]
    fn one_held_over_the_limit_is_inactive_as_in_is05() {
        let mut c = Card::new("held-memory");
        for _ in 0..4 {
            assert!(c.pass(true, true, None).active);
        }
        for _ in 0..4 {
            c.pass(false, false, Some(2));
        }
        assert!(c.core.patch().get(c.id).unwrap().enabled && c.core.is_held(c.id));
        assert!(!c.pass(false, false, Some(2)).active);
        let receiver = receiver_active(&c.core, &settings(), 1);
        assert!(!receiver.master_enable);
        for _ in 0..4 {
            c.pass(true, true, None);
        }
        assert!(c.pass(true, true, None).active, "there is room again");

        // Six sends made on an ordinary engine; a small one runs four.
        let d = Dir::new("held-number");
        let mut core = open(&d, 2);
        for n in 2..=6 {
            let new = NewSend {
                name: format!("Send {n}"),
                sources: vec![1],
                enabled: true,
            };
            core.add_send(1, 1_000, new).unwrap();
        }
        drop(core);
        let small = Store::at(d.file()).with_profile(crate::profile::Profile::Small);
        let new = NewPatch {
            card: Some(crate::patch::CardKind::Virtual),
            name: "Studio A".into(),
            device: None,
            outputs: Vec::new(),
            input_device: None,
            inputs: Vec::new(),
            send_name: "studio-a".into(),
        };
        let core = Core::open_with(small, None, new, SendRules::default(), true, 0, 1_000);
        let seen = read(&core, &mut Reader::default(), 250, Direction::Sender);
        let active: Vec<bool> = seen.iter().map(|o| o.active).collect();
        assert_eq!(active, [true, true, true, true, false, false]);
        for (send, active) in core.patch().sends.iter().zip(active) {
            assert!(send.enabled);
            assert_eq!(
                sender_active(&core, &settings(), send).master_enable,
                active
            );
        }
    }
}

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
use crate::patch::{MapEntry, PathEntry};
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

// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

//! The core against real engine faces (anyway-route-core's AES70 face over OCP.1 on TCP), served
//! in this process on loopback: the mirrors, the devices an engine found, the picks as the
//! engine carries them out, its refusals, and a device that goes away.

use std::net::{Ipv4Addr, SocketAddr};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use anyway_control_client::model::{MethodId, OcaIODirection};
use anyway_route::discover;
use anyway_route::sink::TestSink;
use anyway_route_app::control::Control;
use anyway_route_app::known::Known;
use anyway_route_app::listen::Ear;
use anyway_route_app::{
    CoreConfig, CoreError, DeviceKind, FeedOption, ListenPatch, ListenSource, MobileCore, Options,
};
use anyway_route_core::control::{self, Clock, Listen};
use anyway_route_core::core::{lock, Core, Identity, NewPatch, NewSend, Shared};
use anyway_route_core::dante::document::Id;
use anyway_route_core::network::{ClockState, FoundEngine, SeenStream, CAP_DANTE_FOUND};
use anyway_route_core::patch::{MapEntry, PathEntry, Subscription};
use anyway_route_core::resolve::Sighting;
use anyway_route_core::send_state::{Feed, LinkKind, PtpState, SendAction, SendReport, SendRules};
use anyway_route_core::store::{Mode, Store};
use anyway_route_core::view::blocks::output_of;
use anyway_route_core::view::matrix::{col_key, row_key, LISTEN_DEVICE};
use anyway_route_core::view::streams::key_of;
use anyway_route_core::view::Device;
use anyway_stream::clock::ClockModel;
use anyway_stream::net;
use anyway_stream::proto::pcm::Encoding;
use anyway_stream::proto::ptp::ClockIdentity;
use anyway_stream::proto::sdp::{RefClock, StreamInfo};
use anyway_stream::send_session::{SendConfig, SendSession, Tone};

/// OcaMediaTransportApplication's GetEndpoints.
const GET_ENDPOINTS: MethodId = MethodId {
    level: 3,
    index: 21,
};

/// A limit, not a wait: a machine under load has taken more than 10 s.
const PATIENCE: Duration = Duration::from_secs(60);

struct Folder(PathBuf);

impl Folder {
    fn new(tag: &str) -> Folder {
        // In memory where the system has a folder for that: an engine answers a change once it
        // is on its disk, and how long a busy machine's takes is not what is tried here (where
        // it is, `Way::disk` says how long).
        let memory = PathBuf::from("/dev/shm");
        let at = match memory.is_dir() {
            true => memory,
            false => std::env::temp_dir(),
        };
        let d = at.join(format!(
            "anyway-route-mobile-control-{}-{}-{tag}",
            std::process::id(),
            // In a namespace of its own every run is process 1.
            std::time::UNIX_EPOCH.elapsed().unwrap().as_nanos()
        ));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        Folder(d)
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// Measures what it is told to: by send ID and channel (from 0), and by output (from 0). Not
/// said: not measured.
#[derive(Clone, Default)]
struct Loud {
    on: Arc<AtomicBool>,
    sends: Arc<Mutex<std::collections::BTreeMap<(u32, usize), f32>>>,
    receives: Arc<Mutex<std::collections::BTreeMap<usize, f32>>>,
}

impl anyway_route_core::levels::LevelSource for Loud {
    fn watch(&mut self, on: bool) {
        self.on.store(on, Ordering::Relaxed);
    }
    fn read(
        &mut self,
        plan: &anyway_route_core::levels::LevelPlan,
    ) -> anyway_route_core::levels::MeterFrame {
        use anyway_route_core::levels::Level;
        let mut frame = plan.unmeasured();
        let (sends, receives) = (self.sends.lock().unwrap(), self.receives.lock().unwrap());
        for ((id, _), channels) in plan.sends.iter().zip(&mut frame.sends) {
            for (ch, l) in channels.iter_mut().enumerate() {
                *l = sends.get(&(*id, ch)).map(|db| Level::new(*db, db - 3.0));
            }
        }
        for (output, l) in frame.receives.iter_mut().enumerate() {
            *l = receives.get(&output).map(|db| Level::new(*db, db - 3.0));
        }
        frame
    }
}

/// An engine's face served on loopback, on a runtime of its own; dropped, it is gone.
struct Face {
    core: Shared,
    port: u16,
    runtime: Option<tokio::runtime::Runtime>,
    stop: Arc<AtomicBool>,
}

impl Face {
    fn serve(dir: &Folder, file: &str, name: &str, mode: Mode) -> Face {
        Face::serve_at(dir, file, name, mode, 0)
    }

    /// [`Face::serve`] of an engine that says no device ID (another make, say): seen and
    /// listened to, changed only on the person's yes for the connection.
    fn serve_bare(dir: &Folder, file: &str, name: &str, mode: Mode) -> Face {
        Face::serve_with(dir, file, name, mode, 0, false)
    }

    /// [`Face::serve`] on `port`. It says a device ID of its own, as an engine does.
    fn serve_at(dir: &Folder, file: &str, name: &str, mode: Mode, port: u16) -> Face {
        Face::serve_with(dir, file, name, mode, port, true)
    }

    /// [`Face::serve_at`], saying a device ID (`id`) or none.
    fn serve_with(dir: &Folder, file: &str, name: &str, mode: Mode, port: u16, id: bool) -> Face {
        Face::serve_loud(dir, file, name, mode, port, id, 2, None)
    }

    /// [`Face::serve_with`] with `outputs` outputs, and levels measured by `loud`: without, as
    /// an engine from before them.
    #[allow(clippy::too_many_arguments)]
    fn serve_loud(
        dir: &Folder,
        file: &str,
        name: &str,
        mode: Mode,
        port: u16,
        id: bool,
        outputs: u16,
        loud: Option<Loud>,
    ) -> Face {
        let core = Arc::new(Mutex::new(Core::open_with(
            Store::at(dir.0.join(file)).with_mode(mode),
            None,
            NewPatch {
                // On the virtual card, so that it has its default send to show.
                card: Some(anyway_route_core::patch::CardKind::Virtual),
                name: name.into(),
                device: None,
                outputs: match outputs {
                    2 => vec!["Speakers L".into(), "Speakers R".into()],
                    n => (1..=n).map(|n| format!("Out {n}")).collect(),
                },
                input_device: None,
                inputs: vec!["Mic".into(), "Line".into()],
                send_name: name.into(),
            },
            SendRules::default(),
            true,
            0,
            1_000,
        )));
        let start = Instant::now();
        let clock: Clock = Arc::new(move || {
            let ms = start.elapsed().as_millis() as u64;
            (ms, 1_000 + ms)
        });
        let runtime = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(1)
            .enable_all()
            .build()
            .unwrap();
        let mut face = control::build(core.clone(), clock);
        if let Some(loud) = loud {
            face = face.with_levels(Box::new(loud));
        }
        let served = runtime
            .block_on(control::serve_on(
                face,
                Listen {
                    tcp: SocketAddr::from((Ipv4Addr::LOCALHOST, port)),
                    web: None,
                    core_web: None,
                },
            ))
            .expect("the face binds on loopback");
        let addr = served.server.bound()[0].addr;
        assert!(addr.ip().is_loopback());
        runtime.spawn(served.server.run());
        // As the engine does after each pass that leaves notices.
        let stop = Arc::new(AtomicBool::new(false));
        let (notify, stopping) = (served.notify, stop.clone());
        std::thread::spawn(move || {
            while !stopping.load(Ordering::Relaxed) {
                notify();
                std::thread::sleep(Duration::from_millis(20));
            }
        });
        if id {
            // Its own: told apart from any other face of the run.
            static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
            let n = NEXT.fetch_add(1, Ordering::Relaxed);
            let mut aid = [0xa5; 16];
            aid[8..].copy_from_slice(&n.to_be_bytes());
            lock(&core).set_identity(anyway_route_core::core::Identity { aid, caps: 0 });
        }
        Face {
            core,
            port: addr.port(),
            runtime: Some(runtime),
            stop,
        }
    }

    fn id(&self) -> String {
        format!("127.0.0.1:{}", self.port)
    }

    fn gone(mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(rt) = self.runtime.take() {
            rt.shutdown_timeout(Duration::from_secs(1));
        }
    }
}

impl Drop for Face {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(rt) = self.runtime.take() {
            rt.shutdown_background();
        }
    }
}

fn phone(dir: &Folder) -> Arc<MobileCore> {
    phone_with(
        dir,
        Arc::new(|| Ok(Box::new(TestSink::new(2, 48_000)) as _)),
    )
}

/// [`phone`] on another network: the tests' engines (loopback) are on none of its subnets, so
/// nothing found there is to be connected to; what the person added there still is.
fn phone_elsewhere(dir: &Folder) -> Arc<MobileCore> {
    MobileCore::with_options(
        CoreConfig {
            state_dir: dir.0.join("phone").to_string_lossy().into_owned(),
            interface: None,
            multicast: true,
            sap: true,
            loopback_only: false,
        },
        Options {
            interface: Some(Ipv4Addr::LOCALHOST),
            audio: Arc::new(|| Ok(Box::new(TestSink::new(2, 48_000)) as _)),
            sap: false,
            pair_loopback: false,
        },
    )
}

/// A phone in Direct whose sound output is opened by `audio`.
fn phone_with(dir: &Folder, audio: anyway_route_app::listen::OpenAudio) -> Arc<MobileCore> {
    let core = MobileCore::with_options(
        CoreConfig {
            state_dir: dir.0.join("phone").to_string_lossy().into_owned(),
            interface: None,
            multicast: true,
            sap: true,
            loopback_only: false,
        },
        Options {
            interface: Some(Ipv4Addr::LOCALHOST),
            audio,
            sap: false,
            pair_loopback: true,
        },
    );
    // Each press switches at once, as most tests here press.
    if core.lock().mode() != "direct" {
        assert_eq!(core.lock().hold(0), "");
    }
    core
}

/// Channel `channel` of `stream` in both ears.
fn both_ears(stream: &str, channel: u16) -> ListenPatch {
    let s = ListenSource {
        stream: stream.to_string(),
        channel,
    };
    ListenPatch {
        left: Some(s.clone()),
        right: Some(s),
    }
}

/// Channels 1 and 2 of `stream` in L and R.
fn left_right(stream: &str) -> ListenPatch {
    let s = |channel| {
        Some(ListenSource {
            stream: stream.to_string(),
            channel,
        })
    };
    ListenPatch {
        left: s(1),
        right: s(2),
    }
}

/// Adds the engine at `host:port`, which answers now, as the person does: whoever answers there
/// first is the one meant, and nothing is asked.
fn add_live(core: &MobileCore, host: &str, port: u16) {
    core.add_address(host.into(), port);
    let name = format!("{}:{port}", host.trim());
    let live = |r: &anyway_route_app::DeviceRow| r.reachable && r.id.eq_ignore_ascii_case(&name);
    until("it answers", || core.devices().iter().any(live));
}

/// Adds the engine at loopback `port`, one that says no device ID. Its row's id.
fn add_bare(core: &MobileCore, port: u16) -> String {
    add_live(core, "127.0.0.1", port);
    format!("127.0.0.1:{port}")
}

fn until(what: &str, mut f: impl FnMut() -> bool) {
    let start = Instant::now();
    while !f() {
        assert!(start.elapsed() < PATIENCE, "{what}: not in time");
        std::thread::sleep(Duration::from_millis(20));
    }
}

#[test]
fn an_engine_is_mirrored_and_a_pick_is_what_it_then_holds() {
    let dir = Folder::new("pick");
    let face = Face::serve(&dir, "a.toml", "Desk", Mode::Normal);
    let core = phone(&dir);
    add_live(&core, "127.0.0.1", face.port);
    let id = face.id();
    until("the engine is read", || {
        core.devices()
            .iter()
            .any(|r| r.id == id && r.reachable && r.kind == DeviceKind::Engine)
    });
    let row = core.devices().into_iter().find(|r| r.id == id).unwrap();
    assert_eq!(row.name, "Desk");

    let d = core.device(id.clone()).unwrap();
    assert_eq!(
        d.outputs
            .iter()
            .map(|o| o.label.as_str())
            .collect::<Vec<_>>(),
        ["Speakers L", "Speakers R"]
    );
    // Its own send is offered: the engine's streams come first.
    let group = &d.outputs[0].groups[0];
    let first: FeedOption = group.options[0].clone();
    assert_eq!(first.label, "Desk 1");
    assert_eq!(d.outputs[0].current, None);

    // A change made by another controller (here, in the engine itself) comes into the mirror
    // when the engine says it changed.
    lock(&face.core)
        .add(
            0,
            1_000,
            Subscription {
                id: 40,
                label: "Desk".into(),
                name: "Desk".into(),
                identity: None,
                follow: None,
                enabled: true,
                last_ptp: false,
                redundant_set: 0,
                delay_us: None,
                map: vec![MapEntry {
                    output: 1,
                    channel: 2,
                }],
                paths: vec![PathEntry {
                    endpoint: 40,
                    sdp: None,
                }],
            },
        )
        .unwrap();
    until("the change made elsewhere is mirrored", || {
        core.device(id.clone())
            .and_then(|d| d.outputs[0].current.clone())
            .is_some_and(|c| c.label == "Desk 2")
    });

    // The engine goes: the device is unreachable, and a write says so.
    face.gone();
    until("the engine is seen gone", || {
        core.devices().iter().any(|r| r.id == id && !r.reachable)
    });
    assert_eq!(
        core.set_name(id.clone(), "Gone".into()),
        Err(CoreError::Unreachable)
    );
}

/// The crossing of engine `id`'s first send channel ("Desk 1") and its output `output`, as
/// `act` takes it.
fn first_crossing(core: &MobileCore, id: &str, output: u16) -> String {
    let m: serde_json::Value = serde_json::from_str(&core.route_view().matrix()).unwrap();
    let row = m["sends"][0]["devices"][0]["groups"][0]["channels"][0]["key"].clone();
    serde_json::json!({ "type": "cell", "row": row, "col": col_key(id, output) }).to_string()
}

#[test]
fn a_pinned_engine_refuses_and_the_refusal_is_said_as_the_page_says_it() {
    let dir = Folder::new("pinned");
    let face = Face::serve(&dir, "p.toml", "Booth", Mode::Pinned);
    let core = phone(&dir);
    add_live(&core, "127.0.0.1", face.port);
    let id = face.id();
    until("the engine is read", || {
        core.device(id.clone())
            .is_some_and(|d| !d.outputs.is_empty())
    });
    let cell = first_crossing(&core, &id, 1);
    assert_eq!(
        core.act("direct".into(), cell),
        Err(CoreError::Refused {
            reason: "\u{2068}Booth\u{2069} is pinned: its patch file decides, not this app.".into()
        })
    );
    // And in Edit at the press, so that nothing of it waits for TAKE.
    into_edit(&core);
    assert!(core
        .act("edit".into(), first_crossing(&core, &id, 1))
        .is_err());
    assert_eq!(lock_state(&core)["word"], "Edit");
}

#[test]
fn the_devices_an_engine_found_are_listed_and_mirrored() {
    let dir = Folder::new("found");
    let a = Face::serve(&dir, "a.toml", "Alpha", Mode::Normal);
    let b = Face::serve(&dir, "b.toml", "Bravo", Mode::Normal);
    lock(&a.core).set_engines(
        1_000,
        vec![
            FoundEngine {
                addresses: Vec::new(),
                name: "Bravo".into(),
                ws_url: String::new(),
                address: b.id(),
                aid: [0; 16],
                caps: 0,
            },
            FoundEngine {
                addresses: Vec::new(),
                name: "Stage box".into(),
                ws_url: String::new(),
                address: "192.0.2.40".into(),
                aid: [0; 16],
                caps: CAP_DANTE_FOUND,
            },
        ],
    );
    let core = phone(&dir);
    add_live(&core, "127.0.0.1", a.port);
    until("Bravo is mirrored from Alpha's list", || {
        core.devices()
            .iter()
            .any(|r| r.id == b.id() && r.reachable && r.name == "Bravo")
    });
    let rows = core.devices();
    let dante = rows.iter().find(|r| r.name == "Stage box").unwrap();
    assert_eq!(dante.kind, DeviceKind::Dante);
    assert!(dante.reachable);
    // A Dante device is set up in Dante Controller: refused before any engine is asked.
    assert_eq!(
        core.set_name(dante.id.clone(), "Stage".into()),
        Err(CoreError::Refused {
            reason: anyway_route_app::words::DANTE.into()
        })
    );
    // In name order.
    let names: Vec<&str> = rows.iter().map(|r| r.name.as_str()).collect();
    assert_eq!(names, ["Alpha", "Bravo", "Stage box"]);
}

/// The Dante device a line is for in the tests here.
const AMP: [u8; 16] = [2, 0, 0, 0xff, 0xfe, 0, 0, 9, 0, 0, 0, 0, 0, 0, 0, 0];

/// `face` hears two streams, "Desk : 1" and "Desk : 2", and has found two Dante devices.
fn with_dante(face: &Face) {
    let mut c = lock(&face.core);
    c.set_clock(ClockState {
        locked: true,
        leader: Some("02-00-00-FF-FE-00-00-01".into()),
        ..ClockState::default()
    });
    c.send_link(0, 0, LinkKind::Wired);
    c.send_clock(0, 0, PtpState::Following);
    let identity = Identity {
        aid: [0x5a; 16],
        caps: 0,
    };
    c.carry_lines(0, 0, identity, Ipv4Addr::new(192, 0, 2, 10));
    for n in [1u8, 2] {
        let origin = Ipv4Addr::new(192, 0, 2, 20 + n);
        let stream = StreamInfo {
            name: format!("Desk : {n}"),
            origin,
            session_id: n.into(),
            session_version: 1,
            destination: Ipv4Addr::new(239, 69, 20 + n, 1),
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
        };
        let seen = SeenStream {
            name: stream.name.clone(),
            origin,
            session_id: n.into(),
            host: origin.into(),
            destination: Ipv4Addr::new(239, 69, 20 + n, 1),
            port: 5004,
            channels: 2,
            encoding: "L24",
            sample_rate: 48_000,
            packet_time_us: 1_000,
        };
        let key = format!("sap {origin} {n}");
        c.seen_announced(40_000, &key, vec![seen]);
        let sighting = Sighting {
            key,
            heard_from: Some(origin),
            second: None,
            addresses: Vec::new(),
            keywords: None,
            stream,
        };
        c.found(40_000, 41_000, sighting);
    }
    let found = |name: &str, address: &str, aid| FoundEngine {
        addresses: Vec::new(),
        name: name.into(),
        ws_url: String::new(),
        address: address.into(),
        aid,
        caps: CAP_DANTE_FOUND,
    };
    let mut other = AMP;
    other[7] = 10;
    let all = vec![
        found("Left amp", "192.0.2.40", AMP),
        found("Right amp", "192.0.2.41", other),
    ];
    c.set_engines(40_000, all);
}

/// A stereo Dante output block of this name, sent by the engine itself.
fn with_block(face: &Face, name: &str) -> Id {
    let mut c = lock(&face.core);
    let own = c.own_line_id().unwrap();
    c.add_block(40_000, 41_000, name, 2, own).unwrap()
}

/// What each channel of the engine's first block has, by its core.
fn block_plays(face: &Face) -> Vec<(u16, String, u16)> {
    let c = lock(&face.core);
    let lines = c.lines().unwrap();
    let routes = &lines.document.unwrap().lines[0].routes;
    let of = |r: &anyway_route_core::dante::document::Route| (r.channel, r.stream.clone(), r.from);
    routes.iter().map(of).collect()
}

/// A Dante output block of an engine is a Receive section of the app, as of the page: routed in Direct
/// and by TAKE, seen when somebody else routes it, and never said to play. Where it is set up is said.
#[test]
fn a_dante_output_block_is_a_section_that_routes_and_is_never_said_to_play() {
    let json = |text: String| serde_json::from_str::<serde_json::Value>(&text).unwrap();
    let dir = Folder::new("dante-block");
    let face = Face::serve(&dir, "a.toml", "Alpha", Mode::Normal);
    with_dante(&face);
    let core = phone(&dir);
    add_live(&core, "127.0.0.1", face.port);
    let words = |id: &str| {
        let said = core.route_view().no_page(id.to_string());
        json(said.unwrap())["words"].as_str().unwrap().to_string()
    };
    until("the Dante devices are read", || {
        core.devices()
            .iter()
            .filter(|r| r.kind == DeviceKind::Dante)
            .count()
            == 2
    });
    let amp = "Left amp is a Dante device: it is set up in Dante Controller";
    assert_eq!(words("dante:192.0.2.40"), amp);

    // Made on the page meanwhile: heard of, with nothing asked.
    with_block(&face, "Stage amps");
    let cell = |stream: u8, channel: u16, of_block: u16| {
        let to = format!("239.69.{}.1:5004", 20 + stream);
        let row = row_key(&format!("Desk : {stream}"), &to, channel);
        let col = col_key(&face.id(), output_of(1, of_block).unwrap());
        (row, col)
    };
    let matrix = || json(core.route_view().matrix());
    let status = |(row, col): &(String, String)| matrix()["routes"][row][col].clone();
    let section = || {
        let all = matrix()["receives"].as_array().unwrap().clone();
        all.last().unwrap().clone()
    };
    until("the block is a section", || {
        section()["key"] == anyway_route_core::view::blocks::SECTION_KEY
    });
    let device = section()["devices"][0].clone();
    assert_eq!(device["name"], "Stage amps");
    assert_eq!(device["blocks"][0]["kind"], "danteOut");
    assert_eq!(device["blocks"][0]["channels"].as_array().unwrap().len(), 2);
    assert_eq!(
        words(device["key"].as_str().unwrap()),
        "Stage amps: Dante output block. Sources: matrix. Settings: routing page, Dante out."
    );

    // Direct: at once, and shown when the act is done.
    let target = |(row, col): &(String, String)| {
        serde_json::json!({ "type": "cell", "row": row, "col": col }).to_string()
    };
    let one = cell(1, 2, 1);
    let said = core.act_to("direct".into(), target(&one), true).unwrap();
    assert!(!said.to_lowercase().contains("play"), "{said}");
    assert_eq!(block_plays(&face), [(1, "Desk : 1".to_string(), 2)]);
    let shown = status(&one);
    // No runner sends here, and that is what is said.
    assert_eq!(
        (&shown["kind"], &shown["words"]),
        (&"nosound".into(), &"Silent".into())
    );
    assert!(lock(&face.core).patch().subscriptions.is_empty());

    // Somebody else gives it another source: the app follows.
    let (two, now) = (cell(2, 1, 1), block_plays(&face));
    let uid = lock(&face.core).lines().unwrap().document.unwrap().lines[0].uid;
    let mut c = lock(&face.core);
    let from = Some(Ipv4Addr::new(192, 0, 2, 22));
    let source = c.line_source("Desk : 2", 1, from, 2).unwrap();
    c.route_line(41_000, 42_000, uid, 1, Some(source)).unwrap();
    drop(c);
    assert_ne!(block_plays(&face), now);
    until("the other source is shown", || {
        status(&two).is_object() && status(&one).is_null()
    });

    // Off again, by the same press.
    core.act_to("direct".into(), target(&two), false).unwrap();
    assert_eq!(block_plays(&face), []);
    assert!(status(&two).is_null());

    // Edit: planned, and carried out by TAKE.
    into_edit(&core);
    let planned = cell(1, 1, 2);
    press_edit(&core, target(&planned));
    assert_eq!(block_plays(&face), []);
    press_take(&core, "Take 1");
    core.take();
    assert_eq!(block_plays(&face), [(2, "Desk : 1".to_string(), 1)]);
    assert!(status(&planned).is_object());

    // Not reachable: grey, and still a column.
    let id = face.id();
    face.gone();
    until("it is gone", || {
        core.devices().iter().any(|r| r.id == id && !r.reachable)
    });
    // Its stream is known by name alone then.
    let col = &planned.1;
    let left = core.route_view().matrix();
    let left = json(left)["routes"].clone();
    let mut on = left
        .as_object()
        .unwrap()
        .values()
        .filter_map(|r| r.get(col));
    assert_eq!(on.next().expect("its route")["kind"], "unknown");
}

/// A device an engine lists by a host name is not mirrored: the phone would resolve the name
/// through DNS and connect wherever that says (system review 2026-12-22, finding 2). Here the
/// name is `localhost`, where an engine does answer, so before the rule it was mirrored and
/// reached.
#[test]
fn a_device_an_engine_lists_by_name_is_not_mirrored() {
    let dir = Folder::new("found-name");
    let a = Face::serve(&dir, "a.toml", "Alpha", Mode::Normal);
    let b = Face::serve(&dir, "b.toml", "Bravo", Mode::Normal);
    let c = Face::serve(&dir, "c.toml", "Charlie", Mode::Normal);
    let found = |name: &str, address: String| FoundEngine {
        addresses: Vec::new(),
        name: name.into(),
        ws_url: String::new(),
        address,
        aid: [0; 16],
        caps: 0,
    };
    lock(&a.core).set_engines(
        1_000,
        vec![
            found("By name", format!("localhost:{}", c.port)),
            found("Bravo", b.id()),
        ],
    );
    let core = phone(&dir);
    add_live(&core, "127.0.0.1", a.port);
    until("Bravo is mirrored from Alpha's list", || {
        core.devices().iter().any(|r| r.id == b.id() && r.reachable)
    });
    // Time for a mirror by name to have been made and reached, had there been one.
    std::thread::sleep(Duration::from_millis(500));
    let ids: Vec<String> = core.devices().into_iter().map(|r| r.id).collect();
    assert!(!ids.iter().any(|i| i.contains("localhost")), "{ids:?}");
    assert!(!core.devices().iter().any(|r| r.name == "Charlie"));
}

#[test]
fn an_address_where_nothing_answers_is_listed_unreachable() {
    let dir = Folder::new("nothing");
    let core = phone(&dir);
    // A loopback port where nothing listens.
    let port = std::net::TcpListener::bind((Ipv4Addr::LOCALHOST, 0))
        .unwrap()
        .local_addr()
        .unwrap()
        .port();
    core.add_address("127.0.0.1".into(), port);
    let rows = core.devices();
    assert_eq!(rows.len(), 1);
    assert!(!rows[0].reachable);
    let started = Instant::now();
    assert_eq!(
        core.set_name(rows[0].id.clone(), "Nobody".into()),
        Err(CoreError::Unreachable)
    );
    assert!(started.elapsed() < Duration::from_secs(4));
    // Twice is once.
    core.add_address("127.0.0.1".into(), port);
    assert_eq!(core.devices().len(), 1);
}

/// A write that runs out of time (the engine answers nothing for 8 s) is Unreachable, and does
/// not leave the mirror marked as being read again: the next pick, once the engine answers, is
/// made. The connection itself stays up through it.
#[test]
fn a_write_that_times_out_leaves_the_next_pick_free() {
    let dir = Folder::new("timeout");
    let face = Face::serve(&dir, "t.toml", "Slow", Mode::Normal);
    let core = phone(&dir);
    add_live(&core, "127.0.0.1", face.port);
    let id = face.id();
    until("the engine is read", || {
        core.device(id.clone())
            .is_some_and(|d| !d.outputs.is_empty() && !d.outputs[0].groups.is_empty())
    });
    // The engine's face waits on its core, held here past WRITE_WAIT.
    let held = face.core.clone();
    let (taken_tx, taken_rx) = std::sync::mpsc::channel();
    let holder = std::thread::spawn(move || {
        let _core = lock(&held);
        taken_tx.send(()).unwrap();
        std::thread::sleep(Duration::from_secs(8));
    });
    taken_rx.recv().unwrap();
    let started = Instant::now();
    assert_eq!(
        core.act("direct".into(), first_crossing(&core, &id, 2)),
        Err(CoreError::Unreachable)
    );
    assert!(started.elapsed() < Duration::from_secs(6));
    holder.join().unwrap();
    std::thread::sleep(Duration::from_millis(500));
    assert!(core.devices().iter().any(|r| r.id == id && r.reachable));
    // Nothing was sent to an engine that stood still, so it made nothing of it later.
    assert!(played_on(&face, 2).is_empty());
    // Not "being read again": the pick is planned and made.
    core.act("direct".into(), first_crossing(&core, &id, 1))
        .unwrap();
    let d = core.device(id.clone()).unwrap();
    assert!(d.outputs[0]
        .current
        .as_ref()
        .is_some_and(|c| c.label == "Slow 1"));
}

/// A pick made while the engine still owes the answers to one that ran out of time: it is planned
/// from what the engine holds then, not from what was read before the first. Else both would add a
/// subscription in one redundant set, and the second would be the other's second path: made, by the
/// engine's word, and never heard.
#[test]
fn a_pick_right_after_one_that_timed_out_knows_what_that_one_did() {
    let dir = Folder::new("timeout-next");
    let face = Face::serve(&dir, "n.toml", "Slow", Mode::Normal);
    let core = phone(&dir);
    add_live(&core, "127.0.0.1", face.port);
    let id = face.id();
    until("the engine is read", || {
        core.device(id.clone())
            .is_some_and(|d| !d.outputs.is_empty() && !d.outputs[0].groups.is_empty())
    });
    let held = face.core.clone();
    let (taken_tx, taken_rx) = std::sync::mpsc::channel();
    let holder = std::thread::spawn(move || {
        let _core = lock(&held);
        taken_tx.send(()).unwrap();
        std::thread::sleep(Duration::from_secs(4));
    });
    taken_rx.recv().unwrap();
    // Nothing was sent of the first: it is made with the next press of it.
    assert_eq!(want(&core, &id, 2, true), Err(CoreError::Unreachable));
    assert_eq!(want(&core, &id, 1, true), Ok(()));
    holder.join().unwrap();
    assert_eq!(want(&core, &id, 2, true), Ok(()));
    let shown = [1, 2].map(|output| shown_on(&core, &id, output));
    assert_eq!(shown, [Some("Slow 1".to_string()), Some("Slow 1".into())]);
    let patch = lock(&face.core).patch().clone();
    let plays = [1, 2].map(|o| patch.plays(o).map(|(name, _)| name.to_string()));
    assert_eq!(plays, [Some("Slow".to_string()), Some("Slow".to_string())]);
}

/// How the phone ended a connection: `Ok` when politely (what it had not got out yet is still
/// sent by its system), an error when at once, with nothing more sent.
type Ended = Result<(), std::io::ErrorKind>;

/// The way from the phone to an engine. While it is cut, what the phone sends waits, and comes
/// through once it is mended, as TCP sends it again after a Wi-Fi that was away.
struct Way {
    port: u16,
    /// How many of the phone's messages still pass; None: all.
    passes: Arc<(Mutex<Option<usize>>, std::sync::Condvar)>,
    /// The engine stands still: it takes the phone's keep-alives and none of its commands, which
    /// wait.
    hangs: Arc<AtomicBool>,
    /// When each of the phone's commands came, and each of its keep-alives.
    came: Arc<Mutex<(Vec<Instant>, Vec<Instant>)>>,
    /// How long the engine takes to make a change, in ms: it answers once that is on its disk.
    disk: Arc<std::sync::atomic::AtomicU64>,
    /// Cut at the phone's next change: what it asks before it passes, and it does not.
    at_change: Arc<AtomicBool>,
    /// How many of the phone's changes have come ([`changes`]).
    changed: Arc<AtomicUsize>,
    /// This many more endpoints in every answer that lists an engine's: a large one.
    more: Arc<AtomicUsize>,
    /// The most bytes the engine's answers come through with in 100 ms; 0: no limit.
    narrow: Arc<AtomicUsize>,
    /// How long everything takes, in ms, each way.
    takes: Arc<std::sync::atomic::AtomicU64>,
    /// How many bytes and messages the engine has said.
    said: Arc<(
        std::sync::atomic::AtomicUsize,
        std::sync::atomic::AtomicUsize,
    )>,
    /// The engine is one from before `Anyway Routes`: a question for that object reaches none.
    older: Arc<AtomicBool>,
    /// How the phone's connections ended, in turn.
    ended: Arc<Mutex<Vec<Ended>>>,
}

impl Way {
    fn to(engine_port: u16) -> Way {
        use anyway_control_client::ocp1::Framer;
        use std::io::{Read, Write};
        let listener = std::net::TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
        let way = Way {
            port: listener.local_addr().unwrap().port(),
            passes: Arc::default(),
            hangs: Arc::default(),
            came: Arc::default(),
            disk: Arc::default(),
            at_change: Arc::default(),
            changed: Arc::default(),
            more: Arc::default(),
            narrow: Arc::default(),
            takes: Arc::default(),
            older: Arc::default(),
            said: Arc::default(),
            ended: Arc::default(),
        };
        let (passes, takes, ended) = (way.passes.clone(), way.takes.clone(), way.ended.clone());
        let (at_change, more) = (way.at_change.clone(), way.more.clone());
        let (narrow, hangs, came) = (way.narrow.clone(), way.hangs.clone(), way.came.clone());
        let (disk, changed) = (way.disk.clone(), way.changed.clone());
        let (older, said_all) = (way.older.clone(), way.said.clone());
        // What `from` says, each piece with when it is due at the other end.
        let read = move |mut from: std::net::TcpStream, ended: Option<Arc<Mutex<Vec<Ended>>>>| {
            let (tx, rx) = std::sync::mpsc::channel::<(Instant, Vec<u8>)>();
            let takes = takes.clone();
            std::thread::spawn(move || {
                let mut buf = [0u8; 8192];
                let end = loop {
                    match from.read(&mut buf) {
                        Ok(0) => break Ok(()),
                        Ok(n) => {
                            let due = Duration::from_millis(takes.load(Ordering::Relaxed));
                            let _ = tx.send((Instant::now() + due, buf[..n].to_vec()));
                        }
                        Err(e) => break Err(e.kind()),
                    }
                };
                if let Some(ended) = ended {
                    ended.lock().unwrap().push(end);
                }
            });
            rx
        };
        std::thread::spawn(move || {
            for phone in listener.incoming() {
                let (Ok(mut phone), Ok(mut engine)) = (
                    phone,
                    std::net::TcpStream::connect((Ipv4Addr::LOCALHOST, engine_port)),
                ) else {
                    return;
                };
                let _ = (phone.set_nodelay(true), engine.set_nodelay(true));
                let asked = read(phone.try_clone().unwrap(), Some(ended.clone()));
                let answered = read(engine.try_clone().unwrap(), None);
                // The questions for the engine's endpoints not yet answered.
                let lists = Arc::new(Mutex::new(std::collections::BTreeSet::new()));
                let (asked_for, more, narrow) = (lists.clone(), more.clone(), narrow.clone());
                let said_all = said_all.clone();
                std::thread::spawn(move || {
                    let mut framer = Framer::new(1 << 20);
                    'way: for (due, said) in answered {
                        std::thread::sleep(due.saturating_duration_since(Instant::now()));
                        framer.push(&said);
                        while let Ok(Some(pdu)) = framer.next_pdu() {
                            said_all.0.fetch_add(pdu.len(), Ordering::Relaxed);
                            said_all.1.fetch_add(1, Ordering::Relaxed);
                            let pdu = swollen(&pdu, &asked_for, more.load(Ordering::Relaxed));
                            let most = match narrow.load(Ordering::Relaxed) {
                                0 => pdu.len(),
                                most => most,
                            };
                            for piece in pdu.chunks(most) {
                                if phone.write_all(piece).is_err() {
                                    break 'way;
                                }
                                if piece.len() < pdu.len() {
                                    std::thread::sleep(Duration::from_millis(100));
                                }
                            }
                        }
                    }
                    let _ = phone.shutdown(std::net::Shutdown::Both);
                });
                let (of, at_change) = (passes.clone(), at_change.clone());
                let (hangs, came, disk) = (hangs.clone(), came.clone(), disk.clone());
                let (changed, older) = (changed.clone(), older.clone());
                std::thread::spawn(move || {
                    let mut framer = Framer::new(1 << 20);
                    let mut waiting: Vec<Vec<u8>> = Vec::new();
                    loop {
                        let hung = hangs.load(Ordering::Relaxed);
                        for pdu in waiting.drain(..if hung { 0 } else { waiting.len() }) {
                            if engine.write_all(&pdu).is_err() {
                                return;
                            }
                        }
                        let next = asked.recv_timeout(Duration::from_millis(20));
                        let (due, said) = match next {
                            Ok(next) => next,
                            Err(std::sync::mpsc::RecvTimeoutError::Timeout) => continue,
                            Err(_) => break,
                        };
                        std::thread::sleep(due.saturating_duration_since(Instant::now()));
                        framer.push(&said);
                        while let Ok(Some(mut pdu)) = framer.next_pdu() {
                            if older.load(Ordering::Relaxed) {
                                let there =
                                    pdu.windows(4).position(|w| w == 64001u32.to_be_bytes());
                                if let Some(at) = there {
                                    pdu[at + 3] += 1;
                                }
                            }
                            // The type of a message is its 8th byte: 4, a keep-alive.
                            let alive = pdu.get(7) == Some(&4);
                            {
                                let mut came = came.lock().unwrap();
                                let which = if alive { &mut came.1 } else { &mut came.0 };
                                which.push(Instant::now());
                            }
                            if !alive && hangs.load(Ordering::Relaxed) {
                                waiting.push(pdu);
                                continue;
                            }
                            if changes(&pdu, &lists) {
                                changed.fetch_add(1, Ordering::Relaxed);
                                if at_change.swap(false, Ordering::Relaxed) {
                                    *of.0.lock().unwrap() = Some(0);
                                }
                                let disk = disk.load(Ordering::Relaxed);
                                std::thread::sleep(Duration::from_millis(disk));
                            }
                            let left = of.0.lock().unwrap();
                            let mut left = of.1.wait_while(left, |l| *l == Some(0)).unwrap();
                            *left = left.map(|l| l - 1);
                            drop(left);
                            if engine.write_all(&pdu).is_err() {
                                return;
                            }
                        }
                    }
                    let _ = engine.shutdown(std::net::Shutdown::Both);
                });
            }
        });
        way
    }

    /// Cut after `passes` more messages of the phone; None: whole again.
    fn cut_after(&self, passes: Option<usize>) {
        *self.passes.0.lock().unwrap() = passes;
        self.passes.1.notify_all();
    }

    fn hangs(&self, hangs: bool) {
        self.hangs.store(hangs, Ordering::Relaxed);
    }

    /// How many of the phone's commands have come.
    fn commands(&self) -> usize {
        self.came.lock().unwrap().0.len()
    }

    /// How many of the phone's changes have come.
    fn changed(&self) -> usize {
        self.changed.load(Ordering::Relaxed)
    }

    /// Cut when the phone's next change comes: the engine does not get it.
    fn cut_at_change(&self) {
        self.at_change.store(true, Ordering::Relaxed);
    }

    /// From now on an answer takes `ms` at least: half of it there, half back.
    fn there_and_back(&self, ms: u64) {
        self.takes.store(ms / 2, Ordering::Relaxed);
    }

    /// The phone's connection has ended, and at once: its system sends nothing of it again.
    fn end_seen(&self) {
        until("the end is seen", || !self.ended.lock().unwrap().is_empty());
        assert_eq!(
            *self.ended.lock().unwrap(),
            [Err(std::io::ErrorKind::ConnectionReset)]
        );
    }

    /// No connection of the phone's has ended.
    fn none_ended(&self) -> bool {
        self.ended.lock().unwrap().is_empty()
    }

    /// An engine of its own and a phone that has read it over this way.
    fn mirrored(dir: &Folder) -> (Face, Way, Arc<MobileCore>, String) {
        let face = Face::serve(dir, "l.toml", "Slow", Mode::Normal);
        let (way, core, id) = Way::another(dir, &face, false);
        (face, way, core, id)
    }

    /// A phone with its files in `dir` that has read `face` over a way of its own, which says it
    /// is an engine without `Anyway Routes` when `older`.
    fn another(dir: &Folder, face: &Face, older: bool) -> (Way, Arc<MobileCore>, String) {
        let way = Way::to(face.port);
        way.older.store(older, Ordering::Relaxed);
        let core = phone(dir);
        add_live(&core, "127.0.0.1", way.port);
        let id = format!("127.0.0.1:{}", way.port);
        until("the engine is read", || {
            core.device(id.clone())
                .is_some_and(|d| !d.outputs.is_empty() && !d.outputs[0].groups.is_empty())
        });
        (way, core, id)
    }
}

/// Whether `pdu`, the phone's, changes something (a rename, a route, a send): not a question.
/// Those for the engine's endpoints are noted in `lists`.
fn changes(pdu: &[u8], lists: &Mutex<std::collections::BTreeSet<u32>>) -> bool {
    use anyway_control_client::ocp1::{decode_pdu, Pdu};
    use anyway_control_face::numbers::objects;
    let Ok(Pdu::Commands { messages, .. }) = decode_pdu(pdu).map(|d| d.pdu) else {
        return false;
    };
    for m in &messages {
        // OcaMediaTransportApplication's GetEndpoints.
        if m.target == objects::STREAMS && m.method == GET_ENDPOINTS {
            lists.lock().unwrap().insert(m.handle);
        }
    }
    // The last: single entries of a map (`Anyway Routes`).
    let here = |target| target == 1 || target == objects::STREAMS || target == 64001;
    messages.iter().any(|m| here(m.target) && m.param_count > 0)
}

/// `pdu`, the engine's, with `more` streams played on no output in an answer to one of `lists`.
fn swollen(pdu: &[u8], lists: &Mutex<std::collections::BTreeSet<u32>>, more: usize) -> Vec<u8> {
    use anyway_control_client::model::OcaMediaStreamEndpoint;
    use anyway_control_client::ocp1::{decode_pdu, encode_pdu, Params, Pdu};
    let Ok(Pdu::Responses(mut said)) = decode_pdu(pdu).map(|d| d.pdu) else {
        return pdu.to_vec();
    };
    let mut lists = lists.lock().unwrap();
    let mut grown: Vec<Option<Vec<u8>>> = Vec::new();
    for r in &said {
        let list = lists.remove(&r.handle) && more > 0 && r.status == 0;
        grown.push(list.then(|| {
            let (mut all,) =
                <(Vec<OcaMediaStreamEndpoint>,)>::decode_params(r.param_count, r.params).unwrap();
            for n in 0..more as u32 {
                let name = format!("One of the many streams of a large system {n}");
                let mut e = anyway_route_core::view::new_subscription(&name, Vec::new(), 0);
                // With a description, as an engine keeps it: some 700 bytes in all.
                e.adaptation_data.extend_from_slice(&[b'x'; 500]);
                e.id_internal = 1_000_000 + n;
                all.push(e);
            }
            let mut out = Vec::new();
            (all,).encode_params(&mut out).unwrap();
            out
        }));
    }
    for (r, grown) in said.iter_mut().zip(&grown) {
        if let Some(params) = grown {
            r.params = params;
        }
    }
    let mut out = Vec::new();
    encode_pdu(&Pdu::Responses(said), &mut out).unwrap();
    out
}

/// What is said of a change that went to the engine and had no answer.
fn unanswered<T>() -> Result<T, CoreError> {
    Err(CoreError::Refused {
        reason: anyway_route_app::control::UNANSWERED.into(),
    })
}

/// Which connection to `id` is up; None: none.
fn connection(core: &MobileCore, id: &str) -> Option<u64> {
    core.shown_device(id.into()).map(|s| s.connection)
}

/// The names of the streams engine `face` plays on `output`.
fn played_on(face: &Face, output: u16) -> Vec<String> {
    let patch = lock(&face.core).patch().clone();
    let on = patch.subscriptions.into_iter();
    on.filter(|s| s.map.iter().any(|m| m.output == output))
        .map(|s| s.name)
        .collect()
}

/// A pick whose engine did not answer is said not to be made. It is not made later either, when
/// the way is there again: over what somebody else has set meanwhile.
#[test]
fn a_pick_said_not_to_be_made_is_not_made_later() {
    let dir = Folder::new("late");
    let (face, way, core, id) = Way::mirrored(&dir);
    let cell = first_crossing(&core, &id, 1);
    way.cut_after(Some(0));
    assert_eq!(core.act("direct".into(), cell), Err(CoreError::Unreachable));
    assert!(played_on(&face, 1).is_empty());
    way.cut_after(None);
    std::thread::sleep(Duration::from_secs(2));
    assert_eq!(played_on(&face, 1), [""; 0], "made later, by itself");
    // The way is there: a pick is made.
    until("a pick is made", || {
        core.act("direct".into(), first_crossing(&core, &id, 1))
            .is_ok()
    });
    assert_eq!(played_on(&face, 1), ["Slow"]);
}

/// The way goes in the very moment of the pick: it may still be made. The phone ends that
/// connection, so that it shows and plans from what it has read anew, not from before.
#[test]
fn after_a_pick_without_an_answer_the_engine_is_read_anew() {
    let dir = Folder::new("moment");
    let (face, way, core, id) = Way::mirrored(&dir);
    // What it asks first passes, and the change does not.
    let cell = first_crossing(&core, &id, 1);
    way.cut_at_change();
    assert_eq!(core.act("direct".into(), cell), unanswered());
    let up = |core: &MobileCore| core.devices().iter().any(|r| r.id == id && r.reachable);
    until("the connection is ended", || !up(&core));
    way.end_seen();
    way.cut_after(None);
    until("it is there again", || up(&core));
    until("it shows what the engine plays", || {
        let shown = core.device(id.clone()).unwrap().outputs;
        let shown = shown.first().and_then(|o| o.current.as_ref()).is_some();
        shown != played_on(&face, 1).is_empty()
    });
}

/// The same for a name, a place and a channel's name: not said to be "not reachable" once
/// something was sent, and nothing of it is sent again.
#[test]
fn a_name_without_an_answer_is_said_and_not_sent_again() {
    type Edit = fn(&MobileCore, String) -> Result<(), CoreError>;
    let edits: [(&str, Edit); 3] = [
        ("name", |c, id| c.set_name(id, "Late".into())),
        ("place", |c, id| c.set_location(id, "Late".into())),
        ("channel", |c, id| {
            c.set_port_name(id, true, 1, "Late".into())
        }),
    ];
    for (tag, edit) in edits {
        let dir = Folder::new(&format!("nameless-{tag}"));
        let (_face, way, core, id) = Way::mirrored(&dir);
        way.cut_after(Some(0));
        assert_eq!(
            edit(&core, id.clone()),
            Err(CoreError::Unreachable),
            "{tag}"
        );
        assert!(way.none_ended(), "{tag}: a question ends nothing");
        way.cut_after(Some(1));
        // The question left over from before passes, and the new one does not.
        assert_eq!(
            edit(&core, id.clone()),
            Err(CoreError::Unreachable),
            "{tag}"
        );
        way.cut_after(None);
        until("the way is there", || edit(&core, id.clone()).is_ok());
        // What the phone reads on the engine's notice of it is through.
        std::thread::sleep(Duration::from_millis(500));
        way.cut_at_change();
        assert_eq!(edit(&core, id.clone()), unanswered(), "{tag}");
        way.end_seen();
        way.cut_after(None);
    }
}

/// `picks` presses `gap` ms apart on a way of `rtt` ms there and back: what each was told, after
/// how long.
fn presses(
    core: &Arc<MobileCore>,
    id: &str,
    picks: u64,
    gap: u64,
) -> Vec<(Result<(), CoreError>, Duration)> {
    let cells = [first_crossing(core, id, 1), first_crossing(core, id, 2)];
    let began = Instant::now();
    let presses: Vec<_> = (0..picks)
        .map(|n| {
            let (core, cell) = (core.clone(), cells[n as usize % 2].clone());
            std::thread::spawn(move || {
                let at = began + Duration::from_millis(gap * n);
                std::thread::sleep(at.saturating_duration_since(Instant::now()));
                let said = core.act("direct".into(), cell).map(|_| ());
                (said, at.elapsed())
            })
        })
        .collect();
    presses.into_iter().map(|p| p.join().unwrap()).collect()
}

/// Picks quickly after each other wait for each other, each has its full time from its own turn
/// on, and none ends a connection that works.
#[test]
fn quick_picks_on_a_slow_way_are_all_made_on_one_connection() {
    let dir = Folder::new("quick");
    let (face, way, core, id) = Way::mirrored(&dir);
    let before = connection(&core, &id);
    way.there_and_back(300);
    let said = presses(&core, &id, 6, 400);
    println!("six picks, 400 ms apart, 300 ms there and back: {said:?}");
    assert!(said.iter().all(|(r, _)| r.is_ok()), "{said:?}");
    assert_eq!(connection(&core, &id), before);
    assert!(way.none_ended());
    // Three presses each: on, off, on.
    assert_eq!(played_on(&face, 1).len(), 1);
    assert_eq!(played_on(&face, 2).len(), 1);
}

/// A slow way is not one that is gone.
#[test]
fn a_pick_on_a_very_slow_way_is_made() {
    for rtt in [50, 300, 600, 1_200] {
        let dir = Folder::new(&format!("slow-{rtt}"));
        let (face, way, core, id) = Way::mirrored(&dir);
        let before = connection(&core, &id);
        way.there_and_back(rtt);
        let said = presses(&core, &id, 1, 0);
        println!("there and back {rtt} ms: {said:?}");
        assert_eq!(said[0].0, Ok(()), "{rtt} ms");
        assert_eq!(connection(&core, &id), before, "{rtt} ms");
        assert_eq!(played_on(&face, 1).len(), 1, "{rtt} ms");
    }
}

/// An engine answers a change once it is on its disk, which takes its time (an SD card's, or a
/// busy machine's). The way there and back comes on top of what the engine has for that: a slow
/// way does not make a slow disk look like an engine that is gone.
#[test]
fn a_pick_on_a_slow_way_waits_for_the_engines_disk_too() {
    let dir = Folder::new("disk");
    let (face, way, core, id) = Way::mirrored(&dir);
    let before = connection(&core, &id);
    way.there_and_back(2_000);
    // The way is known by the last few answers.
    assert_eq!(want(&core, &id, 2, true), Ok(()));
    way.disk.store(1_500, Ordering::Relaxed);
    assert_eq!(want(&core, &id, 1, true), Ok(()));
    assert_eq!(played_on(&face, 1), ["Slow"]);
    assert_eq!(connection(&core, &id), before);
    assert!(way.none_ended());
}

/// The wait for the picks before has an end of its own: past it nothing was sent, which is said,
/// and the connection is left as it is.
#[test]
fn a_pick_that_waits_too_long_for_the_ones_before_is_not_made() {
    let dir = Folder::new("queue");
    let (_face, way, core, id) = Way::mirrored(&dir);
    let before = connection(&core, &id);
    // Three times there and back a pick: the second waits 6.3 s of its 10, the third 12.6.
    way.there_and_back(2_100);
    let said = presses(&core, &id, 3, 0);
    let waited = said.iter().filter(|(r, _)| {
        matches!(r, Err(CoreError::Refused { reason })
            if reason.starts_with("Not made: the engine is busy"))
    });
    assert_eq!(waited.count(), 1, "{said:?}");
    assert_eq!(
        said.iter().filter(|(r, _)| r.is_ok()).count(),
        2,
        "{said:?}"
    );
    assert_eq!(connection(&core, &id), before);
    assert!(way.none_ended());
}

/// The end of the phone's own send is the one thing that may come late: the engine would send
/// to the phone for ever else. It ends no connection.
#[test]
fn a_send_to_the_phone_is_ended_even_when_the_way_was_cut() {
    let dir = Folder::new("sendend");
    let (face, stream) = stage_engine(&dir, vec![2, 1]);
    let stop = Arc::new(AtomicBool::new(false));
    let opened = run_sends(face.core.clone(), stop.clone());
    let way = Way::to(face.port);
    let core = phone(&dir);
    add_live(&core, "127.0.0.1", way.port);
    let id = format!("127.0.0.1:{}", way.port);
    until("the stream and its send are mirrored", || {
        core.streams().iter().any(|s| s.id == stream)
            && core
                .device(id.clone())
                .is_some_and(|d| d.sends.iter().any(|s| s.send_name == "Stage"))
    });
    core.set_listen(both_ears(&stream, 1)).expect("listening");
    way.cut_after(Some(0));
    core.stop();
    std::thread::sleep(Duration::from_millis(3_500));
    assert!(opened.lock().unwrap().closes.is_empty(), "the way is cut");
    way.cut_after(None);
    until("the send to the phone is ended", || {
        !opened.lock().unwrap().closes.is_empty()
    });
    assert!(way.none_ended());
    stop.store(true, Ordering::Relaxed);
}

/// The phone reads what changes by itself, too. Such a read under way as the way goes does not
/// end the connection, and with it what plays on the phone and a yes given for it: it is asked
/// again, for as long as the keep-alives take to say that the way is gone.
#[test]
fn a_read_of_its_own_without_an_answer_ends_no_connection() {
    let dir = Folder::new("ownread");
    let (face, way, core, id) = Way::mirrored(&dir);
    want(&core, &id, 1, true).unwrap();
    std::thread::sleep(Duration::from_millis(500));
    let before = connection(&core, &id);
    way.cut_after(Some(0));
    // Its notice reaches the phone; what the phone then asks does not reach the engine.
    {
        let mut c = lock(&face.core);
        let id = c.patch().subscriptions[0].id;
        c.remove(5_000, 6_000, id).unwrap();
    }
    std::thread::sleep(Duration::from_secs(12));
    assert!(way.none_ended());
    assert!(shown_on(&core, &id, 1).is_some(), "the way is cut");
    way.cut_after(None);
    until("the change is read", || shown_on(&core, &id, 1).is_none());
    assert_eq!(connection(&core, &id), before);
    assert!(way.none_ended());
}

/// How the phone shows engine `id`: its health, and the line of it.
fn shows(core: &MobileCore, id: &str) -> (anyway_route_app::Health, Option<String>) {
    let row = core.devices().into_iter().find(|r| r.id == id).unwrap();
    assert!(row.reachable);
    (row.health, core.device_note(id.into()))
}

fn as_old(core: &MobileCore, id: &str) -> bool {
    // Asked for in two calls: it may turn between them, once.
    for _ in 0..2 {
        let (health, note) = shows(core, id);
        let said = note.is_some_and(|n| n.starts_with("Not answering. Shown as of "));
        if said == (health == anyway_route_app::Health::Unknown) {
            return said;
        }
    }
    panic!("the health and the line of one engine differ");
}

/// An engine that goes on sending keep-alives and answers no question: what is shown of it is
/// said to be old from the third second on, and the connection stays, however long it takes.
#[test]
fn an_engine_that_answers_keep_alives_only_is_said_not_to_answer() {
    let dir = Folder::new("hangs");
    let (face, way, core, id) = Way::mirrored(&dir);
    want(&core, &id, 1, true).unwrap();
    std::thread::sleep(Duration::from_millis(500));
    let before = connection(&core, &id);
    assert!(!as_old(&core, &id));
    way.hangs(true);
    {
        let mut c = lock(&face.core);
        let id = c.patch().subscriptions[0].id;
        c.remove(5_000, 6_000, id).unwrap();
    }
    let began = Instant::now();
    until("it is said not to answer", || as_old(&core, &id));
    let after = began.elapsed();
    assert!((2_900..6_000).contains(&after.as_millis()), "{after:?}");
    assert_eq!(core.link_word(), "No answer");
    // The route is shown as it was, and not as playing.
    let matrix = core.route_view().matrix();
    assert!(matrix.contains("\"words\":\"Not answering\""), "{matrix}");
    let page = core.route_view().device_page(id.clone()).unwrap();
    assert!(page.contains("Not answering. Shown as of "), "{page}");
    while began.elapsed() < Duration::from_secs(35) {
        assert!(as_old(&core, &id), "after {:?}", began.elapsed());
        std::thread::sleep(Duration::from_millis(100));
    }
    assert_eq!(connection(&core, &id), before);
    assert!(way.none_ended());
    way.hangs(false);
    until("it answers", || !as_old(&core, &id));
    until("what changed is read", || shown_on(&core, &id, 1).is_none());
    assert_eq!(core.link_word(), "Live");
    assert_eq!(connection(&core, &id), before);
}

/// The same where nothing changes, so that nothing is asked: the phone asks by itself, one
/// small question every ten seconds, in place of its keep-alive: it sends no more than before.
#[test]
fn an_engine_is_asked_now_and_then_whether_it_answers() {
    let dir = Folder::new("idle");
    let (_face, way, core, id) = Way::mirrored(&dir);
    std::thread::sleep(Duration::from_secs(1));
    let first = way.commands();
    let alive = way.came.lock().unwrap().1.len();
    std::thread::sleep(Duration::from_secs(25));
    let asked = way.commands() - first;
    assert!((2..=3).contains(&asked), "{asked} questions");
    // One at most: a machine that is held up may let it be due first.
    let alive = way.came.lock().unwrap().1.len() - alive;
    println!("{asked} questions, {alive} keep-alives in 25 s");
    assert!(alive <= 1, "{alive} keep-alives besides");
    way.hangs(true);
    let began = Instant::now();
    while !as_old(&core, &id) {
        assert!(began.elapsed() < Duration::from_secs(16));
        std::thread::sleep(Duration::from_millis(20));
    }
    way.hangs(false);
    until("it answers", || !as_old(&core, &id));
    assert!(way.none_ended());
}

/// The phone presses in the moment in which somebody else changes the engine: what the engine
/// says of that comes between its answer to the phone's read and that to its change. An engine
/// that takes whole maps only: the other's change to the same stream may be undone, so it is
/// said. One that takes single entries: both are made, and nobody is told to look, unless it is
/// the very output that was pressed.
#[test]
fn a_change_of_somebody_else_at_the_same_moment_is_said() {
    for (older, same) in [(true, false), (false, false), (false, true)] {
        let dir = Folder::new(&format!("somebody-{older}-{same}"));
        let face = Face::serve(&dir, "l.toml", "Slow", Mode::Normal);
        let (way, core, id) = Way::another(&dir, &face, older);
        want(&core, &id, 1, true).unwrap();
        want(&core, &id, 2, true).unwrap();
        std::thread::sleep(Duration::from_millis(500));
        way.there_and_back(2_000);
        let press = {
            let (core, id) = (core.clone(), id.clone());
            std::thread::spawn(move || want(&core, &id, 2, false))
        };
        // Read at 1 s, changed at 3 s.
        std::thread::sleep(Duration::from_secs(2));
        {
            let mut c = lock(&face.core);
            let id = c.patch().subscriptions[0].id;
            let left = match same {
                true => [(1, 1), (2, 2)].to_vec(),
                false => vec![(2, 1)],
            };
            let left = left.into_iter();
            let left = left.map(|(output, channel)| MapEntry { output, channel });
            c.set_map(5_000, 6_000, id, left.collect()).unwrap();
        }
        let said = press.join().unwrap();
        if older || same {
            let reason = "Somebody changed this at the same moment. Look.".into();
            assert_eq!(said, Err(CoreError::Refused { reason }), "{older} {same}");
        } else {
            assert_eq!(said, Ok(()));
            assert!(played_on(&face, 1).is_empty() && played_on(&face, 2).is_empty());
        }
        // The next one, with nobody else there, is as any.
        assert_eq!(want(&core, &id, 1, false), Ok(()));
        assert!(played_on(&face, 1).is_empty());
    }
}

/// Two phones press in one instant, each on another output of one stream, ten times each way:
/// both on, both off, and one on as the other takes the subscription's last route away. Each gets
/// what it pressed, and both are told so.
#[test]
fn two_phones_that_press_at_once_both_get_what_they_pressed() {
    let (dir, other) = (Folder::new("two-a"), Folder::new("two-b"));
    let face = Face::serve(&dir, "l.toml", "Slow", Mode::Normal);
    let phones = [&dir, &other].map(|d| Way::another(d, &face, false));
    let far = |ms| phones.iter().for_each(|p| p.0.there_and_back(ms));
    // What each wants of its output, given what is there before.
    let kinds = [
        ([false, false], [true, true]),
        ([true, true], [false, false]),
        ([true, false], [false, true]),
    ];
    let mut kept = [0; 3];
    for _ in 0..10 {
        for (kind, (before, after)) in kinds.iter().enumerate() {
            far(0);
            for output in [1u16, 2] {
                let on = before[usize::from(output) - 1];
                want(&phones[0].1, &phones[0].2, output, on).unwrap();
            }
            // Both have seen it, so that both begin at the same.
            until("both show it", || {
                phones.iter().all(|(_, core, id)| {
                    (0..2).all(|i| shown_on(core, id, i + 1).is_some() == before[i])
                })
            });
            far(200);
            let at_once = std::sync::Barrier::new(2);
            let said = std::thread::scope(|s| {
                let press = |i: usize| {
                    let ((_, core, id), at_once) = (&phones[i], &at_once);
                    s.spawn(move || {
                        at_once.wait();
                        want(core, id, i as u16 + 1, after[i])
                    })
                };
                [press(0), press(1)].map(|p| p.join().unwrap())
            });
            let holds = [1, 2].map(|output| !played_on(&face, output).is_empty());
            kept[kind] += usize::from(said == [Ok(()), Ok(())] && holds == *after);
        }
    }
    assert_eq!(kept, [10; 3], "both on, both off, one on as the last goes");
}

/// Somebody else changes something the pick has nothing to do with at that moment: another send,
/// and another stream on another output. The pick is made, and nobody is told to look. One who
/// puts another stream on the very output is told of.
#[test]
fn a_change_of_something_else_at_the_same_moment_is_not_said() {
    for same in [false, true] {
        let dir = Folder::new(&format!("elsewhere-{same}"));
        let (face, way, core, id) = Way::mirrored(&dir);
        way.there_and_back(2_000);
        let press = {
            let (core, id) = (core.clone(), id.clone());
            std::thread::spawn(move || want(&core, &id, 2, true))
        };
        // Read at 1 s, changed at 3 s.
        std::thread::sleep(Duration::from_secs(2));
        {
            let mut c = lock(&face.core);
            c.add_send(
                5_000,
                6_000,
                NewSend {
                    name: "Stage".into(),
                    sources: vec![2, 1],
                    enabled: true,
                },
            )
            .unwrap();
            let output = if same { 2 } else { 1 };
            c.add(5_000, 6_000, other_stream(40, output)).unwrap();
        }
        let said = press.join().unwrap();
        if same {
            let reason = "Somebody changed this at the same moment. Look.".into();
            assert_eq!(said, Err(CoreError::Refused { reason }));
        } else {
            assert_eq!(said, Ok(()));
            assert_eq!(played_on(&face, 1), ["Other"]);
            assert_eq!(played_on(&face, 2), ["Slow"]);
        }
    }
}

/// An engine that stands still for 4 s in every 10, with something changed on it every second:
/// the phone says so once, and then that it answers only now and then, and the row says that it
/// answers.
#[test]
fn an_engine_that_hangs_again_and_again_is_said_to_answer_now_and_then() {
    let dir = Folder::new("nowandthen");
    let (face, way, core, id) = Way::mirrored(&dir);
    want(&core, &id, 1, true).unwrap();
    std::thread::sleep(Duration::from_millis(500));
    let row = || core.devices().into_iter().find(|r| r.id == id).unwrap();
    assert!(row().answers && row().old.is_none());
    let began = Instant::now();
    let (mut turns, mut n) = (Vec::new(), 0);
    while began.elapsed() < Duration::from_secs(28) {
        let ms = began.elapsed().as_millis() as u64;
        way.hangs(ms % 10_000 < 4_000);
        if ms / 1_000 >= n {
            n += 1;
            let mut c = lock(&face.core);
            let id = c.patch().subscriptions[0].id;
            let output = 1 + (n % 2) as u16;
            c.set_map(5_000, 6_000, id, vec![MapEntry { output, channel: 1 }])
                .unwrap();
        }
        let now = row();
        let said = now.old.map(|l| l.split('.').next().unwrap().to_string());
        let said = (now.answers, said);
        if turns.last() != Some(&said) {
            turns.push(said);
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    let old = |line: &str| Some(line.to_string());
    assert_eq!(
        turns,
        [
            (true, None),
            (false, old("Not answering")),
            (true, None),
            (true, old("Answers only now and then")),
        ]
    );
    // It answers: the header does not say otherwise.
    assert_eq!(core.link_word(), "Live");
}

/// Many picks one after another, with nobody else there: the engine's own word of each is never
/// taken for somebody else's change.
#[test]
fn the_phones_own_changes_are_not_taken_for_somebody_elses() {
    let dir = Folder::new("nobody");
    let (_face, _way, core, id) = Way::mirrored(&dir);
    for round in 0..600 {
        let (output, on) = (1 + round % 2, round / 2 % 2 == 0);
        assert_eq!(want(&core, &id, output, on), Ok(()), "{round}");
    }
}

/// The way goes in the moment the phone asks to listen: what is said tells the person to try
/// again (what the engine may have opened goes with the connection), and nothing is sent again.
#[test]
fn a_listen_without_an_answer_is_said_and_ends_its_connection() {
    let dir = Folder::new("listenlate");
    let (face, stream) = stage_engine(&dir, vec![2, 1]);
    let stop = Arc::new(AtomicBool::new(false));
    let opened = run_sends(face.core.clone(), stop.clone());
    let way = Way::to(face.port);
    let core = phone(&dir);
    add_live(&core, "127.0.0.1", way.port);
    let id = format!("127.0.0.1:{}", way.port);
    until("the stream and its send are mirrored", || {
        core.streams().iter().any(|s| s.id == stream)
            && core
                .device(id.clone())
                .is_some_and(|d| d.sends.iter().any(|s| s.send_name == "Stage"))
    });
    way.cut_at_change();
    let said = core.set_listen(both_ears(&stream, 1));
    assert!(
        matches!(&said, Err(CoreError::Refused { reason })
            if reason.ends_with("no answer from the engine: try again")),
        "{said:?}"
    );
    way.end_seen();
    way.cut_after(None);
    // What had reached the engine's side already is carried out, and ends with the connection.
    std::thread::sleep(Duration::from_secs(2));
    let to_phone = |o: &Opened| -> Vec<u32> {
        let mine = o
            .opens
            .iter()
            .filter(|(_, g, _, _)| *g == Ipv4Addr::LOCALHOST);
        mine.map(|(id, ..)| *id).collect()
    };
    let o = opened.lock().unwrap();
    assert!(to_phone(&o).iter().all(|id| o.closes.contains(id)));
    drop(o);
    stop.store(true, Ordering::Relaxed);
}

/// Presses the stream of engine `id` for `output`, to be `on`.
fn want(core: &MobileCore, id: &str, output: u16, on: bool) -> Result<(), CoreError> {
    let cell = first_crossing(core, id, output);
    core.act_to("direct".into(), cell, on).map(|_| ())
}

/// Output `output`'s stream as the phone shows it.
fn shown_on(core: &MobileCore, id: &str, output: usize) -> Option<String> {
    let d = core.device(id.into()).unwrap();
    d.outputs[output - 1].current.clone().map(|c| c.label)
}

/// Presses with `press` while the way is cut and `there` is done at the engine, unheard of by
/// the phone; the way is back `away` ms after.
fn meanwhile(
    way: &Way,
    core: &Arc<MobileCore>,
    away: u64,
    there: impl FnOnce(),
    press: impl FnOnce(&MobileCore) -> Result<(), CoreError> + Send + 'static,
) -> Result<(), CoreError> {
    way.cut_after(Some(0));
    there();
    let press = {
        let core = core.clone();
        std::thread::spawn(move || press(&core))
    };
    std::thread::sleep(Duration::from_millis(away));
    way.cut_after(None);
    press.join().unwrap()
}

/// The stream is on outputs 1 and 2. While the way is away somebody takes it off 1, and the
/// phone takes it off 2: both are off then, and the phone shows it. So for a toggle, too.
#[test]
fn a_pick_does_not_undo_what_somebody_else_has_set() {
    for (away, toggle) in [(300, false), (1_000, false), (2_000, false), (300, true)] {
        let dir = Folder::new(&format!("others-{away}-{toggle}"));
        let (face, way, core, id) = Way::mirrored(&dir);
        want(&core, &id, 1, true).unwrap();
        want(&core, &id, 2, true).unwrap();
        std::thread::sleep(Duration::from_millis(500));
        let (engine, cell) = (face.core.clone(), first_crossing(&core, &id, 2));
        let off_one = || {
            let mut c = lock(&engine);
            let id = c.patch().subscriptions[0].id;
            let left = vec![MapEntry {
                output: 2,
                channel: 1,
            }];
            c.set_map(5_000, 6_000, id, left).unwrap();
        };
        let said = meanwhile(&way, &core, away, off_one, move |core| {
            let on = (!toggle).then_some(false);
            match on {
                Some(on) => core.act_to("direct".into(), cell, on),
                None => core.act("direct".into(), cell),
            }
            .map(|_| ())
        });
        assert_eq!(said, Ok(()));
        assert_eq!(played_on(&face, 1), [""; 0], "put back on 1 ({away} ms)");
        assert_eq!(played_on(&face, 2), [""; 0]);
        assert_eq!(
            (shown_on(&core, &id, 1), shown_on(&core, &id, 2)),
            (None, None)
        );
    }
}

/// A subscription to another stream, on `output`.
fn other_stream(id: u32, output: u16) -> Subscription {
    Subscription {
        id,
        label: "Other".into(),
        name: "Other".into(),
        identity: None,
        follow: None,
        enabled: true,
        last_ptp: false,
        redundant_set: 0,
        delay_us: None,
        map: vec![MapEntry { output, channel: 1 }],
        paths: vec![PathEntry {
            endpoint: id,
            sdp: None,
        }],
    }
}

/// Somebody has put another stream on the output, or taken this one off it, by the time of the
/// press: the output is as the person pressed, and nothing else is touched.
#[test]
fn a_pick_on_an_output_changed_meanwhile_does_what_was_pressed_there_only() {
    // (on before, pressed, plays another now) -> what outputs 1 and 2 play after.
    for (before, on, another, after) in [
        // Another stream is there now: pressed on, this one is; pressed off, the other stays.
        (false, true, true, (vec!["Slow"], vec!["Other"])),
        (true, false, true, (vec!["Other"], vec!["Other"])),
        // This one was taken off already, or put on.
        (true, false, false, (vec![], vec![])),
        (true, true, false, (vec!["Slow"], vec![])),
    ] {
        let tag = format!("{before}-{on}-{another}");
        let dir = Folder::new(&format!("source-{tag}"));
        let (face, way, core, id) = Way::mirrored(&dir);
        want(&core, &id, 1, before).unwrap();
        std::thread::sleep(Duration::from_millis(500));
        let (engine, at) = (face.core.clone(), id.clone());
        let there = || {
            let mut c = lock(&engine);
            if let Some(s) = c.patch().subscriptions.first().map(|s| s.id) {
                c.remove(5_000, 6_000, s).unwrap();
            }
            if another {
                let mut s = other_stream(40, 1);
                s.map.push(MapEntry {
                    output: 2,
                    channel: 2,
                });
                c.add(5_000, 6_000, s).unwrap();
            }
        };
        let said = meanwhile(&way, &core, 300, there, move |core| want(core, &at, 1, on));
        assert_eq!(said, Ok(()), "{tag}");
        let plays = (played_on(&face, 1), played_on(&face, 2));
        assert_eq!((plays.0, plays.1), (own(&after.0), own(&after.1)), "{tag}");
        for output in [1u16, 2] {
            let shown = shown_on(&core, &id, output.into()).is_some();
            assert_eq!(shown, !played_on(&face, output).is_empty(), "{tag}: shown");
        }
    }
    fn own(names: &[&str]) -> Vec<String> {
        names.iter().map(|n| n.to_string()).collect()
    }
}

/// Listening asks for the inputs the stream carries now, not for those it carried when the
/// phone last heard.
#[test]
fn listening_asks_for_what_the_stream_carries_now() {
    let dir = Folder::new("inputsnow");
    let (face, stream) = stage_engine(&dir, vec![2, 1]);
    let stop = Arc::new(AtomicBool::new(false));
    let opened = run_sends(face.core.clone(), stop.clone());
    let way = Way::to(face.port);
    let core = phone(&dir);
    add_live(&core, "127.0.0.1", way.port);
    let id = format!("127.0.0.1:{}", way.port);
    until("the stream and its send are mirrored", || {
        core.streams().iter().any(|s| s.id == stream)
            && core
                .device(id.clone())
                .is_some_and(|d| d.sends.iter().any(|s| s.send_name == "Stage"))
    });
    std::thread::sleep(Duration::from_millis(500));
    let engine = face.core.clone();
    let swapped = || {
        let mut c = lock(&engine);
        let send = c
            .patch()
            .sends
            .iter()
            .find(|s| s.name == "Stage")
            .unwrap()
            .id;
        c.set_send_sources(5_000, 6_000, send, vec![1, 2]).unwrap();
    };
    let said = meanwhile(&way, &core, 300, swapped, move |core| {
        core.set_listen(both_ears(&stream, 1))
    });
    assert_eq!(said, Ok(()));
    let opened = opened.lock().unwrap();
    let mine = opened
        .opens
        .iter()
        .find(|(_, g, _, _)| *g == Ipv4Addr::LOCALHOST);
    assert_eq!(mine.unwrap().3, [1, 2]);
    stop.store(true, Ordering::Relaxed);
}

/// Where the engine does not answer the pick whose turn it is, the picks waiting behind it are
/// not made either, long after their press: nothing is sent, and that is said at once. One
/// pressed after that is made.
#[test]
fn picks_waiting_behind_one_without_an_answer_fail_with_it() {
    let dir = Folder::new("behind");
    let (face, way, core, id) = Way::mirrored(&dir);
    way.cut_after(Some(0));
    let all = {
        let (core, id) = (core.clone(), id.clone());
        std::thread::spawn(move || presses(&core, &id, 4, 200))
    };
    std::thread::sleep(Duration::from_secs(5));
    way.cut_after(None);
    for (said, after) in all.join().unwrap() {
        assert_eq!(said, Err(CoreError::Unreachable));
        assert!(after < Duration::from_millis(4_900), "{after:?}");
    }
    std::thread::sleep(Duration::from_secs(1));
    assert!(played_on(&face, 1).is_empty() && played_on(&face, 2).is_empty());
    assert_eq!(want(&core, &id, 1, true), Ok(()));
    assert!(way.none_ended());
}

/// A large answer that takes longer than an engine has for an answer is waited for as long as it
/// is coming in: the engine is there.
#[test]
fn a_pick_on_a_large_engine_on_a_narrow_way_is_made() {
    let dir = Folder::new("narrow");
    let (face, way, core, id) = Way::mirrored(&dir);
    let before = connection(&core, &id);
    way.more.store(1_024, Ordering::Relaxed);
    way.narrow.store(16_384, Ordering::Relaxed);
    let began = Instant::now();
    assert_eq!(want(&core, &id, 1, true), Ok(()));
    println!("on a narrow way: {:?}", began.elapsed());
    assert!(began.elapsed() > Duration::from_secs(6), "not narrow");
    assert_eq!(played_on(&face, 1), ["Slow"]);
    assert_eq!(connection(&core, &id), before);
    assert!(way.none_ended());
}

/// `scripts/test-late-change.sh` runs it too: a pick on an engine with 1,024 more streams than
/// the one it is for, 300 ms away, over real TCP.
#[test]
#[ignore = "slows the loopback of its network namespace: scripts/test-late-change.sh"]
fn a_pick_on_a_large_engine_far_away_over_real_tcp() {
    for more in [0, 32, 1_024] {
        let dir = Folder::new(&format!("large-{more}"));
        let face = Face::serve(&dir, "l.toml", "Slow", Mode::Normal);
        let way = Way::to(face.port);
        way.more.store(more, Ordering::Relaxed);
        // Between the phone and the way only, in packets of the size a network carries.
        let mut mtu = std::process::Command::new("ip");
        let mtu = mtu.args(["link", "set", "lo", "mtu", "1500"]).status();
        assert!(mtu.unwrap().success());
        tc("qdisc add dev lo root handle 1: prio");
        tc("qdisc add dev lo parent 1:3 handle 30: netem delay 150ms limit 100000");
        for end in ["dport", "sport"] {
            let port = way.port;
            tc(&format!(
                "filter add dev lo parent 1: protocol ip u32 match ip {end} {port} 0xffff flowid 1:3"
            ));
        }
        let core = phone(&dir);
        add_live(&core, "127.0.0.1", way.port);
        let id = format!("127.0.0.1:{}", way.port);
        let began = Instant::now();
        while began.elapsed() < Duration::from_secs(40)
            && !core
                .device(id.clone())
                .is_some_and(|d| !d.outputs.is_empty() && !d.outputs[0].groups.is_empty())
        {
            std::thread::sleep(Duration::from_millis(20));
        }
        println!("{more} more streams: read after {:?}", began.elapsed());
        std::thread::sleep(Duration::from_secs(3));
        let before = connection(&core, &id);
        for (presses_, gap) in [(1, 0), (4, 400)] {
            let said = presses(&core, &id, presses_, gap);
            println!("{more} more streams, {presses_} picks {gap} ms apart: {said:?}");
            assert!(said.iter().all(|(r, _)| r.is_ok()));
            std::thread::sleep(Duration::from_secs(3));
        }
        assert_eq!(connection(&core, &id), before);
        assert!(way.none_ended());
        tc("qdisc del dev lo root");
    }
}

/// Changes the network of the namespace the test runs in.
fn tc(args: &str) {
    let mut tc = std::process::Command::new("tc");
    let done = tc.args(args.split(' ')).status().unwrap();
    assert!(done.success(), "{args}");
}

/// For `scripts/test-late-change.sh` (Linux, a network namespace of its own): real TCP, the way
/// cut with netem at another moment of the pick each run, for longer than the phone waits. No
/// change said not to be answered, or not to be sent, is made once the way is back.
#[test]
#[ignore = "cuts the loopback of its network namespace: scripts/test-late-change.sh"]
fn no_change_is_made_late_over_real_tcp() {
    /// The phone's connections to `port` that are over for it and go on in the system.
    fn left(port: u16) -> u64 {
        let mut ss = std::process::Command::new("ss");
        let ss = ss.args(["-tnH", "state", "fin-wait-1", "state", "last-ack"]);
        let out = ss.args(["dport", "=", &format!(":{port}")]).output();
        String::from_utf8_lossy(&out.unwrap().stdout)
            .lines()
            .count() as u64
    }
    let runs: u64 = std::env::var("RUNS").map_or(5, |r| r.parse().unwrap());
    let (mut late, mut in_time, mut without, mut unsent) = (0, 0, 0, 0);
    let (mut wrongly, mut unshown) = (0, 0);
    for run in 0..runs {
        // From before the question arrives to after the change has (200 ms there and back): a
        // cut from 100 to 200 ms lets the question through and not the change.
        let cut = 80 + 240 * run / runs;
        let dir = Folder::new(&format!("tcp-{run}"));
        let face = Face::serve(&dir, "l.toml", "Slow", Mode::Normal);
        let core = phone(&dir);
        add_live(&core, "127.0.0.1", face.port);
        let id = face.id();
        until("the engine is read", || {
            core.device(id.clone())
                .is_some_and(|d| !d.outputs.is_empty() && !d.outputs[0].groups.is_empty())
        });
        tc("qdisc add dev lo root netem delay 100ms limit 100000");
        std::thread::sleep(Duration::from_millis(800));
        let cell = first_crossing(&core, &id, 1);
        let before = connection(&core, &id);
        let press = {
            let core = core.clone();
            std::thread::spawn(move || core.act("direct".into(), cell).map(|_| ()))
        };
        std::thread::sleep(Duration::from_millis(cut));
        tc("qdisc change dev lo root netem delay 100ms loss 100% limit 100000");
        let said = press.join().unwrap();
        std::thread::sleep(Duration::from_millis(300));
        if said == unanswered() {
            without += 1;
            unsent += left(face.port);
        }
        // The way is back sooner or later after the phone has given up.
        std::thread::sleep(Duration::from_millis(
            [700, 2_000, 4_000, 8_000][run as usize % 4],
        ));
        let there = !played_on(&face, 1).is_empty();
        tc("qdisc change dev lo root netem delay 1ms loss 0% limit 100000");
        // Longer than the system waits between two tries by now.
        std::thread::sleep(Duration::from_secs(20));
        let after = !played_on(&face, 1).is_empty();
        let now = connection(&core, &id);
        println!("cut at {cut} ms: {said:?}; made before the way was back: {there}, after: {after}; connection {before:?} -> {now:?}");
        late += u64::from(!there && after);
        in_time += u64::from(there);
        wrongly += u64::from(after && said == Err(CoreError::Unreachable));
        if there && now.is_some() {
            let shown = core.device(id.clone()).unwrap().outputs[0]
                .current
                .is_some();
            unshown += u64::from(!shown);
        }
        tc("qdisc del dev lo root");
    }
    println!("{runs} runs: {late} made late, {in_time} made in time; {without} said to have no answer, {unsent} of them still being sent by the system; {wrongly} made and said not to be sent, {unshown} made and not shown");
    assert_eq!((late, unsent, wrongly, unshown), (0, 0, 0, 0));
    assert!(
        without > 0,
        "the way was never cut between the question and the answer"
    );
}

/// A device that answers every command "not implemented", subscriptions included, and answers
/// keep-alives: AES70 as a minimal device may speak it. It counts the connections it takes.
struct Refuser {
    port: u16,
    connections: Arc<AtomicUsize>,
}

impl Refuser {
    fn start() -> Refuser {
        use anyway_control_client::model::OcaStatus;
        use anyway_control_client::ocp1::{decode_pdu, encode_pdu, Framer, Pdu, Response};
        use std::io::{Read, Write};
        let listener = std::net::TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
        let port = listener.local_addr().unwrap().port();
        let connections = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let counted = connections.clone();
        std::thread::spawn(move || {
            for stream in listener.incoming() {
                let Ok(mut stream) = stream else { return };
                counted.fetch_add(1, Ordering::Relaxed);
                std::thread::spawn(move || {
                    let mut framer = Framer::new(65_536);
                    let mut buf = [0u8; 4096];
                    loop {
                        let n = match stream.read(&mut buf) {
                            Ok(0) | Err(_) => return,
                            Ok(n) => n,
                        };
                        framer.push(&buf[..n]);
                        while let Ok(Some(pdu)) = framer.next_pdu() {
                            let Ok(decoded) = decode_pdu(&pdu) else {
                                return;
                            };
                            let answer = match decoded.pdu {
                                Pdu::Commands { messages, .. } => Pdu::Responses(
                                    messages
                                        .iter()
                                        .map(|c| Response {
                                            handle: c.handle,
                                            status: OcaStatus::NotImplemented as u8,
                                            param_count: 0,
                                            params: &[],
                                        })
                                        .collect(),
                                ),
                                Pdu::KeepAlive(k) => Pdu::KeepAlive(k),
                                _ => continue,
                            };
                            let mut out = Vec::new();
                            if encode_pdu(&answer, &mut out).is_err()
                                || stream.write_all(&out).is_err()
                            {
                                return;
                            }
                        }
                    }
                });
            }
        });
        Refuser { port, connections }
    }
}

/// What [`Gate`] does with the engine's answers to the phone.
#[derive(Default)]
struct GateState {
    /// Set by the test: once the next notice has gone to the phone, two of its commands are
    /// marked.
    armed: bool,
    marking: bool,
    /// The handles of the commands marked: [`READ`], [`CHANGE`].
    marked: [Option<u32>; 2],
    /// The answers to them, put aside each until it is let go.
    aside: [Vec<Vec<u8>>; 2],
    let_go: [bool; 2],
    /// Notices to the phone are put aside (from the first command marked until the change is let
    /// go): no read is asked for after the one marked but the write's own.
    hold_notices: bool,
    notices: Vec<Vec<u8>>,
}

impl GateState {
    /// Marks what `pdu`, the phone's, holds of the two commands.
    fn mark(&mut self, pdu: &[u8]) {
        use anyway_control_client::ocp1::{decode_pdu, Pdu};
        use anyway_control_face::numbers::objects;
        let Ok(Pdu::Commands { messages, .. }) = decode_pdu(pdu).map(|d| d.pdu) else {
            return;
        };
        for m in messages.iter().filter(|m| m.target == objects::STREAMS) {
            let which = match (m.method, m.param_count) {
                (GET_ENDPOINTS, _) => READ,
                (_, 1..) => CHANGE,
                _ => continue,
            };
            if self.marking && self.marked[which].is_none() {
                self.marked[which] = Some(m.handle);
                self.hold_notices = true;
            }
        }
    }
}

/// An OCP.1 connection between the phone and an engine's face, passed through as it is, but
/// for what the test asks of it: once armed, and a notice has gone to the phone, the answer to
/// the phone's next question for the endpoints is held back until [`Gate::let_go`] of [`READ`],
/// and that to its next change until that of [`CHANGE`].
struct Gate {
    port: u16,
    state: Arc<(Mutex<GateState>, std::sync::Condvar)>,
    to_phone: Arc<Mutex<Option<std::net::TcpStream>>>,
}

const READ: usize = 0;
const CHANGE: usize = 1;

impl Gate {
    fn start(engine_port: u16) -> Gate {
        use anyway_control_client::ocp1::{decode_pdu, encode_pdu, Framer, Pdu};
        use std::io::{Read, Write};
        let listener = std::net::TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
        let port = listener.local_addr().unwrap().port();
        let state = Arc::new((Mutex::new(GateState::default()), std::sync::Condvar::new()));
        let to_phone: Arc<Mutex<Option<std::net::TcpStream>>> = Arc::new(Mutex::new(None));
        let (st, tp) = (state.clone(), to_phone.clone());
        std::thread::spawn(move || {
            // One connection at a time: the phone's.
            for phone in listener.incoming() {
                let Ok(mut phone) = phone else { return };
                let Ok(mut engine) =
                    std::net::TcpStream::connect((Ipv4Addr::LOCALHOST, engine_port))
                else {
                    return;
                };
                *tp.lock().unwrap() = phone.try_clone().ok();
                // The phone's commands: marked once armed, and passed on.
                let st2 = st.clone();
                let mut to_engine = engine.try_clone().unwrap();
                std::thread::spawn(move || {
                    let mut framer = Framer::new(1 << 20);
                    let mut buf = [0u8; 8192];
                    while let Ok(n @ 1..) = phone.read(&mut buf) {
                        framer.push(&buf[..n]);
                        while let Ok(Some(pdu)) = framer.next_pdu() {
                            st2.0.lock().unwrap().mark(&pdu);
                            if to_engine.write_all(&pdu).is_err() {
                                return;
                            }
                        }
                    }
                });
                // The engine's answers and notices: passed on, but for what is held.
                let mut framer = Framer::new(1 << 20);
                let mut buf = [0u8; 8192];
                while let Ok(n @ 1..) = engine.read(&mut buf) {
                    framer.push(&buf[..n]);
                    while let Ok(Some(pdu)) = framer.next_pdu() {
                        let mut g = st.0.lock().unwrap();
                        let mut out = Vec::new();
                        match decode_pdu(&pdu).map(|d| d.pdu) {
                            Ok(Pdu::Notifications1(_) | Pdu::Notifications2(_)) => {
                                if g.armed {
                                    (g.armed, g.marking) = (false, true);
                                }
                                if g.hold_notices {
                                    g.notices.push(pdu);
                                    continue;
                                }
                                out = pdu;
                            }
                            Ok(Pdu::Responses(all)) => {
                                let mut pass = Vec::new();
                                for r in all {
                                    let mark = g.marked.iter().position(|m| *m == Some(r.handle));
                                    match mark {
                                        Some(n) if !g.let_go[n] => {
                                            let mut held = Vec::new();
                                            encode_pdu(&Pdu::Responses(vec![r]), &mut held)
                                                .unwrap();
                                            g.aside[n].push(held);
                                        }
                                        _ => pass.push(r),
                                    }
                                }
                                if !pass.is_empty() {
                                    encode_pdu(&Pdu::Responses(pass), &mut out).unwrap();
                                }
                            }
                            _ => out = pdu,
                        }
                        drop(g);
                        st.1.notify_all();
                        let mut w = tp.lock().unwrap();
                        if w.as_mut().is_none_or(|w| w.write_all(&out).is_err()) {
                            break;
                        }
                    }
                }
            }
        });
        Gate {
            port,
            state,
            to_phone,
        }
    }

    fn arm(&self) {
        self.state.0.lock().unwrap().armed = true;
    }

    /// Waits until the answer to the command marked `n` is held.
    fn held(&self, n: usize) {
        let (lock, wake) = &*self.state;
        let held = |g: &mut GateState| g.aside[n].is_empty();
        let (_g, timeout) = wake
            .wait_timeout_while(lock.lock().unwrap(), PATIENCE, held)
            .unwrap();
        assert!(!timeout.timed_out(), "nothing held of {n} in time");
    }

    /// The answer held back of the command marked `n` goes on; of the change: the notices too.
    fn let_go(&self, n: usize) {
        let mut on = {
            let mut g = self.state.0.lock().unwrap();
            g.let_go[n] = true;
            std::mem::take(&mut g.aside[n])
        };
        if n == CHANGE {
            let mut g = self.state.0.lock().unwrap();
            g.hold_notices = false;
            on.append(&mut g.notices);
        }
        let mut w = self.to_phone.lock().unwrap();
        let w = w.as_mut().expect("the phone is connected");
        for pdu in on {
            use std::io::Write;
            w.write_all(&pdu).unwrap();
        }
    }
}

/// A read of an engine's endpoints asked for before a write began is not kept, even when it
/// answers while the write is under way and before the write's own read back: what it found is
/// older than the write. Here a change made in the engine (a subscription of its own, and a
/// stream it now sees) is read on its notice, and that answer is held back; the subscription is
/// taken away again, which the write reads before it plans. The old answer comes while the
/// write's change is held. The stream seen shows that it was applied; its endpoints are not kept
/// (the subscription is not shown).
#[test]
fn a_read_asked_for_before_a_write_began_is_not_kept_when_it_answers_during_the_write() {
    let dir = Folder::new("beforewrite");
    let face = Face::serve_bare(&dir, "w.toml", "Desk", Mode::Normal);
    let gate = Gate::start(face.port);
    let core = phone(&dir);
    let id = add_bare(&core, gate.port);
    until("the engine is read", || {
        core.device(id.clone())
            .is_some_and(|d| !d.outputs.is_empty() && !d.outputs[0].groups.is_empty())
    });
    let cell = first_crossing(&core, &id, 2);
    gate.arm();
    {
        let mut c = lock(&face.core);
        c.seen_announced(
            1_000,
            "sap elsewhere",
            vec![SeenStream {
                name: "Elsewhere".into(),
                origin: Ipv4Addr::new(198, 51, 100, 2),
                session_id: 9,
                host: Ipv4Addr::new(198, 51, 100, 2).into(),
                destination: Ipv4Addr::new(239, 69, 9, 9),
                port: 5004,
                channels: 2,
                encoding: "L24",
                sample_rate: 48_000,
                packet_time_us: 1_000,
            }],
        );
        c.add(
            0,
            1_000,
            Subscription {
                id: 40,
                label: "Desk".into(),
                name: "Desk".into(),
                identity: None,
                follow: None,
                enabled: true,
                last_ptp: false,
                redundant_set: 0,
                delay_us: None,
                map: vec![MapEntry {
                    output: 1,
                    channel: 2,
                }],
                paths: vec![PathEntry {
                    endpoint: 40,
                    sdp: None,
                }],
            },
        )
        .unwrap();
    }
    // The read on the notice has its answer, which is held; then the subscription goes.
    gate.held(READ);
    lock(&face.core).remove(0, 2_000, 40).unwrap();
    let writer = {
        let core = core.clone();
        std::thread::spawn(move || core.act("direct".into(), cell))
    };
    // The write has begun: its change is made, and the answer held.
    gate.held(CHANGE);
    gate.let_go(READ);
    // Until the read asked for before the write is applied (the stream seen shows it), for a
    // second at most: the write must end within WRITE_WAIT. The engine's notices are put aside
    // meanwhile, so only that read can show the subscription now. (Should the notices have come
    // in two bursts and the read held not carry the stream seen, this waits its second and
    // checks all the same.)
    let began = Instant::now();
    while began.elapsed() < Duration::from_secs(1)
        && !core.streams().iter().any(|s| s.id.ends_with("|Elsewhere"))
    {
        std::thread::sleep(Duration::from_millis(10));
    }
    assert_eq!(
        core.device(id.clone()).unwrap().outputs[0].current,
        None,
        "the endpoints read before the write began were kept"
    );
    gate.let_go(CHANGE);
    writer.join().unwrap().expect("the write is made");
    // What the engine now holds.
    let d = core.device(id.clone()).unwrap();
    assert_eq!(d.outputs[0].current, None);
    assert!(d.outputs[1].current.is_some());
}

/// A device that refuses subscriptions is read on a timer, on one connection: it is not left
/// and joined again each second (which would flap its reachable flag and wake the app).
#[test]
fn a_device_that_refuses_subscriptions_stays_on_one_connection() {
    let dir = Folder::new("refuser");
    let device = Refuser::start();
    let core = phone(&dir);
    core.add_address("127.0.0.1".into(), device.port);
    let id = format!("127.0.0.1:{}", device.port);
    until("the device is read", || {
        core.devices()
            .iter()
            .any(|r| r.id == id && r.reachable && r.kind == DeviceKind::Aes70)
    });
    let began = Instant::now();
    while began.elapsed() < Duration::from_secs(3) {
        assert!(
            core.devices().iter().any(|r| r.id == id && r.reachable),
            "it went unreachable"
        );
        std::thread::sleep(Duration::from_millis(10));
    }
    assert_eq!(device.connections.load(Ordering::Relaxed), 1);
}

/// What an engine lists is judged by the phone's network at each start: a device only found is
/// not saved as the person's own, so it does not come back on a network where it would be
/// refused. The one the person added does, on any network.
#[test]
fn a_device_only_found_is_not_the_persons_own_after_a_restart() {
    let dir = Folder::new("found-restart");
    let a = Face::serve(&dir, "a.toml", "Alpha", Mode::Normal);
    let b = Face::serve(&dir, "b.toml", "Bravo", Mode::Normal);
    lock(&a.core).set_engines(1_000, vec![found_at("Bravo", b.id())]);
    let reached = |core: &MobileCore, id: &str| {
        let rows = core.devices();
        rows.iter().any(|r| r.id == id && r.reachable)
    };
    let core = phone(&dir);
    add_live(&core, "127.0.0.1", a.port);
    until("both are reached", || {
        reached(&core, &a.id()) && reached(&core, &b.id())
    });
    drop(core);

    let core = phone_elsewhere(&dir);
    until("the person's own comes back", || reached(&core, &a.id()));
    std::thread::sleep(Duration::from_millis(700));
    assert!(
        !core.devices().iter().any(|r| r.id == b.id()),
        "only found, and refused here: {:?}",
        core.devices().iter().map(|r| &r.id).collect::<Vec<_>>()
    );
    // Added by the person, it is theirs: reached at once, and after a restart.
    add_live(&core, "127.0.0.1", b.port);
    until("added, it is reached", || reached(&core, &b.id()));
    drop(core);
    let core = phone_elsewhere(&dir);
    until("and comes back", || reached(&core, &b.id()));
}

/// What the phone's own browser hears is held to the rule for what an engine lists: mirrored
/// on a network the phone is on, by the name heard until it says its own, never saved, and
/// not connected to where the rule refuses it. One of the person's own stays theirs.
#[test]
fn a_device_heard_nearby_is_mirrored_by_the_rule_and_never_saved() {
    let dir = Folder::new("nearby");
    let a = Face::serve(&dir, "a.toml", "Alpha", Mode::Normal);
    let b = Face::serve(&dir, "b.toml", "Bravo", Mode::Normal);
    let row = |core: &MobileCore, id: &str| core.devices().into_iter().find(|r| r.id == id);
    let reached = |core: &MobileCore, id: &str| row(core, id).is_some_and(|r| r.reachable);
    let core = phone(&dir);
    add_live(&core, "127.0.0.1", a.port);
    // The person's own, heard as well: still theirs.
    core.found_nearby("127.0.0.1".into(), a.port, "Alpha".into());
    core.found_nearby("127.0.0.1".into(), b.port, "Bravo (nearby)".into());
    // Not on a subnet of the phone's, a name, no port: none is mirrored.
    core.found_nearby("192.0.2.1".into(), 65000, "Elsewhere".into());
    core.found_nearby("amp.example.com".into(), 65000, "By name".into());
    core.found_nearby("127.0.0.1".into(), 0, "No port".into());
    until("both are reached", || {
        reached(&core, &a.id()) && reached(&core, &b.id())
    });
    assert_eq!(core.devices().len(), 2, "{:?}", core.devices());
    assert_eq!(row(&core, &b.id()).unwrap().name, "Bravo", "its own name");
    drop(core);

    let core = phone_elsewhere(&dir);
    until("the person's own comes back", || reached(&core, &a.id()));
    assert!(row(&core, &b.id()).is_none(), "heard, not saved");
    core.found_nearby("127.0.0.1".into(), b.port, "Bravo (nearby)".into());
    std::thread::sleep(Duration::from_millis(700));
    assert!(row(&core, &b.id()).is_none(), "refused on this network");
    // The person adds it: theirs.
    add_live(&core, "127.0.0.1", b.port);
    until("added, it is reached", || reached(&core, &b.id()));
}

/// Once the person's own is shown as reached it is in the file, and when it answered too: an app
/// closed in that instant finds it again. Here each write is held up by 300 ms.
#[test]
fn a_device_is_saved_before_it_is_shown_as_reached() {
    let dir = Folder::new("savedfirst");
    let face = Face::serve_bare(&dir, "a.toml", "Alpha", Mode::Normal);
    let rt = tokio::runtime::Runtime::new().unwrap();
    let path = dir.0.join(anyway_route_app::known::FILE);
    let known = Known::load(path.clone());
    let file = known.file();
    let slow = Arc::downgrade(&file);
    file.by(move |number, text| {
        std::thread::sleep(Duration::from_millis(300));
        if let Some(file) = slow.upgrade() {
            file.write(number, &text);
        }
    });
    let nowhere = Arc::new(anyway_route_core::reach::Reach::default);
    let control = Control::remembering(rt.handle().clone(), Arc::new(|| {}), known, nowhere);
    let id = face.id();
    let adds = {
        let (control, id) = (control.clone(), id.clone());
        std::thread::spawn(move || control.add(&id))
    };
    let began = Instant::now();
    while !control.snapshot().iter().any(|d| d.id == id && d.reachable) {
        assert!(began.elapsed() < PATIENCE, "it is reached: not in time");
        std::thread::sleep(Duration::from_millis(1));
    }
    let saved = Known::load(path);
    let saved: Vec<_> = saved.entries().iter().collect();
    assert_eq!(saved.len(), 1, "not saved, after {:?}", began.elapsed());
    assert!(saved[0].own && saved[0].id == id, "{saved:?}");
    assert!(saved[0].answered.is_some(), "{saved:?}");
    adds.join().unwrap();
    control.shutdown();
}

/// A device found and reached, then added by the person: theirs from then on, though it was
/// connected already.
#[test]
fn a_found_device_the_person_adds_is_saved_as_theirs() {
    let dir = Folder::new("found-added");
    let a = Face::serve(&dir, "a.toml", "Alpha", Mode::Normal);
    let b = Face::serve(&dir, "b.toml", "Bravo", Mode::Normal);
    lock(&a.core).set_engines(1_000, vec![found_at("Bravo", b.id())]);
    let reached = |core: &MobileCore, id: &str| {
        let rows = core.devices();
        rows.iter().any(|r| r.id == id && r.reachable)
    };
    let core = phone(&dir);
    add_live(&core, "127.0.0.1", a.port);
    until("Bravo is reached", || reached(&core, &b.id()));
    // Found and read already: saved as it answers.
    core.add_address("127.0.0.1".into(), b.port);
    drop(core);
    let core = phone_elsewhere(&dir);
    until("Bravo comes back", || reached(&core, &b.id()));
}

/// A list saved before it said whose each device is: every device in it is still listed, none
/// is lost, and each is held to the rule for found ones until the person adds it again.
#[test]
fn a_list_saved_before_it_said_whose_keeps_every_device_and_judges_it() {
    let dir = Folder::new("legacy");
    let a = Face::serve(&dir, "a.toml", "Alpha", Mode::Normal);
    let phone_dir = dir.0.join("phone");
    std::fs::create_dir_all(&phone_dir).unwrap();
    std::fs::write(phone_dir.join("known-devices.txt"), format!("{}\n", a.id())).unwrap();
    let row = |core: &MobileCore| core.devices().into_iter().find(|r| r.id == a.id());

    let core = phone_elsewhere(&dir);
    std::thread::sleep(Duration::from_millis(700));
    assert!(!row(&core).expect("still listed").reachable, "refused here");
    drop(core);
    // On a network it is on: connected with nothing asked of the person.
    let core = phone(&dir);
    until("reached", || row(&core).is_some_and(|r| r.reachable));
    drop(core);
    // Reached, it is still not known to be theirs; added, it is.
    let core = phone_elsewhere(&dir);
    std::thread::sleep(Duration::from_millis(700));
    assert!(!row(&core).expect("still listed").reachable);
    add_live(&core, "127.0.0.1", a.port);
    until("reached at once", || {
        row(&core).is_some_and(|r| r.reachable)
    });
    drop(core);
    let core = phone_elsewhere(&dir);
    until("reached again", || row(&core).is_some_and(|r| r.reachable));
}

/// The reason a device is not connected is given only when it is the rule that keeps it away:
/// a device of an old saved list, on a network the phone is not on, has one; the person's own
/// device that is simply switched off has none, and neither has one the phone reaches.
#[test]
fn the_reason_is_given_only_when_the_rule_keeps_a_device_away() {
    let dir = Folder::new("reason");
    let a = Face::serve(&dir, "a.toml", "Alpha", Mode::Normal);
    let phone_dir = dir.0.join("phone");
    std::fs::create_dir_all(&phone_dir).unwrap();
    std::fs::write(phone_dir.join("known-devices.txt"), format!("{}\n", a.id())).unwrap();
    let trust = |core: &MobileCore, id: &str| core.trust().into_iter().find(|t| t.id == id);

    let core = phone_elsewhere(&dir);
    std::thread::sleep(Duration::from_millis(700));
    let t = trust(&core, &a.id()).expect("listed");
    assert!(!t.own);
    assert_eq!(
        t.reason.as_deref(),
        Some(anyway_route_app::words::OTHER_NETWORK)
    );
    // The person's own, switched off: not reached, and no reason.
    let off = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = off.local_addr().unwrap().port();
    drop(off);
    core.add_address("127.0.0.1".into(), port);
    let id = format!("127.0.0.1:{port}");
    until("listed", || trust(&core, &id).is_some());
    std::thread::sleep(Duration::from_millis(700));
    let t = trust(&core, &id).unwrap();
    assert!(t.own && t.reason.is_none(), "{t:?}");
    drop(core);
    // On its network, reached: no reason, still not the person's own.
    let core = phone(&dir);
    until("reached", || {
        core.devices().iter().any(|r| r.id == a.id() && r.reachable)
    });
    let t = trust(&core, &a.id()).unwrap();
    assert!(!t.own && t.reason.is_none(), "{t:?}");
}

/// [`phone`] held to loopback, as the app's debug runs on the Simulator are
/// (`CoreConfig::loopback_only`), with loopback otherwise allowed, so that it is the hold that
/// refuses.
fn phone_held(dir: &Folder) -> Arc<MobileCore> {
    phone_held_with(
        dir,
        Arc::new(|| Ok(Box::new(TestSink::new(2, 48_000)) as _)),
    )
}

/// [`phone_held`] whose sound output, were it opened, is opened by `audio`.
fn phone_held_with(dir: &Folder, audio: anyway_route_app::listen::OpenAudio) -> Arc<MobileCore> {
    MobileCore::with_options(
        CoreConfig {
            state_dir: dir.0.join("phone").to_string_lossy().into_owned(),
            interface: None,
            multicast: true,
            sap: true,
            loopback_only: true,
        },
        Options {
            interface: Some(Ipv4Addr::LOCALHOST),
            audio,
            sap: false,
            pair_loopback: true,
        },
    )
}

/// Held to loopback, nothing an engine lists is mirrored or connected to: not a device on a
/// documentation address, not even one on loopback; nor is any address but loopback's added,
/// paired with or searched. The engine added by address on loopback is mirrored.
#[test]
fn a_core_held_to_loopback_mirrors_and_connects_to_nothing_an_engine_lists() {
    let dir = Folder::new("held");
    let a = Face::serve(&dir, "a.toml", "Alpha", Mode::Normal);
    let b = Face::serve(&dir, "b.toml", "Bravo", Mode::Normal);
    // Counts every connection made to it.
    let counter = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let counter_at = counter.local_addr().unwrap();
    let connections = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let count = connections.clone();
    std::thread::spawn(move || {
        for c in counter.incoming() {
            count.fetch_add(1, Ordering::SeqCst);
            drop(c);
        }
    });
    lock(&a.core).set_engines(
        1_000,
        vec![
            found_at("Elsewhere", "192.0.2.40:65000".into()),
            found_at("Bravo", b.id()),
            found_at("Counter", counter_at.to_string()),
        ],
    );
    let core = phone_held(&dir);
    add_live(&core, "127.0.0.1", a.port);
    // Time for a mirror of what Alpha lists to have been made and reached, had there been one.
    std::thread::sleep(Duration::from_millis(1500));
    let ids: Vec<String> = core.devices().into_iter().map(|r| r.id).collect();
    assert_eq!(
        ids,
        [format!("127.0.0.1:{}", a.port)],
        "only the engine added"
    );
    assert_eq!(
        connections.load(Ordering::SeqCst),
        0,
        "a device Alpha lists was connected to"
    );
    core.found_nearby("127.0.0.1".into(), counter_at.port(), "Nearby".into());
    core.search();
    assert!(!core.is_searching());
    // Added by the person, but not on loopback: refused, neither listed nor connected to.
    assert!(core.add_address("192.0.2.1".into(), 65000).is_some());
    assert!(core
        .add_address("localhost".into(), counter_at.port())
        .is_some());
    let code = format!("anyway://engine?v=1&name=Desk&a=127.0.0.1:{}", b.port);
    assert!(matches!(
        core.ask_engine(code),
        Err(CoreError::Refused { .. })
    ));
    std::thread::sleep(Duration::from_millis(500));
    let ids: Vec<String> = core.devices().into_iter().map(|r| r.id).collect();
    assert_eq!(ids, [format!("127.0.0.1:{}", a.port)]);
    assert_eq!(connections.load(Ordering::SeqCst), 0);
}

/// Held to loopback, Listen plays into no sound device: on the Simulator the system's output is
/// the Mac's, which is not the run's to use. The stream is still asked for and received.
#[test]
fn a_core_held_to_loopback_listens_into_no_sound_device() {
    let dir = Folder::new("held-listen");
    let face = Face::serve(&dir, "a.toml", "Desk", Mode::Normal);
    let (group, port) = {
        let mut c = lock(&face.core);
        c.add_send(
            0,
            1_000,
            NewSend {
                name: "Stage".into(),
                sources: vec![2, 1],
                enabled: true,
            },
        )
        .unwrap();
        let s = c.patch().sends.iter().find(|s| s.name == "Stage").unwrap();
        (s.group, s.port)
    };
    lock(&face.core).seen_announced(
        1_000,
        "sap stage",
        vec![SeenStream {
            name: "Stage".into(),
            origin: Ipv4Addr::new(192, 0, 2, 1),
            session_id: 1,
            host: Ipv4Addr::new(192, 0, 2, 1).into(),
            destination: group,
            port,
            channels: 2,
            encoding: "L24",
            sample_rate: 48_000,
            packet_time_us: 1_000,
        }],
    );
    let stop = Arc::new(AtomicBool::new(false));
    let _opened = run_sends(face.core.clone(), stop.clone());
    let opens = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let count = opens.clone();
    let core = phone_held_with(
        &dir,
        Arc::new(move || {
            count.fetch_add(1, Ordering::SeqCst);
            Ok(Box::new(TestSink::new(2, 48_000)) as _)
        }),
    );
    add_live(&core, "127.0.0.1", face.port);
    let stream = format!("{group}:{port}|Stage");
    until("the stream is mirrored", || {
        core.streams().iter().any(|s| s.id == stream)
    });
    core.set_listen(both_ears(&stream, 1)).expect("listening");
    assert_eq!(
        opens.load(Ordering::SeqCst),
        0,
        "the sound output given was opened"
    );
    core.stop();
    stop.store(true, Ordering::SeqCst);
}

fn found_at(name: &str, address: String) -> FoundEngine {
    FoundEngine {
        addresses: Vec::new(),
        name: name.into(),
        ws_url: String::new(),
        address,
        aid: [0; 16],
        caps: 0,
    }
}

/// An engine the phone reached is remembered in its state: the next start mirrors it again
/// with no address given, and an address never reached is not remembered.
#[test]
fn an_engine_reached_once_is_mirrored_again_at_the_next_start() {
    let dir = Folder::new("known");
    let face = Face::serve(&dir, "a.toml", "Desk", Mode::Normal);
    let id = face.id();
    {
        let core = phone(&dir);
        add_live(&core, "127.0.0.1", face.port);
        // A documentation address: never reached.
        core.add_address("192.0.2.1".into(), 65000);
        until("the engine is read", || {
            core.devices().iter().any(|r| r.id == id && r.reachable)
        });
    }
    let core = phone(&dir);
    until("the engine is mirrored again", || {
        core.devices().iter().any(|r| r.id == id && r.reachable)
    });
    assert!(
        core.devices().iter().any(|r| r.id == "192.0.2.1:65000"),
        "an address never reached is remembered too"
    );
}

/// With no Bonjour, the phone finds an engine by trying addresses one by one.
#[test]
fn an_engine_is_found_by_trying_addresses() {
    let dir = Folder::new("sweep");
    let face = Face::serve(&dir, "a.toml", "Desk", Mode::Normal);
    let id = face.id();
    let core = phone(&dir);
    core.sweep_hosts(
        vec![Ipv4Addr::new(192, 0, 2, 1), Ipv4Addr::LOCALHOST],
        face.port,
    );
    until("the engine is found and read", || {
        core.devices().iter().any(|r| r.id == id && r.reachable)
    });
    assert!(
        !core.devices().iter().any(|r| r.id.starts_with("192.0.2.1")),
        "an address with nothing there is not added"
    );
}

/// The streams last listed are kept for the next start, shown as stale until an engine is read
/// again (the phone may start where none answers yet).
#[test]
fn the_last_streams_are_listed_stale_at_the_next_start() {
    let dir = Folder::new("stale");
    let face = Face::serve(&dir, "a.toml", "Desk", Mode::Normal);
    {
        let core = phone(&dir);
        add_live(&core, "127.0.0.1", face.port);
        until("the engine's stream is listed", || {
            core.streams().iter().any(|s| s.name == "Desk" && !s.stale)
        });
    }
    face.gone();
    let core = phone(&dir);
    let rows = core.streams();
    let desk = rows
        .iter()
        .find(|s| s.name == "Desk")
        .expect("kept from before");
    assert!(desk.stale);
    assert_eq!(desk.channels, 2);
}

/// An engine added while the phone is connected to it already is saved with which device it is:
/// another at that address later is asked about. And one paired with likewise, at once.
#[test]
fn an_engine_added_while_connected_is_known_again() {
    use anyway_route_core::core::Identity;
    let dir = Folder::new("added-connected");
    let named = |face: &Face, id: u8| {
        lock(&face.core).set_identity(Identity {
            aid: [id; 16],
            caps: 0,
        })
    };
    let a = Face::serve(&dir, "a.toml", "Alpha", Mode::Normal);
    named(&a, 1);
    let (id, port) = (a.id(), a.port);
    let core = phone(&dir);
    core.found_nearby("127.0.0.1".into(), port, "Alpha".into());
    until("Alpha is read", || {
        core.shown_device(id.clone())
            .is_some_and(|s| s.device_id == "01".repeat(16))
    });
    let alpha = core.shown_device(id.clone()).unwrap();
    assert_eq!(
        (alpha.name.as_str(), alpha.address.as_str()),
        ("Alpha", id.as_str())
    );
    core.add_address("127.0.0.1".into(), port);
    let kept = std::fs::read_to_string(dir.0.join("phone/known-devices.txt")).unwrap();
    assert!(
        kept.contains(&format!("{id}\n# id {} Alpha\n", "01".repeat(16))),
        "{kept}"
    );
    a.gone();
    until("Alpha is gone", || !core.devices()[0].reachable);
    let b = Face::serve_at(&dir, "b.toml", "Bravo", Mode::Normal, port);
    named(&b, 2);
    let there = |name: &str| {
        let mut rows = core.devices().into_iter();
        rows.find(|d| d.reachable && d.name == name).map(|d| d.id)
    };
    until("Bravo has a row of its own", || there("Bravo").is_some());
    // What was read about Alpha does nothing to Bravo.
    assert!(matches!(
        core.pair(alpha.clone(), None),
        Err(CoreError::Refused { .. })
    ));
    let bravo = core.shown_device(there("Bravo").unwrap()).unwrap();
    let bravo = anyway_route_app::ShownDevice {
        id: id.clone(),
        ..bravo
    };
    assert!(
        matches!(core.forget(bravo), Err(CoreError::Refused { .. })),
        "it is Alpha that is saved"
    );
    // Bravo goes: nobody else answers there any more.
    b.gone();
    until("nobody answers", || there("Bravo").is_none());
    let c = Face::serve_at(&dir, "c.toml", "Charlie", Mode::Normal, port);
    named(&c, 3);
    until("Charlie is there", || there("Charlie").is_some());
    // Forget is about the saved one.
    assert_eq!(core.saved_device(id.clone()).unwrap().name, "Alpha");
    let code = format!("anyway://engine?v=1&name=Charlie&a=127.0.0.1:{port}");
    let shown = core.ask_engine(code).unwrap();
    assert_eq!(
        (shown.name.as_str(), shown.device_id),
        ("Charlie", "03".repeat(16))
    );
    let charlie = core
        .ask_engine(format!("anyway://engine?v=1&a=127.0.0.1:{port}"))
        .unwrap();
    // Alpha is saved there, and stays: Charlie is saved beside it.
    assert_eq!(core.pair_replaces(charlie.clone()), None);
    let new = core.pair(charlie, None).unwrap();
    let kept = std::fs::read_to_string(dir.0.join("phone/known-devices.txt")).unwrap();
    for n in ["01", "03"] {
        assert!(kept.contains(&n.repeat(16)), "saved at once: {kept}");
    }
    assert_eq!(there("Charlie"), Some(new));
    core.forget(core.saved_device(id).unwrap()).unwrap();
    let left: Vec<String> = core.devices().into_iter().map(|d| d.name).collect();
    // Bravo was only found: it leaves by itself.
    assert_eq!(left, ["Bravo", "Charlie"]);
}

/// Listening goes on when the person adds, by its name, the very engine it plays from by the
/// address it was found at: the send to the phone and its session stay, and the send is asked
/// for again when the engine ends it.
#[test]
fn adding_the_engine_one_listens_to_by_its_name_does_not_end_the_listening() {
    let dir = Folder::new("listen-name");
    let (face, stream) = stage_engine(&dir, vec![1, 2]);
    let stop = Arc::new(AtomicBool::new(false));
    let opened = run_sends(face.core.clone(), stop.clone());
    let core = phone(&dir);
    core.found_nearby("127.0.0.1".into(), face.port, "Desk".into());
    until("the found engine and its stream are mirrored", || {
        core.streams().iter().any(|s| s.id == stream)
            && core.device(face.id()).is_some_and(|d| !d.sends.is_empty())
    });
    core.set_listen(left_right(&stream)).expect("listening");
    let to_phone = |o: &Opened| -> Vec<u32> {
        let mine = o
            .opens
            .iter()
            .filter(|(_, g, _, _)| *g == Ipv4Addr::LOCALHOST);
        mine.map(|(id, _, _, _)| *id).collect()
    };
    let by_name = format!("localhost:{}", face.port);
    add_live(&core, "localhost", face.port);
    until("one row, the person's", || {
        let rows = core.devices();
        rows.len() == 1 && rows[0].id == by_name && rows[0].reachable
    });
    // Longer than the keeping's look and the found devices'.
    std::thread::sleep(Duration::from_secs(3));
    {
        let o = opened.lock().unwrap();
        assert_eq!(
            (to_phone(&o).len(), o.closes.len()),
            (1, 0),
            "its send stays"
        );
    }
    assert!(core.listen_report().is_some());
    // The keeping goes on: ended by the engine, it is asked for again.
    let first = to_phone(&opened.lock().unwrap())[0];
    lock(&face.core).remove_send(5_000, 6_000, first).unwrap();
    until("asked for again", || {
        to_phone(&opened.lock().unwrap()).len() == 2
    });
    core.stop();
    stop.store(true, Ordering::Relaxed);
}

/// What the person added comes back after a restart: by the name they typed, which is looked up
/// anew, and also if it never answered. Once forgotten it does not.
#[test]
fn a_device_added_comes_back_by_its_name_or_never_reached_until_it_is_forgotten() {
    let dir = Folder::new("kept");
    let face = Face::serve(&dir, "a.toml", "Desk", Mode::Normal);
    let ids = |core: &MobileCore| -> Vec<String> {
        let mut ids: Vec<String> = core.devices().into_iter().map(|r| r.id).collect();
        ids.sort();
        ids
    };
    let by_name = format!("localhost:{}", face.port);
    let reached = |core: &MobileCore| {
        let rows = core.devices();
        rows.iter().any(|r| r.id == by_name && r.reachable)
    };
    let core = phone(&dir);
    core.add_address("192.0.2.1".into(), 65000);
    core.add_address("2001:DB8::1".into(), 65000);
    add_live(&core, " localhost ", face.port);
    until("reached by its name", || reached(&core));
    let want = ["192.0.2.1:65000", "[2001:db8::1]:65000", by_name.as_str()];
    assert_eq!(ids(&core), want);
    // Found at its address too: one row, the person's.
    core.found_nearby("127.0.0.1".into(), face.port, "Desk".into());
    std::thread::sleep(Duration::from_millis(500));
    assert_eq!(ids(&core), want);
    drop(core);

    let core = phone_elsewhere(&dir);
    assert_eq!(ids(&core), want, "all three, before any answers");
    until("reached by its name again", || reached(&core));
    core.forget(core.saved_device("192.0.2.1:65000".into()).unwrap())
        .unwrap();
    core.forget(core.saved_device("[2001:db8::1]:65000".into()).unwrap())
        .unwrap();
    assert_eq!(ids(&core), [by_name.as_str()]);
    drop(core);
    assert_eq!(ids(&phone_elsewhere(&dir)), [by_name.as_str()]);
}

/// A search finds, it does not choose: what it finds is not saved, so on another network it is
/// not there after a restart; what the person then adds or pairs with is, on any network.
#[test]
fn what_a_search_finds_is_saved_only_once_the_person_picks_it() {
    let dir = Folder::new("search-restart");
    let a = Face::serve(&dir, "a.toml", "Alpha", Mode::Normal);
    let b = Face::serve(&dir, "b.toml", "Bravo", Mode::Normal);
    let c = Face::serve(&dir, "c.toml", "Charlie", Mode::Normal);
    let there = |core: &MobileCore, id: &str| core.devices().iter().any(|r| r.id == id);
    let reached = |core: &MobileCore, id: &str| {
        let rows = core.devices();
        rows.iter().any(|r| r.id == id && r.reachable)
    };
    let core = phone(&dir);
    for f in [&a, &b, &c] {
        core.sweep_hosts(vec![Ipv4Addr::LOCALHOST], f.port);
    }
    until("all three are found and read", || {
        [&a, &b, &c].iter().all(|f| reached(&core, &f.id()))
    });
    core.add_address("127.0.0.1".into(), b.port);
    let code = format!("anyway://engine?v=1&name=Charlie&a=127.0.0.1:{}", c.port);
    assert_eq!(
        core.pair(core.ask_engine(code).unwrap(), None).unwrap(),
        c.id()
    );
    drop(core);

    let core = phone_elsewhere(&dir);
    until("the one added and the one paired with come back", || {
        reached(&core, &b.id()) && reached(&core, &c.id())
    });
    assert!(!there(&core, &a.id()), "only found by a search");
    drop(core);
    // On its own network again it is found anew.
    let core = phone(&dir);
    assert!(!there(&core, &a.id()));
    core.sweep_hosts(vec![Ipv4Addr::LOCALHOST], a.port);
    until("found anew", || reached(&core, &a.id()));
}

/// A search mirrors only what answers as an engine, and connects to nothing the rule for found
/// devices refuses (the name it asks for may resolve to anywhere).
#[test]
fn a_search_mirrors_engines_only_and_leaves_alone_what_the_rule_refuses() {
    let dir = Folder::new("search-rule");
    let listener = std::net::TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
    let port = listener.local_addr().unwrap().port();
    let calls = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let count = calls.clone();
    std::thread::spawn(move || {
        for c in listener.incoming() {
            count.fetch_add(1, Ordering::Relaxed);
            drop(c);
        }
    });
    let core = phone_elsewhere(&dir);
    core.sweep_hosts(vec![Ipv4Addr::LOCALHOST], port);
    std::thread::sleep(Duration::from_millis(700));
    assert_eq!(calls.load(Ordering::Relaxed), 0, "refused: not even tried");
    assert!(core.devices().is_empty());
    drop(core);
    let core = phone(&dir);
    core.sweep_hosts(vec![Ipv4Addr::LOCALHOST], port);
    until("tried, and asked whether it is an engine", || {
        calls.load(Ordering::Relaxed) >= 2
    });
    std::thread::sleep(Duration::from_millis(300));
    assert!(
        core.devices().is_empty(),
        "not an engine: {:?}",
        core.devices()
    );
}

/// Pairing by an engine's code: its addresses are tried in order, the first that answers is
/// mirrored (and so remembered), and the code's name is no more than a hint.
#[test]
fn pairing_connects_to_the_first_address_in_the_code_that_answers() {
    let dir = Folder::new("pair");
    let face = Face::serve(&dir, "a.toml", "Desk", Mode::Normal);
    let core = phone(&dir);
    let code = format!(
        "anyway://engine?v=1&name=Desk&a=192.0.2.1:65000&a=127.0.0.1:{}",
        face.port
    );
    assert_eq!(
        core.pair(core.ask_engine(code).unwrap(), None).unwrap(),
        face.id()
    );
    // Saved by the time it says so: an app ended now has it at the next start.
    let kept = std::fs::read_to_string(dir.0.join("phone/known-devices.txt")).unwrap();
    assert!(kept.lines().any(|l| l == face.id()), "{kept}");
    until("the engine is read", || {
        core.devices()
            .iter()
            .any(|r| r.id == face.id() && r.reachable)
    });
    assert!(!core
        .devices()
        .iter()
        .any(|r| r.id.starts_with("192.0.2.1:")));
}

#[test]
fn pairing_with_a_code_nothing_answers_on_says_so() {
    let dir = Folder::new("pair-none");
    let core = phone(&dir);
    assert_eq!(
        core.ask_engine("anyway://engine?v=1&name=Gone&a=192.0.2.1:65000".into()),
        Err(CoreError::Refused {
            reason: anyway_route_app::words::code_silent("Gone")
        })
    );
    assert!(core.devices().is_empty());
}

/// What answers at a code's address but is not an engine (any TCP service the code points
/// at) is not mirrored.
#[test]
fn pairing_with_something_that_is_not_an_engine_is_refused() {
    let dir = Folder::new("pair-other");
    let other = std::net::TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
    let port = other.local_addr().unwrap().port();
    let core = phone(&dir);
    assert_eq!(
        core.ask_engine(format!(
            "anyway://engine?v=1&name=Printer&a=127.0.0.1:{port}"
        )),
        Err(CoreError::Refused {
            reason: anyway_route_app::words::code_silent("Printer")
        })
    );
    assert!(core.devices().is_empty());
    drop(other);
}

/// What the test engine opened: (endpoint, group, port, sources) of each send, and the ids closed.
#[derive(Default)]
struct Opened {
    opens: Vec<(u32, Ipv4Addr, u16, Vec<u16>)>,
    closes: Vec<u32>,
}

/// Stands in for the engine's send runner: a wired link, a clock served, an input device; each
/// send opened is reported sending at once, with a description of where it goes.
fn run_sends(core: Shared, stop: Arc<AtomicBool>) -> Arc<Mutex<Opened>> {
    {
        let mut c = lock(&core);
        c.send_link(1, 1_000, LinkKind::Wired);
        c.send_clock(1, 1_000, PtpState::Serving);
        c.send_source(1, 1_000, Some(2));
    }
    let opened = Arc::new(Mutex::new(Opened::default()));
    let seen = opened.clone();
    std::thread::spawn(move || {
        let mut now = 2;
        while !stop.load(Ordering::Relaxed) {
            let actions = lock(&core).take_send_actions();
            for action in actions {
                match action {
                    SendAction::Open { spec } => {
                        let Feed::Inputs(sources) = &spec.feed else {
                            panic!("no Dante output block is made here");
                        };
                        let sdp = format!(
                            "v=0\r\no=- {sid} 0 IN IP4 198.51.100.1\r\ns={name}\r\nc=IN IP4 {group}\r\n\
                             t=0 0\r\nm=audio {port} RTP/AVP 98\r\na=rtpmap:98 L24/48000/{ch}\r\n\
                             a=ptime:1\r\na=ts-refclk:local\r\na=mediaclk:direct=0\r\n",
                            sid = spec.session_id,
                            name = spec.name,
                            group = spec.group,
                            port = spec.port,
                            ch = sources.len(),
                        );
                        seen.lock().unwrap().opens.push((
                            spec.id,
                            spec.group,
                            spec.port,
                            sources.clone(),
                        ));
                        lock(&core).send_report(
                            now,
                            1_000 + now,
                            spec.id,
                            SendReport {
                                open: true,
                                sent: 1,
                                failed: 0,
                                resyncs: 0,
                                source_gaps: 0,
                                late: 0,
                                sdp: Some(sdp),
                                died: None,
                                generation: spec.generation,
                            },
                        );
                    }
                    SendAction::Close { id, .. } => seen.lock().unwrap().closes.push(id),
                    _ => {}
                }
            }
            now += 20;
            std::thread::sleep(Duration::from_millis(20));
        }
    });
    opened
}

/// A stream an Anyway engine sends is asked of that engine as a send to the phone's own
/// address, of the same inputs, and played from the description the engine gives it; stopping
/// ends the send.
#[test]
fn a_stream_an_engine_sends_is_heard_by_a_send_to_the_phone() {
    let dir = Folder::new("phonesend");
    let face = Face::serve(&dir, "a.toml", "Desk", Mode::Normal);
    let (group, port) = {
        let mut c = lock(&face.core);
        c.add_send(
            0,
            1_000,
            NewSend {
                name: "Stage".into(),
                sources: vec![2, 1],
                enabled: true,
            },
        )
        .unwrap();
        let s = c.patch().sends.iter().find(|s| s.name == "Stage").unwrap();
        (s.group, s.port)
    };
    // As SAP brings the engine's own announcement back to it.
    lock(&face.core).seen_announced(
        1_000,
        "sap stage",
        vec![SeenStream {
            name: "Stage".into(),
            origin: Ipv4Addr::new(198, 51, 100, 1),
            session_id: 1,
            host: Ipv4Addr::new(198, 51, 100, 1).into(),
            destination: group,
            port,
            channels: 2,
            encoding: "L24",
            sample_rate: 48_000,
            packet_time_us: 1_000,
        }],
    );
    let stop = Arc::new(AtomicBool::new(false));
    let opened = run_sends(face.core.clone(), stop.clone());
    let core = phone(&dir);
    add_live(&core, "127.0.0.1", face.port);
    let stream = format!("{group}:{port}|Stage");
    until("the stream and its send are mirrored", || {
        core.streams().iter().any(|s| s.id == stream)
            && core
                .device(face.id())
                .is_some_and(|d| d.sends.iter().any(|s| s.send_name == "Stage"))
    });

    core.set_listen(both_ears(&stream, 1)).expect("listening");
    let to_phone: Vec<(u32, u16, Vec<u16>)> = opened
        .lock()
        .unwrap()
        .opens
        .iter()
        .filter(|(_, g, _, _)| *g == Ipv4Addr::LOCALHOST)
        .map(|(id, _, p, s)| (*id, *p, s.clone()))
        .collect();
    assert_eq!(to_phone.len(), 1, "one send to the phone");
    let (id, _, sources) = &to_phone[0];
    assert_eq!(
        sources,
        &vec![2, 1],
        "the inputs the stream carries, in order"
    );
    assert!(core.listen_report().is_some());

    core.stop();
    until("the send to the phone is ended", || {
        opened.lock().unwrap().closes.contains(id)
    });
    stop.store(true, Ordering::Relaxed);
}

/// An engine whose send to the phone does not open (no network it may send on) is said so, and
/// the send is ended rather than left behind.
#[test]
fn a_send_to_the_phone_that_does_not_open_is_said_and_ended() {
    let dir = Folder::new("phonesendshut");
    let face = Face::serve(&dir, "a.toml", "Desk", Mode::Normal);
    let (group, port) = {
        let mut c = lock(&face.core);
        c.add_send(
            0,
            1_000,
            NewSend {
                name: "Stage".into(),
                sources: vec![1],
                enabled: true,
            },
        )
        .unwrap();
        let s = c.patch().sends.iter().find(|s| s.name == "Stage").unwrap();
        (s.group, s.port)
    };
    lock(&face.core).seen_announced(
        1_000,
        "sap stage",
        vec![SeenStream {
            name: "Stage".into(),
            origin: Ipv4Addr::new(198, 51, 100, 1),
            session_id: 1,
            host: Ipv4Addr::new(198, 51, 100, 1).into(),
            destination: group,
            port,
            channels: 1,
            encoding: "L24",
            sample_rate: 48_000,
            packet_time_us: 1_000,
        }],
    );
    let core = phone(&dir);
    add_live(&core, "127.0.0.1", face.port);
    let stream = format!("{group}:{port}|Stage");
    until("the stream and its send are mirrored", || {
        core.streams().iter().any(|s| s.id == stream)
            && core
                .device(face.id())
                .is_some_and(|d| d.sends.iter().any(|s| s.send_name == "Stage"))
    });
    let said = core.set_listen(both_ears(&stream, 1));
    assert!(
        matches!(&said, Err(CoreError::Refused { reason }) if reason.contains("has not started its send to the phone")),
        "{said:?}"
    );
    assert!(core.listen_report().is_none());
    until("no send to the phone is left", || {
        core.device(face.id())
            .is_some_and(|d| d.sends.iter().all(|s| !s.send_name.contains("(phone")))
    });
}

/// A send to the phone the engine no longer holds (its session closed and opened again, say)
/// is asked for again while the phone listens, and played from the new one; once the listening
/// stops it is not asked for again.
#[test]
fn a_send_to_the_phone_the_engine_ended_is_asked_for_again_while_listening() {
    let dir = Folder::new("phonesendagain");
    let face = Face::serve(&dir, "a.toml", "Desk", Mode::Normal);
    let (group, port) = {
        let mut c = lock(&face.core);
        c.add_send(
            0,
            1_000,
            NewSend {
                name: "Stage".into(),
                sources: vec![1, 2],
                enabled: true,
            },
        )
        .unwrap();
        let s = c.patch().sends.iter().find(|s| s.name == "Stage").unwrap();
        (s.group, s.port)
    };
    lock(&face.core).seen_announced(
        1_000,
        "sap stage",
        vec![SeenStream {
            name: "Stage".into(),
            origin: Ipv4Addr::new(198, 51, 100, 1),
            session_id: 1,
            host: Ipv4Addr::new(198, 51, 100, 1).into(),
            destination: group,
            port,
            channels: 2,
            encoding: "L24",
            sample_rate: 48_000,
            packet_time_us: 1_000,
        }],
    );
    let stop = Arc::new(AtomicBool::new(false));
    let opened = run_sends(face.core.clone(), stop.clone());
    let core = phone(&dir);
    add_live(&core, "127.0.0.1", face.port);
    let stream = format!("{group}:{port}|Stage");
    until("the stream and its send are mirrored", || {
        core.streams().iter().any(|s| s.id == stream)
            && core
                .device(face.id())
                .is_some_and(|d| d.sends.iter().any(|s| s.send_name == "Stage"))
    });
    core.set_listen(left_right(&stream)).expect("listening");
    let to_phone = |o: &Opened| -> Vec<u32> {
        o.opens
            .iter()
            .filter(|(_, g, _, _)| *g == Ipv4Addr::LOCALHOST)
            .map(|(id, _, _, _)| *id)
            .collect()
    };
    let first = to_phone(&opened.lock().unwrap())[0];

    // The engine ends it.
    lock(&face.core).remove_send(5_000, 6_000, first).unwrap();
    until("asked for again", || {
        to_phone(&opened.lock().unwrap()).len() == 2
    });
    let second = to_phone(&opened.lock().unwrap())[1];
    assert_ne!(second, first);
    until("played again", || core.listen_report().is_some());

    core.stop();
    until("the second send is ended", || {
        opened.lock().unwrap().closes.contains(&second)
    });
    std::thread::sleep(Duration::from_secs(3));
    assert_eq!(
        to_phone(&opened.lock().unwrap()).len(),
        2,
        "not asked for after the stop"
    );
    assert!(core.listen_report().is_none());
    stop.store(true, Ordering::Relaxed);
}

/// An engine with a send "Stage" of `sources`, announced back to it as SAP does, served; the
/// stream's id.
fn stage_engine(dir: &Folder, sources: Vec<u16>) -> (Face, String) {
    let face = Face::serve(dir, "a.toml", "Desk", Mode::Normal);
    let channels = sources.len() as u16;
    let (group, port) = {
        let mut c = lock(&face.core);
        c.add_send(
            0,
            1_000,
            NewSend {
                name: "Stage".into(),
                sources,
                enabled: true,
            },
        )
        .unwrap();
        let s = c.patch().sends.iter().find(|s| s.name == "Stage").unwrap();
        (s.group, s.port)
    };
    lock(&face.core).seen_announced(
        1_000,
        "sap stage",
        vec![SeenStream {
            name: "Stage".into(),
            origin: Ipv4Addr::new(198, 51, 100, 1),
            session_id: 1,
            host: Ipv4Addr::new(198, 51, 100, 1).into(),
            destination: group,
            port,
            channels,
            encoding: "L24",
            sample_rate: 48_000,
            packet_time_us: 1_000,
        }],
    );
    (face, format!("{group}:{port}|Stage"))
}

/// The phone mirroring `face` until `stream` and its send are seen.
fn phone_seeing(dir: &Folder, face: &Face, stream: &str) -> Arc<MobileCore> {
    mirroring(phone(dir), face, stream)
}

/// `core` mirroring `face` until `stream` and its send are seen.
fn mirroring(core: Arc<MobileCore>, face: &Face, stream: &str) -> Arc<MobileCore> {
    add_live(&core, "127.0.0.1", face.port);
    until("the stream and its send are mirrored", || {
        core.streams().iter().any(|s| s.id == stream)
            && core
                .device(face.id())
                .is_some_and(|d| d.sends.iter().any(|s| s.send_name == "Stage"))
    });
    core
}

/// The ids of the engine's sends to the phone, as the phone mirrors them.
fn phone_sends(core: &MobileCore, face: &Face) -> std::collections::BTreeSet<u32> {
    core.device(face.id()).map_or_else(Default::default, |d| {
        d.sends
            .iter()
            .filter(|s| s.send_name.contains("(phone"))
            .map(|s| s.send)
            .collect()
    })
}

fn sends_to_phone(core: &MobileCore, face: &Face) -> usize {
    phone_sends(core, face).len()
}

/// A send asked for again while listening that does not open in time is let go of, and asked
/// for again after a longer wait (not given up on: the listening goes on); once the listening
/// stops, it is not.
#[test]
fn a_send_asked_for_again_that_does_not_open_is_asked_for_again_later() {
    let dir = Folder::new("phonesendlater");
    let (face, stream) = stage_engine(&dir, vec![1, 2]);
    let stop = Arc::new(AtomicBool::new(false));
    let opened = run_sends(face.core.clone(), stop.clone());
    let core = phone_seeing(&dir, &face, &stream);
    core.set_listen(left_right(&stream)).expect("listening");
    // Watched closely from here until the stop: the listening goes on throughout, so it never
    // reads as idle, not even while the send asked for again starts its listen afresh.
    let (watching, idle_seen) = (
        Arc::new(AtomicBool::new(true)),
        Arc::new(AtomicBool::new(false)),
    );
    let watcher = {
        let (core, watching, idle_seen) = (core.clone(), watching.clone(), idle_seen.clone());
        std::thread::spawn(move || {
            while watching.load(Ordering::Relaxed) {
                if core.listen_report().is_none() {
                    eprintln!("IDLE");
                    idle_seen.store(true, Ordering::Relaxed);
                }
                std::thread::sleep(Duration::from_millis(1));
            }
        })
    };
    let first = opened
        .lock()
        .unwrap()
        .opens
        .iter()
        .find(|(_, g, _, _)| *g == Ipv4Addr::LOCALHOST)
        .map(|(id, _, _, _)| *id)
        .expect("a send to the phone");
    // The engine stops opening sends, and ends the one held.
    stop.store(true, Ordering::Relaxed);
    std::thread::sleep(Duration::from_millis(100));
    lock(&face.core).remove_send(5_000, 6_000, first).unwrap();
    let mut second = None;
    until("asked for again", || {
        second = phone_sends(&core, &face)
            .into_iter()
            .find(|id| *id != first);
        second.is_some()
    });
    let second = second.unwrap();
    until("let go of when it did not open", || {
        !phone_sends(&core, &face).contains(&second)
    });
    // The engine opens sends again: the next ask, after a longer wait, is heard.
    let again = Arc::new(AtomicBool::new(false));
    let reopened = run_sends(face.core.clone(), again.clone());
    until("asked for and opened again", || {
        reopened
            .lock()
            .unwrap()
            .opens
            .iter()
            .any(|(id, g, _, _)| *g == Ipv4Addr::LOCALHOST && *id != second)
    });
    // Until the send asked for again is played: the receive has joined its description (its
    // history says so), in place of the first, in the one listen engine (none stopped).
    let history = dir.0.join("phone").join("listen.engine.log");
    until("played from the send asked for again", || {
        std::fs::read_to_string(&history).is_ok_and(|h| {
            h.matches("joining the last known description").count() == 2
                && !h.contains("the engine is stopping")
        }) && core.listen_report().is_some()
    });
    watching.store(false, Ordering::Relaxed);
    watcher.join().unwrap();
    assert!(
        !idle_seen.load(Ordering::Relaxed),
        "read as idle while still listening"
    );
    core.stop();
    until("ended", || sends_to_phone(&core, &face) == 0);
    std::thread::sleep(Duration::from_secs(3));
    assert_eq!(
        sends_to_phone(&core, &face),
        0,
        "not asked for after the stop"
    );
    again.store(true, Ordering::Relaxed);
}

/// A sound output that, when the listen engine lets it go, notes how many sends to a unicast
/// address (sends to a phone) `engine` holds at that moment.
struct Watched {
    inner: TestSink,
    engine: Shared,
    held_at_close: Arc<Mutex<Vec<usize>>>,
}

impl anyway_route::sink::Sink for Watched {
    fn channels(&self) -> usize {
        self.inner.channels()
    }
    fn rate(&self) -> u32 {
        self.inner.rate()
    }
    fn add(
        &mut self,
        config: anyway_stream_audio::FeedConfig,
    ) -> Result<
        (
            anyway_stream_audio::FeedId,
            Arc<anyway_stream_audio::PlayerStats>,
        ),
        anyway_stream_audio::AddError,
    > {
        self.inner.add(config)
    }
    fn remove(&mut self, id: anyway_stream_audio::FeedId) {
        self.inner.remove(id)
    }
    fn remove_unheard(&mut self, id: anyway_stream_audio::FeedId) -> bool {
        self.inner.remove_unheard(id)
    }
    fn collect(&mut self) {
        self.inner.collect()
    }
    fn failed(&self) -> Option<String> {
        self.inner.failed()
    }
    fn feeds(&self) -> usize {
        self.inner.feeds()
    }
}

impl Drop for Watched {
    fn drop(&mut self) {
        let held = lock(&self.engine)
            .patch()
            .sends
            .iter()
            .filter(|s| s.is_unicast())
            .count();
        self.held_at_close.lock().unwrap().push(held);
    }
}

/// A stream patched away from (a new pick on the phone) has its send to the phone, and its
/// keeping, ended before its receive goes: once it has gone, nothing can start it again from
/// the send before. So by the time the listen lets its sound output go, the engine no longer
/// holds that send.
#[test]
fn a_listen_again_ends_the_send_held_before_the_listener_stops() {
    let dir = Folder::new("phonesendorder");
    let (face, stream) = stage_engine(&dir, vec![1, 2]);
    let stop = Arc::new(AtomicBool::new(false));
    let _opened = run_sends(face.core.clone(), stop.clone());
    let held_at_close = Arc::new(Mutex::new(Vec::new()));
    let opens = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let audio: anyway_route_app::listen::OpenAudio = {
        let (engine, held_at_close, opens) =
            (face.core.clone(), held_at_close.clone(), opens.clone());
        Arc::new(move || {
            opens.fetch_add(1, Ordering::SeqCst);
            Ok(Box::new(Watched {
                inner: TestSink::new(2, 48_000),
                engine: engine.clone(),
                held_at_close: held_at_close.clone(),
            }) as _)
        })
    };
    let core = mirroring(phone_with(&dir, audio), &face, &stream);
    core.set_listen(left_right(&stream)).expect("listening");
    until("the sound output is open", || {
        opens.load(Ordering::SeqCst) > 0
    });
    let unicast = |c: &Shared| {
        lock(c)
            .patch()
            .sends
            .iter()
            .filter(|s| s.is_unicast())
            .count()
    };
    assert_eq!(unicast(&face.core), 1);
    // Moved off the stream: nothing patched.
    core.set_listen(ListenPatch::default())
        .expect("listening to nothing");
    let held = held_at_close.lock().unwrap().clone();
    assert_eq!(
        held.first(),
        Some(&0),
        "the send before was still held when the listener stopped: {held:?}"
    );
    core.stop();
    stop.store(true, Ordering::Relaxed);
}

/// A listen cut short (a newer pick on the phone) gives up within a poll, well before the
/// engine's send could time out, and leaves no send behind.
#[test]
fn an_interrupted_listen_gives_up_at_once_and_leaves_no_send() {
    let dir = Folder::new("phonesendcut");
    let (face, stream) = stage_engine(&dir, vec![1]);
    // No send runner: the send to the phone never opens.
    let core = phone_seeing(&dir, &face, &stream);
    let cutter = {
        let core = core.clone();
        std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(500));
            core.interrupt();
        })
    };
    let began = Instant::now();
    let said = core.set_listen(both_ears(&stream, 1));
    cutter.join().unwrap();
    assert!(
        matches!(&said, Err(CoreError::Refused { reason }) if reason.contains("stopped")),
        "{said:?}"
    );
    assert!(
        began.elapsed() < Duration::from_secs(3),
        "{:?}",
        began.elapsed()
    );
    assert!(core.listen_report().is_none());
    until("no send to the phone is left", || {
        sends_to_phone(&core, &face) == 0
    });
}

/// A tap let go on an engine's crossing: the engine then holds the route; again, it does not.
/// Locked, nothing changes.
#[test]
fn act_on_an_engine_crossing_patches_it_and_again_undoes_it() {
    let dir = Folder::new("act");
    let face = Face::serve(&dir, "a.toml", "Desk", Mode::Normal);
    let core = phone(&dir);
    add_live(&core, "127.0.0.1", face.port);
    let id = face.id();
    until("the engine is read", || {
        core.device(id.clone())
            .is_some_and(|d| !d.outputs.is_empty() && !d.sends.is_empty())
    });
    let view = core.route_view();
    let m: serde_json::Value = serde_json::from_str(&view.matrix()).unwrap();
    let row = m["sends"][0]["devices"][0]["groups"][0]["channels"][0]["key"].clone();
    // The engine's first output (the Listen columns are drawn before it).
    let col = col_key(&id, 1);
    let cell = serde_json::json!({ "type": "cell", "row": row, "col": col }).to_string();
    assert_eq!(core.link_word(), "Live");
    core.act("locked".into(), cell.clone()).unwrap();
    assert!(lock(&face.core).patch().subscriptions.is_empty());

    let said = core.act("direct".into(), cell.clone()).unwrap();
    let said: serde_json::Value = serde_json::from_str(&said).unwrap();
    let iso = anyway_route_core::view::isolated;
    let done = format!(
        "{} → {} {} · done",
        iso("Mic"),
        iso("Desk"),
        iso("Speakers L")
    );
    assert_eq!(said["said"], done);
    assert_eq!(said["open"], serde_json::Value::Null);
    let patch = lock(&face.core).patch().clone();
    assert_eq!(patch.subscriptions.len(), 1);
    assert_eq!(
        (
            patch.subscriptions[0].map[0].output,
            patch.subscriptions[0].map[0].channel
        ),
        (1, 1)
    );

    core.act("direct".into(), cell).unwrap();
    assert!(lock(&face.core).patch().subscriptions.is_empty());
}

/// The lock of `core` as a screen draws it now.
fn lock_state(core: &MobileCore) -> serde_json::Value {
    serde_json::from_str(&core.lock().state(&core.route_view())).unwrap()
}

/// What waits for TAKE, or how the last one went.
fn lock_list(core: &MobileCore) -> serde_json::Value {
    lock_state(core);
    serde_json::from_str(&core.lock().list()).unwrap()
}

/// Presses the button as it is drawn; whether it is a TAKE.
fn press_lock(core: &MobileCore) -> bool {
    let word = lock_state(core)["word"].as_str().unwrap().to_string();
    core.lock().press(&word, 0)
}

/// `core` out of Direct into Edit.
fn into_edit(core: &MobileCore) {
    core.lock().hold(0);
    assert_eq!(lock_state(core)["mode"], "locked");
    assert!(!press_lock(core));
    assert_eq!(lock_state(core)["mode"], "edit");
}

/// Presses TAKE once it takes a press, and carries it out.
fn press_take(core: &MobileCore, word: &str) {
    until("TAKE takes a press", || {
        let s = lock_state(core);
        s["word"] == word && s["off"] == false
    });
    assert!(press_lock(core));
}

/// The very first start after an installation stands on Direct, and says what that is, until the
/// lock is touched: over a time in the background, and at a later start. Then it opens Locked, as
/// an app that was there before this rule does.
#[test]
fn the_first_start_of_all_is_in_direct_until_the_lock_is_touched() {
    let dir = Folder::new("firststart");
    let start = || {
        let core = phone_elsewhere(&dir);
        // What the screen does with a lock that has nothing planned, as it opens.
        core.lock().cancel();
        core
    };
    for n in 0..2 {
        let core = start();
        core.set_background(true);
        core.set_background(false);
        assert!(!core.lock().beat());
        let s = lock_state(&core);
        assert_eq!(s["mode"], "direct", "start {n}");
        assert_eq!(s["quiet"], "Each press switches at once", "start {n}");
    }
    let core = start();
    assert!(!press_lock(&core));
    assert_eq!(lock_state(&core)["mode"], "locked");
    // Direct by holding is what it was: it ends in the background, and at the next start.
    core.lock().hold(0);
    core.set_background(true);
    assert_eq!(lock_state(&core)["mode"], "locked");
    core.lock().hold(0);
    drop(core);
    assert_eq!(lock_state(&start())["mode"], "locked");

    // An update: the folder of the app before is there, with nothing in it.
    let old = Folder::new("firstupdate");
    std::fs::create_dir_all(old.0.join("phone")).unwrap();
    assert_eq!(phone_elsewhere(&old).lock().mode(), "locked");
    // Deleted and installed anew.
    std::fs::remove_dir_all(old.0.join("phone")).unwrap();
    assert_eq!(phone_elsewhere(&old).lock().mode(), "direct");
}

/// A slow phone: the lock's first beat comes late, past the time the core takes for a sleep. The
/// untouched Direct of a first start stays Direct; a Direct that was held is locked, as after a
/// sleep.
#[test]
fn a_late_beat_keeps_the_first_starts_direct_and_locks_a_held_one() {
    let (first, held) = (Folder::new("latebeatfirst"), Folder::new("latebeatheld"));
    let (first, held_dir) = (phone_elsewhere(&first), held);
    let held = phone_elsewhere(&held_dir);
    for core in [&first, &held] {
        core.lock().cancel();
    }
    // Touched: out of the first start's Direct, and held into Direct again.
    assert_eq!(held.lock().hold(0), "");
    assert_eq!(held.lock().hold(0), "");
    assert_eq!(lock_state(&held)["mode"], "direct");
    assert!(!first.lock().beat() && !held.lock().beat());
    // Later than SLEPT_MS (5 s).
    std::thread::sleep(Duration::from_millis(5_500));
    assert!(!first.lock().beat());
    assert_eq!(
        lock_state(&first)["mode"],
        "direct",
        "the first start's own"
    );
    assert!(held.lock().beat());
    assert_eq!(lock_state(&held)["mode"], "locked", "held");
}

/// The crossing of the first send channel of engine `from` and output `output` of engine `to`.
fn crossing_from(core: &MobileCore, from: &str, to: &str, output: u16) -> String {
    let m: serde_json::Value = serde_json::from_str(&core.route_view().matrix()).unwrap();
    let devices = m["sends"].as_array().unwrap().iter();
    let mut devices = devices.flat_map(|l| l["devices"].as_array().unwrap());
    let d = devices.find(|d| d["key"] == from).expect("its sends");
    let row = d["groups"][0]["channels"][0]["key"].clone();
    serde_json::json!({ "type": "cell", "row": row, "col": col_key(to, output) }).to_string()
}

/// The crossing of engine `id`'s own first send channel and its output `output`.
fn crossing_of(core: &MobileCore, id: &str, output: u16) -> String {
    crossing_from(core, id, id, output)
}

/// A press in Edit on `cell`: what it did, in words.
fn press_edit(core: &MobileCore, cell: String) -> String {
    let said = core.act("edit".into(), cell);
    let said: serde_json::Value = serde_json::from_str(&said.unwrap()).unwrap();
    said["said"].as_str().unwrap().to_string()
}

/// A press in Edit on [`crossing_of`]: what it did, in words.
fn planned(core: &MobileCore, id: &str, output: u16) -> String {
    press_edit(core, crossing_of(core, id, output))
}

/// `face`, mirrored by `core` with its outputs and its send.
fn mirror_whole(core: &MobileCore, face: &Face) {
    add_live(core, "127.0.0.1", face.port);
    until("the engine is read", || {
        core.device(face.id())
            .is_some_and(|d| !d.outputs.is_empty() && !d.sends.is_empty())
    });
}

/// In Edit presses are planned and nothing changes; TAKE carries out all of it, on every engine,
/// and locks. A press drawn in another mode than the lock is in changes nothing.
#[test]
fn edits_wait_for_take_which_carries_them_all_out_and_locks() {
    let dir = Folder::new("take");
    let a = Face::serve(&dir, "a.toml", "Desk", Mode::Normal);
    let b = Face::serve(&dir, "b.toml", "Booth", Mode::Normal);
    let core = phone(&dir);
    mirror_whole(&core, &a);
    mirror_whole(&core, &b);
    into_edit(&core);
    // Drawn while it was in Direct.
    assert_eq!(
        core.act("direct".into(), crossing_of(&core, &a.id(), 1)),
        Err(CoreError::Refused {
            reason: anyway_route_app::take::TURNED.into()
        })
    );
    assert_eq!(planned(&core, &a.id(), 1), "Mic → Desk Speakers L");
    planned(&core, &a.id(), 2);
    planned(&core, &b.id(), 1);
    // Pressed again it is dropped.
    assert_eq!(
        planned(&core, &a.id(), 2),
        "Mic → Desk Speakers R · dropped"
    );
    let s = lock_state(&core);
    assert_eq!(
        (&s["word"], &s["planned"]),
        (&"Take 2".into(), &true.into())
    );
    assert_eq!(s["marks"].as_array().unwrap().len(), 2);
    assert_eq!(s["marks"][0]["kind"], "coming");
    for f in [&a, &b] {
        assert!(lock(&f.core).patch().subscriptions.is_empty());
    }
    press_take(&core, "Take 2");
    core.take();
    for (f, name) in [(&a, "Desk"), (&b, "Booth")] {
        assert_eq!(played_on(f, 1), [name]);
        assert!(played_on(f, 2).is_empty());
    }
    until("the list says so", || {
        lock_list(&core)["title"] == "2 taken"
    });
    assert_eq!(lock_state(&core)["mode"], "locked");
}

/// A take is one call on each engine, and Undo puts back what it changed, once, and only where
/// nobody has changed it since.
#[test]
fn a_take_is_one_call_and_undo_puts_it_back() {
    let dir = Folder::new("take-undo");
    let a = Face::serve(&dir, "a.toml", "Desk", Mode::Normal);
    let b = Face::serve(&dir, "b.toml", "Booth", Mode::Normal);
    let core = phone(&dir);
    mirror_whole(&core, &a);
    mirror_whole(&core, &b);
    // Both hear what both send.
    for f in [&a, &b] {
        let sends = lock(&f.core).patch().sends.clone();
        for by in [&a, &b] {
            for x in &sends {
                lock(&by.core).found(40_000, 41_000, announced(x));
            }
        }
    }
    let undos = |f: &Face| lock(&f.core).undo_heads().len();
    into_edit(&core);
    let take = |all: &[(&Face, u16)]| {
        for (f, output) in all {
            planned(&core, &f.id(), *output);
        }
        assert_eq!(lock_state(&core)["undo"], false, "while edits wait");
        press_take(&core, &format!("Take {}", all.len()));
        core.take();
        until("it can be undone", || lock_state(&core)["undo"] == true);
    };
    take(&[(&a, 1), (&a, 2), (&b, 1)]);
    assert_eq!((undos(&a), undos(&b)), (1, 1), "one for each engine");
    assert_eq!(core.undo(), "Undone");
    for (f, output) in [(&a, 1), (&a, 2), (&b, 1)] {
        assert!(played_on(f, output).is_empty());
    }
    assert_eq!(lock_state(&core)["undo"], false);
    assert_eq!(core.undo(), "Not undone");
    // Somebody else's change stays.
    until("the undone take is seen", || {
        !crossing_of(&core, &a.id(), 1).is_empty() && lock_state(&core)["mode"] == "locked"
    });
    // (The lock takes no press right after a take.)
    until("Edit", || {
        std::thread::sleep(Duration::from_millis(300));
        lock_state(&core)["mode"] == "edit" || press_lock(&core)
    });
    take(&[(&a, 1), (&b, 1)]);
    lock(&a.core)
        .add(5_000, 6_000, other_stream(77, 1))
        .unwrap();
    assert_eq!(core.undo(), "Undone · 1 changed since");
    assert_eq!(played_on(&a, 1), ["Other"]);
    assert!(played_on(&b, 1).is_empty());
}

/// The saved sets, from two engines: saved on both, recalled in Edit and taken, deleted and put
/// back, as a file and from it, and an engine that comes later is given them.
#[test]
fn sets_are_saved_on_every_engine_recalled_and_put_back() {
    use anyway_control_face::numbers::set_flags;
    let dir = Folder::new("sets");
    let a = Face::serve(&dir, "a.toml", "Desk", Mode::Normal);
    let b = Face::serve(&dir, "b.toml", "Booth", Mode::Normal);
    let core = phone(&dir);
    mirror_whole(&core, &a);
    let json = |s: String| -> serde_json::Value { serde_json::from_str(&s).unwrap() };
    let list = || json(core.sets("list", "{}"));
    let kept = |f: &Face| -> Vec<String> {
        let heads = lock(&f.core).set_heads().1;
        let live = heads
            .into_iter()
            .filter(|h| h.flags & (set_flags::DELETED | set_flags::UNDO) == 0);
        live.map(|h| h.name).collect()
    };
    core.read_sets();
    assert_eq!(list()["kept"], serde_json::json!(["Desk"]));
    let save = |name: &str| {
        let arg = serde_json::json!({ "name": name, "scope": "", "by": "Test phone" });
        json(core.change_sets("save", &arg.to_string()))
    };
    // As it opens it is in Direct; Locked, nothing is changed.
    core.lock().hold(0);
    assert_eq!(save("Show")["error"], "Locked: unlock to edit");
    assert!(!press_lock(&core));
    planned(&core, &a.id(), 1);
    press_take(&core, "Take 1");
    core.take();
    assert_eq!(played_on(&a, 1), ["Desk"]);
    until("Edit", || {
        std::thread::sleep(Duration::from_millis(300));
        lock_state(&core)["mode"] == "edit" || press_lock(&core)
    });
    until("the route is seen", || {
        json(core.sets("making", r#"{"name":"Show","scope":""}"#))["on"] == 1
    });
    let said = save(" Show ");
    assert_eq!(said["said"], "Show saved", "{said}");
    let arg = |more: &str| format!(r#"{{"id":"{}"{more}}}"#, said["id"].as_str().unwrap());
    assert_eq!(kept(&a), ["Show"]);
    assert_eq!(list()["rows"][0][4], true, "it is what plays now");
    // The same name again is asked about.
    assert_eq!(save("Show")["ask"], "Replace Show?");
    // One that comes later is given it.
    mirror_whole(&core, &b);
    until("both keep it", || {
        core.read_sets();
        kept(&b) == ["Show"]
    });
    assert_eq!(list()["kept"], serde_json::json!(["Booth", "Desk"]));
    // Another plays by now: recalled and taken, it is as it was.
    planned(&core, &a.id(), 1);
    press_take(&core, "Take 1");
    core.take();
    assert!(played_on(&a, 1).is_empty());
    until("it differs", || list()["rows"][0][3] == "1 differs");
    until("Edit", || {
        std::thread::sleep(Duration::from_millis(300));
        lock_state(&core)["mode"] == "edit" || press_lock(&core)
    });
    assert_eq!(json(core.sets("recall", &arg("")))["planned"], 1);
    press_take(&core, "Take 1");
    core.take();
    assert_eq!(played_on(&a, 1), ["Desk"]);
    until("Edit", || {
        std::thread::sleep(Duration::from_millis(300));
        lock_state(&core)["mode"] == "edit" || press_lock(&core)
    });
    // Deleted, put back; and from a file.
    let file = core.sets_file();
    let change = |what: &str, arg: &str| json(core.change_sets(what, arg))["said"].clone();
    assert_eq!(change("delete", &arg("")), "Show deleted");
    assert!(kept(&a).is_empty() && kept(&b).is_empty());
    assert_eq!(list()["undo"], "Show");
    assert_eq!(change("undo", "{}"), "Show restored");
    assert_eq!(
        (kept(&a), kept(&b)),
        (vec!["Show".into()], vec!["Show".into()])
    );
    change("delete", &arg(""));
    assert!(!core.open_sets(b"no sets"));
    assert!(core.open_sets(&file));
    assert_eq!(json(core.sets("loading", "{}"))["new"], 1);
    assert_eq!(change("load", "{}"), "Sets loaded");
    assert_eq!(
        (kept(&a), kept(&b)),
        (vec!["Show".into()], vec!["Show".into()])
    );
}

/// The screen reads the sets at each change: read again with nothing new, they are no change, or it
/// would read them without end.
#[test]
fn sets_read_again_with_nothing_new_are_no_change() {
    struct Told(Arc<AtomicUsize>);
    impl anyway_route_app::CoreObserver for Told {
        fn core_changed(&self) {
            self.0.fetch_add(1, Ordering::Relaxed);
        }
    }
    let dir = Folder::new("sets-again");
    let face = Face::serve(&dir, "a.toml", "Desk", Mode::Normal);
    let core = phone(&dir);
    mirror_whole(&core, &face);
    core.read_sets();
    let told = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    core.set_observer(Some(Box::new(Told(told.clone()))));
    // Quiet for half a second, however often they are read meanwhile.
    until("nothing is told", || {
        let before = told.load(Ordering::Relaxed);
        for _ in 0..10 {
            core.read_sets();
            std::thread::sleep(Duration::from_millis(50));
        }
        told.load(Ordering::Relaxed) == before
    });
    core.set_observer(None);
}

/// What somebody else changed since it was planned is not taken, and the rest is.
#[test]
fn what_changed_since_it_was_planned_is_not_taken() {
    let dir = Folder::new("take-since");
    let face = Face::serve(&dir, "a.toml", "Desk", Mode::Normal);
    let core = phone(&dir);
    mirror_whole(&core, &face);
    into_edit(&core);
    planned(&core, &face.id(), 1);
    planned(&core, &face.id(), 2);
    lock(&face.core)
        .add(5_000, 6_000, other_stream(77, 1))
        .unwrap();
    until("it is said", || {
        lock_state(&core)["bad"] == "Desk Speakers L changed since"
    });
    let s = lock_state(&core);
    let mut marks = s["marks"].as_array().unwrap().iter();
    assert!(marks.any(|m| m["kind"] == "refused"), "{s}");
    press_take(&core, "Take 1");
    core.take();
    assert_eq!(played_on(&face, 1), ["Other"]);
    assert_eq!(played_on(&face, 2), ["Desk"]);
    until("the list says so", || {
        lock_list(&core)["title"] == "1 of 2 taken"
    });
    assert_eq!(lock_state(&core)["failed"], true);
    assert_eq!(lock_list(&core)["again"], "Plan again");
}

/// An engine that gives no answer to the question before its part: nothing is sent, then or
/// later, and the list says so; the other engine's part is taken all the same.
#[test]
fn an_engine_that_does_not_answer_a_take_holds_no_other_and_makes_nothing_later() {
    let dir = Folder::new("take-silent");
    let (face, way, core, id) = Way::mirrored(&dir);
    let other = Face::serve(&dir, "b.toml", "Booth", Mode::Normal);
    mirror_whole(&core, &other);
    into_edit(&core);
    planned(&core, &id, 1);
    planned(&core, &other.id(), 1);
    press_take(&core, "Take 2");
    way.cut_after(Some(0));
    core.take();
    way.cut_after(None);
    assert_eq!(played_on(&other, 1), ["Booth"]);
    std::thread::sleep(Duration::from_secs(2));
    assert!(played_on(&face, 1).is_empty(), "made later");
    let l = lock_list(&core);
    let mut steps = l["steps"].as_array().unwrap().iter();
    let not = steps.find(|s| s["mark"] == "refused").unwrap();
    assert_eq!(not["red"], "No response from Slow (127.0.0.1)", "{l}");
    assert_eq!(l["sub"], "1 of 2 changes failed");
}

/// An engine that receives in a take and sends to another one of the same take: its own write, still
/// under way (its way is shorter, its disk slow), does not leave the other's part out.
#[test]
fn a_take_onto_a_sender_and_its_receiver_leaves_no_part_out() {
    for (n, crosswise) in [true, false, true, false].into_iter().enumerate() {
        let dir = Folder::new(&format!("take-across-{n}"));
        let near = Face::serve(&dir, "a.toml", "Stagebox", Mode::Normal);
        let far = Face::serve(&dir, "b.toml", "Console", Mode::Normal);
        let core = phone(&dir);
        let ways = [Way::to(near.port), Way::to(far.port)];
        let ids = ways.each_ref().map(|way| {
            add_live(&core, "127.0.0.1", way.port);
            let id = format!("127.0.0.1:{}", way.port);
            until("the engine is read", || {
                core.device(id.clone())
                    .is_some_and(|d| !d.outputs.is_empty() && !d.sends.is_empty())
            });
            id
        });
        let [a, b] = &ids;
        into_edit(&core);
        let from = if crosswise { b } else { a };
        press_edit(&core, crossing_from(&core, from, a, 1));
        press_edit(&core, crossing_from(&core, a, b, 1));
        for (way, ms) in ways.iter().zip([4, 12]) {
            way.there_and_back(ms);
            way.disk.store(50, Ordering::Relaxed);
        }
        press_take(&core, "Take 2");
        core.take();
        let l = lock_list(&core);
        assert_eq!(l["title"], "2 taken", "crosswise {crosswise}: {l}");
        let sent = if crosswise { "Console" } else { "Stagebox" };
        assert_eq!(played_on(&near, 1), [sent]);
        assert_eq!(played_on(&far, 1), ["Stagebox"]);
    }
}

/// Two entries of one device ID (a copied card): each is planned, stays planned and is taken, on
/// itself, as what it is; also when the other one goes.
#[test]
fn of_two_with_one_device_id_each_is_taken() {
    let dir = Folder::new("take-twins");
    let faces = ["Desk", "One", "Two"]
        .map(|name| Face::serve(&dir, &format!("{name}.toml"), name, Mode::Normal));
    let [desk, one, two] = &faces;
    for f in [one, two] {
        let aid = [0x77; 16];
        let twin = anyway_route_core::core::Identity { aid, caps: 0 };
        lock(&f.core).set_identity(twin);
    }
    let core = phone(&dir);
    for f in &faces {
        mirror_whole(&core, f);
    }
    into_edit(&core);
    for f in [one, two] {
        press_edit(&core, crossing_from(&core, &desk.id(), &f.id(), 1));
    }
    // And as those that send.
    press_edit(&core, crossing_from(&core, &one.id(), &desk.id(), 1));
    press_edit(&core, crossing_from(&core, &two.id(), &desk.id(), 2));
    press_take(&core, "Take 4");
    core.take();
    let l = lock_list(&core);
    assert_eq!(l["title"], "4 taken", "{l}");
    for f in [one, two] {
        assert_eq!(played_on(f, 1), ["Desk"]);
    }
    assert_eq!(played_on(desk, 1), ["One"]);
    assert_eq!(played_on(desk, 2), ["Two"]);

    // The second's plan stands when the first goes.
    until("it is unlocked again", || {
        lock_state(&core)["mode"] == "edit" || press_lock(&core)
    });
    let id = two.id();
    press_edit(&core, crossing_from(&core, &desk.id(), &id, 2));
    let [_desk, one, two] = faces;
    let gone = one.id();
    one.gone();
    until("the first is gone", || {
        !core.devices().iter().any(|d| d.id == gone && d.reachable)
    });
    press_take(&core, "Take 1");
    core.take();
    assert_eq!(played_on(&two, 2), ["Desk"]);
}

/// The system closes the app: what was planned is there at the next start, and nothing of it is
/// done by itself; so is what became of a take, until it was looked at.
#[test]
fn a_plan_and_what_became_of_a_take_are_kept_when_the_app_is_closed() {
    let dir = Folder::new("take-kept");
    let face = Face::serve(&dir, "a.toml", "Desk", Mode::Normal);
    let read = |core: &MobileCore| {
        until("the engine is read", || {
            core.device(face.id())
                .is_some_and(|d| d.row.reachable && !d.sends.is_empty())
        });
    };
    let core = phone(&dir);
    mirror_whole(&core, &face);
    into_edit(&core);
    planned(&core, &face.id(), 1);
    // Killed: nothing of it is told to the app.
    until("it is kept as soon as it is planned", || {
        phone_elsewhere(&dir).lock().mode() == "edit"
    });
    drop(core);

    let core = phone_elsewhere(&dir);
    read(&core);
    assert!(played_on(&face, 1).is_empty());
    assert_eq!(lock_list(&core)["title"], "1 planned");
    press_take(&core, "Take 1");
    // Closed after the press, before anything was sent.
    drop(core);

    let core = phone_elsewhere(&dir);
    read(&core);
    let s = lock_state(&core);
    assert_eq!(
        (&s["mode"], &s["failed"]),
        (&"locked".into(), &true.into()),
        "{s}"
    );
    let l = lock_list(&core);
    assert_eq!(l["steps"][0]["after"], "Current: off", "{l}");
    assert!(played_on(&face, 1).is_empty());
    core.lock().again(&core.route_view());
    press_take(&core, "Take 1");
    core.take();
    assert_eq!(played_on(&face, 1), ["Desk"]);
    assert_eq!(lock_list(&core)["title"], "1 taken");
    drop(core);

    // All taken, or cancelled: nothing is kept, and it opens locked.
    let core = phone_elsewhere(&dir);
    read(&core);
    assert_eq!(lock_state(&core)["mode"], "locked");
    press_lock(&core);
    planned(&core, &face.id(), 2);
    core.lock().cancel();
    drop(core);
    assert_eq!(phone_elsewhere(&dir).lock().mode(), "locked");
}

/// An engine that was silent at a take and answers again, on the same connection: the list says
/// what it plays, and not before.
#[test]
fn what_an_engine_silent_at_the_take_plays_is_said_once_it_answers_again() {
    let dir = Folder::new("take-back");
    let (_face, way, core, id) = Way::mirrored(&dir);
    into_edit(&core);
    planned(&core, &id, 1);
    press_take(&core, "Take 1");
    way.hangs(true);
    core.take();
    let step = || lock_list(&core)["steps"][0].clone();
    assert_eq!(step()["red"], "No response from Slow (127.0.0.1)");
    std::thread::sleep(Duration::from_secs(1));
    assert_eq!(step()["after"], "Current route not confirmed.");
    way.hangs(false);
    until("it is said what it plays", || {
        step()["after"] == "Current: off"
    });
    assert_eq!(step()["red"], "No response from Slow (127.0.0.1)");
    assert!(way.none_ended());
}

/// `face` hears a stream "Desk" at 239.69.9.`n` from 198.51.100.`n`.
fn hears_desk(face: &Face, n: u8) {
    let host = Ipv4Addr::new(198, 51, 100, n);
    let stream = SeenStream {
        name: "Desk".into(),
        origin: host,
        session_id: n.into(),
        host: host.into(),
        destination: Ipv4Addr::new(239, 69, 9, n),
        port: 5004,
        channels: 2,
        encoding: "L24",
        sample_rate: 48_000,
        packet_time_us: 1_000,
    };
    lock(&face.core).seen_announced(1_000, &format!("sap desk {n}"), vec![stream]);
}

/// Two devices each send a stream "Desk". The one picked is asked for by its address, in Direct
/// and by a take; an engine that hears only the other cannot tell them apart, and that is said.
#[test]
fn of_two_sends_of_one_name_the_picked_one_is_asked_for() {
    for by_take in [false, true] {
        let dir = Folder::new(&format!("namesake-{by_take}"));
        let knows = Face::serve(&dir, "a.toml", "Booth", Mode::Normal);
        let amp = Face::serve(&dir, "b.toml", "Amp", Mode::Normal);
        let core = phone(&dir);
        mirror_whole(&core, &knows);
        mirror_whole(&core, &amp);
        hears_desk(&knows, 1);
        hears_desk(&knows, 2);
        hears_desk(&amp, 1);
        if by_take {
            into_edit(&core);
        }
        let row = row_key("Desk", "239.69.9.2:5004", 1);
        let col = col_key(&amp.id(), 1);
        let cell = serde_json::json!({ "type": "cell", "row": row, "col": col }).to_string();
        let press = || {
            let mode = if by_take { "edit" } else { "direct" };
            format!("{:?}", core.act(mode.into(), cell.clone()))
        };
        until("it is refused", || {
            press().contains("cannot tell them apart")
        });
        assert!(played_on(&amp, 1).is_empty());
        hears_desk(&amp, 2);
        until("it is planned", || {
            let said = press();
            said.starts_with("Ok") && !said.contains("cannot tell")
        });
        if by_take {
            press_take(&core, "Take 1");
            core.take();
        }
        let patch = lock(&amp.core).patch().clone();
        assert_eq!(patch.subscriptions.len(), 1);
        let sdp = patch.subscriptions[0].paths[0].sdp.clone();
        assert!(sdp.is_some_and(|s| s.contains("239.69.9.2")), "{patch:?}");
    }
}

/// A tap that wants a state gives that state: asked twice to connect, the route stays on; asked
/// twice to disconnect, it stays off.
#[test]
fn act_to_a_state_twice_leaves_it_in_that_state() {
    let dir = Folder::new("act-to");
    let face = Face::serve(&dir, "a.toml", "Desk", Mode::Normal);
    let core = phone(&dir);
    add_live(&core, "127.0.0.1", face.port);
    let id = face.id();
    until("the engine is read", || {
        core.device(id.clone())
            .is_some_and(|d| !d.outputs.is_empty() && !d.sends.is_empty())
    });
    let cell = first_crossing(&core, &id, 1);
    for _ in 0..2 {
        core.act_to("direct".into(), cell.clone(), true).unwrap();
        assert_eq!(lock(&face.core).patch().subscriptions.len(), 1);
    }
    for _ in 0..2 {
        core.act_to("direct".into(), cell.clone(), false).unwrap();
        assert!(lock(&face.core).patch().subscriptions.is_empty());
    }
}

/// A name the core's rule refuses never reaches the engine: the page's words.
#[test]
fn a_name_is_refused_by_the_cores_rule() {
    let dir = Folder::new("names");
    let face = Face::serve(&dir, "a.toml", "Desk", Mode::Normal);
    let core = phone(&dir);
    add_live(&core, "127.0.0.1", face.port);
    let id = face.id();
    until("the engine is read", || {
        core.devices().iter().any(|r| r.id == id && r.reachable)
    });
    let refused = |why: &str| Err(CoreError::Refused { reason: why.into() });
    assert_eq!(
        core.set_name(id.clone(), "  ".into()),
        refused("a name cannot be empty")
    );
    assert_eq!(
        core.set_port_name(id.clone(), true, 1, "Main\tL".into()),
        refused("a name cannot hold a control character")
    );
    assert_eq!(
        core.set_name(id.clone(), "a".repeat(256)),
        refused("a name holds at most 255 bytes")
    );
    assert_eq!(lock(&face.core).patch().name, "Desk");
}

/// A stream on loopback announced by SAP that no engine knows of: its matrix row is there only
/// while an ear plays it.
struct Unknown {
    stop: Arc<AtomicBool>,
    thread: Option<std::thread::JoinHandle<()>>,
    stream: StreamInfo,
}

impl Unknown {
    fn start(interface: Ipv4Addr) -> Unknown {
        let mut config = SendConfig::new("Ear only", 2);
        config.destination = Some(Ipv4Addr::new(239, 69, 252, 91));
        config.port = 5243;
        let model = ClockModel::fixed(net::local_now_ns(), net::system_tai_ns());
        let stop = Arc::new(AtomicBool::new(false));
        let stopping = stop.clone();
        let (tx, rx) = std::sync::mpsc::channel();
        let thread = std::thread::spawn(move || {
            let mut session =
                SendSession::open(interface, config, None, model).expect("the sender opens");
            tx.send(session.stream().clone()).unwrap();
            let mut tone = Tone::new(1000.0, -20.0, 48_000, 2);
            while !stopping.load(Ordering::Relaxed) {
                session.send_next(&mut tone);
            }
        });
        Unknown {
            stop,
            thread: Some(thread),
            stream: rx.recv().expect("the sender started"),
        }
    }
}

impl Drop for Unknown {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

/// A crossing on screen only because an ear plays its stream patches an engine all the same.
#[test]
fn act_patches_an_engine_from_a_row_only_an_ear_provides() {
    let Some(interface) = discover::loopback() else {
        return;
    };
    let dir = Folder::new("earonly");
    let face = Face::serve(&dir, "a.toml", "Desk", Mode::Normal);
    let core = MobileCore::with_options(
        CoreConfig {
            state_dir: dir.0.join("phone").to_string_lossy().into_owned(),
            interface: None,
            multicast: true,
            sap: true,
            loopback_only: false,
        },
        Options {
            interface: Some(interface),
            audio: Arc::new(|| Ok(Box::new(TestSink::new(2, 48_000)) as _)),
            sap: true,
            pair_loopback: true,
        },
    );
    add_live(&core, "127.0.0.1", face.port);
    let id = face.id();
    until("the engine is read", || {
        core.device(id.clone())
            .is_some_and(|d| !d.outputs.is_empty())
    });
    let sender = Unknown::start(interface);
    let stream = key_of(&sender.stream);
    until("the stream is heard", || {
        core.streams().iter().any(|s| s.id == stream)
    });
    core.set_listen(ListenPatch {
        left: None,
        right: Some(ListenSource {
            stream: stream.clone(),
            channel: 1,
        }),
    })
    .expect("listening");

    let destination = format!("{}:{}", sender.stream.destination, sender.stream.port);
    let row = row_key("Ear only", &destination, 1);
    let cell = serde_json::json!({ "type": "cell", "row": row, "col": col_key(&id, 1) });
    // Its first start: in Direct.
    core.act("direct".into(), cell.to_string()).unwrap();
    let patch = lock(&face.core).patch().clone();
    assert_eq!(patch.subscriptions.len(), 1);
    assert_eq!(patch.subscriptions[0].name, "Ear only");
    core.stop();
}

/// A second ear tapped while the first is still starting keeps the first.
#[test]
fn two_listen_taps_overlapping_leave_both_ears_set() {
    let dir = Folder::new("twotaps");
    let (face, stream) = stage_engine(&dir, vec![1, 2]);
    let core = phone_seeing(&dir, &face, &stream);
    let (destination, name) = stream.split_once('|').unwrap();
    let tap = |ear: Ear, channel: u16| {
        let cell = serde_json::json!({
            "type": "cell",
            "row": row_key(name, destination, channel),
            "col": col_key(LISTEN_DEVICE, ear.output()),
        })
        .to_string();
        let core = core.clone();
        std::thread::spawn(move || core.act("direct".into(), cell))
    };
    // No send runner yet: the first tap stays starting.
    let left = tap(Ear::Left, 1);
    until("the first tap has asked for its send", || {
        sends_to_phone(&core, &face) == 1
    });
    let right = tap(Ear::Right, 2);
    std::thread::sleep(Duration::from_millis(500));
    assert!(!left.is_finished(), "the first tap is still starting");
    let stop = Arc::new(AtomicBool::new(false));
    let _opened = run_sends(face.core.clone(), stop.clone());
    left.join().unwrap().expect("Listen L");
    right.join().unwrap().expect("Listen R");
    assert_eq!(core.listen_patch(), left_right(&stream));
    core.stop();
    stop.store(true, Ordering::Relaxed);
}

/// The owner, 2026-12-28: "Tapping lock does switch it to say edit, but work like direct." In Edit
/// no press of the matrix reaches a device before TAKE: not one on an engine's output, and not one
/// on "This phone", which asks an engine for a send to it. Watched on the wire.
#[test]
fn in_edit_nothing_reaches_a_device_before_take() {
    let dir = Folder::new("editwire");
    let (face, stream) = stage_engine(&dir, vec![1, 2]);
    let way = Way::to(face.port);
    let core = phone(&dir);
    // Only found, a moment ago: nobody has added it.
    core.found_nearby("127.0.0.1".into(), way.port, "Desk".into());
    let id = format!("127.0.0.1:{}", way.port);
    until("the stream and its send are mirrored", || {
        core.streams().iter().any(|s| s.id == stream)
            && core
                .device(id.clone())
                .is_some_and(|d| !d.outputs.is_empty() && !d.sends.is_empty())
    });
    let (destination, name) = stream.split_once('|').unwrap();
    let cell = |col: String, channel: u16| {
        let row = row_key(name, destination, channel);
        serde_json::json!({ "type": "cell", "row": row, "col": col }).to_string()
    };
    let ear = |ear: Ear, channel: u16| cell(col_key(LISTEN_DEVICE, ear.output()), channel);
    into_edit(&core);
    let before = way.changed();
    let presses = [
        // An engine's output: planned, dropped, planned.
        (cell(col_key(&id, 1), 1), None, "Take 1"),
        (cell(col_key(&id, 1), 1), None, "Edit"),
        (cell(col_key(&id, 1), 1), Some(true), "Take 1"),
        // The phone's ears: the same.
        (ear(Ear::Left, 1), None, "Take 2"),
        (ear(Ear::Right, 2), Some(true), "Take 3"),
        (ear(Ear::Right, 2), None, "Take 2"),
        // Another source for the same ear is planned in the place of the first.
        (ear(Ear::Left, 2), None, "Take 2"),
    ];
    for (n, (cell, on, word)) in presses.into_iter().enumerate() {
        let said = match on {
            Some(on) => core.act_to("edit".into(), cell, on),
            None => core.act("edit".into(), cell),
        };
        std::thread::sleep(Duration::from_millis(300));
        assert_eq!(
            way.changed(),
            before,
            "press {n} reached the engine: {said:?}"
        );
        assert_eq!(core.listen_patch(), ListenPatch::default(), "press {n}");
        assert_eq!(lock_state(&core)["word"], word, "press {n}: {said:?}");
    }
    // Direct is not to be had while they wait, and the time does not lock them away.
    assert_eq!(core.lock().hold(0), "2 wait: TAKE or CANCEL first");
    assert!(!core.lock().beat());
    let list = lock_list(&core);
    assert_eq!(list["title"], "2 planned");
    assert_eq!(list["steps"][1]["heading"], "This phone");
    let marks = lock_state(&core)["marks"].as_array().unwrap().len();
    assert_eq!((marks, way.changed()), (2, before));

    // No send to the phone is there before TAKE, and one is after.
    let stop = Arc::new(AtomicBool::new(false));
    let _opened = run_sends(face.core.clone(), stop.clone());
    let to_phone = || {
        let sends = core.device(id.clone()).map_or(Vec::new(), |d| d.sends);
        sends.iter().any(|s| s.send_name.contains("(phone"))
    };
    std::thread::sleep(Duration::from_millis(500));
    assert!(!to_phone() && way.changed() == before);
    // TAKE: both at once. The app sets the ears, for it has the audio session.
    press_take(&core, "Take 2");
    core.take();
    assert!(way.changed() > before);
    assert_eq!(played_on(&face, 1), ["Stage"]);
    assert!(!to_phone());
    take_ears(&core).unwrap();
    until("the send to the phone is seen", to_phone);
    assert_eq!(core.listen_patch().left.map(|s| s.channel), Some(2));
    assert_eq!(core.listen_patch().right, None);
    assert_eq!(core.lock().ears_taken(), "[]", "given once");
    assert_eq!(lock_state(&core)["mode"], "locked");
    core.stop();
    stop.store(true, Ordering::Relaxed);
}

/// What the app does with the ears of a TAKE, once it has the audio session.
fn take_ears(core: &MobileCore) -> Result<(), CoreError> {
    let ears: serde_json::Value = serde_json::from_str(&core.lock().ears_taken()).unwrap();
    let ears = ears.as_array().unwrap();
    let patch = ears.iter().fold(core.listen_patch(), |patch, e| {
        let ear = serde_json::from_value(e["ear"].clone()).unwrap();
        let source = serde_json::from_value(e["source"].clone()).unwrap();
        patch.want(ear, source, e["on"].as_bool().unwrap())
    });
    core.set_listen(patch)
}

/// The owner's way, 2026-12-28, whole. The first start is in Direct: an engine is found, one press on
/// "This phone", and it is heard. The lock, Edit: an engine's output and the other ear are planned, and
/// nothing changes; TAKE 2 does both. The device's page takes a name and a location. After a restart the
/// app is locked and all is as it was left.
#[test]
fn the_owners_way_from_a_first_start_to_a_restart() {
    let dir = Folder::new("ownersway");
    let (face, stream) = stage_engine(&dir, vec![1, 2]);
    let stop = Arc::new(AtomicBool::new(false));
    let _opened = run_sends(face.core.clone(), stop.clone());
    let core = phone_elsewhere(&dir);
    assert_eq!(lock_state(&core)["mode"], "direct", "the first start");
    drop(core);
    let core = phone(&dir);
    assert_eq!(lock_state(&core)["mode"], "direct", "nobody touched it");
    let id = face.id();
    let found = |core: &MobileCore, name: &str| {
        core.found_nearby("127.0.0.1".into(), face.port, name.into());
        until("the engine and its stream are read", || {
            read_whole(core, &face, name) && core.streams().iter().any(|s| s.id == stream)
        });
    };
    found(&core, "Desk");
    let (destination, name) = stream.split_once('|').unwrap();
    let cell = |col: String, channel: u16| {
        let row = row_key(name, destination, channel);
        serde_json::json!({ "type": "cell", "row": row, "col": col }).to_string()
    };
    let ear = |ear: Ear, channel: u16| cell(col_key(LISTEN_DEVICE, ear.output()), channel);

    // One press, and it is heard.
    pressed(&core, "direct", &ear(Ear::Left, 1));
    assert_eq!(core.listen_patch().left.map(|s| s.channel), Some(1));

    assert!(!press_lock(&core));
    assert_eq!(lock_state(&core)["mode"], "locked");
    assert!(!press_lock(&core));
    assert_eq!(lock_state(&core)["mode"], "edit");
    pressed(&core, "edit", &cell(col_key(&id, 1), 1));
    pressed(&core, "edit", &ear(Ear::Right, 2));
    assert!(played_on(&face, 1).is_empty() && core.listen_patch().right.is_none());
    press_take(&core, "Take 2");
    core.take();
    take_ears(&core).unwrap();
    assert_eq!(played_on(&face, 1), ["Stage"]);
    assert_eq!(core.listen_patch(), left_right(&stream));
    assert_eq!(lock_state(&core)["mode"], "locked");

    let page = |k: &str| {
        let s: serde_json::Value = serde_json::from_str(&core.lock().page_state()).unwrap();
        s[k].clone()
    };
    core.lock().page_opened();
    assert_eq!(page("word"), "Locked");
    core.lock().page_press("Locked");
    assert_eq!(page("open"), true);
    assert_eq!(core.set_name(id.clone(), "Booth".into()), Ok(()));
    assert_eq!(core.set_location(id.clone(), "Stage left".into()), Ok(()));
    core.lock().page_left();
    core.stop();
    drop(core);

    let core = phone_elsewhere(&dir);
    assert_eq!(lock_state(&core)["mode"], "locked");
    drop(core);
    let core = phone(&dir);
    found(&core, "Booth");
    assert_eq!(played_on(&face, 1), ["Stage"]);
    stop.store(true, Ordering::Relaxed);
}

/// An ear planned and not taken is there at the next start, as an engine's output is. TAKE waits
/// until its stream is read, and then it is heard; cancelled, it is gone for good.
#[test]
fn an_ear_that_waits_for_take_is_there_at_the_next_start() {
    let dir = Folder::new("earkept");
    let (face, stream) = stage_engine(&dir, vec![1, 2]);
    let stop = Arc::new(AtomicBool::new(false));
    let _opened = run_sends(face.core.clone(), stop.clone());
    let core = phone_seeing(&dir, &face, &stream);
    into_edit(&core);
    let (destination, name) = stream.split_once('|').unwrap();
    let cell = |col: String| {
        let row = row_key(name, destination, 2);
        serde_json::json!({ "type": "cell", "row": row, "col": col }).to_string()
    };
    core.act("edit".into(), cell(col_key(LISTEN_DEVICE, 2)))
        .unwrap();
    core.act("edit".into(), cell(col_key(&face.id(), 1)))
        .unwrap();
    let list = lock_list(&core);
    assert_eq!(list["title"], "2 planned");
    drop(core);
    // As after a loss of all that was seen: the stream is not known yet.
    let _ = std::fs::remove_file(dir.0.join("phone").join("streams-last.tsv"));

    let core = phone_elsewhere(&dir);
    let s = lock_state(&core);
    assert_eq!((&s["word"], &s["off"]), (&"Take 2".into(), &true.into()));
    assert_eq!(s["bad"], "Stage is being read");
    assert!(!press_lock(&core), "not read yet: nothing is taken");
    core.found_nearby("127.0.0.1".into(), face.port, "Desk".into());
    drop(core);
    let core = phone_seen_again(&dir, &face, &stream);
    assert_eq!(lock_list(&core)["steps"], list["steps"]);
    assert_eq!(core.listen_patch(), ListenPatch::default());
    assert!(played_on(&face, 1).is_empty());
    press_take(&core, "Take 2");
    core.take();
    take_ears(&core).unwrap();
    assert_eq!(core.listen_patch().right.map(|s| s.channel), Some(2));
    assert_eq!(played_on(&face, 1), ["Stage"]);
    core.stop();
    // The button takes no press for a moment after a take.
    until("the lock opens", || {
        assert!(!press_lock(&core));
        lock_state(&core)["mode"] == "edit"
    });
    core.act("edit".into(), cell(col_key(LISTEN_DEVICE, 1)))
        .unwrap();
    assert_eq!(core.lock().cancel(), "1 cancelled");
    drop(core);
    assert_eq!(phone_elsewhere(&dir).lock().mode(), "locked");
    stop.store(true, Ordering::Relaxed);
}

/// A phone started again with a plan: [`phone`] would press its lock.
fn phone_seen_again(dir: &Folder, face: &Face, stream: &str) -> Arc<MobileCore> {
    let core = MobileCore::with_options(
        CoreConfig {
            state_dir: dir.0.join("phone").to_string_lossy().into_owned(),
            interface: None,
            multicast: true,
            sap: true,
            loopback_only: false,
        },
        Options {
            interface: Some(Ipv4Addr::LOCALHOST),
            audio: Arc::new(|| Ok(Box::new(TestSink::new(2, 48_000)) as _)),
            sap: false,
            pair_loopback: true,
        },
    );
    mirroring(core, face, stream)
}

/// The routing page's edits over a bare control client (what the phone's device pages call).
struct Editing {
    control: Control,
    id: String,
    _runtime: tokio::runtime::Runtime,
}

impl Drop for Editing {
    fn drop(&mut self) {
        self.control.shutdown();
    }
}

fn editing(face: &Face) -> Editing {
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(1)
        .enable_all()
        .build()
        .unwrap();
    let control = Control::new(runtime.handle().clone(), Arc::new(|| {}));
    control.add_address("127.0.0.1", face.port);
    let id = face.id();
    until("the engine is read", || {
        control
            .snapshot()
            .iter()
            .any(|d| d.id == id && d.reachable && d.ports.is_some())
    });
    Editing {
        control,
        id,
        _runtime: runtime,
    }
}

impl Editing {
    fn device(&self) -> Device {
        let devices = self.control.snapshot();
        devices.into_iter().find(|d| d.id == self.id).unwrap()
    }

    /// The names of the outputs (true) or inputs, as the mirror holds them.
    fn ports(&self, output: bool) -> Vec<String> {
        let direction = if output {
            OcaIODirection::Output
        } else {
            OcaIODirection::Input
        };
        let ports = self.device().ports.unwrap();
        ports
            .into_iter()
            .filter(|p| p.id.direction == direction)
            .map(|p| p.role)
            .collect()
    }
}

#[test]
fn a_location_is_set_and_read_back() {
    let dir = Folder::new("location");
    let face = Face::serve(&dir, "a.toml", "Desk", Mode::Normal);
    let e = editing(&face);
    assert_eq!(e.control.set_location(&e.id, "FOH Booth / Rack B"), Ok(()));
    assert_eq!(e.device().role.as_deref(), Some("FOH Booth / Rack B"));
    assert_eq!(lock(&face.core).patch().location, "FOH Booth / Rack B");
    // 255 bytes is not over.
    let most = format!("{}a", "é".repeat(127));
    assert_eq!(e.control.set_location(&e.id, &most), Ok(()));
    assert_eq!(e.device().role.as_deref(), Some(most.as_str()));
    assert_eq!(lock(&face.core).patch().location, most);
}

#[test]
fn a_location_is_sent_as_the_core_reads_it() {
    let dir = Folder::new("parsed");
    let face = Face::serve(&dir, "a.toml", "Desk", Mode::Normal);
    let e = editing(&face);
    for (typed, kept) in [
        ("a/b", "a / b"),
        ("FOH Booth ", "FOH Booth"),
        ("/", ""),
        ("Stage", "Stage"),
        ("   ", ""),
    ] {
        assert_eq!(e.control.set_location(&e.id, typed), Ok(()), "{typed:?}");
        assert_eq!(lock(&face.core).patch().location, kept, "{typed:?}");
    }
}

#[test]
fn the_255_bytes_are_the_parsed_location_s() {
    let dir = Folder::new("parsed-long");
    let face = Face::serve(&dir, "a.toml", "Desk", Mode::Normal);
    let e = editing(&face);
    // 255 bytes once the spaces at its end are gone.
    let most = "a".repeat(255);
    assert_eq!(e.control.set_location(&e.id, &format!("{most}  ")), Ok(()));
    assert_eq!(lock(&face.core).patch().location, most);
    // 127 bytes typed, 253 once the levels are spaced out; one more level is over.
    let fits = vec!["a"; 64].join("/");
    assert_eq!(e.control.set_location(&e.id, &fits), Ok(()));
    assert_eq!(
        e.control.set_location(&e.id, &format!("{fits}/a")),
        Err(CoreError::Refused {
            reason: anyway_route_app::words::TOO_LONG.into(),
        })
    );
}

#[test]
fn a_location_over_255_bytes_is_refused_before_asking() {
    let dir = Folder::new("long");
    let face = Face::serve(&dir, "a.toml", "Desk", Mode::Normal);
    let e = editing(&face);
    // 128 characters, which the engine would take, but 256 bytes.
    let long = "é".repeat(128);
    let refused = Err(CoreError::Refused {
        reason: anyway_route_app::words::TOO_LONG.into(),
    });
    assert_eq!(e.control.set_location(&e.id, &long), refused);
    // A name by the core's rule, in the page's words.
    let name_refused = Err(CoreError::Refused {
        reason: "a name holds at most 255 bytes".into(),
    });
    assert_eq!(e.control.rename(&e.id, &long), name_refused);
    assert_eq!(e.control.name_port(&e.id, true, 1, &long), name_refused);
    // 200 characters, 400 bytes: bytes are what count.
    assert_eq!(e.control.rename(&e.id, &"é".repeat(200)), name_refused);
    let patch = lock(&face.core).patch().clone();
    assert_eq!(patch.name, "Desk");
    assert_eq!(patch.outputs[0], "Speakers L");
    // 255 bytes is not over.
    let most = format!("{}a", "é".repeat(127));
    assert_eq!(e.control.rename(&e.id, &most), Ok(()));
    assert_eq!(e.device().name, most);
}

#[test]
fn a_rename_and_a_channel_name_are_kept() {
    let dir = Folder::new("names");
    let face = Face::serve(&dir, "a.toml", "Desk", Mode::Normal);
    let e = editing(&face);
    assert_eq!(e.control.rename(&e.id, "Stage"), Ok(()));
    assert_eq!(e.device().name, "Stage");
    assert_eq!(e.control.name_port(&e.id, true, 2, "Wedge"), Ok(()));
    assert_eq!(e.ports(true), ["Speakers L", "Wedge"]);
    assert_eq!(e.control.name_port(&e.id, false, 1, "Vocal"), Ok(()));
    assert_eq!(e.ports(false), ["Vocal", "Line"]);
    let patch = lock(&face.core).patch().clone();
    assert_eq!(patch.name, "Stage");
    assert_eq!(patch.outputs, ["Speakers L", "Wedge"]);
    assert_eq!(patch.inputs, ["Vocal", "Line"]);
    // The engine's refusals are said.
    assert!(matches!(
        e.control.name_port(&e.id, true, 9, "Nine"),
        Err(CoreError::Refused { .. })
    ));
    assert_eq!(
        e.control.rename("192.0.2.9:65000", "Nobody"),
        Err(CoreError::NotFound)
    );
}

/// In the background (Listen plays on there) no engine is asked anything only to see whether it
/// answers; back on show, each is at once.
#[test]
fn in_the_background_nothing_is_asked_for_the_sake_of_asking() {
    let dir = Folder::new("background");
    let (_face, way, core, _id) = Way::mirrored(&dir);
    std::thread::sleep(Duration::from_secs(1));
    core.set_background(true);
    std::thread::sleep(Duration::from_millis(200));
    let before = way.commands();
    std::thread::sleep(Duration::from_secs(22));
    assert_eq!(way.commands(), before);
    core.set_background(false);
    until("it is asked", || way.commands() > before);
    std::thread::sleep(Duration::from_millis(300));
    assert_eq!(way.commands(), before + 1);
}

/// Engine `face`, found and read by `core`.
fn found_whole(core: &MobileCore, face: &Face, name: &str) {
    core.found_nearby("127.0.0.1".into(), face.port, name.into());
    until("the found engine is read", || read_whole(core, face, name));
}

fn read_whole(core: &MobileCore, face: &Face, name: &str) -> bool {
    core.device(face.id()).is_some_and(|d| {
        let ports = !d.outputs.is_empty() && !d.sends.is_empty();
        d.row.reachable && d.row.name == name && ports
    })
}

/// What a press answers: what was done, in words.
fn pressed(core: &MobileCore, mode: &str, cell: &str) -> String {
    let said = core.act(mode.into(), cell.into()).unwrap();
    let said: serde_json::Value = serde_json::from_str(&said).unwrap();
    said["said"].as_str().unwrap_or_default().to_string()
}

/// The row of the device called `name` that is there now, once it is read.
fn there(core: &MobileCore, name: &str) -> String {
    let find = || {
        let mut rows = core.devices().into_iter();
        let id = rows.find(|d| d.reachable && d.name == name)?.id;
        let read = !core.device(id.clone())?.outputs.is_empty();
        read.then_some(id)
    };
    until(name, || find().is_some());
    find().unwrap()
}

/// Whether the device of row `id` is listed and not found.
fn not_found(core: &MobileCore, id: &str) -> bool {
    let rows = core.devices();
    rows.iter().any(|d| d.id == id && !d.reachable)
}

/// The owner's first evening with the phone, 2026-12-28: a first start, two engines only found (the
/// Mac and the Pi), the Pi's test tone planned onto the Mac's speakers, TAKE, and it plays there.
/// Nothing is asked on the way, nothing is added, and no refusal comes; nor for the Mac's name, its
/// location and its channels' names. After a restart it is so still.
#[test]
fn from_a_first_start_what_is_only_found_is_planned_taken_and_plays() {
    let dir = Folder::new("open-first");
    let mac = Face::serve(&dir, "a.toml", "Mac", Mode::Normal);
    let pi = Face::serve(&dir, "b.toml", "Pi 2", Mode::Normal);
    let core = phone(&dir);
    found_whole(&core, &mac, "Mac");
    found_whole(&core, &pi, "Pi 2");
    into_edit(&core);
    let cell = crossing_from(&core, &pi.id(), &mac.id(), 1);
    assert_eq!(press_edit(&core, cell), "Mic → Mac Speakers L");
    press_take(&core, "Take 1");
    core.take();
    assert_eq!(played_on(&mac, 1), ["Pi 2"]);
    assert!(played_on(&pi, 1).is_empty());
    until("the list says so", || {
        lock_list(&core)["title"] == "1 taken"
    });
    let id = mac.id();
    assert_eq!(core.set_location(id.clone(), "Living Room".into()), Ok(()));
    assert_eq!(core.set_name(id.clone(), "Mac mini".into()), Ok(()));
    let ports = [(true, "Left"), (false, "Voice")];
    for (output, name) in ports {
        let made = core.set_port_name(id.clone(), output, 1, name.into());
        assert_eq!(made, Ok(()));
    }
    assert!(
        !core.can_forget(id.clone()),
        "used, and not saved as theirs"
    );
    drop(core);

    let core = phone(&dir);
    found_whole(&core, &mac, "Mac mini");
    // In Direct at once: off again.
    let cell = crossing_from(&core, &pi_found(&core, &pi), &id, 1);
    pressed(&core, "direct", &cell);
    assert!(played_on(&mac, 1).is_empty());
}

fn pi_found(core: &MobileCore, pi: &Face) -> String {
    found_whole(core, pi, "Pi 2");
    pi.id()
}

/// Planned on one device, and another is there by the TAKE: nothing reaches it, and the list says so.
#[test]
fn a_take_never_reaches_another_device_than_the_one_it_was_planned_on() {
    let dir = Folder::new("open-take");
    let desk = Face::serve(&dir, "a.toml", "Desk", Mode::Normal);
    let stage = Face::serve(&dir, "b.toml", "Stage left", Mode::Normal);
    let port = stage.port;
    let core = phone(&dir);
    found_whole(&core, &desk, "Desk");
    found_whole(&core, &stage, "Stage left");
    into_edit(&core);
    press_edit(&core, crossing_from(&core, &desk.id(), &stage.id(), 1));
    // The same with one that sends: the planned sender is another by then.
    press_edit(&core, crossing_from(&core, &stage.id(), &desk.id(), 1));
    press_edit(&core, crossing_from(&core, &desk.id(), &desk.id(), 2));
    stage.gone();
    let other = Face::serve_at(&dir, "c.toml", "Stage left", Mode::Normal, port);
    assert_ne!(there(&core, "Stage left"), format!("127.0.0.1:{port}"));
    until("both are out of the take", || {
        lock_state(&core)["word"] == "Take 1"
    });
    press_take(&core, "Take 1");
    core.take();
    assert!(played_on(&other, 1).is_empty());
    assert!(played_on(&desk, 1).is_empty());
    assert_eq!(played_on(&desk, 2), ["Desk"]);
    let l = lock_list(&core).to_string();
    assert!(l.contains("Stage left"), "{l}");
}

/// Another device answers at the address of one that was used: a row of its own, under its own
/// name, and it is planned on and switched at once. The used one stays, not found, with its route;
/// no act on it reaches the other, and when it is back, at any address, its row lives again.
#[test]
fn another_device_at_a_used_ones_address_works_at_once_and_takes_nothing_of_it() {
    let dir = Folder::new("open-other");
    let desk = Face::serve(&dir, "a.toml", "Desk", Mode::Normal);
    let stage = Face::serve(&dir, "b.toml", "Stage left", Mode::Normal);
    let (old, port) = (stage.id(), stage.port);
    let identity = lock(&stage.core).identity();
    let core = phone(&dir);
    found_whole(&core, &desk, "Desk");
    found_whole(&core, &stage, "Stage left");
    let onto = |id: &str| crossing_from(&core, &desk.id(), id, 1);
    let on_old = onto(&old);
    pressed(&core, "direct", &on_old);
    assert_eq!(played_on(&stage, 1), ["Desk"]);
    stage.gone();
    let foh = Face::serve_at(&dir, "c.toml", "FOH", Mode::Normal, port);
    let new = there(&core, "FOH");
    assert_ne!(new, old);
    assert!(not_found(&core, &old));
    assert_eq!(core.device_note(new.clone()), None);
    // What is on the screen since before, whatever is done with it.
    assert!(core.act_to("direct".into(), on_old, false).is_err());
    assert!(core.set_name(old.clone(), "X".into()).is_err());
    assert!(core.set_location(old.clone(), "X".into()).is_err());
    assert!(played_on(&foh, 1).is_empty());
    pressed(&core, "direct", &onto(&new));
    assert_eq!(played_on(&foh, 1), ["Desk"]);
    assert_eq!(core.set_location(new.clone(), "Here".into()), Ok(()));
    let page = core.route_view().device_page(new.clone()).unwrap();
    assert!(page.contains(&format!("127.0.0.1:{port}\"")), "{page}");
    // It is back, elsewhere.
    let back = Face::serve(&dir, "b2.toml", "Stage left", Mode::Normal);
    lock(&back.core).set_identity(identity);
    core.found_nearby("127.0.0.1".into(), back.port, "Stage left".into());
    until("its row lives again", || {
        core.devices().iter().any(|d| d.id == old && d.reachable)
    });
    assert_eq!(there(&core, "Stage left"), old);
    assert_eq!(core.set_location(old.clone(), "There".into()), Ok(()));
    assert_eq!(core.devices().len(), 3);
    assert_eq!(core.shown_device(old).unwrap().address, back.id());
}

/// A device without an ID is told by its name at its address: the same name again is the same one,
/// another is another; a rename on its own connection is none.
#[test]
fn a_device_without_an_id_is_told_by_its_name() {
    let dir = Folder::new("open-bare");
    let a = Face::serve_bare(&dir, "a.toml", "Amp", Mode::Normal);
    let (id, port) = (a.id(), a.port);
    let core = phone(&dir);
    found_whole(&core, &a, "Amp");
    assert_eq!(core.set_name(id.clone(), "Amp 2".into()), Ok(()));
    assert_eq!(core.set_location(id.clone(), "There".into()), Ok(()));
    a.gone();
    let b = Face::serve_with(&dir, "b.toml", "Amp 2", Mode::Normal, port, false);
    until("the same name", || read_whole(&core, &b, "Amp 2"));
    b.gone();
    let _c = Face::serve_with(&dir, "c.toml", "Booth", Mode::Normal, port, false);
    let booth = there(&core, "Booth");
    assert_ne!(booth, id);
    assert!(not_found(&core, &id));
    assert!(core.set_location(id, "Here".into()).is_err());
    assert_eq!(core.set_location(booth, "Here".into()), Ok(()));
}

/// An engine whose device ID could not be read at first is another by its name, until it says it.
#[test]
fn a_device_that_says_its_id_late_is_itself_again() {
    let dir = Folder::new("open-late");
    let a = Face::serve(&dir, "a.toml", "Alpha", Mode::Normal);
    let (id, port) = (a.id(), a.port);
    let identity = lock(&a.core).identity();
    let core = phone(&dir);
    found_whole(&core, &a, "Alpha");
    assert_eq!(core.set_location(id.clone(), "Here".into()), Ok(()));
    a.gone();
    let b = Face::serve_with(&dir, "a2.toml", "Alpha", Mode::Normal, port, false);
    until("Alpha is gone", || not_found(&core, &id));
    assert_ne!(there(&core, "Alpha"), id);
    lock(&b.core).set_identity(identity);
    until("Alpha is itself again", || {
        core.devices().iter().any(|d| d.id == id && d.reachable)
    });
    assert_eq!(core.set_location(id, "There".into()), Ok(()));
}

/// The device's page has what the engine says of itself: the phone asks for it.
#[test]
fn a_devices_page_has_its_model_and_version() {
    let dir = Folder::new("open-facts");
    let face = Face::serve(&dir, "a.toml", "Desk", Mode::Normal);
    let core = phone(&dir);
    found_whole(&core, &face, "Desk");
    let page = core.route_view().device_page(face.id()).unwrap();
    let page: serde_json::Value = serde_json::from_str(&page).unwrap();
    let facts = page["facts"].as_array().unwrap().iter();
    let facts: std::collections::BTreeMap<&str, &str> = facts
        .map(|f| (f["label"].as_str().unwrap(), f["value"].as_str().unwrap()))
        .collect();
    assert_eq!(facts["Version"], env!("CARGO_PKG_VERSION"), "{facts:?}");
    assert!(
        facts.contains_key("Model") && facts.contains_key("Access"),
        "{facts:?}"
    );
    assert_eq!(
        facts["State"], "Fault: no input device",
        "as the engine says it"
    );
    assert!(facts.values().all(|v| *v != "—"), "{facts:?}");
}

/// The marks the phone's shell has, as it is told them.
#[derive(Clone, Default)]
struct Marks {
    are: Arc<Mutex<std::collections::BTreeMap<String, anyway_route_app::levels::LevelMark>>>,
    told: Arc<Mutex<Vec<(Instant, usize)>>>,
}

impl Marks {
    fn of(core: &MobileCore) -> Marks {
        let marks = Marks::default();
        let its = marks.clone();
        core.levels().tell(Some(Arc::new(move |changed| {
            its.told
                .lock()
                .unwrap()
                .push((Instant::now(), changed.len()));
            let mut are = its.are.lock().unwrap();
            are.extend(changed.into_iter().map(|m| (m.key.clone(), m)));
        })));
        marks
    }

    /// "·" not measured, "[]" silent, "[7]" signal and how long, "[!]" clip.
    fn is(&self, key: &str) -> String {
        use anyway_route_app::levels::LevelState::*;
        let are = self.are.lock().unwrap();
        match are.get(key).map(|m| (m.state, m.bar)) {
            None | Some((NotMeasured, _)) => "·".into(),
            Some((Silent, _)) => "[]".into(),
            Some((Signal, n)) => format!("[{n}]"),
            Some((Clip, _)) => "[!]".into(),
        }
    }
}

/// The key of the matrix's row of channel `ch` of the send `name`, once it is drawn.
fn row_of(core: &MobileCore, name: &str, ch: u16) -> String {
    let (from, to) = (format!("s\u{1}{name}\0"), format!("\u{1}{ch}"));
    let row = || {
        drawn_rows(core)
            .into_iter()
            .find(|r| r.starts_with(&from) && r.ends_with(&to))
    };
    until("the row is drawn", || row().is_some());
    row().unwrap()
}

fn column_of(id: &str, output: u16) -> String {
    anyway_route_core::view::matrix::col_key(id, output)
}

/// The keys of the matrix the phone draws.
fn drawn_rows(core: &MobileCore) -> Vec<String> {
    let rows: serde_json::Value = serde_json::from_str(&core.route_view().rows(vec![])).unwrap();
    let rows = rows.as_array().unwrap().iter();
    rows.filter_map(|r| r["key"].as_str().map(str::to_string))
        .collect()
}

/// The levels of what is on the screen, and nothing asked of an engine for the rest: with no
/// matrix on the screen, or the app not in front, no subscription is left and no engine measures.
#[test]
fn the_levels_of_what_is_on_the_screen_are_followed_and_no_others() {
    let dir = Folder::new("levels");
    let (desk, stage) = (Loud::default(), Loud::default());
    let serve = |file: &str, name: &str, loud: &Loud| {
        Face::serve_loud(
            &dir,
            file,
            name,
            Mode::Normal,
            0,
            true,
            2,
            Some(loud.clone()),
        )
    };
    let (a, b) = (
        serve("a.toml", "Desk", &desk),
        serve("b.toml", "Stage", &stage),
    );
    let old = Face::serve(&dir, "c.toml", "Older", Mode::Normal);
    let core = phone(&dir);
    for face in [&a, &b, &old] {
        add_live(&core, "127.0.0.1", face.port);
    }
    let marks = Marks::of(&core);
    let send = lock(&a.core).patch().sends[0].id;
    desk.sends
        .lock()
        .unwrap()
        .extend([((send, 0), -30.0), ((send, 1), -90.0)]);
    let rows = [row_of(&core, "Desk", 1), row_of(&core, "Desk", 2)];
    // Nobody looks: nobody measures.
    std::thread::sleep(Duration::from_millis(500));
    assert_eq!(core.levels().followed(), 0);
    assert!(!desk.on.load(Ordering::Relaxed));

    // Two rows of one engine, and the row of one that has no levels.
    let quiet = row_of(&core, "Older", 1);
    core.levels()
        .show([rows[0].clone(), rows[1].clone(), quiet.clone()]);
    until("told", || {
        marks.is(&rows[0]) == "[7]" && marks.is(&rows[1]) == "[]"
    });
    assert_eq!(marks.is(&quiet), "·");
    assert_eq!(core.levels().words(&rows[0]), "-30 dBFS peak, -33 RMS");
    assert_eq!(core.levels().words(&quiet), "not measured");
    // What it sends, and not what it receives; the other engine nothing.
    assert_eq!(core.levels().followed(), 1);
    assert!(!stage.on.load(Ordering::Relaxed));

    // The other engine's column comes on, and the rows go: a scroll.
    stage.receives.lock().unwrap().insert(1, 0.0);
    let column = column_of(&b.id(), 2);
    core.levels().show([column.clone(), column_of(&b.id(), 1)]);
    until("a clip", || marks.is(&column) == "[!]");
    assert_eq!(marks.is(&column_of(&b.id(), 1)), "·");
    until("the first is let go of", || {
        !desk.on.load(Ordering::Relaxed)
    });
    assert_eq!(core.levels().followed(), 1);

    // The app goes behind, and is back: the same are followed again.
    core.set_background(true);
    until("none is followed", || !stage.on.load(Ordering::Relaxed));
    assert_eq!(core.levels().followed(), 0);
    until("and no old level stands", || marks.is(&column) == "·");
    core.set_background(false);
    until("followed again", || marks.is(&column) == "[!]");

    // A sheet over the matrix.
    core.levels().show([]);
    until("none is followed", || !stage.on.load(Ordering::Relaxed));
    assert_eq!((core.levels().followed(), core.levels().now()), (0, vec![]));

    // On and off as quickly as a finger can: nothing is left behind.
    for n in 0..40 {
        core.levels().show([column.clone(), rows[0].clone()]);
        std::thread::sleep(Duration::from_millis(n));
        core.levels().show([]);
    }
    std::thread::sleep(Duration::from_secs(1));
    assert_eq!(core.levels().followed(), 0);
    assert!(!stage.on.load(Ordering::Relaxed) && !desk.on.load(Ordering::Relaxed));
}

/// The shell is told ten times a second at most, only of what looks different, and the screens
/// are not read anew for it. An engine that goes is not measured, a second later at most.
#[test]
fn a_level_is_told_ten_times_a_second_at_most_and_draws_no_screen_anew() {
    struct Draws(Arc<AtomicUsize>);
    impl anyway_route_app::CoreObserver for Draws {
        fn core_changed(&self) {
            self.0.fetch_add(1, Ordering::Relaxed);
        }
    }
    let dir = Folder::new("levels-told");
    let loud = Loud::default();
    let face = Face::serve_loud(
        &dir,
        "a.toml",
        "Desk",
        Mode::Normal,
        0,
        true,
        2,
        Some(loud.clone()),
    );
    let core = phone(&dir);
    add_live(&core, "127.0.0.1", face.port);
    let marks = Marks::of(&core);
    let send = lock(&face.core).patch().sends[0].id;
    let set = |db| {
        loud.sends
            .lock()
            .unwrap()
            .extend([((send, 0), db), ((send, 1), -20.0)])
    };
    set(-30.0);
    let rows = [row_of(&core, "Desk", 1), row_of(&core, "Desk", 2)];
    core.levels().show(rows.clone());
    until("told", || {
        marks.is(&rows[1]) == "[9]" && marks.is(&rows[0]) == "[7]"
    });
    std::thread::sleep(Duration::from_secs(1));
    let draws = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    core.set_observer(Some(Box::new(Draws(draws.clone()))));
    // Told once of what there was before.
    std::thread::sleep(Duration::from_millis(500));
    draws.store(0, Ordering::Relaxed);
    marks.told.lock().unwrap().clear();
    std::thread::sleep(Duration::from_secs(2));
    assert_eq!(marks.told.lock().unwrap().len(), 0, "nothing changed");
    // One channel changes at each of the engine's periods; the other never.
    let until_then = Instant::now() + Duration::from_secs(3);
    let mut n = 0;
    while Instant::now() < until_then {
        n += 1;
        set(if n % 2 == 0 { -30.0 } else { -50.0 });
        std::thread::sleep(Duration::from_millis(37));
    }
    let told = std::mem::take(&mut *marks.told.lock().unwrap());
    assert!((5..=31).contains(&told.len()), "{} in 3 s", told.len());
    assert!(told.iter().all(|(_, changed)| *changed == 1), "{told:?}");
    assert_eq!(
        draws.load(Ordering::Relaxed),
        0,
        "the screen was drawn anew"
    );
    core.set_observer(None);
    let went = Instant::now();
    face.gone();
    until("not measured", || marks.is(&rows[1]) == "·");
    assert!(
        went.elapsed() < Duration::from_secs(4),
        "{:?}",
        went.elapsed()
    );
}

/// A list of levels is by position. While sends come and go, so that the same place is another
/// send's a moment later, no send is ever shown with another's level.
#[test]
fn no_send_is_shown_with_the_level_of_another() {
    let dir = Folder::new("levels-order");
    let loud = Loud::default();
    let face = Face::serve_loud(
        &dir,
        "a.toml",
        "Desk",
        Mode::Normal,
        0,
        true,
        2,
        Some(loud.clone()),
    );
    let core = phone(&dir);
    add_live(&core, "127.0.0.1", face.port);
    let marks = Marks::of(&core);
    let wrong = Arc::new(Mutex::new(Vec::new()));
    let add = |name: &str, db: f32| -> u32 {
        let mut c = lock(&face.core);
        let new = NewSend {
            name: name.into(),
            sources: vec![1, 2],
            enabled: true,
        };
        let id = c.add_send(5_000, 6_000, new).unwrap();
        loud.sends
            .lock()
            .unwrap()
            .extend([((id, 0), db), ((id, 1), db)]);
        id
    };
    // "Loud" and "Soft" by turns at the same place in the list.
    let name = |loud: bool| if loud { "Loud" } else { "Soft" };
    let seen = {
        let wrong = wrong.clone();
        move |marks: &Marks| {
            for (key, m) in marks.are.lock().unwrap().iter() {
                let right = match (key.contains("Loud"), key.contains("Soft"), m.bar) {
                    (true, _, bar) => bar == 0 || bar == 11,
                    (_, true, bar) => bar == 0 || bar == 3,
                    _ => true,
                };
                if !right {
                    wrong.lock().unwrap().push((key.clone(), m.bar));
                }
            }
        }
    };
    let (mut last, mut shown) = (None, 0);
    for n in 0..30 {
        let is_loud = n % 2 == 0;
        if let Some(id) = last {
            lock(&face.core).remove_send(5_000, 6_000, id).unwrap();
        }
        last = Some(add(name(is_loud), if is_loud { -8.0 } else { -48.0 }));
        for _ in 0..12 {
            // All rows there are, as they are drawn at each moment.
            core.levels().show(drawn_rows(&core));
            std::thread::sleep(Duration::from_millis(25));
            seen(&marks);
        }
        let are = marks.are.lock().unwrap();
        shown += usize::from(
            are.iter()
                .any(|(k, m)| k.contains(name(is_loud)) && m.bar > 0),
        );
    }
    assert_eq!(*wrong.lock().unwrap(), []);
    assert!(shown > 20, "levels were seen in {shown} of 30 turns");
}

/// What the levels of an engine of 64 channels cost on the way: said in docs/design/live-levels.md.
#[test]
fn levels_cost() {
    let dir = Folder::new("levels-cost");
    let loud = Loud::default();
    let face = Face::serve_loud(
        &dir,
        "a.toml",
        "Desk",
        Mode::Normal,
        0,
        true,
        64,
        Some(loud.clone()),
    );
    {
        let mut c = lock(&face.core);
        let first = c.patch().sends[0].id;
        c.remove_send(5_000, 6_000, first).unwrap();
        for n in 1..=8 {
            let (name, sources) = (format!("Eight {n}"), vec![1, 2, 1, 2, 1, 2, 1, 2]);
            let new = NewSend {
                name,
                sources,
                enabled: true,
            };
            c.add_send(5_000, 6_000, new).unwrap();
        }
    }
    let (way, core, id) = Way::another(&dir, &face, false);
    until("all rows are drawn", || {
        drawn_rows(&core)
            .iter()
            .filter(|r| r.contains("Eight"))
            .count()
            >= 64
    });
    std::thread::sleep(Duration::from_secs(1));
    let count = || {
        let said = &way.said;
        (
            said.0.load(Ordering::Relaxed),
            said.1.load(Ordering::Relaxed),
        )
    };
    let over = |seconds: u64| {
        let before = count();
        std::thread::sleep(Duration::from_secs(seconds));
        let after = count();
        (after.0 - before.0, after.1 - before.1)
    };
    let none = over(3);
    let rows = drawn_rows(&core);
    core.levels().show(rows.clone());
    until("followed", || core.levels().followed() == 1);
    let one = over(3);
    core.levels()
        .show(rows.into_iter().chain((1..=64).map(|n| column_of(&id, n))));
    until("followed", || core.levels().followed() == 2);
    let both = over(3);
    println!("in 3 s, bytes and messages: none {none:?}, sends {one:?}, both {both:?}");
    assert!((27..=34).contains(&(one.1 - none.1)), "{one:?}");
    assert!((54..=68).contains(&(both.1 - none.1)), "{both:?}");
    // Each fits in one packet of a Wi-Fi.
    assert!((both.0 - none.0) / (both.1 - none.1) < 1_400, "{both:?}");
}

/// The clock page over a real connection: a clock that was locked and is not sure any more is said not
/// to be, at once and by itself; how far off it is, is asked for only while the page is shown;
/// and an engine that stops answering says nothing of its clock.
#[test]
fn a_clock_that_was_locked_and_is_unsure_is_never_said_to_be_locked() {
    use anyway_route_core::network::{ClockQuality, ClockRole, ClockState};
    let dir = Folder::new("clocks");
    let face = Face::serve(&dir, "a.toml", "Desk", Mode::Normal);
    let set = |locked: bool, off: i64| {
        lock(&face.core).set_clock(ClockState {
            domain: 4,
            role: ClockRole::Following,
            locked,
            leader: Some("00-00-5E-FF-FE-00-53-01".into()),
            leader_quality: Some(ClockQuality {
                priority1: 128,
                class: 6,
                accuracy: 0x21,
                variance: 0x4e5d,
            }),
            offset_ns: Some(off),
            ..ClockState::default()
        });
    };
    set(true, 41_000);
    let (way, core, _) = Way::another(&dir, &face, false);
    let page =
        || -> serde_json::Value { serde_json::from_str(&core.route_view().clocks()).unwrap() };
    let row = |p: &serde_json::Value| {
        let row = &p["clocks"][0]["follow"][0];
        [&row["state"], &row["off"]].map(|v| v.as_str().unwrap_or_default().to_string())
    };
    until("locked", || row(&page()) == ["Locked", "41 µs"]);
    let p = page();
    assert_eq!(
        (p["title"].as_str(), p["ok"].as_bool()),
        (Some("Everyone is in step"), Some(true))
    );

    // Nobody looks: how far off it is, is asked by nobody.
    set(true, 12_000);
    let asked = way.commands();
    std::thread::sleep(Duration::from_secs(3));
    assert_eq!((way.commands(), row(&page())[1].as_str()), (asked, "41 µs"));
    core.show_clocks(true);
    until("asked", || row(&page()) == ["Locked", "12 µs"]);
    set(true, 9_000);
    until("asked again", || row(&page()) == ["Locked", "9 µs"]);
    core.set_background(true);
    std::thread::sleep(Duration::from_millis(300));
    let asked = way.commands();
    std::thread::sleep(Duration::from_secs(5));
    assert_eq!(way.commands(), asked, "asked in the background");
    core.set_background(false);
    core.show_clocks(false);

    // It is not sure any more. Said by the engine itself, whether or not the page is shown.
    let at = Instant::now();
    set(false, 900_000);
    until("unsure", || row(&page())[0] != "Locked");
    assert!(at.elapsed() < Duration::from_secs(2), "{:?}", at.elapsed());
    let p = page();
    assert_eq!(p["title"], "Desk is not in step");
    assert_eq!(row(&p), ["Hears the clock, but is not locked", "900 µs"]);
    set(true, 5_000);
    until("locked again", || page()["ok"] == true);

    // The engine stands still: what it said last is not said to be so now.
    core.show_clocks(true);
    way.hangs(true);
    until("it says nothing", || {
        page()["silent"][0]["state"] == "Does not answer"
    });
    assert_eq!(page()["clocks"], serde_json::json!([]));
}

fn cell(core: &MobileCore, id: &str, name: &str, output: u16) -> String {
    let (row, col) = (row_of(core, name, 1), column_of(id, output));
    serde_json::json!({ "type": "cell", "row": row, "col": col }).to_string()
}

fn playing(id: u32, name: &str, output: u16) -> Subscription {
    let mut s = other_stream(id, output);
    (s.label, s.name) = (name.into(), name.into());
    s
}

/// "Slow", which sends Aa, Bb and Cc, and plays Aa on output 1, Bb on 3 and Cc on 4; and the phone
/// with Bb planned on 1 and Cc on 2, its TAKE pressed: the changes have a second to go, each way.
fn a_slow_take(dir: &Folder) -> (Face, Way, Arc<MobileCore>, std::thread::JoinHandle<()>) {
    let face = Face::serve_loud(dir, "l.toml", "Slow", Mode::Normal, 0, true, 4, None);
    {
        let mut c = lock(&face.core);
        for name in ["Aa", "Bb", "Cc"] {
            let send = NewSend {
                name: name.into(),
                sources: vec![1],
                enabled: true,
            };
            c.add_send(5_000, 6_000, send).unwrap();
        }
        for (id, name, out) in [(41, "Aa", 1), (42, "Bb", 3), (43, "Cc", 4)] {
            c.add(5_000, 6_000, playing(id, name, out)).unwrap();
        }
    }
    let (way, core, id) = Way::another(dir, &face, false);
    into_edit(&core);
    for (name, out) in [("Bb", 1), ("Cc", 2)] {
        let cell = cell(&core, &id, name, out);
        press_edit(&core, cell);
    }
    std::thread::sleep(Duration::from_millis(500));
    way.there_and_back(1_000);
    until("TAKE", || {
        let s = lock_state(&core);
        s["word"] == "Take 2" && s["off"] == false
    });
    assert!(press_lock(&core));
    let took = {
        let core = core.clone();
        std::thread::spawn(move || core.take())
    };
    std::thread::sleep(Duration::from_millis(1_000));
    (face, way, core, took)
}

/// A send as the network announces it.
fn announced(send: &anyway_route_core::patch::SendStream) -> Sighting {
    let origin = Ipv4Addr::LOCALHOST;
    let stream = StreamInfo {
        name: send.name.clone(),
        session_id: send.session_id,
        session_version: 1,
        origin,
        destination: send.group,
        port: send.port,
        ttl: 32,
        payload_type: 98,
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
    };
    Sighting {
        key: format!("sap 127.0.0.1 {}", stream.session_id),
        stream,
        heard_from: None,
        second: None,
        addresses: Vec::new(),
        keywords: None,
    }
}

fn remove(core: &mut Core, name: &str) {
    let mut all = core.patch().subscriptions.iter();
    let id = all.find(|s| s.name == name).unwrap().id;
    core.set_map(5_000, 6_000, id, vec![]).ok();
    core.remove(5_000, 6_000, id).ok();
    assert!(!core.patch().subscriptions.iter().any(|s| s.name == name));
}

/// A TAKE planned again after half of it was made.
#[test]
fn a_take_planned_again_ends_what_it_began() {
    let dir = Folder::new("again-take");
    let (face, way, core, took) = a_slow_take(&dir);
    remove(&mut lock(&face.core), "Cc");
    took.join().unwrap();
    way.there_and_back(0);
    until("both are made", || lock_list(&core)["title"] == "2 taken");
    assert_eq!(played_on(&face, 2), ["Cc"]);
    assert_eq!(played_on(&face, 1), ["Bb"], "one stream on output 1");
}

/// The same, and somebody puts another on an output of the take meanwhile: nothing is made on that
/// device, the list says what is there, and theirs is taken off only once that is planned again.
#[test]
fn a_take_never_takes_off_what_somebody_put_there_since() {
    let dir = Folder::new("since-take");
    let (face, way, core, took) = a_slow_take(&dir);
    {
        let mut c = lock(&face.core);
        remove(&mut c, "Cc");
        c.add(5_000, 6_000, playing(50, "Other", 2)).unwrap();
    }
    took.join().unwrap();
    way.there_and_back(0);
    until("none is made", || {
        lock_list(&core)["title"] == "0 of 2 taken"
    });
    assert_eq!(played_on(&face, 1), ["Aa"]);
    assert_eq!(played_on(&face, 2), ["Other"], "theirs stays");
    let steps = lock_list(&core)["steps"].clone();
    let its = |s: &&serde_json::Value| s["red"].as_str().unwrap().contains("changed since");
    let step = steps.as_array().unwrap().iter().find(its).unwrap();
    let is = |key: &str| step[key].as_str().unwrap().to_string();
    assert!(is("red").contains("changed since"), "{step}");
    assert!(is("after").contains("Current: Other"), "{step}");
    // The second press.
    core.lock().again(&core.route_view());
    until("TAKE", || {
        let s = lock_state(&core);
        s["word"] == "Take 2" && s["off"] == false
    });
    assert!(press_lock(&core));
    core.take();
    assert_eq!(played_on(&face, 1), ["Bb"]);
    assert_eq!(played_on(&face, 2), ["Cc"]);
}

/// What somebody else put on the very output is said, also when a pick is planned again, and is
/// not taken off.
#[test]
fn somebody_on_the_output_is_said_after_planning_again() {
    let dir = Folder::new("some-again");
    let face = Face::serve(&dir, "l.toml", "Slow", Mode::Normal);
    let (way, core, id) = Way::another(&dir, &face, false);
    want(&core, &id, 1, true).unwrap();
    std::thread::sleep(Duration::from_millis(500));
    way.there_and_back(2_000);
    let press = {
        let (core, id) = (core.clone(), id.clone());
        std::thread::spawn(move || want(&core, &id, 2, true))
    };
    std::thread::sleep(Duration::from_secs(2));
    {
        let mut c = lock(&face.core);
        let sub = c.patch().subscriptions[0].id;
        c.remove(5_000, 6_000, sub).unwrap();
        c.add(5_000, 6_000, other_stream(40, 2)).unwrap();
    }
    let said = press.join().unwrap().unwrap_err();
    assert!(said.to_string().contains("Somebody changed this"), "{said}");
    assert_eq!(played_on(&face, 2), ["Other"], "theirs stays");
}

/// "Finder" lists the engines `all`.
fn finds(finder: &Face, all: &[&Face]) {
    let one = |f: &&Face| FoundEngine {
        addresses: Vec::new(),
        name: "Desk".into(),
        ws_url: String::new(),
        address: f.id(),
        aid: [0; 16],
        caps: 0,
    };
    let all = all.iter().map(one).collect();
    lock(&finder.core).set_engines(1_000, all);
}

fn a_desk(dir: &Folder, file: &str) -> Face {
    let face = Face::serve(dir, file, "Desk", Mode::Normal);
    let identity = anyway_route_core::core::Identity {
        aid: [7; 16],
        caps: 0,
    };
    lock(&face.core).set_identity(identity);
    face
}

/// Two boxes of one image (one device ID, one name), both listed; the one planned on goes.
#[test]
fn a_take_never_goes_to_a_clone() {
    let dir = Folder::new("clone");
    let (a, b) = (a_desk(&dir, "a.toml"), a_desk(&dir, "b.toml"));
    let c = Face::serve(&dir, "c.toml", "Finder", Mode::Normal);
    let core = phone(&dir);
    mirror_whole(&core, &a);
    finds(&c, &[&b]);
    mirror_whole(&core, &c);
    let up = |n: usize| core.devices().iter().filter(|d| d.reachable).count() == n;
    until("both are listed", || up(3));
    let id = a.id();
    into_edit(&core);
    let cell = crossing_from(&core, &c.id(), &id, 1);
    press_edit(&core, cell);
    a.gone();
    let grey = || {
        let all = core.devices();
        all.iter().any(|d| d.id == id && !d.reachable)
    };
    until("it is away", grey);
    // As long as the clone would take to connect again as that one.
    let start = Instant::now();
    while start.elapsed() < Duration::from_secs(4) {
        assert!(grey() && up(2), "{:?}", core.devices());
        lock_state(&core);
        std::thread::sleep(Duration::from_millis(50));
    }
    if press_lock(&core) {
        core.take();
    }
    assert!(played_on(&b, 1).is_empty(), "made on the other");
}

/// A box with the ID and the name of the one planned on is found once that one is gone: nothing
/// tells which it is. The row says so, and nothing is made until it is planned again.
#[test]
fn a_take_waits_for_another_press_where_the_device_may_be_another() {
    let dir = Folder::new("maybe");
    let a = a_desk(&dir, "a.toml");
    let c = Face::serve(&dir, "c.toml", "Finder", Mode::Normal);
    let core = phone(&dir);
    mirror_whole(&core, &a);
    mirror_whole(&core, &c);
    let id = a.id();
    into_edit(&core);
    let cell = crossing_from(&core, &c.id(), &id, 1);
    press_edit(&core, cell.clone());
    until("it is planned", || lock_state(&core)["word"] == "Take 1");
    a.gone();
    until("it is away", || {
        let all = core.devices();
        all.iter().any(|d| d.id == id && !d.reachable)
    });
    let b = a_desk(&dir, "b.toml");
    finds(&c, &[&b]);
    until("its row answers again", || {
        let all = core.devices();
        all.iter().any(|d| d.id == id && d.reachable)
    });
    let note = core.device_note(id.clone()).unwrap();
    assert!(note.contains("now at another address"), "{note}");
    // Pressed before the lock was drawn anew, or after: nothing is made.
    if press_lock(&core) {
        core.take();
    }
    assert!(played_on(&b, 1).is_empty(), "made unasked");
    lock_state(&core);
    if press_lock(&core) {
        core.take();
    }
    assert!(played_on(&b, 1).is_empty(), "made unasked");
    let list = lock_list(&core).to_string();
    assert!(list.contains("is another device now"), "{list}");
    if lock_state(&core)["mode"] == "locked" {
        into_edit(&core);
    }
    press_edit(&core, cell);
    until("it is planned again", || {
        let s = lock_state(&core);
        s["word"] == "Take 1" && s["off"] == false
    });
    assert_eq!(core.device_note(id), None, "looked at");
    assert!(press_lock(&core));
    core.take();
    assert!(!played_on(&b, 1).is_empty());
}

#[test]
fn a_routes_delay_is_set_and_made_automatic_again() {
    let dir = Folder::new("delay");
    let face = Face::serve(&dir, "a.toml", "Desk", Mode::Normal);
    lock(&face.core)
        .add(5_000, 6_000, playing(41, "Aa", 1))
        .unwrap();
    let e = editing(&face);
    let chosen = |e: &Editing| {
        let l = e.device().latencies;
        l.iter().find(|l| l.endpoint == 41).map(|l| l.us)
    };
    assert_eq!(e.control.set_delay(&e.id, 41, 20_000), Ok(()));
    assert_eq!(chosen(&e), Some(20_000));
    let long = e.control.set_delay(&e.id, 41, 900_000);
    assert!(matches!(long, Err(CoreError::Refused { .. })), "{long:?}");
    assert_eq!(chosen(&e), Some(20_000));
    assert_eq!(e.control.set_delay(&e.id, 41, 0), Ok(()));
    assert_eq!(chosen(&e), None);
}

#[test]
fn a_sends_address_is_set_and_its_name_stays() {
    let dir = Folder::new("address");
    let face = Face::serve(&dir, "a.toml", "Desk", Mode::Normal);
    let e = editing(&face);
    let send = lock(&face.core).patch().sends[0].id;
    let group = Ipv4Addr::new(239, 69, 1, 2);
    assert_eq!(e.control.set_send_address(&e.id, send, group, 5010), Ok(()));
    let s = lock(&face.core).patch().sends[0].clone();
    assert_eq!((s.name.as_str(), s.group, s.port), ("Desk", group, 5010));
    let gone = e.control.set_send_address(&e.id, send + 900, group, 5010);
    assert_eq!(gone, Err(CoreError::NotFound));
}

#[test]
fn a_computer_says_how_it_shows_itself_and_does() {
    let dir = Folder::new("identify");
    let face = Face::serve(&dir, "a.toml", "Desk", Mode::Normal);
    let e = editing(&face);
    assert_eq!(e.control.identify_by(&e.id).as_deref(), Ok("Tone"));
    assert!(!lock(&face.core).identifying());
    assert_eq!(e.control.identify_now(&e.id), Ok(()));
    until("it identifies", || lock(&face.core).identifying());
}

#[test]
fn ready_check_reads_what_the_devices_say() {
    let dir = Folder::new("ready");
    let face = Face::serve(&dir, "a.toml", "Desk", Mode::Normal);
    let e = editing(&face);
    let said = e.control.ready(0, None);
    let mut lines = said.lines();
    let verdict = lines.next().unwrap();
    assert!(
        verdict.starts_with("Ready") || verdict.starts_with("Not ready"),
        "{said}"
    );
    assert_eq!(lines.next(), Some("Desk"), "{said}");
    // What waits for TAKE is said.
    let waiting = e.control.ready(2, None);
    assert!(waiting.contains("TAKE"), "{waiting}");
    face.gone();
    until("it is gone", || !e.device().reachable);
    let lost = e.control.ready(0, None);
    assert!(lost.starts_with("Not ready"), "{lost}");
    assert!(lost.contains("Not reachable"), "{lost}");
}

#[test]
fn the_phone_sets_a_delay_and_an_address_identifies_and_checks() {
    let dir = Folder::new("phone-four");
    let face = Face::serve(&dir, "a.toml", "Desk", Mode::Normal);
    lock(&face.core)
        .add(5_000, 6_000, playing(41, "Aa", 1))
        .unwrap();
    let core = phone(&dir);
    add_live(&core, "127.0.0.1", face.port);
    let id = face.id();
    until("the engine is read", || {
        core.identify_by(id.clone()).is_ok()
    });
    until("its endpoints are read", || {
        core.set_delay(id.clone(), 41, 20_000).is_ok()
    });
    let send = lock(&face.core).patch().sends[0].id;
    // An address as it is typed; one that is none is said so and nothing is changed.
    let no = core.set_send_address(id.clone(), send, "239.69.1.2".into());
    let want = CoreError::Refused {
        reason: "a.b.c.d:port".into(),
    };
    assert_eq!(no, Err(want));
    assert_eq!(
        core.set_send_address(id.clone(), send, " 239.69.1.2:5010 ".into()),
        Ok(())
    );
    assert_eq!(lock(&face.core).patch().sends[0].port, 5010);
    assert_eq!(core.identify(id.clone()), Ok(()));
    until("it identifies", || lock(&face.core).identifying());
    // Nothing waits for TAKE and no set was opened.
    let said = core.ready_check(String::new());
    assert_eq!(said.lines().nth(1), Some("Desk"), "{said}");
    assert!(!said.contains("TAKE"), "{said}");
}

#[test]
fn a_computer_whose_place_another_has_is_said_to_the_phone() {
    let dir = Folder::new("place-taken");
    let face = Face::serve(&dir, "a.toml", "Desk", Mode::Normal);
    let core = phone(&dir);
    add_live(&core, "127.0.0.1", face.port);
    let id = face.id();
    until("the engine is read", || {
        core.identify_by(id.clone()).is_ok()
    });
    assert_eq!(core.place_taken(id.clone()), None);
    lock(&face.core).silent_place(1_000, "192.0.2.9");
    // Where its web page is, to go to; "" when it says none.
    until("it is said", || core.place_taken(id.clone()).is_some());
    assert_eq!(core.place_taken("nobody".into()), None);
}

/// "Report": every engine chosen is asked, one that makes its report is asked again, and one that
/// gives none or does not answer is named with why.
#[test]
fn a_report_is_asked_of_the_engines_chosen_and_says_why_one_gave_none() {
    use anyway_control_client::model::OcaLongBlob;
    use anyway_control_face::wire::{ReportCodeEntry, ReportEntry};
    use anyway_route_core::report::Refused;

    let dir = Folder::new("report");
    let face = Face::serve(&dir, "a.toml", "Desk", Mode::Normal);
    let asked = Arc::new(AtomicUsize::new(0));
    let times = asked.clone();
    // Not there at the first call, as an engine's is while it is made.
    lock(&face.core).reports = Some(Arc::new(move || {
        match times.fetch_add(1, Ordering::SeqCst) {
            0 => Err(Refused::NotYet),
            _ => Ok(ReportEntry {
                format: 1,
                cut: false,
                text: OcaLongBlob(b"name-1 sends\n".to_vec()),
                codes: vec![ReportCodeEntry {
                    code: "name-1".into(),
                    value: "Desk".into(),
                }],
            }),
        }
    }));
    // Asks, and gives no report.
    let none = Face::serve(&dir, "b.toml", "Old", Mode::Normal);
    let e = editing(&face);
    e.control.add_address("127.0.0.1", none.port);
    let both = [face.id(), none.id()];
    until("both are listed and read", || {
        let listed = e.control.report_engines();
        both.iter().all(|id| {
            listed
                .iter()
                .any(|l| l.id == *id && l.why.is_empty() && !l.name.is_empty() && l.name != *id)
        })
    });
    let listed = e.control.report_engines();
    let desk = listed.iter().find(|l| l.id == face.id()).unwrap();
    assert_eq!(
        (desk.name.as_str(), desk.host.as_str()),
        ("Desk", "127.0.0.1")
    );

    let steps = Mutex::new(Vec::new());
    let file = e.control.report(
        &both,
        &|done, of| steps.lock().unwrap().push((done, of)),
        "phone",
    );
    assert!(asked.load(Ordering::SeqCst) >= 2, "asked again");
    assert!(
        file.head
            .starts_with("Anyway Route report of 1 engine of 2, format 1\n"),
        "{}",
        file.head
    );
    assert!(
        file.parts[0].text.contains("name-1 sends\n"),
        "{:?}",
        file.parts
    );
    assert_eq!(file.failed.len(), 1);
    assert_eq!(file.failed[0].name, "Old");
    assert!(
        file.failed[0]
            .why
            .contains("gives no report; needs an update"),
        "{:?}",
        file.failed
    );
    assert_eq!(*steps.lock().unwrap().last().unwrap(), (2, 2));

    // Only those chosen are asked.
    let one = e.control.report(&[face.id()], &|_, _| {}, "phone");
    assert!(
        one.head
            .starts_with("Anyway Route report of 1 engine of 1,"),
        "{}",
        one.head
    );

    let id = none.id();
    none.gone();
    until("it is gone", || {
        e.control
            .report_engines()
            .iter()
            .any(|l| l.id == id && l.why == "does not answer")
    });
    let file = e.control.report(&both, &|_, _| {}, "phone");
    assert_eq!(file.failed[0].why, "does not answer");
}

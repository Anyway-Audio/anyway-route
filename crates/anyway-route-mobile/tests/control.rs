// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

//! The core against real engine faces (anyway-route-core's AES70 face over OCP.1 on TCP), served
//! in this process on loopback: the mirrors, the devices an engine found, the picks as the
//! engine carries them out, its refusals, and a device that goes away.

use std::net::{Ipv4Addr, SocketAddr};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use anyway_route::core::control::{self, Clock, Listen};
use anyway_route::core::core::{lock, Core, NewPatch, NewSend, Shared};
use anyway_route::core::network::{FoundEngine, SeenStream, CAP_DANTE_FOUND};
use anyway_route::core::patch::{MapEntry, PathEntry, Subscription};
use anyway_route::core::send_state::{LinkKind, PtpState, SendAction, SendReport, SendRules};
use anyway_route::core::store::{Mode, Store};
use anyway_route::sink::TestSink;
use anyway_route_mobile::{CoreConfig, CoreError, DeviceKind, FeedOption, MobileCore, Options};

const PATIENCE: Duration = Duration::from_secs(10);

struct Folder(PathBuf);

impl Folder {
    fn new(tag: &str) -> Folder {
        let d = std::env::temp_dir().join(format!(
            "anyway-route-mobile-control-{}-{tag}",
            std::process::id()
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

/// An engine's face served on loopback, on a runtime of its own; dropped, it is gone.
struct Face {
    core: Shared,
    port: u16,
    runtime: Option<tokio::runtime::Runtime>,
    stop: Arc<AtomicBool>,
}

impl Face {
    fn serve(dir: &Folder, file: &str, name: &str, mode: Mode) -> Face {
        let core = Arc::new(Mutex::new(Core::open_with(
            Store::at(dir.0.join(file)).with_mode(mode),
            None,
            NewPatch {
                // On the virtual card, so that it has its default send to show.
                card: Some(anyway_route::core::patch::CardKind::Virtual),
                name: name.into(),
                device: None,
                outputs: vec!["Speakers L".into(), "Speakers R".into()],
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
        let face = control::build(core.clone(), clock);
        let served = runtime
            .block_on(control::serve_on(
                face,
                Listen {
                    tcp: SocketAddr::from((Ipv4Addr::LOCALHOST, 0)),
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
    MobileCore::with_options(
        CoreConfig {
            state_dir: dir.0.join("phone").to_string_lossy().into_owned(),
            interface: None,
        },
        Options {
            interface: Some(Ipv4Addr::LOCALHOST),
            audio: Arc::new(|| Ok(Box::new(TestSink::new(2, 48_000)) as _)),
            sap: false,
            pair_loopback: true,
        },
    )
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
    core.add_address("127.0.0.1".into(), face.port);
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

    // A pick: the engine then holds a subscription to it, on that output.
    core.set_feed(id.clone(), 2, Some(first.clone())).unwrap();
    let patch = lock(&face.core).patch().clone();
    assert_eq!(patch.subscriptions.len(), 1);
    assert_eq!(patch.subscriptions[0].name, "Desk");
    assert_eq!(
        (
            patch.subscriptions[0].map[0].output,
            patch.subscriptions[0].map[0].channel
        ),
        (2, 1)
    );
    // The mirror shows it at once (the write reads the endpoints again before it returns).
    let d = core.device(id.clone()).unwrap();
    assert_eq!(d.outputs[1].current.as_ref(), Some(&first));
    // Again: nothing to do.
    core.set_feed(id.clone(), 2, Some(first.clone())).unwrap();
    assert_eq!(lock(&face.core).patch().subscriptions.len(), 1);

    // Nothing on it: the lone subscription goes.
    core.set_feed(id.clone(), 2, None).unwrap();
    assert!(lock(&face.core).patch().subscriptions.is_empty());
    assert_eq!(core.device(id.clone()).unwrap().outputs[1].current, None);

    // What the core refuses before asking.
    assert_eq!(
        core.set_feed(id.clone(), 9, Some(first.clone())),
        Err(CoreError::Refused {
            reason: "this engine has no such output".into()
        })
    );
    assert_eq!(
        core.set_feed("192.0.2.9:65000".into(), 1, Some(first.clone())),
        Err(CoreError::NotFound)
    );

    // A send's channel: the engine's send carries the input picked.
    let d = core.device(id.clone()).unwrap();
    let pick = d.sends.first().expect("the engine's send").clone();
    assert_eq!(pick.inputs, vec![1, 2]);
    let other = if pick.current == Some(1) { 2 } else { 1 };
    core.set_send_input(id.clone(), pick.send, pick.channel, Some(other))
        .unwrap();
    let d = core.device(id.clone()).unwrap();
    let now = d
        .sends
        .iter()
        .find(|s| s.send == pick.send && s.channel == pick.channel)
        .unwrap();
    assert_eq!(now.current, Some(other));
    assert!(matches!(
        core.set_send_input(id.clone(), pick.send, pick.channel, None),
        Err(CoreError::Refused { .. })
    ));
    assert!(matches!(
        core.set_send_input(id.clone(), pick.send, pick.channel, Some(9)),
        Err(CoreError::Refused { .. })
    ));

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
                enabled: true,
                last_ptp: false,
                redundant_set: 0,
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
        core.set_feed(id.clone(), 1, Some(first)),
        Err(CoreError::Unreachable)
    );
}

#[test]
fn a_pinned_engine_refuses_and_the_refusal_is_said_as_the_page_says_it() {
    let dir = Folder::new("pinned");
    let face = Face::serve(&dir, "p.toml", "Booth", Mode::Pinned);
    let core = phone(&dir);
    core.add_address("127.0.0.1".into(), face.port);
    let id = face.id();
    until("the engine is read", || {
        core.device(id.clone())
            .is_some_and(|d| !d.outputs.is_empty())
    });
    let d = core.device(id.clone()).unwrap();
    let option = d.outputs[0].groups[0].options[0].clone();
    assert_eq!(
        core.set_feed(id.clone(), 1, Some(option)),
        Err(CoreError::Refused {
            reason: "the engine's patch is pinned, or another controller has locked it".into()
        })
    );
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
                name: "Bravo".into(),
                ws_url: String::new(),
                address: b.id(),
                aid: [0; 16],
                caps: 0,
            },
            FoundEngine {
                name: "Stage box".into(),
                ws_url: String::new(),
                address: "192.0.2.40".into(),
                aid: [0; 16],
                caps: CAP_DANTE_FOUND,
            },
        ],
    );
    let core = phone(&dir);
    core.add_address("127.0.0.1".into(), a.port);
    until("Bravo is mirrored from Alpha's list", || {
        core.devices()
            .iter()
            .any(|r| r.id == b.id() && r.reachable && r.name == "Bravo")
    });
    let rows = core.devices();
    let dante = rows.iter().find(|r| r.name == "Stage box").unwrap();
    assert_eq!(dante.kind, DeviceKind::Dante);
    assert!(dante.reachable);
    // A Dante device is patched in Dante Controller.
    assert!(matches!(
        core.set_feed(dante.id.clone(), 1, None),
        Err(CoreError::Refused { .. })
    ));
    // In name order.
    let names: Vec<&str> = rows.iter().map(|r| r.name.as_str()).collect();
    assert_eq!(names, ["Alpha", "Bravo", "Stage box"]);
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
        core.set_feed(rows[0].id.clone(), 1, None),
        Err(CoreError::Unreachable)
    );
    assert!(started.elapsed() < Duration::from_secs(4));
    // Twice is once.
    core.add_address("127.0.0.1".into(), port);
    assert_eq!(core.devices().len(), 1);
}

/// A write that runs out of time (the engine answers nothing for 4 s) is Unreachable, and does
/// not leave the mirror marked as being read again: the next pick, once the engine answers, is
/// made. The connection itself stays up through it.
#[test]
fn a_write_that_times_out_leaves_the_next_pick_free() {
    let dir = Folder::new("timeout");
    let face = Face::serve(&dir, "t.toml", "Slow", Mode::Normal);
    let core = phone(&dir);
    core.add_address("127.0.0.1".into(), face.port);
    let id = face.id();
    until("the engine is read", || {
        core.device(id.clone())
            .is_some_and(|d| !d.outputs.is_empty() && !d.outputs[0].groups.is_empty())
    });
    let option = core.device(id.clone()).unwrap().outputs[0].groups[0].options[0].clone();
    // The engine's face waits on its core, held here past WRITE_WAIT.
    let held = face.core.clone();
    let (taken_tx, taken_rx) = std::sync::mpsc::channel();
    let holder = std::thread::spawn(move || {
        let _core = lock(&held);
        taken_tx.send(()).unwrap();
        std::thread::sleep(Duration::from_secs(4));
    });
    taken_rx.recv().unwrap();
    let started = Instant::now();
    assert_eq!(
        core.set_feed(id.clone(), 2, Some(option.clone())),
        Err(CoreError::Unreachable)
    );
    assert!(started.elapsed() < Duration::from_millis(3_500));
    holder.join().unwrap();
    std::thread::sleep(Duration::from_millis(500));
    assert!(core.devices().iter().any(|r| r.id == id && r.reachable));
    // Not "being read again": the pick is planned and made.
    core.set_feed(id.clone(), 1, Some(option.clone())).unwrap();
    let d = core.device(id.clone()).unwrap();
    assert_eq!(d.outputs[0].current.as_ref(), Some(&option));
}

/// A device that answers every command "not implemented", subscriptions included, and answers
/// keep-alives: AES70 as a minimal device may speak it. It counts the connections it takes.
struct Refuser {
    port: u16,
    connections: Arc<std::sync::atomic::AtomicUsize>,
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

/// An engine the phone reached is remembered in its state: the next start mirrors it again
/// with no address given, and an address never reached is not remembered.
#[test]
fn an_engine_reached_once_is_mirrored_again_at_the_next_start() {
    let dir = Folder::new("known");
    let face = Face::serve(&dir, "a.toml", "Desk", Mode::Normal);
    let id = face.id();
    {
        let core = phone(&dir);
        core.add_address("127.0.0.1".into(), face.port);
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
        !core.devices().iter().any(|r| r.id == "192.0.2.1:65000"),
        "an address never reached is not remembered"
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
        core.add_address("127.0.0.1".into(), face.port);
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
    assert_eq!(core.pair(code).unwrap(), face.id());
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
        core.pair("anyway://engine?v=1&name=Gone&a=192.0.2.1:65000".into()),
        Err(CoreError::Refused {
            reason: "Gone did not answer at any address in its code".into()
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
        core.pair(format!(
            "anyway://engine?v=1&name=Printer&a=127.0.0.1:{port}"
        )),
        Err(CoreError::Refused {
            reason: "Printer did not answer at any address in its code".into()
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
                        let sdp = format!(
                            "v=0\r\no=- {sid} 0 IN IP4 198.51.100.1\r\ns={name}\r\nc=IN IP4 {group}\r\n\
                             t=0 0\r\nm=audio {port} RTP/AVP 98\r\na=rtpmap:98 L24/48000/{ch}\r\n\
                             a=ptime:1\r\na=ts-refclk:local\r\na=mediaclk:direct=0\r\n",
                            sid = spec.session_id,
                            name = spec.name,
                            group = spec.group,
                            port = spec.port,
                            ch = spec.sources.len(),
                        );
                        seen.lock().unwrap().opens.push((
                            spec.id,
                            spec.group,
                            spec.port,
                            spec.sources.clone(),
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
    core.add_address("127.0.0.1".into(), face.port);
    let stream = format!("{group}:{port}|Stage");
    until("the stream and its send are mirrored", || {
        core.streams().iter().any(|s| s.id == stream)
            && core
                .device(face.id())
                .is_some_and(|d| d.sends.iter().any(|s| s.send_name == "Stage"))
    });

    core.listen(stream.clone(), vec![1]).expect("listening");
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
    assert!(core.stats().is_some());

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
    core.add_address("127.0.0.1".into(), face.port);
    let stream = format!("{group}:{port}|Stage");
    until("the stream and its send are mirrored", || {
        core.streams().iter().any(|s| s.id == stream)
            && core
                .device(face.id())
                .is_some_and(|d| d.sends.iter().any(|s| s.send_name == "Stage"))
    });
    let said = core.listen(stream, vec![1]);
    assert!(
        matches!(&said, Err(CoreError::Refused { reason }) if reason.contains("has not started its send to the phone")),
        "{said:?}"
    );
    assert!(core.stats().is_none());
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
    core.add_address("127.0.0.1".into(), face.port);
    let stream = format!("{group}:{port}|Stage");
    until("the stream and its send are mirrored", || {
        core.streams().iter().any(|s| s.id == stream)
            && core
                .device(face.id())
                .is_some_and(|d| d.sends.iter().any(|s| s.send_name == "Stage"))
    });
    core.listen(stream, vec![1, 2]).expect("listening");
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
    until("played again", || core.stats().is_some());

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
    assert!(core.stats().is_none());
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
    let core = phone(dir);
    core.add_address("127.0.0.1".into(), face.port);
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
    core.listen(stream, vec![1, 2]).expect("listening");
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
    assert!(core.stats().is_some(), "still listening");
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
    let said = core.listen(stream, vec![1]);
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
    assert!(core.stats().is_none());
    until("no send to the phone is left", || {
        sends_to_phone(&core, &face) == 0
    });
}

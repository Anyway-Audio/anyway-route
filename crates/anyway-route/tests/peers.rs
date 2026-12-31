// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

//! Two whole engines on loopback pass the Dante output blocks to each other with no page (design
//! 7a): each with its face on TCP, as another engine of the chain reaches it, and its engine thread
//! as the program runs it. A controller makes the changes on the first engine only; the second's
//! `dante.toml` has them. What DNS-SD finds is given by hand, as the program's browser gives it.

use std::net::{Ipv4Addr, SocketAddr};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use anyway_control_client::{Call, Caller, Limits};
use anyway_control_net::controller::{connect_tcp, Client};
use anyway_route::core::control::face::numbers::{engine as en, objects};
use anyway_route::core::control::{self, Clock as FaceClock, Listen};
use anyway_route::core::core::{lock, Core, Identity, NewPatch, Shared, ENGINE_CAPS};
use anyway_route::core::network::FoundEngine;
use anyway_route::core::send_state::SendRules;
use anyway_route::core::store::Store;
use anyway_route::discover;
use anyway_route::engine::{Clock, Engine, EngineOptions};
use anyway_route::runner::Runner;
use anyway_route::send_runner::SessionSends;
use anyway_route::sink::{Sink, TestSink};
use anyway_stream::browse::Lookup;

/// The first look for other systems' blocks, which the face's clock is past from the start.
const LOOKED_MS: u64 = 40_000;

struct Dir(PathBuf);

impl Drop for Dir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

struct One {
    dir: Dir,
    core: Shared,
    aid: [u8; 16],
    at: SocketAddr,
    _engine: Engine,
}

fn one(rt: &tokio::runtime::Runtime, tag: &str, n: u8) -> One {
    let dir = std::env::temp_dir().join(format!("anyway-route-peers-{}-{tag}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let dir = Dir(dir);
    let core = Arc::new(Mutex::new(Core::open_with(
        Store::at(dir.0.join("patch.toml")),
        None,
        NewPatch {
            card: None,
            name: format!("Pi {n}"),
            device: None,
            outputs: (1..=2).map(|k| format!("Out {k}")).collect(),
            input_device: None,
            inputs: Vec::new(),
            send_name: String::new(),
        },
        SendRules::default(),
        true,
        0,
        1_000,
    )));
    let aid = [0x60 + n; 16];
    lock(&core).carry_lines(
        0,
        1_000,
        Identity {
            aid,
            caps: ENGINE_CAPS,
        },
        Ipv4Addr::LOCALHOST,
    );
    // The face's clock is past the first look; the engine's runs from its start.
    let start = Instant::now();
    let clock: FaceClock = Arc::new(move || {
        let ms = LOOKED_MS + start.elapsed().as_millis() as u64;
        (ms, 1_000 + ms)
    });
    let face = control::build(core.clone(), clock);
    let listen = Listen {
        tcp: SocketAddr::from((Ipv4Addr::LOCALHOST, 0)),
        web: None,
        core_web: None,
    };
    let served = rt.block_on(control::serve_on(face, listen)).unwrap();
    let at = served.server.bound()[0].addr;
    rt.spawn(served.server.run());
    let sink = TestSink::new(2, 48_000);
    let opener = Box::new(move || Ok(Box::new(sink.clone()) as Box<dyn Sink>));
    let interface = Ipv4Addr::LOCALHOST;
    let sends = SessionSends::new(interface, Box::new(|| Err("no input device".to_string())));
    let notify = served.notify;
    let engine = Engine::start(
        core.clone(),
        Runner::new(interface, opener),
        Box::new(sends),
        EngineOptions {
            interface,
            // Nothing is announced on loopback here: discovery finds nothing.
            lookup: Lookup::Dns {
                server: std::net::SocketAddrV4::new(Ipv4Addr::LOCALHOST, 9),
                domain: "anyway-route.test".into(),
            },
            discovery: None,
            tick_ms: 20,
            clock: Clock::new(),
            sends: SendRules::default(),
        },
        notify,
    )
    .unwrap();
    One {
        dir,
        core,
        aid,
        at,
        _engine: engine,
    }
}

fn found(o: &One) -> FoundEngine {
    FoundEngine {
        name: lock(&o.core).patch().name.clone(),
        address: o.at.to_string(),
        aid: o.aid,
        ..FoundEngine::default()
    }
}

fn file(o: &One) -> String {
    std::fs::read_to_string(o.dir.0.join("dante.toml")).unwrap_or_default()
}

fn until(what: &str, within: Duration, f: impl Fn() -> bool) -> Duration {
    let start = Instant::now();
    while !f() {
        assert!(start.elapsed() < within, "{what}: not within {within:?}");
        std::thread::sleep(Duration::from_millis(20));
    }
    start.elapsed()
}

async fn call<P, R>(c: &Client, method: anyway_control_client::model::MethodId, p: &P) -> R
where
    P: anyway_control_client::ocp1::Params,
    R: anyway_control_client::ocp1::Params + Send + 'static,
{
    let call = Call::new(objects::ENGINE, method, p, |n, bytes| {
        R::decode_params(n, bytes)
    });
    c.call(call).await.unwrap()
}

#[test]
fn two_engines_pass_a_change_with_no_page() {
    if discover::loopback().is_none() {
        return;
    }
    let rt = tokio::runtime::Runtime::new().unwrap();
    let a = one(&rt, "a", 1);
    let b = one(&rt, "b", 2);
    lock(&a.core).set_engines(1_000, vec![found(&b)]);
    lock(&b.core).set_engines(1_000, vec![found(&a)]);
    let c = rt.block_on(connect_tcp(a.at, Limits::default())).unwrap();
    let (uid,): ([u8; 16],) = rt.block_on(call(
        &c,
        en::ADD_DANTE_BLOCK,
        &("Stage amps".to_string(), 2u16, a.aid),
    ));
    // The second engine joins the chain, beside the block's home: the first passes them to it.
    let () = rt.block_on(call(&c, en::SET_DANTE_CHAIN, &(vec![a.aid, b.aid],)));
    until("the blocks passed on", Duration::from_secs(3), || {
        file(&b).contains("Stage amps")
    });
    let () = rt.block_on(call(
        &c,
        en::RENAME_DANTE_BLOCK,
        &(uid, "Foyer".to_string()),
    ));
    let took = until("the rename passed on", Duration::from_secs(3), || {
        file(&b).contains("Foyer")
    });
    eprintln!("the rename was in the other's dante.toml after {took:?}");
    let digest = |o: &One| lock(&o.core).presence().digest;
    until("both hold one document", Duration::from_secs(3), || {
        digest(&a) == digest(&b)
    });
}

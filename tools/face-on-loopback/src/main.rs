// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! Serves Cielo's AES70 face over a bare core, on 127.0.0.1 only: no engine, no sound device,
//! no stream is joined or sent, nothing listens on a network interface. For running
//! `scripts/bench.py` (and any AES70 controller) against the face anywhere, as a check that
//! the face answers the same before and after a change.
//!
//! Usage: face-on-loopback PORT FOLDER
//!
//! The patch file is FOLDER/patch.toml, made if missing, with 8 outputs and 8 inputs and no
//! send. Prints "ready 127.0.0.1:PORT" once it listens. Stops when killed.

use std::net::{Ipv4Addr, SocketAddr};
use std::path::PathBuf;
use std::process::ExitCode;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use cielo_core::control;
use cielo_core::core::{Core, NewPatch};
use cielo_core::send_state::SendRules;
use cielo_core::store::Store;

#[tokio::main(flavor = "current_thread")]
async fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let (port, folder) = match args.as_slice() {
        [port, folder] => match port.parse::<u16>() {
            Ok(port) => (port, PathBuf::from(folder)),
            Err(_) => return usage(),
        },
        _ => return usage(),
    };
    let core = Core::open_with(
        Store::at(folder.join("patch.toml")),
        None,
        NewPatch {
            name: "Face on loopback".into(),
            device: None,
            outputs: (1..=8).map(|n| format!("Out {n}")).collect(),
            input_device: Some("Loopback input".into()),
            inputs: (1..=8).map(|n| format!("In {n}")).collect(),
            send_name: String::new(),
        },
        SendRules::default(),
        true,
        0,
        1_000,
    );
    let core = Arc::new(Mutex::new(core));
    let start = Instant::now();
    let clock: control::Clock = Arc::new(move || {
        let now_ms = start.elapsed().as_millis() as u64;
        let unix_ms = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |d| d.as_millis() as u64);
        (now_ms, unix_ms)
    });
    let face = control::build(core.clone(), clock.clone());
    let addr = SocketAddr::from((Ipv4Addr::LOCALHOST, port));
    let (server, notify) = match control::serve(face, core.clone(), addr).await {
        Ok(served) => served,
        Err(e) => {
            eprintln!("face-on-loopback: cannot listen on {addr}: {e}");
            return ExitCode::FAILURE;
        }
    };
    println!("ready {addr}");
    // What the engine's pass does for the core, less the engine: its timers run, and what it
    // asks the runner to do is dropped.
    tokio::spawn(async move {
        loop {
            tokio::time::sleep(Duration::from_millis(100)).await;
            let (now_ms, unix_ms) = clock();
            let waiting = {
                let mut c = control::lock(&core);
                c.tick(now_ms, unix_ms);
                c.take_actions();
                c.take_send_actions();
                c.has_notices()
            };
            if waiting {
                notify();
            }
        }
    });
    match server.run().await {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("face-on-loopback: {e}");
            ExitCode::FAILURE
        }
    }
}

fn usage() -> ExitCode {
    eprintln!("usage: face-on-loopback PORT FOLDER");
    ExitCode::from(2)
}

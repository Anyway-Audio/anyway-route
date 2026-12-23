// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

//! The engine's levels to a real AES70 controller over loopback: measured only while it
//! watches, told at a fixed rate, and in the order of the endpoints it was last told.

#![cfg(unix)]

use std::net::{Ipv4Addr, SocketAddr};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use anyway_control_client::model::{oca_numeric_observer_list as ol, OcaObservationListEventData};
use anyway_control_client::ocp1::from_bytes;
use anyway_control_client::Limits;
use anyway_control_net::controller::connect_ws;
use anyway_control_net::web::WebOptions;
use anyway_route_core::control::face::numbers::roles;
use anyway_route_core::control::{self, Clock, Listen};
use anyway_route_core::core::{lock, Core, NewPatch, NewSend, Shared};
use anyway_route_core::levels::{Level, LevelPlan, LevelSource, MeterFrame};
use anyway_route_core::send_state::SendRules;
use anyway_route_core::store::Store;

const PATIENCE: Duration = Duration::from_secs(20);

/// Measures each send channel at -ID.channel dBFS, so that a level says whose it is.
#[derive(Default)]
struct Fake {
    on: Arc<AtomicBool>,
    reads: Arc<AtomicUsize>,
}

fn says(id: u32, channel: usize) -> f32 {
    -(id as f32 + channel as f32 / 10.0)
}

impl LevelSource for Fake {
    fn watch(&mut self, on: bool) {
        self.on.store(on, Ordering::Relaxed);
    }
    fn read(&mut self, plan: &LevelPlan) -> MeterFrame {
        self.reads.fetch_add(1, Ordering::Relaxed);
        let mut frame = plan.unmeasured();
        for ((id, _), channels) in plan.sends.iter().zip(&mut frame.sends) {
            for (ch, l) in channels.iter_mut().enumerate() {
                let db = says(*id, ch);
                *l = Some(Level::new(db, db - 3.0));
            }
        }
        frame
    }
}

struct Folder(std::path::PathBuf);

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn add_send(core: &Shared, name: &str, sources: Vec<u16>) -> u32 {
    lock(core)
        .add_send(
            0,
            0,
            NewSend {
                name: name.into(),
                sources,
                enabled: false,
            },
        )
        .unwrap()
}

#[test]
fn a_controller_that_watches_gets_the_levels_ten_times_a_second_and_one_that_does_not_costs_none() {
    let dir = Folder(std::env::temp_dir().join(format!("anyway-levels-{}", std::process::id())));
    let _ = std::fs::remove_dir_all(&dir.0);
    std::fs::create_dir_all(&dir.0).unwrap();
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    rt.block_on(async {
        let core: Shared = Arc::new(Mutex::new(Core::open_with(
            Store::at(dir.0.join("patch.toml")),
            None,
            NewPatch {
                card: None,
                name: "Levels test".into(),
                device: None,
                outputs: (1..=4).map(|n| format!("Out {n}")).collect(),
                input_device: None,
                inputs: (1..=8).map(|n| format!("In {n}")).collect(),
                send_name: String::new(),
            },
            SendRules::default(),
            true,
            0,
            1_000,
        )));
        let first = add_send(&core, "One", vec![1, 2]);
        let start = std::time::Instant::now();
        let clock: Clock = Arc::new(move || {
            let ms = start.elapsed().as_millis() as u64;
            (ms, 1_000 + ms)
        });
        let fake = Fake::default();
        let (on, reads) = (fake.on.clone(), fake.reads.clone());
        let face = control::build(core.clone(), clock).with_levels(Box::new(fake));
        let tree = face.device.tree();
        let list = |role: &str| {
            tree.objects()
                .find(|o| tree.role(*o) == Some(role))
                .expect(role)
        };
        let (sends, inputs) = (list(roles::SEND_LEVELS), list(roles::INPUT_LEVELS));
        let local = SocketAddr::from((Ipv4Addr::LOCALHOST, 0));
        let served = control::serve_on(
            face,
            Listen {
                tcp: local,
                web: None,
                core_web: Some((local, WebOptions::device_core())),
            },
        )
        .await
        .unwrap();
        let ws = served.server.bound()[1].addr;
        tokio::spawn(served.server.run());

        // A controller that is there and does not watch: nothing is measured.
        let client = connect_ws(&format!("ws://{ws}/"), Limits::default())
            .await
            .expect("connects");
        tokio::time::sleep(Duration::from_millis(700)).await;
        assert!(!on.load(Ordering::Relaxed));
        assert_eq!(reads.load(Ordering::Relaxed), 0);

        let mut heard = client
            .subscribe(sends, ol::EVENT_OBSERVATION)
            .await
            .expect("subscribes");
        let mut heard_inputs = client
            .subscribe(inputs, ol::EVENT_OBSERVATION)
            .await
            .expect("subscribes");
        let mut next = async || -> Vec<f64> {
            let n = tokio::time::timeout(PATIENCE, heard.next())
                .await
                .expect("in time")
                .expect("told")
                .expect("none lost");
            from_bytes::<OcaObservationListEventData>(&n.data)
                .unwrap()
                .reading
        };
        // The first told may be from before anything was measured: not known, never a level.
        let mut got = next().await;
        while got[0].is_nan() {
            got = next().await;
        }
        let peak = |id, ch| f64::from(says(id, ch));
        assert_eq!(got.len(), 4);
        assert_eq!((got[0], got[2]), (peak(first, 0), peak(first, 1)));
        assert!(on.load(Ordering::Relaxed));
        let before = std::time::Instant::now();
        for _ in 0..20 {
            next().await;
        }
        let took = before.elapsed();
        assert!(took >= Duration::from_millis(1_700), "{took:?} for 20");
        // The inputs are not measured, and are told so.
        let n = tokio::time::timeout(PATIENCE, heard_inputs.next())
            .await
            .unwrap()
            .unwrap()
            .unwrap();
        let all = from_bytes::<OcaObservationListEventData>(&n.data).unwrap();
        assert_eq!(all.reading.len(), 16);
        assert!(all.reading.iter().all(|v| v.is_nan()));

        // Another send, and the first taken away: every level told is of the send in its place.
        let second = add_send(&core, "Two", vec![3]);
        let mut got = next().await;
        while got.len() == 4 {
            assert!(got[0].is_nan() || got[0] == peak(first, 0));
            got = next().await;
        }
        assert_eq!(got.len(), 6);
        while got[4].is_nan() {
            got = next().await;
        }
        assert_eq!((got[0], got[4]), (peak(first, 0), peak(second, 0)));
        lock(&core).remove_send(0, 0, first).unwrap();
        while got.len() == 6 {
            assert!(got[4].is_nan() || got[4] == peak(second, 0));
            got = next().await;
        }
        assert_eq!(got.len(), 2);
        while got[0].is_nan() {
            got = next().await;
        }
        assert_eq!(got[0], peak(second, 0));

        // It goes: the measuring ends.
        drop(client);
        drop(heard_inputs);
        let ended = std::time::Instant::now();
        while on.load(Ordering::Relaxed) {
            assert!(ended.elapsed() < PATIENCE, "still measured");
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        let reads_then = reads.load(Ordering::Relaxed);
        tokio::time::sleep(Duration::from_millis(500)).await;
        assert_eq!(reads.load(Ordering::Relaxed), reads_then);
    });
}

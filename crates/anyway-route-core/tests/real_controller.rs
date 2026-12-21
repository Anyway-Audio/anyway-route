// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

//! The face, driven by a real AES70 controller over the device core's WebSocket listener on
//! 127.0.0.1 (as every controller reaches an Anyway device, port 65001 in the program): Primo
//! Mobile's `anyway-control-client` with `anyway-control-net`'s client, not the device-side peer
//! the engine's own tests use. A bare core, no engine, no sound device, no stream and no
//! multicast: only the listeners on loopback and a client. What a person's controller does
//! first: connect, find the objects by role, list the endpoints, add one, change its channel
//! map, read the counters and the history, and hear a new history line announced.

#![cfg(unix)]

use std::net::{Ipv4Addr, SocketAddr};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use anyway_control_client::generated::OcaMediaTransportApplicationProxy;
use anyway_control_client::model::{
    OcaIODirection, OcaMediaStreamCastMode, OcaMediaStreamEndpoint, OcaMediaStreamEndpointState,
    OcaMultiMap, OcaPortID, OcaSecurityType,
};
use anyway_control_client::ocp1::{Decode, Params, Reader};
use anyway_control_client::{generic, Call, Caller, Limits};
use anyway_control_net::controller::{connect_ws, Client};
use anyway_control_net::web::WebOptions;
use anyway_route_core::control::face::adaptation::{self, Adaptation};
use anyway_route_core::control::face::numbers::{device as d, roles};
use anyway_route_core::control::face::transport;
use anyway_route_core::control::face::wire::HistoryEntry;
use anyway_route_core::control::{self, Clock, Listen};
use anyway_route_core::core::{lock, Core, NewPatch, Shared};
use anyway_route_core::send_state::SendRules;
use anyway_route_core::store::Store;

/// Long enough never to pass on a healthy run.
const PATIENCE: Duration = Duration::from_secs(20);

struct Folder(std::path::PathBuf);

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn folder(tag: &str) -> Folder {
    let d = std::env::temp_dir().join(format!(
        "anyway-route-real-controller-{}-{tag}",
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    Folder(d)
}

async fn soon<T>(what: &str, fut: impl std::future::Future<Output = T>) -> T {
    tokio::time::timeout(PATIENCE, fut)
        .await
        .unwrap_or_else(|_| panic!("{what}: no outcome in time"))
}

/// The face on `127.0.0.1:0` over a core with four outputs and no subscription: the device
/// core's WebSocket URL, the transport's and AnywayDevice's object numbers, the core, and the
/// function the engine calls when notices wait.
async fn serve(dir: &Folder) -> (String, u32, u32, Shared, Box<dyn Fn() + Send>) {
    let core = Arc::new(Mutex::new(Core::open_with(
        Store::at(dir.0.join("patch.toml")),
        None,
        NewPatch {
            card: None,
            name: "Real controller test".into(),
            device: None,
            outputs: (1..=4).map(|n| format!("Out {n}")).collect(),
            input_device: None,
            inputs: Vec::new(),
            send_name: String::new(),
        },
        SendRules::default(),
        true,
        0,
        1_000,
    )));
    let start = std::time::Instant::now();
    let clock: Clock = Arc::new(move || {
        let ms = start.elapsed().as_millis() as u64;
        (ms, 1_000 + ms)
    });
    let face = control::build(core.clone(), clock);
    let (transport, device) = (face.objects.transport.ono(), face.objects.device.ono());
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
    .expect("the face binds on loopback");
    let ws = served.server.bound()[1].addr;
    assert!(ws.ip().is_loopback());
    tokio::spawn(served.server.run());
    (
        format!("ws://{ws}/"),
        transport,
        device,
        core,
        served.notify,
    )
}

/// An input endpoint (a subscription) to the stream `name`, taking stream channel 1 to output 1.
fn endpoint(name: &str) -> OcaMediaStreamEndpoint {
    OcaMediaStreamEndpoint {
        id_internal: 0,
        id_external: Vec::new(),
        direction: OcaIODirection::Input,
        user_label: "Desk".to_string(),
        network_assignment_i_ds: Vec::new(),
        stream_mode_capability_i_ds: Vec::new(),
        clock_o_no: 0,
        channel_map_dynamic: true,
        channel_map: map(&[(1, 1)]),
        alignment_level: 0.0,
        current_stream_mode: transport::no_stream_mode(),
        security_type: OcaSecurityType::None,
        stream_cast_mode: OcaMediaStreamCastMode::Unknown,
        adaptation_data: adaptation::write(&Adaptation {
            name: name.to_string(),
            identity: None,
            sdp: None,
        }),
        redundant_set_id: 0,
    }
}

/// A channel map of (stream channel, output) pairs.
fn map(pairs: &[(u16, u16)]) -> OcaMultiMap<u16, OcaPortID> {
    OcaMultiMap(
        pairs
            .iter()
            .map(|&(channel, output)| {
                (
                    channel,
                    OcaPortID {
                        direction: OcaIODirection::Output,
                        index: output,
                    },
                )
            })
            .collect(),
    )
}

/// AnywayDevice's GetHistory, as a controller with no generated proxy for it writes it: a raw
/// call, the answer decoded with the same types the face encodes.
fn history(device: u32, count: u16) -> Call<Vec<HistoryEntry>> {
    Call::new(device, d::GET_HISTORY, &(count,), |n, bytes| {
        <(Vec<HistoryEntry>,) as Params>::decode_params(n, bytes).map(|(lines,)| lines)
    })
}

#[test]
fn a_real_controller_patches_the_face_over_loopback_tcp() {
    let dir = folder("patch");
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    rt.block_on(async {
        let (url, transport_ono, device_ono, core, notify) = serve(&dir).await;
        let client: Client = soon("connect", connect_ws(&url, Limits::default()))
            .await
            .expect("connects");

        // It finds the two objects by their roles, as a controller that knows nothing of the
        // device would.
        assert_eq!(
            soon("role", client.call(generic::role_of(transport_ono)))
                .await
                .unwrap(),
            roles::STREAMS
        );
        assert_eq!(
            soon("role", client.call(generic::role_of(device_ono)))
                .await
                .unwrap(),
            roles::DEVICE
        );

        // No endpoint to begin with.
        let app: OcaMediaTransportApplicationProxy<Client> = client.object(transport_ono);
        assert!(soon("list", app.get_endpoints()).await.unwrap().is_empty());

        // Hear of new history lines.
        let mut heard = soon(
            "subscribe",
            client.subscribe(device_ono, d::EVENT_HISTORY_ADDED),
        )
        .await
        .expect("subscribes to the history event");

        // AddEndpoint: a subscription, enabled.
        let added = soon(
            "add",
            app.add_endpoint(
                endpoint("example stream"),
                OcaMediaStreamEndpointState::Running,
            ),
        )
        .await
        .expect("the endpoint is added");
        assert_eq!(added.id_internal, 1);
        assert_eq!(added.user_label, "Desk");
        let listed = soon("list", app.get_endpoints()).await.unwrap();
        assert_eq!(listed.len(), 1);
        assert_eq!(listed[0].id_internal, 1);
        assert!(soon("statuses", app.get_endpoint_statuses())
            .await
            .unwrap()
            .0
            .iter()
            .any(|(id, _)| *id == 1));

        // SetEndpointChannelMap: both stream channels, to outputs 3 and 4. The patch the core
        // holds, which is what the file saves, says the same.
        let want = map(&[(1, 3), (2, 4)]);
        soon("map", app.set_endpoint_channel_map(1, want.clone()))
            .await
            .expect("the map is set");
        assert_eq!(
            soon("get", app.get_endpoint(1)).await.unwrap().channel_map,
            want
        );
        {
            let core = lock(&core);
            let held: Vec<(u16, u16)> = core.patch().subscriptions[0]
                .map
                .iter()
                .map(|m| (m.channel, m.output))
                .collect();
            assert_eq!(held, [(1, 3), (2, 4)]);
        }
        assert!(
            std::fs::read_to_string(dir.0.join("patch.toml"))
                .unwrap()
                .contains("example stream"),
            "the change is in the patch file before the answer"
        );

        // The standard counter set of the subscription's endpoint: four counters, nothing
        // counted (no engine runs).
        let set = soon("counters", app.get_endpoint_counter_set(1))
            .await
            .expect("counters");
        assert_eq!(set.counters.len(), 4);
        assert!(set.counters.iter().all(|c| c.value == 0), "{set:?}");

        // The history says what happened to the subscription (with no engine, that it is
        // missing), newest first.
        let lines = soon("history", client.call(history(device_ono, 50)))
            .await
            .expect("history");
        assert!(
            lines
                .iter()
                .any(|l| l.endpoint == 1 && l.line == "missing: not announced yet; still looking"),
            "{lines:?}"
        );
        assert!(
            lines.windows(2).all(|w| w[0].seq > w[1].seq),
            "newest first: {lines:?}"
        );
        // And it is announced: the engine calls `notify` when notices wait, and here the test
        // is the engine.
        notify();
        let first = soon("announced", heard.next())
            .await
            .expect("the connection is open")
            .expect("not lagged");
        assert_eq!(first.emitter, device_ono);
        assert_eq!(first.event, d::EVENT_HISTORY_ADDED);
        let announced =
            HistoryEntry::decode(&mut Reader::new(&first.data)).expect("a history line");
        assert!(
            lines.iter().any(|l| l.seq == announced.seq),
            "{announced:?} is in {lines:?}"
        );

        // DeleteEndpoint leaves none.
        soon("delete", app.delete_endpoint(1)).await.unwrap();
        assert!(soon("list", app.get_endpoints()).await.unwrap().is_empty());
        client.close();
    });
}

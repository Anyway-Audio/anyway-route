// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! The face, driven by a real AES70 controller over TCP on 127.0.0.1: Primo Mobile's
//! `aes70-controller` with `aes70-net`'s client, not the device-side peer the engine's own tests
//! use. A bare core, no engine, no sound device, no stream and no multicast: only a listener on
//! loopback and a client of it. What a person's controller does first: connect, find the objects,
//! list the endpoints, add one, change its channel map, read the counters and the history, and
//! hear a new history line announced.

#![cfg(unix)]

use std::net::{Ipv4Addr, SocketAddr};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use aes70_controller::generated::OcaMediaTransportApplicationProxy;
use aes70_controller::model::{
    OcaIODirection, OcaMediaStreamCastMode, OcaMediaStreamEndpoint, OcaMediaStreamEndpointState,
    OcaMultiMap, OcaPortID, OcaSecurityType,
};
use aes70_controller::ocp1::{Decode, Params, Reader};
use aes70_controller::{generic, Call, Caller, Limits};
use aes70_net::controller::{connect_tcp, Client};
use cielo_core::control::adaptation::{self, Adaptation};
use cielo_core::control::extension::{
    self, CounterEntry, HistoryEntry, EVENT_HISTORY_ADDED, GET_COUNTERS, GET_HISTORY,
};
use cielo_core::control::{self, transport, Clock};
use cielo_core::core::{lock, Core, NewPatch, Shared};
use cielo_core::send_state::SendRules;
use cielo_core::store::Store;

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
        "cielo-real-controller-{}-{tag}",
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

/// The face on `127.0.0.1:0` over a core with four outputs and no subscription: its address,
/// the transport's and the extension's object numbers, the core, and the function the engine
/// calls when notices wait.
async fn serve(dir: &Folder) -> (SocketAddr, u32, u32, Shared, Box<dyn Fn() + Send>) {
    let core = Arc::new(Mutex::new(Core::open_with(
        Store::at(dir.0.join("patch.toml")),
        None,
        NewPatch {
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
    let (transport, extension) = (face.transport.ono(), face.extension.ono());
    let local = SocketAddr::from((Ipv4Addr::LOCALHOST, 0));
    let (server, notify) = control::serve(face, core.clone(), local)
        .await
        .expect("the face binds on loopback");
    let addr = server.local_addr();
    assert!(addr.ip().is_loopback());
    tokio::spawn(server.run());
    (addr, transport, extension, core, notify)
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

/// The extension's GetHistory, as a controller with no generated proxy for it writes it: a raw
/// call, the answer decoded with the same types the face encodes.
fn history(extension: u32, count: u16) -> Call<Vec<HistoryEntry>> {
    Call::new(extension, GET_HISTORY, &(count,), |n, bytes| {
        <(Vec<HistoryEntry>,) as Params>::decode_params(n, bytes).map(|(lines,)| lines)
    })
}

fn counters(extension: u32) -> Call<Vec<CounterEntry>> {
    Call::new(extension, GET_COUNTERS, &(), |n, bytes| {
        <(Vec<CounterEntry>,) as Params>::decode_params(n, bytes).map(|(c,)| c)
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
        let (addr, transport_ono, extension_ono, core, notify) = serve(&dir).await;
        let client: Client = soon("connect", connect_tcp(addr, Limits::default()))
            .await
            .expect("connects");

        // It finds the two objects by their roles, as a controller that knows nothing of the
        // device would.
        assert_eq!(
            soon("role", client.call(generic::role_of(transport_ono)))
                .await
                .unwrap(),
            transport::ROLE
        );
        assert_eq!(
            soon("role", client.call(generic::role_of(extension_ono)))
                .await
                .unwrap(),
            extension::ROLE
        );

        // No endpoint to begin with.
        let app: OcaMediaTransportApplicationProxy<Client> = client.object(transport_ono);
        assert!(soon("list", app.get_endpoints()).await.unwrap().is_empty());

        // Hear of new history lines.
        let mut heard = soon(
            "subscribe",
            client.subscribe(extension_ono, EVENT_HISTORY_ADDED),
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

        // GetCounters: one entry for the subscription, nothing received (no engine runs).
        let counts = soon("counters", client.call(counters(extension_ono)))
            .await
            .expect("counters");
        assert_eq!(counts.len(), 1);
        assert_eq!(counts[0].endpoint, 1);
        assert_eq!(counts[0].since_start.received, 0);
        assert_eq!(counts[0].since_start.lost, 0);

        // The history says what happened to the subscription (with no engine, that it is
        // missing), oldest first.
        let lines = soon("history", client.call(history(extension_ono, 50)))
            .await
            .expect("history");
        assert!(
            lines.iter().any(|l| l.endpoint == 1 && l.line == "missing"),
            "{lines:?}"
        );
        assert!(
            lines.windows(2).all(|w| w[0].seq < w[1].seq),
            "in order: {lines:?}"
        );
        // And it is announced: the engine calls `notify` when notices wait, and here the test
        // is the engine.
        notify();
        let first = soon("announced", heard.next())
            .await
            .expect("the connection is open")
            .expect("not lagged");
        assert_eq!(first.emitter, extension_ono);
        assert_eq!(first.event, EVENT_HISTORY_ADDED);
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

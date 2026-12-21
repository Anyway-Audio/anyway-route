// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

//! A send to a controller's own unicast address, as a phone that cannot receive multicast asks
//! for one: over OCP.1 on loopback TCP, with `anyway-control-net`'s client. The send is the
//! session's: it is held while the session is open, never written to the patch file, and ends
//! once the session closes. A bare core, no engine, no sound device and nothing sent.

use std::net::{Ipv4Addr, SocketAddr};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use anyway_control_client::generated::OcaMediaTransportApplicationProxy;
use anyway_control_client::model::{
    OcaIODirection, OcaMediaStreamCastMode, OcaMediaStreamEndpoint, OcaMediaStreamEndpointState,
    OcaMultiMap, OcaPortID, OcaSecurityType,
};
use anyway_control_client::Limits;
use anyway_control_net::controller::{connect_tcp, Client};
use anyway_route_core::control::face::numbers::objects;
use anyway_route_core::control::face::transport;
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
        "anyway-route-unicast-send-{}-{tag}",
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

/// The face over TCP on `127.0.0.1:0`, a core with two inputs: its address and the core.
async fn serve(dir: &Folder) -> (SocketAddr, Shared) {
    let core = Arc::new(Mutex::new(Core::open_with(
        Store::at(dir.0.join("patch.toml")),
        None,
        NewPatch {
            name: "Unicast send test".into(),
            device: None,
            outputs: vec!["Out 1".into()],
            input_device: Some("Example Input".into()),
            inputs: vec!["In 1".into(), "In 2".into()],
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
    let served = control::serve_on(
        face,
        Listen {
            tcp: SocketAddr::from((Ipv4Addr::LOCALHOST, 0)),
            web: None,
            core_web: None,
        },
    )
    .await
    .expect("the face binds on loopback");
    let tcp = served.server.bound()[0].addr;
    tokio::spawn(served.server.run());
    (tcp, core)
}

/// An output endpoint of inputs 1 and 2 named `name`, its adaptation data asking for `group`.
fn send_to(name: &str, group: &str) -> OcaMediaStreamEndpoint {
    let input = |index| OcaPortID {
        direction: OcaIODirection::Input,
        index,
    };
    OcaMediaStreamEndpoint {
        id_internal: 0,
        id_external: Vec::new(),
        direction: OcaIODirection::Output,
        user_label: name.to_string(),
        network_assignment_i_ds: Vec::new(),
        stream_mode_capability_i_ds: Vec::new(),
        clock_o_no: 0,
        channel_map_dynamic: true,
        channel_map: OcaMultiMap(vec![(1, input(1)), (2, input(2))]),
        alignment_level: 0.0,
        current_stream_mode: transport::no_stream_mode(),
        security_type: OcaSecurityType::None,
        stream_cast_mode: OcaMediaStreamCastMode::Unknown,
        adaptation_data: format!("anyway-route-send 1\nname: {name}\ngroup: {group}\n")
            .into_bytes(),
        redundant_set_id: 0,
    }
}

/// The sends the core holds, as (name, group, port).
fn sends(core: &Shared) -> Vec<(String, Ipv4Addr, u16)> {
    lock(core)
        .patch()
        .sends
        .iter()
        .map(|s| (s.name.clone(), s.group, s.port))
        .collect()
}

#[test]
fn a_send_to_the_controllers_own_address_ends_with_its_session() {
    let dir = folder("session");
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    rt.block_on(async {
        let (tcp, core) = serve(&dir).await;
        assert!(sends(&core).is_empty());

        // A multicast send of its own, and a unicast one to itself (loopback is the
        // controller's own address here), at the port it listens on.
        let client: Client = soon("connect", connect_tcp(tcp, Limits::default()))
            .await
            .expect("connects");
        let app: OcaMediaTransportApplicationProxy<Client> = client.object(objects::STREAMS);
        let running = OcaMediaStreamEndpointState::Running;
        soon("add", app.add_endpoint(send_to("Desk", ""), running))
            .await
            .expect_err("an empty group line is malformed");
        let desk = soon(
            "add",
            app.add_endpoint(send_to("Desk", "239.69.10.20"), running),
        )
        .await
        .expect("a multicast send");
        assert_eq!(desk.stream_cast_mode, OcaMediaStreamCastMode::Multicast);
        let phone = soon(
            "add",
            app.add_endpoint(send_to("Phone", "127.0.0.1:50004"), running),
        )
        .await
        .expect("a send to its own address");
        assert_eq!(phone.stream_cast_mode, OcaMediaStreamCastMode::Unicast);
        let data = String::from_utf8(phone.adaptation_data.clone()).unwrap();
        assert!(data.contains("\ngroup: 127.0.0.1:50004\n"), "{data}");
        // (A session on loopback may administer the engine, so it could name another host's
        // address too; the own-address rule for one that may not is the control tests'.)

        let held = sends(&core);
        assert_eq!(held.len(), 2, "{held:?}");
        assert_eq!(
            held[1],
            ("Phone".to_string(), Ipv4Addr::LOCALHOST, 50004),
            "{held:?}"
        );
        // The file holds the multicast send only, the unicast one being the session's.
        let file = std::fs::read_to_string(dir.0.join("patch.toml")).unwrap();
        assert!(file.contains("Desk") && !file.contains("Phone"), "{file}");

        // Held while the session is open (the engine checks every second).
        tokio::time::sleep(control::SESSION_SWEEP * 2).await;
        assert_eq!(sends(&core).len(), 2);

        // The session closes: the unicast send ends, said in the history; the other stays.
        client.close();
        soon("the send ends", async {
            while sends(&core).len() != 1 {
                tokio::time::sleep(Duration::from_millis(50)).await;
            }
        })
        .await;
        assert_eq!(sends(&core)[0].0, "Desk");
        let lines: Vec<String> = lock(&core)
            .history()
            .newest(50)
            .into_iter()
            .map(|e| e.line)
            .collect();
        let said = lines.iter().any(|l| {
            l.starts_with("send \"Phone\" to 127.0.0.1:50004 ended: the session from 127.0.0.1:")
                && l.ends_with(" is no longer open")
        });
        assert!(said, "the history says why the send ended: {lines:?}");
    });
}

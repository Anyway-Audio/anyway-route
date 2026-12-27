// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

//! The face served with a web listener (`control::serve_on`) on 127.0.0.1: the page's files over
//! HTTP, and the face over AES70 on a WebSocket, as the routing page reaches it, beside OCP.1
//! over TCP and the device core's WebSocket listener (with its `GET /sdp/<endpoint>`). A bare
//! core, no engine, no sound device, no multicast.

use std::net::{Ipv4Addr, SocketAddr};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use anyway_control_client::{generic, Caller, Limits};
use anyway_control_net::controller::{connect_tcp, connect_ws};
use anyway_control_net::device::ListenerKind;
use anyway_control_net::web::{File, SdpSource, WebOptions};
use anyway_route_core::control::{self, Clock, Listen};
use anyway_route_core::core::{lock, Core, NewPatch};
use anyway_route_core::send_state::{LinkKind, PtpState, SendReport, SendRules};
use anyway_route_core::store::Store;
use tokio::io::{AsyncReadExt, AsyncWriteExt};

const PATIENCE: Duration = Duration::from_secs(20);

static FILES: &[File] = &[File::new(
    "/index.html",
    "text/html; charset=utf-8",
    b"<!doctype html><title>Routing</title>",
)];

struct Folder(std::path::PathBuf);

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn folder(tag: &str) -> Folder {
    let d = std::env::temp_dir().join(format!(
        "anyway-route-web-listener-{}-{tag}",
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

/// One HTTP/1.1 GET of `path` with `Host` set to the listener's address: the whole answer.
async fn get(addr: SocketAddr, path: &str) -> String {
    let mut s = tokio::net::TcpStream::connect(addr).await.unwrap();
    let head = format!("GET {path} HTTP/1.1\r\nHost: {addr}\r\nConnection: close\r\n\r\n");
    s.write_all(head.as_bytes()).await.unwrap();
    let mut answer = Vec::new();
    s.read_to_end(&mut answer).await.unwrap();
    String::from_utf8_lossy(&answer).into_owned()
}

#[test]
fn the_web_listener_serves_the_page_and_the_face_over_websocket() {
    let dir = folder("serve");
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    rt.block_on(async {
        let core = Arc::new(Mutex::new(Core::open_with(
            Store::at(dir.0.join("patch.toml")),
            None,
            NewPatch {
                card: None,
                name: "Web listener test".into(),
                device: None,
                outputs: vec!["Out 1".into(), "Out 2".into()],
                input_device: None,
                inputs: Vec::new(),
                send_name: String::new(),
            },
            SendRules::default(),
            true,
            0,
            1_000,
        )));
        let clock: Clock = Arc::new(|| (0, 1_000));
        let face = control::build(core.clone(), clock);
        let device_ono = face.objects.device.ono();
        let loopback = SocketAddr::from((Ipv4Addr::LOCALHOST, 0));
        let sdp_core = core.clone();
        let sdp = SdpSource::new(move |e| control::send_sdp(&sdp_core, e));
        let served = control::serve_on(
            face,
            Listen {
                tcp: loopback,
                web: Some((loopback, WebOptions::new(FILES).private())),
                core_web: Some((loopback, WebOptions::device_core().with_sdp(sdp))),
            },
        )
        .await
        .expect("every listener binds on loopback");
        let bound = served.server.bound().to_vec();
        assert_eq!(bound.len(), 3);
        assert_eq!(bound[0].kind, ListenerKind::Tcp);
        assert_eq!(bound[1].kind, ListenerKind::WebSocket);
        assert_eq!(bound[2].kind, ListenerKind::WebSocket);
        let (tcp, web, core_ws) = (bound[0].addr, bound[1].addr, bound[2].addr);
        tokio::spawn(served.server.run());

        // The page's file, at / and by its name.
        for path in ["/", "/index.html"] {
            let answer = soon("get", get(web, path)).await;
            assert!(answer.starts_with("HTTP/1.1 200"), "{path}: {answer}");
            assert!(answer.ends_with("<title>Routing</title>"), "{answer}");
        }
        assert!(soon("get", get(web, "/nothing.js"))
            .await
            .starts_with("HTTP/1.1 404"));

        // The face over WebSocket, as a page reaches it, and over TCP: one device.
        let ws = soon("ws", connect_ws(&format!("ws://{web}/"), Limits::default()))
            .await
            .expect("the WebSocket opens");
        assert_eq!(
            soon("role", ws.call(generic::role_of(device_ono)))
                .await
                .unwrap(),
            "Anyway Device"
        );
        let over_tcp = soon("tcp", connect_tcp(tcp, Limits::default()))
            .await
            .expect("connects over TCP");
        assert_eq!(
            soon("role", over_tcp.call(generic::role_of(device_ono)))
                .await
                .unwrap(),
            "Anyway Device"
        );
        // The device core's listener: the same device, no page, and a send's SDP by its
        // endpoint (none here).
        let over_core = soon(
            "core ws",
            connect_ws(&format!("ws://{core_ws}/"), Limits::default()),
        )
        .await
        .expect("the device core's WebSocket opens");
        assert_eq!(
            soon("role", over_core.call(generic::role_of(device_ono)))
                .await
                .unwrap(),
            "Anyway Device"
        );
        assert!(soon("get", get(core_ws, "/index.html"))
            .await
            .starts_with("HTTP/1.1 404"));
        assert!(soon("sdp", get(core_ws, "/sdp/1"))
            .await
            .starts_with("HTTP/1.1 404"));
        let open = served.handle.with(|d| d.sessions_open()).await;
        assert_eq!(open, Some(3), "one session each, of one device");
        over_core.close();
        ws.close();
        over_tcp.close();
    });
}

#[test]
fn the_device_cores_listener_gives_an_open_sends_description() {
    let dir = folder("sdp");
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    rt.block_on(async {
        // A new patch on the virtual card gets one send, of inputs 1 and 2.
        let core = Arc::new(Mutex::new(Core::open_with(
            Store::at(dir.0.join("patch.toml")),
            None,
            NewPatch {
                card: Some(anyway_route_core::patch::CardKind::Virtual),
                name: "SDP test".into(),
                device: None,
                outputs: vec!["Out 1".into()],
                input_device: Some("Example Input".into()),
                inputs: vec!["In 1".into(), "In 2".into()],
                send_name: "Stage mix".into(),
            },
            SendRules::default(),
            true,
            0,
            1_000,
        )));
        let id = lock(&core).patch().sends[0].id;
        let clock: Clock = Arc::new(|| (0, 1_000));
        let face = control::build(core.clone(), clock);
        let loopback = SocketAddr::from((Ipv4Addr::LOCALHOST, 0));
        let sdp_core = core.clone();
        let sdp = SdpSource::new(move |e| control::send_sdp(&sdp_core, e));
        let served = control::serve_on(
            face,
            Listen {
                tcp: loopback,
                web: None,
                core_web: Some((loopback, WebOptions::device_core().with_sdp(sdp))),
            },
        )
        .await
        .expect("binds on loopback");
        let core_ws = served.server.bound()[1].addr;
        tokio::spawn(served.server.run());
        let path = format!("/sdp/{id}");
        // Not open yet: none.
        assert!(soon("sdp", get(core_ws, &path))
            .await
            .starts_with("HTTP/1.1 404"));
        // Opened (as the runner reports an open path), its description is served.
        let description = "v=0\r\no=- 1 1 IN IP4 192.0.2.10\r\ns=Stage mix\r\n";
        {
            let mut c = lock(&core);
            c.send_link(1, 1_000, LinkKind::Wired);
            c.send_clock(1, 1_000, PtpState::Serving);
            c.send_source(1, 1_000, Some(2));
            c.send_report(
                2,
                2_000,
                id,
                SendReport {
                    open: true,
                    sent: 5,
                    failed: 0,
                    resyncs: 0,
                    source_gaps: 0,
                    late: 0,
                    sdp: Some(description.into()),
                    died: None,
                    generation: 1,
                },
            );
            assert!(c.send_state(id).and_then(|s| s.sdp.as_ref()).is_some());
        }
        let answer = soon("sdp", get(core_ws, &path)).await;
        assert!(answer.starts_with("HTTP/1.1 200"), "{answer}");
        assert!(
            answer
                .to_ascii_lowercase()
                .contains("content-type: application/sdp"),
            "{answer}"
        );
        assert!(answer.ends_with(description), "{answer}");
        // Another endpoint, or none, is not found.
        assert!(soon("sdp", get(core_ws, &format!("/sdp/{}", id + 1)))
            .await
            .starts_with("HTTP/1.1 404"));
    });
}

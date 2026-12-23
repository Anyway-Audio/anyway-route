// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

use std::net::Ipv4Addr;
use std::path::PathBuf;

use anyway_route::core::core::{Identity, NewPatch, NewSend};
use anyway_route::core::nmos::{NodeInterface, DEFAULT_PORT};
use anyway_route::core::send_state::SendRules;
use anyway_route::core::store::Store;
use serde_json::Value;

use super::*;

struct Dir(PathBuf);
impl Dir {
    fn new(tag: &str) -> Dir {
        let d = std::env::temp_dir().join(format!(
            "anyway-route-cli-nmos-{}-{tag}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        Dir(d)
    }
}
impl Drop for Dir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn core(d: &Dir) -> Shared {
    let mut c = Core::open_with(
        Store::at(d.0.join("patch.toml")),
        None,
        NewPatch {
            // The default send, on the virtual card's inputs.
            card: Some(anyway_route::core::patch::CardKind::Virtual),
            name: "Studio A".into(),
            device: Some("Example Output".into()),
            outputs: (1..=4).map(|n| format!("Out {n}")).collect(),
            input_device: Some("Example Input".into()),
            inputs: (1..=2).map(|n| format!("In {n}")).collect(),
            send_name: "studio-a".into(),
        },
        SendRules::default(),
        true,
        0,
        1_000,
    );
    c.set_identity(Identity {
        aid: [0x5a; 16],
        caps: 0,
    });
    Arc::new(Mutex::new(c))
}

fn settings(port: u16) -> NodeSettings {
    NodeSettings {
        address: Ipv4Addr::LOCALHOST,
        port,
        hostname: Some("studio-a".into()),
        interfaces: vec![NodeInterface {
            name: "lo".into(),
            mac: [0x02, 0, 0, 0, 0, 1],
        }],
        own_clock: false,
        aes70_tcp: None,
        aes70_ws: None,
        connection_api: false,
        second_address: None,
    }
}

fn t(secs: u64) -> TaiTime {
    TaiTime::new(secs, 0).unwrap()
}

#[test]
fn flags_read_prefixes_origins_and_registries() {
    assert!(parse_prefix("198.51.0.0/16")
        .unwrap()
        .contains("198.51.100.3".parse().unwrap()));
    assert!(parse_prefix("198.51.100.3")
        .unwrap()
        .contains("198.51.100.3".parse().unwrap()));
    assert!(!parse_prefix("198.51.100.3")
        .unwrap()
        .contains("198.51.100.4".parse().unwrap()));
    assert!(parse_prefix("198.51.100.0/33").is_err());
    assert!(parse_prefix("ten/8").is_err());
    assert_eq!(parse_origin("*").unwrap(), "*");
    assert_eq!(
        parse_origin("http://Controller.example:8000").unwrap(),
        "http://controller.example:8000"
    );
    assert!(parse_origin("http://a.example/path").is_err());
    assert!(parse_origin("a.example").is_err());
    assert_eq!(
        parse_registry("http://192.0.2.5:8235/").unwrap(),
        "192.0.2.5:8235".parse().unwrap()
    );
    assert!(parse_registry("registry.example:80").is_err());
}

/// `<label>.local<rest>`: a host name put together here, so that the tests' invented
/// names are not written out as host names.
fn local(label: &str, rest: &str) -> String {
    format!("{label}.local{rest}")
}

fn hosts<'a>(names: &'a [String], own: &'a [String], network: bool) -> crate::heads::Hosts<'a> {
    crate::heads::Hosts {
        names,
        own_local: own,
        network,
    }
}

#[test]
fn the_host_rule_lets_in_addresses_listed_names_and_the_computers_own_local_names() {
    let names = vec!["studio-a".to_string(), "desk.example".to_string()];
    let own = crate::heads::own_local_names("Studio-A.example\n");
    assert_eq!(own, ["studio-a-mdns", "studio-a"]);
    for ok in [
        "192.0.2.10:3212",
        "203.0.113.5",
        "localhost:3212",
        &local("studio-a", ":3212"),
        &local("STUDIO-A", "."),
        // What anyway-dns answers for the computer, and both after a name conflict.
        &local("studio-a-mdns", ":3212"),
        &local("studio-a-2", ":3212"),
        &local("studio-a-mdns-13", ""),
        "Studio-A:3212",
        "desk.example:3212",
        "[::1]:3212",
        "[2001:db8::1]",
    ] {
        assert!(host_allowed(ok, hosts(&names, &own, true)), "{ok}");
    }
    for refused in [
        "evil.example",
        "evil.example:3212",
        "studio-b",
        "192.0.2.010",
        "192.0.2.10:0",
        "192.0.2.10:03212",
        "[::1",
        &local("", ""),
        // Another computer's .local name: any host can answer for one.
        &local("studio-b", ":3212"),
        &local("evil", ""),
        &local("studio-a.evil", ""),
        &local("studio-a-", ""),
        &local("studio-a-1", ""),
        &local("studio-a-02", ""),
        &local("studio-a-x", ""),
        &local("studio-a2", ""),
        &local("xstudio-a", ""),
    ] {
        assert!(
            !host_allowed(refused, hosts(&names, &own, true)),
            "{refused}"
        );
    }
    // A name that cannot be a .local name gives none.
    assert!(crate::heads::own_local_names("my_pc").is_empty());
    assert!(crate::heads::own_local_names("").is_empty());
}

/// A listener reached on loopback serves no `.local` name: nothing on this computer needs
/// one to reach it, and a page of another site could be given one.
#[test]
fn a_connection_on_loopback_is_served_no_local_name() {
    let own = crate::heads::own_local_names("studio-a");
    let none: Vec<String> = Vec::new();
    assert!(host_allowed(
        &local("studio-a", ":3212"),
        hosts(&none, &own, true)
    ));
    assert!(!host_allowed(
        &local("studio-a", ":3212"),
        hosts(&none, &own, false)
    ));
    assert!(host_allowed("localhost:3212", hosts(&none, &own, false)));
    assert!(host_allowed("127.0.0.1:3212", hosts(&none, &own, false)));
    // A name the user listed is served wherever the connection came in.
    let listed = vec![local("studio-a", "")];
    assert!(host_allowed(
        &local("studio-a", ":3212"),
        hosts(&listed, &none, false)
    ));
    // Through the head reader: the own name 200-able, a foreign one 403, loopback 403.
    let o = Options::default();
    let network = Reached {
        own_local: own.clone(),
        network: true,
    };
    let loopback = Reached {
        own_local: own,
        network: false,
    };
    let head = |host: &str| format!("GET /x-nmos/node/v1.3/self HTTP/1.1\r\nHost: {host}");
    assert!(read_head_on(&head(&local("studio-a", ":3212")), &o, &network).is_ok());
    assert_eq!(
        read_head_on(&head(&local("studio-b", ":3212")), &o, &network).err(),
        Some(403)
    );
    assert_eq!(
        read_head_on(&head(&local("studio-a", ":3212")), &o, &loopback).err(),
        Some(403)
    );
    // The name changed while running: what is asked at each connection decides.
    let renamed = Reached {
        own_local: crate::heads::own_local_names("studio-c"),
        network: true,
    };
    assert_eq!(
        read_head_on(&head(&local("studio-a", ":3212")), &o, &renamed).err(),
        Some(403)
    );
    assert!(read_head_on(&head(&local("studio-c", ":3212")), &o, &renamed).is_ok());
}

/// The Host and the Content-Type go on to the NMOS API as received; a Host given twice is
/// refused, the same one twice too, and none of the two is picked.
#[test]
fn a_head_keeps_its_host_and_content_type_and_a_second_host_is_refused() {
    let o = Options::default();
    let h = read_head(
        "PATCH /x HTTP/1.1\r\nhOST:  192.0.2.10:3212 \r\nContent-Type: Application/JSON; charset=utf-8\r\nContent-Length: 2",
        &o,
    )
    .unwrap();
    assert_eq!(h.host, "192.0.2.10:3212");
    assert_eq!(
        h.content_type.as_deref(),
        Some("Application/JSON; charset=utf-8")
    );
    let h = read_head("GET /x HTTP/1.1\r\nHost: 192.0.2.10", &o).unwrap();
    assert_eq!(h.content_type, None);
    for twice in [
        "GET /x HTTP/1.1\r\nHost: 192.0.2.10\r\nHost: 192.0.2.10",
        "GET /x HTTP/1.1\r\nHost: 192.0.2.10\r\nhost: evil.example",
        "GET /x HTTP/1.1\r\nHost: evil.example\r\nHost: 192.0.2.10",
    ] {
        assert_eq!(read_head(twice, &o).err(), Some(400), "{twice:?}");
    }
    // Two Content-Types are refused as well: the API would be shown one of them.
    assert_eq!(
        read_head(
            "PATCH /x HTTP/1.1\r\nHost: 192.0.2.10\r\nContent-Type: application/json\r\nContent-Type: text/plain",
            &o
        )
        .err(),
        Some(400)
    );
}

#[test]
fn a_head_is_read_under_the_host_origin_and_size_rules() {
    let o = Options {
        cors: Cors::Listed(vec!["http://controller.example".into()]),
        ..Options::default()
    };
    let h = read_head(
        "PATCH /x-nmos/connection/v1.1/single/receivers/x/staged HTTP/1.1\r\nHost: 192.0.2.10:3212\r\nContent-Length: 12\r\nOrigin: http://controller.example",
        &o,
    )
    .unwrap();
    assert_eq!(h.method, "PATCH");
    assert_eq!(h.content_length, 12);
    assert_eq!(h.origin.as_deref(), Some("http://controller.example"));
    // Another page: refused whatever the method (no request without a preflight gets in).
    for m in ["GET", "POST", "PATCH", "OPTIONS"] {
        assert_eq!(
            read_head(
                &format!("{m} / HTTP/1.1\r\nHost: 192.0.2.10\r\nOrigin: http://evil.example"),
                &o
            ),
            Err(403)
        );
    }
    assert_eq!(
        read_head("GET / HTTP/1.1\r\nHost: evil.example", &o),
        Err(403)
    );
    assert_eq!(read_head("GET / HTTP/1.1", &o), Err(400));
    assert_eq!(
        read_head("GET / HTTP/1.1\r\nHost: 192.0.2.10\r\nHost: 192.0.2.11", &o),
        Err(400)
    );
    assert_eq!(
        read_head(
            &format!(
                "POST / HTTP/1.1\r\nHost: 192.0.2.10\r\nContent-Length: {}",
                MAX_BODY_BYTES + 1
            ),
            &o
        ),
        Err(413)
    );
    assert_eq!(
        read_head(
            "POST / HTTP/1.1\r\nHost: 192.0.2.10\r\nTransfer-Encoding: chunked",
            &o
        ),
        Err(411)
    );
    assert_eq!(
        read_head(
            "POST / HTTP/1.1\r\nHost: 192.0.2.10\r\nContent-Length: 1\r\nContent-Length: 2",
            &o
        ),
        Err(400)
    );
    assert_eq!(
        read_head("GET * HTTP/1.1\r\nHost: 192.0.2.10", &o),
        Err(400)
    );
    // Every page, when asked for.
    let any = Options {
        cors: Cors::Any,
        ..Options::default()
    };
    assert!(read_head(
        "GET / HTTP/1.1\r\nHost: 192.0.2.10\r\nOrigin: http://x.example",
        &any
    )
    .is_ok());
}

#[test]
fn a_refresh_registers_only_what_changed_and_moves_the_peer_to_peer_counters() {
    let d = Dir::new("refresh");
    let core = core(&d);
    let mut node = Node::new(
        &lock(&core),
        settings(DEFAULT_PORT),
        Cors::default(),
        t(100),
        Default::default(),
    );
    assert!(!node.refresh(&lock(&core), t(101)));
    assert_eq!(node.ver, [0; 6]);
    lock(&core)
        .add_send(
            0,
            1_000,
            NewSend {
                name: "Talkback".into(),
                sources: vec![2],
                enabled: true,
            },
        )
        .unwrap();
    assert!(node.refresh(&lock(&core), t(102)));
    // A source, a flow, a sender, and the device's list of senders.
    assert_eq!(node.ver, [0, 1, 1, 1, 1, 0]);
    assert_eq!(node.api.resources().senders.len(), 2);
    let txt = node.p2p_txt();
    assert!(txt.contains(&("api_ver", "v1.3".into())));
    assert!(txt.contains(&("ver_snd", "1".into())));
    assert!(txt.contains(&("api_auth", "false".into())));
}

/// IS-04 v1.3, "Discovery: Peer to Peer Operation": a counter is an unsigned 8-bit number and goes
/// back to 0 after 255. A send switched on and off 256 times: its Sender's counter alone moves,
/// through 255 to 0, and to 1 after that.
#[test]
fn a_peer_to_peer_counter_goes_from_255_to_0() {
    let d = Dir::new("wrap");
    let core = core(&d);
    let mut node = Node::new(
        &lock(&core),
        settings(DEFAULT_PORT),
        Cors::default(),
        t(100),
        Default::default(),
    );
    let (send, mut enabled) = {
        let c = lock(&core);
        (c.patch().sends[0].id, c.patch().sends[0].enabled)
    };
    let said = |node: &Node| {
        node.p2p_txt()
            .into_iter()
            .find(|(k, _)| *k == "ver_snd")
            .map(|(_, v)| v)
            .unwrap()
    };
    for n in 1..=257u64 {
        enabled = !enabled;
        lock(&core)
            .set_send_enabled(n, 1_000 + n, send, enabled)
            .unwrap();
        assert!(node.refresh(&lock(&core), t(100 + n)));
        assert_eq!(said(&node), (n % 256).to_string(), "change {n}");
    }
    assert_eq!(node.ver, [0, 0, 0, 0, 1, 0]);
}

/// One HTTP exchange with `to`: the status and the body.
async fn http(to: SocketAddr, request: &str) -> (u16, Vec<u8>) {
    let mut s = TcpStream::connect(to).await.unwrap();
    s.write_all(request.as_bytes()).await.unwrap();
    let mut out = Vec::new();
    s.read_to_end(&mut out).await.unwrap();
    let end = out.windows(4).position(|w| w == b"\r\n\r\n").unwrap();
    let head = std::str::from_utf8(&out[..end]).unwrap();
    let status = head.split(' ').nth(1).unwrap().parse().unwrap();
    (status, out[end + 4..].to_vec())
}

fn no_face() -> FaceFn {
    Arc::new(|_| Box::new(NoConnections))
}

#[tokio::test]
async fn the_node_api_is_served_on_loopback_under_the_listeners_rules() {
    let d = Dir::new("serve");
    let core = core(&d);
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).await.unwrap();
    let at = listener.local_addr().unwrap();
    let node = Arc::new(Mutex::new(Node::new(
        &lock(&core),
        settings(at.port()),
        Cors::default(),
        tai_now(),
        Default::default(),
    )));
    let task = tokio::spawn(serve(listener, node.clone(), Options::default(), no_face()));

    let (status, body) = http(
        at,
        "GET /x-nmos/node/v1.3/self HTTP/1.1\r\nHost: 127.0.0.1\r\n\r\n",
    )
    .await;
    assert_eq!(status, 200);
    let v: Value = serde_json::from_slice(&body).unwrap();
    assert_eq!(
        v["id"],
        lock_node(&node).api.resources().node.core.id.to_string()
    );
    assert_eq!(v["label"], "Studio A");

    let (status, body) = http(
        at,
        "GET /x-nmos/node/v1.3/receivers/ HTTP/1.1\r\nHost: localhost\r\n\r\n",
    )
    .await;
    assert_eq!(status, 200);
    assert_eq!(
        serde_json::from_slice::<Value>(&body)
            .unwrap()
            .as_array()
            .unwrap()
            .len(),
        2
    );

    let (status, _) = http(
        at,
        "GET /x-nmos/node/v1.3/self HTTP/1.1\r\nHost: evil.example\r\n\r\n",
    )
    .await;
    assert_eq!(status, 403);
    let (status, _) = http(
        at,
        "GET /x-nmos/node/v1.3/self HTTP/1.1\r\nHost: 127.0.0.1\r\nOrigin: http://evil.example\r\n\r\n",
    )
    .await;
    assert_eq!(status, 403);
    let (status, _) = http(
        at,
        &format!(
            "POST /x-nmos/connection/v1.1/bulk/receivers HTTP/1.1\r\nHost: 127.0.0.1\r\nContent-Length: {}\r\n\r\n",
            MAX_BODY_BYTES + 1
        ),
    )
    .await;
    assert_eq!(status, 413);
    let (status, _) = http(
        at,
        "DELETE /x-nmos/node/v1.3/self HTTP/1.1\r\nHost: 127.0.0.1\r\n\r\n",
    )
    .await;
    assert_eq!(status, 405);
    task.abort();
}

/// A registry on loopback that answers every call as `answer` says and records it.
async fn fake_registry(
    answer: impl Fn(&str, &str) -> u16 + Send + Sync + 'static,
) -> (
    SocketAddr,
    Arc<Mutex<Vec<(String, String, Value)>>>,
    tokio::task::JoinHandle<()>,
) {
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).await.unwrap();
    let at = listener.local_addr().unwrap();
    let seen = Arc::new(Mutex::new(Vec::new()));
    let log = seen.clone();
    let task = tokio::spawn(async move {
        loop {
            let (mut s, _) = listener.accept().await.unwrap();
            let mut buf = Vec::new();
            let mut chunk = [0u8; 4096];
            let (head, body) = loop {
                let n = s.read(&mut chunk).await.unwrap();
                buf.extend_from_slice(&chunk[..n]);
                if let Some(end) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
                    let head = String::from_utf8(buf[..end].to_vec()).unwrap();
                    let len: usize = head
                        .lines()
                        .find_map(|l| l.strip_prefix("Content-Length: "))
                        .map_or(0, |n| n.parse().unwrap());
                    while buf.len() < end + 4 + len {
                        let n = s.read(&mut chunk).await.unwrap();
                        buf.extend_from_slice(&chunk[..n]);
                    }
                    break (head, buf[end + 4..].to_vec());
                }
            };
            let mut first = head.lines().next().unwrap().split(' ');
            let (method, path) = (
                first.next().unwrap().to_string(),
                first.next().unwrap().to_string(),
            );
            let status = answer(&method, &path);
            let json = serde_json::from_slice(&body).unwrap_or(Value::Null);
            log.lock().unwrap().push((method, path, json));
            // What it holds at another version, it holds at v1.2.
            let place = match status {
                409 => "location:  /x-nmos/registration/v1.2/resource/nodes/x\r\n",
                _ => "",
            };
            let head = format!("HTTP/1.1 {status} X\r\nContent-Length: 0\r\n{place}");
            // In two parts, so that the head is not there at once.
            let _ = s.write_all(head.as_bytes()).await;
            tokio::time::sleep(Duration::from_millis(5)).await;
            let _ = s.write_all(b"Connection: close\r\n\r\n").await;
        }
    });
    (at, seen, task)
}

/// A registry that holds the node at another API version: it is unregistered there, then
/// registered again, all of it (IS-04 "Node Encounters HTTP 409").
#[tokio::test]
async fn a_node_held_at_another_version_is_unregistered_there_first() {
    let d = Dir::new("conflict");
    let core = core(&d);
    let held = Arc::new(std::sync::atomic::AtomicBool::new(true));
    let old = held.clone();
    let (at, seen, reg_task) = fake_registry(move |method, path| match (method, path) {
        ("DELETE", p) if p.starts_with("/x-nmos/registration/v1.2/resource/nodes/") => {
            old.store(false, Ordering::SeqCst);
            204
        }
        _ if old.load(Ordering::SeqCst) => 409,
        ("POST", p) if p.contains("/health/nodes/") => 200,
        ("POST", _) => 201,
        _ => 400,
    })
    .await;
    let node = Arc::new(Mutex::new(Node::new(
        &lock(&core),
        settings(DEFAULT_PORT),
        Cors::default(),
        tai_now(),
        Default::default(),
    )));
    let id = lock_node(&node).api.resources().node.core.id;
    lock_node(&node).set_registries(vec![("given".to_string(), (at, 0))]);
    let say: Arc<dyn Fn(String) + Send + Sync> = Arc::new(|_| {});
    let start = Instant::now();
    let task = tokio::spawn(register(node.clone(), start, say, watch::channel(false).1));
    until("registered", || seen.lock().unwrap().len() >= 9).await;
    let calls: Vec<String> = {
        let seen = seen.lock().unwrap();
        seen.iter().map(|(m, p, _)| format!("{m} {p}")).collect()
    };
    let post = "POST /x-nmos/registration/v1.3/resource";
    let delete = format!("DELETE /x-nmos/registration/v1.2/resource/nodes/{id}");
    assert_eq!(calls[..3], [post, delete.as_str(), post]);
    assert!(calls[3..].iter().all(|c| c == post), "{calls:?}");
    assert!(lock_node(&node).registrar.is_registered());
    task.abort();
    reg_task.abort();
}

async fn until(what: &str, f: impl Fn() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(10);
    while !f() {
        assert!(Instant::now() < deadline, "timed out waiting: {what}");
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
}

#[tokio::test]
async fn the_node_registers_in_order_heartbeats_and_registers_changes() {
    let d = Dir::new("register");
    let core = core(&d);
    let (at, seen, reg_task) = fake_registry(|method, path| match (method, path) {
        ("POST", "/x-nmos/registration/v1.3/resource") => 201,
        ("POST", p) if p.starts_with("/x-nmos/registration/v1.3/health/nodes/") => 200,
        ("DELETE", _) => 204,
        _ => 400,
    })
    .await;
    let node = Arc::new(Mutex::new(Node::new(
        &lock(&core),
        settings(DEFAULT_PORT),
        Cors::default(),
        tai_now(),
        Default::default(),
    )));
    {
        let mut n = lock_node(&node);
        n.registrar.set_heartbeat_interval(Duration::from_secs(1));
        n.set_registries(vec![("given".to_string(), (at, 0))]);
    }
    let lines = Arc::new(Mutex::new(Vec::<String>::new()));
    let said = lines.clone();
    let say: Arc<dyn Fn(String) + Send + Sync> = Arc::new(move |l| said.lock().unwrap().push(l));
    let start = Instant::now();
    let task = tokio::spawn(register(node.clone(), start, say, watch::channel(false).1));

    let kinds = |seen: &[(String, String, Value)]| -> Vec<String> {
        seen.iter()
            .filter(|(m, p, _)| m == "POST" && p.ends_with("/resource"))
            .map(|(_, _, j)| j["type"].as_str().unwrap().to_string())
            .collect()
    };
    // The registrar is up once the Node is in, before its children are: wait for all seven
    // (the registry logs a call before it answers).
    until("registered", || lock_node(&node).registrar.is_registered()).await;
    until("all registered", || kinds(&seen.lock().unwrap()).len() >= 7).await;
    let k = kinds(&seen.lock().unwrap());
    assert_eq!(
        k,
        ["node", "device", "source", "flow", "sender", "receiver", "receiver"]
    );
    until("a heartbeat", || {
        seen.lock()
            .unwrap()
            .iter()
            .any(|(_, p, _)| p.contains("/health/nodes/"))
    })
    .await;
    assert!(lines
        .lock()
        .unwrap()
        .iter()
        .any(|l| l.contains("registered with the registry given")));

    // A change made elsewhere (a subscription's state): registered again, alone.
    let before = seen.lock().unwrap().len();
    // The core's lock alone, then the node's (the order the listener needs).
    let node_settings = lock_node(&node).settings.clone();
    let snap = {
        let mut c = lock(&core);
        let send = c.patch().sends[0].id;
        c.set_send_enabled(0, 1_000, send, false).unwrap();
        snapshot(&c, &node_settings)
    };
    lock_node(&node).apply_now(snap, tai_now());
    until("the sender again", || {
        kinds(&seen.lock().unwrap()[before..]) == ["sender"]
    })
    .await;
    let (_, _, sender) = seen.lock().unwrap()[before..]
        .iter()
        .find(|(_, p, _)| p.ends_with("/resource"))
        .cloned()
        .unwrap();
    assert_eq!(sender["data"]["subscription"]["active"], false);

    // Shut down: unregistered, children first, the node last.
    lock_node(&node).registrar.shutdown();
    tokio::time::timeout(Duration::from_secs(10), task)
        .await
        .unwrap()
        .unwrap();
    let deletes: Vec<String> = seen
        .lock()
        .unwrap()
        .iter()
        .filter(|(m, _, _)| m == "DELETE")
        .map(|(_, p, _)| p.split('/').nth(5).unwrap().to_string())
        .collect();
    // Every resource deleted, each child before its parent (IS-04: a Sender and a Receiver before
    // their Device, a Sender before its Flow, a Flow before its Source, a Source before its
    // Device, the Device before the Node), the Node last. Which child goes first is the
    // registrar's: a registration still out when shutdown began (the Sender's, when the registry
    // has logged it but its answer is not in yet) is deleted first, and then twice (once as
    // registered, once as answered while stopping).
    let mut sorted: Vec<&str> = deletes.iter().map(String::as_str).collect();
    sorted.sort_unstable();
    let once = [
        "devices",
        "flows",
        "nodes",
        "receivers",
        "receivers",
        "senders",
        "sources",
    ];
    let sender_twice = [
        "devices",
        "flows",
        "nodes",
        "receivers",
        "receivers",
        "senders",
        "senders",
        "sources",
    ];
    assert!(sorted == once || sorted == sender_twice, "{deletes:?}");
    let at = |kind: &str| -> Vec<usize> {
        deletes
            .iter()
            .enumerate()
            .filter(|(_, p)| *p == kind)
            .map(|(i, _)| i)
            .collect()
    };
    for (child, parent) in [
        ("senders", "flows"),
        ("flows", "sources"),
        ("sources", "devices"),
        ("senders", "devices"),
        ("receivers", "devices"),
        ("devices", "nodes"),
    ] {
        let last_child = *at(child).iter().max().unwrap();
        let first_parent = *at(parent).iter().min().unwrap();
        assert!(
            last_child < first_parent,
            "{child} not all before {parent}: {deletes:?}"
        );
    }
    assert_eq!(
        deletes.last().map(String::as_str),
        Some("nodes"),
        "{deletes:?}"
    );
    reg_task.abort();
}

/// Two registries: the first fails, the node goes to the second, and the second goes away. The
/// first is asked again, though it had failed: it may have been back for long.
#[tokio::test]
async fn a_node_whose_registry_goes_away_asks_the_one_that_failed_before() {
    let d = Dir::new("back-again");
    let core = core(&d);
    let up = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let is_up = up.clone();
    // A registry knows a node (its heartbeat: 200) once it was given one, and says 404 before.
    let registry = || {
        let known = AtomicU64::new(0);
        move |method: &str, path: &str| match (method, path.contains("/health/")) {
            ("DELETE", _) => 204,
            (_, true) if known.load(Ordering::Relaxed) == 0 => 404,
            (_, true) => 200,
            _ => {
                known.fetch_add(1, Ordering::Relaxed);
                201
            }
        }
    };
    let real = registry();
    let (one, seen_one, task_one) = fake_registry(move |method, path| {
        if is_up.load(Ordering::Relaxed) {
            real(method, path)
        } else {
            500
        }
    })
    .await;
    let (two, _, task_two) = fake_registry(registry()).await;
    let node = Arc::new(Mutex::new(Node::new(
        &lock(&core),
        settings(DEFAULT_PORT),
        Cors::default(),
        tai_now(),
        Default::default(),
    )));
    let list = |names: &[(&str, SocketAddr)]| -> Vec<(String, (SocketAddr, u32))> {
        let all = names.iter().enumerate();
        all.map(|(i, (n, at))| (n.to_string(), (*at, i as u32)))
            .collect()
    };
    lock_node(&node).set_registries(list(&[("one", one), ("two", two)]));
    let lines = Arc::new(Mutex::new(Vec::<String>::new()));
    let said = lines.clone();
    let say: Arc<dyn Fn(String) + Send + Sync> = Arc::new(move |l| said.lock().unwrap().push(l));
    let task = tokio::spawn(register(
        node.clone(),
        Instant::now(),
        say,
        watch::channel(false).1,
    ));
    let on = |name: &str| {
        let n = lock_node(&node);
        n.registrar.is_registered() && n.registrar.registry().is_some_and(|r| r.name == name)
    };
    until("registered with the second", || on("two")).await;
    assert!(!seen_one.lock().unwrap().is_empty(), "the first was asked");
    up.store(true, Ordering::Relaxed);
    lock_node(&node).set_registries(list(&[("one", one)]));
    until("registered with the first", || on("one")).await;
    let lines = lines.lock().unwrap().clone();
    assert!(
        !lines.iter().any(|l| l.contains("no registry")),
        "one is listed: {lines:?}"
    );
    lock_node(&node).registrar.shutdown();
    tokio::time::timeout(Duration::from_secs(10), task)
        .await
        .unwrap()
        .unwrap();
    task_one.abort();
    task_two.abort();
}

/// IS-04: a request a registry answers with 400 is not repeated as it was. The sender is refused
/// once; heartbeats, and a refresh in which nothing changed, do not send it again; a change does.
#[tokio::test]
async fn a_resource_the_registry_answers_400_is_not_sent_again_until_it_changes() {
    let d = Dir::new("refused-400");
    let core = core(&d);
    let resources = AtomicU64::new(0);
    let (at, seen, reg_task) = fake_registry(move |method, path| {
        if method == "POST" && path.ends_with("/resource") {
            // node, device, source, flow, then the sender.
            return if resources.fetch_add(1, Ordering::Relaxed) == 4 {
                400
            } else {
                201
            };
        }
        if method == "DELETE" {
            204
        } else {
            200
        }
    })
    .await;
    let node = Arc::new(Mutex::new(Node::new(
        &lock(&core),
        settings(DEFAULT_PORT),
        Cors::default(),
        tai_now(),
        Default::default(),
    )));
    {
        let mut n = lock_node(&node);
        n.registrar.set_heartbeat_interval(Duration::from_secs(1));
        n.set_registries(vec![("given".to_string(), (at, 0))]);
    }
    let lines = Arc::new(Mutex::new(Vec::<String>::new()));
    let said = lines.clone();
    let say: Arc<dyn Fn(String) + Send + Sync> = Arc::new(move |l| said.lock().unwrap().push(l));
    let task = tokio::spawn(register(
        node.clone(),
        Instant::now(),
        say,
        watch::channel(false).1,
    ));
    let kinds = || -> Vec<String> {
        seen.lock()
            .unwrap()
            .iter()
            .filter(|(m, p, _)| m == "POST" && p.ends_with("/resource"))
            .map(|(_, _, j)| j["type"].as_str().unwrap().to_string())
            .collect()
    };
    let beats = || {
        let seen = seen.lock().unwrap();
        seen.iter()
            .filter(|(_, p, _)| p.contains("/health/nodes/"))
            .count()
    };
    let all = [
        "node", "device", "source", "flow", "sender", "receiver", "receiver",
    ];
    until("all tried", || kinds().len() >= all.len()).await;
    until("the refusal is said", || {
        let lines = lines.lock().unwrap();
        lines
            .iter()
            .any(|l| l.contains("refused resource") && l.contains("(400)"))
    })
    .await;
    // The order the listener needs: the core's lock alone, then the node's.
    let node_settings = lock_node(&node).settings.clone();
    let same = snapshot(&lock(&core), &node_settings);
    lock_node(&node).apply_now(same, tai_now());
    let before = beats();
    until("three heartbeats more", || beats() >= before + 3).await;
    assert_eq!(kinds(), all, "the refused sender was sent again unchanged");

    let changed = {
        let mut c = lock(&core);
        let send = c.patch().sends[0].id;
        c.set_send_enabled(0, 1_000, send, false).unwrap();
        snapshot(&c, &node_settings)
    };
    lock_node(&node).apply_now(changed, tai_now());
    until("the changed sender", || kinds().len() > all.len()).await;
    let before = beats();
    until("two heartbeats more", || beats() >= before + 2).await;
    assert_eq!(kinds()[all.len()..], ["sender"], "once");
    let versions: Vec<Value> = seen
        .lock()
        .unwrap()
        .iter()
        .filter(|(_, _, j)| j["type"] == "sender")
        .map(|(_, _, j)| j["data"]["version"].clone())
        .collect();
    assert_eq!(versions.len(), 2);
    assert_ne!(versions[0], versions[1], "not the same one again");

    lock_node(&node).registrar.shutdown();
    tokio::time::timeout(Duration::from_secs(10), task)
        .await
        .unwrap()
        .unwrap();
    reg_task.abort();
}

#[tokio::test]
async fn a_registry_that_does_not_answer_is_said_and_the_node_backs_off() {
    let d = Dir::new("noanswer");
    let core = core(&d);
    // A port nothing listens on.
    let dead = {
        let l = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).await.unwrap();
        l.local_addr().unwrap()
    };
    let node = Arc::new(Mutex::new(Node::new(
        &lock(&core),
        settings(DEFAULT_PORT),
        Cors::default(),
        tai_now(),
        Default::default(),
    )));
    lock_node(&node).set_registries(vec![("dead".to_string(), (dead, 0))]);
    let lines = Arc::new(Mutex::new(Vec::<String>::new()));
    let said = lines.clone();
    let say: Arc<dyn Fn(String) + Send + Sync> = Arc::new(move |l| said.lock().unwrap().push(l));
    let task = tokio::spawn(register(
        node.clone(),
        Instant::now(),
        say,
        watch::channel(false).1,
    ));
    let deadline = Instant::now() + Duration::from_secs(10);
    while !lines
        .lock()
        .unwrap()
        .iter()
        .any(|l| l.contains("no registry answered"))
    {
        assert!(Instant::now() < deadline, "{:?}", lines.lock().unwrap());
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    assert!(lines
        .lock()
        .unwrap()
        .iter()
        .any(|l| l.contains("registry dead did not answer")));
    assert!(!lock_node(&node).registrar.is_registered());
    task.abort();
}

#[tokio::test]
async fn with_no_registry_the_node_advertises_itself_and_withdraws_once_registered() {
    use anyway_dns::driver::{MdnsConfig, TestNetwork};
    use anyway_dns::Name;

    let port = 20_000 + ((std::process::id() + 7_777) % 20_000) as u16;
    let network = TestNetwork {
        group: "239.255.70.73".parse().unwrap(),
        port,
    };
    let mdns = |host: &str, seed: u64| {
        let mut config = MdnsConfig::default();
        config.host = Some(Name::new(host).unwrap());
        config.seed = Some(seed);
        Mdns::start_for_test(config, network).expect("multicast DNS on loopback")
    };
    let (ours, other, registry_host) = (
        mdns("engine.example", 1),
        mdns("controller.example", 2),
        mdns("registry.example", 3),
    );
    let d = Dir::new("p2p");
    let core = core(&d);
    let mut node = Node::new(
        &lock(&core),
        settings(DEFAULT_PORT),
        Cors::default(),
        tai_now(),
        Default::default(),
    );
    let mut discovery = Discovery::new(&[], false, "Studio A");
    let browse = other
        .browse(vec![ServiceType::new(NODE_TYPE, "local").unwrap()])
        .unwrap();

    // Peer-to-peer: advertised with the v1.3 TXT records.
    let said = discovery.step(&mut node, Some(&ours));
    assert!(
        said.iter()
            .any(|l| l.contains("advertised peer-to-peer as Studio A")),
        "{said:?}"
    );
    let deadline = Instant::now() + Duration::from_secs(10);
    let found = loop {
        if let Some(BrowseEvent::Found(info)) = browse.recv_timeout(Duration::from_millis(100)) {
            break info;
        }
        assert!(Instant::now() < deadline, "the advertisement was not found");
    };
    assert_eq!(found.instance, "Studio A");
    assert_eq!(found.port, DEFAULT_PORT);
    assert_eq!(found.txt.get("api_ver"), Some(Some(&b"v1.3"[..])));
    assert_eq!(found.txt.get("ver_snd"), Some(Some(&b"0"[..])));

    // A registry is announced: found, and given to the registrar; a development one and one
    // asking for authorization are not.
    let (at, _seen, reg_task) = fake_registry(|method, path| match (method, path) {
        ("POST", "/x-nmos/registration/v1.3/resource") => 201,
        ("POST", _) => 200,
        _ => 204,
    })
    .await;
    let announce = |name: &str, txt: &[&str]| {
        let mut spec = ServiceSpec::new(
            name,
            ServiceType::new(REGISTER_TYPE, "local").unwrap(),
            at.port(),
        );
        spec.txt = Txt::new(txt.iter().copied()).unwrap();
        registry_host.register(spec).unwrap()
    };
    let _good = announce(
        "Plant registry",
        &[
            "pri=10",
            "api_ver=v1.2,v1.3",
            "api_proto=http",
            "api_auth=false",
        ],
    );
    let _dev = announce(
        "Dev registry",
        &[
            "pri=100",
            "api_ver=v1.3",
            "api_proto=http",
            "api_auth=false",
        ],
    );
    let _auth = announce(
        "Auth registry",
        &["pri=5", "api_ver=v1.3", "api_proto=http", "api_auth=true"],
    );
    let deadline = Instant::now() + Duration::from_secs(10);
    let mut said = Vec::new();
    while !(node.registries.contains_key("Plant registry")
        && said.iter().any(|l: &String| l.contains("Dev registry"))
        && said.iter().any(|l: &String| l.contains("Auth registry")))
    {
        assert!(Instant::now() < deadline, "{said:?} {:?}", node.registries);
        said.extend(discovery.step(&mut node, Some(&ours)));
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    assert_eq!(node.registries.len(), 1);
    assert_eq!(
        node.registries["Plant registry"],
        (
            SocketAddr::new(IpAddr::from(Ipv4Addr::LOCALHOST), at.port()),
            10
        )
    );
    assert!(said
        .iter()
        .any(|l| l.contains("Auth registry not used: it asks for authorization")));

    // Registered: the advertisement is withdrawn.
    let node = Arc::new(Mutex::new(node));
    let say: Arc<dyn Fn(String) + Send + Sync> = Arc::new(|_| {});
    let task = tokio::spawn(register(
        node.clone(),
        Instant::now(),
        say,
        watch::channel(false).1,
    ));
    until("registered", || lock_node(&node).registrar.is_registered()).await;
    let said = discovery.step(&mut lock_node(&node), Some(&ours));
    assert!(said.iter().any(|l| l.contains("withdrawn")), "{said:?}");
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        if let Some(BrowseEvent::Lost { instance, .. }) =
            browse.recv_timeout(Duration::from_millis(100))
        {
            assert_eq!(instance, "Studio A");
            break;
        }
        assert!(
            Instant::now() < deadline,
            "the advertisement was not withdrawn"
        );
    }
    task.abort();
    reg_task.abort();
}

#[test]
fn a_head_with_a_bare_line_break_a_bad_name_or_a_signed_length_is_refused() {
    let o = Options::default();
    let ok = "GET / HTTP/1.1\r\nHost: 192.0.2.10";
    assert!(read_head(ok, &o).is_ok());
    for bad in [
        "GET / HTTP/1.1\r\nHost: 192.0.2.10\nX-Injected: 1",
        "GET / HTTP/1.1\r\nHost: 192.0.2.10\rX: 1",
        "GET / HTTP/1.1\r\nHost: 192.0.2.10\r\nBad Name: 1",
        "GET / HTTP/1.1\r\nHost: 192.0.2.10\r\n: empty",
        "POST / HTTP/1.1\r\nHost: 192.0.2.10\r\nContent-Length: +5",
        "POST / HTTP/1.1\r\nHost: 192.0.2.10\r\nContent-Length: ",
        "POST / HTTP/1.1\r\nHost: 192.0.2.10\r\nContent-Length: 0x10",
    ] {
        assert_eq!(read_head(bad, &o), Err(400), "{bad:?}");
    }
    // A length past usize: too large, not malformed.
    assert_eq!(
        read_head(
            "POST / HTTP/1.1\r\nHost: 192.0.2.10\r\nContent-Length: 99999999999999999999999",
            &o
        ),
        Err(413)
    );
    // `Origin: null` (a sandboxed page, a file) is a page like any other: refused unless `*`.
    let listed = Options {
        cors: Cors::Listed(vec!["http://controller.example".into()]),
        ..Options::default()
    };
    let null = "GET / HTTP/1.1\r\nHost: 192.0.2.10\r\nOrigin: null";
    assert_eq!(read_head(null, &listed), Err(403));
    assert_eq!(read_head(null, &Options::default()), Err(403));
    let any = Options {
        cors: Cors::Any,
        ..Options::default()
    };
    assert!(read_head(null, &any).is_ok());
}

#[tokio::test]
async fn one_peer_holds_at_most_its_share_of_the_places_and_the_next_is_told_503() {
    let d = Dir::new("perpeer");
    let core = core(&d);
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).await.unwrap();
    let at = listener.local_addr().unwrap();
    let node = Arc::new(Mutex::new(Node::new(
        &lock(&core),
        settings(at.port()),
        Cors::default(),
        tai_now(),
        Default::default(),
    )));
    let task = tokio::spawn(serve(listener, node, Options::default(), no_face()));
    // Idle connections, each holding a place while its head is awaited.
    let mut idle = Vec::new();
    for _ in 0..MAX_PER_PEER {
        idle.push(TcpStream::connect(at).await.unwrap());
    }
    tokio::time::sleep(Duration::from_millis(100)).await;
    // Read before sending: closing a socket with a request unread resets it, so the 503 is
    // best effort for a client that has already sent.
    let mut over = TcpStream::connect(at).await.unwrap();
    let mut answer = Vec::new();
    over.read_to_end(&mut answer).await.unwrap();
    assert!(answer.starts_with(b"HTTP/1.1 503 "), "{answer:?}");
    // One goes: a place is free again.
    drop(idle.pop());
    tokio::time::sleep(Duration::from_millis(100)).await;
    let (status, _) = http(
        at,
        "GET /x-nmos/node/v1.3/self HTTP/1.1\r\nHost: 127.0.0.1\r\n\r\n",
    )
    .await;
    assert_eq!(status, 200);
    task.abort();
}

/// A registry on loopback that registers and heartbeats but never answers a `DELETE`.
async fn registry_that_hangs_on_delete() -> (SocketAddr, tokio::task::JoinHandle<()>) {
    let l = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).await.unwrap();
    let at = l.local_addr().unwrap();
    let task = tokio::spawn(async move {
        let mut held = Vec::new();
        loop {
            let Ok((mut s, _)) = l.accept().await else {
                return;
            };
            let mut buf = vec![0u8; 65536];
            let mut got = 0;
            // Enough of the request to read its method and path.
            while !buf[..got].windows(4).any(|w| w == b"\r\n\r\n") && got < buf.len() {
                match s.read(&mut buf[got..]).await {
                    Ok(0) | Err(_) => break,
                    Ok(n) => got += n,
                }
            }
            let head = String::from_utf8_lossy(&buf[..got]).to_string();
            if head.starts_with("DELETE") {
                held.push(s);
                continue;
            }
            let status = if head.contains("/resource ") {
                "201 Created"
            } else {
                "200 OK"
            };
            let _ = s
                .write_all(format!("HTTP/1.1 {status}\r\nContent-Length: 0\r\n\r\n").as_bytes())
                .await;
        }
    });
    (at, task)
}

#[tokio::test]
async fn a_stop_ends_within_its_budget_when_the_registry_does_not_answer_deletes() {
    let d = Dir::new("hungstop");
    let core = core(&d);
    let (registry, reg_task) = registry_that_hangs_on_delete().await;
    let query_apis = QueryApis::default();
    let start = Start {
        edits: Default::default(),
        activated: Default::default(),
        settings: settings(0),
        options: Options::default(),
        registries: vec![registry],
        development: false,
        query_apis: query_apis.clone(),
    };
    let mut start = start;
    start.settings.address = Ipv4Addr::LOCALHOST;
    let say: Arc<dyn Fn(String) + Send + Sync> = Arc::new(|_| {});
    let running = super::start(&core, start, None, no_face(), say)
        .await
        .unwrap();
    let node = running.node.clone();
    until("registered", || lock_node(&node).registrar.is_registered()).await;
    // Registered: the face may ask the registry's own address for its Query API.
    until("the Query API known", || {
        *query_apis.lock().unwrap() == [registry]
    })
    .await;
    let began = Instant::now();
    running.stop().await;
    let took = began.elapsed();
    assert!(
        took < UNREGISTER_WAIT + STOPPING_CALL + Duration::from_millis(500),
        "stop took {took:?}"
    );
    reg_task.abort();
}

#[tokio::test]
async fn a_running_node_dropped_without_stop_lets_its_port_go() {
    let d = Dir::new("dropped");
    let core = core(&d);
    let mut start = Start {
        edits: Default::default(),
        activated: Default::default(),
        settings: settings(0),
        options: Options::default(),
        registries: Vec::new(),
        development: false,
        query_apis: Default::default(),
    };
    start.settings.address = Ipv4Addr::LOCALHOST;
    let say: Arc<dyn Fn(String) + Send + Sync> = Arc::new(|_| {});
    let running = super::start(&core, start.clone(), None, no_face(), say.clone())
        .await
        .unwrap();
    let at = running.at;
    drop(running);
    tokio::time::sleep(Duration::from_millis(100)).await;
    // The same port can be served again at once.
    start.settings.port = at.port();
    let again = super::start(&core, start, None, no_face(), say)
        .await
        .unwrap();
    assert_eq!(again.at, at);
}

fn core_face(core: &Shared, settings: &NodeSettings, edits: Arc<AtomicU64>) -> FaceFn {
    let (core, settings) = (core.clone(), settings.clone());
    Arc::new(move |peer| {
        Box::new(anyway_route::core::nmos::connection::CoreFace {
            core: core.clone(),
            settings: settings.clone(),
            now: Arc::new(|| (0, 5_000)),
            tai: Arc::new(tai_now),
            edits: edits.clone(),
            activated: Default::default(),
            who: anyway_route::core::nmos::connection::CoreFace::source(peer),
            find: None,
        })
    })
}

#[tokio::test]
async fn a_receiver_is_patched_over_http_and_the_change_is_registered_and_kept() {
    const DESK: &str = "v=0\r\no=- 1 1 IN IP4 192.0.2.20\r\ns=Desk A\r\nc=IN IP4 239.69.1.2/32\r\nt=0 0\r\nm=audio 5004 RTP/AVP 98\r\na=rtpmap:98 L24/48000/2\r\na=ptime:1\r\na=ts-refclk:ptp=IEEE1588-2008:00-1D-C1-FF-FE-12-34-56:0\r\na=mediaclk:direct=0\r\n";
    let d = Dir::new("is05http");
    let core = core(&d);
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).await.unwrap();
    let at = listener.local_addr().unwrap();
    let mut s = settings(at.port());
    s.connection_api = true;
    let edits: Arc<AtomicU64> = Default::default();
    let node = Arc::new(Mutex::new(Node::new(
        &lock(&core),
        s.clone(),
        Cors::default(),
        tai_now(),
        edits.clone(),
    )));
    let rx = lock_node(&node).api.resources().receivers[0].core.id;
    let task = tokio::spawn(serve(
        listener,
        node.clone(),
        Options::default(),
        core_face(&core, &s, edits.clone()),
    ));
    let body = serde_json::json!({
        "sender_id": null,
        "master_enable": true,
        "activation": {"mode": "activate_immediate"},
        "transport_file": {"data": DESK, "type": "application/sdp"},
    })
    .to_string();
    let (status, answer) = http(
        at,
        &format!(
            "PATCH /x-nmos/connection/v1.1/single/receivers/{rx}/staged HTTP/1.1\r\nHost: 127.0.0.1\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{body}",
            body.len()
        ),
    )
    .await;
    assert_eq!(status, 200, "{}", String::from_utf8_lossy(&answer));
    assert_eq!(lock(&core).patch().subscriptions[0].name, "Desk A");
    assert_eq!(edits.load(Ordering::SeqCst), 1);
    // The history says NMOS made it, from the peer (via 5 is NMOS in the device core's numbers:
    // anyway_control_face::numbers::via::NMOS).
    {
        let c = lock(&core);
        let last = c.history().ring().lines().next_back().unwrap().clone();
        assert_eq!(last.source.via, 5, "{last:?}");
        assert!(last.source.peer.starts_with("127.0.0.1:"), "{last:?}");
    }
    // The IS-04 Receiver follows at once.
    let r = lock_node(&node).api.resources().receivers[0].clone();
    assert!(r.subscription.active);
    // A snapshot taken before the activation is let go; the next one keeps what IS-05 set.
    let stale_seen = 0;
    let snap = anyway_route::core::nmos::connection::snapshot(&lock(&core), &s);
    assert!(!lock_node(&node).apply(snap, stale_seen, tai_now()));
    let snap = anyway_route::core::nmos::connection::snapshot(&lock(&core), &s);
    lock_node(&node).apply_now(snap, tai_now());
    assert!(
        lock_node(&node).api.resources().receivers[0]
            .subscription
            .active
    );
    task.abort();
}

// ---- The Query API: a Sender's transport file for a Receiver given none. ----

const SENDER: &str = "8d1d7b7c-0b3c-4d63-9f2c-6f9d5a0e1b11";
const DESK_SDP: &str = "v=0\r\no=- 1 1 IN IP4 192.0.2.20\r\ns=Desk A\r\nc=IN IP4 239.69.1.2/32\r\nt=0 0\r\nm=audio 5004 RTP/AVP 98\r\na=rtpmap:98 L24/48000/2\r\na=ptime:1\r\na=ts-refclk:ptp=IEEE1588-2008:00-1D-C1-FF-FE-12-34-56:0\r\na=mediaclk:direct=0\r\n";

/// A blocking HTTP server on loopback: each request's path is noted and answered by `answer`
/// (the whole answer, head and body; none: the connection is held open, unanswered).
fn fake_http(
    answer: impl Fn(&str, u16) -> Option<String> + Send + 'static,
) -> (SocketAddr, Arc<Mutex<Vec<String>>>) {
    use std::io::{Read, Write};
    let l = std::net::TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
    let at = l.local_addr().unwrap();
    let paths: Arc<Mutex<Vec<String>>> = Default::default();
    let seen = paths.clone();
    std::thread::spawn(move || {
        let mut held = Vec::new();
        for s in l.incoming() {
            let Ok(mut s) = s else { return };
            let mut buf = Vec::new();
            let mut chunk = [0u8; 1024];
            while !buf.windows(4).any(|w| w == b"\r\n\r\n") {
                match s.read(&mut chunk) {
                    Ok(0) | Err(_) => break,
                    Ok(n) => buf.extend_from_slice(&chunk[..n]),
                }
            }
            let text = String::from_utf8_lossy(&buf).to_string();
            let path = text.split(' ').nth(1).unwrap_or("").to_string();
            seen.lock().unwrap().push(path.clone());
            match answer(&path, at.port()) {
                Some(a) => {
                    let _ = s.write_all(a.as_bytes());
                }
                None => held.push(s),
            }
        }
    });
    (at, paths)
}

fn ok_json(body: &str) -> String {
    format!(
        "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    )
}

fn chunked(body: &str) -> String {
    let (a, b) = body.split_at(body.len() / 2);
    format!(
        "HTTP/1.1 200 OK\r\nContent-Type: application/sdp\r\nTransfer-Encoding: chunked\r\nConnection: close\r\n\r\n{:x}\r\n{a}\r\n{:x}\r\n{b}\r\n0\r\n\r\n",
        a.len(),
        b.len()
    )
}

fn sender_json(port: u16) -> String {
    serde_json::json!({
        "id": SENDER,
        "transport": "urn:x-nmos:transport:rtp.mcast",
        "manifest_href": format!("http://127.0.0.1:{port}/x-nmos/connection/v1.1/single/senders/{SENDER}/transportfile"),
    })
    .to_string()
}

fn soon() -> Instant {
    Instant::now() + Duration::from_secs(2)
}

#[test]
fn a_senders_transport_file_is_read_through_the_query_api_and_its_manifest_href() {
    let (at, paths) = fake_http(|path, port| {
        if path == format!("/x-nmos/query/v1.3/senders/{SENDER}") {
            Some(ok_json(&sender_json(port)))
        } else if path.ends_with("/transportfile") {
            Some(chunked(DESK_SDP))
        } else {
            Some("HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\n\r\n".into())
        }
    });
    let sender: Uuid = SENDER.parse().unwrap();
    let sdp = query_sender_sdp(&[at], sender, soon()).unwrap();
    assert_eq!(sdp, DESK_SDP);
    assert_eq!(
        *paths.lock().unwrap(),
        [
            format!("/x-nmos/query/v1.3/senders/{SENDER}"),
            format!("/x-nmos/connection/v1.1/single/senders/{SENDER}/transportfile"),
        ]
    );
}

#[test]
fn the_query_apis_tried_are_those_found_on_the_registrys_host_then_the_registry_itself() {
    let registry: SocketAddr = "192.0.2.40:8010".parse().unwrap();
    let found: Vec<SocketAddr> = vec![
        "192.0.2.41:8011".parse().unwrap(),
        "192.0.2.40:8020".parse().unwrap(),
        "192.0.2.40:8010".parse().unwrap(),
    ];
    // Another host's is not this registry's; the registry's own address comes last, once.
    let want: Vec<SocketAddr> = vec!["192.0.2.40:8020".parse().unwrap(), registry];
    assert_eq!(query_candidates(registry, found.iter().copied()), want);
    assert_eq!(query_candidates(registry, std::iter::empty()), [registry]);
    // One that does not answer is passed over for the next.
    let closed = std::net::TcpListener::bind((Ipv4Addr::LOCALHOST, 0))
        .unwrap()
        .local_addr()
        .unwrap();
    let (at, _) = fake_http(|path, port| {
        Some(if path.starts_with("/x-nmos/query/") {
            ok_json(&sender_json(port))
        } else {
            chunked(DESK_SDP)
        })
    });
    let sdp = query_sender_sdp(&[closed, at], SENDER.parse().unwrap(), soon()).unwrap();
    assert_eq!(sdp, DESK_SDP);
}

#[test]
fn a_sender_unknown_or_without_a_manifest_or_a_silent_registry_is_an_error_within_the_wait() {
    let sender: Uuid = SENDER.parse().unwrap();
    let (unknown, _) =
        fake_http(|_, _| Some("HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\n\r\n".into()));
    let e = query_sender_sdp(&[unknown], sender, soon()).unwrap_err();
    assert!(e.contains("404"), "{e}");
    let (no_manifest, _) = fake_http(|_, _| {
        Some(ok_json(
            &serde_json::json!({"id": SENDER, "transport": "urn:x-nmos:transport:rtp", "manifest_href": null})
                .to_string(),
        ))
    });
    let e = query_sender_sdp(&[no_manifest], sender, soon()).unwrap_err();
    assert!(e.contains("manifest_href"), "{e}");
    let (silent, _) = fake_http(|_, _| None);
    let began = Instant::now();
    let e = query_sender_sdp(
        &[silent],
        sender,
        Instant::now() + Duration::from_millis(300),
    )
    .unwrap_err();
    assert!(
        began.elapsed() < Duration::from_secs(1),
        "{:?}",
        began.elapsed()
    );
    assert!(e.contains("in time"), "{e}");
    // Not registered: nothing is asked.
    let finder = RegistryFinder {
        apis: Default::default(),
        wait: QUERY_WAIT,
    };
    use anyway_route::core::nmos::connection::FindTransportFile;
    let e = finder.sender_sdp(sender).unwrap_err();
    assert!(e.contains("not registered"), "{e}");
    assert!(QUERY_WAIT <= Duration::from_secs(2));
}

#[test]
fn a_manifest_href_is_an_ip_literal_with_nothing_but_a_path_and_not_a_local_address() {
    let api: SocketAddr = "192.0.2.40:8010".parse().unwrap();
    let (to, host, path) = read_href("http://192.0.2.41:8080/x/transportfile", api).unwrap();
    assert_eq!(to, "192.0.2.41:8080".parse().unwrap());
    assert_eq!(
        (host.as_str(), path.as_str()),
        ("192.0.2.41:8080", "/x/transportfile")
    );
    assert_eq!(read_href("http://192.0.2.41/x", api).unwrap().0.port(), 80);
    // Link-local addresses (allowed in scripts/privacy-allowlist.txt): refused, IPv4-mapped too.
    let ll4 = std::net::Ipv4Addr::new(169, 254, 0, 1);
    let ll6 = std::net::Ipv6Addr::new(0xfe80, 0, 0, 0, 0, 0, 0, 1);
    let made = [
        format!("http://{ll4}/latest"),
        format!("http://[::ffff:{ll4}]/x"),
        format!("http://[{ll6}]/x"),
    ];
    for bad in made.iter().map(String::as_str).chain([
        "https://192.0.2.41/x",
        "http://registry.example/x",
        "http://user@192.0.2.41/x",
        "http://192.0.2.41/x HTTP/1.1\r\nX-Smuggled: 1\r\n\r\nGET /y",
        "http://192.0.2.41/x#frag",
        "http://127.0.0.1:9100/metrics",
        "http://239.69.1.2/x",
        "http://0.0.0.0/x",
        "http://[::1]:80/x",
        "http://[::ffff:127.0.0.1]:8080/x",
    ]) {
        assert!(read_href(bad, api).is_err(), "{bad:?} let through");
    }
    // A registry on this computer may point to this computer.
    let local: SocketAddr = "127.0.0.1:8010".parse().unwrap();
    assert!(read_href("http://127.0.0.1:8011/x", local).is_ok());
}

#[test]
fn a_hostile_chunk_size_is_refused_not_a_panic() {
    assert!(dechunk(b"ffffffffffffffff\r\nab\r\n0\r\n\r\n").is_err());
    assert!(dechunk(b"+5\r\nabcde\r\n0\r\n\r\n").is_err());
    assert_eq!(dechunk(b"3\r\nabc\r\n0\r\n\r\n").unwrap().unwrap(), b"abc");
    assert_eq!(dechunk(b"3\r\nab").unwrap(), None);
}

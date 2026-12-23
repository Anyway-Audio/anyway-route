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
        ncp: false,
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

#[test]
fn the_host_rule_lets_in_addresses_local_names_and_the_computers_name() {
    let names = vec!["studio-a".to_string()];
    for ok in [
        "192.0.2.10:3212",
        "203.0.113.5",
        "localhost:3212",
        "studio-a.local:3212",
        "Studio-A:3212",
        "[::1]:3212",
        "[2001:db8::1]",
    ] {
        assert!(host_allowed(ok, &names), "{ok}");
    }
    for refused in [
        "evil.example",
        "evil.example:3212",
        "studio-b",
        "192.0.2.010",
        "192.0.2.10:0",
        "192.0.2.10:03212",
        "[::1",
        ".local",
    ] {
        assert!(!host_allowed(refused, &names), "{refused}");
    }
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
            let _ = s
                .write_all(
                    format!(
                        "HTTP/1.1 {status} X\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
                    )
                    .as_bytes(),
                )
                .await;
        }
    });
    (at, seen, task)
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

/// A message on a WebSocket, as a client frames it (RFC 6455 section 5.2), its mask zero.
fn frame(text: &str) -> Vec<u8> {
    let len = u16::try_from(text.len()).unwrap();
    let mut f = vec![0x81, 0x80 | 126];
    f.extend(len.to_be_bytes());
    f.extend([0; 4]);
    f.extend(text.as_bytes());
    f
}

/// The next text of a server.
async fn next_text(s: &mut TcpStream) -> Value {
    let read = async {
        assert_eq!(s.read_u8().await.unwrap(), 0x81);
        let len = match s.read_u8().await.unwrap() {
            126 => usize::from(s.read_u16().await.unwrap()),
            127 => usize::try_from(s.read_u64().await.unwrap()).unwrap(),
            n => usize::from(n),
        };
        let mut text = vec![0; len];
        s.read_exact(&mut text).await.unwrap();
        serde_json::from_slice(&text).unwrap()
    };
    tokio::time::timeout(Duration::from_secs(5), read)
        .await
        .expect("a message")
}

#[tokio::test]
async fn a_controller_watches_a_receiver_over_is12_and_sees_its_activation() {
    let d = Dir::new("is12");
    let core = core(&d);
    let mut s = settings(0);
    (s.connection_api, s.ncp) = (true, true);
    let edits: Arc<AtomicU64> = Default::default();
    let start = Start {
        settings: s.clone(),
        edits: edits.clone(),
        options: Options::default(),
        registries: Vec::new(),
        development: false,
        query_apis: Default::default(),
    };
    let face = core_face(&core, &s, edits);
    let said: Arc<Mutex<Vec<String>>> = Default::default();
    let say = said.clone();
    let say = Arc::new(move |line: String| say.lock().unwrap().push(line));
    let running = super::start(&core, start, None, face, say).await.unwrap();
    let at = running.at;
    // The engine's passes: with none, nothing it says is believed.
    let passing = core.clone();
    let passes = tokio::spawn(async move {
        let begun = Instant::now();
        loop {
            let ms = begun.elapsed().as_millis() as u64;
            lock(&passing).tick(ms, 1_000 + ms);
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
    });
    let (receivers, device) = {
        let n = lock_node(&running.node);
        let r = n.api.resources();
        (r.receivers.clone(), r.devices[0].clone())
    };
    let href = format!("ws://127.0.0.1:{}/x-nmos/ncp/v1.0", at.port());
    assert!(device
        .controls
        .iter()
        .any(|c| c.kind == "urn:x-nmos:control:ncp/v1.0" && c.href == href));

    let ask = |more: &str| {
        format!("GET /x-nmos/ncp/v1.0 HTTP/1.1\r\nHost: 127.0.0.1\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Version: 13\r\nSec-WebSocket-Key: dGhlIHNhbXBsZSBub25jZQ==\r\n{more}\r\n")
    };
    let (status, _) = http(at, &ask("Origin: http://evil.example\r\n")).await;
    assert_eq!(status, 403);
    // More sessions than the short requests' places: they hold none of them.
    let mut open = Vec::new();
    for _ in 0..MAX_PER_PEER {
        let mut c = TcpStream::connect(at).await.unwrap();
        c.write_all(ask("").as_bytes()).await.unwrap();
        let mut head = Vec::new();
        while !head.ends_with(b"\r\n\r\n") {
            head.push(c.read_u8().await.unwrap());
        }
        assert!(head.starts_with(b"HTTP/1.1 101 "));
        open.push(c);
    }
    let (status, _) = http(
        at,
        "GET /x-nmos/node/v1.3/self HTTP/1.1\r\nHost: 127.0.0.1\r\n\r\n",
    )
    .await;
    assert_eq!(status, 200);

    let c = &mut open[0];
    let command = |oid: &Value, level: u8, index: u8, arguments: Value| {
        frame(
            &serde_json::json!({"messageType": 0, "commands": [{"handle": 1, "oid": oid,
            "methodId": {"level": level, "index": index}, "arguments": arguments}]})
            .to_string(),
        )
    };
    let role = format!("receiver-{}", receivers[0].core.id);
    let find = serde_json::json!({"path": ["receivers", role]});
    c.write_all(&command(&1.into(), 2, 2, find)).await.unwrap();
    let r = next_text(c).await;
    let oid = r["responses"][0]["result"]["value"][0]["oid"].clone();
    assert!(oid.is_u64(), "{r}");
    // A setting of the monitor is an operator's, as an NMOS peer is; a label is not.
    for (level, index, value, want) in [(3, 3, 1.into(), 200), (1, 6, Value::from("x"), 401)] {
        let set = serde_json::json!({"id": {"level": level, "index": index}, "value": value});
        c.write_all(&command(&oid, 1, 2, set)).await.unwrap();
        let r = next_text(c).await;
        assert_eq!(r["responses"][0]["result"]["status"], want, "{r}");
    }
    let subscribe = serde_json::json!({"messageType": 3, "subscriptions": [oid]}).to_string();
    c.write_all(&frame(&subscribe)).await.unwrap();
    assert_eq!(next_text(c).await["messageType"], 4);

    let body = serde_json::json!({
        "master_enable": true,
        "activation": {"mode": "activate_immediate"},
        "transport_file": {"data": DESK_SDP, "type": "application/sdp"},
    })
    .to_string();
    let patch = format!(
        "PATCH /x-nmos/connection/v1.1/single/receivers/{}/staged HTTP/1.1\r\nHost: 127.0.0.1\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{body}",
        receivers[0].core.id,
        body.len()
    );
    assert_eq!(http(at, &patch).await.0, 200);
    // connectionStatus: healthy with the activation, as BCP-008-01 has it, then, no packet
    // coming in the 1 s set above, unhealthy.
    let mut seen = Vec::new();
    while seen.len() < 2 {
        for n in next_text(c).await["notifications"].as_array().unwrap() {
            let e = &n["eventData"];
            if e["propertyId"] == serde_json::json!({"level": 4, "index": 4}) {
                seen.push(e["value"].clone());
            }
        }
    }
    assert_eq!(seen, [1, 3]);

    // Activated again as it is, again and again, and an unrelated send removed: the dead
    // Receiver stays unhealthy, with its count, and /active keeps its activation.
    let monitor = |n: &Shared_| {
        let n = lock_node(n);
        n.monitors.as_ref().unwrap().ncp.with_device(|d, _| {
            let m = d
                .monitor(Direction::Receiver, receivers[0].core.id)
                .unwrap();
            (m.overall(), m.property(4, 6).unwrap())
        })
    };
    assert_eq!(monitor(&running.node), (3, 1.into()));
    for _ in 0..3 {
        assert_eq!(http(at, &patch).await.0, 200);
        assert_eq!(monitor(&running.node), (3, 1.into()));
    }
    let activated = |n: &Shared_| {
        let n = lock_node(n);
        let a = n.api.receiver_active(receivers[0].core.id).unwrap();
        a.activation.activation_time
    };
    let before = activated(&running.node);
    assert!(before.is_some());
    let send = lock(&core).patch().sends[0].id;
    lock(&core).remove_send(0, 1_000, send).unwrap();
    let until = Instant::now() + Duration::from_secs(5);
    while !lock_node(&running.node).api.resources().senders.is_empty() {
        assert!(Instant::now() < until, "the send is gone from the node");
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    assert_eq!(monitor(&running.node), (3, 1.into()));
    assert_eq!(activated(&running.node), before);

    // A reset takes the fault's message from everybody: the history keeps it.
    let c = &mut open[1];
    let nothing = serde_json::json!({});
    c.write_all(&command(&oid, 4, 3, nothing)).await.unwrap();
    assert_eq!(next_text(c).await["responses"][0]["result"]["status"], 200);
    let line = said
        .lock()
        .unwrap()
        .iter()
        .any(|l| l.contains("reset (it said: Connection: ") && l.ends_with("by 127.0.0.1"));
    assert!(line, "{:?}", said.lock().unwrap());

    // The node stops: so do its sessions.
    running.stop().await;
    passes.abort();
    let ended = tokio::time::timeout(Duration::from_secs(5), async {
        let mut rest = Vec::new();
        for c in &mut open {
            c.read_to_end(&mut rest).await.unwrap();
        }
    });
    ended.await.expect("every session is closed");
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

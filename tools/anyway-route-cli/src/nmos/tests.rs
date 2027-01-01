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

/// What a [`fake_registry`] was sent: the method, the path and the body.
type Seen = Arc<Mutex<Vec<(String, String, Value)>>>;

/// A registry on loopback that answers every call as `answer` says and records it.
async fn fake_registry(
    answer: impl Fn(&str, &str) -> u16 + Send + Sync + 'static,
) -> (SocketAddr, Seen, tokio::task::JoinHandle<()>) {
    fake_registry_that(move |method, path, _| answer(method, path)).await
}

/// The same, by the body too.
async fn fake_registry_that(
    answer: impl Fn(&str, &str, &Value) -> u16 + Send + Sync + 'static,
) -> (SocketAddr, Seen, tokio::task::JoinHandle<()>) {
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
            let json = serde_json::from_slice(&body).unwrap_or(Value::Null);
            let status = answer(&method, &path, &json);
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

/// What the registry refuses stands as an alert, in words, until it is taken; the history names
/// it the same way.
#[tokio::test]
async fn what_the_registry_refuses_is_an_alert_until_it_is_taken() {
    let d = Dir::new("refuses");
    let core = core(&d);
    let refuses = Arc::new(std::sync::atomic::AtomicBool::new(true));
    let no = refuses.clone();
    let (at, _seen, reg_task) =
        fake_registry_that(move |method, path, body| match (method, path) {
            ("POST", p) if p.contains("/health/nodes/") => 200,
            ("POST", _) if body["type"] == "sender" && no.load(Ordering::SeqCst) => 400,
            ("POST", _) => 201,
            _ => 204,
        })
        .await;
    let node = Arc::new(Mutex::new(Node::new(
        &lock(&core),
        settings(DEFAULT_PORT),
        Cors::default(),
        tai_now(),
        Default::default(),
    )));
    // By the name the discovery gives it, so that the first pass does not change it.
    lock_node(&node).set_registries(vec![(format!("http://{at}"), (at, 0))]);
    let say: Arc<dyn Fn(String) + Send + Sync> = {
        let core = core.clone();
        Arc::new(move |l| lock(&core).say(1_000, 0, l))
    };
    let (stop, stopping) = watch::channel(false);
    let start = Instant::now();
    let task = tokio::spawn(register(node.clone(), start, say.clone(), stopping.clone()));
    let face = core_face(&core, &settings(DEFAULT_PORT), Default::default());
    let found = Discovery::new(&[at], false, "Studio A");
    let passes = tokio::spawn(refresh(
        node.clone(),
        core.clone(),
        found,
        None,
        say,
        stopping,
        face,
    ));
    let alerts = || -> Vec<(u8, String)> {
        let c = lock(&core);
        let all = c.health().alerts().iter();
        all.map(|a| (a.kind.number(), a.text.clone())).collect()
    };
    let why = "The registry's own log says why.";
    let want = format!(
        "NMOS: the registry {at} refuses 1 of 7 entries: send studio-a (400). Controllers there do not see it. {why}"
    );
    until("the alert", || !alerts().is_empty()).await;
    assert_eq!(alerts(), [(31, want)]);
    let line = format!("NMOS: the registry {at} refuses send studio-a (400). Controllers there do not see it. {why} It is sent again when it changes");
    let said = |line: &str| {
        let c = lock(&core);
        let all = c.history().since(0);
        all.iter().filter(|e| e.line == line).count()
    };
    assert_eq!(said(&line), 1);
    // It has changed, and is taken: the alert goes.
    refuses.store(false, Ordering::SeqCst);
    let rename = |to: &str| {
        let mut c = lock(&core);
        let id = c.patch().sends[0].id;
        c.rename_send(0, 1_000, id, to.into()).unwrap();
    };
    rename("Stage left");
    until("no alert", || alerts().is_empty()).await;
    // A change of what the registry holds is refused: it is seen, but not as it is.
    refuses.store(true, Ordering::SeqCst);
    rename("Stage right");
    until("the alert again", || !alerts().is_empty()).await;
    let want = format!(
        "NMOS: the registry {at} refuses 1 of 7 entries: send Stage right (400). Controllers there see it as it was before. {why}"
    );
    assert_eq!(alerts(), [(31, want)]);
    let _ = stop.send(true);
    task.abort();
    passes.abort();
    reg_task.abort();
}

#[test]
fn what_is_refused_is_named_three_at_most_and_the_engine_as_itself() {
    use super::refused::Refused;
    let d = Dir::new("refused-words");
    let core = core(&d);
    let n = Node::new(
        &lock(&core),
        settings(DEFAULT_PORT),
        Cors::default(),
        t(1),
        Default::default(),
    );
    let all = n.api.resources();
    let (reg, why) = ("192.0.2.5:8010", "The registry's own log says why.");
    let alert = |r: &Refused| r.alert(all, Some(reg));
    let mut r = Refused::default();
    assert_eq!(alert(&r), None);
    let (send, source, flow) = (
        all.senders[0].core.id,
        all.sources[0].core.id,
        all.flows[0].core.id,
    );
    // As they come: sends and receivers are named first.
    for id in [source, flow] {
        assert!(r.refuse(all, reg, (id, 400), false).is_some());
    }
    let two = "the registry 192.0.2.5:8010 refuses 2 of 7 entries: source studio-a, flow studio-a (400). Controllers there do not see them.";
    assert_eq!(alert(&r), Some(format!("{two} {why}")));
    r.refuse(all, reg, (send, 403), false);
    for x in &all.receivers {
        r.refuse(all, reg, (x.core.id, 400), false);
    }
    let five = "the registry 192.0.2.5:8010 refuses 5 of 7 entries: send studio-a, receiver Out 1-2, receiver Out 3-4 and 2 more (400, 403). Controllers there do not see them.";
    assert_eq!(alert(&r), Some(format!("{five} {why}")));
    let elsewhere = r.alert(all, Some("192.0.2.6:8010")).unwrap();
    assert!(elsewhere.ends_with("now, and has not sent them there either."));
    // One of them it holds as it was.
    r.took(send);
    r.refuse(all, reg, (send, 400), false);
    assert!(alert(&r)
        .unwrap()
        .contains("do not see them, or see them as they were before."));
    // The device refused: the engine as a whole, and nothing below it by itself.
    let mut r = Refused::default();
    let device = all.devices[0].core.id;
    let line = r.refuse(all, reg, (device, 400), false).unwrap();
    let engine = format!(
        "the registry {reg} refuses this engine (400). Controllers there do not see it. {why}"
    );
    assert_eq!(
        line,
        format!("NMOS: {engine} It is sent again when it changes")
    );
    assert_eq!(r.refuse(all, reg, (send, 400), false), None);
    assert_eq!(alert(&r), Some(engine));
    r.took(device);
    assert!(alert(&r)
        .unwrap()
        .contains("refuses 1 of 7 entries: send studio-a"));
    // Everything is sent afresh; and one that is no entry any more says nothing.
    r.afresh();
    assert_eq!(alert(&r), None);
    assert_eq!(
        r.refuse(all, reg, (Uuid::new_v4([7; 16]), 400), false),
        None
    );
    assert_eq!(alert(&r), None);
}

/// A node with these registries, and its calls answered at a time of the test's own: the status
/// for the registry's name, `HB` or the kind of the entry.
struct Timed {
    node: Node,
    _dir: Dir,
    core: Shared,
    start: Instant,
    lines: Vec<String>,
}

impl Timed {
    fn new(tag: &str, registries: &[&str]) -> Timed {
        let dir = Dir::new(tag);
        let core = core(&dir);
        let mut node = Node::new(
            &lock(&core),
            settings(DEFAULT_PORT),
            Cors::default(),
            t(1),
            Default::default(),
        );
        let at = |n: usize| SocketAddr::from(([192, 0, 2, n as u8 + 1], 8010));
        let all = registries.iter().enumerate();
        node.set_registries(
            all.map(|(n, r)| (r.to_string(), (at(n), n as u32)))
                .collect(),
        );
        Timed {
            node,
            _dir: dir,
            core,
            start: Instant::now(),
            lines: Vec::new(),
        }
    }

    /// Every call due in these seconds, as [`register`] makes them.
    fn run(
        &mut self,
        secs: std::ops::RangeInclusive<u64>,
        mut answer: impl FnMut(&str, &str) -> Answer,
    ) {
        for now in secs.map(Duration::from_secs) {
            while let Some(call) = self.node.registrar.poll(now) {
                let kind = match &call.body {
                    None => "HB".to_string(),
                    Some(b) => {
                        let v: Value = serde_json::from_slice(b).unwrap();
                        v["type"].as_str().unwrap().to_string()
                    }
                };
                let a = answer(&call.registry, &kind);
                self.node.registrar.answer(now, a);
                if let (Some(id), Answer::Status(200 | 201)) = (entry_of(&call), a) {
                    self.node.refused.took(id);
                }
                self.lines.extend(self.node.take_lines_at(self.start + now));
            }
            self.lines.extend(self.node.take_lines_at(self.start + now));
        }
    }
}

#[test]
fn a_registry_that_forgets_at_every_heartbeat_does_not_fill_the_history() {
    let mut n = Timed::new("forgetful", &["a"]);
    let mut beats = 0;
    n.run(0..=3_600, |_, kind| match kind {
        "HB" => {
            beats += 1;
            Answer::Status(404)
        }
        "sender" => Answer::Status(400),
        _ => Answer::Status(201),
    });
    assert!(beats > 600, "{beats}");
    let count = |n: &Timed, what: &str| n.lines.iter().filter(|l| l.contains(what)).count();
    let up = "registered with the registry a";
    // At the start, and in the first round, before it is known to go on.
    assert_eq!(count(&n, up), 2);
    assert_eq!(count(&n, "refuses send studio-a"), 2);
    assert_eq!(count(&n, "a forgot this node"), 1);
    let more = "NMOS: the registry a had to be sent everything";
    assert!((5..=6).contains(&count(&n, more)), "every ten minutes");
    assert!(n.lines.len() <= 10, "{:#?}", n.lines);
    assert!(n.node.refused_now().is_some(), "the alert stands");
    // It fails, and comes back: that is said, each time, and the rounds not told of yet.
    for hour in [2, 3] {
        let from = hour * 3_600;
        let (told, ups) = (count(&n, more), count(&n, up));
        n.run(from..=from, |_, _| Answer::Failed);
        n.run(from + 1..=from + 90, |_, kind| match kind {
            "HB" => Answer::Status(200),
            _ => Answer::Status(201),
        });
        assert_eq!(count(&n, "a did not answer"), hour as usize - 1);
        assert_eq!(count(&n, up), ups + 1);
        assert_eq!(count(&n, more), told + usize::from(hour == 2));
    }
}

#[test]
fn a_move_from_a_registry_that_forgets_to_another_is_said() {
    let mut n = Timed::new("moved", &["a", "b"]);
    let answers = |registry: &str, kind: &str| match (registry, kind) {
        ("a", "HB") => Answer::Status(404),
        (_, "HB") => Answer::Status(200),
        _ => Answer::Status(201),
    };
    n.run(0..=20, answers);
    // Its advertisement goes, with no failure; the other still held the engine.
    let b = SocketAddr::from(([192, 0, 2, 2], 8010));
    n.node.set_registries(vec![("b".to_string(), (b, 1))]);
    let before = n.lines.len();
    n.run(21..=400, answers);
    let said = &n.lines[before..];
    let count = |what: &str| said.iter().filter(|l| l.contains(what)).count();
    assert_eq!(count("registered with the registry b"), 1, "{said:#?}");
    assert_eq!(
        count("the registry a had to be sent everything"),
        1,
        "{said:#?}"
    );
}

#[test]
fn after_a_failover_the_alert_says_which_registry_is_in_use() {
    let mut n = Timed::new("failover-words", &["a", "b"]);
    let answers = |a_fails: bool| {
        move |registry: &str, kind: &str| match (registry, kind) {
            ("a", _) if a_fails => Answer::Failed,
            (_, "HB") => Answer::Status(200),
            (_, "sender") => Answer::Status(400),
            _ => Answer::Status(201),
        }
    };
    n.run(0..=4, answers(false));
    let first = "the registry 192.0.2.1:8010 refuses 1 of 7 entries: send studio-a (400). Controllers there do not see it. The registry's own log says why.";
    assert_eq!(n.node.refused_now().as_deref(), Some(first));
    // Another takes over, which still held the engine (200 to the first heartbeat).
    n.run(5..=6, answers(true));
    assert_eq!(n.node.registrar.registry().unwrap().name, "b");
    let now = format!(
        "{first} The engine is registered with 192.0.2.2:8010 now, and has not sent it there either."
    );
    assert_eq!(n.node.refused_now(), Some(now));
}

#[test]
fn the_entries_of_sends_that_are_gone_are_not_kept() {
    let mut n = Timed::new("gone", &["a"]);
    let refuse = |_: &str, kind: &str| match kind {
        "HB" => Answer::Status(200),
        "sender" => Answer::Status(400),
        _ => Answer::Status(201),
    };
    n.run(0..=1, refuse);
    let kept = n.node.refused.kept();
    assert_eq!(kept, 7);
    for i in 0..20u64 {
        let id = {
            let mut c = lock(&n.core);
            let send = anyway_route::core::core::NewSend {
                name: format!("more {i}"),
                sources: vec![1, 2],
                enabled: true,
            };
            c.add_send(0, 1_000, send).unwrap()
        };
        n.node.refresh(&lock(&n.core), t(10 + 2 * i));
        n.run(0..=1, refuse);
        assert!(n.node.refused_now().unwrap().contains("refuses 2 of 10"));
        lock(&n.core).remove_send(0, 1_000, id).unwrap();
        n.node.refresh(&lock(&n.core), t(11 + 2 * i));
        n.node.refused_now();
        assert_eq!(n.node.refused.kept(), kept, "{i}");
    }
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
            .any(|l| l.contains("refuses send") && l.contains("(400)"))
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
        map: None,
        ours: None,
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
        map: None,
        ours: None,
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
    core_face_with(core, settings, edits, Default::default())
}

fn core_face_with(
    core: &Shared,
    settings: &NodeSettings,
    edits: Arc<AtomicU64>,
    known: SharedKnown,
) -> FaceFn {
    let (core, settings) = (core.clone(), settings.clone());
    Arc::new(move |peer| {
        Box::new(anyway_route::core::nmos::connection::CoreFace {
            core: core.clone(),
            settings: settings.clone(),
            now: Arc::new(|| (0, 5_000)),
            tai: Arc::new(tai_now),
            edits: edits.clone(),
            known: known.clone(),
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
    let of_output = |e: &anyway_route::core::history::Event| {
        e.line.starts_with("output 1 (") && e.line.ends_with("): \"Desk A\" channel 1, was nothing")
    };
    assert!(lock(&core).history().since(0).iter().any(of_output));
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
        activated: Default::default(),
        options: Options::default(),
        registries: Vec::new(),
        development: false,
        query_apis: Default::default(),
        map: None,
        ours: None,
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
    let (receivers, sender, device) = {
        let n = lock_node(&running.node);
        let r = n.api.resources();
        let sender = r.senders[0].core.id;
        (r.receivers.clone(), sender, r.devices[0].clone())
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
    // A monitor's role is made of the ID of its Receiver or Sender, so the two stay together.
    let find = serde_json::json!({"path": ["senders", format!("sender-{sender}")]});
    c.write_all(&command(&1.into(), 2, 2, find)).await.unwrap();
    let r = next_text(c).await;
    assert!(
        r["responses"][0]["result"]["value"][0]["oid"].is_u64(),
        "{r}"
    );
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
    // Each change that one message makes is told, in its order (MS-05-02).
    let sets: Vec<Value> = [2, 3, 1]
        .iter()
        .map(|v| {
            serde_json::json!({"handle": 1, "oid": oid, "methodId": {"level": 1, "index": 2},
            "arguments": {"id": {"level": 3, "index": 3}, "value": v}})
        })
        .collect();
    let sets = serde_json::json!({"messageType": 0, "commands": sets}).to_string();
    c.write_all(&frame(&sets)).await.unwrap();
    assert_eq!(next_text(c).await["messageType"], 1);
    let mut told = Vec::new();
    while told.len() < 3 {
        for n in next_text(c).await["notifications"].as_array().unwrap() {
            let e = &n["eventData"];
            if e["propertyId"] == serde_json::json!({"level": 3, "index": 3}) {
                told.push(e["value"].clone());
            }
        }
    }
    assert_eq!(told, [2, 3, 1]);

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

#[tokio::test]
async fn a_channel_map_is_changed_over_http_in_one_edit_and_registered_at_once() {
    use anyway_route::core::nmos::connection::CoreFace;
    use anyway_route::core::nmos::mapping::CARD;
    let d = Dir::new("is08http");
    let core = core(&d);
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).await.unwrap();
    let at = listener.local_addr().unwrap();
    let mut s = settings(at.port());
    s.connection_api = true;
    let edits: Arc<AtomicU64> = Default::default();
    let mut n = Node::new(
        &lock(&core),
        s.clone(),
        Cors::default(),
        t(1),
        edits.clone(),
    );
    let (c, e, known) = (core.clone(), edits.clone(), n.known.clone());
    n.map = Some(Arc::new(move |peer| CoreMap {
        core: c.clone(),
        known: known.clone(),
        now: Arc::new(|| (0, 5_000)),
        tai: Arc::new(tai_now),
        edits: e.clone(),
        who: CoreFace::source(peer),
    }));
    let node = Arc::new(Mutex::new(n));
    let task = tokio::spawn(serve(
        listener,
        node.clone(),
        Options::default(),
        core_face(&core, &s, edits.clone()),
    ));
    let get = |path: &str| format!("GET /x-nmos/{path} HTTP/1.1\r\nHost: 127.0.0.1\r\n\r\n");
    let (status, body) = http(at, &get("")).await;
    assert_eq!(status, 200);
    assert!(String::from_utf8_lossy(&body).contains("channelmapping/"));
    let (status, body) = http(at, &get("channelmapping/v1.0/map/active")).await;
    assert_eq!(status, 200);
    let v: Value = serde_json::from_slice(&body).unwrap();
    let send = v["map"]
        .as_object()
        .unwrap()
        .keys()
        .find(|k| k.starts_with("send-"))
        .unwrap()
        .clone();
    let post = |mode: Value| {
        let body = serde_json::json!({"activation": mode, "action": {
            &send: {"0": {"input": CARD, "channel_index": 1}, "1": {"input": CARD, "channel_index": 0}},
        }})
        .to_string();
        format!(
            "POST /x-nmos/channelmapping/v1.0/map/activations HTTP/1.1\r\nHost: 127.0.0.1\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{body}",
            body.len()
        )
    };
    let version = |n: &Node| n.api.resources().sources[0].core.version;
    let before = version(&lock_node(&node));
    let (status, answer) = http(at, &post(serde_json::json!({"mode": "activate_immediate"}))).await;
    assert_eq!(status, 200, "{}", String::from_utf8_lossy(&answer));
    assert_eq!(lock(&core).patch().sends[0].sources, [2, 1]);
    assert!(version(&lock_node(&node)) > before);
    // A pass that finds nothing new bumps nothing.
    let after = version(&lock_node(&node));
    lock_node(&node).refresh(&lock(&core), t(2));
    lock_node(&node).refresh(&lock(&core), t(3));
    let settled = version(&lock_node(&node));
    lock_node(&node).refresh(&lock(&core), t(4));
    assert_eq!(version(&lock_node(&node)), settled);
    assert!(settled >= after);
    // Scheduled, then cancelled: each is said, by whom.
    let nmos = |c: &Core| -> Vec<(String, bool)> {
        let all = c.history().since(0);
        let of = |e: &anyway_route::core::history::Event| {
            (e.line.clone(), e.source.peer.starts_with("127.0.0.1:"))
        };
        let all = all.iter().filter(|e| {
            e.line.contains("a channel map for") || e.line.contains("the channel map for")
        });
        all.map(of).collect()
    };
    let later =
        serde_json::json!({"mode": "activate_scheduled_relative", "requested_time": "60:0"});
    let (status, body) = http(at, &post(later)).await;
    assert_eq!(status, 202);
    let v: Value = serde_json::from_slice(&body).unwrap();
    let id = v.as_object().unwrap().keys().next().unwrap();
    let (status, body) = http(
        at,
        &format!("DELETE /x-nmos/channelmapping/v1.0/map/activations/{id} HTTP/1.1\r\nHost: 127.0.0.1\r\n\r\n"),
    )
    .await;
    assert_eq!((status, body.len()), (204, 0));
    let name = lock(&core).patch().sends[0].name.clone();
    let due = "1970-01-01T00:01:05Z";
    let of = format!("channel map for send {name:?}");
    let mut said = vec![
        (format!("NMOS: a {of} is scheduled for {due}"), true),
        (
            format!("NMOS: the {of} scheduled for {due} is deleted"),
            true,
        ),
    ];
    assert_eq!(nmos(&lock(&core)), said);
    // Scheduled, and due when a request comes (nothing polls here): made by the schedule, not
    // by the one who asks, and who scheduled it is said.
    let seen = lock(&core).history().since(0).last().unwrap().seq;
    let soon =
        serde_json::json!({"mode": "activate_scheduled_relative", "requested_time": "0:1000000"});
    let (status, _) = http(at, &post(soon)).await;
    assert_eq!(status, 202);
    lock(&core)
        .set_send_sources(0, 5_000, 1, vec![1, 2])
        .unwrap();
    tokio::time::sleep(Duration::from_millis(20)).await;
    let (status, _) = http(at, &get("channelmapping/v1.0/map/active")).await;
    assert_eq!(status, 200);
    assert_eq!(lock(&core).patch().sends[0].sources, [2, 1]);
    said.push((
        format!("NMOS: a {of} is scheduled for 1970-01-01T00:00:05Z"),
        true,
    ));
    said.push((
        format!("NMOS: the {of}, scheduled at 1970-01-01T00:00:05Z by 127.0.0.1, is made"),
        false,
    ));
    assert_eq!(nmos(&lock(&core)), said);
    // What it wrote over is named.
    let over = |e: &anyway_route::core::history::Event| e.line == "inputs 2, 1, was 1, 2";
    assert!(lock(&core).history().since(seen).iter().any(over));
    let made = lock(&core).history().since(seen);
    let of_schedule = CoreFace::source(None);
    assert!(made.iter().filter(|e| e.source == of_schedule).count() >= 2);
    // The same for a send and receivers over IS-05: one by one, and in a bulk request.
    let (tx, rx) = {
        let n = lock_node(&node);
        let all = n.api.resources();
        let ids = all.receivers.iter().map(|r| r.core.id).collect::<Vec<_>>();
        (all.senders[0].core.id, ids)
    };
    let is05 = |how: &str, path: &str, body: Value| {
        let body = body.to_string();
        format!(
            "{how} /x-nmos/connection/v1.1/{path} HTTP/1.1\r\nHost: 127.0.0.1\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{body}",
            body.len()
        )
    };
    let staged = format!("single/senders/{tx}/staged");
    let at_60 = serde_json::json!({"master_enable": false, "activation":
        {"mode": "activate_scheduled_relative", "requested_time": "60:0"}});
    let seen = lock(&core).history().since(0).last().unwrap().seq;
    let (status, _) = http(at, &is05("PATCH", &staged, at_60.clone())).await;
    assert_eq!(status, 202);
    // Refused, as it is locked: nothing is said.
    let (status, _) = http(at, &is05("PATCH", &staged, at_60.clone())).await;
    assert_eq!(status, 423);
    let none = serde_json::json!({"activation": {"mode": null}});
    let (status, _) = http(at, &is05("PATCH", &staged, none)).await;
    assert_eq!(status, 200);
    let all: Vec<Value> = rx[..2]
        .iter()
        .map(|id| serde_json::json!({"id": id, "params": at_60}))
        .collect();
    let (status, _) = http(at, &is05("POST", "bulk/receivers", all.into())).await;
    assert_eq!(status, 200);
    let mut face = DynFace(core_face(&core, &s, edits.clone())(None));
    let left = lock_node(&node).make_changes(tai_now().checked_add(t(61)).unwrap(), &mut face);
    assert_eq!(left, Vec::<String>::new());
    let outs = {
        let n = lock_node(&node);
        let mut names = [n.name_of(rx[0]), n.name_of(rx[1])];
        names.sort();
        assert_eq!(names[0], "receiver \"Out 1-2\"");
        names.join(", ")
    };
    let said: Vec<_> = lock(&core)
        .history()
        .since(seen)
        .into_iter()
        .filter(|e| e.line.contains("change of "))
        .map(|e| (e.line, e.source.peer.is_empty()))
        .collect();
    assert_eq!(
        said,
        [
            (format!("NMOS: a change of send {name:?} is scheduled for {due}"), false),
            (format!("NMOS: the change of send {name:?} scheduled for {due} is deleted"), false),
            (format!("NMOS: a change of {outs} is scheduled for {due}"), false),
            (format!("NMOS: the change of {outs}, scheduled at 1970-01-01T00:00:05Z by 127.0.0.1, is made"), true),
        ]
    );
    // A salvo of 20, each of one output, as a controller makes that posts them one by one: all
    // of them are taken.
    lock_node(&node).change_rate = Default::default();
    let one = |n: u32| {
        let action = serde_json::json!({&send: {(n % 2).to_string(): {"input": CARD, "channel_index": n / 2 % 2}}});
        let body =
            serde_json::json!({"activation": {"mode": "activate_immediate"}, "action": action});
        let body = body.to_string();
        format!(
            "POST /x-nmos/channelmapping/v1.0/map/activations HTTP/1.1\r\nHost: 127.0.0.1\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{body}",
            body.len()
        )
    };
    for n in 0..20 {
        let (status, body) = http(at, &one(n)).await;
        assert_eq!(status, 200, "{n}: {}", String::from_utf8_lossy(&body));
    }
    assert_eq!(lock(&core).patch().sends[0].sources, [2, 2]);
    // One address asks for more than its share in a second: refused, and nothing changed.
    {
        let mut n = lock_node(&node);
        let may = n.limits();
        let peer = IpAddr::V4(Ipv4Addr::LOCALHOST);
        // Taken as of a minute from now: nothing is back before the request is read, however
        // long a held-up machine takes to send it.
        let ahead = Instant::now() + Duration::from_secs(60);
        while n.change_rate.take(peer, 1, may, ahead).is_ok() {}
    }
    let (status, body) = http(at, &one(20)).await;
    assert_eq!(status, 503);
    assert!(String::from_utf8_lossy(&body).contains("nothing was changed, try again"));
    assert_eq!(lock(&core).patch().sends[0].sources, [2, 2]);
    // Reading is not limited.
    let (status, _) = http(at, &get("channelmapping/v1.0/map/active")).await;
    assert_eq!(status, 200);
    task.abort();
}

/// An engine of `outputs` outputs, served over HTTP, its two NMOS faces counting together.
struct Served {
    core: Shared,
    node: Arc<Mutex<Node>>,
    edits: Arc<AtomicU64>,
    at: SocketAddr,
    task: tokio::task::JoinHandle<()>,
    _dir: Dir,
}

async fn served(tag: &str, outputs: u16) -> Served {
    use anyway_route::core::nmos::connection::CoreFace;
    let d = Dir::new(tag);
    let mut c = Core::open_with(
        Store::at(d.0.join("patch.toml")),
        None,
        NewPatch {
            card: Some(anyway_route::core::patch::CardKind::Virtual),
            name: "Studio A".into(),
            device: Some("Example Output".into()),
            outputs: (1..=outputs).map(|n| format!("Out {n}")).collect(),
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
    let core = Arc::new(Mutex::new(c));
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).await.unwrap();
    let at = listener.local_addr().unwrap();
    let mut s = settings(at.port());
    s.connection_api = true;
    let edits: Arc<AtomicU64> = Default::default();
    let mut n = Node::new(
        &lock(&core),
        s.clone(),
        Cors::default(),
        t(1),
        edits.clone(),
    );
    let (c, e, known) = (core.clone(), edits.clone(), n.known.clone());
    let face = core_face_with(&core, &s, edits.clone(), known.clone());
    n.map = Some(Arc::new(move |peer| CoreMap {
        core: c.clone(),
        known: known.clone(),
        now: Arc::new(|| (0, 5_000)),
        tai: Arc::new(tai_now),
        edits: e.clone(),
        who: CoreFace::source(peer),
    }));
    let node = Arc::new(Mutex::new(n));
    let task = tokio::spawn(serve(listener, node.clone(), Options::default(), face));
    let task = tokio::spawn(async move {
        let _ = task.await;
    });
    Served {
        core,
        node,
        edits,
        at,
        task,
        _dir: d,
    }
}

/// `PATCH` of Receiver `rx`: play stream `n`, now.
fn play(rx: Uuid, n: usize) -> String {
    let sdp = DESK_SDP
        .replace("Desk A", &format!("Desk {n}"))
        .replace("239.69.1.2", &format!("239.69.2.{}", n + 1));
    let body = serde_json::json!({
        "master_enable": true,
        "activation": {"mode": "activate_immediate"},
        "transport_file": {"data": sdp, "type": "application/sdp"},
    })
    .to_string();
    format!(
        "PATCH /x-nmos/connection/v1.1/single/receivers/{rx}/staged HTTP/1.1\r\nHost: 127.0.0.1\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{body}",
        body.len()
    )
}

#[tokio::test]
async fn a_salvo_over_every_receiver_and_output_twice_passes_whole() {
    let e = served("salvo", 64).await;
    let rx: Vec<Uuid> = {
        let n = lock_node(&e.node);
        n.api
            .resources()
            .receivers
            .iter()
            .map(|r| r.core.id)
            .collect()
    };
    assert_eq!(rx.len(), 32);
    for round in 0..2 {
        for (i, id) in rx.iter().enumerate() {
            let (status, body) = http(e.at, &play(*id, (i + round) % 32)).await;
            assert_eq!(
                status,
                200,
                "{round} {i}: {}",
                String::from_utf8_lossy(&body)
            );
        }
    }
    assert_eq!(e.edits.load(Ordering::SeqCst), 64);
    // And a map for each output pair in the same go, twice: its two channels off, one by one.
    for channel in 0..2 {
        for first in (1..=64).step_by(2) {
            if first == 1 || first == 63 {
                continue;
            }
            let body = serde_json::json!({"activation": {"mode": "activate_immediate"}, "action":
                {format!("out-{first}"): {channel.to_string(): {"input": null, "channel_index": null}}}})
            .to_string();
            let ask = format!(
                "POST /x-nmos/channelmapping/v1.0/map/activations HTTP/1.1\r\nHost: 127.0.0.1\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{body}",
                body.len()
            );
            let (status, body) = http(e.at, &ask).await;
            assert_eq!(status, 200, "{first}: {}", String::from_utf8_lossy(&body));
        }
    }
    assert_eq!(e.edits.load(Ordering::SeqCst), 124);
    let playing = |o| lock(&e.core).patch().plays(o).map(|(n, _)| n.to_string());
    assert_eq!(playing(1).as_deref(), Some("Desk 1"));
    assert_eq!(playing(63).as_deref(), Some("Desk 0"));
    e.task.abort();
}

#[tokio::test]
async fn a_flood_over_is05_leaves_the_history_and_the_disk_alone() {
    let e = served("flood", 4).await;
    let rx = lock_node(&e.node).api.resources().receivers[0].core.id;
    lock(&e.core).say(1, 0, "what was there before");
    let start = Instant::now();
    let (mut taken, mut refused) = (0u64, 0u64);
    while start.elapsed() < Duration::from_secs(5) {
        match http(e.at, &play(rx, (taken % 2) as usize)).await {
            (200, _) => taken += 1,
            (503, body) => {
                refused += 1;
                assert!(String::from_utf8_lossy(&body).contains("nothing was changed"));
            }
            (s, b) => panic!("{s}: {}", String::from_utf8_lossy(&b)),
        }
    }
    // One save a change: the burst, and 20 a second.
    let most = 64 + 20 * (start.elapsed().as_secs() + 1);
    let edits = e.edits.load(Ordering::SeqCst);
    println!("taken {taken}, refused {refused}, saved {edits}");
    assert_eq!(edits, taken);
    // On a machine that answers fewer than 20 a second none is refused, and none needs to be.
    let asked = taken + refused;
    assert!((asked.min(64)..=most).contains(&taken), "{taken} {refused}");
    let c = lock(&e.core);
    let all = c.history().since(0);
    let of = |what: &str| all.iter().filter(|e| e.line.contains(what)).count();
    println!("{} lines", all.len());
    assert_eq!(of("what was there before"), 1);
    let said = of("are refused for now: more than 64 changes at once");
    assert_eq!(said, usize::from(refused > 0));
    // Five changes with their lines; the test's clock stands still, so no minute is over.
    assert!(
        all.len() < 30,
        "{:#?}",
        all.iter().map(|e| &e.line).collect::<Vec<_>>()
    );
    let c2 = c.events().newest(1_000).count();
    assert!(c2 < 30, "{c2}");
    drop(c);
    e.task.abort();
}

/// Every form of a request the APIs take as a change is counted as one, by asking them: each is
/// sent to both, and what is made or waits must have been counted. The forms are the schema's and
/// those serde reads beyond it: a list for an object, an object for a name, a key twice or
/// escaped, at each level.
#[tokio::test]
async fn whatever_the_apis_take_as_a_change_is_counted() {
    let e = served("forms", 4).await;
    let mut n = lock_node(&e.node);
    let map = n.map.clone().unwrap();
    let tx = n.api.resources().senders[0].core.id;
    let (send, uid) = {
        let c = lock(&e.core);
        (c.patch().sends[0].id, c.patch().sends[0].uid.clone())
    };
    let mode = "activate_immediate";
    let mut activations = vec!["null".to_string(), "{}".into(), "[]".into(), "7".into()];
    for m in [
        format!("\"{mode}\""),
        format!("{{\"{mode}\":null}}"),
        format!("{{\"{mode}\":[]}}"),
        format!("[\"{mode}\"]"),
        "\"activ\\u0061te_immediate\"".into(),
        "null".into(),
        "0".into(),
        "true".into(),
    ] {
        for a in [
            format!("{{\"mode\":{m}}}"),
            format!("{{\"m\\u006fde\":{m},\"requested_time\":null}}"),
            format!("{{\"mode\":null,\"mode\":{m}}}"),
            format!("{{\"mode\":{m},\"mode\":null}}"),
            format!("[{m}]"),
            format!("[{m},null]"),
        ] {
            activations.push(a);
        }
    }
    let (mut made, mut kinds) = (0, [0usize; 3]);
    let mut on = false;
    for a in &activations {
        // Each says something else than is there, so that it is a change when it is taken.
        let bodies = |on: bool| {
            let action = format!(
                "{{\"send-{uid}\":{{\"0\":{{\"input\":\"card\",\"channel_index\":{}}}}}}}",
                usize::from(on)
            );
            let params = [
                format!("{{\"master_enable\":{on},\"activation\":{a}}}"),
                format!("{{\"activation\":null,\"master_enable\":{on},\"\\u0061ctivation\":{a}}}"),
                format!("[null,{on},{a},null]"),
                format!("[null,{on},{a}]"),
            ];
            let mut all = Vec::new();
            for p in params {
                all.push((
                    0,
                    "PATCH",
                    format!("connection/v1.1/single/senders/{tx}/staged"),
                    p.clone(),
                ));
                for item in [
                    format!("[{{\"id\":\"{tx}\",\"params\":{p}}}]"),
                    format!("[{{\"id\":\"{tx}\",\"params\":null,\"params\":{p}}}]"),
                    format!("[[\"{tx}\",{p}]]"),
                    format!("{{\"id\":\"{tx}\",\"params\":{p}}}"),
                ] {
                    all.push((1, "POST", "connection/v1.1/bulk/senders".to_string(), item));
                }
            }
            for m in [
                format!("{{\"activation\":{a},\"action\":{action}}}"),
                format!("{{\"activation\":null,\"activation\":{a},\"action\":{action}}}"),
                format!("[{a},{action}]"),
            ] {
                all.push((
                    2,
                    "POST",
                    "channelmapping/v1.0/map/activations".to_string(),
                    m,
                ));
            }
            all
        };
        for i in 0..bodies(on).len() {
            let (kind, how, path, body) = bodies(!on).swap_remove(i);
            on = !on;
            // The other way about first, so that this one is a change.
            {
                let mut c = lock(&e.core);
                let _ = c.set_send_enabled(0, 1, send, !on);
                let _ = c.set_send_sources(0, 1, send, vec![if on { 1 } else { 2 }, 1]);
            }
            let target = format!("/x-nmos/{path}");
            let req = Request::new(how, &target)
                .with_host("127.0.0.1")
                .with_content_type("application/json")
                .with_body(body.as_bytes());
            let before = e.edits.load(Ordering::SeqCst);
            if kind == 2 {
                n.channels.handle(&req, tai_now(), &mut map(None));
            } else {
                let s = n.settings.clone();
                let mut face = DynFace(core_face(&e.core, &s, e.edits.clone())(None));
                n.api.handle(&req, tai_now(), &mut face);
            }
            if e.edits.load(Ordering::SeqCst) != before {
                made += 1;
                kinds[kind] += 1;
                assert!(
                    rate::changes(kind == 2, how, body.as_bytes()) >= 1,
                    "{body}"
                );
            }
        }
    }
    println!("{made} forms taken {kinds:?}");
    assert!(kinds.iter().all(|k| *k >= 4), "{kinds:?}");
    drop(n);
    e.task.abort();
}

#[tokio::test]
async fn one_change_too_many_is_told_when_to_come_back() {
    let e = served("too-many", 4).await;
    let peer: SocketAddr = "192.0.2.9:4000".parse().unwrap();
    let body = br#"{"activation":{"mode":"activate_immediate"}}"#;
    let mut n = lock_node(&e.node);
    let req =
        Request::new("PATCH", "/x-nmos/connection/v1.1/single/receivers/x/staged").with_body(body);
    for _ in 0..64 {
        assert!(n.too_many_changes(&req, peer).is_none());
    }
    let r = n.too_many_changes(&req, peer).unwrap();
    assert_eq!(r.status, 503);
    assert!(r.headers.contains(&("Retry-After", "1".to_string())));
    let item = r#"{"id":"x","params":{"activation":{"mode":"activate_immediate"}}}"#;
    let bulk = format!("[{}]", vec![item; 65].join(","));
    let req =
        Request::new("POST", "/x-nmos/connection/v1.1/bulk/receivers").with_body(bulk.as_bytes());
    let r = n
        .too_many_changes(&req, "192.0.2.8:1".parse().unwrap())
        .unwrap();
    assert_eq!(r.status, 400);
    assert!(r.headers.iter().all(|(k, _)| *k != "Retry-After"));
    drop(n);
    e.task.abort();
}

#[tokio::test]
async fn a_pinned_engine_refuses_what_is_scheduled_at_once() {
    use anyway_route::core::nmos::connection::CoreFace;
    use anyway_route::core::store::{Mode, Store};
    let d = Dir::new("pinned-schedule");
    let shared = core(&d);
    let file = lock(&shared).store_path().to_path_buf();
    let identity = lock(&shared).identity();
    *lock(&shared) = Core::open(
        Store::at(file).with_mode(Mode::Pinned),
        None,
        "Studio A",
        None,
        Vec::new(),
        true,
        0,
        1_000,
    );
    lock(&shared).set_identity(identity);
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).await.unwrap();
    let at = listener.local_addr().unwrap();
    let mut s = settings(at.port());
    s.connection_api = true;
    let edits: Arc<AtomicU64> = Default::default();
    let mut n = Node::new(
        &lock(&shared),
        s.clone(),
        Cors::default(),
        t(1),
        edits.clone(),
    );
    let (c, e, known) = (shared.clone(), edits.clone(), n.known.clone());
    n.map = Some(Arc::new(move |peer| CoreMap {
        core: c.clone(),
        known: known.clone(),
        now: Arc::new(|| (0, 5_000)),
        tai: Arc::new(tai_now),
        edits: e.clone(),
        who: CoreFace::source(peer),
    }));
    let (tx, rx) = {
        let all = n.api.resources();
        (all.senders[0].core.id, all.receivers[0].core.id)
    };
    let node = Arc::new(Mutex::new(n));
    let face = core_face(&shared, &s, edits.clone());
    let task = tokio::spawn(serve(listener, node.clone(), Options::default(), face));
    let ask = |how: &str, path: String, body: Value| {
        let body = body.to_string();
        format!(
            "{how} /x-nmos/{path} HTTP/1.1\r\nHost: 127.0.0.1\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{body}",
            body.len()
        )
    };
    let later =
        serde_json::json!({"mode": "activate_scheduled_relative", "requested_time": "60:0"});
    let seen = lock(&shared).history().since(0).last().map_or(0, |e| e.seq);
    let map = |output: &str| serde_json::json!({"activation": later, "action": {output: {"0": {"input": null, "channel_index": null}}}});
    let maps = "channelmapping/v1.0/map/activations".to_string();
    let (status, body) = http(at, &ask("POST", maps.clone(), map("out-1"))).await;
    let body = String::from_utf8_lossy(&body).to_string();
    assert_eq!(status, 423, "{body}");
    assert!(
        body.contains("--pinned") && body.contains("nothing was scheduled"),
        "{body}"
    );
    assert_eq!(lock_node(&node).channels.pending(), 0);
    // What is wrong in itself is still said so.
    assert_eq!(http(at, &ask("POST", maps, map("out-99"))).await.0, 400);
    // Over IS-05 as well, in a bulk request too.
    let change = serde_json::json!({"master_enable": false, "activation": later});
    for path in [format!("senders/{tx}"), format!("receivers/{rx}")] {
        let path = format!("connection/v1.1/single/{path}/staged");
        let (status, body) = http(at, &ask("PATCH", path, change.clone())).await;
        assert_eq!(status, 423);
        assert!(String::from_utf8_lossy(&body).contains("--pinned"));
    }
    let all = serde_json::json!([{"id": rx, "params": change}]);
    let (status, body) = http(
        at,
        &ask("POST", "connection/v1.1/bulk/receivers".into(), all),
    )
    .await;
    assert_eq!(status, 200);
    let v: Value = serde_json::from_slice(&body).unwrap();
    assert_eq!(v[0]["code"], 423);
    assert!(lock_node(&node).waiting().is_empty());
    assert!(lock(&shared).history().since(seen).is_empty());
    task.abort();
}

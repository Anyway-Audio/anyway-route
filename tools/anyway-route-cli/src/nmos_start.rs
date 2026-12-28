// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

//! NMOS, started when `run` is told to.

use super::*;

/// Starts the NMOS node (`--nmos`) on `port` of `address`; says what it serves.
pub(super) async fn start_nmos(
    run: &Run,
    core: &Shared,
    clock: Clock,
    address: Ipv4Addr,
    port: u16,
    bound: &Bound,
    shared_mdns: Option<nmos::Mdns>,
) -> Result<nmos::Running, String> {
    use anyway_route::core::nmos::{stand_in_mac, NodeInterface, NodeSettings};
    let say: Arc<dyn Fn(String) + Send + Sync> = {
        let core = core.clone();
        Arc::new(move |line: String| lock(&core).say(clock.now().1, 0, line))
    };
    let aid = lock(core).identity().aid;
    let listed = interfaces_listed(None);
    let mut lines: Vec<Line> = Vec::new();
    let mut index = 0u8;
    let mut interface = |addr: Ipv4Addr| {
        let name = listed
            .iter()
            .find(|(_, a)| *a == addr)
            .map_or_else(|| addr.to_string(), |(n, _)| n.clone());
        let mac = nmos::mac_of(&name).unwrap_or_else(|| {
            lines.push(entry!(
                Warn,
                Control,
                "NMOS: the hardware address of {} cannot be read here: a stand-in, locally administered address is listed",
                line::interface(&name)
            ));
            // The interface's index in the last byte: two stand-ins never share a port_id.
            let mut mac = stand_in_mac(&aid);
            mac[5] ^= index;
            mac
        });
        index += 1;
        NodeInterface { name, mac }
    };
    let mut interfaces = vec![interface(address)];
    if let Some(second) = run.second_interface.filter(|s| *s != address) {
        interfaces.push(interface(second));
    }
    let hostname = host_name()
        .map(|h| h.trim().to_string())
        .filter(|h| !h.is_empty());
    let settings = NodeSettings {
        address,
        port,
        hostname: hostname.clone(),
        interfaces,
        own_clock: run.own_clock(),
        aes70_tcp: Some(bound.tcp.port()),
        aes70_ws: bound.core_web.map(|a| a.port()),
        connection_api: true,
        ncp: true,
        second_address: run.second_interface.filter(|s| *s != address),
    };
    let cors = if run.nmos_allow_origin.iter().any(|o| o == "*") {
        lines.push("NMOS: every browser page may use the NMOS APIs (--nmos-allow-origin '*'): not for production".into());
        nmos::Cors::Any
    } else {
        nmos::Cors::Listed(run.nmos_allow_origin.clone())
    };
    for p in &run.nmos_allow {
        lines.push(entry!(
            Info,
            Control,
            "NMOS: peers on {} let in (--nmos-allow)",
            line::name(p)
        ));
    }
    let options = nmos::Options {
        allow: run.nmos_allow.clone(),
        cors,
        names: hostname.into_iter().collect(),
        host_name: Some(host_name),
    };
    let edits = Arc::new(std::sync::atomic::AtomicU64::new(0));
    let query_apis = nmos::QueryApis::default();
    let activated = anyway_route::core::nmos::connection::Activated::default();
    // The streams the channel map shows, and whose changes have had their lines.
    let known = anyway_route::core::nmos::mapping::SharedKnown::default();
    let face: nmos::FaceFn = {
        let (core, known, settings, edits, activated) = (
            core.clone(),
            known.clone(),
            settings.clone(),
            edits.clone(),
            activated.clone(),
        );
        // A Receiver given only transport parameters: its Sender's file from the registry.
        let find: Arc<dyn anyway_route::core::nmos::connection::FindTransportFile> =
            Arc::new(nmos::RegistryFinder {
                apis: query_apis.clone(),
                wait: nmos::QUERY_WAIT,
            });
        Arc::new(move |peer| {
            Box::new(anyway_route::core::nmos::connection::CoreFace {
                core: core.clone(),
                settings: settings.clone(),
                now: Arc::new(move || clock.now()),
                tai: Arc::new(nmos::tai_now),
                edits: edits.clone(),
                known: known.clone(),
                activated: activated.clone(),
                who: anyway_route::core::nmos::connection::CoreFace::source(peer),
                find: Some(find.clone()),
            })
        })
    };
    // The Channel Mapping API's way to the engine, with the streams it shows.
    let map: nmos::MapFn = {
        let (core, known, edits) = (core.clone(), known.clone(), edits.clone());
        Arc::new(move |peer| anyway_route::core::nmos::mapping::CoreMap {
            core: core.clone(),
            known: known.clone(),
            now: Arc::new(move || clock.now()),
            tai: Arc::new(nmos::tai_now),
            edits: edits.clone(),
            who: anyway_route::core::nmos::connection::CoreFace::source(peer),
        })
    };
    let system_file = {
        let c = lock(core);
        // Beside the patch file, and only when the store may write there (as the device ID).
        let keeps = c.store_mode() == Mode::Normal;
        let dir = c.store_path().parent().map(std::path::Path::to_path_buf);
        dir.filter(|_| keeps)
            .map(|d| d.join(nmos::system::SYSTEM_FILE))
    };
    let start = nmos::Start {
        edits,
        activated,
        settings,
        options,
        registries: run.nmos_registry.clone(),
        development: run.nmos_dev,
        query_apis,
        map: Some((map, known)),
        ours: Some(nmos::system::Ours {
            domain: (!run.own_clock()).then_some(run.domain),
            file: system_file,
        }),
    };
    // Multicast DNS for NMOS: the engine's own (the AES70 announcements'), so one responder
    // runs; on loopback, which that one leaves out, or when it did not start, one of its own on
    // the --interface only.
    let mdns = if run.no_announce || run.discovery == DiscoveryArg::Sap {
        let why = if run.no_announce {
            "--no-announce"
        } else {
            "--discovery sap"
        };
        lines.push(entry!(
            Info,
            Control,
            "NMOS: registries not looked for by DNS-SD, no peer-to-peer advertisement ({})",
            why
        ));
        None
    } else if let Some(m) = shared_mdns.filter(|_| !address.is_loopback()) {
        Some(m)
    } else {
        nmos::start_mdns(address)
            .map_err(|e| lines.push(entry!(Error, Control, "NMOS: cannot start multicast DNS on {}: {}; only the registries given are used", address, line::other(e))))
            .ok()
    };
    let running = nmos::start(core, start, mdns, face, say.clone())
        .await
        .map_err(|e| format!("cannot serve NMOS on {address}:{port}: {e}"))?;
    lines.insert(
        0,
        entry!(
            Info,
            Control,
            "NMOS: node {} at http://{}/x-nmos/node/v1.3/ (IS-04 v1.3; no TLS, no authorization; to the local network only)",
            line::id(lock_node_id(&running)),
            running.at
        ),
    );
    for l in lines {
        lock(core).say(clock.now().1, 0, l);
    }
    Ok(running)
}

pub(super) fn lock_node_id(r: &nmos::Running) -> String {
    nmos::lock_node(&r.node)
        .api
        .resources()
        .node
        .core
        .id
        .to_string()
}

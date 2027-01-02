// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

//! One run of the engine, from its start to its end.

use super::*;

/// One engine's run on `address`, until a stop is asked or the named interface's address
/// changes.
pub(super) fn session(
    run: &Run,
    program: &mut Program,
    address: Ipv4Addr,
    carried: Option<Patch>,
) -> Result<Ended, Line> {
    let agent = as_the_agent(run, std::env::var("XPC_SERVICE_NAME").ok().as_deref());
    let console = follows_console(run, &program.storage.patch, agent);
    // Only for the agent (--wait-for-ports, or launchd's job): else a taken port ends the
    // program, as it always has.
    if agent
        && !wait_for_ports(
            &needed_ports(run, address),
            &program.stop,
            &mut say_waiting,
            &at_screen,
            &|| program.watchdog.rest(),
        )
    {
        return Ok(Ended::Stopped);
    }
    let listed = program.interfaces();
    let local: Vec<Ipv4Addr> = listed.iter().map(|(_, a)| *a).collect();
    // The engine's interface's name, for the firewall's zone.
    #[cfg_attr(not(target_os = "linux"), allow(unused_variables))]
    let own_interface = listed
        .iter()
        .find(|(_, a)| *a == address)
        .map(|(n, _)| n.clone());
    let second_line = second_interface_line(run.second_interface, address, &local)?;
    let same_network = {
        use anyway_control_discovery::net::anyway_dns::driver::list_interfaces;
        let listing: Vec<(String, Vec<(Ipv4Addr, Ipv4Addr)>)> = list_interfaces()
            .unwrap_or_default()
            .into_iter()
            .filter(|i| i.up)
            .map(|i| (i.name, i.addresses))
            .collect();
        same_network_line(address, &listing)
    };
    let path = program.storage.patch.clone();
    let clock = program.clock;
    let stop = program.stop.clone();
    let legacy_note = std::mem::take(&mut program.first_lines);
    // Another computer has this one's place: nothing is played, sent, led or written.
    let taken_by = program.here.taken_by.clone();
    let stored_mode = program.storage.mode;
    let (mode, carried) = match &taken_by {
        Some(_) => (Mode::Pinned, Some(places::silent_patch(&path))),
        None => (stored_mode, carried),
    };
    // The program's hold on the store (taken before anything else, in `run`), shared with
    // this session's engine; where it could not be taken then, tried again now.
    if program.store_held.is_none() {
        program.store_held = hold_store(&path, mode)?;
    }
    let store_held = program.store_held.clone();
    // The devices the patch names: the carried patch's, else the file's.
    let (stored_output, stored_input) = match &carried {
        Some(p) => (p.device.clone(), p.input_device.clone()),
        None => (stored_device(&path), stored_input_device(&path)),
    };
    let stored_card = match &carried {
        Some(p) => p.card.map(|c| c.kind),
        None => stored_card(&path),
    };
    // A virtual card is not a device to probe: the patch gives its outputs and inputs.
    let mut card = run.card.map_or(stored_card, CardArg::kind);
    let device = device_to_open(run.device.as_deref(), stored_output.as_deref());
    let input_device = device_to_open(run.input_device.as_deref(), stored_input.as_deref());
    let ((sound, device_line), input) = match card {
        None => (
            probe(device.as_deref()),
            probe_input(input_device.as_deref()),
        ),
        Some(_) => ((Err(NOT_PROBED.into()), None), Err(NOT_PROBED.into())),
    };
    let mut store = Store::at(path.clone()).with_mode(mode);
    if let Some(p) = carried {
        store = store.with_patch(p);
    }
    let core = open_core(
        run,
        (device.as_deref(), input_device.as_deref()),
        store,
        (&sound, &input),
        clock,
    )?;
    if taken_by.is_none() {
        adopt_card(&core, run.card, clock.now());
    }
    // A card the patch refused (a pinned patch keeps its own): the patch's is the one run, so
    // the engine's count checks and the openers agree.
    let in_force = lock(&core).patch().card.map(|c| c.kind);
    if in_force != card {
        card = in_force;
    }
    // With a virtual card the devices named are not opened, nor kept: those the patch names
    // stay for a return to the device (`--card device`).
    if card.is_none() && taken_by.is_none() {
        adopt_device(&core, run.device.as_deref(), clock.now().1);
        adopt_input_device(&core, run.input_device.as_deref(), clock.now().1);
    }
    // The device ID, beside the patch file (written only when the store may write there).
    let dir = path.parent().unwrap_or(std::path::Path::new("."));
    let (aid, id_line) = match &taken_by {
        // For this run alone: its own is the other computer's now.
        Some(_) => (anyway_route::core::ident::instance(), None),
        None => anyway_route::core::ident::device_id(dir, mode == Mode::Normal),
    };
    let page_host = if run.serves_page() {
        1 << control::face::numbers::caps::PAGE_HOST
    } else {
        0
    };
    let identity = anyway_route::core::core::Identity {
        aid,
        caps: control::ENGINE_CAPS | page_host,
    };
    // With no lines beside the patch file (dante.toml) nothing comes of it.
    let (now, unix) = clock.now();
    lock(&core).set_engine_kind(engine_kind(run.kind, run.profile));
    {
        let mut c = lock(&core);
        c.set_place(program.here.place);
        match &taken_by {
            Some(other) => {
                c.set_identity(identity);
                c.set_own_address(address);
                c.silent_place(unix, &other.at);
            }
            None => c.carry_lines(now, unix, identity, address),
        }
        if stored_mode == Mode::Normal && store_held.is_some() {
            c.keep_places_in(dir.to_path_buf());
        }
        let desk = c.join_mut();
        let said = if !cfg!(target_os = "linux") {
            desk.refuse("Joining networks works on Linux so far".into());
            None
        } else if taken_by.is_some() {
            desk.refuse("Another computer has this one's place".into());
            None
        } else {
            let writes = stored_mode == Mode::Normal && store_held.is_some();
            desk.open(dir.to_path_buf(), aid, writes)
        };
        if let Some(said) = said {
            c.say(unix, 0, entry!(Warn, File, "{}", line::other(said)));
        }
    }
    lock(&core).set_instance(anyway_route::core::ident::instance());
    // What is said at start waits until the AES70 address is known, so that the lines naming
    // the devices, the patch file and the address come before the history lines.
    let mut described = Vec::new();
    described.extend(id_line);
    described.extend(legacy_note);
    described.push(second_line);
    described.extend({
        let c = lock(&core);
        let two = c
            .patch()
            .subscriptions
            .iter()
            .filter(|s| s.paths.len() == 2);
        let paired: Vec<String> = two.map(|s| s.name.clone()).collect();
        let interfaces = [address, run.second_interface.unwrap_or(address)];
        paths_moved_line(dir, mode == Mode::Normal, &listed, interfaces, &paired)
    });
    described.extend(same_network);
    described.extend(sound_lines(
        card,
        (&sound, device_line.as_ref()),
        &input,
        !run.no_speakers,
    ));
    let origin_list = OriginList::with_limit(ORIGIN_LIMIT);
    let engine_name = lock(&core).patch().name.clone();
    if let (Page::At(url), Some(port)) = (run.page_where(), run.web_port()) {
        if page::page_at_is_here(
            &url,
            port,
            &web_addresses(address),
            &host_name().iter().map(String::as_str).collect::<Vec<_>>(),
        ) {
            return Err(page_at_here(&url).into());
        }
    }
    let (web, page_lines) = run.page(
        &origin_list,
        Some((&engine_name, SocketAddr::from((address, run.port)))),
    )?;
    // Listen in the browser, on the page's listener (lane C): the runner tells it of the sends.
    let listen = anyway_route::listen::Listen::new();
    let places_kept = anyway_route::core::replace::folder(&path);
    let web = web.map(|o| {
        o.with_stream(listen_source(
            listen.clone(),
            (core.clone(), clock, places_kept.clone()),
        ))
    });
    described.extend(page_lines.into_iter().map(|l| l.of(Area::Control)));
    // Said in the history, so printed at start (with the history made so far) and kept.
    if web.is_some() {
        let mut c = lock(&core);
        for line in allow_page_lines(&run.allow_page) {
            c.say(clock.now().1, 0, line);
        }
    }
    // Declared before the runtime, so dropped after it, on every way out of `run`.
    let dnssd = if run.no_announce || run.discovery == DiscoveryArg::Sap {
        let why = if run.no_announce {
            "--no-announce"
        } else {
            "--discovery sap"
        };
        described.push(entry!(
            Info,
            Discovery,
            "DNS-SD: not announced, not browsing ({})",
            why
        ));
        None
    } else {
        let say: dnssd::Say = {
            let core = core.clone();
            Arc::new(move |line: String| lock(&core).say(clock.now().1, 0, line))
        };
        match dnssd::Dnssd::start(address, run.profile.profile(), say) {
            Ok(d) => Some(Arc::new(d)),
            Err(e) => {
                described.push(entry!(
                    Error,
                    Discovery,
                    "DNS-SD: not announced, not browsing: cannot start multicast DNS: {}",
                    line::other(e)
                ));
                None
            }
        }
    };
    // The anyway.local election: stopped (its goodbye sent) after the runtime, before the
    // Dnssd, whose multicast DNS it announces its candidacy on.
    let mut claimer: Option<claim::net::Claimer> = None;

    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .map_err(|e| Line::from(e.to_string()))?;
    let watchdog = program.watchdog.clone();
    let sd = program.notify.clone();
    let newer = program.newer.clone();
    let from = program.interfaces_from.clone();
    let interfaces = move || interfaces_listed(from.as_deref());
    let auto = program.auto;
    let store_held_here = store_held.is_some();
    let here = &mut program.here;
    let mut rechosen: Option<String> = None;
    let ended = rt.block_on(async {
        let addr = SocketAddr::from((address, run.port));
        let mut listening = Listening {
            tcp: addr,
            web: web.map(|options| {
                let port = run.web_port().unwrap_or(DEFAULT_WEB_PORT);
                (SocketAddr::from((address, port)), options)
            }),
            web_optional: run.web_is_default(),
            core_web: Some(SocketAddr::from((address, run.ws_port()))),
            core_web_optional: run.ws_port.is_none(),
            core_web_hosts: run
                .allowed_pages()
                .iter()
                .filter_map(|o| origin_host(o))
                .collect(),
            page: run.page_where(),
            levels: Arc::default(),
        };
        let slot: NotifySlot = Arc::new(Mutex::new(None));
        let host = local_name(host_name().as_deref());
        let (server, mut seen, bound) = bind_and_report(
            &core,
            clock,
            &mut listening,
            &path,
            described,
            (&slot, dnssd.as_deref()),
            host.as_deref(),
            (&mut Lines::to(To::Out), &mut Lines::to(To::Err)),
        )
        .await?;
        // What the firewall (firewalld, ufw, nftables) drops of what the engine needs, said
        // once it is known (firewall-cmd takes about 0.2 s a query).
        #[cfg(target_os = "linux")]
        if !address.is_loopback() && !address.is_unspecified() {
            let tcp: Vec<u16> = [Some(bound.tcp), bound.web, bound.core_web]
                .into_iter()
                .flatten()
                .map(|a| a.port())
                .collect();
            let (core, interface) = (core.clone(), own_interface.clone());
            // Where a line that cannot be settled is kept, so that it is said once: beside
            // the patch file, in the mode that writes there.
            let noted = (mode == Mode::Normal)
                .then(|| path.parent().map(Path::to_path_buf))
                .flatten();
            std::thread::spawn(move || {
                if let Some(said) = firewall::check(interface.as_deref(), &tcp) {
                    if said.certain || firewall::first_time(noted.as_deref(), &said.text) {
                        lock(&core).say(clock.now().1, 0, said.text);
                    }
                }
            });
        }
        // The pages let in: this engine's own (on the port bound), anyway.local's while it is
        // held, and the engines' as DNS-SD finds them.
        let admit = Arc::new(Mutex::new(Admit::new(
            origin_list.clone(),
            host.clone(),
            run.allowed_pages(),
        )));
        let say_all: Arc<dyn Fn(Vec<Line>) + Send + Sync> = {
            let core = core.clone();
            Arc::new(move |said: Vec<Line>| {
                let mut c = lock(&core);
                for line in said {
                    c.say(clock.now().1, 0, line);
                }
            })
        };
        let said = lock_admit(&admit).set_web(bound.web);
        say_all(said);
        let metrics = match run.metrics {
            Some(port) => {
                let at = SocketAddr::from((address, port));
                let listener = metrics::bind(at)
                    .await
                    .map_err(|e| entry!(Error, Control, "cannot serve the metrics on {}: {}", at, line::other(e)))?;
                let at = listener.local_addr().unwrap_or(at);
                // AnywayEngine's MetricsURL, for a page's link: only an address a browser can
                // reach.
                if !at.ip().is_unspecified() {
                    lock(&core).set_metrics_url(format!("http://{at}{}", metrics::PATH));
                }
                lock(&core).say(
                    clock.now().1,
                    0,
                    entry!(Info, Control, "metrics: http://{}{} (Prometheus text format; read-only, to the local network only)", at, metrics::PATH),
                );
                let options = anyway_route::core::metrics::Options {
                    names: run.metrics_names,
                };
                Some(tokio::spawn(metrics::serve(listener, core.clone(), options)))
            }
            None => None,
        };
        let nmos = match run.nmos {
            // Another computer is registered with this one's place.
            Some(port) if taken_by.is_none() => {
                let shared = dnssd.as_ref().map(|d| d.engine.mdns().clone());
                Some(start_nmos(run, &core, clock, address, port, &bound, shared).await?)
            }
            _ => None,
        };
        let held = {
            let (admit, say_all) = (admit.clone(), say_all.clone());
            Box::new(move |held: bool| {
                let said = lock_admit(&admit).set_anyway_local(held);
                say_all(said);
            })
        };
        claimer = stand_for_anyway_local(&core, clock, dnssd.as_deref(), &listening, held);
        // The devices found, for AnywayEngine's GetDevicesFound; the engine's pass tells
        // controllers.
        let browsing = dnssd.as_ref().map(|d| {
            let core = core.clone();
            let (admit, say_all) = (admit.clone(), say_all.clone());
            let of_dante = core.clone();
            d.browse(
                move |found, origins| {
                    lock(&core).set_engines(clock.now().1, found);
                    let said = lock_admit(&admit).set_found(origins);
                    say_all(said);
                },
                move |products| lock(&of_dante).set_dante_products(&products),
            )
        });
        let notify = {
            let slot = slot.clone();
            Box::new(move || {
                if let Some(f) = slot.lock().unwrap_or_else(|p| p.into_inner()).as_ref() {
                    f();
                }
            })
        };
        let level_hub = listening.levels.clone();
        let serving = {
            let (core, slot) = (core.clone(), slot.clone());
            let say = {
                let core = core.clone();
                move |line: Line| lock(&core).say(clock.now().1, 0, line)
            };
            let shown = listening.shown();
            let dnssd = dnssd.clone();
            tokio::spawn(keep_serving(
                server,
                move || {
                    let (core, slot, listening) = (core.clone(), slot.clone(), listening.clone());
                    let dnssd = dnssd.clone();
                    let (admit, say_all) = (admit.clone(), say_all.clone());
                    async move {
                        let (running, bound) =
                            start_server(&core, clock, &listening, &slot, dnssd.as_deref()).await?;
                        // Started again, perhaps on another port (--web 0).
                        let said = lock_admit(&admit).set_web(bound.web);
                        say_all(said);
                        Ok(running)
                    }
                },
                say,
                stop.clone(),
                shown,
                Duration::from_millis(RETRY_MS),
            ))
        };
        let first = sound.ok();
        let (sink_open, source_open) = match card {
            None => (
                opener(first, device.clone()),
                source_opener(input_device, run.inputs_in_step),
            ),
            Some(kind) => card_openers(&core, kind),
        };
        let mut sends = SessionSends::new(address, source_open);
        // The input device's inputs, read at start without opening it: the engine opens it only
        // when a send takes it. A virtual card is opened as before.
        if card.is_none() {
            sends.set_known_inputs(input.as_ref().ok().map(|p| p.channels));
        }
        sends.set_domain(run.domain);
        // Each send is listed the RAVENNA way too, so that a receiver that asks finds it at once,
        // not at its next SAP announcement (up to 30 s on). On the engine's own multicast DNS
        // (the AES70 announcements'), so one responder runs, as for NMOS.
        let shared = dnssd.as_ref().map(|d| d.engine.mdns().clone());
        match listing_for(run.no_announce, run.discovery, address, shared) {
            Ok(listing) => sends.set_listing(listing),
            Err(why) => {
                lock(&core).say(clock.now().1, 0, why);
            }
        }
        let mut runner = Runner::new(address, sink_open);
        runner.set_listen(listen.clone());
        runner.set_domain(run.domain);
        runner.set_may_serve(run.may_serve() && taken_by.is_none());
        runner.set_ptp_policy(run.ptp_policy());
        runner.set_ptp_max_step(run.ptp_max_step_ns());
        if let Some(note) = run.ptp_max_step_note() {
            lock(&core).say(clock.now().1, 0, note);
        }
        runner.set_ptp_unicast(run.ptp_unicast().unwrap_or_default());
        if let Some(note) = run.ptp_unicast_note() {
            lock(&core).say(clock.now().1, 0, note);
        }
        if run.ptp == PtpArg::Never {
            lock(&core).say(
                clock.now().1,
                0,
                "ptp: never (--ptp never): no PTP clock is started and nothing is sent to UDP 319 or 320; streams are timed by their own packets, sends by the engine's own clock",
            );
        }
        // A pinned clock role is refused when no clock may serve.
        lock(&core).set_clock_servable(
            run.may_serve() && !run.own_clock() && taken_by.is_none(),
        );
        runner.set_second_interface(run.second_interface);
        runner.set_level_hub(level_hub.clone());
        if run.no_speakers {
            // Left out later, what plays on App is not all of a sudden loud on the speakers.
            lock(&core).app_not_heard(clock.now().1);
        }
        if let Some(outputs) = (!run.no_speakers).then(|| own_outputs(&core, card)).flatten() {
            runner.set_outputs(outputs);
        }
        lock(&core).reports = Some(report::reports(
            &core,
            &program.storage,
            run.profile == ProfileArg::Small,
        ));
        let engine = Engine::start_holding(
            core.clone(),
            runner,
            Box::new(sends),
            EngineOptions {
                interface: address,
                lookup: run.lookup(),
                // --discovery sap: nothing on multicast DNS, so SAP alone (no RAVENNA browse).
                discovery: (run.discovery == DiscoveryArg::Sap
                    && matches!(run.lookup(), Lookup::Multicast))
                .then(anyway_route::discover::SapOnly::starter),
                tick_ms: 50,
                clock,
                sends: run.send_rules(),
            },
            notify,
            store_held,
        )
        .map_err(|e| entry!(Error, Engine, "cannot start the engine: {}", line::other(e)))?;
        watchdog.arm(engine.heartbeat(), core.clone(), level_hub.clone());
        sd.status(&format!("running on {address}"));
        sd.send("READY=1");
        // A named interface is followed; an address given is not.
        let mut follow = match &run.interface {
            InterfaceArg::Name(n) => Some((n.clone(), interface::Follow::new(address))),
            // Auto was made a name before the first engine.
            InterfaceArg::Address(_) | InterfaceArg::Auto => None,
        };
        let mut look_at = clock.now_ms() + interface::CHECK_MS;
        let mut moved = None;
        let mut rechoose = interface::Rechoose::new();
        let wired = |a: Ipv4Addr| {
            anyway_stream::net::link_kind(a) == anyway_stream::net::LinkKind::Wired
        };
        // The watchdog has its own: it may be off.
        let (mut sound, mut sound_at) = (sound_watch::SoundWatch::default(), 0);
        let mut control_at = clock.now_ms() + CONTROL_INTERFACE_MS;
        let pinned = mode == Mode::Pinned;
        let folder = path.parent().filter(|_| mode == Mode::Normal);
        let mut asker =
            versions::Asker::start(&core, run.no_version_check, folder, pinned, clock.now_ms());
        let mut sum_up = summary::Due::new(clock.now_ms());
        let writes = stored_mode == Mode::Normal && store_held_here;
        let mut looks = places::Looks::new(core.clone(), address, clock);
        let mut replaced = false;
        let mut watch_console = console.then(ConsoleWatch::default);
        let mut away = false;
        // The places of the others, kept: not by a small device, nor one that writes nothing.
        let keeping = places_kept
            .filter(|_| writes && run.profile != ProfileArg::Small)
            .map(|dir| tokio::spawn(places::keep(core.clone(), clock, address, dir)));
        while !stop.load(Ordering::SeqCst) {
            seen = print_new(&core, seen);
            watchdog.beat();
            // This user left the Mac's screen: the engine gives the network and the card up
            // for the user who is there, and waits for this one to be back.
            if let Some(w) = watch_console.as_mut() {
                if w.look(clock.now_ms(), at_screen()) {
                    say_waiting(leaving_for_screen(nobody_at_screen()));
                    away = true;
                    break;
                }
            }
            if looks.turn(dir, here, writes).await {
                replaced = true;
                break;
            }
            if let Some(log) = journal::log() {
                let lines = {
                    let core = lock(&core);
                    let due = sum_up.is_now(clock.now_ms(), core.health());
                    if due { summary::lines(&core) } else { Vec::new() }
                };
                lines.into_iter().for_each(|(id, line)| log.line(id, line));
                granted::lines().for_each(|line| log.say(line));
                if let Some(line) = log.news() {
                    lock(&core).say(clock.now().1, 0, line);
                }
            }
            if let Some((line, ready)) = newer.take() {
                let line = entry!(Info, Engine, "{}", line::Built(line));
                lock(&core).say(clock.now().1, 0, line);
                sd.ready(ready);
            }
            if clock.now_ms() >= sound_at {
                let now = clock.now_ms();
                sound_at = now + 1_000;
                sound.look(now, Duration::from_secs(1), &level_hub.threads());
                if let Some(goes) = sound.card() {
                    lock(&core).sound_goes_round(now, goes);
                }
            }
            asker.look(&core, dnssd.as_deref(), clock.now_ms());
            // The control network object's interface, as it is now (its link, its speed).
            if clock.now_ms() >= control_at {
                control_at = clock.now_ms() + CONTROL_INTERFACE_MS;
                let read = control_net::read(address, host_name().as_deref());
                lock(&core).set_control_interfaces(read);
            }
            if let Some((name, f)) = follow.as_mut().filter(|_| clock.now_ms() >= look_at) {
                look_at = clock.now_ms() + interface::CHECK_MS;
                let listing = interfaces();
                // With two networks joined, the best port may be the other network's: home stays home.
                if auto && !lock(&core).join().is_joined() {
                    let held = interface::pick(Some(address), &interface::addresses_of(name, &listing));
                    let best = interface::choose(&listing, wired, default_route_address());
                    let best_wired = best.as_ref().is_some_and(|(_, a)| wired(*a));
                    if let Some((to_name, to)) = rechoose.look(
                        clock.now_ms(),
                        name,
                        held.map(|a| (a, wired(a))),
                        best,
                        best_wired,
                    ) {
                        lock(&core).say(
                            clock.now().1,
                            0,
                            entry!(Info, Network, "interface: {} ({}) is a better choice than {}; the engine starts again on it", line::interface(&to_name), to, line::interface(name)),
                        );
                        rechosen = Some(to_name);
                        moved = Some(to);
                        break;
                    }
                }
                if let Some(to) = f.look(name, &listing) {
                    lock(&core).say(
                        clock.now().1,
                        0,
                        entry!(Warn, Network, "interface {}: the address changed from {} to {}; the engine starts again on it", line::interface(name), address, to),
                    );
                    moved = Some(to);
                    break;
                }
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
        watchdog.disarm();
        if moved.is_none() && !replaced && !away {
            journal::tell("stopping".into());
            sd.send("STOPPING=1");
        }
        // The engine first: it withdraws the sends and fades the sound out.
        engine.stop();
        print_new(&core, seen);
        // The announcement is withdrawn as the server's future is dropped. Both tasks are
        // awaited once aborted, so that their futures, and the clones of the multicast DNS
        // engine they hold (the Dnssd, the announcement, the browser), are dropped now.
        if let Some(keeping) = keeping {
            keeping.abort();
            let _ = keeping.await;
        }
        serving.abort();
        let _ = serving.await;
        if let Some(metrics) = metrics {
            metrics.abort();
            let _ = metrics.await;
        }
        if let Some(nmos) = nmos {
            nmos.stop().await;
        }
        if let Some(browsing) = browsing {
            browsing.abort();
            let _ = browsing.await;
        }
        Ok::<(Option<Ipv4Addr>, bool, bool), Line>((moved, replaced, away))
    })?;
    program.rechosen = rechosen;
    if let Some(c) = claimer.take() {
        c.stop();
    }
    // The last handle of the Dnssd: dropped, it stops multicast DNS for every handle and sends
    // the goodbyes (at most 1.5 s), here, off the runtime. On an early return (an error after
    // DNS-SD started), the same happens as `run`'s locals are dropped: the runtime, declared
    // after it, first, with every task's handle.
    drop(dnssd);
    // Only a read-only engine's patch is carried: any other is in its file, or (a file that
    // could not be read) must be read again, never saved over.
    let carry =
        |core: &Shared| (mode == Mode::ReadOnly).then(|| Box::new(lock(core).patch().clone()));
    Ok(match ended {
        (_, true, _) => Ended::Replaced,
        (_, _, true) => Ended::Away(carry(&core)),
        (None, ..) => Ended::Stopped,
        (Some(to), ..) => Ended::Readdressed(to, carry(&core)),
    })
}

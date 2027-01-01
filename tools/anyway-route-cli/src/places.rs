// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

//! The place of this computer, and those of the others (docs/design/replace-computer.md): the look
//! for another computer with this one's place, before the engine starts and when a place is to be taken;
//! the places read and kept; the system file served. What is decided is the core's
//! (`anyway_route::core::core::place`), the files are `anyway_route::core::replace`'s.

use std::collections::BTreeMap;

use anyway_control_net::web::Streamed;
use anyway_route::core::core::place::Asked;
use anyway_route::core::place::Place;
use anyway_route::core::replace;
use anyway_route::places::{ask, heard, read, There};

use super::*;
use control::face::numbers::{caps, place_state};

/// How long an engine looks for its own ID before it starts. DNS-SD asks at once and a second
/// later.
const START_LOOK: Duration = Duration::from_millis(1_500);
/// How long it looks for the computer whose place it is to take.
const TAKE_LOOK: Duration = Duration::from_secs(5);
/// How long after its start an engine still gives way to a higher number: a switch port may take 30 s
/// to open, and a look before that finds nobody.
pub(super) const SETTLES_MS: u64 = 60_000;
const KEEP_FIRST: Duration = Duration::from_secs(10);
/// How often the places of the others are read.
const KEEP_EVERY: Duration = Duration::from_secs(60);

/// The other computer that has this one's place.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(super) struct Other {
    /// Where it answers; empty: seen at an earlier start, not now.
    pub at: String,
    pub number: u64,
}

/// What the program knows of its place, from one engine to the next.
#[derive(Debug, Default)]
pub(super) struct Here {
    pub place: Place,
    /// Another computer has it: the engine runs silent.
    pub taken_by: Option<Other>,
    /// When the program's first engine started, in the engine's clock: for [`SETTLES_MS`].
    pub since_ms: Option<u64>,
    /// A person's word was carried out just now, after a look: no other one at the start.
    pub looked: bool,
}

/// What is done before an engine starts: a place taken is carried out, the place read, and another
/// computer with it looked for.
pub(super) fn before_start(run: &Run, program: &mut Program, address: Ipv4Addr) {
    let path = program.storage.patch.clone();
    let dir = path.parent().unwrap_or(Path::new(".")).to_path_buf();
    let writes = program.storage.mode == Mode::Normal && program.store_held.is_some();
    if writes {
        match replace::carry_out(&path) {
            Ok(said) => program.first_lines.extend(said),
            Err(why) => program.first_lines.push(why),
        }
    }
    let (id, made) = anyway_route::core::ident::device_id(&dir, writes);
    program.first_lines.extend(made.filter(|_| writes));
    let (place, unread) = replace::place_of(&dir, id);
    program.first_lines.extend(unread);
    let started = program.here.since_ms.is_some();
    program.here.since_ms.get_or_insert(program.clock.now_ms());
    program.here.place = place;
    let looked = std::mem::take(&mut program.here.looked);
    if place.silent {
        let number = place.seen;
        program.here.taken_by = Some(Other {
            at: program.here.taken_by.take().map_or(String::new(), |o| o.at),
            number,
        });
        return;
    }
    // Started again in the same program: it played until now, or its look is done.
    let browses = !run.no_announce && run.discovery != DiscoveryArg::Sap;
    if started || looked || !browses {
        if looked {
            program.here.taken_by = None;
        }
        return;
    }
    program.here.taken_by = look_at_start(run, address, place);
    if let Some(o) = program.here.taken_by.as_ref().filter(|_| writes) {
        if o.number > place.number {
            remember(&dir, place, o, &mut program.first_lines);
        }
    }
}

/// Writes down that a computer with a higher number was seen: silent from now on, at later starts
/// too.
fn remember(dir: &Path, place: Place, other: &Other, said: &mut Vec<Line>) {
    let place = Place {
        seen: other.number,
        silent: true,
        ..place
    };
    if let Err(e) = place.save(dir) {
        said.push(entry!(
            Error,
            File,
            "that another computer has this one's place could not be saved: {}",
            line::other(e)
        ));
    }
}

/// The engine that plays in this place, or has a higher number, found by DNS-SD and asked.
fn look_at_start(run: &Run, address: Ipv4Addr, place: Place) -> Option<Other> {
    use anyway_control_discovery::net::{BrowseOptions, DeviceBrowser, DeviceEvent};
    let quiet: dnssd::Say = Arc::new(|_| {});
    let dnssd = dnssd::Dnssd::start(address, run.profile.profile(), quiet).ok()?;
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .ok()?;
    let found = rt.block_on(async {
        let mut browser = DeviceBrowser::start(&dnssd.engine, BrowseOptions::default());
        let end = tokio::time::Instant::now() + START_LOOK;
        while let Ok(Ok(event)) = tokio::time::timeout_at(end, browser.next()).await {
            let (DeviceEvent::Found(d) | DeviceEvent::Updated(d)) = event else {
                continue;
            };
            let d = dnssd::found_engine(&d);
            if d.aid != place.device_id {
                continue;
            }
            // A record alone silences nobody: it has to answer, and say that it is there.
            if let Some(o) = has_place(address, &d.address, place).await {
                return Some(o);
            }
        }
        None
    });
    drop(rt);
    found
}

/// Whether the engine at `at` has `place`: it plays in it, or has a higher number.
async fn has_place(local: Ipv4Addr, at: &str, place: Place) -> Option<Other> {
    let There::Engine(s, instance) = ask(local, at.parse().ok()?).await else {
        return None;
    };
    let other = s.device_id == place.device_id && instance != anyway_route::core::ident::instance();
    let has = s.state == place_state::PLAYS
        || (s.state != place_state::SILENT && s.number > place.number);
    (other && has).then(|| Other {
        at: host_of(at),
        number: s.number,
    })
}

fn host_of(at: &str) -> String {
    at.rsplit_once(':').map_or(at, |(host, _)| host).to_string()
}

/// The engine's patch in memory while another computer has the place: nothing to play or send, and a
/// name that says so.
pub(super) fn silent_patch(patch: &Path) -> Patch {
    use anyway_route::core::store::Loaded;
    let mut store = Store::at(patch.to_path_buf()).with_mode(Mode::Pinned);
    let name = match store.load() {
        Loaded::Patch(p) | Loaded::Recovered(p, _) => p.name,
        _ => send_name(),
    };
    let name: String = name.chars().take(200).collect();
    let mut p = Patch::new(&format!("{name} (replaced)"), None, Vec::new());
    p.sends_on_card = Some(false);
    p
}

/// The looks of one engine's run, polled by its loop.
pub(super) struct Looks {
    core: Shared,
    address: Ipv4Addr,
    clock: Clock,
    /// Looking for the computer whose place is to be taken.
    taking: Option<tokio::task::JoinHandle<Option<String>>>,
    /// Asking one that has this one's ID.
    settling: Option<tokio::task::JoinHandle<Option<Other>>>,
    settle_at: u64,
}

impl Looks {
    pub(super) fn new(core: Shared, address: Ipv4Addr, clock: Clock) -> Looks {
        Looks {
            core,
            address,
            clock,
            taking: None,
            settling: None,
            settle_at: 0,
        }
    }

    /// Goes on with what was asked. True: something was written, the engine is to start again.
    pub(super) async fn turn(&mut self, dir: &Path, here: &mut Here, writes: bool) -> bool {
        if let Some(look) = self.taking.take_if(|l| l.is_finished()) {
            // A look that failed has not found that nobody is there.
            let found = look
                .await
                .unwrap_or(Some("not known: the look failed".into()));
            let unix = self.clock.now().1;
            if lock(&self.core).place_looked(unix, found.as_deref()) {
                here.looked = true;
                return true;
            }
        }
        if self.taking.is_none() {
            let asked = lock(&self.core).place_asked().cloned();
            self.taking = asked.map(|a| tokio::spawn(look_for(self.core.clone(), self.address, a)));
        }
        self.settle(dir, here, writes).await
    }

    /// In its first minute, an engine gives way to one of its ID with a higher number. Later it never
    /// does by itself: alert 25 stands, and a person chooses.
    async fn settle(&mut self, dir: &Path, here: &mut Here, writes: bool) -> bool {
        let now = self.clock.now_ms();
        if let Some(asked) = self.settling.take_if(|l| l.is_finished()) {
            let other = asked.await.ok().flatten();
            if let Some(o) = other.filter(|o| o.number > here.place.number) {
                let mut said = Vec::new();
                if writes {
                    remember(dir, here.place, &o, &mut said);
                }
                let mut core = lock(&self.core);
                said.into_iter()
                    .for_each(|l| core.say(self.clock.now().1, 0, l));
                here.taken_by = Some(o);
                return true;
            }
        }
        let first = here.since_ms.is_some_and(|s| now < s + SETTLES_MS);
        if !first || here.taken_by.is_some() || self.settling.is_some() || now < self.settle_at {
            return false;
        }
        self.settle_at = now + 1_000;
        let twins = lock(&self.core).twins();
        if twins.is_empty() {
            return false;
        }
        let (local, place) = (self.address, here.place);
        self.settling = Some(tokio::spawn(async move {
            for at in twins {
                if let Some(o) = has_place(local, &at, place).await {
                    return Some(o);
                }
            }
            None
        }));
        false
    }
}

/// Where the computer asked for still is; None: nobody was heard.
async fn look_for(core: Shared, local: Ipv4Addr, asked: Asked) -> Option<String> {
    let id = asked.look_for?;
    let known = {
        let core = lock(&core);
        let others = core.engines().iter().filter(|e| e.aid != id);
        let hosts = others.filter_map(|e| {
            let at = if e.address.is_empty() {
                &e.ws_url
            } else {
                &e.address
            };
            let at = at.trim_start_matches("ws://");
            at.split([':', '/']).next()?.parse().ok()
        });
        hosts.collect()
    };
    let answers = async {
        loop {
            let at = lock(&core).found_as(id);
            for at in at {
                let Ok(to) = at.parse() else { continue };
                let there = match ask(local, to).await {
                    There::Nobody => false,
                    // The record has the ID, and a device answers there.
                    There::Unsaid => true,
                    There::Engine(s, _) => s.device_id == id && s.state != place_state::SILENT,
                };
                if there {
                    return host_of(&at);
                }
            }
            tokio::time::sleep(Duration::from_millis(500)).await;
        }
    };
    tokio::select! {
        at = answers => Some(at),
        from = async {
            let from = heard(local, &asked.groups, &known, TAKE_LOOK).await;
            if from.is_none() {
                // No group, or none heard: the whole time is for the answers.
                std::future::pending::<()>().await;
            }
            from
        } => from.map(|a| a.to_string()),
        () = tokio::time::sleep(TAKE_LOOK + Duration::from_millis(200)) => None,
    }
}

/// Reads the place of each other engine found and keeps it beside the patch file, for as long as it
/// is not dropped. One that gives none (an older version, a silent one) is passed over.
pub(super) async fn keep(core: Shared, clock: Clock, local: Ipv4Addr, dir: PathBuf) {
    let mut failed = false;
    tokio::time::sleep(KEEP_FIRST).await;
    loop {
        let others: BTreeMap<[u8; 16], String> = {
            let core = lock(&core);
            let own = core.identity().aid;
            let engines = core.engines().iter();
            let engines = engines.filter(|e| e.caps & (1 << caps::ENGINE_FACTS) != 0);
            let others = engines.filter(|e| e.aid != own && e.aid != [0; 16]);
            others.map(|e| (e.aid, e.address.clone())).collect()
        };
        for (id, at) in others {
            let Ok(at) = at.parse() else { continue };
            let Some((p, lines)) = read(local, at).await else {
                continue;
            };
            let text = |b: Vec<u8>| String::from_utf8(b).unwrap_or_default();
            let (patch, labels) = (text(p.patch.0), text(p.labels.0));
            let unix = clock.now().1;
            let device = replace::device((p.device_id, p.number), p.version, patch, labels, unix);
            let Some(device) = device.filter(|d| d.device_id == id) else {
                continue;
            };
            match replace::keep(&dir, device, lines) {
                Ok(_) => failed = false,
                // Said once: the disk is full, or the folder cannot be written.
                Err(e) if !failed => {
                    failed = true;
                    let line = entry!(
                        Warn,
                        File,
                        "the places of other computers cannot be kept in {}: {}",
                        line::path(&dir),
                        line::other(e)
                    );
                    lock(&core).say(unix, 0, line);
                }
                Err(_) => {}
            }
        }
        tokio::time::sleep(KEEP_EVERY).await;
    }
}

/// The name of the system file under the page's listener, after `/listen/`.
pub(super) const SYSTEM_FILE: &str = "system.anyway";

/// The whole system as this engine has it, for the page. None: it is too large for one file.
pub(super) fn system_file(core: &Shared, clock: Clock, dir: Option<&Path>) -> Option<Streamed> {
    // The core is not held while the files are read.
    let own = replace::own(&lock(core), clock.now().1);
    let text = replace::join(own, dir.map(replace::kept).unwrap_or_default()).to_text();
    let mut text = text.ok()?.into_bytes();
    Some(Streamed::new(
        "application/json",
        Duration::from_millis(1),
        move |out| {
            out.append(&mut text);
            false
        },
    ))
}

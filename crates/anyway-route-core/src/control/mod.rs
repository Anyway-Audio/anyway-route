// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

//! The AES70 face of Anyway Route: the device core's face (`anyway_control_face`) on the engine.
//! The face serves the transport object (`Streams`, the standard OcaMediaTransportApplication:
//! subscriptions and sends as endpoints), AnywayDevice (role `Anyway Device`: fine states,
//! device states, the clock, the history, the session's access) and AnywayEngine (role
//! `Anyway Engine`: streams seen, devices found, the page's URL, alerts, health, the clock's
//! history, events); and AnywayRoutes (role `Anyway Routes`: routes changed at once, sets, the
//! place). The numbers are the device core's register (anyway-control-face's
//! NUMBERS.md and numbers.json). The engine is the face's host ([`host`]): every edit is one
//! change the face checks and the core applies and saves before it is answered. See
//! docs/aes70.md.

mod checks;
mod dante;
pub use dante::{presence_entry, presence_of};
pub mod host;
mod join;
mod levels;
mod products;
mod routes;
mod sound;
mod versions;

use std::io;
use std::net::SocketAddr;

use anyway_control_device::model::{object_numbers, oca_subscription_manager};
use anyway_control_device::{
    Authorizer, AuthzRequest, Decision, Device, DeviceInfo, Limits, Refusal, RoleAuthorizer,
};
use anyway_control_face::FaceOptions;
use anyway_control_net::device::{DeviceHandle, Server};
use anyway_control_net::web::WebOptions;

use crate::core::{lock, Shared};
pub use anyway_control_face as face;
pub use host::{cell, Clock, CoreCell, ENGINE_CAPS};

/// How often the sends to unicast addresses are checked against the sessions open: a send whose
/// session has closed or timed out ends within this.
pub const SESSION_SWEEP: std::time::Duration = std::time::Duration::from_secs(1);

/// The port controllers connect to when none is given.
pub const DEFAULT_PORT: u16 = 65000;

/// The device core's WebSocket port, announced as `_ocaws._tcp`, when none is given (AES70-3
/// 8.4.3.4.1's range). The engine's page stays on 8080, with its own WebSocket for its own page,
/// a private listener (`WebOptions::private`): not an AES70 transport, and never announced.
pub const CORE_WEB_PORT: u16 = 65001;

/// Rules this face follows that neither the AES70 model, anyway-control-device nor the device
/// core's face settles, one entry per rule; do not present them as settled. The face's own
/// rules are anyway-control-face's (its PROVISIONAL list and NUMBERS.md).
pub const PROVISIONAL: &[&str] = &[
    "the engine's numbers, roles, wire layouts and TXT keys are the device core's register (anyway-control-face's NUMBERS.md); AnywayRouteSubscriptions (class index 1, role \"Anyway Route\") is withdrawn and its numbers are never reused",
    "the engine's capability bits are 0 (sends), 1 (receives), 2 (follows streams by name), 4 (AnywayEngine) and 14 (hosted program), 3 (page host) while it serves the page, and 17 (settable ports) while it runs a virtual sound card",
    "the engine's device ID is 16 random bytes made once and kept in the file device-id beside the patch file, as 32 lower-case hex digits; a file that does not read is replaced by a new ID, which is said",
    "the engine's GetDeviceInfo and TXT st= say state bit 1 (locked) while it is pinned and bit 3 (the store fell back) while alert 7 or 8 stands, and no other, a boot counter and a restart count of 0 (not counted yet), and its limits: 16 sends, 32 subscriptions, 8 channels a send, a history of 1000 lines; GetMaxChannelsPerEndpoint says 64 channels a received stream",
    "the engine takes SetClockSettings only as a clock role (priority1 1 pinned primary, 2 pinned backup, 250 automatic, in its own domain, priority2 128, may lead; anything else is ParameterOutOfRange; a pinned role on an engine that serves no clock, started with --no-serve or --send-own-clock, is NotImplemented, and its GetClock settings then say automatic), and answers NotImplemented to SetLinkOffset, Restart and FactoryReset once the face's own checks pass (a domain over 127, a link offset on what is not a receiver, a wrong device ID are refused first, as the face refuses them), and ParameterOutOfRange to SetPowerLossRestore, having no phantom power to switch: its clock's domain is the program's option, it keeps no link offset, it has no phantom power, it is restarted by its service manager, and its patch file is its own to reset; GetLatencies answers the delay of each send's input, while one is open, and no receiver's",
    "GetClock's settings are the clock's domain, the priority1 of the role kept (1 pinned primary, 2 pinned backup, else 250; on an engine that serves no clock, 250), priority2 128 and never-lead false; the priorities the clock announces now are in its own dataset",
    "times are the system clock's (UTC, source 2), not TAI",
    "the engine's TXT fw= is major.minor.build: the program's major and minor version and ANYWAY_BUILD at build time (CI and publish set it to GITHUB_RUN_NUMBER), 0 without it (a local build); the full version is the device manager's",
    "the engine lists at most 1024 devices found (its browse holds 2048) and holds at most 1024 announcements of streams seen, with up to 1280 more waiting for room; past either, alert 13 (devices found full) or 12 (streams seen full) stands and says the count; alert 12 also stands while the SAP directory is full or dropped a session in the last 300 s",
    "an edit refused because the engine is pinned (`anyway-route run --pinned`) answers Locked",
    "a send asked for over AES70 with a unicast address in its adaptation data is that session's: only the session's own peer address, whatever its role (else PermissionDenied, also from a session with no peer address), only from a session with a keep-alive of at most 10 s (else ParameterError); sent to that address and port (5004 when none is given), packet-timed on the engine's own clock, on Wi-Fi without --send-on-wifi and with no PTP lock; kept in memory only (never written to the patch file, nothing saved when it is added or ended, one found in the file dropped as the engine opens, said), not announced over SAP, listed the RAVENNA way or over NMOS (an IS-05 PATCH naming it is answered as for an unknown Sender), and ended, said in the history, within 1 s of no open session having its peer's address and port, or of that session's keep-alive being off or past 10 s; at most 4 at once (BufferOverflow past them), not two to one address and port, not re-picked (both ParameterOutOfRange); Locked on a pinned engine; other adaptation data is not read, as before (the engine picks a multicast send's address)",
    "an event's source (who made it) is the session's for a change over AES70, the engine itself (kind 0) for its own doing, and the engine itself named patch-file for what the patch file said at start",
    "the generation of the streams seen rises when the streams seen or the sends change; that of the devices found when the list changes; that of the events is the newest event's sequence number",
    "the controller port is 65000 by default, as Primo Mobile's virtual amp",
    "the device core's WebSocket listener is on port 65001 by default (anyway-control-net's WebOptions::device_core: the stateless local-network Origin rule, with the hosts of the --allow-page origins allowed too, GET /sdp/<endpoint>), announced as _ocaws._tcp; the page's listener on 8080 keeps its WebSocket for the engines' own pages, is private (anyway-control-net's WebOptions::private: not an AES70 transport, so outside AES70-3-2024 8.4.3.4.1's port range) and is not announced",
    "the Labels set over AES70 on the transport object, AnywayDevice and AnywayEngine are kept in the file labels.toml beside the patch file (keys streams, device, engine), not in the patch file; a file that does not read is said in the history and replaced at the next label set",
    "the trusted-leader list set over AES70 (AnywayEngine SetTrustedLeaders) is kept in the file ptp-guards.toml beside the patch file (key trusted_leaders; no key is off), is given to every clock the engine runs, and is refused Locked on a pinned engine; a file that does not read leaves the list on with no clock listed, which is said in the history (a key not known is read past and said, and is no such file); alert 22 (leader refused) stands while a clock hears a grandmaster the list refuses",
    "GetHeldStep answers one held step, the engine's own domain's first, else the lowest domain's, as the figure first read while the clock's own stays within 1 ms of it; AcceptHeldStep is given to that clock at the engine's next pass, reads as no longer held from its answer on, and is refused Locked by a pinned engine (until secure control, a held step on a pinned engine is released only by a restart at the machine); a read-only engine takes it",
    "the page's web listener lets in the pages of the engines found by DNS-SD and its own (anyway-control-net's OriginPolicy::Listed, an OriginList of at most 256, set again at each change of the devices found): each device's announced _ocaws._tcp way by address, by its SRV host and by the computer name read from anyway-dns's <computer>-mdns.local (since the device core, those ways are the devices' 65001 listeners, which serve no page: another engine's page reaches this engine at its own 65001 listener instead), and http://anyway.local:8080 while an engine (this one, or one found that announces itself its holder) holds that name; only hosts that pass the Host rule, not loopback nor localhost, are listed; names that are not ASCII are left out; each origin given to --allow-page is listed too",
];

/// The device and the face's objects on it, with the cell the face reaches the core through.
pub struct Face {
    pub device: Device,
    pub objects: anyway_control_face::Face,
    pub cell: CoreCell,
    /// The meters, when the engine measures levels (see [`Face::with_levels`]).
    levels: Option<levels::LevelFace>,
    refused: Box<dyn FnMut(String) + Send>,
}

impl Face {
    /// Serves the engine's levels as `source` measures them: the block `Meters`
    /// (anyway_control_face::meters). Nothing is measured until a controller watches.
    pub fn with_levels(mut self, source: Box<dyn crate::levels::LevelSource>) -> Face {
        self.levels = levels::LevelFace::build(&mut self.device, source);
        self
    }

    /// Tells `say` of a connection from outside the local networks that was refused: at most
    /// once in 10 s, on the server's own task, so it may not wait. Without it nothing is told.
    /// (The server's own way is a line on stderr, which holds or ends it when that is stuck.)
    pub fn with_refused(mut self, say: impl FnMut(String) + Send + 'static) -> Face {
        self.refused = Box::new(say);
        self
    }
}

/// The build number of the firmware version: `ANYWAY_BUILD` when the program was built (a CI
/// build number, ASCII digits), else 0.
pub fn build_number() -> u64 {
    option_env!("ANYWAY_BUILD")
        .filter(|b| !b.is_empty() && b.len() <= 9 && b.bytes().all(|c| c.is_ascii_digit()))
        .and_then(|b| b.parse().ok())
        .unwrap_or(0)
}

/// The firmware version the device core's TXT `fw=` carries: `major.minor.build`, the crate's
/// major and minor and the build number. The full version, pre-release included, is the
/// device manager's version (GetDeviceInfo) and the program's `--version`.
pub fn firmware() -> String {
    format!(
        "{}.{}.{}",
        env!("CARGO_PKG_VERSION_MAJOR"),
        env!("CARGO_PKG_VERSION_MINOR"),
        build_number()
    )
}

/// The device manager's model name; DNS-SD names the engine by it when its name is empty.
pub const MODEL: &str = "Anyway Route engine";

/// The engine's rule for commands, over the roles' own ([`RoleAuthorizer`]): no session may
/// turn the device's notifications off (OcaSubscriptionManager's DisableNotifications, 3.3;
/// PermissionDenied). The method silences the device for every controller, and until there
/// are roles (secure control, F4) every session of the subnet is an administrator: any
/// program on the network could blind every page and phone for as long as it stayed
/// connected. A departure from AES70-2-2024 Annex A, said in docs/aes70.md.
/// ReEnableNotifications is taken as ever. Code of the engine's own is never asked.
struct NoQuiet;

impl Authorizer for NoQuiet {
    fn decide(&self, req: &AuthzRequest<'_>) -> Decision {
        if req.ono == object_numbers::SUBSCRIPTION_MANAGER
            && req.method == oca_subscription_manager::DISABLE_NOTIFICATIONS
        {
            return Decision::Deny(Refusal::PermissionDenied);
        }
        RoleAuthorizer.decide(req)
    }
}

/// Builds the device: device manager named from the patch (a controller may rename it), model
/// "Anyway Route engine", manufacturer "Anyway Audio", version = the crate's; and the face on
/// it, the core its host.
pub fn build(core: Shared, clock: Clock) -> Face {
    let (name, profile) = {
        let core = lock(&core);
        (core.patch().name.clone(), core.patch().profile)
    };
    let mut info = DeviceInfo::default();
    info.model = MODEL.into();
    info.manufacturer = "Anyway Audio".into();
    info.name = name;
    info.version = env!("CARGO_PKG_VERSION").into();
    info.organization_id = anyway_control_face::numbers::ORGANISATION_ID;
    let mut limits = Limits::default();
    limits.max_sessions = profile.sessions();
    limits.max_queued_bytes = profile.session_queue_bytes();
    let mut device = Device::new(info, limits);
    device.set_authorizer(NoQuiet);
    let cell = cell(core, clock);
    let objects = anyway_control_face::build(&mut device, cell.clone(), FaceOptions::default())
        .expect("a new device has free object numbers");
    Face {
        device,
        objects,
        cell,
        levels: None,
        refused: Box::new(|_| ()),
    }
}

/// Tells subscribed controllers what the core's notices say. The core is locked only to take
/// the notices and read what they point at, never while the device is called.
pub fn announce(dev: &mut Device, face: &anyway_control_face::Face, cell: &CoreCell) {
    anyway_control_face::announce(dev, face, cell);
}

/// Where the face is served: OCP.1 over TCP; when given, the page's web listener (the page's
/// files, and AES70 over WebSocket for the engines' own pages); and when given, the device
/// core's WebSocket listener (anyway-control-net's `WebOptions::device_core`). Every listener
/// admits peers on loopback and the local subnet only (anyway-control-net's default peer
/// filter).
pub struct Listen {
    pub tcp: SocketAddr,
    pub web: Option<(SocketAddr, WebOptions)>,
    pub core_web: Option<(SocketAddr, WebOptions)>,
}

/// A face being served: the server to run, a handle to its device (for an announcement, say),
/// and the function the engine calls when notices wait.
pub struct Served {
    pub server: Server,
    pub handle: DeviceHandle,
    pub notify: Box<dyn Fn() + Send>,
}

/// Serves it over TCP on `addr`; returns the server to run and a function the engine calls when
/// notices wait (it wakes a task that calls announce through DeviceHandle::with). Must be called
/// inside a tokio runtime, which runs that task.
pub async fn serve(face: Face, addr: SocketAddr) -> io::Result<(Server, Box<dyn Fn() + Send>)> {
    let listen = Listen {
        tcp: addr,
        web: None,
        core_web: None,
    };
    let served = serve_on(face, listen).await?;
    Ok((served.server, served.notify))
}

/// The SDP of a send, by its endpoint ID as text, for `GET /sdp/<endpoint>`: the description
/// it announces while it is open.
pub fn send_sdp(core: &Shared, endpoint: &str) -> Option<String> {
    let id: u32 = endpoint.parse().ok()?;
    lock(core).send_state(id)?.sdp.clone()
}

/// As `serve`, on the listeners of `listen`: every listener feeds the one device, so a session
/// over WebSocket is one more session of the same face. Nothing stays bound when one cannot be.
/// The page's listener is bound first.
pub async fn serve_on(face: Face, listen: Listen) -> io::Result<Served> {
    let Face {
        mut device,
        objects,
        cell,
        levels,
        mut refused,
    } = face;
    let wake = std::sync::Arc::new(tokio::sync::Notify::new());
    // After the meters, which keep the number docs/aes70.md gives.
    let versions = versions::build(&mut device, &cell.core);
    let products = products::build(&mut device, &cell.core);
    let join = join::build(&mut device);
    // Open to everyone the peer filter lets in: secure control (`Server::secured`) is not
    // turned on yet, and the program's start line and docs/aes70.md say so.
    let mut builder = Server::open_to_everyone(device)
        .tcp(listen.tcp)
        .on_refused(move |r| refused(r.to_string()));
    if let Some((addr, options)) = listen.web {
        builder = builder.web(addr, options);
    }
    if let Some((addr, options)) = listen.core_web {
        builder = builder.web(addr, options);
    }
    let (server, handle) = builder.start().await?;
    // A send to a unicast address is its session's: once no open session has that peer, it
    // ends (the device closes a session at its end, or after three keep-alive intervals of
    // silence); and once that session's keep-alive is off or past 10 s, as it then might not
    // time out.
    let sweeper = handle.clone();
    let (swept, told) = (cell.clone(), wake.clone());
    tokio::spawn(async move {
        let mut every = tokio::time::interval(SESSION_SWEEP);
        every.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
        loop {
            every.tick().await;
            let cell = swept.clone();
            let ended = sweeper
                .with(move |d| {
                    let open: Vec<(SocketAddr, Option<u64>)> = d
                        .grants()
                        .filter_map(|(s, g)| Some((g.peer?, d.keep_alive_ms(s))))
                        .collect();
                    let (now_ms, unix_ms) = (cell.clock)();
                    lock(&cell.core).end_unicast_sends(now_ms, unix_ms, &open)
                })
                .await;
            match ended {
                // The server has stopped.
                None => break,
                Some(0) => {}
                Some(_) => told.notify_one(),
            }
        }
    });
    if let Some(levels) = levels {
        tokio::spawn(levels.run(handle.clone(), objects, cell.clone()));
    }
    // Identify: what a controller switches on is said to the core, and ended after 10 s (lane C, sound.rs).
    if let Some(identify) = objects.identify {
        tokio::spawn(sound::identify_task(handle.clone(), identify, cell.clone()));
    }
    if let Some(versions) = versions {
        tokio::spawn(versions::task(handle.clone(), versions, cell.clone()));
    }
    if let Some(products) = products {
        tokio::spawn(products::task(handle.clone(), products, cell.clone()));
    }
    if let Some(join) = join {
        tokio::spawn(join::task(handle.clone(), join, cell.clone()));
    }
    let woken = wake.clone();
    let announcer = handle.clone();
    tokio::spawn(async move {
        loop {
            woken.notified().await;
            let cell = cell.clone();
            let told = announcer.with(move |d| announce(d, &objects, &cell)).await;
            // The server has stopped.
            if told.is_none() {
                break;
            }
        }
    });
    // What waited before the server started is told once it runs.
    wake.notify_one();
    Ok(Served {
        server,
        handle,
        notify: Box::new(move || wake.notify_one()),
    })
}

#[cfg(test)]
mod tests;

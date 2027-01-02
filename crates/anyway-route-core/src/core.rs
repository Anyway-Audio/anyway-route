// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

//! The core: one patch, its resolver, its history and its file, held together. Every change to
//! the patch passes through here, so a change is saved before it takes effect and every
//! consequence (a state shown, a line of history, a session to start or stop) is recorded.

use std::collections::{BTreeMap, BTreeSet};
use std::net::{Ipv4Addr, SocketAddr, SocketAddrV4};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use crate::dropouts::{Counters, Dropouts, Sample};
use crate::entry;
use crate::event_log::{EventLog, Kind, Named, RouteChange, Source};
use crate::guards::{self, Guards};
use crate::health::{identity_text, AlertKind, Change, ClockEvent, Health, LinkInput, ROUTE_AGAIN};
use crate::history::History;
use crate::ident::{new_session_id, new_uid, random_u64};
use crate::labels::{self, LabelOf, Labels};
use crate::line::{self, Area, Level, Line, Sink};
use crate::network::{ClockState, FoundEngine, SeenStream, StreamsSeen};
use crate::patch::{
    check_location, check_sdp, check_text, cut_text, Card, CardKind, ClockPin, Follow, Format,
    KnownOutput, MapEntry, MapLine, Patch, PatchError, Played, RouteLine, RoutesEdit, SendStream,
    Subscription, BLOCK_OUTPUTS, DEFAULT_CARD_PORTS, MAX_CARD_PORTS, OUTPUTS_VERSION, SEND_PORT,
    SPEAKERS_BLOCK,
};
use crate::place::Place;
use crate::profile::{audio_bytes, in_mb, Profile};
use crate::resolve::{self, Action, Fine, Report, Resolver, Sighting, State};
use crate::running::{audio_of, channels_used, NewlyHeld, Running};
use crate::send_state::{
    Announced, ClockChange, DeviceState, LineRoutes, LinkKind, PtpState, SendAction, SendMachine,
    SendReport, SendRules, SendState,
};
use crate::speakers::{self, SpeakersWere};
use crate::store::{Loaded, Mode, Store, OLDER_KEPT};
use crate::words::Said;
use anyway_control_face::transport::UNICAST_SEND_KEEP_ALIVE_MS;
use anyway_control_face::{DeviceState as FaceDeviceState, Source as FaceSource};

pub(crate) mod lines;
pub use lines::{LineNow, LinesNow};

/// Why an edit was not made.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Refused {
    Patch(PatchError),
    /// The patch could not be saved (the reason); nothing was changed.
    NotSaved(String),
    /// The engine is pinned (`--pinned`): the patch file decides, and nothing was changed.
    Pinned,
    /// A pinned clock role, on an engine that serves no clock (`--no-serve` or
    /// `--send-own-clock`); nothing was changed.
    CannotServe,
    /// A trusted-leader list the engine cannot keep (the reason): text that is no clock
    /// identity, or more clocks than the list holds; nothing was changed.
    BadLeaders(String),
    /// The stream (`played`) or send of this name is on, or would be, and cannot run: the
    /// engine already runs the `most` it takes, of `on` that are on. `off` of those that run
    /// must be switched off first. Nothing was changed.
    Held {
        name: String,
        played: bool,
        most: usize,
        on: usize,
        off: usize,
    },
    /// The stream of this name would take more memory for its audio than there is room for: it
    /// uses `channels` here, which take `needs` bytes, and `free` of the `most` the engine holds
    /// are not taken. Nothing was changed.
    NoRoom {
        name: String,
        channels: u16,
        needs: u64,
        free: u64,
        most: u64,
    },
    /// A change to the Dante output blocks; nothing was changed.
    Line(crate::dante::document::LineError),
}

impl std::fmt::Display for Refused {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Refused::Patch(e) => e.fmt(f),
            Refused::Line(e) => e.fmt(f),
            Refused::NotSaved(why) => write!(f, "the patch could not be saved: {why}"),
            Refused::CannotServe => write!(
                f,
                "this engine serves no PTP clock (--no-serve or --send-own-clock), so its clock cannot be pinned"
            ),
            Refused::BadLeaders(why) => write!(f, "the trusted-leader list is refused: {why}"),
            Refused::Held {
                name,
                played,
                most,
                on,
                off,
            } => write!(
                f,
                "\"{name}\" is over this device's limit. This device runs {most} {} and {on} are on: switch {off} off first",
                if *played { "streams" } else { "sends" }
            ),
            Refused::NoRoom {
                name,
                channels,
                needs,
                free,
                most,
            } => write!(
                f,
                "\"{name}\" is over this device's limit: {}, which take {} MB, and {} of its {} MB for received audio are free",
                resolve::no_room(*channels),
                in_mb(*needs),
                in_mb(*free),
                in_mb(*most)
            ),
            Refused::Pinned => write!(
                f,
                "the patch is pinned (--pinned): the patch file decides, and changes are refused"
            ),
        }
    }
}

impl std::error::Error for Refused {}

impl Refused {
    /// Its words, with the private parts marked where they are known.
    pub(crate) fn line(&self) -> Line {
        match self {
            Refused::Line(e) => e.line(),
            Refused::Held {
                name,
                played,
                most,
                on,
                off,
            } => match played {
                true => entry!(
                    Warn,
                    Control,
                    "\"{}\" is over this device's limit. This device runs {} streams and {} are on: switch {} off first",
                    line::name(name),
                    *most,
                    *on,
                    *off
                ),
                false => entry!(
                    Warn,
                    Control,
                    "\"{}\" is over this device's limit. This device runs {} sends and {} are on: switch {} off first",
                    line::name(name),
                    *most,
                    *on,
                    *off
                ),
            },
            Refused::NotSaved(why) => entry!(
                Warn,
                Control,
                "the patch could not be saved: {}",
                line::other(why)
            ),
            Refused::BadLeaders(why) => entry!(
                Warn,
                Control,
                "the trusted-leader list is refused: {}",
                line::other(why)
            ),
            // Words of ours and numbers; the address a send may not use is the asker's own.
            Refused::Patch(_) | Refused::Pinned | Refused::CannotServe => {
                let text = self.to_string();
                let said = crate::words::of_plain(&text);
                Line::ours(&text).at(Level::Warn).of(Area::Control).of_all(said)
            }
            Refused::NoRoom { .. } => entry!(Warn, Control, "{}", line::other(self)),
        }
    }
}

impl From<PatchError> for Refused {
    fn from(e: PatchError) -> Refused {
        Refused::Patch(e)
    }
}

/// What changed, for whoever tells controllers. Drained by the control side.
#[derive(Clone, Debug, PartialEq)]
pub enum Notice {
    /// The set of subscriptions, or something a controller shows about one, was edited.
    Endpoints,
    /// The set of sends, or something a controller shows about one, was edited.
    Sends,
    /// The state of this subscription changed.
    Status(u32),
    /// The state of this send changed.
    SendStatus(u32),
    /// The device states (see `Core::device_states`) changed.
    Device,
    /// A history line with this sequence number was added.
    History(u64),
    /// The streams seen announced (see `Core::streams_seen`) changed.
    StreamsSeen,
    /// The devices found by DNS-SD (see `Core::engines`) changed.
    Engines,
    /// The PTP clock (see `Core::clock`) changed in more than its measured values.
    Clock,
    /// The PTP guards changed: the trusted-leader list, or the step held as a controller reads
    /// it (see `Core::trusted_leaders`, `Core::step_held`).
    ClockGuards,
    /// The alerts raised (see `Core::health`) changed.
    Alerts,
    /// An event with this sequence number was added to the event log (see `Core::events`).
    Event(u64),
    /// The names of the outputs or the inputs changed.
    Ports,
    /// The Dante output blocks, or the state of one, changed (see `Core::lines`).
    Lines,
    /// The list of the sets kept changed.
    Sets,
    /// A check's result or text changed (at most once a second).
    Checks,
}

/// What a new patch is made of when there is no patch file yet.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NewPatch {
    /// The engine's name.
    pub name: String,
    /// Part of the sound output device's name; None = the default output.
    pub device: Option<String>,
    /// One name per output of the device.
    pub outputs: Vec<String>,
    /// Part of the sound input device's name; None = the default input.
    pub input_device: Option<String>,
    /// One name per input of the input device.
    pub inputs: Vec<String>,
    /// The name of the default send: the computer's name. Empty = not known, so no default
    /// send is made (the core keeps it, for a default send made when inputs arrive later).
    pub send_name: String,
    /// The virtual card the engine is started with, if any: a new patch has it from the start,
    /// its outputs and inputs those named above. Only a virtual card's inputs get a default
    /// send; a sound device's input (a microphone) never does.
    pub card: Option<CardKind>,
}

/// What a controller gives to make a send; the core makes the rest (id, uid, session id, group).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NewSend {
    pub name: String,
    /// Inputs, 1-based, in channel order.
    pub sources: Vec<u16>,
    pub enabled: bool,
}

/// What an edit said while its lines are held back.
#[derive(Default)]
struct HeldBack {
    /// Whether it had lines of its own that are dropped already.
    any: bool,
    /// What it touched though nothing of it changed.
    own: BTreeSet<u32>,
    /// The other lines: its own, or not, by what changed.
    lines: Vec<(u64, u32, Line)>,
}

pub struct Core {
    /// Who makes the reports; None: nobody, and GetReport answers NotImplemented.
    pub reports: Option<crate::report::Reports>,
    /// How long after its capture the input device's audio is sent, in microseconds; None while
    /// no input is open. A controller reads it (GetLatencies).
    pub input_delay_us: Option<u32>,
    /// Subscriptions that a person or a controller gave another stream since the engine last asked.
    chosen: BTreeSet<u32>,
    /// What is still heard on an output that is to play something else ([`Core::still_heard`]).
    still: BTreeMap<u16, Still>,
    patch: Patch,
    /// The sound outputs beside the engine's card, as they are now.
    outputs: outputs::Outputs,
    /// The name the default send will take (see NewPatch::send_name); empty = not known.
    send_name: String,
    resolver: Resolver,
    /// The address its streams are sent from, as the program last told: this device is not among
    /// those it finds.
    own_address: Option<Ipv4Addr>,
    /// What each send should do and what state it is in.
    sends: SendMachine,
    history: History,
    store: Store,
    /// The resolver's state for each subscription, with last heard filled in.
    states: BTreeMap<u32, State>,
    /// When each subscription last had a packet, in unix milliseconds.
    heard: BTreeMap<u32, u64>,
    notices: Vec<Notice>,
    actions: Vec<Action>,
    /// The send machine's Open, Close and Resync, for the runner.
    send_actions: Vec<SendAction>,
    /// A save of remembered values failed and none has worked since; said once per streak.
    save_failing: bool,
    /// When each subscription's remembered values were last saved (now_ms).
    remember_saved: BTreeMap<u32, u64>,
    /// While an edit's lines are held back ([`Core::made_by_telling`]).
    held_back: Option<HeldBack>,
    /// Subscriptions and sends set again over NMOS with nothing changed ([`Core::set_again`]).
    set_again: BTreeMap<u32, SetAgain>,
    /// Subscriptions whose remembered values wait for a save, and when it is due.
    remember_waiting: BTreeSet<u32>,
    remember_due_ms: Option<u64>,
    /// Where a group pick starts (see `Patch::pick_group`); random but for tests.
    random: fn() -> u32,
    /// Dropouts and receive counts.
    dropouts: Dropouts,
    /// Every stream seen announced, by announcement, for a controller to draw (not the
    /// resolver's: it is never acted on).
    seen: StreamsSeen,
    /// What of the patch runs, where it holds more than the engine takes.
    running: Running,
    /// Those that would run and find no room for their audio, as the runner says.
    no_room: BTreeSet<u32>,
    /// Those whose change of map waits for room, playing as much of it as fits; and as last said.
    change_waits: BTreeSet<u32>,
    waits_said: BTreeSet<u32>,
    /// What the received audio of each takes, in bytes, as last reported.
    audio: BTreeMap<u32, u64>,
    /// When the history last said of one why it does not run.
    held_said: BTreeMap<u32, u64>,

    /// The other AES70 devices found by DNS-SD, as the browser last said.
    engines: Vec<FoundEngine>,
    /// What the Dante devices among them say of themselves, for a controller.
    dante_products: String,
    /// What kind of engine this one is, as the program said ([`Core::set_engine_kind`]).
    engine_kind: crate::dante::document::Kind,
    /// The engine's own page, `http://a.b.c.d:port/`; empty when it serves none.
    web_url: String,
    metrics_url: String,
    /// What the sound devices opened directly count.
    card: crate::metrics::CardCounts,
    /// Whether a controller has this computer show itself (see `core/identify.rs`).
    identify: identify::State,
    /// How the engine is controlled, for the control network object: the OCP.1 port, the
    /// DNS-SD name announced and the interface served on, as the program last told.
    control_network: anyway_control_face::ControlNetworkFacts,
    /// Whether this engine can serve a clock at all (not `--no-serve`, not
    /// `--send-own-clock`): a pinned role is refused when it cannot.
    clock_servable: bool,
    /// The engine's PTP clock, as the engine last read it.
    clock: ClockState,
    /// What the engine's PTP clock received (for /metrics); None while no clock runs.
    ptp_counts: Option<crate::network::PtpCounts>,
    audio_held: u64,
    steps_held: Vec<(u8, i64)>,
    /// Each held step as a controller reads it: the figure first read for it (set_steps_held).
    steps_shown: Vec<(u8, i64)>,
    /// The held steps a controller accepted (AcceptHeldStep), by domain, that the engine has
    /// yet to give its clock; each goes once the clock no longer holds it.
    step_accepts: Vec<(u8, i64)>,
    /// The PTP guards kept beside the patch file (the trusted-leader list), their file, and a
    /// number that rises each time they change, for the engine to see it.
    guards: Guards,
    guards_path: PathBuf,
    guards_generation: u64,
    /// The grandmasters the trusted-leader list refused lately, as the engine last read them.
    leaders_refused: Vec<String>,
    /// Why the last change a controller asked for was refused, until it is read.
    pub(crate) why_refused: Option<anyway_control_face::wire::ReasonEntry>,
    /// The clock's and the subscriptions' recent history, and the alerts.
    health: Health,
    /// Typed events: route changes, leader changes, alerts, start and stop.
    events: EventLog,
    /// Who the edit under way is made by: a session's, while the face applies its change
    /// (`Core::made_by`); the engine itself otherwise.
    who: FaceSource,
    /// The AES70 session (by its peer's address and port) each send to a unicast address is
    /// for: it ends when no open session has that peer, or that session's keep-alive is no
    /// longer short ([`Core::end_unicast_sends`]).
    unicast_for: BTreeMap<u32, SocketAddr>,
    /// The device states as the face reads them (code and text), kept beside the send
    /// machine's.
    face_states: Vec<FaceDeviceState>,
    /// The device's ID and capability bits, as the program set them (`Core::set_identity`).
    identity: Identity,
    /// The place of this computer (`Core::set_place`).
    place: Place,
    /// Whether there is a newer version (`core/versions.rs`).
    versions: crate::versions::Versions,
    /// Two networks joined by this computer (`core/join.rs`).
    join: crate::join::Desk,
    places: place::Places,
    /// Which run of the program this is, as the program set it (`Core::set_instance`).
    instance: Option<[u8; 16]>,
    /// When the core was opened (now_ms), for the device's uptime.
    opened_ms: u64,
    /// The Labels set over AES70 on the face's objects, and the file beside the patch file
    /// that keeps them (`labels`).
    labels: Labels,
    labels_path: PathBuf,
    /// What is remembered of the Speakers beside the patch, and where it is kept.
    speakers: SpeakersWere,
    speakers_path: PathBuf,
    /// Raised by one each time the streams seen, or the devices found, may have changed: the
    /// generations AnywayEngine's paged lists carry.
    seen_generation: u32,
    found_generation: u32,
    /// The SAP directory as last told (`sap_directory`).
    sap: SapDirectory,
    /// The Dante output blocks; None until the program carries them (`carry_lines`).
    lines: Option<Box<lines::Lines>>,
    /// The lines sent, by their sends' IDs.
    line_names: BTreeMap<u32, String>,
    /// The subscriptions held for them, and what the resolver said of those.
    line_sources: BTreeMap<u32, String>,
    /// What the runner was last told of each line's channels.
    line_routes: BTreeMap<u32, Vec<Option<(u32, u16)>>>,
    /// The resolver they are in; None while there is none.
    line_resolver: Option<Box<Resolver>>,
    source_acts: Vec<Action>,
    /// The Takes answered lately, and what puts back what each changed.
    takes: takes::Takes,
    /// When what the checks go by was last seen.
    looked: checks::Looked,
}

/// The capability bits of an engine: sends and receives AES67, follows streams by name, has
/// the engine's facts (AnywayEngine), and is a hosted program. The program adds bit 3 when it
/// serves the page.
pub const ENGINE_CAPS: u32 = {
    use anyway_control_face::numbers::caps;
    1 << caps::SENDS
        | 1 << caps::RECEIVES
        | 1 << caps::FOLLOWS_BY_NAME
        | 1 << caps::ENGINE_FACTS
        | 1 << caps::HOSTED
};

/// The most streams, and sends, named in the alert that says what does not run.
const NAMED_NOT_RUNNING: usize = 8;

/// The refusal of `sub` where the others take `others` of `most` bytes.
fn no_room_for(sub: &Subscription, others: u64, most: u64) -> Refused {
    Refused::NoRoom {
        name: sub.name.clone(),
        channels: channels_used(sub),
        needs: audio_of(sub),
        free: most.saturating_sub(others),
        most,
    }
}

/// How long a controller that sets a stream again with nothing changed must have been quiet
/// before a stream that plays is started again for it; and the least time between two such
/// starts of one that does not play. Longer than a stream takes to come up.
pub const SET_AGAIN_MS: u64 = 30_000;

/// When a stream was set again over NMOS with nothing changed. Starting it again breaks it for
/// a moment, so a controller that repeats itself must not do so each time: while the stream
/// plays, only the first of a run of repeats less than [`SET_AGAIN_MS`] apart acts; while it
/// does not play, at most one in [`SET_AGAIN_MS`], so that it has time to come up.
#[derive(Clone, Copy, Debug)]
struct SetAgain {
    acted_ms: u64,
    asked_ms: u64,
    /// The last one did not act (said once in a run).
    held: bool,
}

/// The origin and session id of the stream a subscription's description is of, when it has one.
fn session_of(s: &Subscription) -> Option<(std::net::Ipv4Addr, u64)> {
    let sdp = anyway_stream_proto::sdp::Sdp::parse(s.paths.first()?.sdp.as_deref()?).ok()?;
    let stream = sdp.streams().into_iter().next()?;
    Some((stream.origin, stream.session_id))
}

/// How long a stream chosen may take before it is said that the one before is still heard.
pub const STILL_HEARD_MS: u64 = 2_000;

/// A stream heard now on outputs that are to play another, which has not come.
pub struct HeardOn {
    pub stream: String,
    /// The origin its description gives.
    pub from: std::net::Ipv4Addr,
    pub outputs: Vec<u16>,
}

/// What is still heard on an output.
struct Still {
    /// The stream chosen for it.
    next: String,
    stream: String,
    since_ms: u64,
}

/// The SAP directory's sessions at most (anyway-stream's `discovery::MAX_SESSIONS`).
pub const SAP_MAX_SESSIONS: usize = 1024;
/// How long after the SAP directory last dropped a session its drops are outstanding: its
/// expiry (`discovery::EXPIRY_NS`, 300 s), within which a session still announcing repeats.
pub const SAP_DROPS_OUTSTANDING_MS: u64 = 300_000;

/// The SAP directory as last told.
#[derive(Clone, Copy, Debug, Default)]
struct SapDirectory {
    dropped: u64,
    sessions: usize,
    rose_ms: Option<u64>,
    outstanding: bool,
}

/// What a device says of itself in GetDeviceInfo and in its TXT record: its ID (made once,
/// kept in the state directory by the program) and its capability bits.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Identity {
    pub aid: [u8; 16],
    pub caps: u32,
}

// Each subscription and send read from the patch file at start is one event: a patch holds so
// few that the start stays in the log behind them.
const _: () = assert!(
    crate::patch::MAX_SUBSCRIPTIONS + crate::patch::MAX_SENDS < crate::event_log::EVENT_LOG_LEN / 4
);

/// Remembered values (descriptions, identities, the clock) of one subscription are saved at most
/// this often; the newest wait in memory, and are saved when it is up.
pub const REMEMBER_SAVE_MS: u64 = 1_000;

pub type Shared = Arc<Mutex<Core>>;

/// Locks the core; a thread that panicked while holding it does not stop the others.
pub fn lock(shared: &Shared) -> MutexGuard<'_, Core> {
    shared.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Core {
    /// Loads the patch. Absent: a new patch from the arguments, saved. Unreadable: the bad file is kept aside, and an empty
    /// patch takes changes (a newer program's file: an empty patch in memory, and no saving). A patch with no inputs.
    #[allow(clippy::too_many_arguments)]
    pub fn open(
        store: Store,
        log: Option<Arc<dyn Sink>>,
        name: &str,
        device: Option<&str>,
        outputs: Vec<String>,
        device_present: bool,
        now_ms: u64,
        unix_ms: u64,
    ) -> Core {
        let new = NewPatch {
            card: None,
            name: name.to_string(),
            device: device.map(str::to_string),
            outputs,
            input_device: None,
            inputs: Vec::new(),
            send_name: String::new(),
        };
        Core::open_with(
            store,
            log,
            new,
            SendRules::default(),
            device_present,
            now_ms,
            unix_ms,
        )
    }

    /// Loads the patch. Absent: a new patch from `new`, saved; it gets the default send (see
    /// `Patch::default_send_decided` for exactly when) if the inputs and the name are given
    /// now. A patch file that exists and has not decided it gets it the first time a start
    /// gives the inputs and the name, unless it already holds a send; one that has decided
    /// never does, so a send deleted stays deleted and a file from version 1 is not given
    /// one. What is changed here is kept in memory only once it is saved. Unreadable: an empty patch in memory, a loud history
    /// line, and no saving. `rules` are the send machine's start options: never stored.
    pub fn open_with(
        mut store: Store,
        log: Option<Arc<dyn Sink>>,
        new: NewPatch,
        rules: SendRules,
        device_present: bool,
        now_ms: u64,
        unix_ms: u64,
    ) -> Core {
        let mut history = History::new(log);
        let mut notices = Vec::new();
        let mut say = |history: &mut History, line: Line| {
            if let Some(e) = history.add(unix_ms, 0, line) {
                notices.push(Notice::History(e.seq));
            }
        };
        let fresh = |new: &NewPatch| {
            let mut p = Patch::new(&new.name, new.device.as_deref(), new.outputs.clone());
            p.input_device = new.input_device.clone();
            p.inputs = new.inputs.iter().map(|i| cut_text(i).to_string()).collect();
            let count = |n: usize| {
                u16::try_from(n)
                    .unwrap_or(MAX_CARD_PORTS)
                    .min(MAX_CARD_PORTS)
            };
            p.card = new.card.map(|kind| Card {
                kind,
                outputs: count(p.outputs.len()),
                inputs: count(p.inputs.len()),
            });
            p.version = p.file_version();
            p.sends_on_card = Some(p.card.is_some());
            p
        };
        // Inputs are known when the caller named an input device or listed inputs; an empty
        // list with the default device is "not asked for", and says nothing.
        let inputs_known = new.input_device.is_some() || !new.inputs.is_empty();
        let send_name = clean_send_name(&new.send_name);
        let mode = store.store_mode();
        // The patch file's alerts, raised once the core is made.
        let mut standing: Vec<(AlertKind, String)> = Vec::new();
        let loaded = match store.load() {
            // A damaged file read from its previous copy: in Normal mode the damaged file is
            // set aside and the copy's patch saved as the file, so that the next start reads it
            // whole. Said first, on the line the program prints to stderr.
            Loaded::Recovered(p, mut why) => {
                let previous = "patch.toml.previous";
                let head = entry!(
                    Error,
                    File,
                    "the patch file could not be read ({}); running on {} in its place, so the last change may be lost",
                    line::other(&why),
                    previous
                );
                let line = if mode != Mode::Normal {
                    entry!(
                        Error,
                        File,
                        "{}; nothing is written in this mode, so the damaged file is left where it is",
                        head
                    )
                } else {
                    match store.set_aside_damaged() {
                        Ok(aside) => {
                            let kept = match aside {
                                Some(a) => {
                                    let a = line::path(&a);
                                    entry!(Error, File, "the damaged file is kept as {}", a)
                                }
                                None => "there was no file to set aside".into(),
                            };
                            match store.save(&p) {
                                Ok(()) => entry!(
                                    Error,
                                    File,
                                    "{}; {}, and the patch is saved again",
                                    head,
                                    kept
                                ),
                                Err(e) => entry!(
                                    Error,
                                    File,
                                    "{}; {}, but the patch could not be saved again ({}), so the next start reads {} again",
                                    head,
                                    kept,
                                    line::other(e),
                                    previous
                                ),
                            }
                        }
                        Err(e) => {
                            store.mark_unreadable();
                            why.push_str("; it could not be set aside, so changes are refused");
                            entry!(
                                Error,
                                File,
                                "{}; the damaged file could not be set aside ({}), so it is left alone and changes are refused",
                                head,
                                line::other(e)
                            )
                        }
                    }
                };
                say(&mut history, line);
                standing.push((AlertKind::PatchRecovered, why));
                Loaded::Patch(p)
            }
            other => other,
        };
        let mut patch = match loaded {
            Loaded::Recovered(p, _) => p,
            Loaded::Patch(mut p) => {
                if let Some(why) = store.edited() {
                    say(
                        &mut history,
                        entry!(
                            Warn,
                            File,
                            "the patch file was changed since Anyway Route wrote it ({}); it is read as it is, and the next save writes a fresh checksum line",
                            line::other(why)
                        ),
                    );
                    standing.push((AlertKind::PatchEdited, why.to_string()));
                }
                if let Some(v) = store.migrated_from() {
                    // Only what the next save does: a patch read from the previous copy keeps
                    // no older bytes.
                    let copy = if store.old_copy_taken() {
                        entry!(Info, File, "; something already exists at patch.toml.v{}, so the version {} bytes are not copied there", v, v)
                    } else if store.old_copy_pending() {
                        entry!(Info, File, "; and with the first save the version {} bytes are copied, once, to patch.toml.v{}", v, v)
                    } else {
                        "".into()
                    };
                    // What a version 1 file lacks is sends; a version 2 file, clock roles.
                    let lacks = if v < 2 {
                        "with no sends"
                    } else {
                        "with the clock role automatic"
                    };
                    say(
                        &mut history,
                        entry!(
                            Info,
                            File,
                            "the patch file is version {}; read as version {}, {}, and written so with the next save (the old file is kept as patch.toml.previous{})",
                            v,
                            p.version,
                            lacks,
                            copy
                        ),
                    );
                }
                // Sends that would carry the sound device's input unasked (made for a card now
                // gone, or by an earlier release's default send) are switched off, once. Unlike
                // the rest, memory does not wait for the disk: a send of the microphone is never
                // left on because a save failed.
                // In every mode: a pinned or read-only patch is not saved (the file stays as
                // it is), so it is switched off in memory at every start, and said so.
                {
                    let mut checked = p.clone();
                    let mut lines = check_sends_against_card(&mut checked);
                    if !lines.is_empty() && mode != Mode::Normal {
                        lines.push("the patch file is not written in this mode, so this happens at every start; to keep a send of the sound device on, put sends_on_card = false in the file".into());
                    }
                    // Only a send switched off is saved at once; the check alone is written with
                    // the next save, so an older file stays as it is until something changes.
                    p = checked;
                    if !lines.is_empty() {
                        if let Err(e) = store.save(&p) {
                            say(
                                &mut history,
                                entry!(Error, File, "the patch could not be saved ({}); the sends switched off below are still on in the file, and are switched off at the next start too", line::other(e)),
                            );
                        }
                        for line in lines {
                            say(&mut history, line);
                        }
                    }
                }
                // A store made without inputs known takes them when a later start knows them.
                // Memory follows the disk: the settled patch replaces the loaded one only
                // once it is saved, so a send that was not saved is never in use.
                // A pinned patch is the file's: nothing is added to it.
                if !p.default_send_decided && inputs_known && mode != Mode::Pinned {
                    let mut settled = p.clone();
                    if settled.inputs.is_empty() {
                        // The device and its inputs go together.
                        settled.inputs = fresh(&new).inputs;
                        settled.input_device = new.input_device.clone();
                    }
                    let lines = settle_default_send(
                        &mut settled,
                        &send_name,
                        true,
                        &BTreeSet::new(),
                        pick_start,
                    );
                    if settled != p {
                        match store.save(&settled) {
                            Ok(()) => {
                                p = settled;
                                for line in lines {
                                    say(&mut history, line);
                                }
                            }
                            Err(e) => say(
                                &mut history,
                                entry!(Error, File, "the default send could not be saved ({}); it is made at the next start that can save", line::other(e)),
                            ),
                        }
                    }
                }
                p
            }
            Loaded::Absent => {
                let mut p = fresh(&new);
                let mut settled = p.clone();
                let lines = settle_default_send(
                    &mut settled,
                    &send_name,
                    inputs_known,
                    &BTreeSet::new(),
                    pick_start,
                );
                match store.save(&settled) {
                    Ok(()) => {
                        p = settled;
                        for line in lines {
                            say(&mut history, line);
                        }
                    }
                    // The new patch stays as it was made, without the send: it is made at
                    // the next start that can save, never two different ones.
                    Err(e) => say(
                        &mut history,
                        entry!(
                            Error,
                            File,
                            "the new patch could not be saved: {}",
                            line::other(e)
                        ),
                    ),
                }
                p
            }
            Loaded::Unreadable(why) => {
                // Damage (not a newer program's file): the bad files are kept aside, renamed,
                // and the engine starts empty and takes changes. Anything else, or a failed
                // rename, leaves the file alone and changes are refused.
                let line = match store.start_empty() {
                    Ok(moved) => {
                        let kept: Vec<_> = moved.iter().map(|m| line::path(m)).collect();
                        Ok(entry!(
                            Error,
                            File,
                            "the patch file could not be read ({}); starting with an empty patch that takes changes; the bad file is kept as {}",
                            line::other(&why),
                            line::joined(&kept, " and ")
                        ))
                    }
                    Err(e) => Err(e),
                };
                let mut p = fresh(&new);
                match line {
                    Ok(line) => {
                        say(&mut history, line);
                        let mut settled = p.clone();
                        let lines = settle_default_send(
                            &mut settled,
                            &send_name,
                            inputs_known,
                            &BTreeSet::new(),
                            pick_start,
                        );
                        match store.save(&settled) {
                            Ok(()) => {
                                p = settled;
                                for line in lines {
                                    say(&mut history, line);
                                }
                            }
                            Err(e) => say(
                                &mut history,
                                entry!(
                                    Error,
                                    File,
                                    "the new patch could not be saved: {}",
                                    line::other(e)
                                ),
                            ),
                        }
                    }
                    Err(e) => {
                        let outcome = if store.store_mode() == Mode::Normal {
                            "changes are refused"
                        } else {
                            "nothing is written in this mode (changes are kept in memory only, or refused when pinned)"
                        };
                        say(
                            &mut history,
                            entry!(
                                Error,
                                File,
                                "the patch file could not be read ({}); starting with an empty patch and leaving the file alone ({}); {}",
                                line::other(&why),
                                line::other(e),
                                outcome
                            ),
                        );
                        // Nothing is saved, so nothing is decided.
                        p.default_send_decided = true;
                    }
                }
                standing.push((AlertKind::PatchUnreadable, why));
                p
            }
        };
        // A send to a unicast address is a session's, never the file's: one found there (written
        // by hand, or by another program) is dropped, not sent.
        patch.sends.retain(|s| {
            if s.is_unicast() {
                say(
                    &mut history,
                    entry!(
                        Warn,
                        File,
                        "{} in the patch file goes to the unicast address {}:{}; such a send is only an AES70 session's, so it is dropped (the next save leaves it out)",
                        send_line(&s.name),
                        s.group,
                        s.port
                    ),
                );
            }
            !s.is_unicast()
        });
        patch.profile = store.profile();
        // Of a patch with more than this engine runs, the first that fit.
        let running = Running::of(&patch, &Running::default());
        let held = running.subs_held.clone();
        let (mut resolver, acts) =
            Resolver::new_holding(&patch.subscriptions, held, device_present, now_ms);
        let held = running.sends_held.clone();
        let (mut sends, send_acts) = SendMachine::new_holding(&patch.sends, held, rules, now_ms);
        let mut seen = StreamsSeen::default();
        resolver.set_most(patch.profile.heard());
        sends.set_most_announced(patch.profile.announced());
        seen.set_most(patch.profile.announced(), patch.profile.heard());
        let labels_path = labels::path_beside(store.path());
        let (labels, labels_unread) = labels::load(&labels_path);
        if let Some(line) = labels_unread {
            say(
                &mut history,
                Line::from(line).of(Area::File).at(Level::Warn),
            );
        }
        let speakers_path = speakers::path_beside(store.path());
        let (speakers, speakers_unread) = speakers::load(&speakers_path);
        if let Some(line) = speakers_unread {
            say(
                &mut history,
                Line::from(line).of(Area::File).at(Level::Warn),
            );
        }
        let guards_path = guards::path_beside(store.path());
        let (guards, guards_unread) = guards::load(&guards_path);
        if let Some(line) = guards_unread {
            say(
                &mut history,
                Line::from(line).of(Area::File).at(Level::Warn),
            );
        }
        if let Some(list) = &guards.trusted_leaders {
            say(
                &mut history,
                entry!(
                    Info,
                    Clock,
                    "{} (from {})",
                    trusted_words(list),
                    line::Built(guards::GUARDS_FILE)
                ),
            );
        }
        let mut core = Core {
            chosen: BTreeSet::new(),
            still: BTreeMap::new(),
            patch,
            send_name,
            resolver,
            sends,
            history,
            store,
            states: BTreeMap::new(),
            heard: BTreeMap::new(),
            notices,
            actions: Vec::new(),
            send_actions: Vec::new(),
            save_failing: false,
            looked: Default::default(),
            remember_saved: BTreeMap::new(),
            held_back: None,
            set_again: BTreeMap::new(),
            remember_waiting: BTreeSet::new(),
            remember_due_ms: None,
            random: pick_start,
            dropouts: Dropouts::new(),
            seen,
            running,
            no_room: BTreeSet::new(),
            change_waits: BTreeSet::new(),
            waits_said: BTreeSet::new(),
            audio: BTreeMap::new(),
            held_said: BTreeMap::new(),
            engines: Vec::new(),
            dante_products: String::new(),
            engine_kind: crate::dante::document::Kind::Node,
            web_url: String::new(),
            metrics_url: String::new(),
            card: Default::default(),
            identify: Default::default(),
            control_network: Default::default(),
            clock: ClockState::default(),
            ptp_counts: None,
            audio_held: 0,
            steps_held: Vec::new(),
            steps_shown: Vec::new(),
            step_accepts: Vec::new(),
            guards,
            guards_path,
            guards_generation: 0,
            leaders_refused: Vec::new(),
            why_refused: None,
            clock_servable: true,
            health: Health::new(),
            events: EventLog::new(),
            who: FaceSource::device(),
            unicast_for: BTreeMap::new(),
            face_states: Vec::new(),
            own_address: None,
            place: Place::default(),
            versions: Default::default(),
            join: Default::default(),
            places: place::Places::default(),
            identity: Identity {
                aid: [0; 16],
                caps: ENGINE_CAPS,
            },
            instance: None,
            opened_ms: now_ms,
            outputs: Default::default(),
            labels,
            labels_path,
            speakers,
            speakers_path,
            seen_generation: 0,
            found_generation: 0,
            sap: SapDirectory::default(),
            lines: None,
            line_names: BTreeMap::new(),
            line_sources: BTreeMap::new(),
            line_routes: BTreeMap::new(),
            line_resolver: None,
            source_acts: Vec::new(),
            takes: takes::Takes::default(),
            reports: None,
            input_delay_us: None,
        };
        core.log(unix_ms, 0, Source::Engine, Kind::EngineStarted);
        core.open_sets(unix_ms);
        match mode {
            Mode::Normal => {}
            Mode::ReadOnly => standing.push((AlertKind::ChangesNotKept, String::new())),
            Mode::Pinned => standing.push((AlertKind::Pinned, String::new())),
        }
        for (kind, detail) in standing {
            let change = core.health.stand(kind, unix_ms, detail.into());
            core.take_change(unix_ms, change);
        }
        let loaded: Vec<(u32, Named)> = core
            .patch
            .subscriptions
            .iter()
            .map(|s| (s.id, subscription_words(&s.name)))
            .chain(core.patch.sends.iter().map(|s| (s.id, send_words(&s.name))))
            .collect();
        for (id, what) in loaded {
            core.route(unix_ms, id, Source::PatchFile, RouteChange::Loaded, what);
        }
        core.apply(now_ms, unix_ms, acts);
        core.apply_sends(unix_ms, send_acts);
        core.say_not_running(unix_ms);

        core.face_states = face_states(core.sends.device_states());
        core
    }

    /// Fixes where group picks start, so that a test can tell what is picked.
    #[cfg(test)]
    pub(crate) fn set_random(&mut self, random: fn() -> u32) {
        self.random = random;
    }

    /// Where the patch file is.
    pub fn store_path(&self) -> &Path {
        self.store.path()
    }

    /// What the store may write.
    pub fn store_mode(&self) -> Mode {
        self.store.store_mode()
    }

    pub fn patch(&self) -> &Patch {
        &self.patch
    }

    /// The state, with `last_heard_unix_ms` filled in (the resolver has no wall clock).
    pub fn state(&self, id: u32) -> Option<&State> {
        self.states.get(&id)
    }

    pub fn history(&self) -> &History {
        &self.history
    }

    /// The send machine's state for a send.
    pub fn send_state(&self, id: u32) -> Option<&SendState> {
        self.sends.state(id)
    }

    /// The device states the send machine holds (extension codes, `DeviceState::code`).
    pub fn device_states(&self) -> &[DeviceState] {
        self.sends.device_states()
    }

    /// Takes what the send machine said: notes the changes, keeps Open, Close and Resync.
    fn apply_sends(&mut self, unix_ms: u64, acts: Vec<SendAction>) {
        for act in acts {
            match act {
                SendAction::Changed { id, .. } => match self.line_names.get(&id).cloned() {
                    Some(_) => self.notices.push(Notice::Lines),
                    None => self.notices.push(Notice::SendStatus(id)),
                },
                SendAction::Say { id, line } => self.say(unix_ms, id, line),
                SendAction::Device { .. } => {
                    self.face_states = self.all_states();
                    self.notices.push(Notice::Device);
                }
                SendAction::Open { spec } => {
                    let line = spec.id;
                    self.send_actions.push(SendAction::Open { spec });
                    // A line begins with silence: what it carries is told at once.
                    let channels = self.line_routes.get(&line).cloned();
                    let channels = channels.filter(|c| c.iter().any(Option::is_some));
                    self.send_actions.extend(
                        channels.map(|c| SendAction::Routes(LineRoutes { line, channels: c })),
                    );
                }
                for_runner => self.send_actions.push(for_runner),
            }
        }
    }

    /// Tells the send machine of a send as the patch now holds it.
    fn upsert_send(&mut self, now_ms: u64, unix_ms: u64, id: u32) {
        let Some(s) = self.patch.send(id).cloned() else {
            return;
        };
        let waiting = self.make_room();
        let acts = self.sends.upsert(now_ms, &s);
        self.apply_sends(unix_ms, acts);
        self.run_others(now_ms, unix_ms, waiting);
    }

    /// The patch changed: works out anew what of it runs. Whose turn came, or went.
    fn make_room(&mut self) -> Vec<u32> {
        let now = Running::of(&self.patch, &self.running);
        let was = std::mem::replace(&mut self.running, now);
        let changed = was.changed(&self.running);
        if !changed.is_empty() {
            self.resolver.set_held(self.running.subs_held.clone());
            self.sends.set_held(self.running.sends_held.clone());
        }
        changed
    }

    /// Whether `id`, a stream or a send, is on and does not run: the engine's limit is reached,
    /// of how many or of the memory received audio takes.
    pub fn is_held(&self, id: u32) -> bool {
        self.running.holds(id) || self.no_room.contains(&id)
    }

    /// Refused where `copy` switches on, or adds, one that would not run.
    fn check_runs(&mut self, unix_ms: u64, copy: &Patch) -> Result<(), Refused> {
        let next = Running::of(copy, &self.running);
        let (id, refused) = match next.newly_held(copy, &self.patch) {
            None => match self.no_room_in(copy, &next) {
                None => return Ok(()),
                Some(refused) => refused,
            },
            Some(NewlyHeld::Subscription(s)) => {
                (s.id, self.held(&s.name, true, next.off_for(copy, s.id)))
            }
            Some(NewlyHeld::Send(s)) => (s.id, self.held(&s.name, false, next.off_for(copy, s.id))),
        };
        self.say_held(unix_ms, id, &refused);
        Err(refused)
    }

    /// The stream of `copy` that would take more memory for received audio than it does now,
    /// where all that run would then take more than the profile's: refused, whether it is
    /// switched on, added, given more channels, or set to a stream of a higher rate. What takes
    /// less, or the same, never is.
    fn no_room_in(&self, copy: &Patch, next: &Running) -> Option<(u32, Refused)> {
        let most = copy.profile.audio_bytes();
        let now: u64 = self.patch.subscriptions.iter().map(|s| self.takes(s)).sum();
        let running = copy.subscriptions.iter().filter(|s| next.runs(s.id));
        let then: u64 = running
            .map(|s| match self.patch.get(s.id) {
                Some(was) if was.enabled && audio_of(was) == audio_of(s) => self.takes(was),
                _ => audio_of(s),
            })
            .sum();
        if then <= most || then <= now {
            return None;
        }
        let was = |id| self.patch.get(id).filter(|s| s.enabled).map_or(0, audio_of);
        let more = |s: &&Subscription| s.enabled && !next.holds(s.id) && audio_of(s) > was(s.id);
        let sub = copy.subscriptions.iter().rfind(more)?;
        Some((sub.id, no_room_for(sub, then - audio_of(sub), most)))
    }

    /// What the received audio of `sub`, a subscription of the patch, takes of the memory there
    /// is for all: what the engine says it holds, or what it will hold if that is more. Nothing
    /// but the marks of its session while no packet of it comes, since the engine gives the rest
    /// to another that needs it.
    fn takes(&self, sub: &Subscription) -> u64 {
        let fine = self.states.get(&sub.id).map(|s| s.fine);
        let comes = matches!(fine, Some(Fine::Found | Fine::Receiving));
        let held = self.audio.get(&sub.id).copied().unwrap_or(0);
        match (self.running.runs(sub.id), comes) {
            (false, _) => 0,
            (true, true) => held.max(audio_of(sub)),
            (true, false) => held.min(audio_bytes(resolve::ENGINE_RATE, 0)),
        }
    }

    /// Says in the history why `id` does not run, at most once in [`SET_AGAIN_MS`] however often
    /// a controller asks (a refusal over AES70 carries no text).
    fn say_held(&mut self, unix_ms: u64, id: u32, refused: &Refused) {
        let last = self.held_said.get(&id);
        if last.is_none_or(|said| unix_ms.abs_diff(*said) >= SET_AGAIN_MS) {
            self.held_said.insert(id, unix_ms);
            let line = entry!(Warn, Stream, "not switched on: {}", line::other(refused));
            self.say(unix_ms, id, line);
        }
    }

    fn held(&self, name: &str, played: bool, off: usize) -> Refused {
        let (patch, profile) = (&self.patch, self.patch.profile);
        let (most, on) = if played {
            let on = patch.subscriptions.iter().filter(|s| s.enabled).count();
            (profile.subscriptions(), on)
        } else {
            let on = patch.sends.iter().filter(|s| s.enabled).count();
            (profile.sends(), on)
        };
        Refused::Held {
            name: name.to_string(),
            played,
            most,
            on,
            off,
        }
    }

    /// Refuses to set one that is held as it already is: nothing changes, and the history says
    /// why.
    fn still_held(&mut self, unix_ms: u64, id: u32) -> Refused {
        if let Some(sub) = self.patch.get(id).filter(|_| !self.running.holds(id)) {
            let others = self.patch.subscriptions.iter().filter(|s| s.id != id);
            let others = others.map(|s| self.takes(s)).sum();
            let refused = no_room_for(sub, others, self.patch.profile.audio_bytes());
            self.say_held(unix_ms, id, &refused);
            return refused;
        }
        let off = self.running.off_for(&self.patch, id);
        let refused = match (self.patch.get(id), self.patch.send(id)) {
            (Some(s), _) => self.held(&s.name, true, off),
            (None, s) => self.held(s.map_or("", |s| s.name.as_str()), false, off),
        };
        self.say_held(unix_ms, id, &refused);
        refused
    }

    /// Tells the machines of those in `ids`, whose turn came or went, and says what does not
    /// run.
    fn run_others(&mut self, now_ms: u64, unix_ms: u64, ids: Vec<u32>) {
        for id in ids {
            self.held_said.remove(&id);
            if let Some(sub) = self.patch.get(id).cloned() {
                let acts = self.resolver.upsert(now_ms, &sub);
                self.apply(now_ms, unix_ms, acts);
            }
            if let Some(s) = self.patch.send(id).cloned() {
                let acts = self.sends.upsert(now_ms, &s);
                self.apply_sends(unix_ms, acts);
            }
        }
        self.say_not_running(unix_ms);
    }

    /// Raises, renews or clears the alert that says what of the patch does not run, by name,
    /// and what to do. The patch itself is never cut.
    fn say_not_running(&mut self, unix_ms: u64) {
        let of = |ids: &BTreeSet<u32>| -> Vec<Line> {
            let subs = self
                .patch
                .subscriptions
                .iter()
                .map(|s| (s.id, s.enabled, &s.name));
            let sends = self.patch.sends.iter().map(|s| (s.id, s.enabled, &s.name));
            let mine = subs
                .chain(sends)
                .filter(|(id, on, _)| *on && ids.contains(id));
            mine.map(|(_, _, name)| entry!(Warn, File, "\"{}\"", line::name(name)))
                .collect()
        };
        let named = |names: &[Line]| {
            let first = line::joined(&names[..names.len().min(NAMED_NOT_RUNNING)], ", ");
            match names.len().saturating_sub(NAMED_NOT_RUNNING) {
                0 => entry!(Warn, File, "{}", first),
                more => entry!(Warn, File, "{} and {} more", first, more),
            }
        };
        let profile = self.patch.profile;
        let (played, sent) = (of(&self.running.subs_held), of(&self.running.sends_held));
        let mut parts = Vec::new();
        if !self.no_room.is_empty() {
            parts.push(entry!(Warn, File, "not played, with no room for their audio: {} (all streams together may take {} MB: use fewer of their channels here, or switch off others)", named(&of(&self.no_room)), line::Built(in_mb(profile.audio_bytes()))));
        }
        if !self.change_waits.is_empty() {
            parts.push(entry!(
                Warn,
                File,
                "playing in part, with no room for the audio of all the channels chosen: {}",
                named(&of(&self.change_waits))
            ));
        }
        let most = self.take_the_most();
        if !parts.is_empty() && !most.is_empty() {
            let most = line::joined(most.into_iter().map(line::name), ", ");
            parts.push(entry!(Warn, File, "the most is taken by {}", most));
        }
        if !played.is_empty() {
            parts.push(entry!(
                Warn,
                File,
                "not played: {} (it plays {} streams: switch off or remove {} for them to play)",
                named(&played),
                profile.subscriptions(),
                played.len()
            ));
        }
        if !sent.is_empty() {
            parts.push(entry!(
                Warn,
                File,
                "not sent: {} (it sends {}: switch off or remove {} for them to be sent)",
                named(&sent),
                profile.sends(),
                sent.len()
            ));
        }
        let on = !parts.is_empty();
        if on && !matches!(profile, Profile::Ordinary) {
            parts.push("--profile ordinary raises these limits".into());
        }
        let detail = Line::joined(parts);
        let kind = AlertKind::PatchOverProfile;
        let (changes, moved) = self.health.hold(kind, on, unix_ms, detail);
        self.take_held(unix_ms, changes, moved);
    }

    /// The streams whose received audio takes the most, at most three, each with how much.
    fn take_the_most(&self) -> Vec<String> {
        let held = |s: &Subscription| self.audio.get(&s.id).copied().unwrap_or(0);
        let mut all: Vec<_> = self.patch.subscriptions.iter().collect();
        all.retain(|s| held(s) > 0);
        all.sort_by_key(|s| std::cmp::Reverse(held(s)));
        let first = all.into_iter().take(3);
        first
            .map(|s| format!("\"{}\" ({} MB)", s.name, in_mb(held(s))))
            .collect()
    }

    /// Saves a changed copy of the patch; only if that works does it replace the patch.
    fn commit(&mut self, unix_ms: u64, copy: Patch) -> Result<(), Refused> {
        if self.store.store_mode() == Mode::Pinned {
            return Err(Refused::Pinned);
        }
        self.check_runs(unix_ms, &copy)?;
        // A person's change: once saved, the previous copy an empty start left alone is replaced.
        self.store
            .save_change(&copy)
            .map_err(|e| Refused::NotSaved(e.to_string()))?;
        self.patch = copy;
        // The file now holds whatever was waiting too.
        self.remember_waiting.clear();
        self.remember_due_ms = None;
        self.note_saved(unix_ms);
        Ok(())
    }

    /// The alert that the patch file is not being written, and why; None: it is.
    fn not_saved(&mut self, unix_ms: u64, why: Option<String>) {
        let ms = self.store.took.take().as_millis() as u64;
        if ms > SLOW_SAVE_MS {
            let line = entry!(Warn, File, "writing the patch file took {} ms", ms);
            self.history.log_only(0, line);
        }
        let (kind, on) = (AlertKind::PatchNotSaved, why.is_some());
        let (changes, moved) = self
            .health
            .hold(kind, on, unix_ms, why.unwrap_or_default().into());
        self.take_held(unix_ms, changes, moved);
    }

    /// A save worked: if the last ones had failed, say the file is being written again.
    fn note_saved(&mut self, unix_ms: u64) {
        self.looked.saved();
        self.not_saved(unix_ms, None);
        if self.save_failing {
            self.save_failing = false;
            self.say(unix_ms, 0, "the patch file is being saved again");
        }
        if let Some((version, kept)) = self.store.take_raised() {
            // Said for the one an update writes by itself: nobody asked for it.
            if version == OUTPUTS_VERSION {
                let head = entry!(Info, File, "the patch file is version {} now, which an Anyway Route before 0.1.0-beta.7 does not read", version);
                let line = match kept {
                    Some(kept) => {
                        let copy = kept.file_name().unwrap_or_default().to_string_lossy();
                        entry!(
                            Info,
                            File,
                            "{}. The file as it was is kept as {}. To go back to an older Anyway Route: stop this one, copy {} over patch.toml, and start the older one; changes made since are lost",
                            head,
                            line::path(&kept),
                            line::Built(copy)
                        )
                    }
                    None => entry!(
                        Info,
                        File,
                        "{}. The file as it was is not kept: there are {} older ones beside it",
                        head,
                        OLDER_KEPT
                    ),
                };
                self.say(unix_ms, 0, line);
            }
        }
    }

    /// Tells the resolver of a changed subscription, applying what it answers.
    fn upsert(&mut self, now_ms: u64, unix_ms: u64, id: u32) {
        let Some(sub) = self.patch.get(id).cloned() else {
            return;
        };
        let waiting = self.make_room();
        let acts = self.resolver.upsert(now_ms, &sub);
        self.apply(now_ms, unix_ms, acts);
        self.run_others(now_ms, unix_ms, waiting);
    }

    /// The same, its addresses set by an NMOS controller (the resolver's rule 19).
    fn upsert_set(&mut self, now_ms: u64, unix_ms: u64, id: u32) {
        let Some(sub) = self.patch.get(id).cloned() else {
            return;
        };
        let waiting = self.make_room();
        let acts = self.resolver.upsert_set(now_ms, &sub);
        self.apply(now_ms, unix_ms, acts);
        self.run_others(now_ms, unix_ms, waiting);
    }

    /// Whether the announcement under this key (discovery's) is held.
    pub fn is_announced_under(&self, key: &str) -> bool {
        self.resolver.is_held(key)
    }

    /// The announcements (discovery's keys) that may describe what subscription `id` receives.
    pub fn described_by(&self, id: u32) -> Vec<&str> {
        self.resolver_of(id).described_by(id)
    }

    /// The streams subscription `id` is joined on now: its first path's, and its second's if
    /// it is joined on one; None while it has no session.
    pub fn joined(
        &self,
        id: u32,
    ) -> Option<(
        &anyway_stream_proto::sdp::StreamInfo,
        Option<&anyway_stream_proto::sdp::StreamInfo>,
    )> {
        self.resolver_of(id).joined(id)
    }

    /// The resolver this subscription is in.
    fn resolver_of(&self, id: u32) -> &Resolver {
        let lines = self.line_resolver.as_deref();
        lines
            .filter(|_| self.line_sources.contains_key(&id))
            .unwrap_or(&self.resolver)
    }

    /// The same for the resolver of the Dante output blocks' sources, where there is one. What it
    /// says of the engine as a whole, the other has said.
    fn on_lines(
        &mut self,
        now_ms: u64,
        unix_ms: u64,
        f: impl FnOnce(&mut Resolver) -> Vec<Action>,
    ) {
        if let Some(r) = self.line_resolver.as_mut() {
            let mut acts = f(r);
            acts.retain(|a| !matches!(a, Action::Say { id: 0, .. }));
            self.apply(now_ms, unix_ms, acts);
        }
    }

    /// Takes what the resolver said: remembers, notes the changes, keeps Join, Leave and Refeed.
    fn apply(&mut self, now_ms: u64, unix_ms: u64, acts: Vec<Action>) {
        let mut remembered = Vec::new();
        let mut shown = Vec::new();
        for act in acts {
            match act {
                Action::Remember { id, .. }
                | Action::RememberSecond { id, .. }
                | Action::FollowName { id }
                | Action::Changed { id, .. }
                | Action::Say { id, .. }
                    if self.line_sources.contains_key(&id) =>
                {
                    self.source_acts.push(act)
                }
                Action::Remember {
                    id,
                    sdp,
                    identity,
                    name,
                    last_ptp,
                } => {
                    if let Some(s) = self.patch.get_mut(id) {
                        // What the file could not hold is not kept: the file must stay readable.
                        if let Some(p) = s
                            .paths
                            .first_mut()
                            .filter(|_| check_sdp(Some(&sdp)).is_ok())
                        {
                            p.sdp = Some(sdp);
                        }
                        if let Some(i) = identity.filter(|i| check_text("identity", i).is_ok()) {
                            // Empty: nothing is known of its unit any more.
                            s.identity = Some(i).filter(|i| !i.is_empty());
                        }
                        if let Some(n) =
                            name.filter(|n| !n.is_empty() && check_text("name", n).is_ok())
                        {
                            s.name = n;
                        }
                        if let Some(p) = last_ptp {
                            s.last_ptp = p;
                        }
                        remembered.push(id);
                    }
                }
                Action::RememberSecond { id, sdp } => {
                    if let Some(p) = self
                        .patch
                        .get_mut(id)
                        .and_then(|s| s.paths.get_mut(1))
                        .filter(|_| check_sdp(Some(&sdp)).is_ok())
                    {
                        p.sdp = Some(sdp);
                        remembered.push(id);
                    }
                }
                Action::FollowName { id } => {
                    if let Some(s) = self.patch.get_mut(id) {
                        s.follow = Some(Follow::Name);
                        remembered.push(id);
                    }
                }
                Action::Changed { id, state } => {
                    shown.push((id, state.fine));
                    self.notices.push(Notice::Status(id));
                }
                Action::Say { id, line } => self.say(unix_ms, id, line),
                for_runner => {
                    if let Action::Leave { id } = &for_runner {
                        self.audio.remove(id);
                        self.change_waits.remove(id);
                    }
                    self.actions.push(for_runner)
                }
            }
        }
        // The in-memory patch has the values whether or not the file does: audio does not wait
        // for it. Each subscription's are saved at most once every REMEMBER_SAVE_MS.
        for id in remembered {
            let due = self
                .remember_saved
                .get(&id)
                .map_or(0, |t| t + REMEMBER_SAVE_MS);
            self.remember_waiting.insert(id);
            self.remember_due_ms = Some(self.remember_due_ms.map_or(due, |d| d.min(due)));
        }
        if self.remember_due_ms.is_some_and(|due| now_ms >= due) {
            self.save_remembered(now_ms, unix_ms);
        }
        for (id, fine) in shown {
            for line in self.dropouts.state(now_ms, unix_ms, id, fine) {
                self.say(unix_ms, id, numbers(&line));
            }
        }
        self.refresh();
        self.whose_audio(unix_ms);
    }

    /// Raises and clears the alerts of the resolver's rules 20 to 22: a subscription silent
    /// because whoever sends to its address is not told to be its own, one that shares its address,
    /// and one that plays another unit.
    fn whose_audio(&mut self, unix_ms: u64) {
        let mut told = Vec::new();
        for s in &self.patch.subscriptions {
            let state = self.states.get(&s.id);
            let name = line::name(&s.name);
            let taken = state.and_then(|st| not_played(&s.name, st));
            let replaced = state.and_then(|st| {
                let text = st.replaced.clone()?;
                Some(match st.beside {
                    Some((_, other)) => entry!(
                        Warn,
                        Stream,
                        "{}. {}{}",
                        text,
                        crate::health::ALSO_SENDING,
                        other
                    ),
                    None => text,
                })
            });
            let shared = state.and_then(|st| st.shared.as_ref()).map(|other| {
                entry!(Warn, Stream, "{} is announced at the address {} plays from; if {} stops, it is not played again until one of them has another address", line::name(other), name, name)
            });
            let another = state.and_then(|st| st.elsewhere).map(|(from, at)| {
                entry!(Warn, Stream, "{} plays from {} as a new session: another device may have that address now, or its own has two addresses and started again. {}{}", name, from, crate::health::FOUND_AT, at)
            });
            let gone = state.filter(|st| !st.not_sent.is_empty()).map(|st| {
                match &st.not_sent[..] {
                    [one] => entry!(Error, Stream, "{} is sent with fewer channels than are used here: channel {} is not there, and the outputs on it are silent. Its channels may have moved up: check what the others play", name, one),
                    all => {
                        let gone = crate::resolve::channels_line(all);
                        entry!(Error, Stream, "{} is sent with fewer channels than are used here: {} are not there, and the outputs on it are silent. Its channels may have moved up: check what the others play", name, gone)
                    }
                }
            });
            for (kind, detail) in [
                (AlertKind::ChannelsMissing, gone),
                (AlertKind::MayBeAnother, another),
                (AlertKind::AddressTaken, taken),
                (AlertKind::UnitReplaced, replaced),
                (AlertKind::AddressShared, shared),
            ] {
                told.push(self.health.hold_marked(kind, s.id, unix_ms, detail));
            }
        }
        for (changes, moved) in told {
            self.take_held(unix_ms, changes, moved);
        }
        let held = |id: &u32| self.states.get(id).is_some_and(|s| s.fine == Fine::Held);
        let ids = self.patch.subscriptions.iter().map(|s| s.id);
        let no_room: BTreeSet<u32> = ids
            .filter(|id| held(id) && !self.running.holds(*id))
            .collect();
        if no_room != self.no_room || self.change_waits != self.waits_said {
            self.no_room = no_room;
            self.waits_said = self.change_waits.clone();
            self.say_not_running(unix_ms);
        }
    }

    /// Saves the patch for the remembered values waiting.
    fn save_remembered(&mut self, now_ms: u64, unix_ms: u64) {
        for id in std::mem::take(&mut self.remember_waiting) {
            self.remember_saved.insert(id, now_ms);
        }
        self.remember_due_ms = None;
        match self.store.save(&self.patch) {
            Ok(()) => self.note_saved(unix_ms),
            // Said once per streak of failures, not on every remembered value.
            Err(e) => {
                self.not_saved(unix_ms, Some(e.to_string()));
                if !std::mem::replace(&mut self.save_failing, true) {
                    let line = entry!(
                        Error,
                        File,
                        "the patch could not be saved: {}",
                        line::other(e)
                    );
                    self.say(unix_ms, 0, line);
                }
            }
        }
    }

    /// Copies the resolver's states, adding when each was last heard.
    fn refresh(&mut self) {
        self.states = self
            .patch
            .subscriptions
            .iter()
            .filter_map(|s| {
                let mut st = self.resolver.state(s.id)?.clone();
                st.last_heard_unix_ms = self.heard.get(&s.id).copied();
                Some((s.id, st))
            })
            .collect();
    }

    /// Adds a subscription (its id must be `patch().next_id()`). Each subscription that lost an
    /// output to it is told.
    pub fn add(&mut self, now_ms: u64, unix_ms: u64, sub: Subscription) -> Result<u32, Refused> {
        self.add_as(now_ms, unix_ms, sub, false)
    }

    /// The same, from NMOS IS-05, which connects to an address: the resolver's rule 19.
    pub fn add_set(
        &mut self,
        now_ms: u64,
        unix_ms: u64,
        sub: Subscription,
    ) -> Result<u32, Refused> {
        self.add_as(now_ms, unix_ms, sub, true)
    }

    fn add_as(
        &mut self,
        now_ms: u64,
        unix_ms: u64,
        sub: Subscription,
        set: bool,
    ) -> Result<u32, Refused> {
        let id = sub.id;
        let mut copy = self.patch.clone();
        let lost = copy.add(sub)?;
        self.commit(unix_ms, copy)?;
        self.route_sub(unix_ms, id, RouteChange::Added);
        match set {
            true => self.upsert_set(now_ms, unix_ms, id),
            false => self.upsert(now_ms, unix_ms, id),
        }
        for l in lost {
            self.upsert(now_ms, unix_ms, l);
        }
        self.notices.push(Notice::Endpoints);
        Ok(id)
    }

    /// The subscriptions given another stream since this was last asked: what they played before is
    /// heard until the new one is there.
    pub fn take_chosen(&mut self) -> BTreeSet<u32> {
        std::mem::take(&mut self.chosen)
    }

    /// [`Patch::wanted`], but for the outputs whose stream is there without the channel chosen: nothing is
    /// waited for on those, so what was heard there before is not to go on.
    pub fn wanted(&self) -> Vec<Option<u32>> {
        let mut out = self.patch.wanted();
        for s in &self.patch.subscriptions {
            let Some(state) = self.resolver.state(s.id) else {
                continue;
            };
            let lacks = |channel: u16| {
                let mut there = self.resolver.announced_as(&s.name).peekable();
                state.not_sent.contains(&channel)
                    || state.fine == Fine::FormatMismatch
                        && there.peek().is_some()
                        && there.all(|a| a.channels < channel)
            };
            for m in s.map.iter().filter(|m| lacks(m.channel)) {
                let output = usize::from(m.output).checked_sub(1);
                if let Some(of) = output.and_then(|o| out.get_mut(o)) {
                    *of = of.filter(|id| *id != s.id);
                }
            }
        }
        out
    }

    /// Whether another name than the stream's was announced at one of its addresses since `since_ms`.
    pub fn is_another_there(
        &self,
        of: &anyway_stream_proto::sdp::StreamInfo,
        second: Option<&anyway_stream_proto::sdp::StreamInfo>,
        since_ms: u64,
    ) -> bool {
        self.resolver.is_another_there(of, second, since_ms)
    }

    /// What is heard now on outputs that are to play something else, which has not come. Once a choice has
    /// been waited for as long as [`STILL_HEARD_MS`], that is an alert about its subscription.
    pub fn still_heard(&mut self, now_ms: u64, unix_ms: u64, heard: &[HeardOn]) {
        if heard.is_empty() && self.still.is_empty() {
            return;
        }
        let mut still = BTreeMap::new();
        let mut told: BTreeMap<u32, (Vec<String>, Vec<String>)> = BTreeMap::new();
        for (on, output) in heard
            .iter()
            .flat_map(|h| h.outputs.iter().map(move |o| (h, *o)))
        {
            let mut subs = self.patch.subscriptions.iter();
            let next = subs.find(|s| s.enabled && s.map.iter().any(|m| m.output == output));
            let Some(next) = next else {
                continue;
            };
            // Another device's of the same name is told from it by its address.
            let stream = match on.stream == next.name {
                true => format!("{} ({})", on.stream, on.from),
                false => on.stream.clone(),
            };
            let known = self.still.get(&output);
            let known = known.filter(|k| k.next == next.name && k.stream == stream);
            let since_ms = known.map_or(now_ms, |k| k.since_ms);
            if now_ms.saturating_sub(since_ms) >= STILL_HEARD_MS {
                let (outputs, streams) = told.entry(next.id).or_default();
                outputs.push(
                    self.patch
                        .output_name(output)
                        .unwrap_or_default()
                        .to_string(),
                );
                if !streams.contains(&stream) {
                    streams.push(stream.clone());
                }
            }
            still.insert(
                output,
                Still {
                    next: next.name.clone(),
                    stream,
                    since_ms,
                },
            );
        }
        self.still = still;
        let kind = AlertKind::StillHeard;
        let standing = self.health.alerts().iter().filter(|a| a.kind == kind);
        let mut ids: BTreeSet<u32> = standing.map(|a| a.endpoint).collect();
        ids.extend(told.keys());
        for id in ids {
            let name = self.patch.get(id).map(|s| s.name.clone());
            let said = told.get(&id).zip(name);
            let said =
                said.map(|((outputs, streams), name)| Said::still_heard(&name, outputs, streams));
            let (changes, moved) = self.health.hold_said(kind, id, unix_ms, said);
            self.take_held(unix_ms, changes, moved);
        }
    }

    /// Makes every route in `lines` as one edit ([`Patch::with_routes`]: Hold and Take, a saved
    /// set recalled; `set` is the set's name, for the history). One line's `expects` that no
    /// longer holds refuses all of it (`PatchError::Changed`). The patch is saved once; if it
    /// cannot be, nothing changes. Then the resolver is told of each subscription changed,
    /// added and removed, and the endpoints notice is raised once. A take that asks for what
    /// is there already saves nothing and says nothing. Returns what changed.
    pub fn take(
        &mut self,
        now_ms: u64,
        unix_ms: u64,
        lines: &[RouteLine],
        set: Option<&str>,
    ) -> Result<RoutesEdit, Refused> {
        let of = set.map(|s| entry!(Info, Control, " ({})", line::name(s)));
        let mut edit = self.patch.with_routes(lines)?;
        if self.drop_emptied(&mut edit.patch) > 0 {
            edit = self.patch.edited(edit.patch, edit.outputs)?;
        }
        let of = of.unwrap_or("".into());
        self.take_edit(now_ms, unix_ms, edit, &[], of, Core::upsert, true)
    }

    /// A channel map from NMOS IS-08 as one edit, like [`Core::take`]: `lines` by
    /// [`Patch::with_map`], and `sends`, a send's id and its new sources. All of it is made, or
    /// none; one save. A stream it subscribes to stands at its own address, so that another
    /// device's of the same name is not followed (the resolver's rule 19). `told`: with lines in
    /// the history and the event log.
    pub fn take_map(
        &mut self,
        now_ms: u64,
        unix_ms: u64,
        lines: &[MapLine],
        sends: &[(u32, Vec<u16>)],
        told: bool,
    ) -> Result<RoutesEdit, Refused> {
        let edit = self.patch.with_map(lines)?;
        let of = " (NMOS channel map)".into();
        self.take_edit(now_ms, unix_ms, edit, sends, of, Core::upsert_set, told)
    }

    /// Removes from `copy` what it leaves without outputs and the patch kept only for its
    /// description ([`Patch::with_routes`]), where its name is announced: a click brings it back.
    /// Returns how many.
    fn drop_emptied(&self, copy: &mut Patch) -> usize {
        let had = |id: u32| self.patch.get(id).is_some_and(|s| !s.map.is_empty());
        let before = copy.subscriptions.len();
        copy.subscriptions
            .retain(|s| !s.map.is_empty() || !had(s.id) || !self.resolver.is_announced(&s.name));
        before - copy.subscriptions.len()
    }

    #[allow(clippy::too_many_arguments)]
    fn take_edit(
        &mut self,
        now_ms: u64,
        unix_ms: u64,
        mut edit: RoutesEdit,
        sends: &[(u32, Vec<u16>)],
        of: Line,
        add: fn(&mut Core, u64, u64, u32),
        told: bool,
    ) -> Result<RoutesEdit, Refused> {
        let mut resourced = Vec::new();
        for (id, sources) in sends {
            let send = edit.patch.send(*id).ok_or(PatchError::UnknownId(*id))?;
            if send.sources != *sources {
                edit.patch.check_sources(sources)?;
                let send = edit.patch.send_mut(*id).ok_or(PatchError::UnknownId(*id))?;
                let was = std::mem::replace(&mut send.sources, sources.clone());
                resourced.push((*id, was));
            }
        }
        if edit.is_empty() && resourced.is_empty() {
            return Ok(edit);
        }
        self.commit(unix_ms, edit.patch.clone())?;
        for &(id, ref was) in &resourced {
            if told {
                self.route_send(unix_ms, id, RouteChange::MapSet);
                let now = self.patch.send(id).map(|s| line::joined(&s.sources, ", "));
                let was = line::joined(was, ", ");
                let line = entry!(Info, Control, "inputs {}, was {}", now, was);
                self.say(unix_ms, id, line);
            }
            self.upsert_send(now_ms, unix_ms, id);
        }
        if !resourced.is_empty() {
            self.sends_changed();
        }
        if edit.is_empty() {
            return Ok(edit);
        }
        let n = edit.outputs.len();
        let routes = if n == 1 { "route" } else { "routes" };
        if told {
            self.say(
                unix_ms,
                0,
                entry!(Info, Control, "took {} {}{}", n, routes, of),
            );
        }
        for (output, was, now) in edit.outputs.iter().filter(|_| told) {
            self.say_output(unix_ms, *output, was, now);
        }
        for gone in &edit.removed {
            if told {
                let what = subscription_words(&gone.name);
                self.route(unix_ms, gone.id, Source::Aes70, RouteChange::Removed, what);
            }
            let acts = self.resolver.remove(now_ms, gone.id);
            for line in self.dropouts.remove(now_ms, unix_ms, gone.id) {
                self.say(unix_ms, gone.id, numbers(&line));
            }
            self.heard.remove(&gone.id);
            self.remember_saved.remove(&gone.id);
            self.apply(now_ms, unix_ms, acts);
        }
        for &id in &edit.added {
            if told {
                self.route_sub(unix_ms, id, RouteChange::Added);
            }
            add(self, now_ms, unix_ms, id);
        }
        for &id in &edit.changed {
            if told {
                self.route_sub(unix_ms, id, RouteChange::MapSet);
            }
            self.upsert(now_ms, unix_ms, id);
        }
        self.notices.push(Notice::Endpoints);
        Ok(edit)
    }

    pub fn remove(&mut self, now_ms: u64, unix_ms: u64, id: u32) -> Result<(), Refused> {
        let mut copy = self.patch.clone();
        copy.remove(id)?;
        let what = subscription_words(self.patch.get(id).map_or("", |s| s.name.as_str()));
        self.commit(unix_ms, copy)?;
        self.route(unix_ms, id, Source::Aes70, RouteChange::Removed, what);
        let acts = self.resolver.remove(now_ms, id);
        for line in self.dropouts.remove(now_ms, unix_ms, id) {
            self.say(unix_ms, id, numbers(&line));
        }
        self.heard.remove(&id);
        self.remember_saved.remove(&id);
        self.set_again.remove(&id);
        self.held_said.remove(&id);
        self.apply(now_ms, unix_ms, acts);
        let waiting = self.make_room();
        self.run_others(now_ms, unix_ms, waiting);
        self.notices.push(Notice::Endpoints);
        Ok(())
    }

    pub fn set_map(
        &mut self,
        now_ms: u64,
        unix_ms: u64,
        id: u32,
        map: Vec<MapEntry>,
    ) -> Result<(), Refused> {
        // A virtual card's channel removed is not a port, so a controller cannot name it: the
        // subscription's route there is kept, missing, whatever map it is given.
        // Nor can it name another sound output's while that isn't listed.
        let mut map = map;
        if let Some(s) = self.patch.get(id) {
            let gone = |m: &&MapEntry| !self.lists_output(m.output);
            for m in s.map.iter().filter(gone) {
                if !map.iter().any(|n| n.output == m.output) {
                    map.push(*m);
                }
            }
        }
        let mut copy = self.patch.clone();
        let lost = copy.set_map(id, map)?;
        self.commit(unix_ms, copy)?;
        self.route_sub(unix_ms, id, RouteChange::MapSet);
        self.upsert(now_ms, unix_ms, id);
        for l in lost {
            self.upsert(now_ms, unix_ms, l);
        }
        self.notices.push(Notice::Endpoints);
        Ok(())
    }

    /// Gives subscription `id` a second path (its endpoint is `patch().next_id()`), with the
    /// path's description if one is known. Returns the new endpoint.
    pub fn add_path(
        &mut self,
        now_ms: u64,
        unix_ms: u64,
        id: u32,
        sdp: Option<String>,
    ) -> Result<u32, Refused> {
        let mut copy = self.patch.clone();
        let endpoint = copy.add_path(id, sdp)?;
        self.commit(unix_ms, copy)?;
        self.route_sub(unix_ms, id, RouteChange::SecondPathAdded);
        self.upsert(now_ms, unix_ms, id);
        self.notices.push(Notice::Endpoints);
        Ok(endpoint)
    }

    /// Removes the second path whose endpoint this is; the subscription stays.
    pub fn remove_path(&mut self, now_ms: u64, unix_ms: u64, endpoint: u32) -> Result<(), Refused> {
        let mut copy = self.patch.clone();
        let id = copy.remove_path(endpoint)?;
        self.commit(unix_ms, copy)?;
        self.route_sub(unix_ms, id, RouteChange::SecondPathRemoved);
        self.upsert(now_ms, unix_ms, id);
        self.notices.push(Notice::Endpoints);
        Ok(())
    }

    /// Adds a send: its id comes from `patch().next_id()`, and its uid, session id and group
    /// are made here, once, and never change. Returns the id.
    /// The group is one no send uses and no stream announced on the network uses.
    pub fn add_send(&mut self, now_ms: u64, unix_ms: u64, s: NewSend) -> Result<u32, Refused> {
        let mut copy = self.patch.clone();
        let announced = self.taken_groups();
        let send = make_send(&copy, s, &announced, &mut || (self.random)());
        let id = send.id;
        copy.add_send(send)?;
        self.commit(unix_ms, copy)?;
        self.route_send(unix_ms, id, RouteChange::Added);
        self.upsert_send(now_ms, unix_ms, id);
        self.sends_changed();
        Ok(id)
    }

    /// The groups a new send must not take: those announced, and those of the Dante output blocks,
    /// announced or not.
    fn taken_groups(&self) -> BTreeSet<Ipv4Addr> {
        let mut all = self.sends.announced_groups();
        all.extend(self.line_groups());
        all
    }

    /// Adds a send to the unicast address and port `to`, for the AES70 session whose peer is
    /// `session` (its address and port): made as [`Core::add_send`] makes one, with `to` for
    /// its group and port. It is never written to the patch file, never announced over SAP
    /// (Anyway Stream announces no unicast stream) nor listed, and ends when that session does
    /// ([`Core::end_unicast_sends`]). At most `MAX_UNICAST_SENDS` at once.
    pub fn add_unicast_send(
        &mut self,
        now_ms: u64,
        unix_ms: u64,
        s: NewSend,
        to: SocketAddrV4,
        session: SocketAddr,
    ) -> Result<u32, Refused> {
        let mut copy = self.patch.clone();
        let mut send = make_send(&copy, s, &BTreeSet::new(), &mut || (self.random)());
        (send.group, send.port) = (*to.ip(), to.port());
        // Not a group, nor where another send already goes.
        let taken = |o: &SendStream| (o.group, o.port) == (send.group, send.port);
        if !send.is_unicast() || copy.sends.iter().any(taken) {
            return Err(PatchError::BadGroup(send.group).into());
        }
        let id = send.id;
        copy.add_send(send)?;
        // Pinned, it is refused as every edit is (for now); else kept in memory only.
        if self.store.store_mode() == Mode::Pinned {
            return Err(Refused::Pinned);
        }
        self.patch = copy;
        self.unicast_for.insert(id, session);
        self.route_send(unix_ms, id, RouteChange::Added);
        let what = send_line(self.patch.send(id).map_or("", |s| s.name.as_str()));
        let line = entry!(
            Info,
            Control,
            "{} goes to {}, for the session from {}, while it is open",
            what,
            to,
            session
        );
        self.say(unix_ms, id, line);
        self.upsert_send(now_ms, unix_ms, id);
        self.sends_changed();
        Ok(id)
    }

    /// Ends every send to a unicast address whose session is not among `open` (the peers of
    /// the AES70 sessions open now, each with its keep-alive interval as it stands now, in ms):
    /// it closed, or timed out; or whose session's keep-alive is now off or longer than
    /// [`UNICAST_SEND_KEEP_ALIVE_MS`] (changed since it asked), so that a phone gone quiet
    /// would no longer be found gone soon. Each is said in the history, by the engine. Returns
    /// how many ended.
    pub fn end_unicast_sends(
        &mut self,
        now_ms: u64,
        unix_ms: u64,
        open: &[(SocketAddr, Option<u64>)],
    ) -> usize {
        let ended: Vec<(u32, Line)> = self
            .patch
            .sends
            .iter()
            .filter(|s| s.is_unicast())
            .filter_map(|s| {
                let why = match self.unicast_for.get(&s.id) {
                    None => "no session asked for it".into(),
                    Some(p) => match open.iter().find(|(o, _)| o == p) {
                        None => entry!(Info, Control, "the session from {} is no longer open", p),
                        Some((_, Some(ms))) if *ms <= UNICAST_SEND_KEEP_ALIVE_MS => return None,
                        Some((_, Some(ms))) => entry!(
                            Info,
                            Control,
                            "the session from {} set its keep-alive to {} ms, past the {} s a send to a phone needs",
                            p,
                            ms,
                            UNICAST_SEND_KEEP_ALIVE_MS / 1000
                        ),
                        Some((_, None)) => entry!(
                            Info,
                            Control,
                            "the session from {} turned its keep-alive off, which a send to a phone needs",
                            p
                        ),
                    },
                };
                Some((s.id, why))
            })
            .collect();
        let mut count = 0;
        for (id, why) in ended {
            let Some(s) = self.patch.send(id) else {
                continue;
            };
            let (what, to) = (send_words(&s.name), SocketAddrV4::new(s.group, s.port));
            let line = entry!(
                Info,
                Control,
                "{} to {} ended: {}",
                send_line(&s.name),
                to,
                why
            );
            if self
                .drop_send(now_ms, unix_ms, id, Source::Engine, what)
                .is_ok()
            {
                self.say(unix_ms, id, line);
                count += 1;
            }
        }
        count
    }

    pub fn remove_send(&mut self, now_ms: u64, unix_ms: u64, id: u32) -> Result<(), Refused> {
        let what = send_words(self.patch.send(id).map_or("", |s| s.name.as_str()));
        self.drop_send(now_ms, unix_ms, id, Source::Aes70, what)
    }

    /// Removes send `id`, saved, its history line from `source` saying `what`.
    fn drop_send(
        &mut self,
        now_ms: u64,
        unix_ms: u64,
        id: u32,
        source: Source,
        what: Named,
    ) -> Result<(), Refused> {
        let mut copy = self.patch.clone();
        let gone = copy.remove_send(id)?;
        // A send to a unicast address was never in the file: its removal is not saved, so
        // that it never fails (pinned, or the file not writable).
        if gone.is_unicast() {
            self.patch = copy;
        } else {
            self.commit(unix_ms, copy)?;
        }
        self.unicast_for.remove(&id);
        self.set_again.remove(&id);
        self.held_said.remove(&id);
        self.route(unix_ms, id, source, RouteChange::Removed, what);
        let acts = self.sends.remove(now_ms, id);
        self.apply_sends(unix_ms, acts);
        let waiting = self.make_room();
        self.run_others(now_ms, unix_ms, waiting);
        self.sends_changed();
        Ok(())
    }

    /// Edits one send in a copy of the patch and saves. The name it checks is the send's own;
    /// the sources are checked against the inputs.
    fn edit_send(
        &mut self,
        now_ms: u64,
        unix_ms: u64,
        (id, what): (u32, RouteChange),
        change: impl FnOnce(&mut SendStream),
    ) -> Result<(), Refused> {
        let mut copy = self.patch.clone();
        let send = copy.send_mut(id).ok_or(PatchError::UnknownId(id))?;
        let was = send.clone();
        change(send);
        let send = send.clone();
        send.check_change(&was)?;
        // One left as it was may have a channel with no input, from the file; one given one keeps the
        // others at their numbers (`set_send_sources`).
        if send.sources != was.sources {
            copy.check_sources_saved(&send.sources)?;
        }
        if copy.sends.iter().any(|o| o.id != id && o.name == send.name) {
            return Err(PatchError::DuplicateSendName.into());
        }
        // A send to a unicast address is kept in memory only (refused when pinned, as for now
        // every edit is); any other is saved.
        if send.is_unicast() {
            if self.store.store_mode() == Mode::Pinned {
                return Err(Refused::Pinned);
            }
            self.check_runs(unix_ms, &copy)?;
            self.patch = copy;
        } else {
            self.commit(unix_ms, copy)?;
        }
        self.route_send(unix_ms, id, what);
        self.upsert_send(now_ms, unix_ms, id);
        self.sends_changed();
        Ok(())
    }

    pub fn set_send_enabled(
        &mut self,
        now_ms: u64,
        unix_ms: u64,
        id: u32,
        on: bool,
    ) -> Result<(), Refused> {
        if on && self.is_held(id) {
            return Err(self.still_held(unix_ms, id));
        }
        // Only a patch file that was changed by hand has one there: a Dante receiver listens.
        let group = self.patch.send(id).filter(|_| on).map(|s| s.group);
        if let Some(g) = group.filter(|g| self.line_groups().contains(g)) {
            return Err(PatchError::BadGroup(g).into());
        }
        let what = if on {
            RouteChange::Enabled
        } else {
            RouteChange::Disabled
        };
        self.edit_send(now_ms, unix_ms, (id, what), |s| s.enabled = on)
    }

    /// The only edit that changes a send's name.
    pub fn rename_send(
        &mut self,
        now_ms: u64,
        unix_ms: u64,
        id: u32,
        name: String,
    ) -> Result<(), Refused> {
        self.edit_send(now_ms, unix_ms, (id, RouteChange::Renamed), |s| {
            s.name = name
        })
    }

    /// A person re-picks a send's group: a new one, picked as at creation (no send uses it, no
    /// stream announced on the network uses it), saved; the only edit besides creation that
    /// sets a group. The port, uid, session id and name stay. Returns the new group.
    pub fn repick_send_group(
        &mut self,
        now_ms: u64,
        unix_ms: u64,
        id: u32,
    ) -> Result<Ipv4Addr, Refused> {
        match self.patch.send(id) {
            None => return Err(PatchError::UnknownId(id).into()),
            // A send to a unicast address goes where its session asked, or ends.
            Some(s) if s.is_unicast() => return Err(PatchError::BadGroup(s.group).into()),
            Some(_) => {}
        }
        let announced = self.taken_groups();
        let group = self.patch.pick_group(&announced, &mut || (self.random)());
        self.edit_send(now_ms, unix_ms, (id, RouteChange::SourceSet), |s| {
            s.group = group
        })?;
        Ok(group)
    }

    /// Sends to `group` and `port`, enabled or not, in one edit (set from NMOS IS-05: one save,
    /// one history line, all or nothing): a group that can be sent to (multicast, outside the
    /// control blocks and SAP's groups) that no other send uses, and a port that can (not 0,
    /// PTP's or SAP's). Refused, changing nothing, otherwise.
    pub fn route_send_to(
        &mut self,
        now_ms: u64,
        unix_ms: u64,
        id: u32,
        (group, port): (Ipv4Addr, u16),
        enabled: bool,
    ) -> Result<(), Refused> {
        use anyway_control_face::adaptation::{sendable_group, sendable_port};
        let current = self
            .patch
            .send(id)
            .ok_or(PatchError::UnknownId(id))?
            .clone();
        // A controller session's send to a unicast address is not NMOS's (not listed there).
        if current.is_unicast() {
            return Err(PatchError::UnknownId(id).into());
        }
        if enabled && self.is_held(id) {
            return Err(self.still_held(unix_ms, id));
        }
        if (current.group, current.port, current.enabled) == (group, port, enabled) {
            return Ok(());
        }
        let moved = (current.group, current.port) != (group, port);
        if moved
            && (!sendable_group(group)
                || self.line_groups().contains(&group)
                || self
                    .patch
                    .sends
                    .iter()
                    .any(|o| o.id != id && o.group == group))
        {
            return Err(PatchError::BadGroup(group).into());
        }
        if moved && !sendable_port(port) {
            return Err(PatchError::BadPort.into());
        }
        let what = match (moved, enabled) {
            (true, _) => RouteChange::SourceSet,
            (false, true) => RouteChange::Enabled,
            (false, false) => RouteChange::Disabled,
        };
        self.edit_send(now_ms, unix_ms, (id, what), |s| {
            s.group = group;
            s.port = port;
            s.enabled = enabled;
        })
    }

    /// Subscription `id` was set again over NMOS with nothing changed, while it is on: it is
    /// joined again as it is, which is a short break (IS-05: an activation of the same
    /// parameters is applied again), within the bound of [`SET_AGAIN_MS`]. The history says so.
    /// Joined elsewhere than the patch says (its sender moved, and was followed), it is not the
    /// same again: it is set to its address, at once.
    pub fn set_again(&mut self, now_ms: u64, unix_ms: u64, id: u32) {
        if self.patch.get(id).is_none_or(|s| !s.enabled) {
            return;
        }
        if self.is_held(id) {
            self.still_held(unix_ms, id);
            return;
        }
        if !self.joined_as_saved(id) {
            return self.upsert_set(now_ms, unix_ms, id);
        }
        let plays = self
            .state(id)
            .is_some_and(|s| s.fine == crate::resolve::Fine::Receiving);
        if self.act_again(now_ms, unix_ms, id, plays, "joined") {
            let acts = self.resolver.join_again(now_ms, id);
            self.apply(now_ms, unix_ms, acts);
        }
    }

    /// Whether each path subscription `id` is joined on is at the group, port and source filter
    /// the patch holds for it. With no session there is nothing to differ.
    fn joined_as_saved(&self, id: u32) -> bool {
        let (Some(sub), Some((one, two))) = (self.patch.get(id), self.resolver.joined(id)) else {
            return true;
        };
        let at = |s: &anyway_stream_proto::sdp::StreamInfo| (s.destination, s.port, s.source);
        sub.paths
            .iter()
            .zip([Some(one), two])
            .all(|(path, joined)| {
                let saved = path
                    .sdp
                    .as_deref()
                    .and_then(|s| anyway_stream_proto::sdp::Sdp::parse(s).ok());
                match (saved.and_then(|s| s.streams().into_iter().next()), joined) {
                    (Some(s), Some(j)) => at(&s) == at(j),
                    _ => true,
                }
            })
    }

    /// The same for a send: opened again on the same session and group.
    pub fn set_send_again(&mut self, now_ms: u64, unix_ms: u64, id: u32) {
        if self.patch.send(id).is_none_or(|s| !s.enabled) {
            return;
        }
        if self.is_held(id) {
            self.still_held(unix_ms, id);
            return;
        }
        let plays = self.send_state(id).is_some_and(|s| {
            s.fine == crate::send_state::SendFine::Sending && !s.flags.packets_failing
        });
        if self.act_again(now_ms, unix_ms, id, plays, "opened") {
            let acts = self.sends.open_again(now_ms, id);
            self.apply_sends(unix_ms, acts);
        }
    }

    /// Whether a stream set again is started again now, and the history's line for it (the
    /// first time one is not, only).
    fn act_again(
        &mut self,
        now_ms: u64,
        unix_ms: u64,
        id: u32,
        plays: bool,
        done: &'static str,
    ) -> bool {
        if let Some(held) = &mut self.held_back {
            held.own.insert(id);
        }
        let last = self.set_again.get(&id).copied();
        let acts = last.is_none_or(|l| {
            let since = if plays { l.asked_ms } else { l.acted_ms };
            now_ms.saturating_sub(since) >= SET_AGAIN_MS
        });
        let line = match last {
            _ if acts => Some(entry!(
                Info,
                Control,
                "set again with nothing changed: {} again (a short break)",
                done
            )),
            Some(l) if !l.held => Some(entry!(
                Info,
                Control,
                "set again with nothing changed, {} s after the last time: not {} again",
                now_ms.saturating_sub(l.asked_ms) / 1000,
                done
            )),
            _ => None,
        };
        let acted_ms = last.filter(|_| !acts).map_or(now_ms, |l| l.acted_ms);
        let next = SetAgain {
            acted_ms,
            asked_ms: now_ms,
            held: !acts,
        };
        self.set_again.insert(id, next);
        if let Some(line) = line {
            self.say(unix_ms, id, line);
        }
        acts
    }

    /// Replaces subscription `sub.id` by `sub` in one edit (set from NMOS IS-05: one save, one
    /// history line, all or nothing): its map takes the outputs it names from any other
    /// subscription, which is told; its paths keep their endpoints; a second path may be added
    /// (its endpoint `patch().next_id()`) or removed; a new stream name forgets the unit the old
    /// one was on. One that is held, and would still be on, is refused. The addresses in it stand
    /// against an announcement of the name that says others (the resolver's rule 19). A description of
    /// another session of the same name is another unit the controller chose, and forgets the old one
    /// too (rule 22). Nothing happens if it is the same.
    pub fn replace_subscription(
        &mut self,
        now_ms: u64,
        unix_ms: u64,
        sub: Subscription,
    ) -> Result<(), Refused> {
        let id = sub.id;
        let old = self.patch.get(id).ok_or(PatchError::UnknownId(id))?.clone();
        // One that found no room may be set to take less.
        let less = !self.running.holds(id) && audio_of(&sub) < audio_of(&old);
        if sub.enabled && self.is_held(id) && !less {
            return Err(self.still_held(unix_ms, id));
        }
        if old == sub {
            return Ok(());
        }
        let endpoint = |s: &Subscription, i: usize| s.paths.get(i).map(|p| p.endpoint);
        let (had, has) = (endpoint(&old, 1), endpoint(&sub, 1));
        let added = had.is_none().then_some(has).flatten();
        if added.is_some() && self.patch.last_id == u32::MAX {
            return Err(PatchError::TooMany(self.patch.profile.subscriptions()).into());
        }
        let second_ok = has.is_none() || has == had || has == Some(self.patch.next_id());
        if endpoint(&old, 0) != endpoint(&sub, 0) || sub.paths.len() > 2 || !second_ok {
            return Err(PatchError::BadId(id).into());
        }
        let what = if old.name != sub.name || old.paths.first() != sub.paths.first() {
            RouteChange::SourceSet
        } else if added.is_some() {
            RouteChange::SecondPathAdded
        } else if had.is_some() && has.is_none() {
            RouteChange::SecondPathRemoved
        } else if old.paths != sub.paths {
            RouteChange::SourceSet
        } else if old.map != sub.map {
            RouteChange::MapSet
        } else if sub.enabled {
            RouteChange::Enabled
        } else {
            RouteChange::Disabled
        };
        let mut copy = self.patch.clone();
        let lost = copy.set_map(id, sub.map.clone())?;
        copy.last_id = copy.last_id.max(added.unwrap_or(0));
        let s = copy.get_mut(id).expect("checked above");
        let identity = if old.name == sub.name && session_of(&old) == session_of(&sub) {
            old.identity.clone()
        } else {
            None
        };
        let another = old.name != sub.name || old.paths.first() != sub.paths.first();
        *s = Subscription { identity, ..sub };
        s.check_change(&old)?;
        self.commit(unix_ms, copy)?;
        if another {
            self.chosen.insert(id);
        }
        self.route_sub(unix_ms, id, what);
        self.upsert_set(now_ms, unix_ms, id);
        for l in lost {
            self.upsert(now_ms, unix_ms, l);
        }
        self.notices.push(Notice::Endpoints);
        Ok(())
    }

    pub fn set_send_sources(
        &mut self,
        now_ms: u64,
        unix_ms: u64,
        id: u32,
        sources: Vec<u16>,
    ) -> Result<(), Refused> {
        // The last channel taken out makes it shorter, as a channel with no input at its end has no number to
        // keep.
        let mut sources = sources;
        while sources.len() > 1 && sources.last() == Some(&0) {
            sources.pop();
        }
        self.edit_send(now_ms, unix_ms, (id, RouteChange::MapSet), |s| {
            s.sources = sources
        })
    }

    /// Edits one subscription in a copy of the patch, saves, and tells the resolver if asked.
    fn edit(
        &mut self,
        now_ms: u64,
        unix_ms: u64,
        (id, what): (u32, RouteChange),
        resolve: bool,
        change: impl FnOnce(&mut Subscription),
    ) -> Result<(), Refused> {
        let mut copy = self.patch.clone();
        let sub = copy.get_mut(id).ok_or(PatchError::UnknownId(id))?;
        let was = sub.clone();
        change(sub);
        sub.check_change(&was)?;
        self.commit(unix_ms, copy)?;
        self.route_sub(unix_ms, id, what);
        if resolve {
            self.upsert(now_ms, unix_ms, id);
        }
        self.notices.push(Notice::Endpoints);
        Ok(())
    }

    pub fn set_enabled(
        &mut self,
        now_ms: u64,
        unix_ms: u64,
        id: u32,
        enabled: bool,
    ) -> Result<(), Refused> {
        if enabled && self.is_held(id) {
            return Err(self.still_held(unix_ms, id));
        }
        let what = if enabled {
            RouteChange::Enabled
        } else {
            RouteChange::Disabled
        };
        self.edit(now_ms, unix_ms, (id, what), true, |s| s.enabled = enabled)
    }

    pub fn set_label(
        &mut self,
        now_ms: u64,
        unix_ms: u64,
        id: u32,
        label: String,
    ) -> Result<(), Refused> {
        self.edit(now_ms, unix_ms, (id, RouteChange::Renamed), false, |s| {
            s.label = label
        })
    }

    /// What a stream a person chose goes by (the resolver's rule 21): its name when no SDP came
    /// with it, or the network announces it as the SDP says; else the SDP.
    pub fn follow_of(&self, name: &str, sdp: Option<&str>) -> Follow {
        match sdp {
            Some(sdp) if !self.resolver.is_announced_as(name, sdp) => Follow::Sdp,
            _ => Follow::Name,
        }
    }

    /// Re-points a subscription at a stream name, with a description of it if one is known. A
    /// new name forgets the unit the old one was on.
    pub fn set_source(
        &mut self,
        now_ms: u64,
        unix_ms: u64,
        id: u32,
        name: String,
        sdp: Option<String>,
    ) -> Result<(), Refused> {
        if name.is_empty() {
            return Err(PatchError::EmptyName.into());
        }
        // Alert 33 answered, or 24 where two send: a description sent from the other address says that
        // this is the one meant. The patch keeps its stream; its name alone says that what plays is right.
        let found = self
            .state(id)
            .and_then(|s| s.elsewhere.or(s.beside))
            .map(|(_, to)| to);
        let same = self.patch.get(id).is_some_and(|s| s.name == name);
        let meant = sdp.as_deref().filter(|_| found.is_some() && same);
        let meant = meant.and_then(|t| {
            anyway_stream_proto::sdp::Sdp::parse(t)
                .ok()?
                .streams()
                .into_iter()
                .next()
        });
        let to = |s: &anyway_stream_proto::sdp::StreamInfo| (s.destination, s.port);
        let at = self.resolver.joined(id).map(|(s, _)| to(s));
        let meant = meant.filter(|s| at == Some(to(s)));
        if meant.is_some_and(|s| found == Some(s.source.unwrap_or(s.origin))) {
            if let Some(acts) = self.resolver.change_over(now_ms, id) {
                self.apply(now_ms, unix_ms, acts);
                return Ok(());
            }
        }
        // One silent because of another name at its address stays by a name: the one a person saw
        // there may have gone meanwhile, and another come.
        let taken = self.state(id).is_some_and(|s| s.taken.is_some());
        let announced = self.resolver.is_announced(&name);
        let follow = match taken {
            true => Follow::Name,
            false => self.follow_of(&name, sdp.as_deref()),
        };
        let was = self.patch.get(id).map(|s| (s.name.clone(), session_of(s)));
        self.edit(now_ms, unix_ms, (id, RouteChange::SourceSet), true, |s| {
            let same = s.name == name;
            let was = session_of(s);
            // Its own name again, with nothing announced under it: it goes by what it did.
            let again = same && (s.follow == Some(Follow::Name) || sdp.is_none() && !announced);
            if !again || s.follow.is_none() {
                s.follow = Some(follow);
            }
            s.name = name;
            // The same name with no description keeps the one stored.
            if let Some(p) = s.paths.first_mut().filter(|_| sdp.is_some() || !same) {
                p.sdp = sdp;
            }
            if !same || session_of(s) != was {
                s.identity = None;
            }
        })?;
        let is = self.patch.get(id).map(|s| (s.name.clone(), session_of(s)));
        if is != was {
            self.chosen.insert(id);
        }
        // A person chose this stream: whichever unit it comes from now is the right one.
        let acts = self.resolver.accept(now_ms, id);
        self.apply(now_ms, unix_ms, acts);
        Ok(())
    }

    /// Renames the engine (the patch's name, which is the AES70 device name): saved, with a
    /// history line. Refused, changing nothing, when the patch cannot hold the name or the save
    /// fails. The name it already has changes nothing and says nothing.
    pub fn set_name(&mut self, unix_ms: u64, name: String) -> Result<(), Refused> {
        if name == self.patch.name {
            return Ok(());
        }
        check_text("name", &name)?;
        let mut copy = self.patch.clone();
        let old = std::mem::replace(&mut copy.name, name.clone());
        self.commit(unix_ms, copy)?;
        self.say(
            unix_ms,
            0,
            entry!(
                Info,
                Control,
                "the engine is now named \"{}\" (was \"{}\"); saved",
                line::name(&name),
                line::name(&old)
            ),
        );
        Ok(())
    }

    /// Sets the engine's location (the patch's `location`, which is the AES70 device manager's
    /// DeviceRole; empty clears it): saved, with a history line. Refused, changing nothing, when
    /// the patch cannot hold it or the save fails. The location it already has changes nothing
    /// and says nothing.
    pub fn set_location(&mut self, unix_ms: u64, location: String) -> Result<(), Refused> {
        if location == self.patch.location {
            return Ok(());
        }
        check_location(&location)?;
        let mut copy = self.patch.clone();
        let old = std::mem::replace(&mut copy.location, location.clone());
        self.commit(unix_ms, copy)?;
        let (was, now) = (line::name(&old), line::name(&location));
        let line = match (old.is_empty(), location.is_empty()) {
            (_, true) => {
                entry!(
                    Info,
                    Control,
                    "the engine's location was cleared (was \"{}\"); saved",
                    was
                )
            }
            (true, false) => {
                entry!(
                    Info,
                    Control,
                    "the engine's location is now \"{}\" (was none); saved",
                    now
                )
            }
            (false, false) => entry!(
                Info,
                Control,
                "the engine's location is now \"{}\" (was \"{}\"); saved",
                now,
                was
            ),
        };
        self.say(unix_ms, 0, line);
        Ok(())
    }

    /// The engine's clock role (auto, or pinned primary or backup): saved, with a history line
    /// and an event ([`Kind::ClockRoleSet`]), and controllers told of the clock. The same role
    /// again changes nothing. Refused, changing nothing, when the patch is pinned or the save
    /// fails. The engine applies it to its clock at its next pass.
    pub fn set_clock_pin(&mut self, unix_ms: u64, pin: ClockPin) -> Result<(), Refused> {
        // Refused first: a pin already in the file is not one this engine honours either.
        if !pin.is_auto() && !self.clock_servable {
            return Err(Refused::CannotServe);
        }
        let from = self.patch.clock_role;
        if pin == from {
            return Ok(());
        }
        let mut copy = self.patch.clone();
        copy.clock_role = pin;
        self.commit(unix_ms, copy)?;
        let kind = Kind::ClockRoleSet { from, to: pin };
        self.say(unix_ms, 0, entry!(Info, Clock, "{}; saved", kind.line()));
        self.log(unix_ms, 0, Source::Aes70, kind);
        self.notices.push(Notice::Clock);
        // ER 1009 5.14 over AES70: until secure control (F4) makes it an authenticated
        // Administer, a role set from another host is an alert naming who and from where.
        if let Some(by) = remote_session(&self.who) {
            let detail = entry!(Warn, Clock, "{} by {}", pin.words(), by);
            let changes = self.health.role_changed(unix_ms, detail);
            self.take_held(unix_ms, changes, true);
        }
        Ok(())
    }

    /// What the engine's PTP clock told of (Anyway Stream's events, read by the engine): an
    /// event in the log, and an alert raised, or the standing one says the newest. An event
    /// its standing alert already says word for word (a contested leader said again each
    /// minute), or a path-delay change within the delays already logged
    /// ([`Health::is_news`]), only holds the alert again: it is not logged or said again, so a
    /// repeat does not fill the event log.
    pub fn clock_event(&mut self, unix_ms: u64, event: ClockEvent) {
        let repeat = !self.health.is_news(&event);
        let before = repeat.then(|| self.health.alerts().to_vec());
        let changes = self.health.clock_event(unix_ms, &event);
        if let Some(before) = before {
            // A standing alert that now says more (a count, a range) is news to controllers.
            let moved = self.health.alerts() != before.as_slice();
            self.take_held(unix_ms, changes, moved);
            return;
        }
        let kind = Kind::Clock { event };
        self.say(unix_ms, 0, kind.line());
        self.log(unix_ms, 0, Source::Engine, kind);
        self.take_held(unix_ms, changes, true);
    }

    /// Whether this engine can serve a clock at all: false when started with `--no-serve` or
    /// `--send-own-clock`, so that a pinned role, which it could not honour, is refused. Set
    /// before the engine starts; true by default.
    pub fn set_clock_servable(&mut self, servable: bool) {
        self.clock_servable = servable;
    }

    /// The clock role in force: the patch's, or automatic on an engine that serves no clock
    /// (a role kept in the file is then not honoured, and not reported as if it were).
    pub fn clock_pin(&self) -> ClockPin {
        if self.clock_servable {
            self.patch.clock_role
        } else {
            ClockPin::Auto
        }
    }

    /// The sound device the program was told to use, when it is not the one the patch names: it
    /// is saved, with a history line. Refused, changing nothing, when the patch cannot hold it
    /// or the save fails.
    pub fn set_device(&mut self, unix_ms: u64, device: Option<String>) -> Result<(), Refused> {
        if device == self.patch.device {
            return Ok(());
        }
        if let Some(d) = &device {
            check_text("device", d)?;
        }
        let mut copy = self.patch.clone();
        copy.device = device.clone();
        self.commit(unix_ms, copy)?;
        let line = match device {
            Some(d) => entry!(
                Info,
                Sound,
                "the sound device is now \"{}\", as the program was told; saved",
                line::sound_card(d)
            ),
            None => "the sound device is now the default output; saved".into(),
        };
        self.say(unix_ms, 0, line);
        Ok(())
    }

    /// The Label set over AES70 on one of the face's objects, if one was.
    pub fn object_label(&self, of: LabelOf) -> Option<&str> {
        self.labels.get(of)
    }

    /// Sets the Label of one of the face's objects (SetLabel, AES70-1-2024 8.3.2): kept in the
    /// labels file beside the patch file (in memory only with `--read-only`), with a history
    /// line. The label it already has changes nothing and says nothing. Refused, changing
    /// nothing, for text the patch could not hold, a pinned patch, or a write that fails.
    pub fn set_object_label(
        &mut self,
        unix_ms: u64,
        of: LabelOf,
        label: String,
    ) -> Result<(), Refused> {
        if self.labels.get(of) == Some(label.as_str()) {
            return Ok(());
        }
        check_text("label", &label)?;
        let mut copy = self.labels.clone();
        copy.set(of, label.clone());
        let kept = match self.store.store_mode() {
            Mode::Pinned => return Err(Refused::Pinned),
            Mode::ReadOnly => "kept in memory only (--read-only)",
            Mode::Normal => {
                labels::save(&self.labels_path, &copy)
                    .map_err(|e| Refused::NotSaved(e.to_string()))?;
                "saved"
            }
        };
        self.labels = copy;
        self.say(
            unix_ms,
            0,
            entry!(
                Info,
                Control,
                "the {} object's label is now \"{}\"; {}",
                of.key(),
                line::name(&label),
                kept
            ),
        );
        Ok(())
    }

    /// Names one output (`output` true) or input, counted from 1: the patch's `outputs` or
    /// `inputs` (the same fields, so no new patch version), saved, with a history line, and
    /// controllers told of the ports. The name it already has changes nothing and says nothing.
    /// Refused, changing nothing, for an empty name or text the patch cannot hold, a port the
    /// engine does not have, a pinned patch, or a save that fails.
    pub fn set_port_name(
        &mut self,
        unix_ms: u64,
        output: bool,
        index: u16,
        name: String,
    ) -> Result<(), Refused> {
        let kind = if output { "output" } else { "input" };
        fn slot(patch: &mut Patch, output: bool, index: u16) -> Option<&mut String> {
            let input = usize::from(index).checked_sub(1);
            match output {
                true => patch.output_name_mut(index),
                false => patch.inputs.get_mut(input?),
            }
        }
        let mut copy = self.patch.clone();
        let Some(slot) = slot(&mut copy, output, index) else {
            let unknown = if output {
                PatchError::UnknownOutput(index)
            } else {
                PatchError::UnknownSource(index)
            };
            return Err(unknown.into());
        };
        if *slot == name {
            return Ok(());
        }
        if name.trim().is_empty() {
            return Err(PatchError::EmptyText(kind).into());
        }
        check_text(kind, &name)?;
        let old = std::mem::replace(slot, name.clone());
        self.commit(unix_ms, copy)?;
        self.notices.push(Notice::Ports);
        self.say(
            unix_ms,
            0,
            entry!(
                Info,
                Control,
                "{} {} is now named \"{}\" (was \"{}\"); saved",
                kind,
                index,
                line::name(&name),
                line::name(&old)
            ),
        );
        Ok(())
    }

    /// The engine's sound card, as the program was told: `Some(kind)` a virtual card, whose
    /// outputs and inputs a person sets; None the hardware device (or none), whose are fixed.
    /// A patch that had no virtual card keeps as many outputs and inputs as it had named, or
    /// [`DEFAULT_CARD_PORTS`] when it had none (names "Out n", "In n" are given to the channels
    /// that have none); one that changes kind keeps its counts. Back to hardware, the card's
    /// counts go and every name is kept. The same choice again changes nothing. Saved, with a
    /// history line; refused in a pinned patch. A virtual card given settles the default send
    /// (made of its inputs, unless the patch has decided it); going back to the sound device
    /// switches every enabled send off, said, since it would then send the device's input.
    pub fn set_card(
        &mut self,
        now_ms: u64,
        unix_ms: u64,
        kind: Option<CardKind>,
    ) -> Result<(), Refused> {
        if self.patch.card.map(|c| c.kind) == kind {
            return Ok(());
        }
        let mut copy = self.patch.clone();
        copy.card = kind.map(|kind| match self.patch.card {
            Some(c) => Card { kind, ..c },
            None => {
                let count = |names: &[String]| match names.len() {
                    0 => DEFAULT_CARD_PORTS,
                    n => u16::try_from(n)
                        .unwrap_or(MAX_CARD_PORTS)
                        .min(MAX_CARD_PORTS),
                };
                Card {
                    kind,
                    outputs: count(&self.patch.outputs),
                    inputs: count(&self.patch.inputs),
                }
            }
        });
        if let Some(c) = copy.card {
            name_up_to(&mut copy.outputs, c.outputs, "Out");
            name_up_to(&mut copy.inputs, c.inputs, "In");
        }
        copy.version = copy.file_version();
        let announced = self.taken_groups();
        // The virtual card given settles the default send (a patch that has decided it keeps
        // its decision).
        let mut lines =
            settle_default_send(&mut copy, &self.send_name, true, &announced, self.random);
        // Back to the sound device, a send would carry its input (a laptop's microphone) with
        // nobody having asked: every enabled send is switched off, and a person switches on
        // what is to be sent.
        copy.sends_on_card = Some(copy.card.is_some());
        let mut switched_off = Vec::new();
        if self.patch.card.is_some() && copy.card.is_none() {
            for s in copy.sends.iter_mut().filter(|s| s.enabled) {
                s.enabled = false;
                switched_off.push(s.id);
                lines.push(entry!(
                    Warn,
                    Sound,
                    "send \"{}\" switched off: it would now send the sound device's input; switch it on to send that",
                    line::name(&s.name)
                ));
            }
        }
        let made = copy.sends.len() != self.patch.sends.len() || !switched_off.is_empty();
        self.commit(unix_ms, copy)?;
        self.notices.push(Notice::Ports);
        self.notices.push(Notice::Endpoints);
        let line = match self.patch.card {
            Some(c) => entry!(
                Info,
                Sound,
                "the sound card is now {}: {} outputs and {} inputs, set from the routing page or over AES70; saved",
                c.kind.words(),
                c.outputs,
                c.inputs
            ),
            None => "the sound card is now the hardware device: its outputs and inputs are fixed; saved"
                .into(),
        };
        self.say(unix_ms, 0, line);
        for line in lines {
            self.say(unix_ms, 0, line);
        }
        if made {
            let ids: Vec<u32> = self.patch.sends.iter().map(|s| s.id).collect();
            for id in ids {
                self.upsert_send(now_ms, unix_ms, id);
            }
            self.sends_changed();
        }
        Ok(())
    }

    /// The engine plays on the output the computer uses, beside its card: the Speakers, which get
    /// outputs of their own for good ([`SPEAKERS_BLOCK`]). `copied`: until now they played what
    /// the card's first two outputs did, so each route on those is made on them too, once, when
    /// they are first known: nobody loses sound. Nothing when they are known already.
    ///
    /// Asked by the engine at its start, not by a person: with a pinned patch it holds in memory.
    pub fn offer_speakers(&mut self, now_ms: u64, unix_ms: u64, copied: bool) {
        let known = &self.patch.known_outputs;
        if known.iter().any(|k| k.block == SPEAKERS_BLOCK) {
            return;
        }
        let speakers = KnownOutput {
            block: SPEAKERS_BLOCK,
            id: String::new(),
            name: "Speakers".to_string(),
            was: None,
            outputs: vec!["Speakers 1".to_string(), "Speakers 2".to_string()],
        };
        let first = speakers.first();
        if !self.room_for_speakers(speakers.outputs.len()) {
            return;
        }
        self.card_within_its_block(now_ms, unix_ms);
        let copied = copied && self.speakers.app_heard;
        let card = self.patch.active_outputs().len();
        self.patch.known_outputs.push(speakers);
        let mut changed = Vec::new();
        for s in self.patch.subscriptions.iter_mut().filter(|_| copied) {
            let channel = |output: u16| s.map.iter().find(|e| e.output == output);
            // A card of one output was heard on both sides.
            let right = if card == 1 { 1 } else { 2 };
            let copies = [(first, 1), (first + 1, right)].map(|(output, of)| {
                let entry = channel(of).filter(|_| usize::from(of) <= card)?;
                let channel = entry.channel;
                Some(MapEntry { output, channel })
            });
            let had = s.map.len();
            s.map.extend(copies.into_iter().flatten());
            if s.map.len() > had {
                changed.push(s.id);
            }
        }
        self.patch.version = self.patch.file_version();
        self.save_remembered(now_ms, unix_ms);
        self.notices.push(Notice::Ports);
        if !changed.is_empty() {
            self.notices.push(Notice::Endpoints);
            self.say(
                unix_ms,
                0,
                "the speakers have outputs of their own now: what plays on the card's outputs 1 and 2 was routed to Speakers 1 and 2 too, so it is heard as before",
            );
        }
        for id in changed {
            self.upsert(now_ms, unix_ms, id);
        }
        self.look_at_outputs(now_ms, unix_ms);
    }

    /// One more output (or input) on the virtual card, after the last; answers its number. An
    /// empty name gives it the name it had when it was removed, or "Out n" ("In n"). Routes on
    /// it that were kept while it was gone play (are sent) again, and are said. Refused on a
    /// hardware device (PortsFixed) and past [`MAX_CARD_PORTS`] (TooMany).
    pub fn add_port(
        &mut self,
        now_ms: u64,
        unix_ms: u64,
        output: bool,
        name: String,
    ) -> Result<u16, Refused> {
        let Some(card) = self.patch.card else {
            return Err(PatchError::PortsFixed.into());
        };
        let (kind, count) = if output {
            ("output", card.outputs)
        } else {
            ("input", card.inputs)
        };
        if count >= MAX_CARD_PORTS {
            return Err(PatchError::TooMany(usize::from(MAX_CARD_PORTS)).into());
        }
        if !name.is_empty() {
            if name.trim().is_empty() {
                return Err(PatchError::EmptyText(kind).into());
            }
            check_text(kind, &name)?;
        }
        let n = count + 1;
        let mut copy = self.patch.clone();
        let (names, prefix) = if output {
            (&mut copy.outputs, "Out")
        } else {
            (&mut copy.inputs, "In")
        };
        name_up_to(names, n, prefix);
        let slot = &mut names[usize::from(count)];
        if !name.is_empty() {
            *slot = name;
        }
        let named = slot.clone();
        let c = copy.card.as_mut().expect("checked above");
        if output {
            c.outputs = n;
        } else {
            c.inputs = n;
        }
        self.commit(unix_ms, copy)?;
        self.notices.push(Notice::Ports);
        self.notices.push(Notice::Endpoints);
        let line = entry!(
            Info,
            Control,
            "{} {} added (\"{}\"); saved",
            kind,
            n,
            line::name(&named)
        );
        self.say(unix_ms, 0, line);
        for (id, line) in self.routes_on(output, n, "is back") {
            self.say(unix_ms, id, line);
        }
        let _ = now_ms;
        Ok(n)
    }

    /// The virtual card's last output (or input) removed. A route on it is kept in the patch,
    /// missing (a subscription's channel there is not played; a send that takes it reads as
    /// taking an input beyond the device's), until the channel is added again; each is said.
    /// Refused on a hardware device (PortsFixed) and when there is none left (UnknownOutput 0).
    pub fn delete_port(&mut self, now_ms: u64, unix_ms: u64, output: bool) -> Result<(), Refused> {
        let Some(card) = self.patch.card else {
            return Err(PatchError::PortsFixed.into());
        };
        let (kind, count) = if output {
            ("output", card.outputs)
        } else {
            ("input", card.inputs)
        };
        if count == 0 {
            return Err(if output {
                PatchError::UnknownOutput(0)
            } else {
                PatchError::UnknownSource(0)
            }
            .into());
        }
        let mut copy = self.patch.clone();
        let c = copy.card.as_mut().expect("checked above");
        if output {
            c.outputs -= 1;
        } else {
            c.inputs -= 1;
        }
        self.commit(unix_ms, copy)?;
        self.notices.push(Notice::Ports);
        self.notices.push(Notice::Endpoints);
        self.say(
            unix_ms,
            0,
            entry!(Info, Control, "{} {} removed; saved", kind, count),
        );
        for (id, line) in self.routes_on(output, count, "is kept in the patch, missing") {
            self.say(unix_ms, id, line);
        }
        let _ = now_ms;
        Ok(())
    }

    /// A line for each route on output (or input) `n`: a subscription's channel played there,
    /// or a send that takes it.
    fn routes_on(&self, output: bool, n: u16, what: &'static str) -> Vec<(u32, Line)> {
        let mut lines = Vec::new();
        if output {
            for s in &self.patch.subscriptions {
                for m in s.map.iter().filter(|m| m.output == n) {
                    lines.push((
                        s.id,
                        entry!(
                            Info,
                            Control,
                            "\"{}\" channel {} on output {} {}",
                            line::name(&s.name),
                            m.channel,
                            n,
                            what
                        ),
                    ));
                }
            }
        } else {
            for s in self.patch.sends.iter().filter(|s| s.sources.contains(&n)) {
                lines.push((
                    s.id,
                    entry!(
                        Info,
                        Control,
                        "send \"{}\" takes input {}, which {}",
                        line::name(&s.name),
                        n,
                        what
                    ),
                ));
            }
        }
        lines
    }

    /// The names of the sound device's outputs, set once: only while the patch has none (a
    /// subscription's map counts them, so they are not changed under it). A patch made while
    /// there was no sound device takes the outputs of the first one opened. The same names again
    /// change nothing. Saved, with a history line; refused in a pinned patch, which is the
    /// file's alone.
    pub fn set_outputs(&mut self, unix_ms: u64, names: Vec<String>) -> Result<(), Refused> {
        if names != self.patch.outputs && !self.patch.outputs.is_empty() {
            return Err(PatchError::OutputsFixed.into());
        }
        // The names it already has are kept as they are, a longer one saved before too.
        if names == self.patch.outputs {
            return Ok(());
        }
        for n in &names {
            check_text("output", n)?;
        }
        // The numbers after its block are other sound outputs'.
        let mut names = names;
        names.truncate(usize::from(BLOCK_OUTPUTS));
        let count = names.len();
        let mut copy = self.patch.clone();
        copy.outputs = names;
        self.commit(unix_ms, copy)?;
        self.notices.push(Notice::Endpoints);
        self.say(
            unix_ms,
            0,
            entry!(Info, Sound, "the sound device has {} outputs; saved", count),
        );
        Ok(())
    }

    /// The names of the sound input device's inputs, set once: only while the patch has none (a
    /// send's sources count them, so they are not changed under it). The same names again
    /// change nothing. Saved, with a history line. In a store whose default send is not yet
    /// decided, this is the moment it is: made (from the name given at open) or, with no input
    /// at all, decided against, said once.
    pub fn set_inputs(
        &mut self,
        now_ms: u64,
        unix_ms: u64,
        names: Vec<String>,
    ) -> Result<(), Refused> {
        if names != self.patch.inputs && !self.patch.inputs.is_empty() {
            return Err(PatchError::InputsFixed.into());
        }
        // The names it already has are kept as they are, a longer one saved before too.
        if names != self.patch.inputs {
            for n in &names {
                check_text("input", n)?;
            }
        }
        let mut copy = self.patch.clone();
        let count = names.len();
        copy.inputs = names;
        let announced = self.taken_groups();
        let lines = settle_default_send(&mut copy, &self.send_name, true, &announced, self.random);
        if copy == self.patch {
            return Ok(());
        }
        let made = copy.sends.len() != self.patch.sends.len();
        let set = copy.inputs != self.patch.inputs;
        self.commit(unix_ms, copy)?;
        if set && count > 0 {
            self.say(
                unix_ms,
                0,
                entry!(
                    Info,
                    Sound,
                    "the sound input device has {} inputs; saved",
                    count
                ),
            );
        }
        for line in lines {
            self.say(unix_ms, 0, line);
        }
        if made {
            let ids: Vec<u32> = self.patch.sends.iter().map(|s| s.id).collect();
            for id in ids {
                self.upsert_send(now_ms, unix_ms, id);
            }
            self.sends_changed();
        }
        Ok(())
    }

    /// The sound input device the program was told to use, when it is not the one the patch
    /// names: saved, with a history line.
    pub fn set_input_device(&mut self, unix_ms: u64, d: Option<String>) -> Result<(), Refused> {
        if d == self.patch.input_device {
            return Ok(());
        }
        if let Some(d) = &d {
            check_text("input device", d)?;
        }
        let mut copy = self.patch.clone();
        copy.input_device = d.clone();
        self.commit(unix_ms, copy)?;
        let line = match d {
            Some(d) => entry!(
                Info,
                Sound,
                "the sound input device is now \"{}\", as the program was told; saved",
                line::sound_card(d)
            ),
            None => "the sound input device is now the default input; saved".into(),
        };
        self.say(unix_ms, 0, line);
        Ok(())
    }

    pub fn found(&mut self, now_ms: u64, unix_ms: u64, sighting: Sighting) {
        if self.line_resolver.is_some() {
            self.on_lines(now_ms, unix_ms, |r| r.found(now_ms, sighting.clone()));
        }
        let acts = self.resolver.found(now_ms, sighting);
        self.apply(now_ms, unix_ms, acts);
    }

    /// The stream discovery (SAP, RAVENNA) holds at `group`, and at `port` and from `source`
    /// where given (see `Resolver::sighted_at`).
    pub fn sighted_at(
        &self,
        group: std::net::Ipv4Addr,
        port: Option<u16>,
        source: Option<std::net::Ipv4Addr>,
    ) -> Option<anyway_stream_proto::sdp::StreamInfo> {
        self.resolver.sighted_at(group, port, source).cloned()
    }

    /// The announcement with this key (see Sighting) went.
    pub fn lost(&mut self, now_ms: u64, unix_ms: u64, key: &str) {
        self.on_lines(now_ms, unix_ms, |r| r.lost(now_ms, key));
        let acts = self.resolver.lost(now_ms, key);
        self.apply(now_ms, unix_ms, acts);
    }

    pub fn report(&mut self, now_ms: u64, unix_ms: u64, id: u32, report: Report) {
        if let Some(age) = report.packet_age_ms {
            if self.patch.get(id).is_some() {
                self.heard.insert(id, unix_ms.saturating_sub(age));
            }
        }
        self.audio.insert(id, report.audio_bytes);
        if report.change_waits && !self.line_sources.contains_key(&id) {
            self.change_waits.insert(id);
        } else {
            self.change_waits.remove(&id);
        }
        if self.line_sources.contains_key(&id) {
            self.line_source_report(id, &report);
            return self.on_lines(now_ms, unix_ms, |r| r.report(now_ms, id, report));
        }
        let acts = self.resolver.report(now_ms, id, report);
        self.apply(now_ms, unix_ms, acts);
    }

    /// What a subscription's session and player count now (give it before the pass's report):
    /// a dropout that ended is said. Of a Dante output block's source too, which has no player:
    /// what is played of it is what the lines put on the network.
    pub fn sample(&mut self, now_ms: u64, unix_ms: u64, id: u32, sample: &Sample) {
        if self.line_sources.contains_key(&id) {
            for line in self.dropouts.sample(now_ms, unix_ms, id, sample) {
                self.say(unix_ms, id, numbers(&line).at(Level::Warn));
            }
            return;
        }
        if self.patch.get(id).is_none() {
            return;
        }
        for line in self.dropouts.sample(now_ms, unix_ms, id, sample) {
            self.say(unix_ms, id, numbers(&line).at(Level::Warn));
        }
        self.health
            .margin(id, sample.margin_ms, sample.reach_frames, sample.rate);
    }

    /// A subscription's receive counts, since it last began receiving and since the start.
    pub fn counters(&self, id: u32) -> Option<Counters> {
        self.dropouts.counters(id)
    }

    /// Whether nothing of a subscription is played now though its packets arrive, as the
    /// history says it (see `dropouts::UNPLAYED_MS`).
    pub fn is_unplayed(&self, id: u32) -> bool {
        self.dropouts.is_unplayed(id)
    }

    /// The engine is stopping: what was learned and waits to be saved is, and each subscription's
    /// final counts are said.
    pub fn stopping(&mut self, now_ms: u64, unix_ms: u64) {
        if !self.remember_waiting.is_empty() {
            self.save_remembered(now_ms, unix_ms);
        }
        self.lines_stopping(now_ms, unix_ms);
        for (id, line) in self.dropouts.stop(now_ms, unix_ms) {
            self.say(unix_ms, id, numbers(&line));
        }
        self.log(unix_ms, 0, Source::Engine, Kind::EngineStopping);
    }

    pub fn tick(&mut self, now_ms: u64, unix_ms: u64) {
        self.on_lines(now_ms, unix_ms, |r| r.tick(now_ms));
        let acts = self.resolver.tick(now_ms);
        self.apply(now_ms, unix_ms, acts);
        // A stop the rate limit held back is said once its time is up.
        let (patch, sources) = (&self.patch, &self.line_sources);
        let name = |id: u32| {
            let own = patch.get(id).map(|s| &s.name);
            let its = own.or_else(|| sources.get(&id));
            its.map_or_else(|| format!("stream {id}"), String::clone)
        };
        for (id, line) in self.dropouts.tick(now_ms, unix_ms, &name) {
            // The engine's own line names the streams.
            let line = match id {
                0 => Line::from(line).of(Area::Stream),
                _ => numbers(&line),
            };
            self.say(unix_ms, id, line.at(Level::Warn));
        }
        let acts = self.sends.tick(now_ms);
        self.apply_sends(unix_ms, acts);
        self.look_at_outputs(now_ms, unix_ms);
        self.follow_lines(now_ms, unix_ms);
        self.health_tick(now_ms, unix_ms);
    }

    /// Takes a point of the health history when one is due, and says what the alerts did: a
    /// history line and an event each, and the Alerts notice.
    fn health_tick(&mut self, now_ms: u64, unix_ms: u64) {
        // The inputs are built only for a pass that takes a point (one a second).
        if !self.health.due(now_ms) {
            return;
        }
        self.look_at_checks(now_ms);
        let links: Vec<LinkInput> = self
            .patch
            .subscriptions
            .iter()
            .map(|s| {
                let state = self.states.get(&s.id);
                LinkInput {
                    id: s.id,
                    enabled: s.enabled,
                    fine: state.map_or(Fine::Missing, |st| st.fine),
                    flags: state.map(|st| st.flags).unwrap_or_default(),
                    explained: state.is_some_and(|st| {
                        use crate::resolve::Stranger::{Another, Left, Moved, NotIts};
                        matches!(
                            st.stranger,
                            Some(Moved(_) | Left(_) | Another(_) | NotIts(_))
                        )
                    }),
                    since_start: self
                        .dropouts
                        .counters(s.id)
                        .map(|c| c.since_start)
                        .unwrap_or_default(),
                }
            })
            .collect();
        let changes = self.health.tick(now_ms, unix_ms, &self.clock, &links);
        for change in changes {
            self.take_change(unix_ms, change);
        }
        // Who takes the most changes while others wait.
        if !self.no_room.is_empty() || !self.change_waits.is_empty() {
            self.say_not_running(unix_ms);
        }
    }

    /// Says what an alert did: a history line and an event, and the Alerts notice.
    fn take_change(&mut self, unix_ms: u64, change: Change) {
        match change {
            Change::Raised(a) => {
                let about = a.about();
                self.say(unix_ms, about, a.line("alert: "));
                let kind = Kind::AlertRaised { text: a.line("") };
                self.log(unix_ms, about, Source::Engine, kind);
                self.notices.push(Notice::Alerts);
            }
            Change::Cleared(a) => {
                let about = a.about();
                let line = a.line("alert cleared: ").at(Level::Info);
                self.say(unix_ms, about, line);
                let kind = Kind::AlertCleared { text: a.line("") };
                self.log(unix_ms, about, Source::Engine, kind);
                self.notices.push(Notice::Alerts);
            }
            Change::LeaderChanged { from, to } => {
                let kind = Kind::LeaderChanged {
                    from: from.map(|f| identity_text(&f)),
                    to: to.map(|t| identity_text(&t)).unwrap_or_default(),
                };
                self.say(unix_ms, 0, kind.line());
                self.log(unix_ms, 0, Source::Engine, kind);
                // A change while the alert is still raised changes its text.
                self.notices.push(Notice::Alerts);
            }
        }
    }

    /// Adds an event to the event log, with its notice.
    pub fn log(&mut self, unix_ms: u64, endpoint: u32, source: Source, kind: Kind) {
        let who = match source {
            Source::Aes70 => self.who.clone(),
            other => other.who(),
        };
        let seq = self.events.add_by(unix_ms, endpoint, source, who, kind);
        self.notices.push(Notice::Event(seq));
    }

    fn route(&mut self, unix_ms: u64, id: u32, source: Source, change: RouteChange, what: Named) {
        if let Some(held) = &mut self.held_back {
            held.any = true;
            return;
        }
        let kind = Kind::RouteChanged { change, what };
        self.history.log_only(id, kind.line());
        self.log(unix_ms, id, source, kind);
    }

    /// A subscription changed over AES70 (the only way the core is edited).
    fn route_sub(&mut self, unix_ms: u64, id: u32, change: RouteChange) {
        let what = subscription_words(self.patch.get(id).map_or("", |s| s.name.as_str()));
        self.route(unix_ms, id, Source::Aes70, change, what);
    }

    fn route_send(&mut self, unix_ms: u64, id: u32, change: RouteChange) {
        let what = send_words(self.patch.send(id).map_or("", |s| s.name.as_str()));
        self.route(unix_ms, id, Source::Aes70, change, what);
    }

    /// The clock's and the subscriptions' recent history, and the alerts raised.
    pub fn health(&self) -> &Health {
        &self.health
    }

    /// The event log.
    pub fn events(&self) -> &EventLog {
        &self.events
    }

    /// The send interface's link (see `LinkKind`).
    pub fn send_link(&mut self, now_ms: u64, unix_ms: u64, kind: LinkKind) {
        let acts = self.sends.link(now_ms, kind);
        self.apply_sends(unix_ms, acts);
    }

    /// What the clock service says of PTP.
    pub fn send_clock(&mut self, now_ms: u64, unix_ms: u64, ptp: PtpState) {
        let acts = self.sends.clock(now_ms, ptp);
        self.apply_sends(unix_ms, acts);
    }

    /// The time sends are timed by slewed or stepped.
    pub fn send_clock_changed(&mut self, now_ms: u64, unix_ms: u64, how: ClockChange) {
        let acts = self.sends.clock_changed(now_ms, how);
        self.apply_sends(unix_ms, acts);
    }

    /// The input device's inputs; None = no input device.
    pub fn send_source(&mut self, now_ms: u64, unix_ms: u64, channels: Option<usize>) {
        let acts = self.sends.source(now_ms, channels);
        self.apply_sends(unix_ms, acts);
    }

    /// The engine holds a send's open back for a moment (the clock's lock is lost and being
    /// waited for): the send waits Opening and does not fail as a stall.
    pub fn send_open_waits(&mut self, now_ms: u64, id: u32) {
        self.sends.open_waits(now_ms, id);
    }

    /// What the runner observed of an open send.
    pub fn send_report(&mut self, now_ms: u64, unix_ms: u64, id: u32, report: SendReport) {
        let acts = self.sends.report(now_ms, id, report);
        self.apply_sends(unix_ms, acts);
    }

    /// A stream announced on the network, as the browser sees it (a send's clash is found so).
    pub fn send_announced(&mut self, now_ms: u64, unix_ms: u64, a: Announced) {
        let acts = self.sends.announced(now_ms, a);
        self.apply_sends(unix_ms, acts);
    }

    /// Every stream of one announcement, under `key`: they replace what was held under it.
    pub fn send_announced_streams(
        &mut self,
        now_ms: u64,
        unix_ms: u64,
        key: &str,
        streams: Vec<Announced>,
    ) {
        let acts = self.sends.announced_streams(now_ms, key, streams);
        self.apply_sends(unix_ms, acts);
    }

    /// The groups of every stream announced on the network that the send machine holds.
    pub fn send_announced_groups(&self) -> std::collections::BTreeSet<std::net::Ipv4Addr> {
        self.sends.announced_groups()
    }

    /// The announcement under this key was withdrawn or timed out.
    pub fn send_withdrawn(&mut self, now_ms: u64, unix_ms: u64, key: &str) {
        let acts = self.sends.withdrawn(now_ms, key);
        self.apply_sends(unix_ms, acts);
    }

    /// The engine made the sound card again: every stream has its time to sound on it.
    pub fn card_made(&mut self, now_ms: u64) {
        self.dropouts.card_made(now_ms);
    }

    pub fn device(&mut self, now_ms: u64, unix_ms: u64, present: bool) {
        if present {
            self.card_made(now_ms);
        }
        let acts = self.resolver.device(now_ms, present);
        self.apply(now_ms, unix_ms, acts);
    }

    /// Discovery said a stream named `name` is not offered because it is over one of the receive
    /// library's limits; `why` is its own account of which. Said for the engine, and for each
    /// subscription of that name (names match exactly), so that a subscription that stays
    /// missing says why. It is not a sighting: nothing is joined, no state or count changes, and
    /// a later description of the stream within the limits is found as any other.
    pub fn left_out(&mut self, unix_ms: u64, name: &str, why: &str) {
        let line = |form| entry!(Warn, Discovery, "{}{}", form, line::other(why));
        self.say(unix_ms, 0, line(""));
        let ids: Vec<u32> = self
            .patch
            .subscriptions
            .iter()
            .filter(|s| s.name == name)
            .map(|s| s.id)
            .collect();
        for id in ids {
            self.say(unix_ms, id, line("not received: "));
        }
    }

    /// Says what `output` plays now, and what it played.
    pub(crate) fn say_output(&mut self, unix_ms: u64, output: u16, was: &Played, now: &Played) {
        let said = |p: &Played| match p {
            Some((name, channel)) => entry!(
                Info,
                Control,
                "\"{}\" channel {}",
                line::name(name),
                channel
            ),
            None => "nothing".into(),
        };
        let line = entry!(
            Info,
            Control,
            "output {} ({}): {}, was {}",
            output,
            line::name(self.patch.output_name(output).unwrap_or_default()),
            said(now),
            said(was)
        );
        if let Some(held) = &mut self.held_back {
            held.any = true;
            return;
        }
        self.say(unix_ms, 0, line);
    }

    /// A history line; 0 is the engine. One of a Dante output block, or of a line's source, whose
    /// IDs are the runner's and this core's alone, is the engine's and begins with the name.
    pub fn say(&mut self, unix_ms: u64, id: u32, line: impl Into<Line>) {
        let line: Line = line.into();
        let of = self.line_names.get(&id).map(|n| ("", n));
        let of =
            of.or_else(|| Some(("for the Dante output blocks, ", self.line_sources.get(&id)?)));
        if let Some((what, name)) = of {
            let line = entry!(Info, Stream, "{}{}: ", what, line::name(name)).then(line);
            let line = match line.area {
                // Nobody has filed it.
                Area::Engine => line.of(Area::Stream),
                _ => line,
            };
            return self.say(unix_ms, 0, line);
        }
        if let Some(held) = &mut self.held_back {
            held.lines.push((unix_ms, id, line));
            return;
        }
        if let Some(e) = self.history.add(unix_ms, id, line) {
            self.notices.push(Notice::History(e.seq));
        }
    }

    /// The Join, Leave and Refeed actions for the runner, oldest first.
    pub fn take_actions(&mut self) -> Vec<Action> {
        std::mem::take(&mut self.actions)
    }

    /// The send machine's Open, Close and Resync actions for the runner, oldest first.
    pub fn take_send_actions(&mut self) -> Vec<SendAction> {
        std::mem::take(&mut self.send_actions)
    }

    /// The streams of the announcement under `key` (all of them, as discovery found them):
    /// they replace what was held under it, for `streams_seen`.
    pub fn seen_announced(&mut self, unix_ms: u64, key: &str, streams: Vec<SeenStream>) {
        if self.seen.announced(key, streams) {
            self.seen_changed();
        }
        self.seen_full(unix_ms);
    }

    /// The announcement under `key` was withdrawn or timed out.
    pub fn seen_withdrawn(&mut self, unix_ms: u64, key: &str) {
        if self.seen.withdrawn(key) {
            self.seen_changed();
        }
        self.seen_full(unix_ms);
    }

    /// The streams seen changed, or the sends (a stream's own flag follows them): their
    /// generation rises now, and controllers are told at the next pass.
    fn seen_changed(&mut self) {
        self.seen_generation = self.seen_generation.wrapping_add(1);
        self.notices.push(Notice::StreamsSeen);
    }

    fn sends_changed(&mut self) {
        self.seen_generation = self.seen_generation.wrapping_add(1);
        self.notices.push(Notice::Sends);
    }

    /// The streams-seen alert stands while announcements are refused for want of room.
    /// The streams-seen alert stands while announcements wait for room, while some were
    /// refused that are not kept waiting, and while the SAP directory drops sessions.
    fn seen_full(&mut self, unix_ms: u64) {
        let (held, waiting, lost_some) = self.seen.counts();
        let mut parts = Vec::new();
        if waiting > 0 || lost_some {
            let more = if lost_some { "more than " } else { "" };
            parts.push(entry!(
                Warn,
                Stream,
                "{} announcements listed, the most; {}{} more heard and waiting",
                held,
                more,
                waiting
            ));
        }
        if self.sap.outstanding {
            parts.push(entry!(Warn, Stream, "the SAP directory is full ({} sessions) or dropped new sessions in the last {} s, so some SAP streams are not seen", SAP_MAX_SESSIONS, SAP_DROPS_OUTSTANDING_MS / 1000));
        }
        let on = !parts.is_empty();
        let (changes, moved) =
            self.health
                .hold(AlertKind::StreamsSeenFull, on, unix_ms, Line::joined(parts));
        self.take_held(unix_ms, changes, moved);
    }

    /// What the SAP directory says at each discovery poll: how many new sessions it has dropped
    /// since the start (it counts each repeat of one it cannot hold again) and how many it holds.
    /// Its drops are outstanding while it is full (`MAX_SESSIONS`) or the count rose in the last
    /// `SAP_DROPS_OUTSTANDING_MS`: a session dropped and still announcing repeats within that
    /// time (the directory's own expiry), and is dropped again or, with room, held. The
    /// directory names no session dropped, so this is all it can tell.
    pub fn sap_directory(&mut self, now_ms: u64, unix_ms: u64, dropped: u64, sessions: usize) {
        if dropped > self.sap.dropped {
            self.sap.rose_ms = Some(now_ms);
        }
        self.sap.dropped = dropped;
        self.sap.sessions = sessions;
        let recent = self
            .sap
            .rose_ms
            .is_some_and(|at| now_ms.saturating_sub(at) <= SAP_DROPS_OUTSTANDING_MS);
        let outstanding = sessions >= SAP_MAX_SESSIONS || recent;
        if outstanding != self.sap.outstanding {
            self.sap.outstanding = outstanding;
            self.seen_full(unix_ms);
        }
    }

    /// Every stream seen announced, in the order of name, host and destination, each with
    /// whether it is one of this engine's sends.
    pub fn streams_seen(&self) -> Vec<(SeenStream, bool)> {
        self.seen
            .list()
            .into_iter()
            .map(|s| (s.clone(), s.is_one_of(&self.patch.sends)))
            .collect()
    }

    /// One page of the streams seen, from `start`, at most `count`, and how many there are:
    /// only the page is copied, and none to count them.
    pub fn streams_seen_page(
        &self,
        start: usize,
        count: usize,
    ) -> (Vec<(SeenStream, bool)>, usize) {
        let total = self.seen.len();
        if count == 0 || start >= total {
            return (Vec::new(), total);
        }
        let page = self
            .seen
            .list()
            .into_iter()
            .skip(start)
            .take(count)
            .map(|s| (s.clone(), s.is_one_of(&self.patch.sends)))
            .collect();
        (page, total)
    }

    /// Whose packets a subscription's session takes, per path.
    #[cfg(test)]
    pub fn resolver_takes(&self, id: u32) -> [Option<Ipv4Addr>; 2] {
        self.resolver_of(id).takes(id)
    }

    /// The address its streams are sent from, once its identity is set: a stream of its own that
    /// it plays is known by its device ID, as another device's is, also at another address.
    pub fn set_own_address(&mut self, address: Ipv4Addr) {
        self.own_address = Some(address);
        let own = self.own_device().map(|(at, id)| (at, [id].into()));
        self.set_devices(own.collect());
    }

    fn set_devices(&mut self, devices: crate::network::Devices) {
        if let Some(r) = &mut self.line_resolver {
            r.set_devices(devices.clone());
        }
        self.resolver.set_devices(devices);
    }

    fn own_device(&self) -> impl Iterator<Item = (Ipv4Addr, String)> + use<> {
        let aid = self.identity.aid;
        let at = self
            .own_address
            .filter(|a| aid != [0; 16] && !a.is_unspecified());
        at.map(|a| (a, crate::network::device_id(&aid))).into_iter()
    }

    /// The other AES70 devices found by DNS-SD, as the browser says them now (in name order).
    /// The first [`crate::profile::Profile::engines`] are listed; while more are found, an alert says how
    /// many (at least, when the browser's table is full too).
    pub fn set_engines(&mut self, unix_ms: u64, mut engines: Vec<FoundEngine>) {
        let profile = self.patch.profile;
        let most = profile.engines();
        let found = engines.len();
        // Who is at each address, for the resolver's rules 21 to 24 (weighed at the next report).
        let mut devices = crate::network::devices_by_address(&engines);
        for (at, id) in self.own_device() {
            devices.entry(at).or_default().insert(id);
        }
        self.set_devices(devices);
        // Those that state this device's ID: the engine is never in its own list. Two systems
        // from one image, which only a person can tell from one another.
        let own = self.identity.aid;
        let twins: Vec<line::Marked<String>> = engines
            .iter()
            .filter(|e| own != [0; 16] && e.aid == own)
            .map(|e| match (e.address.as_str(), e.ws_url.as_str()) {
                ("", "") => line::name(e.name.clone()),
                ("", at) | (at, _) => line::name(format!("{} at {at}", e.name)),
            })
            .collect();
        engines.truncate(most);
        engines.iter_mut().for_each(|e| e.addresses.clear());
        if engines != self.engines {
            self.engines = engines;
            self.found_generation = self.found_generation.wrapping_add(1);
            self.notices.push(Notice::Engines);
        }
        let at_least = if found + 1 >= profile.engines_counted() {
            "at least "
        } else {
            ""
        };
        let detail = entry!(
            Warn,
            Discovery,
            "{}{} found, the first {} listed",
            at_least,
            found,
            most
        );
        let (changes, moved) =
            self.health
                .hold(AlertKind::DevicesFoundFull, found > most, unix_ms, detail);
        self.take_held(unix_ms, changes, moved);
        let more = twins.len().saturating_sub(crate::network::TWINS_SAID);
        let first = line::joined(&twins[..twins.len() - more], ", ");
        let detail = match more {
            0 => entry!(Warn, Discovery, "{}", first),
            more => entry!(Warn, Discovery, "{} and {} more", first, more),
        };
        let (changes, moved) =
            self.health
                .hold(AlertKind::SameDeviceId, !twins.is_empty(), unix_ms, detail);
        self.take_held(unix_ms, changes, moved);
    }

    /// What `Health::hold` did: an alert raised or cleared is said; a count that moved in one
    /// standing is told to controllers only.
    fn take_held(&mut self, unix_ms: u64, changes: Vec<Change>, moved: bool) {
        for change in changes {
            self.take_change(unix_ms, change);
        }
        if moved {
            self.notices.push(Notice::Alerts);
        }
    }

    pub fn engines(&self) -> &[FoundEngine] {
        &self.engines
    }

    /// What the Dante devices found say of themselves.
    pub fn set_dante_products(&mut self, products: &[crate::network::Product]) {
        self.dante_products = crate::network::product_lines(products);
    }

    /// As [`crate::network::product_lines`] writes it.
    pub fn dante_products(&self) -> &str {
        &self.dante_products
    }

    /// The engine's own page, said once its web listener is bound; empty for none.
    pub fn set_web_url(&mut self, url: String) {
        self.web_url = url;
    }

    pub fn web_url(&self) -> &str {
        &self.web_url
    }

    /// Where the engine serves its metrics (`--metrics`), `http://a.b.c.d:port/metrics`, for
    /// AnywayEngine's MetricsURL; empty when it serves none.
    pub fn set_metrics_url(&mut self, url: String) {
        self.metrics_url = url;
    }

    /// What the sound devices opened directly count.
    pub fn card(&self) -> crate::metrics::CardCounts {
        self.card
    }

    /// The sound devices' interruptions since the engine started.
    pub fn card_counts(&mut self, counts: crate::metrics::CardCounts) {
        self.card = counts;
    }

    /// The engine's metrics URL, empty when it serves none.
    pub fn metrics_url(&self) -> &str {
        &self.metrics_url
    }

    /// The TCP port the engine's OCP.1 listener is bound to, said once it is bound (again at
    /// each start of the server); 0 before. For the control network object (OcaControlNetwork).
    pub fn set_control_port(&mut self, port: u16) {
        self.control_network.port = port;
    }

    /// The DNS-SD instance name the engine is announced under now, a conflict rename included;
    /// None while it is not announced (`--no-announce`, `--discovery sap`, the server stopped):
    /// the control network object then answers the name the engine's name gives.
    pub fn set_control_service_name(&mut self, name: Option<String>) {
        self.control_network.service_name = name;
    }

    /// The interface the engine's listeners are bound to, as the program reads it from the
    /// system (it serves one; none when it cannot be read).
    pub fn set_control_interfaces(
        &mut self,
        interfaces: Vec<anyway_control_face::SystemInterface>,
    ) {
        self.looked.cable();
        self.control_network.interfaces = interfaces;
    }

    /// How the engine is controlled, as last told (see the three setters above).
    pub fn control_network(&self) -> &anyway_control_face::ControlNetworkFacts {
        &self.control_network
    }

    /// The engine's PTP clock as read now; controllers are told when it changes in more than
    /// the offset's and the jitter's values.
    pub fn set_clock(&mut self, clock: ClockState) {
        if clock.changed_from(&self.clock) {
            self.notices.push(Notice::Clock);
        }
        self.clock = clock;
        self.looked.clock();
    }

    pub fn clock(&self) -> &ClockState {
        &self.clock
    }

    /// The steps the step guard holds now, by PTP domain, read from every running clock (F66):
    /// a StepHeld alert for each, and `anyway_route_ptp_step_held_seconds{domain}`.
    /// An accept a controller gave (see accept_step) waits while its clock still holds that
    /// step, and goes once it does not; controllers are told when the step they read as held
    /// (see step_held) changes.
    pub fn set_steps_held(&mut self, unix_ms: u64, held: &[(u8, i64)]) {
        let read = self.step_held();
        self.steps_held = held.to_vec();
        // What a controller reads stays as first read while the clock's own figure (how far
        // the leader's time is from the time kept, which creeps with the two rates) stays
        // within STEP_SAME_NS of it, so that the step read is still the step held when it is
        // accepted; a figure further off is another step, read anew.
        self.steps_shown
            .retain(|(d, shown)| held.iter().any(|(h, by)| h == d && same_step(*shown, *by)));
        for (domain, by_ns) in held {
            if !self.steps_shown.iter().any(|(d, _)| d == domain) {
                self.steps_shown.push((*domain, *by_ns));
            }
        }
        let shown = &self.steps_shown;
        self.step_accepts.retain(|a| shown.contains(a));
        if self.step_held() != read {
            self.notices.push(Notice::ClockGuards);
        }
        let before = self.health.alerts().to_vec();
        let changes = self.health.steps_held(unix_ms, held);
        let moved = !changes.is_empty() || self.health.alerts() != before.as_slice();
        self.take_held(unix_ms, changes, moved);
    }

    /// The steps held now, by domain, as the clocks last gave them (see set_steps_held).
    pub fn steps_held(&self) -> &[(u8, i64)] {
        &self.steps_held
    }

    /// The held step of one domain as a controller reads it, when it is not yet accepted: the
    /// engine's own domain's first, else the lowest domain's.
    fn step_waiting(&self) -> Option<(u8, i64)> {
        let own = self.clock.domain;
        let mut waiting = self
            .steps_shown
            .iter()
            .filter(|s| !self.step_accepts.contains(s));
        let mut least: Option<(u8, i64)> = None;
        for &(domain, by_ns) in &mut waiting {
            if domain == own {
                return Some((domain, by_ns));
            }
            if least.is_none_or(|(d, _)| domain < d) {
                least = Some((domain, by_ns));
            }
        }
        least
    }

    /// The held step a controller reads (AnywayEngine's HeldStep holds one): the engine's own
    /// domain's first, else the lowest domain's, leaving out a step already accepted that the
    /// engine has yet to give its clock. The figure is the one first read for that step (see
    /// set_steps_held). None when none is held (or the guard is off).
    pub fn step_held(&self) -> Option<i64> {
        self.step_waiting().map(|(_, by_ns)| by_ns)
    }

    /// Accepts the held step a controller read (AnywayEngine's AcceptHeldStep, Administer;
    /// F66): `by_ns` must be the one [`Core::step_held`] gives now, else false and nothing
    /// changes. The accept is kept for the engine, which gives it to the clock at its next pass
    /// ([`Core::step_accepts`]): that clock then follows the leader's time, as a step, which
    /// moves the time of everything timed by it. Said in the history with who accepted it.
    /// Ok(false) for another figure, or none held. **A pinned engine refuses** (`Pinned`):
    /// until secure control (F4) every session of the subnet may administer, and on an engine
    /// someone pinned a held step is released only at the machine (a restart), as it was
    /// before there was an accept.
    pub fn accept_step(&mut self, unix_ms: u64, by_ns: i64) -> Result<bool, Refused> {
        if self.store.store_mode() == Mode::Pinned {
            return Err(Refused::Pinned);
        }
        let Some((domain, held)) = self.step_waiting() else {
            return Ok(false);
        };
        if held != by_ns {
            return Ok(false);
        }
        self.step_accepts.push((domain, by_ns));
        self.say(
            unix_ms,
            0,
            entry!(
                Warn,
                Clock,
                "PTP step held accepted: by {:.1} ms, domain {}; the clock follows the leader's time from now on",
                by_ns as f64 / 1e6,
                domain
            ),
        );
        self.notices.push(Notice::ClockGuards);
        Ok(true)
    }

    /// The accepted steps the engine has yet to give its clocks, by domain (see accept_step).
    pub fn step_accepts(&self) -> &[(u8, i64)] {
        &self.step_accepts
    }

    /// The trusted-leader list (F61; ER 1009 5.2): the only grandmasters the engine's clocks
    /// follow, each as `00-1D-C1-FF-FE-12-34-56`; None while the list is off (the default),
    /// and the best clock heard leads. The engine's own clock always counts as listed.
    pub fn trusted_leaders(&self) -> Option<&[String]> {
        self.guards.trusted_leaders.as_deref()
    }

    /// Rises each time the trusted-leader list changes: the engine gives the list to its
    /// clocks when this has moved.
    pub fn clock_guards_generation(&self) -> u64 {
        self.guards_generation
    }

    /// Sets the trusted-leader list (AnywayEngine's SetTrustedLeaders, Administer), or turns it
    /// off with None: kept in the guards file beside the patch file (in memory only with
    /// `--read-only`), so that it is in force at the next start, with a history line that names
    /// the clocks; controllers are told, and the engine gives it to its clocks at its next
    /// pass. Each identity is kept once, in upper case. The list it already has changes
    /// nothing. Refused, changing nothing, for text that is no clock identity or more than 64
    /// clocks, a pinned patch, or a write that fails.
    pub fn set_trusted_leaders(
        &mut self,
        unix_ms: u64,
        list: Option<Vec<String>>,
    ) -> Result<(), Refused> {
        let list = match list {
            Some(l) => Some(guards::checked(&l).map_err(Refused::BadLeaders)?),
            None => None,
        };
        if list == self.guards.trusted_leaders {
            return Ok(());
        }
        let copy = Guards {
            trusted_leaders: list,
        };
        let kept = match self.store.store_mode() {
            Mode::Pinned => return Err(Refused::Pinned),
            Mode::ReadOnly => "kept in memory only (--read-only)",
            Mode::Normal => {
                guards::save(&self.guards_path, &copy)
                    .map_err(|e| Refused::NotSaved(e.to_string()))?;
                "saved"
            }
        };
        let line = match &copy.trusted_leaders {
            Some(list) => entry!(Info, Clock, "{}; {}", trusted_words(list), kept),
            None => entry!(
                Info,
                Clock,
                "trusted PTP leaders: off, the best clock heard leads; {}",
                kept
            ),
        };
        self.guards = copy;
        self.guards_generation += 1;
        self.say(unix_ms, 0, line);
        self.notices.push(Notice::ClockGuards);
        Ok(())
    }

    /// The grandmasters the trusted-leader list refused in the last minute, as the engine reads
    /// them from its clocks (Anyway Stream's `ClockStatus::refused_grandmasters`): the
    /// LeaderRefused alert stands while there is one, and names them.
    pub fn set_leaders_refused(&mut self, unix_ms: u64, refused: &[String]) {
        if refused == self.leaders_refused.as_slice() {
            return;
        }
        self.leaders_refused = refused.to_vec();
        let changes = self.health.leaders_refused(unix_ms, refused);
        self.take_held(unix_ms, changes, true);
    }

    /// What the received audio of all streams takes now, in bytes, as the engine read it.
    pub fn set_audio_held(&mut self, bytes: u64) {
        self.audio_held = bytes;
    }

    /// The most it may take: the patch's streams, and those of the Dante output blocks this engine
    /// sends.
    pub fn audio_limit(&self) -> u64 {
        let profile = self.patch.profile;
        let lines = self.sends_lines().then(|| profile.line_audio_bytes());
        profile.audio_bytes() + lines.unwrap_or(0)
    }

    pub fn audio_held(&self) -> u64 {
        self.audio_held
    }

    /// How many streams are seen announced.
    pub fn streams_seen_count(&self) -> usize {
        self.seen.len()
    }

    /// What the engine's PTP clock received, as read now; None while no clock runs. The alerts
    /// read from it ([`Health::ptp`]: excess traffic) are raised or cleared here.
    pub fn set_ptp_counts(
        &mut self,
        now_ms: u64,
        unix_ms: u64,
        counts: Option<crate::network::PtpCounts>,
    ) {
        self.ptp_counts = counts;
        self.looked.ptp(now_ms, counts.as_ref());
        let before = self.health.alerts().to_vec();
        let changes = self.health.ptp(now_ms, unix_ms, counts.as_ref());
        // A standing alert that says something new is news too.
        let moved = !changes.is_empty() || self.health.alerts() != before.as_slice();
        self.take_held(unix_ms, changes, moved);
    }

    pub fn ptp_counts(&self) -> Option<&crate::network::PtpCounts> {
        self.ptp_counts.as_ref()
    }

    /// Whether notices are waiting, without taking them.
    pub fn has_notices(&self) -> bool {
        !self.notices.is_empty()
    }

    pub fn take_notices(&mut self) -> Vec<Notice> {
        std::mem::take(&mut self.notices)
    }

    /// Runs `edit` as made by `who` (a session's, from the face): its history lines and events
    /// carry it. The engine's own changes are made by the engine.
    pub fn made_by<T>(&mut self, who: FaceSource, edit: impl FnOnce(&mut Core) -> T) -> T {
        /// Ends the edit, also one that panics: the core is used on, and must not go on in the
        /// name of a controller, nor with its lines held back.
        struct Made<'a>(&'a mut Core);
        impl Drop for Made<'_> {
            fn drop(&mut self) {
                self.0.who = FaceSource::device();
                self.0.history.set_source(FaceSource::device());
                if std::thread::panicking() {
                    self.0.held_back = None;
                }
            }
        }
        self.who = who.clone();
        self.history.set_source(who);
        let made = Made(self);
        edit(&mut *made.0)
    }

    /// As [`Core::made_by`], with its lines in the history and the event log only if `told`:
    /// else what it says of what it changed is held back. What comes up meanwhile and is not of
    /// its making (another stream failing, the patch file saved again) is said all the same, by
    /// the engine. Also whether it had any to say.
    pub fn made_by_telling<T>(
        &mut self,
        who: FaceSource,
        told: bool,
        edit: impl FnOnce(&mut Core) -> T,
    ) -> (T, bool) {
        if told {
            let before = (self.history.last_seq(), self.events.last_seq());
            let out = self.made_by(who, edit);
            let says = before != (self.history.last_seq(), self.events.last_seq());
            return (out, says);
        }
        let (subs, sends) = (self.patch.subscriptions.clone(), self.patch.sends.clone());
        self.held_back = Some(HeldBack::default());
        let out = self.made_by(who, edit);
        let held = self.held_back.take().unwrap_or_default();
        let mut any = held.any;
        for (unix_ms, id, line) in held.lines {
            let sub = |all: &[Subscription]| all.iter().find(|s| s.id == id).cloned();
            let send = |all: &[SendStream]| all.iter().find(|s| s.id == id).cloned();
            let own = held.own.contains(&id)
                || sub(&subs) != sub(&self.patch.subscriptions)
                || send(&sends) != send(&self.patch.sends);
            any |= own;
            if !own {
                self.say(unix_ms, id, line);
            }
        }
        (out, any)
    }

    /// The device states as the face reads them, in code order.
    pub fn face_device_states(&self) -> &[FaceDeviceState] {
        &self.face_states
    }

    /// Sets the device's ID and capability bits (the program reads the ID from its state
    /// directory).
    pub fn set_identity(&mut self, identity: Identity) {
        self.identity = identity;
    }

    /// Which run of the program this is ([`crate::ident::instance`]), for GetInstance; until it
    /// is set, that answers NotImplemented.
    pub fn set_instance(&mut self, instance: [u8; 16]) {
        self.instance = Some(instance);
    }

    pub fn instance(&self) -> Option<[u8; 16]> {
        self.instance
    }

    pub fn identity(&self) -> Identity {
        self.identity
    }

    /// Whether another PTP program (ptp4l, say) runs on this computer beside the engine's clock.
    pub fn another_ptp(&mut self, unix_ms: u64, runs: bool) {
        let said = runs.then(Said::another_ptp);
        let (changes, moved) = self
            .health
            .hold_said(AlertKind::AnotherPtp, 0, unix_ms, said);
        self.take_held(unix_ms, changes, moved);
    }

    /// The engine was ended so often for a sound that stands still that it is ended for it no
    /// more (alert 32), until that has gone well for a while.
    pub fn sound_given_up(&mut self, unix_ms: u64, given_up: bool) {
        let what = "the engine was ended for it 3 times, which did not help; it goes on without that. Look at the sound device, or at what keeps this computer busy";
        let (changes, moved) =
            self.health
                .hold(AlertKind::SoundGivenUp, given_up, unix_ms, what.into());
        self.take_held(unix_ms, changes, moved);
    }

    /// What the NMOS System API read at start (IS-09) says that a person should know: another
    /// system than the last time, another PTP domain, heartbeats very far apart. Told by an
    /// alert each, which stands until the engine stops; nothing a person set is changed for it.
    pub fn nmos_system(
        &mut self,
        unix_ms: u64,
        other: Option<String>,
        domain: Option<String>,
        slow: Option<String>,
    ) {
        for (kind, detail) in [
            (AlertKind::OtherSystem, other),
            (AlertKind::SystemDomain, domain),
            (AlertKind::SlowHeartbeat, slow),
        ] {
            let on = detail.is_some();
            let (changes, moved) =
                self.health
                    .hold(kind, on, unix_ms, detail.unwrap_or_default().into());
            self.take_held(unix_ms, changes, moved);
        }
    }

    /// What the NMOS registry refuses of the engine now, in words; None when it refuses nothing.
    /// The alert stands while it does.
    pub fn nmos_refused(&mut self, unix_ms: u64, what: Option<String>) {
        let on = what.is_some();
        let what = what.unwrap_or_default().into();
        let (changes, moved) = self
            .health
            .hold(AlertKind::RegistryRefuses, on, unix_ms, what);
        self.take_held(unix_ms, changes, moved);
    }

    /// Why the device core's TXT keys announced are not this engine's (refused, or a record
    /// the announcer could not write), or None when they are: alert 14 stands while they are not.
    pub fn keys_refused(&mut self, unix_ms: u64, why: Option<String>) {
        let on = why.is_some();
        let (changes, moved) = self.health.hold(
            AlertKind::KeysNotAnnounced,
            on,
            unix_ms,
            why.unwrap_or_default().into(),
        );
        self.take_held(unix_ms, changes, moved);
    }

    /// The device core's state bits (GetDeviceInfo, TXT `st=`): a pinned engine refuses every
    /// change (Locked), whoever asks, so it reads as locked (bit 1); while the patch file was
    /// read from its previous copy, or could not be read and the engine runs on an empty patch
    /// (the PatchRecovered or PatchUnreadable alert stands), the store fell back (bit 3). No
    /// other is set.
    pub fn state_bits(&self) -> u32 {
        use anyway_control_face::numbers::st;
        let mut bits = 0;
        if self.store_mode() == Mode::Pinned {
            bits |= 1 << st::LOCKED;
        }
        if self.health.alerts().iter().any(|a| {
            matches!(
                a.kind,
                AlertKind::PatchRecovered | AlertKind::PatchUnreadable
            )
        }) {
            bits |= 1 << st::STORE_FELL_BACK;
        }
        bits
    }

    /// When the core was opened (now_ms).
    pub fn opened_ms(&self) -> u64 {
        self.opened_ms
    }

    /// The generations of the streams seen and of the devices found (see `take_notices`).
    pub fn generations(&self) -> (u32, u32) {
        (self.seen_generation, self.found_generation)
    }
}

/// The text a device state is shown with.
pub fn device_state_text(d: DeviceState) -> &'static str {
    match d {
        DeviceState::NeedsWiredNetwork => "needs a wired network",
        DeviceState::NoInputDevice => "no input device",
    }
}

fn face_states(states: &[DeviceState]) -> Vec<FaceDeviceState> {
    states
        .iter()
        .map(|&d| FaceDeviceState {
            code: d.code(),
            text: device_state_text(d).to_string(),
        })
        .collect()
}

/// A subscription as an event names it.
fn subscription_words(name: &str) -> Named {
    Named {
        is: "subscription",
        name: name.to_string(),
    }
}

/// What is counted of one stream's dropouts: numbers and words of ours.
fn numbers(line: &str) -> Line {
    Line::ours(line).of(Area::Stream)
}

/// A send as a line names it.
fn send_line(name: &str) -> Line {
    entry!(Info, Stream, "send \"{}\"", line::name(name))
}

/// A send as an event names it.
fn send_words(name: &str) -> Named {
    Named {
        is: "send",
        name: name.to_string(),
    }
}

/// The computer's name as a send's name: no control characters, at most MAX_TEXT bytes.
fn clean_send_name(name: &str) -> String {
    let clean: String = name.chars().filter(|c| !c.is_control()).collect();
    cut_text(&clean).to_string()
}

/// Settles the default send of a patch that has not decided it (its group not one in `announced`,
/// which is empty at open: nothing has been heard yet) (see
/// `Patch::default_send_decided`): with inputs known and none, decides against it (said); with
/// inputs and a name, makes it (inputs 1 and 2, or 1 alone) unless the patch already holds a
/// send, in which case it only decides, saying nothing; otherwise waits. Returns the history
/// lines. A patch that is decided is left as it is, for good.
/// Names the channels up to `n` that have no name: "<prefix> k".
fn name_up_to(names: &mut Vec<String>, n: u16, prefix: &str) {
    while names.len() < usize::from(n) {
        names.push(format!("{prefix} {}", names.len() + 1));
    }
}

/// A patch read with no card whose sends were not last checked without one (`sends_on_card`
/// not `Some(false)`: a file from an earlier release, or one whose card went outside the engine)
/// has every enabled send switched off; the check is recorded. Returns the history lines.
fn check_sends_against_card(p: &mut Patch) -> Vec<Line> {
    let mut lines = Vec::new();
    let card = p.card.is_some();
    if !card && p.sends_on_card != Some(false) {
        for s in p.sends.iter_mut().filter(|s| s.enabled) {
            s.enabled = false;
            lines.push(entry!(
                Warn,
                Sound,
                "send \"{}\" switched off: with no virtual card it would send the sound device's input (a microphone, say), which nobody switched on; switch it on to send that",
                line::name(&s.name)
            ));
        }
    }
    p.sends_on_card = Some(card);
    lines
}

fn settle_default_send(
    p: &mut Patch,
    name: &str,
    inputs_known: bool,
    announced: &BTreeSet<Ipv4Addr>,
    random: fn() -> u32,
) -> Vec<Line> {
    if p.default_send_decided || !inputs_known {
        return Vec::new();
    }
    if !p.sends.is_empty() {
        // A person made a send first: the endpoint is on air already.
        p.default_send_decided = true;
        return Vec::new();
    }
    // Only a virtual card's inputs are sent unasked (what programs play to it; a null card's
    // silence), never a sound device's input: on a laptop that is its microphone, the room put
    // on the network. Left undecided, so that a virtual card given at a later start makes it.
    if p.card.is_none() {
        return Vec::new();
    }
    if p.inputs.is_empty() {
        p.default_send_decided = true;
        return vec!["the virtual card has no input, so there is no send".into()];
    }
    if name.is_empty() {
        return Vec::new();
    }
    let sources: Vec<u16> = (1..=p.inputs.len().min(2) as u16).collect();
    let send = make_send(
        p,
        NewSend {
            name: name.to_string(),
            sources,
            enabled: true,
        },
        announced,
        &mut || random(),
    );
    let line = entry!(
        Info,
        Sound,
        "made the default send \"{}\" of inputs [{}] to {}:{}",
        line::name(&send.name),
        line::joined(&send.sources, ", "),
        send.group,
        send.port
    );
    // With no send, the send limit and a name clash cannot arise, and the name is clean and
    // not empty; only an id counter at its top could refuse, which no file or edit reaches in
    // practice. If it happens the store stays undecided, so a later start can try again.
    match p.add_send(send) {
        Ok(()) => {
            p.default_send_decided = true;
            vec![line]
        }
        Err(e) => vec![entry!(
            Error,
            Sound,
            "the default send could not be made: {}",
            line::other(e)
        )],
    }
}

/// A save that takes longer is told in the log: the disk is slow, and whoever changed something
/// waited.
const SLOW_SAVE_MS: u64 = 250;

/// Where a group pick starts: random.
fn pick_start() -> u32 {
    random_u64() as u32
}

/// A send made from what a controller gave: the next id, and a uid, session id and group no
/// other send has; the group is not one in `announced` either (see `Patch::pick_group`).
fn make_send(
    patch: &Patch,
    s: NewSend,
    announced: &BTreeSet<Ipv4Addr>,
    random: &mut dyn FnMut() -> u32,
) -> SendStream {
    let taken: Vec<u64> = patch.sends.iter().map(|o| o.session_id).collect();
    SendStream {
        id: patch.next_id(),
        uid: new_uid(),
        session_id: new_session_id(&taken),
        name: s.name,
        enabled: s.enabled,
        group: patch.pick_group(announced, random),
        port: SEND_PORT,
        sources: s.sources,
        format: Format::default(),
    }
}

/// Why a subscription is silent though somebody sends to its address, or has it (the resolver's
/// rules 20 and 21). What a person can do about it ends the text.
fn not_played(name: &str, state: &State) -> Option<Line> {
    use crate::health::{SAME_BY_ID, SAME_BY_SESSION, SAME_DEVICE};
    use crate::resolve::{Renamed, Stranger};
    let name = &line::name(name);
    if let Some(other) = &state.taken {
        let other = line::name(other);
        return Some(match state.untold {
            true => {
                let text = entry!(Error, Stream, "{} fell silent, and its address was {}'s before: which of them sends there now cannot be told", name, other);
                match state.again {
                    true => entry!(Error, Stream, "{}. {}", text, ROUTE_AGAIN),
                    false => entry!(Error, Stream, "{}: not played", text),
                }
            }
            false => {
                let gone = entry!(
                    Error,
                    Stream,
                    "{} is gone; its address is now used by {}",
                    name,
                    other
                );
                let same = match state.renamed {
                    None => return Some(gone),
                    Some(Renamed::SameDevice) => SAME_BY_ID,
                    Some(Renamed::SameSession) => SAME_BY_SESSION,
                    Some(Renamed::Unknown) => "",
                };
                entry!(Error, Stream, "{}{}. {}", gone, same, SAME_DEVICE)
            }
        });
    }
    if let Some((group, port)) = state.announced_at {
        return Some(entry!(Error, Stream, "{} is announced at {}:{} now, and nothing is received at the address it was set to. {}", name, group, port, ROUTE_AGAIN));
    }
    Some(match state.stranger.as_ref()? {
        Stranger::NotYet(a) => entry!(Error, Stream, "{} sends to {}'s address, and nothing says yet that it is {}: not played yet. It plays by itself once it has sent for {} s, unless another name is announced there. {}", a, name, name, crate::resolve::NEWCOMER_MS / 1000, ROUTE_AGAIN),
        Stranger::Moved(a) => entry!(Error, Stream, "{} is announced from another address, {}, which sends, and nothing tells whether it is the same device (its address may have changed): not played. {}", name, a, ROUTE_AGAIN),
        Stranger::Left(a) => entry!(Error, Stream, "{} sends to {}'s address, but the device that sent {} is found at another address: not played. {}", a, name, name, ROUTE_AGAIN),
        Stranger::NotIts(a) => entry!(Error, Stream, "{} sends to {}'s addresses, but it is not the one that sent {}: not played. {}", a, name, name, ROUTE_AGAIN),
        Stranger::Another(a) => entry!(Error, Stream, "{} sends to {}'s address, but it is another device than the one that sent {}: not played. {}", a, name, name, ROUTE_AGAIN),
        Stranger::Elsewhere(a) => entry!(Error, Stream, "{} sends to {}'s address, and nothing says that it is {}: not played", a, name, name),
        Stranger::Several(a) => entry!(Error, Stream, "{} and others send to {}'s address, and nothing tells which of them is {}: none is played", a, name, name),
        Stranger::Before(other) => entry!(Error, Stream, "{}'s address was {}'s before: which of them sends there now cannot be told: not played", name, line::name(other)),
        Stranger::Contested(other) => entry!(Error, Stream, "{} and {} are both announced at one address, and nothing tells which of them sends: not played", name, line::name(other)),
    })
}

mod checks;
pub mod delay;
pub mod identify;
mod join;
pub mod outputs;
pub mod place;
mod send_at;
pub mod takes;
mod versions;
pub use send_at::AddressTaken;
#[cfg(test)]
mod tests;

/// Who a session is and where from, for people (`anonymous from 192.0.2.7:50000`), when it is
/// a controller on another host; None for the engine itself, the patch file, and a session on
/// this machine (a loopback peer, the local way in, or no peer: inside this process).
/// How far a held step's figure may creep from the one a controller read and still be that
/// step: 1 ms (two clocks 100 ppm apart creep that far in 10 s).
pub const STEP_SAME_NS: i64 = 1_000_000;

/// Whether a held step that reads `now_ns` is still the step first read as `shown_ns`.
pub fn same_step(shown_ns: i64, now_ns: i64) -> bool {
    shown_ns.abs_diff(now_ns) <= STEP_SAME_NS.unsigned_abs()
}

/// The trusted-leader list in words, for the history.
fn trusted_words(list: &[String]) -> Line {
    if list.is_empty() {
        "trusted PTP leaders: on with no clock listed, only this engine's own clock may lead".into()
    } else {
        let list = list.iter().map(line::id);
        entry!(
            Info,
            Clock,
            "trusted PTP leaders: only {} may lead (and this engine's own clock)",
            line::joined(list, ", ")
        )
    }
}

fn remote_session(who: &FaceSource) -> Option<Line> {
    use anyway_control_face::numbers::{source_kind, via};
    if who.kind == source_kind::DEVICE || who.via == via::LOCAL {
        return None;
    }
    // No peer: a session inside this process (a transport always gives its peer).
    let peer: std::net::SocketAddr = who.peer.parse().ok()?;
    if peer.ip().to_canonical().is_loopback() {
        return None;
    }
    let name = if !who.name.is_empty() {
        entry!(Warn, Control, "{}", line::person(&who.name))
    } else if !who.principal.is_empty() {
        entry!(Warn, Control, "principal {}", line::person(&who.principal))
    } else {
        match who.kind {
            source_kind::ANONYMOUS => "anonymous".into(),
            source_kind::LOCAL => "a local user".into(),
            source_kind::ENGINE => "an engine".into(),
            _ => "a session".into(),
        }
    };
    Some(entry!(Warn, Control, "{} from {}", name, peer))
}

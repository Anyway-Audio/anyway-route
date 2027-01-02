// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

//! The one core of the Anyway apps ([`anyway_route_app`]) for Swift through UniFFI
//! (aes-coordination `notes/mobile/2026-12-20-ios-core-api.md`). Nothing is decided here: each
//! record is the core's, declared again only for UniFFI (`uniffi::remote`), which the compiler
//! holds to the original field for field, and each call is handed on as it is.

uniffi::setup_scaffolding!();

use anyway_route_app::report::{Failed, Part, ReportEngine, ReportFile};

pub mod api;
pub mod listen_life;
pub mod pairing;
pub mod route_view;

use std::sync::Arc;

use anyway_route_app::phone;
pub use anyway_route_app::phone::{AppWords, CoreConfig, ShownDevice, SilentDevice, SilentDevices};
/// Where the core says more: the docs below point there.
#[doc(no_inline)]
pub use anyway_route_app::{phone_send, search, streams};

pub use api::*;
pub use listen_life::{listen_step, ListenAction, ListenEvent, ListenLife, ListenStep};
pub use pairing::EngineCode;
pub use route_view::{lock_default, Lock, RouteView};

/// A device as the person reads about it before they act on it: what they say yes to. Each act
/// (`forget`, `pair`) takes the one it was asked with, and is
/// refused with a line, nothing done, when another device or another address is there by then.
/// From `shown_device` (or `ask_engine`), and given back as it is.
#[uniffi::remote(Record)]
pub struct ShownDevice {
    /// The device's row.
    pub id: String,
    /// Where it answers, `address:port`; "" when that is not known.
    pub address: String,
    /// Its device ID, 32 hex digits; "" when it says none.
    pub device_id: String,
    /// Its name, to show in the question.
    pub name: String,
    /// The connection it was read on (0: none): an answer about one that says no device ID is of
    /// what is on that connection.
    pub connection: u64,
}

/// One of the person's own that does not answer now (`silent_devices`).
#[uniffi::remote(Record)]
pub struct SilentDevice {
    /// The device as it is saved.
    pub shown: ShownDevice,
    /// When it last answered, in seconds since 1970. Never later than now, also when the
    /// phone's clock was wrong: the app shows its day and need not compare it with its own
    /// clock. None: no answer was noted (`SilentDevices::noted_since`).
    pub last_answered: Option<u64>,
}

/// The person's own devices that do not answer now (`silent_devices`).
#[uniffi::remote(Record)]
pub struct SilentDevices {
    /// Tried from here without an answer, on a network the phone is on, while another of the
    /// person's own there answered, before the try and 45 s after it; the longest silent first. "Not answered since" and the day.
    pub silent: Vec<SilentDevice>,
    /// Likewise, but no answer of theirs was ever noted: added wrongly, or silent since before
    /// `noted_since`. "No answer noted since" and that day, or since it was added.
    pub not_noted: Vec<SilentDevice>,
    /// "Can't tell from here": on a network the phone is not on, not tried yet, none of
    /// the person's others there answers either, or known by a name, which may lead somewhere else today.
    pub cannot_tell: Vec<SilentDevice>,
    /// Since when answers are noted, in seconds since 1970.
    pub noted_since: u64,
}

/// What an app says of itself where the core gives no sentence with it.
#[uniffi::remote(Record)]
pub struct AppWords {
    /// `CoreError::Unreachable`.
    pub no_answer: String,
    /// `CoreError::NotFound`.
    pub gone: String,
    /// A question did not come on the screen: nothing was done.
    pub not_asked: String,
    /// What was scanned or opened is no engine's code.
    pub not_our_code: String,
}

/// The app's sentences.
#[uniffi::export]
pub fn app_words() -> AppWords {
    phone::app_words()
}

/// What the core is started with.
#[uniffi::remote(Record)]
pub struct CoreConfig {
    /// The app's Application Support folder: the export files and the listen history go there.
    pub state_dir: String,
    /// The interface SAP is heard and streams are received on, by its IPv4 address or its name
    /// (as the system lists it: `en0`); None: the phone's own choice (Wi-Fi when it is up, else
    /// the first up). One no interface has (or an IPv6 address) is the same as None, and why is
    /// said once. 127.0.0.1 is taken though no interface lists it, for tests.
    #[uniffi(default = None)]
    pub interface: Option<String>,
    /// Whether the app can receive multicast: on an iPhone, whether its build claims Apple's
    /// multicast entitlement (granted on request). False: a multicast stream not heard is said
    /// to be the app's lack of multicast access, not the Wi-Fi's. Streams an engine sends to
    /// the phone (unicast) are heard either way.
    #[uniffi(default = true)]
    pub multicast: bool,
    /// Whether SAP is heard at all. False: only the streams the engines list (debug builds of
    /// the app held to loopback, so that nothing of the network around is heard).
    #[uniffi(default = true)]
    pub sap: bool,
    /// Held to loopback (debug builds of the app on the Simulator, never a release): the
    /// interface is 127.0.0.1, SAP is not heard and nothing is searched for; Listen plays into
    /// no sound device (the Simulator's output is the Mac's); of what the
    /// engines list nothing is mirrored; the person may add only an address on loopback,
    /// pairing is refused, and no connection is made to anything but loopback. Nothing of
    /// the network around reaches the core.
    #[uniffi(default = false)]
    pub loopback_only: bool,
}

/// An engine "Report" may ask. `why`: it cannot answer ("" when it may).
#[uniffi::remote(Record)]
pub struct ReportEngine {
    pub id: String,
    pub name: String,
    pub host: String,
    pub why: String,
}

/// One engine's part of the report.
#[uniffi::remote(Record)]
pub struct Part {
    pub title: String,
    pub text: String,
}

/// An engine that gave no report.
#[uniffi::remote(Record)]
pub struct Failed {
    pub name: String,
    pub host: String,
    pub why: String,
}

/// A report made: what may be sent (`text`, saved as `name`), and the code list
/// (`list`, as `list_name`), which is not for sending.
#[derive(uniffi::Record)]
pub struct ReportMade {
    pub name: String,
    pub text: String,
    pub list_name: String,
    pub list: String,
    pub head: String,
    pub parts: Vec<Part>,
    pub failed: Vec<Failed>,
}

impl From<ReportFile> for ReportMade {
    fn from(f: ReportFile) -> ReportMade {
        ReportMade {
            name: f.name(),
            text: f.text(),
            list_name: f.list_name(),
            list: f.list,
            head: f.head,
            parts: f.parts,
            failed: f.failed,
        }
    }
}

/// Told when anything the core shows may have changed: re-read. Called from a core thread, at
/// most 10 times a second, with no payload.
#[uniffi::export(callback_interface)]
pub trait CoreObserver: Send + Sync {
    fn core_changed(&self);
}

/// The app's observer, as the core tells it.
struct Tell(Box<dyn CoreObserver>);

impl phone::CoreObserver for Tell {
    fn core_changed(&self) {
        self.0.core_changed();
    }
}

/// Told of the levels' marks that look different now, and of no other: from a core thread, one
/// call at a time, at most 10 times a second. Nothing else of the screen is to be drawn for it.
#[uniffi::export(callback_interface)]
pub trait LevelObserver: Send + Sync {
    fn levels_changed(&self, marks: Vec<api::LevelMark>);
}

/// Reads an engine's pairing code (what its QR code holds), for the app to say whose it is
/// before it pairs.
#[uniffi::export]
pub fn engine_code(text: String) -> Result<pairing::EngineCode, CoreError> {
    anyway_route_app::pairing::parse(&text)
}

/// The lines of the question before the phone connects to an engine's code: the name it
/// claims (`code_name`) and its `addresses` while nothing has answered; once `shown` answered
/// (`ask_engine`), its name and address, both names when the code claimed another, and the one
/// it would replace (`pair_replaces`).
#[uniffi::export]
pub fn connect_lines(
    code_name: String,
    addresses: Vec<String>,
    shown: Option<ShownDevice>,
    replaces: Option<ShownDevice>,
) -> Vec<String> {
    phone::connect_lines(code_name, addresses, shown, replaces)
}

/// What a question shows of a device as it answered (`shown_device`), a line each: its address,
/// then its name, or that it gives none.
#[uniffi::export]
pub fn shown_lines(shown: ShownDevice) -> Vec<String> {
    phone::shown_lines(shown)
}

/// The core.
#[derive(uniffi::Object)]
pub struct MobileCore(Arc<phone::MobileCore>);

#[uniffi::export]
impl MobileCore {
    /// Starts the core: no devices yet (`add_address` adds them), SAP heard on the phone's
    /// interface (unless `config.sap` is false).
    #[uniffi::constructor]
    pub fn new(config: CoreConfig) -> Arc<MobileCore> {
        Arc::new(MobileCore(phone::MobileCore::new(config)))
    }

    /// Every device known, by name.
    pub fn devices(&self) -> Vec<DeviceRow> {
        self.0.devices()
    }

    /// The line for the foot of the device list when devices were found that are not in it: how
    /// many, and why (they have not answered, or wait for their turn to be tried: at most 64
    /// at once, four at one address). A found device is listed once it has answered.
    /// Then, a line each: devices that say they are the same as one listed, how many the person
    /// added are not saved (256 are kept), and that the list could not be written. None when
    /// there is nothing to say.
    pub fn devices_note(&self) -> Option<String> {
        self.0.devices_note()
    }

    /// Whose each device is, and why one is not connected when the rule keeps it away: for the
    /// Live panel (a device of no row here, a Dante one, is not the phone's to judge).
    pub fn trust(&self) -> Vec<api::DeviceTrust> {
        self.0.trust()
    }

    /// Engine `device` named `name`. Waits for the engine: call it off the main thread.
    pub fn set_name(&self, device: String, name: String) -> Result<(), CoreError> {
        self.0.set_name(device, name)
    }

    /// Engine `device` placed at location `text`. Waits for the engine: call it off the main
    /// thread.
    pub fn set_location(&self, device: String, text: String) -> Result<(), CoreError> {
        self.0.set_location(device, text)
    }

    /// Output (`output` true) or input `index`, from 1, of engine `device` named `name`. Waits
    /// for the engine: call it off the main thread.
    pub fn set_port_name(
        &self,
        device: String,
        output: bool,
        index: u16,
        name: String,
    ) -> Result<(), CoreError> {
        self.0.set_port_name(device, output, index, name)
    }

    /// The delay of receive `receive` of engine `device`, in µs; 0: automatic. Waits for the
    /// engine: call it off the main thread.
    pub fn set_delay(&self, device: String, receive: u32, us: u32) -> Result<(), CoreError> {
        self.0.set_delay(device, receive, us)
    }

    /// Send `send` of engine `device` sends to `address`, "a.b.c.d:port" as it was typed. Waits
    /// for the engine: call it off the main thread.
    pub fn set_send_address(
        &self,
        device: String,
        send: u32,
        address: String,
    ) -> Result<(), CoreError> {
        self.0.set_send_address(device, send, address)
    }

    /// Another computer has engine `device`'s place, which is silent for it: the address of its
    /// web page, or "".
    pub fn place_taken(&self, device: String) -> Option<String> {
        self.0.place_taken(device)
    }

    /// How engine `device` shows which computer it is ("Screen", "Tone", "Nothing to show");
    /// an error where it cannot be asked to. Waits for the engine: call it off the main thread.
    pub fn identify_by(&self, device: String) -> Result<String, CoreError> {
        self.0.identify_by(device)
    }

    /// Engine `device` shows which computer it is, for 10 s. Waits for the engine: call it off
    /// the main thread.
    pub fn identify(&self, device: String) -> Result<(), CoreError> {
        self.0.identify(device)
    }

    /// The engines "Report" offers, and why one cannot answer.
    pub fn report_engines(&self) -> Vec<ReportEngine> {
        self.0.report_engines()
    }

    /// "Report" of the engines `ids`. Waits up to 20 s for each: call it off the main thread.
    pub fn report(&self, ids: Vec<String>) -> ReportMade {
        self.0.report(ids).into()
    }

    /// "N of M engines answered" while a report is being made; else "".
    pub fn report_progress(&self) -> String {
        self.0.report_progress()
    }

    /// "Ready check": the verdict, the devices seen, the Dante devices, then "level\tdevices\tfact"
    /// lines. `set`: the ID of the set opened last, or "". Waits for every engine: call it off the
    /// main thread.
    pub fn ready_check(&self, set: String) -> String {
        self.0.ready_check(set)
    }

    /// Mirrors the AES70 device at `host`:`port`, which **the person chose** (typed it, say):
    /// `host` an IPv4 or IPv6 address or a name, which is looked up again at each connection.
    /// It is theirs from then on: saved at once, whether or not it answers, as they typed it,
    /// and connected to on any network, until `forget`. Never for a device the app only heard
    /// of or searched for: that is `found_nearby`. Whoever answers there first is the one meant.
    /// Why it was not added; None: it was.
    pub fn add_address(&self, host: String, port: u16) -> Option<String> {
        self.0.add_address(host, port)
    }

    /// Whether the app offers Forget for device `device` (its id): any that stays listed though
    /// it is silent. One only found leaves the list by itself.
    pub fn can_forget(&self, device: String) -> bool {
        self.0.can_forget(device)
    }

    /// Always None: pairing takes no other device's place. One saved at the same address stays
    /// listed beside the new one. (Kept for the app's Connect question.)
    pub fn pair_replaces(&self, shown: ShownDevice) -> Option<ShownDevice> {
        self.0.pair_replaces(shown)
    }

    /// What is to be said on a device's own row (`device`: its id), one a line: that it is not
    /// saved and why, or that another says it is the same device. None when there is nothing.
    pub fn device_note(&self, device: String) -> Option<String> {
        self.0.device_note(device)
    }

    /// Device `device` (its row's id) as it is now, to ask the person about before an act: its
    /// name and address are what the question shows. None when there is no such row.
    pub fn shown_device(&self, device: String) -> Option<ShownDevice> {
        self.0.shown_device(device)
    }

    /// Device `device` as it is saved, to ask the person about before `forget`. None when there
    /// is no such row.
    pub fn saved_device(&self, device: String) -> Option<ShownDevice> {
        self.0.saved_device(device)
    }

    /// Lets go of a device the person added or paired with, or of one kept from an earlier
    /// version: not saved, and not listed unless it is found on the network again. What a
    /// person mistyped stays listed, unreachable, until this. A paired device is forgotten
    /// whole: this version keeps no keys, and one that does forgets them here too. NotFound
    /// when there is no such device; refused, with the reason, for one only found, or when
    /// another is saved there than the one they read about (`saved_device`).
    pub fn forget(&self, shown: ShownDevice) -> Result<(), CoreError> {
        self.0.forget(shown)
    }

    /// The person's own devices that do not answer now, to go through a list grown over the
    /// years, in three lists that the app keeps apart. Only those in `silent` may be picked
    /// together (`forget_silent`); the others are forgotten one by one, with `forget`.
    pub fn silent_devices(&self) -> SilentDevices {
        self.0.silent_devices()
    }

    /// Lets go of the devices the person picked from `silent_devices().silent`, given back as
    /// they were read, as `forget` does of one. The app asks first, with their number and
    /// names. Each is judged again: one that has answered since it was read, is another by now,
    /// or of which it cannot be told from here any more, is kept: a line for each of those is
    /// given back, to be shown.
    pub fn forget_silent(&self, picked: Vec<SilentDevice>) -> Vec<String> {
        self.0.forget_silent(picked)
    }

    /// The app's own browser (Bonjour) heard an AES70 device called `name` at `host`:`port`, an
    /// address written out. Nobody chose it, so it is held to the rule for what an engine
    /// lists: mirrored only on one of the phone's own subnets, at most 64 with those the
    /// engines list (four at one address), never saved, and never the person's own. It is
    /// dropped a minute after it was last heard, listed by an engine or answered: the app calls this again for
    /// what it still hears, at least every 30 s. The app resolves the service to its address
    /// by DNS-SD, not by connecting to it: a connection of its own would go round the rule.
    pub fn found_nearby(&self, host: String, port: u16, name: String) {
        self.0.found_nearby(host, port, name)
    }

    /// Every stream: what the engines know, then what only SAP announces. Until an engine
    /// is read or SAP heard, the streams listed last run, each stale.
    pub fn streams(&self) -> Vec<StreamRow> {
        self.0.streams()
    }

    /// Plays `patch` in Listen L and R: two independent mono receives, each any send channel
    /// of any stream (one stream on both ears is one receive). What plays and is still patched
    /// plays on untouched; a stream moved within is re-mapped, nothing asked; a stream no
    /// longer patched is ended.
    ///
    /// A stream an Anyway engine sends is asked of that engine as a send to the phone (see
    /// [`phone_send`]), which a Wi-Fi that keeps multicast off the air does not stop; any
    /// other stream is heard by multicast.
    ///
    /// A stream with no description (and not held) and a channel the stream has not are
    /// refused naming the ear ("Listen R: ..."): either way nothing changes. An ear whose receive
    /// fails to start, or whose stream could not be re-mapped, is cleared and silent (that
    /// stream ended), the other plays on, and the first failure is refused by ear.
    pub fn set_listen(&self, patch: ListenPatch) -> Result<(), CoreError> {
        self.0.set_listen(patch)
    }

    /// What plays now: the patch last set, less any ear whose stream is no longer received
    /// (its send to the phone gone and not to be had again, say).
    pub fn listen_patch(&self) -> ListenPatch {
        self.0.listen_patch()
    }

    /// While listening: each ear's counts (in cielo's names) and how the ears are timed; None
    /// when nothing is patched.
    pub fn listen_report(&self) -> Option<ListenReport> {
        self.0.listen_report()
    }

    /// The two Listen columns, L then R, with what each plays.
    pub fn listen_columns(&self) -> Vec<ListenColumn> {
        self.0.listen_columns()
    }

    /// Cuts short a [`MobileCore::set_listen`] under way on another thread (an ear it was
    /// starting is refused, with the send it was being given deleted). Returns at once, with
    /// no call to an engine: the app calls it from the main thread when a newer pick replaces
    /// one still starting.
    pub fn interrupt(&self) {
        self.0.interrupt()
    }

    /// Stops listening (both ears silent); nothing when idle. A `set_listen` under way is cut
    /// short first, as by `interrupt`. Silent first: the listener stops before the engines'
    /// sends to the phone are deleted, which goes on in the background
    /// ([`phone_send::Keeper::stop`]).
    pub fn stop(&self) {
        self.0.stop()
    }

    /// The files to share (absolute paths): the counts as CSV and the listen history.
    pub fn export_files(&self) -> Vec<String> {
        self.0.export_files()
    }

    /// Who is told of changes; None: no one.
    pub fn set_observer(&self, observer: Option<Box<dyn CoreObserver>>) {
        self.0
            .set_observer(observer.map(|o| Box::new(Tell(o)) as Box<dyn phone::CoreObserver>))
    }

    /// Who is told of the levels' marks; None: no one.
    pub fn set_level_observer(&self, observer: Option<Box<dyn LevelObserver>>) {
        self.0.levels().tell(observer.map(|o| {
            let tell: anyway_route_app::levels::TellLevels =
                Arc::new(move |marks| o.levels_changed(marks));
            tell
        }));
    }

    /// The rows and columns whose level marks are on the screen now, by the matrix's keys: those
    /// drawn, not all there are. An engine measures only while somebody asks, so this is what
    /// the phone subscribes to. Empty while no matrix is shown, a sheet covers it, or the
    /// screen goes: then nothing is. (`set_background` stops it by itself.) A mark that comes
    /// onto the screen is drawn as not measured until the observer is told of it. Returns at
    /// once.
    pub fn show_levels(&self, keys: Vec<String>) {
        self.0.levels().show(keys)
    }

    /// The clock page (`RouteView.clocks`) is on the screen, or not any more: while it is, each
    /// engine is asked every 2 s how far off its clock is, which no engine says by itself. Not
    /// while the app is in the background. Returns at once.
    pub fn show_clocks(&self, show: bool) {
        self.0.show_clocks(show)
    }

    /// The mark of each row and column on the screen, as the observer was told them last: for a
    /// screen drawn anew.
    pub fn level_marks(&self) -> Vec<api::LevelMark> {
        self.0.levels().now()
    }

    /// The level of a row or column on the screen in words, for VoiceOver.
    pub fn level_words(&self, key: String) -> String {
        self.0.levels().words(&key)
    }

    /// Looks for engines with no Bonjour: `anyway.local`, then every other address of the
    /// phone's /24 on the AES70 port (see [`search`]). What answers as an engine is mirrored
    /// as `found_nearby` does it: on the phone's own subnets, **not saved**, and not the
    /// person's until they add it (`add_address`) or pair with it. After a restart the same
    /// engines are there once they are found anew on that network, by Bonjour, in an engine's
    /// list or by another search: the app calls this at start, on coming to the front and on a
    /// network change, while no engine answers.
    /// Nothing when a search is under way; the observer is told when it ends.
    pub fn search(&self) {
        self.0.search()
    }

    /// The engine a pairing code (see [`pairing`]) leads to, for the person to read about before
    /// they pair: the first of the code's addresses, in order, that answers as an Anyway engine,
    /// asked its name. Refused for a code that is not an engine's or when no address answers.
    /// Nothing is saved. Blocks while it asks: call it off the main thread.
    ///
    /// **It connects, so only at the person's word.** A code they scanned in the app is theirs. An
    /// `anyway://` link is not: any web page can open one, and would have the phone connect to
    /// addresses of its choice. For a link, show what the code itself says first
    /// (`engine_code`, which connects to nothing), and call this once they have agreed.
    pub fn ask_engine(&self, code: String) -> Result<ShownDevice, CoreError> {
        self.0.ask_engine(code)
    }

    /// Pairs with the engine the person read about (`ask_engine`): it is asked once more who it
    /// is, and is theirs from then on, saved with which device it is before this returns. Its
    /// id; Unreachable when it does not answer any more, refused when another does. Blocks while
    /// it asks: call it off the main thread.
    ///
    /// `replaces` says nothing any more: see `pair_replaces`.
    pub fn pair(
        &self,
        shown: ShownDevice,
        replaces: Option<ShownDevice>,
    ) -> Result<String, CoreError> {
        self.0.pair(shown, replaces)
    }

    /// A search is under way.
    pub fn is_searching(&self) -> bool {
        self.0.is_searching()
    }

    /// The app's audio session is up (true) or down (an interruption).
    pub fn set_audio_active(&self, active: bool) {
        self.0.set_audio_active(active)
    }

    /// The app went to the background (true), or is on show again (false). In the background no
    /// device is asked anything only to see whether it answers (Listen plays on there); on the
    /// return each is, at once. Returns at once.
    pub fn set_background(&self, background: bool) {
        self.0.set_background(background)
    }

    /// The phone's network may have changed (the app came back to the foreground, where the
    /// system may have taken its sockets while it was suspended; a Wi-Fi joined or left): SAP
    /// is joined again on the interface the phone has now (what it heard is kept: see
    /// [`streams::Sap::rejoin`]), and the observer told. Nothing when
    /// SAP is not heard at all. Waits for the browse before to end (a poll, at most): call it
    /// off the main thread.
    pub fn network_changed(&self) {
        self.0.network_changed()
    }
}

/// The screens (see [`route_view`]).
#[uniffi::export]
impl MobileCore {
    /// The view of the devices as they stand, with the phone's two ears as Listen columns.
    pub fn route_view(&self) -> Arc<RouteView> {
        Arc::new(RouteView(self.0.route_view()))
    }

    /// Does what a tap on `target_json` (a `Target`) means in `mode`, as the core says it now:
    /// patches an engine (Direct), plans for TAKE (Edit), toggles an ear, or hands back the view to
    /// open. Refused where the lock is not in `mode` any more, unless it is a look.
    /// `{"said": "… · done" | "", "open": Open | null}`. Waits for an engine: call it off the
    /// main thread.
    pub fn act(&self, mode: String, target_json: String) -> Result<String, CoreError> {
        self.0.act(mode, target_json)
    }

    /// As [`MobileCore::act`], with the state the person wants a crossing in (`on`), as they
    /// saw it when they tapped: an engine's crossing is planned to stand so, and an ear is set
    /// so, not toggled; nothing is done when it already stands so. A second tap made before
    /// the first is done, or a change from another controller, never turns it the other way.
    /// Any other target is as `act`.
    pub fn act_to(&self, mode: String, target_json: String, on: bool) -> Result<String, CoreError> {
        self.0.act_to(mode, target_json, on)
    }

    /// The screen's lock: its button, its marks and what waits for TAKE.
    pub fn lock(&self) -> Arc<Lock> {
        Arc::new(Lock(self.0.lock()))
    }

    /// Carries out the take under way (`Lock::press` said that the press was one): every engine
    /// at once, each asked first whether it answers and planned in its turn, from what it and
    /// those that send to it say then. What became of each is in the lock's list. Waits for all of
    /// them: call it off the main thread.
    pub fn take(&self) {
        self.0.take()
    }

    /// The screen of saved sets, as JSON. `what` and `arg` (JSON): `list`; `one` (`id`, `scope`);
    /// `making` (`name`, `scope`), what a save would hold; `loading`, what the file opened would do;
    /// `recall` (`id`, `scope`), planned for TAKE, only in Edit. Any may answer `error`.
    pub fn sets(&self, what: String, arg: String) -> String {
        self.0.sets(&what, &arg)
    }

    /// Reads what is new of the engines' sets: as the screen opens, and at each change while it is
    /// open. Waits for the engines: call it off the main thread.
    pub fn read_sets(&self) {
        self.0.read_sets()
    }

    /// Changes the sets on every engine that keeps them: `save` (`name`, `scope`, `over`), `over`,
    /// `rename` (`name`), `protect`, `delete` (each `id`), `undo`, `load`; `by` in each: this
    /// device's name. As JSON: `said` for the line and the set's `id`; `ask`, a question to say yes
    /// to (then again with `over`: true); or `error`. Waits for the engines: call it off the main
    /// thread.
    pub fn change_sets(&self, what: String, arg: String) -> String {
        self.0.change_sets(&what, &arg)
    }

    /// All sets, as a file ("anyway-sets-2026-12-31.sets").
    pub fn sets_file(&self) -> Vec<u8> {
        self.0.sets_file()
    }

    /// Opens a file of sets, to be looked at (`loading`) and loaded; false: it is none.
    pub fn open_sets(&self, bytes: Vec<u8>) -> bool {
        self.0.open_sets(&bytes)
    }

    /// Puts back what the last take changed (the lock's state says `undo` while it can), only where
    /// nobody has changed it since. What became of it, in words, for the line. Waits for every
    /// engine: call it off the main thread.
    pub fn undo(&self) -> String {
        self.0.undo()
    }

    /// The phone's link: "Live" while any device is reachable, "Searching" while a search is
    /// under way with none, else "No devices".
    pub fn link_word(&self) -> String {
        self.0.link_word()
    }

    /// How the two ears are timed, in a sentence; "" with fewer than two.
    pub fn listen_note(&self) -> String {
        self.0.listen_note()
    }
}

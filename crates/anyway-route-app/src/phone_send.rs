// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

//! A send to the phone: an Anyway engine's ordinary send of the inputs a stream carries, to the
//! phone's own address (Route docs/aes70.md, "A send to a phone"). For a phone whose Wi-Fi does
//! not pass multicast to it. Nothing is relayed: the engine sends to the phone as to any
//! receiver. It lives as long as the phone's AES70 session with that engine (its mirror, with a
//! keep-alive of [`crate::control::KEEP_ALIVE_MS`]); the core ends it when the listening stops
//! or moves on.
//!
//! Only an engine's streams: a Dante device's stream is heard by multicast or not at all.

use std::collections::BTreeMap;
use std::net::{Ipv4Addr, SocketAddrV4};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use anyway_control_client::model::{
    OcaIODirection, OcaMediaStreamCastMode, OcaMediaStreamEndpoint, OcaMultiMap, OcaSecurityType,
};
use anyway_control_face::transport::no_stream_mode;
use anyway_route_core::patch::MapEntry;
use anyway_route_core::view::{self as model, Device};
use anyway_stream::proto::sdp::{Sdp, StreamInfo};

use crate::api::CoreError;
use crate::control::{Control, Hold};
use crate::listen::Listener;

/// How long a listen waits for an engine's send to the phone to open.
pub const SEND_WAIT: Duration = Duration::from_secs(5);

/// How often a send kept is looked at, and the waits before it is asked for again once gone:
/// from [`ASK_AGAIN_FIRST`], doubling up to [`ASK_AGAIN_MOST`].
pub const LOOK_EVERY: Duration = Duration::from_secs(1);
pub const ASK_AGAIN_FIRST: Duration = Duration::from_secs(1);
pub const ASK_AGAIN_MOST: Duration = Duration::from_secs(30);

/// What a [`Keeper`] asks of the engines: the phone's mirrors ([`Control`]), or a stand-in in
/// a test.
pub trait Engines: Send + Sync + 'static {
    /// Every device's mirror, as it stands: all of them, not only those shown.
    fn mirrors(&self) -> Vec<Device>;
    /// Holds on to `engine`'s mirror and its session while what is given back is kept.
    fn hold(&self, _engine: &str) -> Hold {
        Hold::default()
    }
    /// Asks engine `engine` for the endpoint `make` gives for the engine as it is now; the
    /// endpoint as the engine made it, and the connection it was made on.
    fn ask_send(
        &self,
        engine: &str,
        make: &dyn Fn(&Device) -> OcaMediaStreamEndpoint,
    ) -> Result<(OcaMediaStreamEndpoint, u64), CoreError>;
    /// Engine `engine`'s endpoint `endpoint`'s adaptation data, read now.
    fn adaptation_of(&self, engine: &str, endpoint: u32) -> Result<Vec<u8>, CoreError>;
    /// Deletes engine `engine`'s endpoint `endpoint`, made on connection `conn`: nothing is
    /// sent once that connection has gone (the send lived as long as its session, and another
    /// device may answer there now).
    fn delete_endpoint(&self, engine: &str, endpoint: u32, conn: u64) -> Result<(), CoreError>;
    /// The connection up now to `engine`; None: none.
    fn conn_of(&self, engine: &str) -> Option<u64>;
}

impl Engines for Control {
    fn mirrors(&self) -> Vec<Device> {
        Control::mirrors(self)
    }

    fn hold(&self, engine: &str) -> Hold {
        Control::hold(self, engine)
    }

    fn ask_send(
        &self,
        engine: &str,
        make: &dyn Fn(&Device) -> OcaMediaStreamEndpoint,
    ) -> Result<(OcaMediaStreamEndpoint, u64), CoreError> {
        Control::ask_send(self, engine, make)
    }

    fn adaptation_of(&self, engine: &str, endpoint: u32) -> Result<Vec<u8>, CoreError> {
        Control::adaptation_of(self, engine, endpoint)
    }

    fn delete_endpoint(&self, engine: &str, endpoint: u32, conn: u64) -> Result<(), CoreError> {
        Control::delete_endpoint(self, engine, endpoint, conn)
    }

    fn conn_of(&self, engine: &str) -> Option<u64> {
        Control::conn_of(self, engine)
    }
}

/// The sends to the phone the listening plays, one per stream, each kept while it plays: asked
/// for again when the engine no longer holds it (the phone's session with it closed and opened
/// again, say), with longer waits while asking fails; ended when its stream is no longer
/// listened to.
pub struct Keeper<E: Engines = Control> {
    inner: Arc<Inner<E>>,
}

impl<E: Engines> Clone for Keeper<E> {
    fn clone(&self) -> Self {
        Keeper {
            inner: self.inner.clone(),
        }
    }
}

struct Inner<E> {
    control: E,
    listener: Arc<Listener>,
    /// Where the phone is: read at each ask.
    here: crate::Here,
    /// The sends held, by stream: (engine, endpoint, the connection it was made on).
    held: Mutex<BTreeMap<String, Held>>,
    /// The generations. Every end raises `seq`, and stores the new value as the last end of
    /// every stream (`all`: a stop or a cancel) or of one (`ended`). An ask, a listen or a
    /// keeping is of the value of `seq` when it began, and is over once its stream, or every
    /// stream, has been ended since.
    seq: AtomicU64,
    all: AtomicU64,
    ended: Mutex<BTreeMap<String, u64>>,
    /// The streams being started: from [`Keeper::restart_stream`] to [`Keeper::started`]. A
    /// [`Keeper::cancel`] ends these only.
    starting: Mutex<std::collections::BTreeSet<String>>,
    /// One start, play, stop or re-start of a listening at a time, each with its look at the
    /// generation: a stop landing between an ask and the listen it is for can no longer leave
    /// the listener playing (the listen looks at the generation in its turn, after the stop's
    /// or before it), and a listening that saw itself ended can no longer stop a newer one's.
    turn: Mutex<()>,
    /// Stops whose deletes are still under way in the background ([`Keeper::stop`]).
    deleting: std::sync::atomic::AtomicUsize,
}

impl<E: Engines> Keeper<E> {
    pub fn new(control: E, listener: Arc<Listener>, here: crate::Here) -> Keeper<E> {
        Keeper {
            inner: Arc::new(Inner {
                control,
                listener,
                here,
                held: Mutex::new(BTreeMap::new()),
                seq: AtomicU64::new(0),
                all: AtomicU64::new(0),
                ended: Mutex::new(BTreeMap::new()),
                starting: Mutex::new(std::collections::BTreeSet::new()),
                turn: Mutex::new(()),
                deleting: std::sync::atomic::AtomicUsize::new(0),
            }),
        }
    }

    /// The generation now: what an ask, a listen or a keeping beginning now is of.
    fn token(&self) -> u64 {
        self.inner.seq.load(Ordering::SeqCst)
    }

    /// Whether something of `stream` begun at `token` may go on: neither its stream nor every
    /// stream has been ended since.
    fn current(&self, stream: &str, token: u64) -> bool {
        self.inner.all.load(Ordering::SeqCst) <= token
            && self
                .inner
                .ended
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .get(stream)
                .is_none_or(|&e| e <= token)
    }

    /// Ends every stream's asks and keepings.
    fn end_all(&self) {
        let s = self.inner.seq.fetch_add(1, Ordering::SeqCst) + 1;
        self.inner.all.fetch_max(s, Ordering::SeqCst);
    }

    /// Ends `stream`'s asks and keepings; the generation after.
    fn end_one(&self, stream: &str) -> u64 {
        let s = self.inner.seq.fetch_add(1, Ordering::SeqCst) + 1;
        self.inner
            .ended
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .insert(stream.to_string(), s);
        s
    }

    fn turn(&self) -> std::sync::MutexGuard<'_, ()> {
        self.inner
            .turn
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
    }

    fn held(&self) -> std::sync::MutexGuard<'_, BTreeMap<String, Held>> {
        self.inner
            .held
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
    }

    /// Before a new listen of `stream`: ends its send and keeping and removes its receive (in
    /// one turn: once it is removed, nothing starts it again from the send before). The
    /// generation the new listen is of, for [`Keeper::play`]. No other stream is touched.
    pub fn restart_stream(&self, stream: &str) -> u64 {
        let _turn = self.turn();
        self.starting().insert(stream.to_string());
        self.end_stream_now(stream)
    }

    /// The start of `stream` begun by [`Keeper::restart_stream`] is over, played or not: a
    /// [`Keeper::cancel`] no longer ends it.
    pub fn started(&self, stream: &str) {
        self.starting().remove(stream);
    }

    fn starting(&self) -> std::sync::MutexGuard<'_, std::collections::BTreeSet<String>> {
        self.inner
            .starting
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
    }

    /// `stream` is no longer listened to: its send deleted, its keeping ended, its receive
    /// removed, in one turn.
    pub fn end_stream(&self, stream: &str) {
        let _turn = self.turn();
        self.end_stream_now(stream);
    }

    /// `end_stream`, with the turn held; the generation after.
    fn end_stream_now(&self, stream: &str) -> u64 {
        let generation = self.end_one(stream);
        let held = self.held().remove(stream);
        if let Some(held) = held {
            self.delete(&held);
        }
        self.inner.listener.remove(stream);
        generation
    }

    /// Stops listening to every stream: ends every send held and its keeping, and stops the
    /// listener, in one turn (a [`Keeper::play`] under way plays either before, and is stopped,
    /// or after, and plays nothing).
    ///
    /// Silent first (review I1 of #138): the listener stops before any engine is asked anything,
    /// and the sends are deleted after, on a thread of their own, so that a slow engine (an
    /// AES70 call may wait seconds) never keeps the phone playing, to the speaker say, once the
    /// headphones are pulled out. An engine whose delete never lands ends the send with the
    /// phone's session anyway (docs/aes70.md, "A send to a phone").
    pub fn stop(&self) {
        let held = {
            let _turn = self.turn();
            self.end_all();
            self.inner.listener.stop();
            std::mem::take(&mut *self.held())
        };
        self.delete_later(held.into_values().collect());
    }

    /// Deletes `held` on their engines, in the background (see [`Keeper::stop`]); here when no
    /// thread can be started.
    fn delete_later(&self, held: Vec<Held>) {
        if held.is_empty() {
            return;
        }
        let this = self.clone();
        let sends = held.clone();
        self.inner.deleting.fetch_add(1, Ordering::SeqCst);
        let spawned = std::thread::Builder::new()
            .name("phone-send-end".into())
            .spawn(move || {
                for h in &sends {
                    this.delete(h);
                }
                this.inner.deleting.fetch_sub(1, Ordering::SeqCst);
            });
        if spawned.is_err() {
            for h in &held {
                self.delete(h);
            }
            self.inner.deleting.fetch_sub(1, Ordering::SeqCst);
        }
    }

    /// Waits until the deletes [`Keeper::stop`] left to the background are done (for tests).
    #[cfg(test)]
    fn until_deleted(&self) {
        while self.inner.deleting.load(Ordering::SeqCst) > 0 {
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    /// Plays `map` of `stream` from `info`, the listen of `generation`
    /// ([`Keeper::restart_stream`]); with `asked`, from the send to the phone engine `engine`
    /// gave for `inputs`, kept while it plays ([`Keeper::keep`]). In one turn, and only if
    /// nothing ended or cut short the listening of `stream` since `generation`: else nothing is
    /// started, the send asked for is let go of, and it is refused. A listen that fails ends
    /// the stream's send.
    pub fn play(
        &self,
        stream: String,
        info: &StreamInfo,
        map: Vec<MapEntry>,
        asked: Option<(String, Vec<u16>, &Asked)>,
        generation: u64,
    ) -> Result<(), CoreError> {
        let _turn = self.turn();
        {
            // Looked at and taken out of the starts under way under one lock with
            // `cancel`: a cancel either ends it before (and it is refused) or finds it no longer
            // starting (and leaves it playing).
            let mut starting = self.starting();
            if !self.current(&stream, generation) {
                drop(starting);
                if let Some((engine, _, asked)) = &asked {
                    self.let_go(&stream, engine, asked.endpoint);
                }
                return Err(CoreError::refused("the listening stopped"));
            }
            starting.remove(&stream);
        }
        let played = self.inner.listener.set(&stream, info, map);
        match (&played, asked) {
            (Err(_), _) => {
                self.end_stream_now(&stream);
            }
            (Ok(()), Some((engine, inputs, asked))) => {
                let _ = self.keep(engine, stream, inputs, asked.generation);
            }
            (Ok(()), None) => {}
        }
        played
    }

    /// A held stream's ears changed: the listener's map only; nothing is asked of an engine.
    pub fn set_map(&self, stream: &str, map: Vec<MapEntry>) -> Result<(), CoreError> {
        let _turn = self.turn();
        let info = self
            .inner
            .listener
            .info_of(stream)
            .ok_or(CoreError::NotFound)?;
        self.inner.listener.set(stream, &info, map)
    }

    /// Asks engine `engine` for a send of the inputs stream `stream` (its key) carries (`inputs`
    /// when the engine no longer sends it) to the phone, and waits for its description
    /// ([`SEND_WAIT`] at most). None: the engine does not make sends to a phone (what it made
    /// instead is deleted), so the stream is heard by multicast. With the description, the generation it was asked in, for [`Keeper::keep`]:
    /// an end of the stream or a [`Keeper::cancel`] after the ask then ends the keeping too.
    pub fn ask(
        &self,
        engine: &str,
        stream: &str,
        inputs: &[u16],
    ) -> Result<Option<Asked>, CoreError> {
        let generation = self.token();
        let hold = self.inner.control.hold(engine);
        let (control, phone) = (&self.inner.control, (self.inner.here)());
        let port = free_port(phone)
            .map_err(|e| CoreError::refused(format!("no port to receive on: {e}")))?;
        let name = send_name(&model::stream_name(stream).unwrap_or_default(), port);
        // The inputs the stream carries now, which may be others than the phone last heard.
        let (made, conn) = control.ask_send(engine, &|now| {
            let now = source_of(std::slice::from_ref(now), stream).map(|(_, inputs)| inputs);
            let inputs = now.as_deref().unwrap_or(inputs);
            request(&name, inputs, SocketAddrV4::new(phone, port))
        })?;
        let endpoint = made.id_internal;
        if deleted_unless_to_phone(&made, |ep| {
            let _ = control.delete_endpoint(engine, ep, conn);
        }) {
            return Ok(None);
        }
        // Held before the wait looks at the generation: an end while it was asked for (which
        // found nothing held) is seen there, and this send let go of. A send of the stream
        // held before is let go of: a stream has one.
        let now = Held {
            engine: engine.to_string(),
            endpoint,
            conn,
        };
        let before = self.held().insert(stream.to_string(), now.clone());
        if let Some(before) = before.filter(|b| *b != now) {
            self.delete(&before);
        }
        let looked = wait_open_while(
            || self.current(stream, generation),
            SEND_WAIT,
            POLL_EVERY,
            || {
                Ok(description(
                    &control.adaptation_of(engine, endpoint)?,
                    phone,
                ))
            },
        );
        match looked {
            Ok(Waited::Open(info)) => Ok(Some(Asked {
                info,
                generation,
                endpoint,
                conn,
                hold,
            })),
            Ok(Waited::Stopped) => {
                self.let_go(stream, engine, endpoint);
                Err(CoreError::refused("the listening stopped"))
            }
            Ok(Waited::TimedOut) => {
                // Only this send: the keeping that asked goes on asking (its generation stays).
                self.let_go(stream, engine, endpoint);
                Err(CoreError::refused(
                    "the engine has not started its send to the phone (it may need a wired network or a PTP clock)",
                ))
            }
            Err(e) => {
                self.let_go(stream, engine, endpoint);
                Err(e)
            }
        }
    }

    /// Cuts short the streams being started ([`Keeper::restart_stream`] not yet
    /// [`Keeper::started`]): their asks under way and their keepings, with no call to an engine
    /// (it returns at once: for the main thread); an ask deletes what it was given itself. A
    /// stream already playing keeps its send, and its keeping. The sends of the streams cut
    /// short are let go of at the next end of their streams.
    pub fn cancel(&self) {
        // Under the lock `play` looks under (see there).
        let mut starting = self.starting();
        for stream in std::mem::take(&mut *starting) {
            self.end_one(&stream);
        }
    }

    /// Deletes send `endpoint` of `engine` if it is the one held for `stream`.
    fn let_go(&self, stream: &str, engine: &str, endpoint: u32) {
        let mine = {
            let mut held = self.held();
            let mine = held
                .get(stream)
                .is_some_and(|h| h.engine == engine && h.endpoint == endpoint);
            if mine {
                held.remove(stream)
            } else {
                None
            }
        };
        if let Some(held) = mine {
            self.delete(&held);
        }
    }

    /// Deletes send `held`, if the connection it was made on is still up: else there is nothing
    /// to delete (the send lived as long as its session), and nothing is sent.
    fn delete(&self, held: &Held) {
        if self.inner.control.conn_of(&held.engine) == Some(held.conn) {
            let _ = self
                .inner
                .control
                .delete_endpoint(&held.engine, held.endpoint, held.conn);
        }
    }

    /// Keeps `stream`'s send held while its listening goes on (until its stream is ended):
    /// once engine `engine` is reached and no longer holds it, it is asked for again, and
    /// played with the map the listener has for the stream. `generation` is the ask's
    /// ([`Asked::generation`]): an end or a cancel since that ask, and there is nothing to keep
    /// (false; no keeping is started).
    pub fn keep(&self, engine: String, stream: String, inputs: Vec<u16>, generation: u64) -> bool {
        if !self.current(&stream, generation) {
            return false;
        }
        let this = self.clone();
        let hold = self.inner.control.hold(&engine);
        std::thread::Builder::new()
            .name("phone-send".into())
            .spawn(move || {
                this.keeping(generation, &engine, &stream, &inputs);
                drop(hold);
            })
            .is_ok()
    }

    /// Sleeps `d`, a little at a time; false once the keeping is over.
    fn wait(&self, stream: &str, generation: u64, d: Duration) -> bool {
        let end = Instant::now() + d;
        while Instant::now() < end {
            if !self.current(stream, generation) {
                return false;
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        self.current(stream, generation)
    }

    fn keeping(&self, generation: u64, engine: &str, stream: &str, inputs: &[u16]) {
        let mut again = ASK_AGAIN_FIRST;
        while self.wait(stream, generation, LOOK_EVERY) {
            let held = self.held().get(stream).cloned();
            let devices = self.inner.control.mirrors();
            let Some(d) = devices.iter().find(|d| d.id == engine) else {
                return;
            };
            let conn = self.inner.control.conn_of(engine);
            let gone = match (&held, &d.endpoints) {
                // Made on a connection that is gone: the send went with its session.
                (Some(h), _) if conn.is_some() && conn != Some(h.conn) => true,
                _ if !d.reachable || d.endpoints_stale => false,
                (None, _) => true,
                (Some(h), Some(eps)) => !eps.iter().any(|e| e.id_internal == h.endpoint),
                (Some(_), None) => false,
            };
            if !gone {
                continue;
            }
            self.held().remove(stream);
            if !self.wait(stream, generation, again) {
                return;
            }
            match self.ask(engine, stream, inputs) {
                Ok(Some(Asked { info, .. })) => {
                    let _turn = self.turn();
                    // Ended meanwhile: nothing is started (the end let go of the send, or the
                    // next end does).
                    if !self.current(stream, generation) {
                        return;
                    }
                    again = ASK_AGAIN_FIRST;
                    // Played with the ears the stream plays now; none: nothing to keep.
                    let Some(map) = self.inner.listener.map_of(stream) else {
                        self.end_stream_now(stream);
                        return;
                    };
                    // Not started again: the listening of the stream is over (what it played
                    // is gone), so the send is ended, not held with nothing playing it, and
                    // the receive removed.
                    if self.inner.listener.set(stream, &info, map).is_err() {
                        self.end_stream_now(stream);
                        return;
                    }
                }
                // The engine no longer makes sends to a phone, or the listening moved on.
                Ok(_) => return,
                Err(_) => again = (again * 2).min(ASK_AGAIN_MOST),
            }
        }
    }
}

/// The engine whose send stream `stream` (its key) is, and the inputs its channels carry,
/// channel 1 first. None when no engine reached sends it (a Dante device's stream, or one only
/// SAP announces).
pub fn source_of(devices: &[Device], stream: &str) -> Option<(String, Vec<u16>)> {
    devices
        .iter()
        .filter(|d| d.reachable && d.engine == Some(true))
        .find_map(|d| {
            model::sends_of(d)
                .into_iter()
                .find(|s| {
                    !s.inputs.is_empty() && model::stream_key(&s.name, &s.destination) == stream
                })
                .map(|s| (d.id.clone(), s.inputs))
        })
}

/// The send's name: the stream's, and the phone's port, so that two phones listening to one
/// stream ask for two sends of two names.
pub fn send_name(stream_name: &str, port: u16) -> String {
    let head: String = stream_name.chars().take(200).collect();
    format!("{head} (phone {port})")
}

/// AddEndpoint's endpoint: a send named `name` of `inputs` (channel 1 first) to `to`.
pub fn request(name: &str, inputs: &[u16], to: SocketAddrV4) -> OcaMediaStreamEndpoint {
    let map = inputs
        .iter()
        .zip(1u16..)
        // A channel with no input (0) is left out: silent, and the others keep their numbers.
        .filter(|(&input, _)| input != 0)
        .map(|(&input, k)| model::from_input(k, input))
        .collect();
    OcaMediaStreamEndpoint {
        id_internal: 0,
        id_external: Vec::new(),
        direction: OcaIODirection::Output,
        user_label: name.to_string(),
        network_assignment_i_ds: Vec::new(),
        stream_mode_capability_i_ds: Vec::new(),
        clock_o_no: 0,
        channel_map_dynamic: true,
        channel_map: OcaMultiMap(map),
        alignment_level: 0.0,
        current_stream_mode: no_stream_mode(),
        security_type: OcaSecurityType::None,
        stream_cast_mode: OcaMediaStreamCastMode::Unknown,
        adaptation_data: format!("anyway-route-send 1\nname: {name}\ngroup: {to}\n").into_bytes(),
        redundant_set_id: 0,
    }
}

/// A send to the phone held for a stream: its engine, its endpoint there, and the connection it
/// was made on.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Held {
    engine: String,
    endpoint: u32,
    conn: u64,
}

/// A send to the phone that opened: its description, the generation it was asked in, its
/// endpoint on the engine and the connection it was made on.
#[derive(Debug)]
pub struct Asked {
    pub info: StreamInfo,
    pub generation: u64,
    pub endpoint: u32,
    pub conn: u64,
    /// Its engine's mirror stays while this is kept; the keeping has a hold of its own.
    pub hold: Hold,
}

/// Whether `made`, the engine's answer to a send to the phone, is not one (an engine that does
/// not make sends to a phone makes a multicast send instead): then it is deleted with `delete`.
pub fn deleted_unless_to_phone(made: &OcaMediaStreamEndpoint, delete: impl FnOnce(u32)) -> bool {
    if is_to_phone(made) {
        return false;
    }
    delete(made.id_internal);
    true
}

/// How often an engine is asked whether the send to the phone has opened.
pub const POLL_EVERY: Duration = Duration::from_millis(100);

/// What waiting for a send to open came to.
#[derive(Debug, PartialEq)]
pub enum Waited<T> {
    Open(T),
    /// The listening moved on (`generation` is no longer `at`; or it is no longer current).
    Stopped,
    TimedOut,
}

/// Looks with `look` every `every` until it gives something, `wait` has passed, or
/// `generation` is no longer `at` (seen before each look, so a stop ends the wait within one
/// `every` and the look under way).
pub fn wait_open<T>(
    generation: &AtomicU64,
    at: u64,
    wait: Duration,
    every: Duration,
    look: impl FnMut() -> Result<Option<T>, CoreError>,
) -> Result<Waited<T>, CoreError> {
    wait_open_while(
        || generation.load(Ordering::SeqCst) == at,
        wait,
        every,
        look,
    )
}

/// [`wait_open`], going on while `current` holds.
pub fn wait_open_while<T>(
    current: impl Fn() -> bool,
    wait: Duration,
    every: Duration,
    mut look: impl FnMut() -> Result<Option<T>, CoreError>,
) -> Result<Waited<T>, CoreError> {
    let start = Instant::now();
    loop {
        if !current() {
            return Ok(Waited::Stopped);
        }
        if let Some(open) = look()? {
            return Ok(Waited::Open(open));
        }
        if start.elapsed() >= wait {
            return Ok(Waited::TimedOut);
        }
        std::thread::sleep(every);
    }
}

/// Whether the engine made the send asked for: one to a unicast address. An engine that does
/// not know such sends makes an ordinary multicast send of it, which the core deletes at once.
pub fn is_to_phone(answered: &OcaMediaStreamEndpoint) -> bool {
    answered.stream_cast_mode == OcaMediaStreamCastMode::Unicast
}

/// The description the engine gives once the send is open (after a blank line in the
/// adaptation data), when it is to `phone`; None before.
pub fn description(adaptation: &[u8], phone: Ipv4Addr) -> Option<StreamInfo> {
    let text = std::str::from_utf8(adaptation).ok()?;
    let at = text
        .find("\n\n")
        .map(|i| i + 2)
        .or_else(|| text.find("\r\n\r\n").map(|i| i + 4))?;
    let info = Sdp::parse(&text[at..]).ok()?.streams().into_iter().next()?;
    (info.destination == phone).then_some(info)
}

/// A free UDP port on `interface`, for the engine to send to (the listening binds it next).
pub fn free_port(interface: Ipv4Addr) -> std::io::Result<u16> {
    let socket = std::net::UdpSocket::bind((interface, 0))?;
    Ok(socket.local_addr()?.port())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::listen::Ear;

    #[test]
    fn an_answer_that_is_not_a_send_to_the_phone_is_deleted() {
        let mut made = request(
            "Desk (phone 50000)",
            &[1],
            SocketAddrV4::new(Ipv4Addr::new(192, 0, 2, 9), 50000),
        );
        made.id_internal = 7;
        made.stream_cast_mode = OcaMediaStreamCastMode::Multicast;
        let mut deleted = None;
        assert!(deleted_unless_to_phone(&made, |ep| deleted = Some(ep)));
        assert_eq!(deleted, Some(7));
        made.stream_cast_mode = OcaMediaStreamCastMode::Unicast;
        let mut touched = false;
        assert!(!deleted_unless_to_phone(&made, |_| touched = true));
        assert!(!touched);
    }

    /// Counted in looks, not in time: a loaded machine makes each poll longer, never one more.
    #[test]
    fn a_wait_for_a_send_ends_within_a_poll_of_a_stop() {
        let generation = AtomicU64::new(0);
        let mut looks = 0;
        let waited = wait_open(
            &generation,
            0,
            Duration::from_secs(3600),
            Duration::from_millis(1),
            || {
                looks += 1;
                // The listening moves on during the third look.
                if looks == 3 {
                    generation.fetch_add(1, Ordering::SeqCst);
                }
                Ok::<Option<u8>, CoreError>(None)
            },
        );
        assert_eq!(waited, Ok(Waited::Stopped));
        assert_eq!(looks, 3, "no look after the stop");
    }

    #[test]
    fn a_wait_for_a_send_gives_what_opened() {
        let generation = AtomicU64::new(3);
        let mut looks = 0;
        let waited = wait_open(
            &generation,
            3,
            Duration::from_secs(5),
            Duration::from_millis(1),
            || {
                looks += 1;
                Ok::<_, CoreError>((looks == 3).then_some("open"))
            },
        );
        assert_eq!(waited, Ok(Waited::Open("open")));
        assert_eq!(looks, 3);
    }

    #[test]
    fn a_wait_for_a_send_that_never_opens_times_out() {
        let generation = AtomicU64::new(0);
        let waited = wait_open(
            &generation,
            0,
            Duration::from_millis(50),
            Duration::from_millis(5),
            || Ok::<Option<u8>, CoreError>(None),
        );
        assert_eq!(waited, Ok(Waited::TimedOut));
    }

    #[test]
    fn a_wait_already_stopped_does_not_look() {
        let generation = AtomicU64::new(1);
        let waited = wait_open(
            &generation,
            0,
            Duration::from_secs(5),
            POLL_EVERY,
            || -> Result<Option<u8>, CoreError> { panic!("looked") },
        );
        assert_eq!(waited, Ok(Waited::Stopped));
    }
    use anyway_control_face::wire::SendStateEntry;

    const PHONE: Ipv4Addr = Ipv4Addr::new(192, 0, 2, 7);

    fn engine(id: &str, sends: &[(u32, &str, &str, &[u16])]) -> Device {
        let mut endpoints = Vec::new();
        let mut states = Vec::new();
        for &(ep, name, destination, inputs) in sends {
            let mut e = request(name, inputs, SocketAddrV4::new(PHONE, 1));
            e.id_internal = ep;
            endpoints.push(e);
            states.push(SendStateEntry {
                endpoint: ep,
                fine: 0,
                flags: 0,
                name: name.into(),
                uid: String::new(),
                destination: destination.into(),
                sent: 0,
            });
        }
        Device {
            id: id.into(),
            reachable: true,
            engine: Some(true),
            endpoints: Some(endpoints),
            send_states: states,
            ..Device::default()
        }
    }

    #[test]
    fn a_stream_an_engine_sends_is_found_with_its_inputs() {
        let devices = vec![
            engine(
                "198.51.100.1:65000",
                &[(1, "Desk", "239.69.1.1:5004", &[1, 2])],
            ),
            engine(
                "198.51.100.2:65000",
                &[(4, "Stage", "239.69.1.2:5004", &[3, 1])],
            ),
        ];
        assert_eq!(
            source_of(&devices, &model::stream_key("Stage", "239.69.1.2:5004")),
            Some(("198.51.100.2:65000".to_string(), vec![3, 1]))
        );
        assert_eq!(
            source_of(&devices, &model::stream_key("Dante", "239.69.9.9:5004")),
            None
        );
    }

    #[test]
    fn an_engine_not_reached_is_not_asked() {
        let mut d = engine(
            "198.51.100.1:65000",
            &[(1, "Desk", "239.69.1.1:5004", &[1])],
        );
        d.reachable = false;
        assert_eq!(
            source_of(&[d], &model::stream_key("Desk", "239.69.1.1:5004")),
            None
        );
    }

    #[test]
    fn the_request_names_the_phone_and_carries_the_inputs_in_order() {
        let e = request(
            "Desk (phone 50004)",
            &[3, 1],
            SocketAddrV4::new(PHONE, 50004),
        );
        assert_eq!(e.direction, OcaIODirection::Output);
        assert_eq!(e.user_label, "Desk (phone 50004)");
        assert_eq!(
            e.channel_map.0,
            vec![model::from_input(1, 3), model::from_input(2, 1)]
        );
        assert_eq!(
            e.adaptation_data,
            b"anyway-route-send 1\nname: Desk (phone 50004)\ngroup: 192.0.2.7:50004\n".to_vec()
        );
    }

    #[test]
    fn a_multicast_send_made_of_the_request_is_not_the_phones() {
        let mut e = request("Desk", &[1], SocketAddrV4::new(PHONE, 5004));
        e.stream_cast_mode = OcaMediaStreamCastMode::Multicast;
        assert!(!is_to_phone(&e));
        e.stream_cast_mode = OcaMediaStreamCastMode::Unicast;
        assert!(is_to_phone(&e));
    }

    const SDP: &str = "v=0\r\no=- 1 0 IN IP4 198.51.100.1\r\ns=Desk (phone 50004)\r\n\
        c=IN IP4 192.0.2.7\r\nt=0 0\r\nm=audio 50004 RTP/AVP 98\r\n\
        a=rtpmap:98 L24/48000/2\r\na=ptime:1\r\na=ts-refclk:local\r\na=mediaclk:direct=0\r\n";

    #[test]
    fn the_description_is_read_once_the_send_is_open() {
        let closed = b"anyway-route-send 1\nname: Desk\nidentity: 00\ngroup: 192.0.2.7:50004\n";
        assert_eq!(description(closed, PHONE), None);
        let open = format!(
            "anyway-route-send 1\nname: Desk\nidentity: 00\ngroup: 192.0.2.7:50004\n\n{SDP}"
        );
        let info = description(open.as_bytes(), PHONE).expect("read");
        assert_eq!(
            (info.destination, info.port, info.channels),
            (PHONE, 50004, 2)
        );
        // Sent somewhere else: not the phone's.
        assert_eq!(
            description(open.as_bytes(), Ipv4Addr::new(192, 0, 2, 8)),
            None
        );
    }

    /// Stands in for the engines: one engine, "e", reached, holding no endpoint; each send
    /// asked for is made as endpoint 7 (one of stream "Booth": 8), cast as `cast`, and never
    /// opens (with `opens`: opens at once, to the address asked for, as a stream of two
    /// channels; of one once `narrow`). What is asked of it is kept, in order.
    struct Fake {
        cast: OcaMediaStreamCastMode,
        opens: bool,
        narrow: std::sync::atomic::AtomicBool,
        /// The address each send was asked to, by endpoint.
        to: Mutex<std::collections::BTreeMap<u32, SocketAddrV4>>,
        calls: Mutex<Vec<String>>,
        /// The connection up now (the tests reconnect it).
        conn: AtomicU64,
        /// How long each delete takes, in ms (a slow engine).
        slow_delete_ms: AtomicU64,
    }

    /// Stream "Booth"'s key (its sends are endpoint 8).
    const BOOTH: &str = "239.69.1.3:5004|Booth";

    impl Engines for Arc<Fake> {
        fn mirrors(&self) -> Vec<Device> {
            vec![engine("e", &[])]
        }

        fn ask_send(
            &self,
            engine: &str,
            make: &dyn Fn(&Device) -> OcaMediaStreamEndpoint,
        ) -> Result<(OcaMediaStreamEndpoint, u64), CoreError> {
            let mut endpoint = make(&self.mirrors()[0]);
            self.calls.lock().unwrap().push(format!("ask {engine}"));
            let text = String::from_utf8_lossy(&endpoint.adaptation_data).into_owned();
            endpoint.id_internal = if endpoint.user_label.starts_with("Booth") {
                8
            } else {
                7
            };
            if let Some(to) = text
                .lines()
                .find_map(|l| l.strip_prefix("group: "))
                .and_then(|g| g.parse().ok())
            {
                self.to.lock().unwrap().insert(endpoint.id_internal, to);
            }
            endpoint.stream_cast_mode = self.cast;
            Ok((endpoint, self.conn.load(Ordering::SeqCst)))
        }

        fn adaptation_of(&self, _: &str, endpoint: u32) -> Result<Vec<u8>, CoreError> {
            let to = self.to.lock().unwrap().get(&endpoint).copied();
            let Some(to) = to.filter(|_| self.opens) else {
                return Ok(Vec::new());
            };
            let (ip, port) = (to.ip(), to.port());
            let wide = if self.narrow.load(Ordering::SeqCst) {
                1
            } else {
                2
            };
            Ok(format!(
                "anyway-route-send 1\nname: Stage\ngroup: {to}\n\n\
                 v=0\r\no=- 1 0 IN IP4 {ip}\r\ns=Stage (phone {port})\r\nc=IN IP4 {ip}\r\n\
                 t=0 0\r\nm=audio {port} RTP/AVP 98\r\na=rtpmap:98 L24/48000/{wide}\r\n\
                 a=ptime:1\r\na=ts-refclk:local\r\na=mediaclk:direct=0\r\n"
            )
            .into_bytes())
        }

        fn delete_endpoint(&self, engine: &str, endpoint: u32, _: u64) -> Result<(), CoreError> {
            std::thread::sleep(Duration::from_millis(
                self.slow_delete_ms.load(Ordering::SeqCst),
            ));
            self.calls
                .lock()
                .unwrap()
                .push(format!("delete {engine} {endpoint}"));
            Ok(())
        }

        fn conn_of(&self, _: &str) -> Option<u64> {
            Some(self.conn.load(Ordering::SeqCst))
        }
    }

    fn keeper(cast: OcaMediaStreamCastMode) -> (Keeper<Arc<Fake>>, Arc<Fake>) {
        let (k, fake, _) = keeper_in(cast, false, &format!("{cast:?}"));
        (k, fake)
    }

    /// A keeper of `cast` sends that open if `opens`, its listener playing into a test sound
    /// output, its state in a folder of its own (named after `tag`), which is given too.
    fn keeper_in(
        cast: OcaMediaStreamCastMode,
        opens: bool,
        tag: &str,
    ) -> (Keeper<Arc<Fake>>, Arc<Fake>, std::path::PathBuf) {
        let fake = Arc::new(Fake {
            cast,
            opens,
            narrow: std::sync::atomic::AtomicBool::new(false),
            to: Mutex::new(std::collections::BTreeMap::new()),
            calls: Mutex::new(Vec::new()),
            conn: AtomicU64::new(1),
            slow_delete_ms: AtomicU64::new(0),
        });
        let dir = std::env::temp_dir().join(format!(
            "anyway-route-mobile-keeper-{}-{tag}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        let sink = anyway_route::sink::TestSink::new(2, 48_000);
        let listener = Arc::new(Listener::new(
            dir.clone(),
            Arc::new(|| Ipv4Addr::LOCALHOST),
            Arc::new(move || Ok(Box::new(sink.clone()) as _)),
            Arc::new(|| {}),
        ));
        let here: crate::Here = Arc::new(|| Ipv4Addr::LOCALHOST);
        (Keeper::new(fake.clone(), listener, here), fake, dir)
    }

    /// Waits until `good` holds, at most ten seconds; says `what` if it never does.
    fn until(what: &str, mut good: impl FnMut() -> bool) {
        let start = Instant::now();
        while !good() {
            assert!(
                start.elapsed() < Duration::from_secs(10),
                "not within ten seconds: {what}"
            );
            std::thread::sleep(Duration::from_millis(50));
        }
    }

    fn on(ear: Ear, channel: u16) -> MapEntry {
        MapEntry {
            output: ear.output(),
            channel,
        }
    }

    /// `channel` in both ears.
    fn both(channel: u16) -> Vec<MapEntry> {
        vec![on(Ear::Left, channel), on(Ear::Right, channel)]
    }

    /// Asks for a send of `stream` and plays `map` from it, as `MobileCore` does.
    fn listen_to(k: &Keeper<Arc<Fake>>, stream: &str, map: Vec<MapEntry>) -> Result<(), CoreError> {
        let generation = k.restart_stream(stream);
        let asked = k.ask("e", stream, &[1])?.expect("a send to the phone");
        let played = k.play(
            stream.into(),
            &asked.info,
            map,
            Some(("e".into(), vec![1], &asked)),
            generation,
        );
        k.started(stream);
        played
    }

    /// Asks for a send of "Stage" and plays its channel 2 in both ears.
    fn listen(k: &Keeper<Arc<Fake>>) -> Result<(), CoreError> {
        listen_to(k, "Stage", both(2))
    }

    fn playing(k: &Keeper<Arc<Fake>>) -> bool {
        !k.inner.listener.report().is_empty()
    }

    /// Review I1 of #138: a stop is silent at once. The listener stops first; the sends are
    /// deleted on their engines after, in the background, however slow an engine is to answer.
    #[test]
    fn a_stop_is_silent_at_once_and_deletes_the_sends_after() {
        let (k, fake, dir) = keeper_in(OcaMediaStreamCastMode::Unicast, true, "silent-first");
        listen_to(&k, "Stage", vec![on(Ear::Left, 1)]).expect("Stage plays");
        assert!(playing(&k));
        // An engine that takes three seconds to answer a delete.
        fake.slow_delete_ms.store(3_000, Ordering::SeqCst);
        let began = Instant::now();
        k.stop();
        let took = began.elapsed();
        assert!(!playing(&k), "silent once stop returns");
        assert!(
            took < Duration::from_millis(1_500),
            "the stop waited {took:?} for the engine"
        );
        assert!(k.held().is_empty(), "nothing held after a stop");
        assert_eq!(*fake.calls.lock().unwrap(), ["ask e"], "not deleted yet");
        k.until_deleted();
        assert_eq!(*fake.calls.lock().unwrap(), ["ask e", "delete e 7"]);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A send lives only as long as the connection it was made on: ended after a reconnect
    /// (another device may answer there now), no delete goes out, and nothing is held.
    #[test]
    fn a_send_of_a_connection_gone_is_not_deleted_on_the_next() {
        let (k, fake, dir) = keeper_in(OcaMediaStreamCastMode::Unicast, true, "reconnected");
        listen_to(&k, "Stage", vec![on(Ear::Left, 1)]).expect("Stage plays");
        assert_eq!(k.held().get("Stage").map(|h| h.conn), Some(1));
        fake.conn.store(2, Ordering::SeqCst);
        k.end_stream("Stage");
        assert_eq!(
            *fake.calls.lock().unwrap(),
            ["ask e"],
            "a delete on the next connection"
        );
        assert!(k.held().is_empty());
        listen_to(&k, "Stage", vec![on(Ear::Left, 1)]).expect("Stage plays");
        fake.conn.store(3, Ordering::SeqCst);
        k.stop();
        assert_eq!(*fake.calls.lock().unwrap(), ["ask e", "ask e"]);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn two_streams_hold_two_sends_and_ending_one_keeps_the_other() {
        let (k, fake, dir) = keeper_in(OcaMediaStreamCastMode::Unicast, true, "two-sends");
        listen_to(&k, "Stage", vec![on(Ear::Left, 1)]).expect("Stage plays");
        listen_to(&k, BOOTH, vec![on(Ear::Right, 1)]).expect("Booth plays");
        assert_eq!(*fake.calls.lock().unwrap(), ["ask e", "ask e"]);
        assert_eq!(k.inner.listener.streams(), ["Stage", BOOTH]);
        k.end_stream(BOOTH);
        assert_eq!(
            *fake.calls.lock().unwrap(),
            ["ask e", "ask e", "delete e 8"]
        );
        assert_eq!(k.inner.listener.streams(), ["Stage"]);
        k.stop();
        k.until_deleted();
        assert_eq!(
            *fake.calls.lock().unwrap(),
            ["ask e", "ask e", "delete e 8", "delete e 7"]
        );
        assert!(!playing(&k));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn moving_an_ear_within_a_stream_asks_nothing() {
        let (k, fake, dir) = keeper_in(OcaMediaStreamCastMode::Unicast, true, "move-ear");
        listen_to(&k, "Stage", vec![on(Ear::Left, 2)]).expect("plays");
        let moved = vec![on(Ear::Left, 2), on(Ear::Right, 1)];
        k.set_map("Stage", moved.clone()).unwrap();
        assert_eq!(*fake.calls.lock().unwrap(), ["ask e"]);
        assert_eq!(k.inner.listener.map_of("Stage"), Some(moved));
        assert_eq!(
            k.set_map(BOOTH, both(1)),
            Err(CoreError::NotFound),
            "a stream not held"
        );
        k.stop();
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_cancel_cuts_short_every_ask_under_way() {
        let (k, fake, dir) = keeper_in(OcaMediaStreamCastMode::Unicast, true, "cut-two");
        let (ga, gb) = (k.restart_stream("Stage"), k.restart_stream(BOOTH));
        let a = k.ask("e", "Stage", &[1]).unwrap().unwrap();
        let b = k.ask("e", BOOTH, &[1]).unwrap().unwrap();
        k.cancel();
        for (stream, asked, generation) in [("Stage", &a, ga), (BOOTH, &b, gb)] {
            let played = k.play(
                stream.into(),
                &asked.info,
                vec![on(Ear::Left, 1)],
                Some(("e".into(), vec![1], asked)),
                generation,
            );
            assert!(played.is_err(), "{stream} refused");
        }
        assert!(!playing(&k), "nothing plays");
        assert_eq!(
            *fake.calls.lock().unwrap(),
            ["ask e", "ask e", "delete e 7", "delete e 8"]
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Review finding 2: an interrupt cuts short only the streams being started. Stage plays
    /// over a send on L; Booth's start on R is interrupted; then the engine no longer lists
    /// Stage's send (the fake lists none): Stage's keeping asks for it again.
    #[test]
    fn an_interrupt_keeps_the_sends_of_streams_already_playing() {
        let (k, fake, dir) = keeper_in(OcaMediaStreamCastMode::Unicast, true, "interrupt-one");
        listen_to(&k, "Stage", vec![on(Ear::Left, 1)]).expect("Stage plays");
        let gb = k.restart_stream(BOOTH);
        let b = k.ask("e", BOOTH, &[1]).unwrap().unwrap();
        k.cancel();
        let played = k.play(
            BOOTH.into(),
            &b.info,
            vec![on(Ear::Right, 1)],
            Some(("e".into(), vec![1], &b)),
            gb,
        );
        assert!(played.is_err(), "Booth refused");
        until("Stage's send is asked for again", || {
            let calls = fake.calls.lock().unwrap();
            calls.iter().filter(|c| *c == "ask e").count() == 3
        });
        assert_eq!(k.inner.listener.streams(), ["Stage"]);
        k.stop();
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Re-review: a cancel landing after a start has played, before it is marked started,
    /// leaves it playing and kept: `play` takes it out of the starts under way in its turn.
    #[test]
    fn a_cancel_just_after_a_start_played_leaves_it_kept() {
        let (k, fake, dir) = keeper_in(OcaMediaStreamCastMode::Unicast, true, "cancel-after");
        let generation = k.restart_stream("Stage");
        let asked = k.ask("e", "Stage", &[1]).unwrap().unwrap();
        k.play(
            "Stage".into(),
            &asked.info,
            vec![on(Ear::Left, 1)],
            Some(("e".into(), vec![1], &asked)),
            generation,
        )
        .expect("Stage plays");
        k.cancel();
        k.started("Stage");
        until("Stage's send is asked for again", || {
            let calls = fake.calls.lock().unwrap();
            calls.iter().filter(|c| *c == "ask e").count() == 2
        });
        assert_eq!(k.inner.listener.streams(), ["Stage"]);
        k.stop();
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn ending_one_stream_cuts_short_its_ask_only() {
        let (k, fake, dir) = keeper_in(OcaMediaStreamCastMode::Unicast, true, "end-one");
        let (ga, gb) = (k.restart_stream("Stage"), k.restart_stream(BOOTH));
        let a = k.ask("e", "Stage", &[1]).unwrap().unwrap();
        let b = k.ask("e", BOOTH, &[1]).unwrap().unwrap();
        k.end_stream(BOOTH);
        assert!(k
            .play(
                BOOTH.into(),
                &b.info,
                vec![on(Ear::Right, 1)],
                Some(("e".into(), vec![1], &b)),
                gb,
            )
            .is_err());
        k.play(
            "Stage".into(),
            &a.info,
            vec![on(Ear::Left, 1)],
            Some(("e".into(), vec![1], &a)),
            ga,
        )
        .expect("Stage plays");
        assert_eq!(k.inner.listener.streams(), ["Stage"]);
        assert_eq!(
            *fake.calls.lock().unwrap(),
            ["ask e", "ask e", "delete e 8"]
        );
        k.stop();
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// B-2026-12-21-d: the send asked for again while listening (the engine no longer held
    /// it), and the listen from it failing to start: the send is ended, not held by the engine
    /// with nothing playing it until the next end; and not asked for again.
    #[test]
    fn a_send_asked_for_again_that_does_not_start_playing_is_ended() {
        let (k, fake, dir) = keeper_in(OcaMediaStreamCastMode::Unicast, true, "again-fails");
        listen(&k).expect("plays");
        assert!(playing(&k));
        // The next listen cannot start: the send asked for again has one channel, and the
        // listening plays channel 2.
        fake.narrow.store(true, Ordering::SeqCst);
        // The engine's mirror lists no endpoint 7: it is asked for again, and let go of.
        until("the send asked for again is ended", || {
            fake.calls.lock().unwrap().iter().any(|c| c == "delete e 7")
        });
        assert_eq!(
            *fake.calls.lock().unwrap(),
            ["ask e", "ask e", "delete e 7"]
        );
        assert!(!playing(&k), "nothing plays");
        // Ended: not asked for again.
        std::thread::sleep(LOOK_EVERY + ASK_AGAIN_FIRST + Duration::from_millis(500));
        assert_eq!(fake.calls.lock().unwrap().len(), 3);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// B-2026-12-21-d: a stop landing between the ask and the listen (a person stops while
    /// the send to the phone opens): nothing plays, and the send is gone.
    #[test]
    fn a_stop_between_the_ask_and_the_listen_leaves_nothing_playing() {
        let (k, fake, dir) = keeper_in(OcaMediaStreamCastMode::Unicast, true, "stop-between");
        let generation = k.restart_stream("Stage");
        let asked = k.ask("e", "Stage", &[1]).unwrap().unwrap();
        k.stop();
        let played = k.play(
            "Stage".into(),
            &asked.info,
            both(1),
            Some(("e".into(), vec![1], &asked)),
            generation,
        );
        assert!(played.is_err(), "refused");
        assert!(!playing(&k), "nothing plays");
        k.until_deleted();
        assert_eq!(*fake.calls.lock().unwrap(), ["ask e", "delete e 7"]);
        // Nor by multicast.
        let generation = k.restart_stream("Stage");
        k.stop();
        assert!(k
            .play("Stage".into(), &asked.info, both(1), None, generation)
            .is_err());
        assert!(!playing(&k), "nothing plays");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// An interrupt there (a newer pick): nothing plays, and the send asked for is let go of.
    #[test]
    fn an_interrupt_between_the_ask_and_the_listen_lets_the_send_go() {
        let (k, fake, dir) = keeper_in(OcaMediaStreamCastMode::Unicast, true, "cut-between");
        let generation = k.restart_stream("Stage");
        let asked = k.ask("e", "Stage", &[1]).unwrap().unwrap();
        k.cancel();
        let played = k.play(
            "Stage".into(),
            &asked.info,
            both(1),
            Some(("e".into(), vec![1], &asked)),
            generation,
        );
        assert!(played.is_err(), "refused");
        assert!(!playing(&k), "nothing plays");
        assert_eq!(*fake.calls.lock().unwrap(), ["ask e", "delete e 7"]);
        // And with no stop, it plays, and a stop ends both.
        listen(&k).expect("plays");
        assert!(playing(&k));
        k.stop();
        assert!(!playing(&k));
        k.until_deleted();
        assert_eq!(
            *fake.calls.lock().unwrap(),
            ["ask e", "delete e 7", "ask e", "delete e 7"]
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// An engine that answered the ask with a multicast send (it does not make sends to a
    /// phone): that send is deleted on that engine, and the stream is heard by multicast.
    #[test]
    fn an_ask_answered_with_a_multicast_send_deletes_it() {
        let (k, fake) = keeper(OcaMediaStreamCastMode::Multicast);
        assert!(matches!(k.ask("e", "Stage", &[1, 2]), Ok(None)));
        assert_eq!(*fake.calls.lock().unwrap(), ["ask e", "delete e 7"]);
    }

    /// A keeping is of the ask's generation, not of the one current when it is started: an
    /// end or a cancel that came between the ask and the keep leaves nothing kept.
    #[test]
    fn a_keep_after_a_cancel_since_the_ask_keeps_nothing() {
        let (k, fake) = keeper(OcaMediaStreamCastMode::Unicast);
        k.restart_stream("Stage");
        let asked = k.token();
        k.cancel();
        assert!(!k.keep("e".into(), "Stage".into(), vec![1], asked));
        let asked = k.token();
        assert!(k.keep("e".into(), "Stage".into(), vec![1], asked));
        k.end_stream("Stage");
        assert!(fake.calls.lock().unwrap().is_empty());
    }

    #[test]
    fn two_phones_ask_for_two_names() {
        assert_ne!(send_name("Desk", 50004), send_name("Desk", 50006));
        assert_eq!(
            send_name(&"x".repeat(300), 1).chars().count(),
            200 + " (phone 1)".len()
        );
    }
}

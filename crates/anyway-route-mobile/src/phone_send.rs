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

use std::net::{Ipv4Addr, SocketAddrV4};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use anyway_control_client::model::{
    OcaIODirection, OcaMediaStreamCastMode, OcaMediaStreamEndpoint, OcaMultiMap, OcaSecurityType,
};
use anyway_control_face::transport::no_stream_mode;
use anyway_route::core::view::{self as model, Device};
use anyway_stream::proto::sdp::{Sdp, StreamInfo};

use crate::api::CoreError;
use crate::control::Control;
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
    /// Every device's mirror, as it stands.
    fn snapshot(&self) -> Vec<Device>;
    /// Asks engine `engine` for `endpoint`; the endpoint as the engine made it.
    fn ask_send(
        &self,
        engine: &str,
        endpoint: OcaMediaStreamEndpoint,
    ) -> Result<OcaMediaStreamEndpoint, CoreError>;
    /// Engine `engine`'s endpoint `endpoint`'s adaptation data, read now.
    fn adaptation_of(&self, engine: &str, endpoint: u32) -> Result<Vec<u8>, CoreError>;
    /// Deletes engine `engine`'s endpoint `endpoint`.
    fn delete_endpoint(&self, engine: &str, endpoint: u32) -> Result<(), CoreError>;
}

impl Engines for Control {
    fn snapshot(&self) -> Vec<Device> {
        Control::snapshot(self)
    }

    fn ask_send(
        &self,
        engine: &str,
        endpoint: OcaMediaStreamEndpoint,
    ) -> Result<OcaMediaStreamEndpoint, CoreError> {
        Control::ask_send(self, engine, endpoint)
    }

    fn adaptation_of(&self, engine: &str, endpoint: u32) -> Result<Vec<u8>, CoreError> {
        Control::adaptation_of(self, engine, endpoint)
    }

    fn delete_endpoint(&self, engine: &str, endpoint: u32) -> Result<(), CoreError> {
        Control::delete_endpoint(self, engine, endpoint)
    }
}

/// The send to the phone the listening plays, kept while it listens: asked for again when the
/// engine no longer holds it (the phone's session with it closed and opened again, say), with
/// longer waits while asking fails; ended when the listening stops or moves on.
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
    /// The send held: (engine, endpoint).
    held: Mutex<Option<(String, u32)>>,
    /// Raised by every end: a keeping, or an ask, of an older one stops.
    generation: AtomicU64,
    /// One start, play, stop or re-start of the listening at a time, each with its look at the
    /// generation: a stop landing between an ask and the listen it is for can no longer leave
    /// the listener playing (the listen looks at the generation in its turn, after the stop's
    /// or before it), and a listening that saw itself ended can no longer stop a newer one's.
    turn: Mutex<()>,
}

impl<E: Engines> Keeper<E> {
    pub fn new(control: E, listener: Arc<Listener>, here: crate::Here) -> Keeper<E> {
        Keeper {
            inner: Arc::new(Inner {
                control,
                listener,
                here,
                held: Mutex::new(None),
                generation: AtomicU64::new(0),
                turn: Mutex::new(()),
            }),
        }
    }

    fn generation(&self) -> u64 {
        self.inner.generation.load(Ordering::SeqCst)
    }

    fn turn(&self) -> std::sync::MutexGuard<'_, ()> {
        self.inner
            .turn
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
    }

    /// Before a new listen: ends the send held and its keeping, and stops the listener (in one
    /// turn: once it has stopped, nothing starts it again from the send before). The
    /// generation the new listen is of, for [`Keeper::play`].
    pub fn restart(&self) -> u64 {
        let _turn = self.turn();
        self.end();
        self.inner.listener.stop();
        self.generation()
    }

    /// Stops listening: ends the send held and its keeping, and stops the listener, in one
    /// turn (a [`Keeper::play`] under way plays either before, and is stopped, or after, and
    /// plays nothing).
    pub fn stop(&self) {
        let _turn = self.turn();
        self.end();
        self.inner.listener.stop();
    }

    /// Plays `channels` of `stream` from `info`, the listen of `generation` ([`Keeper::restart`]);
    /// with `asked`, from the send to the phone engine `engine` gave for `inputs`, kept while it
    /// plays ([`Keeper::keep`]). In one turn, and only if nothing ended or cut short the
    /// listening since `generation`: else nothing is started, the send asked for is let go of,
    /// and it is refused. A listen that fails ends the send.
    pub fn play(
        &self,
        stream: String,
        info: &StreamInfo,
        channels: Vec<u16>,
        asked: Option<(String, Vec<u16>, &Asked)>,
        generation: u64,
    ) -> Result<(), CoreError> {
        let _turn = self.turn();
        if self.generation() != generation {
            if let Some((engine, _, asked)) = &asked {
                self.let_go(engine, asked.endpoint);
            }
            return Err(CoreError::refused("the listening stopped"));
        }
        let played = self.inner.listener.listen(&stream, info, &channels);
        match (&played, asked) {
            (Err(_), _) => self.end(),
            (Ok(()), Some((engine, inputs, asked))) => {
                let _ = self.keep(engine, stream, inputs, channels, asked.generation);
            }
            (Ok(()), None) => {}
        }
        played
    }

    /// Ends the send held, and the keeping of it (an engine gone ends it by itself).
    pub fn end(&self) {
        self.inner.generation.fetch_add(1, Ordering::SeqCst);
        let held = self
            .inner
            .held
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .take();
        if let Some((engine, endpoint)) = held {
            let _ = self.inner.control.delete_endpoint(&engine, endpoint);
        }
    }

    /// Asks engine `engine` for a send of `inputs` to the phone, for stream `stream` (its
    /// key), and waits for its description ([`SEND_WAIT`] at most). None: the engine does
    /// not make sends to a phone (what it made instead is deleted), so the stream is heard by
    /// multicast. With the description, the generation it was asked in, for [`Keeper::keep`]:
    /// an [`Keeper::end`] or [`Keeper::cancel`] after the ask then ends the keeping too.
    pub fn ask(
        &self,
        engine: &str,
        stream: &str,
        inputs: &[u16],
    ) -> Result<Option<Asked>, CoreError> {
        let generation = self.generation();
        let (control, phone) = (&self.inner.control, (self.inner.here)());
        let port = free_port(phone)
            .map_err(|e| CoreError::refused(format!("no port to receive on: {e}")))?;
        let name = send_name(&model::stream_name(stream).unwrap_or_default(), port);
        let made = control.ask_send(
            engine,
            request(&name, inputs, SocketAddrV4::new(phone, port)),
        )?;
        let endpoint = made.id_internal;
        if deleted_unless_to_phone(&made, |ep| {
            let _ = control.delete_endpoint(engine, ep);
        }) {
            return Ok(None);
        }
        // Held before the wait looks at the generation: an end while it was asked for (which
        // found nothing held) is seen there, and this send let go of.
        *self
            .inner
            .held
            .lock()
            .unwrap_or_else(PoisonError::into_inner) = Some((engine.to_string(), endpoint));
        let looked = wait_open(
            &self.inner.generation,
            generation,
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
            })),
            Ok(Waited::Stopped) => {
                self.let_go(engine, endpoint);
                Err(CoreError::refused("the listening stopped"))
            }
            Ok(Waited::TimedOut) => {
                // Only this send: the keeping that asked goes on asking (its generation stays).
                self.let_go(engine, endpoint);
                Err(CoreError::refused(
                    "the engine has not started its send to the phone (it may need a wired network or a PTP clock)",
                ))
            }
            Err(e) => {
                self.let_go(engine, endpoint);
                Err(e)
            }
        }
    }

    /// Cuts short an [`Keeper::ask`] under way and the keeping of a send, with no call to an
    /// engine (it returns at once: for the main thread): the ask deletes what it was given
    /// itself. The send held is let go of at the next [`Keeper::end`].
    pub fn cancel(&self) {
        self.inner.generation.fetch_add(1, Ordering::SeqCst);
    }

    /// Deletes send `endpoint` of `engine` if it is the one held.
    fn let_go(&self, engine: &str, endpoint: u32) {
        let mine = {
            let mut held = self
                .inner
                .held
                .lock()
                .unwrap_or_else(PoisonError::into_inner);
            let mine = held
                .as_ref()
                .is_some_and(|(e, ep)| e == engine && *ep == endpoint);
            if mine {
                *held = None;
            }
            mine
        };
        if mine {
            let _ = self.inner.control.delete_endpoint(engine, endpoint);
        }
    }

    /// Keeps the send held while the listening it plays goes on (until the next [`Keeper::end`]):
    /// once engine `engine` is reached and no longer holds it, it is asked for again, and
    /// `stream`'s `channels` played from it. `generation` is the ask's ([`Asked::generation`]):
    /// an end or a cancel since that ask, and there is nothing to keep (false; no keeping is
    /// started).
    pub fn keep(
        &self,
        engine: String,
        stream: String,
        inputs: Vec<u16>,
        channels: Vec<u16>,
        generation: u64,
    ) -> bool {
        if self.generation() != generation {
            return false;
        }
        let this = self.clone();
        std::thread::Builder::new()
            .name("phone-send".into())
            .spawn(move || this.keeping(generation, &engine, &stream, &inputs, &channels))
            .is_ok()
    }

    /// Sleeps `d`, a little at a time; false once the keeping is over.
    fn wait(&self, generation: u64, d: Duration) -> bool {
        let end = Instant::now() + d;
        while Instant::now() < end {
            if self.generation() != generation {
                return false;
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        self.generation() == generation
    }

    fn keeping(
        &self,
        generation: u64,
        engine: &str,
        stream: &str,
        inputs: &[u16],
        channels: &[u16],
    ) {
        let mut again = ASK_AGAIN_FIRST;
        while self.wait(generation, LOOK_EVERY) {
            let held = self
                .inner
                .held
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .clone();
            let devices = self.inner.control.snapshot();
            let Some(d) = devices.iter().find(|d| d.id == engine) else {
                return;
            };
            let gone = match (&held, &d.endpoints) {
                _ if !d.reachable || d.endpoints_stale => false,
                (None, _) => true,
                (Some((_, ep)), Some(eps)) => !eps.iter().any(|e| e.id_internal == *ep),
                (Some(_), None) => false,
            };
            if !gone {
                continue;
            }
            *self
                .inner
                .held
                .lock()
                .unwrap_or_else(PoisonError::into_inner) = None;
            if !self.wait(generation, again) {
                return;
            }
            match self.ask(engine, stream, inputs) {
                Ok(Some(Asked { info, .. })) => {
                    let _turn = self.turn();
                    // Stopped meanwhile: nothing is started (the stop let go of the send, or
                    // the next end does).
                    if self.generation() != generation {
                        return;
                    }
                    again = ASK_AGAIN_FIRST;
                    // Not started again: the listening is over (what it played is gone),
                    // so the send is ended, not held with nothing playing it, and the
                    // listener stopped.
                    if self.inner.listener.listen(stream, &info, channels).is_err() {
                        self.end();
                        self.inner.listener.stop();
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

/// A send to the phone that opened: its description, the generation it was asked in, and its
/// endpoint on the engine.
#[derive(Debug)]
pub struct Asked {
    pub info: StreamInfo,
    pub generation: u64,
    pub endpoint: u32,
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
    /// The listening moved on (`generation` is no longer `at`).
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
    mut look: impl FnMut() -> Result<Option<T>, CoreError>,
) -> Result<Waited<T>, CoreError> {
    let start = Instant::now();
    loop {
        if generation.load(Ordering::SeqCst) != at {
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

    #[test]
    fn a_wait_for_a_send_ends_within_a_poll_of_a_stop() {
        let generation = Arc::new(AtomicU64::new(0));
        let bump = generation.clone();
        let began = Instant::now();
        let stopper = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(150));
            bump.fetch_add(1, Ordering::SeqCst);
        });
        let waited = wait_open(&generation, 0, Duration::from_secs(5), POLL_EVERY, || {
            Ok::<Option<u8>, CoreError>(None)
        });
        stopper.join().unwrap();
        assert_eq!(waited, Ok(Waited::Stopped));
        assert!(
            began.elapsed() < Duration::from_millis(150) + POLL_EVERY * 2,
            "{:?}",
            began.elapsed()
        );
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
    /// asked for is made as endpoint 7, cast as `cast`, and never opens (with `opens`: opens
    /// at once, to the address asked for, as a stream of two channels; of one once `narrow`).
    /// What is asked of it is kept, in order.
    struct Fake {
        cast: OcaMediaStreamCastMode,
        opens: bool,
        narrow: std::sync::atomic::AtomicBool,
        /// The address the last send was asked to.
        to: Mutex<Option<SocketAddrV4>>,
        calls: Mutex<Vec<String>>,
    }

    impl Engines for Arc<Fake> {
        fn snapshot(&self) -> Vec<Device> {
            vec![engine("e", &[])]
        }

        fn ask_send(
            &self,
            engine: &str,
            mut endpoint: OcaMediaStreamEndpoint,
        ) -> Result<OcaMediaStreamEndpoint, CoreError> {
            self.calls.lock().unwrap().push(format!("ask {engine}"));
            let text = String::from_utf8_lossy(&endpoint.adaptation_data).into_owned();
            *self.to.lock().unwrap() = text
                .lines()
                .find_map(|l| l.strip_prefix("group: "))
                .and_then(|g| g.parse().ok());
            endpoint.id_internal = 7;
            endpoint.stream_cast_mode = self.cast;
            Ok(endpoint)
        }

        fn adaptation_of(&self, _: &str, _: u32) -> Result<Vec<u8>, CoreError> {
            let to = *self.to.lock().unwrap();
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

        fn delete_endpoint(&self, engine: &str, endpoint: u32) -> Result<(), CoreError> {
            self.calls
                .lock()
                .unwrap()
                .push(format!("delete {engine} {endpoint}"));
            Ok(())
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
            to: Mutex::new(None),
            calls: Mutex::new(Vec::new()),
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

    /// Asks for a send of "Stage" and plays its channel 2, as `MobileCore::listen` does.
    fn listen(k: &Keeper<Arc<Fake>>) -> Result<(), CoreError> {
        let generation = k.restart();
        let asked = k.ask("e", "Stage", &[1])?.expect("a send to the phone");
        k.play(
            "Stage".into(),
            &asked.info,
            vec![2],
            Some(("e".into(), vec![1], &asked)),
            generation,
        )
    }

    /// B-2026-12-21-d: the send asked for again while listening (the engine no longer held
    /// it), and the listen from it failing to start: the send is ended, not held by the engine
    /// with nothing playing it until the next end; and not asked for again.
    #[test]
    fn a_send_asked_for_again_that_does_not_start_playing_is_ended() {
        let (k, fake, dir) = keeper_in(OcaMediaStreamCastMode::Unicast, true, "again-fails");
        listen(&k).expect("plays");
        assert!(k.inner.listener.stats().is_some());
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
        assert!(k.inner.listener.stats().is_none(), "nothing plays");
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
        let generation = k.restart();
        let asked = k.ask("e", "Stage", &[1]).unwrap().unwrap();
        k.stop();
        let played = k.play(
            "Stage".into(),
            &asked.info,
            vec![1],
            Some(("e".into(), vec![1], &asked)),
            generation,
        );
        assert!(played.is_err(), "refused");
        assert!(k.inner.listener.stats().is_none(), "nothing plays");
        assert_eq!(*fake.calls.lock().unwrap(), ["ask e", "delete e 7"]);
        // Nor by multicast.
        let generation = k.restart();
        k.stop();
        assert!(k
            .play("Stage".into(), &asked.info, vec![1], None, generation)
            .is_err());
        assert!(k.inner.listener.stats().is_none(), "nothing plays");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// An interrupt there (a newer pick): nothing plays, and the send asked for is let go of.
    #[test]
    fn an_interrupt_between_the_ask_and_the_listen_lets_the_send_go() {
        let (k, fake, dir) = keeper_in(OcaMediaStreamCastMode::Unicast, true, "cut-between");
        let generation = k.restart();
        let asked = k.ask("e", "Stage", &[1]).unwrap().unwrap();
        k.cancel();
        let played = k.play(
            "Stage".into(),
            &asked.info,
            vec![1],
            Some(("e".into(), vec![1], &asked)),
            generation,
        );
        assert!(played.is_err(), "refused");
        assert!(k.inner.listener.stats().is_none(), "nothing plays");
        assert_eq!(*fake.calls.lock().unwrap(), ["ask e", "delete e 7"]);
        // And with no stop, it plays, and a stop ends both.
        listen(&k).expect("plays");
        assert!(k.inner.listener.stats().is_some());
        k.stop();
        assert!(k.inner.listener.stats().is_none());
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
        let asked = k.generation();
        k.cancel();
        assert!(!k.keep("e".into(), "Stage".into(), vec![1], vec![1], asked));
        let asked = k.generation();
        assert!(k.keep("e".into(), "Stage".into(), vec![1], vec![1], asked));
        k.end();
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

// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

//! The TCP connection to one device, which ends at once.
//!
//! A TCP connection that is closed politely goes on in the system: what was written and has not
//! arrived is sent again for a minute and more, after the app has let go of it. A change the
//! phone has given up would then be made when the way is back, over what somebody has set since.
//! So this one is closed with SO_LINGER at zero (an abortive close: a reset, and nothing unsent
//! kept), which Linux, Android, macOS, iOS and Windows all have, for IPv4 and IPv6. It is set as
//! the connection is made, so that it holds however the connection ends: an app that is stopped,
//! too.
//!
//! What has arrived before is the engine's: it may still carry that out, and the phone sees it
//! when it reads the engine anew.

use std::collections::{BTreeMap, VecDeque};
use std::future::Future;
use std::io;
use std::net::SocketAddr;
use std::ops::Deref;
use std::pin::Pin;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::task::{Context, Poll};
use std::time::{Duration, Instant};

use anyway_control_client::model::{EventId, OcaObservationListEventData};
use anyway_control_client::ocp1::{
    decode_pdu, from_bytes, Command, Framer, Pdu, PropertyChangedRaw,
};
use anyway_control_client::{Call, Caller, Error, Limits, Proxy};
use anyway_control_face::numbers::objects;
use anyway_control_net::controller::{connect_stream, Client};
use tokio::io::{AsyncRead, AsyncWrite, ReadBuf};
use tokio::net::TcpStream;
use tokio::sync::Notify;

use crate::awake::steady_ms;
use crate::control::single;
use crate::talk::{Given, Talk};

/// As many bytes in one piece are of a large answer: keep-alives and notices are smaller.
const LARGE_PIECE: usize = 512;

/// OcaNumericObserverList's Observation: a list of levels.
pub(crate) const OBSERVATION: EventId = EventId { level: 3, index: 1 };
/// The most of one list's readings kept until they are taken: a second's.
const READINGS_MOST: usize = 10;

/// One reading of a list of levels: the order of the engine's endpoints and ports it is in
/// ([`Link::order`]), and a peak then an RMS a channel.
pub(crate) type Reading = (u64, Vec<f64>);

/// The lists of levels followed on this connection, read where they come in: a list is by
/// position, and only here is it known which change of the endpoints came before it.
struct Lists {
    /// Another number after each change of the engine's endpoints or ports, and on each
    /// connection.
    order: u64,
    /// By the list's object: how many follow it, and what came and is not taken yet.
    by: BTreeMap<u32, (usize, VecDeque<Reading>)>,
}

impl Lists {
    fn new() -> Lists {
        static LINKS: AtomicU64 = AtomicU64::new(1);
        Lists {
            order: LINKS.fetch_add(1, Ordering::Relaxed) << 32,
            by: BTreeMap::new(),
        }
    }

    /// Takes a notification of `emitter`; whether it is a list of levels.
    fn heard(&mut self, emitter: u32, event: EventId, data: &[u8]) -> bool {
        if emitter == objects::STREAMS {
            /// OcaMediaTransportApplication's Ports and Endpoints.
            const PLACES: [u16; 2] = [1, 10];
            let changed = PropertyChangedRaw::parse(data);
            let is =
                changed.is_ok_and(|c| c.property.level == 3 && PLACES.contains(&c.property.index));
            self.order += u64::from(is);
            return false;
        }
        if event != OBSERVATION {
            return false;
        }
        let Some((_, kept)) = self.by.get_mut(&emitter) else {
            return false;
        };
        if let Ok(said) = from_bytes::<OcaObservationListEventData>(data) {
            kept.push_back((self.order, said.reading));
            if kept.len() > READINGS_MOST {
                kept.pop_front();
            }
        }
        true
    }
}

/// The stream, until it is cut; its connection's task and every [`Link`] share it.
#[derive(Clone)]
struct Line {
    stream: Arc<Mutex<Option<TcpStream>>>,
    /// The bytes that came, all told.
    heard: Arc<AtomicU64>,
    /// When some came last, by the steady clock in ms.
    came: Arc<AtomicU64>,
    talk: Arc<Mutex<Talk>>,
    /// What came, cut into messages, and what it gives of the engine's endpoints.
    said: Arc<Mutex<(Framer, Given)>>,
    lists: Arc<Mutex<Lists>>,
    /// Of [`Line::heard`], the bytes that were levels: they are no sign that an answer is coming.
    levels: Arc<AtomicU64>,
    /// What went, likewise.
    went: Arc<Mutex<Framer>>,
}

fn held<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Notes in `given` what `pdu` is to it, an answer or the endpoints given by the engine itself,
/// and in `lists` the levels. Whether it was levels and nothing else.
fn note(pdu: &[u8], given: &mut Given, lists: &mut Lists) -> bool {
    /// OcaMediaTransportApplication's Endpoints.
    fn endpoints(emitter: u32, data: &[u8]) -> Option<&[u8]> {
        let changed = PropertyChangedRaw::parse(data).ok()?;
        let is = (changed.property.level, changed.property.index) == (3, 10);
        (emitter == objects::STREAMS && is).then_some(changed.value)
    }
    /// AddEndpoint, DeleteEndpoint, ApplyEndpointCommand, SetEndpointChannelMap, and the one of
    /// single entries: a pick's.
    fn changes(m: &Command) -> bool {
        let whole = m.method.level == 3 && matches!(m.method.index, 25 | 26 | 27 | 30);
        m.target == objects::STREAMS && whole
            || m.target == single::OBJECT && m.method == single::CHANGE
    }
    match decode_pdu(pdu).map(|d| d.pdu) {
        Ok(Pdu::Responses(all)) => all.iter().for_each(|r| given.answer(r.handle)),
        Ok(Pdu::Commands { messages, .. }) => {
            let first = messages.iter().find(|m| changes(m));
            first.into_iter().for_each(|m| given.change(m.handle));
        }
        Ok(Pdu::Notifications1(all)) => {
            let levels = all.iter().map(|n| lists.heard(n.emitter, n.event, n.data));
            if levels.fold(true, |all, one| all & one) {
                return true;
            }
            let all = all.iter().filter_map(|n| endpoints(n.emitter, n.data));
            all.for_each(|list| given.list(list));
        }
        Ok(Pdu::Notifications2(all)) => {
            let levels = all.iter().map(|n| lists.heard(n.emitter, n.event, n.data));
            if levels.fold(true, |all, one| all & one) {
                return true;
            }
            let all = all.iter().filter_map(|n| endpoints(n.emitter, n.data));
            all.for_each(|list| given.list(list));
        }
        _ => {}
    }
    false
}

impl Line {
    fn new(stream: TcpStream) -> io::Result<Line> {
        stream.set_zero_linger()?;
        Ok(Line {
            stream: Arc::new(Mutex::new(Some(stream))),
            heard: Arc::default(),
            came: Arc::default(),
            talk: Arc::new(Mutex::new(Talk::new(Instant::now(), steady_ms()))),
            said: Arc::new(Mutex::new((Framer::default(), Given::default()))),
            lists: Arc::new(Mutex::new(Lists::new())),
            levels: Arc::default(),
            went: Arc::new(Mutex::new(Framer::default())),
        })
    }

    fn held(&self) -> MutexGuard<'_, Option<TcpStream>> {
        self.stream.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Ends the connection now: once this returns, nothing written to it is sent any more.
    fn cut(&self) {
        drop(self.held().take());
    }

    fn poll<T>(
        &self,
        f: impl FnOnce(Pin<&mut TcpStream>) -> Poll<io::Result<T>>,
    ) -> Poll<io::Result<T>> {
        match self.held().as_mut() {
            Some(stream) => f(Pin::new(stream)),
            None => Poll::Ready(Err(io::ErrorKind::NotConnected.into())),
        }
    }
}

impl AsyncRead for Line {
    fn poll_read(
        self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &mut ReadBuf<'_>,
    ) -> Poll<io::Result<()>> {
        let before = buf.filled().len();
        let read = self.poll(|s| s.poll_read(cx, buf));
        let came = &buf.filled()[before..];
        self.heard.fetch_add(came.len() as u64, Ordering::Relaxed);
        let mut levels = 0;
        if !came.is_empty() {
            self.came.store(steady_ms(), Ordering::Relaxed);
            let mut said = held(&self.said);
            let (framer, given) = &mut *said;
            framer.push(came);
            while let Ok(Some(pdu)) = framer.next_pdu() {
                if note(&pdu, given, &mut held(&self.lists)) {
                    levels += pdu.len();
                }
            }
        }
        self.levels.fetch_add(levels as u64, Ordering::Relaxed);
        if came.len().saturating_sub(levels) >= LARGE_PIECE {
            held(&self.talk).coming_in(Instant::now());
        }
        read
    }
}

impl AsyncWrite for Line {
    fn poll_write(
        self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &[u8],
    ) -> Poll<io::Result<usize>> {
        let wrote = self.poll(|s| s.poll_write(cx, buf));
        if let Poll::Ready(Ok(n)) = &wrote {
            let mut framer = held(&self.went);
            framer.push(&buf[..*n]);
            while let Ok(Some(pdu)) = framer.next_pdu() {
                note(&pdu, &mut held(&self.said).1, &mut held(&self.lists));
            }
        }
        wrote
    }

    fn poll_flush(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        self.poll(|s| s.poll_flush(cx))
    }

    /// No polite end, which would leave what is unsent to the system: cut.
    fn poll_shutdown(self: Pin<&mut Self>, _: &mut Context<'_>) -> Poll<io::Result<()>> {
        self.cut();
        Poll::Ready(Ok(()))
    }
}

/// A [`Client`] on a connection that ends at once.
#[derive(Clone)]
pub(crate) struct Link {
    client: Client,
    line: Line,
    /// How many questions the device has left without an answer.
    silences: Arc<AtomicU64>,
    /// Told when something was asked or answered.
    stirred: Arc<Notify>,
    /// The engine changes single entries of a channel map (`Anyway Routes`).
    joins: Arc<AtomicBool>,
    /// How often it has said that its list of saved sets is another.
    sets: Arc<AtomicU64>,
}

/// A question under way.
struct Asked {
    link: Link,
    at: Instant,
    open: bool,
}

impl Asked {
    fn new(link: &Link) -> Asked {
        let at = Instant::now();
        link.talk(|t| t.asked(at));
        let link = link.clone();
        Asked {
            link,
            at,
            open: true,
        }
    }

    fn answered(&mut self) {
        self.open = false;
        let now = Instant::now();
        self.link
            .talk(|t| t.answered(now, steady_ms(), now - self.at));
    }
}

impl Drop for Asked {
    fn drop(&mut self) {
        if self.open {
            self.link.talk(|t| t.given_up(Instant::now()));
        }
    }
}

/// As [`Client`]'s, with note taken of whether the device answers ([`Talk`]).
impl Caller for Link {
    fn call<R: Send + 'static>(
        &self,
        call: Call<R>,
    ) -> impl Future<Output = Result<R, Error>> + Send {
        let link = self.clone();
        async move {
            let mut asked = Asked::new(&link);
            let answer = link.client.call(call).await;
            if !matches!(
                answer,
                Err(Error::Timeout | Error::Closed(_) | Error::TaskEnded)
            ) {
                asked.answered();
            }
            answer
        }
    }
}

/// While it is kept, what the engine says of its endpoints by itself is ([`Given`]).
pub(crate) struct Hears(Link);

impl Hears {
    pub(crate) fn mark(&self) -> usize {
        held(&self.0.line.said).1.mark()
    }

    pub(crate) fn since(&self, from: usize) -> Vec<Vec<u8>> {
        held(&self.0.line.said).1.since(from)
    }
}

impl Drop for Hears {
    fn drop(&mut self) {
        held(&self.0.line.said).1.done();
    }
}

/// See [`Link::keep_list`].
pub(crate) struct KeptList(Link, u32);

impl Drop for KeptList {
    fn drop(&mut self) {
        let mut lists = held(&self.0.line.lists);
        if let Some((users, _)) = lists.by.get_mut(&self.1) {
            *users -= 1;
            if *users == 0 {
                lists.by.remove(&self.1);
            }
        }
    }
}

impl Link {
    /// Connects to the device at `at`.
    pub(crate) async fn to(at: SocketAddr, limits: Limits) -> io::Result<Link> {
        let stream = TcpStream::connect(at).await?;
        // Without it the connection still works, only slower.
        let _ = stream.set_nodelay(true);
        let line = Line::new(stream)?;
        Ok(Link {
            client: connect_stream(line.clone(), limits),
            line,
            silences: Arc::default(),
            stirred: Arc::default(),
            joins: Arc::default(),
            sets: Arc::default(),
        })
    }

    /// A proxy of type `P` for object `ono`, asking through this link (in place of
    /// [`Client::object`]).
    pub(crate) fn object<P: Proxy<Link>>(&self, ono: u32) -> P {
        P::new(self.clone(), ono)
    }

    /// Reads or changes what is known of whether the device answers.
    pub(crate) fn talk<T>(&self, f: impl FnOnce(&mut Talk) -> T) -> T {
        let said = f(&mut held(&self.line.talk));
        self.stirred.notify_one();
        said
    }

    /// Likewise, and nobody is told.
    pub(crate) fn look(&self) -> (Option<crate::talk::Old>, Option<Instant>, Option<Instant>) {
        let (now, mut talk) = (Instant::now(), held(&self.line.talk));
        let (old, next) = talk.look(now);
        (old, next, talk.ask_at(now))
    }

    /// When anything came from the device last, by the steady clock in ms.
    pub(crate) fn came(&self) -> u64 {
        self.line.came.load(Ordering::Relaxed)
    }

    /// When what is shown of the device was good last ([`Talk::good`]).
    #[cfg(feature = "listen")]
    pub(crate) fn good(&self) -> u64 {
        held(&self.line.talk).good()
    }

    pub(crate) fn has_read(&self) {
        self.talk(|t| t.has_read(Instant::now(), steady_ms()));
    }

    pub(crate) async fn stirred(&self) {
        self.stirred.notified().await;
    }

    /// What the engine says of its endpoints by itself is kept while what is given back is.
    pub(crate) fn hears(&self) -> Hears {
        held(&self.line.said).1.write();
        Hears(self.clone())
    }

    /// Whether the engine has the object `Anyway Routes`, as it said when it was connected to.
    pub(crate) fn joins(&self) -> bool {
        self.joins.load(Ordering::Relaxed)
    }

    pub(crate) fn set_joins(&self, joins: bool) {
        self.joins.store(joins, Ordering::Relaxed);
    }

    /// How often the engine has said that its list of saved sets is another.
    pub(crate) fn sets(&self) -> &AtomicU64 {
        &self.sets
    }

    /// How long an answer may take now: the way there and back, as it was last, and the time the
    /// device has for itself.
    pub(crate) fn patience(&self) -> Duration {
        held(&self.line.talk).patience()
    }

    /// How many bytes have come from the device, levels left out.
    pub(crate) fn heard(&self) -> u64 {
        let all = self.line.heard.load(Ordering::Relaxed);
        all.saturating_sub(self.line.levels.load(Ordering::Relaxed))
    }

    /// Whether `other` is this very connection.
    pub(crate) fn is(&self, other: &Link) -> bool {
        Arc::ptr_eq(&self.line.heard, &other.line.heard)
    }

    /// Which order the engine's endpoints and ports are in now: another number after each change
    /// of them that it has said.
    pub(crate) fn order(&self) -> u64 {
        held(&self.line.lists).order
    }

    /// Keeps the readings of the list of levels `ono` for as long as what is given back is.
    pub(crate) fn keep_list(&self, ono: u32) -> KeptList {
        held(&self.line.lists).by.entry(ono).or_default().0 += 1;
        KeptList(self.clone(), ono)
    }

    /// The readings of list `ono` that have come since the last call.
    pub(crate) fn take_list(&self, ono: u32) -> Vec<Reading> {
        let mut lists = held(&self.line.lists);
        let kept = lists.by.get_mut(&ono);
        kept.map_or_else(Vec::new, |(_, l)| l.drain(..).collect())
    }

    /// How many questions the device has left without an answer ([`Link::silent`]).
    pub(crate) fn silences(&self) -> u64 {
        self.silences.load(Ordering::Relaxed)
    }

    /// The device has left a question without an answer.
    pub(crate) fn silent(&self) {
        self.silences.fetch_add(1, Ordering::Relaxed);
    }

    /// Ends the connection (in place of [`Client::close`]): what has not reached the device by
    /// now never does, and every call that waits ends.
    pub(crate) fn close(&self) {
        self.line.cut();
        self.client.close();
    }
}

impl Deref for Link {
    type Target = Client;

    fn deref(&self) -> &Client {
        &self.client
    }
}

#[cfg(test)]
mod tests {
    use std::io::Read;
    use tokio::io::AsyncWriteExt;

    use super::*;

    /// Writes to a device that reads nothing until its buffers and ours are full, ends the line
    /// by `end`, and gives how much was written, how much the device then reads, and how it saw
    /// the end.
    fn unread(at: &str, end: impl AsyncFnOnce(Line)) -> (usize, usize, io::Result<()>) {
        let device = std::net::TcpListener::bind(at).expect("bound on loopback");
        let at = device.local_addr().unwrap();
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        let (line, mut taken) = rt.block_on(async {
            let line = Line::new(TcpStream::connect(at).await.unwrap()).unwrap();
            (line, device.accept().unwrap().0)
        });
        let wrote = rt.block_on(async {
            let (mut to, piece, mut wrote) = (line.clone(), [7u8; 65_536], 0);
            let most = Duration::from_millis(500);
            while let Ok(n) = tokio::time::timeout(most, to.write(&piece)).await {
                wrote += n.unwrap();
            }
            wrote
        });
        rt.block_on(end(line));
        std::thread::sleep(Duration::from_millis(200));
        let (mut buf, mut read) = (vec![0u8; 65_536], 0);
        loop {
            match taken.read(&mut buf) {
                Ok(0) => return (wrote, read, Ok(())),
                Ok(n) => read += n,
                Err(e) => return (wrote, read, Err(e)),
            }
        }
    }

    fn nothing_unsent_arrives(end: impl AsyncFn(Line)) {
        for at in ["127.0.0.1:0", "[::1]:0"] {
            let (wrote, read, ended) = unread(at, &end);
            assert!(read < wrote, "{at}: {read} of {wrote} bytes arrived");
            let ended = ended.map_err(|e| e.kind());
            assert_eq!(ended, Err(io::ErrorKind::ConnectionReset), "{at}");
        }
    }

    #[test]
    fn what_is_unsent_when_the_line_is_cut_never_arrives() {
        nothing_unsent_arrives(async |line| line.cut());
    }

    #[test]
    fn what_is_unsent_when_the_line_is_shut_down_or_dropped_never_arrives() {
        nothing_unsent_arrives(async |mut line| line.shutdown().await.unwrap());
        nothing_unsent_arrives(async |line| drop(line));
    }
}

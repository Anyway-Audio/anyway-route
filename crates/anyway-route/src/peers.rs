// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

//! The engine as an AES70 controller of the other engines of its chain (design 7a): it carries out
//! the core's [`PeerStep`]s (GetDantePresence, GetDanteDocument, PutDanteDocument on each peer's
//! AnywayEngine object) and gives back what came of each as a [`PeerEvent`]. The rule of whom to
//! call is the core's (`anyway_route_core::dante::peers`); nothing here decides.
//!
//! One connection is kept per peer, over TCP from the engine's interface, and one call of each kind
//! is in flight per peer, its calls one after another. Each call, its connection included, has
//! [`PEER_READ_MS`]; a peer that does not answer in time, or cannot be reached, is
//! [`PeerEvent::Unreachable`] and its connection is made again for the next call. The calls run on
//! a runtime of one thread of their own, so the engine's pass never waits on the network.

use std::collections::{BTreeMap, BTreeSet};
use std::net::{Ipv4Addr, SocketAddr};
use std::sync::mpsc;
use std::time::Duration;

use anyway_control_client::model::OcaLongBlob;
use anyway_control_client::ocp1::Params;
use anyway_control_client::{Call, Caller, Limits};
use anyway_control_net::controller::{connect_stream, Client};
use anyway_route_core::control::face::numbers::{engine as en, objects};
use anyway_route_core::control::face::wire::DantePresenceEntry;
use anyway_route_core::control::presence_of;
use anyway_route_core::dante::document::Id;
use anyway_route_core::dante::peers::{PeerEvent, PeerStep, PEER_READ_MS};
use tokio::sync::mpsc as queue;

/// What one step is, without whom it is for.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Kind {
    Read,
    Pull,
    Push,
}

struct Job {
    at: SocketAddr,
    kind: Kind,
    /// The document pushed.
    text: Option<String>,
}

/// The engine's link to the other engines of its chain.
pub struct PeerLink {
    runtime: Option<tokio::runtime::Runtime>,
    local: Ipv4Addr,
    peers: BTreeMap<Id, queue::UnboundedSender<Job>>,
    pending: BTreeSet<(Id, Kind)>,
    done: mpsc::Receiver<(Id, Kind, PeerEvent)>,
    tell: mpsc::Sender<(Id, Kind, PeerEvent)>,
    document: Option<String>,
}

impl PeerLink {
    /// A link whose connections leave from `local` (none chosen where it is unspecified). With no
    /// runtime to be had (no thread left), every step is unreachable.
    pub fn new(local: Ipv4Addr) -> PeerLink {
        let runtime = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(1)
            .thread_name("route-peers")
            .enable_io()
            .enable_time()
            .build()
            .ok();
        let (tell, done) = mpsc::channel();
        PeerLink {
            runtime,
            local,
            peers: BTreeMap::new(),
            pending: BTreeSet::new(),
            done,
            tell,
            document: None,
        }
    }

    /// The document a push gives: this engine's, as it passes it on (GetDanteDocument's text).
    pub fn hold(&mut self, document: Option<String>) {
        self.document = document;
    }

    /// Starts a step, unless one of its kind is already on its way to that peer, or it is a push
    /// with no document held.
    pub fn start(&mut self, step: PeerStep) {
        let (id, at, kind) = match step {
            PeerStep::Read(id, at) => (id, at, Kind::Read),
            PeerStep::Pull(id, at) => (id, at, Kind::Pull),
            PeerStep::Push(id, at) => (id, at, Kind::Push),
        };
        let text = match kind {
            Kind::Push => match &self.document {
                Some(t) => Some(t.clone()),
                None => return,
            },
            _ => None,
        };
        if self.pending.contains(&(id, kind)) {
            return;
        }
        let Some(rt) = self.runtime.as_ref() else {
            let _ = self.tell.send((id, kind, PeerEvent::Unreachable(id)));
            self.pending.insert((id, kind));
            return;
        };
        let job = Job { at, kind, text };
        let job = match self.peers.get(&id) {
            Some(q) => q.send(job).err().map(|e| e.0),
            None => Some(job),
        };
        if let Some(job) = job {
            let (q, jobs) = queue::unbounded_channel();
            let _ = q.send(job);
            rt.spawn(serve(id, self.local, jobs, self.tell.clone()));
            self.peers.insert(id, q);
        }
        self.pending.insert((id, kind));
    }

    /// What came of the steps since the last poll.
    pub fn poll(&mut self, events: &mut Vec<PeerEvent>) {
        while let Ok((id, kind, e)) = self.done.try_recv() {
            self.pending.remove(&(id, kind));
            events.push(e);
        }
    }
}

impl Drop for PeerLink {
    fn drop(&mut self) {
        self.peers.clear();
        if let Some(rt) = self.runtime.take() {
            rt.shutdown_background();
        }
    }
}

/// One peer's calls, one after another, over one connection kept while it answers.
async fn serve(
    id: Id,
    local: Ipv4Addr,
    mut jobs: queue::UnboundedReceiver<Job>,
    tell: mpsc::Sender<(Id, Kind, PeerEvent)>,
) {
    let mut client: Option<(SocketAddr, Client)> = None;
    while let Some(job) = jobs.recv().await {
        let kind = job.kind;
        let wait = Duration::from_millis(PEER_READ_MS);
        let done = tokio::time::timeout(wait, call(id, local, &mut client, job)).await;
        let event = match done {
            Ok(Some(e)) => e,
            _ => {
                if let Some((_, c)) = client.take() {
                    c.close();
                }
                PeerEvent::Unreachable(id)
            }
        };
        if tell.send((id, kind, event)).is_err() {
            break;
        }
    }
    if let Some((_, c)) = client {
        c.close();
    }
}

pub(crate) async fn connect(local: Ipv4Addr, at: SocketAddr) -> Option<Client> {
    let socket = tokio::net::TcpSocket::new_v4().ok()?;
    if !local.is_unspecified() && !at.ip().is_loopback() {
        socket.bind(SocketAddr::from((local, 0))).ok()?;
    }
    let stream = socket.connect(at).await.ok()?;
    let _ = stream.set_nodelay(true);
    Some(connect_stream(stream, Limits::default()))
}

/// The call of one step; None where the peer did not answer it.
async fn call(
    id: Id,
    local: Ipv4Addr,
    client: &mut Option<(SocketAddr, Client)>,
    job: Job,
) -> Option<PeerEvent> {
    if client.as_ref().is_none_or(|(at, _)| *at != job.at) {
        *client = Some((job.at, connect(local, job.at).await?));
    }
    let c = &client.as_ref()?.1;
    let ono = objects::ENGINE;
    match job.kind {
        Kind::Read => {
            let call = Call::new(ono, en::GET_DANTE_PRESENCE, &(), |n, bytes| {
                <(DantePresenceEntry,) as Params>::decode_params(n, bytes).map(|(e,)| e)
            });
            let entry = c.call(call).await.ok()?;
            // One that tells nonsense is as good as none.
            Some(PeerEvent::Presence(id, presence_of(&entry).ok()?))
        }
        Kind::Pull => {
            let call = Call::new(ono, en::GET_DANTE_DOCUMENT, &(), |n, bytes| {
                <(OcaLongBlob,) as Params>::decode_params(n, bytes).map(|(b,)| b)
            });
            let OcaLongBlob(bytes) = c.call(call).await.ok()?;
            Some(PeerEvent::Document(id, String::from_utf8(bytes).ok()?))
        }
        Kind::Push => {
            let text = job.text?;
            let blob = OcaLongBlob(text.into_bytes());
            let call = Call::new(ono, en::PUT_DANTE_DOCUMENT, &(blob,), |n, bytes| {
                <(u8,) as Params>::decode_params(n, bytes).map(|(h,)| h)
            });
            match c.call(call).await {
                Ok(_) => Some(PeerEvent::Pushed(id, Ok(()))),
                Err(e) => e
                    .refusal()
                    .map(|r| PeerEvent::Pushed(id, Err(r.name().to_string()))),
            }
        }
    }
}

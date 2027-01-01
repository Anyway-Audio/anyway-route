// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

//! Two networks joined by this computer: the work behind [`anyway_route_core::join`].
//!
//! It runs on a thread of its own, started when a person first orders something or a join is kept, so
//! that an engine with neither has nothing of it: no thread, no socket, no packet. The engine's pass only
//! hands over the orders and the clock at home, and takes back what is to be said and shown.
//!
//! The other network has its own discovery, its own list of streams and its own receiving sessions here,
//! each held to the port in that network. None of them meets the engine's own: a stream of the other
//! network is never in the patch, nor in the streams seen at home, so that nothing can take one for the
//! other. What comes over is sent at home as a stream of its own (`carry.rs`).

use std::collections::BTreeSet;
use std::net::Ipv4Addr;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::thread::JoinHandle;

use anyway_route_core::dante::document::Id;
use anyway_route_core::join::document::Document;
use anyway_route_core::join::{Facts, Numbered};
use anyway_route_core::line::Line;
use anyway_stream::ptp_service::PtpService;

mod carry;
mod names;
mod other;
mod work;

/// What does not change while the engine runs.
pub(crate) struct Setting {
    /// The engine's own address: home.
    pub home: Ipv4Addr,
    pub domain: u8,
    /// Where the document is kept.
    pub dir: PathBuf,
    pub own: Id,
    /// This computer's name.
    pub computer: String,
}

/// What the work has to know of home to carry out an order.
#[derive(Clone, Debug, Default)]
pub(crate) struct AtHome {
    /// The groups that are taken there.
    pub groups: BTreeSet<Ipv4Addr>,
    /// How many streams can be brought over, beside the Dante output blocks.
    pub most: usize,
}

/// Between the engine's pass and the work.
#[derive(Default)]
struct Between {
    orders: Vec<Numbered>,
    at_home: AtHome,
    service: Option<Arc<PtpService>>,
    facts: Option<Facts>,
    document: Option<Document>,
    lines: Vec<Line>,
}

fn lock<T>(shared: &Mutex<T>) -> MutexGuard<'_, T> {
    shared.lock().unwrap_or_else(PoisonError::into_inner)
}

/// What the work has for the engine.
#[derive(Default)]
pub(crate) struct Out {
    pub facts: Option<Facts>,
    pub document: Option<Document>,
    pub lines: Vec<Line>,
}

pub(crate) struct Joiner {
    between: Arc<Mutex<Between>>,
    stop: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
}

impl Joiner {
    pub fn start(setting: Setting, document: Option<Document>) -> std::io::Result<Joiner> {
        let between = Arc::new(Mutex::new(Between::default()));
        let stop = Arc::new(AtomicBool::new(false));
        let (shared, stopping) = (between.clone(), stop.clone());
        let thread = std::thread::Builder::new()
            .name("route-join".into())
            .spawn(move || work::run(setting, document, &shared, &stopping))?;
        Ok(Joiner {
            between,
            stop,
            thread: Some(thread),
        })
    }

    /// Whether the thread has ended by itself (a fault): it is started anew.
    pub fn has_ended(&self) -> bool {
        self.thread.as_ref().is_none_or(JoinHandle::is_finished)
    }

    /// Once a pass. `service`: the clock at home, which the work lets go of within a pass or two when it
    /// is another one or none.
    pub fn pass(
        &self,
        orders: Vec<Numbered>,
        at_home: Option<AtHome>,
        service: Option<Arc<PtpService>>,
    ) -> Out {
        let mut b = lock(&self.between);
        b.orders.extend(orders);
        if let Some(at_home) = at_home {
            b.at_home = at_home;
        }
        let before = std::mem::replace(&mut b.service, service);
        let out = Out {
            facts: b.facts.take(),
            document: b.document.take(),
            lines: std::mem::take(&mut b.lines),
        };
        drop(b);
        // A clock is stopped outside the lock.
        drop(before);
        out
    }
}

impl Drop for Joiner {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

//! What the engines tell each other of a newer version, in their announcements: two TXT keys beside
//! the device core's ([`Word`]). The announcer knows its own keys only, so this stands between it and
//! multicast DNS, and adds ours to each record it writes.

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError, Weak};
use std::time::{Duration, Instant};

use anyway_control_discovery::net::{
    AnywayBrowse, AnywayEngine, AnywayRegistration, Engine, EngineError, EngineRegistration,
    Interface, ServiceAd, Wake,
};
use anyway_control_discovery::{DeviceRecord, Transport};
use anyway_route::core::versions::{Word, LOOK_KEY, NEWEST_KEY};

/// The least time between two changes of ours: with the announcer's own, at most ten a minute, the
/// records stay near what RFC 6762 section 8.4 asks for.
const LEAST: Duration = Duration::from_secs(20);

fn held<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

/// One service announced, with its record as the announcer wrote it.
struct Service {
    registration: AnywayRegistration,
    txt: Vec<Vec<u8>>,
}

#[derive(Default)]
struct Said {
    ours: Vec<Vec<u8>>,
    at: Option<Instant>,
    services: Vec<Weak<Mutex<Service>>>,
}

impl Said {
    fn with(&self, txt: &[Vec<u8>]) -> Vec<Vec<u8>> {
        txt.iter().chain(&self.ours).cloned().collect()
    }
}

/// Multicast DNS, with our keys on every service registered.
#[derive(Clone)]
pub struct Worded {
    engine: AnywayEngine,
    said: Arc<Mutex<Said>>,
}

impl Worded {
    pub fn new(engine: AnywayEngine) -> Worded {
        Worded {
            engine,
            said: Arc::default(),
        }
    }

    /// Announces `word` from now on. Called again and again: a change soon after another goes out
    /// at a later call.
    pub fn say(&self, word: &Word) {
        let ours: Vec<Vec<u8>> = word.strings().into_iter().map(String::into_bytes).collect();
        let mut said = held(&self.said);
        if said.ours == ours || said.at.is_some_and(|at| at.elapsed() < LEAST) {
            return;
        }
        // The first is no change of a record that stands.
        said.at = (!said.ours.is_empty()).then(Instant::now);
        said.ours = ours;
        said.services.retain(|s| s.strong_count() > 0);
        for service in said.services.iter().filter_map(Weak::upgrade) {
            let mut service = held(&service);
            let txt = said.with(&service.txt);
            // Refused only once multicast DNS has stopped.
            let _ = service.registration.update_txt(txt);
        }
    }
}

pub struct WordedRegistration {
    service: Arc<Mutex<Service>>,
    said: Arc<Mutex<Said>>,
}

impl Engine for Worded {
    type Registration = WordedRegistration;
    type Browse = AnywayBrowse;

    fn interfaces(&self) -> Result<Vec<Interface>, EngineError> {
        self.engine.interfaces()
    }
    fn register(&self, mut ad: ServiceAd) -> Result<WordedRegistration, EngineError> {
        let mut said = held(&self.said);
        let txt = ad.txt.clone();
        ad.txt = said.with(&txt);
        let registration = self.engine.register(ad)?;
        let service = Arc::new(Mutex::new(Service { registration, txt }));
        said.services.push(Arc::downgrade(&service));
        Ok(WordedRegistration {
            service,
            said: self.said.clone(),
        })
    }
    fn browse(&self, types: &[Transport]) -> Result<AnywayBrowse, EngineError> {
        self.engine.browse(types)
    }
    fn now(&self) -> Duration {
        self.engine.now()
    }
    fn check(&self) -> Result<(), EngineError> {
        self.engine.check()
    }
}

impl EngineRegistration for WordedRegistration {
    fn instance(&self) -> String {
        held(&self.service).registration.instance()
    }
    fn is_live(&self) -> bool {
        held(&self.service).registration.is_live()
    }
    fn update_txt(&mut self, txt: Vec<Vec<u8>>) -> Result<bool, EngineError> {
        // Always in this order: what is said, then a service.
        let said = held(&self.said);
        let mut service = held(&self.service);
        let all = said.with(&txt);
        service.txt = txt;
        service.registration.update_txt(all)
    }
    fn wake_on_change(&mut self, wake: Wake) -> bool {
        held(&self.service).registration.wake_on_change(wake)
    }
}

/// What each device found says of it, by device ID; `own`: this engine's instance, left out.
pub(super) fn words(
    devices: &BTreeMap<String, DeviceRecord>,
    own: Option<&str>,
) -> Vec<([u8; 16], Word)> {
    let others = devices
        .values()
        .filter(|r| own.is_none_or(|own| !r.instance().eq_ignore_ascii_case(own)));
    let word = |r: &DeviceRecord| {
        r.ways().iter().find_map(|w| {
            let value = |key| {
                let bytes = w.txt().get(key)?.value()?;
                std::str::from_utf8(bytes).ok()
            };
            let word = Word::read(value(LOOK_KEY)?, value(NEWEST_KEY))?;
            Some((w.txt().anyway()?.aid, word))
        })
    };
    others.filter_map(word).collect()
}

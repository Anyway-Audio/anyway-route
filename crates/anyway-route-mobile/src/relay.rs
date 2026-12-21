// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

//! Listening through an engine's relay, for a phone that cannot hear multicast (no multicast
//! entitlement, or a Wi-Fi network that keeps multicast off the air): the phone asks an engine
//! that sees the stream to forward it, its RTP unchanged, by unicast to a port the phone
//! opened (AnywayEngine class version 3, StartRelay), and renews the lease while it listens.
//! The engine answers with the stream's description made unicast (every c= the phone's
//! address, the media port the phone's), which the listen engine receives as any stream.
//!
//! The method numbers are AnywayEngine's 3.13 to 3.15 (Anyway Control 0.1.0-beta.5); they are
//! written here until that release is pinned.

use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;
use std::time::Duration;

use anyway_control_client::model::MethodId;
use anyway_control_client::ocp1::Params;
use anyway_control_client::{Call, Caller};
use anyway_control_face::numbers::objects;
use anyway_control_net::controller::Client;
use anyway_route::core::view::{self as model, Device};

/// AnywayEngine's StartRelay (3.13), RenewRelay (3.14) and StopRelay (3.15).
pub const START_RELAY: MethodId = MethodId {
    level: 3,
    index: 13,
};
pub const RENEW_RELAY: MethodId = MethodId {
    level: 3,
    index: 14,
};
pub const STOP_RELAY: MethodId = MethodId {
    level: 3,
    index: 15,
};

/// The capability bit (in GetDeviceInfo's Capabilities) of an engine that relays.
pub const CAP_RELAY: u32 = 8;

/// How often a relay is renewed (its lease is 20 s).
pub const RENEW_EVERY: Duration = Duration::from_secs(7);

/// What to relay: a stream as the engine's StreamsSeen gives it, and the phone's port.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Ask {
    pub origin: String,
    pub session_id: u64,
    /// The stream's destination, `a.b.c.d:port`.
    pub stream: String,
    pub port: u16,
}

/// A relay started: its id, its lease in seconds, and the description to receive it by.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Started {
    pub id: u32,
    pub lease_s: u16,
    pub sdp: String,
}

pub type Answer<T> = Pin<Box<dyn Future<Output = Result<T, String>> + Send>>;

/// The engine's side of a relay (an engine's connection; a fake in tests).
pub trait Link: Send + Sync {
    fn start(&self, ask: Ask) -> Answer<Started>;
    fn renew(&self, id: u32) -> Answer<u16>;
    fn stop(&self, id: u32) -> Answer<()>;
}

/// An engine's connection as a relay link.
pub struct EngineLink(pub Client);

impl Link for EngineLink {
    fn start(&self, ask: Ask) -> Answer<Started> {
        let client = self.0.clone();
        Box::pin(async move {
            // An empty address: the session's own peer address, the phone's.
            let params = (
                ask.origin,
                ask.session_id,
                ask.stream,
                String::new(),
                ask.port,
            );
            let call: Call<(u32, u16, String)> =
                Call::new(objects::ENGINE, START_RELAY, &params, |n, b| {
                    <(u32, u16, String) as Params>::decode_params(n, b)
                });
            let (id, lease_s, sdp) = client.call(call).await.map_err(|e| e.to_string())?;
            Ok(Started { id, lease_s, sdp })
        })
    }

    fn renew(&self, id: u32) -> Answer<u16> {
        let client = self.0.clone();
        Box::pin(async move {
            let call: Call<(u16,)> = Call::new(objects::ENGINE, RENEW_RELAY, &(id,), |n, b| {
                <(u16,) as Params>::decode_params(n, b)
            });
            client
                .call(call)
                .await
                .map(|(l,)| l)
                .map_err(|e| e.to_string())
        })
    }

    fn stop(&self, id: u32) -> Answer<()> {
        let client = self.0.clone();
        Box::pin(async move {
            let call: Call<()> = Call::new(objects::ENGINE, STOP_RELAY, &(id,), |n, b| {
                <() as Params>::decode_params(n, b)
            });
            client.call(call).await.map_err(|e| e.to_string())
        })
    }
}

/// The engine to ask to relay stream `id` (as [`model::stream_key`] keys it), and what to
/// ask it: the first reachable engine that says it relays (capability bit [`CAP_RELAY`]) and
/// sees the stream. None when no engine can.
pub fn source(devices: &[Device], id: &str) -> Option<(String, Ask)> {
    devices
        .iter()
        .filter(|d| d.reachable && d.engine == Some(true))
        .filter(|d| {
            d.info
                .as_ref()
                .is_some_and(|i| i.caps & (1 << CAP_RELAY) != 0)
        })
        .find_map(|d| {
            let s = d
                .streams_seen
                .iter()
                .find(|s| model::stream_key(&s.name, &s.destination) == id)?;
            Some((
                d.id.clone(),
                Ask {
                    origin: s.origin.clone(),
                    session_id: s.session_id,
                    stream: s.destination.clone(),
                    port: 0,
                },
            ))
        })
}

/// A relay running: renewed every [`RENEW_EVERY`] until dropped, then stopped. A renewal the
/// engine refuses (the lease lapsed, the engine restarted) starts it again with the same ask:
/// StartRelay of the same stream to the same place is safe to repeat.
pub struct Running {
    task: tokio::task::JoinHandle<()>,
    link: Arc<dyn Link>,
    id: Arc<std::sync::atomic::AtomicU32>,
    rt: tokio::runtime::Handle,
}

impl Running {
    /// Starts relaying `ask` over `link`: the description to receive it by, and the relay,
    /// which renews itself every `every`.
    pub async fn start(
        rt: tokio::runtime::Handle,
        link: Arc<dyn Link>,
        ask: Ask,
        every: Duration,
    ) -> Result<(String, Running), String> {
        let first = link.start(ask.clone()).await?;
        let id = Arc::new(std::sync::atomic::AtomicU32::new(first.id));
        let (l, i) = (link.clone(), id.clone());
        let task = rt.spawn(async move {
            use std::sync::atomic::Ordering;
            let mut tick = tokio::time::interval(every);
            tick.tick().await;
            loop {
                tick.tick().await;
                if l.renew(i.load(Ordering::SeqCst)).await.is_err() {
                    if let Ok(again) = l.start(ask.clone()).await {
                        i.store(again.id, Ordering::SeqCst);
                    }
                }
            }
        });
        Ok((first.sdp, Running { task, link, id, rt }))
    }

    pub fn id(&self) -> u32 {
        self.id.load(std::sync::atomic::Ordering::SeqCst)
    }
}

impl Drop for Running {
    fn drop(&mut self) {
        self.task.abort();
        let (link, id) = (self.link.clone(), self.id());
        // Stopped at once rather than left to lapse; the lease ends it if this is not heard.
        self.rt.spawn(async move {
            let _ = link.stop(id).await;
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Mutex;

    #[derive(Default)]
    struct Fake {
        calls: Mutex<Vec<String>>,
        refuse_renew: std::sync::atomic::AtomicBool,
        next: std::sync::atomic::AtomicU32,
    }

    impl Link for Arc<Fake> {
        fn start(&self, ask: Ask) -> Answer<Started> {
            let me = self.clone();
            Box::pin(async move {
                let id = me.next.fetch_add(1, std::sync::atomic::Ordering::SeqCst) + 1;
                me.calls.lock().unwrap().push(format!(
                    "start {} {} {} {} -> {id}",
                    ask.origin, ask.session_id, ask.stream, ask.port
                ));
                Ok(Started {
                    id,
                    lease_s: 20,
                    sdp: format!("sdp {id}"),
                })
            })
        }
        fn renew(&self, id: u32) -> Answer<u16> {
            let me = self.clone();
            Box::pin(async move {
                me.calls.lock().unwrap().push(format!("renew {id}"));
                if me
                    .refuse_renew
                    .swap(false, std::sync::atomic::Ordering::SeqCst)
                {
                    Err("unknown relay".into())
                } else {
                    Ok(20)
                }
            })
        }
        fn stop(&self, id: u32) -> Answer<()> {
            let me = self.clone();
            Box::pin(async move {
                me.calls.lock().unwrap().push(format!("stop {id}"));
                Ok(())
            })
        }
    }

    fn ask() -> Ask {
        Ask {
            origin: "192.0.2.20".into(),
            session_id: 7,
            stream: "239.69.1.2:5004".into(),
            port: 40000,
        }
    }

    fn engine(id: &str, relays: bool, seen: &[(&str, &str)]) -> Device {
        use anyway_control_face::wire::{DeviceInfoEntry, StreamSeenEntry};
        Device {
            id: id.into(),
            reachable: true,
            engine: Some(true),
            info: Some(DeviceInfoEntry {
                caps: if relays { 1 << CAP_RELAY } else { 0 },
                ..Default::default()
            }),
            streams_seen: seen
                .iter()
                .map(|(name, dest)| StreamSeenEntry {
                    name: (*name).into(),
                    origin: "192.0.2.20".into(),
                    session_id: 7,
                    destination: (*dest).into(),
                    ..Default::default()
                })
                .collect(),
            ..Device::default()
        }
    }

    #[test]
    fn the_first_reachable_engine_that_relays_and_sees_the_stream_is_asked() {
        let id = model::stream_key("AVIO", "239.69.1.2:5004");
        let mut gone = engine("192.0.2.1:65000", true, &[("AVIO", "239.69.1.2:5004")]);
        gone.reachable = false;
        let all = [
            gone,
            engine("192.0.2.2:65000", false, &[("AVIO", "239.69.1.2:5004")]),
            engine("192.0.2.3:65000", true, &[("Other", "239.69.1.3:5004")]),
            engine("192.0.2.4:65000", true, &[("AVIO", "239.69.1.2:5004")]),
        ];
        let (from, ask) = source(&all, &id).unwrap();
        assert_eq!(from, "192.0.2.4:65000");
        assert_eq!(
            ask,
            Ask {
                origin: "192.0.2.20".into(),
                session_id: 7,
                stream: "239.69.1.2:5004".into(),
                port: 0
            }
        );
        assert_eq!(source(&all[..3], &id), None);
    }

    #[test]
    fn a_relay_is_started_renewed_and_stopped_when_dropped() {
        let rt = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(1)
            .enable_all()
            .build()
            .unwrap();
        let fake = Arc::new(Fake::default());
        let link: Arc<dyn Link> = Arc::new(fake.clone());
        let (sdp, running) = rt
            .block_on(Running::start(
                rt.handle().clone(),
                link,
                ask(),
                Duration::from_millis(50),
            ))
            .unwrap();
        assert_eq!(sdp, "sdp 1");
        std::thread::sleep(Duration::from_millis(180));
        drop(running);
        std::thread::sleep(Duration::from_millis(50));
        let calls = fake.calls.lock().unwrap().clone();
        assert_eq!(calls[0], "start 192.0.2.20 7 239.69.1.2:5004 40000 -> 1");
        assert!(
            calls.iter().filter(|c| *c == "renew 1").count() >= 2,
            "{calls:?}"
        );
        assert_eq!(calls.last().unwrap(), "stop 1");
    }

    #[test]
    fn a_renewal_refused_starts_the_relay_again() {
        let rt = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(1)
            .enable_all()
            .build()
            .unwrap();
        let fake = Arc::new(Fake::default());
        fake.refuse_renew
            .store(true, std::sync::atomic::Ordering::SeqCst);
        let link: Arc<dyn Link> = Arc::new(fake.clone());
        let (_, running) = rt
            .block_on(Running::start(
                rt.handle().clone(),
                link,
                ask(),
                Duration::from_millis(50),
            ))
            .unwrap();
        std::thread::sleep(Duration::from_millis(180));
        assert_eq!(running.id(), 2, "started again after the lapse");
        drop(running);
        std::thread::sleep(Duration::from_millis(50));
        let calls = fake.calls.lock().unwrap().clone();
        assert!(
            calls.contains(&"start 192.0.2.20 7 239.69.1.2:5004 40000 -> 2".to_string()),
            "{calls:?}"
        );
        assert!(calls.contains(&"renew 2".to_string()), "{calls:?}");
        assert_eq!(calls.last().unwrap(), "stop 2");
    }
}

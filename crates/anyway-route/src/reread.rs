// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

//! Asks a RAVENNA device for the description of a stream again, when the stream's packets are not
//! as the one read says (another format, another media clock offset): a listing is read once, when
//! it appears. Each question has a thread of its own, since the answer may take 3 s; the engine
//! takes what came as if discovery had found it. A SAP announcement comes again by itself.

use std::collections::BTreeMap;
use std::io;
use std::net::IpAddr;
use std::sync::mpsc::{channel, Receiver, Sender};
use std::time::Duration;

use anyway_stream::browse::{SessionKey, StreamEvent, Via};
use anyway_stream::proto::sdp::Sdp;
use anyway_stream::ravenna;

/// How long after a question the same one is asked again.
pub const AGAIN_MS: u64 = 5_000;
/// The most streams asked about at once.
const MOST: usize = 32;
const TIMEOUT: Duration = Duration::from_secs(3);

type Ask = fn(&str, Duration) -> io::Result<String>;

pub struct Reread {
    /// By the announcement's key, when it was last asked for.
    asked: BTreeMap<String, u64>,
    tell: Sender<Vec<StreamEvent>>,
    told: Receiver<Vec<StreamEvent>>,
    ask: Ask,
}

impl Default for Reread {
    fn default() -> Reread {
        Reread::with(ravenna::describe_url)
    }
}

impl Reread {
    fn with(ask: Ask) -> Reread {
        let (tell, told) = channel();
        Reread {
            asked: BTreeMap::new(),
            tell,
            told,
            ask,
        }
    }

    /// Whether `key` may be asked for: not a moment after it was, and not many at once.
    pub fn may_ask(&mut self, now_ms: u64, key: &str) -> bool {
        self.asked
            .retain(|_, at| now_ms.saturating_sub(*at) < AGAIN_MS);
        !self.asked.contains_key(key) && self.asked.len() < MOST
    }

    /// Asks `url` for the description listed under `key`, if it may.
    pub fn ask(&mut self, now_ms: u64, key: &str, url: String) {
        if !self.may_ask(now_ms, key) {
            return;
        }
        self.asked.insert(key.to_string(), now_ms);
        let (tell, ask, key) = (self.tell.clone(), self.ask, key.to_string());
        let asks = move || {
            if let Ok(text) = ask(&url, TIMEOUT) {
                let _ = tell.send(found(&key, &text));
            }
        };
        // No thread to be had: it is asked again.
        let _ = std::thread::Builder::new()
            .name("reread".into())
            .spawn(asks);
    }

    /// All the events of one pass, in place of the last one's: first what was read again, by what
    /// is `listed` then, and after it what discovery `polls`. So a listing that goes in this pass
    /// is gone, whatever was answered meanwhile.
    pub fn gather(
        &mut self,
        events: &mut Vec<StreamEvent>,
        listed: impl Fn(&str) -> bool,
        poll: impl FnOnce(&mut Vec<StreamEvent>) -> io::Result<()>,
    ) -> io::Result<()> {
        events.clear();
        self.take(events, listed);
        poll(events)
    }

    /// Appends what came, of the listings that are still there (`listed`, by key): one that has gone
    /// meanwhile would be there for good.
    pub fn take(&mut self, events: &mut Vec<StreamEvent>, listed: impl Fn(&str) -> bool) {
        let told = self.told.try_iter().flatten();
        events.extend(told.filter(|e| listed(&e.key().to_string())));
    }
}

/// What a description says, as the listing under `key` ("ravenna <address> <name>").
fn found(key: &str, text: &str) -> Vec<StreamEvent> {
    let of = key.strip_prefix("ravenna ").and_then(|k| k.split_once(' '));
    let Some((Ok(address), name)) = of.map(|(a, name)| (a.parse(), name)) else {
        return Vec::new();
    };
    let key = SessionKey::Ravenna {
        session: name.to_string(),
        address,
    };
    let streams = Sdp::parse(text).map(|sdp| sdp.streams());
    let found = |stream| StreamEvent::Found {
        stream,
        from: IpAddr::V4(address),
        via: Via::Ravenna {
            session: name.to_string(),
        },
        key: key.clone(),
    };
    streams.unwrap_or_default().into_iter().map(found).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    const KEY: &str = "ravenna 192.0.2.9 Desk Mix 1";

    fn answers(url: &str, _: Duration) -> io::Result<String> {
        assert_eq!(url, "rtsp://192.0.2.9/by-name/Desk");
        Ok(
            "v=0\r\no=- 7 2 IN IP4 192.0.2.9\r\ns=Desk Mix\r\nt=0 0\r\nm=audio 5004 RTP/AVP 97\r\n\
             c=IN IP4 239.69.7.1/32\r\na=rtpmap:97 L24/48000/4\r\na=ptime:1\r\n"
                .into(),
        )
    }

    /// The listing goes in the pass in which its answer comes: it does not come back.
    #[test]
    fn an_answer_that_comes_as_its_listing_goes_does_not_bring_it_back() {
        let mut r = Reread::with(answers);
        r.ask(1_000, KEY, "rtsp://192.0.2.9/by-name/Desk".into());
        let answer = r.told.recv_timeout(Duration::from_secs(10)).unwrap();
        let tell = r.tell.clone();
        let mut events = Vec::new();
        let polled = r.gather(
            &mut events,
            |_| true,
            |events| {
                tell.send(answer).unwrap();
                events.push(StreamEvent::Lost {
                    name: "Desk Mix 1".into(),
                    from: "192.0.2.9".parse().unwrap(),
                    key: found_key(),
                    via: Via::Ravenna {
                        session: "Desk Mix 1".into(),
                    },
                });
                Ok(())
            },
        );
        assert!(polled.is_ok());
        assert!(matches!(events.as_slice(), [StreamEvent::Lost { .. }]));
        // In the next pass it is known to be gone.
        r.gather(&mut events, |_| false, |_| Ok(())).unwrap();
        assert!(events.is_empty());
    }

    fn found_key() -> SessionKey {
        SessionKey::Ravenna {
            session: "Desk Mix 1".into(),
            address: "192.0.2.9".parse().unwrap(),
        }
    }

    #[test]
    fn a_description_read_again_comes_as_the_listing_it_is_of() {
        let mut r = Reread::with(answers);
        let url = || "rtsp://192.0.2.9/by-name/Desk".to_string();
        r.ask(1_000, KEY, url());
        r.ask(1_000 + AGAIN_MS - 1, KEY, url());
        let first = r.told.recv_timeout(Duration::from_secs(10)).unwrap();
        let [StreamEvent::Found { stream, key, .. }] = first.as_slice() else {
            panic!("{first:?}");
        };
        assert_eq!((stream.channels, stream.session_version), (4, 2));
        assert_eq!(key.to_string(), KEY);
        // Asked once so far; and again when that was a while ago.
        let mut events = Vec::new();
        r.take(&mut events, |_| true);
        assert!(events.is_empty());
        assert!(!r.may_ask(1_000 + AGAIN_MS - 1, KEY) && r.may_ask(1_000, "ravenna 192.0.2.9 b"));
        // Asked again after a while; of a listing gone by then nothing is taken.
        for listed in [true, false] {
            let now = if listed { 1 } else { 2 } * AGAIN_MS + 1_000;
            r.ask(now, KEY, url());
            let told = r.told.recv_timeout(Duration::from_secs(10)).unwrap();
            r.tell.send(told).unwrap();
            events.clear();
            r.take(&mut events, |key| listed && key == KEY);
            assert_eq!(events.len(), usize::from(listed));
        }
    }

    #[test]
    fn what_does_not_read_is_nothing_found() {
        assert!(found(KEY, "nonsense").is_empty());
        assert!(found("sap 192.0.2.9 7", "v=0").is_empty());
    }
}

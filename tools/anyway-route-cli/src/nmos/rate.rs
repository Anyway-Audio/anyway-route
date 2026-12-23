//! How many changes over IS-05 one address may make. Each is a break in what is heard, a save of
//! the patch and work for the audio side, so there is a bound; but a controller switches a salvo
//! at once, a request for each Receiver, and half a salvo is worse than none. So the bound is a
//! bucket that holds every Sender and Receiver twice.

use std::collections::BTreeMap;
use std::net::IpAddr;
use std::time::{Duration, Instant};

use serde_json::Value;

/// Changes a second, once the burst is used up.
pub const PER_SECOND: u32 = 20;
/// The least a burst holds.
const MIN_BURST: usize = 64;
/// The addresses counted at once; one more is refused until another's bucket is full again.
const MAX_PEERS: usize = 64;
/// How often the history says that an address is refused.
const SAID_EVERY: Duration = Duration::from_secs(60);

#[derive(Debug)]
struct Bucket {
    /// What was taken and not refilled yet, at `at`.
    used: f64,
    at: Instant,
    said: Option<Instant>,
}

impl Bucket {
    fn used(&self, now: Instant) -> f64 {
        let back = now.saturating_duration_since(self.at).as_secs_f64() * f64::from(PER_SECOND);
        (self.used - back).max(0.0)
    }
}

#[derive(Debug, Default)]
pub struct ChangeRate(BTreeMap<IpAddr, Bucket>);

/// A request refused whole.
#[derive(Debug, PartialEq, Eq)]
pub struct Over {
    /// The seconds to wait; none: it asks for more than a burst, and never fits.
    pub retry: Option<u64>,
    /// Whether the history is to say so.
    pub say: bool,
}

/// The changes at once an engine with so many Senders and Receivers takes from one address.
pub fn burst(endpoints: usize) -> usize {
    (2 * endpoints).max(MIN_BURST)
}

/// The changes a request to the Connection API asks for: the activations it names, now or
/// scheduled. Staging alone changes nothing, and what does not read is refused by the API.
pub fn changes(method: &str, body: &[u8]) -> usize {
    let one = |params: &Value| params["activation"]["mode"].is_string();
    let read = || serde_json::from_slice::<Value>(body).ok();
    match method {
        "PATCH" => read().map_or(0, |v| usize::from(one(&v))),
        "POST" => read().map_or(0, |v| {
            let all = v.as_array().into_iter().flatten();
            all.filter(|x| one(&x["params"])).count()
        }),
        _ => 0,
    }
}

impl ChangeRate {
    /// Takes `n` changes by `peer`, all or none (none: nothing is counted).
    pub fn take(&mut self, peer: IpAddr, n: usize, burst: usize, now: Instant) -> Result<(), Over> {
        if n == 0 {
            return Ok(());
        }
        let quiet = |b: &Bucket| {
            b.said
                .is_none_or(|at| now.saturating_duration_since(at) >= SAID_EVERY)
        };
        self.0.retain(|_, b| b.used(now) > 0.0 || !quiet(b));
        if self.0.len() >= MAX_PEERS && !self.0.contains_key(&peer) {
            return Err(Over {
                retry: Some(1),
                say: false,
            });
        }
        let b = self.0.entry(peer).or_insert(Bucket {
            used: 0.0,
            at: now,
            said: None,
        });
        (b.used, b.at) = (b.used(now), now);
        let too_many = b.used + n as f64 - burst as f64;
        if too_many <= 0.0 {
            b.used += n as f64;
            return Ok(());
        }
        let say = quiet(b);
        if say {
            b.said = Some(now);
        }
        let wait = (too_many / f64::from(PER_SECOND)).ceil().max(1.0) as u64;
        Err(Over {
            retry: (n <= burst).then_some(wait),
            say,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_salvo_fits_whole_and_a_flood_is_held_to_the_refill() {
        let (a, b): (IpAddr, IpAddr) = ("192.0.2.9".parse().unwrap(), "192.0.2.8".parse().unwrap());
        assert_eq!((burst(7), burst(200)), (64, 400));
        let start = Instant::now();
        let at = |ms: u64| start + Duration::from_millis(ms);
        let mut r = ChangeRate::default();
        // Every one of 200 twice, one by one, in the same moment; then not one more.
        for _ in 0..400 {
            assert_eq!(r.take(a, 1, 400, at(0)), Ok(()));
        }
        assert_eq!(
            r.take(a, 1, 400, at(0)),
            Err(Over {
                retry: Some(1),
                say: true
            })
        );
        assert_eq!(r.take(b, 400, 400, at(0)), Ok(()), "each address its own");
        // Said once a minute, however often it asks; a second gives 20 back, no more.
        assert_eq!(
            r.take(a, 40, 400, at(1_000)),
            Err(Over {
                retry: Some(1),
                say: false
            })
        );
        let got = (0..100)
            .filter(|_| r.take(a, 1, 400, at(1_000)).is_ok())
            .count();
        assert_eq!(got, 20);
        assert_eq!(
            r.take(a, 100, 400, at(1_000)),
            Err(Over {
                retry: Some(5),
                say: false
            })
        );
        assert_eq!(
            r.take(a, 401, 400, at(61_000)),
            Err(Over {
                retry: None,
                say: true
            })
        );
        // Full again, and let go of.
        assert_eq!(r.take(a, 400, 400, at(61_000)), Ok(()));
        assert_eq!(r.take(b, 0, 400, at(500_000)), Ok(()));
        assert_eq!(r.take(b, 1, 400, at(500_000)), Ok(()));
        assert_eq!(r.0.len(), 1);
    }

    #[test]
    fn what_changes_nothing_is_not_counted() {
        let now = br#"{"master_enable":true,"activation":{"mode":"activate_immediate"}}"#;
        let off = br#"{"activation":{"mode":null}}"#;
        assert_eq!(changes("PATCH", now), 1);
        assert_eq!(changes("PATCH", off), 0);
        assert_eq!(changes("PATCH", br#"{"master_enable":true}"#), 0);
        assert_eq!(changes("PATCH", b"no"), 0);
        assert_eq!(changes("GET", now), 0);
        let item = |p: &[u8]| format!(r#"{{"id":"x","params":{}}}"#, String::from_utf8_lossy(p));
        let bulk = format!("[{},{},{}]", item(now), item(off), item(now));
        assert_eq!(changes("POST", bulk.as_bytes()), 2);
    }
}

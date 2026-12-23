//! How many changes over NMOS one address may make, over IS-05 and IS-08 together. Each is a
//! break in what is heard, a save of the patch and work for the audio side, so there is a bound;
//! but a controller switches a salvo at once, a request for each Receiver, and half a salvo is
//! worse than none. So the bound is a bucket that holds every Sender and Receiver connected and
//! mapped, twice; and a second bound, over ten minutes, spares the disk a flood that goes on.

use std::borrow::Cow;
use std::collections::{BTreeMap, VecDeque};
use std::net::IpAddr;
use std::time::{Duration, Instant};

use serde::de::{DeserializeSeed, Deserializer, IgnoredAny, MapAccess, SeqAccess, Visitor};

/// Changes a second, once the burst is used up.
pub const PER_SECOND: u32 = 20;
/// And for an address held, for the changes it made in [`LONG`].
pub const HELD_PER_SECOND: u32 = 2;
/// The least a burst holds.
const MIN_BURST: usize = 64;
pub const LONG: Duration = Duration::from_secs(600);
/// The least an address may make in [`LONG`] before it is held.
const MIN_LONG: usize = 600;
/// [`LONG`] is counted in slots of this many seconds.
const SLOT_S: u64 = 10;
/// The addresses counted at once.
const MAX_PEERS: usize = 64;
/// How often the history says that an address is refused.
const SAID_EVERY: Duration = Duration::from_secs(60);

/// What one address may make, for an engine of so many Senders and Receivers.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Limits {
    /// At once.
    pub burst: usize,
    /// In ten minutes.
    pub long: usize,
}

impl Limits {
    pub fn of(endpoints: usize) -> Limits {
        Limits {
            burst: (4 * endpoints).max(MIN_BURST),
            long: (10 * endpoints).max(MIN_LONG),
        }
    }
}

#[derive(Debug)]
struct Peer {
    /// What was taken and not refilled yet, at `at`.
    used: f64,
    at: Instant,
    /// When its refusal was last said.
    said: Option<Instant>,
    /// The changes made in each slot of the last [`LONG`], the oldest first.
    made: VecDeque<(u64, usize)>,
    held: bool,
}

impl Peer {
    fn per_second(&self) -> f64 {
        f64::from(if self.held {
            HELD_PER_SECOND
        } else {
            PER_SECOND
        })
    }

    fn refill(&mut self, now: Instant, slot: u64) {
        let back = now.saturating_duration_since(self.at).as_secs_f64() * self.per_second();
        (self.used, self.at) = ((self.used - back).max(0.0), now);
        while self
            .made
            .front()
            .is_some_and(|(s, _)| s + LONG.as_secs() / SLOT_S <= slot)
        {
            self.made.pop_front();
        }
    }

    fn long(&self) -> usize {
        self.made.iter().map(|(_, n)| n).sum()
    }

    fn quiet(&self, now: Instant) -> bool {
        self.said
            .is_none_or(|at| now.saturating_duration_since(at) >= SAID_EVERY)
    }
}

#[derive(Debug, Default)]
pub struct ChangeRate {
    peers: BTreeMap<IpAddr, Peer>,
    /// What the slots are counted from.
    start: Option<Instant>,
    lines: Vec<String>,
}

/// A request refused whole.
#[derive(Debug, PartialEq, Eq)]
pub struct Over {
    /// The seconds to wait; none: it asks for more than a burst, and never fits.
    pub retry: Option<u64>,
    /// The bound it met, in words.
    pub bound: String,
}

/// The changes a request asks for: the activations it names, now or scheduled (one for a channel
/// map). Staging alone changes nothing, and what does not read is refused by the API.
///
/// The body is read past, not into a tree: this comes before the API weighs it, and a small body
/// can be a large tree. A key given twice counts if either would, whichever the API takes.
pub fn changes(map: bool, method: &str, body: &[u8]) -> usize {
    let one = &["activation", "mode"][..];
    let path = match method {
        "POST" if map => Path::Keys(one),
        "PATCH" => Path::Keys(one),
        "POST" => Path::Each(&["params", "activation", "mode"]),
        _ => return 0,
    };
    let mut body = serde_json::Deserializer::from_slice(body);
    path.deserialize(&mut body).unwrap_or(0)
}

/// Where a mode is: under these keys, or under them in each item of a list. Read, it is how many
/// are given (as text).
#[derive(Clone, Copy)]
enum Path {
    Keys(&'static [&'static str]),
    Each(&'static [&'static str]),
}

impl<'de> DeserializeSeed<'de> for Path {
    type Value = usize;

    fn deserialize<D: Deserializer<'de>>(self, d: D) -> Result<usize, D::Error> {
        d.deserialize_any(self)
    }
}

impl<'de> Visitor<'de> for Path {
    type Value = usize;

    fn expecting(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("JSON")
    }

    fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<usize, A::Error> {
        let mut found = 0;
        while let Some(key) = map.next_key::<Cow<'de, str>>()? {
            match self {
                Path::Keys([first, rest @ ..]) if key == *first => {
                    found = map.next_value_seed(Path::Keys(rest))?.max(found);
                }
                _ => {
                    map.next_value::<IgnoredAny>()?;
                }
            }
        }
        Ok(found)
    }

    fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<usize, A::Error> {
        let mut found = 0;
        if let Path::Each(keys) = self {
            while let Some(n) = seq.next_element_seed(Path::Keys(keys))? {
                found += n;
            }
        }
        while seq.next_element::<IgnoredAny>()?.is_some() {}
        Ok(found)
    }

    fn visit_str<E>(self, _: &str) -> Result<usize, E> {
        Ok(usize::from(matches!(self, Path::Keys([]))))
    }

    fn visit_bool<E>(self, _: bool) -> Result<usize, E> {
        Ok(0)
    }

    fn visit_i64<E>(self, _: i64) -> Result<usize, E> {
        Ok(0)
    }

    fn visit_u64<E>(self, _: u64) -> Result<usize, E> {
        Ok(0)
    }

    fn visit_f64<E>(self, _: f64) -> Result<usize, E> {
        Ok(0)
    }

    fn visit_unit<E>(self) -> Result<usize, E> {
        Ok(0)
    }
}

impl ChangeRate {
    fn slot(&mut self, now: Instant) -> u64 {
        let start = *self.start.get_or_insert(now);
        now.saturating_duration_since(start).as_secs() / SLOT_S
    }

    /// Takes `n` changes by `who`, all or none (none: nothing is counted).
    pub fn take(&mut self, who: IpAddr, n: usize, may: Limits, now: Instant) -> Result<(), Over> {
        if n == 0 {
            return Ok(());
        }
        let slot = self.slot(now);
        if !self.peers.contains_key(&who) && self.peers.len() >= MAX_PEERS {
            // One that could make a whole burst again gives its place, the longest silent first.
            self.peers.values_mut().for_each(|p| p.refill(now, slot));
            let last = |p: &Peer| p.made.back().map(|(s, _)| *s);
            let free = self.peers.iter().filter(|(_, p)| p.used == 0.0 && !p.held);
            let Some(gone) = free.min_by_key(|(_, p)| last(p)).map(|(a, _)| *a) else {
                let bound = format!("more than {MAX_PEERS} addresses make changes");
                return Err(Over {
                    retry: Some(1),
                    bound,
                });
            };
            self.peers.remove(&gone);
        }
        let p = self.peers.entry(who).or_insert(Peer {
            used: 0.0,
            at: now,
            said: None,
            made: VecDeque::new(),
            held: false,
        });
        p.refill(now, slot);
        let too_many = p.used + n as f64 - may.burst as f64;
        if too_many > 0.0 {
            let per_second = p.per_second();
            let bound = format!(
                "more than {} changes at once, or {per_second} a second after that",
                may.burst
            );
            // One held has had its line.
            if !p.held && p.quiet(now) {
                p.said = Some(now);
                self.lines.push(format!(
                    "NMOS: changes by {who} are refused for now: {bound}"
                ));
            }
            let wait = (too_many / per_second).ceil().max(1.0) as u64;
            let retry = (n <= may.burst).then_some(wait);
            return Err(Over { retry, bound });
        }
        p.used += n as f64;
        match p.made.back_mut().filter(|(s, _)| *s == slot) {
            Some((_, made)) => *made += n,
            None => p.made.push_back((slot, n)),
        }
        if !p.held && p.long() >= may.long {
            p.held = true;
            self.lines.push(format!(
                "NMOS: changes by {who} are held to {HELD_PER_SECOND} a second for now: {} within 10 minutes",
                p.long()
            ));
        }
        Ok(())
    }

    /// What there is to say since the last time. An address is held until it made fewer than
    /// half of what it may in ten minutes, so that it does not come and go at the bound.
    pub fn take_lines(&mut self, may: Limits, now: Instant) -> Vec<String> {
        let slot = self.slot(now);
        for (who, p) in self.peers.iter_mut().filter(|(_, p)| p.held) {
            p.refill(now, slot);
            if p.long() < may.long / 2 {
                p.held = false;
                self.lines.push(format!(
                    "NMOS: changes by {who} are no longer held to {HELD_PER_SECOND} a second"
                ));
            }
        }
        std::mem::take(&mut self.lines)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ip(s: &str) -> IpAddr {
        s.parse().unwrap()
    }

    /// The changes taken of those asked for one by one, ten times a second or more.
    fn flood(
        r: &mut ChangeRate,
        a: IpAddr,
        may: Limits,
        start: Instant,
        s: std::ops::Range<u64>,
    ) -> usize {
        let ticks = (s.start * 10..s.end * 10).map(|t| start + Duration::from_millis(t * 100));
        ticks
            .map(|now| {
                (0..may.burst)
                    .take_while(|_| r.take(a, 1, may, now).is_ok())
                    .count()
            })
            .sum()
    }

    #[test]
    fn a_salvo_of_connections_and_maps_fits_whole() {
        let a = ip("192.0.2.9");
        assert_eq!(
            Limits::of(7),
            Limits {
                burst: 64,
                long: 600
            }
        );
        let may = Limits::of(100);
        assert_eq!(
            may,
            Limits {
                burst: 400,
                long: 1_000
            }
        );
        let now = Instant::now();
        let mut r = ChangeRate::default();
        // Each of 100 connected and mapped, twice, one by one in the same moment; then no more.
        for _ in 0..400 {
            assert_eq!(r.take(a, 1, may, now), Ok(()));
        }
        assert_eq!(r.take(a, 1, may, now).unwrap_err().retry, Some(1));
        assert_eq!(
            r.take(ip("192.0.2.8"), 400, may, now),
            Ok(()),
            "each address its own"
        );
        let later = now + Duration::from_secs(1);
        assert_eq!(r.take(a, 100, may, later).unwrap_err().retry, Some(4));
        assert_eq!(r.take(a, 401, may, later).unwrap_err().retry, None);
        assert_eq!(
            (0..100)
                .filter(|_| r.take(a, 1, may, later).is_ok())
                .count(),
            20
        );
        // Said once a minute.
        let bound = "more than 400 changes at once, or 20 a second after that";
        let line = format!("NMOS: changes by 192.0.2.9 are refused for now: {bound}");
        assert_eq!(r.take_lines(may, later), [line]);
        assert!(r.take(a, 100, may, later).is_err());
        assert!(r.take_lines(may, later).is_empty());
    }

    #[test]
    fn a_flood_that_goes_on_is_held_and_let_go_and_each_is_said() {
        let a = ip("192.0.2.9");
        let may = Limits::of(7);
        let start = Instant::now();
        let mut r = ChangeRate::default();
        let taken = flood(&mut r, a, may, start, 0..600);
        assert!((1_700..1_800).contains(&taken), "{taken}");
        let at = |s: u64| start + Duration::from_secs(s);
        let said = r.take_lines(may, at(600));
        assert_eq!(said.len(), 2, "{said:?}");
        assert!(said[0].contains("are refused for now"));
        assert_eq!(
            said[1],
            "NMOS: changes by 192.0.2.9 are held to 2 a second for now: 600 within 10 minutes"
        );
        // It goes on: still held, nothing more is said.
        assert!((1_100..1_300).contains(&flood(&mut r, a, may, start, 600..1_200)));
        assert!(r.take_lines(may, at(1_200)).is_empty());
        // It stops: held until it made fewer than 300 in ten minutes, then said once.
        assert!(r.take_lines(may, at(1_600)).is_empty());
        let end = "NMOS: changes by 192.0.2.9 are no longer held to 2 a second";
        assert_eq!(r.take_lines(may, at(1_700)), [end]);
        assert!(r.take_lines(may, at(1_800)).is_empty());
        for _ in 0..64 {
            assert_eq!(r.take(a, 1, may, at(1_800)), Ok(()));
        }
    }

    #[test]
    fn a_day_of_whole_salvos_is_never_held() {
        // 200 Senders and Receivers, all of them switched every 70 s for a day.
        let (a, may) = (ip("192.0.2.9"), Limits::of(200));
        let start = Instant::now();
        let mut r = ChangeRate::default();
        for salvo in 0..1_234 {
            let now = start + Duration::from_secs(salvo * 70);
            for _ in 0..200 {
                assert_eq!(r.take(a, 1, may, now), Ok(()), "{salvo}");
            }
        }
        assert!(r.take_lines(may, start).is_empty());
    }

    #[test]
    fn the_sixty_fifth_address_takes_the_place_of_a_silent_one() {
        let may = Limits::of(7);
        let start = Instant::now();
        let mut r = ChangeRate::default();
        for n in 0..64 {
            assert_eq!(r.take(ip(&format!("192.0.2.{n}")), 1, may, start), Ok(()));
        }
        let other = ip("198.51.100.1");
        assert_eq!(r.take(other, 1, may, start).unwrap_err().retry, Some(1));
        assert_eq!(
            r.take(other, 1, may, start + Duration::from_secs(1)),
            Ok(())
        );
        assert_eq!(r.peers.len(), 64);
    }

    #[test]
    fn what_changes_nothing_is_not_counted() {
        let now = br#"{"master_enable":true,"activation":{"mode":"activate_immediate"}}"#;
        let off = br#"{"activation":{"mode":null}}"#;
        assert_eq!(changes(false, "PATCH", now), 1);
        assert_eq!(changes(false, "PATCH", off), 0);
        assert_eq!(changes(false, "PATCH", br#"{"master_enable":true}"#), 0);
        assert_eq!(changes(false, "PATCH", b"no"), 0);
        assert_eq!(changes(false, "GET", now), 0);
        let item = |p: &[u8]| format!(r#"{{"id":"x","params":{}}}"#, String::from_utf8_lossy(p));
        let bulk = format!("[{},{},{}]", item(now), item(off), item(now));
        assert_eq!(changes(false, "POST", bulk.as_bytes()), 2);
        assert_eq!(changes(true, "POST", now), 1);
        assert_eq!(changes(true, "DELETE", b""), 0);
        // However it is written, what the API may take as a change counts.
        for body in [
            r#"{"activation":{"mode":"activate_immediate"},"activation":{"mode":null}}"#,
            r#"{"activation":{"mode":null},"activation":{"mode":"activate_immediate"}}"#,
            r#"{"activation":{"mode":null,"mode":"x"},"n":[1,-1,1.5,true,null,{"mode":[]}]}"#,
            r#"{"\u0061ctivation":{"m\u006fde":"x"}}"#,
        ] {
            assert_eq!(changes(true, "POST", body.as_bytes()), 1, "{body}");
        }
        for body in [
            "[]",
            "7",
            "\"mode\"",
            r#"{"activation":"mode"}"#,
            r#"{"mode":"x"}"#,
            r#"{"activation":{"mode":{"mode":"x"}}}"#,
        ] {
            assert_eq!(changes(true, "POST", body.as_bytes()), 0, "{body}");
        }
    }
}

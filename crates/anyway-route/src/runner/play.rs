// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

//! What a subscription plays on one sound device, and how that changes from one feed to the next.
//!
//! What is heard plays on until what is chosen in its place is there, however long that takes: the
//! mixer hands the outputs over in the block in which the new feed begins, and says so
//! ([`PlayerStats::start`]). Nobody else can tell, as a feed may begin in any block. So one that is
//! not wanted any more and was not heard yet is asked back ([`Sink::remove_unheard`]), and stays here
//! until the mixer has answered: it never began, or it is what is heard now.
//!
//! A feed takes outputs only from those added before it. So a new choice is added last, always.
//!
//! An output may be given to another subscription, whose stream is not there yet. What is heard on it
//! stays here until a feed added later has begun on it ([`Still`]), though this subscription plays
//! something else by then, or nothing. Which outputs somebody is to play at all, `wanted` tells.

use std::sync::Weak;

use super::*;

/// How many feeds may wait for the mixer's answer, with the newest: an answer takes a block, so more
/// than these mean a sound device that stands still, and then nothing is added.
pub(super) const MOST_ASKED: usize = 2;

/// How long the channels of a feed that was heard and is removed are kept at most, for its fade: it is
/// 5 ms and a block of the device's, and known to be over when the mixer has let go of the feed.
const FADES_NS: i64 = 250_000_000;

/// The audio of a session, as a feed plays it.
#[derive(Clone)]
pub(super) struct Source {
    /// The session's number.
    pub session: u64,
    /// The stream's name.
    pub name: Arc<str>,
    pub reader: RingReader,
    pub clock: Arc<dyn ClockSource>,
    pub media: MediaClock,
    pub offset: LinkOffset,
    pub channels: usize,
    pub running_late: Arc<AtomicU32>,
}

impl Source {
    /// Adds a feed of it that plays `map` as far as the device has the outputs.
    fn add(&self, sink: &mut dyn Sink, map: &[Option<u16>]) -> Result<Feed, AddError> {
        let mut fitted = map.to_vec();
        fitted.resize(sink.channels(), None);
        // `FeedConfig` is `#[non_exhaustive]`: `new` makes it, and the receive's own lateness counter
        // replaces the fresh one.
        let mut config = FeedConfig::new(
            self.reader.clone(),
            self.clock.clone(),
            self.media,
            self.offset.clone(),
            self.channels,
            fitted,
        );
        config.running_late = self.running_late.clone();
        let (id, stats) = sink.add(config)?;
        Ok(Feed {
            id,
            stats,
            number: next_number(),
            map: map.to_vec(),
            has: sink.channels(),
            source: self.clone(),
            heard: false,
            began: false,
            seen_frames: 0,
            uncounted: Start::default(),
        })
    }
}

/// A feed in the mixer.
pub(super) struct Feed {
    pub id: FeedId,
    pub stats: Arc<PlayerStats>,
    /// Higher than that of every feed before it.
    pub number: u64,
    /// What it plays of the stream on each output of the device, as it was asked for: the device may
    /// have fewer.
    pub map: Vec<Option<u16>>,
    /// The device's outputs.
    has: usize,
    pub source: Source,
    /// It is what is heard here: it has begun, or it took the place of one that had, with the outputs
    /// that one was to keep.
    pub heard: bool,
    /// The mixer has said that it began.
    began: bool,
    /// The audio frames counted of it.
    seen_frames: u64,
    /// What it had counted before it was heard, and while its device started: of audio nobody hears.
    pub uncounted: Start,
}

impl Feed {
    /// The outputs it plays on, of those that the device has.
    fn outputs(&self) -> impl Iterator<Item = usize> + '_ {
        let there = self.map.iter().take(self.has).enumerate();
        there.filter_map(|(o, c)| c.is_some().then_some(o))
    }

    /// What it has played since this was last asked.
    fn frames(&mut self) -> u64 {
        let now = self.stats.delivery().audio_frames;
        now.saturating_sub(std::mem::replace(&mut self.seen_frames, now))
    }

    pub fn count_from_now(&mut self) {
        self.uncounted = Start {
            gaps: self.stats.gaps(),
            resyncs: self.stats.read().2,
            underrun_frames: self.stats.underrun_frames(),
        };
    }
}

/// A feed that is not the newest.
pub(super) struct Earlier {
    pub feed: Feed,
    /// None: it is what is heard. Else it was asked back, and whether the mixer took the question.
    pub asked: Option<bool>,
}

/// A feed that is heard on outputs that another subscription is to play.
pub(super) struct Still {
    pub feed: Feed,
    pub outputs: BTreeSet<usize>,
}

/// A feed that was heard, and fades: its channels are kept until it has.
struct Fading {
    map: Vec<Option<u16>>,
    session: u64,
    stats: Weak<PlayerStats>,
    since_ns: i64,
}

/// What a join plays on one sound device: its feed there, and those before it.
#[derive(Default)]
pub(super) struct Play {
    /// The newest, which plays what the map asks for, or is to.
    pub feed: Option<Feed>,
    /// At most one that is heard, until the newest begins, and at most [`MOST_ASKED`] asked back.
    pub earlier: Vec<Earlier>,
    /// Those heard on outputs given away, until what is to play there has begun.
    pub still: Vec<Still>,
    /// A later feed has taken an output of the newest: that is to be added anew.
    pub overtaken: bool,
    /// What is asked for is not in the mixer yet: it is tried again at each report.
    pub pending: bool,
    /// Somebody chose what is asked for, so a feed that waits gives way to it. What nobody asked for
    /// (more of a map, as there is memory again) waits until that one has begun.
    pub asked: bool,
    /// The mixer was full when it was last tried.
    full: bool,
    /// How often it was found full since the last report, each change counted once however often it was
    /// tried (see `Runner::say_waits`).
    pub mixer_full: u32,
    /// The session and the map that the device refused: not asked again.
    pub refused: Option<(u64, Vec<Option<u16>>)>,
    /// Audio frames heard and not told yet ([`Play::take_frames`]).
    played: u64,
    fading: Vec<Fading>,
    /// The resampler's reach for this stream at a device rate, `(device rate, frames)`: made
    /// once (a `Playout` holds a kernel table and buffers) and made again only when the device
    /// rate changes.
    pub reach: Option<(u32, u32)>,
}

/// Whether two maps play the same: a shorter one plays nothing beyond its end.
pub(super) fn same_map(a: &[Option<u16>], b: &[Option<u16>]) -> bool {
    let at = |m: &[Option<u16>], o: usize| m.get(o).copied().flatten();
    (0..a.len().max(b.len())).all(|o| at(a, o) == at(b, o))
}

impl Play {
    fn heard_at(&self) -> Option<usize> {
        self.earlier.iter().position(|e| e.asked.is_none())
    }

    /// What is heard here.
    pub fn heard(&self) -> Option<&Feed> {
        let newest = self.feed.as_ref().filter(|f| f.heard);
        newest.or_else(|| Some(&self.earlier[self.heard_at()?].feed))
    }

    /// What is told of it: the feed that is heard, or, where none is, the one that is to be.
    pub fn shown(&self) -> Option<&Feed> {
        self.heard().or(self.feed.as_ref())
    }

    pub fn shown_mut(&mut self) -> Option<&mut Feed> {
        let number = self.shown()?.number;
        self.own_mut().find(|f| f.number == number)
    }

    /// Every feed that is in the mixer, or may be.
    pub fn feeds(&self) -> impl Iterator<Item = &Feed> {
        let still = self.still.iter().map(|s| &s.feed);
        self.own().chain(still)
    }

    /// Those of them that play what this subscription is to, or did last.
    fn own(&self) -> impl Iterator<Item = &Feed> {
        self.earlier.iter().map(|e| &e.feed).chain(&self.feed)
    }

    fn own_mut(&mut self) -> impl Iterator<Item = &mut Feed> {
        let earlier = self.earlier.iter_mut().map(|e| &mut e.feed);
        earlier.chain(&mut self.feed)
    }

    /// The channels of session `number` that its feeds play, or fade from.
    pub fn channels_of(&self, number: u64) -> impl Iterator<Item = u16> + '_ {
        let own = move |session: &u64| *session == number;
        let feeds = self.feeds().filter(move |f| own(&f.source.session));
        let fading = self.fading.iter().filter(move |f| own(&f.session));
        let maps = feeds.map(|f| &f.map).chain(fading.map(|f| &f.map));
        maps.flatten().flatten().copied()
    }

    /// Audio frames heard here since this was last asked. While a feed waits to take over, only what
    /// is heard counts, not both.
    pub fn take_frames(&mut self) -> u64 {
        let new: u64 = self
            .own_mut()
            .map(|f| f.frames() * u64::from(f.heard))
            .sum();
        std::mem::take(&mut self.played) + new
    }

    /// Takes in what the mixer has said since the last look. Whether a feed has gone, and its channels
    /// and its session may.
    pub fn settle(&mut self, sink: &mut dyn Sink, wanted: Wanted, now_ns: i64) -> bool {
        let had = self.feeds().count() + self.fading.len();
        for earlier in &mut self.earlier {
            if earlier.asked == Some(false) {
                earlier.asked = Some(sink.remove_unheard(earlier.feed.id));
            }
        }
        let new = |f: &&Feed| !f.began && f.stats.start() == FeedStart::Began;
        let mut began: Vec<u64> = self.own().filter(new).map(|f| f.number).collect();
        began.sort_unstable();
        for number in began {
            self.has_begun(sink, number, wanted);
        }
        let never = |f: &Feed| !f.began && f.stats.start() == FeedStart::Never;
        self.earlier.retain(|e| !never(&e.feed));
        if self.feed.as_ref().is_some_and(never) {
            // Not asked back: its mixer refused it, or is gone.
            self.feed = None;
            self.pending = true;
        }
        self.fading
            .retain(|f| f.stats.strong_count() > 0 && now_ns.saturating_sub(f.since_ns) < FADES_NS);
        had != self.feeds().count() + self.fading.len()
    }

    /// Lets go of what is heard on outputs given away, as far as it is not any more: a feed added later
    /// has begun there (`taken`: the newest that has, by output), or nobody is to play them now, and then
    /// they are silent at once. Whether one has gone.
    pub fn settle_still(
        &mut self,
        sink: &mut dyn Sink,
        wanted: Wanted,
        taken: impl Fn(usize) -> u64,
        now_ns: i64,
    ) -> bool {
        let had = self.still.len();
        for mut still in std::mem::take(&mut self.still) {
            let number = still.feed.number;
            still.outputs.retain(|o| taken(*o) <= number);
            if still.outputs.is_empty() {
                // Nothing of it is heard.
                sink.remove(still.feed.id);
                continue;
            }
            let stay: BTreeSet<usize> = still
                .outputs
                .iter()
                .copied()
                .filter(|o| wanted(*o))
                .collect();
            // Not its subscription's any more, so not counted as what that has played.
            let _ = still.feed.frames();
            if stay.is_empty() {
                self.fade(sink, still.feed, now_ns);
                continue;
            }
            if stay != still.outputs {
                let map = still.feed.map.iter().enumerate();
                let map: Vec<_> = map.map(|(o, c)| c.filter(|_| stay.contains(&o))).collect();
                // Without room it is tried again.
                if let Ok(mut kept) = still.feed.source.add(sink, &map) {
                    kept.heard = true;
                    self.fade(sink, std::mem::replace(&mut still.feed, kept), now_ns);
                    still.outputs = stay;
                }
            }
            self.still.push(still);
        }
        had != self.still.len()
    }

    /// `feed` is heard, and what comes after it has begun, or there is nothing to: it goes, but for
    /// outputs given away that nothing has taken from it yet.
    fn is_replaced(&mut self, sink: &mut dyn Sink, feed: Feed, by: &[Option<u16>], wanted: Wanted) {
        let taken = |o: usize| by.get(o).is_some_and(Option::is_some);
        let given = feed.outputs().filter(|o| !taken(*o) && wanted(*o));
        let outputs: BTreeSet<usize> = given.collect();
        if feed.heard && !outputs.is_empty() {
            self.still.push(Still { feed, outputs });
        } else {
            sink.remove(feed.id);
        }
    }

    /// The feed of this number is what is heard from now on. Those before it have lost their outputs to
    /// it, for good.
    fn has_begun(&mut self, sink: &mut dyn Sink, number: u64, wanted: Wanted) {
        if self.own().any(|f| f.heard && f.number > number) {
            // Asked back too late, and what goes on in the place of the one before it is after it: that
            // takes the outputs from it now.
            for feed in self.own_mut().filter(|f| f.number == number) {
                feed.began = true;
            }
            return;
        }
        // What was heard until now, counted once: both have played since the last look.
        let mut frames = 0;
        for feed in self.own_mut() {
            let new = feed.frames();
            if feed.heard || feed.number == number {
                frames = new.max(frames);
            }
        }
        self.played += frames;
        let by = self.own().find(|f| f.number == number);
        let by = by.map(|f| f.map.clone()).unwrap_or_default();
        for earlier in std::mem::take(&mut self.earlier) {
            match earlier.feed.number >= number {
                true => self.earlier.push(earlier),
                false => self.is_replaced(sink, earlier.feed, &by, wanted),
            }
        }
        if let Some(lost) = self.feed.take_if(|f| f.number < number) {
            // It was gone back to while another began after all: it is added anew.
            sink.remove(lost.id);
            self.pending = true;
        }
        for earlier in &mut self.earlier {
            if earlier.feed.number == number {
                earlier.asked = None;
            }
        }
        if let Some(feed) = self.own_mut().find(|f| f.number == number) {
            if !std::mem::replace(&mut feed.heard, true) {
                feed.count_from_now();
                // Read, and so begun anew.
                let _ = feed.stats.take_margin_ms();
            }
            feed.began = true;
        }
    }

    /// What is heard here though something else is chosen: its stream, and its outputs.
    pub fn told(&self) -> impl Iterator<Item = (&str, Vec<usize>)> {
        let own = self.heard_at().map(|at| {
            let feed = &self.earlier[at].feed;
            (&*feed.source.name, feed.outputs().collect())
        });
        let still = self.still.iter();
        let still = still.map(|s| (&*s.feed.source.name, s.outputs.iter().copied().collect()));
        own.into_iter().chain(still)
    }

    /// Whether the mixer has no room for what is asked for.
    pub fn is_full(&self) -> bool {
        self.pending && self.full
    }

    /// Has `map` of `source` played here, whatever is heard or waits now: once more with the same it
    /// does nothing, or goes on with what could not be done. `others_first`: another subscription is
    /// silent until the mixer has room for it. `wanted`: whether an output is to be played, by whomever.
    /// An error: the device refuses it.
    pub fn drive(
        &mut self,
        sink: &mut dyn Sink,
        source: &Source,
        map: &[Option<u16>],
        others_first: bool,
        wanted: Wanted,
        now_ns: i64,
    ) -> Result<Driven, AddError> {
        let driven = self.driven(sink, source, map, others_first, wanted, now_ns);
        if matches!(driven, Ok(Driven::Waits)) {
            self.pending = true;
        } else {
            (self.pending, self.asked, self.full) = (false, false, false);
        }
        driven
    }

    fn driven(
        &mut self,
        sink: &mut dyn Sink,
        source: &Source,
        map: &[Option<u16>],
        others_first: bool,
        wanted: Wanted,
        now_ns: i64,
    ) -> Result<Driven, AddError> {
        let same = |f: &Feed| f.source.session == source.session && same_map(&f.map, map);
        let wanted = |o: usize| map.get(o).is_some_and(Option::is_some) || wanted(o);
        let keeps = |f: &Feed| -> Vec<Option<u16>> {
            let outputs = f.map.iter().enumerate();
            outputs.map(|(o, c)| c.filter(|_| wanted(o))).collect()
        };
        // One that began though it was asked back may play an output that nobody wants any more.
        let over = |f: &Feed| keeps(f) != f.map;
        let over = self
            .heard_at()
            .is_some_and(|at| over(&self.earlier[at].feed));
        let again = self.overtaken;
        if self.feed.as_ref().is_some_and(same) && !over && !again {
            return Ok(Driven::Same);
        }
        self.asked |= over || again;
        let own = |f: &Feed| f.source.session == source.session;
        if others_first && self.own().any(own) {
            return Ok(Driven::Waits);
        }
        let waits = self.feed.as_ref().is_some_and(|f| !f.heard);
        let asked = self.earlier.iter().filter(|e| e.asked.is_some()).count();
        if waits && !self.asked || asked + usize::from(waits) > MOST_ASKED {
            return Ok(Driven::Waits);
        }
        if let Some(feed) = self.feed.take() {
            let asked = (!feed.heard).then(|| sink.remove_unheard(feed.id));
            self.earlier.push(Earlier { feed, asked });
        }
        self.overtaken = false;
        let back = |at: &usize| !again && same(&self.earlier[*at].feed);
        if let Some(at) = self.heard_at().filter(back) {
            // What is heard is asked for again: only what was to come after it is taken back.
            self.feed = Some(self.earlier.swap_remove(at).feed);
            return Ok(Driven::Same);
        }
        if self.earlier.iter().any(|e| e.asked == Some(false)) {
            return Ok(Driven::Waits);
        }
        if let Some(at) = self.heard_at() {
            let heard = &self.earlier[at].feed;
            let keeps = keeps(heard);
            if !plays(&keeps) {
                let feed = self.earlier.swap_remove(at).feed;
                self.fade(sink, feed, now_ns);
            } else if keeps != heard.map {
                // An output switched off is silent at once. The others go on by a new feed, which begins in
                // the block in which this one fades.
                let mut kept = match heard.source.add(sink, &keeps) {
                    Ok(kept) => kept,
                    Err(e) => return self.no_room(e),
                };
                kept.heard = true;
                let feed = self.earlier.swap_remove(at).feed;
                self.fade(sink, feed, now_ns);
                if same(&kept) {
                    self.feed = Some(kept);
                    return Ok(Driven::Added);
                }
                self.earlier.push(Earlier {
                    feed: kept,
                    asked: None,
                });
            }
        }
        match source.add(sink, map) {
            Ok(feed) => {
                self.feed = Some(feed);
                Ok(Driven::Added)
            }
            Err(e) => self.no_room(e),
        }
    }

    fn no_room(&mut self, why: AddError) -> Result<Driven, AddError> {
        match why {
            AddError::Busy => {}
            // It holds this until what waits there has come, which may take however long.
            AddError::Full => {
                if !std::mem::replace(&mut self.full, true) {
                    self.mixer_full += 1;
                }
            }
            e => return Err(e),
        }
        Ok(Driven::Waits)
    }

    /// Removes one that is heard.
    fn fade(&mut self, sink: &mut dyn Sink, mut feed: Feed, now_ns: i64) {
        self.played += feed.frames();
        sink.remove(feed.id);
        self.fading.push(Fading {
            map: feed.map,
            session: feed.source.session,
            stats: Arc::downgrade(&feed.stats),
            since_ns: now_ns,
        });
    }

    /// This subscription is to play nothing here any more. What is heard fades, but on outputs given to
    /// another, which have to be silent only if nobody is to play them.
    pub fn silence(&mut self, sink: &mut dyn Sink, wanted: Wanted, now_ns: i64) {
        if let Some(feed) = self.feed.take() {
            let asked = (!feed.heard).then(|| sink.remove_unheard(feed.id));
            self.earlier.push(Earlier { feed, asked });
        }
        for mut earlier in std::mem::take(&mut self.earlier) {
            if earlier.feed.heard {
                self.played += earlier.feed.frames();
            }
            let given = earlier.feed.outputs().any(wanted);
            match earlier.asked {
                None if given => {
                    // Those that nobody is to play are told from the others at the next look.
                    self.still.push(Still {
                        outputs: earlier.feed.outputs().collect(),
                        feed: earlier.feed,
                    });
                }
                None => self.fade(sink, earlier.feed, now_ns),
                // It may have begun, and then it is what is heard there.
                Some(_) if given => self.earlier.push(earlier),
                Some(_) => sink.remove(earlier.feed.id),
            }
        }
        self.settle_still(sink, wanted, |_| 0, now_ns);
        self.idle();
    }

    fn idle(&mut self) {
        (self.pending, self.asked, self.full) = (false, false, false);
        self.overtaken = false;
    }

    /// Everything goes at once, whoever is to play the outputs.
    pub fn end(&mut self, sink: &mut dyn Sink, now_ns: i64) {
        let still = std::mem::take(&mut self.still);
        still
            .into_iter()
            .for_each(|s| self.fade(sink, s.feed, now_ns));
        self.silence(sink, &|_| false, now_ns);
    }

    /// The device has gone, and every feed with it.
    pub fn lost(&mut self) {
        self.played = self.take_frames();
        self.feed = None;
        self.earlier.clear();
        self.still.clear();
        self.fading.clear();
        self.refused = None;
        self.idle();
    }
}

/// Whether an output of the device is to be played by anybody.
pub(super) type Wanted<'a> = &'a dyn Fn(usize) -> bool;

/// What came of [`Play::drive`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Driven {
    /// It plays that, or is about to.
    Same,
    Added,
    /// The mixer has no room, or has not answered: it is to be tried again.
    Waits,
}

#[cfg(test)]
mod tests;

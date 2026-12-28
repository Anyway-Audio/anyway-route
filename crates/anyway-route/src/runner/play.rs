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
//! What is heard on an output, and who is to play it, stands in one place, the device's table of
//! outputs ([`Output`]): each question about it is answered from there.
//!
//! - A feed takes outputs only from those added before it. So what is heard on an output is the newest
//!   feed that has begun there, and the others have lost it for good.
//! - A feed that is not the newest of its subscription stays for as long as it is heard on an output that
//!   anybody is to play, and on no other ([`Play::trim`]). In a full mixer one at a time gives way to what
//!   waits for its place and can begin (`Runner::gives_way`).
//! - An output that is switched off while its feed is heard on others takes a new feed for those, and so a
//!   place. Without one for each, a single feed of silence takes all such outputs over ([`Hush`]).
//! - The newest that has lost an output of its map is added anew ([`Play::drive`]).

use std::sync::Weak;

use anyway_stream::clock::ClockModel;
use anyway_stream::ring::{ring_of, RingWriter};

use super::*;

/// How many feeds may wait for the mixer's answer, with the newest: an answer takes a block, so more
/// than these mean a sound device that stands still, and then nothing is added.
pub(super) const MOST_ASKED: usize = 2;

/// How long the channels of a feed that was heard and is removed are kept at most, for its fade: it is
/// 5 ms and a block of the device's, and known to be over when the mixer has let go of the feed.
const FADES_NS: i64 = 250_000_000;

/// How far ahead of now a [`Hush`] has its silence: longer than a pass of the engine and what a feed looks
/// ahead for a hole; and from how long ago, which is longer than the resampler's reach.
const HUSH_NS: (i64, i64) = (60_000_000, 250_000_000);
const HUSH_RATE: u32 = 48_000;

/// How long what waits for room in a full mixer lets that come by itself, before an old feed gives way: a feed
/// that was added begins after 200 ms at most if its stream is there, and what it takes the outputs from goes.
pub(super) const ROOM_NS: i64 = 250_000_000;

/// One output of a sound device.
#[derive(Clone, Copy, Debug, Default)]
pub(super) struct Output {
    /// The subscription that is to play it, there or not ([`Runner::set_wanted`]).
    pub wanted: Option<u32>,
    /// That one finds no room beside what is heard, which would else wait for it for ever.
    pub no_room: bool,
    /// The number of the newest feed of which the mixer has said that it began there: heard now, or gone.
    began: u64,
    /// That of the feed that was added to go on there in the place of one that is heard; 0: none. It begins in
    /// the block in which that one fades, so it stands for it until it has begun, or is taken back.
    goes_on: u64,
    /// It is switched off, and the device's [`Hush`] is about to silence it.
    hushes: bool,
}

impl Output {
    /// The number of the feed that is heard on it, or was last.
    pub fn heard(&self) -> u64 {
        self.began.max(self.goes_on)
    }

    /// The device has gone, and every feed with it.
    pub fn lost(&mut self) {
        (self.began, self.goes_on, self.hushes) = (0, 0, false);
    }
}

/// The audio of a session, as a feed plays it.
#[derive(Clone)]
pub(super) struct Source {
    /// The session's number.
    pub session: u64,
    pub reader: RingReader,
    pub clock: Arc<dyn ClockSource>,
    pub media: MediaClock,
    pub offset: LinkOffset,
    /// The delay a person chose, in microseconds, that the offset was made of; None: automatic.
    pub chosen: Option<u32>,
    pub channels: usize,
    /// Those that the session has memory for now; None: it gave all of it back, and nothing of it is heard.
    pub has: Option<ChannelSet>,
    pub running_late: Arc<AtomicU32>,
}

/// What is known of the sessions whose feeds are trimmed.
#[derive(Default)]
pub(super) struct Sessions {
    /// Those that have brought nothing for long: they keep no output of another subscription's.
    pub quiet: BTreeSet<u64>,
    /// The newest, and the channels it has memory for: a feed that waited for another would not begin.
    pub newest: Option<(u64, ChannelSet)>,
}

impl Sessions {
    fn has(&self, feed: &Feed, channel: u16) -> bool {
        let newest = self
            .newest
            .filter(|(number, _)| *number == feed.source.session);
        newest.is_none_or(|(_, channels)| channels.has(channel))
    }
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
    /// It has begun, or it took the place of one that had, with the outputs that one was to keep.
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

    /// Those of them that it is heard on.
    pub fn heard_on<'a>(&'a self, table: &'a [Output]) -> impl Iterator<Item = usize> + 'a {
        let own = |o: &usize| self.heard && table.get(*o).is_some_and(|t| t.heard() == self.number);
        self.outputs().filter(own)
    }

    /// The mixer has said that it began: its outputs are its own, but for those that a later one has.
    fn has_begun(&self, table: &mut [Output]) {
        for o in self.outputs() {
            if let Some(output) = table.get_mut(o) {
                output.began = output.began.max(self.number);
            }
        }
    }

    /// It is to go on where one was heard: its outputs are its own already.
    fn goes_on(&self, table: &mut [Output]) {
        for o in self.outputs() {
            if let Some(output) = table.get_mut(o) {
                output.goes_on = self.number;
            }
        }
    }

    /// It is removed: where it was to go on and never began, what has begun there last is heard, which may
    /// be a feed that began after this one was added.
    fn gives_back(&self, table: &mut [Output]) {
        if !self.began && self.stats.start() == FeedStart::Began {
            self.has_begun(table);
        }
        for output in table.iter_mut().filter(|t| t.goes_on == self.number) {
            output.goes_on = 0;
        }
    }

    /// Whether a later one is heard on an output of its, or was.
    fn has_lost(&self, table: &[Output]) -> bool {
        let lost = |o: usize| table.get(o).is_some_and(|t| t.heard() > self.number);
        self.outputs().any(lost)
    }

    /// Whether what it plays, where no later one is heard, is `map`.
    fn plays_now(&self, table: &[Output], map: &[Option<u16>]) -> bool {
        let lost = |o: usize| table.get(o).is_some_and(|t| t.heard() > self.number);
        let own = self.map.iter().enumerate();
        let own: Vec<_> = own.map(|(o, c)| c.filter(|_| !lost(o))).collect();
        same_map(&own, map)
    }

    /// Those that it is heard on, but nobody is to play, if somebody is to play others of them.
    fn is_off_on(&self, table: &[Output]) -> Vec<usize> {
        let heard = self.heard_on(table);
        let (on, off): (Vec<_>, Vec<_>) = heard.partition(|o| table[*o].wanted.is_some());
        if on.is_empty() {
            return Vec::new();
        }
        off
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

/// A feed of silence, which takes outputs that are switched off from what is heard there: for good, as any
/// feed does that has begun. So it is removed then, and has needed one place for a moment, however many they are.
pub(super) struct Hush {
    feed: Feed,
    writer: RingWriter,
    /// It is not to begin, as an output of it is to be played again; and whether the mixer took the question.
    asked: Option<bool>,
}

/// The local time taken for PTP's.
struct LocalTime;
impl ClockSource for LocalTime {
    fn clock(&self) -> Option<ClockModel> {
        Some(ClockModel::fixed(0, 0))
    }
    fn try_clock(&self) -> Option<Option<ClockModel>> {
        Some(self.clock())
    }
}

impl Hush {
    const MEDIA: MediaClock = MediaClock {
        sample_rate: HUSH_RATE,
        offset: 0,
    };

    /// Has `outputs` silenced, if the mixer has a place and there is memory.
    pub fn add(
        sink: &mut dyn Sink,
        table: &mut [Output],
        outputs: &BTreeSet<usize>,
        now_ns: i64,
    ) -> Option<Hush> {
        let frames = (HUSH_NS.0 + HUSH_NS.1) * i64::from(HUSH_RATE) / 1_000_000_000;
        let (mut writer, reader) = ring_of(1, frames as usize, ChannelSet::ALL).ok()?;
        Hush::fill(&mut writer, now_ns);
        let source = Source {
            session: 0,
            reader,
            clock: Arc::new(LocalTime),
            media: Hush::MEDIA,
            offset: LinkOffset::fixed(HUSH_RATE, 0),
            chosen: None,
            channels: 1,
            has: None,
            running_late: Arc::default(),
        };
        let map: Vec<_> = (0..sink.channels())
            .map(|o| outputs.contains(&o).then_some(0))
            .collect();
        let feed = source.add(sink, &map).ok()?;
        for o in feed.outputs() {
            table[o].hushes = true;
        }
        Some(Hush {
            feed,
            writer,
            asked: None,
        })
    }

    /// Silence up to a while from now.
    fn fill(writer: &mut RingWriter, now_ns: i64) {
        let at = |ns: i64| Hush::MEDIA.timestamp(Hush::MEDIA.frame(ns));
        let (from, to) = (at(now_ns - HUSH_NS.0), at(now_ns + HUSH_NS.1));
        let held = writer
            .head()
            .filter(|head| head.wrapping_sub(from) as i32 > 0);
        let from = held.unwrap_or(from);
        let frames = (to.wrapping_sub(from) as i32).max(0) as usize;
        if frames > 0 {
            writer.put(from, &vec![0.0; frames]);
        }
    }

    /// Whether it is still to begin. Once it has, its outputs are silent, and its place is given back.
    pub fn waits(&mut self, sink: &mut dyn Sink, table: &mut [Output], now_ns: i64) -> bool {
        match self.feed.stats.start() {
            FeedStart::Waiting => {
                Hush::fill(&mut self.writer, now_ns);
                let again = self.feed.outputs().any(|o| table[o].wanted.is_some());
                if again && self.asked != Some(true) {
                    self.asked = Some(sink.remove_unheard(self.feed.id));
                }
                return true;
            }
            FeedStart::Began => self.feed.has_begun(table),
            _ => {}
        }
        self.end(sink, table);
        false
    }

    pub fn end(&self, sink: &mut dyn Sink, table: &mut [Output]) {
        sink.remove(self.feed.id);
        table.iter_mut().for_each(|o| o.hushes = false);
    }
}

/// A quiet tone that a controller's Identify has sound on outputs that nothing is routed to: a pulse of 440 Hz at about
/// -30 dBFS, half a second on and half a second off, with a ramp of 10 ms at each end of a pulse. It is a feed like any
/// other, added after what plays, so that anything that is routed to an output later takes it from the tone.
pub(super) struct Tone {
    feed: Feed,
    writer: RingWriter,
    /// The outputs of the card, from 0, that it sounds on.
    pub outputs: Vec<usize>,
}

impl Tone {
    const FREQ: f64 = 440.0;
    const LEVEL: f32 = 0.03;
    /// A pulse is half a second; its ramps are 10 ms.
    const PULSE: u32 = HUSH_RATE / 2;
    const RAMP: u32 = HUSH_RATE / 100;

    /// The sample at frame `frame` of the stream's own count.
    pub fn sample(frame: u32) -> f32 {
        let (pulse, at) = (frame / Tone::PULSE, frame % Tone::PULSE);
        if pulse % 2 == 1 {
            return 0.0;
        }
        let ramp = at.min(Tone::PULSE - 1 - at).min(Tone::RAMP) as f32 / Tone::RAMP as f32;
        let phase = f64::from(frame % HUSH_RATE) / f64::from(HUSH_RATE);
        ramp * Tone::LEVEL * (phase * Tone::FREQ * std::f64::consts::TAU).sin() as f32
    }

    /// Sounds on `outputs`, if the mixer has a place and there is memory.
    pub fn add(sink: &mut dyn Sink, outputs: &[usize], now_ns: i64) -> Option<Tone> {
        let frames = (HUSH_NS.0 + HUSH_NS.1) * i64::from(HUSH_RATE) / 1_000_000_000;
        let (mut writer, reader) = ring_of(1, frames as usize, ChannelSet::ALL).ok()?;
        Tone::fill(&mut writer, now_ns);
        let source = Source {
            session: 0,
            reader,
            clock: Arc::new(LocalTime),
            media: Hush::MEDIA,
            offset: LinkOffset::fixed(HUSH_RATE, 0),
            chosen: None,
            channels: 1,
            has: None,
            running_late: Arc::default(),
        };
        let map: Vec<_> = (0..sink.channels())
            .map(|o| outputs.contains(&o).then_some(0))
            .collect();
        let feed = source.add(sink, &map).ok()?;
        Some(Tone {
            feed,
            writer,
            outputs: outputs.to_vec(),
        })
    }

    /// The tone up to a while from now.
    fn fill(writer: &mut RingWriter, now_ns: i64) {
        let at = |ns: i64| Hush::MEDIA.timestamp(Hush::MEDIA.frame(ns));
        let (from, to) = (at(now_ns - HUSH_NS.0), at(now_ns + HUSH_NS.1));
        let held = writer
            .head()
            .filter(|head| head.wrapping_sub(from) as i32 > 0);
        let from = held.unwrap_or(from);
        let frames = (to.wrapping_sub(from) as i32).max(0) as u32;
        if frames > 0 {
            let samples: Vec<f32> = (0..frames)
                .map(|f| Tone::sample(from.wrapping_add(f)))
                .collect();
            writer.put(from, &samples);
        }
    }

    /// At every pass: more of the tone.
    pub fn keep(&mut self, now_ns: i64) {
        Tone::fill(&mut self.writer, now_ns);
    }

    pub fn end(&self, sink: &mut dyn Sink) {
        sink.remove(self.feed.id);
    }
}

/// A feed that is not the newest.
pub(super) struct Earlier {
    pub feed: Feed,
    /// None: it is heard. Else it was asked back, and whether the mixer took the question.
    pub asked: Option<bool>,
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
    /// Those that are heard on some output yet, and at most [`MOST_ASKED`] asked back.
    pub earlier: Vec<Earlier>,
    /// Since when one of those is to leave an output to a stream that finds no memory beside it, and the mixer
    /// has no room for one that plays on its other outputs only.
    split: Option<i64>,
    /// Asked back and then removed, as nobody was to play their outputs, before the mixer has answered:
    /// one may have taken them from what was heard there, which has lost them then.
    removed: Vec<Feed>,
    /// Nothing is to be played here.
    silent: bool,
    /// What is asked for is not in the mixer yet: it is tried again at each report.
    pub pending: bool,
    /// Somebody chose what is asked for, so a feed that waits gives way to it. What nobody asked for
    /// (more of a map, as there is memory again) waits until that one has begun.
    pub asked: bool,
    /// Since when it has been tried, and the mixer was full.
    full: Option<i64>,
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
    /// What is heard here of what this subscription is to play.
    pub fn heard(&self) -> Option<&Feed> {
        let newest = self.feed.iter().filter(|f| f.heard);
        let earlier = self.earlier.iter().map(|e| &e.feed).filter(|f| f.heard);
        let heard = newest.chain(earlier.max_by_key(|f| f.number)).next();
        heard.filter(|_| !self.silent)
    }

    /// What is told of it: the feed that is heard, or, where none is, the one that is to be.
    pub fn shown(&self) -> Option<&Feed> {
        self.heard().or(self.feed.as_ref())
    }

    pub fn shown_mut(&mut self) -> Option<&mut Feed> {
        let number = self.shown()?.number;
        self.feeds_mut().find(|f| f.number == number)
    }

    /// Whether any feed is left, or the answer to one.
    pub fn is_left(&self) -> bool {
        self.feeds().chain(&self.removed).next().is_some()
    }

    /// Every feed that is to be in the mixer, or may be.
    pub fn feeds(&self) -> impl Iterator<Item = &Feed> {
        self.earlier.iter().map(|e| &e.feed).chain(&self.feed)
    }

    fn feeds_mut(&mut self) -> impl Iterator<Item = &mut Feed> {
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

    /// Audio frames heard here since this was last asked. Where several feeds are heard, or one waits to
    /// take over, that time counts once.
    pub fn take_frames(&mut self) -> u64 {
        self.count();
        std::mem::take(&mut self.played)
    }

    fn count(&mut self) {
        let heard = self
            .feeds_mut()
            .map(|f| f.frames() * u64::from(f.heard))
            .max();
        if !self.silent {
            self.played += heard.unwrap_or(0);
        }
    }

    /// Takes in which feeds the mixer has begun since the last look. For every subscription on the
    /// device, before anything is decided from the table.
    pub fn look(&mut self, table: &mut [Output]) {
        let new = |f: &Feed| !f.began && f.stats.start() == FeedStart::Began;
        let removed = self.removed.iter().filter(|f| new(f));
        removed.for_each(|f| f.has_begun(table));
        for earlier in self.earlier.iter_mut().filter(|e| new(&e.feed)) {
            // Asked back too late, if it was.
            earlier.asked = None;
        }
        for feed in self.feeds_mut().filter(|f| new(f)) {
            feed.began = true;
            if !std::mem::replace(&mut feed.heard, true) {
                feed.count_from_now();
                // Read, and so begun anew.
                let _ = feed.stats.take_margin_ms();
            }
            feed.has_begun(table);
        }
        self.count();
    }

    /// Takes in which feeds the mixer has let go of. Whether one has gone, and its channels and its
    /// session may.
    pub fn settle(&mut self, sink: &mut dyn Sink, table: &mut [Output], now_ns: i64) -> bool {
        let had = self.feeds().count() + self.fading.len();
        self.removed.retain(|f| {
            let start = f.stats.start();
            if start == FeedStart::Began {
                f.has_begun(table);
            }
            start == FeedStart::Waiting
        });
        for earlier in &mut self.earlier {
            if earlier.asked == Some(false) {
                earlier.asked = Some(sink.remove_unheard(earlier.feed.id));
            }
        }
        let never = |f: &Feed| !f.began && f.stats.start() == FeedStart::Never;
        let gone = self.feeds().filter(|f| never(f));
        gone.for_each(|f| f.gives_back(table));
        self.earlier.retain(|e| !never(&e.feed));
        if self.feed.as_ref().is_some_and(never) {
            // Not asked back: its mixer refused it, or is gone.
            self.feed = None;
            self.pending = !self.silent;
        }
        self.fading
            .retain(|f| f.stats.strong_count() > 0 && now_ns.saturating_sub(f.since_ns) < FADES_NS);
        had != self.feeds().count() + self.fading.len()
    }

    /// Lets go of the earlier feeds, as far as they are not heard any more or are not to be: an output that
    /// nobody is to play is silent at once, and the others of the feed go on by a new one, which begins in
    /// the block in which the old one fades. `map`: what this subscription is to play. Whether one has gone.
    pub fn trim(
        &mut self,
        sink: &mut dyn Sink,
        table: &mut [Output],
        map: &[Option<u16>],
        sessions: &Sessions,
        now_ns: i64,
    ) -> bool {
        let had = self.earlier.len();
        let split = self.split.take();
        for mut earlier in std::mem::take(&mut self.earlier) {
            let feed = &mut earlier.feed;
            if earlier.asked.is_some() {
                self.earlier.push(earlier);
                continue;
            }
            let others = !sessions.quiet.contains(&feed.source.session);
            let wanted = |o: &usize| {
                let by = &table[*o];
                map.get(*o).is_some_and(Option::is_some)
                    || others && by.wanted.is_some() && !by.no_room
            };
            let heard: Vec<usize> = feed.heard_on(table).collect();
            let stay: BTreeSet<usize> = heard.iter().copied().filter(wanted).collect();
            if heard.is_empty() {
                feed.gives_back(table);
                sink.remove(feed.id);
                continue;
            }
            if stay.is_empty() {
                feed.gives_back(table);
                self.fade(sink, earlier.feed, now_ns);
                continue;
            }
            let hushes = |o: &usize| stay.contains(o) || table[*o].hushes;
            if !heard.iter().all(hushes) {
                let keeps = feed.map.iter().enumerate();
                let keeps: Vec<_> = keeps
                    .map(|(o, c)| c.filter(|c| stay.contains(&o) && sessions.has(feed, *c)))
                    .collect();
                if !plays(&keeps) {
                    feed.gives_back(table);
                    self.fade(sink, earlier.feed, now_ns);
                    continue;
                }
                // Without room it is tried again, or silence takes its place there ([`Hush`]).
                match feed.source.add(sink, &keeps) {
                    Ok(mut kept) => {
                        kept.heard = true;
                        feed.gives_back(table);
                        kept.goes_on(table);
                        let old = std::mem::replace(feed, kept);
                        self.fade(sink, old, now_ns);
                    }
                    Err(AddError::Full) if heard.iter().any(|o| table[*o].no_room) => {
                        self.split = split.or(Some(now_ns));
                    }
                    Err(_) => {}
                }
            }
            self.earlier.push(earlier);
        }
        had != self.earlier.len()
    }

    /// Whether what is asked for has waited for room in the mixer for as long as room may come by itself.
    pub fn waits_for_room(&self, now_ns: i64) -> bool {
        let long = |since: i64| now_ns.saturating_sub(since) >= ROOM_NS;
        self.pending && self.full.is_some_and(long)
    }

    /// The outputs that nobody is to play, of each feed that is heard on others too: those take a place more.
    pub fn off(&self, table: &[Output]) -> Vec<Vec<usize>> {
        let heard = self.feeds().filter(|f| f.heard);
        let off = heard.map(|f| f.is_off_on(table));
        off.filter(|off| !off.is_empty()).collect()
    }

    /// Whether a feed that is to leave an output has waited as long for the room it takes.
    pub fn split_waits(&self, now_ns: i64) -> bool {
        let long = |since: i64| now_ns.saturating_sub(since) >= ROOM_NS;
        self.split.is_some_and(long)
    }

    /// Whether the newest waits in the mixer for the stream of session `number`.
    pub fn waits_for(&self, number: u64) -> bool {
        let waits = |f: &Feed| !f.heard && f.source.session == number;
        self.feed.as_ref().is_some_and(waits)
    }

    /// The newest, which waits, gives its place back until there is room.
    pub fn gives_back_place(&mut self, sink: &mut dyn Sink) {
        self.take_back(sink);
        self.pending = !self.silent;
    }

    /// How many places its feeds hold in the mixer, but for those that are asked back.
    pub fn places(&self) -> usize {
        let earlier = self.earlier.iter().filter(|e| e.asked.is_none());
        earlier.count() + usize::from(self.feed.is_some())
    }

    /// The feeds before the newest that are heard.
    pub fn old_ones(&self) -> impl Iterator<Item = &Feed> {
        let heard = self.earlier.iter().filter(|e| e.asked.is_none());
        heard.map(|e| &e.feed).filter(|f| f.heard)
    }

    /// The earlier feed of this number gives its place in the mixer to another. Whether it was here.
    pub fn gives_way(
        &mut self,
        number: u64,
        sink: &mut dyn Sink,
        table: &mut [Output],
        now_ns: i64,
    ) -> bool {
        let at = self.earlier.iter().position(|e| e.feed.number == number);
        let Some(at) = at else {
            return false;
        };
        self.count();
        let feed = self.earlier.remove(at).feed;
        feed.gives_back(table);
        self.fade(sink, feed, now_ns);
        true
    }

    /// Has `map` of `source` played here, whatever is heard or waits now: once more with the same it
    /// does nothing, or goes on with what could not be done. `others_first`: another subscription is
    /// silent until the mixer has room for it. An error: the device refuses it.
    pub fn drive(
        &mut self,
        sink: &mut dyn Sink,
        table: &mut [Output],
        source: &Source,
        map: &[Option<u16>],
        others_first: bool,
        now_ns: i64,
    ) -> Result<Driven, AddError> {
        self.count();
        self.silent = false;
        let driven = self.driven(sink, table, source, map, others_first, now_ns);
        if matches!(driven, Ok(Driven::Waits)) {
            self.pending = true;
        } else {
            (self.pending, self.asked, self.full) = (false, false, None);
        }
        driven
    }

    fn driven(
        &mut self,
        sink: &mut dyn Sink,
        table: &mut [Output],
        source: &Source,
        map: &[Option<u16>],
        others_first: bool,
        now_ns: i64,
    ) -> Result<Driven, AddError> {
        let own = |f: &Feed| f.source.session == source.session;
        // Another delay is a feed of its own, which begins in the block in which this one fades.
        let as_chosen = |f: &Feed| own(f) && f.source.chosen == source.chosen;
        let same = |f: &Feed| as_chosen(f) && same_map(&f.map, map);
        // Where only outputs that it has lost are not to be played any more, it need not be added anew: that
        // gives the memory of their channels back, once there is room to spare.
        let full = sink.feeds() + 1 >= MAX_FEEDS;
        let enough = |f: &Feed, table: &[Output]| {
            same(f) && !f.has_lost(table) || full && as_chosen(f) && f.plays_now(table, map)
        };
        if self.feed.as_ref().is_some_and(|f| enough(f, table)) {
            return Ok(Driven::Same);
        }
        let lost = self.feed.as_ref().is_some_and(|f| f.has_lost(table));
        self.asked |= lost;
        // An output that nobody is to play is silent whoever comes first: that takes no room.
        let stays = |f: &Feed| {
            let mut heard = f.heard_on(table);
            !f.heard
                || heard
                    .any(|o| map.get(o).is_some_and(Option::is_some) || table[o].wanted.is_some())
        };
        if let Some(feed) = self.feed.take_if(|f| !stays(f)) {
            feed.gives_back(table);
            self.fade(sink, feed, now_ns);
        }
        if others_first && self.feeds().any(own) {
            // Nor does one that waits begin where it is not to play any more.
            let off = |o: usize| map.get(o).is_none_or(Option::is_none);
            if self
                .feed
                .as_ref()
                .is_some_and(|f| !f.heard && f.outputs().any(off))
            {
                self.take_back(sink);
            }
            return Ok(Driven::Waits);
        }
        let waits = self.feed.as_ref().is_some_and(|f| !f.heard);
        let asked = self.earlier.iter().filter(|e| e.asked.is_some()).count();
        if waits && !self.asked || asked + usize::from(waits) > MOST_ASKED {
            return Ok(Driven::Waits);
        }
        self.take_back(sink);
        // Before the new one is added, as what goes on in the place of one of these would else take the
        // outputs from it.
        let newest = self.feeds().map(|f| f.number).max();
        let sessions = Sessions {
            newest: source.has.map(|has| (source.session, has)),
            ..Sessions::default()
        };
        self.trim(sink, table, map, &sessions, now_ns);
        let back = |e: &Earlier| e.asked.is_none() && enough(&e.feed, table);
        if let Some(at) = self.earlier.iter().position(back) {
            // What is heard is asked for again: only what was to come after it is taken back.
            let feed = self.earlier.swap_remove(at).feed;
            let new = Some(feed.number) > newest;
            self.feed = Some(feed);
            return Ok(if new { Driven::Added } else { Driven::Same });
        }
        if self.earlier.iter().any(|e| e.asked == Some(false)) {
            return Ok(Driven::Waits);
        }
        match source.add(sink, map) {
            Ok(feed) => {
                self.feed = Some(feed);
                Ok(Driven::Added)
            }
            Err(e) => self.no_room(e, now_ns),
        }
    }

    /// The newest feed is not to be the newest any more.
    fn take_back(&mut self, sink: &mut dyn Sink) {
        if let Some(feed) = self.feed.take() {
            let asked = (!feed.heard).then(|| sink.remove_unheard(feed.id));
            self.earlier.push(Earlier { feed, asked });
        }
    }

    fn no_room(&mut self, why: AddError, now_ns: i64) -> Result<Driven, AddError> {
        match why {
            AddError::Busy => {}
            // It holds this until what waits there has come, which may take however long.
            AddError::Full => {
                if self.full.is_none() {
                    self.full = Some(now_ns);
                    self.mixer_full += 1;
                }
            }
            e => return Err(e),
        }
        Ok(Driven::Waits)
    }

    /// Removes one that is heard.
    fn fade(&mut self, sink: &mut dyn Sink, feed: Feed, now_ns: i64) {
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
    pub fn silence(&mut self, sink: &mut dyn Sink, table: &mut [Output], now_ns: i64) {
        self.count();
        self.silent = true;
        self.take_back(sink);
        // One asked back may have begun, and then it is what is heard there.
        let wanted = |o: usize| table.get(o).is_some_and(|t| t.wanted.is_some());
        let given = |f: &Feed| f.outputs().any(wanted);
        let goes = |e: &mut Earlier| e.asked.is_some() && !given(&e.feed);
        for gone in self.earlier.extract_if(.., goes) {
            sink.remove(gone.feed.id);
            self.removed.push(gone.feed);
        }
        self.trim(sink, table, &[], &Sessions::default(), now_ns);
        self.idle();
    }

    fn idle(&mut self) {
        (self.pending, self.asked, self.full) = (false, false, None);
    }

    /// Everything goes at once, whoever is to play the outputs.
    pub fn end(&mut self, sink: &mut dyn Sink, table: &mut [Output], now_ns: i64) {
        self.count();
        let newest = self.feed.take();
        let earlier = std::mem::take(&mut self.earlier);
        self.split = None;
        for feed in earlier.into_iter().map(|e| e.feed).chain(newest) {
            feed.gives_back(table);
            match feed.heard {
                true => self.fade(sink, feed, now_ns),
                false => sink.remove(feed.id),
            }
        }
        self.idle();
    }

    /// The device has gone, and every feed with it.
    pub fn lost(&mut self) {
        self.count();
        self.split = None;
        self.feed = None;
        self.earlier.clear();
        self.removed.clear();
        self.fading.clear();
        self.refused = None;
        self.idle();
    }
}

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

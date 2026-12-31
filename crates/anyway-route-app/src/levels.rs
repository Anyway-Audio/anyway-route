// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

//! The levels at the matrix's rows and columns, as the routing page has them
//! (docs/design/live-levels.md): at a send's channel what it sends, at a receive's what comes in
//! for it, and at the phone's two ears what it plays itself.
//!
//! An engine measures only for who is subscribed. So the shell says which rows and columns are
//! on the screen ([`Levels::show`]), and only the engines of those are followed, each by the list
//! it is needed for; with none on the screen, or the app not in front ([`Levels::front`]),
//! nothing is subscribed to. What a device does not say (a Dante device, an older engine) is
//! not measured, never silent.
//!
//! The levels are no part of the screens' snapshot: a change of them draws no matrix. The shell
//! is told at most ten times a second, and only of the marks that look different.
//!
//! **What it costs**, for each engine and list: one notification each 100 ms however many
//! channels, 16 bytes a channel, one packet up to about 85 channels. See `levels_cost` in
//! tests/control.rs.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use anyway_control_client::generated::calls::oca_block;
use anyway_control_client::model::OcaActionObjectSearchResultFlags as Give;
use anyway_control_client::{Caller, Error};
use anyway_control_face::numbers::roles;
use anyway_route_core::levels::{Level, Presence, PERIOD_MS};
use tokio::sync::Notify;

use crate::control::{Control, Metered};
use crate::line::{Link, OBSERVATION};

/// The least time between two tellings of the shell.
pub const GAP: Duration = Duration::from_millis(PERIOD_MS);
/// How long a level stands with no word from the engine: ten of its periods.
pub const STALE: Duration = Duration::from_secs(1);
/// How long a clip is shown.
pub const CLIP_HOLD: Duration = Duration::from_secs(2);
/// How long after an engine left the question for its lists unanswered it is asked again.
const ASK_AGAIN: Duration = Duration::from_secs(10);
/// The root block.
const ROOT: u32 = 100;

/// What the mark of a row or column looks like: the states differ in shape, not only in colour.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LevelState {
    /// Nothing is known of it: a dotted line. Never drawn as silence.
    NotMeasured,
    /// An empty frame.
    Silent,
    /// A bar in the frame, `bar` twelfths of it long.
    Signal,
    /// The bar full, with a mark at its end.
    Clip,
}

/// One row's or column's mark.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LevelMark {
    /// The matrix's key of the row or column, as `show_levels` was given it.
    pub key: String,
    pub state: LevelState,
    /// The bar's length in twelfths: 0 with no signal, 12 with a clip.
    pub bar: u8,
}

fn mark(key: &str, is: Presence) -> LevelMark {
    let (state, bar) = match is {
        Presence::NotMeasured => (LevelState::NotMeasured, 0),
        Presence::Silent => (LevelState::Silent, 0),
        Presence::Signal(n) => (LevelState::Signal, n),
        Presence::Clip => (LevelState::Clip, anyway_route_core::levels::BAR_STEPS),
    };
    LevelMark {
        key: key.to_string(),
        state,
        bar,
    }
}

/// A channel's level as it was said last.
#[derive(Clone, Copy)]
struct Held {
    peak: f64,
    rms: f64,
    at: Instant,
    clip_until: Option<Instant>,
}

impl Held {
    /// The next reading of a channel that `was` held.
    fn next(was: Option<Held>, peak: f64, rms: f64, at: Instant) -> Held {
        let clip_until = match Presence::of(peak) {
            Presence::Clip => Some(at + CLIP_HOLD),
            _ => was.and_then(|h| h.clip_until),
        };
        Held {
            peak,
            rms,
            at,
            clip_until,
        }
    }

    fn is(&self, now: Instant) -> Presence {
        if now > self.at + STALE {
            return Presence::NotMeasured;
        }
        match Presence::of(self.peak) {
            Presence::NotMeasured => Presence::NotMeasured,
            _ if self.clip_until.is_some_and(|until| now < until) => Presence::Clip,
            is => is,
        }
    }
}

/// The channels of one list, by position.
#[derive(Default)]
struct Channels {
    keys: Vec<String>,
    held: Vec<Option<Held>>,
}

impl Channels {
    /// The same channels under the keys they have now: one that moved takes its level along.
    fn name(&mut self, keys: Vec<String>) {
        if keys == self.keys {
            return;
        }
        let mut old: BTreeMap<String, Option<Held>> =
            self.keys.drain(..).zip(self.held.drain(..)).collect();
        self.held = keys.iter().map(|k| old.remove(k).flatten()).collect();
        self.keys = keys;
    }

    /// Takes a reading made in the order these keys are in. One of another length says nothing
    /// of any channel.
    fn take(&mut self, reading: &[f64], at: Instant) {
        let (pairs, rest) = reading.as_chunks::<2>();
        if pairs.len() != self.keys.len() || !rest.is_empty() {
            self.held.fill(None);
            return;
        }
        for (held, [peak, rms]) in self.held.iter_mut().zip(pairs) {
            *held = Some(Held::next(*held, *peak, *rms, at));
        }
    }
}

/// Which of an engine's lists.
const SENDS: usize = 0;
const RECEIVES: usize = 1;
const ROLES: [&str; 2] = [roles::SEND_LEVELS, roles::RECEIVE_LEVELS];

/// How far a subscription is.
enum Sub {
    /// The list is looked for, or subscribed to.
    Asking,
    On(u32),
    /// The engine has no such list, or refused it: not asked again on this connection.
    None,
    /// It left it without an answer, then.
    Unanswered(Instant),
}

/// One list of one engine, followed; dropped, it is let go of.
struct Following {
    sub: Arc<Mutex<Sub>>,
    task: tokio::task::JoinHandle<()>,
}

impl Following {
    fn start(link: &Link, list: usize) -> Following {
        let sub = Arc::new(Mutex::new(Sub::Asking));
        let (to, its) = (link.clone(), sub.clone());
        let task = tokio::spawn(async move {
            let end = match find(&to, ROLES[list]).await {
                Ok(Some(ono)) => {
                    let _kept = to.keep_list(ono);
                    match to.subscribe(ono, OBSERVATION).await {
                        Ok(mut heard) => {
                            *held(&its) = Sub::On(ono);
                            // What it says is read where it comes in (`line::Lists`).
                            while heard.next().await.is_some() {}
                            Sub::None
                        }
                        Err(e) => gave_up(&e),
                    }
                }
                Ok(None) => Sub::None,
                Err(e) => gave_up(&e),
            };
            *held(&its) = end;
        });
        Following { sub, task }
    }

    fn on(&self) -> Option<u32> {
        match *held(&self.sub) {
            Sub::On(ono) => Some(ono),
            _ => None,
        }
    }

    fn again(&self, now: Instant) -> bool {
        matches!(*held(&self.sub), Sub::Unanswered(at) if now > at + ASK_AGAIN)
    }
}

/// Whether `e` says nothing of the engine: it did not answer, or was not even asked, as too much
/// waits to be sent to it.
fn unasked(e: &Error) -> bool {
    matches!(
        e,
        Error::Timeout | Error::Closed(_) | Error::TaskEnded | Error::Busy | Error::OutputFull
    )
}

fn gave_up(e: &Error) -> Sub {
    match e {
        e if unasked(e) => Sub::Unanswered(Instant::now()),
        _ => Sub::None,
    }
}

impl Drop for Following {
    fn drop(&mut self) {
        // The subscription is the task's: it goes with it, and the engine is told so.
        self.task.abort();
    }
}

/// The engine's list of the role `role` in its block of meters; None: it has none.
async fn find(link: &Link, role: &str) -> Result<Option<u32>, Error> {
    let path = vec![roles::METERS.to_string(), role.to_string()];
    let ask = oca_block::find_action_objects_by_role_path(ROOT, path, Give::ONo);
    match link.call(ask).await {
        Ok(found) => Ok(found.first().map(|o| o.identification.o_no)),
        Err(e) if unasked(&e) => Err(e),
        // An engine from before the levels.
        Err(_) => Ok(None),
    }
}

/// One engine's part.
struct Feed {
    version: u64,
    conn: Link,
    lists: [Option<Following>; 2],
    channels: [Channels; 2],
}

/// The phone's own levels: what each ear plays, None where it plays nothing. Asked each period
/// while an ear is on the screen, with `true`, and once with `false` when none is any more.
pub type OwnLevels = Arc<dyn Fn(bool) -> [Option<Level>; 2] + Send + Sync>;

/// Told of the marks that look different now: from a thread of the core's, never more than one
/// call at a time, at most every [`GAP`].
pub type TellLevels = Arc<dyn Fn(Vec<LevelMark>) + Send + Sync>;

#[derive(Default)]
struct State {
    /// The rows and columns on the screen.
    shown: Arc<BTreeSet<String>>,
    /// The app is not in front.
    behind: bool,
    tell: Option<TellLevels>,
    /// What the shell was told of each on the screen; not measured where there is none.
    told: BTreeMap<String, Presence>,
    /// The levels behind it.
    levels: BTreeMap<String, (f64, f64)>,
    /// How many lists are subscribed to.
    followed: usize,
}

struct Shared {
    state: Mutex<State>,
    turned: Notify,
}

fn held<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

/// The levels of what is on the screen.
pub struct Levels {
    shared: Arc<Shared>,
    task: tokio::task::JoinHandle<()>,
}

impl Drop for Levels {
    fn drop(&mut self) {
        self.task.abort();
    }
}

impl Levels {
    /// Of the engines `control` mirrors, and with `own` for the phone's ears. Nothing is
    /// followed until [`Levels::show`].
    pub fn start(control: Control, own: Option<OwnLevels>) -> Levels {
        let shared = Arc::new(Shared {
            state: Mutex::default(),
            turned: Notify::new(),
        });
        let runtime = control.runtime().clone();
        let task = runtime.spawn(run(control, own, shared.clone()));
        Levels { shared, task }
    }

    /// Who is told from now on.
    pub fn tell(&self, tell: Option<TellLevels>) {
        held(&self.shared.state).tell = tell;
    }

    /// The rows and columns whose marks are on the screen now, by the matrix's keys: only those
    /// drawn, not all there are. None while no matrix is shown or a sheet covers it. One that
    /// comes onto the screen is not measured until the shell is told of it, within a tenth of a second when its
    /// engine is followed already.
    pub fn show(&self, keys: impl IntoIterator<Item = String>) {
        let keys: BTreeSet<String> = keys.into_iter().collect();
        let mut state = held(&self.shared.state);
        if *state.shown == keys {
            return;
        }
        state.told.retain(|k, _| keys.contains(k));
        state.levels.retain(|k, _| keys.contains(k));
        state.shown = Arc::new(keys);
        drop(state);
        self.shared.turned.notify_one();
    }

    /// The app is in front, or not any more: then nothing is followed, whatever is shown.
    pub fn front(&self, front: bool) {
        held(&self.shared.state).behind = !front;
        self.shared.turned.notify_one();
    }

    /// The mark of each row and column on the screen, as the shell was told them last.
    pub fn now(&self) -> Vec<LevelMark> {
        let state = held(&self.shared.state);
        let of = |k: &String| state.told.get(k).copied().unwrap_or(Presence::NotMeasured);
        state.shown.iter().map(|k| mark(k, of(k))).collect()
    }

    /// The level of a row or column on the screen in words, for a screen reader: "-18 dBFS
    /// peak, -24 RMS", "silent", "not measured".
    pub fn words(&self, key: &str) -> String {
        let state = held(&self.shared.state);
        let (peak, rms) = state
            .levels
            .get(key)
            .copied()
            .unwrap_or((f64::NAN, f64::NAN));
        anyway_route_core::levels::words(peak, rms)
    }

    /// How many lists of levels are subscribed to, on all engines.
    pub fn followed(&self) -> usize {
        held(&self.shared.state).followed
    }
}

async fn run(control: Control, own: Option<OwnLevels>, shared: Arc<Shared>) {
    let mut feeds: BTreeMap<String, Feed> = BTreeMap::new();
    let mut ears = Channels::default();
    let mut listening = false;
    let mut next = Instant::now();
    loop {
        let shown = {
            let state = held(&shared.state);
            (!state.behind).then(|| state.shown.clone())
        };
        let shown = shown.unwrap_or_default();
        if shown.is_empty() {
            // Each drop tells its engine.
            feeds.clear();
            ears = Channels::default();
            if std::mem::take(&mut listening) {
                let _ = own.as_ref().map(|own| own(false));
            }
            let (tell, gone) = {
                let mut state = held(&shared.state);
                state.levels.clear();
                state.followed = 0;
                // Behind, with marks on the screen: what is seen there next is not of now.
                let told = std::mem::take(&mut state.told).into_iter();
                let gone = told.filter(|(_, is)| *is != Presence::NotMeasured);
                let gone: Vec<_> = gone.map(|(k, _)| mark(&k, Presence::NotMeasured)).collect();
                (state.tell.clone(), gone)
            };
            told(tell, gone).await;
            shared.turned.notified().await;
            continue;
        }
        let known = feeds
            .iter()
            .map(|(id, f)| (id.clone(), f.version))
            .collect();
        let owners = follow(&mut feeds, control.metered(&known), &shown);
        let now = Instant::now();
        if let Some(own) = &own {
            let keys = own_keys();
            if keys.iter().any(|k| shown.contains(k)) {
                listening = true;
                let level = own(true)
                    .map(|l| l.map_or([f64::NAN; 2], |l| [l.peak_db.into(), l.rms_db.into()]));
                ears.name(keys.to_vec());
                ears.take(level.as_flattened(), now);
            } else if std::mem::take(&mut listening) {
                let _ = own(false);
            }
        }
        if now >= next {
            next = now + GAP;
            let at = |key: &String| -> Option<Held> {
                if let Some(i) = ears.keys.iter().position(|k| k == key) {
                    return ears.held[i];
                }
                let (id, list, i) = owners.get(key)?;
                feeds.get(id)?.channels[*list].held[*i]
            };
            let (tell, changed) = {
                let mut state = held(&shared.state);
                let state = &mut *state;
                let lists = feeds.values().flat_map(|f| f.lists.iter().flatten());
                state.followed = lists.filter(|l| l.on().is_some()).count();
                let mut changed = Vec::new();
                // What is on the screen by now: a key that left meanwhile is not told.
                for key in state.shown.iter() {
                    let level = at(key);
                    let is = level.map_or(Presence::NotMeasured, |h| h.is(now));
                    match level.filter(|_| is != Presence::NotMeasured) {
                        Some(h) => state.levels.insert(key.clone(), (h.peak, h.rms)),
                        None => state.levels.remove(key),
                    };
                    let was = state.told.insert(key.clone(), is);
                    if was.unwrap_or(Presence::NotMeasured) != is {
                        changed.push(mark(key, is));
                    }
                }
                (state.tell.clone(), changed)
            };
            told(tell, changed).await;
        }
        tokio::select! {
            _ = tokio::time::sleep_until(next.into()) => {}
            _ = shared.turned.notified() => {}
        }
    }
}

/// Tells the shell on a thread where it may take its time and ask the core back.
async fn told(tell: Option<TellLevels>, marks: Vec<LevelMark>) {
    if let (Some(tell), false) = (tell, marks.is_empty()) {
        let _ = tokio::task::spawn_blocking(move || tell(marks)).await;
    }
}

/// The columns of the phone's ears.
fn own_keys() -> [String; 2] {
    use anyway_route_core::view::matrix::{col_key, LISTEN_DEVICE};
    [1, 2].map(|output| col_key(LISTEN_DEVICE, output))
}

/// Follows the lists that `shown` needs of the engines `metered`, and no other, and takes what
/// they said. By key on the screen: the engine, the list and the channel it is.
fn follow(
    feeds: &mut BTreeMap<String, Feed>,
    metered: Vec<Metered>,
    shown: &BTreeSet<String>,
) -> BTreeMap<String, (String, usize, usize)> {
    let now = Instant::now();
    let mut owners = BTreeMap::new();
    feeds.retain(|id, _| metered.iter().any(|m| m.id == *id));
    for m in metered {
        let feed = feeds.entry(m.id.clone()).or_insert_with(|| Feed {
            version: 0,
            conn: m.link.clone(),
            lists: [None, None],
            channels: Default::default(),
        });
        if !feed.conn.is(&m.link) {
            // Another connection: the lists are asked for anew.
            (feed.conn, feed.lists) = (m.link.clone(), [None, None]);
        }
        feed.version = m.version;
        if let Some(keys) = m.keys {
            for (channels, keys) in feed.channels.iter_mut().zip(keys) {
                channels.name(keys);
            }
        }
        for list in [SENDS, RECEIVES] {
            let channels = &mut feed.channels[list];
            let mut needed = false;
            for (i, key) in channels.keys.iter().enumerate() {
                // Two that say one stream: the first in the list, as its row is drawn.
                if shown.contains(key) && !owners.contains_key(key) {
                    owners.insert(key.clone(), (m.id.clone(), list, i));
                    needed = true;
                }
            }
            let its = &mut feed.lists[list];
            if !needed {
                *its = None;
                channels.held.fill(None);
                continue;
            }
            if its.as_ref().is_none_or(|f| f.again(now)) {
                *its = Some(Following::start(&m.link, list));
            }
            let Some(ono) = its.as_ref().and_then(Following::on) else {
                continue;
            };
            for (order, reading) in m.link.take_list(ono) {
                // Said after a change of the endpoints that is not read yet: whose each level
                // is cannot be told.
                if m.order == Some(order) {
                    channels.take(&reading, now);
                }
            }
        }
    }
    owners
}

#[cfg(test)]
mod tests {
    use super::*;

    fn keys(k: &[&str]) -> Vec<String> {
        k.iter().map(|k| k.to_string()).collect()
    }

    #[test]
    fn a_level_ages_and_a_clip_is_held() {
        let t = Instant::now();
        let s = Duration::from_secs(1);
        let clip = Held::next(None, 0.0, -3.0, t);
        assert_eq!(clip.is(t), Presence::Clip);
        // Told on, lower: still a clip for two seconds, then what it is.
        let next = Held::next(Some(clip), -30.0, -33.0, t + s);
        assert_eq!(next.is(t + s), Presence::Clip);
        let next = Held::next(Some(next), -30.0, -33.0, t + 2 * s);
        assert_eq!(next.is(t + 2 * s), Presence::Signal(7));
        // Nothing heard for more than a second: not measured, neither held nor silent.
        assert_eq!(next.is(t + 3 * s), Presence::Signal(7));
        let later = t + 3 * s + Duration::from_millis(1);
        assert_eq!(next.is(later), Presence::NotMeasured);
        // Said to be not measured: at once, whatever clipped before.
        let none = Held::next(Some(clip), f64::NAN, f64::NAN, t);
        assert_eq!(none.is(t), Presence::NotMeasured);
    }

    #[test]
    fn a_channel_that_moves_takes_its_level_along_and_a_list_that_does_not_fit_says_nothing() {
        let t = Instant::now();
        let mut c = Channels::default();
        c.name(keys(&["a", "b"]));
        c.take(&[-10.0, -13.0, -100.0, -100.0], t);
        c.name(keys(&["b", "c", "a"]));
        let is = |c: &Channels| -> Vec<Presence> {
            let of = |h: &Option<Held>| h.map_or(Presence::NotMeasured, |h| h.is(t));
            c.held.iter().map(of).collect()
        };
        assert_eq!(
            is(&c),
            [
                Presence::Silent,
                Presence::NotMeasured,
                Presence::Signal(11)
            ]
        );
        c.take(&[-10.0, -13.0], t);
        assert_eq!(is(&c), [Presence::NotMeasured; 3]);
    }
}

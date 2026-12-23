// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

//! Dropouts and receive counts: from what each subscription's session and player report, pass
//! by pass, what counts as a dropout, when a history line is due, and the counts kept since the
//! subscription last began receiving and since the engine started. Pure: no I/O, no threads, no
//! clock but the `now_ms` (and the `unix_ms` lines are dated by) each call is given.
//!
//! The rule (provisional, the project manager's ruling of 2026-12-13; docs/aes70.md):
//!
//! - **A dropout** is a gap, while the subscription is receiving, in which audio was not played
//!   for at least [`DROPOUT_MS`]: frames the player needed that had not arrived, or packets that
//!   never came (lost) or came too late to be kept, which the player plays as faded silence.
//!   Shorter gaps, and losses the playout covered (a packet that came after a later one, in
//!   time), are counted in the loss counts but are not dropouts.
//! - **A gap** is a run of samples (engine passes) each showing silence; it ends at the first
//!   that shows none, or when the subscription stops receiving (it went missing, say),
//!   whichever comes first; a sample in which no block was played neither ends nor extends it.
//!   Its length is the larger of (1) the time the player played past the newest frame: its
//!   count of frames read before they came, no more than its deepest margin less the
//!   resampler's reach, nor than the time from the sample before the gap to the last that
//!   showed it; and (2) the audio of the packets lost or too late, if it fits what the gap
//!   could hold: as long as packets can have stopped, when the count received stopped rising
//!   for a sample or more; or the time from the sample before it to the one that ended it,
//!   plus the longest time between its samples, plus the link offset if (1) is a dropout's
//!   worth (lost frames are played as silence an offset after they were due, after the
//!   samples saw the gap end). A loss that does not fit is not said as loss, and (1) or the
//!   least time packets were seen to have stopped counts instead: within
//!   [`JUMP_MARGIN_MS`] of fitting the line says the packets were not received, beyond it that
//!   the sender restarted (its packet numbers jumped). A restart Paradiso told apart from loss
//!   during the gap (`Sample::restarts`) adds that the sender restarted; a resync adds a note. Its start is the first such
//!   sample less the silence it showed. Two gaps less than a pass apart are one.
//! - **One history line** says a dropout when it ends; at most one per subscription every
//!   [`LINE_EVERY_MS`]: those ending sooner are counted and folded, with their total length,
//!   into the next line said for it (the next dropout line, or its final counts).
//! - **Final counts** are said in one line when a subscription stops receiving (since it began;
//!   at most one such line every [`LINE_EVERY_MS`], the rest counted into the next, but a
//!   removal is always said, and a stop held back is said by [`Dropouts::tick`] once the time
//!   is up if the subscription has not received since), when one is removed while not receiving (since the engine
//!   started, if it counted anything) and, for each subscription, when the engine stops (since
//!   the engine started).
//!
//! - **Arriving and not played**: while a subscription receives, packets of it arrive, and
//!   nothing of them is played for [`UNPLAYED_MS`] (no block was finished, or each was silence
//!   read before its audio came), a line says so while it lasts, and another when it ends; of
//!   several at once, one for all. It goes by packets and blocks, never by how loud they are: a
//!   sender of silence is played. One just begun has [`FIRST_MS`]. At most one such line for a
//!   subscription every [`LINE_EVERY_MS`]. It counts as a dropout.
//!
//! Counts outlive the sessions and feeds they come from: a sample from a new session (or feed)
//! counts from zero, and what the old one had counted is kept.

use std::collections::{BTreeMap, BTreeSet};

use crate::history::rfc3339;
use crate::resolve::Fine;

/// Audio not played for this long, while receiving, is a dropout.
pub const DROPOUT_MS: u64 = 20;
/// At most one dropout line per subscription this often.
pub const LINE_EVERY_MS: u64 = 10_000;
/// Packets arrived and nothing of them played for this long is said while it lasts.
pub const UNPLAYED_MS: u64 = 2_000;
/// The same for a subscription of which nothing was played yet since it began receiving.
pub const FIRST_MS: u64 = 5_000;
/// One that is to be said takes with it those that would be this much later: what befalls all
/// at once does not reach each in the same pass.
const TOGETHER_MS: u64 = 500;
/// Packets have come if one did this lately.
const LATELY_MS: u64 = 1_000;
/// Loss beyond what the gap could hold by this much more is a jump of the sequence numbers,
/// not loss: calling a real outage a restart is the worse error, so the margin is wide.
pub const JUMP_MARGIN_MS: f64 = 1_000.0;

/// What one subscription's session and player have counted, as they report it: each count runs
/// from zero for its session (or feed), and may go down where Paradiso's does (lost, when a
/// packet turns up late).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Sample {
    /// Which session the next four counts are of: a new number is a new session. 0 = none.
    pub session: u64,
    /// Packets taken.
    pub packets: u64,
    /// Sequence numbers that never arrived (less those that turned up late).
    pub lost: u64,
    /// Packets that came too late to be kept.
    pub late: u64,
    /// Packets that came after a later one.
    pub reordered: u64,
    /// Packets whose sequence number had already arrived (Paradiso looks back 1,024).
    pub duplicates: u64,
    /// Times the sender restarted, as Paradiso tells them apart from loss (a new SSRC, a new
    /// sequence base, a timestamp jump, or a reset).
    pub restarts: u64,
    /// Which feed the next two counts (and the margin) are of: a new number is a new feed.
    /// 0 = none.
    pub feed: u64,
    /// Times the player jumped its read position.
    pub resyncs: u64,
    /// Frames the player asked for that had not arrived (its reads overlap by its reach).
    pub underrun_frames: u64,
    /// The tightest margin since the last sample, in ms, between the newest frame received and
    /// the furthest one a block needed; negative = late. None = no block played.
    pub margin_ms: Option<f64>,
    /// How far past the frame it plays the player reads (its resampler's reach), in frames:
    /// a margin within it is not silence played.
    pub reach_frames: u32,
    pub rate: u32,
    /// Frames per packet.
    pub packet_frames: u32,
    /// The link offset the player plays at, in ms: how long after their packets were due lost
    /// frames are played as silence. None = not known yet.
    pub offset_ms: Option<f64>,
}

/// Counts over one span.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Counts {
    pub received: u64,
    pub lost: u64,
    pub late: u64,
    pub reordered: u64,
    /// Packets that arrived twice.
    pub duplicates: u64,
    pub resyncs: u64,
    pub dropouts: u64,
    /// Their total length.
    pub dropout_ms: u64,
}

impl Counts {
    fn since(&self, base: &Counts) -> Counts {
        Counts {
            received: self.received.saturating_sub(base.received),
            lost: self.lost.saturating_sub(base.lost),
            late: self.late.saturating_sub(base.late),
            reordered: self.reordered.saturating_sub(base.reordered),
            duplicates: self.duplicates.saturating_sub(base.duplicates),
            resyncs: self.resyncs.saturating_sub(base.resyncs),
            dropouts: self.dropouts.saturating_sub(base.dropouts),
            dropout_ms: self.dropout_ms.saturating_sub(base.dropout_ms),
        }
    }
}

/// One subscription's counts.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Counters {
    /// Since it last began receiving (to when it stopped, if it is not receiving now); all
    /// zero if it never has.
    pub since_receiving: Counts,
    pub since_start: Counts,
    /// When it last began receiving, in unix milliseconds; None if it never has.
    pub receiving_since_unix_ms: Option<u64>,
    /// The longest time in which packets arrived all along and nothing of them was played, said
    /// or too short for that, since the engine started, one that goes on included; as the
    /// engine's passes see it. The first moments of a stream, until something of it is played,
    /// are in it only from [`FIRST_MS`] on.
    pub longest_unplayed_ms: u64,
}

/// One count across sessions (or feeds): what the ended ones counted, and the current one.
#[derive(Clone, Copy, Debug, Default)]
struct Kept {
    ended: u64,
    current: u64,
}

impl Kept {
    fn take(&mut self, new_source: bool, value: u64) {
        if new_source {
            self.ended = self.ended.saturating_add(self.current);
        }
        self.current = value;
    }

    fn total(&self) -> u64 {
        self.ended.saturating_add(self.current)
    }
}

/// The last sample, to take the next from.
#[derive(Clone, Debug)]
struct Seen {
    now_ms: u64,
    sample: Sample,
}

/// A gap being watched.
#[derive(Clone, Debug)]
struct Gap {
    began_unix_ms: u64,
    /// The sample before it, and the last that showed the player reading past the newest frame.
    before_ms: u64,
    read_past_ms: u64,
    /// Time the player read past the newest frame, as it counts it (its reads overlap).
    silent_ms: f64,
    /// How far, at most, the player had played past the newest frame: its deepest margin less
    /// the resampler's reach.
    depth_ms: f64,
    /// Lost, late and resyncs as they stood before it, and now.
    lost_before: u64,
    late_before: u64,
    resyncs_before: u64,
    restarts_before: u64,
    lost: u64,
    late: u64,
    resyncs: u64,
    restarts: u64,
    /// The audio in one packet, in ms.
    packet_ms: f64,
    /// The longest time between two of its samples, and the largest link offset seen.
    pass_ms: u64,
    offset_ms: f64,
    /// Runs of samples in which no packet came, in the gap or ending in it: at least and at
    /// most how long packets stopped, in all.
    stall_least_ms: u64,
    stall_most_ms: u64,
    /// Nothing at all was played for this long in it.
    least_ms: u64,
}

/// What a gap's packet counts say.
#[derive(Clone, Copy, PartialEq)]
enum Counted {
    /// They fit the time the gap could hold: they are its loss.
    Loss,
    /// More than it could hold, by less than [`JUMP_MARGIN_MS`]: not said to be loss.
    Unsure,
    /// More than it could hold by more than that: the sequence numbers jumped (a sender
    /// restarted with a new base, say).
    Jump,
}

impl Gap {
    /// The time from the sample before the gap to `end_ms`.
    fn span_ms(&self, end_ms: u64) -> f64 {
        end_ms.saturating_sub(self.before_ms) as f64
    }

    /// Whether the player was seen playing past the newest frame for a dropout's worth.
    fn silence_seen(&self) -> bool {
        self.read_past() >= DROPOUT_MS as f64
    }

    /// The most audio its lost packets can have carried: the time from the sample before it to
    /// the one that ended it, and a pass of jitter. With silence seen, also the link offset:
    /// lost frames are played as silence an offset after they were due, so the samples see
    /// such a gap end up to an offset early. Without, the offset is left out, so that packet
    /// numbers jumping forward with no gap in time are not taken for a loss.
    /// Or, if packets stopped coming for a pass or more, as long as they can have stopped:
    /// direct evidence of an outage, at any offset.
    fn loss_can_hold_ms(&self, end_ms: u64) -> f64 {
        let offset = if self.silence_seen() {
            self.offset_ms
        } else {
            0.0
        };
        (self.span_ms(end_ms) + offset + self.pass_ms as f64).max(self.stall_most_ms as f64)
    }

    fn counted(&self, end_ms: u64) -> Counted {
        let loss_ms = self.not_kept() as f64 * self.packet_ms;
        let hold = self.loss_can_hold_ms(end_ms);
        if loss_ms <= hold {
            Counted::Loss
        } else if loss_ms <= hold + JUMP_MARGIN_MS {
            Counted::Unsure
        } else {
            Counted::Jump
        }
    }

    fn resynced(&self) -> bool {
        self.resyncs > self.resyncs_before
    }

    /// Paradiso told a restart of the sender during it.
    fn restarted(&self) -> bool {
        self.restarts > self.restarts_before
    }

    /// Time played past the newest frame: the player's count of frames read before they came,
    /// no more than the deepest it played past (its reads overlap by the resampler's reach),
    /// nor than the time from the sample before the gap to the last that showed it.
    fn read_past(&self) -> f64 {
        self.silent_ms
            .min(self.depth_ms)
            .min(self.read_past_ms.saturating_sub(self.before_ms) as f64)
    }

    fn lost(&self) -> u64 {
        self.lost.saturating_sub(self.lost_before)
    }

    fn not_kept(&self) -> u64 {
        self.lost() + self.late.saturating_sub(self.late_before)
    }

    /// The time played past the newest frame, or the audio of the packets not kept when they
    /// fit the time the gap could hold, whichever is longer; when they do not, the first or
    /// the least time packets were seen to have stopped.
    fn length_ms(&self, end_ms: u64) -> u64 {
        let packets = match self.counted(end_ms) {
            Counted::Loss => self.not_kept() as f64 * self.packet_ms,
            Counted::Unsure | Counted::Jump => self.stall_least_ms as f64,
        };
        (self.read_past().max(packets).round() as u64).max(self.least_ms)
    }
}

/// How a gap ended.
#[derive(Clone, Copy, PartialEq)]
enum End {
    /// Audio again.
    Audio,
    /// The subscription stopped receiving first.
    Stopped,
}

/// Since when nothing of a subscription is played.
#[derive(Clone, Copy, Debug)]
struct Unplayed {
    since_ms: u64,
    /// Packets came at each pass of it.
    arriving: bool,
    /// Nothing was played before it since the subscription began receiving.
    first: bool,
    /// It was said, in a line of its own or in one for several.
    said: Option<Said>,
}

impl Unplayed {
    /// Its length by `now_ms`, for the longest one kept: 0 if packets stopped in it, or if it is
    /// a stream's first moments.
    fn arriving_ms(&self, now_ms: u64) -> u64 {
        let ms = now_ms.saturating_sub(self.since_ms);
        let counts = self.arriving && (!self.first || ms >= FIRST_MS);
        if counts {
            ms
        } else {
            0
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Said {
    Alone,
    Together,
}

/// The end of it, not said yet.
#[derive(Clone, Copy, Debug)]
struct Over {
    said: Said,
    ms: u64,
    /// Played again; else received no more.
    again: bool,
}

/// Several said in one line, until the last of them is played again. One that comes later has a
/// line of its own: one that stays silent must not hide the rest.
struct Together {
    of: BTreeSet<u32>,
    many: usize,
    longest_ms: u64,
    /// One was not played again but received no more.
    stopped: bool,
}

#[derive(Default)]
struct Watch {
    received: Kept,
    lost: Kept,
    late: Kept,
    reordered: Kept,
    duplicates: Kept,
    resyncs: Kept,
    dropouts: u64,
    dropout_ms: u64,
    last: Option<Seen>,
    receiving: bool,
    /// The counts when it last began receiving, and when it stopped, if it has.
    run_began: Counts,
    run_ended: Option<Counts>,
    began_ms: u64,
    began_unix_ms: Option<u64>,
    gap: Option<Gap>,
    /// When the last dropout line was said.
    line_ms: Option<u64>,
    /// Dropouts not said since, their length, and when the latest began.
    folded: u64,
    folded_ms: u64,
    folded_latest_unix_ms: u64,
    /// When the last "stopped receiving" line was said, and the stops not said since.
    stop_line_ms: Option<u64>,
    stops_folded: u64,
    /// The latest stop not said: how long that run was (s) and what it counted.
    stop_pending: Option<(u64, Counts)>,
    /// The last two samples, of this session, between which packets came, and the last since
    /// by which none had, if any.
    came_ms: Option<(u64, u64)>,
    none_since_ms: Option<u64>,
    /// When a packet last came, whether something was played since it began receiving, and
    /// since when nothing is; when that was last said.
    packet_ms: Option<u64>,
    played: bool,
    unplayed: Option<Unplayed>,
    unplayed_line_ms: Option<u64>,
    over: Option<Over>,
    longest_unplayed_ms: u64,
}

/// Whether a line said at `last` leaves another due at `now`.
fn due(last: Option<u64>, now: u64) -> bool {
    last.is_none_or(|t| now.saturating_sub(t) >= LINE_EVERY_MS)
}

/// "1.30 s" from a second on, "45 ms" below.
fn length(ms: u64) -> String {
    if ms >= 1_000 {
        format!("{:.2} s", ms as f64 / 1_000.0)
    } else {
        format!("{ms} ms")
    }
}

fn plural(n: u64, one: &str, many: &str) -> String {
    format!("{n} {}", if n == 1 { one } else { many })
}

impl Watch {
    fn total(&self) -> Counts {
        Counts {
            received: self.received.total(),
            lost: self.lost.total(),
            late: self.late.total(),
            reordered: self.reordered.total(),
            duplicates: self.duplicates.total(),
            resyncs: self.resyncs.total(),
            dropouts: self.dropouts,
            dropout_ms: self.dropout_ms,
        }
    }

    fn counters(&self) -> Counters {
        let end = self.run_ended.unwrap_or_else(|| self.total());
        Counters {
            since_receiving: if self.began_unix_ms.is_some() {
                end.since(&self.run_began)
            } else {
                Counts::default()
            },
            since_start: self.total(),
            receiving_since_unix_ms: self.began_unix_ms,
            longest_unplayed_ms: self
                .unplayed
                .zip(self.last.as_ref())
                .map_or(self.longest_unplayed_ms, |(u, last)| {
                    self.longest_unplayed_ms.max(u.arriving_ms(last.now_ms))
                }),
        }
    }

    /// "1070 packets received, 30 lost, ...; 1 dropout, 30 ms without audio in all", and the
    /// dropouts folded and not said yet, which this line says.
    fn counts_line(&mut self, c: &Counts) -> String {
        let mut line = format!(
            "{} received, {} lost, {} late, {} reordered, {}; ",
            plural(c.received, "packet", "packets"),
            c.lost,
            c.late,
            c.reordered,
            plural(c.resyncs, "resync", "resyncs"),
        );
        if c.dropouts == 0 {
            line.push_str("no dropouts");
        } else {
            line.push_str(&format!(
                "{}, {} without audio in all",
                plural(c.dropouts, "dropout", "dropouts"),
                length(c.dropout_ms)
            ));
        }
        if self.folded > 0 {
            line.push_str(&format!(
                " (the last {}, {}, not said before, the latest from {})",
                self.folded,
                length(self.folded_ms),
                rfc3339(self.folded_latest_unix_ms)
            ));
            self.folded = 0;
            self.folded_ms = 0;
        }
        line
    }

    fn any_counted(&self) -> bool {
        self.total() != Counts::default()
    }

    /// Ends the gap being watched: a dropout if it was long enough, said or folded.
    fn end_gap(&mut self, now_ms: u64, end: End) -> Option<String> {
        let gap = self.gap.take()?;
        let ms = gap.length_ms(now_ms);
        if ms < DROPOUT_MS {
            return None;
        }
        self.dropouts += 1;
        self.dropout_ms += ms;
        if !due(self.line_ms, now_ms) {
            self.folded += 1;
            self.folded_ms += ms;
            self.folded_latest_unix_ms = gap.began_unix_ms;
            return None;
        }
        self.line_ms = Some(now_ms);
        let mut line = format!(
            "dropout: {} without audio from {}",
            length(ms),
            rfc3339(gap.began_unix_ms)
        );
        let lost = gap.lost();
        let late = gap.not_kept() - lost;
        let counted = gap.counted(now_ms);
        match counted {
            Counted::Loss => line.push_str(&loss(end, lost, late)),
            Counted::Unsure => {
                line.push_str(&format!(
                    ", {} not received (the sender may have restarted)",
                    plural(lost, "packet", "packets")
                ));
                if late > 0 {
                    line.push_str(&format!(", {late} too late to play"));
                }
            }
            Counted::Jump => line.push_str(", the sender restarted (its packet numbers jumped)"),
        }
        if gap.restarted() && counted != Counted::Jump {
            line.push_str(", the sender restarted");
        }
        if end == End::Stopped && counted != Counted::Loss {
            line.push_str(", until it stopped receiving");
        }
        if gap.resynced() {
            line.push_str(", and the playout resynced");
        }
        if self.folded > 0 {
            line.push_str(&format!(
                "; {} since the last such line, {} without audio in all, the latest from {}",
                plural(self.folded, "more dropout", "more dropouts"),
                length(self.folded_ms),
                rfc3339(self.folded_latest_unix_ms)
            ));
            self.folded = 0;
            self.folded_ms = 0;
        }
        Some(line)
    }
}

/// ", 1284 packets lost", ", until it stopped receiving", with ", N too late to play".
fn loss(end: End, lost: u64, late: u64) -> String {
    let mut line = String::new();
    if end == End::Stopped {
        line.push_str(", until it stopped receiving");
    }
    if lost > 0 {
        let by_then = if end == End::Stopped { " by then" } else { "" };
        line.push_str(&format!(
            ", {} lost{by_then}",
            plural(lost, "packet", "packets")
        ));
    }
    if late > 0 {
        line.push_str(&format!(", {late} too late to play"));
    }
    line
}

impl Watch {
    fn sample(&mut self, now_ms: u64, unix_ms: u64, s: &Sample) -> Option<String> {
        self.look_for_audio(now_ms, s);
        let last = self.last.take();
        let (new_session, new_feed) = match &last {
            Some(l) => (l.sample.session != s.session, l.sample.feed != s.feed),
            None => (true, true),
        };
        self.received.take(new_session, s.packets);
        self.lost.take(new_session, s.lost);
        self.late.take(new_session, s.late);
        self.reordered.take(new_session, s.reordered);
        self.duplicates.take(new_session, s.duplicates);
        self.resyncs.take(new_feed, s.resyncs);
        self.last = Some(Seen {
            now_ms,
            sample: s.clone(),
        });
        let comparable = s.session != 0 && s.feed != 0 && !new_session && !new_feed;
        let (Some(last), true, true) = (last, self.receiving, comparable) else {
            // Counts from another session or feed are not compared: a gap across a restart
            // (which fades) is not measured.
            self.came_ms = None;
            self.none_since_ms = None;
            return self.end_gap(now_ms, End::Audio);
        };
        let before = &last.sample;
        // Packets that stopped for a pass or more and came again: the last before came between
        // two samples, none came from then to the last that saw none, and some came by this
        // one. So they stopped for at least the time from the later of those two samples to
        // the last that saw none, and at most from the earlier to this one.
        let (came_after, came_by) = *self.came_ms.get_or_insert((last.now_ms, last.now_ms));
        let stall = if s.packets > before.packets {
            self.came_ms = Some((last.now_ms, now_ms));
            self.none_since_ms
                .take()
                .map(|none| (none - came_by, now_ms - came_after))
        } else {
            self.none_since_ms = Some(now_ms);
            None
        };
        // What the gap has seen so far, this sample included: a loss that has gone again (a
        // packet overtaken, then come in time) counts for nothing when it ends.
        let elapsed_ms = now_ms.saturating_sub(last.now_ms);
        if let Some(gap) = self.gap.as_mut() {
            gap.lost = s.lost;
            gap.late = s.late;
            gap.resyncs = s.resyncs;
            gap.restarts = s.restarts;
            gap.pass_ms = gap.pass_ms.max(elapsed_ms);
            gap.offset_ms = gap.offset_ms.max(s.offset_ms.unwrap_or(0.0));
            if let Some((least, most)) = stall {
                gap.stall_least_ms += least;
                gap.stall_most_ms += most;
            }
        }
        let rate = f64::from(s.rate.max(1));
        // Read past the newest frame by more than the resampler's reach: frames played were
        // missing. Its reads overlap, so a gap counts no more than the time it took.
        let reach_ms = f64::from(s.reach_frames) * 1_000.0 / rate;
        let late = s.margin_ms.is_some_and(|m| m < -reach_ms);
        let underrun = s.underrun_frames.saturating_sub(before.underrun_frames);
        let silent_ms = if late {
            underrun as f64 * 1_000.0 / rate
        } else {
            0.0
        };
        let not_kept = s.lost + s.late > before.lost + before.late;
        if silent_ms <= 0.0 && !not_kept {
            // No block played since the last sample: nothing is known, and a gap stays open.
            if s.margin_ms.is_none() && underrun == 0 {
                return None;
            }
            return self.end_gap(now_ms, End::Audio);
        }
        let gap = self.gap.get_or_insert_with(|| Gap {
            began_unix_ms: unix_ms.saturating_sub(
                (silent_ms
                    .min(-s.margin_ms.unwrap_or(0.0) - reach_ms)
                    .max(0.0)
                    .round() as u64)
                    .min(elapsed_ms),
            ),
            before_ms: last.now_ms,
            read_past_ms: last.now_ms,
            silent_ms: 0.0,
            depth_ms: 0.0,
            lost_before: before.lost,
            late_before: before.late,
            resyncs_before: before.resyncs,
            restarts_before: before.restarts,
            lost: s.lost,
            late: s.late,
            resyncs: s.resyncs,
            restarts: s.restarts,
            packet_ms: f64::from(s.packet_frames) * 1_000.0 / rate,
            pass_ms: elapsed_ms,
            offset_ms: s.offset_ms.unwrap_or(0.0),
            stall_least_ms: stall.map_or(0, |(least, _)| least),
            stall_most_ms: stall.map_or(0, |(_, most)| most),
            least_ms: 0,
        });
        gap.silent_ms += silent_ms;
        if silent_ms > 0.0 {
            gap.read_past_ms = now_ms;
            let depth = -s.margin_ms.unwrap_or(0.0) - reach_ms;
            gap.depth_ms = gap.depth_ms.max(depth);
        }
        None
    }

    /// Whether anything was played since the last sample.
    fn look_for_audio(&mut self, now_ms: u64, s: &Sample) {
        let Some(last) = &self.last else {
            return;
        };
        let (same_session, same_feed) = (
            s.session == last.sample.session,
            s.feed == last.sample.feed && s.feed != 0,
        );
        let came = s.packets > if same_session { last.sample.packets } else { 0 };
        if came {
            self.packet_ms = Some(now_ms);
        }
        // Read before it came for nearly all of the time: played, but as silence.
        let elapsed_ms = now_ms.saturating_sub(last.now_ms) as f64;
        let missed = s
            .underrun_frames
            .saturating_sub(last.sample.underrun_frames);
        let missed_ms = missed as f64 * 1_000.0 / f64::from(s.rate.max(1));
        let played = same_feed && s.margin_ms.is_some() && missed_ms < 0.9 * elapsed_ms;
        if !self.receiving {
            return;
        }
        let last_ms = last.now_ms;
        if played {
            self.played = true;
            self.end_unplayed(last_ms, true);
        } else if self.unplayed.is_none() {
            self.unplayed = Some(Unplayed {
                since_ms: last_ms,
                arriving: came,
                first: !self.played,
                said: None,
            });
        } else if let Some(u) = self.unplayed.as_mut() {
            u.arriving &= came;
        }
    }

    /// It is played again, or received no more: to be said if the beginning was.
    fn end_unplayed(&mut self, end_ms: u64, again: bool) {
        if let Some(u) = self.unplayed.take() {
            // A dropout as any other. Where blocks were played, their gap counts it, by how far
            // the player was behind: it was at least as long as nothing was played.
            let ms = end_ms.saturating_sub(u.since_ms);
            self.longest_unplayed_ms = self.longest_unplayed_ms.max(u.arriving_ms(end_ms));
            match (u.said, self.gap.as_mut()) {
                (Some(_), Some(gap)) => gap.least_ms = gap.least_ms.max(ms),
                (Some(_), None) => {
                    self.dropouts += 1;
                    self.dropout_ms += ms;
                }
                (None, _) => {}
            }
            self.over = u.said.map(|said| Over {
                said,
                ms: end_ms.saturating_sub(u.since_ms),
                again,
            });
        }
    }

    /// The line for the end of what was said for this subscription alone.
    fn over_alone(&mut self) -> Option<String> {
        let over = self.over.take_if(|o| o.said == Said::Alone)?;
        let ms = length(over.ms);
        Some(match over.again {
            true => format!("played again, after {ms}"),
            false => format!("it stopped receiving; nothing of it was played for {ms}"),
        })
    }

    /// It is time to say that nothing of it is played though it arrives, or will be in
    /// `early_ms`.
    fn unplayed_due(&self, now_ms: u64, early_ms: u64) -> bool {
        let least = if self.played { UNPLAYED_MS } else { FIRST_MS };
        let lately = |at: Option<u64>| at.is_some_and(|t| now_ms.saturating_sub(t) < LATELY_MS);
        self.receiving
            && self
                .unplayed
                .filter(|u| u.said.is_none())
                .is_some_and(|u| now_ms.saturating_sub(u.since_ms) + early_ms >= least)
            && lately(self.packet_ms)
            && due(self.unplayed_line_ms, now_ms)
    }

    fn begin(&mut self, now_ms: u64, unix_ms: u64) {
        self.receiving = true;
        self.played = false;
        self.unplayed = None;
        self.gap = None;
        self.run_began = self.total();
        self.run_ended = None;
        self.began_ms = now_ms;
        self.began_unix_ms = Some(unix_ms);
    }

    /// Stops receiving: the gap being watched, if any, then the counts since it began.
    /// At most one line every LINE_EVERY_MS unless `last` (it is being removed).
    fn stop_receiving(&mut self, now_ms: u64, last: bool) -> Vec<String> {
        let mut lines = Vec::new();
        // First: the gap it is in then counts it.
        self.end_unplayed(now_ms, false);
        lines.extend(self.end_gap(now_ms, End::Stopped));
        self.receiving = false;
        lines.extend(self.over_alone());
        let total = self.total();
        self.run_ended = Some(total);
        let run = total.since(&self.run_began);
        let secs = (now_ms.saturating_sub(self.began_ms) + 500) / 1_000;
        if !last && !due(self.stop_line_ms, now_ms) {
            // A stream that comes and goes must not turn the history over.
            self.stops_folded += 1;
            self.stop_pending = Some((secs, run));
            return lines;
        }
        lines.push(self.stop_line(now_ms, secs, &run));
        lines
    }

    /// The "stopped receiving" line for a run, with the stops not said before it.
    fn stop_line(&mut self, now_ms: u64, secs: u64, run: &Counts) -> String {
        self.stop_line_ms = Some(now_ms);
        self.stop_pending = None;
        let counts = self.counts_line(run);
        let mut line = format!("stopped receiving after {secs} s: {counts}");
        line.push_str(&self.stops_said(false));
        line
    }

    /// A stop not said, from a subscription that has not received since, once its 10 s are up.
    fn tick(&mut self, now_ms: u64) -> Option<String> {
        if self.receiving || !due(self.stop_line_ms, now_ms) {
            return None;
        }
        let (secs, run) = self.stop_pending?;
        // That stop is the one said; the others are folded into it.
        self.stops_folded = self.stops_folded.saturating_sub(1);
        Some(self.stop_line(now_ms, secs, &run))
    }

    /// The stops not said, which are said now: "; 4 more times since the last such line" in
    /// the next "stopped receiving" line, " (it stopped receiving 4 times not said before)" in a
    /// final one.
    fn stops_said(&mut self, last_line: bool) -> String {
        let n = std::mem::take(&mut self.stops_folded);
        match (n, last_line) {
            (0, _) => String::new(),
            (1, false) => "; once more since the last such line".to_string(),
            (n, false) => format!("; {n} more times since the last such line"),
            (1, true) => " (it stopped receiving once more, not said before)".to_string(),
            (n, true) => format!(" (it stopped receiving {n} more times, not said before)"),
        }
    }
}

/// Every subscription's counts and gaps.
#[derive(Default)]
pub struct Dropouts {
    watches: BTreeMap<u32, Watch>,
    together: Vec<Together>,
}

impl Dropouts {
    pub fn new() -> Dropouts {
        Dropouts::default()
    }

    /// What a subscription's session and player count now; a dropout line when a gap ends.
    pub fn sample(&mut self, now_ms: u64, unix_ms: u64, id: u32, s: &Sample) -> Vec<String> {
        let watch = self.watches.entry(id).or_default();
        let gap = watch.sample(now_ms, unix_ms, s);
        gap.into_iter().chain(watch.over_alone()).collect()
    }

    /// The state the resolver shows for a subscription: beginning to receive starts the counts
    /// since; stopping ends the gap being watched and says the counts.
    pub fn state(&mut self, now_ms: u64, unix_ms: u64, id: u32, fine: Fine) -> Vec<String> {
        let watch = self.watches.entry(id).or_default();
        match (watch.receiving, fine == Fine::Receiving) {
            (false, true) => {
                watch.begin(now_ms, unix_ms);
                Vec::new()
            }
            (true, false) => watch.stop_receiving(now_ms, false),
            _ => Vec::new(),
        }
    }

    /// The subscription is gone from the patch: its counts are said if it was receiving, and
    /// forgotten.
    pub fn remove(&mut self, now_ms: u64, _unix_ms: u64, id: u32) -> Vec<String> {
        match self.watches.remove(&id) {
            Some(mut watch) if watch.receiving => watch.stop_receiving(now_ms, true),
            Some(mut watch) if watch.any_counted() => {
                let total = watch.total();
                let counts = watch.counts_line(&total);
                let stops = watch.stops_said(true);
                vec![format!(
                    "removed: since the engine started, {counts}{stops}"
                )]
            }
            _ => Vec::new(),
        }
    }

    /// The engine stops: for each subscription, the gap being watched, then one line of its
    /// counts since the engine started. The counts stay readable.
    pub fn stop(&mut self, now_ms: u64, _unix_ms: u64) -> Vec<(u32, String)> {
        let mut lines = Vec::new();
        for (id, watch) in self.watches.iter_mut() {
            watch.end_unplayed(now_ms, false);
            lines.extend(watch.over_alone().map(|line| (*id, line)));
            if let Some(line) = watch.end_gap(now_ms, End::Stopped) {
                lines.push((*id, line));
            }
            if watch.receiving {
                watch.receiving = false;
                watch.run_ended = Some(watch.total());
            }
            let total = watch.total();
            let counts = watch.counts_line(&total);
            let stops = watch.stops_said(true);
            lines.push((
                *id,
                format!("the engine is stopping: since it started, {counts}{stops}"),
            ));
        }
        lines
    }

    /// Time passing: a stop not said is said once its 10 s are up, if the subscription has not
    /// received since; and what arrives and is not played is said. Give it after the pass's
    /// samples. Line 0 is the engine's.
    pub fn tick(&mut self, now_ms: u64, _unix_ms: u64) -> Vec<(u32, String)> {
        let mut lines: Vec<(u32, String)> = self
            .watches
            .iter_mut()
            .filter_map(|(id, watch)| watch.tick(now_ms).map(|line| (*id, line)))
            .collect();
        lines.extend(self.unplayed(now_ms));
        lines
    }

    /// What arrives and is not played, said while it lasts: one line for each, or one for all
    /// that it befalls at once (a card that stands still). And the end of the latter.
    fn unplayed(&mut self, now_ms: u64) -> Vec<(u32, String)> {
        let mut lines = Vec::new();
        let watches = &mut self.watches;
        self.together.retain_mut(|all| {
            all.of.retain(|id| {
                let Some(w) = watches.get_mut(id) else {
                    // Removed meanwhile: it is received no more.
                    all.stopped = true;
                    return false;
                };
                let over = w.over.take_if(|o| o.said == Said::Together);
                if let Some(o) = over {
                    all.longest_ms = all.longest_ms.max(o.ms);
                    all.stopped |= !o.again;
                }
                over.is_none()
            });
            if all.of.is_empty() {
                let how = match all.stopped {
                    false => "are played again",
                    true => "are played again, or received no more",
                };
                let (many, ms) = (all.many, length(all.longest_ms));
                lines.push((0, format!("all {many} streams {how}, after {ms}")));
            }
            !all.of.is_empty()
        });
        let now_due = |early_ms: u64| {
            let all = self.watches.iter();
            let due = all.filter(move |(_, w)| w.unplayed_due(now_ms, early_ms));
            due.map(|(id, _)| *id).collect::<Vec<u32>>()
        };
        let due = match now_due(0).is_empty() {
            true => Vec::new(),
            false => now_due(TOGETHER_MS),
        };
        let (one, many) = (due.len() == 1, due.len());
        for id in &due {
            let Some(w) = self.watches.get_mut(id) else {
                continue;
            };
            w.unplayed_line_ms = Some(now_ms);
            if let Some(u) = w.unplayed.as_mut() {
                u.said = Some(if one { Said::Alone } else { Said::Together });
            }
            if one {
                let line = "nothing of it is played, though its packets arrive";
                lines.push((*id, line.to_string()));
            }
        }
        if many > 1 {
            let line = "streams is played, though their packets arrive";
            lines.push((0, format!("nothing of {many} {line}")));
            self.together.push(Together {
                of: due.into_iter().collect(),
                many,
                longest_ms: 0,
                stopped: false,
            });
        }
        lines
    }

    pub fn counters(&self, id: u32) -> Option<Counters> {
        self.watches.get(&id).map(Watch::counters)
    }
}

#[cfg(test)]
mod tests;

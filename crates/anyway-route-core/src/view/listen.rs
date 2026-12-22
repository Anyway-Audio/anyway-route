// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

//! What the phone listens to: Listen L and R are two independent mono receives. Each may take
//! any send channel, from different streams or devices; a channel patched only to L plays only
//! in the left ear, and an empty column is silent. The phone's listen engine receives up to two
//! streams at once (one per distinct stream the patch names) and keeps them in step. The old
//! rule (one stream, one channel in both ears) is retired.
//!
//! The Listen columns are the phone's own: no other screen sees or patches them.

use serde::{Deserialize, Serialize};

use super::{option_label, stream_name, FeedOption, StreamRow};
use crate::patch::MapEntry;

/// One of the phone's two ears: a Listen column.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Ear {
    Left,
    Right,
}

impl Ear {
    /// The listen engine's output it plays in: Left 1, Right 2.
    pub fn output(self) -> u16 {
        match self {
            Ear::Left => 1,
            Ear::Right => 2,
        }
    }

    /// The ear of the listen engine's output `output`: 1 is Left, any other Right.
    #[cfg(feature = "phone")]
    pub(super) fn of_output(output: u16) -> Ear {
        if output == Ear::Left.output() {
            Ear::Left
        } else {
            Ear::Right
        }
    }

    /// The side in words: "Left" or "Right".
    pub fn side(self) -> &'static str {
        match self {
            Ear::Left => "Left",
            Ear::Right => "Right",
        }
    }

    /// The column's name: "L" or "R".
    pub fn name(self) -> &'static str {
        match self {
            Ear::Left => "L",
            Ear::Right => "R",
        }
    }
}

/// A send channel an ear plays: a stream (a [`StreamRow::id`]) and its channel, 1-based.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ListenSource {
    pub stream: String,
    pub channel: u16,
}

/// What each ear plays; None is silent.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ListenPatch {
    pub left: Option<ListenSource>,
    pub right: Option<ListenSource>,
}

/// One receive the patch needs: a distinct stream and the ears it feeds.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ListenReceive {
    pub stream: String,
    pub map: Vec<MapEntry>,
}

/// A Listen column as the matrix draws it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ListenColumn {
    pub ear: Ear,
    /// "L" or "R".
    pub name: String,
    /// What it plays; None is silent.
    pub current: Option<FeedOption>,
}

impl ListenPatch {
    pub fn get(&self, ear: Ear) -> Option<&ListenSource> {
        match ear {
            Ear::Left => self.left.as_ref(),
            Ear::Right => self.right.as_ref(),
        }
    }

    /// The patch with `ear` playing `source`; channel 0 is no source. The other ear is kept.
    pub fn set(&self, ear: Ear, source: Option<ListenSource>) -> ListenPatch {
        let source = source.filter(|s| s.channel != 0);
        let mut out = self.clone();
        match ear {
            Ear::Left => out.left = source,
            Ear::Right => out.right = source,
        }
        out
    }

    /// A tap on a crossing: `source` on `ear`, or, when the ear already plays it, silence.
    pub fn toggle(&self, ear: Ear, source: ListenSource) -> ListenPatch {
        if self.get(ear) == Some(&source) {
            self.set(ear, None)
        } else {
            self.set(ear, Some(source))
        }
    }

    /// A tap that wants `source` on `ear` (`on`) or not, as the person saw it: on, the ear
    /// plays it; off, the ear goes silent only while it plays exactly `source`. Unlike
    /// [`ListenPatch::toggle`], a second tap made before the first is done asks the same again.
    pub fn want(&self, ear: Ear, source: ListenSource, on: bool) -> ListenPatch {
        if on {
            self.set(ear, Some(source))
        } else if self.get(ear) == Some(&source) {
            self.set(ear, None)
        } else {
            self.clone()
        }
    }

    /// Both ears silent.
    pub fn is_empty(&self) -> bool {
        self.left.is_none() && self.right.is_none()
    }

    /// The receives the patch needs, one per distinct stream, the left ear's stream first. A
    /// stream on both ears is one receive mapped to both outputs.
    pub fn receives(&self) -> Vec<ListenReceive> {
        let mut out: Vec<ListenReceive> = Vec::with_capacity(2);
        for ear in [Ear::Left, Ear::Right] {
            let Some(s) = self.get(ear).filter(|s| s.channel != 0) else {
                continue;
            };
            let entry = MapEntry {
                output: ear.output(),
                channel: s.channel,
            };
            match out.iter_mut().find(|r| r.stream == s.stream) {
                Some(r) => r.map.push(entry),
                None => out.push(ListenReceive {
                    stream: s.stream.clone(),
                    map: vec![entry],
                }),
            }
        }
        out
    }

    /// Whether each ear can be played, left first: its stream is known (`channels_of` gives
    /// its channel count) and its channel is one of the stream's. The first bad ear and why.
    pub fn check(&self, channels_of: impl Fn(&str) -> Option<u16>) -> Result<(), (Ear, String)> {
        for ear in [Ear::Left, Ear::Right] {
            let Some(s) = self.get(ear) else {
                continue;
            };
            match channels_of(&s.stream) {
                None => return Err((ear, "the stream is not on the network".into())),
                Some(n) if s.channel == 0 || s.channel > n => {
                    return Err((ear, format!("no such channel: the stream has {n}")))
                }
                Some(_) => {}
            }
        }
        Ok(())
    }
}

/// The two Listen columns, L then R, each with what it plays labelled as the routing page
/// labels a feed. A stream no longer in `streams` is labelled by the name in its key, else by
/// the key itself.
pub fn columns(patch: &ListenPatch, streams: &[StreamRow]) -> Vec<ListenColumn> {
    [Ear::Left, Ear::Right]
        .into_iter()
        .map(|ear| ListenColumn {
            ear,
            name: ear.name().to_string(),
            current: patch.get(ear).map(|s| {
                let name = streams
                    .iter()
                    .find(|r| r.id == s.stream)
                    .map(|r| r.name.clone())
                    .or_else(|| stream_name(&s.stream))
                    .unwrap_or_else(|| s.stream.clone());
                FeedOption {
                    stream: s.stream.clone(),
                    channel: s.channel,
                    label: option_label(&name, s.channel),
                }
            }),
        })
        .collect()
}

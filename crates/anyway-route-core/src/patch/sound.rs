// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

//! The engine's sound in the patch: its card, the outputs beside it, and the clock's pin.

use super::*;

/// A sound output of the computer beside the engine's card, whose outputs have numbers of their
/// own for good: `block` times 256, and on.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct KnownOutput {
    /// 1 the Speakers ([`SPEAKERS_BLOCK`]), then the others in the order first seen.
    pub block: u8,
    /// The system's ID of it; none for the Speakers, which are the output the computer uses.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub id: String,
    /// The system's name of it.
    pub name: String,
    /// The ID of the device it was before, where this one was found by its name (a spare).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub was: Option<String>,
    /// One name for each of its outputs.
    pub outputs: Vec<String>,
}

impl KnownOutput {
    /// The number of its first output.
    pub fn first(&self) -> u16 {
        u16::from(self.block) * BLOCK_OUTPUTS + 1
    }

    pub(super) fn check(&self) -> Result<(), String> {
        let at = format!("known_output {}", self.block);
        if self.block == 0 || usize::from(self.block) > MAX_KNOWN_OUTPUTS {
            return Err(format!("{at}: a block is 1 to {MAX_KNOWN_OUTPUTS}"));
        }
        if self.outputs.is_empty() || self.outputs.len() > usize::from(BLOCK_OUTPUTS) {
            return Err(format!("{at}: it has 1 to {BLOCK_OUTPUTS} outputs"));
        }
        let texts = [&self.id, &self.name].into_iter().chain(&self.was);
        for text in texts.chain(&self.outputs) {
            check_text_saved("known_output", text).map_err(|e| format!("{at}: {e}"))?;
        }
        Ok(())
    }
}

/// A clock role as the file gives it: `primary` or `backup`, else automatic, whatever it is.
/// Lenient so that a version 2 file holding the key still parses; [`Patch::parse_file`] then
/// refuses a version 3 file whose value is not a role, and drops it from an older one.
pub(super) fn lenient_pin<'de, D: serde::Deserializer<'de>>(d: D) -> Result<ClockPin, D::Error> {
    #[derive(Deserialize)]
    #[serde(untagged)]
    enum Given {
        Text(String),
        Other(serde::de::IgnoredAny),
    }
    Ok(match Given::deserialize(d)? {
        Given::Text(t) if t == "primary" => ClockPin::Primary,
        Given::Text(t) if t == "backup" => ClockPin::Backup,
        _ => ClockPin::Auto,
    })
}

/// A `[card]` as the file gives it, or none when it does not read: lenient so that an older
/// file holding the key still parses; [`Patch::parse_file`] then refuses a version 4 file whose
/// card does not read, and drops it from an older one.
pub(super) fn lenient_card<'de, D: serde::Deserializer<'de>>(
    d: D,
) -> Result<Option<Card>, D::Error> {
    #[derive(Deserialize)]
    #[serde(untagged)]
    enum Given {
        Card(Card),
        Other(serde::de::IgnoredAny),
    }
    Ok(match Given::deserialize(d)? {
        Given::Card(c) => Some(c),
        Given::Other(_) => None,
    })
}

/// A virtual sound card: its outputs (what programs on the machine hear: where received
/// channels play) and its inputs (what programs play into it: what sends take) are as many as
/// a person sets, 0 to [`MAX_CARD_PORTS`] each. They are the first `outputs` names of the
/// patch's `outputs` and the first `inputs` of its `inputs`; the names past them are kept for
/// channels that were removed, so that a route on one stays in the patch (missing) and comes
/// back, named as it was, when the count is raised again.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Card {
    pub kind: CardKind,
    pub outputs: u16,
    pub inputs: u16,
}

/// Which virtual card.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum CardKind {
    /// The system's own virtual sound card (PipeWire's on Linux, the Anyway Card on macOS),
    /// which programs on the machine play to and record from.
    Virtual,
    /// A card in the engine alone: nothing on the machine hears its outputs, and its inputs are
    /// silence. Streams are still received and sent; for routing on a machine with no sound.
    Null,
}

impl CardKind {
    pub fn words(self) -> &'static str {
        match self {
            CardKind::Virtual => "the system's virtual sound card",
            CardKind::Null => "a null virtual card (no sound in or out of the machine)",
        }
    }
}

/// priority1 a pinned primary announces: 1, ahead of every clock at a default (Dante units in
/// AES67 mode 249, computers by quality 250, the 1588 default 128) whatever its quality, which
/// IEEE 1588-2019 9.3.4 compares only after priority1. 0 is left free, so a person can still
/// set a clock above Anyway's pins by hand.
pub const PRIMARY_PRIORITY1: u8 = 1;

/// priority1 a pinned backup announces: 2, behind the primary and ahead of everything else.
pub const BACKUP_PRIORITY1: u8 = 2;

/// An engine's clock role, as the patch keeps it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ClockPin {
    /// Ranked by its true quality behind any pinned clock: priority1 250, a computer's.
    #[default]
    Auto,
    /// Leads whenever it runs: priority1 [`PRIMARY_PRIORITY1`].
    Primary,
    /// Leads when the primary is gone: priority1 [`BACKUP_PRIORITY1`].
    Backup,
}

impl ClockPin {
    pub fn is_auto(&self) -> bool {
        *self == ClockPin::Auto
    }

    /// The priority1 the role announces; None for `Auto`, which serves by quality at the
    /// engine's own priority1.
    pub fn priority1(self) -> Option<u8> {
        match self {
            ClockPin::Auto => None,
            ClockPin::Primary => Some(PRIMARY_PRIORITY1),
            ClockPin::Backup => Some(BACKUP_PRIORITY1),
        }
    }

    /// The role that announces `priority1`, with `auto` the engine's own priority1 for `Auto`;
    /// None for any other value (a role this engine does not keep).
    pub fn from_priority1(priority1: u8, auto: u8) -> Option<ClockPin> {
        match priority1 {
            PRIMARY_PRIORITY1 => Some(ClockPin::Primary),
            BACKUP_PRIORITY1 => Some(ClockPin::Backup),
            p if p == auto => Some(ClockPin::Auto),
            _ => None,
        }
    }

    pub fn words(self) -> &'static str {
        match self {
            ClockPin::Auto => "automatic (by quality)",
            ClockPin::Primary => "pinned primary",
            ClockPin::Backup => "pinned backup",
        }
    }
}

impl Patch {
    /// The device's outputs: every name in `outputs`, or with a virtual card the first as many
    /// as it has; the first [`BLOCK_OUTPUTS`] at most, as the numbers after those are other sound
    /// outputs'.
    pub fn active_outputs(&self) -> &[String] {
        let most = usize::from(self.card.map_or(BLOCK_OUTPUTS, |c| c.outputs));
        &self.outputs[..most.min(self.outputs.len())]
    }

    /// The sound output beside the card that output number `output` is of, and which of its
    /// outputs, from 0.
    pub(super) fn known_output(&self, output: u16) -> Option<(&KnownOutput, usize)> {
        let n = output.checked_sub(1)?;
        let known = |k: &&KnownOutput| u16::from(k.block) == n / BLOCK_OUTPUTS;
        let found = self.known_outputs.iter().find(known)?;
        Some((found, usize::from(n % BLOCK_OUTPUTS)))
    }

    /// The name of output number `output`, one a virtual card no longer has too; None: the patch
    /// has no such output.
    pub fn output_name(&self, output: u16) -> Option<&str> {
        let names = match self.known_output(output) {
            Some((known, n)) => known.outputs.get(n),
            None => self.outputs.get(usize::from(output.checked_sub(1)?)),
        };
        names.map(String::as_str)
    }

    /// The same, to give it another.
    pub fn output_name_mut(&mut self, output: u16) -> Option<&mut String> {
        let n = usize::from(output.checked_sub(1)?);
        let (block, at) = (
            n / usize::from(BLOCK_OUTPUTS),
            n % usize::from(BLOCK_OUTPUTS),
        );
        let mut known = self.known_outputs.iter_mut();
        match known.find(|k| usize::from(k.block) == block) {
            Some(known) => known.outputs.get_mut(at),
            None => self.outputs.get_mut(n),
        }
    }

    /// Whether a route may be made to this output: one the card has now, or one of another sound
    /// output that is known, there or not.
    pub fn has_output(&self, output: u16) -> bool {
        match self.known_output(output) {
            Some((known, n)) => n < known.outputs.len(),
            None => output > 0 && usize::from(output) <= self.active_outputs().len(),
        }
    }

    /// The device's inputs, as [`Patch::active_outputs`].
    pub fn active_inputs(&self) -> &[String] {
        match self.card {
            Some(c) => &self.inputs[..usize::from(c.inputs).min(self.inputs.len())],
            None => &self.inputs,
        }
    }

    /// The part of [`Patch::validate`] about the sound outputs beside the card.
    pub fn check_outputs(&self) -> Result<(), String> {
        for (i, k) in self.known_outputs.iter().enumerate() {
            k.check()?;
            if self.known_outputs[..i].iter().any(|o| o.block == k.block) {
                return Err(format!("known_output {} is there twice", k.block));
            }
        }
        let known: usize = self.known_outputs.iter().map(|k| k.outputs.len()).sum();
        if known > MAX_KNOWN_CHANNELS {
            return Err(format!(
                "the sound outputs have {known} channels: at most {MAX_KNOWN_CHANNELS} are kept"
            ));
        }
        if !self.known_outputs.is_empty() && self.outputs.len() > usize::from(BLOCK_OUTPUTS) {
            return Err(format!(
                "{} outputs: beside another sound output the card has at most {BLOCK_OUTPUTS}",
                self.outputs.len()
            ));
        }
        Ok(())
    }
}

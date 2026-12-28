// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

//! The rules for a text in a patch: how long, no control characters, and a location's levels.

use super::*;

/// Text as it may be set: MAX_TEXT **bytes** of UTF-8 at most (the AES70 face's limit for a
/// name or a label, so one limit everywhere), and no control characters.
pub fn check_text(field: &'static str, text: &str) -> Result<(), PatchError> {
    if text.len() > MAX_TEXT {
        return Err(PatchError::TooLong(field));
    }
    if text.chars().any(char::is_control) {
        return Err(PatchError::BadText(field));
    }
    Ok(())
}

/// Text as a file may hold it: what was saved while the limit was MAX_TEXT characters still
/// loads and is shown as it is (up to four times MAX_TEXT bytes); it meets [`check_text`]
/// when it is next changed.
pub fn check_text_saved(field: &'static str, text: &str) -> Result<(), PatchError> {
    if text.chars().nth(MAX_TEXT).is_some() {
        return Err(PatchError::TooLong(field));
    }
    if text.chars().any(char::is_control) {
        return Err(PatchError::BadText(field));
    }
    Ok(())
}

/// Text that is being changed from `old`: the same text is kept by the file's rule
/// ([`check_text_saved`]), so that a longer name saved before does not refuse a change of
/// something else; another text meets [`check_text`].
pub fn check_text_change(field: &'static str, text: &str, old: &str) -> Result<(), PatchError> {
    if text == old {
        check_text_saved(field, text)
    } else {
        check_text(field, text)
    }
}

/// The longest start of `text` that is at most MAX_TEXT bytes, cut between characters.
pub fn cut_text(text: &str) -> &str {
    let mut end = text.len().min(MAX_TEXT);
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    &text[..end]
}

/// A system's ID of a sound output as the patch file and a controller take it: itself, or, where it
/// is longer than MAX_TEXT bytes or has control characters, its start and a number made of all of
/// it (FNV-1a), so that two such are still two. The same for what it answers.
pub fn output_key(id: &str) -> String {
    if check_text("id", id).is_ok() {
        return id.to_string();
    }
    let mix = |h: u64, b: &u8| (h ^ u64::from(*b)).wrapping_mul(0x0100_0000_01b3);
    let number = id.as_bytes().iter().fold(0xcbf2_9ce4_8422_2325, mix);
    let start: String = id.chars().filter(|c| !c.is_control()).take(40).collect();
    format!("{start}#{number:016x}")
}

/// A location (the engine's DeviceRole): empty is allowed (no location); else at most MAX_TEXT
/// **bytes**, no control character, and not only spaces. Kept as given: no trimming.
pub fn check_location(text: &str) -> Result<(), PatchError> {
    if text.is_empty() {
        return Ok(());
    }
    if text.len() > MAX_TEXT {
        return Err(PatchError::TooLong("location"));
    }
    if text.chars().any(char::is_control) {
        return Err(PatchError::BadText("location"));
    }
    if text.trim().is_empty() {
        return Err(PatchError::EmptyText("location"));
    }
    Ok(())
}

/// MAX_SDP bytes at most.
pub fn check_sdp(sdp: Option<&str>) -> Result<(), PatchError> {
    match sdp {
        Some(s) if s.len() > MAX_SDP => Err(PatchError::TooLong("sdp")),
        _ => Ok(()),
    }
}

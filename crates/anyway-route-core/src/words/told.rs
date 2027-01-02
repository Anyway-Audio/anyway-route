// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

//! A screen in another language than English. The screens are made in English; what is drawn is
//! looked up here by that English, as [`super::parts`] finds an engine's sentence by its words,
//! and comes back in the language chosen. What is not known stays as it is, whole: a name, an
//! address, a sentence of an older or a newer engine. A text that is a name here is never
//! touched, even where it reads like a sentence (a channel named “Send”). Lines and facts in a row
//! are taken apart by the screen, which also sets a number's decimal sign (page/words.mjs).

use super::reader::{self, Case, Form, Language, Part, Sentence, ENGLISH, LANGUAGES};

/// A language's sentences, by their English.
pub struct Told {
    language: &'static Language,
    /// English, translation, English, translation ..., with U+0000 between them.
    sentences: String,
    names: String,
}

/// What stands in the places, by name.
pub(super) type Values<'a> = Vec<(&'a str, &'a str)>;

/// Takes `text` apart as `parts` say, a place as short as it can be.
fn fits<'a>(parts: &[Part<'a>], text: &'a str, values: &mut Values<'a>) -> bool {
    match parts {
        [] => text.is_empty(),
        [Part::Text(own), rest @ ..] => {
            let after = text.strip_prefix(own);
            after.is_some_and(|after| fits(rest, after, values))
        }
        // The last takes what is left.
        [Part::Place(name)] => {
            values.push((name, text));
            !text.is_empty()
        }
        // Another ends where what follows it stands. Two in a row could not be told apart.
        [Part::Place(name), rest @ ..] => {
            let Part::Text(next) = rest[0] else {
                return false;
            };
            let before = values.len();
            (1..text.len()).any(|end| {
                values.truncate(before);
                let Some((value, after)) = text.split_at_checked(end) else {
                    return false;
                };
                values.push((name, value));
                after.starts_with(next) && fits(rest, after, values)
            })
        }
    }
}

/// What stands in the places of `english`, if `text` is that sentence or one branch of its plural;
/// and how many bytes are the sentence's own words.
pub(super) fn values<'a>(english: &'a str, text: &'a str) -> Option<(Values<'a>, usize)> {
    // Most are another sentence, which is seen at once.
    let begins = &english[..english.find('{').unwrap_or(english.len())];
    if !text.starts_with(begins) {
        return None;
    }
    let sentence = Sentence::of(english).ok()?;
    sentence.branches().flatten().find_map(|(case, branch)| {
        let mut parts = Vec::new();
        let put = &mut |part| {
            parts.push(part);
            Some(())
        };
        reader::parts(branch, sentence.count, put).ok()?;
        let mut values = Values::new();
        if !fits(&parts, text, &mut values) {
            return None;
        }
        if let Some(name) = sentence.count {
            // A branch may say its number in words, or not at all.
            let given = values.iter().find(|v| v.0 == name);
            let n = given.map_or("1", |v| v.1);
            let one = matches!(case?, Case::Exactly(1) | Case::Form(Form::One));
            if !n.bytes().all(|b| b.is_ascii_digit()) || one != (n == "1") {
                return None;
            }
            values.push((name, "1"));
        }
        let own = parts.iter().map(|p| match p {
            Part::Text(t) => t.len(),
            Part::Place(_) => 0,
        });
        Some((values, own.sum()))
    })
}

impl Told {
    /// No language: everything stays as it is.
    pub const fn none() -> Told {
        Told {
            language: &ENGLISH,
            sentences: String::new(),
            names: String::new(),
        }
    }

    /// `sentences` is English, translation, English, translation ..., with U+0000 between them; so
    /// are `names`, those on this system, none of which is a sentence. A language that is not known (a
    /// test's) counts as English does.
    pub fn take(&mut self, tag: &str, sentences: &str, names: &str) {
        if let Some(language) = LANGUAGES.iter().find(|l| l.tag == tag) {
            self.language = language;
        }
        self.sentences = sentences.into();
        self.names = names.into();
    }

    /// `text` in the language; None where it stays as it is.
    pub fn say(&self, text: &str) -> Option<String> {
        if self.names.split('\0').any(|n| n == text) {
            return None;
        }
        // The sentence that says most itself fits best; one that says nothing is none.
        let (mut stand, mut most, mut own) = (Values::new(), 0, "");
        let mut texts = self.sentences.split('\0');
        while let (Some(english), Some(its)) = (texts.next(), texts.next()) {
            if let Some((v, size)) = values(english, text).filter(|v| v.1 > most) {
                (stand, most, own) = (v, size, its);
            }
        }
        if most == 0 {
            return None;
        }
        let value = |name: &str| stand.iter().find(|v| v.0 == name).map(|v| v.1);
        // A count of the sentence's, or how many a list names: `clocks_count`.
        let count = |name: &str| match name.strip_suffix("_count").and_then(value) {
            Some(list) => Some(list.split(',').count() as i64),
            None => value(name)?.parse().ok(),
        };
        let mut out = String::new();
        reader::read(own, self.language.plural, &count, &mut |part| {
            match part {
                Part::Text(t) => out.push_str(t),
                Part::Place(name) => {
                    let as_it_is = value(name)?;
                    let own = self.say(as_it_is);
                    let own = own.as_deref().unwrap_or(as_it_is);
                    // Apart, so that it cannot turn the words around it.
                    if self.language.right_to_left {
                        out.extend(["\u{2068}", own, "\u{2069}"]);
                    } else {
                        out.push_str(own);
                    }
                }
            }
            Some(())
        })
        .ok()?;
        Some(out)
    }
}

#[cfg(test)]
#[path = "told_tests.rs"]
mod tests;

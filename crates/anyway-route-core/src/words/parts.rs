// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

//! The numbers of a line that `entry!` made. Nobody writes them where the line is made: its words are
//! looked up in the table, so what is sent cannot differ from what is read. A line within a line
//! is a sentence of its own, and the words around it are looked up without it; only signs may be
//! left over. What a system says (`line::other`, a `String`) goes as it is ([`Said::as_it_is`]).

use super::table::ENGLISH;
use super::{message, Kind, Message, Said, AS_IT_IS, MESSAGES, NAMES, NAMES_MORE};
use crate::line::Seg;
use anyway_control_face::wire::{DetailEntry, PartEntry};
use std::sync::LazyLock;

/// Numbers and details as the face carries them.
pub(crate) fn part_entries(all: &[Said]) -> Vec<PartEntry> {
    let detail = |d: &super::Detail| DetailEntry {
        slot: d.slot,
        kind: d.kind,
        number: d.number,
        text: d.text.clone(),
    };
    let part = |said: &Said| PartEntry {
        message: said.message,
        details: said.details.iter().map(detail).collect(),
    };
    all.iter().map(part).collect()
}

enum Piece {
    Text(String),
    /// One place: several values where it is a list.
    Values(Vec<Seg>),
    Whole(Vec<Said>),
}

/// None where something of it is not in the table.
pub(crate) fn said(made: &[Seg]) -> Option<Vec<Said>> {
    // One sentence, whatever it was put together from.
    let mut pieces = Vec::new();
    as_one(made, &mut pieces);
    if let Some(Some(one)) = sentence(&pieces) {
        return Some(vec![one]);
    }
    pieces.clear();
    flat(made, &mut pieces);
    let mut out = Vec::new();
    let mut run = Vec::new();
    for piece in pieces {
        match piece {
            Piece::Whole(all) => {
                out.extend(sentence(&std::mem::take(&mut run))?);
                out.extend(all);
            }
            other => run.push(other),
        }
    }
    out.extend(sentence(&run)?);
    Some(out)
}

/// For whoever adds sentences: the shape of each that `made` lacks.
#[cfg(test)]
pub(super) fn lacks(made: &[Seg]) -> Vec<String> {
    if let [Seg::Other(text)] = made {
        if of_text(text).is_some() {
            return Vec::new();
        }
        return vec![format!("a String: {text}")];
    }
    let mut pieces = Vec::new();
    flat(made, &mut pieces);
    let runs = pieces.split(|p| matches!(p, Piece::Whole(_)));
    let runs = runs.filter(|run| sentence(run).is_none());
    runs.map(shape).collect()
}

/// What a text says that was made from words of ours before it came here, a `String`: read by the
/// words of the sentences. Nothing where it has no number.
pub(crate) fn of_plain(text: &str) -> Vec<Said> {
    let of = of_text(text);
    #[cfg(test)]
    if of.is_none() {
        super::without_number(&[Seg::Other(text.into())], text);
    }
    of.unwrap_or_default()
}

/// The most places looked at where a sentence may end.
const ENDS: usize = 32;

/// The sentences `text` is, one after another with signs between them, the longest first.
fn of_text(text: &str) -> Option<Vec<Said>> {
    let mut rest = text.trim_matches(SIGNS);
    let mut out = Vec::new();
    // Most are out at once: their words stand nowhere in it.
    let of = MESSAGES.iter().zip(ENGLISH).zip(WORDS.iter());
    let of = of.filter(|((m, _), words)| {
        m.number != AS_IT_IS && words.iter().all(|w| text.contains(w.as_str()))
    });
    let can_be: Vec<(&Message, &str)> = of.map(|((m, (_, e)), _)| (m, *e)).collect();
    while !rest.is_empty() {
        let ends = rest.char_indices().filter(|(at, c)| {
            let after = rest[at + c.len_utf8()..].chars().next();
            matches!(c, ',' | '.' | ':' | ';' | ')') && matches!(after, Some(' ' | ')' | ',' | ';'))
                || *c == ' ' && after == Some('(')
        });
        let mut ends: Vec<usize> = ends.map(|(at, _)| at).take(ENDS).collect();
        ends.push(rest.len());
        let found = ends
            .iter()
            .rev()
            .find_map(|end| Some((*end, by_words(&rest[..*end], &can_be)?)));
        let (end, said) = found?;
        out.push(said);
        rest = rest[end..].trim_matches(SIGNS);
    }
    Some(out).filter(|all| !all.is_empty())
}

/// The sentence that says most of `text` itself, of those it can be.
fn by_words(text: &str, can_be: &[(&Message, &str)]) -> Option<Said> {
    let text = text.trim_matches(SIGNS);
    let fits = can_be.iter().filter_map(|(m, english)| {
        let (values, own) = super::told::values(english.trim_matches(SIGNS), text)?;
        let mut said = Said::new(m.number);
        for (slot, place) in (0u8..).zip(m.places) {
            let value = values.iter().find(|v| v.0 == place.name)?.1;
            // An address or a path does not go on into the next sentence; what a system says may.
            let on = value.contains(". ") || value.contains("; ");
            if on && place.kind == Kind::Literal && place.name != "why" {
                return None;
            }
            said = match place.kind {
                Kind::Name if place.list => value.split(", ").fold(said, |s, n| s.name(slot, n)),
                Kind::Literal if place.list => {
                    value.split(", ").fold(said, |s, n| s.literal(slot, n))
                }
                Kind::Name => said.name(slot, value),
                Kind::Literal => said.literal(slot, value),
                Kind::Count => said.number(slot, Kind::Count, value.parse().ok()?),
                Kind::Duration => said.ns(slot, nanoseconds(value)?),
                Kind::Decimal => return None,
            };
        }
        let same = own > 2 && plain(&said.english()?) == plain(text);
        same.then_some((own, said))
    });
    fits.max_by_key(|(own, _)| *own).map(|(_, said)| said)
}

/// "1.30 s" and "45 ms", as `How::Len` writes them.
fn nanoseconds(text: &str) -> Option<i64> {
    let (n, unit) = text.split_once(' ')?;
    let of = if unit == "ms" { 1e6 } else { 1e9 };
    Some((n.parse::<f64>().ok()? * of).round() as i64)
}

/// The words and values of `made`, what stands in its lines too.
fn as_one(made: &[Seg], out: &mut Vec<Piece>) {
    for seg in made {
        match seg {
            Seg::Text(t) | Seg::Words(t) => out.push(Piece::Text(t.clone())),
            Seg::Other(t) => out.push(Piece::Whole(of_other(t))),
            Seg::Said(s) => out.push(Piece::Whole(vec![s.clone()])),
            Seg::Line(of) => match one_name(of) {
                Some(name) => out.push(Piece::Values(vec![name])),
                None => as_one(of, out),
            },
            Seg::List(all) => match values_of(all) {
                Some(values) => out.push(Piece::Values(values)),
                None => {
                    for (i, s) in all.iter().enumerate() {
                        out.push(Piece::Text(if i > 0 { ", " } else { "" }.into()));
                        as_one(std::slice::from_ref(s), out);
                    }
                }
            },
            value => out.push(Piece::Values(vec![value.clone()])),
        }
    }
}

/// The values of a list of nothing else.
fn values_of(all: &[Seg]) -> Option<Vec<Seg>> {
    let value = |s: &Seg| match s {
        Seg::Line(of) => one_name(of),
        Seg::Name(_) | Seg::Literal(_) | Seg::Count(_) => Some(s.clone()),
        _ => None,
    };
    all.iter().map(value).collect()
}

fn flat(made: &[Seg], out: &mut Vec<Piece>) {
    for seg in made {
        match seg {
            Seg::Text(t) => out.push(Piece::Text(t.clone())),
            Seg::Words(t) => out.push(match alone(t) {
                Some(said) => Piece::Whole(vec![said]),
                None => Piece::Text(t.clone()),
            }),
            Seg::Other(t) if t.trim().is_empty() => {}
            Seg::Other(t) => out.push(Piece::Whole(of_other(t))),
            Seg::Said(s) => out.push(Piece::Whole(vec![s.clone()])),
            Seg::Line(of) => match (one_name(of), said(of)) {
                (Some(name), _) => out.push(Piece::Values(vec![name])),
                // Nothing but signs: it is part of the words around it.
                (None, Some(all)) if !all.iter().all(only_names) => out.push(Piece::Whole(all)),
                _ => flat(of, out),
            },
            Seg::List(all) => match values_of(all) {
                Some(values) => out.push(Piece::Values(values)),
                // Sentences, one after another.
                None => all.iter().for_each(|s| flat(std::slice::from_ref(s), out)),
            },
            value => out.push(Piece::Values(vec![value.clone()])),
        }
    }
}

/// What came as a text: sentences of ours that were handed through it, or what a system says.
fn of_other(text: &str) -> Vec<Said> {
    of_text(text).unwrap_or_else(|| vec![Said::as_it_is(text)])
}

/// Words of ours that are a sentence by themselves: a headline, what to do.
fn alone(text: &str) -> Option<Said> {
    let text = text.trim_matches(SIGNS);
    let mut all = ENGLISH
        .iter()
        .filter(|(_, e)| e.trim_matches(SIGNS) == text);
    let (number, _) = all.find(|(n, _)| message(*n).is_some_and(|m| m.places.is_empty()))?;
    Some(Said::new(*number))
}

/// Names and no more: they belong to the words around them.
fn only_names(said: &Said) -> bool {
    matches!(said.message, NAMES | NAMES_MORE)
}

/// A line that is a value and no more, and a block with its receiver's name: "A (B)".
fn one_name(made: &[Seg]) -> Option<Seg> {
    let words = |s: &&Seg| !matches!(s, Seg::Text(t) if t.is_empty());
    let made: Vec<&Seg> = made.iter().filter(words).collect();
    match made[..] {
        [Seg::Line(of)] => one_name(of),
        [one @ (Seg::Name(_) | Seg::Literal(_))] => Some(one.clone()),
        [Seg::Text(open), one @ Seg::Name(_), Seg::Text(close)]
            if open == "\"" && close == open =>
        {
            Some(one.clone())
        }
        [a, Seg::Text(open), Seg::Name(b), Seg::Text(close)] if open == " (" && close == ")" => {
            let a = match a {
                Seg::Line(of) => one_name(of)?,
                a => (*a).clone(),
            };
            match a {
                Seg::Name(a) => Some(Seg::Name(format!("{a} ({b})"))),
                _ => None,
            }
        }
        _ => None,
    }
}

const SIGNS: &[char] = &[' ', ',', '.', ':', ';', '(', ')'];

/// The message whose English is what `run` says, but for the signs around it; nothing for signs alone.
fn sentence(run: &[Piece]) -> Option<Option<Said>> {
    let mut text = String::new();
    let mut values: Vec<&[Seg]> = Vec::new();
    for piece in run {
        match piece {
            Piece::Text(t) => text.push_str(t),
            Piece::Values(all) => {
                for (i, v) in all.iter().enumerate() {
                    text.push_str(if i > 0 { ", " } else { "" });
                    match v {
                        Seg::Name(t) | Seg::Literal(t) => text.push_str(t),
                        Seg::Count(n) => text.push_str(&n.to_string()),
                        Seg::Decimal(n) if *n < 0 => text.push('-'),
                        // Its digits are the sentence's.
                        _ => {}
                    }
                }
                values.push(all);
            }
            // Not one sentence.
            Piece::Whole(_) => return None,
        }
    }
    if values.is_empty() && text.trim_matches(SIGNS).is_empty() {
        return Some(None);
    }
    // A value that stands there twice is one place, or two that are equal now.
    let mut once: Vec<&[Seg]> = Vec::new();
    for v in &values {
        if !once.contains(v) {
            once.push(v);
        }
    }
    let found = find(&text, &values);
    let found = found.or_else(|| (once.len() < values.len()).then(|| find(&text, &once))?);
    found.map(Some)
}

/// The words of a run without a sentence, and what its places hold.
#[cfg(test)]
fn shape(run: &[Piece]) -> String {
    let kind = |v: &Seg| match v {
        Seg::Name(_) => "{n}",
        Seg::Literal(_) => "{l}",
        Seg::Count(_) => "{c}",
        _ => "{d}",
    };
    let one = |p: &Piece| match p {
        Piece::Text(t) => t.clone(),
        Piece::Values(all) if all.len() > 1 => {
            all.iter().map(kind).take(1).collect::<String>() + "*"
        }
        Piece::Values(all) => all.iter().map(kind).collect(),
        Piece::Whole(_) => "{said}".into(),
    };
    run.iter().map(one).collect()
}

fn find(text: &str, values: &[&[Seg]]) -> Option<Said> {
    let decimal = values.iter().any(|v| matches!(v, [Seg::Decimal(_)]));
    let bare = plain(text);
    MESSAGES
        .iter()
        .zip(WORDS.iter())
        .filter(|(m, _)| m.places.len() == values.len())
        // Most are out at their own words; the rest are written out and compared.
        .filter(|(_, words)| words.iter().all(|w| bare.contains(w.as_str())))
        .find_map(|(m, _)| {
            let mut said = Said::new(m.number);
            for (slot, (all, place)) in (0u8..).zip(values.iter().zip(m.places)) {
                let many = all.len() > 1 || matches!(all[..], [Seg::Count(_)]);
                if many && !place.list && place.kind == Kind::Literal && m.number != AS_IT_IS {
                    said = said.literal(slot, &in_a_row(all));
                    continue;
                }
                for v in *all {
                    said = match v {
                        Seg::Name(t) => said.name(slot, t),
                        Seg::Literal(t) => said.literal(slot, t),
                        Seg::Count(n) => said.number(slot, Kind::Count, *n),
                        Seg::Decimal(n) => said.number(slot, Kind::Decimal, *n),
                        _ => return None,
                    };
                }
            }
            if !message(m.number)?.takes(&said.details) {
                return None;
            }
            let english = said.english()?;
            let same = match decimal {
                false => bare == plain(&english),
                true => without_digits(text) == without_digits(&english),
            };
            same.then_some(said)
        })
}

/// "1, 2, 5": a list of any length, for a place that takes one text.
fn in_a_row(all: &[Seg]) -> String {
    let one = |v: &Seg| match v {
        Seg::Name(t) | Seg::Literal(t) => t.clone(),
        Seg::Count(n) => n.to_string(),
        _ => String::new(),
    };
    all.iter().map(one).collect::<Vec<_>>().join(", ")
}

/// The words of each of [`MESSAGES`], without its places and the signs around them: none of a plural.
static WORDS: LazyLock<Vec<Vec<String>>> = LazyLock::new(|| {
    let of = |english: &str| match english.contains(", plural,") {
        true => Vec::new(),
        false => {
            let words = english.split(['{', '}']).step_by(2);
            let words = words.flat_map(|w| w.trim_matches(SIGNS).split('"'));
            words.filter(|w| !w.is_empty()).map(String::from).collect()
        }
    };
    ENGLISH.iter().map(|(_, english)| of(english)).collect()
});

/// Without the signs around it, and without the marks that a name stands in in the English.
fn plain(text: &str) -> String {
    text.trim_matches(SIGNS).replace('"', "")
}

fn without_digits(text: &str) -> String {
    let words = |c: &char| !c.is_ascii_digit() && *c != '.';
    let text: String = text.chars().filter(words).collect();
    text.trim_matches(SIGNS).to_string()
}

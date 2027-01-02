// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

//! The numbers of a line that `entry!` made. Nobody writes them where the line is made: its words are
//! looked up in the table, so what is sent cannot differ from what is read. A line within a line
//! is a sentence of its own, and the words around it are looked up without it; only signs may be
//! left over. What a system says (`line::other`, a `String`) goes as it is ([`Said::as_it_is`]).

use super::table::ENGLISH;
use super::{message, Kind, Said, MESSAGES, NAMES, NAMES_MORE};
use crate::line::Seg;
use anyway_control_face::wire::{DetailEntry, PartEntry};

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
    let mut pieces = Vec::new();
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

/// What a text says that is words of ours and whole numbers, and maybe a name after ": "; nothing
/// where it has no number.
pub(crate) fn of_plain(text: &str) -> Vec<Said> {
    if let Some(one) = alone(text) {
        return vec![one];
    }
    let mut made = Vec::new();
    for run in text.split_inclusive(|c: char| !c.is_ascii_digit()) {
        let words = run.trim_start_matches(|c: char| c.is_ascii_digit());
        if let Ok(n) = run[..run.len() - words.len()].parse() {
            made.push(Seg::Count(n));
        }
        made.push(Seg::Text(words.into()));
    }
    said(&made)
        .or_else(|| {
            let (words, other) = text.split_once(": ")?;
            Some(vec![alone(words)?, Said::as_it_is(other)])
        })
        .unwrap_or_default()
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
            Seg::Other(t) => out.push(Piece::Whole(vec![Said::as_it_is(t)])),
            Seg::Said(s) => out.push(Piece::Whole(vec![s.clone()])),
            Seg::Line(of) => match (one_name(of), said(of)) {
                (Some(name), _) => out.push(Piece::Values(vec![name])),
                // Nothing but signs: it is part of the words around it.
                (None, Some(all)) if !all.iter().all(only_names) => out.push(Piece::Whole(all)),
                _ => flat(of, out),
            },
            Seg::List(all) => {
                let value = |s: &Seg| match s {
                    Seg::Line(of) => one_name(of),
                    Seg::Name(_) | Seg::Literal(_) | Seg::Count(_) => Some(s.clone()),
                    _ => None,
                };
                match all.iter().map(value).collect::<Option<Vec<Seg>>>() {
                    Some(values) => out.push(Piece::Values(values)),
                    // Sentences, one after another.
                    None => all.iter().for_each(|s| flat(std::slice::from_ref(s), out)),
                }
            }
            value => out.push(Piece::Values(vec![value.clone()])),
        }
    }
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
                        // Its digits are the sentence's.
                        _ => {}
                    }
                }
                values.push(all);
            }
            Piece::Whole(_) => {}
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
    find(&text, &values)
        .or_else(|| find(&text, &once))
        .map(Some)
}

fn find(text: &str, values: &[&[Seg]]) -> Option<Said> {
    let decimal = values.iter().any(|v| matches!(v, [Seg::Decimal(_)]));
    MESSAGES
        .iter()
        .filter(|m| m.places.len() == values.len())
        // Most are out at their first words; the rest are written out and compared.
        .filter(|m| begins(m.number, text))
        .find_map(|m| {
            let mut said = Said::new(m.number);
            for (slot, all) in (0u8..).zip(values) {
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
                false => plain(text) == plain(&english),
                true => without_digits(text) == without_digits(&english),
            };
            same.then_some(said)
        })
}

fn begins(number: u16, text: &str) -> bool {
    let of = ENGLISH.iter().find(|(n, _)| *n == number);
    let first = of
        .and_then(|(_, e)| e.split('{').next())
        .unwrap_or_default();
    let first = first.trim_start_matches(SIGNS).replace('"', "");
    let words = first.trim_end_matches(|c: char| !c.is_alphabetic());
    plain(text).starts_with(words)
}

/// Without the signs around it, and without the marks that a name stands in in the English.
fn plain(text: &str) -> String {
    text.trim_matches(SIGNS).replace('"', "")
}

fn without_digits(text: &str) -> String {
    let words = |c: &char| !c.is_ascii_digit() && *c != '.';
    let text: String = text.chars().filter(words).collect();
    text.trim_matches(SIGNS).to_string()
}

// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

//! What a sentence must keep, in English and in every other language.

use std::net::IpAddr;

use serde::Deserialize;

use crate::reader::{parts, Broken, Case, Form, Part, Plural, Sentence};
use crate::{Source, ABOUT, EN};

/// The most characters of a sentence, or of one form of it, where `about.json` names no other.
pub const ROOM: usize = 300;
/// How the key of a sentence begins that a screen alone shows (the apps, the page, and its panel of Dante devices).
/// What the engine sends by number: an alert, an event, a line of the history, a refusal.
pub const SENT: [&str; 4] = ["alert_", "event_", "history_", "refused_"];
pub const SCREEN: [&str; 3] = ["app_", "dante_", "page_"];
/// The most details a message has (`DETAILS_MAX` in the core).
const DETAILS_MAX: usize = 12;

/// What `about.json` says of a sentence.
#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct About {
    /// Of a sentence that the engine sends; one that a screen alone shows has none.
    pub number: Option<u16>,
    pub note: String,
    /// What stands in every language letter for letter.
    #[serde(default)]
    pub keep: Vec<String>,
    pub room: Option<usize>,
    pub places: Vec<Place>,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Place {
    pub name: String,
    pub kind: Kind,
    #[serde(default)]
    pub how: How,
    /// It stands in the English more than once.
    #[serde(default)]
    pub again: bool,
    pub example: Example,
}

impl Place {
    pub fn is_list(&self) -> bool {
        matches!(self.example, Example::List(_))
    }
}

/// The core's `words::Kind`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    Name,
    Literal,
    Count,
    Duration,
    Decimal,
}

/// The core's `words::How`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum How {
    #[default]
    Plain,
    Ms1,
    Us0,
    S0,
    Min0,
    Len,
    D1,
    D,
}

impl Kind {
    pub fn rust(self) -> String {
        format!("{self:?}")
    }
}

impl How {
    pub fn rust(self) -> String {
        format!("{self:?}")
    }
}

#[derive(Clone, Debug, Deserialize)]
#[serde(untagged)]
pub enum Example {
    Number(i64),
    Text(String),
    List(Vec<String>),
}

fn is_name(name: &str) -> bool {
    let ours = |c: char| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_';
    name.starts_with(|c: char| c.is_ascii_lowercase()) && name.chars().all(ours)
}

/// What is wrong with the English and what is said about it.
pub fn source(source: &Source) -> Vec<String> {
    let mut faults = Vec::new();
    for (key, _) in &source.english.0 {
        if source.about.get(key).is_none() {
            faults.push(format!("{ABOUT}: nothing about {key}"));
        }
    }
    for (i, (key, about)) in source.about.0.iter().enumerate() {
        let mut fault = |what: String| faults.push(format!("{key}: {what}"));
        let Some(english) = source.english.get(key) else {
            fault(format!("in {ABOUT}, and not in {EN}"));
            continue;
        };
        let of_screen = SCREEN.iter().any(|s| key.starts_with(s));
        let known = SENT.iter().any(|s| key.starts_with(s)) || of_screen;
        if !is_name(key) || !known {
            fault(format!(
                "a key is a to z, 0 to 9 and _, and so far begins with alert_, event_, history_, refused_, {}",
                SCREEN.join(" or ")
            ));
        }
        match about.number {
            None if of_screen => {
                let plain = |p: &Place| p.how == How::Plain && !p.is_list();
                let plural = Sentence::of(english).is_ok_and(|s| s.count.is_some());
                if plural && !key.starts_with("page_") || !about.places.iter().all(plain) {
                    fault("a screen's own sentence has plain places so far, and a plural only as page_".into());
                }
            }
            None => fault("the engine sends it, so it needs a number".into()),
            Some(_) if of_screen => {
                fault("a screen alone shows it, so it has no number".into());
            }
            Some(number) => {
                if number < 1000 {
                    fault("numbers begin at 1000".into());
                }
                let before = &source.about.0[..i];
                if before.iter().any(|(_, a)| a.number == about.number) {
                    fault(format!("another one has the number {number}"));
                }
            }
        }
        if about.note.trim().is_empty() {
            fault("a translator needs a note".into());
        }
        for what in places(&about.places) {
            fault(what);
        }
        for what in sentence(english, about, Plural::One, None) {
            fault(what);
        }
    }
    faults
}

fn places(places: &[Place]) -> Vec<String> {
    let mut faults = Vec::new();
    let mut details = 0;
    for (i, p) in places.iter().enumerate() {
        let name = &p.name;
        if !is_name(name) || places[..i].iter().any(|q| q.name == *name) {
            faults.push(format!("{name:?} is no name for a place, or there twice"));
        }
        let list = name.strip_suffix("_count");
        if list.is_some_and(|l| places.iter().any(|q| q.is_list() && q.name == l)) {
            faults.push(format!("{name} is how many entries that list has already"));
        }
        let (texts, suits) = match &p.example {
            Example::Number(_) => (1, !matches!(p.kind, Kind::Name | Kind::Literal)),
            Example::Text(_) => (1, matches!(p.kind, Kind::Name | Kind::Literal)),
            Example::List(l) => (l.len(), matches!(p.kind, Kind::Name | Kind::Literal)),
        };
        if !suits || texts == 0 {
            faults.push(format!("the example of {name} does not suit its kind"));
        }
        details += texts;
        let suits = match p.how {
            How::Plain => matches!(p.kind, Kind::Name | Kind::Literal | Kind::Count),
            How::D1 | How::D => p.kind == Kind::Decimal,
            _ => p.kind == Kind::Duration,
        };
        if !suits {
            faults.push(format!("the how of {name} does not suit its kind"));
        }
    }
    if details > DETAILS_MAX {
        faults.push(format!("more than {DETAILS_MAX} details"));
    }
    faults
}

/// What is wrong with a translation of `english`.
pub fn translation(english: &str, about: &About, plural: Plural, text: &str) -> Vec<String> {
    sentence(text, about, plural, Some(english))
}

fn why(broken: Broken) -> &'static str {
    match broken {
        Broken::Brace => "a brace is not opened, or not closed",
        Broken::Name => "between braces stands only a place's name, as {by}",
        Broken::Apostrophe => {
            "a straight apostrophe before a brace or # switches the place off: write \u{2019}"
        }
        Broken::Plural => "only a plural, and around the whole sentence",
        Broken::Form => "the forms are zero, one, two, few, many, other, and =0, =1 ...",
        Broken::Other => "a plural needs the form other",
        Broken::Unknown => "cannot be read",
    }
}

/// How a form is written.
fn case_name(case: Option<Case>) -> String {
    let form = |f| Form::ALL.iter().find(|(g, _)| *g == f).unwrap().1;
    match case {
        None => String::new(),
        Some(Case::Exactly(n)) => format!("={n}: "),
        Some(Case::Form(f)) => format!("{}: ", form(f)),
    }
}

/// `english`: None for the English itself.
fn sentence(text: &str, about: &About, plural: Plural, english: Option<&str>) -> Vec<String> {
    let mut faults = characters(text);
    let canonical = match canonical(text) {
        Ok(canonical) => canonical,
        Err(broken) => {
            faults.push(why(broken).into());
            return faults;
        }
    };
    if canonical.contains("''") {
        faults.push(why(Broken::Apostrophe).into());
    } else if canonical != text {
        faults.push(format!("to be written as {canonical}"));
    }
    let sentence = Sentence::of(text).expect("read just now");
    let lists = about.places.iter().filter(|p| p.is_list());
    let lists: Vec<String> = lists.map(|p| format!("{}_count", p.name)).collect();
    if let Some(count) = sentence.count {
        let named = about.places.iter().find(|p| p.name == count);
        if !named.map_or(lists.iter().any(|l| l == count), |p| p.kind == Kind::Count) {
            faults.push(format!("{count} is not a count"));
        }
    }
    let counted = english.and_then(|e| Sentence::of(e).ok()?.count);
    // Without a plural the number would stand beside one form for all.
    if sentence.count.is_none() && counted.is_some() && plural != Plural::Same {
        faults.push("the English has a plural: this needs one too".into());
    }
    if counted.is_some() && sentence.count.is_some() && sentence.count != counted {
        faults.push(format!(
            "the plural is about {}",
            counted.unwrap_or_default()
        ));
    }
    // The places that must be there: in the English every one there is, and in a translation
    // those that the English shows.
    let mut asked: Vec<String> = about.places.iter().map(|p| p.name.clone()).collect();
    if let Some(e) = english {
        let shown =
            Sentence::of(e).map(|s| s.branches().flatten().map(move |(_, b)| named(b, s.count)));
        let shown: Vec<&str> = shown.into_iter().flatten().flatten().collect();
        asked.extend(
            lists
                .iter()
                .filter(|l| shown.contains(&l.as_str()))
                .cloned(),
        );
    }
    let again = |name: &String| about.places.iter().any(|p| p.name == *name && p.again);
    let mut cases = Vec::new();
    for (case, branch) in sentence.branches().flatten() {
        let mut fault = |what: String| faults.push(format!("{}{what}", case_name(case)));
        if let Some(case) = case {
            if cases.contains(&case) {
                fault("there twice".into());
            }
            cases.push(case);
            if let Case::Form(f) = case {
                if !plural.forms().contains(&f) && !plural.may_lack(f) {
                    fault("this language does not have the form".into());
                }
            }
        }
        let here = named(branch, sentence.count);
        for name in &here {
            if !asked.iter().chain(&lists).any(|a| a == name) {
                fault(format!("there is no place {{{name}}}"));
            }
        }
        for name in &asked {
            let times = here.iter().filter(|h| *h == name).count();
            let spare = case.is_some_and(|c| plural.is_one_number(c))
                && sentence.count == Some(name.as_str());
            if times == 0 && !spare {
                fault(format!("{{{name}}} is missing"));
            }
            if times > 1 && english.is_none() && !again(name) {
                fault(format!("{{{name}}} is there twice"));
            }
        }
        for keep in about.keep.iter().filter(|k| !has(branch, k)) {
            fault(format!("{keep} must be there, letter for letter"));
        }
        if branch.trim() != branch || branch.is_empty() {
            fault("empty, or a space at an end".into());
        }
        let (long, room) = (branch.chars().count(), about.room.unwrap_or(ROOM));
        if long > room {
            fault(format!("{long} characters, and there is room for {room}"));
        }
        for option in options(branch) {
            if !english.is_none_or(|e| has(e, option)) {
                fault(format!("{option}: an option that is not in the English"));
            }
        }
        for address in addresses(branch) {
            let kept = about.keep.iter().any(|k| k.contains(address));
            if !kept && !english.is_some_and(|e| e.contains(address)) {
                fault(format!("{address}: an address that is not in the English"));
            }
        }
    }
    if sentence.count.is_some() {
        for f in plural
            .forms()
            .iter()
            .filter(|f| !cases.contains(&Case::Form(**f)))
        {
            let name = case_name(Some(Case::Form(*f)));
            faults.push(format!("{name}this language needs the form"));
        }
    }
    faults
}

/// The places in a branch.
fn named<'a>(branch: &'a str, count: Option<&'a str>) -> Vec<&'a str> {
    let mut all = Vec::new();
    let _ = parts(branch, count, &mut |part| {
        if let Part::Place(name) = part {
            all.push(name);
        }
        Some(())
    });
    all
}

/// Characters that no sentence may hold.
fn characters(text: &str) -> Vec<String> {
    let mut faults = Vec::new();
    for c in text.chars() {
        let bad = match c {
            '\u{2028}'..='\u{202e}' | '\u{2066}'..='\u{2069}' | '\u{feff}' => true,
            // Not seen, and no language of ours needs them.
            '\u{ad}' | '\u{2060}'..='\u{2065}' | '\u{206a}'..='\u{206f}' => true,
            '\u{fff9}'..='\u{fffb}' | '\u{e0000}'..='\u{e0fff}' => true,
            c => c.is_control(),
        };
        if bad {
            faults.push(format!("the character U+{:04X}", u32::from(c)));
        }
    }
    let entity = |after: &str| {
        let name = after.split_once(';').map(|(name, _)| name);
        name.is_some_and(|n| {
            !n.is_empty() && n.chars().all(|c| c.is_ascii_alphanumeric() || c == '#')
        })
    };
    if text.contains(['<', '>']) || text.split('&').skip(1).any(entity) {
        faults.push("no HTML: < and > and &name; are not taken".into());
    }
    faults.sort();
    faults.dedup();
    faults
}

/// Whether `keep` stands in `text`; an option (`--ptp-max-step`) not as a part of another.
fn has(text: &str, keep: &str) -> bool {
    let part = |c: char| c.is_ascii_alphanumeric() || matches!(c, '-' | '_');
    text.match_indices(keep).any(|(at, _)| {
        let (before, after) = (&text[..at], &text[at + keep.len()..]);
        !keep.starts_with('-') || !before.ends_with(part) && !after.starts_with(part)
    })
}

/// The options of a program in it, with a value given to one (`--ptp-max-step=0`): what a person may type.
fn options(text: &str) -> impl Iterator<Item = &str> {
    let words = text.split(|c: char| !(c.is_ascii_graphic()) || "(){},;:\"'".contains(c));
    let words = words.map(|w| w.trim_end_matches(['.', '!', '?']));
    words.filter(|w| w.starts_with("--") && w.len() > 2)
}

/// What a program could take for a web, mail or network address.
fn addresses(text: &str) -> Vec<&str> {
    let word = |c: char| c.is_ascii_alphanumeric() || ".-_:/@%?=&~+".contains(c);
    let words = text.split(|c| !word(c));
    let words = words.map(|w| w.trim_matches(['.', ':', '-', '?', '/']));
    let host = |w: &str| {
        w.split(['/', ':', '@']).any(|part| {
            let end = part.rsplit_once('.').filter(|(host, _)| !host.is_empty());
            end.is_some_and(|(_, e)| e.len() > 1 && e.bytes().all(|b| b.is_ascii_alphabetic()))
        })
    };
    let one = |w: &&str| {
        let ip = |w: &str| w.parse::<IpAddr>().is_ok();
        let without_port = w
            .rsplit_once(':')
            .is_some_and(|(at, _)| at.contains('.') && ip(at));
        w.contains("://") || w.starts_with("mailto:") || host(w) || ip(w) || without_port
    };
    words.filter(one).collect()
}

/// The one way a sentence is written in our files: `{count, plural, one {...} other {...}}`, with
/// `{count}` for `#` and one apostrophe for two. Other programs write the same in other ways.
pub fn canonical(text: &str) -> Result<String, Broken> {
    let sentence = Sentence::of(text)?;
    let mut out = String::new();
    let mut other = sentence.count.is_none();
    if let Some(count) = sentence.count {
        out.push_str(&format!("{{{count}, plural,"));
    }
    for branch in sentence.branches() {
        let (case, branch) = branch?;
        other |= case == Some(Case::Form(Form::Other));
        let (mut inside, mut text) = (String::new(), String::new());
        parts(branch, sentence.count, &mut |part| {
            match part {
                Part::Text(more) => text.push_str(more),
                Part::Place(name) => {
                    inside.push_str(&apostrophes(&std::mem::take(&mut text), true));
                    inside.push_str(&format!("{{{name}}}"));
                }
            }
            Some(())
        })?;
        inside.push_str(&apostrophes(&text, case.is_some()));
        match case {
            None => out.push_str(&inside),
            Some(_) => {
                let name = case_name(case);
                out.push_str(&format!(" {} {{{inside}}}", name.trim_end_matches(": ")));
            }
        }
    }
    if sentence.count.is_some() {
        out.push('}');
    }
    if other {
        Ok(out)
    } else {
        Err(Broken::Other)
    }
}

/// `text` with two apostrophes for one wherever one alone would be read as something else: beside
/// another, and at the end when a brace follows.
fn apostrophes(text: &str, brace: bool) -> String {
    let mut out = String::new();
    let mut rest = text;
    while let Some(at) = rest.find('\'') {
        out.push_str(&rest[..at]);
        let after = rest[at..].trim_start_matches('\'');
        let run = &rest[at..rest.len() - after.len()];
        out.push_str(run);
        if run.len() > 1 || brace && after.is_empty() {
            out.push_str(run);
        }
        rest = after;
    }
    out + rest
}

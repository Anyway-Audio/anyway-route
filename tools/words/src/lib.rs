// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

//! The sentences in `words/`: checked, and made into the core's table (`words/README.md`).

use std::collections::BTreeMap;

#[path = "../../../crates/anyway-route-core/src/words/reader.rs"]
pub mod reader;
#[path = "../../../crates/anyway-route-core/src/words/told.rs"]
pub mod told;

pub mod check;
pub mod exchange;
pub mod files;
pub mod inline;
#[cfg(test)]
mod tests;

use check::About;
use files::{fingerprint, Object};
use reader::{Language, ENGLISH, LANGUAGES};

/// Files by their path from the top of the repository.
pub type Files = BTreeMap<String, String>;

pub const EN: &str = "words/en.json";
pub const ABOUT: &str = "words/about.json";
pub const TABLE: &str = "crates/anyway-route-core/src/words/table.rs";
/// The sentences that a screen alone shows.
pub const OF_SCREEN: &str = "crates/anyway-route-core/src/words/screen.rs";
/// Ours alone: it neither goes to a translator nor comes from one.
pub const PIRATE: &str = "en-x-pirate";

pub fn file_of(tag: &str) -> String {
    format!("words/{tag}.json")
}

/// The English each translation was made from: `"<of the English> <of the translation>"`.
pub fn seen_of(tag: &str) -> String {
    format!("words/seen/{tag}.json")
}

/// What two of a language have in common stands in the file of the part before the hyphen.
fn common(tag: &str) -> Option<&str> {
    let (common, _) = tag.split_once('-')?;
    (common != ENGLISH.tag).then_some(common)
}

/// The language whose rules the file of `tag` keeps: `es` keeps those of `es-MX` and `es-ES`.
pub fn language(tag: &str) -> Option<&'static Language> {
    let named = LANGUAGES.iter().find(|l| l.tag == tag);
    named.or_else(|| LANGUAGES.iter().find(|l| common(l.tag) == Some(tag)))
}

/// What came of the files.
#[derive(Debug, Default)]
pub struct Made {
    /// What is to be written; empty while there are faults.
    pub files: Files,
    pub faults: Vec<String>,
    /// What a person may want to know; nothing is wrong.
    pub notes: Vec<String>,
}

/// The source: English, and what is said about it.
pub struct Source {
    pub english: Object<String>,
    pub about: Object<About>,
}

impl Source {
    pub fn read(files: &Files) -> Result<Source, Vec<String>> {
        let get = |path: &str| files.get(path).ok_or(vec![format!("{path}: not there")]);
        let source = Source {
            english: Object::read(EN, get(EN)?).map_err(|e| vec![e])?,
            about: Object::read(ABOUT, get(ABOUT)?).map_err(|e| vec![e])?,
        };
        let faults = check::source(&source);
        if faults.is_empty() {
            Ok(source)
        } else {
            Err(faults)
        }
    }

    /// What is wrong with `text` as the sentence `key` in the language of `tag`.
    pub fn faults(&self, tag: &str, key: &str, text: &str) -> Vec<String> {
        let (Some(english), Some(about)) = (self.english.get(key), self.about.get(key)) else {
            return vec![format!("{EN} has no such key")];
        };
        match language(tag) {
            Some(l) => check::translation(english, about, l.plural, text),
            None => vec!["not a language of ours (LANGUAGES in the core's words/reader.rs)".into()],
        }
    }
}

/// Whose English a translation was made from is still ours.
#[derive(Clone, Copy, PartialEq, Eq)]
enum State {
    Fits,
    /// The English has changed since: not shown.
    Old,
}

/// Every sentence of a file with its state, and the file of what was seen. A translation that was
/// itself changed was made from the English as it is now.
fn states(
    source: &Source,
    sentences: &Object<String>,
    seen: &Object<String>,
) -> (Vec<State>, String) {
    let mut all = Vec::new();
    let mut now = Object::default();
    for (key, text) in &sentences.0 {
        let own = fingerprint(text);
        let of = source
            .english
            .get(key)
            .map_or(String::new(), |e| fingerprint(e));
        let before = seen.get(key).and_then(|s| s.split_once(' '));
        let of = match before {
            Some((from, its)) if its == own => from.to_string(),
            _ => of,
        };
        let fits = source
            .english
            .get(key)
            .is_some_and(|e| fingerprint(e) == of);
        all.push(if fits { State::Fits } else { State::Old });
        now.0.push((key.clone(), format!("{of} {own}")));
    }
    (all, now.write())
}

/// The languages as the page fetches them: `words-<tag>.json`, each sentence with its English, by
/// which the page finds it (the core's `words/told.rs`). What only the app says is left out.
pub fn page(files: &Files) -> Result<Files, Vec<String>> {
    let (source, languages) = read(files)?.0;
    let mut out = Files::new();
    let sources: Vec<&String> = files
        .iter()
        .filter(|f| inline::counted(f.0))
        .map(|f| f.1)
        .collect();
    let drawn = |key: &str| {
        let name = key.to_uppercase();
        !key.starts_with("app_") || sources.iter().any(|s| s.contains(&name))
    };
    for (tag, all) in languages {
        let l = language(tag).unwrap_or(&ENGLISH);
        let dir = if l.right_to_left { "rtl" } else { "ltr" };
        let rows: Vec<String> = (source.english.0.iter())
            .filter(|(key, _)| drawn(key))
            .filter_map(|(key, english)| {
                let row = (english, all.get(key)?);
                Some(serde_json::to_string(&row).expect("texts"))
            })
            .collect();
        let text = format!(
            "{{\"dir\":{dir:?},\"decimal\":\"{}\",\"sentences\":[\n{}\n]}}\n",
            l.decimal,
            rows.join(",\n")
        );
        out.insert(format!("words-{tag}.json"), text);
    }
    Ok(out)
}

/// The source, and each language built in with the sentences it shows; and what came of reading
/// them.
type Read = (
    (Source, Vec<(&'static str, BTreeMap<String, String>)>),
    Made,
);

fn read(files: &Files) -> Result<Read, Vec<String>> {
    let mut made = Made::default();
    let source = Source::read(files)?;
    // The sentences to be shown, by file.
    let mut fit: BTreeMap<&str, BTreeMap<String, String>> = BTreeMap::new();
    for path in files.keys() {
        let tag = path
            .strip_prefix("words/")
            .and_then(|p| p.strip_suffix(".json"));
        let Some(tag) = tag.filter(|t| !t.contains('/') && !["en", "about"].contains(t)) else {
            continue;
        };
        let read = Object::<String>::read(path, &files[path]);
        let seen = files
            .get(&seen_of(tag))
            .map(|s| Object::read(&seen_of(tag), s));
        let (sentences, seen) = match (read, seen.transpose()) {
            (Ok(sentences), Ok(seen)) => (sentences, seen.unwrap_or_default()),
            (read, seen) => {
                made.faults.extend(read.err());
                made.faults.extend(seen.err());
                continue;
            }
        };
        let (states, now) = states(&source, &sentences, &seen);
        let fits = fit.entry(tag).or_default();
        for ((key, text), state) in sentences.0.iter().zip(states) {
            let known = source.english.get(key).is_some();
            if known && state == State::Old {
                made.notes.push(format!(
                    "{path}: {key}: the English has changed since, so English is shown: \
                     translate it again, or scripts/words.sh same {tag} {key}"
                ));
                continue;
            }
            let faults = source.faults(tag, key, text);
            let said = faults.iter().map(|f| format!("{path}: {key}: {f}"));
            made.faults.extend(said);
            fits.insert(key.clone(), text.clone());
        }
        made.files.insert(seen_of(tag), now);
    }
    // A record whose language is gone says nothing any more.
    for path in files.keys().filter(|p| p.starts_with("words/seen/")) {
        if !made.files.contains_key(path) && made.faults.is_empty() {
            made.faults
                .push(format!("{path}: its language has no file; take it away"));
        }
    }
    let mut languages = Vec::new();
    for l in LANGUAGES.iter().filter(|l| **l != ENGLISH) {
        let mut all = common(l.tag)
            .and_then(|c| fit.get(c))
            .cloned()
            .unwrap_or_default();
        all.extend(fit.get(l.tag).cloned().unwrap_or_default());
        if all.is_empty() {
            continue;
        }
        let missing = source.english.0.len() - all.len();
        if missing > 0 {
            made.notes.push(format!("{}: {missing} in English", l.tag));
        }
        // A screen finds a sentence by its English, so that two with one English can have but one
        // translation there.
        let mut first: BTreeMap<&str, &str> = BTreeMap::new();
        for (key, english) in &source.english.0 {
            let before = first.entry(english).or_insert(key);
            if all.get(*before) != all.get(key) {
                made.notes.push(format!(
                    "{}: {key} and {before} are the same in English: a screen shows both as {before}",
                    l.tag
                ));
            }
        }
        languages.push((l.tag, all));
    }
    Ok(((source, languages), made))
}

/// Checks everything, and makes the table and the files of what was seen.
pub fn make(files: &Files) -> Made {
    let ((source, languages), mut made) = match read(files) {
        Ok(read) => read,
        Err(faults) => {
            return Made {
                faults,
                ..Made::default()
            }
        }
    };
    made.files.insert(TABLE.into(), table(&source, &languages));
    made.files
        .insert(OF_SCREEN.into(), of_screen(&source, &languages));
    match inline::count(files) {
        Ok((now, more)) => {
            made.files.insert(inline::INLINE.into(), now);
            made.faults.extend(more);
        }
        Err(fault) => made.faults.push(fault),
    }
    if !made.faults.is_empty() {
        made.files.clear();
    }
    made
}

/// Rust's own way to write a text; what would not be seen in it is escaped.
fn quoted(text: &str) -> String {
    let mut out = String::from("\"");
    for c in text.chars() {
        match c {
            '"' | '\\' => out.extend(['\\', c]),
            '\u{200b}'..='\u{200f}' | '\u{61c}' | '\u{a0}' | '\u{202f}' => {
                out.extend(c.escape_unicode());
            }
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

fn table(source: &Source, languages: &[(&str, BTreeMap<String, String>)]) -> String {
    let of = |(key, about): &'_ (String, About)| Some((key.clone(), about.clone(), about.number?));
    let mut numbered: Vec<(String, About, u16)> = source.about.0.iter().filter_map(of).collect();
    numbered.sort_by_key(|(_, _, number)| *number);
    let mut out = String::from(
        "// SPDX-License-Identifier: AGPL-3.0-or-later\n\
         // Copyright (C) 2026 Chase Fiore\n\n\
         //! Made from words/*.json by scripts/words.sh: change those, not this.\n\n\
         use super::{How, Kind, Message, Place};\n\n\
         /// Every message, in the order of the numbers.\n\
         pub const MESSAGES: &[Message] = &[\n",
    );
    for (key, about, number) in &numbered {
        out.push_str(&format!(
            "    // {key}\n    Message {{\n        number: {number},\n"
        ));
        out.push_str("        places: &[\n");
        for p in &about.places {
            let (kind, how) = (p.kind.rust(), p.how.rust());
            let list = p.is_list();
            out.push_str(&format!(
                "            Place {{ name: {:?}, kind: Kind::{kind}, how: How::{how}, list: {list} }},\n",
                p.name
            ));
        }
        out.push_str("        ],\n    },\n");
    }
    out.push_str("];\n");
    let mut sentences = |name: &str, get: &dyn Fn(&str) -> Option<String>| {
        out.push_str(&format!("\npub const {name}: &[(u16, &str)] = &[\n"));
        for (key, _, number) in &numbered {
            if let Some(text) = get(key) {
                out.push_str(&format!("    ({number}, {}),\n", quoted(&text)));
            }
        }
        out.push_str("];\n");
    };
    sentences("ENGLISH", &|key| source.english.get(key).cloned());
    let name = |tag: &str| tag.replace('-', "_").to_uppercase();
    for (tag, all) in languages {
        sentences(&name(tag), &|key| all.get(key).cloned());
    }
    out.push_str("\n/// The languages built in, by tag.\n");
    out.push_str("pub const LANGUAGES: &[(&str, &[(u16, &str)])] = &[\n");
    for (tag, _) in languages {
        out.push_str(&format!("    ({tag:?}, {}),\n", name(tag)));
    }
    out.push_str("];\n");
    out
}

/// Each a constant of its own, so that a program holds only those it shows; the other languages in a
/// list, by key, until a screen has a choice of language.
fn of_screen(source: &Source, languages: &[(&str, BTreeMap<String, String>)]) -> String {
    let mut out = String::from(
        "// SPDX-License-Identifier: AGPL-3.0-or-later\n\
         // Copyright (C) 2026 Chase Fiore\n\n\
         //! Made from words/*.json by scripts/words.sh: change those, not this.\n\n",
    );
    let about = |key: &str| source.about.get(key);
    let mut keys = Vec::new();
    for (key, text) in &source.english.0 {
        if about(key).is_some_and(|a| a.number.is_none()) {
            keys.push(key);
            // The page finds it by its English; nothing fills it in the core.
            if reader::Sentence::of(text).is_ok_and(|s| s.count.is_some()) {
                continue;
            }
            let name = key.to_uppercase();
            out.push_str(&format!("pub const {name}: &str = {};\n", quoted(text)));
        }
    }
    out.push_str("\n/// By tag, then by key.\n");
    out.push_str("pub const LANGUAGES: &[(&str, &[(&str, &str)])] = &[\n");
    for (tag, all) in languages {
        out.push_str(&format!("    ({tag:?}, &[\n"));
        for key in &keys {
            if let Some(text) = all.get(*key) {
                out.push_str(&format!("        ({key:?}, {}),\n", quoted(text)));
            }
        }
        out.push_str("    ]),\n");
    }
    out.push_str("];\n");
    out
}

/// A person has looked: the translation of `key` still says what the English says now. `tag` may
/// be `all`. Answers the files to write.
pub fn same(files: &Files, tag: &str, key: &str) -> Result<Files, String> {
    let source = Source::read(files).map_err(|f| f.join("\n"))?;
    let english = source
        .english
        .get(key)
        .ok_or(format!("{EN} has no {key}"))?;
    let mut out = Files::new();
    let tags = files
        .keys()
        .filter_map(|p| p.strip_prefix("words/seen/")?.strip_suffix(".json"));
    for t in tags.filter(|t| tag == "all" || *t == tag) {
        let sentences = files
            .get(&file_of(t))
            .ok_or(format!("{}: not there", file_of(t)))?;
        let sentences = Object::<String>::read(&file_of(t), sentences)?;
        let Some(text) = sentences.get(key) else {
            continue;
        };
        let mut seen = Object::<String>::read(&seen_of(t), &files[&seen_of(t)])?;
        let faults = source.faults(t, key, text);
        if !faults.is_empty() {
            return Err(format!("{}: {key}: {}", file_of(t), faults.join("; ")));
        }
        seen.set(
            key,
            format!("{} {}", fingerprint(english), fingerprint(text)),
        );
        out.insert(seen_of(t), seen.write());
    }
    if out.is_empty() {
        return Err(format!("no translation of {key} in {tag}"));
    }
    Ok(out)
}

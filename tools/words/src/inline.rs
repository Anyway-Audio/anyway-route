// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

//! What the page's sources say that stands in no language file. The page and the core's views hold
//! their English where it is used; a text that is a sentence of `words/en.json`, letter for letter
//! and with its places where they are, is found there when another language is shown. One that is
//! not counts here, and the count of a file may only fall (`words/inline.txt`).
//!
//! What a sentence is, is guessed from its look: two words, or one with a capital. A few that count
//! are none (a method's name, a state off the wire); single small words are not seen here, but by the
//! scene "words" of page/tests/e2e.mjs.

use std::collections::BTreeSet;

use crate::reader::Sentence;
use crate::{files::Object, Files, EN};

/// How many stand in each file.
pub const INLINE: &str = "words/inline.txt";

/// A text in a source: where, and with `{}` for each place.
#[derive(Debug, PartialEq, Eq)]
pub struct Text {
    pub line: usize,
    pub text: String,
    /// What the source puts in each place.
    pub places: Vec<String>,
}

impl Text {
    /// As it could stand in `words/en.json`: each place named after what the source puts there.
    pub fn sentence(&self) -> String {
        let mut names: Vec<String> = Vec::new();
        let mut out = String::new();
        for (i, part) in self.text.split("{}").enumerate() {
            if i > 0 {
                let from = self.places.get(i - 1).map_or("", String::as_str);
                let mut name = named(from);
                let same = names
                    .iter()
                    .filter(|n| n.trim_end_matches(char::is_numeric) == name);
                let n = same.count();
                if n > 0 {
                    name.push_str(&(n + 1).to_string());
                }
                out.push_str(&format!("{{{name}}}"));
                names.push(name);
            }
            out.push_str(part);
        }
        out
    }
}

/// The last name in an expression: `p.identity.name` is a `name`.
fn named(from: &str) -> String {
    let word = |w: &&str| w.starts_with(|c: char| c.is_ascii_alphabetic()) && w.len() > 1;
    let plain = from.split(['(', '?']).next().unwrap_or_default();
    let words = |s| str::split(s, |c: char| !c.is_ascii_alphanumeric() && c != '_');
    let last = words(plain).rfind(word);
    let mut out = String::new();
    for c in last.unwrap_or("value").chars() {
        if c.is_ascii_uppercase() && !out.is_empty() {
            out.push('_');
        }
        out.push(c.to_ascii_lowercase());
    }
    out.trim_end_matches(|c: char| c.is_numeric() || c == '_')
        .into()
}

/// Each place of a sentence as `{}`.
fn bare(sentence: &str) -> String {
    let mut out = String::new();
    let mut open = 0;
    for c in sentence.chars() {
        match c {
            '{' => {
                if open == 0 {
                    out.push_str("{}");
                }
                open += 1;
            }
            '}' => open -= 1,
            c if open == 0 => out.push(c),
            _ => {}
        }
    }
    out
}

/// Every English sentence as a source would hold it.
fn known(files: &Files) -> Result<BTreeSet<String>, String> {
    let text = files.get(EN).ok_or(format!("{EN}: not there"))?;
    let mut out = BTreeSet::new();
    for (key, english) in &Object::<String>::read(EN, text)?.0 {
        let sentence = Sentence::of(english).map_err(|e| format!("{EN}: {key}: {e:?}"))?;
        for (_, branch) in sentence.branches().flatten() {
            let bare = bare(branch);
            // “Output: {what}” is put together from “Output: ” and what follows it.
            out.extend(bare.strip_suffix(": {}").map(|before| format!("{before}:")));
            out.insert(bare);
        }
    }
    Ok(out)
}

fn looks_like_one(text: &str) -> bool {
    let words = text.replace("{}", " ");
    let words: Vec<&str> = words.split_whitespace().collect();
    let letters = |w: &str| w.chars().filter(|c| c.is_alphabetic()).count();
    let word = |w: &&&str| {
        let w = w.trim_matches(|c: char| !c.is_alphanumeric());
        letters(w) >= 2
            && w.chars()
                .all(|c| c.is_alphanumeric() || "’'-/.".contains(c))
    };
    if text.contains(['<', '>', '=', '\\', '#', '$']) && !text.contains(". ") {
        return false;
    }
    let capital = |w: &str| {
        let mut c = w.chars();
        c.next().is_some_and(char::is_uppercase)
            && c.clone().next().is_some()
            && c.all(|c| c.is_lowercase() || ".,:…?".contains(c))
    };
    match words.iter().filter(word).count() {
        0 => false,
        1 => words.iter().any(|w| capital(w)) || text.contains("{}") && text.contains(' '),
        _ => true,
    }
}

/// What stands before a text that is none: a class, a selector, an event, a value's name.
const NO_TEXT: &[&str] = &[
    "el(\"",
    "querySelector(",
    "querySelectorAll(",
    "closest(",
    "matches(",
    "className = ",
    "Listener(",
    "$(",
    ".expect(",
    "panic!(",
    "assert!(",
    "unreachable!(",
    "import(",
    "from ",
    "dataset.kind = ",
    "matchMedia(",
    "new Error(",
    "has(",
    "split(",
    "includes(",
    "doc = ",
];

fn said(before: &str, text: &str) -> bool {
    let before = before.trim_end_matches(char::is_whitespace);
    // el("p", "quiet", …): the second is a class.
    let class = before.ends_with(',')
        && before.rfind("el(").is_some_and(|at| {
            let args = &before[at..];
            args.matches(',').count() == 1 && args.len() < 24
        });
    let call = NO_TEXT
        .iter()
        .any(|n| n.starts_with("el") && before.ends_with("el(") || before.ends_with(n.trim_end()));
    !class && !call && looks_like_one(text)
}

/// The texts of a source in Rust (`js` false) or JavaScript.
pub fn texts(source: &str, js: bool) -> Vec<Text> {
    let source = match source.find("\nmod tests {") {
        Some(at) if !js => &source[..at],
        _ => source,
    };
    let mut out = Vec::new();
    let c: Vec<char> = source.chars().collect();
    scan(&c, 0, js, 0, &mut out);
    out
}

/// Reads code from `at` to the end, or to the brace that closes `inside` of a template; answers
/// where it ended.
fn scan(c: &[char], mut at: usize, js: bool, inside: usize, out: &mut Vec<Text>) -> usize {
    let mut open = 0;
    let mut code = String::new();
    while at < c.len() {
        let here = c[at];
        let next = c.get(at + 1).copied().unwrap_or(' ');
        match here {
            '/' if next == '/' => {
                while at < c.len() && c[at] != '\n' {
                    at += 1;
                }
                continue;
            }
            '/' if next == '*' => {
                at += 2;
                while at + 1 < c.len() && !(c[at] == '*' && c[at + 1] == '/') {
                    at += 1;
                }
                at += 2;
                continue;
            }
            // A pattern, not a division.
            '/' if js
                && code
                    .trim_end()
                    .chars()
                    .last()
                    .is_none_or(|b| "(,=:[!&|?{};>".contains(b)) =>
            {
                let mut set = false;
                at += 1;
                while at < c.len() && (set || c[at] != '/') && c[at] != '\n' {
                    match c[at] {
                        '\\' => at += 1,
                        '[' => set = true,
                        ']' => set = false,
                        _ => {}
                    }
                    at += 1;
                }
                code.push('/');
            }
            // r#"…"#: nothing in it is special, and none is a sentence.
            'r' if !js && next == '#' && c.get(at + 2) == Some(&'"') => {
                at += 3;
                while at + 1 < c.len() && !(c[at] == '"' && c[at + 1] == '#') {
                    at += 1;
                }
                at += 1;
            }
            // A character, or a lifetime.
            '\'' if !js => {
                code.push('\'');
                if next == '\\' {
                    at += 3;
                    while at < c.len() && c[at] != '\'' {
                        at += 1;
                    }
                } else if c.get(at + 2) == Some(&'\'') {
                    at += 2;
                }
            }
            '"' | '\'' | '`' => {
                let (from, before) = (at, code.clone());
                let mut text = String::new();
                let mut places: Vec<String> = Vec::new();
                at += 1;
                while at < c.len() && c[at] != here {
                    match c[at] {
                        '\\' if c.get(at + 1) == Some(&'\n') => {
                            at += 1;
                            while c.get(at + 1).is_some_and(|c| c.is_whitespace()) {
                                at += 1;
                            }
                        }
                        '\\' => {
                            at += 1;
                            match c.get(at) {
                                Some('n' | 't') => text.push('\n'),
                                Some(q @ ('"' | '\'' | '`')) => text.push(*q),
                                _ => text.push('\\'),
                            }
                        }
                        '$' if here == '`' && c.get(at + 1) == Some(&'{') => {
                            let from = at + 2;
                            at = scan(c, from, js, inside + 1, out);
                            places.push(c[from..at.min(c.len())].iter().collect());
                            text.push_str("{}");
                        }
                        '{' if !js && is_place(&c[at + 1..]) => {
                            let from = at + 1;
                            while at < c.len() && c[at] != '}' {
                                at += 1;
                            }
                            places.push(c[from..at].iter().take_while(|c| **c != ':').collect());
                            text.push_str("{}");
                        }
                        one => text.push(one),
                    }
                    at += 1;
                }
                let before: String = before.chars().rev().take(60).collect();
                let before: String = before.chars().rev().collect();
                // Each line is found by itself.
                let mut places = places.into_iter();
                for text in text.split('\n') {
                    let places = places.by_ref().take(text.matches("{}").count()).collect();
                    if said(&before, text) {
                        let line = c[..from].iter().filter(|c| **c == '\n').count() + 1;
                        let text = text.trim().to_string();
                        out.push(Text { line, text, places });
                    }
                }
                code.push('"');
            }
            '{' => {
                open += 1;
                code.push('{');
            }
            '}' if inside > 0 && open == 0 => return at,
            '}' => {
                open -= 1;
                code.push('}');
            }
            one => code.push(one),
        }
        at += 1;
    }
    at
}

/// Whether a `{` in a text begins a place.
fn is_place(after: &[char]) -> bool {
    let end = after.iter().position(|c| "{}\"\\ ".contains(*c));
    end.is_some_and(|at| after[at] == '}')
}

/// The texts of the page's own document.
pub fn html(source: &str) -> Vec<Text> {
    let mut out = Vec::new();
    for (i, line) in source.lines().enumerate() {
        let mut add = |text: &str| {
            let text = text.trim();
            let word = text.chars().filter(|c| c.is_alphabetic()).count() > 1;
            if word && !text.contains(['<', '>', '{']) {
                out.push(Text {
                    line: i + 1,
                    text: text.into(),
                    places: Vec::new(),
                });
            }
        };
        if line.contains('<') || line.contains('>') {
            for part in line.split('>').skip(1) {
                add(part.split('<').next().unwrap_or_default());
            }
        }
        for name in [" aria-label=\"", " title=\"", " alt=\"", " placeholder=\""] {
            for part in line.split(name).skip(1) {
                add(part.split('"').next().unwrap_or_default());
            }
        }
    }
    out
}

/// Whether the sentences of `path` are counted.
pub fn counted(path: &str) -> bool {
    let view = path.strip_prefix("crates/anyway-route-core/src/view");
    let view = view.is_some_and(|p| {
        p.ends_with(".rs")
            && !["tests", "fixtures", "sample", "listen"]
                .iter()
                .any(|n| p.contains(n))
    });
    let page = path.strip_prefix("page/");
    view || page.is_some_and(|p| !p.contains('/') && (p.ends_with(".mjs") || p == "index.html"))
}

/// What stands in no language file, by path.
pub fn inline(files: &Files) -> Result<Vec<(String, Vec<Text>)>, String> {
    let known = known(files)?;
    let mut out = Vec::new();
    for (path, source) in files.iter().filter(|(p, _)| counted(p)) {
        let mut all = match path.ends_with(".html") {
            true => html(source),
            false => texts(source, path.ends_with(".mjs")),
        };
        all.retain(|t| !known.contains(&t.text));
        out.push((path.clone(), all));
    }
    Ok(out)
}

/// `words/inline.txt` as it is now; and what is said of a file that has more than it had.
pub fn count(files: &Files) -> Result<(String, Vec<String>), String> {
    let before = files.get(INLINE).map_or("", String::as_str);
    let allowed = |path: &str| {
        let line = before
            .lines()
            .find_map(|l| l.strip_suffix(path)?.trim().parse().ok());
        line.unwrap_or(0usize)
    };
    let mut now = String::from(
        "# Texts of the page that look like sentences and stand in no language file (scripts/words.sh inline\n\
         # lists them). A number may only fall.\n",
    );
    let mut more = Vec::new();
    for (path, texts) in inline(files)? {
        if texts.len() > allowed(&path) && !before.is_empty() {
            more.push(format!(
                "{path}: {} sentences stand in no language file, {} did: add the new ones to {EN} \
                 and words/about.json (scripts/words.sh inline {path} lists them)",
                texts.len(),
                allowed(&path)
            ));
        }
        if !texts.is_empty() {
            now.push_str(&format!("{:4} {path}\n", texts.len()));
        }
    }
    Ok((now, more))
}

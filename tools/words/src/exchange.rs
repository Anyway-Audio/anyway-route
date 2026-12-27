// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

//! To a translator and back: XLIFF 1.2, which every translation program reads, and JSON as a
//! translation platform writes it. What comes back is checked like everything else; a sentence
//! with a fault is left out and named, and the others are taken.

use serde_json::Value;

use crate::check::{canonical, Example, Kind};
use crate::files::{fingerprint, Object};
use crate::reader::{Form, ENGLISH};
use crate::{file_of, language, seen_of, Files, Source, PIRATE};

/// A translation that came back.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Unit {
    pub key: String,
    /// The English it was made from, where the file says it.
    pub english: Option<String>,
    pub text: String,
}

fn may_travel(tag: &str) -> Result<(), String> {
    if tag == ENGLISH.tag || tag == PIRATE {
        return Err(format!("{tag} is written here, never by a translator"));
    }
    if language(tag).is_none() {
        return Err(format!("{tag} is not a language of ours"));
    }
    Ok(())
}

/// A file's text, whichever of the usual encodings a program saved it in.
pub fn decode(bytes: &[u8]) -> Result<String, String> {
    let wide = |of: fn([u8; 2]) -> u16| {
        let units: Vec<u16> = bytes[2..]
            .chunks(2)
            .map(|b| of([b[0], *b.get(1).unwrap_or(&0)]))
            .collect();
        String::from_utf16(&units).map_err(|e| e.to_string())
    };
    match bytes {
        [0xff, 0xfe, ..] => wide(u16::from_le_bytes),
        [0xfe, 0xff, ..] => wide(u16::from_be_bytes),
        _ => {
            let text = std::str::from_utf8(bytes).map_err(|e| e.to_string())?;
            Ok(text.strip_prefix('\u{feff}').unwrap_or(text).to_string())
        }
    }
}

/// Everything there is to translate into the language of `tag`, with what there is of it.
pub fn write_xliff(files: &Files, tag: &str) -> Result<String, String> {
    may_travel(tag)?;
    let source = Source::read(files).map_err(|f| f.join("\n"))?;
    let read = |path: String| match files.get(&path) {
        Some(text) => Object::<String>::read(&path, text),
        None => Ok(Object::default()),
    };
    let (there, seen) = (read(file_of(tag))?, read(seen_of(tag))?);
    let forms = language(tag).map_or(&[][..], |l| l.plural.forms());
    let forms: Vec<&str> = Form::ALL
        .iter()
        .filter(|(f, _)| forms.contains(f))
        .map(|(_, n)| *n)
        .collect();
    let forms = forms.join(", ");
    let mut out = format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n\
         <xliff version=\"1.2\" xmlns=\"urn:oasis:names:tc:xliff:document:1.2\">\n\
         \x20 <file original=\"words\" source-language=\"en\" target-language=\"{tag}\" datatype=\"plaintext\">\n\
         \x20   <body>\n"
    );
    for (key, english) in &source.english.0 {
        let about = source.about.get(key).ok_or(key.clone())?;
        let mut notes = vec![about.note.clone()];
        for p in &about.places {
            let example = match &p.example {
                Example::Text(t) => format!(", such as {t}"),
                Example::List(l) => format!(
                    ", such as {}; {{{}_count}} is how many",
                    l.join(", "),
                    p.name
                ),
                Example::Number(_) => String::new(),
            };
            let what = match p.kind {
                Kind::Name => "a name",
                Kind::Literal => "an identity or address",
                Kind::Count => "a whole number",
                Kind::Duration => "a time with its unit",
                Kind::Decimal => "a number",
            };
            notes.push(format!("{{{}}}: {what}{example}.", p.name));
        }
        if english.contains(", plural,") {
            notes.push(format!("Plural forms of this language: {forms}."));
        }
        if !about.keep.is_empty() {
            notes.push(format!("Letter for letter: {}.", about.keep.join(", ")));
        }
        let text = there.get(key).map_or("", |t| t);
        let fits = seen
            .get(key)
            .is_some_and(|s| s.starts_with(&fingerprint(english)));
        let state = match (text, fits) {
            ("", _) => "needs-translation",
            (_, true) => "translated",
            _ => "needs-review-translation",
        };
        let notes: Vec<String> = notes
            .iter()
            .map(|n| format!("        <note>{}</note>\n", escape(n)))
            .collect();
        out.push_str(&format!(
            "      <trans-unit id=\"{key}\" resname=\"{key}\" xml:space=\"preserve\">\n\
             \x20       <source>{}</source>\n\
             \x20       <target state=\"{state}\">{}</target>\n{}\
             \x20     </trans-unit>\n",
            escape(english),
            escape(text),
            notes.concat()
        ));
    }
    Ok(out + "    </body>\n  </file>\n</xliff>\n")
}

fn escape(text: &str) -> String {
    let text = text.replace('&', "&amp;").replace('<', "&lt;");
    text.replace('>', "&gt;").replace('"', "&quot;")
}

fn unescape(text: &str) -> Result<String, String> {
    let mut out = String::new();
    let mut rest = text;
    while let Some((before, after)) = rest.split_once('&') {
        let (name, after) = after.split_once(';').ok_or("an & that begins nothing")?;
        out.push_str(before);
        let number = match name.strip_prefix('#') {
            Some(n) => match n.strip_prefix('x') {
                Some(hex) => u32::from_str_radix(hex, 16).ok(),
                None => n.parse().ok(),
            },
            None => None,
        };
        out.push(match name {
            "amp" => '&',
            "lt" => '<',
            "gt" => '>',
            "quot" => '"',
            "apos" => '\'',
            _ => number
                .and_then(char::from_u32)
                .ok_or(format!("&{name}; is not known"))?,
        });
        rest = after;
    }
    Ok(out + rest)
}

/// The value of `name` in a tag's inside.
fn attribute(tag: &str, name: &str) -> Result<Option<String>, String> {
    let mut rest = tag;
    while let Some((before, after)) = rest.split_once('=') {
        let after = after.trim_start();
        let quote = after.chars().next().filter(|q| matches!(q, '"' | '\''));
        let quote = quote.ok_or("an attribute without quotes")?;
        let (value, after) = after[1..]
            .split_once(quote)
            .ok_or("a quote is not closed")?;
        if before.split_whitespace().last() == Some(name) {
            return unescape(value).map(Some);
        }
        rest = after;
    }
    Ok(None)
}

/// The translations in an XLIFF 1.2 file, as whatever program saved it, and the language it is
/// for. Just enough of XML for that; anything else is refused, not guessed.
pub fn read_xliff(text: &str) -> Result<(Option<String>, Vec<Unit>), String> {
    let mut units: Vec<Unit> = Vec::new();
    let mut tag = None;
    // Where we are: in a unit, in an older translation beside it, in a sentence of it.
    let (mut unit, mut older, mut into): (Option<Unit>, _, Option<&str>) = (None, 0u32, None);
    let mut is_xliff = false;
    let mut rest = text;
    while !rest.is_empty() {
        let (words, after) = match rest.split_once('<') {
            Some((words, after)) => (unescape(words)?, after),
            None => (unescape(rest)?, ""),
        };
        let mut put = |words: &str| match (&mut unit, into) {
            (Some(u), Some("source")) => u.english.get_or_insert_default().push_str(words),
            (Some(u), Some("target")) => u.text.push_str(words),
            _ => {}
        };
        put(&words);
        let until = |text: &'_ str, end: &str| -> Result<(usize, usize), String> {
            let at = text.find(end).ok_or("a tag is not closed")?;
            Ok((at, at + end.len()))
        };
        if after.is_empty() {
            break;
        } else if after.starts_with("!--") {
            rest = &after[until(after, "-->")?.1..];
            continue;
        } else if let Some(data) = after.strip_prefix("![CDATA[") {
            let (end, next) = until(data, "]]>")?;
            put(&data[..end]);
            rest = &data[next..];
            continue;
        } else if after.starts_with('!') {
            return Err("a file with a DOCTYPE is not taken".into());
        }
        let mut quote = None;
        let end = after.find(|c| match (quote, c) {
            (None, '"' | '\'') => {
                quote = Some(c);
                false
            }
            (Some(q), _) => {
                quote = quote.filter(|_| q != c);
                false
            }
            (None, _) => c == '>',
        });
        let end = end.ok_or("a tag is not closed")?;
        let inside = &after[..end];
        rest = &after[end + 1..];
        if inside.contains('<') {
            return Err(format!("<{inside}>"));
        }
        if inside.starts_with('?') {
            continue;
        }
        let (closes, inside) = match inside.strip_prefix('/') {
            Some(inside) => (true, inside),
            None => (false, inside),
        };
        let (empty, inside) = match inside.strip_suffix('/') {
            Some(inside) => (true, inside),
            None => (false, inside),
        };
        let name = inside.split_whitespace().next().unwrap_or("");
        // Some programs name every tag x:source.
        let name = name.rsplit(':').next().unwrap_or("");
        match (name, closes) {
            ("xliff", false) => {
                let version = attribute(inside, "version")?;
                if !matches!(version.as_deref(), Some("1.0" | "1.1" | "1.2")) {
                    return Err("not XLIFF 1.2: ask for that".into());
                }
                is_xliff = true;
            }
            ("file", false) => tag = tag.or(attribute(inside, "target-language")?),
            ("trans-unit", false) => {
                let name = attribute(inside, "resname")?;
                let name = name.or(attribute(inside, "id")?).unwrap_or_default();
                unit = Some(Unit {
                    key: name,
                    english: None,
                    text: String::new(),
                });
            }
            ("trans-unit", true) => {
                into = None;
                units.extend(unit.take());
            }
            ("alt-trans", _) if !empty => {
                older = if closes {
                    older.saturating_sub(1)
                } else {
                    older + 1
                }
            }
            ("source" | "target", false) if !empty && older == 0 => {
                into = Some(if name == "source" { "source" } else { "target" });
            }
            ("source" | "target", true) => into = None,
            // A program's mark around a piece of a sentence.
            ("mrk", _) => {}
            _ if into.is_some() => return Err(format!("<{name}> stands in a sentence")),
            _ => {}
        }
    }
    if !is_xliff {
        return Err("not an XLIFF file".into());
    }
    if unit.is_some() {
        return Err("the file is cut off".into());
    }
    Ok((tag, units))
}

/// The translations in a JSON file: a sentence a key, or as Lokalise's structured JSON has it, an
/// object with `translation` a key.
pub fn read_json(text: &str) -> Result<Vec<Unit>, String> {
    let all = Object::<Value>::read("the file", text)?;
    let unit = |(key, value): (String, Value)| {
        let text = match &value {
            Value::Object(o) => o.get("translation").unwrap_or(&value),
            v => v,
        };
        let text = match text {
            Value::String(s) => s.clone(),
            Value::Null => String::new(),
            _ => return Err(format!("{key}: not a sentence")),
        };
        Ok(Unit {
            key,
            english: None,
            text,
        })
    };
    all.0.into_iter().map(unit).collect()
}

/// What an import did.
#[derive(Debug, Default)]
pub struct Imported {
    /// To be written.
    pub files: Files,
    pub taken: usize,
    /// Left out, and why: something is wrong with them.
    pub faults: Vec<String>,
    /// Left out, or taken with a word to say.
    pub notes: Vec<String>,
}

/// Takes `units` into the language of `tag`. A translation is kept with the English it was made
/// from: the unit's own, else that of `theirs` (the English the translators had), else ours.
pub fn import(
    files: &Files,
    tag: &str,
    units: &[Unit],
    theirs: Option<&Object<String>>,
) -> Result<Imported, String> {
    may_travel(tag)?;
    let source = Source::read(files).map_err(|f| f.join("\n"))?;
    let read = |path: &str| match files.get(path) {
        Some(text) => Object::<String>::read(path, text),
        None => Ok(Object::default()),
    };
    let (mut there, mut seen) = (read(&file_of(tag))?, read(&seen_of(tag))?);
    let mut done = Imported::default();
    let mut keys = Vec::new();
    for unit in units {
        let key = unit.key.as_str();
        let mut left = |why: String| done.faults.push(format!("{key}: {why}"));
        if keys.contains(&key) {
            left("there twice; the first is taken".into());
            continue;
        }
        keys.push(key);
        let Some(ours) = source.english.get(key) else {
            left("no such key".into());
            continue;
        };
        let text = unit.text.trim();
        if text.is_empty() {
            continue;
        }
        let text = canonical(text).unwrap_or(text.into());
        let faults = source.faults(tag, key, &text);
        if !faults.is_empty() {
            left(faults.join("; "));
            continue;
        }
        let english = unit
            .english
            .as_deref()
            .or(theirs.and_then(|t| t.get(key)).map(|t| t.as_str()));
        let english = english.map_or(ours.clone(), |e| canonical(e.trim()).unwrap_or(e.into()));
        if text == english || text == *ours {
            done.notes
                .push(format!("{key}: the English came back, left out"));
            continue;
        }
        if english != *ours {
            done.notes.push(format!(
                "{key}: made from another English than ours is now, not shown"
            ));
        }
        seen.set(
            key,
            format!("{} {}", fingerprint(&english), fingerprint(&text)),
        );
        there.set(key, text);
        done.taken += 1;
    }
    // In the order of the English, whatever order they came in.
    let place = |key: &str| source.english.0.iter().position(|(k, _)| k == key);
    there.0.sort_by_key(|(key, _)| place(key));
    seen.0.sort_by_key(|(key, _)| place(key));
    if done.taken > 0 {
        done.files.insert(file_of(tag), there.write());
        done.files.insert(seen_of(tag), seen.write());
    }
    Ok(done)
}

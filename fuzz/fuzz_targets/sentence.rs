// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

//! A sentence of `words/*.json` as anybody could write it, read as a screen reads it
//! (`words::reader`) and as the tool that checks the files does (`tools/words`). The first two
//! bytes choose the language and the number; the rest is the sentence, a name in it, and the file
//! of a translator.

#![no_main]

use std::sync::LazyLock;

use anyway_route_core::words::reader::{read, Broken, Part, Plural, LANGUAGES};
use anyway_route_core::words::{Said, Words};
use libfuzzer_sys::fuzz_target;
use words::check::{canonical, translation, About};
use words::exchange::{decode, read_json, read_xliff};
use words::files::Object;

const KEY: &str = "alert_clock_leader_stepped_several";
const NUMBER: u16 = 1005;

static ENGLISH: LazyLock<Object<String>> =
    LazyLock::new(|| Object::read("en", include_str!("../../words/en.json")).unwrap());
static ABOUT: LazyLock<Object<About>> =
    LazyLock::new(|| Object::read("about", include_str!("../../words/about.json")).unwrap());

/// Its words and its places, each place between two brackets that no word of it has.
fn say(text: &str, plural: Plural, n: i64) -> Result<String, Broken> {
    let mut out = String::new();
    read(text, plural, &|_| Some(n), &mut |part| {
        match part {
            Part::Text(t) => {
                assert!(!t.contains(['{', '}']), "{t:?}");
                out.push_str(t);
            }
            Part::Place(p) => out.push_str(&format!("{{{p}}}")),
        }
        Some(())
    })?;
    Ok(out)
}

fuzz_target!(|data: &[u8]| {
    let [which, n, rest @ ..] = data else {
        return;
    };
    if let Ok(text) = decode(rest) {
        let _ = read_xliff(&text);
        let _ = read_json(&text);
    }
    let Ok(text) = std::str::from_utf8(rest) else {
        return;
    };
    let language = &LANGUAGES[usize::from(*which) % LANGUAGES.len()];
    let (plural, n) = (language.plural, i64::from(*n));
    let said = say(text, plural, n);
    // The checker reads every branch, the reader the one it needs.
    if let Ok(ours) = canonical(text) {
        assert_eq!(canonical(&ours).as_ref(), Ok(&ours));
        assert_eq!(said, say(&ours, plural, n));
        assert!(said.is_ok());
    }
    let (english, about) = (ENGLISH.get(KEY).unwrap(), ABOUT.get(KEY).unwrap());
    let its = words::language(language.tag).unwrap().plural;
    let taken = translation(english, about, its, text).is_empty();
    let name: String = text.chars().take(64).collect();
    let words = Words {
        language,
        sentences: &[(NUMBER, text)],
    };
    for n in [0, 1, 2, 3, 11, 100, 1_000_000, u32::MAX] {
        let said = Said::leader_stepped_several((1, &name), n, (-1, "{by}"));
        let shown = said.shown(&words, "whole");
        if language.tag == "en" {
            assert_eq!(shown.text(), "whole");
            continue;
        }
        if taken {
            assert_eq!(shown.language, language, "{text:?}");
        }
        // Whatever the name holds, every isolate that is opened is closed, and none by the name.
        let mut open = 0u32;
        for piece in shown.pieces.iter().filter(|p| p.kind.is_some()) {
            assert!(!piece
                .text
                .contains(['\u{2066}', '\u{2068}', '\u{2069}', '\u{202e}', '\n']));
            open += 1;
        }
        if !text.contains(['\u{2066}', '\u{2068}', '\u{2069}']) {
            let text = shown.text();
            assert_eq!(
                text.matches(['\u{2066}', '\u{2068}']).count(),
                open as usize
            );
            assert_eq!(text.matches('\u{2069}').count(), open as usize);
        }
    }
});

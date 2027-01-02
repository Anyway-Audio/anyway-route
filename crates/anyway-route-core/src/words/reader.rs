// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

//! Reads a sentence of `words/*.json`: a small part of ICU MessageFormat, `{name}` and one plural
//! around the whole sentence, and which plural form a language takes for a number. Nothing else
//! of ICU: what is not known here is refused, and the screen shows English.
//!
//! No allocation and nothing but `core`, so that the smallest device can use it. `tools/words`
//! reads the files with this same source.

/// Why a sentence cannot be read.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Broken {
    /// A brace that is not opened, or not closed.
    Brace,
    /// Something else than a name between two braces.
    Name,
    /// A straight apostrophe before `{`, `}` or `#`: in ICU it switches the place off.
    Apostrophe,
    /// Not a plural, or one that is not around the whole sentence.
    Plural,
    /// Not a plural form: `one`, `few`, `=0` ...
    Form,
    /// A plural without `other`.
    Other,
    /// The caller has no such place, or no such count.
    Unknown,
}

/// A piece of a sentence.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Part<'a> {
    Text(&'a str),
    /// A place, by its name.
    Place(&'a str),
}

/// A plural form.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Form {
    Zero,
    One,
    Two,
    Few,
    Many,
    Other,
}

impl Form {
    pub const ALL: [(Form, &'static str); 6] = [
        (Form::Zero, "zero"),
        (Form::One, "one"),
        (Form::Two, "two"),
        (Form::Few, "few"),
        (Form::Many, "many"),
        (Form::Other, "other"),
    ];
}

/// What a branch of a plural is for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Case {
    /// `=2`: this number and no other.
    Exactly(i64),
    Form(Form),
}

/// How a language counts, for whole numbers (Unicode CLDR 49, cardinal plurals).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Plural {
    /// One form for every number.
    Same,
    /// One: 1.
    One,
    /// One: 1. Many: the whole millions.
    OneMany,
    /// One: 0 and 1.
    ZeroOne,
    /// One: 0 and 1. Many: the whole millions.
    ZeroOneMany,
    /// Zero, one and two; few and many by the last two digits.
    Arabic,
}

impl Plural {
    pub fn form(self, n: u64) -> Form {
        let millions = n != 0 && n.is_multiple_of(1_000_000);
        match (self, n) {
            (Plural::Same, _) => Form::Other,
            (Plural::Arabic, 0) => Form::Zero,
            (Plural::Arabic, 2) => Form::Two,
            (Plural::ZeroOne | Plural::ZeroOneMany, 0) | (_, 1) => Form::One,
            (Plural::OneMany | Plural::ZeroOneMany, _) if millions => Form::Many,
            (Plural::Arabic, _) => match n % 100 {
                3..=10 => Form::Few,
                11..=99 => Form::Many,
                _ => Form::Other,
            },
            _ => Form::Other,
        }
    }

    /// The forms a translation must have.
    pub fn forms(self) -> &'static [Form] {
        match self {
            Plural::Same => &[Form::Other],
            Plural::Arabic => &[
                Form::Zero,
                Form::One,
                Form::Two,
                Form::Few,
                Form::Many,
                Form::Other,
            ],
            _ => &[Form::One, Form::Other],
        }
    }

    /// Whether a translation may leave `form` out, though the language has it: `other` serves.
    pub fn may_lack(self, form: Form) -> bool {
        form == Form::Many && matches!(self, Plural::OneMany | Plural::ZeroOneMany)
    }

    /// Whether `case` stands for one number alone, so that a branch may leave the number out.
    pub fn is_one_number(self, case: Case) -> bool {
        match case {
            Case::Exactly(_) => true,
            Case::Form(Form::Zero | Form::Two) => self == Plural::Arabic,
            Case::Form(Form::One) => {
                matches!(self, Plural::One | Plural::OneMany | Plural::Arabic)
            }
            Case::Form(_) => false,
        }
    }
}

/// A language a screen can be in.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Language {
    /// Its tag (BCP 47), and the name of its file.
    pub tag: &'static str,
    pub plural: Plural,
    /// Between a number's whole part and the rest.
    pub decimal: char,
    /// Between the entries of a list.
    pub comma: &'static str,
    pub right_to_left: bool,
}

const fn language(tag: &'static str, plural: Plural, decimal: char) -> Language {
    Language {
        tag,
        plural,
        decimal,
        comma: ", ",
        right_to_left: false,
    }
}

const fn listed(language: Language, comma: &'static str) -> Language {
    Language { comma, ..language }
}

pub const ENGLISH: Language = language("en", Plural::One, '.');

/// Every language there can be a file for, English first. `es` and `fr` are not here: what their
/// two have in common.
pub const LANGUAGES: &[Language] = &[
    ENGLISH,
    language("en-x-pirate", Plural::One, '.'),
    language("de", Plural::One, ','),
    language("es-MX", Plural::OneMany, '.'),
    language("es-ES", Plural::OneMany, ','),
    language("fr-FR", Plural::ZeroOneMany, ','),
    language("fr-CA", Plural::ZeroOneMany, ','),
    language("it", Plural::OneMany, ','),
    language("pt-BR", Plural::ZeroOneMany, ','),
    language("hi", Plural::ZeroOne, '.'),
    Language {
        right_to_left: true,
        ..listed(language("ar", Plural::Arabic, '.'), "، ")
    },
    language("th", Plural::Same, '.'),
    listed(language("ja", Plural::Same, '.'), "、"),
    language("ko", Plural::Same, '.'),
    listed(language("zh-Hans", Plural::Same, '.'), "、"),
];

/// A sentence, taken apart as far as its plural.
#[derive(Clone, Copy, Debug)]
pub struct Sentence<'a> {
    /// What its plural counts; None without a plural.
    pub count: Option<&'a str>,
    /// The branches of the plural; without one, the sentence.
    rest: &'a str,
}

/// A name and what follows it, spaces around it left out.
fn name(text: &str) -> Result<(&str, &str), Broken> {
    let text = text.trim_ascii_start();
    let ours = |b: u8| matches!(b, b'a'..=b'z' | b'0'..=b'9' | b'_');
    let end = text.bytes().position(|b| !ours(b)).ok_or(Broken::Brace)?;
    let (name, after) = text.split_at(end);
    match name.bytes().next() {
        Some(b'a'..=b'z') => Ok((name, after.trim_ascii_start())),
        _ => Err(Broken::Name),
    }
}

impl<'a> Sentence<'a> {
    pub fn of(text: &'a str) -> Result<Sentence<'a>, Broken> {
        let plain = Sentence {
            count: None,
            rest: text,
        };
        let Some(inside) = text.strip_prefix('{') else {
            return Ok(plain);
        };
        let (count, after) = name(inside)?;
        let Some(after) = after.strip_prefix(',') else {
            return Ok(plain);
        };
        let rest = after
            .trim_ascii_start()
            .strip_prefix("plural")
            .and_then(|r| r.trim_ascii_start().strip_prefix(','))
            .and_then(|r| r.strip_suffix('}'))
            .ok_or(Broken::Plural)?;
        Ok(Sentence {
            count: Some(count),
            rest,
        })
    }

    /// Its branches; a sentence without a plural has one, for no case.
    pub fn branches(self) -> Branches<'a> {
        Branches {
            plural: self.count.is_some(),
            rest: Some(self.rest),
        }
    }
}

/// The branches of a sentence, in order. It ends after the first that cannot be read.
pub struct Branches<'a> {
    plural: bool,
    rest: Option<&'a str>,
}

/// One branch of a plural, and what follows it.
fn branch(text: &str) -> Result<(Case, &str, &str), Broken> {
    let end = text
        .bytes()
        .position(|b| b == b'{' || b.is_ascii_whitespace());
    let (word, after) = text.split_at(end.unwrap_or(text.len()));
    let case = match word.strip_prefix('=') {
        Some(n) if n.bytes().all(|b| b.is_ascii_digit()) => n.parse().ok().map(Case::Exactly),
        Some(_) => None,
        None => {
            let form = Form::ALL.iter().find(|(_, name)| *name == word);
            form.map(|(form, _)| Case::Form(*form))
        }
    };
    let case = case.ok_or(Broken::Form)?;
    let inside = after.trim_ascii_start().strip_prefix('{');
    let inside = inside.ok_or(Broken::Brace)?;
    let mut open = 1usize;
    let end = inside.bytes().position(|b| {
        match b {
            b'{' => open += 1,
            b'}' => open -= 1,
            _ => {}
        }
        open == 0
    });
    let end = end.ok_or(Broken::Brace)?;
    Ok((case, &inside[..end], &inside[end + 1..]))
}

impl<'a> Iterator for Branches<'a> {
    type Item = Result<(Option<Case>, &'a str), Broken>;

    fn next(&mut self) -> Option<Self::Item> {
        let rest = self.rest.take()?;
        if !self.plural {
            return Some(Ok((None, rest)));
        }
        let rest = rest.trim_ascii_start();
        if rest.is_empty() {
            return None;
        }
        Some(branch(rest).map(|(case, inside, after)| {
            self.rest = Some(after);
            (Some(case), inside)
        }))
    }
}

/// Gives a branch (or a sentence without a plural) to `put`, piece by piece. `count` is what the
/// plural around it counts, which `#` stands for. `put` answers None to end it.
pub fn parts<'a>(
    branch: &'a str,
    count: Option<&'a str>,
    put: &mut impl FnMut(Part<'a>) -> Option<()>,
) -> Result<(), Broken> {
    let mut rest = branch;
    loop {
        let stops = |b: u8| matches!(b, b'{' | b'}' | b'\'') || b == b'#' && count.is_some();
        let at = rest.bytes().position(stops).unwrap_or(rest.len());
        let (before, from) = rest.split_at(at);
        let mut chars = from.chars();
        let stop = chars.next();
        let mut after = chars.as_str();
        // An apostrophe is text, and two are one.
        let text = match stop {
            Some('\'') => &rest[..at + 1],
            _ => before,
        };
        if !text.is_empty() {
            put(Part::Text(text)).ok_or(Broken::Unknown)?;
        }
        let place = match stop {
            None => return Ok(()),
            Some('\'') => {
                match (after.chars().next(), count) {
                    (Some('\''), _) => after = &after[1..],
                    // After a branch comes its brace.
                    (Some('{' | '}'), _) | (Some('#') | None, Some(_)) => {
                        return Err(Broken::Apostrophe)
                    }
                    _ => {}
                }
                None
            }
            Some('#') => count,
            Some('{') => {
                let (name, end) = name(after)?;
                after = match end.strip_prefix('}') {
                    Some(after) => after,
                    None if end.starts_with(',') => return Err(Broken::Plural),
                    None => return Err(Broken::Name),
                };
                Some(name)
            }
            Some(_) => return Err(Broken::Brace),
        };
        if let Some(name) = place {
            put(Part::Place(name)).ok_or(Broken::Unknown)?;
        }
        rest = after;
    }
}

/// Gives a sentence to `put` piece by piece, in the plural form of the number `count` answers for
/// a name. What was put before an error is to be thrown away.
pub fn read<'a>(
    text: &'a str,
    plural: Plural,
    count: &impl Fn(&str) -> Option<i64>,
    put: &mut impl FnMut(Part<'a>) -> Option<()>,
) -> Result<(), Broken> {
    let sentence = Sentence::of(text)?;
    let Some(name) = sentence.count else {
        return parts(text, None, put);
    };
    let n = count(name).ok_or(Broken::Unknown)?;
    let form = plural.form(n.unsigned_abs());
    let (mut exact, mut by_form, mut other) = (None, None, None);
    for branch in sentence.branches() {
        let (case, inside) = branch?;
        match case {
            Some(Case::Exactly(m)) if m == n => exact = Some(inside),
            Some(Case::Form(Form::Other)) => other = Some(inside),
            Some(Case::Form(f)) if f == form => by_form = Some(inside),
            _ => {}
        }
    }
    let other = other.ok_or(Broken::Other)?;
    parts(exact.or(by_form).unwrap_or(other), Some(name), put)
}

#[cfg(test)]
#[path = "reader_tests.rs"]
mod tests;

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
        let millions = n != 0 && n % 1_000_000 == 0;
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
        match (case, self) {
            (Case::Exactly(_), _) => true,
            (Case::Form(Form::Zero | Form::Two), Plural::Arabic) => true,
            (Case::Form(Form::One), Plural::One | Plural::OneMany | Plural::Arabic) => true,
            _ => false,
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

impl<'a> Sentence<'a> {
    pub fn of(_text: &'a str) -> Result<Sentence<'a>, Broken> {
        Err(Broken::Unknown)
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

impl<'a> Iterator for Branches<'a> {
    type Item = Result<(Option<Case>, &'a str), Broken>;

    fn next(&mut self) -> Option<Self::Item> {
        None
    }
}

/// Gives a branch (or a sentence without a plural) to `put`, piece by piece. `count` is what the
/// plural around it counts, which `#` stands for. `put` answers None to end it.
pub fn parts<'a>(
    _branch: &'a str,
    _count: Option<&'a str>,
    _put: &mut dyn FnMut(Part<'a>) -> Option<()>,
) -> Result<(), Broken> {
    Err(Broken::Unknown)
}

/// Gives a sentence to `put` piece by piece, in the plural form of the number `count` answers for
/// a name. What was put before an error is to be thrown away.
pub fn read<'a>(
    _text: &'a str,
    _plural: Plural,
    _count: &dyn Fn(&str) -> Option<i64>,
    _put: &mut dyn FnMut(Part<'a>) -> Option<()>,
) -> Result<(), Broken> {
    Err(Broken::Unknown)
}

#[cfg(test)]
#[path = "reader_tests.rs"]
mod tests;

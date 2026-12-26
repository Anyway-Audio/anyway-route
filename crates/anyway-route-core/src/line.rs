// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

//! A line for people that knows which of its parts are private. [`crate::entry!`] makes one, and
//! takes only what is safe to show (numbers, words of ours) or is marked ([`name`], [`path`] and
//! so on; an address marks itself), so that a name put in unmarked does not compile. A `String`
//! is a line too, private as a whole. Reports leave the private parts out.

use std::fmt::{self, Display, Formatter, Write};
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr, SocketAddrV4};

/// What a private part is.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Kind {
    Name,
    Address,
    Id,
    Path,
    Person,
    SoundCard,
    Url,
    /// Text whose parts nobody marked.
    Other,
}

impl Kind {
    pub const ALL: [Kind; 8] = [
        Kind::Name,
        Kind::Address,
        Kind::Id,
        Kind::Path,
        Kind::Person,
        Kind::SoundCard,
        Kind::Url,
        Kind::Other,
    ];

    pub fn word(self) -> &'static str {
        match self {
            Kind::Name => "name",
            Kind::Address => "addr",
            Kind::Id => "id",
            Kind::Path => "path",
            Kind::Person => "person",
            Kind::SoundCard => "card",
            Kind::Url => "url",
            Kind::Other => "other",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Level {
    /// Sound stopped or may stop.
    Error,
    /// Needs attention.
    Warn,
    Info,
}

impl Level {
    pub fn letter(self) -> char {
        match self {
            Level::Error => 'E',
            Level::Warn => 'W',
            Level::Info => 'I',
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Area {
    Engine,
    Clock,
    Stream,
    Discovery,
    Network,
    Control,
    Sound,
    File,
    App,
}

impl Area {
    pub fn word(self) -> &'static str {
        match self {
            Area::Engine => "engine",
            Area::Clock => "clock",
            Area::Stream => "stream",
            Area::Discovery => "discovery",
            Area::Network => "network",
            Area::Control => "control",
            Area::Sound => "sound",
            Area::File => "file",
            Area::App => "app",
        }
    }
}

/// A private part: these bytes of the text.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Mark {
    pub kind: Kind,
    pub start: usize,
    pub end: usize,
}

#[derive(Clone, Debug)]
pub struct Line {
    text: String,
    pub level: Level,
    pub area: Area,
    /// In order, apart from each other.
    marks: Vec<Mark>,
    /// The words it was made from; empty for a `String`. Lines of one kind have the same.
    form: &'static str,
}

/// Around a private part while a line is made: no part can hold one, being freed of control
/// characters.
const BEGIN: char = '\u{1}';
const END: char = '\u{2}';

impl Line {
    /// For [`crate::entry!`].
    #[doc(hidden)]
    pub fn made(level: Level, area: Area, form: &'static str, made: fmt::Arguments) -> Line {
        let mut line = Line {
            text: String::new(),
            level,
            area,
            marks: Vec::new(),
            form,
        };
        let made = made.to_string();
        let mut open = None;
        let mut chars = made.chars();
        while let Some(c) = chars.next() {
            match c {
                BEGIN => {
                    let kind = chars.next().and_then(|k| k.to_digit(10));
                    let kind = kind.and_then(|k| Kind::ALL.get(k as usize).copied());
                    open = Some((kind.unwrap_or(Kind::Other), line.text.len()));
                }
                END => {
                    if let Some((kind, start)) = open.take() {
                        let end = line.text.len();
                        if end > start {
                            line.marks.push(Mark { kind, start, end });
                        }
                    }
                }
                c => line.text.push(printable(c)),
            }
        }
        line
    }

    /// Text made elsewhere in this crate from words of ours and numbers alone: whoever calls
    /// this has looked.
    pub(crate) fn ours(text: &str) -> Line {
        let mut line = Line::from(text.to_string());
        line.marks.clear();
        line
    }

    /// A line read back from a file: `marks` as they were, in order; None when they do not fit
    /// the text.
    pub fn read(text: &str, marks: Vec<Mark>) -> Option<Line> {
        let mut at = 0;
        for m in &marks {
            if m.start < at || text.get(m.start..m.end).is_none_or(str::is_empty) {
                return None;
            }
            at = m.end;
        }
        let mut line = Line::from(text.to_string());
        (line.text == text).then_some(())?;
        line.marks = marks;
        Some(line)
    }

    pub fn as_str(&self) -> &str {
        &self.text
    }

    pub fn marks(&self) -> &[Mark] {
        &self.marks
    }

    pub fn form(&self) -> &'static str {
        self.form
    }

    /// Several lines as one, said by one thing at one moment: as urgent as the most urgent.
    pub fn joined(lines: Vec<Line>) -> Line {
        let mut all = lines.into_iter();
        let Some(first) = all.next() else {
            return "".into();
        };
        all.fold(first, |line, next| {
            let level = line.level.min(next.level);
            line.followed_by("; ".into()).followed_by(next).at(level)
        })
    }

    /// The same line with `more` after it; its kind stays.
    pub fn followed_by(mut self, more: Line) -> Line {
        let at = self.text.len();
        self.text.push_str(&more.text);
        self.marks.extend(more.marks.iter().map(|m| Mark {
            kind: m.kind,
            start: at + m.start,
            end: at + m.end,
        }));
        self
    }

    /// The same line at another level.
    pub fn at(mut self, level: Level) -> Line {
        self.level = level;
        self
    }

    /// The same line in another area.
    pub fn of(mut self, area: Area) -> Line {
        self.area = area;
        self
    }
}

/// Text from the network must not reach a terminal, a file or a controller as a control
/// character: it could forge lines or move the cursor.
fn printable(c: char) -> char {
    if c.is_control() {
        '\u{FFFD}'
    } else {
        c
    }
}

impl From<String> for Line {
    fn from(text: String) -> Line {
        let text: String = text.chars().map(printable).collect();
        let marks = vec![Mark {
            kind: Kind::Other,
            start: 0,
            end: text.len(),
        }];
        Line {
            text,
            level: Level::Info,
            area: Area::Engine,
            marks,
            form: "",
        }
    }
}

/// Words of ours: nothing in them is private.
impl From<&'static str> for Line {
    fn from(text: &'static str) -> Line {
        Line {
            text: text.chars().map(printable).collect(),
            level: Level::Info,
            area: Area::Engine,
            marks: Vec::new(),
            form: text,
        }
    }
}

impl From<Line> for String {
    fn from(line: Line) -> String {
        line.text
    }
}

impl std::ops::Deref for Line {
    type Target = str;
    fn deref(&self) -> &str {
        &self.text
    }
}

impl Display for Line {
    fn fmt(&self, f: &mut Formatter) -> fmt::Result {
        f.write_str(&self.text)
    }
}

/// Lines are the same when they read the same.
impl PartialEq for Line {
    fn eq(&self, other: &Line) -> bool {
        self.text == other.text
    }
}

impl PartialEq<str> for Line {
    fn eq(&self, other: &str) -> bool {
        self.text == other
    }
}

impl PartialEq<String> for Line {
    fn eq(&self, other: &String) -> bool {
        self.text == *other
    }
}

impl PartialEq<&str> for Line {
    fn eq(&self, other: &&str) -> bool {
        self.text == *other
    }
}

/// What may stand in a line. Not a `String` or a borrowed `&str`: those are marked first.
pub trait Part {
    fn put(&self, f: &mut Formatter) -> fmt::Result;
}

/// For [`crate::entry!`].
#[doc(hidden)]
pub struct Shown<'a, T: ?Sized>(pub &'a T);

impl<T: Part + ?Sized> Display for Shown<'_, T> {
    fn fmt(&self, f: &mut Formatter) -> fmt::Result {
        self.0.put(f)
    }
}

macro_rules! safe {
    ($($t:ty),*) => {$(
        impl Part for $t {
            fn put(&self, f: &mut Formatter) -> fmt::Result {
                Display::fmt(self, f)
            }
        }
    )*};
}
safe!(
    u8,
    u16,
    u32,
    u64,
    usize,
    i32,
    i64,
    f32,
    f64,
    bool,
    char,
    &'static str
);

/// Writes `value` as a private part.
fn put(f: &mut Formatter, kind: Kind, value: &dyn Display) -> fmt::Result {
    struct Clean<'a, 'b>(&'a mut Formatter<'b>);
    impl Write for Clean<'_, '_> {
        fn write_str(&mut self, s: &str) -> fmt::Result {
            s.chars().try_for_each(|c| self.0.write_char(printable(c)))
        }
    }
    write!(f, "{BEGIN}{}", kind as u8)?;
    write!(Clean(f), "{value}")?;
    f.write_char(END)
}

/// A private part of a line.
pub struct Marked<T>(Kind, T);

impl<T: Display> Part for Marked<T> {
    fn put(&self, f: &mut Formatter) -> fmt::Result {
        put(f, self.0, &self.1)
    }
}

impl<T: Display> Marked<T> {
    /// An address in another form than the types that mark themselves.
    pub fn address(value: T) -> Marked<T> {
        Marked(Kind::Address, value)
    }
}

/// The name a person gave to a device, a stream, an output.
pub fn name<T: Display>(value: T) -> Marked<T> {
    Marked(Kind::Name, value)
}

/// A device's, clock's or session's identity, or a hardware address.
pub fn id<T: Display>(value: T) -> Marked<T> {
    Marked(Kind::Id, value)
}

pub fn path(value: &std::path::Path) -> Marked<std::path::Display<'_>> {
    Marked(Kind::Path, value.display())
}

/// Who made a change.
pub fn person<T: Display>(value: T) -> Marked<T> {
    Marked(Kind::Person, value)
}

pub fn sound_card<T: Display>(value: T) -> Marked<T> {
    Marked(Kind::SoundCard, value)
}

pub fn url<T: Display>(value: T) -> Marked<T> {
    Marked(Kind::Url, value)
}

/// Text the build decides, not the network or a person: a source file, a thread's name. Shown as
/// it is.
pub struct Built<T>(pub T);

impl<T: Display> Part for Built<T> {
    fn put(&self, f: &mut Formatter) -> fmt::Result {
        self.0
            .to_string()
            .chars()
            .try_for_each(|c| f.write_char(printable(c)))
    }
}

/// Text nobody looked into: an error's of the system or a library.
pub fn other<T: Display>(value: T) -> Marked<T> {
    Marked(Kind::Other, value)
}

impl<T: Part + ?Sized> Part for &T {
    fn put(&self, f: &mut Formatter) -> fmt::Result {
        (**self).put(f)
    }
}

macro_rules! addresses {
    ($($t:ty),*) => {$(
        impl Part for $t {
            fn put(&self, f: &mut Formatter) -> fmt::Result {
                put(f, Kind::Address, self)
            }
        }
    )*};
}
addresses!(IpAddr, Ipv4Addr, Ipv6Addr);

/// The port is not private: it says what the traffic is.
impl Part for SocketAddr {
    fn put(&self, f: &mut Formatter) -> fmt::Result {
        let v6 = self.is_ipv6();
        f.write_str(if v6 { "[" } else { "" })?;
        self.ip().put(f)?;
        write!(f, "{}:{}", if v6 { "]" } else { "" }, self.port())
    }
}

impl Part for SocketAddrV4 {
    fn put(&self, f: &mut Formatter) -> fmt::Result {
        SocketAddr::V4(*self).put(f)
    }
}

/// A line within a line keeps its marks.
impl Part for Line {
    fn put(&self, f: &mut Formatter) -> fmt::Result {
        let mut at = 0;
        for m in &self.marks {
            f.write_str(&self.text[at..m.start])?;
            put(f, m.kind, &&self.text[m.start..m.end])?;
            at = m.end;
        }
        f.write_str(&self.text[at..])
    }
}

impl<T: Part> Part for Option<T> {
    /// Nothing for None.
    fn put(&self, f: &mut Formatter) -> fmt::Result {
        self.as_ref().map_or(Ok(()), |p| p.put(f))
    }
}

/// Several parts with `between` them.
pub struct Joined<I>(I, &'static str);

pub fn joined<I>(parts: I, between: &'static str) -> Joined<I> {
    Joined(parts, between)
}

impl<I: Clone + IntoIterator<Item: Part>> Part for Joined<I> {
    fn put(&self, f: &mut Formatter) -> fmt::Result {
        for (n, p) in self.0.clone().into_iter().enumerate() {
            f.write_str(if n > 0 { self.1 } else { "" })?;
            p.put(f)?;
        }
        Ok(())
    }
}

/// Whether `form` names a value inside its braces, which would pass by [`Part`].
#[doc(hidden)]
pub const fn captures(form: &str) -> bool {
    let b = form.as_bytes();
    let mut i = 0;
    while i + 1 < b.len() {
        if b[i] == b'{' {
            if b[i + 1] == b'{' {
                i += 1;
            } else if b[i + 1] != b'}' && b[i + 1] != b':' {
                return true;
            }
        }
        i += 1;
    }
    false
}

/// `entry!(Warn, Stream, "no packets from {}", name(x))`: a [`Line`] of that level and area. The
/// values stand after the words, never inside the braces.
#[macro_export]
macro_rules! entry {
    ($level:ident, $area:ident, $form:literal $(, $part:expr)* $(,)?) => {{
        const { assert!(!$crate::line::captures($form), "put the values after the words") };
        $crate::line::Line::made(
            $crate::line::Level::$level,
            $crate::line::Area::$area,
            $form,
            format_args!($form $(, $crate::line::Shown(&$part))*),
        )
    }};
}

/// Where the program keeps its lines, beside the history in memory: told of each as it is said,
/// with the core held, so it may not wait for anything.
pub trait Sink: Send + Sync {
    /// `id`: the subscription or send it is about; 0 is the engine.
    fn line(&self, id: u32, line: Line);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parts(l: &Line) -> Vec<(Kind, &str)> {
        let part = |m: &Mark| (m.kind, &l.as_str()[m.start..m.end]);
        l.marks().iter().map(part).collect()
    }

    #[test]
    fn a_line_knows_its_private_parts() {
        let desk = "Desk \"B\"\n名".to_string();
        let to: SocketAddr = "[2001:db8::7]:5004".parse().unwrap();
        let l = entry!(
            Warn,
            Stream,
            "no packets from \"{}\" at {} for {:.1} s",
            name(&desk),
            to,
            3.25
        );
        assert_eq!(
            l,
            "no packets from \"Desk \"B\"\u{FFFD}名\" at [2001:db8::7]:5004 for 3.2 s"
        );
        assert_eq!(
            parts(&l),
            [
                (Kind::Name, "Desk \"B\"\u{FFFD}名"),
                (Kind::Address, "2001:db8::7")
            ]
        );
        assert_eq!((l.level, l.area), (Level::Warn, Area::Stream));
        // Within another, and no part can pass for the marks themselves.
        let outer = entry!(Info, Engine, "{}; {}", l, name("a\u{1}0b\u{2}"));
        assert_eq!(parts(&outer).len(), 3);
        assert_eq!(parts(&outer)[1], (Kind::Address, "2001:db8::7"));
        assert_eq!(parts(&outer)[2], (Kind::Name, "a\u{FFFD}0b\u{FFFD}"));
    }

    #[test]
    fn a_string_is_private_as_a_whole_and_words_of_ours_are_not() {
        let l = Line::from(String::from("from a\tlibrary"));
        assert_eq!(parts(&l), [(Kind::Other, "from a\u{FFFD}library")]);
        assert!(Line::from("stopping").marks().is_empty());
        let none: [&str; 0] = [];
        let l = entry!(
            Info,
            File,
            "{}{}",
            joined([1u16, 2], ", "),
            joined(none, "")
        );
        assert_eq!(l, "1, 2");
    }

    #[test]
    fn a_value_named_in_the_words_is_seen() {
        assert!(captures("a {x}") && captures("{0}") && captures("{{{x}"));
        assert!(!captures("a {} {:.1} {{x}} {"));
    }
}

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
    /// The words it was made from, after others of ours; empty for a `String`. Lines of one kind
    /// have the same.
    form: (&'static str, &'static str),
    of_work: bool,
    /// Where its own words begin, after what [`Line::then`] put before them.
    own: usize,
    /// What it was made from, for its numbers and details ([`Line::said`]).
    made: Vec<Seg>,
}

/// A piece of a line, as it was given to [`crate::entry!`].
#[derive(Clone, Debug, PartialEq)]
pub enum Seg {
    /// Words of the form.
    Text(String),
    /// Words of ours in a place, or alone.
    Words(String),
    Name(String),
    /// An address, an identity, a path.
    Literal(String),
    Count(i64),
    /// In thousandths.
    Decimal(i64),
    /// Text nobody looked into: a system's error.
    Other(String),
    /// Several in one place.
    List(Vec<Seg>),
    /// A line in the line.
    Line(Vec<Seg>),
    /// A sentence of the table's.
    Said(crate::words::Said),
}

/// Around a private part while a line is made: no part can hold one, being freed of control
/// characters.
const BEGIN: char = '\u{1}';
const END: char = '\u{2}';

impl Line {
    /// For [`crate::entry!`].
    #[doc(hidden)]
    pub fn made(level: Level, area: Area, form: &'static str, parts: &[&dyn Part]) -> Line {
        let mut line = Line {
            text: String::new(),
            level,
            area,
            marks: Vec::new(),
            form: ("", form),
            of_work: false,
            own: 0,
            made: Vec::new(),
        };
        let mut made = String::new();
        let (mut rest, mut parts) = (form, parts.iter());
        while let Some((words, more)) = rest.split_once('{') {
            made.push_str(words);
            line.made.push(Seg::Text(words.into()));
            let (how, more) = more.split_once('}').unwrap_or_default();
            if let Some(part) = parts.next() {
                // A String takes all that is written to it.
                let _ = match how {
                    "" => write!(made, "{}", Shown(*part)),
                    _ => write!(made, "{:.1}", Shown(*part)),
                };
                line.made.push(part.seg());
            }
            rest = more;
        }
        made.push_str(rest);
        line.made.push(Seg::Text(rest.into()));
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

    /// The line of a sentence of the table's.
    pub(crate) fn of_said(mut self, said: crate::words::Said) -> Line {
        self.made = vec![Seg::Said(said)];
        self
    }

    /// The line of these sentences; of words without a number where there are none.
    pub(crate) fn of_all(mut self, said: Vec<crate::words::Said>) -> Line {
        if !said.is_empty() {
            self.made = said.into_iter().map(Seg::Said).collect();
        }
        self
    }

    /// The numbers and details of what it says, sentence by sentence; None where a part of it has
    /// no number (`words/`).
    pub fn said(&self) -> Option<Vec<crate::words::Said>> {
        crate::words::said(&self.made)
    }

    /// The same, and nothing where a part of it has no number: the English alone is shown then.
    pub fn numbers(&self) -> Vec<crate::words::Said> {
        let said = self.said().unwrap_or_default();
        #[cfg(test)]
        if !self.text.is_empty() && (said.is_empty() || matches!(self.made[..], [Seg::Other(_)])) {
            crate::words::without_number(&self.made, &self.text);
        }
        said
    }

    pub fn as_str(&self) -> &str {
        &self.text
    }

    pub fn marks(&self) -> &[Mark] {
        &self.marks
    }

    pub fn form(&self) -> (&'static str, &'static str) {
        self.form
    }

    /// The same line, of the kind that these words name.
    pub fn of_kind(mut self, before: &'static str, words: &'static str) -> Line {
        self.form = (before, words);
        self
    }

    /// The same line as one of many that belong to one piece of work, which is not to be taken
    /// for a fault that is said again and again: what a person changed, a summary, how a run ends.
    pub fn of_work(mut self) -> Line {
        self.of_work = true;
        self
    }

    pub fn is_of_work(&self) -> bool {
        self.of_work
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
        if !matches!(self.made[..], [Seg::Line(_), ..]) {
            self.made = vec![Seg::Line(std::mem::take(&mut self.made))];
        }
        self.made.push(Seg::Line(more.made));
        self.marks.extend(more.marks.iter().map(|m| Mark {
            kind: m.kind,
            start: at + m.start,
            end: at + m.end,
        }));
        self
    }

    /// `more` with this before it: its level, area and kind stay.
    pub fn then(self, more: Line) -> Line {
        let own = self.text.len() + more.own;
        let (level, area, form, of_work) = (more.level, more.area, more.form, more.of_work);
        Line {
            level,
            area,
            form,
            of_work,
            own,
            ..self.followed_by(more)
        }
    }

    /// The line without what [`Line::then`] put before it.
    pub fn own_words(&self) -> &str {
        &self.text[self.own..]
    }

    /// The line without `end`, where it ends so in words of ours.
    pub fn without_end(mut self, end: &str) -> Result<Line, Line> {
        let at = self.text.len().saturating_sub(end.len());
        if !self.text.ends_with(end) || self.marks.last().is_some_and(|m| m.end > at) {
            return Err(self);
        }
        self.text.truncate(at);
        cut(&mut self.made, end);
        Ok(self)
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

/// Takes `end` off the last words of `made`.
fn cut(made: &mut Vec<Seg>, end: &str) {
    while matches!(made.last(), Some(Seg::Text(t)) if t.is_empty()) {
        made.pop();
    }
    match made.last_mut() {
        Some(Seg::Text(t) | Seg::Words(t)) if t.ends_with(end) => t.truncate(t.len() - end.len()),
        Some(Seg::Line(of)) => cut(of, end),
        // Not as it was made any more: nobody's sentence.
        _ => made.push(Seg::Text("?".into())),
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
            made: vec![Seg::Other(text.clone())],
            text,
            level: Level::Info,
            area: Area::Engine,
            marks,
            form: ("", ""),
            of_work: false,
            own: 0,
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
            form: ("", text),
            of_work: false,
            own: 0,
            made: vec![Seg::Words(text.into())],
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

impl Eq for Line {}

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

    /// What it is, for [`Line::said`]: words of ours, unless it says otherwise.
    fn seg(&self) -> Seg {
        Seg::Text(Shown(self).to_string())
    }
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
    ($($t:ty),*; $x:ident => $seg:expr) => {$(
        impl Part for $t {
            fn put(&self, f: &mut Formatter) -> fmt::Result {
                Display::fmt(self, f)
            }
            fn seg(&self) -> Seg {
                let $x = *self;
                $seg
            }
        }
    )*};
}
safe!(u8, u16, u32, i32; n => Seg::Count(n.into()));
safe!(i64; n => Seg::Count(n));
safe!(u64, usize; n => Seg::Count(i64::try_from(n).unwrap_or(i64::MAX)));
safe!(f32; x => Seg::Decimal(crate::words::thousandths(f64::from(x))));
safe!(f64; x => Seg::Decimal(crate::words::thousandths(x)));
safe!(bool, char, &'static str; x => Seg::Words(x.to_string()));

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
    fn seg(&self) -> Seg {
        let text = self.1.to_string().chars().map(printable).collect();
        match self.0 {
            Kind::Name | Kind::Person | Kind::SoundCard => Seg::Name(text),
            Kind::Address | Kind::Id | Kind::Path | Kind::Url => Seg::Literal(text),
            Kind::Other => Seg::Other(text),
        }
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

/// A network interface, or an address that stands for one. The names that systems give are shown
/// ("enp3s0", "Ethernet 2"); any other, a bridge's or a tunnel's, was chosen by a person.
pub fn interface(name: &str) -> Line {
    if let Ok(address) = name.parse::<IpAddr>() {
        return crate::entry!(Info, Network, "{}", address);
    }
    let mut line = crate::entry!(Info, Network, "{}", self::name(name));
    if is_a_systems_own(name) {
        line.marks.clear();
    }
    line
}

/// Whether a system names its interfaces so. Not one with a VLAN's number, which a person chose.
fn is_a_systems_own(name: &str) -> bool {
    let numbered = |of: &str, words: &[&str]| {
        let n = words.iter().find_map(|w| of.strip_prefix(w));
        n.is_some_and(|n| n.bytes().all(|b| b.is_ascii_digit()))
    };
    // systemd's: where the card sits ("enP4p65s0", "wlp2s0f1np1"), or its hardware address.
    let placed = ["en", "wl", "ww"].iter().find_map(|w| name.strip_prefix(w));
    let placed = placed.is_some_and(|at| {
        let mut parts = at.split_inclusive(|c: char| c.is_ascii_digit()).peekable();
        let letters = |p: &str| p.trim_end_matches(|c: char| c.is_ascii_digit()).len() <= 2;
        let hex = |a: &str| a.len() == 12 && a.bytes().all(|b| b.is_ascii_hexdigit());
        at.strip_prefix('x').is_some_and(hex)
            || (parts.peek().is_some()
                && at.is_ascii()
                && at.ends_with(|c: char| c.is_ascii_digit())
                && parts.all(letters))
    });
    placed
        || numbered(
            name,
            &[
                "lo",
                "eth",
                "wlan",
                "end",
                "en",
                "bridge",
                "awdl",
                "llw",
                "utun",
                "anpi",
                "ap",
                "Ethernet ",
                "Wi-Fi ",
                "Ethernet",
                "Wi-Fi",
            ],
        )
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
    fn seg(&self) -> Seg {
        Seg::Literal(self.0.to_string().chars().map(printable).collect())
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
    fn seg(&self) -> Seg {
        (**self).seg()
    }
}

macro_rules! addresses {
    ($($t:ty),*) => {$(
        impl Part for $t {
            fn put(&self, f: &mut Formatter) -> fmt::Result {
                put(f, Kind::Address, self)
            }
            fn seg(&self) -> Seg {
                Seg::Literal(self.to_string())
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
    fn seg(&self) -> Seg {
        Seg::Literal(self.to_string())
    }
}

impl Part for SocketAddrV4 {
    fn put(&self, f: &mut Formatter) -> fmt::Result {
        SocketAddr::V4(*self).put(f)
    }
    fn seg(&self) -> Seg {
        Seg::Literal(self.to_string())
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
    fn seg(&self) -> Seg {
        Seg::Line(self.made.clone())
    }
}

impl<T: Part> Part for Option<T> {
    /// Nothing for None.
    fn put(&self, f: &mut Formatter) -> fmt::Result {
        self.as_ref().map_or(Ok(()), |p| p.put(f))
    }
    fn seg(&self) -> Seg {
        self.as_ref().map_or(Seg::Text(String::new()), Part::seg)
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
    fn seg(&self) -> Seg {
        let all = self.0.clone().into_iter().map(|p| p.seg());
        if self.1 == ", " {
            return Seg::List(all.collect());
        }
        let mut made = Vec::new();
        for (n, seg) in all.enumerate() {
            let between = if n > 0 { self.1 } else { "" };
            made.extend([Seg::Text(between.into()), seg]);
        }
        Seg::Line(made)
    }
}

/// Whether `form` has `places` places, each `{}` or `{:.1}`: a value named inside the braces would
/// pass by [`Part`].
#[doc(hidden)]
pub const fn fits(form: &str, places: usize) -> bool {
    let b = form.as_bytes();
    let (mut i, mut found) = (0, 0);
    while i < b.len() {
        if b[i] == b'}' {
            return false;
        }
        if b[i] == b'{' {
            let one = i + 4 < b.len() && b[i + 1] == b':' && b[i + 2] == b'.' && b[i + 3] == b'1';
            i += if one { 4 } else { 1 };
            if i >= b.len() || b[i] != b'}' {
                return false;
            }
            found += 1;
        }
        i += 1;
    }
    found == places
}

/// `entry!(Warn, Stream, "no packets from {}", name(x))`: a [`Line`] of that level and area. The
/// values stand after the words, never inside the braces.
#[macro_export]
macro_rules! entry {
    ($level:ident, $area:ident, $form:literal $(, $part:expr)* $(,)?) => {{
        const {
            let parts: &[&str] = &[$(stringify!($part)),*];
            assert!($crate::line::fits($form, parts.len()), "put the values after the words")
        };
        $crate::line::Line::made(
            $crate::line::Level::$level,
            $crate::line::Area::$area,
            $form,
            &[$(&$part),*],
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

    /// What a Dante output block's name is put before stays what it was: else the log would file it
    /// as an ordinary entry, private as a whole, and count all lines' as one kind.
    #[test]
    fn what_stands_before_a_line_changes_nothing_of_its_kind() {
        let at: Ipv4Addr = "192.0.2.9".parse().unwrap();
        let l = entry!(Error, Sound, "{} fails", at).of_kind("alert: ", "fails");
        let of = entry!(Info, Stream, "{}: ", name("Out 1")).then(l.clone().of_work());
        assert_eq!(of, "Out 1: 192.0.2.9 fails");
        assert_eq!((of.level, of.area), (Level::Error, Area::Sound));
        assert_eq!((of.form(), of.is_of_work()), (l.form(), true));
        assert_eq!(
            parts(&of),
            [(Kind::Name, "Out 1"), (Kind::Address, "192.0.2.9")]
        );
        let twice = entry!(Info, Stream, "for {}, ", name("B")).then(of);
        assert_eq!(twice.own_words(), "192.0.2.9 fails");
        // An end that is words of ours goes; one that a name makes stays.
        assert_eq!(
            twice.without_end(" fails").unwrap(),
            "for B, Out 1: 192.0.2.9"
        );
        let named = entry!(Info, Stream, "at {}", name("it fails"));
        assert_eq!(named.without_end(" fails").unwrap_err(), "at it fails");
    }

    #[test]
    fn an_interface_is_shown_when_a_system_named_it() {
        for own in [
            "lo",
            "lo0",
            "eth0",
            "en0",
            "enp3s0",
            "enP4p65s0",
            "eno1",
            "wlp2s0f1np1",
            "wlan0",
            "end0",
            "enx001dc1123456",
            "awdl0",
            "utun3",
            "Ethernet",
            "Ethernet 2",
            "Wi-Fi",
        ] {
            assert!(interface(own).marks().is_empty(), "{own}");
        }
        for chosen in [
            "br-mallory",
            "enanna",
            "enanna1",
            "eth0.20",
            "wg-home",
            "en",
            "vlan20",
            "Studio A",
            "Ethernet Anna",
            "ethanna0",
            "tail7",
            "",
        ] {
            let line = interface(chosen);
            let marked = parts(&line) == [(Kind::Name, chosen)];
            assert!(marked || matches!(chosen, "en" | ""), "{chosen}");
        }
        let line = interface("192.0.2.7");
        assert_eq!(parts(&line), [(Kind::Address, "192.0.2.7")]);
    }

    #[test]
    fn a_value_named_in_the_words_is_seen() {
        assert!(!fits("a {x}", 1) && !fits("{0}", 1) && !fits("{{{x}", 1) && !fits("a {", 1));
        assert!(fits("a {} {:.1} b", 2) && !fits("a {}", 2) && fits("a", 0));
    }
}

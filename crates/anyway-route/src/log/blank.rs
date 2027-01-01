// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

//! What a report shows of a line. Its marked parts become numbered codes, the same for the same
//! value throughout one report; text that nobody marked is withheld whole. What is left, which
//! should be words of ours and numbers, is searched once more for what looks like an address, an
//! identity, a home folder or the computer's name.

use std::collections::HashMap;
use std::net::{Ipv4Addr, Ipv6Addr};

use anyway_route_core::dante::document::is_legacy_name;
use anyway_route_core::line::{Kind, Line};

use super::entry::Read;

pub struct Blank {
    /// Everything is shown: `--names`.
    shows: bool,
    /// The computer's name, as [`plainly`] has it.
    computer: Option<String>,
    codes: HashMap<String, String>,
    /// Each code and what it stands for, as they came.
    given: Vec<(String, String)>,
    counts: HashMap<&'static str, usize>,
}

impl Blank {
    pub fn new(shows: bool, computer: Option<&str>) -> Blank {
        let computer = computer.map(|c| plainly(c.trim().split('.').next().unwrap_or("")));
        Blank {
            shows,
            computer: computer.filter(|c| !c.is_empty()),
            codes: HashMap::new(),
            given: Vec::new(),
            counts: HashMap::new(),
        }
    }

    /// Whether everything is shown.
    pub fn shows(&self) -> bool {
        self.shows
    }

    /// The codes given, and what each stands for: for the person alone.
    pub fn given(&self) -> &[(String, String)] {
        &self.given
    }

    /// Whether `value` is the computer's name, however it is spelled.
    pub fn is_own(&self, value: &str) -> bool {
        self.computer.as_deref() == Some(&*plainly(value))
    }

    fn code(&mut self, word: &'static str, value: &str) -> String {
        // The computer's name is one name, however it is spelled.
        let own = self.computer.clone().filter(|c| *c == plainly(value));
        let value = own.as_deref().unwrap_or(value);
        if let Some(code) = self.codes.get(value) {
            return code.clone();
        }
        let n = self.counts.entry(word).or_default();
        *n += 1;
        let code = format!("{word}-{n}");
        self.codes.insert(value.to_string(), code.clone());
        self.given.push((code.clone(), value.to_string()));
        code
    }

    /// A private value of this kind, as the report shows it.
    pub fn part(&mut self, kind: Kind, value: &str) -> String {
        if self.shows {
            return value.to_string();
        }
        match kind {
            Kind::Other => format!("[text withheld, {} characters]", value.chars().count()),
            Kind::Name if is_default(value) => value.to_string(),
            Kind::Address if !is_ones_own(value) => value.to_string(),
            Kind::Id => match maker(value) {
                Some(maker) => format!("{maker}-{}", self.code(kind.word(), value)),
                None => self.code(kind.word(), value),
            },
            _ => self.code(kind.word(), value),
        }
    }

    pub fn line(&mut self, line: &Line) -> String {
        if self.shows {
            return line.to_string();
        }
        let mut out = String::new();
        let mut at = 0;
        for m in line.marks() {
            out.push_str(&self.net(&line[at..m.start]));
            out.push_str(&self.part(m.kind, &line[m.start..m.end]));
            at = m.end;
        }
        out.push_str(&self.net(&line[at..]));
        out
    }

    /// An entry of the log.
    pub fn entry(&mut self, e: &Read) -> String {
        let text = match &e.line {
            _ if self.shows => e.text.to_string(),
            Some(line) => self.line(line),
            None => self.part(Kind::Other, e.text),
        };
        format!("{}{text}", e.head)
    }

    /// The second net: what looks private in text that should hold nothing private.
    pub fn net(&mut self, text: &str) -> String {
        if self.shows {
            return text.to_string();
        }
        let mut out = String::with_capacity(text.len());
        let mut rest = text;
        while let Some(c) = rest.chars().next() {
            if let Some(h) = home(rest) {
                out.push_str(h.before);
                out.push_str(&self.code("person", h.person));
                out.push_str(if h.has_folders { "/\u{2026}" } else { "" });
                rest = h.after;
                continue;
            }
            if !is_part(c) {
                out.push(c);
                rest = &rest[c.len_utf8()..];
                continue;
            }
            let len = rest.find(|c| !is_part(c)).unwrap_or(rest.len());
            let (token, after) = rest.split_at(len);
            self.token(token, &mut out);
            rest = after;
        }
        out
    }

    /// As [`Blank::net`], for what the system says of itself: a computer named by one plain word
    /// ("fedora") does not hide that word there.
    pub fn facts(&mut self, text: &str) -> String {
        let plain = |c: &mut String| c.chars().all(char::is_alphabetic);
        let computer = self.computer.take_if(plain);
        let shown = self.net(text);
        self.computer = computer.or(self.computer.take());
        shown
    }

    /// Writes a token with what is private in it replaced, wherever it stands.
    fn token(&mut self, token: &str, out: &mut String) {
        let mut done = 0;
        let mut at = 0;
        let mut before = None;
        while let Some(c) = token[at..].chars().next() {
            let rest = &token[at..];
            // Within a word or a number nothing begins.
            let begins = !before.is_some_and(char::is_alphanumeric);
            let found = begins
                .then(|| self.private(rest, at == 0))
                .flatten()
                .filter(|(_, len)| !rest[*len..].starts_with(char::is_alphanumeric));
            let Some((kind, len)) = found else {
                before = Some(c);
                at += c.len_utf8();
                continue;
            };
            out.push_str(&token[done..at]);
            out.push_str(&match kind {
                // The computer's name, with its domain.
                Kind::Name => self.code("name", &self.computer.clone().unwrap_or_default()),
                kind => self.part(kind, &rest[..len]),
            });
            at += len;
            done = at;
            before = Some('x');
        }
        out.push_str(&token[done..]);
    }

    /// What private thing `text` begins with, and how long it is. `whole`: a word begins here.
    fn private(&self, text: &str, whole: bool) -> Option<(Kind, usize)> {
        // Longer ones are none of these.
        let end = text.char_indices().nth(48).map_or(text.len(), |(n, _)| n);
        let near = &text[..end];
        let run = |ok: fn(char) -> bool| &near[..near.find(|c| !ok(c)).unwrap_or(near.len())];
        if let Some(len) = identity(near) {
            return Some((Kind::Id, len));
        }
        let v4 = run(|c| c.is_ascii_digit() || c == '.').trim_end_matches('.');
        if v4.parse::<Ipv4Addr>().is_ok() {
            return Some((Kind::Address, v4.len()));
        }
        let v6 = run(|c| c.is_ascii_hexdigit() || c == ':');
        // A sentence's or a list's end is not the address's.
        let v6 = match v6.strip_suffix(':') {
            Some(less) if !less.ends_with(':') => less,
            _ => v6,
        };
        // "a::b" after other words is a place in a program.
        let first = v6.split(':').next().unwrap_or("");
        let likely = first.len() > 2 && first.contains(|c: char| c.is_ascii_digit());
        if v6.parse::<Ipv6Addr>().is_ok() && (likely || (whole && v6.len() + 1 >= text.len())) {
            return Some((Kind::Address, v6.len()));
        }
        self.own_name(text).map(|len| (Kind::Name, len))
    }

    /// The computer's name at the start of `text`, in any spelling, and with its domain: how long
    /// it is there.
    fn own_name(&self, text: &str) -> Option<usize> {
        let computer = self.computer.as_deref()?;
        let n = computer.chars().count();
        let len = text.char_indices().nth(n).map_or(text.len(), |(at, _)| at);
        let is = &text[..len];
        if plainly(is) != computer {
            return None;
        }
        let part = |c: char| c.is_alphanumeric() || matches!(c, '.' | '-');
        let after = &text[len..];
        let domain = match after.starts_with('.') {
            true => &after[..after.find(|c| !part(c)).unwrap_or(after.len())],
            false => "",
        };
        let domain = domain.trim_end_matches(['.', '-']);
        // A name that is an ordinary word is told from ours only with its domain, or in capitals.
        let plain = computer.chars().all(char::is_alphabetic);
        let named = !plain || !domain.is_empty() || is != is.to_lowercase();
        named.then_some(len + domain.len())
    }
}

/// A computer's name without the differences that systems make: capitals, and what stands for a
/// space.
fn plainly(name: &str) -> String {
    name.to_lowercase().replace('_', "-")
}

/// What addresses, identities and computers' names are made of.
fn is_part(c: char) -> bool {
    c.is_alphanumeric() || matches!(c, '.' | ':' | '-' | '_')
}

/// A name nobody gave: "Out 3", and beta.8's "Anyway Out 3". A block's own name is a given one,
/// blanked as any other, whatever its description says.
fn is_default(name: &str) -> bool {
    if is_legacy_name(name) {
        return true;
    }
    let (word, n) = name.rsplit_once(' ').unwrap_or((name, ""));
    matches!(word, "Out" | "In") && !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit())
}

/// An address of one device, not a group's, nor one every computer has.
fn is_ones_own(address: &str) -> bool {
    if let Ok(a) = address.parse::<Ipv4Addr>() {
        return !(a.is_multicast() || a.is_loopback() || a.is_unspecified() || a.is_broadcast());
    }
    match address.parse::<Ipv6Addr>() {
        Ok(a) => !(a.is_multicast() || a.is_loopback() || a.is_unspecified()),
        Err(_) => true,
    }
}

/// The maker's half of a hardware address or a clock's identity: its first three bytes.
fn maker(id: &str) -> Option<&str> {
    let id = id.split('/').next().unwrap_or(id);
    let between = if id.contains(':') { ':' } else { '-' };
    let bytes = id.split(between);
    let hex = |b: &str| b.len() == 2 && b.bytes().all(|c| c.is_ascii_hexdigit());
    let n = bytes.clone().count();
    ((n == 6 || n == 8) && bytes.clone().all(hex)).then(|| &id[..8])
}

/// The identity `text` begins with, in one of the forms they are written in: how long it is.
fn identity(text: &str) -> Option<usize> {
    let hex = |of: &str| !of.is_empty() && of.bytes().all(|b| b.is_ascii_hexdigit());
    // A number without a letter is taken for one.
    let not_a_number = |of: &str| of.contains(|c: char| c.is_ascii_alphabetic());
    let begins = |len: usize, is: &dyn Fn(&str) -> bool| {
        let of = text.get(..len)?;
        let ends = !text[len..].starts_with(char::is_alphanumeric);
        (ends && is(of)).then_some(len)
    };
    // AC-DE-48-FF-FE-00-11-22, ac:de:48:00:11:22.
    let apart = |of: &str| maker(of).is_some();
    let uuid = |of: &str| {
        let parts: Vec<&str> = of.split('-').collect();
        let lens: Vec<usize> = parts.iter().map(|p| p.len()).collect();
        parts.iter().all(|p| hex(p)) && (lens == [32] || lens == [8, 4, 4, 4, 12])
    };
    let together = |of: &str| hex(of) && not_a_number(of);
    let clock = |of: &str| hex(of) && of[6..10].eq_ignore_ascii_case("fffe");
    let dotted = |of: &str| {
        let mut parts = of.split('.');
        not_a_number(of) && parts.clone().count() == 3 && parts.all(|p| p.len() == 4 && hex(p))
    };
    // A network adapter that Linux names after its hardware address.
    let adapter = |of: &str| {
        let named = ["enx", "wlx", "wwx"]
            .iter()
            .find_map(|k| of.strip_prefix(k));
        named.is_some_and(hex)
    };
    begins(36, &uuid)
        .or_else(|| begins(32, &uuid))
        .or_else(|| begins(23, &apart))
        .or_else(|| begins(17, &apart))
        .or_else(|| begins(16, &clock))
        .or_else(|| begins(15, &adapter))
        .or_else(|| begins(14, &dotted))
        .or_else(|| begins(12, &together))
}

/// A path into somebody's home folder, or on a disk the system names after somebody.
struct Home<'a> {
    /// The folder of homes.
    before: &'a str,
    person: &'a str,
    /// More folders of theirs follow, which are left out.
    has_folders: bool,
    /// From the last folder's end on.
    after: &'a str,
}

/// Whose home `text` begins with.
fn home(text: &str) -> Option<Home<'_>> {
    const SLASHES: [char; 2] = ['/', '\\'];
    let homes = ["/home/", "/Users/", "\\Users\\", "/media/"];
    let len = homes
        .iter()
        .find_map(|h| text.starts_with(h).then_some(h.len()))?;
    // A backslash may be written as two.
    let len = text.len() - text[len..].trim_start_matches('\\').len();
    let (before, rest) = text.split_at(len);
    // A name may hold spaces, so a path goes on to where it cannot.
    let path = &rest[..rest.find(['"', '\n', ')', ';']).unwrap_or(rest.len())];
    let person = &path[..path.find(SLASHES).unwrap_or(path.len())];
    let last = path.rfind(SLASHES).unwrap_or(person.len());
    let folders = path.get(person.len()..last).unwrap_or("");
    (!person.is_empty()).then(|| Home {
        before,
        person,
        has_folders: !folders.trim_matches(SLASHES).is_empty(),
        after: &rest[last..],
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use anyway_route_core::entry;
    use anyway_route_core::line::{id, name, other, person};

    #[test]
    fn the_same_value_has_the_same_code_and_nothing_else_is_touched() {
        let mut b = Blank::new(false, Some("Stage-Pi.example.org"));
        let to = Ipv4Addr::new(192, 0, 2, 5);
        let l = entry!(Info, Clock, "clock of {} at {}: a clock", name("clock"), to);
        assert_eq!(b.line(&l), "clock of name-1 at addr-1: a clock");
        let l = entry!(
            Info,
            Clock,
            "{} and {} by {}",
            name("a"),
            to,
            person("clock")
        );
        assert_eq!(b.line(&l), "name-2 and addr-1 by name-1");
        assert_eq!(b.given().len(), 3);
        let l = entry!(
            Info,
            Clock,
            "{}: {}",
            name("Out 12"),
            other("what a library said")
        );
        assert_eq!(b.line(&l), "Out 12: [text withheld, 19 characters]");
        let group = Ipv4Addr::new(239, 69, 1, 2);
        assert_eq!(
            b.line(&entry!(Info, Stream, "to {}:{}", group, 5004)),
            "to 239.69.1.2:5004"
        );
        let clock = entry!(Info, Clock, "{}", id("00-1D-C1-FF-FE-12-34-56"));
        assert_eq!(b.line(&clock), "00-1D-C1-id-1");
    }

    /// F10: a block's name is one a person gave, blanked as any other, whatever its description
    /// says; only beta.8's "Anyway Out 3", which nobody gave, is shown.
    #[test]
    fn the_log_blanks_a_blocks_name_and_keeps_only_the_legacy_anyway_out_n() {
        let mut b = Blank::new(false, None);
        let l = entry!(Info, Stream, "{} goes on", name("Stage amps"));
        assert_eq!(b.line(&l), "name-1 goes on");
        let l = entry!(Info, Stream, "{} goes on", name("Anyway Out 3"));
        assert_eq!(b.line(&l), "Anyway Out 3 goes on");
        for given in [
            "Anyway Out",
            "Anyway Out 3 ",
            "Anyway Out three",
            "Anyway out",
        ] {
            assert!(!is_default(given), "{given}");
        }
    }

    #[test]
    fn the_second_net_finds_what_nobody_marked() {
        let mut b = Blank::new(false, Some("Stage-Pi.example.org"));
        for (text, shown) in [
            ("at 192.0.2.7:5004.", "at addr-1:5004."),
            ("(2001:db8::7)", "(addr-2)"),
            ("from 192.0.2.7", "from addr-1"),
            ("to 239.1.2.3 on 127.0.0.1", "to 239.1.2.3 on 127.0.0.1"),
            ("ac:de:48:00:11:22 is", "ac:de:48-id-1 is"),
            ("0b6a1f9e-3f0e-4d65-9a70-1fd1b1f0a3c1", "id-2"),
            ("on enx001dc1123456:", "on id-3:"),
            ("in /home/anna/x.toml", "in /home/person-1/x.toml"),
            (
                "C:\\Users\\Anna Smith\\AppData",
                "C:\\Users\\person-2\\AppData",
            ),
            ("http://stage-pi.local:8080/", "http://name-1:8080/"),
            ("STAGE-PI", "name-1"),
            (
                "version 0.1.0-beta.8, 12:04:05, 3.2 s",
                "version 0.1.0-beta.8, 12:04:05, 3.2 s",
            ),
        ] {
            assert_eq!(b.net(text), shown);
        }
        // A computer named as a word of ours.
        let mut b = Blank::new(false, Some("clock"));
        assert_eq!(b.net("the clock of clock.local"), "the clock of name-1");
    }

    #[test]
    fn the_second_net_knows_other_spellings() {
        let mut b = Blank::new(false, Some("Wandas-Rack.example.org"));
        for text in [
            "udp:192.0.2.7",
            "udp:192.0.2.7:500",
            "192.0.2.1-192.0.2.7",
            "192.0.2.7_5004",
            "IEEE1588-2008:AC-DE-48-FF-FE-99-88-77:0",
            "001dc1998877",
            "001d.c199.8877",
            "udp:2001:db8::7",
            "C:\\\\Users\\\\Anna\\\\x",
            "/run/media/anna/disk",
            "host.wandas-rack.local",
            "wandas_rack",
            "x-wandas-rack",
            "Wandas-Rack_2",
            "/home/anna/Kunde Mallory/x.rs",
        ] {
            let shown = b.net(text).to_lowercase();
            for word in [
                "192.0.2.7",
                "99-88-77",
                "8877",
                "db8",
                "anna",
                "wanda",
                "mallory",
            ] {
                assert!(!shown.contains(word), "{text}: {shown}");
            }
        }
        // What is ours stays.
        for text in [
            "12:04:05 on 2026-12-26",
            "core::panicking::panic_fmt",
            "libc 0.2.191, 48000 Hz, 123456789012 ns",
            "a::b::c",
            "h0123456789abcdef",
        ] {
            assert_eq!(b.net(text), text);
        }
        let one = b.net("wandas-rack");
        assert_eq!(
            b.net("http://WANDAS-RACK.local:80/"),
            format!("http://{one}:80/")
        );
        assert_eq!(b.part(Kind::Name, "Wandas-Rack"), one);
    }

    #[test]
    fn with_names_all_is_shown() {
        let mut b = Blank::new(true, Some("x1"));
        let l = entry!(Info, Clock, "{} {}", name("Desk"), other("said"));
        assert_eq!(b.line(&l), "Desk said");
        assert_eq!(b.net("192.0.2.7 on x1"), "192.0.2.7 on x1");
        assert!(b.given().is_empty());
    }
}

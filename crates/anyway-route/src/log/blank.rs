// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

//! What a report shows of a line. Its marked parts become numbered codes, the same for the same
//! value throughout one report; text that nobody marked is withheld whole. What is left, which
//! should be words of ours and numbers, is searched once more for what looks like an address, an
//! identity, a home folder or the computer's name.

use std::collections::HashMap;
use std::net::{Ipv4Addr, Ipv6Addr};

use anyway_route_core::line::{Kind, Line};

use super::entry::Read;

pub struct Blank {
    /// Everything is shown: `--names`.
    shows: bool,
    /// The computer's name, in lower case.
    computer: Option<String>,
    codes: HashMap<String, String>,
    /// Each code and what it stands for, as they came.
    given: Vec<(String, String)>,
    counts: HashMap<&'static str, usize>,
}

impl Blank {
    pub fn new(shows: bool, computer: Option<&str>) -> Blank {
        let computer = computer.map(|c| c.trim().split('.').next().unwrap_or("").to_lowercase());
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

    fn code(&mut self, word: &'static str, value: &str) -> String {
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
            if let Some((user, len)) = home(rest) {
                let end = len + user.len();
                out.push_str(&rest[..len]);
                out.push_str(&self.code("person", user));
                rest = &rest[end..];
                continue;
            }
            if !is_part(c) {
                out.push(c);
                rest = &rest[c.len_utf8()..];
                continue;
            }
            let len = rest.find(|c| !is_part(c)).unwrap_or(rest.len());
            let (token, after) = rest.split_at(len);
            out.push_str(&self.token(token));
            rest = after;
        }
        out
    }

    fn token(&mut self, token: &str) -> String {
        // A sentence's end is not the address's.
        let bare = token.trim_end_matches(['.', ':', '-']);
        let end = &token[bare.len()..];
        let (host, port) = match bare.rsplit_once(':') {
            Some((host, _)) if host.parse::<Ipv4Addr>().is_ok() => (host, &bare[host.len()..]),
            _ if bare.parse::<Ipv6Addr>().is_ok() || bare.parse::<Ipv4Addr>().is_ok() => (bare, ""),
            _ => return format!("{}{end}", self.word(bare)),
        };
        format!("{}{port}{end}", self.part(Kind::Address, host))
    }

    fn word(&mut self, word: &str) -> String {
        if maker(word).is_some() || is_uuid(word) || is_named_by_address(word) {
            return self.part(Kind::Id, word);
        }
        let Some(computer) = self.computer.clone() else {
            return word.to_string();
        };
        let low = word.to_lowercase();
        // A name that is an ordinary word is told from ours only with its domain.
        let plain = computer.chars().all(char::is_alphabetic);
        let (host, port) = word.split_once(':').unwrap_or((word, ""));
        let named = low
            .split(':')
            .next()
            .and_then(|h| h.strip_prefix(&computer));
        let named = named.is_some_and(|domain| {
            domain.starts_with('.') || (domain.is_empty() && (!plain || word != low))
        });
        match named {
            true if port.is_empty() => self.code("name", host),
            true => format!("{}:{port}", self.code("name", host)),
            false => word.to_string(),
        }
    }
}

/// What addresses, identities and computers' names are made of.
fn is_part(c: char) -> bool {
    c.is_alphanumeric() || matches!(c, '.' | ':' | '-' | '_')
}

/// A name nobody gave: "Out 3".
fn is_default(name: &str) -> bool {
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

/// A network adapter that Linux names after its hardware address: "enx001dc1123456".
fn is_named_by_address(word: &str) -> bool {
    let of = ["enx", "wlx", "wwx"]
        .iter()
        .find_map(|k| word.strip_prefix(k));
    of.is_some_and(|a| a.len() == 12 && a.bytes().all(|b| b.is_ascii_hexdigit()))
}

fn is_uuid(word: &str) -> bool {
    let bare: String = word.split('-').collect();
    let whole = bare.len() == 32 && bare.bytes().all(|b| b.is_ascii_hexdigit());
    whole && matches!(word.len(), 32 | 36)
}

/// At the start of `text`, a folder of homes, and whose home follows it: the person and the
/// length of what stands before.
fn home(text: &str) -> Option<(&str, usize)> {
    let len = ["/home/", "/Users/", "\\Users\\"]
        .iter()
        .find_map(|h| text.starts_with(h).then_some(h.len()))?;
    let rest = &text[len..];
    // Up to the next folder; a name may hold spaces.
    let end = rest.find(['/', '\\', '"', '\n', ')', ';']);
    let user = &rest[..end.unwrap_or(rest.len())];
    (!user.is_empty()).then_some((user, len))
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
            ("STAGE-PI", "name-2"),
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
    fn with_names_all_is_shown() {
        let mut b = Blank::new(true, Some("x1"));
        let l = entry!(Info, Clock, "{} {}", name("Desk"), other("said"));
        assert_eq!(b.line(&l), "Desk said");
        assert_eq!(b.net("192.0.2.7 on x1"), "192.0.2.7 on x1");
        assert!(b.given().is_empty());
    }
}

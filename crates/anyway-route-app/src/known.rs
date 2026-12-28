// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

//! The devices the person added or paired with, kept in the core's state from the moment they
//! did, whether or not the device has answered, so that the next start mirrors them again with
//! nothing typed: one `host:port` a line, the host an IPv4 address, an IPv6 one in brackets or
//! a name as the person typed it (looked up at each connection, never kept as an address), the
//! most recently added or reached last, at most [`OWN_MOST`]. A device the phone has only
//! because an engine lists it, Bonjour announced
//! it or a search found it is not kept: it is found again there, and judged again
//! ([`crate::control`]).
//!
//! After a device's line, one that begins with `# id` says which device it is, as it said when it
//! first answered: its device ID and its name. So another that answers at that address one day
//! is not taken for it ([`crate::control`]). One that begins with `# answered` says when it
//! last answered, in seconds since 1970, to the hour or so: a list grown over the years can be
//! gone through by it. `# answers noted since` says from when on that is done. An earlier
//! version passes over such lines.
//!
//! What can be read of a damaged file is kept: a line that is no device is passed over, and
//! the others count.
//!
//! **Lists saved by an earlier version** kept every device reached and did not say which were
//! only found, or could be wrong about it. They have no [`HEAD`] line. None of theirs is lost:
//! each is kept, marked with a `?`, listed, and connected to only where a found device may be, until the person adds it
//! again. An earlier version reads a list written now as it read its own, without the marked
//! ones, the names and the IPv6 addresses.

use std::io::Read;
use std::net::SocketAddrV4;
use std::path::PathBuf;
use std::sync::Arc;

use crate::files::Kept;

/// The file in the core's state directory.
pub const FILE: &str = "known-devices.txt";

/// The first line of a list that says whose each device is. Not the line of the builds before
/// a search and a device let go stopped counting as the person's ("# the person's own; ..."),
/// which could save a stranger as theirs: a list of theirs does not say.
pub const HEAD: &str = "# chosen by the person; a line that begins with ? is not known to be";

/// What a line begins with whose device is not known to be the person's own.
const UNSURE: char = '?';

/// The most kept while any of them is not known to be the person's: past it the oldest of
/// those is let go.
pub const MOST: usize = 64;

/// The most of the person's own kept. None is ever let go for another: one added past it is
/// not kept, and that is said ([`Known::full`]), until the person forgets one.
pub const OWN_MOST: usize = 256;

/// The most of the file read: far more than a full list.
const READ_MOST: u64 = 1024 * 1024;

/// A device kept.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Entry {
    /// `host:port`.
    pub id: String,
    /// The person added it or paired with it; false: from a list that did not say.
    pub own: bool,
    /// Which device it is; None: it has not said yet.
    pub who: Option<Who>,
    /// When it last answered, in seconds since 1970; None: never, or it was not noted.
    pub answered: Option<u64>,
    /// Of `answered`, what the file says.
    written: Option<u64>,
    /// For one that says no device ID: the name it answered by last, to show (never proof of
    /// which device it is). None with `who`.
    pub name: Option<String>,
}

/// Which device one is, as it says itself.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Who {
    /// Its device ID, never zero.
    pub aid: [u8; 16],
    pub name: String,
}

/// The most bytes of a name kept, so that no name crowds the devices out of the file.
const NAME_BYTES: usize = 255;

/// What the line begins with that says which device the one on the line before is.
const WHO: &str = "# id ";

/// Likewise for when it last answered.
const ANSWERED: &str = "# answered ";

/// Likewise for the name of one that says no device ID: after the others, for a version that
/// does not know the line passes it over and reads the others still.
const NAME: &str = "# name ";

/// Since when the last answers are noted, a line after [`HEAD`]: a device with none noted has
/// not answered since then, or since it was added.
const NOTED_SINCE: &str = "# answers noted since ";

/// How much later an answer must be to be written down: the file is not written again for each.
const ANSWERED_STEP_S: u64 = 3_600;

/// 2026-12-22: no answer was noted before. An earlier time is a damaged line, or a clock that
/// is not set.
pub const NOTED_FROM_S: u64 = 1_797_897_600;

/// A time as written in the list; None for one that cannot be.
fn time(text: &str) -> Option<u64> {
    let at: u64 = text.trim().parse().ok()?;
    (at >= NOTED_FROM_S).then_some(at)
}

/// A noted time as it is given out at `now`: no later than now, for it was noted by a clock
/// that was ahead. What is kept is not changed: it may be this clock that is behind. One that
/// is not set changes nothing.
pub fn given(at: u64, now: u64) -> u64 {
    if now < NOTED_FROM_S {
        at
    } else {
        at.min(now)
    }
}

/// Now, in seconds since 1970.
pub fn unix_s() -> u64 {
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH);
    now.map_or(0, |d| d.as_secs())
}

impl Who {
    /// None for a device that says no ID. A name is kept to 255 bytes.
    pub fn new(aid: [u8; 16], name: &str) -> Option<Who> {
        (aid != [0; 16]).then_some(Who {
            aid,
            name: kept_name(name),
        })
    }

    /// Its device ID as text: 32 hex digits.
    pub fn hex(aid: &[u8; 16]) -> String {
        aid.iter().map(|b| format!("{b:02x}")).collect()
    }

    fn line(&self) -> String {
        let hex = Who::hex(&self.aid);
        format!("{WHO}{hex} {}\n", self.name)
    }

    fn read(line: &str) -> Option<Who> {
        let (hex, name) = line
            .strip_prefix(WHO)?
            .split_once(' ')
            .unwrap_or((&line[WHO.len()..], ""));
        if hex.len() != 32 || !hex.bytes().all(|b| b.is_ascii_hexdigit()) {
            return None;
        }
        let aid = u128::from_str_radix(hex, 16).ok()?.to_be_bytes();
        Who::new(aid, name)
    }
}

/// A name as it is kept: no control characters, trimmed, at most 255 bytes.
pub fn kept_name(name: &str) -> String {
    let name: String = name.chars().filter(|c| !c.is_control()).collect();
    let mut name = name.trim().to_string();
    let cut = (0..=NAME_BYTES).rev().find(|&i| name.is_char_boundary(i));
    name.truncate(cut.unwrap_or(0));
    name
}

/// The list, and where it is kept.
pub struct Known {
    file: Arc<Kept>,
    entries: Vec<Entry>,
    /// Since when the last answers are noted ([`NOTED_SINCE`]).
    since: u64,
}

/// The list as it is to be written: by [`Note::write`], after the lock it was made under.
pub struct Note {
    file: Arc<Kept>,
    number: u64,
    text: String,
}

impl Note {
    /// `text`, made now, is to be in `file`.
    pub(crate) fn of(file: &Arc<Kept>, text: String) -> Note {
        Note {
            number: file.number(),
            file: Arc::clone(file),
            text,
        }
    }

    pub fn write(self) {
        self.file.keep(self.number, self.text);
    }
}

impl Known {
    /// What `path` holds: lines that are no `host:port` are passed over, and a repeat is kept
    /// once.
    pub fn load(path: PathBuf) -> Known {
        Known::load_at(path, unix_s())
    }

    /// The list as another app keeps it: nothing of what changes here is written.
    pub fn only_read(self) -> Known {
        self.file.only_read();
        self
    }

    /// The file, for who writes it on a thread of its own ([`Kept::by`]).
    pub fn file(&self) -> Arc<Kept> {
        self.file.clone()
    }

    /// [`Known::load`] at `now`.
    fn load_at(path: PathBuf, now: u64) -> Known {
        let mut bytes = Vec::new();
        if let Ok(file) = std::fs::File::open(&path) {
            // What was read before an error is still read.
            let _ = file.take(READ_MOST).read_to_end(&mut bytes);
        }
        let text = String::from_utf8_lossy(&bytes);
        let says = text.lines().next().map(str::trim) == Some(HEAD);
        let mut entries: Vec<Entry> = Vec::new();
        // Whether the line before was a device's.
        let mut after_one = false;
        let mut since = None;
        // Whether the lines since the last device's own are all of it: its name may follow.
        let mut name_due = false;
        for line in text.lines().map(str::trim) {
            let name_ok = std::mem::take(&mut name_due);
            if let Some(name) = line.strip_prefix(NAME) {
                let e = entries.last_mut().filter(|e| name_ok && e.who.is_none());
                if let Some(e) = e {
                    let name = kept_name(name);
                    e.name = (!name.is_empty()).then_some(name);
                }
                continue;
            }
            if let Some(at) = line.strip_prefix(NOTED_SINCE) {
                since = since.or(time(at));
                continue;
            }
            let one = entries.last_mut().filter(|_| after_one);
            if let Some(who) = Who::read(line) {
                // A second one is of a device whose own line is lost, and so is what follows.
                match one.filter(|e| e.who.is_none() && e.answered.is_none()) {
                    Some(e) => {
                        e.who = Some(who);
                        name_due = name_ok;
                    }
                    None => after_one = false,
                }
                continue;
            }
            if let Some(at) = line.strip_prefix(ANSWERED) {
                if let Some(e) = one.filter(|e| e.answered.is_none()) {
                    e.answered = time(at);
                    e.written = e.answered;
                }
                name_due = name_ok;
                after_one = false;
                continue;
            }
            // A damaged line of its own does not part the next one from it.
            after_one &= line.starts_with(WHO.trim_end());
            let (own, address) = match line.strip_prefix(UNSURE) {
                Some(rest) => (false, rest.trim()),
                None => (says, line),
            };
            if let Some(id) = kept_as(address) {
                // Only a version that says whose each is writes a name or an IPv6 address: one
                // without the mark is theirs, though the first line be damaged.
                let own = own || (!line.starts_with(UNSURE) && id.parse::<SocketAddrV4>().is_err());
                entries.retain(|e| !e.id.eq_ignore_ascii_case(&id));
                entries.push(Entry {
                    id,
                    own,
                    who: None,
                    answered: None,
                    written: None,
                    name: None,
                });
                after_one = true;
                name_due = true;
            }
        }
        bound(&mut entries);
        Known {
            file: Arc::new(Kept::new(path)),
            entries,
            since: since.unwrap_or(now),
        }
    }

    pub fn entries(&self) -> &[Entry] {
        &self.entries
    }

    /// Since when the last answers are noted, in seconds since 1970: one without has not
    /// answered since then, or since it was added.
    pub fn noted_since(&self) -> u64 {
        self.since
    }

    /// Keeps `id` as the person's own, the most recently added or reached. The list to write is
    /// given back, to be written once the lock `self` is held under is let go. None when `id`
    /// is no `host:port` (a Dante device's key) or is already the last one.
    pub fn note(&mut self, id: &str) -> Option<Note> {
        let id = kept_as(id)?;
        let last = self.entries.last().is_some_and(|e| e.own && e.id == id);
        if last || !self.keeps(&id) && self.full() {
            return None;
        }
        let was = |e: &Entry| e.id.eq_ignore_ascii_case(&id);
        let at = self.entries.iter().position(was);
        let old = at.map(|i| self.entries.remove(i));
        let (who, answered, name) = old.map_or((None, None, None), |e| (e.who, e.answered, e.name));
        let written = answered;
        self.entries.push(Entry {
            id,
            own: true,
            who,
            answered,
            written,
            name,
        });
        bound(&mut self.entries);
        Some(self.list())
    }

    /// Which device `id`, one of the person's own, is from now on; None: whichever answers
    /// next. The list to write, as [`Known::note`] gives it; None when nothing changed.
    pub fn is(&mut self, id: &str, who: Option<Who>) -> Option<Note> {
        let same = |e: &&mut Entry| e.own && e.id.eq_ignore_ascii_case(id);
        let entry = self.entries.iter_mut().find(same)?;
        if entry.who == who {
            return None;
        }
        // Another device from now on: when the one before answered is not its.
        let aid = |w: &Option<Who>| w.as_ref().map(|w| w.aid);
        if entry.who.is_some() && aid(&entry.who) != aid(&who) {
            entry.answered = None;
        }
        if who.is_some() {
            entry.name = None;
        }
        entry.who = who;
        Some(self.list())
    }

    /// The name device `id`, one of the person's own that says no device ID, is told by from
    /// now on. The list to write; None when nothing changed, or it says an ID.
    pub fn named(&mut self, id: &str, name: &str) -> Option<Note> {
        let same = |e: &&mut Entry| e.own && e.id.eq_ignore_ascii_case(id);
        let entry = self.entries.iter_mut().find(same)?;
        let name = kept_name(name);
        if entry.who.is_some() || name.is_empty() || entry.name.as_deref() == Some(name.as_str()) {
            return None;
        }
        entry.name = Some(name);
        Some(self.list())
    }

    /// Each of `ids`, the person's own, answers `now` (seconds since 1970). The list to write,
    /// with the times of all; None while what the file says of each is within the hour. A clock
    /// that is not set says nothing.
    pub fn answered<'a>(
        &mut self,
        ids: impl IntoIterator<Item = &'a str>,
        now: u64,
    ) -> Option<Note> {
        if now < NOTED_FROM_S {
            return None;
        }
        let mut due = false;
        for id in ids {
            let same = |e: &&mut Entry| e.own && e.id.eq_ignore_ascii_case(id);
            let Some(entry) = self.entries.iter_mut().find(same) else {
                continue;
            };
            entry.answered = Some(now);
            let near = |at: u64| at.abs_diff(now) <= ANSWERED_STEP_S;
            due |= !entry.written.is_some_and(near);
        }
        due.then(|| self.list())
    }

    /// Keeps `id` no more. The list to write, as [`Known::note`] gives it; None when it was not
    /// kept.
    pub fn forget(&mut self, id: &str) -> Option<Note> {
        let before = self.entries.len();
        self.entries.retain(|e| !e.id.eq_ignore_ascii_case(id));
        (self.entries.len() < before).then(|| self.list())
    }

    /// Whether `id` is kept as the person's own.
    pub fn keeps(&self, id: &str) -> bool {
        let same = |e: &Entry| e.own && e.id.eq_ignore_ascii_case(id);
        self.entries.iter().any(same)
    }

    /// The person's own that are kept, in lower case.
    pub fn own(&self) -> std::collections::BTreeSet<String> {
        let own = self.entries.iter().filter(|e| e.own);
        own.map(|e| e.id.to_ascii_lowercase()).collect()
    }

    /// Whether as many of the person's own are kept as may be.
    pub fn full(&self) -> bool {
        self.entries.iter().filter(|e| e.own).count() >= OWN_MOST
    }

    /// Why the list as it is now is not in the file ([`Kept::trouble`]).
    pub fn trouble(&self) -> Option<String> {
        self.file.trouble()
    }

    fn list(&mut self) -> Note {
        let mut text = format!("{HEAD}\n");
        if self.since >= NOTED_FROM_S {
            text.push_str(&format!("{NOTED_SINCE}{}\n", self.since));
        }
        for e in &mut self.entries {
            e.written = e.answered;
            if !e.own {
                text.push(UNSURE);
                text.push(' ');
            }
            text.push_str(&e.id);
            text.push('\n');
            if let Some(who) = &e.who {
                text.push_str(&who.line());
            }
            if let Some(at) = e.answered {
                text.push_str(&format!("{ANSWERED}{at}\n"));
            }
            if let Some(name) = e.name.as_ref().filter(|_| e.who.is_none()) {
                text.push_str(&format!("{NAME}{name}\n"));
            }
        }
        Note {
            file: self.file.clone(),
            number: self.file.number(),
            text,
        }
    }
}

/// How `id` is written in the list: an address and port in their usual form, a host name and
/// port as given, and an IPv6 address with an interface's name (`[<address>%en0]:65000`) too.
/// None for anything else: a line of the list must read back as itself.
pub fn kept_as(id: &str) -> Option<String> {
    // The key of a second device at one address ([`crate::control`]). An earlier version reads
    // no device there, and keeps the first.
    if let Some((place, which)) = id.split_once('#') {
        let plain = |c: char| c.is_ascii_alphanumeric() || c == '.';
        let ok = !which.is_empty() && which.len() <= 600 && which.chars().all(plain);
        let place = kept_as(place)?;
        return ok.then(|| format!("{place}#{which}"));
    }
    if let Some(at) = anyway_route_core::reach::literal(id) {
        return Some(at.to_string());
    }
    let (host, port) = id.rsplit_once(':')?;
    let name = |c: char| c.is_alphanumeric() || matches!(c, '-' | '.' | '_');
    // With no letter it is a broken address, not a name.
    let zoned = |host: &str| {
        let inner = host.strip_prefix('[')?.strip_suffix(']')?;
        let (ip, zone) = inner.split_once('%')?;
        let ok = !zone.is_empty() && zone.len() <= 64 && zone.chars().all(name);
        (ok && ip.parse::<std::net::Ipv6Addr>().is_ok()).then_some(())
    };
    let ok = zoned(host).is_some()
        || host.len() <= 253 && host.chars().all(name) && host.chars().any(char::is_alphabetic);
    (ok && port.parse::<u16>().is_ok_and(|p| p != 0)).then(|| id.to_string())
}

/// Lets go of the oldest not known to be the person's past [`MOST`].
fn bound(entries: &mut Vec<Entry>) {
    while entries.len() > MOST {
        let Some(oldest) = entries.iter().position(|e| !e.own) else {
            break;
        };
        entries.remove(oldest);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp(tag: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("anyway-known-{}-{tag}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d.join(FILE)
    }

    /// Notes `id` and writes the list; whether there was one to write.
    fn note(k: &mut Known, id: &str) -> bool {
        k.note(id).map(Note::write).is_some()
    }

    /// The entries as `address:port`, with a `?` before one not known to be the person's.
    fn shown(k: &Known) -> Vec<String> {
        let mark = |e: &Entry| if e.own { "" } else { "?" };
        let entries = k.entries().iter();
        entries.map(|e| format!("{}{}", mark(e), e.id)).collect()
    }

    #[test]
    fn what_is_noted_is_loaded_again() {
        let path = temp("again");
        let mut k = Known::load(path.clone());
        assert!(k.entries().is_empty());
        assert!(note(&mut k, "192.0.2.10:65000"));
        assert!(note(&mut k, "192.0.2.11:65000"));
        assert!(!note(&mut k, "192.0.2.11:65000"), "already the last");
        assert!(note(&mut k, "192.0.2.10:65000"), "moved to the end");
        let again = Known::load(path);
        assert_eq!(shown(&again), ["192.0.2.11:65000", "192.0.2.10:65000"]);
    }

    #[test]
    fn an_address_of_either_kind_and_a_name_are_kept_as_typed_and_nothing_else() {
        let path = temp("only");
        let mut k = Known::load(path.clone());
        let all = [
            "192.0.2.12:65000",
            "[2001:db8::1]:65000",
            "[2001:db8::2%4]:65001",
            "Stage-Left.example:65000",
            "b\u{fc}hne.example:65000",
            "localhost:1",
            "[2001:db8::3%en0]:65000",
        ];
        for id in all {
            assert!(note(&mut k, id), "{id}");
        }
        assert_eq!(shown(&Known::load(path.clone())), all);
        for not in [
            "junk",
            "dante:192.0.2.40",
            "",
            ":65000",
            "amp.example:0",
            "amp.example:65536",
            "192.0.2.300:65000",
            "two words:65000",
            "[2001:db8::3%]:65000",
            "[2001:db8::3%a b]:65000",
            "[amp%en0]:65000",
            "a\nb:65000",
            "?amp.example:65000",
            "# amp:65000",
        ] {
            assert!(!note(&mut k, not), "{not:?}");
        }
        // The same name in another case is the same, and an address in another form.
        assert!(note(&mut k, "stage-left.EXAMPLE:65000"));
        assert!(note(&mut k, "[2001:DB8:0::1]:65000"));
        let k = Known::load(path);
        assert_eq!(k.entries().len(), all.len());
        assert_eq!(k.entries()[6].id, "[2001:db8::1]:65000");
    }

    #[test]
    fn what_can_be_read_of_a_damaged_list_is_kept() {
        let path = temp("damaged");
        let mut bytes = format!("{HEAD}\n192.0.2.1:65000\n").into_bytes();
        bytes.extend(b"192.0.2.\xff\xfe2:65000\namp.\xc3:65000\n\0\0\0\n");
        bytes.extend(b"amp.example:65000\r\n? 192.0.2.3:65000\n[2001:db8::1]:65000\n192.0.2.4:65");
        std::fs::write(&path, &bytes).unwrap();
        let want = [
            "192.0.2.1:65000",
            "amp.example:65000",
            "?192.0.2.3:65000",
            "[2001:db8::1]:65000",
            "192.0.2.4:65",
        ];
        assert_eq!(shown(&Known::load(path.clone())), want);
        // The first line damaged: the IPv4 ones may be an old list's, the others cannot be.
        bytes[3] = 0xff;
        std::fs::write(&path, &bytes).unwrap();
        let k = shown(&Known::load(path));
        assert_eq!(k[0], "?192.0.2.1:65000");
        assert_eq!((k[1].as_str(), k[3].as_str()), (want[1], want[3]));
    }

    #[test]
    fn which_device_each_is_is_kept_beside_it() {
        let path = temp("who");
        let mut k = Known::load(path.clone());
        let who = |n: u8, name: &str| Who::new([n; 16], name);
        note(&mut k, "192.0.2.1:65000");
        note(&mut k, "amp.example:65000");
        note(&mut k, "192.0.2.3:65000");
        k.is("192.0.2.1:65000", who(1, "Stage left \u{2014} 1\n# id"))
            .unwrap()
            .write();
        k.is("AMP.example:65000", who(0xab, "")).unwrap().write();
        assert!(
            k.is("amp.example:65000", who(0xab, "")).is_none(),
            "the same"
        );
        assert!(k.is("192.0.2.9:65000", who(1, "x")).is_none(), "not kept");
        assert_eq!(Who::new([0; 16], "says none"), None);
        let long = Who::new([1; 16], &"\u{20ac}".repeat(200)).unwrap().name;
        assert_eq!((long.len(), long.chars().count()), (255, 85));
        // Reached again it moves to the end, and is who it was.
        note(&mut k, "192.0.2.1:65000");
        let of =
            |k: &Known| -> Vec<Option<Who>> { k.entries().iter().map(|e| e.who.clone()).collect() };
        let want = [who(0xab, ""), None, who(1, "Stage left \u{2014} 1# id")];
        assert_eq!(of(&k), want);
        assert_eq!(of(&Known::load(path.clone())), want);
        // The addresses are lines of their own still, as an earlier version reads them.
        let text = std::fs::read_to_string(&path).unwrap();
        let earlier = text.lines().filter(|l| l.parse::<SocketAddrV4>().is_ok());
        assert_eq!(earlier.count(), 2);
        // Damaged, or after no device's line: that one is not known, the devices are.
        let bad = text.replace("# id abab", "# id zbab").replace(
            "192.0.2.3:65000",
            "junk\n# id 00000000000000000000000000000001 x",
        );
        std::fs::write(&path, bad).unwrap();
        let k = Known::load(path);
        assert_eq!(of(&k), [None, who(1, "Stage left \u{2014} 1# id")]);
    }

    #[test]
    fn when_each_last_answered_is_kept_to_the_hour() {
        let path = temp("answered");
        let day = NOTED_FROM_S + 86_400;
        let load = |now: u64| Known::load_at(path.clone(), now);
        let mut k = load(day);
        let (a, b) = ("192.0.2.1:65000", "amp.example:65000");
        note(&mut k, a);
        note(&mut k, b);
        let of =
            |k: &Known| -> Vec<Option<u64>> { k.entries().iter().map(|e| e.answered).collect() };
        assert_eq!(of(&k), [None, None]);
        k.answered([a, "192.0.2.9:65000"], day).unwrap().write();
        // Within the hour it is known, and not written.
        assert!(k.answered([a], day + 3_600).is_none());
        assert_eq!(of(&k), [Some(day + 3_600), None]);
        assert_eq!(of(&load(day + 9_000)), [Some(day), None]);
        // One that is due has all written: no other is due on its own soon after.
        k.answered([b], day + 3_601).unwrap().write();
        assert_eq!(
            of(&load(day + 9_000)),
            [Some(day + 3_600), Some(day + 3_601)]
        );
        assert!(k.answered([a, "AMP.example:65000"], day + 7_200).is_none());
        // Added again, and with a new name, it keeps it; another device in its place has not.
        k.is(a, Who::new([1; 16], "Desk")).unwrap().write();
        note(&mut k, a);
        assert_eq!(of(&load(day + 9_000)), [Some(day + 7_200); 2]);
        assert!(k.is(a, Who::new([1; 16], "Desk 2")).is_some());
        assert_eq!(of(&k)[1], Some(day + 7_200));
        k.is(a, Who::new([2; 16], "Desk")).unwrap().write();
        assert_eq!(of(&k)[1], None);
        // Since when it is done outlives the app, and is not moved by a later start.
        assert_eq!(k.noted_since(), day);
        assert_eq!(load(day + 90_000).noted_since(), day);
        // A clock that is not set notes nothing.
        assert!(k.answered([a], 5).is_none());
        assert_eq!(of(&k)[1], None);
    }

    #[test]
    fn a_time_that_cannot_be_is_not_known_and_none_goes_to_another_device() {
        let path = temp("damaged-times");
        let day = NOTED_FROM_S + 86_400;
        let hex = |n: u8| Who::hex(&[n; 16]);
        let text = format!(
            "{HEAD}\n{NOTED_SINCE}17978\n\
             192.0.2.1:65000\n# id {} One\n# answered 1797\n\
             192.0.2.2:65000\n# answered {}\n\
             192.0.2.3:65000\n# id {} Three\n# answered {day}\n\
             # id {} Lost\n# answered {}\n\
             192.0.2.4:65000\n# answered x\n# id {} Lost\n\
             192.0.2.5:65000\n# id {} Five\n# id {} Lost\n# answered {day}\n",
            hex(1),
            day + 1_000_000,
            hex(3),
            hex(9),
            day + 5,
            hex(9),
            hex(5),
            hex(9),
        );
        std::fs::write(&path, text).unwrap();
        let k = Known::load_at(path, day + 10);
        let of = k.entries().iter();
        let of = of.map(|e| (e.who.as_ref().map(|w| w.aid[0]), e.answered));
        let want = [
            (Some(1), None),
            (None, Some(day + 1_000_000)),
            (Some(3), Some(day)),
            (None, None),
            (Some(5), None),
        ];
        assert_eq!(of.collect::<Vec<_>>(), want);
        assert_eq!(k.noted_since(), day + 10, "from now on");
        // One noted by a clock that was ahead is given as now, and kept as it is: this one
        // may be behind, or not set.
        let at = day + 1_000_000;
        assert_eq!(given(at, day), day);
        assert_eq!((given(at, at + 5), given(at, 7)), (at, at));
    }

    #[test]
    fn what_is_forgotten_is_not_loaded_again() {
        let path = temp("forgotten");
        let mut k = Known::load(path.clone());
        note(&mut k, "amp.example:65000");
        note(&mut k, "192.0.2.1:65000");
        assert!(k.forget("192.0.2.9:65000").is_none(), "not kept");
        k.forget("Amp.example:65000").unwrap().write();
        assert_eq!(shown(&Known::load(path)), ["192.0.2.1:65000"]);
    }

    #[test]
    fn a_list_that_did_not_say_whose_loses_none_and_is_unsure_of_each_until_noted() {
        let path = temp("before");
        std::fs::write(&path, "192.0.2.1:65000\n192.0.2.2:65000\n192.0.2.3:65000\n").unwrap();
        let mut k = Known::load(path.clone());
        let unsure = ["?192.0.2.1:65000", "?192.0.2.2:65000", "?192.0.2.3:65000"];
        assert_eq!(shown(&k), unsure);
        // The last of them noted: it is written, though it was the last already.
        assert!(note(&mut k, "192.0.2.3:65000"));
        assert!(note(&mut k, "192.0.2.1:65000"));
        let want = ["?192.0.2.2:65000", "192.0.2.3:65000", "192.0.2.1:65000"];
        assert_eq!(shown(&k), want);
        assert_eq!(shown(&Known::load(path)), want, "and read back the same");
    }

    #[test]
    fn a_list_of_a_build_that_could_save_a_stranger_as_the_persons_is_unsure() {
        let path = temp("wrong");
        let head = "# the person's own; a line that begins with ? is not known to be";
        assert_ne!(head, HEAD);
        std::fs::write(
            &path,
            format!("{head}\n192.0.2.1:65000\n? 192.0.2.2:65000\n"),
        )
        .unwrap();
        let mut k = Known::load(path.clone());
        assert_eq!(shown(&k), ["?192.0.2.1:65000", "?192.0.2.2:65000"]);
        // Added again, one is theirs, and the list says so from then on.
        assert!(note(&mut k, "192.0.2.1:65000"));
        let want = ["?192.0.2.2:65000", "192.0.2.1:65000"];
        assert_eq!(shown(&Known::load(path)), want);
    }

    #[test]
    fn the_unsure_are_let_go_past_64_and_none_of_the_persons_own_ever() {
        let path = temp("most");
        let before: String = (0..64)
            .map(|i| format!("192.0.2.2:{}\n", 1000 + i))
            .collect();
        std::fs::write(&path, before).unwrap();
        let mut k = Known::load(path.clone());
        for i in 0..260u16 {
            let kept = note(&mut k, &format!("192.0.2.1:{}", 1000 + i));
            assert_eq!(kept, usize::from(i) < OWN_MOST, "{i}");
            let own = k.entries().iter().filter(|e| e.own).count();
            assert_eq!(own, usize::from(i + 1).min(OWN_MOST));
            assert_eq!(k.entries().len(), own.max(MOST));
        }
        // Full: one kept still moves to the end, and one forgotten makes room.
        assert!(k.full() && note(&mut k, "192.0.2.1:1000"));
        k.forget("192.0.2.1:1001").unwrap().write();
        assert!(note(&mut k, "amp.example:65000"));
        assert!(k.full());
        let k = shown(&Known::load(path));
        assert_eq!(k.len(), OWN_MOST);
        assert_eq!(k[0], "192.0.2.1:1002");
        assert_eq!(k[OWN_MOST - 1], "amp.example:65000");
    }

    /// The name of one that says no device ID is kept after its other lines, and read back;
    /// one that says an ID keeps none.
    #[test]
    fn the_name_of_one_without_an_id_is_kept() {
        let dir = std::env::temp_dir().join(format!("anyway-named-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join(FILE);
        let mut known = Known::load_at(path.clone(), NOTED_FROM_S);
        known.note("192.0.2.41:65000").unwrap().write();
        known
            .answered(["192.0.2.41:65000"], NOTED_FROM_S + 10)
            .unwrap()
            .write();
        known.named("192.0.2.41:65000", " Amp\n").unwrap().write();
        assert!(
            known.named("192.0.2.41:65000", "Amp").is_none(),
            "nothing new"
        );
        let text = std::fs::read_to_string(&path).unwrap();
        assert!(
            text.ends_with(&format!(
                "192.0.2.41:65000\n{ANSWERED}{}\n{NAME}Amp\n",
                NOTED_FROM_S + 10
            )),
            "{text}"
        );
        let again = Known::load_at(path.clone(), NOTED_FROM_S);
        assert_eq!(again.entries()[0].name.as_deref(), Some("Amp"));
        assert_eq!(again.entries()[0].answered, Some(NOTED_FROM_S + 10));
        let mut again = again;
        again
            .is("192.0.2.41:65000", Who::new([1; 16], "Amp"))
            .unwrap()
            .write();
        assert!(!std::fs::read_to_string(&path).unwrap().contains(NAME));
        // A name line of no device of its own is passed over.
        std::fs::write(&path, format!("{HEAD}\n{NAME}Stray\n192.0.2.42:65000\n")).unwrap();
        assert_eq!(Known::load_at(path, NOTED_FROM_S).entries()[0].name, None);
        let _ = std::fs::remove_dir_all(&dir);
    }
}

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
//! gone through by it. An earlier version passes over such lines.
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

/// How much later an answer must be to be written down: the file is not written again for each.
const ANSWERED_STEP_S: u64 = 3_600;

impl Who {
    /// None for a device that says no ID. A name is kept to 255 bytes.
    pub fn new(aid: [u8; 16], name: &str) -> Option<Who> {
        let name: String = name.chars().filter(|c| !c.is_control()).collect();
        let mut name = name.trim().to_string();
        let cut = (0..=NAME_BYTES).rev().find(|&i| name.is_char_boundary(i));
        name.truncate(cut.unwrap_or(0));
        (aid != [0; 16]).then_some(Who { aid, name })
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

/// The list, and where it is kept.
pub struct Known {
    file: Arc<Kept>,
    entries: Vec<Entry>,
}

/// The list as it is to be written: by [`Note::write`], after the lock it was made under.
pub struct Note {
    file: Arc<Kept>,
    number: u64,
    text: String,
}

impl Note {
    pub fn write(self) {
        self.file.write(self.number, &self.text);
    }
}

impl Known {
    /// What `path` holds: lines that are no `host:port` are passed over, and a repeat is kept
    /// once.
    pub fn load(path: PathBuf) -> Known {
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
        for line in text.lines().map(str::trim) {
            let one = entries.last_mut().filter(|_| after_one);
            if let Some(who) = Who::read(line) {
                if let Some(e) = one {
                    e.who = Some(who);
                }
                continue;
            }
            if let Some(at) = line.strip_prefix(ANSWERED) {
                if let Some(e) = one {
                    e.answered = at.parse().ok();
                }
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
                });
                after_one = true;
            }
        }
        bound(&mut entries);
        Known {
            file: Arc::new(Kept::new(path)),
            entries,
        }
    }

    pub fn entries(&self) -> &[Entry] {
        &self.entries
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
        let (who, answered) = old.map_or((None, None), |e| (e.who, e.answered));
        self.entries.push(Entry {
            id,
            own: true,
            who,
            answered,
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
        entry.who = who;
        Some(self.list())
    }

    /// Each of `ids`, the person's own, answers `now` (seconds since 1970). The list to write;
    /// None when all are noted within the hour. A time noted that is later than now was the
    /// phone's clock wrong: it goes.
    pub fn answered<'a>(
        &mut self,
        ids: impl IntoIterator<Item = &'a str>,
        now: u64,
    ) -> Option<Note> {
        let mut changed = false;
        for id in ids {
            let same = |e: &&mut Entry| e.own && e.id.eq_ignore_ascii_case(id);
            let Some(entry) = self.entries.iter_mut().find(same) else {
                continue;
            };
            let noted = |at: u64| (now.saturating_sub(ANSWERED_STEP_S)..=now).contains(&at);
            if !entry.answered.is_some_and(noted) {
                entry.answered = Some(now);
                changed = true;
            }
        }
        changed.then(|| self.list())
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

    fn list(&self) -> Note {
        let mut text = format!("{HEAD}\n");
        for e in &self.entries {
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
    if let Some(at) = anyway_route::core::reach::literal(id) {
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
        let mut k = Known::load(path.clone());
        let (a, b) = ("192.0.2.1:65000", "amp.example:65000");
        note(&mut k, a);
        note(&mut k, b);
        let of =
            |k: &Known| -> Vec<Option<u64>> { k.entries().iter().map(|e| e.answered).collect() };
        assert_eq!(of(&k), [None, None]);
        let day = 1_766_400_000;
        k.answered([a, "192.0.2.9:65000"], day).unwrap().write();
        assert!(k.answered([a], day + 3_600).is_none(), "within the hour");
        k.is(a, Who::new([1; 16], "Desk")).unwrap().write();
        assert_eq!(of(&Known::load(path.clone())), [Some(day), None]);
        // Both, once; and added again it keeps it.
        k.answered([a, "AMP.example:65000"], day + 3_601)
            .unwrap()
            .write();
        note(&mut k, a);
        assert_eq!(of(&Known::load(path.clone())), [Some(day + 3_601); 2]);
        assert_eq!(k.entries()[1].who, Who::new([1; 16], "Desk"));
        // The phone's clock was ahead, and is right again.
        assert!(k.answered([a], day).is_some());
        assert_eq!(of(&k), [Some(day + 3_601), Some(day)]);
        // Another device in its place has not answered yet; a new name is not another.
        assert!(k.is(a, Who::new([1; 16], "Desk 2")).is_some());
        assert_eq!(of(&k)[1], Some(day));
        k.is(a, Who::new([2; 16], "Desk")).unwrap().write();
        assert_eq!(of(&k)[1], None);
        // Damaged, it is not known, and which device it is still is.
        k.answered([a], day).unwrap().write();
        let text = std::fs::read_to_string(&path).unwrap();
        std::fs::write(&path, text.replace("# answered 17", "# answered x7")).unwrap();
        let k = Known::load(path);
        assert_eq!(of(&k), [None, None]);
        assert_eq!(k.entries()[1].who, Who::new([2; 16], "Desk"));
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
}

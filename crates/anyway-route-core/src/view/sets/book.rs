// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

//! The sets as all engines keep them, on one screen: which engine has which copy, what is still to
//! be read, the list that is drawn, and what is to be written where. The screen makes the calls.

use anyway_control_face::numbers::set_flags;
use anyway_control_face::wire::{SetEntry, SetHeadEntry};

use super::{after, alike, compare, deleted, Alike, Compared, Copy, Saving, Scope, NAME_CHARS};
use crate::view::matrix::Matrix;
use crate::view::Device;

/// A set's ID, or an edit's.
pub type Id = [u8; 16];

/// One line of the list of sets.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Row {
    pub id: Id,
    pub name: String,
    pub outputs: u32,
    pub protected: bool,
    /// Its content is read: what follows is told.
    pub read: bool,
    /// It is what plays now, all of it.
    pub now: bool,
    /// "6 differ", "as now", "1 differs, 2 not available"; "" while it is not read.
    pub differs: String,
}

/// What is to be written to one engine (PutSet).
#[derive(Clone, Debug, PartialEq)]
pub struct Put {
    pub engine: String,
    pub set: SetEntry,
}

/// See the module.
#[derive(Clone, Debug, Default)]
pub struct Book {
    /// Each engine that keeps sets, and its list.
    heads: Vec<(String, Vec<SetHeadEntry>)>,
    /// The contents read, by their edit.
    sets: Vec<SetEntry>,
    /// Edits that cannot be read from an engine: not asked for there again.
    failed: Vec<(String, Id)>,
}

fn is_deleted(h: &SetHeadEntry) -> bool {
    h.flags & set_flags::DELETED != 0
}

impl Book {
    /// Engine `engine`'s list as read (GetSets), without the sets made for Undo.
    pub fn listed(&mut self, engine: &str, heads: Vec<SetHeadEntry>) {
        let kept = |h: &SetHeadEntry| h.flags & set_flags::UNDO == 0;
        let heads = heads.into_iter().filter(kept).collect();
        match self.heads.iter_mut().find(|x| x.0 == engine) {
            Some(x) => x.1 = heads,
            None => self.heads.push((engine.to_string(), heads)),
        }
        self.failed.retain(|x| x.0 != engine);
        self.tidy();
    }

    /// Only these engines are there.
    pub fn only(&mut self, engines: &[String]) {
        self.heads.retain(|x| engines.contains(&x.0));
        self.tidy();
    }

    /// The contents that no list names any more go.
    fn tidy(&mut self) {
        let heads = &self.heads;
        let named = |s: &SetEntry| heads.iter().flat_map(|x| &x.1).any(|h| h.edit == s.edit);
        self.sets.retain(named);
    }

    /// Whether any engine keeps sets.
    pub fn kept(&self) -> bool {
        !self.heads.is_empty()
    }

    /// The IDs of all sets, deleted ones among them, each once.
    fn ids(&self) -> Vec<Id> {
        let mut out: Vec<Id> = Vec::new();
        for h in self.heads.iter().flat_map(|x| &x.1) {
            if !out.contains(&h.id) {
                out.push(h.id);
            }
        }
        out
    }

    /// The copies of set `id` with what they were made from, as far as it is read, and the engines
    /// that lack it.
    fn copies(&self, id: &Id) -> (Vec<Copy>, Vec<String>) {
        let (mut have, mut lack) = (Vec::new(), Vec::new());
        for (engine, heads) in &self.heads {
            match heads.iter().find(|h| h.id == *id) {
                Some(h) => {
                    let set = self.sets.iter().find(|s| s.edit == h.edit);
                    let from = set.map_or(Vec::new(), |s| s.earlier.clone());
                    have.push((engine.clone(), h.edit, from));
                }
                None => lack.push(engine.clone()),
            }
        }
        (have, lack)
    }

    /// The next content to read (GetSet): the engine, the set's ID and its edit. One at a time: a
    /// set may be a quarter of what an engine holds for a session.
    pub fn wants(&self) -> Option<(String, Id, Id)> {
        for (engine, heads) in &self.heads {
            for h in heads {
                let read = self.sets.iter().any(|s| s.edit == h.edit);
                let failed = self.failed.iter().any(|f| f.0 == *engine && f.1 == h.edit);
                if !read && !failed {
                    return Some((engine.clone(), h.id, h.edit));
                }
            }
        }
        None
    }

    /// A set read, or `None` when `engine` would not give `edit`. One that is another edit by now
    /// is not kept: that engine's list is read anew.
    pub fn read(&mut self, engine: &str, edit: Id, set: Option<SetEntry>) {
        match set {
            Some(s) if s.edit == edit => {
                self.sets.retain(|x| x.edit != edit);
                self.sets.push(s);
            }
            _ => self.failed.push((engine.to_string(), edit)),
        }
    }

    /// The set `id` as it is to be shown: the newest edit; of a clash, the one saved last.
    pub fn set(&self, id: &Id) -> Option<&SetEntry> {
        let (copies, _) = self.copies(id);
        let newest = |s: &&SetEntry| {
            let its = copies.iter().any(|c| c.1 == s.edit);
            its && !copies.iter().any(|c| c.2.contains(&s.edit))
        };
        let all = self.sets.iter().filter(newest);
        let set = all.max_by_key(|s| (s.saved_at.seconds, s.saved_at.nanoseconds, s.edit))?;
        (set.flags & set_flags::DELETED == 0).then_some(set)
    }

    /// The list: by name, then by ID.
    pub fn list(&self, m: &Matrix, devices: &[Device]) -> Vec<Row> {
        let mut out = Vec::new();
        for id in self.ids() {
            let row = match self.set(&id) {
                Some(s) => {
                    let c = compare(s, m, devices, &Scope::All);
                    Row {
                        id,
                        name: s.name.clone(),
                        outputs: s.line_count() as u32,
                        protected: s.flags & set_flags::PROTECTED != 0,
                        read: true,
                        now: c.differs.is_empty() && c.left_out.is_empty() && c.right > 0,
                        differs: c.words(),
                    }
                }
                None => {
                    let mut heads = self.heads.iter().flat_map(|x| &x.1).filter(|h| h.id == id);
                    // Not read yet; a deleted one has no line.
                    let unread = |h: &&SetHeadEntry| !self.sets.iter().any(|s| s.edit == h.edit);
                    let Some(h) = heads.find(|h| unread(h) && !is_deleted(h)) else {
                        continue;
                    };
                    Row {
                        id,
                        name: h.name.clone(),
                        outputs: h.lines,
                        protected: h.flags & set_flags::PROTECTED != 0,
                        read: false,
                        now: false,
                        differs: String::new(),
                    }
                }
            };
            out.push(row);
        }
        out.sort_by(|a, b| {
            let of = |r: &Row| r.name.to_lowercase();
            of(a).cmp(&of(b)).then_with(|| a.id.cmp(&b.id))
        });
        out
    }

    /// What set `id` would change now.
    pub fn compare(&self, id: &Id, m: &Matrix, d: &[Device], scope: &Scope) -> Option<Compared> {
        Some(compare(self.set(id)?, m, d, scope))
    }

    /// A set of this name, if there is one: "Save over?".
    pub fn named(&self, name: &str) -> Option<Id> {
        let is = |id: &Id| self.set(id).is_some_and(|s| s.name == name.trim());
        self.ids().into_iter().find(is)
    }

    /// `name`, or with the first number after it that no set has: "Show open (2)".
    pub fn free_name(&self, name: &str) -> String {
        let mut n = 2;
        let mut out = name.trim().to_string();
        while self.named(&out).is_some() {
            let end = format!(" ({n})");
            let room = NAME_CHARS - end.chars().count();
            out = name.trim().chars().take(room).collect::<String>() + &end;
            n += 1;
        }
        out
    }

    /// `set` written to every engine that keeps sets.
    pub fn everywhere(&self, set: &SetEntry) -> Vec<Put> {
        let to = |(engine, _): &(String, Vec<SetHeadEntry>)| Put {
            engine: engine.clone(),
            set: set.clone(),
        };
        self.heads.iter().map(to).collect()
    }

    /// Set `id` deleted everywhere: what to write, and the set as it was, for Undo.
    pub fn delete(&self, id: &Id, how: &Saving) -> Option<(Vec<Put>, SetEntry)> {
        let was = self.set(id)?;
        Some((self.everywhere(&deleted(was, how)), was.clone()))
    }

    /// The engines that keep sets.
    pub fn engines(&self) -> Vec<String> {
        self.heads.iter().map(|x| x.0.clone()).collect()
    }

    /// Every set as it is to be shown, for a file.
    pub fn all(&self) -> Vec<SetEntry> {
        let ids = self.ids();
        ids.iter().filter_map(|id| self.set(id)).cloned().collect()
    }

    /// The sets of a file, written to every engine: one that is here in another edit is put back as
    /// the file has it, after that one; a new one whose name is taken gets a number. How many are
    /// new and how many replace one is told by [`Book::loading`].
    pub fn load(&self, file: &[SetEntry], fresh: &mut dyn FnMut() -> Id) -> Vec<Put> {
        let mut out = Vec::new();
        for s in file {
            let mut set = s.clone();
            // What an engine holds of it, a mark that it was deleted among them.
            let here: Vec<Id> = self.copies(&s.id).0.iter().map(|c| c.1).collect();
            if here.iter().all(|e| *e == s.edit) && !here.is_empty() {
                continue;
            }
            if !here.is_empty() {
                set.edit = fresh();
                set.earlier = here;
                set.earlier.dedup();
                set.earlier.truncate(super::EARLIER);
            }
            if self.named(&s.name).is_some_and(|id| id != s.id) {
                set.name = self.free_name(&s.name);
                set.edit = fresh();
            }
            out.extend(self.everywhere(&set));
        }
        out
    }

    /// Of the sets of a file: how many are not here, and how many would replace one that is.
    pub fn loading(&self, file: &[SetEntry]) -> (usize, usize) {
        let here = |s: &&SetEntry| self.set(&s.id).is_some();
        let other = |s: &&SetEntry| self.set(&s.id).is_some_and(|x| x.edit != s.edit);
        let known = file.iter().filter(here).count();
        (file.len() - known, file.iter().filter(other).count())
    }

    /// What is to be written so that all engines have the same, once all is read. Two edits of one
    /// set that were made at once are both kept: the one saved last stays, and the other becomes a
    /// set of its own, "Show open (2)". `fresh` draws IDs.
    pub fn sync(&self, fresh: &mut dyn FnMut() -> Id) -> Vec<Put> {
        let mut out = Vec::new();
        if self.wants().is_some() {
            return out;
        }
        for id in self.ids() {
            let (copies, lack) = self.copies(&id);
            // An edit nobody could read says nothing of which is newer.
            let known = |edit: &Id| self.sets.iter().find(|s| s.edit == *edit);
            if !copies.iter().all(|c| known(&c.1).is_some()) {
                continue;
            }
            match alike(&copies, &lack) {
                None => {}
                Some(Alike::Give { edit, to }) => {
                    let Some(set) = known(&edit) else { continue };
                    let put = |engine| Put {
                        engine,
                        set: set.clone(),
                    };
                    out.extend(to.into_iter().map(put));
                }
                Some(Alike::Clash(edits)) => {
                    let mut all: Vec<&SetEntry> = edits.iter().filter_map(known).collect();
                    let gone = |s: &SetEntry| s.flags & set_flags::DELETED != 0;
                    // A change stands against a deletion made at the same time.
                    all.sort_by_key(|s| (gone(s), std::cmp::Reverse((s.saved_at.seconds, s.edit))));
                    let Some((first, others)) = all.split_first() else {
                        continue;
                    };
                    let mut set = (*first).clone();
                    set.edit = fresh();
                    // It comes after all of them: every engine takes it.
                    let mut from = edits.clone();
                    from.extend(after(first));
                    from.dedup();
                    from.truncate(super::EARLIER);
                    set.earlier = from;
                    out.extend(self.everywhere(&set));
                    for other in others.iter().filter(|s| !gone(s)) {
                        let own = SetEntry {
                            id: fresh(),
                            edit: fresh(),
                            earlier: Vec::new(),
                            name: self.free_name(&other.name),
                            ..(*other).clone()
                        };
                        out.extend(self.everywhere(&own));
                    }
                }
            }
        }
        out
    }
}

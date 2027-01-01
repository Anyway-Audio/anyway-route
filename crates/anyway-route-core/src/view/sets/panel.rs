// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

//! What a screen of saved sets says and does, for the page and the apps: verbs in, JSON out. A
//! recall plans in the [`Take`], and what is planned there can be saved.

use anyway_control_device::ocp1::{from_bytes, to_bytes};
use anyway_control_face::numbers::set_flags;
use anyway_control_face::wire::{SetEntry, SetHeadEntry, WireTime};
use serde_json::{json, Value};

use super::book::{Book, Put};
use super::{Saving, Scope};
use crate::ident;
use crate::view::location::{self, Location};
use crate::view::matrix::Matrix;
use crate::view::take::Take;
use crate::view::{sets, Device};

/// A file of sets begins with this; then the sets, as AnywayRoutes has them.
const FILE: &[u8] = b"anyway-sets 1\n";

/// What a screen holds of the sets.
#[derive(Default)]
pub struct Panel {
    book: Book,
    /// What is to be written, in turn.
    puts: Vec<Put>,
    /// The last set saved over or deleted: as it was, and as it was then written.
    undo: Option<(SetEntry, SetEntry)>,
    /// The sets of a file that was opened.
    file: Vec<SetEntry>,
}

/// The arguments of a verb, as the screen gives them.
struct Args(Value);

impl Args {
    fn text(&self, key: &str) -> &str {
        self.0[key].as_str().unwrap_or_default()
    }

    fn id(&self) -> [u8; 16] {
        id_of(self.text("id"))
    }

    /// "": all; "planned"; "at " and a location; "device " and a key.
    fn scope(&self) -> Scope {
        let s = self.text("scope");
        if let Some(l) = s.strip_prefix("at ") {
            return Scope::Location(Location::parse(l));
        }
        match s.strip_prefix("device ") {
            Some(d) => Scope::Device(d.to_string()),
            None if s == "planned" => Scope::Planned,
            None => Scope::All,
        }
    }

    /// IDs drawn from the screen's random one: the last four bytes count.
    fn fresh(&self) -> impl FnMut() -> [u8; 16] {
        let mut id = id_of(self.text("seed"));
        move || {
            let n = u32::from_be_bytes([id[12], id[13], id[14], id[15]]).wrapping_add(1);
            id[12..].copy_from_slice(&n.to_be_bytes());
            id
        }
    }

    fn saving(&self, name: &str) -> Saving {
        let ms = self.0["at"].as_u64().unwrap_or(0);
        let mut fresh = self.fresh();
        Saving {
            name: name.trim().to_string(),
            by: self.text("by").to_string(),
            at: WireTime {
                seconds: ms / 1000,
                nanoseconds: (ms % 1000) as u32 * 1_000_000,
                ..WireTime::default()
            },
            id: fresh(),
            edit: fresh(),
        }
    }
}

fn id_of(hex: &str) -> [u8; 16] {
    u128::from_str_radix(hex, 16).unwrap_or(0).to_be_bytes()
}

fn count(n: usize, one: &str, many: &str) -> String {
    format!("{n} {}", if n == 1 { one } else { many })
}

/// The choices of a scope: `[value, words]`, the locations and devices of `has`.
fn scopes(all: &str, has: &[&Device]) -> Vec<Value> {
    let mut out = vec![json!(["", all])];
    let mut at: Vec<Location> = has.iter().map(|d| Location::of(d)).collect();
    at.retain(|l| !l.is_none());
    at.sort_by(location::location_order);
    at.dedup();
    out.extend(
        at.iter()
            .map(|l| json!([format!("at {}", l.text()), l.shown()])),
    );
    let device = |d: &&Device| json!([format!("device {}", d.id), d.name]);
    out.extend(has.iter().map(device));
    out
}

impl Panel {
    /// Bytes in and out. `list`: an engine's (`of`) answer to GetSets; `set`: its answer to GetSet
    /// (`of`: the engine and the edit, a line each), none when it gave none; `put`: number `of` of
    /// what is to be written, as PutSet's input; `file`: all sets as a file; `open`: a file.
    /// One byte answers the first two and `open`: whether it could be read.
    pub fn bytes(&mut self, what: &str, of: &str, bytes: &[u8]) -> Vec<u8> {
        let held = self;
        let ok = match what {
            "list" => {
                // After the list's number, a u32.
                let heads = bytes.get(4..).map(from_bytes::<Vec<SetHeadEntry>>);
                let ok = matches!(heads, Some(Ok(_)));
                if let Some(Ok(heads)) = heads {
                    held.book.listed(of, heads);
                }
                ok
            }
            "set" => {
                let (engine, edit) = of.split_once('\n').unwrap_or_default();
                let set = from_bytes::<SetEntry>(bytes).ok();
                let ok = set.is_some();
                held.book.read(engine, id_of(edit), set);
                ok
            }
            "put" => {
                let put = of.parse().ok().and_then(|i: usize| held.puts.get(i));
                return put.and_then(|p| to_bytes(&p.set).ok()).unwrap_or_default();
            }
            "file" => {
                let all = to_bytes(&held.book.all()).unwrap_or_default();
                return [FILE, &all].concat();
            }
            _ => {
                let all = bytes.strip_prefix(FILE);
                let all = all.and_then(|b| from_bytes::<Vec<SetEntry>>(b).ok());
                held.file = all.unwrap_or_default();
                !held.file.is_empty()
            }
        };
        vec![u8::from(ok)]
    }

    /// `only` (`arg`: the engines there, a line each) and `wants` (what to read next: engine, set
    /// and edit, a line each) speak in lines. The rest in JSON: `list`; `one` (`id`, `scope`);
    /// `making` (`name`, `scope`): what a save would hold; `loading`: what the file opened would do;
    /// `recall` (`id`, `scope`). These change
    /// sets, and answer `{engines}`, what is to be written where ([`Panel::bytes`], `put`), or
    /// what to `said` once it is, or `{error}`: `save` (`name`, `scope`, `over`: also in the place of one of that name), `over`,
    /// `rename` (`name`), `protect`, `delete` (each `id`), `undo`, `sync`, `load`. They need
    /// `seed` (a random ID), `by` and `at`.
    pub fn say(
        &mut self,
        what: &str,
        take: &mut Take,
        view: Result<(&Matrix, &[Device]), &str>,
        arg: &str,
    ) -> String {
        match what {
            "only" => {
                let engines: Vec<String> = arg.lines().map(str::to_string).collect();
                self.book.only(&engines);
                return String::new();
            }
            "wants" => {
                let next = self.book.wants();
                return next.map_or(String::new(), |(engine, id, edit)| {
                    [&engine, "\n", &ident::hex(&id), "\n", &ident::hex(&edit)].concat()
                });
            }
            _ => {}
        }
        let args = Args(serde_json::from_str(arg).unwrap_or(Value::Null));
        let out = match view {
            Err(why) => Err(why.to_string()),
            Ok((m, devices)) => match what {
                "list" => Ok(self.list(m, devices)),
                "one" => self.one(m, devices, &args),
                "making" => Ok(self.making(take, m, devices, &args)),
                "loading" => {
                    let (new, other) = self.book.loading(&self.file);
                    Ok(json!({ "new": new, "replaced": other }))
                }
                "recall" => self.recall(take, m, devices, &args),
                _ => self.change(what, take, m, devices, &args),
            },
        };
        out.unwrap_or_else(|why| json!({ "error": why }))
            .to_string()
    }
}

impl Panel {
    /// The set of the ID `hex`, where it was read.
    pub fn set(&self, hex: &str) -> Option<&SetEntry> {
        self.book.set(&id_of(hex))
    }

    /// The sets as read, for a screen that makes its calls in Rust.
    pub fn book(&mut self) -> &mut Book {
        &mut self.book
    }

    /// What the last change is to write.
    pub fn puts(&self) -> &[Put] {
        &self.puts
    }
}

const GONE: &str = "The set is not there any more.";

impl Panel {
    fn list(&self, m: &Matrix, devices: &[Device]) -> Value {
        let book = &self.book;
        let name = |key: &String| {
            let d = devices.iter().find(|d| d.id == *key);
            d.map_or(key.clone(), |d| d.name.clone())
        };
        let mut kept: Vec<String> = book.engines().iter().map(name).collect();
        kept.sort();
        let rows = book.list(m, devices).into_iter().map(|r| {
            let mut info = count(r.outputs as usize, "receive", "receives");
            if r.protected {
                info.push_str(" · protected");
            }
            let state = if r.read {
                r.differs
            } else {
                "Loading …".into()
            };
            json!([ident::hex(&r.id), r.name, info, state, r.now])
        });
        json!({
            "rows": rows.collect::<Vec<_>>(),
            "kept": kept,
            "undo": self.undo.as_ref().map(|(was, _)| &was.name),
        })
    }

    fn one(&self, m: &Matrix, devices: &[Device], args: &Args) -> Result<Value, String> {
        let book = &self.book;
        let id = args.id();
        let set = book.set(&id).ok_or(GONE)?;
        let c = sets::compare(set, m, devices, &args.scope());
        let its = |d: &&Device| {
            let aid = d.info.as_ref().map_or([0; 16], |i| i.aid);
            let mut all = set.devices.iter();
            all.any(|e| match e.device_id == [0; 16] {
                true => e.name == d.name,
                false => e.device_id == aid,
            })
        };
        let has: Vec<&Device> = devices.iter().filter(its).collect();
        let differs = c.differs.iter().map(|x| {
            let to = [&x.device, " ← ", &x.to].concat();
            let note = if x.by_name {
                "Matched by name only"
            } else {
                ""
            };
            json!([x.output, to, x.now, note])
        });
        let at = &set.saved_at;
        Ok(json!({
            "name": set.name,
            "sub": format!("{} · {}", count(set.line_count(), "receive", "receives"), c.words()),
            "at": at.seconds * 1000 + u64::from(at.nanoseconds / 1_000_000),
            "by": set.saved_by,
            "protected": set.flags & set_flags::PROTECTED != 0,
            "scopes": scopes("All", &has),
            "differs": differs.collect::<Vec<_>>(),
            "left": c.left_out,
        }))
    }

    fn making(&self, take: &Take, m: &Matrix, devices: &[Device], args: &Args) -> Value {
        let planned = take.planned();
        let how = Saving::default();
        let (set, left) = sets::save(m, devices, &args.scope(), &planned, &how);
        let lines = || set.devices.iter().flat_map(|d| &d.lines);
        let on = lines().filter(|l| sets::is_on(l)).count();
        let receivers = sets::receiving(m, devices);
        let mut scopes = scopes("All routes now", &receivers);
        if !planned.is_empty() {
            let words = ["Planned changes: ", &planned.len().to_string()].concat();
            scopes.insert(1, json!(["planned", words]));
        }
        json!({
            "name": self.book.free_name(args.text("name")),
            "scopes": scopes,
            "on": on,
            "off": lines().count() - on,
            "left": left,
        })
    }

    fn recall(
        &self,
        take: &mut Take,
        m: &Matrix,
        d: &[Device],
        args: &Args,
    ) -> Result<Value, String> {
        let c = self.book.compare(&args.id(), m, d, &args.scope());
        let c = c.ok_or(GONE)?;
        let (n, not) = take.recall(m, d, &c.changes);
        let left: Vec<String> = c.left_out.into_iter().chain(not).collect();
        Ok(json!({ "planned": n, "left": left }))
    }

    fn change(
        &mut self,
        what: &str,
        take: &Take,
        m: &Matrix,
        devices: &[Device],
        args: &Args,
    ) -> Result<Value, String> {
        let planned = take.planned();
        let held = self;
        let book = &held.book;
        if !book.kept() {
            return Err("No device here can keep sets.".into());
        }
        let name = args.text("name").trim();
        if matches!(what, "save" | "rename") {
            if let Some(why) = sets::name_problem(name) {
                return Err(why.into());
            }
        }
        let same = book.named(name);
        let mut was = None;
        let said;
        let set = match what {
            "sync" => {
                held.puts = book.sync(&mut args.fresh());
                return Ok(held.engines());
            }
            "load" => {
                held.puts = book.load(&held.file, &mut args.fresh());
                held.file.clear();
                let mut out = held.engines();
                out["said"] = "Sets loaded".into();
                return Ok(out);
            }
            "undo" => {
                let (old, now) = held.undo.take().ok_or("Nothing to undo.")?;
                said = [&old.name, " restored"].concat();
                sets::restored(&old, &now, &args.saving(&old.name))
            }
            "save" => {
                let how = args.saving(name);
                let (mut set, _) = sets::save(m, devices, &args.scope(), &planned, &how);
                if set.line_count() == 0 {
                    return Err("Nothing to save: no receive is reachable.".into());
                }
                if let Some(id) = same {
                    if args.0["over"] != true {
                        return Ok(json!({ "ask": format!("Replace {name}?") }));
                    }
                    let old = book.set(&id).ok_or(GONE)?;
                    set = sets::instead(old, set);
                    was = Some(old.clone());
                }
                said = [name, " saved"].concat();
                set
            }
            _ => {
                let old = book.set(&args.id()).ok_or(GONE)?;
                let protected = old.flags & set_flags::PROTECTED != 0;
                let how = args.saving(if what == "rename" { name } else { &old.name });
                was = matches!(what, "over" | "delete").then(|| old.clone());
                said = match what {
                    "over" => [&old.name, " replaced"].concat(),
                    "rename" => "Renamed".into(),
                    "protect" if protected => "Not protected".into(),
                    "protect" => "Protected".into(),
                    _ => [&old.name, " deleted"].concat(),
                };
                match what {
                    "over" => sets::edited(old, m, devices, &planned, &how),
                    "rename" if same.is_some_and(|id| id != old.id) => {
                        return Err(["There is a set named ", name, " already."].concat());
                    }
                    "rename" => sets::renamed(old, protected, &how),
                    "protect" => sets::renamed(old, !protected, &how),
                    _ => sets::deleted(old, &how),
                }
            }
        };
        held.puts = book.everywhere(&set);
        if let Some(was) = was {
            held.undo = Some((was, set.clone()));
        }
        let mut out = held.engines();
        out["id"] = ident::hex(&set.id).into();
        out["said"] = said.into();
        Ok(out)
    }
}

impl Panel {
    fn engines(&self) -> Value {
        let to: Vec<&String> = self.puts.iter().map(|p| &p.engine).collect();
        json!({ "engines": to })
    }
}

// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

//! A JSON object in the order it was written, no key twice.

use std::path::Path;

use crate::inline::{counted, INLINE};
use crate::{OF_SCREEN, TABLE};
use std::fmt;
use std::marker::PhantomData;

use serde::de::{DeserializeOwned, Error, MapAccess, Visitor};
use serde::{Deserialize, Deserializer};

#[derive(Clone, Debug)]
pub struct Object<T>(pub Vec<(String, T)>);

impl<T> Default for Object<T> {
    fn default() -> Self {
        Object(Vec::new())
    }
}

impl<T> Object<T> {
    pub fn get(&self, key: &str) -> Option<&T> {
        self.0.iter().find(|(k, _)| k == key).map(|(_, v)| v)
    }

    pub fn set(&mut self, key: &str, value: T) {
        match self.0.iter_mut().find(|(k, _)| k == key) {
            Some((_, v)) => *v = value,
            None => self.0.push((key.into(), value)),
        }
    }
}

impl<T: DeserializeOwned> Object<T> {
    pub fn read(path: &str, text: &str) -> Result<Object<T>, String> {
        serde_json::from_str(text).map_err(|e| format!("{path}: {e}"))
    }
}

impl Object<String> {
    /// As the files are written: a line a sentence.
    pub fn write(&self) -> String {
        let quoted = |s: &str| serde_json::Value::from(s).to_string();
        let lines = self.0.iter();
        let lines: Vec<String> = lines
            .map(|(k, v)| format!("\n  {}: {}", quoted(k), quoted(v)))
            .collect();
        format!("{{{}\n}}\n", lines.join(","))
    }
}

impl<'de, T: Deserialize<'de>> Deserialize<'de> for Object<T> {
    fn deserialize<D: Deserializer<'de>>(from: D) -> Result<Self, D::Error> {
        struct Entries<T>(PhantomData<T>);
        impl<'de, T: Deserialize<'de>> Visitor<'de> for Entries<T> {
            type Value = Object<T>;

            fn expecting(&self, f: &mut fmt::Formatter) -> fmt::Result {
                f.write_str("an object")
            }

            fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Object<T>, A::Error> {
                let mut all = Object::default();
                while let Some((key, value)) = map.next_entry::<String, T>()? {
                    if all.get(&key).is_some() {
                        return Err(A::Error::custom(format!("{key:?} is there twice")));
                    }
                    all.0.push((key, value));
                }
                Ok(all)
            }
        }
        from.deserialize_map(Entries(PhantomData))
    }
}

/// FNV-1a, 64 bits: known again, not kept secret.
pub fn fingerprint(text: &str) -> String {
    let hash = text.bytes().fold(0xcbf2_9ce4_8422_2325u64, |h, b| {
        (h ^ u64::from(b)).wrapping_mul(0x100_0000_01b3)
    });
    format!("{hash:016x}")
}

/// Every file this works on, from the repository at `top`.
pub fn from_disk(top: &Path) -> Result<crate::Files, String> {
    let mut files = crate::Files::new();
    for dir in ["words", "words/seen"] {
        let Ok(entries) = std::fs::read_dir(top.join(dir)) else {
            continue;
        };
        for entry in entries.flatten() {
            let name = entry.file_name().to_string_lossy().into_owned();
            if name.ends_with(".json") {
                let text = std::fs::read_to_string(entry.path());
                files.insert(
                    format!("{dir}/{name}"),
                    text.map_err(|e| format!("{name}: {e}"))?,
                );
            }
        }
    }
    for made in [TABLE, OF_SCREEN, INLINE] {
        let text = std::fs::read_to_string(top.join(made)).unwrap_or_default();
        files.insert(made.into(), text);
    }
    sources(top, "page", &mut files)?;
    sources(top, "crates/anyway-route-core/src/view", &mut files)?;
    sources(top, "crates/anyway-route-core/src", &mut files)?;
    Ok(files)
}

/// What the page is made from (`inline`), from `dir` down.
fn sources(top: &Path, dir: &str, files: &mut crate::Files) -> Result<(), String> {
    let all = std::fs::read_dir(top.join(dir)).map_err(|e| format!("{dir}: {e}"))?;
    for entry in all.flatten() {
        let path = format!("{dir}/{}", entry.file_name().to_string_lossy());
        if counted(&path) {
            let text = std::fs::read_to_string(entry.path());
            files.insert(path.clone(), text.map_err(|e| format!("{path}: {e}"))?);
        } else if dir.ends_with("view") && entry.path().is_dir() {
            sources(top, &path, files)?;
        }
    }
    Ok(())
}

// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

//! `scripts/words.sh`: see `words/README.md`.

use std::path::{Path, PathBuf};
use std::process::ExitCode;

use words::files::Object;
use words::{exchange, make, same, Files};

const USAGE: &str =
    "scripts/words.sh                        checks words/, and makes what is made from it
scripts/words.sh --check                only checks
scripts/words.sh inline [FILE ...]     the page's sentences that are in no language file yet
scripts/words.sh page DIR               the languages as the page fetches them (scripts/page.sh)
scripts/words.sh same LANG KEY          the translation still says what the English says (LANG: all)
scripts/words.sh export LANG FILE       an XLIFF file for a translator
scripts/words.sh import LANG FILE [EN]  takes an XLIFF or JSON file that came back; EN: the en.json
                                        the translators had, for a JSON file";

fn write(top: &Path, files: &Files) -> Result<(), String> {
    for (path, text) in files {
        let at = top.join(path);
        let dir = at.parent().map_or(Ok(()), std::fs::create_dir_all);
        dir.and_then(|()| std::fs::write(&at, text))
            .map_err(|e| format!("{path}: {e}"))?;
        println!("written: {path}");
    }
    Ok(())
}

/// Checks `files`, and writes what is made from them unless `check`.
fn all(top: &Path, files: &Files, check: bool) -> Result<(), String> {
    let made = make(files);
    for note in &made.notes {
        println!("{note}");
    }
    if !made.faults.is_empty() {
        return Err(made.faults.join("\n"));
    }
    let mut new = made.files;
    new.retain(|path, text| files.get(path) != Some(text));
    if check {
        let old: Vec<String> = new
            .keys()
            .map(|p| format!("{p} is not up to date: scripts/words.sh"))
            .collect();
        return if old.is_empty() {
            Ok(())
        } else {
            Err(old.join("\n"))
        };
    }
    write(top, &new)
}

fn run(top: &Path, args: &[String]) -> Result<(), String> {
    let mut files = words::files::from_disk(top)?;
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    let load = |path: &str| {
        let bytes = std::fs::read(path).map_err(|e| format!("{path}: {e}"))?;
        exchange::decode(&bytes).map_err(|e| format!("{path}: {e}"))
    };
    match args[..] {
        [] => all(top, &files, false),
        ["--check"] => all(top, &files, true),
        ["inline", ref paths @ ..] => {
            for (path, texts) in words::inline::inline(&files)? {
                if paths.is_empty() || paths.contains(&path.as_str()) {
                    for t in texts {
                        println!("{path}:{}: {}", t.line, t.sentence());
                    }
                }
            }
            Ok(())
        }
        ["page", dir] => {
            let made = words::page(&files).map_err(|f| f.join("\n"))?;
            for (name, text) in made {
                std::fs::write(Path::new(dir).join(&name), text)
                    .map_err(|e| format!("{dir}/{name}: {e}"))?;
            }
            Ok(())
        }
        ["same", tag, key] => {
            let new = same(&files, tag, key)?;
            write(top, &new)?;
            files.extend(new);
            all(top, &files, false)
        }
        ["export", tag, to] => {
            let text = exchange::write_xliff(&files, tag)?;
            std::fs::write(to, text).map_err(|e| format!("{to}: {e}"))
        }
        ["import", tag, from] | ["import", tag, from, _] => {
            let text = load(from)?;
            let units = if text.trim_start().starts_with('<') {
                let (of, units) =
                    exchange::read_xliff(&text).map_err(|e| format!("{from}: {e}"))?;
                let of = of.unwrap_or(tag.into()).replace('_', "-");
                if !of.eq_ignore_ascii_case(tag) {
                    return Err(format!("{from} is for {of}, not {tag}"));
                }
                units
            } else {
                exchange::read_json(&text)?
            };
            let theirs = match args.get(3) {
                Some(path) => Some(Object::read(path, &load(path)?)?),
                None => None,
            };
            let done = exchange::import(&files, tag, &units, theirs.as_ref())?;
            println!("{} taken", done.taken);
            for note in &done.notes {
                println!("{note}");
            }
            write(top, &done.files)?;
            files.extend(done.files);
            all(top, &files, false)?;
            if done.faults.is_empty() {
                Ok(())
            } else {
                Err(format!("left out:\n{}", done.faults.join("\n")))
            }
        }
        _ => Err(USAGE.into()),
    }
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let top = PathBuf::from(concat!(env!("CARGO_MANIFEST_DIR"), "/../.."));
    match run(&top, &args) {
        Ok(()) => ExitCode::SUCCESS,
        Err(why) => {
            eprintln!("{why}");
            ExitCode::FAILURE
        }
    }
}

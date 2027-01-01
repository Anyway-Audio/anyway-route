// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

//! The engine's options in a service's environment file (`ANYWAY_ROUTE_ARGS=...`), as systemd
//! reads them: words parted by spaces, a word with spaces in quotes.

const VARIABLE: &str = "ANYWAY_ROUTE_ARGS=";

/// The options a file gives; None: it has no such line. The last line holds.
pub fn given(file: &str) -> Option<String> {
    let line = file
        .lines()
        .rev()
        .find_map(|l| l.trim().strip_prefix(VARIABLE))?;
    let line = line.trim();
    let quoted = |q: char| {
        let inner = line.strip_prefix(q)?.strip_suffix(q)?;
        // `"a" "b"` is two words, not one in quotes.
        let mut before = ' ';
        for c in inner.chars() {
            if c == q && before != '\\' {
                return None;
            }
            before = c;
        }
        Some(inner)
    };
    Some(match (quoted('"'), quoted('\'')) {
        (Some(inner), _) => inner.replace("\\\"", "\"").replace("\\\\", "\\"),
        (_, Some(inner)) => inner.to_string(),
        _ => line.to_string(),
    })
}

/// The words, each as it is written, its quotes included.
fn words(args: &str) -> Vec<String> {
    let (mut all, mut word, mut quote) = (Vec::new(), String::new(), None);
    for c in args.chars() {
        match quote {
            Some(q) if c == q => quote = None,
            None if c == '"' || c == '\'' => quote = Some(c),
            None if c.is_whitespace() => {
                if !word.is_empty() {
                    all.push(std::mem::take(&mut word));
                }
                continue;
            }
            _ => {}
        }
        word.push(c);
    }
    if !word.is_empty() {
        all.push(word);
    }
    all
}

fn plain(word: &str) -> String {
    word.replace(['"', '\''], "")
}

/// The value of `--name value` or `--name=value`; the last one given.
fn value(args: &str, name: &str) -> Option<String> {
    let words = words(args);
    let mut found = None;
    for (i, w) in words.iter().enumerate() {
        let w = plain(w);
        if w == name {
            found = words.get(i + 1).map(|v| plain(v));
        } else if let Some(v) = w.strip_prefix(name).and_then(|v| v.strip_prefix('=')) {
            found = Some(v.to_string());
        }
    }
    found
}

pub fn card_of(args: &str) -> Option<String> {
    value(args, "--card")
}

/// The folder the options keep the patch in, when they name one.
pub fn place(args: &str) -> Option<String> {
    if let Some(dir) = value(args, "--state-dir") {
        return Some(dir);
    }
    let patch = value(args, "--patch")?;
    // Only a file of the usual name is found in the service's folder.
    patch.strip_suffix("/patch.toml").map(String::from)
}

/// The port of the routing page; None: the options say none.
pub fn page_port(args: &str) -> Option<u16> {
    let off = |w: &String| matches!(plain(w).as_str(), "--no-web" | "--no-page");
    if words(args).iter().any(off) {
        return None;
    }
    let port = value(args, "--web").and_then(|p| p.parse().ok());
    Some(port.unwrap_or(crate::DEFAULT_WEB_PORT))
}

/// The options without where files are kept, which the service itself says, and with this card.
pub fn without_places(args: &str, card: &str) -> String {
    const OUT: [&str; 4] = ["--card", "--patch", "--state-dir", "--log-dir"];
    let mut kept = Vec::new();
    let mut words = words(args).into_iter();
    while let Some(w) = words.next() {
        let name = plain(&w);
        if OUT.contains(&name.as_str()) {
            words.next();
        } else if !OUT.iter().any(|o| name.starts_with(&format!("{o}="))) {
            kept.push(w);
        }
    }
    kept.push(format!("--card {card}"));
    kept.join(" ")
}

/// The file with these options in place of those it gives, every other line as it is.
pub fn file_with(file: &str, args: &str) -> String {
    // One line, whatever stands in them: a second one would be a variable of its own.
    let args = &args.replace(|c: char| c.is_control(), " ");
    let value = if args.contains(['"', '\'', '\\']) {
        format!("\"{}\"", args.replace('\\', "\\\\").replace('"', "\\\""))
    } else {
        args.to_string()
    };
    let line = format!("{VARIABLE}{value}");
    let is = |l: &&str| l.trim().starts_with(VARIABLE);
    let at = file.lines().filter(is).count();
    let mut out = String::new();
    let mut seen = 0;
    for l in file.lines() {
        if is(&l) {
            seen += 1;
            if seen < at {
                continue;
            }
            out += &line;
        } else {
            out += l;
        }
        out.push('\n');
    }
    if at == 0 {
        out += &line;
        out.push('\n');
    }
    out
}

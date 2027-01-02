// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

//! The routing page's files, for the web listener (`anyway-route run --web <port> --page <dir>`):
//! read once from a directory at start and served from memory until the program ends (the
//! listener serves a fixed table; there is no file system behind it). Without `--page`, the
//! page built into the program ([`EMBEDDED`], gzipped only). Beside either, what the engine
//! serves ([`VERSION_PATH`]); and for an engine that serves no page but names where it is
//! (`--page-at`), the one small page that goes there ([`pointer()`]).

use std::path::Path;

use anyway_control_net::web::File;

/// A file of the page larger than this is refused.
pub const MAX_FILE_BYTES: u64 = 16 * 1024 * 1024;
/// At most this many files are read.
pub const MAX_FILES: usize = 256;
/// At most this many bytes in all.
pub const MAX_TOTAL_BYTES: u64 = 64 * 1024 * 1024;
/// Folders below the page's directory are read this deep at most.
const MAX_DEPTH: usize = 8;
/// At most this many names (files, folders and others) are looked at in all.
const MAX_ENTRIES: usize = 4096;

/// The routing page built into the program, served without `--page`: what `scripts/page.sh
/// --embed` wrote to `tools/anyway-route-cli/page` (checked in; `scripts/page.sh --check`, run by
/// CI, builds it again from the source and fails when a byte differs). Only the gzipped form of
/// each file is built in (the plain copies beside them are for the tests), but `index.html`,
/// which is there plain too: every browser takes gzip, and the listener answers 406 to a client
/// that does not. The WebAssembly module is in
/// two parts, the first load and the rest the page fetches on demand
/// (docs/design/page-delivery.md). Empty without the feature `page`: such a program serves a page
/// only with `--page`.
#[cfg(feature = "page")]
pub static EMBEDDED: &[File] = &[
    File::gzip(
        "/anyway_control_web.js",
        "text/javascript; charset=utf-8",
        include_bytes!("../page/anyway_control_web.js.gz"),
    ),
    File::wasm_gzip(
        "/anyway_control_web_bg.wasm",
        include_bytes!("../page/anyway_control_web_bg.wasm.gz"),
    ),
    File::wasm_gzip(
        "/anyway_control_web_rest.wasm",
        include_bytes!("../page/anyway_control_web_rest.wasm.gz"),
    ),
    File::gzip(
        "/favicon.svg",
        "image/svg+xml",
        include_bytes!("../page/favicon.svg.gz"),
    ),
    // Plain as well, alone of the files: a client that takes no gzip (a health check, curl)
    // is answered at `/`, for 11 KB.
    File::new(
        "/index.html",
        "text/html; charset=utf-8",
        include_bytes!("../page/index.html"),
    ),
    File::gzip(
        "/index.html",
        "text/html; charset=utf-8",
        include_bytes!("../page/index.html.gz"),
    ),
    File::gzip(
        "/page.css",
        "text/css; charset=utf-8",
        include_bytes!("../page/page.css.gz"),
    ),
    File::gzip(
        "/page.mjs",
        "text/javascript; charset=utf-8",
        include_bytes!("../page/page.mjs.gz"),
    ),
    // Screens of their own, each of which page.mjs imports when it is opened.
    File::gzip(
        "/replace.mjs",
        "text/javascript; charset=utf-8",
        include_bytes!("../page/replace.mjs.gz"),
    ),
    File::gzip(
        "/report.mjs",
        "text/javascript; charset=utf-8",
        include_bytes!("../page/report.mjs.gz"),
    ),
    File::gzip(
        "/networks.mjs",
        "text/javascript; charset=utf-8",
        include_bytes!("../page/networks.mjs.gz"),
    ),
    // Another language than English, fetched when it is chosen.
    File::gzip(
        "/words.mjs",
        "text/javascript; charset=utf-8",
        include_bytes!("../page/words.mjs.gz"),
    ),
    File::gzip(
        "/words-en-x-pirate.json",
        "application/json",
        include_bytes!("../page/words-en-x-pirate.json.gz"),
    ),
];

/// No page is built into this program (built without the feature `page`).
#[cfg(not(feature = "page"))]
pub static EMBEDDED: &[File] = &[];

/// Where the engine says what it serves: its version and a hash of the page's files, which the
/// page reads when it loads and again when the engine comes back, to say that it is out of date
/// (page.mjs, `staleNote`).
pub const VERSION_PATH: &str = "/version.json";

/// FNV-1a, 64 bits: enough to see that the page's files changed, not a guard against a forgery.
fn fnv(hash: u64, bytes: &[u8]) -> u64 {
    bytes.iter().fold(hash, |h, &b| {
        (h ^ u64::from(b)).wrapping_mul(0x0100_0000_01b3)
    })
}

/// A hash of the page `files` are: of each file's path, form (gzipped or not) and bytes, in the
/// order of path, whatever order they are given in. `/version.json` itself is left out.
pub fn page_hash(files: &[File]) -> String {
    let mut sorted: Vec<&File> = files.iter().filter(|f| f.path != VERSION_PATH).collect();
    sorted.sort_by_key(|f| (f.path, f.gzip));
    let mut h = 0xcbf2_9ce4_8422_2325;
    for f in sorted {
        h = fnv(h, f.path.as_bytes());
        h = fnv(h, &[0, u8::from(f.gzip)]);
        h = fnv(h, &(f.bytes.len() as u64).to_be_bytes());
        h = fnv(h, f.bytes);
    }
    format!("{h:016x}")
}

/// The ID the page's build gave it (scripts/page.sh: 16 hex digits, in `/index.html` as
/// `<meta name="anyway-page" content="…">`, and in page.mjs and both parts of its module, which
/// is how the page knows itself). None for a page that carries none (not built by page.sh).
pub fn page_id(files: &[File]) -> Option<String> {
    const BEFORE: &str = "<meta name=\"anyway-page\" content=\"";
    let index = files.iter().find(|f| f.path == "/index.html" && !f.gzip)?;
    let html = std::str::from_utf8(index.bytes).ok()?;
    let rest = &html[html.find(BEFORE)? + BEFORE.len()..];
    let id = &rest[..rest.find('"')?];
    let hex = |b: u8| b.is_ascii_digit() || (b'a'..=b'f').contains(&b);
    (id.len() == 16 && id.bytes().all(hex)).then(|| id.to_string())
}

/// `files` with [`VERSION_PATH`] added (in place of one the page brought): `{"engine": this
/// program's version, "page": the page's own ID}` ([`page_id`]; for a page that carries none,
/// the files' hash, [`page_hash`]). Kept for the program's life: made once.
pub fn with_version(files: &'static [File]) -> &'static [File] {
    let text = format!(
        "{{\"engine\":\"{}\",\"page\":\"{}\"}}\n",
        env!("CARGO_PKG_VERSION"),
        page_id(files).unwrap_or_else(|| page_hash(files))
    );
    let text: &'static str = Box::leak(text.into_boxed_str());
    let mut all: Vec<File> = files
        .iter()
        .filter(|f| f.path != VERSION_PATH)
        .copied()
        .collect();
    all.push(File::new(VERSION_PATH, "application/json", text.as_bytes()));
    Box::leak(all.into_boxed_slice())
}

/// What an engine whose page is served by another machine (`--page-at <url>`) answers at its
/// own address: one small page that goes there, and says where. `url` is as [`page_at`] took it.
pub fn pointer(url: &str) -> &'static [File] {
    let href = url.replace('&', "&amp;");
    let html = format!(
        "<!doctype html>\n<html lang=\"en\">\n<head>\n<meta charset=\"utf-8\">\n\
         <meta name=\"viewport\" content=\"width=device-width, initial-scale=1\">\n\
         <meta http-equiv=\"refresh\" content=\"0; url={href}\">\n<title>Anyway Route</title>\n\
         </head>\n<body>\n<p>This engine serves no routing page. Its page is at \
         <a href=\"{href}\">{href}</a>.</p>\n</body>\n</html>\n"
    );
    let html: &'static str = Box::leak(html.into_boxed_str());
    Box::leak(Box::new([File::new(
        "/index.html",
        "text/html; charset=utf-8",
        html.as_bytes(),
    )]))
}

/// The address given to `--page-at`: `http://host[:port]` and a path, of characters that need
/// no escaping in a link (letters, digits and `/ . _ ~ - % ? & = : @ + , ;`). Returned with a
/// path (`/` when none was given), and its origin (`http://host[:port]`), which the web
/// listener's list of pages takes.
pub fn page_at(text: &str) -> Result<(String, String), String> {
    let bad = || "not the address of a page (http://host[:port]/)".to_string();
    let rest = text.strip_prefix("http://").ok_or_else(bad)?;
    let (authority, path) = match rest.find(['/', '?']) {
        Some(i) if rest.as_bytes()[i] == b'/' => (&rest[..i], rest[i..].to_string()),
        Some(i) => (&rest[..i], format!("/{}", &rest[i..])),
        None => (rest, "/".to_string()),
    };
    let origin = format!("http://{authority}");
    anyway_control_net::web::OriginList::new()
        .insert(&origin)
        .map_err(|e| format!("{}: {e}", bad()))?;
    let plain = |b: u8| b.is_ascii_alphanumeric() || b"/._~-%?&=:@+,;".contains(&b);
    if !path.bytes().all(plain) {
        return Err(format!(
            "{}: its path holds a character a link cannot carry as it is",
            bad()
        ));
    }
    Ok((format!("{origin}{path}"), origin))
}

/// Whether the address given to `--page-at` (`url`, as [`page_at`] took it) is this engine's
/// own web listener: the port it listens on (`port`), at one of the addresses it answers on
/// (`own`), `localhost` or a name under it when one of those is loopback, or one of the
/// computer's names (`names`): bare, with `.local`, or as anyway-dns names it
/// (`<name>-mdns.local`, `<name>-mdns-<n>.local`). An engine on every interface (`own` holds
/// the unspecified address) is also at that address itself and at every loopback address.
/// The page at that address would be the pointer to it.
pub fn page_at_is_here(url: &str, port: u16, own: &[std::net::IpAddr], names: &[&str]) -> bool {
    let Some(rest) = url.strip_prefix("http://") else {
        return false;
    };
    let authority = &rest[..rest.find(['/', '?']).unwrap_or(rest.len())];
    let (host, its_port) = match authority.strip_prefix('[') {
        Some(v6) => match v6.split_once(']') {
            Some((host, after)) => (host, after.strip_prefix(':')),
            None => return false,
        },
        None => match authority.rsplit_once(':') {
            Some((host, p)) => (host, Some(p)),
            None => (authority, None),
        },
    };
    let its_port = match its_port {
        Some(p) => p.parse::<u16>().ok(),
        None => Some(80),
    };
    if its_port != Some(port) {
        return false;
    }
    let host = host.trim_end_matches('.').to_ascii_lowercase();
    let every = own.iter().any(std::net::IpAddr::is_unspecified);
    // The name before `.local`, without anyway-dns's `-mdns` or `-mdns-<n>` after it.
    let computer = |label: &str| -> String {
        let base = match label.rsplit_once("-mdns-") {
            Some((base, n)) if !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()) => base,
            _ => label.strip_suffix("-mdns").unwrap_or(label),
        };
        base.to_string()
    };
    match host.parse::<std::net::IpAddr>() {
        Ok(a) => own.contains(&a) || (every && (a.is_loopback() || a.is_unspecified())),
        Err(_) if host == "localhost" || host.ends_with(".localhost") => {
            every || own.iter().any(std::net::IpAddr::is_loopback)
        }
        Err(_) => names.iter().any(|n| {
            let n = n.trim().trim_end_matches('.').to_ascii_lowercase();
            !n.is_empty()
                && (host == n
                    || host
                        .strip_suffix(".local")
                        .is_some_and(|label| label == n || computer(label) == n))
        }),
    }
}

/// The page as read: its files, and what was left out, for the start lines.
#[derive(Debug)]
pub struct Loaded {
    pub files: &'static [File],
    pub left_out: Vec<String>,
}

/// The type a file is served with, by its extension; None for one that is not served.
fn content_type(name: &str) -> Option<&'static str> {
    let ext = name.rsplit_once('.')?.1.to_ascii_lowercase();
    Some(match ext.as_str() {
        "html" | "htm" => "text/html; charset=utf-8",
        "css" => "text/css; charset=utf-8",
        "js" | "mjs" => "text/javascript; charset=utf-8",
        "wasm" => "application/wasm",
        "json" | "map" => "application/json",
        "webmanifest" => "application/manifest+json",
        "svg" => "image/svg+xml",
        "png" => "image/png",
        "ico" => "image/x-icon",
        "txt" => "text/plain; charset=utf-8",
        "woff2" => "font/woff2",
        _ => return None,
    })
}

/// A name the listener can serve as it is asked for: letters, digits, `.`, `_` and `-`, not
/// starting with a dot (a request path is matched exactly, with no decoding).
fn plain_name(name: &str) -> bool {
    !name.is_empty()
        && !name.starts_with('.')
        && name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-'))
}

/// Whether `bytes` start as gzip does.
fn is_gzip(bytes: &[u8]) -> bool {
    bytes.len() >= 18 && bytes[..2] == [0x1f, 0x8b]
}

/// Reads the page in `dir`: every file below it (at most `MAX_DEPTH` folders down) whose name
/// is plain and whose type is known, served at its path from `dir` (`app/page.mjs` at
/// `/app/page.mjs`); a `name.gz` holding gzip is served at `name`, gzipped, beside `name` when
/// that exists too. It must hold `index.html`. Others are left out, and said; so are symbolic
/// links, which are not followed (a page is the files in its directory, and nothing else).
pub fn load(dir: &Path) -> Result<Loaded, String> {
    let mut walked = Walked::default();
    walk(dir, dir, "", 0, &mut walked)?;
    let Walked {
        mut found,
        mut left_out,
        ..
    } = walked;
    found.sort();
    let mut files = Vec::new();
    let mut total = 0u64;
    for (served, path) in found {
        let shown = path.display();
        let meta =
            std::fs::symlink_metadata(&path).map_err(|e| format!("cannot read {shown}: {e}"))?;
        if !meta.is_file() {
            return Err(format!("{shown} changed while the page was read"));
        }
        if meta.len() > MAX_FILE_BYTES {
            return Err(format!("{shown} is larger than {MAX_FILE_BYTES} bytes"));
        }
        total += meta.len();
        if total > MAX_TOTAL_BYTES {
            return Err(format!(
                "{} holds more than {MAX_TOTAL_BYTES} bytes to serve",
                dir.display()
            ));
        }
        let bytes = std::fs::read(&path).map_err(|e| format!("cannot read {shown}: {e}"))?;
        let (at, gzip) = match served.strip_suffix(".gz") {
            Some(plain) if is_gzip(&bytes) => (plain.to_string(), true),
            Some(_) => {
                left_out.push(format!("{served} (not gzip)"));
                continue;
            }
            None => (served, false),
        };
        let Some(ty) = content_type(&at) else {
            left_out.push(format!("{at} (a type not served)"));
            continue;
        };
        // Read once, served until the program ends.
        let at: &'static str = Box::leak(at.into_boxed_str());
        let bytes: &'static [u8] = Box::leak(bytes.into_boxed_slice());
        files.push(if gzip {
            File::gzip(at, ty, bytes)
        } else {
            File::new(at, ty, bytes)
        });
    }
    if !files.iter().any(|f| f.path == "/index.html") {
        return Err(format!("{} holds no index.html", dir.display()));
    }
    Ok(Loaded {
        files: Box::leak(files.into_boxed_slice()),
        left_out,
    })
}

/// What the walk found: the files to serve, what it left out, and how many names it looked at.
#[derive(Default)]
struct Walked {
    found: Vec<(String, std::path::PathBuf)>,
    left_out: Vec<String>,
    entries: usize,
}

/// Collects the files below `dir`, served under `prefix`; `top` is the page's directory. It
/// stops, refused, as soon as more than `MAX_FILES` files or `MAX_ENTRIES` names are found.
fn walk(top: &Path, dir: &Path, prefix: &str, depth: usize, w: &mut Walked) -> Result<(), String> {
    let entries =
        std::fs::read_dir(dir).map_err(|e| format!("cannot read {}: {e}", dir.display()))?;
    for entry in entries {
        let entry = entry.map_err(|e| format!("cannot read {}: {e}", dir.display()))?;
        w.entries += 1;
        if w.entries > MAX_ENTRIES {
            return Err(format!(
                "{} holds more than {MAX_ENTRIES} names to look at",
                top.display()
            ));
        }
        let name = entry.file_name().to_string_lossy().into_owned();
        if name.starts_with('.') {
            continue;
        }
        let served = format!("{prefix}/{name}");
        if !plain_name(&name) {
            w.left_out
                .push(format!("{served} (a name the page cannot ask for)"));
            continue;
        }
        let path = entry.path();
        // Not followed: a link could serve a file from anywhere, or loop.
        let meta = std::fs::symlink_metadata(&path)
            .map_err(|e| format!("cannot read {}: {e}", path.display()))?;
        if meta.file_type().is_symlink() {
            w.left_out
                .push(format!("{served} (a symbolic link, not followed)"));
        } else if meta.is_dir() {
            if depth >= MAX_DEPTH {
                w.left_out.push(format!("{served}/ (too deep)"));
            } else {
                walk(top, &path, &served, depth + 1, w)?;
            }
        } else if meta.is_file() {
            w.found.push((served, path));
            if w.found.len() > MAX_FILES {
                return Err(format!(
                    "{} holds more than {MAX_FILES} files to serve",
                    top.display()
                ));
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The workspace's root, from this crate's.
    fn root() -> std::path::PathBuf {
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
    }

    /// FNV-1a, 64 bits, of `bytes` with each carriage return left out (a checkout on Windows
    /// may end lines with CR LF): enough to see a change, not a guard against a forgery.
    fn fnv(bytes: &[u8]) -> u64 {
        bytes
            .iter()
            .filter(|&&b| b != b'\r')
            .fold(0xcbf2_9ce4_8422_2325, |h, &b| {
                (h ^ u64::from(b)).wrapping_mul(0x0100_0000_01b3)
            })
    }

    /// Each package reached from `from` in a Cargo.lock's text, as "name version", sorted. A
    /// dependency is written "name" (one version locked) or "name version [(source)]".
    fn lock_graph(lock: &str, from: &str) -> Vec<String> {
        // (name, version, dependencies) of each [[package]].
        let mut packages: Vec<(String, String, Vec<String>)> = Vec::new();
        let mut in_deps = false;
        for line in lock.lines().map(str::trim) {
            let quoted = |l: &str, key: &str| {
                l.strip_prefix(key)
                    .and_then(|r| r.trim().strip_prefix('='))
                    .map(|v| v.trim().trim_matches('"').to_string())
            };
            if line == "[[package]]" {
                packages.push(Default::default());
                in_deps = false;
            } else if let Some(p) = packages.last_mut() {
                if in_deps {
                    if line == "]" {
                        in_deps = false;
                    } else {
                        p.2.push(line.trim_end_matches(',').trim_matches('"').to_string());
                    }
                } else if let Some(n) = quoted(line, "name") {
                    p.0 = n;
                } else if let Some(v) = quoted(line, "version") {
                    p.1 = v;
                } else if line.starts_with("dependencies") {
                    in_deps = !line.ends_with(']');
                }
            }
        }
        let find = |dep: &str| {
            let mut words = dep.split(' ');
            let name = words.next().unwrap_or_default();
            let version = words.next();
            packages
                .iter()
                .position(|p| p.0 == name && version.is_none_or(|v| p.1 == v))
        };
        let mut seen = std::collections::BTreeSet::new();
        let mut todo: Vec<usize> = find(from).into_iter().collect();
        while let Some(i) = todo.pop() {
            if seen.insert(i) {
                todo.extend(packages[i].2.iter().filter_map(|d| find(d)));
            }
        }
        let mut out: Vec<String> = seen
            .into_iter()
            .map(|i| format!("{} {}", packages[i].0, packages[i].1))
            .collect();
        out.sort();
        out
    }

    /// What `page-inputs.txt` holds for the workspace at `root` now.
    /// Every file under `dir` (relative to `root`), by its path relative to `root`.
    fn files_under(root: &std::path::Path, dir: &std::path::Path, out: &mut Vec<String>) {
        let entries =
            std::fs::read_dir(root.join(dir)).unwrap_or_else(|e| panic!("{}: {e}", dir.display()));
        for entry in entries {
            let entry = entry.unwrap();
            let path = dir.join(entry.file_name());
            if entry.file_type().unwrap().is_dir() {
                files_under(root, &path, out);
            } else {
                out.push(path.to_str().unwrap().replace('\\', "/"));
            }
        }
    }

    fn page_inputs(root: &std::path::Path) -> String {
        let read = |p: &str| std::fs::read(root.join(p)).unwrap_or_else(|e| panic!("{p}: {e}"));
        let script = read("scripts/page.sh");
        let script_text = String::from_utf8_lossy(&script);
        let toolchain = script_text
            .lines()
            .find_map(|l| l.trim().strip_prefix("toolchain=\"${PAGE_TOOLCHAIN:-"))
            .and_then(|r| r.split('}').next())
            .unwrap_or("?");
        let mut out = String::from(
            "# What tools/anyway-route-cli/page was built from (written by scripts/page.sh --embed;\n\
             # checked by cargo test, page::tests::the_embedded_page_records_what_it_was_built_from).\n",
        );
        out.push_str(&format!("toolchain {toolchain}\n"));
        // The page crate's sources and the routing core's (built into the module from this
        // workspace, not from the registry), every file, in order: a test file needs no
        // rebuild, but is cheap to record.
        let mut files: Vec<String> = [
            "scripts/page.sh",
            "scripts/page-rustc.sh",
            "tools/anyway-route-page/Cargo.toml",
            "crates/anyway-route-core/Cargo.toml",
        ]
        .map(String::from)
        .into();
        let mut sources = Vec::new();
        for dir in [
            "tools/anyway-route-page/src",
            "crates/anyway-route-core/src",
        ] {
            files_under(root, std::path::Path::new(dir), &mut sources);
        }
        sources.sort();
        files.extend(sources);
        for file in &files {
            out.push_str(&format!("fnv64 {:016x} {file}\n", fnv(&read(file))));
        }
        let lock = String::from_utf8(read("Cargo.lock")).unwrap();
        for package in lock_graph(&lock, "anyway-route-page") {
            // The page crate's own version and the core's move with every release, and their
            // sources are hashed above.
            if !package.starts_with("anyway-route-page ")
                && !package.starts_with("anyway-route-core ")
            {
                out.push_str(&format!("lock {package}\n"));
            }
        }
        // And what was built from them: each file of tools/anyway-route-cli/page (the gzipped
        // ones are built into this program, the plain ones are what the tests read).
        let mut built = Vec::new();
        files_under(
            root,
            std::path::Path::new("tools/anyway-route-cli/page"),
            &mut built,
        );
        built.sort();
        for path in built {
            let bytes = std::fs::read(root.join(&path)).unwrap_or_else(|e| panic!("{path}: {e}"));
            let name = path.rsplit('/').next().unwrap_or(&path);
            // The bytes as they are: a gzipped file's carriage returns are its own.
            let hash = super::fnv(0xcbf2_9ce4_8422_2325, &bytes);
            let hash = if name.ends_with(".gz") || name.ends_with(".wasm") {
                hash
            } else {
                fnv(&bytes)
            };
            out.push_str(&format!("built {hash:016x} {name}\n"));
        }
        out
    }

    /// Where the first gzip member of `gz` ends (the index after its 8-byte trailer), for a
    /// member with no optional header field, as `gzip -n` writes it. The deflate stream is
    /// walked, not unpacked: finding its end needs its symbols, not its output. None for
    /// what is no such member.
    fn first_member_end(gz: &[u8]) -> Option<usize> {
        struct Bits<'a> {
            data: &'a [u8],
            at: usize,
        }
        impl Bits<'_> {
            fn take(&mut self, n: u32) -> Option<u32> {
                let mut v = 0;
                for i in 0..n {
                    let byte = *self.data.get(self.at / 8)?;
                    v |= u32::from((byte >> (self.at % 8)) & 1) << i;
                    self.at += 1;
                }
                Some(v)
            }
        }
        /// A canonical Huffman code, by lengths: counts of each length, symbols in order.
        struct Code {
            count: [u16; 16],
            symbol: Vec<u16>,
        }
        fn code(lengths: &[u8]) -> Code {
            let mut count = [0u16; 16];
            for l in lengths {
                count[usize::from(*l)] += 1;
            }
            count[0] = 0;
            let mut symbol: Vec<(u8, u16)> = lengths
                .iter()
                .enumerate()
                .filter(|(_, l)| **l != 0)
                .map(|(s, l)| (*l, s as u16))
                .collect();
            symbol.sort();
            Code {
                count,
                symbol: symbol.into_iter().map(|(_, s)| s).collect(),
            }
        }
        fn decode(bits: &mut Bits, c: &Code) -> Option<u16> {
            let (mut code, mut first, mut index) = (0i32, 0i32, 0i32);
            for len in 1..16 {
                code |= bits.take(1)? as i32;
                let count = i32::from(c.count[len]);
                if code - count < first {
                    return c.symbol.get((index + code - first) as usize).copied();
                }
                index += count;
                first = (first + count) << 1;
                code <<= 1;
            }
            None
        }
        const LEN_EXTRA: [u32; 29] = [
            0, 0, 0, 0, 0, 0, 0, 0, 1, 1, 1, 1, 2, 2, 2, 2, 3, 3, 3, 3, 4, 4, 4, 4, 5, 5, 5, 5, 0,
        ];
        const DIST_EXTRA: [u32; 30] = [
            0, 0, 0, 0, 1, 1, 2, 2, 3, 3, 4, 4, 5, 5, 6, 6, 7, 7, 8, 8, 9, 9, 10, 10, 11, 11, 12,
            12, 13, 13,
        ];
        const ORDER: [usize; 19] = [
            16, 17, 18, 0, 8, 7, 9, 6, 10, 5, 11, 4, 12, 3, 13, 2, 14, 1, 15,
        ];
        if gz.len() < 18 || gz[..4] != [0x1f, 0x8b, 8, 0] {
            return None;
        }
        let mut bits = Bits {
            data: gz,
            at: 10 * 8,
        };
        loop {
            let last = bits.take(1)? == 1;
            match bits.take(2)? {
                0 => {
                    let at = bits.at.div_ceil(8);
                    let len = usize::from(u16::from_le_bytes([*gz.get(at)?, *gz.get(at + 1)?]));
                    bits.at = (at + 4 + len) * 8;
                }
                kind @ (1 | 2) => {
                    let (lit, dist) = if kind == 1 {
                        let mut l = [8u8; 288];
                        l[144..256].fill(9);
                        l[256..280].fill(7);
                        (code(&l), code(&[5u8; 30]))
                    } else {
                        let nlen = bits.take(5)? as usize + 257;
                        let ndist = bits.take(5)? as usize + 1;
                        let ncode = bits.take(4)? as usize + 4;
                        let mut cl = [0u8; 19];
                        for o in ORDER.iter().take(ncode) {
                            cl[*o] = bits.take(3)? as u8;
                        }
                        let cl = code(&cl);
                        let mut lengths = Vec::with_capacity(nlen + ndist);
                        while lengths.len() < nlen + ndist {
                            match decode(&mut bits, &cl)? {
                                s @ 0..=15 => lengths.push(s as u8),
                                16 => {
                                    let prev = *lengths.last()?;
                                    let n = 3 + bits.take(2)? as usize;
                                    lengths.extend(std::iter::repeat_n(prev, n));
                                }
                                17 => {
                                    let n = 3 + bits.take(3)? as usize;
                                    lengths.extend(std::iter::repeat_n(0, n));
                                }
                                _ => {
                                    let n = 11 + bits.take(7)? as usize;
                                    lengths.extend(std::iter::repeat_n(0, n));
                                }
                            }
                        }
                        if lengths.len() != nlen + ndist {
                            return None;
                        }
                        (code(&lengths[..nlen]), code(&lengths[nlen..]))
                    };
                    loop {
                        match decode(&mut bits, &lit)? {
                            0..=255 => {}
                            256 => break,
                            s => {
                                bits.take(*LEN_EXTRA.get(usize::from(s) - 257)?)?;
                                let d = decode(&mut bits, &dist)?;
                                bits.take(*DIST_EXTRA.get(usize::from(d))?)?;
                            }
                        }
                    }
                }
                _ => return None,
            }
            if last {
                let end = bits.at.div_ceil(8) + 8;
                return (end <= gz.len()).then_some(end);
            }
        }
    }

    /// Each gzip copy built into the program is one gzip member and nothing more. gzip reads
    /// every member of a file one after another, so `scripts/page.sh --check` (which
    /// compares what a copy unpacks to) cannot tell; a browser may stop after the first.
    #[test]
    fn the_embedded_gzip_copies_are_one_member_each() {
        let dir = root().join("tools/anyway-route-cli/page");
        let mut seen = 0;
        let mut one = Vec::new();
        for entry in std::fs::read_dir(&dir).unwrap() {
            let path = entry.unwrap().path();
            if path.extension().is_some_and(|e| e == "gz") {
                let gz = std::fs::read(&path).unwrap();
                assert_eq!(
                    first_member_end(&gz),
                    Some(gz.len()),
                    "{}: not one gzip member with nothing after it",
                    path.display()
                );
                seen += 1;
                one = gz;
            }
        }
        // The program has the gzipped copies (and index.html plain as well); none without the
        // feature `page`, where the files are still checked in.
        #[cfg(feature = "page")]
        assert_eq!(
            seen,
            EMBEDDED.iter().filter(|f| f.gzip).count(),
            "a gzip copy of every file"
        );
        assert_eq!(seen, 12, "a gzip copy of every file page.sh builds");
        // The walk itself: two members, an empty member first, and bytes after the end are
        // each told from one member.
        let empty = [
            0x1f, 0x8b, 8, 0, 0, 0, 0, 0, 2, 3, 3, 0, 0, 0, 0, 0, 0, 0, 0, 0,
        ];
        assert_eq!(first_member_end(&empty), Some(empty.len()));
        let twice = [one.clone(), one.clone()].concat();
        assert_eq!(first_member_end(&twice), Some(one.len()));
        let empty_first = [empty.to_vec(), one.clone()].concat();
        assert_eq!(first_member_end(&empty_first), Some(empty.len()));
        let trailing = [one.clone(), vec![0]].concat();
        assert_eq!(first_member_end(&trailing), Some(one.len()));
        assert_eq!(first_member_end(&one[..one.len() - 1]), None);
        assert_eq!(
            first_member_end(b"not gzip at all, whatever its length"),
            None
        );
    }

    /// The record of what the embedded WebAssembly module and its glue were built from, as
    /// scripts/page.sh --embed wrote it (`page-inputs.txt`): the toolchain page.sh names, a hash
    /// of page.sh and of the page crate's files, and each package of the page crate's graph
    /// in Cargo.lock, by name and version (wasm-bindgen among them, whose CLI writes the glue);
    /// and a hash of each file built into the program. A change to any input without --embed,
    /// or to a built file by hand, fails this test. That the bytes are the ones built from the
    /// inputs is what page.sh --check proves (CI's page job), by building them; the hash here
    /// only sees a change (it is not a guard against a forgery).
    #[test]
    fn the_embedded_page_records_what_it_was_built_from() {
        let now = page_inputs(&root());
        let path = root().join("tools/anyway-route-cli/page-inputs.txt");
        if std::env::var_os("ANYWAY_ROUTE_WRITE_PAGE_INPUTS").is_some() {
            std::fs::write(&path, &now).unwrap();
        }
        let recorded = std::fs::read_to_string(&path).unwrap_or_default();
        assert!(
            recorded == now,
            "the page's build inputs changed since scripts/page.sh --embed: run it and commit \
             tools/anyway-route-cli/page and page-inputs.txt\n--- recorded\n{recorded}--- now\n{now}"
        );
    }

    #[test]
    fn the_page_crates_graph_is_read_from_the_lock_file() {
        let lock = r#"
[[package]]
name = "anyway-route-page"
version = "0.1.0"
dependencies = [
 "web 2.0.0",
]

[[package]]
name = "web"
version = "1.0.0"

[[package]]
name = "web"
version = "2.0.0"
dependencies = [
 "bindgen",
 "leaf 0.3.0 (registry+https://github.com/rust-lang/crates.io-index)",
]

[[package]]
name = "bindgen"
version = "0.2.0"

[[package]]
name = "leaf"
version = "0.3.0"

[[package]]
name = "unrelated"
version = "9.0.0"
"#;
        assert_eq!(
            lock_graph(lock, "anyway-route-page"),
            [
                "anyway-route-page 0.1.0",
                "bindgen 0.2.0",
                "leaf 0.3.0",
                "web 2.0.0"
            ]
        );
    }

    #[test]
    fn the_page_built_is_built_from_this_source() {
        // The page's own files, byte for byte but for the build's ID, which scripts/page.sh
        // writes into the two lines kept empty for it; the WebAssembly module, its glue and
        // the gzipped copies built into the program are checked by scripts/page.sh --check,
        // which builds them (CI).
        let id = page_id(&[File::new(
            "/index.html",
            "text/html; charset=utf-8",
            include_bytes!("../page/index.html"),
        )])
        .expect("the page built has its build's ID");
        // As scripts/page.sh builds it: without its comments.
        let module = page_gzip::without_comments(include_str!("../../../page/page.mjs"));
        let replace = page_gzip::without_comments(include_str!("../../../page/replace.mjs"));
        let report = page_gzip::without_comments(include_str!("../../../page/report.mjs"));
        let networks = page_gzip::without_comments(include_str!("../../../page/networks.mjs"));
        let words = page_gzip::without_comments(include_str!("../../../page/words.mjs"));
        let with_id = |source: &[u8]| {
            std::str::from_utf8(source)
                .unwrap()
                .replace(
                    "\n<meta name=\"anyway-page\" content=\"\">\n",
                    &format!("\n<meta name=\"anyway-page\" content=\"{id}\">\n"),
                )
                .replace(
                    "\nexport const PAGE_ID = \"\";\n",
                    &format!("\nexport const PAGE_ID = \"{id}\";\n"),
                )
                .into_bytes()
        };
        for (path, built, source) in [
            (
                "index.html",
                &include_bytes!("../page/index.html")[..],
                &include_bytes!("../../../page/index.html")[..],
            ),
            (
                "page.css",
                include_bytes!("../page/page.css"),
                include_bytes!("../../../page/page.css"),
            ),
            (
                "page.mjs",
                include_bytes!("../page/page.mjs"),
                module.as_bytes(),
            ),
            (
                "replace.mjs",
                include_bytes!("../page/replace.mjs"),
                replace.as_bytes(),
            ),
            (
                "report.mjs",
                include_bytes!("../page/report.mjs"),
                report.as_bytes(),
            ),
            (
                "networks.mjs",
                include_bytes!("../page/networks.mjs"),
                networks.as_bytes(),
            ),
            (
                "words.mjs",
                include_bytes!("../page/words.mjs"),
                words.as_bytes(),
            ),
            (
                "favicon.svg",
                include_bytes!("../page/favicon.svg"),
                include_bytes!("../../../page/favicon.svg"),
            ),
        ] {
            assert!(
                built != source || !matches!(path, "index.html" | "page.mjs"),
                "{path} carries no build ID: run scripts/page.sh --embed"
            );
            assert!(
                built == with_id(source),
                "{path} differs from page/: run scripts/page.sh --embed"
            );
        }
    }

    #[cfg(feature = "page")]
    #[test]
    fn the_embedded_page_has_each_file_gzipped_and_only_the_index_plain() {
        let paths = [
            "/anyway_control_web.js",
            "/anyway_control_web_bg.wasm",
            "/anyway_control_web_rest.wasm",
            "/favicon.svg",
            "/index.html",
            "/networks.mjs",
            "/page.css",
            "/page.mjs",
            "/replace.mjs",
            "/report.mjs",
            "/words-en-x-pirate.json",
            "/words.mjs",
        ];
        assert_eq!(EMBEDDED.len(), paths.len() + 1);
        for path in paths {
            let file = EMBEDDED.iter().find(|f| f.path == path && f.gzip);
            let file = file.expect(path);
            assert!(is_gzip(file.bytes), "{path} is gzip");
            assert_eq!(Some(file.content_type), content_type(path), "{path}");
            let plain = EMBEDDED.iter().find(|f| f.path == path && !f.gzip);
            assert_eq!(plain.is_some(), path == "/index.html", "{path}");
        }
        // What the plain copies would add to the program (about 1.4 MB) is not in it.
        let language = |f: &&File| f.path.starts_with("/words-");
        let size = |files: Vec<&File>| files.iter().map(|f| f.bytes.len()).sum::<usize>();
        let (languages, page): (Vec<_>, Vec<_>) = EMBEDDED.iter().partition(language);
        let (built_in, languages) = (size(page), size(languages));
        // 560,000 since 2026-12-31: the saved sets, and a take as one call (540,576 with them).
        // 580,000 since 2027-01-01: Ready check, a Dante source in steps, SDP, the newest version and
        // replacing a computer (570,746 with them).
        // 585,000 since 2027-01-01: what two joined networks are in the matrix, a trace and a tab of
        // their own (581,950 with them).
        // 600,000 since 2027-01-01: the choice of a language, and what finds a sentence in it
        // (589,900 with them).
        assert!(built_in < 600_000, "{built_in} bytes of page built in");
        // The languages have a limit of their own (Pirate alone: 32,600). scripts/page.sh holds each to
        // language_gzip_max.
        assert!(
            languages < 40_000,
            "{languages} bytes of languages built in"
        );
    }

    #[cfg(not(feature = "page"))]
    #[test]
    fn without_the_feature_no_page_is_built_in() {
        assert!(EMBEDDED.is_empty());
    }

    #[test]
    fn the_page_loads_the_module_it_carries_and_its_rest_on_demand() {
        let text = include_str!("../page/page.mjs");
        assert!(
            text.contains("\"./anyway_control_web.js\""),
            "page.mjs imports the glue"
        );
        assert!(
            text.contains("\"anyway_control_web_rest.wasm\""),
            "page.mjs fetches the module's second part"
        );
    }

    #[test]
    fn the_version_file_says_the_engine_and_a_hash_that_follows_the_files() {
        static A: [File; 2] = [
            File::new("/index.html", "text/html; charset=utf-8", b"<p>a</p>"),
            File::gzip("/page.mjs", "text/javascript; charset=utf-8", b"one"),
        ];
        static SWAPPED: [File; 2] = [A[1], A[0]];
        static CHANGED: [File; 2] = [
            A[0],
            File::gzip("/page.mjs", "text/javascript; charset=utf-8", b"two"),
        ];
        static PLAIN: [File; 2] = [
            A[0],
            File::new("/page.mjs", "text/javascript; charset=utf-8", b"one"),
        ];
        let hash = page_hash(&A);
        assert_eq!(hash.len(), 16);
        assert_eq!(page_hash(&SWAPPED), hash, "the order given does not matter");
        assert_ne!(page_hash(&CHANGED), hash, "a byte changed");
        assert_ne!(page_hash(&PLAIN), hash, "another form");

        let served = with_version(&A);
        assert_eq!(served.len(), 3);
        let v = served.iter().find(|f| f.path == VERSION_PATH).unwrap();
        assert_eq!(v.content_type, "application/json");
        assert!(!v.gzip);
        assert_eq!(
            std::str::from_utf8(v.bytes).unwrap(),
            format!(
                "{{\"engine\":\"{}\",\"page\":\"{hash}\"}}\n",
                env!("CARGO_PKG_VERSION")
            )
        );
        // Made again from what is served: one version file, the same hash.
        let again = with_version(served);
        assert_eq!(again.len(), 3);
        assert_eq!(page_hash(again), hash);
    }

    #[test]
    fn the_version_file_names_the_page_by_the_id_its_build_gave_it() {
        static BUILT: [File; 2] = [
            File::new(
                "/index.html",
                "text/html; charset=utf-8",
                b"<head>\n<meta name=\"anyway-page\" content=\"0123456789abcdef\">\n</head>",
            ),
            File::gzip("/page.mjs", "text/javascript; charset=utf-8", b"one"),
        ];
        assert_eq!(page_id(&BUILT).as_deref(), Some("0123456789abcdef"));
        let v = with_version(&BUILT);
        let v = v.iter().find(|f| f.path == VERSION_PATH).unwrap();
        assert_eq!(
            std::str::from_utf8(v.bytes).unwrap(),
            format!(
                "{{\"engine\":\"{}\",\"page\":\"0123456789abcdef\"}}\n",
                env!("CARGO_PKG_VERSION")
            )
        );
        // No ID (the source's empty one, a page made by hand), or not one: the files' hash.
        for html in [
            &b"<meta name=\"anyway-page\" content=\"\">"[..],
            b"<meta name=\"anyway-page\" content=\"0123456789ABCDEF\">",
            b"<meta name=\"anyway-page\" content=\"0123456789abcdef0\">",
            b"<meta name=\"anyway-page\" content=\"0123",
            b"<p>a</p>",
        ] {
            let files = [File::new("/index.html", "text/html; charset=utf-8", html)];
            assert_eq!(page_id(&files), None, "{:?}", std::str::from_utf8(html));
        }
        // The gzipped copy is not read for it.
        let gz = [File::gzip(
            "/index.html",
            "text/html; charset=utf-8",
            BUILT[0].bytes,
        )];
        assert_eq!(page_id(&gz), None);
    }

    #[test]
    #[cfg(feature = "page")]
    fn the_page_built_in_carries_one_id_in_its_page_and_its_record() {
        let id = page_id(EMBEDDED).expect("the page built in has its build's ID");
        // The plain copy of page.mjs beside the gzipped one served (scripts/page.sh --check
        // holds the two to one build).
        let mjs = include_str!("../page/page.mjs");
        assert!(mjs.contains(&format!("\nexport const PAGE_ID = \"{id}\";\n")));
    }

    #[test]
    fn page_at_naming_the_engines_own_address_is_seen() {
        use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};
        let own = [IpAddr::V4(Ipv4Addr::new(192, 0, 2, 10))];
        let names = ["Desk"];
        for (url, here) in [
            ("http://192.0.2.10:8080/", true),
            ("http://192.0.2.10:8080/?engine=a", true),
            ("http://192.0.2.10:8080", true),
            ("http://desk:8080/", true),
            ("http://DESK.local:8080/", true),
            ("http://desk.local.:8080/", true),
            // Another port, another machine, another name.
            ("http://192.0.2.10:8081/", false),
            ("http://192.0.2.10/", false),
            ("http://192.0.2.20:8080/", false),
            ("http://desk-2.local:8080/", false),
            ("http://desk.example:8080/", false),
            // Loopback is not served by an engine on one interface.
            ("http://127.0.0.1:8080/", false),
            ("http://localhost:8080/", false),
            ("https://192.0.2.10:8080/", false),
        ] {
            assert_eq!(page_at_is_here(url, 8080, &own, &names), here, "{url}");
        }
        assert!(page_at_is_here("http://192.0.2.10/", 80, &own, &names));
        let all = [
            IpAddr::V4(Ipv4Addr::LOCALHOST),
            IpAddr::V6(Ipv6Addr::LOCALHOST),
            own[0],
        ];
        for url in [
            "http://127.0.0.1:8080/",
            "http://localhost:8080/",
            "http://[::1]:8080/",
        ] {
            assert!(page_at_is_here(url, 8080, &all, &[]), "{url}");
        }
        assert!(!page_at_is_here("http://[::1]:8081/", 8080, &all, &[]));
        // The name anyway-dns gives the computer, with or without its number.
        for (url, here) in [
            ("http://desk-mdns.local:8080/", true),
            ("http://Desk-mdns-2.local:8080/", true),
            ("http://desk-mdns-.local:8080/", false),
            ("http://desk-mdns-x.local:8080/", false),
            ("http://other-mdns.local:8080/", false),
            ("http://desk-mdns:8080/", false),
        ] {
            assert_eq!(page_at_is_here(url, 8080, &own, &names), here, "{url}");
        }
        // On every interface (--interface 0.0.0.0): that address itself, all of loopback, and
        // the names under localhost.
        let every = [IpAddr::V4(Ipv4Addr::UNSPECIFIED), own[0]];
        for url in [
            "http://0.0.0.0:8080/",
            "http://127.0.0.1:8080/",
            "http://127.0.0.2:8080/",
            "http://[::1]:8080/",
            "http://[::]:8080/",
            "http://localhost:8080/",
            "http://foo.localhost:8080/",
            "http://192.0.2.10:8080/",
        ] {
            assert!(page_at_is_here(url, 8080, &every, &[]), "{url}");
            assert!(!page_at_is_here(url, 8081, &every, &[]), "{url}");
        }
        assert!(!page_at_is_here(
            "http://192.0.2.20:8080/",
            8080,
            &every,
            &[]
        ));
        // On one interface that is not loopback, none of those is this engine.
        for url in [
            "http://0.0.0.0:8080/",
            "http://127.0.0.2:8080/",
            "http://foo.localhost:8080/",
        ] {
            assert!(!page_at_is_here(url, 8080, &own, &names), "{url}");
        }
        // On loopback itself: its names, not the rest of 127.0.0.0/8.
        let lo = [IpAddr::V4(Ipv4Addr::LOCALHOST)];
        assert!(page_at_is_here(
            "http://foo.localhost:8080/",
            8080,
            &lo,
            &[]
        ));
        assert!(!page_at_is_here("http://127.0.0.2:8080/", 8080, &lo, &[]));
        assert!(!page_at_is_here("http://desk:8080/", 8080, &all, &[""]));
    }

    #[test]
    fn page_at_takes_a_plain_http_address_and_gives_its_origin() {
        assert_eq!(
            page_at("http://192.0.2.20:8080"),
            Ok((
                "http://192.0.2.20:8080/".to_string(),
                "http://192.0.2.20:8080".to_string()
            ))
        );
        assert_eq!(
            page_at("http://engine-b.example:8080/?engine=192.0.2.30:8080&x=1"),
            Ok((
                "http://engine-b.example:8080/?engine=192.0.2.30:8080&x=1".to_string(),
                "http://engine-b.example:8080".to_string()
            ))
        );
        assert_eq!(
            page_at("http://engine-b.example?engine=a").unwrap().0,
            "http://engine-b.example/?engine=a"
        );
        for bad in [
            "",
            "engine-b.example:8080",
            "https://engine-b.example/",
            "ws://192.0.2.20:8080/",
            "http://",
            "http://bad name.example/",
            "http://engine-b.example/\"><script>",
            "http://engine-b.example/a b",
            "http://engine-b.example/<",
            "http://engine-b.example/'",
        ] {
            assert!(page_at(bad).is_err(), "{bad:?}");
        }
    }

    #[test]
    fn the_pointer_is_one_small_page_that_goes_to_the_address() {
        let (url, _) = page_at("http://192.0.2.20:8080/?engine=a&b=c").unwrap();
        let files = pointer(&url);
        assert_eq!(files.len(), 1);
        assert_eq!(
            (files[0].path, files[0].gzip),
            ("/index.html", false),
            "plain: any client reads it"
        );
        let html = std::str::from_utf8(files[0].bytes).unwrap();
        assert!(html.len() < 1024, "{}", html.len());
        assert!(html.contains(
            "<meta http-equiv=\"refresh\" content=\"0; url=http://192.0.2.20:8080/?engine=a&amp;b=c\">"
        ));
        assert!(html.contains("<a href=\"http://192.0.2.20:8080/?engine=a&amp;b=c\">"));
        assert!(
            !html.contains("<script"),
            "nothing to run: the listener's policy allows none"
        );
    }

    struct Dir(std::path::PathBuf);

    impl Drop for Dir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn dir(tag: &str, files: &[(&str, &[u8])]) -> Dir {
        let d =
            std::env::temp_dir().join(format!("anyway-route-page-{}-{tag}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        for (name, bytes) in files {
            let path = d.join(name);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, bytes).unwrap();
        }
        Dir(d)
    }

    fn find(loaded: &Loaded, path: &str) -> Vec<File> {
        loaded
            .files
            .iter()
            .filter(|f| f.path == path)
            .copied()
            .collect()
    }

    /// A gzip member of an empty file: header, empty deflate block, CRC and size.
    const EMPTY_GZIP: &[u8] = &[
        0x1f, 0x8b, 8, 0, 0, 0, 0, 0, 0, 3, 3, 0, 0, 0, 0, 0, 0, 0, 0, 0,
    ];

    #[test]
    fn a_page_is_read_with_its_types_and_folders() {
        let d = dir(
            "types",
            &[
                ("index.html", b"<!doctype html>"),
                ("page.css", b"body{}"),
                ("page.mjs", b"export {}"),
                ("pkg/anyway_control_web_bg.wasm", b"\0asm"),
                ("pkg/anyway_control_web.js", b"export {}"),
            ],
        );
        let loaded = load(&d.0).unwrap();
        assert!(loaded.left_out.is_empty(), "{:?}", loaded.left_out);
        let paths: Vec<&str> = loaded.files.iter().map(|f| f.path).collect();
        assert_eq!(
            paths,
            [
                "/index.html",
                "/page.css",
                "/page.mjs",
                "/pkg/anyway_control_web.js",
                "/pkg/anyway_control_web_bg.wasm"
            ]
        );
        let wasm = find(&loaded, "/pkg/anyway_control_web_bg.wasm")[0];
        assert_eq!(wasm.content_type, "application/wasm");
        assert_eq!(wasm.bytes, b"\0asm");
        assert!(!wasm.gzip);
        assert_eq!(
            find(&loaded, "/page.mjs")[0].content_type,
            "text/javascript; charset=utf-8"
        );
        assert_eq!(
            find(&loaded, "/index.html")[0].content_type,
            "text/html; charset=utf-8"
        );
    }

    #[test]
    fn a_gzipped_file_is_served_at_its_plain_name_beside_the_plain_one() {
        let d = dir(
            "gzip",
            &[
                ("index.html", b"<!doctype html>"),
                ("app.wasm", b"\0asm"),
                ("app.wasm.gz", EMPTY_GZIP),
                ("broken.js.gz", b"not gzip at all, but long"),
            ],
        );
        let loaded = load(&d.0).unwrap();
        let both = find(&loaded, "/app.wasm");
        assert_eq!(both.len(), 2);
        assert!(both.iter().any(|f| f.gzip && f.bytes == EMPTY_GZIP));
        assert!(both.iter().any(|f| !f.gzip && f.bytes == b"\0asm"));
        assert!(both.iter().all(|f| f.content_type == "application/wasm"));
        assert!(find(&loaded, "/broken.js").is_empty());
        assert_eq!(loaded.left_out, ["/broken.js.gz (not gzip)"]);
    }

    #[test]
    fn hidden_odd_and_unknown_files_are_left_out() {
        let d = dir(
            "odd",
            &[
                ("index.html", b"<!doctype html>"),
                (".secret", b"x"),
                (".git/config", b"x"),
                ("with space.css", b"x"),
                ("notes.md", b"x"),
            ],
        );
        let loaded = load(&d.0).unwrap();
        let paths: Vec<&str> = loaded.files.iter().map(|f| f.path).collect();
        assert_eq!(paths, ["/index.html"]);
        let mut said = loaded.left_out.clone();
        said.sort();
        assert_eq!(
            said,
            [
                "/notes.md (a type not served)",
                "/with space.css (a name the page cannot ask for)"
            ]
        );
    }

    #[test]
    fn a_page_without_index_html_or_a_folder_that_is_not_there_is_refused() {
        let d = dir("noindex", &[("page.css", b"body{}")]);
        let e = load(&d.0).expect_err("refused");
        assert!(e.ends_with("holds no index.html"), "{e}");
        let gone = d.0.join("not-there");
        let e = load(&gone).expect_err("refused");
        assert!(e.starts_with("cannot read "), "{e}");
    }

    #[cfg(unix)]
    #[test]
    fn symbolic_links_are_not_followed() {
        let outside = dir("outside", &[("secret.txt", b"not for the page")]);
        let d = dir("links", &[("index.html", b"<p>page</p>")]);
        std::os::unix::fs::symlink(outside.0.join("secret.txt"), d.0.join("secret.txt")).unwrap();
        std::os::unix::fs::symlink(&outside.0, d.0.join("elsewhere")).unwrap();
        // A folder that links to itself: never walked.
        std::os::unix::fs::symlink(&d.0, d.0.join("again")).unwrap();
        let loaded = load(&d.0).unwrap();
        let paths: Vec<&str> = loaded.files.iter().map(|f| f.path).collect();
        assert_eq!(paths, ["/index.html"]);
        let mut left_out = loaded.left_out.clone();
        left_out.sort();
        assert_eq!(
            left_out,
            [
                "/again (a symbolic link, not followed)",
                "/elsewhere (a symbolic link, not followed)",
                "/secret.txt (a symbolic link, not followed)",
            ]
        );
    }

    #[test]
    fn too_many_files_are_refused_as_they_are_found() {
        let names: Vec<String> = (0..=MAX_FILES).map(|i| format!("f{i}.txt")).collect();
        let files: Vec<(&str, &[u8])> = names.iter().map(|n| (n.as_str(), &b"x"[..])).collect();
        let d = dir("many", &files);
        let e = load(&d.0).expect_err("refused");
        assert!(
            e.ends_with(&format!("holds more than {MAX_FILES} files to serve")),
            "{e}"
        );
    }
}

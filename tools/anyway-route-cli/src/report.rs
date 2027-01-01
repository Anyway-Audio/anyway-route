// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

//! `anyway-route report`: one text file about a fault, for whoever is asked to find it. It is
//! made from what lies on the disk, so it works when the engine does not start. Names and
//! addresses are replaced by codes; what each stands for goes into a second file, for the person
//! alone. Nothing is sent anywhere.

use std::fmt::Write as _;
use std::fs::File;
use std::io::{ErrorKind, Write as _};
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use anyway_route::core::dante::document::{self, Document};
use anyway_route::core::dante::store::{self as dante_store, DANTE_FILE};
use anyway_route::core::entry;
use anyway_route::core::history::rfc3339;
use anyway_route::core::line::{self, Kind, Line};
use anyway_route::core::patch::{Patch, ReadError, Subscription};
use anyway_route::core::read;
use anyway_route::core::store::{default_path, running_on, Running, MAX_FILE_BYTES};
use anyway_route::log::blank::Blank;
use anyway_route::log::mark::Mark;
use anyway_route::log::{crash_file, mark_file, names, report};
use clap::Args;

mod asked;
pub use asked::reports;

/// The form of the file.
const FORMAT: u32 = 1;
/// Where the packages' system unit keeps its state and its log (dist/systemd).
const SYSTEM_STATE: &str = "/var/lib/anyway-route";
const SYSTEM_LOG: &str = "/run/anyway-route";

#[derive(Args, Clone)]
pub struct Report {
    /// The patch file, as `run --patch`
    #[arg(long, conflicts_with = "state_dir")]
    patch: Option<PathBuf>,
    /// The engine's state folder, as `run --state-dir`
    #[arg(long, value_name = "DIR")]
    state_dir: Option<PathBuf>,
    /// The folder of the log, as `run --log-dir` [default: beside the patch file]
    #[arg(long, value_name = "DIR")]
    log_dir: Option<PathBuf>,
    /// Leave names and addresses as they are, and add the history log of earlier versions
    #[arg(long)]
    names: bool,
    /// The file to write (default: `anyway-route-report-<time>.txt` in this folder)
    #[arg(long, value_name = "FILE")]
    out: Option<PathBuf>,
}

/// Where an engine's files are.
#[derive(Debug, PartialEq)]
struct Place {
    patch: PathBuf,
    log: PathBuf,
}

/// The folder a file is in.
fn folder(file: &Path) -> &Path {
    let folder = file.parent().filter(|f| !f.as_os_str().is_empty());
    folder.unwrap_or(Path::new("."))
}

impl Place {
    fn state(&self) -> &Path {
        folder(&self.patch)
    }

    fn stem(&self) -> String {
        stem(&self.patch)
    }

    /// The previous copy of the patch, which stands in for one that is damaged.
    fn previous(&self) -> PathBuf {
        let mut name = self.patch.as_os_str().to_owned();
        name.push(".previous");
        name.into()
    }

    /// The file of the Dante output blocks, and the copy before it.
    fn dante(&self) -> [PathBuf; 2] {
        let previous = format!("{DANTE_FILE}.previous");
        [self.state().join(DANTE_FILE), self.state().join(previous)]
    }

    /// Every file that a report reads.
    fn files(&self) -> Vec<PathBuf> {
        let stem = self.stem();
        let log = names(&self.log, &stem);
        let mut lock = self.patch.as_os_str().to_owned();
        lock.push(".lock");
        let mut all = vec![
            self.patch.clone(),
            self.previous(),
            lock.into(),
            mark_file(self.state(), &stem),
            crash_file(self.state(), &stem),
            log.log,
            log.old,
        ];
        if self.log != self.state() {
            all.push(mark_file(&self.log, &stem));
        }
        all.extend(self.dante());
        all.extend(self.old_logs());
        all
    }

    /// The history logs of versions before this one: named after the patch file, or in a folder
    /// of its own always so.
    fn old_logs(&self) -> Vec<PathBuf> {
        let mut files = vec![format!("{}.log", self.stem()), "patch.log".to_string()];
        files.dedup();
        let files = files.iter().flat_map(|f| [f.clone(), format!("{f}.1")]);
        files.map(|f| self.log.join(f)).collect()
    }

    /// The command that makes a report of this place.
    fn command(&self, r: &Report) -> String {
        let mut line = "anyway-route report".to_string();
        if r.names {
            line.push_str(" --names");
        }
        let out = r.out.as_deref().map(|o| (" --out ", o));
        let given = [(" --patch ", &*self.patch), (" --log-dir ", &*self.log)];
        for (option, path) in given.into_iter().chain(out) {
            line.push_str(option);
            line.push_str(&quoted(&path.to_string_lossy()));
        }
        line
    }
}

/// An argument as a shell takes it.
fn quoted(arg: &str) -> String {
    let plain = |c: char| c.is_alphanumeric() || "/._-+:=@".contains(c);
    match !arg.is_empty() && arg.chars().all(plain) {
        true => arg.to_string(),
        false => format!("'{}'", arg.replace('\'', r"'\''")),
    }
}

/// What the log's files are named after.
pub fn stem(patch: &Path) -> String {
    let stem = patch.file_stem().unwrap_or(patch.as_os_str());
    stem.to_string_lossy().into_owned()
}

/// The place given, or the first of the usual ones that has something in it; and the other one,
/// if it has too: `system` is the unit's.
fn place(r: &Report, usual: PathBuf, system: Place) -> (Place, Option<Place>) {
    let beside = |patch: PathBuf| {
        let log = folder(&patch).to_path_buf();
        Place { patch, log }
    };
    let given = match (&r.patch, &r.state_dir) {
        (Some(p), _) => Some(p.clone()),
        (None, Some(d)) => Some(d.join("patch.toml")),
        (None, None) => None,
    };
    let is_given = given.is_some() || r.log_dir.is_some();
    let mut place = beside(given.unwrap_or(usual));
    let is_there = |p: &Place| p.patch.exists() || names(&p.log, &p.stem()).log.exists();
    // One that may not be looked into is there too.
    let folders = [system.state(), &system.log].map(|d| std::fs::symlink_metadata(d).is_ok());
    let mut other = (!is_given && folders.contains(&true)).then_some(system);
    if !is_there(&place) {
        place = other.take().unwrap_or(place);
    }
    if let Some(d) = &r.log_dir {
        place.log = d.clone();
    }
    (place, other)
}

/// The place of the packages' system unit.
fn system() -> Place {
    Place {
        patch: Path::new(SYSTEM_STATE).join("patch.toml"),
        log: SYSTEM_LOG.into(),
    }
}

/// A folder or file of the place that this user may not read.
fn refused(p: &Place) -> bool {
    let n = names(&p.log, &p.stem());
    let denied = |e: std::io::Error| e.kind() == ErrorKind::PermissionDenied;
    let folder = |d: &Path| std::fs::read_dir(d).err().is_some_and(denied);
    let file = |f: &Path| read::open(f).err().is_some_and(denied);
    folder(p.state()) || folder(&p.log) || file(&p.patch) || file(&n.log)
}

pub fn command(r: &Report, computer: Option<String>) -> ExitCode {
    let mut out = std::io::stdout();
    match make(r, computer.as_deref()) {
        Ok(said) => {
            let _ = out.write_all(said.as_bytes());
            ExitCode::SUCCESS
        }
        Err(why) => {
            let _ = std::io::stderr().write_all(format!("anyway-route report: {why}\n").as_bytes());
            ExitCode::FAILURE
        }
    }
}

/// Makes the files; what is to be said, or why it cannot be.
fn make(r: &Report, computer: Option<&str>) -> Result<String, String> {
    let (place, other) = place(r, default_path(), system());
    if refused(&place) {
        return Err(format!(
            "this user may not read the engine's files. Run:\n  sudo {}",
            place.command(r)
        ));
    }
    let unix = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH);
    let now = rfc3339(unix.map_or(0, |d| d.as_millis() as u64));
    let mut blank = Blank::new(r.names, computer);
    let mut text = text(&place, &now, &mut blank);
    let other = other.map(|o| {
        text.push_str("\n== Another engine\nthe system unit's has files on this computer too: they are not in this report\n");
        format!(
            "This computer has files of a system unit's engine too, which are not in this report. For a report of that one:\n  sudo {}\n",
            o.command(&Report { out: None, ..r.clone() })
        )
    });
    let compact: String = now[..19].chars().filter(char::is_ascii_digit).collect();
    let file = r
        .out
        .clone()
        .unwrap_or_else(|| PathBuf::from(format!("anyway-route-report-{compact}.txt")));
    let cannot = |f: &Path, e| format!("{} cannot be written: {e}", f.display());
    // The list first: without it nobody could say what the codes of the report stand for.
    let mut list_file = None;
    if !r.names {
        let mut list = String::from(
            "Never send this file: it says what the codes in the report stand for. It is for you alone.\n\n",
        );
        for (code, value) in blank.given() {
            let _ = writeln!(
                list,
                "{code}  {}",
                value.replace(char::is_control, "\u{FFFD}")
            );
        }
        let mut name = file.file_stem().unwrap_or_default().to_owned();
        name.push("-names-KEEP-PRIVATE.txt");
        let at = file.with_file_name(name);
        private(&at, &list).map_err(|e| cannot(&at, e))?;
        list_file = Some(at);
    }
    if let Err(e) = private(&file, &text) {
        if let Some(list) = list_file {
            let _ = std::fs::remove_file(list);
        }
        return Err(cannot(&file, e));
    }
    let shown = std::path::absolute(&file).unwrap_or(file.clone());
    let mut said = format!(
        "read: {} and the log in {}\nwritten: {}\n",
        place.patch.display(),
        place.log.display(),
        shown.display()
    );
    said.push_str(&other.unwrap_or_default());
    let Some(list_file) = list_file else {
        said.push_str("Names and addresses are in it as they are (--names).\n");
        return Ok(said);
    };
    let shown = std::path::absolute(&list_file).unwrap_or(list_file);
    let _ = writeln!(
        said,
        "what the codes stand for, for you alone: {}",
        shown.display()
    );
    said.push_str("Names are replaced where we could mark them. Please read it before you give it to anybody.\n");
    Ok(said)
}

/// Writes a new file that only this person can read: whoever called sudo, not root. One that is
/// there is not written over. No control character is in it that a terminal would obey.
fn private(file: &Path, text: &str) -> std::io::Result<()> {
    let mut how = std::fs::OpenOptions::new();
    how.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        how.mode(0o600);
    }
    let clean = |c: char| c.is_control() && c != '\n';
    let mut file = how.open(file)?;
    own(&file)?;
    file.write_all(text.replace(clean, "\u{FFFD}").as_bytes())
}

/// Under sudo, gives a file to the person who called it.
#[cfg(unix)]
fn own(file: &File) -> std::io::Result<()> {
    // SAFETY: geteuid(2) reads nothing and cannot fail.
    if unsafe { libc::geteuid() } != 0 {
        return Ok(());
    }
    let id = |name| std::env::var(name).ok()?.parse::<u32>().ok();
    let (Some(user), Some(group)) = (id("SUDO_UID"), id("SUDO_GID")) else {
        return Ok(());
    };
    std::os::unix::fs::fchown(file, Some(user), Some(group))
}

#[cfg(not(unix))]
fn own(_file: &File) -> std::io::Result<()> {
    Ok(())
}

/// The report of what lies on the disk.
fn text(place: &Place, now: &str, blank: &mut Blank) -> String {
    let (mut text, log) = parts(place, now, blank, report::MOST, None);
    text.push_str(&log.text);
    text
}

/// The report up to the log's entries, and those of the newest `most` bytes of the log. `standing`:
/// how things stand, where the engine itself is asked. Every part that is not made of words of ours
/// goes through `blank`.
fn parts(
    place: &Place,
    now: &str,
    blank: &mut Blank,
    most: u64,
    standing: Option<&[Line]>,
) -> (String, report::Entries) {
    let stem = place.stem();
    // The log first: what it says goes into the head.
    let log = report::entries(&place.log, &stem, blank, most);
    let mut t = format!("Anyway Route report, format {FORMAT}\nmade: {now}\n");
    t.push_str(match blank.shows() {
        true => "names and addresses: as they are (--names)\n",
        false => "names, addresses and identities are replaced by codes; text whose private parts are not known is withheld\n",
    });
    if standing.is_none() {
        let state = log.summed_up.as_deref().unwrap_or("none in the log");
        let _ = writeln!(
            t,
            "how things stand is known from the log's last summary: {state}"
        );
    }
    let _ = writeln!(
        t,
        "lines of the log that could not be read: {}",
        log.skipped
    );

    for file in place.files() {
        let why = read::open(&file).err();
        if let Some(why) = why.filter(|e| e.kind() != ErrorKind::NotFound) {
            let name = file.file_name().unwrap_or_default().to_string_lossy();
            let _ = writeln!(t, "not read: {}: {why}", blank.net(&name));
        }
    }

    head(&mut t, "Program");
    let _ = writeln!(t, "this program: version {}", env!("CARGO_PKG_VERSION"));
    let _ = match running_on(&place.patch) {
        Running::No => writeln!(t, "no engine runs on this patch file"),
        Running::Version(v) => writeln!(t, "an engine runs: version {}", blank.net(&v)),
        Running::Unknown => writeln!(t, "an engine runs, of a version not known"),
    };
    if let Some(mark) = Mark::newest(place.state(), Some(&place.log), &stem) {
        let _ = writeln!(
            t,
            "last run: {}, version {}",
            mark.run,
            blank.net(&mark.version)
        );
        if !matches!(running_on(&place.patch), Running::No) && mark.ended.is_none() {
            t.push_str("it has not ended\n");
        } else {
            let boot = anyway_route::boot::id().filter(|_| !cfg!(windows));
            let _ = writeln!(
                t,
                "seen from now: {}",
                blank.line(&mark.told_by(boot.as_deref()))
            );
        }
    }

    if let Some(standing) = standing {
        head(&mut t, "State");
        for line in standing {
            let line = blank.line(line);
            let _ = writeln!(t, "{}", line.strip_prefix(report::SUMMARY).unwrap_or(&line));
        }
    }

    head(&mut t, "Computer");
    for (what, is) in computer(&place.log) {
        let _ = writeln!(t, "{what}: {}", blank.facts(is.trim()));
    }

    head(&mut t, "Network");
    let mut seen = 0;
    for (name, address) in anyway_stream::net::interfaces() {
        seen += 1;
        let link = format!("{:?}", anyway_stream::net::link_kind(address)).to_lowercase();
        let more = crate::control_net::read(address, None).into_iter().next();
        let more = more.map_or(String::new(), |i| {
            let up = if i.link_up { "up" } else { "down" };
            let speed = match i.speed_bps {
                0 => String::new(),
                bps => format!(", {} Mbit/s", bps / 1_000_000),
            };
            format!(", {up}{speed}, /{}", i.prefix_len)
        });
        let line = entry!(Info, Network, "{}: {}", line::interface(&name), address);
        let _ = writeln!(t, "{}, {link}{more}", blank.line(&line));
    }
    if seen == 0 {
        t.push_str("no interface with an IPv4 address\n");
    }

    head(&mut t, "Patch");
    match read_patch(&place.patch) {
        Ok(p) => patch(&mut t, &p, blank),
        Err(why) => {
            let previous = read_patch(&place.previous());
            if why.is_none() && previous.is_err() {
                t.push_str("no patch file\n");
            } else {
                let why = why.unwrap_or("it is missing".into());
                let _ = writeln!(t, "cannot be read: {}", blank.line(&why));
            }
            if let Ok(p) = previous {
                t.push_str("this is its previous copy:\n");
                patch(&mut t, &p, blank);
            }
        }
    }

    dante(&mut t, place, blank);

    head(&mut t, "What broke");
    match report::crashes(place.state(), &stem, blank) {
        Some(notes) => t.push_str(&notes),
        None => t.push_str("nothing noted\n"),
    }

    old_log(&mut t, place, blank);

    head(&mut t, "Log, the newest entries");
    (t, log)
}

fn head(t: &mut String, of: &str) {
    let _ = write!(t, "\n== {of}\n");
}

/// The history log of versions before this one: its size and dates; the text, which has no marks,
/// only with names.
fn old_log(t: &mut String, place: &Place, blank: &Blank) {
    for file in place.old_logs() {
        let Ok(m) = read::open(&file).and_then(|f| f.metadata()) else {
            continue;
        };
        let changed = m.modified().ok();
        let changed = changed.and_then(|c| c.duration_since(std::time::UNIX_EPOCH).ok());
        let changed = rfc3339(changed.map_or(0, |d| d.as_millis() as u64));
        let name = file.file_name().unwrap_or_default().to_string_lossy();
        head(t, "History log of an earlier version");
        let _ = writeln!(t, "{name}: {} bytes, last written {changed}", m.len());
        if blank.shows() {
            t.push_str(&read::tail(&file, 1 << 20).unwrap_or_default());
        }
    }
}

/// The patch in a file, or why there is none; no reason: there is no file.
fn read_patch(file: &Path) -> Result<Patch, Option<Line>> {
    match Patch::parse_file(&read_text(file, MAX_FILE_BYTES)?) {
        Ok((patch, _)) => Ok(patch),
        Err(ReadError::Newer(v)) => Err(Some(newer(v))),
        Err(ReadError::Contradicts(why) | ReadError::Syntax(why)) => Err(Some(unmarked(&why))),
    }
}

/// The text of a file, or why there is none, as [`read_patch`].
fn read_text(file: &Path, most: u64) -> Result<String, Option<Line>> {
    let bytes = read::whole(file, most).map_err(|e| match e.kind() {
        ErrorKind::NotFound => None,
        _ => Some(unmarked(&e)),
    })?;
    String::from_utf8(bytes).map_err(|e| Some(unmarked(&e)))
}

fn unmarked(why: &dyn std::fmt::Display) -> Line {
    entry!(Warn, File, "{}", line::other(why))
}

fn newer(version: u32) -> Line {
    entry!(
        Warn,
        File,
        "it is version {}, newer than this program knows",
        version
    )
}

fn read_dante(file: &Path) -> Result<Document, Option<Line>> {
    use document::ReadError;
    Document::parse(&read_text(file, dante_store::MAX_FILE_BYTES)?).map_err(|e| {
        Some(match e {
            ReadError::Newer(v) => newer(v),
            ReadError::Contradicts(why) | ReadError::Syntax(why) => unmarked(&why),
        })
    })
}

/// The Dante output blocks in their file, field by field; nothing where there never was one.
fn dante(t: &mut String, place: &Place, blank: &mut Blank) {
    let [file, previous] = place.dante().map(|f| read_dante(&f));
    if matches!((&file, &previous), (Err(None), Err(None))) {
        return;
    }
    head(t, "Dante output blocks");
    let doc = match file {
        Ok(doc) => doc,
        Err(why) => {
            let why = why.unwrap_or("it is missing".into());
            let _ = writeln!(t, "cannot be read: {}", blank.line(&why));
            let Ok(doc) = previous else { return };
            t.push_str("this is the copy before it:\n");
            doc
        }
    };
    let computers = doc.chain.computers.iter();
    let computers: Vec<Line> = computers
        .map(|c| {
            let own = if Some(c.id) == doc.own_id {
                ", this one"
            } else {
                ""
            };
            let (name, id) = (line::name(&c.name), line::id(c.id));
            entry!(Info, Stream, "{} ({}{})", name, id, own)
        })
        .collect();
    let line = entry!(
        Info,
        Stream,
        "version {}, rules {}, carried by {}",
        doc.version,
        doc.chain.rules,
        line::joined(&computers, ", ")
    );
    let _ = writeln!(t, "{}", blank.line(&line));
    for l in &doc.lines {
        let _ = writeln!(t, "{}", blank.line(&dante_line(l)));
    }
    let _ = writeln!(
        t,
        "removed: {}; versions that wait: {} of lines, {} of who carries them",
        doc.gone.len(),
        doc.kept_lines.len(),
        doc.kept_chains.len()
    );
}

fn dante_line(l: &document::Line) -> Line {
    let routes: Vec<Line> = l
        .routes
        .iter()
        .map(|r| {
            let unit = r.unit.as_ref();
            let unit = unit.map(|u| entry!(Info, Stream, ", unit {}", line::id(u)));
            entry!(
                Info,
                Stream,
                "; channel {}: {} channel {}{}{}",
                r.channel,
                line::name(&r.stream),
                r.from,
                unit,
                path(r.sdp.as_deref())
            )
        })
        .collect();
    // A line of beta.8 still names its receiver; a block has none.
    let receiver = Some(&l.receiver).filter(|r| !r.name.is_empty()).map(|r| {
        let model = Some(&r.model).filter(|m| !m.is_empty());
        let model = model.map(|m| entry!(Info, Stream, ", {}", line::name(m)));
        let (to, id) = (line::name(&r.name), line::id(r.device));
        entry!(Info, Stream, " for {} ({}{})", to, id, model)
    });
    let labels: Vec<Line> = (1..)
        .zip(&l.labels)
        .filter(|(_, label)| !label.is_empty())
        .map(|(c, label)| entry!(Info, Stream, "{} {}", c, line::name(label)))
        .collect();
    let labels = (!labels.is_empty())
        .then(|| entry!(Info, Stream, "; labels: {}", line::joined(&labels, ", ")));
    entry!(
        Info,
        Stream,
        "{} (number {}){}, {} channels, {} ms, to {}:{}, from {}{}{}",
        line::name(&l.name),
        l.number,
        receiver,
        l.channels,
        l.delay_ms,
        l.group,
        l.port,
        l.origin,
        labels,
        line::joined(&routes, "")
    )
}

/// The patch, field by field: never the file, nor a description as it is.
fn patch(t: &mut String, p: &Patch, blank: &mut Blank) {
    let _ = writeln!(
        t,
        "version {}, engine {}",
        p.version,
        blank.part(Kind::Name, &p.name)
    );
    if !p.location.is_empty() {
        let _ = writeln!(t, "location: {}", blank.part(Kind::Name, &p.location));
    }
    let _ = match p.card {
        Some(c) => writeln!(
            t,
            "sound card: {}, {} outputs, {} inputs",
            c.kind.words(),
            c.outputs,
            c.inputs
        ),
        None => writeln!(
            t,
            "sound card: the device, {} outputs, {} inputs",
            p.outputs.len(),
            p.inputs.len()
        ),
    };
    for (what, device) in [
        ("output device", &p.device),
        ("input device", &p.input_device),
    ] {
        if let Some(d) = device {
            let _ = writeln!(t, "{what}: {}", blank.part(Kind::SoundCard, d));
        }
    }
    let _ = writeln!(t, "clock role: {}", p.clock_role.words());
    for k in &p.known_outputs {
        let name = blank.part(Kind::SoundCard, &k.name);
        let _ = writeln!(
            t,
            "sound output {}: {name}, {} channels",
            k.block,
            k.outputs.len()
        );
    }
    for s in &p.subscriptions {
        let _ = writeln!(t, "{}", blank.line(&subscription(s)));
    }
    for s in &p.sends {
        let line = entry!(
            Info,
            Stream,
            "send [{}] {}{}, inputs {}, to {}:{}, {} at {} Hz, {} frames a packet",
            s.id,
            line::name(&s.name),
            off(s.enabled),
            line::joined(&s.sources, ", "),
            s.group,
            s.port,
            line::Built(encoding(&s.format.encoding)),
            s.format.sample_rate,
            s.format.frames_per_packet
        );
        let _ = writeln!(t, "{}", blank.line(&line));
    }
}

fn off(enabled: bool) -> &'static str {
    if enabled {
        ""
    } else {
        ", off"
    }
}

/// An encoding this program knows, or that it is another.
fn encoding(is: &str) -> &'static str {
    let known = ["L16", "L24", "AM824"].into_iter().find(|k| *k == is);
    known.unwrap_or("another encoding")
}

/// What a description says that names nobody, and the addresses in it.
fn path(sdp: Option<&str>) -> Line {
    use anyway_stream::proto::sdp::Sdp;
    let sdp = sdp.and_then(|t| Sdp::parse(t).ok());
    let Some(i) = sdp.and_then(|d| d.streams().into_iter().next()) else {
        return "; a path with no description".into();
    };
    // The kind of clock alone: the rest names one.
    let clock = format!("{:?}", i.ref_clock);
    let clock = clock.split(|c: char| !c.is_alphanumeric()).next();
    entry!(
        Info,
        Stream,
        "; path to {}:{}, from {}, {} channels at {} Hz, clock {}",
        i.destination,
        i.port,
        i.origin,
        i.channels,
        i.sample_rate,
        line::Built(clock.unwrap_or("").to_string())
    )
}

fn subscription(s: &Subscription) -> Line {
    let map: Vec<Line> = s
        .map
        .iter()
        .map(|m| entry!(Info, Stream, "{}:{}", m.channel, m.output))
        .collect();
    let paths: Vec<Line> = s.paths.iter().map(|p| path(p.sdp.as_deref())).collect();
    let follow = s
        .follow
        .map(|f| line::Built(format!("{f:?}").to_lowercase()));
    let label = Some(&s.label).filter(|l| !l.is_empty());
    let label = label.map(|l| entry!(Info, Stream, ", called {}", line::name(l)));
    let unit = s
        .identity
        .as_ref()
        .map(|i| entry!(Info, Stream, ", unit {}", line::id(i)));
    entry!(
        Info,
        Stream,
        "subscription [{}] {}{}{}{}, goes by {}, channel:output {}{}",
        s.id,
        line::name(&s.name),
        label,
        off(s.enabled),
        unit,
        follow,
        line::joined(&map, " "),
        line::joined(&paths, "")
    )
}

/// The first line of a program's output.
#[cfg(not(target_os = "linux"))]
fn ask(program: &str, args: &[&str]) -> Option<String> {
    let out = std::process::Command::new(program)
        .args(args)
        .output()
        .ok()?;
    let text = String::from_utf8_lossy(&out.stdout).into_owned();
    let line = text.lines().find(|l| !l.trim().is_empty())?;
    Some(line.trim().to_string())
}

/// What is known of the computer, each with its name.
fn computer(log: &Path) -> Vec<(&'static str, String)> {
    let mut all = vec![(
        "built for",
        format!("{} {}", std::env::consts::OS, std::env::consts::ARCH),
    )];
    let threads = std::thread::available_parallelism().map_or(0, |n| n.get());
    #[cfg(target_os = "linux")]
    {
        let read = |f: &str| std::fs::read_to_string(f).unwrap_or_default();
        let field = |text: &str, key: &str| {
            let line = text.lines().find(|l| l.starts_with(key))?;
            let (_, is) = line.split_once([':', '='])?;
            Some(is.trim().trim_matches('"').to_string())
        };
        let cpu = read("/proc/cpuinfo");
        let memory = read("/proc/meminfo");
        let system = field(&read("/etc/os-release"), "PRETTY_NAME");
        let kernel = Some(read("/proc/sys/kernel/osrelease"));
        let model = field(&cpu, "model name").or(field(&cpu, "Model"));
        let (total, free) = (field(&memory, "MemTotal"), field(&memory, "MemAvailable"));
        let load = Some(read("/proc/loadavg"));
        for (what, is) in [
            ("system", system),
            ("kernel", kernel),
            ("processor", model),
            ("memory", total),
            ("memory free", free),
            ("load", load),
        ] {
            all.extend(is.map(|is| (what, is)));
        }
    }
    #[cfg(target_os = "macos")]
    for (what, program, args) in [
        ("system", "/usr/bin/sw_vers", &["-productVersion"][..]),
        (
            "processor",
            "/usr/sbin/sysctl",
            &["-n", "machdep.cpu.brand_string"],
        ),
        ("memory, bytes", "/usr/sbin/sysctl", &["-n", "hw.memsize"]),
        ("load", "/usr/sbin/sysctl", &["-n", "vm.loadavg"]),
    ] {
        all.extend(ask(program, args).map(|is| (what, is)));
    }
    #[cfg(windows)]
    all.extend(ask("cmd", &["/c", "ver"]).map(|is| ("system", is)));
    all.push(("processors", threads.to_string()));
    let free = free_mb(log).map_or("not known".to_string(), |mb| format!("{mb} MB"));
    all.push(("disk of the log, free", free));
    all
}

#[cfg(unix)]
fn free_mb(folder: &Path) -> Option<u64> {
    use std::os::unix::ffi::OsStrExt;
    let path = std::ffi::CString::new(folder.as_os_str().as_bytes()).ok()?;
    // SAFETY: statvfs reads the path, which ends with a null, and writes the one structure.
    unsafe {
        let mut s: libc::statvfs = std::mem::zeroed();
        // The fields' sizes differ from system to system.
        #[allow(clippy::unnecessary_cast)]
        (libc::statvfs(path.as_ptr(), &mut s) == 0)
            .then(|| (s.f_bavail as u64).saturating_mul(s.f_frsize as u64) >> 20)
    }
}

#[cfg(not(unix))]
fn free_mb(_folder: &Path) -> Option<u64> {
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use anyway_route::core::core::Core;
    use anyway_route::core::line::Sink;
    use anyway_route::core::patch::{Follow, MapEntry, PathEntry};
    use anyway_route::core::store::Store;
    use anyway_route::log::mark::How;
    use anyway_route::log::{Log, Options, Time};
    use std::sync::Arc;
    use std::time::Duration;

    struct Clocks;

    impl Time for Clocks {
        fn now(&self) -> (u64, u64) {
            (1_000, 1_800_000_000_000)
        }
    }

    /// Whether `word` stands in `text` by itself.
    fn stands_in(text: &str, word: &str) -> bool {
        text.match_indices(word).any(|(at, w)| {
            let part = |c: Option<char>| c.is_some_and(|c| c.is_alphanumeric());
            !part(text[..at].chars().next_back()) && !part(text[at + w.len()..].chars().next())
        })
    }

    #[test]
    fn no_planted_word_is_in_a_report() {
        let d = std::env::temp_dir().join(format!("anyway-report-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        // Names with quotation marks, of other letters, of one letter, and a word of ours.
        let names = [
            "Desk \"B\"",
            "舞台左",
            "Ж",
            "clock",
            "Böll & Söhne",
            "Zebra; Xylophone",
        ];
        let cards = ["Anna's AirPods", "Card of Quentin"];
        let addresses = ["192.0.2.77", "2001:db8::7e57", "198.51.100.201"];
        let ids = ["0123456789abcdef0123456789abcdef", "12-34-56"];
        let people = ["Mallory Quick", "wanda"];

        let state = d.join("Vault of Mallory Quick");
        let place = Place {
            patch: state.join("patch.toml"),
            log: state.clone(),
        };
        let (log, _) = Log::open(Options {
            folder: Some(state.clone()),
            state: Some(state.clone()),
            stem: "patch".into(),
            small: false,
            version: "9.9",
            boot: None,
            time: Arc::new(Clocks),
            panics: |_| (),
        });
        let sink: Arc<dyn Sink> = Arc::new(log.clone());
        let outputs = vec!["Out 1".to_string(), names[1].to_string()];
        let store = Store::at(place.patch.clone());
        let mut core = Core::open(store, Some(sink), names[0], None, outputs, true, 0, 1_000);
        let mut who = anyway_route::core::event_log::Source::Aes70.who();
        (who.kind, who.name) = (2, people[1].into());
        (who.principal, who.peer) = (ids[0].into(), format!("[{}]:50000", addresses[1]));
        core.made_by(who, |core| {
            core.set_name(1_000, names[3].into()).unwrap();
            core.set_location(1_000, names[5].into()).unwrap();
            core.set_device(1_000, Some(cards[0].into())).unwrap();
            core.set_input_device(1_000, Some(cards[1].into())).unwrap();
            core.set_port_name(1_000, true, 1, names[4].into()).unwrap();
            for (n, name) in names.iter().enumerate() {
                let sdp = format!(
                    "v=0\r\no={} 77 1 IN IP4 {}\r\ns={name}\r\nc=IN IP4 239.70.0.{}/32\r\nt=0 0\r\n\
                     m=audio 5004 RTP/AVP 97\r\na=rtpmap:97 L24/48000/2\r\na=ptime:1\r\n\
                     a=ts-refclk:ptp=IEEE1588-2008:AC-DE-48-FF-FE-99-88-77:0\r\na=mediaclk:direct=0\r\n",
                    people[1], addresses[0], n + 1
                );
                let sub = Subscription {
                    id: n as u32 + 1,
                    label: names[2].into(),
                    name: name.to_string(),
                    identity: Some(ids[0].into()),
                    enabled: true,
                    follow: Some(Follow::Name),
                    last_ptp: false,
                    redundant_set: 0,
                    delay_us: None,
                    map: vec![MapEntry { output: 1, channel: 1 }],
                    paths: vec![PathEntry { endpoint: n as u32 + 1, sdp: Some(sdp) }],
                };
                core.add(1_000, 1_000, sub).unwrap();
            }
            for id in 1..=6u32 {
                core.set_label(1_000, 1_000, id, people[0].into()).unwrap();
                core.set_enabled(1_000, 1_000, id, false).unwrap();
                core.set_enabled(1_000, 1_000, id, true).unwrap();
            }
        });
        core.tick(40_000, 40_000);
        core.left_out(
            1_000,
            names[0],
            &format!("{} is too long, says {}", names[0], addresses[0]),
        );
        // As a library says it: nothing marked.
        core.say(
            1_000,
            0,
            format!("lost {} of {} at {}", names[4], people[0], addresses[2]),
        );
        let marked = entry!(
            Info,
            Network,
            "in {} by {} from {} at {}: {}",
            line::path(&state),
            line::person(people[1]),
            line::id(ids[1]),
            addresses[2].parse::<std::net::Ipv4Addr>().unwrap(),
            line::url("http://wanda.example.org/x")
        );
        log.line(0, marked);
        for (id, l) in crate::summary::lines(&core) {
            log.line(id, l);
        }
        log.end(
            How::Error,
            format!("{} refused {}", addresses[0], names[0]).into(),
            Duration::from_secs(10),
        );
        std::fs::write(
            state.join("patch.log"),
            format!("{} [0] {}\n", names[0], people[0]),
        )
        .unwrap();
        std::fs::write(
            state.join("patch.crash"),
            format!("run 1, 2027-01-15T08:00:00.000Z, thread main, src/x.rs:1, 1 times\n{} broke\n  at /home/wanda/src/x.rs\nZebra is no line of a trace\n", names[0]),
        )
        .unwrap();
        // Lines the net has to find: an entry whose marks were lost says nothing at all.
        let file = names_of(&place);
        let mut whole = std::fs::read_to_string(&file).unwrap();
        whole.push_str(&format!(
            "1.009999 2027-01-15T08:00:00.000Z +000001.000 I engine [0] {} is here\tname:3-999\n",
            names[0]
        ));
        whole.push_str("1.0100");
        std::fs::write(&file, &whole).unwrap();
        let planted: Vec<&str> = [&names[..], &cards, &addresses, &ids, &people].concat();
        for word in &planted {
            assert!(whole.contains(word) || *word == cards[1], "planted: {word}");
        }

        let mut blank = Blank::new(false, Some("wanda.example.org"));
        let text = text(&place, "2027-01-15T08:00:00.000Z", &mut blank);
        for word in planted.iter().filter(|w| **w != "clock") {
            assert!(!stands_in(&text, word), "{word}:\n{text}");
        }
        for word in ["wanda", "Mallory", "99-88-77", "example.org"] {
            assert!(!text.contains(word), "{word}:\n{text}");
        }
        // A stream called "clock" has a code, and our own word stays.
        let code = blank
            .given()
            .iter()
            .find(|(_, v)| v == "clock")
            .unwrap()
            .0
            .clone();
        assert!(
            text.contains(&format!("version 4, engine {code}\n"))
                || text.contains(&format!("engine {code}\n")),
            "{text}"
        );
        assert!(
            text.contains("clock role: ") && text.contains("clock ptp")
                || text.contains("clock Ptp"),
            "{text}"
        );
        // What helps the search is there.
        for kept in [
            "239.70.0.3:5004",
            "Out 1",
            "2 channels at 48000 Hz",
            "src/x.rs:1",
            "[text withheld, ",
        ] {
            assert!(text.contains(kept), "{kept}:\n{text}");
        }
        assert!(
            text.contains("lines of the log that could not be read: 1\n"),
            "{text}"
        );
        // The running engine's own answer hides as much, and the values of its codes are only what AES70
        // shows: no person, no path, no name of the computer.
        let standing: Vec<Line> = crate::summary::lines(&core)
            .into_iter()
            .map(|(_, l)| l)
            .collect();
        let ask = |most| {
            asked::entry(
                &place,
                "2027-01-15T08:00:00.000Z",
                Some("wanda.example.org"),
                names[3],
                &standing,
                most,
            )
        };
        let entry = ask(256 << 10);
        let text = String::from_utf8(entry.text.0.clone()).unwrap();
        assert!(!entry.cut, "{text}");
        for word in planted.iter().filter(|w| **w != "clock") {
            assert!(!stands_in(&text, word), "{word}:\n{text}");
        }
        assert!(
            text.contains("\n== State\nclock: no PTP clock runs"),
            "{text}"
        );
        let values: Vec<&str> = entry.codes.iter().map(|c| c.value.as_str()).collect();
        assert!(
            values.contains(&names[0]) && values.contains(&ids[0]),
            "{values:?}"
        );
        // (Mallory Quick is a label of a subscription too, which AES70 shows.)
        for private in ["wanda", "Vault", "Quentin", "/", "AirPods"] {
            assert!(
                !values.iter().any(|v| v.contains(private)),
                "{private}: {values:?}"
            );
        }
        for c in &entry.codes {
            assert!(text.contains(&c.code), "{}:\n{text}", c.code);
        }
        // Bounded: of the log the newest entries, whole ones.
        for most in [1_000, 3_000, 6_000] {
            let entry = ask(most);
            let short = String::from_utf8(entry.text.0).unwrap();
            assert!(
                entry.cut && short.len() <= most,
                "{} of {most}",
                short.len()
            );
            let (_, log) = short.split_once("== Log, the newest entries\n").unwrap();
            // (By number and time: a code is numbered as it is first met, so others in a shorter log.)
            let heads = |log: &str| -> Vec<String> {
                let head = |l: &str| l.split(' ').take(2).collect::<Vec<_>>().join(" ");
                log.lines().map(head).collect()
            };
            assert!(heads(&text).ends_with(&heads(log)), "{short}");
            assert!(log.is_empty() || log.starts_with("1."), "{log}");
        }
        // With names all of it is there, the old log too.
        let mut blank = Blank::new(true, None);
        let all = super::text(&place, "now", &mut blank);
        assert!(names.iter().all(|n| all.contains(n)) && all.contains("Mallory Quick"));
        std::fs::remove_dir_all(&d).unwrap();
    }

    /// The Dante output blocks: whoever receives them, what they carry, who sends to their
    /// addresses and who meddles with them, in the log, the summary and their file, also a damaged
    /// one.
    #[test]
    fn no_planted_word_of_the_dante_lines_is_in_a_report() {
        use anyway_route::core::core::Identity;
        use anyway_route::core::dante::document::{Id, Source as Carried};
        use anyway_route::core::dante::line::{GONE_MS, LOOK_FIRST_MS};
        use anyway_route::core::network::{ClockState, FoundEngine, CAP_DANTE_FOUND};
        use anyway_route::core::resolve::{Heard, LineHeard, Sighting};
        use anyway_route::core::send_state::{LinkKind, PtpState, SendAction};

        let d = std::env::temp_dir().join(format!("anyway-report-dante-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        let state = d.join("Vault of Mallory Quick");
        std::fs::create_dir_all(&state).unwrap();
        let place = Place {
            patch: state.join("patch.toml"),
            log: state.clone(),
        };
        let receivers = ["Amp \"B\"", "舞台左", "Zebra; Xylophone"];
        let sources = ["Pulpit of Quentin", "Ж", "Böll & Söhne"];
        let (own, sender, stranger) = ("192.0.2.77", "192.0.2.78", "198.51.100.201");
        let leaders = ["AC-DE-48-FF-FE-33-44-55", "AC-DE-48-FF-FE-66-77-88"];
        let at = |a: &str| a.parse::<std::net::Ipv4Addr>().unwrap();
        let device = |n: u8| {
            Id([
                0xd7, n, 0xc1, 0xff, 0xfe, 0x31, 0x32, 0x33, 9, 9, 9, 9, 9, 9, 9, 9,
            ])
        };
        let sdp = |n: usize| {
            format!(
                "v=0\r\no=wanda 7{n} 1 IN IP4 {sender}\r\ns={}\r\nc=IN IP4 239.70.0.{}/32\r\nt=0 0\r\n\
                 m=audio 5004 RTP/AVP 97\r\na=rtpmap:97 L24/48000/2\r\na=ptime:1\r\n\
                 a=ts-refclk:ptp=IEEE1588-2008:{}:0\r\na=mediaclk:direct=0\r\n",
                sources[n],
                n + 1,
                leaders[0]
            )
        };
        let open = |log: &Log| {
            let sink: Arc<dyn Sink> = Arc::new(log.clone());
            let outputs = vec!["Out 1".to_string()];
            let store = Store::at(place.patch.clone());
            let mut core = Core::open(store, Some(sink), "Rack", None, outputs, true, 0, 1_000);
            core.set_clock(ClockState {
                locked: true,
                leader: Some(leaders[1].into()),
                ..ClockState::default()
            });
            core.send_link(0, 1_000, LinkKind::Wired);
            core.send_clock(0, 1_000, PtpState::Following);
            let (aid, caps) = ([0xe5; 16], 0);
            core.carry_lines(0, 1_000, Identity { aid, caps }, at(own));
            core
        };
        let log = |run: &str| {
            let (log, _) = Log::open(Options {
                folder: Some(state.clone()),
                state: Some(state.clone()),
                stem: "patch".into(),
                small: false,
                version: "9.9",
                boot: Some(run.into()),
                time: Arc::new(Clocks),
                panics: |_| (),
            });
            log
        };

        let first = log("one");
        let mut core = open(&first);
        let mut now = LOOK_FIRST_MS;
        let mut who = anyway_route::core::event_log::Source::Aes70.who();
        (who.kind, who.name) = (2, "wanda".into());
        who.peer = format!("{stranger}:50000");
        for n in 0..sources.len() {
            use anyway_stream::proto::sdp::Sdp;
            let stream = Sdp::parse(&sdp(n)).unwrap().streams().remove(0);
            let addresses = vec![(stream.destination, stream.port)];
            let sighting = Sighting {
                keywords: None,
                stream,
                key: format!("sap {sender} 7{n}"),
                heard_from: Some(at(sender)),
                second: None,
                addresses,
            };
            core.found(now, now, sighting);
        }
        let found = |names: &[&str], from: u8| -> Vec<FoundEngine> {
            let one = |(n, name): (u8, &&str)| FoundEngine {
                name: name.to_string(),
                ws_url: String::new(),
                address: stranger.into(),
                aid: device(n + from).0,
                caps: CAP_DANTE_FOUND,
                addresses: vec![at(stranger)],
            };
            (0u8..).zip(names).map(one).collect()
        };
        core.made_by(who, |core| {
            let mut uids = Vec::new();
            for (n, name) in receivers.iter().enumerate() {
                let own = core.own_line_id().unwrap();
                let uid = core.add_block(now, now, name, 2, own).unwrap();
                for (channel, k) in [(1, n), (2, (n + 1) % 3)] {
                    let source = Carried {
                        stream: sources[k].into(),
                        from: channel,
                        sdp: Some(sdp(k)),
                    };
                    core.route_line(now, now, uid, channel, Some(source))
                        .unwrap();
                }
                uids.push(uid);
            }
            // A label is a person's text too.
            core.set_block_label(now, now, uids[0], 1, "Mallory")
                .unwrap();
            // Refused, each in its own words.
            let own = core.own_line_id().unwrap();
            core.add_block(now, now, receivers[0], 2, own).unwrap_err();
            core.line_source(sources[0], 1, Some(at(stranger)), 1)
                .unwrap_err();
            core.take_lines(now, now, "Mallory is no document")
                .unwrap_err();
            core.set_block_delay(now, now, uids[0], 10).unwrap();
            // Another unit has a receiver's name; then nobody has any.
            core.set_engines(now, found(&receivers, 40));
        });
        // Who listens is told that a stranger sends to the first line's address.
        let mut lines = std::collections::BTreeMap::new();
        while now < LOOK_FIRST_MS + 2 * GONE_MS {
            now += 1_000;
            if now == LOOK_FIRST_MS + GONE_MS / 2 {
                core.set_engines(now, Vec::new());
            }
            for act in core.take_send_actions() {
                if let SendAction::Listen { id, at, .. } = act {
                    lines.insert(id, at);
                }
            }
            for (n, id) in lines.keys().enumerate() {
                let heard = Heard {
                    from: at(stranger),
                    packets: 100,
                    ssrc: 77,
                    sequence: 1,
                    timestamp: 1,
                };
                let heard = LineHeard {
                    heard,
                    sounds: 1,
                    age: None,
                };
                let all = if n == 0 { &[heard][..] } else { &[] };
                core.line_heard(now, now, *id, all, 0);
            }
            core.tick(now, now);
        }
        assert_eq!(lines.len(), 3);
        for (id, l) in crate::summary::lines(&core) {
            first.line(id, l);
        }
        core.stopping(now, now);
        first.end(How::Stopped, "".into(), Duration::from_secs(10));
        drop(core);

        let planted: Vec<&str> = [
            &receivers[..],
            &sources,
            &[own, sender, stranger, "Quentin", "Mallory", "Xylophone"],
        ]
        .concat();
        let clean = |text: &str| {
            for word in planted.iter().chain(&["wanda", "Rack"]) {
                assert!(!stands_in(text, word), "{word}:\n{text}");
            }
            for word in ["33-44-55", "66-77-88", "c1fffe313233", "e5e5e5e5"] {
                assert!(!text.contains(word), "{word}:\n{text}");
            }
        };
        let whole = std::fs::read_to_string(names_of(&place)).unwrap();
        let file = std::fs::read_to_string(state.join(DANTE_FILE)).unwrap();
        for word in &planted {
            assert!((whole.clone() + &file).contains(word), "planted: {word}");
        }
        let report = |blank: &mut Blank| text(&place, "2027-01-15T08:00:00.000Z", blank);
        let told = report(&mut Blank::new(false, None));
        clean(&told);
        // What helps the search is there: which lines, how each stands and why.
        for kept in [
            "== Dante output blocks\nversion 2, rules 1, carried by name-",
            "name-1 (number 1), 2 channels, 10 ms, to 239.69.",
            // (Which number an address has depends on how many this computer has.)
            ", from addr-",
            "; labels: 1 name-7; channel 1: name-",
            "Dante output blocks: 0 of 3 are well",
            "Dante output block name-",
            "already sends to name-6's address",
            "E stream [0] alert: another device sends to a Dante output block's address: ",
            "W control [0] no Dante output block was added: a name like name-1 is taken",
        ] {
            assert!(told.contains(kept), "{kept}:\n{told}");
        }
        // Of the lines nothing is withheld whole but what a library said.
        let withheld = |l: &&str| l.contains("Dante") && l.contains("[text withheld");
        let withheld: Vec<&str> = told.lines().filter(withheld).collect();
        assert!(
            withheld.iter().all(|l| l.contains("was not taken: ")),
            "{withheld:#?}"
        );
        let shown = report(&mut Blank::new(true, None));
        assert!(receivers.iter().chain(&sources).all(|n| shown.contains(n)));

        // The file is damaged: the copy before it stands in, for the report and for the engine.
        let file = state.join(DANTE_FILE);
        std::fs::write(&file, format!("{} = {}", receivers[1], sources[0])).unwrap();
        let told = report(&mut Blank::new(false, None));
        clean(&told);
        assert!(
            told.contains("this is the copy before it:\nversion 2"),
            "{told}"
        );
        let second = log("two");
        let mut core = open(&second);
        core.tick(1_000, 1_000);
        second.end(How::Stopped, "".into(), Duration::from_secs(10));
        let told = report(&mut Blank::new(false, None));
        clean(&told);
        let kept = "E file [0] alert: the file of the Dante output blocks: ";
        assert!(told.contains(kept), "{told}");
        std::fs::remove_dir_all(&d).unwrap();
    }

    fn names_of(p: &Place) -> PathBuf {
        names(&p.log, &p.stem()).log
    }

    #[test]
    fn the_place_is_the_one_given_or_the_usual_one() {
        let r = |patch: Option<&str>, state: Option<&str>, log: Option<&str>| Report {
            patch: patch.map(PathBuf::from),
            state_dir: state.map(PathBuf::from),
            log_dir: log.map(PathBuf::from),
            names: false,
            out: None,
        };
        let at = |r: Report| {
            let none = Place {
                patch: "/no/patch.toml".into(),
                log: "/no".into(),
            };
            let (p, other) = place(&r, "/usual/patch.toml".into(), none);
            assert_eq!(other, None);
            (p.patch, p.log)
        };
        let is = |a: &str, b: &str| (PathBuf::from(a), PathBuf::from(b));
        assert_eq!(at(r(Some("/a/x.toml"), None, None)), is("/a/x.toml", "/a"));
        assert_eq!(
            at(r(None, Some("/s"), Some("/ram"))),
            is("/s/patch.toml", "/ram")
        );
        // Beside a file with no folder: this one, whose disk can be asked for its room.
        assert_eq!(at(r(Some("x.toml"), None, None)), is("x.toml", "."));
        #[cfg(unix)]
        assert!(free_mb(Path::new(".")).is_some());
    }

    #[test]
    fn the_other_engine_is_named_and_its_command_can_be_pasted() {
        let d = std::env::temp_dir().join(format!("anyway-place-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        let own = d.join("own/patch.toml");
        let unit = || Place {
            patch: d.join("Anna's unit/patch.toml"),
            log: d.join("run"),
        };
        std::fs::create_dir_all(own.parent().unwrap()).unwrap();
        std::fs::create_dir_all(unit().state()).unwrap();
        let none = Report {
            patch: None,
            state_dir: None,
            log_dir: None,
            names: true,
            out: Some("a b.txt".into()),
        };
        // With nothing of the person's own it is the unit's; with both, the other is named.
        assert_eq!(place(&none, own.clone(), unit()), (unit(), None));
        std::fs::write(&own, "").unwrap();
        let (first, other) = place(&none, own.clone(), unit());
        assert_eq!((&first.patch, other), (&own, Some(unit())));
        #[cfg(unix)]
        assert_eq!(
            unit().command(&none),
            format!(
                r"anyway-route report --names --patch '{d}/Anna'\''s unit/patch.toml' --log-dir {d}/run --out 'a b.txt'",
                d = d.display()
            )
        );
        std::fs::remove_dir_all(&d).unwrap();
    }
}

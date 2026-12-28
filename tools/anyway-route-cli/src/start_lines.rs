// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

//! What `run` says at its start.

use super::*;

/// The lines that say where the patch is, what the AES70 address is and what is stored; the
/// page's link by `host`'s `.local` name first, when it is known, then by address.
pub(super) fn describe_lines(
    core: &Shared,
    path: &std::path::Path,
    bound: Bound,
    host: Option<&str>,
) -> Vec<Line> {
    let mut lines = vec![
        entry!(Info, File, "patch file: {}", line::path(path)),
        // Said plainly at every start: nobody is asked who they are (secure control, which
        // Anyway Control 0.1.0-beta.8 brings, is not turned on here yet).
        entry!(
            Info, Control,
            "AES70: {} (control is open to everyone on this network: any controller that reaches the engine can change it)",
            bound.tcp
        ),
        entry!(Info, Engine, "source (AGPL-3.0-or-later): {}", SOURCE),
    ];
    if let Some(ws) = bound.core_web {
        lines.push(entry!(
            Info,
            Control,
            "AES70 over WebSocket: ws://{}/ (the device core's, for every controller)",
            ws
        ));
    }
    if let Some(web) = bound.web.filter(|_| !bound.page_here) {
        if web.ip().is_unspecified() {
            lines.push(entry!(
                Info,
                Control,
                "web: AES70 over WebSocket on port {} of every interface (no routing page here)",
                web.port()
            ));
        } else {
            lines.push(entry!(
                Info,
                Control,
                "web: AES70 over WebSocket at ws://{}/ (no routing page here)",
                web
            ));
        }
    }
    if let Some(web) = bound.web.filter(|_| bound.page_here) {
        let port = web.port();
        if let Some(host) = host {
            lines.push(entry!(
                Info,
                Control,
                "web: http://{}.local:{}/ (the routing page, by this computer's name)",
                line::name(host),
                port
            ));
        }
        if web.ip().is_unspecified() {
            lines.push(entry!(
                Info,
                Control,
                "web: on port {} of every interface (AES70 over WebSocket there too)",
                port
            ));
        } else {
            lines.push(entry!(
                Info,
                Control,
                "web: http://{}/ (the routing page by address; AES70 over WebSocket at ws://{}/)",
                web,
                web
            ));
        }
    }
    let core = lock(core);
    for s in &core.patch().subscriptions {
        let map: Vec<Line> = s
            .map
            .iter()
            .map(|m| entry!(Info, Stream, "{}:{}", m.channel, m.output))
            .collect();
        let map = match map.is_empty() {
            true => "no outputs".into(),
            false => entry!(Info, Stream, "channel:output {}", line::joined(&map, " ")),
        };
        lines.push(entry!(
            Info,
            Stream,
            "subscription [{}] \"{}\" \"{}\" {}{}",
            s.id,
            line::name(&s.label),
            line::name(&s.name),
            map,
            if s.enabled { "" } else { " (disabled)" }
        ));
    }
    for s in &core.patch().sends {
        lines.push(entry!(
            Info,
            Stream,
            "send [{}] \"{}\" inputs [{}] to {}:{}{}",
            s.id,
            line::name(&s.name),
            line::joined(&s.sources, ", "),
            s.group,
            s.port,
            if s.enabled { "" } else { " (disabled)" }
        ));
    }
    lines
}

/// What the program says at start: the device lines and `describe_lines` first, then the history
/// the core has made so far (what opening the patch and adopting the devices said). A patch that
/// could not be read is said at once, on stderr, before anything else.
pub(super) struct StartReport {
    pub(super) stderr: Vec<String>,
    pub(super) stdout: Vec<String>,
    /// The last history sequence number covered.
    pub(super) seen: u64,
}

pub(super) fn start_report(core: &Shared, described: Vec<Line>) -> StartReport {
    // The history's own are in the log already.
    if let Some(log) = journal::log() {
        described.iter().for_each(|l| log.start(l.clone()));
    }
    let events = lock(core).history().since(0);
    let mut report = StartReport {
        stderr: Vec::new(),
        stdout: described.into_iter().map(String::from).collect(),
        seen: 0,
    };
    for e in events {
        let line = format_line(e.unix_ms, e.subscription, &e.line);
        if e.subscription == 0 && e.line.starts_with(UNREADABLE) {
            report.stderr.push(line);
        } else {
            report.stdout.push(line);
        }
        report.seen = e.seq;
    }
    report
}

/// Why a device was not probed: a virtual card was asked for (the patch gives its outputs and
/// inputs), so none was opened at start.
pub(super) const NOT_PROBED: &str = "not opened at start";

/// What is said at start of the sound: the card in force, or the devices as probed. With a
/// card nothing is said of the devices, which are not opened; a device not probed because the
/// card asked for was refused (a pinned patch keeps the device) is opened as the engine starts.
pub(super) fn sound_lines<S, I: DescribedSource>(
    card: Option<CardKind>,
    (sound, device_line): (&Result<S, String>, Option<&Line>),
    input: &Result<I, String>,
    speakers: bool,
) -> Vec<Line> {
    if let Some(kind) = card {
        let mut more = "";
        if kind == CardKind::Virtual && OWN_OUTPUTS {
            more = if speakers {
                "; the speakers and this computer's other sound outputs are beside it in the matrix (--no-speakers: not)"
            } else {
                "; this computer's own sound outputs are not offered (--no-speakers)"
            };
        }
        return vec![entry!(Info, Sound, "sound card: {}{}", kind.words(), more)];
    }
    let mut lines = Vec::new();
    match (sound, device_line) {
        (Ok(_), Some(line)) => lines.push(line.clone()),
        (Err(e), _) if e == NOT_PROBED => lines.push("device: opened as the engine starts".into()),
        (Err(e), _) => lines.push(entry!(
            Error,
            Sound,
            "device: not available ({}); trying again",
            line::other(e)
        )),
        _ => {}
    }
    match input {
        Ok(source) => lines.push(entry!(
            Info,
            Sound,
            "input device: {}",
            line::sound_card(source.described())
        )),
        Err(e) if e == NOT_PROBED => lines.push("input device: opened as the engine starts".into()),
        Err(e) => lines.push(entry!(
            Warn,
            Sound,
            "input device: not available ({}); trying again",
            line::other(e)
        )),
    }
    lines
}

/// A sound input that says what it is (the device's description).
pub(super) trait DescribedSource {
    fn described(&self) -> String;
}

impl DescribedSource for InputProbe {
    fn described(&self) -> String {
        self.description.clone()
    }
}

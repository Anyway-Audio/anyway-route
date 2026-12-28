// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

//! Whose pages may use the page's listener: the origins let in, as devices come and go.

use super::*;

/// The host of an origin `--allow-page` took (`http://host[:port]`), as the device core's
/// listener allows a host: a name, an IPv4 literal, or an IPv6 literal in brackets.
pub(super) fn origin_host(origin: &str) -> Option<String> {
    let rest = origin.strip_prefix("http://").unwrap_or(origin);
    let rest = rest.split('/').next()?;
    let host = if rest.starts_with('[') {
        &rest[..=rest.find(']')?]
    } else {
        rest.split(':').next()?
    };
    (!host.is_empty()).then(|| host.to_ascii_lowercase())
}

/// The lines said at start for the --allow-page origins: one each, with a warning when its
/// host is not of the local network by the web listener's `Host` rule.
pub(super) fn allow_page_lines(allowed: &[String]) -> Vec<Line> {
    allowed
        .iter()
        .map(|o| {
            let o_marked = line::url(o);
            let line = entry!(
                Info,
                Control,
                "web: also letting in pages from {} (--allow-page)",
                o_marked
            );
            if dnssd::origin_host_is_local(o) {
                line
            } else {
                entry!(
                    Warn,
                    Control,
                    "{}; warning: its host is not on the local network, so a page served \
                     there (from the internet, say) can control this engine",
                    line
                )
            }
        })
        .collect()
}

/// The most origins of engine pages the web listener lets in: the known ones (`known_origins`,
/// three) and three forms (address, host, computer name) of each device the engine counts, so
/// that a page is not left out for want of room here.
pub(super) const ORIGIN_LIMIT: usize = 3 + 3 * anyway_route::core::network::MAX_ENGINES_COUNTED;

/// The origins let in whatever DNS-SD finds, first in the list: `anyway.local` on port 8080
/// while it is `held` (by this engine, or by an engine found that announces itself as its
/// holder: the page under that name, served by that engine, opens this engine by address), and
/// this engine's own page by address and by the computer's name, on the port `web` is bound to.
pub(super) fn known_origins(web: SocketAddr, host: Option<&str>, held: bool) -> Vec<String> {
    let mut known = Vec::new();
    if held {
        known.push(format!("http://{}:{}", claim::NAME, claim::PORT));
    }
    if !web.ip().is_unspecified() {
        known.push(format!("http://{web}"));
    }
    if let Some(host) = host {
        known.push(format!("http://{host}.local:{}", web.port()));
    }
    known
}

/// Sets the web listener's list of the pages let in: the known origins first, then those of the
/// engines found, in one `set_lossy`. Returns what is to be said: each origin left out, in
/// words (the list full, or not an origin), and each name skipped as not ASCII.
pub(super) fn set_origins(
    list: &OriginList,
    known: &[String],
    found: &dnssd::Origins,
) -> Vec<Line> {
    let refused = list.set_lossy(known.iter().chain(&found.list));
    let mut said = Vec::new();
    let full: Vec<&str> = refused
        .iter()
        .filter(|r| r.list_full())
        .map(|r| r.text())
        .collect();
    if !full.is_empty() {
        said.push(entry!(
            Warn,
            Control,
            "web: the list of engine pages let in is full ({}); left out: {}",
            list.limit().unwrap_or(0),
            line::joined(full.iter().map(|o| line::url(*o)), ", ")
        ));
    }
    for r in refused.iter().filter(|r| !r.list_full()) {
        said.push(entry!(
            Warn,
            Control,
            "web: not an origin of a page, left out: \"{}\"",
            line::url(r.text())
        ));
    }
    for name in &found.skipped {
        said.push(entry!(
            Warn,
            Control,
            "web: a name that is not ASCII is left out (no IDNA conversion): {}",
            line::name(name)
        ));
    }
    for origin in &found.refused {
        said.push(entry!(
            Warn,
            Control,
            "{}{}",
            OFF_NETWORK,
            line::url(origin)
        ));
    }
    said
}

/// How a page found off the local network is said (then the origin, and whose).
pub(super) const OFF_NETWORK: &str = "web: not on the local network, left out: ";

/// The web listener's list of the pages let in, kept from what it is built of: the port the
/// listener is bound to (set again when the server starts again), whether `anyway.local` is
/// held, and the origins DNS-SD found. Each change sets the list again (`set_origins`) and
/// returns what is to be said: a page off the local network once, the rest when it changes.
pub(super) struct Admit {
    pub(super) list: OriginList,
    pub(super) host: Option<String>,
    pub(super) web: Option<SocketAddr>,
    pub(super) held: bool,
    /// The origins given to --allow-page, after the known ones.
    pub(super) allowed: Vec<String>,
    pub(super) found: dnssd::Origins,
    pub(super) last: Vec<Line>,
    pub(super) said_off_network: BTreeSet<String>,
}

impl Admit {
    pub(super) fn new(list: OriginList, host: Option<String>, allowed: Vec<String>) -> Admit {
        Admit {
            list,
            host,
            allowed,
            web: None,
            held: false,
            found: dnssd::Origins::default(),
            last: Vec::new(),
            said_off_network: BTreeSet::new(),
        }
    }

    pub(super) fn set_web(&mut self, web: Option<SocketAddr>) -> Vec<Line> {
        self.web = web;
        self.update()
    }

    pub(super) fn set_anyway_local(&mut self, held: bool) -> Vec<Line> {
        self.held = held;
        self.update()
    }

    pub(super) fn set_found(&mut self, found: dnssd::Origins) -> Vec<Line> {
        self.found = found;
        self.update()
    }

    pub(super) fn update(&mut self) -> Vec<Line> {
        let mut known = self
            .web
            .map(|web| known_origins(web, self.host.as_deref(), self.held))
            .unwrap_or_default();
        known.extend(self.allowed.iter().cloned());
        let (off, rest): (Vec<Line>, Vec<Line>) = set_origins(&self.list, &known, &self.found)
            .into_iter()
            .partition(|l| l.starts_with(OFF_NETWORK));
        let mut said: Vec<Line> = off
            .into_iter()
            .filter(|l| self.said_off_network.insert(l.to_string()))
            .collect();
        if rest != self.last {
            said.splice(0..0, rest.iter().cloned());
            self.last = rest;
        }
        said
    }
}

pub(super) fn lock_admit(admit: &Mutex<Admit>) -> std::sync::MutexGuard<'_, Admit> {
    admit.lock().unwrap_or_else(|p| p.into_inner())
}

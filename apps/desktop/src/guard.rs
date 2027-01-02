// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

//! Where the window may go. An engine's page is somebody else's content: from it the window goes
//! nowhere but to that engine's own origin, and a link to anywhere else is for the browser.
//!
//! The app's own page asks for something by a link to [`DO`] on its own origin, with the token of
//! this visit to it, which no other page is given. There is no other way in: the app has no
//! command a page could call.
//!
//! From one engine's page to another's the way is over the app's own page, which says where it goes
//! and stands until the new page is there. While a page is being left it has no wish that counts.

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use tauri::Url;

/// The path of a request of the app's own page.
const DO: &str = "/do";

/// What a page's wish to go somewhere comes to.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Go {
    /// In this window.
    Here,
    /// Not a page: something the app's own page asks for.
    Do(Ask),
    /// Elsewhere: for the person's browser, if the core's rules let it (`links`).
    Out(Url),
    No,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Ask {
    /// It is loaded, and wants to be told what to show.
    Ready,
    Choose(String),
    Address(String),
    Forget(String),
    /// All that do not answer: the list the person was asked about, by its number.
    ForgetLost(u64),
    /// The clock page, or (false) the engines.
    Clocks(bool),
    /// The button of the line on alerts, or (false) its other one.
    Alerts(bool),
}

/// What stands in the window.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum At {
    /// The app's own page is on its way; whatever is still there has no say.
    Leaving,
    Own,
    Page,
}

pub struct Guard {
    /// The app's own page.
    own: Url,
    /// The engine's page the window is on, or goes to; None: the app's own.
    to: Option<Url>,
    at: At,
    token: String,
}

impl Guard {
    pub fn new(own: Url) -> Guard {
        Guard {
            own,
            to: None,
            at: At::Leaving,
            token: token(),
        }
    }

    /// The window is to show an engine's page, or (None, and for what is none) the app's own.
    /// Whether it is an engine's.
    pub fn aim(&mut self, page: Option<&str>) -> bool {
        self.to = page
            .and_then(engine_page)
            .filter(|u| !same_origin(u, &self.own));
        self.to.is_some()
    }

    /// The window goes to the app's own page: the address to load, with a new token.
    pub fn leave(&mut self) -> Url {
        self.at = At::Leaving;
        self.token = token();
        self.own_now()
    }

    /// The app's own page with the token as it is.
    pub fn own_now(&self) -> Url {
        let mut url = self.own.clone();
        url.set_fragment(Some(&self.token));
        url
    }

    /// The app's own page has said that it is there.
    pub fn own_is_there(&mut self) {
        self.at = At::Own;
    }

    /// The window shows `url` now.
    pub fn shows(&mut self, url: &Url) {
        if self.at == At::Own && self.is_page(url) {
            self.at = At::Page;
        }
    }

    pub fn on_own_page(&self) -> bool {
        self.at == At::Own
    }

    pub fn on_page(&self) -> bool {
        self.at == At::Page
    }

    /// The engine's page the window is on, or goes to.
    pub fn aimed(&self) -> Option<&Url> {
        self.to.as_ref()
    }

    /// The engine's page to load now, over the app's own.
    pub fn next(&self) -> Option<Url> {
        self.to.clone().filter(|_| self.at == At::Own)
    }

    /// The window shows what it is meant to.
    pub fn has_arrived(&self) -> bool {
        self.at == if self.to.is_some() { At::Page } else { At::Own }
    }

    /// Whether `url` is of the engine the window is on, or goes to.
    pub fn is_page(&self, url: &Url) -> bool {
        self.to.as_ref().is_some_and(|p| same_origin(url, p))
    }

    /// The name to offer, if the page shown may have the bytes at `from`, suggested as `name`,
    /// saved where the person says: its report's two files, and nothing else.
    pub fn may_save(&self, from: &Url, name: &str) -> Option<String> {
        let of = Url::parse(from.path()).ok()?;
        let own = self.at == At::Page && from.scheme() == "blob" && self.is_page(&of);
        own.then(|| report_name(name)).flatten()
    }

    /// What becomes of the shown page's wish to go to `to`.
    pub fn judge(&self, to: &Url) -> Go {
        if same_origin(to, &self.own) {
            return match self.at {
                At::Page => Go::No,
                _ if to.path() == DO => self.asked(to).map_or(Go::No, Go::Do),
                At::Leaving if to.path() == self.own.path() => Go::Here,
                _ => Go::No,
            };
        }
        match self.at {
            // Over the app's own page, which has no link away: the app's doing.
            At::Page | At::Own if self.is_page(to) => Go::Here,
            At::Page if matches!(to.scheme(), "http" | "https") => Go::Out(to.clone()),
            _ => Go::No,
        }
    }

    fn asked(&self, to: &Url) -> Option<Ask> {
        let one = |name: &str| {
            let mut all = to.query_pairs().filter(|(k, _)| k == name);
            all.next().map(|(_, v)| v.into_owned())
        };
        if one("token").as_deref() != Some(&self.token) {
            return None;
        }
        one("ready")
            .map(|_| Ask::Ready)
            .or_else(|| one("choose").map(Ask::Choose))
            .or_else(|| one("address").map(Ask::Address))
            .or_else(|| one("forget").map(Ask::Forget))
            .or_else(|| one("alerts").map(|v| Ask::Alerts(v == "yes")))
            .or_else(|| one("clocks").map(|v| Ask::Clocks(v == "yes")))
            .or_else(|| one("forget-lost")?.parse().ok().map(Ask::ForgetLost))
    }
}

/// `url` when it can be an engine's page: plain http, a host and a port, no user or password.
fn engine_page(url: &str) -> Option<Url> {
    let url = Url::parse(url).ok()?;
    let plain = url.scheme() == "http" && url.username().is_empty() && url.password().is_none();
    (plain && url.port_or_known_default() != Some(0) && url.has_host()).then_some(url)
}

/// The same scheme, host and port. Written out, since a scheme of the app's own (`tauri:`) has an
/// opaque origin, equal to none.
/// `name` if it is one of the report's (page/report.mjs), less the number the web engine adds
/// to a name that is taken.
fn report_name(name: &str) -> Option<String> {
    let name = name.strip_suffix(".txt")?;
    let numbered = name.strip_suffix(')').and_then(|n| n.rsplit_once(" ("));
    let name = match numbered {
        Some((name, n)) if !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()) => name,
        _ => name,
    };
    let rest = name.strip_prefix("anyway-route-report-")?;
    let time = rest.strip_suffix("-names-KEEP-PRIVATE").unwrap_or(rest);
    let whole = time.len() == 14 && time.bytes().all(|b| b.is_ascii_digit());
    whole.then(|| format!("{name}.txt"))
}

/// How often a page may have the save dialog up: one at a time, the report's two files in
/// [`SAVE_QUIET`], and none for that long after a "Cancel". A page that keeps asking would
/// otherwise keep the person from the app.
#[derive(Default)]
pub struct Saves {
    open: bool,
    /// When each of the last was asked.
    asked: Vec<Instant>,
    refused: Option<Instant>,
}

const SAVE_QUIET: Duration = Duration::from_secs(10);

impl Saves {
    /// Whether a dialog may open now; [`Saves::answered`] then says how it ended.
    pub fn ask(&mut self, now: Instant) -> bool {
        let recent = |t: &Instant| now.saturating_duration_since(*t) < SAVE_QUIET;
        self.asked.retain(recent);
        let may = !self.open && self.asked.len() < 2 && !self.refused.as_ref().is_some_and(recent);
        if may {
            self.open = true;
            self.asked.push(now);
        }
        may
    }

    pub fn answered(&mut self, now: Instant, saved: bool) {
        self.open = false;
        if !saved {
            self.refused = Some(now);
        }
    }
}

/// A download's file until the person says where it goes: in a new folder that only this user can
/// read, and removed with its folder when dropped.
pub struct Held(PathBuf);

const HELD: &str = "anyway-save-";

impl Held {
    pub fn new(root: &Path, name: &str) -> Option<Held> {
        let folder = root.join(format!("{HELD}{}", token()));
        let mut builder = std::fs::DirBuilder::new();
        #[cfg(unix)]
        std::os::unix::fs::DirBuilderExt::mode(&mut builder, 0o700);
        builder.create(&folder).ok()?;
        Some(Held(folder.join(name)))
    }

    pub fn file(&self) -> &Path {
        &self.0
    }

    /// Removes what an earlier run left in `root`: one that ended with its dialog up.
    pub fn sweep(root: &Path) {
        for entry in std::fs::read_dir(root).into_iter().flatten().flatten() {
            let ours = entry.file_name().to_string_lossy().starts_with(HELD);
            // Not what a link of that name leads to.
            if ours && entry.file_type().is_ok_and(|t| t.is_dir()) {
                let _ = std::fs::remove_dir_all(entry.path());
            }
        }
    }
}

impl Drop for Held {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
        let _ = self.0.parent().map(std::fs::remove_dir);
    }
}

fn same_origin(a: &Url, b: &Url) -> bool {
    a.scheme() == b.scheme()
        && a.host_str() == b.host_str()
        && a.port_or_known_default() == b.port_or_known_default()
}

/// 128 bits nobody can guess, as hex.
fn token() -> String {
    let mut bytes = [0u8; 16];
    getrandom::fill(&mut bytes).expect("the system's random numbers");
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    const OWN: [&str; 2] = [
        "tauri://localhost/index.html",
        "http://tauri.localhost/index.html",
    ];
    const PAGE: &str = "http://192.0.2.10:8080/";
    const NEXT: &str = "http://192.0.2.11:8080/";
    const OUT: &str = "https://example.com/";

    fn url(s: &str) -> Url {
        Url::parse(s).unwrap()
    }

    /// A window on the app's own page.
    fn guard(own: &str) -> Guard {
        let mut g = Guard::new(url(own));
        g.own_is_there();
        g
    }

    fn at_page(g: &mut Guard) {
        g.leave();
        g.own_is_there();
        assert!(g.aim(Some(PAGE)));
        g.shows(&url(PAGE));
        assert!(g.on_page() && g.has_arrived());
    }

    #[test]
    fn a_page_being_left_has_no_wish_that_counts() {
        for own in OWN {
            // To the app's own page, to another engine's, and to the same one's again.
            for to in [None, Some(NEXT), Some(PAGE)] {
                let mut g = guard(own);
                at_page(&mut g);
                g.aim(to);
                let own_page = g.leave();
                assert_eq!(g.judge(&own_page), Go::Here);
                for w in [PAGE, NEXT, OUT] {
                    assert_eq!(g.judge(&url(w)), Go::No, "{w}");
                    // It loads itself once more: that is not where the window was sent.
                    g.shows(&url(w));
                    assert!(!g.on_page() && !g.has_arrived());
                }
                assert_eq!(g.next(), None, "not before the app's own page is there");
            }
        }
    }

    #[test]
    fn from_engine_to_engine_over_the_apps_own_page() {
        for own in OWN {
            let mut g = guard(own);
            at_page(&mut g);
            assert!(g.aim(Some(NEXT)));
            g.leave();
            g.shows(&url(own));
            assert!(!g.on_own_page(), "it is there when it says so");
            g.own_is_there();
            assert_eq!(g.next(), Some(url(NEXT)));
            assert!(!g.has_arrived());
            assert_eq!(g.judge(&url(NEXT)), Go::Here);
            for w in [PAGE, OUT] {
                assert_eq!(g.judge(&url(w)), Go::No, "{w}");
            }
            g.shows(&url(PAGE));
            assert!(!g.on_page());
            g.shows(&url(NEXT));
            assert!(g.on_page() && g.has_arrived() && g.next().is_none());
        }
    }

    #[test]
    fn an_engines_page_stays_on_its_own_origin() {
        for own in OWN {
            let mut g = guard(own);
            at_page(&mut g);
            let same = "http://192.0.2.10:8080/?engine=ws%3A%2F%2F192.0.2.11%3A65001%2F#dev";
            assert_eq!(g.judge(&url(same)), Go::Here);
            for other in [
                "http://192.0.2.10/",
                "http://192.0.2.10:8081/",
                "https://192.0.2.10:8080/",
                NEXT,
                OUT,
            ] {
                let to = url(other);
                assert_eq!(g.judge(&to), Go::Out(to.clone()), "{other}");
            }
        }
    }

    #[test]
    fn only_the_reports_two_files_of_the_page_shown_are_saved() {
        const REPORT: &str = "anyway-route-report-20270101212000.txt";
        const LIST: &str = "anyway-route-report-20270101212000-names-KEEP-PRIVATE.txt";
        let blob = url("blob:http://192.0.2.10:8080/0f0f");
        for own in OWN {
            let mut g = guard(own);
            // Over the app's own page nothing is saved.
            assert_eq!(g.may_save(&blob, REPORT), None);
            at_page(&mut g);
            assert_eq!(g.may_save(&blob, REPORT).as_deref(), Some(REPORT));
            assert_eq!(g.may_save(&blob, LIST).as_deref(), Some(LIST));
            // The web engine numbers a name that the Downloads folder has already.
            let again = REPORT.replace(".txt", " (2).txt");
            assert_eq!(g.may_save(&blob, &again).as_deref(), Some(REPORT));
            for other in [
                "blob:http://192.0.2.11:8080/0f0f",
                "blob:https://192.0.2.10:8080/0f0f",
                "blob:null/0f0f",
                "http://192.0.2.10:8080/anyway-route-report-20270101212000.txt",
                "data:text/plain,x",
            ] {
                assert_eq!(g.may_save(&url(other), REPORT), None, "{other}");
            }
            for name in [
                "report.txt",
                "anyway-route-report-.txt",
                "anyway-route-report-2027.txt",
                "anyway-route-report-20270101212000.command",
                "anyway-route-report-20270101212000.txt.command",
                "anyway-route-report-2027010121200x.txt",
                "../anyway-route-report-20270101212000.txt",
            ] {
                assert_eq!(g.may_save(&blob, name), None, "{name}");
            }
        }
    }

    #[test]
    fn a_page_cannot_keep_the_save_dialog_up() {
        let at = Instant::now();
        let after = |s| at + Duration::from_secs(s);
        let mut saves = Saves::default();
        // One at a time.
        assert!(saves.ask(after(0)));
        assert!(!saves.ask(after(0)));
        // Two files saved, as the report has; no third at once.
        saves.answered(after(1), true);
        assert!(saves.ask(after(1)));
        saves.answered(after(2), true);
        assert!(!saves.ask(after(3)));
        assert!(saves.ask(after(11)));
        // After a "Cancel" nothing for a while, whatever the page asks.
        saves.answered(after(12), false);
        assert!(!saves.ask(after(13)) && !saves.ask(after(21)));
        assert!(saves.ask(after(23)));
    }

    #[test]
    fn a_held_download_leaves_nothing_behind() {
        let root = std::env::temp_dir().join(format!("anyway-held-test-{}", token()));
        std::fs::create_dir(&root).unwrap();
        // Dropped, as on every way out of a dialog.
        let one = Held::new(&root, "a.txt").unwrap();
        std::fs::write(one.file(), "x").unwrap();
        let folder = one.file().parent().unwrap().to_path_buf();
        drop(one);
        assert!(!folder.exists());
        // Left by a program that ended with its dialog up: gone at the next start.
        let left = Held::new(&root, "b.txt").unwrap();
        std::fs::write(left.file(), "x").unwrap();
        let folder = left.file().parent().unwrap().to_path_buf();
        std::mem::forget(left);
        std::fs::create_dir(root.join("another")).unwrap();
        Held::sweep(&root);
        assert!(!folder.exists() && root.join("another").exists());
        std::fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn nothing_but_a_web_page_goes_anywhere() {
        for own in OWN {
            let mut g = guard(own);
            for page in [false, true] {
                if page {
                    at_page(&mut g);
                }
                for s in [
                    "file:///etc/passwd",
                    "javascript:alert(1)",
                    "data:text/html,x",
                    "about:blank",
                    "about:srcdoc",
                    "blob:http://192.0.2.10:8080/1",
                    "mailto:a@example.com",
                    "ms-settings:x",
                    "ipc://localhost/x",
                    "asset://localhost/etc/passwd",
                ] {
                    assert_eq!(g.judge(&url(s)), Go::No, "{s}");
                }
            }
        }
    }

    #[test]
    fn an_engines_page_never_reaches_the_apps_own() {
        for own in OWN {
            let mut g = guard(own);
            at_page(&mut g);
            let token = g.token.clone();
            for path in ["index.html", "do?choose=x", "do?token=T&choose=x", ""] {
                let to = url(own).join(&path.replace('T', &token)).unwrap();
                assert_eq!(g.judge(&to), Go::No, "{to}");
            }
        }
    }

    #[test]
    fn the_apps_own_page_asks_with_the_token_of_this_visit() {
        for own in OWN {
            let mut g = guard(own);
            let first = g.leave().fragment().unwrap().to_string();
            let ask = |t: &str, rest: &str| url(own).join(&format!("do?token={t}&{rest}")).unwrap();
            let chosen = Go::Do(Ask::Choose("a1".into()));
            assert_eq!(g.judge(&ask(&first, "ready=")), Go::Do(Ask::Ready));
            g.own_is_there();
            assert_eq!(g.judge(&ask(&first, "choose=a1")), chosen);
            // An engine's page is on its way: the person may still choose another.
            g.aim(Some(PAGE));
            assert_eq!(g.judge(&ask(&first, "choose=a1")), chosen);
            assert_eq!(
                g.judge(&ask(&first, "address=192.0.2.9%3A65000")),
                Go::Do(Ask::Address("192.0.2.9:65000".into()))
            );
            assert_eq!(
                g.judge(&ask(&first, "forget=a1")),
                Go::Do(Ask::Forget("a1".into()))
            );
            assert_eq!(
                g.judge(&ask(&first, "forget-lost=3")),
                Go::Do(Ask::ForgetLost(3))
            );
            assert_eq!(g.judge(&ask(&first, "forget-lost=x")), Go::No);
            for (said, yes) in [("alerts=yes", true), ("alerts=no", false)] {
                assert_eq!(g.judge(&ask(&first, said)), Go::Do(Ask::Alerts(yes)));
            }
            assert_eq!(g.judge(&ask("", "choose=a1")), Go::No);
            assert_eq!(g.judge(&ask(&first, "else=a1")), Go::No);
            assert_eq!(g.judge(&url(own).join("do?choose=a1").unwrap()), Go::No);
            // Back from an engine's page: the old token is worth nothing.
            at_page(&mut g);
            let second = g.leave().fragment().unwrap().to_string();
            assert_ne!(first, second);
            assert_eq!(g.judge(&ask(&first, "choose=a1")), Go::No);
            assert_eq!(g.judge(&ask(&second, "choose=a1")), chosen);
        }
    }

    #[test]
    fn only_plain_http_is_taken_for_an_engines_page() {
        let mut g = guard(OWN[1]);
        for s in [
            "https://192.0.2.10/",
            "tauri://localhost/index.html",
            "http://tauri.localhost/",
            "http://user@192.0.2.10:8080/",
            "file:///x",
            "",
            "192.0.2.10:8080",
        ] {
            assert!(!g.aim(Some(s)), "{s}");
            assert_eq!(g.next(), None);
        }
        assert!(g.aim(Some("http://[2001:db8::1]:8080/")));
        assert!(g.is_page(&url("http://[2001:db8::1]:8080/x")));
        assert!(!g.is_page(&url(OWN[1])));
    }
}

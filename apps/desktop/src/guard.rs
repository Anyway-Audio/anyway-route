// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

//! Where the window may go. An engine's page is somebody else's content: from it the window goes
//! nowhere but to that engine's own origin, and a link to anywhere else is for the browser.
//!
//! The app's own page asks for something by a link to [`DO`] on its own origin, with the token of
//! this visit to it, which no other page is given. There is no other way in: the app has no
//! command a page could call.
//!
//! While the window is on its way from one page to the next, the one it leaves has no wish that
//! counts.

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
    /// In the person's browser.
    Browser(Url),
    No,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Ask {
    /// It is loaded, and wants to be told what to show.
    Ready,
    Choose(String),
    Address(String),
    Forget(String),
    /// All that do not answer: as many as the person was asked about.
    ForgetLost(usize),
}

pub struct Guard {
    /// The app's own page.
    own: Url,
    /// The engine's page the window is on; None: the app's own.
    page: Option<Url>,
    /// The window is there: the page it left is gone.
    arrived: bool,
    token: String,
}

impl Guard {
    pub fn new(own: Url) -> Guard {
        Guard {
            own,
            page: None,
            arrived: false,
            token: token(),
        }
    }

    pub fn on_own_page(&self) -> bool {
        self.page.is_none()
    }

    /// The window goes to the app's own page: the address to load, with a new token.
    pub fn go_own(&mut self) -> Url {
        self.page = None;
        self.arrived = false;
        self.token = token();
        self.own_now()
    }

    /// The app's own page with the token as it is.
    pub fn own_now(&self) -> Url {
        let mut url = self.own.clone();
        url.set_fragment(Some(&self.token));
        url
    }

    /// The window goes to an engine's page. None, and nothing changes, when `url` is not one.
    pub fn go_page(&mut self, url: &str) -> Option<Url> {
        let url = engine_page(url).filter(|u| !same_origin(u, &self.own))?;
        self.page = Some(url.clone());
        self.arrived = false;
        Some(url)
    }

    /// Where the window is meant to be.
    pub fn now(&self) -> Url {
        self.page.clone().unwrap_or_else(|| self.own_now())
    }

    /// The window shows `url` now. Whether that is where it was sent.
    pub fn shows(&mut self, url: &Url) -> bool {
        let here = self.is_here(url);
        self.arrived |= here;
        here
    }

    pub fn has_arrived(&self) -> bool {
        self.arrived
    }

    /// Whether `url` is where the window is meant to be.
    pub fn is_here(&self, url: &Url) -> bool {
        same_origin(url, self.page.as_ref().unwrap_or(&self.own))
    }

    /// What becomes of the shown page's wish to go to `to`.
    pub fn judge(&self, to: &Url) -> Go {
        if same_origin(to, &self.own) {
            return match &self.page {
                Some(_) => Go::No,
                None if to.path() == DO => self.asked(to).map_or(Go::No, Go::Do),
                None if to.path() == self.own.path() => Go::Here,
                None => Go::No,
            };
        }
        if self.page.as_ref().is_some_and(|p| same_origin(to, p)) {
            return Go::Here;
        }
        match to.scheme() {
            // The app's own page has no link away: what asks is the page just left, still late.
            _ if !self.arrived || self.on_own_page() => Go::No,
            "http" | "https" if to.has_host() => Go::Browser(to.clone()),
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

    fn url(s: &str) -> Url {
        Url::parse(s).unwrap()
    }

    fn guard(own: &str) -> Guard {
        Guard::new(url(own))
    }

    fn at_page(g: &mut Guard) {
        g.go_page(PAGE).unwrap();
        assert!(g.shows(&url(PAGE)));
    }

    #[test]
    fn a_page_being_left_has_no_wish_that_counts() {
        for own in OWN {
            let mut g = guard(own);
            at_page(&mut g);
            let to = g.go_own();
            let wishes = [PAGE, "https://example.com/", "http://192.0.2.11:8080/"];
            assert_eq!(g.judge(&to), Go::Here);
            for w in wishes {
                assert_eq!(g.judge(&url(w)), Go::No, "{w}");
            }
            // It loads itself once more: that is not where the window was sent.
            assert!(!g.shows(&url(PAGE)) && !g.has_arrived());
            assert!(g.shows(&to) && g.has_arrived());
            for w in wishes {
                assert_eq!(g.judge(&url(w)), Go::No, "late: {w}");
            }
            // From one engine's page to another's.
            at_page(&mut g);
            let next = g.go_page("http://192.0.2.11:8080/").unwrap();
            assert_eq!(g.judge(&next), Go::Here);
            assert_eq!(g.judge(&url(PAGE)), Go::No);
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
                "http://192.0.2.11:8080/",
                "https://example.com/",
                "http://192.0.2.10:8080@example.com/",
            ] {
                let to = url(other);
                assert_eq!(g.judge(&to), Go::Browser(to.clone()), "{other}");
            }
        }
    }

    #[test]
    fn nothing_but_a_web_page_goes_anywhere() {
        for own in OWN {
            let mut g = guard(own);
            for page in [false, true] {
                g.shows(&url(own));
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
            let token = g.own_now().fragment().unwrap().to_string();
            at_page(&mut g);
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
            let first = g.go_own().fragment().unwrap().to_string();
            assert!(g.shows(&url(own)));
            let ask = |t: &str, rest: &str| url(own).join(&format!("do?token={t}&{rest}")).unwrap();
            let chosen = Go::Do(Ask::Choose("a1".into()));
            assert_eq!(g.judge(&ask(&first, "ready=")), Go::Do(Ask::Ready));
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
            assert_eq!(g.judge(&ask("", "choose=a1")), Go::No);
            assert_eq!(g.judge(&ask(&first, "else=a1")), Go::No);
            assert_eq!(g.judge(&url(own).join("do?choose=a1").unwrap()), Go::No);
            // Back from an engine's page: the old token is worth nothing.
            at_page(&mut g);
            let second = g.go_own().fragment().unwrap().to_string();
            assert!(g.shows(&url(own)));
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
            assert_eq!(g.go_page(s), None, "{s}");
            assert!(g.on_own_page());
        }
        assert!(g.go_page("http://[2001:db8::1]:8080/").is_some());
        assert!(g.is_here(&url("http://[2001:db8::1]:8080/x")));
        assert!(!g.is_here(&url(OWN[1])));
    }
}

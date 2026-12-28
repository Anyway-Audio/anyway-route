// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

//! The app core as the shell sees it. Finding and choosing engines, what is lost and since when,
//! what to notify and every word of it are the core's (crates/anyway-route-app), one for the phone
//! and the desktops; the shell draws them. A trait, so that the shell's tests can say what the
//! core says (src/fake.rs).

#[cfg_attr(not(any(test, feature = "fake-core")), allow(unused_imports))]
pub use anyway_route_app::desktop::ClockPage;
pub use anyway_route_app::desktop::{Config, Engine, Notice, Shown, View};
pub use anyway_route_app::{alerts, links, page_life, words};

/// Told by the core that [`Core::shown`] or [`Core::notices`] has something new.
pub type Changed = std::sync::Arc<dyn Fn() + Send + Sync>;

/// The calls of [`App`](anyway_route_app::desktop::App), whose documentation says what each does.
pub trait Core: Send + Sync {
    fn shown(&self) -> Shown;
    fn choose(&self, id: &str);
    fn choose_address(&self, address: &str) -> Result<(), String>;
    fn forget(&self, id: &str);
    fn forget_lost(&self, ids: &[String]);
    fn show_clocks(&self, show: bool);
    fn notices(&self) -> Vec<Notice>;
}

impl Core for anyway_route_app::desktop::App {
    fn shown(&self) -> Shown {
        self.shown()
    }

    fn choose(&self, id: &str) {
        self.choose(id);
    }

    fn choose_address(&self, address: &str) -> Result<(), String> {
        self.choose_address(address)
    }

    fn forget(&self, id: &str) {
        self.forget(id);
    }

    fn forget_lost(&self, ids: &[String]) {
        self.forget_lost(ids);
    }

    fn show_clocks(&self, show: bool) {
        self.show_clocks(show);
    }

    fn notices(&self) -> Vec<Notice> {
        self.notices()
    }
}

/// Nothing said yet.
pub fn nothing() -> Shown {
    Shown {
        title: String::new(),
        summary: String::new(),
        problem: false,
        engines: Vec::new(),
        view: View::Say {
            heading: String::new(),
            lines: Vec::new(),
            offer: None,
        },
        gap: None,
        answered: None,
        trouble: None,
        brief: None,
        clocks: None,
    }
}

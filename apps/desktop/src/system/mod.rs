// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

//! What each system's web engine has to be told itself, because Tauri does not: that a page has no
//! way of its own into this program, cannot close the window or fill the screen with dialogs, and
//! that its end is noticed. And the one question the app puts in a dialog of the system's.
//!
//! Tauri gives every page a way to post texts to the program (`window.ipc`, and requests to
//! `ipc://`), refuses what is in them, and has read all of it by then: a page could fill the
//! memory of a computer that plays sound. Nothing here needs it, so it is taken away.

#[cfg(target_os = "linux")]
mod linux;
#[cfg(target_os = "linux")]
pub use linux::*;
#[cfg(target_os = "macos")]
mod macos;
#[cfg(target_os = "macos")]
pub use macos::*;
#[cfg(target_os = "macos")]
pub mod notices;
#[cfg(windows)]
mod windows;
#[cfg(windows)]
pub use windows::*;

/// What a web engine tells the shell (`shell::told`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Told {
    /// Its rules hold: an engine's page may be loaded.
    Ruled,
    /// It did not take them: no engine's page is.
    Unruled,
    /// This address did not open.
    Failed(tauri::Url),
    /// The process that draws the page has ended, or hangs: what stands in the window is a
    /// picture.
    Ended,
    /// That process has ended because the app ended it ([`end_page`]), and may have taken the page
    /// on its way with it.
    #[cfg_attr(target_os = "linux", allow(dead_code))]
    Left,
    /// The page asks for addresses longer than [`ENDLESS`].
    #[cfg_attr(target_os = "linux", allow(dead_code))]
    Floods,
    /// The window's web view is gone altogether: only a new window has one.
    #[cfg_attr(not(windows), allow(dead_code))]
    Gone,
}

/// When the app last ended a page's process itself, until the web engine has said so.
#[cfg(not(target_os = "linux"))]
static BY_US: std::sync::Mutex<Option<std::time::Instant>> = std::sync::Mutex::new(None);

/// What the end of a page's process is to the shell, on being told of it.
#[cfg(not(target_os = "linux"))]
fn an_end() -> Told {
    let ours = BY_US.lock().ok().and_then(|mut t| t.take());
    match ours {
        Some(t) if t.elapsed().as_secs() < 3 => Told::Left,
        _ => Told::Ended,
    }
}

/// The longest address a page may ask for, in bytes. Each is read here, in the program's memory; no
/// page has a longer one but to fill it, and is ended.
const ENDLESS: usize = 1 << 16;

/// WebKit's content rules: no request to the program's own addresses but by its own page. They are
/// kept in the web process, so that nothing of a request reaches this one.
#[cfg(not(windows))]
const RULES: &str = r#"[
  {"trigger": {"url-filter": "^ipc:"}, "action": {"type": "block"}},
  {"trigger": {"url-filter": "^tauri:", "unless-top-url": ["^tauri:"]}, "action": {"type": "block"}}
]"#;

/// A question to the person: its words, and the answers yes and no.
pub struct Question {
    pub ask: String,
    pub about: String,
    #[cfg_attr(windows, allow(dead_code))]
    pub yes: &'static str,
    #[cfg_attr(windows, allow(dead_code))]
    pub no: &'static str,
}

/// Whoever waits for an answer gets one, once, whatever becomes of the dialog.
struct Answer(Option<Box<dyn FnOnce(bool) + Send>>);

impl Answer {
    fn give(&mut self, yes: bool) {
        if let Some(to) = self.0.take() {
            to(yes);
        }
    }
}

impl Drop for Answer {
    fn drop(&mut self) {
        self.give(false);
    }
}

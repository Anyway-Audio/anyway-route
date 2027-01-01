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

pub use crate::core::links::Question;

/// Asks where to save a file offered as `name`, and gives `answer` the place; None: not at all.
/// Returns at once. To be called on the main thread.
#[cfg(not(target_os = "linux"))]
pub fn save_as(
    window: &tauri::WebviewWindow,
    folder: Option<&std::path::Path>,
    name: &str,
    answer: impl FnOnce(Option<std::path::PathBuf>) + Send + 'static,
) {
    let mut dialog = rfd::AsyncFileDialog::new()
        .set_parent(window)
        .set_file_name(name);
    if let Some(folder) = folder {
        dialog = dialog.set_directory(folder);
    }
    // The dialog is up from here on; the rest only waits for it.
    let picked = dialog.save_file();
    tauri::async_runtime::spawn(async move {
        answer(picked.await.map(|f| f.path().to_path_buf()));
    });
}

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
    /// The page asks for addresses longer than [`ENDLESS`], or its process has taken more memory
    /// than [`heavy`].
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

/// The most memory the process that draws a page may take, in bytes: a page that grows without end
/// would push an engine on the same computer out of memory. This, or half of the computer's.
///
/// A real page's took (WebKitGTK, scrolled, a hundred devices coming and going): 0.4 GB of 50 devices
/// and 2 engines, 0.85 of 1,000 and 10, 1.2 of 200 and 64, and 1.6 of 1,000 and 64.
const HEAVY: u64 = 3 << 30;

/// [`HEAVY`] on this computer.
fn heavy() -> u64 {
    static LIMIT: std::sync::LazyLock<u64> = std::sync::LazyLock::new(|| {
        // tests/hostile.mjs, so as not to fill a computer each time.
        #[cfg(feature = "fake-core")]
        if let Some(mb) = std::env::var("ANYWAY_FAKE_HEAVY")
            .ok()
            .and_then(|v| v.parse::<u64>().ok())
        {
            return mb << 20;
        }
        match memory() {
            0 => HEAVY,
            all => HEAVY.min(all / 2),
        }
    });
    *LIMIT
}

/// WebKit's content rules: no request to the program's own addresses but by its own page. They are
/// kept in the web process, so that nothing of a request reaches this one.
#[cfg(not(windows))]
const RULES: &str = r#"[
  {"trigger": {"url-filter": "^ipc:"}, "action": {"type": "block"}},
  {"trigger": {"url-filter": "^tauri:", "unless-top-url": ["^tauri:"]}, "action": {"type": "block"}}
]"#;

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

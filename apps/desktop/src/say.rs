// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

//! Words of the window itself which the apps' one core does not have yet (its words:
//! crates/anyway-route-app/src/words.rs), kept together until it does; and `note!`.

/// While the core reads its folder, which waits for another copy of the app that is ending, and for
/// a disk.
pub const STARTING: &str = "Starting";
pub const STARTING_WAITS: &str = "Reading what the app keeps on this computer.";
/// Under why it did not.
pub const STARTING_AGAIN: &str = "No engine is watched. It is tried again by itself.";

/// Over the app's own page while an engine's page is on its way.
pub fn opening(who: &str) -> String {
    format!("Opening {who}")
}

/// The web engine's process that drew the page has ended.
pub const ENDED: &str = "This engine's page stopped";
pub const ENDED_AGAIN: &str = "It is loaded again.";
pub const ENDED_OFTEN: &str = "It stopped several times, and is not loaded again by itself.";
pub const OPEN_AGAIN: &str = "Open it again";
/// The same of the app's own page, which can no longer say it itself.
pub const WINDOW_ENDED: &str = "the window stopped, and is tried again in a minute";

/// The web engine did not take the rules that keep a page in its place.
pub const UNRULED: &str = "Engines' pages are not shown";
pub const UNRULED_WHY: &str = "The web engine could not store its rules on this computer, and without them a page could disturb it. Is the disk full? The menu Engine opens the page in the browser.";

/// In the title while a page just loaded does not answer yet.
pub const BUSY: &str = "the page is still busy loading";

pub const NOTICES_FAIL: &str = if cfg!(target_os = "macos") {
    "Alerts are not allowed: System Settings, Notifications, Anyway"
} else {
    "Notifications do not show on this computer"
};

/// At the first start on macOS, before the system's own question.
#[cfg(target_os = "macos")]
pub const ALERTS_WHY: &str = "macOS asks next whether Anyway may notify you: allow it, to be told when an engine is lost while Anyway runs.";
#[cfg(target_os = "macos")]
pub const GO_ON: &str = "Continue";

/// Before an address goes from an engine's page to the browser: the question, what the address
/// under it is, and the two answers.
pub fn out(host: &str) -> String {
    format!("Open {host} in the browser?")
}
pub const OUT_WHY: &str = "The engine's page asks for this address:";
pub const OUT_YES: &str = "Open";
pub const OUT_NO: &str = "Do not open";

/// Says something to whoever reads the program's output. `eprintln!` ends the program when that
/// cannot be written (a full disk, a closed pipe).
#[macro_export]
macro_rules! note {
    ($($words:tt)*) => {{
        use std::io::Write as _;
        let _ = writeln!(std::io::stderr(), $($words)*);
    }};
}

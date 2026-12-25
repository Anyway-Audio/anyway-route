// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

//! The few words the apps' one core does not have yet (its words:
//! crates/anyway-route-app/src/words.rs), for what the shell does since; and `note!`.

/// Of an engine's page that stopped again and again: it stands still, with a button.
pub const ENDED_OFTEN: &str = "It stopped several times, and is not loaded again by itself.";
pub const OPEN_AGAIN: &str = "Open it again";

/// The web engine did not take the rules that keep a page in its place.
pub const UNRULED: &str = "Engines' pages are not shown";
pub const UNRULED_WHY: &str = "The web engine could not store its rules on this computer, and without them a page could disturb it. Is the disk full? The menu Engine opens the page in the browser.";

/// While a page just loaded does not answer yet.
pub const BUSY: &str = "the page is still busy loading";

/// Says something to whoever reads the program's output. `eprintln!` ends the program when that
/// cannot be written (a full disk, a closed pipe).
#[macro_export]
macro_rules! note {
    ($($words:tt)*) => {{
        use std::io::Write as _;
        let _ = writeln!(std::io::stderr(), $($words)*);
    }};
}

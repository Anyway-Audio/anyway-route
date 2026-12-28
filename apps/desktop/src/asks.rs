// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

//! The system that has the person asked before an app may notify: macOS. In a test build on another
//! system, a made-up one: `ANYWAY_FAKE_ALERTS` names a file that says what its settings say ("open",
//! "allowed", "off") and what comes of asking ("yes", "no", "error"). When it is asked, and what is
//! said of it, is the core's (`alerts`).

use tauri::AppHandle;

use crate::core::words::System;

#[cfg(target_os = "macos")]
mod real {
    use super::*;
    use crate::{note, system::notices};

    pub use notices::{look, request};

    pub fn here() -> System {
        System::HERE
    }

    /// Opens the system's settings at the app's notifications.
    pub fn settings(app: &AppHandle) {
        let id = &app.config().identifier;
        let to =
            format!("x-apple.systempreferences:com.apple.Notifications-Settings.extension?id={id}");
        std::thread::spawn(move || {
            if let Err(e) = open::that_detached(to) {
                note!("the system's settings did not open: {e}");
            }
        });
    }
}
#[cfg(target_os = "macos")]
pub use real::*;

#[cfg(all(not(target_os = "macos"), feature = "fake-core"))]
#[allow(clippy::print_stdout)]
mod fake {
    use super::*;
    use crate::core::alerts::{Answer, Says};
    use crate::shell;

    fn says() -> Option<(String, String)> {
        let text = std::fs::read_to_string(std::env::var_os("ANYWAY_FAKE_ALERTS")?).ok()?;
        let (settings, answer) = text.trim().split_once(' ')?;
        Some((settings.into(), answer.into()))
    }

    pub fn here() -> System {
        says().map_or(System::HERE, |_| System::Mac)
    }

    pub fn look(app: &AppHandle) {
        let Some((settings, _)) = says() else { return };
        let says = match settings.as_str() {
            "allowed" => Says::Allowed,
            "off" => Says::Off,
            _ => Says::Open,
        };
        shell::alerts(app, |a| a.system_says(says));
    }

    pub fn request(app: &AppHandle) {
        println!("fake system: asked");
        let answer = match says().map(|(_, a)| a).as_deref() {
            Some("yes") => Answer::Yes,
            Some("no") => Answer::No,
            _ => Answer::Error,
        };
        shell::alerts(app, |a| a.answered(answer));
    }

    pub fn settings(_app: &AppHandle) {
        println!("fake system: settings");
    }
}
#[cfg(all(not(target_os = "macos"), feature = "fake-core"))]
pub use fake::*;

#[cfg(not(any(target_os = "macos", feature = "fake-core")))]
mod none {
    use super::*;

    pub fn here() -> System {
        System::HERE
    }

    pub fn look(_app: &AppHandle) {}

    pub fn request(_app: &AppHandle) {}

    pub fn settings(_app: &AppHandle) {}
}
#[cfg(not(any(target_os = "macos", feature = "fake-core")))]
pub use none::*;

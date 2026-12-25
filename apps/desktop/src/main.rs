// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

//! The Anyway desktop app: a window on an engine's page, a tray icon and notifications. A program of
//! its own beside the engine: closing, killing or updating it never touches audio.

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod core;
#[cfg(feature = "fake-core")]
mod fake;
mod guard;
mod menus;
mod notify;
mod options;
mod place;
mod shell;
mod tray_there;

/// Said in the window's title of a build whose core only reads a file.
pub const TRIAL: &str = if cfg!(feature = "fake-core") {
    "TEST BUILD, nothing is watched"
} else {
    ""
};

fn main() {
    let options = match options::Options::read(std::env::args().skip(1)) {
        Ok(options) => options,
        Err(say) => {
            println!("{say}");
            return;
        }
    };
    if options.simple_drawing {
        options::simple_drawing();
    }
    #[cfg(feature = "fake-core")]
    let start: shell::Start =
        |config, changed| Ok(Box::new(fake::Fake::start(config.engine, changed)));
    #[cfg(not(feature = "fake-core"))]
    let start: shell::Start = |config, changed| {
        let app = anyway_route_app::desktop::App::start(config, changed)?;
        Ok(Box::new(app))
    };
    if let Err(e) = shell::run(options, start) {
        eprintln!("anyway-desktop: {e}");
        std::process::exit(1);
    }
}

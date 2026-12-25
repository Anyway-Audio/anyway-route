// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

// A stand-in for anyway-desktop.exe, until the real app (apps/desktop) is there: the installer
// takes any program of that name. It opens no window; with no argument it waits, as a window
// would. Built by run-tests.ps1 with `rustc`; never shipped.

fn main() {
    let version = option_env!("STUB_VERSION").unwrap_or("0.0.0");
    if std::env::args().nth(1).as_deref() == Some("--version") {
        println!("anyway-desktop {version}");
        return;
    }
    loop {
        std::thread::sleep(std::time::Duration::from_secs(3600));
    }
}

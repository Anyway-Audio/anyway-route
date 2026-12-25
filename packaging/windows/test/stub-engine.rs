// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

// A stand-in for anyway-route.exe, for the installer tests (run-tests.ps1). It makes no sound
// and opens no network port: `run` prints the line the Start-menu link looks for and waits.
// Built by run-tests.ps1 with `rustc`; never shipped.

fn main() {
    let version = option_env!("STUB_VERSION").unwrap_or("0.0.0");
    match std::env::args().nth(1).as_deref() {
        Some("--version") => println!("anyway-route {version}"),
        Some("run") => {
            println!("web: http://127.0.0.1:18080/ (the routing page by address, stand-in)");
            loop {
                std::thread::sleep(std::time::Duration::from_secs(3600));
            }
        }
        _ => {
            eprintln!("stand-in engine: use --version or run");
            std::process::exit(2);
        }
    }
}

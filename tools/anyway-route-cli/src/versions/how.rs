// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

//! What a person types on this computer to update it: the package's update, then the start of the
//! engine again, as it was installed and is run.

use std::path::Path;

const INSTALL_LINE: &str =
    "curl -fsSL https://raw.githubusercontent.com/Anyway-Audio/anyway-route/main/scripts/install.sh | sh";

/// Empty where it is an installer a person opens (Windows, the Mac's package), or not known.
pub fn to_update() -> String {
    let program = std::env::current_exe().unwrap_or_default();
    let group = std::fs::read_to_string("/proc/self/cgroup").unwrap_or_default();
    line(&program, Path::new("/"), &group)
}

/// For the program at `program` on the system at `root`, in the control group `group`.
pub(super) fn line(program: &Path, root: &Path, group: &str) -> String {
    let has = |path: &str| root.join(path).exists();
    let program = program.to_string_lossy();
    if program.contains("/Cellar/") || program.contains("/homebrew/") {
        return "brew upgrade anyway-route && brew services restart anyway-route".into();
    }
    let desktop = has("usr/lib/anyway-route/package.anyway-route-desktop");
    let package = if desktop {
        "anyway-route-desktop"
    } else {
        "anyway-route"
    };
    let update = if program.ends_with("/.local/bin/anyway-route") {
        INSTALL_LINE.to_string()
    } else if program != "/usr/bin/anyway-route" {
        return String::new();
    } else if has(&format!("var/lib/dpkg/info/{package}.list")) {
        format!("sudo apt update && sudo apt install --only-upgrade {package}")
    } else if has("usr/bin/pacman") {
        "sudo pacman -Syu".to_string()
    } else if has("usr/bin/dnf") {
        format!("sudo dnf upgrade {package}")
    } else {
        return String::new();
    };
    // `0::/system.slice/anyway-route.service`, or below the user's own manager, `user@...`.
    let ours = group.contains("/anyway-route.service");
    let again = match (ours, group.contains("/user@")) {
        (true, true) => " && systemctl --user restart anyway-route",
        (true, false) => " && sudo systemctl restart anyway-route",
        _ => "",
    };
    update + again
}

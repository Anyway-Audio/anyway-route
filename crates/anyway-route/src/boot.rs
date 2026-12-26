// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

//! Which start of the computer this is: whether only the engine started again, or all of it.

/// The system's ID of this start of the computer, another after each restart of it. None where
/// the system doesn't say.
pub fn id() -> Option<String> {
    let id = read()?;
    let id = id.trim();
    (!id.is_empty() && id.len() <= 128).then(|| id.to_string())
}

#[cfg(target_os = "linux")]
fn read() -> Option<String> {
    std::fs::read_to_string("/proc/sys/kernel/random/boot_id").ok()
}

#[cfg(target_os = "macos")]
fn read() -> Option<String> {
    let mut ask = std::process::Command::new("/usr/sbin/sysctl");
    let out = ask.args(["-n", "kern.bootsessionuuid"]).output().ok()?;
    let id = out.status.success().then_some(out.stdout)?;
    String::from_utf8(id).ok()
}

/// Windows counts its starts in the registry. (One after "shut down" with fast startup on is not
/// counted: the Speakers are then as after a start of the engine alone.)
#[cfg(windows)]
fn read() -> Option<String> {
    use std::os::windows::process::CommandExt;
    const NO_WINDOW: u32 = 0x0800_0000;
    const KEY: &str = r"HKLM\SYSTEM\CurrentControlSet\Control\Session Manager\Memory Management\PrefetchParameters";
    let mut ask = std::process::Command::new("reg");
    ask.args(["query", KEY, "/v", "BootId"]);
    let out = ask.creation_flags(NO_WINDOW).output().ok()?;
    let out = String::from_utf8_lossy(&out.stdout).into_owned();
    let count = out.lines().find(|l| l.contains("BootId"))?;
    count.split_whitespace().last().map(str::to_string)
}

#[cfg(not(any(target_os = "linux", target_os = "macos", windows)))]
fn read() -> Option<String> {
    None
}

#[cfg(test)]
mod tests {
    #[cfg(any(target_os = "linux", target_os = "macos", windows))]
    #[test]
    fn a_start_of_the_computer_has_one_id() {
        let id = super::id().expect("this system says it");
        assert_eq!(super::id(), Some(id));
    }
}

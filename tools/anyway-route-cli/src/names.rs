// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

//! The names the program gives when nobody has: the computer's, a send's, the inputs'.

use super::*;

/// The name of the default send: the computer's name. On macOS the name the user gave it
/// (`scutil --get ComputerName`), whole; on Linux the host name, up to its first dot;
/// otherwise, or when neither says, "Anyway Route".
pub(super) fn send_name() -> String {
    #[cfg(target_os = "macos")]
    let name = std::process::Command::new("scutil")
        .args(["--get", "ComputerName"])
        .output()
        .ok()
        .filter(|o| o.status.success())
        .and_then(|o| String::from_utf8(o.stdout).ok());
    #[cfg(target_os = "macos")]
    let kind = NameKind::Computer;
    #[cfg(target_os = "linux")]
    let name = std::fs::read_to_string("/proc/sys/kernel/hostname").ok();
    #[cfg(not(target_os = "macos"))]
    let kind = NameKind::Host;
    #[cfg(not(any(target_os = "macos", target_os = "linux")))]
    let name: Option<String> = None;
    computer_name(name.as_deref(), kind)
}

/// The name of the default send of an engine named `given` (`--name`) with its AES70 server on
/// `port`: that name, else the computer's. Two engines on one computer (a second is on a port of
/// its own) must not send under one name, or a subscription to one of them could take the
/// other's: with no name given, a port other than the default is in the send's name.
pub(super) fn default_send_name(given: Option<&str>, computer: &str, port: u16) -> String {
    match given.map(str::trim).filter(|n| !n.is_empty()) {
        Some(name) => name.to_string(),
        None if port == DEFAULT_PORT => computer.to_string(),
        None => format!("{computer} ({port})"),
    }
}

/// The system's host name, as the system's own multicast DNS responder (Avahi, mDNSResponder,
/// Windows) answers for it in `.local`: on Linux the kernel's host name, on macOS its local
/// host name (`scutil --get LocalHostName`), on Windows its own DNS host name
/// (`GetComputerNameExW` with `ComputerNamePhysicalDnsHostname`; `COMPUTERNAME` is the NetBIOS
/// name, cut to 15 characters and in upper case).
pub(super) fn host_name() -> Option<String> {
    #[cfg(target_os = "linux")]
    return std::fs::read_to_string("/proc/sys/kernel/hostname").ok();
    #[cfg(target_os = "macos")]
    return std::process::Command::new("scutil")
        .args(["--get", "LocalHostName"])
        .output()
        .ok()
        .filter(|o| o.status.success())
        .and_then(|o| String::from_utf8(o.stdout).ok());
    #[cfg(windows)]
    return windows_dns_host_name();
    #[cfg(not(any(target_os = "linux", target_os = "macos", windows)))]
    None
}

/// The computer's own DNS host name (its first label, without the domain; on a cluster node
/// the node's, not the cluster virtual server's), by
/// `GetComputerNameExW(ComputerNamePhysicalDnsHostname, ..)`: asked once with no buffer for the
/// size (which counts the terminating null), then into a buffer of that size (the size is then
/// the characters copied, without the null).
#[cfg(windows)]
pub(super) fn windows_dns_host_name() -> Option<String> {
    use windows_sys::Win32::System::SystemInformation::{
        ComputerNamePhysicalDnsHostname, GetComputerNameExW,
    };
    let mut size: u32 = 0;
    // SAFETY: a null buffer with a size of 0 is how the size needed is asked for; `size` is a
    // valid u32 for the call to write.
    unsafe {
        GetComputerNameExW(
            ComputerNamePhysicalDnsHostname,
            std::ptr::null_mut(),
            &mut size,
        )
    };
    if size == 0 {
        return None;
    }
    let mut buffer = vec![0u16; size as usize];
    // SAFETY: `buffer` holds `size` u16s, the size the call is told.
    let ok = unsafe {
        GetComputerNameExW(
            ComputerNamePhysicalDnsHostname,
            buffer.as_mut_ptr(),
            &mut size,
        )
    };
    if ok == 0 {
        return None;
    }
    buffer.truncate(size as usize);
    String::from_utf16(&buffer).ok()
}

/// The first label of a host name, in lower case, when it can be a `.local` name as written
/// (letters, digits and inner hyphens, at most 63 bytes); None otherwise, and the page's link
/// is given by address only.
pub(super) fn local_name(raw: Option<&str>) -> Option<String> {
    let label = raw?.trim().split('.').next()?.to_ascii_lowercase();
    let plain = label
        .bytes()
        .all(|b| b.is_ascii_alphanumeric() || b == b'-');
    let ok = !label.is_empty()
        && label.len() <= 63
        && plain
        && !label.starts_with('-')
        && !label.ends_with('-');
    ok.then_some(label)
}

/// What a system calls the computer. Each system's build makes one of the two.
#[derive(Clone, Copy)]
#[cfg_attr(not(test), allow(dead_code))]
pub(super) enum NameKind {
    /// A name a person gave it, which may hold dots ("Studio 2.0"): kept whole.
    Computer,
    /// A host name, perhaps with its domain: cut at the first dot.
    Host,
}

/// The computer's name as a send's name, trimmed (a host name up to its first dot); "Anyway Route"
/// when empty.
pub(super) fn computer_name(said: Option<&str>, kind: NameKind) -> String {
    let said = said.unwrap_or("").trim();
    let name = match kind {
        NameKind::Computer => said,
        NameKind::Host => said.split('.').next().unwrap_or("").trim(),
    };
    if name.is_empty() {
        "Anyway Route".to_string()
    } else {
        name.to_string()
    }
}

/// "In 1" to "In n": the inputs of a new patch.
pub(super) fn input_names(channels: usize) -> Vec<String> {
    (1..=channels).map(|n| format!("In {n}")).collect()
}

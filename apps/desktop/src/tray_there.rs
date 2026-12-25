// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

//! Whether this desktop shows tray icons. macOS and Windows do. On Linux a program (the panel, or
//! GNOME's extension) says so on the session bus as `org.kde.StatusNotifierWatcher`; GNOME as it
//! comes has none, and there the window must not be hidden with nothing left to bring it back.

#[cfg(not(target_os = "linux"))]
pub fn now() -> bool {
    true
}

/// Asks the session bus: a few milliseconds, never on the user interface's thread.
#[cfg(target_os = "linux")]
pub fn now() -> bool {
    linux::ask().unwrap_or(false)
}

/// Calls `gone` each time a tray goes: the program that keeps the list of icons, or the panel that
/// shows them.
#[cfg(not(target_os = "linux"))]
pub fn watch(_gone: impl Fn() + Send + Sync + 'static) {}

#[cfg(target_os = "linux")]
pub fn watch(gone: impl Fn() + Send + Sync + 'static) {
    let gone = std::sync::Arc::new(gone);
    for sign in linux::SIGNS {
        let gone = gone.clone();
        std::thread::spawn(move || {
            // No session bus, no tray: nothing to watch.
            let _ = linux::watch(sign, || gone());
        });
    }
}

#[cfg(target_os = "linux")]
mod linux {
    use zbus::blocking::{Connection, MessageIterator, Proxy};

    const WATCHER: &str = "org.kde.StatusNotifierWatcher";

    fn on(bus: &Connection) -> zbus::Result<bool> {
        let watcher = Proxy::new(bus, WATCHER, "/StatusNotifierWatcher", WATCHER)?;
        watcher.get_property("IsStatusNotifierHostRegistered")
    }

    pub fn ask() -> zbus::Result<bool> {
        on(&Connection::session()?)
    }

    /// Who says that a tray may have gone: sender, interface and name of the signal, and its first
    /// argument. The list's keeper is gone; or it stays, and has no panel left.
    pub const SIGNS: [[&str; 4]; 3] = [
        [BUS, BUS, "NameOwnerChanged", WATCHER],
        [WATCHER, WATCHER, "StatusNotifierHostUnregistered", ""],
        [
            WATCHER,
            "org.freedesktop.DBus.Properties",
            "PropertiesChanged",
            WATCHER,
        ],
    ];
    const BUS: &str = "org.freedesktop.DBus";

    pub fn watch(sign: [&'static str; 4], gone: impl Fn()) -> zbus::Result<()> {
        let bus = Connection::session()?;
        let [sender, interface, name, about] = sign;
        let mut rule = zbus::MatchRule::builder()
            .msg_type(zbus::message::Type::Signal)
            .sender(sender)?
            .interface(interface)?
            .member(name)?;
        if !about.is_empty() {
            rule = rule.add_arg(about)?;
        }
        for message in MessageIterator::for_match_rule(rule.build(), &bus, Some(8))? {
            message?;
            if !on(&bus).unwrap_or(false) {
                gone();
            }
        }
        Ok(())
    }
}

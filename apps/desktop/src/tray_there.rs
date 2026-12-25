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

/// Calls `gone` each time the last tray goes.
#[cfg(not(target_os = "linux"))]
pub fn watch(_gone: impl Fn() + Send + 'static) {}

#[cfg(target_os = "linux")]
pub fn watch(gone: impl Fn() + Send + 'static) {
    std::thread::spawn(move || {
        // No session bus, no tray: nothing to watch.
        let _ = linux::watch(gone);
    });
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

    pub fn watch(gone: impl Fn()) -> zbus::Result<()> {
        let bus = Connection::session()?;
        let rule = zbus::MatchRule::builder()
            .msg_type(zbus::message::Type::Signal)
            .sender("org.freedesktop.DBus")?
            .interface("org.freedesktop.DBus")?
            .member("NameOwnerChanged")?
            .add_arg(WATCHER)?
            .build();
        for message in MessageIterator::for_match_rule(rule, &bus, Some(8))? {
            message?;
            if !on(&bus).unwrap_or(false) {
                gone();
            }
        }
        Ok(())
    }
}

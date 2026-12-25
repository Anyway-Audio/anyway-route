// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

//! The system's notifications.

use crate::core::Notice;
use crate::core::words::clean;
#[cfg(not(target_os = "macos"))]
use crate::note;

/// Shows `notice`; `done` hears whether the system took it. A press is heard in
/// src/system/notices.rs.
#[cfg(target_os = "macos")]
pub fn show(
    notice: Notice,
    _identifier: &str,
    done: impl FnOnce(bool) + Send + 'static,
    _pressed: impl FnOnce() + Send + 'static,
) {
    let (title, body) = text(&notice);
    crate::system::notices::show(&title, &body, done);
}

/// Shows `notice`. `done` hears whether the system took it; `pressed` when the person presses it,
/// where the system says so.
#[cfg(not(target_os = "macos"))]
pub fn show(
    notice: Notice,
    identifier: &str,
    done: impl FnOnce(bool) + Send + 'static,
    pressed: impl FnOnce() + Send + 'static,
) {
    let identifier = identifier.to_string();
    // Its own thread: the system's service may take its time, and on Linux the wait for a press
    // lasts as long as the notification.
    std::thread::spawn(move || {
        let sent = send(&notice, &identifier, pressed);
        if let Err(e) = &sent {
            note!(
                "notification not shown: {e}: {} {}",
                notice.title,
                notice.body
            );
        }
        done(sent.is_ok());
        #[cfg(target_os = "linux")]
        if let Ok(wait) = sent {
            wait();
        }
    });
}

fn text(notice: &Notice) -> (String, String) {
    (clean(&notice.title, 80), clean(&notice.body, 300))
}

#[cfg(target_os = "linux")]
fn send(n: &Notice, id: &str, pressed: impl FnOnce()) -> Result<impl FnOnce(), String> {
    let (title, body) = text(n);
    let marks = notify_rust::get_capabilities()
        .map_err(|e| e.to_string())?
        .iter()
        .any(|c| c == "body-markup");
    let handle = notify_rust::Notification::new()
        .appname("Anyway")
        .summary(&title)
        .body(&if marks { escaped(&body) } else { body })
        .icon(id)
        .hint(notify_rust::Hint::DesktopEntry(id.to_string()))
        .action("default", "Open")
        .show()
        .map_err(|e| e.to_string())?;
    Ok(move || {
        let mut open = false;
        handle.wait_for_action(|action| open = action == "default");
        if open {
            pressed();
        }
    })
}

/// A name from the network is text, never markup: Linux notifications know bold, links, pictures.
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
fn escaped(body: &str) -> String {
    body.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
}

/// Not by notify-rust, which gives each toast an empty line under its title.
#[cfg(windows)]
fn send(n: &Notice, id: &str, pressed: impl FnOnce() + Send + 'static) -> Result<(), String> {
    use tauri_winrt_notification::Toast;
    let (title, body) = text(n);
    // The Start menu's shortcut carries this ID; without one (a program run from a folder)
    // Windows shows nothing, so a build that is not installed borrows PowerShell's.
    let id = if cfg!(debug_assertions) {
        Toast::POWERSHELL_APP_ID
    } else {
        id
    };
    let pressed = std::sync::Mutex::new(Some(pressed));
    Toast::new(id)
        .title(&title)
        .text1(&body)
        .on_activated(move |_| {
            if let Some(pressed) = pressed.lock().ok().and_then(|mut p| p.take()) {
                pressed();
            }
            Ok(())
        })
        .show()
        .map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    #[test]
    fn a_name_is_never_markup() {
        assert_eq!(
            super::escaped("<a href=\"x\">A & B</a>"),
            "&lt;a href=\"x\"&gt;A &amp; B&lt;/a&gt;"
        );
    }
}

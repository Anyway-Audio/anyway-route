// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

//! Listening through the app's life ([`anyway_route_app::listen_life`]), for Swift.

pub use anyway_route_app::listen_life::{ListenAction, ListenEvent, ListenLife, ListenStep};

/// Where the listening is, as the app knows it.
#[uniffi::remote(Enum)]
pub enum ListenLife {
    /// Nothing plays and nothing is paused.
    Idle,
    /// Something plays, or is starting.
    Playing,
    /// Paused by an interruption: the patch is kept, to play again if the system says so.
    Paused,
}

/// What the system told the app.
#[uniffi::remote(Enum)]
pub enum ListenEvent {
    /// A call, Siri, or another app's audio that does not mix took the audio.
    InterruptionBegan,
    /// The audio was handed back; `should_resume`: the system says to play again;
    /// `paused_ms`: how long the interruption lasted, on a clock that counts while the phone
    /// sleeps.
    InterruptionEnded { should_resume: bool, paused_ms: u64 },
    /// The output in use went away (headphones pulled out).
    OutputGone,
    /// The system's audio services restarted: the session is gone.
    MediaReset,
    /// The app went to the background (the screen locked, another app opened).
    Background,
    /// The app came back to the foreground.
    Foreground,
    /// The person picked what plays (a tap) or stopped it.
    Picked,
}

/// What the app does.
#[uniffi::remote(Enum)]
pub enum ListenAction {
    Nothing,
    /// Stop listening and keep the patch, to play again on a resume.
    Pause,
    /// Play the patch kept again.
    Resume,
    /// Forget the patch kept: it is not played again.
    Forget,
    /// Stop listening; nothing is kept.
    Stop,
}

/// What to do after an event: the action, the words for the status line (None: leave it), and
/// whether to look at the network again (SAP joined on the interface the phone has now, the
/// streams read again).
#[uniffi::remote(Record)]
pub struct ListenStep {
    pub action: ListenAction,
    pub words: Option<String>,
    pub refresh: bool,
}

/// What `event` does to listening that is `life`.
#[uniffi::export]
pub fn listen_step(life: ListenLife, event: ListenEvent) -> ListenStep {
    anyway_route_app::listen_life::listen_step(life, event)
}

// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

//! Listening through the app's life, as a music app does it: what a call or another app taking
//! the audio, the output going away, the system's audio restarting, and the app going to the
//! background and coming back do to what plays, and the words the status line shows. The rules
//! are here; the app only passes each event on and carries out the step.
//!
//! The background changes nothing: the app has the audio background mode, so Listen plays on
//! with the screen locked. A pause stops the listening in the core (every send to the phone is
//! deleted on its engine, as by a stop) and the app keeps the patch, to play again on a resume:
//! a phone paused, and then suspended by the system, holds no send. A pause is not a stop for the
//! audio session, though: the app keeps it active (it does not let it go during the
//! interruption), so that the system tells it when the interruption ends. It plays again by itself
//! only when the system says to and the interruption lasted under [`RESUME_WITHIN_MS`].

/// Where the listening is, as the app knows it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, uniffi::Enum)]
pub enum ListenLife {
    /// Nothing plays and nothing is paused.
    Idle,
    /// Something plays, or is starting.
    Playing,
    /// Paused by an interruption: the patch is kept, to play again if the system says so.
    Paused,
}

/// What the system told the app.
#[derive(Clone, Copy, Debug, PartialEq, Eq, uniffi::Enum)]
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
#[derive(Clone, Copy, Debug, PartialEq, Eq, uniffi::Enum)]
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
#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct ListenStep {
    pub action: ListenAction,
    pub words: Option<String>,
    pub refresh: bool,
}

/// An interruption that lasted this long or longer is not resumed by itself (review m2 of #138):
/// the person taps to listen again.
pub const RESUME_WITHIN_MS: u64 = 10 * 60 * 1000;

/// The status line's words.
pub const PAUSED_INTERRUPTED: &str = "paused: interrupted";
pub const PAUSED_NOT_RESUMED: &str = "paused: interrupted; tap to listen again";
pub const STOPPED_OUTPUT_GONE: &str = "stopped: output changed";
pub const STOPPED_AUDIO_RESTARTED: &str = "stopped: the phone's audio restarted";

/// What `event` does to listening that is `life`.
#[uniffi::export]
pub fn listen_step(life: ListenLife, event: ListenEvent) -> ListenStep {
    use ListenAction::*;
    use ListenEvent::*;
    use ListenLife::*;
    let (action, words) = match (life, event) {
        (Playing, InterruptionBegan) => (Pause, Some(PAUSED_INTERRUPTED)),
        (
            Paused,
            InterruptionEnded {
                should_resume: true,
                paused_ms,
            },
        ) if paused_ms < RESUME_WITHIN_MS => (Resume, None),
        // Not to resume, or paused too long to play again by itself: a tap plays again.
        (Paused, InterruptionEnded { .. }) => (Forget, Some(PAUSED_NOT_RESUMED)),
        // Never played on to the speaker, nor resumed there.
        (Playing, OutputGone) => (Stop, Some(STOPPED_OUTPUT_GONE)),
        (Paused, OutputGone) => (Forget, Some(STOPPED_OUTPUT_GONE)),
        (Playing, MediaReset) => (Stop, Some(STOPPED_AUDIO_RESTARTED)),
        (Paused, MediaReset) => (Forget, Some(STOPPED_AUDIO_RESTARTED)),
        // What the person picks replaces the pause: it is never resumed after.
        (Paused, Picked) => (Forget, None),
        _ => (Nothing, None),
    };
    ListenStep {
        action,
        words: words.map(str::to_string),
        refresh: event == Foreground,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ListenAction::*;
    use ListenEvent::*;
    use ListenLife::*;

    fn step(action: ListenAction, words: Option<&str>, refresh: bool) -> ListenStep {
        ListenStep {
            action,
            words: words.map(str::to_string),
            refresh,
        }
    }

    /// A call, Siri or another app's audio that does not mix pauses what plays, and says so.
    #[test]
    fn an_interruption_pauses_what_plays() {
        assert_eq!(
            listen_step(Playing, InterruptionBegan),
            step(Pause, Some("paused: interrupted"), false)
        );
    }

    /// The system hands the audio back and says to resume: what played plays again, and the
    /// pause is no longer shown.
    #[test]
    fn an_interruption_that_ends_with_resume_plays_again() {
        assert_eq!(
            listen_step(
                Paused,
                InterruptionEnded {
                    should_resume: true,
                    paused_ms: 0,
                }
            ),
            step(Resume, None, false)
        );
    }

    /// The system hands the audio back without saying to resume: it stays paused (nothing is
    /// played again), the pause is forgotten, and the status line says how to play again.
    #[test]
    fn an_interruption_that_ends_without_resume_stays_paused() {
        assert_eq!(
            listen_step(
                Paused,
                InterruptionEnded {
                    should_resume: false,
                    paused_ms: 0,
                }
            ),
            step(
                Forget,
                Some("paused: interrupted; tap to listen again"),
                false
            )
        );
    }

    /// Review m2 of #138: an interruption of 10 minutes or more is not resumed by itself, even
    /// when the system says to resume: the status line says to tap. Under 10 minutes, it is.
    #[test]
    fn a_long_interruption_waits_for_a_tap() {
        let ended = |paused_ms| InterruptionEnded {
            should_resume: true,
            paused_ms,
        };
        assert_eq!(
            listen_step(Paused, ended(9 * 60 * 1000)),
            step(Resume, None, false)
        );
        assert_eq!(
            listen_step(Paused, ended(RESUME_WITHIN_MS - 1)),
            step(Resume, None, false)
        );
        for long in [RESUME_WITHIN_MS, 60 * 60 * 1000] {
            assert_eq!(
                listen_step(Paused, ended(long)),
                step(
                    Forget,
                    Some("paused: interrupted; tap to listen again"),
                    false
                )
            );
        }
        assert_eq!(RESUME_WITHIN_MS, 10 * 60 * 1000);
    }

    /// Headphones pulled out: stopped, as a music app pauses, and never played to the speaker;
    /// not resumed when they come back.
    #[test]
    fn the_output_gone_stops_and_is_not_resumed() {
        assert_eq!(
            listen_step(Playing, OutputGone),
            step(Stop, Some("stopped: output changed"), false)
        );
        // Paused by a call meanwhile: the pause is forgotten, so a resume never plays to the
        // speaker.
        assert_eq!(
            listen_step(Paused, OutputGone),
            step(Forget, Some("stopped: output changed"), false)
        );
    }

    /// A pick (a tap, a stop) while paused replaces the pause: it is never resumed after.
    #[test]
    fn a_pick_forgets_a_pause() {
        assert_eq!(listen_step(Paused, Picked), step(Forget, None, false));
        assert_eq!(listen_step(Playing, Picked), step(Nothing, None, false));
        assert_eq!(listen_step(Idle, Picked), step(Nothing, None, false));
    }

    #[test]
    fn the_systems_audio_restarting_stops() {
        let words = Some("stopped: the phone's audio restarted");
        assert_eq!(listen_step(Playing, MediaReset), step(Stop, words, false));
        assert_eq!(listen_step(Paused, MediaReset), step(Forget, words, false));
        assert_eq!(listen_step(Idle, MediaReset), step(Nothing, None, false));
    }

    /// Like a music app: the background changes nothing (the audio background mode keeps it
    /// playing); the foreground looks at the network again, and changes nothing else.
    #[test]
    fn the_background_keeps_playing_and_the_foreground_refreshes() {
        for life in [Idle, Playing, Paused] {
            assert_eq!(listen_step(life, Background), step(Nothing, None, false));
            assert_eq!(listen_step(life, Foreground), step(Nothing, None, true));
        }
    }

    /// What does not apply changes nothing: nothing plays, or the event is not one for the
    /// state.
    #[test]
    fn events_that_do_not_apply_change_nothing() {
        for event in [
            InterruptionBegan,
            InterruptionEnded {
                should_resume: true,
                paused_ms: 0,
            },
            InterruptionEnded {
                should_resume: false,
                paused_ms: 0,
            },
            OutputGone,
        ] {
            assert_eq!(listen_step(Idle, event), step(Nothing, None, false));
        }
        assert_eq!(
            listen_step(
                Playing,
                InterruptionEnded {
                    should_resume: true,
                    paused_ms: 0,
                }
            ),
            step(Nothing, None, false)
        );
        assert_eq!(
            listen_step(Paused, InterruptionBegan),
            step(Nothing, None, false)
        );
    }
}

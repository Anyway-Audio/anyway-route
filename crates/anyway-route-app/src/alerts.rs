// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

//! Whether the app's alerts reach the person, and what can be done about it, for a system that
//! has the person asked first (macOS), and for one that does not (Windows, Linux).
//!
//! **The app never brings up the system's question by itself.** It says in a line of its window
//! that alerts are not set up, with a button: only a press has the system ask. "Not now" is kept,
//! and so is that the system was asked. The line stays: it is the one place to change it.
//!
//! **An error is an answer.** macOS refuses a copy it does not trust without asking anybody, and
//! goes on saying that nobody was asked. Taken for "not asked yet", that is asked again for ever
//! (seen 2026-12-28, once a second). The refusal holds for that copy of the app; another one may
//! be allowed to ask.

use std::path::Path;
use std::sync::Arc;

use serde::{Deserialize, Serialize};

use crate::files::Kept;
use crate::words::{self, System};

/// The file in the app's folder.
pub const FILE: &str = "alerts.json";

/// What the system's settings say of the app.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Says {
    /// The person has not been asked, or has not answered.
    Open,
    Allowed,
    Off,
}

/// What came of asking.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Answer {
    Yes,
    No,
    /// The system did not ask: an error.
    Error,
}

/// What a press on the line's button has the shell do.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Do {
    Nothing,
    /// The system is to ask the person; then [`Alerts::answered`].
    Ask,
    /// The system's settings for the app are to be opened.
    Settings,
}

/// How it stands.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Stand {
    /// Nothing is known yet, or there is nothing to say.
    Quiet,
    NotAsked,
    /// The person said "Not now".
    Later,
    /// The system was asked, and the person has not answered.
    Waiting,
    On,
    /// Off in the system's settings: the person said no there, or to the question.
    Off,
    /// The system refused this copy of the app, and asked nobody.
    Refused,
    /// The system did not take the last one.
    Fail,
}

/// The line in the window.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Line {
    /// How it stands, and what that means; the second may be empty.
    pub said: [&'static str; 2],
    /// The button ([`Alerts::pressed`] with true).
    pub press: Option<&'static str>,
    /// The other one (with false).
    pub not: Option<&'static str>,
    /// Something is wrong.
    pub bad: bool,
}

/// What is kept over a restart.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
enum Before {
    #[default]
    Nothing,
    NotNow,
    Asked,
    /// The system refused this copy of the app.
    Refused(String),
}

pub struct Alerts {
    on: System,
    /// Which copy of the app runs: another one is another to the system.
    copy: String,
    before: Before,
    says: Option<Says>,
    /// The system did not take the last one.
    failed: bool,
    file: Arc<Kept>,
}

impl Alerts {
    /// With what `folder` holds of before. `copy`: this copy of the program, as text that is
    /// another for another one.
    pub fn load(folder: &Path, on: System, copy: String) -> Alerts {
        let path = folder.join(FILE);
        let before = std::fs::read(&path).ok();
        let before = before.and_then(|b| serde_json::from_slice(&b).ok());
        Alerts {
            on,
            copy,
            before: before.unwrap_or_default(),
            says: None,
            failed: false,
            file: Arc::new(Kept::new(path)),
        }
    }

    /// The system's settings say this now. Never a reason to ask.
    pub fn system_says(&mut self, says: Says) {
        if says != Says::Open {
            if matches!(self.before, Before::Refused(_)) {
                self.keep(Before::Asked);
            }
            if self.says != Some(says) {
                self.failed = false;
            }
        }
        self.says = Some(says);
    }

    /// What came of [`Do::Ask`].
    pub fn answered(&mut self, answer: Answer) {
        match answer {
            Answer::Yes => self.system_says(Says::Allowed),
            Answer::No => self.system_says(Says::Off),
            Answer::Error => self.keep(Before::Refused(self.copy.clone())),
        }
    }

    /// Whether the system took the last alert.
    pub fn sent(&mut self, taken: bool) {
        self.failed = !taken;
    }

    /// The person pressed the line's button (`yes`), or its other one.
    pub fn pressed(&mut self, yes: bool) -> Do {
        match (self.stand(), yes) {
            (Stand::NotAsked, false) => {
                self.keep(Before::NotNow);
                Do::Nothing
            }
            (Stand::NotAsked | Stand::Later | Stand::Waiting | Stand::Refused, true) => {
                self.keep(Before::Asked);
                Do::Ask
            }
            (Stand::On | Stand::Off, true) => Do::Settings,
            (Stand::Fail, true) if asks(self.on) => Do::Settings,
            _ => Do::Nothing,
        }
    }

    pub fn stand(&self) -> Stand {
        match (self.says, &self.before) {
            _ if !asks(self.on) => match self.failed {
                true => Stand::Fail,
                false => Stand::Quiet,
            },
            (Some(Says::Allowed), _) if self.failed => Stand::Fail,
            (Some(Says::Allowed), _) => Stand::On,
            (Some(Says::Off), _) => Stand::Off,
            (_, Before::Refused(copy)) if *copy == self.copy => Stand::Refused,
            (None, _) => Stand::Quiet,
            (Some(Says::Open), Before::Nothing | Before::Refused(_)) => Stand::NotAsked,
            (Some(Says::Open), Before::NotNow) => Stand::Later,
            (Some(Says::Open), Before::Asked) => Stand::Waiting,
        }
    }

    /// What the window says of it, where the engines are listed.
    pub fn line(&self) -> Option<Line> {
        words::alerts(self.on, self.stand())
    }

    /// What is wrong, for the menus: not what the person has decided, or may yet.
    pub fn wrong(&self) -> Option<&'static str> {
        self.line().filter(|l| l.bad).map(|l| l.said[0])
    }

    /// The same in a few words for the window's title, and that nothing is decided yet.
    pub fn brief(&self) -> Option<&'static str> {
        match self.stand() {
            Stand::Refused | Stand::Fail => Some(words::NOTICES_FAIL_BRIEF),
            Stand::NotAsked => Some(words::ALERTS_OPEN_BRIEF),
            _ => None,
        }
    }

    /// Kept, on a thread of its own: the disk may take its time.
    fn keep(&mut self, now: Before) {
        if self.before == now {
            return;
        }
        let text = serde_json::to_string(&now).unwrap_or_default();
        self.before = now;
        let (file, number) = (self.file.clone(), self.file.number());
        let write = move || file.write(number, &text);
        let _ = std::thread::Builder::new()
            .name("anyway-alerts".into())
            .spawn(write);
    }
}

/// Whether the system has the person asked before an app may notify.
pub const fn asks(on: System) -> bool {
    matches!(on, System::Mac)
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Folder(std::path::PathBuf);

    impl Folder {
        fn new(tag: &str) -> Folder {
            let name = format!("anyway-alerts-{}-{tag}", std::process::id());
            let dir = std::env::temp_dir().join(name);
            let _ = std::fs::remove_dir_all(&dir);
            std::fs::create_dir_all(&dir).unwrap();
            Folder(dir)
        }

        fn start(&self, copy: &str) -> Alerts {
            Alerts::load(&self.0, System::Mac, copy.into())
        }

        /// Until `a`'s last word is on the disk.
        fn written(&self, a: &Alerts) {
            let text = serde_json::to_string(&a.before).unwrap();
            for _ in 0..500 {
                if std::fs::read_to_string(self.0.join(FILE)).is_ok_and(|t| t == text) {
                    return;
                }
                std::thread::sleep(std::time::Duration::from_millis(10));
            }
            panic!("not written: {text}");
        }
    }

    impl Drop for Folder {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    /// The owner's Mac, 2026-12-28: refused with an error, and the settings go on saying that
    /// nobody was asked.
    #[test]
    fn an_error_ends_the_asking_whatever_the_settings_say_after() {
        let f = Folder::new("error");
        let mut a = f.start("test copy");
        a.system_says(Says::Open);
        assert_eq!(a.stand(), Stand::NotAsked);
        assert_eq!(a.pressed(true), Do::Ask);
        a.answered(Answer::Error);
        for _ in 0..100 {
            a.system_says(Says::Open);
            assert_eq!(a.stand(), Stand::Refused);
        }
        assert!(a.wrong().unwrap().contains("without asking you"));
        f.written(&a);
        // The same copy started again; then one that is signed, which may ask.
        let mut a = f.start("test copy");
        a.system_says(Says::Open);
        assert_eq!(a.stand(), Stand::Refused);
        let mut a = f.start("signed copy");
        a.system_says(Says::Open);
        assert_eq!(a.stand(), Stand::NotAsked);
    }

    #[test]
    fn not_now_is_kept_and_can_be_changed() {
        let f = Folder::new("not-now");
        let mut a = f.start("x");
        a.system_says(Says::Open);
        assert_eq!(a.pressed(false), Do::Nothing);
        f.written(&a);
        let mut a = f.start("another");
        a.system_says(Says::Open);
        assert_eq!(a.stand(), Stand::Later);
        assert_eq!((a.brief(), a.wrong()), (None, None), "no more of it");
        assert_eq!(a.line().unwrap().not, None);
        assert_eq!(a.pressed(true), Do::Ask);
        a.answered(Answer::Yes);
        assert_eq!(a.stand(), Stand::On);
    }

    #[test]
    fn a_no_is_the_persons_and_is_changed_in_the_settings() {
        let f = Folder::new("no");
        let mut a = f.start("x");
        a.system_says(Says::Open);
        a.pressed(true);
        assert_eq!(a.stand(), Stand::Waiting);
        a.answered(Answer::No);
        assert_eq!(a.stand(), Stand::Off);
        assert_eq!((a.brief(), a.wrong()), (None, None));
        assert_eq!(a.pressed(true), Do::Settings);
        // An error where the settings say no: the settings are right.
        a.answered(Answer::Error);
        a.system_says(Says::Off);
        assert_eq!(a.stand(), Stand::Off);
        a.system_says(Says::Allowed);
        assert_eq!(a.stand(), Stand::On);
    }

    #[test]
    fn one_that_was_asked_and_has_not_answered_is_not_told_that_nobody_asked() {
        let f = Folder::new("waiting");
        let mut a = f.start("x");
        a.system_says(Says::Open);
        a.pressed(true);
        f.written(&a);
        let mut a = f.start("x");
        a.system_says(Says::Open);
        assert_eq!(a.stand(), Stand::Waiting);
    }

    #[test]
    fn where_no_system_asks_there_is_no_question() {
        let f = Folder::new("none");
        for on in [System::Windows, System::Linux] {
            let mut a = Alerts::load(&f.0, on, "x".into());
            assert_eq!((a.line(), a.brief()), (None, None));
            a.system_says(Says::Open);
            assert_eq!((a.line(), a.brief()), (None, None));
            assert_eq!(a.pressed(true), Do::Nothing);
            a.sent(false);
            let line = a.line().unwrap();
            assert_eq!((line.press, line.not, line.bad), (None, None, true));
            assert_eq!(a.wrong(), Some(words::notices_fail(on)));
            a.sent(true);
            assert_eq!(a.line(), None);
        }
    }

    #[test]
    fn nothing_is_said_before_the_system_has_spoken() {
        let f = Folder::new("quiet");
        let a = f.start("x");
        assert_eq!((a.line(), a.brief(), a.wrong()), (None, None, None));
    }

    #[test]
    fn a_file_nobody_can_read_is_none() {
        let f = Folder::new("rubbish");
        std::fs::write(f.0.join(FILE), "rubbish").unwrap();
        let mut a = f.start("x");
        a.system_says(Says::Open);
        assert_eq!(a.stand(), Stand::NotAsked);
    }

    #[test]
    fn every_stand_on_a_mac_has_its_words() {
        for stand in [
            Stand::NotAsked,
            Stand::Later,
            Stand::Waiting,
            Stand::On,
            Stand::Off,
            Stand::Refused,
            Stand::Fail,
        ] {
            let line = words::alerts(System::Mac, stand).unwrap();
            assert!(line.press.is_some(), "{stand:?}: a way to change it");
            // A menu's longest sentence (apps/desktop/src/menus.rs).
            assert!(line.said[0].len() <= 120, "{stand:?}");
            assert_eq!(line.not.is_some(), stand == Stand::NotAsked);
        }
    }
}

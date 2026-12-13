// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! The engine thread: discovery, the core and the runner, in step. Each pass polls discovery,
//! tells the core what it found and the time, carries out the core's Join and Leave on the
//! runner, and tells the core what the runner sees. The core's lock is never held across a
//! Paradiso call, a sink call or a sleep.

use std::any::Any;
use std::collections::BTreeMap;
use std::io;
use std::net::Ipv4Addr;
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::thread::JoinHandle;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use cielo_core::core::{lock, Core, Shared};
use cielo_core::resolve::{Action, Sighting, RETRY_MS};
use paradiso::browse::{Browser, Lookup, StreamEvent};
use paradiso::net::local_now_ns;

use crate::runner::Runner;

pub struct EngineOptions {
    pub interface: Ipv4Addr,
    pub lookup: Lookup,
    /// How long a pass waits when discovery is not running to wait for it (50).
    pub tick_ms: u64,
    /// The time base the engine gives its core; share it with whatever else edits that core.
    pub clock: Clock,
}

/// The engine's time base: `now_ms` counts milliseconds from when the clock was made, `unix_ms`
/// is the wall clock. Copies share the base.
#[derive(Clone, Copy, Debug)]
pub struct Clock {
    began: Instant,
}

impl Clock {
    pub fn new() -> Clock {
        Clock {
            began: Instant::now(),
        }
    }

    pub fn now_ms(&self) -> u64 {
        self.began.elapsed().as_millis() as u64
    }

    pub fn unix_ms(&self) -> u64 {
        unix_ms()
    }

    /// (now_ms, unix_ms), as Core's calls take them.
    pub fn now(&self) -> (u64, u64) {
        (self.now_ms(), unix_ms())
    }
}

impl Default for Clock {
    fn default() -> Clock {
        Clock::new()
    }
}

pub struct Engine {
    thread: Option<JoinHandle<()>>,
    stop: Arc<AtomicBool>,
    clock: Clock,
}

fn unix_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as u64
}

/// What a caught panic said.
fn panic_text(panic: &(dyn Any + Send)) -> String {
    panic
        .downcast_ref::<&str>()
        .map(|s| s.to_string())
        .or_else(|| panic.downcast_ref::<String>().cloned())
        .unwrap_or_else(|| "no message".to_string())
}

/// The id an action is for.
fn action_id(action: &Action) -> u32 {
    match action {
        Action::Join { id, .. }
        | Action::Leave { id }
        | Action::Refeed { id }
        | Action::Remember { id, .. }
        | Action::Changed { id, .. }
        | Action::Say { id, .. } => *id,
    }
}

/// Gives the core what discovery found, keyed by announcement (see Sighting). The streams of
/// one announcement come one after another: only the first is taken, since only a first path
/// is run and the others (a redundant second path, say) are not rivals for its name.
pub fn take_events(core: &mut Core, now_ms: u64, unix_ms: u64, events: &mut Vec<StreamEvent>) {
    let mut last_found: Option<String> = None;
    for event in events.drain(..) {
        let key = event.key().to_string();
        match event {
            StreamEvent::Found { stream, .. } => {
                if last_found.as_deref() == Some(key.as_str()) {
                    continue;
                }
                last_found = Some(key.clone());
                core.found(
                    now_ms,
                    unix_ms,
                    Sighting {
                        stream,
                        key,
                        identity: None,
                    },
                );
            }
            StreamEvent::Lost { .. } => {
                last_found = None;
                core.lost(now_ms, unix_ms, &key);
            }
        }
    }
}

/// The engine thread's own state.
struct Pass {
    core: Shared,
    runner: Runner,
    options: EngineOptions,
    notify: Box<dyn Fn() + Send>,
    browser: Option<Browser>,
    /// When to try starting discovery again.
    browse_at_ms: u64,
    /// The last discovery error said, so that each is said once.
    browse_said: Option<String>,
    /// When to look at the sound device next.
    device_at_ms: u64,
    /// The last device error said.
    device_said: Option<String>,
    /// The device was lost and has not been opened since: its opening is said as "again".
    device_lost: bool,
    /// The SAP directory's cap was said.
    sap_full_said: bool,
    /// The last error said for each subscription's join.
    join_said: BTreeMap<u32, String>,
    events: Vec<StreamEvent>,
}

impl Pass {
    fn now_ms(&self) -> u64 {
        self.options.clock.now_ms()
    }

    /// An engine history line (subscription 0).
    fn say(&self, line: String) {
        lock(&self.core).say(unix_ms(), 0, line);
    }

    /// Says a line from the runner about a subscription, unless it is the last one said for it
    /// since an action for it last went through cleanly.
    fn say_for(&mut self, id: u32, line: String) {
        if self.join_said.get(&id) != Some(&line) {
            lock(&self.core).say(unix_ms(), id, line.clone());
            self.join_said.insert(id, line);
        }
    }

    /// Says a discovery error unless it was the last one said.
    fn say_browse(&mut self, line: String) {
        if self.browse_said.as_deref() != Some(line.as_str()) {
            self.say(line.clone());
            self.browse_said = Some(line);
        }
    }

    /// Discovery: started (or started again every RETRY_MS) and polled. The poll is the wait of a
    /// pass; without discovery a pass waits tick_ms.
    fn discover(&mut self) {
        if self.browser.is_none() && self.now_ms() >= self.browse_at_ms {
            match Browser::start(self.options.interface, &self.options.lookup) {
                Ok(browser) => {
                    if let Some(why) = browser.ravenna_unavailable() {
                        let line = format!("RAVENNA sessions are not looked for: {why}");
                        self.say_browse(line);
                    }
                    self.browser = Some(browser);
                }
                Err(e) => {
                    self.say_browse(format!("discovery could not start: {e}"));
                    self.browse_at_ms = self.now_ms() + RETRY_MS;
                }
            }
        }
        self.events.clear();
        let polled = match self.browser.as_mut() {
            Some(browser) => browser.poll(&mut self.events),
            None => {
                std::thread::sleep(Duration::from_millis(self.options.tick_ms));
                Ok(())
            }
        };
        if let Err(e) = polled {
            self.say_browse(format!("discovery: {e}"));
        }
        let dropped = self.browser.as_ref().map_or(0, Browser::sap_dropped);
        if dropped > 0 && !self.sap_full_said {
            self.sap_full_said = true;
            self.say(format!(
                "{} SAP sessions are held: new ones are not looked at until some go",
                paradiso::discovery::MAX_SESSIONS
            ));
        }
    }

    /// A failed sound device is dropped on the pass that sees it, and said; a missing one is
    /// opened every RETRY_MS.
    fn check_device(&mut self) {
        let now = self.now_ms();
        if let Some(why) = self.runner.drop_failed() {
            self.device_lost = true;
            let line = format!("output device lost: {why}");
            self.device_said = Some(line.clone());
            let mut core = lock(&self.core);
            core.say(unix_ms(), 0, line);
            core.device(now, unix_ms(), false);
        }
        if now < self.device_at_ms {
            return;
        }
        self.device_at_ms = now + RETRY_MS;
        let mut changed = false;
        let mut line = None;
        if self.runner.open_if_missing() {
            changed = true;
            let again = if self.device_lost { " again" } else { "" };
            self.device_lost = false;
            line = Some(match self.runner.outputs() {
                Some(n) => format!("output device opened{again}: {n} outputs"),
                None => format!("output device opened{again}"),
            });
        } else if let Some(why) = self
            .runner
            .device_error()
            .filter(|_| !self.runner.device_present())
        {
            line = Some(format!("no output device: {why}"));
        }
        if let Some(line) = line.filter(|l| self.device_said.as_ref() != Some(l)) {
            self.device_said = Some(line.clone());
            let mut core = lock(&self.core);
            core.say(unix_ms(), 0, line);
        }
        if changed {
            let now = self.now_ms();
            lock(&self.core).device(now, unix_ms(), true);
        }
    }

    fn once(&mut self) {
        self.discover();

        let (now, unix) = (self.now_ms(), unix_ms());
        let actions: Vec<(Action, Option<Vec<Option<u16>>>)> = {
            let mut core = lock(&self.core);
            take_events(&mut core, now, unix, &mut self.events);
            core.tick(now, unix);
            core.take_actions()
                .into_iter()
                .map(|action| {
                    let map = match &action {
                        Action::Join { id, .. } | Action::Refeed { id } => {
                            core.patch().feed_map(*id)
                        }
                        _ => None,
                    };
                    (action, map)
                })
                .collect()
        };

        for (action, map) in actions {
            let id = action_id(&action);
            let runner = &mut self.runner;
            let applied = match catch_unwind(AssertUnwindSafe(|| runner.apply(&action, map))) {
                Ok(applied) => applied,
                Err(panic) => {
                    let why = format!(
                        "the engine recovered from a fault: {}",
                        panic_text(panic.as_ref())
                    );
                    // Leaves nothing the resolver cannot mend: a failed join is joined again.
                    runner.abandon(&action, why.clone());
                    Err(why)
                }
            };
            match applied {
                Ok(()) => {
                    self.join_said.remove(&id);
                }
                Err(e) => self.say_for(id, e),
            }
        }

        self.report();
        // Lines from sessions started or feeds added in reports, said by the same rule.
        for (id, line) in self.runner.take_notes() {
            self.say_for(id, line);
        }
        self.runner.collect();
        self.check_device();

        let waiting = lock(&self.core).has_notices();
        if waiting {
            (self.notify)();
        }
    }

    /// Tells the core what the runner sees: each subscription's counts first, so that a gap
    /// still open when its report makes it missing ends with this pass's silence in it.
    fn report(&mut self) {
        let reports = self.runner.reports(local_now_ns());
        let samples = self.runner.take_samples();
        if !reports.is_empty() {
            let (now, unix) = (self.now_ms(), unix_ms());
            let mut core = lock(&self.core);
            for (id, sample) in &samples {
                core.sample(now, unix, *id, sample);
            }
            for (id, report) in reports {
                core.report(now, unix, id, report);
            }
        }
    }

    fn run(mut self, stop: &AtomicBool) {
        let (now, present) = (self.now_ms(), self.runner.device_present());
        lock(&self.core).device(now, unix_ms(), present);
        if let Some(why) = self.runner.device_error().filter(|_| !present) {
            let line = format!("no output device: {why}");
            self.say(line.clone());
            self.device_said = Some(line);
        }
        while !stop.load(Ordering::Relaxed) {
            if let Err(panic) = catch_unwind(AssertUnwindSafe(|| self.once())) {
                self.say(format!(
                    "the engine recovered from a fault: {}",
                    panic_text(panic.as_ref())
                ));
                std::thread::sleep(Duration::from_millis(self.options.tick_ms));
            }
        }
        // The last counts, read without starting anything, then the final ones said, before
        // the sessions stop. This last read feeds no core.report(): a change of the resolver's
        // state that only it would have shown (receiving to missing, say) goes unseen, and
        // the subscription's final counts are said as of the state seen last.
        let last = catch_unwind(AssertUnwindSafe(|| {
            let samples = self.runner.samples();
            let (now, unix) = (self.now_ms(), unix_ms());
            let mut core = lock(&self.core);
            for (id, sample) in &samples {
                core.sample(now, unix, *id, sample);
            }
            core.stopping(now, unix);
        }));
        if let Err(panic) = last {
            self.say(format!(
                "the engine recovered from a fault: {}",
                panic_text(panic.as_ref())
            ));
        }
        self.runner.stop_all();
    }
}

impl Engine {
    /// Starts the engine thread (named cielo-engine). `notify` is called, outside the core's
    /// lock, after each pass that leaves notices waiting in the core.
    pub fn start(
        core: Shared,
        runner: Runner,
        options: EngineOptions,
        notify: Box<dyn Fn() + Send>,
    ) -> io::Result<Engine> {
        let clock = options.clock;
        let stop = Arc::new(AtomicBool::new(false));
        let pass = Pass {
            core,
            runner,
            options,
            notify,
            browser: None,
            browse_at_ms: 0,
            browse_said: None,
            device_at_ms: RETRY_MS,
            device_said: None,
            device_lost: false,
            sap_full_said: false,
            join_said: BTreeMap::new(),
            events: Vec::new(),
        };
        let stopping = stop.clone();
        let thread = std::thread::Builder::new()
            .name("cielo-engine".into())
            .spawn(move || pass.run(&stopping))?;
        Ok(Engine {
            thread: Some(thread),
            stop,
            clock,
        })
    }

    /// The engine's clock (`EngineOptions::clock`): the `now_ms` its core is given.
    pub fn now_ms(&self) -> u64 {
        self.clock.now_ms()
    }

    /// Fades out, joins the thread.
    pub fn stop(self) {}
}

impl Drop for Engine {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

#[cfg(test)]
mod tests {
    use std::net::Ipv4Addr;
    use std::path::PathBuf;

    use cielo_core::core::Core;
    use cielo_core::patch::{MapEntry, PathEntry, Subscription};
    use cielo_core::resolve::{Fine, Report};
    use cielo_core::store::Store;
    use paradiso::browse::StreamEvent;
    use paradiso::discovery::Directory;
    use paradiso::proto::sap;
    use paradiso::proto::sdp::StreamInfo;
    use paradiso::ravenna::RavennaSession;

    use super::*;

    struct Dir(PathBuf);
    impl Dir {
        fn new(tag: &str) -> Dir {
            let d = std::env::temp_dir().join(format!("cielo-pass-{}-{tag}", std::process::id()));
            let _ = std::fs::remove_dir_all(&d);
            std::fs::create_dir_all(&d).unwrap();
            Dir(d)
        }
        fn core(&self, subs: &[Subscription]) -> Core {
            let mut core = Core::open(
                Store::at(self.0.join("patch.toml")),
                None,
                "Cielo test",
                None,
                (1..=2).map(|n| format!("Out {n}")).collect(),
                true,
                0,
                1_000,
            );
            for s in subs {
                core.add(0, 1_000, s.clone()).unwrap();
            }
            core.take_actions();
            core
        }
    }
    impl Drop for Dir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn sub(name: &str) -> Subscription {
        Subscription {
            id: 1,
            label: "Desk".into(),
            name: name.into(),
            identity: None,
            enabled: true,
            last_ptp: false,
            redundant_set: 0,
            map: vec![MapEntry {
                output: 1,
                channel: 1,
            }],
            paths: vec![PathEntry {
                endpoint: 1,
                sdp: None,
            }],
        }
    }

    const ORIGIN: Ipv4Addr = Ipv4Addr::new(192, 0, 2, 5);

    /// A SAP announcement of session 77, version `version`, its streams sent to `groups`.
    fn announce(name: &str, version: u32, groups: &[&str]) -> Vec<u8> {
        let mut text = format!("v=0\r\no=- 77 {version} IN IP4 {ORIGIN}\r\ns={name}\r\nt=0 0\r\n");
        for g in groups {
            text.push_str(&format!(
                "m=audio 5004 RTP/AVP 97\r\nc=IN IP4 {g}/32\r\na=rtpmap:97 L24/48000/2\r\na=ptime:1\r\n"
            ));
        }
        sap::write(false, sap::id_hash(&text), ORIGIN, &text)
    }

    fn joined(core: &mut Core) -> Vec<Ipv4Addr> {
        core.take_actions()
            .into_iter()
            .filter_map(|a| match a {
                Action::Join { stream, .. } => Some(stream.destination),
                _ => None,
            })
            .collect()
    }

    fn playing() -> Report {
        Report {
            joined: true,
            packet_age_ms: Some(1),
            playing: true,
            ptp: Some(false),
            ptp_locked: false,
            ptp_usable: false,
            stream_clock_why: Some(cielo_core::resolve::StreamClockWhy::Other),
            grandmaster_changed: false,
            failed: None,
            delay_ms: Some(2.0),
            counters: [0; 4],
        }
    }

    #[test]
    fn a_session_announced_again_at_a_new_group_is_followed_with_no_lost_event() {
        let d = Dir::new("moved");
        let mut core = d.core(&[sub("Stage")]);
        let mut directory = Directory::new();
        let mut events: Vec<StreamEvent> = directory
            .handle_packet(&announce("Stage", 1, &["239.69.7.1"]), 0)
            .map(StreamEvent::from_sap)
            .unwrap_or_default();
        take_events(&mut core, 100, 1_100, &mut events);
        assert_eq!(joined(&mut core), [Ipv4Addr::new(239, 69, 7, 1)]);
        core.report(200, 1_200, 1, playing());
        assert_eq!(core.state(1).unwrap().fine, Fine::Receiving);

        let mut events: Vec<StreamEvent> = directory
            .handle_packet(&announce("Stage", 2, &["239.69.7.2"]), 300)
            .map(StreamEvent::from_sap)
            .unwrap_or_default();
        assert!(
            events
                .iter()
                .all(|e| matches!(e, StreamEvent::Found { .. })),
            "{events:?}"
        );
        take_events(&mut core, 300, 1_300, &mut events);
        assert_eq!(joined(&mut core), [Ipv4Addr::new(239, 69, 7, 2)]);
        assert!(!core.state(1).unwrap().flags.name_conflict);
    }

    #[test]
    fn a_ravenna_session_listed_under_another_name_is_lost_by_its_key() {
        let d = Dir::new("ravenna");
        let mut core = d.core(&[]);
        let device = Ipv4Addr::new(192, 0, 2, 9);
        let mut directory = Directory::new();
        let sap_stream = directory
            .handle_packet(&announce("Channel One", 1, &["239.69.7.3"]), 0)
            .expect("added");
        let listed = RavennaSession {
            name: "Studio Mix".into(),
            address: device,
            port: 554,
            sdp: String::new(),
            streams: vec![StreamInfo {
                destination: Ipv4Addr::new(239, 69, 7, 4),
                ..sap_stream_info(&sap_stream)
            }],
        };
        let mut events = StreamEvent::from_ravenna(&listed);
        events.extend(StreamEvent::from_sap(sap_stream));
        take_events(&mut core, 0, 1_000, &mut events);
        core.add(10, 1_010, sub("Channel One")).unwrap();
        assert!(joined(&mut core).is_empty());
        assert_eq!(core.state(1).unwrap().fine, Fine::Conflict);

        let mut events = vec![StreamEvent::ravenna_lost("Studio Mix", device)];
        take_events(&mut core, 20, 1_020, &mut events);
        assert_eq!(joined(&mut core), [Ipv4Addr::new(239, 69, 7, 3)]);
    }

    fn sap_stream_info(event: &paradiso::discovery::Event) -> StreamInfo {
        match event {
            paradiso::discovery::Event::Added(s) | paradiso::discovery::Event::Removed(s) => {
                s.streams[0].clone()
            }
        }
    }

    #[test]
    fn the_second_stream_of_one_announcement_is_not_a_rival() {
        let d = Dir::new("two-paths");
        let mut core = d.core(&[sub("Stage")]);
        let mut directory = Directory::new();
        let mut events: Vec<StreamEvent> = directory
            .handle_packet(&announce("Stage", 1, &["239.69.7.5", "239.69.8.5"]), 0)
            .map(StreamEvent::from_sap)
            .unwrap_or_default();
        assert_eq!(events.len(), 2);
        take_events(&mut core, 0, 1_000, &mut events);
        assert_eq!(joined(&mut core), [Ipv4Addr::new(239, 69, 7, 5)]);
        assert!(events.is_empty(), "taken");
    }
}

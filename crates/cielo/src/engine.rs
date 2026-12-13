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

use cielo_core::core::{lock, Shared};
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
    }

    /// Looks at the sound device every RETRY_MS: a failed one is dropped, a missing one opened.
    fn check_device(&mut self) {
        let now = self.now_ms();
        if now < self.device_at_ms {
            return;
        }
        self.device_at_ms = now + RETRY_MS;
        let changed = self.runner.check_device();
        let present = self.runner.device_present();
        let line = match (changed, present, self.runner.device_error()) {
            (true, true, _) => Some(match self.runner.outputs() {
                Some(n) => format!("output device opened: {n} outputs"),
                None => "output device opened".to_string(),
            }),
            (_, false, Some(why)) => Some(format!("no output device: {why}")),
            _ => None,
        };
        if let Some(line) = line.filter(|l| self.device_said.as_ref() != Some(l)) {
            self.device_said = Some(line.clone());
            let mut core = lock(&self.core);
            core.say(unix_ms(), 0, line);
        }
        if changed {
            let now = self.now_ms();
            lock(&self.core).device(now, unix_ms(), present);
        }
    }

    fn once(&mut self) {
        self.discover();

        let (now, unix) = (self.now_ms(), unix_ms());
        let actions: Vec<(Action, Option<Vec<Option<u16>>>)> = {
            let mut core = lock(&self.core);
            for event in self.events.drain(..) {
                match event {
                    StreamEvent::Found { stream, from, .. } => core.found(
                        now,
                        unix,
                        Sighting {
                            stream,
                            from,
                            identity: None,
                        },
                    ),
                    StreamEvent::Lost { name, from, .. } => core.lost(now, unix, &name, from),
                }
            }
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

        let reports = self.runner.reports(local_now_ns());
        if !reports.is_empty() {
            let (now, unix) = (self.now_ms(), unix_ms());
            let mut core = lock(&self.core);
            for (id, report) in reports {
                core.report(now, unix, id, report);
            }
        }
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

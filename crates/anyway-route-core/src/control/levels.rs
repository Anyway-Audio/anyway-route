// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

//! The engine's levels on its AES70 face: asked for while a controller watches, and told ten
//! times a second whatever the channels (docs/design/live-levels.md).

use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use anyway_control_device::Device;
use anyway_control_face::meters::{MeterFrame, Meters, PERIOD_MS};
use anyway_control_net::device::DeviceHandle;

use super::{announce, CoreCell};
use crate::core::lock;
use crate::levels::{LevelPlan, LevelSource};

/// How often it looks whether somebody watches, while nobody does.
const IDLE: Duration = Duration::from_millis(250);
const WATCHED: Duration = Duration::from_millis(PERIOD_MS);

/// The meters on the device, and who measures for them.
pub(super) struct LevelFace {
    told: Arc<Mutex<Told>>,
    source: Box<dyn LevelSource>,
}

/// The meters and the plan they were last told in.
struct Told {
    meters: Meters,
    plan: LevelPlan,
}

impl Told {
    /// Tells `frame`, measured to `plan`, and says whether somebody watches. The endpoints are
    /// told first: a list is by position, so a level must never come in an order its subscriber
    /// has not been told. A frame measured to another plan than the patch's now is told as not
    /// measured, and nothing is told while a notice still waits.
    fn step(
        &mut self,
        dev: &mut Device,
        face: &anyway_control_face::Face,
        cell: &CoreCell,
        measured: Option<(LevelPlan, MeterFrame)>,
    ) -> bool {
        if lock(&cell.core).has_notices() {
            announce(dev, face, cell);
        }
        let now_ms = (cell.clock)().0;
        let plan = {
            let core = lock(&cell.core);
            (!core.has_notices()).then(|| LevelPlan::of(core.patch()))
        };
        if let Some(plan) = plan {
            let measured = measured.filter(|(of, _)| *of == plan);
            // (That the watching ended needs no telling: `watched` makes the values unknown.)
            if measured.is_some() || plan != self.plan {
                let frame = measured.map_or_else(|| plan.unmeasured(), |(_, frame)| frame);
                // No object number left for a sensor: the lists stay as they were.
                if self.meters.refresh(dev, now_ms, &frame).is_ok() {
                    self.plan = plan;
                }
            }
        }
        self.meters.watched(dev, now_ms)
    }
}

impl LevelFace {
    /// Adds the meters to `device`; None if it has some already.
    pub(super) fn build(device: &mut Device, source: Box<dyn LevelSource>) -> Option<LevelFace> {
        let meters = Meters::build(device).ok()?;
        Some(LevelFace {
            told: Arc::new(Mutex::new(Told {
                meters,
                plan: LevelPlan::default(),
            })),
            source,
        })
    }

    /// Runs until the server stops.
    pub(super) async fn run(
        self,
        device: DeviceHandle,
        face: anyway_control_face::Face,
        cell: CoreCell,
    ) {
        let LevelFace { told, mut source } = self;
        let mut watched = false;
        let mut every = tokio::time::interval(WATCHED);
        every.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
        loop {
            let mut measured = None;
            if watched {
                every.tick().await;
                let plan = LevelPlan::of(lock(&cell.core).patch());
                // Off the server's thread: a wide patch is a few ms of reading.
                let read = tokio::task::spawn_blocking(move || {
                    let frame = source.read(&plan);
                    (source, plan, frame)
                });
                let Ok((back, plan, frame)) = read.await else {
                    // The reader faulted: every sensor would go on as last told.
                    source = Box::new(Nothing);
                    continue;
                };
                source = back;
                measured = Some((plan, frame));
            }
            let (told, cell) = (told.clone(), cell.clone());
            let now = device
                .with(move |d| {
                    let mut told = told.lock().unwrap_or_else(PoisonError::into_inner);
                    told.step(d, &face, &cell, measured)
                })
                .await;
            // The server has stopped.
            let Some(now) = now else {
                break;
            };
            if now != watched {
                source.watch(now);
                watched = now;
                every.reset();
                if !now {
                    continue;
                }
            }
            if !watched {
                tokio::time::sleep(IDLE).await;
            }
        }
        source.watch(false);
    }
}

/// In the place of a reader that faulted: nothing is measured.
struct Nothing;

impl LevelSource for Nothing {
    fn watch(&mut self, _: bool) {}
    fn read(&mut self, plan: &LevelPlan) -> MeterFrame {
        plan.unmeasured()
    }
}

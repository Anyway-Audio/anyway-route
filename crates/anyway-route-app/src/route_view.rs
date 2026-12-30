// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

//! The screens: anyway-route-core's view of the devices as one object, [`RouteView`], whose
//! methods return the core's serde JSON, the same the routing page's module returns
//! (`tools/anyway-route-page`). A bad input gives `{"error": "..."}`, never a panic. Also the
//! words of the phone's own link and ears.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use anyway_route_core::view::matrix::{self, ListenOptions, Matrix, MatrixOptions};
use anyway_route_core::view::status::{Status, StatusKind};
use anyway_route_core::view::trace_view::TraceViewOptions;
use anyway_route_core::view::tree::TreeOptions;
use anyway_route_core::view::{
    address_host, alerts, clock_page, dante_found, dante_key, device_page, display_name, fold,
    location, lock, sample, trace, trace_view, tree, Device,
};
use serde::de::DeserializeOwned;
use serde::Serialize;
use serde_json::{json, Value};

#[cfg(any(feature = "listen", test))]
use crate::api::{Ear, ListenEarReport, ListenReport, ListenSource, ListenTiming};

fn error(why: impl std::fmt::Display) -> String {
    json!({ "error": why.to_string() }).to_string()
}

fn to_json(v: &impl Serialize) -> String {
    serde_json::to_string(v).unwrap_or_else(error)
}

fn read<T: DeserializeOwned>(json: &str) -> Result<T, String> {
    serde_json::from_str(json).map_err(|e| e.to_string())
}

/// "locked", "edit" or "direct".
pub(crate) fn mode_of(mode: &str) -> Result<lock::Mode, String> {
    serde_json::from_value(Value::from(mode)).map_err(|e| e.to_string())
}

/// What was tapped, from its JSON.
pub(crate) fn target_of(json: &str) -> Result<lock::Target, String> {
    read(json)
}

fn set(keys: Vec<String>) -> BTreeSet<String> {
    keys.into_iter().collect()
}

/// The matrix the phone draws: by location, its devices split by kind.
pub(crate) fn drawn(devices: &[Device], listen: Option<ListenOptions>) -> Matrix {
    matrix::matrix(
        devices,
        &MatrixOptions {
            by_location: true,
            split_kind: true,
            home: None,
            listen,
        },
    )
}

/// The routing view of the devices as they stood when it was made: their matrix, built once.
pub struct RouteView {
    /// Shared by a view and the views focused from it.
    pub(crate) devices: Arc<Vec<Device>>,
    /// The same with every device ID as it is said: which device each is, to the lock
    /// ([`crate::take::Lock`]), as it is when a take asks. In `devices` only the first that says one
    /// has it ([`crate::control::Control::snapshot`]).
    pub(crate) asked: Arc<Vec<Device>>,
    pub(crate) matrix: Matrix,
    /// By id of a device that is connected and does not answer: the line that says so.
    old: Arc<BTreeMap<String, String>>,
    /// Where each device is, by id.
    at: Arc<BTreeMap<String, String>>,
    /// By device: the connection since which another may answer for it ([`crate::take::Lock`]).
    pub(crate) moves: Arc<BTreeMap<String, u64>>,
    /// Whether any device is connected and answers ([`crate::take::Lock`]).
    pub(crate) live: bool,
}

impl RouteView {
    pub(crate) fn of(devices: Vec<Device>, listen: ListenOptions) -> Arc<RouteView> {
        RouteView::of_old(
            (devices, BTreeMap::new(), BTreeMap::new()),
            listen,
            BTreeMap::new(),
            BTreeMap::new(),
        )
    }

    /// [`RouteView::of`] where the devices in `old` do not answer, each with the line that says
    /// so: their routes are shown as they were, and no state of them. The first three are the
    /// snapshot's ([`crate::control::Control::snapshot_and_twins`]). `at`: where each
    /// is, which its id does not say of one that has moved.
    pub(crate) fn of_old(
        (mut devices, twins, moves): crate::control::Snapshot,
        listen: ListenOptions,
        old: BTreeMap<String, String>,
        at: BTreeMap<String, String>,
    ) -> Arc<RouteView> {
        for d in devices.iter_mut().filter(|d| old.contains_key(&d.id)) {
            d.states.clear();
            d.statuses.clear();
        }
        let mut matrix = drawn(&devices, Some(listen));
        let of = |col: &str| {
            let device = col.split('\u{1}').nth(1)?;
            old.get(device)
        };
        let routes = matrix.routes.values_mut().flatten();
        for (status, line) in routes.filter_map(|(col, s)| Some((s, of(col)?))) {
            *status = Status {
                kind: StatusKind::Unknown,
                words: crate::words::NOT_ANSWERING.to_string(),
                reason: line.clone(),
                heard_ms: None,
            };
        }
        let live = devices
            .iter()
            .any(|d| d.reachable && !old.contains_key(&d.id));
        let devices = Arc::new(devices);
        let mut asked = Arc::clone(&devices);
        if !twins.is_empty() {
            for d in Arc::make_mut(&mut asked) {
                if let (Some(aid), Some(info)) = (twins.get(&d.id), &mut d.info) {
                    info.aid = *aid;
                }
            }
        }
        Arc::new(RouteView {
            devices,
            asked,
            matrix,
            old: Arc::new(old),
            at: Arc::new(at),
            moves: Arc::new(moves),
            live,
        })
    }
}

impl RouteView {
    /// The view of the mockups' sample system.
    pub fn sample() -> Arc<RouteView> {
        let (devices, listen) = sample::mockup_devices();
        RouteView::of(devices, listen)
    }

    /// The matrix.
    pub fn matrix(&self) -> String {
        to_json(&self.matrix)
    }

    /// The rows as drawn with `folds` closed.
    pub fn rows(&self, folds: Vec<String>) -> String {
        to_json(&fold::drawn_rows(&self.matrix, &set(folds)))
    }

    /// The columns as drawn with `folds` closed.
    pub fn columns(&self, folds: Vec<String>) -> String {
        to_json(&fold::drawn_columns(&self.matrix, &set(folds)))
    }

    /// Whether anything is on, and any problem, among the crossings of `rows` and `cols`.
    pub fn summary(&self, rows: Vec<String>, cols: Vec<String>) -> String {
        to_json(&fold::summary(&self.matrix, &rows, &cols))
    }

    /// The view focused on one device (a new view).
    pub fn focus(&self, device: String) -> Arc<RouteView> {
        Arc::new(RouteView {
            devices: Arc::clone(&self.devices),
            asked: Arc::clone(&self.asked),
            matrix: fold::focus(&self.matrix, &device),
            old: Arc::clone(&self.old),
            at: Arc::clone(&self.at),
            moves: Arc::clone(&self.moves),
            live: self.live,
        })
    }

    /// The trace from `from_json` (a `TraceFrom`) in the phone's words.
    pub fn trace_view(&self, from_json: String) -> String {
        match read::<trace::TraceFrom>(&from_json) {
            Ok(from) => to_json(&trace_view::trace_view(
                &self.matrix,
                &self.devices,
                &from,
                &TraceViewOptions { phone: true },
            )),
            Err(e) => error(e),
        }
    }

    /// The tree; `options_json`: `TreeOptions`.
    pub fn tree(&self, options_json: String) -> String {
        match read::<TreeOptions>(&options_json) {
            Ok(o) => to_json(&tree::tree(&self.matrix, &self.devices, &o)),
            Err(e) => error(e),
        }
    }

    /// What a tap on `target_json` (a `Target`) means in `mode` ("locked", "edit" or "direct").
    /// A plan is named by its device, with the other outputs it starts (`also`):
    /// `MobileCore::act` carries it out, or in Edit plans it for TAKE.
    pub fn tap(&self, mode: String, target_json: String) -> String {
        let asked = mode_of(&mode).and_then(|m| Ok((m, target_of(&target_json)?)));
        let (mode, target) = match asked {
            Ok(a) => a,
            Err(e) => return error(e),
        };
        match lock::tap(&self.matrix, &self.devices, mode, &target) {
            lock::Tap::Plan { device, also, .. } => {
                json!({ "type": "plan", "device": device, "also": also })
            }
            lock::Tap::Edit => json!({ "type": "edit" }),
            lock::Tap::Open { open } => json!({ "type": "open", "open": open }),
            lock::Tap::Listen { ear, source } => {
                json!({ "type": "listen", "ear": ear, "source": source })
            }
            lock::Tap::Nothing { why } => json!({ "type": "nothing", "why": why }),
        }
        .to_string()
    }

    /// The crossing of `row` and `col` in words; None when either is no longer there.
    pub fn crossing(&self, mode: String, row: String, col: String) -> Option<String> {
        match mode_of(&mode) {
            Ok(mode) => {
                lock::crossing(&self.matrix, &self.devices, mode, &row, &col).map(|c| to_json(&c))
            }
            Err(e) => Some(error(e)),
        }
    }

    /// Every engine's alerts, fail first, then newest.
    pub fn alerts(&self) -> String {
        to_json(&alerts::alert_list(&self.devices))
    }

    /// The clock page (`clock_page::ClockPage`): whether everyone keeps one time, who leads, who
    /// follows and how far off, and who does not say. A device that does not answer says nothing.
    pub fn clocks(&self) -> String {
        to_json(&clock_page::clock_page(
            &self.devices,
            |id| self.old.contains_key(id),
            true,
        ))
    }

    /// Engine `id` opened; None for a device that is no engine.
    pub fn device_page(&self, id: String) -> Option<String> {
        let mut page = device_page::device_page(&self.matrix, &self.devices, &id)?;
        if let Some(line) = self.old.get(&id) {
            let state = page.facts.iter_mut().filter(|f| f.label == "State");
            state.for_each(|f| (f.value, f.problem) = (line.clone(), false));
        }
        if let Some(at) = self.at.get(&id) {
            let address = page.facts.iter_mut().filter(|f| f.label == "Address");
            address.for_each(|f| f.value = at.clone());
        }
        page.facts = device_page::told(std::mem::take(&mut page.facts));
        Some(to_json(&page))
    }

    /// What to offer while a location is typed for device `except`.
    pub fn location_suggest(&self, except: String, typed: String) -> String {
        to_json(&location::suggest(&self.devices, &except, &typed))
    }

    /// The near-duplicate question for what is typed; None when there is none to ask.
    pub fn location_question(&self, except: String, typed: String) -> Option<String> {
        location::question(&self.devices, &except, &typed).map(|q| to_json(&q))
    }

    /// Whose each row and column is (`lock::Owners`): a crossing is a device's own send on
    /// its own receive when its row's and its column's are the same.
    pub fn owners(&self) -> String {
        to_json(&lock::owners(&self.matrix, &self.devices))
    }

    /// The matrix's devices, each once, as "From here" and the focus offer them.
    pub fn devices(&self) -> String {
        to_json(&fold::devices(&self.matrix))
    }

    /// Why device `id` has no page (`device_page::NoPage`); None when it has one.
    pub fn no_page(&self, id: String) -> Option<String> {
        if let Some(words) = self.of_dante(&id) {
            let kind = device_page::NoPageKind::Dante;
            return Some(to_json(&device_page::NoPage { kind, words }));
        }
        device_page::no_page(&self.devices, &id).map(|p| to_json(&p))
    }

    /// What to say of `id` where it is a Dante line's column, or a Dante device that an engine which
    /// does Dante lines has found; None for any other.
    fn of_dante(&self, id: &str) -> Option<String> {
        let mut columns = self.matrix.receives.iter().flat_map(|l| &l.devices);
        let is_line = |b: &matrix::ColBlock| b.kind == matrix::BlockKind::Line;
        if let Some(d) = columns.find(|d| d.key == id && d.blocks.iter().any(is_line)) {
            return Some(crate::words::on_a_line(&d.name));
        }
        let name = dante_found(&self.devices)
            .into_iter()
            .find(|x| x.id == id)?;
        let name = display_name(&name.name);
        let (mut can, mut has) = (false, false);
        for d in self.devices.iter().filter(|d| d.reachable) {
            let Some(lines) = &d.dante else { continue };
            can = true;
            let its = d
                .devices_found
                .iter()
                .filter(|f| f.aid != [0; 16] && dante_key(address_host(&f.address)) == id);
            for f in its {
                has |= lines.lines.iter().any(|l| l.receiver.device_id == f.aid);
            }
        }
        match (can, has) {
            (_, true) => Some(crate::words::on_a_line(&name)),
            (true, false) => Some(crate::words::no_line(&name)),
            (false, false) => None,
        }
    }
}

/// How every screen opens: "locked".
pub fn lock_default() -> String {
    crate::take::Lock::new().mode()
}

/// The phone's link in a word.
#[cfg(any(feature = "listen", test))]
pub(crate) fn link_word(reachable: bool, searching: bool) -> &'static str {
    if reachable {
        "Live"
    } else if searching {
        "Searching"
    } else {
        "No devices"
    }
}

/// An ear's receive as the matrix and the trace say a state.
#[cfg(any(feature = "listen", test))]
pub(crate) fn listen_status(e: &ListenEarReport) -> Status {
    let state = e.stats.state.as_str();
    let (kind, words) = if e.stats.unheard {
        // The state then says why nothing is heard.
        (StatusKind::NoSound, state.to_string())
    } else if state == "playing" {
        (StatusKind::Playing, "Playing".to_string())
    } else {
        let mut letters = state.chars();
        let words = letters.next().map_or_else(String::new, |first| {
            first.to_uppercase().chain(letters).collect()
        });
        (StatusKind::Unknown, words)
    };
    Status {
        kind,
        words,
        reason: String::new(),
        heard_ms: None,
    }
}

/// What an ear plays: `stream` (the name of `source`'s stream as shown) and the channel, then
/// the input its sender carries there, when an engine says.
#[cfg(any(feature = "listen", test))]
pub(crate) fn heard_label(devices: &[Device], stream: &str, source: &ListenSource) -> String {
    let said = format!("{stream} {}", source.channel);
    // A stream's key: its destination and its name as the network gives it.
    let Some((destination, name)) = source.stream.split_once('|') else {
        return said;
    };
    let from = trace::TraceFrom::Send {
        name: name.to_string(),
        destination: destination.to_string(),
        channel: source.channel,
    };
    let input = trace::trace(&drawn(devices, None), devices, &from)
        .lines
        .into_iter()
        .flatten()
        .find(|step| step.kind == trace::StepKind::Input);
    match input {
        Some(i) => format!("{said} {}", i.label),
        None => said,
    }
}

/// How the two ears are timed, in a sentence; "" with one ear. `label` names what an ear
/// plays, `stream` a stream.
#[cfg(any(feature = "listen", test))]
pub(crate) fn listen_note(
    r: &ListenReport,
    label: impl Fn(&ListenSource) -> String,
    stream: impl Fn(&str) -> String,
) -> String {
    let (Some(left), Some(right)) = (&r.left, &r.right) else {
        return String::new();
    };
    let apart = || {
        format!(
            "Listen {} plays {}, a stream of its own",
            Ear::Right.side(),
            label(&right.source)
        )
    };
    match &r.timing {
        ListenTiming::SharedClock => {
            format!("{}, kept in step with {}.", apart(), Ear::Left.side())
        }
        ListenTiming::ByArrival { why } => format!("{}, played by arrival: {why}.", apart()),
        ListenTiming::OneStream => format!("Both ears play {}.", stream(&left.source.stream)),
        ListenTiming::Silent | ListenTiming::OneEar => String::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::api::{ListenEarReport, ListenStats};
    use crate::{ListenSource, ListenTiming};
    use serde_json::Value;

    fn value(json: &str) -> Value {
        serde_json::from_str(json).unwrap()
    }

    /// The key of the row of Stage 1-8 channel 8.
    fn vox_row(v: &RouteView) -> String {
        let m = value(&v.matrix());
        let mut found = Vec::new();
        for l in m["sends"].as_array().unwrap() {
            for d in l["devices"].as_array().unwrap() {
                for g in d["groups"].as_array().unwrap() {
                    if g["name"] != "Stage 1-8" {
                        continue;
                    }
                    for c in g["channels"].as_array().unwrap() {
                        if c["n"] == 8 {
                            found.push(c["key"].as_str().unwrap().to_string());
                        }
                    }
                }
            }
        }
        assert_eq!(found.len(), 1);
        found.remove(0)
    }

    const LEFT: &str = "o\u{1}\u{2}listen\u{1}1";

    /// The sample's clocks, which the app's sample view shows.
    #[test]
    fn the_samples_clocks_are_a_page() {
        let page: Value = serde_json::from_str(&RouteView::sample().clocks()).unwrap();
        assert_eq!(page["title"], "Everyone is in step");
        assert_eq!(page["clocks"][0]["follow"][1]["off"], "12 µs");
    }

    #[test]
    fn the_sample_view_draws_listen_first_and_its_json_is_the_cores() {
        let v = RouteView::sample();
        let cols = value(&v.columns(vec![]));
        assert_eq!(cols[0]["type"], "channel");
        assert_eq!(cols[0]["device"], "\u{2}listen");
        let c = value(
            &v.crossing("locked".into(), vox_row(&v), LEFT.into())
                .unwrap(),
        );
        let iso = anyway_route_core::view::isolated;
        let from = format!(
            "{} · {} · 8 {}",
            iso("Stagebox A"),
            iso("Stage 1-8"),
            iso("Vox")
        );
        assert_eq!(c["from"], from);
        assert_eq!(c["then"], "playing · let go to trace");
    }

    #[test]
    fn a_view_of_heard_streams_lists_their_rows() {
        let (devices, mut listen) = sample::mockup_devices();
        listen.heard = vec![crate::StreamRow {
            id: "239.1.2.3:5004|Lobby feed".into(),
            name: "Lobby feed".into(),
            display_name: "Lobby feed".into(),
            origin: String::new(),
            format: String::new(),
            channels: 2,
            stale: false,
            off: false,
        }];
        let m = value(&RouteView::of(devices, listen).matrix());
        let group = m["sends"]
            .as_array()
            .unwrap()
            .iter()
            .flat_map(|l| l["devices"].as_array().unwrap())
            .filter(|d| d["name"] == "Not found")
            .flat_map(|d| d["groups"].as_array().unwrap())
            .find(|g| g["name"] == "Lobby feed")
            .expect("the heard stream's group");
        assert_eq!(group["channels"].as_array().unwrap().len(), 2);
    }

    #[test]
    fn a_tap_says_what_it_would_do() {
        let v = RouteView::sample();
        let cell = serde_json::json!({ "type": "cell", "row": vox_row(&v), "col": LEFT });
        let locked = value(&v.tap("locked".into(), cell.to_string()));
        assert_eq!(locked["type"], "open");
        assert_eq!(locked["open"]["type"], "trace");
        // The phone's own ears wait for TAKE too.
        assert_eq!(
            value(&v.tap("edit".into(), cell.to_string()))["type"],
            "edit"
        );
        let ear = value(&v.tap("direct".into(), cell.to_string()));
        assert_eq!(ear["type"], "listen");
        assert_eq!(ear["ear"], "left");
        assert_eq!(ear["source"]["channel"], 8);
        // A crossing of an engine: the engine, without the calls.
        let m = value(&v.matrix());
        let col = m["receives"]
            .as_array()
            .unwrap()
            .iter()
            .flat_map(|l| l["devices"].as_array().unwrap())
            .find(|d| d["key"] == "lobby")
            .unwrap()["blocks"][0]["channels"][0]["key"]
            .clone();
        let cell = serde_json::json!({ "type": "cell", "row": vox_row(&v), "col": col });
        assert_eq!(
            value(&v.tap("direct".into(), cell.to_string())),
            serde_json::json!({ "type": "plan", "device": "lobby", "also": "" })
        );
        assert_eq!(
            value(&v.tap("edit".into(), cell.to_string())),
            serde_json::json!({ "type": "edit" })
        );
        assert!(v.tap("unlocked".into(), cell.to_string()).contains("error"));
    }

    #[test]
    fn every_screen_has_its_json() {
        let v = RouteView::sample();
        assert!(value(&v.matrix())["sends"].is_array());
        assert!(value(&v.rows(vec![])).is_array());
        assert_eq!(
            value(&v.summary(vec![vox_row(&v)], vec![LEFT.into()]))["on"],
            true
        );
        let from = serde_json::json!({ "type": "listen", "ear": "left" });
        assert!(value(&v.trace_view(from.to_string()))["sections"].is_array());
        assert!(value(&v.tree("{}".into()))["locations"].is_array());
        assert_eq!(
            value(&v.alerts())[0]["text"],
            "Console mix: no sound arriving"
        );
        assert_eq!(value(&v.device_page("amp".into()).unwrap())["id"], "amp");
        assert_eq!(v.device_page("nothing".into()), None);
        assert_eq!(v.crossing("locked".into(), "x".into(), "y".into()), None);
        assert!(value(&v.location_suggest("amp".into(), "F".into())).is_array());
        assert_eq!(v.location_question("amp".into(), "House".into()), None);
        assert!(v
            .location_question("amp".into(), "house".into())
            .is_some_and(|q| q.contains("\"take\"")));
        let focused = value(&v.focus("lobby".into()).matrix());
        let receivers: Vec<&Value> = focused["receives"]
            .as_array()
            .unwrap()
            .iter()
            .flat_map(|l| l["devices"].as_array().unwrap())
            .collect();
        assert_eq!(receivers.len(), 1);
        assert_eq!(receivers[0]["key"], "lobby");
    }

    #[test]
    fn the_owners_the_devices_and_a_missing_page_are_the_cores() {
        let v = RouteView::sample();
        let o = value(&v.owners());
        // Laptop's own send row is its own; every column names its engine.
        let laptop_rows = o["rows"]
            .as_object()
            .unwrap()
            .values()
            .filter(|d| *d == "l")
            .count();
        assert!(laptop_rows > 0);
        assert_eq!(o["cols"][LEFT], "\u{2}listen");
        let keys: Vec<String> = value(&v.devices())
            .as_array()
            .unwrap()
            .iter()
            .map(|d| d["key"].as_str().unwrap().to_string())
            .collect();
        assert!(keys.contains(&"lobby".to_string()));
        assert!(!keys.iter().any(|k| k.starts_with('\u{2}')));
        assert_eq!(v.no_page("amp".into()), None);
        assert_eq!(
            value(&v.no_page("gone".into()).unwrap()),
            serde_json::json!({ "kind": "gone", "words": "This device is gone" })
        );
    }

    #[test]
    fn a_bad_target_is_an_error_in_json_not_a_panic() {
        let v = RouteView::sample();
        assert!(v.tap("locked".into(), "{".into()).contains("\"error\""));
        assert!(v.tap("ajar".into(), "{}".into()).contains("\"error\""));
        assert!(v.trace_view("{".into()).contains("\"error\""));
        assert!(v.tree("[".into()).contains("\"error\""));
        assert!(v
            .crossing("ajar".into(), "x".into(), "y".into())
            .is_some_and(|c| c.contains("\"error\"")));
    }

    #[test]
    fn every_screen_opens_locked() {
        assert_eq!(lock_default(), "locked");
    }

    #[test]
    fn the_link_is_live_then_searching_then_no_devices() {
        assert_eq!(link_word(true, true), "Live");
        assert_eq!(link_word(true, false), "Live");
        assert_eq!(link_word(false, true), "Searching");
        assert_eq!(link_word(false, false), "No devices");
    }

    fn ear(ear: Ear, stream: &str, state: &str, unheard: bool) -> ListenEarReport {
        ListenEarReport {
            ear,
            source: ListenSource {
                stream: stream.into(),
                channel: 1,
            },
            stats: ListenStats {
                state: state.into(),
                unheard,
                received: 0,
                lost: 0,
                late: 0,
                duplicated: 0,
                reordered: 0,
                dropouts: 0,
                underrun_frames: 0,
                resyncs: 0,
                jitter_ms: f64::NAN,
                longest_dropout_ms: f64::NAN,
                delay_ms: f64::NAN,
                margin_ms: f64::NAN,
                rate_correction_ppm: f64::NAN,
            },
        }
    }

    #[test]
    fn an_ears_state_is_a_status() {
        let s = listen_status(&ear(Ear::Left, "a", "playing", false));
        assert_eq!((s.kind, s.words.as_str()), (StatusKind::Playing, "Playing"));
        let why = "not heard: the stream is not being sent";
        let s = listen_status(&ear(Ear::Left, "a", why, true));
        assert_eq!((s.kind, s.words.as_str()), (StatusKind::NoSound, why));
        let s = listen_status(&ear(Ear::Left, "a", "starting", false));
        assert_eq!(
            (s.kind, s.words.as_str()),
            (StatusKind::Unknown, "Starting")
        );
    }

    #[test]
    fn what_an_ear_plays_is_named_with_the_senders_input() {
        let (devices, listen) = sample::mockup_devices();
        let right = ListenSource {
            stream: listen.columns[1].current.clone().unwrap().stream,
            channel: 2,
        };
        assert_eq!(
            heard_label(&devices, "Console mix", &right),
            "Console mix 2 Main R"
        );
        // No engine says what it carries: the stream and its channel.
        let unknown = ListenSource {
            stream: "239.0.0.9:5004|Elsewhere".into(),
            channel: 1,
        };
        assert_eq!(heard_label(&devices, "Elsewhere", &unknown), "Elsewhere 1");
    }

    #[test]
    fn the_note_says_how_the_two_ears_are_timed() {
        let report = |timing, right: Option<&str>| ListenReport {
            left: Some(ear(Ear::Left, "a", "playing", false)),
            right: right.map(|s| ear(Ear::Right, s, "playing", false)),
            timing,
        };
        let label = |_: &ListenSource| "Console mix 2 Main R".to_string();
        let stream = |_: &str| "Stage 1-8".to_string();
        let note = |r: &ListenReport| listen_note(r, label, stream);
        assert_eq!(
            note(&report(ListenTiming::SharedClock, Some("b"))),
            "Listen Right plays Console mix 2 Main R, a stream of its own, kept in step with Left."
        );
        let why = "the streams are not timed by one clock";
        assert_eq!(
            note(&report(ListenTiming::ByArrival { why: why.into() }, Some("b"))),
            format!("Listen Right plays Console mix 2 Main R, a stream of its own, played by arrival: {why}.")
        );
        assert_eq!(
            note(&report(ListenTiming::OneStream, Some("a"))),
            "Both ears play Stage 1-8."
        );
        assert_eq!(note(&report(ListenTiming::OneEar, None)), "");
    }
}

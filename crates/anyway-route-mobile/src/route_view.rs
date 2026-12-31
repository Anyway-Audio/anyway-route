// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

//! The screens ([`anyway_route_app::route_view`]), for Swift.

use std::sync::Arc;

/// The routing view of the devices as they stood when it was made: their matrix, built once.
#[derive(uniffi::Object)]
pub struct RouteView(pub(crate) Arc<anyway_route_app::RouteView>);

#[uniffi::export]
impl RouteView {
    /// The view of the mockups' sample system.
    #[uniffi::constructor]
    pub fn sample() -> Arc<RouteView> {
        Arc::new(RouteView(anyway_route_app::RouteView::sample()))
    }

    /// The matrix.
    pub fn matrix(&self) -> String {
        self.0.matrix()
    }

    /// The rows as drawn with `folds` closed.
    pub fn rows(&self, folds: Vec<String>) -> String {
        self.0.rows(folds)
    }

    /// The columns as drawn with `folds` closed.
    pub fn columns(&self, folds: Vec<String>) -> String {
        self.0.columns(folds)
    }

    /// Whether anything is on, and any problem, among the crossings of `rows` and `cols`.
    pub fn summary(&self, rows: Vec<String>, cols: Vec<String>) -> String {
        self.0.summary(rows, cols)
    }

    /// The view focused on one device (a new view).
    pub fn focus(&self, device: String) -> Arc<RouteView> {
        Arc::new(RouteView(self.0.focus(device)))
    }

    /// The trace from `from_json` (a `TraceFrom`) in the phone's words.
    pub fn trace_view(&self, from_json: String) -> String {
        self.0.trace_view(from_json)
    }

    /// The tree; `options_json`: `TreeOptions`.
    pub fn tree(&self, options_json: String) -> String {
        self.0.tree(options_json)
    }

    /// What a tap on `target_json` (a `Target`) means in `mode` ("locked", "edit" or "direct").
    /// A plan is named by its device, with the other outputs it starts (`also`):
    /// `MobileCore::act` carries it out, or in Edit plans it for TAKE.
    pub fn tap(&self, mode: String, target_json: String) -> String {
        self.0.tap(mode, target_json)
    }

    /// The crossing of `row` and `col` in words; None when either is no longer there.
    pub fn crossing(&self, mode: String, row: String, col: String) -> Option<String> {
        self.0.crossing(mode, row, col)
    }

    /// Every engine's alerts, fail first, then newest.
    pub fn alerts(&self) -> String {
        self.0.alerts()
    }

    /// The Listen page, as JSON (`ListenPage`): the channels and stereo pairs that this phone can
    /// play, each with what a press gives each ear (`left`, `right`), and what plays now.
    pub fn listen_page(&self) -> String {
        self.0.listen_page()
    }

    /// The clock page, as JSON (`ClockPage`): whether everyone keeps one time, who leads, who
    /// follows and how far off, and who does not say. Every word of it is in it, headings too.
    pub fn clocks(&self) -> String {
        self.0.clocks()
    }

    /// Engine `id` opened; None for a device that is no engine.
    pub fn device_page(&self, id: String) -> Option<String> {
        self.0.device_page(id)
    }

    /// What to offer while a location is typed for device `except`.
    pub fn location_suggest(&self, except: String, typed: String) -> String {
        self.0.location_suggest(except, typed)
    }

    /// The near-duplicate question for what is typed; None when there is none to ask.
    pub fn location_question(&self, except: String, typed: String) -> Option<String> {
        self.0.location_question(except, typed)
    }

    /// Whose each row and column is (`lock::Owners`): a crossing is a device's own send on
    /// its own receive when its row's and its column's are the same.
    pub fn owners(&self) -> String {
        self.0.owners()
    }

    /// The matrix's devices, each once, as "From here" and the focus offer them.
    pub fn devices(&self) -> String {
        self.0.devices()
    }

    /// Why device `id` has no page (`device_page::NoPage`); None when it has one.
    pub fn no_page(&self, id: String) -> Option<String> {
        self.0.no_page(id)
    }
}

/// How every screen opens: "locked".
#[uniffi::export]
pub fn lock_default() -> String {
    anyway_route_app::lock_default()
}

/// The lock of a screen ([`anyway_route_app::take::Lock`]): Locked, a press looks; Edit, a press
/// plans, and TAKE carries all out at once and locks; Direct, each press switches at once.
#[derive(uniffi::Object)]
pub struct Lock(pub(crate) Arc<anyway_route_app::take::Lock>);

#[uniffi::export]
impl Lock {
    /// Locked, as every screen opens. The app's own is `MobileCore::lock`; one made here (the
    /// sample view, tests) carries out nothing.
    #[uniffi::constructor]
    pub fn new() -> Arc<Lock> {
        Arc::new(Lock(anyway_route_app::take::Lock::new()))
    }

    /// "locked", "edit" or "direct": what a press means now.
    pub fn mode(&self) -> String {
        self.0.mode()
    }

    /// The lock against `view`, for a draw: `mode`, the button's `word`, `bad` (to be said in red
    /// before anything else), `quiet` (said when nothing else is), `hint` (how to begin,
    /// where there is nothing at all to say), `done` (what was found done already elsewhere: said once), `planned` (edits wait: the button is TAKE, and Cancel is
    /// there), `off` (TAKE takes no press), `failed` (part of the last take was not taken: the
    /// list says which), and `marks`, each marked crossing's `row`, `col`, `kind` ("coming",
    /// "going", "refused") and `words`. Asked for at each change of the devices, and once a
    /// second while it is not locked.
    pub fn state(&self, view: Arc<RouteView>) -> String {
        self.0.state(&view.0)
    }

    /// The button pressed and let go: it said `word` as it went down, `down_ago_ms` ago. True: it
    /// is a TAKE, to be carried out (`MobileCore::take`).
    pub fn press(&self, word: String, down_ago_ms: u64) -> bool {
        self.0.press(&word, down_ago_ms)
    }

    /// The button held (how long is the screen's to say), pressed `down_ago_ms` ago: Direct, or locked again out of it.
    /// Why not, in words; "" when it did.
    pub fn hold(&self, down_ago_ms: u64) -> String {
        self.0.hold(down_ago_ms)
    }

    /// A press on the crossing of `row` and `col` in Edit (`MobileCore::act` does it for the
    /// app's own lock): planned, dropped or planned anew. What it did, in words.
    pub fn edit(&self, view: Arc<RouteView>, row: String, col: String) -> String {
        self.0.edit(&view.0, &row, &col)
    }

    /// What the TAKE pressed last has for the phone's ears, given once: a list of `ear`, `source`
    /// and `on`. The app's to carry out, for it has the audio session.
    pub fn ears_taken(&self) -> String {
        self.0.ears_taken()
    }

    /// What was not taken, planned again: TAKE n. What to know of it, in words, or "".
    pub fn again(&self, view: Arc<RouteView>) -> String {
        self.0.again(&view.0)
    }

    /// CANCEL: every edit dropped, and locked. What it did, in words.
    pub fn cancel(&self) -> String {
        self.0.cancel()
    }

    /// The `n`th line of the list pressed, from 0: that edit dropped. What it did, in words.
    pub fn drop_edit(&self, n: u32) -> String {
        self.0.drop_edit(n as usize)
    }

    /// The list is open: what was wrong is seen.
    pub fn opened(&self) {
        self.0.opened()
    }

    /// A press in Direct, or a change to a device's field: it does not end by itself just then.
    pub fn pressed(&self) {
        self.0.pressed()
    }

    /// A device's page is opened: from Edit or Direct one can write there at once. The matrix's
    /// own lock stays as it is, and is that again when the page is left.
    pub fn page_opened(&self) {
        self.0.page_opened()
    }

    /// The last device's page is left.
    pub fn page_left(&self) {
        self.0.page_left()
    }

    /// The lock on a device's page: the button's `word` ("Locked" or "Edit", never "Direct": there
    /// is nothing to take there), whether its fields are `open`, and the `hint` for a field that is
    /// touched while they are not. Closed while no page is.
    pub fn page_state(&self) -> String {
        self.0.page_state()
    }

    /// The button pressed on a device's page: it said `word` as it went down.
    pub fn page_press(&self, word: String) {
        self.0.page_press(&word)
    }

    /// The app is not on show any more: Direct ends. (`MobileCore::set_background` says so to the
    /// app's own.)
    pub fn away(&self) {
        self.0.away()
    }

    /// The take under way is carried out by nobody (a sample view, with no engines): each part of
    /// it is said not to be done.
    pub fn give_up(&self) {
        self.0.give_up()
    }

    /// Once a second while it is not locked, and before a press is heard: after a sleep, or five minutes with no press,
    /// what is unlocked with nothing planned is locked. Whether it was.
    pub fn beat(&self) -> bool {
        self.0.beat()
    }

    /// What waits for TAKE, or how the last one went: `title`, `sub` (under it), `again` ("Plan 2
    /// again", or ""), and `steps`, each with its `heading`, `out`, `what`, `mark` ("coming",
    /// "going", "refused", "playing", "none"), `red` before `after`, `also` ("also starts: Out
    /// 2") and `cancel` (what a press on its mark does, or "").
    pub fn list(&self) -> String {
        self.0.list()
    }
}

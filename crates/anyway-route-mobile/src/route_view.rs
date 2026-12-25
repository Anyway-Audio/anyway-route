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

    /// What a tap on `target_json` (a `Target`) means in `mode` ("locked" or "unlocked").
    /// A plan is named by its device only: `MobileCore::act` carries it out.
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

/// How a screen opens: "locked" or "unlocked"; `screen`: "phone" or "desktop" (any other is
/// the desktop).
#[uniffi::export]
pub fn lock_default(screen: String) -> String {
    anyway_route_app::lock_default(screen)
}

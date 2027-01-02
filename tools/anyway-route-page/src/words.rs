// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

//! The page in another language than English ([`told`]): in the part loaded later, and only
//! reached where one is chosen (page/words.mjs).

use std::sync::Mutex;

use anyway_route_core::words::told::Told;
use wasm_bindgen::prelude::*;

static TOLD: Mutex<Told> = Mutex::new(Told::none());

/// Takes a language: its tag, its sentences and the names on this system, as [`Told::take`] reads them.
#[wasm_bindgen(js_name = wordsTake)]
pub fn words_take(tag: &str, sentences: &str, names: &str) {
    if let Ok(mut told) = TOLD.lock() {
        told.take(tag, sentences, names);
    }
}

/// A text of the page in the language taken; the same text where it has none.
#[wasm_bindgen(js_name = wordsSay)]
pub fn words_say(text: &str) -> String {
    let told = TOLD.lock().ok();
    let said = told.and_then(|told| told.say(text));
    said.unwrap_or_else(|| text.into())
}

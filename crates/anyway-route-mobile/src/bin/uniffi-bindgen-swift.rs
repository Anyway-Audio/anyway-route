// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

//! UniFFI's Swift bindings generator, at the version the crate is built with: reads the
//! interface from the built library and writes the Swift file, the C header and the module map.

fn main() {
    uniffi::uniffi_bindgen_swift()
}

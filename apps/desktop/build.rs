// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

fn main() {
    // An app manifest with no commands: the app has none, and a page asking for one is refused.
    let attributes =
        tauri_build::Attributes::new().app_manifest(tauri_build::AppManifest::new().commands(&[]));
    tauri_build::try_build(attributes).expect("tauri.conf.json");
}

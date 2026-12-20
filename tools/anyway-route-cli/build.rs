// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

//! On macOS, embeds an Info.plist in the `anyway-route` executable (the `__TEXT,__info_plist`
//! section), so that macOS's Local Network privacy has an identity and a reason to show when
//! the program runs as a launchd agent (docs/packaging/macos.md).
//!
//! Apple, TN3179 "Understanding local network privacy", macOS considerations: "The exception
//! for launchd daemons doesn't apply to launchd agents", and "If you manage to create a
//! standalone executable that does need the NSLocalNetworkUsageDescription property, add it to
//! an Info.plist that's embedded in your executable." Nothing is done for other targets.

use std::{env, fs, path::PathBuf};

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    if env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("macos") {
        return;
    }
    let version = env::var("CARGO_PKG_VERSION").expect("cargo sets CARGO_PKG_VERSION");
    // CFBundleVersion is numbers and dots only: the version's MAJOR.MINOR.PATCH.
    let numeric = version
        .split(['-', '+'])
        .next()
        .unwrap_or("0.0.0")
        .to_string();
    let plist = format!(
        r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>CFBundleIdentifier</key>
  <string>audio.anyway.route</string>
  <key>CFBundleName</key>
  <string>Anyway Route</string>
  <key>CFBundleDisplayName</key>
  <string>Anyway Route</string>
  <key>CFBundleInfoDictionaryVersion</key>
  <string>6.0</string>
  <key>CFBundleShortVersionString</key>
  <string>{version}</string>
  <key>CFBundleVersion</key>
  <string>{numeric}</string>
  <key>NSLocalNetworkUsageDescription</key>
  <string>Anyway Route sends and receives AES67 audio, follows PTP time, finds the other audio devices and serves its routing page on your local network.</string>
  <key>NSMicrophoneUsageDescription</key>
  <string>Anyway Route sends the sound of your input device (a microphone or a line input) as AES67 audio when a send uses it.</string>
  <key>NSBonjourServices</key>
  <array>
    <string>_oca._tcp</string>
    <string>_ocaws._tcp</string>
    <string>_http._tcp</string>
    <string>_netaudio-arc._udp</string>
    <string>_netaudio-cmc._udp</string>
    <string>_nmos-node._tcp</string>
    <string>_nmos-register._tcp</string>
  </array>
</dict>
</plist>
"#
    );
    let out = PathBuf::from(env::var("OUT_DIR").expect("cargo sets OUT_DIR")).join("Info.plist");
    fs::write(&out, plist).expect("write Info.plist");
    println!(
        "cargo:rustc-link-arg-bins=-Wl,-sectcreate,__TEXT,__info_plist,{}",
        out.display()
    );
}

// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

//! The metrics endpoint's request head (`heads::read_request`) and its Host rule: text from
//! any peer on the network. Never panics; only GET or HEAD of /metrics from an allowed Host
//! with no Origin is let in; the Host rule never lets in a name that is not `localhost` or
//! `.local`.

#![no_main]
#![allow(dead_code)]

#[path = "../../tools/anyway-route-cli/src/heads.rs"]
mod heads;

use heads::{metrics_host_allowed, read_request, Asked};
use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    let Ok(text) = std::str::from_utf8(data) else {
        return;
    };
    // The Host rule alone, on the whole text.
    if metrics_host_allowed(text) {
        let host = text.trim().to_ascii_lowercase();
        let named = host.split(':').next().unwrap_or("");
        let address = host.starts_with('[') || heads::strict_v4(named).is_some();
        assert!(
            address || named == "localhost" || named.ends_with(".local"),
            "let in: {text:?}"
        );
    }
    if let Asked::Metrics { .. } = read_request(text) {
        let first = text.split("\r\n").next().unwrap_or("");
        assert!(first.starts_with("GET /metrics") || first.starts_with("HEAD /metrics"));
        let lower = text.to_ascii_lowercase();
        assert!(
            !lower.contains("\r\norigin:"),
            "an Origin was let in: {text:?}"
        );
        assert_eq!(lower.matches("\r\nhost:").count(), 1, "{text:?}");
        // No control byte in a line let in but a tab: no NUL, no ESC, no bare CR or LF.
        assert!(
            !text
                .split("\r\n")
                .any(|l| l.chars().any(|c| c.is_control() && c != '\t')),
            "a control byte was let in: {text:?}"
        );
    }
});

// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

//! The NMOS listener's request head (`heads::read_nmos_head`) and its Host rule: text from
//! any peer on the network. Never panics; a head let in has one Host the rule allows, a
//! target that starts with "/", a body within the bound, no Transfer-Encoding, and an Origin
//! only if the Origin rule took it.

#![no_main]
#![allow(dead_code)]

#[path = "../../tools/anyway-route-cli/src/heads.rs"]
mod heads;

use heads::{nmos_host_allowed, read_nmos_head, Hosts};
use libfuzzer_sys::fuzz_target;

const MAX_BODY: usize = 192 * 1024;

fuzz_target!(|data: &[u8]| {
    let Ok(text) = std::str::from_utf8(data) else {
        return;
    };
    let names = [String::from("registry.example.com")];
    let own = [String::from("studio"), String::from("studio-mdns")];
    let hosts = Hosts {
        names: &names,
        own_local: &own,
        network: true,
    };
    let _ = nmos_host_allowed(text, hosts);
    let _ = nmos_host_allowed(text, Hosts::default());
    // No Origin allowed: a head let in has none.
    if let Ok(head) = read_nmos_head(text, hosts, MAX_BODY, &|_| false) {
        assert!(head.origin.is_none(), "{text:?}");
        assert!(head.target.starts_with('/'));
        assert!(head.content_length <= MAX_BODY);
        assert!(!head.method.contains([' ', '\r', '\n']));
        assert!(!head.target.contains([' ', '\r', '\n']));
        // No control byte anywhere in a head let in, but a tab in a header line.
        assert!(
            !text
                .split("\r\n")
                .any(|l| l.chars().any(|c| c.is_control() && c != '\t')),
            "{text:?}"
        );
        assert!(!text.split("\r\n").next().unwrap_or("").contains('\t'));
        let lower = text.to_ascii_lowercase();
        assert!(!lower.contains("\r\ntransfer-encoding:"), "{text:?}");
    }
    // Every Origin allowed: whatever is let in without one is let in with this rule too.
    if let Ok(head) = read_nmos_head(text, hosts, MAX_BODY, &|_| true) {
        // What is written back in the answer carries no control byte at all.
        for echoed in [&head.origin, &head.request_headers].into_iter().flatten() {
            assert!(!echoed.chars().any(char::is_control), "{text:?}");
        }
    }
});

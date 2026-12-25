// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

use super::*;

#[test]
fn what_a_person_types_is_an_address_or_a_name_or_is_refused_in_words() {
    let ok = |t: &str| address(t).unwrap();
    assert_eq!(ok(" 192.0.2.10 "), "192.0.2.10:65000");
    assert_eq!(ok("192.0.2.10:65001"), "192.0.2.10:65001");
    assert_eq!(ok("2001:db8::1"), "[2001:db8::1]:65000");
    assert_eq!(ok("[2001:db8::1]"), "[2001:db8::1]:65000");
    assert_eq!(ok("[2001:db8::1]:65001"), "[2001:db8::1]:65001");
    assert_eq!(ok("console.example"), "console.example:65000");
    assert_eq!(ok("console:65001"), "console:65001");
    for bad in [
        "",
        "  ",
        "192.0.2",
        "192.0.2.300",
        "192.0.2.10:0",
        "192.0.2.10:x",
        "http://192.0.2.10/",
        "a b",
        ":65000",
    ] {
        let why = address(bad).unwrap_err();
        assert!(why.ends_with("for example 192.0.2.10"), "{bad}: {why}");
    }
}

#[test]
fn an_engines_page_is_at_the_address_connected_to_whatever_it_says() {
    let at = |s: &str| s.parse().unwrap();
    let v4 = at("192.0.2.10:65000");
    let url = |said: &str| page_url(v4, said);
    assert_eq!(
        url("http://198.51.100.1:8080/evil"),
        Some("http://192.0.2.10:8080/".into())
    );
    assert_eq!(
        url("http://192.0.2.10/"),
        Some("http://192.0.2.10:80/".into())
    );
    assert_eq!(
        url("http://[2001:db8::2]/"),
        Some("http://192.0.2.10:80/".into())
    );
    for none in [
        "",
        "https://192.0.2.10:8443/",
        "javascript:alert(1)",
        "http://x:0/",
        "http://x:y/",
    ] {
        assert_eq!(url(none), None, "{none}");
    }
    let page = "http://x:8080/";
    assert_eq!(
        page_url(at("[2001:db8::1]:65000"), page),
        Some("http://[2001:db8::1]:8080/".into())
    );
    assert_eq!(
        page_url(at("[::ffff:192.0.2.10]:65000"), page),
        Some("http://192.0.2.10:8080/".into())
    );
    assert_eq!(page_url(at("[fe80::1%4]:65000"), page), None);
}

#[test]
fn one_with_no_device_id_is_known_by_address_and_name_together() {
    let a = known_by(None, "192.0.2.10:65000", "Amp");
    assert_ne!(a, known_by(None, "192.0.2.11:65000", "Amp"));
    assert_ne!(a, known_by(None, "192.0.2.10:65000", "Desk"));
    let id = known_by(Some([7; 16]), "192.0.2.10:65000", "Amp");
    assert_eq!(id, known_by(Some([7; 16]), "192.0.2.11:65000", "Desk"));
}

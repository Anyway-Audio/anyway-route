// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

//! The question, asked of a stand-in on this computer. The real site is never asked.

use std::io::{Read, Write};
use std::net::TcpListener;

use super::*;

const DATE: &str = "Fri, 01 Jan 2027 18:03:59 GMT";
const FILE: &str =
    r#"{ "format": 1, "route": "0.1.0-beta.11", "stream": "0.1.0-beta.18", "phone": "x" }"#;

/// One answer of a site that says `said`; the day and version read, and the request it got.
fn asked(said: Vec<u8>) -> (Option<(String, u32)>, String) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}/versions.json", listener.local_addr().unwrap());
    let site = std::thread::spawn(move || {
        let (mut to, _) = listener.accept().unwrap();
        let mut request = Vec::new();
        let mut some = [0; 1024];
        while !request.windows(4).any(|w| w == b"\r\n\r\n") {
            let n = to.read(&mut some).unwrap();
            assert!(n > 0);
            request.extend(&some[..n]);
        }
        // It may have ended us by then.
        let _ = to.write_all(&said);
        String::from_utf8(request).unwrap()
    });
    let got = Site::at(&url, "=http").ask();
    (got, site.join().unwrap())
}

fn http(status: &str, more: &str, file: &str) -> Vec<u8> {
    format!("HTTP/1.1 {status}\r\nDate: {DATE}\r\n{more}Connection: close\r\n\r\n{file}").into()
}

/// Where the tests run without curl (a bare container) there is nothing to try.
fn no_curl() -> bool {
    !curl().exists()
}

#[test]
fn the_answer_is_the_files_version_and_the_sites_day_and_the_request_says_nothing() {
    if no_curl() {
        return;
    }
    let (got, request) = asked(http("200 OK", "Content-Type: application/json\r\n", FILE));
    assert_eq!(got, Some(("0.1.0-beta.11".into(), 20_819)));
    let mut lines: Vec<&str> = request.trim_end().split("\r\n").collect();
    assert_eq!(lines.remove(0), "GET /versions.json HTTP/1.1");
    lines.retain(|l| !l.starts_with("Host: 127.0.0.1:"));
    assert_eq!(lines, ["User-Agent: anyway-route", "Accept: */*"]);
}

#[test]
fn a_login_page_a_long_file_and_every_other_answer_count_as_none() {
    if no_curl() {
        return;
    }
    let long = format!("{FILE}{}", " ".repeat(MOST_FILE));
    let endless = " ".repeat(200_000);
    let other = FILE.replace("\"format\": 1", "\"format\": 2");
    for (status, more, file) in [
        ("302 Found", "Location: http://127.0.0.1:1/login\r\n", ""),
        ("302 Found", "Location: http://127.0.0.1:1/login\r\n", FILE),
        ("404 Not Found", "", FILE),
        ("200 OK", "", "<html>Welcome to the hotel</html>"),
        ("200 OK", "", long.as_str()),
        ("200 OK", "", endless.as_str()),
        ("200 OK", "", other.as_str()),
        ("200 OK", "", r#"{"format":1,"route":"<b>1.0.0</b>"}"#),
        ("200 OK", "", r#"{"format":1}"#),
    ] {
        assert_eq!(
            asked(http(status, more, file)).0,
            None,
            "{status} {file:.40}"
        );
    }
    // Nobody there, and the real arguments refuse what is not HTTPS.
    assert_eq!(Site::at("http://127.0.0.1:1/", "=http").ask(), None);
    assert_eq!(asked_plainly(), None);
}

/// The protocol as for the real site, at an address that speaks none of it.
fn asked_plainly() -> Option<(String, u32)> {
    Site::at("http://127.0.0.1:1/versions.json", "=https").ask()
}

#[test]
fn the_arguments_are_the_fixed_ones() {
    let site = Site::ours();
    assert_eq!(
        site.arguments.join(" "),
        "--disable --silent --fail --include --proto =https --max-redirs 0 --max-time 5 --max-filesize 4096 --noproxy * --user-agent anyway-route https://anyway.audio/versions.json"
    );
}

#[test]
fn a_hint_before_the_answer_is_passed_over_and_a_date_is_read() {
    let said = [
        b"HTTP/2 103 \r\nlink: x\r\n\r\n".to_vec(),
        format!("HTTP/2 200 \r\ndate: {DATE}\r\n\r\n{FILE}").into(),
    ];
    assert_eq!(
        answer(&said.concat()),
        Some(("0.1.0-beta.11".into(), 20_819))
    );
    assert_eq!(day_of("Tue, 29 Feb 2028 00:00:00 GMT"), Some(21_243));
    assert_eq!(day_of("Wed, 01 Mar 2028 00:00:00 GMT"), Some(21_244));
    for bad in [
        "",
        "Fri",
        "Fri, 01 anF 2027 1",
        "Fri, 40 Jan 2027 1",
        "Fri, 01 Jan 70 1",
    ] {
        assert_eq!(day_of(bad), None, "{bad}");
    }
}

#[test]
fn only_a_released_program_asks() {
    let (here, gone) = (std::env::current_exe().unwrap(), Path::new("/no/curl"));
    assert_eq!(asks(false, 7, false, &here), Asks::Yes);
    assert_eq!(asks(true, 7, false, &here), Asks::SetOnComputer);
    assert_eq!(asks(false, 0, false, &here), Asks::NoRelease);
    assert_eq!(asks(false, 7, true, &here), Asks::NoRelease);
    assert_eq!(asks(false, 7, false, gone), Asks::NoCurl);
}

#[test]
fn what_to_type_is_this_computers_own() {
    let root = std::env::temp_dir().join(format!("anyway-how-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let put = |file: &str| {
        let at = root.join(file);
        std::fs::create_dir_all(at.parent().unwrap()).unwrap();
        std::fs::write(at, "").unwrap();
    };
    let usual = Path::new("/usr/bin/anyway-route");
    let system = "0::/system.slice/anyway-route.service\n";
    let own = "1000.service";
    let user =
        &format!("0::/user.slice/user-1000.slice/user@{own}/app.slice/anyway-route.service\n");
    assert_eq!(how::line(usual, &root, system), "");
    put("usr/bin/dnf");
    assert_eq!(
        how::line(usual, &root, user),
        "sudo dnf upgrade anyway-route && systemctl --user restart anyway-route"
    );
    put("var/lib/dpkg/info/anyway-route.list");
    assert_eq!(
        how::line(usual, &root, system),
        "sudo apt update && sudo apt install --only-upgrade anyway-route && sudo systemctl restart anyway-route"
    );
    let own = how::line(
        Path::new("/opt/a/.local/bin/anyway-route"),
        &root,
        "0::/x\n",
    );
    assert!(own.ends_with("install.sh | sh"), "{own}");
    assert_eq!(
        how::line(Path::new("/src/target/debug/anyway-route"), &root, ""),
        ""
    );
    std::fs::remove_dir_all(&root).unwrap();
}

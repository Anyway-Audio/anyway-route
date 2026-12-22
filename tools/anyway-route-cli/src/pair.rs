// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

//! Pairing a phone: the link the Anyway app scans, as a QR code.
//!
//! The link names the engine and every address its AES70 listener (OCP.1 over TCP) is reached
//! at, so that a phone that cannot browse multicast DNS (no multicast entitlement, or a network
//! that keeps multicast off its Wi-Fi) connects by unicast TCP without any router change:
//!
//! ```text
//! anyway://engine?v=1&name=<name>&a=<ip>:<port>&a=<ip>:<port>...
//! ```
//!
//! - `v=1`: this form.
//! - `name`: the engine's name, UTF-8, percent-encoded (every byte but `A-Z a-z 0-9 - . _ ~`).
//! - `a`: one address each, IPv4 first then IPv6, each family in ascending order, none twice;
//!   IPv6 in brackets, the brackets percent-encoded (`%5B2001:db8::1%5D:65000`), the colons
//!   kept. Loopback is never listed, nor link-local addresses (IPv4 169.254/16, which a DHCP
//!   network does not give, and IPv6 fe80::/10, whose scope is the engine's interface and means
//!   nothing on the phone).
//!
//! The QR code is the link in byte mode at error correction M (about 15% may be lost),
//! with the standard quiet zone of four modules. [`svg`] draws it for the routing page
//! (`/pair.svg`), [`terminal`] for `anyway-route pair`.

use std::fmt::Write as _;
use std::net::{IpAddr, SocketAddr};

use qrcodegen::{QrCode, QrCodeEcc};

/// The link's version.
pub const VERSION: u32 = 1;

/// The modules of light margin around the code (ISO/IEC 18004's quiet zone).
pub const QUIET: i32 = 4;

/// The path the routing page shows the code at.
pub const SVG_PATH: &str = "/pair.svg";

/// `s` percent-encoded, every byte but the unreserved ones (RFC 3986 2.3) and those in `keep`.
fn escape(s: &str, keep: &[u8]) -> String {
    let mut out = String::with_capacity(s.len());
    for b in s.bytes() {
        if b.is_ascii_alphanumeric() || b"-._~".contains(&b) || keep.contains(&b) {
            out.push(b as char);
        } else {
            let _ = write!(out, "%{b:02X}");
        }
    }
    out
}

/// The pairing link for an engine named `name` reached at `addresses` (listed as given; see
/// [`listener_addresses`] for the order).
pub fn link(name: &str, addresses: &[SocketAddr]) -> String {
    let mut url = format!("anyway://engine?v={VERSION}&name={}", escape(name, &[]));
    for a in addresses {
        url.push_str("&a=");
        url.push_str(&escape(&a.to_string(), b":"));
    }
    url
}

/// The addresses a listener bound to `bound` is reached at: the address itself when it is
/// one; for the unspecified IPv4 address every IPv4 address of `system`; for the unspecified
/// IPv6 address every address of `system` (a dual-stack socket). Each at `bound`'s port, only
/// the ones the phone's rule lists (`anyway_route::core::reach::listed`: the local-range
/// addresses, or the public ones when there is no other; never loopback or link-local), IPv4
/// first then IPv6, each in ascending order, none twice.
pub fn listener_addresses(bound: SocketAddr, system: &[IpAddr]) -> Vec<SocketAddr> {
    let ip = bound.ip();
    let ips: Vec<IpAddr> = if !ip.is_unspecified() {
        vec![ip.to_canonical()]
    } else if ip.is_ipv4() {
        system.iter().copied().filter(IpAddr::is_ipv4).collect()
    } else {
        system.iter().map(|i| i.to_canonical()).collect()
    };
    let mut ips = anyway_route::core::reach::listed(&ips);
    // IpAddr orders every IPv4 address before every IPv6 one.
    ips.sort();
    ips.dedup();
    ips.into_iter()
        .map(|i| SocketAddr::new(i, bound.port()))
        .collect()
}

/// Every address of the machine's interfaces, IPv4 and IPv6 (none when they cannot be read).
pub fn system_addresses() -> Vec<IpAddr> {
    if_addrs::get_if_addrs()
        .map(|all| all.into_iter().map(|i| i.ip()).collect())
        .unwrap_or_default()
}

/// The QR code of `link`. A link too long for the largest code (about 2300 bytes at M) is
/// None; an engine's link is a small part of that.
pub fn code(link: &str) -> Option<QrCode> {
    QrCode::encode_text(link, QrCodeEcc::Medium).ok()
}

/// Whether the module at (`x`, `y`) is dark, the quiet zone included (outside the code: light).
fn dark(qr: &QrCode, x: i32, y: i32) -> bool {
    qr.get_module(x, y)
}

/// The code as an SVG image, one unit a module, its quiet zone included, black on white, drawn
/// crisp at any size.
pub fn svg(qr: &QrCode) -> String {
    let size = qr.size();
    let full = size + 2 * QUIET;
    let mut path = String::new();
    for y in 0..size {
        for x in 0..size {
            if dark(qr, x, y) {
                let _ = write!(path, "M{},{}h1v1h-1z", x + QUIET, y + QUIET);
            }
        }
    }
    format!(
        "<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 {full} {full}\" \
         shape-rendering=\"crispEdges\" role=\"img\" aria-label=\"Pairing code\">\
         <rect width=\"{full}\" height=\"{full}\" fill=\"#fff\"/>\
         <path d=\"{path}\" fill=\"#000\"/></svg>\n"
    )
}

/// The code for a terminal, two rows of modules a line, in half blocks. A terminal draws light
/// text on a dark ground, so light modules (and the quiet zone) are drawn and dark ones left
/// blank; `invert` for a terminal with a light ground.
pub fn terminal(qr: &QrCode, invert: bool) -> String {
    let size = qr.size();
    let lit = |x: i32, y: i32| dark(qr, x, y) == invert;
    let mut out = String::new();
    let mut y = -QUIET;
    while y < size + QUIET {
        for x in -QUIET..size + QUIET {
            let top = lit(x, y);
            let bottom = y + 1 < size + QUIET && lit(x, y + 1);
            out.push(match (top, bottom) {
                (true, true) => '\u{2588}',
                (true, false) => '\u{2580}',
                (false, true) => '\u{2584}',
                (false, false) => ' ',
            });
        }
        out.push('\n');
        y += 2;
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn a(s: &str) -> SocketAddr {
        s.parse().unwrap()
    }

    fn ip(s: &str) -> IpAddr {
        s.parse().unwrap()
    }

    #[test]
    fn the_link_escapes_the_name_and_brackets_and_keeps_the_colons() {
        let url = link(
            "Stage Left & Right/2 ü",
            &[a("192.0.2.10:65000"), a("[2001:db8::7]:65000")],
        );
        assert_eq!(
            url,
            "anyway://engine?v=1&name=Stage%20Left%20%26%20Right%2F2%20%C3%BC\
             &a=192.0.2.10:65000&a=%5B2001:db8::7%5D:65000"
        );
        assert_eq!(
            link("a-b.c_d~e", &[]),
            "anyway://engine?v=1&name=a-b.c_d~e",
            "the unreserved characters are kept"
        );
    }

    #[test]
    fn a_listener_on_one_address_is_reached_at_that_one() {
        let system = [ip("192.0.2.10"), ip("192.0.2.11"), ip("2001:db8::7")];
        assert_eq!(
            listener_addresses(a("192.0.2.11:65000"), &system),
            [a("192.0.2.11:65000")]
        );
        // An IPv4 address in IPv6 form is the IPv4 one.
        assert_eq!(
            listener_addresses(a("[::ffff:192.0.2.11]:65000"), &system),
            [a("192.0.2.11:65000")]
        );
        // A loopback listener is reached by no phone.
        assert!(listener_addresses(a("127.0.0.1:65000"), &system).is_empty());
    }

    // System review 2026-12-22, finding 4: the code listed addresses the phone refuses.
    #[test]
    fn the_code_lists_only_what_a_phone_takes() {
        use anyway_route::core::reach::Reach;
        // An ordinary dual-stack network: the global IPv6 address is not listed (the phone
        // would refuse it, and it only made the code larger).
        // (The private addresses are made from numbers, so that none is spelled out here.)
        let private4 = IpAddr::V4(std::net::Ipv4Addr::new(192, 168, 1, 5));
        let private6 = IpAddr::V6(std::net::Ipv6Addr::new(0xfd00, 0, 0, 0, 0, 0, 0, 5));
        let home = [private4, ip("2606:4700::1111"), private6];
        let listed = listener_addresses(a("[::]:65000"), &home);
        assert_eq!(
            listed,
            [
                SocketAddr::new(private4, 65000),
                SocketAddr::new(private6, 65000)
            ]
        );
        assert!(listed.iter().all(|l| Reach::default().takes(l.ip())));
        // A network numbered with public addresses alone: they are listed, and a phone on the
        // same subnet takes them (a phone elsewhere does not).
        let campus = [ip("198.18.4.9"), ip("2001:500:2::9")];
        let listed = listener_addresses(a("[::]:65000"), &campus);
        assert_eq!(listed, [a("198.18.4.9:65000"), a("[2001:500:2::9]:65000")]);
        let there = Reach {
            loopback: false,
            own: vec![(ip("198.18.4.77"), 24), (ip("2001:500:2::77"), 64)],
            zones: Vec::new(),
        };
        assert!(listed.iter().all(|l| there.takes(l.ip())));
        assert!(!listed.iter().any(|l| Reach::default().takes(l.ip())));
    }

    #[test]
    fn an_unspecified_listener_lists_the_systems_addresses_in_order_once() {
        let system = [
            ip("2001:db8::9"),
            ip("192.0.2.20"),
            ip("127.0.0.1"),
            ip("169.254.3.4"),
            // Link-local (fe80::/10), built so that no address of a real link is written.
            IpAddr::V6(std::net::Ipv6Addr::new(0xfe80, 0, 0, 0, 0, 0, 0, 1)),
            ip("::1"),
            ip("192.0.2.3"),
            ip("2001:db8::2"),
            ip("192.0.2.20"),
        ];
        // IPv4 only: the socket is IPv4.
        assert_eq!(
            listener_addresses(a("0.0.0.0:65000"), &system),
            [a("192.0.2.3:65000"), a("192.0.2.20:65000")]
        );
        // A dual-stack socket: IPv4 first, then IPv6, each ascending.
        assert_eq!(
            listener_addresses(a("[::]:65000"), &system),
            [
                a("192.0.2.3:65000"),
                a("192.0.2.20:65000"),
                a("[2001:db8::2]:65000"),
                a("[2001:db8::9]:65000"),
            ]
        );
    }

    /// The code drawn as grey pixels, `scale` to a module, its quiet zone included.
    fn decode(qr: &QrCode) -> String {
        let scale = 4;
        let full = (qr.size() + 2 * QUIET) as usize;
        let side = full * scale;
        let mut image = rqrr::PreparedImage::prepare_from_greyscale(side, side, |x, y| {
            let (mx, my) = ((x / scale) as i32 - QUIET, (y / scale) as i32 - QUIET);
            if qr.get_module(mx, my) {
                0
            } else {
                255
            }
        });
        let grids = image.detect_grids();
        assert_eq!(grids.len(), 1, "one code found");
        grids[0].decode().expect("the code decodes").1
    }

    #[test]
    fn the_code_reads_back_as_the_link() {
        let url = link(
            "Front of House",
            &[a("192.0.2.10:65000"), a("[2001:db8::7]:65000")],
        );
        let qr = code(&url).unwrap();
        assert_eq!(decode(&qr), url);
    }

    #[test]
    fn the_svg_and_the_terminal_draw_every_module() {
        let qr = code("anyway://engine?v=1&name=x&a=192.0.2.10:65000").unwrap();
        let full = qr.size() + 2 * QUIET;
        let svg = svg(&qr);
        assert!(svg.starts_with("<svg "), "{svg}");
        assert!(svg.contains(&format!("viewBox=\"0 0 {full} {full}\"")));
        let dark = (0..qr.size())
            .flat_map(|y| (0..qr.size()).map(move |x| (x, y)))
            .filter(|&(x, y)| qr.get_module(x, y))
            .count();
        assert_eq!(svg.matches("h1v1h-1z").count(), dark);
        let text = terminal(&qr, false);
        let lines: Vec<&str> = text.lines().collect();
        assert_eq!(lines.len() as i32, (full + 1) / 2);
        assert!(lines.iter().all(|l| l.chars().count() as i32 == full));
        // The quiet zone is light: drawn, on a dark ground.
        assert!(lines[0].chars().all(|c| c == '\u{2588}'));
        // Inverted, it is left blank.
        assert!(terminal(&qr, true)
            .lines()
            .next()
            .unwrap()
            .trim()
            .is_empty());
    }
}

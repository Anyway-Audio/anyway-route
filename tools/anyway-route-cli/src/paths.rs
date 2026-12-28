// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

//! The network interfaces `run` uses: which, when they have an address, and what the two paths need.

use super::*;

/// The file beside the patch file that keeps which interfaces the first and the second paths
/// were received on: a name and an address a line.
pub(super) const PATH_INTERFACES_FILE: &str = "path-interfaces";

/// The line for the history when the engine starts with other interfaces than the last time and
/// the patch holds subscriptions with two paths (`paired`, their names): each path was saved
/// for one network, and is joined on the interface it is given now (`--interface` and
/// `--second-interface` swapped, say). The interfaces are kept for the next start, if `keep`.
pub(super) fn paths_moved_line(
    dir: &Path,
    keep: bool,
    listed: &[(String, Ipv4Addr)],
    interfaces: [Ipv4Addr; 2],
    paired: &[String],
) -> Option<Line> {
    let file = dir.join(PATH_INTERFACES_FILE);
    let now = interfaces.map(|a| {
        let name = listed.iter().find(|(_, i)| *i == a);
        (name.map_or("-", |(n, _)| n.as_str()).to_string(), a)
    });
    let text = std::fs::read_to_string(&file).unwrap_or_default();
    let was: Vec<(String, Ipv4Addr)> = text
        .lines()
        .filter_map(|l| {
            let (name, addr) = l.rsplit_once(' ')?;
            Some((name.to_string(), addr.parse().ok()?))
        })
        .collect();
    // The same interface may have another address now, and an address may have moved.
    let same = |a: &(String, Ipv4Addr), b: &(String, Ipv4Addr)| {
        if a.0 == "-" || b.0 == "-" {
            a.1 == b.1
        } else {
            a.0 == b.0
        }
    };
    let moved: Vec<Line> = ["first", "second"]
        .iter()
        .zip(was.iter().zip(&now))
        .filter(|(_, (w, n))| !same(w, n))
        .map(|(which, (w, n))| {
            entry!(
                Info,
                Network,
                "the {} path on {} ({}), last time on {} ({})",
                which,
                line::interface(&n.0),
                n.1,
                line::interface(&w.0),
                w.1
            )
        })
        .collect();
    let next = now.map(|(n, a)| format!("{n} {a}\n")).concat();
    if keep && next != text {
        // Best effort: without it, the next start has nothing to compare with.
        let _ = anyway_route::core::ident::write_whole(&file, next.as_bytes());
    }
    (!moved.is_empty() && !paired.is_empty()).then(|| {
        entry!(
            Warn,
            Network,
            "the interfaces changed since the last start: {}. Each subscription with two paths ({}) is now received so; if its networks did not change with them, swap --interface and --second-interface",
            line::joined(&moved, "; "),
            line::joined(paired.iter().map(line::name), ", ")
        )
    })
}

/// The start line for `--second-interface`, or why it is refused: 0.0.0.0 and the
/// `--interface` address are refused; an address this machine does not have now is taken (the
/// second network's interface may get its address later; second paths are tried again until
/// it has), and said.
pub(super) fn second_interface_line(
    second: Option<Ipv4Addr>,
    first: Ipv4Addr,
    local: &[Ipv4Addr],
) -> Result<Line, Line> {
    let Some(second) = second else {
        return Ok(entry!(
            Info,
            Network,
            "second paths: on {} (no --second-interface)",
            first
        ));
    };
    if second.is_unspecified() || second.is_broadcast() || second.is_multicast() {
        return Err(entry!(
            Error,
            Network,
            "--second-interface {}: give the address of the second network's interface",
            second
        ));
    }
    if second == first {
        return Err(entry!(Error, Network, "--second-interface {} is the --interface address: leave it out to receive both paths there", second));
    }
    if local.contains(&second) {
        Ok(entry!(Info, Network, "second paths: on {}", second))
    } else {
        Ok(entry!(Warn, Network, "second paths: on {}, which is not an address of this machine now; each second path is tried again until it is", second))
    }
}

/// The start line for another interface of this computer on the engine's own network (wired and
/// Wi-Fi on one network, say), or None: the engine serves its address only, and answers
/// multicast DNS on its interface only ([`dnssd::mdns_config`]), so the other engines find it
/// there; but the computer's own name (`<computer>.local`), which the system's responder
/// answers, may give the other interface's address, where nothing of the engine's listens.
/// `listing` is each interface's name and its addresses with their netmasks.
pub(super) fn same_network_line(
    address: Ipv4Addr,
    listing: &[(String, Vec<(Ipv4Addr, Ipv4Addr)>)],
) -> Option<Line> {
    let on = |a: Ipv4Addr, mask: Ipv4Addr| u32::from(a) & u32::from(mask);
    // The engine's own interface and its network.
    let (own, mask) = listing.iter().find_map(|(name, addresses)| {
        addresses
            .iter()
            .find(|(a, _)| *a == address)
            .map(|(_, mask)| (name, *mask))
    })?;
    if address.is_loopback() || mask == Ipv4Addr::BROADCAST {
        return None;
    }
    let others: Vec<Line> = listing
        .iter()
        .filter(|(name, _)| name != own)
        .flat_map(|(name, addresses)| {
            addresses
                .iter()
                .filter(|(a, _)| on(*a, mask) == on(address, mask))
                .map(move |(a, _)| entry!(Info, Network, "{} ({})", line::interface(name), *a))
        })
        .collect();
    if others.is_empty() {
        return None;
    }
    Some(entry!(Warn, Network, "interface: {} on the same network as {} ({}): the engine serves {} only, and is announced there only; this computer's own name may give the other address", line::joined(&others, ", "), line::interface(own), address, address
    ))
}

/// The system's interfaces, or those listed in `from` (see `--interfaces-from`): a name and an
/// address on each line; a line that does not read is skipped.
pub(super) fn interfaces_listed(from: Option<&Path>) -> Vec<(String, Ipv4Addr)> {
    let Some(file) = from else {
        return anyway_stream::net::interfaces();
    };
    std::fs::read_to_string(file)
        .unwrap_or_default()
        .lines()
        .filter_map(|l| {
            let (name, addr) = l.trim().split_once(' ')?;
            Some((name.to_string(), addr.trim().parse().ok()?))
        })
        .collect()
}

/// The address the machine's default route would send from, if it has one: a UDP socket
/// connected to an address of the documentation range (192.0.2.0/24) sends nothing, and the
/// system gives it the source address of the route there. None with no default route.
pub(super) fn default_route_address() -> Option<Ipv4Addr> {
    let socket = std::net::UdpSocket::bind((Ipv4Addr::UNSPECIFIED, 0)).ok()?;
    socket.connect((Ipv4Addr::new(192, 0, 2, 1), 9)).ok()?;
    match socket.local_addr().ok()? {
        SocketAddr::V4(a) if !a.ip().is_unspecified() => Some(*a.ip()),
        _ => None,
    }
}

/// `--interface auto`: the name of the interface to use ([`interface::choose`]), said once;
/// waited for as an address is (up to `wait_s` seconds, said once) when the machine has none
/// yet. None if a stop is asked while waiting; an error once the wait is over.
pub(super) fn choose_interface(
    wait_s: Option<u64>,
    program: &Program,
) -> Result<Option<String>, Line> {
    let look = || {
        interface::choose(
            &program.interfaces(),
            |a| anyway_stream::net::link_kind(a) == anyway_stream::net::LinkKind::Wired,
            default_route_address(),
        )
    };
    let chosen = |(name, address): (String, Ipv4Addr)| {
        journal::tell(entry!(
            Info,
            Network,
            "interface: {} ({}), chosen by the program; --interface <name or address> chooses another",
            line::interface(&name),
            address
        ));
        Some(name)
    };
    if let Some(c) = look() {
        return Ok(chosen(c));
    }
    let what = "no network interface the program would choose has an IPv4 address";
    if wait_s == Some(0) {
        return Err(entry!(
            Error,
            Network,
            "--interface auto: {}; give --interface",
            what
        ));
    }
    match wait_s {
        Some(s) => journal::tell(entry!(
            Warn,
            Network,
            "interface: {} yet; waiting up to {} s for one",
            what,
            s
        )),
        None => journal::tell(entry!(
            Warn,
            Network,
            "interface: {} yet; waiting for one, however long it takes",
            what
        )),
    }
    program
        .notify
        .status("waiting for a network interface with an address");
    let began = program.clock.now_ms();
    let mut backoff = interface::Backoff::new();
    loop {
        let mut left = backoff.pause_ms();
        while left > 0 && !program.stop.load(Ordering::SeqCst) {
            let slice = left.min(250);
            std::thread::sleep(Duration::from_millis(slice));
            left -= slice;
        }
        if program.stop.load(Ordering::SeqCst) {
            return Ok(None);
        }
        if let Some(c) = look() {
            return Ok(chosen(c));
        }
        if let Some(s) = wait_s.filter(|s| program.clock.now_ms() - began >= s * 1000) {
            return Err(entry!(Error, Network, "--interface auto: {} after {} s of waiting (--wait-interface); ending, for a supervisor to start the program again", what, s));
        }
    }
}

/// The address to start on: the `--interface` address when the machine holds it, or the named
/// interface's address; waited for up to `wait_s` seconds, said once. None if a stop is asked
/// while waiting; an error once the wait is over.
pub(super) fn wait_for_address(
    arg: &InterfaceArg,
    wait_s: Option<u64>,
    program: &Program,
) -> Result<Option<Ipv4Addr>, Line> {
    let listing = || program.interfaces();
    if let Some(a) = interface::resolve(arg, &listing()) {
        return Ok(Some(a));
    }
    let what = match arg {
        InterfaceArg::Auto => "no interface was chosen".into(),
        InterfaceArg::Address(a) => {
            entry!(Warn, Network, "the address {} is not on this machine", *a)
        }
        InterfaceArg::Name(n) => entry!(
            Warn,
            Network,
            "the interface {} has no IPv4 address",
            line::interface(n)
        ),
    };
    if wait_s == Some(0) {
        // As before the wait: an address is tried as given (binding it then fails, and says
        // so); a name with no address has nothing to try.
        return match arg {
            InterfaceArg::Address(a) => Ok(Some(*a)),
            InterfaceArg::Name(_) | InterfaceArg::Auto => {
                Err(entry!(Error, Network, "--interface: {}", what))
            }
        };
    }
    match wait_s {
        Some(s) => journal::tell(entry!(
            Warn,
            Network,
            "interface: {} yet; waiting up to {} s for it",
            what,
            s
        )),
        None => journal::tell(entry!(
            Warn,
            Network,
            "interface: {} yet; waiting for it, however long it takes",
            what
        )),
    }
    program
        .notify
        .status(&format!("waiting for an address on {arg}"));
    let began = program.clock.now_ms();
    let mut backoff = interface::Backoff::new();
    loop {
        // In slices, so that a stop is heard within a quarter second however long the pause.
        let mut left = backoff.pause_ms();
        while left > 0 && !program.stop.load(Ordering::SeqCst) {
            let slice = left.min(250);
            std::thread::sleep(Duration::from_millis(slice));
            left -= slice;
        }
        if program.stop.load(Ordering::SeqCst) {
            return Ok(None);
        }
        if let Some(a) = interface::resolve(arg, &listing()) {
            journal::tell(entry!(
                Info,
                Network,
                "interface {}: {} is there after {} s",
                line::interface(&arg.to_string()),
                a,
                (program.clock.now_ms() - began) / 1000
            ));
            return Ok(Some(a));
        }
        if let Some(s) = wait_s.filter(|s| program.clock.now_ms() - began >= s * 1000) {
            return Err(entry!(
                Error, Network,
                "--interface: {} after {} s of waiting (--wait-interface); ending, for a supervisor to start the program again",
                what, s
            ));
        }
    }
}

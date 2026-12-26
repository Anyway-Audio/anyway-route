// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

//! `--interface`: an IPv4 address, or the name of a network interface whose address the engine
//! takes and follows. Pure: the listing of the machine's interfaces is given to each call.
//!
//! **Which address of a named interface.** The one in use while the interface still holds it,
//! unless that one is link-local (169.254.0.0/16, taken when no DHCP server answered) and the
//! interface now holds another: a routable address is then taken in its place. With none in use,
//! the first routable address the system lists, else the first link-local one.
//!
//! **Following it.** The engine looks every [`CHECK_MS`] and takes a new address only once two
//! looks running agree on it ([`Follow`]), so that the moment of a DHCP renewal, while the old
//! address is gone and the new one not yet listed, is no change. An interface with no address at
//! all (a cable pulled) is no change either: the engine waits for it as it did before, and goes
//! on on the address that comes back if it is the same one.
//!
//! **Not given.** With no `--interface` the program chooses one itself ([`choose`]), once, at
//! start, and then follows it by its name as if it had been given.

use std::fmt;
use std::net::Ipv4Addr;

/// How often a named interface's address is looked at.
pub const CHECK_MS: u64 = 2_000;

/// The longest interface name taken (Linux allows 15 bytes, Windows' adapter names are longer).
const MAX_NAME: usize = 256;

/// The first pause between looks while waiting for an address to be there.
pub const WAIT_FIRST_MS: u64 = 250;

/// The longest pause between looks while waiting: a machine whose network never comes is looked
/// at this often, not busily.
pub const WAIT_LONGEST_MS: u64 = 10_000;

/// The pauses between looks while waiting for an address: each twice the one before, up to
/// [`WAIT_LONGEST_MS`].
#[derive(Debug)]
pub struct Backoff {
    next: u64,
}

impl Backoff {
    pub fn new() -> Backoff {
        Backoff {
            next: WAIT_FIRST_MS,
        }
    }

    /// The pause to make now; the one after it is longer.
    pub fn pause_ms(&mut self) -> u64 {
        let now = self.next;
        self.next = (self.next * 2).min(WAIT_LONGEST_MS);
        now
    }
}

impl Default for Backoff {
    fn default() -> Backoff {
        Backoff::new()
    }
}

/// What `--interface` was given.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum InterfaceArg {
    /// Not given (`auto`): the program chooses one at start ([`choose`]) and from then on
    /// follows it by its name.
    Auto,
    /// An address: used as it is, never changed.
    Address(Ipv4Addr),
    /// An interface's name: its address is taken, and followed.
    Name(String),
}

impl fmt::Display for InterfaceArg {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            InterfaceArg::Auto => write!(f, "auto"),
            InterfaceArg::Address(a) => write!(f, "{a}"),
            InterfaceArg::Name(n) => write!(f, "{n}"),
        }
    }
}

/// Reads `--interface`: an IPv4 address when it is one, else a name.
pub fn parse(text: &str) -> Result<InterfaceArg, String> {
    if text == "auto" {
        return Ok(InterfaceArg::Auto);
    }
    if let Ok(a) = text.parse::<Ipv4Addr>() {
        return Ok(InterfaceArg::Address(a));
    }
    if text.is_empty() || text.len() > MAX_NAME || text.chars().any(char::is_control) {
        return Err(
            "give an IPv4 address, the name of a network interface (as the system lists it), or auto"
                .to_string(),
        );
    }
    Ok(InterfaceArg::Name(text.to_string()))
}

/// The addresses the interface named `name` holds in `listing` (names and addresses, in the
/// system's order).
pub fn addresses_of(name: &str, listing: &[(String, Ipv4Addr)]) -> Vec<Ipv4Addr> {
    listing
        .iter()
        .filter(|(n, _)| n == name)
        .map(|(_, a)| *a)
        .collect()
}

/// The address to use of those `held`, while `current` is in use (see the module's rule).
pub fn pick(current: Option<Ipv4Addr>, held: &[Ipv4Addr]) -> Option<Ipv4Addr> {
    let routable = held.iter().copied().find(|a| !a.is_link_local());
    match current {
        Some(c) if held.contains(&c) => {
            if c.is_link_local() {
                Some(routable.unwrap_or(c))
            } else {
                Some(c)
            }
        }
        _ => routable.or_else(|| held.first().copied()),
    }
}

/// The address to start on, when there is one now: an address given is there when the machine
/// holds it (every address, and loopback, are always there); a name gives [`pick`]'s choice.
pub fn resolve(arg: &InterfaceArg, listing: &[(String, Ipv4Addr)]) -> Option<Ipv4Addr> {
    match arg {
        // Chosen before any address is asked for (see `choose`).
        InterfaceArg::Auto => None,
        InterfaceArg::Address(a) => {
            (a.is_unspecified() || a.is_loopback() || listing.iter().any(|(_, held)| held == a))
                .then_some(*a)
        }
        InterfaceArg::Name(n) => pick(None, &addresses_of(n, listing)),
    }
}

/// The start of the names of interfaces that are never chosen by themselves, compared without
/// regard to case: containers, virtual machines, VPNs and tunnels, bridges, Apple's own links.
const NOT_CHOSEN_PREFIXES: &[&str] = &[
    "lo",
    "docker",
    "br-",
    "veth",
    "virbr",
    "vmnet",
    "vboxnet",
    "tailscale",
    "tun",
    "tap",
    "wg",
    "zt",
    "utun",
    "awdl",
    "llw",
    "bridge",
    "podman",
    "cni",
    "flannel",
    "lxc",
    "lxd",
    "incus",
    "ham",
    "anpi",
    "gif",
    "stf",
    "ap1",
    "vethernet",
    "zerotier",
    "nordlynx",
    "proton",
    "ipsec",
];

/// Words in a name that mark it as virtual wherever they are (Windows' adapter names).
const NOT_CHOSEN_WORDS: &[&str] = &[
    "virtual",
    "vmware",
    "virtualbox",
    "hyper-v",
    "loopback",
    "pseudo",
    "wsl",
    "vpn",
    "tailscale",
];

/// Whether an interface may be chosen by itself: not a virtual one by its name, and an address
/// that is not loopback, unspecified, multicast or in the shared range 100.64.0.0/10 that
/// carrier NAT and Tailscale use.
pub fn may_be_chosen(name: &str, address: Ipv4Addr) -> bool {
    let lower = name.to_ascii_lowercase();
    // Linux's and macOS's loopback (lo, lo0), not Windows' "Local Area Connection".
    let loopback_name = lower
        .strip_prefix("lo")
        .is_some_and(|rest| rest.chars().all(|c| c.is_ascii_digit()));
    let [a, b, _, _] = address.octets();
    let shared = a == 100 && (b & 0xC0) == 0x40;
    !(address.is_loopback()
        || address.is_unspecified()
        || address.is_multicast()
        || address.is_broadcast()
        || shared
        || loopback_name
        || NOT_CHOSEN_PREFIXES.iter().any(|p| lower.starts_with(p))
        || NOT_CHOSEN_WORDS.iter().any(|w| lower.contains(w)))
}

/// The interface to use when `--interface` is not given, of those in `listing`: of the ones that
/// [`may_be_chosen`], one with a routable address before one with a link-local one only (a port
/// with nothing on it has that, on Windows), then a wired one (audio wants a cable), then the one
/// the machine's default route leaves by (`default_route`, the address it would send from), then
/// the system's order. None when no interface may be.
pub fn choose(
    listing: &[(String, Ipv4Addr)],
    wired: impl Fn(Ipv4Addr) -> bool,
    default_route: Option<Ipv4Addr>,
) -> Option<(String, Ipv4Addr)> {
    listing
        .iter()
        .enumerate()
        .filter(|(_, (n, a))| may_be_chosen(n, *a))
        .min_by_key(|(i, (_, a))| (a.is_link_local(), !wired(*a), default_route != Some(*a), *i))
        .map(|(_, (n, a))| (n.clone(), *a))
}

/// How long the interface chosen by itself may have no address before another is taken.
pub const AUTO_MISSING_MS: u64 = 30_000;

/// With `--interface auto`: looks again at each look whether a better interface than the one
/// chosen has come (a machine that came up on Wi-Fi and is cabled later, a dock plugged in, a
/// USB adapter whose address comes after Wi-Fi's at boot), and says when to move to it: when
/// [`choose`] now picks another interface and either it is wired and the one in use is not, or
/// the one in use has had no address for [`AUTO_MISSING_MS`]. A link-local address counts as none
/// beside another interface's routable one, and is moved to only after that time where the one in
/// use has none. Two looks running must agree on it, as for an address change.
#[derive(Debug, Default)]
pub struct Rechoose {
    pending: Option<String>,
    missing_since: Option<u64>,
}

impl Rechoose {
    pub fn new() -> Rechoose {
        Rechoose::default()
    }

    /// One look at `now_ms`: the interface in use (`current`; `held`: its address while it has
    /// one, and whether it is wired) and [`choose`]'s pick now (`best`, `best_wired`). Some(the pick) to move to.
    pub fn look(
        &mut self,
        now_ms: u64,
        current: &str,
        held: Option<(Ipv4Addr, bool)>,
        best: Option<(String, Ipv4Addr)>,
        best_wired: bool,
    ) -> Option<(String, Ipv4Addr)> {
        let best_real = best.as_ref().is_some_and(|(_, a)| !a.is_link_local());
        match held {
            Some((a, _)) if !(a.is_link_local() && best_real) => self.missing_since = None,
            _ => {
                self.missing_since.get_or_insert(now_ms);
            }
        }
        let cabled = best_wired
            && match held {
                Some((_, wired)) => !wired,
                None => best_real,
            };
        let gone = self
            .missing_since
            .is_some_and(|t| now_ms.saturating_sub(t) >= AUTO_MISSING_MS);
        let better = match &best {
            Some((n, _)) if n != current => cabled || gone,
            _ => false,
        };
        if !better {
            self.pending = None;
            return None;
        }
        let (name, address) = best.expect("better has one");
        if self.pending.as_deref() == Some(name.as_str()) {
            self.pending = None;
            self.missing_since = None;
            Some((name, address))
        } else {
            self.pending = Some(name);
            None
        }
    }
}

/// Follows a named interface's address: told each look's listing, it says when the address
/// should change.
#[derive(Debug)]
pub struct Follow {
    current: Ipv4Addr,
    /// A different address seen at the last look, waiting for a second look to agree.
    seen: Option<Ipv4Addr>,
}

impl Follow {
    pub fn new(current: Ipv4Addr) -> Follow {
        Follow {
            current,
            seen: None,
        }
    }

    /// One look: Some(new address) when two looks running have agreed on one other than the
    /// current one; None otherwise (no change, no address at all, or a first sight).
    pub fn look(&mut self, name: &str, listing: &[(String, Ipv4Addr)]) -> Option<Ipv4Addr> {
        let held = addresses_of(name, listing);
        let want = match pick(Some(self.current), &held) {
            Some(w) if w != self.current => w,
            // The same address, or none at all.
            _ => {
                self.seen = None;
                return None;
            }
        };
        if self.seen == Some(want) {
            self.seen = None;
            self.current = want;
            Some(want)
        } else {
            self.seen = Some(want);
            None
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const A: Ipv4Addr = Ipv4Addr::new(192, 0, 2, 10);
    const B: Ipv4Addr = Ipv4Addr::new(192, 0, 2, 20);
    /// A link-local address (169.254.0.0/16), written as a number.
    const LL: Ipv4Addr = Ipv4Addr::from_bits(0xA9FE_0709);

    fn listing(entries: &[(&str, Ipv4Addr)]) -> Vec<(String, Ipv4Addr)> {
        entries.iter().map(|(n, a)| (n.to_string(), *a)).collect()
    }

    #[test]
    fn an_address_or_a_name_is_taken() {
        assert_eq!(parse("192.0.2.10"), Ok(InterfaceArg::Address(A)));
        assert_eq!(parse("eth0"), Ok(InterfaceArg::Name("eth0".into())));
        assert_eq!(
            parse("Ethernet 2"),
            Ok(InterfaceArg::Name("Ethernet 2".into()))
        );
        assert!(parse("").is_err());
        assert!(parse("eth\n0").is_err());
        assert!(parse(&"x".repeat(MAX_NAME + 1)).is_err());
    }

    #[test]
    fn a_name_gives_a_routable_address_first() {
        let l = listing(&[("eth0", LL), ("wlan0", B), ("eth0", A)]);
        assert_eq!(addresses_of("eth0", &l), [LL, A]);
        assert_eq!(resolve(&InterfaceArg::Name("eth0".into()), &l), Some(A));
        assert_eq!(resolve(&InterfaceArg::Name("eth1".into()), &l), None);
        // Link-local only: that one.
        let l = listing(&[("eth0", LL)]);
        assert_eq!(resolve(&InterfaceArg::Name("eth0".into()), &l), Some(LL));
    }

    #[test]
    fn an_address_is_there_only_when_held() {
        let l = listing(&[("eth0", A)]);
        assert_eq!(resolve(&InterfaceArg::Address(A), &l), Some(A));
        assert_eq!(resolve(&InterfaceArg::Address(B), &l), None);
        for always in [Ipv4Addr::LOCALHOST, Ipv4Addr::UNSPECIFIED] {
            assert_eq!(resolve(&InterfaceArg::Address(always), &[]), Some(always));
        }
    }

    #[test]
    fn the_address_in_use_is_kept_unless_it_is_link_local() {
        assert_eq!(pick(Some(A), &[B, A]), Some(A));
        assert_eq!(pick(Some(LL), &[LL, B]), Some(B));
        assert_eq!(pick(Some(LL), &[LL]), Some(LL));
        assert_eq!(pick(Some(A), &[LL, B]), Some(B));
        assert_eq!(pick(Some(A), &[]), None);
    }

    #[test]
    fn a_new_address_is_followed_once_two_looks_agree() {
        let mut f = Follow::new(A);
        let same = listing(&[("eth0", A)]);
        let moved = listing(&[("eth0", B)]);
        assert_eq!(f.look("eth0", &same), None);
        // DHCP renewal to another address: the first look waits, the second takes it.
        assert_eq!(f.look("eth0", &moved), None);
        assert_eq!(f.look("eth0", &moved), Some(B));
        assert_eq!(f.look("eth0", &moved), None, "taken once");
        // A cable pulled: no address is no change, and the same one back is no change.
        assert_eq!(f.look("eth0", &[]), None);
        assert_eq!(f.look("eth0", &[]), None);
        assert_eq!(f.look("eth0", &moved), None);
        // A change seen once, then gone, is forgotten.
        assert_eq!(f.look("eth0", &same), None);
        assert_eq!(f.look("eth0", &moved), None);
        assert_eq!(f.look("eth0", &same), None);
    }

    #[test]
    fn link_local_fallback_then_dhcp_is_followed_both_ways() {
        let mut f = Follow::new(A);
        let fallback = listing(&[("eth0", LL)]);
        assert_eq!(f.look("eth0", &fallback), None);
        assert_eq!(f.look("eth0", &fallback), Some(LL));
        let both = listing(&[("eth0", LL), ("eth0", A)]);
        assert_eq!(f.look("eth0", &both), None);
        assert_eq!(f.look("eth0", &both), Some(A));
    }

    #[test]
    fn auto_is_its_own_word() {
        assert_eq!(parse("auto"), Ok(InterfaceArg::Auto));
        assert_eq!(InterfaceArg::Auto.to_string(), "auto");
        assert_eq!(resolve(&InterfaceArg::Auto, &listing(&[("eth0", A)])), None);
    }

    #[test]
    fn virtual_interfaces_and_shared_addresses_are_never_chosen() {
        let shared = Ipv4Addr::from_bits(0x6440_0001);
        for (n, a) in [
            ("lo", Ipv4Addr::LOCALHOST),
            ("docker0", A),
            ("virbr0", A),
            ("tailscale0", A),
            ("utun3", A),
            ("bridge0", LL),
            ("vEthernet (WSL)", A),
            ("VirtualBox Host-Only Network", A),
            ("Loopback Pseudo-Interface 1", A),
            ("eth0", shared),
        ] {
            assert!(!may_be_chosen(n, a), "{n} {a}");
        }
        for n in [
            "eth0", "enp3s0", "end0", "en0", "wlan0", "wlp2s0", "Ethernet", "Wi-Fi",
        ] {
            assert!(may_be_chosen(n, A), "{n}");
        }
        let l = listing(&[("lo", Ipv4Addr::LOCALHOST), ("docker0", A)]);
        assert_eq!(choose(&l, |_| true, None), None);
        assert_eq!(choose(&[], |_| true, None), None);
    }

    /// A wired port with nothing on it, or with no DHCP there, has a link-local address only.
    #[test]
    fn a_real_address_comes_first_then_wired_then_the_default_route() {
        let c = Ipv4Addr::new(198, 51, 100, 7);
        let l = listing(&[("wlan0", B), ("eth0", LL), ("eth1", A), ("docker0", c)]);
        let wired = |a: Ipv4Addr| a == A || a == LL;
        for route in [Some(LL), Some(B), None] {
            assert_eq!(choose(&l, wired, route), Some(("eth1".into(), A)));
        }
        // A laptop on Wi-Fi with an idle port, and a computer whose only real address is there.
        let l = listing(&[("eth0", LL), ("wlan0", B)]);
        for route in [Some(LL), Some(B), None] {
            assert_eq!(choose(&l, wired, route), Some(("wlan0".into(), B)));
        }
        // Two computers on one cable, with no DHCP: a virtual card's address is none.
        let l = listing(&[("docker0", c), ("eth0", LL)]);
        assert_eq!(choose(&l, wired, Some(c)), Some(("eth0".into(), LL)));
        // Only link-local ones: the wired one.
        let other = Ipv4Addr::from_bits(0xA9FE_0101);
        let l = listing(&[("wlan0", other), ("eth0", LL)]);
        assert_eq!(choose(&l, wired, None), Some(("eth0".into(), LL)));
        // Two wired: the default route's.
        let l = listing(&[("eth1", A), ("eth2", B)]);
        assert_eq!(choose(&l, |_| true, Some(B)), Some(("eth2".into(), B)));
        // None wired (a laptop on Wi-Fi): the default route's.
        let l = listing(&[("wlan0", B), ("wlan1", c)]);
        assert_eq!(choose(&l, |_| false, Some(c)), Some(("wlan1".into(), c)));
        // No default route either: the system's order.
        assert_eq!(choose(&l, |_| false, None), Some(("wlan0".into(), B)));
    }

    #[test]
    fn auto_moves_to_a_wired_interface_that_comes_later_once_two_looks_agree() {
        let mut r = Rechoose::new();
        let eth = Some(("eth0".to_string(), A));
        // On Wi-Fi, the pick is Wi-Fi itself: nothing to do.
        assert_eq!(
            r.look(
                0,
                "wlan0",
                Some((B, false)),
                Some(("wlan0".into(), B)),
                false
            ),
            None
        );
        // A cable: the first look waits, the second moves.
        assert_eq!(
            r.look(2_000, "wlan0", Some((B, false)), eth.clone(), true),
            None
        );
        assert_eq!(
            r.look(4_000, "wlan0", Some((B, false)), eth.clone(), true),
            eth
        );
        // On a wired one, another wired one is no reason to move.
        assert_eq!(
            r.look(
                6_000,
                "eth0",
                Some((A, true)),
                Some(("eth1".into(), B)),
                true
            ),
            None
        );
        assert_eq!(
            r.look(
                8_000,
                "eth0",
                Some((A, true)),
                Some(("eth1".into(), B)),
                true
            ),
            None
        );
    }

    #[test]
    fn auto_moves_off_an_interface_that_lost_its_address_for_long() {
        let mut r = Rechoose::new();
        let wifi = Some(("wlan0".to_string(), B));
        assert_eq!(r.look(0, "eth0", None, wifi.clone(), false), None);
        assert_eq!(r.look(10_000, "eth0", None, wifi.clone(), false), None);
        // Back in time: the wait starts again.
        assert_eq!(
            r.look(12_000, "eth0", Some((A, true)), wifi.clone(), false),
            None
        );
        assert_eq!(r.look(14_000, "eth0", None, wifi.clone(), false), None);
        assert_eq!(r.look(44_000, "eth0", None, wifi.clone(), false), None);
        assert_eq!(r.look(46_000, "eth0", None, wifi.clone(), false), wifi);
    }

    /// `auto` on `(name, address)`, looked at every 2 s until `until`: `at` gives the machine's
    /// interfaces at a time. When it moved, and where to.
    fn moves(
        on: (&str, Ipv4Addr),
        until: u64,
        at: impl Fn(u64) -> Vec<(String, Ipv4Addr)>,
    ) -> Vec<(u64, String)> {
        let (mut name, mut address) = (on.0.to_string(), on.1);
        let wired =
            |l: &[(String, Ipv4Addr)], a| l.iter().any(|(n, x)| *x == a && n.starts_with("eth"));
        let (mut r, mut out) = (Rechoose::new(), Vec::new());
        for now in (0..=until).step_by(2_000) {
            let l = at(now);
            let held = pick(Some(address), &addresses_of(&name, &l));
            let best = choose(&l, |a| wired(&l, a), None);
            let best_wired = best.as_ref().is_some_and(|(_, a)| wired(&l, *a));
            let held = held.map(|a| (a, wired(&l, a)));
            if let Some(to) = r.look(now, &name, held, best, best_wired) {
                out.push((now, to.0.clone()));
                (name, address) = to;
                r = Rechoose::new();
            }
        }
        out
    }

    #[test]
    fn auto_moves_to_a_cable_once_it_has_a_real_address() {
        let wifi = ("wlan0", B);
        // The port is listed all the while; a cable at 10 s, DHCP's address at 14 s.
        let at = |now| match now {
            0..14_000 => listing(&[("eth0", LL), wifi]),
            _ => listing(&[("eth0", A), wifi]),
        };
        assert_eq!(moves(wifi, 60_000, at), [(16_000, "eth0".to_string())]);
        // No DHCP there: Wi-Fi stays.
        let at = |_| listing(&[("eth0", LL), wifi]);
        assert_eq!(moves(wifi, 300_000, at), []);
    }

    /// Wi-Fi without an address for some seconds (another access point): an idle port is not
    /// taken for that. After 30 s it is, and left again 30 s after Wi-Fi is back.
    #[test]
    fn auto_takes_a_link_local_port_only_when_the_real_address_stays_away() {
        let wifi = ("wlan0", B);
        let gone = |from: u64, to: u64| {
            move |now: u64| match (from..to).contains(&now) {
                true => listing(&[("eth0", LL)]),
                false => listing(&[("eth0", LL), wifi]),
            }
        };
        assert_eq!(moves(wifi, 120_000, gone(10_000, 30_000)), []);
        let to = |at, name: &str| (at, name.to_string());
        assert_eq!(
            moves(wifi, 200_000, gone(10_000, 100_000)),
            [to(42_000, "eth0"), to(132_000, "wlan0")]
        );
    }

    /// Started before Wi-Fi was there, on the idle port: it does not stay on it.
    #[test]
    fn auto_leaves_a_link_local_port_for_a_real_address() {
        let at = |now| match now {
            0..6_000 => listing(&[("eth0", LL)]),
            _ => listing(&[("eth0", LL), ("wlan0", B)]),
        };
        let to = [(38_000, "wlan0".to_string())];
        assert_eq!(moves(("eth0", LL), 200_000, at), to);
        // On one cable with another computer, a second idle port: it stays where it is.
        let other = Ipv4Addr::from_bits(0xA9FE_0101);
        let at = |_| listing(&[("eth1", other), ("eth0", LL)]);
        assert_eq!(moves(("eth0", LL), 200_000, at), []);
    }

    #[test]
    fn the_wait_for_an_address_backs_off_to_a_ceiling() {
        let mut b = Backoff::new();
        let pauses: Vec<u64> = (0..9).map(|_| b.pause_ms()).collect();
        assert_eq!(
            pauses,
            [250, 500, 1_000, 2_000, 4_000, 8_000, 10_000, 10_000, 10_000]
        );
    }
}

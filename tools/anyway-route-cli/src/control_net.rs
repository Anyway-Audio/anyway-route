// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

//! What the control network object (OcaControlNetwork, docs/aes70.md "The control network")
//! says of the interface the engine is controlled over: the one its listeners are bound to,
//! as the system shows it now. Only what is read is said: a fact the system does not show
//! here is left as the face says "not known" (an all-zero hardware address, a speed of 0, an
//! index of 0, an empty host name).

use std::net::Ipv4Addr;

use anyway_route::core::control::face::SystemInterface;
use anyway_stream::net::LinkKind;

/// The interface holding an address, as the system lists it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Held {
    pub name: String,
    /// The system's index; None when it does not say.
    pub index: Option<u32>,
    pub netmask: Ipv4Addr,
}

/// What else the system shows of an interface.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct LinkFacts {
    /// The hardware address; None where it cannot be read.
    pub mac: Option<[u8; 6]>,
    /// Whether the link carries (a cable is in, Wi-Fi is associated); None where the system
    /// does not show it: the interface is then up as far as is known, since it holds the
    /// address the engine serves on.
    pub carrier: Option<bool>,
    /// The link speed in megabits a second; None where it is not shown.
    pub speed_mbps: Option<u64>,
    /// Whether the link is Wi-Fi.
    pub wireless: bool,
}

/// The interface as the control network object says it.
pub fn describe(
    address: Ipv4Addr,
    hostname: &str,
    held: &Held,
    link: &LinkFacts,
) -> SystemInterface {
    SystemInterface {
        index: held.index.unwrap_or(0),
        hostname: hostname.trim().to_string(),
        address: address.to_string(),
        prefix_len: prefix_len(held.netmask),
        mac: link.mac.unwrap_or([0; 6]),
        link_up: link.carrier.unwrap_or(true),
        speed_bps: link.speed_mbps.map_or(0, |m| m.saturating_mul(1_000_000)),
        wireless: link.wireless,
    }
}

/// The length of a netmask's prefix: its leading one bits (a mask with a hole is cut there).
pub fn prefix_len(netmask: Ipv4Addr) -> u8 {
    u32::from(netmask).leading_ones() as u8
}

/// The interface holding `address`, from the system's list; None when none holds it.
fn held(address: Ipv4Addr) -> Option<Held> {
    if_addrs::get_if_addrs()
        .ok()?
        .into_iter()
        .find_map(|i| match &i.addr {
            if_addrs::IfAddr::V4(v4) if v4.ip == address => Some(Held {
                name: i.name.clone(),
                index: i.index,
                netmask: v4.netmask,
            }),
            _ => None,
        })
}

/// A whole number read from a one-line file; None when it is not there or is not one.
#[cfg(target_os = "linux")]
fn number(path: &str) -> Option<i64> {
    std::fs::read_to_string(path).ok()?.trim().parse().ok()
}

/// What Linux shows in `/sys/class/net/<name>`: `carrier` (1 or 0; unreadable while the
/// interface is down) and `speed` in megabits a second (-1, or unreadable, when the driver
/// does not say: Wi-Fi, a virtual device).
#[cfg(target_os = "linux")]
fn shown(name: &str) -> (Option<bool>, Option<u64>) {
    shown_in("/sys/class/net", name)
}

/// [`shown`], under `root`. A name is one path component: none with `/` or `..` in it is
/// looked up. A dot alone is no such thing: a VLAN interface is named with one (`eth0.30`).
#[cfg(target_os = "linux")]
fn shown_in(root: &str, name: &str) -> (Option<bool>, Option<u64>) {
    if name.is_empty() || name == "." || name.contains('/') || name.contains("..") {
        return (None, None);
    }
    let carrier = number(&format!("{root}/{name}/carrier")).map(|c| c == 1);
    let speed = number(&format!("{root}/{name}/speed"))
        .and_then(|s| u64::try_from(s).ok())
        .filter(|s| *s > 0);
    (carrier, speed)
}

#[cfg(not(target_os = "linux"))]
fn shown(_name: &str) -> (Option<bool>, Option<u64>) {
    (None, None)
}

/// The interface holding `address` as the control network object says it, read from the
/// system now; none when no interface holds the address. The hardware address, the carrier
/// and the speed are read on Linux only (`/sys/class/net`); elsewhere they are left not known.
/// Wi-Fi is told as Anyway Stream tells it (`net::link_kind`); every other link, a kind not
/// known included, reads as wired, the only other answer the object has.
pub fn read(address: Ipv4Addr, hostname: Option<&str>) -> Vec<SystemInterface> {
    let Some(held) = held(address) else {
        return Vec::new();
    };
    let (carrier, speed_mbps) = shown(&held.name);
    let link = LinkFacts {
        mac: crate::nmos::mac_of(&held.name),
        carrier,
        speed_mbps,
        wireless: anyway_stream::net::link_kind(address) == LinkKind::Wireless,
    };
    vec![describe(address, hostname.unwrap_or(""), &held, &link)]
}

#[cfg(test)]
mod tests {
    use super::*;

    fn held(netmask: [u8; 4]) -> Held {
        Held {
            name: "eth0".into(),
            index: Some(2),
            netmask: Ipv4Addr::from(netmask),
        }
    }

    /// A VLAN interface (`eth0.30`) has a speed and a carrier like any other; only a name
    /// that would leave the folder is not looked up.
    #[cfg(target_os = "linux")]
    #[test]
    fn a_vlan_interfaces_speed_is_read_and_no_name_leaves_the_folder() {
        let root = std::env::temp_dir().join(format!("anyway-route-sysnet-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let net = root.join("net");
        for (name, speed) in [("eth0.30", "2500\n"), ("eth0", "1000\n")] {
            std::fs::create_dir_all(net.join(name)).unwrap();
            std::fs::write(net.join(name).join("speed"), speed).unwrap();
            std::fs::write(net.join(name).join("carrier"), "1\n").unwrap();
        }
        std::fs::write(root.join("speed"), "7\n").unwrap();
        std::fs::write(root.join("carrier"), "1\n").unwrap();
        let net = net.to_str().unwrap();
        assert_eq!(shown_in(net, "eth0.30"), (Some(true), Some(2500)));
        assert_eq!(shown_in(net, "eth0"), (Some(true), Some(1000)));
        for no in [
            "",
            ".",
            "..",
            "../net/eth0",
            "eth0/../eth0",
            "eth0/",
            "/",
            "eth0..30",
        ] {
            assert_eq!(shown_in(net, no), (None, None), "{no:?}");
        }
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn what_is_read_is_said_as_read() {
        let link = LinkFacts {
            mac: Some([2, 0, 0, 0, 0, 1]),
            carrier: Some(true),
            speed_mbps: Some(1000),
            wireless: false,
        };
        assert_eq!(
            describe(
                Ipv4Addr::new(192, 0, 2, 10),
                "studio\n",
                &held([255, 255, 255, 0]),
                &link
            ),
            SystemInterface {
                index: 2,
                hostname: "studio".into(),
                address: "192.0.2.10".into(),
                prefix_len: 24,
                mac: [2, 0, 0, 0, 0, 1],
                link_up: true,
                speed_bps: 1_000_000_000,
                wireless: false,
            }
        );
        let down = LinkFacts {
            carrier: Some(false),
            wireless: true,
            ..link
        };
        let said = describe(
            Ipv4Addr::new(192, 0, 2, 10),
            "",
            &held([255, 255, 0, 0]),
            &down,
        );
        assert!(!said.link_up);
        assert!(said.wireless);
        assert_eq!(said.prefix_len, 16);
    }

    #[test]
    fn what_is_not_read_is_left_not_known() {
        let nothing = Held {
            index: None,
            ..held([255, 255, 255, 252])
        };
        let said = describe(
            Ipv4Addr::new(192, 0, 2, 10),
            "",
            &nothing,
            &LinkFacts::default(),
        );
        assert_eq!(said.index, 0);
        assert_eq!(said.hostname, "");
        assert_eq!(said.mac, [0; 6]);
        assert_eq!(said.speed_bps, 0);
        assert_eq!(said.prefix_len, 30);
        // It holds the address the engine serves on: up, as far as is known.
        assert!(said.link_up);
    }

    #[test]
    fn a_prefix_is_the_masks_leading_ones() {
        assert_eq!(prefix_len(Ipv4Addr::new(0, 0, 0, 0)), 0);
        assert_eq!(prefix_len(Ipv4Addr::new(255, 0, 0, 0)), 8);
        assert_eq!(prefix_len(Ipv4Addr::new(255, 255, 255, 255)), 32);
        assert_eq!(prefix_len(Ipv4Addr::new(255, 255, 0, 255)), 16);
    }

    #[test]
    fn loopback_is_read_and_an_address_no_interface_holds_gives_none() {
        let lo = read(Ipv4Addr::LOCALHOST, Some("studio"));
        assert_eq!(lo.len(), 1, "{lo:?}");
        assert_eq!(lo[0].address, "127.0.0.1");
        assert_eq!(lo[0].prefix_len, 8);
        assert_eq!(lo[0].hostname, "studio");
        assert!(!lo[0].wireless);
        // TEST-NET-1: held by no interface.
        assert!(read(Ipv4Addr::new(192, 0, 2, 199), None).is_empty());
    }
}

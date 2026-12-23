// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

//! Devices that state one device ID. Two that answer at the same time are two devices to every
//! screen, whatever ID they state: both are shown, a route is made on the one pressed, and
//! this line says why there are two.

use super::{address_host, display_name, matrix, Device};

/// Gives every device that shares its name with another on the screen its address to be told by
/// ([`Device::apart`]): its host, and its port too where two of one name are on one host. The
/// address, not a number: a number would change sides when one of them goes.
pub fn set_apart(devices: &mut [Device]) {
    // Each shown: (its name, its address, its host); the devices only found are told by host.
    let mut shown: Vec<(String, String, String)> = Vec::new();
    {
        let engines = super::engines(devices);
        for e in &engines {
            let at = authority(&e.id);
            shown.push((display_name(e.own_name()), at.to_string(), host(&e.id)));
        }
        for f in matrix::found_devices(devices, &engines) {
            if !super::is_blank(&f.name) && !shown.iter().any(|x| x.0 == f.name && x.2 == f.host) {
                shown.push((f.name, f.host.clone(), f.host));
            }
        }
    }
    let mut told: Vec<String> = Vec::new();
    for d in devices.iter_mut().filter(|d| d.is_engine()) {
        let (name, at) = (display_name(d.own_name()), authority(&d.id).to_string());
        let host = host(&d.id);
        let others = || shown.iter().filter(|x| alike(&x.0, &name) && x.1 != at);
        d.apart = if name == at || others().next().is_none() {
            String::new()
        } else if others().any(|x| x.2 == host) {
            at
        } else {
            host
        };
        if !d.apart.is_empty() {
            told.push(d.shown_name());
        }
    }
    // One whose own name reads as another's name with its address: told by its own address too.
    for d in devices.iter_mut().filter(|d| d.is_engine()) {
        if d.apart.is_empty() && told.iter().any(|t| alike(t, d.own_name())) {
            d.apart = host(&d.id);
        }
    }
}

/// Whether two names look the same on a screen: but for the spaces around and between words.
pub(super) fn alike(a: &str, b: &str) -> bool {
    a.split_whitespace().eq(b.split_whitespace())
}

fn authority(id: &str) -> &str {
    super::url_authority(id).unwrap_or(id)
}

fn host(id: &str) -> String {
    address_host(id).to_string()
}

/// "A", "A and B", "A, B and C".
pub fn and_list(names: &[String]) -> String {
    match names {
        [] => String::new(),
        [one] => one.clone(),
        [first @ .., last] => format!("{} and {last}", first.join(", ")),
    }
}

/// The line for the devices `names` (two or more) that answer at the same time and state one
/// device ID: two computers made from one disk image, or one device reached at two addresses.
pub fn same_id_words(names: &[String]) -> String {
    let list = and_list(names);
    format!(
        "{list} state the same ID: the same device at two addresses, or two copies of one system"
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn engine(id: &str, name: &str) -> Device {
        Device {
            id: id.into(),
            name: name.into(),
            engine: Some(true),
            reachable: true,
            ..Device::default()
        }
    }

    #[test]
    fn devices_of_one_name_are_told_by_their_addresses_and_others_are_left_alone() {
        let mut ds = vec![
            engine("ws://192.0.2.8:65001/", "Laptop"),
            engine("ws://192.0.2.7:65001/", "Laptop"),
            engine("ws://192.0.2.9:65001/", "Desk"),
            // Two on one computer: the port tells them.
            engine("ws://192.0.2.10:65001/", "Pi"),
            engine("ws://192.0.2.10:8080/", "Pi"),
        ];
        set_apart(&mut ds);
        let names: Vec<String> = ds.iter().map(Device::shown_name).collect();
        assert_eq!(
            names,
            [
                "Laptop (192.0.2.8)",
                "Laptop (192.0.2.7)",
                "Desk",
                "Pi (192.0.2.10:65001)",
                "Pi (192.0.2.10:8080)"
            ]
        );
        assert_eq!(ds[0].own_name(), "Laptop");
        // A space behind a name is not seen, and a name can be written as another's with its
        // address.
        let mut sly = vec![
            engine("ws://192.0.2.1:65001/", "Laptop"),
            engine("ws://192.0.2.2:65001/", "Laptop "),
            engine("ws://192.0.2.3:65001/", "Laptop (192.0.2.1)"),
        ];
        set_apart(&mut sly);
        let names: Vec<String> = sly.iter().map(Device::shown_name).collect();
        assert_eq!(names[0], "Laptop (192.0.2.1)");
        assert_eq!(names[1], "Laptop  (192.0.2.2)");
        assert_eq!(names[2], "Laptop (192.0.2.1) (192.0.2.3)");
        // One of them gone: the other needs no address any more.
        ds.remove(0);
        set_apart(&mut ds);
        assert_eq!(ds[0].shown_name(), "Laptop");
    }

    #[test]
    fn devices_of_one_name_keep_the_order_they_were_first_shown_in() {
        let mut a = engine("ws://192.0.2.7:65001/", "Laptop");
        let mut b = engine("ws://192.0.2.8:65001/", "Laptop");
        (a.rank, b.rank) = (3, 4);
        let ids = |ds: &[Device]| -> Vec<String> {
            super::super::engines(ds)
                .iter()
                .map(|d| d.id.clone())
                .collect()
        };
        let was = ids(&[a.clone(), b.clone()]);
        assert_eq!(was, [a.id.clone(), b.id.clone()]);
        // The first changes its address to one behind the other's: it stays first.
        a.id = "ws://192.0.2.9:65001/".into();
        assert_eq!(ids(&[b.clone(), a.clone()]), [a.id, b.id]);
    }

    #[test]
    fn the_line_names_each_device_and_covers_both_causes() {
        let n = |v: &[&str]| v.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        assert_eq!(
            same_id_words(&n(&["Laptop", "Laptop (2)"])),
            "Laptop and Laptop (2) state the same ID: the same device at two addresses, or two copies of one system"
        );
        assert!(same_id_words(&n(&["A", "B", "C"])).starts_with("A, B and C state the same ID"));
    }
}

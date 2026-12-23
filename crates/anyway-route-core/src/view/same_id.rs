// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

//! Devices that state one device ID. Two that answer at the same time are two devices to every
//! screen, whatever ID they state: both are shown, a route is made on the one pressed, and
//! this line says why there are two.

/// The line for the devices `names` (two or more) that answer at the same time and state one
/// device ID: two computers made from one disk image, or one device reached at two addresses.
pub fn same_id_words(names: &[String]) -> String {
    let list = match names {
        [] => String::new(),
        [one] => one.clone(),
        [first @ .., last] => format!("{} and {last}", first.join(", ")),
    };
    format!(
        "{list} state the same ID: the same device at two addresses, or two copies of one system"
    )
}

#[cfg(test)]
mod tests {
    use super::*;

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

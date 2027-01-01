// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

//! GetChecks, as a controller reads it.

use super::*;
use anyway_control_face::numbers::{check, device};

#[test]
fn a_controller_reads_one_check_of_each_kind() {
    let d = Dir::new("get-checks");
    let core = open(&d);
    let (mut dev, _, x, mut p, _) = rig(&core);
    let (all,): (Vec<CheckEntry>,) = p.call(&mut dev, x, device::GET_CHECKS, &()).unwrap();
    let kinds: Vec<u16> = all.iter().map(|c| c.kind).collect();
    assert_eq!(kinds, check::KINDS.map(|k| k.0));
}

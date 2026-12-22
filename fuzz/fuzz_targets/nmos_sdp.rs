// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

//! The SDP an NMOS controller gives a receiver (IS-05 transport file): `read_sdp`,
//! `check_receivable` and `with_leg` of `anyway_route_core::nmos::connection`. Never
//! panics or hangs; a file taken is within the stored-description bound and names a stream
//! with channels and a name; a leg written in still reads.

#![no_main]

use anyway_route_core::nmos::connection::{check_receivable, read_sdp, with_leg};
use anyway_route_core::nmos::model::is05::{ReceiverLeg, TransportFile};
use anyway_route_core::patch::MAX_SDP;
use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    let Ok(text) = std::str::from_utf8(data) else {
        return;
    };
    let file = TransportFile {
        data: Some(text.to_string()),
        kind: Some("application/sdp".into()),
    };
    let Ok((sdp, stream)) = read_sdp(&file) else {
        return;
    };
    assert!(sdp.len() <= MAX_SDP);
    assert!(stream.channels > 0 && !stream.name.is_empty());
    let _ = check_receivable(&stream);
    // No leg: the SDP as it is, or refused.
    if let Ok(same) = with_leg(&sdp, None) {
        assert_eq!(same, sdp);
    }
    // A leg that moves the group, the port and the source: what is written still reads.
    let leg = ReceiverLeg {
        multicast_ip: Some(Some("239.69.200.1".parse().expect("an address"))),
        destination_port: Some(anyway_route_core::nmos::model::is05::PortOrAuto::Port(5006)),
        source_ip: Some(Some("192.0.2.77".parse().expect("an address"))),
        ..ReceiverLeg::default()
    };
    if let Ok(written) = with_leg(&sdp, Some(&leg)) {
        let again = TransportFile {
            data: Some(written.clone()),
            kind: Some("application/sdp".into()),
        };
        // Longer than the bound is the one way a rewritten SDP may stop reading.
        if written.len() <= MAX_SDP {
            read_sdp(&again).unwrap_or_else(|e| panic!("{e:?}\n{written}"));
        }
    }
});

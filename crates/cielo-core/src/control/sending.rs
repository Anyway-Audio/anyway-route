// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! The rules of an output endpoint (a send), one set for every host of the face: Cielo's
//! engine and the sound card's service (owner ruling D12: the card's output-endpoint rules are
//! Cielo's sending rules). docs/aes70.md, "Sends", has them in words.
//!
//! How the card design's proposal (card-aes70-device-design.md, 3.3 and 3.6) lands on these
//! rules, which Cielo had already published when it was written:
//! - its fine states 8 sending, 9 waiting for the clock, 10 sending free-running and 11
//!   withdrawn are a send's fine states 1 sending, 5 no PTP clock, 1 with flag 2 (own clock)
//!   and 0 disabled, in the extension's send states (GetSendStates), not in GetStates;
//! - its "another source carries its name" is flag 16 (`SendFlags::name_taken`) on a send that
//!   goes on sending, and, where a host is asked for strict names, fine state 11 with ErrorHalt
//!   error code 5 (codes 3 and 4 were already Cielo's);
//! - its counters "Packets sent" and "Sent without the card's audio" are counters 1 "Sent
//!   packets" and 4 "Source gaps"; "Reopens" has no counter (a send's counters start from zero
//!   at each open).

use aes70_device::model::{
    OcaIODirection, OcaMediaFrameFormat, OcaMediaStreamCastMode, OcaMediaStreamEndpoint,
    OcaMediaStreamEndpointState as EpState, OcaMediaStreamEndpointStatus, OcaMediaStreamMode,
    OcaMultiMap, OcaPortID, OcaSecurityType, OcaStatus,
};

use super::adaptation;
use crate::patch::{SendStream, MAX_SEND_CHANNELS};
use crate::send_state::{SendFine, SendFlags, SendState};

/// The roles of a send's counters, IDs 1 to 4, in the order of SendState::counters.
pub const SEND_COUNTER_ROLES: [&str; 4] =
    ["Sent packets", "Failed packets", "Resyncs", "Source gaps"];
/// ErrorHalt's error code for a send whose stored format the host cannot send.
pub const ERROR_SEND_FORMAT: u16 = 3;
/// ErrorHalt's error code for a send whose address another origin announces.
pub const ERROR_SEND_CONFLICT: u16 = 4;
/// ErrorHalt's error code for a send halted because another origin announces a stream of its
/// name (strict names only; else the send goes on, flagged).
pub const ERROR_SEND_NAME: u16 = 5;

pub(super) fn input_port(index: u16) -> OcaPortID {
    OcaPortID {
        direction: OcaIODirection::Input,
        index,
    }
}

/// Where a send goes, as "a.b.c.d:port".
pub fn destination(s: &SendStream) -> String {
    format!("{}:{}", s.group, s.port)
}

/// A send's stream mode: its stored format and its channel count.
pub fn stream_mode(s: &SendStream) -> OcaMediaStreamMode {
    let f = &s.format;
    let packet_time = match f.sample_rate {
        0 => 0.0,
        rate => (f64::from(f.frames_per_packet) / f64::from(rate)) as f32,
    };
    OcaMediaStreamMode {
        frame_format: OcaMediaFrameFormat::RTP,
        encoding_type: f.encoding.clone(),
        sampling_rate: f.sample_rate as f32,
        channel_count: s.sources.len() as u16,
        packet_time,
    }
}

/// The output endpoint of a send; the description is in its adaptation data while it is open.
pub fn endpoint_of(s: &SendStream, state: Option<&SendState>) -> OcaMediaStreamEndpoint {
    let map = (1..).zip(&s.sources).map(|(k, &n)| (k, input_port(n)));
    OcaMediaStreamEndpoint {
        id_internal: s.id,
        id_external: s.uid.clone().into_bytes(),
        direction: OcaIODirection::Output,
        user_label: s.name.clone(),
        network_assignment_i_ds: Vec::new(),
        stream_mode_capability_i_ds: Vec::new(),
        clock_o_no: 0,
        channel_map_dynamic: true,
        channel_map: OcaMultiMap(map.collect()),
        alignment_level: 0.0,
        current_stream_mode: stream_mode(s),
        security_type: OcaSecurityType::None,
        stream_cast_mode: OcaMediaStreamCastMode::Multicast,
        adaptation_data: adaptation::write_send(
            &s.name,
            &s.uid,
            &destination(s),
            state.and_then(|st| st.sdp.as_deref()),
        ),
        redundant_set_id: 0,
    }
}

/// The standard state for a send's state; a send with no state yet reads as Ready.
pub fn status_for(fine: Option<SendFine>) -> OcaMediaStreamEndpointStatus {
    let (state, error_code) = match fine {
        Some(SendFine::Disabled) => (EpState::NotReady, 0),
        Some(SendFine::Opening) => (EpState::Connected, 0),
        Some(SendFine::Sending) => (EpState::Running, 0),
        Some(SendFine::Unsupported) => (EpState::ErrorHalt, ERROR_SEND_FORMAT),
        Some(SendFine::Conflict) => (EpState::ErrorHalt, ERROR_SEND_CONFLICT),
        Some(SendFine::NameConflict) => (EpState::ErrorHalt, ERROR_SEND_NAME),
        _ => (EpState::Ready, 0),
    };
    OcaMediaStreamEndpointStatus { state, error_code }
}

/// A send's channel map as its sources: channels 1 to n, each once, n at most
/// MAX_SEND_CHANNELS, each port an input of the device; else ParameterOutOfRange.
pub fn sources_of(map: &OcaMultiMap<u16, OcaPortID>, inputs: usize) -> Result<Vec<u16>, OcaStatus> {
    let mut entries: Vec<(u16, OcaPortID)> = map.0.clone();
    entries.sort_by_key(|(channel, _)| *channel);
    let n = entries.len();
    let covered = entries
        .iter()
        .zip(1u16..)
        .all(|((channel, _), k)| *channel == k);
    let known = entries.iter().all(|(_, p)| {
        p.direction == OcaIODirection::Input && p.index >= 1 && usize::from(p.index) <= inputs
    });
    if n == 0 || n > MAX_SEND_CHANNELS || !covered || !known {
        return Err(OcaStatus::ParameterOutOfRange);
    }
    Ok(entries.into_iter().map(|(_, p)| p.index).collect())
}

/// A send's fine state as the extension carries it.
pub fn fine_number(fine: SendFine) -> u8 {
    match fine {
        SendFine::Disabled => 0,
        SendFine::Sending => 1,
        SendFine::Opening => 2,
        SendFine::NeedsWired => 3,
        SendFine::NoNetwork => 4,
        SendFine::NoClock => 5,
        SendFine::NoSource => 6,
        SendFine::SourceMissing => 7,
        SendFine::Failed => 8,
        SendFine::Unsupported => 9,
        SendFine::Conflict => 10,
        SendFine::NameConflict => 11,
    }
}

/// A send's flags as the extension carries them: high_latency 1, own_clock 2, packets_failing
/// 4, serving_clock 8, name_taken 16.
pub fn flag_bits(f: &SendFlags) -> u16 {
    [
        f.high_latency,
        f.own_clock,
        f.packets_failing,
        f.serving_clock,
        f.name_taken,
    ]
    .iter()
    .enumerate()
    .filter(|(_, on)| **on)
    .fold(0, |bits, (i, _)| bits | 1 << i)
}

/// What AddEndpoint asks of a send's address: read from its adaptation data only for a host
/// that takes it (else empty, the data not read), and refused as the format says.
pub fn requested_at(data: &[u8], read: bool) -> Result<adaptation::SendAt, OcaStatus> {
    if !read || data.is_empty() {
        return Ok(adaptation::SendAt::default());
    }
    match adaptation::parse_send(data) {
        Ok(a) => Ok(a.at),
        Err(adaptation::SendDataError::Malformed(_)) => Err(OcaStatus::ParameterError),
        Err(adaptation::SendDataError::OutOfRange(_)) => Err(OcaStatus::ParameterOutOfRange),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_name_conflict_halts_with_error_code_5_and_its_fine_state_is_11() {
        let s = status_for(Some(SendFine::NameConflict));
        assert_eq!(s.state, EpState::ErrorHalt);
        assert_eq!(s.error_code, ERROR_SEND_NAME);
        assert_eq!(ERROR_SEND_NAME, 5);
        assert_eq!(fine_number(SendFine::NameConflict), 11);
    }

    #[test]
    fn the_published_codes_and_numbers_are_unchanged() {
        let code = |f| status_for(Some(f)).error_code;
        assert_eq!(code(SendFine::Unsupported), 3);
        assert_eq!(code(SendFine::Conflict), 4);
        assert_eq!(status_for(None).state, EpState::Ready);
        let fines = [
            SendFine::Disabled,
            SendFine::Sending,
            SendFine::Opening,
            SendFine::NeedsWired,
            SendFine::NoNetwork,
            SendFine::NoClock,
            SendFine::NoSource,
            SendFine::SourceMissing,
            SendFine::Failed,
            SendFine::Unsupported,
            SendFine::Conflict,
        ];
        for (n, f) in fines.into_iter().enumerate() {
            assert_eq!(usize::from(fine_number(f)), n);
        }
    }

    #[test]
    fn a_name_taken_by_another_origin_is_flag_16() {
        let f = SendFlags {
            name_taken: true,
            ..SendFlags::default()
        };
        assert_eq!(flag_bits(&f), 16);
        let all = SendFlags {
            high_latency: true,
            own_clock: true,
            packets_failing: true,
            serving_clock: true,
            name_taken: true,
        };
        assert_eq!(flag_bits(&all), 31);
    }

    #[test]
    fn adaptation_data_is_read_only_for_a_host_that_takes_an_address() {
        let bad = b"not the format";
        assert_eq!(requested_at(bad, false), Ok(adaptation::SendAt::default()));
        assert_eq!(requested_at(bad, true), Err(OcaStatus::ParameterError));
        assert_eq!(requested_at(b"", true), Ok(adaptation::SendAt::default()));
        let far = b"cielo-send 1\nname: D\ngroup: 192.0.2.1\n";
        assert_eq!(requested_at(far, true), Err(OcaStatus::ParameterOutOfRange));
        let good = b"cielo-send 1\nname: D\ngroup: 239.69.1.2\nport: 5006\nsession: 9\n";
        let at = requested_at(good, true).unwrap();
        assert_eq!(at.port, Some(5006));
        assert_eq!(at.session, Some(9));
    }
}

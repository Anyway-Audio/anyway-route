// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

//! Made from words/*.json by scripts/words.sh: change those, not this.

use super::{How, Kind, Message, Place};

/// Every message, in the order of the numbers.
pub const MESSAGES: &[Message] = &[
    // alert_clock_unlocked
    Message {
        number: 1000,
        places: &[
        ],
    },
    // alert_clock_leader_changed
    Message {
        number: 1001,
        places: &[
            Place { name: "from", kind: Kind::Literal, how: How::Plain, list: false },
            Place { name: "to", kind: Kind::Literal, how: How::Plain, list: false },
        ],
    },
    // alert_clock_leader_thrashing
    Message {
        number: 1002,
        places: &[
            Place { name: "changes", kind: Kind::Count, how: How::Plain, list: false },
            Place { name: "span", kind: Kind::Duration, how: How::Min0, list: false },
            Place { name: "clocks", kind: Kind::Literal, how: How::Plain, list: true },
        ],
    },
    // alert_clock_leader_contested
    Message {
        number: 1003,
        places: &[
            Place { name: "leader", kind: Kind::Literal, how: How::Plain, list: false },
        ],
    },
    // alert_clock_leader_stepped
    Message {
        number: 1004,
        places: &[
            Place { name: "by", kind: Kind::Duration, how: How::Ms1, list: false },
            Place { name: "leader", kind: Kind::Literal, how: How::Plain, list: false },
        ],
    },
    // alert_clock_leader_stepped_several
    Message {
        number: 1005,
        places: &[
            Place { name: "by", kind: Kind::Duration, how: How::Ms1, list: false },
            Place { name: "leader", kind: Kind::Literal, how: How::Plain, list: false },
            Place { name: "count", kind: Kind::Count, how: How::Plain, list: false },
            Place { name: "last", kind: Kind::Duration, how: How::Ms1, list: false },
            Place { name: "last_leader", kind: Kind::Literal, how: How::Plain, list: false },
        ],
    },
    // alert_clock_path_delay_jumped
    Message {
        number: 1006,
        places: &[
            Place { name: "from", kind: Kind::Duration, how: How::Us0, list: false },
            Place { name: "to", kind: Kind::Duration, how: How::Us0, list: false },
            Place { name: "leader", kind: Kind::Literal, how: How::Plain, list: false },
        ],
    },
    // alert_clock_path_delay_jumped_several
    Message {
        number: 1007,
        places: &[
            Place { name: "from", kind: Kind::Duration, how: How::Us0, list: false },
            Place { name: "to", kind: Kind::Duration, how: How::Us0, list: false },
            Place { name: "leader", kind: Kind::Literal, how: How::Plain, list: false },
            Place { name: "count", kind: Kind::Count, how: How::Plain, list: false },
            Place { name: "low", kind: Kind::Duration, how: How::Us0, list: false },
            Place { name: "high", kind: Kind::Duration, how: How::Us0, list: false },
        ],
    },
    // alert_clock_sync_rate
    Message {
        number: 1008,
        places: &[
            Place { name: "rate", kind: Kind::Decimal, how: How::D1, list: false },
            Place { name: "stated", kind: Kind::Decimal, how: How::D1, list: false },
        ],
    },
    // alert_clock_management_refused
    Message {
        number: 1009,
        places: &[
            Place { name: "count", kind: Kind::Count, how: How::Plain, list: false },
            Place { name: "span", kind: Kind::Duration, how: How::S0, list: false },
        ],
    },
    // alert_clock_step_held
    Message {
        number: 1010,
        places: &[
            Place { name: "by", kind: Kind::Duration, how: How::Ms1, list: false },
            Place { name: "domain", kind: Kind::Literal, how: How::Plain, list: false },
        ],
    },
    // alert_clock_leader_refused
    Message {
        number: 1011,
        places: &[
            Place { name: "clocks", kind: Kind::Literal, how: How::Plain, list: true },
        ],
    },
    // alert_still_heard
    Message {
        number: 1012,
        places: &[
            Place { name: "next", kind: Kind::Name, how: How::Plain, list: false },
            Place { name: "outputs", kind: Kind::Name, how: How::Plain, list: true },
            Place { name: "streams", kind: Kind::Name, how: How::Plain, list: true },
        ],
    },
    // alert_still_heard_many
    Message {
        number: 1013,
        places: &[
            Place { name: "next", kind: Kind::Name, how: How::Plain, list: false },
            Place { name: "count", kind: Kind::Count, how: How::Plain, list: false },
            Place { name: "streams", kind: Kind::Name, how: How::Plain, list: true },
        ],
    },
    // alert_clock_another_program
    Message {
        number: 1014,
        places: &[
        ],
    },
    // alert_as_it_is
    Message {
        number: 1015,
        places: &[
            Place { name: "words", kind: Kind::Literal, how: How::Plain, list: false },
        ],
    },
    // alert_silence
    Message {
        number: 1016,
        places: &[
        ],
    },
    // alert_sync_lost
    Message {
        number: 1017,
        places: &[
        ],
    },
    // alert_resyncing
    Message {
        number: 1018,
        places: &[
        ],
    },
    // alert_margin_low
    Message {
        number: 1019,
        places: &[
        ],
    },
    // alert_patch_recovered
    Message {
        number: 1020,
        places: &[
        ],
    },
    // alert_patch_unreadable
    Message {
        number: 1021,
        places: &[
        ],
    },
    // alert_changes_not_kept
    Message {
        number: 1022,
        places: &[
        ],
    },
    // alert_pinned
    Message {
        number: 1023,
        places: &[
        ],
    },
    // alert_patch_edited
    Message {
        number: 1024,
        places: &[
        ],
    },
    // alert_streams_seen_full
    Message {
        number: 1025,
        places: &[
        ],
    },
    // alert_devices_found_full
    Message {
        number: 1026,
        places: &[
        ],
    },
    // alert_keys_not_announced
    Message {
        number: 1027,
        places: &[
        ],
    },
    // alert_clock_role_changed
    Message {
        number: 1028,
        places: &[
        ],
    },
    // alert_address_taken
    Message {
        number: 1029,
        places: &[
        ],
    },
    // alert_unit_replaced
    Message {
        number: 1030,
        places: &[
        ],
    },
    // alert_same_device_id
    Message {
        number: 1031,
        places: &[
        ],
    },
    // alert_nmos_other_system
    Message {
        number: 1032,
        places: &[
        ],
    },
    // alert_nmos_system_ptp_domain
    Message {
        number: 1033,
        places: &[
        ],
    },
    // alert_nmos_slow_heartbeat
    Message {
        number: 1034,
        places: &[
        ],
    },
    // alert_address_shared
    Message {
        number: 1035,
        places: &[
        ],
    },
    // alert_patch_over_profile
    Message {
        number: 1036,
        places: &[
        ],
    },
    // alert_nmos_registry_refuses
    Message {
        number: 1037,
        places: &[
        ],
    },
    // alert_sound_given_up
    Message {
        number: 1038,
        places: &[
        ],
    },
    // alert_may_be_another
    Message {
        number: 1039,
        places: &[
        ],
    },
    // alert_channels_missing
    Message {
        number: 1040,
        places: &[
        ],
    },
    // alert_output_away
    Message {
        number: 1041,
        places: &[
        ],
    },
    // alert_output_failed
    Message {
        number: 1042,
        places: &[
        ],
    },
    // alert_patch_not_saved
    Message {
        number: 1043,
        places: &[
        ],
    },
    // alert_spare_plays
    Message {
        number: 1044,
        places: &[
        ],
    },
    // alert_line_address_shared
    Message {
        number: 1045,
        places: &[
        ],
    },
    // alert_line_receiver
    Message {
        number: 1046,
        places: &[
        ],
    },
    // alert_line_silent
    Message {
        number: 1047,
        places: &[
        ],
    },
    // alert_line_other_clock
    Message {
        number: 1048,
        places: &[
        ],
    },
    // alert_line_name_taken
    Message {
        number: 1049,
        places: &[
        ],
    },
    // alert_lines_file
    Message {
        number: 1050,
        places: &[
        ],
    },
    // alert_line_source
    Message {
        number: 1051,
        places: &[
        ],
    },
    // alert_lines_taken_away
    Message {
        number: 1052,
        places: &[
        ],
    },
    // alert_line_versions
    Message {
        number: 1053,
        places: &[
        ],
    },
    // alert_line_loses
    Message {
        number: 1054,
        places: &[
        ],
    },
    // alert_two_of_one_name
    Message {
        number: 1055,
        places: &[
        ],
    },
    // alert_original_back
    Message {
        number: 1056,
        places: &[
        ],
    },
    // alert_place_taken
    Message {
        number: 1057,
        places: &[
        ],
    },
    // alert_join_no_cable
    Message {
        number: 1058,
        places: &[
        ],
    },
    // alert_join_other_clock
    Message {
        number: 1059,
        places: &[
        ],
    },
    // alert_join_not_followed
    Message {
        number: 1060,
        places: &[
        ],
    },
    // alert_why_address_again
    Message {
        number: 1061,
        places: &[
            Place { name: "stream", kind: Kind::Name, how: How::Plain, list: false },
            Place { name: "other", kind: Kind::Name, how: How::Plain, list: false },
        ],
    },
    // alert_why_not_played
    Message {
        number: 1062,
        places: &[
        ],
    },
    // alert_why_route_again
    Message {
        number: 1063,
        places: &[
        ],
    },
    // alert_why_gone
    Message {
        number: 1064,
        places: &[
            Place { name: "stream", kind: Kind::Name, how: How::Plain, list: false },
            Place { name: "other", kind: Kind::Name, how: How::Plain, list: false },
        ],
    },
    // alert_why_same_device
    Message {
        number: 1065,
        places: &[
        ],
    },
    // alert_why_same_by_id
    Message {
        number: 1066,
        places: &[
        ],
    },
    // alert_why_same_by_session
    Message {
        number: 1067,
        places: &[
        ],
    },
    // alert_why_announced_at
    Message {
        number: 1068,
        places: &[
            Place { name: "stream", kind: Kind::Name, how: How::Plain, list: false },
            Place { name: "group", kind: Kind::Literal, how: How::Plain, list: false },
            Place { name: "port", kind: Kind::Count, how: How::Plain, list: false },
        ],
    },
    // alert_why_newcomer
    Message {
        number: 1069,
        places: &[
            Place { name: "address", kind: Kind::Literal, how: How::Plain, list: false },
            Place { name: "stream", kind: Kind::Name, how: How::Plain, list: false },
            Place { name: "seconds", kind: Kind::Count, how: How::Plain, list: false },
        ],
    },
    // alert_why_moved
    Message {
        number: 1070,
        places: &[
            Place { name: "stream", kind: Kind::Name, how: How::Plain, list: false },
            Place { name: "address", kind: Kind::Literal, how: How::Plain, list: false },
        ],
    },
    // alert_why_left
    Message {
        number: 1071,
        places: &[
            Place { name: "address", kind: Kind::Literal, how: How::Plain, list: false },
            Place { name: "stream", kind: Kind::Name, how: How::Plain, list: false },
        ],
    },
    // alert_why_not_its
    Message {
        number: 1072,
        places: &[
            Place { name: "address", kind: Kind::Literal, how: How::Plain, list: false },
            Place { name: "stream", kind: Kind::Name, how: How::Plain, list: false },
        ],
    },
    // alert_why_another
    Message {
        number: 1073,
        places: &[
            Place { name: "address", kind: Kind::Literal, how: How::Plain, list: false },
            Place { name: "stream", kind: Kind::Name, how: How::Plain, list: false },
        ],
    },
    // alert_also_sending
    Message {
        number: 1074,
        places: &[
            Place { name: "address", kind: Kind::Literal, how: How::Plain, list: false },
        ],
    },
    // alert_why_shared
    Message {
        number: 1075,
        places: &[
            Place { name: "other", kind: Kind::Name, how: How::Plain, list: false },
            Place { name: "stream", kind: Kind::Name, how: How::Plain, list: false },
        ],
    },
    // alert_why_new_session
    Message {
        number: 1076,
        places: &[
            Place { name: "stream", kind: Kind::Name, how: How::Plain, list: false },
            Place { name: "from", kind: Kind::Literal, how: How::Plain, list: false },
            Place { name: "at", kind: Kind::Literal, how: How::Plain, list: false },
        ],
    },
    // alert_why_channel_gone
    Message {
        number: 1077,
        places: &[
            Place { name: "stream", kind: Kind::Name, how: How::Plain, list: false },
            Place { name: "channel", kind: Kind::Count, how: How::Plain, list: false },
        ],
    },
    // alert_streams_waiting
    Message {
        number: 1078,
        places: &[
            Place { name: "listed", kind: Kind::Count, how: How::Plain, list: false },
            Place { name: "waiting", kind: Kind::Count, how: How::Plain, list: false },
        ],
    },
    // alert_streams_waiting_more
    Message {
        number: 1079,
        places: &[
            Place { name: "listed", kind: Kind::Count, how: How::Plain, list: false },
            Place { name: "waiting", kind: Kind::Count, how: How::Plain, list: false },
        ],
    },
    // alert_sap_full
    Message {
        number: 1080,
        places: &[
            Place { name: "sessions", kind: Kind::Count, how: How::Plain, list: false },
            Place { name: "seconds", kind: Kind::Count, how: How::Plain, list: false },
        ],
    },
    // alert_devices_found
    Message {
        number: 1081,
        places: &[
            Place { name: "found", kind: Kind::Count, how: How::Plain, list: false },
            Place { name: "listed", kind: Kind::Count, how: How::Plain, list: false },
        ],
    },
    // alert_devices_found_more
    Message {
        number: 1082,
        places: &[
            Place { name: "found", kind: Kind::Count, how: How::Plain, list: false },
            Place { name: "listed", kind: Kind::Count, how: How::Plain, list: false },
        ],
    },
    // alert_names
    Message {
        number: 1083,
        places: &[
            Place { name: "names", kind: Kind::Name, how: How::Plain, list: true },
        ],
    },
    // alert_names_more
    Message {
        number: 1084,
        places: &[
            Place { name: "names", kind: Kind::Name, how: How::Plain, list: true },
            Place { name: "more", kind: Kind::Count, how: How::Plain, list: false },
        ],
    },
    // alert_sound_ended
    Message {
        number: 1085,
        places: &[
        ],
    },
    // alert_place_seen
    Message {
        number: 1086,
        places: &[
        ],
    },
    // alert_place_answers
    Message {
        number: 1087,
        places: &[
            Place { name: "address", kind: Kind::Literal, how: How::Plain, list: false },
        ],
    },
    // alert_output_gone
    Message {
        number: 1088,
        places: &[
            Place { name: "output", kind: Kind::Name, how: How::Plain, list: false },
        ],
    },
    // alert_output_gone_alike
    Message {
        number: 1089,
        places: &[
            Place { name: "output", kind: Kind::Name, how: How::Plain, list: false },
            Place { name: "others", kind: Kind::Count, how: How::Plain, list: false },
        ],
    },
    // alert_output_fewer
    Message {
        number: 1090,
        places: &[
            Place { name: "output", kind: Kind::Name, how: How::Plain, list: false },
            Place { name: "channels", kind: Kind::Count, how: How::Plain, list: false },
        ],
    },
    // alert_output_none_chosen
    Message {
        number: 1091,
        places: &[
            Place { name: "output", kind: Kind::Name, how: How::Plain, list: false },
        ],
    },
    // alert_output_none_yet
    Message {
        number: 1092,
        places: &[
        ],
    },
    // alert_output_app_away
    Message {
        number: 1093,
        places: &[
        ],
    },
    // alert_output_card_away
    Message {
        number: 1094,
        places: &[
        ],
    },
    // alert_was_device_at
    Message {
        number: 1095,
        places: &[
            Place { name: "device", kind: Kind::Literal, how: How::Plain, list: false },
            Place { name: "address", kind: Kind::Literal, how: How::Plain, list: false },
        ],
    },
    // alert_profile_no_room
    Message {
        number: 1096,
        places: &[
            Place { name: "streams", kind: Kind::Name, how: How::Plain, list: true },
            Place { name: "memory", kind: Kind::Literal, how: How::Plain, list: false },
        ],
    },
    // alert_profile_no_room_more
    Message {
        number: 1097,
        places: &[
            Place { name: "streams", kind: Kind::Name, how: How::Plain, list: true },
            Place { name: "more", kind: Kind::Count, how: How::Plain, list: false },
            Place { name: "memory", kind: Kind::Literal, how: How::Plain, list: false },
        ],
    },
    // alert_profile_part
    Message {
        number: 1098,
        places: &[
            Place { name: "streams", kind: Kind::Name, how: How::Plain, list: true },
        ],
    },
    // alert_profile_part_more
    Message {
        number: 1099,
        places: &[
            Place { name: "streams", kind: Kind::Name, how: How::Plain, list: true },
            Place { name: "more", kind: Kind::Count, how: How::Plain, list: false },
        ],
    },
    // alert_profile_most
    Message {
        number: 1100,
        places: &[
            Place { name: "streams", kind: Kind::Name, how: How::Plain, list: true },
        ],
    },
    // alert_profile_not_played
    Message {
        number: 1101,
        places: &[
            Place { name: "streams", kind: Kind::Name, how: How::Plain, list: true },
            Place { name: "most", kind: Kind::Count, how: How::Plain, list: false },
            Place { name: "over", kind: Kind::Count, how: How::Plain, list: false },
        ],
    },
    // alert_profile_not_played_more
    Message {
        number: 1102,
        places: &[
            Place { name: "streams", kind: Kind::Name, how: How::Plain, list: true },
            Place { name: "more", kind: Kind::Count, how: How::Plain, list: false },
            Place { name: "most", kind: Kind::Count, how: How::Plain, list: false },
            Place { name: "over", kind: Kind::Count, how: How::Plain, list: false },
        ],
    },
    // alert_profile_not_sent
    Message {
        number: 1103,
        places: &[
            Place { name: "streams", kind: Kind::Name, how: How::Plain, list: true },
            Place { name: "most", kind: Kind::Count, how: How::Plain, list: false },
            Place { name: "over", kind: Kind::Count, how: How::Plain, list: false },
        ],
    },
    // alert_profile_not_sent_more
    Message {
        number: 1104,
        places: &[
            Place { name: "streams", kind: Kind::Name, how: How::Plain, list: true },
            Place { name: "more", kind: Kind::Count, how: How::Plain, list: false },
            Place { name: "most", kind: Kind::Count, how: How::Plain, list: false },
            Place { name: "over", kind: Kind::Count, how: How::Plain, list: false },
        ],
    },
    // alert_was_device
    Message {
        number: 1105,
        places: &[
            Place { name: "device", kind: Kind::Literal, how: How::Plain, list: false },
        ],
    },
    // alert_device
    Message {
        number: 1106,
        places: &[
            Place { name: "device", kind: Kind::Literal, how: How::Plain, list: false },
        ],
    },
    // alert_why_same_route
    Message {
        number: 1107,
        places: &[
            Place { name: "stream", kind: Kind::Name, how: How::Plain, list: false },
        ],
    },
    // alert_why_right_one
    Message {
        number: 1108,
        places: &[
        ],
    },
    // alert_why_route_right
    Message {
        number: 1109,
        places: &[
        ],
    },
    // alert_why_both
    Message {
        number: 1110,
        places: &[
            Place { name: "a", kind: Kind::Name, how: How::Plain, list: false },
            Place { name: "b", kind: Kind::Name, how: How::Plain, list: false },
        ],
    },
    // alert_why_plays_unannounced
    Message {
        number: 1111,
        places: &[
            Place { name: "plays", kind: Kind::Literal, how: How::Plain, list: false },
            Place { name: "sends", kind: Kind::Literal, how: How::Plain, list: false },
            Place { name: "stream", kind: Kind::Name, how: How::Plain, list: false },
        ],
    },
    // alert_unit_unknown
    Message {
        number: 1112,
        places: &[
            Place { name: "address", kind: Kind::Literal, how: How::Plain, list: false },
            Place { name: "session", kind: Kind::Literal, how: How::Plain, list: false },
        ],
    },
    // alert_unit_device
    Message {
        number: 1113,
        places: &[
            Place { name: "id", kind: Kind::Literal, how: How::Plain, list: false },
            Place { name: "address", kind: Kind::Literal, how: How::Plain, list: false },
        ],
    },
    // alert_was_a_unit_with_no_known_id
    Message {
        number: 1114,
        places: &[
            Place { name: "address", kind: Kind::Literal, how: How::Plain, list: false },
            Place { name: "session", kind: Kind::Literal, how: How::Plain, list: false },
        ],
    },
    // alert_channel
    Message {
        number: 1115,
        places: &[
            Place { name: "channel", kind: Kind::Count, how: How::Plain, list: false },
        ],
    },
    // alert_why_no_audio
    Message {
        number: 1116,
        places: &[
            Place { name: "stream", kind: Kind::Name, how: How::Plain, list: false },
        ],
    },
    // alert_why_two_named
    Message {
        number: 1117,
        places: &[
            Place { name: "stream", kind: Kind::Name, how: How::Plain, list: false },
        ],
    },
    // alert_why_not_announced
    Message {
        number: 1118,
        places: &[
            Place { name: "stream", kind: Kind::Name, how: How::Plain, list: false },
        ],
    },
    // alert_why_no_channel
    Message {
        number: 1119,
        places: &[
            Place { name: "stream", kind: Kind::Name, how: How::Plain, list: false },
            Place { name: "channel", kind: Kind::Count, how: How::Plain, list: false },
        ],
    },
    // alert_why_other_clock
    Message {
        number: 1120,
        places: &[
            Place { name: "stream", kind: Kind::Name, how: How::Plain, list: false },
            Place { name: "leader", kind: Kind::Literal, how: How::Plain, list: false },
            Place { name: "domain", kind: Kind::Count, how: How::Plain, list: false },
            Place { name: "ours", kind: Kind::Literal, how: How::Plain, list: false },
            Place { name: "our_domain", kind: Kind::Count, how: How::Plain, list: false },
        ],
    },
    // alert_why_arrives
    Message {
        number: 1121,
        places: &[
            Place { name: "stream", kind: Kind::Name, how: How::Plain, list: false },
        ],
    },
    // alert_why_none_in_time
    Message {
        number: 1122,
        places: &[
        ],
    },
    // alert_why_connecting
    Message {
        number: 1123,
        places: &[
        ],
    },
    // alert_why_opening
    Message {
        number: 1124,
        places: &[
        ],
    },
    // alert_why_waits_clock
    Message {
        number: 1125,
        places: &[
        ],
    },
    // alert_why_no_network
    Message {
        number: 1126,
        places: &[
        ],
    },
    // alert_why_needs_wire
    Message {
        number: 1127,
        places: &[
        ],
    },
    // alert_why_cannot_send
    Message {
        number: 1128,
        places: &[
        ],
    },
    // alert_why_no_packet
    Message {
        number: 1129,
        places: &[
            Place { name: "seconds", kind: Kind::Count, how: How::Plain, list: false },
        ],
    },
    // alert_why_no_report
    Message {
        number: 1130,
        places: &[
            Place { name: "seconds", kind: Kind::Count, how: How::Plain, list: false },
        ],
    },
    // alert_why_no_ptp
    Message {
        number: 1131,
        places: &[
            Place { name: "stream", kind: Kind::Name, how: How::Plain, list: false },
        ],
    },
    // alert_why_ptp_unkept
    Message {
        number: 1132,
        places: &[
            Place { name: "stream", kind: Kind::Name, how: How::Plain, list: false },
        ],
    },
    // alert_why_no_ptp_yet
    Message {
        number: 1133,
        places: &[
        ],
    },
    // alert_why_no_lock
    Message {
        number: 1134,
        places: &[
            Place { name: "stream", kind: Kind::Name, how: How::Plain, list: false },
        ],
    },
    // alert_why_noisy_lock
    Message {
        number: 1135,
        places: &[
            Place { name: "stream", kind: Kind::Name, how: How::Plain, list: false },
        ],
    },
    // alert_why_cannot_receive
    Message {
        number: 1136,
        places: &[
            Place { name: "stream", kind: Kind::Name, how: How::Plain, list: false },
        ],
    },
    // alert_why_too_many
    Message {
        number: 1137,
        places: &[
            Place { name: "stream", kind: Kind::Name, how: How::Plain, list: false },
            Place { name: "most", kind: Kind::Count, how: How::Plain, list: false },
        ],
    },
    // alert_why_itself_block
    Message {
        number: 1138,
        places: &[
            Place { name: "stream", kind: Kind::Name, how: How::Plain, list: false },
        ],
    },
    // alert_why_rate
    Message {
        number: 1139,
        places: &[
            Place { name: "stream", kind: Kind::Name, how: How::Plain, list: false },
            Place { name: "rate", kind: Kind::Count, how: How::Plain, list: false },
        ],
    },
    // alert_why_format
    Message {
        number: 1140,
        places: &[
            Place { name: "stream", kind: Kind::Name, how: How::Plain, list: false },
        ],
    },
    // alert_why_no_room
    Message {
        number: 1141,
        places: &[
            Place { name: "stream", kind: Kind::Name, how: How::Plain, list: false },
        ],
    },
    // alert_why_long
    Message {
        number: 1142,
        places: &[
            Place { name: "stream", kind: Kind::Name, how: How::Plain, list: false },
            Place { name: "ms", kind: Kind::Decimal, how: How::D, list: false },
        ],
    },
    // alert_why_choose_10
    Message {
        number: 1143,
        places: &[
        ],
    },
    // alert_why_long_set
    Message {
        number: 1144,
        places: &[
        ],
    },
    // alert_why_lost
    Message {
        number: 1145,
        places: &[
        ],
    },
    // alert_why_late
    Message {
        number: 1146,
        places: &[
            Place { name: "delay", kind: Kind::Count, how: How::Plain, list: false },
            Place { name: "choose", kind: Kind::Count, how: How::Plain, list: false },
            Place { name: "late", kind: Kind::Count, how: How::Plain, list: false },
        ],
    },
    // alert_why_address_deaf
    Message {
        number: 1147,
        places: &[
        ],
    },
    // alert_why_goes_unknown
    Message {
        number: 1148,
        places: &[
        ],
    },
    // alert_line_not_sent
    Message {
        number: 1149,
        places: &[
            Place { name: "blocks", kind: Kind::Name, how: How::Plain, list: true },
        ],
    },
    // alert_lines_not_sent
    Message {
        number: 1150,
        places: &[
            Place { name: "blocks", kind: Kind::Name, how: How::Plain, list: true },
        ],
    },
    // alert_lines_not_sent_more
    Message {
        number: 1151,
        places: &[
            Place { name: "blocks", kind: Kind::Name, how: How::Plain, list: true },
            Place { name: "more", kind: Kind::Count, how: How::Plain, list: false },
        ],
    },
    // alert_line_offline
    Message {
        number: 1152,
        places: &[
            Place { name: "block", kind: Kind::Name, how: How::Plain, list: false },
            Place { name: "computer", kind: Kind::Name, how: How::Plain, list: false },
        ],
    },
    // alert_line_offline_full
    Message {
        number: 1153,
        places: &[
            Place { name: "block", kind: Kind::Name, how: How::Plain, list: false },
            Place { name: "computer", kind: Kind::Name, how: How::Plain, list: false },
        ],
    },
    // alert_line_taken
    Message {
        number: 1154,
        places: &[
            Place { name: "address", kind: Kind::Literal, how: How::Plain, list: false },
            Place { name: "block", kind: Kind::Name, how: How::Plain, list: false },
        ],
    },
    // alert_line_intruder
    Message {
        number: 1155,
        places: &[
            Place { name: "address", kind: Kind::Literal, how: How::Plain, list: false },
            Place { name: "block", kind: Kind::Name, how: How::Plain, list: false },
        ],
    },
    // alert_line_both
    Message {
        number: 1156,
        places: &[
            Place { name: "address", kind: Kind::Literal, how: How::Plain, list: false },
            Place { name: "block", kind: Kind::Name, how: How::Plain, list: false },
        ],
    },
    // alert_line_copy
    Message {
        number: 1157,
        places: &[
            Place { name: "address", kind: Kind::Literal, how: How::Plain, list: false },
            Place { name: "block", kind: Kind::Name, how: How::Plain, list: false },
        ],
    },
    // alert_line_copy_waits
    Message {
        number: 1158,
        places: &[
            Place { name: "block", kind: Kind::Name, how: How::Plain, list: false },
        ],
    },
    // alert_line_channel_silent
    Message {
        number: 1159,
        places: &[
            Place { name: "address", kind: Kind::Literal, how: How::Plain, list: false },
            Place { name: "block", kind: Kind::Name, how: How::Plain, list: false },
            Place { name: "channel", kind: Kind::Count, how: How::Plain, list: false },
            Place { name: "stream", kind: Kind::Name, how: How::Plain, list: false },
        ],
    },
    // alert_line_packets
    Message {
        number: 1160,
        places: &[
            Place { name: "block", kind: Kind::Name, how: How::Plain, list: false },
            Place { name: "address", kind: Kind::Literal, how: How::Plain, list: false },
            Place { name: "arrive", kind: Kind::Count, how: How::Plain, list: false },
        ],
    },
    // alert_line_taken_over
    Message {
        number: 1161,
        places: &[
            Place { name: "block", kind: Kind::Name, how: How::Plain, list: false },
            Place { name: "address", kind: Kind::Literal, how: How::Plain, list: false },
        ],
    },
    // alert_line_address_block
    Message {
        number: 1162,
        places: &[
            Place { name: "address", kind: Kind::Literal, how: How::Plain, list: false },
        ],
    },
    // alert_line_address_send
    Message {
        number: 1163,
        places: &[
            Place { name: "send", kind: Kind::Name, how: How::Plain, list: false },
        ],
    },
    // alert_lines_most
    Message {
        number: 1164,
        places: &[
            Place { name: "most", kind: Kind::Count, how: How::Plain, list: false },
        ],
    },
    // alert_lines_rules
    Message {
        number: 1165,
        places: &[
            Place { name: "rules", kind: Kind::Count, how: How::Plain, list: false },
        ],
    },
    // alert_was_a_unit_with_no_known_id_2
    Message {
        number: 1166,
        places: &[
            Place { name: "address", kind: Kind::Literal, how: How::Plain, list: false },
        ],
    },
    // alert_was_a_unit_with_no_known_id_3
    Message {
        number: 1167,
        places: &[
            Place { name: "session", kind: Kind::Literal, how: How::Plain, list: false },
        ],
    },
    // alert_lines_old_copy
    Message {
        number: 1168,
        places: &[
            Place { name: "computer", kind: Kind::Name, how: How::Plain, list: false },
        ],
    },
    // alert_line_about
    Message {
        number: 1169,
        places: &[
            Place { name: "percent", kind: Kind::Count, how: How::Plain, list: false },
            Place { name: "delay", kind: Kind::Count, how: How::Plain, list: false },
            Place { name: "choose", kind: Kind::Count, how: How::Plain, list: false },
            Place { name: "late", kind: Kind::Count, how: How::Plain, list: false },
        ],
    },
    // alert_line_about_any
    Message {
        number: 1170,
        places: &[
            Place { name: "percent", kind: Kind::Count, how: How::Plain, list: false },
            Place { name: "late", kind: Kind::Count, how: How::Plain, list: false },
        ],
    },
    // alert_line_less
    Message {
        number: 1171,
        places: &[
            Place { name: "delay", kind: Kind::Count, how: How::Plain, list: false },
            Place { name: "choose", kind: Kind::Count, how: How::Plain, list: false },
            Place { name: "late", kind: Kind::Count, how: How::Plain, list: false },
        ],
    },
    // alert_line_less_any
    Message {
        number: 1172,
        places: &[
            Place { name: "late", kind: Kind::Count, how: How::Plain, list: false },
        ],
    },
    // alert_line_leaves_late
    Message {
        number: 1173,
        places: &[
            Place { name: "percent", kind: Kind::Count, how: How::Plain, list: false },
        ],
    },
    // alert_line_leaves_late_less
    Message {
        number: 1174,
        places: &[
        ],
    },
    // alert_line_also_from
    Message {
        number: 1175,
        places: &[
            Place { name: "other", kind: Kind::Name, how: How::Plain, list: false },
            Place { name: "stream", kind: Kind::Name, how: How::Plain, list: false },
        ],
    },
    // alert_lines_damaged
    Message {
        number: 1176,
        places: &[
            Place { name: "file", kind: Kind::Literal, how: How::Plain, list: false },
        ],
    },
    // alert_lines_unread
    Message {
        number: 1177,
        places: &[
            Place { name: "file", kind: Kind::Literal, how: How::Plain, list: false },
        ],
    },
    // alert_lines_newer
    Message {
        number: 1178,
        places: &[
            Place { name: "file", kind: Kind::Literal, how: How::Plain, list: false },
            Place { name: "version", kind: Kind::Count, how: How::Plain, list: false },
        ],
    },
    // alert_a_unit_with_no_known_id_session
    Message {
        number: 1179,
        places: &[
            Place { name: "session", kind: Kind::Literal, how: How::Plain, list: false },
        ],
    },
    // alert_a_unit_with_no_known_id_at
    Message {
        number: 1180,
        places: &[
            Place { name: "address", kind: Kind::Literal, how: How::Plain, list: false },
        ],
    },
    // alert_a_unit_with_no_known_id
    Message {
        number: 1181,
        places: &[
        ],
    },
    // alert_line_on
    Message {
        number: 1182,
        places: &[
            Place { name: "blocks", kind: Kind::Name, how: How::Plain, list: true },
        ],
    },
    // alert_line_on_more
    Message {
        number: 1183,
        places: &[
            Place { name: "blocks", kind: Kind::Name, how: How::Plain, list: true },
            Place { name: "more", kind: Kind::Count, how: How::Plain, list: false },
        ],
    },
    // alert_why_right_one_or
    Message {
        number: 1184,
        places: &[
        ],
    },
    // alert_was_a_unit_with_no_known_id_4
    Message {
        number: 1185,
        places: &[
        ],
    },
    // alert_clocks
    Message {
        number: 1186,
        places: &[
            Place { name: "clocks", kind: Kind::Literal, how: How::Plain, list: true },
        ],
    },
    // alert_why_announced_two
    Message {
        number: 1187,
        places: &[
            Place { name: "stream", kind: Kind::Name, how: How::Plain, list: false },
            Place { name: "a", kind: Kind::Literal, how: How::Plain, list: false },
            Place { name: "a_port", kind: Kind::Count, how: How::Plain, list: false },
            Place { name: "b", kind: Kind::Literal, how: How::Plain, list: false },
            Place { name: "b_port", kind: Kind::Count, how: How::Plain, list: false },
        ],
    },
    // alert_line_name_elsewhere
    Message {
        number: 1188,
        places: &[
            Place { name: "block", kind: Kind::Name, how: How::Plain, list: false },
            Place { name: "address", kind: Kind::Literal, how: How::Plain, list: false },
        ],
    },
    // alert_line_names_two
    Message {
        number: 1189,
        places: &[
            Place { name: "block", kind: Kind::Name, how: How::Plain, list: false },
            Place { name: "a", kind: Kind::Literal, how: How::Plain, list: false },
            Place { name: "b", kind: Kind::Literal, how: How::Plain, list: false },
        ],
    },
    // alert_lines_copy_used
    Message {
        number: 1190,
        places: &[
        ],
    },
    // alert_lines_not_saved
    Message {
        number: 1191,
        places: &[
        ],
    },
    // alert_lines_after_restart
    Message {
        number: 1192,
        places: &[
        ],
    },
    // alert_more_not_listed
    Message {
        number: 1193,
        places: &[
            Place { name: "more", kind: Kind::Count, how: How::Plain, list: false },
        ],
    },
    // alert_profile_ordinary_raises_these_limits
    Message {
        number: 1194,
        places: &[
        ],
    },
    // alert_the_first_one_is_back
    Message {
        number: 1195,
        places: &[
            Place { name: "name", kind: Kind::Name, how: How::Plain, list: false },
        ],
    },
    // alert_sends_to_the_dante_devices_and_nothing
    Message {
        number: 1196,
        places: &[
            Place { name: "computer", kind: Kind::Name, how: How::Plain, list: false },
        ],
    },
    // alert_sends_to_the_dante_devices_and_it
    Message {
        number: 1197,
        places: &[
            Place { name: "computer", kind: Kind::Name, how: How::Plain, list: false },
        ],
    },
    // alert_sends_to_the_dante_devices_by_that
    Message {
        number: 1198,
        places: &[
            Place { name: "computer", kind: Kind::Name, how: How::Plain, list: false },
        ],
    },
    // alert_removed_by_a_document_from
    Message {
        number: 1199,
        places: &[
            Place { name: "blocks", kind: Kind::Name, how: How::Plain, list: true },
            Place { name: "computer", kind: Kind::Name, how: How::Plain, list: false },
        ],
    },
    // alert_and_more_removed_by_a_document_from
    Message {
        number: 1200,
        places: &[
            Place { name: "blocks", kind: Kind::Name, how: How::Plain, list: true },
            Place { name: "more", kind: Kind::Count, how: How::Plain, list: false },
            Place { name: "computer", kind: Kind::Name, how: How::Plain, list: false },
        ],
    },
    // alert_unit_untold
    Message {
        number: 1201,
        places: &[
            Place { name: "address", kind: Kind::Literal, how: How::Plain, list: false },
            Place { name: "stream", kind: Kind::Name, how: How::Plain, list: false },
        ],
    },
    // alert_lines_copy_lost
    Message {
        number: 1202,
        places: &[
        ],
    },
    // alert_lines_both_lost
    Message {
        number: 1203,
        places: &[
        ],
    },
    // alert_lines_back
    Message {
        number: 1204,
        places: &[
        ],
    },
    // alert_role_auto
    Message {
        number: 1205,
        places: &[
        ],
    },
    // alert_role_primary
    Message {
        number: 1206,
        places: &[
        ],
    },
    // alert_role_backup
    Message {
        number: 1207,
        places: &[
        ],
    },
    // alert_role_by
    Message {
        number: 1208,
        places: &[
            Place { name: "who", kind: Kind::Name, how: How::Plain, list: false },
            Place { name: "from", kind: Kind::Literal, how: How::Plain, list: false },
        ],
    },
    // alert_role_by_principal
    Message {
        number: 1209,
        places: &[
            Place { name: "who", kind: Kind::Name, how: How::Plain, list: false },
            Place { name: "from", kind: Kind::Literal, how: How::Plain, list: false },
        ],
    },
    // alert_role_by_anonymous
    Message {
        number: 1210,
        places: &[
            Place { name: "from", kind: Kind::Literal, how: How::Plain, list: false },
        ],
    },
    // alert_role_by_local
    Message {
        number: 1211,
        places: &[
            Place { name: "from", kind: Kind::Literal, how: How::Plain, list: false },
        ],
    },
    // alert_role_by_engine
    Message {
        number: 1212,
        places: &[
            Place { name: "from", kind: Kind::Literal, how: How::Plain, list: false },
        ],
    },
    // alert_role_by_session
    Message {
        number: 1213,
        places: &[
            Place { name: "from", kind: Kind::Literal, how: How::Plain, list: false },
        ],
    },
    // alert_lines_did_not_read
    Message {
        number: 1214,
        places: &[
            Place { name: "file", kind: Kind::Literal, how: How::Plain, list: false },
        ],
    },
    // history_a_dante_output_block_cannot_carry_a
    Message {
        number: 1215,
        places: &[
        ],
    },
    // history_a_new_identity_is_taken
    Message {
        number: 1216,
        places: &[
        ],
    },
    // history_a_set_was_deleted
    Message {
        number: 1217,
        places: &[
        ],
    },
    // alert_removed_by_a_document_from_from
    Message {
        number: 1218,
        places: &[
            Place { name: "blocks", kind: Kind::Name, how: How::Plain, list: true },
            Place { name: "computer", kind: Kind::Name, how: How::Plain, list: false },
            Place { name: "address", kind: Kind::Literal, how: How::Plain, list: false },
        ],
    },
    // history_another_engine_of_the_chain_is_to
    Message {
        number: 1219,
        places: &[
        ],
    },
    // alert_and_more_removed_by_a_document_from_2
    Message {
        number: 1220,
        places: &[
            Place { name: "blocks", kind: Kind::Name, how: How::Plain, list: true },
            Place { name: "more", kind: Kind::Count, how: How::Plain, list: false },
            Place { name: "computer", kind: Kind::Name, how: How::Plain, list: false },
            Place { name: "address", kind: Kind::Literal, how: How::Plain, list: false },
        ],
    },
    // alert_removed_by_a_document_from_another_computer
    Message {
        number: 1221,
        places: &[
            Place { name: "blocks", kind: Kind::Name, how: How::Plain, list: true },
        ],
    },
    // history_conflict_another_source_has_this_name_staying
    Message {
        number: 1222,
        places: &[
        ],
    },
    // history_conflict_two_sources_have_this_name
    Message {
        number: 1223,
        places: &[
        ],
    },
    // history_disabled
    Message {
        number: 1224,
        places: &[
        ],
    },
    // history_discovery_refused
    Message {
        number: 1225,
        places: &[
        ],
    },
    // history_failed_socket_closed
    Message {
        number: 1226,
        places: &[
        ],
    },
    // history_found
    Message {
        number: 1227,
        places: &[
        ],
    },
    // history_held_over_this_devices_limit
    Message {
        number: 1228,
        places: &[
        ],
    },
    // history_it_is_the_unit_it_was_known
    Message {
        number: 1229,
        places: &[
        ],
    },
    // history_its_own_device_sends_now_going_back
    Message {
        number: 1230,
        places: &[
        ],
    },
    // history_joining_the_last_known_description
    Message {
        number: 1231,
        places: &[
        ],
    },
    // history_missing
    Message {
        number: 1232,
        places: &[
        ],
    },
    // history_missing_not_announced_yet_still_looking
    Message {
        number: 1233,
        places: &[
        ],
    },
    // history_no_engine_found_here_has_that_id
    Message {
        number: 1234,
        places: &[
        ],
    },
    // history_no_input_device
    Message {
        number: 1235,
        places: &[
        ],
    },
    // history_no_other_source_has_this_name
    Message {
        number: 1236,
        places: &[
        ],
    },
    // history_no_output_device
    Message {
        number: 1237,
        places: &[
        ],
    },
    // history_no_outputs
    Message {
        number: 1238,
        places: &[
        ],
    },
    // history_off_the_streams_clock
    Message {
        number: 1239,
        places: &[
        ],
    },
    // history_packets_are_failing_to_leave
    Message {
        number: 1240,
        places: &[
        ],
    },
    // history_packets_leave_again
    Message {
        number: 1241,
        places: &[
        ],
    },
    // history_path_2_down
    Message {
        number: 1242,
        places: &[
        ],
    },
    // history_receiving
    Message {
        number: 1243,
        places: &[
        ],
    },
    // history_second_path_not_played_its_description_cannot
    Message {
        number: 1244,
        places: &[
        ],
    },
    // history_second_path_removed
    Message {
        number: 1245,
        places: &[
        ],
    },
    // history_sending_again
    Message {
        number: 1246,
        places: &[
        ],
    },
    // history_the_dante_output_blocks_here_were_kept
    Message {
        number: 1247,
        places: &[
        ],
    },
    // history_the_ptp_clock_stepped_resynchronising
    Message {
        number: 1248,
        places: &[
        ],
    },
    // history_the_device_has_a_wired_network_or
    Message {
        number: 1249,
        places: &[
        ],
    },
    // history_the_device_has_an_input_device_or
    Message {
        number: 1250,
        places: &[
        ],
    },
    // history_the_device_has_no_input_device_to
    Message {
        number: 1251,
        places: &[
        ],
    },
    // history_the_device_needs_a_wired_network_to
    Message {
        number: 1252,
        places: &[
        ],
    },
    // history_the_engine_serves_as_the_ptp_leader
    Message {
        number: 1253,
        places: &[
        ],
    },
    // history_the_new_unit_is_accepted
    Message {
        number: 1254,
        places: &[
        ],
    },
    // history_the_order_names_a_block_twice_or
    Message {
        number: 1255,
        places: &[
        ],
    },
    // history_the_patch_file_is_being_saved_again
    Message {
        number: 1256,
        places: &[
        ],
    },
    // history_the_patch_file_is_not_written_in
    Message {
        number: 1257,
        places: &[
        ],
    },
    // history_the_sound_card_is_now_the_hardware
    Message {
        number: 1258,
        places: &[
        ],
    },
    // history_the_speakers_have_outputs_of_their_own
    Message {
        number: 1259,
        places: &[
        ],
    },
    // history_the_virtual_card_has_no_input_so
    Message {
        number: 1260,
        places: &[
        ],
    },
    // history_there_is_room_for_its_audio_now
    Message {
        number: 1261,
        places: &[
        ],
    },
    // history_this_computer_is_silent_from_now_on
    Message {
        number: 1262,
        places: &[
        ],
    },
    // history_this_computer_is_to_play_in_its
    Message {
        number: 1263,
        places: &[
        ],
    },
    // history_timed_by_ptp
    Message {
        number: 1264,
        places: &[
        ],
    },
    // history_timed_by_the_streams_clock
    Message {
        number: 1265,
        places: &[
        ],
    },
    // history_waiting_for_a_ptp_clock
    Message {
        number: 1266,
        places: &[
        ],
    },
    // event_engine_started
    Message {
        number: 1267,
        places: &[
            Place { name: "version", kind: Kind::Literal, how: How::Plain, list: false },
        ],
    },
    // event_alert
    Message {
        number: 1268,
        places: &[
        ],
    },
    // event_alert_cleared
    Message {
        number: 1269,
        places: &[
        ],
    },
    // refused_over_limit_streams
    Message {
        number: 1270,
        places: &[
            Place { name: "name", kind: Kind::Name, how: How::Plain, list: false },
            Place { name: "most", kind: Kind::Count, how: How::Plain, list: false },
            Place { name: "on", kind: Kind::Count, how: How::Plain, list: false },
            Place { name: "off", kind: Kind::Count, how: How::Plain, list: false },
        ],
    },
    // refused_over_limit_sends
    Message {
        number: 1271,
        places: &[
            Place { name: "name", kind: Kind::Name, how: How::Plain, list: false },
            Place { name: "most", kind: Kind::Count, how: How::Plain, list: false },
            Place { name: "on", kind: Kind::Count, how: How::Plain, list: false },
            Place { name: "off", kind: Kind::Count, how: How::Plain, list: false },
        ],
    },
    // event_engine_stopping
    Message {
        number: 1272,
        places: &[
        ],
    },
    // alert_and_more_removed_by_a_document_from_3
    Message {
        number: 1273,
        places: &[
            Place { name: "blocks", kind: Kind::Name, how: How::Plain, list: true },
            Place { name: "more", kind: Kind::Count, how: How::Plain, list: false },
        ],
    },
    // alert_removed_by_another_computers_document
    Message {
        number: 1274,
        places: &[
            Place { name: "blocks", kind: Kind::Name, how: How::Plain, list: true },
        ],
    },
    // alert_and_more_removed_by_another_computers_document
    Message {
        number: 1275,
        places: &[
            Place { name: "blocks", kind: Kind::Name, how: How::Plain, list: true },
            Place { name: "more", kind: Kind::Count, how: How::Plain, list: false },
        ],
    },
    // alert_was_changed_on_two_engines_while_they
    Message {
        number: 1276,
        places: &[
            Place { name: "block", kind: Kind::Name, how: How::Plain, list: false },
        ],
    },
    // alert_channel_channel_the_other_version_channel
    Message {
        number: 1277,
        places: &[
            Place { name: "channel", kind: Kind::Count, how: How::Plain, list: false },
            Place { name: "source", kind: Kind::Name, how: How::Plain, list: false },
            Place { name: "its", kind: Kind::Count, how: How::Plain, list: false },
            Place { name: "other", kind: Kind::Name, how: How::Plain, list: false },
            Place { name: "others", kind: Kind::Count, how: How::Plain, list: false },
        ],
    },
    // alert_channel_nothing_the_other_version_channel
    Message {
        number: 1278,
        places: &[
            Place { name: "channel", kind: Kind::Count, how: How::Plain, list: false },
            Place { name: "other", kind: Kind::Name, how: How::Plain, list: false },
            Place { name: "others", kind: Kind::Count, how: How::Plain, list: false },
        ],
    },
    // alert_channel_channel_the_other_version_nothing
    Message {
        number: 1279,
        places: &[
            Place { name: "channel", kind: Kind::Count, how: How::Plain, list: false },
            Place { name: "source", kind: Kind::Name, how: How::Plain, list: false },
            Place { name: "its", kind: Kind::Count, how: How::Plain, list: false },
        ],
    },
    // alert_the_two_carry_the_same_and_differ
    Message {
        number: 1280,
        places: &[
        ],
    },
    // alert_the_other_version_is_from
    Message {
        number: 1281,
        places: &[
            Place { name: "computer", kind: Kind::Name, how: How::Plain, list: false },
        ],
    },
    // alert_the_other_version_is_from_another_computer
    Message {
        number: 1282,
        places: &[
        ],
    },
    // alert_the_other_version_is_from_this_computer
    Message {
        number: 1283,
        places: &[
        ],
    },
    // alert_route_any_channel_of_it_again_as
    Message {
        number: 1284,
        places: &[
        ],
    },
    // alert_who_carries_the_dante_output_blocks_was
    Message {
        number: 1285,
        places: &[
            Place { name: "computer", kind: Kind::Name, how: How::Plain, list: false },
        ],
    },
    // alert_the_other_version
    Message {
        number: 1286,
        places: &[
            Place { name: "names", kind: Kind::Name, how: How::Plain, list: true },
        ],
    },
    // alert_choose_again
    Message {
        number: 1287,
        places: &[
        ],
    },
    // alert_the_order_of_blocks_was_changed_on
    Message {
        number: 1288,
        places: &[
        ],
    },
    // alert_in_use
    Message {
        number: 1289,
        places: &[
            Place { name: "blocks", kind: Kind::Name, how: How::Plain, list: true },
        ],
    },
    // alert_in_use_and_more
    Message {
        number: 1290,
        places: &[
            Place { name: "blocks", kind: Kind::Name, how: How::Plain, list: true },
            Place { name: "more", kind: Kind::Count, how: How::Plain, list: false },
        ],
    },
    // alert_the_other_version_and_more
    Message {
        number: 1291,
        places: &[
            Place { name: "blocks", kind: Kind::Name, how: How::Plain, list: true },
            Place { name: "more", kind: Kind::Count, how: How::Plain, list: false },
        ],
    },
    // alert_in_use_none_named
    Message {
        number: 1292,
        places: &[
        ],
    },
    // alert_the_other_version_none_named
    Message {
        number: 1293,
        places: &[
        ],
    },
    // alert_was_changed_here_and_a_document_more
    Message {
        number: 1294,
        places: &[
            Place { name: "block", kind: Kind::Name, how: How::Plain, list: false },
            Place { name: "changes", kind: Kind::Count, how: How::Plain, list: false },
        ],
    },
    // alert_the_order_of_blocks_was_changed_here
    Message {
        number: 1295,
        places: &[
            Place { name: "changes", kind: Kind::Count, how: How::Plain, list: false },
        ],
    },
    // alert_was_to_carry_the_dante_output_blocks
    Message {
        number: 1296,
        places: &[
            Place { name: "computer", kind: Kind::Name, how: How::Plain, list: false },
            Place { name: "changes", kind: Kind::Count, how: How::Plain, list: false },
            Place { name: "now", kind: Kind::Name, how: How::Plain, list: false },
        ],
    },
    // alert_look_whether_that_is_right_and_route
    Message {
        number: 1297,
        places: &[
        ],
    },
    // alert_look_whether_that_is_right_and_choose
    Message {
        number: 1298,
        places: &[
        ],
    },
    // alert_channel_channel_was_channel
    Message {
        number: 1299,
        places: &[
            Place { name: "block", kind: Kind::Name, how: How::Plain, list: false },
            Place { name: "channel", kind: Kind::Count, how: How::Plain, list: false },
            Place { name: "source", kind: Kind::Name, how: How::Plain, list: false },
            Place { name: "its", kind: Kind::Count, how: How::Plain, list: false },
            Place { name: "was", kind: Kind::Name, how: How::Plain, list: false },
            Place { name: "before", kind: Kind::Count, how: How::Plain, list: false },
        ],
    },
    // alert_channel_channel_was_nothing
    Message {
        number: 1300,
        places: &[
            Place { name: "block", kind: Kind::Name, how: How::Plain, list: false },
            Place { name: "channel", kind: Kind::Count, how: How::Plain, list: false },
            Place { name: "source", kind: Kind::Name, how: How::Plain, list: false },
            Place { name: "its", kind: Kind::Count, how: How::Plain, list: false },
        ],
    },
    // alert_channel_nothing_was_channel
    Message {
        number: 1301,
        places: &[
            Place { name: "block", kind: Kind::Name, how: How::Plain, list: false },
            Place { name: "channel", kind: Kind::Count, how: How::Plain, list: false },
            Place { name: "was", kind: Kind::Name, how: How::Plain, list: false },
            Place { name: "before", kind: Kind::Count, how: How::Plain, list: false },
        ],
    },
    // alert_is_missing
    Message {
        number: 1302,
        places: &[
            Place { name: "file", kind: Kind::Literal, how: How::Plain, list: false },
        ],
    },
    // alert_is_bytes_larger_than_a_patch_file
    Message {
        number: 1303,
        places: &[
            Place { name: "file", kind: Kind::Literal, how: How::Plain, list: false },
            Place { name: "bytes", kind: Kind::Count, how: How::Plain, list: false },
            Place { name: "most", kind: Kind::Count, how: How::Plain, list: false },
        ],
    },
    // alert_cannot_read
    Message {
        number: 1304,
        places: &[
            Place { name: "file", kind: Kind::Literal, how: How::Plain, list: false },
            Place { name: "why", kind: Kind::Literal, how: How::Plain, list: false },
        ],
    },
    // alert_cannot_parse
    Message {
        number: 1305,
        places: &[
            Place { name: "file", kind: Kind::Literal, how: How::Plain, list: false },
            Place { name: "why", kind: Kind::Literal, how: How::Plain, list: false },
        ],
    },
    // alert_and_cannot_parse
    Message {
        number: 1306,
        places: &[
            Place { name: "file", kind: Kind::Literal, how: How::Plain, list: false },
            Place { name: "why", kind: Kind::Literal, how: How::Plain, list: false },
        ],
    },
    // alert_and_cannot_read
    Message {
        number: 1307,
        places: &[
            Place { name: "file", kind: Kind::Literal, how: How::Plain, list: false },
            Place { name: "why", kind: Kind::Literal, how: How::Plain, list: false },
        ],
    },
    // alert_contradicts_itself
    Message {
        number: 1308,
        places: &[
            Place { name: "file", kind: Kind::Literal, how: How::Plain, list: false },
            Place { name: "why", kind: Kind::Literal, how: How::Plain, list: false },
        ],
    },
    // alert_is_version_newer_than_this_program_understands
    Message {
        number: 1309,
        places: &[
            Place { name: "file", kind: Kind::Literal, how: How::Plain, list: false },
            Place { name: "version", kind: Kind::Count, how: How::Plain, list: false },
            Place { name: "newest", kind: Kind::Count, how: How::Plain, list: false },
        ],
    },
    // alert_says_version_but_has_a_checksum_line
    Message {
        number: 1310,
        places: &[
            Place { name: "file", kind: Kind::Literal, how: How::Plain, list: false },
            Place { name: "version", kind: Kind::Count, how: How::Plain, list: false },
        ],
    },
    // alert_says_version_but_does_not_match_its
    Message {
        number: 1311,
        places: &[
            Place { name: "file", kind: Kind::Literal, how: How::Plain, list: false },
            Place { name: "version", kind: Kind::Count, how: How::Plain, list: false },
            Place { name: "sum", kind: Kind::Literal, how: How::Plain, list: false },
            Place { name: "line", kind: Kind::Literal, how: How::Plain, list: false },
        ],
    },
    // alert_has_a_checksum_line_that_cannot_be
    Message {
        number: 1312,
        places: &[
            Place { name: "file", kind: Kind::Literal, how: How::Plain, list: false },
        ],
    },
    // alert_does_not_match_its_checksum_line_crc32
    Message {
        number: 1313,
        places: &[
            Place { name: "file", kind: Kind::Literal, how: How::Plain, list: false },
            Place { name: "sum", kind: Kind::Literal, how: How::Plain, list: false },
            Place { name: "line", kind: Kind::Literal, how: How::Plain, list: false },
        ],
    },
    // alert_it_could_not_be_set_aside_so
    Message {
        number: 1314,
        places: &[
        ],
    },
    // alert_nothing_is_written_in_this_mode
    Message {
        number: 1315,
        places: &[
        ],
    },
    // alert_the_file_is_not_damaged_it_may
    Message {
        number: 1316,
        places: &[
        ],
    },
    // alert_damaged_copies_are_kept_already_remove_them
    Message {
        number: 1317,
        places: &[
            Place { name: "most", kind: Kind::Count, how: How::Plain, list: false },
        ],
    },
    // alert_the_patch_file_could_not_be_read
    Message {
        number: 1318,
        places: &[
        ],
    },
    // alert_it_would_not_be_read_again_the
    Message {
        number: 1319,
        places: &[
            Place { name: "why", kind: Kind::Literal, how: How::Plain, list: false },
        ],
    },
    // alert_is_larger_than_bytes
    Message {
        number: 1320,
        places: &[
            Place { name: "file", kind: Kind::Literal, how: How::Plain, list: false },
            Place { name: "bytes", kind: Kind::Count, how: How::Plain, list: false },
        ],
    },
    // alert_has_another_address_or_session_for
    Message {
        number: 1321,
        places: &[
            Place { name: "file", kind: Kind::Literal, how: How::Plain, list: false },
            Place { name: "line", kind: Kind::Name, how: How::Plain, list: false },
        ],
    },
    // alert_could_not_be_written
    Message {
        number: 1322,
        places: &[
            Place { name: "file", kind: Kind::Literal, how: How::Plain, list: false },
            Place { name: "why", kind: Kind::Literal, how: How::Plain, list: false },
        ],
    },
    // alert_says_domain_this_engine_stays_on_ptp
    Message {
        number: 1323,
        places: &[
            Place { name: "system", kind: Kind::Name, how: How::Plain, list: false },
            Place { name: "domain", kind: Kind::Count, how: How::Plain, list: false },
            Place { name: "ours", kind: Kind::Count, how: How::Plain, list: false },
        ],
    },
    // alert_asks_for_a_heartbeat_only_every_s
    Message {
        number: 1324,
        places: &[
            Place { name: "system", kind: Kind::Name, how: How::Plain, list: false },
            Place { name: "interval", kind: Kind::Count, how: How::Plain, list: false },
        ],
    },
    // alert_now_before_the_engine_may_have_been
    Message {
        number: 1325,
        places: &[
            Place { name: "system", kind: Kind::Name, how: How::Plain, list: false },
            Place { name: "before", kind: Kind::Name, how: How::Plain, list: false },
        ],
    },
    // alert_the_registry_refuses_this_engine
    Message {
        number: 1326,
        places: &[
            Place { name: "registry", kind: Kind::Literal, how: How::Plain, list: false },
            Place { name: "status", kind: Kind::Count, how: How::Plain, list: false },
        ],
    },
    // alert_the_registry_refuses_of_entries
    Message {
        number: 1327,
        places: &[
            Place { name: "registry", kind: Kind::Literal, how: How::Plain, list: false },
            Place { name: "many", kind: Kind::Count, how: How::Plain, list: false },
            Place { name: "all", kind: Kind::Count, how: How::Plain, list: false },
            Place { name: "entries", kind: Kind::Name, how: How::Plain, list: true },
            Place { name: "status", kind: Kind::Literal, how: How::Plain, list: false },
        ],
    },
    // alert_the_registry_refuses_of_entries_and_more
    Message {
        number: 1328,
        places: &[
            Place { name: "registry", kind: Kind::Literal, how: How::Plain, list: false },
            Place { name: "many", kind: Kind::Count, how: How::Plain, list: false },
            Place { name: "all", kind: Kind::Count, how: How::Plain, list: false },
            Place { name: "entries", kind: Kind::Name, how: How::Plain, list: true },
            Place { name: "more", kind: Kind::Count, how: How::Plain, list: false },
            Place { name: "status", kind: Kind::Literal, how: How::Plain, list: false },
        ],
    },
    // alert_controllers_there_do_not_see_it
    Message {
        number: 1329,
        places: &[
        ],
    },
    // alert_controllers_there_see_it_as_it_was
    Message {
        number: 1330,
        places: &[
        ],
    },
    // alert_controllers_there_do_not_see_them
    Message {
        number: 1331,
        places: &[
        ],
    },
    // alert_controllers_there_see_them_as_they_were
    Message {
        number: 1332,
        places: &[
        ],
    },
    // alert_controllers_there_do_not_see_them_or
    Message {
        number: 1333,
        places: &[
        ],
    },
    // alert_the_registrys_own_log_says_why
    Message {
        number: 1334,
        places: &[
        ],
    },
    // alert_the_engine_is_registered_with_now_and
    Message {
        number: 1335,
        places: &[
            Place { name: "registry", kind: Kind::Literal, how: How::Plain, list: false },
        ],
    },
    // alert_the_engine_is_registered_with_now_and_2
    Message {
        number: 1336,
        places: &[
            Place { name: "registry", kind: Kind::Literal, how: How::Plain, list: false },
        ],
    },
    // alert_leads_too
    Message {
        number: 1337,
        places: &[
            Place { name: "clock", kind: Kind::Name, how: How::Plain, list: false },
        ],
    },
    // alert_says_it_leads_and_gives_no_time
    Message {
        number: 1338,
        places: &[
            Place { name: "clock", kind: Kind::Name, how: How::Plain, list: false },
        ],
    },
    // history_a_name_has_no_control_characters
    Message {
        number: 1339,
        places: &[
        ],
    },
    // history_a_name_has_at_most_characters
    Message {
        number: 1340,
        places: &[
            Place { name: "most", kind: Kind::Count, how: How::Plain, list: false },
        ],
    },
    // history_a_network_needs_a_name
    Message {
        number: 1341,
        places: &[
        ],
    },
    // history_it_is_brought_over_already
    Message {
        number: 1342,
        places: &[
        ],
    },
    // history_no_such_stream
    Message {
        number: 1343,
        places: &[
        ],
    },
    // history_not_one_device_sends_a_stream_of
    Message {
        number: 1344,
        places: &[
        ],
    },
    // history_the_files_of_this_engine_are_fixed
    Message {
        number: 1345,
        places: &[
        ],
    },
    // history_the_order_is_too_long
    Message {
        number: 1346,
        places: &[
        ],
    },
    // history_the_two_networks_need_different_names
    Message {
        number: 1347,
        places: &[
        ],
    },
    // history_the_two_times_are_further_apart_now
    Message {
        number: 1348,
        places: &[
        ],
    },
    // history_this_is_not_asked_any_more
    Message {
        number: 1349,
        places: &[
        ],
    },
    // history_too_many_streams_are_kept_remove_one
    Message {
        number: 1350,
        places: &[
        ],
    },
    // history_two_networks_are_joined_already
    Message {
        number: 1351,
        places: &[
        ],
    },
    // history_of_in_use
    Message {
        number: 1352,
        places: &[
            Place { name: "used", kind: Kind::Count, how: How::Plain, list: false },
            Place { name: "most", kind: Kind::Count, how: How::Plain, list: false },
        ],
    },
    // history_the_stream_has_channels
    Message {
        number: 1353,
        places: &[
            Place { name: "channels", kind: Kind::Count, how: How::Plain, list: false },
        ],
    },
    // refused_the_name_is_longer_than_bytes
    Message {
        number: 1354,
        places: &[
            Place { name: "most", kind: Kind::Count, how: How::Plain, list: false },
        ],
    },
    // refused_the_name_holds_a_control_character
    Message {
        number: 1355,
        places: &[
        ],
    },
    // refused_the_label_is_longer_than_bytes
    Message {
        number: 1356,
        places: &[
            Place { name: "most", kind: Kind::Count, how: How::Plain, list: false },
        ],
    },
    // refused_the_label_holds_a_control_character
    Message {
        number: 1357,
        places: &[
        ],
    },
    // refused_the_identity_is_longer_than_bytes
    Message {
        number: 1358,
        places: &[
            Place { name: "most", kind: Kind::Count, how: How::Plain, list: false },
        ],
    },
    // refused_the_identity_holds_a_control_character
    Message {
        number: 1359,
        places: &[
        ],
    },
    // refused_the_stream_is_longer_than_bytes
    Message {
        number: 1360,
        places: &[
            Place { name: "most", kind: Kind::Count, how: How::Plain, list: false },
        ],
    },
    // refused_the_stream_holds_a_control_character
    Message {
        number: 1361,
        places: &[
        ],
    },
    // refused_the_output_is_longer_than_bytes
    Message {
        number: 1362,
        places: &[
            Place { name: "most", kind: Kind::Count, how: How::Plain, list: false },
        ],
    },
    // refused_the_output_holds_a_control_character
    Message {
        number: 1363,
        places: &[
        ],
    },
    // refused_the_input_is_longer_than_bytes
    Message {
        number: 1364,
        places: &[
            Place { name: "most", kind: Kind::Count, how: How::Plain, list: false },
        ],
    },
    // refused_the_input_holds_a_control_character
    Message {
        number: 1365,
        places: &[
        ],
    },
    // refused_the_device_is_longer_than_bytes
    Message {
        number: 1366,
        places: &[
            Place { name: "most", kind: Kind::Count, how: How::Plain, list: false },
        ],
    },
    // refused_the_device_holds_a_control_character
    Message {
        number: 1367,
        places: &[
        ],
    },
    // refused_the_unit_is_longer_than_bytes
    Message {
        number: 1368,
        places: &[
            Place { name: "most", kind: Kind::Count, how: How::Plain, list: false },
        ],
    },
    // refused_the_unit_holds_a_control_character
    Message {
        number: 1369,
        places: &[
        ],
    },
    // refused_the_model_is_longer_than_bytes
    Message {
        number: 1370,
        places: &[
            Place { name: "most", kind: Kind::Count, how: How::Plain, list: false },
        ],
    },
    // refused_the_model_holds_a_control_character
    Message {
        number: 1371,
        places: &[
        ],
    },
    // refused_the_id_is_longer_than_bytes
    Message {
        number: 1372,
        places: &[
            Place { name: "most", kind: Kind::Count, how: How::Plain, list: false },
        ],
    },
    // refused_the_id_holds_a_control_character
    Message {
        number: 1373,
        places: &[
        ],
    },
    // refused_the_encoding_is_longer_than_bytes
    Message {
        number: 1374,
        places: &[
            Place { name: "most", kind: Kind::Count, how: How::Plain, list: false },
        ],
    },
    // refused_the_encoding_holds_a_control_character
    Message {
        number: 1375,
        places: &[
        ],
    },
    // refused_the_input_device_is_longer_than_bytes
    Message {
        number: 1376,
        places: &[
            Place { name: "most", kind: Kind::Count, how: How::Plain, list: false },
        ],
    },
    // refused_the_input_device_holds_a_control_character
    Message {
        number: 1377,
        places: &[
        ],
    },
    // refused_the_outputs_name_is_empty
    Message {
        number: 1378,
        places: &[
        ],
    },
    // refused_the_inputs_name_is_empty
    Message {
        number: 1379,
        places: &[
        ],
    },
    // refused_the_location_holds_a_control_character_a
    Message {
        number: 1380,
        places: &[
        ],
    },
    // refused_the_location_is_only_spaces
    Message {
        number: 1381,
        places: &[
        ],
    },
    // refused_the_location_is_longer_than_bytes
    Message {
        number: 1382,
        places: &[
            Place { name: "most", kind: Kind::Count, how: How::Plain, list: false },
        ],
    },
    // refused_the_description_is_longer_than_bytes
    Message {
        number: 1383,
        places: &[
            Place { name: "most", kind: Kind::Count, how: How::Plain, list: false },
        ],
    },
    // refused_too_many_subscriptions_at_most
    Message {
        number: 1384,
        places: &[
            Place { name: "most", kind: Kind::Count, how: How::Plain, list: false },
        ],
    },
    // refused_no_output
    Message {
        number: 1385,
        places: &[
            Place { name: "output", kind: Kind::Count, how: How::Plain, list: false },
        ],
    },
    // refused_no_subscription_or_send
    Message {
        number: 1386,
        places: &[
            Place { name: "id", kind: Kind::Count, how: How::Plain, list: false },
        ],
    },
    // refused_the_stream_name_is_empty
    Message {
        number: 1387,
        places: &[
        ],
    },
    // refused_output_appears_twice_in_the_map
    Message {
        number: 1388,
        places: &[
            Place { name: "output", kind: Kind::Count, how: How::Plain, list: false },
        ],
    },
    // refused_bad_channel
    Message {
        number: 1389,
        places: &[
            Place { name: "channel", kind: Kind::Count, how: How::Plain, list: false },
        ],
    },
    // refused_bad_id
    Message {
        number: 1390,
        places: &[
            Place { name: "id", kind: Kind::Count, how: How::Plain, list: false },
        ],
    },
    // refused_too_many_sends_at_most_of_them
    Message {
        number: 1391,
        places: &[
            Place { name: "most", kind: Kind::Count, how: How::Plain, list: false },
            Place { name: "unicast", kind: Kind::Count, how: How::Plain, list: false },
        ],
    },
    // refused_no_input
    Message {
        number: 1392,
        places: &[
            Place { name: "input", kind: Kind::Count, how: How::Plain, list: false },
        ],
    },
    // refused_a_send_takes_1_to_sources
    Message {
        number: 1393,
        places: &[
            Place { name: "most", kind: Kind::Count, how: How::Plain, list: false },
        ],
    },
    // refused_another_send_has_this_name
    Message {
        number: 1394,
        places: &[
        ],
    },
    // refused_the_inputs_are_already_set
    Message {
        number: 1395,
        places: &[
        ],
    },
    // refused_the_outputs_are_already_set
    Message {
        number: 1396,
        places: &[
        ],
    },
    // refused_the_outputs_and_inputs_are_the_hardware
    Message {
        number: 1397,
        places: &[
        ],
    },
    // refused_too_many_routes_in_one_take_at
    Message {
        number: 1398,
        places: &[
            Place { name: "most", kind: Kind::Count, how: How::Plain, list: false },
        ],
    },
    // refused_output_is_named_twice_in_one_take
    Message {
        number: 1399,
        places: &[
            Place { name: "output", kind: Kind::Count, how: How::Plain, list: false },
        ],
    },
    // refused_the_stream_named_for_output_has_no
    Message {
        number: 1400,
        places: &[
            Place { name: "output", kind: Kind::Count, how: How::Plain, list: false },
        ],
    },
    // refused_output_no_longer_plays_what_it_did
    Message {
        number: 1401,
        places: &[
            Place { name: "output", kind: Kind::Count, how: How::Plain, list: false },
        ],
    },
    // refused_is_not_a_group_or_address_a
    Message {
        number: 1402,
        places: &[
            Place { name: "address", kind: Kind::Literal, how: How::Plain, list: false },
        ],
    },
    // refused_the_port_is_0
    Message {
        number: 1403,
        places: &[
        ],
    },
    // refused_the_patch_is_pinned_pinned_the_patch
    Message {
        number: 1404,
        places: &[
        ],
    },
    // refused_this_engine_serves_no_ptp_clock_no
    Message {
        number: 1405,
        places: &[
        ],
    },
    // refused_the_patch_could_not_be_saved
    Message {
        number: 1406,
        places: &[
        ],
    },
    // refused_the_trusted_leader_list_is_refused
    Message {
        number: 1407,
        places: &[
        ],
    },
    // refused_is_over_this_devices_limit_no_room
    Message {
        number: 1408,
        places: &[
            Place { name: "stream", kind: Kind::Name, how: How::Plain, list: false },
            Place { name: "channels", kind: Kind::Count, how: How::Plain, list: false },
            Place { name: "needs", kind: Kind::Literal, how: How::Plain, list: false },
            Place { name: "free", kind: Kind::Literal, how: How::Plain, list: false },
            Place { name: "most", kind: Kind::Literal, how: How::Plain, list: false },
        ],
    },
    // refused_of_dante_output_blocks_in_use
    Message {
        number: 1409,
        places: &[
            Place { name: "used", kind: Kind::Count, how: How::Plain, list: false },
            Place { name: "most", kind: Kind::Count, how: How::Plain, list: false },
        ],
    },
    // refused_the_dante_output_blocks_carry_different_sources
    Message {
        number: 1410,
        places: &[
            Place { name: "most", kind: Kind::Count, how: How::Plain, list: false },
        ],
    },
    // refused_there_would_be_dante_output_blocks_and
    Message {
        number: 1411,
        places: &[
            Place { name: "blocks", kind: Kind::Count, how: How::Plain, list: false },
            Place { name: "most", kind: Kind::Count, how: How::Plain, list: false },
            Place { name: "over", kind: Kind::Count, how: How::Plain, list: false },
        ],
    },
    // refused_the_dante_output_blocks_would_carry_different
    Message {
        number: 1412,
        places: &[
            Place { name: "sources", kind: Kind::Count, how: How::Plain, list: false },
            Place { name: "most", kind: Kind::Count, how: How::Plain, list: false },
            Place { name: "over", kind: Kind::Count, how: How::Plain, list: false },
        ],
    },
    // refused_the_audio_of_the_dante_output_blocks
    Message {
        number: 1413,
        places: &[
            Place { name: "needs", kind: Kind::Literal, how: How::Plain, list: false },
            Place { name: "most", kind: Kind::Literal, how: How::Plain, list: false },
        ],
    },
    // refused_carries_the_source_the_one_at_take
    Message {
        number: 1414,
        places: &[
            Place { name: "block", kind: Kind::Name, how: How::Plain, list: false },
            Place { name: "source", kind: Kind::Name, how: How::Plain, list: false },
            Place { name: "address", kind: Kind::Literal, how: How::Plain, list: false },
        ],
    },
    // refused_the_dante_output_blocks_could_not_be
    Message {
        number: 1415,
        places: &[
        ],
    },
    // refused_there_is_no_such_dante_output_block
    Message {
        number: 1416,
        places: &[
        ],
    },
    // refused_the_dante_output_block_has_no_channel
    Message {
        number: 1417,
        places: &[
            Place { name: "channel", kind: Kind::Count, how: How::Plain, list: false },
        ],
    },
    // refused_a_dante_output_block_has_1_to
    Message {
        number: 1418,
        places: &[
            Place { name: "most", kind: Kind::Count, how: How::Plain, list: false },
            Place { name: "channels", kind: Kind::Count, how: How::Plain, list: false },
        ],
    },
    // refused_a_dante_output_block_has_1_2
    Message {
        number: 1419,
        places: &[
            Place { name: "channels", kind: Kind::Count, how: How::Plain, list: false },
        ],
    },
    // refused_the_delay_is_5_or_10_ms
    Message {
        number: 1420,
        places: &[
            Place { name: "delay", kind: Kind::Count, how: How::Plain, list: false },
        ],
    },
    // refused_the_chain_is_not_one_that_can
    Message {
        number: 1421,
        places: &[
            Place { name: "most", kind: Kind::Count, how: How::Plain, list: false },
        ],
    },
    // refused_it_has_a_block_already
    Message {
        number: 1422,
        places: &[
            Place { name: "block", kind: Kind::Name, how: How::Plain, list: false },
        ],
    },
    // refused_it_announces_no_device_id_so_it
    Message {
        number: 1423,
        places: &[
        ],
    },
    // refused_the_streams_name_is_empty_too_long
    Message {
        number: 1424,
        places: &[
        ],
    },
    // refused_the_streams_description_is_empty_too_long
    Message {
        number: 1425,
        places: &[
        ],
    },
    // refused_another_device_has_that_name_by_now
    Message {
        number: 1426,
        places: &[
        ],
    },
    // refused_looking_for_other_blocks_first_s
    Message {
        number: 1427,
        places: &[
            Place { name: "seconds", kind: Kind::Count, how: How::Plain, list: false },
        ],
    },
    // refused_these_are_another_systems_blocks_to_take
    Message {
        number: 1428,
        places: &[
            Place { name: "system", kind: Kind::Literal, how: How::Plain, list: false },
        ],
    },
    // refused_is_not_announced_from_there
    Message {
        number: 1429,
        places: &[
            Place { name: "source", kind: Kind::Name, how: How::Plain, list: false },
        ],
    },
    // refused_it_has_another_address_session_or_number
    Message {
        number: 1430,
        places: &[
            Place { name: "block", kind: Kind::Name, how: How::Plain, list: false },
        ],
    },
    // refused_its_counts_of_changes_are_out_of
    Message {
        number: 1431,
        places: &[
        ],
    },
    // refused_it_has_no_blocks
    Message {
        number: 1432,
        places: &[
        ],
    },
    // refused_it_is_longer_than_bytes
    Message {
        number: 1433,
        places: &[
            Place { name: "most", kind: Kind::Count, how: How::Plain, list: false },
        ],
    },
    // refused_another_block_has_the_address_of_too
    Message {
        number: 1434,
        places: &[
            Place { name: "block", kind: Kind::Name, how: How::Plain, list: false },
        ],
    },
    // refused_carries_the_dante_output_blocks_add_it
    Message {
        number: 1435,
        places: &[
            Place { name: "computer", kind: Kind::Name, how: How::Plain, list: false },
        ],
    },
    // refused_carries_the_dante_output_blocks_add_it_2
    Message {
        number: 1436,
        places: &[
            Place { name: "address", kind: Kind::Literal, how: How::Plain, list: false },
            Place { name: "block", kind: Kind::Name, how: How::Plain, list: false },
        ],
    },
    // refused_sends_them_and_one_engine_does_stop
    Message {
        number: 1437,
        places: &[
            Place { name: "address", kind: Kind::Literal, how: How::Plain, list: false },
        ],
    },
    // refused_one_engine_carries_the_dante_output_blocks
    Message {
        number: 1438,
        places: &[
            Place { name: "computer", kind: Kind::Name, how: How::Plain, list: false },
        ],
    },
    // refused_one_engine_carries_the_dante_output_blocks_2
    Message {
        number: 1439,
        places: &[
        ],
    },
    // refused_this_engine_has_no_network_address
    Message {
        number: 1440,
        places: &[
        ],
    },
    // refused_this_engine_carries_no_dante_output_blocks
    Message {
        number: 1441,
        places: &[
        ],
    },
    // refused_a_blocks_name_is_1_to_bytes
    Message {
        number: 1442,
        places: &[
            Place { name: "most", kind: Kind::Count, how: How::Plain, list: false },
        ],
    },
    // refused_a_channels_label_is_up_to_bytes
    Message {
        number: 1443,
        places: &[
            Place { name: "most", kind: Kind::Count, how: How::Plain, list: false },
        ],
    },
    // refused_a_name_like_is_taken_dante_controller
    Message {
        number: 1444,
        places: &[
            Place { name: "name", kind: Kind::Name, how: How::Plain, list: false },
        ],
    },
    // refused_of_dante_output_blocks_on_add_a
    Message {
        number: 1445,
        places: &[
            Place { name: "used", kind: Kind::Count, how: How::Plain, list: false },
            Place { name: "most", kind: Kind::Count, how: How::Plain, list: false },
            Place { name: "computer", kind: Kind::Name, how: How::Plain, list: false },
        ],
    },
    // refused_of_dante_output_channels_on_add_a
    Message {
        number: 1446,
        places: &[
            Place { name: "used", kind: Kind::Count, how: How::Plain, list: false },
            Place { name: "most", kind: Kind::Count, how: How::Plain, list: false },
            Place { name: "computer", kind: Kind::Name, how: How::Plain, list: false },
        ],
    },
    // refused_it_is_the_home_of_give_them
    Message {
        number: 1447,
        places: &[
            Place { name: "blocks", kind: Kind::Name, how: How::Plain, list: false },
        ],
    },
    // refused_it_is_the_only_engine_that_can
    Message {
        number: 1448,
        places: &[
            Place { name: "blocks", kind: Kind::Name, how: How::Plain, list: false },
        ],
    },
    // refused_cannot_send_now_it_has_no_ptp
    Message {
        number: 1449,
        places: &[
            Place { name: "computer", kind: Kind::Name, how: How::Plain, list: false },
        ],
    },
    // refused_no_engine_has_room_for_and_its
    Message {
        number: 1450,
        places: &[
            Place { name: "block", kind: Kind::Name, how: How::Plain, list: false },
        ],
    },
    // refused_version_of_the_dante_output_blocks_is
    Message {
        number: 1451,
        places: &[
            Place { name: "version", kind: Kind::Count, how: How::Plain, list: false },
        ],
    },
    // refused_no_dante_output_block_was_added
    Message {
        number: 1452,
        places: &[
        ],
    },
    // refused_no_dante_output_block_was_taken_over
    Message {
        number: 1453,
        places: &[
        ],
    },
    // refused_the_chain_of_the_dante_output_blocks
    Message {
        number: 1454,
        places: &[
        ],
    },
    // refused_the_order_of_the_dante_output_blocks
    Message {
        number: 1455,
        places: &[
        ],
    },
    // refused_who_carries_the_dante_output_blocks_was
    Message {
        number: 1456,
        places: &[
        ],
    },
    // refused_the_dante_output_blocks_were_not_changed
    Message {
        number: 1457,
        places: &[
        ],
    },
    // refused_the_dante_output_block_was_not_changed
    Message {
        number: 1458,
        places: &[
        ],
    },
    // refused_the_dante_output_block_was_not_removed
    Message {
        number: 1459,
        places: &[
        ],
    },
    // refused_channel_was_not_changed
    Message {
        number: 1460,
        places: &[
            Place { name: "block", kind: Kind::Name, how: How::Plain, list: false },
            Place { name: "channel", kind: Kind::Count, how: How::Plain, list: false },
        ],
    },
    // refused_channel_was_not_labelled
    Message {
        number: 1461,
        places: &[
            Place { name: "block", kind: Kind::Name, how: How::Plain, list: false },
            Place { name: "channel", kind: Kind::Count, how: How::Plain, list: false },
        ],
    },
    // refused_channel_was_not_labelled_2
    Message {
        number: 1462,
        places: &[
            Place { name: "channel", kind: Kind::Count, how: How::Plain, list: false },
        ],
    },
    // refused_was_not_given_another_delay
    Message {
        number: 1463,
        places: &[
            Place { name: "block", kind: Kind::Name, how: How::Plain, list: false },
        ],
    },
    // refused_was_not_given_another_home
    Message {
        number: 1464,
        places: &[
            Place { name: "block", kind: Kind::Name, how: How::Plain, list: false },
        ],
    },
    // refused_was_not_renamed
    Message {
        number: 1465,
        places: &[
            Place { name: "block", kind: Kind::Name, how: How::Plain, list: false },
        ],
    },
    // refused_a_document_of_the_dante_output_blocks
    Message {
        number: 1466,
        places: &[
        ],
    },
    // refused_a_document_of_the_dante_output_blocks_2
    Message {
        number: 1467,
        places: &[
            Place { name: "computer", kind: Kind::Name, how: How::Plain, list: false },
        ],
    },
    // refused_a_document_of_the_dante_output_blocks_3
    Message {
        number: 1468,
        places: &[
            Place { name: "computer", kind: Kind::Name, how: How::Plain, list: false },
            Place { name: "address", kind: Kind::Literal, how: How::Plain, list: false },
        ],
    },
    // refused_did_not_take_this_engines_dante_output
    Message {
        number: 1469,
        places: &[
            Place { name: "computer", kind: Kind::Name, how: How::Plain, list: false },
        ],
    },
    // event_subscription_added
    Message {
        number: 1470,
        places: &[
            Place { name: "name", kind: Kind::Name, how: How::Plain, list: false },
        ],
    },
    // event_subscription_removed
    Message {
        number: 1471,
        places: &[
            Place { name: "name", kind: Kind::Name, how: How::Plain, list: false },
        ],
    },
    // event_subscription_source_set
    Message {
        number: 1472,
        places: &[
            Place { name: "name", kind: Kind::Name, how: How::Plain, list: false },
        ],
    },
    // event_subscription_channels_mapped
    Message {
        number: 1473,
        places: &[
            Place { name: "name", kind: Kind::Name, how: How::Plain, list: false },
        ],
    },
    // event_subscription_enabled
    Message {
        number: 1474,
        places: &[
            Place { name: "name", kind: Kind::Name, how: How::Plain, list: false },
        ],
    },
    // event_subscription_disabled
    Message {
        number: 1475,
        places: &[
            Place { name: "name", kind: Kind::Name, how: How::Plain, list: false },
        ],
    },
    // event_subscription_renamed
    Message {
        number: 1476,
        places: &[
            Place { name: "name", kind: Kind::Name, how: How::Plain, list: false },
        ],
    },
    // event_subscription_second_path_added
    Message {
        number: 1477,
        places: &[
            Place { name: "name", kind: Kind::Name, how: How::Plain, list: false },
        ],
    },
    // event_subscription_second_path_removed
    Message {
        number: 1478,
        places: &[
            Place { name: "name", kind: Kind::Name, how: How::Plain, list: false },
        ],
    },
    // event_subscription_delay_set
    Message {
        number: 1479,
        places: &[
            Place { name: "name", kind: Kind::Name, how: How::Plain, list: false },
        ],
    },
    // event_subscription_address_set
    Message {
        number: 1480,
        places: &[
            Place { name: "name", kind: Kind::Name, how: How::Plain, list: false },
        ],
    },
    // event_subscription_in_the_patch_file
    Message {
        number: 1481,
        places: &[
            Place { name: "name", kind: Kind::Name, how: How::Plain, list: false },
        ],
    },
    // event_send_added
    Message {
        number: 1482,
        places: &[
            Place { name: "name", kind: Kind::Name, how: How::Plain, list: false },
        ],
    },
    // event_send_removed
    Message {
        number: 1483,
        places: &[
            Place { name: "name", kind: Kind::Name, how: How::Plain, list: false },
        ],
    },
    // event_send_source_set
    Message {
        number: 1484,
        places: &[
            Place { name: "name", kind: Kind::Name, how: How::Plain, list: false },
        ],
    },
    // event_send_channels_mapped
    Message {
        number: 1485,
        places: &[
            Place { name: "name", kind: Kind::Name, how: How::Plain, list: false },
        ],
    },
    // event_send_enabled
    Message {
        number: 1486,
        places: &[
            Place { name: "name", kind: Kind::Name, how: How::Plain, list: false },
        ],
    },
    // event_send_disabled
    Message {
        number: 1487,
        places: &[
            Place { name: "name", kind: Kind::Name, how: How::Plain, list: false },
        ],
    },
    // event_send_renamed
    Message {
        number: 1488,
        places: &[
            Place { name: "name", kind: Kind::Name, how: How::Plain, list: false },
        ],
    },
    // event_send_second_path_added
    Message {
        number: 1489,
        places: &[
            Place { name: "name", kind: Kind::Name, how: How::Plain, list: false },
        ],
    },
    // event_send_second_path_removed
    Message {
        number: 1490,
        places: &[
            Place { name: "name", kind: Kind::Name, how: How::Plain, list: false },
        ],
    },
    // event_send_delay_set
    Message {
        number: 1491,
        places: &[
            Place { name: "name", kind: Kind::Name, how: How::Plain, list: false },
        ],
    },
    // event_send_address_set
    Message {
        number: 1492,
        places: &[
            Place { name: "name", kind: Kind::Name, how: How::Plain, list: false },
        ],
    },
    // event_send_in_the_patch_file
    Message {
        number: 1493,
        places: &[
            Place { name: "name", kind: Kind::Name, how: How::Plain, list: false },
        ],
    },
    // event_ptp_leader_changed_from_to
    Message {
        number: 1494,
        places: &[
            Place { name: "from", kind: Kind::Literal, how: How::Plain, list: false },
            Place { name: "to", kind: Kind::Literal, how: How::Plain, list: false },
        ],
    },
    // event_clock_role_set_to_automatic_by_quality
    Message {
        number: 1495,
        places: &[
        ],
    },
    // event_clock_role_set_to_automatic_by_quality_2
    Message {
        number: 1496,
        places: &[
        ],
    },
    // event_clock_role_set_to_automatic_by_quality_3
    Message {
        number: 1497,
        places: &[
        ],
    },
    // event_clock_role_set_to_pinned_primary_priority1
    Message {
        number: 1498,
        places: &[
            Place { name: "priority", kind: Kind::Count, how: How::Plain, list: false },
        ],
    },
    // event_clock_role_set_to_pinned_primary_priority1_2
    Message {
        number: 1499,
        places: &[
            Place { name: "priority", kind: Kind::Count, how: How::Plain, list: false },
        ],
    },
    // event_clock_role_set_to_pinned_primary_priority1_3
    Message {
        number: 1500,
        places: &[
            Place { name: "priority", kind: Kind::Count, how: How::Plain, list: false },
        ],
    },
    // event_clock_role_set_to_pinned_backup_priority1
    Message {
        number: 1501,
        places: &[
            Place { name: "priority", kind: Kind::Count, how: How::Plain, list: false },
        ],
    },
    // event_clock_role_set_to_pinned_backup_priority1_2
    Message {
        number: 1502,
        places: &[
            Place { name: "priority", kind: Kind::Count, how: How::Plain, list: false },
        ],
    },
    // event_clock_role_set_to_pinned_backup_priority1_3
    Message {
        number: 1503,
        places: &[
            Place { name: "priority", kind: Kind::Count, how: How::Plain, list: false },
        ],
    },
    // history_check_igmp_querier_not_looked_for_check_igmp
    Message {
        number: 1504,
        places: &[
        ],
    },
    // history_check_multicast_ptp_received
    Message {
        number: 1505,
        places: &[
        ],
    },
    // history_check_multicast_no_ptp_from_another_device_received
    Message {
        number: 1506,
        places: &[
        ],
    },
    // history_check_cable_network_interface_not_read
    Message {
        number: 1507,
        places: &[
        ],
    },
    // history_check_network_wi_fi_use_a_cable
    Message {
        number: 1508,
        places: &[
        ],
    },
    // history_check_cable_no_link_check_cable_and_switch
    Message {
        number: 1509,
        places: &[
        ],
    },
    // history_check_cable_speed_not_known
    Message {
        number: 1510,
        places: &[
        ],
    },
    // history_check_cable_mbit_s_use_a_port_and
    Message {
        number: 1511,
        places: &[
            Place { name: "speed", kind: Kind::Count, how: How::Plain, list: false },
        ],
    },
    // history_check_cable_mbit_s_energy_saving_eee_not
    Message {
        number: 1512,
        places: &[
            Place { name: "speed", kind: Kind::Count, how: How::Plain, list: false },
        ],
    },
    // history_check_ptp_clock_not_read_yet
    Message {
        number: 1513,
        places: &[
        ],
    },
    // history_check_ptp_clock_leader
    Message {
        number: 1514,
        places: &[
        ],
    },
    // history_check_ptp_clock_locked_to_the_leader
    Message {
        number: 1515,
        places: &[
        ],
    },
    // history_check_ptp_clock_not_locked_check_the_leader
    Message {
        number: 1516,
        places: &[
        ],
    },
    // history_check_ptp_clock_free_running_no_leader_check
    Message {
        number: 1517,
        places: &[
        ],
    },
    // history_check_ptp_clock_none_runs
    Message {
        number: 1518,
        places: &[
        ],
    },
    // history_check_sound_output_no_device_connect_or_choose
    Message {
        number: 1519,
        places: &[
        ],
    },
    // history_check_sound_card_stands_still_check_the_sound
    Message {
        number: 1520,
        places: &[
        ],
    },
    // history_check_sound_card_runs
    Message {
        number: 1521,
        places: &[
        ],
    },
    // history_check_sound_card_not_known_whether_it_runs
    Message {
        number: 1522,
        places: &[
        ],
    },
    // history_check_patch_file_not_saved_check_the_disk
    Message {
        number: 1523,
        places: &[
        ],
    },
    // history_check_patch_file_read_only_changes_are_lost
    Message {
        number: 1524,
        places: &[
        ],
    },
    // history_check_patch_file_pinned
    Message {
        number: 1525,
        places: &[
        ],
    },
    // history_check_patch_file_saved
    Message {
        number: 1526,
        places: &[
        ],
    },
    // history_check_patch_file_no_save_since_the_start
    Message {
        number: 1527,
        places: &[
        ],
    },
    // history_check_discovery_this_device_is_not_announced_check
    Message {
        number: 1528,
        places: &[
        ],
    },
    // history_check_discovery_devices_found
    Message {
        number: 1529,
        places: &[
        ],
    },
    // history_check_discovery_no_other_device_found
    Message {
        number: 1530,
        places: &[
        ],
    },
    // history_check_message_address_none_set
    Message {
        number: 1531,
        places: &[
        ],
    },
    // history_check_message_address_not_tried
    Message {
        number: 1532,
        places: &[
        ],
    },
    // history_for_the_dante_output_blocks
    Message {
        number: 1533,
        places: &[
            Place { name: "source", kind: Kind::Name, how: How::Plain, list: false },
        ],
    },
    // history_not_played_sends_to_its_address_and
    Message {
        number: 1534,
        places: &[
            Place { name: "from", kind: Kind::Literal, how: How::Plain, list: false },
            Place { name: "group", kind: Kind::Literal, how: How::Plain, list: false },
            Place { name: "port", kind: Kind::Count, how: How::Plain, list: false },
            Place { name: "source", kind: Kind::Name, how: How::Plain, list: false },
        ],
    },
    // history_not_played_sends_to_its_address_and_2
    Message {
        number: 1535,
        places: &[
            Place { name: "from", kind: Kind::Literal, how: How::Plain, list: false },
            Place { name: "group", kind: Kind::Literal, how: How::Plain, list: false },
            Place { name: "port", kind: Kind::Count, how: How::Plain, list: false },
            Place { name: "source", kind: Kind::Name, how: How::Plain, list: false },
        ],
    },
    // history_not_played_sends_to_its_address_and_3
    Message {
        number: 1536,
        places: &[
            Place { name: "from", kind: Kind::Literal, how: How::Plain, list: false },
            Place { name: "group", kind: Kind::Literal, how: How::Plain, list: false },
            Place { name: "port", kind: Kind::Count, how: How::Plain, list: false },
            Place { name: "source", kind: Kind::Name, how: How::Plain, list: false },
        ],
    },
    // history_not_played_is_one_of_several_that
    Message {
        number: 1537,
        places: &[
            Place { name: "from", kind: Kind::Literal, how: How::Plain, list: false },
            Place { name: "group", kind: Kind::Literal, how: How::Plain, list: false },
            Place { name: "port", kind: Kind::Count, how: How::Plain, list: false },
            Place { name: "source", kind: Kind::Name, how: How::Plain, list: false },
        ],
    },
    // history_not_played_yet_sends_to_its_address
    Message {
        number: 1538,
        places: &[
            Place { name: "from", kind: Kind::Literal, how: How::Plain, list: false },
            Place { name: "group", kind: Kind::Literal, how: How::Plain, list: false },
            Place { name: "port", kind: Kind::Count, how: How::Plain, list: false },
            Place { name: "source", kind: Kind::Name, how: How::Plain, list: false },
            Place { name: "seconds", kind: Kind::Count, how: How::Plain, list: false },
        ],
    },
    // history_not_played_is_announced_at_its_address
    Message {
        number: 1539,
        places: &[
            Place { name: "other", kind: Kind::Name, how: How::Plain, list: false },
        ],
    },
    // history_not_played_its_address_was_s_before
    Message {
        number: 1540,
        places: &[
            Place { name: "other", kind: Kind::Name, how: How::Plain, list: false },
        ],
    },
    // history_not_played_is_announced_from_another_address
    Message {
        number: 1541,
        places: &[
            Place { name: "source", kind: Kind::Name, how: How::Plain, list: false },
            Place { name: "from", kind: Kind::Literal, how: How::Plain, list: false },
        ],
    },
    // history_not_played_sends_to_its_addresses_and
    Message {
        number: 1542,
        places: &[
            Place { name: "from", kind: Kind::Literal, how: How::Plain, list: false },
            Place { name: "source", kind: Kind::Name, how: How::Plain, list: false },
        ],
    },
    // history_and_others_send_to_s_address_and
    Message {
        number: 1543,
        places: &[
            Place { name: "from", kind: Kind::Literal, how: How::Plain, list: false },
            Place { name: "source", kind: Kind::Name, how: How::Plain, list: false },
        ],
    },
    // history_s_address_was_s_before_which_of
    Message {
        number: 1544,
        places: &[
            Place { name: "source", kind: Kind::Name, how: How::Plain, list: false },
            Place { name: "other", kind: Kind::Name, how: How::Plain, list: false },
        ],
    },
    // history_another_is_announced_at_by_staying_at
    Message {
        number: 1545,
        places: &[
            Place { name: "source", kind: Kind::Name, how: How::Plain, list: false },
            Place { name: "group", kind: Kind::Literal, how: How::Plain, list: false },
            Place { name: "port", kind: Kind::Count, how: How::Plain, list: false },
            Place { name: "from", kind: Kind::Literal, how: How::Plain, list: false },
        ],
    },
    // history_is_announced_at_its_address_too_playing
    Message {
        number: 1546,
        places: &[
            Place { name: "other", kind: Kind::Name, how: How::Plain, list: false },
        ],
    },
    // history_is_announced_by_for
    Message {
        number: 1547,
        places: &[
            Place { name: "source", kind: Kind::Name, how: How::Plain, list: false },
            Place { name: "by", kind: Kind::Literal, how: How::Plain, list: false },
            Place { name: "for", kind: Kind::Literal, how: How::Plain, list: false },
        ],
    },
    // history_is_announced_by_for_not_followed
    Message {
        number: 1548,
        places: &[
            Place { name: "source", kind: Kind::Name, how: How::Plain, list: false },
            Place { name: "by", kind: Kind::Literal, how: How::Plain, list: false },
            Place { name: "for", kind: Kind::Literal, how: How::Plain, list: false },
        ],
    },
    // history_played_by_its_address_is_announced_there
    Message {
        number: 1549,
        places: &[
            Place { name: "name", kind: Kind::Name, how: How::Plain, list: false },
        ],
    },
    // history_back_to
    Message {
        number: 1550,
        places: &[
            Place { name: "group", kind: Kind::Literal, how: How::Plain, list: false },
            Place { name: "port", kind: Kind::Count, how: How::Plain, list: false },
        ],
    },
    // history_moved_to
    Message {
        number: 1551,
        places: &[
            Place { name: "group", kind: Kind::Literal, how: How::Plain, list: false },
            Place { name: "port", kind: Kind::Count, how: How::Plain, list: false },
        ],
    },
    // history_joining_it_as_it_was_described
    Message {
        number: 1552,
        places: &[
        ],
    },
    // history_all_its_channels_are_sent
    Message {
        number: 1553,
        places: &[
        ],
    },
    // history_joined_on_ptp
    Message {
        number: 1554,
        places: &[
        ],
    },
    // history_another_unit_has_the_name
    Message {
        number: 1555,
        places: &[
        ],
    },
    // history_a_unit_that_cannot_be_told_to
    Message {
        number: 1556,
        places: &[
        ],
    },
    // history_unit_replaced
    Message {
        number: 1557,
        places: &[
        ],
    },
    // history_not_told_to_be_its_own
    Message {
        number: 1558,
        places: &[
        ],
    },
    // history_what_was_not_told_to_be_its
    Message {
        number: 1559,
        places: &[
        ],
    },
    // history_its_device_is_announced_from_another_address
    Message {
        number: 1560,
        places: &[
        ],
    },
    // history_nothing_speaks_against_what_plays
    Message {
        number: 1561,
        places: &[
        ],
    },
    // history_changing_over_to_its_device_at
    Message {
        number: 1562,
        places: &[
            Place { name: "address", kind: Kind::Literal, how: How::Plain, list: false },
        ],
    },
    // history_receiving_again_after_s
    Message {
        number: 1563,
        places: &[
            Place { name: "seconds", kind: Kind::Count, how: How::Plain, list: false },
        ],
    },
    // history_missing_for_s_joining_again_and_every
    Message {
        number: 1564,
        places: &[
            Place { name: "seconds", kind: Kind::Count, how: How::Plain, list: false },
            Place { name: "every", kind: Kind::Count, how: How::Plain, list: false },
        ],
    },
    // history_silent_at_every_address_with_this_name
    Message {
        number: 1565,
        places: &[
            Place { name: "seconds", kind: Kind::Count, how: How::Plain, list: false },
        ],
    },
    // history_its_sender_sends_channels_now_before_check
    Message {
        number: 1566,
        places: &[
            Place { name: "now", kind: Kind::Count, how: How::Plain, list: false },
            Place { name: "before", kind: Kind::Count, how: How::Plain, list: false },
        ],
    },
    // history_channel_is_not_sent_now_playing_the
    Message {
        number: 1567,
        places: &[
            Place { name: "channels", kind: Kind::Literal, how: How::Plain, list: false },
        ],
    },
    // history_channels_are_not_sent_now_playing_the
    Message {
        number: 1568,
        places: &[
            Place { name: "channels", kind: Kind::Literal, how: How::Plain, list: false },
        ],
    },
    // history_held_no_room_for_its_audio_channels
    Message {
        number: 1569,
        places: &[
            Place { name: "channels", kind: Kind::Count, how: How::Plain, list: false },
        ],
    },
    // history_held_no_room_for_its_audio_channel
    Message {
        number: 1570,
        places: &[
            Place { name: "channels", kind: Kind::Count, how: How::Plain, list: false },
        ],
    },
    // history_resyncing_resyncs_in_the_last_10_s
    Message {
        number: 1571,
        places: &[
            Place { name: "resyncs", kind: Kind::Count, how: How::Plain, list: false },
        ],
    },
    // history_path_down
    Message {
        number: 1572,
        places: &[
            Place { name: "path", kind: Kind::Count, how: How::Plain, list: false },
        ],
    },
    // history_path_back
    Message {
        number: 1573,
        places: &[
            Place { name: "path", kind: Kind::Count, how: How::Plain, list: false },
        ],
    },
    // history_path_down_what_it_brings_disagrees_with
    Message {
        number: 1574,
        places: &[
            Place { name: "path", kind: Kind::Count, how: How::Plain, list: false },
            Place { name: "other", kind: Kind::Count, how: How::Plain, list: false },
        ],
    },
    // history_path_down_another_sender_is_on_it
    Message {
        number: 1575,
        places: &[
            Place { name: "path", kind: Kind::Count, how: How::Plain, list: false },
            Place { name: "from", kind: Kind::Literal, how: How::Plain, list: false },
        ],
    },
    // history_format_mismatch_channels_at_most_are_received
    Message {
        number: 1576,
        places: &[
            Place { name: "channels", kind: Kind::Count, how: How::Plain, list: false },
            Place { name: "most", kind: Kind::Count, how: How::Plain, list: false },
        ],
    },
    // history_format_mismatch_hz
    Message {
        number: 1577,
        places: &[
            Place { name: "rate", kind: Kind::Count, how: How::Plain, list: false },
        ],
    },
    // history_format_mismatch_channel_of
    Message {
        number: 1578,
        places: &[
            Place { name: "channel", kind: Kind::Count, how: How::Plain, list: false },
            Place { name: "channels", kind: Kind::Count, how: How::Plain, list: false },
        ],
    },
    // history_now_subscribed_to_was
    Message {
        number: 1579,
        places: &[
            Place { name: "source", kind: Kind::Name, how: How::Plain, list: false },
            Place { name: "before", kind: Kind::Name, how: How::Plain, list: false },
        ],
    },
    // history_announcements_are_held_new_ones_are_not
    Message {
        number: 1580,
        places: &[
            Place { name: "most", kind: Kind::Count, how: How::Plain, list: false },
        ],
    },
    // history_not_received
    Message {
        number: 1581,
        places: &[
        ],
    },
    // history_not_switched_on
    Message {
        number: 1582,
        places: &[
        ],
    },
    // history_set_again_with_nothing_changed_s_after
    Message {
        number: 1583,
        places: &[
            Place { name: "seconds", kind: Kind::Count, how: How::Plain, list: false },
        ],
    },
    // history_set_again_with_nothing_changed_s_after_2
    Message {
        number: 1584,
        places: &[
            Place { name: "seconds", kind: Kind::Count, how: How::Plain, list: false },
        ],
    },
    // history_set_again_with_nothing_changed_joined_again
    Message {
        number: 1585,
        places: &[
        ],
    },
    // history_set_again_with_nothing_changed_opened_again
    Message {
        number: 1586,
        places: &[
        ],
    },
    // history_timed_by_ptp_domain
    Message {
        number: 1587,
        places: &[
            Place { name: "domain", kind: Kind::Count, how: How::Plain, list: false },
        ],
    },
    // history_timed_by_its_own_clock
    Message {
        number: 1588,
        places: &[
        ],
    },
    // history_timed_by_its_own_clock_high_latency
    Message {
        number: 1589,
        places: &[
        ],
    },
    // history_timed_by_its_own_clock_a_send
    Message {
        number: 1590,
        places: &[
        ],
    },
    // history_unsupported_format_at_hz_frames_a_packet
    Message {
        number: 1591,
        places: &[
            Place { name: "encoding", kind: Kind::Literal, how: How::Plain, list: false },
            Place { name: "rate", kind: Kind::Count, how: How::Plain, list: false },
            Place { name: "frames", kind: Kind::Count, how: How::Plain, list: false },
        ],
    },
    // history_conflict_another_origin_announces_a_stream_at
    Message {
        number: 1592,
        places: &[
            Place { name: "group", kind: Kind::Literal, how: How::Plain, list: false },
            Place { name: "port", kind: Kind::Count, how: How::Plain, list: false },
        ],
    },
    // history_input_is_picked_and_the_input_device
    Message {
        number: 1593,
        places: &[
            Place { name: "input", kind: Kind::Count, how: How::Plain, list: false },
            Place { name: "inputs", kind: Kind::Count, how: How::Plain, list: false },
        ],
    },
    // history_already_sends_to_s_address_not_sent
    Message {
        number: 1594,
        places: &[
            Place { name: "from", kind: Kind::Literal, how: How::Plain, list: false },
            Place { name: "block", kind: Kind::Name, how: How::Plain, list: false },
        ],
    },
    // history_sends_this_computer_stands_by
    Message {
        number: 1595,
        places: &[
            Place { name: "from", kind: Kind::Literal, how: How::Plain, list: false },
            Place { name: "block", kind: Kind::Name, how: How::Plain, list: false },
        ],
    },
    // history_sends_too_one_of_the_two_gives
    Message {
        number: 1596,
        places: &[
            Place { name: "from", kind: Kind::Literal, how: How::Plain, list: false },
            Place { name: "block", kind: Kind::Name, how: How::Plain, list: false },
        ],
    },
    // history_sends_to_s_address_no_more
    Message {
        number: 1597,
        places: &[
            Place { name: "from", kind: Kind::Literal, how: How::Plain, list: false },
            Place { name: "block", kind: Kind::Name, how: How::Plain, list: false },
        ],
    },
    // history_sends_to_s_address_too_goes_on
    Message {
        number: 1598,
        places: &[
            Place { name: "from", kind: Kind::Literal, how: How::Plain, list: false },
            Place { name: "block", kind: Kind::Name, how: How::Plain, list: false },
        ],
    },
    // history_failed
    Message {
        number: 1599,
        places: &[
        ],
    },
    // history_trying_again_every_s
    Message {
        number: 1600,
        places: &[
            Place { name: "seconds", kind: Kind::Count, how: How::Plain, list: false },
        ],
    },
    // history_listening_whether_somebody_else_sends_to
    Message {
        number: 1601,
        places: &[
            Place { name: "group", kind: Kind::Literal, how: How::Plain, list: false },
        ],
    },
    // history_opening_again_at
    Message {
        number: 1602,
        places: &[
            Place { name: "group", kind: Kind::Literal, how: How::Plain, list: false },
            Place { name: "port", kind: Kind::Count, how: How::Plain, list: false },
        ],
    },
    // history_opening_again_on_the_same_session_and
    Message {
        number: 1603,
        places: &[
        ],
    },
    // history_opening_to
    Message {
        number: 1604,
        places: &[
            Place { name: "group", kind: Kind::Literal, how: How::Plain, list: false },
            Place { name: "port", kind: Kind::Count, how: How::Plain, list: false },
        ],
    },
    // history_sending_to
    Message {
        number: 1605,
        places: &[
            Place { name: "group", kind: Kind::Literal, how: How::Plain, list: false },
            Place { name: "port", kind: Kind::Count, how: How::Plain, list: false },
        ],
    },
    // history_renamed_was
    Message {
        number: 1606,
        places: &[
            Place { name: "name", kind: Kind::Name, how: How::Plain, list: false },
            Place { name: "before", kind: Kind::Name, how: How::Plain, list: false },
        ],
    },
    // history_now_sent_to_was
    Message {
        number: 1607,
        places: &[
            Place { name: "group", kind: Kind::Literal, how: How::Plain, list: false },
            Place { name: "port", kind: Kind::Count, how: How::Plain, list: false },
            Place { name: "was", kind: Kind::Literal, how: How::Plain, list: false },
            Place { name: "was_port", kind: Kind::Count, how: How::Plain, list: false },
        ],
    },
    // history_now_carries_inputs
    Message {
        number: 1608,
        places: &[
            Place { name: "inputs", kind: Kind::Literal, how: How::Plain, list: false },
        ],
    },
    // history_inputs_was
    Message {
        number: 1609,
        places: &[
            Place { name: "inputs", kind: Kind::Literal, how: How::Plain, list: false },
            Place { name: "before", kind: Kind::Literal, how: How::Plain, list: false },
        ],
    },
    // history_send_goes_to_for_the_session_from
    Message {
        number: 1610,
        places: &[
            Place { name: "send", kind: Kind::Name, how: How::Plain, list: false },
            Place { name: "to", kind: Kind::Literal, how: How::Plain, list: false },
            Place { name: "session", kind: Kind::Literal, how: How::Plain, list: false },
        ],
    },
    // history_send_to_ended
    Message {
        number: 1611,
        places: &[
            Place { name: "send", kind: Kind::Name, how: How::Plain, list: false },
            Place { name: "to", kind: Kind::Literal, how: How::Plain, list: false },
        ],
    },
    // history_the_session_from_is_no_longer_open
    Message {
        number: 1612,
        places: &[
            Place { name: "session", kind: Kind::Literal, how: How::Plain, list: false },
        ],
    },
    // history_the_session_from_set_its_keep_alive
    Message {
        number: 1613,
        places: &[
            Place { name: "session", kind: Kind::Literal, how: How::Plain, list: false },
            Place { name: "time", kind: Kind::Count, how: How::Plain, list: false },
            Place { name: "most", kind: Kind::Count, how: How::Plain, list: false },
        ],
    },
    // history_the_session_from_turned_its_keep_alive
    Message {
        number: 1614,
        places: &[
            Place { name: "session", kind: Kind::Literal, how: How::Plain, list: false },
        ],
    },
    // history_send_in_the_patch_file_goes_to
    Message {
        number: 1615,
        places: &[
            Place { name: "send", kind: Kind::Name, how: How::Plain, list: false },
            Place { name: "group", kind: Kind::Literal, how: How::Plain, list: false },
            Place { name: "port", kind: Kind::Count, how: How::Plain, list: false },
        ],
    },
    // history_send_switched_off_it_would_now_send
    Message {
        number: 1616,
        places: &[
            Place { name: "send", kind: Kind::Name, how: How::Plain, list: false },
        ],
    },
    // history_send_switched_off_with_no_virtual_card
    Message {
        number: 1617,
        places: &[
            Place { name: "send", kind: Kind::Name, how: How::Plain, list: false },
        ],
    },
    // history_send_takes_input_which_is_back
    Message {
        number: 1618,
        places: &[
            Place { name: "send", kind: Kind::Name, how: How::Plain, list: false },
            Place { name: "input", kind: Kind::Count, how: How::Plain, list: false },
        ],
    },
    // history_send_takes_input_which_is_kept_in
    Message {
        number: 1619,
        places: &[
            Place { name: "send", kind: Kind::Name, how: How::Plain, list: false },
            Place { name: "input", kind: Kind::Count, how: How::Plain, list: false },
        ],
    },
    // history_channel_on_output_is_back
    Message {
        number: 1620,
        places: &[
            Place { name: "source", kind: Kind::Name, how: How::Plain, list: false },
            Place { name: "channel", kind: Kind::Count, how: How::Plain, list: false },
            Place { name: "output", kind: Kind::Count, how: How::Plain, list: false },
        ],
    },
    // history_channel_on_output_is_kept_in_the
    Message {
        number: 1621,
        places: &[
            Place { name: "source", kind: Kind::Name, how: How::Plain, list: false },
            Place { name: "channel", kind: Kind::Count, how: How::Plain, list: false },
            Place { name: "output", kind: Kind::Count, how: How::Plain, list: false },
        ],
    },
    // history_made_the_default_send_of_inputs_to
    Message {
        number: 1622,
        places: &[
            Place { name: "send", kind: Kind::Name, how: How::Plain, list: false },
            Place { name: "inputs", kind: Kind::Literal, how: How::Plain, list: false },
            Place { name: "group", kind: Kind::Literal, how: How::Plain, list: false },
            Place { name: "port", kind: Kind::Count, how: How::Plain, list: false },
        ],
    },
    // history_dropout_without_audio_from
    Message {
        number: 1623,
        places: &[
            Place { name: "length", kind: Kind::Duration, how: How::Len, list: false },
            Place { name: "since", kind: Kind::Literal, how: How::Plain, list: false },
        ],
    },
    // history_1_packet_received_packets_received
    Message {
        number: 1624,
        places: &[
            Place { name: "packets", kind: Kind::Count, how: How::Plain, list: false },
        ],
    },
    // history_lost_late_reordered
    Message {
        number: 1625,
        places: &[
            Place { name: "lost", kind: Kind::Count, how: How::Plain, list: false },
            Place { name: "late", kind: Kind::Count, how: How::Plain, list: false },
            Place { name: "reordered", kind: Kind::Count, how: How::Plain, list: false },
        ],
    },
    // history_1_resync_resyncs
    Message {
        number: 1626,
        places: &[
            Place { name: "resyncs", kind: Kind::Count, how: How::Plain, list: false },
        ],
    },
    // history_no_dropouts
    Message {
        number: 1627,
        places: &[
        ],
    },
    // history_1_dropout_dropouts
    Message {
        number: 1628,
        places: &[
            Place { name: "dropouts", kind: Kind::Count, how: How::Plain, list: false },
        ],
    },
    // history_without_audio_in_all
    Message {
        number: 1629,
        places: &[
            Place { name: "length", kind: Kind::Duration, how: How::Len, list: false },
        ],
    },
    // history_the_last_not_said_before_the_latest
    Message {
        number: 1630,
        places: &[
            Place { name: "length", kind: Kind::Duration, how: How::Len, list: false },
            Place { name: "dropouts", kind: Kind::Count, how: How::Plain, list: false },
            Place { name: "since", kind: Kind::Literal, how: How::Plain, list: false },
        ],
    },
    // history_1_packet_not_received_the_sender_may
    Message {
        number: 1631,
        places: &[
            Place { name: "packets", kind: Kind::Count, how: How::Plain, list: false },
        ],
    },
    // history_1_packet_lost_packets_lost
    Message {
        number: 1632,
        places: &[
            Place { name: "packets", kind: Kind::Count, how: How::Plain, list: false },
        ],
    },
    // history_1_packet_lost_by_then_packets_lost
    Message {
        number: 1633,
        places: &[
            Place { name: "packets", kind: Kind::Count, how: How::Plain, list: false },
        ],
    },
    // history_too_late_to_play
    Message {
        number: 1634,
        places: &[
            Place { name: "packets", kind: Kind::Count, how: How::Plain, list: false },
        ],
    },
    // history_the_sender_restarted_its_packet_numbers_jumped
    Message {
        number: 1635,
        places: &[
        ],
    },
    // history_the_sender_restarted
    Message {
        number: 1636,
        places: &[
        ],
    },
    // history_until_it_stopped_receiving
    Message {
        number: 1637,
        places: &[
        ],
    },
    // history_and_the_playout_resynced
    Message {
        number: 1638,
        places: &[
        ],
    },
    // history_while_its_packets_arrived
    Message {
        number: 1639,
        places: &[
        ],
    },
    // history_1_more_dropout_since_the_last_such
    Message {
        number: 1640,
        places: &[
            Place { name: "dropouts", kind: Kind::Count, how: How::Plain, list: false },
        ],
    },
    // history_the_latest_from
    Message {
        number: 1641,
        places: &[
            Place { name: "since", kind: Kind::Literal, how: How::Plain, list: false },
        ],
    },
    // history_stopped_receiving_after_s
    Message {
        number: 1642,
        places: &[
            Place { name: "seconds", kind: Kind::Count, how: How::Plain, list: false },
        ],
    },
    // history_once_more_since_the_last_such_line
    Message {
        number: 1643,
        places: &[
        ],
    },
    // history_more_times_since_the_last_such_line
    Message {
        number: 1644,
        places: &[
            Place { name: "times", kind: Kind::Count, how: How::Plain, list: false },
        ],
    },
    // history_it_stopped_receiving_once_more_not_said
    Message {
        number: 1645,
        places: &[
        ],
    },
    // history_it_stopped_receiving_more_times_not_said
    Message {
        number: 1646,
        places: &[
            Place { name: "times", kind: Kind::Count, how: How::Plain, list: false },
        ],
    },
    // history_removed_since_the_engine_started
    Message {
        number: 1647,
        places: &[
        ],
    },
    // history_the_engine_is_stopping_since_it_started
    Message {
        number: 1648,
        places: &[
        ],
    },
    // history_nothing_of_it_is_played_though_its
    Message {
        number: 1649,
        places: &[
        ],
    },
    // history_nothing_of_it_is_played_though_its_2
    Message {
        number: 1650,
        places: &[
        ],
    },
    // history_nothing_of_streams_is_played_though_their
    Message {
        number: 1651,
        places: &[
            Place { name: "streams", kind: Kind::Count, how: How::Plain, list: false },
            Place { name: "names", kind: Kind::Name, how: How::Plain, list: false },
        ],
    },
    // history_nothing_of_more_streams_is_played_though
    Message {
        number: 1652,
        places: &[
            Place { name: "streams", kind: Kind::Count, how: How::Plain, list: false },
            Place { name: "names", kind: Kind::Name, how: How::Plain, list: false },
        ],
    },
    // history_all_streams_are_played_again_after
    Message {
        number: 1653,
        places: &[
            Place { name: "streams", kind: Kind::Count, how: How::Plain, list: false },
            Place { name: "length", kind: Kind::Duration, how: How::Len, list: false },
            Place { name: "names", kind: Kind::Name, how: How::Plain, list: false },
        ],
    },
    // history_all_streams_are_played_again_or_received
    Message {
        number: 1654,
        places: &[
            Place { name: "streams", kind: Kind::Count, how: How::Plain, list: false },
            Place { name: "length", kind: Kind::Duration, how: How::Len, list: false },
            Place { name: "names", kind: Kind::Name, how: How::Plain, list: false },
        ],
    },
    // history_the_last_of_streams_is_played_again
    Message {
        number: 1655,
        places: &[
            Place { name: "streams", kind: Kind::Count, how: How::Plain, list: false },
            Place { name: "length", kind: Kind::Duration, how: How::Len, list: false },
            Place { name: "names", kind: Kind::Name, how: How::Plain, list: false },
        ],
    },
    // history_the_last_of_streams_is_played_again_2
    Message {
        number: 1656,
        places: &[
            Place { name: "streams", kind: Kind::Count, how: How::Plain, list: false },
            Place { name: "length", kind: Kind::Duration, how: How::Len, list: false },
            Place { name: "names", kind: Kind::Name, how: How::Plain, list: false },
        ],
    },
    // history_the_last_of_streams_are_played_again
    Message {
        number: 1657,
        places: &[
            Place { name: "left", kind: Kind::Count, how: How::Plain, list: false },
            Place { name: "streams", kind: Kind::Count, how: How::Plain, list: false },
            Place { name: "length", kind: Kind::Duration, how: How::Len, list: false },
            Place { name: "names", kind: Kind::Name, how: How::Plain, list: false },
        ],
    },
    // history_the_last_of_streams_are_played_again_2
    Message {
        number: 1658,
        places: &[
            Place { name: "left", kind: Kind::Count, how: How::Plain, list: false },
            Place { name: "streams", kind: Kind::Count, how: How::Plain, list: false },
            Place { name: "length", kind: Kind::Duration, how: How::Len, list: false },
            Place { name: "names", kind: Kind::Name, how: How::Plain, list: false },
        ],
    },
    // history_1_of_streams_is_played_again_are
    Message {
        number: 1659,
        places: &[
            Place { name: "back", kind: Kind::Count, how: How::Plain, list: false },
            Place { name: "streams", kind: Kind::Count, how: How::Plain, list: false },
            Place { name: "left", kind: Kind::Count, how: How::Plain, list: false },
            Place { name: "names", kind: Kind::Name, how: How::Plain, list: false },
        ],
    },
    // history_1_of_streams_is_played_again_or
    Message {
        number: 1660,
        places: &[
            Place { name: "back", kind: Kind::Count, how: How::Plain, list: false },
            Place { name: "streams", kind: Kind::Count, how: How::Plain, list: false },
            Place { name: "left", kind: Kind::Count, how: How::Plain, list: false },
            Place { name: "names", kind: Kind::Name, how: How::Plain, list: false },
        ],
    },
    // history_1_of_streams_is_played_again_1
    Message {
        number: 1661,
        places: &[
            Place { name: "back", kind: Kind::Count, how: How::Plain, list: false },
            Place { name: "streams", kind: Kind::Count, how: How::Plain, list: false },
            Place { name: "names", kind: Kind::Name, how: How::Plain, list: false },
        ],
    },
    // history_1_of_streams_is_played_again_or_2
    Message {
        number: 1662,
        places: &[
            Place { name: "back", kind: Kind::Count, how: How::Plain, list: false },
            Place { name: "streams", kind: Kind::Count, how: How::Plain, list: false },
            Place { name: "names", kind: Kind::Name, how: How::Plain, list: false },
        ],
    },
    // history_output_channel_was_channel
    Message {
        number: 1663,
        places: &[
            Place { name: "output", kind: Kind::Count, how: How::Plain, list: false },
            Place { name: "name", kind: Kind::Name, how: How::Plain, list: false },
            Place { name: "source", kind: Kind::Name, how: How::Plain, list: false },
            Place { name: "channel", kind: Kind::Count, how: How::Plain, list: false },
            Place { name: "was", kind: Kind::Name, how: How::Plain, list: false },
            Place { name: "before", kind: Kind::Count, how: How::Plain, list: false },
        ],
    },
    // history_output_channel_was_nothing
    Message {
        number: 1664,
        places: &[
            Place { name: "output", kind: Kind::Count, how: How::Plain, list: false },
            Place { name: "name", kind: Kind::Name, how: How::Plain, list: false },
            Place { name: "source", kind: Kind::Name, how: How::Plain, list: false },
            Place { name: "channel", kind: Kind::Count, how: How::Plain, list: false },
        ],
    },
    // history_output_nothing_was_channel
    Message {
        number: 1665,
        places: &[
            Place { name: "output", kind: Kind::Count, how: How::Plain, list: false },
            Place { name: "name", kind: Kind::Name, how: How::Plain, list: false },
            Place { name: "was", kind: Kind::Name, how: How::Plain, list: false },
            Place { name: "before", kind: Kind::Count, how: How::Plain, list: false },
        ],
    },
    // history_took_1_route_took_routes
    Message {
        number: 1666,
        places: &[
            Place { name: "routes", kind: Kind::Count, how: How::Plain, list: false },
        ],
    },
    // history_took_1_route_undo_took_routes_undo
    Message {
        number: 1667,
        places: &[
            Place { name: "routes", kind: Kind::Count, how: How::Plain, list: false },
        ],
    },
    // history_took_1_route_nmos_channel_map_took
    Message {
        number: 1668,
        places: &[
            Place { name: "routes", kind: Kind::Count, how: How::Plain, list: false },
        ],
    },
    // history_took_1_route_took_routes_2
    Message {
        number: 1669,
        places: &[
            Place { name: "routes", kind: Kind::Count, how: How::Plain, list: false },
            Place { name: "set", kind: Kind::Name, how: How::Plain, list: false },
        ],
    },
    // history_set_saved
    Message {
        number: 1670,
        places: &[
            Place { name: "set", kind: Kind::Name, how: How::Plain, list: false },
        ],
    },
    // history_set_deleted
    Message {
        number: 1671,
        places: &[
            Place { name: "set", kind: Kind::Name, how: How::Plain, list: false },
        ],
    },
    // history_saved
    Message {
        number: 1672,
        places: &[
        ],
    },
    // history_kept_in_memory_only_read_only
    Message {
        number: 1673,
        places: &[
        ],
    },
    // history_nothing_is_changed
    Message {
        number: 1674,
        places: &[
        ],
    },
    // history_and_the_patch_is_saved_again
    Message {
        number: 1675,
        places: &[
        ],
    },
    // history_running_on_patch_toml_previous_in_its
    Message {
        number: 1676,
        places: &[
        ],
    },
    // history_nothing_is_written_in_this_mode_so
    Message {
        number: 1677,
        places: &[
        ],
    },
    // history_the_damaged_file_is_kept_as
    Message {
        number: 1678,
        places: &[
            Place { name: "file", kind: Kind::Literal, how: How::Plain, list: false },
        ],
    },
    // history_there_was_no_file_to_set_aside
    Message {
        number: 1679,
        places: &[
        ],
    },
    // history_but_the_patch_could_not_be_saved
    Message {
        number: 1680,
        places: &[
        ],
    },
    // history_so_the_next_start_reads_patch_toml
    Message {
        number: 1681,
        places: &[
        ],
    },
    // history_the_damaged_file_could_not_be_set
    Message {
        number: 1682,
        places: &[
        ],
    },
    // history_so_it_is_left_alone_and_changes
    Message {
        number: 1683,
        places: &[
        ],
    },
    // history_the_patch_file_could_not_be_read
    Message {
        number: 1684,
        places: &[
        ],
    },
    // history_starting_with_an_empty_patch_that_takes
    Message {
        number: 1685,
        places: &[
        ],
    },
    // history_the_bad_file_is_kept_as
    Message {
        number: 1686,
        places: &[
            Place { name: "file", kind: Kind::Literal, how: How::Plain, list: false },
        ],
    },
    // history_the_bad_file_is_kept_as_and
    Message {
        number: 1687,
        places: &[
            Place { name: "file", kind: Kind::Literal, how: How::Plain, list: false },
            Place { name: "other", kind: Kind::Literal, how: How::Plain, list: false },
        ],
    },
    // history_starting_with_an_empty_patch_and_leaving
    Message {
        number: 1688,
        places: &[
        ],
    },
    // history_changes_are_refused
    Message {
        number: 1689,
        places: &[
        ],
    },
    // history_nothing_is_written_in_this_mode_changes
    Message {
        number: 1690,
        places: &[
        ],
    },
    // history_the_patch_file_was_changed_since_anyway
    Message {
        number: 1691,
        places: &[
        ],
    },
    // history_it_is_read_as_it_is_and
    Message {
        number: 1692,
        places: &[
        ],
    },
    // history_the_patch_file_is_version_read_as
    Message {
        number: 1693,
        places: &[
            Place { name: "version", kind: Kind::Count, how: How::Plain, list: false },
            Place { name: "now", kind: Kind::Count, how: How::Plain, list: false },
        ],
    },
    // history_the_patch_file_is_version_read_as_2
    Message {
        number: 1694,
        places: &[
            Place { name: "version", kind: Kind::Count, how: How::Plain, list: false },
            Place { name: "now", kind: Kind::Count, how: How::Plain, list: false },
        ],
    },
    // history_something_already_exists_at_patch_toml_v
    Message {
        number: 1695,
        places: &[
            Place { name: "version", kind: Kind::Count, how: How::Plain, list: false },
        ],
    },
    // history_and_with_the_first_save_the_version
    Message {
        number: 1696,
        places: &[
            Place { name: "version", kind: Kind::Count, how: How::Plain, list: false },
        ],
    },
    // history_the_patch_file_is_version_now_which
    Message {
        number: 1697,
        places: &[
            Place { name: "version", kind: Kind::Count, how: How::Plain, list: false },
        ],
    },
    // history_the_file_as_it_was_is_kept
    Message {
        number: 1698,
        places: &[
            Place { name: "file", kind: Kind::Literal, how: How::Plain, list: false },
            Place { name: "copy", kind: Kind::Literal, how: How::Plain, list: false },
        ],
    },
    // history_the_file_as_it_was_is_not
    Message {
        number: 1699,
        places: &[
            Place { name: "files", kind: Kind::Count, how: How::Plain, list: false },
        ],
    },
    // history_the_sends_switched_off_below_are_still
    Message {
        number: 1700,
        places: &[
        ],
    },
    // history_the_default_send_could_not_be_saved
    Message {
        number: 1701,
        places: &[
        ],
    },
    // history_it_is_made_at_the_next_start
    Message {
        number: 1702,
        places: &[
        ],
    },
    // history_the_default_send_could_not_be_made
    Message {
        number: 1703,
        places: &[
        ],
    },
    // history_the_new_patch_could_not_be_saved
    Message {
        number: 1704,
        places: &[
        ],
    },
    // history_the_engine_is_now_named_was_saved
    Message {
        number: 1705,
        places: &[
            Place { name: "name", kind: Kind::Name, how: How::Plain, list: false },
            Place { name: "before", kind: Kind::Name, how: How::Plain, list: false },
        ],
    },
    // history_the_engines_location_is_now_was_none
    Message {
        number: 1706,
        places: &[
            Place { name: "location", kind: Kind::Name, how: How::Plain, list: false },
        ],
    },
    // history_the_engines_location_is_now_was_saved
    Message {
        number: 1707,
        places: &[
            Place { name: "location", kind: Kind::Name, how: How::Plain, list: false },
            Place { name: "before", kind: Kind::Name, how: How::Plain, list: false },
        ],
    },
    // history_the_engines_location_was_cleared_was_saved
    Message {
        number: 1708,
        places: &[
            Place { name: "before", kind: Kind::Name, how: How::Plain, list: false },
        ],
    },
    // history_the_streams_objects_label_is_now
    Message {
        number: 1709,
        places: &[
            Place { name: "label", kind: Kind::Name, how: How::Plain, list: false },
        ],
    },
    // history_the_device_objects_label_is_now
    Message {
        number: 1710,
        places: &[
            Place { name: "label", kind: Kind::Name, how: How::Plain, list: false },
        ],
    },
    // history_the_engine_objects_label_is_now
    Message {
        number: 1711,
        places: &[
            Place { name: "label", kind: Kind::Name, how: How::Plain, list: false },
        ],
    },
    // history_the_sound_device_is_now_as_the
    Message {
        number: 1712,
        places: &[
            Place { name: "device", kind: Kind::Name, how: How::Plain, list: false },
        ],
    },
    // history_the_sound_input_device_is_now_as
    Message {
        number: 1713,
        places: &[
            Place { name: "device", kind: Kind::Name, how: How::Plain, list: false },
        ],
    },
    // history_the_sound_device_has_outputs_saved
    Message {
        number: 1714,
        places: &[
            Place { name: "outputs", kind: Kind::Count, how: How::Plain, list: false },
        ],
    },
    // history_the_sound_input_device_has_inputs_saved
    Message {
        number: 1715,
        places: &[
            Place { name: "inputs", kind: Kind::Count, how: How::Plain, list: false },
        ],
    },
    // history_the_sound_card_is_now_the_systems
    Message {
        number: 1716,
        places: &[
            Place { name: "outputs", kind: Kind::Count, how: How::Plain, list: false },
            Place { name: "inputs", kind: Kind::Count, how: How::Plain, list: false },
        ],
    },
    // history_the_sound_card_is_now_a_null
    Message {
        number: 1717,
        places: &[
            Place { name: "outputs", kind: Kind::Count, how: How::Plain, list: false },
            Place { name: "inputs", kind: Kind::Count, how: How::Plain, list: false },
        ],
    },
    // history_the_sound_card_is_used_up_to
    Message {
        number: 1718,
        places: &[
            Place { name: "output", kind: Kind::Count, how: How::Plain, list: false },
        ],
    },
    // history_another_device_of_that_name_is_here
    Message {
        number: 1719,
        places: &[
            Place { name: "device", kind: Kind::Name, how: How::Plain, list: false },
        ],
    },
    // history_the_sound_output_is_not_offered_no
    Message {
        number: 1720,
        places: &[
            Place { name: "device", kind: Kind::Name, how: How::Plain, list: false },
            Place { name: "most", kind: Kind::Count, how: How::Plain, list: false },
            Place { name: "channels", kind: Kind::Count, how: How::Plain, list: false },
        ],
    },
    // history_output_added_saved
    Message {
        number: 1721,
        places: &[
            Place { name: "output", kind: Kind::Count, how: How::Plain, list: false },
            Place { name: "name", kind: Kind::Name, how: How::Plain, list: false },
        ],
    },
    // history_input_added_saved
    Message {
        number: 1722,
        places: &[
            Place { name: "input", kind: Kind::Count, how: How::Plain, list: false },
            Place { name: "name", kind: Kind::Name, how: How::Plain, list: false },
        ],
    },
    // history_output_is_now_named_was_saved
    Message {
        number: 1723,
        places: &[
            Place { name: "output", kind: Kind::Count, how: How::Plain, list: false },
            Place { name: "name", kind: Kind::Name, how: How::Plain, list: false },
            Place { name: "before", kind: Kind::Name, how: How::Plain, list: false },
        ],
    },
    // history_input_is_now_named_was_saved
    Message {
        number: 1724,
        places: &[
            Place { name: "input", kind: Kind::Count, how: How::Plain, list: false },
            Place { name: "name", kind: Kind::Name, how: How::Plain, list: false },
            Place { name: "before", kind: Kind::Name, how: How::Plain, list: false },
        ],
    },
    // history_output_removed_saved
    Message {
        number: 1725,
        places: &[
            Place { name: "output", kind: Kind::Count, how: How::Plain, list: false },
        ],
    },
    // history_input_removed_saved
    Message {
        number: 1726,
        places: &[
            Place { name: "input", kind: Kind::Count, how: How::Plain, list: false },
        ],
    },
    // history_the_place_of_device_is_to_be
    Message {
        number: 1727,
        places: &[
            Place { name: "computer", kind: Kind::Name, how: How::Plain, list: false },
            Place { name: "device", kind: Kind::Literal, how: How::Plain, list: false },
        ],
    },
    // history_the_place_is_not_taken
    Message {
        number: 1728,
        places: &[
        ],
    },
    // history_the_place_is_not_taken_that_computer
    Message {
        number: 1729,
        places: &[
            Place { name: "address", kind: Kind::Literal, how: How::Plain, list: false },
        ],
    },
    // history_it_could_not_be_saved
    Message {
        number: 1730,
        places: &[
        ],
    },
    // history_ptp_step_held_accepted_by_ms_domain
    Message {
        number: 1731,
        places: &[
            Place { name: "by", kind: Kind::Decimal, how: How::D1, list: false },
            Place { name: "domain", kind: Kind::Count, how: How::Plain, list: false },
        ],
    },
    // history_trusted_ptp_leaders_off_the_best_clock
    Message {
        number: 1732,
        places: &[
        ],
    },
    // history_trusted_ptp_leaders_only_may_lead_and
    Message {
        number: 1733,
        places: &[
            Place { name: "clocks", kind: Kind::Literal, how: How::Plain, list: false },
        ],
    },
    // history_trusted_ptp_leaders_on_with_no_clock
    Message {
        number: 1734,
        places: &[
        ],
    },
    // history_from
    Message {
        number: 1735,
        places: &[
            Place { name: "file", kind: Kind::Literal, how: How::Plain, list: false },
        ],
    },
    // history_ravenna_sessions_are_not_looked_for
    Message {
        number: 1736,
        places: &[
        ],
    },
    // history_ravenna_sessions_found_the_most_this_engine
    Message {
        number: 1737,
        places: &[
            Place { name: "sessions", kind: Kind::Count, how: How::Plain, list: false },
        ],
    },
    // history_ravenna_sessions_found_fewer_than_the_this
    Message {
        number: 1738,
        places: &[
            Place { name: "sessions", kind: Kind::Count, how: How::Plain, list: false },
            Place { name: "most", kind: Kind::Count, how: How::Plain, list: false },
        ],
    },
    // history_discovery_could_not_start
    Message {
        number: 1739,
        places: &[
        ],
    },
    // history_virtual_card_made_again_outputs
    Message {
        number: 1740,
        places: &[
            Place { name: "outputs", kind: Kind::Count, how: How::Plain, list: false },
        ],
    },
    // history_virtual_card_made_again_with_outputs
    Message {
        number: 1741,
        places: &[
            Place { name: "outputs", kind: Kind::Count, how: How::Plain, list: false },
        ],
    },
    // history_virtual_card_made_again_inputs
    Message {
        number: 1742,
        places: &[
            Place { name: "inputs", kind: Kind::Count, how: How::Plain, list: false },
        ],
    },
    // history_virtual_card_opened_inputs
    Message {
        number: 1743,
        places: &[
            Place { name: "inputs", kind: Kind::Count, how: How::Plain, list: false },
        ],
    },
    // history_virtual_card_opened_again_inputs
    Message {
        number: 1744,
        places: &[
            Place { name: "inputs", kind: Kind::Count, how: How::Plain, list: false },
        ],
    },
    // history_output_device_lost
    Message {
        number: 1745,
        places: &[
        ],
    },
    // history_input_device_lost
    Message {
        number: 1746,
        places: &[
        ],
    },
    // history_output_device_opened_outputs
    Message {
        number: 1747,
        places: &[
            Place { name: "outputs", kind: Kind::Count, how: How::Plain, list: false },
        ],
    },
    // history_output_device_opened_again_outputs
    Message {
        number: 1748,
        places: &[
            Place { name: "outputs", kind: Kind::Count, how: How::Plain, list: false },
        ],
    },
    // history_output_device_opened
    Message {
        number: 1749,
        places: &[
        ],
    },
    // history_output_device_opened_again
    Message {
        number: 1750,
        places: &[
        ],
    },
    // history_input_device_opened_inputs
    Message {
        number: 1751,
        places: &[
            Place { name: "inputs", kind: Kind::Count, how: How::Plain, list: false },
        ],
    },
    // history_input_device_opened_again_inputs
    Message {
        number: 1752,
        places: &[
            Place { name: "inputs", kind: Kind::Count, how: How::Plain, list: false },
        ],
    },
    // history_the_outputs_could_not_be_saved
    Message {
        number: 1753,
        places: &[
        ],
    },
    // history_the_inputs_could_not_be_saved
    Message {
        number: 1754,
        places: &[
        ],
    },
    // history_the_engine_recovered_from_a_fault
    Message {
        number: 1755,
        places: &[
        ],
    },
    // history_the_engine_recovered_from_a_fault_while
    Message {
        number: 1756,
        places: &[
        ],
    },
    // history_while_closing_the_send_it_was_withdrawn
    Message {
        number: 1757,
        places: &[
        ],
    },
    // history_while_closing_the_send_and_again_withdrawing
    Message {
        number: 1758,
        places: &[
        ],
    },
    // history_sends_timed_by_ptp_wait_for_it
    Message {
        number: 1759,
        places: &[
        ],
    },
    // history_and_are_joined_by_this_computer
    Message {
        number: 1760,
        places: &[
            Place { name: "home", kind: Kind::Name, how: How::Plain, list: false },
            Place { name: "other", kind: Kind::Name, how: How::Plain, list: false },
        ],
    },
    // history_and_are_no_longer_joined
    Message {
        number: 1761,
        places: &[
            Place { name: "home", kind: Kind::Name, how: How::Plain, list: false },
            Place { name: "other", kind: Kind::Name, how: How::Plain, list: false },
        ],
    },
    // history_dante_output_blocks_are_carried_by
    Message {
        number: 1762,
        places: &[
            Place { name: "computer", kind: Kind::Name, how: How::Plain, list: false },
        ],
    },
    // history_a_document_from_another_computer
    Message {
        number: 1763,
        places: &[
        ],
    },
    // history_a_document_from
    Message {
        number: 1764,
        places: &[
            Place { name: "computer", kind: Kind::Name, how: How::Plain, list: false },
        ],
    },
    // history_a_document_from_from
    Message {
        number: 1765,
        places: &[
            Place { name: "computer", kind: Kind::Name, how: How::Plain, list: false },
            Place { name: "address", kind: Kind::Literal, how: How::Plain, list: false },
        ],
    },
    // history_is_for_another_unit
    Message {
        number: 1766,
        places: &[
            Place { name: "block", kind: Kind::Name, how: How::Plain, list: false },
        ],
    },
    // history_was_changed_on_both_computers
    Message {
        number: 1767,
        places: &[
            Place { name: "block", kind: Kind::Name, how: How::Plain, list: false },
        ],
    },
    // history_added
    Message {
        number: 1768,
        places: &[
            Place { name: "block", kind: Kind::Name, how: How::Plain, list: false },
        ],
    },
    // history_added_channels_silent_until_something_is_routed
    Message {
        number: 1769,
        places: &[
            Place { name: "block", kind: Kind::Name, how: How::Plain, list: false },
            Place { name: "channels", kind: Kind::Count, how: How::Plain, list: false },
        ],
    },
    // history_added_channel_silent_until_something_is_routed
    Message {
        number: 1770,
        places: &[
            Place { name: "block", kind: Kind::Name, how: How::Plain, list: false },
            Place { name: "channels", kind: Kind::Count, how: How::Plain, list: false },
        ],
    },
    // history_delay_to_dante_ms
    Message {
        number: 1771,
        places: &[
            Place { name: "block", kind: Kind::Name, how: How::Plain, list: false },
            Place { name: "delay", kind: Kind::Count, how: How::Plain, list: false },
        ],
    },
    // history_renamed
    Message {
        number: 1772,
        places: &[
            Place { name: "before", kind: Kind::Name, how: How::Plain, list: false },
            Place { name: "block", kind: Kind::Name, how: How::Plain, list: false },
        ],
    },
    // history_channel_no_label
    Message {
        number: 1773,
        places: &[
            Place { name: "block", kind: Kind::Name, how: How::Plain, list: false },
            Place { name: "channel", kind: Kind::Count, how: How::Plain, list: false },
        ],
    },
    // history_channel_labelled
    Message {
        number: 1774,
        places: &[
            Place { name: "block", kind: Kind::Name, how: How::Plain, list: false },
            Place { name: "channel", kind: Kind::Count, how: How::Plain, list: false },
            Place { name: "label", kind: Kind::Name, how: How::Plain, list: false },
        ],
    },
    // history_channel_channel
    Message {
        number: 1775,
        places: &[
            Place { name: "block", kind: Kind::Name, how: How::Plain, list: false },
            Place { name: "channel", kind: Kind::Count, how: How::Plain, list: false },
            Place { name: "source", kind: Kind::Name, how: How::Plain, list: false },
            Place { name: "its", kind: Kind::Count, how: How::Plain, list: false },
        ],
    },
    // history_channel_nothing
    Message {
        number: 1776,
        places: &[
            Place { name: "block", kind: Kind::Name, how: How::Plain, list: false },
            Place { name: "channel", kind: Kind::Count, how: How::Plain, list: false },
        ],
    },
    // history_its_home_is
    Message {
        number: 1777,
        places: &[
            Place { name: "block", kind: Kind::Name, how: How::Plain, list: false },
            Place { name: "home", kind: Kind::Name, how: How::Plain, list: false },
        ],
    },
    // history_channel_is_the_one_at_now_was
    Message {
        number: 1778,
        places: &[
            Place { name: "block", kind: Kind::Name, how: How::Plain, list: false },
            Place { name: "channel", kind: Kind::Count, how: How::Plain, list: false },
            Place { name: "source", kind: Kind::Name, how: How::Plain, list: false },
            Place { name: "address", kind: Kind::Literal, how: How::Plain, list: false },
            Place { name: "was", kind: Kind::Literal, how: How::Plain, list: false },
        ],
    },
    // history_set_up_in_dante_controller_as_a
    Message {
        number: 1779,
        places: &[
            Place { name: "block", kind: Kind::Name, how: How::Plain, list: false },
        ],
    },
    // history_to_be_set_up_in_dante_controller
    Message {
        number: 1780,
        places: &[
            Place { name: "block", kind: Kind::Name, how: How::Plain, list: false },
        ],
    },
    // history_more_changes
    Message {
        number: 1781,
        places: &[
            Place { name: "changes", kind: Kind::Count, how: How::Plain, list: false },
        ],
    },
    // history_two_devices_are_named_this_is_the
    Message {
        number: 1782,
        places: &[
            Place { name: "source", kind: Kind::Name, how: How::Plain, list: false },
            Place { name: "address", kind: Kind::Literal, how: How::Plain, list: false },
        ],
    },
    // history_the_chain_of_the_dante_output_blocks
    Message {
        number: 1783,
        places: &[
            Place { name: "computers", kind: Kind::Name, how: How::Plain, list: true },
        ],
    },
    // history_the_chain_of_the_dante_output_blocks_2
    Message {
        number: 1784,
        places: &[
            Place { name: "computers", kind: Kind::Name, how: How::Plain, list: true },
            Place { name: "more", kind: Kind::Count, how: How::Plain, list: false },
        ],
    },
    // history_the_order_of_the_dante_output_blocks
    Message {
        number: 1785,
        places: &[
            Place { name: "blocks", kind: Kind::Name, how: How::Plain, list: true },
        ],
    },
    // history_the_order_of_the_dante_output_blocks_2
    Message {
        number: 1786,
        places: &[
            Place { name: "blocks", kind: Kind::Name, how: How::Plain, list: true },
            Place { name: "more", kind: Kind::Count, how: How::Plain, list: false },
        ],
    },
    // history_takes_over
    Message {
        number: 1787,
        places: &[
            Place { name: "computer", kind: Kind::Name, how: How::Plain, list: false },
            Place { name: "blocks", kind: Kind::Name, how: How::Plain, list: true },
        ],
    },
    // history_takes_over_and_more
    Message {
        number: 1788,
        places: &[
            Place { name: "computer", kind: Kind::Name, how: How::Plain, list: false },
            Place { name: "blocks", kind: Kind::Name, how: How::Plain, list: true },
            Place { name: "more", kind: Kind::Count, how: How::Plain, list: false },
        ],
    },
    // history_takes_over_it_was_the_home_of
    Message {
        number: 1789,
        places: &[
            Place { name: "computer", kind: Kind::Name, how: How::Plain, list: false },
        ],
    },
    // history_takes_the_place_of_one_below_it
    Message {
        number: 1790,
        places: &[
            Place { name: "block", kind: Kind::Name, how: How::Plain, list: false },
        ],
    },
    // history_the_dante_output_blocks_are_rebalanced_each
    Message {
        number: 1791,
        places: &[
        ],
    },
    // history_renamed_was_2
    Message {
        number: 1792,
        places: &[
            Place { name: "name", kind: Kind::Name, how: How::Plain, list: false },
        ],
    },
    // history_another_unit_answers_to_check_its_subscription
    Message {
        number: 1793,
        places: &[
            Place { name: "name", kind: Kind::Name, how: How::Plain, list: false },
        ],
    },
    // history_not_here
    Message {
        number: 1794,
        places: &[
            Place { name: "name", kind: Kind::Name, how: How::Plain, list: false },
        ],
    },
    // history_by_name_only_check
    Message {
        number: 1795,
        places: &[
        ],
    },
    // history_opened_late
    Message {
        number: 1796,
        places: &[
        ],
    },
    // history_removed
    Message {
        number: 1797,
        places: &[
            Place { name: "block", kind: Kind::Name, how: How::Plain, list: false },
        ],
    },
    // alert_its_packets_come_too_late_for_a
    Message {
        number: 1798,
        places: &[
            Place { name: "delay", kind: Kind::Count, how: How::Plain, list: false },
        ],
    },
    // alert_its_packets_come_too_late_for_a_2
    Message {
        number: 1799,
        places: &[
            Place { name: "delay", kind: Kind::Count, how: How::Plain, list: false },
        ],
    },
    // alert_its_packets_come_up_to_ms_late
    Message {
        number: 1800,
        places: &[
            Place { name: "late", kind: Kind::Count, how: How::Plain, list: false },
        ],
    },
    // alert_about_of_its_audio_comes_too_late
    Message {
        number: 1801,
        places: &[
            Place { name: "share", kind: Kind::Count, how: How::Plain, list: false },
            Place { name: "delay", kind: Kind::Count, how: How::Plain, list: false },
        ],
    },
    // alert_less_than_1_of_its_audio_comes
    Message {
        number: 1802,
        places: &[
            Place { name: "delay", kind: Kind::Count, how: How::Plain, list: false },
        ],
    },
    // alert_about_of_its_audio_comes_too_late_2
    Message {
        number: 1803,
        places: &[
            Place { name: "share", kind: Kind::Count, how: How::Plain, list: false },
            Place { name: "delay", kind: Kind::Count, how: How::Plain, list: false },
        ],
    },
    // alert_less_than_1_of_its_audio_comes_2
    Message {
        number: 1804,
        places: &[
            Place { name: "delay", kind: Kind::Count, how: How::Plain, list: false },
        ],
    },
    // alert_about_of_its_audio_is_lost_on
    Message {
        number: 1805,
        places: &[
            Place { name: "share", kind: Kind::Count, how: How::Plain, list: false },
        ],
    },
    // alert_less_than_1_of_its_audio_is
    Message {
        number: 1806,
        places: &[
        ],
    },
    // alert_the_packets_of_from_are_ms_late
    Message {
        number: 1807,
        places: &[
            Place { name: "block", kind: Kind::Name, how: How::Plain, list: false },
            Place { name: "from", kind: Kind::Literal, how: How::Plain, list: false },
            Place { name: "late", kind: Kind::Count, how: How::Plain, list: false },
        ],
    },
    // alert_is_sent_with_fewer_channels_than_are
    Message {
        number: 1808,
        places: &[
            Place { name: "source", kind: Kind::Name, how: How::Plain, list: false },
            Place { name: "channels", kind: Kind::Literal, how: How::Plain, list: false },
            Place { name: "last", kind: Kind::Count, how: How::Plain, list: false },
        ],
    },
    // alert_sends_to_s_address_and_nothing_says
    Message {
        number: 1809,
        places: &[
            Place { name: "from", kind: Kind::Literal, how: How::Plain, list: false },
            Place { name: "source", kind: Kind::Name, how: How::Plain, list: false },
        ],
    },
    // history_channels_and_are_not_sent_now_playing
    Message {
        number: 1810,
        places: &[
            Place { name: "channels", kind: Kind::Literal, how: How::Plain, list: false },
            Place { name: "last", kind: Kind::Count, how: How::Plain, list: false },
        ],
    },
    // history_starting_with_an_empty_patch_that_takes_2
    Message {
        number: 1811,
        places: &[
            Place { name: "file", kind: Kind::Literal, how: How::Plain, list: false },
        ],
    },
    // history_starting_with_an_empty_patch_that_takes_3
    Message {
        number: 1812,
        places: &[
            Place { name: "file", kind: Kind::Literal, how: How::Plain, list: false },
            Place { name: "other", kind: Kind::Literal, how: How::Plain, list: false },
        ],
    },
    // history_played_again_after
    Message {
        number: 1813,
        places: &[
            Place { name: "length", kind: Kind::Duration, how: How::Len, list: false },
        ],
    },
    // history_does_not_read_which_output_the_speakers
    Message {
        number: 1814,
        places: &[
            Place { name: "file", kind: Kind::Literal, how: How::Plain, list: false },
            Place { name: "why", kind: Kind::Literal, how: How::Plain, list: false },
        ],
    },
    // history_this_computer_has_a_new_identity_device
    Message {
        number: 1815,
        places: &[
            Place { name: "device", kind: Kind::Literal, how: How::Plain, list: false },
        ],
    },
    // history_this_computer_has_taken_the_place_of
    Message {
        number: 1816,
        places: &[
            Place { name: "device", kind: Kind::Literal, how: How::Plain, list: false },
        ],
    },
    // history_the_place_taken_in_could_not_be
    Message {
        number: 1817,
        places: &[
            Place { name: "file", kind: Kind::Literal, how: How::Plain, list: false },
        ],
    },
    // history_the_next_start_tries_again
    Message {
        number: 1818,
        places: &[
        ],
    },
    // history_the_file_of_this_computers_place_does
    Message {
        number: 1819,
        places: &[
            Place { name: "file", kind: Kind::Literal, how: How::Plain, list: false },
        ],
    },
    // history_whether_its_place_was_taken_is_not
    Message {
        number: 1820,
        places: &[
        ],
    },
    // history_the_place_is_not_taken_it_could
    Message {
        number: 1821,
        places: &[
        ],
    },
    // history_nobody_can_be_heard_at_its_address
    Message {
        number: 1822,
        places: &[
        ],
    },
    // history_its_thread_did_not_end_within_ms
    Message {
        number: 1823,
        places: &[
            Place { name: "send", kind: Kind::Name, how: How::Plain, list: false },
            Place { name: "time", kind: Kind::Count, how: How::Plain, list: false },
        ],
    },
    // history_the_thread_left_behind_has_ended_after
    Message {
        number: 1824,
        places: &[
            Place { name: "send", kind: Kind::Name, how: How::Plain, list: false },
            Place { name: "seconds", kind: Kind::Decimal, how: How::D1, list: false },
        ],
    },
    // refused_the_rules_of_the_dante_output_blocks
    Message {
        number: 1825,
        places: &[
            Place { name: "rules", kind: Kind::Literal, how: How::Plain, list: false },
        ],
    },
];

pub const ENGLISH: &[(u16, &str)] = &[
    (1000, "the PTP clock is not locked"),
    (1001, "the PTP leader changed: from {from} to {to}"),
    (1002, "{changes, plural, one {PTP leader thrashing: {changes} change in {span}, between {clocks}} other {PTP leader thrashing: {changes} changes in {span}, between {clocks}}}"),
    (1003, "PTP leader contested: another host sends as it: {leader}: one numbering with two contents, or two at once; the time may be pulled"),
    (1004, "PTP leader's time jumped: by {by}, same leader {leader}"),
    (1005, "{count, plural, one {PTP leader's time jumped: by {by}, leader {leader} (the largest of {count} step; last {last}, leader {last_leader})} other {PTP leader's time jumped: by {by}, leader {leader} (the largest of {count} steps; last {last}, leader {last_leader})}}"),
    (1006, "PTP path delay jumped: {from} to {to}, leader {leader}"),
    (1007, "{count, plural, one {PTP path delay jumped: {from} to {to}, leader {leader} ({count} change, between {low} and {high})} other {PTP path delay jumped: {from} to {to}, leader {leader} ({count} changes, between {low} and {high})}}"),
    (1008, "PTP traffic beyond what the leader states: Syncs from the leader at {rate} a second, {stated} stated"),
    (1009, "{count, plural, one {PTP traffic beyond what the leader states: {count} management message refused for its rate in {span}} other {PTP traffic beyond what the leader states: {count} management messages refused for their rate in {span}}}"),
    (1010, "PTP step held: the leader's time moved beyond --ptp-max-step, and the old time is kept: by {by}, domain {domain}"),
    (1011, "PTP leader refused: not in the trusted-leader list, so it is not followed: {clocks}"),
    (1012, "{outputs} still on {streams}: {next} has not come"),
    (1013, "{count, plural, one {{count} output still on {streams}: {next} has not come} other {{count} outputs still on {streams}: {next} has not come}}"),
    (1014, "another PTP program runs on this computer: only one of them should serve"),
    (1015, "{words}"),
    (1016, "silence: no packets"),
    (1017, "sync lost: the PTP lock it is timed by is gone"),
    (1018, "resyncing: the playout keeps jumping"),
    (1019, "margin low: packets arrive close to when they are played"),
    (1020, "the patch file was damaged: the engine runs on its previous copy"),
    (1021, "the patch file cannot be read: the engine runs with an empty patch"),
    (1022, "read-only: changes are kept in memory only, and lost at a restart"),
    (1023, "pinned: the patch file decides, and changes are refused"),
    (1024, "the patch file was edited by hand (or damaged and still whole): read as it is"),
    (1025, "the streams seen are more than the engine lists: some are not listed"),
    (1026, "the devices found are more than the engine lists: some are not listed"),
    (1027, "DNS-SD does not carry this engine's device ID, capabilities and state as they are"),
    (1028, "clock role set from another host"),
    (1029, "silent, not playing another device"),
    (1030, "unit replaced: check that it is the right one"),
    (1031, "Another device has this device's ID"),
    (1032, "another NMOS system than the last time"),
    (1033, "the NMOS system uses another PTP domain"),
    (1034, "NMOS controllers may lose sight of this engine"),
    (1035, "two devices share an address"),
    (1036, "the patch holds more than this device runs: some of it is not running"),
    (1037, "NMOS"),
    (1038, "the sound keeps standing still"),
    (1039, "another device may be playing"),
    (1040, "channels not sent"),
    (1041, "silent"),
    (1042, "silent, could not be opened"),
    (1043, "changes are not saved, and lost at a restart"),
    (1044, "a spare plays"),
    (1045, "another device sends to a Dante output block's address"),
    (1046, "another unit answers to the name of a Dante output block's receiver"),
    (1047, "a Dante output block is silent"),
    (1048, "a Dante output block's source is on another clock"),
    (1049, "two Dante output blocks are named alike"),
    (1050, "the file of the Dante output blocks"),
    (1051, "a Dante output block may carry another device"),
    (1052, "Dante output blocks were taken away"),
    (1053, "two versions of a Dante output block"),
    (1054, "a Dante output block loses audio"),
    (1055, "two devices have one name"),
    (1056, "the device that another stands in for is back"),
    (1057, "silent: another computer has this one's place"),
    (1058, "no cable to the joined network"),
    (1059, "another clock leads in the joined network"),
    (1060, "time not followed in the joined network"),
    (1061, "{stream} fell silent, and its address was {other}'s before: which of them sends there now cannot be told"),
    (1062, "not played"),
    (1063, "Route it again to play it"),
    (1064, "{stream} is gone; its address is now used by {other}"),
    (1065, "If it is the same device, take its new name to play it"),
    (1066, "the same device by its ID"),
    (1067, "announced as the same session"),
    (1068, "{stream} is announced at {group}:{port} now, and nothing is received at the address it was set to"),
    (1069, "{address} sends to {stream}'s address, and nothing says yet that it is {stream}: not played yet. It plays by itself once it has sent for {seconds} s, unless another name is announced there"),
    (1070, "{stream} is announced from another address, {address}, which sends, and nothing tells whether it is the same device (its address may have changed): not played"),
    (1071, "{address} sends to {stream}'s address, but the device that sent {stream} is found at another address: not played"),
    (1072, "{address} sends to {stream}'s addresses, but it is not the one that sent {stream}: not played"),
    (1073, "{address} sends to {stream}'s address, but it is another device than the one that sent {stream}: not played"),
    (1074, "Also sending: {address}"),
    (1075, "{other} is announced at the address {stream} plays from; if {stream} stops, it is not played again until one of them has another address"),
    (1076, "{stream} plays from {from} as a new session: another device may have that address now, or its own has two addresses and started again. Its device is found at {at}"),
    (1077, "{stream} is sent with fewer channels than are used here: channel {channel} is not there, and the outputs on it are silent. Its channels may have moved up: check what the others play"),
    (1078, "{listed} announcements listed, the most; {waiting} more heard and waiting"),
    (1079, "{listed} announcements listed, the most; more than {waiting} more heard and waiting"),
    (1080, "the SAP directory is full ({sessions} sessions) or dropped new sessions in the last {seconds} s, so some SAP streams are not seen"),
    (1081, "{found} found, the first {listed} listed"),
    (1082, "at least {found} found, the first {listed} listed"),
    (1083, "{names}"),
    (1084, "{names} and {more} more"),
    (1085, "the engine was ended for it 3 times, which did not help; it goes on without that. Look at the sound device, or at what keeps this computer busy"),
    (1086, "it was seen at an earlier start"),
    (1087, "it answers at {address}"),
    (1088, "{output} is not here"),
    (1089, "{output} is not here, and {others} others have its name"),
    (1090, "{channels, plural, one {{output} has only {channels} output now} other {{output} has only {channels} outputs now}}"),
    (1091, "{output}: no output chosen"),
    (1092, "Speakers: no sound output here yet"),
    (1093, "App is not here"),
    (1094, "Card is not here"),
    (1095, "was device {device} at {address}"),
    (1096, "not played, with no room for their audio: {streams} (all streams together may take {memory} MB: use fewer of their channels here, or switch off others)"),
    (1097, "not played, with no room for their audio: {streams} and {more} more (all streams together may take {memory} MB: use fewer of their channels here, or switch off others)"),
    (1098, "playing in part, with no room for the audio of all the channels chosen: {streams}"),
    (1099, "playing in part, with no room for the audio of all the channels chosen: {streams} and {more} more"),
    (1100, "the most is taken by {streams}"),
    (1101, "not played: {streams} (it plays {most} streams: switch off or remove {over} for them to play)"),
    (1102, "not played: {streams} and {more} more (it plays {most} streams: switch off or remove {over} for them to play)"),
    (1103, "not sent: {streams} (it sends {most}: switch off or remove {over} for them to be sent)"),
    (1104, "not sent: {streams} and {more} more (it sends {most}: switch off or remove {over} for them to be sent)"),
    (1105, "was device {device}"),
    (1106, "device {device}"),
    (1107, "If it is the same device, route {stream} to the channel"),
    (1108, "If it is the right one, press It is the right one at the block, in Dante out"),
    (1109, "route the right one to the channel"),
    (1110, "{a} and {b} are both announced at one address, and nothing tells which of them sends: not played"),
    (1111, "{plays} plays, which no announcement gives, and {sends} sends too, which {stream} is announced from"),
    (1112, "a unit with no known ID at {address}, session {session}"),
    (1113, "device {id} at {address}"),
    (1114, "was a unit with no known ID at {address}, session {session}"),
    (1115, "channel {channel}"),
    (1116, "{stream}: no audio arrives"),
    (1117, "two sources are named {stream}: route the right one again, or give one of them another name"),
    (1118, "{stream} is not announced on the network, and nothing comes from it"),
    (1119, "{stream} has no channel {channel} now"),
    (1120, "Different clocks: {stream} names the PTP leader {leader} in domain {domain}, this computer follows {ours} in domain {our_domain}"),
    (1121, "{stream} arrives, and is not sent"),
    (1122, "none of its audio is there when it is to be sent"),
    (1123, "it is being connected"),
    (1124, "it is being opened"),
    (1125, "waiting for the clock"),
    (1126, "no network"),
    (1127, "needs a wired network"),
    (1128, "it cannot be sent"),
    (1129, "no packet left for {seconds} s"),
    (1130, "no report from the send for {seconds} s"),
    (1131, "{stream} is not timed by PTP"),
    (1132, "{stream} is not timed by PTP: it names a PTP clock and does not keep to it"),
    (1133, "its session is not timed by PTP yet"),
    (1134, "{stream}: this computer had no PTP lock when it began to receive it, and begins again"),
    (1135, "{stream}: this computer's PTP lock was too unsteady when it began to receive it, and it begins again"),
    (1136, "{stream} cannot be received"),
    (1137, "{stream} is not received: the blocks carry {most} different sources already, the most"),
    (1138, "{stream} is a Dante output block itself: route what that block carries"),
    (1139, "{stream} is at {rate} Hz, and a Dante output block carries 48000 Hz only: set it to 48000 Hz"),
    (1140, "{stream}: its format cannot be sent on"),
    (1141, "{stream}: this engine has no room for its audio: use fewer channels of the blocks' sources"),
    (1142, "{stream}: its packets are {ms} ms long"),
    (1143, "choose 10 ms"),
    (1144, "too long for a Dante output block: set it to 1 ms"),
    (1145, "its packets are lost on their way: look at the network between it and this computer"),
    (1146, "its packets come too late for a delay of {delay} ms: choose {choose} ms (up to {late} ms late)"),
    (1147, "it cannot be told whether somebody else sends to its address: nothing listens there"),
    (1148, "whether it goes out is not known: the engine does not say"),
    (1149, "{blocks} is not sent"),
    (1150, "{blocks} not sent"),
    (1151, "{blocks} and {more} more not sent"),
    (1152, "{block} is silent: {computer} is offline, no other engine can carry it"),
    (1153, "{block} is silent: {computer} is offline, and the engines left have no room for it"),
    (1154, "{address} already sends to {block}'s address, so {block} is not sent: switch the other one off, and it starts by itself"),
    (1155, "{address} sends to {block}'s address too. {block} goes on, and what its receiver plays is not known: switch the other one off"),
    (1156, "{address} and this computer both send {block}, and neither gives way: switch one off"),
    (1157, "{address} sends {block}, though only this computer is to: it carried the lines before, or its folder or disk is a copy of this one's. Switch it off, or see Dante out on the page"),
    (1158, "{block} is not sent beside it, and starts here by itself once that one has stopped"),
    (1159, "{address} sends {block} with channel {channel} silent, and this computer has audio for it from {stream}: look at that computer's network"),
    (1160, "of 100 packets of {block} from {address} only {arrive} arrive here: look at the network between them, that computer's first"),
    (1161, "{block} has been taken over from {address} three times or more in ten minutes: that computer stands still again and again"),
    (1162, "another block has its address, {address}"),
    (1163, "the send \"{send}\" has its address"),
    (1164, "this engine sends {most} Dante output blocks, the most: remove some"),
    (1165, "the Dante output blocks are made by rules {rules}, which this version does not know: it sends none"),
    (1166, "was a unit with no known ID at {address}"),
    (1167, "was a unit with no known ID, session {session}"),
    (1168, "{computer} sends other Dante output blocks and not this one, which its copy of them may not have: look there"),
    (1169, "about {percent} % of its audio comes too late for a delay of {delay} ms: choose {choose} ms (up to {late} ms late)"),
    (1170, "about {percent} % of its audio comes up to {late} ms late, too late for any delay: its sender sends late (an old one may), or the network between it and this computer holds it"),
    (1171, "less than 1 % of its audio comes too late for a delay of {delay} ms: choose {choose} ms (up to {late} ms late)"),
    (1172, "less than 1 % of its audio comes up to {late} ms late, too late for any delay: its sender sends late (an old one may), or the network between it and this computer holds it"),
    (1173, "about {percent} % of its packets leave this computer too late for a Dante receiver: it is too busy, or the engine has no real-time priority. 10 ms do not help"),
    (1174, "less than 1 % of its packets leave this computer too late for a Dante receiver: it is too busy, or the engine has no real-time priority. 10 ms do not help"),
    (1175, "{other} is announced at the address {stream} comes from"),
    (1176, "{file} is damaged"),
    (1177, "{file} cannot be read"),
    (1178, "{file} is version {version}, written by a newer Anyway Route: no Dante output block is sent, and none can be changed"),
    (1179, "a unit with no known ID, session {session}"),
    (1180, "a unit with no known ID at {address}"),
    (1181, "a unit with no known ID"),
    (1182, "on {blocks}"),
    (1183, "on {blocks} and {more} more"),
    (1184, "If it is the right one, press It is the right one at the block, in Dante out; if not, route the right one"),
    (1185, "was a unit with no known ID"),
    (1186, "{clocks}"),
    (1187, "{stream} is announced at {a}:{a_port} and at {b}:{b_port} now, and nothing is received at the address it was set to"),
    (1188, "Another system has a Dante output block named like {block} too, at {address}"),
    (1189, "two blocks of this system are named like {block}, at {a} and {b}: they were named on two engines that were apart. Rename one"),
    (1190, "the copy before it is used, and no block can be changed"),
    (1191, "which devices the Dante output blocks carry is not saved"),
    (1192, "after a restart another one of the same name may be taken for one of them"),
    (1193, "{more} more not listed"),
    (1194, "--profile ordinary raises these limits"),
    (1195, "{name}, and the first one is back"),
    (1196, "{computer} sends to the Dante devices, and nothing is heard from it: switch it on, look there, or add this engine under Engines, in Dante out on the page"),
    (1197, "{computer} sends to the Dante devices, and it is not heard on the network: switch it on, or add this engine under Engines, in Dante out on the page"),
    (1198, "{computer} sends to the Dante devices, by that computer's ID, which is not this one's (it was set up again, or the folder is a copy): add this engine under Engines, in Dante out on the page"),
    (1199, "{blocks} removed, by a document from {computer}"),
    (1200, "{blocks} and {more} more removed, by a document from {computer}"),
    (1201, "{address} sends, and nothing says that it is {stream}"),
    (1202, "the copy before it is used, so the last change may be lost"),
    (1203, "the lines are lost, and their receivers are to be subscribed to new ones"),
    (1204, "To have the lines back as they were before, stop Anyway Route here and copy dante.toml.before over dante.toml. Any change of the lines here ends this alert"),
    (1205, "automatic (by quality)"),
    (1206, "pinned primary"),
    (1207, "pinned backup"),
    (1208, "by {who} from {from}"),
    (1209, "by principal {who} from {from}"),
    (1210, "by anonymous from {from}"),
    (1211, "by a local user from {from}"),
    (1212, "by an engine from {from}"),
    (1213, "by a session from {from}"),
    (1214, "{file} did not read"),
    (1215, "a Dante output block cannot carry a Dante output block"),
    (1216, "a new identity is taken"),
    (1217, "a set was deleted"),
    (1218, "{blocks} removed, by a document from {computer} from {address}"),
    (1219, "another engine of the chain is to send it: this one stands by"),
    (1220, "{blocks} and {more} more removed, by a document from {computer} from {address}"),
    (1221, "{blocks} removed, by a document from another computer"),
    (1222, "conflict: another source has this name; staying with the stream received"),
    (1223, "conflict: two sources have this name"),
    (1224, "disabled"),
    (1225, "discovery: refused"),
    (1226, "failed: socket closed"),
    (1227, "found"),
    (1228, "held: over this device's limit"),
    (1229, "it is the unit it was known by"),
    (1230, "its own device sends now: going back to it"),
    (1231, "joining the last known description"),
    (1232, "missing"),
    (1233, "missing: not announced yet; still looking"),
    (1234, "no engine found here has that ID"),
    (1235, "no input device"),
    (1236, "no other source has this name"),
    (1237, "no output device"),
    (1238, "no outputs"),
    (1239, "off the stream's clock"),
    (1240, "packets are failing to leave"),
    (1241, "packets leave again"),
    (1242, "path 2 down"),
    (1243, "receiving"),
    (1244, "second path not played: its description cannot be read"),
    (1245, "second path removed"),
    (1246, "sending again"),
    (1247, "the Dante output blocks here were kept by another engine: this one sends none of them until it is chosen to"),
    (1248, "the PTP clock stepped: resynchronising"),
    (1249, "the device has a wired network, or no send needs one"),
    (1250, "the device has an input device, or no send needs one"),
    (1251, "the device has no input device to send from"),
    (1252, "the device needs a wired network to send"),
    (1253, "the engine serves as the PTP leader: no other leader is on the network"),
    (1254, "the new unit is accepted"),
    (1255, "the order names a block twice, or one that is not there"),
    (1256, "the patch file is being saved again"),
    (1257, "the patch file is not written in this mode, so this happens at every start; to keep a send of the sound device on, put sends_on_card = false in the file"),
    (1258, "the sound card is now the hardware device: its outputs and inputs are fixed; saved"),
    (1259, "the speakers have outputs of their own now: what plays on the card's outputs 1 and 2 was routed to Speakers 1 and 2 too, so it is heard as before"),
    (1260, "the virtual card has no input, so there is no send"),
    (1261, "there is room for its audio now"),
    (1262, "this computer is silent from now on"),
    (1263, "this computer is to play in its place again: looking for the other one on the network"),
    (1264, "timed by ptp"),
    (1265, "timed by the stream's clock"),
    (1266, "waiting for a PTP clock"),
    (1267, "engine started, version {version}"),
    (1268, "alert"),
    (1269, "alert cleared"),
    (1270, "\"{name}\" is over this device's limit. This device runs {most} streams and {on} are on: switch {off} off first"),
    (1271, "\"{name}\" is over this device's limit. This device runs {most} sends and {on} are on: switch {off} off first"),
    (1272, "engine stopping"),
    (1273, "{blocks} and {more} more removed, by a document from another computer"),
    (1274, "{blocks} removed, by another computer's document"),
    (1275, "{blocks} and {more} more removed, by another computer's document"),
    (1276, "{block} was changed on two engines while they were apart"),
    (1277, "channel {channel}: {source} channel {its}; the other version: {other} channel {others}"),
    (1278, "channel {channel}: nothing; the other version: {other} channel {others}"),
    (1279, "channel {channel}: {source} channel {its}; the other version: nothing"),
    (1280, "The two carry the same, and differ in name, labels, home or delay"),
    (1281, "The other version is from {computer}"),
    (1282, "The other version is from another computer"),
    (1283, "The other version is from this computer"),
    (1284, "Route any channel of it again, as it should be, to settle it"),
    (1285, "who carries the Dante output blocks was changed on two engines while they were apart. It is {computer}"),
    (1286, "The other version: {names}"),
    (1287, "Choose again"),
    (1288, "the order of blocks was changed on two computers while they were apart"),
    (1289, "In use: {blocks}"),
    (1290, "In use: {blocks} and {more} more"),
    (1291, "The other version: {blocks} and {more} more"),
    (1292, "In use: none named"),
    (1293, "The other version: none named"),
    (1294, "{block} was changed here, and a document more than {changes} changes ahead came in its place"),
    (1295, "the order of blocks was changed here, and a document more than {changes} changes ahead came in its place"),
    (1296, "{computer} was to carry the Dante output blocks, as chosen here; a document more than {changes} changes ahead came, and it is {now} now. Look whether that is right, and choose again"),
    (1297, "Look whether that is right, and route any channel of it again"),
    (1298, "Look whether that is right, and choose again"),
    (1299, "{block} channel {channel}: {source} channel {its}, was {was} channel {before}"),
    (1300, "{block} channel {channel}: {source} channel {its}, was nothing"),
    (1301, "{block} channel {channel}: nothing, was {was} channel {before}"),
    (1302, "{file} is missing"),
    (1303, "{file} is {bytes} bytes, larger than a patch file can be ({most} bytes): it is not read"),
    (1304, "cannot read {file}: {why}"),
    (1305, "cannot parse {file}: {why}"),
    (1306, "and cannot parse {file}: {why}"),
    (1307, "and cannot read {file}: {why}"),
    (1308, "{file} contradicts itself: {why}"),
    (1309, "{file} is version {version}, newer than this program understands ({newest})"),
    (1310, "{file} says version {version} but has a checksum line that cannot be read: edited by hand, or damaged"),
    (1311, "{file} says version {version} but does not match its checksum line (crc32 {sum}, the line says {line}): edited by hand without removing the line, or damaged"),
    (1312, "{file} has a checksum line that cannot be read: edited by hand, or damaged"),
    (1313, "{file} does not match its checksum line (crc32 {sum}, the line says {line}): edited by hand without removing the line, or damaged"),
    (1314, "it could not be set aside, so changes are refused"),
    (1315, "nothing is written in this mode"),
    (1316, "the file is not damaged (it may be a newer program's), so it is left alone"),
    (1317, "{most} damaged copies are kept already; remove them to let one more be kept"),
    (1318, "the patch file could not be read, so it is left alone"),
    (1319, "it would not be read again ({why}); the last good file is kept"),
    (1320, "{file} is larger than {bytes} bytes"),
    (1321, "{file} has another address or session for {line}"),
    (1322, "{file} could not be written: {why}"),
    (1323, "{system} says domain {domain}; this engine stays on {ours} (--ptp-domain)"),
    (1324, "{system} asks for a heartbeat only every {interval} s, and a registry may drop the engine in between. Once one has, the engine sends one every 5 s"),
    (1325, "now {system}, before {before}. The engine may have been moved; its routes and sends are as they were"),
    (1326, "the registry {registry} refuses this engine ({status})"),
    (1327, "the registry {registry} refuses {many} of {all} entries: {entries} ({status})"),
    (1328, "the registry {registry} refuses {many} of {all} entries: {entries} and {more} more ({status})"),
    (1329, "Controllers there do not see it"),
    (1330, "Controllers there see it as it was before"),
    (1331, "Controllers there do not see them"),
    (1332, "Controllers there see them as they were before"),
    (1333, "Controllers there do not see them, or see them as they were before"),
    (1334, "The registry's own log says why"),
    (1335, "The engine is registered with {registry} now, and has not sent it there either"),
    (1336, "The engine is registered with {registry} now, and has not sent them there either"),
    (1337, "{clock} leads too"),
    (1338, "{clock} says it leads, and gives no time"),
    (1339, "a name has no control characters"),
    (1340, "a name has at most {most} characters"),
    (1341, "a network needs a name"),
    (1342, "it is brought over already"),
    (1343, "no such stream"),
    (1344, "not one device sends a stream of this name"),
    (1345, "The files of this engine are fixed"),
    (1346, "the order is too long"),
    (1347, "the two networks need different names"),
    (1348, "the two times are further apart now than was shown: look again"),
    (1349, "this is not asked any more"),
    (1350, "too many streams are kept: remove one first"),
    (1351, "two networks are joined already"),
    (1352, "{used} of {most} in use"),
    (1353, "the stream has {channels} channels"),
    (1354, "the name is longer than {most} bytes"),
    (1355, "the name holds a control character"),
    (1356, "the label is longer than {most} bytes"),
    (1357, "the label holds a control character"),
    (1358, "the identity is longer than {most} bytes"),
    (1359, "the identity holds a control character"),
    (1360, "the stream is longer than {most} bytes"),
    (1361, "the stream holds a control character"),
    (1362, "the output is longer than {most} bytes"),
    (1363, "the output holds a control character"),
    (1364, "the input is longer than {most} bytes"),
    (1365, "the input holds a control character"),
    (1366, "the device is longer than {most} bytes"),
    (1367, "the device holds a control character"),
    (1368, "the unit is longer than {most} bytes"),
    (1369, "the unit holds a control character"),
    (1370, "the model is longer than {most} bytes"),
    (1371, "the model holds a control character"),
    (1372, "the id is longer than {most} bytes"),
    (1373, "the id holds a control character"),
    (1374, "the encoding is longer than {most} bytes"),
    (1375, "the encoding holds a control character"),
    (1376, "the input device is longer than {most} bytes"),
    (1377, "the input device holds a control character"),
    (1378, "the output's name is empty"),
    (1379, "the input's name is empty"),
    (1380, "the location holds a control character (a newline, a tab, ...)"),
    (1381, "the location is only spaces"),
    (1382, "the location is longer than {most} bytes"),
    (1383, "the description is longer than {most} bytes"),
    (1384, "too many subscriptions (at most {most})"),
    (1385, "no output {output}"),
    (1386, "no subscription or send {id}"),
    (1387, "the stream name is empty"),
    (1388, "output {output} appears twice in the map"),
    (1389, "bad channel {channel}"),
    (1390, "bad id {id}"),
    (1391, "too many sends (at most {most}, {unicast} of them to unicast addresses)"),
    (1392, "no input {input}"),
    (1393, "a send takes 1 to {most} sources"),
    (1394, "another send has this name"),
    (1395, "the inputs are already set"),
    (1396, "the outputs are already set"),
    (1397, "the outputs and inputs are the hardware device's, fixed (only a virtual card's are set)"),
    (1398, "too many routes in one take (at most {most})"),
    (1399, "output {output} is named twice in one take"),
    (1400, "the stream named for output {output} has no name a stream may have"),
    (1401, "output {output} no longer plays what it did when the take was made up; nothing was changed"),
    (1402, "{address} is not a group or address a send may use"),
    (1403, "the port is 0"),
    (1404, "the patch is pinned (--pinned): the patch file decides, and changes are refused"),
    (1405, "this engine serves no PTP clock (--no-serve or --send-own-clock), so its clock cannot be pinned"),
    (1406, "the patch could not be saved"),
    (1407, "the trusted-leader list is refused"),
    (1408, "{channels, plural, one {\"{stream}\" is over this device's limit: no room for its audio: {channels} channel is used here, which take {needs} MB, and {free} of its {most} MB for received audio are free} other {\"{stream}\" is over this device's limit: no room for its audio: {channels} channels are used here, which take {needs} MB, and {free} of its {most} MB for received audio are free}}"),
    (1409, "{used} of {most} Dante output blocks in use"),
    (1410, "the Dante output blocks carry {most} different sources already, the most"),
    (1411, "there would be {blocks} Dante output blocks, and this engine sends {most}: remove {over} first, or let another engine send them"),
    (1412, "the Dante output blocks would carry {sources} different sources, and this engine receives {most} for them: take {over} away first, or let another engine send them"),
    (1413, "the audio of the Dante output blocks' sources would take {needs} MB, and this engine has {most} MB for it: use fewer of their channels, or let another engine send the blocks"),
    (1414, "{block} carries the other {source}, the one at {address}: take that away there first, or give one of the two another name"),
    (1415, "the Dante output blocks could not be saved"),
    (1416, "there is no such Dante output block"),
    (1417, "the Dante output block has no channel {channel}"),
    (1418, "a Dante output block has 1 to {most} channels, not {channels}"),
    (1419, "a Dante output block has 1, 2, 4 or 8 channels, not {channels}"),
    (1420, "the delay is 5 or 10 ms, not {delay}"),
    (1421, "the chain is not one that can be: 1 to {most} engines, each once, one primary at most"),
    (1422, "it has a block already: {block}"),
    (1423, "it announces no device ID, so it could not be told from another of its name"),
    (1424, "the stream's name is empty, too long or not text"),
    (1425, "the stream's description is empty, too long or not text"),
    (1426, "another device has that name by now"),
    (1427, "Looking for other blocks first ({seconds} s)"),
    (1428, "these are another system's blocks ({system}): to take them, remove the blocks here first"),
    (1429, "{source} is not announced from there"),
    (1430, "it has another address, session or number for {block}, which never change"),
    (1431, "its counts of changes are out of range"),
    (1432, "it has no blocks"),
    (1433, "it is longer than {most} bytes"),
    (1434, "another block has the address of {block} too: remove one of the two first"),
    (1435, "{computer} carries the Dante output blocks: add it there"),
    (1436, "{address} carries the Dante output blocks ({block}): add it there. When that engine is off for good, its blocks are forgotten here within five minutes"),
    (1437, "{address} sends them, and one engine does: stop it there first, or switch it off"),
    (1438, "one engine carries the Dante output blocks, {computer}, and no document changes that"),
    (1439, "one engine carries the Dante output blocks: add them on the one that is to"),
    (1440, "this engine has no network address"),
    (1441, "this engine carries no Dante output blocks"),
    (1442, "a block's name is 1 to {most} bytes of text"),
    (1443, "a channel's label is up to {most} bytes of text, without a comma or a line break"),
    (1444, "a name like {name} is taken: Dante Controller would list the two alike. Give the block another name"),
    (1445, "{used} of {most} Dante output blocks on {computer}. Add a conductor, or put the block on another engine"),
    (1446, "{used} of {most} Dante output channels on {computer}. Add a conductor, or put the block on another engine"),
    (1447, "it is the home of {blocks}: give them another home first"),
    (1448, "it is the only engine that can carry {blocks}: add another first"),
    (1449, "{computer} cannot send now: it has no PTP clock, or no wired network"),
    (1450, "no engine has room for {block} and its sources, though those below it went silent"),
    (1451, "version {version} of the Dante output blocks is not known here"),
    (1452, "no Dante output block was added"),
    (1453, "no Dante output block was taken over"),
    (1454, "the chain of the Dante output blocks was not changed"),
    (1455, "the order of the Dante output blocks was not changed"),
    (1456, "who carries the Dante output blocks was not changed"),
    (1457, "the Dante output blocks were not changed"),
    (1458, "the Dante output block was not changed"),
    (1459, "the Dante output block was not removed"),
    (1460, "{block} channel {channel} was not changed"),
    (1461, "{block} channel {channel} was not labelled"),
    (1462, "channel {channel} was not labelled"),
    (1463, "{block} was not given another delay"),
    (1464, "{block} was not given another home"),
    (1465, "{block} was not renamed"),
    (1466, "a document of the Dante output blocks from another computer was not taken"),
    (1467, "a document of the Dante output blocks from {computer} was not taken"),
    (1468, "a document of the Dante output blocks from {computer} from {address} was not taken"),
    (1469, "{computer} did not take this engine's Dante output blocks"),
    (1470, "subscription \"{name}\": added"),
    (1471, "subscription \"{name}\": removed"),
    (1472, "subscription \"{name}\": source set"),
    (1473, "subscription \"{name}\": channels mapped"),
    (1474, "subscription \"{name}\": enabled"),
    (1475, "subscription \"{name}\": disabled"),
    (1476, "subscription \"{name}\": renamed"),
    (1477, "subscription \"{name}\": second path added"),
    (1478, "subscription \"{name}\": second path removed"),
    (1479, "subscription \"{name}\": delay set"),
    (1480, "subscription \"{name}\": address set"),
    (1481, "subscription \"{name}\": in the patch file"),
    (1482, "send \"{name}\": added"),
    (1483, "send \"{name}\": removed"),
    (1484, "send \"{name}\": source set"),
    (1485, "send \"{name}\": channels mapped"),
    (1486, "send \"{name}\": enabled"),
    (1487, "send \"{name}\": disabled"),
    (1488, "send \"{name}\": renamed"),
    (1489, "send \"{name}\": second path added"),
    (1490, "send \"{name}\": second path removed"),
    (1491, "send \"{name}\": delay set"),
    (1492, "send \"{name}\": address set"),
    (1493, "send \"{name}\": in the patch file"),
    (1494, "PTP leader changed from {from} to {to}"),
    (1495, "clock role set to automatic (by quality), was automatic (by quality)"),
    (1496, "clock role set to automatic (by quality), was pinned primary"),
    (1497, "clock role set to automatic (by quality), was pinned backup"),
    (1498, "clock role set to pinned primary (priority1 {priority}), was automatic (by quality)"),
    (1499, "clock role set to pinned primary (priority1 {priority}), was pinned primary"),
    (1500, "clock role set to pinned primary (priority1 {priority}), was pinned backup"),
    (1501, "clock role set to pinned backup (priority1 {priority}), was automatic (by quality)"),
    (1502, "clock role set to pinned backup (priority1 {priority}), was pinned primary"),
    (1503, "clock role set to pinned backup (priority1 {priority}), was pinned backup"),
    (1504, "IGMP querier: not looked for. Check IGMP snooping on the switch"),
    (1505, "Multicast: PTP received"),
    (1506, "Multicast: no PTP from another device received yet"),
    (1507, "Cable: network interface not read"),
    (1508, "Network: Wi-Fi. Use a cable"),
    (1509, "Cable: no link. Check cable and switch"),
    (1510, "Cable: speed not known"),
    (1511, "Cable: {speed} Mbit/s. Use a port and cable of 1 Gbit/s"),
    (1512, "Cable: {speed} Mbit/s; energy saving (EEE) not read. Switch it off at the switch"),
    (1513, "PTP clock: not read yet"),
    (1514, "PTP clock: leader"),
    (1515, "PTP clock: locked to the leader"),
    (1516, "PTP clock: not locked. Check the leader and the network"),
    (1517, "PTP clock: free-running, no leader. Check the clock settings"),
    (1518, "PTP clock: none runs"),
    (1519, "Sound output: no device. Connect or choose one"),
    (1520, "Sound card: stands still. Check the sound device"),
    (1521, "Sound card: runs"),
    (1522, "Sound card: not known whether it runs"),
    (1523, "Patch file: not saved. Check the disk and the file's rights"),
    (1524, "Patch file: read-only. Changes are lost at a restart"),
    (1525, "Patch file: pinned"),
    (1526, "Patch file: saved"),
    (1527, "Patch file: no save since the start"),
    (1528, "Discovery: this device is not announced. Check the network"),
    (1529, "Discovery: devices found"),
    (1530, "Discovery: no other device found"),
    (1531, "Message address: none set"),
    (1532, "Message address: not tried"),
    (1533, "for the Dante output blocks, {source}"),
    (1534, "not played: {from} sends to its address ({group}:{port}), and the device that sent {source} is found at another address"),
    (1535, "not played: {from} sends to its address ({group}:{port}), and it is another device than the one that sent {source}"),
    (1536, "not played: {from} sends to its address ({group}:{port}), and nothing says that it is {source}"),
    (1537, "not played: {from} is one of several that sends to its address ({group}:{port}), and nothing tells which is {source}"),
    (1538, "not played yet: {from} sends to its address ({group}:{port}), and nothing says yet that it is {source}; played once it has sent for {seconds} s, if no other name is announced there"),
    (1539, "not played: {other} is announced at its address too, and nothing tells which of them sends"),
    (1540, "not played: its address was {other}'s before, and nothing tells which of them sends"),
    (1541, "not played: {source} is announced from another address, {from}, which sends, and nothing tells whether it is the same device"),
    (1542, "not played: {from} sends to its addresses, and is not the one that sent {source}"),
    (1543, "{from} and others send to {source}'s address, and nothing tells which of them is {source}: none is played"),
    (1544, "{source}'s address was {other}'s before: which of them sends there now cannot be told: not played"),
    (1545, "another {source} is announced, at {group}:{port} by {from}; staying at the address of its description"),
    (1546, "{other} is announced at its address too; playing on"),
    (1547, "{source} is announced by {by}, for {for}"),
    (1548, "{source} is announced by {by}, for {for}: not followed"),
    (1549, "played by its address: {name} is announced there"),
    (1550, "back to {group}:{port}"),
    (1551, "moved to {group}:{port}"),
    (1552, "joining it as it was described"),
    (1553, "all its channels are sent"),
    (1554, "joined on PTP"),
    (1555, "another unit has the name"),
    (1556, "a unit that cannot be told to be the same has the name"),
    (1557, "unit replaced"),
    (1558, "not told to be its own"),
    (1559, "what was not told to be its own plays no more"),
    (1560, "its device is announced from another address: joining it again"),
    (1561, "nothing speaks against what plays"),
    (1562, "changing over to its device at {address}"),
    (1563, "receiving again after {seconds} s"),
    (1564, "missing for {seconds} s: joining again, and every {every} s while it stays missing"),
    (1565, "silent at every address with this name: trying each in turn, at most every {seconds} s"),
    (1566, "its sender sends {now} channels now, before {before}: check what plays, they may have moved"),
    (1567, "channel {channels} is not sent now: playing the others"),
    (1568, "channels {channels} are not sent now: playing the others"),
    (1569, "held: no room for its audio: {channels} channels are used here"),
    (1570, "held: no room for its audio: {channels} channel is used here"),
    (1571, "resyncing: {resyncs} resyncs in the last 10 s"),
    (1572, "path {path} down"),
    (1573, "path {path} back"),
    (1574, "path {path} down: what it brings disagrees with path {other}"),
    (1575, "path {path} down: another sender, {from}, is on it"),
    (1576, "format mismatch: {channels} channels, at most {most} are received"),
    (1577, "format mismatch: {rate} Hz"),
    (1578, "format mismatch: channel {channel} of {channels}"),
    (1579, "now subscribed to {source} (was {before})"),
    (1580, "{most} announcements are held: new ones are not looked at until some go"),
    (1581, "not received"),
    (1582, "not switched on"),
    (1583, "set again with nothing changed, {seconds} s after the last time: not joined again"),
    (1584, "set again with nothing changed, {seconds} s after the last time: not opened again"),
    (1585, "set again with nothing changed: joined again (a short break)"),
    (1586, "set again with nothing changed: opened again (a short break)"),
    (1587, "timed by PTP domain {domain}"),
    (1588, "timed by its own clock"),
    (1589, "timed by its own clock, high latency: the network is not wired, and the start options allow that"),
    (1590, "timed by its own clock: a send to a unicast address is packet-timed, wired or not"),
    (1591, "unsupported format: {encoding} at {rate} Hz, {frames} frames a packet; only L24 at 48000 Hz, 48 frames a packet is sent"),
    (1592, "conflict: another origin announces a stream at {group}:{port}; not sent until another address is picked or that one goes"),
    (1593, "input {input} is picked and the input device has {inputs} inputs"),
    (1594, "{from} already sends to {block}'s address: not sent beside it"),
    (1595, "{from} sends {block}: this computer stands by"),
    (1596, "{from} sends {block} too: one of the two gives way"),
    (1597, "{from} sends to {block}'s address no more"),
    (1598, "{from} sends to {block}'s address too: {block} goes on"),
    (1599, "failed"),
    (1600, "trying again every {seconds} s"),
    (1601, "listening whether somebody else sends to {group}"),
    (1602, "opening again at {group}:{port}"),
    (1603, "opening again on the same session and group"),
    (1604, "opening to {group}:{port}"),
    (1605, "sending to {group}:{port}"),
    (1606, "renamed \"{name}\" (was \"{before}\")"),
    (1607, "now sent to {group}:{port} (was {was}:{was_port})"),
    (1608, "now carries inputs [{inputs}]"),
    (1609, "inputs {inputs}, was {before}"),
    (1610, "send \"{send}\" goes to {to}, for the session from {session}, while it is open"),
    (1611, "send \"{send}\" to {to} ended"),
    (1612, "the session from {session} is no longer open"),
    (1613, "the session from {session} set its keep-alive to {time} ms, past the {most} s a send to a phone needs"),
    (1614, "the session from {session} turned its keep-alive off, which a send to a phone needs"),
    (1615, "send \"{send}\" in the patch file goes to the unicast address {group}:{port}; such a send is only an AES70 session's, so it is dropped (the next save leaves it out)"),
    (1616, "send \"{send}\" switched off: it would now send the sound device's input; switch it on to send that"),
    (1617, "send \"{send}\" switched off: with no virtual card it would send the sound device's input (a microphone, say), which nobody switched on; switch it on to send that"),
    (1618, "send \"{send}\" takes input {input}, which is back"),
    (1619, "send \"{send}\" takes input {input}, which is kept in the patch, missing"),
    (1620, "\"{source}\" channel {channel} on output {output} is back"),
    (1621, "\"{source}\" channel {channel} on output {output} is kept in the patch, missing"),
    (1622, "made the default send \"{send}\" of inputs [{inputs}] to {group}:{port}"),
    (1623, "dropout: {length} without audio from {since}"),
    (1624, "{packets, plural, one {1 packet received} other {{packets} packets received}}"),
    (1625, "{lost} lost, {late} late, {reordered} reordered"),
    (1626, "{resyncs, plural, one {1 resync} other {{resyncs} resyncs}}"),
    (1627, "no dropouts"),
    (1628, "{dropouts, plural, one {1 dropout} other {{dropouts} dropouts}}"),
    (1629, "{length} without audio in all"),
    (1630, "the last {dropouts}, {length}, not said before, the latest from {since}"),
    (1631, "{packets, plural, one {1 packet not received (the sender may have restarted)} other {{packets} packets not received (the sender may have restarted)}}"),
    (1632, "{packets, plural, one {1 packet lost} other {{packets} packets lost}}"),
    (1633, "{packets, plural, one {1 packet lost by then} other {{packets} packets lost by then}}"),
    (1634, "{packets} too late to play"),
    (1635, "the sender restarted (its packet numbers jumped)"),
    (1636, "the sender restarted"),
    (1637, "until it stopped receiving"),
    (1638, "and the playout resynced"),
    (1639, "while its packets arrived"),
    (1640, "{dropouts, plural, one {1 more dropout since the last such line} other {{dropouts} more dropouts since the last such line}}"),
    (1641, "the latest from {since}"),
    (1642, "stopped receiving after {seconds} s"),
    (1643, "once more since the last such line"),
    (1644, "{times} more times since the last such line"),
    (1645, "it stopped receiving once more, not said before"),
    (1646, "it stopped receiving {times} more times, not said before"),
    (1647, "removed: since the engine started"),
    (1648, "the engine is stopping: since it started"),
    (1649, "nothing of it is played, though its packets arrive"),
    (1650, "nothing of it is played, though its packets arrive, once more"),
    (1651, "nothing of {streams} streams is played, though their packets arrive: {names}"),
    (1652, "nothing of {streams} more streams is played, though their packets arrive: {names}"),
    (1653, "all {streams} streams are played again, after {length}: {names}"),
    (1654, "all {streams} streams are played again, or received no more, after {length}: {names}"),
    (1655, "the last of {streams} streams is played again, after {length}: {names}"),
    (1656, "the last of {streams} streams is played again, or received no more, after {length}: {names}"),
    (1657, "the last {left} of {streams} streams are played again, after {length}: {names}"),
    (1658, "the last {left} of {streams} streams are played again, or received no more, after {length}: {names}"),
    (1659, "{back, plural, one {1 of {streams} streams is played again; {left} are not: {names}} other {{back} of {streams} streams are played again; {left} are not: {names}}}"),
    (1660, "{back, plural, one {1 of {streams} streams is played again, or received no more; {left} are not: {names}} other {{back} of {streams} streams are played again, or received no more; {left} are not: {names}}}"),
    (1661, "{back, plural, one {1 of {streams} streams is played again; 1 is not: {names}} other {{back} of {streams} streams are played again; 1 is not: {names}}}"),
    (1662, "{back, plural, one {1 of {streams} streams is played again, or received no more; 1 is not: {names}} other {{back} of {streams} streams are played again, or received no more; 1 is not: {names}}}"),
    (1663, "output {output} ({name}): \"{source}\" channel {channel}, was \"{was}\" channel {before}"),
    (1664, "output {output} ({name}): \"{source}\" channel {channel}, was nothing"),
    (1665, "output {output} ({name}): nothing, was \"{was}\" channel {before}"),
    (1666, "{routes, plural, one {took 1 route} other {took {routes} routes}}"),
    (1667, "{routes, plural, one {took 1 route (Undo)} other {took {routes} routes (Undo)}}"),
    (1668, "{routes, plural, one {took 1 route (NMOS channel map)} other {took {routes} routes (NMOS channel map)}}"),
    (1669, "{routes, plural, one {took 1 route ({set})} other {took {routes} routes ({set})}}"),
    (1670, "set {set} saved"),
    (1671, "set {set} deleted"),
    (1672, "saved"),
    (1673, "kept in memory only (--read-only)"),
    (1674, "nothing is changed"),
    (1675, "and the patch is saved again"),
    (1676, "running on patch.toml.previous in its place, so the last change may be lost"),
    (1677, "nothing is written in this mode, so the damaged file is left where it is"),
    (1678, "the damaged file is kept as {file}"),
    (1679, "there was no file to set aside"),
    (1680, "but the patch could not be saved again"),
    (1681, "so the next start reads patch.toml.previous again"),
    (1682, "the damaged file could not be set aside"),
    (1683, "so it is left alone and changes are refused"),
    (1684, "the patch file could not be read"),
    (1685, "starting with an empty patch that takes changes"),
    (1686, "the bad file is kept as {file}"),
    (1687, "the bad file is kept as {file} and {other}"),
    (1688, "starting with an empty patch and leaving the file alone"),
    (1689, "changes are refused"),
    (1690, "nothing is written in this mode (changes are kept in memory only, or refused when pinned)"),
    (1691, "the patch file was changed since Anyway Route wrote it"),
    (1692, "it is read as it is, and the next save writes a fresh checksum line"),
    (1693, "the patch file is version {version}; read as version {now}, with no sends, and written so with the next save (the old file is kept as patch.toml.previous)"),
    (1694, "the patch file is version {version}; read as version {now}, with the clock role automatic, and written so with the next save (the old file is kept as patch.toml.previous)"),
    (1695, "something already exists at patch.toml.v{version}, so the version {version} bytes are not copied there"),
    (1696, "and with the first save the version {version} bytes are copied, once, to patch.toml.v{version}"),
    (1697, "the patch file is version {version} now, which an Anyway Route before 0.1.0-beta.7 does not read"),
    (1698, "The file as it was is kept as {file}. To go back to an older Anyway Route: stop this one, copy {copy} over patch.toml, and start the older one; changes made since are lost"),
    (1699, "The file as it was is not kept: there are {files} older ones beside it"),
    (1700, "the sends switched off below are still on in the file, and are switched off at the next start too"),
    (1701, "the default send could not be saved"),
    (1702, "it is made at the next start that can save"),
    (1703, "the default send could not be made"),
    (1704, "the new patch could not be saved"),
    (1705, "the engine is now named \"{name}\" (was \"{before}\"); saved"),
    (1706, "the engine's location is now \"{location}\" (was none); saved"),
    (1707, "the engine's location is now \"{location}\" (was \"{before}\"); saved"),
    (1708, "the engine's location was cleared (was \"{before}\"); saved"),
    (1709, "the streams object's label is now \"{label}\""),
    (1710, "the device object's label is now \"{label}\""),
    (1711, "the engine object's label is now \"{label}\""),
    (1712, "the sound device is now \"{device}\", as the program was told; saved"),
    (1713, "the sound input device is now \"{device}\", as the program was told; saved"),
    (1714, "the sound device has {outputs} outputs; saved"),
    (1715, "the sound input device has {inputs} inputs; saved"),
    (1716, "the sound card is now the system's virtual sound card: {outputs} outputs and {inputs} inputs, set from the routing page or over AES70; saved"),
    (1717, "the sound card is now a null virtual card (no sound in or out of the machine): {outputs} outputs and {inputs} inputs, set from the routing page or over AES70; saved"),
    (1718, "the sound card is used up to its output {output}: routes on its others are gone"),
    (1719, "{device}: another device of that name is here in its place (a spare, or the same one in another socket): what is routed to it plays on that"),
    (1720, "the sound output {device} is not offered: no more than {most} with {channels} channels are, and the others are there or in use"),
    (1721, "output {output} added (\"{name}\"); saved"),
    (1722, "input {input} added (\"{name}\"); saved"),
    (1723, "output {output} is now named \"{name}\" (was \"{before}\"); saved"),
    (1724, "input {input} is now named \"{name}\" (was \"{before}\"); saved"),
    (1725, "output {output} removed; saved"),
    (1726, "input {input} removed; saved"),
    (1727, "the place of {computer} (device {device}) is to be taken: looking for it on the network"),
    (1728, "the place is not taken"),
    (1729, "the place is not taken: that computer is still there, at {address}; nothing is changed"),
    (1730, "it could not be saved"),
    (1731, "PTP step held accepted: by {by} ms, domain {domain}; the clock follows the leader's time from now on"),
    (1732, "trusted PTP leaders: off, the best clock heard leads"),
    (1733, "trusted PTP leaders: only {clocks} may lead (and this engine's own clock)"),
    (1734, "trusted PTP leaders: on with no clock listed, only this engine's own clock may lead"),
    (1735, "from {file}"),
    (1736, "RAVENNA sessions are not looked for"),
    (1737, "RAVENNA: {sessions} sessions found, the most this engine holds: any more are not listed"),
    (1738, "RAVENNA: {sessions} sessions found, fewer than the {most} this engine holds again"),
    (1739, "discovery could not start"),
    (1740, "virtual card made again: {outputs} outputs"),
    (1741, "virtual card made again with {outputs} outputs"),
    (1742, "virtual card made again: {inputs} inputs"),
    (1743, "virtual card opened: {inputs} inputs"),
    (1744, "virtual card opened again: {inputs} inputs"),
    (1745, "output device lost"),
    (1746, "input device lost"),
    (1747, "output device opened: {outputs} outputs"),
    (1748, "output device opened again: {outputs} outputs"),
    (1749, "output device opened"),
    (1750, "output device opened again"),
    (1751, "input device opened: {inputs} inputs"),
    (1752, "input device opened again: {inputs} inputs"),
    (1753, "the outputs could not be saved"),
    (1754, "the inputs could not be saved"),
    (1755, "the engine recovered from a fault"),
    (1756, "the engine recovered from a fault while withdrawing the sends"),
    (1757, "while closing the send; it was withdrawn"),
    (1758, "while closing the send, and again withdrawing it"),
    (1759, "sends timed by PTP wait for it"),
    (1760, "{home} and {other} are joined by this computer"),
    (1761, "{home} and {other} are no longer joined"),
    (1762, "Dante output blocks are carried by {computer}"),
    (1763, "a document from another computer"),
    (1764, "a document from {computer}"),
    (1765, "a document from {computer} from {address}"),
    (1766, "{block} is for another unit"),
    (1767, "{block} was changed on both computers"),
    (1768, "{block} added"),
    (1769, "{block} added, {channels} channels: silent until something is routed to it"),
    (1770, "{block} added, {channels} channel: silent until something is routed to it"),
    (1771, "{block}: delay to Dante {delay} ms"),
    (1772, "{before} renamed {block}"),
    (1773, "{block} channel {channel}: no label"),
    (1774, "{block} channel {channel} labelled {label}"),
    (1775, "{block} channel {channel}: {source} channel {its}"),
    (1776, "{block} channel {channel}: nothing"),
    (1777, "{block}: its home is {home}"),
    (1778, "{block} channel {channel}: {source} is the one at {address} now, was the one at {was}"),
    (1779, "{block}: set up in Dante Controller, as a person said"),
    (1780, "{block}: to be set up in Dante Controller"),
    (1781, "{changes} more changes"),
    (1782, "two devices are named {source}: this is the one at {address}"),
    (1783, "the chain of the Dante output blocks is {computers}"),
    (1784, "the chain of the Dante output blocks is {computers} and {more} more"),
    (1785, "the order of the Dante output blocks is {blocks}"),
    (1786, "the order of the Dante output blocks is {blocks} and {more} more"),
    (1787, "{computer} takes over {blocks}"),
    (1788, "{computer} takes over {blocks} and {more} more"),
    (1789, "{computer} takes over: it was the home of every Dante output block it can carry"),
    (1790, "{block} takes the place of one below it"),
    (1791, "the Dante output blocks are rebalanced: each goes to its home, or where it fits best"),
    (1792, "Renamed: was {name}"),
    (1793, "Another unit answers to {name}. Check its subscription"),
    (1794, "{name}: not here"),
    (1795, "By name only: check"),
    (1796, "opened late"),
    (1797, "{block} removed"),
    (1798, "its packets come too late for a delay of {delay} ms; how late is not measured yet"),
    (1799, "its packets come too late for a delay of {delay} ms now and then: look at the network between it and this computer"),
    (1800, "its packets come up to {late} ms late, too late for any delay: its sender sends late (an old one may), or the network between it and this computer holds it"),
    (1801, "about {share} % of its audio comes too late for a delay of {delay} ms; how late is not measured yet"),
    (1802, "less than 1 % of its audio comes too late for a delay of {delay} ms; how late is not measured yet"),
    (1803, "about {share} % of its audio comes too late for a delay of {delay} ms now and then: look at the network between it and this computer"),
    (1804, "less than 1 % of its audio comes too late for a delay of {delay} ms now and then: look at the network between it and this computer"),
    (1805, "about {share} % of its audio is lost on its way: look at the network between it and this computer"),
    (1806, "less than 1 % of its audio is lost on its way: look at the network between it and this computer"),
    (1807, "the packets of {block} from {from} are {late} ms late, and a Dante receiver plays none of them: look at that computer's network and its load"),
    (1808, "{source} is sent with fewer channels than are used here: channels {channels} and {last} are not there, and the outputs on it are silent. Its channels may have moved up: check what the others play"),
    (1809, "{from} sends to {source}'s address, and nothing says that it is {source}: not played"),
    (1810, "channels {channels} and {last} are not sent now: playing the others"),
    (1811, "starting with an empty patch that takes changes; the bad file is kept as {file}"),
    (1812, "starting with an empty patch that takes changes; the bad file is kept as {file} and {other}"),
    (1813, "played again, after {length}"),
    (1814, "{file} does not read ({why}): which output the Speakers were is not known"),
    (1815, "this computer has a new identity, device ID {device}; what it had is kept as *.before-place"),
    (1816, "this computer has taken the place of device {device}; what it had is kept as *.before-place"),
    (1817, "the place taken in {file} could not be carried out"),
    (1818, "the next start tries again"),
    (1819, "the file of this computer's place, {file}, does not read"),
    (1820, "whether its place was taken is not known from it"),
    (1821, "the place is not taken: it could not be saved"),
    (1822, "nobody can be heard at its address"),
    (1823, "{send}: its thread did not end within {time} ms and was left behind; the send can go on without it"),
    (1824, "{send}: the thread left behind has ended, after {seconds} s"),
    (1825, "the rules {rules} of the Dante output blocks are not known here"),
];

pub const EN_X_PIRATE: &[(u16, &str)] = &[
    (1000, "Avast! The PTP clock be not locked"),
    (1001, "A new hand at the helm! The PTP leader changed: from {from} to {to}"),
    (1002, "{changes, plural, one {Mutiny on the quarterdeck! PTP leader thrashing: {changes} change in {span}, between {clocks}} other {Mutiny on the quarterdeck! PTP leader thrashing: {changes} changes in {span}, between {clocks}}}"),
    (1003, "Impostor aboard! Another host sends as the PTP leader {leader}: one numbering with two contents, or two at once. The time may be pulled off course"),
    (1004, "Shiver me timbers! The PTP leader’s time jumped by {by}, and the same leader holds the helm: {leader}"),
    (1005, "{count, plural, one {Shiver me timbers! The PTP leader’s time jumped by {by}, leader {leader} (the largest o’ {count} step; last {last}, leader {last_leader})} other {Shiver me timbers! The PTP leader’s time jumped by {by}, leader {leader} (the largest o’ {count} steps; last {last}, leader {last_leader})}}"),
    (1006, "Choppy waters! The PTP path delay jumped from {from} to {to}, leader {leader}"),
    (1007, "{count, plural, one {Choppy waters! The PTP path delay jumped from {from} to {to}, leader {leader} ({count} change, between {low} and {high})} other {Choppy waters! The PTP path delay jumped from {from} to {to}, leader {leader} ({count} changes, between {low} and {high})}}"),
    (1008, "More PTP traffic in the hold than the leader states: Syncs from the leader at {rate} a second, {stated} stated"),
    (1009, "{count, plural, one {More PTP traffic in the hold than the leader states: {count} management message refused boardin’ for its rate in {span}} other {More PTP traffic in the hold than the leader states: {count} management messages refused boardin’ for their rate in {span}}}"),
    (1010, "Belay that PTP step! The leader’s time moved by {by}, beyond --ptp-max-step, so we hold fast to the old time (domain {domain})"),
    (1011, "{clocks_count, plural, one {Not on the crew list! PTP leader refused: it be not in the trusted-leader list, so we don’t follow it: {clocks}} other {Not on the crew list! PTP leaders refused: they be not in the trusted-leader list, so we don’t follow ’em: {clocks}}}"),
    (1012, "Steady as she goes! {outputs} still on {streams}: {next} has not come aboard"),
    (1013, "{count, plural, one {Steady as she goes! {count} output still on {streams}: {next} has not come aboard} other {Steady as she goes! {count} outputs still on {streams}: {next} has not come aboard}}"),
    (1014, "Two captains on one ship! Another PTP program runs on this computer: only one of them should serve"),
    (1015, "{words}"),
    (1016, "Arr! silence: no packets"),
    (1017, "sync lost: the PTP lock it be timed by be gone"),
    (1018, "Arr! resyncing: the playout keeps jumping"),
    (1019, "margin low: packets arrive close to when they be played"),
    (1020, "Arr! the patch file was damaged: the engine runs on its previous copy"),
    (1021, "Arr! the patch file cannot be read: the engine runs with an empty patch"),
    (1022, "read-only: changes be kept in memory only, an’ lost at a restart"),
    (1023, "pinned: the patch file decides, an’ changes be refused"),
    (1024, "the patch file was edited by hand (or damaged an’ still whole): read as it be"),
    (1025, "the streams seen be more than the engine lists: some be not listed"),
    (1026, "the devices found be more than the engine lists: some be not listed"),
    (1027, "DNS-SD don’t carry this engine’s device ID, capabilities an’ state as they be"),
    (1028, "Arr! clock role set from another host"),
    (1029, "silent, not playin’ another device"),
    (1030, "unit replaced: check that it be the right one"),
    (1031, "Another device ’as this device’s ID"),
    (1032, "Arr! another NMOS system than the last time"),
    (1033, "Arr! the NMOS system uses another PTP domain"),
    (1034, "NMOS controllers may lose sight o’ this engine"),
    (1035, "Arr! two devices share an address"),
    (1036, "the patch holds more than this device runs: some o’ it be not runnin’"),
    (1037, "NMOS"),
    (1038, "Arr! the sound keeps standing still"),
    (1039, "another device may be playin’"),
    (1040, "Arr! channels not sent"),
    (1041, "Arr! silent"),
    (1042, "Arr! silent, could not be opened"),
    (1043, "changes be not saved, an’ lost at a restart"),
    (1044, "Arr! a spare plays"),
    (1045, "another device sends to a Dante output block’s address"),
    (1046, "another unit answers to the name o’ a Dante output block’s receiver"),
    (1047, "a Dante output block be silent"),
    (1048, "a Dante output block’s source be on another clock"),
    (1049, "two Dante output blocks be named alike"),
    (1050, "the file o’ the Dante output blocks"),
    (1051, "Arr! a Dante output block may carry another device"),
    (1052, "Arr! Dante output blocks were taken away"),
    (1053, "two versions o’ a Dante output block"),
    (1054, "Arr! a Dante output block loses audio"),
    (1055, "Arr! two devices have one name"),
    (1056, "the device that another stands in for be back"),
    (1057, "silent: another computer ’as this one’s place"),
    (1058, "no cable to the joined seas o’ the network"),
    (1059, "another clock leads in the joined seas o’ the network"),
    (1060, "time not followed in the joined seas o’ the network"),
    (1061, "{stream} fell silent, an’ its address was {other}'s afore: which o’ them sends there now cannot be told"),
    (1062, "Arr! not played"),
    (1063, "Arr! Route it again to play it"),
    (1064, "{stream} be gone; its address be now used by {other}"),
    (1065, "If it be the same device, take its new name to play it"),
    (1066, "Arr! the same device by its ID"),
    (1067, "Arr! announced as the same session"),
    (1068, "{stream} be announced at {group}:{port} now, an’ naught be received at the address it was set to"),
    (1069, "{address} sends to {stream}'s address, an’ naught says yet that it be {stream}: not played yet. It plays by itself once it ’as sent for {seconds} s, unless another name be announced there"),
    (1070, "{stream} be announced from another address, {address}, which sends, an’ naught tells whether it be the same device (its address may have changed): not played"),
    (1071, "{address} sends to {stream}'s address, but the device that sent {stream} be found at another address: not played"),
    (1072, "{address} sends to {stream}'s addresses, but it be not the one that sent {stream}: not played"),
    (1073, "{address} sends to {stream}'s address, but it be another device than the one that sent {stream}: not played"),
    (1074, "Also sendin’: {address}"),
    (1075, "{other} be announced at the address {stream} plays from; if {stream} stops, it be not played again until one o’ them ’as another address"),
    (1076, "{stream} plays from {from} as a new session: another device may have that address now, or its own ’as two addresses an’ started again. Its device be found at {at}"),
    (1077, "{stream} be sent with fewer channels than be used here: channel {channel} be not there, an’ the outputs on it be silent. Its channels may have moved up: check what the others play"),
    (1078, "{listed} announcements listed, the most; {waiting} more heard an’ waitin’"),
    (1079, "{listed} announcements listed, the most; more than {waiting} more heard an’ waitin’"),
    (1080, "the SAP directory be full ({sessions} sessions) or dropped new sessions in the last {seconds} s, so some SAP streams be not seen"),
    (1081, "{found} found, the first {listed} listed, arr"),
    (1082, "Arr! at least {found} found, the first {listed} listed"),
    (1083, "{names}"),
    (1084, "{names} an’ {more} more"),
    (1085, "the engine was ended for it 3 times, which did not help; it goes on without that. Look at the sound device, or at what keeps this ’ere computer busy"),
    (1086, "Arr! it was seen at an earlier start"),
    (1087, "Arr! it answers at {address}"),
    (1088, "{output} be not here"),
    (1089, "{output} be not here, an’ {others} others have its name"),
    (1090, "{channels, plural, one {{output} ’as only {channels} output now} other {{output} ’as only {channels} outputs now}}"),
    (1091, "{output}: no output chosen, arr"),
    (1092, "Arr! Speakers: no sound output here yet"),
    (1093, "App be not here"),
    (1094, "Card be not here"),
    (1095, "Arr! was device {device} at {address}"),
    (1096, "not played, with no room for their audio: {streams} (all streams together may take {memory} MB: use fewer o’ their channels here, or switch off others)"),
    (1097, "not played, with no room for their audio: {streams} an’ {more} more (all streams together may take {memory} MB: use fewer o’ their channels here, or switch off others)"),
    (1098, "playin’ in part, with no room for the audio o’ all the channels chosen: {streams}"),
    (1099, "playin’ in part, with no room for the audio o’ all the channels chosen: {streams} an’ {more} more"),
    (1100, "the most be taken by {streams}"),
    (1101, "Arr! not played: {streams} (it plays {most} streams: switch off or remove {over} for them to play)"),
    (1102, "not played: {streams} an’ {more} more (it plays {most} streams: switch off or remove {over} for them to play)"),
    (1103, "Arr! not sent: {streams} (it sends {most}: switch off or remove {over} for them to be sent)"),
    (1104, "not sent: {streams} an’ {more} more (it sends {most}: switch off or remove {over} for them to be sent)"),
    (1105, "Arr! was device {device}"),
    (1106, "Arr! device {device}"),
    (1107, "If it be the same device, route {stream} to the channel"),
    (1108, "If it be the right one, press It is the right one at the block, in Dante out"),
    (1109, "Arr! route the right one to the channel"),
    (1110, "{a} an’ {b} be both announced at one address, an’ naught tells which o’ them sends: not played"),
    (1111, "{plays} plays, which no announcement gives, an’ {sends} sends too, which {stream} be announced from"),
    (1112, "Arr! a unit with no known ID at {address}, session {session}"),
    (1113, "Arr! device {id} at {address}"),
    (1114, "Arr! was a unit with no known ID at {address}, session {session}"),
    (1115, "Arr! channel {channel}"),
    (1116, "{stream}: no audio arrives, arr"),
    (1117, "two sources be named {stream}: route the right one again, or give one o’ them another name"),
    (1118, "{stream} be not announced on the seas o’ the network, an’ naught comes from it"),
    (1119, "{stream} ’as no channel {channel} now"),
    (1120, "Different clocks: {stream} names the PTP leader {leader} in domain {domain}, this ’ere computer follows {ours} in domain {our_domain}"),
    (1121, "{stream} arrives, an’ be not sent"),
    (1122, "none o’ its audio be there when it be to be sent"),
    (1123, "it be being connected"),
    (1124, "it be being opened"),
    (1125, "waitin’ for the clock"),
    (1126, "no seas o’ the network"),
    (1127, "needs a wired seas o’ the network"),
    (1128, "Arr! it cannot be sent"),
    (1129, "Arr! no packet left for {seconds} s"),
    (1130, "Arr! no report from the send for {seconds} s"),
    (1131, "{stream} be not timed by PTP"),
    (1132, "{stream} be not timed by PTP: it names a PTP clock an’ don’t keep to it"),
    (1133, "its session be not timed by PTP yet"),
    (1134, "{stream}: this ’ere computer had no PTP lock when it began to receive it, an’ begins again"),
    (1135, "{stream}: this ’ere computer’s PTP lock was too unsteady when it began to receive it, an’ it begins again"),
    (1136, "{stream} cannot be received, arr"),
    (1137, "{stream} be not received: the blocks carry {most} different sources already, the most"),
    (1138, "{stream} be a Dante output block itself: route what that block carries"),
    (1139, "{stream} be at {rate} Hz, an’ a Dante output block carries 48000 Hz only: set it to 48000 Hz"),
    (1140, "{stream}: its format cannot be sent on, arr"),
    (1141, "{stream}: this engine ’as no room for its audio: use fewer channels o’ the blocks' sources"),
    (1142, "{stream}: its packets be {ms} ms long"),
    (1143, "Arr! choose 10 ms"),
    (1144, "Arr! too long for a Dante output block: set it to 1 ms"),
    (1145, "its packets be lost on their way: look at the seas o’ the network between it an’ this ’ere computer"),
    (1146, "its packets come too late for a delay o’ {delay} ms: choose {choose} ms (up to {late} ms late)"),
    (1147, "it cannot be told whether some scallywag else sends to its address: naught listens there"),
    (1148, "whether it goes out be not known: the engine don’t say"),
    (1149, "{blocks} be not sent"),
    (1150, "{blocks} not sent, arr"),
    (1151, "{blocks} an’ {more} more not sent"),
    (1152, "{block} be silent: {computer} be offline, no other engine can carry it"),
    (1153, "{block} be silent: {computer} be offline, an’ the engines left have no room for it"),
    (1154, "{address} already sends to {block}'s address, so {block} be not sent: switch the other one off, an’ it starts by itself"),
    (1155, "{address} sends to {block}'s address too. {block} goes on, an’ what its receiver plays be not known: switch the other one off"),
    (1156, "{address} an’ this ’ere computer both send {block}, an’ neither gives way: switch one off"),
    (1157, "{address} sends {block}, though only this ’ere computer be to: it carried the lines afore, or its folder or disk be a copy o’ this one’s. Switch it off, or see Dante out on the page"),
    (1158, "{block} be not sent beside it, an’ starts here by itself once that one ’as stopped"),
    (1159, "{address} sends {block} with channel {channel} silent, an’ this ’ere computer ’as audio for it from {stream}: look at that computer’s seas o’ the network"),
    (1160, "o’ 100 packets o’ {block} from {address} only {arrive} arrive here: look at the seas o’ the network between them, that computer’s first"),
    (1161, "{block} ’as been taken over from {address} three times or more in ten minutes: that computer stands still again an’ again"),
    (1162, "another block ’as its address, {address}"),
    (1163, "the send \"{send}\" ’as its address"),
    (1164, "Arr! this engine sends {most} Dante output blocks, the most: remove some"),
    (1165, "the Dante output blocks be made by rules {rules}, which this version don’t know: it sends none"),
    (1166, "Arr! was a unit with no known ID at {address}"),
    (1167, "Arr! was a unit with no known ID, session {session}"),
    (1168, "{computer} sends other Dante output blocks an’ not this one, which its copy o’ them may not have: look there"),
    (1169, "about {percent} % o’ its audio comes too late for a delay o’ {delay} ms: choose {choose} ms (up to {late} ms late)"),
    (1170, "about {percent} % o’ its audio comes up to {late} ms late, too late for any delay: its sender sends late (an old one may), or the seas o’ the network between it an’ this ’ere computer holds it"),
    (1171, "less than 1 % o’ its audio comes too late for a delay o’ {delay} ms: choose {choose} ms (up to {late} ms late)"),
    (1172, "less than 1 % o’ its audio comes up to {late} ms late, too late for any delay: its sender sends late (an old one may), or the seas o’ the network between it an’ this ’ere computer holds it"),
    (1173, "about {percent} % o’ its packets leave this ’ere computer too late for a Dante receiver: it be too busy, or the engine ’as no real-time priority. 10 ms do not help"),
    (1174, "less than 1 % o’ its packets leave this ’ere computer too late for a Dante receiver: it be too busy, or the engine ’as no real-time priority. 10 ms do not help"),
    (1175, "{other} be announced at the address {stream} comes from"),
    (1176, "{file} be damaged"),
    (1177, "{file} cannot be read, arr"),
    (1178, "{file} be version {version}, written by a newer Anyway Route: no Dante output block be sent, an’ none can be changed"),
    (1179, "Arr! a unit with no known ID, session {session}"),
    (1180, "Arr! a unit with no known ID at {address}"),
    (1181, "Arr! a unit with no known ID"),
    (1182, "Arr! on {blocks}"),
    (1183, "on {blocks} an’ {more} more"),
    (1184, "If it be the right one, press It is the right one at the block, in Dante out; if not, route the right one"),
    (1185, "Arr! was a unit with no known ID"),
    (1186, "{clocks}"),
    (1187, "{stream} be announced at {a}:{a_port} an’ at {b}:{b_port} now, an’ naught be received at the address it was set to"),
    (1188, "Another system ’as a Dante output block named like {block} too, at {address}"),
    (1189, "two blocks o’ this system be named like {block}, at {a} an’ {b}: they were named on two engines that were apart. Rename one"),
    (1190, "the copy afore it be used, an’ no block can be changed"),
    (1191, "which devices the Dante output blocks carry be not saved"),
    (1192, "after a restart another one o’ the same name may be taken for one o’ them"),
    (1193, "{more} more not listed, arr"),
    (1194, "Arr! --profile ordinary raises these limits"),
    (1195, "{name}, an’ the first one be back"),
    (1196, "{computer} sends to the Dante devices, an’ naught be heard from it: switch it on, look there, or add this engine under Engines, in Dante out on the page"),
    (1197, "{computer} sends to the Dante devices, an’ it be not heard on the seas o’ the network: switch it on, or add this engine under Engines, in Dante out on the page"),
    (1198, "{computer} sends to the Dante devices, by that computer’s ID, which be not this one’s (it was set up again, or the folder be a copy): add this engine under Engines, in Dante out on the page"),
    (1199, "{blocks} removed, by a document from {computer}, arr"),
    (1200, "{blocks} an’ {more} more removed, by a document from {computer}"),
    (1201, "{address} sends, an’ naught says that it be {stream}"),
    (1202, "the copy afore it be used, so the last change may be lost"),
    (1203, "the lines be lost, an’ their receivers be to be subscribed to new ones"),
    (1204, "To have the lines back as they were afore, stop Anyway Route here an’ copy dante.toml.before over dante.toml. Any change o’ the lines here ends this alert"),
    (1205, "Arr! automatic (by quality)"),
    (1206, "Arr! pinned primary"),
    (1207, "Arr! pinned backup"),
    (1208, "Arr! by {who} from {from}"),
    (1209, "Arr! by principal {who} from {from}"),
    (1210, "Arr! by anonymous from {from}"),
    (1211, "Arr! by a local user from {from}"),
    (1212, "Arr! by an engine from {from}"),
    (1213, "Arr! by a session from {from}"),
    (1214, "{file} did not read, arr"),
    (1215, "Arr! a Dante output block cannot carry a Dante output block"),
    (1216, "a new identity be taken"),
    (1217, "Arr! a set was deleted"),
    (1218, "{blocks} removed, by a document from {computer} from {address}, arr"),
    (1219, "another engine o’ the chain be to send it: this one stands by"),
    (1220, "{blocks} an’ {more} more removed, by a document from {computer} from {address}"),
    (1221, "{blocks} removed, by a document from another computer, arr"),
    (1222, "conflict: another source ’as this name; staying with the stream received"),
    (1223, "Arr! conflict: two sources have this name"),
    (1224, "Arr! disabled"),
    (1225, "Arr! discovery: refused"),
    (1226, "Arr! failed: socket closed"),
    (1227, "Arr! found"),
    (1228, "held: over this device’s limit"),
    (1229, "it be the unit it was known by"),
    (1230, "Arr! its own device sends now: going back to it"),
    (1231, "Arr! joining the last known description"),
    (1232, "Arr! missing"),
    (1233, "Arr! missing: not announced yet; still looking"),
    (1234, "no engine found here ’as that ID"),
    (1235, "Arr! no input device"),
    (1236, "no other source ’as this name"),
    (1237, "Arr! no output device"),
    (1238, "Arr! no outputs"),
    (1239, "off the stream’s clock"),
    (1240, "packets be failing to leave"),
    (1241, "Arr! packets leave again"),
    (1242, "Arr! path 2 down"),
    (1243, "Arr! receiving"),
    (1244, "Arr! second path not played: its description cannot be read"),
    (1245, "Arr! second path removed"),
    (1246, "sendin’ again"),
    (1247, "the Dante output blocks here were kept by another engine: this one sends none o’ them until it be chosen to"),
    (1248, "Arr! the PTP clock stepped: resynchronising"),
    (1249, "the device ’as a wired seas o’ the network, or no send needs one"),
    (1250, "the device ’as an input device, or no send needs one"),
    (1251, "the device ’as no input device to send from"),
    (1252, "the device needs a wired seas o’ the network to send"),
    (1253, "the engine serves as the PTP leader: no other leader be on the seas o’ the network"),
    (1254, "the new unit be accepted"),
    (1255, "the order names a block twice, or one that be not there"),
    (1256, "the patch file be being saved again"),
    (1257, "the patch file be not written in this mode, so this happens at every start; to keep a send o’ the sound device on, put sends_on_card = false in the file"),
    (1258, "the sound card be now the hardware device: its outputs an’ inputs be fixed; saved"),
    (1259, "the speakers have outputs o’ their own now: what plays on the card’s outputs 1 an’ 2 was routed to Speakers 1 an’ 2 too, so it be heard as afore"),
    (1260, "the virtual card ’as no input, so there be no send"),
    (1261, "there be room for its audio now"),
    (1262, "this ’ere computer be silent from now on"),
    (1263, "this ’ere computer be to play in its place again: looking for the other one on the seas o’ the network"),
    (1264, "Arr! timed by ptp"),
    (1265, "timed by the stream’s clock"),
    (1266, "waitin’ for a PTP clock"),
    (1267, "Arr! engine started, version {version}"),
    (1268, "Arr! alert"),
    (1269, "Arr! alert cleared"),
    (1270, "\"{name}\" be over this device’s limit. This device runs {most} streams an’ {on} be on: switch {off} off first"),
    (1271, "\"{name}\" be over this device’s limit. This device runs {most} sends an’ {on} be on: switch {off} off first"),
    (1272, "Arr! engine stopping"),
    (1273, "{blocks} an’ {more} more removed, by a document from another computer"),
    (1274, "{blocks} removed, by another computer’s document"),
    (1275, "{blocks} an’ {more} more removed, by another computer’s document"),
    (1276, "{block} was changed on two engines while they were apart, arr"),
    (1277, "Arr! channel {channel}: {source} channel {its}; the other version: {other} channel {others}"),
    (1278, "channel {channel}: naught; the other version: {other} channel {others}"),
    (1279, "channel {channel}: {source} channel {its}; the other version: naught"),
    (1280, "The two carry the same, an’ differ in name, labels, home or delay"),
    (1281, "The other version be from {computer}"),
    (1282, "The other version be from another computer"),
    (1283, "The other version be from this ’ere computer"),
    (1284, "Route any channel o’ it again, as it should be, to settle it"),
    (1285, "who carries the Dante output blocks was changed on two engines while they were apart. It be {computer}"),
    (1286, "Arr! The other version: {names}"),
    (1287, "Arr! Choose again"),
    (1288, "the order o’ blocks was changed on two computers while they were apart"),
    (1289, "Arr! In use: {blocks}"),
    (1290, "In use: {blocks} an’ {more} more"),
    (1291, "The other version: {blocks} an’ {more} more"),
    (1292, "Arr! In use: none named"),
    (1293, "Arr! The other version: none named"),
    (1294, "{block} was changed here, an’ a document more than {changes} changes ahead came in its place"),
    (1295, "the order o’ blocks was changed here, an’ a document more than {changes} changes ahead came in its place"),
    (1296, "{computer} was to carry the Dante output blocks, as chosen here; a document more than {changes} changes ahead came, an’ it be {now} now. Look whether that be right, an’ choose again"),
    (1297, "Look whether that be right, an’ route any channel o’ it again"),
    (1298, "Look whether that be right, an’ choose again"),
    (1299, "{block} channel {channel}: {source} channel {its}, was {was} channel {before}, arr"),
    (1300, "{block} channel {channel}: {source} channel {its}, was naught"),
    (1301, "{block} channel {channel}: naught, was {was} channel {before}"),
    (1302, "{file} be missing"),
    (1303, "{file} be {bytes} bytes, larger than a patch file can be ({most} bytes): it be not read"),
    (1304, "Arr! cannot read {file}: {why}"),
    (1305, "Arr! cannot parse {file}: {why}"),
    (1306, "an’ cannot parse {file}: {why}"),
    (1307, "an’ cannot read {file}: {why}"),
    (1308, "{file} contradicts itself: {why}, arr"),
    (1309, "{file} be version {version}, newer than this program understands ({newest})"),
    (1310, "{file} says version {version} but ’as a checksum line that cannot be read: edited by hand, or damaged"),
    (1311, "{file} says version {version} but don’t match its checksum line (crc32 {sum}, the line says {line}): edited by hand without removing the line, or damaged"),
    (1312, "{file} ’as a checksum line that cannot be read: edited by hand, or damaged"),
    (1313, "{file} don’t match its checksum line (crc32 {sum}, the line says {line}): edited by hand without removing the line, or damaged"),
    (1314, "it could not be set aside, so changes be refused"),
    (1315, "naught be written in this mode"),
    (1316, "the file be not damaged (it may be a newer program’s), so it be left alone"),
    (1317, "{most} damaged copies be kept already; remove them to let one more be kept"),
    (1318, "the patch file could not be read, so it be left alone"),
    (1319, "it would not be read again ({why}); the last good file be kept"),
    (1320, "{file} be larger than {bytes} bytes"),
    (1321, "{file} ’as another address or session for {line}"),
    (1322, "{file} could not be written: {why}, arr"),
    (1323, "{system} says domain {domain}; this engine stays on {ours} (--ptp-domain), arr"),
    (1324, "{system} asks for a heartbeat only every {interval} s, an’ a registry may drop the engine in between. Once one ’as, the engine sends one every 5 s"),
    (1325, "now {system}, afore {before}. The engine may have been moved; its routes an’ sends be as they were"),
    (1326, "Arr! the registry {registry} refuses this engine ({status})"),
    (1327, "the registry {registry} refuses {many} o’ {all} entries: {entries} ({status})"),
    (1328, "the registry {registry} refuses {many} o’ {all} entries: {entries} an’ {more} more ({status})"),
    (1329, "Arr! Controllers there do not see it"),
    (1330, "Controllers there see it as it was afore"),
    (1331, "Arr! Controllers there do not see them"),
    (1332, "Controllers there see them as they were afore"),
    (1333, "Controllers there do not see them, or see them as they were afore"),
    (1334, "The registry’s own log says why"),
    (1335, "The engine be registered with {registry} now, an’ ’as not sent it there either"),
    (1336, "The engine be registered with {registry} now, an’ ’as not sent them there either"),
    (1337, "{clock} leads too, arr"),
    (1338, "{clock} says it leads, an’ gives no time"),
    (1339, "a name ’as no control characters"),
    (1340, "a name ’as at most {most} characters"),
    (1341, "a seas o’ the network needs a name"),
    (1342, "it be brought over already"),
    (1343, "Arr! no such stream"),
    (1344, "not one device sends a stream o’ this name"),
    (1345, "The files o’ this engine be fixed"),
    (1346, "the order be too long"),
    (1347, "Arr! the two networks need different names"),
    (1348, "the two times be further apart now than was shown: look again"),
    (1349, "this be not asked any more"),
    (1350, "too many streams be kept: remove one first"),
    (1351, "two networks be joined already"),
    (1352, "{used} o’ {most} in use"),
    (1353, "the stream ’as {channels} channels"),
    (1354, "the name be longer than {most} bytes"),
    (1355, "Arr! the name holds a control character"),
    (1356, "the label be longer than {most} bytes"),
    (1357, "Arr! the label holds a control character"),
    (1358, "the identity be longer than {most} bytes"),
    (1359, "Arr! the identity holds a control character"),
    (1360, "the stream be longer than {most} bytes"),
    (1361, "Arr! the stream holds a control character"),
    (1362, "the output be longer than {most} bytes"),
    (1363, "Arr! the output holds a control character"),
    (1364, "the input be longer than {most} bytes"),
    (1365, "Arr! the input holds a control character"),
    (1366, "the device be longer than {most} bytes"),
    (1367, "Arr! the device holds a control character"),
    (1368, "the unit be longer than {most} bytes"),
    (1369, "Arr! the unit holds a control character"),
    (1370, "the model be longer than {most} bytes"),
    (1371, "Arr! the model holds a control character"),
    (1372, "the id be longer than {most} bytes"),
    (1373, "Arr! the id holds a control character"),
    (1374, "the encoding be longer than {most} bytes"),
    (1375, "Arr! the encoding holds a control character"),
    (1376, "the input device be longer than {most} bytes"),
    (1377, "Arr! the input device holds a control character"),
    (1378, "the output’s name be empty"),
    (1379, "the input’s name be empty"),
    (1380, "Arr! the location holds a control character (a newline, a tab, ...)"),
    (1381, "the location be only spaces"),
    (1382, "the location be longer than {most} bytes"),
    (1383, "the description be longer than {most} bytes"),
    (1384, "Arr! too many subscriptions (at most {most})"),
    (1385, "Arr! no output {output}"),
    (1386, "Arr! no subscription or send {id}"),
    (1387, "the stream name be empty"),
    (1388, "Arr! output {output} appears twice in the map"),
    (1389, "Arr! bad channel {channel}"),
    (1390, "Arr! bad id {id}"),
    (1391, "too many sends (at most {most}, {unicast} o’ them to unicast addresses)"),
    (1392, "Arr! no input {input}"),
    (1393, "Arr! a send takes 1 to {most} sources"),
    (1394, "another send ’as this name"),
    (1395, "the inputs be already set"),
    (1396, "the outputs be already set"),
    (1397, "the outputs an’ inputs be the hardware device’s, fixed (only a virtual card’s be set)"),
    (1398, "Arr! too many routes in one take (at most {most})"),
    (1399, "output {output} be named twice in one take"),
    (1400, "the stream named for output {output} ’as no name a stream may have"),
    (1401, "output {output} no longer plays what it did when the take was made up; naught was changed"),
    (1402, "{address} be not a group or address a send may use"),
    (1403, "the port be 0"),
    (1404, "the patch be pinned (--pinned): the patch file decides, an’ changes be refused"),
    (1405, "Arr! this engine serves no PTP clock (--no-serve or --send-own-clock), so its clock cannot be pinned"),
    (1406, "Arr! the patch could not be saved"),
    (1407, "the trusted-leader list be refused"),
    (1408, "{channels, plural, one {\"{stream}\" be over this device’s limit: no room for its audio: {channels} channel be used here, which take {needs} MB, an’ {free} o’ its {most} MB for received audio be free} other {\"{stream}\" be over this device’s limit: no room for its audio: {channels} channels be used here, which take {needs} MB, an’ {free} o’ its {most} MB for received audio be free}}"),
    (1409, "{used} o’ {most} Dante output blocks in use"),
    (1410, "Arr! the Dante output blocks carry {most} different sources already, the most"),
    (1411, "there would be {blocks} Dante output blocks, an’ this engine sends {most}: remove {over} first, or let another engine send them"),
    (1412, "the Dante output blocks would carry {sources} different sources, an’ this engine receives {most} for them: take {over} away first, or let another engine send them"),
    (1413, "the audio o’ the Dante output blocks' sources would take {needs} MB, an’ this engine ’as {most} MB for it: use fewer o’ their channels, or let another engine send the blocks"),
    (1414, "{block} carries the other {source}, the one at {address}: take that away there first, or give one o’ the two another name"),
    (1415, "Arr! the Dante output blocks could not be saved"),
    (1416, "there be no such Dante output block"),
    (1417, "the Dante output block ’as no channel {channel}"),
    (1418, "a Dante output block ’as 1 to {most} channels, not {channels}"),
    (1419, "a Dante output block ’as 1, 2, 4 or 8 channels, not {channels}"),
    (1420, "the delay be 5 or 10 ms, not {delay}"),
    (1421, "the chain be not one that can be: 1 to {most} engines, each once, one primary at most"),
    (1422, "it ’as a block already: {block}"),
    (1423, "it announces no device ID, so it could not be told from another o’ its name"),
    (1424, "the stream’s name be empty, too long or not text"),
    (1425, "the stream’s description be empty, too long or not text"),
    (1426, "another device ’as that name by now"),
    (1427, "Arr! Looking for other blocks first ({seconds} s)"),
    (1428, "these be another system’s blocks ({system}): to take them, remove the blocks here first"),
    (1429, "{source} be not announced from there"),
    (1430, "it ’as another address, session or number for {block}, which never change"),
    (1431, "its counts o’ changes be out o’ range"),
    (1432, "it ’as no blocks"),
    (1433, "it be longer than {most} bytes"),
    (1434, "another block ’as the address o’ {block} too: remove one o’ the two first"),
    (1435, "{computer} carries the Dante output blocks: add it there, arr"),
    (1436, "{address} carries the Dante output blocks ({block}): add it there. When that engine be off for good, its blocks be forgotten here within five minutes"),
    (1437, "{address} sends them, an’ one engine does: stop it there first, or switch it off"),
    (1438, "one engine carries the Dante output blocks, {computer}, an’ no document changes that"),
    (1439, "one engine carries the Dante output blocks: add them on the one that be to"),
    (1440, "this engine ’as no seas o’ the network address"),
    (1441, "Arr! this engine carries no Dante output blocks"),
    (1442, "a block’s name be 1 to {most} bytes o’ text"),
    (1443, "a channel’s label be up to {most} bytes o’ text, without a comma or a line break"),
    (1444, "a name like {name} be taken: Dante Controller would list the two alike. Give the block another name"),
    (1445, "{used} o’ {most} Dante output blocks on {computer}. Add a conductor, or put the block on another engine"),
    (1446, "{used} o’ {most} Dante output channels on {computer}. Add a conductor, or put the block on another engine"),
    (1447, "it be the home o’ {blocks}: give them another home first"),
    (1448, "it be the only engine that can carry {blocks}: add another first"),
    (1449, "{computer} cannot send now: it ’as no PTP clock, or no wired seas o’ the network"),
    (1450, "no engine ’as room for {block} an’ its sources, though those below it went silent"),
    (1451, "version {version} o’ the Dante output blocks be not known here"),
    (1452, "Arr! no Dante output block was added"),
    (1453, "Arr! no Dante output block was taken over"),
    (1454, "the chain o’ the Dante output blocks was not changed"),
    (1455, "the order o’ the Dante output blocks was not changed"),
    (1456, "Arr! who carries the Dante output blocks was not changed"),
    (1457, "Arr! the Dante output blocks were not changed"),
    (1458, "Arr! the Dante output block was not changed"),
    (1459, "Arr! the Dante output block was not removed"),
    (1460, "{block} channel {channel} was not changed, arr"),
    (1461, "{block} channel {channel} was not labelled, arr"),
    (1462, "Arr! channel {channel} was not labelled"),
    (1463, "{block} was not given another delay, arr"),
    (1464, "{block} was not given another home, arr"),
    (1465, "{block} was not renamed, arr"),
    (1466, "a document o’ the Dante output blocks from another computer was not taken"),
    (1467, "a document o’ the Dante output blocks from {computer} was not taken"),
    (1468, "a document o’ the Dante output blocks from {computer} from {address} was not taken"),
    (1469, "{computer} did not take this engine’s Dante output blocks"),
    (1470, "Arr! subscription \"{name}\": added"),
    (1471, "Arr! subscription \"{name}\": removed"),
    (1472, "Arr! subscription \"{name}\": source set"),
    (1473, "Arr! subscription \"{name}\": channels mapped"),
    (1474, "Arr! subscription \"{name}\": enabled"),
    (1475, "Arr! subscription \"{name}\": disabled"),
    (1476, "Arr! subscription \"{name}\": renamed"),
    (1477, "Arr! subscription \"{name}\": second path added"),
    (1478, "Arr! subscription \"{name}\": second path removed"),
    (1479, "Arr! subscription \"{name}\": delay set"),
    (1480, "Arr! subscription \"{name}\": address set"),
    (1481, "Arr! subscription \"{name}\": in the patch file"),
    (1482, "Arr! send \"{name}\": added"),
    (1483, "Arr! send \"{name}\": removed"),
    (1484, "Arr! send \"{name}\": source set"),
    (1485, "Arr! send \"{name}\": channels mapped"),
    (1486, "Arr! send \"{name}\": enabled"),
    (1487, "Arr! send \"{name}\": disabled"),
    (1488, "Arr! send \"{name}\": renamed"),
    (1489, "Arr! send \"{name}\": second path added"),
    (1490, "Arr! send \"{name}\": second path removed"),
    (1491, "Arr! send \"{name}\": delay set"),
    (1492, "Arr! send \"{name}\": address set"),
    (1493, "Arr! send \"{name}\": in the patch file"),
    (1494, "Arr! PTP leader changed from {from} to {to}"),
    (1495, "Arr! clock role set to automatic (by quality), was automatic (by quality)"),
    (1496, "Arr! clock role set to automatic (by quality), was pinned primary"),
    (1497, "Arr! clock role set to automatic (by quality), was pinned backup"),
    (1498, "Arr! clock role set to pinned primary (priority1 {priority}), was automatic (by quality)"),
    (1499, "Arr! clock role set to pinned primary (priority1 {priority}), was pinned primary"),
    (1500, "Arr! clock role set to pinned primary (priority1 {priority}), was pinned backup"),
    (1501, "Arr! clock role set to pinned backup (priority1 {priority}), was automatic (by quality)"),
    (1502, "Arr! clock role set to pinned backup (priority1 {priority}), was pinned primary"),
    (1503, "Arr! clock role set to pinned backup (priority1 {priority}), was pinned backup"),
    (1504, "Arr! IGMP querier: not looked for. Check IGMP snooping on the switch"),
    (1505, "Arr! Multicast: PTP received"),
    (1506, "Arr! Multicast: no PTP from another device received yet"),
    (1507, "Cable: seas o’ the network interface not read"),
    (1508, "Arr! Network: Wi-Fi. Use a cable"),
    (1509, "Cable: no link. Check cable an’ switch"),
    (1510, "Arr! Cable: speed not known"),
    (1511, "Cable: {speed} Mbit/s. Use a port an’ cable o’ 1 Gbit/s"),
    (1512, "Arr! Cable: {speed} Mbit/s; energy saving (EEE) not read. Switch it off at the switch"),
    (1513, "Arr! PTP clock: not read yet"),
    (1514, "Arr! PTP clock: leader"),
    (1515, "Arr! PTP clock: locked to the leader"),
    (1516, "PTP clock: not locked. Check the leader an’ the seas o’ the network"),
    (1517, "PTP clock: free-runnin’, no leader. Check the clock settings"),
    (1518, "Arr! PTP clock: none runs"),
    (1519, "Arr! Sound output: no device. Connect or choose one"),
    (1520, "Arr! Sound card: stands still. Check the sound device"),
    (1521, "Arr! Sound card: runs"),
    (1522, "Arr! Sound card: not known whether it runs"),
    (1523, "Patch file: not saved. Check the disk an’ the file’s rights"),
    (1524, "Patch file: read-only. Changes be lost at a restart"),
    (1525, "Arr! Patch file: pinned"),
    (1526, "Arr! Patch file: saved"),
    (1527, "Arr! Patch file: no save since the start"),
    (1528, "Discovery: this device be not announced. Check the seas o’ the network"),
    (1529, "Arr! Discovery: devices found"),
    (1530, "Arr! Discovery: no other device found"),
    (1531, "Arr! Message address: none set"),
    (1532, "Arr! Message address: not tried"),
    (1533, "Arr! for the Dante output blocks, {source}"),
    (1534, "not played: {from} sends to its address ({group}:{port}), an’ the device that sent {source} be found at another address"),
    (1535, "not played: {from} sends to its address ({group}:{port}), an’ it be another device than the one that sent {source}"),
    (1536, "not played: {from} sends to its address ({group}:{port}), an’ naught says that it be {source}"),
    (1537, "not played: {from} be one o’ several that sends to its address ({group}:{port}), an’ naught tells which be {source}"),
    (1538, "not played yet: {from} sends to its address ({group}:{port}), an’ naught says yet that it be {source}; played once it ’as sent for {seconds} s, if no other name be announced there"),
    (1539, "not played: {other} be announced at its address too, an’ naught tells which o’ them sends"),
    (1540, "not played: its address was {other}'s afore, an’ naught tells which o’ them sends"),
    (1541, "not played: {source} be announced from another address, {from}, which sends, an’ naught tells whether it be the same device"),
    (1542, "not played: {from} sends to its addresses, an’ be not the one that sent {source}"),
    (1543, "{from} an’ others send to {source}'s address, an’ naught tells which o’ them be {source}: none be played"),
    (1544, "{source}'s address was {other}'s afore: which o’ them sends there now cannot be told: not played"),
    (1545, "another {source} be announced, at {group}:{port} by {from}; staying at the address o’ its description"),
    (1546, "{other} be announced at its address too; playin’ on"),
    (1547, "{source} be announced by {by}, for {for}"),
    (1548, "{source} be announced by {by}, for {for}: not followed"),
    (1549, "played by its address: {name} be announced there"),
    (1550, "Arr! back to {group}:{port}"),
    (1551, "Arr! moved to {group}:{port}"),
    (1552, "Arr! joining it as it was described"),
    (1553, "all its channels be sent"),
    (1554, "Arr! joined on PTP"),
    (1555, "another unit ’as the name"),
    (1556, "a unit that cannot be told to be the same ’as the name"),
    (1557, "Arr! unit replaced"),
    (1558, "Arr! not told to be its own"),
    (1559, "Arr! what was not told to be its own plays no more"),
    (1560, "its device be announced from another address: joining it again"),
    (1561, "naught speaks against what plays"),
    (1562, "Arr! changing over to its device at {address}"),
    (1563, "Arr! receiving again after {seconds} s"),
    (1564, "missing for {seconds} s: joining again, an’ every {every} s while it stays missing"),
    (1565, "Arr! silent at every address with this name: trying each in turn, at most every {seconds} s"),
    (1566, "its sender sends {now} channels now, afore {before}: check what plays, they may have moved"),
    (1567, "channel {channels} be not sent now: playin’ the others"),
    (1568, "channels {channels} be not sent now: playin’ the others"),
    (1569, "held: no room for its audio: {channels} channels be used here"),
    (1570, "held: no room for its audio: {channels} channel be used here"),
    (1571, "Arr! resyncing: {resyncs} resyncs in the last 10 s"),
    (1572, "Arr! path {path} down"),
    (1573, "Arr! path {path} back"),
    (1574, "Arr! path {path} down: what it brings disagrees with path {other}"),
    (1575, "path {path} down: another sender, {from}, be on it"),
    (1576, "format mismatch: {channels} channels, at most {most} be received"),
    (1577, "Arr! format mismatch: {rate} Hz"),
    (1578, "format mismatch: channel {channel} o’ {channels}"),
    (1579, "Arr! now subscribed to {source} (was {before})"),
    (1580, "{most} announcements be held: new ones be not looked at until some go"),
    (1581, "Arr! not received"),
    (1582, "Arr! not switched on"),
    (1583, "set again with naught changed, {seconds} s after the last time: not joined again"),
    (1584, "set again with naught changed, {seconds} s after the last time: not opened again"),
    (1585, "set again with naught changed: joined again (a short break)"),
    (1586, "set again with naught changed: opened again (a short break)"),
    (1587, "Arr! timed by PTP domain {domain}"),
    (1588, "Arr! timed by its own clock"),
    (1589, "timed by its own clock, high latency: the seas o’ the network be not wired, an’ the start options allow that"),
    (1590, "timed by its own clock: a send to a unicast address be packet-timed, wired or not"),
    (1591, "unsupported format: {encoding} at {rate} Hz, {frames} frames a packet; only L24 at 48000 Hz, 48 frames a packet be sent"),
    (1592, "conflict: another origin announces a stream at {group}:{port}; not sent until another address be picked or that one goes"),
    (1593, "input {input} be picked an’ the input device ’as {inputs} inputs"),
    (1594, "{from} already sends to {block}'s address: not sent beside it, arr"),
    (1595, "{from} sends {block}: this ’ere computer stands by"),
    (1596, "{from} sends {block} too: one o’ the two gives way"),
    (1597, "{from} sends to {block}'s address no more, arr"),
    (1598, "{from} sends to {block}'s address too: {block} goes on, arr"),
    (1599, "Arr! failed"),
    (1600, "Arr! trying again every {seconds} s"),
    (1601, "listening whether some scallywag else sends to {group}"),
    (1602, "Arr! opening again at {group}:{port}"),
    (1603, "opening again on the same session an’ group"),
    (1604, "Arr! opening to {group}:{port}"),
    (1605, "sendin’ to {group}:{port}"),
    (1606, "Arr! renamed \"{name}\" (was \"{before}\")"),
    (1607, "Arr! now sent to {group}:{port} (was {was}:{was_port})"),
    (1608, "Arr! now carries inputs [{inputs}]"),
    (1609, "Arr! inputs {inputs}, was {before}"),
    (1610, "send \"{send}\" goes to {to}, for the session from {session}, while it be open"),
    (1611, "Arr! send \"{send}\" to {to} ended"),
    (1612, "the session from {session} be no longer open"),
    (1613, "Arr! the session from {session} set its keep-alive to {time} ms, past the {most} s a send to a phone needs"),
    (1614, "Arr! the session from {session} turned its keep-alive off, which a send to a phone needs"),
    (1615, "send \"{send}\" in the patch file goes to the unicast address {group}:{port}; such a send be only an AES70 session’s, so it be dropped (the next save leaves it out)"),
    (1616, "send \"{send}\" switched off: it would now send the sound device’s input; switch it on to send that"),
    (1617, "send \"{send}\" switched off: with no virtual card it would send the sound device’s input (a microphone, say), which no soul switched on; switch it on to send that"),
    (1618, "send \"{send}\" takes input {input}, which be back"),
    (1619, "send \"{send}\" takes input {input}, which be kept in the patch, missing"),
    (1620, "\"{source}\" channel {channel} on output {output} be back"),
    (1621, "\"{source}\" channel {channel} on output {output} be kept in the patch, missing"),
    (1622, "made the default send \"{send}\" o’ inputs [{inputs}] to {group}:{port}"),
    (1623, "Arr! dropout: {length} without audio from {since}"),
    (1624, "{packets, plural, one {Arr! 1 packet received} other {Arr! {packets} packets received}}"),
    (1625, "{lost} lost, {late} late, {reordered} reordered, arr"),
    (1626, "{resyncs, plural, one {1 fine resync} other {{resyncs} fine resyncs}}"),
    (1627, "Arr! no dropouts"),
    (1628, "{dropouts, plural, one {Arr! 1 dropout} other {Arr! {dropouts} dropouts}}"),
    (1629, "{length} without audio in all, arr"),
    (1630, "the last {dropouts}, {length}, not said afore, the latest from {since}"),
    (1631, "{packets, plural, one {Arr! 1 packet not received (the sender may have restarted)} other {Arr! {packets} packets not received (the sender may have restarted)}}"),
    (1632, "{packets, plural, one {1 fine packet lost} other {{packets} fine packets lost}}"),
    (1633, "{packets, plural, one {Arr! 1 packet lost by then} other {Arr! {packets} packets lost by then}}"),
    (1634, "{packets} too late to play, arr"),
    (1635, "Arr! the sender restarted (its packet numbers jumped)"),
    (1636, "Arr! the sender restarted"),
    (1637, "Arr! until it stopped receiving"),
    (1638, "an’ the playout resynced"),
    (1639, "Arr! while its packets arrived"),
    (1640, "{dropouts, plural, one {Arr! 1 more dropout since the last such line} other {Arr! {dropouts} more dropouts since the last such line}}"),
    (1641, "Arr! the latest from {since}"),
    (1642, "Arr! stopped receiving after {seconds} s"),
    (1643, "Arr! once more since the last such line"),
    (1644, "{times} more times since the last such line, arr"),
    (1645, "it stopped receiving once more, not said afore"),
    (1646, "it stopped receiving {times} more times, not said afore"),
    (1647, "Arr! removed: since the engine started"),
    (1648, "the engine be stopping: since it started"),
    (1649, "naught o’ it be played, though its packets arrive"),
    (1650, "naught o’ it be played, though its packets arrive, once more"),
    (1651, "naught o’ {streams} streams be played, though their packets arrive: {names}"),
    (1652, "naught o’ {streams} more streams be played, though their packets arrive: {names}"),
    (1653, "all {streams} streams be played again, after {length}: {names}"),
    (1654, "all {streams} streams be played again, or received no more, after {length}: {names}"),
    (1655, "the last o’ {streams} streams be played again, after {length}: {names}"),
    (1656, "the last o’ {streams} streams be played again, or received no more, after {length}: {names}"),
    (1657, "the last {left} o’ {streams} streams be played again, after {length}: {names}"),
    (1658, "the last {left} o’ {streams} streams be played again, or received no more, after {length}: {names}"),
    (1659, "{back, plural, one {1 o’ {streams} streams be played again; {left} be not: {names}} other {{back} o’ {streams} streams be played again; {left} be not: {names}}}"),
    (1660, "{back, plural, one {1 o’ {streams} streams be played again, or received no more; {left} be not: {names}} other {{back} o’ {streams} streams be played again, or received no more; {left} be not: {names}}}"),
    (1661, "{back, plural, one {1 o’ {streams} streams be played again; 1 be not: {names}} other {{back} o’ {streams} streams be played again; 1 be not: {names}}}"),
    (1662, "{back, plural, one {1 o’ {streams} streams be played again, or received no more; 1 be not: {names}} other {{back} o’ {streams} streams be played again, or received no more; 1 be not: {names}}}"),
    (1663, "Arr! output {output} ({name}): \"{source}\" channel {channel}, was \"{was}\" channel {before}"),
    (1664, "output {output} ({name}): \"{source}\" channel {channel}, was naught"),
    (1665, "output {output} ({name}): naught, was \"{was}\" channel {before}"),
    (1666, "{routes, plural, one {Arr! took 1 route} other {Arr! took {routes} routes}}"),
    (1667, "{routes, plural, one {Arr! took 1 route (Undo)} other {Arr! took {routes} routes (Undo)}}"),
    (1668, "{routes, plural, one {Arr! took 1 route (NMOS channel map)} other {Arr! took {routes} routes (NMOS channel map)}}"),
    (1669, "{routes, plural, one {Arr! took 1 route ({set})} other {Arr! took {routes} routes ({set})}}"),
    (1670, "Arr! set {set} saved"),
    (1671, "Arr! set {set} deleted"),
    (1672, "Arr! saved"),
    (1673, "Arr! kept in memory only (--read-only)"),
    (1674, "naught be changed"),
    (1675, "an’ the patch be saved again"),
    (1676, "runnin’ on patch.toml.previous in its place, so the last change may be lost"),
    (1677, "naught be written in this mode, so the damaged file be left where it be"),
    (1678, "the damaged file be kept as {file}"),
    (1679, "Arr! there was no file to set aside"),
    (1680, "Arr! but the patch could not be saved again"),
    (1681, "Arr! so the next start reads patch.toml.previous again"),
    (1682, "Arr! the damaged file could not be set aside"),
    (1683, "so it be left alone an’ changes be refused"),
    (1684, "Arr! the patch file could not be read"),
    (1685, "Arr! starting with an empty patch that takes changes"),
    (1686, "the bad file be kept as {file}"),
    (1687, "the bad file be kept as {file} an’ {other}"),
    (1688, "starting with an empty patch an’ leaving the file alone"),
    (1689, "changes be refused"),
    (1690, "naught be written in this mode (changes be kept in memory only, or refused when pinned)"),
    (1691, "Arr! the patch file was changed since Anyway Route wrote it"),
    (1692, "it be read as it be, an’ the next save writes a fresh checksum line"),
    (1693, "the patch file be version {version}; read as version {now}, with no sends, an’ written so with the next save (the old file be kept as patch.toml.previous)"),
    (1694, "the patch file be version {version}; read as version {now}, with the clock role automatic, an’ written so with the next save (the old file be kept as patch.toml.previous)"),
    (1695, "something already exists at patch.toml.v{version}, so the version {version} bytes be not copied there"),
    (1696, "an’ with the first save the version {version} bytes be copied, once, to patch.toml.v{version}"),
    (1697, "the patch file be version {version} now, which an Anyway Route afore 0.1.0-beta.7 don’t read"),
    (1698, "The file as it was be kept as {file}. To go back to an older Anyway Route: stop this one, copy {copy} over patch.toml, an’ start the older one; changes made since be lost"),
    (1699, "The file as it was be not kept: there be {files} older ones beside it"),
    (1700, "the sends switched off below be still on in the file, an’ be switched off at the next start too"),
    (1701, "Arr! the default send could not be saved"),
    (1702, "it be made at the next start that can save"),
    (1703, "Arr! the default send could not be made"),
    (1704, "Arr! the new patch could not be saved"),
    (1705, "the engine be now named \"{name}\" (was \"{before}\"); saved"),
    (1706, "the engine’s location be now \"{location}\" (was none); saved"),
    (1707, "the engine’s location be now \"{location}\" (was \"{before}\"); saved"),
    (1708, "the engine’s location was cleared (was \"{before}\"); saved"),
    (1709, "the streams object’s label be now \"{label}\""),
    (1710, "the device object’s label be now \"{label}\""),
    (1711, "the engine object’s label be now \"{label}\""),
    (1712, "the sound device be now \"{device}\", as the program was told; saved"),
    (1713, "the sound input device be now \"{device}\", as the program was told; saved"),
    (1714, "the sound device ’as {outputs} outputs; saved"),
    (1715, "the sound input device ’as {inputs} inputs; saved"),
    (1716, "the sound card be now the system’s virtual sound card: {outputs} outputs an’ {inputs} inputs, set from the routing page or over AES70; saved"),
    (1717, "the sound card be now a null virtual card (no sound in or out o’ the machine): {outputs} outputs an’ {inputs} inputs, set from the routing page or over AES70; saved"),
    (1718, "the sound card be used up to its output {output}: routes on its others be gone"),
    (1719, "{device}: another device o’ that name be here in its place (a spare, or the same one in another socket): what be routed to it plays on that"),
    (1720, "the sound output {device} be not offered: no more than {most} with {channels} channels be, an’ the others be there or in use"),
    (1721, "Arr! output {output} added (\"{name}\"); saved"),
    (1722, "Arr! input {input} added (\"{name}\"); saved"),
    (1723, "output {output} be now named \"{name}\" (was \"{before}\"); saved"),
    (1724, "input {input} be now named \"{name}\" (was \"{before}\"); saved"),
    (1725, "Arr! output {output} removed; saved"),
    (1726, "Arr! input {input} removed; saved"),
    (1727, "the place o’ {computer} (device {device}) be to be taken: looking for it on the seas o’ the network"),
    (1728, "the place be not taken"),
    (1729, "the place be not taken: that computer be still there, at {address}; naught be changed"),
    (1730, "Arr! it could not be saved"),
    (1731, "PTP step held accepted: by {by} ms, domain {domain}; the clock follows the leader’s time from now on"),
    (1732, "Arr! trusted PTP leaders: off, the best clock heard leads"),
    (1733, "trusted PTP leaders: only {clocks} may lead (an’ this engine’s own clock)"),
    (1734, "trusted PTP leaders: on with no clock listed, only this engine’s own clock may lead"),
    (1735, "Arr! from {file}"),
    (1736, "RAVENNA sessions be not looked for"),
    (1737, "RAVENNA: {sessions} sessions found, the most this engine holds: any more be not listed"),
    (1738, "Arr! RAVENNA: {sessions} sessions found, fewer than the {most} this engine holds again"),
    (1739, "Arr! discovery could not start"),
    (1740, "Arr! virtual card made again: {outputs} outputs"),
    (1741, "Arr! virtual card made again with {outputs} outputs"),
    (1742, "Arr! virtual card made again: {inputs} inputs"),
    (1743, "Arr! virtual card opened: {inputs} inputs"),
    (1744, "Arr! virtual card opened again: {inputs} inputs"),
    (1745, "Arr! output device lost"),
    (1746, "Arr! input device lost"),
    (1747, "Arr! output device opened: {outputs} outputs"),
    (1748, "Arr! output device opened again: {outputs} outputs"),
    (1749, "Arr! output device opened"),
    (1750, "Arr! output device opened again"),
    (1751, "Arr! input device opened: {inputs} inputs"),
    (1752, "Arr! input device opened again: {inputs} inputs"),
    (1753, "Arr! the outputs could not be saved"),
    (1754, "Arr! the inputs could not be saved"),
    (1755, "Arr! the engine recovered from a fault"),
    (1756, "Arr! the engine recovered from a fault while withdrawing the sends"),
    (1757, "Arr! while closing the send; it was withdrawn"),
    (1758, "while closing the send, an’ again withdrawing it"),
    (1759, "Arr! sends timed by PTP wait for it"),
    (1760, "{home} an’ {other} be joined by this ’ere computer"),
    (1761, "{home} an’ {other} be no longer joined"),
    (1762, "Dante output blocks be carried by {computer}"),
    (1763, "Arr! a document from another computer"),
    (1764, "Arr! a document from {computer}"),
    (1765, "Arr! a document from {computer} from {address}"),
    (1766, "{block} be for another unit"),
    (1767, "{block} was changed on both computers, arr"),
    (1768, "{block} added, arr"),
    (1769, "{block} added, {channels} channels: silent until something be routed to it"),
    (1770, "{block} added, {channels} channel: silent until something be routed to it"),
    (1771, "{block}: delay to Dante {delay} ms, arr"),
    (1772, "{before} renamed {block}, arr"),
    (1773, "{block} channel {channel}: no label, arr"),
    (1774, "{block} channel {channel} labelled {label}, arr"),
    (1775, "{block} channel {channel}: {source} channel {its}, arr"),
    (1776, "{block} channel {channel}: naught"),
    (1777, "{block}: its home be {home}"),
    (1778, "{block} channel {channel}: {source} be the one at {address} now, was the one at {was}"),
    (1779, "{block}: set up in Dante Controller, as a person said, arr"),
    (1780, "{block}: to be set up in Dante Controller, arr"),
    (1781, "{changes} more changes, arr"),
    (1782, "two devices be named {source}: this be the one at {address}"),
    (1783, "the chain o’ the Dante output blocks be {computers}"),
    (1784, "the chain o’ the Dante output blocks be {computers} an’ {more} more"),
    (1785, "the order o’ the Dante output blocks be {blocks}"),
    (1786, "the order o’ the Dante output blocks be {blocks} an’ {more} more"),
    (1787, "{computer} takes over {blocks}, arr"),
    (1788, "{computer} takes over {blocks} an’ {more} more"),
    (1789, "{computer} takes over: it was the home o’ every Dante output block it can carry"),
    (1790, "{block} takes the place o’ one below it"),
    (1791, "the Dante output blocks be rebalanced: each goes to its home, or where it fits best"),
    (1792, "Arr! Renamed: was {name}"),
    (1793, "Arr! Another unit answers to {name}. Check its subscription"),
    (1794, "{name}: not here, arr"),
    (1795, "Arr! By name only: check"),
    (1796, "Arr! opened late"),
    (1797, "{block} removed, arr"),
    (1798, "its packets come too late for a delay o’ {delay} ms; how late be not measured yet"),
    (1799, "its packets come too late for a delay o’ {delay} ms now an’ then: look at the seas o’ the network between it an’ this ’ere computer"),
    (1800, "its packets come up to {late} ms late, too late for any delay: its sender sends late (an old one may), or the seas o’ the network between it an’ this ’ere computer holds it"),
    (1801, "about {share} % o’ its audio comes too late for a delay o’ {delay} ms; how late be not measured yet"),
    (1802, "less than 1 % o’ its audio comes too late for a delay o’ {delay} ms; how late be not measured yet"),
    (1803, "about {share} % o’ its audio comes too late for a delay o’ {delay} ms now an’ then: look at the seas o’ the network between it an’ this ’ere computer"),
    (1804, "less than 1 % o’ its audio comes too late for a delay o’ {delay} ms now an’ then: look at the seas o’ the network between it an’ this ’ere computer"),
    (1805, "about {share} % o’ its audio be lost on its way: look at the seas o’ the network between it an’ this ’ere computer"),
    (1806, "less than 1 % o’ its audio be lost on its way: look at the seas o’ the network between it an’ this ’ere computer"),
    (1807, "the packets o’ {block} from {from} be {late} ms late, an’ a Dante receiver plays none o’ them: look at that computer’s seas o’ the network an’ its load"),
    (1808, "{source} be sent with fewer channels than be used here: channels {channels} an’ {last} be not there, an’ the outputs on it be silent. Its channels may have moved up: check what the others play"),
    (1809, "{from} sends to {source}'s address, an’ naught says that it be {source}: not played"),
    (1810, "channels {channels} an’ {last} be not sent now: playin’ the others"),
    (1811, "starting with an empty patch that takes changes; the bad file be kept as {file}"),
    (1812, "starting with an empty patch that takes changes; the bad file be kept as {file} an’ {other}"),
    (1813, "Arr! played again, after {length}"),
    (1814, "{file} don’t read ({why}): which output the Speakers were be not known"),
    (1815, "this ’ere computer ’as a new identity, device ID {device}; what it had be kept as *.afore-place"),
    (1816, "this ’ere computer ’as taken the place o’ device {device}; what it had be kept as *.afore-place"),
    (1817, "Arr! the place taken in {file} could not be carried out"),
    (1818, "Arr! the next start tries again"),
    (1819, "the file o’ this ’ere computer’s place, {file}, don’t read"),
    (1820, "whether its place was taken be not known from it"),
    (1821, "the place be not taken: it could not be saved"),
    (1822, "no soul can be heard at its address"),
    (1823, "{send}: its thread did not end within {time} ms an’ was left behind; the send can go on without it"),
    (1824, "{send}: the thread left behind ’as ended, after {seconds} s"),
    (1825, "the rules {rules} o’ the Dante output blocks be not known here"),
];

/// The languages built in, by tag.
pub const LANGUAGES: &[(&str, &[(u16, &str)])] = &[
    ("en-x-pirate", EN_X_PIRATE),
];

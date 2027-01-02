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
    // alert_spare_back
    Message {
        number: 1095,
        places: &[
            Place { name: "output", kind: Kind::Name, how: How::Plain, list: false },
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
    // alert_profile_ordinary
    Message {
        number: 1105,
        places: &[
        ],
    },
    // alert_more
    Message {
        number: 1106,
        places: &[
            Place { name: "more", kind: Kind::Count, how: How::Plain, list: false },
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
    // alert_unit_was
    Message {
        number: 1114,
        places: &[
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
    // alert_lines_elsewhere
    Message {
        number: 1166,
        places: &[
            Place { name: "computer", kind: Kind::Name, how: How::Plain, list: false },
        ],
    },
    // alert_lines_unheard
    Message {
        number: 1167,
        places: &[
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
    // alert_line_removed
    Message {
        number: 1179,
        places: &[
            Place { name: "blocks", kind: Kind::Name, how: How::Plain, list: true },
        ],
    },
    // alert_lines_by_document
    Message {
        number: 1180,
        places: &[
            Place { name: "computer", kind: Kind::Name, how: How::Plain, list: false },
        ],
    },
    // alert_lines_by_another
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
    // alert_lines_other_id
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
    // alert_order_two
    Message {
        number: 1193,
        places: &[
            Place { name: "ours", kind: Kind::Name, how: How::Plain, list: true },
            Place { name: "by", kind: Kind::Name, how: How::Plain, list: false },
            Place { name: "theirs", kind: Kind::Name, how: How::Plain, list: true },
        ],
    },
    // alert_order_overtaken
    Message {
        number: 1194,
        places: &[
            Place { name: "before", kind: Kind::Name, how: How::Plain, list: true },
            Place { name: "steps", kind: Kind::Count, how: How::Plain, list: false },
            Place { name: "now", kind: Kind::Name, how: How::Plain, list: true },
        ],
    },
    // alert_line_changed_twice
    Message {
        number: 1195,
        places: &[
            Place { name: "block", kind: Kind::Name, how: How::Plain, list: false },
        ],
    },
    // alert_line_chose
    Message {
        number: 1196,
        places: &[
            Place { name: "computer", kind: Kind::Name, how: How::Plain, list: false },
        ],
    },
    // alert_line_another_chose
    Message {
        number: 1197,
        places: &[
        ],
    },
    // alert_line_settle
    Message {
        number: 1198,
        places: &[
        ],
    },
    // alert_lines_by_document_at
    Message {
        number: 1199,
        places: &[
            Place { name: "computer", kind: Kind::Name, how: How::Plain, list: false },
            Place { name: "address", kind: Kind::Literal, how: How::Plain, list: false },
        ],
    },
    // alert_lines_by_others
    Message {
        number: 1200,
        places: &[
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
    // history_again
    Message {
        number: 1218,
        places: &[
        ],
    },
    // history_another_engine_of_the_chain_is_to
    Message {
        number: 1219,
        places: &[
        ],
    },
    // history_by_a_controller
    Message {
        number: 1220,
        places: &[
        ],
    },
    // history_by_the_engine
    Message {
        number: 1221,
        places: &[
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
    (1095, "{output}, and the first one is back"),
    (1096, "not played, with no room for their audio: {streams} (all streams together may take {memory} MB: use fewer of their channels here, or switch off others)"),
    (1097, "not played, with no room for their audio: {streams} and {more} more (all streams together may take {memory} MB: use fewer of their channels here, or switch off others)"),
    (1098, "playing in part, with no room for the audio of all the channels chosen: {streams}"),
    (1099, "playing in part, with no room for the audio of all the channels chosen: {streams} and {more} more"),
    (1100, "the most is taken by {streams}"),
    (1101, "not played: {streams} (it plays {most} streams: switch off or remove {over} for them to play)"),
    (1102, "not played: {streams} and {more} more (it plays {most} streams: switch off or remove {over} for them to play)"),
    (1103, "not sent: {streams} (it sends {most}: switch off or remove {over} for them to be sent)"),
    (1104, "not sent: {streams} and {more} more (it sends {most}: switch off or remove {over} for them to be sent)"),
    (1105, "or start it with --profile ordinary"),
    (1106, "and {more} more"),
    (1107, "If it is the same device, route {stream} to the channel"),
    (1108, "If it is the right one, press It is the right one at the block, in Dante out"),
    (1109, "route the right one to the channel"),
    (1110, "{a} and {b} are both announced at one address, and nothing tells which of them sends: not played"),
    (1111, "{plays} plays, which no announcement gives, and {sends} sends too, which {stream} is announced from"),
    (1112, "a unit with no known ID at {address}, session {session}"),
    (1113, "device {id} at {address}"),
    (1114, "was"),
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
    (1166, "{computer} sends to the Dante devices"),
    (1167, "and nothing is heard from it: switch it on, look there, or add this engine under Engines, in Dante out on the page"),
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
    (1179, "{blocks} removed"),
    (1180, "by a document from {computer}"),
    (1181, "by a document from another computer"),
    (1182, "on {blocks}"),
    (1183, "on {blocks} and {more} more"),
    (1184, "If it is the right one, press It is the right one at the block, in Dante out; if not, route the right one"),
    (1185, "by that computer's ID, which is not this one's (it was set up again, or the folder is a copy): add this engine under Engines, in Dante out on the page"),
    (1186, "{clocks}"),
    (1187, "{stream} is announced at {a}:{a_port} and at {b}:{b_port} now, and nothing is received at the address it was set to"),
    (1188, "Another system has a Dante output block named like {block} too, at {address}"),
    (1189, "two blocks of this system are named like {block}, at {a} and {b}: they were named on two engines that were apart. Rename one"),
    (1190, "the copy before it is used, and no block can be changed"),
    (1191, "which devices the Dante output blocks carry is not saved"),
    (1192, "after a restart another one of the same name may be taken for one of them"),
    (1193, "the order of blocks was changed on two computers while they were apart. It is {ours}; {by} chose {theirs}. Choose again"),
    (1194, "the order of blocks was {before} here; a document more than {steps} changes ahead came, and it is {now} now. Look whether that is right, and choose again"),
    (1195, "{block} was changed on two engines while they were apart. It carries"),
    (1196, "{computer} chose"),
    (1197, "another computer chose"),
    (1198, "Route any channel of it again, as it should be, to settle it"),
    (1199, "by a document from {computer} from {address}"),
    (1200, "by another computer's document"),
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
    (1218, "again"),
    (1219, "another engine of the chain is to send it: this one stands by"),
    (1220, "by a controller"),
    (1221, "by the engine"),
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
    (1095, "{output}, an’ the first one be back"),
    (1096, "not played, with no room for their audio: {streams} (all streams together may take {memory} MB: use fewer o’ their channels here, or switch off others)"),
    (1097, "not played, with no room for their audio: {streams} an’ {more} more (all streams together may take {memory} MB: use fewer o’ their channels here, or switch off others)"),
    (1098, "playin’ in part, with no room for the audio o’ all the channels chosen: {streams}"),
    (1099, "playin’ in part, with no room for the audio o’ all the channels chosen: {streams} an’ {more} more"),
    (1100, "the most be taken by {streams}"),
    (1101, "Arr! not played: {streams} (it plays {most} streams: switch off or remove {over} for them to play)"),
    (1102, "not played: {streams} an’ {more} more (it plays {most} streams: switch off or remove {over} for them to play)"),
    (1103, "Arr! not sent: {streams} (it sends {most}: switch off or remove {over} for them to be sent)"),
    (1104, "not sent: {streams} an’ {more} more (it sends {most}: switch off or remove {over} for them to be sent)"),
    (1105, "Arr! or start it with --profile ordinary"),
    (1106, "an’ {more} more"),
    (1107, "If it be the same device, route {stream} to the channel"),
    (1108, "If it be the right one, press It is the right one at the block, in Dante out"),
    (1109, "Arr! route the right one to the channel"),
    (1110, "{a} an’ {b} be both announced at one address, an’ naught tells which o’ them sends: not played"),
    (1111, "{plays} plays, which no announcement gives, an’ {sends} sends too, which {stream} be announced from"),
    (1112, "Arr! a unit with no known ID at {address}, session {session}"),
    (1113, "Arr! device {id} at {address}"),
    (1114, "Arr! was"),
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
    (1166, "{computer} sends to the Dante devices, arr"),
    (1167, "an’ naught be heard from it: switch it on, look there, or add this engine under Engines, in Dante out on the page"),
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
    (1179, "{blocks} removed, arr"),
    (1180, "Arr! by a document from {computer}"),
    (1181, "Arr! by a document from another computer"),
    (1182, "Arr! on {blocks}"),
    (1183, "on {blocks} an’ {more} more"),
    (1184, "If it be the right one, press It is the right one at the block, in Dante out; if not, route the right one"),
    (1185, "by that computer’s ID, which be not this one’s (it was set up again, or the folder be a copy): add this engine under Engines, in Dante out on the page"),
    (1186, "{clocks}"),
    (1187, "{stream} be announced at {a}:{a_port} an’ at {b}:{b_port} now, an’ naught be received at the address it was set to"),
    (1188, "Another system ’as a Dante output block named like {block} too, at {address}"),
    (1189, "two blocks o’ this system be named like {block}, at {a} an’ {b}: they were named on two engines that were apart. Rename one"),
    (1190, "the copy afore it be used, an’ no block can be changed"),
    (1191, "which devices the Dante output blocks carry be not saved"),
    (1192, "after a restart another one o’ the same name may be taken for one o’ them"),
    (1193, "the order o’ blocks was changed on two computers while they were apart. It be {ours}; {by} chose {theirs}. Choose again"),
    (1194, "the order o’ blocks was {before} here; a document more than {steps} changes ahead came, an’ it be {now} now. Look whether that be right, an’ choose again"),
    (1195, "{block} was changed on two engines while they were apart. It carries, arr"),
    (1196, "{computer} chose, arr"),
    (1197, "Arr! another computer chose"),
    (1198, "Route any channel o’ it again, as it should be, to settle it"),
    (1199, "Arr! by a document from {computer} from {address}"),
    (1200, "by another computer’s document"),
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
    (1218, "Arr! again"),
    (1219, "another engine o’ the chain be to send it: this one stands by"),
    (1220, "Arr! by a controller"),
    (1221, "Arr! by the engine"),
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
];

/// The languages built in, by tag.
pub const LANGUAGES: &[(&str, &[(u16, &str)])] = &[
    ("en-x-pirate", EN_X_PIRATE),
];

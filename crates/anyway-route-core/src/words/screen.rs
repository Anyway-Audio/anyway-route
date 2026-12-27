// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

//! Made from words/*.json by scripts/words.sh: change those, not this.

pub const DANTE_HEAD_DEVICE: &str = "Device";
pub const DANTE_HEAD_NAME: &str = "In Dante Controller";
pub const DANTE_HEAD_SOUND: &str = "Sound";
pub const DANTE_SOUND_SENT: &str = "sent";
pub const DANTE_SOUND_NONE: &str = "nothing routed";
pub const DANTE_ONCE: &str = "Once, in Dante Controller";
pub const DANTE_STEP_MODE: &str = "Open Device View of {device}, tab AES67 Config: set AES67 Mode to Enabled";
pub const DANTE_STEP_PREFIX: &str = "Same tab: set RTP Multicast Address Prefix to {prefix}";
pub const DANTE_STEP_LINK_ONE: &str = "Routing: subscribe channel 1 of {device} to {name}";
pub const DANTE_STEP_LINK: &str = "Routing: subscribe channels 1 to {last} of {device} to {name}";
pub const DANTE_STEP_LINK_TWO: &str = "Routing: subscribe channels 1 and 2 of {device} to {name}";
pub const DANTE_THEN: &str = "Then route to {device} in the matrix.";
pub const DANTE_HELP: &str = "No AES67 Config tab, or no sound? Help";
pub const DANTE_ADD: &str = "Send to a Dante device";
pub const DANTE_CHANNELS: &str = "Channels";
pub const DANTE_ADD_PRESS: &str = "Add";
pub const DANTE_REMOVE: &str = "Remove";
pub const DANTE_SENT_FROM: &str = "Sent from {computer}: keep it on";
pub const DANTE_WILL_SEND: &str = "{computer} will send: keep it on";
pub const DANTE_DELAY: &str = "Delay";
pub const DANTE_DELAY_ASK: &str = "Change the delay to {ms} ms for every Dante device here? They are silent for a moment.";
pub const DANTE_REMOVE_ASK: &str = "Remove {device}? It goes silent. To add it again you need Dante Controller again.";
pub const DANTE_REMOVE_SPARE_ASK: &str = "Remove {device} from this computer? The other computer goes on sending to it.";
pub const DANTE_CARRY_HERE: &str = "Send from this computer";
pub const DANTE_CARRY_ON: &str = "Send from {computer}";
pub const DANTE_NO_DEVICE: &str = "No Dante device found";
pub const DANTE_NO_OTHER: &str = "No other Dante device found";
pub const DANTE_FULL: &str = "All {most} places are in use";
pub const DANTE_LOOKING: &str = "Checking the network, up to 35 s";
pub const DANTE_ELSEWHERE: &str = "{computer} already sends to Dante devices ({name}): add it there. If that computer is gone for good, wait five minutes.";

/// By tag, then by key.
pub const LANGUAGES: &[(&str, &[(&str, &str)])] = &[
    ("en-x-pirate", &[
        ("dante_head_device", "Vessel"),
        ("dante_head_name", "In Dante Controller"),
        ("dante_head_sound", "Cannon fire"),
        ("dante_sound_sent", "fired across"),
        ("dante_sound_none", "nothin’ loaded"),
        ("dante_once", "Once, in Dante Controller"),
        ("dante_step_mode", "Spy the Device View of {device}, tab AES67 Config: hoist AES67 Mode to Enabled"),
        ("dante_step_prefix", "Same tab, matey: set RTP Multicast Address Prefix to {prefix}"),
        ("dante_step_link_one", "Routing: shackle channel 1 of {device} to {name}"),
        ("dante_step_link", "Routing: shackle channels 1 to {last} of {device} to {name}"),
        ("dante_step_link_two", "Routing: shackle channels 1 and 2 of {device} to {name}"),
        ("dante_then", "Then chart yer course to {device} in the matrix."),
        ("dante_help", "No AES67 Config tab, or silent as the deep? Help"),
        ("dante_add", "Fire at a Dante vessel"),
        ("dante_channels", "Channels"),
        ("dante_add_press", "Bring aboard"),
        ("dante_remove", "Overboard"),
        ("dante_sent_from", "Sent from {computer}: keep her afloat"),
        ("dante_will_send", "{computer} will be sendin’: keep her afloat"),
        ("dante_delay", "Delay"),
        ("dante_delay_ask", "Change the delay to {ms} ms for every Dante vessel here? They fall silent for a moment."),
        ("dante_remove_ask", "Throw {device} overboard? It goes silent. To bring it back ye need Dante Controller again."),
        ("dante_remove_spare_ask", "Throw {device} off this ship? The other ship goes on sendin’ to it."),
        ("dante_carry_here", "Send from this computer"),
        ("dante_carry_on", "Send from {computer}"),
        ("dante_no_device", "No Dante vessel on the horizon"),
        ("dante_no_other", "No other Dante vessel on the horizon"),
        ("dante_full", "All {most} berths be taken"),
        ("dante_looking", "Scannin’ the horizon, up to 35 s"),
        ("dante_elsewhere", "{computer} already fires at Dante vessels ({name}): add it there. If that ship be sunk for good, wait five minutes."),
    ]),
];

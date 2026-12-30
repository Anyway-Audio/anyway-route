// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

//! Made from words/*.json by scripts/words.sh: change those, not this.

pub const DANTE_SAME_TAB: &str = "Same tab";
pub const DANTE_RESTART: &str = "(restart if asked)";
pub const DANTE_LINK_TWO: &str = "{device}, channels 1 and 2";
pub const DANTE_LINK_TO: &str = "subscribe to the same channels of {name}";
pub const DANTE_HELP: &str = "Help";
pub const DANTE_STARTING: &str = "Starting";
pub const DANTE_CARRY_HERE: &str = "Send from this computer";
pub const DANTE_LOOKING: &str = "Checking the network, up to 35 s";
pub const DANTE_ANOTHER_ENGINE: &str = "another engine";
pub const DANTE_NOT_REPORTED: &str = "whether the receiver plays it is not reported";
pub const DANTE_SENT_BY: &str = "{computer} sends it";
pub const DANTE_ENGINE_AWAY: &str = "{computer} is not reachable: what is sent is not known";
pub const DANTE_ENGINE_NO_CLOCK: &str = "{computer} has no PTP clock";
pub const DANTE_SENT: &str = "Sent";
pub const DANTE_SENT_NOTHING: &str = "Sent, silent: nothing is routed to it yet";
pub const DANTE_CHANNEL_SILENT: &str = "Channel {channel} is silent: {why}";
pub const DANTE_CHANNEL_DOUBT: &str = "Channel {channel}: {why}";
pub const DANTE_SIZE: &str = "{channels} ch";
pub const DANTE_TWO: &str = "{a} and {b}";
pub const DANTE_MORE: &str = "{a} and {count} more";
pub const DANTE_LIMITS: &str = "Dante out: {blocks} of {most} blocks, {channels} of {most_channels} ch";
pub const DANTE_TAKE_OVER_ASK: &str = "{computer} sends {blocks} from now on, at the same addresses. Each is silent for about {ms} ms.";
pub const DANTE_TAKE_OVER_ONE: &str = "{computer} sends {blocks} from now on, at the same address. It is silent for about {ms} ms.";
pub const DANTE_REBALANCE_ASK: &str = "Move blocks back to their homes, and the rest to where they fit best? Each block that moves is silent for about {ms} ms.";
pub const DANTE_MOVE_ASK: &str = "{lower} go silent so {name} can play.";
pub const DANTE_MOVE_ONE: &str = "{lower} goes silent so {name} can play.";
pub const DANTE_HINT: &str = "Top blocks are kept first when engines go offline.";
pub const DANTE_HOME_IS: &str = "home {home}";
pub const DANTE_HOME_SENT_BY: &str = "home {home} · sent by {computer}";
pub const DANTE_OFFLINE: &str = "offline";
pub const DANTE_CANNOT_SEND: &str = "cannot send now";
pub const DANTE_SENDS_COUNT: &str = "sends {count}";
pub const DANTE_UPDATE: &str = "{computer} runs an older version: update it for Dante out";
pub const DANTE_ALL_FULL: &str = "Every engine is full. Add a conductor, or remove a block.";
pub const DANTE_NOT_IN_CHAIN: &str = "{computer} is not among the engines that send these blocks";
pub const DANTE_OTHER_SYSTEM: &str = "{computer} has Dante output blocks of its own, apart from these";
pub const DANTE_EACH_CHANNEL: &str = "Each channel of the receiver";
pub const DANTE_SUBSCRIBE: &str = "subscribe to a channel of {name}";
pub const DANTE_LABEL_IS: &str = "{label} = {name}, channel {channel}";
pub const DANTE_FLOWS: &str = "A Dante device takes few AES67 flows: each block it takes from is one (an Ultimo takes 2). One block takes one of {most} places on {computer}, whatever its size.";
pub const DANTE_REMOVE_BLOCK_ASK: &str = "Remove {name}? Its receivers go silent. A new block has another address: subscribe them again in Dante Controller.";
pub const PAGE_PRESS_LOCKED: &str = "Press LOCKED to edit";
pub const PAGE_SHOW: &str = "Show";
pub const PAGE_RECEIVE: &str = "Receive";
pub const PAGE_SEND: &str = "Send";
pub const PAGE_LEVEL_SENT: &str = "Level sent";
pub const PAGE_PLAYS: &str = "plays";
pub const PAGE_NOT_CONFIRMED: &str = "not confirmed";
pub const PAGE_FAULT: &str = "fault";
pub const PAGE_SAME_DEVICE: &str = "same device";
pub const PAGE_APPS: &str = "Apps";
pub const PAGE_NOT_FOUND: &str = "Not found";
pub const PAGE_STREAM_NOT_FOUND: &str = "the stream is not found on the network";

/// By tag, then by key.
pub const LANGUAGES: &[(&str, &[(&str, &str)])] = &[
    ("en-x-pirate", &[
        ("dante_same_tab", "Same tab, matey"),
        ("dante_restart", "(careen her if asked)"),
        ("dante_link_two", "{device}, channels 1 and 2"),
        ("dante_link_to", "shackle to the same channels of {name}"),
        ("dante_help", "Help"),
        ("dante_starting", "Weighin’ anchor"),
        ("dante_carry_here", "Send from this computer"),
        ("dante_looking", "Scannin’ the horizon, up to 35 s"),
        ("dante_another_engine", "another ship"),
        ("dante_not_reported", "whether the receiver plays it, no lookout has said"),
        ("dante_sent_by", "{computer} fires it"),
        ("dante_engine_away", "{computer} be beyond hail: what is fired is not known"),
        ("dante_engine_no_clock", "{computer} has no PTP clock"),
        ("dante_sent", "Fired"),
        ("dante_sent_nothing", "Fired, silent: nothin’ be loaded yet"),
        ("dante_channel_silent", "Channel {channel} be silent: {why}"),
        ("dante_channel_doubt", "Channel {channel}: {why}"),
        ("dante_size", "{channels} ch"),
        ("dante_two", "{a} and {b}"),
        ("dante_more", "{a} and {count} more"),
        ("dante_limits", "Dante out: {blocks} of {most} blocks, {channels} of {most_channels} ch"),
        ("dante_take_over_ask", "{computer} fires {blocks} from now on, at the same addresses. Each falls silent for about {ms} ms."),
        ("dante_take_over_one", "{computer} fires {blocks} from now on, at the same address. It falls silent for about {ms} ms."),
        ("dante_rebalance_ask", "Sail blocks back to their home ports, and the rest to where they fit best? Each block that moves falls silent for about {ms} ms."),
        ("dante_move_ask", "{lower} fall silent so {name} can fire."),
        ("dante_move_one", "{lower} falls silent so {name} can fire."),
        ("dante_hint", "Top blocks be saved first when ships go down."),
        ("dante_home_is", "home port {home}"),
        ("dante_home_sent_by", "home port {home} · fired by {computer}"),
        ("dante_offline", "sunk"),
        ("dante_cannot_send", "cannot fire now"),
        ("dante_sends_count", "fires {count}"),
        ("dante_update", "{computer} sails under an older version: refit her for Dante out"),
        ("dante_all_full", "Every hold be full. Add a conductor, or throw a block overboard."),
        ("dante_not_in_chain", "{computer} be not in the fleet that fires these blocks"),
        ("dante_other_system", "{computer} has Dante output blocks of her own, apart from these"),
        ("dante_each_channel", "Each channel of the receiver"),
        ("dante_subscribe", "shackle to a channel of {name}"),
        ("dante_label_is", "{label} = {name}, channel {channel}"),
        ("dante_flows", "A Dante vessel takes few AES67 flows: each block it takes from be one (an Ultimo takes 2). One block takes one of {most} berths on {computer}, whatever its size."),
        ("dante_remove_block_ask", "Throw {name} overboard? Its receivers fall silent. A new block has another address: shackle them again in Dante Controller."),
        ("page_press_locked", "Press LOCKED to take the helm"),
        ("page_show", "Spy"),
        ("page_receive", "Catch"),
        ("page_send", "Fire"),
        ("page_level_sent", "Roar o’ the guns"),
        ("page_plays", "sings"),
        ("page_not_confirmed", "no word back"),
        ("page_fault", "foul wind"),
        ("page_same_device", "same ship"),
        ("page_apps", "Shipmates"),
        ("page_not_found", "Lost at sea"),
        ("page_stream_not_found", "the stream be nowhere on the horizon"),
    ]),
];

// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

//! Made from words/*.json by scripts/words.sh: change those, not this.

pub const DANTE_NOT_ADDED: &str = "not added";
pub const DANTE_FOUND_BY: &str = "{other} finds it on the network, {computer} does not";
pub const DANTE_CHANNEL_ONE: &str = "1 channel";
pub const DANTE_CHANNELS: &str = "{channels} channels";
pub const DANTE_ADD_PRESS: &str = "Add";
pub const DANTE_REMOVE: &str = "Remove";
pub const DANTE_FIRST: &str = "Set up each device once. After that, choose its sound in the matrix.";
pub const DANTE_CONTROLLER: &str = "In Dante Controller";
pub const DANTE_SENDS_STREAM: &str = "Sends it a stream named {name}";
pub const DANTE_DONE: &str = "Done";
pub const DANTE_TO_DO: &str = "To do";
pub const DANTE_SILENT: &str = "Silent";
pub const DANTE_YOU: &str = "You, once only";
pub const DANTE_SAME_TAB: &str = "Same tab";
pub const DANTE_RESTART: &str = "(restart if asked)";
pub const DANTE_LINK_ONE: &str = "{device}, channel 1";
pub const DANTE_LINK_TWO: &str = "{device}, channels 1 and 2";
pub const DANTE_LINK: &str = "{device}, channels 1 to {last}";
pub const DANTE_LINK_TO: &str = "subscribe to the same channels of {name}";
pub const DANTE_LINK_TO_ONE: &str = "subscribe to channel 1 of {name}";
pub const DANTE_HAVE_DONE: &str = "I have done this";
pub const DANTE_NO_CHECK: &str = "Route cannot check it.";
pub const DANTE_HELP: &str = "Help";
pub const DANTE_FROM_THEN: &str = "From then on";
pub const DANTE_MATRIX: &str = "Choose its sound in the matrix, not in Dante Controller";
pub const DANTE_SENDS: &str = "{computer} sends it {sources}";
pub const DANTE_SENDS_FROM: &str = "{computer} sends it {sources} from {device}";
pub const DANTE_SENDS_NOTHING: &str = "{computer} sends it silence: nothing is chosen yet";
pub const DANTE_CHANGE: &str = "Change it in the matrix, not in Dante Controller. No sound?";
pub const DANTE_CHOOSE: &str = "Choose its sound in the matrix.";
pub const DANTE_SEE: &str = "See the steps";
pub const DANTE_HIDE: &str = "Hide the steps";
pub const DANTE_SILENCE_MISSING: &str = "{computer} sends it silence: {source} does not arrive";
pub const DANTE_SILENCE_MISSING_ON: &str = "{computer} sends it silence on channel {channel}: {source} does not arrive";
pub const DANTE_SILENCE: &str = "{computer} sends it silence";
pub const DANTE_SILENCE_ON: &str = "{computer} sends it silence on channel {channel}";
pub const DANTE_NO_CLOCK: &str = "{computer} sends it silence: it has no PTP clock";
pub const DANTE_START_ON: &str = "{source} is off. Start it on {device}, or choose another sound in the matrix.";
pub const DANTE_CHECK_ON: &str = "Check {device} and its network, or choose another sound in the matrix.";
pub const DANTE_CHECK: &str = "Check the device that sends it, and its network, or choose another sound in the matrix.";
pub const DANTE_STAYS: &str = "Nothing to do in Dante Controller.";
pub const DANTE_ANOTHER: &str = "Another device is called {device} now. If it is the replacement, it needs the steps too.";
pub const DANTE_GONE: &str = "{device} is not found on the network.";
pub const DANTE_BY_ANOTHER: &str = "Another computer sends to it";
pub const DANTE_STARTING: &str = "Starting";
pub const DANTE_UNREACHABLE: &str = "{computer} is not reachable: what it sends is not known";
pub const DANTE_KEEP_ON: &str = "The matrix sends to Dante through {computer}: keep it on.";
pub const DANTE_DELAY: &str = "Delay to Dante";
pub const DANTE_DELAY_ASK: &str = "Change the delay to {ms} ms for every Dante device here? They are silent for a moment.";
pub const DANTE_REMOVE_ASK: &str = "Remove {device}? It goes silent. To add it again you need Dante Controller again.";
pub const DANTE_REMOVE_SPARE_ASK: &str = "Remove {device} from the copy on {computer}? What is sent stays as it is.";
pub const DANTE_REMOVED_ON: &str = "Removed on {other}. {computer} has a copy yet: remove that too.";
pub const DANTE_CARRY_HERE: &str = "Send from this computer";
pub const DANTE_CARRY_ON: &str = "Send from {computer}";
pub const DANTE_NO_DEVICE: &str = "No Dante device found";
pub const DANTE_NO_OTHER: &str = "No other Dante device found";
pub const DANTE_FULL: &str = "All {most} places are in use";
pub const DANTE_LOOKING: &str = "Checking the network, up to 35 s";
pub const DANTE_ELSEWHERE: &str = "{computer} already sends to Dante devices ({name}): add it there. If that computer is gone for good, wait five minutes.";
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
pub const APP_OTHER_NOW: &str = "Not done: {device} answers there now, not {was}. Look again.";
pub const APP_CONNECTED_ANEW: &str = "Not done: {device} has connected again since. Look again.";
pub const APP_ELSEWHERE_NOW: &str = "A device with the same ID is now at another address: {address}. If it is the same, plan again.";
pub const APP_RENAMED_NOW: &str = "{device} answers here now, with the ID of {was}. If it is the same device, plan again.";
pub const APP_ONLY_FOUND: &str = "It was found on the network and is not saved. It leaves the list by itself.";
pub const APP_NO_ROUTES: &str = "This device takes no routes. Only Anyway Route engines do.";
pub const APP_OTHER_NETWORK: &str = "It is on another network. Join that network to use it.";
pub const APP_NO_ANSWER: &str = "The device does not answer. Is it on, and on this network?";
pub const APP_GONE: &str = "This device is not in the list any more.";
pub const APP_NOT_ASKED: &str = "The question could not be shown. Tap again.";
pub const APP_PINNED: &str = "{device} is pinned: its patch file decides, not this app.";
pub const APP_LOCKED: &str = "Another controller has locked {device}. Unlock it there first.";
pub const APP_VIEWER: &str = "You may only look at {device}. A change needs an operator.";
pub const APP_DANTE: &str = "A Dante device is set up in Dante Controller.";
pub const APP_TOO_LONG: &str = "That is too long: 255 bytes at most.";
pub const APP_NO_SQUARE: &str = "This square is not there any more.";
pub const APP_NOT_OUR_CODE: &str = "This is not the code of an Anyway engine.";
pub const APP_NEWER_CODE: &str = "This code is from a newer engine. Update this app.";
pub const APP_CODE_NOWHERE: &str = "This code gives no address this phone can reach.";
pub const APP_CODE_SILENT: &str = "{device} did not answer at any address in its code. Is this phone on its network?";
pub const APP_CODE_SILENT_ONE: &str = "The engine did not answer at any address in its code. Is this phone on its network?";
pub const APP_PAIR_ELSEWHERE: &str = "This phone cannot reach that address. Is it on the engine’s network?";
pub const APP_MORE: &str = "{count} more";
pub const APP_FEWER: &str = "Fewer";
pub const APP_CLOCK: &str = "Clock";
pub const APP_CLOCK_LEADS: &str = "Leads";
pub const APP_CLOCK_FOLLOW: &str = "Follow it";
pub const APP_CLOCK_OFF: &str = "Off by";
pub const APP_CLOCK_ON_THEIR_OWN: &str = "On their own";
pub const APP_CLOCK_IDLE: &str = "Run no clock now";
pub const APP_CLOCK_SILENT: &str = "Do not say";
pub const APP_CLOCK_IN_STEP: &str = "Everyone is in step";
pub const APP_CLOCK_REPORT_IN_STEP: &str = "All {count} that report are in step";
pub const APP_CLOCK_REPORT_ONE_IN_STEP: &str = "The one that reports is in step";
pub const APP_CLOCK_SOME_IN_STEP: &str = "{count} of {all} in step";
pub const APP_CLOCK_ALL_FOLLOW: &str = "All follow {leader}";
pub const APP_CLOCK_ONLY: &str = "Only {device} runs a clock";
pub const APP_CLOCK_LEADER: &str = "{device} leads";
pub const APP_CLOCK_NOBODY_NAMED: &str = "Nobody says which clock they follow";
pub const APP_CLOCK_NOTHING: &str = "No device says anything of its clock";
pub const APP_CLOCK_NONE_RUNS: &str = "No clock runs here now";
pub const APP_CLOCK_NONE_KNOWN: &str = "No running clock is known here";
pub const APP_CLOCK_RIVALS: &str = "{count} clocks lead at once";
pub const APP_CLOCK_RIVALS_LINE: &str = "There must be only one. Most often two devices do not hear each other: look at the network and at firewalls.";
pub const APP_CLOCK_SEVERAL: &str = "{count} separate clocks are in use";
pub const APP_CLOCK_SEVERAL_LINE: &str = "Devices on different clocks can drift apart.";
pub const APP_CLOCK_OUT_ONE: &str = "{device} is not in step";
pub const APP_CLOCK_OUT_MORE: &str = "{device} and {count} more are not in step";
pub const APP_CLOCK_NOBODY: &str = "Nobody leads";
pub const APP_CLOCK_NOBODY_LINE: &str = "Each device runs on its own time.";
pub const APP_CLOCK_HEARS_ONE: &str = "{device} hears no clock";
pub const APP_CLOCK_HEARS: &str = "{device} and {count} more hear no clock";
pub const APP_CLOCK_AWAY_ONE: &str = "{device} does not answer. Its clock is not known.";
pub const APP_CLOCK_AWAY: &str = "{device} and {count} more do not answer. Their clocks are not known.";
pub const APP_CLOCK_MUTE_ONE: &str = "{device} does not report its clock.";
pub const APP_CLOCK_MUTE: &str = "{device} and {count} more do not report their clocks.";
pub const APP_CLOCK_WHOSE_ONE: &str = "{device} does not say which clock it follows.";
pub const APP_CLOCK_WHOSE: &str = "{device} and {count} more do not say which clock they follow.";
pub const APP_CLOCK_WHICH_ONE: &str = "{device} leads, but does not say as which clock.";
pub const APP_CLOCK_WHICH: &str = "{device} and {count} more lead, but do not say as which clocks.";
pub const APP_CLOCK_LOCKED: &str = "Locked";
pub const APP_CLOCK_LOCKED_UNNAMED: &str = "Locked, but does not say to which clock";
pub const APP_CLOCK_UNLOCKED: &str = "Hears the clock, but is not locked";
pub const APP_CLOCK_ALONE: &str = "Hears no clock, runs on its own time";
pub const APP_CLOCK_OFF_UNKNOWN: &str = "not said";
pub const APP_CLOCK_NOT_SAID: &str = "Does not report its clock";
pub const APP_CLOCK_DANTE: &str = "Dante device: does not report its clock";
pub const APP_CLOCK_NO_ANSWER: &str = "Does not answer";
pub const APP_CLOCK_UNNAMED: &str = "A clock without a name";
pub const APP_CLOCK_NUMBERED: &str = "Clock {identity}";
pub const APP_CLOCK_DOMAIN: &str = "Domain {domain}";
pub const APP_CLOCK_REFERENCE: &str = "Locked to a time reference.";
pub const APP_CLOCK_REFERENCE_LOST: &str = "Has lost its time reference, and runs on.";
pub const APP_CLOCK_SOURCE_UNSAID: &str = "Does not say where it takes its time from.";
pub const APP_CLOCK_ACCURACY: &str = "Says it is right to within {within}.";
pub const APP_CLOCK_BEST: &str = "Best clock here.";
pub const APP_CLOCK_BEST_SAID: &str = "Best of those that say how good they are.";
pub const APP_CLOCK_SET: &str = "Set to lead.";
pub const APP_CLOCK_NOT_TOLD: &str = "Does not say how good it is.";
pub const APP_CLOCK_PHONE: &str = "This phone needs no clock. It plays what arrives.";

/// By tag, then by key.
pub const LANGUAGES: &[(&str, &[(&str, &str)])] = &[
    ("en-x-pirate", &[
        ("dante_not_added", "not aboard"),
        ("dante_found_by", "{other} spies it, {computer} does not"),
        ("dante_channel_one", "1 channel"),
        ("dante_channels", "{channels} channels"),
        ("dante_add_press", "Bring aboard"),
        ("dante_remove", "Overboard"),
        ("dante_first", "Rig each vessel once. After that, choose its cannon fire in the matrix."),
        ("dante_controller", "In Dante Controller"),
        ("dante_sends_stream", "Fires it a stream named {name}"),
        ("dante_done", "Done, aye"),
        ("dante_to_do", "To do"),
        ("dante_silent", "Hushed"),
        ("dante_you", "Ye, once only"),
        ("dante_same_tab", "Same tab, matey"),
        ("dante_restart", "(careen her if asked)"),
        ("dante_link_one", "{device}, channel 1"),
        ("dante_link_two", "{device}, channels 1 and 2"),
        ("dante_link", "{device}, channels 1 to {last}"),
        ("dante_link_to", "shackle to the same channels of {name}"),
        ("dante_link_to_one", "shackle to channel 1 of {name}"),
        ("dante_have_done", "I be done with this"),
        ("dante_no_check", "Route cannot spy it."),
        ("dante_help", "Help"),
        ("dante_from_then", "From then on"),
        ("dante_matrix", "Choose its cannon fire in the matrix, not in Dante Controller"),
        ("dante_sends", "{computer} fires it {sources}"),
        ("dante_sends_from", "{computer} fires it {sources} from {device}"),
        ("dante_sends_nothing", "{computer} sends it silence: nothin’ be loaded yet"),
        ("dante_change", "Change it in the matrix, not in Dante Controller. Silent as the deep?"),
        ("dante_choose", "Choose its cannon fire in the matrix."),
        ("dante_see", "Spy the steps"),
        ("dante_hide", "Stow the steps"),
        ("dante_silence_missing", "{computer} sends it silence: {source} never made port"),
        ("dante_silence_missing_on", "{computer} sends it silence on channel {channel}: {source} never made port"),
        ("dante_silence", "{computer} sends it silence"),
        ("dante_silence_on", "{computer} sends it silence on channel {channel}"),
        ("dante_no_clock", "{computer} sends it silence: she has no PTP clock"),
        ("dante_start_on", "{source} be off. Fire it up on {device}, or choose another in the matrix."),
        ("dante_check_on", "Hail {device} and its network, or choose another in the matrix."),
        ("dante_check", "Hail the ship that fires it, and its network, or choose another in the matrix."),
        ("dante_stays", "Nothin’ to do in Dante Controller."),
        ("dante_another", "Another vessel be called {device} now. If it be the replacement, it needs the steps too."),
        ("dante_gone", "{device} be not on the horizon."),
        ("dante_by_another", "Another ship fires at it"),
        ("dante_starting", "Weighin’ anchor"),
        ("dante_unreachable", "{computer} be beyond hail: what it fires is not known"),
        ("dante_keep_on", "The matrix fires at Dante through {computer}: keep her afloat."),
        ("dante_delay", "Delay to Dante"),
        ("dante_delay_ask", "Change the delay to {ms} ms for every Dante vessel here? They fall silent for a moment."),
        ("dante_remove_ask", "Throw {device} overboard? It goes silent. To bring it back ye need Dante Controller again."),
        ("dante_remove_spare_ask", "Throw {device} out o’ the copy on {computer}? What be fired stays as it is."),
        ("dante_removed_on", "Thrown overboard on {other}. {computer} has a copy yet: throw that over too."),
        ("dante_carry_here", "Send from this computer"),
        ("dante_carry_on", "Send from {computer}"),
        ("dante_no_device", "No Dante vessel on the horizon"),
        ("dante_no_other", "No other Dante vessel on the horizon"),
        ("dante_full", "All {most} berths be taken"),
        ("dante_looking", "Scannin’ the horizon, up to 35 s"),
        ("dante_elsewhere", "{computer} already fires at Dante vessels ({name}): add it there. If that ship be sunk for good, wait five minutes."),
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
        ("app_other_now", "Belayed: {device} answers there now, not {was}. Look again."),
        ("app_connected_anew", "Belayed: {device} has come alongside anew. Look again."),
        ("app_elsewhere_now", "A ship with the same ID now lies at another berth: {address}. If she be the same, plan again."),
        ("app_renamed_now", "{device} answers here now, wearin’ the ID of {was}. If she be the same ship, plan again."),
        ("app_only_found", "She was spied on the horizon and is in no log. She leaves the list by herself."),
        ("app_no_routes", "This ship takes no orders. Only Anyway Route engines do."),
        ("app_other_network", "She sails another sea. Go there to use her."),
        ("app_no_answer", "No hail from the ship. Is she afloat, and in these waters?"),
        ("app_gone", "This ship is off the charts."),
        ("app_not_asked", "The question went overboard. Tap again."),
        ("app_pinned", "{device} be nailed down: her patch file decides, not this app."),
        ("app_locked", "Another captain has locked {device}. Unlock her there first."),
        ("app_viewer", "Ye may only gaze at {device}. A change needs an operator."),
        ("app_dante", "A Dante vessel is rigged in Dante Controller."),
        ("app_too_long", "Too long a yarn: 255 bytes at most."),
        ("app_no_square", "That square has gone under."),
        ("app_not_our_code", "This be no code of an Anyway engine."),
        ("app_newer_code", "This code hails from a newer engine. Update this app."),
        ("app_code_nowhere", "This code charts no course this phone can sail."),
        ("app_code_silent", "{device} did not answer at any berth in her code. Do ye sail her waters?"),
        ("app_code_silent_one", "The engine did not answer at any berth in her code. Do ye sail her waters?"),
        ("app_pair_elsewhere", "This phone cannot sail to that berth. Is she in the engine’s waters?"),
        ("app_more", "{count} more, arr"),
        ("app_fewer", "Fewer"),
        ("app_clock", "Clock"),
        ("app_clock_leads", "Steers"),
        ("app_clock_follow", "In her wake"),
        ("app_clock_off", "Adrift by"),
        ("app_clock_on_their_own", "Lone sailors"),
        ("app_clock_idle", "No glass runnin’"),
        ("app_clock_silent", "Keep mum"),
        ("app_clock_in_step", "All hands be in step"),
        ("app_clock_report_in_step", "All {count} that report be in step"),
        ("app_clock_report_one_in_step", "The one that reports be in step"),
        ("app_clock_some_in_step", "{count} of {all} be in step"),
        ("app_clock_all_follow", "All hands follow {leader}"),
        ("app_clock_only", "Only {device} keeps a glass"),
        ("app_clock_leader", "{device} be leadin’"),
        ("app_clock_nobody_named", "No soul tells which clock they be followin’"),
        ("app_clock_nothing", "Nary a soul speaks of her clock"),
        ("app_clock_none_runs", "No glass runs aboard"),
        ("app_clock_none_known", "No tickin’ clock be known here"),
        ("app_clock_rivals", "{count} captains steer at once"),
        ("app_clock_rivals_line", "There be room for one alone. Most oft two ships cannot hear each other: look to the network and to firewalls."),
        ("app_clock_several", "{count} glasses run apart"),
        ("app_clock_several_line", "Ships on different glasses can drift apart."),
        ("app_clock_out_one", "{device} be out of step"),
        ("app_clock_out_more", "{device} and {count} more be out of step"),
        ("app_clock_nobody", "No captain aboard"),
        ("app_clock_nobody_line", "Every ship sails by her own glass."),
        ("app_clock_hears_one", "{device} hears no clock, arr"),
        ("app_clock_hears", "{device} and {count} more hear no clock, arr"),
        ("app_clock_away_one", "{device} don’t answer. Its clock be a mystery."),
        ("app_clock_away", "{device} and {count} more don’t answer. Their clocks be a mystery."),
        ("app_clock_mute_one", "{device} keeps quiet about its clock."),
        ("app_clock_mute", "{device} and {count} more keep quiet about their clocks."),
        ("app_clock_whose_one", "{device} don’t say which clock it follows."),
        ("app_clock_whose", "{device} and {count} more don’t say which clock they follow."),
        ("app_clock_which_one", "{device} leads, but don’t say as which clock."),
        ("app_clock_which", "{device} and {count} more lead, but don’t say as which clocks."),
        ("app_clock_locked", "Locked"),
        ("app_clock_locked_unnamed", "Locked, but will not say to which glass"),
        ("app_clock_unlocked", "Hears the bell, but be not locked"),
        ("app_clock_alone", "Hears no bell, sails by her own glass"),
        ("app_clock_off_unknown", "not told"),
        ("app_clock_not_said", "Speaks not of her clock"),
        ("app_clock_dante", "Dante vessel: speaks not of her clock"),
        ("app_clock_no_answer", "Does not answer"),
        ("app_clock_unnamed", "A glass without a name"),
        ("app_clock_numbered", "Glass {identity}"),
        ("app_clock_domain", "Waters {domain}"),
        ("app_clock_reference", "Locked to a true star."),
        ("app_clock_reference_lost", "Has lost her star, and sails on."),
        ("app_clock_source_unsaid", "Don’t say where it gets its time from."),
        ("app_clock_accuracy", "Says she be true to within {within}."),
        ("app_clock_best", "Finest glass here."),
        ("app_clock_best_said", "Finest o’ them that say how fine they be."),
        ("app_clock_set", "Ordered to steer."),
        ("app_clock_not_told", "Will not say how fine she be."),
        ("app_clock_phone", "This spyglass needs no clock. It plays what drifts in."),
    ]),
];

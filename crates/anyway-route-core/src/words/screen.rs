// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

//! Made from words/*.json by scripts/words.sh: change those, not this.

pub const DANTE_SAME_TAB: &str = "Same tab";
pub const DANTE_RESTART: &str = "(restart if asked)";
pub const DANTE_STARTING: &str = "Starting";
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
pub const PAGE_DESCRIBED: &str = "Added by description";
pub const PAGE_STREAM_NOT_FOUND: &str = "the stream is not found on the network";
pub const PAGE_NO_INPUT: &str = "No input";
pub const PAGE_SENDS_SILENCE: &str = "sends silence";
pub const PAGE_NUMBERS_STAY: &str = "No input: silent, channel numbers stay";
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
pub const PAGE_LANGUAGE: &str = "Language";
pub const PAGE_TURNED_OFF: &str = "turned off";
pub const PAGE_THE_STREAM_IS_FOUND_NOT_PLAYING: &str = "the stream is found, not playing yet";
pub const PAGE_TWO_SOURCES_ON_THE_NETWORK_CARRY: &str = "two sources on the network carry its name";
pub const PAGE_ITS_FORMAT_CANNOT_BE_PLAYED_HERE: &str = "its format cannot be played here";
pub const PAGE_THIS_COMPUTER_HAS_NO_SOUND_DEVICE: &str = "this computer has no sound device";
pub const PAGE_NO_OUTPUTS_ARE_GIVEN_TO_IT: &str = "no outputs are given to it";
pub const PAGE_HELD_OVER_THIS_DEVICES_LIMIT: &str = "held: over this device's limit";
pub const PAGE_THE_ENGINE_NO_LONGER_HAS_IT: &str = "the engine no longer has it, or does not take that value";
pub const PAGE_THE_ENGINE_REFUSED_IT_A_BAD: &str = "the engine refused it (a bad name or value)";
pub const PAGE_THE_ENGINE_HAS_NO_ROOM_FOR: &str = "the engine has no room for another subscription";
pub const PAGE_THE_ENGINE_COULD_NOT_SAVE_ITS: &str = "the engine could not save its patch";
pub const PAGE_THE_ENGINE_DOES_NOT_DO_THAT: &str = "the engine does not do that";
pub const PAGE_THE_ENGINES_PATCH_IS_PINNED_OR: &str = "the engine's patch is pinned, or another controller has locked it";
pub const PAGE_THE_ENGINE_DID_NOT_ANSWER_IN: &str = "the engine did not answer in time";
pub const PAGE_THE_ENGINE_DOES_NOT_LET_THIS: &str = "the engine does not let this controller change it";
pub const PAGE_THE_ENGINE_ANSWERED: &str = "the engine answered {other}";
pub const PAGE_THIS_ENGINE_HAS_NOT_BEEN_READ: &str = "this engine has not been read yet; try again in a moment";
pub const PAGE_THIS_ENGINES_STATE_IS_BEING_READ: &str = "this engine's state is being read again; try again in a moment";
pub const PAGE_OUT: &str = "Out";
pub const PAGE_IN: &str = "In";
pub const PAGE_SEND_2: &str = "Send {value}";
pub const PAGE_A_NAME_CANNOT_BE_EMPTY: &str = "a name cannot be empty";
pub const PAGE_A_NAME_CANNOT_HOLD_A_CONTROL: &str = "a name cannot hold a control character";
pub const PAGE_A_NAME_HOLDS_AT_MOST_255: &str = "a name holds at most 255 bytes";
pub const PAGE_A_NAME_HOLDS_AT_MOST_255_2: &str = "a name holds at most 255 characters";
pub const PAGE_THE_MATRIX_MOVED_AS_YOU_PRESSED: &str = "The matrix moved as you pressed. Nothing changed; press again.";
pub const PAGE_THE_STREAM_HAS_NO_NAME: &str = "the stream has no name";
pub const PAGE_THE_STREAMS_NAME_HOLDS_A_CONTROL: &str = "the stream's name holds a control character";
pub const PAGE_THE_STREAMS_NAME_IS_LONGER_THAN: &str = "the stream's name is longer than 255 bytes";
pub const PAGE_THAT_ROUTE_IS_NOT_THERE: &str = "that route is not there";
pub const PAGE_CHANNEL_TAKES_AN_INPUT: &str = "channel {value} takes an input";
pub const PAGE_CHANNELS_TAKE_INPUTS: &str = "channels {value} take inputs";
pub const PAGE_THE_CARD_NO_LONGER_HAS_GIVE: &str = "{which} the card no longer has: give {value} back first{value2}";
pub const PAGE_THAT_SEND_IS_GONE: &str = "that send is gone";
pub const PAGE_THIS_ENGINE_HAS_NO_SUCH_INPUT: &str = "this engine has no such input";
pub const PAGE_NO_SUCH_CHANNEL: &str = "no such channel";
pub const PAGE_A_SEND_CARRIES_AT_MOST_CHANNELS: &str = "a send carries at most {most} channels";
pub const PAGE_A_SEND_NEEDS_AN_INPUT_ON: &str = "a send needs an input on at least one channel";
pub const PAGE_NO_NAME: &str = "(no name)";
pub const PAGE_PRIMARY: &str = "Primary";
pub const PAGE_BACKUP: &str = "Backup";
pub const PAGE_AUTO: &str = "Auto";
pub const PAGE_LEADER: &str = "Leader";
pub const PAGE_FOLLOWER: &str = "Follower";
pub const PAGE_LOCKING: &str = "Locking";
pub const PAGE_IDLE: &str = "Idle";
pub const PAGE_DEVICES_THE_ENGINES_FOUND_ARE_SHOWN: &str = "{most} devices the engines found are shown; {passed_over} more are not (this app follows at most {most2} found devices at once)";
pub const PAGE_FAULT_STATE: &str = "Fault: state {value}";
pub const PAGE_FAULT_2: &str = "Fault: {value}";
pub const PAGE_DANTE_OUTPUT_BLOCKS: &str = "Dante output blocks";
pub const PAGE_PATCH_FILE: &str = "patch file";
pub const PAGE_SOUND_OUTPUT: &str = "sound output";
pub const PAGE_USE: &str = "Use {value}";
pub const PAGE_USE_THE_FIRST_ONE: &str = "Use the first one";
pub const PAGE_CLOCKS: &str = "Clocks";
pub const PAGE_DOMAIN: &str = "domain {value}";
pub const PAGE_PTP_CLOCK_NOT_LOCKED: &str = "PTP clock not locked";
pub const PAGE_DROPOUTS_POSSIBLE: &str = "Dropouts possible.";
pub const PAGE_PTP_LEADER_CHANGED: &str = "PTP leader changed";
pub const PAGE_NO_AUDIO_RECEIVED: &str = "No audio received";
pub const PAGE_NO_PACKETS: &str = "No packets.";
pub const PAGE_PTP_SYNC_LOST: &str = "PTP sync lost";
pub const PAGE_THE_STREAM_IS_TIMED_BY_PTP: &str = "The stream is timed by PTP.";
pub const PAGE_PLAYOUT_NOT_STABLE: &str = "Playout not stable";
pub const PAGE_REPEATED_RESYNC_DROPOUTS_POSSIBLE: &str = "Repeated resync. Dropouts possible.";
pub const PAGE_PACKETS_ARRIVE_LATE: &str = "Packets arrive late";
pub const PAGE_PATCH_FILE_DAMAGED: &str = "Patch file damaged";
pub const PAGE_RUNNING_ON_THE_PREVIOUS_COPY: &str = "Running on the previous copy.";
pub const PAGE_PATCH_FILE_NOT_READABLE: &str = "Patch file not readable";
pub const PAGE_RUNNING_WITH_AN_EMPTY_PATCH: &str = "Running with an empty patch.";
pub const PAGE_CHANGES_NOT_SAVED: &str = "Changes not saved";
pub const PAGE_READ_ONLY_LOST_AT_A_RESTART: &str = "Read-only. Lost at a restart.";
pub const PAGE_PATCH_PINNED: &str = "Patch pinned";
pub const PAGE_CHANGES_ARE_REFUSED: &str = "Changes are refused.";
pub const PAGE_PATCH_FILE_EDITED_BY_HAND: &str = "Patch file edited by hand";
pub const PAGE_STREAM_LIST_FULL: &str = "Stream list full";
pub const PAGE_NOT_ALL_STREAMS_ARE_LISTED: &str = "Not all streams are listed.";
pub const PAGE_DEVICE_LIST_FULL: &str = "Device list full";
pub const PAGE_NOT_ALL_DEVICES_ARE_LISTED: &str = "Not all devices are listed.";
pub const PAGE_DNS_SD_ANNOUNCEMENT_INCOMPLETE: &str = "DNS-SD announcement incomplete";
pub const PAGE_PTP_LEADER_CHANGES_REPEATEDLY: &str = "PTP leader changes repeatedly";
pub const PAGE_TWO_HOSTS_SEND_AS_PTP_LEADER: &str = "Two hosts send as PTP leader";
pub const PAGE_PTP_LEADER_TIME_JUMPED: &str = "PTP leader time jumped";
pub const PAGE_PTP_PATH_DELAY_JUMPED: &str = "PTP path delay jumped";
pub const PAGE_CLOCK_ROLE_CHANGED_REMOTELY: &str = "Clock role changed remotely";
pub const PAGE_PTP_TRAFFIC_TOO_HIGH: &str = "PTP traffic too high";
pub const PAGE_PTP_STEP_HELD: &str = "PTP step held";
pub const PAGE_RUNNING_ON_THE_TIME_BEFORE_THE: &str = "Running on the time before the step.";
pub const PAGE_PTP_LEADER_REFUSED: &str = "PTP leader refused";
pub const PAGE_NOT_IN_THE_TRUSTED_LEADER_LIST: &str = "Not in the trusted-leader list.";
pub const PAGE_SOURCE_REPLACED_AT_ITS_ADDRESS: &str = "Source replaced at its address";
pub const PAGE_SILENT: &str = "Silent.";
pub const PAGE_SOURCE_UNIT_REPLACED: &str = "Source unit replaced";
pub const PAGE_NOT_CONFIRMED_AS_THE_RIGHT_UNIT: &str = "Not confirmed as the right unit.";
pub const PAGE_DUPLICATE_DEVICE_ID: &str = "Duplicate device ID";
pub const PAGE_NMOS_SYSTEM_CHANGED: &str = "NMOS system changed";
pub const PAGE_NMOS_SYSTEM_ON_ANOTHER_PTP_DOMAIN: &str = "NMOS system on another PTP domain";
pub const PAGE_NMOS_HEARTBEAT_INTERVAL_TOO_LONG: &str = "NMOS heartbeat interval too long";
pub const PAGE_ADDRESS_SHARED_BY_TWO_DEVICES: &str = "Address shared by two devices";
pub const PAGE_PATCH_EXCEEDS_DEVICE_LIMITS: &str = "Patch exceeds device limits";
pub const PAGE_NOT_ALL_OF_IT_RUNS: &str = "Not all of it runs.";
pub const PAGE_NMOS_REGISTRATION_REFUSED: &str = "NMOS registration refused";
pub const PAGE_AUDIO_STOPS_REPEATEDLY: &str = "Audio stops repeatedly";
pub const PAGE_SOURCE_NOT_CONFIRMED: &str = "Source not confirmed";
pub const PAGE_POSSIBLY_ANOTHER_DEVICE: &str = "Possibly another device.";
pub const PAGE_CHANNELS_MISSING_IN_STREAM: &str = "Channels missing in stream";
pub const PAGE_OUTPUT_NOT_PRESENT: &str = "Output not present";
pub const PAGE_OUTPUT_NOT_OPENED: &str = "Output not opened";
pub const PAGE_LOST_AT_A_RESTART: &str = "Lost at a restart.";
pub const PAGE_PLAYING_ON_SPARE_OUTPUT: &str = "Playing on spare output";
pub const PAGE_DANTE_OUTPUT_ADDRESS_SHARED: &str = "Dante output: address shared";
pub const PAGE_DANTE_OUTPUT_RECEIVER_REPLACED: &str = "Dante output: receiver replaced";
pub const PAGE_DANTE_OUTPUT_NO_AUDIO: &str = "Dante output: no audio";
pub const PAGE_DANTE_OUTPUT_SOURCE_ON_ANOTHER_CLOCK: &str = "Dante output: source on another clock";
pub const PAGE_DANTE_OUTPUT_DUPLICATE_NAME: &str = "Dante output: duplicate name";
pub const PAGE_DANTE_OUTPUT_FILE_FAULT: &str = "Dante output: file fault";
pub const PAGE_DANTE_OUTPUT_SOURCE_NOT_CONFIRMED: &str = "Dante output: source not confirmed";
pub const PAGE_DANTE_OUTPUTS_REMOVED: &str = "Dante outputs removed";
pub const PAGE_DANTE_OUTPUT_TWO_VERSIONS: &str = "Dante output: two versions";
pub const PAGE_DANTE_OUTPUT_PACKETS_LOST: &str = "Dante output: packets lost";
pub const PAGE_PREVIOUS_STREAM_STILL_RECEIVED: &str = "Previous stream still received";
pub const PAGE_ANOTHER_PTP_PROGRAM_ON_THIS_COMPUTER: &str = "Another PTP program on this computer";
pub const PAGE_DUPLICATE_DEVICE_NAME: &str = "Duplicate device name";
pub const PAGE_REPLACED_DEVICE_IS_BACK: &str = "Replaced device is back";
pub const PAGE_PLACE_TAKEN_BY_ANOTHER_COMPUTER: &str = "Place taken by another computer";
pub const PAGE_JOINED_NETWORK_NO_CABLE: &str = "Joined network: no cable";
pub const PAGE_JOINED_NETWORK_ANOTHER_CLOCK_LEADS: &str = "Joined network: another clock leads";
pub const PAGE_JOINED_NETWORK_TIME_NOT_FOLLOWED: &str = "Joined network: time not followed";
pub const PAGE_SOURCE: &str = "Source: {what}";
pub const PAGE_TRACE: &str = "Trace";
pub const PAGE_DETAILS: &str = "Details";
pub const PAGE_DANTE_OUT: &str = "Dante out";
pub const PAGE_THIS_ENGINE_HAS_NO_SUCH_DANTE: &str = "this engine has no such Dante output block";
pub const PAGE_DOES_NOT_HEAR: &str = "does not hear";
pub const PAGE_ON_THE_NETWORK: &str = "on the network";
pub const PAGE_STATE_UNKNOWN: &str = "State unknown";
pub const PAGE_THE_PAGE_CANNOT_REACH_THIS_ENGINE: &str = "the page cannot reach this engine now";
pub const PAGE_SILENT_2: &str = "Silent";
pub const PAGE_DEVICE_VIEW_AES67_CONFIG: &str = "Device View, AES67 Config";
pub const PAGE_ENABLED: &str = "Enabled";
pub const PAGE_RTP_MULTICAST_ADDRESS_PREFIX: &str = "RTP Multicast Address Prefix";
pub const PAGE_ROUTING: &str = "Routing";
pub const PAGE_NS: &str = "{ns} ns";
pub const PAGE_S: &str = "{value} µs";
pub const PAGE_MS: &str = "{value} ms";
pub const PAGE_NO_PTP_CLOCK_RUNS_UNTIL_A: &str = "no PTP clock runs until a stream is received or sent, or the clock is pinned";
pub const PAGE_FOLLOWS: &str = "Follows";
pub const PAGE_OFFSET: &str = "Offset";
pub const PAGE_JITTER: &str = "Jitter";
pub const PAGE_STEADINESS: &str = "Steadiness";
pub const PAGE_TIMESTAMPING: &str = "Timestamping";
pub const PAGE_NOT_REACHABLE: &str = "not reachable";
pub const PAGE_NOT_REPORTED_BY_THIS_DEVICE: &str = "not reported by this device";
pub const PAGE_NOT_READ_YET: &str = "not read yet";
pub const PAGE_UNKNOWN: &str = "unknown ({why})";
pub const PAGE_LEADING_IT_SERVES_AS_A_PTP: &str = "leading: it serves as a PTP leader";
pub const PAGE_FOLLOWING_LOCKED: &str = "following, locked";
pub const PAGE_FOLLOWING_NOT_LOCKED_YET: &str = "following, not locked yet";
pub const PAGE_ALONE_FREE_RUNNING_NO_LEADER: &str = "alone: free-running (no leader)";
pub const PAGE_IDLE_2: &str = "idle: {most}";
pub const PAGE_NO_PTP_CLOCK: &str = "no PTP clock";
pub const PAGE_DOMAIN_2: &str = "{words}, domain {value}";
pub const PAGE_NOBODY_IT_LEADS: &str = "nobody: it leads";
pub const PAGE_OFFSETSCALEDLOGVARIANCE: &str = "{value} (offsetScaledLogVariance)";
pub const PAGE_A_DANTE_DEVICE_ANYWAY_CANNOT_SET: &str = "a Dante device: Anyway cannot set it. To pin it, make it Preferred Leader in Dante Controller.";
pub const PAGE_NOT_AN_ANYWAY_ENGINE_ANYWAY_CANNOT: &str = "not an Anyway engine: Anyway cannot set it. Set its priority1 by hand (Anyway Clock: [aes70] enabled = true in its clock.toml puts it on this page).";
pub const PAGE_ARE_BOTH_PINNED_IN_DOMAIN_THE: &str = "{names} are both pinned {kept} in domain {domain}: the better quality, then the lower identity, wins. Set one to another role.";
pub const PAGE_ANNOUNCES_PRIORITY1_AS_A_PINNED_CLOCK: &str = "{value} announces priority1 {value2}, as a pinned clock does: it ranks with the pins by its quality. {value3}";
pub const PAGE_FOLLOW: &str = "{value} follow{value2} {value3}";
pub const PAGE_RANK: &str = "(rank {value})";
pub const PAGE_RIVAL: &str = "Rival";
pub const PAGE_IT_LEADS_BUT_RANKS_ABOVE_IT: &str = "It leads, but {value} ranks above it (rank 1).";
pub const PAGE_IDLE_3: &str = "Idle: {most}";
pub const PAGE_ROLE: &str = "Role";
pub const PAGE_RANK_2: &str = "Rank";
pub const PAGE_UNKNOWN_ITS_CLOCK_ONLY_FOLLOWS_OR: &str = "unknown (its clock only follows, or has not said its own)";
pub const PAGE_OF_CLOCKS_SEEN_IN_DOMAIN: &str = "{value} of {value2} clocks seen in domain {value3}";
pub const PAGE_QUALITY: &str = "Quality";
pub const PAGE_CLASS_ACCURACY_VARIANCE_PRIORITY1_PRIORITY2: &str = "class {value}, accuracy {value2}, variance {value3} (priority1 {value4}, priority2 {value5})";
pub const PAGE_WARNING: &str = "Warning";
pub const PAGE_UNKNOWN_NOT_REPORTED_BY_THIS_ENGINE: &str = "unknown (not reported by this engine)";
pub const PAGE_TO: &str = "{value} to {value2}";
pub const PAGE_PATH_DELAY: &str = "Path delay";
pub const PAGE_JITTER_LAST_MINUTE: &str = "Jitter, last minute";
pub const PAGE_LEADER_CHANGES: &str = "Leader changes";
pub const PAGE_LAST_S: &str = "Last {value} s";
pub const PAGE_LOCKED_S_OF: &str = "locked {locked} s of {value}";
pub const PAGE_PATH_DELAY_LAST_S: &str = "Path delay, last {value} s";
pub const PAGE_JITTER_LAST_S: &str = "Jitter, last {value} s";
pub const PAGE_UNKNOWN_LEADER: &str = "unknown leader {id}";
pub const PAGE_WON_BY_PRIORITY_PRIORITY1: &str = "won by priority (priority1 {p})";
pub const PAGE_WON_BY_QUALITY_CLASS_ACCURACY_PRIORITY1: &str = "won by quality (class {cls}, accuracy {value}, priority1 {p})";
pub const PAGE_UNKNOWN_LEADER_2: &str = "unknown leader {id}: {why}";
pub const PAGE_PRIORITY1_OVER_A_BETTER_CLOCK_CLASS: &str = "priority1 {p} over {value}, a better clock (class {value2})";
pub const PAGE_PRIORITY1_NOT_A_PIN: &str = "priority1 {p}, not a pin";
pub const PAGE_LEADER_BY_PRIORITY: &str = "leader by priority {name}: {why}";
pub const PAGE_ALARM: &str = "Alarm";
pub const PAGE_CLASS_ACCURACY_VARIANCE_PRIORITY1: &str = "class {value}, accuracy {value2}, variance {value3} (priority1 {value4})";
pub const PAGE_SET_BY: &str = "Set by";
pub const PAGE_OTHER_CLOCK: &str = "Other clock {value}";
pub const PAGE_DOMAIN_3: &str = "Domain";
pub const PAGE_NEVER_LEAD: &str = "Never lead";
pub const PAGE_NETWORK: &str = "Network";
pub const PAGE_DANTE_DEVICE: &str = "Dante device";
pub const PAGE_DEVICE_VIEW: &str = "Device View";
pub const PAGE_DEVICE_RESTART: &str = "Device restart";
pub const PAGE_IF_ASKED: &str = "If asked";
pub const PAGE_ROUTING_DEVICE_CREATE_MULTICAST_FLOW: &str = "Routing, Device, Create Multicast Flow";
pub const PAGE_CREATE: &str = "Create";
pub const PAGE_MATRIX: &str = "Matrix";
pub const PAGE_ROUTE: &str = "Route";
pub const PAGE_NOT_VISIBLE_FROM_HERE: &str = "Not visible from here";
pub const PAGE_NOT_FOUND_NOW: &str = "Not found now";
pub const PAGE_FOUND_BY: &str = "Found by {names}";
pub const PAGE_NO_AES67_FLOW_ANNOUNCED_TAKES_UP: &str = "No AES67 flow announced; takes up to 60 s";
pub const PAGE_AFTER_THE_FLOW: &str = "After the flow";
pub const PAGE_PLAYS_ON: &str = "Plays on {names}";
pub const PAGE_NOT_ROUTED: &str = "Not routed";
pub const PAGE_NMOS_SCHEDULED: &str = "NMOS, scheduled";
pub const PAGE_THE_DEVICE: &str = "the device";
pub const PAGE_A_PAIRED_CONTROLLER: &str = "a paired controller";
pub const PAGE_A_SITE_MEMBER: &str = "a site member";
pub const PAGE_AN_ENGINE: &str = "an engine";
pub const PAGE_SOURCE_2: &str = "source {value}";
pub const PAGE_VIEWER: &str = "Viewer";
pub const PAGE_OPERATOR: &str = "Operator";
pub const PAGE_ADMIN: &str = "Admin";
pub const PAGE_ROLE_2: &str = "role {value}";
pub const PAGE_NORMAL: &str = "Normal";
pub const PAGE_INITIALIZING: &str = "Initializing";
pub const PAGE_UPDATING: &str = "Updating";
pub const PAGE_FAULT_3: &str = "Fault";
pub const PAGE_SHUTDOWN: &str = "Shutdown";
pub const PAGE_STATE: &str = "state {value}";
pub const PAGE_BEING_READ: &str = "being read";
pub const PAGE_THIS_ENGINE_IS_BEING_READ: &str = "this engine is being read";
pub const PAGE_PINNED_ITS_PATCH_FILE_DECIDES_AND: &str = "pinned: its patch file decides, and changes are refused";
pub const PAGE_LOCKED_BY_ANOTHER_CONTROLLER: &str = "locked by another controller";
pub const PAGE_YOUR_ACCESS_IS_VIEWER_CHANGES_NEED: &str = "your access is viewer: changes need an operator";
pub const PAGE_NEEDS_ADMIN: &str = "needs admin";
pub const PAGE_YOUR_ACCESS_IS_OPERATOR_THIS_NEEDS: &str = "your access is operator: this needs an admin";
pub const PAGE_NOW: &str = "{value}: now {now}";
pub const PAGE_PAGE: &str = "Page";
pub const PAGE_METRICS: &str = "Metrics";
pub const PAGE_MODEL: &str = "Model";
pub const PAGE_VERSION: &str = "Version";
pub const PAGE_DEVICE_ID: &str = "Device ID";
pub const PAGE_ADDRESS: &str = "Address";
pub const PAGE_UPTIME: &str = "Uptime";
pub const PAGE_STATE_2: &str = "State";
pub const PAGE_ACCESS: &str = "Access";
pub const PAGE_PATCH: &str = "Patch";
pub const PAGE_PINNED: &str = "Pinned";
pub const PAGE_OUT_MISSING: &str = "{ch} → Out {value} (missing)";
pub const PAGE_PATH_1_DOWN: &str = "path 1 down";
pub const PAGE_PATH_2_DOWN: &str = "path 2 down";
pub const PAGE_CH: &str = "{value} ch · {value2} {value3} · {value4}";
pub const PAGE_VIRTUAL_CARD_IN_OUT: &str = "Virtual card, {value} in, {value2} out";
pub const PAGE_SOUND_DEVICE_IN_OUT: &str = "Sound device, {value} in, {value2} out";
pub const PAGE_CARD: &str = "Card";
pub const PAGE_INPUT_DELAY: &str = "Input delay";
pub const PAGE_ENDPOINT: &str = "endpoint {id}";
pub const PAGE_IS_A_DANTE_DEVICE_IT_IS: &str = "{value} is a Dante device: it is set up in Dante Controller";
pub const PAGE_THIS_DEVICE_IS_GONE: &str = "This device is gone";
pub const PAGE_IS_AN_AES70_DEVICE_NOT_AN: &str = "{name} is an AES70 device, not an Anyway engine: it has no page here";
pub const PAGE_IS_BEING_READ: &str = "{name} is being read";
pub const PAGE_HAS_NOT_ANSWERED_YET: &str = "{name} has not answered yet";
pub const PAGE_NO_SOURCE: &str = "No source";
pub const PAGE_PTP_LEADER: &str = "PTP leader";
pub const PAGE_PTP_LOCKED: &str = "PTP locked";
pub const PAGE_PTP_NOT_LOCKED: &str = "PTP not locked";
pub const PAGE_PTP_FREE_RUNNING: &str = "PTP free-running";
pub const PAGE_NO_PTP: &str = "No PTP";
pub const PAGE_REMOVE: &str = "Remove";
pub const PAGE_REMOVE_ALL: &str = "Remove all";
pub const PAGE_CHECKING: &str = "Checking";
pub const PAGE_LIVE: &str = "Live";
pub const PAGE_CONNECTING: &str = "Connecting";
pub const PAGE_NOT_REACHABLE_2: &str = "Not reachable";
pub const PAGE_OF_LIVE: &str = "{live} of {total} live";
pub const PAGE_NO_ANSWER: &str = "No answer";
pub const PAGE_LOST: &str = "Lost";
pub const PAGE_NO_DEVICE: &str = "No device";
pub const PAGE_NO_ANSWER_FROM: &str = "No answer from {name}";
pub const PAGE_CONNECTION_TO_LOST: &str = "Connection to {name} lost";
pub const PAGE_CONNECTING_TO: &str = "Connecting to {name}";
pub const PAGE_CONNECTED_TO_LIVE: &str = "Connected to {name}, Live";
pub const PAGE_CONNECTED_TO_LIVE_OF_DEVICES_LIVE: &str = "Connected to {name}, Live, {live} of {total} devices live";
pub const PAGE_OF_DEVICES_LIVE: &str = "{live} of {total} devices live";
pub const PAGE_1_OF_COMPUTERS_RUNS_AN_OLDER: &str = "1 of {live} computers runs an older version";
pub const PAGE_OF_COMPUTERS_RUN_AN_OLDER_VERSION: &str = "{value} of {live} computers run an older version";
pub const PAGE_SINCE: &str = "since {value}";
pub const PAGE_ANOTHER_DEVICE_ANSWERS_HERE_NOW_ALSO: &str = "Another device answers here now, also named {now}.";
pub const PAGE_CONNECTED_TO_NOW_WAS: &str = "Connected to {now} now (was {was}).";
pub const PAGE_NO_LOCATION: &str = "No location";
pub const PAGE_USE_2: &str = "Use {text}?";
pub const PAGE_IN_USE_BY: &str = "In use by {value}";
pub const PAGE_KEEP: &str = "Keep {value}";
pub const PAGE_LET_GO_TO_TRACE: &str = "let go to trace";
pub const PAGE_EDITS_WAIT_FOR_TAKE: &str = "Edits wait for TAKE";
pub const PAGE_LET_GO_TO_DISCONNECT: &str = "let go to disconnect";
pub const PAGE_LET_GO_TO_CONNECT: &str = "let go to connect";
pub const PAGE_CANNOT_ROUTE: &str = "cannot route: {what}";
pub const PAGE_OFF: &str = "Off";
pub const PAGE_LISTEN: &str = "Listen";
pub const PAGE_OUT_2: &str = "Out {output}";
pub const PAGE_IS_NOT_REACHABLE: &str = "is not reachable";
pub const PAGE_JACK: &str = "Jack";
pub const PAGE_HAS_ONLY_OUTPUT_NOW: &str = "{name} has only {has} output{value} now";
pub const PAGE_IS_NOT_HERE: &str = "is not here";
pub const PAGE_COULD_NOT_BE_OPENED: &str = "could not be opened";
pub const PAGE_THIS_DEVICE: &str = "This device";
pub const PAGE_NO_AES67_FLOW: &str = "no AES67 flow";
pub const PAGE_TO_HEAR_IT_HERE_TURN_ON: &str = "To hear it here, turn on AES67 and create a multicast flow in Dante Controller";
pub const PAGE_NOT_SENDING: &str = "Not sending";
pub const PAGE_KHZ: &str = "{value} kHz";
pub const PAGE_NOT_FOUND_ON_THE_NETWORK: &str = "not found on the network";
pub const PAGE_ANOTHER_STREAM_HAS_THIS_NAME_PICKED: &str = "another stream has this name: picked, this one plays; when it goes, the other takes over";
pub const PAGE_NO_STREAMS: &str = "no streams";
pub const PAGE_NO_SENDS: &str = "no sends";
pub const PAGE_ON_NO_OUTPUT: &str = "{value} {value2} on no output";
pub const PAGE_THIS_PHONE: &str = "This phone";
pub const PAGE_FORMAT_NOT_READ: &str = "format not read: {what}";
pub const PAGE_ENCODING_NOT_READ: &str = "encoding not read: {what}";
pub const PAGE_PROFILE_NOT_READ: &str = "profile not read: {what}";
pub const PAGE_ENCRYPTED_STREAM: &str = "encrypted stream";
pub const PAGE_SAMPLE_RATE_TOO_HIGH: &str = "sample rate too high";
pub const PAGE_CHANNELS_AT_MOST_64: &str = "channels, at most 64";
pub const PAGE_NO_TEXT: &str = "no text";
pub const PAGE_BYTES_AT_MOST: &str = "bytes at most";
pub const PAGE_IS_ALREADY_KNOWN: &str = "is already known";
pub const PAGE_NOT_READY: &str = "Not ready: {what}";
pub const PAGE_READY: &str = "Ready: {what}";
pub const PAGE_READY_2: &str = "Ready,";
pub const PAGE_NOT_CHECKED: &str = "not checked";
pub const PAGE_MULTICAST: &str = "Multicast: {what}";
pub const PAGE_IGMP_QUERIER: &str = "IGMP querier: {what}";
pub const PAGE_CABLE: &str = "Cable: {what}";
pub const PAGE_PTP_CLOCK: &str = "PTP clock: {what}";
pub const PAGE_SOUND: &str = "Sound: {what}";
pub const PAGE_PATCH_FILE_2: &str = "Patch file: {what}";
pub const PAGE_DISCOVERY: &str = "Discovery: {what}";
pub const PAGE_MESSAGE_ADDRESS: &str = "Message address: {what}";
pub const PAGE_CHECK: &str = "Check: {what}";
pub const PAGE_NOT_READ: &str = "not read";
pub const PAGE_DEVICE: &str = "Device: {what}";
pub const PAGE_STATE_3: &str = "State: {what}";
pub const PAGE_STATE_NOT_NORMAL: &str = "State: not normal";
pub const PAGE_VERSION_2: &str = "Version: {what}";
pub const PAGE_DEVICES_2: &str = "Devices: {what}";
pub const PAGE_PTP_LEADERS: &str = "PTP leaders: {what}";
pub const PAGE_VERSIONS: &str = "Versions: {what}";
pub const PAGE_CHANGES_WAITING_FOR_TAKE: &str = "Changes waiting for TAKE: {what}";
pub const PAGE_NO_DEVICE_LIST_OPEN_THE_SET: &str = "No device list: open the set in Sets";
pub const PAGE_NOT_SEEN_IN_SET: &str = "Not seen, in set";
pub const PAGE_ROUTES: &str = "Routes: {what}";
pub const PAGE_ALERTS: &str = "Alerts: {what}";
pub const PAGE_STATE_NOT_KNOWN: &str = "state not known";
pub const PAGE_PACKETS_LATE_OR_LOST: &str = "packets late or lost";
pub const PAGE_LATE_PACKETS_NOT_COUNTED_YET: &str = "late packets not counted yet";
pub const PAGE_LITTLE_HEADROOM: &str = "little headroom";
pub const PAGE_HEADROOM_NOT_READ: &str = "headroom not read";
pub const PAGE_NOT_LOCKED: &str = "not locked";
pub const PAGE_NO_LEADER: &str = "no leader";
pub const PAGE_LEADER_NOT_KNOWN: &str = "leader not known";
pub const PAGE_IN_DOMAIN: &str = "in domain";
pub const PAGE_DANTE_BLOCKS: &str = "Dante blocks: {what}";
pub const PAGE_DANTE_BLOCK_NOT_SENT: &str = "Dante block not sent: {what}";
pub const PAGE_DANTE_NO_SPARE: &str = "Dante: no spare";
pub const PAGE_DANTE: &str = "Dante: {what}";
pub const PAGE_DOES_NOT_STAND_BY: &str = "does not stand by";
pub const PAGE_OWN_CHECKS_UPDATE_NEEDED: &str = "Own checks: update needed";
pub const PAGE_OWN_CHECKS: &str = "Own checks: {what}";
pub const PAGE_OWN_CHECKS_LIST_CUT_SHORT: &str = "Own checks: list cut short";
pub const PAGE_AT: &str = "{value} at {value2}";
pub const PAGE_IT_IS_RIGHT: &str = "It is right";
pub const PAGE_CHANGE_OVER: &str = "Change over";
pub const PAGE_TO_THE_ONE_AT: &str = "to the one at {to}";
pub const PAGE_ACCEPT_THIS_UNIT: &str = "Accept this unit";
pub const PAGE_TO_ITS_DEVICE_AT: &str = "to its device at {to}";
pub const PAGE_PLAY_IT: &str = "Play it";
pub const PAGE_ITS_THE_SAME_DEVICE_PLAY_IT: &str = "It's the same device: play it";
pub const PAGE_NOW_USES_THIS_ADDRESS: &str = "{value} now uses this address.";
pub const PAGE_A_NAME_HOLDS_AT_MOST_64: &str = "a name holds at most 64 characters";
pub const PAGE_AS_NOW: &str = "as now";
pub const PAGE_DIFFER: &str = "{value} differ";
pub const PAGE_NOT_AVAILABLE: &str = "{value} not available";
pub const PAGE_NOT_FOUND_2: &str = "not found";
pub const PAGE_HAS_NO_CHANNEL: &str = "{value} has no channel {channel}";
pub const PAGE_OUT_3: &str = "{value} Out {output}";
pub const PAGE_AT_2: &str = "at {value}";
pub const PAGE_DEVICE_2: &str = "device {value}";
pub const PAGE_THE_SET_IS_NOT_THERE_ANY: &str = "The set is not there any more.";
pub const PAGE_LOADING: &str = "Loading …";
pub const PAGE_MATCHED_BY_NAME_ONLY: &str = "Matched by name only";
pub const PAGE_ALL: &str = "All";
pub const PAGE_ALL_ROUTES_NOW: &str = "All routes now";
pub const PAGE_PLANNED_CHANGES: &str = "Planned changes: {what}";
pub const PAGE_NO_DEVICE_HERE_CAN_KEEP_SETS: &str = "No device here can keep sets.";
pub const PAGE_SETS_LOADED: &str = "Sets loaded";
pub const PAGE_NOTHING_TO_UNDO: &str = "Nothing to undo.";
pub const PAGE_NOTHING_TO_SAVE_NO_RECEIVE_IS: &str = "Nothing to save: no receive is reachable.";
pub const PAGE_REPLACE: &str = "Replace {name}?";
pub const PAGE_RENAMED: &str = "Renamed";
pub const PAGE_NOT_PROTECTED: &str = "Not protected";
pub const PAGE_PROTECTED: &str = "Protected";
pub const PAGE_THERE_IS_A_SET_NAMED: &str = "There is a set named";
pub const PAGE_NO_INPUT_DEVICE: &str = "no input device";
pub const PAGE_AN_INPUT_PICKED_IS_BEYOND_THE: &str = "an input picked is beyond the device's";
pub const PAGE_FAILED_TRYING_AGAIN: &str = "failed, trying again";
pub const PAGE_A_FORMAT_IT_CANNOT_SEND: &str = "a format it cannot send";
pub const PAGE_ANOTHER_DEVICE_ANNOUNCES_ITS_ADDRESS: &str = "another device announces its address";
pub const PAGE_ANOTHER_DEVICE_ANNOUNCES_ITS_NAME: &str = "another device announces its name";
pub const PAGE_LOOKING_FOR_THE_STREAM_OR_NO: &str = "looking for the stream, or no sound device";
pub const PAGE_ITS_STATE_IS_NOT_KNOWN: &str = "its state is not known";
pub const PAGE_THE_LAST_MINUTE: &str = "the last minute";
pub const PAGE_THE_LAST_S: &str = "the last {value} s";
pub const PAGE_PACKET_LOST: &str = "packet lost";
pub const PAGE_PACKETS_LOST: &str = "packets lost";
pub const PAGE_GAP_PLAYED: &str = "gap played";
pub const PAGE_GAPS_PLAYED: &str = "gaps played";
pub const PAGE_PLAYING_WITH_DROPOUTS_IN: &str = "Playing with dropouts · {total} in {value}";
pub const PAGE_PLAYING: &str = "Playing";
pub const PAGE_ITS_SUBSCRIPTION_IS_TURNED_OFF: &str = "its subscription is turned off";
pub const PAGE_NO_OUTPUTS: &str = "No outputs";
pub const PAGE_NO_SOUND_ARRIVING: &str = "No sound arriving";
pub const PAGE_ERROR: &str = "error {value}";
pub const PAGE_ITS_STATE_HAS_NOT_BEEN_READ: &str = "its state has not been read yet";
pub const PAGE_NOTHING_CONNECTED: &str = "nothing connected";
pub const PAGE_KHZ_2: &str = "{encoding} {khz} kHz";
pub const PAGE_CHANGED_SINCE: &str = "changed since";
pub const PAGE_PREVIOUS: &str = "Previous: {what}";
pub const PAGE_NO_RESPONSE_FROM: &str = "No response from";
pub const PAGE_ANOTHER_SEND_IS_CALLED: &str = "another send is called";
pub const PAGE_CANNOT_TELL_THEM_APART: &str = "cannot tell them apart";
pub const PAGE_THIS_ENGINE_HAS_NO_SUCH_OUTPUT: &str = "this engine has no such output";
pub const PAGE_IT_IS_NOT_CERTAIN_THAT_THIS: &str = "It is not certain that this is still";
pub const PAGE_PRESS_AGAIN_TO_CHANGE_IT: &str = ". Press again to change it";
pub const PAGE_IS_ANOTHER_DEVICE_NOW: &str = "is another device now";
pub const PAGE_IS_BEING_READ_2: &str = "is being read";
pub const PAGE_WAS_REMOVED: &str = "was removed";
pub const PAGE_EDIT: &str = "Edit";
pub const PAGE_IN_2: &str = "In {value}";
pub const PAGE_UNDONE: &str = "Undone";
pub const PAGE_NOT_UNDONE: &str = "Not undone";
pub const PAGE_NOT_AVAILABLE_2: &str = "not available";
pub const PAGE_DIRECT: &str = "Direct";
pub const PAGE_TAKE: &str = "Take {value}";
pub const PAGE_NOT_CONNECTED_TAKE_WAITS: &str = "Not connected: TAKE waits";
pub const PAGE_THE_LAST_TAKE_WAITS_FOR: &str = "The last TAKE waits for";
pub const PAGE_THE_LIST_HAS_JUST_CHANGED: &str = "The list has just changed";
pub const PAGE_WAIT_TAKE_OR_CANCEL_FIRST: &str = "{value} wait: TAKE or CANCEL first";
pub const PAGE_CANCELLED: &str = "{value} cancelled";
pub const PAGE_IS_NOT_RECEIVED_BY: &str = "is not received by";
pub const PAGE_HAS_NO_ROOM_FOR_IT: &str = "has no room for it";
pub const PAGE_ANOTHER_CHANGE_ON_THIS_DEVICE_FAILED: &str = "another change on this device failed";
pub const PAGE_NO_ANSWER_2: &str = "no answer";
pub const PAGE_TAKEN: &str = "{all} taken";
pub const PAGE_OF_TAKEN: &str = "{value} of {all} taken";
pub const PAGE_NOT_BEFORE: &str = "{out}, {before} not before";
pub const PAGE_LOCKS_IN_30_S: &str = "Locks in 30 s";
pub const PAGE_EACH_PRESS_SWITCHES_AT_ONCE: &str = "Each press switches at once";
pub const PAGE_PLANNED_OFF: &str = "planned off";
pub const PAGE_PLANNED_ON: &str = "planned on";
pub const PAGE_ALSO_STARTS: &str = "also starts: {what}";
pub const PAGE_DROP: &str = "Drop: {what}";
pub const PAGE_PLANNED: &str = "{value} planned";
pub const PAGE_NOTHING_CHANGES_UNTIL_TAKE: &str = "Nothing changes until TAKE.";
pub const PAGE_PLAN_AGAIN: &str = "Plan again";
pub const PAGE_OF_CHANGES_FAILED: &str = "{value} of {value2} changes failed";
pub const PAGE_NOT_DONE: &str = "not done";
pub const PAGE_CURRENT: &str = "Current: {what}";
pub const PAGE_CURRENT_ROUTE_NOT_CONFIRMED: &str = "Current route not confirmed.";
pub const PAGE_TAKEN_2: &str = "Taken {value}";
pub const PAGE_NOT_TAKEN: &str = "Not taken";
pub const PAGE_ALSO_STARTED: &str = "also started: {what}";
pub const PAGE_THE_CARD_NO_LONGER_HAS_THIS: &str = "the card no longer has this input";
pub const PAGE_FOUND_ON_THE_NETWORK: &str = "found on the network";
pub const PAGE_SENT_ON: &str = "sent on";
pub const PAGE_RECEIVE_2: &str = "receive {value}";
pub const PAGE_NOT_REPORTED: &str = "not reported";
pub const PAGE_DANTE_OUTPUT_BLOCK: &str = "Dante output block";
pub const PAGE_THIS_DANTE_OUTPUT_BLOCK_WAS_REMOVED: &str = "this Dante output block was removed";
pub const PAGE_THE_CARD_NO_LONGER_HAS_THIS_2: &str = "the card no longer has this output";
pub const PAGE_LISTEN_2: &str = "Listen {value}";
pub const PAGE_NOT_RECEIVED_ANYWHERE: &str = "not received anywhere";
pub const PAGE_NO_SEND_CARRIES_IT: &str = "no send carries it";
pub const PAGE_LEVEL: &str = "level {value}";
pub const PAGE_DANTE_2: &str = "Dante";
pub const PAGE_PLAYING_LOST_LATE: &str = "playing · {value} lost · {value2} late";
pub const PAGE_0_RECEIVED_IN_2_S_SINCE: &str = "0 received in 2 s · since";
pub const PAGE_ITS_OTHER_RECEIVE: &str = "its other receive,";
pub const PAGE_ITS_OTHER_RECEIVES: &str = "its other receives,";
pub const PAGE_AFTER_A_PROBLEM: &str = "after a problem";
pub const PAGE_THIS_PHONE_2: &str = "{value} · this phone";
pub const PAGE_PACKET_TIMED: &str = "{value} · packet-timed";
pub const PAGE_UPSTREAM_TO_WHERE_THE_SOUND_STARTS: &str = "{value}, upstream to where the sound starts";
pub const PAGE_STARTS: &str = "Starts";
pub const PAGE_ENDS: &str = "Ends";
pub const PAGE_ALSO_FROM: &str = "Also from {value}";
pub const PAGE_OPEN: &str = "Open {name}";
pub const PAGE_ALERT: &str = "Alert";
pub const PAGE_DOWNSTREAM_RECEIVE: &str = "{value}, downstream: {receives} receive{value2}";
pub const PAGE_DOWNSTREAM_RECEIVE_2: &str = "downstream: {receives} receive{value}";
pub const PAGE_CH_2: &str = "{value} · {value2} ch";
pub const PAGE_LOOK_FOR_NEW_VERSIONS: &str = "Look for new versions";
pub const PAGE_ONE_COMPUTER_ASKS_ANYWAY_AUDIO_ONCE: &str = "One computer asks anyway.audio once a day. It sends nothing about you. Nothing is installed.";
pub const PAGE_THE_SITE_SEES_AN_INTERNET_ADDRESS: &str = "The site sees an internet address and the time, as with any web page.";
pub const PAGE_UPDATE_ORDER_ONE_AT_A_TIME: &str = "Update order: one at a time, the next once this one is Live again. The sound of each stops for a few seconds.";
pub const PAGE_UPDATE_ITS_PACKAGE_THEN_ANYWAY_ROUTE: &str = "Update its package; then `anyway-route status` there gives the restart command";
pub const PAGE_NO_ANSWER_YET: &str = "No answer yet.";
pub const PAGE_NEVER_ASKS_SET_ON_THE_COMPUTER: &str = "{name} never asks: set on the computer.";
pub const PAGE_CANT_ASK_NO_CURL_ON_THE: &str = "{name} can't ask: no curl on the computer.";
pub const PAGE_NEVER_ASKS_NOT_A_RELEASED_VERSION: &str = "{name} never asks: not a released version.";
pub const PAGE_IS_OUT_THIS_SYSTEM_RUNS: &str = "{newest} is out. This system runs {value}.";
pub const PAGE_NEWEST: &str = "Newest: {newest}.";
pub const PAGE_NEWEST_ASKED: &str = "Newest: {newest}. Asked {when}.";
pub const PAGE_NEWEST_ASKED_BY: &str = "Newest: {newest}. Asked {when} by {by}.";
pub const PAGE_ANYWAY_ROUTE: &str = "Anyway Route";
pub const PAGE_RELOAD: &str = "Reload";
pub const PAGE_VIEWS: &str = "Views";
pub const PAGE_CANCEL: &str = "Cancel";
pub const PAGE_UNDO: &str = "Undo";
pub const PAGE_LIST: &str = "List";
pub const PAGE_SETS: &str = "Sets";
pub const PAGE_ALL_DEVICES: &str = "All devices";
pub const PAGE_READY_CHECK: &str = "Ready check";
pub const PAGE_DANTE_OUT_2: &str = "Dante out ↓";
pub const PAGE_8_MS: &str = "+8 ms";
pub const PAGE_FROM_THE_OTHER_NETWORK: &str = "from the other network";
pub const PAGE_CLOSE: &str = "Close";
pub const PAGE_PAIR_A_PHONE: &str = "Pair a phone";
pub const PAGE_QR_CODE_TO_PAIR_A_PHONE: &str = "QR code to pair a phone with this engine";
pub const PAGE_SCAN_WITH_THE_ANYWAY_APP_IT: &str = "Scan with the Anyway app: it connects to this engine at the addresses in the code, with no multicast.";
pub const PAGE_SETTINGS: &str = "Settings";
pub const PAGE_HIDE: &str = "Hide";
pub const PAGE_SHOW_THE_UPDATE_ORDER: &str = "Show the update order";
pub const PAGE_HIDE_THIS_VERSION: &str = "Hide this version";
pub const PAGE_SHOW_VERSIONS: &str = "Show versions";
pub const PAGE_SIGNAL_TREE: &str = "Signal tree";
pub const PAGE_PROBLEMS_ONLY: &str = "Problems only";
pub const PAGE_FROM_HERE: &str = "From here";
pub const PAGE_FROM_HERE_DEVICE: &str = "From here: device";
pub const PAGE_LOST_AND_LATE_THE_LAST_2: &str = "Lost and late: the last 2 s.";
pub const PAGE_TRUST_LEADERS: &str = "Trust leaders";
pub const PAGE_NETWORKS: &str = "Networks";
pub const PAGE_ALERTS_2: &str = "Alerts";
pub const PAGE_COMPUTERS_THAT_DO_NOT_ANSWER: &str = "Computers that do not answer";
pub const PAGE_ALERTS_ENDED: &str = "Alerts ended";
pub const PAGE_CLEAR: &str = "Clear";
pub const PAGE_ALERTS_ACKNOWLEDGED: &str = "Alerts acknowledged";
pub const PAGE_REPORT: &str = "Report";
pub const PAGE_EVENTS: &str = "Events";
pub const PAGE_EVENTS_NEWEST_FIRST: &str = "Events, newest first";
pub const PAGE_KEEP_2: &str = "Keep";
pub const PAGE_THIS_PAGE_NEEDS_JAVASCRIPT_AND_WEBASSEMBLY: &str = "This page needs JavaScript and WebAssembly.";
pub const PAGE_SOURCE_AGPL: &str = "Source (AGPL)";
pub const PAGE_FROM_IN: &str = "from {from} in {other}";
pub const PAGE_OTHER_DEVICE: &str = "other device";
pub const PAGE_SINCE_2: &str = "{text} since {time}";
pub const PAGE_OVER: &str = "Over";
pub const PAGE_TO_2: &str = "{computer} · {other} to {home}";
pub const PAGE_NOT_READ_2: &str = "Not read: {why}";
pub const PAGE_NOT_DONE_2: &str = "Not done: {why}";
pub const PAGE_UNDER_WAY: &str = "Under way";
pub const PAGE_NO_COMPUTER_HERE_CAN_JOIN_NETWORKS: &str = "No computer here can join networks.";
pub const PAGE_AT_3: &str = "At";
pub const PAGE_COMPUTER: &str = "Computer";
pub const PAGE_NO_ANSWER_FROM_THIS_COMPUTER: &str = "No answer from this computer.";
pub const PAGE_MAKE_THE_PRIMARY_CLOCK: &str = "Make {name} the primary clock";
pub const PAGE_SET_AS_THE_PREFERRED_LEADER_AT: &str = "Set {name} as the preferred leader at the device itself.";
pub const PAGE_THIS_COMPUTER: &str = "This computer";
pub const PAGE_IS_IN_ONE_NETWORK_JOINING_NEEDS: &str = "{computer} is in one network. Joining needs a second network port, with a cable to the other network.";
pub const PAGE_PORT: &str = "Port";
pub const PAGE_LOOK_AT_THIS_NETWORK: &str = "Look at this network";
pub const PAGE_NAME: &str = "Name";
pub const PAGE_NAME_2: &str = "{heading}: name";
pub const PAGE_THIS_NETWORK: &str = "This network";
pub const PAGE_THE_OTHER_NETWORK: &str = "The other network";
pub const PAGE_WHEN_JOINED: &str = "When joined";
pub const PAGE_LATER: &str = "Later";
pub const PAGE_AFTER_A_TIME_JUMP: &str = "After a time jump";
pub const PAGE_TIME_JUMP_FOLLOWS_BY_ITSELF: &str = "Time jump: follows by itself";
pub const PAGE_TIME_JUMP_ASK_FIRST: &str = "Time jump: ask first";
pub const PAGE_JOIN: &str = "Join";
pub const PAGE_NOT_NOW: &str = "Not now";
pub const PAGE_SINCE_3: &str = "Since";
pub const PAGE_TO_DO: &str = "To do";
pub const PAGE_PLUG_IN_THE_CABLE: &str = "Plug in the cable: {computer}, {split}";
pub const PAGE_BROUGHT_OVER_TO: &str = "Brought over to {home}";
pub const PAGE_STREAM: &str = "Stream";
pub const PAGE_PLAYS_2: &str = "Plays";
pub const PAGE_ENDS_WHAT_PLAYS_IT_IN_GOES: &str = "{name} ends. What plays it in {home} goes silent.";
pub const PAGE_ACCEPT_THIS_DEVICE: &str = "Accept this device";
pub const PAGE_STREAMS_IN: &str = "Streams in {other}";
pub const PAGE_FIND: &str = "Find";
pub const PAGE_OF_IN_USE: &str = "{count} of {most} in use";
pub const PAGE_NOT_POSSIBLE: &str = "Not possible: {why}";
pub const PAGE_BROUGHT_OVER: &str = "Brought over";
pub const PAGE_BRING_OVER: &str = "Bring over {first}–{min}";
pub const PAGE_BRING_OVER_2: &str = "Bring over";
pub const PAGE_NONE: &str = "None";
pub const PAGE_NO_STREAMS_IN_YET: &str = "No streams in {other} yet";
pub const PAGE_BROUGHT_OVER_FROM_GO_SILENT: &str = "{count} brought over from {other} go silent.";
pub const PAGE_END_JOIN: &str = "End join";
pub const PAGE_MAKER: &str = "Maker";
pub const PAGE_FIRMWARE: &str = "Firmware";
pub const PAGE_IN_CALLS_OF_ITS_OWN: &str = "in calls of its own";
pub const PAGE_NOT_REPORTED_BY: &str = "{what} not reported by {who}.";
pub const PAGE_LOST_2: &str = "{what} lost";
pub const PAGE_LATE: &str = "{late} late";
pub const PAGE_MISSING_S: &str = "missing {missing_seconds} s";
pub const PAGE_IN_THE_LAST_MINUTE: &str = "{names} in the last minute";
pub const PAGE_NOTHING_LOST_IN_THE_LAST_MINUTE: &str = "nothing lost in the last minute";
pub const PAGE_NOT_GRADED_YET: &str = "not graded yet";
pub const PAGE_NOT_HEARD_ANOTHER_PAGE_LISTENS_OR: &str = "Not heard: another page listens, or the send is gone.";
pub const PAGE_PRESS_AGAIN_TO_PLAY: &str = "Press again to play.";
pub const PAGE_LAST_HEARD: &str = "{reason}; last heard {time}";
pub const PAGE_NO_ANSWER_NOTHING_WAS_SENT: &str = "no answer: nothing was sent";
pub const PAGE_GIVE_THE_SECOND_PATHS_ADDRESS_AS: &str = "give the second path's address as a.b.c.d:port";
pub const PAGE_THAT_SUBSCRIPTION_IS_GONE: &str = "that subscription is gone";
pub const PAGE_IT_HAS_A_SECOND_PATH_ALREADY: &str = "it has a second path already: remove it first";
pub const PAGE_THAT_IS_THE_FIRST_PATHS_ADDRESS: &str = "that is the first path's address";
pub const PAGE_THIS_ENGINE_HAS_NO_REDUNDANT_SET: &str = "this engine has no redundant set free";
pub const PAGE_A_ROUTE_OF_IT_IS_ON: &str = "a route of it is on an output the card no longer has, which would be lost: give the output back first";
pub const PAGE_IT_HAS_NO_SECOND_PATH: &str = "it has no second path";
pub const PAGE_NONE_OF_THEM_PLAYS_ON_NO: &str = "none of them plays on no output any more";
pub const PAGE_TAKE_2: &str = "Take";
pub const PAGE_A_NAME_MUST_BE_TEXT: &str = "a name must be text";
pub const PAGE_A_NAME_HOLDS_AT_MOST_BYTES: &str = "a name holds at most {most} bytes";
pub const PAGE_A_LABEL_CANNOT_HOLD_A_COMMA: &str = "a label cannot hold a comma";
pub const PAGE_TREE: &str = "Tree";
pub const PAGE_KIND: &str = "Kind";
pub const PAGE_LEADER_FOLLOWED_BY: &str = "Leader {clock} · followed by {names}";
pub const PAGE_ANOTHER_SEND_HAS_THAT_NAME: &str = "another send has that name";
pub const PAGE_A_SEND_CARRIES_1_TO_CHANNELS: &str = "a send carries 1 to {most} channels";
pub const PAGE_THIS_ENGINE_HAS_NO_INPUTS: &str = "this engine has no inputs";
pub const PAGE_NO_CHANNEL_WITH_AN_INPUT_WOULD: &str = "no channel with an input would be left";
pub const PAGE_THE_OUTPUTS_AND_INPUTS_ARE_THE: &str = "the outputs and inputs are the hardware's: fixed";
pub const PAGE_0_TO: &str = "0 to {most} {output}";
pub const PAGE_THAT_SEND_OR_SUBSCRIPTION_IS_GONE: &str = "that send or subscription is gone";
pub const PAGE_THIS_HAS_CHANGED_MEANWHILE_NOTHING_CHANGED: &str = "This has changed meanwhile. Nothing changed; look again.";
pub const PAGE_ANOTHER_SEND_IS_CALLED_2: &str = "another send is called {name}";
pub const PAGE_THIS_PAGES_FILES_ARE_FROM_TWO: &str = "This page's files are from two versions of the engine. Reload the page.";
pub const PAGE_THE_MODULES_FIRST_PART_IS_OF: &str = "the module's first part is of another build than the page";
pub const PAGE_THE_MODULES_SECOND_PART_IS_OF: &str = "the module's second part is of another build than the first";
pub const PAGE_THE_MODULES_GLUE_IS_OF_ANOTHER: &str = "the module's glue is of another build than the page";
pub const PAGE_THE_TRACE: &str = "The trace";
pub const PAGE_THIS_VIEW: &str = "This view";
pub const PAGE_COULD_NOT_BE_LOADED_TRYING_AGAIN: &str = "{view} could not be loaded ({error}). Trying again.";
pub const PAGE_LOADING_2: &str = "Loading";
pub const PAGE_THE_ENGINE_SERVING_THIS_PAGE_IS: &str = "The engine serving this page is now {engine} (this page is from {engine2}). Reload the page.";
pub const PAGE_THE_ENGINE_SERVES_A_NEWER_COPY: &str = "The engine serves a newer copy of this page. Reload the page.";
pub const PAGE_STILL_WAITING_FOR_THE_ENGINE_TO: &str = "still waiting for the engine to say what it did; tap again";
pub const PAGE_THE_PAGE_CANNOT_REACH_THAT_ENGINE: &str = "the page cannot reach that engine now";
pub const PAGE_INPUT_SEND_CHANNEL: &str = "input {input} → send channel {value}";
pub const PAGE_REMOVING_SUBSCRIPTIONS_THAT_PLAY_ON_NO: &str = "removing subscriptions that play on no output";
pub const PAGE_CLOSED: &str = "Closed";
pub const PAGE_IT_CHANGED_SINCE: &str = "it changed since";
pub const PAGE_LOCKED_A_TAP_LOOKS: &str = "Locked: a tap looks";
pub const PAGE_KEEP_HOLDING_EACH_PRESS_SWITCHES_AT: &str = "Keep holding: each press switches at once";
pub const PAGE_UNDO_2: &str = "Undo …";
pub const PAGE_CHANGED_SINCE_2: &str = "{sum} changed since";
pub const PAGE_LOCKS_IN: &str = "Locks in";
pub const PAGE_UNFOLD: &str = "Unfold";
pub const PAGE_FOLD: &str = "Fold";
pub const PAGE_SENDS: &str = "Sends: {words}";
pub const PAGE_FOLDED: &str = "{name}: folded";
pub const PAGE_UNFOLD_2: &str = "Unfold {name}";
pub const PAGE_ADD_DANTE_OUTPUT_BLOCK: &str = "Add Dante output block";
pub const PAGE_NO_OUTPUTS_NO_SENDS: &str = "{name}: no outputs, no sends";
pub const PAGE_BEING_READ_2: &str = "{name}: being read";
pub const PAGE_MORE_OF: &str = "{do} {more} more {more2} of {name}";
pub const PAGE_NOT_DONE_3: &str = "not done: {error}";
pub const PAGE_IS_BEING_READ_TRY_AGAIN_IN: &str = "{what}: {name} is being read; try again in a moment";
pub const PAGE_NOTHING_TO_DO: &str = "nothing to do";
pub const PAGE_IS_NOT_REACHABLE_2: &str = "{what}: {name} is not reachable";
pub const PAGE_ON_TAKES_OVER_FROM: &str = "on, takes over from {was}";
pub const PAGE_THIS_ROUTE_CHANGED_AS_YOU_PRESSED: &str = "This route changed as you pressed. Nothing changed; press again.";
pub const PAGE_THE_PAGE_MOVED_AS_YOU_PRESSED: &str = "The page moved as you pressed. Nothing changed; press again.";
pub const PAGE_PAGE_OF: &str = "Page of {home}";
pub const PAGE_REPLACE_A_COMPUTER: &str = "Replace a computer";
pub const PAGE_JOIN_TWO_NETWORKS: &str = "Join two networks";
pub const PAGE_NOT_LOADED_NO_CONNECTION_TO_THE: &str = "Not loaded: no connection to the engine of this page.";
pub const PAGE_LOCKED_UNLOCK_TO_EDIT: &str = "Locked: unlock to edit";
pub const PAGE_SAVE_SET: &str = "Save set";
pub const PAGE_LOAD_SETS: &str = "Load sets";
pub const PAGE_NOT: &str = "Not";
pub const PAGE_FAULTS: &str = "Faults";
pub const PAGE_NOT_CHECKED_2: &str = "Not checked";
pub const PAGE_WARNINGS: &str = "Warnings";
pub const PAGE_DEVICES_3: &str = "Devices";
pub const PAGE_SEEN: &str = "Seen";
pub const PAGE_NOT_SEEN: &str = "Not seen";
pub const PAGE_DANTE_3: &str = "Dante: {dante} ·";
pub const PAGE_DANTE_RECEIVERS_RECEIVERS_OF_OTHER_MAKERS: &str = "{dante}Dante receivers, receivers of other makers, loudspeakers";
pub const PAGE_KEPT_ON: &str = "Kept on {names}";
pub const PAGE_NOW_2: &str = "Now";
pub const PAGE_NAME_SET: &str = "name set";
pub const PAGE_NO_SETS_SAVED: &str = "No sets saved.";
pub const PAGE_UNDO_3: &str = "Undo: {undo}";
pub const PAGE_DOWNLOAD: &str = "Download";
pub const PAGE_LOAD: &str = "Load";
pub const PAGE_WHAT: &str = "What";
pub const PAGE_CONTENTS: &str = "Contents";
pub const PAGE_ON: &str = "On";
pub const PAGE_LEFT_OUT: &str = "Left out {count}";
pub const PAGE_REPLACE_2: &str = "Replace";
pub const PAGE_SAVE: &str = "Save";
pub const PAGE_ROUTES_ONLY_NO_NAMES_CLOCKS_OR: &str = "Routes only: no names, clocks or send settings.";
pub const PAGE_NEW: &str = "New";
pub const PAGE_REPLACED: &str = "Replaced";
pub const PAGE_RECALL: &str = "Recall";
pub const PAGE_SAVED: &str = "Saved";
pub const PAGE_RECALL_IS_PLANNED_IN_EDIT_NOT: &str = "Recall is planned in Edit, not in Direct";
pub const PAGE_NOTHING_DIFFERS: &str = "Nothing differs";
pub const PAGE_AND_WHAT_IS_PLANNED: &str = "and what is planned";
pub const PAGE_REPLACE_WITH_WHAT_PLAYS_NOW: &str = "Replace {name} with what plays now{planned}?";
pub const PAGE_DELETE: &str = "Delete {name}?";
pub const PAGE_THIS_SET_IS_PROTECTED: &str = "This set is protected.";
pub const PAGE_DELETE_2: &str = "Delete";
pub const PAGE_NOT_AVAILABLE_3: &str = "Not available {count}";
pub const PAGE_DIFFERS: &str = "Differs {count}";
pub const PAGE_NOW_3: &str = "now {was}";
pub const PAGE_SAVE_OVER: &str = "Save over";
pub const PAGE_UNPROTECT: &str = "Unprotect";
pub const PAGE_PROTECT: &str = "Protect";
pub const PAGE_NOTHING_PLANNED: &str = "Nothing planned";
pub const PAGE_NOT_A_FILE_OF_SETS: &str = "{name}: not a file of sets";
pub const PAGE_ALL_SETS: &str = "All sets";
pub const PAGE_NO_ANSWER_NOTHING_WAS_SENT_2: &str = "No answer: nothing was sent. {what}";
pub const PAGE_NOT_DONE_4: &str = "{what} · not done: {why}";
pub const PAGE_CLOCK_ROLE: &str = "{name} clock role";
pub const PAGE_FORGET_TRUSTED: &str = "Forget {count} trusted";
pub const PAGE_TRUSTED: &str = "Trusted: {names}";
pub const PAGE_FORGET_THE_TRUSTED_CLOCKS_A_LEADER: &str = "Forget the {count} trusted clocks? A leader not an engine or a Dante device found is then an unknown leader again.";
pub const PAGE_TRUSTED_CLOCKS_FORGOTTEN: &str = "Trusted clocks forgotten";
pub const PAGE_FORGET: &str = "Forget";
pub const PAGE_CLOCK_ROLE_2: &str = "{name} clock role …";
pub const PAGE_CLOCK_ROLE_DONE: &str = "{name} clock role · done";
pub const PAGE_CLOCK_ROLE_NOT_DONE: &str = "{name} clock role · not done: {why}";
pub const PAGE_PLAY_HERE_OR_NEW_IDENTITY: &str = "Play here or new identity";
pub const PAGE_SPEAKERS: &str = "{engine}: speakers";
pub const PAGE_ENDED: &str = "ended {time}";
pub const PAGE_ACKNOWLEDGED: &str = "{count} acknowledged {acked_open}";
pub const PAGE_ALERTS_STANDING: &str = "Alerts, {standing} standing";
pub const PAGE_ALERTS_CLEARED: &str = "Alerts cleared";
pub const PAGE_EVENTS_CLEARED: &str = "Events cleared";
pub const PAGE_SUBSCRIPTION: &str = "Subscription {id}";
pub const PAGE_REMOVE_ON: &str = "Remove {name} on {name2}";
pub const PAGE_ON_NO_OUTPUT_2: &str = "{name} · {all} on no output";
pub const PAGE_REMOVE_THE_ON_THAT_PLAY_ON: &str = "Remove the {all} on {name} that play on no output";
pub const PAGE_REMOVE_ON_IT_PLAYS_ON_NO: &str = "Remove {what} on {name}? It plays on no output. No Undo.";
pub const PAGE_REMOVE_THE_ON_THAT_PLAY_ON_2: &str = "Remove the {what} on {name} that play on no output? Another controller may have made them and be about to give them outputs.";
pub const PAGE_REMOVE_2: &str = "{name}: remove {what}";
pub const PAGE_ADD_DANTE_OUTPUT_BLOCK_2: &str = "+ Add Dante output block";
pub const PAGE_REBALANCE: &str = "Rebalance";
pub const PAGE_ENGINES: &str = "Engines";
pub const PAGE_THE_BLOCKS_HAVE_CHANGED_MEANWHILE_LOOK: &str = "The blocks have changed meanwhile. Look, and move it again.";
pub const PAGE_ORDER_OF_THE_BLOCKS: &str = "order of the blocks";
pub const PAGE_PLACE_OF_ALT_AND_AN_ARROW: &str = "{name}, place {place} of {count}: Alt and an arrow key move it";
pub const PAGE_MOVE_UP: &str = "Move {name} up";
pub const PAGE_MOVE_DOWN: &str = "Move {name} down";
pub const PAGE_RANK_3: &str = "{name} rank";
pub const PAGE_SECONDARY: &str = "Secondary";
pub const PAGE_TAKE_OVER_NOW: &str = "Take over now";
pub const PAGE_TAKES_OVER: &str = "{name} takes over";
pub const PAGE_TAKE_OVER: &str = "Take over";
pub const PAGE_REMOVE_FROM_THE_ENGINES_THAT_SEND: &str = "Remove {name} from the engines that send Dante out?";
pub const PAGE_REMOVE_3: &str = "Remove {name}";
pub const PAGE_ADD_AN_ENGINE: &str = "Add an engine";
pub const PAGE_HOME: &str = "Home";
pub const PAGE_ADD: &str = "Add";
pub const PAGE_ADDED: &str = "{value} added";
pub const PAGE_IS_SILENT_FOR_A_MOMENT_WHILE: &str = "{name} is silent for a moment while its delay is changed to {ms} ms.";
pub const PAGE_DELAY_MS: &str = "delay {ms} ms";
pub const PAGE_CHANGE: &str = "Change";
pub const PAGE_IT_IS_THE_RIGHT_ONE: &str = "It is the right one";
pub const PAGE_THE_DEVICE_THAT_SENDS_IT_NOW: &str = "{stream}: the device that sends it now is the right one, for every channel that has it";
pub const PAGE_SIZE: &str = "Size";
pub const PAGE_SENT_BY: &str = "Sent by";
pub const PAGE_DELAY: &str = "Delay";
pub const PAGE_LABELS: &str = "Labels";
pub const PAGE_CHANNEL: &str = "Channel {value}";
pub const PAGE_ONCE_IN_DANTE_CONTROLLER: &str = "Once, in Dante Controller";
pub const PAGE_WITHOUT_A_LABEL: &str = "without a label";
pub const PAGE_RENAMED_2: &str = "{was} renamed";
pub const PAGE_WHY_IT_IS_RED: &str = "Why it is red";
pub const PAGE_USE_MS: &str = "Use {ms} ms";
pub const PAGE_DELAY_TO_DANTE_MS: &str = "delay to Dante {ms} ms";
pub const PAGE_THIS_BLOCK_WITH_A_SHORT_GAP: &str = "this block, with a short gap";
pub const PAGE_LOCATION: &str = "Location";
pub const PAGE_LOCATIONS_IN_USE: &str = "Locations in use";
pub const PAGE_ENGINE_NAME: &str = "Engine name";
pub const PAGE_READ_ONLY: &str = "Read only · {why}";
pub const PAGE_REPLACE_THIS_COMPUTER: &str = "Replace this computer";
pub const PAGE_SHOWS_WHICH_COMPUTER_THIS_IS_FOR: &str = "shows which computer this is, for 10 s";
pub const PAGE_DEVICE_3: &str = "Device";
pub const PAGE_CHANNELS: &str = "{name} channels";
pub const PAGE_ADDRESS_2: &str = "{name} address";
pub const PAGE_NEW_ADDRESS_FOR: &str = "New address for {name}";
pub const PAGE_STREAM_DESCRIPTION_OF: &str = "Stream description of {name}";
pub const PAGE_CHANNEL_2: &str = "{name} channel {value}";
pub const PAGE_IN_MISSING: &str = "In {index} (missing)";
pub const PAGE_CHANGES_THE_SOUND_NOW: &str = "Changes the sound now";
pub const PAGE_NAME_3: &str = "{name} name";
pub const PAGE_ON_2: &str = "{name} on";
pub const PAGE_SENDS_2: &str = "Sends";
pub const PAGE_INPUTS: &str = "Inputs";
pub const PAGE_DESCRIPTION: &str = "Description";
pub const PAGE_COPY: &str = "Copy";
pub const PAGE_STREAM_DESCRIPTION_SDP_OF: &str = "Stream description (SDP) of {name}";
pub const PAGE_NEW_SEND_NAME: &str = "New send name";
pub const PAGE_NEW_SEND: &str = "New send";
pub const PAGE_NEW_SEND_CHANNELS: &str = "New send channels";
pub const PAGE_NEW_SEND_FIRST_INPUT: &str = "New send first input";
pub const PAGE_FROM: &str = "from {name}";
pub const PAGE_ADD_THE_NEW_SEND: &str = "Add the new send";
pub const PAGE_REMOVE_THE_SECOND_PATH_OF: &str = "Remove the second path of {name}";
pub const PAGE_SECOND_PATH: &str = "{name} second path";
pub const PAGE_A_SECOND_PATH_ST_2022_7: &str = "a second path (ST 2022-7): its address, a.b.c.d:port";
pub const PAGE_DELAY_IN_MILLISECONDS: &str = "{name} delay in milliseconds";
pub const PAGE_PLAYS_AT_1_TO_250_MS: &str = "plays at {delay} · 1 to 250 ms, empty: automatic";
pub const PAGE_LABEL: &str = "{name} label";
pub const PAGE_ADD_THE_STREAM_DESCRIBED: &str = "Add the stream described";
pub const PAGE_PASTE_A_STREAM_DESCRIPTION_SDP: &str = "Paste a stream description (SDP)";
pub const PAGE_RECEIVES: &str = "Receives";
pub const PAGE_LABEL_2: &str = "Label";
pub const PAGE_OUTPUTS: &str = "Outputs";
pub const PAGE_PATH_2: &str = "Path 2";
pub const PAGE_COUNT: &str = "Count";
pub const PAGE_HARDWARE: &str = "{count} (hardware)";
pub const PAGE_OUTPUT: &str = "Output";
pub const PAGE_INPUT: &str = "Input";
pub const PAGE_NAME_4: &str = "{out} {index} name";
pub const PAGE_THIS_ENGINES_CLOCK_IS_NOT_READ: &str = "this engine's clock is not read yet";
pub const PAGE_HISTORY_NEWEST_FIRST: &str = "History, newest first";
pub const PAGE_HISTORY: &str = "History";
pub const PAGE_STREAM_DESCRIPTION_COPIED: &str = "Stream description copied";
pub const PAGE_COPY_NOT_DONE_REFUSED_BY_THE: &str = "Copy · not done: refused by the browser";
pub const PAGE_ADDED_TO_THE_MATRIX: &str = "{said}: added to the matrix";
pub const PAGE_A_STREAM_DESCRIPTION: &str = "a stream description";
pub const PAGE_HELP: &str = "Help";
pub const PAGE_DONE: &str = "Done · {state}";
pub const PAGE_READ_ONLY_DANTE_DEVICE: &str = "Read only · Dante device";
pub const PAGE_READ_ONLY_NOT_AN_ANYWAY_ENGINE: &str = "Read only · not an Anyway engine";
pub const PAGE_RECEIVE_STEPS: &str = "Receive steps";
pub const PAGE_FORMAT: &str = "Format";
pub const PAGE_DESTINATION: &str = "Destination";
pub const PAGE_SEEN_BY: &str = "Seen by";
pub const PAGE_IDENTITY: &str = "Identity";
pub const PAGE_FOLLOWED_BY: &str = "Followed by";
pub const PAGE_CHANNEL_NOT_DONE: &str = "{name} channel {channel} · not done: {why}";
pub const PAGE_LOCATION_2: &str = "{name} location";
pub const PAGE_RENAME_TO_WHAT_RECEIVES_IT_BY: &str = "Rename {was} to {name}? What receives it by name goes silent until pointed at the new name.";
pub const PAGE_RENAMING_A_SEND: &str = "renaming a send";
pub const PAGE_RENAME: &str = "Rename";
pub const PAGE_DELAY_NOT_DONE_1_TO_250: &str = "{name} delay · not done: 1 to 250 ms, or empty for automatic";
pub const PAGE_DELAY_2: &str = "{name} delay {typed}";
pub const PAGE_ADDRESS_NOT_DONE_A_B_C: &str = "{name} address · not done: a.b.c.d:port";
pub const PAGE_SEND_TO_WHAT_RECEIVES_IT_GOES: &str = "Send {name} to {address}? What receives it goes silent until it follows the new address.";
pub const PAGE_ADDRESS_3: &str = "{name} address {address}";
pub const PAGE_CH_3: &str = "{value}: {value2} ch";
pub const PAGE_CHANNELS_TO: &str = "channels {value} to {was}";
pub const PAGE_THIS_SEND: &str = "this send";
pub const PAGE_DROP_OF_WHAT_RECEIVES_GOES_SILENT: &str = "Drop {which} of {value}? What receives {was} goes silent.";
pub const PAGE_DROP_2: &str = "Drop";
pub const PAGE_GIVE_CHANNELS_WHAT_RECEIVES_IT_DROPS: &str = "Give {value} {value2} channels? What receives it drops out briefly while it joins again.";
pub const PAGE_TURN_OFF_EVERYTHING_THAT_RECEIVES_IT: &str = "Turn {name} off? Everything that receives it goes silent.";
pub const PAGE_TURN_OFF_ITS_OUTPUTS_GO_SILENT: &str = "Turn {name} off? Its outputs go silent.";
pub const PAGE_TURN_OFF: &str = "Turn off";
pub const PAGE_DROP_CHANNEL_OF_WHAT_RECEIVES_IT: &str = "Drop channel {value} of {name}? What receives it goes silent.";
pub const PAGE_TO_3: &str = "to {was}";
pub const PAGE_TAKE_AWAY: &str = "Take away";
pub const PAGE_RENAMED_3: &str = "{output} {id} renamed";
pub const PAGE_ADD_A_SECOND_PATH_FOR_AT: &str = "Add a second path for {name} at {address}? It joins the stream again: a short fade.";
pub const PAGE_ADD_A_SECOND_PATH_FOR_AT_2: &str = "Add a second path for {name} at {address}? It is made again to take one: its outputs drop out briefly.";
pub const PAGE_SECOND_PATH_2: &str = "{name}: second path";
pub const PAGE_A_SECOND_PATH: &str = "a second path";
pub const PAGE_AN_INPUT: &str = "an input";
pub const PAGE_A_NEW_SEND: &str = "a new send";
pub const PAGE_REMOVE_THE_SECOND_PATH_OF_IT: &str = "Remove the second path of {name}? It joins the stream again on one path: a short fade.";
pub const PAGE_SECOND_PATH_REMOVED: &str = "{name}: second path removed";
pub const PAGE_REMOVING_A_SECOND_PATH: &str = "removing a second path";
pub const PAGE_IDENTIFY_10_S: &str = "Identify, 10 s";
pub const PAGE_TONE: &str = "Tone";
pub const PAGE_A_QUIET_TONE_FOR_10_S: &str = "A quiet tone for 10 s, on the outputs with no route?";
pub const PAGE_PLAY_THE_TONE: &str = "Play the tone";
pub const PAGE_NOTHING_TO_SHOW: &str = "Nothing to show";
pub const PAGE_IDENTIFY_NOT_DONE_THAT_COMPUTER_HAS: &str = "Identify · not done: that computer has no screen or free output";
pub const PAGE_IDENTIFY_NOT_DONE: &str = "Identify · not done: {why}";
pub const PAGE_GIVE_A_NEW_ADDRESS_WHAT_RECEIVES: &str = "Give {name} a new address? What receives it goes silent until it follows the new one.";
pub const PAGE_NEW_ADDRESS: &str = "{name}: new address";
pub const PAGE_NEW_ADDRESS_2: &str = "New address";
pub const PAGE_FEEDS_IT: &str = "Feeds it";
pub const PAGE_IT_FEEDS: &str = "It feeds";
pub const PAGE_FROM_HERE_ONE_STEP_EACH_WAY: &str = "From here · {device_name}, one step each way";
pub const PAGE_LATE_2: &str = "Late";
pub const PAGE_SEND_RECEIVE_WHERE_IT_GOES: &str = "Send → receive → where it goes";
pub const PAGE_IN_THE_LAST_2_S: &str = "In the last 2 s";
pub const PAGE_LEVELS_OF_OF_DEVICES: &str = "Levels of {followed} of {of} devices";
pub const PAGE_NOT_ANYWAY_DEVICES: &str = "Not Anyway devices: {names}";
pub const PAGE_NOT_OPENED_NOT_ON_THE_LOCAL: &str = "Not opened, not on the local network: {names}";
pub const PAGE_MORE_NOT_OPENED_AT_MOST: &str = "{not_opened} more not opened (at most {most})";
pub const PAGE_CANNOT_START_THE_CONTROL_ENGINE_DID: &str = "Cannot start: the control engine did not load ({why})";
pub const PAGE_NO_SYSTEM_FILE_FROM_THIS_ENGINE: &str = "No system file from this engine. Load a saved one.";
pub const PAGE_ANSWERS_AT_NOTHING_CHANGED: &str = "{name} answers at {other}. Nothing changed.";
pub const PAGE_NOT_DONE_THE_REASON_IS_IN: &str = "Not done. The reason is in the history of the new computer.";
pub const PAGE_THE_PLACE_HAS_BYTES_A_PAGE: &str = "The place has {count} bytes; a page can send {most}.";
pub const PAGE_SETS_AND_DANTE_OUTPUT_BLOCKS_TO: &str = "Sets and Dante output blocks to {title} …";
pub const PAGE_DANTE_OUTPUT_BLOCKS_TOO_LARGE_FOR: &str = "Dante output blocks: too large for a page";
pub const PAGE_LOOKING_FOR_ON_THE_NETWORK: &str = "Looking for {name} on the network";
pub const PAGE_IS_NOW: &str = "{was} is now {name}";
pub const PAGE_FILE: &str = "File {name}";
pub const PAGE_NEEDS_AN_UPDATE: &str = "needs an update";
pub const PAGE_IN_USE: &str = "in use";
pub const PAGE_BROKEN: &str = "Broken";
pub const PAGE_BROKEN_COMPUTER: &str = "Broken computer";
pub const PAGE_ON_3: &str = "{name} · on";
pub const PAGE_NEW_COMPUTER: &str = "New computer";
pub const PAGE_CHOOSE: &str = "Choose";
pub const PAGE_TAKEN_OVER: &str = "Taken over";
pub const PAGE_AUDIO: &str = "Audio";
pub const PAGE_RECEIVED_STREAM: &str = "received stream";
pub const PAGE_WITH_THEIR_ROUTES_CHANNEL_NAMES_AND: &str = "with their routes, channel names and delays";
pub const PAGE_PTP_ROLE_DANTE_OUTPUT_BLOCKS_DEVICE: &str = "PTP role, Dante output blocks, device ID";
pub const PAGE_STATE_OF: &str = "State of";
pub const PAGE_KEPT_ON_THE_NEW_COMPUTER: &str = "Kept on the new computer";
pub const PAGE_SOUND_DEVICE_START_OPTIONS: &str = "Sound device, start options";
pub const PAGE_BECOMES_ITS_OWN_SENDS_END_MUST: &str = "{name} becomes {name2}. Its own sends end. {name3} must be switched off.";
pub const PAGE_NO_NEW_COMPUTER_CHOSEN: &str = "No new computer chosen";
pub const PAGE_PLACE: &str = "Place";
pub const PAGE_TAKEN_BY_ANOTHER_COMPUTER: &str = "Taken by another computer";
pub const PAGE_ADDRESS_NOT_KNOWN: &str = "address not known";
pub const PAGE_PLAYS_3: &str = "plays {key}";
pub const PAGE_THE_OTHER_ADDRESS: &str = "the other address";
pub const PAGE_PLAYS_AS_AGAIN_THE_COMPUTER_AT: &str = "{name} plays as {name2} again. The computer at {address} must be switched off.";
pub const PAGE_PLAYS_4: &str = "{name} plays";
pub const PAGE_PLAY_HERE: &str = "Play here";
pub const PAGE_NEW_2: &str = "new {key}";
pub const PAGE_BECOMES_A_NEW_COMPUTER_WITH_NO: &str = "{name} becomes a new computer with no routes. Its files are kept as *.before-place.";
pub const PAGE_NEW_IDENTITY: &str = "New identity …";
pub const PAGE_IS_A_NEW_COMPUTER: &str = "{name} is a new computer";
pub const PAGE_NEW_IDENTITY_2: &str = "New identity";
pub const PAGE_TWO_COMPUTERS_WITH_ONE_IDENTITY: &str = "Two computers with one identity";
pub const PAGE_SILENT_3: &str = "silent {key}";
pub const PAGE_THE_COMPUTER_AT_STOPS_PLAYING_AND: &str = "The computer at {host} stops playing and sending.";
pub const PAGE_AT_IS_SILENT: &str = "{name} at {host} is silent";
pub const PAGE_SILENCE: &str = "Silence";
pub const PAGE_SILENCE_THIS_ONE: &str = "Silence this one";
pub const PAGE_NOT_IN_THE_SYSTEM_FILE: &str = "Not in the system file: {names}";
pub const PAGE_KEPT: &str = "Kept";
pub const PAGE_SAVE_SYSTEM: &str = "Save system";
pub const PAGE_LOAD_SYSTEM: &str = "Load system";
pub const PAGE_THE_FILE_HOLDS_ALL_NAMES_ADDRESSES: &str = "The file holds all names, addresses and routes.";
pub const PAGE_KB: &str = "{number} KB";
pub const PAGE_NO_REPORT: &str = "{who}: no report: {why}";
pub const PAGE_THE_SAME_CODE_IS_THE_SAME: &str = "the same code is the same name, address or identity in all parts";
pub const PAGE_NEVER_SEND_THIS_FILE_IT_SAYS: &str = "Never send this file: it says what the codes in the report stand for. It is for you alone.";
pub const PAGE_A_CODE_THAT_IS_NOT_HERE: &str = "A code that is not here was kept by its engine: people, folders, sound cards, computers' own names.";
pub const PAGE_DOES_NOT_ANSWER: &str = "does not answer";
pub const PAGE_ITS_VERSION_GIVES_NO_REPORT_NEEDS: &str = "its version{version} gives no report; needs an update";
pub const PAGE_NO_REPORT_FROM: &str = "No report from";
pub const PAGE_SAVE_REPORT: &str = "Save report";
pub const PAGE_SAVE_CODE_LIST: &str = "Save code list";
pub const PAGE_NEW_REPORT: &str = "New report";
pub const PAGE_NAMES_ADDRESSES_AND_IDENTITIES_ARE_REPLACED: &str = "Names, addresses and identities are replaced by codes. Code list: what they stand for, not for sending. Nothing is sent by this page.";
pub const PAGE_OF_ANSWERED: &str = "{done} of {many} answered";
pub const PAGE_MAKE_REPORT: &str = "Make report";
pub const PAGE_NO_ENGINE_CHOSEN: &str = "No engine chosen";
pub const PAGE_LOG_VERSIONS_COMPUTER_NETWORK_CLOCK_ROUTES: &str = "Log, versions, computer, network, clock, routes, alerts. Shown here before it is saved. Nothing is sent by this page.";
pub const PAGE_NOT_CHECKED_COUNT: &str = "Not checked {count}";
pub const PAGE_FROM_HOSTS: &str = "from {addresses}";
pub const PAGE_SET_RESTORED: &str = "{name} restored";
pub const PAGE_SET_REPLACED: &str = "{name} replaced";
pub const PAGE_SET_DELETED: &str = "{name} deleted";
pub const PAGE_SET_SAVED: &str = "{name} saved";
pub const PAGE_RECEIVE_ARROW: &str = "Receive →";
pub const PAGE_SEND_ARROW: &str = "Send ↓";
pub const PAGE_WORD_ON: &str = "on";
pub const PAGE_WORD_OFF: &str = "off";
pub const PAGE_WORD_UNKNOWN: &str = "unknown";
pub const PAGE_WORD_NONE: &str = "none";
pub const PAGE_WORD_YES: &str = "yes";
pub const PAGE_WORD_NO: &str = "no";
pub const PAGE_WORD_LOST: &str = "lost";
pub const PAGE_WORD_LATE: &str = "late";
pub const PAGE_WORD_PLAYING: &str = "playing";
pub const PAGE_WORD_SENDING: &str = "sending";
pub const PAGE_WORD_RECEIVES: &str = "receives";
pub const PAGE_WORD_SENDS: &str = "sends";
pub const PAGE_WORD_SOFTWARE: &str = "software";
pub const PAGE_WORD_HARDWARE: &str = "hardware";
pub const PAGE_WORD_LOADING: &str = "loading";
pub const PAGE_WORD_TODAY: &str = "today";
pub const PAGE_WORD_YESTERDAY: &str = "yesterday";
pub const PAGE_WORD_REFUSED: &str = "refused";
pub const PAGE_WORD_PLANNED: &str = "planned";
pub const PAGE_WORD_PINNED: &str = "pinned";
pub const PAGE_WORD_REPLACED: &str = "replaced";
pub const PAGE_WORD_DIFFERS: &str = "differs";
pub const PAGE_WORD_IDENTIFY: &str = "Identify";
pub const PAGE_WORD_PRIORITY2: &str = "Priority2";
pub const PAGE_WORD_PRIORITY1: &str = "Priority1";
pub const PAGE_WORD_ANYWAY_ROUTE_ENGINE: &str = "Anyway Route engine";
pub const PAGE_WORD_MOVE: &str = "Move";
pub const PAGE_FOUND_BY_WORD: &str = "Found by";
pub const PAGE_PLAYS_ON_WORD: &str = "Plays on";
pub const PAGE_WORD_CONNECTED: &str = "connected";
pub const PAGE_NOT_SEEN_BY_A_SET: &str = "Dante receivers, receivers of other makers, loudspeakers";

/// By tag, then by key.
pub const LANGUAGES: &[(&str, &[(&str, &str)])] = &[
    ("en-x-pirate", &[
        ("dante_same_tab", "Same tab, matey"),
        ("dante_restart", "(careen her if asked)"),
        ("dante_starting", "Weighin’ anchor"),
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
        ("dante_more", "{a} an’ {count} more"),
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
        ("page_described", "Charted by hand"),
        ("page_stream_not_found", "the stream be nowhere on the horizon"),
        ("page_no_input", "Nobody aboard"),
        ("page_sends_silence", "sends but the hush"),
        ("page_numbers_stay", "Nobody aboard: naught but hush, the channels keep their berths"),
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
        ("page_language", "Arr! Language"),
        ("page_turned_off", "Arr! turned off"),
        ("page_the_stream_is_found_not_playing", "the stream be found, not playin’ yet"),
        ("page_two_sources_on_the_network_carry", "two sources on the seas o’ the network carry its name"),
        ("page_its_format_cannot_be_played_here", "Arr! its format cannot be played here"),
        ("page_this_computer_has_no_sound_device", "this ’ere computer ’as no sound device"),
        ("page_no_outputs_are_given_to_it", "no outputs be given to it"),
        ("page_held_over_this_devices_limit", "held: over this device’s limit"),
        ("page_the_engine_no_longer_has_it", "the engine no longer ’as it, or don’t take that value"),
        ("page_the_engine_refused_it_a_bad", "Arr! the engine refused it (a bad name or value)"),
        ("page_the_engine_has_no_room_for", "the engine ’as no room for another subscription"),
        ("page_the_engine_could_not_save_its", "Arr! the engine could not save its patch"),
        ("page_the_engine_does_not_do_that", "the engine don’t do that"),
        ("page_the_engines_patch_is_pinned_or", "the engine’s patch be pinned, or another controller ’as locked it"),
        ("page_the_engine_did_not_answer_in", "Arr! the engine did not answer in time"),
        ("page_the_engine_does_not_let_this", "the engine don’t let this controller change it"),
        ("page_the_engine_answered", "Arr! the engine answered {other}"),
        ("page_this_engine_has_not_been_read", "this engine ’as not been read yet; try again in a moment"),
        ("page_this_engines_state_is_being_read", "this engine’s state be being read again; try again in a moment"),
        ("page_out", "Arr! Out"),
        ("page_in", "Arr! In"),
        ("page_send_2", "Arr! Send {value}"),
        ("page_a_name_cannot_be_empty", "Arr! a name cannot be empty"),
        ("page_a_name_cannot_hold_a_control", "Arr! a name cannot hold a control character"),
        ("page_a_name_holds_at_most_255", "Arr! a name holds at most 255 bytes"),
        ("page_a_name_holds_at_most_255_2", "Arr! a name holds at most 255 characters"),
        ("page_the_matrix_moved_as_you_pressed", "Arr! The matrix moved as you pressed. Nothing changed; press again."),
        ("page_the_stream_has_no_name", "the stream ’as no name"),
        ("page_the_streams_name_holds_a_control", "the stream’s name holds a control character"),
        ("page_the_streams_name_is_longer_than", "the stream’s name be longer than 255 bytes"),
        ("page_that_route_is_not_there", "that route be not there"),
        ("page_channel_takes_an_input", "Arr! channel {value} takes an input"),
        ("page_channels_take_inputs", "Arr! channels {value} take inputs"),
        ("page_the_card_no_longer_has_give", "{which} the card no longer ’as: give {value} back first{value2}"),
        ("page_that_send_is_gone", "that send be gone"),
        ("page_this_engine_has_no_such_input", "this engine ’as no such input"),
        ("page_no_such_channel", "Arr! no such channel"),
        ("page_a_send_carries_at_most_channels", "Arr! a send carries at most {most} channels"),
        ("page_a_send_needs_an_input_on", "Arr! a send needs an input on at least one channel"),
        ("page_no_name", "Arr! (no name)"),
        ("page_primary", "Arr! Primary"),
        ("page_backup", "Arr! Backup"),
        ("page_auto", "Arr! Auto"),
        ("page_leader", "Arr! Leader"),
        ("page_follower", "Arr! Follower"),
        ("page_locking", "Arr! Locking"),
        ("page_idle", "Arr! Idle"),
        ("page_devices_the_engines_found_are_shown", "{most} devices the engines found be shown; {passed_over} more be not (this app follows at most {most2} found devices at once)"),
        ("page_fault_state", "Arr! Fault: state {value}"),
        ("page_fault_2", "Arr! Fault: {value}"),
        ("page_dante_output_blocks", "Arr! Dante output blocks"),
        ("page_patch_file", "Arr! patch file"),
        ("page_sound_output", "Arr! sound output"),
        ("page_use", "Arr! Use {value}"),
        ("page_use_the_first_one", "Arr! Use the first one"),
        ("page_clocks", "Arr! Clocks"),
        ("page_domain", "Arr! domain {value}"),
        ("page_ptp_clock_not_locked", "Arr! PTP clock not locked"),
        ("page_dropouts_possible", "Arr! Dropouts possible."),
        ("page_ptp_leader_changed", "Arr! PTP leader changed"),
        ("page_no_audio_received", "Arr! No audio received"),
        ("page_no_packets", "Arr! No packets."),
        ("page_ptp_sync_lost", "Arr! PTP sync lost"),
        ("page_the_stream_is_timed_by_ptp", "The stream be timed by PTP."),
        ("page_playout_not_stable", "Arr! Playout not stable"),
        ("page_repeated_resync_dropouts_possible", "Arr! Repeated resync. Dropouts possible."),
        ("page_packets_arrive_late", "Arr! Packets arrive late"),
        ("page_patch_file_damaged", "Arr! Patch file damaged"),
        ("page_running_on_the_previous_copy", "Arr! Running on the previous copy."),
        ("page_patch_file_not_readable", "Arr! Patch file not readable"),
        ("page_running_with_an_empty_patch", "Arr! Running with an empty patch."),
        ("page_changes_not_saved", "Arr! Changes not saved"),
        ("page_read_only_lost_at_a_restart", "Arr! Read-only. Lost at a restart."),
        ("page_patch_pinned", "Arr! Patch pinned"),
        ("page_changes_are_refused", "Changes be refused."),
        ("page_patch_file_edited_by_hand", "Arr! Patch file edited by hand"),
        ("page_stream_list_full", "Arr! Stream list full"),
        ("page_not_all_streams_are_listed", "Not all streams be listed."),
        ("page_device_list_full", "Arr! Device list full"),
        ("page_not_all_devices_are_listed", "Not all devices be listed."),
        ("page_dns_sd_announcement_incomplete", "Arr! DNS-SD announcement incomplete"),
        ("page_ptp_leader_changes_repeatedly", "Arr! PTP leader changes repeatedly"),
        ("page_two_hosts_send_as_ptp_leader", "Arr! Two hosts send as PTP leader"),
        ("page_ptp_leader_time_jumped", "Arr! PTP leader time jumped"),
        ("page_ptp_path_delay_jumped", "Arr! PTP path delay jumped"),
        ("page_clock_role_changed_remotely", "Arr! Clock role changed remotely"),
        ("page_ptp_traffic_too_high", "Arr! PTP traffic too high"),
        ("page_ptp_step_held", "Arr! PTP step held"),
        ("page_running_on_the_time_before_the", "Running on the time afore the step."),
        ("page_ptp_leader_refused", "Arr! PTP leader refused"),
        ("page_not_in_the_trusted_leader_list", "Arr! Not in the trusted-leader list."),
        ("page_source_replaced_at_its_address", "Arr! Source replaced at its address"),
        ("page_silent", "Arr! Silent."),
        ("page_source_unit_replaced", "Arr! Source unit replaced"),
        ("page_not_confirmed_as_the_right_unit", "Arr! Not confirmed as the right unit."),
        ("page_duplicate_device_id", "Arr! Duplicate device ID"),
        ("page_nmos_system_changed", "Arr! NMOS system changed"),
        ("page_nmos_system_on_another_ptp_domain", "Arr! NMOS system on another PTP domain"),
        ("page_nmos_heartbeat_interval_too_long", "Arr! NMOS heartbeat interval too long"),
        ("page_address_shared_by_two_devices", "Arr! Address shared by two devices"),
        ("page_patch_exceeds_device_limits", "Arr! Patch exceeds device limits"),
        ("page_not_all_of_it_runs", "Not all o’ it runs."),
        ("page_nmos_registration_refused", "Arr! NMOS registration refused"),
        ("page_audio_stops_repeatedly", "Arr! Audio stops repeatedly"),
        ("page_source_not_confirmed", "Arr! Source not confirmed"),
        ("page_possibly_another_device", "Arr! Possibly another device."),
        ("page_channels_missing_in_stream", "Arr! Channels missing in stream"),
        ("page_output_not_present", "Arr! Output not present"),
        ("page_output_not_opened", "Arr! Output not opened"),
        ("page_lost_at_a_restart", "Arr! Lost at a restart."),
        ("page_playing_on_spare_output", "Arr! Playing on spare output"),
        ("page_dante_output_address_shared", "Arr! Dante output: address shared"),
        ("page_dante_output_receiver_replaced", "Arr! Dante output: receiver replaced"),
        ("page_dante_output_no_audio", "Arr! Dante output: no audio"),
        ("page_dante_output_source_on_another_clock", "Arr! Dante output: source on another clock"),
        ("page_dante_output_duplicate_name", "Arr! Dante output: duplicate name"),
        ("page_dante_output_file_fault", "Arr! Dante output: file fault"),
        ("page_dante_output_source_not_confirmed", "Arr! Dante output: source not confirmed"),
        ("page_dante_outputs_removed", "Arr! Dante outputs removed"),
        ("page_dante_output_two_versions", "Arr! Dante output: two versions"),
        ("page_dante_output_packets_lost", "Arr! Dante output: packets lost"),
        ("page_previous_stream_still_received", "Arr! Previous stream still received"),
        ("page_another_ptp_program_on_this_computer", "Another PTP program on this ’ere computer"),
        ("page_duplicate_device_name", "Arr! Duplicate device name"),
        ("page_replaced_device_is_back", "Replaced device be back"),
        ("page_place_taken_by_another_computer", "Arr! Place taken by another computer"),
        ("page_joined_network_no_cable", "Joined seas o’ the network: no cable"),
        ("page_joined_network_another_clock_leads", "Joined seas o’ the network: another clock leads"),
        ("page_joined_network_time_not_followed", "Joined seas o’ the network: time not followed"),
        ("page_source", "Arr! Source: {what}"),
        ("page_trace", "Arr! Trace"),
        ("page_details", "Arr! Details"),
        ("page_dante_out", "Arr! Dante out"),
        ("page_this_engine_has_no_such_dante", "this engine ’as no such Dante output block"),
        ("page_does_not_hear", "don’t hear"),
        ("page_on_the_network", "on the seas o’ the network"),
        ("page_state_unknown", "Arr! State unknown"),
        ("page_the_page_cannot_reach_this_engine", "Arr! the page cannot reach this engine now"),
        ("page_silent_2", "Arr! Silent"),
        ("page_device_view_aes67_config", "Arr! Device View, AES67 Config"),
        ("page_enabled", "Arr! Enabled"),
        ("page_rtp_multicast_address_prefix", "Arr! RTP Multicast Address Prefix"),
        ("page_routing", "Arr! Routing"),
        ("page_ns", "{ns} ns, arr"),
        ("page_s", "{value} µs, arr"),
        ("page_ms", "{value} ms, arr"),
        ("page_no_ptp_clock_runs_until_a", "no PTP clock runs until a stream be received or sent, or the clock be pinned"),
        ("page_follows", "Arr! Follows"),
        ("page_offset", "Arr! Offset"),
        ("page_jitter", "Arr! Jitter"),
        ("page_steadiness", "Arr! Steadiness"),
        ("page_timestamping", "Arr! Timestamping"),
        ("page_not_reachable", "Arr! not reachable"),
        ("page_not_reported_by_this_device", "Arr! not reported by this device"),
        ("page_not_read_yet", "Arr! not read yet"),
        ("page_unknown", "Arr! unknown ({why})"),
        ("page_leading_it_serves_as_a_ptp", "Arr! leading: it serves as a PTP leader"),
        ("page_following_locked", "Arr! following, locked"),
        ("page_following_not_locked_yet", "Arr! following, not locked yet"),
        ("page_alone_free_running_no_leader", "alone: free-runnin’ (no leader)"),
        ("page_idle_2", "Arr! idle: {most}"),
        ("page_no_ptp_clock", "Arr! no PTP clock"),
        ("page_domain_2", "{words}, domain {value}, arr"),
        ("page_nobody_it_leads", "no soul: it leads"),
        ("page_offsetscaledlogvariance", "{value} (offsetScaledLogVariance), arr"),
        ("page_a_dante_device_anyway_cannot_set", "Arr! a Dante device: Anyway cannot set it. To pin it, make it Preferred Leader in Dante Controller."),
        ("page_not_an_anyway_engine_anyway_cannot", "Arr! not an Anyway engine: Anyway cannot set it. Set its priority1 by hand (Anyway Clock: [aes70] enabled = true in its clock.toml puts it on this page)."),
        ("page_are_both_pinned_in_domain_the", "{names} be both pinned {kept} in domain {domain}: the better quality, then the lower identity, wins. Set one to another role."),
        ("page_announces_priority1_as_a_pinned_clock", "{value} announces priority1 {value2}, as a pinned clock does: it ranks with the pins by its quality. {value3}, arr"),
        ("page_follow", "{value} follow{value2} {value3}, arr"),
        ("page_rank", "Arr! (rank {value})"),
        ("page_rival", "Arr! Rival"),
        ("page_it_leads_but_ranks_above_it", "Arr! It leads, but {value} ranks above it (rank 1)."),
        ("page_idle_3", "Arr! Idle: {most}"),
        ("page_role", "Arr! Role"),
        ("page_rank_2", "Arr! Rank"),
        ("page_unknown_its_clock_only_follows_or", "unknown (its clock only follows, or ’as not said its own)"),
        ("page_of_clocks_seen_in_domain", "{value} o’ {value2} clocks seen in domain {value3}"),
        ("page_quality", "Arr! Quality"),
        ("page_class_accuracy_variance_priority1_priority2", "Arr! class {value}, accuracy {value2}, variance {value3} (priority1 {value4}, priority2 {value5})"),
        ("page_warning", "Arr! Warning"),
        ("page_unknown_not_reported_by_this_engine", "Arr! unknown (not reported by this engine)"),
        ("page_to", "{value} to {value2}, arr"),
        ("page_path_delay", "Arr! Path delay"),
        ("page_jitter_last_minute", "Arr! Jitter, last minute"),
        ("page_leader_changes", "Arr! Leader changes"),
        ("page_last_s", "Arr! Last {value} s"),
        ("page_locked_s_of", "locked {locked} s o’ {value}"),
        ("page_path_delay_last_s", "Arr! Path delay, last {value} s"),
        ("page_jitter_last_s", "Arr! Jitter, last {value} s"),
        ("page_unknown_leader", "Arr! unknown leader {id}"),
        ("page_won_by_priority_priority1", "Arr! won by priority (priority1 {p})"),
        ("page_won_by_quality_class_accuracy_priority1", "Arr! won by quality (class {cls}, accuracy {value}, priority1 {p})"),
        ("page_unknown_leader_2", "Arr! unknown leader {id}: {why}"),
        ("page_priority1_over_a_better_clock_class", "Arr! priority1 {p} over {value}, a better clock (class {value2})"),
        ("page_priority1_not_a_pin", "Arr! priority1 {p}, not a pin"),
        ("page_leader_by_priority", "Arr! leader by priority {name}: {why}"),
        ("page_alarm", "Arr! Alarm"),
        ("page_class_accuracy_variance_priority1", "Arr! class {value}, accuracy {value2}, variance {value3} (priority1 {value4})"),
        ("page_set_by", "Arr! Set by"),
        ("page_other_clock", "Arr! Other clock {value}"),
        ("page_domain_3", "Arr! Domain"),
        ("page_never_lead", "Arr! Never lead"),
        ("page_network", "Arr! Network"),
        ("page_dante_device", "Arr! Dante device"),
        ("page_device_view", "Arr! Device View"),
        ("page_device_restart", "Arr! Device restart"),
        ("page_if_asked", "Arr! If asked"),
        ("page_routing_device_create_multicast_flow", "Arr! Routing, Device, Create Multicast Flow"),
        ("page_create", "Arr! Create"),
        ("page_matrix", "Arr! Matrix"),
        ("page_route", "Arr! Route"),
        ("page_not_visible_from_here", "Arr! Not visible from here"),
        ("page_not_found_now", "Arr! Not found now"),
        ("page_found_by", "Arr! Found by {names}"),
        ("page_no_aes67_flow_announced_takes_up", "Arr! No AES67 flow announced; takes up to 60 s"),
        ("page_after_the_flow", "Arr! After the flow"),
        ("page_plays_on", "Arr! Plays on {names}"),
        ("page_not_routed", "Arr! Not routed"),
        ("page_nmos_scheduled", "Arr! NMOS, scheduled"),
        ("page_the_device", "Arr! the device"),
        ("page_a_paired_controller", "Arr! a paired controller"),
        ("page_a_site_member", "Arr! a site member"),
        ("page_an_engine", "Arr! an engine"),
        ("page_source_2", "Arr! source {value}"),
        ("page_viewer", "Arr! Viewer"),
        ("page_operator", "Arr! Operator"),
        ("page_admin", "Arr! Admin"),
        ("page_role_2", "Arr! role {value}"),
        ("page_normal", "Arr! Normal"),
        ("page_initializing", "Arr! Initializing"),
        ("page_updating", "Arr! Updating"),
        ("page_fault_3", "Arr! Fault"),
        ("page_shutdown", "Arr! Shutdown"),
        ("page_state", "Arr! state {value}"),
        ("page_being_read", "Arr! being read"),
        ("page_this_engine_is_being_read", "this engine be being read"),
        ("page_pinned_its_patch_file_decides_and", "pinned: its patch file decides, an’ changes be refused"),
        ("page_locked_by_another_controller", "Arr! locked by another controller"),
        ("page_your_access_is_viewer_changes_need", "your access be viewer: changes need an operator"),
        ("page_needs_admin", "Arr! needs admin"),
        ("page_your_access_is_operator_this_needs", "your access be operator: this needs an admin"),
        ("page_now", "{value}: now {now}, arr"),
        ("page_page", "Arr! Page"),
        ("page_metrics", "Arr! Metrics"),
        ("page_model", "Arr! Model"),
        ("page_version", "Arr! Version"),
        ("page_device_id", "Arr! Device ID"),
        ("page_address", "Arr! Address"),
        ("page_uptime", "Arr! Uptime"),
        ("page_state_2", "Arr! State"),
        ("page_access", "Arr! Access"),
        ("page_patch", "Arr! Patch"),
        ("page_pinned", "Arr! Pinned"),
        ("page_out_missing", "{ch} → Out {value} (missing), arr"),
        ("page_path_1_down", "Arr! path 1 down"),
        ("page_path_2_down", "Arr! path 2 down"),
        ("page_ch", "{value} ch · {value2} {value3} · {value4}, arr"),
        ("page_virtual_card_in_out", "Arr! Virtual card, {value} in, {value2} out"),
        ("page_sound_device_in_out", "Arr! Sound device, {value} in, {value2} out"),
        ("page_card", "Arr! Card"),
        ("page_input_delay", "Arr! Input delay"),
        ("page_endpoint", "Arr! endpoint {id}"),
        ("page_is_a_dante_device_it_is", "{value} be a Dante device: it be set up in Dante Controller"),
        ("page_this_device_is_gone", "This device be gone"),
        ("page_is_an_aes70_device_not_an", "{name} be an AES70 device, not an Anyway engine: it ’as no page here"),
        ("page_is_being_read", "{name} be being read"),
        ("page_has_not_answered_yet", "{name} ’as not answered yet"),
        ("page_no_source", "Arr! No source"),
        ("page_ptp_leader", "Arr! PTP leader"),
        ("page_ptp_locked", "Arr! PTP locked"),
        ("page_ptp_not_locked", "Arr! PTP not locked"),
        ("page_ptp_free_running", "PTP free-runnin’"),
        ("page_no_ptp", "Arr! No PTP"),
        ("page_remove", "Arr! Remove"),
        ("page_remove_all", "Arr! Remove all"),
        ("page_checking", "Arr! Checking"),
        ("page_live", "Arr! Live"),
        ("page_connecting", "Arr! Connecting"),
        ("page_not_reachable_2", "Arr! Not reachable"),
        ("page_of_live", "{live} o’ {total} live"),
        ("page_no_answer", "Arr! No answer"),
        ("page_lost", "Arr! Lost"),
        ("page_no_device", "Arr! No device"),
        ("page_no_answer_from", "Arr! No answer from {name}"),
        ("page_connection_to_lost", "Arr! Connection to {name} lost"),
        ("page_connecting_to", "Arr! Connecting to {name}"),
        ("page_connected_to_live", "Arr! Connected to {name}, Live"),
        ("page_connected_to_live_of_devices_live", "Connected to {name}, Live, {live} o’ {total} devices live"),
        ("page_of_devices_live", "{live} o’ {total} devices live"),
        ("page_1_of_computers_runs_an_older", "1 o’ {live} computers runs an older version"),
        ("page_of_computers_run_an_older_version", "{value} o’ {live} computers run an older version"),
        ("page_since", "Arr! since {value}"),
        ("page_another_device_answers_here_now_also", "Arr! Another device answers here now, also named {now}."),
        ("page_connected_to_now_was", "Arr! Connected to {now} now (was {was})."),
        ("page_no_location", "Arr! No location"),
        ("page_use_2", "Arr! Use {text}?"),
        ("page_in_use_by", "Arr! In use by {value}"),
        ("page_keep", "Arr! Keep {value}"),
        ("page_let_go_to_trace", "Arr! let go to trace"),
        ("page_edits_wait_for_take", "Arr! Edits wait for TAKE"),
        ("page_let_go_to_disconnect", "Arr! let go to disconnect"),
        ("page_let_go_to_connect", "Arr! let go to connect"),
        ("page_cannot_route", "Arr! cannot route: {what}"),
        ("page_off", "Arr! Off"),
        ("page_listen", "Arr! Listen"),
        ("page_out_2", "Arr! Out {output}"),
        ("page_is_not_reachable", "be not reachable"),
        ("page_jack", "Arr! Jack"),
        ("page_has_only_output_now", "{name} ’as only {has} output{value} now"),
        ("page_is_not_here", "be not here"),
        ("page_could_not_be_opened", "Arr! could not be opened"),
        ("page_this_device", "Arr! This device"),
        ("page_no_aes67_flow", "Arr! no AES67 flow"),
        ("page_to_hear_it_here_turn_on", "To hear it here, turn on AES67 an’ create a multicast flow in Dante Controller"),
        ("page_not_sending", "Not sendin’"),
        ("page_khz", "{value} kHz, arr"),
        ("page_not_found_on_the_network", "not found on the seas o’ the network"),
        ("page_another_stream_has_this_name_picked", "another stream ’as this name: picked, this one plays; when it goes, the other takes over"),
        ("page_no_streams", "Arr! no streams"),
        ("page_no_sends", "Arr! no sends"),
        ("page_on_no_output", "{value} {value2} on no output, arr"),
        ("page_this_phone", "Arr! This phone"),
        ("page_format_not_read", "Arr! format not read: {what}"),
        ("page_encoding_not_read", "Arr! encoding not read: {what}"),
        ("page_profile_not_read", "Arr! profile not read: {what}"),
        ("page_encrypted_stream", "Arr! encrypted stream"),
        ("page_sample_rate_too_high", "Arr! sample rate too high"),
        ("page_channels_at_most_64", "Arr! channels, at most 64"),
        ("page_no_text", "Arr! no text"),
        ("page_bytes_at_most", "Arr! bytes at most"),
        ("page_is_already_known", "be already known"),
        ("page_not_ready", "Arr! Not ready: {what}"),
        ("page_ready", "Arr! Ready: {what}"),
        ("page_ready_2", "Arr! Ready,"),
        ("page_not_checked", "Arr! not checked"),
        ("page_multicast", "Arr! Multicast: {what}"),
        ("page_igmp_querier", "Arr! IGMP querier: {what}"),
        ("page_cable", "Arr! Cable: {what}"),
        ("page_ptp_clock", "Arr! PTP clock: {what}"),
        ("page_sound", "Arr! Sound: {what}"),
        ("page_patch_file_2", "Arr! Patch file: {what}"),
        ("page_discovery", "Arr! Discovery: {what}"),
        ("page_message_address", "Arr! Message address: {what}"),
        ("page_check", "Arr! Check: {what}"),
        ("page_not_read", "Arr! not read"),
        ("page_device", "Arr! Device: {what}"),
        ("page_state_3", "Arr! State: {what}"),
        ("page_state_not_normal", "Arr! State: not normal"),
        ("page_version_2", "Arr! Version: {what}"),
        ("page_devices_2", "Arr! Devices: {what}"),
        ("page_ptp_leaders", "Arr! PTP leaders: {what}"),
        ("page_versions", "Arr! Versions: {what}"),
        ("page_changes_waiting_for_take", "Changes waitin’ for TAKE: {what}"),
        ("page_no_device_list_open_the_set", "Arr! No device list: open the set in Sets"),
        ("page_not_seen_in_set", "Arr! Not seen, in set"),
        ("page_routes", "Arr! Routes: {what}"),
        ("page_alerts", "Arr! Alerts: {what}"),
        ("page_state_not_known", "Arr! state not known"),
        ("page_packets_late_or_lost", "Arr! packets late or lost"),
        ("page_late_packets_not_counted_yet", "Arr! late packets not counted yet"),
        ("page_little_headroom", "Arr! little headroom"),
        ("page_headroom_not_read", "Arr! headroom not read"),
        ("page_not_locked", "Arr! not locked"),
        ("page_no_leader", "Arr! no leader"),
        ("page_leader_not_known", "Arr! leader not known"),
        ("page_in_domain", "Arr! in domain"),
        ("page_dante_blocks", "Arr! Dante blocks: {what}"),
        ("page_dante_block_not_sent", "Arr! Dante block not sent: {what}"),
        ("page_dante_no_spare", "Arr! Dante: no spare"),
        ("page_dante", "Arr! Dante: {what}"),
        ("page_does_not_stand_by", "don’t stand by"),
        ("page_own_checks_update_needed", "Arr! Own checks: update needed"),
        ("page_own_checks", "Arr! Own checks: {what}"),
        ("page_own_checks_list_cut_short", "Arr! Own checks: list cut short"),
        ("page_at", "{value} at {value2}, arr"),
        ("page_it_is_right", "It be right"),
        ("page_change_over", "Arr! Change over"),
        ("page_to_the_one_at", "Arr! to the one at {to}"),
        ("page_accept_this_unit", "Arr! Accept this unit"),
        ("page_to_its_device_at", "Arr! to its device at {to}"),
        ("page_play_it", "Arr! Play it"),
        ("page_its_the_same_device_play_it", "It’s the same device: play it"),
        ("page_now_uses_this_address", "{value} now uses this address., arr"),
        ("page_a_name_holds_at_most_64", "Arr! a name holds at most 64 characters"),
        ("page_as_now", "Arr! as now"),
        ("page_differ", "{value} differ, arr"),
        ("page_not_available", "{value} not available, arr"),
        ("page_not_found_2", "Arr! not found"),
        ("page_has_no_channel", "{value} ’as no channel {channel}"),
        ("page_out_3", "{value} Out {output}, arr"),
        ("page_at_2", "Arr! at {value}"),
        ("page_device_2", "Arr! device {value}"),
        ("page_the_set_is_not_there_any", "The set be not there any more."),
        ("page_loading", "Arr! Loading …"),
        ("page_matched_by_name_only", "Arr! Matched by name only"),
        ("page_all", "Arr! All"),
        ("page_all_routes_now", "Arr! All routes now"),
        ("page_planned_changes", "Arr! Planned changes: {what}"),
        ("page_no_device_here_can_keep_sets", "Arr! No device here can keep sets."),
        ("page_sets_loaded", "Arr! Sets loaded"),
        ("page_nothing_to_undo", "Arr! Nothing to undo."),
        ("page_nothing_to_save_no_receive_is", "Nothing to save: no receive be reachable."),
        ("page_replace", "Arr! Replace {name}?"),
        ("page_renamed", "Arr! Renamed"),
        ("page_not_protected", "Arr! Not protected"),
        ("page_protected", "Arr! Protected"),
        ("page_there_is_a_set_named", "There be a set named"),
        ("page_no_input_device", "Arr! no input device"),
        ("page_an_input_picked_is_beyond_the", "an input picked be beyond the device’s"),
        ("page_failed_trying_again", "Arr! failed, trying again"),
        ("page_a_format_it_cannot_send", "Arr! a format it cannot send"),
        ("page_another_device_announces_its_address", "Arr! another device announces its address"),
        ("page_another_device_announces_its_name", "Arr! another device announces its name"),
        ("page_looking_for_the_stream_or_no", "Arr! looking for the stream, or no sound device"),
        ("page_its_state_is_not_known", "its state be not known"),
        ("page_the_last_minute", "Arr! the last minute"),
        ("page_the_last_s", "Arr! the last {value} s"),
        ("page_packet_lost", "Arr! packet lost"),
        ("page_packets_lost", "Arr! packets lost"),
        ("page_gap_played", "Arr! gap played"),
        ("page_gaps_played", "Arr! gaps played"),
        ("page_playing_with_dropouts_in", "Arr! Playing with dropouts · {total} in {value}"),
        ("page_playing", "Arr! Playing"),
        ("page_its_subscription_is_turned_off", "its subscription be turned off"),
        ("page_no_outputs", "Arr! No outputs"),
        ("page_no_sound_arriving", "No sound arrivin’"),
        ("page_error", "Arr! error {value}"),
        ("page_its_state_has_not_been_read", "its state ’as not been read yet"),
        ("page_nothing_connected", "naught connected"),
        ("page_khz_2", "{encoding} {khz} kHz, arr"),
        ("page_changed_since", "Arr! changed since"),
        ("page_previous", "Arr! Previous: {what}"),
        ("page_no_response_from", "Arr! No response from"),
        ("page_another_send_is_called", "another send be called"),
        ("page_cannot_tell_them_apart", "Arr! cannot tell them apart"),
        ("page_this_engine_has_no_such_output", "this engine ’as no such output"),
        ("page_it_is_not_certain_that_this", "It be not certain that this be still"),
        ("page_press_again_to_change_it", "Arr! . Press again to change it"),
        ("page_is_another_device_now", "be another device now"),
        ("page_is_being_read_2", "be being read"),
        ("page_was_removed", "Arr! was removed"),
        ("page_edit", "Arr! Edit"),
        ("page_in_2", "Arr! In {value}"),
        ("page_undone", "Arr! Undone"),
        ("page_not_undone", "Arr! Not undone"),
        ("page_not_available_2", "Arr! not available"),
        ("page_direct", "Arr! Direct"),
        ("page_take", "Arr! Take {value}"),
        ("page_not_connected_take_waits", "Arr! Not connected: TAKE waits"),
        ("page_the_last_take_waits_for", "Arr! The last TAKE waits for"),
        ("page_the_list_has_just_changed", "The list ’as just changed"),
        ("page_wait_take_or_cancel_first", "{value} wait: TAKE or CANCEL first, arr"),
        ("page_cancelled", "{value} cancelled, arr"),
        ("page_is_not_received_by", "be not received by"),
        ("page_has_no_room_for_it", "’as no room for it"),
        ("page_another_change_on_this_device_failed", "Arr! another change on this device failed"),
        ("page_no_answer_2", "Arr! no answer"),
        ("page_taken", "{all} taken, arr"),
        ("page_of_taken", "{value} o’ {all} taken"),
        ("page_not_before", "{out}, {before} not afore"),
        ("page_locks_in_30_s", "Arr! Locks in 30 s"),
        ("page_each_press_switches_at_once", "Arr! Each press switches at once"),
        ("page_planned_off", "Arr! planned off"),
        ("page_planned_on", "Arr! planned on"),
        ("page_also_starts", "Arr! also starts: {what}"),
        ("page_drop", "Arr! Drop: {what}"),
        ("page_planned", "{value} planned, arr"),
        ("page_nothing_changes_until_take", "Arr! Nothing changes until TAKE."),
        ("page_plan_again", "Arr! Plan again"),
        ("page_of_changes_failed", "{value} o’ {value2} changes failed"),
        ("page_not_done", "Arr! not done"),
        ("page_current", "Arr! Current: {what}"),
        ("page_current_route_not_confirmed", "Arr! Current route not confirmed."),
        ("page_taken_2", "Arr! Taken {value}"),
        ("page_not_taken", "Arr! Not taken"),
        ("page_also_started", "Arr! also started: {what}"),
        ("page_the_card_no_longer_has_this", "the card no longer ’as this input"),
        ("page_found_on_the_network", "found on the seas o’ the network"),
        ("page_sent_on", "Arr! sent on"),
        ("page_receive_2", "Arr! receive {value}"),
        ("page_not_reported", "Arr! not reported"),
        ("page_dante_output_block", "Arr! Dante output block"),
        ("page_this_dante_output_block_was_removed", "Arr! this Dante output block was removed"),
        ("page_the_card_no_longer_has_this_2", "the card no longer ’as this output"),
        ("page_listen_2", "Arr! Listen {value}"),
        ("page_not_received_anywhere", "Arr! not received anywhere"),
        ("page_no_send_carries_it", "Arr! no send carries it"),
        ("page_level", "Arr! level {value}"),
        ("page_dante_2", "Arr! Dante"),
        ("page_playing_lost_late", "playin’ · {value} lost · {value2} late"),
        ("page_0_received_in_2_s_since", "Arr! 0 received in 2 s · since"),
        ("page_its_other_receive", "Arr! its other receive,"),
        ("page_its_other_receives", "Arr! its other receives,"),
        ("page_after_a_problem", "Arr! after a problem"),
        ("page_this_phone_2", "{value} · this phone, arr"),
        ("page_packet_timed", "{value} · packet-timed, arr"),
        ("page_upstream_to_where_the_sound_starts", "{value}, upstream to where the sound starts, arr"),
        ("page_starts", "Arr! Starts"),
        ("page_ends", "Arr! Ends"),
        ("page_also_from", "Arr! Also from {value}"),
        ("page_open", "Arr! Open {name}"),
        ("page_alert", "Arr! Alert"),
        ("page_downstream_receive", "{value}, downstream: {receives} receive{value2}, arr"),
        ("page_downstream_receive_2", "Arr! downstream: {receives} receive{value}"),
        ("page_ch_2", "{value} · {value2} ch, arr"),
        ("page_look_for_new_versions", "Arr! Look for new versions"),
        ("page_one_computer_asks_anyway_audio_once", "One computer asks anyway.audio once a day. It sends naught about you. Nothing be installed."),
        ("page_the_site_sees_an_internet_address", "The site sees an internet address an’ the time, as with any web page."),
        ("page_update_order_one_at_a_time", "Update order: one at a time, the next once this one be Live again. The sound o’ each stops for a few seconds."),
        ("page_update_its_package_then_anyway_route", "Arr! Update its package; then `anyway-route status` there gives the restart command"),
        ("page_no_answer_yet", "Arr! No answer yet."),
        ("page_never_asks_set_on_the_computer", "{name} never asks: set on the computer., arr"),
        ("page_cant_ask_no_curl_on_the", "{name} can’t ask: no curl on the computer."),
        ("page_never_asks_not_a_released_version", "{name} never asks: not a released version., arr"),
        ("page_is_out_this_system_runs", "{newest} be out. This system runs {value}."),
        ("page_newest", "Arr! Newest: {newest}."),
        ("page_newest_asked", "Arr! Newest: {newest}. Asked {when}."),
        ("page_newest_asked_by", "Arr! Newest: {newest}. Asked {when} by {by}."),
        ("page_anyway_route", "Arr! Anyway Route"),
        ("page_reload", "Arr! Reload"),
        ("page_views", "Arr! Views"),
        ("page_cancel", "Arr! Cancel"),
        ("page_undo", "Arr! Undo"),
        ("page_list", "Arr! List"),
        ("page_sets", "Arr! Sets"),
        ("page_all_devices", "Arr! All devices"),
        ("page_ready_check", "Arr! Ready check"),
        ("page_dante_out_2", "Arr! Dante out ↓"),
        ("page_8_ms", "Arr! +8 ms"),
        ("page_from_the_other_network", "from the other seas o’ the network"),
        ("page_close", "Arr! Close"),
        ("page_pair_a_phone", "Arr! Pair a phone"),
        ("page_qr_code_to_pair_a_phone", "Arr! QR code to pair a phone with this engine"),
        ("page_scan_with_the_anyway_app_it", "Arr! Scan with the Anyway app: it connects to this engine at the addresses in the code, with no multicast."),
        ("page_settings", "Arr! Settings"),
        ("page_hide", "Arr! Hide"),
        ("page_show_the_update_order", "Arr! Show the update order"),
        ("page_hide_this_version", "Arr! Hide this version"),
        ("page_show_versions", "Arr! Show versions"),
        ("page_signal_tree", "Arr! Signal tree"),
        ("page_problems_only", "Arr! Problems only"),
        ("page_from_here", "Arr! From here"),
        ("page_from_here_device", "Arr! From here: device"),
        ("page_lost_and_late_the_last_2", "Lost an’ late: the last 2 s."),
        ("page_trust_leaders", "Arr! Trust leaders"),
        ("page_networks", "Arr! Networks"),
        ("page_alerts_2", "Arr! Alerts"),
        ("page_computers_that_do_not_answer", "Arr! Computers that do not answer"),
        ("page_alerts_ended", "Arr! Alerts ended"),
        ("page_clear", "Arr! Clear"),
        ("page_alerts_acknowledged", "Arr! Alerts acknowledged"),
        ("page_report", "Arr! Report"),
        ("page_events", "Arr! Events"),
        ("page_events_newest_first", "Arr! Events, newest first"),
        ("page_keep_2", "Arr! Keep"),
        ("page_this_page_needs_javascript_and_webassembly", "This page needs JavaScript an’ WebAssembly."),
        ("page_source_agpl", "Arr! Source (AGPL)"),
        ("page_from_in", "Arr! from {from} in {other}"),
        ("page_other_device", "Arr! other device"),
        ("page_since_2", "{text} since {time}, arr"),
        ("page_over", "Arr! Over"),
        ("page_to_2", "{computer} · {other} to {home}, arr"),
        ("page_not_read_2", "Arr! Not read: {why}"),
        ("page_not_done_2", "Arr! Not done: {why}"),
        ("page_under_way", "Arr! Under way"),
        ("page_no_computer_here_can_join_networks", "Arr! No computer here can join networks."),
        ("page_at_3", "Arr! At"),
        ("page_computer", "Arr! Computer"),
        ("page_no_answer_from_this_computer", "No answer from this ’ere computer."),
        ("page_make_the_primary_clock", "Arr! Make {name} the primary clock"),
        ("page_set_as_the_preferred_leader_at", "Arr! Set {name} as the preferred leader at the device itself."),
        ("page_this_computer", "Arr! This computer"),
        ("page_is_in_one_network_joining_needs", "{computer} be in one seas o’ the network. Joining needs a second seas o’ the network port, with a cable to the other seas o’ the network."),
        ("page_port", "Arr! Port"),
        ("page_look_at_this_network", "Look at this seas o’ the network"),
        ("page_name", "Arr! Name"),
        ("page_name_2", "{heading}: name, arr"),
        ("page_this_network", "This seas o’ the network"),
        ("page_the_other_network", "The other seas o’ the network"),
        ("page_when_joined", "Arr! When joined"),
        ("page_later", "Arr! Later"),
        ("page_after_a_time_jump", "Arr! After a time jump"),
        ("page_time_jump_follows_by_itself", "Arr! Time jump: follows by itself"),
        ("page_time_jump_ask_first", "Arr! Time jump: ask first"),
        ("page_join", "Arr! Join"),
        ("page_not_now", "Arr! Not now"),
        ("page_since_3", "Arr! Since"),
        ("page_to_do", "Arr! To do"),
        ("page_plug_in_the_cable", "Arr! Plug in the cable: {computer}, {split}"),
        ("page_brought_over_to", "Arr! Brought over to {home}"),
        ("page_stream", "Arr! Stream"),
        ("page_plays_2", "Arr! Plays"),
        ("page_ends_what_plays_it_in_goes", "{name} ends. What plays it in {home} goes silent., arr"),
        ("page_accept_this_device", "Arr! Accept this device"),
        ("page_streams_in", "Arr! Streams in {other}"),
        ("page_find", "Arr! Find"),
        ("page_of_in_use", "{count} o’ {most} in use"),
        ("page_not_possible", "Arr! Not possible: {why}"),
        ("page_brought_over", "Arr! Brought over"),
        ("page_bring_over", "Arr! Bring over {first}–{min}"),
        ("page_bring_over_2", "Arr! Bring over"),
        ("page_none", "Arr! None"),
        ("page_no_streams_in_yet", "Arr! No streams in {other} yet"),
        ("page_brought_over_from_go_silent", "{count} brought over from {other} go silent., arr"),
        ("page_end_join", "Arr! End join"),
        ("page_maker", "Arr! Maker"),
        ("page_firmware", "Arr! Firmware"),
        ("page_in_calls_of_its_own", "in calls o’ its own"),
        ("page_not_reported_by", "{what} not reported by {who}., arr"),
        ("page_lost_2", "{what} lost, arr"),
        ("page_late", "{late} late, arr"),
        ("page_missing_s", "Arr! missing {missing_seconds} s"),
        ("page_in_the_last_minute", "{names} in the last minute, arr"),
        ("page_nothing_lost_in_the_last_minute", "naught lost in the last minute"),
        ("page_not_graded_yet", "Arr! not graded yet"),
        ("page_not_heard_another_page_listens_or", "Not heard: another page listens, or the send be gone."),
        ("page_press_again_to_play", "Arr! Press again to play."),
        ("page_last_heard", "{reason}; last heard {time}, arr"),
        ("page_no_answer_nothing_was_sent", "no answer: naught was sent"),
        ("page_give_the_second_paths_address_as", "give the second path’s address as a.b.c.d:port"),
        ("page_that_subscription_is_gone", "that subscription be gone"),
        ("page_it_has_a_second_path_already", "it ’as a second path already: remove it first"),
        ("page_that_is_the_first_paths_address", "that be the first path’s address"),
        ("page_this_engine_has_no_redundant_set", "this engine ’as no redundant set free"),
        ("page_a_route_of_it_is_on", "a route o’ it be on an output the card no longer ’as, which would be lost: give the output back first"),
        ("page_it_has_no_second_path", "it ’as no second path"),
        ("page_none_of_them_plays_on_no", "none o’ them plays on no output any more"),
        ("page_take_2", "Arr! Take"),
        ("page_a_name_must_be_text", "Arr! a name must be text"),
        ("page_a_name_holds_at_most_bytes", "Arr! a name holds at most {most} bytes"),
        ("page_a_label_cannot_hold_a_comma", "Arr! a label cannot hold a comma"),
        ("page_tree", "Arr! Tree"),
        ("page_kind", "Arr! Kind"),
        ("page_leader_followed_by", "Arr! Leader {clock} · followed by {names}"),
        ("page_another_send_has_that_name", "another send ’as that name"),
        ("page_a_send_carries_1_to_channels", "Arr! a send carries 1 to {most} channels"),
        ("page_this_engine_has_no_inputs", "this engine ’as no inputs"),
        ("page_no_channel_with_an_input_would", "Arr! no channel with an input would be left"),
        ("page_the_outputs_and_inputs_are_the", "the outputs an’ inputs be the hardware’s: fixed"),
        ("page_0_to", "Arr! 0 to {most} {output}"),
        ("page_that_send_or_subscription_is_gone", "that send or subscription be gone"),
        ("page_this_has_changed_meanwhile_nothing_changed", "This ’as changed meanwhile. Nothing changed; look again."),
        ("page_another_send_is_called_2", "another send be called {name}"),
        ("page_this_pages_files_are_from_two", "This page’s files be from two versions o’ the engine. Reload the page."),
        ("page_the_modules_first_part_is_of", "the module’s first part be o’ another build than the page"),
        ("page_the_modules_second_part_is_of", "the module’s second part be o’ another build than the first"),
        ("page_the_modules_glue_is_of_another", "the module’s glue be o’ another build than the page"),
        ("page_the_trace", "Arr! The trace"),
        ("page_this_view", "Arr! This view"),
        ("page_could_not_be_loaded_trying_again", "{view} could not be loaded ({error}). Trying again., arr"),
        ("page_loading_2", "Arr! Loading"),
        ("page_the_engine_serving_this_page_is", "The engine serving this page be now {engine} (this page be from {engine2}). Reload the page."),
        ("page_the_engine_serves_a_newer_copy", "The engine serves a newer copy o’ this page. Reload the page."),
        ("page_still_waiting_for_the_engine_to", "still waitin’ for the engine to say what it did; tap again"),
        ("page_the_page_cannot_reach_that_engine", "Arr! the page cannot reach that engine now"),
        ("page_input_send_channel", "Arr! input {input} → send channel {value}"),
        ("page_removing_subscriptions_that_play_on_no", "Arr! removing subscriptions that play on no output"),
        ("page_closed", "Arr! Closed"),
        ("page_it_changed_since", "Arr! it changed since"),
        ("page_locked_a_tap_looks", "Arr! Locked: a tap looks"),
        ("page_keep_holding_each_press_switches_at", "Arr! Keep holding: each press switches at once"),
        ("page_undo_2", "Arr! Undo …"),
        ("page_changed_since_2", "{sum} changed since, arr"),
        ("page_locks_in", "Arr! Locks in"),
        ("page_unfold", "Arr! Unfold"),
        ("page_fold", "Arr! Fold"),
        ("page_sends", "Arr! Sends: {words}"),
        ("page_folded", "{name}: folded, arr"),
        ("page_unfold_2", "Arr! Unfold {name}"),
        ("page_add_dante_output_block", "Arr! Add Dante output block"),
        ("page_no_outputs_no_sends", "{name}: no outputs, no sends, arr"),
        ("page_being_read_2", "{name}: being read, arr"),
        ("page_more_of", "{do} {more} more {more2} o’ {name}"),
        ("page_not_done_3", "Arr! not done: {error}"),
        ("page_is_being_read_try_again_in", "{what}: {name} be being read; try again in a moment"),
        ("page_nothing_to_do", "naught to do"),
        ("page_is_not_reachable_2", "{what}: {name} be not reachable"),
        ("page_on_takes_over_from", "Arr! on, takes over from {was}"),
        ("page_this_route_changed_as_you_pressed", "Arr! This route changed as you pressed. Nothing changed; press again."),
        ("page_the_page_moved_as_you_pressed", "Arr! The page moved as you pressed. Nothing changed; press again."),
        ("page_page_of", "Page o’ {home}"),
        ("page_replace_a_computer", "Arr! Replace a computer"),
        ("page_join_two_networks", "Arr! Join two networks"),
        ("page_not_loaded_no_connection_to_the", "Not loaded: no connection to the engine o’ this page."),
        ("page_locked_unlock_to_edit", "Arr! Locked: unlock to edit"),
        ("page_save_set", "Arr! Save set"),
        ("page_load_sets", "Arr! Load sets"),
        ("page_not", "Arr! Not"),
        ("page_faults", "Arr! Faults"),
        ("page_not_checked_2", "Arr! Not checked"),
        ("page_warnings", "Arr! Warnings"),
        ("page_devices_3", "Arr! Devices"),
        ("page_seen", "Arr! Seen"),
        ("page_not_seen", "Arr! Not seen"),
        ("page_dante_3", "Arr! Dante: {dante} ·"),
        ("page_dante_receivers_receivers_of_other_makers", "{dante}Dante receivers, receivers o’ other makers, loudspeakers"),
        ("page_kept_on", "Arr! Kept on {names}"),
        ("page_now_2", "Arr! Now"),
        ("page_name_set", "Arr! name set"),
        ("page_no_sets_saved", "Arr! No sets saved."),
        ("page_undo_3", "Arr! Undo: {undo}"),
        ("page_download", "Arr! Download"),
        ("page_load", "Arr! Load"),
        ("page_what", "Arr! What"),
        ("page_contents", "Arr! Contents"),
        ("page_on", "Arr! On"),
        ("page_left_out", "Arr! Left out {count}"),
        ("page_replace_2", "Arr! Replace"),
        ("page_save", "Arr! Save"),
        ("page_routes_only_no_names_clocks_or", "Arr! Routes only: no names, clocks or send settings."),
        ("page_new", "Arr! New"),
        ("page_replaced", "Arr! Replaced"),
        ("page_recall", "Arr! Recall"),
        ("page_saved", "Arr! Saved"),
        ("page_recall_is_planned_in_edit_not", "Recall be planned in Edit, not in Direct"),
        ("page_nothing_differs", "Arr! Nothing differs"),
        ("page_and_what_is_planned", "an’ what be planned"),
        ("page_replace_with_what_plays_now", "Arr! Replace {name} with what plays now{planned}?"),
        ("page_delete", "Arr! Delete {name}?"),
        ("page_this_set_is_protected", "This set be protected."),
        ("page_delete_2", "Arr! Delete"),
        ("page_not_available_3", "Arr! Not available {count}"),
        ("page_differs", "Arr! Differs {count}"),
        ("page_now_3", "Arr! now {was}"),
        ("page_save_over", "Arr! Save over"),
        ("page_unprotect", "Arr! Unprotect"),
        ("page_protect", "Arr! Protect"),
        ("page_nothing_planned", "Arr! Nothing planned"),
        ("page_not_a_file_of_sets", "{name}: not a file o’ sets"),
        ("page_all_sets", "Arr! All sets"),
        ("page_no_answer_nothing_was_sent_2", "No answer: naught was sent. {what}"),
        ("page_not_done_4", "{what} · not done: {why}, arr"),
        ("page_clock_role", "{name} clock role, arr"),
        ("page_forget_trusted", "Arr! Forget {count} trusted"),
        ("page_trusted", "Arr! Trusted: {names}"),
        ("page_forget_the_trusted_clocks_a_leader", "Forget the {count} trusted clocks? A leader not an engine or a Dante device found be then an unknown leader again."),
        ("page_trusted_clocks_forgotten", "Arr! Trusted clocks forgotten"),
        ("page_forget", "Arr! Forget"),
        ("page_clock_role_2", "{name} clock role …, arr"),
        ("page_clock_role_done", "{name} clock role · done, arr"),
        ("page_clock_role_not_done", "{name} clock role · not done: {why}, arr"),
        ("page_play_here_or_new_identity", "Arr! Play here or new identity"),
        ("page_speakers", "{engine}: speakers, arr"),
        ("page_ended", "Arr! ended {time}"),
        ("page_acknowledged", "{count} acknowledged {acked_open}, arr"),
        ("page_alerts_standing", "Arr! Alerts, {standing} standing"),
        ("page_alerts_cleared", "Arr! Alerts cleared"),
        ("page_events_cleared", "Arr! Events cleared"),
        ("page_subscription", "Arr! Subscription {id}"),
        ("page_remove_on", "Arr! Remove {name} on {name2}"),
        ("page_on_no_output_2", "{name} · {all} on no output, arr"),
        ("page_remove_the_on_that_play_on", "Arr! Remove the {all} on {name} that play on no output"),
        ("page_remove_on_it_plays_on_no", "Arr! Remove {what} on {name}? It plays on no output. No Undo."),
        ("page_remove_the_on_that_play_on_2", "Remove the {what} on {name} that play on no output? Another controller may have made them an’ be about to give them outputs."),
        ("page_remove_2", "{name}: remove {what}, arr"),
        ("page_add_dante_output_block_2", "Arr! + Add Dante output block"),
        ("page_rebalance", "Arr! Rebalance"),
        ("page_engines", "Arr! Engines"),
        ("page_the_blocks_have_changed_meanwhile_look", "The blocks have changed meanwhile. Look, an’ move it again."),
        ("page_order_of_the_blocks", "order o’ the blocks"),
        ("page_place_of_alt_and_an_arrow", "{name}, place {place} o’ {count}: Alt an’ an arrow key move it"),
        ("page_move_up", "Arr! Move {name} up"),
        ("page_move_down", "Arr! Move {name} down"),
        ("page_rank_3", "{name} rank, arr"),
        ("page_secondary", "Arr! Secondary"),
        ("page_take_over_now", "Arr! Take over now"),
        ("page_takes_over", "{name} takes over, arr"),
        ("page_take_over", "Arr! Take over"),
        ("page_remove_from_the_engines_that_send", "Arr! Remove {name} from the engines that send Dante out?"),
        ("page_remove_3", "Arr! Remove {name}"),
        ("page_add_an_engine", "Arr! Add an engine"),
        ("page_home", "Arr! Home"),
        ("page_add", "Arr! Add"),
        ("page_added", "{value} added, arr"),
        ("page_is_silent_for_a_moment_while", "{name} be silent for a moment while its delay be changed to {ms} ms."),
        ("page_delay_ms", "Arr! delay {ms} ms"),
        ("page_change", "Arr! Change"),
        ("page_it_is_the_right_one", "Arr! It is the right one"),
        ("page_the_device_that_sends_it_now", "{stream}: the device that sends it now be the right one, for every channel that ’as it"),
        ("page_size", "Arr! Size"),
        ("page_sent_by", "Arr! Sent by"),
        ("page_delay", "Arr! Delay"),
        ("page_labels", "Arr! Labels"),
        ("page_channel", "Arr! Channel {value}"),
        ("page_once_in_dante_controller", "Arr! Once, in Dante Controller"),
        ("page_without_a_label", "Arr! without a label"),
        ("page_renamed_2", "{was} renamed, arr"),
        ("page_why_it_is_red", "Why it be red"),
        ("page_use_ms", "Arr! Use {ms} ms"),
        ("page_delay_to_dante_ms", "Arr! delay to Dante {ms} ms"),
        ("page_this_block_with_a_short_gap", "Arr! this block, with a short gap"),
        ("page_location", "Arr! Location"),
        ("page_locations_in_use", "Arr! Locations in use"),
        ("page_engine_name", "Arr! Engine name"),
        ("page_read_only", "Arr! Read only · {why}"),
        ("page_replace_this_computer", "Replace this ’ere computer"),
        ("page_shows_which_computer_this_is_for", "shows which computer this be, for 10 s"),
        ("page_device_3", "Arr! Device"),
        ("page_channels", "{name} channels, arr"),
        ("page_address_2", "{name} address, arr"),
        ("page_new_address_for", "Arr! New address for {name}"),
        ("page_stream_description_of", "Stream description o’ {name}"),
        ("page_channel_2", "{name} channel {value}, arr"),
        ("page_in_missing", "Arr! In {index} (missing)"),
        ("page_changes_the_sound_now", "Arr! Changes the sound now"),
        ("page_name_3", "{name} name, arr"),
        ("page_on_2", "{name} on, arr"),
        ("page_sends_2", "Arr! Sends"),
        ("page_inputs", "Arr! Inputs"),
        ("page_description", "Arr! Description"),
        ("page_copy", "Arr! Copy"),
        ("page_stream_description_sdp_of", "Stream description (SDP) o’ {name}"),
        ("page_new_send_name", "Arr! New send name"),
        ("page_new_send", "Arr! New send"),
        ("page_new_send_channels", "Arr! New send channels"),
        ("page_new_send_first_input", "Arr! New send first input"),
        ("page_from", "Arr! from {name}"),
        ("page_add_the_new_send", "Arr! Add the new send"),
        ("page_remove_the_second_path_of", "Remove the second path o’ {name}"),
        ("page_second_path", "{name} second path, arr"),
        ("page_a_second_path_st_2022_7", "Arr! a second path (ST 2022-7): its address, a.b.c.d:port"),
        ("page_delay_in_milliseconds", "{name} delay in milliseconds, arr"),
        ("page_plays_at_1_to_250_ms", "Arr! plays at {delay} · 1 to 250 ms, empty: automatic"),
        ("page_label", "{name} label, arr"),
        ("page_add_the_stream_described", "Arr! Add the stream described"),
        ("page_paste_a_stream_description_sdp", "Arr! Paste a stream description (SDP)"),
        ("page_receives", "Arr! Receives"),
        ("page_label_2", "Arr! Label"),
        ("page_outputs", "Arr! Outputs"),
        ("page_path_2", "Arr! Path 2"),
        ("page_count", "Arr! Count"),
        ("page_hardware", "{count} (hardware), arr"),
        ("page_output", "Arr! Output"),
        ("page_input", "Arr! Input"),
        ("page_name_4", "{out} {index} name, arr"),
        ("page_this_engines_clock_is_not_read", "this engine’s clock be not read yet"),
        ("page_history_newest_first", "Arr! History, newest first"),
        ("page_history", "Arr! History"),
        ("page_stream_description_copied", "Arr! Stream description copied"),
        ("page_copy_not_done_refused_by_the", "Arr! Copy · not done: refused by the browser"),
        ("page_added_to_the_matrix", "{said}: added to the matrix, arr"),
        ("page_a_stream_description", "Arr! a stream description"),
        ("page_help", "Arr! Help"),
        ("page_done", "Arr! Done · {state}"),
        ("page_read_only_dante_device", "Arr! Read only · Dante device"),
        ("page_read_only_not_an_anyway_engine", "Arr! Read only · not an Anyway engine"),
        ("page_receive_steps", "Arr! Receive steps"),
        ("page_format", "Arr! Format"),
        ("page_destination", "Arr! Destination"),
        ("page_seen_by", "Arr! Seen by"),
        ("page_identity", "Arr! Identity"),
        ("page_followed_by", "Arr! Followed by"),
        ("page_channel_not_done", "{name} channel {channel} · not done: {why}, arr"),
        ("page_location_2", "{name} location, arr"),
        ("page_rename_to_what_receives_it_by", "Arr! Rename {was} to {name}? What receives it by name goes silent until pointed at the new name."),
        ("page_renaming_a_send", "Arr! renaming a send"),
        ("page_rename", "Arr! Rename"),
        ("page_delay_not_done_1_to_250", "{name} delay · not done: 1 to 250 ms, or empty for automatic, arr"),
        ("page_delay_2", "{name} delay {typed}, arr"),
        ("page_address_not_done_a_b_c", "{name} address · not done: a.b.c.d:port, arr"),
        ("page_send_to_what_receives_it_goes", "Arr! Send {name} to {address}? What receives it goes silent until it follows the new address."),
        ("page_address_3", "{name} address {address}, arr"),
        ("page_ch_3", "{value}: {value2} ch, arr"),
        ("page_channels_to", "Arr! channels {value} to {was}"),
        ("page_this_send", "Arr! this send"),
        ("page_drop_of_what_receives_goes_silent", "Drop {which} o’ {value}? What receives {was} goes silent."),
        ("page_drop_2", "Arr! Drop"),
        ("page_give_channels_what_receives_it_drops", "Arr! Give {value} {value2} channels? What receives it drops out briefly while it joins again."),
        ("page_turn_off_everything_that_receives_it", "Arr! Turn {name} off? Everything that receives it goes silent."),
        ("page_turn_off_its_outputs_go_silent", "Arr! Turn {name} off? Its outputs go silent."),
        ("page_turn_off", "Arr! Turn off"),
        ("page_drop_channel_of_what_receives_it", "Drop channel {value} o’ {name}? What receives it goes silent."),
        ("page_to_3", "Arr! to {was}"),
        ("page_take_away", "Arr! Take away"),
        ("page_renamed_3", "{output} {id} renamed, arr"),
        ("page_add_a_second_path_for_at", "Arr! Add a second path for {name} at {address}? It joins the stream again: a short fade."),
        ("page_add_a_second_path_for_at_2", "Add a second path for {name} at {address}? It be made again to take one: its outputs drop out briefly."),
        ("page_second_path_2", "{name}: second path, arr"),
        ("page_a_second_path", "Arr! a second path"),
        ("page_an_input", "Arr! an input"),
        ("page_a_new_send", "Arr! a new send"),
        ("page_remove_the_second_path_of_it", "Remove the second path o’ {name}? It joins the stream again on one path: a short fade."),
        ("page_second_path_removed", "{name}: second path removed, arr"),
        ("page_removing_a_second_path", "Arr! removing a second path"),
        ("page_identify_10_s", "Arr! Identify, 10 s"),
        ("page_tone", "Arr! Tone"),
        ("page_a_quiet_tone_for_10_s", "Arr! A quiet tone for 10 s, on the outputs with no route?"),
        ("page_play_the_tone", "Arr! Play the tone"),
        ("page_nothing_to_show", "Arr! Nothing to show"),
        ("page_identify_not_done_that_computer_has", "Identify · not done: that computer ’as no screen or free output"),
        ("page_identify_not_done", "Arr! Identify · not done: {why}"),
        ("page_give_a_new_address_what_receives", "Arr! Give {name} a new address? What receives it goes silent until it follows the new one."),
        ("page_new_address", "{name}: new address, arr"),
        ("page_new_address_2", "Arr! New address"),
        ("page_feeds_it", "Arr! Feeds it"),
        ("page_it_feeds", "Arr! It feeds"),
        ("page_from_here_one_step_each_way", "Arr! From here · {device_name}, one step each way"),
        ("page_late_2", "Arr! Late"),
        ("page_send_receive_where_it_goes", "Arr! Send → receive → where it goes"),
        ("page_in_the_last_2_s", "Arr! In the last 2 s"),
        ("page_levels_of_of_devices", "Levels o’ {followed} o’ {of} devices"),
        ("page_not_anyway_devices", "Arr! Not Anyway devices: {names}"),
        ("page_not_opened_not_on_the_local", "Not opened, not on the local seas o’ the network: {names}"),
        ("page_more_not_opened_at_most", "{not_opened} more not opened (at most {most}), arr"),
        ("page_cannot_start_the_control_engine_did", "Arr! Cannot start: the control engine did not load ({why})"),
        ("page_no_system_file_from_this_engine", "Arr! No system file from this engine. Load a saved one."),
        ("page_answers_at_nothing_changed", "{name} answers at {other}. Nothing changed., arr"),
        ("page_not_done_the_reason_is_in", "Not done. The reason be in the history o’ the new computer."),
        ("page_the_place_has_bytes_a_page", "The place ’as {count} bytes; a page can send {most}."),
        ("page_sets_and_dante_output_blocks_to", "Sets an’ Dante output blocks to {title} …"),
        ("page_dante_output_blocks_too_large_for", "Arr! Dante output blocks: too large for a page"),
        ("page_looking_for_on_the_network", "Looking for {name} on the seas o’ the network"),
        ("page_is_now", "{was} be now {name}"),
        ("page_file", "Arr! File {name}"),
        ("page_needs_an_update", "Arr! needs an update"),
        ("page_in_use", "Arr! in use"),
        ("page_broken", "Arr! Broken"),
        ("page_broken_computer", "Arr! Broken computer"),
        ("page_on_3", "{name} · on, arr"),
        ("page_new_computer", "Arr! New computer"),
        ("page_choose", "Arr! Choose"),
        ("page_taken_over", "Arr! Taken over"),
        ("page_audio", "Arr! Audio"),
        ("page_received_stream", "Arr! received stream"),
        ("page_with_their_routes_channel_names_and", "with their routes, channel names an’ delays"),
        ("page_ptp_role_dante_output_blocks_device", "Arr! PTP role, Dante output blocks, device ID"),
        ("page_state_of", "State o’"),
        ("page_kept_on_the_new_computer", "Arr! Kept on the new computer"),
        ("page_sound_device_start_options", "Arr! Sound device, start options"),
        ("page_becomes_its_own_sends_end_must", "{name} becomes {name2}. Its own sends end. {name3} must be switched off., arr"),
        ("page_no_new_computer_chosen", "Arr! No new computer chosen"),
        ("page_place", "Arr! Place"),
        ("page_taken_by_another_computer", "Arr! Taken by another computer"),
        ("page_address_not_known", "Arr! address not known"),
        ("page_plays_3", "Arr! plays {key}"),
        ("page_the_other_address", "Arr! the other address"),
        ("page_plays_as_again_the_computer_at", "{name} plays as {name2} again. The computer at {address} must be switched off., arr"),
        ("page_plays_4", "{name} plays, arr"),
        ("page_play_here", "Arr! Play here"),
        ("page_new_2", "Arr! new {key}"),
        ("page_becomes_a_new_computer_with_no", "{name} becomes a new computer with no routes. Its files be kept as *.afore-place."),
        ("page_new_identity", "Arr! New identity …"),
        ("page_is_a_new_computer", "{name} be a new computer"),
        ("page_new_identity_2", "Arr! New identity"),
        ("page_two_computers_with_one_identity", "Arr! Two computers with one identity"),
        ("page_silent_3", "Arr! silent {key}"),
        ("page_the_computer_at_stops_playing_and", "The computer at {host} stops playin’ an’ sendin’."),
        ("page_at_is_silent", "{name} at {host} be silent"),
        ("page_silence", "Arr! Silence"),
        ("page_silence_this_one", "Arr! Silence this one"),
        ("page_not_in_the_system_file", "Arr! Not in the system file: {names}"),
        ("page_kept", "Arr! Kept"),
        ("page_save_system", "Arr! Save system"),
        ("page_load_system", "Arr! Load system"),
        ("page_the_file_holds_all_names_addresses", "The file holds all names, addresses an’ routes."),
        ("page_kb", "{number} KB"),
        ("page_no_report", "{who}: no report: {why}, arr"),
        ("page_the_same_code_is_the_same", "the same code be the same name, address or identity in all parts"),
        ("page_never_send_this_file_it_says", "Never send this file: it says what the codes in the report stand for. It be for you alone."),
        ("page_a_code_that_is_not_here", "A code that be not here was kept by its engine: people, folders, sound cards, computers' own names."),
        ("page_does_not_answer", "don’t answer"),
        ("page_its_version_gives_no_report_needs", "Arr! its version{version} gives no report; needs an update"),
        ("page_no_report_from", "Arr! No report from"),
        ("page_save_report", "Arr! Save report"),
        ("page_save_code_list", "Arr! Save code list"),
        ("page_new_report", "Arr! New report"),
        ("page_names_addresses_and_identities_are_replaced", "Names, addresses an’ identities be replaced by codes. Code list: what they stand for, not for sendin’. Nothing be sent by this page."),
        ("page_of_answered", "{done} o’ {many} answered"),
        ("page_make_report", "Arr! Make report"),
        ("page_no_engine_chosen", "Arr! No engine chosen"),
        ("page_log_versions_computer_network_clock_routes", "Log, versions, computer, seas o’ the network, clock, routes, alerts. Shown here afore it be saved. Nothing be sent by this page."),
        ("page_count_computers", "{count, plural, one {{count} fine computer} other {{count} fine computers}}"),
        ("page_count_devices", "{count, plural, one {{count} fine device} other {{count} fine devices}}"),
        ("page_count_devices_seen", "{count, plural, one {{count} fine device seen} other {{count} fine devices seen}}"),
        ("page_count_engines", "{count, plural, one {{count} fine engine} other {{count} fine engines}}"),
        ("page_count_other_devices", "{count, plural, one {{count} fine other device} other {{count} fine other devices}}"),
        ("page_count_sends", "{count, plural, one {{count} fine send} other {{count} fine sends}}"),
        ("page_count_streams", "{count, plural, one {{count} fine received stream} other {{count} fine received streams}}"),
        ("page_count_subscriptions", "{count, plural, one {{count} fine subscription} other {{count} fine subscriptions}}"),
        ("page_count_packets_lost", "{count, plural, one {{count} fine packet lost} other {{count} fine packets lost}}"),
        ("page_count_gaps", "{count, plural, one {{count} fine gap played} other {{count} fine gaps played}}"),
        ("page_count_resyncs", "{count, plural, one {{count} fine resync} other {{count} fine resyncs}}"),
        ("page_count_outputs", "{count, plural, one {{count} fine output} other {{count} fine outputs}}"),
        ("page_count_days", "{count, plural, one {{count} fine day ago} other {{count} fine days ago}}"),
        ("page_ready_not", "{count, plural, one {Not ready: {count} fine thing} other {Not ready: {count} fine things}}"),
        ("page_ready_yes", "{count, plural, one {Ready: {count} fine device seen} other {Ready: {count} fine devices seen}}"),
        ("page_ready_unchecked", "{count, plural, one {Ready, {count} fine thing not checked} other {Ready, {count} fine things not checked}}"),
        ("page_not_checked_count", "Arr! Not checked {count}"),
        ("page_from_hosts", "Arr! from {addresses}"),
        ("page_set_restored", "{name} restored, arr"),
        ("page_set_replaced", "{name} replaced, arr"),
        ("page_set_deleted", "{name} deleted, arr"),
        ("page_set_saved", "{name} saved, arr"),
        ("page_receive_arrow", "Arr! Receive →"),
        ("page_send_arrow", "Arr! Send ↓"),
        ("page_word_on", "Arr! on"),
        ("page_word_off", "Arr! off"),
        ("page_word_unknown", "Arr! unknown"),
        ("page_word_none", "Arr! none"),
        ("page_word_yes", "Arr! yes"),
        ("page_word_no", "Arr! no"),
        ("page_word_lost", "Arr! lost"),
        ("page_word_late", "Arr! late"),
        ("page_word_playing", "playin’"),
        ("page_word_sending", "sendin’"),
        ("page_word_receives", "Arr! receives"),
        ("page_word_sends", "Arr! sends"),
        ("page_word_software", "Arr! software"),
        ("page_word_hardware", "Arr! hardware"),
        ("page_word_loading", "Arr! loading"),
        ("page_word_today", "Arr! today"),
        ("page_word_yesterday", "Arr! yesterday"),
        ("page_word_refused", "Arr! refused"),
        ("page_word_planned", "Arr! planned"),
        ("page_word_pinned", "Arr! pinned"),
        ("page_word_replaced", "Arr! replaced"),
        ("page_word_differs", "Arr! differs"),
        ("page_word_identify", "Arr! Identify"),
        ("page_word_priority2", "Arr! Priority2"),
        ("page_word_priority1", "Arr! Priority1"),
        ("page_word_anyway_route_engine", "Arr! Anyway Route engine"),
        ("page_word_move", "Arr! Move"),
        ("page_found_by_word", "Arr! Found by"),
        ("page_plays_on_word", "Arr! Plays on"),
        ("page_word_connected", "Arr! connected"),
        ("page_not_seen_by_a_set", "Dante receivers, receivers o’ other makers, loudspeakers"),
    ]),
];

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
];

/// The languages built in, by tag.
pub const LANGUAGES: &[(&str, &[(u16, &str)])] = &[
    ("en-x-pirate", EN_X_PIRATE),
];

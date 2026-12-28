// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

//! The delay a person chose for a received stream, new in version 7.

use super::*;

/// The shortest and the longest delay that can be chosen, in microseconds.
pub const DELAY_US: std::ops::RangeInclusive<u32> = 1_000..=250_000;

/// A `delay_us` that is no number is none here; [`Patch::parse_file`] refuses it in a file of a
/// version that has it, and reads past it in an older one.
pub(super) fn lenient_delay<'de, D: serde::Deserializer<'de>>(
    d: D,
) -> Result<Option<u32>, D::Error> {
    #[derive(Deserialize)]
    #[serde(untagged)]
    enum Given {
        Us(u32),
        Other(serde::de::IgnoredAny),
    }
    Ok(match Given::deserialize(d)? {
        Given::Us(us) => Some(us),
        Given::Other(_) => None,
    })
}

/// Whether the text of a version 7 file holds only delays that can be chosen; else which not.
pub(super) fn check_delays(text: &str) -> Result<(), String> {
    #[derive(Deserialize)]
    struct Only {
        #[serde(default)]
        subscription: Vec<OnlyDelay>,
    }
    #[derive(Deserialize)]
    struct OnlyDelay {
        #[serde(default)]
        id: u32,
        delay_us: Option<toml::Value>,
    }
    let all: Only = toml::from_str(text).map_err(|e| e.message().to_string())?;
    for s in all.subscription {
        let good = |v: &toml::Value| {
            let us = v.as_integer().and_then(|n| u32::try_from(n).ok());
            us.is_some_and(|us| DELAY_US.contains(&us))
        };
        if s.delay_us.as_ref().is_some_and(|v| !good(v)) {
            return Err(format!(
                "subscription {}: delay_us must be a whole number from {} to {}, or left out",
                s.id,
                DELAY_US.start(),
                DELAY_US.end()
            ));
        }
    }
    Ok(())
}

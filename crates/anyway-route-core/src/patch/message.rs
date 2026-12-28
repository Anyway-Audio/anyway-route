// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

//! Whom the engine tells of its alerts, new in version 7: `[message]`. Set only on the engine's own
//! computer, never over the network.

use super::*;

/// The most bytes of the address.
pub const MAX_MESSAGE_TO: usize = 255;

/// `[message]`: one web address that is told when an alert of this level, or a worse one, is raised.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Message {
    /// An http or https address.
    pub to: String,
    pub level: MessageLevel,
}

/// The least of the alerts that are told.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum MessageLevel {
    Warn,
    Fail,
}

impl Message {
    /// Whether the address can be asked for: http or https, a host, printable ASCII, at
    /// most [`MAX_MESSAGE_TO`] bytes.
    pub fn check(&self) -> Result<(), String> {
        let to = self.to.as_str();
        let rest = to
            .strip_prefix("http://")
            .or_else(|| to.strip_prefix("https://"));
        let host = rest.map(|r| r.split(['/', '?', '#']).next().unwrap_or(""));
        if to.len() > MAX_MESSAGE_TO {
            return Err(format!("message: to is longer than {MAX_MESSAGE_TO} bytes"));
        }
        if !to.bytes().all(|b| b.is_ascii_graphic()) || host.is_none_or(str::is_empty) {
            return Err("message: to must be an http or https address".into());
        }
        Ok(())
    }
}

/// A `[message]` that does not read is none here; [`Patch::parse_file`] refuses it in a file of a
/// version that has it, and reads past it in an older one.
pub(super) fn lenient_message<'de, D: serde::Deserializer<'de>>(
    d: D,
) -> Result<Option<Message>, D::Error> {
    #[derive(Deserialize)]
    #[serde(untagged)]
    enum Given {
        Message(Message),
        Other(serde::de::IgnoredAny),
    }
    Ok(match Given::deserialize(d)? {
        Given::Message(m) => Some(m),
        Given::Other(_) => None,
    })
}

/// Whether the text of a version 7 file holds a `[message]` that reads, or none.
pub(super) fn check_message(text: &str) -> Result<(), String> {
    #[derive(Deserialize)]
    struct Only {
        #[allow(dead_code)]
        message: Option<Message>,
    }
    toml::from_str::<Only>(text).map(|_| ()).map_err(|e| {
        format!(
            "message: must be a table with to = an address and level = \"warn\" or \"fail\" ({})",
            e.message()
        )
    })
}

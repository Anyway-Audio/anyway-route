// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! The adaptation data of an endpoint, as UTF-8 text.
//!
//! An input endpoint (a subscription) names the stream it receives: line 1 is "cielo-stream 1";
//! then "name: " and the stream's session name (SDP s=), matched exactly; optionally
//! "identity: " and the unit's identity; optionally a blank line followed by the stream's last
//! known SDP description, kept as it is. Header lines may end in CRLF.
//!
//! An output endpoint (a send) says what the engine sends, and is only read: line 1 is
//! "cielo-send 1"; then "name: " and the session name, "identity: " and the send's uid,
//! "group: " and the address it is sent to, "a.b.c.d:port"; then, while it is open, a blank line
//! and the description announced.

/// The first line, which names the format and its version.
pub const FIRST_LINE: &str = "cielo-stream 1";
/// The first line of a send's adaptation data.
pub const SEND_FIRST_LINE: &str = "cielo-send 1";

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Adaptation {
    pub name: String,
    pub identity: Option<String>,
    pub sdp: Option<String>,
}

/// The next line of the header, without its line ending; None at the end of the text.
fn next_line<'a>(rest: &mut &'a str) -> Option<&'a str> {
    if rest.is_empty() {
        return None;
    }
    let (line, after) = match rest.find('\n') {
        Some(i) => (&rest[..i], &rest[i + 1..]),
        None => (*rest, ""),
    };
    *rest = after;
    Some(line.strip_suffix('\r').unwrap_or(line))
}

pub fn parse(bytes: &[u8]) -> Result<Adaptation, String> {
    let text = std::str::from_utf8(bytes).map_err(|_| "not UTF-8 text".to_string())?;
    let mut rest = text;
    if next_line(&mut rest) != Some(FIRST_LINE) {
        return Err(format!("the first line is not \"{FIRST_LINE}\""));
    }
    let name = next_line(&mut rest)
        .and_then(|l| l.strip_prefix("name: "))
        .filter(|n| !n.is_empty())
        .ok_or("the second line does not name a stream (\"name: ...\")")?;
    let mut a = Adaptation {
        name: name.to_string(),
        identity: None,
        sdp: None,
    };
    while let Some(line) = next_line(&mut rest) {
        if line.is_empty() {
            a.sdp = Some(rest.to_string()).filter(|s| !s.is_empty());
            return Ok(a);
        }
        match line.strip_prefix("identity: ") {
            Some(id) if a.identity.is_none() && !id.is_empty() => a.identity = Some(id.to_string()),
            _ => return Err(format!("unexpected line \"{line}\"")),
        }
    }
    Ok(a)
}

pub fn write(a: &Adaptation) -> Vec<u8> {
    let mut text = format!("{FIRST_LINE}\nname: {}\n", a.name);
    if let Some(id) = &a.identity {
        text.push_str(&format!("identity: {id}\n"));
    }
    if let Some(sdp) = &a.sdp {
        text.push('\n');
        text.push_str(sdp);
    }
    text.into_bytes()
}

/// A send's adaptation data: its name, uid and address, and the description while it is open.
pub fn write_send(name: &str, uid: &str, destination: &str, sdp: Option<&str>) -> Vec<u8> {
    let mut text =
        format!("{SEND_FIRST_LINE}\nname: {name}\nidentity: {uid}\ngroup: {destination}\n");
    if let Some(sdp) = sdp {
        text.push('\n');
        text.push_str(sdp);
    }
    text.into_bytes()
}

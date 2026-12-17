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

/// What a controller may ask of a send in its adaptation data, past its name: the group, the
/// port and the SDP session id. Each left out is the host's to pick.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SendAt {
    pub group: Option<std::net::Ipv4Addr>,
    pub port: Option<u16>,
    pub session: Option<u32>,
}

/// A send's adaptation data as a controller gives it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SendAdaptation {
    pub name: String,
    pub at: SendAt,
}

/// Why a send's adaptation data was refused: text that is not the format (ParameterError), or
/// a value of the format out of its range (ParameterOutOfRange).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SendDataError {
    Malformed(String),
    OutOfRange(String),
}

/// Reads a send's adaptation data, "cielo-send 1": line 1 "cielo-send 1"; line 2 "name: " and
/// the session name (not empty, no control character); then, in any order and each once,
/// optional "group: " and an IPv4 multicast address (alone, or "a.b.c.d:port" as the engine
/// writes it), "port: " and a UDP port, "session: " and an SDP session id from 1 to
/// 4294967295, and "identity: " (what the engine writes; not used). A blank line ends it; what
/// follows (the description the engine writes) is not used. Header lines may end in CRLF.
///
/// A group must be multicast and not one kept for other uses: 224.0.0.0/24 (local network
/// control), 224.0.1.129 to 224.0.1.132 (PTP) or 239.255.255.255 (SAP). Port 0 is refused.
pub fn parse_send(bytes: &[u8]) -> Result<SendAdaptation, SendDataError> {
    use SendDataError::{Malformed, OutOfRange};
    let text = std::str::from_utf8(bytes).map_err(|_| Malformed("not UTF-8 text".into()))?;
    let mut rest = text;
    if next_line(&mut rest) != Some(SEND_FIRST_LINE) {
        return Err(Malformed(format!(
            "the first line is not \"{SEND_FIRST_LINE}\""
        )));
    }
    let name = next_line(&mut rest)
        .and_then(|l| l.strip_prefix("name: "))
        .filter(|n| !n.is_empty() && !n.chars().any(char::is_control))
        .ok_or_else(|| {
            Malformed("the second line does not name the send (\"name: ...\")".into())
        })?;
    let mut at = SendAt::default();
    // The port of "group: a.b.c.d:port", to be checked against a "port: " line.
    let mut group_port: Option<u16> = None;
    let (mut identity, mut port_line) = (false, false);
    while let Some(line) = next_line(&mut rest) {
        if line.is_empty() {
            break;
        }
        let unexpected = || Malformed(format!("unexpected line \"{line}\""));
        let (key, value) = line.split_once(": ").ok_or_else(unexpected)?;
        match key {
            "identity" if !identity => identity = true,
            "group" if at.group.is_none() => {
                let (address, port) = match value.split_once(':') {
                    Some((a, p)) => (a, Some(read_port(p).ok_or_else(unexpected)?)),
                    None => (value, None),
                };
                let group: std::net::Ipv4Addr = address.parse().map_err(|_| unexpected())?;
                if !sendable_group(group) {
                    return Err(OutOfRange(format!("{group} is not a group a send may use")));
                }
                at.group = Some(group);
                group_port = port;
            }
            "port" if !port_line => {
                port_line = true;
                at.port = Some(read_port(value).ok_or_else(unexpected)?);
            }
            "session" if at.session.is_none() => {
                let id: u32 = value.parse().map_err(|_| unexpected())?;
                if id == 0 {
                    return Err(OutOfRange("the session id is 0".into()));
                }
                at.session = Some(id);
            }
            _ => return Err(unexpected()),
        }
    }
    match (group_port, at.port) {
        (Some(g), Some(p)) if g != p => {
            return Err(Malformed(format!(
                "the group's port {g} and the port {p} differ"
            )))
        }
        (Some(g), _) => at.port = Some(g),
        _ => {}
    }
    if at.port == Some(0) {
        return Err(OutOfRange("the port is 0".into()));
    }
    Ok(SendAdaptation {
        name: name.to_string(),
        at,
    })
}

/// A UDP port as decimal digits; 0 is read (and refused later as out of range).
fn read_port(text: &str) -> Option<u16> {
    if text.is_empty() || !text.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    text.parse().ok()
}

/// Multicast, and not 224.0.0.0/24, PTP's 224.0.1.129 to 224.0.1.132, or SAP's
/// 239.255.255.255.
fn sendable_group(g: std::net::Ipv4Addr) -> bool {
    let [a, b, c, d] = g.octets();
    let local = [a, b, c] == [224, 0, 0];
    let ptp = [a, b, c] == [224, 0, 1] && (129..=132).contains(&d);
    let sap = g == std::net::Ipv4Addr::new(239, 255, 255, 255);
    g.is_multicast() && !local && !ptp && !sap
}

#[cfg(test)]
mod send_tests {
    use super::*;
    use std::net::Ipv4Addr;

    fn parsed(text: &str) -> Result<SendAdaptation, SendDataError> {
        parse_send(text.as_bytes())
    }

    fn malformed(text: &str) -> bool {
        matches!(parsed(text), Err(SendDataError::Malformed(_)))
    }

    fn out_of_range(text: &str) -> bool {
        matches!(parsed(text), Err(SendDataError::OutOfRange(_)))
    }

    #[test]
    fn a_name_alone_leaves_the_rest_to_the_host() {
        let a = parsed("cielo-send 1\nname: Desk\n").unwrap();
        assert_eq!(a.name, "Desk");
        assert_eq!(a.at, SendAt::default());
        // No final line ending, and CRLF lines, read the same.
        assert_eq!(parsed("cielo-send 1\r\nname: Desk").unwrap(), a);
    }

    #[test]
    fn group_port_and_session_are_read() {
        let a = parsed("cielo-send 1\nname: Desk\ngroup: 239.69.1.2\nport: 5006\nsession: 7\n")
            .unwrap();
        assert_eq!(
            a.at,
            SendAt {
                group: Some(Ipv4Addr::new(239, 69, 1, 2)),
                port: Some(5006),
                session: Some(7),
            }
        );
        let a = parsed("cielo-send 1\nname: Desk\nsession: 4294967295\n").unwrap();
        assert_eq!(a.at.session, Some(u32::MAX));
    }

    #[test]
    fn what_the_engine_writes_reads_back_as_the_same_send() {
        let written = write_send(
            "Desk",
            "0123456789abcdef0123456789abcdef",
            "239.69.1.2:5004",
            Some("v=0\r\ns=Desk\r\n"),
        );
        let a = parse_send(&written).unwrap();
        assert_eq!(a.name, "Desk");
        assert_eq!(a.at.group, Some(Ipv4Addr::new(239, 69, 1, 2)));
        assert_eq!(a.at.port, Some(5004));
        assert_eq!(a.at.session, None);
    }

    #[test]
    fn a_port_given_twice_must_agree() {
        assert!(parsed("cielo-send 1\nname: D\ngroup: 239.69.1.2:5004\nport: 5004\n").is_ok());
        assert!(malformed(
            "cielo-send 1\nname: D\ngroup: 239.69.1.2:5004\nport: 5006\n"
        ));
    }

    #[test]
    fn text_not_of_the_format_is_malformed() {
        assert!(matches!(
            parse_send(&[0xff, 0xfe]),
            Err(SendDataError::Malformed(_))
        ));
        assert!(malformed(""));
        assert!(malformed("cielo-stream 1\nname: D\n"));
        assert!(malformed("cielo-send 2\nname: D\n"));
        assert!(malformed("cielo-send 1\n"));
        assert!(malformed("cielo-send 1\nname: \n"));
        assert!(malformed("cielo-send 1\nname: a\tb\n"));
        assert!(malformed("cielo-send 1\ngroup: 239.69.1.2\nname: D\n"));
        assert!(malformed("cielo-send 1\nname: D\ncolour: red\n"));
        assert!(malformed(
            "cielo-send 1\nname: D\ngroup: 239.69.1.2\ngroup: 239.69.1.3\n"
        ));
        assert!(malformed("cielo-send 1\nname: D\ngroup: here\n"));
        assert!(malformed("cielo-send 1\nname: D\ngroup: 239.69.1.2:\n"));
        assert!(malformed("cielo-send 1\nname: D\nport: x\n"));
        assert!(malformed("cielo-send 1\nname: D\nport: 65536\n"));
        assert!(malformed("cielo-send 1\nname: D\nsession: -1\n"));
        assert!(malformed("cielo-send 1\nname: D\nsession: 4294967296\n"));
    }

    #[test]
    fn values_out_of_their_range_are_out_of_range() {
        assert!(out_of_range("cielo-send 1\nname: D\ngroup: 192.0.2.1\n"));
        assert!(out_of_range("cielo-send 1\nname: D\ngroup: 224.0.0.251\n"));
        assert!(out_of_range("cielo-send 1\nname: D\ngroup: 224.0.1.129\n"));
        assert!(out_of_range("cielo-send 1\nname: D\ngroup: 224.0.1.132\n"));
        assert!(out_of_range(
            "cielo-send 1\nname: D\ngroup: 239.255.255.255\n"
        ));
        assert!(out_of_range("cielo-send 1\nname: D\nport: 0\n"));
        assert!(out_of_range("cielo-send 1\nname: D\ngroup: 239.69.1.2:0\n"));
        assert!(out_of_range("cielo-send 1\nname: D\nsession: 0\n"));
        // The neighbours of the kept groups are fine.
        assert!(parsed("cielo-send 1\nname: D\ngroup: 224.0.1.128\n").is_ok());
        assert!(parsed("cielo-send 1\nname: D\ngroup: 224.0.1.133\n").is_ok());
        assert!(parsed("cielo-send 1\nname: D\ngroup: 239.255.255.254\n").is_ok());
    }

    #[test]
    fn a_description_after_the_blank_line_is_not_read() {
        let a = parsed("cielo-send 1\nname: D\n\ngroup: 192.0.2.1\nanything\n").unwrap();
        assert_eq!(a.at, SendAt::default());
    }
}

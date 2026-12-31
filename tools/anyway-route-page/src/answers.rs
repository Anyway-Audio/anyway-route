// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

//! What AnywayDevice and AnywayEngine answer and raise, read for the page: OCP.1 bytes
//! (big-endian; a string is a 16-bit count of characters, then their UTF-8 bytes; a list a
//! 16-bit count, then its items) as JSON text, by each member's layout. One reader walks them
//! all: a reader for each struct would cost the module many times the layouts' text.

use std::io::Write;

use wasm_bindgen::prelude::*;

/// Each member's value, by the page's key for it: JSON with the names unquoted and each value a
/// letter. `b` u8, `h` u16, `w` u32, `q` u64 (a number to 2^53 - 1, else its digits as text), `Q`
/// u64 always as text, `i` i64 (held within 2^53 - 1), `f` f32, `o` boolean, `s` string, `a` a
/// device ID as 32 hex digits, `t` a time as ms since 1970 UTC (0 not known). A list is `[item]`.
const LAYOUTS: &[(&str, &str)] = &[
    ("access", "{role:b,kind:b,name:s,locked:o}"),
    ("acknowledgedAlerts", "[{seq:q,text:s}]"),
    ("alerts", "[{seq:q,kind:b,level:b,id:w,since:t,text:s}]"),
    (
        "clock",
        "{domain:b,role:b,locked:o,known:h,\
         leader:{identity:s,priority1:b,clockClass:b,accuracy:b,variance:h},\
         own:{identity:s,priority1:b,priority2:b,clockClass:b,accuracy:b,variance:h},\
         offsetNs:i,jitterNs:i,steadiness:h,timestamping:b,\
         settings:{priority1:b,priority2:b,neverLead:o}}",
    ),
    (
        "clockHistory",
        "[{time:t,role:b,locked:o,known:h,offsetNs:i,pathDelayNs:i,jitterNs:i,leader:s}]",
    ),
    (
        "danteBlocks",
        "{system:a,chain:[{deviceId:a,name:s,kind:b,rank:b,state:b,sends:h,maxBlocks:h,maxChannels:h}],\
         wait:h,total:w,generation:w,\
         blocks:[{uid:a,number:h,name:s,group:s,port:h,\
         channels:[{label:s,source:{stream:s,origin:s,session:Q,channel:h},state:b,text:s,late:h}],\
         delay:h,home:a,sender:a,changes:q,state:b,flags:h,text:s}],text:s}",
    ),
    (
        "deviceInfo",
        "{coreVersion:h,aid:a,caps:w,state:w,bootCounter:w,restartCount:w,uptime:q,time:t,\
         maxSenders:h,maxReceivers:h,maxChannelsPerSend:h,historySize:h}",
    ),
    ("deviceStates", "[{code:h,text:s}]"),
    ("devicesFound", "[{name:s,wsUrl:s,address:s,aid:a,caps:w}]"),
    (
        "events",
        "[{seq:q,time:t,version:b,kind:h,id:w,\
         source:{kind:b,principal:s,name:s,via:b,peer:s},text:s}]",
    ),
    ("eventsCleared", "{seq:q,time:t}"),
    // What a paged list raises.
    ("generation", "w"),
    (
        "health",
        "{known:h,pathDelayNs:i,offsetMinNs:i,offsetMaxNs:i,jitterMinNs:i,jitterMaxNs:i,\
         leaderChanges:q,links:[{id:w,grade:b,known:h,lost:q,late:q,resyncs:q,missingSeconds:q,\
         headroomMs:f,missingTotal:q}]}",
    ),
    (
        "history",
        "[{seq:q,time:t,id:w,line:s,source:{kind:b,principal:s,name:s,via:b,peer:s}}]",
    ),
    ("latencies", "[{id:w,kind:b,us:w}]"),
    (
        "outputGroups",
        "[{first:h,channels:h,kind:b,name:s,now:s,state:b,next:s,nextId:s}]",
    ),
    (
        "sendStates",
        "[{id:w,fine:b,flags:h,name:s,uid:s,destination:s,sent:q}]",
    ),
    (
        "states",
        "[{id:w,fine:b,flags:h,name:s,identity:s,lastHeard:q,delay:f}]",
    ),
    (
        "streamsSeen",
        "[{name:s,origin:s,sessionId:Q,host:s,destination:s,channels:h,encoding:s,\
         sampleRate:w,packetTime:w,own:o}]",
    ),
    ("metricsUrl", "s"),
    ("text", "s"),
    ("webUrl", "s"),
];

/// The largest whole number that a JavaScript number tells from its neighbours: 2^53 - 1.
const MAX_SAFE: u64 = (1 << 53) - 1;
/// TAI less UTC in seconds, since 2017: a time whose source is PTP is TAI.
const TAI_UTC_S: f64 = 37.0;

/// The bytes that stand in JSON text as they are: ASCII but the control characters, the quote and
/// the backslash.
static PLAIN: [bool; 256] = {
    let mut t = [false; 256];
    let mut c = 0x20;
    while c < 0x7f {
        t[c] = c != 0x22 && c != 0x5c;
        c += 1;
    }
    t
};

struct Answer<'a> {
    bytes: &'a [u8],
    layout: &'a [u8],
    out: Vec<u8>,
    /// One of its numbers is NaN, written as null.
    nan: bool,
}

impl Answer<'_> {
    /// The next `n` bytes (8 at most) as one number.
    fn number(&mut self, n: usize) -> Option<u64> {
        let (now, rest) = self.bytes.split_at_checked(n)?;
        self.bytes = rest;
        let mut v = 0;
        for b in now {
            v = (v << 8) | u64::from(*b);
        }
        Some(v)
    }

    /// The layout's next letter.
    fn letter(&mut self) -> Option<u8> {
        let (c, rest) = self.layout.split_first()?;
        self.layout = rest;
        Some(*c)
    }

    /// A whole number's digits: with the formatter's, a page of 64 streams took twice as long.
    fn digits(&mut self, mut v: u64) {
        // Nine digits at a time in 32 bits: dividing 64 is slow, and a session's ID has 20 digits.
        let mut d = [b'0'; 20];
        let mut end = d.len();
        loop {
            let mut at = end;
            let (more, mut part) = (v / 1_000_000_000, (v % 1_000_000_000) as u32);
            while part > 0 {
                at -= 1;
                d[at] = b'0' + (part % 10) as u8;
                part /= 10;
            }
            if more == 0 {
                self.out.extend_from_slice(&d[at.min(19)..]);
                return;
            }
            end -= 9;
            v = more;
        }
    }

    fn hex(&mut self, v: u8) {
        for d in [v >> 4, v & 15] {
            self.out.push(b"0123456789abcdef"[usize::from(d)]);
        }
    }

    /// A string: `count` characters, by the first byte of each.
    fn string(&mut self) -> Option<()> {
        let count = self.number(2)?;
        // Nearly every one: ASCII with nothing to escape.
        if let Some((now, rest)) = self.bytes.split_at_checked(count as usize) {
            if now.iter().all(|c| PLAIN[usize::from(*c)]) {
                self.bytes = rest;
                self.out.push(b'"');
                self.out.extend_from_slice(now);
                self.out.push(b'"');
                return Some(());
            }
        }
        let mut len = 0;
        for _ in 0..count {
            len += match self.bytes.get(len)? {
                0..0x80 => 1,
                0xc0..0xe0 => 2,
                0xe0..0xf0 => 3,
                0xf0..0xf8 => 4,
                _ => return None,
            };
        }
        let (now, rest) = self.bytes.split_at_checked(len)?;
        self.bytes = rest;
        let t = std::str::from_utf8(now).ok()?;
        self.out.push(b'"');
        // As a browser decodes text: without the mark at its beginning.
        let t = t.strip_prefix('\u{feff}').unwrap_or(t).as_bytes();
        for c in t {
            if PLAIN[usize::from(*c)] || *c >= 0x7f {
                self.out.push(*c);
            } else {
                self.out.extend_from_slice(b"\\u00");
                self.hex(*c);
            }
        }
        self.out.push(b'"');
        Some(())
    }

    /// The value that the layout has next, and the layout moved past it.
    fn value(&mut self) -> Option<()> {
        match self.letter()? {
            b'{' => {
                self.out.push(b'{');
                loop {
                    let name = self.layout.iter().position(|c| *c == b':')?;
                    self.out.push(b'"');
                    self.out.extend_from_slice(&self.layout[..name]);
                    self.out.extend_from_slice(b"\":");
                    self.layout = &self.layout[name + 1..];
                    self.value()?;
                    let c = self.letter()?;
                    self.out.push(c);
                    if c == b'}' {
                        return Some(());
                    }
                }
            }
            b'[' => {
                self.out.push(b'[');
                let item = self.layout;
                for i in 0..self.number(2)? {
                    if i > 0 {
                        self.out.push(b',');
                    }
                    self.layout = item;
                    self.value()?;
                }
                self.out.push(b']');
                let mut open = 1;
                let end = item.iter().position(|c| {
                    open += i32::from(*c == b'[') - i32::from(*c == b']');
                    open == 0
                })?;
                self.layout = &item[end + 1..];
            }
            b's' => self.string()?,
            c @ (b'b' | b'h' | b'w') => {
                let v = self.number(match c {
                    b'b' => 1,
                    b'h' => 2,
                    _ => 4,
                })?;
                self.digits(v);
            }
            b'o' => {
                let v = self.number(1)? != 0;
                self.out
                    .extend_from_slice(if v { b"true" } else { b"false" });
            }
            c @ (b'q' | b'Q') => {
                let v = self.number(8)?;
                if c == b'Q' || v > MAX_SAFE {
                    self.out.push(b'"');
                    self.digits(v);
                    self.out.push(b'"');
                } else {
                    self.digits(v);
                }
            }
            b'i' => {
                let most = MAX_SAFE as i64;
                let v = self.number(8)? as i64;
                if v < 0 {
                    self.out.push(b'-');
                }
                self.digits(v.clamp(-most, most).unsigned_abs());
            }
            b'f' => {
                let v = f32::from_bits(self.number(4)? as u32);
                if v.is_nan() {
                    self.nan = true;
                    self.out.extend_from_slice(b"null");
                } else if v.is_infinite() {
                    // Past the largest number: read as an infinity.
                    self.out
                        .extend_from_slice(if v > 0.0 { b"1e999" } else { b"-1e999" });
                } else {
                    let _ = write!(self.out, "{}", f64::from(v));
                }
            }
            b'a' => {
                self.out.push(b'"');
                for _ in 0..16 {
                    let v = self.number(1)?;
                    self.hex(v as u8);
                }
                self.out.push(b'"');
            }
            b't' => {
                let negative = self.number(1)? != 0;
                let mut s = self.number(8)? as f64;
                let ns = self.number(4)?;
                let source = self.number(1)?;
                if source == 1 {
                    s -= TAI_UTC_S;
                }
                if negative || source == 0 || s <= 0.0 {
                    self.out.push(b'0');
                } else {
                    let _ = write!(self.out, "{}", s * 1000.0 + (ns / 1_000_000) as f64);
                }
            }
            _ => return None,
        }
        Some(())
    }
}

/// Member `key`'s value in `bytes` as JSON text; `page`: a page of it, `{total, generation,
/// items}`. "" when the bytes end early or hold a string that is not UTF-8. With a space before
/// it when a number of it is NaN: the text has null there, and nowhere else.
#[wasm_bindgen(js_name = readAnswer)]
pub fn read(bytes: &[u8], key: &str, page: bool) -> String {
    let Some((_, layout)) = LAYOUTS.iter().find(|x| x.0 == key) else {
        return String::new();
    };
    let mut a = Answer {
        bytes,
        layout: layout.as_bytes(),
        out: Vec::with_capacity(4 * bytes.len()),
        nan: false,
    };
    let read = (|| {
        if page {
            for name in ["{\"total\":", ",\"generation\":"] {
                a.out.extend_from_slice(name.as_bytes());
                let v = a.number(4)?;
                a.digits(v);
            }
            a.out.extend_from_slice(b",\"items\":");
        }
        a.value()?;
        if page {
            a.out.push(b'}');
        }
        Some(())
    })();
    if read.is_none() {
        return String::new();
    }
    if a.nan {
        a.out.insert(0, b' ');
    }
    String::from_utf8(a.out).unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;
    use anyway_control_device::model::{StructDesc, TypeDesc};
    use anyway_control_face::wire;

    /// The letters the face's own description of a struct asks for.
    fn letters(d: &StructDesc, out: &mut String) {
        for f in d.fields {
            letter(&f.ty, out);
        }
    }

    fn letter(t: &TypeDesc, out: &mut String) {
        out.push(match t {
            TypeDesc::U8 => 'b',
            TypeDesc::U16 | TypeDesc::BitSet => 'h',
            TypeDesc::U32 => 'w',
            TypeDesc::U64 => 'q',
            TypeDesc::I64 => 'i',
            TypeDesc::F32 => 'f',
            TypeDesc::Bool => 'o',
            TypeDesc::String => 's',
            TypeDesc::Array(..) => 'a',
            TypeDesc::Struct(d) if d.name == "AnywayTime" => 't',
            TypeDesc::Struct(d) => return letters(d, out),
            TypeDesc::List(item) => return letter(item, out),
            _ => panic!("no letter for it"),
        });
    }

    #[test]
    fn every_layout_is_the_faces_own() {
        for (key, desc) in [
            ("access", &wire::ACCESS),
            ("acknowledgedAlerts", &wire::ACKNOWLEDGED_ALERT),
            ("alerts", &wire::ALERT),
            ("clock", &wire::DEVICE_CLOCK),
            ("clockHistory", &wire::CLOCK_POINT),
            ("danteBlocks", &wire::DANTE_BLOCKS),
            ("deviceInfo", &wire::DEVICE_INFO),
            ("deviceStates", &wire::DEVICE_STATE),
            ("devicesFound", &wire::FOUND_DEVICE),
            ("events", &wire::EVENT),
            ("eventsCleared", &wire::EVENTS_CLEARED),
            ("health", &wire::HEALTH),
            ("history", &wire::HISTORY_LINE),
            ("latencies", &wire::LATENCY),
            ("outputGroups", &wire::OUTPUT_GROUP),
            ("sendStates", &wire::SEND_STATE),
            ("states", &wire::STATE),
            ("streamsSeen", &wire::STREAM_SEEN),
        ] {
            let layout = LAYOUTS.iter().find(|x| x.0 == key).unwrap().1;
            let mut has = String::new();
            for part in layout.split(':').skip(1) {
                let c = part.trim_start_matches('[').chars().next().unwrap();
                if c != '{' {
                    has.push(c.to_ascii_lowercase());
                }
            }
            let mut wants = String::new();
            letters(desc, &mut wants);
            assert_eq!(has, wants, "{key}");
        }
    }

    #[test]
    fn what_cannot_be_read_is_nothing() {
        assert_eq!(read(&[0, 1, b'a'], "text", false), "\"a\"");
        assert_eq!(read(&[0, 1, b'a'], "none", false), "");
        assert_eq!(read(&[0, 2, b'a'], "text", false), "");
        assert_eq!(read(&[0, 1, 0xff], "text", false), "");
        assert_eq!(read(&[0; 9], "states", true), "");
    }
}

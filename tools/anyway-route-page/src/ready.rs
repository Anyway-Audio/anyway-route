// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

//! "Ready for the show?" for the page: in the module's second part. The answer is the core's
//! ([`anyway_route_core::view::ready`]).

use anyway_control_face::wire::CheckEntry;
use anyway_route_core::view::ready::{ready, Checks};
use wasm_bindgen::prelude::*;

use crate::route::{Lock, RouteView};

#[wasm_bindgen]
impl Lock {
    /// [`anyway_route_core::view::ready::Ready::text`]. `of`: the ID of the set last opened, or
    /// nothing; then a line each: the key of each device that answered for its checks, and the name
    /// of each that was lost. `bytes`: for
    /// each of those, how many seconds ago (a byte), how many bytes its answer has (two, the high one
    /// first; none: it has no such member) and the answer.
    pub fn ready(&mut self, view: &RouteView, of: &str, bytes: &[u8]) -> String {
        let mut lines = of.split('\n');
        let set = lines.next().unwrap_or_default();
        let mut at = Bytes(bytes);
        let (mut checks, mut lost) = (Vec::new(), Vec::new());
        for key in lines {
            let head = at.take(3);
            let said = match head {
                [_, 0, 0] => Some(Checks::TooOld),
                [ago, high, low] => {
                    let its = at.take(usize::from(*high) << 8 | usize::from(*low));
                    let all = Bytes(its).checks();
                    all.map(|c| Checks::Said(c, u32::from(*ago)))
                }
                _ => {
                    lost.push(key);
                    None
                }
            };
            if let Some(said) = said {
                checks.push((key.to_string(), said));
            }
        }
        let waiting = self.take.planned().len();
        let set = self.sets.set(set);
        ready(&view.devices, &lost, &checks, waiting, set).text()
    }
}

/// Reads GetChecks' answer (OCP.1, big-endian). By hand, as the whole reader of the wire's types
/// weighs more than all of this screen; the parts of a text are for other languages, and not read.
struct Bytes<'a>(&'a [u8]);

impl<'a> Bytes<'a> {
    /// The next `n`, or none at all where there are fewer.
    fn take(&mut self, n: usize) -> &'a [u8] {
        let (a, b) = self.0.split_at_checked(n).unwrap_or_default();
        self.0 = b;
        a
    }

    fn number(&mut self, n: usize) -> Option<u32> {
        let b = self.take(n);
        let sum = |a: u32, b: &u8| a << 8 | u32::from(*b);
        (b.len() == n).then(|| b.iter().fold(0, sum))
    }

    /// `None` for what is no list of checks: then nothing was read.
    fn checks(&mut self) -> Option<Vec<CheckEntry>> {
        let mut out = Vec::new();
        for _ in 0..self.number(2)? {
            out.push(CheckEntry {
                kind: self.number(2)? as u16,
                result: self.number(1)? as u8,
                endpoint: self.number(4)?,
                age: self.number(4)?,
                text: self.text()?,
                parts: Vec::new(),
            });
            for _ in 0..self.number(2)? {
                self.part()?;
            }
        }
        Some(out)
    }

    /// A text: how many characters it has, then those, in UTF-8.
    fn text(&mut self) -> Option<String> {
        let n = self.number(2)? as usize;
        let starts = |b: &u8| b & 0xC0 != 0x80;
        // Where the character after the last begins, or the end.
        let mut all = self.0.iter().enumerate().filter(|(_, b)| starts(b));
        let end = all.nth(n).map_or(self.0.len(), |(i, _)| i);
        let text = std::str::from_utf8(self.take(end)).ok()?;
        (text.chars().count() == n).then(|| text.into())
    }

    /// A part: its message, and details of a slot, a kind, a number and a text.
    fn part(&mut self) -> Option<()> {
        self.number(2)?;
        for _ in 0..self.number(2)? {
            self.number(10)?;
            self.text()?;
        }
        Some(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use anyway_control_device::ocp1::{from_bytes, to_bytes};
    use anyway_control_face::wire::{DetailEntry, PartEntry};

    #[test]
    fn checks_are_read_as_the_wire_has_them_and_what_is_cut_is_no_answer() {
        let detail = |text: &str| DetailEntry {
            slot: 1,
            kind: 2,
            number: -5,
            text: text.into(),
        };
        let check = |text: &str, details| CheckEntry {
            kind: 258,
            result: 2,
            endpoint: 7,
            age: 70_000,
            text: text.into(),
            parts: vec![PartEntry {
                message: 9,
                details,
            }],
        };
        let all = vec![
            check("Kabel prüfen: 電", vec![detail("é"), detail("")]),
            check("", Vec::new()),
        ];
        let bytes = to_bytes(&all).unwrap();
        let mut plain = all;
        plain.iter_mut().for_each(|c| c.parts.clear());
        assert_eq!(Bytes(&bytes).checks(), Some(plain));
        for n in 0..bytes.len() {
            assert_eq!(Bytes(&bytes[..n]).checks(), None, "cut at {n}");
        }
        // As the wire's own reader: nothing it refuses is taken for an answer.
        for n in 0..bytes.len() {
            for turn in [0xFF, 0x80, 1] {
                let mut other = bytes.clone();
                other[n] ^= turn;
                if from_bytes::<Vec<CheckEntry>>(&other).is_err() {
                    let read = Bytes(&other);
                    let mut rest = read;
                    assert!(rest.checks().is_none() || !rest.0.is_empty(), "{n}");
                }
            }
        }
    }
}

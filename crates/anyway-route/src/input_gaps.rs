// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

//! Whether the sound device's input stopped for a moment: its buffer ran over since nothing took
//! the audio in time, and the device was started again. That audio is lost, and the sends that
//! carry it have silence there.
//!
//! A device counts the frames it gives. After a stop it goes on counting where it was, so its
//! count falls behind the time by what is lost. That is looked for at each pass, and believed
//! once it has lasted for [`LOOKS`] more: a block that came late, or was stamped a little off, to
//! either side, makes up for it with the next.

/// Less than this is not told from a block that came late.
const LEAST_MS: f64 = 5.0;
/// So many looks later it still has to be behind.
const LOOKS: u32 = 3;
/// At most one line in this long; the rest is counted in the next.
const LINE_EVERY_MS: u64 = 10_000;

/// Where the device's count was: at which local time, which frame.
#[derive(Clone, Copy, Debug)]
struct Point {
    source: u64,
    at_ns: i64,
    frame: u32,
    part: f64,
}

#[derive(Debug, Default)]
pub struct InputGaps {
    /// At the last look, or at the last before it was off, with the looks since.
    from: Option<(Point, u32)>,
    /// A later look agreed with that point: the first of a device stands for nothing until then.
    agreed: bool,
    count: u64,
    total_ms: u64,
    line_ms: Option<u64>,
    /// Not said yet: how many and how long.
    folded: (u64, u64),
}

impl InputGaps {
    /// The stops so far, and how long they were in all (ms).
    pub fn totals(&self) -> (u64, u64) {
        (self.count, self.total_ms)
    }

    /// There is no input, or not one whose stops are faults.
    pub fn none(&mut self) {
        self.from = None;
    }

    /// A look at `now_ms`: by the device's count, `frame` (and a `part` of one) of source number
    /// `source` is captured at the local time `at_ns`. A line for the history, if it stopped.
    pub fn look(
        &mut self,
        now_ms: u64,
        source: u64,
        at_ns: i64,
        (frame, part): (u32, f64),
        rate: u32,
    ) -> Option<String> {
        let now = Point {
            source,
            at_ns,
            frame,
            part,
        };
        let Some((from, looks)) = self.from.filter(|(p, _)| p.source == source) else {
            (self.from, self.agreed) = (Some((now, 0)), false);
            return self.folded_line(now_ms);
        };
        let frames = f64::from(now.frame.wrapping_sub(from.frame) as i32) + now.part - from.part;
        let given_ms = frames * 1_000.0 / f64::from(rate.max(1));
        let lost_ms = (at_ns - from.at_ns) as f64 / 1e6 - given_ms;
        if lost_ms.abs() < LEAST_MS {
            (self.from, self.agreed) = (Some((now, 0)), true);
            return self.folded_line(now_ms);
        }
        if looks < LOOKS {
            self.from = Some((from, looks + 1));
            return None;
        }
        self.from = Some((now, 0));
        if lost_ms < 0.0 || !std::mem::replace(&mut self.agreed, true) {
            // Ahead for good: its blocks were stamped late before. Or only the first was early.
            return self.folded_line(now_ms);
        }
        let ms = lost_ms.round() as u64;
        self.count += 1;
        self.total_ms += ms;
        self.folded.0 += 1;
        self.folded.1 += ms;
        self.folded_line(now_ms)
    }

    fn folded_line(&mut self, now_ms: u64) -> Option<String> {
        let (count, ms) = self.folded;
        let due = self
            .line_ms
            .is_none_or(|t| now_ms.saturating_sub(t) >= LINE_EVERY_MS);
        if count == 0 || !due {
            return None;
        }
        self.folded = (0, 0);
        self.line_ms = Some(now_ms);
        let times = match count {
            1 => String::new(),
            n => format!(" in all, {n} times"),
        };
        Some(format!(
            "the input device stopped for about {ms} ms{times}: its buffer ran over, and the sends have silence there"
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const RATE: u32 = 48_000;

    /// Passes of 50 ms; at each, how far the device's count is behind the time, in ms.
    fn passes(behind: impl Fn(u64) -> f64, until_ms: u64) -> (InputGaps, Vec<(u64, String)>) {
        let mut g = InputGaps::default();
        let mut said = Vec::new();
        for now in (0..=until_ms).step_by(50) {
            // The count starts near its end, so that it wraps.
            let frames = (now as f64 - behind(now)) * 48.0 + 4_294_900_000.0;
            let at = (frames.floor() as u64 as u32, frames.fract());
            let line = g.look(now, 1, now as i64 * 1_000_000, at, RATE);
            said.extend(line.map(|l| (now, l)));
        }
        (g, said)
    }

    #[test]
    fn a_stop_is_said_with_its_length_and_counted() {
        let (g, said) = passes(|now| if now < 3_000 { 0.0 } else { 950.0 }, 20_000);
        assert_eq!(g.totals(), (1, 950));
        assert_eq!(said.len(), 1, "{said:?}");
        assert_eq!(said[0].0, 3_150);
        assert!(said[0].1.contains("stopped for about 950 ms:"), "{said:?}");
        // The shortest there is: one block of a card.
        let (g, said) = passes(|now| if now < 3_000 { 0.0 } else { 10.7 }, 20_000);
        assert_eq!((g.totals(), said.len()), ((1, 11), 1));
    }

    #[test]
    fn a_block_that_comes_late_is_no_stop() {
        // Every seventh look finds it 20 ms behind, and the next where it should be; and the
        // device's clock is 200 ppm slow.
        let late = |now: u64| f64::from(now.is_multiple_of(350)) * 20.0 + now as f64 * 0.000_2;
        let (g, said) = passes(late, 600_000);
        assert_eq!((g.totals(), said.len()), ((0, 0), 0), "{said:?}");
    }

    #[test]
    fn a_block_stamped_too_early_is_no_stop_either() {
        // One look 20 ms ahead; and one 8 ms ahead every 1.4 s.
        let (g, said) = passes(|now| f64::from(now == 3_000) * -20.0, 20_000);
        assert_eq!((g.totals(), said.len()), ((0, 0), 0), "{said:?}");
        let often = |now: u64| f64::from(now.is_multiple_of(1_400)) * -8.0;
        let (g, said) = passes(often, 60_000);
        assert_eq!((g.totals(), said.len()), ((0, 0), 0), "{said:?}");
        // Ahead for good (its first blocks were stamped late), and then a stop.
        let then = |now: u64| match now {
            0..3_000 => 0.0,
            3_000..9_000 => -30.0,
            _ => 70.0,
        };
        let (g, _) = passes(then, 20_000);
        assert_eq!(g.totals(), (1, 100));
    }

    #[test]
    fn many_stops_are_a_line_in_10_s_and_none_is_lost() {
        // One of 30 ms every second for a minute.
        let (g, said) = passes(|now| (now.min(60_000) / 1_000) as f64 * 30.0, 90_000);
        assert_eq!(g.totals(), (60, 1_800));
        assert!((6..=8).contains(&said.len()), "{said:?}");
        let sum: u64 = said
            .iter()
            .map(|(_, l)| {
                let ms = l.split("about ").nth(1).unwrap();
                ms.split(' ').next().unwrap().parse::<u64>().unwrap()
            })
            .sum();
        assert_eq!(sum, 1_800, "{said:?}");
    }

    #[test]
    fn another_device_starts_anew() {
        let mut g = InputGaps::default();
        g.look(0, 1, 0, (48_000, 0.0), RATE);
        for n in 1..20u64 {
            let line = g.look(
                n * 50,
                2,
                n as i64 * 50_000_000,
                (n as u32 * 2_400, 0.0),
                RATE,
            );
            assert_eq!(line, None);
        }
        assert_eq!(g.totals(), (0, 0));
    }
}

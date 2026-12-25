// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

//! The time where the computer is, from the system itself: its time zone as it is set now (a
//! laptop that travels), and its rules for the day asked about (summer time). No time zone data
//! of our own, and no crate for it.

use crate::words::LocalTime;

/// `at` (seconds since 1970) as this computer's clock shows it. UTC when the system does not say.
#[cfg(unix)]
pub fn system(at: u64) -> LocalTime {
    extern "C" {
        // POSIX, <time.h>: localtime_r need not look at the zone again, this does.
        fn tzset();
    }
    let Ok(t) = libc::time_t::try_from(at) else {
        return utc(at);
    };
    // SAFETY: a tm is numbers and a pointer, for all of which zero is a value.
    let mut tm: libc::tm = unsafe { std::mem::zeroed() };
    // SAFETY: `t` and `tm` are this call's own; `tm` is only written, and read after.
    let said = unsafe {
        tzset();
        libc::localtime_r(&t, &mut tm)
    };
    if said.is_null() {
        return utc(at);
    }
    let n = |n: libc::c_int| u32::try_from(n).unwrap_or(0);
    LocalTime {
        year: tm.tm_year + 1900,
        month: n(tm.tm_mon) + 1,
        day: n(tm.tm_mday),
        weekday: n(tm.tm_wday),
        hour: n(tm.tm_hour),
        minute: n(tm.tm_min),
        offset_min: i32::try_from(tm.tm_gmtoff / 60).unwrap_or(0),
    }
}

/// `at` (seconds since 1970) as this computer's clock shows it. UTC when the system does not say.
#[cfg(windows)]
pub fn system(at: u64) -> LocalTime {
    /// Win32's SYSTEMTIME.
    #[repr(C)]
    #[derive(Clone, Copy, Default)]
    struct SystemTime {
        year: u16,
        month: u16,
        weekday: u16,
        day: u16,
        hour: u16,
        minute: u16,
        second: u16,
        ms: u16,
    }
    #[link(name = "kernel32")]
    extern "system" {
        // The first null: the zone set now, by the rules of the year asked about.
        fn SystemTimeToTzSpecificLocalTimeEx(
            zone: *const std::ffi::c_void,
            utc: *const SystemTime,
            local: *mut SystemTime,
        ) -> i32;
    }
    let u = utc(at);
    let of = |n: u32| u16::try_from(n).unwrap_or(0);
    let from = SystemTime {
        year: u16::try_from(u.year).unwrap_or(0),
        month: of(u.month),
        weekday: of(u.weekday),
        day: of(u.day),
        hour: of(u.hour),
        minute: of(u.minute),
        second: of((at % 60) as u32),
        ms: 0,
    };
    let mut to = SystemTime::default();
    // SAFETY: both structs are this call's own, laid out as Win32 has them; null is allowed.
    if unsafe { SystemTimeToTzSpecificLocalTimeEx(std::ptr::null(), &from, &mut to) } == 0 {
        return u;
    }
    let (month, day) = (u32::from(to.month), u32::from(to.day));
    let minutes = |days: i64, h: u32, m: u32| days * 1_440 + i64::from(h * 60 + m);
    let there = minutes(
        days_from_civil(i64::from(to.year), month, day),
        to.hour.into(),
        to.minute.into(),
    );
    let here = minutes((at / 86_400) as i64, u.hour, u.minute);
    LocalTime {
        year: to.year.into(),
        month,
        day,
        weekday: to.weekday.into(),
        hour: to.hour.into(),
        minute: to.minute.into(),
        offset_min: (there - here) as i32,
    }
}

/// `at` in UTC. (The calendar's arithmetic: Howard Hinnant, "chrono-Compatible Low-Level Date
/// Algorithms", in the public domain.)
pub fn utc(at: u64) -> LocalTime {
    let days = (at / 86_400) as i64;
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    LocalTime {
        year: (yoe + era * 400 + i64::from(month <= 2)) as i32,
        month: month as u32,
        day: (doy - (153 * mp + 2) / 5 + 1) as u32,
        weekday: ((days + 4) % 7) as u32,
        hour: (at % 86_400 / 3_600) as u32,
        minute: (at % 3_600 / 60) as u32,
        offset_min: 0,
    }
}

/// The days since 1970 of a date.
#[cfg(any(windows, test))]
fn days_from_civil(year: i64, month: u32, day: u32) -> i64 {
    let y = if month <= 2 { year - 1 } else { year };
    let era = y.div_euclid(400);
    let yoe = y.rem_euclid(400);
    let mp = i64::from((month + 9) % 12);
    let doy = (153 * mp + 2) / 5 + i64::from(day) - 1;
    era * 146_097 + yoe * 365 + yoe / 4 - yoe / 100 + doy - 719_468
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_calendar_holds_for_two_hundred_years() {
        for day in 0..73_000u64 {
            let t = utc(day * 86_400 + 3_660);
            let back = days_from_civil(t.year.into(), t.month, t.day);
            assert_eq!((back, t.hour, t.minute), (day as i64, 1, 1));
        }
        // 2028-02-29, a Tuesday.
        let t = utc(1_835_395_200);
        assert_eq!((t.year, t.month, t.day, t.weekday), (2028, 2, 29, 2));
    }

    /// The system's own time, asked in a process of its own whose zone is set: New York around
    /// the end of summer time, 2026-11-01 06:00 UTC, and Berlin.
    #[cfg(unix)]
    #[test]
    fn the_systems_zone_and_its_summer_time_are_followed() {
        const ASKED: &str = "ANYWAY_LOCAL_TIME";
        if std::env::var_os(ASKED).is_some() {
            for at in [1_793_511_000, 1_793_514_600, 1_798_207_500] {
                let t = system(at);
                println!(
                    "said {:02}-{:02} {} {:02}:{:02} {}",
                    t.month, t.day, t.weekday, t.hour, t.minute, t.offset_min
                );
            }
            return;
        }
        let ask = |zone: &str| -> Vec<String> {
            let out = std::process::Command::new(std::env::current_exe().unwrap())
                .args(["--exact", "--nocapture"])
                .arg("local_time::tests::the_systems_zone_and_its_summer_time_are_followed")
                .env(ASKED, "1")
                .env("TZ", zone)
                .output()
                .unwrap();
            let out = String::from_utf8_lossy(&out.stdout).into_owned();
            let said = out.lines().filter_map(|l| l.split("said ").nth(1));
            said.map(str::to_string).collect()
        };
        // Written out as POSIX has it: no zone files needed.
        assert_eq!(
            ask("EST5EDT,M3.2.0,M11.1.0"),
            [
                "11-01 0 01:30 -240",
                "11-01 0 01:30 -300",
                "12-25 5 09:05 -300"
            ]
        );
        assert_eq!(
            ask("CET-1CEST,M3.5.0,M10.5.0/3"),
            ["11-01 0 06:30 60", "11-01 0 07:30 60", "12-25 5 15:05 60"]
        );
    }

    /// Wherever this runs: the time and its distance from UTC agree.
    #[test]
    fn the_offset_said_is_the_one_used() {
        for at in (1_767_225_600..1_798_761_600).step_by(40 * 86_400) {
            let t = system(at);
            let days = days_from_civil(t.year.into(), t.month, t.day);
            let minutes = days * 1_440 + i64::from(t.hour * 60 + t.minute);
            assert_eq!(minutes - i64::from(t.offset_min), (at / 60) as i64);
        }
    }
}

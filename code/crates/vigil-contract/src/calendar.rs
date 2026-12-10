//! The calendar of a run: the evening it starts on, the site's timezone, and
//! the one rule for the local wall time of run time `t`.
//!
//! A night is named by the date of its evening (as `insights` names it), and
//! its clock counts from that evening's local midnight: a run whose
//! `startClockS` is before noon starts the next morning (02:00 is night clock
//! 26:00). So the local wall time of run time `t` is
//!
//!   date 00:00 + night_clock(startClockS) + t
//!
//! Every reader uses this rule: the web's clock labels, the cloud's replay
//! of the demo home, the room node's insights. `wall_clock_cases` are its
//! fixed examples, written beside the TS bindings for the web's test.

use serde::{Deserialize, Serialize};
use ts_rs::TS;

pub const DAY_S: f64 = 86_400.0;

/// The evening a run starts on and the site's timezone.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct RunCalendar {
    /// Local date of the evening the run starts on, "YYYY-MM-DD".
    pub date: String,
    /// The site's IANA timezone (wall times are local to it).
    pub timezone: String,
}

impl RunCalendar {
    pub fn new(date: &str, timezone: &str) -> Result<Self, String> {
        parse_date(date)?;
        if timezone.is_empty() {
            return Err("timezone: empty".into());
        }
        Ok(RunCalendar { date: date.into(), timezone: timezone.into() })
    }

    /// The same site `days` evenings later.
    pub fn plus_days(&self, days: i64) -> Result<Self, String> {
        Ok(RunCalendar { date: add_days(&self.date, days)?, timezone: self.timezone.clone() })
    }

    /// Local wall time of run time `t` of a run starting at `start_clock_s`.
    pub fn wall_time(&self, start_clock_s: f64, t: f64) -> Result<String, String> {
        wall_time(&self.date, start_clock_s, t)
    }
}

/// Night clock of a wall clock (seconds after local midnight): before noon
/// belongs to the previous evening's night (+24 h).
pub fn night_clock(wall_clock_s: f64) -> f64 {
    if wall_clock_s < 12.0 * 3600.0 {
        wall_clock_s + DAY_S
    } else {
        wall_clock_s
    }
}

/// (year, month, day) of "YYYY-MM-DD"; rejects anything else and impossible days.
pub fn parse_date(s: &str) -> Result<(i32, u32, u32), String> {
    let bad = || format!("date {s:?}: expected YYYY-MM-DD");
    let b = s.as_bytes();
    if b.len() != 10 || b[4] != b'-' || b[7] != b'-' {
        return Err(bad());
    }
    let num = |r: std::ops::Range<usize>| -> Result<u32, String> {
        let part = &s[r];
        if part.bytes().all(|c| c.is_ascii_digit()) {
            part.parse().map_err(|_| bad())
        } else {
            Err(bad())
        }
    };
    let (y, m, d) = (num(0..4)? as i32, num(5..7)?, num(8..10)?);
    if !(1..=12).contains(&m) || d == 0 || d > days_in_month(y, m) {
        return Err(format!("date {s:?}: no such day"));
    }
    Ok((y, m, d))
}

fn is_leap(y: i32) -> bool {
    (y % 4 == 0 && y % 100 != 0) || y % 400 == 0
}

fn days_in_month(y: i32, m: u32) -> u32 {
    match m {
        4 | 6 | 9 | 11 => 30,
        2 if is_leap(y) => 29,
        2 => 28,
        _ => 31,
    }
}

/// Days since 1970-01-01 of a civil date (proleptic Gregorian; H. Hinnant's
/// `days_from_civil`).
fn days_from_civil(y: i32, m: u32, d: u32) -> i64 {
    let y = if m <= 2 { y as i64 - 1 } else { y as i64 };
    let era = if y >= 0 { y } else { y - 399 } / 400;
    let yoe = y - era * 400;
    let mp = (m as i64 + 9) % 12;
    let doy = (153 * mp + 2) / 5 + d as i64 - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

/// The civil date of days since 1970-01-01 (H. Hinnant's `civil_from_days`).
fn civil_from_days(z: i64) -> (i32, u32, u32) {
    let z = z + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    let y = (yoe + era * 400 + if m <= 2 { 1 } else { 0 }) as i32;
    (y, m, d)
}

/// The date `days` after `date`.
pub fn add_days(date: &str, days: i64) -> Result<String, String> {
    let (y, m, d) = parse_date(date)?;
    let (y, m, d) = civil_from_days(days_from_civil(y, m, d) + days);
    Ok(format!("{y:04}-{m:02}-{d:02}"))
}

/// Local wall time of run time `t` (s) of a run starting at `start_clock_s`
/// on the evening `date`: "YYYY-MM-DDTHH:MM:SS.mmm", to the millisecond.
pub fn wall_time(date: &str, start_clock_s: f64, t: f64) -> Result<String, String> {
    let (y, m, d) = parse_date(date)?;
    let ms = ((night_clock(start_clock_s) + t) * 1000.0).round() as i64;
    let day = ms.div_euclid(86_400_000);
    let in_day = ms.rem_euclid(86_400_000);
    let (y, m, d) = civil_from_days(days_from_civil(y, m, d) + day);
    let (h, min, s, milli) = (in_day / 3_600_000, in_day / 60_000 % 60, in_day / 1000 % 60, in_day % 1000);
    Ok(format!("{y:04}-{m:02}-{d:02}T{h:02}:{min:02}:{s:02}.{milli:03}"))
}

/// One fixed example of the rule, for every reader's test.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WallClockCase {
    pub date: String,
    pub start_clock_s: f32,
    pub t: f32,
    pub wall: String,
}

/// The rule's examples: the showcase night, a day window across two
/// midnights, the noon boundary, a year end and a leap day. Times are whole
/// or half seconds, exact in f32.
pub fn wall_clock_cases() -> Vec<WallClockCase> {
    let cases: [(&str, f32, f32); 9] = [
        ("2026-11-11", 7200.0, 0.0),
        ("2026-11-11", 7200.0, 791.5),
        ("2026-11-11", 68_400.0, 0.0),
        ("2026-11-11", 68_400.0, 104_399.5),
        ("2026-11-11", 43_200.0, 0.0),
        ("2026-11-11", 43_199.0, 0.0),
        ("2026-12-31", 68_400.0, 21_600.0),
        ("2028-02-28", 79_200.0, 7200.0),
        ("2028-02-28", 79_200.0, 93_600.0),
    ];
    cases
        .iter()
        .map(|&(date, start, t)| WallClockCase {
            date: date.into(),
            start_clock_s: start,
            t,
            wall: wall_time(date, start as f64, t as f64).expect("valid case"),
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_rule_by_hand() {
        let expect = [
            "2026-11-12T02:00:00.000",
            "2026-11-12T02:13:11.500",
            "2026-11-11T19:00:00.000",
            "2026-11-12T23:59:59.500",
            "2026-11-11T12:00:00.000",
            "2026-11-12T11:59:59.000",
            "2027-01-01T01:00:00.000",
            "2028-02-29T00:00:00.000",
            "2028-03-01T00:00:00.000",
        ];
        let got: Vec<String> = wall_clock_cases().into_iter().map(|c| c.wall).collect();
        assert_eq!(got, expect);
    }

    #[test]
    fn dates_are_checked_and_count_across_months_and_years() {
        assert_eq!(parse_date("2026-11-11"), Ok((2026, 11, 11)));
        for bad in ["2026-11-31", "2027-02-29", "2026-13-01", "2026-1-11", "26-11-11x", "2026/11/11", "2026-11-1a"] {
            assert!(parse_date(bad).is_err(), "{bad}");
        }
        assert_eq!(add_days("2026-11-11", 1).unwrap(), "2026-11-12");
        assert_eq!(add_days("2026-12-31", 1).unwrap(), "2027-01-01");
        assert_eq!(add_days("2028-03-01", -1).unwrap(), "2028-02-29");
        assert_eq!(add_days("1970-01-01", 0).unwrap(), "1970-01-01");
        // Every day of 1999..2101 maps back to itself.
        for z in days_from_civil(1999, 1, 1)..days_from_civil(2101, 1, 1) {
            let (y, m, d) = civil_from_days(z);
            assert_eq!(days_from_civil(y, m, d), z);
        }
        assert!(RunCalendar::new("2026-11-11", "").is_err());
        assert_eq!(RunCalendar::new("2026-11-11", "UTC").unwrap().plus_days(6).unwrap().date, "2026-11-17");
    }

    /// The examples for the web's test (and the cloud's), next to the TS
    /// bindings, written by the same `cargo test` that writes them.
    #[test]
    fn write_the_cases_for_the_other_readers() {
        let Ok(dir) = std::env::var("TS_RS_EXPORT_DIR") else {
            panic!("TS_RS_EXPORT_DIR is set by code/.cargo/config.toml");
        };
        let path = std::path::Path::new(&dir).join("wallClockCases.json");
        let json = serde_json::to_string_pretty(&wall_clock_cases()).unwrap() + "\n";
        std::fs::write(&path, json).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
    }
}

//! Download time windows and the confirmed "shut down when done" action.
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", default)]
pub struct Schedule {
    pub enabled: bool,
    /// Local "HH:MM". When start > stop the window spans midnight.
    pub start: String,
    pub stop: String,
    /// Monday first. The day is the one on which the window starts.
    pub days: [bool; 7],
}
impl Default for Schedule {
    fn default() -> Self {
        Self {
            enabled: false,
            start: "01:00".into(),
            stop: "07:00".into(),
            days: [true; 7],
        }
    }
}

fn minutes(s: &str) -> Result<u32, String> {
    let t = jiff::civil::Time::strptime("%H:%M", s.trim())
        .map_err(|_| format!("Time {s:?} must be HH:MM"))?;
    Ok(u32::from(t.hour().unsigned_abs()) * 60 + u32::from(t.minute().unsigned_abs()))
}

impl Schedule {
    pub fn validate(&self) -> Result<(), String> {
        let (a, b) = (minutes(&self.start)?, minutes(&self.stop)?);
        if a == b {
            return Err("Start and stop times must differ".into());
        }
        if self.enabled && !self.days.iter().any(|d| *d) {
            return Err("Pick at least one day".into());
        }
        Ok(())
    }
    /// Whether downloads may run at `weekday` (0 = Monday) and `minute` of day.
    pub fn open_at(&self, weekday: usize, minute: u32) -> bool {
        if !self.enabled {
            return true;
        }
        let (Ok(a), Ok(b)) = (minutes(&self.start), minutes(&self.stop)) else {
            return true;
        };
        let day = |d: usize| self.days[d % 7];
        if a < b {
            day(weekday) && (a..b).contains(&minute)
        } else {
            (day(weekday) && minute >= a) || (day(weekday + 6) && minute < b)
        }
    }
    pub fn open_now(&self) -> bool {
        // Local wall-clock time in the system time zone.
        let now = jiff::Zoned::now();
        self.open_at(
            usize::from(now.weekday().to_monday_zero_offset().unsigned_abs()),
            u32::from(now.hour().unsigned_abs()) * 60 + u32::from(now.minute().unsigned_abs()),
        )
    }
}

/// Seconds Windows waits before shutting down; `shutdown /a` cancels it.
pub const SHUTDOWN_GRACE_SECS: u32 = 60;

/// The Windows shutdown program, resolved from the system folder.
pub fn shutdown_program() -> Result<std::path::PathBuf, String> {
    let root = std::env::var_os("SystemRoot").ok_or("SystemRoot is not set")?;
    let p = std::path::PathBuf::from(root)
        .join("System32")
        .join("shutdown.exe");
    if !p.is_absolute() {
        return Err("Invalid system folder".into());
    }
    Ok(p)
}
pub fn shutdown_args() -> Vec<String> {
    vec![
        "/s".into(),
        "/t".into(),
        SHUTDOWN_GRACE_SECS.to_string(),
        "/c".into(),
        "DKM finished all downloads. Run \"shutdown /a\" to cancel.".into(),
    ]
}
pub fn abort_args() -> Vec<String> {
    vec!["/a".into()]
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn windows_in_one_day_and_over_midnight() {
        let mut s = Schedule {
            enabled: true,
            start: "09:00".into(),
            stop: "17:30".into(),
            ..Default::default()
        };
        s.validate().unwrap();
        assert!(s.open_at(0, 9 * 60));
        assert!(!s.open_at(0, 17 * 60 + 30));
        assert!(!s.open_at(0, 8 * 60));
        s.days = [true, false, true, true, true, true, true];
        assert!(!s.open_at(1, 10 * 60));
        // 23:00 → 06:00, Tuesday off: Monday night runs into Tuesday morning,
        // Tuesday night does not start.
        s.start = "23:00".into();
        s.stop = "06:00".into();
        assert!(s.open_at(0, 23 * 60 + 30));
        assert!(s.open_at(1, 5 * 60));
        assert!(!s.open_at(1, 23 * 60 + 30));
        assert!(!s.open_at(2, 5 * 60));
        assert!(!s.open_at(0, 12 * 60));
        // Sunday night into Monday.
        assert!(s.open_at(0, 60) == s.days[6]);
        s.enabled = false;
        assert!(s.open_at(1, 12 * 60));
    }
    #[test]
    fn rejects_bad_times() {
        for (a, b) in [
            ("25:00", "01:00"),
            ("1:00pm", "02:00"),
            ("03:00", "03:00"),
            ("", "01:00"),
        ] {
            let s = Schedule {
                start: a.into(),
                stop: b.into(),
                ..Default::default()
            };
            assert!(s.validate().is_err(), "{a} {b}");
        }
        let s = Schedule {
            enabled: true,
            days: [false; 7],
            ..Default::default()
        };
        assert!(s.validate().is_err());
    }
    #[test]
    fn shutdown_uses_the_system_program_with_a_grace_period() {
        let p = shutdown_program().unwrap();
        assert!(p.ends_with(r"System32\shutdown.exe"));
        assert!(p.exists());
        assert_eq!(shutdown_args()[..3], ["/s", "/t", "60"]);
        assert_eq!(abort_args(), ["/a"]);
    }
}

#[cfg(test)]
mod clock {
    use super::*;
    #[test]
    fn times_parse_and_the_local_clock_is_read() {
        assert_eq!(minutes("00:00").unwrap(), 0);
        assert_eq!(minutes(" 23:59 ").unwrap(), 1439);
        assert_eq!(minutes("07:05").unwrap(), 425);
        for bad in ["24:00", "12:60", "7", "", "ab:cd", "12:00:00"] {
            assert!(minutes(bad).is_err(), "{bad}");
        }
        // Every minute of every day is open in the default disabled
        // schedule, and reading the system time zone must not fail.
        assert!(Schedule::default().open_now());
        let always = Schedule {
            enabled: true,
            start: "00:00".into(),
            stop: "23:59".into(),
            days: [true; 7],
        };
        let minute = || {
            let now = jiff::Zoned::now();
            u32::from(now.hour().unsigned_abs()) * 60 + u32::from(now.minute().unsigned_abs())
        };
        let (before, open, after) = (minute(), always.open_now(), minute());
        assert!(open == (before < 1439) || open == (after < 1439));
    }

    /// The schedule must follow the Windows wall clock, not UTC or a guessed
    /// zone: compare with the time Windows itself reports.
    #[cfg(windows)]
    #[test]
    fn local_time_matches_windows() {
        let windows = || {
            let out = std::process::Command::new("powershell")
                .args([
                    "-NoProfile",
                    "-Command",
                    "$d = Get-Date; \"$([int]$d.DayOfWeek) $($d.ToString('HH:mm'))\"",
                ])
                .output()
                .unwrap();
            let text = String::from_utf8(out.stdout).unwrap();
            let (day, time) = text.trim().split_once(' ').unwrap();
            // .NET DayOfWeek is Sunday = 0.
            let day: usize = day.parse().unwrap();
            ((day + 6) % 7, minutes(time).unwrap())
        };
        let ours = || {
            let now = jiff::Zoned::now();
            (
                usize::from(now.weekday().to_monday_zero_offset().unsigned_abs()),
                u32::from(now.hour().unsigned_abs()) * 60 + u32::from(now.minute().unsigned_abs()),
            )
        };
        let (a, b, c) = (ours(), windows(), ours());
        assert!(b == a || b == c, "jiff {a:?}/{c:?}, Windows {b:?}");
    }
}

#[cfg(test)]
mod properties {
    use super::*;
    use proptest::prelude::*;
    proptest! {
        #![proptest_config(ProptestConfig::with_cases(300))]
        /// For every minute of the week, the window is open exactly when a
        /// brute-force walk from each enabled start says it is.
        #[test]
        fn windows_match_a_brute_force_model(
            a in 0u32..1440,
            b in 0u32..1440,
            days in proptest::array::uniform7(any::<bool>()),
        ) {
            prop_assume!(a != b && days.iter().any(|d| *d));
            let s = Schedule {
                enabled: true,
                start: format!("{:02}:{:02}", a / 60, a % 60),
                stop: format!("{:02}:{:02}", b / 60, b % 60),
                days,
            };
            s.validate().unwrap();
            let week = 7 * 1440;
            let mut model = vec![false; week];
            let len = if a < b { b - a } else { 1440 - a + b } as usize;
            for (d, on) in days.iter().enumerate() {
                if *on {
                    let begin = d * 1440 + a as usize;
                    for m in begin..begin + len {
                        model[m % week] = true;
                    }
                }
            }
            for (m, expected) in model.iter().enumerate() {
                prop_assert_eq!(s.open_at(m / 1440, (m % 1440) as u32), *expected, "minute {}", m);
            }
        }
    }
}

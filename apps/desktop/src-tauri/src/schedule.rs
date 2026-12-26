//! Download time windows and the confirmed "shut down when done" action.
use chrono::{Datelike, NaiveTime, Timelike};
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
    let t = NaiveTime::parse_from_str(s.trim(), "%H:%M")
        .map_err(|_| format!("Time {s:?} must be HH:MM"))?;
    Ok(t.hour() * 60 + t.minute())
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
        let now = chrono::Local::now();
        self.open_at(
            now.weekday().num_days_from_monday() as usize,
            now.hour() * 60 + now.minute(),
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

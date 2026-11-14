//! Log line time stamps (extension `server-log-times`, docs/extensions/server-manager/LOG-TIMES.md): the one format the server
//! writes and the Server Manager reads back. No dependencies: the local time zone comes from the C library / kernel32.
//!
//! A stamped line is vanilla 1.6.4's `FileLogger` format, `yyyy-MM-dd HH:mm:ss [LEVEL] message` in local time, e.g.
//! `2026-11-13 16:24:05 [INFO] Done. Listening on 0.0.0.0:25565`. [`parse_prefix`] reads exactly that prefix (digits, one space,
//! digits, one space, `[INFO]`, `[WARNING]` or `[SEVERE]`, one space) and nothing looser, so a line that merely contains a date is
//! never taken for a stamped one.

/// A local date and time to the second.
#[derive(Clone, Copy, PartialEq, Eq, Debug, PartialOrd, Ord)]
pub struct LogStamp {
    pub year: u16,
    pub month: u8,
    pub day: u8,
    pub hour: u8,
    pub minute: u8,
    pub second: u8,
}

/// The three levels of a vanilla log line (`java.util.logging`).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum LogLevel {
    Info,
    Warning,
    Severe,
}

impl LogLevel {
    pub fn name(self) -> &'static str {
        match self {
            LogLevel::Info => "INFO",
            LogLevel::Warning => "WARNING",
            LogLevel::Severe => "SEVERE",
        }
    }
}

impl LogStamp {
    /// `2026-11-13 16:24:05`
    pub fn full(&self) -> String {
        format!("{:04}-{:02}-{:02} {:02}:{:02}:{:02}", self.year, self.month, self.day, self.hour, self.minute, self.second)
    }

    /// `16:24:05`
    pub fn hms(&self) -> String {
        format!("{:02}:{:02}:{:02}", self.hour, self.minute, self.second)
    }

    /// The local time at `unix_secs` seconds after 1970-01-01 UTC.
    pub fn from_unix_local(unix_secs: i64) -> Self {
        let off = local_offset_secs(unix_secs);
        Self::from_unix_utc(unix_secs + off)
    }

    /// The civil time of `secs` seconds after 1970-01-01 (no zone applied).
    pub fn from_unix_utc(secs: i64) -> Self {
        let days = secs.div_euclid(86_400);
        let sod = secs.rem_euclid(86_400);
        // civil-from-days (Howard Hinnant)
        let z = days + 719_468;
        let era = z.div_euclid(146_097);
        let doe = z - era * 146_097;
        let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
        let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
        let mp = (5 * doy + 2) / 153;
        let d = doy - (153 * mp + 2) / 5 + 1;
        let m = if mp < 10 { mp + 3 } else { mp - 9 };
        let y = yoe + era * 400 + i64::from(m <= 2);
        LogStamp { year: y.clamp(0, 9999) as u16, month: m as u8, day: d as u8, hour: (sod / 3600) as u8, minute: (sod / 60 % 60) as u8, second: (sod % 60) as u8 }
    }

    /// Now, in the local time zone.
    pub fn now() -> Self {
        let secs = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs() as i64).unwrap_or(0);
        Self::from_unix_local(secs)
    }
}

/// `2026-11-13 16:24:05 [INFO] ` (with the trailing space).
pub fn prefix(stamp: &LogStamp, level: LogLevel) -> String {
    format!("{} [{}] ", stamp.full(), level.name())
}

/// A whole stamped line without the newline.
pub fn format_line(stamp: &LogStamp, level: LogLevel, message: &str) -> String {
    format!("{}{}", prefix(stamp, level), message)
}

/// Splits a stamped line into its time, its level and the message; `None` when the line does not start with exactly the stamp format
/// (a line of an older server, a stack trace line, a panic message).
pub fn parse_prefix(line: &str) -> Option<(LogStamp, LogLevel, &str)> {
    let b = line.as_bytes();
    // "yyyy-MM-dd HH:mm:ss [" is 21 bytes
    if b.len() < 22 {
        return None;
    }
    let num = |from: usize, len: usize| -> Option<u32> {
        let s = &b[from..from + len];
        if !s.iter().all(u8::is_ascii_digit) {
            return None;
        }
        Some(s.iter().fold(0u32, |a, d| a * 10 + u32::from(d - b'0')))
    };
    if b[4] != b'-' || b[7] != b'-' || b[10] != b' ' || b[13] != b':' || b[16] != b':' || b[19] != b' ' || b[20] != b'[' {
        return None;
    }
    let (year, month, day, hour, minute, second) = (num(0, 4)?, num(5, 2)?, num(8, 2)?, num(11, 2)?, num(14, 2)?, num(17, 2)?);
    if !(1..=12).contains(&month) || !(1..=31).contains(&day) || hour > 23 || minute > 59 || second > 60 {
        return None;
    }
    let rest = &line[21..];
    let (level, after) = if let Some(r) = rest.strip_prefix("INFO] ") {
        (LogLevel::Info, r)
    } else if let Some(r) = rest.strip_prefix("WARNING] ") {
        (LogLevel::Warning, r)
    } else if let Some(r) = rest.strip_prefix("SEVERE] ") {
        (LogLevel::Severe, r)
    } else {
        return None;
    };
    Some((LogStamp { year: year as u16, month: month as u8, day: day as u8, hour: hour as u8, minute: minute as u8, second: second.min(59) as u8 }, level, after))
}

/// The local offset from UTC in seconds at `unix_secs` (the zone's rules at that moment).
#[cfg(unix)]
fn local_offset_secs(unix_secs: i64) -> i64 {
    #[repr(C)]
    struct Tm {
        tm_sec: i32,
        tm_min: i32,
        tm_hour: i32,
        tm_mday: i32,
        tm_mon: i32,
        tm_year: i32,
        tm_wday: i32,
        tm_yday: i32,
        tm_isdst: i32,
        tm_gmtoff: i64,
        tm_zone: *const u8,
    }
    extern "C" {
        fn localtime_r(t: *const i64, out: *mut Tm) -> *mut Tm;
    }
    let mut tm: Tm = unsafe { std::mem::zeroed() };
    let r = unsafe { localtime_r(&unix_secs, &mut tm) };
    if r.is_null() {
        0
    } else {
        tm.tm_gmtoff
    }
}

/// Windows: `GetTimeZoneInformation` (the zone's current bias; the rule of that date is not looked up: a log line is at most seconds old).
#[cfg(windows)]
fn local_offset_secs(_unix_secs: i64) -> i64 {
    #[repr(C)]
    struct SystemTime([u16; 8]);
    #[repr(C)]
    struct TimeZoneInformation {
        bias: i32,
        standard_name: [u16; 32],
        standard_date: SystemTime,
        standard_bias: i32,
        daylight_name: [u16; 32],
        daylight_date: SystemTime,
        daylight_bias: i32,
    }
    #[link(name = "kernel32")]
    extern "system" {
        fn GetTimeZoneInformation(info: *mut TimeZoneInformation) -> u32;
    }
    let mut info: TimeZoneInformation = unsafe { std::mem::zeroed() };
    let r = unsafe { GetTimeZoneInformation(&mut info) };
    let bias = match r {
        1 => info.bias + info.standard_bias,
        2 => info.bias + info.daylight_bias,
        0 => info.bias,
        _ => 0,
    };
    -i64::from(bias) * 60
}

#[cfg(not(any(unix, windows)))]
fn local_offset_secs(_unix_secs: i64) -> i64 {
    0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn civil_time_of_known_instants() {
        assert_eq!(LogStamp::from_unix_utc(0).full(), "1970-01-01 00:00:00");
        // 2026-11-13 16:24:05 UTC
        assert_eq!(LogStamp::from_unix_utc(1_794_587_045).full(), "2026-11-13 16:24:05");
        // leap day
        assert_eq!(LogStamp::from_unix_utc(1_709_164_800 + 3661).full(), "2024-02-29 01:01:01");
        assert_eq!(LogStamp::from_unix_utc(-1).full(), "1969-12-31 23:59:59");
    }

    #[test]
    fn a_line_is_the_vanilla_format() {
        let s = LogStamp { year: 2026, month: 11, day: 13, hour: 16, minute: 24, second: 5 };
        assert_eq!(format_line(&s, LogLevel::Info, "Done. Listening on 0.0.0.0:25565"), "2026-11-13 16:24:05 [INFO] Done. Listening on 0.0.0.0:25565");
        assert_eq!(format_line(&s, LogLevel::Warning, "x"), "2026-11-13 16:24:05 [WARNING] x");
        assert_eq!(s.hms(), "16:24:05");
        assert_eq!(s.full(), "2026-11-13 16:24:05");
    }

    #[test]
    fn the_format_parses_back() {
        let s = LogStamp { year: 2026, month: 1, day: 2, hour: 3, minute: 4, second: 5 };
        for level in [LogLevel::Info, LogLevel::Warning, LogLevel::Severe] {
            for msg in ["", "plain", "[INFO] inner", "2026-01-01 00:00:00 [INFO] nested", "ünï ☃ \u{a7}c"] {
                let line = format_line(&s, level, msg);
                assert_eq!(parse_prefix(&line), Some((s, level, msg)), "{line:?}");
            }
        }
    }

    #[test]
    fn only_the_exact_prefix_is_a_stamp() {
        for bad in [
            "",
            "Done. Listening on 0.0.0.0:25565",
            "[INFO] no time",
            "2026-11-13 16:24:05 no level",
            "2026-11-13 16:24:05 [DEBUG] x",
            "2026-11-13 16:24:05 [INFO]x",
            "2026-11-13T16:24:05 [INFO] x",
            "2026-13-13 16:24:05 [INFO] x",
            "2026-11-13 24:00:00 [INFO] x",
            " 2026-11-13 16:24:05 [INFO] x",
            "2026-11-13 16:24:0 [INFO] x",
            "٢٠٢٦-11-13 16:24:05 [INFO] x",
            "Alice: 2026-11-13 16:24:05 [INFO] x",
        ] {
            assert_eq!(parse_prefix(bad), None, "{bad:?}");
        }
    }

    #[test]
    fn now_is_a_plausible_local_time() {
        let n = LogStamp::now();
        assert!(n.year >= 2025 && (1..=12).contains(&n.month) && (1..=31).contains(&n.day) && n.hour < 24);
        // the offset is within the real zones' range
        let utc = LogStamp::from_unix_utc(std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_secs() as i64);
        assert!(i64::from(n.year) - i64::from(utc.year) <= 1);
    }
}

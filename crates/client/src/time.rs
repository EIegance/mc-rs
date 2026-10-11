//! Clock helpers: `System.currentTimeMillis()`, the local time-zone offset and `new SimpleDateFormat()` (en_US:
//! `M/d/yy h:mm a`).

pub fn now_ms() -> i64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis() as i64).unwrap_or(0)
}

/// The current offset of local time from UTC in minutes (Windows: `GetTimeZoneInformation`; elsewhere UTC).
#[cfg(windows)]
pub fn local_offset_minutes() -> i64 {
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
    -(bias as i64)
}

#[cfg(not(windows))]
pub fn local_offset_minutes() -> i64 {
    0
}

/// (year, month 1..12, day, hour, minute) of a local time in milliseconds since the epoch.
pub fn civil(local_ms: i64) -> (i64, u32, u32, u32, u32) {
    let secs = local_ms.div_euclid(1000);
    let days = secs.div_euclid(86400);
    let sod = secs.rem_euclid(86400);
    // civil-from-days (Howard Hinnant)
    let z = days + 719468;
    let era = z.div_euclid(146097);
    let doe = z - era * 146097;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    let y = yoe + era * 400 + if m <= 2 { 1 } else { 0 };
    (y, m, d, (sod / 3600) as u32, (sod % 3600 / 60) as u32)
}

/// `new SimpleDateFormat().format(new Date(ms))` in the en_US locale: `M/d/yy h:mm a`.
pub fn format_date(ms: i64) -> String {
    let (y, m, d, h, min) = civil(ms + local_offset_minutes() * 60_000);
    let h12 = if h % 12 == 0 { 12 } else { h % 12 };
    let ampm = if h < 12 { "AM" } else { "PM" };
    format!("{m}/{d}/{:02} {h12}:{min:02} {ampm}", y.rem_euclid(100))
}

#[cfg(test)]
mod tests {
    #[test]
    fn civil_dates() {
        assert_eq!(super::civil(0), (1970, 1, 1, 0, 0));
        // 2013-09-19 15:30 UTC (1.6.4's release week)
        assert_eq!(super::civil(1_379_604_600_000), (2013, 9, 19, 15, 30));
    }
}

//! The date `Calendar.getInstance()` reads in the local time zone (`World.getCalendar()`: bats around Halloween, the pumpkins of
//! Oct 31). Windows asks the dynamic time zone for the zone's rules at that date; elsewhere the clock is UTC (the servers on Linux
//! run in it, and std has no zone database).

/// (month 1..12, day) of the proleptic Gregorian day `days` after 1970-01-01 (Howard Hinnant's `civil_from_days`).
pub(crate) fn civil_month_day(days: i64) -> (i32, i32) {
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    (m as i32, d as i32)
}

/// (year, month, day, hour, minute) of a time given as milliseconds since the epoch, read as a plain clock (no zone).
#[cfg(windows)]
fn civil(ms: i64) -> (i64, u16, u16, u16, u16) {
    let secs = ms.div_euclid(1000);
    let days = secs.div_euclid(86_400);
    let sod = secs.rem_euclid(86_400);
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u16;
    let m = if mp < 10 { mp + 3 } else { mp - 9 } as u16;
    let y = yoe + era * 400 + i64::from(m <= 2);
    (y, m, d, (sod / 3600) as u16, (sod % 3600 / 60) as u16)
}

/// (month, day) of the local calendar at `utc_ms` (milliseconds since the epoch), with the time zone's rules at that date.
#[cfg(windows)]
pub(crate) fn local_month_day(utc_ms: i64) -> (i32, i32) {
    #[repr(C)]
    #[derive(Clone, Copy, Default)]
    struct SystemTime {
        year: u16,
        month: u16,
        day_of_week: u16,
        day: u16,
        hour: u16,
        minute: u16,
        second: u16,
        milliseconds: u16,
    }
    #[repr(C)]
    struct DynamicTimeZoneInformation {
        bias: i32,
        standard_name: [u16; 32],
        standard_date: SystemTime,
        standard_bias: i32,
        daylight_name: [u16; 32],
        daylight_date: SystemTime,
        daylight_bias: i32,
        time_zone_key_name: [u16; 128],
        dynamic_daylight_time_disabled: u8,
    }
    #[link(name = "kernel32")]
    extern "system" {
        fn GetDynamicTimeZoneInformation(info: *mut DynamicTimeZoneInformation) -> u32;
        fn SystemTimeToTzSpecificLocalTimeEx(info: *const DynamicTimeZoneInformation, utc: *const SystemTime, local: *mut SystemTime) -> i32;
    }
    let (y, m, d, h, min) = civil(utc_ms);
    if !(1601..=30_000).contains(&y) {
        return civil_month_day(utc_ms.div_euclid(86_400_000));
    }
    let utc = SystemTime { year: y as u16, month: m, day: d, hour: h, minute: min, ..Default::default() };
    // SAFETY: plain C structs filled by the two kernel32 calls above; `info` is zeroed first (an all-zero value is a valid one)
    let mut info: DynamicTimeZoneInformation = unsafe { std::mem::zeroed() };
    let mut local = SystemTime::default();
    let ok = unsafe {
        GetDynamicTimeZoneInformation(&mut info);
        SystemTimeToTzSpecificLocalTimeEx(&info, &utc, &mut local)
    };
    if ok == 0 {
        return civil_month_day(utc_ms.div_euclid(86_400_000));
    }
    (i32::from(local.month), i32::from(local.day))
}

#[cfg(not(windows))]
pub(crate) fn local_month_day(utc_ms: i64) -> (i32, i32) {
    civil_month_day(utc_ms.div_euclid(86_400_000))
}

/// Today's (month, day): the clock `World::calendar_clock` rereads.
pub(crate) fn today() -> (i32, i32) {
    let ms = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis() as i64).unwrap_or(0);
    local_month_day(ms)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn civil_dates() {
        assert_eq!(civil_month_day(0), (1, 1));
        assert_eq!(civil_month_day(59), (3, 1));
        assert_eq!(civil_month_day(11_016), (2, 29)); // 2000-02-29
        assert_eq!(civil_month_day(20_392), (10, 31)); // 2025-10-31
    }

    #[test]
    fn today_is_a_real_date() {
        let (m, d) = today();
        assert!((1..=12).contains(&m) && (1..=31).contains(&d), "{m}-{d}");
    }
}

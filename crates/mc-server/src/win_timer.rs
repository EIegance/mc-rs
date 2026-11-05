//! The process's Windows timer resolution (`timeBeginPeriod(1)`), shared by the client, the dedicated server and the frame limiter.
//!
//! Windows' default timer tick is 15.6 ms, so a `thread::sleep(1 ms)` (the network threads' polling loops, the mesh and LOD
//! workers' short waits) sleeps about 15.6 ms. Vanilla Minecraft on Java ran with a 1 ms period (HotSpot calls `timeBeginPeriod(1)`
//! for short sleeps), so the port does the same once at startup. Only the timing granularity changes, no game state, so there is no
//! setting: `MC_TIMER_1MS=0` keeps the default tick. Off Windows this does nothing.
//!
//! The period is reference-counted per process by Windows, so guards may nest (the frame limiter's fallback takes its own).

use std::sync::atomic::{AtomicUsize, Ordering};

/// The environment escape: `MC_TIMER_1MS=0` (or `off`, `false`, `no`, any case) keeps the default 15.6 ms tick.
pub const ENV: &str = "MC_TIMER_1MS";

/// Live 1 ms periods (guards that began one and have not dropped yet), for the flight record's context.
static LIVE: AtomicUsize = AtomicUsize::new(0);

/// Whether the value of `MC_TIMER_1MS` (`None` when unset) allows the 1 ms period. Unset or anything but the off words allows it.
pub fn allowed_by_env(value: Option<&str>) -> bool {
    !matches!(value.map(|v| v.trim().to_ascii_lowercase()).as_deref(), Some("0" | "off" | "false" | "no"))
}

/// A 1 ms timer period that lasts while this value lives (Windows; a no-op elsewhere). Dropping it ends the period.
#[must_use = "the 1 ms period ends when this guard is dropped"]
pub struct Period1ms {
    active: bool,
}

impl Period1ms {
    /// Begins the period unless `MC_TIMER_1MS` turns it off. Keep the guard alive for the whole program.
    pub fn from_env() -> Self {
        Self::begin(allowed_by_env(std::env::var(ENV).ok().as_deref()))
    }

    /// Begins the period when `enabled` (Windows only; `active()` is false when disabled or when Windows refused it).
    pub fn begin(enabled: bool) -> Self {
        let active = enabled && platform::begin();
        if active {
            LIVE.fetch_add(1, Ordering::SeqCst);
        }
        Self { active }
    }

    /// Whether this guard holds a 1 ms period.
    pub fn active(&self) -> bool {
        self.active
    }
}

impl Drop for Period1ms {
    fn drop(&mut self) {
        if self.active {
            platform::end();
            LIVE.fetch_sub(1, Ordering::SeqCst);
        }
    }
}

/// The timer resolution as the flight record's context shows it.
pub fn resolution_text() -> &'static str {
    if LIVE.load(Ordering::SeqCst) > 0 {
        "1 ms (timeBeginPeriod)"
    } else if cfg!(windows) {
        "default 15.6 ms (MC_TIMER_1MS=0)"
    } else {
        "system default (not Windows)"
    }
}

#[cfg(windows)]
mod platform {
    #[link(name = "winmm")]
    extern "system" {
        fn timeBeginPeriod(ms: u32) -> u32;
        fn timeEndPeriod(ms: u32) -> u32;
    }

    /// `true` when Windows accepted the 1 ms period (`TIMERR_NOERROR`).
    pub fn begin() -> bool {
        // SAFETY: a plain winmm call; every successful begin is paired with an `end` by the guard's drop.
        unsafe { timeBeginPeriod(1) == 0 }
    }

    pub fn end() {
        // SAFETY: ends one period this module began (the guard calls it once per successful `begin`).
        unsafe {
            timeEndPeriod(1);
        }
    }
}

#[cfg(not(windows))]
mod platform {
    pub fn begin() -> bool {
        false
    }

    pub fn end() {}
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn env_escape_parses() {
        assert!(allowed_by_env(None));
        assert!(allowed_by_env(Some("")));
        assert!(allowed_by_env(Some("1")));
        assert!(allowed_by_env(Some("yes")));
        assert!(!allowed_by_env(Some("0")));
        assert!(!allowed_by_env(Some(" 0 ")));
        assert!(!allowed_by_env(Some("OFF")));
        assert!(!allowed_by_env(Some("False")));
        assert!(!allowed_by_env(Some("no")));
    }

    #[test]
    fn disabled_guard_is_inactive() {
        assert!(!Period1ms::begin(false).active());
    }

    #[cfg(not(windows))]
    #[test]
    fn off_windows_the_period_is_a_no_op() {
        let g = Period1ms::begin(true);
        assert!(!g.active());
        assert_eq!(resolution_text(), "system default (not Windows)");
    }

    /// A 2 ms sleep is short once the 1 ms period is on (the default tick would make it about 15.6 ms). The minimum of a few
    /// sleeps is taken so one late wake-up on a busy machine does not fail the test.
    #[cfg(windows)]
    #[test]
    fn two_ms_sleep_is_short_after_begin() {
        let g = Period1ms::begin(true);
        assert!(g.active());
        assert!(resolution_text().starts_with("1 ms"));
        let best = (0..5)
            .map(|_| {
                let t = std::time::Instant::now();
                std::thread::sleep(std::time::Duration::from_millis(2));
                t.elapsed()
            })
            .min()
            .unwrap();
        assert!(best < std::time::Duration::from_millis(5), "a 2 ms sleep took {best:?}");
    }
}

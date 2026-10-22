//! The smooth frame limiter (client performance track, slice VK-F; **not vanilla**, an extension).
//!
//! Vanilla's `Display.sync` sleeps with `Thread.sleep` (15 ms granularity on Windows unless a timer period is set) and anchors each
//! frame to the end of the last one, so the frame times wobble by several milliseconds around the target. This limiter paces like
//! NVIDIA's / RTSS's: an **absolute deadline** (the next deadline is the last deadline plus the period, so the error of one frame
//! never carries into the next), a **high-resolution waitable timer** for the bulk of the wait and a **spin** for the last
//! [`SPIN_NS`], which gives a flat frame-time line.
//!
//! What it changes: only when a frame starts. The game tick is clock-driven and every frame draws what it would have drawn, so no
//! pixel differs (the GL scenes are unaffected).
//!
//! The arithmetic ([`Pacer`]) is pure (time is a `u64` of nanoseconds), so it is tested with a fake clock; [`SysWaiter`] is the real one.

/// How long the last part of a wait is spun (the timer wakes up this much early). The high-resolution timer's lateness is about
/// 0.1 to 0.3 ms; half a millisecond leaves room for it.
#[cfg_attr(not(windows), allow(dead_code))]
pub const SPIN_NS: u64 = 500_000;
/// The spin margin when only `Sleep` (with `timeBeginPeriod(1)`) is available: it can be a millisecond late.
pub const SPIN_NS_SLEEP: u64 = 1_800_000;

/// Which limiter runs (`frame_limiter` in the graphics options).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// Vanilla's `Display.sync` (anchored to the end of the last frame, `Thread.sleep`).
    Vanilla,
    /// This module.
    Smooth,
}

/// Where the smooth limiter waits (`limiter_point`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Point {
    /// At the start of the frame, before the window's queued input is read (the loop's `about_to_wait`): the input and the
    /// simulation of the frame are as fresh as the frame's start (RTSS "async" / Reflex style). Deadlines are frame *starts*.
    BeforeInput,
    /// Right after the buffer swap, inside the frame. Deadlines are frame *ends*.
    AfterPresent,
    /// Right before the buffer swap, after the frame is drawn (RTSS's and NVIDIA's place; the default): the swaps - the frame times a
    /// frame-time graph shows - land on the grid whatever the frame took to draw, at the price of input that is up to a period older.
    BeforePresent,
}

/// A frame rate limit: a number of frames per second, or none.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FpsLimit {
    Fps(u32),
    Unlimited,
}

/// The accepted range of a number in `fps_limit` (the launcher's slider is 10 to 260 in steps of 10; the file takes any integer in range).
pub const FPS_RANGE: std::ops::RangeInclusive<u32> = 10..=1000;

impl FpsLimit {
    /// `unlimited` (also `off`, `none`, `0`) or an integer in [`FPS_RANGE`].
    pub fn parse(v: &str) -> Option<Self> {
        let v = v.trim().to_ascii_lowercase();
        match v.as_str() {
            "unlimited" | "off" | "none" | "0" => Some(Self::Unlimited),
            _ => v.parse::<u32>().ok().filter(|n| FPS_RANGE.contains(n)).map(Self::Fps),
        }
    }

    /// The frames per second to hold, or none.
    pub fn target(self) -> Option<u32> {
        match self {
            Self::Fps(n) => Some(n),
            Self::Unlimited => None,
        }
    }
}

impl Kind {
    pub fn parse(v: &str) -> Option<Self> {
        match v.trim().to_ascii_lowercase().as_str() {
            "vanilla" => Some(Self::Vanilla),
            "smooth" => Some(Self::Smooth),
            _ => None,
        }
    }
}

impl Point {
    pub fn parse(v: &str) -> Option<Self> {
        match v.trim().to_ascii_lowercase().as_str() {
            "before_input" => Some(Self::BeforeInput),
            "after_present" => Some(Self::AfterPresent),
            "before_present" => Some(Self::BeforePresent),
            _ => None,
        }
    }
}

/// The limit with the vsync rule: with vsync on, a cap at or above the display's refresh rate does nothing (the swap already blocks at the
/// refresh rate, and a second clock beating against it makes judder). `refresh_mhz` is the refresh rate in millihertz when known; when it is
/// not, the cap stays.
pub fn effective_target(target: Option<u32>, vsync: bool, refresh_mhz: Option<u32>) -> Option<u32> {
    let t = target?;
    match (vsync, refresh_mhz) {
        (true, Some(r)) if u64::from(t) * 1000 + 1000 > u64::from(r) => None,
        _ => Some(t),
    }
}

/// The deadline arithmetic, in nanoseconds on any monotonic clock.
#[derive(Clone, Debug, Default)]
pub struct Pacer {
    period: u64,
    /// The deadline of the last frame (when it should have started / ended), or none (no frame yet, or the limit was off).
    deadline: Option<u64>,
}

impl Pacer {
    pub fn new() -> Self {
        Self::default()
    }

    /// The period of one frame at `fps`. The anchor stays: the next deadline is the last deadline plus the new period.
    pub fn set_fps(&mut self, fps: u32) {
        self.period = 1_000_000_000 / u64::from(fps.max(1));
    }

    /// The limit went off (or the loop paused): the next frame sets a new anchor.
    pub fn reset(&mut self) {
        self.deadline = None;
    }

    #[cfg(test)]
    pub fn deadline(&self) -> Option<u64> {
        self.deadline
    }

    /// The deadline of the frame that is being paced at `now`: the last deadline plus the period. A frame that is late by more than one
    /// period resynchronizes to `now` (no wait, never a burst of short frames to catch up); the first frame has no wait either. The
    /// caller waits until the returned time when it is after `now`.
    pub fn next(&mut self, now: u64) -> u64 {
        let target = match self.deadline {
            None => now,
            Some(d) => {
                let t = d + self.period;
                if now > t + self.period {
                    now
                } else {
                    t
                }
            }
        };
        self.deadline = Some(target);
        target
    }
}

/// A clock that can wait (the real one, or a fake in the tests).
pub trait Waiter {
    fn now_ns(&mut self) -> u64;
    /// Returns when `now_ns() >= ns`.
    fn wait_until(&mut self, ns: u64);
}

/// The limiter: a [`Pacer`] on a [`Waiter`].
pub struct Limiter<W: Waiter> {
    pacer: Pacer,
    waiter: W,
}

impl<W: Waiter> Limiter<W> {
    pub fn new(waiter: W) -> Self {
        Self { pacer: Pacer::new(), waiter }
    }

    /// Paces one frame to `fps` (none: no limit, the anchor is dropped). Returns how long it waited, in nanoseconds.
    pub fn pace(&mut self, fps: Option<u32>) -> u64 {
        let Some(fps) = fps else {
            self.pacer.reset();
            return 0;
        };
        self.pacer.set_fps(fps);
        let now = self.waiter.now_ns();
        let target = self.pacer.next(now);
        if target > now {
            self.waiter.wait_until(target);
            target - now
        } else {
            0
        }
    }

    pub fn reset(&mut self) {
        self.pacer.reset();
    }
}

/// Microseconds since the first call (the frame log's absolute time axis).
pub fn micros_since_start() -> u64 {
    use std::sync::OnceLock;
    static START: OnceLock<std::time::Instant> = OnceLock::new();
    START.get_or_init(std::time::Instant::now).elapsed().as_micros() as u64
}

/// The real clock: the timer for the bulk of a wait, a spin for the end.
pub struct SysWaiter {
    start: std::time::Instant,
    #[cfg(windows)]
    sys: win::Timer,
}

impl SysWaiter {
    pub fn new() -> Self {
        Self {
            start: std::time::Instant::now(),
            #[cfg(windows)]
            sys: win::Timer::new(),
        }
    }

    /// A description of the wait method in use (logged once).
    pub fn method(&self) -> &'static str {
        #[cfg(windows)]
        {
            self.sys.method()
        }
        #[cfg(not(windows))]
        {
            "thread::sleep and spin"
        }
    }

    fn spin_margin(&self) -> u64 {
        #[cfg(windows)]
        {
            if self.sys.high_resolution() {
                SPIN_NS
            } else {
                SPIN_NS_SLEEP
            }
        }
        #[cfg(not(windows))]
        {
            SPIN_NS_SLEEP
        }
    }
}

impl Default for SysWaiter {
    fn default() -> Self {
        Self::new()
    }
}

impl Waiter for SysWaiter {
    fn now_ns(&mut self) -> u64 {
        self.start.elapsed().as_nanos() as u64
    }

    fn wait_until(&mut self, ns: u64) {
        let margin = self.spin_margin();
        let now = self.now_ns();
        if ns > now + margin {
            let bulk = ns - now - margin;
            #[cfg(windows)]
            self.sys.sleep(bulk);
            #[cfg(not(windows))]
            std::thread::sleep(std::time::Duration::from_nanos(bulk));
        }
        while self.now_ns() < ns {
            std::hint::spin_loop();
        }
    }
}

#[cfg(windows)]
mod win {
    use std::ffi::c_void;

    #[link(name = "kernel32")]
    extern "system" {
        fn CreateWaitableTimerExW(attrs: *mut c_void, name: *const u16, flags: u32, access: u32) -> *mut c_void;
        fn SetWaitableTimer(h: *mut c_void, due: *const i64, period: i32, completion: *const c_void, arg: *const c_void, resume: i32) -> i32;
        fn WaitForSingleObject(h: *mut c_void, ms: u32) -> u32;
        fn CloseHandle(h: *mut c_void) -> i32;
    }

    #[link(name = "winmm")]
    extern "system" {
        fn timeBeginPeriod(ms: u32) -> u32;
        fn timeEndPeriod(ms: u32) -> u32;
    }

    const CREATE_WAITABLE_TIMER_HIGH_RESOLUTION: u32 = 0x2;
    const TIMER_ALL_ACCESS: u32 = 0x1F_0003;
    const INFINITE: u32 = 0xFFFF_FFFF;

    /// A high-resolution waitable timer, or (Windows before 10 1803, which rejects the flag) `Sleep` with a 1 ms timer period.
    pub struct Timer {
        handle: *mut c_void,
        period_set: bool,
    }

    impl Timer {
        pub fn new() -> Self {
            // SAFETY: plain Win32 calls; the handle is closed in `Drop`.
            let handle = unsafe { CreateWaitableTimerExW(std::ptr::null_mut(), std::ptr::null(), CREATE_WAITABLE_TIMER_HIGH_RESOLUTION, TIMER_ALL_ACCESS) };
            let period_set = handle.is_null() && unsafe { timeBeginPeriod(1) } == 0;
            Self { handle, period_set }
        }

        pub fn high_resolution(&self) -> bool {
            !self.handle.is_null()
        }

        pub fn method(&self) -> &'static str {
            if self.high_resolution() {
                "high-resolution waitable timer and spin"
            } else {
                "Sleep with timeBeginPeriod(1) and spin"
            }
        }

        /// Waits about `ns` (never less, up to the timer's lateness).
        pub fn sleep(&mut self, ns: u64) {
            if self.handle.is_null() {
                std::thread::sleep(std::time::Duration::from_nanos(ns));
                return;
            }
            // (a negative due time is relative, in 100 ns units)
            let due = -((ns / 100).max(1) as i64);
            // SAFETY: the handle is a live timer of this struct.
            unsafe {
                if SetWaitableTimer(self.handle, &due, 0, std::ptr::null(), std::ptr::null(), 0) != 0 {
                    WaitForSingleObject(self.handle, INFINITE);
                } else {
                    std::thread::sleep(std::time::Duration::from_nanos(ns));
                }
            }
        }
    }

    impl Drop for Timer {
        fn drop(&mut self) {
            // SAFETY: closes the handle this struct made, and ends the period it began.
            unsafe {
                if !self.handle.is_null() {
                    CloseHandle(self.handle);
                }
                if self.period_set {
                    timeEndPeriod(1);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const MS: u64 = 1_000_000;

    /// A clock that only moves when the limiter waits (or the test advances it).
    #[derive(Default)]
    struct Fake {
        now: u64,
        waits: Vec<u64>,
    }

    impl Waiter for Fake {
        fn now_ns(&mut self) -> u64 {
            self.now
        }
        fn wait_until(&mut self, ns: u64) {
            assert!(ns > self.now, "waits only forward");
            self.waits.push(ns - self.now);
            self.now = ns;
        }
    }

    fn limiter() -> Limiter<Fake> {
        Limiter::new(Fake::default())
    }

    #[test]
    fn the_first_frame_does_not_wait_and_sets_the_anchor() {
        let mut l = limiter();
        l.waiter.now = 5 * MS;
        assert_eq!(l.pace(Some(100)), 0);
        assert_eq!(l.pacer.deadline(), Some(5 * MS));
    }

    #[test]
    fn frames_are_held_to_the_period_whatever_the_work() {
        let mut l = limiter();
        l.pace(Some(100)); // anchor at 0
        // the frame's work takes 3 ms, then 7 ms, then 1 ms, then 9 ms: every frame ends on a multiple of 10 ms
        for (k, work) in [3, 7, 1, 9].into_iter().enumerate() {
            l.waiter.now += work * MS;
            l.pace(Some(100));
            assert_eq!(l.waiter.now, (k as u64 + 1) * 10 * MS, "frame {k}");
        }
        assert_eq!(l.waiter.waits, vec![7 * MS, 3 * MS, 9 * MS, MS]);
    }

    #[test]
    fn an_error_of_one_frame_does_not_carry_into_the_next() {
        let mut l = limiter();
        l.pace(Some(100));
        // frame 1 is 4 ms late (14 ms of work): no wait; frame 2 works 2 ms and still ends at 20 ms, the average rate holds
        l.waiter.now += 14 * MS;
        assert_eq!(l.pace(Some(100)), 0);
        assert_eq!(l.pacer.deadline(), Some(10 * MS), "the deadline stays on the grid, not at 14 ms");
        l.waiter.now += 2 * MS;
        l.pace(Some(100));
        assert_eq!(l.waiter.now, 20 * MS);
    }

    #[test]
    fn a_frame_late_by_more_than_a_period_resyncs_and_never_bursts() {
        let mut l = limiter();
        l.pace(Some(100));
        l.waiter.now += 35 * MS; // a 35 ms stall: 25 ms past its deadline, more than one period
        assert_eq!(l.pace(Some(100)), 0);
        assert_eq!(l.pacer.deadline(), Some(35 * MS), "resynchronized to now");
        // the frames after it wait a full period each (no run of short frames)
        l.waiter.now += 2 * MS;
        l.pace(Some(100));
        assert_eq!(l.waiter.now, 45 * MS);
        l.waiter.now += 2 * MS;
        l.pace(Some(100));
        assert_eq!(l.waiter.now, 55 * MS);
    }

    #[test]
    fn late_by_exactly_one_period_keeps_the_grid() {
        let mut p = Pacer::new();
        p.set_fps(100);
        assert_eq!(p.next(0), 0);
        // deadline 10 ms, now 20 ms: late by exactly one period, not more
        assert_eq!(p.next(20 * MS), 10 * MS);
        // (deadline 10 ms, next target 20 ms) one nanosecond past a period late and it resyncs
        assert_eq!(p.next(30 * MS + 1), 30 * MS + 1);
    }

    #[test]
    fn a_period_change_keeps_the_anchor() {
        let mut l = limiter();
        l.pace(Some(100));
        l.waiter.now += 4 * MS;
        l.pace(Some(100)); // ends at 10 ms
        // the limit goes to 50 fps: the next frame ends one new period (20 ms) after the last deadline
        l.waiter.now += 4 * MS;
        l.pace(Some(50));
        assert_eq!(l.waiter.now, 30 * MS);
        // and back up to 200 fps (5 ms): the grid continues from 30 ms
        l.waiter.now += MS;
        l.pace(Some(200));
        assert_eq!(l.waiter.now, 35 * MS);
    }

    #[test]
    fn a_period_change_to_a_shorter_one_after_a_long_wait_resyncs_instead_of_bursting() {
        let mut l = limiter();
        l.pace(Some(10)); // 100 ms period
        l.waiter.now += 50 * MS;
        l.pace(Some(10)); // ends at 100 ms
        l.waiter.now += 90 * MS; // 190 ms
        // at 200 fps the target is 105 ms: 85 ms late, far more than the 5 ms period: resync, no wait
        assert_eq!(l.pace(Some(200)), 0);
        assert_eq!(l.pacer.deadline(), Some(190 * MS));
    }

    #[test]
    fn unlimited_drops_the_anchor() {
        let mut l = limiter();
        l.pace(Some(100));
        l.waiter.now += 3 * MS;
        assert_eq!(l.pace(None), 0);
        assert_eq!(l.pacer.deadline(), None);
        // the next limited frame is a first frame again
        l.waiter.now += 500 * MS;
        assert_eq!(l.pace(Some(100)), 0);
        assert_eq!(l.pacer.deadline(), Some(503 * MS));
    }

    #[test]
    fn reset_makes_the_next_frame_a_first_frame() {
        let mut l = limiter();
        l.pace(Some(100));
        l.waiter.now += 4 * MS;
        l.reset();
        // without the anchor there is no wait; with it the frame would wait 6 ms
        assert_eq!(l.pace(Some(100)), 0);
        assert_eq!(l.waiter.now, 4 * MS);
    }

    #[test]
    fn a_long_run_holds_the_exact_average_rate() {
        let mut l = limiter();
        l.pace(Some(144));
        let mut seed = 12345u64;
        for _ in 0..1000 {
            // work between 0 and 6 ms (always under the 6.94 ms period)
            seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
            l.waiter.now += (seed >> 33) % 6 * MS;
            l.pace(Some(144));
        }
        let period = 1_000_000_000 / 144;
        assert_eq!(l.waiter.now, 1000 * period);
    }

    #[test]
    fn fps_limits_parse() {
        assert_eq!(FpsLimit::parse("60"), Some(FpsLimit::Fps(60)));
        assert_eq!(FpsLimit::parse(" 144 "), Some(FpsLimit::Fps(144)));
        assert_eq!(FpsLimit::parse("Unlimited"), Some(FpsLimit::Unlimited));
        assert_eq!(FpsLimit::parse("0"), Some(FpsLimit::Unlimited));
        assert_eq!(FpsLimit::parse("10"), Some(FpsLimit::Fps(10)));
        assert_eq!(FpsLimit::parse("1000"), Some(FpsLimit::Fps(1000)));
        assert_eq!(FpsLimit::parse("9"), None);
        assert_eq!(FpsLimit::parse("1001"), None);
        assert_eq!(FpsLimit::parse("fast"), None);
        assert_eq!(FpsLimit::Fps(75).target(), Some(75));
        assert_eq!(FpsLimit::Unlimited.target(), None);
    }

    #[test]
    fn kinds_and_points_parse() {
        assert_eq!(Kind::parse("Smooth"), Some(Kind::Smooth));
        assert_eq!(Kind::parse("vanilla"), Some(Kind::Vanilla));
        assert_eq!(Kind::parse("rtss"), None);
        assert_eq!(Point::parse("before_input"), Some(Point::BeforeInput));
        assert_eq!(Point::parse("AFTER_PRESENT"), Some(Point::AfterPresent));
        assert_eq!(Point::parse("before_present"), Some(Point::BeforePresent));
        assert_eq!(Point::parse("middle"), None);
    }

    #[test]
    fn the_vsync_rule_caps_only_below_the_refresh_rate() {
        let hz = |n: u32| Some(n * 1000);
        // vsync off: the cap always applies
        assert_eq!(effective_target(Some(300), false, hz(60)), Some(300));
        // vsync on: below the refresh rate it applies, at or above it does not
        assert_eq!(effective_target(Some(120), true, hz(144)), Some(120));
        assert_eq!(effective_target(Some(144), true, hz(144)), None);
        assert_eq!(effective_target(Some(60), true, Some(59_940)), None, "60 on a 59.94 Hz display is the refresh rate");
        assert_eq!(effective_target(Some(59), true, hz(60)), Some(59));
        assert_eq!(effective_target(Some(200), true, hz(60)), None);
        // unknown refresh rate: the cap stays; no cap stays none
        assert_eq!(effective_target(Some(200), true, None), Some(200));
        assert_eq!(effective_target(None, true, hz(60)), None);
    }

    #[test]
    fn the_real_clock_waits_for_the_deadline_and_not_much_longer() {
        let mut w = SysWaiter::new();
        let t0 = w.now_ns();
        w.wait_until(t0 + 20 * MS);
        let waited = w.now_ns() - t0;
        assert!(waited >= 20 * MS, "waited {waited} ns");
        // the upper bound only catches a wait that never ends: the verify VM runs many test processes at once and can be late by tens of ms
        assert!(waited < 500 * MS, "waited {waited} ns");
        // a deadline in the past returns at once
        let t = w.now_ns();
        w.wait_until(t.saturating_sub(MS));
        assert!(w.now_ns() - t < 5 * MS);
        eprintln!("[frame_limiter test] wait method: {}", w.method());
    }
}

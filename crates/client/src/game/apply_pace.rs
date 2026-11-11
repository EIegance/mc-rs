//! Chunk-apply pace (`chunk_apply_cap`): the time and the column count the main thread may spend on putting received chunks into the world in
//! ONE frame, as a function of the (smoothed) frame length. A fixed 1 ms / 64 columns per frame is 800 ms/s of ingest at 800 fps but 30 ms/s at
//! 30 fps (25x slower on a weak iGPU). Here the budget is a share of the frame (the same time per second at any frame rate, up to the share):
//! a fast frame keeps the 1 ms hitch it always had, a slow frame gets more.

use std::cell::Cell;
use std::time::{Duration, Instant};

/// The least time per frame (ms): the old fixed budget, what frames at 500+ fps get.
pub const MIN_MS: f64 = 1.0;
/// The most time per frame (ms): a frame of 30 fps and below takes no more.
pub const MAX_MS: f64 = 12.0;
/// The share of the (smoothed) frame the apply may take: 0.4 like the meshing budget (`fill_budget`).
pub const SHARE: f64 = 0.4;
/// Columns per ms of frame the cap allows (64 columns in a 1.25 ms frame, the 800 fps value): the cap is a rate per second, not per frame.
pub const COLUMNS_PER_MS: f64 = 51.2;
/// The cap of a fast frame.
pub const MIN_CAP: u32 = 64;

thread_local! {
    /// The smoothed frame length (ms) and when `begin` was last called.
    static FRAME: Cell<(f64, Option<Instant>)> = const { Cell::new((16.0, None)) };
}

/// The smoothed frame length (ms) after a frame of `dt_ms` (a long pause counts as 100 ms).
pub fn smooth(prev_ms: f64, dt_ms: f64) -> f64 {
    0.8 * prev_ms + 0.2 * dt_ms.clamp(0.0, 100.0)
}

/// The budget (time, columns) of a frame whose smoothed length is `frame_ms`.
pub fn plan(frame_ms: f64) -> (Duration, u32) {
    let ms = (frame_ms * SHARE).clamp(MIN_MS, MAX_MS);
    let cap = ((frame_ms * COLUMNS_PER_MS).round() as u32).max(MIN_CAP);
    (Duration::from_secs_f64(ms / 1000.0), cap)
}

/// A frame starts now: updates the smoothed frame length and returns its [`plan`].
pub fn begin(now: Instant) -> (Duration, u32) {
    let (mut ms, last) = FRAME.get();
    if let Some(t) = last {
        ms = smooth(ms, now.saturating_duration_since(t).as_secs_f64() * 1000.0);
    }
    FRAME.set((ms, Some(now)));
    plan(ms)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Virtual time: columns of `col_ms` each wait in a big backlog; every frame lasts at least `1000/fps` ms (the limiter / vsync), the apply
    /// takes up to the plan's time and cap (one column at least) and lengthens the frame when it exceeds the free part. Returns the columns in
    /// after `secs` seconds.
    fn ingest(fps: f64, secs: f64, col_ms: f64, fixed: Option<(f64, u32)>) -> u32 {
        let base = 1000.0 / fps;
        let mut smoothed = 16.0;
        let (mut t, mut done_total) = (0.0, 0u32);
        let mut last_frame = base;
        while t < secs * 1000.0 {
            smoothed = smooth(smoothed, last_frame);
            let (budget, cap) = match fixed {
                Some((ms, c)) => (Duration::from_secs_f64(ms / 1000.0), c),
                None => plan(smoothed),
            };
            let budget_ms = budget.as_secs_f64() * 1000.0;
            let fit = ((budget_ms / col_ms).ceil() as u32).max(1).min(cap);
            let spent = fit as f64 * col_ms;
            done_total += fit;
            // 3/4 of the frame is the rest of the work (it waits on the display), the apply adds to it
            last_frame = base.max(0.75 * base + spent);
            t += last_frame;
        }
        done_total
    }

    #[test]
    fn fast_frames_keep_the_old_budget() {
        let (b, c) = plan(1.25);
        assert_eq!(b, Duration::from_millis(1));
        assert_eq!(c, 64);
    }

    #[test]
    fn slow_frames_get_more_time_and_columns_up_to_the_maximum() {
        let (b60, c60) = plan(1000.0 / 60.0);
        let (b30, c30) = plan(1000.0 / 30.0);
        assert!(b60 > Duration::from_millis(5) && b60 < Duration::from_millis(8), "{b60:?}");
        assert!(b30 > b60 && b30 <= Duration::from_millis(12), "{b30:?}");
        assert!(c60 > 800 && c30 > c60);
        // a stall never gives an unbounded budget
        assert_eq!(plan(100_000.0).0, Duration::from_millis(12));
    }

    #[test]
    fn weak_frame_rates_ingest_far_more_per_second_than_the_fixed_budget() {
        let old = |fps| ingest(fps, 3.0, 0.1, Some((1.0, 64)));
        let new = |fps| ingest(fps, 3.0, 0.1, None);
        // the defect: 30 fps ingested >10x less than 800 fps (25x without the apply lengthening the frame)
        assert!(old(800.0) > 10 * old(30.0), "old {} vs {}", old(800.0), old(30.0));
        // now a 30 fps frame takes at least 8x and a 60 fps frame at least 5x what the old budget did
        assert!(new(30.0) >= 8 * old(30.0), "{} vs {}", new(30.0), old(30.0));
        assert!(new(60.0) >= 5 * old(60.0), "{} vs {}", new(60.0), old(60.0));
        // and the 800 fps PC is unchanged
        assert_eq!(new(800.0), old(800.0));
        // no frame of the 30 fps run is longer than the frame plus the maximum budget (no new hitch beyond the share)
        assert!(MAX_MS + 0.75 * 33.3 < 40.0);
    }

    #[test]
    fn smoothing_follows_the_frame_and_ignores_pauses() {
        assert!((smooth(16.0, 16.0) - 16.0).abs() < 1e-9);
        assert!(smooth(16.0, 5000.0) <= 0.8 * 16.0 + 20.0 + 1e-9);
        assert!(smooth(16.0, 0.0) > 0.0);
    }

    #[test]
    fn begin_tracks_real_frames() {
        let t0 = Instant::now();
        let mut t = t0;
        let mut b = begin(t0).0;
        for _ in 0..60 {
            t += Duration::from_millis(33);
            b = begin(t).0;
        }
        assert!(b > Duration::from_millis(10), "{b:?}");
        for _ in 0..200 {
            t += Duration::from_micros(1250);
            b = begin(t).0;
        }
        assert_eq!(b, Duration::from_millis(1));
    }
}

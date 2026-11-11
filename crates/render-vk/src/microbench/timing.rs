//! The pure half of the micro-bench (no GPU): how many repeats a test gets, the minimum of the timed runs, which clock a submit was timed by, and the
//! list of tests with its hard cap. The GPU half is `passes.rs`.

use std::time::Duration;

/// Which clock timed a submit.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Clock {
    /// Two GPU timestamps around the work.
    Timestamp,
    /// The wall time around submit and wait (overestimates by the submit latency).
    Fence,
}

/// How a test's repeat count is chosen (plan 2.2: a timed submit takes 2-8 ms and never more than 20).
#[derive(Clone, Copy, Debug)]
pub struct Sizing {
    /// The time a timed submit aims at.
    pub target_ms: f64,
    /// A submit is never planned to take more than this.
    pub ceiling_ms: f64,
    /// A calibration run shorter than this is too much overhead to extrapolate from: grow and measure again.
    pub trusted_ms: f64,
}

impl Sizing {
    pub const DEFAULT: Sizing = Sizing { target_ms: 5.0, ceiling_ms: 20.0, trusted_ms: 1.0 };
}

/// The most runs a warm-up takes.
const MAX_WARM_RUNS: usize = 12;

/// The most the repeat count grows in one step (an unreliable short measurement must not launch a 20 ms-sized job on a 1000x misjudgement).
const MAX_GROWTH: f64 = 32.0;

/// The repeat count that makes a run take about `target_ms`, from a run of `n` repeats that took `ms`: clamped to `1..=max_n`, to the ceiling, and to
/// `MAX_GROWTH` times `n`.
pub fn size_for(n: u32, ms: f64, s: &Sizing, max_n: u32) -> u32 {
    let n = n.max(1);
    let per = if ms.is_finite() && ms > 0.0 { ms / f64::from(n) } else { 0.0 };
    let want = if per > 0.0 { (s.target_ms / per).floor() } else { f64::from(n) * MAX_GROWTH };
    // (never planned past the ceiling, whatever the target says)
    let ceiling = if per > 0.0 { (s.ceiling_ms / per).floor() } else { f64::INFINITY };
    let grown = want.min(ceiling).min(f64::from(n) * MAX_GROWTH).max(1.0);
    (grown as u64).min(u64::from(max_n.max(1))) as u32
}

/// Finds the repeat count of a test: runs `run(n)` (milliseconds) from `n0`, up to three rounds, until a run is long enough to trust.
pub fn pick_n(run: &mut dyn FnMut(u32) -> Result<f64, String>, n0: u32, s: &Sizing, max_n: u32) -> Result<u32, String> {
    let mut n = n0.clamp(1, max_n.max(1));
    for round in 0..3 {
        let ms = run(n)?;
        let next = size_for(n, ms, s, max_n);
        if ms >= s.trusted_ms || next == n || round == 2 {
            return Ok(next);
        }
        n = next;
    }
    Ok(n)
}

/// The warm-up (the clocks ramp up from idle; a GPU measured at its idle clock reads 2-3x too slow): runs of the test until they add up to `warm_ms`
/// (at least one, at most `MAX_WARM_RUNS`), then `runs` timed ones: the smallest of them (the peak the GPU reaches when it is busy; noise only makes a
/// run slower).
pub fn min_of_runs(run: &mut dyn FnMut(u32) -> Result<f64, String>, n: u32, runs: usize, warm_ms: f64) -> Result<f64, String> {
    let mut warmed = 0.0;
    for _ in 0..MAX_WARM_RUNS {
        warmed += run(n)?;
        if warmed >= warm_ms {
            break;
        }
    }
    let mut best = f64::INFINITY;
    for _ in 0..runs.max(1) {
        best = best.min(run(n)?);
    }
    Ok(best)
}

/// The milliseconds of a submit and the clock that gave them: `stamps` (start, end) are the two GPU timestamps and `period_ns` the device's tick length;
/// without usable stamps (none, equal, going backwards or a zero period) the wall time is taken.
pub fn ms_from(stamps: Option<(u64, u64)>, valid_bits: u32, period_ns: f32, wall: Duration) -> (f64, Clock) {
    if let Some((a, b)) = stamps {
        let mask = if (1..64).contains(&valid_bits) { (1u64 << valid_bits) - 1 } else { u64::MAX };
        let (a, b) = (a & mask, b & mask);
        // (a counter with fewer than 64 bits wraps)
        let ticks = if b >= a { b - a } else if valid_bits < 64 { (mask - a).wrapping_add(b).wrapping_add(1) } else { 0 };
        if ticks > 0 && period_ns > 0.0 && valid_bits > 0 {
            return (ticks as f64 * f64::from(period_ns) / 1e6, Clock::Timestamp);
        }
    }
    (wall.as_secs_f64() * 1000.0, Clock::Fence)
}

/// What a list of tests came to.
#[derive(Debug, Default, PartialEq)]
pub struct Outcome {
    /// `(id, value)` of every test that finished.
    pub values: Vec<(&'static str, f32)>,
    /// Tests the device cannot run (no anisotropy): not an error, not retried.
    pub unsupported: Vec<&'static str>,
    /// Tests the cap or an error kept from running: they run at the next start.
    pub missing: Vec<&'static str>,
    /// The error that ended the list early.
    pub failed: Option<String>,
}

/// Runs `tests` in order with `measure` (its `Ok(None)` is "not supported here"). Before each test `elapsed` is looked at: past `cap` the rest are
/// missing. An error ends the list and the rest are missing.
pub fn run_list(tests: &[&'static str], elapsed: &mut dyn FnMut() -> Duration, cap: Duration, measure: &mut dyn FnMut(&'static str) -> Result<Option<f32>, String>) -> Outcome {
    let mut out = Outcome::default();
    for (i, &id) in tests.iter().enumerate() {
        if out.failed.is_some() || elapsed() >= cap {
            out.missing.extend(&tests[i..]);
            break;
        }
        match measure(id) {
            Ok(Some(v)) if v.is_finite() && v > 0.0 => out.values.push((id, v)),
            Ok(Some(_)) => out.missing.push(id),
            Ok(None) => out.unsupported.push(id),
            Err(e) => {
                out.failed = Some(e);
                out.missing.push(id);
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    const S: Sizing = Sizing::DEFAULT;

    #[test]
    fn the_count_aims_at_the_target_and_stays_under_the_ceiling() {
        // 4 repeats took 2 ms: 0.5 ms each, 5 ms is 10 repeats
        assert_eq!(size_for(4, 2.0, &S, 4096), 10);
        // a fast device: 8 repeats took 0.01 ms: growth is limited to 32x per step
        assert_eq!(size_for(8, 0.01, &S, 4096), 256);
        // clamped to the test's maximum
        assert_eq!(size_for(8, 0.01, &S, 100), 100);
        // a slow device: one repeat takes 30 ms already, the count is 1 (and the first run was the only long one)
        assert_eq!(size_for(1, 30.0, &S, 4096), 1);
        // the ceiling beats a target that is set above it
        let loose = Sizing { target_ms: 50.0, ceiling_ms: 20.0, trusted_ms: 1.0 };
        assert_eq!(size_for(4, 2.0, &loose, 4096), 40);
        // no usable time (a clock that reads 0): grow, but boundedly
        assert_eq!(size_for(4, 0.0, &S, 4096), 128);
        assert_eq!(size_for(4, f64::NAN, &S, 4096), 128);
        assert_eq!(size_for(0, 1.0, &S, 4096), 5);
        // whatever the inputs, 1..=max_n and the planned time within the ceiling
        for n in [1u32, 3, 64, 1000] {
            for ms in [0.001, 0.2, 1.0, 7.0, 19.0, 400.0] {
                let r = size_for(n, ms, &S, 5000);
                assert!((1..=5000).contains(&r), "{n} {ms}: {r}");
                assert!(r == 1 || f64::from(r) * ms / f64::from(n) <= S.ceiling_ms + 1e-9, "{n} {ms}: {r}");
            }
        }
    }

    #[test]
    fn calibration_grows_a_too_short_run_and_stops_on_a_trusted_one() {
        // 0.2 ms of overhead + 0.05 ms per repeat
        let mut calls = Vec::new();
        let mut run = |n: u32| {
            calls.push(n);
            Ok(0.2 + 0.05 * f64::from(n))
        };
        let n = pick_n(&mut run, 2, &S, 4096).unwrap();
        // the final count makes a run of about 5 ms (overhead included)
        let ms = 0.2 + 0.05 * f64::from(n);
        assert!((3.0..=8.0).contains(&ms), "n {n} -> {ms} ms (calls {calls:?})");
        assert!(calls.len() <= 3);
        // a run that is long enough at once: one measurement
        let mut once = 0;
        let mut long = |_n: u32| {
            once += 1;
            Ok(2.0)
        };
        assert_eq!(pick_n(&mut long, 4, &S, 4096).unwrap(), 10);
        assert_eq!(once, 1);
        // an error passes through
        let mut bad = |_n: u32| Err("boom".to_string());
        assert_eq!(pick_n(&mut bad, 4, &S, 4096), Err("boom".to_string()));
    }

    #[test]
    fn the_result_is_the_minimum_of_the_timed_runs_after_a_warm_up() {
        let times = [9.0, 4.0, 3.0, 5.0];
        let mut i = 0;
        let mut run = |_n: u32| {
            i += 1;
            Ok(times[i - 1])
        };
        // the first (9.0) is the warm-up and does not count; of 4.0, 3.0, 5.0 the smallest is taken
        assert_eq!(min_of_runs(&mut run, 10, 3, 0.0), Ok(3.0));
        assert_eq!(i, 4);
        // the warm-up may be the smallest: it is still not used
        let times2 = [1.0, 6.0, 7.0, 8.0];
        let mut j = 0;
        let mut run2 = |_n: u32| {
            j += 1;
            Ok(times2[j - 1])
        };
        assert_eq!(min_of_runs(&mut run2, 10, 3, 0.0), Ok(6.0));
        // a longer warm-up: runs go on until they add up to 20 ms (9 + 8 + 7), then the two timed ones count
        let times3 = [9.0, 8.0, 7.0, 4.0, 3.0];
        let mut k = 0;
        let mut run3 = |_n: u32| {
            k += 1;
            Ok(times3[k - 1])
        };
        assert_eq!(min_of_runs(&mut run3, 10, 2, 20.0), Ok(3.0));
        assert_eq!(k, 5);
        // a warm-up that never adds up stops at the limit
        let mut count = 0;
        let mut tiny = |_n: u32| {
            count += 1;
            Ok(0.01)
        };
        assert_eq!(min_of_runs(&mut tiny, 10, 3, 1000.0), Ok(0.01));
        assert_eq!(count, MAX_WARM_RUNS + 3);
    }

    #[test]
    fn the_timestamps_are_used_when_they_make_sense_and_the_wall_clock_when_they_do_not() {
        let wall = Duration::from_micros(2500);
        // 1000 ticks of 1 ns = 0.001 ms
        assert_eq!(ms_from(Some((100, 1100)), 64, 1.0, wall), (0.001, Clock::Timestamp));
        // 52 ns per tick (a typical Intel) over 96 000 ticks
        let (ms, c) = ms_from(Some((0, 96_000)), 36, 52.0, wall);
        assert_eq!(c, Clock::Timestamp);
        assert!((ms - 4.992).abs() < 1e-9);
        // a 36-bit counter that wrapped between the two stamps
        let top = (1u64 << 36) - 500;
        let (ms, c) = ms_from(Some((top, 500)), 36, 1000.0, wall);
        assert_eq!(c, Clock::Timestamp);
        assert!((ms - 1.0).abs() < 1e-9, "{ms}");
        // the fake clock path: no stamps, no valid bits, equal stamps, a zero period
        for (st, bits, period) in [(None, 64, 1.0), (Some((5, 9)), 0, 1.0), (Some((9, 9)), 64, 1.0), (Some((5, 9)), 64, 0.0)] {
            assert_eq!(ms_from(st, bits, period, wall), (2.5, Clock::Fence), "{st:?} {bits} {period}");
        }
    }

    #[test]
    fn the_cap_marks_the_rest_missing_and_an_error_ends_the_list() {
        let tests: &[&'static str] = &["fill", "blend", "tex", "aniso", "alu", "bw"];
        // a clock that advances 700 ms per look: the cap of 2 s is reached before the fourth test
        let mut now = 0u64;
        let mut clock = || {
            let d = Duration::from_millis(now);
            now += 700;
            d
        };
        let mut seen = Vec::new();
        let mut measure = |id: &'static str| {
            seen.push(id);
            Ok(Some(1.0))
        };
        let out = run_list(tests, &mut clock, Duration::from_secs(2), &mut measure);
        assert_eq!(out.values.iter().map(|(i, _)| *i).collect::<Vec<_>>(), ["fill", "blend", "tex"]);
        assert_eq!(out.missing, ["aniso", "alu", "bw"]);
        assert!(out.failed.is_none());
        assert_eq!(seen, ["fill", "blend", "tex"]);
        // an error in the middle: later tests are not run
        let mut zero = || Duration::ZERO;
        let mut ran = Vec::new();
        let mut m = |id: &'static str| {
            ran.push(id);
            if id == "tex" {
                Err("timeout".to_string())
            } else {
                Ok(Some(2.0))
            }
        };
        let out = run_list(tests, &mut zero, Duration::from_secs(2), &mut m);
        assert_eq!(out.failed.as_deref(), Some("timeout"));
        assert_eq!(out.values.len(), 2);
        assert_eq!(out.missing, ["tex", "aniso", "alu", "bw"]);
        assert_eq!(ran, ["fill", "blend", "tex"]);
        // unsupported is neither a value nor an error; a zero or NaN value is "missing"
        let mut m2 = |id: &'static str| Ok(if id == "aniso" { None } else if id == "bw" { Some(f32::NAN) } else { Some(3.0) });
        let out = run_list(tests, &mut zero, Duration::from_secs(2), &mut m2);
        assert_eq!(out.unsupported, ["aniso"]);
        assert_eq!(out.missing, ["bw"]);
        assert_eq!(out.values.len(), 4);
        assert!(out.failed.is_none());
    }
}

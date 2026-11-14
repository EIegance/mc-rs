//! `MC_TICKSTAT=SECONDS` for `mc_serve`: every SECONDS the mean / p95 / max milliseconds of a tick's work (without the sleep
//! that keeps 20 ticks a second), the player count and the memory of the process; "final" with the whole run when the server
//! stops. A playtest aid (PT1); nothing else about the server changes.

use std::time::{Duration, Instant};

pub struct TickStat {
    every: Duration,
    since: Instant,
    window: Vec<f32>,
    all: Vec<f32>,
    players: usize,
}

/// Mean, 95th percentile and maximum of `v` (sorted in place); None when empty.
pub fn summarize(v: &mut [f32]) -> Option<(f32, f32, f32)> {
    if v.is_empty() {
        return None;
    }
    v.sort_by(|a, b| a.total_cmp(b));
    let mean = v.iter().sum::<f32>() / v.len() as f32;
    Some((mean, v[(v.len() * 95 / 100).min(v.len() - 1)], v[v.len() - 1]))
}

impl TickStat {
    /// None unless `MC_TICKSTAT` holds a positive number of seconds.
    pub fn from_env() -> Option<TickStat> {
        let secs: f64 = std::env::var("MC_TICKSTAT").ok()?.parse().ok().filter(|s: &f64| *s > 0.0)?;
        Some(TickStat { every: Duration::from_secs_f64(secs), since: Instant::now(), window: Vec::new(), all: Vec::new(), players: 0 })
    }

    pub fn record(&mut self, work: Duration, players: usize, tick: i32) {
        let ms = work.as_secs_f32() * 1000.0;
        if ms >= 500.0 {
            // (a tick that long is felt by every player: the tick number says whether it was the 900-tick save)
            crate::slog!("[tickstat] slow tick {tick}: {ms:.0} ms (tick % 900 = {})", tick % 900);
        }
        self.window.push(ms);
        self.all.push(ms);
        self.players = players;
        if self.since.elapsed() >= self.every {
            self.report("tickstat");
        }
    }

    /// Prints the window (or, for "final", the whole run).
    pub fn report(&mut self, label: &str) {
        let v = if label == "final" { &mut self.all } else { &mut self.window };
        let text = match summarize(v) {
            Some((mean, p95, max)) => {
                // (`summarize` sorted `v`)
                let p99 = v[(v.len() * 99 / 100).min(v.len() - 1)];
                format!("{} ticks, mean {mean:.2} ms, p95 {p95:.2} ms, p99 {p99:.2} ms, max {max:.2} ms", v.len())
            }
            None => "no ticks".to_string(),
        };
        crate::slog!("[{label}] {text}; {} players; memory {}", self.players, memory_text());
        self.window.clear();
        self.since = Instant::now();
    }
}

/// The resident memory of this process (`/proc/self/status` on Linux; other systems say so).
fn memory_text() -> String {
    match std::fs::read_to_string("/proc/self/status") {
        Ok(t) => t.lines().find(|l| l.starts_with("VmRSS:")).map(|l| l[6..].trim().to_string()).unwrap_or_else(|| "unknown".into()),
        Err(_) => "not measured on this system".into(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mean_p95_and_max() {
        let mut v: Vec<f32> = (1..=100).map(|n| n as f32).collect();
        let (mean, p95, max) = summarize(&mut v).unwrap();
        assert_eq!((mean, p95, max), (50.5, 96.0, 100.0));
        assert!(summarize(&mut []).is_none());
    }
}

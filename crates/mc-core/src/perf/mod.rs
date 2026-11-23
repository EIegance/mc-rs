//! The performance layer (cargo feature `perf-layer`, PERF.md round 2): pure work done ahead of need on worker
//! threads, committed by the faithful core on the tick thread at the vanilla moment and in vanilla order. Nothing here
//! draws a game `Random`, assigns an id, touches an identity hash or changes the world; a result is used only where
//! it equals what the core would have computed inline.
//!
//! Runtime switches (read once, when a world first asks):
//! - `MC_PERF_LAYER=0` turns the layer off (it is on when the feature is built in);
//! - `MC_PERF_WORKERS=N` sets the worker count per pool (default: half the logical CPUs, 1 to 8);
//! - `MC_PERF_JITTER=SEED` makes every worker sleep a random 0-2 ms around each job (determinism stress tests).

pub mod deep;
pub mod pool;
pub mod region_io;
pub mod terrain;

/// The layer's settings.
#[derive(Clone, Copy, Debug)]
pub struct PerfConfig {
    pub enabled: bool,
    pub workers: usize,
    pub jitter: Option<u64>,
}

impl PerfConfig {
    /// From the environment (see the module docs).
    pub fn from_env() -> Self {
        let enabled = std::env::var("MC_PERF_LAYER").map_or(true, |v| v != "0");
        let default_workers = std::thread::available_parallelism().map_or(2, |n| n.get() / 2).clamp(1, 8);
        let workers = std::env::var("MC_PERF_WORKERS").ok().and_then(|v| v.parse().ok()).unwrap_or(default_workers).max(1);
        let jitter = std::env::var("MC_PERF_JITTER").ok().and_then(|v| v.parse().ok());
        Self { enabled, workers, jitter }
    }
}

static CONFIG: std::sync::OnceLock<PerfConfig> = std::sync::OnceLock::new();

/// The process's settings (environment read once).
pub fn config() -> PerfConfig {
    *CONFIG.get_or_init(PerfConfig::from_env)
}

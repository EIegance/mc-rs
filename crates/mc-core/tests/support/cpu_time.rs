//! The cost clock of the timing tests: this thread's CPU time (`mc_core::gen_timing::thread_cpu_ns`, Linux), so that a ratio of two
//! costs does not move with the other jobs on a loaded machine (a thread's CPU time counts only while it runs). Elsewhere the wall
//! clock. Use the differences only.
#![allow(dead_code)]

use std::sync::OnceLock;
use std::time::Instant;

/// The calling thread's CPU time in ns (or the wall clock where that is not available).
pub fn cpu_ns() -> f64 {
    match mc_core::gen_timing::thread_cpu_ns() {
        Some(ns) => ns as f64,
        None => {
            static EPOCH: OnceLock<Instant> = OnceLock::new();
            EPOCH.get_or_init(Instant::now).elapsed().as_nanos() as f64
        }
    }
}

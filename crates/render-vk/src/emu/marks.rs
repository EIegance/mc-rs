//! `MC_GPU_PASS=1` (perf harness, `docs/research/SODIUM_GAPS.md`): GPU timestamps at named points of the frame (the client's frame-log
//! laps), read back a few frames later. [`take`] gives the `(name, µs)` segments of the frames that finished since the last call: a segment
//! is the GPU time from the previous mark to this one (the first mark of a frame starts it). Profiling only: a mark goes through
//! [`Emu::native_pass`], so it flushes the emulator's pending batches first (a little CPU, and batches may split at the mark); nothing is
//! drawn differently.

use ash::vk;
use std::sync::{Arc, Mutex, OnceLock};

use crate::device::Device;

const RING: usize = 8;
const MAX: usize = 48;

struct Marks {
    device: Arc<Device>,
    pool: vk::QueryPool,
    period_ns: f64,
    names: [[&'static str; MAX]; RING],
    n: [usize; RING],
    serial: [u64; RING],
}

static MARKS: Mutex<Option<Marks>> = Mutex::new(None);
static DONE: Mutex<Vec<(&'static str, u64)>> = Mutex::new(Vec::new());

/// Whether `MC_GPU_PASS` is set (read once).
pub fn enabled() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| std::env::var_os("MC_GPU_PASS").is_some_and(|v| !v.is_empty() && v != "0"))
}

impl Marks {
    fn new(device: Arc<Device>) -> Option<Marks> {
        let info = vk::QueryPoolCreateInfo::default().query_type(vk::QueryType::TIMESTAMP).query_count((RING * MAX) as u32);
        let pool = unsafe { device.raw().create_query_pool(&info, None) }.ok()?;
        let period_ns = f64::from(device.timestamp_period_ns());
        Some(Marks { device, pool, period_ns, names: [[""; MAX]; RING], n: [0; RING], serial: [0; RING] })
    }

    /// Reads the finished frame in `slot` (if every timestamp is there) into [`DONE`].
    fn collect(&mut self, slot: usize) {
        let n = self.n[slot];
        self.n[slot] = 0;
        if n < 2 {
            return;
        }
        let mut ts = vec![0u64; n];
        let ok = unsafe {
            self.device.raw().get_query_pool_results(self.pool, (slot * MAX) as u32, &mut ts, vk::QueryResultFlags::TYPE_64)
        };
        if ok.is_err() {
            return;
        }
        let mut done = DONE.lock().unwrap_or_else(|e| e.into_inner());
        for k in 1..n {
            let us = (ts[k].saturating_sub(ts[k - 1]) as f64 * self.period_ns / 1000.0) as u64;
            done.push((self.names[slot][k], us));
        }
    }
}

/// Writes a timestamp named `name` at this point of the current frame (nothing without `MC_GPU_PASS`, an emulator, or a frame).
pub fn mark(name: &'static str) {
    if !enabled() {
        return;
    }
    // (queued at this point of the GL stream when the emulator runs on a worker: no sync point)
    super::in_stream(move |inner| mark_on(inner, name));
}

fn mark_on(inner: &mut super::Inner, name: &'static str) {
    let Some(device) = inner.gpu.as_ref().map(|g| g.device.clone()) else { return };
    inner.native_pass(|nf| {
        let mut g = MARKS.lock().unwrap_or_else(|e| e.into_inner());
        if g.is_none() {
            *g = Marks::new(device.clone());
        }
        let Some(m) = g.as_mut() else { return };
        let slot = (nf.serial as usize) % RING;
        let raw = device.raw();
        if m.serial[slot] != nf.serial {
            // a new frame in this slot (the one before it, RING frames ago, has long finished)
            m.collect(slot);
            unsafe { raw.cmd_reset_query_pool(nf.upload_cmd, m.pool, (slot * MAX) as u32, MAX as u32) };
            m.serial[slot] = nf.serial;
        }
        let k = m.n[slot];
        if k < MAX {
            unsafe { raw.cmd_write_timestamp(nf.cmd, vk::PipelineStageFlags::BOTTOM_OF_PIPE, m.pool, (slot * MAX + k) as u32) };
            m.names[slot][k] = name;
            m.n[slot] = k + 1;
        }
    });
}

/// The segments of the frames read back since the last call.
pub fn take() -> Vec<(&'static str, u64)> {
    std::mem::take(&mut *DONE.lock().unwrap_or_else(|e| e.into_inner()))
}

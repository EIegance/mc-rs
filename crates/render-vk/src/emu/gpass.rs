//! GP-0 (`docs/extensions/perf/GPU-PLAN.md`): the GPU time of each pass of the frame (terrain, distant terrain, water, entity batches, particles), always
//! available to the flight recorder, without the extra flushes `MC_GPU_PASS` causes.
//!
//! Every pass listed here is recorded at a point where the emulator flushes its pending batches anyway (a native pass: [`super::Inner::native_pass`]) or
//! is itself a recorded batch (the entity flush), so a pair of timestamps round it adds two commands and nothing else: no flush, no changed batch, no
//! picture change. A pair is `(begin, end)` written at the bottom of the pipe on the frame's command buffer; the pass's time is `end - begin`, summed over
//! the frame's passes of that kind. The numbers of a frame come back a few frames later ([`take`]: microseconds per [`Pass`] since the last call).
//!
//! IGPU-3: on integrated GPUs every stamp is a command-streamer stall (Intel's PIPE_CONTROL), and a crowd writes hundreds a frame; there the client asks for
//! one frame in [`set_sample_every`] (16): the other frames write no stamp at all, and [`take`] keeps returning the last sampled frame's times, so the
//! flight recorder's `g_*` columns stay a smooth estimate. Gate runs (`MC_GPU_TIMER`) and every other device keep all frames.
//!
//! Off unless [`set_enabled`] was called (the client does it when it keeps GPU timestamps: the flight recorder or `MC_GPU_TIMER`).

use ash::vk;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Mutex;

use crate::device::Device;

/// The passes that have a time.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(usize)]
pub enum Pass {
    /// The native terrain of the opaque and cut-out layer.
    Terrain,
    /// The distant terrain (both its draws).
    Lod,
    /// The native terrain of the translucent layer (the water, both of fancy graphics' passes).
    Water,
    /// The entity part batches.
    Entities,
    /// The particle pass.
    Particles,
    /// E2's pose pass (the part matrices of the entity records, a compute dispatch at the start of the frame).
    Pose,
    /// P-1: the terrain's transfer block of the frame (arena growth copies, section uploads, atlas and table copies, with the barriers round them).
    Xfer,
}

/// The number of [`Pass`]es.
pub const PASSES: usize = 7;
/// The names the flight recorder's columns use (`g_<name>`).
pub const NAMES: [&str; PASSES] = ["terrain", "lod", "water", "ent", "part", "pose", "xfer"];

const RING: usize = 8;
/// Stamps a frame can hold (a begin and an end per pass; the entity batches are the many).
const MAX: usize = 512;

static ON: AtomicBool = AtomicBool::new(false);
static DONE: [AtomicU64; PASSES] = [const { AtomicU64::new(0) }; PASSES];
/// 1 = every frame; n = frames whose serial is a multiple of n.
static EVERY: AtomicU64 = AtomicU64::new(1);
/// Timestamps written since the last [`take_written`] (the frame log's `#gp_stamps`).
static WRITTEN: AtomicU64 = AtomicU64::new(0);
/// The last sampled frame's times (what [`take`] returns while sampling).
static HELD: [AtomicU64; PASSES] = [const { AtomicU64::new(0) }; PASSES];
static STATE: Mutex<Option<State>> = Mutex::new(None);

struct State {
    pool: vk::QueryPool,
    period_ns: f64,
    valid_mask: u64,
    serial: [u64; RING],
    n: [usize; RING],
    /// `pass << 1 | begin` of each stamp.
    tags: [[u8; MAX]; RING],
}

pub fn set_enabled(on: bool) {
    ON.store(on, Ordering::Relaxed);
}

/// Stamps one frame in `n` (0 and 1: every frame).
pub fn set_sample_every(n: u64) {
    EVERY.store(n.max(1), Ordering::Relaxed);
}

/// Whether the frame `serial` writes stamps when one frame in `every` does.
pub fn sampled(serial: u64, every: u64) -> bool {
    every <= 1 || serial.is_multiple_of(every)
}

#[inline]
pub fn enabled() -> bool {
    ON.load(Ordering::Relaxed)
}

/// How many pass timestamps were written since the last call.
pub fn take_written() -> u64 {
    WRITTEN.swap(0, Ordering::Relaxed)
}

/// What the frames that finished since the last call spent in each pass, microseconds.
pub fn take() -> [u64; PASSES] {
    if EVERY.load(Ordering::Relaxed) > 1 {
        return std::array::from_fn(|i| HELD[i].load(Ordering::Relaxed));
    }
    let mut out = [0; PASSES];
    for (o, d) in out.iter_mut().zip(&DONE) {
        *o = d.swap(0, Ordering::Relaxed);
    }
    out
}

/// Sums a frame's stamps: each begin is closed by the next end of the same pass.
fn fold(ts: &[u64], tags: &[u8], period_ns: f64, valid_mask: u64) -> [u64; PASSES] {
    let mut start = [None::<u64>; PASSES];
    let mut ns = [0f64; PASSES];
    for (t, &tag) in ts.iter().zip(tags) {
        let (pass, begin) = ((tag >> 1) as usize, tag & 1 == 1);
        if pass >= PASSES {
            continue;
        }
        if begin {
            start[pass] = Some(*t & valid_mask);
        } else if let Some(b) = start[pass].take() {
            let e = *t & valid_mask;
            // (a counter with fewer than 64 valid bits wraps)
            ns[pass] += (e.wrapping_sub(b) & valid_mask) as f64 * period_ns;
        }
    }
    let mut us = [0u64; PASSES];
    for (u, n) in us.iter_mut().zip(ns) {
        *u = (n / 1000.0) as u64;
    }
    us
}

impl State {
    fn collect(&mut self, device: &Device, slot: usize) {
        let n = self.n[slot];
        self.n[slot] = 0;
        if n < 2 {
            return;
        }
        let mut ts = vec![0u64; n];
        let ok = unsafe { device.raw().get_query_pool_results(self.pool, (slot * MAX) as u32, &mut ts, vk::QueryResultFlags::TYPE_64) };
        if ok.is_err() {
            return;
        }
        let us = fold(&ts, &self.tags[slot][..n], self.period_ns, self.valid_mask);
        if EVERY.load(Ordering::Relaxed) > 1 {
            for (h, u) in HELD.iter().zip(us) {
                h.store(u, Ordering::Relaxed);
            }
            return;
        }
        for (d, u) in DONE.iter().zip(us) {
            d.fetch_add(u, Ordering::Relaxed);
        }
    }
}

/// Writes the begin (`begin`) or the end stamp of `pass` on `cmd` (inside the frame `serial`; `upload_cmd` runs before `cmd` and resets the slot's
/// queries when a frame starts using it). Nothing when off or when the device has no timestamps.
pub fn stamp(device: &Device, cmd: vk::CommandBuffer, upload_cmd: vk::CommandBuffer, serial: u64, pass: Pass, begin: bool) {
    if !enabled() || device.timestamp_valid_bits() == 0 || !sampled(serial, EVERY.load(Ordering::Relaxed)) {
        return;
    }
    let mut g = STATE.lock().unwrap_or_else(|e| e.into_inner());
    if g.is_none() {
        let info = vk::QueryPoolCreateInfo::default().query_type(vk::QueryType::TIMESTAMP).query_count((RING * MAX) as u32);
        let Ok(pool) = (unsafe { device.raw().create_query_pool(&info, None) }) else { return };
        let bits = device.timestamp_valid_bits();
        let valid_mask = if bits >= 64 { u64::MAX } else { (1u64 << bits) - 1 };
        *g = Some(State { pool, period_ns: f64::from(device.timestamp_period_ns()), valid_mask, serial: [0; RING], n: [0; RING], tags: [[0; MAX]; RING] });
    }
    let Some(s) = g.as_mut() else { return };
    let slot = (serial as usize) % RING;
    let raw = device.raw();
    if s.serial[slot] != serial {
        // a new frame in this slot (the one before it, RING frames ago, has long finished)
        s.collect(device, slot);
        unsafe { raw.cmd_reset_query_pool(upload_cmd, s.pool, (slot * MAX) as u32, MAX as u32) };
        s.serial[slot] = serial;
    }
    let k = s.n[slot];
    if k < MAX {
        unsafe { raw.cmd_write_timestamp(cmd, vk::PipelineStageFlags::BOTTOM_OF_PIPE, s.pool, (slot * MAX + k) as u32) };
        s.tags[slot][k] = ((pass as u8) << 1) | u8::from(begin);
        s.n[slot] = k + 1;
        WRITTEN.fetch_add(1, Ordering::Relaxed);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn passes_are_summed_over_their_begin_end_pairs() {
        let tag = |p: Pass, b: bool| ((p as u8) << 1) | u8::from(b);
        // terrain 100..300, lod 300..350, terrain 400..450 (a second pass), a stray end that has no begin
        let ts = [100, 300, 300, 350, 400, 450, 500];
        let tags = [tag(Pass::Terrain, true), tag(Pass::Terrain, false), tag(Pass::Lod, true), tag(Pass::Lod, false), tag(Pass::Terrain, true), tag(Pass::Terrain, false), tag(Pass::Water, false)];
        let us = fold(&ts, &tags, 1000.0, u64::MAX);
        assert_eq!(us[Pass::Terrain as usize], 250);
        assert_eq!(us[Pass::Lod as usize], 50);
        assert_eq!(us[Pass::Water as usize], 0, "an end without a begin counts nothing");
        assert_eq!(us[Pass::Entities as usize], 0);
    }

    #[test]
    fn sampling_keeps_one_frame_in_n() {
        assert!((0..40).all(|s| sampled(s, 1)) && (0..40).all(|s| sampled(s, 0)));
        let kept: Vec<u64> = (0..64).filter(|&s| sampled(s, 16)).collect();
        assert_eq!(kept, [0, 16, 32, 48]);
    }

    #[test]
    fn a_counter_with_few_valid_bits_wraps() {
        let tag = |b: bool| (Pass::Lod as u8) << 1 | u8::from(b);
        let mask = (1u64 << 8) - 1;
        let us = fold(&[250, 10], &[tag(true), tag(false)], 1000.0, mask);
        assert_eq!(us[Pass::Lod as usize], 16);
    }

    #[test]
    fn the_names_match_the_passes() {
        assert_eq!(NAMES.len(), PASSES);
        assert_eq!(NAMES[Pass::Particles as usize], "part");
    }
}

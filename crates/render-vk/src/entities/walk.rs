//! SOD-18: the model walk of a threaded emulator (`emu_thread`), batched. The model code's matrix calls around its parts (N1b regions: begin, push,
//! translate, rotate, scale, a part drawn, pop, end) were queued one by one - a command each for the worker, 25 000 a frame with 500 mobs, three
//! quarters of everything the game thread handed over. While `vk_native_model_walk` is on, the ops of a region are appended to a buffer of this thread
//! instead, and the buffer reaches the worker as ONE command ([`Emu::walk_flush`]): when a command that is not a region op comes (every route into the
//! queue starts with [`Emu::dry_flush`], which asks), or when a region op carries another profile tag. The worker then runs the ops in a loop
//! ([`Inner::region_batch`]) through the very function a queued op ran ([`Inner::region_op`]), so the matrices, the draws and their order against every
//! other command are the same as before: only the queue entries (a thunk and a closure per op, and a call through it) are gone.
//!
//! Exact by construction: the worker sees the same ops in the same order with the same arguments, and nothing else can run between a buffered op and
//! the command that flushes it (no command reaches the queue without asking first, a sync point included). The one thing left out is a region that
//! begins and ends inside the buffered one (the model's render opens a region and so does each of its parts): the worker's region only counts those.

use std::cell::UnsafeCell;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

use super::mstack::RegionOp;
use crate::emu::{Emu, Inner};

/// `vk_native_model_walk` (the client sets it at start and live).
static ENABLED: AtomicBool = AtomicBool::new(false);

/// Ops handed over in batches, and batches, since the start (the picture gate's counts).
static OPS: AtomicU64 = AtomicU64::new(0);
static BATCHES: AtomicU64 = AtomicU64::new(0);

/// Sets the switch (read at the outermost region's begin: a region already open finishes as it began).
pub fn set_enabled(on: bool) {
    ENABLED.store(on, Ordering::Relaxed);
}

/// What the client chose for `vk_native_model_walk`, at start and live; `MC_EMU_MODEL_WALK=0|1` (the bench tools' variable) wins.
pub fn set_request(on: bool) {
    let env = match std::env::var("MC_EMU_MODEL_WALK").ok().as_deref().map(str::trim) {
        Some("0") => Some(false),
        Some("1") => Some(true),
        _ => None,
    };
    set_enabled(env.unwrap_or(on));
}

pub fn enabled() -> bool {
    ENABLED.load(Ordering::Relaxed)
}

/// (region ops handed over in batches, batches) since the start.
pub fn counts() -> (u64, u64) {
    (OPS.load(Ordering::Relaxed), BATCHES.load(Ordering::Relaxed))
}

const BEGIN: u32 = 0;
const END: u32 = 1;
const PUSH: u32 = 2;
const POP: u32 = 3;
const TRANSLATE: u32 = 4;
const ROTATE: u32 = 5;
const SCALE: u32 = 6;
const DRAW: u32 = 7;

/// Words in the buffer: the longest op is five, and a batch is flushed when fewer are free.
const CAP: usize = 4096;

/// The ops waiting on this thread.
struct Buf {
    /// The ops, one word for the kind and one per argument.
    words: [u32; CAP],
    len: usize,
    ops: u32,
    /// Regions open (the buffered ones; a region that began while the switch was off is not counted and not buffered).
    depth: u32,
    /// The outermost open region is buffered.
    buffered: bool,
    /// The profile tag of the ops waiting.
    tag: usize,
    /// The emulator the ops are for (its address; 0: none waiting).
    emu: u64,
}

thread_local! {
    static BUF: UnsafeCell<Buf> = const { UnsafeCell::new(Buf { words: [0; CAP], len: 0, ops: 0, depth: 0, buffered: false, tag: 0, emu: 0 }) };
}

#[inline(always)]
fn me(emu: &Emu) -> u64 {
    emu.id()
}

/// Forgets what this thread's buffer holds and the regions it counts (a recording that was stopped inside a region).
pub(crate) fn reset_thread() {
    // SAFETY: the buffer is this thread's; no reference to it outlives the closure
    BUF.with(|b| unsafe {
        let b = &mut *b.get();
        b.len = 0;
        b.ops = 0;
        b.depth = 0;
        b.buffered = false;
        b.emu = 0;
    });
}

/// Ops of this thread wait for `emu`.
#[inline(always)]
pub(crate) fn pending(emu: &Emu) -> bool {
    // SAFETY: the buffer is this thread's; no reference to it outlives the closure
    BUF.with(|b| unsafe { (*b.get()).emu == me(emu) })
}

impl Buf {
    /// Writes `op` after the words waiting (the caller made room for five).
    #[inline(always)]
    fn put(&mut self, op: RegionOp) {
        let w = &mut self.words;
        let n = self.len;
        let used = match op {
            RegionOp::Begin => {
                w[n] = BEGIN;
                1
            }
            RegionOp::End => {
                w[n] = END;
                1
            }
            RegionOp::Push => {
                w[n] = PUSH;
                1
            }
            RegionOp::Pop => {
                w[n] = POP;
                1
            }
            RegionOp::Translate(x, y, z) => {
                w[n..n + 4].copy_from_slice(&[TRANSLATE, x.to_bits(), y.to_bits(), z.to_bits()]);
                4
            }
            RegionOp::Rotate(a, x, y, z) => {
                w[n..n + 5].copy_from_slice(&[ROTATE, a.to_bits(), x.to_bits(), y.to_bits(), z.to_bits()]);
                5
            }
            RegionOp::Scale(x, y, z) => {
                w[n..n + 4].copy_from_slice(&[SCALE, x.to_bits(), y.to_bits(), z.to_bits()]);
                4
            }
            RegionOp::Draw(mesh) => {
                w[n..n + 2].copy_from_slice(&[DRAW, mesh]);
                2
            }
        };
        self.len = n + used;
        self.ops += 1;
    }
}

impl Emu {
    /// Appends `op` to this thread's buffer when the walk is batched (true: the op is taken and a later [`Emu::walk_flush`] hands it over); false when
    /// the caller must queue it as before. Only a threaded emulator takes ops.
    #[inline]
    pub(crate) fn walk_take(&self, op: RegionOp, tag: usize) -> bool {
        // SAFETY (both borrows): the buffer is this thread's; the first reference is not used after `walk_flush`
        let b = BUF.with(|b| unsafe { &mut *b.get() });
        match op {
            RegionOp::Begin => {
                if b.depth == 0 {
                    b.buffered = ENABLED.load(Ordering::Relaxed) && self.threaded();
                }
                if !b.buffered {
                    return false;
                }
                b.depth += 1;
                if b.depth > 1 {
                    // (a region inside the buffered one: the worker's region only counts it, so the pair is left out)
                    return true;
                }
            }
            // (a draw outside a region, or ops of a region that was not buffered - the depth counts only the buffered ones: queued, after what waits)
            _ if b.depth == 0 => return false,
            RegionOp::End => {
                b.depth -= 1;
                if b.depth > 0 {
                    return true;
                }
            }
            _ => {}
        }
        if b.len == 0 {
            b.emu = me(self);
            b.tag = tag;
        } else {
            // (the client has one emulator; ops waiting for another one would be handed to this one)
            debug_assert_eq!(b.emu, me(self), "ops wait for another emulator");
            if b.tag != tag || b.len + 5 > CAP {
                // (the profile tag moved on: the ops waiting are charged to theirs; or the buffer is full)
                self.walk_flush();
                let b = BUF.with(|b| unsafe { &mut *b.get() });
                b.emu = me(self);
                b.tag = tag;
                b.put(op);
                return true;
            }
        }
        b.put(op);
        true
    }

    /// Hands the ops waiting to the worker as one command (a no-op when none wait).
    #[inline(never)]
    pub(crate) fn walk_flush(&self) {
        // SAFETY: the buffer is this thread's; the reference ends with the post below, which does not reach the buffer again
        let b = BUF.with(|b| unsafe { &mut *b.get() });
        if b.emu != me(self) {
            return;
        }
        let (len, ops, tag) = (b.len, b.ops, b.tag);
        b.len = 0;
        b.ops = 0;
        b.emu = 0;
        OPS.store(OPS.load(Ordering::Relaxed) + u64::from(ops), Ordering::Relaxed);
        BATCHES.store(BATCHES.load(Ordering::Relaxed) + 1, Ordering::Relaxed);
        // SAFETY: the bytes of the words just written (any bit pattern is a u8); the post copies them before it returns
        let bytes = unsafe { std::slice::from_raw_parts(b.words.as_ptr().cast::<u8>(), len * 4) };
        self.post_with_unchecked(move || tag, bytes, move |i, p| i.region_batch(p, ops));
    }
}

impl Inner {
    /// Runs a batch of region ops ([`Emu::walk_flush`]): each as the queued op it stands for.
    pub fn region_batch(&mut self, bytes: &[u8], ops: u32) {
        let mut w = bytes.as_chunks::<4>().0.iter().map(|c| u32::from_ne_bytes(*c));
        let f = |w: &mut dyn Iterator<Item = u32>| f32::from_bits(w.next().expect("an argument of a region op"));
        for _ in 0..ops {
            let op = match w.next().expect("a region op") {
                BEGIN => RegionOp::Begin,
                END => RegionOp::End,
                PUSH => RegionOp::Push,
                POP => RegionOp::Pop,
                TRANSLATE => RegionOp::Translate(f(&mut w), f(&mut w), f(&mut w)),
                ROTATE => RegionOp::Rotate(f(&mut w), f(&mut w), f(&mut w), f(&mut w)),
                SCALE => RegionOp::Scale(f(&mut w), f(&mut w), f(&mut w)),
                DRAW => RegionOp::Draw(w.next().expect("a mesh")),
                k => unreachable!("a region op of kind {k}"),
            };
            self.region_op(op);
        }
        if self.prof.enabled {
            let t = self.prof.totals_mut();
            t.walk_batches += 1;
            t.walk_ops += u64::from(ops);
        }
    }
}

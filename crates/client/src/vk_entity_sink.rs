//! The Vulkan renderer's entity sink (N1, feature `vulkan`; `entity_path=native`): a part is a mesh in `render-vk`'s device arena (made at its
//! first use from the same quads `draw_boxes` issues), and drawing it is an instance under the GL state the model code has set - the batching
//! and the recording are `render_vk::entities`. The GL calls around the draw (textures, colour, lightmap, layers) are the ones the emulator
//! takes as before.
//!
//! N1b: the model code's matrix calls around the parts (`entity_sink::mx`) are this module's inside a region: a native stack
//! (`render_vk::entities::mstack`) that starts from the emulator's modelview and gives every part its own, so those calls never reach the
//! emulator's dispatch. The functions here return whether the call was theirs; the caller makes the GL call when it was not.
//!
//! With `emu_thread` (the emulator's work on a worker thread) the stack is the worker's (`render_vk::entities::mstack::RegionOp`): a region
//! is always opened here and its ops are queued in order, so the GL thread never waits for the emulator's modelview; the worker decides, as
//! [`region_begin`] does here otherwise, whether the region is taken or its ops are the GL matrix commands they would have been.

use std::cell::{Cell, UnsafeCell};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, OnceLock};

use render_vk::emu::Emu;
use render_vk::entities::mstack::{PartMatrices, RegionOp};
use render_vk::entities::MeshBuilder;

use crate::entity_model::Part;
use crate::entity_sink::{part_quads, EntitySink};

thread_local! {
    /// The render thread's native matrix stack: open while the model code is inside an `entity_sink::mx` region.
    static MATRICES: UnsafeCell<PartMatrices> = const { UnsafeCell::new(PartMatrices::new()) };
}

thread_local! {
    /// With `emu_thread`: the regions open on this thread (their stack is the worker's; only the emulator's GL thread opens them, or a thread of the
    /// entity pool that records for it (GP-3 C8): a thread-local, read and written, not added to: no atomic read-modify-write for each of the 9 000
    /// regions of a frame).
    static DEPTH: Cell<u32> = const { Cell::new(0) };

    /// With `emu_thread`: the outermost region open on this thread waits in the emulator's batch (SOD-18), so the regions inside it need no ops: the
    /// worker's region only counts them (`render_vk::entities::walk`).
    static BATCHED: Cell<bool> = const { Cell::new(false) };
}

/// The sink's emulator is threaded (`emu_thread`): the regions are queued.
static THREADED: AtomicBool = AtomicBool::new(false);

/// With `emu_thread` and a region open: queues `op` (true); false otherwise (the caller makes the GL call, queued as well).
#[inline]
fn queued(op: RegionOp) -> bool {
    if !THREADED.load(Ordering::Relaxed) || DEPTH.get() == 0 {
        return false;
    }
    if let Some(emu) = EMU.get() {
        emu.region(op, render_gl::emu_tag::get() as usize);
    }
    true
}

/// The emulator the native sink draws through (set when the sink is made; unset with the GL renderer and with `entity_path=emulated`, where
/// no region is ever opened).
static EMU: OnceLock<Arc<Emu>> = OnceLock::new();

/// The emulator when it is threaded (`emu_thread`), for the code that hands it work to finish in the stream's order (the flight recorder's GL
/// state of an entity draw).
pub fn threaded_emu() -> Option<Arc<Emu>> {
    EMU.get().filter(|e| e.threaded()).cloned()
}

/// GP-3 C8: a place of this worker thread's recording where the frame's thread must act (see `render_vk::emu::Emu::side_mark`).
pub fn side_mark(what: u32) {
    if let Some(emu) = EMU.get() {
        emu.side_mark(what);
    }
}

/// GP-3 C8: forgets the regions this thread has open (a worker thread of the entity pool whose recording stopped inside one).
pub fn reset_regions() {
    DEPTH.set(0);
    BATCHED.set(false);
}

/// The emulator's worker started or ended (`emu_thread` changed while the game runs, between frames): the regions are queued or not.
pub fn set_threaded(on: bool) {
    THREADED.store(on, Ordering::Relaxed);
}

/// Runs `f` on this thread's stack.
#[inline]
fn with<R>(f: impl FnOnce(&mut PartMatrices) -> R) -> R {
    // SAFETY: the stack is this thread's and `f` is one of the short closures below, none of which calls back into this module, so the borrow
    // is the only one alive.
    MATRICES.with(|m| f(unsafe { &mut *m.get() }))
}

/// Opens a matrix region (true: the caller must call [`region_end`]); false when the model code's matrix calls stay GL calls.
#[inline]
pub fn region_begin() -> bool {
    // (`entity_path=emulated`, or switched to it while the game runs: the model code's matrix calls stay GL calls)
    if !crate::entity_sink::native() {
        return false;
    }
    // (SOD-17: inside a hidden entity whose GL calls the dry sink collects, the model code's matrix calls are plain GL calls, which it takes: a
    // region is a native stack for the part draws, and a hidden entity has none)
    if crate::vk_backend::dry_sink_active() {
        return false;
    }
    if THREADED.load(Ordering::Relaxed) {
        let Some(emu) = EMU.get() else { return false };
        let depth = DEPTH.get();
        DEPTH.set(depth + 1);
        if depth > 0 && BATCHED.get() {
            return true;
        }
        let batched = emu.region(RegionOp::Begin, render_gl::emu_tag::get() as usize);
        if depth == 0 {
            BATCHED.set(batched);
        }
        return true;
    }
    with(|m| {
        if m.is_active() {
            m.nest();
            return true;
        }
        let Some(emu) = EMU.get() else { return false };
        match emu.entity_region_begin(render_gl::emu_tag::get() as usize) {
            Some(base) => {
                m.enter(base);
                true
            }
            None => false,
        }
    })
}

/// Closes the region [`region_begin`] opened; the outermost one writes the matrix back to the emulator when the region changed it.
#[inline]
pub fn region_end() {
    if THREADED.load(Ordering::Relaxed) {
        let depth = DEPTH.get();
        DEPTH.set(depth.saturating_sub(1));
        if depth > 1 && BATCHED.get() {
            return;
        }
        if let Some(emu) = EMU.get() {
            emu.region(RegionOp::End, render_gl::emu_tag::get() as usize);
        }
        return;
    }
    if let Some(m) = with(|m| m.leave()) {
        if let Some(emu) = EMU.get() {
            emu.entity_region_end(render_gl::emu_tag::get() as usize, &m);
        }
    }
}

/// `glPushMatrix` of the model code: true when a region took it.
#[inline]
pub fn push() -> bool {
    if THREADED.load(Ordering::Relaxed) {
        return queued(RegionOp::Push);
    }
    with(|m| m.is_active() && {
        m.push();
        true
    })
}

/// `glPopMatrix`: true when a region took it.
#[inline]
pub fn pop() -> bool {
    if THREADED.load(Ordering::Relaxed) {
        return queued(RegionOp::Pop);
    }
    with(|m| m.is_active() && {
        m.pop();
        true
    })
}

/// `glTranslatef`: true when a region took it.
#[inline]
pub fn translate(x: f32, y: f32, z: f32) -> bool {
    if THREADED.load(Ordering::Relaxed) {
        return queued(RegionOp::Translate(x, y, z));
    }
    with(|m| m.is_active() && {
        m.translate(x, y, z);
        true
    })
}

/// `glRotatef`: true when a region took it.
#[inline]
pub fn rotate(angle: f32, x: f32, y: f32, z: f32) -> bool {
    if THREADED.load(Ordering::Relaxed) {
        return queued(RegionOp::Rotate(angle, x, y, z));
    }
    with(|m| m.is_active() && {
        m.rotate(angle, x, y, z);
        true
    })
}

/// `glScalef`: true when a region took it.
#[inline]
pub fn scale(x: f32, y: f32, z: f32) -> bool {
    if THREADED.load(Ordering::Relaxed) {
        return queued(RegionOp::Scale(x, y, z));
    }
    with(|m| m.is_active() && {
        m.scale(x, y, z);
        true
    })
}

/// Draws mesh `handle` of `emu` under the matrix the model code has built: the native stack's top inside a region, the emulator's modelview
/// outside one (the item sink's draws, N3).
pub fn draw_mesh(emu: &Emu, handle: u32) {
    let tag = render_gl::emu_tag::get() as usize;
    if emu.threaded() {
        // (the worker draws it under its region's top, or under the emulator's modelview outside a region)
        emu.region(RegionOp::Draw(handle), tag);
        return;
    }
    with(|m| {
        if m.is_active() {
            emu.entity_draw_at(handle, tag, m.top());
        } else {
            emu.entity_draw(handle, tag);
        }
    });
}

pub struct NativeEntitySink {
    emu: Arc<Emu>,
}

impl NativeEntitySink {
    pub fn new(emu: Arc<Emu>) -> NativeEntitySink {
        // (the first sink's emulator is the one the regions read; a second sink would be a second renderer)
        if EMU.set(Arc::clone(&emu)).is_ok() {
            THREADED.store(emu.threaded(), Ordering::Relaxed);
        }
        NativeEntitySink { emu }
    }
}

impl EntitySink for NativeEntitySink {
    fn compile(&self, part: &Part, scale: f32) -> u32 {
        let mut mesh = MeshBuilder::new();
        for (pos, uv, normal) in part_quads(part, scale) {
            mesh.quad(pos, uv, normal);
        }
        let leaves = mesh.leaves();
        self.emu.entity_register(mesh.finish(), leaves)
    }

    fn draw(&self, handle: u32) {
        draw_mesh(&self.emu, handle);
    }
}

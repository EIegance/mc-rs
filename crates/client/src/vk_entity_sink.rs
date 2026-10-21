//! The Vulkan renderer's entity sink (N1, feature `vulkan`; `entity_path=native`): a part is a mesh in `render-vk`'s device arena (made at its
//! first use from the same quads `draw_boxes` issues), and drawing it is an instance under the GL state the model code has set - the batching
//! and the recording are `render_vk::entities`. The GL calls around the draw (textures, colour, lightmap, layers) are the ones the emulator
//! takes as before.
//!
//! N1b: the model code's matrix calls around the parts (`entity_sink::mx`) are this module's inside a region: a native stack
//! (`render_vk::entities::mstack`) that starts from the emulator's modelview and gives every part its own, so those calls never reach the
//! emulator's dispatch. The functions here return whether the call was theirs; the caller makes the GL call when it was not.

use std::cell::UnsafeCell;
use std::sync::{Arc, OnceLock};

use render_vk::emu::Emu;
use render_vk::entities::mstack::PartMatrices;
use render_vk::entities::MeshBuilder;

use crate::entity_model::Part;
use crate::entity_sink::{part_quads, EntitySink};

thread_local! {
    /// The render thread's native matrix stack: open while the model code is inside an `entity_sink::mx` region.
    static MATRICES: UnsafeCell<PartMatrices> = const { UnsafeCell::new(PartMatrices::new()) };
}

/// The emulator the native sink draws through (set when the sink is made; unset with the GL renderer and with `entity_path=emulated`, where
/// no region is ever opened).
static EMU: OnceLock<Arc<Emu>> = OnceLock::new();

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
    if let Some(m) = with(|m| m.leave()) {
        if let Some(emu) = EMU.get() {
            emu.entity_region_end(render_gl::emu_tag::get() as usize, &m);
        }
    }
}

/// `glPushMatrix` of the model code: true when a region took it.
#[inline]
pub fn push() -> bool {
    with(|m| m.is_active() && {
        m.push();
        true
    })
}

/// `glPopMatrix`: true when a region took it.
#[inline]
pub fn pop() -> bool {
    with(|m| m.is_active() && {
        m.pop();
        true
    })
}

/// `glTranslatef`: true when a region took it.
#[inline]
pub fn translate(x: f32, y: f32, z: f32) -> bool {
    with(|m| m.is_active() && {
        m.translate(x, y, z);
        true
    })
}

/// `glRotatef`: true when a region took it.
#[inline]
pub fn rotate(angle: f32, x: f32, y: f32, z: f32) -> bool {
    with(|m| m.is_active() && {
        m.rotate(angle, x, y, z);
        true
    })
}

/// `glScalef`: true when a region took it.
#[inline]
pub fn scale(x: f32, y: f32, z: f32) -> bool {
    with(|m| m.is_active() && {
        m.scale(x, y, z);
        true
    })
}

/// Draws mesh `handle` of `emu` under the matrix the model code has built: the native stack's top inside a region, the emulator's modelview
/// outside one (the item sink's draws, N3).
pub fn draw_mesh(emu: &Emu, handle: u32) {
    let tag = render_gl::emu_tag::get() as usize;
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
        let _ = EMU.set(Arc::clone(&emu));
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

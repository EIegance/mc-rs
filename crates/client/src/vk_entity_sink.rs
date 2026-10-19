//! The Vulkan renderer's entity sink (N1, feature `vulkan`; `entity_path=native`): a part is a mesh in `render-vk`'s device arena (made at its
//! first use from the same quads `draw_boxes` issues), and drawing it is an instance under the GL state the model code has set - the batching
//! and the recording are `render_vk::entities`. The GL calls around the draw (matrices, textures, colour, lightmap, layers) are the ones the
//! emulator takes as before; only the part's own display list is gone.

use std::sync::Arc;

use render_vk::emu::Emu;
use render_vk::entities::MeshBuilder;

use crate::entity_model::Part;
use crate::entity_sink::{part_quads, EntitySink};

pub struct NativeEntitySink {
    emu: Arc<Emu>,
}

impl NativeEntitySink {
    pub fn new(emu: Arc<Emu>) -> NativeEntitySink {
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
        self.emu.entity_draw(handle, render_gl::emu_tag::get() as usize);
    }
}

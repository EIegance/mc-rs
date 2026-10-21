//! The Vulkan renderer's item sink (N3, feature `vulkan`; `item_path=native`): an item sprite's slab is a mesh in `render-vk`'s entity arena,
//! made at the first use of the sprite, and drawing it is an instance under the GL state the item code has set (`render_vk::entities`).

use std::sync::Arc;

use render_vk::emu::Emu;

use crate::item_sink::ItemSink;

pub struct NativeItemSink {
    emu: Arc<Emu>,
}

impl NativeItemSink {
    pub fn new(emu: Arc<Emu>) -> NativeItemSink {
        NativeItemSink { emu }
    }
}

impl ItemSink for NativeItemSink {
    fn register(&self, vertices: Vec<u8>) -> u32 {
        self.emu.entity_register_plain(vertices)
    }

    fn draw(&self, handle: u32) {
        self.emu.entity_draw(handle, render_gl::emu_tag::get() as usize);
    }
}

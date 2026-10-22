//! The Vulkan renderer's 2D sink (N2, feature `vulkan`; `gui_path=native`): a glyph is one call into the emulator (`Emu::gui_glyph`) instead
//! of ten GL calls, and a finished tesselator batch is one call (`Emu::tess_draw`) instead of about a dozen; both join the emulator's batch of
//! merged draws (`render_vk::emu::merge`), so a line of text or a screen of slots is a few draws.

use std::sync::{Arc, OnceLock};

use render_gl::TessBuffer;
use render_vk::emu::gui::TessFlags;
use render_vk::emu::Emu;

use crate::gui_sink::GuiSink;

/// The emulator the tesselator hook draws through (set when the sink is installed).
static EMU: OnceLock<Arc<Emu>> = OnceLock::new();
/// `gui_path=native` is in use: the tesselator hook takes the batches (LIVE-GFX: the in-game screen changes it between frames).
static ON: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

pub struct NativeGuiSink {
    emu: Arc<Emu>,
}

impl GuiSink for NativeGuiSink {
    fn glyph(&self, page: render_gl::Texture, v: &[[f32; 5]; 4]) {
        self.emu.gui_glyph(page.0, v, render_gl::emu_tag::get() as usize);
    }

    fn quad(&self, v: &[[f32; 5]; 4]) {
        self.emu.gui_quad(v, render_gl::emu_tag::get() as usize);
    }
}

/// `TessBuffer::draw` through the emulator in one call.
fn tess_draw(b: &TessBuffer) -> bool {
    if !ON.load(std::sync::atomic::Ordering::Relaxed) {
        return false;
    }
    let Some(emu) = EMU.get() else { return false };
    let f = TessFlags { textured: b.textured, colored: b.colored, has_brightness: b.has_brightness, has_normals: b.has_normals };
    let count = b.vertex_count.min((b.data.len() / 8) as i32);
    // SAFETY: `data` holds `vertex_count` vertices of eight words (the tesselator wrote them) and lives for the call
    unsafe { emu.tess_draw(b.mode, &b.data, count, f, render_gl::emu_tag::get() as usize) };
    true
}

/// Uses the sink (`gui_path=native`) or the GL calls.
pub fn set_enabled(on: bool) {
    ON.store(on, std::sync::atomic::Ordering::Relaxed);
    crate::gui_sink::set_native(on);
}

/// Installs the glyph sink and the tesselator hook for `emu` (once); [`set_enabled`] puts them to use.
pub fn install(emu: Arc<Emu>) {
    let _ = EMU.set(Arc::clone(&emu));
    crate::gui_sink::install(Box::new(NativeGuiSink { emu }));
    render_gl::set_tess_hook(tess_draw);
}

//! Where the glyphs of the font go (N2, `docs/CLIENT_PERF_VULKAN.md` 6.1a; the GUI counterpart of `EntitySink`).
//!
//! A glyph is a textured quad the font draws as `glBindTexture` of its page, then `glBegin(GL_TRIANGLE_STRIP)`, four texture coordinates
//! and vertices, `glEnd` (vanilla `FontRenderer.renderDefaultChar` / `renderUnicodeChar`). [`GlGuiSink`] makes exactly those GL calls (the GL call trace is what it was); the
//! Vulkan renderer installs `vk_gui_sink::NativeGuiSink` with `gui_path=native`, which hands the glyph to the emulator in one call, where it
//! joins the batch of merged draws. The tesselator's batches (the GUI's blits, fills, gradients) go the same way through render-gl's
//! `set_tess_hook`.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::OnceLock;

use render_gl::{gl, Texture};

/// Draws glyphs.
pub trait GuiSink: Send + Sync {
    /// One glyph: its page `page` bound, then four vertices `[x, y, z, u, v]` in the order of the strip (top left, bottom left, top right,
    /// bottom right), drawn under the current GL state as a triangle strip.
    fn glyph(&self, page: Texture, v: &[[f32; 5]; 4]);

    /// One textured quad of the bound texture (N3: an item's sprite in a slot, the enchantment glint): four vertices `[x, y, z, u, v]`, drawn
    /// under the current GL state as `glBegin(GL_QUADS)` with a `glTexCoord2f` and a `glVertex3f` each.
    fn quad(&self, v: &[[f32; 5]; 4]);
}

/// Today's path: the immediate-mode calls.
pub struct GlGuiSink;

impl GuiSink for GlGuiSink {
    fn glyph(&self, page: Texture, v: &[[f32; 5]; 4]) {
        page.bind();
        unsafe {
            gl::Begin(gl::TRIANGLE_STRIP);
            for p in v {
                gl::TexCoord2f(p[3], p[4]);
                gl::Vertex3f(p[0], p[1], p[2]);
            }
            gl::End();
        }
    }

    fn quad(&self, v: &[[f32; 5]; 4]) {
        unsafe {
            gl::Begin(gl::QUADS);
            for p in v {
                gl::TexCoord2f(p[3], p[4]);
                gl::Vertex3f(p[0], p[1], p[2]);
            }
            gl::End();
        }
    }
}

static GL_SINK: GlGuiSink = GlGuiSink;
static SINK: OnceLock<Box<dyn GuiSink>> = OnceLock::new();
/// The installed sink is the one in use (`gui_path=native`; LIVE-GFX: the in-game screen changes it between frames).
static NATIVE: AtomicBool = AtomicBool::new(false);

/// The sink the glyphs draw through: the one installed while it is in use, else the GL calls.
pub fn sink() -> &'static dyn GuiSink {
    match SINK.get() {
        Some(s) if NATIVE.load(Ordering::Relaxed) => &**s,
        _ => &GL_SINK,
    }
}

/// Installs the sink of the Vulkan renderer (once; false when one is installed already). It is used once [`set_native`] says so.
#[cfg_attr(not(feature = "vulkan"), allow(dead_code))]
pub fn install(s: Box<dyn GuiSink>) -> bool {
    SINK.set(s).is_ok()
}

/// Uses the installed sink (`gui_path=native`) or the GL calls.
#[cfg_attr(not(feature = "vulkan"), allow(dead_code))]
pub fn set_native(on: bool) {
    NATIVE.store(on, Ordering::Relaxed);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn without_an_installed_sink_the_gl_one_is_used() {
        assert!(SINK.get().is_none());
        let a = sink() as *const dyn GuiSink as *const u8;
        let b = &GL_SINK as *const GlGuiSink as *const u8;
        assert_eq!(a, b);
    }
}

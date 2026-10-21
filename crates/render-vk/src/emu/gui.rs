//! The native 2D entry points (N2, `docs/CLIENT_PERF_VULKAN.md` 6.1a): what the client hands over whole instead of as GL calls.
//!
//! - [`Emu::gui_glyph`]: one glyph of the font (`glBindTexture` of its page, `glBegin(GL_TRIANGLE_STRIP)`, four texture coordinates and
//!   vertices, `glEnd`: eleven GL calls, one draw) as one call. It does what the ten calls do to the state, and the draw joins the batch of merged draws (`merge`). While the
//!   batch is under the same epoch, matrix, colour and unit-1 coordinate the glyph's triangles are appended without building the draw's state.
//! - [`Emu::tess_draw`]: a tesselator batch (`Tesselator.draw()`: the array pointers, the client states, `glDrawArrays`, the client states
//!   off: about a dozen GL calls) as one call, through the same command functions in the same order.
//!
//! The pictures are the ones of the GL calls: both paths run the emulator's own command functions (or, for a glyph that joins directly,
//! write the bytes `glVertex3f` would write: [`super::draw::immediate_vertex`]).

use super::draw::immediate_vertex;
use super::glenum as g;
use super::merge::{expand_into, same_bits, same_bits_mat, GLYPH_INPUTS, MAX_BATCH};
use super::pipeline::Prim;
use super::state::VERTEX_STRIDE;
use super::{Emu, Inner};

/// What a tesselator batch carries besides its vertices (render-gl `TessBuffer`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct TessFlags {
    pub textured: bool,
    pub colored: bool,
    pub has_brightness: bool,
    pub has_normals: bool,
}

impl Inner {
    /// One glyph: `glBindTexture(GL_TEXTURE_2D, page)`, `glBegin(GL_TRIANGLE_STRIP)`, then per vertex `glTexCoord2f(v[3], v[4])` and
    /// `glVertex3f(v[0], v[1], v[2])`, then `glEnd`.
    pub fn gui_glyph(&mut self, page: u32, v: &[[f32; 5]; 4]) {
        // (as the API's `glBindTexture`: binding the bound texture again is pure)
        if self.comp.is_some() || self.st.bound.get(self.st.active_unit) != Some(&page) {
            self.epoch += 1;
        }
        self.c_bind_texture(g::TEXTURE_2D, page);
        if self.comp.is_none() && !self.imm.active && self.frame.is_some() && self.glyph_joins() {
            let mut q = [[0u8; VERTEX_STRIDE]; 4];
            for (o, p) in q.iter_mut().zip(v) {
                self.st.texcoord[0] = [p[3], p[4]];
                *o = immediate_vertex([p[0], p[1], p[2]], &self.st);
            }
            let flat = q.as_flattened();
            expand_into(Prim::Strip, flat, 4, &mut self.merge.verts);
            let t = self.prof.totals_mut();
            t.merge_joined += 1;
            t.merge_glyphs += 1;
            if self.merge.verts.len() >= MAX_BATCH * VERTEX_STRIDE {
                self.flush_merge();
            }
            return;
        }
        self.c_begin(g::TRIANGLE_STRIP);
        for p in v {
            self.c_tex_coord2f(p[3], p[4]);
            self.c_vertex(p[0], p[1], p[2]);
        }
        self.c_end();
    }

    /// One textured quad, as the immediate-mode calls `glBegin(GL_QUADS)`, per vertex `glTexCoord2f(v[3], v[4])` and `glVertex3f(v[0], v[1], v[2])`,
    /// `glEnd` (N3: the sprite of an item in a slot, the glint over it): the texture is whatever is bound, so the draw joins the batch like a
    /// glyph does and leaves the last texture coordinate as the calls do.
    pub fn gui_quad(&mut self, v: &[[f32; 5]; 4]) {
        if self.comp.is_none() && !self.imm.active && self.frame.is_some() && self.glyph_joins() {
            let mut q = [[0u8; VERTEX_STRIDE]; 4];
            for (o, p) in q.iter_mut().zip(v) {
                self.st.texcoord[0] = [p[3], p[4]];
                *o = immediate_vertex([p[0], p[1], p[2]], &self.st);
            }
            let flat = q.as_flattened();
            expand_into(Prim::Quads, flat, 4, &mut self.merge.verts);
            let t = self.prof.totals_mut();
            t.merge_joined += 1;
            t.merge_glyphs += 1;
            if self.merge.verts.len() >= MAX_BATCH * VERTEX_STRIDE {
                self.flush_merge();
            }
            return;
        }
        self.c_begin(g::QUADS);
        for p in v {
            self.c_tex_coord2f(p[3], p[4]);
            self.c_vertex(p[0], p[1], p[2]);
        }
        self.c_end();
    }

    /// The batch in progress would take a glyph drawn now without looking at the state: only pure commands came since its last draw, and the
    /// matrix, colour and unit-1 coordinate the glyph's draw would use are the batch's.
    fn glyph_joins(&self) -> bool {
        self.merge.cur.as_ref().is_some_and(|c| {
            c.epoch == self.epoch
                && c.inputs == GLYPH_INPUTS
                && same_bits(&c.color, &self.st.color)
                && same_bits(&c.uv1, &self.st.texcoord[1])
                && same_bits_mat(&c.mv, self.st.modelview.top())
        })
    }

    /// `Tesselator.draw()` of `count` vertices of `mode` at `data` (the tesselator's 32-byte vertices): the GL calls it makes, in order.
    ///
    /// # Safety
    /// `data` must hold `count` vertices and stay alive for the call.
    pub unsafe fn tess_draw(&mut self, mode: u32, data: &[u32], count: i32, f: TessFlags) {
        if count == 0 {
            return;
        }
        self.prof.totals_mut().tess_draws += 1;
        let base = data.as_ptr() as usize;
        if f.textured {
            self.c_tex_coord_pointer(2, g::FLOAT, 32, base + 12);
            self.c_client_state(g::TEXTURE_COORD_ARRAY, true);
        }
        if f.has_brightness {
            self.c_client_active_texture(g::TEXTURE1);
            self.c_tex_coord_pointer(2, g::SHORT, 32, base + 28);
            self.c_client_state(g::TEXTURE_COORD_ARRAY, true);
            self.c_client_active_texture(g::TEXTURE0);
        }
        if f.colored {
            self.c_color_pointer(4, g::UNSIGNED_BYTE, 32, base + 20);
            self.c_client_state(g::COLOR_ARRAY, true);
        }
        if f.has_normals {
            self.c_normal_pointer(g::BYTE, 32, base + 24);
            self.c_client_state(g::NORMAL_ARRAY, true);
        }
        self.c_vertex_pointer(3, g::FLOAT, 32, base);
        self.c_client_state(g::VERTEX_ARRAY, true);
        // SAFETY: the caller's contract: the arrays just set point into `data`, which holds `count` vertices
        unsafe { self.c_draw_arrays(mode, 0, count) };
        self.c_client_state(g::VERTEX_ARRAY, false);
        if f.textured {
            self.c_client_state(g::TEXTURE_COORD_ARRAY, false);
        }
        if f.has_brightness {
            self.c_client_active_texture(g::TEXTURE1);
            self.c_client_state(g::TEXTURE_COORD_ARRAY, false);
            self.c_client_active_texture(g::TEXTURE0);
        }
        if f.colored {
            self.c_client_state(g::COLOR_ARRAY, false);
        }
        if f.has_normals {
            self.c_client_state(g::NORMAL_ARRAY, false);
        }
    }
}

impl Emu {
    /// [`Inner::gui_glyph`] under the lock: one call instead of ten (charged to the caller's profile tag).
    pub fn gui_glyph(&self, page: u32, v: &[[f32; 5]; 4], tag: usize) {
        // (pure but for the texture: the epoch stays as it was when the page is the bound one)
        let v = *v;
        self.post_pure(|| tag, move |i| i.gui_glyph(page, &v));
    }

    /// [`Inner::gui_quad`] under the lock: one call instead of ten.
    pub fn gui_quad(&self, v: &[[f32; 5]; 4], tag: usize) {
        let v = *v;
        self.post_pure(|| tag, move |i| i.gui_quad(&v));
    }

    /// [`Inner::tess_draw`] under the lock: one call instead of about a dozen. Threaded (`emu_thread`) the `count` vertices are copied into
    /// the queue.
    ///
    /// # Safety
    /// `data` must hold `count` vertices of 32 bytes.
    pub unsafe fn tess_draw(&self, mode: u32, data: &[u32], count: i32, f: TessFlags, tag: usize) {
        let words = (count.max(0) as usize * 8).min(data.len());
        // SAFETY: `data[..words]` is `words` initialised u32s
        let bytes = unsafe { std::slice::from_raw_parts(data.as_ptr() as *const u8, words * 4) };
        self.post_with(|| tag, bytes, move |i, b| {
            i.epoch += 1;
            // SAFETY: `b` is the caller's words or their copy in the queue (8-aligned), `count` vertices of them (the caller's contract)
            let data = unsafe { std::slice::from_raw_parts(b.as_ptr() as *const u32, b.len() / 4) };
            unsafe { i.tess_draw(mode, data, count, f) }
        });
    }
}

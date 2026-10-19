//! What each GL command means to the emulator. `api.rs` forwards every `GlApi` method here; the state they change is `GlState`, the draws,
//! clears and uploads go to `rec.rs`. Commands inside `glNewList .. glEndList` are swallowed (VK7 records them), except the ones GL
//! does not compile into lists (names, queries, client-array state, pixel storage, reads).

use super::draw::drawable_mode;
use super::glenum as g;
use super::matrix::{Mat4, StackError};
use super::pipeline::blend_factor;
use super::rec::{DrawArgs, TexData};
use super::state::{cap_needs_vk7, VertexInputs, VERTEX_STRIDE};
use super::texture::{source_len, source_row_stride, Source, Texture};
use super::Inner;

/// The label a capability that is not drawn yet is reported under.
fn cap_label(cap: u32) -> &'static str {
    match cap {
        g::LIGHTING => "glEnable(GL_LIGHTING)",
        g::COLOR_MATERIAL => "glEnable(GL_COLOR_MATERIAL)",
        g::POLYGON_OFFSET_FILL => "glEnable(GL_POLYGON_OFFSET_FILL)",
        g::STENCIL_TEST => "glEnable(GL_STENCIL_TEST)",
        g::COLOR_LOGIC_OP => "glEnable(GL_COLOR_LOGIC_OP)",
        g::TEXTURE_GEN_S..=g::TEXTURE_GEN_Q => "glEnable(GL_TEXTURE_GEN_*)",
        g::LIGHT0..=g::LIGHT7 => "glEnable(GL_LIGHTi)",
        _ => "glEnable(?)",
    }
}

impl Inner {
    /// True (and counted) while a display list is being compiled: the command is not executed.
    fn in_list(&mut self) -> bool {
        if self.st.compiling {
            self.unsup.swallowed_in_lists += 1;
            true
        } else {
            false
        }
    }

    // ---- capabilities and plain state ----

    pub fn c_enable(&mut self, cap: u32, on: bool) {
        if self.in_list() {
            return;
        }
        if cap == g::TEXTURE_2D && self.st.active_unit >= 2 {
            self.unsupported("a texture unit above 1");
            return;
        }
        self.st.set_cap(cap, on);
        if on && cap_needs_vk7(cap) {
            self.unsupported(cap_label(cap));
        }
    }

    pub fn c_is_enabled(&self, cap: u32) -> u8 {
        u8::from(self.st.cap(cap))
    }

    pub fn c_active_texture(&mut self, texture: u32) {
        if self.in_list() {
            return;
        }
        if !self.st.set_active_unit(texture) {
            self.unsupported("a texture unit above 1");
        }
    }

    pub fn c_client_active_texture(&mut self, texture: u32) {
        if !self.st.set_client_unit(texture) {
            self.unsupported("a texture unit above 1");
        }
    }

    pub fn c_blend_func(&mut self, src: u32, dst: u32) {
        if self.in_list() {
            return;
        }
        self.st.blend_src = src;
        self.st.blend_dst = dst;
        if blend_factor(src).is_none() || blend_factor(dst).is_none() {
            self.unsupported("a constant-colour blend factor");
        }
    }

    pub fn c_depth_func(&mut self, func: u32) {
        if !self.in_list() {
            self.st.depth_func = func;
        }
    }

    pub fn c_depth_mask(&mut self, flag: u8) {
        if !self.in_list() {
            self.st.depth_mask = flag != 0;
        }
    }

    pub fn c_color_mask(&mut self, r: u8, gr: u8, b: u8, a: u8) {
        if !self.in_list() {
            self.st.color_mask = [r != 0, gr != 0, b != 0, a != 0];
        }
    }

    pub fn c_clear_color(&mut self, r: f32, gr: f32, b: f32, a: f32) {
        if !self.in_list() {
            self.st.clear_color = [r.clamp(0.0, 1.0), gr.clamp(0.0, 1.0), b.clamp(0.0, 1.0), a.clamp(0.0, 1.0)];
        }
    }

    pub fn c_clear_depth(&mut self, d: f64) {
        if !self.in_list() {
            self.st.clear_depth = d.clamp(0.0, 1.0);
        }
    }

    pub fn c_clear(&mut self, mask: u32) {
        if !self.in_list() {
            self.clear(mask);
        }
    }

    pub fn c_cull_face(&mut self, mode: u32) {
        if !self.in_list() {
            self.st.cull_mode = mode;
        }
    }

    pub fn c_alpha_func(&mut self, func: u32, reference: f32) {
        if !self.in_list() {
            self.st.alpha_func = func;
            self.st.alpha_ref = reference.clamp(0.0, 1.0);
        }
    }

    pub fn c_shade_model(&mut self, mode: u32) {
        if self.in_list() {
            return;
        }
        self.st.shade_flat = mode == g::FLAT;
        if mode == g::FLAT {
            self.unsupported("glShadeModel(GL_FLAT)");
        }
    }

    pub fn c_color4f(&mut self, r: f32, gr: f32, b: f32, a: f32) {
        if !self.in_list() {
            self.st.color = [r, gr, b, a];
        }
    }

    pub fn c_color4ub(&mut self, r: u8, gr: u8, b: u8, a: u8) {
        if !self.in_list() {
            self.st.color = [f32::from(r) / 255.0, f32::from(gr) / 255.0, f32::from(b) / 255.0, f32::from(a) / 255.0];
        }
    }

    pub fn c_normal3f(&mut self, x: f32, y: f32, z: f32) {
        if !self.in_list() {
            self.st.normal = [x, y, z];
        }
    }

    /// `glNormal3b`: signed bytes map -128..127 to -1..1.
    pub fn c_normal3b(&mut self, x: i8, y: i8, z: i8) {
        let f = |v: i8| ((2.0 * f32::from(v) + 1.0) / 255.0).clamp(-1.0, 1.0);
        self.c_normal3f(f(x), f(y), f(z));
    }

    pub fn c_tex_coord2f(&mut self, s: f32, t: f32) {
        if !self.in_list() {
            self.st.texcoord[0] = [s, t];
        }
    }

    pub fn c_multi_tex_coord2f(&mut self, target: u32, s: f32, t: f32) {
        if self.in_list() {
            return;
        }
        match target.wrapping_sub(g::TEXTURE0) {
            u @ 0..=1 => self.st.texcoord[u as usize] = [s, t],
            _ => self.unsupported("a texture unit above 1"),
        }
    }

    pub fn c_viewport(&mut self, x: i32, y: i32, w: i32, h: i32) {
        if !self.in_list() {
            self.st.viewport = Some([x, y, w, h]);
        }
    }

    // ---- matrices ----

    pub fn c_matrix_mode(&mut self, mode: u32) {
        if !self.in_list() {
            self.st.matrix_mode = mode;
        }
    }

    fn with_stack(&mut self, f: impl FnOnce(&mut super::matrix::MatrixStack)) {
        match self.st.stack_mut() {
            Some(s) => f(s),
            None => self.unsupported("a matrix operation on a texture unit above 1"),
        }
    }

    pub fn c_load_identity(&mut self) {
        if !self.in_list() {
            self.with_stack(|s| s.load_identity());
        }
    }

    pub fn c_push_matrix(&mut self) {
        if self.in_list() {
            return;
        }
        let mut err = None;
        self.with_stack(|s| err = s.push().err());
        if err == Some(StackError::Overflow) {
            self.unsupported("glPushMatrix beyond the stack depth");
        }
    }

    pub fn c_pop_matrix(&mut self) {
        if self.in_list() {
            return;
        }
        let mut err = None;
        self.with_stack(|s| err = s.pop().err());
        if err == Some(StackError::Underflow) {
            self.unsupported("glPopMatrix on an empty stack");
        }
    }

    pub fn c_translate(&mut self, x: f32, y: f32, z: f32) {
        if !self.in_list() {
            self.with_stack(|s| s.mult(&Mat4::translate(x, y, z)));
        }
    }

    pub fn c_scale(&mut self, x: f32, y: f32, z: f32) {
        if !self.in_list() {
            self.with_stack(|s| s.mult(&Mat4::scale(x, y, z)));
        }
    }

    pub fn c_rotate(&mut self, angle: f32, x: f32, y: f32, z: f32) {
        if !self.in_list() {
            self.with_stack(|s| s.mult(&Mat4::rotate(angle, x, y, z)));
        }
    }

    pub fn c_ortho(&mut self, l: f64, r: f64, b: f64, t: f64, n: f64, f: f64) {
        if !self.in_list() {
            self.with_stack(|s| s.mult(&Mat4::ortho(l, r, b, t, n, f)));
        }
    }

    /// # Safety
    /// `m` must point to 16 floats.
    pub unsafe fn c_mult_matrix(&mut self, m: *const f32) {
        if self.in_list() || m.is_null() {
            return;
        }
        let mut a = [0.0f32; 16];
        // SAFETY: the caller's contract
        unsafe { std::ptr::copy_nonoverlapping(m, a.as_mut_ptr(), 16) };
        self.with_stack(|s| s.mult(&Mat4(a)));
    }

    // ---- fog ----

    pub fn c_fog_f(&mut self, pname: u32, v: f32) {
        if self.in_list() {
            return;
        }
        match pname {
            g::FOG_MODE => self.st.fog.mode = v as u32,
            g::FOG_DENSITY => self.st.fog.density = v,
            g::FOG_START => self.st.fog.start = v,
            g::FOG_END => self.st.fog.end = v,
            _ => {}
        }
    }

    pub fn c_fog_i(&mut self, pname: u32, v: i32) {
        if self.in_list() {
            return;
        }
        match pname {
            g::FOG_MODE => self.st.fog.mode = v as u32,
            g::FOG_DENSITY => self.st.fog.density = v as f32,
            g::FOG_START => self.st.fog.start = v as f32,
            g::FOG_END => self.st.fog.end = v as f32,
            g::FOG_DISTANCE_MODE_NV => self.st.fog.radial = v as u32 == g::EYE_RADIAL_NV,
            _ => {}
        }
    }

    /// `glFogfv` (`GL_FOG_COLOR` has four values, the rest one).
    pub fn c_fog_fv(&mut self, pname: u32, v: &[f32]) {
        if self.in_list() {
            return;
        }
        if pname == g::FOG_COLOR {
            if v.len() >= 4 {
                self.st.fog.color = [v[0], v[1], v[2], v[3]];
            }
        } else if let Some(first) = v.first() {
            self.c_fog_f(pname, *first);
        }
    }

    // ---- immediate mode ----

    pub fn c_begin(&mut self, mode: u32) {
        if self.in_list() || self.imm.active {
            return;
        }
        self.imm.begin(mode);
    }

    pub fn c_vertex(&mut self, x: f32, y: f32, z: f32) {
        if self.st.compiling {
            self.unsup.swallowed_in_lists += 1;
            return;
        }
        if self.imm.active {
            self.imm.vertex([x, y, z], &self.st);
        }
    }

    pub fn c_end(&mut self) {
        if self.in_list() || !self.imm.active {
            return;
        }
        let b = self.imm.finish();
        if !drawable_mode(b.mode) {
            self.unsupported("a line or point primitive");
        } else if b.count > 0 {
            self.draw(DrawArgs { mode: b.mode, vertices: &b.vertices, count: b.count, inputs: b.inputs, color: b.color, uv1: b.uv1 });
        }
        self.imm.recycle(b.vertices);
    }

    // ---- vertex arrays ----

    pub fn c_client_state(&mut self, array: u32, on: bool) {
        let unit = self.st.client_unit;
        let a = &mut self.st.arrays;
        match array {
            g::VERTEX_ARRAY => a.vertex.enabled = on,
            g::COLOR_ARRAY => a.color.enabled = on,
            g::NORMAL_ARRAY => a.normal.enabled = on,
            g::TEXTURE_COORD_ARRAY => match a.tex.get_mut(unit) {
                Some(t) => t.enabled = on,
                None => self.unsupported("a texture unit above 1"),
            },
            _ => self.unsupported("a client array other than vertex, colour, normal, texture coordinates"),
        }
    }

    pub fn c_vertex_pointer(&mut self, size: i32, ty: u32, stride: i32, ptr: usize) {
        let a = &mut self.st.arrays.vertex;
        (a.size, a.ty, a.stride, a.ptr) = (size, ty, stride, ptr);
    }

    pub fn c_color_pointer(&mut self, size: i32, ty: u32, stride: i32, ptr: usize) {
        let a = &mut self.st.arrays.color;
        (a.size, a.ty, a.stride, a.ptr) = (size, ty, stride, ptr);
    }

    pub fn c_normal_pointer(&mut self, ty: u32, stride: i32, ptr: usize) {
        let a = &mut self.st.arrays.normal;
        (a.size, a.ty, a.stride, a.ptr) = (3, ty, stride, ptr);
    }

    pub fn c_tex_coord_pointer(&mut self, size: i32, ty: u32, stride: i32, ptr: usize) {
        let unit = self.st.client_unit;
        match self.st.arrays.tex.get_mut(unit) {
            Some(a) => (a.size, a.ty, a.stride, a.ptr) = (size, ty, stride, ptr),
            None => self.unsupported("a texture unit above 1"),
        }
    }

    /// # Safety
    /// The arrays set with the `gl*Pointer` commands must point to at least `first + count` vertices of 32 bytes.
    pub unsafe fn c_draw_arrays(&mut self, mode: u32, first: i32, count: i32) {
        if self.in_list() {
            return;
        }
        let layout = match self.st.arrays.classify() {
            Ok(Some(l)) => l,
            Ok(None) => return,
            Err(why) => {
                self.unsupported(why);
                return;
            }
        };
        if first < 0 || count <= 0 {
            return;
        }
        let (first, count) = (first as usize, count as usize);
        // SAFETY: the caller's contract; `base` is the vertex pointer the game gave
        let src = unsafe { std::slice::from_raw_parts((layout.base + first * VERTEX_STRIDE) as *const u8, count * VERTEX_STRIDE) };
        let inputs = VertexInputs { color: layout.color, uv0: layout.uv0, uv1: layout.uv1 };
        let (color, uv1) = (self.st.color, self.st.texcoord[1]);
        self.draw(DrawArgs { mode, vertices: src, count, inputs, color, uv1 });
    }

    // ---- textures ----

    /// Hands out `n` names (textures, framebuffers, renderbuffers and queries share one counter, so a name is never two things).
    pub fn c_gen_names(&mut self, n: i32) -> Vec<u32> {
        if n <= 0 {
            return Vec::new();
        }
        let first = self.next_name;
        self.next_name += n as u32;
        (first..first + n as u32).collect()
    }

    pub fn c_gen_textures(&mut self, n: i32) -> Vec<u32> {
        let names = self.c_gen_names(n);
        if let Some(gpu) = self.gpu.as_mut() {
            for &name in &names {
                gpu.textures.insert(name, Texture::new());
            }
        }
        names
    }

    pub fn c_delete_textures(&mut self, names: &[u32]) {
        for &name in names {
            if name == 0 {
                continue;
            }
            for unit in 0..2 {
                if self.st.bound[unit] == name {
                    self.st.bound[unit] = 0;
                }
            }
            self.retire_image(name, true);
        }
    }

    pub fn c_bind_texture(&mut self, target: u32, name: u32) {
        if self.in_list() {
            return;
        }
        if target != g::TEXTURE_2D {
            self.unsupported("glBindTexture of a target other than GL_TEXTURE_2D");
            return;
        }
        let unit = self.st.active_unit;
        if unit >= 2 {
            self.unsupported("a texture unit above 1");
            return;
        }
        self.st.bound[unit] = name;
        if name != 0 {
            if let Some(gpu) = self.gpu.as_mut() {
                gpu.textures.entry(name).or_default();
            }
        }
    }

    /// The texture bound on the active unit, if it is one the emulator tracks.
    fn bound_texture(&self) -> Option<u32> {
        match self.st.bound.get(self.st.active_unit) {
            Some(&n) if n != 0 => Some(n),
            _ => None,
        }
    }

    pub fn c_tex_parameter(&mut self, target: u32, pname: u32, value: i64) {
        if self.in_list() {
            return;
        }
        if target != g::TEXTURE_2D {
            self.unsupported("glTexParameter of a target other than GL_TEXTURE_2D");
            return;
        }
        let Some(name) = self.bound_texture() else { return };
        let Some(gpu) = self.gpu.as_mut() else { return };
        let t = gpu.textures.entry(name).or_default();
        // (the other parameters - max level, lod bias, border colour - change nothing the emulator samples)
        t.params.set(pname, value as u32);
    }

    pub fn c_pixel_store(&mut self, pname: u32, v: i32) {
        match pname {
            g::UNPACK_ALIGNMENT => self.st.unpack_alignment = v,
            g::UNPACK_ROW_LENGTH => self.st.unpack_row_length = v,
            g::PACK_ALIGNMENT => self.st.pack_alignment = v,
            g::UNPACK_SKIP_ROWS | g::UNPACK_SKIP_PIXELS if v != 0 => self.unsupported("glPixelStorei with a skip of rows or pixels"),
            _ => {}
        }
    }

    /// The rows an upload reads, as a slice of client memory (`None` for a null pointer).
    ///
    /// # Safety
    /// `pixels` must point to an image of the size and format the arguments say.
    unsafe fn upload_source<'a>(&self, w: i32, h: i32, kind: Source, pixels: *const std::ffi::c_void) -> Option<(&'a [u8], usize)> {
        if pixels.is_null() {
            return None;
        }
        let stride = source_row_stride(w as usize, kind.bytes_per_pixel(), self.st.unpack_row_length, self.st.unpack_alignment);
        let len = source_len(w as usize, h as usize, kind.bytes_per_pixel(), stride);
        // SAFETY: the caller's contract
        Some((unsafe { std::slice::from_raw_parts(pixels as *const u8, len) }, stride))
    }

    /// `glTexImage2D`: level 0 of the texture bound on the active unit; no data means zeros.
    ///
    /// # Safety
    /// `pixels` is null or points to the image the other arguments describe.
    #[allow(clippy::too_many_arguments)]
    pub unsafe fn c_tex_image2d(&mut self, target: u32, level: i32, w: i32, h: i32, border: i32, format: u32, ty: u32, pixels: *const std::ffi::c_void) {
        if self.in_list() {
            return;
        }
        if target != g::TEXTURE_2D {
            self.unsupported("glTexImage2D of a target other than GL_TEXTURE_2D");
            return;
        }
        if level != 0 {
            self.unsupported("a mipmap level of glTexImage2D");
            return;
        }
        let Some(name) = self.bound_texture() else { return };
        let max = self.gpu.as_ref().map_or(16384, |g| g.max_image_dimension as i32);
        if w <= 0 || h <= 0 || w > max || h > max || border != 0 {
            self.unsupported("a glTexImage2D size the device cannot hold");
            return;
        }
        let kind = Source::of(format, ty);
        if kind.is_none() && !pixels.is_null() {
            self.unsupported("a glTexImage2D pixel format other than RGBA, BGRA, RGB, BGR bytes");
            return;
        }
        // a new image unless the texture already has one of this size (then its descriptor sets stay valid)
        let same = self.gpu.as_ref().and_then(|g| g.textures.get(&name)).and_then(|t| t.image.as_ref()).is_some_and(|i| i.width == w as u32 && i.height == h as u32);
        if !same {
            self.retire_image(name, false);
            let Some(gpu) = self.gpu.as_mut() else { return };
            match gpu.new_image(w as u32, h as u32) {
                Ok(img) => gpu.textures.entry(name).or_default().image = Some(img),
                Err(e) => {
                    self.unsup.error("creating a texture", &e);
                    return;
                }
            }
        }
        let data = match kind {
            // SAFETY: the caller's contract
            Some(k) => match unsafe { self.upload_source(w, h, k, pixels) } {
                Some((src, stride)) => TexData::Pixels { kind: k, src, stride },
                None => TexData::Zero,
            },
            None => TexData::Zero,
        };
        self.write_texture(name, (0, 0, w as u32, h as u32), data);
    }

    /// `glTexSubImage2D`.
    ///
    /// # Safety
    /// `pixels` points to the image the other arguments describe.
    #[allow(clippy::too_many_arguments)]
    pub unsafe fn c_tex_sub_image2d(&mut self, target: u32, level: i32, x: i32, y: i32, w: i32, h: i32, format: u32, ty: u32, pixels: *const std::ffi::c_void) {
        if self.in_list() {
            return;
        }
        if target != g::TEXTURE_2D {
            self.unsupported("glTexSubImage2D of a target other than GL_TEXTURE_2D");
            return;
        }
        if level != 0 {
            self.unsupported("a mipmap level of glTexSubImage2D");
            return;
        }
        let Some(name) = self.bound_texture() else { return };
        let Some(kind) = Source::of(format, ty) else {
            self.unsupported("a glTexSubImage2D pixel format other than RGBA, BGRA, RGB, BGR bytes");
            return;
        };
        if w <= 0 || h <= 0 || pixels.is_null() {
            return;
        }
        let Some(img) = self.gpu.as_ref().and_then(|g| g.textures.get(&name)).and_then(|t| t.image.as_ref()) else {
            return;
        };
        if x < 0 || y < 0 || (x + w) as u32 > img.width || (y + h) as u32 > img.height {
            self.unsupported("a glTexSubImage2D outside its texture");
            return;
        }
        // SAFETY: the caller's contract
        let Some((src, stride)) = (unsafe { self.upload_source(w, h, kind, pixels) }) else { return };
        self.write_texture(name, (x as u32, y as u32, w as u32, h as u32), TexData::Pixels { kind, src, stride });
    }

    // ---- display lists ----

    pub fn c_gen_lists(&mut self, range: i32) -> u32 {
        if range <= 0 {
            return 0;
        }
        let first = self.next_list;
        self.next_list += range as u32;
        first
    }

    pub fn c_new_list(&mut self, mode: u32) {
        if self.st.compiling {
            // (a nested glNewList is a GL error: nothing changes)
            return;
        }
        if mode == g::COMPILE_AND_EXECUTE {
            self.unsupported("glNewList(GL_COMPILE_AND_EXECUTE)");
        }
        self.st.compiling = true;
    }

    pub fn c_end_list(&mut self) {
        self.st.compiling = false;
    }

    // ---- reads ----

    /// The values of a state query as `f64`s (`None`: a parameter the emulator does not hold).
    pub fn c_get(&self, pname: u32) -> Option<Vec<f64>> {
        let st = &self.st;
        let bits = |b: bool| f64::from(u8::from(b));
        let mat = |m: &Mat4| m.0.iter().map(|v| f64::from(*v)).collect::<Vec<_>>();
        Some(match pname {
            g::MODELVIEW_MATRIX => mat(st.modelview.top()),
            g::PROJECTION_MATRIX => mat(st.projection.top()),
            g::TEXTURE_MATRIX => mat(st.texture.get(st.active_unit).map_or(&Mat4::IDENTITY, |s| s.top())),
            g::CURRENT_COLOR => st.color.iter().map(|v| f64::from(*v)).collect(),
            g::CURRENT_NORMAL => st.normal.iter().map(|v| f64::from(*v)).collect(),
            g::CURRENT_TEXTURE_COORDS => {
                let t = st.texcoord.get(st.client_unit).copied().unwrap_or([0.0; 2]);
                vec![f64::from(t[0]), f64::from(t[1]), 0.0, 1.0]
            }
            g::COLOR_CLEAR_VALUE => st.clear_color.iter().map(|v| f64::from(*v)).collect(),
            g::DEPTH_CLEAR_VALUE => vec![st.clear_depth],
            g::FOG_COLOR => st.fog.color.iter().map(|v| f64::from(*v)).collect(),
            g::VIEWPORT | g::SCISSOR_BOX => {
                let whole = match &self.frame {
                    Some(f) => [0, 0, f.ctx.extent.width as i32, f.ctx.extent.height as i32],
                    None => [0; 4],
                };
                let v = st.viewport.unwrap_or(whole);
                v.iter().map(|x| f64::from(*x)).collect()
            }
            g::DEPTH_RANGE => vec![0.0, 1.0],
            g::COLOR_WRITEMASK => st.color_mask.iter().map(|b| bits(*b)).collect(),
            g::DEPTH_WRITEMASK => vec![bits(st.depth_mask)],
            g::DEPTH_FUNC => vec![f64::from(st.depth_func)],
            g::BLEND_SRC => vec![f64::from(st.blend_src)],
            g::BLEND_DST => vec![f64::from(st.blend_dst)],
            g::CULL_FACE_MODE => vec![f64::from(st.cull_mode)],
            g::ALPHA_TEST_FUNC => vec![f64::from(st.alpha_func)],
            g::ALPHA_TEST_REF => vec![f64::from(st.alpha_ref)],
            g::MATRIX_MODE => vec![f64::from(st.matrix_mode)],
            g::ACTIVE_TEXTURE => vec![f64::from(g::TEXTURE0 + st.active_unit as u32)],
            g::CLIENT_ACTIVE_TEXTURE => vec![f64::from(g::TEXTURE0 + st.client_unit as u32)],
            g::TEXTURE_BINDING_2D => vec![f64::from(st.bound.get(st.active_unit).copied().unwrap_or(0))],
            _ => return None,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::super::Emu;
    use super::*;

    fn emu() -> Emu {
        Emu::detached()
    }

    fn with<R>(e: &Emu, f: impl FnOnce(&mut Inner) -> R) -> R {
        e.run(|| 0, f)
    }

    #[test]
    fn a_translate_inside_push_and_pop_leaves_the_matrix() {
        let e = emu();
        with(&e, |i| {
            i.c_translate(1.0, 2.0, 3.0);
            i.c_push_matrix();
            i.c_scale(2.0, 2.0, 2.0);
            let m = i.c_get(g::MODELVIEW_MATRIX).unwrap();
            assert_eq!(m[0], 2.0);
            assert_eq!(m[12], 1.0);
            i.c_pop_matrix();
            let m = i.c_get(g::MODELVIEW_MATRIX).unwrap();
            assert_eq!(m[0], 1.0);
            assert_eq!(m[13], 2.0);
        });
    }

    #[test]
    fn the_matrix_mode_selects_the_stack_that_get_reports() {
        let e = emu();
        with(&e, |i| {
            i.c_matrix_mode(g::PROJECTION);
            i.c_ortho(0.0, 854.0, 480.0, 0.0, 1000.0, 3000.0);
            i.c_matrix_mode(g::MODELVIEW);
            i.c_load_identity();
            i.c_translate(0.0, 0.0, -2000.0);
            let p = i.c_get(g::PROJECTION_MATRIX).unwrap();
            assert!((p[0] - 2.0 / 854.0).abs() < 1e-7);
            assert_eq!(p[5] as f32, -2.0 / 480.0);
            let mv = i.c_get(g::MODELVIEW_MATRIX).unwrap();
            assert_eq!(mv[14], -2000.0);
            // the texture matrix of the active unit
            i.c_matrix_mode(g::TEXTURE);
            i.c_active_texture(g::TEXTURE1);
            i.c_scale(0.5, 0.5, 0.5);
            assert_eq!(i.c_get(g::TEXTURE_MATRIX).unwrap()[0], 0.5);
            i.c_active_texture(g::TEXTURE0);
            assert_eq!(i.c_get(g::TEXTURE_MATRIX).unwrap()[0], 1.0);
        });
    }

    #[test]
    fn a_pop_with_nothing_to_pop_is_counted_not_a_panic() {
        let e = emu();
        with(&e, |i| {
            i.c_pop_matrix();
            assert_eq!(i.unsup.count("glPopMatrix on an empty stack"), 1);
            for _ in 0..40 {
                i.c_push_matrix();
            }
            assert!(i.unsup.count("glPushMatrix beyond the stack depth") > 0);
        });
    }

    #[test]
    fn enable_disable_and_is_enabled() {
        let e = emu();
        with(&e, |i| {
            assert_eq!(i.c_is_enabled(g::BLEND), 0);
            i.c_enable(g::BLEND, true);
            i.c_enable(g::CULL_FACE, true);
            assert_eq!(i.c_is_enabled(g::BLEND), 1);
            i.c_enable(g::BLEND, false);
            assert_eq!(i.c_is_enabled(g::BLEND), 0);
            assert_eq!(i.c_is_enabled(g::CULL_FACE), 1);
            // lighting is tracked, and reported as not drawn
            i.c_enable(g::LIGHTING, true);
            assert_eq!(i.c_is_enabled(g::LIGHTING), 1);
            assert_eq!(i.unsup.count("glEnable(GL_LIGHTING)"), 1);
            i.c_enable(g::LIGHTING, false);
            assert_eq!(i.unsup.count("glEnable(GL_LIGHTING)"), 1);
        });
    }

    #[test]
    fn the_commands_inside_a_display_list_are_swallowed() {
        let e = emu();
        with(&e, |i| {
            i.c_new_list(g::COMPILE);
            i.c_translate(5.0, 0.0, 0.0);
            i.c_enable(g::BLEND, true);
            i.c_color4f(0.0, 1.0, 0.0, 1.0);
            i.c_begin(g::QUADS);
            i.c_vertex(0.0, 0.0, 0.0);
            i.c_end();
            i.c_end_list();
            assert_eq!(i.unsup.swallowed_in_lists, 6);
            assert_eq!(i.c_get(g::MODELVIEW_MATRIX).unwrap()[12], 0.0);
            assert_eq!(i.c_is_enabled(g::BLEND), 0);
            assert_eq!(i.st.color, [1.0; 4]);
            // after glEndList the commands act again
            i.c_translate(5.0, 0.0, 0.0);
            assert_eq!(i.c_get(g::MODELVIEW_MATRIX).unwrap()[12], 5.0);
        });
    }

    #[test]
    fn client_array_state_and_pixel_storage_are_not_compiled_into_lists() {
        let e = emu();
        with(&e, |i| {
            i.c_new_list(g::COMPILE);
            i.c_client_state(g::VERTEX_ARRAY, true);
            i.c_vertex_pointer(3, g::FLOAT, 32, 0x1000);
            i.c_pixel_store(g::UNPACK_ALIGNMENT, 1);
            assert_eq!(i.unsup.swallowed_in_lists, 0);
            assert!(i.st.arrays.vertex.enabled);
            assert_eq!(i.st.unpack_alignment, 1);
            // and a draw of those arrays inside the list is swallowed
            unsafe { i.c_draw_arrays(g::QUADS, 0, 4) };
            assert_eq!(i.unsup.swallowed_in_lists, 1);
            i.c_end_list();
        });
    }

    #[test]
    fn a_nested_new_list_and_compile_and_execute_are_handled() {
        let e = emu();
        with(&e, |i| {
            i.c_new_list(g::COMPILE_AND_EXECUTE);
            assert_eq!(i.unsup.count("glNewList(GL_COMPILE_AND_EXECUTE)"), 1);
            assert!(i.st.compiling);
            i.c_new_list(g::COMPILE);
            i.c_end_list();
            assert!(!i.st.compiling);
        });
    }

    #[test]
    fn names_are_unique_across_the_generators() {
        let e = emu();
        with(&e, |i| {
            assert_eq!(i.c_gen_textures(3), vec![1, 2, 3]);
            assert_eq!(i.c_gen_names(2), vec![4, 5]);
            assert_eq!(i.c_gen_names(0), Vec::<u32>::new());
            assert_eq!(i.c_gen_names(-1), Vec::<u32>::new());
            assert_eq!(i.c_gen_textures(1), vec![6]);
            assert_eq!(i.c_gen_lists(4), 1);
            assert_eq!(i.c_gen_lists(1), 5);
            assert_eq!(i.c_gen_lists(0), 0);
            assert_eq!(i.c_gen_lists(-3), 0);
            assert_eq!(i.c_gen_lists(2), 6);
        });
    }

    #[test]
    fn binding_follows_the_active_unit_and_deleting_unbinds() {
        let e = emu();
        with(&e, |i| {
            i.c_bind_texture(g::TEXTURE_2D, 7);
            i.c_active_texture(g::TEXTURE1);
            i.c_bind_texture(g::TEXTURE_2D, 9);
            assert_eq!(i.st.bound, [7, 9]);
            assert_eq!(i.c_get(g::TEXTURE_BINDING_2D).unwrap(), vec![9.0]);
            i.c_delete_textures(&[9, 0]);
            assert_eq!(i.st.bound, [7, 0]);
            i.c_bind_texture(0x8513, 3);
            assert_eq!(i.unsup.count("glBindTexture of a target other than GL_TEXTURE_2D"), 1);
        });
    }

    #[test]
    fn a_unit_above_one_is_refused_without_touching_unit_zero() {
        let e = emu();
        with(&e, |i| {
            i.c_bind_texture(g::TEXTURE_2D, 5);
            i.c_active_texture(g::TEXTURE0 + 2);
            i.c_bind_texture(g::TEXTURE_2D, 8);
            i.c_multi_tex_coord2f(g::TEXTURE0 + 3, 1.0, 1.0);
            assert_eq!(i.st.bound, [5, 0]);
            assert_eq!(i.unsup.count("a texture unit above 1"), 3);
        });
    }

    #[test]
    fn fog_commands_fill_the_fog_state() {
        let e = emu();
        with(&e, |i| {
            i.c_fog_i(g::FOG_MODE, g::LINEAR as i32);
            i.c_fog_f(g::FOG_START, 50.0);
            i.c_fog_f(g::FOG_END, 100.0);
            i.c_fog_f(g::FOG_DENSITY, 0.25);
            i.c_fog_fv(g::FOG_COLOR, &[0.5, 0.6, 0.7, 1.0]);
            i.c_fog_i(g::FOG_DISTANCE_MODE_NV, g::EYE_RADIAL_NV as i32);
            assert_eq!(i.st.fog.mode, g::LINEAR);
            assert_eq!((i.st.fog.start, i.st.fog.end, i.st.fog.density), (50.0, 100.0, 0.25));
            assert_eq!(i.st.fog.color, [0.5, 0.6, 0.7, 1.0]);
            assert!(i.st.fog.radial);
            i.c_fog_i(g::FOG_DISTANCE_MODE_NV, 0);
            assert!(!i.st.fog.radial);
            // a one-value glFogfv
            i.c_fog_fv(g::FOG_END, &[200.0]);
            assert_eq!(i.st.fog.end, 200.0);
            // a short colour array is ignored
            i.c_fog_fv(g::FOG_COLOR, &[1.0]);
            assert_eq!(i.st.fog.color, [0.5, 0.6, 0.7, 1.0]);
        });
    }

    #[test]
    fn colours_and_normals_convert_like_gl() {
        let e = emu();
        with(&e, |i| {
            i.c_color4ub(255, 0, 51, 255);
            assert_eq!(i.st.color, [1.0, 0.0, 0.2, 1.0]);
            i.c_normal3b(127, -128, 0);
            assert_eq!(i.st.normal[0], 1.0);
            assert_eq!(i.st.normal[1], -1.0);
            assert!((i.st.normal[2] - 1.0 / 255.0).abs() < 1e-6);
            i.c_clear_color(2.0, -1.0, 0.5, 1.0);
            assert_eq!(i.st.clear_color, [1.0, 0.0, 0.5, 1.0]);
            i.c_clear_depth(5.0);
            assert_eq!(i.st.clear_depth, 1.0);
            i.c_alpha_func(g::GREATER, 0.1);
            assert_eq!((i.st.alpha_func, i.st.alpha_ref), (g::GREATER, 0.1));
        });
    }

    #[test]
    fn immediate_mode_without_a_frame_draws_nothing_and_does_not_panic() {
        let e = emu();
        with(&e, |i| {
            i.c_begin(g::QUADS);
            for k in 0..4 {
                i.c_vertex(k as f32, 0.0, 0.0);
            }
            i.c_end();
            assert_eq!(i.unsup.dropped_without_frame, 1, "a draw with no frame is counted");
            // a nested glBegin is ignored, a glEnd without glBegin too
            i.c_begin(g::QUADS);
            i.c_begin(g::TRIANGLES);
            i.c_end();
            i.c_end();
            i.c_vertex(0.0, 0.0, 0.0);
            // lines are counted, not drawn
            i.c_begin(g::LINES);
            i.c_vertex(0.0, 0.0, 0.0);
            i.c_vertex(1.0, 0.0, 0.0);
            i.c_end();
            assert_eq!(i.unsup.count("a line or point primitive"), 1);
        });
    }

    #[test]
    fn draw_arrays_with_arrays_that_are_not_the_tesselators_is_reported() {
        let e = emu();
        with(&e, |i| {
            i.c_client_state(g::VERTEX_ARRAY, true);
            i.c_vertex_pointer(3, g::FLOAT, 12, 0x1000);
            unsafe { i.c_draw_arrays(g::QUADS, 0, 4) };
            assert_eq!(i.unsup.count("a vertex array that is not 3 floats at stride 32"), 1);
            // no vertex array: nothing, not even a report
            i.c_client_state(g::VERTEX_ARRAY, false);
            unsafe { i.c_draw_arrays(g::QUADS, 0, 4) };
            assert_eq!(i.unsup.total(), 1);
        });
    }

    #[test]
    fn client_arrays_follow_the_client_active_unit() {
        let e = emu();
        with(&e, |i| {
            i.c_tex_coord_pointer(2, g::FLOAT, 32, 0x2000 + 12);
            i.c_client_state(g::TEXTURE_COORD_ARRAY, true);
            i.c_client_active_texture(g::TEXTURE1);
            i.c_tex_coord_pointer(2, g::SHORT, 32, 0x2000 + 28);
            i.c_client_state(g::TEXTURE_COORD_ARRAY, true);
            i.c_client_active_texture(g::TEXTURE0);
            i.c_client_state(g::TEXTURE_COORD_ARRAY, false);
            assert!(!i.st.arrays.tex[0].enabled && i.st.arrays.tex[1].enabled);
            assert_eq!(i.st.arrays.tex[0].ty, g::FLOAT);
            assert_eq!(i.st.arrays.tex[1].ty, g::SHORT);
            i.c_client_state(0x8077, true);
            assert_eq!(i.unsup.count("a client array other than vertex, colour, normal, texture coordinates"), 1);
        });
    }

    #[test]
    fn get_answers_from_the_state() {
        let e = emu();
        with(&e, |i| {
            i.c_viewport(10, 20, 640, 480);
            assert_eq!(i.c_get(g::VIEWPORT).unwrap(), vec![10.0, 20.0, 640.0, 480.0]);
            i.c_color_mask(1, 1, 1, 0);
            assert_eq!(i.c_get(g::COLOR_WRITEMASK).unwrap(), vec![1.0, 1.0, 1.0, 0.0]);
            i.c_depth_mask(0);
            assert_eq!(i.c_get(g::DEPTH_WRITEMASK).unwrap(), vec![0.0]);
            i.c_normal3f(0.0, 1.0, 0.0);
            assert_eq!(i.c_get(g::CURRENT_NORMAL).unwrap(), vec![0.0, 1.0, 0.0]);
            i.c_tex_coord2f(0.25, 0.5);
            assert_eq!(i.c_get(g::CURRENT_TEXTURE_COORDS).unwrap(), vec![0.25, 0.5, 0.0, 1.0]);
            i.c_active_texture(g::TEXTURE1);
            assert_eq!(i.c_get(g::ACTIVE_TEXTURE).unwrap(), vec![f64::from(g::TEXTURE1)]);
            assert!(i.c_get(0x1234).is_none());
        });
    }

    #[test]
    fn pixel_store_tracks_the_alignment_and_row_length() {
        let e = emu();
        with(&e, |i| {
            i.c_pixel_store(g::UNPACK_ALIGNMENT, 1);
            i.c_pixel_store(g::UNPACK_ROW_LENGTH, 64);
            i.c_pixel_store(g::PACK_ALIGNMENT, 8);
            assert_eq!((i.st.unpack_alignment, i.st.unpack_row_length, i.st.pack_alignment), (1, 64, 8));
            i.c_pixel_store(g::UNPACK_SKIP_ROWS, 0);
            assert_eq!(i.unsup.total(), 0);
            i.c_pixel_store(g::UNPACK_SKIP_PIXELS, 3);
            assert_eq!(i.unsup.total(), 1);
        });
    }

    #[test]
    fn a_detached_emulator_ignores_texture_uploads_without_crashing() {
        let e = emu();
        with(&e, |i| {
            let px = [1u8, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16];
            i.c_bind_texture(g::TEXTURE_2D, 1);
            unsafe { i.c_tex_image2d(g::TEXTURE_2D, 0, 2, 2, 0, g::RGBA, g::UNSIGNED_BYTE, px.as_ptr() as *const _) };
            unsafe { i.c_tex_sub_image2d(g::TEXTURE_2D, 0, 0, 0, 2, 2, g::RGBA, g::UNSIGNED_BYTE, px.as_ptr() as *const _) };
            // a mipmap level and a bad format are reported
            unsafe { i.c_tex_image2d(g::TEXTURE_2D, 1, 1, 1, 0, g::RGBA, g::UNSIGNED_BYTE, px.as_ptr() as *const _) };
            unsafe { i.c_tex_image2d(g::TEXTURE_2D, 0, 2, 2, 0, g::LUMINANCE, g::UNSIGNED_BYTE, px.as_ptr() as *const _) };
            assert_eq!(i.unsup.count("a mipmap level of glTexImage2D"), 1);
            assert_eq!(i.unsup.count("a glTexImage2D pixel format other than RGBA, BGRA, RGB, BGR bytes"), 1);
            // no data is allowed for any format (the texture is just allocated)
            unsafe { i.c_tex_image2d(g::TEXTURE_2D, 0, 2, 2, 0, g::LUMINANCE, g::UNSIGNED_BYTE, std::ptr::null()) };
            assert_eq!(i.unsup.total(), 2);
        });
    }

    #[test]
    fn tex_parameters_without_a_bound_texture_do_nothing() {
        let e = emu();
        with(&e, |i| {
            i.c_tex_parameter(g::TEXTURE_2D, g::TEXTURE_MIN_FILTER, i64::from(g::NEAREST));
            i.c_tex_parameter(0x8513, g::TEXTURE_MIN_FILTER, 0);
            assert_eq!(i.unsup.count("glTexParameter of a target other than GL_TEXTURE_2D"), 1);
        });
    }

    #[test]
    fn shade_model_flat_is_reported_smooth_is_not() {
        let e = emu();
        with(&e, |i| {
            i.c_shade_model(g::SMOOTH);
            assert_eq!(i.unsup.total(), 0);
            i.c_shade_model(g::FLAT);
            assert_eq!(i.unsup.count("glShadeModel(GL_FLAT)"), 1);
            assert!(i.st.shade_flat);
        });
    }

    #[test]
    fn blend_func_with_a_constant_colour_factor_is_reported() {
        let e = emu();
        with(&e, |i| {
            i.c_blend_func(g::SRC_ALPHA, g::ONE_MINUS_SRC_ALPHA);
            assert_eq!(i.unsup.total(), 0);
            i.c_blend_func(0x8001, g::ONE);
            assert_eq!(i.unsup.count("a constant-colour blend factor"), 1);
        });
    }

    #[test]
    fn mult_matrix_post_multiplies_the_top() {
        let e = emu();
        with(&e, |i| {
            i.c_translate(1.0, 0.0, 0.0);
            let m = Mat4::scale(3.0, 3.0, 3.0);
            unsafe { i.c_mult_matrix(m.0.as_ptr()) };
            let top = i.c_get(g::MODELVIEW_MATRIX).unwrap();
            assert_eq!(top[0], 3.0);
            assert_eq!(top[12], 1.0);
            unsafe { i.c_mult_matrix(std::ptr::null()) };
        });
    }
}

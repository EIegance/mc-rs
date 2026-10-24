//! What each GL command means to the emulator. `api.rs` forwards every `GlApi` method here; the state they change is `GlState`, the draws,
//! clears and uploads go to `rec.rs`. Commands between `glNewList` and `glEndList` are recorded into the list (`list.rs`) instead of executed,
//! except the ones GL does not compile into lists (names, queries, client-array state, pixel storage, reads); `glCallList` replays them through
//! these same functions.

use super::glenum as g;
use super::list::{self, Batch, Compiling, DisplayList, Op};
use super::matrix::{Mat4, StackError};
use super::pipeline::blend_factor;
use super::rec::{DrawArgs, TexData};
use super::state::{cap_bit, cap_not_drawn, VertexInputs, VERTEX_STRIDE};
use super::texture::{source_len, source_row_stride, Source, Texture};
use super::Inner;

/// Inside `glNewList .. glEndList` a command is recorded, not executed.
macro_rules! record {
    ($s:ident, $op:expr) => {
        if $s.comp.is_some() {
            $s.record($op);
            return;
        }
    };
}

impl Inner {
    /// Appends a command to the list being compiled.
    fn record(&mut self, op: Op) {
        if let Some(c) = self.comp.as_mut() {
            c.push(op);
        }
    }

    /// True (and counted) while a display list is being compiled, for a command a list cannot hold here: it is dropped.
    fn swallow(&mut self) -> bool {
        if self.comp.is_some() {
            self.unsup.swallowed_in_lists += 1;
            true
        } else {
            false
        }
    }

    // ---- capabilities and plain state ----

    pub fn c_enable(&mut self, cap: u32, on: bool) {
        record!(self, Op::Enable(cap, on));
        if cap == g::TEXTURE_2D && self.st.active_unit >= 2 {
            self.unsupported("a texture unit above 1");
            return;
        }
        if matches!(cap, g::TEXTURE_GEN_S..=g::TEXTURE_GEN_Q) && self.st.active_unit != 0 {
            self.unsupported("glTexGen on a texture unit other than 0");
            return;
        }
        self.st.set_cap(cap, on);
        if on {
            if cap == g::COLOR_MATERIAL {
                // (the tracked material parameters take the current colour when the capability is turned on)
                let c = self.st.color;
                self.st.light.track_color(c);
            }
            if let Some(what) = cap_not_drawn(cap) {
                self.unsupported(what);
            }
        }
    }

    /// Whether `glEnable(cap)` (`on`) / `glDisable(cap)` sets what is set already and does nothing else: a capability the state keeps, on a
    /// texture unit the emulator has, that is not `GL_COLOR_MATERIAL` (turning it on copies the colour into the material each time) and not
    /// one counted as not drawn.
    pub fn enable_is_noop(&self, cap: u32, on: bool) -> bool {
        let known = if cap == g::TEXTURE_2D {
            self.st.active_unit < 2
        } else {
            cap_bit(cap).is_some() && !(matches!(cap, g::TEXTURE_GEN_S..=g::TEXTURE_GEN_Q) && self.st.active_unit != 0)
        };
        known && cap != g::COLOR_MATERIAL && cap_not_drawn(cap).is_none() && self.st.cap(cap) == on
    }

    pub fn c_is_enabled(&self, cap: u32) -> u8 {
        u8::from(self.st.cap(cap))
    }

    pub fn c_active_texture(&mut self, texture: u32) {
        record!(self, Op::ActiveTexture(texture));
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
        record!(self, Op::BlendFunc(src, dst));
        self.st.blend_src = src;
        self.st.blend_dst = dst;
        if blend_factor(src).is_none() || blend_factor(dst).is_none() {
            self.unsupported("a constant-colour blend factor");
        }
    }

    pub fn c_depth_func(&mut self, func: u32) {
        record!(self, Op::DepthFunc(func));
        self.st.depth_func = func;
    }

    pub fn c_depth_mask(&mut self, flag: u8) {
        record!(self, Op::DepthMask(flag != 0));
        self.st.depth_mask = flag != 0;
    }

    pub fn c_color_mask(&mut self, r: u8, gr: u8, b: u8, a: u8) {
        let m = [r != 0, gr != 0, b != 0, a != 0];
        record!(self, Op::ColorMask(m));
        self.st.color_mask = m;
    }

    pub fn c_clear_color(&mut self, r: f32, gr: f32, b: f32, a: f32) {
        record!(self, Op::ClearColor([r, gr, b, a]));
        self.st.clear_color = [r.clamp(0.0, 1.0), gr.clamp(0.0, 1.0), b.clamp(0.0, 1.0), a.clamp(0.0, 1.0)];
    }

    pub fn c_clear_depth(&mut self, d: f64) {
        record!(self, Op::ClearDepth(d));
        self.st.clear_depth = d.clamp(0.0, 1.0);
    }

    pub fn c_clear(&mut self, mask: u32) {
        record!(self, Op::Clear(mask));
        self.clear(mask);
    }

    pub fn c_cull_face(&mut self, mode: u32) {
        record!(self, Op::CullFace(mode));
        self.st.cull_mode = mode;
    }

    pub fn c_alpha_func(&mut self, func: u32, reference: f32) {
        record!(self, Op::AlphaFunc(func, reference));
        self.st.alpha_func = func;
        self.st.alpha_ref = reference.clamp(0.0, 1.0);
    }

    pub fn c_shade_model(&mut self, mode: u32) {
        record!(self, Op::ShadeModel(mode));
        self.st.shade_flat = mode == g::FLAT;
    }

    pub fn c_color4f(&mut self, r: f32, gr: f32, b: f32, a: f32) {
        let c = [r, gr, b, a];
        if let Some(comp) = self.comp.as_mut() {
            comp.cur.color = Some(c);
            comp.push(Op::Color(c));
            return;
        }
        self.st.color = c;
        // (the material follows the colour while `GL_COLOR_MATERIAL` is on, and keeps the last value after it is turned off)
        if self.st.cap(g::COLOR_MATERIAL) {
            self.st.light.track_color(c);
        }
    }

    pub fn c_color4ub(&mut self, r: u8, gr: u8, b: u8, a: u8) {
        self.c_color4f(f32::from(r) / 255.0, f32::from(gr) / 255.0, f32::from(b) / 255.0, f32::from(a) / 255.0);
    }

    pub fn c_normal3f(&mut self, x: f32, y: f32, z: f32) {
        if let Some(comp) = self.comp.as_mut() {
            comp.cur.normal = Some([x, y, z]);
            comp.push(Op::Normal([x, y, z]));
            return;
        }
        self.st.normal = [x, y, z];
    }

    /// `glNormal3b`: signed bytes map -128..127 to -1..1.
    pub fn c_normal3b(&mut self, x: i8, y: i8, z: i8) {
        let f = |v: i8| ((2.0 * f32::from(v) + 1.0) / 255.0).clamp(-1.0, 1.0);
        self.c_normal3f(f(x), f(y), f(z));
    }

    pub fn c_tex_coord2f(&mut self, s: f32, t: f32) {
        if let Some(comp) = self.comp.as_mut() {
            comp.cur.uv0 = Some([s, t]);
            comp.push(Op::TexCoord([s, t]));
            return;
        }
        self.st.texcoord[0] = [s, t];
    }

    pub fn c_multi_tex_coord2f(&mut self, target: u32, s: f32, t: f32) {
        if let Some(comp) = self.comp.as_mut() {
            match target.wrapping_sub(g::TEXTURE0) {
                0 => comp.cur.uv0 = Some([s, t]),
                1 => comp.cur.uv1 = Some([s, t]),
                _ => {}
            }
            comp.push(Op::MultiTexCoord(target, [s, t]));
            return;
        }
        match target.wrapping_sub(g::TEXTURE0) {
            u @ 0..=1 => self.st.texcoord[u as usize] = [s, t],
            _ => self.unsupported("a texture unit above 1"),
        }
    }

    pub fn c_viewport(&mut self, x: i32, y: i32, w: i32, h: i32) {
        record!(self, Op::Viewport([x, y, w, h]));
        self.st.viewport = Some([x, y, w, h]);
    }

    // ---- lighting, texgen, polygon offset, lines, logic op ----

    /// `glLightfv` (`v` holds the values the parameter has, padded with zeros).
    pub fn c_light(&mut self, light: u32, pname: u32, v: [f32; 4]) {
        record!(self, Op::Light(light, pname, v));
        let mv = *self.st.modelview.top();
        if !self.st.light.set_light(light, pname, v, &mv) {
            self.unsupported("a glLight parameter other than ambient, diffuse, specular, position");
        }
    }

    /// `glLightModelfv`.
    pub fn c_light_model(&mut self, pname: u32, v: [f32; 4]) {
        record!(self, Op::LightModel(pname, v));
        match pname {
            g::LIGHT_MODEL_AMBIENT => self.st.light.model_ambient = v,
            g::LIGHT_MODEL_TWO_SIDE | g::LIGHT_MODEL_LOCAL_VIEWER if v[0] != 0.0 => self.unsupported("two-sided lighting or a local viewer"),
            _ => {}
        }
    }

    pub fn c_color_material(&mut self, face: u32, mode: u32) {
        record!(self, Op::ColorMaterial(face, mode));
        self.st.light.cm_face = face;
        self.st.light.cm_mode = mode;
        if self.st.cap(g::COLOR_MATERIAL) {
            let c = self.st.color;
            self.st.light.track_color(c);
        }
    }

    pub fn c_tex_geni(&mut self, coord: u32, pname: u32, param: i32) {
        record!(self, Op::TexGeni(coord, pname, param));
        if self.st.active_unit != 0 {
            self.unsupported("glTexGen on a texture unit other than 0");
        } else if pname == g::TEXTURE_GEN_MODE && !self.st.texgen.set_mode(coord, param as u32) {
            self.unsupported("a glTexGen mode other than GL_EYE_LINEAR and GL_OBJECT_LINEAR");
        }
    }

    pub fn c_tex_genfv(&mut self, coord: u32, pname: u32, v: [f32; 4]) {
        record!(self, Op::TexGenfv(coord, pname, v));
        if self.st.active_unit != 0 {
            self.unsupported("glTexGen on a texture unit other than 0");
            return;
        }
        let mv = *self.st.modelview.top();
        let ok = if pname == g::TEXTURE_GEN_MODE { self.st.texgen.set_mode(coord, v[0] as u32) } else { self.st.texgen.set_plane(coord, pname, v, &mv) };
        if !ok {
            self.unsupported("a glTexGen mode other than GL_EYE_LINEAR and GL_OBJECT_LINEAR");
        }
    }

    pub fn c_polygon_offset(&mut self, factor: f32, units: f32) {
        record!(self, Op::PolygonOffset(factor, units));
        self.st.polygon_offset = [factor, units];
    }

    pub fn c_line_width(&mut self, width: f32) {
        record!(self, Op::LineWidth(width));
        if width > 0.0 {
            self.st.line_width = width;
        }
    }

    pub fn c_logic_op(&mut self, op: u32) {
        record!(self, Op::LogicOp(op));
        self.st.logic_op = op;
    }

    // ---- matrices ----

    pub fn c_matrix_mode(&mut self, mode: u32) {
        record!(self, Op::MatrixMode(mode));
        self.st.matrix_mode = mode;
    }

    fn with_stack(&mut self, f: impl FnOnce(&mut super::matrix::MatrixStack)) {
        match self.st.stack_mut() {
            Some(s) => f(s),
            None => self.unsupported("a matrix operation on a texture unit above 1"),
        }
    }

    pub fn c_load_identity(&mut self) {
        record!(self, Op::LoadIdentity);
        self.with_stack(|s| s.load_identity());
    }

    pub fn c_push_matrix(&mut self) {
        record!(self, Op::PushMatrix);
        let mut err = None;
        self.with_stack(|s| err = s.push().err());
        if err == Some(StackError::Overflow) {
            self.unsupported("glPushMatrix beyond the stack depth");
        }
    }

    pub fn c_pop_matrix(&mut self) {
        record!(self, Op::PopMatrix);
        let mut err = None;
        self.with_stack(|s| err = s.pop().err());
        if err == Some(StackError::Underflow) {
            self.unsupported("glPopMatrix on an empty stack");
        }
    }

    pub fn c_translate(&mut self, x: f32, y: f32, z: f32) {
        record!(self, Op::Translate([x, y, z]));
        self.with_stack(|s| s.mult(&Mat4::translate(x, y, z)));
    }

    pub fn c_scale(&mut self, x: f32, y: f32, z: f32) {
        record!(self, Op::Scale([x, y, z]));
        self.with_stack(|s| s.mult(&Mat4::scale(x, y, z)));
    }

    pub fn c_rotate(&mut self, angle: f32, x: f32, y: f32, z: f32) {
        record!(self, Op::Rotate([angle, x, y, z]));
        self.with_stack(|s| s.mult(&Mat4::rotate(angle, x, y, z)));
    }

    pub fn c_ortho(&mut self, l: f64, r: f64, b: f64, t: f64, n: f64, f: f64) {
        record!(self, Op::Ortho([l, r, b, t, n, f]));
        self.with_stack(|s| s.mult(&Mat4::ortho(l, r, b, t, n, f)));
    }

    /// # Safety
    /// `m` must point to 16 floats.
    pub unsafe fn c_mult_matrix(&mut self, m: *const f32) {
        if m.is_null() {
            return;
        }
        let mut a = [0.0f32; 16];
        // SAFETY: the caller's contract
        unsafe { std::ptr::copy_nonoverlapping(m, a.as_mut_ptr(), 16) };
        record!(self, Op::MultMatrix(Box::new(a)));
        self.with_stack(|s| s.mult(&Mat4(a)));
    }

    // ---- fog ----

    pub fn c_fog_f(&mut self, pname: u32, v: f32) {
        record!(self, Op::FogF(pname, v));
        match pname {
            g::FOG_MODE => self.st.fog.mode = v as u32,
            g::FOG_DENSITY => self.st.fog.density = v,
            g::FOG_START => self.st.fog.start = v,
            g::FOG_END => self.st.fog.end = v,
            _ => {}
        }
    }

    pub fn c_fog_i(&mut self, pname: u32, v: i32) {
        record!(self, Op::FogI(pname, v));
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
        if pname == g::FOG_COLOR {
            if v.len() >= 4 {
                record!(self, Op::FogFv(pname, [v[0], v[1], v[2], v[3]]));
                self.st.fog.color = [v[0], v[1], v[2], v[3]];
            }
        } else if let Some(first) = v.first() {
            self.c_fog_f(pname, *first);
        }
    }

    // ---- immediate mode ----

    pub fn c_begin(&mut self, mode: u32) {
        if let Some(c) = self.comp.as_mut() {
            if c.batch.is_none() {
                c.batch = Some(Batch::new(mode));
            }
            return;
        }
        if self.imm.active {
            return;
        }
        self.imm.begin(mode);
    }

    pub fn c_vertex(&mut self, x: f32, y: f32, z: f32) {
        if let Some(c) = self.comp.as_mut() {
            let cur = c.cur;
            if let Some(b) = c.batch.as_mut() {
                b.vertex([x, y, z], &cur);
            }
            return;
        }
        if self.imm.active {
            self.imm.vertex([x, y, z], &self.st);
        }
    }

    pub fn c_end(&mut self) {
        if let Some(c) = self.comp.as_mut() {
            let Some(batch) = c.batch.take() else { return };
            let f = batch.finish();
            if f.mixed {
                self.unsupported("a display list batch where only some vertices set an attribute");
            }
            if !list::meshable(f.mode) {
                self.unsupported("a line or point primitive inside a display list");
            } else if f.count > 0 {
                if let Some(c) = self.comp.as_mut() {
                    c.list.push_draw(f.mode, &f.bytes, f.count, f.inputs, f.color, f.uv1);
                }
            }
            return;
        }
        if !self.imm.active {
            return;
        }
        let b = self.imm.finish();
        if b.count > 0 {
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
        let inputs = VertexInputs { color: layout.color, uv0: layout.uv0, uv1: layout.uv1, normal: layout.normal };
        if let Some(c) = self.comp.as_mut() {
            // (GL reads the client arrays when the list is compiled; what the arrays do not carry is the current value when it is called)
            if list::meshable(mode) {
                c.list.push_draw(mode, src, count, inputs, None, None);
            } else {
                self.unsupported("a line or point primitive inside a display list");
            }
            return;
        }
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
        record!(self, Op::BindTexture(target, name));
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
        record!(self, Op::TexParameter(target, pname, value));
        if target != g::TEXTURE_2D {
            self.unsupported("glTexParameter of a target other than GL_TEXTURE_2D");
            return;
        }
        let Some(name) = self.bound_texture() else { return };
        // (the parts drawn so far sample the texture as it was)
        self.flush_batches();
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
        if self.swallow() {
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
        if self.swallow() {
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

    /// `glCopyTexSubImage2D`: the frame so far (GL's bottom-left origin) into the texture bound on the active unit.
    #[allow(clippy::too_many_arguments)]
    pub fn c_copy_tex_sub_image2d(&mut self, target: u32, level: i32, xoff: i32, yoff: i32, x: i32, y: i32, w: i32, h: i32) {
        if self.swallow() {
            return;
        }
        if target != g::TEXTURE_2D {
            self.unsupported("glCopyTexSubImage2D of a target other than GL_TEXTURE_2D");
            return;
        }
        if level != 0 {
            self.unsupported("a mipmap level of glCopyTexSubImage2D");
            return;
        }
        let Some(name) = self.bound_texture() else { return };
        self.copy_tex_sub_image(name, (xoff, yoff), (x, y, w, h));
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

    /// `glNewList(list, mode)`. A nested `glNewList` is a GL error: nothing changes.
    pub fn c_new_list(&mut self, list: u32, mode: u32) {
        if self.comp.is_some() || list == 0 || !matches!(mode, g::COMPILE | g::COMPILE_AND_EXECUTE) {
            return;
        }
        let mut c = Compiling::new(list, mode);
        c.list.merge = self.merge.lists;
        self.comp = Some(c);
    }

    /// `glEndList`: the list is stored (replacing one of the same name, whose mesh is retired once the frames in flight are done with it).
    pub fn c_end_list(&mut self) {
        let Some(c) = self.comp.take() else { return };
        let Compiling { id, execute, list, .. } = c;
        if let Some(old) = self.lists.insert(id, list) {
            self.retire_list(old);
        }
        if execute {
            self.call_list(id, 0);
        }
    }

    /// `glDeleteLists(first, range)`.
    pub fn c_delete_lists(&mut self, first: u32, range: i32) {
        for id in first..first.saturating_add(range.max(0) as u32) {
            if let Some(old) = self.lists.remove(&id) {
                self.retire_list(old);
            }
        }
    }

    pub fn c_call_list(&mut self, id: u32) {
        record!(self, Op::CallList(id));
        self.call_list(id, 0);
    }

    pub fn c_call_lists(&mut self, ids: &[u32]) {
        if self.comp.is_some() {
            self.record(Op::CallLists(ids.to_vec()));
            return;
        }
        for &id in ids {
            self.call_list(id, 0);
        }
    }

    /// A list that is replaced or deleted: its mesh may still be in use by frames in flight.
    fn retire_list(&mut self, mut old: DisplayList) {
        if let (Some(mesh), Some(gpu)) = (old.mesh.take(), self.gpu.as_mut()) {
            let serial = self.last_serial;
            gpu.retire(serial, super::gpu::Dead::Buffer(mesh));
        }
    }

    /// Replays list `id` (nothing when there is none). A list that calls itself finds itself gone while it runs, so it cannot recurse.
    pub(super) fn call_list(&mut self, id: u32, depth: u32) {
        if depth >= 64 {
            self.unsupported("display lists nested deeper than 64");
            return;
        }
        let Some(mut list) = self.lists.remove(&id) else { return };
        self.prof.totals_mut().list_ops += list.ops.len() as u64;
        for i in 0..list.ops.len() {
            match &list.ops[i] {
                Op::Draw(d) => {
                    let d = *d;
                    self.replay_draw(&mut list, &d);
                }
                Op::CallList(n) => {
                    let n = *n;
                    self.call_list(n, depth + 1);
                }
                Op::CallLists(ids) => {
                    for &n in ids {
                        self.call_list(n, depth + 1);
                    }
                }
                op => self.exec(op),
            }
        }
        self.lists.insert(id, list);
    }

    /// One recorded command, executed now.
    fn exec(&mut self, op: &Op) {
        match op {
            Op::Enable(c, on) => self.c_enable(*c, *on),
            Op::ActiveTexture(t) => self.c_active_texture(*t),
            Op::BlendFunc(s, d) => self.c_blend_func(*s, *d),
            Op::DepthFunc(f) => self.c_depth_func(*f),
            Op::DepthMask(m) => self.c_depth_mask(u8::from(*m)),
            Op::ColorMask(m) => self.c_color_mask(u8::from(m[0]), u8::from(m[1]), u8::from(m[2]), u8::from(m[3])),
            Op::ClearColor(c) => self.c_clear_color(c[0], c[1], c[2], c[3]),
            Op::ClearDepth(d) => self.c_clear_depth(*d),
            Op::Clear(m) => self.c_clear(*m),
            Op::CullFace(m) => self.c_cull_face(*m),
            Op::AlphaFunc(f, r) => self.c_alpha_func(*f, *r),
            Op::ShadeModel(m) => self.c_shade_model(*m),
            Op::Color(c) => self.c_color4f(c[0], c[1], c[2], c[3]),
            Op::Normal(n) => self.c_normal3f(n[0], n[1], n[2]),
            Op::TexCoord(t) => self.c_tex_coord2f(t[0], t[1]),
            Op::MultiTexCoord(target, t) => self.c_multi_tex_coord2f(*target, t[0], t[1]),
            Op::Viewport(v) => self.c_viewport(v[0], v[1], v[2], v[3]),
            Op::MatrixMode(m) => self.c_matrix_mode(*m),
            Op::LoadIdentity => self.c_load_identity(),
            Op::PushMatrix => self.c_push_matrix(),
            Op::PopMatrix => self.c_pop_matrix(),
            Op::Translate(t) => self.c_translate(t[0], t[1], t[2]),
            Op::Scale(s) => self.c_scale(s[0], s[1], s[2]),
            Op::Rotate(r) => self.c_rotate(r[0], r[1], r[2], r[3]),
            Op::Ortho(o) => self.c_ortho(o[0], o[1], o[2], o[3], o[4], o[5]),
            // SAFETY: the box holds 16 floats
            Op::MultMatrix(m) => unsafe { self.c_mult_matrix(m.as_ptr()) },
            Op::FogF(p, v) => self.c_fog_f(*p, *v),
            Op::FogI(p, v) => self.c_fog_i(*p, *v),
            Op::FogFv(p, v) => self.c_fog_fv(*p, v),
            Op::BindTexture(t, n) => self.c_bind_texture(*t, *n),
            Op::TexParameter(t, p, v) => self.c_tex_parameter(*t, *p, *v),
            Op::Light(l, p, v) => self.c_light(*l, *p, *v),
            Op::LightModel(p, v) => self.c_light_model(*p, *v),
            Op::ColorMaterial(f, m) => self.c_color_material(*f, *m),
            Op::TexGeni(c, p, v) => self.c_tex_geni(*c, *p, *v),
            Op::TexGenfv(c, p, v) => self.c_tex_genfv(*c, *p, *v),
            Op::PolygonOffset(f, u) => self.c_polygon_offset(*f, *u),
            Op::LineWidth(w) => self.c_line_width(*w),
            Op::LogicOp(o) => self.c_logic_op(*o),
            Op::Draw(_) | Op::CallList(_) | Op::CallLists(_) => unreachable!("handled by call_list"),
        }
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
                    Some(f) => [0, 0, f.native_extent().width as i32, f.native_extent().height as i32],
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
            g::SHADE_MODEL => vec![f64::from(if st.shade_flat { g::FLAT } else { g::SMOOTH })],
            g::LINE_WIDTH => vec![f64::from(st.line_width)],
            g::LOGIC_OP_MODE => vec![f64::from(st.logic_op)],
            g::POLYGON_OFFSET_FACTOR => vec![f64::from(st.polygon_offset[0])],
            g::POLYGON_OFFSET_UNITS => vec![f64::from(st.polygon_offset[1])],
            g::LIGHT_MODEL_AMBIENT => st.light.model_ambient.iter().map(|v| f64::from(*v)).collect(),
            g::COLOR_MATERIAL_FACE => vec![f64::from(st.light.cm_face)],
            g::COLOR_MATERIAL_PARAMETER => vec![f64::from(st.light.cm_mode)],
            _ => return None,
        })
    }
    /// `glGetLightfv`.
    pub fn c_get_light(&self, light: u32, pname: u32) -> Option<[f32; 4]> {
        self.st.light.get_light(light, pname)
    }

    /// `glGetMaterialfv` (the front material).
    pub fn c_get_material(&self, pname: u32) -> Option<[f32; 4]> {
        self.st.light.get_material(pname)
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
            // lighting is drawn now; the stencil test and the lights beyond two are tracked and reported
            i.c_enable(g::LIGHTING, true);
            i.c_enable(g::LIGHT0, true);
            assert_eq!(i.c_is_enabled(g::LIGHTING), 1);
            assert_eq!(i.unsup.total(), 0);
            i.c_enable(g::STENCIL_TEST, true);
            i.c_enable(g::LIGHT0 + 5, true);
            assert_eq!(i.unsup.count("glEnable(GL_STENCIL_TEST)"), 1);
            assert_eq!(i.unsup.count("glEnable(GL_LIGHT2 .. GL_LIGHT7)"), 1);
            i.c_enable(g::STENCIL_TEST, false);
            assert_eq!(i.unsup.total(), 2);
        });
    }

    #[test]
    fn the_start_up_calls_of_the_client_leave_the_games_initial_state() {
        // `App::init_gl_state`, called through the dispatch layer once the Vulkan renderer is registered
        let e = emu();
        with(&e, |i| {
            i.c_enable(g::TEXTURE_2D, true);
            i.c_shade_model(g::SMOOTH);
            i.c_clear_depth(1.0);
            i.c_enable(g::DEPTH_TEST, true);
            i.c_depth_func(g::LEQUAL);
            i.c_enable(g::ALPHA_TEST, true);
            i.c_alpha_func(g::GREATER, 0.1);
            i.c_cull_face(g::BACK);
            i.c_matrix_mode(g::PROJECTION);
            i.c_load_identity();
            i.c_matrix_mode(g::MODELVIEW);
            let s = &i.st;
            assert!(s.tex2d[0] && !s.tex2d[1]);
            assert!(s.depth_test() && s.alpha_test() && !s.blend() && !s.cull() && !s.fog_enabled());
            assert_eq!((s.depth_func, s.alpha_func), (g::LEQUAL, g::GREATER));
            assert_eq!(s.alpha_ref, 0.1);
            assert_eq!((s.cull_mode, s.matrix_mode, s.shade_flat), (g::BACK, g::MODELVIEW, false));
            assert_eq!(s.projection.top(), &Mat4::IDENTITY);
            assert_eq!(i.unsup.total(), 0);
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
            // lines are drawn too (as quads): they only need a frame
            i.c_begin(g::LINES);
            i.c_vertex(0.0, 0.0, 0.0);
            i.c_vertex(1.0, 0.0, 0.0);
            i.c_end();
            assert_eq!(i.unsup.total(), 0);
        });
    }

    #[test]
    fn shade_model_flat_and_smooth_are_both_tracked() {
        let e = emu();
        with(&e, |i| {
            i.c_shade_model(g::FLAT);
            assert!(i.st.shade_flat);
            assert_eq!(i.c_get(g::SHADE_MODEL).unwrap(), vec![f64::from(g::FLAT)]);
            i.c_shade_model(g::SMOOTH);
            assert!(!i.st.shade_flat);
            assert_eq!(i.unsup.total(), 0);
        });
    }

    fn draws_in(l: &super::super::list::DisplayList) -> Vec<super::super::list::DrawOp> {
        l.ops.iter().filter_map(|o| if let Op::Draw(d) = o { Some(*d) } else { None }).collect()
    }

    #[test]
    fn the_commands_inside_a_display_list_are_recorded_not_executed() {
        let e = emu();
        with(&e, |i| {
            i.c_new_list(1, g::COMPILE);
            i.c_translate(5.0, 0.0, 0.0);
            i.c_enable(g::BLEND, true);
            i.c_color4f(0.0, 1.0, 0.0, 1.0);
            i.c_begin(g::QUADS);
            for k in 0..4 {
                i.c_vertex(k as f32, 0.0, 0.0);
            }
            i.c_end();
            i.c_end_list();
            assert_eq!(i.unsup.total() + i.unsup.swallowed_in_lists, 0);
            assert_eq!(i.c_get(g::MODELVIEW_MATRIX).unwrap()[12], 0.0);
            assert_eq!(i.c_is_enabled(g::BLEND), 0);
            assert_eq!(i.st.color, [1.0; 4]);
            let l = &i.lists[&1];
            assert_eq!(l.ops.len(), 4);
            assert_eq!(l.vertices, 4);
            assert_eq!(draws_in(l).len(), 1);
            // after glEndList the commands act again
            i.c_translate(5.0, 0.0, 0.0);
            assert_eq!(i.c_get(g::MODELVIEW_MATRIX).unwrap()[12], 5.0);
        });
    }

    #[test]
    fn calling_a_list_replays_its_commands_in_order_and_leaves_their_effect() {
        let e = emu();
        with(&e, |i| {
            i.c_new_list(7, g::COMPILE);
            i.c_translate(5.0, 0.0, 0.0);
            i.c_enable(g::BLEND, true);
            i.c_color4f(0.0, 1.0, 0.0, 1.0);
            i.c_end_list();
            i.c_call_list(7);
            assert_eq!(i.c_get(g::MODELVIEW_MATRIX).unwrap()[12], 5.0);
            assert_eq!(i.c_is_enabled(g::BLEND), 1);
            assert_eq!(i.st.color, [0.0, 1.0, 0.0, 1.0]);
            i.c_call_list(7);
            assert_eq!(i.c_get(g::MODELVIEW_MATRIX).unwrap()[12], 10.0);
            // a list that does not exist does nothing
            i.c_call_list(99);
            assert_eq!(i.c_get(g::MODELVIEW_MATRIX).unwrap()[12], 10.0);
        });
    }

    #[test]
    fn every_recorded_kind_of_command_replays() {
        let e = emu();
        with(&e, |i| {
            i.c_new_list(1, g::COMPILE);
            i.c_active_texture(g::TEXTURE1);
            i.c_bind_texture(g::TEXTURE_2D, 4);
            i.c_tex_coord2f(0.5, 0.25);
            i.c_multi_tex_coord2f(g::TEXTURE1, 240.0, 16.0);
            i.c_active_texture(g::TEXTURE0);
            i.c_blend_func(g::SRC_ALPHA, g::ONE);
            i.c_depth_func(g::GEQUAL);
            i.c_depth_mask(0);
            i.c_color_mask(1, 0, 1, 0);
            i.c_cull_face(g::FRONT);
            i.c_alpha_func(g::LESS, 0.5);
            i.c_shade_model(g::FLAT);
            i.c_normal3f(0.0, 1.0, 0.0);
            i.c_viewport(1, 2, 30, 40);
            i.c_fog_f(g::FOG_END, 77.0);
            i.c_fog_i(g::FOG_MODE, g::LINEAR as i32);
            i.c_fog_fv(g::FOG_COLOR, &[0.1, 0.2, 0.3, 1.0]);
            i.c_matrix_mode(g::PROJECTION);
            i.c_load_identity();
            i.c_ortho(0.0, 2.0, 0.0, 2.0, -1.0, 1.0);
            i.c_matrix_mode(g::MODELVIEW);
            i.c_push_matrix();
            i.c_rotate(90.0, 0.0, 0.0, 1.0);
            i.c_scale(2.0, 2.0, 2.0);
            let m = Mat4::translate(1.0, 0.0, 0.0);
            unsafe { i.c_mult_matrix(m.0.as_ptr()) };
            i.c_polygon_offset(-1.0, -2.0);
            i.c_line_width(3.0);
            i.c_logic_op(g::OR_REVERSE);
            i.c_light(g::LIGHT0, g::DIFFUSE, [0.5, 0.5, 0.5, 1.0]);
            i.c_light_model(g::LIGHT_MODEL_AMBIENT, [0.4, 0.4, 0.4, 1.0]);
            i.c_color_material(g::FRONT, g::AMBIENT);
            i.c_tex_geni(g::S, g::TEXTURE_GEN_MODE, g::OBJECT_LINEAR as i32);
            i.c_tex_genfv(g::T, g::OBJECT_PLANE, [0.0, 0.0, 1.0, 0.0]);
            i.c_enable(g::LIGHTING, true);
            i.c_end_list();
            // nothing happened yet
            assert_eq!(i.st.blend_dst, g::ZERO);
            assert_eq!(i.st.light.model_ambient, [0.2, 0.2, 0.2, 1.0]);
            i.c_call_list(1);
            let s = &i.st;
            assert_eq!(s.bound, [0, 4]);
            assert_eq!(s.texcoord, [[0.5, 0.25], [240.0, 16.0]]);
            assert_eq!((s.blend_src, s.blend_dst, s.depth_func, s.depth_mask, s.color_mask), (g::SRC_ALPHA, g::ONE, g::GEQUAL, false, [true, false, true, false]));
            assert_eq!((s.cull_mode, s.alpha_func, s.alpha_ref, s.shade_flat, s.normal), (g::FRONT, g::LESS, 0.5, true, [0.0, 1.0, 0.0]));
            assert_eq!(s.viewport, Some([1, 2, 30, 40]));
            assert_eq!((s.fog.end, s.fog.mode, s.fog.color), (77.0, g::LINEAR, [0.1, 0.2, 0.3, 1.0]));
            assert!((s.projection.top().0[0] - 1.0).abs() < 1e-6);
            // rotate 90 about z, scale 2, translate 1: the point (0,0,0) goes to (0, 2, 0)
            let p = s.modelview.top().transform([0.0, 0.0, 0.0, 1.0]);
            assert!(p[0].abs() < 1e-5 && (p[1] - 2.0).abs() < 1e-5, "{p:?}");
            assert_eq!((s.polygon_offset, s.line_width, s.logic_op), ([-1.0, -2.0], 3.0, g::OR_REVERSE));
            assert_eq!(s.light.lights[0].diffuse, [0.5, 0.5, 0.5, 1.0]);
            assert_eq!(s.light.model_ambient, [0.4, 0.4, 0.4, 1.0]);
            assert_eq!((s.light.cm_face, s.light.cm_mode), (g::FRONT, g::AMBIENT));
            assert_eq!((s.texgen.mode[0], s.texgen.object_plane[1]), (g::OBJECT_LINEAR, [0.0, 0.0, 1.0, 0.0]));
            assert!(s.cap(g::LIGHTING));
            assert_eq!(i.unsup.total(), 0);
            // the push inside the list is replayed too: one level deeper
            assert_eq!(i.st.modelview.depth(), 2);
        });
    }

    #[test]
    fn lists_call_lists_and_a_list_that_calls_itself_does_not_recurse() {
        let e = emu();
        with(&e, |i| {
            i.c_new_list(1, g::COMPILE);
            i.c_translate(1.0, 0.0, 0.0);
            i.c_end_list();
            i.c_new_list(2, g::COMPILE);
            i.c_translate(0.0, 2.0, 0.0);
            i.c_end_list();
            i.c_new_list(3, g::COMPILE);
            i.c_call_list(1);
            i.c_call_lists(&[2, 2]);
            i.c_end_list();
            // (nothing ran while compiling)
            assert_eq!(i.c_get(g::MODELVIEW_MATRIX).unwrap()[12], 0.0);
            i.c_call_lists(&[3, 1]);
            let m = i.c_get(g::MODELVIEW_MATRIX).unwrap();
            assert_eq!((m[12], m[13]), (2.0, 4.0));
            // a list calling itself runs its own commands once
            i.c_new_list(4, g::COMPILE);
            i.c_translate(0.0, 0.0, 1.0);
            i.c_call_list(4);
            i.c_end_list();
            i.c_call_list(4);
            assert_eq!(i.c_get(g::MODELVIEW_MATRIX).unwrap()[14], 1.0);
            assert!(i.lists.contains_key(&4), "the list is back after its replay");
        });
    }

    #[test]
    fn a_deep_chain_of_lists_stops_at_the_nesting_limit() {
        let e = emu();
        with(&e, |i| {
            for id in 1..=70u32 {
                i.c_new_list(id, g::COMPILE);
                i.c_translate(1.0, 0.0, 0.0);
                if id < 70 {
                    i.c_call_list(id + 1);
                }
                i.c_end_list();
            }
            i.c_call_list(1);
            assert_eq!(i.c_get(g::MODELVIEW_MATRIX).unwrap()[12], 64.0);
            assert_eq!(i.unsup.count("display lists nested deeper than 64"), 1);
        });
    }

    #[test]
    fn deleting_and_replacing_lists() {
        let e = emu();
        with(&e, |i| {
            let first = i.c_gen_lists(3);
            for k in 0..3 {
                i.c_new_list(first + k, g::COMPILE);
                i.c_translate(1.0 + k as f32, 0.0, 0.0);
                i.c_end_list();
            }
            i.c_delete_lists(first, 2);
            assert!(!i.lists.contains_key(&first) && !i.lists.contains_key(&(first + 1)) && i.lists.contains_key(&(first + 2)));
            i.c_call_list(first);
            i.c_call_list(first + 1);
            assert_eq!(i.c_get(g::MODELVIEW_MATRIX).unwrap()[12], 0.0);
            // a new list of the same name replaces the old one
            i.c_new_list(first + 2, g::COMPILE);
            i.c_translate(10.0, 0.0, 0.0);
            i.c_end_list();
            i.c_call_list(first + 2);
            assert_eq!(i.c_get(g::MODELVIEW_MATRIX).unwrap()[12], 10.0);
            // a negative range and a list that was never made are fine
            i.c_delete_lists(500, -3);
            i.c_delete_lists(500, 2);
        });
    }

    #[test]
    fn a_nested_new_list_an_unnamed_list_and_a_stray_end_list_change_nothing() {
        let e = emu();
        with(&e, |i| {
            i.c_end_list();
            i.c_new_list(0, g::COMPILE);
            assert!(i.comp.is_none(), "list 0 is not a list");
            i.c_new_list(1, g::COMPILE);
            i.c_new_list(2, g::COMPILE);
            i.c_translate(1.0, 0.0, 0.0);
            i.c_end_list();
            assert!(i.lists.contains_key(&1) && !i.lists.contains_key(&2), "the nested glNewList did nothing");
            assert_eq!(i.lists[&1].ops.len(), 1);
            assert!(i.comp.is_none());
        });
    }

    #[test]
    fn compile_and_execute_runs_the_list_when_it_ends() {
        let e = emu();
        with(&e, |i| {
            i.c_new_list(1, g::COMPILE_AND_EXECUTE);
            i.c_translate(3.0, 0.0, 0.0);
            i.c_end_list();
            assert_eq!(i.c_get(g::MODELVIEW_MATRIX).unwrap()[12], 3.0);
            i.c_call_list(1);
            assert_eq!(i.c_get(g::MODELVIEW_MATRIX).unwrap()[12], 6.0);
            assert_eq!(i.unsup.total(), 0);
        });
    }

    #[test]
    fn what_a_list_does_not_set_is_the_value_at_the_call() {
        let e = emu();
        with(&e, |i| {
            // a model part: a normal and texture coordinates per quad, no colour (the caller's tint applies)
            i.c_new_list(1, g::COMPILE);
            i.c_begin(g::QUADS);
            i.c_normal3f(0.0, 1.0, 0.0);
            for k in 0..4 {
                i.c_tex_coord2f(k as f32, 0.5);
                i.c_vertex(k as f32, 0.0, 0.0);
            }
            i.c_end();
            i.c_end_list();
            let d = draws_in(&i.lists[&1])[0];
            assert_eq!((d.mode, d.first, d.count), (g::QUADS, 0, 4));
            assert_eq!(d.inputs, VertexInputs { color: false, uv0: true, uv1: false, normal: true });
            assert_eq!((d.color, d.uv1), (None, None));
            // a list that sets one colour for its batch: a constant
            i.c_new_list(2, g::COMPILE);
            i.c_color4f(0.5, 0.25, 1.0, 1.0);
            i.c_begin(g::TRIANGLES);
            for k in 0..3 {
                i.c_vertex(k as f32, 0.0, 0.0);
            }
            i.c_end();
            i.c_end_list();
            let d = draws_in(&i.lists[&2])[0];
            assert!(!d.inputs.color);
            assert_eq!(d.color, Some([0.5, 0.25, 1.0, 1.0]));
        });
    }

    #[test]
    fn a_draw_arrays_in_a_list_copies_the_vertices_when_the_list_is_compiled() {
        let e = emu();
        with(&e, |i| {
            let mut verts = vec![0u8; 4 * VERTEX_STRIDE];
            for (k, v) in verts.chunks_mut(VERTEX_STRIDE).enumerate() {
                v[..4].copy_from_slice(&(k as f32).to_le_bytes());
            }
            i.c_client_state(g::VERTEX_ARRAY, true);
            i.c_vertex_pointer(3, g::FLOAT, 32, verts.as_ptr() as usize);
            i.c_new_list(1, g::COMPILE);
            unsafe { i.c_draw_arrays(g::QUADS, 0, 4) };
            i.c_end_list();
            let want = verts.clone();
            // the client memory changes afterwards, as the tesselator's buffer does
            verts.fill(0xEE);
            let l = &i.lists[&1];
            assert_eq!(l.data, want);
            let d = draws_in(l)[0];
            assert_eq!(d.inputs, VertexInputs::default());
            // lines in a list cannot be a static mesh: reported, not recorded
            i.c_new_list(2, g::COMPILE);
            i.c_begin(g::LINES);
            i.c_vertex(0.0, 0.0, 0.0);
            i.c_vertex(1.0, 0.0, 0.0);
            i.c_end();
            i.c_end_list();
            assert!(draws_in(&i.lists[&2]).is_empty());
            assert_eq!(i.unsup.count("a line or point primitive inside a display list"), 1);
        });
    }

    #[test]
    fn replaying_a_draw_without_a_device_counts_it_and_keeps_the_state_commands() {
        let e = emu();
        with(&e, |i| {
            i.c_new_list(1, g::COMPILE);
            i.c_translate(1.0, 0.0, 0.0);
            i.c_begin(g::QUADS);
            for k in 0..4 {
                i.c_vertex(k as f32, 0.0, 0.0);
            }
            i.c_end();
            i.c_translate(1.0, 0.0, 0.0);
            i.c_end_list();
            i.c_call_list(1);
            i.c_call_list(1);
            assert_eq!(i.unsup.dropped_without_frame, 2);
            assert_eq!(i.c_get(g::MODELVIEW_MATRIX).unwrap()[12], 4.0);
            assert!(i.lists[&1].mesh.is_none());
        });
    }

    #[test]
    fn commands_a_list_cannot_hold_are_counted_and_dropped() {
        let e = emu();
        with(&e, |i| {
            let px = [0u8; 16];
            i.c_bind_texture(g::TEXTURE_2D, 1);
            i.c_new_list(1, g::COMPILE);
            unsafe { i.c_tex_image2d(g::TEXTURE_2D, 0, 2, 2, 0, g::RGBA, g::UNSIGNED_BYTE, px.as_ptr() as *const _) };
            i.c_copy_tex_sub_image2d(g::TEXTURE_2D, 0, 0, 0, 0, 0, 2, 2);
            i.c_end_list();
            assert_eq!(i.unsup.swallowed_in_lists, 2);
            assert!(i.lists[&1].ops.is_empty());
            // client-array state and pixel storage act at once, as GL does
            i.c_new_list(2, g::COMPILE);
            i.c_client_state(g::VERTEX_ARRAY, true);
            i.c_pixel_store(g::UNPACK_ALIGNMENT, 1);
            i.c_end_list();
            assert!(i.st.arrays.vertex.enabled);
            assert_eq!(i.st.unpack_alignment, 1);
            assert_eq!(i.unsup.swallowed_in_lists, 2);
        });
    }

    #[test]
    fn lighting_state_commands_fill_the_light_and_the_material() {
        let e = emu();
        with(&e, |i| {
            // a light position goes through the modelview of that moment
            i.c_rotate(90.0, 0.0, 0.0, 1.0);
            i.c_light(g::LIGHT0 + 1, g::POSITION, [1.0, 0.0, 0.0, 0.0]);
            let p = i.c_get_light(g::LIGHT0 + 1, g::POSITION).unwrap();
            assert!(p[0].abs() < 1e-6 && (p[1] - 1.0).abs() < 1e-6);
            i.c_light(g::LIGHT0, g::SPOT_CUTOFF, [45.0, 0.0, 0.0, 0.0]);
            assert_eq!(i.unsup.count("a glLight parameter other than ambient, diffuse, specular, position"), 1);
            i.c_light_model(g::LIGHT_MODEL_AMBIENT, [0.4; 4]);
            assert_eq!(i.c_get(g::LIGHT_MODEL_AMBIENT).unwrap(), vec![0.4f32 as f64; 4]);
            i.c_light_model(g::LIGHT_MODEL_TWO_SIDE, [0.0; 4]);
            assert_eq!(i.unsup.total(), 1);
            i.c_light_model(g::LIGHT_MODEL_TWO_SIDE, [1.0, 0.0, 0.0, 0.0]);
            assert_eq!(i.unsup.count("two-sided lighting or a local viewer"), 1);
            // the material follows the colour only while GL_COLOR_MATERIAL is on, and keeps the last value after
            i.c_color4f(0.9, 0.8, 0.7, 0.6);
            assert_eq!(i.c_get_material(g::DIFFUSE), Some([0.8, 0.8, 0.8, 1.0]));
            i.c_color_material(g::FRONT_AND_BACK, g::AMBIENT_AND_DIFFUSE);
            i.c_enable(g::COLOR_MATERIAL, true);
            assert_eq!(i.c_get_material(g::DIFFUSE), Some([0.9, 0.8, 0.7, 0.6]));
            i.c_color4f(0.1, 0.2, 0.3, 1.0);
            assert_eq!(i.c_get_material(g::AMBIENT), Some([0.1, 0.2, 0.3, 1.0]));
            i.c_enable(g::COLOR_MATERIAL, false);
            i.c_color4f(1.0, 1.0, 1.0, 1.0);
            assert_eq!(i.c_get_material(g::AMBIENT), Some([0.1, 0.2, 0.3, 1.0]));
            assert_eq!(i.c_get(g::COLOR_MATERIAL_PARAMETER).unwrap(), vec![f64::from(g::AMBIENT_AND_DIFFUSE)]);
        });
    }

    #[test]
    fn texgen_polygon_offset_line_width_and_logic_op_are_tracked() {
        let e = emu();
        with(&e, |i| {
            i.c_tex_geni(g::S, g::TEXTURE_GEN_MODE, g::OBJECT_LINEAR as i32);
            i.c_tex_geni(g::Q, g::TEXTURE_GEN_MODE, g::EYE_LINEAR as i32);
            i.c_tex_genfv(g::S, g::OBJECT_PLANE, [1.0, 0.0, 0.0, 0.0]);
            i.c_tex_genfv(g::Q, g::EYE_PLANE, [0.0, 1.0, 0.0, 0.0]);
            i.c_enable(g::TEXTURE_GEN_S, true);
            i.c_enable(g::TEXTURE_GEN_Q, true);
            assert_eq!(i.st.texgen_on(), [true, false, false, true]);
            assert_eq!(i.unsup.total(), 0);
            // sphere mapping is not drawn
            i.c_tex_geni(g::S, g::TEXTURE_GEN_MODE, 0x2402);
            assert_eq!(i.unsup.count("a glTexGen mode other than GL_EYE_LINEAR and GL_OBJECT_LINEAR"), 1);
            // texgen belongs to unit 0
            i.c_active_texture(g::TEXTURE1);
            i.c_enable(g::TEXTURE_GEN_T, true);
            i.c_tex_geni(g::T, g::TEXTURE_GEN_MODE, g::OBJECT_LINEAR as i32);
            assert_eq!(i.unsup.count("glTexGen on a texture unit other than 0"), 2);
            assert!(!i.st.cap(g::TEXTURE_GEN_T));
            i.c_active_texture(g::TEXTURE0);
            i.c_polygon_offset(-3.0, -3.0);
            assert_eq!(i.c_get(g::POLYGON_OFFSET_FACTOR).unwrap(), vec![-3.0]);
            assert_eq!(i.c_get(g::POLYGON_OFFSET_UNITS).unwrap(), vec![-3.0]);
            i.c_line_width(2.0);
            i.c_line_width(0.0);
            assert_eq!(i.c_get(g::LINE_WIDTH).unwrap(), vec![2.0], "a zero width is a GL error: unchanged");
            assert_eq!(i.c_get(g::LOGIC_OP_MODE).unwrap(), vec![f64::from(g::COPY)]);
            i.c_logic_op(g::OR_REVERSE);
            assert_eq!(i.st.logic_op, g::OR_REVERSE);
        });
    }
}

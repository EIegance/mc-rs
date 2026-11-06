//! The `GlApi` of the emulator: every GL command the client uses, forwarded to `calls.rs` (or counted as unsupported). There is one method
//! per command of render-gl's generated trait; a command the client starts using later makes this file fail to compile until it is added
//! here, which is the point (an unhandled command must not be a silent no-op).

#![allow(non_snake_case, clippy::too_many_arguments)]

use std::ffi::c_void;
use std::sync::{Arc, Mutex};

use render_gl::gl::{self, types, GlApi};
use render_gl::lens;

use super::glenum as g;
use super::{dry, Emu, Inner};
use crate::frame::Renderer;

fn tag_now() -> usize {
    render_gl::emu_tag::get() as usize
}

impl Emu {
    /// A command with no result (queued for the worker with `emu_thread`): see `Emu::post`.
    #[inline]
    #[track_caller]
    fn call(&self, f: impl FnOnce(&mut Inner) + Send + 'static) {
        self.post(tag_now, f)
    }

    /// A command that changes nothing a native entity batch depends on (colour, normal, texture coordinates, vertices): see `Emu::post_pure`.
    #[inline]
    #[track_caller]
    fn call_pure(&self, f: impl FnOnce(&mut Inner) + Send + 'static) {
        self.post_pure(tag_now, f)
    }

    /// A command whose result the caller reads, or that reads the caller's memory (a sync point with `emu_thread`): see `Emu::run`.
    #[inline]
    #[track_caller]
    fn get<R>(&self, f: impl FnOnce(&mut Inner) -> R) -> R {
        self.run(tag_now, f)
    }

    /// A query (a sync point with `emu_thread`): see `Emu::run_pure`.
    #[inline]
    #[track_caller]
    fn get_pure<R>(&self, f: impl FnOnce(&mut Inner) -> R) -> R {
        self.run_pure(tag_now, f)
    }

    /// A matrix command: pure for the modelview matrix (a part's transforms), a state change for the others.
    #[inline]
    #[track_caller]
    fn call_mv(&self, f: impl FnOnce(&mut Inner) + Send + 'static) {
        self.post_pure(tag_now, move |i| {
            if i.st.matrix_mode != g::MODELVIEW {
                i.epoch += 1;
            }
            f(i)
        })
    }

    /// A command that sets state: it changes what a draw looks like (the epoch moves on, see `Emu::run`) unless `same` says it sets what is
    /// set already (EP2: the entity code turns on what is on, e.g. `glEnable(GL_ALPHA_TEST)` for every mob). Inside a display list it always
    /// counts.
    #[inline]
    #[track_caller]
    fn call_set(&self, same: impl FnOnce(&Inner) -> bool + Send + 'static, f: impl FnOnce(&mut Inner) + Send + 'static) {
        self.post_pure(tag_now, move |i| {
            if i.comp.is_some() || !same(i) {
                i.epoch += 1;
            }
            f(i)
        })
    }

    /// A command the emulator does not draw yet.
    fn unsupported(&self, what: &'static str) {
        self.call(move |i| i.unsupported(what));
    }
}

/// Reads `n` values the game passed by pointer (`n` from the command's length table).
///
/// # Safety
/// `p` must be null or point to `n` readable values.
unsafe fn read<'a, T>(p: *const T, n: usize) -> &'a [T] {
    if p.is_null() {
        &[]
    } else {
        // SAFETY: the caller's contract
        unsafe { std::slice::from_raw_parts(p, n) }
    }
}

/// Up to four values, padded with zeros.
fn padded4(v: &[f32]) -> [f32; 4] {
    let mut out = [0.0f32; 4];
    for (o, x) in out.iter_mut().zip(v) {
        *o = *x;
    }
    out
}

/// Writes `vals` to the out-pointer of a `glGet*` (`n` entries; the rest stay zero).
///
/// # Safety
/// `out` must be null or have room for `n` values.
unsafe fn write_out<T: Copy + Default>(out: *mut T, n: usize, vals: impl Iterator<Item = T>) {
    if out.is_null() {
        return;
    }
    let mut i = 0;
    for v in vals.take(n) {
        // SAFETY: the caller's contract
        unsafe { *out.add(i) = v };
        i += 1;
    }
    while i < n {
        // SAFETY: the caller's contract
        unsafe { *out.add(i) = T::default() };
        i += 1;
    }
}

impl GlApi for Emu {
    unsafe fn ActiveTexture(&self, texture: types::GLenum) {
        if dry::recording(self) && dry::active_texture(self, texture) {
            return;
        }
        // (the unit selector changes no draw: a draw reads every unit's state, and the commands it steers count for themselves)
        self.call_set(move |_| true, move |i| i.c_active_texture(texture));
    }

    unsafe fn AlphaFunc(&self, func: types::GLenum, ref_: types::GLfloat) {
        if dry::recording(self) {
            return dry::alpha_func(self, func, ref_);
        }
        self.call_set(move |i| i.st.alpha_func == func && i.st.alpha_ref.to_bits() == ref_.clamp(0.0, 1.0).to_bits(), move |i| i.c_alpha_func(func, ref_));
    }

    unsafe fn Begin(&self, mode: types::GLenum) {
        self.call(move |i| i.c_begin(mode));
    }

    unsafe fn BeginQuery(&self, _target: types::GLenum, _id: types::GLuint) {
        self.unsupported("glBeginQuery");
    }

    unsafe fn BindFramebufferEXT(&self, _target: types::GLenum, _framebuffer: types::GLuint) {
        self.unsupported("glBindFramebufferEXT");
    }

    unsafe fn BindRenderbufferEXT(&self, _target: types::GLenum, _renderbuffer: types::GLuint) {
        self.unsupported("glBindRenderbufferEXT");
    }

    unsafe fn BindTexture(&self, target: types::GLenum, texture: types::GLuint) {
        if dry::recording(self) {
            return dry::bind_texture(self, target, texture);
        }
        // (binding the texture that is bound already changes nothing a batch depends on: the font binds its page before every glyph)
        self.post_pure(tag_now, move |i| {
            if i.comp.is_some() || target != g::TEXTURE_2D || i.st.bound.get(i.st.active_unit) != Some(&texture) {
                i.epoch += 1;
            }
            i.c_bind_texture(target, texture)
        });
    }

    unsafe fn BlendFunc(&self, sfactor: types::GLenum, dfactor: types::GLenum) {
        if dry::recording(self) {
            return dry::blend_func(self, sfactor, dfactor);
        }
        self.call_set(move |i| i.st.blend_src == sfactor && i.st.blend_dst == dfactor, move |i| i.c_blend_func(sfactor, dfactor));
    }

    unsafe fn CallList(&self, list: types::GLuint) {
        self.call(move |i| i.c_call_list(list));
    }

    unsafe fn CallLists(&self, n: types::GLsizei, type_: types::GLenum, lists: *const c_void) {
        // SAFETY: GL's contract: `lists` has `n` values of `type_`
        match unsafe { super::list::read_list_ids(n, type_, lists) } {
            Some(ids) => self.call(move |i| i.c_call_lists(&ids)),
            None => self.unsupported("a glCallLists type other than integers and floats"),
        }
    }

    unsafe fn CheckFramebufferStatusEXT(&self, _target: types::GLenum) -> types::GLenum {
        gl::FRAMEBUFFER_COMPLETE_EXT
    }

    unsafe fn Clear(&self, mask: types::GLbitfield) {
        self.call(move |i| i.c_clear(mask));
    }

    unsafe fn ClearColor(&self, red: types::GLfloat, green: types::GLfloat, blue: types::GLfloat, alpha: types::GLfloat) {
        self.call(move |i| i.c_clear_color(red, green, blue, alpha));
    }

    unsafe fn ClearDepth(&self, depth: types::GLdouble) {
        self.call(move |i| i.c_clear_depth(depth));
    }

    unsafe fn ClientActiveTexture(&self, texture: types::GLenum) {
        self.call(move |i| i.c_client_active_texture(texture));
    }

    unsafe fn Color3f(&self, red: types::GLfloat, green: types::GLfloat, blue: types::GLfloat) {
        if dry::recording(self) {
            return dry::color(self, dry::Color::F([red, green, blue, 1.0]));
        }
        self.call_pure(move |i| i.c_color4f(red, green, blue, 1.0));
    }

    unsafe fn Color4f(&self, red: types::GLfloat, green: types::GLfloat, blue: types::GLfloat, alpha: types::GLfloat) {
        if dry::recording(self) {
            return dry::color(self, dry::Color::F([red, green, blue, alpha]));
        }
        self.call_pure(move |i| i.c_color4f(red, green, blue, alpha));
    }

    unsafe fn Color4ub(&self, red: types::GLubyte, green: types::GLubyte, blue: types::GLubyte, alpha: types::GLubyte) {
        if dry::recording(self) {
            return dry::color(self, dry::Color::Ub([red, green, blue, alpha]));
        }
        self.call_pure(move |i| i.c_color4ub(red, green, blue, alpha));
    }

    unsafe fn ColorMask(&self, red: types::GLboolean, green: types::GLboolean, blue: types::GLboolean, alpha: types::GLboolean) {
        if dry::recording(self) {
            return dry::color_mask(self, [red, green, blue, alpha]);
        }
        self.call(move |i| i.c_color_mask(red, green, blue, alpha));
    }

    unsafe fn ColorMaterial(&self, face: types::GLenum, mode: types::GLenum) {
        self.call(move |i| i.c_color_material(face, mode));
    }

    unsafe fn ColorPointer(&self, size: types::GLint, type_: types::GLenum, stride: types::GLsizei, pointer: *const c_void) {
        let p = pointer as usize;
        self.call(move |i| i.c_color_pointer(size, type_, stride, p));
    }

    unsafe fn CopyTexSubImage2D(
        &self,
        target: types::GLenum,
        level: types::GLint,
        xoffset: types::GLint,
        yoffset: types::GLint,
        x: types::GLint,
        y: types::GLint,
        width: types::GLsizei,
        height: types::GLsizei,
    ) {
        self.stream_taint();
        self.call(move |i| i.c_copy_tex_sub_image2d(target, level, xoffset, yoffset, x, y, width, height));
    }

    unsafe fn CullFace(&self, mode: types::GLenum) {
        if dry::recording(self) {
            return dry::cull_face(self, mode);
        }
        self.call(move |i| i.c_cull_face(mode));
    }

    unsafe fn DeleteLists(&self, list: types::GLuint, range: types::GLsizei) {
        self.note_resource();
        self.call(move |i| i.c_delete_lists(list, range));
    }

    unsafe fn DeleteTextures(&self, n: types::GLsizei, textures: *const types::GLuint) {
        // SAFETY: GL's contract: `textures` has `n` names
        let names = unsafe { read(textures, n.max(0) as usize) }.to_vec();
        self.note_resource();
        self.call(move |i| i.c_delete_textures(&names));
    }

    unsafe fn DepthFunc(&self, func: types::GLenum) {
        if dry::recording(self) {
            return dry::depth_func(self, func);
        }
        self.call_set(move |i| i.st.depth_func == func, move |i| i.c_depth_func(func));
    }

    unsafe fn DepthMask(&self, flag: types::GLboolean) {
        if dry::recording(self) {
            return dry::depth_mask(self, flag);
        }
        self.call_set(move |i| i.st.depth_mask == (flag != 0), move |i| i.c_depth_mask(flag));
    }

    unsafe fn Disable(&self, cap: types::GLenum) {
        if dry::recording(self) && dry::enable(self, cap, false) {
            return;
        }
        self.call_set(move |i| i.enable_is_noop(cap, false), move |i| i.c_enable(cap, false));
    }

    unsafe fn DisableClientState(&self, array: types::GLenum) {
        self.call(move |i| i.c_client_state(array, false));
    }

    unsafe fn DrawArrays(&self, mode: types::GLenum, first: types::GLint, count: types::GLsizei) {
        // SAFETY: the game's contract for client arrays (the tesselator's vertices outlive the call)
        self.get(|i| unsafe { i.c_draw_arrays(mode, first, count) });
    }

    unsafe fn Enable(&self, cap: types::GLenum) {
        if dry::recording(self) && dry::enable(self, cap, true) {
            return;
        }
        self.call_set(move |i| i.enable_is_noop(cap, true), move |i| i.c_enable(cap, true));
    }

    unsafe fn EnableClientState(&self, array: types::GLenum) {
        self.call(move |i| i.c_client_state(array, true));
    }

    unsafe fn End(&self) {
        self.call(move |i| i.c_end());
    }

    unsafe fn EndList(&self) {
        self.note_resource();
        self.call(move |i| i.c_end_list());
        dry::set_list_open(false);
    }

    unsafe fn EndQuery(&self, _target: types::GLenum) {
        self.unsupported("glEndQuery");
    }

    unsafe fn Finish(&self) {}

    unsafe fn Flush(&self) {}

    unsafe fn Fogf(&self, pname: types::GLenum, param: types::GLfloat) {
        self.call(move |i| i.c_fog_f(pname, param));
    }

    unsafe fn Fogfv(&self, pname: types::GLenum, params: *const types::GLfloat) {
        // SAFETY: GL's contract: the parameter count is the one the pname defines
        let v = unsafe { read(params, lens::fog_len(pname)) }.to_vec();
        self.call(move |i| i.c_fog_fv(pname, &v));
    }

    unsafe fn Fogi(&self, pname: types::GLenum, param: types::GLint) {
        self.call(move |i| i.c_fog_i(pname, param));
    }

    unsafe fn FramebufferRenderbufferEXT(&self, _target: types::GLenum, _attachment: types::GLenum, _renderbuffertarget: types::GLenum, _renderbuffer: types::GLuint) {
        self.unsupported("glFramebufferRenderbufferEXT");
    }

    unsafe fn GenFramebuffersEXT(&self, n: types::GLsizei, framebuffers: *mut types::GLuint) {
        let names = self.get(|i| i.c_gen_names(n));
        // SAFETY: GL's contract: `framebuffers` has room for `n` names
        unsafe { write_out(framebuffers, names.len(), names.iter().copied()) };
    }

    unsafe fn GenLists(&self, range: types::GLsizei) -> types::GLuint {
        self.note_resource();
        self.get(|i| i.c_gen_lists(range))
    }

    unsafe fn GenQueries(&self, n: types::GLsizei, ids: *mut types::GLuint) {
        let names = self.get(|i| i.c_gen_names(n));
        // SAFETY: GL's contract: `ids` has room for `n` names
        unsafe { write_out(ids, names.len(), names.iter().copied()) };
    }

    unsafe fn GenRenderbuffersEXT(&self, n: types::GLsizei, renderbuffers: *mut types::GLuint) {
        let names = self.get(|i| i.c_gen_names(n));
        // SAFETY: GL's contract: `renderbuffers` has room for `n` names
        unsafe { write_out(renderbuffers, names.len(), names.iter().copied()) };
    }

    unsafe fn GenTextures(&self, n: types::GLsizei, textures: *mut types::GLuint) {
        self.note_resource();
        let names = self.get(|i| i.c_gen_textures(n));
        // SAFETY: GL's contract: `textures` has room for `n` names
        unsafe { write_out(textures, names.len(), names.iter().copied()) };
    }

    unsafe fn GetBooleanv(&self, pname: types::GLenum, data: *mut types::GLboolean) {
        let vals = self.get_pure(|i| i.c_get(pname));
        let n = lens::get_len(pname);
        match vals {
            // SAFETY: GL's contract: `data` has room for the parameter's values
            Some(v) => unsafe { write_out(data, n, v.iter().map(|x| u8::from(*x != 0.0))) },
            None => {
                self.unsupported("a glGetBooleanv of state the emulator does not hold");
                unsafe { write_out(data, n, std::iter::empty()) };
            }
        }
    }

    unsafe fn GetFloatv(&self, pname: types::GLenum, data: *mut types::GLfloat) {
        let vals = self.get_pure(|i| i.c_get(pname));
        let n = lens::get_len(pname);
        match vals {
            // SAFETY: GL's contract: `data` has room for the parameter's values
            Some(v) => unsafe { write_out(data, n, v.iter().map(|x| *x as f32)) },
            None => {
                self.unsupported("a glGetFloatv of state the emulator does not hold");
                unsafe { write_out(data, n, std::iter::empty()) };
            }
        }
    }

    unsafe fn GetIntegerv(&self, pname: types::GLenum, data: *mut types::GLint) {
        let vals = self.get_pure(|i| i.c_get(pname));
        let n = lens::get_len(pname);
        match vals {
            // SAFETY: GL's contract: `data` has room for the parameter's values
            Some(v) => unsafe { write_out(data, n, v.iter().map(|x| x.round() as i32)) },
            None => {
                self.unsupported("a glGetIntegerv of state the emulator does not hold");
                unsafe { write_out(data, n, std::iter::empty()) };
            }
        }
    }

    unsafe fn GetLightfv(&self, light: types::GLenum, pname: types::GLenum, params: *mut types::GLfloat) {
        let n = lens::light_len(pname);
        match self.get_pure(|i| i.c_get_light(light, pname)) {
            // SAFETY: GL's contract: `params` has room for the parameter's values
            Some(v) => unsafe { write_out(params, n, v.into_iter()) },
            None => {
                self.unsupported("a glGetLightfv parameter other than ambient, diffuse, specular, position");
                unsafe { write_out(params, n, std::iter::empty()) };
            }
        }
    }

    unsafe fn GetMaterialfv(&self, _face: types::GLenum, pname: types::GLenum, params: *mut types::GLfloat) {
        let n = lens::material_len(pname);
        match self.get_pure(|i| i.c_get_material(pname)) {
            // SAFETY: GL's contract: `params` has room for the parameter's values
            Some(v) => unsafe { write_out(params, n, v.into_iter()) },
            None => {
                self.unsupported("a glGetMaterialfv parameter other than ambient, diffuse, specular, emission, shininess");
                unsafe { write_out(params, n, std::iter::empty()) };
            }
        }
    }

    unsafe fn GetQueryObjectiv(&self, _id: types::GLuint, pname: types::GLenum, params: *mut types::GLint) {
        self.unsupported("glGetQueryObjectiv");
        // (a poll for GL_QUERY_RESULT_AVAILABLE must not wait for a result that will never come)
        let v = i32::from(pname == 0x8867);
        // SAFETY: GL's contract: one int
        unsafe { write_out(params, 1, std::iter::once(v)) };
    }

    unsafe fn GetQueryObjectui64v(&self, _id: types::GLuint, pname: types::GLenum, params: *mut types::GLuint64) {
        self.unsupported("glGetQueryObjectui64v");
        let v = u64::from(pname == 0x8867);
        // SAFETY: GL's contract: one 64-bit value
        unsafe { write_out(params, 1, std::iter::once(v)) };
    }

    unsafe fn GetString(&self, name: types::GLenum) -> *const types::GLubyte {
        // the one extension the game asks about is `GL_NV_fog_distance`: the emulator measures fog from the eye (radial) when told to,
        // so the game gets the same fog as vanilla gets on a driver that has it; every other string is empty
        static EXTENSIONS: &[u8] = b"GL_NV_fog_distance ";
        static EMPTY: [u8; 1] = [0];
        if name == g::EXTENSIONS {
            EXTENSIONS.as_ptr()
        } else {
            EMPTY.as_ptr()
        }
    }

    unsafe fn GetTexEnviv(&self, _target: types::GLenum, pname: types::GLenum, params: *mut types::GLint) {
        if pname == g::TEXTURE_ENV_MODE {
            // SAFETY: GL's contract: one int
            unsafe { write_out(params, 1, std::iter::once(g::MODULATE as i32)) };
        } else {
            self.unsupported("a glGetTexEnviv other than GL_TEXTURE_ENV_MODE");
            unsafe { write_out(params, lens::texenv_len(pname), std::iter::empty()) };
        }
    }

    unsafe fn GetTexImage(&self, _target: types::GLenum, _level: types::GLint, _format: types::GLenum, _type_: types::GLenum, _pixels: *mut c_void) {
        self.unsupported("glGetTexImage");
    }

    unsafe fn IsEnabled(&self, cap: types::GLenum) -> types::GLboolean {
        self.get_pure(|i| i.c_is_enabled(cap))
    }

    unsafe fn LightModelfv(&self, pname: types::GLenum, params: *const types::GLfloat) {
        // SAFETY: GL's contract: the parameter count is the one the pname defines
        let v = padded4(unsafe { read(params, lens::light_model_len(pname)) });
        self.call(move |i| i.c_light_model(pname, v));
    }

    unsafe fn Lightfv(&self, light: types::GLenum, pname: types::GLenum, params: *const types::GLfloat) {
        // SAFETY: GL's contract: the parameter count is the one the pname defines
        let v = padded4(unsafe { read(params, lens::light_len(pname)) });
        self.call(move |i| i.c_light(light, pname, v));
    }

    unsafe fn LineWidth(&self, width: types::GLfloat) {
        self.call(move |i| i.c_line_width(width));
    }

    unsafe fn LoadIdentity(&self) {
        if dry::recording(self) {
            return dry::matrix(self, dry::Mat::LoadIdentity);
        }
        self.call_mv(move |i| i.c_load_identity());
    }

    unsafe fn LogicOp(&self, opcode: types::GLenum) {
        self.call(move |i| i.c_logic_op(opcode));
    }

    unsafe fn MatrixMode(&self, mode: types::GLenum) {
        self.call_pure(move |i| i.c_matrix_mode(mode));
    }

    unsafe fn MultMatrixf(&self, m: *const types::GLfloat) {
        if m.is_null() {
            return;
        }
        // SAFETY: GL's contract: 16 floats (copied: the command may run later, on the worker)
        let a: [f32; 16] = unsafe { std::ptr::read_unaligned(m as *const [f32; 16]) };
        self.call_mv(move |i| unsafe { i.c_mult_matrix(a.as_ptr()) });
    }

    unsafe fn MultiTexCoord2f(&self, target: types::GLenum, s: types::GLfloat, t: types::GLfloat) {
        if dry::recording(self) && dry::tex_coord(self, target.wrapping_sub(g::TEXTURE0), [s, t]) {
            return;
        }
        self.call_pure(move |i| i.c_multi_tex_coord2f(target, s, t));
    }

    unsafe fn NewList(&self, list: types::GLuint, mode: types::GLenum) {
        self.note_resource();
        self.call(move |i| i.c_new_list(list, mode));
        dry::set_list_open(true);
    }

    unsafe fn Normal3b(&self, nx: types::GLbyte, ny: types::GLbyte, nz: types::GLbyte) {
        if dry::recording(self) {
            return dry::normal_b(self, [nx, ny, nz]);
        }
        self.call_pure(move |i| i.c_normal3b(nx, ny, nz));
    }

    unsafe fn Normal3f(&self, nx: types::GLfloat, ny: types::GLfloat, nz: types::GLfloat) {
        if dry::recording(self) {
            return dry::normal_f(self, [nx, ny, nz]);
        }
        self.call_pure(move |i| i.c_normal3f(nx, ny, nz));
    }

    unsafe fn NormalPointer(&self, type_: types::GLenum, stride: types::GLsizei, pointer: *const c_void) {
        let p = pointer as usize;
        self.call(move |i| i.c_normal_pointer(type_, stride, p));
    }

    unsafe fn Ortho(&self, left: types::GLdouble, right: types::GLdouble, bottom: types::GLdouble, top: types::GLdouble, z_near: types::GLdouble, z_far: types::GLdouble) {
        self.call(move |i| i.c_ortho(left, right, bottom, top, z_near, z_far));
    }

    unsafe fn PixelStorei(&self, pname: types::GLenum, param: types::GLint) {
        self.note_pixel_store(pname, param);
        self.call(move |i| i.c_pixel_store(pname, param));
    }

    unsafe fn PolygonOffset(&self, factor: types::GLfloat, units: types::GLfloat) {
        self.call(move |i| i.c_polygon_offset(factor, units));
    }

    unsafe fn PopMatrix(&self) {
        if dry::recording(self) {
            return dry::pop_matrix(self);
        }
        self.call_mv(move |i| i.c_pop_matrix());
    }

    unsafe fn PushMatrix(&self) {
        if dry::recording(self) {
            return dry::push_matrix(self);
        }
        self.call_mv(move |i| i.c_push_matrix());
    }

    unsafe fn QueryCounter(&self, _id: types::GLuint, _target: types::GLenum) {
        self.unsupported("glQueryCounter");
    }

    unsafe fn ReadPixels(&self, x: types::GLint, y: types::GLint, width: types::GLsizei, height: types::GLsizei, format: types::GLenum, type_: types::GLenum, pixels: *mut c_void) {
        if pixels.is_null() || width <= 0 || height <= 0 {
            return;
        }
        let bpp = match (format, type_) {
            (gl::RGB, gl::UNSIGNED_BYTE) => 3usize,
            (gl::RGBA, gl::UNSIGNED_BYTE) => 4usize,
            _ => {
                self.unsupported("a glReadPixels other than RGB / RGBA bytes");
                return;
            }
        };
        self.get(|i| {
            let align = i.st.pack_alignment.max(1) as usize;
            let tight = width as usize * bpp;
            let row = tight.div_ceil(align) * align;
            let len = lens::image_bytes(width, height, format, type_, i.st.pack_alignment);
            // SAFETY: GL's contract: `pixels` holds `height` rows of `row` bytes (the last one unpadded)
            let out = unsafe { std::slice::from_raw_parts_mut(pixels as *mut u8, len) };
            i.read_pixels((x, y, width, height), bpp, out, row);
        });
    }

    unsafe fn RenderbufferStorageEXT(&self, _target: types::GLenum, _internalformat: types::GLenum, _width: types::GLsizei, _height: types::GLsizei) {
        self.unsupported("glRenderbufferStorageEXT");
    }

    unsafe fn Rotatef(&self, angle: types::GLfloat, x: types::GLfloat, y: types::GLfloat, z: types::GLfloat) {
        if dry::recording(self) {
            return dry::matrix(self, dry::Mat::Rotate([angle, x, y, z]));
        }
        self.call_mv(move |i| i.c_rotate(angle, x, y, z));
    }

    unsafe fn Scalef(&self, x: types::GLfloat, y: types::GLfloat, z: types::GLfloat) {
        if dry::recording(self) {
            return dry::matrix(self, dry::Mat::Scale([x, y, z]));
        }
        self.call_mv(move |i| i.c_scale(x, y, z));
    }

    unsafe fn ShadeModel(&self, mode: types::GLenum) {
        if dry::recording(self) {
            return dry::shade_model(self, mode);
        }
        self.call(move |i| i.c_shade_model(mode));
    }

    unsafe fn TexCoord2d(&self, s: types::GLdouble, t: types::GLdouble) {
        if dry::recording(self) && dry::tex_coord(self, 0, [s as f32, t as f32]) {
            return;
        }
        self.call_pure(move |i| i.c_tex_coord2f(s as f32, t as f32));
    }

    unsafe fn TexCoord2f(&self, s: types::GLfloat, t: types::GLfloat) {
        if dry::recording(self) && dry::tex_coord(self, 0, [s, t]) {
            return;
        }
        self.call_pure(move |i| i.c_tex_coord2f(s, t));
    }

    unsafe fn TexCoordPointer(&self, size: types::GLint, type_: types::GLenum, stride: types::GLsizei, pointer: *const c_void) {
        let p = pointer as usize;
        self.call(move |i| i.c_tex_coord_pointer(size, type_, stride, p));
    }

    unsafe fn TexGenfv(&self, coord: types::GLenum, pname: types::GLenum, params: *const types::GLfloat) {
        // SAFETY: GL's contract: the parameter count is the one the pname defines
        let v = padded4(unsafe { read(params, lens::texgen_len(pname)) });
        self.call(move |i| i.c_tex_genfv(coord, pname, v));
    }

    unsafe fn TexGeni(&self, coord: types::GLenum, pname: types::GLenum, param: types::GLint) {
        self.call(move |i| i.c_tex_geni(coord, pname, param));
    }

    unsafe fn TexImage2D(
        &self,
        target: types::GLenum,
        level: types::GLint,
        _internalformat: types::GLint,
        width: types::GLsizei,
        height: types::GLsizei,
        border: types::GLint,
        format: types::GLenum,
        type_: types::GLenum,
        pixels: *const c_void,
    ) {
        // SAFETY: GL's contract: `pixels` is null or the described image
        self.get(|i| unsafe { i.c_tex_image2d(target, level, width, height, border, format, type_, pixels) });
    }

    unsafe fn TexParameterf(&self, target: types::GLenum, pname: types::GLenum, param: types::GLfloat) {
        self.call(move |i| i.c_tex_parameter(target, pname, param as i64));
    }

    unsafe fn TexParameteri(&self, target: types::GLenum, pname: types::GLenum, param: types::GLint) {
        self.call(move |i| i.c_tex_parameter(target, pname, i64::from(param)));
    }

    unsafe fn TexSubImage2D(
        &self,
        target: types::GLenum,
        level: types::GLint,
        xoffset: types::GLint,
        yoffset: types::GLint,
        width: types::GLsizei,
        height: types::GLsizei,
        format: types::GLenum,
        type_: types::GLenum,
        pixels: *const c_void,
    ) {
        // (C10: an upload is not part of a stream that can be queued twice)
        self.stream_taint();
        // (threaded: the pixels are copied into the queue, no sync point; EMU-RT)
        if let Some(len) = self.queued_upload_len(width, height, format, type_, pixels) {
            // SAFETY: GL's contract: `pixels` is the described image, `len` bytes under the unpack state
            let bytes = unsafe { std::slice::from_raw_parts(pixels as *const u8, len) };
            self.post_with(tag_now, bytes, move |i, p| {
                // (as `get`: the command moves the epoch on)
                i.epoch += 1;
                // SAFETY: `p` is the copy of the described image
                unsafe { i.c_tex_sub_image2d(target, level, xoffset, yoffset, width, height, format, type_, p.as_ptr() as *const c_void) }
            });
            return;
        }
        // SAFETY: GL's contract: `pixels` is the described image
        self.get(|i| unsafe { i.c_tex_sub_image2d(target, level, xoffset, yoffset, width, height, format, type_, pixels) });
    }

    unsafe fn Translatef(&self, x: types::GLfloat, y: types::GLfloat, z: types::GLfloat) {
        if dry::recording(self) {
            return dry::matrix(self, dry::Mat::Translate([x, y, z]));
        }
        self.call_mv(move |i| i.c_translate(x, y, z));
    }

    unsafe fn Vertex3d(&self, x: types::GLdouble, y: types::GLdouble, z: types::GLdouble) {
        self.call_pure(move |i| i.c_vertex(x as f32, y as f32, z as f32));
    }

    unsafe fn Vertex3f(&self, x: types::GLfloat, y: types::GLfloat, z: types::GLfloat) {
        self.call_pure(move |i| i.c_vertex(x, y, z));
    }

    unsafe fn VertexPointer(&self, size: types::GLint, type_: types::GLenum, stride: types::GLsizei, pointer: *const c_void) {
        let p = pointer as usize;
        self.call(move |i| i.c_vertex_pointer(size, type_, stride, p));
    }

    unsafe fn Viewport(&self, x: types::GLint, y: types::GLint, width: types::GLsizei, height: types::GLsizei) {
        self.call(move |i| i.c_viewport(x, y, width, height));
    }
}

/// Registers the emulator as the GL backend of the dispatch layer and as the frame client of `renderer`. False when a backend is
/// registered already, or the emulator's Vulkan objects cannot be made (logged).
pub fn register(renderer: Arc<Mutex<Renderer>>) -> bool {
    let emu = match Emu::new(&renderer) {
        Ok(e) => Arc::new(e),
        Err(e) => {
            eprintln!("[render-vk] the GL emulator could not start: {e}");
            return false;
        }
    };
    // (kept for the whole process: the dispatch layer wants a `'static` backend; `Renderer::drop` shuts it down)
    let leaked: &'static Arc<Emu> = Box::leak(Box::new(Arc::clone(&emu)));
    if !gl::register_api(&**leaked) {
        emu.run(|| 0, |i| i.shutdown_now());
        return false;
    }
    super::set_active(Arc::clone(&emu));
    match renderer.lock() {
        Ok(mut r) => r.set_client(emu),
        Err(_) => return false,
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Every enumerant in `glenum` is the generated binding's.
    #[test]
    fn the_glenum_constants_are_the_bindings() {
        let pairs: &[(u32, u32)] = &[
            (g::TEXTURE_2D, gl::TEXTURE_2D),
            (g::BLEND, gl::BLEND),
            (g::ALPHA_TEST, gl::ALPHA_TEST),
            (g::DEPTH_TEST, gl::DEPTH_TEST),
            (g::CULL_FACE, gl::CULL_FACE),
            (g::LIGHTING, gl::LIGHTING),
            (g::FOG, gl::FOG),
            (g::COLOR_MATERIAL, gl::COLOR_MATERIAL),
            (g::NORMALIZE, gl::NORMALIZE),
            (g::RESCALE_NORMAL, 0x803A),
            (g::POLYGON_OFFSET_FILL, gl::POLYGON_OFFSET_FILL),
            (g::SCISSOR_TEST, gl::SCISSOR_TEST),
            (g::STENCIL_TEST, gl::STENCIL_TEST),
            (g::COLOR_LOGIC_OP, gl::COLOR_LOGIC_OP),
            (g::TEXTURE_GEN_S, gl::TEXTURE_GEN_S),
            (g::TEXTURE_GEN_T, gl::TEXTURE_GEN_T),
            (g::TEXTURE_GEN_R, gl::TEXTURE_GEN_R),
            (g::TEXTURE_GEN_Q, gl::TEXTURE_GEN_Q),
            (g::LIGHT0, gl::LIGHT0),
            (g::LIGHT7, gl::LIGHT7),
            (g::POINTS, gl::POINTS),
            (g::LINES, gl::LINES),
            (g::LINE_LOOP, gl::LINE_LOOP),
            (g::LINE_STRIP, gl::LINE_STRIP),
            (g::TRIANGLES, gl::TRIANGLES),
            (g::TRIANGLE_STRIP, gl::TRIANGLE_STRIP),
            (g::TRIANGLE_FAN, gl::TRIANGLE_FAN),
            (g::QUADS, gl::QUADS),
            (g::QUAD_STRIP, gl::QUAD_STRIP),
            (g::POLYGON, gl::POLYGON),
            (g::ZERO, gl::ZERO),
            (g::ONE, gl::ONE),
            (g::SRC_COLOR, gl::SRC_COLOR),
            (g::ONE_MINUS_SRC_COLOR, gl::ONE_MINUS_SRC_COLOR),
            (g::SRC_ALPHA, gl::SRC_ALPHA),
            (g::ONE_MINUS_SRC_ALPHA, gl::ONE_MINUS_SRC_ALPHA),
            (g::DST_ALPHA, gl::DST_ALPHA),
            (g::ONE_MINUS_DST_ALPHA, gl::ONE_MINUS_DST_ALPHA),
            (g::DST_COLOR, gl::DST_COLOR),
            (g::ONE_MINUS_DST_COLOR, gl::ONE_MINUS_DST_COLOR),
            (g::SRC_ALPHA_SATURATE, gl::SRC_ALPHA_SATURATE),
            (g::NEVER, gl::NEVER),
            (g::LESS, gl::LESS),
            (g::EQUAL, gl::EQUAL),
            (g::LEQUAL, gl::LEQUAL),
            (g::GREATER, gl::GREATER),
            (g::NOTEQUAL, gl::NOTEQUAL),
            (g::GEQUAL, gl::GEQUAL),
            (g::ALWAYS, gl::ALWAYS),
            (g::FRONT, gl::FRONT),
            (g::BACK, gl::BACK),
            (g::FRONT_AND_BACK, gl::FRONT_AND_BACK),
            (g::FLAT, gl::FLAT),
            (g::SMOOTH, gl::SMOOTH),
            (g::MODELVIEW, gl::MODELVIEW),
            (g::PROJECTION, gl::PROJECTION),
            (g::TEXTURE, gl::TEXTURE),
            (g::MATRIX_MODE, gl::MATRIX_MODE),
            (g::MODELVIEW_MATRIX, gl::MODELVIEW_MATRIX),
            (g::PROJECTION_MATRIX, gl::PROJECTION_MATRIX),
            (g::TEXTURE_MATRIX, gl::TEXTURE_MATRIX),
            (g::TEXTURE0, gl::TEXTURE0),
            (g::TEXTURE1, gl::TEXTURE1),
            (g::ACTIVE_TEXTURE, gl::ACTIVE_TEXTURE),
            (g::CLIENT_ACTIVE_TEXTURE, gl::CLIENT_ACTIVE_TEXTURE),
            (g::TEXTURE_BINDING_2D, gl::TEXTURE_BINDING_2D),
            (g::TEXTURE_MAG_FILTER, gl::TEXTURE_MAG_FILTER),
            (g::TEXTURE_MIN_FILTER, gl::TEXTURE_MIN_FILTER),
            (g::TEXTURE_WRAP_S, gl::TEXTURE_WRAP_S),
            (g::TEXTURE_WRAP_T, gl::TEXTURE_WRAP_T),
            (g::NEAREST, gl::NEAREST),
            (g::LINEAR, gl::LINEAR),
            (g::NEAREST_MIPMAP_NEAREST, gl::NEAREST_MIPMAP_NEAREST),
            (g::LINEAR_MIPMAP_NEAREST, gl::LINEAR_MIPMAP_NEAREST),
            (g::NEAREST_MIPMAP_LINEAR, gl::NEAREST_MIPMAP_LINEAR),
            (g::LINEAR_MIPMAP_LINEAR, gl::LINEAR_MIPMAP_LINEAR),
            (g::CLAMP, gl::CLAMP),
            (g::REPEAT, gl::REPEAT),
            (g::CLAMP_TO_EDGE, gl::CLAMP_TO_EDGE),
            (g::CLAMP_TO_BORDER, gl::CLAMP_TO_BORDER),
            (g::MIRRORED_REPEAT, gl::MIRRORED_REPEAT),
            (g::TEXTURE_ENV_MODE, gl::TEXTURE_ENV_MODE),
            (g::MODULATE, gl::MODULATE),
            (g::RED, gl::RED),
            (g::ALPHA, gl::ALPHA),
            (g::RGB, gl::RGB),
            (g::RGBA, gl::RGBA),
            (g::LUMINANCE, gl::LUMINANCE),
            (g::LUMINANCE_ALPHA, gl::LUMINANCE_ALPHA),
            (g::BGR, gl::BGR),
            (g::BGRA, gl::BGRA),
            (g::BYTE, gl::BYTE),
            (g::UNSIGNED_BYTE, gl::UNSIGNED_BYTE),
            (g::SHORT, gl::SHORT),
            (g::UNSIGNED_SHORT, gl::UNSIGNED_SHORT),
            (g::INT, gl::INT),
            (g::UNSIGNED_INT, gl::UNSIGNED_INT),
            (g::FLOAT, gl::FLOAT),
            (g::UNSIGNED_INT_8_8_8_8, gl::UNSIGNED_INT_8_8_8_8),
            (g::UNSIGNED_INT_8_8_8_8_REV, gl::UNSIGNED_INT_8_8_8_8_REV),
            (g::UNPACK_ROW_LENGTH, gl::UNPACK_ROW_LENGTH),
            (g::UNPACK_SKIP_ROWS, gl::UNPACK_SKIP_ROWS),
            (g::UNPACK_SKIP_PIXELS, gl::UNPACK_SKIP_PIXELS),
            (g::UNPACK_ALIGNMENT, gl::UNPACK_ALIGNMENT),
            (g::PACK_ALIGNMENT, gl::PACK_ALIGNMENT),
            (g::VERTEX_ARRAY, gl::VERTEX_ARRAY),
            (g::NORMAL_ARRAY, gl::NORMAL_ARRAY),
            (g::COLOR_ARRAY, gl::COLOR_ARRAY),
            (g::TEXTURE_COORD_ARRAY, gl::TEXTURE_COORD_ARRAY),
            (g::FOG_MODE, gl::FOG_MODE),
            (g::FOG_DENSITY, gl::FOG_DENSITY),
            (g::FOG_START, gl::FOG_START),
            (g::FOG_END, gl::FOG_END),
            (g::FOG_COLOR, gl::FOG_COLOR),
            (g::EXP, gl::EXP),
            (g::EXP2, gl::EXP2),
            (g::FOG_DISTANCE_MODE_NV, render_gl::FOG_DISTANCE_MODE_NV),
            (g::EYE_RADIAL_NV, render_gl::EYE_RADIAL_NV),
            (g::DEPTH_BUFFER_BIT, gl::DEPTH_BUFFER_BIT),
            (g::STENCIL_BUFFER_BIT, gl::STENCIL_BUFFER_BIT),
            (g::COLOR_BUFFER_BIT, gl::COLOR_BUFFER_BIT),
            (g::VIEWPORT, gl::VIEWPORT),
            (g::DEPTH_RANGE, gl::DEPTH_RANGE),
            (g::SCISSOR_BOX, gl::SCISSOR_BOX),
            (g::COLOR_CLEAR_VALUE, gl::COLOR_CLEAR_VALUE),
            (g::COLOR_WRITEMASK, gl::COLOR_WRITEMASK),
            (g::DEPTH_WRITEMASK, gl::DEPTH_WRITEMASK),
            (g::DEPTH_FUNC, gl::DEPTH_FUNC),
            (g::DEPTH_CLEAR_VALUE, gl::DEPTH_CLEAR_VALUE),
            (g::CURRENT_COLOR, gl::CURRENT_COLOR),
            (g::CURRENT_NORMAL, gl::CURRENT_NORMAL),
            (g::CURRENT_TEXTURE_COORDS, gl::CURRENT_TEXTURE_COORDS),
            (g::BLEND_SRC, gl::BLEND_SRC),
            (g::BLEND_DST, gl::BLEND_DST),
            (g::CULL_FACE_MODE, gl::CULL_FACE_MODE),
            (g::ALPHA_TEST_FUNC, gl::ALPHA_TEST_FUNC),
            (g::ALPHA_TEST_REF, gl::ALPHA_TEST_REF),
            (g::COMPILE, gl::COMPILE),
            (g::COMPILE_AND_EXECUTE, gl::COMPILE_AND_EXECUTE),
            (g::FRAMEBUFFER_COMPLETE_EXT, gl::FRAMEBUFFER_COMPLETE_EXT),
            (g::FRAMEBUFFER_EXT, gl::FRAMEBUFFER_EXT),
            (g::VENDOR, gl::VENDOR),
            (g::RENDERER, gl::RENDERER),
            (g::VERSION, gl::VERSION),
            (g::EXTENSIONS, gl::EXTENSIONS),
            (g::AMBIENT, gl::AMBIENT),
            (g::DIFFUSE, gl::DIFFUSE),
            (g::SPECULAR, gl::SPECULAR),
            (g::POSITION, gl::POSITION),
            (g::SPOT_DIRECTION, gl::SPOT_DIRECTION),
            (g::SPOT_EXPONENT, gl::SPOT_EXPONENT),
            (g::SPOT_CUTOFF, gl::SPOT_CUTOFF),
            (g::CONSTANT_ATTENUATION, gl::CONSTANT_ATTENUATION),
            (g::LINEAR_ATTENUATION, gl::LINEAR_ATTENUATION),
            (g::QUADRATIC_ATTENUATION, gl::QUADRATIC_ATTENUATION),
            (g::EMISSION, gl::EMISSION),
            (g::SHININESS, gl::SHININESS),
            (g::AMBIENT_AND_DIFFUSE, gl::AMBIENT_AND_DIFFUSE),
            (g::LIGHT_MODEL_LOCAL_VIEWER, gl::LIGHT_MODEL_LOCAL_VIEWER),
            (g::LIGHT_MODEL_TWO_SIDE, gl::LIGHT_MODEL_TWO_SIDE),
            (g::LIGHT_MODEL_AMBIENT, gl::LIGHT_MODEL_AMBIENT),
            (g::SHADE_MODEL, gl::SHADE_MODEL),
            (g::COLOR_MATERIAL_FACE, gl::COLOR_MATERIAL_FACE),
            (g::COLOR_MATERIAL_PARAMETER, gl::COLOR_MATERIAL_PARAMETER),
            (g::S, gl::S),
            (g::T, gl::T),
            (g::R, gl::R),
            (g::Q, gl::Q),
            (g::TEXTURE_GEN_MODE, gl::TEXTURE_GEN_MODE),
            (g::OBJECT_PLANE, gl::OBJECT_PLANE),
            (g::EYE_PLANE, gl::EYE_PLANE),
            (g::EYE_LINEAR, gl::EYE_LINEAR),
            (g::OBJECT_LINEAR, gl::OBJECT_LINEAR),
            (g::SPHERE_MAP, gl::SPHERE_MAP),
            (g::LOGIC_OP_MODE, gl::LOGIC_OP_MODE),
            (g::CLEAR, gl::CLEAR),
            (g::COPY, gl::COPY),
            (g::INVERT, gl::INVERT),
            (g::OR_REVERSE, gl::OR_REVERSE),
            (g::POLYGON_OFFSET_FACTOR, gl::POLYGON_OFFSET_FACTOR),
            (g::POLYGON_OFFSET_UNITS, gl::POLYGON_OFFSET_UNITS),
            (g::LINE_WIDTH, gl::LINE_WIDTH),
        ];
        for (mine, theirs) in pairs {
            assert_eq!(mine, theirs, "{mine:#x} != {theirs:#x}");
        }
        assert_eq!(g::TRUE, gl::TRUE);
        assert_eq!(g::FALSE, gl::FALSE);
    }

    /// The profile's tag table and `render_gl::emu_tag::Tag` list the same subsystems in the same order.
    #[test]
    fn the_profile_tags_are_render_gls() {
        use render_gl::emu_tag::Tag;
        assert_eq!(super::super::profile::COUNT, render_gl::emu_tag::COUNT);
        for t in Tag::ALL {
            assert_eq!(super::super::profile::TAG_NAMES[t as usize], t.name());
        }
    }

    /// The same fog, matrix and pointer-length tables the emulator relies on exist in render-gl's lengths.
    #[test]
    fn a_get_of_a_matrix_has_sixteen_values() {
        assert_eq!(lens::get_len(gl::MODELVIEW_MATRIX), 16);
        assert_eq!(lens::get_len(gl::VIEWPORT), 4);
        assert_eq!(lens::fog_len(gl::FOG_COLOR), 4);
    }

    #[test]
    fn the_api_forwards_state_and_get_reads_it_back() {
        let e = Emu::detached();
        unsafe {
            e.MatrixMode(gl::PROJECTION);
            e.LoadIdentity();
            e.Ortho(0.0, 100.0, 50.0, 0.0, 1000.0, 3000.0);
            let mut m = [9.0f32; 16];
            e.GetFloatv(gl::PROJECTION_MATRIX, m.as_mut_ptr());
            assert!((m[0] - 0.02).abs() < 1e-7);
            assert!((m[5] - (-0.04)).abs() < 1e-7);
            assert_eq!(m[15], 1.0);
            let mut vp = [7i32; 4];
            e.Viewport(1, 2, 300, 200);
            e.GetIntegerv(gl::VIEWPORT, vp.as_mut_ptr());
            assert_eq!(vp, [1, 2, 300, 200]);
            // an unknown parameter leaves zeros and is counted
            let mut z = [5.0f32; 1];
            e.GetFloatv(0x1234, z.as_mut_ptr());
            assert_eq!(z, [0.0]);
            let mut names = [0u32; 3];
            e.GenTextures(3, names.as_mut_ptr());
            assert_eq!(names, [1, 2, 3]);
            assert_eq!(e.IsEnabled(gl::BLEND), gl::FALSE);
            e.Enable(gl::BLEND);
            assert_eq!(e.IsEnabled(gl::BLEND), gl::TRUE);
            assert_eq!(e.CheckFramebufferStatusEXT(gl::FRAMEBUFFER_EXT), gl::FRAMEBUFFER_COMPLETE_EXT);
            let p = e.GetString(gl::EXTENSIONS);
            assert!(!p.is_null());
            assert_eq!(std::ffi::CStr::from_ptr(p as *const _).to_str().unwrap(), "GL_NV_fog_distance");
            assert_eq!(*e.GetString(gl::VENDOR), 0);
            let mut avail = [0i32; 1];
            e.GetQueryObjectiv(1, 0x8867, avail.as_mut_ptr());
            assert_eq!(avail, [1]);
            let mut mode = [0i32; 1];
            e.GetTexEnviv(gl::TEXTURE_2D, gl::TEXTURE_ENV_MODE, mode.as_mut_ptr());
            assert_eq!(mode, [gl::MODULATE as i32]);
        }
    }

    #[test]
    fn setting_what_is_set_already_keeps_the_epoch_and_a_change_moves_it() {
        let e = Emu::detached();
        let epoch = || e.run_pure(|| 0, |i| i.epoch);
        // (each case: the command, whether the epoch moves)
        let check = |what: &str, moves: bool, f: &dyn Fn()| {
            let before = epoch();
            f();
            assert_eq!(epoch() != before, moves, "{what}");
        };
        unsafe {
            check("enable blend", true, &|| e.Enable(gl::BLEND));
            check("enable blend again", false, &|| e.Enable(gl::BLEND));
            check("disable blend", true, &|| e.Disable(gl::BLEND));
            check("disable blend again", false, &|| e.Disable(gl::BLEND));
            check("disable an unknown capability", true, &|| e.Disable(0x1234));
            check("the unit selector", false, &|| e.ActiveTexture(gl::TEXTURE1));
            check("texture 2D on unit 1", true, &|| e.Enable(gl::TEXTURE_2D));
            check("texture 2D on unit 1 again", false, &|| e.Enable(gl::TEXTURE_2D));
            check("back to unit 0", false, &|| e.ActiveTexture(gl::TEXTURE0));
            check("texture 2D on unit 0 (off there)", true, &|| e.Enable(gl::TEXTURE_2D));
            check("colour material copies the colour each time", true, &|| e.Enable(gl::COLOR_MATERIAL));
            check("colour material again", true, &|| e.Enable(gl::COLOR_MATERIAL));
            check("blend function", true, &|| e.BlendFunc(gl::SRC_ALPHA, gl::ONE_MINUS_SRC_ALPHA));
            check("blend function again", false, &|| e.BlendFunc(gl::SRC_ALPHA, gl::ONE_MINUS_SRC_ALPHA));
            check("depth function", true, &|| e.DepthFunc(gl::EQUAL));
            check("depth function again", false, &|| e.DepthFunc(gl::EQUAL));
            check("depth mask", true, &|| e.DepthMask(gl::FALSE));
            check("depth mask again", false, &|| e.DepthMask(gl::FALSE));
            check("alpha function", true, &|| e.AlphaFunc(gl::GREATER, 0.1));
            check("alpha function again", false, &|| e.AlphaFunc(gl::GREATER, 0.1));
            // (the reference is kept clamped: 2.0 is 1.0, and 1.0 then sets what is set)
            check("alpha reference above 1", true, &|| e.AlphaFunc(gl::GREATER, 2.0));
            check("alpha reference 1", false, &|| e.AlphaFunc(gl::GREATER, 1.0));
            // inside a display list every command counts
            e.NewList(1, gl::COMPILE);
            check("blend function in a list", true, &|| e.BlendFunc(gl::SRC_ALPHA, gl::ONE_MINUS_SRC_ALPHA));
            check("enable in a list", true, &|| e.Enable(gl::BLEND));
            check("the unit selector in a list", true, &|| e.ActiveTexture(gl::TEXTURE0));
            e.EndList();
        }
    }

    #[test]
    fn a_read_without_a_frame_leaves_the_buffer_alone() {
        let e = Emu::detached();
        let mut px = [9u8; 12];
        unsafe { e.ReadPixels(0, 0, 2, 2, gl::RGB, gl::UNSIGNED_BYTE, px.as_mut_ptr() as *mut _) };
        assert_eq!(px, [9u8; 12]);
        // other formats are refused
        unsafe { e.ReadPixels(0, 0, 2, 2, gl::DEPTH_COMPONENT, gl::FLOAT, px.as_mut_ptr() as *mut _) };
        assert_eq!(px, [9u8; 12]);
    }

    #[test]
    fn the_commands_that_are_not_drawn_are_counted_and_ignored() {
        let e = Emu::detached();
        unsafe {
            e.BeginQuery(0x8914, 1);
            e.BindFramebufferEXT(gl::FRAMEBUFFER_EXT, 3);
            e.GetTexImage(gl::TEXTURE_2D, 0, gl::RGBA, gl::UNSIGNED_BYTE, std::ptr::null_mut());
            let z = [0u8; 2];
            e.CallLists(1, 0x1407, z.as_ptr() as *const _);
        }
        let n = e.run(|| 0, |i| (i.unsup.total(), i.unsup.count("glBeginQuery")));
        assert_eq!(n, (4, 1));
    }

    #[test]
    fn the_light_commands_read_their_parameters_and_the_gets_give_them_back() {
        let e = Emu::detached();
        unsafe {
            e.Lightfv(gl::LIGHT0, gl::DIFFUSE, [0.1f32, 0.2, 0.3, 1.0].as_ptr());
            e.Lightfv(gl::LIGHT0, gl::POSITION, [0.0f32, 1.0, 0.0, 0.0].as_ptr());
            e.LightModelfv(gl::LIGHT_MODEL_AMBIENT, [0.4f32, 0.4, 0.4, 1.0].as_ptr());
            let mut v = [9.0f32; 4];
            e.GetLightfv(gl::LIGHT0, gl::DIFFUSE, v.as_mut_ptr());
            assert_eq!(v, [0.1, 0.2, 0.3, 1.0]);
            e.GetLightfv(gl::LIGHT0, gl::POSITION, v.as_mut_ptr());
            assert_eq!(v, [0.0, 1.0, 0.0, 0.0]);
            e.GetMaterialfv(gl::FRONT, gl::DIFFUSE, v.as_mut_ptr());
            assert_eq!(v, [0.8, 0.8, 0.8, 1.0]);
            let mut a = [0.0f32; 4];
            e.GetFloatv(gl::LIGHT_MODEL_AMBIENT, a.as_mut_ptr());
            assert_eq!(a, [0.4, 0.4, 0.4, 1.0]);
            // an unknown parameter is zeros and counted
            e.GetLightfv(gl::LIGHT0, 0x1234, v.as_mut_ptr());
            assert_eq!(v[0], 0.0);
            e.TexGeni(gl::S, gl::TEXTURE_GEN_MODE, gl::OBJECT_LINEAR as i32);
            e.TexGenfv(gl::S, gl::OBJECT_PLANE, [0.0f32, 1.0, 0.0, 0.0].as_ptr());
            e.PolygonOffset(-3.0, -3.0);
            e.LineWidth(2.0);
            e.LogicOp(gl::OR_REVERSE);
        }
        let (total, st) = e.run(|| 0, |i| (i.unsup.total(), (i.st.polygon_offset, i.st.line_width, i.st.logic_op, i.st.texgen.object_plane[0])));
        assert_eq!(total, 1);
        assert_eq!(st, ([-3.0, -3.0], 2.0, gl::OR_REVERSE, [0.0, 1.0, 0.0, 0.0]));
    }

    #[test]
    fn lists_made_through_the_api_replay_through_it() {
        let e = Emu::detached();
        unsafe {
            let id = e.GenLists(2);
            e.NewList(id, gl::COMPILE);
            e.Translatef(1.0, 0.0, 0.0);
            e.EndList();
            e.NewList(id + 1, gl::COMPILE);
            e.CallList(id);
            e.Translatef(0.0, 1.0, 0.0);
            e.EndList();
            let ids = [id + 1, id];
            e.CallLists(2, gl::UNSIGNED_INT, ids.as_ptr() as *const _);
            let mut m = [0.0f32; 16];
            e.GetFloatv(gl::MODELVIEW_MATRIX, m.as_mut_ptr());
            assert_eq!((m[12], m[13]), (2.0, 1.0));
            e.DeleteLists(id, 2);
            e.CallList(id);
            e.GetFloatv(gl::MODELVIEW_MATRIX, m.as_mut_ptr());
            assert_eq!((m[12], m[13]), (2.0, 1.0));
        }
    }

    #[test]
    fn pixels_read_back_in_rows_are_what_gl_rows_gives() {
        // 2 x 2 RGBA, row 0 on top: GL reads from the bottom
        let rgba = [1, 1, 1, 255, 2, 2, 2, 255, 3, 3, 3, 255, 4, 4, 4, 255];
        let mut out = [0u8; 12];
        crate::present::gl_rows(&rgba, 2, 2, (0, 0, 2, 2), 3, &mut out);
        assert_eq!(out, [3, 3, 3, 4, 4, 4, 1, 1, 1, 2, 2, 2]);
    }
}

//! The `GlApi` of the emulator: every GL command the client uses, forwarded to `calls.rs` (or counted as unsupported). There is one method
//! per command of render-gl's generated trait; a command the client starts using later makes this file fail to compile until it is added
//! here, which is the point (an unhandled command must not be a silent no-op).

#![allow(non_snake_case, clippy::too_many_arguments)]

use std::ffi::c_void;
use std::sync::{Arc, Mutex};

use render_gl::gl::{self, types, GlApi};
use render_gl::lens;

use super::glenum as g;
use super::{Emu, Inner};
use crate::frame::Renderer;

fn tag_now() -> usize {
    render_gl::emu_tag::get() as usize
}

impl Emu {
    #[inline]
    fn call<R>(&self, f: impl FnOnce(&mut Inner) -> R) -> R {
        self.run(tag_now, f)
    }

    /// A command the emulator does not draw yet.
    fn unsupported(&self, what: &'static str) {
        self.call(|i| i.unsupported(what));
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
        self.call(|i| i.c_active_texture(texture));
    }

    unsafe fn AlphaFunc(&self, func: types::GLenum, ref_: types::GLfloat) {
        self.call(|i| i.c_alpha_func(func, ref_));
    }

    unsafe fn Begin(&self, mode: types::GLenum) {
        self.call(|i| i.c_begin(mode));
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
        self.call(|i| i.c_bind_texture(target, texture));
    }

    unsafe fn BlendFunc(&self, sfactor: types::GLenum, dfactor: types::GLenum) {
        self.call(|i| i.c_blend_func(sfactor, dfactor));
    }

    unsafe fn CallList(&self, _list: types::GLuint) {
        self.unsupported("glCallList");
    }

    unsafe fn CallLists(&self, _n: types::GLsizei, _type_: types::GLenum, _lists: *const c_void) {
        self.unsupported("glCallLists");
    }

    unsafe fn CheckFramebufferStatusEXT(&self, _target: types::GLenum) -> types::GLenum {
        gl::FRAMEBUFFER_COMPLETE_EXT
    }

    unsafe fn Clear(&self, mask: types::GLbitfield) {
        self.call(|i| i.c_clear(mask));
    }

    unsafe fn ClearColor(&self, red: types::GLfloat, green: types::GLfloat, blue: types::GLfloat, alpha: types::GLfloat) {
        self.call(|i| i.c_clear_color(red, green, blue, alpha));
    }

    unsafe fn ClearDepth(&self, depth: types::GLdouble) {
        self.call(|i| i.c_clear_depth(depth));
    }

    unsafe fn ClientActiveTexture(&self, texture: types::GLenum) {
        self.call(|i| i.c_client_active_texture(texture));
    }

    unsafe fn Color3f(&self, red: types::GLfloat, green: types::GLfloat, blue: types::GLfloat) {
        self.call(|i| i.c_color4f(red, green, blue, 1.0));
    }

    unsafe fn Color4f(&self, red: types::GLfloat, green: types::GLfloat, blue: types::GLfloat, alpha: types::GLfloat) {
        self.call(|i| i.c_color4f(red, green, blue, alpha));
    }

    unsafe fn Color4ub(&self, red: types::GLubyte, green: types::GLubyte, blue: types::GLubyte, alpha: types::GLubyte) {
        self.call(|i| i.c_color4ub(red, green, blue, alpha));
    }

    unsafe fn ColorMask(&self, red: types::GLboolean, green: types::GLboolean, blue: types::GLboolean, alpha: types::GLboolean) {
        self.call(|i| i.c_color_mask(red, green, blue, alpha));
    }

    unsafe fn ColorMaterial(&self, _face: types::GLenum, _mode: types::GLenum) {
        self.unsupported("glColorMaterial");
    }

    unsafe fn ColorPointer(&self, size: types::GLint, type_: types::GLenum, stride: types::GLsizei, pointer: *const c_void) {
        self.call(|i| i.c_color_pointer(size, type_, stride, pointer as usize));
    }

    unsafe fn CopyTexSubImage2D(
        &self,
        _target: types::GLenum,
        _level: types::GLint,
        _xoffset: types::GLint,
        _yoffset: types::GLint,
        _x: types::GLint,
        _y: types::GLint,
        _width: types::GLsizei,
        _height: types::GLsizei,
    ) {
        self.unsupported("glCopyTexSubImage2D");
    }

    unsafe fn CullFace(&self, mode: types::GLenum) {
        self.call(|i| i.c_cull_face(mode));
    }

    unsafe fn DeleteLists(&self, _list: types::GLuint, _range: types::GLsizei) {
        // (list names are never reused, and no list holds anything yet)
    }

    unsafe fn DeleteTextures(&self, n: types::GLsizei, textures: *const types::GLuint) {
        // SAFETY: GL's contract: `textures` has `n` names
        let names = unsafe { read(textures, n.max(0) as usize) }.to_vec();
        self.call(|i| i.c_delete_textures(&names));
    }

    unsafe fn DepthFunc(&self, func: types::GLenum) {
        self.call(|i| i.c_depth_func(func));
    }

    unsafe fn DepthMask(&self, flag: types::GLboolean) {
        self.call(|i| i.c_depth_mask(flag));
    }

    unsafe fn Disable(&self, cap: types::GLenum) {
        self.call(|i| i.c_enable(cap, false));
    }

    unsafe fn DisableClientState(&self, array: types::GLenum) {
        self.call(|i| i.c_client_state(array, false));
    }

    unsafe fn DrawArrays(&self, mode: types::GLenum, first: types::GLint, count: types::GLsizei) {
        // SAFETY: the game's contract for client arrays (the tesselator's vertices outlive the call)
        self.call(|i| unsafe { i.c_draw_arrays(mode, first, count) });
    }

    unsafe fn Enable(&self, cap: types::GLenum) {
        self.call(|i| i.c_enable(cap, true));
    }

    unsafe fn EnableClientState(&self, array: types::GLenum) {
        self.call(|i| i.c_client_state(array, true));
    }

    unsafe fn End(&self) {
        self.call(|i| i.c_end());
    }

    unsafe fn EndList(&self) {
        self.call(|i| i.c_end_list());
    }

    unsafe fn EndQuery(&self, _target: types::GLenum) {
        self.unsupported("glEndQuery");
    }

    unsafe fn Finish(&self) {}

    unsafe fn Flush(&self) {}

    unsafe fn Fogf(&self, pname: types::GLenum, param: types::GLfloat) {
        self.call(|i| i.c_fog_f(pname, param));
    }

    unsafe fn Fogfv(&self, pname: types::GLenum, params: *const types::GLfloat) {
        // SAFETY: GL's contract: the parameter count is the one the pname defines
        let v = unsafe { read(params, lens::fog_len(pname)) }.to_vec();
        self.call(|i| i.c_fog_fv(pname, &v));
    }

    unsafe fn Fogi(&self, pname: types::GLenum, param: types::GLint) {
        self.call(|i| i.c_fog_i(pname, param));
    }

    unsafe fn FramebufferRenderbufferEXT(&self, _target: types::GLenum, _attachment: types::GLenum, _renderbuffertarget: types::GLenum, _renderbuffer: types::GLuint) {
        self.unsupported("glFramebufferRenderbufferEXT");
    }

    unsafe fn GenFramebuffersEXT(&self, n: types::GLsizei, framebuffers: *mut types::GLuint) {
        let names = self.call(|i| i.c_gen_names(n));
        // SAFETY: GL's contract: `framebuffers` has room for `n` names
        unsafe { write_out(framebuffers, names.len(), names.iter().copied()) };
    }

    unsafe fn GenLists(&self, range: types::GLsizei) -> types::GLuint {
        self.call(|i| i.c_gen_lists(range))
    }

    unsafe fn GenQueries(&self, n: types::GLsizei, ids: *mut types::GLuint) {
        let names = self.call(|i| i.c_gen_names(n));
        // SAFETY: GL's contract: `ids` has room for `n` names
        unsafe { write_out(ids, names.len(), names.iter().copied()) };
    }

    unsafe fn GenRenderbuffersEXT(&self, n: types::GLsizei, renderbuffers: *mut types::GLuint) {
        let names = self.call(|i| i.c_gen_names(n));
        // SAFETY: GL's contract: `renderbuffers` has room for `n` names
        unsafe { write_out(renderbuffers, names.len(), names.iter().copied()) };
    }

    unsafe fn GenTextures(&self, n: types::GLsizei, textures: *mut types::GLuint) {
        let names = self.call(|i| i.c_gen_textures(n));
        // SAFETY: GL's contract: `textures` has room for `n` names
        unsafe { write_out(textures, names.len(), names.iter().copied()) };
    }

    unsafe fn GetBooleanv(&self, pname: types::GLenum, data: *mut types::GLboolean) {
        let vals = self.call(|i| i.c_get(pname));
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
        let vals = self.call(|i| i.c_get(pname));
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
        let vals = self.call(|i| i.c_get(pname));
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

    unsafe fn GetLightfv(&self, _light: types::GLenum, _pname: types::GLenum, _params: *mut types::GLfloat) {
        self.unsupported("glGetLightfv");
    }

    unsafe fn GetMaterialfv(&self, _face: types::GLenum, _pname: types::GLenum, _params: *mut types::GLfloat) {
        self.unsupported("glGetMaterialfv");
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

    unsafe fn GetString(&self, _name: types::GLenum) -> *const types::GLubyte {
        // an empty, NUL-terminated string: no extensions, no vendor (so the game asks for nothing the emulator lacks)
        static EMPTY: [u8; 1] = [0];
        EMPTY.as_ptr()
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
        self.call(|i| i.c_is_enabled(cap))
    }

    unsafe fn LightModelfv(&self, _pname: types::GLenum, _params: *const types::GLfloat) {
        self.unsupported("glLightModelfv");
    }

    unsafe fn Lightfv(&self, _light: types::GLenum, _pname: types::GLenum, _params: *const types::GLfloat) {
        self.unsupported("glLightfv");
    }

    unsafe fn LineWidth(&self, _width: types::GLfloat) {
        self.unsupported("glLineWidth");
    }

    unsafe fn LoadIdentity(&self) {
        self.call(|i| i.c_load_identity());
    }

    unsafe fn LogicOp(&self, _opcode: types::GLenum) {
        self.unsupported("glLogicOp");
    }

    unsafe fn MatrixMode(&self, mode: types::GLenum) {
        self.call(|i| i.c_matrix_mode(mode));
    }

    unsafe fn MultMatrixf(&self, m: *const types::GLfloat) {
        // SAFETY: GL's contract: 16 floats
        self.call(|i| unsafe { i.c_mult_matrix(m) });
    }

    unsafe fn MultiTexCoord2f(&self, target: types::GLenum, s: types::GLfloat, t: types::GLfloat) {
        self.call(|i| i.c_multi_tex_coord2f(target, s, t));
    }

    unsafe fn NewList(&self, _list: types::GLuint, mode: types::GLenum) {
        self.call(|i| i.c_new_list(mode));
    }

    unsafe fn Normal3b(&self, nx: types::GLbyte, ny: types::GLbyte, nz: types::GLbyte) {
        self.call(|i| i.c_normal3b(nx, ny, nz));
    }

    unsafe fn Normal3f(&self, nx: types::GLfloat, ny: types::GLfloat, nz: types::GLfloat) {
        self.call(|i| i.c_normal3f(nx, ny, nz));
    }

    unsafe fn NormalPointer(&self, type_: types::GLenum, stride: types::GLsizei, pointer: *const c_void) {
        self.call(|i| i.c_normal_pointer(type_, stride, pointer as usize));
    }

    unsafe fn Ortho(&self, left: types::GLdouble, right: types::GLdouble, bottom: types::GLdouble, top: types::GLdouble, z_near: types::GLdouble, z_far: types::GLdouble) {
        self.call(|i| i.c_ortho(left, right, bottom, top, z_near, z_far));
    }

    unsafe fn PixelStorei(&self, pname: types::GLenum, param: types::GLint) {
        self.call(|i| i.c_pixel_store(pname, param));
    }

    unsafe fn PolygonOffset(&self, _factor: types::GLfloat, _units: types::GLfloat) {
        self.unsupported("glPolygonOffset");
    }

    unsafe fn PopMatrix(&self) {
        self.call(|i| i.c_pop_matrix());
    }

    unsafe fn PushMatrix(&self) {
        self.call(|i| i.c_push_matrix());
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
        self.call(|i| {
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
        self.call(|i| i.c_rotate(angle, x, y, z));
    }

    unsafe fn Scalef(&self, x: types::GLfloat, y: types::GLfloat, z: types::GLfloat) {
        self.call(|i| i.c_scale(x, y, z));
    }

    unsafe fn ShadeModel(&self, mode: types::GLenum) {
        self.call(|i| i.c_shade_model(mode));
    }

    unsafe fn TexCoord2d(&self, s: types::GLdouble, t: types::GLdouble) {
        self.call(|i| i.c_tex_coord2f(s as f32, t as f32));
    }

    unsafe fn TexCoord2f(&self, s: types::GLfloat, t: types::GLfloat) {
        self.call(|i| i.c_tex_coord2f(s, t));
    }

    unsafe fn TexCoordPointer(&self, size: types::GLint, type_: types::GLenum, stride: types::GLsizei, pointer: *const c_void) {
        self.call(|i| i.c_tex_coord_pointer(size, type_, stride, pointer as usize));
    }

    unsafe fn TexGenfv(&self, _coord: types::GLenum, _pname: types::GLenum, _params: *const types::GLfloat) {
        self.unsupported("glTexGenfv");
    }

    unsafe fn TexGeni(&self, _coord: types::GLenum, _pname: types::GLenum, _param: types::GLint) {
        self.unsupported("glTexGeni");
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
        self.call(|i| unsafe { i.c_tex_image2d(target, level, width, height, border, format, type_, pixels) });
    }

    unsafe fn TexParameterf(&self, target: types::GLenum, pname: types::GLenum, param: types::GLfloat) {
        self.call(|i| i.c_tex_parameter(target, pname, param as i64));
    }

    unsafe fn TexParameteri(&self, target: types::GLenum, pname: types::GLenum, param: types::GLint) {
        self.call(|i| i.c_tex_parameter(target, pname, i64::from(param)));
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
        // SAFETY: GL's contract: `pixels` is the described image
        self.call(|i| unsafe { i.c_tex_sub_image2d(target, level, xoffset, yoffset, width, height, format, type_, pixels) });
    }

    unsafe fn Translatef(&self, x: types::GLfloat, y: types::GLfloat, z: types::GLfloat) {
        self.call(|i| i.c_translate(x, y, z));
    }

    unsafe fn Vertex3d(&self, x: types::GLdouble, y: types::GLdouble, z: types::GLdouble) {
        self.call(|i| i.c_vertex(x as f32, y as f32, z as f32));
    }

    unsafe fn Vertex3f(&self, x: types::GLfloat, y: types::GLfloat, z: types::GLfloat) {
        self.call(|i| i.c_vertex(x, y, z));
    }

    unsafe fn VertexPointer(&self, size: types::GLint, type_: types::GLenum, stride: types::GLsizei, pointer: *const c_void) {
        self.call(|i| i.c_vertex_pointer(size, type_, stride, pointer as usize));
    }

    unsafe fn Viewport(&self, x: types::GLint, y: types::GLint, width: types::GLsizei, height: types::GLsizei) {
        self.call(|i| i.c_viewport(x, y, width, height));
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
    // the game's start-up GL state (the GL path sets it on its context in `init_gl_state`)
    emu.run(|| 0, |i| i.st = super::state::GlState::game_start());
    // (kept for the whole process: the dispatch layer wants a `'static` backend; `Renderer::drop` shuts it down)
    let leaked: &'static Arc<Emu> = Box::leak(Box::new(Arc::clone(&emu)));
    if !gl::register_api(&**leaked) {
        emu.run(|| 0, |i| i.shutdown_now());
        return false;
    }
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
            assert_eq!(*p, 0);
            let mut avail = [0i32; 1];
            e.GetQueryObjectiv(1, 0x8867, avail.as_mut_ptr());
            assert_eq!(avail, [1]);
            let mut mode = [0i32; 1];
            e.GetTexEnviv(gl::TEXTURE_2D, gl::TEXTURE_ENV_MODE, mode.as_mut_ptr());
            assert_eq!(mode, [gl::MODULATE as i32]);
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
    fn the_unsupported_commands_are_counted_and_ignored() {
        let e = Emu::detached();
        unsafe {
            e.Lightfv(gl::LIGHT0, gl::POSITION, std::ptr::null());
            e.LineWidth(2.0);
            e.CallList(3);
            e.CopyTexSubImage2D(gl::TEXTURE_2D, 0, 0, 0, 0, 0, 16, 16);
        }
        let n = e.run(|| 0, |i| (i.unsup.total(), i.unsup.count("glCallList")));
        assert_eq!(n, (4, 1));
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

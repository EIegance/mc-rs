//! The original-style OpenGL backend: the fixed-function GL calls 1.6.4 makes through LWJGL (`GL11`), the
//! `Tesselator`, LWJGL's `Project.gluPerspective`, and texture upload as `TextureUtil` does it.
//!
//! Everything here must reproduce what the original draws, call for call where it matters (matrix order, blend
//! state, texture coordinates as `float`s); the Vulkan backend (`render-vk`) will be a separate, optional crate.

#![allow(clippy::too_many_arguments)]

/// Raw GL 2.1 compatibility-profile bindings (generated). Call [`load`] once with the context's loader first.
#[allow(clippy::all, non_upper_case_globals, non_snake_case, unused, unsafe_op_in_unsafe_fn)]
pub mod gl {
    include!(concat!(env!("OUT_DIR"), "/gl_bindings.rs"));
}

/// The lengths of the GL commands' pointer arguments (the trace and a backend behind the dispatch layer read them).
pub mod lens;

/// The subsystem tag of the Vulkan emulator's profile (`MC_EMU_PROFILE`): the caller says what it is drawing.
pub mod emu_tag;

/// The GL call trace (feature `gl-trace`, `MC_GL_TRACE=<file>`; docs/decisions/pending/s0-gl-trace.md).
#[cfg(feature = "gl-trace")]
mod trace;

/// Marks the end of a frame in the GL call trace: the client calls it right after each `swap_buffers`. A no-op without the
/// feature `gl-trace` (and without `MC_GL_TRACE`).
#[inline]
pub fn trace_frame() {
    #[cfg(feature = "gl-trace")]
    trace::frame();
}

/// Writes the buffered GL call trace to its file; the client calls it before it exits. A no-op without the feature `gl-trace`
/// (with `vulkan` and the `ForwardApi` backend registered it prints the number of forwarded calls to stderr).
#[inline]
pub fn trace_flush() {
    #[cfg(feature = "gl-trace")]
    trace::flush();
    // the test backend says how many calls went through it (the proof that the dispatch layer was in use)
    #[cfg(feature = "vulkan")]
    {
        let n = gl::FORWARDED.load(std::sync::atomic::Ordering::Relaxed);
        if n > 0 {
            eprintln!("[render-gl] GL dispatch: ForwardApi forwarded {n} calls");
        }
    }
}

/// Loads the GL function pointers. With the feature `vulkan` and `MC_GL_FORWARD=1` it also registers the test backend
/// ([`gl::ForwardApi`]: every call goes through the dispatch layer and on to raw GL).
pub fn load(loader: impl FnMut(&'static str) -> *const std::ffi::c_void) {
    gl::load_with(loader);
    #[cfg(feature = "vulkan")]
    if forward_requested(std::env::var_os("MC_GL_FORWARD").as_deref()) {
        register_forward_api();
    }
}

/// `MC_GL_FORWARD=1` (exactly) asks for the test backend.
#[cfg(feature = "vulkan")]
fn forward_requested(v: Option<&std::ffi::OsStr>) -> bool {
    v.is_some_and(|v| v == "1")
}

/// Registers [`gl::ForwardApi`], the backend that forwards every dispatched call to raw GL (tests: a trace through it must equal
/// the trace of raw GL). False when a backend is registered already.
#[cfg(feature = "vulkan")]
pub fn register_forward_api() -> bool {
    gl::register_api(&gl::ForwardApi)
}

/// The generator's emitters, unit-tested here (`build.rs` includes the same file).
#[cfg(test)]
#[path = "../gen/emit.rs"]
mod emit;

/// `Tesselator.INSTANCE`: buffers one primitive batch (`begin(mode)` .. `end()`) in vanilla's interleaved layout -
/// 32 bytes per vertex: position (3 floats), texture coordinates (2 floats), colour (4 unsigned bytes), normal
/// (3 signed bytes), the lightmap coordinate (2 shorts: block light, sky light) - and draws it with vertex arrays
/// (`glDrawArrays`) exactly as the original does, so the GL converts the very same bytes.
pub struct Tesselator {
    buf: Vec<u32>,
    vertex_count: i32,
    mode: u32,
    tesselating: bool,
    colored: bool,
    textured: bool,
    has_brightness: bool,
    has_normals: bool,
    uncolored: bool,
    u: f64,
    v: f64,
    brightness: i32,
    color: u32,
    normals: u32,
    offset: (f64, f64, f64),
}

impl Default for Tesselator {
    fn default() -> Self {
        Self::new()
    }
}

impl Tesselator {
    pub fn new() -> Self {
        Self {
            buf: Vec::new(),
            vertex_count: 0,
            mode: gl::QUADS,
            tesselating: false,
            colored: false,
            textured: false,
            has_brightness: false,
            has_normals: false,
            uncolored: false,
            u: 0.0,
            v: 0.0,
            brightness: 0,
            color: 0,
            normals: 0,
            offset: (0.0, 0.0, 0.0),
        }
    }

    /// `begin()` = `begin(GL_QUADS)`.
    pub fn begin(&mut self) {
        self.begin_mode(gl::QUADS);
    }

    /// `begin(mode)`: resets the colour, texture, brightness and normal flags.
    pub fn begin_mode(&mut self, mode: u32) {
        assert!(!self.tesselating, "Already tesselating!");
        self.tesselating = true;
        self.buf.clear();
        self.vertex_count = 0;
        self.mode = mode;
        self.has_normals = false;
        self.colored = false;
        self.textured = false;
        self.has_brightness = false;
        self.uncolored = false;
    }

    /// `texture(u, v)`.
    pub fn texture(&mut self, u: f64, v: f64) {
        self.textured = true;
        self.u = u;
        self.v = v;
    }

    /// `brightness(int)`: the lightmap coordinate (`skyLight << 20 | blockLight << 4`), two `GL_SHORT`s on unit 1.
    pub fn brightness(&mut self, brightness: i32) {
        self.has_brightness = true;
        self.brightness = brightness;
    }

    /// `color(int rgb)` = alpha 255.
    pub fn color_rgb(&mut self, rgb: i32) {
        self.color_rgb_alpha(rgb, 255);
    }

    /// `color(int rgb, int alpha)`.
    pub fn color_rgb_alpha(&mut self, rgb: i32, alpha: i32) {
        self.color_i(rgb >> 16 & 0xFF, rgb >> 8 & 0xFF, rgb & 0xFF, alpha);
    }

    /// `color(float r, float g, float b)` -> `(int)(r * 255.0F)` ...
    pub fn color_f3(&mut self, r: f32, g: f32, b: f32) {
        self.color_i((r * 255.0) as i32, (g * 255.0) as i32, (b * 255.0) as i32, 255);
    }

    /// `color(float r, float g, float b, float a)`.
    pub fn color_f(&mut self, r: f32, g: f32, b: f32, a: f32) {
        self.color_i((r * 255.0) as i32, (g * 255.0) as i32, (b * 255.0) as i32, (a * 255.0) as i32);
    }

    /// `color(int r, int g, int b, int a)`: clamped to 0..255; ignored after `uncolored()`.
    pub fn color_i(&mut self, r: i32, g: i32, b: i32, a: i32) {
        if self.uncolored {
            return;
        }
        let c = |v: i32| v.clamp(0, 255) as u32;
        self.colored = true;
        // little endian: the bytes r, g, b, a in memory
        self.color = c(a) << 24 | c(b) << 16 | c(g) << 8 | c(r);
    }

    /// `uncolored()`: later colour calls are ignored for this batch.
    pub fn uncolored(&mut self) {
        self.uncolored = true;
    }

    /// `normal(x, y, z)`: three signed bytes.
    pub fn normal(&mut self, x: f32, y: f32, z: f32) {
        self.has_normals = true;
        let (a, b, c) = ((x * 127.0) as i8 as u32, (y * 127.0) as i8 as u32, (z * 127.0) as i8 as u32);
        self.normals = a & 255 | (b & 255) << 8 | (c & 255) << 16;
    }

    /// The offset in force (see [`Tesselator::offset`]).
    pub fn current_offset(&self) -> (f64, f64, f64) {
        self.offset
    }

    /// `offset(x, y, z)`: added to every vertex (in double precision, before the float conversion).
    pub fn offset(&mut self, x: f64, y: f64, z: f64) {
        self.offset = (x, y, z);
    }

    /// `addOffset(x, y, z)`.
    pub fn add_offset(&mut self, x: f32, y: f32, z: f32) {
        self.offset.0 += x as f64;
        self.offset.1 += y as f64;
        self.offset.2 += z as f64;
    }

    /// `vertex(x, y, z, u, v)`.
    pub fn vertex_uv(&mut self, x: f64, y: f64, z: f64, u: f64, v: f64) {
        self.texture(u, v);
        self.vertex(x, y, z);
    }

    /// `vertex(x, y, z)`.
    pub fn vertex(&mut self, x: f64, y: f64, z: f64) {
        let mut v = [0u32; 8];
        if self.textured {
            v[3] = (self.u as f32).to_bits();
            v[4] = (self.v as f32).to_bits();
        }
        if self.has_brightness {
            v[7] = self.brightness as u32;
        }
        if self.colored {
            v[5] = self.color;
        }
        if self.has_normals {
            v[6] = self.normals;
        }
        v[0] = ((x + self.offset.0) as f32).to_bits();
        v[1] = ((y + self.offset.1) as f32).to_bits();
        v[2] = ((z + self.offset.2) as f32).to_bits();
        self.buf.extend_from_slice(&v);
        self.vertex_count += 1;
    }

    /// The vertices of the batch so far.
    pub fn vertex_count(&self) -> i32 {
        self.vertex_count
    }

    /// Adds, for each whole quad from vertex `first` on that faces up (the winding's normal has a positive y: a water surface), the same quad
    /// facing the other way (its vertices in the reverse order: 0, 3, 2, 1), right after the quads (the translucent sort's water surfaces, seen
    /// from below once the back faces are culled; modern draws them so too). Side and bottom quads are not doubled: their reversed copy would
    /// show, from above through the surface, the water's inner faces against air (ICEWATER-1: "you can see where there is no water below").
    pub fn mirror_up_quads_from(&mut self, first: i32) {
        let (from, to) = (first.max(0) as usize * 8, self.vertex_count.max(0) as usize * 8);
        if from >= to {
            return;
        }
        let quads = (to - from) / 32;
        let mut mirrored = 0;
        for q in 0..quads {
            let base = from + q * 32;
            let p = |k: usize| {
                let at = base + k * 8;
                [f32::from_bits(self.buf[at]), f32::from_bits(self.buf[at + 1]), f32::from_bits(self.buf[at + 2])]
            };
            let (p0, p1, p2) = (p(0), p(1), p(2));
            let (e1, e2) = ([p1[0] - p0[0], p1[1] - p0[1], p1[2] - p0[2]], [p2[0] - p0[0], p2[1] - p0[1], p2[2] - p0[2]]);
            if e1[2] * e2[0] - e1[0] * e2[2] <= 0.0 {
                continue;
            }
            for k in [0usize, 3, 2, 1] {
                let at = base + k * 8;
                self.buf.extend_from_within(at..at + 8);
            }
            mirrored += 1;
        }
        self.vertex_count += mirrored * 4;
    }

    /// `end()` (vanilla `draw()`): draws the batch with vertex arrays and returns the bytes it held.
    pub fn end(&mut self) -> i32 {
        let mut b = self.take();
        b.draw();
        let n = b.data.len() as i32 * 4;
        // the vertex array goes back to the tesselator: the next batch reuses its allocation
        b.data.clear();
        self.buf = b.data;
        n
    }

    /// Swaps the vertex buffer for `buf` (emptied; its capacity is what the next batch grows into) and returns the old one. A caller that
    /// builds many batches with [`Tesselator::take`] keeps the allocations going round instead of growing a new buffer for each.
    pub fn set_buffer(&mut self, mut buf: Vec<u32>) -> Vec<u32> {
        assert!(!self.tesselating, "Already tesselating!");
        buf.clear();
        std::mem::replace(&mut self.buf, buf)
    }

    /// Ends the batch without drawing: the packed vertices, to draw later (chunk lists are built off the GL thread).
    pub fn take(&mut self) -> TessBuffer {
        assert!(self.tesselating, "Not tesselating!");
        self.tesselating = false;
        let b = TessBuffer {
            data: std::mem::take(&mut self.buf),
            vertex_count: self.vertex_count,
            mode: self.mode,
            textured: self.textured,
            colored: self.colored,
            has_brightness: self.has_brightness,
            has_normals: self.has_normals,
        };
        self.vertex_count = 0;
        b
    }
}

/// N2 (`docs/CLIENT_PERF_VULKAN.md` 6.1a): with the Vulkan renderer's native 2D path (`gui_path=native`) a finished tesselator batch is
/// handed to the renderer whole - one call instead of the dozen GL calls of [`TessBuffer::draw`], which the renderer makes itself in the
/// same order. The hook returns false when it did not take the batch. Never set with the GL renderer, so its GL calls are what they were.
#[cfg(feature = "vulkan")]
static TESS_HOOK: std::sync::OnceLock<fn(&TessBuffer) -> bool> = std::sync::OnceLock::new();

/// Sets the hook of [`TESS_HOOK`] (once; false when one is set already).
#[cfg(feature = "vulkan")]
pub fn set_tess_hook(hook: fn(&TessBuffer) -> bool) -> bool {
    TESS_HOOK.set(hook).is_ok()
}

/// A finished tesselator batch: vanilla's interleaved vertex bytes and the client-state flags its draw enables.
#[derive(Clone, Default)]
pub struct TessBuffer {
    pub data: Vec<u32>,
    pub vertex_count: i32,
    pub mode: u32,
    pub textured: bool,
    pub colored: bool,
    pub has_brightness: bool,
    pub has_normals: bool,
}

impl TessBuffer {
    pub fn is_empty(&self) -> bool {
        self.vertex_count == 0
    }

    /// The vertex-array draw of `Tesselator.end()`.
    pub fn draw(&self) {
        if self.vertex_count == 0 {
            return;
        }
        #[cfg(feature = "vulkan")]
        if TESS_HOOK.get().is_some_and(|hook| hook(self)) {
            return;
        }
        let base = self.data.as_ptr() as *const u8;
        unsafe {
            if self.textured {
                gl::TexCoordPointer(2, gl::FLOAT, 32, base.add(12) as *const _);
                gl::EnableClientState(gl::TEXTURE_COORD_ARRAY);
            }
            if self.has_brightness {
                gl::ClientActiveTexture(gl::TEXTURE1);
                gl::TexCoordPointer(2, gl::SHORT, 32, base.add(28) as *const _);
                gl::EnableClientState(gl::TEXTURE_COORD_ARRAY);
                gl::ClientActiveTexture(gl::TEXTURE0);
            }
            if self.colored {
                gl::ColorPointer(4, gl::UNSIGNED_BYTE, 32, base.add(20) as *const _);
                gl::EnableClientState(gl::COLOR_ARRAY);
            }
            if self.has_normals {
                gl::NormalPointer(gl::BYTE, 32, base.add(24) as *const _);
                gl::EnableClientState(gl::NORMAL_ARRAY);
            }
            gl::VertexPointer(3, gl::FLOAT, 32, base as *const _);
            gl::EnableClientState(gl::VERTEX_ARRAY);
            gl::DrawArrays(self.mode, 0, self.vertex_count);
            gl::DisableClientState(gl::VERTEX_ARRAY);
            if self.textured {
                gl::DisableClientState(gl::TEXTURE_COORD_ARRAY);
            }
            if self.has_brightness {
                gl::ClientActiveTexture(gl::TEXTURE1);
                gl::DisableClientState(gl::TEXTURE_COORD_ARRAY);
                gl::ClientActiveTexture(gl::TEXTURE0);
            }
            if self.colored {
                gl::DisableClientState(gl::COLOR_ARRAY);
            }
            if self.has_normals {
                gl::DisableClientState(gl::NORMAL_ARRAY);
            }
        }
    }
}

/// The lightmap texture (`GameRenderer.lightmapTexture`, a 16 x 16 `DynamicTexture`): block light along x, sky
/// light along y, sampled through texture unit 1.
pub struct LightMapTexture(pub Texture, std::cell::RefCell<Option<Box<[u32; 256]>>>);

impl LightMapTexture {
    pub fn new() -> Self {
        Self(Texture::blank(16, 16), std::cell::RefCell::new(None))
    }

    /// `DynamicTexture.upload()`: the ARGB pixels as `GL_BGRA` / `GL_UNSIGNED_INT_8_8_8_8_REV`.
    ///
    /// The state calls are made every time; the pixels go to the GPU only when they differ from the ones the texture holds (the
    /// original uploads when the map is dirty, once per tick; a `TexSubImage2D` of unchanged data costs the driver about 0.3 ms
    /// a frame - Q19 - and changes nothing).
    pub fn upload(&self, pixels: &[u32; 256]) {
        unsafe {
            gl::BindTexture(gl::TEXTURE_2D, self.0 .0);
            gl::TexParameteri(gl::TEXTURE_2D, gl::TEXTURE_MIN_FILTER, gl::NEAREST as i32);
            gl::TexParameteri(gl::TEXTURE_2D, gl::TEXTURE_MAG_FILTER, gl::NEAREST as i32);
            gl::TexParameteri(gl::TEXTURE_2D, gl::TEXTURE_WRAP_S, gl::REPEAT as i32);
            gl::TexParameteri(gl::TEXTURE_2D, gl::TEXTURE_WRAP_T, gl::REPEAT as i32);
            let mut held = self.1.borrow_mut();
            if held.as_deref() == Some(pixels) {
                return;
            }
            *held = Some(Box::new(*pixels));
            gl::TexSubImage2D(gl::TEXTURE_2D, 0, 0, 0, 16, 16, gl::BGRA, gl::UNSIGNED_INT_8_8_8_8_REV, pixels.as_ptr() as *const _);
        }
    }

    /// `GameRenderer.enableLightMap`: unit 1 with the texture matrix scale 1/256 and translate 8 (so a coordinate
    /// `16 * level + 8` lands on the texel centre), linear filtering, clamped, texturing on; back to unit 0.
    pub fn enable(&self) {
        unsafe {
            gl::ActiveTexture(gl::TEXTURE1);
            gl::MatrixMode(gl::TEXTURE);
            gl::LoadIdentity();
            let s = 0.00390625f32;
            gl::Scalef(s, s, s);
            gl::Translatef(8.0, 8.0, 8.0);
            gl::MatrixMode(gl::MODELVIEW);
            gl::BindTexture(gl::TEXTURE_2D, self.0 .0);
            gl::TexParameteri(gl::TEXTURE_2D, gl::TEXTURE_MIN_FILTER, gl::LINEAR as i32);
            gl::TexParameteri(gl::TEXTURE_2D, gl::TEXTURE_MAG_FILTER, gl::LINEAR as i32);
            gl::TexParameteri(gl::TEXTURE_2D, gl::TEXTURE_MIN_FILTER, gl::LINEAR as i32);
            gl::TexParameteri(gl::TEXTURE_2D, gl::TEXTURE_MAG_FILTER, gl::LINEAR as i32);
            gl::TexParameteri(gl::TEXTURE_2D, gl::TEXTURE_WRAP_S, gl::CLAMP as i32);
            gl::TexParameteri(gl::TEXTURE_2D, gl::TEXTURE_WRAP_T, gl::CLAMP as i32);
            gl::Color4f(1.0, 1.0, 1.0, 1.0);
            gl::Enable(gl::TEXTURE_2D);
            gl::ActiveTexture(gl::TEXTURE0);
        }
    }

    /// `GameRenderer.disableLightMap`.
    pub fn disable() {
        unsafe {
            gl::ActiveTexture(gl::TEXTURE1);
            gl::Disable(gl::TEXTURE_2D);
            gl::ActiveTexture(gl::TEXTURE0);
        }
    }
}

impl Default for LightMapTexture {
    fn default() -> Self {
        Self::new()
    }
}

/// `OpenGlHelper.setLightmapTextureCoords(GL_TEXTURE1, u, v)` (`glMultiTexCoord2f`).
pub fn set_lightmap_coords(u: f32, v: f32) {
    unsafe { gl::MultiTexCoord2f(gl::TEXTURE1, u, v) };
}

/// Whether the context exposes `GL_NV_fog_distance` (vanilla then asks for radial fog: `GL_EYE_RADIAL_NV`).
pub fn has_nv_fog_distance() -> bool {
    use std::sync::OnceLock;
    static HAS: OnceLock<bool> = OnceLock::new();
    *HAS.get_or_init(|| unsafe {
        let p = gl::GetString(gl::EXTENSIONS);
        if p.is_null() {
            return false;
        }
        std::ffi::CStr::from_ptr(p as *const _).to_string_lossy().split(' ').any(|e| e == "GL_NV_fog_distance")
    })
}

/// `GL_FOG_DISTANCE_MODE_NV` and `GL_EYE_RADIAL_NV`.
pub const FOG_DISTANCE_MODE_NV: u32 = 0x855A;
pub const EYE_RADIAL_NV: u32 = 0x855B;

/// LWJGL `Project.gluPerspective(fovy, aspect, zNear, zFar)`: multiplies the current matrix; returns the matrix it multiplied with.
pub fn glu_perspective(fovy: f32, aspect: f32, z_near: f32, z_far: f32) -> [f32; 16] {
    let radians = fovy / 2.0 * std::f32::consts::PI / 180.0;
    let delta_z = z_far - z_near;
    let sine = (radians as f64).sin() as f32;
    if delta_z == 0.0 || sine == 0.0 || aspect == 0.0 {
        return [1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0];
    }
    let cotangent = (radians as f64).cos() as f32 / sine;
    let mut m = [0f32; 16];
    m[0] = cotangent / aspect;
    m[5] = cotangent;
    m[10] = -(z_far + z_near) / delta_z;
    m[11] = -1.0;
    m[14] = -2.0 * z_near * z_far / delta_z;
    m[15] = 0.0;
    unsafe { gl::MultMatrixf(m.as_ptr()) };
    m
}

/// A decoded RGBA image (rows top to bottom).
#[derive(Clone, Debug)]
pub struct Image {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
}

/// The largest side (pixels) of a PNG `Image::decode_png` reads; a header claiming more is refused before anything is allocated.
pub const MAX_PNG_SIDE: u32 = 16384;
/// The most pixels of a PNG `Image::decode_png` reads (8192 x 8192 = 256 MB of RGBA).
pub const MAX_PNG_PIXELS: u64 = 8192 * 8192;

impl Image {
    /// Decodes a PNG (any colour type and bit depth, expanded to 8-bit RGBA like `ImageIO` + `getRGB`). A header with a side over
    /// [`MAX_PNG_SIDE`] or more than [`MAX_PNG_PIXELS`] pixels is an `Err` (a crafted file must not make the client allocate gigabytes).
    pub fn decode_png(bytes: &[u8]) -> Result<Image, String> {
        let mut dec = png::Decoder::new(std::io::Cursor::new(bytes));
        dec.set_transformations(png::Transformations::EXPAND | png::Transformations::STRIP_16 | png::Transformations::ALPHA);
        let mut reader = dec.read_info().map_err(|e| e.to_string())?;
        {
            let i = reader.info();
            if i.width > MAX_PNG_SIDE || i.height > MAX_PNG_SIDE || i.width as u64 * i.height as u64 > MAX_PNG_PIXELS {
                return Err(format!("PNG too large ({}x{})", i.width, i.height));
            }
        }
        let mut buf = vec![0; reader.output_buffer_size().ok_or("image too large")?];
        let info = reader.next_frame(&mut buf).map_err(|e| e.to_string())?;
        let (w, h) = (info.width, info.height);
        let rgba = match info.color_type {
            png::ColorType::Rgba => buf[..w as usize * h as usize * 4].to_vec(),
            png::ColorType::GrayscaleAlpha => {
                buf[..w as usize * h as usize * 2].chunks(2).flat_map(|p| [p[0], p[0], p[0], p[1]]).collect()
            }
            other => return Err(format!("unexpected PNG colour type {other:?}")),
        };
        Ok(Image { width: w, height: h, rgba })
    }

    /// `getRGB(x, y)` as ARGB.
    pub fn argb(&self, x: u32, y: u32) -> u32 {
        let i = ((y * self.width + x) * 4) as usize;
        let p = &self.rgba[i..i + 4];
        (p[3] as u32) << 24 | (p[0] as u32) << 16 | (p[1] as u32) << 8 | p[2] as u32
    }
}

/// A GL texture name.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Texture(pub u32);

impl Texture {
    /// `glDeleteTextures`: the texture is gone (a reload drops what it replaces).
    pub fn delete(self) {
        unsafe { gl::DeleteTextures(1, &self.0) };
    }

    /// `TextureUtil.uploadImage` without blur or clamp: nearest filtering, repeat wrapping.
    pub fn upload(image: &Image) -> Texture {
        let mut id = 0;
        unsafe {
            gl::GenTextures(1, &mut id);
            gl::BindTexture(gl::TEXTURE_2D, id);
            gl::TexParameteri(gl::TEXTURE_2D, gl::TEXTURE_MIN_FILTER, gl::NEAREST as i32);
            gl::TexParameteri(gl::TEXTURE_2D, gl::TEXTURE_MAG_FILTER, gl::NEAREST as i32);
            gl::TexParameteri(gl::TEXTURE_2D, gl::TEXTURE_WRAP_S, gl::REPEAT as i32);
            gl::TexParameteri(gl::TEXTURE_2D, gl::TEXTURE_WRAP_T, gl::REPEAT as i32);
            gl::TexImage2D(
                gl::TEXTURE_2D,
                0,
                gl::RGBA as i32,
                image.width as i32,
                image.height as i32,
                0,
                gl::RGBA,
                gl::UNSIGNED_BYTE,
                image.rgba.as_ptr() as *const _,
            );
        }
        Texture(id)
    }

    /// A blank texture of the given size (`DynamicTexture(w, h)`: all zero), nearest / repeat.
    pub fn blank(width: u32, height: u32) -> Texture {
        Self::upload(&Image { width, height, rgba: vec![0; (width * height * 4) as usize] })
    }

    pub fn bind(self) {
        unsafe { gl::BindTexture(gl::TEXTURE_2D, self.0) };
    }
}

#[cfg(test)]
mod png_cap_tests {
    use super::*;

    fn crc32(parts: &[&[u8]]) -> u32 {
        let mut c = 0xFFFF_FFFFu32;
        for b in parts.iter().flat_map(|p| p.iter()) {
            c ^= *b as u32;
            for _ in 0..8 {
                c = if c & 1 != 0 { (c >> 1) ^ 0xEDB8_8320 } else { c >> 1 };
            }
        }
        !c
    }

    /// A PNG file with an IHDR of `w` x `h` (8-bit RGBA) and no image data: only the header is real.
    pub(crate) fn header_only_png(w: u32, h: u32) -> Vec<u8> {
        let mut out = vec![0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A];
        let mut ihdr = Vec::new();
        ihdr.extend_from_slice(&w.to_be_bytes());
        ihdr.extend_from_slice(&h.to_be_bytes());
        ihdr.extend_from_slice(&[8, 6, 0, 0, 0]);
        out.extend_from_slice(&(ihdr.len() as u32).to_be_bytes());
        out.extend_from_slice(b"IHDR");
        out.extend_from_slice(&ihdr);
        out.extend_from_slice(&crc32(&[b"IHDR", &ihdr]).to_be_bytes());
        // a one-byte-ish IDAT: the decoder reads the header chunks up to the first image data
        out.extend_from_slice(&[0, 0, 0, 2, b'I', b'D', b'A', b'T', 0x78, 0x01, 0xec, 0x1a, 0x7e, 0xd2]);
        out
    }

    #[test]
    fn a_header_claiming_a_huge_picture_is_refused_before_allocating() {
        let t = std::time::Instant::now();
        for (w, h) in [(100_000, 100_000), (i32::MAX as u32, 1), (1, 20_000), (10_000, 10_000)] {
            // (a refusal by our cap or by the decoder's own limits: either way an Err, no allocation)
            assert!(Image::decode_png(&header_only_png(w, h)).is_err(), "{w}x{h}");
        }
        assert!(t.elapsed().as_secs() < 2);
    }

    #[test]
    fn a_normal_png_still_decodes_and_garbage_is_an_error() {
        let mut out = Vec::new();
        {
            let mut enc = png::Encoder::new(&mut out, 64, 32);
            enc.set_color(png::ColorType::Rgba);
            enc.set_depth(png::BitDepth::Eight);
            let mut w = enc.write_header().unwrap();
            w.write_image_data(&vec![200u8; 64 * 32 * 4]).unwrap();
        }
        let img = Image::decode_png(&out).unwrap();
        assert_eq!((img.width, img.height, img.rgba.len()), (64, 32, 64 * 32 * 4));
        assert!(Image::decode_png(b"not a png").is_err());
    }
}

/// The dispatch layer's tests (feature `vulkan`): the generated trait covers the used commands, and a call goes to the registered
/// backend, else to raw GL.
#[cfg(all(test, feature = "vulkan"))]
mod dispatch_tests {
    use super::*;
    use std::sync::atomic::Ordering;

    const USED: &str = include_str!(concat!(env!("OUT_DIR"), "/gl_used.txt"));
    const GENERATED: &str = include_str!(concat!(env!("OUT_DIR"), "/gl_bindings.rs"));

    #[test]
    fn every_used_command_has_a_trait_method_a_forward_method_and_a_wrapper() {
        let used: Vec<&str> = USED.lines().filter(|l| !l.is_empty()).collect();
        assert!(used.len() >= 90, "the client uses {} GL commands", used.len());
        for name in &used {
            // the trait declaration and the ForwardApi implementation
            assert_eq!(GENERATED.matches(&format!("unsafe fn {name}(&self")).count(), 2, "GlApi::{name}");
            assert!(GENERATED.contains(&format!("pub unsafe fn {name}(")), "wrapper {name}");
            assert!(GENERATED.contains(&format!("api().{name}(")), "dispatch {name}");
        }
        assert_eq!(GENERATED.matches("pub trait GlApi").count(), 1);
        assert_eq!(GENERATED.matches("api().").count(), used.len());
    }

    #[test]
    fn only_one_asks_for_the_forward_backend() {
        use std::ffi::OsStr;
        assert!(forward_requested(Some(OsStr::new("1"))));
        assert!(!forward_requested(Some(OsStr::new("0"))));
        assert!(!forward_requested(Some(OsStr::new(""))));
        assert!(!forward_requested(Some(OsStr::new("11"))));
        assert!(!forward_requested(None));
    }

    extern "system" fn dummy() {}

    #[test]
    fn a_call_goes_to_raw_gl_until_a_backend_is_registered() {
        gl::load_with(|_| dummy as *const std::ffi::c_void);
        assert!(!gl::vk_active());
        let before = gl::FORWARDED.load(Ordering::Relaxed);
        unsafe { gl::Enable(gl::TEXTURE_2D) };
        assert_eq!(gl::FORWARDED.load(Ordering::Relaxed), before, "raw GL: nothing forwarded");
        assert!(register_forward_api());
        assert!(gl::vk_active());
        assert!(!register_forward_api(), "a second registration is refused");
        unsafe { gl::Enable(gl::TEXTURE_2D) };
        unsafe { gl::Disable(gl::TEXTURE_2D) };
        assert_eq!(gl::FORWARDED.load(Ordering::Relaxed), before + 2);
    }
}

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

/// Loads the GL function pointers.
pub fn load(loader: impl FnMut(&'static str) -> *const std::ffi::c_void) {
    gl::load_with(loader);
}

/// `Tesselator.INSTANCE`: buffers one primitive batch (`begin(mode)` .. `end()`), with optional per-vertex colour
/// and texture coordinates, then draws it. Vanilla draws with vertex arrays; this draws the same vertices in
/// immediate mode and restores the current colour afterwards (a colour array leaves it unchanged in practice).
pub struct Tesselator {
    mode: u32,
    drawing: bool,
    has_color: bool,
    has_texture: bool,
    color: [u8; 4],
    u: f64,
    v: f64,
    offset: (f64, f64, f64),
    vertices: Vec<Vertex>,
}

#[derive(Clone, Copy)]
struct Vertex {
    pos: [f32; 3],
    uv: [f32; 2],
    color: [u8; 4],
}

impl Default for Tesselator {
    fn default() -> Self {
        Self::new()
    }
}

impl Tesselator {
    pub fn new() -> Self {
        Self {
            mode: gl::QUADS,
            drawing: false,
            has_color: false,
            has_texture: false,
            color: [255; 4],
            u: 0.0,
            v: 0.0,
            offset: (0.0, 0.0, 0.0),
            vertices: Vec::new(),
        }
    }

    /// `begin()` = `begin(GL_QUADS)`.
    pub fn begin(&mut self) {
        self.begin_mode(gl::QUADS);
    }

    /// `begin(mode)`: resets the colour and texture flags.
    pub fn begin_mode(&mut self, mode: u32) {
        assert!(!self.drawing, "Already tesselating!");
        self.drawing = true;
        self.mode = mode;
        self.has_color = false;
        self.has_texture = false;
        self.vertices.clear();
    }

    /// `color(int rgb)` = alpha 255.
    pub fn color_rgb(&mut self, rgb: i32) {
        self.color_rgb_alpha(rgb, 255);
    }

    /// `color(int rgb, int alpha)`.
    pub fn color_rgb_alpha(&mut self, rgb: i32, alpha: i32) {
        self.color_i(rgb >> 16 & 0xFF, rgb >> 8 & 0xFF, rgb & 0xFF, alpha);
    }

    /// `color(float r, float g, float b, float a)` -> `(int)(r * 255.0F)` ...
    pub fn color_f(&mut self, r: f32, g: f32, b: f32, a: f32) {
        self.color_i((r * 255.0) as i32, (g * 255.0) as i32, (b * 255.0) as i32, (a * 255.0) as i32);
    }

    /// `color(int r, int g, int b, int a)`: clamped to 0..255; ignored outside `begin` .. `end` (vanilla's `begin`
    /// resets it anyway).
    pub fn color_i(&mut self, r: i32, g: i32, b: i32, a: i32) {
        let c = |v: i32| v.clamp(0, 255) as u8;
        self.has_color = true;
        self.color = [c(r), c(g), c(b), c(a)];
    }

    /// `offset(x, y, z)`: added to every vertex.
    pub fn offset(&mut self, x: f64, y: f64, z: f64) {
        self.offset = (x, y, z);
    }

    /// `vertex(x, y, z, u, v)`.
    pub fn vertex_uv(&mut self, x: f64, y: f64, z: f64, u: f64, v: f64) {
        self.has_texture = true;
        self.u = u;
        self.v = v;
        self.vertex(x, y, z);
    }

    /// `vertex(x, y, z)`.
    pub fn vertex(&mut self, x: f64, y: f64, z: f64) {
        self.vertices.push(Vertex {
            pos: [(x + self.offset.0) as f32, (y + self.offset.1) as f32, (z + self.offset.2) as f32],
            uv: [self.u as f32, self.v as f32],
            color: self.color,
        });
    }

    /// `end()` (vanilla `draw()`).
    pub fn end(&mut self) {
        assert!(self.drawing, "Not tesselating!");
        self.drawing = false;
        unsafe {
            let mut saved = [0f32; 4];
            if self.has_color {
                gl::GetFloatv(gl::CURRENT_COLOR, saved.as_mut_ptr());
            }
            gl::Begin(self.mode);
            for v in &self.vertices {
                if self.has_color {
                    gl::Color4ub(v.color[0], v.color[1], v.color[2], v.color[3]);
                }
                if self.has_texture {
                    gl::TexCoord2f(v.uv[0], v.uv[1]);
                }
                gl::Vertex3f(v.pos[0], v.pos[1], v.pos[2]);
            }
            gl::End();
            if self.has_color {
                gl::Color4f(saved[0], saved[1], saved[2], saved[3]);
            }
        }
        self.vertices.clear();
    }
}

/// LWJGL `Project.gluPerspective(fovy, aspect, zNear, zFar)`: multiplies the current matrix.
pub fn glu_perspective(fovy: f32, aspect: f32, z_near: f32, z_far: f32) {
    let radians = fovy / 2.0 * std::f32::consts::PI / 180.0;
    let delta_z = z_far - z_near;
    let sine = (radians as f64).sin() as f32;
    if delta_z == 0.0 || sine == 0.0 || aspect == 0.0 {
        return;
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
}

/// A decoded RGBA image (rows top to bottom).
pub struct Image {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
}

impl Image {
    /// Decodes a PNG (any colour type and bit depth, expanded to 8-bit RGBA like `ImageIO` + `getRGB`).
    pub fn decode_png(bytes: &[u8]) -> Result<Image, String> {
        let mut dec = png::Decoder::new(std::io::Cursor::new(bytes));
        dec.set_transformations(png::Transformations::EXPAND | png::Transformations::STRIP_16 | png::Transformations::ALPHA);
        let mut reader = dec.read_info().map_err(|e| e.to_string())?;
        let mut buf = vec![0; reader.output_buffer_size().ok_or("image too large")?];
        let info = reader.next_frame(&mut buf).map_err(|e| e.to_string())?;
        let (w, h) = (info.width, info.height);
        let rgba = match info.color_type {
            png::ColorType::Rgba => buf[..(w * h * 4) as usize].to_vec(),
            png::ColorType::GrayscaleAlpha => {
                buf[..(w * h * 2) as usize].chunks(2).flat_map(|p| [p[0], p[0], p[0], p[1]]).collect()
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

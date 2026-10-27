//! The 3D preview's renderer (WG-B3): the meshes of `mesh.rs` drawn with an `egui_glow` paint callback, so the viewport is
//! one widget of the window and shares its OpenGL context (eframe's `glow` backend; the same path every egui app on Windows
//! uses, no second context, no extra dependency).
//!
//! The UI thread queues uploads (a chunk's vertices, a keep-only-this-area order, a new atlas) in [`GlShared`]; the callback,
//! which is the only place a GL context is current, creates the program on first use, uploads at most [`UPLOAD_BUDGET`]
//! bytes of queued meshes per frame, and draws every chunk that is inside the frustum: opaque first, then the see-through
//! pass (water, ice, the dimmed world of the ore view) with depth writes off.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use eframe::egui;
use eframe::egui_glow;
use eframe::glow::{self, HasContext};

use crate::camera::{box_outside, Mat4};
use crate::mesh::Vertex;

/// Vertex bytes uploaded per frame at most (a 48 x 48 preview needs a few frames, not a stall).
pub const UPLOAD_BUDGET: usize = 24 << 20;
const VS: &str = r#"#version 330 core
layout(location = 0) in vec3 a_pos;
layout(location = 1) in vec4 a_tile;
layout(location = 2) in vec4 a_misc;
layout(location = 3) in vec2 a_alpha;
uniform mat4 u_mvp;
uniform vec3 u_origin;
out vec2 v_uv;
flat out float v_tile;
out float v_shade;
flat out int v_flags;
out vec3 v_tint;
out float v_alpha;
void main() {
    gl_Position = u_mvp * vec4(u_origin + a_pos / 16.0, 1.0);
    v_uv = a_tile.yz;
    v_tile = a_tile.x;
    v_shade = a_tile.w / 255.0;
    v_flags = int(a_misc.x + 0.5);
    v_tint = a_misc.yzw / 255.0;
    v_alpha = a_alpha.x / 255.0;
}
"#;
const FS: &str = r#"#version 330 core
uniform sampler2D u_atlas;
uniform float u_pass;
in vec2 v_uv;
flat in float v_tile;
in float v_shade;
flat in int v_flags;
in vec3 v_tint;
in float v_alpha;
out vec4 o_color;
vec4 tile_color(float tile, vec2 uv) {
    float tt = floor(tile + 0.5);
    float row = floor(tt / 16.0);
    vec2 t = vec2(tt - row * 16.0, row);
    return texture(u_atlas, (t + clamp(uv, vec2(0.0), vec2(15.99)) / 16.0) / 16.0);
}
void main() {
    vec4 base = tile_color(v_tile, v_uv);
    if (base.a < 0.5) discard;
    vec3 rgb;
    if ((v_flags & 1) != 0) {
        vec4 ov = tile_color(v_tile + 1.0, v_uv);
        rgb = mix(base.rgb, ov.rgb * v_tint, ov.a);
    } else if ((v_flags & 4) != 0) {
        rgb = mix(base.rgb, v_tint, 0.6);
    } else {
        rgb = base.rgb * v_tint;
    }
    float shade = ((v_flags & 2) != 0) ? 1.0 : v_shade;
    rgb *= shade;
    if ((v_flags & 8) != 0) {
        rgb = rgb * 1.35 + vec3(0.08, 0.07, 0.02);
    }
    o_color = vec4(clamp(rgb, 0.0, 1.0), v_alpha);
}
"#;

struct Gpu {
    buf: glow::Buffer,
    n: i32,
}

#[derive(Default)]
struct ChunkGpu {
    opaque: Option<Gpu>,
    trans: Option<Gpu>,
}

pub enum Upload {
    /// A chunk's new meshes (empty vectors remove its buffers).
    Chunk { cx: i32, cz: i32, opaque: Vec<Vertex>, trans: Vec<Vertex> },
    /// Keep only the chunks of this rectangle `(x0, z0, x1, z1)`.
    Keep(i32, i32, i32, i32),
}

#[derive(Default)]
pub struct GlShared {
    pub queue: std::collections::VecDeque<Upload>,
    /// A new atlas (ATLAS x ATLAS RGBA8) to upload before the next draw.
    pub atlas: Option<Arc<Vec<u8>>>,
    pub error: Option<String>,
    /// Stats of the last frame: chunks drawn / chunks resident / triangles drawn.
    pub drawn: usize,
    pub resident: usize,
    pub triangles: usize,
    pub uploaded_bytes: usize,
}

struct GlRes {
    program: glow::Program,
    vao: glow::VertexArray,
    atlas: glow::Texture,
    u_mvp: Option<glow::UniformLocation>,
    u_origin: Option<glow::UniformLocation>,
    u_pass: Option<glow::UniformLocation>,
    u_atlas: Option<glow::UniformLocation>,
    chunks: HashMap<(i32, i32), ChunkGpu>,
}

/// The renderer's state shared between the UI thread (queues work) and the paint callback (does it).
pub struct Renderer {
    pub shared: Arc<Mutex<GlShared>>,
    res: Arc<Mutex<Option<GlRes>>>,
}

impl Default for Renderer {
    fn default() -> Self {
        Self::new()
    }
}

/// What a frame needs besides the queue.
#[derive(Clone, Copy)]
pub struct FrameParams {
    pub mvp: Mat4,
    /// Block coordinates of the region's corner (render space origin).
    pub anchor: (i32, i32),
}

impl Renderer {
    pub fn new() -> Self {
        Self { shared: Arc::new(Mutex::new(GlShared::default())), res: Arc::new(Mutex::new(None)) }
    }

    pub fn queue(&self, u: Upload) {
        self.shared.lock().unwrap().queue.push_back(u);
    }

    pub fn set_atlas(&self, rgba: Arc<Vec<u8>>) {
        self.shared.lock().unwrap().atlas = Some(rgba);
    }

    pub fn pending(&self) -> usize {
        self.shared.lock().unwrap().queue.len()
    }

    /// The egui paint callback for `rect`.
    pub fn callback(&self, rect: egui::Rect, params: FrameParams) -> egui::PaintCallback {
        let shared = self.shared.clone();
        let res = self.res.clone();
        egui::PaintCallback {
            rect,
            callback: Arc::new(egui_glow::CallbackFn::new(move |_info, painter| {
                let gl = painter.gl();
                let mut sh = shared.lock().unwrap();
                let mut slot = res.lock().unwrap();
                if slot.is_none() {
                    match unsafe { GlRes::create(gl) } {
                        Ok(r) => *slot = Some(r),
                        Err(e) => {
                            sh.error = Some(e);
                            return;
                        }
                    }
                }
                let r = slot.as_mut().unwrap();
                unsafe {
                    r.upload(gl, &mut sh);
                    r.draw(gl, &mut sh, &params);
                }
            })),
        }
    }
}

fn bytes_of(v: &[Vertex]) -> &[u8] {
    // Vertex is repr(C), 16 bytes, no padding bytes (all fields initialised)
    unsafe { std::slice::from_raw_parts(v.as_ptr() as *const u8, std::mem::size_of_val(v)) }
}

impl GlRes {
    unsafe fn create(gl: &glow::Context) -> Result<Self, String> {
        let compile = |kind: u32, src: &str| -> Result<glow::Shader, String> {
            let s = gl.create_shader(kind)?;
            gl.shader_source(s, src);
            gl.compile_shader(s);
            if !gl.get_shader_compile_status(s) {
                return Err(format!("3D shader: {}", gl.get_shader_info_log(s)));
            }
            Ok(s)
        };
        let vs = compile(glow::VERTEX_SHADER, VS)?;
        let fs = compile(glow::FRAGMENT_SHADER, FS)?;
        let program = gl.create_program()?;
        gl.attach_shader(program, vs);
        gl.attach_shader(program, fs);
        gl.link_program(program);
        if !gl.get_program_link_status(program) {
            return Err(format!("3D program: {}", gl.get_program_info_log(program)));
        }
        gl.delete_shader(vs);
        gl.delete_shader(fs);
        let vao = gl.create_vertex_array()?;
        let atlas = gl.create_texture()?;
        gl.bind_texture(glow::TEXTURE_2D, Some(atlas));
        gl.tex_parameter_i32(glow::TEXTURE_2D, glow::TEXTURE_MIN_FILTER, glow::NEAREST as i32);
        gl.tex_parameter_i32(glow::TEXTURE_2D, glow::TEXTURE_MAG_FILTER, glow::NEAREST as i32);
        gl.tex_parameter_i32(glow::TEXTURE_2D, glow::TEXTURE_WRAP_S, glow::CLAMP_TO_EDGE as i32);
        gl.tex_parameter_i32(glow::TEXTURE_2D, glow::TEXTURE_WRAP_T, glow::CLAMP_TO_EDGE as i32);
        let n = crate::atlas3d::ATLAS as i32;
        gl.tex_image_2d(glow::TEXTURE_2D, 0, glow::RGBA8 as i32, n, n, 0, glow::RGBA, glow::UNSIGNED_BYTE, glow::PixelUnpackData::Slice(None));
        Ok(Self {
            u_mvp: gl.get_uniform_location(program, "u_mvp"),
            u_origin: gl.get_uniform_location(program, "u_origin"),
            u_pass: gl.get_uniform_location(program, "u_pass"),
            u_atlas: gl.get_uniform_location(program, "u_atlas"),
            program,
            vao,
            atlas,
            chunks: HashMap::new(),
        })
    }

    unsafe fn free(gl: &glow::Context, c: ChunkGpu) {
        for g in [c.opaque, c.trans].into_iter().flatten() {
            gl.delete_buffer(g.buf);
        }
    }

    unsafe fn make(gl: &glow::Context, v: &[Vertex]) -> Option<Gpu> {
        if v.is_empty() {
            return None;
        }
        let buf = gl.create_buffer().ok()?;
        gl.bind_buffer(glow::ARRAY_BUFFER, Some(buf));
        gl.buffer_data_u8_slice(glow::ARRAY_BUFFER, bytes_of(v), glow::STATIC_DRAW);
        Some(Gpu { buf, n: v.len() as i32 })
    }

    unsafe fn upload(&mut self, gl: &glow::Context, sh: &mut GlShared) {
        if let Some(px) = sh.atlas.take() {
            gl.bind_texture(glow::TEXTURE_2D, Some(self.atlas));
            let n = crate::atlas3d::ATLAS as i32;
            gl.tex_image_2d(glow::TEXTURE_2D, 0, glow::RGBA8 as i32, n, n, 0, glow::RGBA, glow::UNSIGNED_BYTE, glow::PixelUnpackData::Slice(Some(&px)));
        }
        let mut budget = UPLOAD_BUDGET;
        sh.uploaded_bytes = 0;
        while let Some(u) = sh.queue.pop_front() {
            match u {
                Upload::Chunk { cx, cz, opaque, trans } => {
                    let bytes = (opaque.len() + trans.len()) * std::mem::size_of::<Vertex>();
                    if let Some(old) = self.chunks.remove(&(cx, cz)) {
                        Self::free(gl, old);
                    }
                    let c = ChunkGpu { opaque: Self::make(gl, &opaque), trans: Self::make(gl, &trans) };
                    if c.opaque.is_some() || c.trans.is_some() {
                        self.chunks.insert((cx, cz), c);
                    }
                    sh.uploaded_bytes += bytes;
                    if bytes >= budget {
                        break;
                    }
                    budget -= bytes;
                }
                Upload::Keep(x0, z0, x1, z1) => {
                    let gone: Vec<(i32, i32)> = self.chunks.keys().filter(|k| k.0 < x0 || k.0 > x1 || k.1 < z0 || k.1 > z1).copied().collect();
                    for k in gone {
                        if let Some(c) = self.chunks.remove(&k) {
                            Self::free(gl, c);
                        }
                    }
                }
            }
        }
        sh.resident = self.chunks.len();
    }

    unsafe fn draw_pass(&self, gl: &glow::Context, params: &FrameParams, trans: bool, sh: &mut GlShared) {
        let stride = std::mem::size_of::<Vertex>() as i32;
        for (&(cx, cz), c) in &self.chunks {
            let g = if trans { &c.trans } else { &c.opaque };
            let Some(g) = g else { continue };
            let o = [(cx * 16 - params.anchor.0) as f32, 0.0, (cz * 16 - params.anchor.1) as f32];
            if box_outside(&params.mvp, o, [o[0] + 16.0, 128.0, o[2] + 16.0]) {
                continue;
            }
            gl.uniform_3_f32(self.u_origin.as_ref(), o[0], o[1], o[2]);
            gl.bind_buffer(glow::ARRAY_BUFFER, Some(g.buf));
            gl.enable_vertex_attrib_array(0);
            gl.vertex_attrib_pointer_f32(0, 3, glow::UNSIGNED_SHORT, false, stride, 0);
            gl.enable_vertex_attrib_array(1);
            gl.vertex_attrib_pointer_f32(1, 4, glow::UNSIGNED_BYTE, false, stride, 6);
            gl.enable_vertex_attrib_array(2);
            gl.vertex_attrib_pointer_f32(2, 4, glow::UNSIGNED_BYTE, false, stride, 10);
            gl.enable_vertex_attrib_array(3);
            gl.vertex_attrib_pointer_f32(3, 2, glow::UNSIGNED_BYTE, false, stride, 14);
            gl.draw_arrays(glow::TRIANGLES, 0, g.n);
            sh.drawn += 1;
            sh.triangles += (g.n / 3) as usize;
        }
    }

    unsafe fn draw(&self, gl: &glow::Context, sh: &mut GlShared, params: &FrameParams) {
        sh.drawn = 0;
        sh.triangles = 0;
        gl.clear(glow::DEPTH_BUFFER_BIT);
        gl.enable(glow::DEPTH_TEST);
        gl.depth_func(glow::LEQUAL);
        gl.depth_mask(true);
        gl.disable(glow::CULL_FACE);
        gl.disable(glow::BLEND);
        gl.use_program(Some(self.program));
        gl.uniform_matrix_4_f32_slice(self.u_mvp.as_ref(), false, &params.mvp);
        gl.active_texture(glow::TEXTURE0);
        gl.bind_texture(glow::TEXTURE_2D, Some(self.atlas));
        gl.uniform_1_i32(self.u_atlas.as_ref(), 0);
        gl.bind_vertex_array(Some(self.vao));
        gl.uniform_1_f32(self.u_pass.as_ref(), 0.0);
        self.draw_pass(gl, params, false, sh);
        gl.enable(glow::BLEND);
        gl.blend_func_separate(glow::SRC_ALPHA, glow::ONE_MINUS_SRC_ALPHA, glow::ONE, glow::ONE_MINUS_SRC_ALPHA);
        gl.depth_mask(false);
        gl.uniform_1_f32(self.u_pass.as_ref(), 1.0);
        self.draw_pass(gl, params, true, sh);
        // hand the state back to egui
        gl.depth_mask(true);
        gl.disable(glow::DEPTH_TEST);
        for i in 0..4 {
            gl.disable_vertex_attrib_array(i);
        }
        gl.bind_vertex_array(None);
        gl.bind_buffer(glow::ARRAY_BUFFER, None);
        gl.use_program(None);
    }
}

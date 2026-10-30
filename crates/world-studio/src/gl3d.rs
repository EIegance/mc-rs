//! The 3D preview's renderer (WG-B3, reworked by ST-2): the meshes of `mesh.rs` drawn with an `egui_glow` paint callback, so the viewport
//! is one widget of the window and shares its OpenGL context (eframe's `glow` backend; no second context, no extra dependency).
//!
//! The UI thread queues uploads (a chunk's vertices, a keep-only-this-area order, a new atlas) in [`GlShared`]; the callback, which is the
//! only place a GL context is current, creates the programs on first use, uploads at most [`UPLOAD_BUDGET`] bytes of queued meshes per
//! frame and draws:
//!
//! 1. **The scene** into its own framebuffer (colour + depth textures): the sky gradient, then every chunk inside the frustum (E1: the box
//!    uses the chunk's real row range), opaque front to back, then the see-through pass back to front (E3: chunks sorted by distance each
//!    frame, the quads of a chunk re-sorted when the eye moved). The ore view draws its dimmed world as ONE ghost layer (a depth pre-pass
//!    keeps only the nearest surface, shaded by a fresnel term) and the ores on top.
//! 2. **TAA** (optional): the jittered scene is blended with the history under a neighbourhood clamp while the camera is still.
//! 3. **The finishing pass** into egui's framebuffer: FXAA, the depth-edge outline, the colour grade and a light vignette.
//!
//! The atlas is a texture array, one layer per tile, with a mip chain per tile (`atlas3d::build_mips`: a mip never mixes two tiles) and
//! anisotropic filtering (E2). Every look feature is a field of [`ViewLook`]; with all of them off and no mips the scene goes straight to
//! egui's framebuffer, as before.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use eframe::egui;
use eframe::egui_glow;
use eframe::glow::{self, HasContext};

use crate::camera::{box_outside, jittered, Camera, Mat4};
use crate::mesh::Vertex;

/// Vertex bytes uploaded per frame at most (a 48 x 48 preview needs a few frames, not a stall).
pub const UPLOAD_BUDGET: usize = 24 << 20;
/// Chunks whose see-through quads are re-sorted per frame at most.
const RESORT_PER_FRAME: usize = 6;
/// TAA frames until the picture counts as converged.
pub const TAA_FRAMES: u32 = 16;

// ------------------------------------------------------------------ the look

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Aa {
    Off,
    /// One fullscreen pass over the finished picture (the default).
    Fxaa,
    /// Jittered projection + one history buffer with neighbourhood clamping, while the camera is still (FXAA while it moves).
    Taa,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Outline {
    Off,
    /// Only in the isometric view (the diorama look; the builder's slice reads clearly).
    Iso,
    Always,
}

/// What the 3D view looks like. The UI wires these to checkboxes; the defaults are the finished look.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct ViewLook {
    pub aa: Aa,
    /// Mip chains on the block textures (off = the old nearest filter, a blocky shimmer at a distance).
    pub mips: bool,
    /// Anisotropic filtering level (1 = off; clamped to what the GPU offers).
    pub aniso: f32,
    /// Haze toward the sky colour with distance.
    pub fog: bool,
    /// A gradient sky instead of a flat colour.
    pub sky: bool,
    /// Warm / cool tint by the face's direction to a soft sun.
    pub sun: bool,
    /// Mild contrast, saturation and vignette.
    pub grade: bool,
    pub outline: Outline,
    /// The ore view as one fresnel ghost layer with the ores on top (off = the old stack of see-through faces).
    pub ore_ghost: bool,
}

impl Default for ViewLook {
    fn default() -> Self {
        Self { aa: Aa::Fxaa, mips: true, aniso: 8.0, fog: true, sky: true, sun: true, grade: true, outline: Outline::Iso, ore_ghost: true }
    }
}

impl ViewLook {
    /// Everything off: the renderer of before ST-2 (for A/B pictures and timings).
    pub fn off() -> Self {
        Self { aa: Aa::Off, mips: false, aniso: 1.0, fog: false, sky: false, sun: false, grade: false, outline: Outline::Off, ore_ghost: false }
    }

    /// Whether anything needs the finishing pass (else the scene is drawn straight into egui's framebuffer).
    fn needs_post(&self, ortho: bool) -> bool {
        self.aa != Aa::Off || self.grade || self.sky || self.outline == Outline::Always || (self.outline == Outline::Iso && ortho)
    }

    /// Applies one `key=value` of the screenshot hook's spec (`aa=off|fxaa|taa`, `fog=0`, `outline=always`, `look=off` ...).
    pub fn apply_kv(&mut self, k: &str, v: &str) {
        let on = v != "0" && v != "off";
        match k {
            "look" => {
                if v == "off" {
                    *self = Self::off();
                } else if v == "on" {
                    *self = Self::default();
                }
            }
            "aa" => {
                self.aa = match v {
                    "off" | "0" => Aa::Off,
                    "taa" => Aa::Taa,
                    _ => Aa::Fxaa,
                }
            }
            "mips" => self.mips = on,
            "aniso" => self.aniso = v.parse().unwrap_or(8.0),
            "fog" => self.fog = on,
            "sky" => self.sky = on,
            "sun" => self.sun = on,
            "grade" => self.grade = on,
            "outline" => {
                self.outline = match v {
                    "off" | "0" => Outline::Off,
                    "always" | "all" => Outline::Always,
                    _ => Outline::Iso,
                }
            }
            "ghost" => self.ore_ghost = on,
            _ => {}
        }
    }
}

// ------------------------------------------------------------------ shaders

const VS: &str = r#"#version 330 core
layout(location = 0) in vec3 a_pos;
layout(location = 1) in vec4 a_tile;
layout(location = 2) in vec4 a_misc;
layout(location = 3) in vec2 a_alpha;
uniform mat4 u_mvp;
uniform vec3 u_origin;
uniform vec3 u_eye;
invariant gl_Position;
out vec2 v_uv;
flat out float v_tile;
out float v_shade;
flat out int v_flags;
out vec3 v_tint;
out float v_alpha;
out vec3 v_view;
out float v_depth;
void main() {
    vec3 wp = u_origin + a_pos / 16.0;
    gl_Position = u_mvp * vec4(wp, 1.0);
    v_view = wp - u_eye;
    v_uv = a_tile.yz;
    v_tile = a_tile.x;
    v_shade = a_tile.w / 255.0;
    v_flags = int(a_misc.x + 0.5);
    v_tint = a_misc.yzw / 255.0;
    v_alpha = a_alpha.x / 255.0;
    v_depth = a_alpha.y;
}
"#;

const FS: &str = r#"#version 330 core
uniform sampler2DArray u_atlas;
// 0 opaque, 1 see-through, 2 ghost depth pre-pass, 3 ghost colour
uniform int u_pass;
uniform vec4 u_fog;        // start, end, strength, on
uniform vec3 u_fog_color;
uniform float u_sun;
uniform float u_cue;       // the ore view: ores fade with their depth under the ground
in vec2 v_uv;
flat in float v_tile;
in float v_shade;
flat in int v_flags;
in vec3 v_tint;
in float v_alpha;
in vec3 v_view;
in float v_depth;
out vec4 o_color;
vec4 tile_color(float tile, vec2 uv) {
    return texture(u_atlas, vec3(clamp(uv, vec2(0.0), vec2(16.0)) / 16.0, floor(tile + 0.5)));
}
void main() {
    vec4 base = tile_color(v_tile, v_uv);
    if (base.a < 0.5) discard;
    if (u_pass == 2) {
        o_color = vec4(0.0);
        return;
    }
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
    // the face's normal from the screen-space derivatives (every face is flat); it faces the viewer
    vec3 n = normalize(cross(dFdx(v_view), dFdy(v_view)));
    if (u_sun > 0.5 && (v_flags & 2) == 0) {
        float sd = dot(n, normalize(vec3(0.45, 0.8, 0.35)));
        rgb *= mix(vec3(0.95, 0.98, 1.05), vec3(1.05, 1.02, 0.95), sd * 0.5 + 0.5);
    }
    if ((v_flags & 8) != 0) {
        rgb = rgb * 1.35 + vec3(0.08, 0.07, 0.02);
    }
    if (u_cue > 0.5 && u_pass == 0) {
        rgb *= mix(0.35, 1.0, exp(-v_depth / 32.0));
    }
    float alpha = v_alpha;
    if (u_pass == 3) {
        float fr = 1.0 - abs(dot(n, normalize(-v_view)));
        alpha = clamp(v_alpha * (1.3 + 3.0 * fr * fr), 0.0, 0.75);
    }
    rgb = clamp(rgb, 0.0, 1.0);
    if (u_fog.w > 0.5) {
        float f = smoothstep(u_fog.x, u_fog.y, length(v_view)) * u_fog.z;
        rgb = mix(rgb, u_fog_color, f);
    }
    o_color = vec4(rgb, alpha);
}
"#;

pub(crate) const FULL_VS: &str = r#"#version 330 core
out vec2 v_uv;
void main() {
    vec2 p = vec2(float((gl_VertexID << 1) & 2), float(gl_VertexID & 2));
    v_uv = p;
    gl_Position = vec4(p * 2.0 - 1.0, 0.0, 1.0);
}
"#;

const SKY_FS: &str = r#"#version 330 core
uniform vec3 u_top;
uniform vec3 u_horizon;
in vec2 v_uv;
out vec4 o_color;
void main() {
    float t = smoothstep(0.0, 1.0, clamp(v_uv.y, 0.0, 1.0));
    o_color = vec4(mix(u_horizon, u_top, t), 1.0);
}
"#;

/// FXAA (the 5-tap edge search of FXAA 2.0 with 3.11's contrast early-out), the depth outline, the grade and the vignette.
pub(crate) const POST_FS: &str = r#"#version 330 core
uniform sampler2D u_color;
uniform sampler2D u_depth;
uniform vec2 u_texel;
uniform float u_fxaa;
uniform vec4 u_outline;   // on, ortho, near, far
uniform vec4 u_grade;     // on, contrast, saturation, vignette
in vec2 v_uv;
out vec4 o_color;
float luma(vec3 c) { return dot(c, vec3(0.299, 0.587, 0.114)); }
vec3 fxaa(vec2 uv) {
    vec3 m = texture(u_color, uv).rgb;
    if (u_fxaa < 0.5) return m;
    vec3 nw = texture(u_color, uv + vec2(-1.0, -1.0) * u_texel).rgb;
    vec3 ne = texture(u_color, uv + vec2(1.0, -1.0) * u_texel).rgb;
    vec3 sw = texture(u_color, uv + vec2(-1.0, 1.0) * u_texel).rgb;
    vec3 se = texture(u_color, uv + vec2(1.0, 1.0) * u_texel).rgb;
    float lm = luma(m), lnw = luma(nw), lne = luma(ne), lsw = luma(sw), lse = luma(se);
    float lmin = min(lm, min(min(lnw, lne), min(lsw, lse)));
    float lmax = max(lm, max(max(lnw, lne), max(lsw, lse)));
    if (lmax - lmin < max(0.0312, lmax * 0.125)) return m;
    vec2 dir = vec2(-((lnw + lne) - (lsw + lse)), (lnw + lsw) - (lne + lse));
    float reduce = max((lnw + lne + lsw + lse) * (0.25 * 0.125), 1.0 / 128.0);
    float rcp = 1.0 / (min(abs(dir.x), abs(dir.y)) + reduce);
    dir = clamp(dir * rcp, vec2(-8.0), vec2(8.0)) * u_texel;
    vec3 a = 0.5 * (texture(u_color, uv + dir * (1.0 / 3.0 - 0.5)).rgb + texture(u_color, uv + dir * (2.0 / 3.0 - 0.5)).rgb);
    vec3 b = a * 0.5 + 0.25 * (texture(u_color, uv + dir * -0.5).rgb + texture(u_color, uv + dir * 0.5).rgb);
    float lb = luma(b);
    return (lb < lmin || lb > lmax) ? a : b;
}
float lin_depth(vec2 uv) {
    float d = texture(u_depth, uv).r;
    if (u_outline.y > 0.5) return mix(u_outline.z, u_outline.w, d);
    float z = d * 2.0 - 1.0;
    return 2.0 * u_outline.z * u_outline.w / (u_outline.w + u_outline.z - z * (u_outline.w - u_outline.z));
}
void main() {
    vec3 rgb = fxaa(v_uv);
    if (u_outline.x > 0.5) {
        float c = lin_depth(v_uv);
        float thr = u_outline.y > 0.5 ? 3.0 : c * 0.06 + 0.4;
        float e = 0.0;
        e = max(e, step(thr, lin_depth(v_uv + vec2(u_texel.x, 0.0)) - c));
        e = max(e, step(thr, lin_depth(v_uv - vec2(u_texel.x, 0.0)) - c));
        e = max(e, step(thr, lin_depth(v_uv + vec2(0.0, u_texel.y)) - c));
        e = max(e, step(thr, lin_depth(v_uv - vec2(0.0, u_texel.y)) - c));
        rgb = mix(rgb, rgb * 0.35, e);
    }
    if (u_grade.x > 0.5) {
        rgb = (rgb - 0.5) * u_grade.y + 0.5;
        rgb = mix(vec3(luma(rgb)), rgb, u_grade.z);
        vec2 q = v_uv * 2.0 - 1.0;
        rgb *= 1.0 - u_grade.w * dot(q, q) * 0.5;
    }
    o_color = vec4(clamp(rgb, 0.0, 1.0), 1.0);
}
"#;

const TAA_FS: &str = r#"#version 330 core
uniform sampler2D u_color;
uniform sampler2D u_hist;
uniform vec2 u_texel;
uniform float u_alpha;
in vec2 v_uv;
out vec4 o_color;
void main() {
    vec3 c = texture(u_color, v_uv).rgb;
    vec3 mn = c, mx = c;
    for (int y = -1; y <= 1; y++) {
        for (int x = -1; x <= 1; x++) {
            vec3 s = texture(u_color, v_uv + vec2(float(x), float(y)) * u_texel).rgb;
            mn = min(mn, s);
            mx = max(mx, s);
        }
    }
    vec3 h = clamp(texture(u_hist, v_uv).rgb, mn, mx);
    o_color = vec4(mix(h, c, u_alpha), 1.0);
}
"#;

// ------------------------------------------------------------------ pure helpers (tested)

/// The lowest and highest vertex row in blocks of the vertices of a chunk (what the mesher reports as `y_range`).
pub type YRange = (f32, f32);

/// Whether a chunk at render-space corner `o` (x, z) with the rows `y` is outside the view (E1: the real row range, not a fixed 0..128).
pub fn chunk_outside(mvp: &Mat4, o: [f32; 2], y: YRange) -> bool {
    box_outside(mvp, [o[0], y.0, o[1]], [o[0] + 16.0, y.1, o[1] + 16.0])
}

/// Sorts the quads (6 vertices each, sixteenths of a block from the chunk's corner) far to near for an eye at `eye16` (the same unit).
pub fn sort_quads_back_to_front(v: &mut Vec<Vertex>, eye16: [f32; 3]) {
    let n = v.len() / 6;
    if n < 2 {
        return;
    }
    let mut keys: Vec<(f32, usize)> = (0..n)
        .map(|q| {
            let mut c = [0f32; 3];
            for vert in &v[q * 6..q * 6 + 6] {
                for (a, ca) in c.iter_mut().enumerate() {
                    *ca += vert.pos[a] as f32 / 6.0;
                }
            }
            let d = [c[0] - eye16[0], c[1] - eye16[1], c[2] - eye16[2]];
            (d[0] * d[0] + d[1] * d[1] + d[2] * d[2], q)
        })
        .collect();
    keys.sort_by(|a, b| b.0.partial_cmp(&a.0).unwrap_or(std::cmp::Ordering::Equal));
    let mut out = Vec::with_capacity(v.len());
    for (_, q) in keys {
        out.extend_from_slice(&v[q * 6..q * 6 + 6]);
    }
    *v = out;
}

/// The Halton sequence value `i` of `base` (0..1), for the TAA jitter.
fn halton(mut i: u32, base: u32) -> f32 {
    let (mut f, mut r) = (1.0f32, 0.0f32);
    while i > 0 {
        f /= base as f32;
        r += f * (i % base) as f32;
        i /= base;
    }
    r
}

// ------------------------------------------------------------------ state

struct Gpu {
    buf: glow::Buffer,
    n: i32,
}

#[derive(Default)]
struct ChunkGpu {
    opaque: Option<Gpu>,
    trans: Option<Gpu>,
    /// The see-through quads on the CPU, kept for the per-frame back-to-front sort.
    trans_cpu: Vec<Vertex>,
    /// The eye (render space) the see-through quads were last sorted for.
    sorted_for: Option<[f32; 3]>,
    y: YRange,
}

pub enum Upload {
    /// A chunk's new meshes (empty vectors remove its buffers) and their row range.
    Chunk { cx: i32, cz: i32, opaque: Vec<Vertex>, trans: Vec<Vertex>, y_range: YRange },
    /// Keep only the chunks of this rectangle `(x0, z0, x1, z1)`.
    Keep(i32, i32, i32, i32),
}

#[derive(Default)]
pub struct GlShared {
    pub queue: std::collections::VecDeque<Upload>,
    /// The atlas mip levels (`atlas3d::build_mips`) to upload before the next draw.
    pub atlas: Option<Arc<Vec<Vec<u8>>>>,
    pub error: Option<String>,
    /// Stats of the last frame: chunks drawn / chunks resident / triangles drawn.
    pub drawn: usize,
    pub resident: usize,
    pub triangles: usize,
    pub uploaded_bytes: usize,
    /// The row range of every resident chunk (for the camera framing, E6).
    bounds: HashMap<(i32, i32), YRange>,
    /// TAA is still accumulating: the view asks for another frame.
    pub wants_repaint: bool,
}

pub(crate) struct Targets {
    pub(crate) w: i32,
    pub(crate) h: i32,
    pub(crate) color: glow::Texture,
    pub(crate) depth: glow::Texture,
    pub(crate) fbo: glow::Framebuffer,
    /// TAA: the two history buffers (ping-pong), made when first needed.
    hist: Option<[(glow::Texture, glow::Framebuffer); 2]>,
}

pub(crate) struct Prog {
    pub(crate) p: glow::Program,
}

impl Prog {
    pub(crate) unsafe fn u(&self, gl: &glow::Context, name: &str) -> Option<glow::UniformLocation> {
        gl.get_uniform_location(self.p, name)
    }
}

struct Taa {
    n: u32,
    write: usize,
    last: Option<FrameParams>,
}

struct GlRes {
    terrain: Prog,
    sky: Prog,
    post: Prog,
    taa_prog: Prog,
    vao: glow::VertexArray,
    atlas: glow::Texture,
    u_mvp: Option<glow::UniformLocation>,
    u_origin: Option<glow::UniformLocation>,
    u_pass: Option<glow::UniformLocation>,
    u_eye: Option<glow::UniformLocation>,
    chunks: HashMap<(i32, i32), ChunkGpu>,
    targets: Option<Targets>,
    fbo_ok: bool,
    /// (mips, aniso) applied to the atlas texture.
    filter_applied: Option<(bool, f32)>,
    aniso_max: f32,
    taa: Taa,
    frames: u32,
    timing: Option<(std::time::Instant, f32, u32)>,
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
#[derive(Clone, Copy, PartialEq)]
pub struct FrameParams {
    /// The view-projection of the camera (not jittered).
    pub mvp: Mat4,
    /// Block coordinates of the region's corner (render space origin).
    pub anchor: (i32, i32),
    /// The eye in render space.
    pub eye: [f32; 3],
    pub look: ViewLook,
    pub ortho: bool,
    /// The perspective clip planes (the orthographic view's too, for the outline).
    pub near_far: (f32, f32),
    /// Fog `(start, end)` in blocks from the eye.
    pub fog: Option<(f32, f32)>,
    /// The ore view: its see-through faces are the ghost layer.
    pub ore_view: bool,
    /// The x-ray views have a dark sky.
    pub dark: bool,
}

impl FrameParams {
    pub fn new(cam: &Camera, aspect: f32, anchor: (i32, i32), look: ViewLook, ore_view: bool, dark: bool) -> Self {
        let ortho = cam.mode == crate::camera::CamMode::Iso;
        let near_far = if ortho { (200.0, 4000.0) } else { cam.clip_planes() };
        let (eye, _, _) = cam.view();
        Self { mvp: cam.mvp(aspect), anchor, eye, look, ortho, near_far, fog: cam.fog_range(), ore_view, dark }
    }
}

impl Renderer {
    pub fn new() -> Self {
        Self { shared: Arc::new(Mutex::new(GlShared::default())), res: Arc::new(Mutex::new(None)) }
    }

    pub fn queue(&self, u: Upload) {
        let mut sh = self.shared.lock().unwrap();
        match &u {
            Upload::Chunk { cx, cz, opaque, trans, y_range } => {
                if opaque.is_empty() && trans.is_empty() {
                    sh.bounds.remove(&(*cx, *cz));
                } else {
                    sh.bounds.insert((*cx, *cz), *y_range);
                }
            }
            Upload::Keep(x0, z0, x1, z1) => sh.bounds.retain(|k, _| k.0 >= *x0 && k.0 <= *x1 && k.1 >= *z0 && k.1 <= *z1),
        }
        sh.queue.push_back(u);
    }

    /// Builds the mip chains of the atlas (RGBA8, `ATLAS` square) and queues them for the next draw.
    pub fn set_atlas(&self, rgba: Arc<Vec<u8>>) {
        let levels = crate::atlas3d::build_mips(&rgba);
        self.shared.lock().unwrap().atlas = Some(Arc::new(levels));
    }

    pub fn pending(&self) -> usize {
        self.shared.lock().unwrap().queue.len()
    }

    /// The lowest and highest row of everything queued so far (E6), or `None` while the view is empty.
    pub fn y_range(&self) -> Option<YRange> {
        let sh = self.shared.lock().unwrap();
        sh.bounds.values().copied().reduce(|a, b| (a.0.min(b.0), a.1.max(b.1)))
    }

    /// TAA wants more frames to converge.
    pub fn wants_repaint(&self) -> bool {
        self.shared.lock().unwrap().wants_repaint
    }

    /// The egui paint callback for `rect`.
    pub fn callback(&self, rect: egui::Rect, params: FrameParams) -> egui::PaintCallback {
        let shared = self.shared.clone();
        let res = self.res.clone();
        egui::PaintCallback {
            rect,
            callback: Arc::new(egui_glow::CallbackFn::new(move |info, painter| {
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
                    r.draw(gl, &mut sh, &params, &info);
                }
            })),
        }
    }
}

fn bytes_of(v: &[Vertex]) -> &[u8] {
    // Vertex is repr(C), 16 bytes, no padding bytes (all fields initialised)
    unsafe { std::slice::from_raw_parts(v.as_ptr() as *const u8, std::mem::size_of_val(v)) }
}

pub(crate) unsafe fn build(gl: &glow::Context, vs: &str, fs: &str, what: &str) -> Result<Prog, String> {
    let compile = |kind: u32, src: &str| -> Result<glow::Shader, String> {
        let s = gl.create_shader(kind)?;
        gl.shader_source(s, src);
        gl.compile_shader(s);
        if !gl.get_shader_compile_status(s) {
            return Err(format!("3D shader ({what}): {}", gl.get_shader_info_log(s)));
        }
        Ok(s)
    };
    let v = compile(glow::VERTEX_SHADER, vs)?;
    let f = compile(glow::FRAGMENT_SHADER, fs)?;
    let p = gl.create_program()?;
    gl.attach_shader(p, v);
    gl.attach_shader(p, f);
    gl.link_program(p);
    if !gl.get_program_link_status(p) {
        return Err(format!("3D program ({what}): {}", gl.get_program_info_log(p)));
    }
    gl.delete_shader(v);
    gl.delete_shader(f);
    Ok(Prog { p })
}

unsafe fn colour_texture(gl: &glow::Context, w: i32, h: i32) -> Result<glow::Texture, String> {
    let t = gl.create_texture()?;
    gl.bind_texture(glow::TEXTURE_2D, Some(t));
    gl.tex_image_2d(glow::TEXTURE_2D, 0, glow::RGBA8 as i32, w, h, 0, glow::RGBA, glow::UNSIGNED_BYTE, glow::PixelUnpackData::Slice(None));
    for (p, v) in [(glow::TEXTURE_MIN_FILTER, glow::LINEAR), (glow::TEXTURE_MAG_FILTER, glow::LINEAR), (glow::TEXTURE_WRAP_S, glow::CLAMP_TO_EDGE), (glow::TEXTURE_WRAP_T, glow::CLAMP_TO_EDGE)] {
        gl.tex_parameter_i32(glow::TEXTURE_2D, p, v as i32);
    }
    Ok(t)
}

impl Targets {
    pub(crate) unsafe fn create(gl: &glow::Context, w: i32, h: i32) -> Result<Self, String> {
        let color = colour_texture(gl, w, h)?;
        let depth = gl.create_texture()?;
        gl.bind_texture(glow::TEXTURE_2D, Some(depth));
        gl.tex_image_2d(glow::TEXTURE_2D, 0, glow::DEPTH_COMPONENT24 as i32, w, h, 0, glow::DEPTH_COMPONENT, glow::UNSIGNED_INT, glow::PixelUnpackData::Slice(None));
        for (p, v) in [(glow::TEXTURE_MIN_FILTER, glow::NEAREST), (glow::TEXTURE_MAG_FILTER, glow::NEAREST), (glow::TEXTURE_WRAP_S, glow::CLAMP_TO_EDGE), (glow::TEXTURE_WRAP_T, glow::CLAMP_TO_EDGE)] {
            gl.tex_parameter_i32(glow::TEXTURE_2D, p, v as i32);
        }
        let fbo = gl.create_framebuffer()?;
        gl.bind_framebuffer(glow::FRAMEBUFFER, Some(fbo));
        gl.framebuffer_texture_2d(glow::FRAMEBUFFER, glow::COLOR_ATTACHMENT0, glow::TEXTURE_2D, Some(color), 0);
        gl.framebuffer_texture_2d(glow::FRAMEBUFFER, glow::DEPTH_ATTACHMENT, glow::TEXTURE_2D, Some(depth), 0);
        let ok = gl.check_framebuffer_status(glow::FRAMEBUFFER) == glow::FRAMEBUFFER_COMPLETE;
        gl.bind_framebuffer(glow::FRAMEBUFFER, None);
        if !ok {
            gl.delete_framebuffer(fbo);
            gl.delete_texture(color);
            gl.delete_texture(depth);
            return Err("framebuffer incomplete".into());
        }
        Ok(Self { w, h, color, depth, fbo, hist: None })
    }

    unsafe fn history(&mut self, gl: &glow::Context) -> bool {
        if self.hist.is_some() {
            return true;
        }
        let mk = || -> Result<(glow::Texture, glow::Framebuffer), String> {
            let t = colour_texture(gl, self.w, self.h)?;
            let f = gl.create_framebuffer()?;
            gl.bind_framebuffer(glow::FRAMEBUFFER, Some(f));
            gl.framebuffer_texture_2d(glow::FRAMEBUFFER, glow::COLOR_ATTACHMENT0, glow::TEXTURE_2D, Some(t), 0);
            let ok = gl.check_framebuffer_status(glow::FRAMEBUFFER) == glow::FRAMEBUFFER_COMPLETE;
            gl.bind_framebuffer(glow::FRAMEBUFFER, None);
            if ok { Ok((t, f)) } else { Err("history incomplete".into()) }
        };
        match (mk(), mk()) {
            (Ok(a), Ok(b)) => {
                self.hist = Some([a, b]);
                true
            }
            _ => false,
        }
    }

    pub(crate) unsafe fn free(self, gl: &glow::Context) {
        gl.delete_framebuffer(self.fbo);
        gl.delete_texture(self.color);
        gl.delete_texture(self.depth);
        if let Some(h) = self.hist {
            for (t, f) in h {
                gl.delete_texture(t);
                gl.delete_framebuffer(f);
            }
        }
    }
}

const ANISO_PARAM: u32 = 0x84FE;
const ANISO_MAX: u32 = 0x84FF;

impl GlRes {
    unsafe fn create(gl: &glow::Context) -> Result<Self, String> {
        let terrain = build(gl, VS, FS, "terrain")?;
        let sky = build(gl, FULL_VS, SKY_FS, "sky")?;
        let post = build(gl, FULL_VS, POST_FS, "finish")?;
        let taa_prog = build(gl, FULL_VS, TAA_FS, "taa")?;
        let vao = gl.create_vertex_array()?;
        let atlas = gl.create_texture()?;
        gl.bind_texture(glow::TEXTURE_2D_ARRAY, Some(atlas));
        gl.tex_parameter_i32(glow::TEXTURE_2D_ARRAY, glow::TEXTURE_WRAP_S, glow::CLAMP_TO_EDGE as i32);
        gl.tex_parameter_i32(glow::TEXTURE_2D_ARRAY, glow::TEXTURE_WRAP_T, glow::CLAMP_TO_EDGE as i32);
        gl.tex_parameter_i32(glow::TEXTURE_2D_ARRAY, glow::TEXTURE_BASE_LEVEL, 0);
        gl.tex_parameter_i32(glow::TEXTURE_2D_ARRAY, glow::TEXTURE_MAX_LEVEL, crate::atlas3d::MIP_LEVELS as i32 - 1);
        let layers = (crate::atlas3d::GRID * crate::atlas3d::GRID) as i32;
        for k in 0..crate::atlas3d::MIP_LEVELS {
            let s = (crate::atlas3d::TILE >> k).max(1) as i32;
            gl.tex_image_3d(glow::TEXTURE_2D_ARRAY, k as i32, glow::RGBA8 as i32, s, s, layers, 0, glow::RGBA, glow::UNSIGNED_BYTE, glow::PixelUnpackData::Slice(None));
        }
        let ext = gl.supported_extensions();
        let aniso_max = if ext.contains("GL_EXT_texture_filter_anisotropic") || ext.contains("GL_ARB_texture_filter_anisotropic") { gl.get_parameter_f32(ANISO_MAX).max(1.0) } else { 1.0 };
        Ok(Self {
            u_mvp: terrain.u(gl, "u_mvp"),
            u_origin: terrain.u(gl, "u_origin"),
            u_pass: terrain.u(gl, "u_pass"),
            u_eye: terrain.u(gl, "u_eye"),
            terrain,
            sky,
            post,
            taa_prog,
            vao,
            atlas,
            chunks: HashMap::new(),
            targets: None,
            fbo_ok: true,
            filter_applied: None,
            aniso_max,
            taa: Taa { n: 0, write: 0, last: None },
            frames: 0,
            timing: None,
        })
    }

    unsafe fn free(gl: &glow::Context, c: ChunkGpu) {
        for g in [c.opaque, c.trans].into_iter().flatten() {
            gl.delete_buffer(g.buf);
        }
    }

    unsafe fn make(gl: &glow::Context, v: &[Vertex], usage: u32) -> Option<Gpu> {
        if v.is_empty() {
            return None;
        }
        let buf = gl.create_buffer().ok()?;
        gl.bind_buffer(glow::ARRAY_BUFFER, Some(buf));
        gl.buffer_data_u8_slice(glow::ARRAY_BUFFER, bytes_of(v), usage);
        Some(Gpu { buf, n: v.len() as i32 })
    }

    unsafe fn upload(&mut self, gl: &glow::Context, sh: &mut GlShared) {
        if let Some(levels) = sh.atlas.take() {
            gl.bind_texture(glow::TEXTURE_2D_ARRAY, Some(self.atlas));
            let layers = (crate::atlas3d::GRID * crate::atlas3d::GRID) as i32;
            for (k, px) in levels.iter().enumerate() {
                let s = (crate::atlas3d::TILE >> k).max(1) as i32;
                gl.tex_image_3d(glow::TEXTURE_2D_ARRAY, k as i32, glow::RGBA8 as i32, s, s, layers, 0, glow::RGBA, glow::UNSIGNED_BYTE, glow::PixelUnpackData::Slice(Some(px)));
            }
            self.taa.last = None;
        }
        let mut budget = UPLOAD_BUDGET;
        sh.uploaded_bytes = 0;
        while let Some(u) = sh.queue.pop_front() {
            match u {
                Upload::Chunk { cx, cz, opaque, trans, y_range } => {
                    let bytes = (opaque.len() + trans.len()) * std::mem::size_of::<Vertex>();
                    if let Some(old) = self.chunks.remove(&(cx, cz)) {
                        Self::free(gl, old);
                    }
                    let c = ChunkGpu { opaque: Self::make(gl, &opaque, glow::STATIC_DRAW), trans: Self::make(gl, &trans, glow::DYNAMIC_DRAW), trans_cpu: trans, sorted_for: None, y: y_range };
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

    /// The mip filter and the anisotropy of the atlas, when the look changed them.
    unsafe fn apply_filter(&mut self, gl: &glow::Context, look: &ViewLook) {
        let want = (look.mips, look.aniso.clamp(1.0, self.aniso_max));
        if self.filter_applied == Some(want) {
            return;
        }
        gl.bind_texture(glow::TEXTURE_2D_ARRAY, Some(self.atlas));
        let min = if want.0 { glow::LINEAR_MIPMAP_LINEAR } else { glow::NEAREST };
        gl.tex_parameter_i32(glow::TEXTURE_2D_ARRAY, glow::TEXTURE_MIN_FILTER, min as i32);
        gl.tex_parameter_i32(glow::TEXTURE_2D_ARRAY, glow::TEXTURE_MAG_FILTER, glow::NEAREST as i32);
        if self.aniso_max > 1.0 {
            gl.tex_parameter_f32(glow::TEXTURE_2D_ARRAY, ANISO_PARAM, if want.0 { want.1 } else { 1.0 });
        }
        self.filter_applied = Some(want);
    }

    unsafe fn ensure_targets(&mut self, gl: &glow::Context, w: i32, h: i32) -> bool {
        if !self.fbo_ok {
            return false;
        }
        if self.targets.as_ref().is_some_and(|t| t.w == w && t.h == h) {
            return true;
        }
        if let Some(t) = self.targets.take() {
            t.free(gl);
        }
        self.taa.last = None;
        match Targets::create(gl, w, h) {
            Ok(t) => {
                self.targets = Some(t);
                true
            }
            Err(_) => {
                self.fbo_ok = false;
                false
            }
        }
    }

    /// Draws one pass over the chunks in `order` (indices into `list`).
    unsafe fn draw_pass(&self, gl: &glow::Context, list: &[((i32, i32), [f32; 3])], trans: bool, pass: i32, sh: &mut GlShared) {
        let stride = std::mem::size_of::<Vertex>() as i32;
        gl.uniform_1_i32(self.u_pass.as_ref(), pass);
        for &(key, o) in list {
            let Some(c) = self.chunks.get(&key) else { continue };
            let g = if trans { &c.trans } else { &c.opaque };
            let Some(g) = g else { continue };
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
            if pass != 2 {
                sh.drawn += 1;
                sh.triangles += (g.n / 3) as usize;
            }
        }
    }

    /// The terrain of one frame into the bound framebuffer (the sky is already there).
    unsafe fn draw_scene(&mut self, gl: &glow::Context, sh: &mut GlShared, params: &FrameParams, mvp: &Mat4, flat_sky: [f32; 3]) {
        let look = &params.look;
        // the chunks inside the frustum with their render-space corner, near to far
        let mut vis: Vec<(f32, (i32, i32), [f32; 3])> = Vec::with_capacity(self.chunks.len());
        for (&(cx, cz), c) in &self.chunks {
            let o = [(cx * 16 - params.anchor.0) as f32, 0.0, (cz * 16 - params.anchor.1) as f32];
            if chunk_outside(mvp, [o[0], o[2]], c.y) {
                continue;
            }
            let mid = [o[0] + 8.0, (c.y.0 + c.y.1) * 0.5, o[2] + 8.0];
            let d = [mid[0] - params.eye[0], mid[1] - params.eye[1], mid[2] - params.eye[2]];
            vis.push((d[0] * d[0] + d[1] * d[1] + d[2] * d[2], (cx, cz), o));
        }
        vis.sort_by(|a, b| a.0.partial_cmp(&b.0).unwrap_or(std::cmp::Ordering::Equal));
        let near_to_far: Vec<((i32, i32), [f32; 3])> = vis.iter().map(|v| (v.1, v.2)).collect();
        let far_to_near: Vec<((i32, i32), [f32; 3])> = near_to_far.iter().rev().copied().collect();

        let ghost = params.ore_view && look.ore_ghost;
        // E3: the quads of the nearest see-through chunks are put in order for the current eye
        if !ghost {
            let mut todo = 0;
            for &(key, o) in &near_to_far {
                if todo >= RESORT_PER_FRAME {
                    break;
                }
                let Some(c) = self.chunks.get_mut(&key) else { continue };
                if c.trans_cpu.len() < 12 {
                    continue;
                }
                let moved = c.sorted_for.is_none_or(|e| {
                    let d = [e[0] - params.eye[0], e[1] - params.eye[1], e[2] - params.eye[2]];
                    let dist = ((o[0] + 8.0 - params.eye[0]).powi(2) + (o[2] + 8.0 - params.eye[2]).powi(2)).sqrt();
                    d[0] * d[0] + d[1] * d[1] + d[2] * d[2] > (0.5f32.max(dist * 0.01)).powi(2)
                });
                if !moved {
                    continue;
                }
                let eye16 = [(params.eye[0] - o[0]) * 16.0, (params.eye[1] - o[1]) * 16.0, (params.eye[2] - o[2]) * 16.0];
                sort_quads_back_to_front(&mut c.trans_cpu, eye16);
                if let Some(g) = &c.trans {
                    gl.bind_buffer(glow::ARRAY_BUFFER, Some(g.buf));
                    gl.buffer_sub_data_u8_slice(glow::ARRAY_BUFFER, 0, bytes_of(&c.trans_cpu));
                }
                c.sorted_for = Some(params.eye);
                todo += 1;
            }
        }

        gl.enable(glow::DEPTH_TEST);
        gl.depth_func(glow::LEQUAL);
        gl.depth_mask(true);
        gl.disable(glow::CULL_FACE);
        gl.disable(glow::BLEND);
        gl.use_program(Some(self.terrain.p));
        gl.uniform_matrix_4_f32_slice(self.u_mvp.as_ref(), false, mvp);
        gl.uniform_3_f32(self.u_eye.as_ref(), params.eye[0], params.eye[1], params.eye[2]);
        let t = &self.terrain;
        match params.fog.filter(|_| look.fog) {
            Some((s, e)) => {
                let strength = if params.dark { 0.55 } else { 0.8 };
                gl.uniform_4_f32(t.u(gl, "u_fog").as_ref(), s, e, strength, 1.0);
            }
            None => gl.uniform_4_f32(t.u(gl, "u_fog").as_ref(), 0.0, 1.0, 0.0, 0.0),
        }
        let (_, horizon) = sky_colors(params.dark, look.sky, flat_sky);
        gl.uniform_3_f32(t.u(gl, "u_fog_color").as_ref(), horizon[0], horizon[1], horizon[2]);
        gl.uniform_1_f32(t.u(gl, "u_sun").as_ref(), if look.sun { 1.0 } else { 0.0 });
        gl.uniform_1_f32(t.u(gl, "u_cue").as_ref(), if ghost { 1.0 } else { 0.0 });
        gl.active_texture(glow::TEXTURE0);
        gl.bind_texture(glow::TEXTURE_2D_ARRAY, Some(self.atlas));
        gl.uniform_1_i32(t.u(gl, "u_atlas").as_ref(), 0);
        gl.bind_vertex_array(Some(self.vao));

        let blend = |gl: &glow::Context| {
            gl.enable(glow::BLEND);
            gl.blend_func_separate(glow::SRC_ALPHA, glow::ONE_MINUS_SRC_ALPHA, glow::ONE, glow::ONE_MINUS_SRC_ALPHA);
        };
        if ghost {
            // the dimmed world as one layer: its nearest surface into the depth buffer, then coloured where it is equal
            gl.color_mask(false, false, false, false);
            self.draw_pass(gl, &near_to_far, true, 2, sh);
            gl.color_mask(true, true, true, true);
            gl.depth_mask(false);
            blend(gl);
            self.draw_pass(gl, &near_to_far, true, 3, sh);
            // the ores (and the focused block) on top of it, depth-tested among themselves only
            gl.depth_mask(true);
            gl.clear(glow::DEPTH_BUFFER_BIT);
            gl.disable(glow::BLEND);
            self.draw_pass(gl, &near_to_far, false, 0, sh);
        } else {
            self.draw_pass(gl, &near_to_far, false, 0, sh);
            blend(gl);
            gl.depth_mask(false);
            self.draw_pass(gl, &far_to_near, true, 1, sh);
            gl.depth_mask(true);
            gl.disable(glow::BLEND);
        }
        for i in 0..4 {
            gl.disable_vertex_attrib_array(i);
        }
        gl.bind_buffer(glow::ARRAY_BUFFER, None);
    }

    unsafe fn draw(&mut self, gl: &glow::Context, sh: &mut GlShared, params: &FrameParams, info: &egui::PaintCallbackInfo) {
        let started = std::time::Instant::now();
        sh.drawn = 0;
        sh.triangles = 0;
        let look = params.look;
        self.apply_filter(gl, &look);
        let vp = info.viewport_in_pixels();
        let clip = info.clip_rect_in_pixels();
        let (w, h) = (vp.width_px.max(1), vp.height_px.max(1));
        let flat_sky = if params.dark { [22.0 / 255.0, 26.0 / 255.0, 34.0 / 255.0] } else { [138.0 / 255.0, 178.0 / 255.0, 226.0 / 255.0] };
        let post = look.needs_post(params.ortho) && self.ensure_targets(gl, w, h);

        if !post {
            // straight into egui's framebuffer, as before ST-2
            gl.clear(glow::DEPTH_BUFFER_BIT);
            let mvp = params.mvp;
            self.draw_scene(gl, sh, params, &mvp, flat_sky);
            self.finish_state(gl);
            sh.wants_repaint = false;
            self.taa.last = None;
            self.timing_end(gl, started);
            return;
        }

        // ---- TAA bookkeeping: history is kept while nothing changes
        let taa = look.aa == Aa::Taa && self.targets.as_mut().is_some_and(|t| t.history(gl));
        let changed = self.taa.last.as_ref() != Some(params) || sh.uploaded_bytes > 0;
        if changed {
            self.taa.n = 0;
        }
        self.taa.last = Some(*params);
        let mut mvp = params.mvp;
        if taa {
            let i = self.taa.n % TAA_FRAMES + 1;
            mvp = jittered(&params.mvp, (halton(i, 2) - 0.5) * 2.0 / w as f32, (halton(i, 3) - 0.5) * 2.0 / h as f32);
        }

        // ---- the scene into its own framebuffer
        gl.disable(glow::SCISSOR_TEST);
        gl.viewport(0, 0, w, h);
        let (color, depth, fbo) = {
            let t = self.targets.as_ref().unwrap();
            (t.color, t.depth, t.fbo)
        };
        gl.bind_framebuffer(glow::FRAMEBUFFER, Some(fbo));
        gl.disable(glow::DEPTH_TEST);
        gl.disable(glow::BLEND);
        gl.depth_mask(true);
        gl.color_mask(true, true, true, true);
        gl.clear(glow::DEPTH_BUFFER_BIT);
        let (top, horizon) = sky_colors(params.dark, look.sky, flat_sky);
        gl.bind_vertex_array(Some(self.vao));
        gl.use_program(Some(self.sky.p));
        gl.uniform_3_f32(self.sky.u(gl, "u_top").as_ref(), top[0], top[1], top[2]);
        gl.uniform_3_f32(self.sky.u(gl, "u_horizon").as_ref(), horizon[0], horizon[1], horizon[2]);
        gl.draw_arrays(glow::TRIANGLES, 0, 3);
        self.draw_scene(gl, sh, params, &mvp, flat_sky);

        // ---- TAA resolve
        let mut shown = color;
        let mut fxaa = look.aa == Aa::Fxaa;
        if taa {
            let (hist, cur) = {
                let t = self.targets.as_ref().unwrap();
                let hs = t.hist.as_ref().unwrap();
                (hs[1 - self.taa.write], hs[self.taa.write])
            };
            gl.bind_framebuffer(glow::FRAMEBUFFER, Some(cur.1));
            gl.disable(glow::DEPTH_TEST);
            gl.use_program(Some(self.taa_prog.p));
            gl.active_texture(glow::TEXTURE0);
            gl.bind_texture(glow::TEXTURE_2D, Some(color));
            gl.active_texture(glow::TEXTURE1);
            gl.bind_texture(glow::TEXTURE_2D, Some(hist.0));
            gl.uniform_1_i32(self.taa_prog.u(gl, "u_color").as_ref(), 0);
            gl.uniform_1_i32(self.taa_prog.u(gl, "u_hist").as_ref(), 1);
            gl.uniform_2_f32(self.taa_prog.u(gl, "u_texel").as_ref(), 1.0 / w as f32, 1.0 / h as f32);
            let alpha = if self.taa.n == 0 { 1.0 } else { (1.0 / (self.taa.n as f32 + 1.0)).max(0.08) };
            gl.uniform_1_f32(self.taa_prog.u(gl, "u_alpha").as_ref(), alpha);
            gl.draw_arrays(glow::TRIANGLES, 0, 3);
            shown = cur.0;
            self.taa.write = 1 - self.taa.write;
            self.taa.n = (self.taa.n + 1).min(TAA_FRAMES);
            // while the camera moves the history is empty: FXAA covers for it
            fxaa = self.taa.n < 3;
            sh.wants_repaint = self.taa.n < TAA_FRAMES;
        } else {
            sh.wants_repaint = false;
        }

        // ---- the finishing pass into egui's framebuffer
        gl.bind_framebuffer(glow::FRAMEBUFFER, None);
        gl.viewport(vp.left_px, vp.from_bottom_px, vp.width_px, vp.height_px);
        gl.enable(glow::SCISSOR_TEST);
        gl.scissor(clip.left_px, clip.from_bottom_px, clip.width_px, clip.height_px);
        gl.disable(glow::DEPTH_TEST);
        gl.disable(glow::BLEND);
        gl.use_program(Some(self.post.p));
        gl.active_texture(glow::TEXTURE0);
        gl.bind_texture(glow::TEXTURE_2D, Some(shown));
        gl.active_texture(glow::TEXTURE1);
        gl.bind_texture(glow::TEXTURE_2D, Some(depth));
        let p = &self.post;
        gl.uniform_1_i32(p.u(gl, "u_color").as_ref(), 0);
        gl.uniform_1_i32(p.u(gl, "u_depth").as_ref(), 1);
        gl.uniform_2_f32(p.u(gl, "u_texel").as_ref(), 1.0 / w as f32, 1.0 / h as f32);
        gl.uniform_1_f32(p.u(gl, "u_fxaa").as_ref(), if fxaa { 1.0 } else { 0.0 });
        let outline = match look.outline {
            Outline::Off => false,
            Outline::Iso => params.ortho,
            Outline::Always => true,
        };
        gl.uniform_4_f32(p.u(gl, "u_outline").as_ref(), outline as i32 as f32, params.ortho as i32 as f32, params.near_far.0, params.near_far.1);
        gl.uniform_4_f32(p.u(gl, "u_grade").as_ref(), look.grade as i32 as f32, 1.07, 1.12, 0.18);
        gl.draw_arrays(glow::TRIANGLES, 0, 3);
        gl.active_texture(glow::TEXTURE1);
        gl.bind_texture(glow::TEXTURE_2D, None);
        gl.active_texture(glow::TEXTURE0);
        gl.bind_texture(glow::TEXTURE_2D, None);
        self.finish_state(gl);
        self.timing_end(gl, started);
    }

    /// Hands the GL state back to egui.
    unsafe fn finish_state(&self, gl: &glow::Context) {
        gl.depth_mask(true);
        gl.color_mask(true, true, true, true);
        gl.disable(glow::DEPTH_TEST);
        for i in 0..4 {
            gl.disable_vertex_attrib_array(i);
        }
        gl.bind_vertex_array(None);
        gl.bind_buffer(glow::ARRAY_BUFFER, None);
        gl.use_program(None);
    }

    /// `MC_STUDIO_GPU_TIME=1`: the time of the callback with the GPU waited for, averaged and printed every 120 frames.
    unsafe fn timing_end(&mut self, gl: &glow::Context, started: std::time::Instant) {
        static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
        if !*ON.get_or_init(|| std::env::var_os("MC_STUDIO_GPU_TIME").is_some()) {
            return;
        }
        gl.finish();
        let ms = started.elapsed().as_secs_f32() * 1000.0;
        let (since, sum, n) = self.timing.get_or_insert((std::time::Instant::now(), 0.0, 0));
        *sum += ms;
        *n += 1;
        self.frames += 1;
        if *n >= 120 || since.elapsed().as_secs_f32() > 4.0 {
            eprintln!("gl3d: {:.3} ms per frame over {} frames", *sum / *n as f32, *n);
            self.timing = None;
        }
    }
}

/// The sky's top and horizon colours (the fog takes the horizon's): a gradient, or the old flat colour.
fn sky_colors(dark: bool, gradient: bool, flat: [f32; 3]) -> ([f32; 3], [f32; 3]) {
    if !gradient {
        (flat, flat)
    } else if dark {
        ([0.07, 0.085, 0.12], [0.14, 0.165, 0.21])
    } else {
        ([0.33, 0.52, 0.85], [0.72, 0.83, 0.94])
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::camera::CamMode;

    fn quad(z: u16) -> [Vertex; 6] {
        let mut v = [Vertex::default(); 6];
        for (i, x) in v.iter_mut().enumerate() {
            x.pos = [(i as u16) % 2, 0, z];
            x.tile = z as u8;
        }
        v
    }

    #[test]
    fn a_tall_chunk_is_inside_the_view_by_its_real_rows() {
        // E1: rows 400..520 of a tall preview, looked at from an orbit camera aimed at row 460
        let mut cam = Camera::framing(CamMode::Orbit, 256.0);
        cam.target = [128.0, 460.0, 128.0];
        let mvp = cam.mvp(1.5);
        assert!(!chunk_outside(&mvp, [120.0, 120.0], (400.0, 520.0)), "the chunk at the target is drawn");
        // the old fixed box (rows 0..128): chunks whose real rows are in view but whose fake box is outside were culled and popped at the edges
        let mut popped = 0;
        for gx in -30..30 {
            for gz in -30..30 {
                let o = [gx as f32 * 16.0, gz as f32 * 16.0];
                if !chunk_outside(&mvp, o, (400.0, 520.0)) && chunk_outside(&mvp, o, (0.0, 128.0)) {
                    popped += 1;
                }
            }
        }
        assert!(popped > 0, "a fixed box culls chunks that are on screen");
        // a chunk really behind the camera is still culled
        let (e, y, p) = cam.view();
        let f = Camera::fwd(y, p);
        let b = [e[0] - f[0] * 80.0, e[2] - f[2] * 80.0];
        assert!(chunk_outside(&mvp, [b[0] - 8.0, b[1] - 8.0], (e[1] - f[1] * 80.0 - 2.0, e[1] - f[1] * 80.0 + 2.0)));
    }

    #[test]
    fn the_see_through_quads_are_sorted_far_to_near_and_back_again() {
        let mut v: Vec<Vertex> = Vec::new();
        for z in [10u16, 40, 20, 30] {
            v.extend_from_slice(&quad(z));
        }
        let order = |v: &[Vertex]| v.chunks(6).map(|q| q[0].pos[2]).collect::<Vec<_>>();
        sort_quads_back_to_front(&mut v, [0.0, 0.0, 0.0]);
        assert_eq!(order(&v), vec![40, 30, 20, 10], "the eye at z 0: the largest z is the farthest");
        sort_quads_back_to_front(&mut v, [0.0, 0.0, 100.0]);
        assert_eq!(order(&v), vec![10, 20, 30, 40], "the eye on the other side reverses it");
        // every quad stays whole
        assert!(v.chunks(6).all(|q| q.iter().all(|x| x.pos[2] == q[0].pos[2])));
        assert_eq!(v.len(), 24);
        // a single quad and an empty list are fine
        let mut one = quad(5).to_vec();
        sort_quads_back_to_front(&mut one, [0.0; 3]);
        assert_eq!(one.len(), 6);
        sort_quads_back_to_front(&mut Vec::new(), [0.0; 3]);
    }

    #[test]
    fn the_look_spec_keys_set_the_look() {
        let mut l = ViewLook::default();
        assert_eq!(l.aa, Aa::Fxaa);
        l.apply_kv("aa", "taa");
        l.apply_kv("fog", "0");
        l.apply_kv("outline", "always");
        assert_eq!((l.aa, l.fog, l.outline), (Aa::Taa, false, Outline::Always));
        l.apply_kv("look", "off");
        assert_eq!(l, ViewLook::off());
        assert!(!l.needs_post(true));
        assert!(ViewLook::default().needs_post(false));
    }

    #[test]
    fn the_halton_jitter_stays_inside_the_pixel() {
        for i in 1..=TAA_FRAMES {
            let (x, y) = (halton(i, 2), halton(i, 3));
            assert!((0.0..1.0).contains(&x) && (0.0..1.0).contains(&y));
        }
    }
}

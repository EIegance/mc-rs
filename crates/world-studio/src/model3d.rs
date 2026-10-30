//! The entity turntable of the Entities page (ST follow-up): the base mob's model (`mc-model`, the same boxes and UV layout the game client
//! draws, in its neutral pose) with the variant's texture and size on a slowly turning platform. Drag to turn, scroll to zoom, double-click to
//! reset. It is drawn like the 3D preview: an egui paint callback into its own framebuffer, then the finishing pass with FXAA (`gl3d`).
//!
//! A floor of one-block squares shows the size: a variant at scale 2 stands two squares tall for each square of a scale 1 mob.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use eframe::egui;
use eframe::egui_glow;
use eframe::glow::{self, HasContext};

use crate::camera::{look_at, mul, perspective, Mat4};
use crate::gl3d::{build, Prog, Targets, FULL_VS, POST_FS};

/// Floats per vertex: position, texture coordinate, normal.
const STRIDE_F: usize = 8;
/// Half the side of the floor in blocks.
const FLOOR: f32 = 4.0;
/// Radians per second.
const SPIN: f32 = 0.5;
/// Seconds without input before the platform turns again.
const IDLE: f64 = 2.0;
const FOV: f32 = 38.0;

/// A picture to wrap on the model: RGBA8, any size (the UV layout is relative).
#[derive(Clone)]
pub struct Skin {
    /// Changes whenever the pixels do.
    pub key: String,
    pub size: (u32, u32),
    pub rgba: Arc<Vec<u8>>,
}

/// The flattened model of a base mob at a size.
pub struct MeshData {
    /// Interleaved position, texture coordinate, normal.
    pub verts: Vec<f32>,
    /// The vertices drawn opaque first, then the translucent shell (the slime's outer body).
    pub opaque: usize,
    pub shell: usize,
    /// The tallest point in blocks.
    pub height: f32,
}

/// The triangles of the base mob `base` (a key of `mc_content::entities::BASES`) at `scale` times the renderer's own scale; `None` for a mob
/// that has no model here.
pub fn build_mesh(base: &str, scale: f32) -> Option<MeshData> {
    let m = mc_model::model_for_base(base)?;
    let k = m.scale * scale;
    let body = mc_model::mesh::flatten(&m.parts, k);
    let shell = mc_model::mesh::flatten(&m.shell, k);
    let (_, hi) = mc_model::mesh::bounds(&body);
    let mut verts = Vec::with_capacity((body.len() + shell.len()) * STRIDE_F);
    for v in body.iter().chain(&shell) {
        verts.extend_from_slice(&v.pos);
        verts.extend_from_slice(&v.uv);
        verts.extend_from_slice(&v.normal);
    }
    Some(MeshData { verts, opaque: body.len(), shell: shell.len(), height: hi[1] })
}

/// What the camera looks at and how far away it is, for a mob `height` blocks tall at the zoom `zoom` (1 = the default).
pub fn framing(height: f32, zoom: f32) -> ([f32; 3], f32) {
    let h = height.max(1.2);
    ([0.0, h * 0.5, 0.0], (h * 1.9 + 1.2) / zoom.clamp(0.25, 4.0))
}

/// The view-projection of the orbit camera (yaw 0 sees the mob from behind, its front is -z; the platform turns by moving the eye).
pub fn orbit_mvp(yaw: f32, pitch: f32, target: [f32; 3], dist: f32, aspect: f32) -> (Mat4, [f32; 3]) {
    let eye = [target[0] + dist * pitch.cos() * yaw.sin(), target[1] + dist * pitch.sin(), target[2] + dist * pitch.cos() * yaw.cos()];
    let view = look_at(eye, target, [0.0, 1.0, 0.0]);
    let proj = perspective(FOV.to_radians(), aspect.max(0.1), 0.05, 200.0);
    (mul(&proj, &view), eye)
}

// ------------------------------------------------------------------ GL

const VS: &str = r#"#version 330 core
layout(location = 0) in vec3 a_pos;
layout(location = 1) in vec2 a_uv;
layout(location = 2) in vec3 a_n;
uniform mat4 u_mvp;
out vec2 v_uv;
out vec3 v_n;
out vec3 v_pos;
void main() {
    v_uv = a_uv;
    v_n = a_n;
    v_pos = a_pos;
    gl_Position = u_mvp * vec4(a_pos, 1.0);
}
"#;

const FS: &str = r#"#version 330 core
uniform sampler2D u_tex;
// 0 the mob, 1 the floor
uniform int u_mode;
uniform float u_has_tex;
in vec2 v_uv;
in vec3 v_n;
in vec3 v_pos;
out vec4 o_color;
void main() {
    if (u_mode == 1) {
        vec2 c = floor(v_pos.xz + 0.0);
        float chk = mod(c.x + c.y, 2.0);
        vec3 col = mix(vec3(0.30, 0.33, 0.37), vec3(0.37, 0.40, 0.45), chk);
        float edge = smoothstep(3.2, 4.0, max(abs(v_pos.x), abs(v_pos.z)));
        o_color = vec4(mix(col, vec3(0.16, 0.18, 0.22), edge), 1.0);
        return;
    }
    vec4 base = u_has_tex > 0.5 ? texture(u_tex, v_uv) : vec4(0.72, 0.74, 0.78, 1.0);
    if (base.a < 0.1) discard;
    vec3 n = normalize(v_n);
    float l = 0.52 + 0.30 * max(dot(n, normalize(vec3(0.35, 0.85, 0.45))), 0.0) + 0.18 * max(dot(n, normalize(vec3(-0.6, 0.2, 0.7))), 0.0);
    o_color = vec4(base.rgb * l, base.a);
}
"#;

struct Shared {
    mesh: Vec<f32>,
    opaque: usize,
    shell: usize,
    mesh_rev: u64,
    skin: Option<Skin>,
    skin_rev: u64,
    mvp: Mat4,
    error: Option<String>,
}

struct Res {
    mob: Prog,
    post: Prog,
    vao: glow::VertexArray,
    vbo: glow::Buffer,
    floor_vbo: glow::Buffer,
    tex: glow::Texture,
    has_tex: bool,
    mesh_rev: u64,
    skin_rev: u64,
    targets: Option<Targets>,
}

impl Res {
    unsafe fn create(gl: &glow::Context) -> Result<Self, String> {
        let mob = build(gl, VS, FS, "turntable")?;
        let post = build(gl, FULL_VS, POST_FS, "turntable finish")?;
        let vao = gl.create_vertex_array()?;
        let vbo = gl.create_buffer()?;
        let floor_vbo = gl.create_buffer()?;
        let f = FLOOR;
        let quad: [[f32; 3]; 6] = [[-f, 0.0, -f], [f, 0.0, -f], [f, 0.0, f], [-f, 0.0, -f], [f, 0.0, f], [-f, 0.0, f]];
        let floor: Vec<f32> = quad.iter().flat_map(|p| [p[0], p[1], p[2], 0.0, 0.0, 0.0, 1.0, 0.0]).collect();
        gl.bind_buffer(glow::ARRAY_BUFFER, Some(floor_vbo));
        gl.buffer_data_u8_slice(glow::ARRAY_BUFFER, bytes_of(&floor), glow::STATIC_DRAW);
        let tex = gl.create_texture()?;
        gl.bind_texture(glow::TEXTURE_2D, Some(tex));
        for (p, v) in [(glow::TEXTURE_MIN_FILTER, glow::NEAREST), (glow::TEXTURE_MAG_FILTER, glow::NEAREST), (glow::TEXTURE_WRAP_S, glow::CLAMP_TO_EDGE), (glow::TEXTURE_WRAP_T, glow::CLAMP_TO_EDGE)] {
            gl.tex_parameter_i32(glow::TEXTURE_2D, p, v as i32);
        }
        Ok(Self { mob, post, vao, vbo, floor_vbo, tex, has_tex: false, mesh_rev: 0, skin_rev: 0, targets: None })
    }

    unsafe fn attribs(&self, gl: &glow::Context, buf: glow::Buffer) {
        gl.bind_buffer(glow::ARRAY_BUFFER, Some(buf));
        let stride = (STRIDE_F * 4) as i32;
        gl.enable_vertex_attrib_array(0);
        gl.vertex_attrib_pointer_f32(0, 3, glow::FLOAT, false, stride, 0);
        gl.enable_vertex_attrib_array(1);
        gl.vertex_attrib_pointer_f32(1, 2, glow::FLOAT, false, stride, 12);
        gl.enable_vertex_attrib_array(2);
        gl.vertex_attrib_pointer_f32(2, 3, glow::FLOAT, false, stride, 20);
    }

    unsafe fn draw(&mut self, gl: &glow::Context, sh: &mut Shared, info: &egui::PaintCallbackInfo) {
        if self.mesh_rev != sh.mesh_rev {
            self.mesh_rev = sh.mesh_rev;
            gl.bind_buffer(glow::ARRAY_BUFFER, Some(self.vbo));
            gl.buffer_data_u8_slice(glow::ARRAY_BUFFER, bytes_of(&sh.mesh), glow::DYNAMIC_DRAW);
        }
        if self.skin_rev != sh.skin_rev {
            self.skin_rev = sh.skin_rev;
            gl.bind_texture(glow::TEXTURE_2D, Some(self.tex));
            match &sh.skin {
                Some(s) => {
                    gl.pixel_store_i32(glow::UNPACK_ALIGNMENT, 1);
                    gl.tex_image_2d(glow::TEXTURE_2D, 0, glow::RGBA8 as i32, s.size.0 as i32, s.size.1 as i32, 0, glow::RGBA, glow::UNSIGNED_BYTE, glow::PixelUnpackData::Slice(Some(&s.rgba)));
                    self.has_tex = true;
                }
                None => self.has_tex = false,
            }
        }
        let vp = info.viewport_in_pixels();
        let clip = info.clip_rect_in_pixels();
        let (w, h) = (vp.width_px.max(1), vp.height_px.max(1));
        if self.targets.as_ref().is_none_or(|t| t.w != w || t.h != h) {
            if let Some(t) = self.targets.take() {
                t.free(gl);
            }
            match Targets::create(gl, w, h) {
                Ok(t) => self.targets = Some(t),
                Err(e) => {
                    sh.error = Some(e);
                    return;
                }
            }
        }
        let t = self.targets.as_ref().unwrap();
        // ---- the scene into its own framebuffer
        gl.disable(glow::SCISSOR_TEST);
        gl.viewport(0, 0, w, h);
        gl.bind_framebuffer(glow::FRAMEBUFFER, Some(t.fbo));
        gl.depth_mask(true);
        gl.color_mask(true, true, true, true);
        gl.clear_color(0.16, 0.18, 0.22, 1.0);
        gl.clear(glow::COLOR_BUFFER_BIT | glow::DEPTH_BUFFER_BIT);
        gl.enable(glow::DEPTH_TEST);
        gl.depth_func(glow::LESS);
        gl.disable(glow::CULL_FACE);
        gl.disable(glow::BLEND);
        gl.bind_vertex_array(Some(self.vao));
        gl.use_program(Some(self.mob.p));
        gl.uniform_matrix_4_f32_slice(self.mob.u(gl, "u_mvp").as_ref(), false, &sh.mvp);
        gl.uniform_1_i32(self.mob.u(gl, "u_tex").as_ref(), 0);
        gl.uniform_1_f32(self.mob.u(gl, "u_has_tex").as_ref(), self.has_tex as i32 as f32);
        gl.active_texture(glow::TEXTURE0);
        gl.bind_texture(glow::TEXTURE_2D, Some(self.tex));
        let u_mode = self.mob.u(gl, "u_mode");
        // the floor
        gl.uniform_1_i32(u_mode.as_ref(), 1);
        self.attribs(gl, self.floor_vbo);
        gl.draw_arrays(glow::TRIANGLES, 0, 6);
        // the mob, then the shell
        gl.uniform_1_i32(u_mode.as_ref(), 0);
        self.attribs(gl, self.vbo);
        if sh.opaque > 0 {
            gl.draw_arrays(glow::TRIANGLES, 0, sh.opaque as i32);
        }
        if sh.shell > 0 {
            gl.enable(glow::BLEND);
            gl.blend_func(glow::SRC_ALPHA, glow::ONE_MINUS_SRC_ALPHA);
            gl.depth_mask(false);
            gl.draw_arrays(glow::TRIANGLES, sh.opaque as i32, sh.shell as i32);
            gl.depth_mask(true);
            gl.disable(glow::BLEND);
        }
        // ---- the finishing pass (FXAA) into egui's framebuffer
        gl.bind_framebuffer(glow::FRAMEBUFFER, None);
        gl.viewport(vp.left_px, vp.from_bottom_px, vp.width_px, vp.height_px);
        gl.enable(glow::SCISSOR_TEST);
        gl.scissor(clip.left_px, clip.from_bottom_px, clip.width_px, clip.height_px);
        gl.disable(glow::DEPTH_TEST);
        gl.use_program(Some(self.post.p));
        gl.active_texture(glow::TEXTURE0);
        gl.bind_texture(glow::TEXTURE_2D, Some(t.color));
        gl.active_texture(glow::TEXTURE1);
        gl.bind_texture(glow::TEXTURE_2D, Some(t.depth));
        let p = &self.post;
        gl.uniform_1_i32(p.u(gl, "u_color").as_ref(), 0);
        gl.uniform_1_i32(p.u(gl, "u_depth").as_ref(), 1);
        gl.uniform_2_f32(p.u(gl, "u_texel").as_ref(), 1.0 / w as f32, 1.0 / h as f32);
        gl.uniform_1_f32(p.u(gl, "u_fxaa").as_ref(), 1.0);
        gl.uniform_4_f32(p.u(gl, "u_outline").as_ref(), 0.0, 0.0, 0.05, 200.0);
        gl.uniform_4_f32(p.u(gl, "u_grade").as_ref(), 0.0, 1.0, 1.0, 0.0);
        gl.draw_arrays(glow::TRIANGLES, 0, 3);
        gl.active_texture(glow::TEXTURE1);
        gl.bind_texture(glow::TEXTURE_2D, None);
        gl.active_texture(glow::TEXTURE0);
        gl.bind_texture(glow::TEXTURE_2D, None);
        // hand the state back to egui
        gl.depth_mask(true);
        gl.color_mask(true, true, true, true);
        for i in 0..3 {
            gl.disable_vertex_attrib_array(i);
        }
        gl.bind_vertex_array(None);
        gl.bind_buffer(glow::ARRAY_BUFFER, None);
        gl.use_program(None);
    }
}

fn bytes_of(v: &[f32]) -> &[u8] {
    // f32 has no padding and any bit pattern is a valid byte string
    unsafe { std::slice::from_raw_parts(v.as_ptr() as *const u8, std::mem::size_of_val(v)) }
}

// ------------------------------------------------------------------ the widget

/// The turntable: the camera, the input and the GL state behind one paint callback.
pub struct Turntable {
    shared: Arc<Mutex<Shared>>,
    res: Arc<Mutex<Option<Res>>>,
    yaw: f32,
    pitch: f32,
    zoom: f32,
    /// The time of the last drag or scroll.
    touched: f64,
    /// What the mesh was made for: base, scale bits.
    mesh_for: Option<(String, u32)>,
    height: f32,
    skin_key: Option<String>,
    /// The vanilla textures read from the client jar, by path (`None`: the jar or the file is not there).
    vanilla: HashMap<String, Option<Skin>>,
}

impl Default for Turntable {
    fn default() -> Self {
        Self {
            shared: Arc::new(Mutex::new(Shared { mesh: Vec::new(), opaque: 0, shell: 0, mesh_rev: 0, skin: None, skin_rev: 0, mvp: [0.0; 16], error: None })),
            res: Arc::new(Mutex::new(None)),
            yaw: std::f32::consts::PI + 0.6,
            pitch: 0.28,
            zoom: 1.0,
            touched: -1000.0,
            mesh_for: None,
            height: 2.0,
            skin_key: None,
            vanilla: HashMap::new(),
        }
    }
}

impl Turntable {
    /// The vanilla texture of a base mob from the user's own jar, cached.
    fn vanilla_skin(&mut self, path: &str) -> Option<Skin> {
        self.vanilla
            .entry(path.to_string())
            .or_insert_with(|| {
                let jar = crate::atlas3d::find_jar()?;
                let (w, h, rgba) = crate::atlas3d::jar_png(&jar, path)?;
                Some(Skin { key: format!("vanilla:{path}"), size: (w as u32, h as u32), rgba: Arc::new(rgba) })
            })
            .clone()
    }

    /// Draws the turntable of `base` at `scale` with `skin` (or the base mob's own texture when there is none and the jar is found).
    /// Returns false, drawing nothing, for a mob without a model here.
    pub fn show(&mut self, ui: &mut egui::Ui, base: &mc_content::entities::Base, scale: f32, skin: Option<Skin>) -> bool {
        let want = (base.key.to_string(), scale.to_bits());
        if mc_model::model_for_base(base.key).is_none() {
            return false;
        }
        let skin = skin.or_else(|| self.vanilla_skin(base.texture));
        let ctx = ui.ctx().clone();
        let now = ctx.input(|i| i.time);
        let dt = ctx.input(|i| i.stable_dt).min(0.1);
        let width = ui.available_width().clamp(200.0, 460.0);
        let (rect, resp) = ui.allocate_exact_size(egui::vec2(width, (width * 0.8).clamp(200.0, 340.0)), egui::Sense::click_and_drag());
        if resp.dragged() {
            let d = resp.drag_delta();
            self.yaw -= d.x * 0.01;
            self.pitch = (self.pitch + d.y * 0.008).clamp(-0.2, 1.3);
            self.touched = now;
        }
        if resp.hovered() {
            let scroll = ctx.input(|i| i.smooth_scroll_delta.y);
            if scroll != 0.0 {
                self.zoom = (self.zoom * (scroll * 0.0015).exp()).clamp(0.25, 4.0);
                self.touched = now;
            }
        }
        if resp.double_clicked() {
            self.zoom = 1.0;
            self.pitch = 0.28;
            self.touched = -1000.0;
        }
        if now - self.touched > IDLE && !resp.dragged() {
            self.yaw = (self.yaw + dt * SPIN) % std::f32::consts::TAU;
        }
        ctx.request_repaint();
        // the data for the callback
        {
            let mut sh = self.shared.lock().unwrap();
            if self.mesh_for.as_ref() != Some(&want) {
                if let Some(m) = build_mesh(base.key, scale) {
                    sh.mesh = m.verts;
                    sh.opaque = m.opaque;
                    sh.shell = m.shell;
                    sh.mesh_rev += 1;
                    self.height = m.height;
                    self.mesh_for = Some(want);
                }
            }
            let key = skin.as_ref().map(|s| s.key.clone());
            if key != self.skin_key {
                sh.skin = skin;
                sh.skin_rev += 1;
                self.skin_key = key;
            }
            let (target, dist) = framing(self.height, self.zoom);
            sh.mvp = orbit_mvp(self.yaw, self.pitch, target, dist, rect.width() / rect.height()).0;
        }
        let shared = self.shared.clone();
        let res = self.res.clone();
        ui.painter_at(rect).add(egui::PaintCallback {
            rect,
            callback: Arc::new(egui_glow::CallbackFn::new(move |info, painter| {
                let gl = painter.gl();
                let mut sh = shared.lock().unwrap();
                let mut slot = res.lock().unwrap();
                if slot.is_none() {
                    match unsafe { Res::create(gl) } {
                        Ok(r) => *slot = Some(r),
                        Err(e) => {
                            sh.error = Some(e);
                            return;
                        }
                    }
                }
                unsafe { slot.as_mut().unwrap().draw(gl, &mut sh, &info) };
            })),
        });
        if let Some(e) = &self.shared.lock().unwrap().error {
            ui.painter_at(rect).text(rect.center(), egui::Align2::CENTER_CENTER, format!("3D view unavailable: {e}"), egui::FontId::proportional(13.0), egui::Color32::from_rgb(240, 120, 100));
        }
        ui.painter_at(rect).rect_stroke(rect, 0.0, egui::Stroke::new(1.0, egui::Color32::from_gray(80)), egui::StrokeKind::Inside);
        ui.weak(format!("{:.2} blocks tall; the floor squares are one block. Drag to turn, scroll to zoom, double-click to reset.", self.height));
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_common_bases_have_a_mesh_and_the_others_do_not() {
        for key in mc_model::SUPPORTED {
            let m = build_mesh(key, 1.0).unwrap_or_else(|| panic!("{key}"));
            assert_eq!(m.verts.len(), (m.opaque + m.shell) * STRIDE_F, "{key}");
            assert!(m.height > 0.3 && m.height < 4.0, "{key}: {}", m.height);
        }
        assert!(build_mesh("blaze", 1.0).is_none() && build_mesh("iron_golem", 1.0).is_none());
        // every key of the Studio's list that claims a model has one
        for b in mc_content::entities::BASES.iter() {
            assert_eq!(build_mesh(b.key, 1.0).is_some(), mc_model::SUPPORTED.contains(&b.key), "{}", b.key);
        }
    }

    #[test]
    fn the_variants_scale_scales_the_model_about_its_feet() {
        let a = build_mesh("zombie", 1.0).unwrap();
        let b = build_mesh("zombie", 2.0).unwrap();
        // the feet stay on the floor (the 0.0078 lift scales with it), the head is twice as high
        assert!((b.height / a.height - 2.0).abs() < 1e-4);
        assert_eq!(a.verts.len(), b.verts.len());
        // the slime has a translucent shell after its opaque inner body
        let s = build_mesh("slime", 1.0).unwrap();
        assert!(s.shell > 0 && s.opaque > s.shell);
    }

    #[test]
    fn the_camera_looks_at_the_middle_of_the_mob_and_the_default_view_sees_all_of_it() {
        let (target, dist) = framing(2.0, 1.0);
        assert_eq!(target, [0.0, 1.0, 0.0]);
        let (mvp, eye) = orbit_mvp(0.6, 0.28, target, dist, 1.25);
        // the eye is `dist` from the target
        let d = ((eye[0] - target[0]).powi(2) + (eye[1] - target[1]).powi(2) + (eye[2] - target[2]).powi(2)).sqrt();
        assert!((d - dist).abs() < 1e-3);
        // the head top and the feet are inside the picture
        for p in [[0.0, 0.0, 0.0], [0.0, 2.0, 0.0]] {
            let c = crate::camera::project(&mvp, p);
            let (x, y) = (c[0] / c[3], c[1] / c[3]);
            assert!(c[3] > 0.0 && x.abs() < 1.0 && y.abs() < 1.0, "{p:?} -> {x} {y}");
        }
        // zooming in brings the eye closer, and a taller mob backs it off
        assert!(framing(2.0, 2.0).1 < dist && framing(4.0, 1.0).1 > dist);
    }

    #[test]
    fn the_widget_draws_headless_for_a_model_and_declines_a_mob_without_one() {
        let ctx = egui::Context::default();
        let mut t = Turntable::default();
        let zombie = mc_content::entities::base("zombie").unwrap();
        let blaze = mc_content::entities::base("blaze").unwrap();
        let mut drawn = (false, true);
        crate::ui_pages::test_frame(&ctx, |ui| {
            drawn.0 = t.show(ui, zombie, 1.0, Some(Skin { key: "t".into(), size: (2, 2), rgba: Arc::new(vec![255; 16]) }));
            drawn.1 = t.show(ui, blaze, 1.0, None);
        });
        assert_eq!(drawn, (true, false));
        assert!(t.shared.lock().unwrap().opaque > 0);
    }
}

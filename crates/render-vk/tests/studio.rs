//! The World Studio's Vulkan host (ST-VK), offscreen with the validation layer on (0 errors, 0 warnings): the egui painter, the 3D view's terrain with the
//! GPU culling, the see-through layer, the ghost layer, the far field and the cave x-ray. Needs a Vulkan device (Mesa lavapipe on the VM); a machine without one
//! skips with a `SKIPPED` line unless it is expected to have one (`MC_VK_REQUIRE=1`, or a lavapipe ICD file installed).

use std::sync::Arc;

use render_vk::particles::{Batch, Instance, Shape, TextureSlot, View};
use render_vk::studio::proj::CLIP_SIZE;
use render_vk::studio::xray::BRICK_BYTES;
use render_vk::studio::{
    AtlasUpload, FarParams, FarUpload, FrameWork, Look, ParticleTextures, QueueItem, SceneParams, SceneQueue, StudioGpu, StudioParticles, TexSet, UiDraw, UiFrame, UiVertex, ViewportReq, VolumeChunk, VolumeSetup, XrayParams,
    VIEW_KEY_BASE,
};
use render_vk::{Frame, PresentWant, Renderer, RendererOptions, VkError};

const W: u32 = 96;
const H: u32 = 96;

fn vulkan_required() -> bool {
    std::env::var("MC_VK_REQUIRE").is_ok_and(|v| v == "1") || ["/usr/share/vulkan/icd.d/lvp_icd.json", "/etc/vulkan/icd.d/lvp_icd.json"].iter().any(|p| std::path::Path::new(p).exists())
}

struct Rig {
    r: Renderer,
    gpu: Arc<StudioGpu>,
}

impl Rig {
    fn new() -> Option<Rig> {
        let opts = RendererOptions { validation: true, gpu_timer: false, want: PresentWant::Vsync, hdr: false };
        let mut r = match Renderer::new_offscreen(W, H, &opts) {
            Ok(r) => r,
            Err(e @ (VkError::Load(_) | VkError::NoDevice | VkError::ValidationUnavailable(_) | VkError::Unsupported(_))) => {
                assert!(!vulkan_required(), "Vulkan is required here but unusable: {e}");
                eprintln!("SKIPPED: {e}");
                return None;
            }
            Err(e) => panic!("renderer: {e}"),
        };
        let gpu = StudioGpu::new(r.device(), r.frames_in_flight()).expect("studio host");
        r.set_client(gpu.clone());
        Some(Rig { r, gpu })
    }

    fn frame(&mut self, work: FrameWork) -> Frame {
        self.gpu.submit(work);
        assert!(self.r.begin_frame().expect("begin_frame"));
        let f = self.r.read_frame().expect("read_frame");
        self.r.end_frame().expect("end_frame");
        if let Some(e) = self.gpu.take_error() {
            panic!("the host reported: {e}");
        }
        f
    }

    fn clean(&self) {
        let c = self.r.device().instance().counters();
        assert_eq!((c.errors(), c.warnings()), (0, 0), "validation: {:?}", c.messages());
    }
}

fn near(a: [u8; 4], b: [u8; 3], tol: i32) -> bool {
    (0..3).all(|i| (i32::from(a[i]) - i32::from(b[i])).abs() <= tol)
}

// ---- matrices (the studio camera's, column-major, OpenGL convention)

fn look_at(eye: [f32; 3], at: [f32; 3], up: [f32; 3]) -> [f32; 16] {
    let norm = |v: [f32; 3]| {
        let l = (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt();
        [v[0] / l, v[1] / l, v[2] / l]
    };
    let cross = |a: [f32; 3], b: [f32; 3]| [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]];
    let dot = |a: [f32; 3], b: [f32; 3]| a[0] * b[0] + a[1] * b[1] + a[2] * b[2];
    let f = norm([at[0] - eye[0], at[1] - eye[1], at[2] - eye[2]]);
    let s = norm(cross(f, up));
    let u = cross(s, f);
    [s[0], u[0], -f[0], 0.0, s[1], u[1], -f[1], 0.0, s[2], u[2], -f[2], 0.0, -dot(s, eye), -dot(u, eye), dot(f, eye), 1.0]
}

fn perspective(fovy: f32, aspect: f32, near: f32, far: f32) -> [f32; 16] {
    let t = 1.0 / (fovy / 2.0).tan();
    let mut m = [0.0; 16];
    m[0] = t / aspect;
    m[5] = t;
    m[10] = (far + near) / (near - far);
    m[11] = -1.0;
    m[14] = 2.0 * far * near / (near - far);
    m
}

fn mul(a: &[f32; 16], b: &[f32; 16]) -> [f32; 16] {
    let mut o = [0.0; 16];
    for c in 0..4 {
        for r in 0..4 {
            o[c * 4 + r] = (0..4).map(|k| a[k * 4 + r] * b[c * 4 + k]).sum();
        }
    }
    o
}

fn plain_look() -> Look {
    Look { fxaa: false, mips: false, aniso: 1.0, fog: false, sky: false, sun: false, grade: false, outline: false, ore_ghost: true }
}

/// A camera 22 blocks above the chunk (0, 0), looking at its centre.
fn params(look: Look) -> SceneParams {
    let eye = [8.0, 20.0, 20.0];
    let view = look_at(eye, [8.0, 0.0, 8.0], [0.0, 1.0, 0.0]);
    SceneParams {
        mvp: mul(&perspective(60f32.to_radians(), 1.0, 0.3, 300.0), &view),
        anchor: (0, 0),
        eye,
        ortho: false,
        near_far: (0.3, 300.0),
        fog: None,
        look,
        ore_view: false,
        dark: false,
        flat_sky: [0.5, 0.6, 0.8],
        far: None,
        xray: None,
        atmos_fog: None,
        darkness: 0.0,
        particles: None,
    }
}

const SKY: [u8; 3] = [128, 153, 204];

/// One vertex in the mesher's packing: sixteenths of a block, a tile, texture coordinates 0..16, full shade, white tint, alpha.
fn vert(x: u16, y: u16, z: u16, tile: u8, u: u8, v: u8, alpha: u8) -> [u8; 16] {
    let mut b = [0u8; 16];
    b[0..2].copy_from_slice(&x.to_le_bytes());
    b[2..4].copy_from_slice(&y.to_le_bytes());
    b[4..6].copy_from_slice(&z.to_le_bytes());
    b[6] = tile;
    b[7] = u;
    b[8] = v;
    b[9] = 255;
    b[10] = 0;
    b[11..14].copy_from_slice(&[255, 255, 255]);
    b[14] = alpha;
    b
}

/// A horizontal square of the chunk at row `y` (blocks), from `lo` to `hi` blocks, as 6 vertices.
fn quad(y: u16, lo: u16, hi: u16, tile: u8, alpha: u8) -> Vec<u8> {
    let (a, b) = (lo * 16, hi * 16);
    // two triangles: (x, z, u, v) of each corner
    let pts = [(a, a, 0, 0), (b, a, 16, 0), (b, b, 16, 16), (a, a, 0, 0), (b, b, 16, 16), (a, b, 0, 16)];
    pts.iter().flat_map(|p| vert(p.0, y * 16, p.1, tile, p.2, p.3, alpha)).collect()
}

fn atlas() -> AtlasUpload {
    // two layers of 16 x 16: 0 green, 1 red; five mip levels
    let levels: Vec<Vec<u8>> = (0..5)
        .map(|k| {
            let s = 16usize >> k;
            let mut px = Vec::new();
            for layer in 0..2 {
                for _ in 0..s * s {
                    px.extend_from_slice(if layer == 0 { &[0, 255, 0, 255] } else { &[255, 0, 0, 255] });
                }
            }
            px
        })
        .collect();
    AtlasUpload { tile: 16, layers: 2, levels: Arc::new(levels) }
}

/// The UI frame that shows the view as a full-window quad and a small solid square (egui's white texel).
fn ui_with_view(key: u64) -> UiFrame {
    let white = TexSet { id: 7, pos: None, size: [2, 2], rgba: vec![255; 16], linear: false };
    let c = [255u8; 4];
    let v = |x: f32, y: f32, u: f32, w: f32| UiVertex { pos: [x, y], uv: [u, w], color: c };
    let mut ui = UiFrame { pixels_per_point: 1.0, size_points: [W as f32, H as f32], tex_sets: vec![white], ..UiFrame::default() };
    ui.vertices = vec![v(0.0, 0.0, 0.0, 0.0), v(W as f32, 0.0, 1.0, 0.0), v(W as f32, H as f32, 1.0, 1.0), v(0.0, H as f32, 0.0, 1.0)];
    ui.indices = vec![0, 1, 2, 0, 2, 3];
    ui.draws = vec![UiDraw { clip: [0.0, 0.0, W as f32, H as f32], texture: key, index_start: 0, index_count: 6 }];
    ui
}

fn work(queue: &Arc<SceneQueue>, p: SceneParams) -> FrameWork {
    FrameWork { ui: ui_with_view(VIEW_KEY_BASE), views: vec![ViewportReq { key: VIEW_KEY_BASE, size: [W, H], queue: queue.clone(), params: p }], clear: [0.0, 0.0, 0.0, 1.0] }
}

#[test]
fn the_ui_painter_draws_a_textured_clipped_quad() {
    let Some(mut rig) = Rig::new() else { return };
    let red = [255, 0, 0, 255];
    let v = |x: f32, y: f32| UiVertex { pos: [x, y], uv: [0.5, 0.5], color: red };
    let mut ui = UiFrame { pixels_per_point: 1.0, size_points: [W as f32, H as f32], ..UiFrame::default() };
    ui.tex_sets = vec![TexSet { id: 1, pos: None, size: [2, 2], rgba: vec![255; 16], linear: true }];
    ui.vertices = vec![v(10.0, 10.0), v(80.0, 10.0), v(80.0, 80.0), v(10.0, 80.0)];
    ui.indices = vec![0, 1, 2, 0, 2, 3];
    // clipped to the left half of the quad
    ui.draws = vec![UiDraw { clip: [0.0, 0.0, 40.0, 96.0], texture: 1, index_start: 0, index_count: 6 }];
    let f = rig.frame(FrameWork { ui, views: Vec::new(), clear: [0.0, 0.0, 1.0, 1.0] });
    assert!(near(f.pixel(20, 40), [255, 0, 0], 2), "inside the clip: {:?}", f.pixel(20, 40));
    assert!(near(f.pixel(60, 40), [0, 0, 255], 2), "outside the clip shows the clear colour: {:?}", f.pixel(60, 40));
    assert!(near(f.pixel(5, 5), [0, 0, 255], 2));
    // a second frame with no texture change reuses the texture
    let mut ui2 = UiFrame { pixels_per_point: 1.0, size_points: [W as f32, H as f32], ..UiFrame::default() };
    ui2.vertices = vec![v(0.0, 0.0), v(96.0, 0.0), v(96.0, 96.0), v(0.0, 96.0)];
    ui2.indices = vec![0, 1, 2, 0, 2, 3];
    ui2.draws = vec![UiDraw { clip: [0.0, 0.0, 96.0, 96.0], texture: 1, index_start: 0, index_count: 6 }];
    let f2 = rig.frame(FrameWork { ui: ui2, views: Vec::new(), clear: [0.0, 0.0, 1.0, 1.0] });
    assert!(near(f2.pixel(90, 90), [255, 0, 0], 2));
    rig.clean();
}

#[test]
fn the_terrain_is_drawn_through_the_gpu_culling_and_the_empty_scene_shows_the_sky() {
    let Some(mut rig) = Rig::new() else { return };
    let q = SceneQueue::new();
    q.set_atlas(atlas());
    // nothing meshed yet: the sky
    let f = rig.frame(work(&q, params(plain_look())));
    assert!(near(f.pixel(48, 48), SKY, 2), "sky: {:?}", f.pixel(48, 48));
    // a green square under the camera's target, a red one far away behind it (outside the frustum: culled)
    q.push(QueueItem::Chunk { cx: 0, cz: 0, opaque: quad(0, 0, 16, 0, 255), trans: Vec::new(), y_range: (0.0, 1.0) });
    q.push(QueueItem::Chunk { cx: 40, cz: 40, opaque: quad(0, 0, 16, 1, 255), trans: Vec::new(), y_range: (0.0, 1.0) });
    let f = rig.frame(work(&q, params(plain_look())));
    assert!(near(f.pixel(48, 48), [0, 255, 0], 2), "terrain at the target: {:?}", f.pixel(48, 48));
    assert!(near(f.pixel(2, 2), SKY, 2), "sky in the corner: {:?}", f.pixel(2, 2));
    let s = q.stats();
    assert_eq!(s.resident, 2);
    assert_eq!(s.drawn, 1, "the chunk behind the camera is culled");
    // a replaced mesh frees the old range and shows the new one; Keep drops chunks outside the rectangle
    q.push(QueueItem::Chunk { cx: 0, cz: 0, opaque: quad(0, 0, 16, 1, 255), trans: Vec::new(), y_range: (0.0, 1.0) });
    q.push(QueueItem::Keep(0, 0, 3, 3));
    let f = rig.frame(work(&q, params(plain_look())));
    assert!(near(f.pixel(48, 48), [255, 0, 0], 2), "replaced: {:?}", f.pixel(48, 48));
    assert_eq!(q.stats().resident, 1);
    // an empty chunk removes its buffers
    q.push(QueueItem::Chunk { cx: 0, cz: 0, opaque: Vec::new(), trans: Vec::new(), y_range: (0.0, 0.0) });
    let f = rig.frame(work(&q, params(plain_look())));
    assert!(near(f.pixel(48, 48), SKY, 2));
    assert_eq!(q.stats().resident, 0);
    rig.clean();
}

#[test]
fn see_through_quads_blend_over_the_terrain_and_the_finishing_pass_keeps_the_colours_sane() {
    let Some(mut rig) = Rig::new() else { return };
    let q = SceneQueue::new();
    q.set_atlas(atlas());
    q.push(QueueItem::Chunk { cx: 0, cz: 0, opaque: quad(0, 0, 16, 0, 255), trans: quad(1, 0, 16, 1, 128), y_range: (0.0, 2.0) });
    let f = rig.frame(work(&q, params(plain_look())));
    // red at about half over green
    let p = f.pixel(48, 48);
    assert!(p[0] > 90 && p[0] < 170 && p[1] > 90 && p[1] < 170 && p[2] < 10, "blended: {p:?}");
    // with every finishing step on, the picture is still the same colours (a flat area is not changed by FXAA, only graded)
    let mut look = plain_look();
    look.fxaa = true;
    look.grade = true;
    look.sky = true;
    look.fog = true;
    look.sun = true;
    let mut pr = params(look);
    pr.fog = Some((200.0, 400.0));
    let f = rig.frame(work(&q, pr));
    let p = f.pixel(48, 48);
    assert!(p[0] > 60 && p[1] > 60, "graded: {p:?}");
    rig.clean();
}

#[test]
fn the_ore_view_draws_a_ghost_layer_with_the_solid_ores_on_top() {
    let Some(mut rig) = Rig::new() else { return };
    let q = SceneQueue::new();
    q.set_atlas(atlas());
    // the world as see-through faces (green) and one solid red square above part of it
    q.push(QueueItem::Chunk { cx: 0, cz: 0, opaque: quad(1, 4, 12, 1, 255), trans: quad(0, 0, 16, 0, 255), y_range: (0.0, 2.0) });
    let mut p = params(plain_look());
    p.ore_view = true;
    let f = rig.frame(work(&q, p));
    let centre = f.pixel(48, 48);
    assert!(centre[0] > 200 && centre[1] < 60, "the ore is solid red: {centre:?}");
    let off = f.pixel(48, 80);
    assert!(off[1] > off[0] && off[1] > 20, "the ghost layer shows green where there is no ore: {off:?}");
    rig.clean();
}

#[test]
fn the_far_field_fills_the_distance_around_a_hole() {
    let Some(mut rig) = Rig::new() else { return };
    let q = SceneQueue::new();
    q.set_atlas(atlas());
    let n = (CLIP_SIZE * CLIP_SIZE) as usize;
    // a flat plain at y = 0, bright blue-green, 8 blocks apart, covering x, z in 0..1016 shifted to centre on the chunk
    q.push_far(FarUpload { level: 0, spacing: 8, size: CLIP_SIZE, origin: [-512, -512], heights: vec![0.0; n], colors: vec![0xff00_ffff; n] });
    let mut p = params(plain_look());
    // a high camera over the plain, looking down at the origin; the near terrain is a hole around the chunk
    let eye = [8.0, 60.0, 70.0];
    p.eye = eye;
    p.mvp = mul(&perspective(60f32.to_radians(), 1.0, 0.3, 600.0), &look_at(eye, [8.0, 0.0, 0.0], [0.0, 1.0, 0.0]));
    p.far = Some(FarParams { fog: (1000.0, 2000.0), near: [0, 0, 16, 16] });
    let f = rig.frame(work(&q, p.clone()));
    // the plain is yellow (0xff00ffff is ABGR: R = 255, G = 255, B = 0) under the hillshade
    let px = f.pixel(48, 80);
    assert!(px[0] > 100 && px[1] > 100 && px[2] < 40, "far field: {px:?}");
    // clearing the levels removes it
    q.clear_far();
    let f = rig.frame(work(&q, p));
    assert!(near(f.pixel(48, 80), SKY, 3), "{:?}", f.pixel(48, 80));
    rig.clean();
}

#[test]
fn the_xray_shows_cave_air_through_the_terrain() {
    let Some(mut rig) = Rig::new() else { return };
    let q = SceneQueue::new();
    q.set_atlas(atlas());
    q.push(QueueItem::Chunk { cx: 0, cz: 0, opaque: quad(0, 0, 16, 0, 255), trans: Vec::new(), y_range: (0.0, 1.0) });
    q.push(QueueItem::Volume(VolumeSetup { cx0: 0, cz0: 0, n: 1, y_bricks: 1 }));
    // brick row 0 of chunk (0, 0): a solid block of cave air (class 1) in the middle and one ore (class 8) on the side
    let mut brick = vec![0u8; BRICK_BYTES];
    for y in 0..4usize {
        for z in 4..12usize {
            for x in 4..12usize {
                brick[x + z * 16 + y * 256] = 1;
            }
        }
    }
    brick[2 + 8 * 16] = 8;
    q.push(QueueItem::VolumeChunk(VolumeChunk { cx: 0, cz: 0, bricks: vec![(0, brick)] }));
    let mut p = params(plain_look());
    // looking from straight above the volume, a little to the side
    let eye = [8.0, 40.0, 14.0];
    p.eye = eye;
    p.mvp = mul(&perspective(60f32.to_radians(), 1.0, 0.3, 300.0), &look_at(eye, [8.0, 0.0, 8.0], [0.0, 1.0, 0.0]));
    let without = rig.frame(work(&q, p.clone()));
    assert!(near(without.pixel(48, 48), [0, 255, 0], 2), "plain terrain: {:?}", without.pixel(48, 48));
    p.xray = Some(XrayParams { fade: 0.0, cave: 0.6, fluid: 0.6, ore: 1.0 });
    let with = rig.frame(work(&q, p));
    // the cave haze is blue-white on top of a ghosted terrain: the green is gone from the middle of the picture
    let px = with.pixel(48, 48);
    assert!(px[2] > 60, "cave air is visible: {px:?}");
    assert!(q.stats().volume_bricks == 1);
    rig.clean();
}

#[test]
fn many_chunks_upload_across_frames_within_the_budget_and_draw() {
    let Some(mut rig) = Rig::new() else { return };
    let q = SceneQueue::new();
    q.set_atlas(atlas());
    // 400 chunks of a quad each at spread-out positions
    for cx in 0..20 {
        for cz in 0..20 {
            q.push(QueueItem::Chunk { cx, cz, opaque: quad(0, 0, 16, (cx % 2) as u8, 255), trans: Vec::new(), y_range: (0.0, 1.0) });
        }
    }
    let mut frames = 0;
    while q.pending() > 0 && frames < 20 {
        rig.frame(work(&q, params(plain_look())));
        frames += 1;
    }
    assert_eq!(q.pending(), 0);
    assert_eq!(q.stats().resident, 400);
    rig.clean();
}

#[test]
fn particles_are_drawn_over_the_terrain_in_forward_depth_and_the_night_darkens_the_picture() {
    let Some(mut rig) = Rig::new() else { return };
    let q = SceneQueue::new();
    q.set_atlas(atlas());
    q.push(QueueItem::Chunk { cx: 0, cz: 0, opaque: quad(0, 0, 16, 0, 255), trans: Vec::new(), y_range: (0.0, 1.0) });
    // the camera of `params`: (8, 20, 20) looking at (8, 0, 8)
    let (eye, target, up) = ([8.0f32, 20.0, 20.0], [8.0f32, 0.0, 8.0], [0.0f32, 1.0, 0.0]);
    let view = look_at(eye, target, up);
    let proj = perspective(60f32.to_radians(), 1.0, 0.3, 300.0);
    let norm = |v: [f32; 3]| {
        let l = (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt();
        [v[0] / l, v[1] / l, v[2] / l]
    };
    let cross = |a: [f32; 3], b: [f32; 3]| [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]];
    let f = norm([target[0] - eye[0], target[1] - eye[1], target[2] - eye[2]]);
    let (s, u) = (norm(cross(f, up)), cross(norm(cross(f, up)), f));
    // the vectors the Studio hands the pass: the screen's left, and its up
    let billboard = View { dx: -s[0], dy: u[1], dz: -s[2], forwards: u[0], sideways: u[2] };
    // a point on the line of sight between the eye and the target (k = 0.3: in front of the terrain) or beyond the target (k = -0.3: under it)
    let on_ray = |k: f32| [target[0] + (eye[0] - target[0]) * k, target[1] + (eye[1] - target[1]) * k, target[2] + (eye[2] - target[2]) * k];
    let textures = Arc::new(ParticleTextures { rev: 1, sheet: Some((2, 2, vec![255; 16])), content: None });
    let particles = |k: f32| {
        let mut batch = Batch::default();
        batch.push(TextureSlot::Sheet, Instance::new(on_ray(k), 3.0, [0.0, 1.0, 0.0, 1.0], [255, 0, 0, 255], None, Shape::Billboard));
        Some(Arc::new(StudioParticles { batch, view, proj, billboard, textures: Some(textures.clone()) }))
    };
    // in front of the terrain: a red square over the green
    let mut p = params(plain_look());
    p.particles = particles(0.3);
    let frame = rig.frame(work(&q, p));
    assert!(near(frame.pixel(48, 48), [255, 0, 0], 8), "the particle over the terrain: {:?}", frame.pixel(48, 48));
    assert!(near(frame.pixel(2, 2), SKY, 2), "outside it the sky: {:?}", frame.pixel(2, 2));
    // beyond the terrain: the terrain's depth hides it
    let mut p = params(plain_look());
    p.particles = particles(-0.3);
    let frame = rig.frame(work(&q, p));
    assert!(near(frame.pixel(48, 48), [0, 255, 0], 2), "the particle under the terrain stays hidden: {:?}", frame.pixel(48, 48));
    // no particles: exactly the terrain
    let frame = rig.frame(work(&q, params(plain_look())));
    assert!(near(frame.pixel(48, 48), [0, 255, 0], 2));
    // the night: terrain and sky take the game's dark blue, a particle gets no sky light
    let mut p = params(plain_look());
    p.darkness = 1.0;
    let frame = rig.frame(work(&q, p));
    assert!(near(frame.pixel(48, 48), [0, 56, 0], 4), "night terrain: {:?}", frame.pixel(48, 48));
    assert!(near(frame.pixel(2, 2), [26, 34, 69], 4), "night sky: {:?}", frame.pixel(2, 2));
    let mut p = params(plain_look());
    p.darkness = 1.0;
    p.particles = particles(0.3);
    let frame = rig.frame(work(&q, p));
    assert!(near(frame.pixel(48, 48), [0, 0, 0], 4), "a particle in the night is dark: {:?}", frame.pixel(48, 48));
    rig.clean();
}

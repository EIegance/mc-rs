//! The palette vertex (SOD-5, `Terrain::set_vertex_palette`) on a device: the same sections drawn with the 16-byte palette vertices come out
//! pixel for pixel as with the 28-byte ones, from many cameras, with and without the watertight placement, for palettes made on a worker, made at
//! the upload, and for a layer too big for a 16-bit palette (the raw form). Validation layer on (0 errors, 0 warnings). Needs a Vulkan device
//! (lavapipe on the VM); skipping works as in `tests/terrain.rs`.

use std::sync::{Arc, Mutex};

use render_vk::terrain::{compact_layer, CompactLayer, Fog, FogMode, PassParams, Terrain};
use render_vk::{PresentWant, Renderer, RendererOptions, VkError};

const W: u32 = 160;
const H: u32 = 120;
/// The palette encoding switch is process-wide: one test at a time.
static LOCK: Mutex<()> = Mutex::new(());

fn vulkan_required() -> bool {
    std::env::var("MC_VK_REQUIRE").is_ok_and(|v| v == "1")
        || ["/usr/share/vulkan/icd.d/lvp_icd.json", "/etc/vulkan/icd.d/lvp_icd.json"].iter().any(|p| std::path::Path::new(p).exists())
}

fn setup() -> Option<(Renderer, Arc<Terrain>)> {
    let options = RendererOptions { validation: std::env::var_os("MC_TEST_NOVAL").is_none(), gpu_timer: false, want: PresentWant::Vsync, hdr: false };
    let mut r = match Renderer::new_offscreen(W, H, &options) {
        Ok(r) => r,
        Err(e @ (VkError::Load(_) | VkError::NoDevice | VkError::ValidationUnavailable(_) | VkError::Unsupported(_))) => {
            assert!(!vulkan_required(), "Vulkan is required here but unusable: {e}");
            eprintln!("SKIPPED: {e}");
            return None;
        }
        Err(e) => panic!("renderer: {e}"),
    };
    let terrain = Arc::new(Terrain::new(r.device().clone()).expect("terrain"));
    r.set_world_pass(terrain.clone());
    // a 64 x 64 atlas of 16 x 16 tiles with a gradient inside each, so a wrong uv shows
    let mut rgba = vec![0u8; 64 * 64 * 4];
    for y in 0..64usize {
        for x in 0..64usize {
            let (tx, ty) = (x / 16, y / 16);
            let c = [(tx * 60 + (x % 16) * 3) as u8, (ty * 60 + (y % 16) * 3) as u8, ((x * 7 + y * 13) % 256) as u8, if (tx + ty) % 5 == 4 && (x + y) % 3 == 0 { 0 } else { 255 }];
            rgba[(y * 64 + x) * 4..(y * 64 + x) * 4 + 4].copy_from_slice(&c);
        }
    }
    terrain.set_atlas(64, 64, rgba);
    Some((r, terrain))
}

struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 >> 12;
        self.0 ^= self.0 << 25;
        self.0 ^= self.0 >> 27;
        self.0.wrapping_mul(0x2545_F491_4F6C_DD1D)
    }

    fn range(&mut self, lo: f32, hi: f32) -> f32 {
        lo + (hi - lo) * ((self.next() >> 40) as f32 / (1u64 << 24) as f32)
    }

    fn below(&mut self, n: u64) -> u64 {
        self.next() % n
    }
}

fn vert(p: [f32; 3], uv: [f32; 2], rgba: [u8; 4], light: (u16, u16)) -> [u32; 8] {
    [p[0].to_bits(), p[1].to_bits(), p[2].to_bits(), uv[0].to_bits(), uv[1].to_bits(), u32::from_le_bytes(rgba), 0, u32::from(light.0) | u32::from(light.1) << 16]
}

/// A section's words: `n` quads, mostly on the 1/16 lattice like a mesher's, some slanted with odd fractions (plants, fences), the sprite uv with
/// non-dyadic values, random colours and lights. `wild`: every coordinate is a fresh random float (a palette that does not fit 16 bits).
fn words(rng: &mut Rng, n: usize, wild: bool) -> Vec<u32> {
    let sprites = [[0.0, 0.0], [0.25, 0.0], [0.5, 0.25], [0.125_019_53, 0.093_769_53], [0.75, 0.75]];
    let mut out = Vec::new();
    for _ in 0..n {
        let s = sprites[rng.below(sprites.len() as u64) as usize];
        let rgba = [rng.below(256) as u8, rng.below(256) as u8, rng.below(256) as u8, 255 - rng.below(40) as u8];
        let light = ((rng.below(15) * 16) as u16, (rng.below(15) * 16) as u16);
        let grid = |rng: &mut Rng| if wild { rng.range(0.0, 16.0) } else { rng.below(17) as f32 };
        let frac = |rng: &mut Rng| if wild { rng.range(0.0, 16.0) } else { rng.below(256) as f32 / 16.0 };
        let (x0, y0, z0) = (grid(rng), grid(rng), grid(rng));
        let (w, h) = (frac(rng) / 4.0 + 0.0625, frac(rng) / 4.0 + 0.0625);
        let slant = !wild && rng.below(5) == 0;
        let nine = |v: f32| if slant { v + 1.0 / 9.0 } else { v };
        let corners: [[f32; 3]; 4] = match rng.below(3) {
            0 => [[x0, y0, z0], [x0 + w, y0, z0], [x0 + w, y0 + h, nine(z0)], [x0, y0 + h, nine(z0)]],
            1 => [[x0, y0, z0], [x0, y0, z0 + w], [x0, y0 + h, z0 + w], [x0, y0 + h, nine(z0)]],
            _ => [[x0, y0, z0], [x0 + w, y0, z0], [x0 + w, nine(y0), z0 + h], [x0, nine(y0), z0 + h]],
        };
        let tile = [s[0], s[1]];
        let uvs = [[tile[0], tile[1]], [tile[0] + 0.25, tile[1]], [tile[0] + 0.25, tile[1] + 0.25], [tile[0], tile[1] + 0.25]];
        for (c, uv) in corners.iter().zip(uvs) {
            let uv = if wild { [rng.range(0.0, 1.0), rng.range(0.0, 1.0)] } else { uv };
            out.extend_from_slice(&vert(*c, uv, rgba, light));
        }
    }
    out
}

fn layer(index: usize, w: &[u32]) -> Option<Arc<CompactLayer>> {
    Some(Arc::new(compact_layer(index, w, (w.len() / 8) as i32, 7, true, true, true)))
}

/// Section keys of the scene: neighbours, another region, other heights.
const KEYS: [(i32, i32, i32); 7] = [(0, 0, 0), (1, 0, 0), (0, 1, 0), (-1, 0, 1), (9, 0, 0), (0, 0, -1), (2, 2, 2)];

fn rotation(yaw: f32, pitch: f32) -> [f32; 16] {
    let (sy, cy) = yaw.sin_cos();
    let (sp, cp) = pitch.sin_cos();
    let rx = [[1.0, 0.0, 0.0], [0.0, cp, -sp], [0.0, sp, cp]];
    let ry = [[cy, 0.0, sy], [0.0, 1.0, 0.0], [-sy, 0.0, cy]];
    let mut out = [0f32; 16];
    for r in 0..3 {
        for c in 0..3 {
            out[c * 4 + r] = (0..3).map(|k| rx[r][k] * ry[k][c]).sum();
        }
    }
    out[15] = 1.0;
    out
}

fn perspective(fov_deg: f32, aspect: f32, n: f32, f: f32) -> [f32; 16] {
    let t = 1.0 / (fov_deg.to_radians() / 2.0).tan();
    let mut m = [0f32; 16];
    m[0] = t / aspect;
    m[5] = t;
    m[10] = (f + n) / (n - f);
    m[11] = -1.0;
    m[14] = 2.0 * f * n / (n - f);
    m
}

fn params(layer: usize, depth_only: bool, cam: (f64, f64, f64), mv: [f32; 16], light: [u32; 256]) -> PassParams {
    PassParams {
        layer,
        depth_only,
        cam,
        proj: perspective(80.0, W as f32 / H as f32, 0.05, 300.0),
        model_view: mv,
        fog: Fog { mode: FogMode::Linear, start: 40.0, end: 120.0, density: 0.0, color: [0.6, 0.7, 0.9], radial: false },
        alpha_ref: 0.1,
        lightmap: light,
    }
}

/// The scene's layers, built now (with whichever encoding is on).
/// A section's two layers.
type Layers = (Option<Arc<CompactLayer>>, Option<Arc<CompactLayer>>);

fn scene(wild_section: Option<usize>) -> Vec<Layers> {
    let mut rng = Rng(0x5EED_0005);
    KEYS.iter()
        .enumerate()
        .map(|(i, _)| {
            let wild = wild_section == Some(i);
            let n = if wild { 20_000 } else { 300 + rng.below(300) as usize };
            let a = words(&mut rng, n, wild);
            let b = words(&mut rng, 40, false);
            (layer(0, &a), layer(1, &b))
        })
        .collect()
}

/// Uploads the scene and draws it from `views` cameras; returns the frames' bytes.
fn render(r: &mut Renderer, t: &Terrain, layers: &[Layers], views: usize) -> Vec<Vec<u8>> {
    let mut handles = Vec::new();
    for (k, (a, b)) in KEYS.iter().zip(layers) {
        handles.push(t.upload_section(*k, 0, [a.clone(), b.clone()]));
    }
    let mut light = [0xFFFF_FFFFu32; 256];
    for (i, l) in light.iter_mut().enumerate() {
        let v = (60 + i as u32 % 16 * 12).min(255);
        *l = 0xFF00_0000 | v << 16 | (v / 2 + 100).min(255) << 8 | (255 - v / 2);
    }
    let opaque: Vec<u32> = handles.iter().map(|h| h[0]).collect();
    let water: Vec<u32> = handles.iter().map(|h| h[1]).collect();
    let mut rng = Rng(0xCAFE_F00D);
    let mut frames = Vec::new();
    for _ in 0..views {
        let cam = (rng.range(-8.0, 30.0) as f64, rng.range(-8.0, 30.0) as f64, rng.range(-12.0, 30.0) as f64);
        let mv = rotation(rng.range(0.0, std::f32::consts::TAU), rng.range(-1.2, 1.2));
        r.clear_color().set([0.0, 0.0, 0.0, 1.0]);
        assert!(r.begin_frame().expect("begin_frame"));
        t.queue_pass(params(0, false, cam, mv, light), &opaque);
        t.queue_pass(params(1, true, cam, mv, light), &water);
        t.queue_pass(params(1, false, cam, mv, light), &water);
        let f = r.read_frame().expect("read_frame");
        r.end_frame().expect("end_frame");
        frames.push(f.rgba);
    }
    for (k, h) in KEYS.iter().zip(&handles) {
        t.remove_section(*k, *h);
    }
    frames
}

fn finish(r: Renderer, t: Arc<Terrain>, tag: &str) {
    let counters = r.device().instance().counters();
    drop(r);
    drop(t);
    assert_eq!((counters.errors(), counters.warnings()), (0, 0), "{tag}: {:?}", counters.messages());
}

fn differing(a: &[Vec<u8>], b: &[Vec<u8>]) -> usize {
    a.iter().zip(b).filter(|(x, y)| x != y).count()
}

#[test]
fn the_palette_vertex_draws_the_same_pixels_as_the_28_byte_vertex() {
    let _g = LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let Some((mut r, t)) = setup() else { return };
    let views = 24;
    for watertight in [false, true] {
        t.set_watertight(watertight);
        // the 28-byte vertices
        t.set_vertex_palette(false);
        let wide_layers = scene(Some(3));
        let wide = render(&mut r, &t, &wide_layers, views);
        assert!(wide.iter().any(|f| f.iter().any(|&b| b != 0)), "the scene draws something");
        let s = t.stats();
        assert_eq!((s.vertex_stride, s.palette_bytes), (28, 0));
        // palettes made by the "worker" (compact_layer with the encoding on)
        t.set_vertex_palette(true);
        let pal_layers = scene(Some(3));
        assert!(pal_layers.iter().all(|(a, _)| a.as_ref().is_some_and(|a| a.palette.is_some())), "the worker made palette forms");
        assert!(pal_layers[3].0.as_ref().and_then(|a| a.palette.as_ref()).is_some_and(|p| p.raw), "section 3 holds more than 65536 distinct values");
        assert!(pal_layers[0].0.as_ref().and_then(|a| a.palette.as_ref()).is_some_and(|p| !p.raw && p.values.len() < 3000));
        let pal = render(&mut r, &t, &pal_layers, views);
        assert_eq!(differing(&wide, &pal), 0, "watertight {watertight}: frames differ with worker-made palettes");
        // back to the 28-byte vertices after a palette run (each form has its own pipeline and arenas)
        t.set_vertex_palette(false);
        let wide_again = render(&mut r, &t, &wide_layers, views);
        assert_eq!(differing(&wide, &wide_again), 0, "watertight {watertight}: the 28-byte vertex draws differently after a palette run");
        // palettes made at the upload (the layers were prepared in the 28-byte mode)
        t.set_vertex_palette(true);
        let late = render(&mut r, &t, &wide_layers, views);
        assert_eq!(differing(&wide, &late), 0, "watertight {watertight}: frames differ with palettes made at the upload");
        t.set_vertex_palette(false);
    }
    finish(r, t, "palette");
}


#[test]
fn the_palette_vertex_is_smaller_and_changing_it_drops_the_sections() {
    let _g = LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let Some((mut r, t)) = setup() else { return };
    t.set_vertex_palette(false);
    let layers = scene(None);
    let mut handles = Vec::new();
    for (k, (a, b)) in KEYS.iter().zip(&layers) {
        handles.push(t.upload_section(*k, 0, [a.clone(), b.clone()]));
    }
    // (one frame so the uploads are done)
    r.clear_color().set([0.0, 0.0, 0.0, 1.0]);
    assert!(r.begin_frame().expect("begin_frame"));
    t.queue_pass(params(0, false, (8.0, 8.0, 30.0), rotation(0.0, 0.0), [0xFFFF_FFFF; 256]), &handles.iter().map(|h| h[0]).collect::<Vec<_>>());
    r.end_frame().expect("end_frame");
    let wide = t.stats();
    assert_eq!((wide.sections, wide.vertex_stride, wide.palette_bytes), (KEYS.len(), 28, 0));
    assert_eq!(wide.vertex_bytes, wide.live_vertices * 28);
    // the switch drops every section; the old handles draw nothing
    t.set_vertex_palette(true);
    assert!(t.vertex_palette());
    assert_eq!(t.stats().sections, 0);
    let layers = scene(None);
    for (k, (a, b)) in KEYS.iter().zip(&layers) {
        t.upload_section(*k, 0, [a.clone(), b.clone()]);
    }
    let pal = t.stats();
    assert_eq!((pal.sections, pal.vertex_stride), (KEYS.len(), 16));
    assert_eq!(pal.live_vertices, wide.live_vertices);
    assert_eq!(pal.vertex_bytes, pal.live_vertices * 16);
    assert!(pal.palette_bytes > 0 && pal.palette_bytes < pal.vertex_bytes / 4, "the palettes are small: {} bytes for {} of vertices", pal.palette_bytes, pal.vertex_bytes);
    assert!(pal.vertex_bytes_per_section() < wide.vertex_bytes_per_section() * 0.7, "{} against {}", pal.vertex_bytes_per_section(), wide.vertex_bytes_per_section());
    t.set_vertex_palette(false);
    finish(r, t, "palette stats");
}

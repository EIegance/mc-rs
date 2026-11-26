//! GPUCOST2: the lean terrain shader module (no fade-in, seam ramp, glow or mip levels: four varyings fewer) draws the very same pixels as the full one, offscreen,
//! validation layer on. Needs a Vulkan device; skipping works as in `tests/terrain.rs`.

use std::sync::Arc;

use render_vk::terrain::{compact, Fog, FogMode, PassParams, Terrain};
use render_vk::{PresentWant, Renderer, RendererOptions, VkError};

const W: u32 = 160;
const H: u32 = 120;
const ATLAS: u32 = 32;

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
    // a busy atlas: every texel its own colour, a third of them cut out (alpha 0)
    let mut seed = 0x2545_f491u32;
    let rgba: Vec<u8> = (0..ATLAS * ATLAS)
        .flat_map(|_| {
            seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            let b = seed.to_le_bytes();
            [b[3], b[2], b[1], if b[0].is_multiple_of(3) { 0 } else { 255 }]
        })
        .collect();
    terrain.set_atlas(ATLAS, ATLAS, rgba);
    Some((r, terrain))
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

const IDENTITY: [f32; 16] = [1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0];

/// A lightmap with a different colour in every texel.
fn lightmap() -> [u32; 256] {
    let mut l = [0u32; 256];
    for (i, v) in l.iter_mut().enumerate() {
        let i = i as u32;
        *v = 0xFF00_0000 | ((255 - i) << 16) | ((i * 7 % 256) << 8) | (64 + i % 190);
    }
    l
}

fn params(fog: FogMode, layer: usize) -> PassParams {
    let fog = Fog { mode: fog, start: 4.0, end: 40.0, density: 0.04, color: [0.6, 0.7, 0.9], radial: fog == FogMode::Exp2 };
    PassParams { layer, depth_only: false, cam: (8.0, 8.0, 30.0), proj: perspective(70.0, W as f32 / H as f32, 0.05, 256.0), model_view: IDENTITY, fog, alpha_ref: 0.1, lightmap: lightmap() }
}

/// Two quads at different depths over the atlas' whole area, each corner with its own colour, uv and light.
fn quads() -> Vec<u32> {
    let mut out = Vec::new();
    for (z, x0) in [(8.0f32, 2.0f32), (14.0, 6.0)] {
        let corner = |x: f32, y: f32, u: f32, v: f32, rgb: [u8; 3], bl: u32, sl: u32| [x.to_bits(), y.to_bits(), z.to_bits(), u.to_bits(), v.to_bits(), u32::from_le_bytes([rgb[0], rgb[1], rgb[2], 255]), bl, sl];
        out.extend(corner(x0, 2.0, 0.02, 0.02, [255, 255, 255], 0, 240));
        out.extend(corner(x0 + 9.0, 2.0, 0.98, 0.02, [200, 255, 120], 112, 16));
        out.extend(corner(x0 + 9.0, 11.0, 0.98, 0.98, [255, 160, 255], 240, 96));
        out.extend(corner(x0, 11.0, 0.02, 0.98, [90, 140, 255], 48, 192));
    }
    out
}

fn frame(r: &mut Renderer, t: &Terrain, handles: &[u32], p: PassParams) -> render_vk::Frame {
    r.clear_color().set([0.1, 0.2, 0.3, 1.0]);
    assert!(r.begin_frame().expect("begin_frame"));
    t.queue_pass(p, handles);
    let f = r.read_frame().expect("read_frame");
    r.end_frame().expect("end_frame");
    f
}

#[test]
fn the_lean_module_draws_the_same_pixels_as_the_full_one_in_every_fog_mode() {
    let Some((mut r, t)) = setup() else { return };
    let words = quads();
    let n = words.len() / 8;
    let a = t.upload_section((0, 0, 0), 0, [Some(Arc::new(compact(&words, n as i32, 7, true, true, true))), None]);
    for fog in [FogMode::Off, FogMode::Linear, FogMode::Exp, FogMode::Exp2] {
        t.set_lean(false);
        assert!(!t.lean_in_use());
        let full = frame(&mut r, &t, &[a[0]], params(fog, 0));
        t.set_lean(true);
        assert!(t.lean_in_use(), "the default look takes the lean module");
        let lean = frame(&mut r, &t, &[a[0]], params(fog, 0));
        assert!(full.rgba.chunks(4).any(|p| p != &full.rgba[0..4]), "{fog:?}: the frame is not blank");
        assert_eq!(lean.rgba, full.rgba, "{fog:?}: lean and full frames are byte for byte the same");
    }
    let counters = r.device().instance().counters();
    drop(r);
    drop(t);
    assert_eq!((counters.errors(), counters.warnings()), (0, 0), "{:?}", counters.messages());
}

#[test]
fn the_lean_module_steps_aside_for_the_features_that_need_the_full_one() {
    let Some((r, t)) = setup() else { return };
    assert!(t.lean_in_use());
    t.set_glow(50);
    assert!(!t.lean_in_use(), "glow");
    t.set_glow(0);
    assert!(t.lean_in_use());
    t.set_fade(0.5);
    assert!(!t.lean_in_use(), "fade-in");
    t.set_fade(0.0);
    t.set_seam_rect(Some([0.0, 0.0, 100.0, 100.0]));
    assert!(!t.lean_in_use(), "LOD seam");
    t.set_seam_rect(None);
    assert!(t.lean_in_use());
    drop(r);
    drop(t);
}

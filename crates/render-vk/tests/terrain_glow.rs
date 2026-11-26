//! SHINE: the emissive glow on the native terrain, offscreen, validation layer on. A texel of the atlas' emissive mask stays bright whatever the lightmap says,
//! in proportion to the glow; with the glow off (the default) the frame is byte for byte what it was without a mask, and a texel the mask does not name is lit
//! by the lightmap as before. Needs a Vulkan device; skipping works as in `tests/terrain.rs`.

use std::sync::Arc;

use render_vk::terrain::{compact, Fog, FogMode, PassParams, Terrain};
use render_vk::{PresentWant, Renderer, RendererOptions, VkError};

const W: u32 = 128;
const H: u32 = 96;
/// The atlas is 32 x 32: the quad below samples the texel (8, 8) (u = v = 8.5 / 32) everywhere.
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
    // a red atlas
    let rgba: Vec<u8> = (0..ATLAS * ATLAS).flat_map(|_| [255u8, 0, 0, 255]).collect();
    terrain.set_atlas(ATLAS, ATLAS, rgba);
    Some((r, terrain))
}

/// The mask of the atlas with the weight `w` at the texel (`x`, `y`) and 0 elsewhere, and its chain of box-filtered levels down to 2 x 2.
fn mask_with(x: u32, y: u32, w: u8) -> Vec<Vec<u8>> {
    let mut base = vec![0u8; (ATLAS * ATLAS) as usize];
    base[(y * ATLAS + x) as usize] = w;
    let mut levels = vec![base];
    let mut n = ATLAS;
    while n > 2 {
        let prev = levels.last().unwrap();
        let m = n / 2;
        let mut next = vec![0u8; (m * m) as usize];
        for j in 0..m {
            for i in 0..m {
                let at = |dx: u32, dy: u32| u32::from(prev[((j * 2 + dy) * n + i * 2 + dx) as usize]);
                next[(j * m + i) as usize] = ((at(0, 0) + at(1, 0) + at(0, 1) + at(1, 1) + 2) / 4) as u8;
            }
        }
        levels.push(next);
        n = m;
    }
    levels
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
const NO_FOG: Fog = Fog { mode: FogMode::Off, start: 0.0, end: 0.0, density: 0.0, color: [0.0; 3], radial: false };

/// A lightmap whose red grows with the block light column: 17 * column; the darkest texels (column 0) are black.
fn ramp() -> [u32; 256] {
    let mut l = [0u32; 256];
    for row in 0..16 {
        for col in 0..16 {
            let g = (col * 17) as u32;
            l[row * 16 + col] = 0xFF00_0000 | g << 16 | g << 8 | g;
        }
    }
    l
}

fn params() -> PassParams {
    PassParams { layer: 0, depth_only: false, cam: (8.0, 8.0, 30.0), proj: perspective(70.0, W as f32 / H as f32, 0.05, 256.0), model_view: IDENTITY, fog: NO_FOG, alpha_ref: 0.1, lightmap: ramp() }
}

/// A quad in the plane z = 8 facing +z, x and y from 4 to 12, white, block light `light` (0..240), sky light 0, every vertex at the middle of the atlas' texel (8, 8) (u = v = 8.5 / 32).
fn quad(light: u32) -> Vec<u32> {
    let v = |x: f32, y: f32| [x.to_bits(), y.to_bits(), 8.0f32.to_bits(), 0.265625f32.to_bits(), 0.265625f32.to_bits(), u32::from_le_bytes([255; 4]), light, 0];
    [[4.0f32, 4.0], [12.0, 4.0], [12.0, 12.0], [4.0, 12.0]].iter().flat_map(|c| v(c[0], c[1])).collect()
}

fn layer(words: Vec<u32>) -> Option<Arc<render_vk::terrain::CompactLayer>> {
    let n = words.len() / 8;
    Some(Arc::new(compact(&words, n as i32, 7, true, true, true)))
}

fn frame(r: &mut Renderer, t: &Terrain, handles: &[u32]) -> render_vk::Frame {
    r.clear_color().set([0.0, 0.0, 0.0, 1.0]);
    assert!(r.begin_frame().expect("begin_frame"));
    t.queue_pass(params(), handles);
    let f = r.read_frame().expect("read_frame");
    r.end_frame().expect("end_frame");
    f
}

fn finish(r: Renderer, t: Arc<Terrain>, tag: &str) {
    let counters = r.device().instance().counters();
    drop(r);
    drop(t);
    assert_eq!((counters.errors(), counters.warnings()), (0, 0), "{tag}: {:?}", counters.messages());
}

#[test]
fn a_masked_texel_stays_bright_in_the_dark_in_proportion_to_the_glow() {
    let Some((mut r, t)) = setup() else { return };
    let a = t.upload_section((0, 0, 0), 0, [layer(quad(0)), None]);
    // no mask yet and no glow: the block light 0 column of the ramp is black
    let plain = frame(&mut r, &t, &[a[0]]);
    assert_eq!(plain.pixel(W / 2, H / 2)[0], 0, "dark without Shine");
    // the mask names the texel, the glow is still off: the very same frame, byte for byte
    t.set_emissive_mask(ATLAS, ATLAS, mask_with(8, 8, 255));
    let masked_off = frame(&mut r, &t, &[a[0]]);
    assert_eq!(masked_off.rgba, plain.rgba, "a mask with the glow off changes nothing");
    // the glow on: the texel is as bright as the atlas colour says (red 255), the clear colour around it is untouched
    t.set_glow(100);
    let lit = frame(&mut r, &t, &[a[0]]);
    assert_eq!(lit.pixel(W / 2, H / 2)[0], 255, "the masked texel is fully lit");
    assert_eq!(lit.pixel(2, 2), plain.pixel(2, 2), "outside the quad: the clear colour");
    // half the glow: half way between the lightmap's 0 and the texel's 255
    t.set_glow(50);
    let half = frame(&mut r, &t, &[a[0]]);
    let got = i32::from(half.pixel(W / 2, H / 2)[0]);
    assert!((got - 128).abs() <= 2, "50% glow is {got}");
    // the glow back off: the plain frame again
    t.set_glow(0);
    let off = frame(&mut r, &t, &[a[0]]);
    assert_eq!(off.rgba, plain.rgba);
    finish(r, t, "glow");
}

#[test]
fn a_texel_the_mask_does_not_name_is_lit_by_the_lightmap_as_before() {
    let Some((mut r, t)) = setup() else { return };
    // the mask names another texel; the quad's own is 0
    t.set_emissive_mask(ATLAS, ATLAS, mask_with(20, 20, 255));
    t.set_glow(100);
    let a = t.upload_section((0, 0, 0), 0, [layer(quad(0)), None]);
    let dark = frame(&mut r, &t, &[a[0]]);
    assert_eq!(dark.pixel(W / 2, H / 2)[0], 0, "not in the mask: dark");
    // the mask now names the quad's texel: it glows
    t.set_emissive_mask(ATLAS, ATLAS, mask_with(8, 8, 255));
    let lit = frame(&mut r, &t, &[a[0]]);
    assert_eq!(lit.pixel(W / 2, H / 2)[0], 255);
    finish(r, t, "unnamed");
}

#[test]
fn a_new_mask_of_another_size_replaces_the_old_one() {
    let Some((mut r, t)) = setup() else { return };
    t.set_glow(100);
    let a = t.upload_section((0, 0, 0), 0, [layer(quad(0)), None]);
    t.set_emissive_mask(ATLAS, ATLAS, mask_with(8, 8, 255));
    assert_eq!(frame(&mut r, &t, &[a[0]]).pixel(W / 2, H / 2)[0], 255);
    // a 1 x 1 empty mask (the client's answer to an atlas where nothing glows) switches the glow off for good
    t.set_emissive_mask(1, 1, vec![vec![0u8]]);
    assert_eq!(frame(&mut r, &t, &[a[0]]).pixel(W / 2, H / 2)[0], 0);
    t.set_emissive_mask(ATLAS, ATLAS, mask_with(8, 8, 255));
    assert_eq!(frame(&mut r, &t, &[a[0]]).pixel(W / 2, H / 2)[0], 255);
    finish(r, t, "replace");
}

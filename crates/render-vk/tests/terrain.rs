//! The native terrain on a device (VK9), offscreen, validation layer on (0 errors, 0 warnings, leaks at destruction included): sections
//! uploaded through the compact vertices come out of the section table, the arenas and the shader as the right pixels. Needs a Vulkan
//! device: on the GCP VM that is Mesa lavapipe. Skipping works as in `tests/frame.rs`.

use std::sync::Arc;

use render_vk::terrain::{compact, Fog, FogMode, PassParams, Terrain};
use render_vk::{PresentWant, Renderer, RendererOptions, VkError};

const W: u32 = 128;
const H: u32 = 96;
const WHITE: u32 = 0xFFFF_FFFF;

fn vulkan_required() -> bool {
    std::env::var("MC_VK_REQUIRE").is_ok_and(|v| v == "1")
        || ["/usr/share/vulkan/icd.d/lvp_icd.json", "/etc/vulkan/icd.d/lvp_icd.json"].iter().any(|p| std::path::Path::new(p).exists())
}

/// The renderer (validation on) with the terrain installed, or None on a machine without Vulkan.
fn setup() -> Option<(Renderer, Arc<Terrain>)> {
    let options = RendererOptions { validation: true, gpu_timer: false, want: PresentWant::Vsync };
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
    // the atlas: 32 x 32, four 16 x 16 quadrants: red, green (top row), blue, transparent (bottom row)
    let mut rgba = vec![0u8; 32 * 32 * 4];
    for y in 0..32usize {
        for x in 0..32usize {
            let c: [u8; 4] = match (x / 16, y / 16) {
                (0, 0) => [255, 0, 0, 255],
                (1, 0) => [0, 255, 0, 255],
                (0, 1) => [0, 0, 255, 255],
                _ => [0, 0, 0, 0],
            };
            rgba[(y * 32 + x) * 4..(y * 32 + x) * 4 + 4].copy_from_slice(&c);
        }
    }
    terrain.set_atlas(32, 32, rgba);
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
const NO_FOG: Fog = Fog { mode: FogMode::Off, start: 0.0, end: 0.0, density: 0.0, color: [0.0; 3], radial: false };

fn params(layer: usize, cam: (f64, f64, f64), fog: Fog, lightmap: [u32; 256]) -> PassParams {
    PassParams {
        layer,
        depth_only: false,
        cam,
        proj: perspective(70.0, W as f32 / H as f32, 0.05, 256.0),
        model_view: IDENTITY,
        fog,
        alpha_ref: 0.1,
        lightmap,
    }
}

/// A vanilla-layout vertex: position, uv, rgba, lightmap coordinate (block, sky).
fn vert(p: [f32; 3], uv: [f32; 2], rgba: [u8; 4], light: (u16, u16)) -> [u32; 8] {
    [p[0].to_bits(), p[1].to_bits(), p[2].to_bits(), uv[0].to_bits(), uv[1].to_bits(), u32::from_le_bytes(rgba), 0, u32::from(light.0) | u32::from(light.1) << 16]
}

/// A quad in the plane z = `z`, x and y from `lo` to `hi`, counter-clockwise seen from +z (facing the camera at larger z).
fn front_quad(lo: f32, hi: f32, z: f32, uv: [f32; 2], rgba: [u8; 4]) -> Vec<u32> {
    [[lo, lo], [hi, lo], [hi, hi], [lo, hi]].iter().flat_map(|c| vert([c[0], c[1], z], uv, rgba, (0, 0))).collect()
}

/// A quad in the plane z = `z` with its own x and y ranges, facing +z.
fn rect_quad(x: (f32, f32), y: (f32, f32), z: f32, uv: [f32; 2], rgba: [u8; 4]) -> Vec<u32> {
    [[x.0, y.0], [x.1, y.0], [x.1, y.1], [x.0, y.1]].iter().flat_map(|c| vert([c[0], c[1], z], uv, rgba, (0, 0))).collect()
}

fn back_quad(lo: f32, hi: f32, z: f32, uv: [f32; 2], rgba: [u8; 4]) -> Vec<u32> {
    [[lo, lo], [lo, hi], [hi, hi], [hi, lo]].iter().flat_map(|c| vert([c[0], c[1], z], uv, rgba, (0, 0))).collect()
}

fn layer(words: Vec<u32>) -> Option<Arc<render_vk::terrain::CompactLayer>> {
    let n = words.len() / 8;
    Some(Arc::new(compact(&words, n as i32, 7, true, true, true)))
}

const RED_UV: [f32; 2] = [0.25, 0.25];
const GREEN_UV: [f32; 2] = [0.75, 0.25];
const BLUE_UV: [f32; 2] = [0.25, 0.75];
const CLEAR_UV: [f32; 2] = [0.75, 0.75];

fn near(a: [u8; 4], b: [u8; 3], tol: i32) -> bool {
    (0..3).all(|i| (i32::from(a[i]) - i32::from(b[i])).abs() <= tol)
}

/// Draws one frame with the given passes (layer, params, handles) and reads it back.
fn frame(r: &mut Renderer, terrain: &Terrain, passes: Vec<(PassParams, Vec<u32>)>) -> render_vk::Frame {
    r.clear_color().set([0.0, 0.0, 0.0, 1.0]);
    assert!(r.begin_frame().expect("begin_frame"));
    for (p, h) in passes {
        terrain.queue_pass(p, &h);
    }
    let f = r.read_frame().expect("read_frame");
    r.end_frame().expect("end_frame");
    f
}

const CAM: (f64, f64, f64) = (8.0, 8.0, 30.0);

fn finish(r: Renderer, t: Arc<Terrain>, tag: &str) {
    let counters = r.device().instance().counters();
    // (the terrain holds the device: both go before the leak report of the instance's destruction)
    drop(r);
    drop(t);
    assert_eq!((counters.errors(), counters.warnings()), (0, 0), "{tag}: {:?}", counters.messages());
}

#[test]
fn a_quad_comes_out_in_the_middle_of_the_frame_with_the_atlas_colour() {
    let Some((mut r, t)) = setup() else { return };
    let h = t.upload_section((0, 0, 0), 0, [layer(front_quad(4.0, 12.0, 8.0, RED_UV, [255; 4])), None]);
    assert!(h[0] != 0 && h[1] == 0, "{h:?}");
    let f = frame(&mut r, &t, vec![(params(0, CAM, NO_FOG, [WHITE; 256]), vec![h[0]])]);
    assert!(near(f.pixel(W / 2, H / 2), [255, 0, 0], 2), "{:?}", f.pixel(W / 2, H / 2));
    // the corners are the clear colour
    assert!(near(f.pixel(1, 1), [0, 0, 0], 0) && near(f.pixel(W - 2, H - 2), [0, 0, 0], 0));
    // the quad is 8 blocks across at distance 22: about 8 / (2 * 22 * tan 35) * H pixels tall on a 96-pixel frame, square in the world
    let count = (0..H).flat_map(|y| (0..W).map(move |x| (x, y))).filter(|&(x, y)| near(f.pixel(x, y), [255, 0, 0], 2)).count();
    let expect_h = 8.0 / (2.0 * 22.0 * (35f32).to_radians().tan()) * H as f32;
    let expect = (expect_h * expect_h) as usize;
    assert!(count.abs_diff(expect) < expect / 12, "{count} pixels, about {expect} expected");
    let stats = t.stats();
    assert_eq!((stats.sections, stats.regions, stats.draws, stats.passes), (1, 1, 1, 1));
    finish(r, t, "quad");
}

#[test]
fn the_section_origin_comes_from_the_table_not_the_vertices() {
    let Some((mut r, t)) = setup() else { return };
    // the same quad in the sections at x = 0 and x = 1 (origin 0 and 16), the second green
    let a = t.upload_section((0, 0, 0), 0, [layer(rect_quad((2.0, 6.0), (6.0, 10.0), 8.0, RED_UV, [255; 4])), None]);
    let b = t.upload_section((1, 0, 0), 0, [layer(rect_quad((2.0, 6.0), (6.0, 10.0), 8.0, GREEN_UV, [255; 4])), None]);
    let f = frame(&mut r, &t, vec![(params(0, (16.0, 8.0, 30.0), NO_FOG, [WHITE; 256]), vec![a[0], b[0]])]);
    // the camera is at x = 16: section 0's quad (x 2..6) is left of the middle, section 1's (x 18..22) right of it
    assert!(near(f.pixel(27, H / 2), [255, 0, 0], 2), "{:?}", f.pixel(27, H / 2));
    assert!(near(f.pixel(77, H / 2), [0, 255, 0], 2), "{:?}", f.pixel(77, H / 2));
    assert!(near(f.pixel(W / 2, H / 2), [0, 0, 0], 0), "nothing between them");
    finish(r, t, "origin");
}

#[test]
fn a_negative_section_origin_and_a_far_camera_stay_exact() {
    let Some((mut r, t)) = setup() else { return };
    let h = t.upload_section((-100_000, 3, 77_777), 0, [layer(front_quad(4.0, 12.0, 8.0, BLUE_UV, [255; 4])), None]);
    // the camera next to it: the quad at x -1_600_000 + 4 .. 12, y 48 + 4 .. 12, z 1_244_432 + 8
    let cam = (-1_600_000.0 + 8.0, 48.0 + 8.0, 1_244_432.0 + 30.0);
    let f = frame(&mut r, &t, vec![(params(0, cam, NO_FOG, [WHITE; 256]), vec![h[0]])]);
    assert!(near(f.pixel(W / 2, H / 2), [0, 0, 255], 2), "{:?}", f.pixel(W / 2, H / 2));
    finish(r, t, "far");
}

#[test]
fn faces_are_culled_by_winding_in_the_opaque_pass_and_not_in_the_translucent_one() {
    let Some((mut r, t)) = setup() else { return };
    let back = layer(back_quad(4.0, 12.0, 8.0, RED_UV, [255; 4]));
    let h = t.upload_section((0, 0, 0), 0, [back.clone(), back]);
    let f = frame(&mut r, &t, vec![(params(0, CAM, NO_FOG, [WHITE; 256]), vec![h[0]])]);
    assert!(near(f.pixel(W / 2, H / 2), [0, 0, 0], 0), "the back face is culled: {:?}", f.pixel(W / 2, H / 2));
    let f = frame(&mut r, &t, vec![(params(1, CAM, NO_FOG, [WHITE; 256]), vec![h[1]])]);
    assert!(near(f.pixel(W / 2, H / 2), [255, 0, 0], 2), "the translucent pass draws both sides: {:?}", f.pixel(W / 2, H / 2));
    finish(r, t, "cull");
}

#[test]
fn depth_decides_not_the_draw_order_and_equal_depth_goes_to_the_later_draw() {
    let Some((mut r, t)) = setup() else { return };
    // same section: both quads in one layer, drawn in the given order; the nearer wins either way
    for (a, b) in [((8.0, RED_UV), (10.0, GREEN_UV)), ((10.0, GREEN_UV), (8.0, RED_UV))] {
        let words: Vec<u32> = [front_quad(4.0, 12.0, a.0, a.1, [255; 4]), front_quad(4.0, 12.0, b.0, b.1, [255; 4])].concat();
        let h = t.upload_section((5, 0, 5), 0, [layer(words), None]);
        let cam = (5.0 * 16.0 + 8.0, 8.0, 5.0 * 16.0 + 30.0);
        let f = frame(&mut r, &t, vec![(params(0, cam, NO_FOG, [WHITE; 256]), vec![h[0]])]);
        assert!(near(f.pixel(W / 2, H / 2), [0, 255, 0], 2), "the nearer (green) wins: {:?}", f.pixel(W / 2, H / 2));
    }
    // two quads at exactly the same depth: `LEQUAL` lets the later one win
    for (first, second, want) in [(RED_UV, GREEN_UV, [0, 255, 0]), (GREEN_UV, RED_UV, [255, 0, 0])] {
        let words: Vec<u32> = [front_quad(4.0, 12.0, 8.0, first, [255; 4]), front_quad(4.0, 12.0, 8.0, second, [255; 4])].concat();
        let h = t.upload_section((6, 0, 6), 0, [layer(words), None]);
        let cam = (6.0 * 16.0 + 8.0, 8.0, 6.0 * 16.0 + 30.0);
        let f = frame(&mut r, &t, vec![(params(0, cam, NO_FOG, [WHITE; 256]), vec![h[0]])]);
        assert!(near(f.pixel(W / 2, H / 2), want, 2), "the later quad wins an equal depth: {:?} want {want:?}", f.pixel(W / 2, H / 2));
    }
    finish(r, t, "depth");
}

#[test]
fn the_alpha_test_discards_transparent_texels() {
    let Some((mut r, t)) = setup() else { return };
    let words: Vec<u32> = [front_quad(2.0, 14.0, 6.0, RED_UV, [255; 4]), front_quad(4.0, 12.0, 8.0, CLEAR_UV, [255; 4])].concat();
    let h = t.upload_section((0, 0, 0), 0, [layer(words), None]);
    let f = frame(&mut r, &t, vec![(params(0, CAM, NO_FOG, [WHITE; 256]), vec![h[0]])]);
    // the quad with the transparent sprite (nearer to the camera? no: z 8 is nearer than z 6) leaves the red one behind it showing
    assert!(near(f.pixel(W / 2, H / 2), [255, 0, 0], 2), "{:?}", f.pixel(W / 2, H / 2));
    // and its vertex alpha scales the texture's: alpha 20 of 255 is under the 0.1 reference
    let words = front_quad(4.0, 12.0, 8.0, GREEN_UV, [255, 255, 255, 20]);
    let h2 = t.upload_section((1, 0, 0), 0, [layer(words), None]);
    let f = frame(&mut r, &t, vec![(params(0, (24.0, 8.0, 30.0), NO_FOG, [WHITE; 256]), vec![h2[0]])]);
    assert!(near(f.pixel(W / 2, H / 2), [0, 0, 0], 0), "{:?}", f.pixel(W / 2, H / 2));
    finish(r, t, "alpha");
}

#[test]
fn the_translucent_pass_blends_in_the_given_order() {
    let Some((mut r, t)) = setup() else { return };
    let red = t.upload_section((0, 0, 0), 0, [None, layer(front_quad(2.0, 14.0, 6.0, RED_UV, [255, 255, 255, 128]))]);
    let green = t.upload_section((1, 0, 0), 0, [None, layer(rect_quad((-14.0, 2.0), (2.0, 14.0), 8.0, GREEN_UV, [255, 255, 255, 128]))]);
    // both cover the middle of the frame (section 1's local x -14..2 = world x 2..18), green nearer
    let cam = (8.0, 8.0, 30.0);
    // far first (red), then near (green): the usual back-to-front order
    let f = frame(&mut r, &t, vec![(params(1, cam, NO_FOG, [WHITE; 256]), vec![red[1], green[1]])]);
    let p = f.pixel(W / 2, H / 2);
    // 0.5 green over (0.5 red over black): r = 0.5 * 0.5 * 255 = 64, g = 0.5 * 255 = 128
    assert!(near(p, [64, 128, 0], 3), "{p:?}");
    // the other order: the depth test (written by both) keeps only the nearer when it is drawn first
    let f = frame(&mut r, &t, vec![(params(1, cam, NO_FOG, [WHITE; 256]), vec![green[1], red[1]])]);
    let p = f.pixel(W / 2, H / 2);
    assert!(near(p, [0, 128, 0], 3), "green alone over black, red fails the depth test: {p:?}");
    // a depth-only pass writes no colour but its depth blocks what comes later
    let mut depth_only = params(1, cam, NO_FOG, [WHITE; 256]);
    depth_only.depth_only = true;
    let f = frame(&mut r, &t, vec![(depth_only, vec![green[1]]), (params(1, cam, NO_FOG, [WHITE; 256]), vec![red[1]])]);
    assert!(near(f.pixel(W / 2, H / 2), [0, 0, 0], 0), "{:?}", f.pixel(W / 2, H / 2));
    finish(r, t, "blend");
}

#[test]
fn linear_and_exponential_fog_mix_in_the_fog_colour_by_depth() {
    let Some((mut r, t)) = setup() else { return };
    let h = t.upload_section((0, 0, 0), 0, [layer(front_quad(4.0, 12.0, 8.0, RED_UV, [255; 4])), None]);
    let colour = [0.0, 0.0, 1.0];
    // the quad is 22 blocks from the camera: linear 0..44 gives f = 0.5
    let fog = Fog { mode: FogMode::Linear, start: 0.0, end: 44.0, density: 0.0, color: colour, radial: false };
    let f = frame(&mut r, &t, vec![(params(0, CAM, fog, [WHITE; 256]), vec![h[0]])]);
    assert!(near(f.pixel(W / 2, H / 2), [128, 0, 128], 3), "{:?}", f.pixel(W / 2, H / 2));
    // fully fogged beyond the end
    let fog2 = Fog { end: 20.0, ..fog };
    let f = frame(&mut r, &t, vec![(params(0, CAM, fog2, [WHITE; 256]), vec![h[0]])]);
    assert!(near(f.pixel(W / 2, H / 2), [0, 0, 255], 2), "{:?}", f.pixel(W / 2, H / 2));
    // GL_EXP with density 0.1: e^(-2.2) = 0.1108
    let fog3 = Fog { mode: FogMode::Exp, density: 0.1, ..fog };
    let f = frame(&mut r, &t, vec![(params(0, CAM, fog3, [WHITE; 256]), vec![h[0]])]);
    let k = (-2.2f32).exp();
    assert!(near(f.pixel(W / 2, H / 2), [(255.0 * k) as u8, 0, (255.0 * (1.0 - k)) as u8], 3), "{:?}", f.pixel(W / 2, H / 2));
    // GL_EXP2: e^(-(0.05 * 22)^2) = 0.298
    let fog4 = Fog { mode: FogMode::Exp2, density: 0.05, ..fog };
    let f = frame(&mut r, &t, vec![(params(0, CAM, fog4, [WHITE; 256]), vec![h[0]])]);
    let k = (-(0.05f32 * 22.0).powi(2)).exp();
    assert!(near(f.pixel(W / 2, H / 2), [(255.0 * k) as u8, 0, (255.0 * (1.0 - k)) as u8], 3), "{:?}", f.pixel(W / 2, H / 2));
    // radial: a point off the axis is farther from the eye than its depth. At the edge of the frame the factor differs.
    let wide = Fog { mode: FogMode::Linear, start: 0.0, end: 60.0, density: 0.0, color: colour, radial: false };
    let big = t.upload_section((2, 0, 0), 0, [layer(front_quad(-30.0, 30.0, 8.0, GREEN_UV, [255; 4])), None]);
    let cam = (40.0, 8.0, 30.0);
    let planar = frame(&mut r, &t, vec![(params(0, cam, wide, [WHITE; 256]), vec![big[0]])]);
    let radial = frame(&mut r, &t, vec![(params(0, cam, Fog { radial: true, ..wide }, [WHITE; 256]), vec![big[0]])]);
    let edge = |f: &render_vk::Frame| f.pixel(4, H / 2);
    let (pa, ra) = (planar.pixel(W / 2, H / 2), radial.pixel(W / 2, H / 2));
    assert!(near(pa, [ra[0], ra[1], ra[2]], 1), "on the axis the two agree: {pa:?} {ra:?}");
    assert!(edge(&radial)[1] < edge(&planar)[1], "off the axis the radial distance is longer: planar {:?} radial {:?}", edge(&planar), edge(&radial));
    finish(r, t, "fog");
}

#[test]
fn the_lightmap_is_indexed_by_block_light_across_and_sky_light_down() {
    let Some((mut r, t)) = setup() else { return };
    // lightmap pixel (row = sky, column = block): red = 16 * block, green = 16 * sky, opaque
    let mut lm = [0u32; 256];
    for sky in 0..16u32 {
        for block in 0..16u32 {
            lm[(sky * 16 + block) as usize] = 0xFF00_0000 | (block * 16) << 16 | (sky * 16) << 8;
        }
    }
    // block light 5, sky light 12 (the batch carries 16 * level)
    let q: Vec<u32> = [[4.0f32, 4.0], [12.0, 4.0], [12.0, 12.0], [4.0, 12.0]].iter().flat_map(|c| vert([c[0], c[1], 8.0], RED_UV, [255; 4], (5 * 16, 12 * 16))).collect();
    let h = t.upload_section((0, 0, 0), 0, [layer(q), None]);
    let f = frame(&mut r, &t, vec![(params(0, CAM, NO_FOG, lm), vec![h[0]])]);
    let p = f.pixel(W / 2, H / 2);
    // red atlas texel (255, 0, 0) times the lightmap (80, 192, 0): (80, 0, 0)
    assert!(near(p, [80, 0, 0], 3), "{p:?}");
    // the green texel instead shows the sky light (192) in green
    let q: Vec<u32> = [[4.0f32, 4.0], [12.0, 4.0], [12.0, 12.0], [4.0, 12.0]].iter().flat_map(|c| vert([c[0], c[1], 8.0], GREEN_UV, [255; 4], (5 * 16, 12 * 16))).collect();
    let h2 = t.upload_section((1, 0, 0), 0, [layer(q), None]);
    let f = frame(&mut r, &t, vec![(params(0, (24.0, 8.0, 30.0), NO_FOG, lm), vec![h2[0]])]);
    assert!(near(f.pixel(W / 2, H / 2), [0, 192, 0], 3), "{:?}", f.pixel(W / 2, H / 2));
    // the lightmap changes between frames
    let f = frame(&mut r, &t, vec![(params(0, (24.0, 8.0, 30.0), NO_FOG, [WHITE; 256]), vec![h2[0]])]);
    assert!(near(f.pixel(W / 2, H / 2), [0, 255, 0], 2), "{:?}", f.pixel(W / 2, H / 2));
    finish(r, t, "lightmap");
}

#[test]
fn an_animated_sprite_region_reaches_the_next_frame() {
    let Some((mut r, t)) = setup() else { return };
    let h = t.upload_section((0, 0, 0), 0, [layer(front_quad(4.0, 12.0, 8.0, RED_UV, [255; 4])), None]);
    let f = frame(&mut r, &t, vec![(params(0, CAM, NO_FOG, [WHITE; 256]), vec![h[0]])]);
    assert!(near(f.pixel(W / 2, H / 2), [255, 0, 0], 2));
    // the red quadrant becomes yellow
    t.atlas_region(0, 0, 16, 16, [255u8, 255, 0, 255].repeat(256));
    let f = frame(&mut r, &t, vec![(params(0, CAM, NO_FOG, [WHITE; 256]), vec![h[0]])]);
    assert!(near(f.pixel(W / 2, H / 2), [255, 255, 0], 2), "{:?}", f.pixel(W / 2, H / 2));
    // a whole new atlas of the same size
    t.set_atlas(32, 32, [0u8, 255, 255, 255].repeat(32 * 32));
    let f = frame(&mut r, &t, vec![(params(0, CAM, NO_FOG, [WHITE; 256]), vec![h[0]])]);
    assert!(near(f.pixel(W / 2, H / 2), [0, 255, 255], 2), "{:?}", f.pixel(W / 2, H / 2));
    // and a bigger one
    t.set_atlas(64, 64, [255u8, 0, 255, 255].repeat(64 * 64));
    let f = frame(&mut r, &t, vec![(params(0, CAM, NO_FOG, [WHITE; 256]), vec![h[0]])]);
    assert!(near(f.pixel(W / 2, H / 2), [255, 0, 255], 2), "{:?}", f.pixel(W / 2, H / 2));
    finish(r, t, "atlas");
}

#[test]
fn a_removed_section_stops_drawing_and_its_room_is_reused_after_the_frames_in_flight() {
    let Some((mut r, t)) = setup() else { return };
    let h = t.upload_section((0, 0, 0), 0, [layer(front_quad(4.0, 12.0, 8.0, RED_UV, [255; 4])), None]);
    let f = frame(&mut r, &t, vec![(params(0, CAM, NO_FOG, [WHITE; 256]), vec![h[0]])]);
    assert!(near(f.pixel(W / 2, H / 2), [255, 0, 0], 2));
    t.remove_section((0, 0, 0), h);
    // a pass queued with the stale handle draws nothing
    let f = frame(&mut r, &t, vec![(params(0, CAM, NO_FOG, [WHITE; 256]), vec![h[0]])]);
    assert!(near(f.pixel(W / 2, H / 2), [0, 0, 0], 0));
    assert_eq!(t.stats().sections, 0);
    // many replace cycles: every frame draws the current content, never an older one
    let mut handle = [0, 0];
    for i in 0..40u32 {
        if handle[0] != 0 {
            t.remove_section((0, 0, 0), handle);
        }
        let uv = if i % 2 == 0 { GREEN_UV } else { BLUE_UV };
        handle = t.upload_section((0, 0, 0), 0, [layer(front_quad(4.0, 12.0, 8.0, uv, [255; 4])), None]);
        let f = frame(&mut r, &t, vec![(params(0, CAM, NO_FOG, [WHITE; 256]), vec![handle[0]])]);
        let want = if i % 2 == 0 { [0, 255, 0] } else { [0, 0, 255] };
        assert!(near(f.pixel(W / 2, H / 2), want, 2), "cycle {i}: {:?}", f.pixel(W / 2, H / 2));
    }
    // the slots and the arena were reused: one section, a few slots at most, the arena did not grow
    let s = t.stats();
    assert_eq!(s.sections, 1);
    assert_eq!(s.capacity_vertices, 2 * 65536, "one region, two arenas of the first size");
    finish(r, t, "reuse");
}

#[test]
fn an_arena_grows_and_keeps_what_it_held() {
    let Some((mut r, t)) = setup() else { return };
    let small = t.upload_section((0, 0, 0), 0, [layer(front_quad(4.0, 12.0, 8.0, RED_UV, [255; 4])), None]);
    let f = frame(&mut r, &t, vec![(params(0, CAM, NO_FOG, [WHITE; 256]), vec![small[0]])]);
    assert!(near(f.pixel(W / 2, H / 2), [255, 0, 0], 2));
    // 20 000 tiny quads (80 000 vertices) in a neighbouring section of the same region: the arena of 65 536 vertices must grow, by a copy
    let words: Vec<u32> = (0..20_000)
        .flat_map(|i| {
            let (x, y) = ((i % 160) as f32 * 0.1, (i / 160) as f32 * 0.1);
            [[x, y], [x + 0.05, y], [x + 0.05, y + 0.05], [x, y + 0.05]].into_iter().flat_map(|c| vert([c[0], c[1], 4.0], GREEN_UV, [255; 4], (0, 0)))
        })
        .collect();
    let big = t.upload_section((1, 0, 0), 0, [layer(words), None]);
    let f = frame(&mut r, &t, vec![(params(0, CAM, NO_FOG, [WHITE; 256]), vec![small[0], big[0]])]);
    // the first section survived the growth
    assert!(near(f.pixel(W / 2, H / 2), [255, 0, 0], 2), "{:?}", f.pixel(W / 2, H / 2));
    let s = t.stats();
    assert!(s.capacity_vertices > 2 * 65536, "{s:?}");
    assert!(s.live_vertices >= 80_000, "{s:?}");
    finish(r, t, "grow");
}

#[test]
fn nothing_is_drawn_without_an_atlas_and_nothing_breaks() {
    let options = RendererOptions { validation: true, gpu_timer: false, want: PresentWant::Vsync };
    let Ok(mut r) = Renderer::new_offscreen(W, H, &options) else { return };
    let t = Arc::new(Terrain::new(r.device().clone()).expect("terrain"));
    r.set_world_pass(t.clone());
    let h = t.upload_section((0, 0, 0), 0, [layer(front_quad(4.0, 12.0, 8.0, RED_UV, [255; 4])), None]);
    let f = frame(&mut r, &t, vec![(params(0, CAM, NO_FOG, [WHITE; 256]), vec![h[0]])]);
    assert!(near(f.pixel(W / 2, H / 2), [0, 0, 0], 0));
    finish(r, t, "no atlas");
}

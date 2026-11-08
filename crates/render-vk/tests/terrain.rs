//! The native terrain on a device (VK9), offscreen, validation layer on (0 errors, 0 warnings, leaks at destruction included): sections
//! uploaded through the compact vertices come out of the section table, the arenas and the shader as the right pixels. Needs a Vulkan
//! device: on the GCP VM that is Mesa lavapipe. Skipping works as in `tests/frame.rs`.

use std::sync::Arc;

use render_vk::terrain::{compact, compact_layer, DrawOptions, Fog, FogMode, PassParams, Terrain};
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
    let options = RendererOptions { validation: std::env::var_os("MC_TEST_NOVAL").is_none(), gpu_timer: false, want: PresentWant::Vsync };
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
fn a_section_beyond_the_render_origin_table_is_drawn_where_it_belongs() {
    let Some((mut r, t)) = setup() else { return };
    // VKDIFF: the shader takes the translation of the section's render origin from a table of 5 x 5 origins around the camera; farther out
    // (here 3200 blocks) it sums it up from the camera itself. The quad is 8 blocks across at distance 3222: seen through a 2 degree lens
    let h = t.upload_section((0, 0, -200), 0, [layer(front_quad(4.0, 12.0, 8.0, GREEN_UV, [255; 4])), None]);
    let mut p = params(0, CAM, NO_FOG, [WHITE; 256]);
    p.proj = perspective(2.0, W as f32 / H as f32, 0.05, 8000.0);
    let f = frame(&mut r, &t, vec![(p, vec![h[0]])]);
    assert!(near(f.pixel(W / 2, H / 2), [0, 255, 0], 2), "{:?}", f.pixel(W / 2, H / 2));
    assert!(near(f.pixel(W / 2 + 12, H / 2), [0, 0, 0], 0) && near(f.pixel(W / 2 - 12, H / 2), [0, 0, 0], 0), "the quad is a few pixels wide");
    finish(r, t, "beyond the table");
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
    // (the fog distance is made per vertex and interpolated, as the fixed function does: a wall of 5 x 5 block quads keeps that interpolation close to the
    // distance of each pixel, one quad of 60 x 60 would not)
    let wall: Vec<u32> = (0..12)
        .flat_map(|i| (0..12).flat_map(move |j| rect_quad((-30.0 + 5.0 * i as f32, -25.0 + 5.0 * i as f32), (-30.0 + 5.0 * j as f32, -25.0 + 5.0 * j as f32), 8.0, GREEN_UV, [255; 4])))
        .collect();
    let big = t.upload_section((2, 0, 0), 0, [layer(wall), None]);
    let cam = (40.0, 8.0, 30.0);
    let planar = frame(&mut r, &t, vec![(params(0, cam, wide, [WHITE; 256]), vec![big[0]])]);
    let radial = frame(&mut r, &t, vec![(params(0, cam, Fog { radial: true, ..wide }, [WHITE; 256]), vec![big[0]])]);
    let edge = |f: &render_vk::Frame| f.pixel(4, H / 2);
    let (pa, ra) = (planar.pixel(W / 2, H / 2), radial.pixel(W / 2, H / 2));
    assert!(near(pa, [ra[0], ra[1], ra[2]], 3), "on the axis the two agree: {pa:?} {ra:?}");
    assert!(edge(&radial)[1] < edge(&planar)[1], "off the axis the radial distance is longer: planar {:?} radial {:?}", edge(&planar), edge(&radial));
    finish(r, t, "fog");
}

#[test]
fn the_custom_fog_curve_mixes_by_distance_over_the_far_distance() {
    let Some((mut r, t)) = setup() else { return };
    let h = t.upload_section((0, 0, 0), 0, [layer(front_quad(4.0, 12.0, 8.0, RED_UV, [255; 4])), None]);
    let fog = Fog { mode: FogMode::Curve, start: 0.0, end: 40.0, density: 0.0, color: [0.0, 0.0, 1.0], radial: false };
    let shown = |r: &mut Renderer| {
        let f = frame(r, &t, vec![(params(0, CAM, fog, [WHITE; 256]), vec![h[0]])]);
        f.pixel(W / 2, H / 2)
    };
    // the quad is 22 blocks away: x = 22 / 40 = 0.55 on a curve with a steep middle: amount 0.2 + 0.75 * 0.6 = 0.65 (linear fog would give 0.55)
    render_vk::fog_curve::set(render_vk::fog_curve::Curve::new(&[(0.0, 0.0), (0.4, 0.2), (0.6, 0.8), (1.0, 1.0)]));
    let p = shown(&mut r);
    assert!(near(p, [(255.0 * 0.35) as u8, 0, (255.0 * 0.65) as u8], 3), "{p:?}");
    // before the first point the amount is the first point's
    render_vk::fog_curve::set(render_vk::fog_curve::Curve::new(&[(0.7, 0.3), (1.0, 1.0)]));
    let p = shown(&mut r);
    assert!(near(p, [(255.0 * 0.7) as u8, 0, (255.0 * 0.3) as u8], 3), "{p:?}");
    // after the last point it is the last point's
    render_vk::fog_curve::set(render_vk::fog_curve::Curve::new(&[(0.0, 0.0), (0.3, 0.5)]));
    let p = shown(&mut r);
    assert!(near(p, [128, 0, 128], 3), "{p:?}");
    // no fog at all
    render_vk::fog_curve::set(render_vk::fog_curve::Curve::new(&[(0.0, 0.0), (1.0, 0.0)]));
    let p = shown(&mut r);
    assert!(near(p, [255, 0, 0], 2), "{p:?}");
    // the pixel is the CPU twin's
    let c = render_vk::fog_curve::Curve::new(&[(0.0, 0.0), (0.4, 0.2), (0.6, 0.8), (1.0, 1.0)]).unwrap();
    render_vk::fog_curve::set(Some(c));
    let k = c.factor(22.0 / 40.0);
    assert_eq!(fog.factor(22.0), k.clamp(0.0, 1.0));
    let p = shown(&mut r);
    assert!(near(p, [(255.0 * k) as u8, 0, (255.0 * (1.0 - k)) as u8], 3), "{p:?}");
    render_vk::fog_curve::set(None);
    finish(r, t, "fog-curve");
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

// ---- VK10: the draw list (facing buckets, the region octree, indirect commands)

/// A small deterministic generator (xorshift64*).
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

    fn int(&mut self, lo: u64, hi: u64) -> u64 {
        lo + self.next() % (hi - lo + 1)
    }
}

/// The model-view of a camera with yaw and pitch (rotation only; the terrain pass is camera-relative), column-major.
fn look(yaw: f32, pitch: f32) -> [f32; 16] {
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

/// An axis-aligned quad facing `f` (0 +X, 1 +Y, 2 +Z, 3 -X, 4 -Y, 5 -Z), counter-clockwise seen from the side it faces, on the plane `c` of
/// its axis, over the box `b` = x0 x1 y0 y1 z0 z1 on the other two.
fn axis_quad(f: usize, b: [f32; 6], c: f32, uv: [f32; 2], rgba: [u8; 4]) -> Vec<u32> {
    let [x0, x1, y0, y1, z0, z1] = b;
    let p: [[f32; 3]; 4] = match f {
        0 => [[c, y0, z1], [c, y0, z0], [c, y1, z0], [c, y1, z1]],
        3 => [[c, y1, z1], [c, y1, z0], [c, y0, z0], [c, y0, z1]],
        1 => [[x1, c, z1], [x1, c, z0], [x0, c, z0], [x0, c, z1]],
        4 => [[x0, c, z1], [x0, c, z0], [x1, c, z0], [x1, c, z1]],
        2 => [[x0, y1, c], [x0, y0, c], [x1, y0, c], [x1, y1, c]],
        _ => [[x0, y1, c], [x1, y1, c], [x1, y0, c], [x0, y0, c]],
    };
    p.iter().flat_map(|c| vert(*c, uv, rgba, (0, 0))).collect()
}

/// `quads` random axis-aligned quads inside a section.
fn random_quads(rng: &mut Rng, quads: usize, alpha: u8) -> Vec<u32> {
    let uvs = [RED_UV, GREEN_UV, BLUE_UV];
    (0..quads)
        .flat_map(|_| {
            let f = rng.int(0, 5) as usize;
            let span = |rng: &mut Rng| {
                let lo = rng.range(1.0, 10.0);
                (lo, lo + rng.range(0.5, 5.0))
            };
            let (x, y, z) = (span(rng), span(rng), span(rng));
            let c = rng.range(1.0, 15.0);
            axis_quad(f, [x.0, x.1, y.0, y.1, z.0, z.1], c, uvs[rng.int(0, 2) as usize], [255, 255, 255, alpha])
        })
        .collect()
}

fn layer_of(index: usize, words: Vec<u32>) -> Option<Arc<render_vk::terrain::CompactLayer>> {
    let n = words.len() / 8;
    Some(Arc::new(compact_layer(index, &words, n as i32, 7, true, true, true)))
}

const ALL_OFF: DrawOptions = DrawOptions { indirect: false, bucket_skip: false, cull: false, group: false, gpu_cull: false, gpu_translucent: false, front_to_back: false, solid_split: false };

type Scene = Vec<((i32, i32, i32), [u32; 2])>;

/// The sections of a random scene: x in two regions (2..8 and 8..11), y 0, z 2..5.
fn random_scene(t: &Terrain, rng: &mut Rng) -> Scene {
    let mut out = Vec::new();
    for x in [2, 3, 4, 7, 8, 9, 10] {
        for z in 2..5 {
            let opaque = random_quads(rng, 60, 255);
            let translucent = random_quads(rng, 12, 140);
            let key = (x, 0, z);
            out.push((key, t.upload_section(key, 0, [layer_of(0, opaque), layer_of(1, translucent)])));
        }
    }
    out
}

fn pass_params(layer: usize, depth_only: bool, cam: (f64, f64, f64), mv: [f32; 16]) -> PassParams {
    let mut p = params(layer, cam, NO_FOG, [WHITE; 256]);
    p.depth_only = depth_only;
    p.model_view = mv;
    p
}

/// The game's lists for a camera: the sections nearest first, as the opaque handles and as the translucent ones.
fn world_lists(scene: &Scene, cam: (f64, f64, f64)) -> (Vec<u32>, Vec<u32>) {
    let mut order: Vec<usize> = (0..scene.len()).collect();
    let dist = |i: usize| {
        let k = scene[i].0;
        let (dx, dz) = (f64::from(k.0 * 16 + 8) - cam.0, f64::from(k.2 * 16 + 8) - cam.2);
        dx * dx + dz * dz
    };
    order.sort_by(|&a, &b| dist(a).partial_cmp(&dist(b)).unwrap());
    (order.iter().map(|&i| scene[i].1[0]).collect(), order.iter().map(|&i| scene[i].1[1]).collect())
}

/// A frame with the three passes of the game's translucent flow: opaque, depth-only water, water.
fn world_frame(r: &mut Renderer, t: &Terrain, scene: &Scene, cam: (f64, f64, f64), mv: [f32; 16]) -> render_vk::Frame {
    // nearest first (the game's order)
    let (opaque, water) = world_lists(scene, cam);
    frame(r, t, vec![(pass_params(0, false, cam, mv), opaque), (pass_params(1, true, cam, mv), water.clone()), (pass_params(1, false, cam, mv), water)])
}

#[test]
fn the_draw_list_options_never_change_the_picture() {
    let Some((mut r, t)) = setup() else { return };
    let mut rng = Rng(0x1234_5678_9ABC_DEF1);
    let scene = random_scene(&t, &mut rng);
    let variants = [
        ("all on", DrawOptions::default()),
        ("indirect only", DrawOptions { indirect: true, ..ALL_OFF }),
        ("buckets only", DrawOptions { bucket_skip: true, ..ALL_OFF }),
        ("cull only", DrawOptions { cull: true, ..ALL_OFF }),
        ("group only", DrawOptions { group: true, ..ALL_OFF }),
    ];
    let (mut skipped, mut culled, mut calls, mut commands, mut coloured) = (0u64, 0u64, 0u64, 0u64, 0usize);
    for pose in 0..24 {
        // some cameras inside the scene (x 32..176, z 32..80), some outside, looking everywhere
        let cam = (f64::from(rng.range(-20.0, 200.0)), f64::from(rng.range(-6.0, 30.0)), f64::from(rng.range(10.0, 130.0)));
        let mv = look(rng.range(-3.2, 3.2), rng.range(-1.3, 1.3));
        t.set_draw_options(ALL_OFF);
        let want = world_frame(&mut r, &t, &scene, cam, mv);
        coloured += usize::from(want.rgba.chunks(4).filter(|p| p[0] != 0 || p[1] != 0 || p[2] != 0).count() > 200);
        for (name, opts) in variants {
            t.set_draw_options(opts);
            let got = world_frame(&mut r, &t, &scene, cam, mv);
            assert!(got.rgba == want.rgba, "pose {pose} ({cam:?}), {name}: the picture changed");
            if name == "all on" {
                let f = t.stats().frame;
                skipped += u64::from(f.buckets_skipped);
                culled += u64::from(f.culled);
                calls += u64::from(f.calls);
                commands += u64::from(f.commands);
            }
        }
    }
    // the poses saw something, and the optimisations had something to do
    assert!(coloured >= 8, "only {coloured} of 24 poses show geometry");
    assert!(skipped > 0 && culled > 0, "skipped {skipped}, culled {culled}");
    assert!(calls * 2 < commands, "indirect calls {calls} for {commands} commands");
    finish(r, t, "options");
}

#[test]
fn a_bucket_that_faces_away_is_skipped_and_a_section_out_of_view_is_culled() {
    let Some((mut r, t)) = setup() else { return };
    // one +Z quad at z 8 in section (0,0,0), covering the middle of the view from z 30
    let h = t.upload_section((0, 0, 0), 0, [layer_of(0, axis_quad(2, [4.0, 12.0, 4.0, 12.0, 0.0, 0.0], 8.0, RED_UV, [255; 4])), None]);
    let scene: Scene = vec![((0, 0, 0), h)];
    t.set_draw_options(DrawOptions::default());
    let f = world_frame(&mut r, &t, &scene, (8.0, 8.0, 30.0), look(0.0, 0.0));
    assert!(near(f.pixel(W / 2, H / 2), [255, 0, 0], 2), "{:?}", f.pixel(W / 2, H / 2));
    let st = t.stats().frame;
    assert_eq!((st.listed, st.drawn, st.culled, st.buckets_skipped, st.quads_drawn), (1, 1, 0, 0, 1), "{st:?}");
    // the camera behind the quad (z -30), turned round to look at it: the quad faces away, the bucket is not drawn, the picture is black
    let f = world_frame(&mut r, &t, &scene, (8.0, 8.0, -30.0), look(std::f32::consts::PI, 0.0));
    assert!(near(f.pixel(W / 2, H / 2), [0, 0, 0], 0), "{:?}", f.pixel(W / 2, H / 2));
    let st = t.stats().frame;
    assert_eq!((st.listed, st.drawn, st.buckets_skipped, st.quads_skipped, st.quads_drawn), (1, 0, 1, 1, 0), "{st:?}");
    // the same view with the skip off: the pipeline culls the face (the same picture), one command is drawn
    t.set_draw_options(DrawOptions { bucket_skip: false, ..DrawOptions::default() });
    let f2 = world_frame(&mut r, &t, &scene, (8.0, 8.0, -30.0), look(std::f32::consts::PI, 0.0));
    assert!(f2.rgba == f.rgba);
    assert_eq!(t.stats().frame.quads_drawn, 1);
    // looking the other way, the section is behind the camera: culled before any draw
    t.set_draw_options(DrawOptions::default());
    let f = world_frame(&mut r, &t, &scene, (8.0, 8.0, 400.0), look(std::f32::consts::PI, 0.0));
    assert!(near(f.pixel(W / 2, H / 2), [0, 0, 0], 0));
    let st = t.stats().frame;
    assert_eq!((st.listed, st.culled, st.drawn, st.commands), (1, 1, 0, 0), "{st:?}");
    assert_eq!((st.regions, st.regions_culled, st.node_tests, st.section_tests), (1, 1, 1, 0), "the region is one box test: {st:?}");
    finish(r, t, "bucket skip");
}

#[test]
fn many_commands_fill_more_than_one_ring_buffer_and_the_next_frame_reuses_them() {
    let Some((mut r, t)) = setup() else { return };
    t.set_draw_options(DrawOptions { cull: false, ..DrawOptions::default() });
    // 14 000 sections of one +Z quad each, 1000 to a region: 14 regions, 14 000 commands of 20 bytes, over the 256 KiB a chunk starts with
    let quad = || layer_of(0, axis_quad(2, [4.0, 12.0, 4.0, 12.0, 0.0, 0.0], 8.0, RED_UV, [255; 4]));
    let mut handles = Vec::new();
    for i in 0..14_000u32 {
        let (region, j) = (i / 1000, i % 1000);
        let key = ((region * 8 + j % 8) as i32, ((j / 64) % 16) as i32, ((j / 8) % 8) as i32);
        handles.push(t.upload_section(key, 0, [quad(), None])[0]);
    }
    for _ in 0..3 {
        let f = frame(&mut r, &t, vec![(params(0, (8.0, 8.0, 200.0), NO_FOG, [WHITE; 256]), handles.clone())]);
        assert_eq!(f.width, W);
        let st = t.stats().frame;
        assert_eq!((st.listed, st.commands, st.quads_drawn, st.regions), (14_000, 14_000, 14_000, 14), "{st:?}");
        assert_eq!(st.calls, 14, "one call per region");
    }
    assert_eq!(t.stats().draws, 14);
    // the ring starts over each frame: many more frames do not make it grow
    let first = t.stats().indirect_bytes;
    assert!(first >= 14_000 * 20, "{first}");
    for _ in 0..12 {
        frame(&mut r, &t, vec![(params(0, (8.0, 8.0, 200.0), NO_FOG, [WHITE; 256]), handles.clone())]);
    }
    let later = t.stats().indirect_bytes;
    assert!(later <= first * 2, "the ring grew from {first} to {later} bytes in 12 more frames");
    finish(r, t, "ring");
}

#[test]
fn the_translucent_pass_keeps_the_games_order_across_regions() {
    let Some((mut r, t)) = setup() else { return };
    // three wide quads over the middle of the frame, alpha 128, far to near: red in region 0 (section x 7), green in region 1 (x 8), blue in
    // region 0 again (x 6). The order of the list decides the blend, so the runs of one arena must not be reordered or joined.
    let mk = |key: (i32, i32, i32), uv: [f32; 2], z: f32, x: (f32, f32)| {
        t.upload_section(key, 0, [None, layer_of(1, axis_quad(2, [x.0, x.1, 4.0, 12.0, 0.0, 0.0], z, uv, [255, 255, 255, 128]))])
    };
    let red = mk((7, 0, 0), RED_UV, 6.0, (-20.0, 28.0));
    let green = mk((8, 0, 0), GREEN_UV, 7.0, (-20.0, 28.0));
    let blue = mk((6, 0, 0), BLUE_UV, 8.0, (10.0, 30.0));
    let cam = (118.0, 8.0, 200.0);
    let mut results = Vec::new();
    for opts in [DrawOptions::default(), ALL_OFF] {
        t.set_draw_options(opts);
        let f = frame(&mut r, &t, vec![(params(1, cam, NO_FOG, [WHITE; 256]), vec![red[1], green[1], blue[1]])]);
        results.push(f.pixel(W / 2, H / 2));
    }
    assert_eq!(results[0], results[1], "group / indirect change nothing for the translucent layer");
    // blue (nearest) over green over red: 0.5 blue + 0.25 green + 0.125 red
    assert!(near(results[0], [32, 64, 128], 6), "{:?}", results[0]);
    finish(r, t, "translucent order");
}

#[test]
fn a_bucketed_translucent_layer_is_never_skipped_for_facing_away() {
    let Some((mut r, t)) = setup() else { return };
    // a layer 1 made the way layer 0 is (by facing): the translucent pass has no face culling, so a quad seen from behind is drawn
    let back = layer_of(0, axis_quad(2, [4.0, 12.0, 4.0, 12.0, 0.0, 0.0], 8.0, RED_UV, [255, 255, 255, 200]));
    let h = t.upload_section((0, 0, 0), 0, [None, back]);
    t.set_draw_options(DrawOptions::default());
    // the camera behind the +Z quad (z -30), looking at it
    let cam = (8.0, 8.0, -30.0);
    let f = frame(&mut r, &t, vec![(pass_params(1, false, cam, look(std::f32::consts::PI, 0.0)), vec![h[1]])]);
    assert!(f.pixel(W / 2, H / 2)[0] > 100, "{:?}", f.pixel(W / 2, H / 2));
    let st = t.stats().frame;
    assert_eq!((st.buckets_skipped, st.quads_drawn), (0, 1), "{st:?}");
    finish(r, t, "translucent backs");
}

// ---- VK11: the GPU culling

const GPU: DrawOptions = DrawOptions { indirect: true, bucket_skip: true, cull: true, group: true, gpu_cull: true, gpu_translucent: false, front_to_back: false, solid_split: false };

/// Turns the GPU culling on; false (after a note) on a device without `drawIndirectCount`, where the CPU path draws and there is nothing to test.
fn gpu_available(t: &Terrain) -> bool {
    t.set_draw_options(GPU);
    if t.gpu_culling_active() {
        return true;
    }
    assert!(!vulkan_required(), "drawIndirectCount is required here but missing");
    eprintln!("SKIPPED: no drawIndirectCount");
    false
}

#[test]
fn the_gpu_culling_never_changes_the_picture() {
    let Some((mut r, t)) = setup() else { return };
    if !gpu_available(&t) {
        return;
    }
    let mut rng = Rng(0x1234_5678_9ABC_DEF1);
    let scene = random_scene(&t, &mut rng);
    let variants = [
        ("cpu cull only", DrawOptions { cull: true, ..ALL_OFF }),
        ("cpu all", DrawOptions::default()),
        ("gpu", GPU),
        ("gpu, no bucket skip", DrawOptions { bucket_skip: false, ..GPU }),
        ("gpu, no culling", DrawOptions { cull: false, ..GPU }),
        ("gpu, no culling, no bucket skip", DrawOptions { cull: false, bucket_skip: false, ..GPU }),
        ("cpu all, regions nearest first (SOD-15)", DrawOptions { front_to_back: true, ..DrawOptions::default() }),
        ("gpu, regions nearest first (SOD-15)", DrawOptions { front_to_back: true, ..GPU }),
        ("gpu, regions nearest first, no culling", DrawOptions { front_to_back: true, cull: false, ..GPU }),
    ];
    let (mut coloured, mut regions) = (0usize, 0u64);
    for pose in 0..24 {
        // some cameras inside the scene (x 32..176, z 32..80), some outside, looking everywhere
        let cam = (f64::from(rng.range(-20.0, 200.0)), f64::from(rng.range(-6.0, 30.0)), f64::from(rng.range(10.0, 130.0)));
        let mv = look(rng.range(-3.2, 3.2), rng.range(-1.3, 1.3));
        t.set_draw_options(ALL_OFF);
        let want = world_frame(&mut r, &t, &scene, cam, mv);
        coloured += usize::from(want.rgba.chunks(4).filter(|p| p[0] != 0 || p[1] != 0 || p[2] != 0).count() > 200);
        for (name, opts) in variants {
            t.set_draw_options(opts);
            let got = world_frame(&mut r, &t, &scene, cam, mv);
            let diff = got.rgba.chunks(4).zip(want.rgba.chunks(4)).filter(|(a, b)| a != b).count();
            assert!(diff == 0, "pose {pose} ({cam:?}), {name}: the picture changed ({diff} pixels of {})", got.rgba.len() / 4);
            let f = t.stats().frame;
            // the opaque and the depth-only pass are the GPU's, the blended one is not
            assert_eq!(f.gpu_passes, if opts.gpu_cull { 2 } else { 0 }, "{name}: {f:?}");
            regions += u64::from(f.gpu_regions);
        }
    }
    assert!(coloured >= 8, "only {coloured} of 24 poses show geometry");
    assert!(regions > 0);
    let st = t.stats();
    assert!(st.total_sorted_regions > 0 && st.total_sorted_regions < st.total_opaque_regions, "{} of {} regions sorted", st.total_sorted_regions, st.total_opaque_regions);
    finish(r, t, "gpu options");
}

type Made = Vec<((i32, i32), Vec<(u32, i32, u32)>)>;

/// Per region the commands as (first instance, vertex offset, index count), sorted: the order the GPU writes them in is not fixed.
fn sorted(mut v: Vec<((i32, i32), Vec<render_vk::terrain::draw::DrawCmd>)>) -> Made {
    v.sort_by_key(|(k, _)| *k);
    v.into_iter()
        .map(|(k, cmds)| {
            let mut c: Vec<(u32, i32, u32)> = cmds.iter().map(|c| (c.first_instance, c.vertex_offset, c.index_count)).collect();
            c.sort_unstable();
            (k, c)
        })
        .filter(|(_, c)| !c.is_empty())
        .collect()
}

#[test]
fn the_compute_pass_makes_the_commands_its_rust_twin_makes() {
    let Some((mut r, t)) = setup() else { return };
    t.set_gpu_readback(true);
    if !gpu_available(&t) {
        return;
    }
    let mut rng = Rng(0xFEED_0BAD_5EED_0011);
    let scene = random_scene(&t, &mut rng);
    t.set_draw_options(GPU);
    let (mut commands, mut split) = (0usize, 0usize);
    for pose in 0..60 {
        let cam = (f64::from(rng.range(-20.0, 200.0)), f64::from(rng.range(-6.0, 30.0)), f64::from(rng.range(10.0, 130.0)));
        let mv = look(rng.range(-3.2, 3.2), rng.range(-1.3, 1.3));
        let _ = world_frame(&mut r, &t, &scene, cam, mv);
        // (end_frame submitted the frame again: its compute pass rewrites the buffers read below)
        unsafe { r.device().raw().device_wait_idle() }.expect("wait idle");
        let (opaque, water) = world_lists(&scene, cam);
        // pass 0 is the opaque layer, pass 1 the depth-only water, pass 2 the blended water (the CPU's)
        for (pass, layer, depth_only, list) in [(0, 0, false, &opaque), (1, 1, true, &water)] {
            let want = sorted(t.reference_commands(&pass_params(layer, depth_only, cam, mv), list));
            let got = sorted(t.gpu_commands(pass));
            assert_eq!(got, want, "pose {pose} ({cam:?}), pass {pass}");
            commands += got.iter().map(|(_, c)| c.len()).sum::<usize>();
            split += usize::from(got.iter().any(|(_, c)| c.len() > 1));
        }
    }
    assert!(commands > 500 && split > 5, "{commands} commands, {split} regions with more than one");
    finish(r, t, "gpu commands");
}

/// GP-4 T-1: a frame whose opaque pass is given as a bitmap over the table slots (the culling then scans the table) instead of the list.
fn mask_frame(r: &mut Renderer, t: &Terrain, scene: &Scene, cam: (f64, f64, f64), mv: [f32; 16]) -> render_vk::Frame {
    let (opaque, water) = world_lists(scene, cam);
    r.clear_color().set([0.0, 0.0, 0.0, 1.0]);
    assert!(r.begin_frame().expect("begin_frame"));
    t.queue_pass_mask(pass_params(0, false, cam, mv), &opaque);
    t.queue_pass(pass_params(1, true, cam, mv), &water);
    t.queue_pass(pass_params(1, false, cam, mv), &water);
    let f = r.read_frame().expect("read_frame");
    r.end_frame().expect("end_frame");
    f
}

#[test]
fn the_table_culling_draws_what_the_list_draws() {
    let Some((mut r, t)) = setup() else { return };
    t.set_gpu_readback(true);
    if !gpu_available(&t) {
        return;
    }
    let mut rng = Rng(0x7AB1_EC01_1CED_0042);
    let scene = random_scene(&t, &mut rng);
    t.set_draw_options(GPU);
    let (mut commands, mut coloured) = (0usize, 0usize);
    for pose in 0..40 {
        let cam = (f64::from(rng.range(-20.0, 200.0)), f64::from(rng.range(-6.0, 30.0)), f64::from(rng.range(10.0, 130.0)));
        let mv = look(rng.range(-3.2, 3.2), rng.range(-1.3, 1.3));
        let want = world_frame(&mut r, &t, &scene, cam, mv);
        unsafe { r.device().raw().device_wait_idle() }.expect("wait idle");
        let by_list = sorted(t.gpu_commands(0));
        let got = mask_frame(&mut r, &t, &scene, cam, mv);
        unsafe { r.device().raw().device_wait_idle() }.expect("wait idle");
        let by_table = sorted(t.gpu_commands(0));
        assert!(got.rgba == want.rgba, "pose {pose} ({cam:?}): the picture changed");
        assert_eq!(by_table, by_list, "pose {pose} ({cam:?}): the commands changed");
        assert_eq!(t.stats().frame.gpu_passes, 2, "the opaque and the depth-only pass are the GPU's");
        commands += by_table.iter().map(|(_, c)| c.len()).sum::<usize>();
        coloured += usize::from(got.rgba.chunks(4).filter(|p| p[0] != 0 || p[1] != 0 || p[2] != 0).count() > 200);
    }
    assert!(commands > 300 && coloured >= 8, "{commands} commands, {coloured} poses show geometry");
    assert!(t.stats().total_table_passes >= 40);
    finish(r, t, "table culling");
}

#[test]
fn a_mask_over_a_removed_section_and_an_empty_scene_draw_nothing_and_do_not_crash() {
    let Some((mut r, t)) = setup() else { return };
    if !gpu_available(&t) {
        return;
    }
    // an empty table: the bitmap has no bits
    let f = {
        r.clear_color().set([0.0, 0.0, 0.0, 1.0]);
        assert!(r.begin_frame().expect("begin_frame"));
        t.queue_pass_mask(params(0, CAM, NO_FOG, [WHITE; 256]), &[]);
        let f = r.read_frame().expect("read_frame");
        r.end_frame().expect("end_frame");
        f
    };
    assert!(near(f.pixel(W / 2, H / 2), [0, 0, 0], 0));
    // a handle of a section that is gone (and the zero handle) names no slot that draws
    let h = t.upload_section((0, 0, 0), 0, [layer(front_quad(4.0, 12.0, 8.0, RED_UV, [255; 4])), None]);
    let shown = frame(&mut r, &t, vec![(params(0, CAM, NO_FOG, [WHITE; 256]), vec![h[0]])]);
    assert!(near(shown.pixel(W / 2, H / 2), [255, 0, 0], 2));
    t.remove_section((0, 0, 0), h);
    let f = {
        r.clear_color().set([0.0, 0.0, 0.0, 1.0]);
        assert!(r.begin_frame().expect("begin_frame"));
        t.queue_pass_mask(params(0, CAM, NO_FOG, [WHITE; 256]), &[h[0], 0, 99]);
        let f = r.read_frame().expect("read_frame");
        r.end_frame().expect("end_frame");
        f
    };
    assert!(near(f.pixel(W / 2, H / 2), [0, 0, 0], 0));
    finish(r, t, "table culling edge cases");
}

#[test]
fn a_handle_listed_many_times_cannot_overflow_its_regions_room() {
    let Some((mut r, t)) = setup() else { return };
    t.set_gpu_readback(true);
    if !gpu_available(&t) {
        return;
    }
    let h = t.upload_section((0, 0, 0), 0, [layer(front_quad(4.0, 12.0, 8.0, RED_UV, [255; 4])), None]);
    let once = frame(&mut r, &t, vec![(params(0, CAM, NO_FOG, [WHITE; 256]), vec![h[0]])]);
    assert!(near(once.pixel(W / 2, H / 2), [255, 0, 0], 2));
    // the room of the region is seven commands (one section, a pass over the thirteen buckets); sixty listings of the section write at most that many
    let many = frame(&mut r, &t, vec![(params(0, CAM, NO_FOG, [WHITE; 256]), vec![h[0]; 60])]);
    assert!(many.rgba == once.rgba);
    unsafe { r.device().raw().device_wait_idle() }.expect("wait idle");
    let made = t.gpu_commands(0);
    assert_eq!(made.len(), 1);
    assert!(made[0].1.len() <= 7, "{:?}", made[0].1);
    finish(r, t, "gpu overflow");
}

#[test]
fn removed_and_replaced_sections_and_reused_slots_draw_right_with_the_gpu_culling() {
    let Some((mut r, t)) = setup() else { return };
    if !gpu_available(&t) {
        return;
    }
    let h = t.upload_section((0, 0, 0), 0, [layer(front_quad(4.0, 12.0, 8.0, RED_UV, [255; 4])), None]);
    let f = frame(&mut r, &t, vec![(params(0, CAM, NO_FOG, [WHITE; 256]), vec![h[0]])]);
    assert!(near(f.pixel(W / 2, H / 2), [255, 0, 0], 2));
    t.remove_section((0, 0, 0), h);
    // the stale handle draws nothing
    let f = frame(&mut r, &t, vec![(params(0, CAM, NO_FOG, [WHITE; 256]), vec![h[0]])]);
    assert!(near(f.pixel(W / 2, H / 2), [0, 0, 0], 0));
    // replace cycles in two regions: every frame draws the current content
    let mut handle = [[0, 0], [0, 0]];
    for i in 0..40u32 {
        for (n, key) in [(0usize, (0, 0, 0)), (1, (9, 0, 0))] {
            if handle[n][0] != 0 {
                t.remove_section(key, handle[n]);
            }
            let uv = if (i + n as u32).is_multiple_of(2) { GREEN_UV } else { BLUE_UV };
            handle[n] = t.upload_section(key, 0, [layer(front_quad(4.0, 12.0, 8.0, uv, [255; 4])), None]);
        }
        // the camera looks at the region 0 section
        let f = frame(&mut r, &t, vec![(params(0, CAM, NO_FOG, [WHITE; 256]), vec![handle[0][0], handle[1][0]])]);
        let want = if i % 2 == 0 { [0, 255, 0] } else { [0, 0, 255] };
        assert!(near(f.pixel(W / 2, H / 2), want, 2), "cycle {i}: {:?}", f.pixel(W / 2, H / 2));
    }
    // a region that went away and a new one that takes its slot
    for (n, key) in [(0usize, (0, 0, 0)), (1, (9, 0, 0))] {
        t.remove_section(key, handle[n]);
    }
    for _ in 0..4 {
        frame(&mut r, &t, vec![(params(0, CAM, NO_FOG, [WHITE; 256]), vec![])]);
    }
    assert_eq!(t.stats().regions, 0);
    let h2 = t.upload_section((16, 0, 0), 0, [layer(front_quad(4.0, 12.0, 8.0, RED_UV, [255; 4])), None]);
    let f = frame(&mut r, &t, vec![(params(0, (264.0, 8.0, 30.0), NO_FOG, [WHITE; 256]), vec![h2[0]])]);
    assert!(near(f.pixel(W / 2, H / 2), [255, 0, 0], 2), "{:?}", f.pixel(W / 2, H / 2));
    finish(r, t, "gpu reuse");
}

#[test]
fn a_section_of_another_lod_is_drawn_by_neither_path() {
    let Some((mut r, t)) = setup() else { return };
    let h = t.upload_section((0, 0, 0), 1, [layer(front_quad(4.0, 12.0, 8.0, RED_UV, [255; 4])), None]);
    let gpu_ok = gpu_available(&t);
    for opts in [DrawOptions::default(), GPU] {
        if opts.gpu_cull && !gpu_ok {
            continue;
        }
        t.set_draw_options(opts);
        let f = frame(&mut r, &t, vec![(params(0, CAM, NO_FOG, [WHITE; 256]), vec![h[0]])]);
        assert!(near(f.pixel(W / 2, H / 2), [0, 0, 0], 0), "gpu {}: {:?}", opts.gpu_cull, f.pixel(W / 2, H / 2));
    }
    // LOD 0 of the same key draws
    let h0 = t.upload_section((0, 0, 0), 0, [layer(front_quad(4.0, 12.0, 8.0, RED_UV, [255; 4])), None]);
    let f = frame(&mut r, &t, vec![(params(0, CAM, NO_FOG, [WHITE; 256]), vec![h0[0]])]);
    assert!(near(f.pixel(W / 2, H / 2), [255, 0, 0], 2));
    finish(r, t, "lod");
}

#[test]
fn thousands_of_sections_in_many_regions_are_one_count_draw_per_region() {
    let Some((mut r, t)) = setup() else { return };
    t.set_gpu_readback(true);
    if !gpu_available(&t) {
        return;
    }
    t.set_draw_options(DrawOptions { cull: false, ..GPU });
    let quad = || layer_of(0, axis_quad(2, [4.0, 12.0, 4.0, 12.0, 0.0, 0.0], 8.0, RED_UV, [255; 4]));
    let mut handles = Vec::new();
    for i in 0..14_000u32 {
        let (region, j) = (i / 1000, i % 1000);
        let key = ((region * 8 + j % 8) as i32, ((j / 64) % 16) as i32, ((j / 8) % 8) as i32);
        handles.push(t.upload_section(key, 0, [quad(), None])[0]);
    }
    for _ in 0..3 {
        let f = frame(&mut r, &t, vec![(params(0, (8.0, 8.0, 200.0), NO_FOG, [WHITE; 256]), handles.clone())]);
        assert_eq!(f.width, W);
        unsafe { r.device().raw().device_wait_idle() }.expect("wait idle");
        let st = t.stats().frame;
        assert_eq!((st.gpu_passes, st.gpu_listed, st.gpu_regions, st.calls), (1, 14_000, 14, 14), "{st:?}");
        let made: usize = t.gpu_commands(0).iter().map(|(_, c)| c.len()).sum();
        assert_eq!(made, 14_000);
    }
    finish(r, t, "gpu many");
}


#[test]
fn the_culling_buffers_are_made_again_as_the_list_grows_and_every_frame_still_draws_right() {
    let Some((mut r, t)) = setup() else { return };
    if !gpu_available(&t) {
        return;
    }
    // sections of one +Z quad each; the list grows by hundreds a frame, so the compute pass' list, commands and region buffers are destroyed and
    // made again over and over (a descriptor that is not rewritten would point at the old buffer)
    let quad = || layer_of(0, axis_quad(2, [4.0, 12.0, 4.0, 12.0, 0.0, 0.0], 8.0, RED_UV, [255; 4]));
    let mut handles: Vec<u32> = Vec::new();
    for step in 0..12u32 {
        for _ in 0..(150 * (step + 1)) {
            let i = handles.len() as u32;
            let key = ((i % 64) as i32, ((i / 64) % 16) as i32, (i / 1024) as i32);
            handles.push(t.upload_section(key, 0, [quad(), None])[0]);
        }
        t.set_draw_options(DrawOptions { cull: false, ..GPU });
        let got = frame(&mut r, &t, vec![(params(0, (8.0, 8.0, 200.0), NO_FOG, [WHITE; 256]), handles.clone())]);
        assert_eq!(t.stats().frame.gpu_listed as usize, handles.len(), "step {step}");
        t.set_draw_options(ALL_OFF);
        let want = frame(&mut r, &t, vec![(params(0, (8.0, 8.0, 200.0), NO_FOG, [WHITE; 256]), handles.clone())]);
        assert!(got.rgba == want.rgba, "step {step}: the picture changed with {} sections", handles.len());
    }
    finish(r, t, "gpu growth");
}

// ---- SOD-7: the translucent pass on the GPU, in the game's order

const GPU_ORDERED: DrawOptions = DrawOptions { gpu_translucent: true, ..GPU };

/// Turns the GPU culling and the ordered translucent pass on; false (after a note) on a device without `drawIndirectCount`.
fn ordered_available(t: &Terrain) -> bool {
    t.set_draw_options(GPU_ORDERED);
    if t.gpu_translucent_active() {
        return true;
    }
    assert!(!vulkan_required(), "drawIndirectCount is required here but missing");
    eprintln!("SKIPPED: no drawIndirectCount");
    false
}

/// A grid of sections with a few translucent quads each, spread over six regions (x 0..24 is three regions, z 0..12 two), two sections high.
fn grid_scene(t: &Terrain, rng: &mut Rng, quads: usize) -> Scene {
    let mut out = Vec::new();
    for x in 0..24 {
        for z in 0..12 {
            for y in 0..2 {
                let key = (x, y, z);
                out.push((key, t.upload_section(key, 0, [layer_of(0, random_quads(rng, 8, 255)), layer_of(1, random_quads(rng, quads, 140))])));
            }
        }
    }
    out
}

#[test]
fn the_ordered_translucent_pass_never_changes_the_picture() {
    let Some((mut r, t)) = setup() else { return };
    if !ordered_available(&t) {
        return;
    }
    let mut rng = Rng(0x0DDB_A11C_AFE5_0007);
    let scene = random_scene(&t, &mut rng);
    let variants = [
        ("cpu all", DrawOptions::default()),
        ("gpu culling, cpu blended", GPU),
        ("gpu ordered", GPU_ORDERED),
        ("gpu ordered, cpu opaque", DrawOptions { gpu_cull: false, ..GPU_ORDERED }),
        ("gpu ordered, no culling", DrawOptions { cull: false, ..GPU_ORDERED }),
        ("gpu ordered, no bucket skip", DrawOptions { bucket_skip: false, ..GPU_ORDERED }),
    ];
    let (mut coloured, mut segments) = (0usize, 0u64);
    for pose in 0..24 {
        let cam = (f64::from(rng.range(-20.0, 200.0)), f64::from(rng.range(-6.0, 30.0)), f64::from(rng.range(10.0, 130.0)));
        let mv = look(rng.range(-3.2, 3.2), rng.range(-1.3, 1.3));
        t.set_draw_options(ALL_OFF);
        let want = world_frame(&mut r, &t, &scene, cam, mv);
        coloured += usize::from(want.rgba.chunks(4).filter(|p| p[0] != 0 || p[1] != 0 || p[2] != 0).count() > 200);
        for (name, opts) in variants {
            t.set_draw_options(opts);
            let got = world_frame(&mut r, &t, &scene, cam, mv);
            let diff = got.rgba.chunks(4).zip(want.rgba.chunks(4)).filter(|(a, b)| a != b).count();
            assert!(diff == 0, "pose {pose} ({cam:?}), {name}: the picture changed ({diff} pixels of {})", got.rgba.len() / 4);
            let f = t.stats().frame;
            // the opaque and the depth-only pass are the unordered culling's, the blended one is the ordered pass' when it is on
            let want_passes = u32::from(opts.gpu_cull) * (1 + u32::from(!opts.gpu_translucent)) + 2 * u32::from(opts.gpu_translucent);
            assert_eq!(f.gpu_passes, want_passes, "{name}: {f:?}");
            if opts.gpu_translucent {
                segments += u64::from(f.gpu_regions);
            }
        }
    }
    assert!(coloured >= 8, "only {coloured} of 24 poses show geometry");
    assert!(segments > 0);
    finish(r, t, "ordered options");
}

#[test]
fn the_ordered_pass_makes_the_commands_of_the_list_in_the_lists_order() {
    let Some((mut r, t)) = setup() else { return };
    t.set_gpu_readback(true);
    if !ordered_available(&t) {
        return;
    }
    let mut rng = Rng(0xC0FF_EE00_0000_0042);
    // 576 sections (more than four workgroups of the scan) in six regions: sorted near to far, the list changes region over and over
    let scene = grid_scene(&t, &mut rng, 5);
    let (mut commands, mut runs, mut multi) = (0usize, 0usize, 0usize);
    for pose in 0..40 {
        let cam = (f64::from(rng.range(-60.0, 400.0)), f64::from(rng.range(-6.0, 30.0)), f64::from(rng.range(-40.0, 230.0)));
        let mv = look(rng.range(-3.2, 3.2), rng.range(-1.3, 1.3));
        let _ = world_frame(&mut r, &t, &scene, cam, mv);
        unsafe { r.device().raw().device_wait_idle() }.expect("wait idle");
        let (_, water) = world_lists(&scene, cam);
        let want = t.reference_ordered(&pass_params(1, false, cam, mv), &water);
        // pass 1 is the depth-only water, pass 2 the blended water: the same list, the same commands
        for pass in [1, 2] {
            let got_segments = t.gpu_commands_ordered(pass);
            let got: Vec<_> = got_segments.iter().flat_map(|(k, c)| c.iter().map(move |c| (*k, *c))).collect();
            assert_eq!(got.len(), want.len(), "pose {pose} ({cam:?}), pass {pass}");
            assert!(got.iter().zip(&want).all(|(a, b)| a.0 == b.0 && a.1 == b.1), "pose {pose} ({cam:?}), pass {pass}: the commands or their order differ");
            commands += got.len();
            runs += got_segments.len();
            multi += got_segments.iter().filter(|(_, c)| c.len() > 1).count();
        }
    }
    assert!(commands > 2000 && runs > 400 && multi > 100, "{commands} commands, {runs} segments, {multi} with more than one command");
    finish(r, t, "ordered commands");
}

#[test]
fn a_ghost_a_stale_handle_and_a_listing_many_times_draw_as_the_cpu_path_does() {
    let Some((mut r, t)) = setup() else { return };
    if !ordered_available(&t) {
        return;
    }
    let mut rng = Rng(0x0BAD_CAFE_1234_5678);
    let scene = random_scene(&t, &mut rng);
    let stale = t.upload_section((20, 0, 0), 0, [None, layer_of(1, random_quads(&mut rng, 4, 140))]);
    t.remove_section((20, 0, 0), stale);
    for pose in 0..12 {
        let cam = (f64::from(rng.range(-20.0, 200.0)), f64::from(rng.range(-6.0, 30.0)), f64::from(rng.range(10.0, 130.0)));
        let mv = look(rng.range(-3.2, 3.2), rng.range(-1.3, 1.3));
        let (_, water) = world_lists(&scene, cam);
        // ghosts (they draw nothing), zeros, a removed section, and every third section listed twice
        let mut list = vec![0, stale[1]];
        for (i, &h) in water.iter().enumerate() {
            if i % 4 == 1 {
                list.push(h | render_vk::terrain::GHOST);
            }
            list.push(h);
            if i % 3 == 0 {
                list.push(h);
            }
        }
        let passes = |list: &Vec<u32>| vec![(pass_params(1, true, cam, mv), list.clone()), (pass_params(1, false, cam, mv), list.clone())];
        t.set_draw_options(ALL_OFF);
        let want = frame(&mut r, &t, passes(&list));
        t.set_draw_options(GPU_ORDERED);
        let got = frame(&mut r, &t, passes(&list));
        let diff = got.rgba.chunks(4).zip(want.rgba.chunks(4)).filter(|(a, b)| a != b).count();
        assert_eq!(t.stats().frame.gpu_passes, 2);
        // (VK11's unordered depth-only pass differs from the CPU path by a few pixels in pose 3, where quads of two sections tie in depth: the ordered
        // pass does not)
        assert!(diff == 0, "pose {pose} ({cam:?}): {diff} pixels differ");
    }
    finish(r, t, "ordered odd lists");
}

#[test]
fn the_ordered_pass_survives_empty_lists_growing_lists_and_regions_that_come_and_go() {
    let Some((mut r, t)) = setup() else { return };
    if !ordered_available(&t) {
        return;
    }
    let mut rng = Rng(0x1357_9BDF_0246_8ACE);
    let cam = (8.0, 8.0, 200.0);
    let mv = look(0.0, 0.0);
    // nothing listed: nothing is drawn, nothing breaks
    let f = frame(&mut r, &t, vec![(pass_params(1, false, cam, mv), vec![])]);
    assert!(f.rgba.chunks(4).all(|p| p[..3] == [0, 0, 0]));
    // lists of growing length (the buffers are made again), checked against the CPU path
    let mut handles: Vec<u32> = Vec::new();
    let (mut seen_many, mut coloured) = (0, false);
    for step in 0..8u32 {
        for _ in 0..(90 * (step + 1)) {
            let i = handles.len() as u32;
            let key = ((i % 12) as i32, ((i / 12) % 16) as i32, (i / 192) as i32);
            handles.push(t.upload_section(key, 0, [None, layer_of(1, random_quads(&mut rng, 2, 120))])[1]);
        }
        let pass = |h: &Vec<u32>| vec![(pass_params(1, false, cam, mv), h.clone())];
        t.set_draw_options(DrawOptions { cull: false, ..GPU_ORDERED });
        let got = frame(&mut r, &t, pass(&handles));
        let listed = t.stats().frame.gpu_listed as usize;
        assert_eq!(listed, handles.len(), "step {step}");
        seen_many = seen_many.max(listed);
        coloured |= got.rgba.chunks(4).any(|p| p[..3] != [0, 0, 0]);
        t.set_draw_options(ALL_OFF);
        let want = frame(&mut r, &t, pass(&handles));
        assert!(got.rgba == want.rgba, "step {step}: the picture changed with {} sections", handles.len());
    }
    assert!(seen_many > 1000 && coloured, "{seen_many} listed, coloured {coloured}");
    finish(r, t, "ordered growth");
}

#[test]
fn a_list_of_more_than_two_hundred_fifty_six_groups_is_scanned_in_chunks_and_keeps_every_command_in_order() {
    let Some((mut r, t)) = setup() else { return };
    t.set_gpu_readback(true);
    if !ordered_available(&t) {
        return;
    }
    // no culling: every listed section makes its command, so the commands are the list, in the list's order, over a scan of 258 groups (the
    // second dispatch's chunks hold two or more group totals each)
    t.set_draw_options(DrawOptions { cull: false, ..GPU_ORDERED });
    let quad = || layer_of(1, axis_quad(2, [4.0, 12.0, 4.0, 12.0, 0.0, 0.0], 8.0, RED_UV, [255, 255, 255, 140]));
    let mut handles = Vec::new();
    for i in 0..33_000u32 {
        let key = ((i % 64) as i32, ((i / 64) % 16) as i32, (i / 1024) as i32);
        handles.push(t.upload_section(key, 0, [None, quad()])[1]);
    }
    // (the first 64 of every 128 reversed: the list is not the order of the table slots)
    for chunk in handles.chunks_mut(128) {
        let half = chunk.len().min(64);
        chunk[..half].reverse();
    }
    let (cam, mv) = ((8.0, 8.0, 600.0), look(0.0, 0.0));
    let params = pass_params(1, false, cam, mv);
    let _ = frame(&mut r, &t, vec![(params.clone(), handles.clone())]);
    unsafe { r.device().raw().device_wait_idle() }.expect("wait idle");
    let want = t.reference_ordered(&params, &handles);
    let segments = t.gpu_commands_ordered(0);
    let got: Vec<_> = segments.iter().flat_map(|(k, c)| c.iter().map(move |c| (*k, *c))).collect();
    assert_eq!(want.len(), handles.len());
    assert_eq!(got.len(), want.len(), "{} segments", segments.len());
    assert!(got.iter().zip(&want).all(|(a, b)| a.0 == b.0 && a.1 == b.1), "the commands or their order differ");
    assert!(segments.len() > 500, "{} segments", segments.len());
    finish(r, t, "ordered long list");
}

#[test]
fn two_translucent_passes_of_one_camera_with_different_lists_each_draw_their_own_sections() {
    let Some((mut r, t)) = setup() else { return };
    if !ordered_available(&t) {
        return;
    }
    let mut rng = Rng(0x2468_ACE0_1357_9BDF);
    let scene = random_scene(&t, &mut rng);
    let mut showing = 0;
    for pose in 0..16 {
        let cam = (f64::from(rng.range(-20.0, 200.0)), f64::from(rng.range(-6.0, 30.0)), f64::from(rng.range(10.0, 130.0)));
        let mv = look(rng.range(-3.2, 3.2), rng.range(-1.3, 1.3));
        let (_, water) = world_lists(&scene, cam);
        let (first, second) = water.split_at(water.len() / 2);
        // (same camera and layer, other sections: the second pass may not draw the first one's commands)
        let passes = || vec![(pass_params(1, false, cam, mv), first.to_vec()), (pass_params(1, false, cam, mv), second.to_vec()), (pass_params(1, false, cam, mv), water.clone())];
        t.set_draw_options(ALL_OFF);
        let want = frame(&mut r, &t, passes());
        t.set_draw_options(GPU_ORDERED);
        let got = frame(&mut r, &t, passes());
        let diff = got.rgba.chunks(4).zip(want.rgba.chunks(4)).filter(|(a, b)| a != b).count();
        assert!(diff == 0, "pose {pose} ({cam:?}): {diff} pixels differ");
        showing += usize::from(want.rgba.chunks(4).filter(|p| p[0] != 0 || p[1] != 0 || p[2] != 0).count() > 200);
    }
    assert!(showing >= 4, "only {showing} of 16 poses show geometry");
    finish(r, t, "ordered two lists");
}

// ---- SOD-10: the solid quads without the alpha test

/// The test atlas' opaque tiles (red, green, blue; the fourth quadrant is transparent).
fn atlas_solid_map() -> render_vk::terrain::solid::SolidMap {
    render_vk::terrain::solid::SolidMap::new(32, 32, &[[0, 0, 16, 16], [16, 0, 16, 16], [0, 16, 16, 16]])
}

/// Random axis-aligned quads of all four tiles (the transparent one discards everything), some with a vertex alpha of 100 (cut-out, no discard), and
/// for a few of them a second quad on the same plane over the same box with another tile or alpha, before or after it: the overlay case of the grass block.
fn mixed_quads(rng: &mut Rng, quads: usize) -> Vec<u32> {
    let uvs = [RED_UV, GREEN_UV, BLUE_UV, CLEAR_UV];
    let mut out = Vec::new();
    for _ in 0..quads {
        let f = rng.int(0, 5) as usize;
        let span = |rng: &mut Rng| {
            let lo = rng.range(1.0, 10.0);
            (lo, lo + rng.range(0.5, 5.0))
        };
        let (x, y, z) = (span(rng), span(rng), span(rng));
        let c = rng.range(1.0, 15.0);
        let b = [x.0, x.1, y.0, y.1, z.0, z.1];
        let alpha = |rng: &mut Rng| if rng.int(0, 3) == 0 { 100 } else { 255 };
        let (a, uv) = (alpha(rng), uvs[rng.int(0, 3) as usize]);
        let mut quad = axis_quad(f, b, c, uv, [255, 255, 255, a]);
        if rng.int(0, 4) == 0 {
            let other = axis_quad(f, b, c, uvs[rng.int(0, 2) as usize], [200, 255, 200, alpha(rng)]);
            if rng.int(0, 1) == 0 {
                quad.extend(other);
            } else {
                quad = [other, quad].concat();
            }
        }
        out.extend(quad);
    }
    out
}

fn mixed_layer(words: &[u32], map: Option<&render_vk::terrain::solid::SolidMap>) -> Option<Arc<render_vk::terrain::CompactLayer>> {
    let n = words.len() / 8;
    Some(Arc::new(render_vk::terrain::vertex::compact_with_map(words, n as i32, 7, true, true, true, true, map)))
}

/// The opaque pass of the scene alone (the water passes make no difference to this test).
fn opaque_frame(r: &mut Renderer, t: &Terrain, scene: &Scene, cam: (f64, f64, f64), mv: [f32; 16], lightmap: [u32; 256]) -> render_vk::Frame {
    let (opaque, _) = world_lists(scene, cam);
    let mut p = pass_params(0, false, cam, mv);
    p.lightmap = lightmap;
    frame(r, t, vec![(p, opaque)])
}

fn solid_split_never_changes_the_picture(gpu: bool) {
    let Some((mut r, t)) = setup() else { return };
    if gpu && !gpu_available(&t) {
        return;
    }
    let mut rng = Rng(0x5011_D5B1_17ED_0010);
    let map = atlas_solid_map();
    // the scene's sections, keyed once; each is uploaded as it always was (every quad alpha tested) and again with the solid quads in their own buckets
    let keys: Vec<(i32, i32, i32)> = [2, 3, 4, 7, 8, 9, 10].iter().flat_map(|&x| (2..5).map(move |z| (x, 0, z))).collect();
    let words: Vec<Vec<u32>> = keys.iter().map(|_| mixed_quads(&mut rng, 60)).collect();
    let upload = |map: Option<&render_vk::terrain::solid::SolidMap>| -> Scene { keys.iter().zip(&words).map(|(&k, w)| (k, t.upload_section(k, 0, [mixed_layer(w, map), None]))).collect() };
    let base = if gpu { GPU } else { DrawOptions::default() };
    let (mut coloured, mut solid_quads, mut quads) = (0usize, 0u32, 0u32);
    for w in &words {
        let l = mixed_layer(w, Some(&map)).expect("a layer");
        solid_quads += l.bucket_quads[render_vk::terrain::vertex::SOLID_FIRST..].iter().sum::<u32>();
        quads += l.quads;
    }
    // (the overlays and the quads that touch a cut-out one drawn before them stay cut-out: some, not all, of the opaque tiles' quads are solid)
    assert!(solid_quads > 100 && solid_quads < quads, "{solid_quads} of {quads} quads solid");
    for pose in 0..24 {
        let cam = (f64::from(rng.range(-20.0, 200.0)), f64::from(rng.range(-6.0, 30.0)), f64::from(rng.range(10.0, 130.0)));
        let mv = look(rng.range(-3.2, 3.2), rng.range(-1.3, 1.3));
        // the original: one alpha tested pass, every quad in the mesher's order inside its facing
        let scene = upload(None);
        t.set_draw_options(DrawOptions { solid_split: false, ..base });
        let want = opaque_frame(&mut r, &t, &scene, cam, mv, [WHITE; 256]);
        coloured += usize::from(want.rgba.chunks(4).filter(|p| p[0] != 0 || p[1] != 0 || p[2] != 0).count() > 200);
        // the split: the solid quads first, without the alpha test
        let scene = upload(Some(&map));
        t.set_draw_options(DrawOptions { solid_split: true, ..base });
        let passes_before = t.stats().total_solid_passes;
        let got = opaque_frame(&mut r, &t, &scene, cam, mv, [WHITE; 256]);
        let diff = got.rgba.chunks(4).zip(want.rgba.chunks(4)).filter(|(a, b)| a != b).count();
        assert!(diff == 0, "pose {pose} ({cam:?}), gpu {gpu}: the split changed {diff} pixels");
        // (the frame is recorded twice, the read-back mid-frame and the end: a solid pass each time)
        assert_eq!(t.stats().total_solid_passes, passes_before + 2, "pose {pose}: a solid pass was drawn");
        // the sections with solid quads, drawn as one pass over all their buckets (the split off): the same picture
        t.set_draw_options(DrawOptions { solid_split: false, ..base });
        let all = opaque_frame(&mut r, &t, &scene, cam, mv, [WHITE; 256]);
        assert!(all.rgba == want.rgba, "pose {pose}: the sections with solid buckets, drawn whole, changed the picture");
        // a lightmap with alpha < 255 could make the alpha test discard a solid quad: the solid pass is refused and the picture stays
        t.set_draw_options(DrawOptions { solid_split: true, ..base });
        let refused = t.stats().total_solid_refused;
        let dim = [0xFEFF_FFFF; 256];
        let got = opaque_frame(&mut r, &t, &scene, cam, mv, dim);
        t.set_draw_options(DrawOptions { solid_split: false, ..base });
        let want_dim = opaque_frame(&mut r, &t, &scene, cam, mv, dim);
        assert!(got.rgba == want_dim.rgba, "pose {pose}: a refused solid pass changed the picture");
        assert_eq!(t.stats().total_solid_refused, refused + 1);
    }
    assert!(coloured >= 8, "only {coloured} of 24 poses show geometry");
    let st = t.stats();
    assert!(st.total_solid_quads > 0 && st.total_solid_quads < st.total_opaque_quads, "{} of {} quads solid", st.total_solid_quads, st.total_opaque_quads);
    finish(r, t, "solid split");
}

#[test]
fn the_solid_split_never_changes_the_picture_on_the_cpu_lists() {
    solid_split_never_changes_the_picture(false);
}

#[test]
fn the_solid_split_never_changes_the_picture_on_the_gpu_lists() {
    solid_split_never_changes_the_picture(true);
}

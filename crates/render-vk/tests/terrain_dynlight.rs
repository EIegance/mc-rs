//! Dynamic lights on the native terrain (GFXFIX-3), offscreen, validation layer on: a light raises the block light of the vertices in the sections its sphere
//! touches to `(level - distance) * 16` and nothing else; with no light, an empty list or a light whose sphere touches nothing the frame is byte for byte what it
//! was. Needs a Vulkan device (Mesa lavapipe on the VMs); skipping works as in `tests/terrain.rs`.

use std::sync::Arc;

use render_vk::terrain::{compact, DynLight, DynLights, Fog, FogMode, PassParams, Terrain};
use render_vk::{PresentWant, Renderer, RendererOptions, VkError};

const W: u32 = 128;
const H: u32 = 96;

fn vulkan_required() -> bool {
    std::env::var("MC_VK_REQUIRE").is_ok_and(|v| v == "1")
        || ["/usr/share/vulkan/icd.d/lvp_icd.json", "/etc/vulkan/icd.d/lvp_icd.json"].iter().any(|p| std::path::Path::new(p).exists())
}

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
    // a red atlas
    let rgba: Vec<u8> = (0..32 * 32).flat_map(|_| [255u8, 0, 0, 255]).collect();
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

/// A lightmap whose red grows with the block light column: 17 * column (row = sky light, ignored).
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

fn params(layer: usize, cam: (f64, f64, f64)) -> PassParams {
    PassParams { layer, depth_only: false, cam, proj: perspective(70.0, W as f32 / H as f32, 0.05, 256.0), model_view: IDENTITY, fog: NO_FOG, alpha_ref: 0.1, lightmap: ramp() }
}

/// A quad in the plane z = `z` facing +z, x and y from `lo` to `hi`, white, block light 0 and sky light 0.
fn quad(lo: f32, hi: f32, z: f32) -> Vec<u32> {
    let v = |x: f32, y: f32| [x.to_bits(), y.to_bits(), z.to_bits(), 0.25f32.to_bits(), 0.25f32.to_bits(), u32::from_le_bytes([255; 4]), 0, 0];
    [[lo, lo], [hi, lo], [hi, hi], [lo, hi]].iter().flat_map(|c| v(c[0], c[1])).collect()
}

fn layer(words: Vec<u32>) -> Option<Arc<render_vk::terrain::CompactLayer>> {
    let n = words.len() / 8;
    Some(Arc::new(compact(&words, n as i32, 7, true, true, true)))
}

fn frame(r: &mut Renderer, t: &Terrain, layer: usize, cam: (f64, f64, f64), handles: &[u32]) -> render_vk::Frame {
    r.clear_color().set([0.0, 0.0, 0.0, 1.0]);
    assert!(r.begin_frame().expect("begin_frame"));
    t.queue_pass(params(layer, cam), handles);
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

fn lights(l: &[DynLight]) -> Option<Arc<DynLights>> {
    Some(Arc::new(DynLights::new(l)))
}

const CAM: (f64, f64, f64) = (8.0, 8.0, 30.0);

/// The red the shader's formula gives at a point the quad's four corners agree on: the interpolated lightmap column of `level * 16`.
fn expect_red(block: f32) -> f32 {
    // lightmap coordinate (block + 8) / 256 over 16 texels, texel centres at (column + 0.5): column = block / 16 on the ramp 17 * column
    (block / 16.0) * 17.0
}

#[test]
fn a_light_raises_the_block_light_of_the_sections_it_touches_and_only_those() {
    let Some((mut r, t)) = setup() else { return };
    let a = t.upload_section((0, 0, 0), 0, [layer(quad(4.0, 12.0, 8.0)), None]);
    // the same quad in a section the light does not reach (x 96..): a camera there sees it unlit
    let far = t.upload_section((6, 0, 0), 0, [layer(quad(4.0, 12.0, 8.0)), None]);
    let dark = frame(&mut r, &t, 0, CAM, &[a[0]]);
    assert_eq!(dark.pixel(W / 2, H / 2)[0], 0, "no light: the block light 0 column of the ramp");
    // a light in the middle of the quad's plane, level 15 (ILLUM-EDGES: lit per pixel, so the centre is at the light, the corners (4, 4, 8 ..) sqrt(32) away)
    t.set_dyn_lights(lights(&[DynLight::point([8.0, 8.0, 8.0], 15.0)]));
    let lit = frame(&mut r, &t, 0, CAM, &[a[0]]);
    let want = expect_red(15.0 * 16.0);
    let got = f32::from(lit.pixel(W / 2, H / 2)[0]);
    assert!((got - want).abs() < 6.0, "the quad's centre is {got}, the formula says {want}");
    assert_eq!(lit.pixel(2, 2), dark.pixel(2, 2), "outside the quad: the clear colour");
    // the section the light's sphere does not touch stays dark in the same frame
    let cam_far = (96.0 + 8.0, 8.0, 30.0);
    let far_frame = frame(&mut r, &t, 0, cam_far, &[far[0]]);
    assert_eq!(far_frame.pixel(W / 2, H / 2)[0], 0, "a section out of the sphere is not lit");
    finish(r, t, "lit");
}

/// LIGHT-HELMET: a cone 16 blocks from the quad, aimed at it, lights the quad by the cone formula (the corners all see the same angle and distance, so the
/// interpolated centre is the corner value); the same cone aimed away leaves the quad dark, and the point light beside it is not changed by the cone block.
#[test]
fn a_cone_lights_what_it_points_at_and_not_what_is_behind_it() {
    use render_vk::terrain::dynlight::{cone_level, Cone};
    let Some((mut r, t)) = setup() else { return };
    let a = t.upload_section((0, 0, 0), 0, [layer(quad(4.0, 12.0, 8.0)), None]);
    let reach = 28.0;
    let at = [8.0, 8.0, 24.0];
    let toward = DynLight { pos: at, level: 1.0, cone: Some(Cone { dir: [0.0, 0.0, -1.0], reach }) };
    t.set_dyn_lights(lights(&[toward]));
    let lit = frame(&mut r, &t, 0, CAM, &[a[0]]);
    // (per pixel: the centre of the quad is on the axis, 16 blocks from the light)
    let centre = cone_level([0.0, 0.0, -16.0], [0.0, 0.0, -1.0], reach);
    assert!(centre > 5.0, "the formula lights the centre: {centre}");
    let want = expect_red(centre * 16.0);
    let got = f32::from(lit.pixel(W / 2, H / 2)[0]);
    assert!((got - want).abs() < 6.0, "the quad's centre is {got}, the cone formula says {want}");
    // aimed the other way: only the glow (1 - 16 < 0) remains, the quad is dark
    t.set_dyn_lights(lights(&[DynLight { cone: Some(Cone { dir: [0.0, 0.0, 1.0], reach }), ..toward }]));
    assert_eq!(frame(&mut r, &t, 0, CAM, &[a[0]]).pixel(W / 2, H / 2)[0], 0, "behind the cone");
    // a cone too short to reach the quad lights nothing either
    t.set_dyn_lights(lights(&[DynLight { cone: Some(Cone { dir: [0.0, 0.0, -1.0], reach: 12.0 }), ..toward }]));
    assert_eq!(frame(&mut r, &t, 0, CAM, &[a[0]]).pixel(W / 2, H / 2)[0], 0, "past the reach");
    finish(r, t, "cone");
}

/// ILLUM-EDGES: the light is worked out per pixel, not per vertex: a light in the middle of a quad whose four corners are equally far from it is brightest in the
/// middle and falls off towards the corners (per vertex the quad was one flat level), the fall-off is the same on both diagonals of the quad (the two
/// triangles of it show no seam), and a cone whose soft edge crosses the quad lights it symmetrically.
#[test]
fn the_light_is_per_pixel_so_a_face_shows_no_triangles() {
    use render_vk::terrain::dynlight::Cone;
    let Some((mut r, t)) = setup() else { return };
    let a = t.upload_section((0, 0, 0), 0, [layer(quad(2.0, 14.0, 8.0)), None]);
    t.set_dyn_lights(lights(&[DynLight::point([8.0, 8.0, 8.0], 15.0)]));
    let lit = frame(&mut r, &t, 0, CAM, &[a[0]]);
    let red = |x: u32, y: u32| i32::from(lit.pixel(x, y)[0]);
    let (cx, cy) = (W / 2, H / 2);
    let (dx, dy) = (14u32, 14u32);
    assert!(red(cx, cy) > red(cx + dx, cy + dy) + 20, "brighter in the middle: {} vs {}", red(cx, cy), red(cx + dx, cy + dy));
    // the four points round the middle are alike, on both diagonals (a quad is two triangles split along one of them)
    let c = [red(cx - dx, cy - dy), red(cx + dx, cy - dy), red(cx - dx, cy + dy), red(cx + dx, cy + dy)];
    for v in c {
        assert!((v - c[0]).abs() <= 12, "the four sides of the quad light alike: {c:?}");
    }
    // a cone aimed at the quad: lit symmetrically about its axis
    let toward = DynLight { pos: [8.0, 8.0, 24.0], level: 1.0, cone: Some(Cone { dir: [0.0, 0.0, -1.0], reach: 28.0 }) };
    t.set_dyn_lights(lights(&[toward]));
    let lit = frame(&mut r, &t, 0, CAM, &[a[0]]);
    let red = |x: u32, y: u32| i32::from(lit.pixel(x, y)[0]);
    let c = [red(cx - dx, cy - dy), red(cx + dx, cy - dy), red(cx - dx, cy + dy), red(cx + dx, cy + dy)];
    // (left and right of the axis alike; the rows differ a little, the pixel grid is not centred on the quad's middle)
    assert!((c[0] - c[1]).abs() <= 14 && (c[2] - c[3]).abs() <= 14, "the cone lights the quad symmetrically: {c:?}");
    assert!(red(cx, cy) > c[0], "brightest on the axis: {} vs {c:?}", red(cx, cy));
    finish(r, t, "per pixel");
}

/// A section next to a lit one that the light does not reach (mask 0) is drawn exactly as without the light, in the same frame, while the lit one changes.
#[test]
fn a_section_the_light_does_not_reach_next_to_a_lit_one_is_unchanged() {
    let Some((mut r, t)) = setup() else { return };
    let a = t.upload_section((0, 0, 0), 0, [layer(quad(4.0, 12.0, 8.0)), None]);
    let b = t.upload_section((1, 0, 0), 0, [layer(quad(4.0, 12.0, 8.0)), None]);
    // (the camera in the middle of the second section's quad, the first one at the left edge of the view)
    let cam = (24.0, 8.0, 30.0);
    let dark = frame(&mut r, &t, 0, cam, &[a[0], b[0]]);
    // level 5 at the middle of the first section reaches 5 blocks: the second starts 8 blocks away
    t.set_dyn_lights(lights(&[DynLight::point([8.0, 8.0, 8.0], 5.0)]));
    let lit = frame(&mut r, &t, 0, cam, &[a[0], b[0]]);
    assert_eq!(lit.pixel(W / 2, H / 2), dark.pixel(W / 2, H / 2), "the second section's quad is as it was");
    // every pixel of the second quad (x 20..28 of the view) matches; the first section's quad did change somewhere
    let changed: Vec<u32> = (0..W).filter(|&x| (0..H).any(|y| lit.pixel(x, y) != dark.pixel(x, y))).collect();
    assert!(!changed.is_empty(), "the light shows in the first section");
    assert!(changed.iter().all(|&x| x < W / 2), "only the left half (the first section) changed: {changed:?}");
    finish(r, t, "neighbour");
}

#[test]
fn no_light_an_empty_list_a_far_light_and_a_light_taken_away_all_give_the_same_frame() {
    let Some((mut r, t)) = setup() else { return };
    let a = t.upload_section((0, 0, 0), 0, [layer(quad(4.0, 12.0, 8.0)), None]);
    let base = frame(&mut r, &t, 0, CAM, &[a[0]]);
    t.set_dyn_lights(lights(&[]));
    assert_eq!(frame(&mut r, &t, 0, CAM, &[a[0]]).rgba, base.rgba, "an empty list");
    // lights whose spheres touch no section of the world (the mask stays zero, the shader loads it and goes on)
    t.set_dyn_lights(lights(&[DynLight::point([900.0, 8.0, 8.0], 15.0), DynLight::point([8.0, 900.0, 8.0], 15.0)]));
    assert_eq!(frame(&mut r, &t, 0, CAM, &[a[0]]).rgba, base.rgba, "far lights");
    // lit, then taken away: the mask of the lit frame must not stay on
    t.set_dyn_lights(lights(&[DynLight::point([8.0, 8.0, 8.0], 15.0)]));
    assert_ne!(frame(&mut r, &t, 0, CAM, &[a[0]]).rgba, base.rgba, "the light shows");
    t.set_dyn_lights(None);
    assert_eq!(frame(&mut r, &t, 0, CAM, &[a[0]]).rgba, base.rgba, "taken away");
    // and a light that moves away: the next frame's mask is rebuilt whole
    t.set_dyn_lights(lights(&[DynLight::point([8.0, 8.0, 8.0], 15.0)]));
    let _ = frame(&mut r, &t, 0, CAM, &[a[0]]);
    t.set_dyn_lights(lights(&[DynLight::point([900.0, 8.0, 8.0], 15.0)]));
    assert_eq!(frame(&mut r, &t, 0, CAM, &[a[0]]).rgba, base.rgba, "a light that moved out of the section");
    finish(r, t, "off");
}

#[test]
fn a_dynamic_light_never_darkens_the_block_light_the_vertices_have() {
    let Some((mut r, t)) = setup() else { return };
    // the quad's own block light is 14 (column 14 of the ramp); a level 2 light next to it gives less and changes nothing
    let v = |x: f32, y: f32| [x.to_bits(), y.to_bits(), 8f32.to_bits(), 0.25f32.to_bits(), 0.25f32.to_bits(), u32::from_le_bytes([255; 4]), 0, 14 * 16];
    let words: Vec<u32> = [[4.0f32, 4.0], [12.0, 4.0], [12.0, 12.0], [4.0, 12.0]].iter().flat_map(|c| v(c[0], c[1])).collect();
    let a = t.upload_section((0, 0, 0), 0, [layer(words), None]);
    let base = frame(&mut r, &t, 0, CAM, &[a[0]]);
    assert!(base.pixel(W / 2, H / 2)[0] > 200);
    t.set_dyn_lights(lights(&[DynLight::point([8.0, 8.0, 8.5], 2.0)]));
    assert_eq!(frame(&mut r, &t, 0, CAM, &[a[0]]).rgba, base.rgba);
    finish(r, t, "max");
}

#[test]
fn the_translucent_pass_and_the_palette_vertex_are_lit_too() {
    let Some((mut r, t)) = setup() else { return };
    let a = t.upload_section((0, 0, 0), 0, [None, layer(quad(4.0, 12.0, 8.0))]);
    t.set_dyn_lights(lights(&[DynLight::point([8.0, 8.0, 8.0], 15.0)]));
    let lit = frame(&mut r, &t, 1, CAM, &[a[1]]);
    // (per pixel: the quad's centre is at the light)
    let want = expect_red(15.0 * 16.0);
    assert!((f32::from(lit.pixel(W / 2, H / 2)[0]) - want).abs() < 6.0, "translucent: {:?}", lit.pixel(W / 2, H / 2));
    // the 16-byte palette vertex goes through the same `place`
    t.set_vertex_palette(true);
    let b = t.upload_section((0, 0, 0), 0, [layer(quad(4.0, 12.0, 8.0)), None]);
    let pal = frame(&mut r, &t, 0, CAM, &[b[0]]);
    assert!((f32::from(pal.pixel(W / 2, H / 2)[0]) - want).abs() < 6.0, "palette: {:?}", pal.pixel(W / 2, H / 2));
    finish(r, t, "layers");
}

#[test]
fn the_stats_count_the_lights_and_the_bytes_written() {
    let Some((mut r, t)) = setup() else { return };
    let a = t.upload_section((0, 0, 0), 0, [layer(quad(4.0, 12.0, 8.0)), None]);
    let _ = frame(&mut r, &t, 0, CAM, &[a[0]]);
    assert_eq!((t.stats().dyn_lights, t.stats().dyn_bytes), (0, 0), "no lights, no bytes");
    t.set_dyn_lights(lights(&[DynLight::point([8.0, 8.0, 8.0], 15.0), DynLight::point([9.0, 8.0, 8.0], 10.0)]));
    let _ = frame(&mut r, &t, 0, CAM, &[a[0]]);
    let s = t.stats();
    assert_eq!(s.dyn_lights, 2);
    assert!(s.dyn_bytes >= 4096 * 4, "{}", s.dyn_bytes);
    finish(r, t, "stats");
}

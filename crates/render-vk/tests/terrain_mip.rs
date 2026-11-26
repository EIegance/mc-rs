//! The terrain atlas with a mip chain and anisotropic filtering (F5), offscreen, validation layer on (0 errors, 0 warnings, leaks at destruction
//! included). Needs a Vulkan device: on the GCP VM that is Mesa lavapipe. Skipping works as in `tests/terrain.rs`.
//!
//! The atlas is 64 x 64 with 16 x 16 tiles: tile A (the origin) and tile B to its right. The tests draw a quad that shows tile A only, near
//! (magnified: the base level, nearest) and far (minified: the chain), and check what the tile edge does with the neighbour's colour.

use std::sync::Arc;

use render_vk::terrain::{compact, AtlasTiles, DrawOptions, Fog, FogMode, PassParams, Terrain, TerrainFilter};
use render_vk::{PresentWant, Renderer, RendererOptions, VkError};

const W: u32 = 128;
const H: u32 = 96;
const WHITE: u32 = 0xFFFF_FFFF;
const ATLAS: u32 = 64;
const TILE: u32 = 16;

fn vulkan_required() -> bool {
    std::env::var("MC_VK_REQUIRE").is_ok_and(|v| v == "1")
        || ["/usr/share/vulkan/icd.d/lvp_icd.json", "/etc/vulkan/icd.d/lvp_icd.json"].iter().any(|p| std::path::Path::new(p).exists())
}

fn renderer() -> Option<Renderer> {
    let options = RendererOptions { validation: std::env::var_os("MC_TEST_NOVAL").is_none(), gpu_timer: false, want: PresentWant::Vsync, hdr: false };
    match Renderer::new_offscreen(W, H, &options) {
        Ok(r) => Some(r),
        Err(e @ (VkError::Load(_) | VkError::NoDevice | VkError::ValidationUnavailable(_) | VkError::Unsupported(_))) => {
            assert!(!vulkan_required(), "Vulkan is required here but unusable: {e}");
            eprintln!("SKIPPED: {e}");
            None
        }
        Err(e) => panic!("renderer: {e}"),
    }
}

/// One level of the atlas: tile A `a` and tile B `b` (RGBA), everything else transparent, `(ATLAS >> level)` texels square.
fn level_image(level: u32, a: [u8; 4], b: [u8; 4]) -> Vec<u8> {
    let size = (ATLAS >> level) as usize;
    let tile = (TILE >> level).max(1) as usize;
    let mut out = vec![0u8; size * size * 4];
    for y in 0..tile {
        for x in 0..tile {
            out[(y * size + x) * 4..][..4].copy_from_slice(&a);
            out[(y * size + tile + x) * 4..][..4].copy_from_slice(&b);
        }
    }
    out
}

const RED: [u8; 4] = [255, 0, 0, 255];
const GREEN: [u8; 4] = [0, 255, 0, 255];
const BLUE: [u8; 4] = [0, 0, 255, 255];

/// A terrain with `filter` and a mipped atlas: the base level of tile A is `base`, every level above it `above`; tile B is green everywhere.
fn setup(filter: TerrainFilter, base: [u8; 4], above: [u8; 4], tile: u32, levels: u32) -> Option<(Renderer, Arc<Terrain>)> {
    setup_tiles(filter, base, above, AtlasTiles { tile, big: Vec::new() }, levels)
}

fn setup_tiles(filter: TerrainFilter, base: [u8; 4], above: [u8; 4], tiles: AtlasTiles, levels: u32) -> Option<(Renderer, Arc<Terrain>)> {
    let mut r = renderer()?;
    let terrain = Arc::new(Terrain::with_filter(r.device().clone(), filter).expect("terrain"));
    r.set_world_pass(terrain.clone());
    let mips: Vec<Vec<u8>> = (1..=levels).map(|k| level_image(k, above, GREEN)).collect();
    terrain.set_atlas_mipped(ATLAS, ATLAS, level_image(0, base, GREEN), tiles, mips);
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

fn params(cam: (f64, f64, f64)) -> PassParams {
    PassParams {
        layer: 0,
        depth_only: false,
        cam,
        proj: perspective(70.0, W as f32 / H as f32, 0.05, 512.0),
        model_view: IDENTITY,
        fog: NO_FOG,
        alpha_ref: 0.1,
        lightmap: [WHITE; 256],
    }
}

/// A quad in the plane z = `z` (x and y from `lo` to `hi`, facing +z) whose uv run over the rectangle `u`, `v` (v grows downwards, y up).
fn uv_quad(lo: f32, hi: f32, z: f32, u: (f32, f32), v: (f32, f32)) -> Vec<u32> {
    let corners = [([lo, lo], [u.0, v.1]), ([hi, lo], [u.1, v.1]), ([hi, hi], [u.1, v.0]), ([lo, hi], [u.0, v.0])];
    corners
        .iter()
        .flat_map(|(p, uv)| [p[0].to_bits(), p[1].to_bits(), z.to_bits(), uv[0].to_bits(), uv[1].to_bits(), u32::from_le_bytes([255; 4]), 0, 0])
        .collect()
}

/// Tile A's uv rectangle, a hair inside (as the stitcher's sprites are: `0.01 / width` in from each edge).
fn tile_a_uv() -> ((f32, f32), (f32, f32)) {
    let inset = 0.01 / ATLAS as f32;
    let top = TILE as f32 / ATLAS as f32;
    ((inset, top - inset), (inset, top - inset))
}

fn frame(r: &mut Renderer, terrain: &Terrain, cam: (f64, f64, f64), handles: &[u32]) -> render_vk::Frame {
    r.clear_color().set([0.0, 0.0, 0.0, 1.0]);
    assert!(r.begin_frame().expect("begin_frame"));
    terrain.queue_pass(params(cam), handles);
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

/// Every pixel that is not the clear colour, as (x, y, rgba).
fn drawn(f: &render_vk::Frame) -> Vec<(u32, u32, [u8; 4])> {
    (0..H).flat_map(|y| (0..W).map(move |x| (x, y))).map(|(x, y)| (x, y, f.pixel(x, y))).filter(|(_, _, p)| p[..3] != [0, 0, 0]).collect()
}

const NEAR_CAM: (f64, f64, f64) = (8.0, 8.0, 14.0);
/// 8 blocks across at distance 180: about 4 pixels, so 16 texels become about 4 pixels: level 2.
const FAR_CAM: (f64, f64, f64) = (8.0, 8.0, 188.0);

const MIPPED: TerrainFilter = TerrainFilter { mip_levels: 4, anisotropy: 16 };

fn quad_section(t: &Terrain) -> u32 {
    let (u, v) = tile_a_uv();
    let words = uv_quad(4.0, 12.0, 8.0, u, v);
    let n = words.len() / 8;
    t.upload_section((0, 0, 0), 0, [Some(Arc::new(compact(&words, n as i32, 7, true, true, true))), None])[0]
}

#[test]
fn close_up_is_the_base_level_nearest_and_far_away_is_the_chain() {
    // the base level of tile A is red, every level above it blue
    let Some((mut r, t)) = setup(MIPPED, RED, BLUE, TILE, 4) else { return };
    let h = quad_section(&t);
    // close: 8 blocks at distance 6 fill the frame; 16 texels over more than 100 pixels is magnification: red, whatever the chain holds
    let f = frame(&mut r, &t, NEAR_CAM, &[h]);
    let px = drawn(&f);
    assert!(px.len() > 2000, "{} pixels", px.len());
    assert!(px.iter().all(|(_, _, p)| p[..3] == [255, 0, 0]), "magnified: only the base level: {:?}", px.iter().find(|(_, _, p)| p[..3] != [255, 0, 0]));
    // far: about 4 pixels for 16 texels: the blue levels
    let f = frame(&mut r, &t, FAR_CAM, &[h]);
    let px = drawn(&f);
    assert!(!px.is_empty(), "the far quad draws something");
    assert!(px.iter().all(|(_, _, p)| p[0] < 40 && p[2] > 200), "minified: the chain's blue, not the base red: {px:?}");
    finish(r, t, "levels");
}

/// The greatest green (tile B's colour) and the least red over the far quad seen from eight camera positions a tenth of a block apart (the
/// pixel centres fall on other texels of the tile each time, some of them near its edge).
fn far_green_and_red(r: &mut Renderer, t: &Terrain, h: u32) -> (u8, u8) {
    let (mut green, mut red) = (0u8, 255u8);
    for i in 0..8 {
        let f = frame(r, t, (FAR_CAM.0 + f64::from(i) * 0.11, FAR_CAM.1 + f64::from(i % 3) * 0.07, FAR_CAM.2), &[h]);
        let px = drawn(&f);
        assert!(px.len() >= 4, "{} pixels at offset {i}", px.len());
        for (_, _, p) in px {
            green = green.max(p[1]);
            red = red.min(p[0]);
        }
    }
    (green, red)
}

#[test]
fn the_tile_edge_keeps_the_neighbours_colour_out_of_the_far_quad() {
    // every level of tile A is red, tile B green: whatever the level, a far quad of tile A is pure red, if nothing bleeds
    let Some((mut r, t)) = setup(MIPPED, RED, RED, TILE, 4) else { return };
    let h = quad_section(&t);
    let (green, red) = far_green_and_red(&mut r, &t, h);
    assert!(green <= 4 && red >= 250, "green {green}, red {red}: tile B bled into the quad");
    finish(r, t, "clamped");
}

#[test]
fn without_the_tile_clamp_the_far_quad_bleeds_so_the_test_above_can_fail() {
    // the same atlas with tile 0 (the sprites differ in size: no clamp): the bilinear footprint at the quad's edge reads tile B
    let Some((mut r, t)) = setup(MIPPED, RED, RED, 0, 4) else { return };
    let h = quad_section(&t);
    let (green, _) = far_green_and_red(&mut r, &t, h);
    assert!(green > 20, "an edge pixel shows the neighbour's green: {green}");
    finish(r, t, "unclamped");
}

/// An atlas whose sprite at the origin is 32 x 32: its left half (the cell x 0..16) is red and its right half blue at every level, the rest green.
fn big_sprite_levels(level: u32) -> Vec<u8> {
    let size = (ATLAS >> level) as usize;
    let edge = (32 >> level).max(1) as usize;
    let mut out = vec![0u8; size * size * 4];
    for y in 0..size {
        for x in 0..size {
            let c = if x < edge / 2 && y < edge { RED } else if x < edge && y < edge { BLUE } else { GREEN };
            out[(y * size + x) * 4..][..4].copy_from_slice(&c);
        }
    }
    out
}

/// The most blue-and-red mixed pixel (the smaller of the two channels) of the far quad over the whole 32 x 32 sprite.
fn far_purple(tiles: AtlasTiles) -> Option<u8> {
    let mut r = renderer()?;
    let t = Arc::new(Terrain::with_filter(r.device().clone(), MIPPED).expect("terrain"));
    r.set_world_pass(t.clone());
    t.set_atlas_mipped(ATLAS, ATLAS, big_sprite_levels(0), tiles, (1..=4).map(big_sprite_levels).collect());
    let inset = 0.01 / ATLAS as f32;
    let top = 32.0 / ATLAS as f32 - inset;
    let words = uv_quad(4.0, 12.0, 8.0, (inset, top), (inset, top));
    let n = words.len() / 8;
    let h = t.upload_section((0, 0, 0), 0, [Some(Arc::new(compact(&words, n as i32, 7, true, true, true))), None])[0];
    let mut purple = 0u8;
    for i in 0..8 {
        let f = frame(&mut r, &t, (FAR_CAM.0 + f64::from(i) * 0.11, FAR_CAM.1, FAR_CAM.2), &[h]);
        for (_, _, p) in drawn(&f) {
            purple = purple.max(p[0].min(p[2]));
        }
    }
    finish(r, t, "big sprite");
    Some(purple)
}

#[test]
fn a_big_sprite_is_clamped_to_its_own_edge_not_to_the_cells_inside_it() {
    // listed as a 32 x 32 sprite: far away its two halves blend where they meet (red + blue = purple pixels)
    let Some(listed) = far_purple(AtlasTiles { tile: TILE, big: vec![[0, 0, 32]] }) else { return };
    assert!(listed > 40, "the halves blend: {listed}");
    // not listed: the shader takes it for four 16 x 16 tiles and clamps at the line between the halves, so they never blend
    let unlisted = far_purple(AtlasTiles { tile: TILE, big: Vec::new() }).unwrap();
    assert!(unlisted < 12, "clamped at the inner cell border: {unlisted}");
}

#[test]
fn an_animated_sprites_levels_can_be_replaced_and_the_far_quad_follows() {
    let Some((mut r, t)) = setup(MIPPED, RED, BLUE, TILE, 4) else { return };
    let h = quad_section(&t);
    let f = frame(&mut r, &t, FAR_CAM, &[h]);
    assert!(drawn(&f).iter().all(|(_, _, p)| p[2] > 200), "blue first");
    // the next frame of the sprite: base level and every level of tile A green
    t.atlas_region(0, 0, TILE, TILE, GREEN.repeat((TILE * TILE) as usize));
    for k in 1..=4u32 {
        let n = (TILE >> k).max(1);
        t.atlas_mip_region(k, 0, 0, n, n, GREEN.repeat((n * n) as usize));
    }
    let f = frame(&mut r, &t, FAR_CAM, &[h]);
    let px = drawn(&f);
    assert!(!px.is_empty() && px.iter().all(|(_, _, p)| p[1] > 200 && p[2] < 40), "green after the update: {px:?}");
    // a whole new atlas of the same size and levels replaces the image's contents too
    t.set_atlas_mipped(ATLAS, ATLAS, level_image(0, RED, GREEN), AtlasTiles { tile: TILE, big: Vec::new() }, (1..=4).map(|k| level_image(k, RED, GREEN)).collect());
    let f = frame(&mut r, &t, FAR_CAM, &[h]);
    assert!(drawn(&f).iter().all(|(_, _, p)| p[0] > 200), "red after the new atlas");
    finish(r, t, "update");
}

#[test]
fn a_plain_terrain_ignores_a_chain_and_keeps_the_nearest_look() {
    // the default filter: one level, nearest. Far away the quad shows the base level (red) whatever the caller sends above it
    let Some((mut r, t)) = setup(TerrainFilter::default(), RED, BLUE, TILE, 0) else { return };
    assert_eq!((t.wanted_mip_levels(), t.anisotropy_in_use()), (0, 1.0));
    let h = quad_section(&t);
    let f = frame(&mut r, &t, FAR_CAM, &[h]);
    let px = drawn(&f);
    assert!(!px.is_empty() && px.iter().all(|(_, _, p)| p[..3] == [255, 0, 0]), "{px:?}");
    finish(r, t, "plain");
}

#[test]
fn the_anisotropy_is_the_requested_one_capped_by_the_device() {
    let Some(r) = renderer() else { return };
    let limit = r.device().max_anisotropy();
    assert!(limit >= 1.0);
    let t16 = Terrain::with_filter(r.device().clone(), TerrainFilter { mip_levels: 2, anisotropy: 16 }).expect("terrain");
    assert_eq!(t16.anisotropy_in_use(), 16.0, "the shader's taps, the device's limit ({limit}) does not matter");
    let t2 = Terrain::with_filter(r.device().clone(), TerrainFilter { mip_levels: 2, anisotropy: 2 }).expect("terrain");
    assert_eq!(t2.anisotropy_in_use(), 2.0);
    // anisotropic filtering needs levels to act on: with none the sampler is the plain nearest one
    let plain = Terrain::with_filter(r.device().clone(), TerrainFilter { mip_levels: 0, anisotropy: 16 }).expect("terrain");
    assert_eq!(plain.anisotropy_in_use(), 1.0);
    let counters = r.device().instance().counters();
    drop((t16, t2, plain));
    drop(r);
    assert_eq!((counters.errors(), counters.warnings()), (0, 0), "{:?}", counters.messages());
}

#[test]
fn the_draw_options_do_not_matter_to_the_filter() {
    // (a smoke test for the CPU draw lists: the same far quad)
    let Some((mut r, t)) = setup(MIPPED, RED, BLUE, TILE, 4) else { return };
    t.set_draw_options(DrawOptions { gpu_cull: false, ..t.draw_options() });
    let h = quad_section(&t);
    let f = frame(&mut r, &t, FAR_CAM, &[h]);
    assert!(drawn(&f).iter().all(|(_, _, p)| p[2] > 200));
    finish(r, t, "cpu lists");
}

/// A tile A whose base level is red on the left half and blue on the right (every level above: the same split), tile B green.
fn split_levels(level: u32) -> Vec<u8> {
    let size = (ATLAS >> level) as usize;
    let tile = (TILE >> level).max(1) as usize;
    let mut out = level_image(level, GREEN, GREEN);
    for y in 0..tile {
        for x in 0..tile {
            let c = if x < tile / 2 { RED } else { BLUE };
            out[(y * size + x) * 4..][..4].copy_from_slice(&c);
        }
    }
    out
}

#[test]
fn close_up_the_texels_stay_square_nearest_magnification_never_blends() {
    let Some(mut r) = renderer() else { return };
    let t = Arc::new(Terrain::with_filter(r.device().clone(), MIPPED).expect("terrain"));
    r.set_world_pass(t.clone());
    t.set_atlas_mipped(ATLAS, ATLAS, split_levels(0), AtlasTiles { tile: TILE, big: Vec::new() }, (1..=4).map(split_levels).collect());
    let h = quad_section(&t);
    let f = frame(&mut r, &t, NEAR_CAM, &[h]);
    let px = drawn(&f);
    assert!(px.iter().any(|(_, _, p)| p[0] > 200) && px.iter().any(|(_, _, p)| p[2] > 200), "both halves are on screen");
    // linear magnification would blend the halves over a texel's width (about 6 pixels here); nearest has a hard edge
    assert!(px.iter().all(|(_, _, p)| p[0].min(p[2]) < 6), "a blended pixel: {:?}", px.iter().find(|(_, _, p)| p[0].min(p[2]) >= 6));
    finish(r, t, "nearest");
}

#[test]
fn a_new_atlas_of_the_same_size_but_fewer_levels_is_a_new_image() {
    let Some((mut r, t)) = setup(MIPPED, RED, BLUE, TILE, 4) else { return };
    let h = quad_section(&t);
    let f = frame(&mut r, &t, FAR_CAM, &[h]);
    assert!(drawn(&f).iter().all(|(_, _, p)| p[2] > 200), "the blue chain first");
    // two levels now: the quad's level (2 to 3) is the last one, red; a reused image would still have the old blue level 3
    t.set_atlas_mipped(ATLAS, ATLAS, level_image(0, RED, GREEN), AtlasTiles { tile: TILE, big: Vec::new() }, (1..=2).map(|k| level_image(k, RED, GREEN)).collect());
    let f = frame(&mut r, &t, FAR_CAM, &[h]);
    let px = drawn(&f);
    assert!(!px.is_empty() && px.iter().all(|(_, _, p)| p[0] > 200 && p[2] < 40), "{px:?}");
    finish(r, t, "fewer levels");
}

/// A floor 16 blocks wide and 50 deep seen from half a block above it, its texture stretched 20 times more along the depth than across: every texel
/// of level `k` of the atlas has its own colour, so the picture says which level each pixel read.
fn floor_pixels(filter: TerrainFilter) -> Option<(Vec<[u8; 4]>, f32)> {
    let mut r = renderer()?;
    let t = Arc::new(Terrain::with_filter(r.device().clone(), filter).expect("terrain"));
    r.set_world_pass(t.clone());
    let colours = [RED, GREEN, BLUE, [255, 255, 255, 255], [255, 255, 0, 255]];
    let uniform = |k: u32| -> Vec<u8> { colours[k as usize].repeat(((ATLAS >> k) * (ATLAS >> k)) as usize) };
    t.set_atlas_mipped(ATLAS, ATLAS, uniform(0), AtlasTiles::default(), (1..=4).map(uniform).collect());
    let (x0, x1, near, far, y) = (0.0f32, 16.0f32, 20.0f32, -30.0f32, 8.0f32);
    let corner = |x: f32, z: f32, u: f32, v: f32| [x.to_bits(), y.to_bits(), z.to_bits(), u.to_bits(), v.to_bits(), u32::from_le_bytes([255; 4]), 0, 0];
    let words: Vec<u32> = [corner(x0, near, 0.0, 0.0), corner(x1, near, 1.0, 0.0), corner(x1, far, 1.0, 64.0), corner(x0, far, 0.0, 64.0)].concat();
    let n = words.len() / 8;
    let h = t.upload_section((0, 0, 0), 0, [Some(Arc::new(compact(&words, n as i32, 7, true, true, true))), None])[0];
    let f = frame(&mut r, &t, (8.0, 8.5, 22.0), &[h]);
    let pixels: Vec<[u8; 4]> = (0..H).flat_map(|y| (0..W).map(move |x| (x, y))).map(|(x, y)| f.pixel(x, y)).collect();
    let used = t.anisotropy_in_use();
    finish(r, t, "floor");
    Some((pixels, used))
}

#[test]
fn anisotropic_filtering_reads_a_finer_level_along_a_floor_than_the_plain_chain() {
    let Some((plain, one)) = floor_pixels(TerrainFilter { mip_levels: 4, anisotropy: 0 }) else { return };
    let (aniso, used) = floor_pixels(TerrainFilter { mip_levels: 4, anisotropy: 16 }).unwrap();
    assert_eq!(one, 1.0);
    if used <= 1.0 {
        eprintln!("SKIPPED: the device has no anisotropic filtering");
        return;
    }
    let lit = |px: &[[u8; 4]]| px.iter().filter(|p| p[..3] != [0, 0, 0]).count();
    assert!(lit(&plain) > 1500 && lit(&aniso) > 1500, "the floor is on screen: {} and {} pixels", lit(&plain), lit(&aniso));
    let levels_seen = |px: &[[u8; 4]]| {
        let mut v: Vec<[u8; 3]> = px.iter().filter(|p| p[..3] != [0, 0, 0]).map(|p| [p[0] / 64, p[1] / 64, p[2] / 64]).collect();
        v.sort_unstable();
        v.dedup();
        v.len()
    };
    assert!(levels_seen(&plain) > 2, "the picture should show several levels: {}", levels_seen(&plain));
    let differ = plain.iter().zip(&aniso).filter(|(a, b)| a != b).count();
    if differ == 0 && std::env::var_os("MC_TEST_REAL_GPU").is_none() {
        // (Mesa's lavapipe, the VMs' software device, reports the feature but filters isotropically: the sampler's fields are tested in the
        // renderer's unit tests; this picture check runs on a real GPU, `MC_TEST_REAL_GPU=1`)
        eprintln!("SKIPPED: the software device does not filter anisotropically");
        return;
    }
    assert!(differ > 150, "only {differ} pixels differ with {used}x anisotropic filtering");
    // the plain chain reads one level for the whole footprint, the one its long axis picks; with anisotropic filtering the pixels near the camera take a
    // finer one: more pixels in the colours of the two finest levels (red, green), none of the blends is counted
    let fine = |px: &[[u8; 4]]| px.iter().filter(|p| (p[0] > 150 && p[1] < 100 && p[2] < 100) || (p[1] > 150 && p[0] < 100 && p[2] < 100)).count();
    eprintln!("fine-level pixels: {} with anisotropy, {} without", fine(&aniso), fine(&plain));
    assert!(fine(&aniso) > fine(&plain), "finer levels (red, green) in {} pixels with anisotropy, {} without", fine(&aniso), fine(&plain));
}

/// The two frames after a switch (every pixel) and the sampler's anisotropy.
type Switched = (Vec<[u8; 4]>, Vec<[u8; 4]>, f32);

/// LIVE-GFX: the floor scene of `floor_pixels`, started with the filter `first`, then switched to `then` while the terrain runs (`Terrain::set_filter`,
/// and the atlas fed again when the number of levels changed, as the client does). The picture of the frame after the switch, and of the one after that.
fn floor_pixels_switched(first: TerrainFilter, then: TerrainFilter) -> Option<Switched> {
    let mut r = renderer()?;
    let t = Arc::new(Terrain::with_filter(r.device().clone(), first).expect("terrain"));
    r.set_world_pass(t.clone());
    let colours = [RED, GREEN, BLUE, [255, 255, 255, 255], [255, 255, 0, 255]];
    let uniform = |k: u32| -> Vec<u8> { colours[k as usize].repeat(((ATLAS >> k) * (ATLAS >> k)) as usize) };
    let feed = |t: &Terrain, levels: u32| t.set_atlas_mipped(ATLAS, ATLAS, uniform(0), AtlasTiles::default(), (1..=levels).map(uniform).collect());
    feed(&t, first.mip_levels);
    let (x0, x1, near, far, y) = (0.0f32, 16.0f32, 20.0f32, -30.0f32, 8.0f32);
    let corner = |x: f32, z: f32, u: f32, v: f32| [x.to_bits(), y.to_bits(), z.to_bits(), u.to_bits(), v.to_bits(), u32::from_le_bytes([255; 4]), 0, 0];
    let words: Vec<u32> = [corner(x0, near, 0.0, 0.0), corner(x1, near, 1.0, 0.0), corner(x1, far, 1.0, 64.0), corner(x0, far, 0.0, 64.0)].concat();
    let n = words.len() / 8;
    let h = t.upload_section((0, 0, 0), 0, [Some(Arc::new(compact(&words, n as i32, 7, true, true, true))), None])[0];
    let pixels = |f: &render_vk::Frame| -> Vec<[u8; 4]> { (0..H).flat_map(|y| (0..W).map(move |x| (x, y))).map(|(x, y)| f.pixel(x, y)).collect() };
    let _before = frame(&mut r, &t, (8.0, 8.5, 22.0), &[h]);
    assert_eq!(t.set_filter(then), first != then);
    assert_eq!(t.wanted_mip_levels(), then.mip_levels, "the levels the client is asked for change at once");
    if first.mip_levels != then.mip_levels {
        feed(&t, then.mip_levels);
    }
    let a = pixels(&frame(&mut r, &t, (8.0, 8.5, 22.0), &[h]));
    let b = pixels(&frame(&mut r, &t, (8.0, 8.5, 22.0), &[h]));
    let used = t.anisotropy_in_use();
    finish(r, t, "switched");
    Some((a, b, used))
}

#[test]
fn a_filter_switched_while_the_terrain_runs_draws_what_a_fresh_start_with_it_draws() {
    let off = TerrainFilter::default();
    let two = TerrainFilter { mip_levels: 2, anisotropy: 4 };
    let cases = [
        ("off to the chain", off, MIPPED),
        ("the chain to off", MIPPED, off),
        ("only the anisotropy", MIPPED, TerrainFilter { mip_levels: 4, anisotropy: 0 }),
        ("fewer levels", MIPPED, two),
        ("more levels", two, MIPPED),
    ];
    for (what, first, then) in cases {
        let Some((a, b, used)) = floor_pixels_switched(first, then) else { return };
        // (a fresh start: the same scene started with `then`, the atlas fed with its levels)
        let (fresh, _, fresh_used) = floor_pixels_switched(then, then).unwrap();
        assert_eq!(used, fresh_used, "{what}: the sampler's anisotropy");
        assert!(a == fresh, "{what}: the first frame after the switch differs from a fresh start in {} pixels", a.iter().zip(&fresh).filter(|(x, y)| x != y).count());
        assert!(b == fresh, "{what}: the second frame after the switch differs from a fresh start");
    }
}

// ---- AF seams: a floor of one-block quads that all show tile A (red), the rest of the atlas is green --------------------------------------------

/// The 64 x 64 atlas of the seam tests: tile A (the origin) red, everything else opaque green, at every level.
fn seam_level(level: u32) -> Vec<u8> {
    let size = (ATLAS >> level) as usize;
    let tile = (TILE >> level).max(1) as usize;
    let mut out = vec![0u8; size * size * 4];
    for y in 0..size {
        for x in 0..size {
            out[(y * size + x) * 4..][..4].copy_from_slice(if x < tile && y < tile { &RED } else { &GREEN });
        }
    }
    out
}

/// A floor of 16 x 50 quads of one block, each with tile A's uv rectangle, seen from `cam` (the floor is at y = 8; with `ceiling` the quads face down, for a
/// camera below it). The atlas is `level(k)` for the levels 0..=4. Returns every pixel of the frame and the anisotropy the sampler uses.
fn seam_pixels(filter: TerrainFilter, cam: (f64, f64, f64), tiles: AtlasTiles, level: fn(u32) -> Vec<u8>, ceiling: bool) -> Option<(Vec<[u8; 4]>, f32)> {
    let mut r = renderer()?;
    let t = Arc::new(Terrain::with_filter(r.device().clone(), filter).expect("terrain"));
    r.set_world_pass(t.clone());
    t.set_atlas_mipped(ATLAS, ATLAS, level(0), tiles, (1..=4).map(level).collect());
    let ((u0, u1), (v0, v1)) = tile_a_uv();
    let y = 8.0f32;
    let mut words: Vec<u32> = Vec::new();
    for xi in 0..16 {
        for zi in -30..20 {
            let (x0, x1, z0, z1) = (xi as f32, xi as f32 + 1.0, zi as f32, zi as f32 + 1.0);
            let c = |x: f32, z: f32, u: f32, v: f32| [x.to_bits(), y.to_bits(), z.to_bits(), u.to_bits(), v.to_bits(), u32::from_le_bytes([255; 4]), 0, 0];
            let quad = [c(x0, z1, u0, v0), c(x1, z1, u1, v0), c(x1, z0, u1, v1), c(x0, z0, u0, v1)];
            if ceiling {
                words.extend(quad.iter().rev().flatten());
            } else {
                words.extend(quad.iter().flatten());
            }
        }
    }
    let n = words.len() / 8;
    let h = t.upload_section((0, 0, 0), 0, [Some(Arc::new(compact(&words, n as i32, 7, true, true, true))), None])[0];
    let f = frame(&mut r, &t, cam, &[h]);
    let pixels = (0..H).flat_map(|py| (0..W).map(move |px| (px, py))).map(|(px, py)| f.pixel(px, py)).collect();
    let used = t.anisotropy_in_use();
    finish(r, t, "seam floor");
    Some((pixels, used))
}

/// The seam floor of tile A red in a green atlas (`seam_level`). Returns the greatest green over the frame (green is a neighbour's colour bleeding in:
/// every quad shows red only), the number of red pixels and the anisotropy the sampler uses.
fn seam_floor(filter: TerrainFilter, cam: (f64, f64, f64), tiles: AtlasTiles) -> Option<(u8, usize, f32)> {
    let (pixels, used) = seam_pixels(filter, cam, tiles, seam_level, false)?;
    let (mut green, mut red) = (0u8, 0usize);
    for p in pixels.iter().filter(|p| p[..3] != [0, 0, 0]) {
        green = green.max(p[1]);
        if p[0] > 128 {
            red += 1;
        }
    }
    Some((green, red, used))
}

#[test]
fn a_floor_of_one_tile_shows_no_neighbour_at_any_anisotropy() {
    let cams = [(8.0, 8.5, 22.0), (8.3, 9.2, 21.7), (12.7, 10.0, 25.0), (7.4, 8.8, 23.0)];
    let mut all = Vec::new();
    for aniso in [0, 2, 4, 8, 16] {
        let filter = TerrainFilter { mip_levels: 4, anisotropy: aniso };
        let mut worst = 0u8;
        for cam in cams {
            let Some((green, red, used)) = seam_floor(filter, cam, AtlasTiles { tile: TILE, big: Vec::new() }) else { return };
            eprintln!("aniso {aniso} (device {used}) cam {cam:?}: green {green} red-pixels {red}");
            assert!(red > 300, "the floor is on screen: {red}");
            worst = worst.max(green);
        }
        all.push((aniso, worst));
    }
    eprintln!("worst green per anisotropy: {all:?}");
    for (aniso, worst) in all {
        assert!(worst <= 4, "anisotropy {aniso}: the neighbouring tile bleeds in (green {worst})");
    }
}

// ---- AF-2: cut-outs keep the shape of the plain chain; the seams between blocks stay clean looking up ------------------------------------------------

/// The cut-out atlas: tile A is red where `(5 x + 3 y) % 11 == 0` (the glints of a glass pane: single texels, some in the border columns) and transparent
/// (alpha 0, red underneath) elsewhere, tile B opaque green; each level is the 2 x 2 mean of the one before, its alpha scaled up eightfold (the client's
/// chain scales the alpha so that the glints survive the alpha test at the coarse levels).
fn cut_level(level: u32) -> Vec<u8> {
    if level == 0 {
        let mut out = vec![0u8; (ATLAS * ATLAS * 4) as usize];
        for y in 0..ATLAS as usize {
            for x in 0..ATLAS as usize {
                let texel = if x < TILE as usize && y < TILE as usize {
                    if (5 * x + 3 * y) % 11 == 0 { RED } else { [255, 0, 0, 0] }
                } else {
                    GREEN
                };
                out[(y * ATLAS as usize + x) * 4..][..4].copy_from_slice(&texel);
            }
        }
        return out;
    }
    let prev = cut_level(level - 1);
    let (size, from) = ((ATLAS >> level) as usize, (ATLAS >> (level - 1)) as usize);
    let mut out = vec![0u8; size * size * 4];
    for y in 0..size {
        for x in 0..size {
            for c in 0..4 {
                let sum: u32 = [(0, 0), (1, 0), (0, 1), (1, 1)].iter().map(|(dx, dy)| u32::from(prev[((2 * y + dy) * from + 2 * x + dx) * 4 + c])).sum();
                out[(y * size + x) * 4 + c] = (sum / 4) as u8;
            }
        }
    }
    for texel in out.as_chunks_mut::<4>().0.iter_mut().filter(|t| t[1] == 0 && t[3] > 0) {
        texel[3] = (u32::from(texel[3]) * 8).min(255) as u8;
    }
    out
}

#[test]
fn a_cutout_floor_has_the_plain_chains_shape_at_any_anisotropy() {
    // floors seen from above and ceilings from below, at grazing angles: the alpha test cuts the shape, so the pixels that are drawn must be the plain
    // chain's, not the smear that the average of the taps' alpha makes (a tenth of the taps is enough to pass the test)
    let cams = [((8.0, 8.5, 22.0), false), ((8.3, 9.2, 21.7), false), ((7.4, 8.8, 23.0), false), ((8.0, 7.5, 22.0), true), ((8.3, 6.8, 21.7), true), ((12.7, 7.2, 25.0), true)];
    let tiles = || AtlasTiles { tile: TILE, big: Vec::new() };
    let drawn = |px: &[[u8; 4]]| -> Vec<bool> { px.iter().map(|p| p[..3] != [0, 0, 0]).collect() };
    for (cam, ceiling) in cams {
        let Some((plain, _)) = seam_pixels(TerrainFilter { mip_levels: 4, anisotropy: 0 }, cam, tiles(), cut_level, ceiling) else { return };
        let plain_mask = drawn(&plain);
        let covered = plain_mask.iter().filter(|d| **d).count();
        assert!(covered > 100, "the cut-out is on screen from {cam:?}: {covered} pixels");
        for aniso in [2, 4, 8, 16] {
            let (px, used) = seam_pixels(TerrainFilter { mip_levels: 4, anisotropy: aniso }, cam, tiles(), cut_level, ceiling).unwrap();
            let mask = drawn(&px);
            let differ = mask.iter().zip(&plain_mask).filter(|(a, b)| a != b).count();
            eprintln!("cut-out {cam:?} ceiling {ceiling} aniso {aniso} (device {used}): {covered} pixels, {differ} differ from the plain chain");
            assert_eq!(differ, 0, "anisotropy {aniso} from {cam:?} (ceiling {ceiling}): the shape of the cut-out differs from the plain chain in {differ} pixels");
            // (never the neighbour's green: every tap of the colour stays in tile A)
            let green = px.iter().filter(|p| p[..3] != [0, 0, 0]).map(|p| p[1]).max().unwrap_or(0);
            assert!(green <= 4, "anisotropy {aniso} from {cam:?}: the neighbouring tile bleeds into the cut-out (green {green})");
        }
    }
}

#[test]
fn an_opaque_ceiling_shows_no_neighbour_at_any_anisotropy_looking_up() {
    for cam in [(8.0, 7.5, 22.0), (8.3, 6.8, 21.7), (12.7, 7.2, 25.0)] {
        for aniso in [0, 2, 4, 8, 16] {
            let Some((pixels, _)) = seam_pixels(TerrainFilter { mip_levels: 4, anisotropy: aniso }, cam, AtlasTiles { tile: TILE, big: Vec::new() }, seam_level, true) else { return };
            let lit: Vec<&[u8; 4]> = pixels.iter().filter(|p| p[..3] != [0, 0, 0]).collect();
            assert!(lit.len() > 300, "the ceiling is on screen from {cam:?}: {} pixels", lit.len());
            let worst = lit.iter().map(|p| p[1]).max().unwrap();
            assert!(worst <= 4, "anisotropy {aniso} from {cam:?}: the neighbouring tile bleeds in looking up (green {worst})");
        }
    }
}

/// Tile A: red, its top row (row 0 of every level) transparent: the border of a cactus' top, a pane's edge. Tile B green.
fn bordered_level(level: u32) -> Vec<u8> {
    let mut out = level_image(level, RED, GREEN);
    for x in 0..(TILE >> level).max(1) as usize {
        out[x * 4..][..4].copy_from_slice(&[255, 0, 0, 0]);
    }
    out
}

#[test]
fn a_cutouts_transparent_border_row_stays_transparent_between_two_levels() {
    // a quad that shows only the upper half of the top (transparent) row of tile A, far enough for a lod between 0 and 2: every pixel must be cut. One
    // lookup for both levels clamped to the coarser level's margin read the finer level on the boundary between the border and the first opaque row
    // (half alpha: drawn), so the rim of a sprite showed where the original discards it
    for aniso in [0, 16] {
        for dist in [58.0, 66.0, 80.0, 100.0, 130.0] {
            let Some(mut r) = renderer() else { return };
            let t = Arc::new(Terrain::with_filter(r.device().clone(), TerrainFilter { mip_levels: 4, anisotropy: aniso }).expect("terrain"));
            r.set_world_pass(t.clone());
            t.set_atlas_mipped(ATLAS, ATLAS, bordered_level(0), AtlasTiles { tile: TILE, big: Vec::new() }, (1..=4).map(bordered_level).collect());
            let inset = 0.01 / ATLAS as f32;
            let words = uv_quad(4.0, 12.0, 8.0, (inset, TILE as f32 / ATLAS as f32 - inset), (inset, 0.5 / ATLAS as f32));
            let h = t.upload_section((0, 0, 0), 0, [Some(Arc::new(compact(&words, 4, 7, true, true, true))), None])[0];
            let mut seen = 0;
            for i in 0..4 {
                let f = frame(&mut r, &t, (8.0 + f64::from(i) * 0.13, 8.0 + f64::from(i % 2) * 0.09, 8.0 + dist), &[h]);
                seen += drawn(&f).len();
            }
            assert_eq!(seen, 0, "anisotropy {aniso}, distance {dist}: {seen} pixels of the transparent border row are drawn");
            finish(r, t, "border row");
        }
    }
}

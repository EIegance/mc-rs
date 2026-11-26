//! The distant-terrain pass on a device (LOD L3): synthetic scenes with a known answer, meshed by `mc_lod::mesh` and drawn through the replay
//! harness, with the Khronos validation layer on (0 errors, 0 warnings). Needs a Vulkan device (lavapipe on the VMs); skipping works as in
//! `tests/particles.rs`. `MC_LOD_PNG_DIR` writes the pictures out.

use std::sync::Arc;

use render_vk::device::Device;
use render_vk::instance::Counters;
use render_vk::lod::replay::LodReplay;
use render_vk::lod::{self, DrawParams, Tables};
use render_vk::terrain::pass::{Fog, FogMode};
use render_vk::{Instance as VkInstance, VkError};

use mc_lod::mesh::{mesh_section, mesh_section_cut, Neighbors, SectionMesh};
use mc_lod::section::{Section, Source};
use mc_lod::voxel::{self, Class, ClassTable};
use mc_lod::SectionKey;

const W: u32 = 160;
const H: u32 = 120;
const SKY: [f32; 4] = [0.5, 0.7, 1.0, 1.0];
const STONE: u16 = 1;
const WATER: u16 = 9;

fn vulkan_required() -> bool {
    std::env::var("MC_VK_REQUIRE").is_ok_and(|v| v == "1") || ["/usr/share/vulkan/icd.d/lvp_icd.json", "/etc/vulkan/icd.d/lvp_icd.json"].iter().any(|p| std::path::Path::new(p).exists())
}

struct Env {
    device: Arc<Device>,
    counters: Arc<Counters>,
}

fn env() -> Option<Env> {
    // (the validation layer where it exists; the PC has none, and the tests then run without it)
    if VkInstance::new(true).is_ok() {
        return env_with(true);
    }
    env_with(false)
}

/// `validation` off for the timings (the layer slows every call down).
fn env_with(validation: bool) -> Option<Env> {
    let instance = match VkInstance::new(validation) {
        Ok(i) => Arc::new(i),
        Err(e @ (VkError::Load(_) | VkError::NoDevice | VkError::ValidationUnavailable(_) | VkError::Unsupported(_))) => {
            assert!(!vulkan_required(), "Vulkan is required here but unusable: {e}");
            eprintln!("SKIPPED: {e}");
            return None;
        }
        Err(e) => panic!("instance: {e}"),
    };
    let counters = instance.counters();
    match Device::new(instance, None) {
        Ok(device) => Some(Env { device, counters }),
        Err(e @ (VkError::NoDevice | VkError::Missing(_))) => {
            assert!(!vulkan_required(), "Vulkan is required here but unusable: {e}");
            eprintln!("SKIPPED: {e}");
            None
        }
        Err(e) => panic!("device: {e}"),
    }
}

impl Env {
    fn finish(self) {
        let counters = self.counters.clone();
        drop(self);
        assert_eq!((counters.errors(), counters.warnings()), (0, 0), "{:?}", counters.messages());
    }
}

// ----- matrices (column major, OpenGL's)
fn perspective(fovy_deg: f32, aspect: f32, near: f32, far: f32) -> [f32; 16] {
    let f = 1.0 / (fovy_deg.to_radians() / 2.0).tan();
    let mut m = [0.0; 16];
    m[0] = f / aspect;
    m[5] = f;
    m[10] = (far + near) / (near - far);
    m[11] = -1.0;
    m[14] = 2.0 * far * near / (near - far);
    m
}

/// The rotation part of gluLookAt for a camera looking along `dir` (the pass is camera-relative: no translation).
fn look(dir: [f32; 3]) -> [f32; 16] {
    let n = |v: [f32; 3]| {
        let l = (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt();
        [v[0] / l, v[1] / l, v[2] / l]
    };
    let cross = |a: [f32; 3], b: [f32; 3]| [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]];
    let f = n(dir);
    let s = n(cross(f, [0.0, 1.0, 0.0]));
    let u = cross(s, f);
    let mut m = [0.0; 16];
    m[0] = s[0];
    m[4] = s[1];
    m[8] = s[2];
    m[1] = u[0];
    m[5] = u[1];
    m[9] = u[2];
    m[2] = -f[0];
    m[6] = -f[1];
    m[10] = -f[2];
    m[15] = 1.0;
    m
}

fn table() -> ClassTable {
    let mut t = ClassTable::new();
    t.set(STONE, Class::Opaque, false);
    t.set(WATER, Class::Translucent, true);
    t
}

/// The synthetic atlas: tile 1 at (0, 0) is a red / blue checker of 8 px squares, tile 2 at (16, 0) is a solid green.
fn atlas() -> (Vec<u8>, u32, u32) {
    let (w, h) = (32u32, 16u32);
    let mut px = vec![0u8; (w * h * 4) as usize];
    for y in 0..h {
        for x in 0..w {
            let c = if x < 16 {
                if ((x / 8) + (y / 8)) % 2 == 0 {
                    [255, 0, 0, 255]
                } else {
                    [0, 0, 255, 255]
                }
            } else {
                [0, 200, 0, 178]
            };
            px[((y * w + x) * 4) as usize..][..4].copy_from_slice(&c);
        }
    }
    (px, w, h)
}

fn tables() -> Tables {
    let mut faces = vec![0u32; lod::FACE_ENTRIES];
    for face in 0..6 {
        faces[((STONE as usize) << 4) * 6 + face] = 1;
        // (every fill of a coarse water voxel is its meta nibble)
        for meta in 0..16 {
            faces[(((WATER as usize) << 4) + meta) * 6 + face] = 2;
        }
    }
    // tile 1: the checker, average purple; tile 2: green with the alpha of vanilla's water (0.70; LK-1: the pass blends with the texture's own alpha)
    // (LK-2: [layer, edge, mean, flags]; the layers are the tiles' own indices, 16 texels a side)
    let tiles = vec![[0, 0, 0, 0], [1, 16, 0xFF80_0080, 0], [2, 16, 0xB200_C800, 0]];
    let (rgba, w, _) = atlas();
    Tables { faces, tiles, tints: vec![0xFF_FFFF; lod::TINT_ENTRIES], images: vec![Vec::new(), chain(&rgba, w, 0), chain(&rgba, w, 16)], tile_edge: 16 }
}

/// The mip chain of the 16 x 16 tile at atlas column `x0` (a plain box filter; the tiles of this atlas have no holes).
fn chain(rgba: &[u8], w: u32, x0: u32) -> Vec<Vec<u8>> {
    let mut level: Vec<u8> = (0..16u32).flat_map(|y| (0..16u32).flat_map(move |x| (0..4).map(move |c| (y * w + x0 + x) as usize * 4 + c))).map(|i| rgba[i]).collect();
    let mut chain = vec![level.clone()];
    let mut e = 16usize;
    while e > 1 {
        let h = e / 2;
        let mut next = vec![0u8; h * h * 4];
        for y in 0..h {
            for x in 0..h {
                for c in 0..4 {
                    let sum: u32 = [(0, 0), (1, 0), (0, 1), (1, 1)].iter().map(|&(dx, dy)| level[((2 * y + dy) * e + 2 * x + dx) * 4 + c] as u32).sum();
                    next[(y * h + x) * 4 + c] = ((sum + 2) / 4) as u8;
                }
            }
        }
        level = next;
        chain.push(level.clone());
        e = h;
    }
    chain
}

fn ground_section(key: SectionKey, top: usize, water_to: usize) -> Section {
    let mut v = vec![0u32; mc_lod::SECTION_VOLUME];
    for y in 0..water_to.max(top) {
        for z in 0..32 {
            for x in 0..32 {
                v[voxel::index(x, y, z)] = if y < top { voxel::pack(STONE << 4, 1, 0xF0) } else { voxel::pack(WATER << 4, 1, 0xF0) };
            }
        }
    }
    Section::from_voxels(key, Source::Real, 1, v, &table())
}

fn mesh(s: &Section) -> SectionMesh {
    mesh_section(s, &Neighbors::default(), &table(), &|_, _| false)
}

fn upload(r: &LodReplay, s: &Section) -> SectionMesh {
    let m = mesh(s);
    assert!(r.lod.upload(s.key.raw(), s.key.origin(), s.key.level(), &m.solid, &m.water));
    m
}

fn params<'a>(cam: (f64, f64, f64), dir: [f32; 3], lm: &'a [u32; 256]) -> DrawParams<'a> {
    DrawParams {
        layer: 0,
        cam,
        proj: perspective(70.0, W as f32 / H as f32, 0.05, 4000.0),
        model_view: look(dir),
        fog: Fog { mode: FogMode::Linear, start: 800.0, end: 1000.0, density: 0.0, color: [SKY[0], SKY[1], SKY[2]], radial: false },
        lightmap: lm,
        max_distance: 2000.0,
        mip_levels: 0,
    }
}

fn px(f: &render_vk::Frame, x: u32, y: u32) -> [u8; 4] {
    let i = ((y * f.width + x) * 4) as usize;
    [f.rgba[i], f.rgba[i + 1], f.rgba[i + 2], f.rgba[i + 3]]
}

fn is_sky(p: [u8; 4]) -> bool {
    let want = [(SKY[0] * 255.0).round() as i32, (SKY[1] * 255.0).round() as i32, (SKY[2] * 255.0).round() as i32];
    (0..3).all(|i| (p[i] as i32 - want[i]).abs() <= 2)
}

fn save(name: &str, f: &render_vk::Frame) {
    let Some(dir) = std::env::var_os("MC_LOD_PNG_DIR") else { return };
    std::fs::create_dir_all(&dir).unwrap();
    let file = std::fs::File::create(std::path::Path::new(&dir).join(name)).unwrap();
    let mut enc = png::Encoder::new(std::io::BufWriter::new(file), f.width, f.height);
    enc.set_color(png::ColorType::Rgba);
    enc.set_depth(png::BitDepth::Eight);
    enc.write_header().unwrap().write_image_data(&f.rgba).unwrap();
}

fn rig(e: &Env) -> LodReplay {
    let mut r = LodReplay::new(&e.device, W, H).unwrap();
    let (rgba, w, h) = atlas();
    r.set_atlas(w, h, &rgba).unwrap();
    r.lod.set_tables(&tables()).unwrap();
    r
}

#[test]
fn ground_is_drawn_with_its_block_texture_and_the_cover_mask_cuts_it() {
    let Some(e) = env() else { return };
    let mut r = rig(&e);
    let lm = [0xFFFF_FFFFu32; 256];
    let s = ground_section(SectionKey::new(0, 0, 0, 0, 0), 8, 8);
    let m = upload(&r, &s);
    assert_eq!(m.solid.len(), 6, "a slab: six merged quads");
    // the camera hovers three blocks over the slab and looks along it: the near ground is crisp (a block is many pixels), the far ground is the average colour
    let p = params((16.0, 11.0, 6.0), [0.0, -0.35, 1.0], &lm);
    let (f, stats) = r.render(SKY, &p).unwrap();
    save("ground.png", &f);
    assert_eq!(stats[0].drawn, 1);
    assert_eq!(stats[0].quads, 6);
    // the top of the slab fills the lower middle: the checker's red and blue both show
    let (mut red, mut blue, mut sky) = (0, 0, 0);
    for y in 0..H {
        for x in 0..W {
            let c = px(&f, x, y);
            if c[0] > 200 && c[1] < 60 && c[2] < 60 {
                red += 1;
            } else if c[2] > 200 && c[0] < 60 && c[1] < 60 {
                blue += 1;
            } else if is_sky(c) {
                sky += 1;
            }
        }
    }
    assert!(red > 400 && blue > 400, "the checker texture shows: red {red} blue {blue}");
    assert!(sky > 100, "the sky shows above the ground: {sky}");
    // the texture is tiled once per block: the squares are half a block, so red and blue alternate along a line of pixels across the near ground
    let row = H - 8;
    let mut changes = 0;
    let mut last = px(&f, 0, row);
    for x in 1..W {
        let c = px(&f, x, row);
        if (c[0] > 128) != (last[0] > 128) {
            changes += 1;
        }
        last = c;
    }
    assert!(changes > 4, "the squares alternate along a row: {changes}");

    // the exact renderer draws all four chunk columns of the slab: nothing of it is left
    let mut mask = lod::new_mask();
    let window = [-128, -128];
    for (cx, cz) in [(0, 0), (1, 0), (0, 1), (1, 1)] {
        lod::mask_set(&mut mask, window, cx, cz);
    }
    r.lod.set_cover(window, &mask);
    let (f2, _) = r.render(SKY, &p).unwrap();
    save("ground_covered.png", &f2);
    let non_sky = (0..H).flat_map(|y| (0..W).map(move |x| (x, y))).filter(|&(x, y)| !is_sky(px(&f2, x, y))).count();
    assert_eq!(non_sky, 0, "every fragment over a covered column is discarded");

    // one column left uncovered: only that column's part shows
    let mut mask = lod::new_mask();
    for (cx, cz) in [(0, 0), (0, 1), (1, 1)] {
        lod::mask_set(&mut mask, window, cx, cz);
    }
    r.lod.set_cover(window, &mask);
    let (f3, _) = r.render(SKY, &p).unwrap();
    save("ground_one_column.png", &f3);
    let shown = (0..H).flat_map(|y| (0..W).map(move |x| (x, y))).filter(|&(x, y)| !is_sky(px(&f3, x, y))).count();
    let full = (0..H).flat_map(|y| (0..W).map(move |x| (x, y))).filter(|&(x, y)| !is_sky(px(&f, x, y))).count();
    assert!(shown > 0 && shown < full, "part of the ground remains: {shown} of {full}");
    drop(r);
    e.finish();
}

/// Seam fix: the cover mask is tested at the world position of the fragment, whatever the camera's fractional position. The camera at x 20.5 looks down and toward -x at the
/// ground: the centre pixel lands on x = 16.25, in the first quarter block past the covered column x 0..15 (the exact renderer draws up to x = 16). A cut that stood `camf`
/// blocks too far out (the world position taken from the floored camera) discarded it and showed the sky.
#[test]
fn the_cover_mask_cuts_on_the_chunk_plane_for_a_camera_between_blocks() {
    let Some(e) = env() else { return };
    let mut r = rig(&e);
    let lm = [0xFFFF_FFFFu32; 256];
    let s = ground_section(SectionKey::new(0, 0, 0, 0, 0), 16, 16);
    upload(&r, &s);
    let window = [-128, -128];
    let mut covered = lod::new_mask();
    for cz in 0..2 {
        lod::mask_set(&mut covered, window, 0, cz);
    }
    r.lod.set_cover(window, &covered);
    let p = params((20.5, 24.5, 8.5), [-0.5, -1.0, 0.0], &lm);
    let (f, _) = r.render(SKY, &p).unwrap();
    save("cover_fraction.png", &f);
    let c = px(&f, W / 2, H / 2);
    assert!(!is_sky(c), "the ground at x = 16.25 is past the covered column: it is drawn ({c:?})");
    // the same camera one block further in: the pixel is on covered ground (x = 15.25), nothing is drawn
    let p = params((19.5, 24.5, 8.5), [-0.5, -1.0, 0.0], &lm);
    let (f, _) = r.render(SKY, &p).unwrap();
    assert!(is_sky(px(&f, W / 2, H / 2)), "x = 15.25 is covered: {:?}", px(&f, W / 2, H / 2));
    drop(r);
    e.finish();
}

/// Seam fix (hairline): the LOD overlaps the covered chunks by 0.05 block on every edge of the covered area. The covered column is chunk (1, 1), x and z 16..32, over a stone
/// ground 16 high; the camera hangs 0.6 above the ground at fractional positions and the centre pixel is aimed at a ground point on each of the four edges: 0.025 inside
/// the covered column (in the band: drawn) and 0.2 inside (outside the band: cut, the sky). The ground does not reach past x / z = 32: the +X / +Z edges also prove that
/// the band needs no covered neighbour on the far side of an uncovered one (nothing is drawn beyond the section either way).
#[test]
fn the_lod_overlaps_the_covered_chunks_by_a_band_on_all_four_edges() {
    let Some(e) = env() else { return };
    let mut r = rig(&e);
    let lm = [0xFFFF_FFFFu32; 256];
    let s = ground_section(SectionKey::new(0, 0, 0, 0, 0), 16, 16);
    upload(&r, &s);
    let window = [-128, -128];
    let mut covered = lod::new_mask();
    lod::mask_set(&mut covered, window, 1, 1);
    r.lod.set_cover(window, &covered);
    // (name, target x, target z) inside the band; the same edge 0.2 further in is the cut one
    let edges: [(&str, f64, f64, f64, f64); 4] = [("-x", 16.025, 24.3, 16.2, 24.3), ("+x", 31.975, 22.7, 31.8, 22.7), ("-z", 25.6, 16.025, 25.6, 16.2), ("+z", 19.4, 31.975, 19.4, 31.8)];
    for (name, bx, bz, ix, iz) in edges {
        for (what, tx, tz, drawn) in [("band", bx, bz, true), ("inside", ix, iz, false)] {
            // the camera at a fractional position off to the side; the centre ray lands on (tx, tz): the landing is the camera plus dir.xz * height over the ground
            let (cx, cz) = (tx + 0.37, tz - 0.29);
            let p = params((cx, 16.6, cz), [((tx - cx) / 0.6) as f32, -1.0, ((tz - cz) / 0.6) as f32], &lm);
            let (f, _) = r.render(SKY, &p).unwrap();
            save(&format!("band_{name}_{what}.png"), &f);
            let c = px(&f, W / 2, H / 2);
            assert_eq!(!is_sky(c), drawn, "edge {name}, {what} ({tx}, {tz}): drawn = {drawn}, pixel {c:?}");
        }
    }
    drop(r);
    e.finish();
}

/// lod-look-2: the black dashes on open water at the ring. The real water at the outer edge of the loaded chunks can sit under the LOD's surface, so the LOD water top
/// stays over the last stretch of covered columns beside an uncovered one; beside another covered column, and further in, it is cut as before. LOD-SEAM-WATER: at the
/// outer edge of the covered area the water is kept over the last SEAM_WATER_BAND blocks with an alpha that ramps from the full water alpha at the edge to nothing a band
/// in (the real water takes the rest over, `seam_real_alpha`); the old overlap rule keeps its thin band beside a hole inside the area. A slab of water 2 voxels thick, the
/// exact chunks (1..2, 1..2) = blocks 16..47 covered, a camera 2 blocks over the surface and 10 away.
#[test]
fn the_water_top_stays_over_the_last_covered_columns_beside_an_uncovered_one() {
    let Some(e) = env() else { return };
    let mut r = rig(&e);
    let lm = [0xFFFF_FFFFu32; 256];
    // (a slab of water with nothing under it: a cut leaves the sky, so what is drawn is only the water top)
    let mut v = vec![0u32; mc_lod::SECTION_VOLUME];
    for y in 16..18 {
        for z in 0..32 {
            for x in 0..32 {
                v[voxel::index(x, y, z)] = voxel::pack(WATER << 4, 1, 0xF0);
            }
        }
    }
    let s = Section::from_voxels(SectionKey::new(0, 0, 0, 0, 0), Source::Real, 1, v, &table());
    upload(&r, &s);
    let window = [-128, -128];
    let surface = 18.0 - 1.0 / 9.0;
    let shoot = |r: &mut LodReplay, tx: f64, tz: f64| {
        let (cx, cz) = (tx + 10.0, tz - 0.37);
        let p = params((cx, surface + 2.0, cz), [((tx - cx) / 2.0) as f32, -1.0, ((tz - cz) / 2.0) as f32], &lm);
        let (f, _) = r.render(SKY, &p).unwrap();
        px(&f, W / 2, H / 2)
    };
    // chunks (1..2, 1..2) covered, (0, 1) not: the plane x = 16 is the outer edge of the covered area (the seam rect is blocks 16..48)
    let mut covered = lod::new_mask();
    for (cx, cz) in [(1, 1), (2, 1), (1, 2), (2, 2)] {
        lod::mask_set(&mut covered, window, cx, cz);
    }
    r.lod.set_cover(window, &covered);
    // (how far a pixel is from the plain sky: the water's alpha over it)
    let away = |p: [u8; 4]| (0..3).map(|i| (p[i] as i32 - (SKY[i] * 255.0).round() as i32).abs()).sum::<i32>();
    let near = shoot(&mut r, 16.5, 24.3);
    assert!(!is_sky(near), "the water top is drawn 0.5 blocks inside the edge: {near:?}");
    let mid = shoot(&mut r, 20.0, 24.3);
    assert!(!is_sky(mid), "and still 4 blocks inside it, as a part of the water: {mid:?}");
    assert!(away(mid) < away(near) && away(mid) > 0, "the alpha ramps down: edge {near:?}, 4 blocks in {mid:?}");
    let far = shoot(&mut r, 30.0, 30.0);
    assert!(is_sky(far), "and is cut where the real water has all of it (14 blocks in): {far:?}");
    // the same plane between two covered chunks (the area's edge is now x = 0): cut up to the plane
    lod::mask_set(&mut covered, window, 0, 1);
    r.lod.set_cover(window, &covered);
    let between = shoot(&mut r, 16.5, 24.3);
    assert!(is_sky(between), "the water between two covered chunks is cut: {between:?}");
    // a hole in the covered area (chunk (1, 1) gone: its own columns are not cut, and the plane x = 16 is not the area's edge, 8 blocks and more from it): the thin overlap rule
    // keeps the water over the last blocks of the covered chunk (0, 1) beside it, with its full alpha, as before
    let mut holed = lod::new_mask();
    for (cx, cz) in [(0, 0), (1, 0), (0, 1)] {
        lod::mask_set(&mut holed, window, cx, cz);
    }
    r.lod.set_cover(window, &holed);
    let beside_hole = shoot(&mut r, 15.5, 22.0);
    assert!(!is_sky(beside_hole), "the water stays over the last blocks beside a hole: {beside_hole:?}");
    let deep = shoot(&mut r, 8.0, 22.0);
    assert!(is_sky(deep), "and is cut further in: {deep:?}");
    drop(r);
    e.finish();
}

/// Seam fix: a cut wall (`FLAG_CUT`) closes the open cut of the cover mask. The ground is 16 high, the chunk column x 0..15 is covered by the exact renderer, the camera
/// stands over it looking down at the plane x = 16: the ground's face there is hidden inside the LOD (stone against stone) and the ray enters the open LOD volume, where
/// every face is a back face: the sky. With the cut wall it ends on the stone; with nothing covered the wall is discarded and the picture is the plain one's.
#[test]
fn a_cut_wall_closes_the_cover_mask_cut_only_where_the_column_in_front_is_covered() {
    let Some(e) = env() else { return };
    let mut r = rig(&e);
    let lm = [0xFFFF_FFFFu32; 256];
    let s = ground_section(SectionKey::new(0, 0, 0, 0, 0), 16, 16);
    let plain = mesh(&s);
    let cut = mesh_section_cut(&s, &Neighbors::default(), &table(), &|_, _| false);
    assert!(cut.solid.len() > plain.solid.len(), "the cut mesh has the walls on the chunk plane");
    let p = params((10.0, 17.5, 8.0), [1.0, -0.5, 0.0], &lm);
    let window = [-128, -128];
    let mut covered = lod::new_mask();
    for cz in 0..2 {
        lod::mask_set(&mut covered, window, 0, cz);
    }
    let uncovered = lod::new_mask();
    let centre = |f: &render_vk::Frame| px(f, W / 2, H / 2);

    assert!(r.lod.upload(s.key.raw(), s.key.origin(), 0, &plain.solid, &plain.water));
    r.lod.set_cover(window, &covered);
    let (f_plain, _) = r.render(SKY, &p).unwrap();
    save("cut_plain.png", &f_plain);
    assert!(is_sky(centre(&f_plain)), "without the wall the ray leaves through the open cut: {:?}", centre(&f_plain));
    r.lod.set_cover(window, &uncovered);
    let (f_plain_open, _) = r.render(SKY, &p).unwrap();

    assert!(r.lod.upload(s.key.raw(), s.key.origin(), 0, &cut.solid, &cut.water));
    r.lod.set_cover(window, &covered);
    let (f_cut, _) = r.render(SKY, &p).unwrap();
    save("cut_walled.png", &f_cut);
    let c = centre(&f_cut);
    assert!(!is_sky(c), "with the wall the ray ends on the stone: {c:?}");
    r.lod.set_cover(window, &uncovered);
    let (f_cut_open, _) = r.render(SKY, &p).unwrap();
    assert_eq!(f_cut_open.rgba, f_plain_open.rgba, "nothing covered: the walls are discarded, the picture does not change");
    drop(r);
    e.finish();
}

/// Seam fix: a coarse water surface (level 2: a voxel is 4 blocks, the mip stores 12/16 of it = 63.0) snaps to the nearest `block + 8/9` = 62.889 in the vertex shader.
/// A camera at 62.95 stands between the two: over a surface at 62.889 the water's top face is in front of the floor (blended, greenish); at 63.0 the camera would be
/// under it and see the floor through no water at all (the top face is culled from below).
#[test]
fn a_coarse_water_surface_is_snapped_down_to_real_waters_height() {
    let Some(e) = env() else { return };
    let mut r = rig(&e);
    let lm = [0xFFFF_FFFFu32; 256];
    let key = SectionKey::new(0, 2, 0, 0, 0);
    let mut v = vec![0u32; mc_lod::SECTION_VOLUME];
    for y in 0..16 {
        for z in 0..32 {
            for x in 0..32 {
                v[voxel::index(x, y, z)] = if y < 15 { voxel::pack(STONE << 4, 1, 0xF0) } else { voxel::pack(WATER << 4 | 12, 1, 0xF0) };
            }
        }
    }
    let s = Section::from_voxels(key, Source::Real, 1, v, &table());
    let m = mesh(&s);
    assert!(m.water.iter().any(|&q| q[0] & mc_lod::mesh::FLAG_WATER_TOP != 0));
    assert!(r.lod.upload(key.raw(), key.origin(), 2, &m.solid, &m.water));
    let p = params((64.0, 62.95, 64.0), [1.0, -0.1, 0.0], &lm);
    let (f, _) = r.render(SKY, &p).unwrap();
    save("water_snap.png", &f);
    let c = px(&f, W / 2, H / 2 + 12);
    assert!(c[1] > c[0] && c[1] > c[2], "the camera is over the water: greenish: {c:?}");
    drop(r);
    e.finish();
}

/// Seam fix: the fog is per pixel. One level-3 quad of 256 x 256 blocks, radial linear fog, the camera 54 blocks over it: the pixel at the centre of the screen sees the
/// ground at a known distance, and the fog it shows is the exact factor of that distance (a per-vertex distance interpolated from the four corners is far off).
#[test]
fn the_fog_of_a_big_quad_is_exact_per_pixel_and_not_interpolated_from_its_corners() {
    let Some(e) = env() else { return };
    let mut r = rig(&e);
    let lm = [0xFFFF_FFFFu32; 256];
    let s = ground_section(SectionKey::new(0, 3, 0, 0, 0), 12, 12);
    let m = upload(&r, &s);
    assert!(m.solid.iter().any(|&q| mc_lod::mesh::unpack_quad(q).5 == mc_lod::mesh::FACE_UP && mc_lod::mesh::unpack_quad(q).3 == 32), "one top quad over the whole section");
    let (cam, dir) = ((128.0f64, 150.0f64, -100.0f64), [0.0f32, -0.3, 1.0]);
    let mut p = params(cam, dir, &lm);
    p.fog = Fog { mode: FogMode::Linear, start: 1.0e6, end: 2.0e6, density: 0.0, color: [SKY[0], SKY[1], SKY[2]], radial: true };
    let (clear, _) = r.render(SKY, &p).unwrap();
    p.fog = Fog { mode: FogMode::Linear, start: 50.0, end: 400.0, density: 0.0, color: [SKY[0], SKY[1], SKY[2]], radial: true };
    let (fogged, _) = r.render(SKY, &p).unwrap();
    save("fog_big_quad.png", &fogged);
    let (c0, c1) = (px(&clear, W / 2, H / 2), px(&fogged, W / 2, H / 2));
    let fog_g = (SKY[1] * 255.0).round();
    assert!(c0[1] as f32 + 100.0 < fog_g, "the ground has no green: {c0:?}");
    let observed = (c1[1] as f32 - fog_g) / (c0[1] as f32 - fog_g);
    // the ray through the pixel's centre (the same basis as `look`)
    let n = |v: [f32; 3]| {
        let l = (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt();
        [v[0] / l, v[1] / l, v[2] / l]
    };
    let cross = |a: [f32; 3], b: [f32; 3]| [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]];
    let f = n(dir);
    let right = n(cross(f, [0.0, 1.0, 0.0]));
    let up = cross(right, f);
    let th = (35.0f32).to_radians().tan();
    let (nx, ny) = ((W / 2) as f32 + 0.5, (H / 2) as f32 + 0.5);
    let (nx, ny) = (nx / W as f32 * 2.0 - 1.0, 1.0 - ny / H as f32 * 2.0);
    let a = W as f32 / H as f32;
    let ray: [f32; 3] = std::array::from_fn(|i| f[i] + right[i] * nx * th * a + up[i] * ny * th);
    let k = (cam.1 as f32 - 96.0) / -ray[1];
    let dist = k * (ray[0] * ray[0] + ray[1] * ray[1] + ray[2] * ray[2]).sqrt();
    let want = p.fog.factor(dist);
    assert!((observed - want).abs() < 0.03, "fog factor {observed} at the centre pixel, the exact distance {dist} gives {want}");
    drop(r);
    e.finish();
}

#[test]
fn water_blends_over_the_ground_and_a_removed_section_is_gone() {
    let Some(e) = env() else { return };
    let mut r = rig(&e);
    let lm = [0xFFFF_FFFFu32; 256];
    let s = ground_section(SectionKey::new(0, 0, 0, 0, 0), 8, 10);
    let m = upload(&r, &s);
    assert!(!m.water.is_empty(), "the water above the ground has faces");
    let p = params((16.0, 13.0, 6.0), [0.0, -0.35, 1.0], &lm);
    let (f, stats) = r.render(SKY, &p).unwrap();
    save("water.png", &f);
    assert_eq!(stats[1].drawn, 1, "the water layer drew the section");
    // the water is a green tile blended (alpha 0.70) over the (red / blue) ground below it: no pure green, no pure checker colour in the middle of the slab
    let c = px(&f, W / 2, H - 20);
    assert!(c[1] > c[0] && c[1] > c[2], "greenish water: {c:?}");
    assert!(c[1] < 190, "blended with what is below: {c:?}");
    // removed: nothing more is drawn once the frames in flight are over
    r.lod.remove(s.key.raw());
    let (f2, stats) = r.render(SKY, &p).unwrap();
    assert_eq!(stats[0].drawn + stats[1].drawn, 0);
    assert!((0..H).flat_map(|y| (0..W).map(move |x| (x, y))).all(|(x, y)| is_sky(px(&f2, x, y))));
    drop(r);
    e.finish();
}

#[test]
fn sections_behind_the_camera_or_out_of_range_are_culled_and_levels_scale_the_voxels() {
    let Some(e) = env() else { return };
    let mut r = rig(&e);
    let lm = [0xFFFF_FFFFu32; 256];
    // a level-1 section: a voxel is two blocks, the section 64 blocks wide
    let key1 = SectionKey::new(0, 1, 0, 0, 0);
    let s1 = ground_section(key1, 4, 4);
    upload(&r, &s1);
    // a level-0 section far behind the camera
    let behind = ground_section(SectionKey::new(0, 0, 0, 0, -20), 8, 8);
    upload(&r, &behind);
    let mut p = params((32.0, 40.0, -20.0), [0.0, -0.7, 1.0], &lm);
    let (f, stats) = r.render(SKY, &p).unwrap();
    save("level1.png", &f);
    assert_eq!(stats[0].drawn, 1, "only the section in front: {:?}", stats[0]);
    assert_eq!(stats[0].culled, 1);
    // the L1 slab is 64 blocks wide and 8 blocks high (4 voxels): its top is at y = 8, the camera 32 above it
    let c = px(&f, W / 2, H / 2);
    assert!(!is_sky(c), "the level-1 ground fills the middle of the picture");
    // out of range: nothing is drawn at all
    p.max_distance = 5.0;
    let (_, stats) = r.render(SKY, &p).unwrap();
    assert_eq!(stats[0].drawn, 0);
    drop(r);
    e.finish();
}

#[test]
fn fog_takes_the_distance_and_the_sky_colour_wins_at_the_end() {
    let Some(e) = env() else { return };
    let mut r = rig(&e);
    let lm = [0xFFFF_FFFFu32; 256];
    let s = ground_section(SectionKey::new(0, 0, 0, 0, 0), 8, 8);
    upload(&r, &s);
    let mut p = params((16.0, 22.0, -10.0), [0.0, -0.8, 1.0], &lm);
    // fog from 1 to 6 blocks: the whole slab (17+ blocks away) is fog colour
    p.fog = Fog { mode: FogMode::Linear, start: 1.0, end: 6.0, density: 0.0, color: [SKY[0], SKY[1], SKY[2]], radial: true };
    let (f, _) = r.render(SKY, &p).unwrap();
    let all_sky = (0..H).flat_map(|y| (0..W).map(move |x| (x, y))).all(|(x, y)| is_sky(px(&f, x, y)));
    assert!(all_sky, "beyond the fog's end the terrain is the fog colour");
    drop(r);
    e.finish();
}

/// Not a check: how long the pass takes for a field of sections (printed; `--nocapture`).
#[test]
fn a_field_of_sections_records_fast() {
    let Some(e) = env() else { return };
    let mut r = rig(&e);
    let lm = [0xFFFF_FFFFu32; 256];
    let mut total = 0usize;
    for z in 0..16i32 {
        for x in -8..8i32 {
            let top = 6 + ((x * 7 + z * 3).rem_euclid(5)) as usize;
            let s = ground_section(SectionKey::new(0, 0, x, 0, z), top, top);
            total += upload(&r, &s).quads();
        }
    }
    let p = params((0.0, 40.0, -30.0), [0.0, -0.4, 1.0], &lm);
    let (cpu, wall) = r.bench(SKY, &p, 20).unwrap();
    let med = cpu[cpu.len() / 2];
    eprintln!("lod bench: 256 sections, {total} quads: record median {med:.3} ms (max {:.3}), submission wall {wall:.2} ms per frame at {W}x{H} (software rasteriser on lavapipe)", cpu[cpu.len() - 1]);
    let (f, stats) = r.render(SKY, &p).unwrap();
    save("field.png", &f);
    assert!(stats[0].drawn > 100, "{:?}", stats[0]);
    assert!(med < 20.0, "recording 256 sections took {med} ms");
    drop(r);
    e.finish();
}

// ----- L4: the GPU-driven selection

use render_vk::lod::cull::{self, CullPass, NodeSet, Selection};
use render_vk::terrain::octree::Frustum;
use render_vk::terrain::pass::split_camera;

/// A one-quad mesh (a unit +Y rectangle at the section's origin: the camera sees it from above): enough for the selection tests, which count sections.
fn tiny_upload(r: &LodReplay, key: SectionKey) -> bool {
    r.lod.upload(key.raw(), key.origin(), key.level(), &[[1 << 25, 0x0000_0100]], &[])
}

#[test]
fn the_walk_draws_the_selections_leaves_when_everything_is_ready_and_never_leaves_a_hole() {
    use mc_lod::select::{pyramid, select, Node, SelectParams};
    for (cam, q) in [((100.5f64, -300.25f64), 2.0), ((0.0, 0.0), 4.0), ((-5000.3, 777.7), 2.0), ((12.0, 12.0), 1.0)] {
        let (ccx, ccz) = ((cam.0.floor() as i64) >> 4, (cam.1.floor() as i64) >> 4);
        let cover = ((ccx - 12) * 16, (ccz - 12) * 16, (ccx + 13) * 16, (ccz + 13) * 16);
        let sp = SelectParams::new(cam.0, cam.1, Some(cover), 1280.0, q);
        let leaves = select(&sp);
        let all = pyramid(&leaves, sp.top_level);
        let mut set = NodeSet::default();
        for n in &all {
            assert!(set.insert(n.level as u32, n.x, n.z));
        }
        let (cf, fr) = split_camera((cam.0, 64.0, cam.1));
        let pass = CullPass {
            planes: [[0.0, 0.0, 0.0, 1.0]; 6],
            cam_floor: cf,
            cam_frac: fr,
            slots: 0,
            layer: 0,
            arenas: 1,
            max_distance: 1e9,
            select: Selection {
                enabled: true,
                quality_px: q as f32,
                focal_px: sp.focal_px as f32,
                top_level: sp.top_level as u32,
                cover: Some([cover.0 as i32, cover.1 as i32, cover.2 as i32, cover.3 as i32]),
                max_distance: 1280.0,
                dither: false,
                ..Selection::default()
            },
            segs: [[0; 2]; cull::MAX_LAYER_ARENAS],
            face_cull: true,
            hiz: Default::default(),
            card_range: 0.0,
            walk_off: [0.0; 2],
        };
        let kept: Vec<Node> = all.iter().copied().filter(|n| pass.keeps_node(&set, n.level as u32, n.x, n.z)).collect();
        let want: std::collections::HashSet<Node> = leaves.iter().copied().collect();
        let got: std::collections::HashSet<Node> = kept.iter().copied().collect();
        let diff = want.symmetric_difference(&got).count();
        assert!(diff * 100 <= leaves.len(), "q {q} cam {cam:?}: the walk keeps {} nodes, the selection has {}, {diff} differ", got.len(), want.len());
        // one kept node over every sampled chunk column of the leaves' ground
        for l in leaves.iter().step_by(7) {
            let (x0, z0, x1, z1) = l.rect();
            for (x, z) in [(x0, z0), (x1 - 1, z1 - 1), ((x0 + x1) / 2, (z0 + z1) / 2)] {
                let over = kept.iter().filter(|k| (k.rect().0..k.rect().2).contains(&x) && (k.rect().1..k.rect().3).contains(&z)).count();
                assert!(over <= 1, "overlap at ({x}, {z})");
            }
        }
        // the camera moved 13 blocks and a fifth of the leaves is not ready: still no overlap, and ground that had a ready chain still shows unless its stand-in is too coarse
        let (cf2, fr2) = split_camera((cam.0 + 13.0, 64.0, cam.1 - 7.0));
        let moved = CullPass { cam_floor: cf2, cam_frac: fr2, ..pass.clone() };
        let mut partial = NodeSet::default();
        for (i, n) in all.iter().enumerate() {
            if !want.contains(n) || i % 5 != 0 {
                partial.insert(n.level as u32, n.x, n.z);
            }
        }
        let kept: Vec<Node> = all.iter().copied().filter(|n| moved.keeps_node(&partial, n.level as u32, n.x, n.z)).collect();
        for l in leaves.iter().step_by(5) {
            let (x0, z0, x1, z1) = l.rect();
            for (x, z) in [(x0, z0), (x1 - 1, z1 - 1), ((x0 + x1) / 2, (z0 + z1) / 2)] {
                let over = kept.iter().filter(|k| (k.rect().0..k.rect().2).contains(&x) && (k.rect().1..k.rect().3).contains(&z)).count();
                assert!(over <= 1, "q {q}: ({x}, {z}) is covered {over} times after the camera moved with unready leaves");
                // (user rule 2026-11-19: a stand-in that is too coarse for its distance draws nothing: a hole is allowed only where the ground's chain holds such a node)
                if over == 0 {
                    let chain_too_coarse = (l.level..=sp.top_level).any(|lv| {
                        let (cx, cz) = (x >> (5 + lv), z >> (5 + lv));
                        moved.too_coarse(lv as u32, cx as i32, cz as i32)
                    });
                    assert!(chain_too_coarse, "q {q}: ({x}, {z}) is a hole although no stand-in over it is too coarse");
                }
            }
        }
    }
}

/// The pass as the renderer ran it, rebuilt from its own table: what `cs_cull` is checked against.
fn pass_of(r: &LodReplay, p: &DrawParams<'_>, sel: Selection, arenas: u32) -> (CullPass, Vec<[u32; cull::ENTRY_WORDS]>, NodeSet) {
    let (table, nodes, slots) = r.lod.debug_snapshot();
    let frustum = Frustum::new(&p.proj, &p.model_view);
    let (cf, fr) = split_camera(p.cam);
    let live: Vec<u32> = (0..arenas).map(|a| table.iter().filter(|e| e[5] > 0 && ((e[3] >> 4) & 15) == a).count() as u32).collect();
    let pass = CullPass {
        planes: frustum.planes().map(|pl| pl.map(|v| v as f32)),
        cam_floor: cf,
        cam_frac: fr,
        slots,
        layer: p.layer as u32,
        arenas,
        max_distance: p.max_distance as f32,
        select: sel,
        segs: cull::segments(&live),
        face_cull: true,
        hiz: Default::default(),
        card_range: 0.0,
        walk_off: [0.0; 2],
    };
    (pass, table, nodes)
}

#[test]
fn the_gpu_selection_keeps_what_the_reference_keeps_in_the_order_it_says_and_the_cpu_path_draws_the_same_picture() {
    use mc_lod::select::{pyramid, select, SelectParams};
    let Some(e) = env() else { return };
    let mut r = rig(&e);
    if !r.lod.gpu_driven() {
        eprintln!("SKIPPED: the device has no drawIndirectCount, the CPU path is the only one");
        drop(r);
        e.finish();
        return;
    }
    r.lod.set_gpu_readback(true).unwrap();
    let lm = [0xFFFF_FFFFu32; 256];
    let cam = (8.0f64, 30.0f64, 8.0f64);
    let q = 6.0;
    let sp = SelectParams::new(cam.0, cam.2, None, 700.0, q);
    let leaves = select(&sp);
    let all = pyramid(&leaves, sp.top_level);
    assert!(all.len() > 100, "{} nodes", all.len());
    for n in &all {
        // a slab per node, a level's slab as high as its voxels allow (4 voxels)
        let s = ground_section(SectionKey::new(0, n.level, n.x, 0, n.z), 4, 4);
        assert!(r.lod.upload(s.key.raw(), s.key.origin(), s.key.level(), &mesh(&s).solid, &mesh(&s).water));
        r.lod.set_node_ready(n.level, n.x, n.z, true);
    }
    let sel = Selection { enabled: true, quality_px: q as f32, focal_px: sp.focal_px as f32, top_level: sp.top_level as u32, cover: None, max_distance: 700.0, dither: false, ..Selection::default() };
    r.lod.set_selection(sel);
    let mut p = params(cam, [1.0, -0.15, 0.4], &lm);
    p.max_distance = 700.0;
    p.proj = perspective(70.0, W as f32 / H as f32, 0.05, 2000.0);
    let (f_gpu, stats) = r.render(SKY, &p).unwrap();
    save("walk_gpu.png", &f_gpu);
    let (pass, table, nodes) = pass_of(&r, &p, sel, 1);
    let reference = cull::reference(&table, &pass, &nodes);
    assert!(reference.visible > 20, "the scene shows something: {} of {} sections", reference.visible, reference.tested);
    assert!((stats[0].drawn as i64 - reference.visible as i64).abs() <= 3, "gpu {} sections, reference {}", stats[0].drawn, reference.visible);
    assert!(stats[0].drawn < stats[0].sections, "the walk and the view drop sections: {:?}", stats[0]);
    let (ctl, cmds) = r.lod.gpu_pass(0, 0).expect("readback");
    // the counts per key agree (a few sections on the border of a plane may differ between the shader's f32 and the reference's)
    // (the counts are commands: a section is up to three, one per run of visible faces)
    let total_gpu: u32 = ctl[cull::CTL_COUNTS..cull::CTL_COUNTS + cull::KEYS].iter().sum();
    assert!(total_gpu >= stats[0].drawn && total_gpu <= 3 * stats[0].drawn, "{total_gpu} commands for {} sections", stats[0].drawn);
    let off: u32 = ctl[cull::CTL_COUNTS..cull::CTL_COUNTS + cull::KEYS].iter().zip(&reference.counts).map(|(a, b)| a.abs_diff(*b)).sum();
    assert!(off <= 6, "{off} sections are in other bins than the reference puts them");
    // the commands of arena 0 run near to far: the bins of their sections never fall
    let n0 = ctl[cull::CTL_TOTALS] as usize;
    assert_eq!(n0 as u32, total_gpu);
    // the face culling drew fewer quads than the sections hold
    assert!(stats[0].quads > 0 && stats[0].quads < stats[0].quads_all, "face culling: {} of {} quads drawn", stats[0].quads, stats[0].quads_all);
    let mut last = 0u32;
    for c in &cmds[..n0] {
        assert_eq!(c[0], 6, "six vertices");
        assert_eq!(c[2] % cull::SLOT_VERTICES, 0, "the dither is off: role 0");
        let slot = (c[2] / cull::SLOT_VERTICES) as usize;
        assert!(slot < table.len() && c[3] >= table[slot][4] && c[3] + c[1] <= table[slot][4] + table[slot][5], "a command draws a range of its section's quads: {c:?}");
        if off == 0 {
            let k = cull::reference_key(&table[slot], &pass, &nodes).expect("the reference keeps what the GPU drew") % cull::BINS;
            assert!(k >= last, "the commands fall back to a nearer bin");
            last = k;
        }
    }
    if off == 0 {
        // the very commands of the reference (the faces and their runs included), as a set
        let mut gpu: Vec<[u32; 4]> = cmds[..n0].to_vec();
        let mut want = cull::reference_commands(&reference, 0);
        gpu.sort();
        want.sort();
        assert_eq!(gpu, want, "the GPU's commands are the reference's");
        assert_eq!(stats[0].quads, reference.quads as u64);
        assert_eq!(stats[0].quads_all, reference.all_quads as u64);
    }
    // the CPU path draws the same sections and nearly the same picture
    r.lod.set_gpu_driven(false);
    let (f_cpu, cpu_stats) = r.render(SKY, &p).unwrap();
    save("walk_cpu.png", &f_cpu);
    assert!((cpu_stats[0].drawn as i64 - stats[0].drawn as i64).abs() <= 3, "cpu {} gpu {}", cpu_stats[0].drawn, stats[0].drawn);
    let differing = f_gpu.rgba.chunks(4).zip(f_cpu.rgba.chunks(4)).filter(|(a, b)| a.iter().zip(b.iter()).any(|(x, y)| x.abs_diff(*y) > 6)).count();
    assert!(differing * 200 < (W * H) as usize, "{differing} of {} pixels differ between the GPU and the CPU path", W * H);
    // without the nodes ready nothing is drawn (the walk wants a ready chain)
    r.lod.set_gpu_driven(true);
    for n in &all {
        r.lod.set_node_ready(n.level, n.x, n.z, false);
    }
    let (_, none) = r.render(SKY, &p).unwrap();
    assert_eq!(none[0].drawn, 0, "no node is ready: {:?}", none[0]);
    drop(r);
    e.finish();
}

/// V2 thin dither: with the dither on, the GPU walk draws the reference's fade copies and marks the reference's children (the role in `firstVertex`), and the CPU
/// path, which pushes the same roles, draws nearly the same picture.
#[test]
fn the_gpu_walk_draws_the_references_fade_copies_and_child_roles() {
    use mc_lod::select::{pyramid, select, SelectParams};
    let Some(e) = env() else { return };
    let mut r = rig(&e);
    if !r.lod.gpu_driven() {
        eprintln!("SKIPPED: the device has no drawIndirectCount, the CPU path is the only one");
        drop(r);
        e.finish();
        return;
    }
    r.lod.set_gpu_readback(true).unwrap();
    let lm = [0xFFFF_FFFFu32; 256];
    let cam = (8.0f64, 30.0f64, 8.0f64);
    let q = 6.0;
    let sp = SelectParams::new(cam.0, cam.2, None, 700.0, q);
    let all = pyramid(&select(&sp), sp.top_level);
    for n in &all {
        let s = ground_section(SectionKey::new(0, n.level, n.x, 0, n.z), 4, 4);
        assert!(r.lod.upload(s.key.raw(), s.key.origin(), s.key.level(), &mesh(&s).solid, &mesh(&s).water));
        r.lod.set_node_ready(n.level, n.x, n.z, true);
    }
    let sel = Selection { enabled: true, quality_px: q as f32, focal_px: sp.focal_px as f32, top_level: sp.top_level as u32, cover: None, max_distance: 700.0, dither: true, ..Selection::default() };
    r.lod.set_selection(sel);
    let mut p = params(cam, [1.0, -0.15, 0.4], &lm);
    p.max_distance = 700.0;
    p.proj = perspective(70.0, W as f32 / H as f32, 0.05, 2000.0);
    let (f_gpu, stats) = r.render(SKY, &p).unwrap();
    save("dither_walk_gpu.png", &f_gpu);
    let (pass, table, nodes) = pass_of(&r, &p, sel, 1);
    let reference = cull::reference(&table, &pass, &nodes);
    let roles: Vec<u32> = reference.per_arena[0].iter().map(|s| s.4).collect();
    assert!(roles.iter().any(|&x| x & cull::ROLE_FADE != 0) && roles.iter().any(|&x| x & cull::ROLE_CHILD != 0), "the view crosses a band: {roles:?}");
    assert!((stats[0].drawn as i64 - reference.visible as i64).abs() <= 3, "gpu {} sections, reference {}", stats[0].drawn, reference.visible);
    let (ctl, cmds) = r.lod.gpu_pass(0, 0).expect("readback");
    let off: u32 = ctl[cull::CTL_COUNTS..cull::CTL_COUNTS + cull::KEYS].iter().zip(&reference.counts).map(|(a, b)| a.abs_diff(*b)).sum();
    assert!(off <= 6, "{off} sections are in other bins than the reference puts them");
    let n0 = ctl[cull::CTL_TOTALS] as usize;
    for c in &cmds[..n0] {
        let slot = (c[2] / cull::SLOT_VERTICES) as usize;
        assert!(c[2] % 8 == 0 && slot < table.len(), "firstVertex = slot * 32 + role * 8: {c:?}");
    }
    if off == 0 {
        let mut gpu: Vec<[u32; 4]> = cmds[..n0].to_vec();
        let mut want = cull::reference_commands(&reference, 0);
        gpu.sort();
        want.sort();
        assert_eq!(gpu, want, "the GPU's commands, roles included, are the reference's");
    }
    // the CPU path pushes the same roles
    r.lod.set_gpu_driven(false);
    let (f_cpu, cpu_stats) = r.render(SKY, &p).unwrap();
    save("dither_walk_cpu.png", &f_cpu);
    assert!((cpu_stats[0].drawn as i64 - stats[0].drawn as i64).abs() <= 3, "cpu {} gpu {}", cpu_stats[0].drawn, stats[0].drawn);
    let differing = f_gpu.rgba.chunks(4).zip(f_cpu.rgba.chunks(4)).filter(|(a, b)| a.iter().zip(b.iter()).any(|(x, y)| x.abs_diff(*y) > 6)).count();
    assert!(differing * 200 < (W * H) as usize, "{differing} of {} pixels differ between the GPU and the CPU path", W * H);
    drop(r);
    e.finish();
}

/// LOD-FIX-D: a node group that has just become ready is drawn with its birth codes: the GPU walk (the codes in `firstVertex`, the stamps in the node cells) draws the
/// reference's commands, stand-ins included, and the CPU path pushes the same role words.
#[test]
fn the_gpu_walk_gives_young_node_groups_their_birth_codes_and_keeps_the_stand_ins() {
    use mc_lod::select::{pyramid, select, SelectParams};
    let Some(e) = env() else { return };
    let mut r = rig(&e);
    if !r.lod.gpu_driven() {
        eprintln!("SKIPPED: the device has no drawIndirectCount, the CPU path is the only one");
        drop(r);
        e.finish();
        return;
    }
    r.lod.set_gpu_readback(true).unwrap();
    let lm = [0xFFFF_FFFFu32; 256];
    let cam = (8.0f64, 30.0f64, 8.0f64);
    let q = 6.0;
    let sp = SelectParams::new(cam.0, cam.2, None, 700.0, q);
    let all = pyramid(&select(&sp), sp.top_level);
    // the nodes become ready level by level, the coarse ones first and 350 ms apart (user 2026-11-25: only a swap over a stand-in that was drawn for a while is
    // crossfaded, a node drawn for the first time appears at once), so groups of every age are on show
    let top = sp.top_level as u32;
    let now = 1000 + 350 * top + 100;
    for n in &all {
        let s = ground_section(SectionKey::new(0, n.level, n.x, 0, n.z), 4, 4);
        assert!(r.lod.upload(s.key.raw(), s.key.origin(), s.key.level(), &mesh(&s).solid, &mesh(&s).water));
        r.lod.set_test_clock(Some(1000 + 350 * (top - n.level as u32)));
        r.lod.set_node_ready(n.level, n.x, n.z, true);
    }
    r.lod.set_test_clock(Some(now));
    let sel = Selection { enabled: true, quality_px: q as f32, focal_px: sp.focal_px as f32, top_level: sp.top_level as u32, cover: None, max_distance: 700.0, dither: false, birth_ms: cull::BIRTH_MS, now_ms: now, ..Selection::default() };
    r.lod.set_selection(sel);
    let mut p = params(cam, [1.0, -0.15, 0.4], &lm);
    p.max_distance = 700.0;
    p.proj = perspective(70.0, W as f32 / H as f32, 0.05, 2000.0);
    let (f_gpu, stats) = r.render(SKY, &p).unwrap();
    save("birth_walk_gpu.png", &f_gpu);
    let (pass, table, nodes) = pass_of(&r, &p, sel, 1);
    let reference = cull::reference(&table, &pass, &nodes);
    let roles: Vec<u32> = reference.per_arena[0].iter().map(|s| s.4).collect();
    let coded = |bit: u32| roles.iter().filter(|&&x| x & bit != 0).count();
    assert!(coded(cull::ROLE_FADE) > 0 && coded(cull::ROLE_CHILD) > 0, "the view shows stand-ins and their children: {roles:?}");
    assert!(roles.iter().any(|&x| (x >> cull::ROLE_CODE_F) & 15 != 0) && roles.iter().any(|&x| (x >> cull::ROLE_CODE_C) & 15 != 0), "codes are set: {roles:?}");
    assert!((stats[0].drawn as i64 - reference.visible as i64).abs() <= 3, "gpu {} sections, reference {}", stats[0].drawn, reference.visible);
    let (ctl, cmds) = r.lod.gpu_pass(0, 0).expect("readback");
    let off: u32 = ctl[cull::CTL_COUNTS..cull::CTL_COUNTS + cull::KEYS].iter().zip(&reference.counts).map(|(a, b)| a.abs_diff(*b)).sum();
    assert!(off <= 6, "{off} sections are in other bins than the reference puts them");
    let n0 = ctl[cull::CTL_TOTALS] as usize;
    for c in &cmds[..n0] {
        let slot = (c[2] / cull::SLOT_VERTICES) as usize;
        assert!(c[2] % 8 == 0 && slot < table.len(), "firstVertex = slot * SLOT_VERTICES + role word * 8: {c:?}");
    }
    if off == 0 {
        let mut gpu: Vec<[u32; 4]> = cmds[..n0].to_vec();
        let mut want = cull::reference_commands(&reference, 0);
        gpu.sort();
        want.sort();
        assert_eq!(gpu, want, "the GPU's commands, birth codes included, are the reference's");
    }
    // the CPU path pushes the same role words
    r.lod.set_gpu_driven(false);
    let (f_cpu, cpu_stats) = r.render(SKY, &p).unwrap();
    save("birth_walk_cpu.png", &f_cpu);
    assert!((cpu_stats[0].drawn as i64 - stats[0].drawn as i64).abs() <= 3, "cpu {} gpu {}", cpu_stats[0].drawn, stats[0].drawn);
    let differing = f_gpu.rgba.chunks(4).zip(f_cpu.rgba.chunks(4)).filter(|(a, b)| a.iter().zip(b.iter()).any(|(x, y)| x.abs_diff(*y) > 6)).count();
    assert!(differing * 200 < (W * H) as usize, "{differing} of {} pixels differ between the GPU and the CPU path", W * H);
    // later the groups have grown in: the stand-ins are gone
    r.lod.set_test_clock(Some(now + 500));
    r.lod.set_gpu_driven(true);
    let (_, grown) = r.render(SKY, &p).unwrap();
    assert!(grown[0].drawn <= stats[0].drawn, "grown in: {} sections drawn, young {}", grown[0].drawn, stats[0].drawn);
    drop(r);
    e.finish();
}

/// lod-order-2: a section that is replaced (the quick land -> populated swap) crossfades: the old mesh stays drawn as a ghost in the stand-in's role and the new one
/// takes the other pixels, the GPU walk draws the reference's commands, and after the fade only the new mesh is left (the ghost's slot is freed, the flags are gone).
#[test]
fn a_replaced_section_crossfades_with_its_ghost_on_the_gpu_walk_and_leaves_only_the_new_mesh_after_the_fade() {
    use mc_lod::select::{pyramid, select, SelectParams};
    let Some(e) = env() else { return };
    let mut r = rig(&e);
    if !r.lod.gpu_driven() {
        eprintln!("SKIPPED: the device has no drawIndirectCount, the CPU path is the only one");
        drop(r);
        e.finish();
        return;
    }
    r.lod.set_gpu_readback(true).unwrap();
    let lm = [0xFFFF_FFFFu32; 256];
    let cam = (8.0f64, 30.0f64, 8.0f64);
    let q = 6.0;
    let sp = SelectParams::new(cam.0, cam.2, None, 700.0, q);
    let all = pyramid(&select(&sp), sp.top_level);
    let sel_at = |now: u32| Selection { enabled: true, quality_px: q as f32, focal_px: sp.focal_px as f32, top_level: sp.top_level as u32, cover: None, max_distance: 700.0, dither: false, birth_ms: cull::BIRTH_MS, now_ms: now, ..Selection::default() };
    // everything ready long ago (a cold fill appears at once; nothing is a replacement yet)
    let t0 = 1000;
    r.lod.set_test_clock(Some(t0));
    r.lod.set_selection(sel_at(t0));
    for n in &all {
        let s = ground_section(SectionKey::new(0, n.level, n.x, 0, n.z), 4, 4);
        assert!(r.lod.upload(s.key.raw(), s.key.origin(), s.key.level(), &mesh(&s).solid, &mesh(&s).water));
        r.lod.set_node_ready(n.level, n.x, n.z, true);
    }
    let mut p = params(cam, [1.0, -0.15, 0.4], &lm);
    p.max_distance = 700.0;
    p.proj = perspective(70.0, W as f32 / H as f32, 0.05, 2000.0);
    let t1 = t0 + 5000;
    r.lod.set_test_clock(Some(t1));
    r.lod.set_selection(sel_at(t1));
    r.render(SKY, &p).unwrap();
    let (pass, table, nodes) = pass_of(&r, &p, sel_at(t1), 1);
    let plain = cull::reference(&table, &pass, &nodes);
    assert!(table.iter().all(|e| e[3] & cull::SWAP_FLAGS == 0), "a first upload carries no swap mark");
    // a drawn section with the plain role: replace it with another mesh
    let Some(victim) = plain.per_arena[0].iter().find(|s| s.4 == 0) else { panic!("no plainly drawn section") };
    let e0 = table[victim.1 as usize];
    let level = (e0[3] & 15) as u8;
    let (nx, nz) = (e0[0] as i32 >> (5 + level), e0[2] as i32 >> (5 + level));
    let key = SectionKey::new(0, level, nx, 0, nz);
    let new = ground_section(key, 6, 4);
    let t2 = t1 + 10;
    r.lod.set_test_clock(Some(t2));
    r.lod.set_selection(sel_at(t2));
    assert!(r.lod.upload(key.raw(), key.origin(), key.level(), &mesh(&new).solid, &mesh(&new).water));
    // 100 ms into the fade
    let t3 = t2 + 100;
    r.lod.set_test_clock(Some(t3));
    r.lod.set_selection(sel_at(t3));
    let (_, stats) = r.render(SKY, &p).unwrap();
    let (pass, table, nodes) = pass_of(&r, &p, sel_at(t3), 1);
    assert_eq!(table.iter().filter(|e| e[3] & cull::SWAP_FLAGS == cull::SWAP_GHOST).count(), 1, "one ghost");
    assert_eq!(table.iter().filter(|e| e[3] & cull::SWAP_FLAGS == cull::SWAP_NEW).count(), 1, "one new mesh");
    let fading = cull::reference(&table, &pass, &nodes);
    assert_eq!(fading.visible, plain.visible + 1, "both meshes are drawn during the fade");
    let code = cull::birth_code(cull::BIRTH_MS, t3, t2);
    let roles: Vec<u32> = fading.per_arena[0].iter().map(|s| s.4).collect();
    assert!(roles.contains(&cull::pack_role(cull::ROLE_FADE, 0, code)), "the ghost is the stand-in: {roles:?}");
    assert!(roles.iter().any(|&x| x & cull::ROLE_BIRTH != 0 && (x >> cull::ROLE_CODE_C) & 15 == code), "the new mesh takes the other pixels: {roles:?}");
    assert!((stats[0].drawn as i64 - fading.visible as i64).abs() <= 3, "gpu {} sections, reference {}", stats[0].drawn, fading.visible);
    let (ctl, cmds) = r.lod.gpu_pass(0, 0).expect("readback");
    let off: u32 = ctl[cull::CTL_COUNTS..cull::CTL_COUNTS + cull::KEYS].iter().zip(&fading.counts).map(|(a, b)| a.abs_diff(*b)).sum();
    assert!(off <= 6, "{off} sections are in other bins than the reference puts them");
    if off == 0 {
        let n0 = ctl[cull::CTL_TOTALS] as usize;
        let mut gpu: Vec<[u32; 4]> = cmds[..n0].to_vec();
        let mut want = cull::reference_commands(&fading, 0);
        gpu.sort();
        want.sort();
        assert_eq!(gpu, want, "the GPU's commands, swap roles included, are the reference's");
    }
    // the CPU path draws the ghost as well
    r.lod.set_gpu_driven(false);
    let (_, cpu) = r.render(SKY, &p).unwrap();
    assert!((cpu[0].drawn as i64 - stats[0].drawn as i64).abs() <= 3, "cpu {} gpu {}", cpu[0].drawn, stats[0].drawn);
    r.lod.set_gpu_driven(true);
    // after the fade: the ghost is retired, the flags are gone
    let t4 = t2 + cull::BIRTH_MS + 200;
    r.lod.set_test_clock(Some(t4));
    r.lod.set_selection(sel_at(t4));
    r.render(SKY, &p).unwrap();
    let (pass, table, nodes) = pass_of(&r, &p, sel_at(t4), 1);
    assert!(table.iter().all(|e| e[3] & cull::SWAP_FLAGS == 0), "no swap mark is left");
    let done = cull::reference(&table, &pass, &nodes);
    assert_eq!(done.visible, plain.visible, "only the new mesh is drawn");
    // the level crossfade off: a replacement is an instant swap (no ghost)
    r.lod.set_level_blend(0);
    let new2 = ground_section(key, 5, 4);
    assert!(r.lod.upload(key.raw(), key.origin(), key.level(), &mesh(&new2).solid, &mesh(&new2).water));
    r.render(SKY, &p).unwrap();
    let (_, table, _) = pass_of(&r, &p, sel_at(t4), 1);
    assert!(table.iter().all(|e| e[3] & cull::SWAP_FLAGS == 0), "Level Blend 0: no ghost");
    drop(r);
    e.finish();
}

/// LOD-FIX-D: with the `lod_fade` gate off the renderer draws exactly what it draws with no birth length at all (the old walk and shader: nodes appear at once), on
/// both paths, whatever the selection says; on, the same scene differs (the stand-ins and the dithered newcomers).
#[test]
fn the_fade_in_setting_off_is_a_no_op() {
    use mc_lod::select::{pyramid, select, SelectParams};
    let Some(e) = env() else { return };
    let mut r = rig(&e);
    let lm = [0xFFFF_FFFFu32; 256];
    let cam = (8.0f64, 30.0f64, 8.0f64);
    let q = 6.0;
    let sp = SelectParams::new(cam.0, cam.2, None, 700.0, q);
    let all = pyramid(&select(&sp), sp.top_level);
    // (level by level, 350 ms apart: the swaps over stand-ins that were drawn for a while are what crossfades, user 2026-11-25)
    let top = sp.top_level as u32;
    for n in &all {
        let s = ground_section(SectionKey::new(0, n.level, n.x, 0, n.z), 4, 4);
        assert!(r.lod.upload(s.key.raw(), s.key.origin(), s.key.level(), &mesh(&s).solid, &mesh(&s).water));
        r.lod.set_test_clock(Some(1000 + 350 * (top - n.level as u32)));
        r.lod.set_node_ready(n.level, n.x, n.z, true);
    }
    r.lod.set_test_clock(Some(1000 + 350 * top + 100));
    let sel = |birth_ms: u32| Selection { enabled: true, quality_px: q as f32, focal_px: sp.focal_px as f32, top_level: sp.top_level as u32, cover: None, max_distance: 700.0, dither: false, birth_ms, ..Selection::default() };
    let mut p = params(cam, [1.0, -0.15, 0.4], &lm);
    p.max_distance = 700.0;
    p.proj = perspective(70.0, W as f32 / H as f32, 0.05, 2000.0);
    let mut pictures = Vec::new();
    for gpu in [true, false] {
        r.lod.set_gpu_driven(gpu);
        r.lod.set_birth_fade(false);
        r.lod.set_selection(sel(cull::BIRTH_MS));
        let (off, _) = r.render(SKY, &p).unwrap();
        r.lod.set_selection(sel(0));
        let (plain, _) = r.render(SKY, &p).unwrap();
        assert_eq!(off.rgba, plain.rgba, "gpu {gpu}: the gate off draws what no birth length draws");
        // (V2-6: a Level Blend of 0 is the hard switch, pixel for pixel, whatever the selection's band says)
        r.lod.set_level_blend(0);
        r.lod.set_selection(Selection { dither: true, ..sel(cull::BIRTH_MS) });
        let (band_off, _) = r.render(SKY, &p).unwrap();
        assert_eq!(band_off.rgba, plain.rgba, "gpu {gpu}: Level Blend 0 is the hard level switch");
        r.lod.set_level_blend(10);
        r.lod.set_birth_fade(true);
        r.lod.set_selection(sel(0));
        let (zero, _) = r.render(SKY, &p).unwrap();
        assert_eq!(zero.rgba, plain.rgba, "gpu {gpu}: no length is the plain walk with the gate on too");
        r.lod.set_selection(sel(cull::BIRTH_MS));
        let (on, _) = r.render(SKY, &p).unwrap();
        pictures.push((plain, on));
    }
    for (gpu, (plain, on)) in [true, false].into_iter().zip(&pictures) {
        let differing = plain.rgba.chunks(4).zip(on.rgba.chunks(4)).filter(|(a, b)| a != b).count();
        assert!(differing > 100, "gpu {gpu}: the fade is on and the nodes are young: {differing} pixels differ");
    }
    drop(r);
    e.finish();
}

/// Median of the CPU milliseconds the passes of a frame take to record with `n` sections resident (one quad each, all in a field in front of the camera).
fn record_ms(e: &Env, n: usize, gpu: bool) -> (f64, f64, LodStats) {
    let mut r = rig(e);
    r.lod.set_gpu_driven(gpu);
    for i in 0..n {
        let (x, z) = ((i % 160) as i32 - 80, (i / 160) as i32);
        let key = SectionKey::new(0, 0, x, 0, z + 2);
        assert!(tiny_upload(&r, key), "section {i}");
    }
    let lm = [0xFFFF_FFFFu32; 256];
    let p = params((0.0, 40.0, 0.0), [0.0, -0.3, 1.0], &lm);
    let (_, stats) = r.render(SKY, &p).unwrap();
    let (cpu, wall) = r.bench(SKY, &p, 12).unwrap();
    let med = cpu[cpu.len() / 2];
    drop(r);
    (med, wall, stats[0])
}

use render_vk::lod::LodStats;

#[test]
fn recording_the_pass_costs_the_same_with_a_few_sections_and_with_twenty_thousand() {
    let Some(e) = env_with(false) else { return };
    let (small, w_small, s_small) = record_ms(&e, 500, true);
    let (big, w_big, s_big) = record_ms(&e, 20000, true);
    let (cpu_small, _, _) = record_ms(&e, 500, false);
    let (cpu_big, _, c_big) = record_ms(&e, 20000, false);
    let gpu_path = {
        let r = rig(&e);
        let on = r.lod.gpu_driven();
        drop(r);
        on
    };
    eprintln!(
        "lod record CPU ms (median of 12 frames, two layers): {} path 500 sections {small:.3}, 20000 sections {big:.3} (drawn {} / {}); CPU path 500 sections {cpu_small:.3}, 20000 sections {cpu_big:.3} (drawn {} / {}); \
         submission wall per frame (software rasteriser, indicative): {w_small:.2} / {w_big:.2} ms",
        if gpu_path { "GPU" } else { "CPU (no drawIndirectCount here)" },
        s_big.drawn,
        s_big.sections,
        c_big.drawn,
        c_big.sections
    );
    if gpu_path {
        assert!(big < small + 0.5, "the pass records in {big:.3} ms with 20000 sections and {small:.3} ms with 500");
        assert!(big < 0.5, "recording 20000 sections takes {big:.3} ms of CPU");
        assert!(s_big.sections >= 19000 && s_small.sections >= 499, "{s_small:?} {s_big:?}");
    }
    e.finish();
}

#[test]
fn a_full_table_refuses_more_sections_and_a_removed_slot_is_reused() {
    let Some(e) = env() else { return };
    let r = rig(&e);
    let n = cull::MAX_SECTIONS;
    for i in 0..n {
        let key = SectionKey::new(0, 0, (i % 256) as i32, 0, (i / 256) as i32);
        assert!(tiny_upload(&r, key), "{i}");
    }
    assert!(!tiny_upload(&r, SectionKey::new(0, 0, 0, 1, 0)), "past the table: refused, no panic");
    assert_eq!(r.lod.stats().dropped_uploads, 1);
    r.lod.remove(SectionKey::new(0, 0, 3, 0, 0).raw());
    assert!(tiny_upload(&r, SectionKey::new(0, 0, 0, 1, 0)), "the freed slot is used again");
    // replacing a section keeps its slot
    assert!(tiny_upload(&r, SectionKey::new(0, 0, 0, 1, 0)));
    assert_eq!(r.lod.stats().resident as usize, n);
    r.lod.clear();
    assert_eq!(r.lod.stats().resident, 0);
    drop(r);
    e.finish();
}

#[test]
fn an_empty_renderer_and_a_cleared_one_draw_nothing_and_do_not_fail() {
    let Some(e) = env() else { return };
    let mut r = rig(&e);
    let lm = [0xFFFF_FFFFu32; 256];
    let p = params((0.0, 40.0, 0.0), [0.0, -0.3, 1.0], &lm);
    let (f, stats) = r.render(SKY, &p).unwrap();
    assert_eq!((stats[0].drawn, stats[1].drawn), (0, 0));
    assert!((0..H).flat_map(|y| (0..W).map(move |x| (x, y))).all(|(x, y)| is_sky(px(&f, x, y))));
    let s = ground_section(SectionKey::new(0, 0, 0, 0, 2), 8, 8);
    upload(&r, &s);
    r.lod.clear();
    let (_, stats) = r.render(SKY, &p).unwrap();
    assert_eq!(stats[0].drawn, 0);
    drop(r);
    e.finish();
}

#[test]
fn a_cleared_renderer_gives_its_quad_arenas_back_and_a_later_section_makes_a_new_one() {
    let Some(e) = env() else { return };
    let mut r = rig(&e);
    let lm = [0xFFFF_FFFFu32; 256];
    let p = params((0.0, 40.0, 0.0), [0.0, -0.3, 1.0], &lm);
    upload(&r, &ground_section(SectionKey::new(0, 0, 0, 0, 2), 8, 8));
    r.render(SKY, &p).unwrap();
    assert!(r.lod.stats().arenas > 0);
    r.lod.clear();
    // the frees are held back for the frames in flight: a few frames later the arenas are gone
    for _ in 0..8 {
        r.render(SKY, &p).unwrap();
    }
    assert_eq!(r.lod.stats().arenas, 0, "LOD off frees its quad memory");
    // and the renderer still works
    upload(&r, &ground_section(SectionKey::new(0, 0, 0, 0, 2), 8, 8));
    let (_, stats) = r.render(SKY, &p).unwrap();
    assert!(r.lod.stats().arenas > 0 && stats[0].drawn > 0);
    drop(r);
    e.finish();
}

#[test]
fn face_culling_draws_fewer_quads_and_changes_no_pixel_on_either_path() {
    let Some(e) = env() else { return };
    let mut r = rig(&e);
    let lm = [0xFFFF_FFFFu32; 256];
    // a field of slabs of different heights (their side faces show where one is higher than the next), with water over some
    for z in 0..6 {
        for x in -3..3 {
            let top = 4 + ((x + 3 + z) % 3) as usize * 7;
            let s = ground_section(SectionKey::new(0, 0, x, 0, z + 1), top, if (x + z) % 2 == 0 { top + 2 } else { top });
            upload(&r, &s);
        }
    }
    // cameras: above the field looking along it, inside a slab's column looking sideways, below the ground looking up, and far to the side
    let views: [((f64, f64, f64), [f32; 3]); 4] = [((8.0, 50.0, -20.0), [0.1, -0.35, 1.0]), ((8.0, 6.0, 40.0), [1.0, 0.05, 0.3]), ((8.0, -30.0, 60.0), [0.2, 0.6, 1.0]), ((-200.0, 40.0, 100.0), [1.0, -0.1, 0.1])];
    for gpu in [true, false] {
        r.lod.set_gpu_driven(gpu);
        if gpu && !r.lod.gpu_driven() {
            continue;
        }
        let mode = if gpu { "gpu" } else { "cpu" };
        for (i, (cam, dir)) in views.iter().enumerate() {
            let p = params(*cam, *dir, &lm);
            r.lod.set_face_culling(false);
            let (all, s_all) = r.render(SKY, &p).unwrap();
            r.lod.set_face_culling(true);
            let (culled, s_cull) = r.render(SKY, &p).unwrap();
            save(&format!("facecull_{mode}_{i}.png"), &culled);
            let differing = all.rgba.iter().zip(&culled.rgba).filter(|(a, b)| a != b).count();
            assert_eq!(differing, 0, "{mode} path, view {i}: {differing} bytes differ with the faces culled");
            assert!(s_all[0].drawn > 0, "view {i} sees sections: {:?}", s_all[0]);
            assert_eq!(s_all[0].quads, s_all[0].quads_all, "without the culling every quad of a visible section is drawn");
            assert!(s_cull[0].quads <= s_all[0].quads, "view {i}: {} of {}", s_cull[0].quads, s_all[0].quads);
            if i == 0 {
                assert!(s_cull[0].quads * 10 < s_all[0].quads * 8, "from above, a good part of the quads face away: {} of {}", s_cull[0].quads, s_all[0].quads);
            }
            eprintln!("{mode} path, view {i}: quads drawn {} of {}", s_cull[0].quads, s_all[0].quads);
        }
    }
    r.lod.set_gpu_driven(true);
    drop(r);
    e.finish();
}


/// LOD-G1: a ridge of tall sections with a low field behind it. Over a camera path (steps, turns, a jump that is a cut, a view from above the ridge) the
/// picture with the occlusion test is the picture without it on every pose and on the repeats of a pose (when the `seen` flags are warm), and behind the ridge
/// the test finds sections hidden.
#[test]
fn occlusion_hides_the_field_behind_a_ridge_and_changes_no_pixel_over_a_camera_path() {
    let Some(e) = env() else { return };
    let mut r = rig(&e);
    if !r.lod.gpu_driven() {
        drop(r);
        e.finish();
        return;
    }
    let lm = [0xFFFF_FFFFu32; 256];
    // (the picture is 160 x 120: a box covers a larger share of it than in the game)
    r.lod.set_hiz_share(0.25);
    for x in -4..4 {
        upload(&r, &ground_section(SectionKey::new(0, 0, x, 0, 2), 32, 32));
        upload(&r, &ground_section(SectionKey::new(0, 0, x, 1, 2), 20, 20));
        for z in 3..13 {
            upload(&r, &ground_section(SectionKey::new(0, 0, x, 0, z), 4, if (x + z) % 3 == 0 { 6 } else { 4 }));
        }
    }
    // (cameras are not too near the sections: a box across the near plane is drawn first, never tested)
    let path: [((f64, f64, f64), [f32; 3]); 12] = [
        ((0.0, 10.0, -40.0), [0.0, 0.0, 1.0]),
        ((3.0, 10.0, -40.0), [0.0, 0.0, 1.0]),
        ((3.0, 10.0, -38.0), [0.1, 0.0, 1.0]),
        ((3.0, 10.0, -38.0), [0.5, 0.0, 1.0]),
        ((-10.0, 12.0, -40.0), [0.2, 0.05, 1.0]),
        // a jump: a cut
        ((100.0, 10.0, -150.0), [-0.3, 0.0, 1.0]),
        ((100.0, 10.0, -150.0), [-0.3, 0.0, 1.0]),
        // above the ridge, looking down at the field
        ((0.0, 120.0, 20.0), [0.0, -0.5, 1.0]),
        ((2.0, 120.0, 22.0), [0.0, -0.5, 1.0]),
        ((0.0, 70.0, -60.0), [0.0, -0.15, 1.0]),
        // along the ridge
        ((-150.0, 20.0, 70.0), [1.0, 0.0, 0.3]),
        ((0.0, 10.0, -40.0), [0.0, 0.0, 1.0]),
    ];
    let mut hidden_seen = 0u32;
    let mut off_quads = 0u64;
    let mut on_quads = 0u64;
    for (i, (cam, dir)) in path.iter().enumerate() {
        let p = params(*cam, *dir, &lm);
        r.lod.set_hiz(false);
        let (off, s_off) = r.render(SKY, &p).unwrap();
        r.lod.set_hiz(true);
        // (twice: the second time the flags of the first are there)
        for repeat in 0..2 {
            let (on, s_on) = r.render(SKY, &p).unwrap();
            save(&format!("hiz_{i}_{repeat}.png"), &on);
            let differing = off.rgba.iter().zip(&on.rgba).filter(|(a, b)| a != b).count();
            assert_eq!(differing, 0, "pose {i} repeat {repeat}: {differing} bytes differ with the occlusion test ({:?})", s_on[0]);
            assert!(s_on[0].hiz, "pose {i}: the pass is two-phase");
            assert!(s_on[0].drawn <= s_off[0].drawn, "pose {i}: {} drawn with the test, {} without", s_on[0].drawn, s_off[0].drawn);
            if repeat == 1 {
                hidden_seen += s_on[0].hiz_hidden;
                off_quads += s_off[0].quads;
                on_quads += s_on[0].quads;
            }
            if i == 0 && repeat == 1 {
                assert!(s_on[0].hiz_hidden >= 20, "behind the ridge the field is hidden: {:?}", s_on[0]);
                assert!(s_on[0].drawn * 2 < s_off[0].drawn, "less than half is drawn: {:?} against {:?}", s_on[0], s_off[0]);
            }
        }
    }
    // a pseudo-random walk (steps small and large, turns, both box shares): the pictures stay the same
    let mut seed = 0x2545_F491_4F6C_DD1Du64;
    let mut next = |lo: f64, hi: f64| {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        lo + (hi - lo) * ((seed >> 11) as f64 / (1u64 << 53) as f64)
    };
    let mut cam = (0.0f64, 30.0f64, -60.0f64);
    for i in 0..30 {
        let jump = i % 7 == 6;
        let step = if jump { 120.0 } else { 6.0 };
        cam = (cam.0 + next(-step, step), (cam.1 + next(-step, step)).clamp(3.0, 150.0), (cam.2 + next(-step, step)).clamp(-160.0, 20.0));
        let dir = [next(-0.6, 0.6) as f32, next(-0.5, 0.2) as f32, 1.0];
        let p = params(cam, dir, &lm);
        r.lod.set_hiz_share(if i % 2 == 0 { 0.25 } else { 0.01 });
        r.lod.set_hiz(false);
        let (off, _) = r.render(SKY, &p).unwrap();
        r.lod.set_hiz(true);
        let (on, s_on) = r.render(SKY, &p).unwrap();
        let differing = off.rgba.iter().zip(&on.rgba).filter(|(a, b)| a != b).count();
        assert_eq!(differing, 0, "walk step {i} at {cam:?}: {differing} bytes differ ({:?})", s_on[0]);
    }
    eprintln!("occlusion over the path: quads drawn {on_quads} of {off_quads}, {hidden_seen} candidate sections found hidden");
    assert!(on_quads < off_quads);
    drop(r);
    e.finish();
}

/// LOD-G1: what the frame holds before the pass (the real terrain, drawn first in the game) occludes the sections too: with a wall of depth in front of the
/// camera nothing behind it can show, the test finds every candidate hidden, and the picture is the empty one either way.
#[test]
fn terrain_drawn_before_the_pass_hides_the_sections_behind_it() {
    let Some(e) = env() else { return };
    let mut r = rig(&e);
    if !r.lod.gpu_driven() {
        drop(r);
        e.finish();
        return;
    }
    let lm = [0xFFFF_FFFFu32; 256];
    r.lod.set_hiz_share(0.25);
    for x in -4..4 {
        for z in 3..13 {
            upload(&r, &ground_section(SectionKey::new(0, 0, x, 0, z), 4 + (x + 4) as usize, 4));
        }
    }
    let p = params((0.0, 20.0, -40.0), [0.0, -0.1, 1.0], &lm);
    // (reverse-Z: a point 25 blocks away has about 0.05 / 25 = 0.002)
    r.set_clear_depth(0.002);
    r.lod.set_hiz(false);
    let (off, s_off) = r.render(SKY, &p).unwrap();
    assert!(off.rgba.chunks(4).all(|px| is_sky([px[0], px[1], px[2], px[3]])), "nothing shows behind the wall");
    r.lod.set_hiz(true);
    // (the first frame is a cut: everything is drawn first, and the picture is the same)
    let (first, s_first) = r.render(SKY, &p).unwrap();
    assert_eq!(off.rgba, first.rgba);
    assert_eq!(s_first[0].hiz_candidates, 0, "a cut tests nothing: {:?}", s_first[0]);
    for repeat in 0..2 {
        let (on, s_on) = r.render(SKY, &p).unwrap();
        assert_eq!(off.rgba, on.rgba, "repeat {repeat}");
        assert!(s_on[0].hiz && s_on[0].hiz_candidates > 0, "{:?}", s_on[0]);
        assert_eq!(s_on[0].hiz_hidden, s_on[0].hiz_candidates, "every candidate is behind the wall: {:?}", s_on[0]);
        assert!(s_on[0].drawn < s_off[0].drawn / 4, "{:?} against {:?}", s_on[0], s_off[0]);
    }
    // without the wall the same sections show
    r.set_clear_depth(0.0);
    let (open, s_open) = r.render(SKY, &p).unwrap();
    assert!(open.rgba.chunks(4).any(|px| !is_sky([px[0], px[1], px[2], px[3]])));
    assert!(s_open[0].hiz_hidden < s_open[0].hiz_candidates || s_open[0].hiz_candidates == 0 || s_open[0].drawn > 0);
    drop(r);
    e.finish();
}

// ----- LK-2: the tile array, tiers A / B / C

fn luma(c: [u8; 4]) -> f64 {
    0.299 * c[0] as f64 + 0.587 * c[1] as f64 + 0.114 * c[2] as f64
}

/// A solid-colour chain for tile layers (16 texels a side, all levels).
fn solid_chain(rgba: [u8; 4]) -> Vec<Vec<u8>> {
    (0..5).map(|l| (0..(16usize >> l).pow(2)).flat_map(|_| rgba).collect()).collect()
}

#[test]
fn a_far_stone_field_has_no_grain_and_a_block_of_sixteen_pixels_is_point_sampled() {
    let Some(e) = env() else { return };
    let mut r = rig(&e);
    let lm = [0xFFFF_FFFFu32; 256];
    let s = ground_section(SectionKey::new(0, 0, 0, 0, 0), 8, 8);
    upload(&r, &s);
    // far: about one pixel a block (the camera 100 blocks off, looking down at the slab's middle): level 0 has NO grain (far-look slice, user 2026-11-18): the
    // filtered purple mean of the checker, flat, whatever the distance
    let p = params((16.0, 70.0, -60.0), [0.0, -62.0, 76.0], &lm);
    let (f, _) = r.render(SKY, &p).unwrap();
    save("lk2_far.png", &f);
    let mut lumas = Vec::new();
    let (mut sr, mut sb) = (0.0, 0.0);
    for y in H / 2 - 3..H / 2 + 3 {
        for x in W / 2 - 3..W / 2 + 3 {
            let c = px(&f, x, y);
            assert!(!is_sky(c), "the slab's middle is in the picture");
            lumas.push(luma(c));
            sr += c[0] as f64;
            sb += c[2] as f64;
        }
    }
    let n = lumas.len() as f64;
    let mean = lumas.iter().sum::<f64>() / n;
    let std = (lumas.iter().map(|l| (l - mean) * (l - mean)).sum::<f64>() / n).sqrt();
    assert!(std < 4.0, "level 0 carries no grain: luminance std {std:.1}");
    assert!(sr / n > 50.0 && sb / n > 50.0, "both colours of the tile are in the mean: r {:.0} b {:.0}", sr / n, sb / n);

    // near: a block is 16 pixels (the camera 5.4 blocks up), a texel one pixel (rate 1): tier A, the level-0 texels point sampled, no blended pixel
    let near = params((16.0, 13.36, 16.0), [0.0, -1.0, 0.001], &lm);
    let (f, _) = r.render(SKY, &near).unwrap();
    save("lk2_near.png", &f);
    let (mut red, mut blue, mut other) = (0, 0, 0);
    for y in 0..H {
        for x in 0..W {
            let c = px(&f, x, y);
            if c[0] >= 250 && c[1] <= 5 && c[2] <= 5 {
                red += 1;
            } else if c[0] <= 5 && c[1] <= 5 && c[2] >= 250 {
                blue += 1;
            } else {
                other += 1;
            }
        }
    }
    assert_eq!(other, 0, "every pixel is a texel of the tile (point sampled): {other} others of {} (red {red}, blue {blue})", W * H);
    assert!(red > 4000 && blue > 4000, "red {red} blue {blue}");
    drop(r);
    e.finish();
}

/// The classes of the checker tile's pixels: red, blue, or neither.
fn checker_class(c: [u8; 4]) -> u8 {
    if c[0] > 150 && c[2] < 100 {
        1
    } else if c[2] > 150 && c[0] < 100 {
        2
    } else {
        0
    }
}

/// The run lengths (pixels) of the checker's cells along row `y` between `x0` and `x1`, the first and the last run dropped (they are cut by the window).
fn checker_runs(f: &render_vk::Frame, y: u32, x0: u32, x1: u32) -> Vec<u32> {
    let mut runs = Vec::new();
    let (mut cur, mut len) = (checker_class(px(f, x0, y)), 0u32);
    for x in x0..x1 {
        let c = checker_class(px(f, x, y));
        if c == cur {
            len += 1;
        } else {
            runs.push(len);
            cur = c;
            len = 1;
        }
    }
    runs.remove(0);
    runs
}

/// Far-look slice (user 2026-11-18): a voxel of a far level shows its block texture ONCE over the face (the checker's two cells a side, not one per block), and the
/// voxels differ by the subtle fixed variation (at most 5 %, so the red stays red). Level 0 keeps the tile per block and has no variation.
#[test]
fn a_far_level_stretches_the_tile_once_per_voxel_with_a_subtle_variation_and_level_0_keeps_it_per_block() {
    let Some(e) = env() else { return };
    let mut r = rig(&e);
    let lm = [0xFFFF_FFFFu32; 256];
    // level 2: voxels of 4 blocks, the slab's top 8 voxels = 32 blocks up; the camera 12 blocks above it looking straight down: about 7.1 pixels a block
    upload(&r, &ground_section(SectionKey::new(0, 2, 0, 0, 0), 8, 8));
    let p = params((64.0, 44.0, 64.0), [0.0, -1.0, 0.001], &lm);
    let (f, _) = r.render(SKY, &p).unwrap();
    save("far_look_l2.png", &f);
    // one cell of the checker is 8 of the tile's 16 texels = half a voxel = 2 blocks = about 14 pixels (a tile per BLOCK would give 3.6 pixel cells)
    let px_per_block = (H as f64 / 2.0) / (12.0 * (35.0f64).to_radians().tan());
    let want = 2.0 * px_per_block;
    let runs = checker_runs(&f, H / 2, 20, W - 20);
    assert!(runs.len() >= 3, "{runs:?}");
    for &run in &runs {
        assert!((run as f64 - want).abs() < want * 0.2, "a cell is {want:.1} px wide, got the runs {runs:?}");
    }
    // the variation: the reds are not one value (the 4 steps of at most 5 %), and stay near the tile's colour
    let mut reds = std::collections::BTreeSet::new();
    for y in 0..H {
        for x in 0..W {
            let c = px(&f, x, y);
            if checker_class(c) == 1 {
                assert!(c[0] >= 236 && c[1] <= 8 && c[2] <= 8, "{c:?}");
                reds.insert(c[0]);
            }
        }
    }
    assert!(reds.len() >= 2, "the voxels differ: {reds:?}");

    // level 0 from the same relative height: a cell is half a block, and every red pixel is exactly the tile's red (no variation, no grain)
    drop(r);
    let mut r0 = rig(&e);
    upload(&r0, &ground_section(SectionKey::new(0, 0, 0, 0, 0), 8, 8));
    let near = params((16.0, 13.36, 16.0), [0.0, -1.0, 0.001], &lm);
    let (g, _) = r0.render(SKY, &near).unwrap();
    let mut reds0 = std::collections::BTreeSet::new();
    for y in 0..H {
        for x in 0..W {
            let c = px(&g, x, y);
            if checker_class(c) == 1 {
                reds0.insert(c);
            }
        }
    }
    assert_eq!(reds0.len(), 1, "level 0 has no variation: {reds0:?}");
    drop(r0);
    e.finish();
}

#[test]
fn an_animated_layer_changes_the_picture_after_set_tile_layer_and_a_bad_chain_is_ignored() {
    let Some(e) = env() else { return };
    let mut r = rig(&e);
    let lm = [0xFFFF_FFFFu32; 256];
    upload(&r, &ground_section(SectionKey::new(0, 0, 0, 0, 0), 8, 8));
    let near = params((16.0, 13.36, 16.0), [0.0, -1.0, 0.001], &lm);
    let (before, _) = r.render(SKY, &near).unwrap();
    let all = |f: &render_vk::Frame, c: [u8; 3]| (0..H).flat_map(|y| (0..W).map(move |x| (x, y))).all(|(x, y)| px(f, x, y)[..3].iter().zip(c).all(|(a, b)| a.abs_diff(b) <= 2));
    assert!(!all(&before, [0, 255, 0]));
    // a chain of the wrong size and a layer past the table change nothing (and do not fail)
    r.lod.set_tile_layer(1, vec![vec![1, 2, 3]]);
    r.lod.set_tile_layer(900, solid_chain([0, 255, 0, 255]));
    let (same, _) = r.render(SKY, &near).unwrap();
    assert_eq!(before.rgba, same.rgba);
    // the real chain: the whole picture is the new frame (applied in the next frame's prepare)
    r.lod.set_tile_layer(1, solid_chain([0, 255, 0, 255]));
    let (after, _) = r.render(SKY, &near).unwrap();
    assert!(all(&after, [0, 255, 0]), "the layer shows its new frame");
    // and it stays (the frame slot's staging is reused)
    let (again, _) = r.render(SKY, &near).unwrap();
    assert_eq!(after.rgba, again.rgba);
    drop(r);
    e.finish();
}

// ----- LK-3: foliage

const LEAVES: u16 = 18;

fn leaf_table() -> ClassTable {
    let mut t = table();
    t.set(LEAVES, Class::Translucent, false);
    t.set_leaves(LEAVES, true);
    t
}

/// A slab of leaves one voxel thick at y = 7 over the whole section (its top face is at y = 8, depth 1: two layers).
fn leaf_slab() -> Section {
    let mut v = vec![0u32; mc_lod::SECTION_VOLUME];
    for z in 0..32 {
        for x in 0..32 {
            v[voxel::index(x, 7, z)] = voxel::pack(LEAVES << 4, 1, 0xF0);
        }
    }
    Section::from_voxels(SectionKey::new(0, 0, 0, 0, 0), Source::Real, 1, v, &leaf_table())
}

/// The rig with tile 3 = leaves (cut-out + foliage flags) whose level 0 is `level0` (16 x 16 RGBA) and whose other levels are a flat green of coverage 128.
fn leaf_rig(e: &Env, level0: Vec<u8>) -> LodReplay {
    let mut r = LodReplay::new(&e.device, W, H).unwrap();
    let (rgba, w, h) = atlas();
    r.set_atlas(w, h, &rgba).unwrap();
    let mut t = tables();
    for face in 0..6 {
        t.faces[((LEAVES as usize) << 4) * 6 + face] = 3;
    }
    t.tiles.push([3, 16, 0xFF28_C828, 1 | 4]);
    let mut chain = solid_chain([40, 200, 40, 128]);
    chain[0] = level0;
    t.images.push(chain);
    r.lod.set_tables(&t).unwrap();
    let s = leaf_slab();
    let m = mesh_section(&s, &Neighbors::default(), &leaf_table(), &|_, _| false);
    assert!(m.solid.iter().any(|q| q[0] >> 30 == 0 && (q[0] >> 25) & 7 == 1), "the top face has depth 1");
    assert!(r.lod.upload(s.key.raw(), s.key.origin(), s.key.level(), &m.solid, &m.water));
    r
}

/// The share of sky pixels in the window `(x0, y0, w, h)`.
fn sky_fraction(f: &render_vk::Frame, x0: u32, y0: u32, w: u32, h: u32) -> f64 {
    let sky = (y0..y0 + h).flat_map(|y| (x0..x0 + w).map(move |x| (x, y))).filter(|&(x, y)| is_sky(px(f, x, y))).count();
    sky as f64 / (w * h) as f64
}

#[test]
fn a_far_leaf_slab_shows_the_sky_with_the_chance_the_layers_leave_it() {
    let Some(e) = env() else { return };
    // every level has half coverage (a = 128 / 255): the sky shows through (1 - a)^n of the pixels, n = 1 for a single leaf block at level 0 (LOD-PT0718-B: its inner layers are real faces)
    let mut r = leaf_rig(&e, solid_chain([40, 200, 40, 128])[0].clone());
    let lm = [0xFFFF_FFFFu32; 256];
    // about four pixels a block (tier B): the camera 21 blocks over the slab's top
    let p = params((16.0, 29.0, 16.0), [0.0, -1.0, 0.001], &lm);
    let (f, _) = r.render(SKY, &p).unwrap();
    save("lk3_far.png", &f);
    let a = 128.0f64 / 255.0;
    // (LOD-PT0718-B: a level-0 face in front of real inner faces counts one layer: the geometry behind the hole is drawn, not stood for)
    let layers = 1.0f64;
    let want = (1.0 - a).powf(layers);
    let got = sky_fraction(&f, W / 2 - 24, H / 2 - 24, 48, 48);
    assert!((got - want).abs() < 0.03, "sky fraction {got:.3}, wanted (1 - a)^n = {want:.3}");
    drop(r);
    e.finish();
}

#[test]
fn a_near_leaf_face_fills_a_hole_with_the_leaves_behind_it_and_the_holes_sit_still() {
    let Some(e) = env() else { return };
    // level 0: a checker of 4 x 4 texel squares, opaque green and clear (the level above has half coverage)
    let mut l0 = vec![0u8; 16 * 16 * 4];
    for y in 0..16usize {
        for x in 0..16usize {
            let on = ((x / 4) + (y / 4)) % 2 == 0;
            l0[(y * 16 + x) * 4..][..4].copy_from_slice(&if on { [40, 200, 40, 255] } else { [40, 200, 40, 0] });
        }
    }
    let mut r = leaf_rig(&e, l0);
    let lm = [0xFFFF_FFFFu32; 256];
    // about 57 pixels a block, a texel 3.6 px (tier A): the holes are half of the picture; no layer behind it is stood for (n = 1: LOD-PT0718-B draws the real inner faces), so no hole is filled
    let p = params((16.3, 9.5, 16.3), [0.0, -1.0, 0.001], &lm);
    let (f, _) = r.render(SKY, &p).unwrap();
    save("lk3_near.png", &f);
    let got = sky_fraction(&f, W / 2 - 40, H / 2 - 40, 80, 80);
    let filled = render_vk::lod::look::behind_chance(128.0 / 255.0, 1.0) as f64;
    let want = 0.5 * (1.0 - filled);
    assert!((got - want).abs() < 0.06, "sky fraction {got:.3}, wanted {want:.3} (half the pixels are holes, {filled:.2} of them filled)");
    // the filled holes show the mean colour a little darker than a solid texel
    let behind = (H / 2 - 40..H / 2 + 40).flat_map(|y| (W / 2 - 40..W / 2 + 40).map(move |x| (x, y))).filter(|&(x, y)| {
        let c = px(&f, x, y);
        !is_sky(c) && (c[1] as i32 - (200.0 * 0.8) as i32).abs() <= 3
    });
    let behind = behind.count() as f64;
    assert!(filled == 0.0 || behind > 0.5 * 6400.0 * filled * 0.4, "pixels of the leaves behind a hole");
    // half a pixel to the side: only the pixels at a texel border change (the hashes belong to world texels)
    let p2 = params((16.3 + 0.5 / 57.0, 9.5, 16.3), [0.0, -1.0, 0.001], &lm);
    let (g, _) = r.render(SKY, &p2).unwrap();
    let differ = (H / 2 - 40..H / 2 + 40).flat_map(|y| (W / 2 - 40..W / 2 + 40).map(move |x| (x, y))).filter(|&(x, y)| {
        let (a, b) = (px(&f, x, y), px(&g, x, y));
        (0..3).map(|i| a[i].abs_diff(b[i]) as u32).sum::<u32>() > 40
    });
    let n = differ.count();
    assert!(n * 100 < 80 * 80 * 8, "{n} of 6400 pixels changed for a half pixel of camera movement");
    drop(r);
    e.finish();
}

fn rig_with(e: &Env, mode: lod::ArenaMode) -> LodReplay {
    let mut r = LodReplay::with_arena_mode(&e.device, W, H, mode).unwrap();
    let (rgba, w, h) = atlas();
    r.set_atlas(w, h, &rgba).unwrap();
    r.lod.set_tables(&tables()).unwrap();
    r
}

/// LG-3: quads in device-local arenas (staged copies) draw the very picture host-written arenas draw, on both layers; a section that is replaced or removed
/// before its copy was recorded never shows; a replaced section shows its new quads.
#[test]
fn device_local_arenas_draw_the_same_picture_as_host_arenas() {
    let Some(e) = env() else { return };
    let lm = [0xFFFF_FFFFu32; 256];
    let p = params((16.0, 13.0, 6.0), [0.0, -0.35, 1.0], &lm);
    let scene = |r: &LodReplay| {
        for (i, (x, top)) in [(0, 8), (1, 5), (2, 9)].into_iter().enumerate() {
            let s = ground_section(SectionKey::new(0, 0, x, 0, 0), top, 10);
            upload(r, &s);
            assert!(r.lod.contains(s.key.raw()), "{i}");
        }
    };
    let mut host = rig_with(&e, lod::ArenaMode::Host);
    scene(&host);
    let (fh, sh) = host.render(SKY, &p).unwrap();
    let mut dev = rig_with(&e, lod::ArenaMode::Device);
    scene(&dev);
    let (fd, sd) = dev.render(SKY, &p).unwrap();
    assert!(sh[0].drawn > 0 && sh[1].drawn > 0, "the scene draws both layers");
    assert_eq!((sh[0].drawn, sh[0].quads, sh[1].drawn, sh[1].quads), (sd[0].drawn, sd[0].quads, sd[1].drawn, sd[1].quads));
    assert_eq!(fh.rgba, fd.rgba, "staged device-local arenas change no pixel");
    save("arena_device.png", &fd);
    // replaced before the first frame: only the last upload of a key is drawn
    let mut dev2 = rig_with(&e, lod::ArenaMode::Device);
    let k = SectionKey::new(0, 0, 0, 0, 0);
    upload(&dev2, &ground_section(k, 3, 3));
    upload(&dev2, &ground_section(k, 8, 10));
    upload(&dev2, &ground_section(SectionKey::new(0, 0, 1, 0, 0), 5, 10));
    dev2.lod.remove(SectionKey::new(0, 0, 1, 0, 0).raw());
    let (f2, s2) = dev2.render(SKY, &p).unwrap();
    assert_eq!(s2[0].drawn, 1, "the removed section never shows");
    let mut one = rig_with(&e, lod::ArenaMode::Host);
    upload(&one, &ground_section(k, 8, 10));
    let (f1, _) = one.render(SKY, &p).unwrap();
    assert_eq!(f1.rgba, f2.rgba, "the replacement's quads are the ones drawn");
    // removed after a frame, and a second frame with nothing pending
    dev2.lod.remove(k.raw());
    let (f3, s3) = dev2.render(SKY, &p).unwrap();
    assert_eq!(s3[0].drawn + s3[1].drawn, 0);
    assert!((0..H).flat_map(|y| (0..W).map(move |x| (x, y))).all(|(x, y)| is_sky(px(&f3, x, y))));
    // a cleared renderer with a copy pending does not fail
    upload(&dev2, &ground_section(k, 8, 10));
    dev2.lod.clear();
    let (_, s4) = dev2.render(SKY, &p).unwrap();
    assert_eq!(s4[0].drawn, 0);
    drop((host, dev, dev2, one));
    e.finish();
}

fn fnv64(bytes: &[u8]) -> u64 {
    let mut h = 0xcbf2_9ce4_8422_2325u64;
    for &b in bytes {
        h ^= b as u64;
        h = h.wrapping_mul(0x0000_0100_0000_01b3);
    }
    h
}

/// The pictures of one fixed scene (levels 0 and 1, ground and water, eight poses from tier A to tier C) as hashes taken on the code before LG-1 (4-vertex quad strips
/// instead of 6-vertex lists) and LG-3 (device-local arenas): neither changes a pixel, so they must stay (the VMs' software rasteriser made these numbers).
const PINNED: [u64; 8] = [
    // (re-pinned by the far-look slice, 2026-11-18: no grain at level 0, so the far ground of every pose is the filtered texture; was LOD v2 T4's real-texel grain)
    0x04a1_bb4c_2e49_6ec7,
    0x3066_1961_e1d5_1dfb,
    0x9592_16b3_f3dd_c833,
    0x5c7a_3c4c_b700_ef09,
    0x8196_5d98_b0df_14f9,
    0x2f23_9ee8_c813_3744,
    0xf249_f471_3cc9_dc1a,
    0xe559_45c1_cb96_1c50,
];

fn pinned_scene_hashes(e: &Env, mode: lod::ArenaMode) -> [u64; 8] {
    let mut r = rig_with(e, mode);
    let lm = [0xFFFF_FFFFu32; 256];
    for gx in 0..3 {
        for gz in 0..2 {
            let top = 4 + ((gx * 2 + gz) * 3) % 5;
            upload(&r, &ground_section(SectionKey::new(0, 0, gx, 0, gz), top as usize, 8));
        }
    }
    upload(&r, &ground_section(SectionKey::new(0, 1, 1, 0, 0), 3, 3));
    let poses: [((f64, f64, f64), [f32; 3]); 8] = [
        ((48.0, 12.0, -30.0), [0.0, -0.25, 1.0]),
        ((16.0, 60.0, -60.0), [0.2, -0.6, 1.0]),
        ((100.0, 90.0, -150.0), [-0.3, -0.5, 1.0]),
        ((-30.0, 20.0, 16.0), [1.0, -0.2, 0.1]),
        ((48.0, 6.0, 80.0), [0.1, -0.1, -1.0]),
        ((48.0, 200.0, 16.0), [0.01, -1.0, 0.02]),
        ((10.0, 10.0, 10.0), [1.0, 0.3, 1.0]),
        ((200.0, 30.0, 200.0), [-1.0, -0.3, -1.0]),
    ];
    let mut got = [0u64; 8];
    for (i, (cam, dir)) in poses.iter().enumerate() {
        let p = params(*cam, *dir, &lm);
        let (f, stats) = r.render(SKY, &p).unwrap();
        save(&format!("pinned{i}.png"), &f);
        assert!(stats[0].drawn > 0, "pose {i} draws sections");
        got[i] = fnv64(&f.rgba);
    }
    got
}

#[test]
fn the_pictures_of_a_fixed_scene_are_pinned_on_host_and_device_local_arenas() {
    let Some(e) = env() else { return };
    let host = pinned_scene_hashes(&e, lod::ArenaMode::Host);
    assert_eq!(host, PINNED, "host arenas (actual: {host:x?})");
    let dev = pinned_scene_hashes(&e, lod::ArenaMode::Device);
    assert_eq!(dev, PINNED, "device-local arenas (actual: {dev:x?})");
    e.finish();
}

/// LK-5: a floor with a wall on its far side: the inner corner where the wall meets the floor darkens with the ambient occlusion (the corner rule on the
/// occupancy bits), nothing else changes, and a section uploaded without occupancy (or the option off) draws as it always did.
#[test]
fn the_inner_corner_of_an_l_wall_darkens_with_ambient_occlusion() {
    let Some(e) = env() else { return };
    let mut r = rig(&e);
    let lm = [0xFFFF_FFFFu32; 256];
    let key = SectionKey::new(0, 0, 0, 0, 0);
    // floor: y < 8 everywhere; wall: x >= 20, y < 14
    let mut v = vec![0u32; mc_lod::SECTION_VOLUME];
    for y in 0..14 {
        for z in 0..32 {
            for x in 0..32 {
                if y < 8 || x >= 20 {
                    v[voxel::index(x, y, z)] = voxel::pack(STONE << 4, 1, 0xF0);
                }
            }
        }
    }
    let s = Section::from_voxels(key, Source::Real, 1, v, &table());
    let nb = Neighbors::default();
    let mut m = mesh_section(&s, &nb, &table(), &|_, _| false);
    m.occupancy = mc_lod::mesh::occupancy(&s, &nb, &table());
    assert!(m.occupancy.is_some());
    // the camera is above the floor, left of the wall, looking at the corner line (x = 20, y = 8) from the side
    let p = params((6.0, 14.0, 16.0), [1.0, -0.55, 0.0], &lm);
    // 1. no occupancy uploaded: the option makes no difference
    assert!(r.lod.upload_with_occupancy(key.raw(), key.origin(), 0, &m.solid, &m.water, None));
    r.lod.set_ambient_occlusion(false);
    let (plain, _) = r.render(SKY, &p).unwrap();
    r.lod.set_ambient_occlusion(true);
    let (no_data, _) = r.render(SKY, &p).unwrap();
    assert_eq!(plain.rgba, no_data.rgba, "a section without occupancy has no AO");
    // 2. with occupancy but the option off: the same again
    assert!(r.lod.upload_with_occupancy(key.raw(), key.origin(), 0, &m.solid, &m.water, m.occupancy.as_deref()));
    r.lod.set_ambient_occlusion(false);
    let (off, _) = r.render(SKY, &p).unwrap();
    assert_eq!(plain.rgba, off.rgba, "the option off draws as before");
    // 3. on: only darker, a strip of the floor along the wall and of the wall along the floor changes
    r.lod.set_ambient_occlusion(true);
    let (on, _) = r.render(SKY, &p).unwrap();
    save("ao_off.png", &off);
    save("ao_on.png", &on);
    let (mut darker, mut brighter, mut darkest) = (0, 0, 1.0f32);
    for y in 0..H {
        for x in 0..W {
            let (a, b) = (px(&off, x, y), px(&on, x, y));
            let (la, lb) = (a[0] as f32 + a[1] as f32 + a[2] as f32, b[0] as f32 + b[1] as f32 + b[2] as f32);
            if lb > la + 1.0 {
                brighter += 1;
            } else if lb < la * 0.95 && la > 30.0 {
                darker += 1;
                darkest = darkest.min(lb / la);
            }
        }
    }
    assert_eq!(brighter, 0, "AO never brightens");
    assert!(darker > 150, "the corner strip darkens: {darker} pixels");
    // the darkest pixels sit at the corner (the rule's 0.8 / 0.6 steps and the interpolation: well under 0.8)
    assert!(darkest < 0.8, "the corner reaches {darkest}");
    // the floor near the camera (the bottom rows) is untouched
    for y in H * 3 / 4..H {
        for x in 0..W {
            assert_eq!(px(&off, x, y), px(&on, x, y), "x {x} y {y}");
        }
    }
    r.lod.remove(key.raw());
    drop(r);
    e.finish();
}

/// V2-5: a floor under a sky light that falls from 15 to 3 across x = 16: with the light plane the faces take their light per vertex (a ramp two blocks wide), without it
/// every face is one flat value (a hard step); a section drawn with the option off, or with no plane, is the flat one bit for bit.
#[test]
fn a_light_step_over_a_floor_is_a_ramp_with_the_light_plane_and_a_step_without() {
    let Some(e) = env() else { return };
    let mut r = rig(&e);
    // the lightmap: grey by the sky level (index = sky * 16 + block)
    let mut lm = [0u32; 256];
    for (i, w) in lm.iter_mut().enumerate() {
        let g = ((i >> 4) as u32 * 17).max(1);
        *w = 0xFF00_0000 | g << 16 | g << 8 | g;
    }
    let key = SectionKey::new(0, 0, 0, 0, 0);
    let mut v = vec![0u32; mc_lod::SECTION_VOLUME];
    for y in 0..32 {
        for z in 0..32 {
            for x in 0..32 {
                v[voxel::index(x, y, z)] = if y < 8 { voxel::pack(STONE << 4, 1, 0xF0) } else { voxel::pack(0, 0, (if x < 16 { 15 } else { 3 }) << 4) };
            }
        }
    }
    let s = Section::from_voxels(key, Source::Real, 1, v, &table());
    let nb = Neighbors::default();
    let mut m = mesh_section(&s, &nb, &table(), &|_, _| false);
    m.occupancy = mc_lod::mesh::occupancy(&s, &nb, &table());
    m.light = mc_lod::mesh::light_plane(&s, &nb, &table());
    assert!(m.light.is_some());
    let p = params((6.0, 14.0, 16.0), [1.0, -0.55, 0.0], &lm);
    // (the floor's texture is noisy: the mean brightness of each row's floor pixels, then the biggest jump between two neighbouring rows; the camera looks along +x, so the
    // step across x = 16 runs along the picture's rows)
    let step_of = |f: &render_vk::Frame| {
        let means: Vec<Option<f32>> = (0..H)
            .map(|y| {
                let v: Vec<f32> = (0..W).map(|x| px(f, x, y)).filter(|p| !is_sky(*p)).map(|p| p[0] as f32).collect();
                (v.len() > (W / 2) as usize).then(|| v.iter().sum::<f32>() / v.len() as f32)
            })
            .collect();
        means.windows(2).filter_map(|w| Some((w[0]? - w[1]?).abs())).fold(0.0f32, f32::max)
    };
    r.lod.set_ambient_occlusion(true);
    assert!(r.lod.upload_with_side(key.raw(), key.origin(), 0, &m.solid, &m.water, m.occupancy.as_deref(), None));
    let (flat, _) = r.render(SKY, &p).unwrap();
    assert!(r.lod.upload_with_side(key.raw(), key.origin(), 0, &m.solid, &m.water, m.occupancy.as_deref(), m.light.as_deref()));
    let (smooth, _) = r.render(SKY, &p).unwrap();
    r.lod.set_ambient_occlusion(false);
    let (off, _) = r.render(SKY, &p).unwrap();
    save("light_flat.png", &flat);
    save("light_smooth.png", &smooth);
    assert_eq!(flat.rgba, off.rgba, "the option off draws the quads' own light, plane or not");
    let changed = flat.rgba.iter().zip(&smooth.rgba).filter(|(x, y)| x != y).count();
    assert!(changed > 100, "the plane changes the picture: {changed} bytes");
    let (a, b) = (step_of(&flat), step_of(&smooth));
    assert!(a > 20.0, "the baked light steps by {a}");
    assert!(b < a * 0.6, "the plane makes it a ramp: {b} against {a}");
    // far from the step (the left, lit side of the floor) both are the same bright floor
    assert!((px(&flat, 5, H - 4)[0] as i32 - px(&smooth, 5, H - 4)[0] as i32).abs() < 12);
    r.lod.remove(key.raw());
    drop(r);
    e.finish();
}

// ----- LK-6: plant cards

const FLOWER: u16 = 37;

fn flower_table() -> ClassTable {
    let mut t = table();
    t.set(FLOWER, Class::Plant, false);
    t.set_card(FLOWER, true);
    t
}

/// A stone floor (y < 8) with one flower on it at voxel (10, 8, 10).
fn flower_section() -> Section {
    let mut v = vec![0u32; mc_lod::SECTION_VOLUME];
    for y in 0..8 {
        for z in 0..32 {
            for x in 0..32 {
                v[voxel::index(x, y, z)] = voxel::pack(STONE << 4, 1, 0xF0);
            }
        }
    }
    v[voxel::index(10, 8, 10)] = voxel::pack(FLOWER << 4, 1, 0xF0);
    Section::from_voxels(SectionKey::new(0, 0, 0, 0, 0), Source::Real, 1, v, &flower_table())
}

/// The rig with tile 3 = the flower's sprite (cut-out): opaque green in its left half, clear in its right half, and the section of `flower_section` uploaded.
fn flower_rig(e: &Env) -> LodReplay {
    let mut r = LodReplay::new(&e.device, W, H).unwrap();
    let (rgba, w, h) = atlas();
    r.set_atlas(w, h, &rgba).unwrap();
    let mut t = tables();
    for face in 0..6 {
        t.faces[((FLOWER as usize) << 4) * 6 + face] = 3;
    }
    t.tiles.push([3, 16, 0xFF00_C800, 1]);
    let mut chain = solid_chain([0, 200, 0, 128]);
    for y in 0..16usize {
        for x in 0..16usize {
            chain[0][(y * 16 + x) * 4..][..4].copy_from_slice(&if x < 8 { [0, 200, 0, 255] } else { [0, 200, 0, 0] });
        }
    }
    t.images.push(chain);
    r.lod.set_tables(&t).unwrap();
    let s = flower_section();
    let m = mesh_section(&s, &Neighbors::default(), &flower_table(), &|_, _| false);
    assert_eq!(m.solid.iter().filter(|q| (q[0] >> 25) & 7 >= 6).count(), 2, "two cards");
    assert!(r.lod.upload(s.key.raw(), s.key.origin(), s.key.level(), &m.solid, &m.water));
    r
}

fn is_green(c: [u8; 4]) -> bool {
    c[1] > 150 && c[0] < 60 && c[2] < 60
}

/// `(count, mean x)` of the green pixels of a frame.
fn green_of(f: &render_vk::Frame) -> (usize, f64) {
    let (mut n, mut sx) = (0usize, 0.0f64);
    for y in 0..H {
        for x in 0..W {
            if is_green(px(f, x, y)) {
                n += 1;
                sx += x as f64;
            }
        }
    }
    (n, if n > 0 { sx / n as f64 } else { 0.0 })
}

#[test]
fn a_plant_card_faces_the_camera_from_every_side_is_not_mirrored_and_the_option_gates_it() {
    let Some(e) = env() else { return };
    let mut r = flower_rig(&e);
    let lm = [0xFFFF_FFFFu32; 256];
    // looking at the flower (centre 10.5, 8.5, 10.5) from the four sides and from a diagonal, 3 blocks away at its half height
    let views: [((f64, f64, f64), [f32; 3]); 5] = [
        ((10.5, 8.5, 13.5), [0.0, 0.0, -1.0]),
        ((10.5, 8.5, 7.5), [0.0, 0.0, 1.0]),
        ((13.5, 8.5, 10.5), [-1.0, 0.0, 0.0]),
        ((7.5, 8.5, 10.5), [1.0, 0.0, 0.0]),
        ((12.6, 8.5, 12.6), [-1.0, 0.0, -1.0]),
    ];
    // the option off: the section's cards are in the arena but never drawn
    r.lod.set_distant_plants(false);
    for (i, (cam, dir)) in views.iter().enumerate() {
        let (f, _) = r.render(SKY, &params(*cam, *dir, &lm)).unwrap();
        assert_eq!(green_of(&f).0, 0, "off: no card in view {i}");
    }
    r.lod.set_distant_plants(true);
    for (i, (cam, dir)) in views.iter().enumerate() {
        let (f, stats) = r.render(SKY, &params(*cam, *dir, &lm)).unwrap();
        save(&format!("lk6_card{i}.png"), &f);
        assert!(stats[0].drawn > 0);
        let (n, mx) = green_of(&f);
        assert!(n > 120, "view {i}: {n} green pixels (a card is about 25 x 28 px, its left half green)");
        // the sprite's green half is the viewer's left half of the card from either side (centre column W / 2)
        if i < 4 {
            assert!(mx < W as f64 / 2.0 - 1.0 && mx > W as f64 / 2.0 - 20.0, "view {i}: the green half is on the left of the card ({mx:.1})");
        }
    }
    // far away (no cover in this rig: the plants' band is 64 .. 96 blocks from the camera): beyond it the cull drops the cards
    let (f, _) = r.render(SKY, &params((10.5, 8.5, 13.5 + 400.0), [0.0, 0.0, -1.0], &lm)).unwrap();
    assert_eq!(green_of(&f).0, 0, "beyond the card range");
    drop(r);
    e.finish();
}

/// V2-4: the vertex shader lowers the top of a column top that is half full (`mc_lod::surf`: word 0 bit 30 and the drop / lift byte). A level-1 slab (voxels of 2 blocks)
/// whose top voxel row 2 is filled to 128/255 has its top at 5.0 blocks, a plain top voxel's is at 6.0. A camera at 5.5 looks along the ground at its front face: over the
/// lowered slab the centre ray passes above the front face (sky), over the plain one it hits it.
#[test]
fn a_lowered_top_is_drawn_at_its_fill_height_by_the_vertex_shader() {
    use mc_lod::surf::quad_surf;
    let Some(e) = env() else { return };
    let mut r = rig(&e);
    let lm = [0xFFFF_FFFFu32; 256];
    let key = SectionKey::new(0, 1, 0, 0, 0);
    let t = table();
    let stone = voxel::pack(STONE << 4, 1, 0xF0);
    let mut vox = vec![voxel::pack(0, 1, 0xF0); mc_lod::SECTION_VOLUME];
    let mut fill = vec![0u8; mc_lod::SECTION_VOLUME];
    for z in 10..32 {
        for x in 0..32 {
            for y in 0..=2 {
                vox[voxel::index(x, y, z)] = stone;
                fill[voxel::index(x, y, z)] = if y == 2 { 128 } else { 255 };
            }
        }
    }
    let lowered = Section::from_voxels_fill(key, Source::Real, 1, vox.clone(), fill, &t);
    let plain = Section::from_voxels(key, Source::Real, 1, vox, &t);
    let ml = mesh(&lowered);
    assert!(ml.solid.iter().any(|q| quad_surf(q) == Some((8, 0))), "the top voxel's faces carry their drop");
    let p = params((32.0, 5.5, 0.0), [0.0, 0.0, 1.0], &lm);
    let centre = |r: &mut LodReplay, m: &SectionMesh| {
        assert!(r.lod.upload(key.raw(), key.origin(), 1, &m.solid, &m.water));
        let (f, _) = r.render(SKY, &p).unwrap();
        save("v24_front.png", &f);
        px(&f, W / 2, H / 2)
    };
    let c_plain = centre(&mut r, &mesh(&plain));
    assert!(!is_sky(c_plain), "a top at 6.0 is hit by the ray at 5.5: {c_plain:?}");
    let c_lowered = centre(&mut r, &ml);
    assert!(is_sky(c_lowered), "a top at 5.0 is passed over by the ray at 5.5: {c_lowered:?}");
    drop(r);
    e.finish();
}

/// LOD-NODE-TABLE: Fine at RD 32 / LOD 256 wants about 20 000 ready nodes (the table held 16 384, the rest never became ready: holes); every one of them is in now,
/// the GPU finds them again (the walk's lookup uses the same size), and past the real limit a node is refused loudly (counted and logged), never silently.
#[test]
fn twenty_thousand_ready_nodes_fit_the_table() {
    let Some(e) = env() else { return };
    let r = rig(&e);
    for i in 0..20_000 {
        r.lod.set_node_ready(0, i % 200, i / 200, true);
    }
    let (_, nodes, _) = r.lod.debug_snapshot();
    assert_eq!((nodes.len(), r.lod.stats().nodes_refused), (20_000, 0));
    assert!((0..20_000).all(|i| nodes.contains(0, i % 200, i / 200)));
    for i in 20_000..cull::NODE_CAP as i32 / 2 + 100 {
        r.lod.set_node_ready(0, i % 200, i / 200, true);
    }
    let (_, nodes, _) = r.lod.debug_snapshot();
    assert_eq!(nodes.len(), cull::NODE_CAP / 2, "the table is full");
    assert_eq!(r.lod.stats().nodes_refused, 100, "the rest are refused, counted");
    drop(r);
    e.finish();
}

/// LOD-SIDEBUF / LOD-ATOMIC: a section whose mesh comes with a light plane is refused (not failed, not dropped) when the plane region is full, and the section it was to
/// replace keeps drawing; the occupancy alone never competes with the planes; a batch makes its sections resident together and a `None` of it removes.
#[test]
fn a_full_plane_region_refuses_a_plane_section_and_keeps_the_old_one_and_a_batch_goes_in_one_step() {
    let Some(e) = env() else { return };
    let r = rig(&e);
    let key = |i: i32| SectionKey::new(0, 0, i, 0, 0);
    let s = ground_section(key(0), 8, 0);
    let m = mesh(&s);
    let occ = mc_lod::mesh::occupancy(&s, &Neighbors::default(), &table()).expect("occupancy");
    let plane = mc_lod::mesh::light_plane(&s, &Neighbors::default(), &table()).expect("a plane");
    let up_plane = |k: SectionKey| r.lod.upload_with_side(k.raw(), k.origin(), k.level(), &m.solid, &m.water, Some(&occ), Some(&plane));
    // (the tier's plane slots: 512 on a software / integrated device, 768 on a discrete one)
    let mut n = 0;
    while up_plane(key(n)) {
        n += 1;
        assert!(n < 2000, "the plane region has a limit");
    }
    assert!(n == 512 || n == 768, "plane slots: {n}");
    assert_eq!(r.lod.take_no_plane_uploads(), vec![key(n).raw()], "the refused key is reported");
    assert!(r.lod.take_failed_uploads().is_empty(), "a refusal is not a failed upload");
    assert_eq!(r.lod.stats().resident as i32, n, "the refused section is not resident");
    assert_eq!(r.lod.stats().side_planes as i32, n);
    // (replacing a resident plane section while the region is full: refused too, the old one stays resident and drawn)
    assert!(!up_plane(key(0)));
    assert_eq!(r.lod.take_no_plane_uploads(), vec![key(0).raw()]);
    assert_eq!(r.lod.stats().resident as i32, n);
    // (the same mesh with the occupancy alone has its own region: no refusal)
    assert!(r.lod.upload_with_side(key(n).raw(), key(n).origin(), 0, &m.solid, &m.water, Some(&occ), None));
    assert!(r.lod.take_no_plane_uploads().is_empty());
    // (a batch: three sections at once, one of them replacing a resident one, then a removal)
    let (b0, b1, b2) = (key(n + 1), key(n + 2), key(n + 3));
    let before = r.lod.stats().resident;
    let items = [
        lod::BatchItem { key: b0.raw(), origin: b0.origin(), level: 0, mesh: Some(&m) },
        lod::BatchItem { key: b1.raw(), origin: b1.origin(), level: 0, mesh: Some(&m) },
        lod::BatchItem { key: key(n).raw(), origin: key(n).origin(), level: 0, mesh: Some(&m) },
    ];
    r.lod.upload_batch(&items);
    assert_eq!(r.lod.stats().resident, before + 2, "two new, one replaced");
    r.lod.upload_batch(&[lod::BatchItem { key: b2.raw(), origin: b2.origin(), level: 0, mesh: None }, lod::BatchItem { key: b0.raw(), origin: b0.origin(), level: 0, mesh: None }]);
    assert_eq!(r.lod.stats().resident, before + 1, "a None removes (a section that is not there is no error)");
    r.lod.clear();
    assert_eq!(r.lod.stats().resident, 0);
    drop(r);
    e.finish();
}

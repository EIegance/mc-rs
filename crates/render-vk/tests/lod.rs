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

use mc_lod::mesh::{mesh_section, Neighbors, SectionMesh};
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
    let instance = match VkInstance::new(true) {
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
                [0, 200, 0, 255]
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
        faces[((WATER as usize) << 4) * 6 + face] = 2;
    }
    // tile 1: the checker, average purple; tile 2: green
    let tiles = vec![[0, 0, 0, 0], [0, 16, 0xFF80_0080, 0], [16, 16, 0xFF00_C800, 0]];
    Tables { faces, tiles, tints: vec![0xFF_FFFF; lod::TINT_ENTRIES] }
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
    // the water is green tile blended 0.75 over the (red / blue) ground below it: no pure green, no pure checker colour in the middle of the slab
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

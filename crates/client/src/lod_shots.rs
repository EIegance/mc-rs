//! LOD L3 pictures and figures (test only; needs the Vulkan feature and a Vulkan device, lavapipe on the VMs): a generated world voxelized into a cache with the
//! real ingest code, picked and meshed by the real view, drawn by the real pass on a synthetic atlas, at 32 and 80 chunks. Runs only when
//! `MC_LOD_SHOT_DIR` names a folder (the pictures and `report.txt` go there); `MC_LOD_SHOT_RADIUS` (chunks, default 80) is how far the world is generated.

use std::sync::Arc;
use std::time::{Duration, Instant};

use mc_core::biome_layer::WorldGeneratorType;
use mc_core::chunk::Chunk;
use mc_core::lod_ingest::LodIngest;
use mc_core::lod_vox::{class_table, commit_columns, voxelize_chunk, ChunkColumn};
use mc_core::overworld::OverworldGenerator;
use mc_lod::mesh::SectionMesh;
use mc_lod::SectionKey;
use render_vk::device::Device;
use render_vk::lod::replay::LodReplay;
use render_vk::lod::{self, DrawParams};
use render_vk::terrain::pass::{Fog, FogMode};

use crate::atlas::{Atlas, Sprite};
use crate::lod_render::{LodTarget, LodView, ViewParams};

const SEED: i64 = 1_234_567;
const SKY: [f32; 4] = [0.62, 0.74, 0.92, 1.0];
/// The picture's size: 960x540, or `MC_LOD_SHOT_SIZE=1920x1080`.
fn size() -> (u32, u32) {
    std::env::var("MC_LOD_SHOT_SIZE").ok().and_then(|v| v.split_once('x').and_then(|(w, h)| Some((w.parse().ok()?, h.parse().ok()?)))).unwrap_or((960, 540))
}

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

/// A flat colour for a sprite name (a stand-in for the resource pack's texture; the real atlas needs the game's assets).
fn colour_of(name: &str) -> [u8; 3] {
    let has = |s: &str| name.contains(s);
    if has("grass_top") {
        [125, 170, 70]
    } else if has("grass_side") || has("dirt") {
        [134, 96, 67]
    } else if has("sandstone") {
        [216, 203, 155]
    } else if has("sand") {
        [219, 207, 163]
    } else if has("gravel") {
        [136, 126, 126]
    } else if has("water") {
        [50, 90, 200]
    } else if has("lava") {
        [220, 100, 20]
    } else if has("log") {
        [102, 81, 49]
    } else if has("leaves") {
        [60, 120, 40]
    } else if has("snow") {
        [245, 250, 250]
    } else if has("ice") {
        [150, 180, 240]
    } else if has("planks") {
        [160, 130, 80]
    } else if has("clay") {
        [160, 166, 179]
    } else if has("bedrock") {
        [60, 60, 60]
    } else if has("stone") || has("cobble") || has("ore") {
        [125, 125, 125]
    } else {
        let h = name.bytes().fold(7u32, |a, b| a.wrapping_mul(31).wrapping_add(b as u32));
        [(h & 255) as u8 / 2 + 80, ((h >> 8) & 255) as u8 / 2 + 80, ((h >> 16) & 255) as u8 / 2 + 80]
    }
}

/// An atlas of 16 x 16 sprites in a grid, one per name of the block render table, with grain.
fn synthetic_atlas() -> (Atlas, Vec<u8>, u32, u32) {
    // (the last sprite of a test atlas is missingno)
    let names: Vec<&str> = crate::block_render_table::SPRITE_NAMES.iter().copied().skip(1).chain(std::iter::once("missingno")).collect();
    let (cols, rows) = (16usize, names.len().div_ceil(16));
    let (w, h) = (cols * 16, rows * 16);
    let mut rgba = vec![0u8; w * h * 4];
    let mut sprites = Vec::new();
    for (i, name) in names.iter().enumerate() {
        let (sx, sy) = ((i % cols) * 16, (i / cols) * 16);
        let c = colour_of(name);
        let mut s = Sprite::test_sprite(name, sx as i32, sy as i32, 16);
        let mut frame = vec![0u32; 256];
        for y in 0..16usize {
            for x in 0..16usize {
                let g = ((x * 7 + y * 13 + i * 5) % 11) as i32 - 5;
                let px = [(c[0] as i32 + g * 3).clamp(0, 255) as u8, (c[1] as i32 + g * 3).clamp(0, 255) as u8, (c[2] as i32 + g * 3).clamp(0, 255) as u8];
                // (leaves have holes)
                let a = if name.contains("leaves") && (x * 5 + y * 3) % 7 == 0 { 0 } else { 255 };
                frame[y * 16 + x] = (a as u32) << 24 | (px[0] as u32) << 16 | (px[1] as u32) << 8 | px[2] as u32;
                let at = ((sy + y) * w + sx + x) * 4;
                rgba[at..at + 4].copy_from_slice(&[px[0], px[1], px[2], a]);
            }
        }
        s.frames = vec![frame];
        sprites.push(s);
    }
    (Atlas::test_atlas(w as i32, h as i32, sprites), rgba, w as u32, h as u32)
}

/// Feeds the renderer directly (no emulator, no stream): the meshes are uploaded on the spot.
struct Direct<'a>(&'a lod::LodRenderer);

impl LodTarget for Direct<'_> {
    fn upload(&mut self, key: SectionKey, mesh: Arc<SectionMesh>) {
        self.0.upload(key.raw(), key.origin(), key.level(), &mesh.solid, &mesh.water);
    }
    fn remove(&mut self, key: SectionKey) {
        self.0.remove(key.raw());
    }
    fn plan(&mut self, p: &crate::lod_render::PlanInfo) {
        self.0.set_selection(crate::lod_draw::selection_of(p));
    }
    fn ready(&mut self, n: mc_lod::select::Node, ready: bool) {
        self.0.set_node_ready(n.level, n.x, n.z, ready);
    }
}

fn save(dir: &std::path::Path, name: &str, f: &render_vk::Frame) {
    let file = std::fs::File::create(dir.join(name)).unwrap();
    let mut enc = png::Encoder::new(std::io::BufWriter::new(file), f.width, f.height);
    enc.set_color(png::ColorType::Rgba);
    enc.set_depth(png::BitDepth::Eight);
    enc.write_header().unwrap().write_image_data(&f.rgba).unwrap();
}

fn device() -> Option<(Arc<Device>, String)> {
    // (validation where the layer exists; the PC has none)
    let instance = Arc::new(render_vk::Instance::new(true).or_else(|_| render_vk::Instance::new(false)).ok()?);
    let name = instance.caps().device_name.clone();
    Device::new(instance, None).ok().map(|d| (d, name))
}

/// LOD-G1: the same views with and without the occlusion test. A turn in eight steps with the camera creeping along (each pose rendered without the test,
/// then with it twice: the second time the flags of the first are there), the sections and vertices drawn, the pictures compared, and the GPU time of a
/// frame from timestamps (median of five alternating runs of 20 frames, the two layers).
fn hiz_ab(r: &mut LodReplay, dp: &DrawParams<'_>, device_name: &str) -> String {
    let (mut drawn_on, mut drawn_off, mut q_on, mut q_off, mut hidden, mut cands, mut differing) = (0u64, 0u64, 0u64, 0u64, 0u64, 0u64, 0usize);
    for i in 0..8 {
        let a = i as f32 * std::f32::consts::TAU / 8.0;
        let mut q = dp.clone();
        q.cam = (dp.cam.0 + 6.0 * i as f64, dp.cam.1, dp.cam.2);
        q.model_view = look([a.cos(), -0.06, a.sin()]);
        r.lod.set_hiz(false);
        let (off, so) = r.render(SKY, &q).unwrap();
        r.lod.set_hiz(true);
        let _ = r.render(SKY, &q).unwrap();
        let (on, sn) = r.render(SKY, &q).unwrap();
        differing += off.rgba.iter().zip(&on.rgba).filter(|(a, b)| a != b).count();
        drawn_on += sn[0].drawn as u64;
        drawn_off += so[0].drawn as u64;
        q_on += sn[0].quads;
        q_off += so[0].quads;
        hidden += sn[0].hiz_hidden as u64;
        cands += sn[0].hiz_candidates as u64;
    }
    // the first pose again, as a bench: GPU time
    let mut ms = [Vec::new(), Vec::new()];
    let mut split: [Vec<[f64; 3]>; 2] = [Vec::new(), Vec::new()];
    for _ in 0..5 {
        for (k, on) in [false, true].into_iter().enumerate() {
            r.lod.set_hiz(on);
            r.bench(SKY, dp, 20).unwrap();
            if let (Some(g), Some(sp)) = (r.gpu_ms(), r.gpu_split()) {
                ms[k].push(g);
                split[k].push(sp);
            }
        }
    }
    let med_split = |v: &mut Vec<[f64; 3]>| -> String {
        let mut out = [0.0; 3];
        for (c, o) in out.iter_mut().enumerate() {
            let mut col: Vec<f64> = v.iter().map(|x| x[c]).collect();
            col.sort_by(|a, b| a.total_cmp(b));
            *o = col.get(col.len() / 2).copied().unwrap_or(0.0);
        }
        format!("selection {:.3} + opaque {:.3} + water {:.3}", out[0], out[1], out[2])
    };
    let (split_off, split_on) = (med_split(&mut split[0]), med_split(&mut split[1]));
    r.lod.set_hiz(true);
    let med = |v: &mut Vec<f64>| {
        v.sort_by(|a, b| a.total_cmp(b));
        v.get(v.len() / 2).copied()
    };
    let (off_ms, on_ms) = (med(&mut ms[0]), med(&mut ms[1]));
    let fmt = |v: Option<f64>| v.map_or("n/a".to_string(), |v| format!("{v:.3}"));
    format!(
        "  gpu path occlusion test (LOD-G1), 8 poses: sections drawn {drawn_on} of {drawn_off} ({:.1} %), vertices drawn {} of {} ({:.1} %), {cands} candidates of which {hidden} found hidden, \
         picture differs in {differing} bytes; GPU ms per frame, two layers, {}x{} on {device_name} (median of 5, other GPU load possible): off {} ({split_off}) on {} ({split_on})\n",
        100.0 * drawn_on as f64 / drawn_off.max(1) as f64,
        q_on * 6,
        q_off * 6,
        100.0 * q_on as f64 / q_off.max(1) as f64,
        size().0,
        size().1,
        fmt(off_ms),
        fmt(on_ms),
    )
}

/// The cache of a generated world, `radius` chunks round (0, 0): returns the ingest and the surface height at the middle.
fn build_world(root: &std::path::Path, radius: i32, log: &mut String) -> (LodIngest, i32) {
    let ing = LodIngest::open(root, 0, mc_lod::DEFAULT_TOP_LEVEL).unwrap();
    let threads = std::thread::available_parallelism().map_or(4, |n| n.get()).clamp(2, 14);
    let t0 = Instant::now();
    let mut middle = 64;
    let rows: Vec<i32> = (-radius..=radius).collect();
    let mut generated = 0usize;
    for batch in rows.chunks(threads * 4) {
        let results: Vec<(Vec<ChunkColumn>, Option<i32>)> = std::thread::scope(|s| {
            let handles: Vec<_> = (0..threads)
                .map(|t| {
                    let mine: Vec<i32> = batch.iter().copied().skip(t).step_by(threads).collect();
                    s.spawn(move || {
                        let mut gen = OverworldGenerator::new(SEED, WorldGeneratorType::Default);
                        let mut cols = Vec::new();
                        let mut mid = None;
                        for cz in mine {
                            for cx in -radius..=radius {
                                let raw = gen.generate(cx, cz);
                                if (cx, cz) == (0, 0) {
                                    mid = (0..128).rev().find(|&y| raw.blocks[8 << 11 | 8 << 7 | y] != 0).map(|y| y as i32);
                                }
                                let mut chunk = Chunk::from_blocks(&raw.blocks, cx, cz, true);
                                chunk.biomes = raw.biomes.to_vec();
                                chunk.populate_height_map(true);
                                cols.push(voxelize_chunk(&mut chunk, 0, true, 1));
                            }
                        }
                        (cols, mid)
                    })
                })
                .collect();
            handles.into_iter().map(|h| h.join().unwrap()).collect()
        });
        let mut all = Vec::new();
        for (cols, mid) in results {
            generated += cols.len();
            all.extend(cols);
            if let Some(m) = mid {
                middle = m;
            }
        }
        commit_columns(ing.store(), &all, mc_lod::DEFAULT_TOP_LEVEL).unwrap();
    }
    log.push_str(&format!(
        "world: {generated} chunks generated, voxelized and mipped in {:.1} s on {threads} threads; cache {} sections, {:.1} MB on disk\n",
        t0.elapsed().as_secs_f64(),
        ing.store().section_count(),
        ing.store().total_bytes() as f64 / 1e6
    ));
    (ing, middle)
}

#[test]
fn a_generated_world_drawn_at_32_and_80_chunks() {
    let Some(dir) = std::env::var_os("MC_LOD_SHOT_DIR").map(std::path::PathBuf::from) else {
        eprintln!("SKIPPED: MC_LOD_SHOT_DIR is not set");
        return;
    };
    let Some((device, device_name)) = device() else {
        eprintln!("SKIPPED: no Vulkan device");
        return;
    };
    std::fs::create_dir_all(&dir).unwrap();
    let radius: i32 = std::env::var("MC_LOD_SHOT_RADIUS").ok().and_then(|v| v.parse().ok()).unwrap_or(80);
    let mut log = String::new();
    let cache = tempfile::tempdir().unwrap();
    let (ing, ground) = build_world(cache.path(), radius, &mut log);

    let (atlas, rgba, aw, ah) = synthetic_atlas();
    let colors = crate::render_world::Colormaps { grass: vec![0xFF5CA03C; 65536], foliage: vec![0xFF3C8C28; 65536] };
    let tables = crate::lod_tables::build(&atlas, &colors, lod::MAX_TILES, true);
    let mut r = LodReplay::new(&device, size().0, size().1).unwrap();
    r.set_atlas(aw, ah, &rgba).unwrap();
    r.lod.set_tables(&lod::Tables { faces: tables.faces, tiles: tables.tiles, tints: tables.tints, images: tables.images, tile_edge: tables.tile_edge }).unwrap();
    let lm = [0xFFFF_FFFFu32; 256];
    let cam = (8.5f64, ground as f64 + 3.0, 8.5f64);
    // looking along +x over the land, a little down
    let view_dir = [1.0, -0.06, 0.2];
    assert!(class_table().is_opaque(mc_lod::voxel::pack(1 << 4, 0, 0)));

    // the level choice at 80 chunks: how many nodes and sections each quality gives (the plan's section 5 expected far fewer L0 sections)
    {
        let store = ing.store_handle();
        for q in [1.0f64, 2.0, 3.0, 4.0] {
            let sp = mc_lod::select::SelectParams::new(cam.0, cam.2, None, (80.min(radius) * 16) as f64, q);
            let nodes = mc_lod::select::select(&sp);
            let mut by = [0usize; 8];
            let mut far0 = 0f64;
            for n in &nodes {
                by[n.level as usize] += mc_lod::select::column_y_range(n.level).filter(|&y| store.contains(SectionKey::new(0, n.level, n.x, y, n.z))).count();
                if n.level == 0 {
                    far0 = far0.max(n.distance(cam.0, cam.2));
                }
            }
            log.push_str(&format!(
                "quality {q} px at {} chunks (no cover): {} nodes, {} sections (L0..L5 {}), farthest L0 node {far0:.0} blocks\n",
                80.min(radius),
                nodes.len(),
                by.iter().sum::<usize>(),
                by[..6].iter().map(|n| n.to_string()).collect::<Vec<_>>().join("/")
            ));
        }
    }
    for (name, chunks, cover_rd) in [("lod32.png", 32u32, None), ("lod80.png", 80, None), ("lod80_seam.png", 80, Some(12i32))] {
        let radius_blocks = (chunks.min(radius as u32) * 16) as f64;
        let rd_cover = cover_rd.map(|rd| ((rd as i64) * -16, (rd as i64) * -16, (rd as i64 + 1) * 16, (rd as i64 + 1) * 16));
        let p = ViewParams { dim: 0, max_distance: radius_blocks, quality_px: 2.0, cover: rd_cover };
        // (the previous shot's sections and ready nodes go: the walk reads them)
        r.lod.clear();
        let mut view = LodView::new(ing.store_handle());
        let t0 = Instant::now();
        let mut target = Direct(&r.lod);
        loop {
            view.update(Instant::now(), (cam.0, cam.2), &p, &[], &mut target);
            let s = view.stats();
            if s.wanted_nodes > 0 && s.waiting_nodes == 0 && s.queued == 0 {
                break;
            }
            assert!(t0.elapsed() < Duration::from_secs(900), "{s:?}");
            std::thread::sleep(Duration::from_millis(2));
        }
        let fill = t0.elapsed();
        let s = view.stats();
        let mut mask = lod::new_mask();
        if let Some(rd) = cover_rd {
            for cz in -rd..=rd {
                for cx in -rd..=rd {
                    lod::mask_set(&mut mask, [-128, -128], cx, cz);
                }
            }
        }
        r.lod.set_cover([-128, -128], &mask);
        let fog_end = radius_blocks as f32;
        let dp = DrawParams {
            layer: 0,
            cam,
            proj: perspective(70.0, size().0 as f32 / size().1 as f32, 0.05, fog_end * 1.3),
            model_view: look(view_dir),
            fog: Fog { mode: FogMode::Linear, start: fog_end * 0.75, end: fog_end, density: 0.0, color: [SKY[0], SKY[1], SKY[2]], radial: true },
            lightmap: &lm,
            max_distance: radius_blocks,
            mip_levels: 0,
        };
        // the same scene through the GPU-driven pass (the default where the device can) and through the CPU path of L3
        let mut modes: Vec<(&str, render_vk::Frame, [lod::LodStats; 2], f64, f64)> = Vec::new();
        let mut face_ab = String::new();
        // (the occlusion test is off for these: its flags warm up over frames and would change the quads of the face-culling A/B; `hiz_ab` turns it on)
        r.lod.set_hiz(false);
        for gpu in [true, false] {
            r.lod.set_gpu_driven(gpu);
            let mode = if r.lod.gpu_driven() { "gpu" } else { "cpu" };
            if modes.iter().any(|(m, ..)| *m == mode) {
                continue;
            }
            let (f, stats) = r.render(SKY, &dp).unwrap();
            save(&dir, &name.replace(".png", &format!("_{mode}.png")), &f);
            let (cpu, wall) = r.bench(SKY, &dp, 10).unwrap();
            // LOD-G6: the same view with the face culling off (every face of a visible section), picture and numbers
            r.lod.set_face_culling(false);
            let (f_all, st_all) = r.render(SKY, &dp).unwrap();
            let (cpu_all, _) = r.bench(SKY, &dp, 10).unwrap();
            r.lod.set_face_culling(true);
            let diff = f.rgba.iter().zip(&f_all.rgba).filter(|(a, b)| a != b).count();
            face_ab.push_str(&format!(
                "  {mode} path face culling: vertices drawn {} (all faces {}, {:.1} %), picture differs in {diff} bytes, record CPU median {:.3} ms (all faces {:.3} ms)
",
                stats[0].quads * 6,
                st_all[0].quads * 6,
                100.0 * stats[0].quads as f64 / st_all[0].quads.max(1) as f64,
                cpu[cpu.len() / 2],
                cpu_all[cpu_all.len() / 2]
            ));
            modes.push((mode, f, stats, cpu[cpu.len() / 2], wall));
        }
        r.lod.set_gpu_driven(true);
        if r.lod.gpu_driven() {
            face_ab.push_str(&hiz_ab(&mut r, &dp, &device_name));
        }
        let (_, f, ..) = &modes[0];
        save(&dir, name, f);
        let rs = r.lod.stats();
        let by_level = (0..6u8).map(|l| view.resident().filter(|k| k.level() == l).count().to_string()).collect::<Vec<_>>().join("/");
        let mut per_mode = String::new();
        for (mode, _, st, cpu, wall) in &modes {
            per_mode.push_str(&format!(
                "  {mode} path: drawn {} of {} sections, {} quads; record CPU median {cpu:.3} ms (two layers), submission wall {wall:.1} ms per frame (the GPU time of the real device is in the occlusion line)\n",
                st[0].drawn, st[0].sections, st[0].quads
            ));
        }
        per_mode.push_str(&face_ab);
        if modes.len() == 2 {
            let differing = modes[0].1.rgba.chunks(4).zip(modes[1].1.rgba.chunks(4)).filter(|(a, b)| a.iter().zip(b.iter()).any(|(x, y)| x.abs_diff(*y) > 6)).count();
            per_mode.push_str(&format!("  gpu vs cpu picture: {differing} of {} pixels differ by more than 6\n", size().0 * size().1));
        }
        log.push_str(&format!(
            "{name}: lod distance {chunks} chunks (world {radius}), cover {cover_rd:?}: nodes {} (leaves + ancestors) sections {} (L0..L5 {by_level}), {} quads ({:.1} MB of quads), \
             fill {:.2} s on 2 mesh workers + 1 plan worker, {} mesh jobs\n{per_mode}",
            s.wanted_nodes,
            s.resident,
            rs.resident_quads,
            rs.resident_quads as f64 * 8.0 / 1e6,
            fill.as_secs_f64(),
            s.mesh_jobs,
        ));
        // the picture shows terrain (not just sky)
        let non_sky = (0..f.rgba.len() / 4).filter(|&i| (f.rgba[i * 4] as i32 - (SKY[0] * 255.0) as i32).abs() > 6 || (f.rgba[i * 4 + 2] as i32 - (SKY[2] * 255.0) as i32).abs() > 6).count();
        assert!(non_sky > (size().0 * size().1 / 6) as usize, "{name}: terrain fills the lower picture ({non_sky} px)");
    }
    std::fs::write(dir.join("report.txt"), &log).unwrap();
    eprintln!("{log}");
    drop(r);
}

/// LOD-V2 V2-0, FAULT 1 (thin dark line across water at the LOD / real seam). The cause (ranked hypothesis, docs/extensions/lod/V2-PLAN.md section 1): the real
/// mesher draws a fluid side wall against a column the real renderer does not draw at the cover edge, and it shows through the LOD water. A faithful check
/// needs the game's block textures and a GPU frame, so it is not headless: it is the `water streaks` number that `tools/scripts/lod_look_shots.py shots
/// --scenes OS --diag 8,9` prints (must be 0 runs once V2-1 has landed). This test keeps the fault listed in the suite.
#[test]
#[ignore = "needs the GPU and the game's textures: the water-streak count of lod_look_shots.py (spot OS) is the check; must be 0 after V2-1"]
fn no_dark_water_line_at_the_real_lod_seam() {
    panic!("run: python -I tools/scripts/lod_look_shots.py shots --exe mc-client.exe --slice v2-1 --scenes OS --diag 8,9 --diag-scenes OS; expect 'water streaks: L 0 runs'");
}

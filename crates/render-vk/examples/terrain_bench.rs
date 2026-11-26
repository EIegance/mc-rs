//! `cargo run --release -p render-vk --example terrain_bench -- [--radius N] [--frames N] [--rounds N] [--size WxH] [--validation] [--palette off|on|ab] [--geometry random|lattice] [--ocean]`
//! (VK10's bench, VK11's GPU row, SOD-5's palette A/B, SOD-7's ordered translucent row; `--ocean`: every column has a flat water section of 256 surface
//! quads, like an ocean, and the camera is above it).
//!
//! A dense synthetic terrain (every section of a (2 * radius + 1)^2 column grid, five sections high, a few hundred random axis-aligned quads
//! each, one in eight with a translucent layer too) drawn by the native terrain into an offscreen target while the camera turns. Each
//! round runs the draw-list modes one after the other (VK7b's per-section draws, then each VK10 optimisation added, then all of them) and
//! prints, per mode, the median CPU microseconds the terrain spent recording a frame (`DrawStats::record_us`), the draw calls and
//! commands, the sections drawn / culled, the quads drawn / skipped, the frame time and the GPU time of a frame (timestamps). The last mode is
//! VK11's GPU culling (a compute pass makes the opaque draw lists; the CPU record time then includes the dispatches). Real GPU timings need the PC's device
//! (`MC_VK_DEVICE=<index>` picks it); on lavapipe the frame time is the CPU's rasteriser.
//!
//! SOD-5: `--palette on` draws with the 16-byte palette vertex (`Terrain::set_vertex_palette`), `--palette ab` runs both forms interleaved round by round
//! (the scene is built again for each) and prints the vertex bytes in the arenas and palettes, the CPU time the encoder takes a section, and the two forms'
//! frame and GPU times side by side for the "all" and the GPU-culling modes. `--geometry random` (default) has every quad at random float positions
//! (a palette's worst case: ~2 800 distinct values a section); `lattice` puts them on the 1/16 block grid with a few sprite uv, as a mesher's output is.
//! `--size 2560x1440` and more approximate a weak GPU (fill rate and vertex bandwidth bound).

use std::sync::Arc;
use std::time::Instant;

use render_vk::terrain::{compact_layer, vertex, CompactLayer, DrawOptions, Fog, FogMode, PassParams, Terrain};
use render_vk::{PresentWant, Renderer, RendererOptions};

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
}

fn vert(p: [f32; 3], uv: [f32; 2], rgba: [u8; 4]) -> [u32; 8] {
    [p[0].to_bits(), p[1].to_bits(), p[2].to_bits(), uv[0].to_bits(), uv[1].to_bits(), u32::from_le_bytes(rgba), 0, 0xF0 | 0xF0 << 16]
}

/// An axis-aligned quad facing `f` (0 +X, 1 +Y, 2 +Z, 3 -X, 4 -Y, 5 -Z), counter-clockwise from the side it faces.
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
    p.iter().flat_map(|c| vert(*c, uv, rgba)).collect()
}

#[derive(Clone, Copy, PartialEq)]
enum Geometry {
    /// Random float positions: every quad brings fresh values.
    Random,
    /// The 1/16 block grid and a few sprite uv, like a mesher's output.
    Lattice,
}

/// The vanilla-layout words of a layer of `quads` quads.
fn layer_words(rng: &mut Rng, quads: usize, alpha: u8, geometry: Geometry) -> Vec<u32> {
    let uvs = [[0.25, 0.25], [0.75, 0.25], [0.25, 0.75]];
    (0..quads)
        .flat_map(|_| {
            let f = (rng.next() % 6) as usize;
            let (span, plane, uv): (_, _, [f32; 2]) = match geometry {
                Geometry::Random => {
                    let span = |rng: &mut Rng| {
                        let lo = rng.range(0.0, 12.0);
                        (lo, lo + rng.range(0.5, 4.0))
                    };
                    let (x, y, z) = (span(rng), span(rng), span(rng));
                    ((x, y, z), rng.range(0.5, 15.5), uvs[(rng.next() % 3) as usize])
                }
                Geometry::Lattice => {
                    let span = |rng: &mut Rng| {
                        let lo = (rng.next() % 192) as f32 / 16.0;
                        (lo, lo + 1.0 + (rng.next() % 48) as f32 / 16.0)
                    };
                    let (x, y, z) = (span(rng), span(rng), span(rng));
                    // (a sprite's uv: a 16-texel tile of a 256-texel atlas at one of 24 places, 16 steps in a tile)
                    let tile = (rng.next() % 24) as f32;
                    let step = (rng.next() % 16) as f32;
                    ((x, y, z), (rng.next() % 256) as f32 / 16.0, [(tile * 16.0 + step) / 256.0, (tile * 16.0 + 15.0 - step) / 256.0])
                }
            };
            axis_quad(f, [span.0 .0, span.0 .1, span.1 .0, span.1 .1, span.2 .0, span.2 .1], plane, uv, [255, 255, 255, alpha])
        })
        .collect()
}

/// An ocean section's water: the surface quad of every block of the 16 x 16 column, near the top of the section (vanilla's `RenderBlocks` for still water).
fn ocean_words() -> Vec<u32> {
    (0..256)
        .flat_map(|i| {
            let (x, z) = ((i % 16) as f32, (i / 16) as f32);
            axis_quad(1, [x, x + 1.0, 0.0, 0.0, z, z + 1.0], 14.5, [0.25, 0.25], [255, 255, 255, 150])
        })
        .collect()
}

fn layer(index: usize, words: &[u32]) -> Arc<CompactLayer> {
    Arc::new(compact_layer(index, words, (words.len() / 8) as i32, 7, true, true, true))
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

fn median(v: &mut [f64]) -> f64 {
    v.sort_by(|a, b| a.partial_cmp(b).unwrap());
    v[v.len() / 2]
}

/// One section of the scene: its words (opaque layer, translucent layer).
type SectionWords = ((i32, i32, i32), Vec<u32>, Option<Vec<u32>>);

#[derive(Default)]
struct Acc {
    record_us: Vec<f64>,
    wall_ms: Vec<f64>,
    gpu_us: Vec<f64>,
    calls: f64,
    commands: f64,
    drawn: f64,
    culled: f64,
    quads: f64,
    skipped: f64,
    n: f64,
}

fn main() {
    let (mut radius, mut frames, mut rounds, mut size, mut validation) = (20i32, 150usize, 3usize, (1280u32, 720u32), false);
    let mut ocean = false;
    let (mut palette, mut geometry) = ("off".to_string(), Geometry::Random);
    let mut it = std::env::args().skip(1);
    while let Some(a) = it.next() {
        match a.as_str() {
            "--radius" => radius = it.next().and_then(|v| v.parse().ok()).expect("--radius N"),
            "--frames" => frames = it.next().and_then(|v| v.parse().ok()).expect("--frames N"),
            "--rounds" => rounds = it.next().and_then(|v| v.parse().ok()).expect("--rounds N"),
            "--size" => {
                let v = it.next().expect("--size WxH");
                let (w, h) = v.split_once('x').expect("--size WxH");
                size = (w.parse().expect("W"), h.parse().expect("H"));
            }
            "--validation" => validation = true,
            "--ocean" => ocean = true,
            "--palette" => palette = it.next().expect("--palette off|on|ab"),
            "--geometry" => {
                geometry = match it.next().expect("--geometry random|lattice").as_str() {
                    "random" => Geometry::Random,
                    "lattice" => Geometry::Lattice,
                    other => panic!("unknown geometry {other}"),
                }
            }
            other => panic!("unknown argument {other}"),
        }
    }
    let forms: Vec<bool> = match palette.as_str() {
        "off" => vec![false],
        "on" => vec![true],
        "ab" => vec![false, true],
        other => panic!("--palette off|on|ab, not {other}"),
    };
    let options = RendererOptions { validation, gpu_timer: true, want: PresentWant::Vsync, hdr: false };
    let mut r = Renderer::new_offscreen(size.0, size.1, &options).expect("renderer");
    let terrain = Arc::new(Terrain::new(r.device().clone()).expect("terrain"));
    r.set_world_pass(terrain.clone());
    let mut rgba = vec![0u8; 256 * 256 * 4];
    for y in 0..256usize {
        for x in 0..256usize {
            let c: [u8; 4] = match (x / 128, y / 128) {
                (0, 0) => [255, 60, 60, 255],
                (1, 0) => [60, 255, 60, 255],
                (0, 1) => [60, 60, 255, 255],
                _ => [200, 200, 200, 255],
            };
            rgba[(y * 256 + x) * 4..(y * 256 + x) * 4 + 4].copy_from_slice(&c);
        }
    }
    terrain.set_atlas(256, 256, rgba);

    // the scene's words: every section of the grid
    let mut rng = Rng(0x5EED_1234_ABCD_0001);
    let mut scene: Vec<SectionWords> = Vec::new();
    for x in -radius..=radius {
        for z in -radius..=radius {
            for y in 0..5 {
                let quads = 150 + (rng.next() % 200) as usize;
                let water = if ocean { y == 3 } else { (x + z + y).rem_euclid(8) == 0 };
                let opaque = layer_words(&mut rng, quads, 255, geometry);
                let translucent = water.then(|| if ocean { ocean_words() } else { layer_words(&mut rng, 24, 150, geometry) });
                scene.push(((x, y, z), opaque, translucent));
            }
        }
    }
    let modes = [
        ("+ facing buckets (all)", DrawOptions::default()),
        ("GPU culling (VK11)", DrawOptions { gpu_cull: true, ..DrawOptions::default() }),
        // every section drawn whole, nothing culled: the vertex fetch is the load (what a weak GPU with little memory bandwidth feels)
        ("no culling (vertex-bound)", DrawOptions { indirect: true, bucket_skip: false, cull: false, group: true, gpu_cull: false, gpu_translucent: false, front_to_back: false, solid_split: false }),
        // SOD-7: the blended and the depth-only translucent pass made on the GPU in the game's order
        ("+ GPU translucent (SOD-7)", DrawOptions { gpu_cull: true, gpu_translucent: true, ..DrawOptions::default() }),
    ];
    let all_modes = {
        let off = DrawOptions { indirect: false, bucket_skip: false, cull: false, group: false, gpu_cull: false, gpu_translucent: false, front_to_back: false, solid_split: false };
        [
            ("per-section draws (VK7b)", off),
            ("+ indirect multi-draw", DrawOptions { indirect: true, group: true, ..off }),
            ("+ frustum octree", DrawOptions { indirect: true, group: true, cull: true, ..off }),
            modes[0],
            modes[1],
            modes[3],
        ]
    };
    // the palette A/B runs the last two modes only
    let run_modes: &[(&str, DrawOptions)] = if palette == "off" { &all_modes } else { &modes };
    let proj = perspective(70.0, size.0 as f32 / size.1 as f32, 0.05, 16.0 * radius as f32 + 64.0);
    let fog = Fog { mode: FogMode::Off, start: 0.0, end: 0.0, density: 0.0, color: [0.0; 3], radial: false };
    let eye_y = if ocean { 90 } else { 40 };
    let cam = (0.0f64, f64::from(eye_y), 0.0f64);
    let pass = |layer: usize, depth_only: bool, mv: [f32; 16]| PassParams { layer, depth_only, cam, proj, model_view: mv, fog, alpha_ref: 0.1, lightmap: [0xFFFF_FFFF; 256] };

    // the CPU time the conversion takes with and without the palette form, per section (both layers of the scene, on this thread)
    let time_convert = |palette: bool| {
        vertex::set_palette_encoding(palette);
        let t = Instant::now();
        let mut sink = 0usize;
        for (_, a, b) in &scene {
            sink += layer(0, a).bytes.len();
            if let Some(b) = b {
                sink += layer(1, b).bytes.len();
            }
        }
        vertex::set_palette_encoding(false);
        std::hint::black_box(sink);
        t.elapsed().as_secs_f64() * 1e6 / scene.len() as f64
    };

    // per form and mode
    let mut accs: Vec<Vec<Acc>> = forms.iter().map(|_| run_modes.iter().map(|_| Acc::default()).collect()).collect();
    let mut bytes: Vec<(u64, u64, u64, f64, f64)> = forms.iter().map(|_| (0, 0, 0, 0.0, 0.0)).collect();
    for round in 0..rounds {
        for (fi, &pal) in forms.iter().enumerate() {
            terrain.set_vertex_palette(pal);
            let t0 = Instant::now();
            let mut sections: Vec<((i32, i32, i32), [u32; 2])> = Vec::with_capacity(scene.len());
            let mut convert_us = 0.0;
            for (key, a, b) in &scene {
                let c = Instant::now();
                let layers = [Some(layer(0, a)), b.as_ref().map(|b| layer(1, b))];
                convert_us += c.elapsed().as_secs_f64() * 1e6;
                sections.push((*key, terrain.upload_section(*key, 0, layers)));
            }
            sections.sort_by_key(|&((x, y, z), _)| {
                let (dx, dy, dz) = (x * 16 + 8, y * 16 + 8 - eye_y, z * 16 + 8);
                i64::from(dx) * i64::from(dx) + i64::from(dy) * i64::from(dy) + i64::from(dz) * i64::from(dz)
            });
            let opaque: Vec<u32> = sections.iter().map(|s| s.1[0]).collect();
            let water: Vec<u32> = sections.iter().filter(|s| s.1[1] != 0).map(|s| s.1[1]).rev().collect();
            if round == 0 {
                println!(
                    "scene ({}): {} sections, {} with water, built in {:.1} s ({:.0} us a section converting); target {}x{}",
                    if pal { "palette vertices" } else { "28-byte vertices" },
                    sections.len(),
                    water.len(),
                    t0.elapsed().as_secs_f64(),
                    convert_us / sections.len() as f64,
                    size.0,
                    size.1
                );
            }
            // one frame so the uploads are in the arenas, then the stats
            r.clear_color().set([0.0, 0.0, 0.0, 1.0]);
            assert!(r.begin_frame().expect("begin_frame"));
            terrain.queue_pass(pass(0, false, look(0.0, -0.25)), &opaque);
            r.end_frame().expect("end_frame");
            let st = terrain.stats();
            bytes[fi] = (st.vertex_bytes, st.palette_bytes, st.sections as u64, st.vertex_bytes_per_section(), bytes[fi].4);
            for (mi, (_, opts)) in run_modes.iter().enumerate() {
                terrain.set_draw_options(*opts);
                for f in 0..frames + 10 {
                    let mv = look(f as f32 * 0.21 + round as f32, -0.25);
                    let started = Instant::now();
                    r.clear_color().set([0.0, 0.0, 0.0, 1.0]);
                    assert!(r.begin_frame().expect("begin_frame"));
                    terrain.queue_pass(pass(0, false, mv), &opaque);
                    terrain.queue_pass(pass(1, true, mv), &water);
                    terrain.queue_pass(pass(1, false, mv), &water);
                    r.end_frame().expect("end_frame");
                    let gpu = r.take_gpu_us();
                    if f >= 10 {
                        let s = terrain.stats().frame;
                        let a = &mut accs[fi][mi];
                        a.record_us.push(f64::from(s.record_us));
                        a.wall_ms.push(started.elapsed().as_secs_f64() * 1000.0);
                        a.gpu_us.push(gpu as f64);
                        a.calls += f64::from(s.calls);
                        a.commands += f64::from(s.commands);
                        a.drawn += f64::from(s.drawn);
                        a.culled += f64::from(s.culled);
                        a.quads += f64::from(s.quads_drawn);
                        a.skipped += f64::from(s.quads_skipped);
                        a.n += 1.0;
                    }
                }
            }
            // the next form starts from an empty terrain (the switch drops the sections; without one the same sections are replaced)
            for (k, h) in &sections {
                terrain.remove_section(*k, *h);
            }
            bytes[fi].4 = convert_us / scene.len() as f64;
        }
    }
    println!("{:28} {:>10} {:>9} {:>8} {:>8} {:>9} {:>8} {:>8} {:>10} {:>10} {:>8}", "mode", "record us", "wall ms", "gpu ms", "calls", "commands", "drawn", "culled", "quads", "skipped", "fps");
    for (fi, &pal) in forms.iter().enumerate() {
        if forms.len() > 1 {
            println!("-- {}", if pal { "palette vertices (16 B)" } else { "28-byte vertices" });
        }
        for ((name, _), a) in run_modes.iter().zip(accs[fi].iter_mut()) {
            let wall = median(&mut a.wall_ms);
            println!(
                "{:28} {:10.0} {:9.2} {:8.2} {:8.0} {:9.0} {:8.0} {:8.0} {:10.0} {:10.0} {:8.0}",
                name,
                median(&mut a.record_us),
                wall,
                median(&mut a.gpu_us) / 1000.0,
                a.calls / a.n,
                a.commands / a.n,
                a.drawn / a.n,
                a.culled / a.n,
                a.quads / a.n,
                a.skipped / a.n,
                1000.0 / wall
            );
        }
    }
    println!();
    println!("{:24} {:>14} {:>14} {:>10} {:>14} {:>16}", "vertex form", "vertex bytes", "palette bytes", "sections", "bytes/section", "convert us/section");
    for (fi, &pal) in forms.iter().enumerate() {
        let (v, p, s, per, conv) = bytes[fi];
        println!("{:24} {:14} {:14} {:10} {:14.0} {:16.1}", if pal { "palette (16 B)" } else { "28 B" }, v, p, s, per, conv);
    }
    if forms.len() > 1 {
        let (off, on) = (bytes[0], bytes[1]);
        println!("total vertex memory: {:.1} MB -> {:.1} MB ({:+.1} %)", (off.0 + off.1) as f64 / 1e6, (on.0 + on.1) as f64 / 1e6, ((on.0 + on.1) as f64 / (off.0 + off.1) as f64 - 1.0) * 100.0);
        println!("encoder cost a section (convert with the palette form minus without), measured alone: {:.1} us", time_convert(true) - time_convert(false));
        for (mi, (name, _)) in run_modes.iter().enumerate() {
            let (mut a, mut b) = (accs[0][mi].gpu_us.clone(), accs[1][mi].gpu_us.clone());
            let (mut wa, mut wb) = (accs[0][mi].wall_ms.clone(), accs[1][mi].wall_ms.clone());
            let (ga, gb) = (median(&mut a) / 1000.0, median(&mut b) / 1000.0);
            let (fa, fb) = (median(&mut wa), median(&mut wb));
            println!("{name}: gpu {ga:.3} -> {gb:.3} ms ({:+.1} %), frame {fa:.3} -> {fb:.3} ms ({:+.1} %)", (gb / ga - 1.0) * 100.0, (fb / fa - 1.0) * 100.0);
        }
    }
    let counters = r.device().instance().counters();
    drop(r);
    drop(terrain);
    if validation {
        println!("validation: {} errors, {} warnings", counters.errors(), counters.warnings());
    }
}

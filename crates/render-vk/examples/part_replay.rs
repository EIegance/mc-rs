//! `cargo run --release -p render-vk --example part_replay -- [options] DUMP...` (VK12's look gate and bench).
//!
//! Each DUMP is a `part_dump.bin` the GL client wrote with `MC_PART_DUMP` (see `particles::replay`). The native particle pass draws the
//! dump's particles over the dump's "before" picture and depth; the result is compared with the "after" picture OpenGL drew. Prints one
//! line per dump and `PART_REPLAY OK n/n` at the end (exit 1 when a dump differs by more than `--max-percent` or the validation layer
//! reports anything).
//!
//!   --tol N          a pixel differs when a colour channel is off by more than N (default 8)
//!   --max-percent P  the largest share of differing pixels a dump may have (default 100: report only)
//!   --png DIR        write `<dump>.png` per dump: GL after | native pass | difference x4 (and, for the report, the worst three as `worst-N.png`)
//!   --bench N        also time `ParticlePass::record` N times per dump (CPU ms, median / p95)
//!   --no-validation  without the Khronos validation layer (the default asks for it and counts its messages)
//!
//! `MC_VK_DEVICE=<index>` picks the device. Needs a Vulkan device (lavapipe on the GCP VM).

use std::path::{Path, PathBuf};
use std::sync::Arc;

use render_vk::device::Device;
use render_vk::particles::replay::{compare, Dump, DiffStats, Replay};
use render_vk::{Instance, VkError};

struct Args {
    tol: u8,
    max_percent: f64,
    png: Option<PathBuf>,
    bench: usize,
    validation: bool,
    dumps: Vec<PathBuf>,
}

/// One dump's result, kept for the worst-three pictures.
struct Row {
    name: String,
    diff: DiffStats,
    gl: Vec<u8>,
    vk: Vec<u8>,
    w: u32,
    h: u32,
}

fn parse() -> Args {
    let mut a = Args { tol: 8, max_percent: 100.0, png: None, bench: 0, validation: true, dumps: Vec::new() };
    let mut it = std::env::args().skip(1);
    while let Some(arg) = it.next() {
        match arg.as_str() {
            "--tol" => a.tol = it.next().and_then(|v| v.parse().ok()).expect("--tol N"),
            "--max-percent" => a.max_percent = it.next().and_then(|v| v.parse().ok()).expect("--max-percent P"),
            "--png" => a.png = it.next().map(PathBuf::from),
            "--bench" => a.bench = it.next().and_then(|v| v.parse().ok()).expect("--bench N"),
            "--no-validation" => a.validation = false,
            other => a.dumps.push(PathBuf::from(other)),
        }
    }
    a
}

fn write_png(path: &Path, w: u32, h: u32, rgba: &[u8]) {
    let file = std::fs::File::create(path).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
    let mut enc = png::Encoder::new(std::io::BufWriter::new(file), w, h);
    enc.set_color(png::ColorType::Rgb);
    enc.set_depth(png::BitDepth::Eight);
    let mut writer = enc.write_header().expect("png header");
    let rgb: Vec<u8> = rgba.as_chunks::<4>().0.iter().flat_map(|p| [p[0], p[1], p[2]]).collect();
    writer.write_image_data(&rgb).expect("png data");
}

/// GL's picture, the native pass' picture and their difference (x4), side by side.
fn side_by_side(gl: &[u8], vk: &[u8], w: u32, h: u32) -> Vec<u8> {
    let mut out = vec![255u8; (3 * w * h * 4) as usize];
    for y in 0..h as usize {
        for x in 0..w as usize {
            let i = (y * w as usize + x) * 4;
            let diff: Vec<u8> = (0..3).map(|c| (gl[i + c].abs_diff(vk[i + c]) as u32 * 4).min(255) as u8).collect();
            for (panel, px) in [(0usize, &gl[i..i + 3]), (1, &vk[i..i + 3]), (2, &diff[..])] {
                let o = (y * (3 * w as usize) + panel * w as usize + x) * 4;
                out[o..o + 3].copy_from_slice(px);
            }
        }
    }
    out
}

fn percentile(sorted: &[f64], p: f64) -> f64 {
    sorted[((sorted.len() - 1) as f64 * p).round() as usize]
}

fn main() {
    let args = parse();
    if args.dumps.is_empty() {
        eprintln!("usage: part_replay [--tol N] [--max-percent P] [--png DIR] [--bench N] [--no-validation] DUMP...");
        std::process::exit(2);
    }
    let instance = match Instance::new(args.validation) {
        Ok(i) => Arc::new(i),
        Err(e @ (VkError::Load(_) | VkError::NoDevice | VkError::ValidationUnavailable(_))) => {
            eprintln!("part_replay: {e}");
            std::process::exit(1);
        }
        Err(e) => panic!("instance: {e}"),
    };
    let counters = instance.counters();
    println!("device: {}", instance.caps().device_name);
    let device = Device::new(instance, None).expect("device");
    if let Some(dir) = &args.png {
        std::fs::create_dir_all(dir).expect("png dir");
    }
    let mut results: Vec<Row> = Vec::new();
    let mut bad = 0;
    for path in &args.dumps {
        let bytes = std::fs::read(path).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
        let dump = Dump::from_bytes(&bytes).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
        let name = path.file_stem().map_or_else(|| "dump".into(), |s| s.to_string_lossy().into_owned());
        let mut replay = Replay::new(&device, dump.width, dump.height).expect("replay");
        replay.load_textures(&dump.textures).expect("textures");
        let (frame, stats) = replay.render_dump(&dump).expect("render");
        // what GL's pass changed (the scale of the comparison), and how far the native pass is from GL's result
        let changed = compare(&dump.before, &dump.after, 0);
        let diff = compare(&dump.after, &frame.rgba, args.tol);
        let skipped = if stats.skipped_runs > 0 { format!(", {} runs without texture", stats.skipped_runs) } else { String::new() };
        println!(
            "{name:14} {}x{} {:5} particles in {} draws{skipped}; GL changed {:6.3} % of the pixels; native vs GL: {:7.3} % differ (tol {}), max {}, mean {:.3}",
            dump.width,
            dump.height,
            stats.instances,
            stats.draws,
            changed.percent,
            diff.percent,
            args.tol,
            diff.max,
            diff.mean
        );
        if args.bench > 0 {
            let times = replay.time_record(&dump.state, &dump.batch, args.bench).expect("bench");
            println!("{name:14} record: median {:.4} ms, p95 {:.4} ms, min {:.4} ms ({} runs, {} bytes of instances)", percentile(&times, 0.5), percentile(&times, 0.95), times[0], times.len(), stats.bytes);
        }
        if diff.percent > args.max_percent {
            bad += 1;
        }
        if let Some(dir) = &args.png {
            write_png(&dir.join(format!("{name}.png")), 3 * dump.width, dump.height, &side_by_side(&dump.after, &frame.rgba, dump.width, dump.height));
        }
        results.push(Row { name, diff, gl: dump.after.clone(), vk: frame.rgba.clone(), w: dump.width, h: dump.height });
        drop(replay);
    }
    if let Some(dir) = &args.png {
        let mut order: Vec<usize> = (0..results.len()).collect();
        order.sort_by(|a, b| results[*b].diff.percent.total_cmp(&results[*a].diff.percent));
        for (rank, i) in order.iter().take(3).enumerate() {
            let r = &results[*i];
            write_png(&dir.join(format!("worst-{}-{}.png", rank + 1, r.name)), 3 * r.w, r.h, &side_by_side(&r.gl, &r.vk, r.w, r.h));
        }
    }
    drop(device);
    let (errors, warnings) = (counters.errors(), counters.warnings());
    if args.validation {
        println!("validation: {errors} errors, {warnings} warnings");
        for m in counters.messages() {
            println!("  {m}");
        }
    }
    let n = results.len();
    if bad > 0 || errors > 0 || warnings > 0 {
        println!("PART_REPLAY FAILED: {bad} of {n} dumps over {} %, validation {errors}/{warnings}", args.max_percent);
        std::process::exit(1);
    }
    println!("PART_REPLAY OK {n}/{n}");
}

//! `blend_quality` (world gen project, WG-C4): the blend quality harness. For seeds x configs x frontier shapes it generates old
//! vanilla chunks next to chunks of a new config, with and without blending, and measures the seam (height steps, surface
//! materials, water, floating blocks, cave dead ends, cost). Writes a markdown report and two PNGs per case.
//!
//!   cargo run --release -p mc-core --example blend_quality -- [--out DIR] [--seeds 1,2,3] [--configs a,b] [--shapes edge,corner]
//!                                                              [--quick] [--no-png] [--serial] [--check]
//!
//! `--out` defaults to `U:/mcwt/reports/blend-quality`: `report.md`, `<case>.png` (isometric seam area; old chunks brighter),
//! `<case>_top.png` (top-down: ground height without blending | with blending | biomes with blending; red = frontier).
//! `--seeds` takes indexes 0..3 (the three fixed seeds) or `raw:<seed>`; `--quick` = seed 0, the two extreme configs, edge + island.
//! `--check` exits 1 when a case breaks `THRESHOLDS`. `--serial` runs the seeds one after the other (cleaner timings).

mod harness;

use harness::*;

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let mut opts = Options::full();
    let mut out = std::path::PathBuf::from("U:/mcwt/reports/blend-quality");
    let (mut png, mut check) = (true, false);
    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--out" => {
                i += 1;
                out = args[i].clone().into();
            }
            "--seeds" => {
                i += 1;
                opts.seeds = args[i].split(',').map(|s| s.strip_prefix("raw:").map_or_else(|| SEEDS[s.parse::<usize>().unwrap()], |v| v.parse().unwrap())).collect();
            }
            "--configs" => {
                i += 1;
                opts.configs = args[i].split(',').map(str::to_string).collect();
            }
            "--shapes" => {
                i += 1;
                opts.shapes = args[i]
                    .split(',')
                    .map(|n| *SHAPES.iter().find(|s| s.name() == n).expect("shape"))
                    .collect();
            }
            "--quick" => {
                opts.seeds = vec![SEEDS[0]];
                opts.configs = vec!["sea+30".into(), "mountains-x3".into()];
                opts.shapes = vec![Shape::Edge, Shape::Island];
            }
            "--no-png" => png = false,
            "--serial" => opts.serial = true,
            "--check" => check = true,
            other => panic!("unknown argument {other}"),
        }
        i += 1;
    }
    opts.out = png.then(|| out.clone());
    let t = std::time::Instant::now();
    let results = run(&opts);
    std::fs::create_dir_all(&out).unwrap();
    let text = report(&results);
    std::fs::write(out.join("report.md"), &text).unwrap();
    println!("{}", summary_table(&results));
    for l in worst_lines(&results) {
        println!("{l}");
    }
    println!(
        "{} cases in {:.0} s; report {}",
        results.len(),
        t.elapsed().as_secs_f64(),
        out.join("report.md").display()
    );
    if check {
        let bad: Vec<String> = results
            .iter()
            .flat_map(|r| violations(r, &THRESHOLDS))
            .collect();
        for b in &bad {
            println!("THRESHOLD: {b}");
        }
        if !bad.is_empty() {
            std::process::exit(1);
        }
        println!("thresholds OK");
    }
}

//! `worldgen_bench` as a test (WG-A1): a quick smoke run that checks the stage-timer plumbing end to end, and the way to run
//! the full bench on a VM through `remote.py test`, which only runs tests:
//!
//!   python -I tools/scripts/remote.py test --vm aws -- --profile release -k worldgen_bench --env WORLDGEN_BENCH=full
//!
//! (testpar runs the test with `--nocapture`, so the same summary the example prints comes back). `WORLDGEN_BENCH=full` is the
//! example's default run (radius 10, four seeds, five runs); any other value of the variable is taken as the example's
//! arguments, e.g. `--env "WORLDGEN_BENCH=--radius 6 --runs 3"`.

#[allow(dead_code)]
#[path = "../examples/worldgen_bench.rs"]
mod bench;

use mc_core::gen_timing;

#[test]
fn worldgen_bench_smoke_is_deterministic_and_counts_every_chunk() {
    if std::env::var_os("WORLDGEN_BENCH").is_some() {
        // (the full run below owns the global timer switch in this process)
        return;
    }
    let (a, b) = {
        let quick = vec!["--quick".to_string()];
        (bench::run_on_big_stack(quick.clone()), bench::run_on_big_stack(quick))
    };
    assert_eq!(a.len(), 1);
    assert_eq!(a[0].hash, b[0].hash, "two runs of the same seed differ");
    assert!(a[0].populated > 0 && a[0].generated >= a[0].populated);
    // every generated chunk passes through exactly one terrain scope, and the timers are off again afterwards
    assert!((a[0].terrain_calls_per_chunk - 1.0).abs() < 1e-9, "{}", a[0].terrain_calls_per_chunk);
    assert!(!gen_timing::enabled());
    // the stages are measured (terrain and ores are never free)
    assert!(a[0].stage_ms.iter().sum::<f64>() > 0.0);
}

/// The full bench, on request only (`WORLDGEN_BENCH` set): prints the summary.
#[test]
fn worldgen_bench_full_on_request() {
    let Ok(v) = std::env::var("WORLDGEN_BENCH") else { return };
    // (`;` separates several runs: `WORLDGEN_BENCH="--preset a --radius 6;--preset b --radius 6"`)
    for run in v.split(';') {
        let argv: Vec<String> = if run == "full" || run.trim().is_empty() { Vec::new() } else { run.split_whitespace().map(String::from).collect() };
        println!("WGB run: {run}");
        bench::run_on_big_stack(argv);
    }
}

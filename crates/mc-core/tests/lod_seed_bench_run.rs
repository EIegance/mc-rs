//! `lod_seed_bench` as a test, the way to run it on a VM through `remote.py test` (which only runs tests; the summary comes back in the log):
//!
//!   python -I tools/scripts/remote.py test --vm auto -- --profile release -k lod_seed_bench_run --env "LOD_SEED_BENCH=--quick"
//!
//! Without the variable the test does nothing.

#[allow(dead_code)]
#[path = "../examples/lod_seed_bench.rs"]
mod bench;

#[test]
fn lod_seed_bench_runs_on_request() {
    if std::env::var_os("LOD_SEED_BENCH").is_some() {
        std::thread::Builder::new().stack_size(512 << 20).spawn(bench::main).unwrap().join().unwrap();
    }
}

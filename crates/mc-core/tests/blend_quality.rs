//! WG-C4: the blend quality harness (`examples/blend_quality`) on a small matrix - the two extreme configs and the vanilla control on a
//! straight edge and an island of old chunks, seed 12345 - asserting the thresholds the harness states (`harness::THRESHOLDS`), plus
//! the shape of its own output. The full matrix: `python -I tools/scripts/blend_quality.py`.

#[path = "../examples/blend_quality/harness.rs"]
mod harness;

use harness::*;

fn small() -> Options {
    Options {
        seeds: vec![SEEDS[0]],
        configs: vec!["sea+30".into(), "mountains-x3".into(), "vanilla".into()],
        shapes: vec![Shape::Edge, Shape::Island],
        out: None,
        serial: true,
    }
}

fn run_big_stack(o: Options) -> Vec<CaseResult> {
    std::thread::Builder::new().stack_size(256 << 20).spawn(move || run(&o)).unwrap().join().unwrap()
}

#[test]
fn extreme_configs_stay_within_thresholds() {
    let results = run_big_stack(small());
    assert_eq!(results.len(), 6);
    // The cost check is a ratio of CPU time, not wall time (see `harness::thread_cpu`): a thread's CPU time counts only while it
    // runs, so the ~16 jobs of a full check on the VM do not stretch it, and the cheapest of `COST_REPS` interleaved runs per cell is
    // the cost. The CLI's worst was 1.72x in wall time
    // (`THRESHOLDS`); the limit is looser than the CLI's 2.0 because the cache and the SMT siblings still move a thread's cycles under load. The quality checks below are unchanged.
    let t = Thresholds { cost_ratio: 3.0, ..THRESHOLDS };
    let bad: Vec<String> = results.iter().flat_map(|r| violations(r, &t)).collect();
    assert!(bad.is_empty(), "{}", bad.join("\n"));
    // blending closes the seam the extreme config opens: mountains-x3 on a straight edge without blending has a cliff
    let m = results.iter().find(|r| r.name == "s12345_mountains-x3_edge").unwrap();
    assert!(m.plain.seam.max() >= 20, "the unblended seam is a cliff (max {})", m.plain.seam.max());
    assert!(m.blend.seam.max() <= 6, "blended seam max {}", m.blend.seam.max());
    assert!(m.blend.straight_biome <= 4 && m.plain.straight_biome >= 200, "dithered biome border: {} vs {}", m.blend.straight_biome, m.plain.straight_biome);
    // sea level +30: the unblended seam is a water wall, blending leaves none beside the old chunks
    let s = results.iter().find(|r| r.name == "s12345_sea+30_edge").unwrap();
    assert!(s.plain.leak_h_seam >= 20 && s.blend.leak_h_seam == 0, "water wall {} -> {}", s.plain.leak_h_seam, s.blend.leak_h_seam);
    // WG-C2b: the surface material continues across the seam (grass next to grass, no sand line where the sea differs by 30)
    assert!(s.plain.seam_top_frac() >= 0.5 && s.blend.seam_top_frac() <= 0.08, "top block {} -> {}", s.plain.seam_top_frac(), s.blend.seam_top_frac());
    assert!(s.blend.straight_top <= 40, "top-block line {}", s.blend.straight_top);
    // the control (vanilla next to vanilla) has no zone and is not touched
    let v = results.iter().find(|r| r.name == "s12345_vanilla_edge").unwrap();
    assert_eq!(v.zone_chunks, 0);
    assert_eq!(v.plain.seam.max(), v.blend.seam.max());
}

#[test]
fn report_has_every_case_and_the_summary() {
    let mut o = small();
    o.configs = vec!["mountains-x3".into()];
    o.shapes = vec![Shape::Corner];
    let results = run_big_stack(o);
    let text = report(&results);
    assert!(text.contains("s12345_mountains-x3_corner") && text.contains("## Worst cases") && text.contains("seam step p95 / max"));
    assert!((0.0..=100.0).contains(&results[0].score));
}

#[test]
fn shapes_are_what_they_say() {
    let count = |s: Shape| (0..CH).flat_map(|z| (0..CW).map(move |x| (x, z))).filter(|&(x, z)| s.is_old(x, z)).count();
    assert_eq!(count(Shape::Edge), 10 * CH as usize);
    assert_eq!(count(Shape::Island), 36);
    assert!(count(Shape::Corner) > count(Shape::Edge));
    let r = count(Shape::Ragged);
    assert!(r > 8 * CH as usize && r < 13 * CH as usize);
    // every shape has a chunk-aligned seam: an old chunk with a new neighbour
    for s in SHAPES {
        assert!((0..CH).any(|z| (0..CW - 1).any(|x| s.is_old(x, z) && !s.is_old(x + 1, z))), "{s:?}");
    }
}

#[test]
fn histogram_percentiles() {
    let mut h = Hist::default();
    assert_eq!((h.max(), h.pct(0.95)), (0, 0));
    h.0 = vec![2, 3, 2, 2, 0, 0, 0, 0, 0, 1];
    assert_eq!(h.total(), 10);
    assert_eq!(h.max(), 9);
    assert_eq!(h.pct(0.5), 1);
    assert_eq!(h.pct(0.95), 9);
}

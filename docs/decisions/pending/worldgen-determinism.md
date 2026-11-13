# Worldgen determinism: fixes after the audit (2026-11-11)

Follows `worldgen-determinism-audit.md`. Branch of agent-determinism.

- **Risk 1 fixed.** `mc_jvm::det_math` (sin cos atan2 hypot powf exp ln log2) wraps the pinned `libm` crate (=0.2.16, pure Rust).
  Every non-vanilla worldgen call site uses it (regions, cone, shaping, stamps, formations, cavity, deep_gen, cave_kinds, biome_layer zoom count).
  Vanilla worldgen never used the std libm, so the oracle-tested terrain is untouched.
- **Ban.** `crates/mc-worldgen-config/clippy.toml` and `crates/mc-core/clippy.toml` list `disallowed-methods` (f64 / f32 libm methods).
  mc-core allows them crate-wide and `#![deny(clippy::disallowed_methods)]` switches the ban on in the worldgen modules (overworld, biome_layer,
  biome_source, blend, deep_gen, end, nether, noise, tree, tree_custom, gen_config, worldgen_ext, worldgen_upgrade, beta, structure, perf/terrain).
  `java_math` (D240, vanilla parity, OS-dependent by design) is not a std method and stays (audit risk 2).
- **ENGINE_VERSION stays 1.** The wide Linux comparison (736 digest groups: 8 seeds x 23 configs x 4 spots, plus the 128 frozen rows) shows the
  libm swap moved no block on Linux. A bump would only make old worlds' engine-1 stamps unusable for `old_config` blending. If a later sample
  differs, bump then (the frozen test's `DET_DIFF=1` report lists the rows).
- **Risk 5 fixed:** `regions.rs` `bounds` is a BTreeMap (no per-run RandomState order).
- **Not done (small, list for the sampler slice):** risk 4 (fail closed when a stamp sha / pack is missing: `ScatterSet::new` still drops it
  silently), risk 7 (reset MXCSR to 0x1F80 in sampler worker threads), risk 3 (generation history, a design rule of the sampler).
- **Check:** `tools/scripts/det_check.py` builds the test exes on the VM (Linux native + `x86_64-pc-windows-gnullvm`), runs the Windows exe on
  the PC, diffs the digest lines. Pinned test `mc-core/tests/worldgen_digest.rs` + `tests/data/worldgen_digest.txt` runs on both OSes.

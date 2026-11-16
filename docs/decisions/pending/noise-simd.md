# NOISE-SIMD (review-1113 perf row 8)

- `ImprovedNoise::add` (crates/mc-core/src/noise.rs) has a lane kernel `add_lanes::<N>`: N columns (x,z) per step, the y loop and
  the gradient-cache decisions are shared (they do not depend on the column). Per lane the float ops are the scalar ones in the
  scalar order, no FMA, no reassociation; table lookups stay scalar. Compiled twice: N=2 (SSE2 baseline) and N=4 with
  `#[target_feature(enable = "avx2")]` (runtime `is_x86_feature_detected`). Written as lane arrays so LLVM vectorises it.
- Decision: the default is AVX2 when detected, else the SCALAR code. The 2-wide SSE2 kernel measured SLOWER than scalar
  (1.2-1.5x slower on the call shapes; SSE2 has no blend / 64-bit compare, so the select masks cost more than the lanes save).
  It stays selectable (`MC_NOISE_SIMD=sse2`, bit-identity tested) but is never chosen automatically. Non-x86-64: scalar only.
- `MC_NOISE_SIMD=scalar|sse2|avx2` forces a mode (A/B, safety valve).
- NaN: a NaN's sign/payload may differ between modes (operand order of commutative ops); the tests treat two NaNs as equal.
  Worldgen never sees one. All non-NaN results are bit-identical.
- Measured (gcp, `noise_modes_bench`, ms per 320k `add` calls, scalar / sse2 / avx2): 5x33x5 8700 / 11100 / 4820;
  5x17x5 4590 / 5990 / 2550; 16x1x16 1890 / 2780 / 1360.
- Measured (oracle VM, PMU, `noise_simd_gen`, 16x16 raw terrain chunks): 2360 -> 1860 Minsn (-21 %), 174 -> 142 ms (-18 %).

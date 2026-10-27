# WG-B7: exactness fuzz (World Studio == server) - decisions and findings

`world-studio/src/exactness_fuzz.rs`: random valid configs (seeded stream), random origins, 2 x 2 chunks. Compares (a) map
samples (`MapEngine`), (b) raw chunks (`Gen3d` Raw vs `generate()`), (c) populated chunks (`Gen3d` Full vs the server's
`load_chunk` in the preview's order). Default 25 cases (1.7 s release); `WG_FUZZ_CASES=500`, `WG_FUZZ_SEED`, `WG_FUZZ_CASE=<n>`
(replay one case of the stream).

1. **Ranges narrower than the validator (validator gaps, not changed here):**
   - carver `range` 2..=16 (validator 1..=16): 1 makes `nextInt(0)` in `carve_tunnel` (overworld.rs, tunnel count).
   - sand / clay / gravel patch sizes 3..=128 (validator 0..=128): a disc does `nextInt(size - 2)` (feature.rs `disc`).
   - carver `max_y` 1..=127 (validator 1..=255): the raw stage's chunk arrays are 128 high; above that carve_ellipsoid indexes
     out of bounds (overworld.rs). WG-D2 (height engine) lifts this.
   - block ids of ores / gravel: `World::can_place_id` only (validator 1..=4095): an unported id stops the server with the
     `block callbacks not ported yet` assert (world.rs set_block_in_chunk).
   Each is a config the validator accepts that the generator cannot run. Fix options: tighten the validator ranges (user call).
2. Not mutated: a decorator's `biome` and `kind` (not editable in the app). Decorator attempts up to 200 (validator 10000).
3. Refusals ("Already decorating", WG-B4 quirk) skip (c) only; (a) and (b) are still compared for them.
4. **Open mismatch (long run, 2 of 500 configs):** case 89 (stream 0xb7f0225eed) and case 184 differ in 3-8 blocks per
   chunk (lily pads at y=112, a few y=0 blocks). Replay: `WG_FUZZ_CASES=185 WG_FUZZ_CASE=184`. Diagnosis so far: `generate()` is
   order-independent (checked), and the preview's population fed with the cached raw chunks equals the preview's output; the
   server path (raw generated on demand inside `load_chunk`) differs. So on-demand generation inside a load changes something
   the population reads. Which side is vanilla is not decided here (needs an oracle probe or a reading of the original).

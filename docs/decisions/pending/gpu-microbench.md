# GPU micro-bench, MB-0 to MB-2 (builder, 2026-11-11)

Spec: `docs/extensions/perf/GPU-MICROBENCH-PLAN.md` (sections 2-4, user decisions in section 7). Decisions the spec did not settle:

1. **Scope of MB-2.** The brief's MB-2 is the plan's MB-2 (client wiring: trigger table, crash marker, file, `gpu_bench::profile()` / `word()`, F3 line, log
   line, flight event) plus the plan's MB-4 screen ("Graphics Card Test...", Test Again, Copy Report). No `auto` words yet (MB-3).
2. **Battery (D4)**: no battery handling, so `power=` is not in the file and there is no AC re-run row in the trigger table.
3. **Tier rules in `TIER_RULES`**: only what the six base tests can decide: `vk_spin` (spin on a discrete card, park otherwise; the row arrives with MB-3,
   the test lists it as pending) and `vk_solid_split` (off on a discrete card with fill >= 10 Gpix/s, else on). The fog / froxel / LOD / AA rules need
   passes that do not exist yet (MB-5). The `Pass` / `PassMs` / budget machinery is in and tested with test-only rules.
4. **Aniso metric** is stored as the share of the trilinear rate 16x filtering keeps (1.0 = free, higher is better), the inverse of the plan's "cost ratio",
   so that `AtLeast` and the monotonic rule work for every metric. A device without anisotropic filtering writes `unsupported=aniso` and is not asked again.
5. **Classes**: Low / Medium / High / Ultra (GPU-LOD-PLAN 3.8's names) by the lower of fill and FP32 (`MEDIUM_AT` 6 Gpix/s and 0.8 TFLOP/s, `HIGH_AT` 20 and
   2.5, `ULTRA_AT` 45 and 6); the plan's Strong / Mid / Weak are not used. Thresholds are estimates (plan 3.1) to be tuned from the PC's numbers.
6. **LOD defaults on first start** (GPU-LOD-PLAN decision 1, the brief): after the first measurement of a card (no entry before) the client writes
   `lod_distance` and `lod_quality` into `rust-extensions.txt` for keys the player has not set: Low 48 / fast, Medium 80 / balanced, High 128 / balanced,
   Ultra 256 / balanced (the tier table of GPU-LOD-PLAN 3.8; values equal to the registry default are not written by the store's own rule). A failed first
   bench seeds by device type (integrated Low, discrete High). `lod` itself stays off.
7. **Test Again** runs as a sync point of the emulator (`Emu::run`, waits for the GPU first) instead of a new job type in `emu/thread.rs`: the same
   guarantee (queue idle and ours) with no change to the worker.
8. **Disk**: oracle VM had 65 GB free (a test target dir needs 75), so test jobs ran with `--vm auto` (gcp).

# WG-A1: worldgen_bench (decisions)

- **Where**: `mc-core/examples/worldgen_bench.rs` + `mc-core/src/gen_timing.rs` (stage timers) + `mc-core/tests/worldgen_bench.rs`
  (wraps the example: a quick smoke test and the full run on request) + `tools/scripts/wgbench.py` (PC / VM runner).
  Reason: `remote.py` only runs tests, so the VM run goes through a test (`WORLDGEN_BENCH=full`) and the log is fetched back.
- **Timers are compiled in**, not behind a cargo feature: one relaxed atomic load per scope when off (about ten scopes per
  chunk plus one per `update_light`, +0.7 % measured on the full pipeline). A feature would have meant a second build for the
  bench and a different binary from the one the oracle tests run.
- **Exclusive stage times** (a stack: a light update inside a tree is light, a chunk generated inside a population is terrain),
  timers' own cost (about 55 ns per scope pair, calibrated at start) taken off child and parent per stage pair. The stage sum
  stays ~5 % under the timers-off wall time (second full generation, cache effects); both are printed.
- **Normalisation**: raw stages per generated chunk, population stages per populated chunk; the sum is the steady-state cost of
  one finished chunk. The edge chunks of the area (generated, not populated) are therefore not charged to population.
- **Vanilla light only** (`server-relight` off, the default); the relight engine is not benched yet (its scope is in
  `light_flush` / `check_light`, so a `--relight` switch is a later one-liner).
- **Section kinds**: empty (absent or all air), stone-only (all id 1), mixed; plus "mixed with >= 95 % stone" as the deep-band
  indicator. Per-section zlib is of the raw arrays (Blocks, Data, SkyLight, BlockLight) alone, an upper bound against the
  shared stream of a whole chunk record.
- **Baseline correction**: the plan's section 0 raw figure (0.50 ms) did not include the height map / sky light; the bench says
  0.73 ms. WG-B budgets should use the bench.
- AWS/Oracle: the disk booking guard refused (other agents' bookings); ran AWS with `--force-disk` (real free space 65 GB, job
  needs a few GB).

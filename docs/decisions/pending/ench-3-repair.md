## D-pending: ENCH-3 `ench_ext::repair` (pure repair economy)

**What.** `crates/mc-core/src/ench_ext/repair.rs` (+ `repair/tests.rs`): `RepairState` (the `tag.RustEnch` compound: `V` byte 1,
`RepairDebt`, `MergeDebt`, `MergeCount`, int micro-bars, read / write on a tag or an `ItemStack`), `Curve` (k, g of spec 5.2
per `Kind::{Material, Xp}`), `Curve::price` (integer cumulative price `F`), `debt_delta`, `quote_at` / `quote`,
`max_restorable` (binary search on the monotone quote), `Quote::{Units, Unaffordable}`. Nothing calls it yet.

**Decisions.**
- API takes the power `P` as a parameter, not a stack: the stack-level `quote(cfg, stack, restored)` of the design table needs
  `power_score` (ENCH-2, another branch); ENCH-5 adds the 3-line wrapper (`read(stack)`, `power_score(ench list)`, `quote`).
  Avoids a duplicate power implementation.
- Absent compound = zero; the compound is created only for a non-zero state; an existing compound is updated in place (other
  keys stay) and never removed. Negative / mistyped stored values read as 0. Additions saturate at `i32::MAX`; a negative
  delta is ignored (no operation lowers a value).
- `merge.debt` bars -> micro-bars with round-half-even (the script's `round`), clamped to `0..=i32::MAX`.
- `g == 1` (a config the validator forbids for the base, but a struct built in code could have) uses the limit `F = k q`
  instead of dividing by zero.
- Unaffordable = price >= 2^53 or NaN at either end (design 4.7). No other cap.
- `g^x` = `soft_math::exp2(x * (fdlibm log(g) / ln 2))` as in the design; the script uses libm `log` / `pow`, and the 500
  golden lines + the 4.6 / 4.7 tables agree, so no divergence was observed.

**Alternatives.** Float curve with per-piece rounding (the script's "naive" model loses the split theorem); u128 price (no need,
2^53 keeps the f64 exact); storing P (design 3: derived each time).

**Evidence.** `tests/ench_quote_golden.txt` = `ench_sim.py golden` quote lines (pinned both ways: Rust test
`golden_quotes_equal_the_script`, `test_ench_sim.py::QuoteGoldenTest`); design 4.6 tables (7 cases x 2 kinds x 16 repairs)
through the state API; the 4.7 overflow table (14 rows); split theorem: 100 000 random splits (incl. the unaffordable range)
0 violations + exhaustive gold-pickaxe 2-way splits; price monotone over q; `max_restorable` equals brute force; NBT survives
copy / clone / `NbtCompound.copy` / save-load bytes (and the Packet 103 item encode / decode in `mc-net/tests/ench_repair_nbt.rs`).

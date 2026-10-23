## D-pending: ENCH-2 table and power functions, and a float-sum fix in the reference model

**What.** `mc_core::ench_ext::{table, power, num}`: `table_cost`, `lapis_cost`, `table_accepts`, `quality`, `beta`,
`generate` (K vanilla candidates from the unchanged `enchant::enchantment_entries`, one weighted `nextInt(sum)`; K = 1 returns
the first candidate with no extra draw), `bonus_roll`, `is_exceptional` (real `ench` / `StoredEnchantments` levels, via
`anvil::get_enchantments`), `power_score`, `vanilla_max`; `num::{ipow, exp2, LN_2, LOG2_E}` (`exp2` = `mc_jvm::soft_math::exp2`,
no platform libm). Nothing calls them yet (ENCH-4/5 wire them).

**Reference-model fix.** `tools/scripts/ench_sim.py` summed `quality` / `power` with Python's `sum()`. Since Python 3.12 `sum()`
of floats is compensated (Neumaier), so it is NOT the plain left-to-right add the Rust side (and any Python < 3.12) does: the
two candidates `[Eff III, Unb III, Fort II]` and `[Fort II, Eff III, Unb III]` scored `1.8044...` equal in 3.13 but one ulp
apart left-to-right, a weight of 1023 vs 1024, a different `nextInt` bound, a different pick (golden roll 64 of
diamond pickaxe / offer 22). The sim now adds in an explicit loop; the golden is regenerated. Effect on the design tables: none
visible (weights differ by 1 in 1024 only for float-tied qualities).

**Cross-implementation golden.** `crates/mc-core/tests/ench_golden.txt` = `ench_sim.py golden | grep '^ench '` (7000 lines, seed
164); `tests/ench_table.rs` replays it bit-for-bit; `test_ench_sim.py::TableGoldenTest` fails when the file is stale. The
`quote` golden lines are ENCH-3's.

**Choices.** An enchantment id 1.6.4 does not have (an NBT-edited item) adds 0 to `power_score` and never makes an item
exceptional (it has no vanilla maximum) instead of panicking. `lapis_cost(option)` is 0-based by button position.
`table_accepts` also honours `table.books` (true = vanilla books at the table).

**Evidence.** golden 7000/7000; K = 1 equals the vanilla generator draw-for-draw (outcomes and the next draw); K = 3 at beta = 0
is three vanilla outcomes + `nextInt(1024 * live)`; level-30 diamond pickaxe Eff III only 0.2..1.0 % (< 2 %), singles
8.5..12.5 %, top outcome Eff IV + Unb III; beta = 0 law within 3.5 sigma of vanilla on 4 item/offer cases; bonus over 1e6 rolls
98.9 / 1.0 / 0.1 %; cost table 1..30.

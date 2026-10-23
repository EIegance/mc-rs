## D-pending: enchanting / anvil / repair rework (ENCH) design decisions

Design: `docs/extensions/enchanting-rework-design.md`; simulations `tools/scripts/ench_sim.py` (vanilla generator
cross-checked against `mc-core/src/enchant.rs`: 27 000 outcomes, 0 differences). Extension, default off; off = vanilla.

- Spec's second "## 8" (item-to-item enchantment merging enabled, merge debt + growth penalties) is the decision; the
  first one's per-path policy switches are kept (`policy.*`).
- Quality bias: K = 3 vanilla candidates, softmax pick `1024 * exp(beta (q - qmax))`, beta = 2.0 * t^2 from offer 8 to
  30. L30 diamond pickaxe "Efficiency III only" 3.29 % -> 0.51 %, singles 32 % -> 10 %, strong singles outnumber weak
  ones. K = 1 / beta = 0 is the vanilla law.
- Above-vanilla eligible list widened beyond the spec's three examples (Protection, Feather Falling, Sharpness,
  Knockback, Efficiency, Unbreaking, Power, Punch): with only the three, swords and bows could never qualify (1.6.4
  tables cannot reach Sharpness V on diamond or Power V on bows).
- Lapis: a container slot appended at index 37 for Rust clients that REGISTER + ack `MCRS|Ench`; vanilla clients pay
  lapis from the inventory and are sent the level COST as the table's window property (their own button check).
- Vanilla clients keep the client-drawn "Too Expensive!" label above 39 but can take the result; the server
  force-resends slot 2 / property 0 to them and sends chat quotes.
- Repair quote: integer cumulative price F(q) (2^-20 units, i64, deterministic exp2 / fdlibm log), debt in micro-bars
  with ceil deltas: splitting a repair is provably never cheaper (telescoping integers + monotone F + ceil
  subadditivity); quotes beyond 2^33 units are "unaffordable" (technical limit only).
- `tag.RustEnch {V, RepairDebt, MergeDebt, MergeCount}` (ints, micro-bars); exceptional status and power score never
  stored; tags kept on vanilla export (no debt laundering), the export report counts above-max items.
- Material / item durability repairs do not touch vanilla `RepairCost`; book and merge operations keep vanilla prior
  work (including the named-item discount); rename-only stays exactly vanilla (its own 39 clamp).
- Material line separator is ASCII (the 1.6.4 font's coverage of `·` / `×` is unverified).

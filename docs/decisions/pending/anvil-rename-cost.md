## D-pending: Anvil rename costs one flat level and adds no prior work

**What.** With the enchanting rework on, a name change costs `anvil.rename-cost` levels (new key, default 1, range 0..1000),
flat: never scaled by the item, its enchantments, its repair or merge debt, or its prior work.
- Rename only (row 1): the left item is copied with the new name. Nothing else changes: `RepairCost`, `RustEnch`
  (`RepairDebt`, `MergeDebt`, `MergeCount`) are the same before and after. Cost = `anvil.rename-cost`.
- Rename combined with a repair, merge or book (rows 2-6): the operation is priced exactly as before, with the name
  kept as it was (no vanilla +7 / 5 x size surcharge, no `RepairCost` naming discount or `+2` caused by the name), then the
  name is applied and the same flat charge is added once.

**Why.** User, 2026-10-25: naming must cost 1 level exactly, whatever has been done to the item. Vanilla's rename costs
7 levels (5 x size for non-damageable items) plus the item's prior work, and it adds `+2` to `RepairCost` on every rename
(`-9` first if the item is already named). Under the rework the debts are the cost driver, so a rename that counted as
prior work would make each rename dearer than the last. Renaming must therefore be neutral for the item's history.

**Prior-work check (vanilla under the rework).** Vanilla's rename path: `var19 += var4 / 2` if already named, then
`RepairCost = max(left, right) - 9 (if the result is named) + 2`, written to the result. Rename-only now skips all of
it. For combined operations the `-9` / `+2` of the name is not applied either; the operation's own `+2` (books and
merges, as vanilla) stays, computed with the name as it was.

**Alternatives considered.**
- Free in combined operations (the first design's rule for rows 2-3): simplest to state, but the name would show no cost
  at all in a repair and differ from a rename alone. Rejected for predictability: a name always costs the same charge.
- Vanilla's +7 kept in combined operations: rejected, it is the cost the user complained about.
- Keeping vanilla's naming discount in combined operations: rejected, the discount is a side effect of the name, not part
  of the repair or merge rules.
- Making the charge `+1` on top of a combined result only when the item is damageable: rejected, it is an exception with
  no gain.

**Where.** `crates/mc-core/src/ench_ext/anvil.rs` (`rename_only`, `rename_charge`, `current_name`, `with_name`, `vanilla`),
`ench_ext/config.rs` (`anvil.rename-cost`), `tests/ench_config_defaults.properties`, `tools/scripts/ench_sim.py` DEFAULTS,
`docs/extensions/enchanting-rework-{design,config}.md`. The client panel calls the same `update()` as the server, so its
quote equals the server's (the rename line of `container_screens/anvil.rs`).

**Evidence.**
- `row1_rename_only_costs_one_level_and_leaves_the_item_as_it_is_for_random_inputs`: 3000 random items (enchantments,
  damage, debts, prior work, creative): level 1, same stack and enchantments, `RepairCost` and `RustEnch` unchanged.
- `row1_rename_costs_one_level_whatever_the_enchantments_and_the_debt`: 0, 3 and 7 enchantments, debts 9 000 000 /
  4 000 000 / 6 merges, prior work 30: cost 1, debt and counters unchanged, a second rename still 1.
- `row1_rename_cost_is_the_config_key_and_never_scaled`, `row7_a_name_with_a_repair_or_a_book_adds_exactly_the_flat_charge`.
- Client: `the_preview_the_rename_and_no_too_expensive` checks the panel's level equals `update()`'s.
- `ench_config_defaults.properties` golden and `test_ench_sim.py` (DEFAULTS == golden) updated.

**Off = vanilla.** Every path above runs only with the extension on (`ench_ext` present); with it off the vanilla
`update_result` is untouched.

**Open.** `ench_sim.py golden` has no anvil lines, so its golden is unchanged. The sim has no anvil section; the
`anvil_rename_cost` default is the only model entry.

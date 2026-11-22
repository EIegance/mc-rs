# ENCH-FIX-1122 (audit ench-mobdiff-audit-1122)

- E1: an enchantment merge (row 4) starts from the component-wise MAX of L's and R's RepairDebt / MergeDebt / MergeCount, applied
  BEFORE the repair quote (so a fresh left tool is also priced with the donor's debt) and before add_merge. Max, not sum: a merge of
  two equal-history items does not double the debt. Design doc 5 note changed (R's RustEnch is no longer always discarded).
- E2: the ext anvil take accepts repair_cost 0 (only with the rework on; vanilla keeps cost > 0). rename-cost range stays 0..1000.
- E3: table.vanilla-clients=refuse says its line whatever messages.hints (new Net::ench_chat_always).
- E4: a quote suppressed by the 1/s limit is kept (per player, with its window id) and sent on the first tick after the 20-tick window
  if that window is still open and the line differs from the last one sent.
- E5: replacing a rework table window without closing returns the lapis of slot 37 to the inventory; what does not fit is dropped.
  The item slot keeps vanilla's loss.
- E7: MCRS|Ench VERSION 1 -> 2 (rename cost, hoe repair, table.unbreaking-any, carried merge debt). An older Rust client ignores the
  v2 Config, does not ack and is served as a vanilla client (table.vanilla-clients policy). mc_update::COMPAT 47 -> 48 (changed channel).
- E6 (user 2026-11-22): a bonus book above the vanilla max keeps its level at the anvil (BookToItem / BookToBook / merges):
  the result level is limited to max(vanilla max, left's level, donor's level) (`update_result_with(.., keep_levels)`, the
  rework passes true, vanilla false), so equal levels never climb. Exceptional-item refusals stay. Design 2.4 changed.
- DMD arrow stacking (user 2026-11-22): kept as designed; config + design docs now say damage.max is the damage bonus alone.

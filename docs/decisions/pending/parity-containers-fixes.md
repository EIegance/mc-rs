## D-pending: container parity fixes (gone horse / villager windows, brewing stand takes, carrot on a stick tag, anvil white space)

What (from `parity-read-containers.md`):
- C1 `HorseMenu.quickMoveItem` of a donkey whose chest is gone (inventory size 17, menu slots 2): the port asserted ("not ported"); now the
  bounds are `inventory.getSize()` as in Java (the move runs over player slots as if they were the horse's: bug-for-bug). Test:
  `crates/mc-core/tests/horse_menu_gone.rs`.
- C2 a click on a horse window after the horse left the world: `horse_store_inventory` / `horse_set_slot` / `horse_inventory` work on the object
  that left (`World::ghosts`), as `HorseMenu` keeps the horse's inventory; with the ghost evicted (2048 later) the store is skipped (the menu
  keeps its own slots; only the listener's sounds at the orphan's position are lost). Trade events of a villager that left: `take_villager`
  returns `None` instead of panicking and the callers do nothing; `World::bury` no longer evicts a villager ghost that still has a customer
  (the open window holds it), so a trade through a dead villager keeps counting its uses and playing its sounds as in Java. Minimal change in
  trade.rs (the villager overhaul rewrites trading). Tests: `world/parity_gone_tests.rs`.
- M1 `BrewingStandBlockEntity.removeItem(slot, amount)` hands over the whole stack: mode 0 button 1, mode 4 and mode 6 on a stand slot
  (`menu.rs remove`). Oracle: `brewclick` (ScenarioBrewclick, `oracle_brewclick`).
- M2 carrot on a stick: `ShapedRecipe.setCopyNbt()` copies the tag of the last grid stack with one (`crafting.rs`). Oracle: `carrotrod`
  (ScenarioCarrotrod, `oracle_carrotrod`).
- M3 anvil `isBlank` / `setItemName` use Java 8's `Character.isWhitespace` (no-break spaces and U+0085 are not white space, U+001C..001F
  and U+180E are): `anvil.rs java_is_whitespace`. Oracle: `anvilws` (ScenarioAnvilws, `oracle_anvilws`).

Why: parity lane, every extension off. Alternatives: for C2 a synthetic villager when the ghost is gone (invents state); pinning is exact.
Not done: M4 (the `craft_shift_into_grid` button is not behind a server switch: policy, rule 3), M5 (idempotent markDirty, invisible).

## D-pending: hoppers feeding furnaces from every side - vanilla, not reproduced

**What.** User playtest 2026-10-30: "Hoppers don't feed furnaces from the sides/front/back". New oracle variant `furnhop`
(`ScenarioFurnhop`, suite `worldfurnhop`, test `oracle_furnhop`): seven furnaces, each with a hopper block feeding it from a
different side (west facing east, east, north, south, above facing down, below facing up, and a west hopper into a stocked
furnace); hopper contents iron ore, coal, planks, an empty bucket, sand. 80 ticks, chunk saves (block entities) at 40 and 79.

**Result.** `furnhop: ... identical` against the original 1.6.4 jar (deterministic capture). The Rust
`hoppers.rs` (`push_into` / `sided_slots` / `furnace_slots` / `inv_item_allowed`) matches `HopperBlockEntity.pushItem` +
`FurnaceBlockEntity.getSlots/isItemAllowed` for every side: top = slot 0 (anything), sides = slot 1 (fuel only), bottom = {2, 1}
(slot 1 fuel only); ore / bucket / sand from a side are refused and stay in the hopper. The hopper's placement facing
(`mining.rs`, `HopperBlock.getPlacementMetadata`) is covered by the existing `place2` oracle; lane 6 of `containers` already fed a
furnace from the west. The brewing stand (`getSlots`: ingredient from the top, bottles otherwise) is covered by `containers` lanes
0-2 and was not touched.

**Why it was filed as "not a bug".** Vanilla 1.6.4 never smelts ore fed from a side: only fuel enters from the sides, so a hopper
beside a furnace carrying ore stays full. A hopper placed by clicking the top of a block points down; it must be placed by
sneak-clicking the furnace's side face (or the block next to it) so its spout faces the furnace.

**Alternatives.** None needed in the server; if the user wants modern-style behaviour it would be an extension, not parity.

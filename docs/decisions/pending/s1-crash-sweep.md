## D-pending: S1 crash sweep (special recipes, map frames, sleepers, exotic NBT)

**What.** The reachable "not ported" panics of `docs/COVERAGE_GAPS.md` S1 are ported against the original, each with a golden
(`worldcraftspecial`, `worldmapframe`, `worldsleepquit`, `worldsleepquit2`, `worldexoticnbt`; the 5500 grids of `recipes` too):
- Crafting: `RecipesArmorDyes`, `RecipeFireworks` (rocket, star, fade), `RecipesMapCloning`, `RecipesMapExtending` in `crafting.rs`; the
  recipe result is `result_in(width, height, grid, maps)`. `UpscaleMapRecipe.matches` calls `getSavedMapData(stack, world)`, which MAKES
  a map that has no data and changes the damage of the stack IN THE GRID, so the menu now carries the world (`Menu.world`,
  `None` on the client: no map data, the zoom never matches there; the server's slot packet replaces the client's guess).
  `FilledMapItem.onResult` (a result with `map_is_scaling`) makes the next map at the result slot's `checkAchievements`; a
  shift-click runs it twice (`onQuickMoved` then `onItemRemoved`, on the same moved stack) and the moved copies keep the old damage
  and the tag: a vanilla quirk, matched. Caught by the golden: a click on a rocket with stars is rejected by the server
  (`areItemStackTagsEqual` compares tag NAMES: the client's list elements have none, the server's "Explosion"), and a
  rejected click holds the menu back until the client confirms (the probe confirms after every click).
- `ItemFrameEntity.readCustomNbt` with a map: just the assert removed; the map data is in `world.maps`, the frame's decoration is made by
  the tracker as before. Chunk unload and reload of two framed maps is the oracle (`mapframe`, 500 blocks away, `save-all`, `/tp` back and forth).
- A player saved asleep (`Sleeping` 1): `PlayerEntity.readCustomNbt` -> `sleepingPos = floor(pos)`, `wakeUp(true, true, false)` in the
  OVERWORLD (the world the player object is made in), without the tracker animation and the teleport (no handler yet):
  `World::player_read_asleep` after `read_player`, `player_wake_up_core` shared with `player_wake_up`.
- Exotic NBT: falling block `TileEntityData` (stored, saved; ignored by sand and the like; `TileID` 0 becomes sand - that was missing),
  minecart `CustomDisplayTile` (the setters' order: the metadata half of data 20 is the cart's default until the flag is set, a block that
  does not exist is stored as 0; the tracker now sends data 20 to 22), knockback resistance (`kb_base`, any operation, clamped 0 .. 1),
  a modifier with the id of one already on the attribute replaces it, `java_modifier_order` for more than 12 modifiers (a `HashSet` that
  grows: 16, 32, 64 buckets, per operation and then combined), status effect ids that do not exist load.
**Kept as panics (the original crashes too).** An effect with no type is a NullPointerException at its first tick
(`should_apply`); a villager offer with an unregistered item at the save. Both used to panic at LOAD.
**Left.** A falling block that lands as a block with a block entity (`falling block {} landing not ported`: `canPlace` of arbitrary
blocks), the spawner minecart (variant 4), the zoom on the client menu, a Nether trip map in a frame (the brief's second frame).
**Evidence.** `craftspecial: 7776 packets in 260 ticks identical`, 13 maps; `recipes` 5500 grids; `mapframe` 340 ticks; `sleepquit`,
`sleepquit2` 100 ticks; `exoticnbt` 90 ticks, 13 entities read and saved again byte for byte.
**Mutants.** 56 generated (tests/mutants/S1_*.py), run on the Oracle VM: 51 killed; survivors are equivalent or outside the scenario: the unreachable default leather colour, the tool-repair return (the `recipes` golden covers it), `dirty` of a scaled map (no save in the scenario), `kb_resist.min(1.0)` (a draw below 1 either way), a missing-key default of a minecart display tag, the per-operation sort of `java_modifier_order` (redundant: the combined stable sort decides), the old `player_wake_up` wrapper lines (beds oracles).

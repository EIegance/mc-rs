## D-pending: S3 - dimension x action matrix and container panics

**What.** Four new oracle scenarios (suites `worldcontainers`, `worldnetheract`, `worldnetheract2`, `worldendact`; tests
`oracle_containers`, `oracle_netheract`, `oracle_netheract2`, `oracle_endact`, all identical to the original) and a client scene
(`diode_cmp`, 0.000 %). Fixed, each bug-for-bug from the decompiled source:
- `BucketItem.place` in the Nether (`tools.rs`): water is not placed; `random.fizz` (0.5, `2.6 + (r - r) * 0.8`, World.random) and
  8 "largesmoke" particles (24 `Math.random()` draws, none sent). The dispenser's bucket behaviour shares it.
- `BrewingStandBlockEntity` and `BeaconBlockEntity` as hopper / dropper inventories (`hoppers.rs`): the brewing stand is a
  `SidedInventory` (`getSlots(1)` = the ingredient slot 3, any other side the potion slots 0-2; `isItemAllowed`: slot 3 takes potion
  ingredients, slots 0-2 potions and glass bottles; `removeItem` returns the whole stack whatever the amount; no 64 cut in `setItem`,
  no `markDirty` there); bottles stack in a potion slot through `canMergeItems`. The beacon (one slot; emerald, diamond, gold and iron
  ingot; `removeItem` makes a new stack) was silently NOT an inventory before (a divergence, not a panic).
- `JukeboxBlock.getAnalogSignal` = record id + 1 - 2256 (`redstone.rs`; was a panic).
- `IceBlock.tick` in the Nether removes the block (`random_ticks.rs`; the port melted it into water).
- `DaylightDetectorBlock.updateOutputState` does nothing without a sky (Nether, End; `redstone_io.rs`).
- Client: a repeater with a powered comparator pointing at its side (`RepeaterBlock.isLocked`) read the comparator's block entity
  and panicked. The client never gets that block entity (no description packet, no client-side block updates): output 0, the repeater
  is never locked by a comparator in the client (`BlockView::comparator_output`, always 0).

**Why / alternatives.** The matrix cells were probed with the existing replay drivers (`run_nether`, `run_end`, `run_stage`): a
glass-shelled room / slab, a 5 x 5 pit rebuilt per test, packets of the client at fixed ticks. Replay got `nheld`/`held` with an
optional enchantment, `cset`/`dpin` (container stack, dispenser Random) in the Nether and the End, and an `xdump` block comparison
for the End. Alternative for the client: store a comparator output in the client chunk; rejected (nothing could ever set it).

**Container matrix** (hopper in from above / side, hopper out, comparator, dropper push, breaking with contents): chest, trapped
chest, furnace (3 hoppers), brewing stand (top / side / below / dropper side + top), dispenser, dropper, hopper (into dispenser,
dropper, hopper), beacon (hopper chain), jukebox (12 discs by the player, comparator, hopper / dropper / dispenser facing it),
enchanting table and ender chest (droppers facing them: no inventory) - all in `worldcontainers`. Cauldron is no container; anvil and
enchanting menus are not dimension- or hopper-related (existing oracles). Minecart chest / hopper: `carthop`, `cartchest`.

**Dimension matrix** (new = this slice; existing = earlier oracle): Nether - water / lava buckets, scoop, flint and steel, fire
charge, ice placed / mined / silk touch / random ticks, saplings, bone meal, redstone, torches, daylight sensor, boat on lava,
snowball, egg, splash potions, dispenser bucket, fishing rod over lava, eye of ender, empty map, cake, cauldron, spawn eggs and
breeding, ender pearls, TNT (new); beds (`netherbed`), portals, maps (`b4cmap`) (existing). End - the same list with water working
(new); beds (`endbed`), eyes (`endeye`), portals (existing). Clocks and compasses spin in the Nether / End: client only
(`special_sprites.rs`, unit tests).
**Open** (no oracle yet): crops / farmland growth rates in the sky-less dimensions, hostile spawn eggs and their AI there, riders in
a boat on lava, cauldron filled by rain (no rain there), sponge / sign / skull placement per dimension.

**Evidence.** containers 190 ticks, netheract 360, netheract2 450, endact 360: identical; 748 mc-server / mc-core tests pass; 17
mutants (`tests/mutants/S3_containers*.py`): 16 killed, 1 equivalent (the 64 cut of `setItem` in a brewing stand / beacon: no stack
of the scenario can exceed 64).

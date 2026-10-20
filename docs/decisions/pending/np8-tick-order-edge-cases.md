## D-pending: NP8 (batch B6) - tick-order edge cases

**What.** Of the 8 "not ported" sites of triage batch B6, six are cleared or reclassified with oracle evidence
(`oracle_np8end`, `oracle_np8world`; probes `ScenarioNp8end`, `ScenarioNp8world`).

- `dragon.rs` part in lava / void: `dragon_part_tick` now runs `Entity.baseTick` in vanilla order (water, fire timer, lava, void). Lava:
  `takeDamage(LAVA, 4)` on the part (the dragon turns: 3 floats of its Random) and `setOnFireFor(15)`; the void: `voidTick` is
  `remove()`, which only sets the part's `removed` flag, which nothing reads (parts are found by box and id), so no state is kept.
  Evidence: parts 1-6 in lava, all 7 below y -64, 200 ticks identical. (Fire used to be checked after lava/void in the port.)
- `dragon.rs` saddle: `SaddleItem.attack` -> `interact(stack, null, dragon)` is false for a non-pig; `ItemStack.attack` still counts
  the item used (stat 16908288 + 329). Evidence: the saddle hits in `np8end` (the old code panicked there, checked on the VM).
- `explosion.rs` tree bins: the assert is gone; `JavaHashMap` already ports JDK 8 tree bins. The tie break by identity hash is reached only
  for equal hash codes, and no two positions of one blast have one (`8976890 dx + 981131 dy + dz != 0` for |d| <= 25). A bucket of 9
  does happen: exhaustive search (seeds x origins within 64 of the player, power 11.4, clear air) found seed 35 at (272.5, 110.5, 207.5)
  with 11812 positions and a tree bin; the explosion packet (positions in iteration order) matches the original's.
  Power <= 4 (TNT, creeper) gave a largest bucket of 6 in 6000 random origins; 9 needs a TNT-minecart-sized blast.
- `lightning.rs:81` global entity added while the global entities tick: **class D**. `addGlobalEntity` has exactly one caller in vanilla,
  `ServerWorld.tickChunks` (thunder strike), which runs outside `World.tickEntities`; a bolt's tick adds nothing global.
- `block_entities.rs:40` set / `pistons.rs:680` remove while block entities tick: both removed. Set: stored at once (vanilla puts it on
  `pendingBlockEntities`; `getBlockEntity` finds it there, and it joins the list after the loop, i.e. ticks from the next tick like ours),
  and `be_pending_notify` replays the end-of-loop `notifyBlockChanged`. Remove: vanilla only `markRemoved()`s it (lookups see it gone, the
  loop drops it later) - the same as removing it at once. Evidence: a comparator broken by an arriving glass block (remove, while the piston's
  moving block finishes) and comparators reading chests without block entities (lazy `getBlockEntity` -> set), 250 ticks identical.
  Only the piston phase of the port's block-entity tick sets `ticking_block_entities` (furnaces etc. tick before it, outside the flag):
  a difference could only show for a furnace/hopper changing block entities in its own tick, which the existing furnace tests cover.
- `pistons.rs` entity hurt while moved: the player now moves by `player_move` (cactus / fire in order, the fire timer with fire protection,
  walk steps); primed TNT meeting a cactus is `markDamaged` (TNT is fire-immune). Evidence: player into fire (burning) and into a cactus
  (health 20 -> 19), TNT into a cactus. Other kinds, and TNT into a nether portal / end portal / water, still panic.

**Left.** `entities.rs:983` (a non-living entity other than an item touching a nether portal) for a piston-moved falling block / arrow / TNT:
the probe could not get TNT into the cell beyond the pushing stone (it stops 0.02 short of the next cell in both the original and the port
for the fire and portal cells while the cactus cell is entered - unexplained, identical in both), so the portal arm is unverified and stays
a panic.

**Alternatives.** Emulating `pendingBlockEntities` as a real list (rejected: nothing reads the chunk map in between).

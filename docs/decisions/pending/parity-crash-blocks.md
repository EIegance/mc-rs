## D-pending: parity crash fixes: falling blocks of any id, the locked chest, the leaf-decay static

What (all with every extension off):
- `FallingBlockEntity.tick` landing (`world/entities.rs`): a falling block of ANY block id lands as vanilla: `World.canPlace(block, x, y, z,
  true, 1, ..)` now asks the block's own `canBePlaced(.., face 1)` (cactus needs sand, torches a support ...), the block is placed with its
  metadata, `TileEntityData` is merged over the placed block entity's own tag (`writeNbt` -> put every entry but x/y/z -> `readNbt` ->
  `markDirty`), and a block that cannot place drops `new ItemStack(block, 1, getDropItemMetadata(metadata))` (new `drops::drop_item_metadata`:
  wool/clay/carpet/planks/sandstone/stone brick/wall/skull metadata, logs/hay/sapling/leaves `& 3`, slabs `& 7`, anvil `>> 2`, lapis 4, quartz
  3 and 4 as 2). Before: `assert!(landing not ported)` crashed the server for every id but 12/13/122/145 (`/summon FallingSand {TileID:1,Time:1}`).
- Locked chest (95): `AprilFoolsChestBlock.tick` = `World.removeBlock`; it ticks randomly and had no arm (`tick of block 95 not ported`).
- `LeavesBlock.decayRegion`'s centre is a static of the one `Block.LEAVES`: it moves with `SharedStatics` between dimension worlds.
- Refuted: a dragon egg's falling entity Random (`add_entity_id` reseeds every falling block's Random from `entity_randoms`).
- Other randomly ticking vanilla blocks (every `setTicksRandomly(true)` class of the reference) were checked against `random_tick_block` /
  `tick_block`: 95 was the only one without an arm.

Deviation (a vanilla crash we do not copy): a TileID that is no block (negative, 253, 5000: `Block.BY_ID[block]` is null / out of range) makes
vanilla throw a NullPointerException / ArrayIndexOutOfBoundsException at the landing (server crash). Here the entity is removed with no drop and no
placement; also for the 600-tick drop. Not probe-able (the probe JVM would die); unit test `the_locked_chest_removes_itself_and_odd_falling_blocks_do_not_crash`.
A TileEntityData that does not read (wrong tag types) keeps the block entity as placed (vanilla would throw).

Why: crash class "not ported" panic reachable by an op / command block with vanilla commands. Evidence: probes `falltile`, `lockedchest`
(`oracle/suites/worldfalltile.json`, `worldlockedchest.json`), tests `oracle_falltile.rs`, unit tests in `random_tick_tests.rs`.

Alternatives: a block-entity `read_nbt` in place (only 4 kinds exist as in-place readers; the rebuild from the merged tag is equal for a freshly
placed block entity, the only state it can have at the landing).

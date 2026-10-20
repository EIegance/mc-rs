## D-pending: COV3b - pistons and block-entity NBT coverage (pistbe, bentnbt, leashid, enderchest read-back)

**What.** Three new oracle probes and one test extension, all identical to the original at first run (no Rust game code changed):
- `pistbe` (`ScenarioPistbe`, 150 ticks): 20 lanes of pistons next to every block entity block (chest, trapped chest, furnace, dispenser,
  hopper, dropper, sign, skull, comparator, daylight detector, note block, jukebox, enchanting table, ender chest, command block, brewing
  stand, beacon, spawner, lit furnace, end portal) pushed, pulled by a sticky piston (block set in front of the head), behind a stone block,
  in front of one; five pistons powered only through quasi-connectivity positions; three sticky pistons toggled every tick with a primed TNT
  beside each (the explosion meets a moving block: `MovingBlock.dropItems`); chunks saved at ticks 60 / 140 compared (`bechunk`).
- `bentnbt` (`ScenarioBentnbt`, 150 ticks): 19 block entities of every kind read from probe-made tags (tagged chest, furnace mid-smelt, brewing
  stand mid-brew, hopper over a chest, dispenser, dropper, sign with long lines, skull with owner, note block, jukebox with disc, beacon on a
  pyramid, enchanting table, ender chest, comparator, command block, daylight detector, spawner with `SpawnData`, a far minecart spawner with
  `SpawnData`); the tag each writes back, the saved chunks at ticks 4 / 60 / 100 / 149 and each read back by `AnvilChunkStorage.loadChunk` and
  written again (`bechunk2`) match, while the block entities tick next to the player.
- `leashid` (`ScenarioLeashid`, 90 ticks): a leash whose holder is found by UUID (fixed UUIDs set through the mobs' NBT), and one whose UUID
  nobody has.
- `oracle_enderchest`: the saved player's `EnderItems` read back with `read_player` and written again equal the original's.

**Measured** (`coverage.py run --vm gcp` over the four tests): `MovingBlock.dropItems` (`pistons.rs:398`), `SpawnEntry::from_data` and
`minecart_kind`, the `EnderItems` slot loop and `read_leash_nbt`'s UUID holder are now executed.

**Unreached by any game input (left uncovered, why):**
- `pistons.rs:662` `set_moving_block_entity` ticking branch and `:766` pending moving list: a piston block event is only processed in
  `do_block_events` (the world tick), never inside the block-entity phase (`ticking_block_entities`); only `insert_chunk` during that phase
  could fill the pending list and nothing loads a chunk there.
- `chunk.rs:693` `block_entity_read_nbt`: the client's `handleBlockEntityUpdate`; the server never calls it.
- A minecart spawner in range of a player still panics ("a spawner of MinecartChest is not ported", `mob_spawner.rs`); the probe keeps it 45
  blocks out (players can be spread ~10 blocks) and only reads / saves its tag.

**Vanilla quirks seen while building the probes** (kept, with the evidence in the goldens):
- Reading a tag renames the compound the block entity keeps (`MobSpawner.Entry` keeps `SpawnData` by reference: `NbtCompound.name` becomes
  "Properties"), so the tag written after a read differs from the one read; the probe records the tag before reading.
- `World.setBlockEntity` over an existing block entity marks the old one removed but leaves it on the ticking list; at its next tick the loop
  calls `removeBlockEntityAt(x, y, z)`, which removes whatever is at the position - the new one. The port keeps positions, not objects, in its
  block entity list and does not model this. No game input replaces a live block entity (a block change removes the old one first), so the
  probe reads into the entity the block made (`readNbt`, as `ScenarioSpawnernbt` does) instead. Open: port it if a mod API ever replaces entities.
- A primed TNT added at `py` (centre height) has its feet inside the floor block and falls through it; the probe adds it at `py + 0.5`.

**Alternatives.** Painting pushed by a piston (`pistons.rs:469`, `:485`) and a self-powered sticky-piston clock were not added (a piston never
sees a block in front of its face as a power source, so the first clock attempt did not run; the toggled pistons replace it).
